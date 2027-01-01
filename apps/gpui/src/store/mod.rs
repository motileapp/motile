//! Everything the views show. It mirrors the core: commands go to it, and its events change the
//! state here. All of it is used on the main thread.

mod account;
pub mod actions;
mod alerts;
mod attachments;
mod bot_panel;
pub mod bots;
mod commands;
mod composer;
mod countdown;
pub mod dictation;
pub mod engaged;
pub mod find;
mod forks;
pub mod gallery;
pub mod gateway;
mod git;
pub mod highlights;
mod history;
pub mod integrations;
pub mod linear;
pub mod links;
pub mod mcp_servers;
pub mod pages;
pub mod preferences;
mod project_moves;
pub mod project_search;
mod projects;
pub mod pull_requests;
mod questions;
mod quotes;
pub mod ricrac;
pub mod screen;
pub mod server_groups;
pub mod server_stats;
pub mod settings;
pub mod shortcuts;
pub mod side_chats;
mod sidebar;
pub mod skills;
pub mod terminals;
mod thread_lists;
mod threads;
pub mod usage;
pub mod voice;
#[cfg(test)]
mod window_drafts;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::all_servers::AllServersView;
use motile_core::api::{AccountView, BackupView, ClientDescription, Command, Config, Event, Section};
use motile_core::limits::ContextFill;
use motile_core::outbox::Outgoing;
use motile_core::render::agents::AgentView;
use motile_protocol::wire::{Access, Branch, ChangedFile, GitHubState, GitStage, NewThread, Repo, Request};
use motile_protocol::wire::{ClientForm, ClientKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use self::alerts::AlertToast;
pub use self::commands::Notice;
pub use self::composer::{ComposerScope, ModelChoices, model_choices};
pub use self::git::{CloneAs, PendingGit, Toast, stage_label};
pub use self::projects::RepoListing;
pub use self::pull_requests::PullRequests;
pub use self::settings::{SettingsState, ThreadSignIn};
pub use self::shortcuts::Shortcuts;
pub use self::sidebar::{
    ARCHIVED_EXPANDED, BOTS_EXPANDED, SLEEPING_EXPANDED, SNOOZED_EXPANDED, SearchResult, SidebarList, SidebarState,
    THREADS_EXPANDED, WORKING_EXPANDED, shelf_expanded,
};
pub use crate::bridge::CoreError;
use crate::bridge::{Bridge, Incoming, Read};
use crate::models::*;
use crate::panel::state::{NO_FOLDER_YET, PanelTabs, PanelTarget, RightPanel};
use crate::prefs::Prefs;
use crate::transcript::model::{Prepared, Transcript};
use crate::updater::Updater;
use thread_lists::ThreadLists;

/// How long the core's events are applied in one update before the window gets to draw.
const APPLIED_FOR: std::time::Duration = std::time::Duration::from_millis(8);
/// How long switching to a thread waits for its rows from the cache, so that the window never
/// shows its header over the rows of the thread before.
const OPENING_WAIT: std::time::Duration = std::time::Duration::from_millis(150);
/// How long after that the rows before stay, so that nothing flashes when the thread's come a moment
/// later. One that takes longer, as its server has to send them, shows that it loads.
const KEEPS_ROWS_FOR: std::time::Duration = std::time::Duration::from_millis(100);

/// What the core sent the store, and what it took of that and hasn't applied yet.
struct Inbox {
    events: UnboundedReceiver<Incoming>,
    queued: VecDeque<Incoming>,
}

impl Inbox {
    fn gather(&mut self) {
        while let Ok(more) = self.events.try_recv() {
            self.queued.push_back(more);
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Selection {
    Draft(String),
    Thread(String),
}

/// A thread that hasn't been sent yet: where it will start and with what. Its text is in `drafts`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct ThreadDraft {
    pub id: String,
    pub project_id: Option<String>,
    pub model: Option<String>,
    /// The id of the account of the model's agent the thread starts with.
    #[serde(default)]
    pub agent_account: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    /// The thread starts in a new worktree, on a branch that starts from `base`.
    pub worktree: Option<bool>,
    pub base: Option<String>,
    /// The thread of a removed server the new thread goes on from.
    #[serde(default)]
    pub from: Option<Continuation>,
}

/// A thread of a removed server, which a new thread on another server goes on from.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Continuation {
    pub origin: String,
    pub thread_id: String,
    pub title: String,
}

impl ThreadDraft {
    /// The draft a message on its way was sent from, for one the client no longer kept.
    fn of(id: &str, new_thread: &NewThread) -> Self {
        Self {
            id: id.to_string(),
            project_id: Some(new_thread.project_id.clone()),
            model: new_thread.model.clone(),
            agent_account: new_thread.agent_account.clone(),
            effort: new_thread.effort.clone(),
            access: new_thread.access,
            worktree: new_thread.worktree.as_ref().map(|_| true),
            base: new_thread.worktree.as_ref().map(|worktree| worktree.base.clone()),
            from: None,
        }
    }

    fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string().to_uppercase(),
            project_id: None,
            model: None,
            agent_account: None,
            effort: None,
            access: Access::Full,
            worktree: None,
            base: None,
            from: None,
        }
    }
}

/// A draft as the sidebar lists it.
#[derive(Clone, Debug)]
pub struct ListedDraft {
    pub draft: ThreadDraft,
    pub preview: String,
    /// Its first message is on its way to the server.
    pub sending: bool,
}

/// A stop that asks first, since it ends the agents the thread started.
#[derive(Clone, Debug)]
pub struct StopQuestion {
    pub thread_id: String,
    pub question: String,
}

/// Clearing a goal the agent hasn't reached, which asks first.
#[derive(Clone, Debug)]
pub struct ClearGoalQuestion {
    pub thread_id: String,
    pub consequence: &'static str,
}

/// A command a program asks to run, which waits for the user to allow it.
#[derive(Clone, Debug)]
pub struct UiConfirm {
    pub thread_id: String,
    pub row_id: String,
    pub call_id: u64,
    pub command: String,
}

/// The first message of a draft, from when it is sent until the client has the thread it started,
/// which takes the draft's id. The core's outbox keeps it across restarts and sends it again.
#[derive(Clone, Debug)]
pub struct SendingDraft {
    pub text: String,
    pub attachments: Vec<AttachedFile>,
    pub started_at: f64,
    pub server_id: String,
    pub paths: Vec<String>,
}

impl SendingDraft {
    fn preview(&self) -> String {
        preview_of(&self.text, &self.paths).unwrap_or_default()
    }

    pub fn activity(&self) -> Activity {
        Activity { started_at: Some(self.started_at), ..Activity::starting() }
    }

    fn of(message: &Outgoing) -> Self {
        Self {
            text: message.text.clone(),
            attachments: shown_files(&message.shown),
            started_at: message.sent_at,
            server_id: message.server_id.clone(),
            paths: message.attachments.clone(),
        }
    }
}

/// The attachments of a message in the outbox, as the client gave them to be shown.
fn shown_files(shown: &Value) -> Vec<AttachedFile> {
    serde_json::from_value(shown.clone()).unwrap_or_default()
}

/// The first line of what was written without its marks of the files attached, or how many are.
/// Nothing for a draft that is empty.
fn preview_of(text: &str, attachments: &[String]) -> Option<String> {
    let text = motile_protocol::attachment_marks::plain(text, attachments);
    if let Some(line) = text.split('\n').find(|line| !line.is_empty()) {
        return Some(line.to_string());
    }
    match attachments.len() {
        0 => None,
        1 => Some("1 attachment".into()),
        count => Some(format!("{count} attachments")),
    }
}

/// Where the command panel opens.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum PanelPage {
    /// Everything that can be done from here.
    Commands,
    /// A question about the threads and the app, asked at once unless it is empty.
    Ask(String),
    /// The projects, to start a thread in one.
    Projects,
    /// The projects, to choose the one the open draft works in.
    DraftProject,
    /// The threads, to open one.
    Threads,
    /// The servers, to add a project on one.
    Servers,
    /// The ways to add a project on the server.
    Sources(String),
    NewProject(String),
    /// The repositories of the server's GitHub login, to clone one.
    Github(String),
    /// What GitHub needs on the server before its repositories can be listed.
    GithubSetup(String),
    /// The server's folders, to add one.
    Folder(String),
    /// The folders and images on the project's server, to choose its icon.
    Icon(String),
    /// The files of the open thread's folder, to open one.
    Files,
    /// The lines of the open thread's files that have what is typed.
    Contents,
    /// System, light or dark.
    Appearance,
    /// A time to write, or one of those it suggests, to snooze threads until.
    Snooze(CustomSnooze),
}

/// What the core ranked for the command panel's search, for the panel opened as `session`.
#[derive(Clone, PartialEq, Debug)]
pub struct PanelRanking {
    pub session: u64,
    pub query: String,
    pub sections: Vec<motile_core::palette::Section>,
    /// Servers may still find messages.
    pub searching: bool,
}

/// The answer to a question asked in the command panel opened as `session`, as far as it has come.
#[derive(Clone, PartialEq, Debug)]
pub struct PanelAnswer {
    pub session: u64,
    pub answer: motile_core::ask::Answer,
}

/// A project that a server is making or cloning.
#[derive(Clone, PartialEq, Debug)]
pub struct AddingProject {
    pub server_id: String,
    pub name: String,
}

/// The folder a new project or a clone would have, which its server says is taken: by the project
/// `project_id` says, or by something else. `free_name` is the first name beside it that isn't.
#[derive(Clone, PartialEq, Debug)]
pub struct TakenFolder {
    pub server_id: String,
    pub path: String,
    pub project_id: Option<String>,
    pub free_name: String,
}

/// What to do with a project that was just made or cloned, once its server has told about it.
type AwaitedProject = Box<dyn FnOnce(&mut Store, Project, &mut Context<Store>)>;

/// What the images and videos fetched from the servers take on this device, and what they may take.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MediaStorage {
    pub used: u64,
    pub limit: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum UndoKind {
    Archive {
        was_open: bool,
    },
    Snooze,
    /// Bots or group chats put to rest, by their chats.
    Rest,
    /// The draft, where it was among the drafts, and whether it was open.
    Discard {
        draft: Box<ThreadDraft>,
        at: usize,
        was_open: bool,
    },
    /// Its threads are only deleted on their servers once the offer goes.
    Delete {
        was_open: bool,
    },
    /// The bot is only deleted on its server once the offer goes.
    DeleteBot {
        bot_id: String,
        was_open: bool,
    },
    /// The group chat is only deleted on its server once the offer goes.
    DeleteGroup {
        group_id: String,
        was_open: bool,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub struct UndoNotice {
    pub kind: UndoKind,
    pub thread_ids: Vec<String>,
    pub text: String,
}

/// The threads a custom snooze is being set for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct CustomSnooze {
    pub thread_ids: Vec<String>,
    pub from_sidebar: bool,
}

pub type Reply = Result<Value, CoreError>;
type Answer = Box<dyn FnOnce(&mut Store, Reply, &mut Context<Store>)>;
type ReadAnswer = Box<dyn FnOnce(&mut Store, Result<Read, CoreError>, &mut Context<Store>)>;

pub struct Store {
    bridge: Option<Bridge>,
    /// The first window's store, which keeps the account's duties: notifications, updates and what
    /// is remembered for the next launch.
    pub primary: bool,
    answers: HashMap<u64, Answer>,
    read_answers: HashMap<u64, ReadAnswer>,
    pub prefs: Prefs,
    /// The account's preferences, alike on every device.
    pub preferences: preferences::Preferences,
    pub data_dir: PathBuf,

    // Account
    pub account: AccountView,
    /// Whether the core has sent what it remembers from last time. Until then the window is empty.
    pub ready: bool,
    pub signing_in: bool,
    pub sign_in_error: Option<String>,
    pub enroll_token: Option<EnrollToken>,
    /// A new install command has been asked for.
    pub enroll_token_pending: bool,
    pub shows_add_server: bool,
    add_server_count: usize,
    /// The project the user asked to remove, until they say whether to.
    pub removing_project: Option<Project>,
    /// The browser sheet of a sign-in that is open.
    pub sign_in_session: Option<crate::sign_in::Session>,
    /// The branch picker under the composer is open. Its branches are `None` until the server
    /// has listed them.
    pub shows_branches: bool,
    /// The composer's picker while it is open: the part of the composer it opened from.
    pub composer_picker: Option<ComposerPickerPart>,
    /// The composer the picker opened from.
    pub composer_picker_scope: ComposerScope,
    /// The composer that last took the keys, whose message the keys send.
    pub typing_in: ComposerScope,
    /// The picker's access menu is open over it.
    pub composer_access_open: bool,
    /// The row of the picker's models that ⌘1 to ⌘9 asked for, until the picker takes it.
    pub composer_picker_jump: Option<usize>,
    pub composer_picker_provider_step: Option<isize>,
    pub listed_branches: Option<Result<Vec<Branch>, String>>,
    branches_project_id: Option<String>,
    /// Each project's branches as last listed, which the picker opens on while it lists them again.
    known_branches: HashMap<String, Vec<Branch>>,
    /// The project whose changes the commit sheet is open on, with the files it was opened with.
    pub committing_project: Option<Project>,
    pub git_files: Vec<ChangedFile>,
    /// An action that pushes from the default branch, until the user says where it should happen.
    pub pending_git: Option<PendingGit>,
    /// The stage a project's git action is at, by project.
    pub git_stages: HashMap<String, GitStage>,
    pub toast: Option<Toast>,
    pub notice: Option<Notice>,
    notice_serial: u64,
    /// The last toast's serial, which only goes up.
    toast_serials: u64,
    toast_countdown: crate::countdown::Countdown<Store>,
    notice_countdown: crate::countdown::Countdown<Store>,
    /// What holds the toasts up: the pointer over one, or a drag on one.
    toast_holds: HashMap<&'static str, u64>,
    /// The servers whose toast saying they can't be reached was dismissed, until they connect.
    pub dismissed_outages: HashSet<String>,
    /// The projects whose folders their servers are making git repositories.
    pub initializing_git: HashSet<String>,
    /// The `draft_worktree_key`s whose base is being pulled.
    pulling_bases: HashSet<String>,
    /// The removed servers whose bots another server is taking over.
    pub restoring_bots: HashSet<String>,
    /// What a new worktree starts at, like `origin/main`, by `draft_worktree_key`.
    worktree_starts: HashMap<String, String>,
    pub panel: Option<PanelPage>,
    /// Counts up each time the panel opens, so that it starts again on a page it already started on.
    pub panel_opened: u64,
    /// The page the panel shows now, which it may have gone on to from the one it opened on.
    pub panel_shown: Option<PanelPage>,
    /// What the core last ranked for the panel.
    pub panel_ranking: Option<Rc<PanelRanking>>,
    pub panel_answer: Option<Rc<PanelAnswer>>,
    /// What a server refused while the panel was adding a project.
    pub panel_notice: Option<String>,
    /// Whether GitHub can be used on each server, as last heard.
    pub github: HashMap<String, GitHubState>,
    /// The GitHub repositories each server last listed, and why one couldn't.
    pub repos: HashMap<String, Vec<Repo>>,
    pub repo_errors: HashMap<String, String>,
    pub adding_project: Option<AddingProject>,
    /// The folder the panel's new project would have, taken, while the panel offers what to do.
    pub project_taken: Option<TakenFolder>,
    /// Counts up when a project has been made or cloned.
    pub projects_added: u64,
    /// The project just made or cloned, and what to do with it once the server has told about it.
    awaited_project: Option<(String, AwaitedProject)>,
    /// A folder added as a project, by its server and path, until the server tells about it.
    awaited_folder: Option<(String, String)>,
    /// Counts up when the composer should take the keyboard back.
    pub composer_focus: u64,
    /// Counts up when the composer should let go of the keyboard.
    pub blur_composer: u64,

    // What the servers hold
    pub servers: Vec<Server>,
    server_updates: HashMap<String, ServerUpdate>,
    /// The agents whose updates just finished, by server, which its line says for a moment.
    pub agents_updated: HashMap<String, Vec<AgentRelease>>,
    pub server_stats: server_stats::ServerStats,
    pub screens: screen::Screens,
    pub terminals: terminals::Terminals,
    pub dictation: dictation::Dictation,
    pub voice: voice::Voice,
    /// The folders the user added. "No project" of each server is in `no_projects`.
    pub projects: Vec<Project>,
    /// The project of each server that threads start in without one, in the servers' order.
    pub no_projects: Vec<Project>,
    pub threads: HashMap<String, ThreadInfo>,
    lists: ThreadLists,
    /// The bots and the group chats; their chats are among `threads`.
    pub bots: bots::Bots,
    /// The bot's page that is open.
    pub pages: pages::Pages,
    /// The threads the modal to pick a snooze's date is open for.
    pub snooze_date: Option<CustomSnooze>,
    /// The account the sign-in sheet signs in again, for the thread whose error asked.
    pub signing_in_thread: Option<ThreadSignIn>,
    /// The update of a server that can't install it itself, shown with the command that does.
    pub updating_by_hand: Option<crate::models::UpdateByHand>,

    // The open thread
    /// Always a draft or a thread; `load_preferences` opens the first draft.
    pub selection: Selection,
    pub activity: Activity,
    /// The agent shown at work since a message was sent to it, until its server says how it is.
    started_by_sending: Option<Activity>,
    /// The threads whose message was begun while a turn ran, which sending it doesn't leave.
    follow_ups: HashSet<String>,
    /// How much of its context window the open thread's session takes, once it is known.
    pub context: Option<ContextFill>,
    /// How far the questions of each tool call that asks some are answered, by its id.
    question_answers: HashMap<String, questions::QuestionAnswers>,
    pub transcript_is_empty: bool,
    /// The open thread's rows take long to come, and nothing is shown in their place.
    pub transcript_is_loading: bool,
    /// The agents the open thread's agent has started, in the order it started them.
    pub agents: Vec<AgentView>,
    /// The images and videos of the threads open, as far as their Media tabs have them loaded.
    pub thread_media: HashMap<String, gallery::ThreadMedia>,
    /// The highlights of the threads whose Highlights tab was shown since they were opened.
    pub thread_highlights: HashMap<String, highlights::ThreadHighlights>,
    /// The row Show in Chat looks for, which the thread shows it looks for once that takes a moment.
    pub finding: Option<gallery::Finding>,
    /// The drafts whose first message is on its way, until the client has the thread it started.
    pub sending_drafts: HashMap<String, SendingDraft>,
    /// The messages on their way to their servers, as the core's outbox has them.
    outbox: Vec<Outgoing>,
    /// The error of each message of the outbox the user was last told about, so that it is told once.
    told_outbox_errors: HashMap<String, String>,
    /// The threads drafts started under another id than theirs, with their drafts.
    awaited_threads: HashMap<String, String>,
    pub error_message: Option<String>,
    /// The stop that waits for the user to say it may end the agents a thread started.
    pub stopping: Option<StopQuestion>,
    /// The goal that waits for the user to say it may be cleared.
    pub clearing_goal: Option<ClearGoalQuestion>,
    /// A program's command the user is asked to allow before it runs.
    pub ui_confirm: Option<UiConfirm>,
    pub thread_drafts: Vec<ThreadDraft>,
    /// The drafts this window keeps, open or gone by now. The others saved are other windows'.
    own_drafts: HashSet<String>,
    /// What the open draft said when it was opened, if it said anything. Its row in the sidebar
    /// shows this, so the sidebar doesn't change while the draft is being written.
    pub opened_draft_preview: Option<String>,
    pub undo: Option<UndoNotice>,
    undo_task: Option<Task<()>>,
    /// Something was typed since the offer to undo came, so ⌘Z is the text's again.
    typed_since_undo: bool,
    /// The servers of the threads deleted here that their servers haven't deleted yet: hidden while
    /// the offer to undo it lasts, and until their servers are connected after it.
    deletions: HashMap<String, String>,
    /// The deleted threads as their servers last had them, to bring back on undo.
    deleted_threads: HashMap<String, ThreadInfo>,
    sending_deletions: HashSet<String>,
    /// The account's picture as a file on this device, once it has been fetched.
    pub account_picture: Option<PathBuf>,
    /// Unknown until Settings asks for it.
    pub media_storage: Option<MediaStorage>,
    attachments_by_key: HashMap<String, Vec<Attachment>>,
    /// The attachments whose marks their composers are yet to put in.
    added_marks: Vec<String>,
    /// The images and videos the viewer has open over the window.
    pub viewing: Option<Viewing>,
    /// Those of the thread around the one the viewer shows, when it was opened from the thread.
    viewer_media: Option<gallery::ThreadMedia>,
    /// How far each image or video that is being fetched has arrived.
    pub media_progress: HashMap<String, f64>,
    /// How many times a server has connected: each may have what couldn't be fetched before.
    pub connections: u64,

    /// Counts up when the folder the open thread works in may have changed: a turn ended there,
    /// or git did something.
    pub workspace_version: u64,
    /// Counts up when the text of what is being written changed outside the composer.
    pub draft_version: u64,
    /// The skills the composer offers for the word typed before its cursor.
    pub skills: skills::Skills,

    pub updater: Updater,
    pub right_panel: RightPanel,
    pub settings: SettingsState,
    pub linear: linear::Linear,
    pub ricrac: ricrac::Ricrac,
    pub pull_requests: PullRequests,
    pub actions: actions::Actions,
    pub repo_listing: RepoListing,
    /// The images of the projects' folders fetched to this device, by their path on the server.
    /// `None` while one is fetched or when it couldn't be.
    project_image_files: HashMap<String, Option<String>>,
    pub sidebar: SidebarState,
    /// What the bar that finds in the open thread shows.
    pub find: find::FindState,
    pub transcript: Entity<Transcript>,
    /// What the agent did that the right panel shows.
    pub agent_transcript: Entity<Transcript>,
    /// The side chat the right panel shows, and its transcript.
    pub side_chat: Option<side_chats::SideChat>,
    pub side_transcript: Entity<Transcript>,
    /// A fork that is shown as soon as its server told of it.
    fork_to_open: Option<String>,
    /// The side chats each composer's message points at, by what the composer's text is kept under.
    open_thread_id: Option<String>,
    /// The thread that was open when the app was last closed, until it has been opened again.
    last_selection: Option<String>,
    /// The draft whose server wasn't known yet when it was given its server's last choices.
    draft_awaiting_server: Option<String>,
    /// Whether the app is in front.
    pub app_active: bool,
    /// Whether the window fills the screen, which the menu bar says how to leave.
    pub full_screen: bool,
    pub shortcuts: Shortcuts,
    /// The shortcut field that records a key, so every key is that.
    pub recording_shortcut: Option<SharedString>,
    /// The key a field recorded, until the view it is in takes it. Nothing when it was stopped.
    pub recorded_shortcut: Option<(SharedString, Option<String>)>,
    /// The modifiers of the threads' keys are held, so the sidebar shows the keys.
    pub shows_jump_hints: bool,
    jump_hint_task: Option<Task<()>>,
    /// The usage is open over the window, as a route of its own.
    pub shows_usage: bool,
    /// Counts up when the sidebar's search field should take the keys with what it has selected.
    pub search_focus_requests: u64,
    pub usage: usage::Usage,
    pub gateway: gateway::Gateway,
    pub mcp_servers: mcp_servers::McpServers,
    engaged: engaged::Engaged,
    /// The account's S3 bucket, once the core has said.
    pub backup: Option<BackupView>,
    /// The settings every server has on, those linked later too.
    pub all_servers: AllServersView,
    /// Which servers command which, where they sit on the links canvas and what goes on over each link.
    server_links: motile_core::server_links::LinksView,
    /// The sign-ins that stopped working, of the accounts and the gateway's MCP servers.
    pub sign_ins: Vec<motile_core::sign_ins::SignIn>,
    /// The thread the user picked a server to move to, while they are asked.
    pub moving: Option<links::MoveQuestion>,
    /// A thread of another server to open once the client has it: its server and its id.
    opening: Option<(String, String)>,
    /// A launch's link that waits for the client to have what it names, until it gives up.
    pending_link: Option<(String, Task<()>)>,
    /// How this device shows the servers' alerts.
    pub notifications: motile_core::alerts::Settings,
    notifier: crate::notifier::Notifier,
    _events: Option<Task<()>>,
    inbox: Option<Rc<RefCell<Inbox>>>,
    /// The store is applying what the core sent.
    applying_inbox: bool,
    /// The pages behind and ahead of this one, for Go Back and Go Forward.
    history: history::PageHistory,
    _page_watch: Subscription,
    _gateway_views: Subscription,
    _focus_watch: Subscription,
    _side_chat_watch: Subscription,
}

impl Store {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prefs_file =
            std::env::var("MOTILE_PREFS").map(PathBuf::from).unwrap_or_else(|_| data_dir().join("preferences.json"));
        Self::with_prefs(Prefs::load(prefs_file), true, None, cx)
    }

    /// The store of another window, on the first window's core. With `restoring`, it opens again
    /// what a window of the last launch showed.
    pub fn beside(
        bridge: Bridge,
        events: UnboundedReceiver<Incoming>,
        prefs: Prefs,
        restoring: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut store = Self::with_prefs(prefs, false, restoring, cx);
        store.bridge = Some(bridge);
        store.listen(events, cx);
        store
    }

    /// A port to the core for another window's store, with what this one remembers.
    pub fn open_port(&self) -> Option<(Bridge, UnboundedReceiver<Incoming>, Prefs)> {
        let (bridge, events) = self.bridge.as_ref()?.open_port();
        Some((bridge, events, self.prefs.clone()))
    }

    /// The port of this window's store to the core.
    pub fn port(&self) -> Option<u64> {
        self.bridge.as_ref().map(Bridge::port)
    }

    /// The port of the window that has the thread open.
    pub fn owner_of(&self, thread_id: &str) -> Option<u64> {
        self.bridge.as_ref()?.owner_of(thread_id)
    }

    /// The port of the window that has the thread open, when it isn't this one.
    pub fn opened_elsewhere(&self, thread_id: &str) -> Option<u64> {
        let bridge = self.bridge.as_ref()?;
        bridge.owner_of(thread_id).filter(|port| *port != bridge.port())
    }

    pub(crate) fn with_prefs(prefs: Prefs, primary: bool, restoring: Option<String>, cx: &mut Context<Self>) -> Self {
        let data_dir = data_dir();
        let preferences = Self::opening_preferences(&prefs);
        let right_panel = RightPanel::new(
            prefs.bool("panel.open"),
            prefs.get::<BTreeMap<String, PanelTabs>>("panel.tabs").unwrap_or_default(),
        );
        let screens = screen::Screens::new(&prefs, cx);
        let terminals = terminals::Terminals::new(cx);
        let mut store = Self {
            bridge: None,
            primary,
            answers: HashMap::new(),
            read_answers: HashMap::new(),
            prefs,
            preferences,
            data_dir,
            account: AccountView::default(),
            ready: false,
            signing_in: false,
            sign_in_error: None,
            enroll_token: None,
            enroll_token_pending: false,
            shows_add_server: false,
            add_server_count: 0,
            removing_project: None,
            sign_in_session: None,
            shows_branches: false,
            composer_picker: None,
            composer_picker_scope: ComposerScope::Main,
            typing_in: ComposerScope::Main,
            composer_access_open: false,
            composer_picker_jump: None,
            composer_picker_provider_step: None,
            listed_branches: None,
            branches_project_id: None,
            known_branches: HashMap::new(),
            committing_project: None,
            git_files: Vec::new(),
            pending_git: None,
            git_stages: HashMap::new(),
            toast: None,
            notice: None,
            notice_serial: 0,
            toast_serials: 0,
            toast_countdown: Default::default(),
            notice_countdown: Default::default(),
            toast_holds: HashMap::new(),
            dismissed_outages: HashSet::new(),
            initializing_git: HashSet::new(),
            pulling_bases: HashSet::new(),
            restoring_bots: HashSet::new(),
            worktree_starts: HashMap::new(),
            panel: None,
            panel_opened: 0,
            panel_shown: None,
            panel_ranking: None,
            panel_answer: None,
            panel_notice: None,
            github: HashMap::new(),
            repos: HashMap::new(),
            repo_errors: HashMap::new(),
            adding_project: None,
            project_taken: None,
            projects_added: 0,
            awaited_project: None,
            awaited_folder: None,
            composer_focus: 0,
            blur_composer: 0,
            servers: Vec::new(),
            server_updates: HashMap::new(),
            agents_updated: HashMap::new(),
            server_stats: server_stats::ServerStats::default(),
            screens,
            terminals,
            dictation: dictation::Dictation::default(),
            voice: voice::Voice::default(),
            projects: Vec::new(),
            no_projects: Vec::new(),
            threads: HashMap::new(),
            lists: ThreadLists::default(),
            bots: bots::Bots::default(),
            pages: pages::Pages::default(),
            snooze_date: None,
            signing_in_thread: None,
            updating_by_hand: None,
            selection: Selection::Draft(String::new()),
            activity: Activity::default(),
            started_by_sending: None,
            follow_ups: HashSet::new(),
            context: None,
            question_answers: HashMap::new(),
            transcript_is_empty: true,
            transcript_is_loading: false,
            agents: Vec::new(),
            thread_media: HashMap::new(),
            thread_highlights: HashMap::new(),
            finding: None,
            sending_drafts: HashMap::new(),
            outbox: Vec::new(),
            told_outbox_errors: HashMap::new(),
            awaited_threads: HashMap::new(),
            error_message: None,
            stopping: None,
            clearing_goal: None,
            ui_confirm: None,
            thread_drafts: Vec::new(),
            own_drafts: HashSet::new(),
            opened_draft_preview: None,
            undo: None,
            undo_task: None,
            typed_since_undo: false,
            deletions: HashMap::new(),
            deleted_threads: HashMap::new(),
            sending_deletions: HashSet::new(),
            account_picture: None,
            media_storage: None,
            attachments_by_key: HashMap::new(),
            added_marks: Vec::new(),
            viewing: None,
            viewer_media: None,
            media_progress: HashMap::new(),
            connections: 0,
            workspace_version: 0,
            draft_version: 0,
            skills: skills::Skills::default(),
            updater: Updater::new(),
            right_panel,
            settings: SettingsState::default(),
            linear: linear::Linear::default(),
            ricrac: ricrac::Ricrac::default(),
            pull_requests: PullRequests::default(),
            actions: actions::Actions::default(),
            repo_listing: RepoListing::default(),
            project_image_files: HashMap::new(),
            sidebar: SidebarState::default(),
            find: find::FindState::default(),
            transcript: cx.new(|_| Transcript::new()),
            agent_transcript: cx.new(|_| Transcript::new()),
            side_chat: None,
            fork_to_open: None,
            side_transcript: cx.new(|_| Transcript::new()),
            open_thread_id: None,
            last_selection: None,
            draft_awaiting_server: None,
            app_active: true,
            full_screen: false,
            shortcuts: Shortcuts::default(),
            recording_shortcut: None,
            recorded_shortcut: None,
            shows_jump_hints: false,
            jump_hint_task: None,
            shows_usage: false,
            search_focus_requests: 0,
            usage: usage::Usage::default(),
            gateway: gateway::Gateway::default(),
            mcp_servers: mcp_servers::McpServers::default(),
            engaged: engaged::Engaged::default(),
            backup: None,
            all_servers: AllServersView::default(),
            server_links: Default::default(),
            sign_ins: Vec::new(),
            moving: None,
            opening: None,
            pending_link: None,
            notifications: motile_core::alerts::Settings::default(),
            notifier: crate::notifier::Notifier::default(),
            _events: None,
            inbox: None,
            applying_inbox: false,
            history: history::PageHistory::default(),
            _page_watch: Self::watch_page(cx),
            _gateway_views: cx.observe_self(|store, _| store.follow_gateway_views()),
            _focus_watch: cx.observe_self(|store, cx| store.follow_focus(cx)),
            _side_chat_watch: cx.observe_self(|store, cx| {
                store.follow_side_chat(cx);
                store.open_fork_once_here(cx);
            }),
        };
        store.load_preferences(restoring);
        store.resume_deletion_offer(cx);
        store.show_sending_message(cx);
        store
    }

    // Starting

    pub fn start(&mut self, cx: &mut Context<Self>) {
        let auth_url = std::env::var("MOTILE_AUTH_URL")
            .ok()
            .or_else(|| option_env!("MOTILE_AUTH_URL").map(String::from))
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| "https://auth.motile.app".to_string());
        let config = Config {
            data_dir: self.data_dir.clone(),
            auth_url,
            device_name: device_name(),
            platform: std::env::consts::OS.to_string(),
            local_only: std::env::var("MOTILE_LOCAL").as_deref() == Ok("1"),
            direct_addr: std::env::var("MOTILE_SERVER_ADDR").ok(),
            direct_addrs: direct_addrs(),
            media_limit: None,
            client: Some(ClientDescription {
                kind: ClientKind::Gpui,
                system: std::env::consts::OS.to_string(),
                form: ClientForm::Desktop,
            }),
        };
        match Bridge::start(config) {
            Ok((bridge, events)) => {
                self.bridge = Some(bridge);
                self.notifier = crate::notifier::Notifier::start(cx);
                self.start_screens(cx);
                self.listen(events, cx);
                self.seed_preferences();
            }
            Err(error) => {
                tracing::error!("the core couldn't start: {error:#}");
                self.error_message = Some("Motile couldn't start. Its data folder may not be writable.".into());
            }
        }
        if std::env::var("MOTILE_DEMO").as_deref() != Ok("1") {
            self.updater.start(cx);
        }
    }

    fn listen(&mut self, events: UnboundedReceiver<Incoming>, cx: &mut Context<Self>) {
        let inbox = Rc::new(RefCell::new(Inbox { events, queued: VecDeque::new() }));
        self.inbox = Some(inbox.clone());
        self._events = Some(cx.spawn(async move |this, cx| {
            loop {
                if inbox.borrow().queued.is_empty() {
                    let first = futures::future::poll_fn(|task| inbox.borrow_mut().events.poll_next_unpin(task)).await;
                    let Some(first) = first else { break };
                    inbox.borrow_mut().queued.push_back(first);
                }
                // Whatever else has arrived by now is applied in the same update, for at
                // most `APPLIED_FOR`; the rest after the window has drawn.
                inbox.borrow_mut().gather();
                if this.update(cx, |store, cx| store.apply_inbox(Some(APPLIED_FOR), cx)).is_err() {
                    break;
                }
                if !inbox.borrow().queued.is_empty() {
                    cx.background_executor().timer(std::time::Duration::ZERO).await;
                }
            }
        }));
    }

    /// Applies what the core sent, in order, for `budget` at most.
    fn apply_inbox(&mut self, budget: Option<std::time::Duration>, cx: &mut Context<Self>) {
        let Some(inbox) = self.inbox.clone() else { return };
        let started = std::time::Instant::now();
        let mut changed = false;
        self.applying_inbox = true;
        loop {
            let Some(incoming) = inbox.borrow_mut().queued.pop_front() else { break };
            changed |= self.receive(incoming, cx);
            if budget.is_some_and(|budget| started.elapsed() >= budget) {
                break;
            }
        }
        self.applying_inbox = false;
        if changed {
            cx.notify();
        }
    }

    /// Opens the thread and waits, `OPENING_WAIT` at most, for the rows it opens with, which are
    /// applied before this returns: the window switches to the thread with its own rows in one
    /// frame. `then` gets the core's answer.
    fn open_thread_showing(
        &mut self,
        server_id: String,
        thread_id: String,
        then: impl FnOnce(&mut Store, Reply, &mut Context<Store>) + 'static,
        cx: &mut Context<Self>,
    ) {
        // Opened from an event's work, the rows would be applied before the work queued ahead of them.
        if self.applying_inbox {
            self.ask(Command::OpenThread { server_id, thread_id }, then);
            return;
        }
        let Some(bridge) = self.bridge.as_mut() else { return };
        let (id, opened) = bridge.open_thread(server_id, thread_id);
        self.answers.insert(id, Box::new(then));
        let Some(bridge) = self.bridge.as_ref() else { return };
        if !bridge.wait_for_opening(opened, OPENING_WAIT) {
            return;
        }
        let Some(inbox) = self.inbox.clone() else { return };
        inbox.borrow_mut().gather();
        self.apply_inbox(None, cx);
    }

    /// Lets go of what the window showed once it closes, for other windows to open its threads.
    /// What it shows stays, for its window opening again and for the next launch.
    pub fn leave_window(&mut self, cx: &mut Context<Self>) {
        self.leave_side_chat(cx);
        let Some(open) = self.open_thread_id.take() else { return };
        self.keep_place(open.clone(), None, cx);
        self.thread_media.remove(&open);
        self.thread_highlights.remove(&open);
        self.send(Command::CloseThread { thread_id: open });
    }

    /// The window opened again: it shows its thread again, or a new draft where another window
    /// has that thread open now.
    pub fn window_reopened(&mut self, cx: &mut Context<Self>) {
        let Selection::Thread(id) = self.selection.clone() else { return };
        if self.open_thread_id.is_some() {
            return;
        }
        if self.opened_elsewhere(&id).is_some() {
            return self.open_empty_draft(cx);
        }
        self.select(Selection::Thread(id), cx);
    }

    pub fn stop(&self) {
        if let Some(bridge) = &self.bridge {
            bridge.stop();
        }
    }

    /// Motile has come to the front, or gone to the back.
    pub fn set_app_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.app_active == active {
            return;
        }
        self.app_active = active;
        self.follow_focus(cx);
        if !active {
            self.jump_hint_task = None;
            self.shows_jump_hints = false;
            self.drop_held_shortcut(cx);
        }
        if active {
            // What waits to dial again dials now.
            self.send(Command::Foreground);
            self.updater.check_if_due(cx);
            self.send(Command::ReloadKeybindings);
            self.mark_open_thread_seen();
            self.read_git(true, None::<fn(&mut Store, Vec<ChangedFile>, &mut Context<Store>)>, cx);
            self.read_worktree_start(true);
        }
    }

    // Commands

    pub fn send(&mut self, command: Command) -> u64 {
        let Some(bridge) = self.bridge.as_mut() else { return 0 };
        bridge.send(command)
    }

    /// Sends the command; `then` gets its answer.
    pub fn ask(
        &mut self,
        command: Command,
        then: impl FnOnce(&mut Store, Reply, &mut Context<Store>) + 'static,
    ) -> u64 {
        let id = self.send(command);
        if id != 0 {
            self.answers.insert(id, Box::new(then));
        }
        id
    }

    /// Sends a command whose answer is large: `read` turns it into what the app keeps, off the
    /// main thread, and `then` gets that.
    pub fn ask_read<T: Send + 'static>(
        &mut self,
        command: Command,
        read: impl FnOnce(Value) -> T + Send + 'static,
        then: impl FnOnce(&mut Store, Result<T, CoreError>, &mut Context<Store>) + 'static,
    ) -> u64 {
        let Some(bridge) = self.bridge.as_mut() else { return 0 };
        let id = bridge.send_read(command, read);
        self.read_answers.insert(
            id,
            Box::new(move |store, result, cx| {
                let result = result.map(|read| *read.downcast::<T>().expect("the answer is what was read"));
                then(store, result, cx)
            }),
        );
        id
    }

    /// Any request to a server; `then` gets the server's message.
    pub fn request_then(
        &mut self,
        server_id: &str,
        request: Request,
        then: impl FnOnce(&mut Store, Reply, &mut Context<Store>) + 'static,
    ) -> u64 {
        self.ask(Command::Request { server_id: server_id.to_string(), request }, then)
    }

    /// A request to a server whose failure is said in an alert.
    pub fn request(&mut self, server_id: &str, request: Request) {
        self.request_then(server_id, request, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    // Events

    /// Takes in what the core sent. Whether the window shows something else for it: a terminal's
    /// lines only change the terminal's own view.
    fn receive(&mut self, incoming: Incoming, cx: &mut Context<Self>) -> bool {
        match incoming {
            Incoming::Event(event) => match *event {
                Event::Terminal { terminal } => return self.apply_terminal(terminal, cx),
                event => {
                    self.apply_event(event, cx);
                    self.open_pending_link(cx);
                }
            },
            Incoming::Read { id, result } => {
                if let Some(answer) = self.read_answers.remove(&id) {
                    answer(self, result, cx);
                }
            }
            Incoming::Rows(prepared) => self.apply_rows(*prepared, cx),
        }
        true
    }

    fn apply_rows(&mut self, prepared: Prepared, cx: &mut Context<Self>) {
        match prepared {
            Prepared::Rows { thread_id, reset, start, remove, rows, earlier, at, time_after, loading } => {
                if self.side_transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                    self.side_transcript.update(cx, |transcript, cx| {
                        transcript.apply(reset, start, remove, rows, earlier, at, time_after);
                        cx.notify();
                    });
                    return;
                }
                if self.transcript.read(cx).thread_id.as_deref() != Some(&thread_id) {
                    return;
                }
                let turns = self.transcript.update(cx, |transcript, cx| {
                    transcript.apply(reset, start, remove, rows, earlier, at, time_after);
                    transcript.loads |= loading;
                    cx.notify();
                    transcript.turns()
                });
                self.show_what_loaded(cx);
                if self.right_panel.turns != turns {
                    self.right_panel.turns = turns;
                }
                if !self.outbox.is_empty() {
                    self.show_outbox_message(cx);
                }
            }
            Prepared::AgentRows { thread_id, agent_id, reset, start, remove, rows, at } => {
                if self.transcript.read(cx).thread_id.as_deref() != Some(&thread_id)
                    || self.right_panel.shown_agent.as_deref() != Some(&agent_id)
                {
                    return;
                }
                self.agent_transcript.update(cx, |transcript, cx| {
                    transcript.apply(reset, start, remove, rows, false, at, None);
                    cx.notify();
                });
            }
        }
    }

    fn apply_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Account { account } => self.apply_account(account, cx),
            Event::Restored => {
                self.ready = true;
                self.ensure_draft_project();
            }
            Event::Servers { servers } => self.apply_servers(servers.into_iter().map(Server::from).collect(), cx),
            Event::ServerPath { server_id, path, rtt_ms } => self.apply_server_path(&server_id, path, rtt_ms, cx),
            Event::Preferences { preferences } => self.apply_preferences(preferences),
            Event::Threads { server_id, threads } => {
                for thread in &threads {
                    self.note_terminals(&thread.thread.terminals);
                }
                self.apply_threads(threads.into_iter().map(ThreadInfo::from).collect(), &server_id, cx);
                self.open_awaited(cx);
            }
            Event::ThreadsChanged { server_id, threads, gone } => {
                for thread in &threads {
                    self.note_terminals(&thread.thread.terminals);
                }
                self.apply_changed(threads.into_iter().map(ThreadInfo::from).collect(), gone, &server_id, cx);
                self.open_awaited(cx);
            }
            Event::ThreadUpsert { thread } => {
                self.note_terminals(&thread.thread.terminals);
                self.upsert((*thread).into(), cx);
                self.open_arrived_threads(cx);
                self.open_awaited(cx);
            }
            Event::ThreadDeleted { thread_id } => self.remove_thread(&thread_id, cx),
            Event::Projects { server_id, projects } => {
                let projects = projects.into_iter().map(|view| Project::new(view, &server_id)).collect();
                self.apply_projects(projects, &server_id, cx);
            }
            Event::ServerStats { server_id, stats } => self.apply_server_stats(server_id, stats),
            Event::StatsPlaceholders { .. } => {}
            Event::Screen { screen } => self.apply_screen(screen),
            Event::ScreenClipboard { screen_id, text } => self.apply_screen_clipboard(screen_id, text, cx),
            Event::Terminal { terminal } => {
                self.apply_terminal(terminal, cx);
            }
            Event::ServerUpdate { server_id, received, total, waiting } => {
                let Some(update) = self.server_updates.get_mut(&server_id) else { return };
                if waiting {
                    update.waiting = true;
                } else {
                    update.fraction = total.filter(|total| *total > 0).map(|total| received as f64 / total as f64);
                }
            }
            Event::GitProgress { project_id, thread_id, stage } => {
                self.apply_git_progress(&project_id, thread_id.as_deref(), stage)
            }
            Event::UploadProgress { key, sent, size } => {
                if size > 0 {
                    self.change_attachment(&key, |attachment| {
                        if matches!(attachment.state, UploadState::Uploading(_)) {
                            attachment.state = UploadState::Uploading(sent as f64 / size as f64);
                        }
                    });
                }
            }
            Event::MediaProgress { id, received, size } => {
                if size > 0 {
                    self.media_progress.insert(id, received as f64 / size as f64);
                }
            }
            Event::Agents { thread_id, agents } => {
                if self.transcript.read(cx).thread_id.as_deref() != Some(&thread_id) {
                    return;
                }
                if self.agents != agents {
                    self.agents = agents;
                }
                self.agents_changed(cx);
            }
            Event::CodeSpans { id, file, lines } => self.colour_code(id, file, lines),
            Event::Spans { thread_id, row_id, spans } => {
                let shown = if self.side_transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                    vec![self.side_transcript.clone()]
                } else if self.transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                    vec![self.transcript.clone(), self.agent_transcript.clone()]
                } else {
                    return;
                };
                for transcript in shown {
                    transcript.update(cx, |transcript, cx| {
                        transcript.set_spans(&row_id, spans.clone());
                        cx.notify();
                    });
                }
            }
            Event::Activity { thread_id, activity, waiting, context, out_of_reach } => {
                if self.side_transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                    return self.apply_side_chat_activity(Activity::new(activity, waiting, out_of_reach), context, cx);
                }
                if self.transcript.read(cx).thread_id.as_deref() != Some(&thread_id) {
                    return;
                }
                self.context = context;
                let activity = Activity::new(activity, waiting, out_of_reach);
                if self.activity.running && !activity.running {
                    self.keep_follow_up(&thread_id);
                }
                if self.activity != activity {
                    self.activity = activity.clone();
                }
                self.transcript.update(cx, |transcript, cx| {
                    transcript.set_activity(activity);
                    cx.notify();
                });
            }
            Event::ThreadError { message, .. } => self.error_message = Some(message),
            Event::Outbox { messages } => self.apply_outbox(messages, cx),
            Event::Sent { thread_id, draft_id, .. } => {
                let Some(draft_id) = draft_id else { return };
                // A server from before thread ids picks its own, and one whose thread was deleted
                // starts another.
                if thread_id != draft_id {
                    self.awaited_threads.insert(thread_id, draft_id);
                }
                self.open_arrived_threads(cx);
            }
            Event::Unsent { message, error } => self.unsent(*message, error, cx),
            Event::Replayed { .. } => {}
            Event::Reply { id, ok, value, .. } => {
                let Some(answer) = self.answers.remove(&id) else { return };
                let result = if ok { Ok(value) } else { Err(CoreError::of(&value)) };
                answer(self, result, cx);
            }
            Event::Live { thread_id, live } => {
                for transcript in self.transcripts() {
                    if transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                        transcript.update(cx, |transcript, _| transcript.set_live(live));
                    }
                }
                if self.transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                    self.show_what_loaded(cx);
                }
            }
            Event::UiPatch { thread_id, row_id, ops } => {
                self.patch_page(&thread_id, &row_id, &ops, cx);
                for transcript in self.transcripts() {
                    if transcript.read(cx).thread_id.as_deref() == Some(&thread_id) {
                        transcript.update(cx, |transcript, cx| {
                            transcript.patch_ui(&row_id, &ops);
                            cx.notify();
                        });
                    }
                }
            }
            Event::UiConfirm { thread_id, row_id, call_id, command } => {
                self.ui_confirm = Some(UiConfirm { thread_id, row_id, call_id, command });
            }
            Event::Rows { .. } | Event::AgentRows { .. } => {}
            Event::OpenUrl { url, .. } => cx.open_url(&url),
            Event::Copy { text, .. } => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Event::Keybindings { keybindings } => self.shortcuts = keybindings.into(),
            Event::SkillsChanged { server_id, project_id } => self.skills_changed(&server_id, &project_id, cx),
            Event::ThreadSearch { query, searching, chats, matches } => {
                self.apply_thread_search(sidebar::MessageSearch::new(query, searching, chats, matches))
            }
            Event::Panel { session, query, sections, searching } => {
                self.panel_ranking = Some(Rc::new(PanelRanking { session, query, sections, searching }))
            }
            Event::PanelAnswer { session, answer } => {
                self.panel_answer = Some(Rc::new(PanelAnswer { session, answer }))
            }
            Event::Gateway { gateway } => self.apply_gateway(*gateway),
            Event::Found { thread_id, query, count, current, rows, ready } => {
                self.apply_found(thread_id, query, (count, current, ready), rows, cx)
            }
            Event::Reveal { thread_id, row_id, range, lit, media } => {
                self.apply_reveal(thread_id, row_id, range, lit, media, cx)
            }
            Event::ThreadMedia { thread_id, list, change } => {
                let shown = [&self.transcript, &self.side_transcript];
                if shown.iter().any(|shown| shown.read(cx).thread_id.as_ref() == Some(&thread_id)) {
                    self.apply_thread_media(thread_id, list, change);
                }
            }
            Event::ThreadHighlights { thread_id, highlights, total, loaded, error } => {
                let shown = [&self.transcript, &self.side_transcript];
                if shown.iter().any(|shown| shown.read(cx).thread_id.as_ref() == Some(&thread_id)) {
                    let highlights = highlights.into_iter().map(highlights::ThreadHighlight::new).collect();
                    let kept = highlights::ThreadHighlights { highlights, total, loaded, error };
                    self.thread_highlights.insert(thread_id, kept);
                }
            }
            Event::Backup { backup } => self.backup = Some(backup),
            Event::AllServers { all_servers } => self.all_servers = all_servers,
            Event::ServerLinks { links } => self.server_links = links,
            Event::SignIns { sign_ins } => self.sign_ins = sign_ins,
            Event::Notifications { settings } => self.notifications = settings,
            Event::Alert { alert, server_name, shown } => self.present_alert(alert, server_name, shown, cx),
            Event::Badge { count } if self.primary => self.notifier.badge(count),
            Event::Badge { .. } => {}
            Event::Work { .. } => {}
            Event::Bots { server_id, bots } => self.apply_bots(&server_id, bots, cx),
            Event::BotUpsert { bot } => self.upsert_bot(*bot),
            Event::BotDeleted { bot_id } => self.remove_bot(&bot_id, cx),
            Event::Groups { server_id, groups } => self.apply_groups(&server_id, groups, cx),
            Event::GroupUpsert { group } => self.upsert_group(*group),
            Event::GroupDeleted { group_id } => self.remove_group(&group_id, cx),
            Event::Page { server_id, bot_id, chat_id, row_id, page, ui } => {
                self.apply_page(server_id, bot_id, chat_id, row_id, *page, *ui, cx)
            }
            Event::PageGone { bot_id, slug, message } => self.page_gone(bot_id, slug, message, cx),
            // Read by their JSON, as the clients and the core agree on it.
            event @ (Event::VoiceSettings { .. }
            | Event::VoiceProjectWords { .. }
            | Event::VoiceModels { .. }
            | Event::VoiceProviders { .. }
            | Event::VoiceText { .. }
            | Event::VoicePhase { .. }) => {
                let Ok(event) = serde_json::to_value(&event) else { return };
                self.apply_voice(event, cx);
            }
        }
    }

    /// Every transcript the window shows: the open thread's, its agent's and its side chat's.
    fn transcripts(&self) -> [Entity<Transcript>; 3] {
        [self.transcript.clone(), self.agent_transcript.clone(), self.side_transcript.clone()]
    }

    /// Answers the program that asked to run its command, which the user allowed or not.
    pub fn answer_ui_confirm(&mut self, allow: bool) {
        let Some(asked) = self.ui_confirm.take() else { return };
        let UiConfirm { thread_id, row_id, call_id, .. } = asked;
        self.send(Command::UiConfirm { thread_id, row_id, call_id, allow });
    }

    // Lookups

    /// The awake bots' and group chats' chats, on the Bots shelf above the threads.
    pub fn bot_chats(&self) -> &[ThreadInfo] {
        &self.lists.bots
    }

    /// The active threads, on the Threads shelf under the bots.
    pub fn active_threads(&self) -> &[ThreadInfo] {
        &self.lists.active
    }

    pub fn working_threads(&self) -> &[ThreadInfo] {
        &self.lists.working
    }

    pub fn snoozed_threads(&self) -> &[ThreadInfo] {
        &self.lists.snoozed
    }

    pub fn archived_threads(&self) -> &[ThreadInfo] {
        &self.lists.archived
    }

    /// The threads the sidebar lists that are neither snoozed nor archived, in its order.
    pub fn listed_threads(&self) -> impl Iterator<Item = &ThreadInfo> {
        self.lists.bots.iter().chain(&self.lists.active).chain(&self.lists.working)
    }

    pub fn all_threads(&self) -> impl Iterator<Item = &ThreadInfo> {
        self.listed_threads().chain(&self.lists.snoozed).chain(&self.lists.archived)
    }

    fn set_threads(&mut self, threads: HashMap<String, ThreadInfo>) {
        self.threads = threads.into_iter().map(|(id, thread)| (id, self.shelved(thread))).collect();
        self.lists = ThreadLists::of(self.threads.values());
    }

    fn set_thread(&mut self, thread: Option<ThreadInfo>, id: &str) {
        if self.deletions.contains_key(id) {
            let Some(thread) = thread else {
                self.deleted_threads.remove(id);
                return self.drop_deletion(id);
            };
            self.deleted_threads.insert(id.to_string(), thread);
            return;
        }
        let thread = thread.map(|thread| self.shelved(thread));
        let before = match &thread {
            Some(thread) => self.threads.insert(id.to_string(), thread.clone()),
            None => self.threads.remove(id),
        };
        self.lists.change(before.as_ref(), thread.as_ref());
    }

    /// The thread in the part of the sidebar it is listed in here: a working one among the active
    /// ones while working threads have no shelf.
    fn shelved(&self, mut thread: ThreadInfo) -> ThreadInfo {
        if matches!(thread.section, Section::Active | Section::Working) {
            thread.section = if self.working_shelf() { thread.awake_section() } else { Section::Active };
        }
        thread
    }

    pub fn selected_thread(&self) -> Option<&ThreadInfo> {
        let Selection::Thread(id) = &self.selection else { return None };
        self.threads.get(id)
    }

    /// The thread whose agent started the open one.
    pub fn parent_thread(&self) -> Option<&ThreadInfo> {
        self.threads.get(self.selected_thread()?.parent_id()?)
    }

    pub fn selected_draft(&self) -> Option<&ThreadDraft> {
        let Selection::Draft(id) = &self.selection else { return None };
        self.thread_drafts.iter().find(|draft| &draft.id == id)
    }

    /// Every draft with something written in it, newest first. The open one is listed as it was
    /// when it was opened, and one being sent at once, until its thread takes its place, unless
    /// the working shelf lists it.
    pub fn listed_drafts(&self) -> Vec<ListedDraft> {
        let shelved = self.working_shelf();
        self.thread_drafts
            .iter()
            .rev()
            .filter_map(|draft| {
                if let Some(sending) = self.sending_drafts.get(&draft.id) {
                    return (!shelved).then(|| ListedDraft {
                        draft: draft.clone(),
                        preview: sending.preview(),
                        sending: true,
                    });
                }
                let written = if self.selection == Selection::Draft(draft.id.clone()) {
                    self.opened_draft_preview.clone()
                } else {
                    self.preview(draft)
                };
                written.map(|preview| ListedDraft { draft: draft.clone(), preview, sending: false })
            })
            .collect()
    }

    /// The drafts being sent, newest first, which the working shelf lists until their threads
    /// take their place.
    pub fn starting_drafts(&self) -> Vec<ListedDraft> {
        if !self.working_shelf() {
            return Vec::new();
        }
        self.thread_drafts
            .iter()
            .rev()
            .filter_map(|draft| {
                let sending = self.sending_drafts.get(&draft.id)?;
                Some(ListedDraft { draft: draft.clone(), preview: sending.preview(), sending: true })
            })
            .collect()
    }

    /// The first line of what was written in a draft, or what is attached to it. Nothing for a
    /// draft that is still empty.
    fn preview(&self, draft: &ThreadDraft) -> Option<String> {
        preview_of(&self.text(&draft.id), &self.attachment_names(&draft.id))
    }

    pub fn is_sending(&self, draft_id: &str) -> bool {
        self.sending_drafts.contains_key(draft_id)
    }

    /// The project with that id, a folder the user added or a server's "No project".
    pub fn project(&self, id: Option<&str>) -> Option<&Project> {
        let id = id?;
        self.projects.iter().chain(&self.no_projects).find(|project| project.id == id)
    }

    /// The projects a thread can start in, the one a thread was last started in first. A project
    /// without threads counts from when it was added.
    pub fn recent_projects(&self) -> Vec<&Project> {
        let mut last_used: HashMap<&str, f64> = HashMap::new();
        for thread in self.threads.values() {
            let used = last_used.entry(thread.project_id.as_str()).or_insert(0.);
            *used = used.max(thread.created_at);
        }
        let mut projects: Vec<&Project> = self.projects.iter().filter(|project| self.is_live(project)).collect();
        let used = |project: &Project| last_used.get(project.id.as_str()).copied().unwrap_or(project.created_at);
        projects.sort_by(|a, b| used(b).total_cmp(&used(a)).then_with(|| b.id.cmp(&a.id)));
        projects
    }

    pub fn server(&self, id: Option<&str>) -> Option<&Server> {
        let id = id?;
        self.servers.iter().find(|server| server.id == id)
    }

    /// The servers of the account, which threads start and go on on. A removed one only keeps its
    /// threads readable.
    pub fn live_servers(&self) -> impl Iterator<Item = &Server> {
        self.servers.iter().filter(|server| !server.removed)
    }

    pub fn has_live_servers(&self) -> bool {
        self.live_servers().next().is_some()
    }

    pub fn is_removed(&self, server_id: &str) -> bool {
        self.server(Some(server_id)).is_some_and(|server| server.removed)
    }

    /// Whether the thread is a copy of a removed server's, which can only be read.
    pub fn on_removed_server(&self, thread: &ThreadInfo) -> bool {
        self.is_removed(&thread.server_id)
    }

    /// Whether a thread can start in the project: its server wasn't removed.
    pub fn is_live(&self, project: &Project) -> bool {
        !self.is_removed(&project.server_id)
    }

    /// The "No project" of each server a thread can start on.
    pub fn live_no_projects(&self) -> impl Iterator<Item = &Project> {
        self.no_projects.iter().filter(|project| self.is_live(project))
    }

    /// The projects a new thread can start in, each once however many servers have it: the one
    /// a thread was last started in first, and "No project" last.
    pub fn pickable_projects(&self) -> Vec<&Project> {
        let mut seen = HashSet::new();
        let keys: Vec<&str> = self
            .recent_projects()
            .into_iter()
            .chain(self.live_no_projects())
            .map(|project| project.key.as_str())
            .filter(|key| seen.insert(*key))
            .collect();
        keys.into_iter().filter_map(|key| self.preferred_copy(key)).collect()
    }

    /// The project on each of the account's servers that has it, in the servers' order.
    pub fn copies(&self, key: &str) -> Vec<&Project> {
        let all: Vec<&Project> =
            self.projects.iter().chain(&self.no_projects).filter(|project| project.key == key).collect();
        self.live_servers()
            .filter_map(|server| all.iter().find(|project| project.server_id == server.id).copied())
            .collect()
    }

    /// The copy of the project a new thread starts in: the one its group picks when a group was
    /// picked last, the one the open thread or draft is in, then the one last picked, on a connected
    /// server before one that isn't.
    pub fn preferred_copy(&self, key: &str) -> Option<&Project> {
        let here = self.composer_project_id();
        if let Some(group) = self.picked_group(key) {
            let staying = self.project(here).map(|project| project.server_id.as_str());
            if let Some(copy) = self.group_copy(group, key, staying) {
                return Some(copy);
            }
        }
        let copies = self.copies(key);
        if let Some(copy) = copies.iter().find(|copy| Some(copy.id.as_str()) == here) {
            return Some(copy);
        }
        let picked = self.preferences.string(&preferences::new_server(key));
        let is_picked = |copy: &&&Project| picked.as_deref() == Some(copy.server_id.as_str());
        let connected: Vec<&Project> = copies
            .iter()
            .copied()
            .filter(|copy| self.server(Some(&copy.server_id)).is_some_and(Server::connected))
            .collect();
        connected
            .iter()
            .find(is_picked)
            .or(connected.first())
            .or_else(|| copies.iter().find(is_picked))
            .or(copies.first())
            .copied()
    }

    /// The servers the open draft's project is on, when it is on more than one.
    pub fn draft_project_copies(&self) -> Vec<&Project> {
        if self.selected_thread().is_some() {
            return Vec::new();
        }
        let Some(project) = self.project(self.selected_draft().and_then(|draft| draft.project_id.as_deref())) else {
            return Vec::new();
        };
        let copies = self.copies(&project.key);
        if copies.len() > 1 { copies } else { Vec::new() }
    }

    /// What ⌘⇧N and ⌘⌥N open: the project on the server picked for it, or the next server that has
    /// it while an empty draft is open there, so that pressing again goes through the servers.
    fn project_to_open(&self, key: &str) -> Option<&Project> {
        let copies = self.copies(key);
        let open = self.selected_draft().filter(|draft| self.preview(draft).is_none());
        let index =
            open.and_then(|draft| copies.iter().position(|copy| draft.project_id.as_deref() == Some(copy.id.as_str())));
        let Some(index) = index else { return self.preferred_copy(key) };
        Some(copies[(index + 1) % copies.len()])
    }

    /// The first project a thread can start in: a folder, else a server's "No project".
    fn first_live_project(&self) -> Option<&Project> {
        self.projects.iter().find(|project| self.is_live(project)).or_else(|| self.live_no_projects().next())
    }

    /// Whether the open thread's server was removed, so that it can only go on on another one.
    pub fn open_thread_removed(&self) -> bool {
        self.open_thread_removed_server().is_some()
    }

    /// The open thread's server, once it was removed.
    pub fn open_thread_removed_server(&self) -> Option<&Server> {
        let thread = self.selected_thread()?;
        self.server(Some(&thread.server_id)).filter(|server| server.removed)
    }

    fn composer_project_id(&self) -> Option<&str> {
        match self.selected_thread() {
            Some(thread) => Some(&thread.project_id),
            None => self.selected_draft()?.project_id.as_deref(),
        }
    }

    /// The open thread's project, as the thread works in it.
    pub fn thread_project(&self) -> Option<Project> {
        let thread = self.selected_thread()?;
        Some(self.project(Some(&thread.project_id))?.seen(thread))
    }

    fn draft_folder_project(&self) -> Option<Project> {
        if self.draft_uses_worktree() {
            return None;
        }
        self.project(self.selected_draft()?.project_id.as_deref()).cloned()
    }

    /// The project git works in from here: the open thread's, or the open draft's when its thread
    /// would start in the project's folder.
    pub fn git_project(&self) -> Option<Project> {
        let project = self.thread_project().or_else(|| self.draft_folder_project())?;
        self.can_use_git(&project).then_some(project)
    }

    /// The folder the right panel looks into: the one the open thread works in, or the project's
    /// when the open draft's thread would start there.
    pub fn panel_target(&self) -> Option<PanelTarget> {
        if self.chat_open() {
            return self.chat_panel_target();
        }
        let thread = self.selected_thread();
        let project =
            self.thread_project().or_else(|| self.project(self.selected_draft()?.project_id.as_deref()).cloned())?;
        // A thread without a project has no folder until it starts.
        let has_folder = !project.no_project || thread.is_some();
        let folder = if project.no_project {
            thread.map(|thread| thread.cwd.clone())
        } else {
            project.worktree.as_ref().map(|worktree| worktree.path.clone())
        };
        let folder = folder.unwrap_or_else(|| project.path.clone());
        let awaits_worktree = self.selected_thread().is_none() && self.draft_uses_worktree();
        let pull_request = (!awaits_worktree)
            .then(|| {
                self.selected_thread()
                    .and_then(|thread| thread.pull_request.as_ref())
                    .or_else(|| project.git.as_ref().and_then(|git| git.pull_request.as_ref()))
                    .map(|pull_request| pull_request.number)
            })
            .flatten();
        Some(PanelTarget {
            key: self.draft_key(),
            server_id: project.server_id.clone(),
            project_id: project.id.clone(),
            thread_id: self.selected_thread().map(|thread| thread.id.clone()),
            name: if has_folder { last_component(&folder) } else { project.name.clone() },
            has_folder,
            repository: has_folder && project.branch.is_some(),
            worktree: project.worktree.is_some(),
            awaits_worktree,
            pull_request,
        })
    }

    /// What the right panel says in place of what it can't show of an unlinked server.
    pub fn removed_note(&self, server_id: &str) -> Option<String> {
        let server = self.server(Some(server_id)).filter(|server| server.removed)?;
        Some(format!("“{}” is unlinked, so this thread is read-only.", server.short_name))
    }

    /// Why the right panel has nothing to show here, when it hasn't.
    pub fn panel_unavailable(&self) -> Option<String> {
        let Some(target) = self.panel_target() else { return Some("Add a project to see its files.".into()) };
        if let Some(note) = self.removed_note(&target.server_id) {
            return Some(note);
        }
        let Some(server) = self.server(Some(&target.server_id)).filter(|server| server.connected()) else {
            return Some("Your server isn't connected.".into());
        };
        (server.protocol_version < 7).then(|| format!("Update {} to see files and changes.", server.short_name))
    }

    /// Why the files and the changes can't be shown here, when they can't.
    pub fn folder_unavailable(&self) -> Option<String> {
        if let Some(reason) = self.panel_unavailable() {
            return Some(reason);
        }
        self.panel_target().filter(|target| !target.has_folder).map(|_| NO_FOLDER_YET.into())
    }

    /// The server a draft starts its thread on: its project's, or the first one.
    pub(super) fn server_of(&self, draft: &ThreadDraft) -> Option<&Server> {
        let project = self.project(draft.project_id.as_deref());
        self.server(project.map(|project| project.server_id.as_str())).or(self.live_servers().next())
    }

    /// What the composer's text and attachments are kept under: the open draft or thread.
    pub fn draft_key(&self) -> String {
        match &self.selection {
            Selection::Draft(id) | Selection::Thread(id) => id.clone(),
        }
    }

    /// What is written under the key, by whichever window wrote there last.
    pub(super) fn text(&self, key: &str) -> String {
        self.prefs.entry("drafts", key).unwrap_or_default()
    }

    pub(super) fn set_text(&mut self, text: String, key: &str) {
        if self.text(key) != text {
            self.typed_since_undo = true;
        }
        let mut kept: HashMap<String, String> = self.prefs.get("drafts").unwrap_or_default();
        let emptied = text.is_empty();
        if emptied {
            kept.remove(key);
        } else {
            kept.insert(key.to_string(), text);
        }
        self.prefs.set("drafts", kept);
        if emptied {
            self.drop_empty_follow_ups();
        }
    }

    // Preferences

    /// The first messages an earlier client kept itself, which the core doesn't have: they go back
    /// to their drafts, to be sent again.
    fn take_back_legacy_sending_drafts(&mut self) {
        let Some(legacy) = self.prefs.get::<HashMap<String, serde_json::Value>>("sendingDrafts") else { return };
        self.prefs.remove("sendingDrafts");
        for (draft_id, sending) in legacy {
            let Some(text) = sending.get("text").and_then(|text| text.as_str()) else { continue };
            self.put_text_back(&draft_id, text, &[]);
        }
    }

    fn load_preferences(&mut self, restoring: Option<String>) {
        self.take_back_legacy_sending_drafts();
        self.last_selection = if self.primary { self.prefs.string("selection") } else { restoring };
        let last = self.last_selection.clone();
        // The windows that open again beside the first one take the drafts they showed.
        let beside = if self.primary { crate::windows::reopening_beside(&self.prefs) } else { Vec::new() };
        let mut saved: Vec<ThreadDraft> = self.prefs.get("threadDrafts").unwrap_or_default();
        saved.retain(|draft| if self.primary { !beside.contains(&draft.id) } else { Some(&draft.id) == last.as_ref() });
        self.own_drafts = saved.iter().map(|draft| draft.id.clone()).collect();
        self.thread_drafts = saved
            .into_iter()
            .filter(|draft| {
                self.preview(draft).is_some()
                    || Some(&draft.id) == last.as_ref()
                    || !self.terminals_of(&draft.id).is_empty()
            })
            .collect();
        let restored = self.thread_drafts.iter().find(|draft| Some(&draft.id) == last.as_ref()).cloned();
        let restored_preview = self.prefs.string("openedDraftPreview").filter(|_| self.primary);
        let opened = match &restored {
            Some(draft) => draft.clone(),
            None => self.empty_draft(),
        };
        if opened.model.is_none() && opened.agent_account.is_none() && opened.effort.is_none() {
            self.draft_awaiting_server = Some(opened.id.clone());
        }
        let reopens_draft = restored.is_some();
        self.set_selection(Selection::Draft(opened.id.clone()));
        self.set_opened_draft_preview(restored.and(restored_preview));
        if reopens_draft {
            self.set_last_selection(None);
        }
        self.deletions = self.prefs.get("deletions").unwrap_or_default();
        self.bots.deletions = self.prefs.get(bots::BOT_DELETIONS).unwrap_or_default();
        self.bots.group_deletions = self.prefs.get(bots::GROUP_DELETIONS).unwrap_or_default();
    }

    /// Opens the draft or the thread, kept for the next launch.
    fn set_selection(&mut self, selection: Selection) {
        self.selection = selection;
        self.keep_selection();
    }

    /// The thread that was open when the app was last closed, until it has been opened again.
    pub(super) fn set_last_selection(&mut self, thread_id: Option<String>) {
        self.last_selection = thread_id;
        self.keep_selection();
    }

    /// What the window opens again at the next launch: the thread it waits to open, or what it shows.
    pub fn kept_selection(&self) -> String {
        self.last_selection.clone().unwrap_or_else(|| self.draft_key())
    }

    fn keep_selection(&mut self) {
        if !self.primary {
            return;
        }
        let kept = self.kept_selection();
        self.prefs.set("selection", kept);
    }

    /// What the open draft said when it was opened, kept for the next launch too.
    fn set_opened_draft_preview(&mut self, preview: Option<String>) {
        if self.primary {
            self.prefs.set("openedDraftPreview", preview.clone());
        }
        self.opened_draft_preview = preview;
    }

    /// Keeps this window's drafts, beside those of the others.
    fn save_thread_drafts(&mut self) {
        let mut drafts: Vec<ThreadDraft> = self.prefs.get("threadDrafts").unwrap_or_default();
        drafts.retain(|draft| !self.own_drafts.contains(&draft.id));
        drafts.extend(self.thread_drafts.iter().filter(|draft| self.own_drafts.contains(&draft.id)).cloned());
        self.prefs.set("threadDrafts", drafts);
    }

    /// Lets go of the drafts of a window that closes while others stay open: those with something
    /// written in them, or on their way, are the first window's from now on.
    pub fn give_drafts(&mut self) -> Vec<ThreadDraft> {
        let mut drafts = std::mem::take(&mut self.thread_drafts);
        self.save_thread_drafts();
        drafts.retain(|draft| {
            self.own_drafts.contains(&draft.id)
                && (!self.text(&draft.id).trim().is_empty() || self.is_sending(&draft.id))
        });
        drafts
    }

    pub fn take_drafts(&mut self, drafts: Vec<ThreadDraft>) {
        for draft in drafts {
            self.own_drafts.insert(draft.id.clone());
            self.thread_drafts.retain(|listed| listed.id != draft.id);
            self.thread_drafts.push(draft);
        }
        self.save_thread_drafts();
    }

    /// A draft that starts with what the last one was set to.
    fn add_draft(&mut self) -> ThreadDraft {
        let mut draft = ThreadDraft::new();
        draft.project_id = self.preferences.string(preferences::NEW_PROJECT);
        draft.project_id = self.group_placement(draft.project_id.as_deref(), false).or(draft.project_id);
        self.apply_last_settings(&mut draft);
        self.own_drafts.insert(draft.id.clone());
        self.thread_drafts.push(draft.clone());
        self.save_thread_drafts();
        draft
    }

    /// The model, account and effort are the server's, so each server keeps what was last chosen
    /// on it. A draft whose server isn't known yet keeps what it had.
    fn apply_last_settings(&mut self, draft: &mut ThreadDraft) {
        draft.access = self.preferences.get(preferences::NEW_ACCESS).unwrap_or(Access::Full);
        draft.worktree = Some(self.preferences.bool_or(preferences::NEW_WORKTREE, false));
        draft.base = None;
        let Some(server) = self.server_of(draft).map(|server| server.id.clone()) else {
            self.draft_awaiting_server = Some(draft.id.clone());
            return;
        };
        if self.draft_awaiting_server.as_ref() == Some(&draft.id) {
            self.draft_awaiting_server = None;
        }
        draft.model = self.preferences.string(&preferences::new_model(&server));
        draft.agent_account = self.preferences.string(&preferences::new_agent_account(&server));
        draft.effort = self.preferences.string(&preferences::new_effort(&server));
        self.move_to_roomier_account(draft);
    }

    /// Starts the draft on the account of its agent that has used the least of its limits and
    /// runs its model, where the settings say so. The next draft starts from the last choice again.
    fn move_to_roomier_account(&self, draft: &mut ThreadDraft) {
        let Some(server) = self.server_of(draft) else { return };
        if !server.account_switching.new_threads {
            return;
        }
        let Some((model, account)) = server.roomier_account(draft.model.as_deref(), draft.agent_account.as_deref())
        else {
            return;
        };
        if !model.named(draft.model.as_deref()) {
            draft.model = Some(model.id.clone());
        }
        draft.agent_account = Some(account.to_string());
    }

    /// Has the next draft start with what was just chosen, and only that.
    fn remember_choices(&mut self, draft: &ThreadDraft, before: &ThreadDraft) {
        let picked = self
            .project(draft.project_id.as_deref())
            .filter(|_| draft.project_id != before.project_id)
            .map(|project| (project.id.clone(), project.key.clone(), project.server_id.clone()));
        if let Some((project, key, server)) = picked {
            self.set_preference(preferences::NEW_PROJECT, project);
            self.set_preference(&preferences::new_server(&key), server);
        }
        if draft.worktree != before.worktree {
            self.set_preference(preferences::NEW_WORKTREE, draft.worktree == Some(true));
        }
        if draft.access != before.access {
            self.set_preference(preferences::NEW_ACCESS, draft.access);
        }
        let Some(server) = self.server_of(draft).map(|server| server.id.clone()) else { return };
        if self.server_of(before).map(|server| &server.id) != Some(&server) {
            return;
        }
        if draft.model != before.model {
            self.set_preference(&preferences::new_model(&server), draft.model.clone());
        }
        if draft.agent_account != before.agent_account {
            self.set_preference(&preferences::new_agent_account(&server), draft.agent_account.clone());
        }
        if draft.effort != before.effort {
            self.set_preference(&preferences::new_effort(&server), draft.effort.clone());
        }
    }

    /// A draft with nothing in it: the one that is already there, or a new one.
    fn empty_draft(&mut self) -> ThreadDraft {
        let empty =
            self.thread_drafts.iter().rposition(|draft| self.preview(draft).is_none() && !self.is_sending(&draft.id));
        if let Some(index) = empty {
            let mut draft = self.thread_drafts[index].clone();
            draft.from = None;
            draft.project_id = self.group_placement(draft.project_id.as_deref(), true).or(draft.project_id);
            self.apply_last_settings(&mut draft);
            self.thread_drafts[index] = draft.clone();
            self.save_thread_drafts();
            return draft;
        }
        self.add_draft()
    }

    /// Changes the open draft, and has the next draft start with what changed.
    fn update_draft(&mut self, change: impl FnOnce(&mut ThreadDraft)) {
        let Selection::Draft(id) = &self.selection else { return };
        let Some(index) = self.thread_drafts.iter().position(|draft| &draft.id == id) else { return };
        let before = self.thread_drafts[index].clone();
        change(&mut self.thread_drafts[index]);
        let draft = self.thread_drafts[index].clone();
        self.remember_choices(&draft, &before);
        self.save_thread_drafts();
    }

    /// Puts the open draft in a project. On another server, it keeps its model when that server
    /// runs it too, and starts with that server's last choices when it doesn't.
    fn move_draft(&mut self, project_id: Option<String>) {
        let Selection::Draft(id) = &self.selection else { return };
        let Some(index) = self.thread_drafts.iter().position(|draft| &draft.id == id) else { return };
        let before = self.thread_drafts[index].clone();
        let from = self.server_of(&before).map(|server| server.id.clone());
        let mut draft = before.clone();
        draft.project_id = project_id;
        draft.base = None;
        let to = self.server_of(&draft).map(|server| server.id.clone());
        if to != from && !self.keep_choices(&mut draft, from.as_deref()) {
            self.apply_last_settings(&mut draft);
        }
        self.thread_drafts[index] = draft.clone();
        self.remember_choices(&draft, &before);
        self.save_thread_drafts();
        if to != from {
            self.refresh_composer_models();
        }
    }

    /// Keeps the model, account and effort of a draft that moved from `old` to another server that
    /// runs its model, and has that server's next draft start with them.
    fn keep_choices(&mut self, draft: &mut ThreadDraft, old: Option<&str>) -> bool {
        if self.draft_awaiting_server.as_ref() == Some(&draft.id) {
            return false;
        }
        let (Some(old), Some(server)) = (self.server(old), self.server_of(draft)) else { return false };
        let server_id = server.id.clone();
        let remembered = self.preferences.string(&preferences::new_agent_account(&server_id));
        let kept = server.keeps(draft.model.as_deref(), draft.agent_account.as_deref(), old, remembered.as_deref());
        let Some((model, account)) = kept else { return false };
        draft.model = Some(model);
        draft.agent_account = Some(account);
        self.set_preference(&preferences::new_model(&server_id), draft.model.clone());
        self.set_preference(&preferences::new_agent_account(&server_id), draft.agent_account.clone());
        self.set_preference(&preferences::new_effort(&server_id), draft.effort.clone());
        self.move_to_roomier_account(draft);
        true
    }

    /// Has the open draft's server ask its agents what models they run, so that its menus offer
    /// what the thread would start with.
    fn refresh_composer_models(&mut self) {
        let Some(server) =
            self.composer_server(&ComposerScope::Main).filter(|server| server.connected() && server.refreshes_models())
        else {
            return;
        };
        let server_id = server.id.clone();
        self.request_then(&server_id, Request::RefreshModels, |_, _, _| {});
    }

    fn remove_draft(&mut self, id: &str) {
        let Some(index) = self.thread_drafts.iter().position(|draft| draft.id == id) else { return };
        let draft = self.thread_drafts.remove(index);
        self.save_thread_drafts();
        self.forget_draft(&draft);
    }

    /// Closes what a draft that is gone had open, and forgets what was written in it.
    fn forget_draft(&mut self, draft: &ThreadDraft) {
        let server_id = self.project(draft.project_id.as_deref()).map(|project| project.server_id.clone());
        if let Some(server_id) = server_id {
            self.close_draft_terminals(&draft.id, &server_id);
        }
        self.forget_tabs(&draft.id);
        self.attachments_by_key.remove(&draft.id);
        if self.own_drafts.contains(&draft.id) {
            self.set_text(String::new(), &draft.id);
        }
    }

    /// Keeps the open draft pointing at a project that exists, once the projects are known.
    fn ensure_draft_project(&mut self) {
        self.move_to_first_project();
        self.apply_last_settings_once_server_known();
    }

    fn move_to_first_project(&mut self) {
        if !self.ready {
            return;
        }
        let Some(draft) = self.selected_draft() else { return };
        if self.project(draft.project_id.as_deref()).is_some_and(|project| self.is_live(project)) {
            return;
        }
        let first = self.first_live_project().map(|project| project.id.clone());
        let Some(first) = first else { return };
        self.move_draft(Some(first));
    }

    /// Gives the draft opened at launch without choices of its own its server's last ones, once
    /// the cache has said which server that is.
    fn apply_last_settings_once_server_known(&mut self) {
        let Some(awaiting) = self.draft_awaiting_server.clone() else { return };
        if self.selection != Selection::Draft(awaiting.clone()) {
            return;
        }
        let Some(index) = self.thread_drafts.iter().position(|draft| draft.id == awaiting) else { return };
        let mut draft = self.thread_drafts[index].clone();
        let known = match &draft.project_id {
            None => self.has_live_servers(),
            Some(id) => self.project(Some(id)).is_some(),
        };
        if !known {
            return;
        }
        self.apply_last_settings(&mut draft);
        self.thread_drafts[index] = draft;
        self.save_thread_drafts();
    }

    /// Opens the thread that was open when the app was last closed, once it is known.
    fn restore_selection(&mut self, cx: &mut Context<Self>) {
        let Some(wanted) = self.last_selection.clone() else { return };
        if !self.threads.contains_key(&wanted) {
            return;
        }
        self.set_last_selection(None);
        let Some(draft) = self.selected_draft() else { return };
        if self.preview(draft).is_some() || self.is_sending(&draft.id) {
            return;
        }
        self.select(Selection::Thread(wanted), cx);
    }

    /// Shows an alert that says what went wrong, a server that couldn't be reached too.
    pub fn fail(&mut self, error: impl Into<CoreError>) {
        self.error_message = Some(error.into().message);
    }

    /// The account's name, when its sign-in gave one.
    pub fn account_name(&self) -> Option<&str> {
        self.account.user.as_ref()?.name.as_deref()
    }
}

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("MOTILE_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from);
    // Not the Mac app's folder, nor the server's on Linux: each is a device of its own.
    let (base, folder) = if cfg!(target_os = "macos") {
        (home().map(|home| home.join("Library/Application Support")), "Motile GPUI")
    } else if cfg!(windows) {
        (std::env::var_os("LOCALAPPDATA").map(PathBuf::from), "Motile GPUI")
    } else {
        let xdg = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        (xdg.or_else(|| home().map(|home| home.join(".local/share"))), "motile-gpui")
    };
    base.map(|base| base.join(folder)).unwrap_or_else(std::env::temp_dir)
}

fn device_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("scutil").arg("--get").arg("ComputerName").output() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }
    #[cfg(windows)]
    if let Some(name) = std::env::var("COMPUTERNAME").ok().filter(|name| !name.is_empty()) {
        return name;
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Computer".into())
}

/// `MOTILE_SERVER_ADDRS`, `key=address,…`: each device at an address of its own, as the dev
/// stack's gateway is.
fn direct_addrs() -> std::collections::HashMap<String, String> {
    let addresses = std::env::var("MOTILE_SERVER_ADDRS").unwrap_or_default();
    addresses
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, address)| (key.to_string(), address.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Continuation, ThreadDraft};

    #[test]
    fn a_draft_keeps_the_thread_it_goes_on_from_and_one_kept_before_has_none() {
        let kept = serde_json::json!({
            "id": "D", "project_id": "p", "model": null, "effort": null, "access": "full",
            "worktree": false, "base": null
        });
        let draft: ThreadDraft = serde_json::from_value(kept).unwrap();
        assert_eq!(draft.from, None);

        let from = Continuation { origin: "gone".into(), thread_id: "t".into(), title: "Fix the build".into() };
        let draft = ThreadDraft { from: Some(from.clone()), ..draft };
        let read: ThreadDraft = serde_json::from_value(serde_json::to_value(&draft).unwrap()).unwrap();
        assert_eq!(read.from, Some(from));
    }
}
