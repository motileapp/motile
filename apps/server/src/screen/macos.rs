//! The Mac's screen: ScreenCaptureKit and posted events while it is unlocked, Screen Sharing's
//! picture and input while it shows its lock screen, and VideoToolbox to encode both.

mod capture;
mod input;
mod toolbox;
mod vnc;

use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use motile_protocol::screen::{ScreenInput, ScreenState};
use objc2_core_foundation::{CFBoolean, CFRetained, CFString};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};

use super::{Backend, Feed};
use capture::Capture;
use vnc::{Ended, Vnc};

pub use toolbox::VideoToolbox;

/// How often it checks whether the Mac locked or unlocked.
const WATCHED_EVERY: Duration = Duration::from_millis(500);
const SHARING_ANSWERS_WITHIN: Duration = Duration::from_millis(300);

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
        Ok(permissions) if permissions.granted() => {
            let sharing = tokio::time::timeout(SHARING_ANSWERS_WITHIN, tokio::net::TcpStream::connect(vnc::ADDRESS));
            ScreenState::Ready { lock_screen: matches!(sharing.await, Ok(Ok(_))) }
        }
        Ok(permissions) => ScreenState::NeedsPermissions {
            accessibility: !permissions.accessibility,
            screen_recording: !permissions.screen_recording,
        },
        Err(error) => ScreenState::Unavailable { message: format!("{error:#}") },
    }
}

pub fn start(feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
    start_with(feed, false)
}

/// `lock_screen_only` shows Screen Sharing's picture whether the Mac is locked or not, for the
/// tests.
fn start_with(feed: Arc<Feed>, lock_screen_only: bool) -> anyhow::Result<Box<dyn Backend>> {
    let shared = Arc::new(Shared { feed, lock_screen_only, state: Mutex::new(State::default()) });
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
    lock_screen_only: bool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    source: Source,
    credentials: Option<(String, String)>,
    connections: u64,
    stopped: bool,
}

/// Where the picture comes from.
#[derive(Default)]
enum Source {
    #[default]
    None,
    Capture(Capture),
    /// The lock screen, until the client sends the Mac's user and password.
    WaitingForUnlock,
    Vnc(u64, Vnc),
}

impl Backend for Mac {
    fn input(&mut self, input: ScreenInput) {
        let mut state = self.shared.lock();
        match input {
            ScreenInput::Unlock { user, password } => {
                state.credentials = Some((user.clone(), password.clone()));
                if matches!(state.source, Source::WaitingForUnlock | Source::Vnc(..)) {
                    let source = self.shared.connect(&mut state, user, password);
                    let _replaced = std::mem::replace(&mut state.source, source);
                }
            }
            input => match &state.source {
                Source::Capture(_) => {
                    drop(state);
                    self.post(input);
                }
                Source::Vnc(_, vnc) => vnc.input(input),
                Source::None | Source::WaitingForUnlock => {}
            },
        }
    }

    fn resize(&mut self, _width: u32, _height: u32) {
        let target = self.shared.feed.target();
        if let Source::Capture(capture) = &mut self.shared.lock().source {
            capture.resize(target);
        }
    }
}

impl Mac {
    fn post(&mut self, input: ScreenInput) {
        match input {
            ScreenInput::Pointer { x, y, buttons } => self.input.pointer(x, y, buttons),
            ScreenInput::Scroll { x, y, dx, dy } => self.input.scroll(x, y, dx, dy),
            ScreenInput::Key { code, down } => self.input.key(&code, down),
            ScreenInput::Text { text } => self.input.text(&text),
            _ => {}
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
        if matches!(source, Source::Capture(_)) {
            self.input.release();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Shows what the Mac shows now: the screen, or its lock screen. An error ends the session.
    fn follow(self: &Arc<Self>, locked: bool) -> Result<(), String> {
        let (capturing, showing_lock_screen) = {
            let state = self.lock();
            let lock_screen = matches!(state.source, Source::WaitingForUnlock | Source::Vnc(..));
            (matches!(state.source, Source::Capture(_)), lock_screen)
        };
        if !locked {
            if capturing {
                return Ok(());
            }
            let stopped = std::mem::take(&mut self.lock().source);
            drop(stopped);
            self.feed.set_locked(false);
            let capture =
                capture::start(self.feed.clone(), self.feed.target()).map_err(|error| format!("{error:#}"))?;
            let mut state = self.lock();
            if !state.stopped {
                state.source = Source::Capture(capture);
            }
            return Ok(());
        }
        if showing_lock_screen {
            return Ok(());
        }
        let stopped = std::mem::take(&mut self.lock().source);
        drop(stopped);
        self.feed.set_locked(true);
        if !screen_sharing_on() {
            return Err(vnc::SHARING_OFF.into());
        }
        let mut state = self.lock();
        let source = match state.credentials.clone() {
            Some((user, password)) => self.connect(&mut state, user, password),
            None => {
                self.feed.needs_unlock(false);
                Source::WaitingForUnlock
            }
        };
        if !state.stopped {
            state.source = source;
        }
        Ok(())
    }

    /// Signs in to Screen Sharing with the client's user and password.
    fn connect(self: &Arc<Self>, state: &mut State, user: String, password: String) -> Source {
        state.connections += 1;
        let connection = state.connections;
        let shared = Arc::downgrade(self);
        let ended = move |ended| {
            if let Some(shared) = shared.upgrade() {
                shared.ended(connection, ended);
            }
        };
        match vnc::start(self.feed.clone(), user, password, ended) {
            Ok(vnc) => Source::Vnc(connection, vnc),
            Err(error) => {
                self.feed.fail(format!("Screen Sharing couldn't be reached: {error:#}"));
                Source::None
            }
        }
    }

    fn ended(&self, connection: u64, ended: Ended) {
        let mut state = self.lock();
        if !matches!(state.source, Source::Vnc(current, _) if current == connection) {
            return;
        }
        match ended {
            Ended::Refused => {
                state.credentials = None;
                state.source = Source::WaitingForUnlock;
                self.feed.needs_unlock(true);
            }
            Ended::Failed(message) => {
                state.source = Source::None;
                self.feed.fail(message);
            }
            Ended::Stopped => state.source = Source::None,
        }
    }
}

/// Follows the Mac locking and unlocking until the session ends.
fn watch(shared: &Arc<Shared>) {
    loop {
        if shared.feed.is_closed() || shared.lock().stopped {
            break;
        }
        let locked = shared.lock_screen_only || screen_is_locked();
        if let Err(message) = shared.follow(locked) {
            shared.feed.fail(message);
            break;
        }
        if let Source::Capture(capture) = &shared.lock().source {
            capture.repeat_if_still();
        }
        std::thread::sleep(WATCHED_EVERY);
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

fn screen_sharing_on() -> bool {
    TcpStream::connect_timeout(&vnc::ADDRESS, SHARING_ANSWERS_WITHIN).is_ok()
}

#[cfg(test)]
mod tests;
