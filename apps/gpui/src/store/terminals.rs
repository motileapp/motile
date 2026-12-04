//! The threads' terminals: what the core says of each one a view shows, which the views draw from,
//! the terminals this app opened and those the threads listed, and closing them.

use std::collections::{HashMap, HashSet, VecDeque};

use gpui_kit::*;
use motile_core::api::Command;
use motile_core::terminal::{TerminalStatus, TerminalView};
use motile_protocol::terminal::{Cursor, HISTORY_LINES, Line, Modes, ScreenChange, TerminalInput};

use super::Store;
use crate::panel::state::{PanelTab, PanelTabs};

/// A terminal as far as the server has said: its history and its screen, one line under the other.
#[derive(Clone, Debug)]
pub struct TerminalScreen {
    pub status: TerminalStatus,
    pub message: Option<String>,
    pub cols: u16,
    pub history: VecDeque<Line>,
    pub screen: Vec<Line>,
    pub cursor: Cursor,
    pub title: String,
    pub modes: Modes,
    /// How many lines ever went into the history, which a view scrolled up keeps its place by.
    pub appended: u64,
    /// How many lines were cut from the history's front, so that a place in the lines lasts.
    pub dropped: u64,
    /// Goes up when the lines start again, which ends a selection.
    pub generation: u64,
    /// The server has sent the lines.
    pub shown: bool,
}

impl Default for TerminalScreen {
    fn default() -> Self {
        Self {
            status: TerminalStatus::Connecting,
            message: None,
            cols: 0,
            history: VecDeque::new(),
            screen: Vec::new(),
            cursor: Cursor::default(),
            title: String::new(),
            modes: Modes::default(),
            appended: 0,
            dropped: 0,
            generation: 0,
            shown: false,
        }
    }
}

impl TerminalScreen {
    /// Takes in what changed. The first change after the terminal was opened has all of it.
    pub fn apply(&mut self, change: ScreenChange) {
        self.shown = true;
        if let Some((cols, rows)) = change.size {
            self.cols = cols;
            self.screen = vec![Line::default(); rows as usize];
            self.generation += 1;
        }
        if let Some(history) = change.history {
            self.history = history.into();
            self.generation += 1;
        }
        self.appended += change.scrolled.len() as u64;
        self.history.extend(change.scrolled);
        while self.history.len() > HISTORY_LINES {
            self.history.pop_front();
            self.dropped += 1;
        }
        for changed in change.rows {
            if let Some(line) = self.screen.get_mut(changed.row as usize) {
                *line = changed.line;
            }
        }
        if let Some(cursor) = change.cursor {
            self.cursor = cursor;
        }
        if let Some(title) = change.title {
            self.title = title;
        }
        if let Some(modes) = change.modes {
            self.modes = modes;
        }
    }

    /// The history's lines and the screen's.
    pub fn len(&self) -> usize {
        self.history.len() + self.screen.len()
    }

    pub fn line(&self, index: usize) -> Option<&Line> {
        match index.checked_sub(self.history.len()) {
            None => self.history.get(index),
            Some(row) => self.screen.get(row),
        }
    }

    /// A program like vim or less has the screen, or one takes the pointer: a scroll goes to it.
    pub fn scrolls_program(&self) -> bool {
        self.modes.alternate_screen || self.modes.mouse
    }
}

/// The terminals the views draw, which only those views watch, so that the window isn't drawn
/// again for each change.
#[derive(Default)]
pub struct TerminalBook {
    pub screens: HashMap<String, TerminalScreen>,
}

/// A terminal a view shows: where it is, under which tabs, and the size the view shows it at.
struct Watched {
    viewer: EntityId,
    server_id: String,
    thread_id: String,
    key: String,
    size: (u16, u16),
}

/// A terminal whose closing waits for the user to say it may end the program that runs in it.
#[derive(Clone, Debug)]
pub struct ClosingTerminal {
    pub key: String,
    pub server_id: String,
    pub thread_id: String,
    pub terminal_id: String,
    pub program: String,
}

pub struct Terminals {
    pub book: Entity<TerminalBook>,
    /// The terminals opened here that no thread has listed yet, which watching starts.
    created: HashSet<String>,
    /// Every terminal a thread has listed since the app started. One that isn't listed any more
    /// was closed or ended, and its tab goes.
    seen: HashSet<String>,
    /// What each terminal called itself last, for its tab.
    titles: HashMap<String, String>,
    watched: HashMap<String, Watched>,
    pub closing: Option<ClosingTerminal>,
    /// The terminal just opened, which takes the keyboard once it shows.
    focus: Option<String>,
}

impl Terminals {
    pub fn new(cx: &mut App) -> Self {
        Self {
            book: cx.new(|_| TerminalBook::default()),
            created: HashSet::new(),
            seen: HashSet::new(),
            titles: HashMap::new(),
            watched: HashMap::new(),
            closing: None,
            focus: None,
        }
    }
}

/// The thread's tabs with its terminals as it lists them: those that were closed or ended go, and
/// those opened elsewhere are added at the end.
pub fn sync_terminal_tabs(tabs: &mut PanelTabs, listed: &[String], seen: &HashSet<String>) {
    tabs.tabs.retain(|tab| match tab.terminal() {
        Some(id) => !seen.contains(id) || listed.iter().any(|listed| listed == id),
        None => true,
    });
    for id in listed {
        let tab = PanelTab::Terminal(id.clone());
        if !tabs.tabs.contains(&tab) {
            tabs.tabs.push(tab);
        }
    }
}

impl Store {
    /// The open thread's server keeps terminals.
    pub fn offers_terminals(&self) -> bool {
        let Some(target) = self.panel_target() else { return false };
        self.server(Some(&target.server_id)).is_some_and(|server| server.terminals)
    }

    /// Why a terminal can't be opened here, when it can't.
    pub fn terminal_unavailable(&self) -> Option<String> {
        let target = self.panel_target()?;
        let server = self.server(Some(&target.server_id))?;
        if !server.connected() {
            return Some("Your server isn't connected.".into());
        }
        if target.thread_id.is_some() {
            return None;
        }
        if server.protocol_version < 48 {
            return Some(format!("Update {} to open a terminal before the thread starts.", server.short_name));
        }
        target.awaits_worktree.then(|| "Available once the thread's worktree is made.".into())
    }

    /// The thread's tabs as its terminals are now.
    pub(crate) fn sync_terminals(&self, tabs: &mut PanelTabs) {
        let Some(thread_id) = self.panel_target().and_then(|target| target.thread_id) else { return };
        let listed = self.threads.get(&thread_id).map(|thread| thread.terminals.clone()).unwrap_or_default();
        sync_terminal_tabs(tabs, &listed, &self.terminals.seen);
    }

    /// Notes the terminals a thread lists, which started where they were opened.
    pub(super) fn note_terminals(&mut self, listed: &[String]) {
        for id in listed {
            self.terminals.created.remove(id);
            self.terminals.seen.insert(id.clone());
        }
    }

    /// What the terminal's tab is called: what it calls itself, or "Terminal".
    pub fn terminal_title(&self, terminal_id: &str) -> String {
        let title = self.terminals.titles.get(terminal_id).filter(|title| !title.is_empty());
        title.cloned().unwrap_or_else(|| "Terminal".into())
    }

    /// Opens a new terminal of the open thread, in a tab, which starts it.
    pub fn open_terminal_tab(&mut self) {
        let id = uuid::Uuid::new_v4().to_string().to_lowercase();
        self.terminals.created.insert(id.clone());
        self.terminals.focus = Some(id.clone());
        self.right_panel.keyboard_asked += 1;
        self.open_tab(PanelTab::Terminal(id));
    }

    /// Whether the terminal was just opened, and takes the keyboard, once.
    pub fn takes_keyboard(&mut self, terminal_id: &str) -> bool {
        self.terminals.focus.take_if(|id| id == terminal_id).is_some()
    }

    // Watching

    /// The view shows the open thread's terminal `size` large.
    pub fn watch_terminal(&mut self, viewer: EntityId, terminal_id: &str, size: (u16, u16)) {
        let Some(target) = self.panel_target() else { return };
        let thread_id = target.terminal_owner();
        if let Some(watched) = self.terminals.watched.get_mut(terminal_id) {
            watched.viewer = viewer;
            if watched.size == size {
                return;
            }
            watched.size = size;
        } else {
            let watched = Watched {
                viewer,
                server_id: target.server_id.clone(),
                thread_id: thread_id.clone(),
                key: target.key,
                size,
            };
            self.terminals.watched.insert(terminal_id.to_string(), watched);
        }
        self.send(Command::WatchTerminal {
            server_id: target.server_id,
            thread_id,
            terminal_id: terminal_id.to_string(),
            on: true,
            cols: size.0,
            rows: size.1,
            create: self.terminals.created.contains(terminal_id),
            project_id: target.thread_id.is_none().then_some(target.project_id),
        });
    }

    /// The view no longer shows the terminal, which stops it being sent.
    pub fn unwatch_terminal(&mut self, viewer: EntityId, terminal_id: &str, cx: &mut App) {
        if !self.terminals.watched.get(terminal_id).is_some_and(|watched| watched.viewer == viewer) {
            return;
        }
        let Some(watched) = self.terminals.watched.remove(terminal_id) else { return };
        self.send(Command::WatchTerminal {
            server_id: watched.server_id,
            thread_id: watched.thread_id,
            terminal_id: terminal_id.to_string(),
            on: false,
            cols: 0,
            rows: 0,
            create: false,
            project_id: None,
        });
        self.terminals.book.update(cx, |book, cx| {
            book.screens.remove(terminal_id);
            cx.notify();
        });
    }

    /// What the user does to the terminal, while a view shows it.
    pub fn terminal_input(&mut self, terminal_id: &str, input: TerminalInput) {
        if !self.terminals.watched.contains_key(terminal_id) {
            return;
        }
        self.send(Command::TerminalInput { terminal_id: terminal_id.to_string(), input });
    }

    /// Takes in what the core says of a watched terminal. Whether the tabs change with it.
    pub(super) fn apply_terminal(&mut self, view: TerminalView, cx: &mut Context<Self>) -> bool {
        let id = view.terminal_id.clone();
        let Some(watched) = self.terminals.watched.get(&id) else { return false };
        // The shell ended: its tab goes, here and, as its thread no longer lists it, elsewhere.
        if view.status == TerminalStatus::Ended && view.message.is_none() {
            let key = watched.key.clone();
            let viewer = watched.viewer;
            self.unwatch_terminal(viewer, &id, cx);
            self.remove_tab_of(&key, &PanelTab::Terminal(id));
            return true;
        }
        let title = self.terminals.book.update(cx, |book, cx| {
            let screen = book.screens.entry(id.clone()).or_default();
            if view.status == TerminalStatus::Connecting {
                *screen = TerminalScreen::default();
            }
            screen.status = view.status;
            screen.message = view.message;
            if let Some(change) = view.change {
                screen.apply(change);
            }
            cx.notify();
            screen.title.clone()
        });
        if self.terminals.titles.get(&id) == Some(&title) {
            return false;
        }
        self.terminals.titles.insert(id, title);
        true
    }

    // Closing

    /// Closes the terminal's tab and ends its shell. One that runs a program asks first.
    pub fn close_terminal_tab(&mut self, terminal_id: &str) {
        let Some(target) = self.panel_target() else { return };
        let closing = ClosingTerminal {
            thread_id: target.terminal_owner(),
            key: target.key,
            server_id: target.server_id,
            terminal_id: terminal_id.to_string(),
            program: String::new(),
        };
        let command = Command::CloseTerminal {
            server_id: closing.server_id.clone(),
            thread_id: closing.thread_id.clone(),
            terminal_id: closing.terminal_id.clone(),
            force: false,
        };
        self.ask(command, move |store, reply, cx| {
            let busy = reply.as_ref().ok().and_then(|value| value["busy"].as_str()).map(str::to_string);
            match busy {
                Some(program) => store.terminals.closing = Some(ClosingTerminal { program, ..closing }),
                // A server that can't be reached keeps the terminal, which comes back as its thread lists it.
                None => store.remove_tab_of(&closing.key, &PanelTab::Terminal(closing.terminal_id)),
            }
            cx.notify();
        });
    }

    /// Ends the terminal the user was asked about, and closes its tab.
    pub fn close_terminal_now(&mut self) {
        let Some(closing) = self.terminals.closing.take() else { return };
        self.send(Command::CloseTerminal {
            server_id: closing.server_id,
            thread_id: closing.thread_id,
            terminal_id: closing.terminal_id.clone(),
            force: true,
        });
        self.remove_tab_of(&closing.key, &PanelTab::Terminal(closing.terminal_id));
    }

    /// Ends the terminals of the tabs that close all at once, whatever runs in them.
    pub(crate) fn end_terminals(&mut self, closed: &[PanelTab]) {
        let Some(target) = self.panel_target() else { return };
        for terminal_id in closed.iter().filter_map(PanelTab::terminal) {
            self.send(Command::CloseTerminal {
                server_id: target.server_id.clone(),
                thread_id: target.terminal_owner(),
                terminal_id: terminal_id.to_string(),
                force: true,
            });
        }
    }

    /// Ends the terminals a draft opened, which its thread would have had.
    pub(super) fn close_draft_terminals(&mut self, key: &str, server_id: &str) {
        for terminal_id in self.terminals_of(key) {
            self.send(Command::CloseTerminal {
                server_id: server_id.to_string(),
                thread_id: key.to_string(),
                terminal_id,
                force: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use motile_protocol::terminal::{HISTORY_LINES, Line, RowChange, Run, ScreenChange};

    use super::{TerminalScreen, sync_terminal_tabs};
    use crate::panel::state::{PanelTab, PanelTabs};

    fn line(text: &str) -> Line {
        Line { runs: vec![Run { col: 0, text: text.into(), ..Run::default() }], wrapped: false }
    }

    fn texts(screen: &TerminalScreen) -> Vec<String> {
        (0..screen.len()).map(|index| screen.line(index).unwrap().text()).collect()
    }

    #[test]
    fn a_change_is_applied_to_the_lines() {
        let mut screen = TerminalScreen::default();
        screen.apply(ScreenChange {
            size: Some((10, 2)),
            history: Some(vec![line("old")]),
            rows: vec![RowChange { row: 0, line: line("$ ls") }],
            title: Some("zsh".into()),
            ..ScreenChange::default()
        });
        assert_eq!(texts(&screen), vec!["old", "$ ls", ""]);
        assert_eq!((screen.cols, screen.title.as_str()), (10, "zsh"));

        screen.apply(ScreenChange {
            scrolled: vec![line("$ ls")],
            rows: vec![RowChange { row: 0, line: line("a b") }, RowChange { row: 1, line: line("$ ") }],
            ..ScreenChange::default()
        });
        assert_eq!(texts(&screen), vec!["old", "$ ls", "a b", "$ "]);
        assert_eq!(screen.appended, 1);

        screen.apply(ScreenChange { size: Some((20, 1)), history: Some(vec![]), ..ScreenChange::default() });
        assert_eq!(texts(&screen), vec![""]);
    }

    #[test]
    fn the_history_keeps_its_last_lines() {
        let mut screen = TerminalScreen::default();
        let scrolled = (0..HISTORY_LINES + 3).map(|index| line(&index.to_string())).collect();
        screen.apply(ScreenChange { scrolled, ..ScreenChange::default() });
        assert_eq!(screen.history.len(), HISTORY_LINES);
        assert_eq!((screen.dropped, screen.history[0].text()), (3, "3".to_string()));
    }

    #[test]
    fn tabs_follow_the_terminals_the_thread_lists() {
        let tab = |id: &str| PanelTab::Terminal(id.into());
        let mut tabs =
            PanelTabs { tabs: vec![PanelTab::Diff, tab("closed"), tab("new"), tab("kept")], ..PanelTabs::default() };
        let seen: HashSet<String> = ["closed", "kept", "elsewhere"].map(String::from).into();
        sync_terminal_tabs(&mut tabs, &["kept".into(), "elsewhere".into()], &seen);
        assert_eq!(tabs.tabs, vec![PanelTab::Diff, tab("new"), tab("kept"), tab("elsewhere")]);
    }
}
