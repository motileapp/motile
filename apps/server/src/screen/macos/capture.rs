//! The screen through ScreenCaptureKit: the main display at the size the client shows, in NV12,
//! which VideoToolbox takes as it is. Its stream shows nothing of the lock screen, which is taken
//! in screenshots instead.

use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail};
use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString};
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCFrameStatus, SCScreenshotManager, SCShareableContent, SCStream,
    SCStreamConfiguration, SCStreamFrameInfoStatus, SCStreamOutput, SCStreamOutputType,
};

use super::super::{Feed, Raw, fit};
use super::Surface;

const ANSWERED_WITHIN: Duration = Duration::from_secs(5);
/// The pictures ScreenCaptureKit keeps: the session holds at most two of them at once.
const QUEUE_DEPTH: isize = 4;
/// A still screen sends its last picture again this often, which answers a client that asked for a
/// keyframe.
const REPEATED_AFTER: Duration = Duration::from_secs(1);

pub struct Capture {
    stream: Retained<SCStream>,
    config: Retained<SCStreamConfiguration>,
    _output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    sink: Arc<Sink>,
    pixels: (u32, u32),
    size: (u32, u32),
}

// SAFETY: ScreenCaptureKit's stream and configuration may be used from any thread.
unsafe impl Send for Capture {}

struct Sink {
    feed: Arc<Feed>,
    last: Mutex<Option<(Instant, Surface)>>,
    stopped: AtomicBool,
}

impl Sink {
    fn last(&self) -> MutexGuard<'_, Option<(Instant, Surface)>> {
        self.last.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn take(&self, sample: &CMSampleBuffer) {
        if self.stopped.load(Ordering::Relaxed) || !complete(sample) {
            return;
        }
        let Some(buffer) = (unsafe { sample.image_buffer() }) else { return };
        let surface = Surface::new(buffer);
        *self.last() = Some((Instant::now(), surface.clone()));
        self.feed.push(Raw::Surface(surface));
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MotileScreenOutput"]
    #[ivars = Arc<Sink>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == SCStreamOutputType::Screen {
                self.ivars().take(sample);
            }
        }
    }
);

impl Output {
    fn new(sink: Arc<Sink>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(sink);
        unsafe { msg_send![super(this), init] }
    }
}

/// What is captured of the main display, and how: at most `target` large, in NV12.
struct Described {
    pixels: (u32, u32),
    size: (u32, u32),
    filter: Retained<SCContentFilter>,
    config: Retained<SCStreamConfiguration>,
}

fn described(display: &SCDisplay, target: (u32, u32)) -> Described {
    let pixels = pixel_size(unsafe { display.displayID() });
    let size = fit(pixels.0, pixels.1, target.0, target.1);
    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), display, &NSArray::new())
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(size.0 as usize);
        config.setHeight(size.1 as usize);
        config.setMinimumFrameInterval(CMTime::new(1, 60));
        config.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        config.setShowsCursor(true);
        config.setQueueDepth(QUEUE_DEPTH);
    }
    Described { pixels, size, filter, config }
}

/// Starts capturing the main display at most `target` large.
pub fn start(feed: Arc<Feed>, target: (u32, u32)) -> anyhow::Result<Capture> {
    let display = main_display()?;
    let Described { pixels, size, filter, config } = described(&display, target);
    let stream = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &config, None) };
    let sink = Arc::new(Sink { feed, last: Mutex::new(None), stopped: AtomicBool::new(false) });
    let output = Output::new(sink.clone());
    let queue = DispatchQueue::new("app.motile.screen", None);
    unsafe {
        stream.addStreamOutput_type_sampleHandlerQueue_error(
            ProtocolObject::from_ref(&*output),
            SCStreamOutputType::Screen,
            Some(&queue),
        )
    }
    .map_err(|error| anyhow!("The screen couldn't be captured: {}", error.localizedDescription()))?;
    completed(|done| unsafe { stream.startCaptureWithCompletionHandler(Some(done)) })
        .map_err(|error| anyhow!("The screen couldn't be captured: {error}"))?;
    Ok(Capture { stream, config, _output: output, _queue: queue, sink, pixels, size })
}

impl Capture {
    /// Captures at most `target` large from now on.
    pub fn resize(&mut self, target: (u32, u32)) {
        let size = fit(self.pixels.0, self.pixels.1, target.0, target.1);
        if size == self.size {
            return;
        }
        self.size = size;
        unsafe {
            self.config.setWidth(size.0 as usize);
            self.config.setHeight(size.1 as usize);
            self.stream.updateConfiguration_completionHandler(&self.config, None);
        }
    }

    /// Sends the last picture again when the screen has been still for a while.
    pub fn repeat_if_still(&self) {
        let mut last = self.sink.last();
        let Some((at, surface)) = last.as_mut() else { return };
        if at.elapsed() < REPEATED_AFTER || surface.size() != self.size {
            return;
        }
        *at = Instant::now();
        self.sink.feed.push(Raw::Surface(surface.clone()));
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.sink.stopped.store(true, Ordering::Relaxed);
        let _ = completed(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(done)) });
    }
}

/// The lock screen in screenshots of the main display, a few each second, until it is dropped.
pub struct LockScreen {
    stopped: Arc<AtomicBool>,
}

/// How often the lock screen is taken.
const LOCK_SCREEN_EVERY: Duration = Duration::from_millis(150);

impl Drop for LockScreen {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

/// Starts taking the lock screen at most as large as the feed's target, on a thread of its own.
pub fn start_lock_screen(feed: Arc<Feed>) -> anyhow::Result<LockScreen> {
    let stopped = Arc::new(AtomicBool::new(false));
    let running = stopped.clone();
    std::thread::Builder::new().name("screen-lock-screen".into()).spawn(move || {
        let display = match main_display() {
            Ok(display) => display,
            Err(error) => return feed.fail(format!("{error:#}")),
        };
        while !running.load(Ordering::Relaxed) && !feed.is_closed() {
            let started = Instant::now();
            let shot = described(&display, feed.target());
            if let Some(surface) = screenshot(&shot.filter, &shot.config) {
                feed.push(Raw::Surface(surface));
            }
            std::thread::sleep(LOCK_SCREEN_EVERY.saturating_sub(started.elapsed()));
        }
    })?;
    Ok(LockScreen { stopped })
}

/// One picture of the display, as the stream gives them.
fn screenshot(filter: &SCContentFilter, config: &SCStreamConfiguration) -> Option<Surface> {
    let (sender, received) = mpsc::channel();
    let answer = RcBlock::new(move |sample: *mut CMSampleBuffer, _error: *mut NSError| {
        let buffer = unsafe { sample.as_ref() }.and_then(|sample| unsafe { sample.image_buffer() });
        let _ = sender.send(buffer.map(SendableSurface));
    });
    unsafe {
        SCScreenshotManager::captureSampleBufferWithFilter_configuration_completionHandler(
            filter,
            config,
            Some(&answer),
        )
    };
    received.recv_timeout(ANSWERED_WITHIN).ok().flatten().map(|buffer| Surface::new(buffer.0))
}

struct SendableSurface(CFRetained<objc2_core_video::CVPixelBuffer>);

// SAFETY: a captured pixel buffer is retained and released atomically, and nothing writes to it.
unsafe impl Send for SendableSurface {}

/// Whether ScreenCaptureKit says the sample holds a new picture.
fn complete(sample: &CMSampleBuffer) -> bool {
    let Some(attachments) = (unsafe { sample.sample_attachments_array(false) }) else { return false };
    let attachments: CFRetained<CFArray<CFDictionary<CFString, CFNumber>>> =
        unsafe { CFRetained::cast_unchecked(attachments) };
    let Some(first) = attachments.get(0) else { return false };
    let key: &CFString = unsafe { &*ptr::from_ref(SCStreamFrameInfoStatus).cast() };
    let status = first.get(key).and_then(|status| status.as_isize());
    status == Some(SCFrameStatus::Complete.0)
}

fn main_display() -> anyhow::Result<Retained<SCDisplay>> {
    let (sender, received) = mpsc::channel();
    let answer = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let found = match unsafe { content.as_ref() } {
            Some(content) => {
                let main = CGMainDisplayID();
                let displays = unsafe { content.displays() };
                let display = displays.iter().find(|display| unsafe { display.displayID() } == main);
                display.map(Sendable).ok_or_else(|| "This Mac has no display to show.".to_string())
            }
            None => Err(describe(error)),
        };
        let _ = sender.send(found);
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&answer) };
    match received.recv_timeout(ANSWERED_WITHIN) {
        Ok(Ok(display)) => Ok(display.0),
        Ok(Err(message)) => bail!("The screen couldn't be captured: {message}"),
        Err(_) => bail!("The screen couldn't be captured: ScreenCaptureKit didn't answer."),
    }
}

/// Runs what takes a completion handler, and waits for it.
fn completed(call: impl FnOnce(&DynBlock<dyn Fn(*mut NSError)>)) -> Result<(), String> {
    let (sender, received) = mpsc::channel();
    let done = RcBlock::new(move |error: *mut NSError| {
        let _ = sender.send((!error.is_null()).then(|| describe(error)));
    });
    call(&done);
    match received.recv_timeout(ANSWERED_WITHIN) {
        Ok(None) => Ok(()),
        Ok(Some(message)) => Err(message),
        Err(_) => Err("ScreenCaptureKit didn't answer.".into()),
    }
}

fn describe(error: *mut NSError) -> String {
    match unsafe { error.as_ref() } {
        Some(error) => error.localizedDescription().to_string(),
        None => "ScreenCaptureKit gave no reason.".into(),
    }
}

/// The display's size in pixels, which is twice its size in points on a Retina display.
fn pixel_size(display: CGDirectDisplayID) -> (u32, u32) {
    let mode = CGDisplayCopyDisplayMode(display);
    let width = CGDisplayMode::pixel_width(mode.as_deref());
    let height = CGDisplayMode::pixel_height(mode.as_deref());
    (width.max(2) as u32, height.max(2) as u32)
}

struct Sendable(Retained<SCDisplay>);

// SAFETY: an SCDisplay is an immutable description of a display.
unsafe impl Send for Sendable {}
