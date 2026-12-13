//! The servers' and the bots' screens the views show: what the core says of each, which views
//! watch them and at what size, the boxes the threads' screens float in, and the users and
//! passwords of the lock screens. A screen goes by its id: its server's, or `<server>/<bot>` for a
//! bot's own.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::screen::{ScreenStatus, ScreenView};
use motile_protocol::screen::{MAX_CLIPBOARD, ScreenInput, ScreenState};

use super::Store;
use crate::panel::state::PanelTab;
use crate::screen::geometry::{Rect, Spot};
use crate::screen::stream::{self, Note};

const FLOATS_KEY: &str = "screen.floats";
const FLOAT_SPOT_KEY: &str = "screen.floatSpot";
/// How long a screen no view shows keeps going, so that one moving from a place to another
/// doesn't start it again.
const STOP_AFTER: Duration = Duration::from_millis(400);

/// The server and the bot a screen is of, from its id.
pub fn screen_parts(screen_id: &str) -> (&str, Option<&str>) {
    match screen_id.split_once('/') {
        Some((server_id, bot_id)) => (server_id, Some(bot_id)),
        None => (screen_id, None),
    }
}

fn watch_command(screen_id: &str, on: bool, (width, height): (u32, u32)) -> Command {
    let (server_id, bot_id) = screen_parts(screen_id);
    Command::WatchScreen { server_id: server_id.to_string(), bot_id: bot_id.map(String::from), on, width, height }
}

/// Where a server's screen is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScreenPlace {
    Tab,
    Float,
    Window,
    FullScreen,
}

/// The latest picture of each watched server's screen, which only the views that draw it watch.
#[derive(Default)]
pub struct Pictures {
    images: HashMap<String, Arc<RenderImage>>,
}

impl Pictures {
    pub fn of(&self, server_id: &str) -> Option<Arc<RenderImage>> {
        self.images.get(server_id).cloned()
    }

    fn show(&mut self, server_id: &str, image: Arc<RenderImage>, cx: &mut Context<Self>) {
        if let Some(old) = self.images.insert(server_id.to_string(), image) {
            cx.drop_image(old, None);
        }
        cx.notify();
    }

    fn forget(&mut self, server_id: &str, cx: &mut Context<Self>) {
        if let Some(old) = self.images.remove(server_id) {
            cx.drop_image(old, None);
            cx.notify();
        }
    }
}

#[derive(Clone)]
struct Credentials {
    user: String,
    password: String,
}

pub struct Screens {
    /// What the core last said of each watched server's screen.
    pub shown: HashMap<String, ScreenView>,
    pub pictures: Entity<Pictures>,
    /// The servers whose lock screen is being unlocked with the kept user and password.
    unlocking: HashSet<String>,
    /// The servers whose lock screen asks for the Mac's user and password, and whether the last
    /// ones were refused.
    lock_asks: HashMap<String, bool>,
    /// Kept for as long as the app runs: it has no keychain of its own to keep them in.
    credentials: HashMap<String, Credentials>,
    /// The threads with the screen floating over them, by the panel's key.
    floats: HashSet<String>,
    /// Where the floating box was left, the same for every thread on this client.
    float_spot: Option<Spot>,
    /// The views that show a screen, with its server and the most pixels they show of it.
    viewers: HashMap<EntityId, (String, (u32, u32))>,
    /// What each server was last told to show.
    watched: HashMap<String, (u32, u32)>,
    stopping: Option<Task<()>>,
    /// The windows the servers' screens are popped out in.
    pub windows: HashMap<String, AnyWindowHandle>,
    /// The server whose screen covers the window, while one does.
    pub full_screen: Option<String>,
    notes: Option<Task<()>>,
    /// What each server's screen last had copied, from here or there, so neither copies it back.
    shared_clipboard: HashMap<String, String>,
}

impl Screens {
    pub fn new(prefs: &crate::prefs::Prefs, cx: &mut App) -> Self {
        Self {
            shown: HashMap::new(),
            pictures: cx.new(|_| Pictures::default()),
            unlocking: HashSet::new(),
            lock_asks: HashMap::new(),
            credentials: HashMap::new(),
            floats: prefs.get(FLOATS_KEY).unwrap_or_default(),
            float_spot: prefs.get(FLOAT_SPOT_KEY),
            viewers: HashMap::new(),
            watched: HashMap::new(),
            stopping: None,
            windows: HashMap::new(),
            full_screen: None,
            notes: None,
            shared_clipboard: HashMap::new(),
        }
    }

    /// The most pixels any view shows of each server's screen.
    fn wanted(&self) -> HashMap<String, (u32, u32)> {
        let mut wanted: HashMap<String, (u32, u32)> = HashMap::new();
        for (server_id, (width, height)) in self.viewers.values() {
            let size = wanted.entry(server_id.clone()).or_default();
            *size = (size.0.max(*width), size.1.max(*height));
        }
        wanted
    }
}

impl Store {
    /// Takes the frames the core decodes into pictures, from now on.
    pub(super) fn start_screens(&mut self, cx: &mut Context<Self>) {
        let mut notes = stream::start();
        self.screens.notes = Some(cx.spawn(async move |this, cx| {
            while let Some(note) = notes.next().await {
                if this.update(cx, |store, cx| store.screen_note(note, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn screen_note(&mut self, note: Note, cx: &mut Context<Self>) {
        match note {
            Note::Picture(server_id) => {
                let Some(image) = stream::take(&server_id) else { return };
                let this = cx.entity();
                let others: Vec<Entity<Store>> =
                    crate::windows::stores(cx).into_iter().filter(|other| *other != this).collect();
                let mut shown = false;
                for other in others {
                    shown |= other.update(cx, |other, cx| other.show_screen_picture(&server_id, image.clone(), cx));
                }
                if !self.show_screen_picture(&server_id, image.clone(), cx) && !shown {
                    cx.drop_image(image, None);
                }
            }
            Note::NeedsKeyframe(server_id) => self.screen_input(&server_id, ScreenInput::Keyframe),
        }
    }

    /// Shows the picture of the server's screen where this window watches it. Whether it does.
    fn show_screen_picture(&mut self, server_id: &str, image: Arc<RenderImage>, cx: &mut Context<Self>) -> bool {
        if !self.screens.watched.contains_key(server_id) {
            return false;
        }
        self.screens.pictures.update(cx, |pictures, cx| pictures.show(server_id, image, cx));
        true
    }

    // Watching

    /// The view shows the server's screen at most `pixels` large.
    pub fn watch_screen(&mut self, viewer: EntityId, server_id: &str, pixels: (u32, u32), cx: &mut Context<Self>) {
        let watching = (server_id.to_string(), pixels);
        if self.screens.viewers.get(&viewer) == Some(&watching) {
            return;
        }
        self.screens.viewers.insert(viewer, watching);
        self.sync_screens(cx);
    }

    pub fn unwatch_screen(&mut self, viewer: EntityId, cx: &mut Context<Self>) {
        if self.screens.viewers.remove(&viewer).is_some() {
            self.sync_screens(cx);
        }
    }

    /// Tells the core what is watched now, and stops what no view shows a moment later.
    fn sync_screens(&mut self, cx: &mut Context<Self>) {
        let wanted = self.screens.wanted();
        for (server_id, size) in &wanted {
            if self.screens.watched.get(server_id) == Some(size) {
                continue;
            }
            self.screens.watched.insert(server_id.clone(), *size);
            self.send(watch_command(server_id, true, *size));
        }
        let unwanted = self.screens.watched.keys().any(|server_id| !wanted.contains_key(server_id));
        if !unwanted || self.screens.stopping.is_some() {
            return;
        }
        self.screens.stopping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STOP_AFTER).await;
            let _ = this.update(cx, |store, cx| {
                store.screens.stopping = None;
                store.stop_unwatched_screens(cx);
                cx.notify();
            });
        }));
    }

    fn stop_unwatched_screens(&mut self, cx: &mut Context<Self>) {
        let wanted = self.screens.wanted();
        let unwanted: Vec<String> =
            self.screens.watched.keys().filter(|server_id| !wanted.contains_key(*server_id)).cloned().collect();
        for server_id in unwanted {
            self.screens.watched.remove(&server_id);
            self.forget_screen(&server_id, cx);
            self.send(watch_command(&server_id, false, (0, 0)));
        }
    }

    fn forget_screen(&mut self, server_id: &str, cx: &mut Context<Self>) {
        self.screens.shown.remove(server_id);
        self.screens.lock_asks.remove(server_id);
        self.screens.unlocking.remove(server_id);
        stream::reset(server_id);
        self.screens.pictures.update(cx, |pictures, cx| pictures.forget(server_id, cx));
    }

    /// Starts the screen again after it failed.
    pub fn retry_screen(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let Some(&size) = self.screens.watched.get(server_id) else { return };
        self.send(watch_command(server_id, false, (0, 0)));
        self.forget_screen(server_id, cx);
        self.send(watch_command(server_id, true, size));
    }

    // What the server says

    pub(super) fn apply_screen(&mut self, screen: ScreenView) {
        let server_id = screen.screen_id.clone();
        if !self.screens.watched.contains_key(&server_id) {
            return;
        }
        if screen.status == ScreenStatus::NeedsUnlock {
            self.screens.lock_asks.insert(server_id.clone(), screen.refused);
            let kept = self.screens.credentials.get(&server_id).filter(|kept| !kept.password.is_empty()).cloned();
            if screen.refused {
                if self.screens.unlocking.remove(&server_id)
                    && let Some(kept) = self.screens.credentials.get_mut(&server_id)
                {
                    kept.password.clear();
                }
            } else if let Some(kept) = kept.filter(|_| !self.screens.unlocking.contains(&server_id)) {
                self.screens.unlocking.insert(server_id.clone());
                self.screen_input(&server_id, ScreenInput::Unlock { user: kept.user, password: kept.password });
            }
        } else if !screen.locked || screen.status == ScreenStatus::Failed {
            self.screens.lock_asks.remove(&server_id);
            self.screens.unlocking.remove(&server_id);
        }
        self.screens.shown.insert(server_id, screen);
    }

    /// What the user does to the screen, while a view shows it.
    pub fn screen_input(&mut self, server_id: &str, input: ScreenInput) {
        if !self.screens.watched.contains_key(server_id) {
            return;
        }
        let (server, bot_id) = screen_parts(server_id);
        self.send(Command::ScreenInput { server_id: server.to_string(), bot_id: bot_id.map(String::from), input });
    }

    /// Copies here what was copied on a watched screen's server.
    pub(super) fn apply_screen_clipboard(&mut self, server_id: String, text: String, cx: &mut App) {
        if !self.screens.watched.contains_key(&server_id) {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.screens.shared_clipboard.insert(server_id, text);
    }

    /// Copies on the screen what was copied here since the screen last had it, so the server
    /// pastes it: before a shortcut or a click goes to it.
    pub fn share_clipboard(&mut self, server_id: &str, cx: &App) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        self.copy_to_screen(server_id, text);
    }

    fn copy_to_screen(&mut self, server_id: &str, text: String) {
        let shared = self.screens.shared_clipboard.get(server_id) == Some(&text);
        if shared || text.len() > MAX_CLIPBOARD || !self.screens.watched.contains_key(server_id) {
            return;
        }
        self.screen_input(server_id, ScreenInput::Clipboard { text: text.clone() });
        self.screens.shared_clipboard.insert(server_id.to_string(), text);
    }

    /// Types the text copied on this device on the screen, each line break as Return, and copies
    /// it there too.
    pub fn paste_to_screen(&mut self, server_id: &str, cx: &App) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        self.copy_to_screen(server_id, text.clone());
        for (index, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
            if index > 0 {
                for down in [true, false] {
                    self.screen_input(server_id, ScreenInput::Key { code: "Enter".into(), down });
                }
            }
            if !line.is_empty() {
                self.screen_input(server_id, ScreenInput::Text { text: line.into() });
            }
        }
    }

    /// Unlocks the Mac's lock screen, and keeps the user and password for the next time.
    pub fn unlock_screen(&mut self, server_id: &str, user: String, password: String) {
        self.screens
            .credentials
            .insert(server_id.to_string(), Credentials { user: user.clone(), password: password.clone() });
        self.screens.unlocking.insert(server_id.to_string());
        self.screen_input(server_id, ScreenInput::Unlock { user, password });
    }

    /// The form to unlock the lock screen shows: the kept password was refused, or there is none.
    pub fn screen_asks_to_unlock(&self, server_id: &str) -> bool {
        let Some(refused) = self.screens.lock_asks.get(server_id) else { return false };
        *refused || !self.screens.unlocking.contains(server_id)
    }

    pub fn screen_unlock_refused(&self, server_id: &str) -> bool {
        self.screens.lock_asks.get(server_id) == Some(&true)
    }

    /// The user the lock screen was last unlocked as, to fill in.
    pub fn screen_user(&self, server_id: &str) -> String {
        self.screens.credentials.get(server_id).map(|kept| kept.user.clone()).unwrap_or_default()
    }

    // Where it shows

    /// The open thread's server can show its screen, in the panel's Screen tab.
    pub fn shows_screen(&self) -> bool {
        let Some(target) = self.panel_target() else { return false };
        self.server(Some(&target.server_id)).is_some_and(|server| server.screen.is_some())
    }

    /// Why the server's screen can't be shown, when it can't.
    pub fn screen_unavailable(&self, screen_id: &str) -> Option<String> {
        let (server_id, bot_id) = screen_parts(screen_id);
        let Some(server) = self.server(Some(server_id)).filter(|server| server.connected()) else {
            return Some("Your server isn't connected.".into());
        };
        let name = &server.short_name;
        if bot_id.is_some() {
            return None;
        }
        match &server.screen {
            None => Some(format!("{name} can't show its screen.")),
            Some(ScreenState::Ready { .. }) => None,
            Some(ScreenState::NeedsPermissions { .. }) => Some(
                server
                    .screen_setup
                    .as_ref()
                    .map_or_else(|| format!("{name} can't show its screen."), |setup| setup.message.clone()),
            ),
            Some(ScreenState::Unavailable { message, .. }) => Some(message.clone()),
            Some(ScreenState::Other) => Some("Update Motile to see this server's screen.".into()),
        }
    }

    /// Whether the screen floats over the thread.
    pub fn is_screen_floating(&self, key: &str) -> bool {
        self.screens.floats.contains(key)
    }

    pub fn screen_float_spot(&self) -> Option<Spot> {
        self.screens.float_spot
    }

    fn change_floats(&mut self, change: impl FnOnce(&mut HashSet<String>)) {
        change(&mut self.screens.floats);
        let saved = self.screens.floats.clone();
        self.prefs.set(FLOATS_KEY, saved);
    }

    pub fn close_screen_float(&mut self, key: &str) {
        if !self.is_screen_floating(key) {
            return;
        }
        self.change_floats(|floats| {
            floats.remove(key);
        });
    }

    /// Keeps where the box was moved to: its size, and how far it is from the room's nearest corner.
    pub fn place_screen_float(&mut self, frame: Rect, room: Rect) {
        if room.width <= 0. || room.height <= 0. {
            return;
        }
        let spot = Spot::new(frame, room);
        self.screens.float_spot = Some(spot);
        self.prefs.set(FLOAT_SPOT_KEY, spot);
    }

    /// Moves the server's screen from its tab to a box floating over the thread. The panel goes
    /// with it when that was all it had.
    pub fn float_screen(&mut self) {
        let Some(target) = self.panel_target() else { return };
        if self.panel_screen_id().as_ref() != Some(&target.server_id) {
            return;
        }
        let key = target.key;
        self.remove_screen_tab();
        self.change_floats(|floats| {
            floats.insert(key);
        });
    }

    /// Shows the open thread's server's screen over the whole window, to work in.
    pub fn open_full_screen(&mut self) {
        self.screens.full_screen = self.panel_screen_id();
    }

    /// Takes the server's screen out of the panel, to be shown elsewhere.
    pub fn remove_screen_tab(&mut self) {
        self.close_tab(&PanelTab::Screen);
        if self.right_panel.is_open && self.panel_tabs().is_blank() {
            self.set_panel_open(false);
        }
    }

    /// Shows the open thread's server's screen in a window of its own above the other apps, and
    /// takes it out of the place it was in.
    pub fn pop_out_screen(&mut self, from: ScreenPlace, cx: &mut Context<Self>) {
        let (Some(target), Some(screen_id)) = (self.panel_target(), self.panel_screen_id()) else { return };
        match from {
            ScreenPlace::Tab => self.remove_screen_tab(),
            ScreenPlace::Float => self.close_screen_float(&target.key),
            ScreenPlace::Window | ScreenPlace::FullScreen => {}
        }
        let store = cx.entity();
        cx.defer(move |cx| crate::screen::window::open(store, screen_id, cx));
    }
}
