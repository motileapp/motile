//! What is copied on an X11 screen: its CLIPBOARD selection, followed through XFixes and read as
//! UTF-8 text, and taken by a window of its own to hold what the client copies, on a connection of
//! its own so its events don't mix with the capture's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use motile_protocol::screen::MAX_CLIPBOARD;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{self, SelectionEventMask};
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent,
    SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::screen::Feed;

/// How long it waits for an event before it looks whether the session ended.
const IDLE: Duration = Duration::from_millis(50);

pub struct Clipboard {
    shared: Arc<Shared>,
}

struct Shared {
    conn: RustConnection,
    window: Window,
    atoms: Atoms,
    /// What the client copied, given to the apps that paste while the window holds the selection.
    held: Mutex<Option<String>>,
}

struct Atoms {
    clipboard: Atom,
    utf8: Atom,
    targets: Atom,
    incr: Atom,
    /// Where an app puts what it copied, for the window to read.
    property: Atom,
}

impl Clipboard {
    /// Follows the clipboard of the screen `conn` reaches until `stop`, telling `feed` what is copied.
    pub fn start(conn: RustConnection, screen: usize, feed: Arc<Feed>, stop: Arc<AtomicBool>) -> anyhow::Result<Self> {
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id()?;
        let aux = CreateWindowAux::new();
        conn.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        let atom = |name: &[u8]| -> anyhow::Result<Atom> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let atoms = Atoms {
            clipboard: atom(b"CLIPBOARD")?,
            utf8: atom(b"UTF8_STRING")?,
            targets: atom(b"TARGETS")?,
            incr: atom(b"INCR")?,
            property: atom(b"MOTILE_CLIPBOARD")?,
        };
        let follows = conn.extension_information(xfixes::X11_EXTENSION_NAME)?.is_some()
            && xfixes::query_version(&conn, 4, 0)?.reply().is_ok();
        if follows {
            let mask = SelectionEventMask::SET_SELECTION_OWNER;
            xfixes::select_selection_input(&conn, window, atoms.clipboard, mask)?;
        }
        conn.flush()?;
        let shared = Arc::new(Shared { conn, window, atoms, held: Mutex::new(None) });
        let followed = shared.clone();
        std::thread::Builder::new().name("screen-clipboard".into()).spawn(move || {
            while !stop.load(Ordering::Relaxed) && !feed.is_closed() {
                match followed.conn.poll_for_event() {
                    Ok(Some(event)) => {
                        if let Err(error) = followed.handle(event, &feed) {
                            tracing::debug!("The screen's clipboard failed: {error}");
                        }
                    }
                    Ok(None) => std::thread::sleep(IDLE),
                    Err(_) => return,
                }
            }
        })?;
        Ok(Self { shared })
    }

    /// Makes `text` what the screen has copied.
    pub fn copy(&self, text: String) -> Result<(), ReplyOrIdError> {
        if text.len() > MAX_CLIPBOARD {
            return Ok(());
        }
        let shared = &self.shared;
        *shared.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(text);
        shared.conn.set_selection_owner(shared.window, shared.atoms.clipboard, x11rb::CURRENT_TIME)?;
        shared.conn.flush()?;
        Ok(())
    }
}

impl Shared {
    fn handle(&self, event: Event, feed: &Feed) -> Result<(), ReplyOrIdError> {
        match event {
            // Another app copied: it is asked for the text, which comes in a `SelectionNotify`.
            Event::XfixesSelectionNotify(event) if event.owner != self.window && event.owner != x11rb::NONE => {
                let (clipboard, utf8, property) = (self.atoms.clipboard, self.atoms.utf8, self.atoms.property);
                self.conn.convert_selection(self.window, clipboard, utf8, property, event.selection_timestamp)?;
            }
            Event::SelectionNotify(event) if event.requestor == self.window && event.property != x11rb::NONE => {
                let longest = (MAX_CLIPBOARD / 4 + 1) as u32;
                let reply =
                    self.conn.get_property(true, self.window, event.property, AtomEnum::ANY, 0, longest)?.reply()?;
                let whole = reply.type_ != self.atoms.incr && reply.bytes_after == 0 && reply.format == 8;
                if let Some(text) = whole.then(|| String::from_utf8(reply.value).ok()).flatten() {
                    feed.set_clipboard(text);
                }
            }
            Event::SelectionRequest(request) => self.serve(&request)?,
            Event::SelectionClear(_) => *self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None,
            _ => return Ok(()),
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Gives an app that pastes what the client copied, as UTF-8 text, or tells it there is none.
    fn serve(&self, request: &SelectionRequestEvent) -> Result<(), ReplyOrIdError> {
        let property = if request.property == x11rb::NONE { request.target } else { request.property };
        let held = self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let text_targets = [self.atoms.utf8, AtomEnum::STRING.into()];
        let served = match held {
            Some(_) if request.target == self.atoms.targets => {
                let offered = [self.atoms.targets, self.atoms.utf8, AtomEnum::STRING.into()];
                let requestor = request.requestor;
                self.conn.change_property32(PropMode::REPLACE, requestor, property, AtomEnum::ATOM, &offered)?;
                true
            }
            Some(text) if text_targets.contains(&request.target) => {
                let (requestor, target) = (request.requestor, request.target);
                self.conn.change_property8(PropMode::REPLACE, requestor, property, target, text.as_bytes())?;
                true
            }
            _ => false,
        };
        let notify = SelectionNotifyEvent {
            response_type: xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if served { property } else { x11rb::NONE },
        };
        self.conn.send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }
}
