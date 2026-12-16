//! What the right panel shows: whether it is open, the tabs each thread has in it, and what the
//! tabs of the open thread show.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::render::agents::AgentView;
use motile_protocol::wire::{Change, DiffScope, FileKind, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::{Store, preferences};
use crate::transcript::model::TurnChange;

pub const WIDTHS: (f32, f32) = (340., 900.);
/// Why a draft without a project has no files, changes or pull requests to show yet.
pub const NO_FOLDER_YET: &str = "A thread without a project gets its folder once you send its first message.";

/// A tab of the panel beside the thread.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "snake_case")]
pub enum PanelTab {
    Diff,
    /// The folder's files, to open one.
    Files,
    /// One file, by its path in the folder.
    File(String),
    /// What one turn changed in one file, by the item that ended the turn.
    Change {
        turn: String,
        path: String,
    },
    /// The agents the thread's agent has started, and what one of them did.
    Agents,
    /// The images and videos of the thread.
    Media,
    /// A bot's `MEMORY.md`.
    Memory,
    /// What a bot does by itself, on a schedule or when something changes.
    Routines,
    /// The programs a bot keeps apart from its chat.
    Pages,
    /// The bot's chat, beside its page that is open.
    Chat,
    /// The bots of a group chat.
    Members,
    /// The screen of the thread's server, live, to watch and control.
    Screen,
    /// The pull request of the branch the thread works on.
    PullRequest,
    /// Another pull request of the repository, by its number.
    PullRequestNumber(u64),
    /// The repository's pull requests.
    PullRequests,
    /// The repository's runs of GitHub Actions.
    Actions,
    /// One run, by its id, titled with its workflow and number.
    ActionRun {
        id: u64,
        title: String,
    },
    /// The issues of the Linear workspace the server is connected to, or how to connect it.
    Linear,
    /// One issue of a workspace, by its id there, titled with its identifier.
    LinearIssue {
        workspace: String,
        id: String,
        identifier: String,
    },
    /// The issues of the Ricrac workspace the server is connected to, or how to connect it.
    Ricrac,
    /// One issue of a Ricrac workspace, by its id there, titled with its identifier.
    RicracIssue {
        workspace: String,
        id: String,
        identifier: String,
    },
    /// A side chat of the thread, by its thread: one that started, or one that waits for its first
    /// message. Empty, it is what the launcher offers to start one.
    SideChat(String),
    /// A shell of the thread on its server, by the terminal's id. Empty, it is what the launcher
    /// offers to open one.
    Terminal(String),
    /// A tab that offers what there is to open. A thread can have several, told apart by number.
    Blank(u32),
}

impl PanelTab {
    /// What the launcher offers to start a side chat with.
    pub const NEW_SIDE_CHAT: PanelTab = PanelTab::SideChat(String::new());
    /// What the launcher offers to open a terminal with.
    pub const NEW_TERMINAL: PanelTab = PanelTab::Terminal(String::new());

    /// A group chat's tabs, always open in this order.
    pub fn group() -> Vec<PanelTab> {
        vec![PanelTab::Members, PanelTab::Media]
    }

    pub fn id(&self) -> String {
        match self {
            PanelTab::SideChat(id) if id.is_empty() => "side_chat".into(),
            PanelTab::SideChat(id) => format!("side_chat:{id}"),
            PanelTab::Terminal(id) if id.is_empty() => "terminal".into(),
            PanelTab::Terminal(id) => format!("terminal:{id}"),
            PanelTab::Blank(number) => format!("blank:{number}"),
            PanelTab::Diff => "diff".into(),
            PanelTab::Files => "files".into(),
            PanelTab::Agents => "agents".into(),
            PanelTab::Media => "media".into(),
            PanelTab::Memory => "memory".into(),
            PanelTab::Routines => "routines".into(),
            PanelTab::Pages => "pages".into(),
            PanelTab::Chat => "chat".into(),
            PanelTab::Members => "members".into(),
            PanelTab::Screen => "screen".into(),
            PanelTab::PullRequest => "pull_request".into(),
            PanelTab::PullRequestNumber(number) => format!("pull_request:{number}"),
            PanelTab::PullRequests => "pull_requests".into(),
            PanelTab::Actions => "actions".into(),
            PanelTab::ActionRun { id, .. } => format!("action_run:{id}"),
            PanelTab::Linear => "linear".into(),
            PanelTab::LinearIssue { id, .. } => format!("linear:{id}"),
            PanelTab::Ricrac => "ricrac".into(),
            PanelTab::RicracIssue { id, .. } => format!("ricrac:{id}"),
            PanelTab::File(path) => format!("file:{path}"),
            PanelTab::Change { path, .. } => format!("change:{path}"),
        }
    }

    /// It shows what is in the folder, which a thread without a project only has once it starts.
    pub fn looks_in_folder(&self) -> bool {
        matches!(self, PanelTab::Diff | PanelTab::Files | PanelTab::File(_) | PanelTab::Change { .. })
    }

    /// The side chat the tab shows.
    pub fn side_chat(&self) -> Option<&str> {
        match self {
            PanelTab::SideChat(id) if !id.is_empty() => Some(id),
            _ => None,
        }
    }

    /// The terminal the tab shows.
    pub fn terminal(&self) -> Option<&str> {
        match self {
            PanelTab::Terminal(id) if !id.is_empty() => Some(id),
            _ => None,
        }
    }

    pub fn blank_number(&self) -> Option<u32> {
        match self {
            PanelTab::Blank(number) => Some(*number),
            _ => None,
        }
    }

    /// The file a tab is about.
    pub fn path(&self) -> Option<&str> {
        match self {
            PanelTab::File(path) | PanelTab::Change { path, .. } => Some(path),
            _ => None,
        }
    }

    pub fn title(&self) -> String {
        match self {
            PanelTab::Diff => "Diff".into(),
            PanelTab::Files => "Files".into(),
            PanelTab::Agents => "Agents".into(),
            PanelTab::Media => "Media".into(),
            PanelTab::Memory => "Memory".into(),
            PanelTab::Routines => "Routines".into(),
            PanelTab::Pages => "Pages".into(),
            PanelTab::Chat => "Chat".into(),
            PanelTab::Members => "Members".into(),
            PanelTab::Screen => "Screen".into(),
            PanelTab::PullRequest => "Pull Request".into(),
            PanelTab::PullRequestNumber(number) => format!("PR #{number}"),
            PanelTab::PullRequests => "Pull Requests".into(),
            PanelTab::Actions => "Actions".into(),
            PanelTab::ActionRun { title, .. } => title.clone(),
            PanelTab::Linear => "Linear".into(),
            PanelTab::LinearIssue { identifier, .. } => identifier.clone(),
            PanelTab::Ricrac => "Ricrac".into(),
            PanelTab::RicracIssue { identifier, .. } => identifier.clone(),
            PanelTab::SideChat(_) => "Side Chat".into(),
            PanelTab::Terminal(_) => "Terminal".into(),
            PanelTab::Blank(_) => "New Tab".into(),
            PanelTab::File(path) | PanelTab::Change { path, .. } => crate::models::last_component(path),
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            PanelTab::Diff | PanelTab::Change { .. } => "diff",
            PanelTab::Files => "folder",
            PanelTab::Agents => "bot",
            PanelTab::Media => "images",
            PanelTab::Memory => "brain",
            PanelTab::Routines => "repeat",
            PanelTab::Pages => "layout-dashboard",
            PanelTab::Chat => "message-square",
            PanelTab::Members => "users",
            PanelTab::Screen => "monitor",
            PanelTab::PullRequest | PanelTab::PullRequestNumber(_) | PanelTab::PullRequests => "git-pull-request",
            PanelTab::Actions | PanelTab::ActionRun { .. } => "circle-play",
            PanelTab::Linear | PanelTab::LinearIssue { .. } => "linear",
            PanelTab::Ricrac | PanelTab::RicracIssue { .. } => "ricrac",
            PanelTab::SideChat(_) => "messages-square",
            PanelTab::Terminal(_) => "square-terminal",
            PanelTab::Blank(_) => "plus",
            PanelTab::File(path) => file_symbol(path),
        }
    }

    /// The letter that opens the launcher's row while the launcher has the keyboard.
    pub fn launcher_key(&self) -> Option<char> {
        match self {
            PanelTab::Agents => Some('a'),
            PanelTab::SideChat(_) => Some('s'),
            PanelTab::Files => Some('f'),
            PanelTab::Diff => Some('d'),
            PanelTab::PullRequest => Some('p'),
            PanelTab::PullRequests => Some('l'),
            PanelTab::Actions => Some('w'),
            PanelTab::Linear => Some('i'),
            PanelTab::Ricrac => Some('r'),
            PanelTab::Media => Some('m'),
            PanelTab::Screen => Some('c'),
            PanelTab::Terminal(_) => Some('t'),
            _ => None,
        }
    }
}

/// The tabs a thread has open in the panel.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct PanelTabs {
    pub tabs: Vec<PanelTab>,
    pub active: Option<PanelTab>,
    /// What the diff tab shows, once that was chosen.
    pub scope: Option<DiffScope>,
    /// The panel covers the thread.
    pub maximized: Option<bool>,
    /// The agent opened last from the agents tab, for as long as the tab is open.
    pub visited_agent: Option<String>,
    /// In a chat, the file or the change shown in its Files tab, or a group's Members tab.
    pub detail: Option<PanelDetail>,
}

impl PanelTabs {
    /// All there is is a blank tab, as before one was opened.
    pub fn is_blank(&self) -> bool {
        self.tabs.len() == 1 && self.tabs[0].blank_number().is_some()
    }

    /// Shows a file or a change in the chat's `home` tab, its back button going where the user was:
    /// the folder it was opened from, the tab that was open, or the chat when the panel wasn't open.
    /// One opened from the detail shown, as a file from a member's change, stays in its folder.
    pub fn show_detail(&mut self, tab: PanelTab, bot_id: Option<String>, home: PanelTab, was_open: bool) {
        let active = self.active.clone();
        let inherited =
            self.detail.as_ref().filter(|_| active.as_ref() == Some(&home)).and_then(|shown| shown.bot_id.clone());
        let bot_id = bot_id.or(inherited);
        let back = match &self.detail {
            Some(shown) if was_open && active.as_ref() == Some(&home) => shown.back.clone(),
            _ if !was_open => DetailBack::Chat,
            _ => match active {
                Some(active) if active != home || home != PanelTab::Files => DetailBack::Tab(active),
                _ => DetailBack::Files,
            },
        };
        self.detail = Some(PanelDetail { tab, bot_id, back });
        self.active = Some(home);
    }

    /// The panel closed: a way back to the chat would close the panel the detail opens in next.
    pub fn detail_closed(&mut self, home: PanelTab) {
        let Some(detail) = self.detail.as_mut().filter(|detail| detail.back == DetailBack::Chat) else { return };
        detail.back = if home == PanelTab::Files { DetailBack::Files } else { DetailBack::Tab(home) };
    }

    /// The tabs whose views are kept: the open ones, and the file or the change a chat shows.
    pub fn kept(&self) -> Vec<PanelTab> {
        self.tabs.iter().cloned().chain(self.detail.as_ref().map(|detail| detail.tab.clone())).collect()
    }

    /// Moves the tab to `index` among the others.
    pub fn move_tab(&mut self, tab: &PanelTab, index: usize) {
        let Some(from) = self.tabs.iter().position(|open| open == tab) else { return };
        let moved = self.tabs.remove(from);
        self.tabs.insert(index.min(self.tabs.len()), moved);
    }
}

/// A file or a change a chat shows in place of one of its tabs, since a chat's tabs are fixed.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PanelDetail {
    /// A file or a change, or the diff of a turn.
    pub tab: PanelTab,
    /// The member of a group chat whose home folder it is in.
    pub bot_id: Option<String>,
    /// Where its back button goes.
    pub back: DetailBack,
}

impl PanelDetail {
    /// The tabs a chat shows this way.
    pub fn shows(tab: &PanelTab) -> bool {
        matches!(tab, PanelTab::File(_) | PanelTab::Change { .. } | PanelTab::Diff)
    }
}

/// Where the back button of a chat's file or change goes.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "tab", rename_all = "snake_case")]
pub enum DetailBack {
    /// The folder's files, in the tab it is shown in.
    Files,
    /// Another of the chat's tabs, which was open when a chip opened it.
    Tab(PanelTab),
    /// The chat alone: the panel was closed when a chip opened it.
    Chat,
}

/// What a blank tab offers to open, in the order it offers them until the user moves them.
pub static LAUNCHER: [PanelTab; 12] = [
    PanelTab::Agents,
    PanelTab::NEW_SIDE_CHAT,
    PanelTab::Files,
    PanelTab::NEW_TERMINAL,
    PanelTab::Diff,
    PanelTab::PullRequest,
    PanelTab::PullRequests,
    PanelTab::Actions,
    PanelTab::Linear,
    PanelTab::Ricrac,
    PanelTab::Media,
    PanelTab::Screen,
];

/// A bot's tabs, in the order they open in until the user moves them, alike for every bot.
pub static BOT_TABS: [PanelTab; 7] = [
    PanelTab::Routines,
    PanelTab::Media,
    PanelTab::Pages,
    PanelTab::Agents,
    PanelTab::Screen,
    PanelTab::Memory,
    PanelTab::Files,
];

/// `defaults` in the order saved by their ids, as the launcher's rows or a bot's tabs. What is not
/// among them is dropped, and one the order lacks goes after the one before it in `defaults`, or first.
pub fn saved_order(defaults: &[PanelTab], saved: &[String]) -> Vec<PanelTab> {
    let mut order: Vec<PanelTab> = Vec::new();
    for id in saved {
        let Some(tab) = defaults.iter().find(|tab| tab.id() == *id) else { continue };
        if !order.contains(tab) {
            order.push(tab.clone());
        }
    }
    for (place, tab) in defaults.iter().enumerate() {
        if order.contains(tab) {
            continue;
        }
        let before = place.checked_sub(1).and_then(|before| order.iter().position(|kept| *kept == defaults[before]));
        order.insert(before.map_or(0, |before| before + 1), tab.clone());
    }
    order
}

/// Moves `row` to `index` among the `shown` rows without it: right before the shown row it lands
/// before, or right after the last. The hidden rows keep their places.
pub fn place_in_order(order: &mut Vec<PanelTab>, shown: &[PanelTab], row: &PanelTab, index: usize) {
    let others: Vec<&PanelTab> = shown.iter().filter(|tab| *tab != row).collect();
    let (anchor, after) = match others.get(index) {
        Some(anchor) => (*anchor, false),
        None => match others.last() {
            Some(last) => (*last, true),
            None => return,
        },
    };
    let Some(from) = order.iter().position(|tab| tab == row) else { return };
    let moved = order.remove(from);
    let Some(at) = order.iter().position(|tab| tab == anchor) else {
        order.insert(from, moved);
        return;
    };
    order.insert(if after { at + 1 } else { at }, moved);
}

/// The folder the panel looks into: the one the open thread works in, or the project's when a
/// thread is about to start there.
#[derive(Clone, PartialEq, Debug)]
pub struct PanelTarget {
    /// What its tabs are kept under: the thread, or the draft.
    pub key: String,
    pub server_id: String,
    pub project_id: String,
    pub thread_id: Option<String>,
    pub name: String,
    /// It has a folder to look into: a draft without a project has none until its thread starts.
    pub has_folder: bool,
    pub repository: bool,
    /// The thread works in a worktree of its own.
    pub worktree: bool,
    /// The thread will start in a worktree that isn't made yet, so the folder is still the project's.
    pub awaits_worktree: bool,
    /// The number of the pull request of the branch it works on, when there is one.
    pub pull_request: Option<u64>,
}

impl PanelTarget {
    /// What the server keeps the terminals under: the thread, or the draft whose thread takes them
    /// once it starts.
    pub fn terminal_owner(&self) -> String {
        self.thread_id.clone().unwrap_or_else(|| self.key.clone())
    }
}

#[derive(Clone, Debug)]
pub enum Loaded<T> {
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Loaded<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Loaded::Ready(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub folder: bool,
    #[serde(default)]
    pub ignored: bool,
}

/// A row of the files tab: a file or a folder, as deep as the folders above it.
#[derive(Clone, PartialEq, Debug)]
pub struct FileNode {
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub ignored: bool,
    pub depth: usize,
    pub open: bool,
}

/// What a line of a file's diff is, as the core says.
pub const UNCHANGED: u8 = 0;
pub const ADDED: u8 = 1;
pub const REMOVED: u8 = 2;
/// The heading of a hunk, or a note in place of the lines.
pub const NOTE: u8 = 3;

/// An image or a video a diff shows in place of a file's lines, by the blob git keeps it as.
#[derive(Clone, PartialEq, Debug)]
pub struct CodeMedia {
    pub blob: String,
    pub video: bool,
}

impl CodeMedia {
    /// What its picture is kept under.
    pub fn key(&self) -> String {
        format!("blob:{}", self.blob)
    }
}

/// A file of a diff, or a whole file, as lines to draw.
#[derive(Debug)]
pub struct CodeFile {
    pub path: String,
    /// Where a renamed file was.
    pub from: Option<String>,
    pub change: Option<Change>,
    pub added: u32,
    pub removed: u32,
    /// The image or the video it shows in place of lines.
    pub media: Option<CodeMedia>,
    pub lines: Vec<SharedString>,
    pub kinds: Vec<u8>,
    /// Each line's number in the file as it was and as it is, 0 where it isn't in that one.
    pub old: Vec<u32>,
    pub new: Vec<u32>,
    /// The length of the longest line, in columns.
    pub columns: usize,
    /// The highlighting of each line once it has arrived, as the core's span triples. It
    /// arrives after the lines, into the document the views already hold.
    spans: Mutex<Vec<Vec<u32>>>,
}

/// The lines of a file to bring into view and select, from the first to the last as the file
/// numbers them, and a count that goes up with every request.
#[derive(Clone, PartialEq, Debug)]
pub struct FileLines {
    pub path: String,
    pub first: u32,
    pub last: u32,
    pub count: u64,
}

/// A file with more lines than this starts closed in a diff.
pub const OPEN_UP_TO_LINES: usize = 1500;

#[derive(Deserialize)]
struct DiffFile {
    path: String,
    from: Option<String>,
    change: Change,
    added: u32,
    removed: u32,
    binary: bool,
    #[serde(default)]
    media: Option<FileKind>,
    #[serde(default)]
    blob: Option<String>,
    lines: Vec<String>,
    kinds: Vec<u8>,
    old: Vec<u32>,
    new: Vec<u32>,
}

/// How many columns a letter takes: two for what is wider than a letter.
pub fn letter_columns(character: char) -> usize {
    if (character as u32) < 0x2e80 { 1 } else { 2 }
}

/// How many columns a tab at `column` takes: up to the next stop, every four columns.
pub fn tab_columns(column: usize) -> usize {
    4 - column % 4
}

fn widest(lines: &[SharedString]) -> usize {
    lines
        .iter()
        .map(|line| {
            line.chars().fold(0, |column, character| {
                column + if character == '\t' { tab_columns(column) } else { letter_columns(character) }
            })
        })
        .max()
        .unwrap_or(0)
}

impl CodeFile {
    fn from_diff(file: DiffFile) -> Self {
        let media = match (file.media, file.blob) {
            (Some(kind @ (FileKind::Image | FileKind::Video)), Some(blob)) if !blob.is_empty() => {
                Some(CodeMedia { blob, video: kind == FileKind::Video })
            }
            _ => None,
        };
        if media.is_some() {
            return Self {
                path: file.path,
                from: file.from,
                change: Some(file.change),
                added: file.added,
                removed: file.removed,
                media,
                lines: Vec::new(),
                kinds: Vec::new(),
                old: Vec::new(),
                new: Vec::new(),
                columns: 0,
                spans: Mutex::default(),
            };
        }
        if file.lines.is_empty() {
            let note = if file.binary {
                "Binary file"
            } else if file.change == Change::Renamed {
                "Renamed without changes"
            } else {
                "Empty file"
            };
            return Self {
                path: file.path,
                from: file.from,
                change: Some(file.change),
                added: file.added,
                removed: file.removed,
                media: None,
                columns: note.len(),
                lines: vec![note.into()],
                kinds: vec![NOTE],
                old: vec![0],
                new: vec![0],
                spans: Mutex::default(),
            };
        }
        let lines: Vec<SharedString> = file.lines.into_iter().map(SharedString::from).collect();
        Self {
            path: file.path,
            from: file.from,
            change: Some(file.change),
            added: file.added,
            removed: file.removed,
            media: None,
            columns: widest(&lines),
            lines,
            kinds: file.kinds,
            old: file.old,
            new: file.new,
            spans: Mutex::default(),
        }
    }

    /// A whole file, every line as it is.
    pub fn whole(path: String, lines: Vec<String>) -> Self {
        let count = lines.len();
        let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        Self {
            path,
            from: None,
            change: None,
            added: 0,
            removed: 0,
            media: None,
            columns: widest(&lines),
            lines,
            kinds: vec![UNCHANGED; count],
            old: vec![0; count],
            new: (1..=count as u32).collect(),
            spans: Mutex::default(),
        }
    }

    pub fn kind(&self, line: usize) -> u8 {
        self.kinds.get(line).copied().unwrap_or(UNCHANGED)
    }

    pub fn spans(&self) -> MutexGuard<'_, Vec<Vec<u32>>> {
        self.spans.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Files to draw one under the other: the files of a diff, or one whole file. It is shared, not
/// copied: another one arrives as another `Arc`.
#[derive(Debug)]
pub struct CodeDocument {
    /// Names what it shows. A document with the same name takes the place of the one before it
    /// without the view moving.
    pub id: String,
    pub files: Vec<CodeFile>,
    pub truncated: bool,
    /// Every file is under a heading with its name, as in a diff.
    pub headed: bool,
    /// The largest line number of any file, and the length of the longest line, in columns.
    pub last_number: u32,
    pub columns: usize,
}

impl CodeDocument {
    pub fn new(id: String, files: Vec<CodeFile>, truncated: bool, headed: bool) -> Self {
        let last_number = files.iter().flat_map(|file| file.old.iter().chain(&file.new)).copied().max().unwrap_or(0);
        let columns = files.iter().map(|file| file.columns).max().unwrap_or(0);
        Self { id, files, truncated, headed, last_number, columns }
    }

    pub fn from_diff(value: Value, id: String) -> Self {
        let truncated = value["truncated"].as_bool().unwrap_or(false);
        let files: Vec<DiffFile> = serde_json::from_value(value["files"].clone()).unwrap_or_default();
        Self::new(id, files.into_iter().map(CodeFile::from_diff).collect(), truncated, true)
    }

    pub fn added(&self) -> u32 {
        self.files.iter().map(|file| file.added).sum()
    }

    pub fn removed(&self) -> u32 {
        self.files.iter().map(|file| file.removed).sum()
    }
}

/// What a pull request's diff shows besides its lines: which files the user has viewed, and the
/// lines that can have comments and those that have some.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CodeMarks {
    /// Each file's heading has a box to mark it viewed.
    pub viewable: bool,
    pub viewed: HashSet<String>,
    /// A line's number can be clicked to comment on it.
    pub commentable: bool,
    /// The lines with conversations or comments waiting, by file, by their index in it.
    pub marked: HashMap<String, HashSet<usize>>,
}

#[derive(Clone, Debug)]
pub enum FileContent {
    Text(Arc<CodeDocument>, bool),
    /// The image's file on this device.
    Image(PathBuf),
    /// The video's file on this device, which plays where it is.
    Video(PathBuf),
    Binary(u64),
}

/// Whether the answer is the text already shown, which then stays with its highlighting.
fn same(shown: Option<&Loaded<FileContent>>, answer: &FileContent) -> bool {
    let (Some(Loaded::Ready(FileContent::Text(old, old_cut))), FileContent::Text(new, new_cut)) = (shown, answer)
    else {
        return false;
    };
    let text = |document: &CodeDocument| {
        document.files.iter().map(|file| (file.kinds.clone(), file.lines.clone())).collect::<Vec<_>>()
    };
    old_cut == new_cut && text(old) == text(new)
}

fn read_file(answer: Value, path: &str, id: String) -> FileContent {
    match answer["kind"].as_str() {
        Some("text") => {
            let lines: Vec<String> = serde_json::from_value(answer["lines"].clone()).unwrap_or_default();
            let file = CodeFile::whole(path.to_string(), lines);
            let spans: Vec<Vec<u32>> = serde_json::from_value(answer["spans"].clone()).unwrap_or_default();
            if spans.len() == file.lines.len() {
                *file.spans() = spans;
            }
            let document = CodeDocument::new(id, vec![file], false, false);
            FileContent::Text(Arc::new(document), answer["truncated"].as_bool().unwrap_or(false))
        }
        Some(kind @ ("image" | "video")) => match answer["file"].as_str().filter(|file| !file.is_empty()) {
            Some(file) if kind == "video" => FileContent::Video(PathBuf::from(file)),
            Some(file) => FileContent::Image(PathBuf::from(file)),
            None => FileContent::Binary(answer["size"].as_u64().unwrap_or(0)),
        },
        _ => FileContent::Binary(answer["size"].as_u64().unwrap_or(0)),
    }
}

/// The panel beside the thread.
pub struct RightPanel {
    pub is_open: bool,
    pub tabs_by_key: BTreeMap<String, PanelTabs>,
    /// A count that goes up when the launcher is to take the keyboard.
    pub launcher_focus: u64,
    /// A count that goes up when the tab the panel newly shows takes the keyboard itself: a blank
    /// tab's launcher or a side chat's composer.
    pub keyboard_asked: u64,
    /// The turns of the open thread that changed files, the first one first.
    pub turns: Vec<TurnChange>,
    /// The agent whose transcript shows in the thread's place, read only.
    pub shown_agent: Option<String>,

    pub diff: Loaded<Arc<CodeDocument>>,
    /// The files of the diff that are closed, by path, shared with the view that draws them.
    pub collapsed: Rc<HashSet<String>>,
    /// The file of the diff to bring into view, and a count that goes up with every request.
    pub reveal: Option<(String, u64)>,
    /// The lines of a file's tab to bring into view and select.
    pub file_lines: Option<FileLines>,

    /// What each folder that was looked into has in it, by its path.
    pub listings: HashMap<String, Vec<FileEntry>>,
    pub open_folders: HashSet<String>,
    pub files_error: Option<String>,
    /// What the tabs of one file show: the file, or what a turn changed in it.
    pub contents: HashMap<PanelTab, Loaded<FileContent>>,
    /// Where the images and videos diffs show are on this device, by their blobs, once asked for.
    pub media_files: HashMap<String, Loaded<PathBuf>>,
    /// The tabs whose content is being read, whose button to read it again turns meanwhile.
    pub reading: HashSet<PanelTab>,

    /// The folder all of the above is of.
    shown: Option<PanelTarget>,
    shown_scope: Option<DiffScope>,
    diff_request: u64,
    file_requests: HashMap<u64, PanelTab>,
}

impl RightPanel {
    pub fn new(is_open: bool, tabs_by_key: BTreeMap<String, PanelTabs>) -> Self {
        Self {
            is_open,
            tabs_by_key,
            launcher_focus: 0,
            keyboard_asked: 0,
            turns: Vec::new(),
            shown_agent: None,
            diff: Loaded::Loading,
            collapsed: Rc::default(),
            reveal: None,
            file_lines: None,
            listings: HashMap::new(),
            open_folders: HashSet::new(),
            files_error: None,
            contents: HashMap::new(),
            media_files: HashMap::new(),
            reading: HashSet::new(),
            shown: None,
            shown_scope: None,
            diff_request: 0,
            file_requests: HashMap::new(),
        }
    }

    /// The rows of the files tab: every folder that is open with what is in it.
    pub fn nodes(&self) -> Vec<FileNode> {
        let mut nodes = Vec::new();
        self.list_nodes("", 0, &mut nodes);
        nodes
    }

    fn list_nodes(&self, folder: &str, depth: usize, nodes: &mut Vec<FileNode>) {
        for entry in self.listings.get(folder).into_iter().flatten() {
            let path = if folder.is_empty() { entry.name.clone() } else { format!("{folder}/{}", entry.name) };
            let open = entry.folder && self.open_folders.contains(&path);
            nodes.push(FileNode {
                path: path.clone(),
                name: entry.name.clone(),
                folder: entry.folder,
                ignored: entry.ignored,
                depth,
                open,
            });
            if open {
                self.list_nodes(&path, depth + 1, nodes);
            }
        }
    }

    /// Forgets what was shown when the folder is another one than before.
    fn look_into(&mut self, target: &PanelTarget) {
        if self.shown.as_ref() == Some(target) {
            return;
        }
        let same_folder = self.shown.as_ref().is_some_and(|shown| shown.key == target.key);
        self.shown = Some(target.clone());
        // What is read for another target never answers here.
        self.reading.clear();
        if same_folder {
            return;
        }
        self.shown_scope = None;
        self.diff = Loaded::Loading;
        self.collapsed = Rc::default();
        self.listings.clear();
        self.open_folders.clear();
        self.files_error = None;
        self.contents.clear();
        self.file_requests.clear();
    }
}

fn target_request(target: &PanelTarget) -> (String, Option<String>) {
    (target.project_id.clone(), target.thread_id.clone())
}

impl Store {
    /// Forgets what every tab showed, the pull requests' too, when the folder is another one
    /// than before.
    pub(crate) fn look_into(&mut self, target: &PanelTarget) {
        self.right_panel.look_into(target);
        self.look_at_pull_requests(target);
    }

    fn panel_key(&self) -> Option<String> {
        self.panel_target().map(|target| target.key)
    }

    /// The thread's tabs. There is always one: a blank one when none was opened.
    pub fn panel_tabs(&self) -> PanelTabs {
        let mut tabs =
            self.panel_key().and_then(|key| self.right_panel.tabs_by_key.get(&key).cloned()).unwrap_or_default();
        if let Some(fixed) = self.chat_tabs() {
            tabs.tabs = fixed;
            if tabs.active.as_ref().is_some_and(|active| !tabs.tabs.contains(active)) {
                tabs.active = None;
            }
            tabs.active = tabs.active.or_else(|| tabs.tabs.first().cloned());
            return tabs;
        }
        tabs.tabs.retain(|tab| tab.integration().is_none_or(|integration| self.is_on(integration)));
        self.sync_terminals(&mut tabs);
        if tabs.active.as_ref().is_some_and(|active| !tabs.tabs.contains(active)) {
            tabs.active = None;
        }
        if tabs.tabs.is_empty() {
            tabs.tabs = vec![PanelTab::Blank(0)];
        }
        if tabs.active.is_none() {
            tabs.active = tabs.tabs.first().cloned();
        }
        tabs
    }

    fn change_tabs(&mut self, change: impl FnOnce(&mut PanelTabs)) {
        let Some(key) = self.panel_key() else { return };
        let mut tabs = self.panel_tabs();
        change(&mut tabs);
        if !tabs.tabs.contains(&PanelTab::Agents) {
            tabs.visited_agent = None;
        }
        let untouched = tabs.is_blank() && tabs.scope.is_none() && tabs.maximized.is_none();
        if untouched {
            self.right_panel.tabs_by_key.remove(&key);
        } else {
            self.right_panel.tabs_by_key.insert(key, tabs);
        }
        self.save_panel_tabs();
    }

    /// What the first window's panel has open, for the next launch.
    pub(crate) fn save_panel_tabs(&mut self) {
        if !self.primary {
            return;
        }
        let saved = self.right_panel.tabs_by_key.clone();
        self.prefs.set("panel.tabs", saved);
    }

    pub fn set_panel_open(&mut self, open: bool) {
        let opens = open && !self.right_panel.is_open;
        self.right_panel.is_open = open;
        self.prefs.set("panel.open", open);
        if !open {
            let home = self.detail_home();
            self.change_tabs(|tabs| {
                tabs.maximized = None;
                tabs.detail_closed(home);
            });
        }
        if opens {
            self.show_pull_request_if_blank();
            if self.panel_tabs().active.as_ref().is_some_and(|tab| tab.blank_number().is_some()) {
                self.ask_launcher_focus();
            }
        }
    }

    fn ask_launcher_focus(&mut self) {
        self.right_panel.launcher_focus += 1;
        self.right_panel.keyboard_asked += 1;
    }

    /// A thread with a pull request is most likely looked into for it, so a panel that opens on
    /// its blank tab shows it.
    pub fn show_pull_request_if_blank(&mut self) {
        let has_pull_request = self.panel_target().is_some_and(|target| target.pull_request.is_some());
        if !self.panel_tabs().is_blank() || !has_pull_request || self.pull_requests_unavailable().is_some() {
            return;
        }
        self.open_tab(PanelTab::PullRequest);
    }

    /// Shows the tab, opening it and the panel when they aren't. It takes the place of the blank
    /// tab it is opened from.
    pub fn open_tab(&mut self, tab: PanelTab) {
        if self.chat_open() && PanelDetail::shows(&tab) {
            return self.open_detail(tab, None);
        }
        if let Some(key) = self.panel_key().filter(|_| tab == PanelTab::Screen) {
            self.close_screen_float(&key);
        }
        self.change_tabs(|tabs| {
            let blank =
                tabs.tabs.iter().position(|open| Some(open) == tabs.active.as_ref() && open.blank_number().is_some());
            if tabs.tabs.contains(&tab) {
                if let Some(blank) = blank {
                    tabs.tabs.remove(blank);
                }
            } else if let Some(blank) = blank {
                tabs.tabs[blank] = tab.clone();
            } else {
                tabs.tabs.push(tab.clone());
            }
            tabs.active = Some(tab);
        });
        self.set_panel_open(true);
    }

    /// Adds a blank tab, whose launcher takes the keyboard. A hidden panel that only has its blank
    /// tab just opens.
    pub fn open_blank_tab(&mut self) {
        if self.chat_open() {
            return self.set_panel_open(true);
        }
        self.ask_launcher_focus();
        if !self.right_panel.is_open && self.panel_tabs().is_blank() {
            self.set_panel_open(true);
            return;
        }
        self.change_tabs(|tabs| {
            let next = tabs.tabs.iter().filter_map(PanelTab::blank_number).max().map_or(0, |number| number + 1);
            let tab = PanelTab::Blank(next);
            tabs.tabs.push(tab.clone());
            tabs.active = Some(tab);
        });
        self.set_panel_open(true);
    }

    /// Shows the bot's chat beside its open page.
    pub fn show_chat(&mut self) {
        self.change_tabs(|tabs| tabs.active = Some(PanelTab::Chat));
        self.set_panel_open(true);
    }

    /// Shows the tab. A chat's tab that shows a file or a change goes back to what it shows itself.
    pub fn activate_tab(&mut self, tab: PanelTab) {
        let tabs = self.panel_tabs();
        if self.chat_open() && tabs.active.as_ref() == Some(&tab) && tabs.detail.is_some() {
            return self.show_files();
        }
        self.change_tabs(|tabs| tabs.active = Some(tab));
    }

    /// The tab a chat shows its files and changes in: a bot's Files, a group chat's Members.
    pub fn detail_home(&self) -> PanelTab {
        if self.selected_group().is_some() { PanelTab::Members } else { PanelTab::Files }
    }

    /// The file or the change the open chat's panel shows, while its tab for them is the one open.
    pub fn shown_detail(&self) -> Option<PanelDetail> {
        if !self.chat_open() {
            return None;
        }
        let tabs = self.panel_tabs();
        tabs.detail.filter(|_| tabs.active == Some(self.detail_home()))
    }

    /// The tab whose content the panel shows: the open one, or the file or the change a chat shows
    /// in its place.
    pub fn shown_panel_tab(&self) -> Option<PanelTab> {
        self.shown_detail().map(|detail| detail.tab).or_else(|| self.panel_tabs().active)
    }

    /// Shows a file or a change in the chat's tab for them. Its back button goes where the user
    /// was: the folder it was opened from, the tab that was open, or the chat.
    pub fn open_detail(&mut self, tab: PanelTab, bot_id: Option<String>) {
        let (home, was_open) = (self.detail_home(), self.right_panel.is_open);
        self.change_tabs(|tabs| tabs.show_detail(tab, bot_id, home, was_open));
        self.set_panel_open(true);
    }

    /// Leaves the file or the change for where its back button goes.
    pub fn leave_detail(&mut self) {
        let Some(detail) = self.panel_tabs().detail else { return };
        self.change_tabs(|tabs| {
            tabs.detail = None;
            if let DetailBack::Tab(tab) = &detail.back {
                tabs.active = Some(tab.clone());
            }
        });
        match detail.back {
            DetailBack::Chat => self.set_panel_open(false),
            DetailBack::Files if self.detail_home() == PanelTab::Files => self.reveal_detail(&detail),
            _ => {}
        }
    }

    /// Leaves the file or the change for the folder's files, with the file's folder open, or for
    /// a group chat's members.
    pub fn show_files(&mut self) {
        let Some(detail) = self.panel_tabs().detail else { return };
        self.change_tabs(|tabs| tabs.detail = None);
        if self.detail_home() == PanelTab::Files {
            self.reveal_detail(&detail);
        }
    }

    fn reveal_detail(&mut self, detail: &PanelDetail) {
        if let Some(path) = detail.tab.path() {
            self.reveal_in_files(path);
        }
    }

    /// Opens the folders the file is in, so that the files tab shows it.
    pub fn reveal_in_files(&mut self, path: &str) {
        if path.starts_with('/') || path.starts_with('~') {
            return;
        }
        for folder in folders_of(path) {
            if !self.right_panel.open_folders.contains(&folder) {
                self.toggle_folder(&folder);
            }
        }
    }

    /// Moves the tab to `index` among the others. The tab shown stays the one shown.
    pub fn move_tab(&mut self, tab: &PanelTab, index: usize) {
        self.change_tabs(|tabs| tabs.move_tab(tab, index));
    }

    /// The rows a blank tab shows, in the order the user put them.
    pub fn launcher_rows(&self) -> Vec<PanelTab> {
        let extended = self.pull_requests_extended();
        let screen = self.shows_screen();
        let terminals = self.offers_terminals();
        let shows = |tab: &PanelTab| match tab {
            PanelTab::PullRequests => extended,
            PanelTab::Screen => screen,
            PanelTab::Terminal(_) => terminals,
            tab => tab.integration().is_none_or(|integration| self.is_on(integration)),
        };
        self.launcher().into_iter().filter(|tab| shows(tab)).collect()
    }

    /// The order of a blank tab's rows, hidden ones too.
    fn launcher(&self) -> Vec<PanelTab> {
        saved_order(&LAUNCHER, &self.saved_ids(preferences::PANEL_LAUNCHER))
    }

    /// The ids of an order of tabs saved in the preference `name`.
    pub(crate) fn saved_ids(&self, name: &str) -> Vec<String> {
        let saved: Vec<Value> = self.preferences.get(name).unwrap_or_default();
        saved.iter().filter_map(Value::as_str).map(String::from).collect()
    }

    /// Moves the launcher's row to `index` among the rows it shows without it.
    pub fn move_launcher_row(&mut self, row: &PanelTab, index: usize) {
        let shown = self.launcher_rows();
        let mut order = self.launcher();
        place_in_order(&mut order, &shown, row, index);
        let saved: Vec<String> = order.iter().map(PanelTab::id).collect();
        self.set_preference(preferences::PANEL_LAUNCHER, saved);
    }

    /// Shows the tab `offset` places from the active one, wrapping around the ends.
    pub fn activate_tab_offset(&mut self, offset: isize) {
        let tabs = self.panel_tabs();
        if !self.right_panel.is_open || tabs.tabs.len() < 2 {
            return;
        }
        let Some(index) = tabs.active.as_ref().and_then(|active| tabs.tabs.iter().position(|tab| tab == active)) else {
            return;
        };
        let count = tabs.tabs.len() as isize;
        let next = ((index as isize + offset) % count + count) % count;
        self.activate_tab(tabs.tabs[next as usize].clone());
    }

    /// Closes the tab. The one beside it is shown in its place.
    pub fn close_tab(&mut self, tab: &PanelTab) {
        if self.chat_open() {
            return;
        }
        self.change_tabs(|tabs| {
            let Some(index) = tabs.tabs.iter().position(|open| open == tab) else { return };
            tabs.tabs.remove(index);
            if tabs.active.as_ref() != Some(tab) {
                return;
            }
            tabs.active =
                if tabs.tabs.is_empty() { None } else { Some(tabs.tabs[index.min(tabs.tabs.len() - 1)].clone()) };
        });
        self.right_panel.contents.remove(tab);
        self.drop_side_chat_draft(tab);
    }

    /// Closes the tab as the user asks to: a terminal's ends its shell, asking first when a
    /// program runs in it.
    pub fn close_tab_asking(&mut self, tab: &PanelTab) {
        match tab.terminal() {
            Some(terminal_id) => self.close_terminal_tab(terminal_id),
            None => self.close_tab(tab),
        }
    }

    /// Closes the tab of the thread or the draft whose tabs are kept under `key`, shown or not.
    pub fn remove_tab_of(&mut self, key: &str, tab: &PanelTab) {
        if self.panel_key().as_deref() == Some(key) {
            return self.close_tab(tab);
        }
        let Some(tabs) = self.right_panel.tabs_by_key.get_mut(key) else { return };
        let Some(index) = tabs.tabs.iter().position(|open| open == tab) else { return };
        tabs.tabs.remove(index);
        if tabs.active.as_ref() == Some(tab) {
            tabs.active = tabs.tabs.get(index.min(tabs.tabs.len().saturating_sub(1))).cloned();
        }
        self.save_panel_tabs();
    }

    /// Shows `new` in the place of `old`, or only shows it where it is already open.
    pub fn replace_tab(&mut self, old: &PanelTab, new: PanelTab) {
        self.change_tabs(|tabs| {
            let Some(index) = tabs.tabs.iter().position(|open| open == old) else { return };
            if tabs.tabs.contains(&new) {
                tabs.tabs.remove(index);
            } else {
                tabs.tabs[index] = new.clone();
            }
            tabs.active = Some(new);
        });
        self.right_panel.contents.remove(old);
        self.drop_side_chat_draft(old);
    }

    pub fn close_other_tabs(&mut self, tab: &PanelTab) {
        if self.chat_open() {
            return;
        }
        let closed: Vec<PanelTab> = self.panel_tabs().tabs.into_iter().filter(|open| open != tab).collect();
        self.end_terminals(&closed);
        self.change_tabs(|tabs| {
            tabs.tabs = vec![tab.clone()];
            tabs.active = Some(tab.clone());
        });
    }

    pub fn close_all_tabs(&mut self) {
        if self.chat_open() {
            return;
        }
        self.end_terminals(&self.panel_tabs().tabs);
        self.change_tabs(|tabs| {
            tabs.tabs.clear();
            tabs.active = None;
        });
    }

    /// What ⌘W does while the panel is open: closes its tab, or hides it when all it has is a
    /// blank one. `false` when the panel is hidden.
    pub fn close_active_tab(&mut self) -> bool {
        if !self.right_panel.is_open {
            return false;
        }
        let tabs = self.panel_tabs();
        let Some(active) = tabs.active.clone().filter(|_| !tabs.is_blank() && !self.chat_open()) else {
            self.set_panel_open(false);
            return true;
        };
        self.close_tab_asking(&active);
        true
    }

    /// The panel covers the thread, so the window shows the sidebar and the panel.
    pub fn panel_maximized(&self) -> bool {
        self.right_panel.is_open && self.panel_tabs().maximized == Some(true)
    }

    /// A panel that has no folder to show stays beside the thread.
    pub fn can_maximize_panel(&self) -> bool {
        self.right_panel.is_open && self.panel_key().is_some()
    }

    pub fn toggle_panel_maximized(&mut self) {
        if !self.can_maximize_panel() {
            return;
        }
        let maximized = !self.panel_maximized();
        self.change_tabs(|tabs| tabs.maximized = maximized.then_some(true));
        if maximized {
            // The composer is behind the panel now, and must not take what is typed.
            self.blur_composer += 1;
        }
    }

    /// The tabs a draft had go to the thread it became.
    pub fn move_tabs(&mut self, draft_key: &str, thread_key: &str) {
        let Some(tabs) = self.right_panel.tabs_by_key.remove(draft_key) else { return };
        self.right_panel.tabs_by_key.insert(thread_key.to_string(), tabs);
        if self.right_panel.shown.as_ref().is_some_and(|shown| shown.key == draft_key) {
            self.right_panel.shown = None;
        }
    }

    pub fn forget_tabs(&mut self, key: &str) {
        self.right_panel.tabs_by_key.remove(key);
    }

    /// The terminals open in the tabs kept under the key.
    pub fn terminals_of(&self, key: &str) -> Vec<String> {
        let tabs = self.right_panel.tabs_by_key.get(key).map(|tabs| tabs.tabs.as_slice()).unwrap_or_default();
        tabs.iter().filter_map(PanelTab::terminal).map(str::to_string).collect()
    }

    // What the panel can show here

    /// Why no pull request can be shown here, when none can.
    pub fn pull_requests_unavailable(&self) -> Option<String> {
        let target = self.panel_target()?;
        let server = self.server(Some(&target.server_id))?;
        if let Some(note) = self.removed_note(&server.id) {
            return Some(note);
        }
        if !target.has_folder {
            return Some(NO_FOLDER_YET.into());
        }
        if server.protocol_version < 8 {
            return Some(format!("Update {} to see pull requests here.", server.short_name));
        }
        (!target.repository).then(|| "This folder isn't a git repository.".to_string())
    }

    /// Why the thread's pull request tab has nothing to show here, when it hasn't.
    pub fn pull_request_unavailable(&self) -> Option<String> {
        let target = self.panel_target()?;
        self.pull_requests_unavailable()
            .or_else(|| target.pull_request.is_none().then(|| "This branch has no pull request yet.".to_string()))
    }

    /// The server lists, links, edits and watches pull requests, and reviews their lines.
    pub fn pull_requests_extended(&self) -> bool {
        let Some(target) = self.panel_target() else { return false };
        self.server(Some(&target.server_id)).is_some_and(|server| server.protocol_version >= 9)
    }

    /// Opens the pull request in a tab: the thread's own tab when it is the thread's.
    pub fn show_pull_request_tab(&mut self, number: u64, target: &PanelTarget) {
        let tab = if Some(number) == target.pull_request {
            PanelTab::PullRequest
        } else {
            PanelTab::PullRequestNumber(number)
        };
        self.open_tab(tab);
    }

    // Agents

    /// Shows what the agent did that the tool call started in the thread's place, read only.
    pub fn show_agent(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(thread_id) = self.transcript.read(cx).thread_id.clone() else { return };
        self.leave_agent(cx);
        self.right_panel.shown_agent = Some(id.clone());
        let live = self.transcript.read(cx).live;
        self.agent_transcript.update(cx, |transcript, _| transcript.begin(Some(thread_id.clone()), live, false));
        self.agents_changed(cx);
        self.send(Command::OpenAgent { thread_id, agent_id: id });
    }

    /// Marks the agent as the one opened last, before it is opened and the tabs may be another thread's.
    pub fn visit_agent(&mut self, id: String) {
        self.change_tabs(|tabs| tabs.visited_agent = Some(id));
    }

    /// The agent the open thread's agent started that shows in the thread's place.
    pub fn shown_agent(&self) -> Option<&AgentView> {
        let id = self.right_panel.shown_agent.as_ref()?;
        self.agents.iter().find(|agent| &agent.id == id)
    }

    /// Goes back from the agent shown to the thread.
    pub fn show_agents(&mut self, cx: &mut Context<Self>) {
        self.leave_agent(cx);
        if self.right_panel.shown_agent.take().is_none() {
            return;
        }
        let thread_id = self.agent_transcript.read(cx).thread_id.clone();
        if let Some(thread_id) = thread_id {
            self.send(Command::CloseAgent { thread_id });
        }
        self.agent_transcript.update(cx, |transcript, _| transcript.begin(None, false, false));
    }

    fn leave_agent(&mut self, cx: &mut Context<Self>) {
        let Some(agent_id) = self.right_panel.shown_agent.clone() else { return };
        let Some(thread_id) = self.agent_transcript.read(cx).thread_id.clone() else { return };
        self.keep_place(thread_id, Some(agent_id), cx);
    }

    /// The shown agent's transcript says that it works for as long as it does.
    pub fn agents_changed(&mut self, cx: &mut Context<Self>) {
        use crate::models::AgentViewExt;
        let Some(agent) = self.shown_agent() else { return };
        let activity = crate::models::Activity {
            running: agent.working(),
            started_at: Some(agent.started_at),
            ..Default::default()
        };
        self.agent_transcript.update(cx, |transcript, _| {
            if transcript.activity != activity {
                transcript.set_activity(activity);
            }
        });
    }

    // Diff

    /// What the diff tab shows: what was chosen, or the turn's work as far as it is known.
    pub fn diff_scope(&self, target: &PanelTarget) -> DiffScope {
        if let Some(chosen) = self.panel_tabs().scope.filter(|chosen| self.can_show(chosen, target)) {
            return chosen;
        }
        if target.worktree { DiffScope::Branch } else { DiffScope::Uncommitted }
    }

    /// A turn that is no longer known, or a pull request the folder no longer has, isn't shown.
    fn can_show(&self, scope: &DiffScope, target: &PanelTarget) -> bool {
        match scope {
            DiffScope::Turn { item_id } => self.right_panel.turns.iter().any(|turn| &turn.id == item_id),
            DiffScope::PullRequest { number } => {
                Some(*number) == target.pull_request
                    || self.pull_requests.shown_page(target).is_some_and(|page| page.number == *number)
            }
            DiffScope::Commit { .. } | DiffScope::Uncommitted | DiffScope::Branch => true,
        }
    }

    pub fn choose_diff_scope(&mut self, scope: DiffScope) {
        self.change_tabs(|tabs| tabs.scope = Some(scope));
    }

    /// Opens the diff tab on `scope`, with the file at `path` in view.
    pub fn show_diff(&mut self, scope: Option<DiffScope>, revealing: Option<String>) {
        if let Some(scope) = scope {
            self.choose_diff_scope(scope);
        }
        if let Some(path) = revealing {
            let count = self.right_panel.reveal.as_ref().map_or(0, |reveal| reveal.1) + 1;
            self.right_panel.reveal = Some((path, count));
        }
        self.open_tab(PanelTab::Diff);
    }

    /// Opens the file in its tab, with its lines from `lines.0` to `lines.1` in view and selected.
    /// In a group chat it is in the home folder of the member `bot_id`.
    pub fn show_file(&mut self, path: String, lines: Option<(u32, u32)>, bot_id: Option<String>) {
        if let Some((first, last)) = lines {
            let count = self.right_panel.file_lines.as_ref().map_or(0, |lines| lines.count) + 1;
            self.right_panel.file_lines = Some(FileLines { path: path.clone(), first, last, count });
        }
        if !self.chat_open() {
            return self.open_tab(PanelTab::File(path));
        }
        self.open_detail(PanelTab::File(path), bot_id);
    }

    /// Opens what the turn changed in the file in a tab of its own. A file has one such tab,
    /// which shows the turn that was asked for last.
    pub fn show_change(&mut self, turn: String, path: String) {
        let tab = PanelTab::Change { turn, path };
        let mut replaced = None;
        self.change_tabs(|tabs| {
            let Some(index) = tabs.tabs.iter().position(|open| open.id() == tab.id()) else { return };
            if tabs.tabs[index] == tab {
                return;
            }
            replaced = Some(tabs.tabs[index].clone());
            tabs.tabs[index] = tab.clone();
        });
        if let Some(replaced) = replaced {
            self.right_panel.contents.remove(&replaced);
        }
        self.open_tab(tab);
    }

    /// What the diff's menu and a change's tab call the turn.
    pub fn turn_name(&self, id: &str) -> String {
        let turns = &self.right_panel.turns;
        let Some(turn) = turns.iter().find(|turn| turn.id == id) else { return "Earlier Turn".into() };
        if Some(&turn.id) == turns.last().map(|last| &last.id) {
            return "Latest Turn".into();
        }
        format!("Turn at {}", crate::format::stamp(turn.at))
    }

    /// Asks the server for the diff. What is shown stays until the answer is there, unless it
    /// is of another folder or scope.
    pub fn load_diff(&mut self, target: &PanelTarget, scope: DiffScope) {
        self.look_into(target);
        if self.right_panel.shown_scope.as_ref() != Some(&scope) {
            self.right_panel.shown_scope = Some(scope.clone());
            self.right_panel.diff = Loaded::Loading;
            self.right_panel.collapsed = Rc::default();
        }
        let (project_id, thread_id) = target_request(target);
        let id = format!("{}/{scope:?}", target.key);
        let fresh = self.right_panel.diff.value().is_none_or(|document| document.id != id);
        let target = target.clone();
        let command = Command::Diff {
            server_id: target.server_id.clone(),
            project_id,
            thread_id,
            scope: scope.clone(),
            path: None,
        };
        let read_id = id.clone();
        self.right_panel.reading.insert(PanelTab::Diff);
        self.right_panel.diff_request = self.ask_read(
            command,
            move |value| Arc::new(CodeDocument::from_diff(value, read_id)),
            move |store, result: Result<Arc<CodeDocument>, crate::store::CoreError>, _| {
                if store.right_panel.shown.as_ref() != Some(&target)
                    || store.right_panel.shown_scope.as_ref() != Some(&scope)
                {
                    return;
                }
                store.right_panel.reading.remove(&PanelTab::Diff);
                match result {
                    Ok(document) => {
                        if fresh {
                            let viewed = store.viewed_paths(&scope, &target);
                            store.right_panel.collapsed = Rc::new(
                                document
                                    .files
                                    .iter()
                                    .filter(|file| file.lines.len() > OPEN_UP_TO_LINES)
                                    .map(|file| file.path.clone())
                                    .chain(viewed)
                                    .collect(),
                            );
                        }
                        store.right_panel.diff = Loaded::Ready(document);
                    }
                    Err(error) => store.right_panel.diff = Loaded::Failed(error.into()),
                }
            },
        );
    }

    /// The files of the pull request the user has marked as viewed, which its diff shows closed.
    fn viewed_paths(&self, scope: &DiffScope, target: &PanelTarget) -> Vec<String> {
        let DiffScope::PullRequest { number } = scope else { return Vec::new() };
        let Some(page) = self.pull_requests.shown_page(target).filter(|page| page.number == *number) else {
            return Vec::new();
        };
        page.viewed.iter().filter(|file| file.viewed).map(|file| file.path.clone()).collect()
    }

    /// Marks the file viewed, or not, and closes or opens it in the diff with that.
    pub fn set_viewed(&mut self, path: &str, viewed: bool, target: &PanelTarget, number: u64) {
        if viewed {
            Rc::make_mut(&mut self.right_panel.collapsed).insert(path.to_string());
        } else {
            Rc::make_mut(&mut self.right_panel.collapsed).remove(path);
        }
        let edit = motile_protocol::wire::PullRequestEdit::Viewed { path: path.to_string(), viewed };
        self.pull_request_edit(edit, None, target, number);
    }

    pub fn toggle_collapsed(&mut self, path: &str) {
        let collapsed = Rc::make_mut(&mut self.right_panel.collapsed);
        if !collapsed.remove(path) {
            collapsed.insert(path.to_string());
        }
    }

    pub fn set_all_collapsed(&mut self, closed: bool) {
        let all = self.right_panel.diff.value().filter(|_| closed);
        self.right_panel.collapsed = Rc::new(
            all.map(|document| document.files.iter().map(|file| file.path.clone()).collect()).unwrap_or_default(),
        );
    }

    // Files

    /// Reads the folders that have been looked into again, the folder itself first.
    pub fn load_files(&mut self, target: &PanelTarget) {
        self.look_into(target);
        let mut folders: Vec<String> = self.right_panel.listings.keys().cloned().collect();
        if !folders.iter().any(String::is_empty) {
            folders.push(String::new());
        }
        folders.sort();
        for folder in folders {
            self.list_files_in(folder, target);
        }
    }

    pub fn toggle_folder(&mut self, path: &str) {
        if self.right_panel.open_folders.remove(path) {
            return;
        }
        self.right_panel.open_folders.insert(path.to_string());
        if self.right_panel.listings.contains_key(path) {
            return;
        }
        let Some(shown) = self.right_panel.shown.clone() else { return };
        self.list_files_in(path.to_string(), &shown);
    }

    fn list_files_in(&mut self, folder: String, target: &PanelTarget) {
        let (project_id, thread_id) = target_request(target);
        let request = Request::ListFiles { project_id, thread_id, path: folder.clone() };
        let target = target.clone();
        if folder.is_empty() {
            self.right_panel.reading.insert(PanelTab::Files);
        }
        self.request_then(&target.server_id.clone(), request, move |store, result, _| {
            if store.right_panel.shown.as_ref() != Some(&target) {
                return;
            }
            if folder.is_empty() {
                store.right_panel.reading.remove(&PanelTab::Files);
            }
            match result {
                Ok(answer) => {
                    let entries: Vec<FileEntry> = serde_json::from_value(answer["entries"].clone()).unwrap_or_default();
                    if store.right_panel.listings.get(&folder) != Some(&entries) {
                        store.right_panel.listings.insert(folder.clone(), entries);
                    }
                    if folder.is_empty() {
                        store.right_panel.files_error = None;
                    }
                }
                Err(error) => {
                    // A folder that has gone closes; only the folder itself says what went wrong.
                    store.right_panel.listings.remove(&folder);
                    store.right_panel.open_folders.remove(&folder);
                    if folder.is_empty() {
                        store.right_panel.files_error = Some(error.into());
                    }
                }
            }
        });
    }

    /// Asks the server for the file. What is shown of it stays until the answer is there, and a
    /// file that isn't shown yet shows as it was read ahead meanwhile.
    pub fn load_file(&mut self, path: &str, target: &PanelTarget) {
        let (project_id, thread_id) = target_request(target);
        let command = |cached| Command::File {
            server_id: target.server_id.clone(),
            project_id: project_id.clone(),
            thread_id: thread_id.clone(),
            path: path.to_string(),
            blob: None,
            cached,
        };
        let read = |path: &str| {
            let (path, id) = (path.to_string(), format!("{}/{path}", target.key));
            move |value| read_file(value, &path, id)
        };
        let tab = PanelTab::File(path.to_string());
        self.look_into(target);
        if !self.right_panel.contents.contains_key(&tab) {
            let (shown, tab) = (target.clone(), tab.clone());
            self.ask_read(command(true), read(path), move |store, result, _| {
                let Ok(content) = result else { return };
                let panel = &mut store.right_panel;
                if panel.shown.as_ref() != Some(&shown) || !matches!(panel.contents.get(&tab), Some(Loaded::Loading)) {
                    return;
                }
                panel.contents.insert(tab, Loaded::Ready(content));
            });
        }
        self.load_content(tab, command(false), target, read(path));
    }

    /// Fetches the image or the video a diff shows in place of the file's lines; its picture is
    /// decoded off the main thread once it is drawn.
    pub fn load_media(&mut self, path: &str, media: &CodeMedia, target: &PanelTarget) {
        if self.right_panel.media_files.contains_key(&media.blob) {
            return;
        }
        self.right_panel.media_files.insert(media.blob.clone(), Loaded::Loading);
        let (project_id, thread_id) = target_request(target);
        let command = Command::File {
            server_id: target.server_id.clone(),
            project_id,
            thread_id,
            path: path.to_string(),
            blob: Some(media.blob.clone()),
            cached: false,
        };
        let blob = media.blob.clone();
        self.ask(command, move |store, result, _| {
            let file = result.ok().and_then(|answer| answer["file"].as_str().map(PathBuf::from));
            let loaded = match file.filter(|file| !file.as_os_str().is_empty()) {
                Some(file) => Loaded::Ready(file),
                None => Loaded::Failed(String::new()),
            };
            store.right_panel.media_files.insert(blob, loaded);
        });
    }

    /// Opens the image or the video a diff shows in the viewer, once it is on this device.
    pub fn view_diff_media(&mut self, path: &str, media: &CodeMedia) {
        let Some(Loaded::Ready(file)) = self.right_panel.media_files.get(&media.blob) else { return };
        let viewed = crate::models::ViewedMedia {
            name: crate::models::last_component(path),
            video: media.video,
            source: crate::models::MediaSource::File(file.clone()),
            attachment: None,
            opens_at: None,
            pixels: None,
            shown_in: None,
        };
        self.view(vec![viewed], 0);
    }

    /// Asks the server for what the turn changed in the file.
    pub fn load_change(&mut self, turn: &str, path: &str, target: &PanelTarget) {
        let (project_id, thread_id) = target_request(target);
        let id = format!("{}/{turn}/{path}", target.key);
        let command = Command::Diff {
            server_id: target.server_id.clone(),
            project_id,
            thread_id,
            scope: DiffScope::Turn { item_id: turn.to_string() },
            path: Some(path.to_string()),
        };
        let tab = PanelTab::Change { turn: turn.to_string(), path: path.to_string() };
        self.load_content(tab, command, target, move |value| {
            let truncated = value["truncated"].as_bool().unwrap_or(false);
            FileContent::Text(Arc::new(CodeDocument::from_diff(value, id)), truncated)
        });
    }

    fn load_content(
        &mut self,
        tab: PanelTab,
        command: Command,
        target: &PanelTarget,
        read: impl FnOnce(Value) -> FileContent + Send + 'static,
    ) {
        self.look_into(target);
        self.right_panel.contents.entry(tab.clone()).or_insert(Loaded::Loading);
        let target = target.clone();
        let answered = tab.clone();
        self.right_panel.reading.insert(tab.clone());
        let request =
            self.ask_read(command, read, move |store, result: Result<FileContent, crate::store::CoreError>, _| {
                if store.right_panel.shown.as_ref() != Some(&target) {
                    return;
                }
                store.right_panel.reading.remove(&answered);
                let loaded = match result {
                    Ok(content) if same(store.right_panel.contents.get(&answered), &content) => return,
                    Ok(content) => Loaded::Ready(content),
                    Err(error) => Loaded::Failed(error.into()),
                };
                store.right_panel.contents.insert(answered, loaded);
            });
        self.right_panel.file_requests.retain(|_, requested| requested != &tab);
        self.right_panel.file_requests.insert(request, tab);
    }

    /// The highlighting of what a request answered with has arrived.
    pub fn colour_code(&mut self, request: u64, file: usize, lines: Vec<Vec<u32>>) {
        let panel = &self.right_panel;
        let document = if request == panel.diff_request {
            panel.diff.value()
        } else if let Some(tab) = panel.file_requests.get(&request) {
            match panel.contents.get(tab) {
                Some(Loaded::Ready(FileContent::Text(document, _))) => Some(document),
                _ => None,
            }
        } else {
            None
        };
        let Some(code) = document.and_then(|document| document.files.get(file)) else { return };
        if code.lines.len() != lines.len() {
            return;
        }
        *code.spans() = lines;
    }
}

/// The folders a file is in, the outermost first.
fn folders_of(path: &str) -> Vec<String> {
    path.match_indices('/').map(|(end, _)| path[..end].to_string()).filter(|folder| !folder.is_empty()).collect()
}

/// The symbol a file is shown with, by what its name ends in.
pub fn file_symbol(path: &str) -> &'static str {
    let extension =
        Path::new(path).extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "bmp" | "tiff" | "ico" | "svg" => "image",
        "mp4" | "mov" | "m4v" | "webm" => "circle-play",
        "md" | "markdown" | "txt" | "rst" => "file-text",
        "json" | "yaml" | "yml" | "toml" | "xml" | "plist" | "lock" => "braces",
        "sh" | "bash" | "zsh" | "fish" => "terminal",
        "" => "file",
        _ => "code",
    }
}

#[cfg(test)]
mod tests {
    use super::{BOT_TABS, DetailBack, LAUNCHER, PanelTab, PanelTabs, folders_of, place_in_order, saved_order};

    fn ids(order: &[PanelTab]) -> Vec<String> {
        order.iter().map(PanelTab::id).collect()
    }

    fn saved(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn a_moved_tab_lands_at_its_index_among_the_others_and_the_active_one_stays() {
        let mut tabs = PanelTabs {
            tabs: vec![PanelTab::Diff, PanelTab::Files, PanelTab::Agents, PanelTab::Blank(0)],
            active: Some(PanelTab::Files),
            ..Default::default()
        };
        tabs.move_tab(&PanelTab::Diff, 2);
        assert_eq!(tabs.tabs, vec![PanelTab::Files, PanelTab::Agents, PanelTab::Diff, PanelTab::Blank(0)]);
        tabs.move_tab(&PanelTab::Blank(0), 0);
        assert_eq!(tabs.tabs, vec![PanelTab::Blank(0), PanelTab::Files, PanelTab::Agents, PanelTab::Diff]);
        tabs.move_tab(&PanelTab::Files, 9);
        assert_eq!(tabs.tabs, vec![PanelTab::Blank(0), PanelTab::Agents, PanelTab::Diff, PanelTab::Files]);
        assert_eq!(tabs.active, Some(PanelTab::Files));
    }

    #[test]
    fn a_saved_launcher_order_drops_unknown_rows_and_puts_missing_ones_after_their_neighbour() {
        let order =
            saved_order(&LAUNCHER, &saved(&["ricrac", "gone", "diff", "files", "diff", "linear", "pull_request"]));
        assert_eq!(
            ids(&order),
            saved(&[
                "agents",
                "side_chat",
                "ricrac",
                "media",
                "screen",
                "diff",
                "files",
                "terminal",
                "linear",
                "pull_request",
                "pull_requests",
                "actions"
            ])
        );
    }

    #[test]
    fn a_launcher_row_moves_among_the_shown_rows_and_the_hidden_ones_keep_their_places() {
        let shown: Vec<PanelTab> =
            LAUNCHER.iter().filter(|tab| !matches!(tab, PanelTab::PullRequests | PanelTab::Linear)).cloned().collect();

        let mut order = LAUNCHER.to_vec();
        place_in_order(&mut order, &shown, &PanelTab::Ricrac, 0);
        assert_eq!(
            ids(&order),
            saved(&[
                "ricrac",
                "agents",
                "side_chat",
                "files",
                "terminal",
                "diff",
                "pull_request",
                "pull_requests",
                "actions",
                "linear",
                "media",
                "screen"
            ])
        );

        let mut order = LAUNCHER.to_vec();
        place_in_order(&mut order, &shown, &PanelTab::Agents, 7);
        assert_eq!(
            ids(&order),
            saved(&[
                "side_chat",
                "files",
                "terminal",
                "diff",
                "pull_request",
                "pull_requests",
                "actions",
                "linear",
                "ricrac",
                "agents",
                "media",
                "screen"
            ])
        );

        let mut order = LAUNCHER.to_vec();
        place_in_order(&mut order, &shown, &PanelTab::Agents, 6);
        assert_eq!(
            ids(&order),
            saved(&[
                "side_chat",
                "files",
                "terminal",
                "diff",
                "pull_request",
                "pull_requests",
                "actions",
                "linear",
                "agents",
                "ricrac",
                "media",
                "screen"
            ])
        );

        let mut order = LAUNCHER.to_vec();
        place_in_order(&mut order, &shown, &PanelTab::Files, 2);
        assert_eq!(order, LAUNCHER.to_vec());
    }

    #[test]
    fn a_side_chat_tab_is_kept_by_its_thread_and_the_launcher_s_one_by_none() {
        let tabs = PanelTabs {
            tabs: vec![PanelTab::SideChat("s1".into()), PanelTab::Files],
            active: Some(PanelTab::SideChat("s1".into())),
            ..Default::default()
        };
        let kept = serde_json::to_value(&tabs).unwrap();
        assert_eq!(kept["active"], serde_json::json!({ "kind": "side_chat", "path": "s1" }));
        assert_eq!(serde_json::from_value::<PanelTabs>(kept).unwrap(), tabs);
        assert_eq!(tabs.tabs[0].side_chat(), Some("s1"));
        assert_eq!((PanelTab::NEW_SIDE_CHAT.id(), PanelTab::NEW_SIDE_CHAT.side_chat()), ("side_chat".into(), None));
    }

    #[test]
    fn a_bot_s_tabs_start_in_their_order_and_its_screen_keeps_its_place_where_it_is_hidden() {
        let order = saved_order(&BOT_TABS, &[]);
        assert_eq!(ids(&order), saved(&["routines", "media", "pages", "agents", "screen", "memory", "files"]));
        let shown: Vec<PanelTab> = order.iter().filter(|tab| **tab != PanelTab::Screen).cloned().collect();

        let mut moved = order.clone();
        place_in_order(&mut moved, &shown, &PanelTab::Files, 0);
        assert_eq!(ids(&moved), saved(&["files", "routines", "media", "pages", "agents", "screen", "memory"]));

        let mut moved = order.clone();
        place_in_order(&mut moved, &shown, &PanelTab::Routines, 5);
        assert_eq!(ids(&moved), saved(&["media", "pages", "agents", "screen", "memory", "files", "routines"]));
    }

    fn file(path: &str) -> PanelTab {
        PanelTab::File(path.into())
    }

    fn chat(active: PanelTab) -> PanelTabs {
        PanelTabs { tabs: BOT_TABS.to_vec(), active: Some(active), ..Default::default() }
    }

    #[test]
    fn a_chat_s_file_goes_back_to_where_it_was_opened_from() {
        let mut closed = chat(PanelTab::Memory);
        closed.show_detail(file("AGENTS.md"), None, PanelTab::Files, false);
        assert_eq!(closed.active, Some(PanelTab::Files));
        assert_eq!(closed.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Chat));

        let mut on_memory = chat(PanelTab::Memory);
        on_memory.show_detail(file("AGENTS.md"), None, PanelTab::Files, true);
        assert_eq!(on_memory.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Tab(PanelTab::Memory)));

        let mut in_files = chat(PanelTab::Files);
        in_files.show_detail(file("notes/a.md"), None, PanelTab::Files, true);
        assert_eq!(in_files.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Files));

        // Another file opened over the one shown keeps the way back of the first.
        on_memory.show_detail(file("MEMORY.md"), None, PanelTab::Files, true);
        let detail = on_memory.detail.as_ref().unwrap();
        assert_eq!((&detail.tab, &detail.back), (&file("MEMORY.md"), &DetailBack::Tab(PanelTab::Memory)));
    }

    #[test]
    fn a_group_chat_s_file_goes_back_to_its_members_and_never_closes_a_panel_opened_again() {
        let mut tabs = PanelTabs { tabs: PanelTab::group(), active: Some(PanelTab::Members), ..Default::default() };
        tabs.show_detail(file("AGENTS.md"), None, PanelTab::Members, true);
        assert_eq!(tabs.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Tab(PanelTab::Members)));

        tabs.show_detail(file("AGENTS.md"), None, PanelTab::Members, false);
        assert_eq!(tabs.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Chat));
        tabs.detail_closed(PanelTab::Members);
        assert_eq!(tabs.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Tab(PanelTab::Members)));

        let mut bot = chat(PanelTab::Memory);
        bot.show_detail(file("AGENTS.md"), None, PanelTab::Files, false);
        bot.detail_closed(PanelTab::Files);
        assert_eq!(bot.detail.as_ref().map(|detail| &detail.back), Some(&DetailBack::Files));
    }

    #[test]
    fn a_file_opened_from_a_member_s_change_stays_in_its_folder() {
        let mut tabs = PanelTabs { tabs: PanelTab::group(), active: Some(PanelTab::Members), ..Default::default() };
        let change = PanelTab::Change { turn: "t1".into(), path: "AGENTS.md".into() };
        tabs.show_detail(change, Some("scout".into()), PanelTab::Members, true);
        tabs.show_detail(file("AGENTS.md"), None, PanelTab::Members, true);
        assert_eq!(tabs.detail.as_ref().and_then(|detail| detail.bot_id.as_deref()), Some("scout"));

        tabs.active = Some(PanelTab::Media);
        tabs.show_detail(file("notes.md"), None, PanelTab::Members, true);
        assert_eq!(tabs.detail.as_ref().and_then(|detail| detail.bot_id.as_deref()), None);
    }

    #[test]
    fn tabs_kept_before_a_chat_showed_files_load_without_one_and_a_detail_is_kept() {
        let old = serde_json::json!({ "tabs": [{ "kind": "memory" }], "active": { "kind": "memory" } });
        let tabs: PanelTabs = serde_json::from_value(old).unwrap();
        assert_eq!(tabs.detail, None);

        let mut tabs = chat(PanelTab::Routines);
        tabs.show_detail(file("AGENTS.md"), Some("scout".into()), PanelTab::Files, true);
        let kept = serde_json::to_value(&tabs).unwrap();
        assert_eq!(serde_json::from_value::<PanelTabs>(kept).unwrap(), tabs);
    }

    #[test]
    fn a_file_s_folders_open_from_the_outermost() {
        assert_eq!(folders_of("a/b/c.md"), saved(&["a", "a/b"]));
        assert!(folders_of("AGENTS.md").is_empty());
    }
}
