//! A server's screen in a client: what the client is told of it as `screen` events, and its H.264
//! frames, which go to the client's decoder by a way of their own instead of as JSON.

use std::sync::{Arc, RwLock};

use motile_protocol::screen::{Frame, Packet, ScreenUpdate};
use serde::Serialize;

/// Hands each frame to the client, with the id of the server it shows.
pub type FrameSink = Arc<dyn Fn(&str, &Frame) + Send + Sync>;

static SINK: RwLock<Option<FrameSink>> = RwLock::new(None);

/// Where frames go from now on. Without one they are dropped.
pub fn set_frame_sink(sink: FrameSink) {
    *SINK.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(sink);
}

fn deliver(server_id: &str, frame: &Frame) {
    let sink = SINK.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    if let Some(sink) = sink {
        sink(server_id, frame);
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScreenStatus {
    Connecting,
    Showing,
    /// The Mac shows its lock screen, which needs its user and password first.
    NeedsUnlock,
    Failed,
}

/// What a client shows of a server's screen besides its frames.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ScreenView {
    pub server_id: String,
    pub status: ScreenStatus,
    /// The size of the frames, once they come.
    pub width: u32,
    pub height: u32,
    /// They are of the Mac's lock screen.
    pub locked: bool,
    /// The user and password sent for the lock screen were wrong.
    pub refused: bool,
    /// No app is open on it: it is the screen computer use gives the agents.
    pub empty: bool,
    pub message: Option<String>,
}

impl ScreenView {
    pub fn connecting(server_id: &str) -> Self {
        Self {
            server_id: server_id.to_string(),
            status: ScreenStatus::Connecting,
            width: 0,
            height: 0,
            locked: false,
            refused: false,
            empty: false,
            message: None,
        }
    }

    pub fn failed(server_id: &str, message: String) -> Self {
        Self { status: ScreenStatus::Failed, message: Some(message), ..Self::connecting(server_id) }
    }

    /// Takes in a packet: a frame goes on to the client and leaves the view as it is; an update
    /// changes it, and answers true.
    pub fn take(&mut self, packet: Packet) -> bool {
        match packet {
            Packet::Frame(frame) => {
                deliver(&self.server_id, &frame);
                false
            }
            // A picture, of the lock screen too, is shown and takes input. Whether an older server's
            // form for the Mac's password still shows is the client's to say.
            Packet::Update(ScreenUpdate::Picture { width, height, locked }) => {
                *self = Self {
                    status: ScreenStatus::Showing,
                    width,
                    height,
                    locked,
                    refused: false,
                    empty: self.empty,
                    message: None,
                    server_id: std::mem::take(&mut self.server_id),
                };
                true
            }
            Packet::Update(ScreenUpdate::NeedsUnlock { refused }) => {
                self.status = ScreenStatus::NeedsUnlock;
                self.refused = refused;
                true
            }
            Packet::Update(ScreenUpdate::Error { message }) => {
                self.status = ScreenStatus::Failed;
                self.message = Some(message);
                true
            }
            Packet::Update(ScreenUpdate::Empty { empty }) => {
                self.empty = empty;
                true
            }
            Packet::Update(ScreenUpdate::Other) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn updates_change_the_view_and_frames_go_to_the_sink() {
        let got: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let kept = got.clone();
        set_frame_sink(Arc::new(move |server, frame| {
            kept.lock().unwrap().push((server.to_string(), frame.keyframe));
        }));
        let mut view = ScreenView::connecting("studio");
        assert!(view.take(Packet::Update(ScreenUpdate::Picture { width: 1280, height: 720, locked: true })));
        assert_eq!((view.status, view.width, view.locked), (ScreenStatus::Showing, 1280, true));
        assert!(!view.take(Packet::Frame(Frame { timestamp_us: 0, keyframe: true, data: vec![0, 0, 1, 0x65] })));
        assert_eq!(*got.lock().unwrap(), vec![("studio".to_string(), true)]);
        assert!(view.take(Packet::Update(ScreenUpdate::NeedsUnlock { refused: true })));
        assert_eq!((view.status, view.refused), (ScreenStatus::NeedsUnlock, true));
        assert!(view.take(Packet::Update(ScreenUpdate::Picture { width: 640, height: 360, locked: true })));
        assert_eq!(
            (view.status, view.locked),
            (ScreenStatus::Showing, true),
            "the lock screen that shows after the user and password takes input"
        );
        assert!(view.take(Packet::Update(ScreenUpdate::Picture { width: 640, height: 360, locked: false })));
        assert_eq!((view.status, view.locked), (ScreenStatus::Showing, false));
        assert!(view.take(Packet::Update(ScreenUpdate::Empty { empty: true })));
        assert!(view.take(Packet::Update(ScreenUpdate::Picture { width: 1280, height: 720, locked: false })));
        assert!(view.empty, "a new size keeps that nothing is open");
        assert!(view.take(Packet::Update(ScreenUpdate::Empty { empty: false })));
        assert!(!view.empty);
    }
}
