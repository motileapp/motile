//! The servers' screens as pictures: the core hands over each H.264 frame, a thread of each
//! server's decodes it, with VideoToolbox on the Mac and OpenH264 elsewhere, and keeps the latest
//! picture, ready to draw, and the main thread is told there is a new one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_kit::RenderImage;
use motile_protocol::screen::Frame;
#[cfg(not(target_os = "macos"))]
use openh264::formats::YUVSource;

/// What the main thread is told of a server's screen.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// A new picture is ready to be taken.
    Picture(String),
    /// The frames can't be decoded until a keyframe comes.
    NeedsKeyframe(String),
}

enum Job {
    Frame(Frame),
    /// The stream starts again: what was decoded so far is forgotten.
    Reset,
}

struct Stream {
    jobs: Sender<Job>,
    latest: Arc<Mutex<Option<Arc<RenderImage>>>>,
    /// The main thread was told of a picture it hasn't taken yet.
    told: Arc<AtomicBool>,
}

static STREAMS: LazyLock<Mutex<HashMap<String, Stream>>> = LazyLock::new(Mutex::default);
static NOTES: Mutex<Option<UnboundedSender<Note>>> = Mutex::new(None);

/// Has the core hand its frames here, and answers what the main thread is told of them.
pub fn start() -> UnboundedReceiver<Note> {
    let (sender, notes) = unbounded();
    *NOTES.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    motile_core::screen::set_frame_sink(Arc::new(|server_id, frame| {
        with_stream(server_id, |stream| {
            let _ = stream.jobs.send(Job::Frame(frame.clone()));
        });
    }));
    notes
}

/// The latest picture of the server's screen, once, after `Note::Picture`.
pub fn take(server_id: &str) -> Option<Arc<RenderImage>> {
    let streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
    let stream = streams.get(server_id)?;
    stream.told.store(false, Ordering::Release);
    stream.latest.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Forgets what was decoded of the server's screen: its next frames start afresh at a keyframe.
pub fn reset(server_id: &str) {
    with_stream(server_id, |stream| {
        let _ = stream.jobs.send(Job::Reset);
    });
}

fn with_stream(server_id: &str, run: impl FnOnce(&Stream)) {
    let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
    let stream = streams.entry(server_id.to_string()).or_insert_with(|| spawn(server_id.to_string()));
    run(stream);
}

fn tell(note: Note) {
    if let Some(notes) = NOTES.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        let _ = notes.unbounded_send(note);
    }
}

fn spawn(server_id: String) -> Stream {
    let (jobs, received) = channel();
    let latest: Arc<Mutex<Option<Arc<RenderImage>>>> = Arc::default();
    let told: Arc<AtomicBool> = Arc::default();
    let (kept, telling) = (latest.clone(), told.clone());
    let spawned = std::thread::Builder::new().name(format!("screen {server_id}")).spawn(move || {
        decode(
            received,
            |picture| {
                *kept.lock().unwrap_or_else(PoisonError::into_inner) = Some(picture);
                if !telling.swap(true, Ordering::AcqRel) {
                    tell(Note::Picture(server_id.clone()));
                }
            },
            || tell(Note::NeedsKeyframe(server_id.clone())),
        );
    });
    if let Err(error) = spawned {
        tracing::error!("the screen's decoder couldn't start: {error}");
    }
    Stream { jobs, latest, told }
}

/// Decodes the frames as they come until the stream is gone. Only the last frame of those waiting
/// becomes a picture: the ones before it are decoded, as the next depend on them, but not drawn.
fn decode(jobs: Receiver<Job>, mut shown: impl FnMut(Arc<RenderImage>), asks_keyframe: impl Fn()) {
    let mut decoder: Option<Decoder> = None;
    let mut waits_for_keyframe = true;
    while let Ok(first) = jobs.recv() {
        let batch: Vec<Job> = std::iter::once(first).chain(jobs.try_iter()).collect();
        let last_frame = batch.iter().rposition(|job| matches!(job, Job::Frame(_)));
        for (index, job) in batch.into_iter().enumerate() {
            let frame = match job {
                Job::Reset => {
                    decoder = None;
                    waits_for_keyframe = true;
                    continue;
                }
                Job::Frame(frame) => frame,
            };
            if waits_for_keyframe && !frame.keyframe {
                continue;
            }
            waits_for_keyframe = false;
            if decoder.is_none() {
                decoder = Decoder::new();
            }
            let Some(decoding) = decoder.as_mut() else {
                return tracing::error!("the screen's decoder couldn't be made");
            };
            match decoding.decode(&frame.data, Some(index) == last_frame) {
                Ok(Some(picture)) => shown(Arc::new(picture)),
                Ok(None) => {}
                Err(error) => {
                    tracing::info!("a frame of the screen couldn't be decoded: {error}");
                    decoder = None;
                    waits_for_keyframe = true;
                    asks_keyframe();
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
use super::videotoolbox::Decoder;

/// OpenH264, where the system has no decoder of its own that GPUI's app can use.
#[cfg(not(target_os = "macos"))]
struct Decoder(openh264::decoder::Decoder);

#[cfg(not(target_os = "macos"))]
impl Decoder {
    fn new() -> Option<Self> {
        openh264::decoder::Decoder::new().ok().map(Self)
    }

    /// Decodes the access unit, all its slices at once, and makes its picture ready to draw when
    /// `drawn`.
    fn decode(&mut self, data: &[u8], drawn: bool) -> Result<Option<RenderImage>, String> {
        let decoded = self.0.decode(data).map_err(|error| error.to_string())?;
        Ok(decoded.filter(|_| drawn).map(|decoded| render_image(&decoded)))
    }
}

/// The picture in the BGRA GPUI draws.
#[cfg(not(target_os = "macos"))]
fn render_image(decoded: &openh264::decoder::DecodedYUV) -> RenderImage {
    let (width, height) = decoded.dimensions();
    let mut pixels = vec![0u8; width * height * 4];
    decoded.write_rgba8(&mut pixels);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels).unwrap_or_default();
    RenderImage::new(vec![image::Frame::new(image)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The access units of a stream of Annex B, as the server sends them: the parameter sets go
    /// with the picture after them.
    fn access_units(stream: &[u8]) -> Vec<Frame> {
        let mut frames = Vec::new();
        let mut unit = Vec::new();
        let mut keyframe = false;
        for nal in openh264::nal_units(stream) {
            let start = nal.iter().position(|byte| *byte == 1).map_or(0, |at| at + 1);
            let kind = nal.get(start).map_or(0, |header| header & 0x1f);
            unit.extend_from_slice(nal);
            keyframe |= kind == 5;
            if kind == 1 || kind == 5 {
                frames.push(Frame { timestamp_us: 0, keyframe, data: std::mem::take(&mut unit) });
                keyframe = false;
            }
        }
        frames
    }

    /// The sizes of the pictures the jobs make, all waiting at once.
    fn pictures(jobs: Vec<Job>) -> Vec<(i32, i32)> {
        let (sender, received) = channel();
        for job in jobs {
            sender.send(job).unwrap();
        }
        drop(sender);
        let mut sizes = Vec::new();
        decode(received, |picture| sizes.push(picture.size(0)), || {});
        sizes.into_iter().map(|size| (i32::from(size.width), i32::from(size.height))).collect()
    }

    #[test]
    fn only_the_last_of_the_waiting_frames_is_drawn_and_a_reset_waits_for_a_keyframe() {
        let mut encoder = openh264::encoder::Encoder::new().unwrap();
        let yuv = openh264::formats::YUVBuffer::new(320, 192);
        let mut stream = Vec::new();
        for _ in 0..3 {
            stream.extend(encoder.encode(&yuv).unwrap().to_vec());
        }
        let frames = access_units(&stream);
        assert_eq!(frames.iter().map(|frame| frame.keyframe).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(pictures(frames.iter().cloned().map(Job::Frame).collect()), [(320, 192)]);
        let reset = frames.iter().cloned().map(Job::Frame).chain([Job::Reset, Job::Frame(frames[2].clone())]);
        assert_eq!(pictures(reset.collect()), []);
    }

    /// Set MOTILE_SCREEN_CAPTURE to a recording of the Mac server's VideoToolbox to check that it
    /// decodes.
    #[test]
    fn a_recorded_stream_of_the_mac_server_decodes() {
        let Ok(path) = std::env::var("MOTILE_SCREEN_CAPTURE") else { return };
        let stream = std::fs::read(path).unwrap();
        let (jobs, received) = channel();
        let frames = access_units(&stream);
        let count = frames.len();
        for frame in frames {
            jobs.send(Job::Frame(frame)).unwrap();
        }
        drop(jobs);
        let mut pictures = 0;
        decode(received, |_| pictures += 1, || panic!("a frame couldn't be decoded"));
        assert!(count > 10 && pictures >= 1, "{count} frames, {pictures} pictures");
    }
}
