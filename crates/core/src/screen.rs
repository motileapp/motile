//! A server's screen in a client: what the client is told of it as `screen` events, and its H.264
//! frames, which go to the client's decoder by a way of their own instead of as JSON.

use std::sync::{Arc, RwLock};

use motile_protocol::screen::{Frame, Packet, ScreenInput, ScreenUpdate};
use serde::Serialize;

/// Hands each frame to the client, with the id of the screen it shows (`ScreenView::screen_id`).
pub type FrameSink = Arc<dyn Fn(&str, &Frame) + Send + Sync>;

static SINK: RwLock<Option<FrameSink>> = RwLock::new(None);

/// Where frames go from now on. Without one they are dropped.
pub fn set_frame_sink(sink: FrameSink) {
    *SINK.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(sink);
}

fn deliver(screen_id: &str, frame: &Frame) {
    let sink = SINK.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    if let Some(sink) = sink {
        sink(screen_id, frame);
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

/// The id a screen's frames come with: the server's, or `<server>/<bot>` for a bot's screen of its own.
pub fn screen_id(server_id: &str, bot_id: Option<&str>) -> String {
    match bot_id {
        Some(bot_id) => format!("{server_id}/{bot_id}"),
        None => server_id.to_string(),
    }
}

/// What a client shows of a server's screen, or of a bot's screen of its own, besides its frames.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ScreenView {
    pub server_id: String,
    /// The bot whose screen of its own this is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    /// What its frames come with to the frame sink.
    pub screen_id: String,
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
    /// Where the server's pointer is, as parts of the picture, once a server says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pointer: Option<[f64; 2]>,
    pub message: Option<String>,
}

impl ScreenView {
    pub fn connecting(server_id: &str, bot_id: Option<&str>) -> Self {
        Self {
            server_id: server_id.to_string(),
            bot_id: bot_id.map(String::from),
            screen_id: screen_id(server_id, bot_id),
            status: ScreenStatus::Connecting,
            width: 0,
            height: 0,
            locked: false,
            refused: false,
            empty: false,
            pointer: None,
            message: None,
        }
    }

    pub fn failed(server_id: &str, bot_id: Option<&str>, message: String) -> Self {
        Self { status: ScreenStatus::Failed, message: Some(message), ..Self::connecting(server_id, bot_id) }
    }

    /// Takes in a packet: a frame goes on to the client and leaves the view as it is; an update
    /// changes it, and answers true.
    pub fn take(&mut self, packet: Packet) -> bool {
        match packet {
            Packet::Frame(frame) => {
                deliver(&self.screen_id, &frame);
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
                    pointer: self.pointer,
                    message: None,
                    server_id: std::mem::take(&mut self.server_id),
                    bot_id: self.bot_id.take(),
                    screen_id: std::mem::take(&mut self.screen_id),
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
            Packet::Update(ScreenUpdate::Pointer { x, y }) => {
                self.pointer = Some([x, y]);
                true
            }
            // What was copied goes to the client as an event of its own.
            Packet::Update(ScreenUpdate::Clipboard { .. } | ScreenUpdate::Other) => false,
        }
    }
}

/// The input as the server takes it: on a Mac, Command is what Control is on any other system, so
/// a Mac's Command reaches a server that isn't a Mac as Control, and ⌘C copies there.
pub fn for_server(input: ScreenInput, client_platform: &str, server_platform: &str) -> ScreenInput {
    if client_platform != "macos" || server_platform == "macos" {
        return input;
    }
    match input {
        ScreenInput::Key { code, down } if code == "MetaLeft" => ScreenInput::Key { code: "ControlLeft".into(), down },
        ScreenInput::Key { code, down } if code == "MetaRight" => {
            ScreenInput::Key { code: "ControlRight".into(), down }
        }
        input => input,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn a_macs_command_is_control_on_other_servers() {
        let command = || ScreenInput::Key { code: "MetaLeft".into(), down: true };
        let control = ScreenInput::Key { code: "ControlLeft".into(), down: true };
        assert_eq!(for_server(command(), "macos", "windows"), control);
        assert_eq!(for_server(command(), "macos", "linux"), control);
        assert_eq!(for_server(command(), "macos", "macos"), command());
        assert_eq!(for_server(command(), "ios", "windows"), command());
    }

    #[test]
    fn updates_change_the_view_and_frames_go_to_the_sink() {
        let got: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let kept = got.clone();
        set_frame_sink(Arc::new(move |server, frame| {
            kept.lock().unwrap().push((server.to_string(), frame.keyframe));
        }));
        let mut view = ScreenView::connecting("studio", None);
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
        assert!(view.take(Packet::Update(ScreenUpdate::Pointer { x: 0.25, y: 0.75 })));
        assert!(view.take(Packet::Update(ScreenUpdate::Picture { width: 640, height: 360, locked: false })));
        assert_eq!(view.pointer, Some([0.25, 0.75]), "a new size keeps where the pointer is");

        let mut own = ScreenView::connecting("studio", Some("atlas"));
        assert!(own.take(Packet::Update(ScreenUpdate::Picture { width: 1280, height: 720, locked: false })));
        assert_eq!((own.bot_id.as_deref(), own.screen_id.as_str()), (Some("atlas"), "studio/atlas"));
        own.take(Packet::Frame(Frame { timestamp_us: 0, keyframe: false, data: vec![0, 0, 1, 0x41] }));
        assert_eq!(got.lock().unwrap().last(), Some(&("studio/atlas".to_string(), false)), "a bot's screen's frames");
    }
}
