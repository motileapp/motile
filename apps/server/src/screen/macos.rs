//! The Mac's screen: ScreenCaptureKit and posted events, and VideoToolbox to encode it. While the
//! Mac is locked its stream shows nothing, so the lock screen is taken in screenshots; posted events
//! reach it as they do the rest, so the user unlocks it as they would at the Mac.

mod capture;
mod input;
mod pasteboard;
mod toolbox;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use motile_protocol::screen::{ScreenInput, ScreenState};
use objc2_core_foundation::{CFBoolean, CFRetained, CFString};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};

use super::{Backend, Feed};
use capture::{Capture, LockScreen};
use pasteboard::Pasteboard;

pub use toolbox::VideoToolbox;

/// How often it checks whether the Mac locked or unlocked, and where its pointer is and what is
/// copied.
const WATCHED_EVERY: Duration = Duration::from_millis(500);
const POINTER_EVERY: Duration = Duration::from_millis(100);

/// A captured picture already at the size it is encoded at.
#[derive(Clone)]
pub struct Surface {
    buffer: CFRetained<CVPixelBuffer>,
}

// SAFETY: a pixel buffer is retained and released atomically, and nothing writes to a captured one.
unsafe impl Send for Surface {}

impl Surface {
    fn new(buffer: CFRetained<CVPixelBuffer>) -> Self {
        Self { buffer }
    }

    pub fn size(&self) -> (u32, u32) {
        (CVPixelBufferGetWidth(&self.buffer) as u32, CVPixelBufferGetHeight(&self.buffer) as u32)
    }

    fn buffer(&self) -> &CVPixelBuffer {
        &self.buffer
    }
}

pub async fn state() -> ScreenState {
    match crate::computer_use::macos::check().await {
        Ok(permissions) if permissions.granted() => ScreenState::Ready { lock_screen: true },
        Ok(permissions) => ScreenState::NeedsPermissions {
            accessibility: !permissions.accessibility,
            screen_recording: !permissions.screen_recording,
            macos: crate::computer_use::macos::version(),
        },
        Err(error) => ScreenState::Unavailable { message: format!("{error:#}"), no_desktop: false },
    }
}

pub fn start(feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
    let shared = Arc::new(Shared { feed, state: Mutex::new(State::default()), pasteboard: Pasteboard::new() });
    let watched = shared.clone();
    std::thread::Builder::new().name("screen-mac".into()).spawn(move || watch(&watched))?;
    Ok(Box::new(Mac { shared, input: input::Input::default() }))
}

struct Mac {
    shared: Arc<Shared>,
    input: input::Input,
}

struct Shared {
    feed: Arc<Feed>,
    state: Mutex<State>,
    pasteboard: Pasteboard,
}

#[derive(Default)]
struct State {
    source: Source,
    stopped: bool,
}

/// Where the picture comes from.
#[derive(Default)]
enum Source {
    #[default]
    None,
    Capture(Capture),
    /// Kept for as long as it shows: dropping it stops it.
    LockScreen {
        _kept: LockScreen,
    },
}

impl Backend for Mac {
    fn input(&mut self, input: ScreenInput) {
        match input {
            ScreenInput::Pointer { x, y, buttons } => self.input.pointer(x, y, buttons),
            ScreenInput::Scroll { x, y, dx, dy } => self.input.scroll(x, y, dx, dy),
            ScreenInput::Key { code, down } => self.input.key(&code, down),
            ScreenInput::Text { text } => self.input.text(&text),
            ScreenInput::Clipboard { text } => self.shared.pasteboard.copy(&text),
            // What older clients send for the lock screen, which now takes the password itself.
            _ => {}
        }
    }

    fn resize(&mut self, _width: u32, _height: u32) {
        let target = self.shared.feed.target();
        if let Source::Capture(capture) = &mut self.shared.lock().source {
            capture.resize(target);
        }
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let source = {
            let mut state = self.shared.lock();
            state.stopped = true;
            std::mem::take(&mut state.source)
        };
        drop(source);
        self.input.release();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Shows what the Mac shows now: the screen, or its lock screen. An error ends the session.
    fn follow(&self, locked: bool) -> anyhow::Result<()> {
        let showing = match &self.lock().source {
            Source::Capture(_) => Some(false),
            Source::LockScreen { .. } => Some(true),
            Source::None => None,
        };
        if showing == Some(locked) {
            return Ok(());
        }
        let stopped = std::mem::take(&mut self.lock().source);
        drop(stopped);
        self.feed.set_locked(locked);
        let source = if locked {
            wake_display();
            Source::LockScreen { _kept: capture::start_lock_screen(self.feed.clone())? }
        } else {
            Source::Capture(capture::start(self.feed.clone(), self.feed.target())?)
        };
        let mut state = self.lock();
        if !state.stopped {
            state.source = source;
        }
        Ok(())
    }
}

/// Follows the Mac locking and unlocking, its pointer and what is copied on it, until the session
/// ends.
fn watch(shared: &Arc<Shared>) {
    let mut checked: Option<Instant> = None;
    loop {
        if shared.feed.is_closed() || shared.lock().stopped {
            break;
        }
        let (x, y) = input::pointer_place();
        shared.feed.set_pointer(x, y);
        if let Some(text) = shared.pasteboard.copied() {
            shared.feed.set_clipboard(text);
        }
        if checked.is_some_and(|at| at.elapsed() < WATCHED_EVERY) {
            std::thread::sleep(POINTER_EVERY);
            continue;
        }
        checked = Some(Instant::now());
        if let Err(error) = shared.follow(screen_is_locked()) {
            shared.feed.fail(format!("{error:#}"));
            break;
        }
        if let Source::Capture(capture) = &shared.lock().source {
            capture.repeat_if_still();
        }
        std::thread::sleep(POINTER_EVERY);
    }
    let stopped = std::mem::take(&mut shared.lock().source);
    drop(stopped);
}

fn screen_is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return false };
    let session: CFRetained<objc2_core_foundation::CFDictionary<CFString, objc2_core_foundation::CFType>> =
        unsafe { CFRetained::cast_unchecked(session) };
    let locked = session.get(&CFString::from_static_str("CGSSessionScreenIsLocked"));
    locked.and_then(|locked| locked.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)).unwrap_or(false)
}

/// Wakes the display the lock put to sleep, which shows black until something does.
fn wake_display() {
    let _ = std::process::Command::new("/usr/bin/caffeinate").args(["-u", "-t", "2"]).spawn();
}

#[cfg(test)]
mod tests;
