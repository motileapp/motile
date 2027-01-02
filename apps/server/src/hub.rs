//! The live state of every thread: whether a turn is running, what it has produced so far, and
//! who is watching. A turn is one run of the agent's CLI; its events are applied here, saved, and
//! sent to everyone with the thread open. Claude Code's process is talked to while it runs: it
//! asks before a tool call that needs approval and is told the thread's changed settings. It
//! outlives the turn while it monitors something: it then takes the next prompts itself, and
//! starts turns of its own. A message sent while a turn runs is queued until the turn ends, when
//! it starts the next one; sent now, the agent takes it at once, in the turn that runs. Codex's
//! process is asked for the thread and its turn, and answered what it asks, in the same way.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use motile_protocol::ask::{MAX_QUESTION, Plan, Question};
use motile_protocol::attachment_marks;
use motile_protocol::file_links;
use motile_protocol::gateway_wire::{AccountStatus, GatewayAccount};
use motile_protocol::models::is_named;
use motile_protocol::voice::VoiceWord;
use motile_protocol::wire::{
    AccountSkills, AccountSwitching, ActionRecord, Activity, Actor, ActorKind, Agent, AgentAccount, AgentInfo,
    AgentLimits, AgentNotice, AgentUpdate, AllServers, Approval, Ask, BackupState, BranchInstructions, CONTINUE_PROMPT,
    ChangedFile, ContextUsed, ContinueSettings, CopiedThread, DiffScope, EveryServerSetting, FileKind, GitAction,
    GitHubState, GitStage, GitStatus, Goal, GoalState, HandoffEnd, Interruption, Item, ItemKind, Media, MediaAt,
    MergeMethod, Message, ModelInfo, NewThread, NoticeEvent, OriginActivity, OriginUsage, PLAN_TOOL, PageAt,
    PointedFile, Preferences, ProgramState, Project, ProviderSignIn, PullRequest, PullRequestAction, QUESTION_TOOL,
    Queued, QueuedUpdate, Request, RunSettings, RunsOn, ServerInfo, ServerMap, ServerReason, ServerUpdate, Skill,
    SkillMention, Subagent, Thread, ThreadChange, ThreadParent, ToolCall, ToolStatus, TurnChanges, TurnOutcome,
    TurnStarter, TurnSummary, Worktree, bot_of_project, bot_project_id, keep_newer,
};
use motile_protocol::{error_text, now, select};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex, OwnedMutexGuard, broadcast, mpsc, oneshot, watch};
use tokio::task::AbortHandle;

use crate::actions;
use crate::activity::{self, Sender, Tally};
use crate::agents::environment::Environment;
use crate::agents::opencode::link::Cutter;
use crate::agents::opencode::tools::McpServers;
use crate::agents::{
    self, AgentEvent, Background, GoalChange, Parser, Prompt, Settings, ToolImage, Turn, claude, executable_name,
    models, opencode, skills, window_of,
};
use crate::ask;
use crate::computer_use::{BotScreens, ComputerUse};
use crate::files::{FileBytes, Readable};
use crate::find;
use crate::forks::{ForkAt, SessionFork};
use crate::generate::{self, Writer};
use crate::handoff::{self, Range};
use crate::history;
use crate::linear::Linear;
use crate::mcp::{self, McpAccess};
use crate::media::{self, MediaStore};
use crate::platform::{self, Stop};
use crate::pricing::{self, Prices};
use crate::pull_request_commands::{self, PullRequestCommands};
use crate::relocate;
use crate::ricrac::Ricrac;
use crate::screen::Screen;
use crate::sign_in::{SignIns, Started};
use crate::store::{Continuation, Purpose, Session, Store, StoredProject, StoredThread, StoredWorktree, TitleSource};
use crate::terminal::{Session as TerminalSession, Shown, Terminals};
use crate::ui_lookups::Lookups;
use crate::{
    agent_accounts, drafts, files, gateway, git, github, icons, limits, pacing, pull_requests, reply_files, resets,
    title, ui,
};

mod asks;
mod bots;
mod children;
mod dialogs;
mod forks;
mod groups;
mod highlights;
mod linked;
mod list;
mod memory_watch;
mod moved_media;
pub(crate) mod moved_work;
mod moves;
mod pages;
mod renewals;
mod restore;
mod routines;
mod server_groups;
mod side_chats;
mod skill_watch;
mod threads;
mod updates;

pub use children::{LONGEST_WAIT, WAIT};
pub use linked::Caller;
use motile_protocol::wire::{
    CheckStatus, EventKind, Mergeable, PullRequestDetail, PullRequestEdit, PullRequestSettings, PullRequestState,
    RunFilter, WorkflowRunAction, WorktreeCleanup, WriterPick, WriterPurpose, Writers,
};

const UPDATES_BUFFER: usize = 4096;
const ROOT_BYPASS_REFUSAL: &str = "cannot be used with root/sudo privileges";
/// Streamed text is written to disk at most this often, and when its block ends.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// What a running tool call prints is kept up to this many bytes, the latest of it.
const MOST_PRINTED: usize = 512 * 1024;
/// How long a branch's pull request is taken as known before GitHub is asked again.
pub const PULL_REQUEST_FRESH: Duration = Duration::from_secs(60);
/// How long the pull requests are taken as current while no client is connected to show them.
const PULL_REQUEST_FRESH_ALONE: Duration = Duration::from_secs(10 * 60);
/// How often a watched pull request is looked at.
pub const PULL_REQUEST_WATCH: Duration = Duration::from_secs(30);
/// How often the threads that wait for their usage limit are looked at.
pub const LIMITS_CHECK: Duration = Duration::from_secs(30);
/// How often the snoozed threads are looked at, for the ones whose time has come.
pub const SNOOZE_CHECK: Duration = Duration::from_secs(5);
/// How soon a merged worktree that couldn't go is tried again, doubling up to the second.
const MERGED_CLEANUP_RETRY: Duration = Duration::from_secs(2);
const MERGED_CLEANUP_RETRY_AT_MOST: Duration = Duration::from_secs(10 * 60);
/// How often a merged worktree git refused to remove is tried to be put back, waiting twice as
/// long each time from a fifth of a second.
const MOVE_BACK_TRIES: u32 = 8;
/// How long what the agents last said of their models is taken as current when a client asks.
const MODELS_FRESH: Duration = Duration::from_secs(60);
/// How long the skills a project's agents listed are offered before they are asked again.
const SKILLS_FRESH: Duration = Duration::from_secs(30);
/// How long listing skills may keep a client waiting before the log says so.
const SLOW_SKILLS: Duration = Duration::from_secs(1);
const DONE_ON_MERGE: &str = "done_on_merge";
const REMOVE_MERGED_WORKTREES: &str = "remove_merged_worktrees";
const PULL_DEFAULT_BRANCH: &str = "pull_default_branch";
const TEXT_MODEL: &str = "text_model";
const TEXT_EFFORT: &str = "text_effort";
const DICTATION_MODEL: &str = "dictation_model";
const DICTATION_EFFORT: &str = "dictation_effort";
const TEXT_AGENT: &str = "text_agent";
const DICTATION_AGENT: &str = "dictation_agent";
const ASK_MODEL: &str = "ask_model";
const ASK_EFFORT: &str = "ask_effort";
const ASK_AGENT: &str = "ask_agent";
/// How long a question waits for the model that reads it.
const ASK_WITHIN: Duration = Duration::from_secs(20);
const AGENT_ACCOUNTS: &str = "agent_accounts";
/// The models the agents' accounts last listed, served until they are asked again.
const MODELS: &str = "models";
const BRANCH_INSTRUCTIONS: &str = "branch_instructions";
const RANDOM_BRANCH_SUFFIX: &str = "random_branch_suffix";
const CONTINUE_AFTER_LIMITS: &str = "continue_after_limits";
const CONTINUE_AFTER_RESTARTS: &str = "continue_after_restarts";
const PICK_ACCOUNT_FOR_NEW_THREADS: &str = "pick_account_for_new_threads";
const SWITCH_ACCOUNTS_AT_LIMITS: &str = "switch_accounts_at_limits";
const COMPUTER_USE: &str = "computer_use";
const ANSWER_DIALOGS: &str = "answer_dialogs";
const AUTO_APPROVE: &str = "auto_approve";
/// Who allowed what the server allowed by itself.
const AUTO_APPROVED: Actor = Actor::Server { reason: ServerReason::Unknown };
const ALL_SERVERS: &str = "all_servers";
const PREFERENCES: &str = "preferences";
const AUTO_UPDATE: &str = "auto_update";
/// How often a server that updates itself looks for a new release when no client tells it of one.
const AUTO_UPDATE_EVERY: Duration = Duration::from_secs(30 * 60);
/// Set while the server restarts after its agents were stopped for it, whatever the settings say.
const CONTINUE_AFTER_THIS_RESTART: &str = "continue_after_this_restart";
/// The threads a start of the server is to continue, kept until a later start finds them continued,
/// so that a restart before they are doesn't drop them.
const TO_CONTINUE: &str = "to_continue";
/// How long a stopped agent has to save its session before it is killed.
const AGENTS_STOP_WITHIN: Duration = Duration::from_secs(2);
/// The same for OpenCode's sessions, whose commands get 3 seconds to stop.
const SESSIONS_STOP_WITHIN: Duration = Duration::from_secs(5);
const AGENTS_STOP_POLL: Duration = Duration::from_millis(25);
/// How long Claude Code's process waits for the thread's next message once its turn has ended, so
/// that the turn starts with its MCP servers connected.
const RESTING_PROCESS_STAYS: Duration = Duration::from_secs(2 * 60);
/// How often, and how many times, a session is looked at after a turn for whether its goal ended.
const GOAL_LOOKED_FOR_EVERY: Duration = Duration::from_millis(100);
const GOAL_LOOKS: u32 = 20;
/// How long the clients are told what the agents do on other servers after it changes, so that
/// their tool calls are told together.
const LINK_USE_TOLD_AFTER: Duration = Duration::from_secs(1);
/// How many of the agents' `read_thread` calls read at once.
const THREAD_READS: usize = 2;
/// The threads' folders kept as they are at once, as many start their turns after a restart.
const SNAPSHOTS_AT_ONCE: usize = 4;
/// How long a new process of Claude Code holds its first prompt for its MCP servers to connect.
const MCP_WAIT: Duration = Duration::from_secs(5);
const MCP_ASK_EVERY: Duration = Duration::from_millis(250);
/// How long a process that may start early is left between the first questions, which come as often
/// in all as `MCP_ASK_EVERY` has them, and end on one of its ticks.
const MCP_ASK_SOON_MS: [u64; 8] = [100, 100, 150, 200, 250, 350, 400, 450];
const PRICES: &str = "prices";
/// How often the gateway is asked what accounts it has, which Gateway accounts are pinned to.
const GATEWAY_ACCOUNTS_EVERY: Duration = Duration::from_secs(60);
/// How often what the agents' accounts have used is read.
const LIMITS_READ_EVERY: Duration = Duration::from_secs(5 * 60);
/// How recent a read of what the agents' accounts have used answers whoever asks for it, so that
/// clients and agents asking at once read the accounts once.
const LIMITS_ANSWER_WITHIN: Duration = Duration::from_secs(30);
const PRICES_STALE: Duration = Duration::from_secs(24 * 3600);
const PRICES_RETRY: Duration = Duration::from_secs(3600);
const MAX_INSTRUCTIONS_CHARS: usize = 4000;
const MAX_SETUP_CHARS: usize = 20_000;
/// A worktree's setup script installs what the work needs, which can take minutes.
const SETUP_TIMEOUT: Duration = Duration::from_secs(900);
const SETUP_OUTPUT_CHARS: usize = 4000;
/// Starts the names of the branches made for worktrees until the writer has named them.
const BRANCH_PREFIX: &str = "motile";
/// How long an uploaded file waits for the message it is attached to.
const UNSENT_UPLOADS_STAY: Duration = Duration::from_secs(24 * 3600);
const SWEEP_FILES_EVERY: Duration = Duration::from_secs(3600);
/// How long a file kept for a thread waits for the thread to show it.
const UNSHOWN_MEDIA_STAYS: Duration = Duration::from_secs(3600);
const NOTHING_TO_COMPACT: &str =
    "There is nothing to compact yet: the thread's agent has no conversation here to summarize.";
const NO_ROOM_FOR_HANDOFF: &str = "There isn't room in this model's context for what was said before. Pick a model \
     with a larger context, or start a new thread.";

/// What a client asked git to do in a project's folder.
pub struct GitRun {
    pub action: GitAction,
    /// The thread the work was done in.
    pub thread_id: Option<String>,
    pub message: Option<String>,
    pub paths: Vec<String>,
    pub new_branch: bool,
}

pub struct Hub {
    store: Arc<Store>,
    pub media: MediaStore,
    pub linear: Linear,
    pub ricrac: Ricrac,
    pub lookups: Lookups,
    /// The files of the folders searched by path lately.
    searched_folders: crate::project_search::Listings,
    environment: Environment,
    /// The server's own threads, each behind a lock of its own. A thread's lock is never waited for
    /// while another's is held, and the map is never held while a lock is waited for.
    threads: std::sync::Mutex<HashMap<String, Slot>>,
    /// Locked after a thread's when both are needed.
    projects: Mutex<Vec<StoredProject>>,
    /// What git last said about each folder threads work in: the projects' and the worktrees'.
    git: std::sync::Mutex<HashMap<String, GitRead>>,
    /// Where the files that clients upload are.
    attachments_folder: PathBuf,
    /// Where the worktrees are made, each in a folder named after its project.
    worktrees_folder: PathBuf,
    /// The folder of the "No project" project, which has a folder for each of its threads.
    no_project_folder: PathBuf,
    /// Which files outside a thread's folder the clients may read.
    readable: Readable,
    /// Where the bots' home folders are, each named after its bot.
    bots_folder: PathBuf,
    /// The bots, by id. Locked after a thread's when both are needed, and never held over a wait.
    bots: std::sync::Mutex<HashMap<String, bots::BotState>>,
    /// The time the bots' routines run by.
    clock: crate::routines::Clock,
    /// The group chats, by id. Locked before the bots when both are, and never held over a wait.
    groups: std::sync::Mutex<HashMap<String, groups::GroupState>>,
    /// The folders' lists of their files the replies' files are searched for in.
    listings: reply_files::Listings,
    /// The worktrees of the threads that work in one of their own, by thread.
    worktrees: std::sync::Mutex<HashMap<String, ThreadWorktree>>,
    /// The agents' accounts, the default ones first.
    agent_accounts: std::sync::Mutex<Vec<AgentAccount>>,
    /// The models the accounts run, as their agents last listed them.
    models: std::sync::Mutex<Vec<ModelInfo>>,
    /// When the agents were last asked for their models, held while they are asked.
    models_asked: Mutex<Option<Instant>>,
    /// The skills each account's agent listed in each project, by project and account.
    skills: std::sync::Mutex<HashMap<String, HashMap<String, ListedSkills>>>,
    /// The listing of each project's skills last started for each account.
    skill_listings: std::sync::Mutex<HashMap<(String, String), SkillListing>>,
    /// The skills of a project, once they changed.
    skill_updates: broadcast::Sender<Message>,
    /// What the agents highlight, as they do.
    highlighted: broadcast::Sender<Highlighted>,
    skill_watch: std::sync::Mutex<skill_watch::SkillWatch>,
    memory_watch: std::sync::Mutex<memory_watch::MemoryWatch>,
    /// The models and efforts the user picked to write with.
    writers: std::sync::Mutex<[(WriterPurpose, KeptPick); 3]>,
    /// How the user wants branches named.
    branch_instructions: std::sync::Mutex<Option<String>>,
    random_branch_suffix: AtomicBool,
    pull_request_settings: std::sync::Mutex<PullRequestSettings>,
    /// Wakes the task that cleans up the worktrees of archived threads whose pull requests merged.
    merged_cleanups: tokio::sync::Notify,
    /// The archived threads with a worktree and no pull request whose branch's was looked up, by
    /// id, with when they were archived then.
    pull_requests_looked_up: std::sync::Mutex<HashMap<String, u64>>,
    continue_settings: std::sync::Mutex<ContinueSettings>,
    account_switching: std::sync::Mutex<AccountSwitching>,
    /// The threads whose agents the last restart cut off that go on once the server serves.
    to_continue: std::sync::Mutex<Vec<String>>,
    /// The server is about to stop: its agents are let go, and nothing new starts.
    closing: AtomicBool,
    update: std::sync::Mutex<Option<ServerUpdate>>,
    backup: std::sync::Mutex<Option<BackupState>>,
    computer_use: Arc<ComputerUse>,
    /// The system dialogs open on the server's screen.
    open_dialogs: std::sync::Mutex<HashSet<String>>,
    /// The bots' screens: each its own, or the server's lent to one at a time.
    bot_screens: Arc<BotScreens>,
    screen: Arc<Screen>,
    terminals: Terminals,
    /// What the models cost at the API's prices, as last fetched.
    prices: std::sync::Mutex<Prices>,
    /// What the agents' accounts had used of their plans, and when that was read.
    limits: Mutex<Option<(Instant, Vec<AgentLimits>)>>,
    /// What was last seen of each watched thread's pull request, by thread.
    watched: std::sync::Mutex<HashMap<String, Seen>>,
    /// How many connections each client device has open.
    connected: std::sync::Mutex<HashMap<String, usize>>,
    /// Told when a client connects while none was.
    client_came: tokio::sync::Notify,
    /// The threads' folders being kept as they are, at most `SNAPSHOTS_AT_ONCE`.
    snapshots: tokio::sync::Semaphore,
    list_updates: broadcast::Sender<Message>,
    list_changes: std::sync::Mutex<list::ListChanges>,
    /// The tokens of the threads whose agents may read threads, and the port they read them on
    /// once that is served.
    mcp_tokens: Arc<mcp::Tokens>,
    mcp_port: std::sync::OnceLock<u16>,
    /// The way the Gateway accounts' agents reach the account's gateway, once that is served.
    gateway: std::sync::OnceLock<GatewayWay>,
    sign_ins: Arc<SignIns>,
    /// The threads agents started whose parents have news to hear, and where that is read.
    children_changed: mpsc::UnboundedSender<String>,
    children_changes: std::sync::Mutex<Option<mpsc::UnboundedReceiver<String>>>,
    /// The threads agents started whose parents were told how they are doing.
    children_told: broadcast::Sender<String>,
    /// How many of an agent's calls wait for each thread it started, by thread.
    waiting_on: std::sync::Mutex<HashMap<String, usize>>,
    /// The notices of other servers being heard now, by server and key: one sent again waits.
    hearing: std::sync::Mutex<linked::Hearing>,
    /// The threads agents started, by the agent that started each and the id it gave the request.
    started: std::sync::Mutex<HashMap<(String, String), String>>,
    /// The way to the account's other servers, once it is served.
    links: std::sync::OnceLock<Arc<crate::links::Links>>,
    /// What this server's agents do on the servers it links to.
    link_use: std::sync::Mutex<linked::LinkUse>,
    /// Wakes the task that delivers the notices other servers wait for.
    notices_due: tokio::sync::Notify,
    /// The threads that move here now, by their server and their id there.
    arriving: std::sync::Mutex<HashSet<(String, String)>>,
    /// The files of moved threads being fetched from the servers they were on, by id.
    coming_media: std::sync::Mutex<moved_media::ComingMedia>,
    /// Wakes the task that fetches them.
    moved_media_due: tokio::sync::Notify,
    link_use_changed: tokio::sync::Notify,
    /// The agents' `read_thread` calls that may read at once.
    thread_reads: tokio::sync::Semaphore,
    /// Wakes the task that hands the queued updates to their servers.
    updates_due: tokio::sync::Notify,
    /// When each of the account's other servers last said it had started or woken, by key.
    servers_back: std::sync::Mutex<std::collections::BTreeMap<String, f64>>,
    /// An update is being downloaded and put in place.
    pub(crate) updating: std::sync::atomic::AtomicBool,
    /// Wakes the task that looks for a new release, as the setting was just turned on.
    auto_update_due: tokio::sync::Notify,
    /// The agents' newest releases and the updates of their CLIs that run.
    agent_updates: crate::agents::updates::Updates,
    /// Wakes the task that looks for the agents' newest releases.
    agent_check_due: tokio::sync::Notify,
    auto_update: AtomicBool,
    /// It allows what agents with full access still ask for.
    auto_approve: AtomicBool,
    all_servers: std::sync::Mutex<AllServers>,
    server_map: std::sync::Mutex<ServerMap>,
    queued_updates: std::sync::Mutex<Vec<QueuedUpdate>>,
}

struct GatewayWay {
    tunnel: Arc<gateway::Tunnel>,
    port: u16,
    /// What the server's own calls through the gateway are made with.
    token: String,
    /// Where the Gateway accounts keep their folders.
    folder: PathBuf,
    /// The gateway's accounts as it last listed them, which Gateway accounts are pinned to, and when.
    pool: std::sync::Mutex<Vec<GatewayAccount>>,
    pool_read: std::sync::Mutex<Option<Instant>>,
    /// The slugs of the gateway's MCP servers that are on, as it last listed them, which every agent is
    /// given.
    mcp_servers: std::sync::Mutex<Vec<String>>,
}

impl GatewayWay {
    fn pool(&self) -> Vec<GatewayAccount> {
        self.pool.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn pool_read(&self) -> Option<Instant> {
        *self.pool_read.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A thread with the lock its work takes.
#[derive(Clone)]
struct Slot {
    live: Arc<Mutex<Live>>,
    /// The thread that started it, which never changes, so that a thread's family is known without
    /// its lock.
    parent: Option<ThreadParent>,
    /// The thread whose agent started it, which never changes either.
    started_by: Option<String>,
    /// The server that thread is on, when it is another one.
    started_on: Option<String>,
    /// The bot whose chat this is, which is never listed as a thread.
    bot: Option<String>,
    /// The group chat whose chat this is, which is never listed as a thread either.
    group: Option<String>,
    /// The thread as the clients were last told, for a list that doesn't wait while it works.
    announced: Arc<std::sync::Mutex<Thread>>,
    /// Held while its folder is kept as it is, so that its snapshots follow one another.
    snapshotting: Arc<Mutex<()>>,
}

impl Slot {
    fn new(live: Live) -> Self {
        let parent = live.stored.thread.parent.clone();
        let started_by = live.stored.started_by.clone();
        let started_on = live.stored.started_on.clone();
        let bot = live.stored.bot_id.clone();
        let group = live.stored.group_id.clone();
        let announced = Arc::new(std::sync::Mutex::new(live.stored.thread.clone()));
        let snapshotting = Arc::default();
        Self { live: Arc::new(Mutex::new(live)), parent, started_by, started_on, bot, group, announced, snapshotting }
    }

    /// The chat of a bot or of a group chat, which is never listed or used as a thread.
    fn is_chat(&self) -> bool {
        self.bot.is_some() || self.group.is_some()
    }

    /// The thread whose agent hears of this one: its parent, or the thread of another server whose
    /// agent started it, which is a root thread here.
    fn reports_to(&self) -> Option<ThreadParent> {
        if let Some(parent) = &self.parent {
            return Some(parent.clone());
        }
        let server = self.started_on.clone()?;
        Some(ThreadParent { thread_id: self.started_by.clone()?, server: Some(server), tool_id: None, side: false })
    }

    fn announced(&self) -> std::sync::MutexGuard<'_, Thread> {
        self.announced.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What the agent of a thread that watches its pull request was last told about.
#[derive(Clone, Default, PartialEq)]
struct Seen {
    checks_running: bool,
    /// The checks that failed, by name.
    failing: HashSet<String>,
    conflicting: bool,
    /// The comments and reviews that were there, by id.
    said: HashSet<String>,
}

/// What an account's agent listed of a project's skills, when, and the stamp of the folders it finds
/// them in, as it was before it was asked.
#[derive(Clone)]
struct ListedSkills {
    at: Instant,
    folders: u64,
    skills: Vec<Skill>,
}

/// An account's listing of a project's skills, of folders with the stamp `folders`. `ended` closes
/// once it ends.
#[derive(Clone)]
struct SkillListing {
    folders: u64,
    ended: watch::Receiver<()>,
}

impl SkillListing {
    fn runs(&self) -> bool {
        self.ended.has_changed().is_ok()
    }

    async fn wait(mut self) {
        while self.ended.changed().await.is_ok() {}
    }
}

#[derive(Clone)]
struct ThreadWorktree {
    project_id: String,
    path: String,
    branch: String,
    last_branch: String,
}

struct GitRead {
    status: GitStatus,
    /// The commit that was checked out when the pull request was looked up, and when that was.
    head: String,
    pull_request_read: Instant,
}

/// Whether the user allowed what the server asked, and what they chose.
type UserAnswer = (bool, HashMap<String, String>);

/// The agent of the thread highlighted `words` for the user.
#[derive(Clone, Debug)]
pub struct Highlighted {
    pub thread_id: String,
    pub words: String,
}

struct Live {
    stored: StoredThread,
    media: MediaStore,
    readable: Readable,
    highlighted: broadcast::Sender<Highlighted>,
    /// The passages the agent highlighted in the turn that runs and hasn't written yet.
    upcoming: Vec<highlights::Upcoming>,
    /// The message the agent is writing.
    writing: Option<String>,
    /// Items the running turn may still change, by id. Everything else is only on disk.
    open: HashMap<String, Item>,
    /// Open items whose latest text isn't on disk yet.
    unsaved: HashSet<String>,
    /// Told when a running tool call prints and when one ends, for those that watch one.
    printed: watch::Sender<()>,
    /// How many bytes were let go from the start of what a running tool call printed.
    unprinted: HashMap<String, usize>,
    last_flush: Instant,
    /// Streamed text that isn't a finished block yet, by item.
    held: HashMap<String, String>,
    last_delivery: Option<Instant>,
    activity: Activity,
    /// Carries what changes to the clients that have the thread open, and exists only while one does.
    updates: Option<broadcast::Sender<Arc<Message>>>,
    /// The tool call that started the agent whose items are being added.
    parent: Option<String>,
    run: Option<Run>,
    /// The processes it let go that may still be ending, which a folder waits for.
    let_go_of: Vec<Ending>,
    /// The turn starts when its folder is ready.
    preparing: Option<Preparing>,
    /// The item that ended a turn whose changes haven't been read yet.
    ended: Option<String>,
    /// Closes once what the last turn changed is read, which the next turn's start waits for:
    /// what its agent changes would be counted as the last's.
    reading_changes: Option<watch::Receiver<()>>,
    /// Who stopped the turn, until it has ended.
    stopped_by: Actor,
    /// Who moved the thread to another account, until its next turn notes the handoff.
    moved_by: Actor,
    /// Messages sent while the agent was working, until they are given to it.
    queued: Vec<Queued>,
    /// Messages given to the agent that it hasn't taken yet. They are in the transcript already.
    given: Vec<Queued>,
    /// The messages the next turn's prompt repeats, as the agent ended before it took them.
    repeated: Vec<String>,
    title_needs_refinement: bool,
    /// A command of the agent's merged, closed or reopened a pull request in the turn that runs.
    ended_pull_request: bool,
    /// What the agent says the turn that runs has cost so far.
    cost_usd: Option<f64>,
    /// The position of the user's last message, which starts the next turn.
    last_message_seq: Option<u64>,
    /// The turn the agent's process was started for.
    turn: Option<StartedTurn>,
    /// The agent didn't find the session it was to resume: the turn starts again with this prompt.
    retry: Option<Prompt>,
    /// The parent's session a new side chat's first turn goes on from, when the parent rested as it
    /// started. Without it, the side chat is told what the parent said.
    fork_from: Option<String>,
    /// The end of the last turn, until where it is in the agent's session is kept.
    unmarked: Option<String>,
    /// How far the turn that runs, or ended last, has come in the agent's session.
    mark: Option<String>,
    /// What the thread's agents read threads with.
    mcp_token: Option<String>,
    /// The model the agent's session runs, as it said.
    session_model: Option<String>,
    /// The handoff that waits to be told the model the new session runs.
    handoff_item: Option<String>,
    /// The skills the thread's messages started, which Claude Code is given as its commands.
    skills: Vec<SkillMention>,
    /// The question the agent that started the thread was told it asks.
    told_ask: Option<String>,
    /// The agent that started the thread was told it waits for its usage limit to reset.
    told_limit: bool,
    /// The agents that wrote to this thread with ask_bot or message_agent and hear its reply.
    askers: Vec<asks::Asker>,
    /// What the askers are told, once the hub next gets to it.
    answers: Vec<asks::Answer>,
    /// The threads the questions its agent asks came through, kept while their replies wake it.
    asked_through: Vec<String>,
    /// When its usage limit stopped it last.
    limited_at: Option<Instant>,
    /// How much of its context the session it resumes takes, which its activity says.
    context: Option<ContextUsed>,
    /// The row of the last compaction with its session, until the next request says what it left.
    compaction: Option<(String, String)>,
    /// How many tool calls of its own the transcript has, once they were counted.
    tools: Option<u64>,
    /// The thread was deleted while this waited for its lock.
    deleted: bool,
    /// The approvals the server asks for itself, of calls to the gateway's MCP servers, to link
    /// servers and to move the thread, by id: told the user's answer and what the user chose, or
    /// dropped as a refusal.
    server_asks: HashMap<String, oneshot::Sender<UserAnswer>>,
    /// The last messages, which go along unanswered as the thread moves. They are in the transcript
    /// already.
    unanswered: Vec<Queued>,
    /// What the turn that runs has done, kept once it ends.
    tally: Option<Tally>,
    /// The hidden turn that has a bot save its memory before a new session.
    quiet: Option<bots::Quiet>,
    /// The run of a bot's routine that the turn is.
    routine: Option<routines::RoutineTurn>,
    /// The members of a group chat that answer, one after another.
    members: Option<groups::Speaking>,
    /// The bot's memory, as the process that runs keeps it over its turns.
    memory: Option<bots::MemoryContext>,
    /// The bot's turn that runs, for what it changes of its memory.
    memory_turn: Option<bots::MemoryTurn>,
}

struct StartedTurn {
    prompt_id: String,
    prompt: Prompt,
    message_seq: u64,
    retried: bool,
    accepted: bool,
}

/// What happens before a turn's agent starts: the thread's worktree is made when it isn't
/// there, or set up again when its build files were cleared, and the folder is kept as the turn
/// finds it.
struct Preparing {
    task: AbortHandle,
    makes_worktree: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Preparation {
    Snapshot,
    MakeWorktree,
    SetUpAgain,
}

/// What runs a thread's agent: a process, with everything it starts in its group, or sessions on
/// a server that other threads share.
#[derive(Clone)]
enum Runner {
    Process(u32),
    Sessions(Cutter),
}

impl Runner {
    fn stop(&self, stop: Stop) {
        match self {
            Self::Process(process_id) => platform::stop_group(*process_id, stop),
            Self::Sessions(cutter) => match stop {
                Stop::Kill => cutter.cut(),
                Stop::Terminate => cutter.cut_keeping_unread(),
                // They are asked to stop by a line, and end by themselves once it is done.
                Stop::Interrupt => {}
            },
        }
    }

    /// How long after each other it is asked to stop more firmly when it goes on.
    fn escalation(&self) -> &'static [(u64, Stop)] {
        match self {
            Self::Process(_) => &[(1500, Stop::Terminate), (2500, Stop::Kill)],
            // Longer than the sessions and all they started may take to stop.
            Self::Sessions(_) => &[(12_000, Stop::Kill)],
        }
    }
}

struct Run {
    /// Tells it from the thread's runs before and after it.
    id: u64,
    runner: Runner,
    /// When the agent last went to work.
    started: Instant,
    interrupted: Arc<AtomicBool>,
    /// The turn has ended; a process that is still there is idle.
    received_result: bool,
    /// Since when the process has waited for the thread's next message, with nothing it started
    /// still running.
    resting: Option<Instant>,
    /// The context window it was started with, when that isn't its model's own.
    window: Option<u64>,
    /// Writes lines to the process's stdin, which closes when this is dropped.
    input: Option<mpsc::UnboundedSender<String>>,
    background: Background,
    /// The agent's own name for the turn that runs.
    turn_id: Option<String>,
    /// Antigravity takes messages into the turn that runs.
    steerable: bool,
    /// The MCP servers the process has: those it started with, or was given since.
    mcp: Option<McpAccess>,
    /// It was told how to use the computer use driver, as it started or with a prompt since.
    instructed: bool,
    /// It refused MCP servers it was given, so it isn't kept for another turn.
    stale: bool,
    /// It was ended as its thread moves, and what it still says of the messages that go along doesn't count.
    cut_off: bool,
    /// The turn that runs failed because the account's sign-in stopped working.
    signed_out: bool,
    /// True once the process and everything it started have ended.
    ended: watch::Receiver<bool>,
}

impl Run {
    /// None for sessions on a server, whose process other threads share.
    fn process_id(&self) -> Option<u32> {
        match self.runner {
            Runner::Process(process_id) => Some(process_id),
            Runner::Sessions(_) => None,
        }
    }
}

pub struct ListSubscription {
    pub first: Message,
    pub updates: broadcast::Receiver<Message>,
}

pub struct ThreadSubscription {
    pub reset: bool,
    pub activity: Activity,
    /// Ready to send.
    pub items: Vec<Item>,
    /// Where `items` start, when the client has no copy and they are only the last turns.
    pub start: Option<u64>,
    pub rev: u64,
    pub updates: broadcast::Receiver<Arc<Message>>,
}

impl Hub {
    /// `media_folder` is where the images and videos that threads show are kept,
    /// `attachments_folder` where the files that clients upload are, `worktrees_folder` where
    /// the worktrees of threads are made, `no_project_folder` where the threads started
    /// without a project work, and `computer_use_folder` where the computer use driver is kept.
    pub fn new(
        store: Store,
        media_folder: PathBuf,
        attachments_folder: PathBuf,
        worktrees_folder: PathBuf,
        no_project_folder: PathBuf,
        computer_use_folder: PathBuf,
        environment: Environment,
    ) -> anyhow::Result<Arc<Self>> {
        let environment = stop_git_above(environment, &no_project_folder);
        let home = environment.variables.get("HOME").map(String::as_str).unwrap_or_default();
        let media = MediaStore::new(media_folder, home);
        let data_folder = no_project_folder.parent().unwrap_or(&no_project_folder);
        let projects_folder = data_folder.join("projects");
        let _ = std::fs::create_dir_all(&projects_folder);
        let bots_folder = data_folder.join("bots");
        let _ = std::fs::create_dir_all(&bots_folder);
        let readable =
            Readable::new(home, data_folder, &[&worktrees_folder, &no_project_folder, &projects_folder, &bots_folder]);
        let link_use = linked::LinkUse::read(&store);
        let mut threads = store.load_threads()?;
        let highlighted = broadcast::channel(UPDATES_BUFFER).0;
        for stored in &mut threads {
            stored.thread.agents = link_use.working_for(&stored.thread.id);
        }
        let worktrees = threads.iter().filter_map(thread_worktree).collect();
        let mut queued = store.load_queued()?;
        let kept_accounts = store.setting(AGENT_ACCOUNTS).and_then(|kept| serde_json::from_str(&kept).ok());
        let accounts = agent_accounts::with_every_agent(kept_accounts.unwrap_or_default());
        let continue_settings = ContinueSettings {
            after_limits: store.setting(CONTINUE_AFTER_LIMITS).is_none_or(|value| value == "true"),
            after_restarts: store.setting(CONTINUE_AFTER_RESTARTS).is_none_or(|value| value == "true"),
        };
        let continues = continue_settings.after_restarts || store.setting(CONTINUE_AFTER_THIS_RESTART).is_some();
        store.set_setting(CONTINUE_AFTER_THIS_RESTART, None)?;
        let mut kept_to_continue: Vec<String> =
            store.setting(TO_CONTINUE).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default();
        let mut to_continue = Vec::new();
        let mut live = |mut stored: StoredThread| -> anyhow::Result<(String, Live)> {
            let thread = &stored.thread;
            let continuation = continuation_of(thread, &accounts, &environment);
            if let Some(kept) = stored.session_id.take() {
                store.adopt_session(&thread.id, &continuation, &kept, stored.next_seq.saturating_sub(1))?;
            }
            stored.session_id = store.session(&thread.id, &continuation)?.and_then(|session| session.session_id);
            let thread = &stored.thread;
            let cut_off = thread.running || thread.monitoring;
            let still_to_continue =
                kept_to_continue.contains(&thread.id) && matches!(thread.interruption, Some(Interruption::Restart));
            // No turn survives a restart, so what waited for one goes when the user sends it, unless
            // the thread goes on by itself. What waits for the usage limit still follows the thread.
            let goes_on = (cut_off && continues || still_to_continue) && stored.session_id.is_some();
            if goes_on && !kept_to_continue.contains(&thread.id) {
                kept_to_continue.push(thread.id.clone());
                store.set_setting(TO_CONTINUE, Some(&serde_json::to_string(&kept_to_continue)?))?;
            }
            let mut live = Live::new(stored, media.clone(), readable.clone(), highlighted.clone());
            live.queued = queued.remove(&live.stored.thread.id).unwrap_or_default();
            live.recover(&store)?;
            live.stored.thread.moving = None;
            live.activity.agents = live.stored.thread.agents;
            // Its parent was told of the limit before the restart, and hears when it goes on.
            live.told_limit = live.limited();
            let waits = goes_on || live.limited();
            for queued in &mut live.queued {
                queued.held = !waits;
            }
            if goes_on {
                to_continue.push(live.stored.thread.id.clone());
            }
            Ok((live.stored.thread.id.clone(), live))
        };
        let threads = threads.into_iter().map(&mut live).collect::<anyhow::Result<Vec<_>>>()?;
        // Loaded once the turns the restart cut off have ended, so that none of them shows as working.
        let chats: Vec<StoredThread> =
            threads.iter().filter(|(_, live)| live.stored.is_chat()).map(|(_, live)| live.stored.clone()).collect();
        let bot_states = bots::load(&store, &chats, &bots_folder, cfg!(target_os = "linux"))?;
        let group_chats = groups::load(&store, &chats)?;
        let threads = threads.into_iter().map(|(id, live)| (id, Slot::new(live))).collect();
        store.set_setting(TO_CONTINUE, Some(&serde_json::to_string(&to_continue)?))?;
        let mut projects = store.load_projects()?;
        ensure_no_project(&store, &mut projects, &no_project_folder)?;
        let projects = Mutex::new(projects);
        let (list_updates, _) = broadcast::channel(UPDATES_BUFFER);
        let git = std::sync::Mutex::default();
        let (children_changed, children_changes) = mpsc::unbounded_channel();
        let (children_told, _) = broadcast::channel(UPDATES_BUFFER);
        let computer_use = ComputerUse::new(
            computer_use_folder,
            &environment.variables,
            store.setting(COMPUTER_USE).is_some_and(|value| value == "true"),
            store.setting(ANSWER_DIALOGS).is_some_and(|value| value == "true"),
        );
        let hub = Arc::new(Self {
            children_changed,
            children_told,
            children_changes: std::sync::Mutex::new(Some(children_changes)),
            waiting_on: std::sync::Mutex::default(),
            hearing: std::sync::Mutex::default(),
            started: std::sync::Mutex::default(),
            links: std::sync::OnceLock::new(),
            link_use: std::sync::Mutex::new(link_use),
            notices_due: tokio::sync::Notify::new(),
            arriving: std::sync::Mutex::default(),
            coming_media: std::sync::Mutex::default(),
            moved_media_due: tokio::sync::Notify::new(),
            link_use_changed: tokio::sync::Notify::new(),
            thread_reads: tokio::sync::Semaphore::new(THREAD_READS),
            updates_due: tokio::sync::Notify::new(),
            servers_back: std::sync::Mutex::default(),
            updating: std::sync::atomic::AtomicBool::new(false),
            auto_update_due: tokio::sync::Notify::new(),
            agent_updates: Default::default(),
            agent_check_due: tokio::sync::Notify::new(),
            auto_update: AtomicBool::new(store.setting(AUTO_UPDATE).is_some_and(|value| value == "true")),
            auto_approve: AtomicBool::new(store.setting(AUTO_APPROVE).is_some_and(|value| value == "true")),
            all_servers: std::sync::Mutex::new(
                store.setting(ALL_SERVERS).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default(),
            ),
            server_map: std::sync::Mutex::new(
                store.setting(linked::SERVER_MAP).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default(),
            ),
            queued_updates: std::sync::Mutex::new(store.queued_updates().unwrap_or_default()),
            agent_accounts: std::sync::Mutex::new(accounts),
            models: std::sync::Mutex::new(
                store.setting(MODELS).and_then(|models| serde_json::from_str(&models).ok()).unwrap_or_default(),
            ),
            models_asked: Mutex::default(),
            skills: std::sync::Mutex::default(),
            skill_listings: std::sync::Mutex::default(),
            skill_updates: broadcast::channel(UPDATES_BUFFER).0,
            highlighted,
            skill_watch: std::sync::Mutex::default(),
            memory_watch: std::sync::Mutex::default(),
            writers: std::sync::Mutex::new(WriterPurpose::ALL.map(|purpose| {
                let kept = KeptPick::read(&store, purpose);
                (purpose, kept)
            })),
            branch_instructions: std::sync::Mutex::new(store.setting(BRANCH_INSTRUCTIONS)),
            random_branch_suffix: AtomicBool::new(
                store.setting(RANDOM_BRANCH_SUFFIX).is_none_or(|value| value == "true"),
            ),
            pull_request_settings: std::sync::Mutex::new(PullRequestSettings {
                done_on_merge: store.setting(DONE_ON_MERGE).is_some_and(|value| value == "true"),
                clean_merged_worktrees: match store.setting(REMOVE_MERGED_WORKTREES).as_deref() {
                    Some("true") => WorktreeCleanup::Delete,
                    Some("false") => WorktreeCleanup::Off,
                    _ => WorktreeCleanup::BuildFiles,
                },
                pull_default_branch: store.setting(PULL_DEFAULT_BRANCH).is_none_or(|value| value == "true"),
            }),
            merged_cleanups: tokio::sync::Notify::new(),
            pull_requests_looked_up: std::sync::Mutex::default(),
            continue_settings: std::sync::Mutex::new(continue_settings),
            account_switching: std::sync::Mutex::new(kept_account_switching(&store)),
            to_continue: std::sync::Mutex::new(to_continue),
            closing: AtomicBool::new(false),
            update: std::sync::Mutex::default(),
            backup: std::sync::Mutex::default(),
            screen: Screen::new(computer_use.clone()),
            bot_screens: BotScreens::new(computer_use.clone()),
            terminals: Terminals::default(),
            computer_use,
            open_dialogs: std::sync::Mutex::default(),
            prices: std::sync::Mutex::new(
                store.setting(PRICES).and_then(|prices| serde_json::from_str(&prices).ok()).unwrap_or_default(),
            ),
            limits: Mutex::default(),
            watched: std::sync::Mutex::default(),
            connected: std::sync::Mutex::default(),
            client_came: tokio::sync::Notify::new(),
            worktrees: std::sync::Mutex::new(worktrees),
            snapshots: tokio::sync::Semaphore::new(SNAPSHOTS_AT_ONCE),
            threads: std::sync::Mutex::new(threads),
            store: Arc::new(store),
            media,
            linear: Linear::from_environment(),
            ricrac: Ricrac::from_environment(),
            lookups: Lookups::default(),
            searched_folders: Default::default(),
            environment,
            projects,
            git,
            attachments_folder,
            worktrees_folder,
            no_project_folder,
            readable,
            bots_folder,
            bots: std::sync::Mutex::new(bot_states.into_iter().map(|state| (state.record.id.clone(), state)).collect()),
            clock: crate::routines::Clock::default(),
            listings: reply_files::Listings::default(),
            list_updates,
            list_changes: std::sync::Mutex::new(list::ListChanges::new()),
            mcp_tokens: Arc::default(),
            mcp_port: std::sync::OnceLock::new(),
            gateway: std::sync::OnceLock::new(),
            sign_ins: Arc::default(),
            groups: std::sync::Mutex::default(),
        });
        hub.restore_groups(group_chats);
        Ok(hub)
    }

    /// Serves the tools the agents read threads and start agents with. Agents started before it
    /// serves go without.
    pub async fn serve_mcp(self: &Arc<Self>) -> anyhow::Result<()> {
        let port = mcp::serve(Arc::downgrade(self), self.mcp_tokens.clone()).await?;
        let _ = self.mcp_port.set(port);
        Ok(())
    }

    /// Where the thread's agent reads threads and reaches the gateway's MCP servers, with the token of
    /// the thread.
    fn mcp_access(&self, live: &mut Live) -> Option<McpAccess> {
        let port = self.mcp_port.get()?;
        let mcp_servers = match self.gateway.get().filter(|way| way.tunnel.has_gateway()) {
            Some(way) => {
                let slugs = way.mcp_servers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                slugs
                    .into_iter()
                    .map(|slug| {
                        let url = gateway::mcp_server_url(way.port, &slug);
                        (slug, url)
                    })
                    .collect()
            }
            None => vec![],
        };
        let bot = self.brief_of(live);
        let path = if bot.is_some() { mcp::BOTS_PATH } else { mcp::THREADS_PATH };
        let acting = live.stored.bot_id.clone().or_else(|| live.speaking().map(str::to_string));
        let computer_use = match (self.computer_use.access(), acting.as_deref()) {
            (Some(driver), Some(bot_id)) => {
                Some(self.bot_driver_access(bot_id, driver, format!("http://127.0.0.1:{port}{}", mcp::BOT_DRIVER_PATH)))
            }
            (driver, _) => driver,
        };
        Some(McpAccess {
            url: format!("http://127.0.0.1:{port}{path}"),
            token: self.thread_token(live),
            mcp_servers,
            computer_use,
            bot,
        })
    }

    /// What the thread's agent reads threads and reaches the gateway with: a bot's agent, its tools.
    fn thread_token(&self, live: &mut Live) -> String {
        let (id, bot) = (&live.stored.thread.id, live.stored.is_chat());
        let tokens = &self.mcp_tokens;
        live.mcp_token.get_or_insert_with(|| if bot { tokens.mint_bot(id) } else { tokens.mint(id) }).clone()
    }

    /// Whether the thread's agent gets the computer use driver's tools only once it asks for them.
    /// OpenCode puts every tool it has in every request.
    pub async fn gets_screen_on_request(&self, thread_id: &str) -> bool {
        let Some(live) = self.live(thread_id).await else { return false };
        let mcp = live.run.as_ref().and_then(|run| run.mcp.as_ref());
        live.stored.thread.agent == Agent::OpenCode && mcp.is_some_and(|mcp| mcp.computer_use.is_some())
    }

    /// Has the thread's OpenCode load the computer use driver's tools, which its session has from
    /// then on, and says how their names start.
    pub async fn use_screen(&self, thread_id: &str) -> anyhow::Result<String> {
        let (servers, opencode, folder) = {
            let live = self.live(thread_id).await.context("This thread no longer exists.")?;
            let run = live.run.as_ref().context("The turn has ended.")?;
            let Runner::Sessions(link) = &run.runner else { bail!("You have the cua-driver tools already.") };
            let opencode = link.server().context("OpenCode has stopped.")?;
            (McpServers::of(run.mcp.as_ref(), thread_id), opencode, live.stored.thread.cwd.clone())
        };
        let names = servers.load_driver(&opencode, &folder).await?;
        let live = self.live(thread_id).await.context("This thread no longer exists.")?;
        self.change_session(&live.stored.thread, |session| session.uses_screen = true)?;
        Ok(names)
    }

    /// Gives every running Claude Code the MCP servers it is to have now.
    async fn send_mcp_setups(&self) {
        self.each_thread(|live| {
            self.send_mcp_setup(live);
            None::<()>
        })
        .await;
    }

    /// Gives the thread's running Claude Code the MCP servers it is to have now, when they changed
    /// since it last had them. Codex takes them with its next process.
    fn send_mcp_setup(&self, live: &mut Live) {
        let running = live.run.as_ref().is_some_and(|run| run.input.is_some() && !run.stale);
        if live.stored.thread.agent != Agent::Claude || !running {
            return;
        }
        let Some(mcp) = self.mcp_access(live) else { return };
        if live.run.as_ref().is_some_and(|run| run.mcp.as_ref() == Some(&mcp)) || !live.write(claude::mcp_lines(&mcp)) {
            return;
        }
        if let Some(run) = &mut live.run {
            let answers = |mcp: Option<&McpAccess>| {
                mcp.and_then(|mcp| mcp.computer_use.as_ref()).is_some_and(|driver| driver.answers_dialogs)
            };
            // Told again with its next prompt, now that it may answer dialogs.
            if answers(Some(&mcp)) && !answers(run.mcp.as_ref()) {
                run.instructed = false;
            }
            run.mcp = Some(mcp);
        }
    }

    /// Serves the way the Gateway accounts' agents reach the account's gateway over `endpoint`, and
    /// offers those accounts, which keep their folders in `folder` with the usual folders' skills
    /// and settings, while `key` says the account has a gateway.
    pub async fn serve_gateway(
        self: &Arc<Self>,
        endpoint: iroh::Endpoint,
        mut key: watch::Receiver<Option<String>>,
        folder: PathBuf,
    ) -> anyhow::Result<()> {
        let tunnel = gateway::Tunnel::new(endpoint, key.clone());
        let token = hex::encode(rand::random::<[u8; 32]>());
        let port =
            gateway::serve(tunnel.clone(), self.mcp_tokens.clone(), token.clone(), &folder, Arc::downgrade(self))
                .await?;
        for agent in agent_accounts::GATEWAY_AGENTS {
            if let Err(error) = gateway::follow_usual_settings(agent, &folder, port, &self.environment) {
                tracing::warn!("the Gateway account doesn't follow the usual settings: {error:#}");
            }
        }
        let way = GatewayWay {
            tunnel,
            port,
            token,
            folder,
            pool: std::sync::Mutex::default(),
            pool_read: std::sync::Mutex::default(),
            mcp_servers: std::sync::Mutex::default(),
        };
        if self.gateway.set(way).is_err() {
            bail!("The way to the gateway is served already.");
        }
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(GATEWAY_ACCOUNTS_EVERY);
            let mut first = true;
            loop {
                if !first {
                    tokio::select! {
                        changed = key.changed() => if changed.is_err() { return },
                        _ = every.tick() => {}
                    }
                }
                first = false;
                let has_gateway = key.borrow_and_update().is_some();
                let Some(hub) = hub.upgrade() else { return };
                if let Err(error) = hub.offer_gateway(has_gateway).await {
                    tracing::warn!("couldn't change the Gateway accounts: {error:#}");
                }
            }
        });
        Ok(())
    }

    /// Offers the Gateway accounts as the gateway's accounts are now, before an agent picks one.
    pub async fn follow_gateway(self: &Arc<Self>) {
        let Some(way) = self.gateway.get() else { return };
        if let Err(error) = self.offer_gateway(way.tunnel.has_gateway()).await {
            tracing::warn!("couldn't change the Gateway accounts: {error:#}");
        }
    }

    /// Offers the Gateway accounts while the account has a gateway, one pinned to each of its accounts
    /// too, and takes them away when it no longer has one, or no longer has the account, as a removed
    /// account is: their threads go on with their agents' defaults. While it has one, the usual
    /// accounts no one signed in to go, so the Gateway accounts are their agents' defaults. The
    /// gateway's accounts stay as they were while it can't be asked. What the accounts have used is
    /// read again when either changed, as it is when the server starts: the accounts it keeps are
    /// offered already, but the gateway's weren't listed when it first read them. Otherwise the
    /// pinned accounts take what the gateway's accounts have used from its list, which costs no read.
    async fn offer_gateway(self: &Arc<Self>, has_gateway: bool) -> anyhow::Result<()> {
        let Some(way) = self.gateway.get() else { return Ok(()) };
        let mut listed_others = false;
        let (mcp_servers, signed_out) = match has_gateway {
            true => {
                let (accounts, mcp_servers, signed_out) =
                    tokio::join!(way.tunnel.accounts(), way.tunnel.mcp_servers(), self.signed_out_usual());
                match accounts {
                    Ok(pool) => {
                        let mut kept = way.pool.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        let ids =
                            |pool: &[GatewayAccount]| pool.iter().map(|pooled| pooled.id.clone()).collect::<Vec<_>>();
                        listed_others = ids(&kept) != ids(&pool);
                        *kept = pool;
                        *way.pool_read.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
                    }
                    Err(error) => tracing::debug!("couldn't ask the gateway for its accounts: {error:#}"),
                }
                let mcp_servers = mcp_servers.unwrap_or_else(|error| {
                    tracing::debug!("couldn't ask the gateway for its MCP servers: {error:#}");
                    vec![]
                });
                (mcp_servers, signed_out)
            }
            false => (vec![], vec![]),
        };
        *way.mcp_servers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = mcp_servers;
        let pool = way.pool();
        self.send_mcp_setups().await;
        let offer = |accounts: Vec<AgentAccount>| {
            let offered = agent_accounts::with_gateway(accounts, has_gateway.then_some((way.folder.as_path(), &pool)));
            agent_accounts::without_signed_out_usual(offered, &signed_out)
        };
        let accounts = self.agent_accounts();
        if offer(accounts.clone()) == accounts {
            match listed_others {
                true => self.refresh_limits(),
                false => self.keep_pinned_limits(&accounts, &pool).await,
            }
            return Ok(());
        }
        // Every thread is held while the accounts change, and they are read again under it, as
        // another change may have come first.
        let mut threads = self.every_thread().await;
        let accounts = self.agent_accounts();
        let offered = offer(accounts.clone());
        if offered == accounts {
            drop(threads);
            match listed_others {
                true => self.refresh_limits(),
                false => self.keep_pinned_limits(&accounts, &pool).await,
            }
            return Ok(());
        }
        let gone: Vec<&AgentAccount> =
            accounts.iter().filter(|account| !offered.iter().any(|kept| kept.id == account.id)).collect();
        for account in &gone {
            let_go_of_account(&mut threads, &account.id);
        }
        self.keep_agent_accounts(offered.clone())?;
        for account in gone {
            let default = agent_accounts::default_of(&offered, account.agent);
            self.reload_sessions(&mut threads, &account.id, Some(&default))?;
        }
        drop(threads);
        self.refresh_limits();
        Ok(())
    }

    /// The usual accounts of the gateway's agents whose agents say no one is signed in to them. One
    /// whose agent can't say isn't among them.
    async fn signed_out_usual(&self) -> Vec<String> {
        let gateways = |account: &AgentAccount| agent_accounts::GATEWAY_AGENTS.contains(&account.agent);
        let unknown = self
            .agent_accounts()
            .into_iter()
            .filter(|account| gateways(account) && agent_accounts::is_usual(account) && account.email.is_none());
        let mut checks = tokio::task::JoinSet::new();
        for account in unknown {
            let environment = agent_accounts::environment(&self.environment, &account);
            checks.spawn(async move {
                match limits::login(account.agent, &environment).await {
                    Ok((None, _)) => Some(account.id),
                    Ok(_) => None,
                    Err(error) => {
                        tracing::debug!("couldn't ask who is signed in to {}: {error:#}", account.id);
                        None
                    }
                }
            });
        }
        let mut signed_out = vec![];
        while let Some(checked) = checks.join_next().await {
            if let Ok(Some(id)) = checked {
                signed_out.push(id);
            }
        }
        signed_out
    }

    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    fn lock_threads(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.threads.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn slot(&self, thread_id: &str) -> Option<Slot> {
        self.lock_threads().get(thread_id).cloned()
    }

    fn add_thread(&self, live: Live) {
        self.lock_threads().insert(live.stored.thread.id.clone(), Slot::new(live));
    }

    /// The thread, once nothing else works on it, while it is there.
    async fn live(&self, thread_id: &str) -> Option<OwnedMutexGuard<Live>> {
        let live = self.slot(thread_id)?.live.lock_owned().await;
        (!live.deleted).then_some(live)
    }

    async fn live_or(&self, thread_id: &str, gone: &'static str) -> anyhow::Result<OwnedMutexGuard<Live>> {
        self.live(thread_id).await.context(gone)
    }

    /// What `pick` takes from each thread, one thread at a time.
    async fn each_thread<T>(&self, mut pick: impl FnMut(&mut Live) -> Option<T>) -> Vec<T> {
        let slots: Vec<Slot> = self.lock_threads().values().cloned().collect();
        let mut picked = Vec::new();
        for slot in slots {
            let mut live = slot.live.lock().await;
            if !live.deleted {
                picked.extend(pick(&mut live));
            }
        }
        picked
    }

    /// Every thread at once, each locked in the order of its id, for what has to see them all as
    /// they are.
    async fn every_thread(&self) -> Vec<OwnedMutexGuard<Live>> {
        let mut slots: Vec<(String, Slot)> =
            self.lock_threads().iter().map(|(id, slot)| (id.clone(), slot.clone())).collect();
        slots.sort_by(|a, b| a.0.cmp(&b.0));
        let mut locked = Vec::new();
        for (_, slot) in slots {
            let live = slot.live.lock_owned().await;
            if !live.deleted {
                locked.push(live);
            }
        }
        locked
    }

    /// One of the server's own threads, as it is now.
    pub async fn thread(&self, thread_id: &str) -> Option<Thread> {
        Some(self.live(thread_id).await?.stored.thread.clone())
    }

    /// The agent of a thread, as it acts in another one.
    pub(crate) async fn agent_actor(&self, caller: &Caller) -> Actor {
        if let Some((server, remote)) = &caller.remote {
            return Actor::Agent {
                thread_id: remote.thread_id.clone(),
                agent: remote.agent,
                account: remote.account.clone(),
                model: remote.model.clone(),
                effort: remote.effort.clone(),
                server: Some(server.clone()),
            };
        }
        let Some(thread) = self.thread(&caller.thread_id).await else { return Actor::Unknown };
        Actor::Agent {
            thread_id: thread.id,
            agent: thread.agent,
            account: thread.agent_account,
            model: thread.model.unwrap_or_default(),
            effort: Some(thread.effort.unwrap_or_default()),
            server: None,
        }
    }

    /// The projects' names, by id.
    pub async fn project_names(&self) -> HashMap<String, String> {
        let projects = self.projects_of(&self.projects.lock().await);
        projects.into_iter().map(|project| (project.id, project.name)).collect()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn store_arc(&self) -> Arc<Store> {
        self.store.clone()
    }

    pub(super) fn queued_updates(&self) -> Vec<QueuedUpdate> {
        self.queued_updates.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    pub(super) fn refresh_queued_updates(&self) {
        let kept = self.store.queued_updates().unwrap_or_else(|error| {
            tracing::warn!("couldn't read the queued updates: {error:#}");
            Vec::new()
        });
        *self.queued_updates.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = kept;
    }

    pub fn server_info(&self) -> ServerInfo {
        ServerInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol: motile_protocol::PROTOCOL_VERSION,
            hostname: Environment::hostname(),
            home: self.environment.variables.get("HOME").cloned().unwrap_or_default(),
            projects_folder: Some(self.projects_folder().to_string_lossy().into_owned()),
            agents: self.agents(),
            models: self.models(),
            agent_accounts: self.agent_accounts().into_iter().map(agent_accounts::redacted).collect(),
            text_model: self.writer_pick(WriterPurpose::Text).model,
            writers: Some(Writers {
                text: self.writer_pick(WriterPurpose::Text),
                dictation: self.writer_pick(WriterPurpose::Dictation),
                ask: self.writer_pick(WriterPurpose::Ask),
            }),
            branch_instructions: self.branch_instructions(),
            pull_request_settings: self.pull_request_settings(),
            continue_settings: self.continue_settings(),
            account_switching: self.account_switching(),
            update: *self.update.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
            backup: self.backup.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone(),
            computer_use: Some(self.computer_use.info()),
            answer_dialogs: Some(self.computer_use.answers_dialogs()),
            auto_approve: Some(self.auto_approve.load(Ordering::Relaxed)),
            full_disk_access: self.computer_use.full_disk_access(),
            auto_update: Some(self.auto_updates()),
            screen: self.screen.info(),
            terminals: true,
            all_servers: Some(self.all_servers()),
            server_map: Some(self.server_map()),
            preferences: Some(self.preferences()),
            link_activity: self.link_activity(),
            machine: Some(crate::stats::machine()),
            queued_updates: self.queued_updates(),
            servers_back: self.servers_back.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone(),
            voice: true,
        }
    }

    /// Tells every client where the server's update is.
    pub fn set_update(&self, update: Option<ServerUpdate>) {
        *self.update.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = update;
        self.announce_server();
    }

    /// Tells every client how the server's backup stands.
    pub fn set_backup(&self, backup: Option<BackupState>) {
        *self.backup.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = backup;
        self.announce_server();
    }

    pub(crate) fn announce_server(&self) {
        let _ = self.list_updates.send(Message::Server { server: self.server_info() });
    }

    fn lock_agent_accounts(&self) -> std::sync::MutexGuard<'_, Vec<AgentAccount>> {
        self.agent_accounts.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn agent_accounts(&self) -> Vec<AgentAccount> {
        self.lock_agent_accounts().clone()
    }

    fn default_account(&self, agent: Agent) -> AgentAccount {
        agent_accounts::default_of(&self.agent_accounts(), agent)
    }

    /// The account the thread works with, or its agent's default one when that has gone.
    fn account_of(&self, thread: &Thread) -> AgentAccount {
        account_in(&self.agent_accounts(), thread)
    }

    /// When the limit of the thread's account resets, as its limits were last read: the gateway's
    /// account it is pinned to or that last answered it, or the server's own account.
    fn known_limit_reset(&self, live: &Live) -> Option<f64> {
        let thread = &live.stored.thread;
        let account = self.account_of(thread);
        if !limits_are_of_its_model(live) {
            return None;
        }
        let windows = if account.gateway {
            let way = self.gateway.get()?;
            let id = account.pin.clone().or_else(|| way.tunnel.placed(&thread.id))?;
            let pooled = way.pool().into_iter().find(|pooled| pooled.agent == account.agent && pooled.id == id)?;
            if let AccountStatus::Resting { until: Some(until) } = pooled.status {
                return Some(until).filter(|at| *at > now());
            }
            pooled.windows
        } else {
            let kept = self.limits.try_lock().ok()?;
            let (_, read) = kept.as_ref()?;
            let read = read.iter().find(|read| read.agent == account.agent && read.account_name == account.name)?;
            let counts = |window: &&motile_protocol::wire::LimitWindow| {
                account.agent != Agent::OpenCode || opencode::account::is_of_go(window)
            };
            read.windows.iter().filter(counts).cloned().collect()
        };
        let windows: Vec<_> = windows.iter().map(|window| (window.used_percent, window.resets_at)).collect();
        agents::fullest_reset(&windows).filter(|at| *at > now())
    }

    fn continuation(&self, thread: &Thread) -> Continuation {
        continuation_of(thread, &self.agent_accounts(), &self.environment)
    }

    /// The session of the thread's continuation that is there to resume.
    fn saved_session(&self, thread: &Thread) -> rusqlite::Result<Option<String>> {
        let session = self.store.session(&thread.id, &self.continuation(thread))?;
        Ok(session.and_then(|session| session.session_id))
    }

    /// Changes what is known of the session of the thread's continuation.
    fn change_session(&self, thread: &Thread, change: impl FnOnce(&mut Session)) -> rusqlite::Result<()> {
        let continuation = self.continuation(thread);
        let mut session = self.store.session(&thread.id, &continuation)?.unwrap_or_default();
        change(&mut session);
        self.store.save_session(&thread.id, &continuation, &session)
    }

    /// How much of its context the session the thread resumes takes. A thread without one starts
    /// its next turn with an empty context.
    fn context_used(&self, thread: &Thread) -> rusqlite::Result<Option<ContextUsed>> {
        let Some(session) = self.store.session(&thread.id, &self.continuation(thread))? else { return Ok(None) };
        let Some(tokens) = session.session_id.as_ref().and(session.context_used) else { return Ok(None) };
        Ok(Some(ContextUsed { tokens, window: self.context_window(thread, &session) }))
    }

    /// The context window of the thread's session: what its agent said, or else the one picked for
    /// the thread, the one its model is listed with, or the most the prices' list says it reads.
    fn context_window(&self, thread: &Thread, session: &Session) -> Option<u64> {
        let id = thread.model.as_deref().or(session.model.as_deref());
        let listed = |id: &str| {
            let models = self.models();
            let model = models.iter().find(|model| model.agent == thread.agent && is_named(model, id))?;
            model.contexts.iter().find(|context| context.model == id)?.window()
        };
        let priced = |id: &str| self.prices.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).context_window(id);
        let known = session.context_window.or_else(|| listed(id?)).or_else(|| priced(id?));
        known.filter(|window| *window > 0)
    }

    /// Has the thread run `model` from its next turn on. The context window its session had is no
    /// longer known once the model is to run with another.
    fn set_model(&self, thread: &mut Thread, model: Option<String>) -> rusqlite::Result<()> {
        let before = window_of(thread.agent, thread.model.as_deref());
        thread.model = model;
        if window_of(thread.agent, thread.model.as_deref()) == before {
            return Ok(());
        }
        let continuation = self.continuation(thread);
        let Some(mut session) = self.store.session(&thread.id, &continuation)? else { return Ok(()) };
        session.context_window = None;
        self.store.save_session(&thread.id, &continuation, &session)
    }

    /// Tells the thread's clients how much of its context the session takes, when that changed.
    fn refresh_context(&self, live: &mut Live) -> rusqlite::Result<()> {
        let context = self.context_used(&live.stored.thread)?;
        if live.context != context {
            live.context = context;
            live.send_activity();
        }
        Ok(())
    }

    fn account_environment(&self, account: &AgentAccount) -> Environment {
        let environment = agent_accounts::environment(&self.environment, account);
        match self.gateway.get().filter(|_| account.gateway) {
            Some(way) => environment.with(gateway::variables(account.agent, way.port, &way.token)),
            None => environment,
        }
    }

    fn shares_sessions(&self, one: &AgentAccount, other: &AgentAccount) -> bool {
        one.agent == other.agent
            && agent_accounts::sessions_folder(one, &self.environment)
                == agent_accounts::sessions_folder(other, &self.environment)
    }

    fn keep_agent_accounts(self: &Arc<Self>, accounts: Vec<AgentAccount>) -> anyhow::Result<()> {
        let accounts = agent_accounts::in_agent_order(accounts);
        self.store.set_setting(AGENT_ACCOUNTS, Some(&serde_json::to_string(&accounts)?))?;
        *self.lock_agent_accounts() = accounts;
        self.announce_server();
        let hub = self.clone();
        tokio::spawn(async move { hub.refresh_models().await });
        Ok(())
    }

    pub fn models(&self) -> Vec<ModelInfo> {
        self.models.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Asks each account's agent what models it runs, after any asking under way, and tells the
    /// clients when that changed.
    pub async fn refresh_models(&self) {
        let mut asked = self.models_asked.lock().await;
        self.ask_models(None).await;
        *asked = Some(Instant::now());
    }

    /// Deletes the empty conversations that listing the models left in Antigravity's accounts.
    pub fn clear_antigravity_leftovers(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            if hub.environment.executable(Agent::Antigravity).is_none() {
                return;
            }
            for account in hub.agent_accounts().into_iter().filter(|account| account.agent == Agent::Antigravity) {
                match agents::antigravity::leftovers::clear(&hub.account_environment(&account)).await {
                    Ok(0) => {}
                    Ok(cleared) => tracing::info!("deleted {cleared} empty conversations of Antigravity's"),
                    Err(error) => tracing::warn!("couldn't delete Antigravity's empty conversations: {error:#}"),
                }
            }
        });
    }

    /// Asks OpenCode's accounts for their models again whenever OpenCode says that they changed.
    pub fn keep_opencode_models_current(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                hub.environment.opencode.models_changed().await;
                // It says so several times while it reads its settings.
                tokio::time::sleep(Duration::from_millis(500)).await;
                let _asked = hub.models_asked.lock().await;
                hub.ask_models(Some(Agent::OpenCode)).await;
            }
        });
    }

    /// Asks the agents what models they run in the background, unless they are being asked or
    /// were within the last minute, so that a client that connects or starts a thread soon
    /// offers what they would.
    pub fn refresh_models_soon(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut asked = hub.models_asked.lock().await;
            if asked.is_some_and(|at| at.elapsed() < MODELS_FRESH) {
                return;
            }
            hub.ask_models(None).await;
            *asked = Some(Instant::now());
        });
    }

    /// Asks each account's agent what models it runs, the accounts at once. What an account last
    /// listed stays while its agent doesn't answer, and a default effort it can't say now stays
    /// as it was. With `only`, the other agents' stay as they are.
    async fn ask_models(&self, only: Option<Agent>) {
        let known = self.models();
        let (pinned, asked): (Vec<_>, Vec<_>) =
            self.agent_accounts().into_iter().partition(|account| account.pin.is_some());
        let asks: Vec<_> = asked
            .into_iter()
            .map(|account| {
                let environment = self.account_environment(&account);
                let is_asked = only.is_none_or(|only| only == account.agent);
                let stays = known.iter().filter(|model| !is_asked && model.account == account.id).cloned().collect();
                tokio::spawn(async move {
                    let mut signed_in = None;
                    let models = match (account.agent, environment.executable(account.agent)) {
                        _ if !is_asked => Some(stays),
                        (_, None) => Some(Vec::new()),
                        (Agent::Claude, Some(_)) => models::claude_models(&environment).await,
                        (Agent::Codex, Some(_)) => models::codex_models(&environment).await,
                        // Antigravity's limits aren't read, which says who is signed in to the
                        // others' accounts, so its sign-in to list them says it.
                        (Agent::Antigravity, Some(_)) => {
                            let listed = models::antigravity_models(&environment).await;
                            let authenticated = listed.as_ref().map(|(_, authenticated)| authenticated);
                            signed_in = limits::antigravity_signed_in(&account, &environment, authenticated).await;
                            listed.map(|(models, _)| models)
                        }
                        (Agent::OpenCode, Some(_)) => {
                            let who = opencode::account::signed_in(&environment).await;
                            let who = who.inspect_err(|error| tracing::debug!("OpenCode's sign-ins: {error:#}")).ok();
                            signed_in = who.map(|names| (names, None));
                            opencode::account::models(&environment).await
                        }
                    };
                    (account, models, signed_in)
                })
            })
            .collect();
        let mut listed = Vec::new();
        let mut signed_in = Vec::new();
        for ask in asks {
            let Ok((account, models, who)) = ask.await else { continue };
            if let Some((email, plan)) = who {
                signed_in.push((account.id.clone(), email, plan));
            }
            let Some(models) = models else {
                tracing::warn!("{:?} didn't list the models of its {} account", account.agent, account.name);
                listed.extend(known.iter().filter(|model| model.account == account.id).cloned());
                continue;
            };
            let models = models.into_iter().map(|model| ModelInfo { account: account.id.clone(), ..model });
            listed.extend(models.map(|model| with_known_default(model, &known)));
        }
        let pinned_models: Vec<ModelInfo> = pinned
            .iter()
            .flat_map(|account| {
                let placing = agent_accounts::gateway_id(account.agent);
                let models = listed.iter().filter(move |model| model.account == placing);
                models.map(|model| ModelInfo { account: account.id.clone(), ..model.clone() })
            })
            .collect();
        listed.extend(pinned_models);
        self.note_who_signed_in(signed_in);
        if listed != known {
            self.keep_models(listed);
        }
        self.renew_models().await;
    }

    fn keep_models(&self, listed: Vec<ModelInfo>) {
        match serde_json::to_string(&listed) {
            Ok(kept) => {
                if let Err(error) = self.store.set_setting(MODELS, Some(&kept)) {
                    tracing::warn!("couldn't keep the models the agents listed: {error:#}");
                }
            }
            Err(error) => tracing::warn!("couldn't keep the models the agents listed: {error:#}"),
        }
        *self.models.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = listed;
        self.announce_server();
    }

    /// Adds an account of an agent or changes one. Threads whose sessions it no longer has start
    /// new ones, told what was said.
    pub async fn save_agent_account(self: &Arc<Self>, account: AgentAccount) -> anyhow::Result<String> {
        self.keep_agent_account(account, None).await
    }

    /// Saves the account, signed in as `signed_in_as` when that is known already.
    async fn keep_agent_account(
        self: &Arc<Self>,
        account: AgentAccount,
        signed_in_as: Option<(Option<String>, Option<String>)>,
    ) -> anyhow::Result<String> {
        let mut threads = self.every_thread().await;
        let accounts = self.agent_accounts();
        let mut account = agent_accounts::checked(account, &accounts)?;
        agent_accounts::prepare(&account, &self.environment)?;
        let before = accounts.iter().find(|kept| kept.id == account.id);
        // Who is signed in is known again once the agent has said, unless it signs in as before.
        (account.email, account.plan, account.sign_in_again) = match (signed_in_as, before) {
            (Some((email, plan)), _) => (email, plan, false),
            (None, Some(before)) if before.folder == account.folder && before.variables == account.variables => {
                (before.email.clone(), before.plan.clone(), before.sign_in_again)
            }
            _ => (None, None, false),
        };
        let moves_sessions = before.is_some_and(|before| !self.shares_sessions(before, &account));
        if moves_sessions {
            ensure_idle(&threads, &account.id)?;
        }
        let_go_of_account(&mut threads, &account.id);
        let id = account.id.clone();
        let mut accounts = accounts;
        match accounts.iter_mut().find(|kept| kept.id == account.id) {
            Some(kept) => *kept = account,
            None => accounts.push(account),
        }
        self.keep_agent_accounts(accounts)?;
        if moves_sessions {
            self.reload_sessions(&mut threads, &id, None)?;
        }
        drop(threads);
        self.refresh_limits();
        Ok(id)
    }

    /// Starts signing the account in, as the form has it, and answers with the page to sign in on.
    /// One to a provider of OpenCode's that needs no page is done at once. `browser_here` is whether
    /// the client's browser runs on this machine.
    pub async fn start_sign_in(
        self: &Arc<Self>,
        account: AgentAccount,
        provider: Option<ProviderSignIn>,
        browser_here: bool,
    ) -> anyhow::Result<Message> {
        let (form, account) = (account.clone(), agent_accounts::signing_in(account, &self.agent_accounts())?);
        let environment = agent_accounts::environment(&self.environment, &account);
        let started = match (account.agent, provider) {
            (Agent::OpenCode, Some(provider)) => {
                agent_accounts::checked(form.clone(), &self.agent_accounts())?;
                match opencode::sign_in::start(&environment, &provider).await? {
                    opencode::sign_in::Started::Done => {
                        return self.keep_signed_in(form, Agent::OpenCode, &environment, None).await;
                    }
                    opencode::sign_in::Started::Page(attempt) => {
                        self.sign_ins.keep_page(attempt, environment, account.folder).await
                    }
                }
            }
            (agent, _) => self.sign_ins.start(agent, environment, account.folder, browser_here).await?,
        };
        let Started { id, url, code, ends_with, notice } = started;
        Ok(Message::SignInLink { id, url, code, ends_with, notice })
    }

    /// Whom an OpenCode account, as the form has it, can sign in to and is signed in to.
    pub async fn sign_in_providers(&self, account: AgentAccount) -> anyhow::Result<Message> {
        let server = self.opencode_server(account).await?;
        Ok(Message::SignInProviders { providers: opencode::sign_in::providers(&server).await? })
    }

    pub async fn sign_out_of_provider(
        self: &Arc<Self>,
        account: AgentAccount,
        provider: &str,
    ) -> anyhow::Result<Message> {
        let server = self.opencode_server(account).await?;
        opencode::sign_in::sign_out(&server, provider).await?;
        let providers = opencode::sign_in::providers(&server).await?;
        let hub = self.clone();
        tokio::spawn(async move { hub.refresh_models().await });
        Ok(Message::SignInProviders { providers })
    }

    async fn opencode_server(&self, account: AgentAccount) -> anyhow::Result<opencode::server::Lease> {
        let account = agent_accounts::signing_in(account, &self.agent_accounts())?;
        anyhow::ensure!(account.agent == Agent::OpenCode, "Only OpenCode signs in to providers.");
        let environment = agent_accounts::environment(&self.environment, &account);
        environment.opencode.lease(&environment).await
    }

    /// Finishes a sign-in with the code its page showed, saves the account, and answers with who
    /// signed in.
    pub async fn finish_sign_in(
        self: &Arc<Self>,
        id: &str,
        code: &str,
        account: AgentAccount,
    ) -> anyhow::Result<Message> {
        let finished = async {
            let folder = agent_accounts::checked(account.clone(), &self.agent_accounts())?.folder;
            self.sign_ins.finish(id, code, &folder).await
        };
        let save =
            async |agent, environment, said| self.keep_signed_in(account.clone(), agent, &environment, said).await;
        self.sign_ins.save_once(id, finished, save).await
    }

    async fn keep_signed_in(
        self: &Arc<Self>,
        account: AgentAccount,
        agent: Agent,
        environment: &Environment,
        said: Option<String>,
    ) -> anyhow::Result<Message> {
        let signed_in_as = limits::login(agent, environment)
            .await
            .inspect_err(|error| tracing::warn!("couldn't read who signed in: {error:#}"))
            .ok()
            .map(|(email, plan)| (email.or(said), plan));
        let account = self.keep_agent_account(account, signed_in_as.clone()).await?;
        self.note_sign_in(&account, true);
        let (email, plan) = signed_in_as.unwrap_or_default();
        Ok(Message::SignedIn { account, email, plan })
    }

    pub async fn cancel_sign_in(&self, id: &str) {
        self.sign_ins.cancel(id).await;
    }

    /// Removes an account. Its threads go on with the agent's default account, which is the next
    /// one when it was the default.
    pub async fn remove_agent_account(self: &Arc<Self>, id: &str) -> anyhow::Result<()> {
        let mut threads = self.every_thread().await;
        let mut accounts = self.agent_accounts();
        let account =
            accounts.iter().find(|account| account.id == id).context("That account is no longer on your server.")?;
        if account.gateway {
            bail!("The Gateway account goes when your gateway does.");
        }
        let agent = account.agent;
        if !accounts.iter().any(|other| other.agent == agent && other.id != id) {
            bail!(
                "This is your server's only {} account. Add another before removing it.",
                agent_accounts::agent_name(agent)
            );
        }
        ensure_idle(&threads, id)?;
        let_go_of_account(&mut threads, id);
        accounts.retain(|account| account.id != id);
        let default = agent_accounts::default_of(&accounts, agent);
        self.keep_agent_accounts(accounts)?;
        self.reload_sessions(&mut threads, id, Some(&default))
    }

    /// Makes the account its agent's default, which new threads start with.
    pub fn make_agent_account_default(self: &Arc<Self>, id: &str) -> anyhow::Result<()> {
        let accounts = agent_accounts::made_default(self.agent_accounts(), id)?;
        self.keep_agent_accounts(accounts)
    }

    /// Has the account's threads, or with `moving` the threads it had, which go to that account,
    /// go on with the sessions of the folder the account keeps them in now.
    fn reload_sessions(
        &self,
        threads: &mut [OwnedMutexGuard<Live>],
        id: &str,
        moving: Option<&AgentAccount>,
    ) -> anyhow::Result<()> {
        for live in threads.iter_mut().filter(|live| live.stored.thread.agent_account == id) {
            if let Some(to) = moving {
                live.stored.thread.agent_account = to.id.clone();
            }
            live.stored.session_id = self.saved_session(&live.stored.thread)?;
            self.store.save_thread(&live.stored)?;
            self.announce(&live.stored.thread);
        }
        Ok(())
    }

    /// Reads what the accounts have used in the background, which also says who they are.
    pub fn refresh_limits(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move { hub.read_limits(Duration::ZERO).await });
    }

    /// Reads what the accounts have used every few minutes while a client is connected, and as one
    /// connects, so that a client never waits on the agents for it.
    pub fn keep_limits_current(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                if hub.any_client() {
                    hub.read_limits(LIMITS_ANSWER_WITHIN).await;
                }
                tokio::select! {
                    () = tokio::time::sleep(LIMITS_READ_EVERY) => {}
                    () = hub.client_came.notified() => {}
                }
            }
        });
    }

    /// Notes who is signed in to each account, as its read said, and tells the clients when that
    /// changed. A read that failed before it said who is signed in changes nothing.
    fn note_signed_in(&self, read: &[AgentLimits]) {
        let mut signed_in = Vec::new();
        let mut working = Vec::new();
        for account in self.agent_accounts().into_iter().filter(|account| !account.gateway) {
            let of_account =
                |limits: &&AgentLimits| limits.agent == account.agent && limits.account_name == account.name;
            let Some(limits) = read.iter().find(of_account) else { continue };
            if limits.error.is_some() && limits.account.is_none() {
                continue;
            }
            if limits.error.is_none() && !limits.windows.is_empty() {
                working.push(account.id.clone());
            }
            signed_in.push((account.id, limits.account.clone(), limits.plan.clone()));
        }
        self.note_who_signed_in(signed_in);
        for account in working {
            self.note_sign_in(&account, true);
        }
    }

    /// Notes who is signed in to the accounts of these ids, and their plans, and tells the clients
    /// when that changed.
    fn note_who_signed_in(&self, signed_in: Vec<(String, Option<String>, Option<String>)>) {
        self.note_of_accounts(|accounts| {
            let mut changed = false;
            for (id, email, plan) in signed_in {
                let Some(account) = accounts.iter_mut().find(|account| account.id == id && !account.gateway) else {
                    continue;
                };
                if (&account.email, &account.plan) != (&email, &plan) {
                    agent_accounts::note_who(account, email, plan);
                    changed = true;
                }
            }
            changed
        });
    }

    /// Notes whether the account's sign-in works, as a turn or a read on it has just shown.
    fn note_sign_in(&self, id: &str, works: bool) {
        self.note_of_accounts(|accounts| {
            let noted = |account: &&mut AgentAccount| account.id == id && !account.gateway;
            let Some(account) = accounts.iter_mut().find(noted) else { return false };
            std::mem::replace(&mut account.sign_in_again, !works) == works
        });
    }

    /// Keeps what `note` changed of the accounts and tells the clients, when it says that it did.
    fn note_of_accounts(&self, note: impl FnOnce(&mut Vec<AgentAccount>) -> bool) {
        let kept = {
            let mut accounts = self.lock_agent_accounts();
            note(&mut accounts).then(|| serde_json::to_string(&*accounts))
        };
        let Some(Ok(kept)) = kept else { return };
        if let Err(error) = self.store.set_setting(AGENT_ACCOUNTS, Some(&kept)) {
            tracing::warn!("couldn't keep who is signed in to the agents' accounts: {error:#}");
        }
        self.announce_server();
    }

    fn continue_settings(&self) -> ContinueSettings {
        *self.continue_settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_continue_settings(
        &self,
        after_limits: Option<bool>,
        after_restarts: Option<bool>,
    ) -> anyhow::Result<()> {
        let mut settings = self.continue_settings();
        if let Some(on) = after_limits {
            self.store.set_setting(CONTINUE_AFTER_LIMITS, Some(if on { "true" } else { "false" }))?;
            settings.after_limits = on;
        }
        if let Some(on) = after_restarts {
            self.store.set_setting(CONTINUE_AFTER_RESTARTS, Some(if on { "true" } else { "false" }))?;
            settings.after_restarts = on;
        }
        *self.continue_settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        Ok(())
    }

    fn account_switching(&self) -> AccountSwitching {
        *self.account_switching.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_account_switching(&self, new_threads: Option<bool>, at_limits: Option<bool>) -> anyhow::Result<()> {
        let mut settings = self.account_switching();
        if let Some(on) = new_threads {
            self.store.set_setting(PICK_ACCOUNT_FOR_NEW_THREADS, Some(if on { "true" } else { "false" }))?;
            settings.new_threads = on;
        }
        if let Some(on) = at_limits {
            self.store.set_setting(SWITCH_ACCOUNTS_AT_LIMITS, Some(if on { "true" } else { "false" }))?;
            settings.at_limits = on;
        }
        *self.account_switching.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        Ok(())
    }

    /// Runs the computer use driver while it is on, and tells every client how it stands.
    pub fn keep_computer_use_running(self: &Arc<Self>) {
        self.computer_use.keep_running();
        self.keep_bot_screens();
        let mut changes = self.computer_use.changes();
        let mut full_disk_access = self.computer_use.full_disk_access_changes();
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let Some(hub) = hub.upgrade() else { return };
                hub.announce_server();
                hub.send_mcp_setups().await;
            }
        });
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            while full_disk_access.changed().await.is_ok() {
                let Some(hub) = hub.upgrade() else { return };
                hub.announce_server();
            }
        });
    }

    /// Picks up an agent's CLI installed, upgraded or removed while the server runs, and tells the
    /// clients and asks its accounts their models.
    pub fn keep_agents_found(self: &Arc<Self>) {
        let hub = Arc::downgrade(self);
        crate::agents::installs::watch(self.environment.clone(), move || {
            let Some(hub) = hub.upgrade() else { return false };
            tracing::info!("the installed agents changed: {:?}", hub.environment.agents());
            hub.agents_changed();
            true
        });
    }

    fn agents_changed(self: &Arc<Self>) {
        self.announce_server();
        self.agent_check_due.notify_one();
        let hub = self.clone();
        tokio::spawn(async move { hub.refresh_models().await });
    }

    /// The installed agents with their newest releases and what updates them.
    fn agents(&self) -> Vec<AgentInfo> {
        let home = self.environment.variables.get("HOME").cloned().unwrap_or_default();
        let mut agents = self.environment.agents();
        for info in &mut agents {
            let path = self.environment.executable(info.agent);
            info.latest = self.agent_updates.latest(info.agent);
            info.update_command = crate::agents::updates::update_command(info.agent, path.as_deref(), &home);
            info.update = self.agent_updates.update(info.agent, info.version.as_deref());
        }
        agents
    }

    /// Looks for the agents' newest releases when the server starts, every `CHECK_EVERY` and when an
    /// agent's CLI changed, and updates the ones behind while the server updates itself. The agents
    /// are asked for their models as often, for a server its clients stay connected to.
    pub fn keep_agents_current(self: &Arc<Self>) {
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let Some(current) = hub.upgrade() else { return };
                current.check_agents().await;
                if current.auto_updates() {
                    current.update_agents_behind();
                }
                current.refresh_models_soon();
                let due = async {
                    tokio::select! {
                        _ = tokio::time::sleep(crate::agents::updates::CHECK_EVERY) => {}
                        _ = current.agent_check_due.notified() => {}
                    }
                };
                due.await;
            }
        });
    }

    async fn check_agents(&self) {
        let mut changed = false;
        for agent in agent_accounts::AGENTS {
            let path = self.environment.executable(agent);
            match crate::agents::updates::latest(agent, path.as_deref()).await {
                Ok(latest) => changed |= self.agent_updates.set_latest(agent, Some(latest)),
                Err(error) => tracing::debug!("couldn't find {agent:?}'s newest release: {error:#}"),
            }
        }
        if changed {
            self.announce_server();
        }
    }

    /// Updates the agents a newer release is out for, but not one whose last update failed: the
    /// user tries that one again.
    pub(crate) fn update_agents_behind(self: &Arc<Self>) {
        for agent in self.agents() {
            let behind = match (&agent.version, &agent.latest) {
                (Some(version), Some(latest)) => crate::agents::updates::is_older(version, latest),
                _ => false,
            };
            if behind && agent.update_command.is_some() && !matches!(agent.update, Some(AgentUpdate::Failed { .. })) {
                self.update_agent(agent.agent);
            }
        }
    }

    /// Whether an agent's CLI is updating, which a restart of the server waits for.
    pub(crate) fn agents_updating(&self) -> bool {
        self.agent_updates.any_running()
    }

    /// Updates the agent's CLI, or installs it, with what `agents` says updates it. The agents that
    /// work keep the version they started with.
    pub fn update_agent(self: &Arc<Self>, agent: Agent) {
        let home = self.environment.variables.get("HOME").cloned().unwrap_or_default();
        let path = self.environment.executable(agent);
        let Some(command) = crate::agents::updates::update_command(agent, path.as_deref(), &home) else { return };
        if !self.agent_updates.start(agent) {
            return;
        }
        self.announce_server();
        let hub = self.clone();
        tokio::spawn(async move {
            let before = hub.environment.version(agent);
            tracing::info!("updating {agent:?}: {command}");
            // Windows doesn't replace a program that runs.
            if cfg!(windows) && agent == Agent::OpenCode {
                hub.environment.opencode.stop_idle().await;
            }
            let ran = crate::agents::updates::run(&command, &hub.environment.variables).await;
            hub.environment.refresh_agent(agent).await;
            let after = hub.environment.version(agent);
            let latest = hub.agent_updates.latest(agent);
            let failed = match ran {
                Err(error) => Some(error),
                Ok(()) if after.is_none() => {
                    Some("It ran, but the provider isn't where Motile looks for it.".to_string())
                }
                Ok(()) => match (&after, &latest) {
                    (Some(version), Some(latest))
                        if before == after && crate::agents::updates::is_older(version, latest) =>
                    {
                        Some(format!("It ran, but this is still {version}. Its installer may not have {latest} yet."))
                    }
                    _ => None,
                },
            };
            if let Some(error) = &failed {
                tracing::warn!("couldn't update {agent:?}: {error}");
            }
            hub.agent_updates.finish(agent, after, failed);
            hub.agents_changed();
        });
    }

    /// Keeps whether the screen can be shown current, and tells every client when it changes.
    pub fn keep_screen_checked(self: &Arc<Self>) {
        self.screen.keep_checking();
        let mut changes = self.screen.changes();
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let Some(hub) = hub.upgrade() else { return };
                hub.announce_server();
            }
        });
    }

    pub fn screen(&self) -> Arc<Screen> {
        self.screen.clone()
    }

    /// Lets the agents see and use the apps on the server's screen: those started from now on, and
    /// the running ones once the driver is ready.
    pub fn set_computer_use(&self, enabled: bool) -> anyhow::Result<()> {
        self.store.set_setting(COMPUTER_USE, Some(if enabled { "true" } else { "false" }))?;
        self.computer_use.set_enabled(enabled);
        self.announce_server();
        Ok(())
    }

    /// Lets the agents answer the system's dialogs themselves, from the driver's next start, which is
    /// now if it runs.
    pub fn set_answer_dialogs(&self, enabled: bool) -> anyhow::Result<()> {
        self.store.set_setting(ANSWER_DIALOGS, Some(if enabled { "true" } else { "false" }))?;
        self.computer_use.set_answers_dialogs(enabled);
        self.announce_server();
        Ok(())
    }

    /// Has the server allow what agents with full access still ask for, starting with what waits now.
    pub async fn set_auto_approve(self: &Arc<Self>, enabled: bool) -> anyhow::Result<()> {
        self.store.set_setting(AUTO_APPROVE, Some(if enabled { "true" } else { "false" }))?;
        self.auto_approve.store(enabled, Ordering::Relaxed);
        self.announce_server();
        let asking = self.each_thread(|live| live.stored.thread.needs_approval.then(|| live.stored.thread.id.clone()));
        for thread_id in asking.await {
            self.approve_waiting(&thread_id).await;
        }
        Ok(())
    }

    /// Whether the server allows `approval` in the user's place. What the server asks for itself, as
    /// a tool the gateway has set to ask, is the user's to allow.
    fn auto_approves(&self, live: &Live, approval: &Approval) -> bool {
        self.auto_approve.load(Ordering::Relaxed)
            && live.stored.thread.access == motile_protocol::wire::Access::Full
            && approval.ask() == Ask::Approval
            && !live.server_asks.contains_key(&approval.id)
    }

    /// Allows `approval` as the agent asks for it, so that it never waits. False when it has to.
    fn approve_at_once(&self, live: &mut Live, approval: &Approval) -> anyhow::Result<bool> {
        if !self.auto_approves(live, approval) {
            return Ok(false);
        }
        let thread = &live.stored.thread;
        let line = agents::answer(thread.agent, approval, true, &HashMap::new(), thread.access);
        if !line.is_some_and(|line| live.write(line)) {
            return Ok(false);
        }
        live.keep_decision(&self.store, approval, AUTO_APPROVED)?;
        Ok(true)
    }

    /// Allows what already waits in the thread and no longer has to.
    async fn approve_waiting(self: &Arc<Self>, thread_id: &str) {
        let waiting: Vec<String> = {
            let Some(live) = self.live(thread_id).await else { return };
            let approvals = live.activity.approvals.iter();
            approvals
                .filter(|approval| self.auto_approves(&live, approval))
                .map(|approval| approval.id.clone())
                .collect()
        };
        for id in waiting {
            if let Err(error) = self.answer(thread_id, &id, true, HashMap::new(), AUTO_APPROVED).await {
                tracing::warn!(thread_id, "couldn't approve what waited: {error:#}");
            }
        }
    }

    fn auto_updates(&self) -> bool {
        self.auto_update.load(Ordering::Relaxed)
    }

    /// Has the server install each new release by itself, looking for one at once when turned on.
    pub fn set_auto_update(&self, enabled: bool) -> anyhow::Result<()> {
        self.store.set_setting(AUTO_UPDATE, Some(if enabled { "true" } else { "false" }))?;
        self.auto_update.store(enabled, Ordering::Relaxed);
        self.announce_server();
        if enabled {
            self.auto_update_due.notify_one();
            self.agent_check_due.notify_one();
        }
        Ok(())
    }

    /// Has a server that updates itself look for a new release now, as a client found one. It asks
    /// GitHub itself rather than take the client's word.
    pub fn release_found(&self) {
        if self.auto_updates() {
            self.auto_update_due.notify_one();
        }
    }

    /// Looks for a new release when the server starts, every `AUTO_UPDATE_EVERY`, when the setting
    /// is turned on and when a client found one, and installs it while the setting is on: the server
    /// restarts once no agent works there.
    pub fn keep_auto_updated(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                if hub.auto_updates() {
                    let installed = async {
                        let latest = crate::update::latest_version().await?;
                        crate::serve::update_to(hub.clone(), &latest).await
                    };
                    if let Err(error) = installed.await {
                        tracing::warn!("couldn't update by itself: {error:#}");
                    }
                }
                tokio::select! {
                    _ = tokio::time::sleep(AUTO_UPDATE_EVERY) => {}
                    _ = hub.auto_update_due.notified() => {}
                }
            }
        });
    }

    fn all_servers(&self) -> AllServers {
        *self.all_servers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keeps the settings every server has on, unless the server already has a newer copy, and turns
    /// off here what was turned off for every server since.
    pub async fn set_all_servers(self: &Arc<Self>, settings: AllServers) -> anyhow::Result<()> {
        let before = self.all_servers();
        if settings.changed_at <= before.changed_at {
            return Ok(());
        }
        self.store.set_setting(ALL_SERVERS, Some(&serde_json::to_string(&settings)?))?;
        *self.all_servers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        for setting in before.turned_off_by(settings) {
            match setting {
                EveryServerSetting::ContinueAfterLimits => self.set_continue_settings(Some(false), None)?,
                EveryServerSetting::ContinueAfterRestarts => self.set_continue_settings(None, Some(false))?,
                EveryServerSetting::PickAccountForNewThreads => self.set_account_switching(Some(false), None)?,
                EveryServerSetting::SwitchAccountsAtLimits => self.set_account_switching(None, Some(false))?,
                EveryServerSetting::AnswerDialogs => self.set_answer_dialogs(false)?,
                EveryServerSetting::ComputerUse => self.set_computer_use(false)?,
                EveryServerSetting::AutoApprove => self.set_auto_approve(false).await?,
                EveryServerSetting::AutoUpdate => self.set_auto_update(false)?,
            }
        }
        self.announce_server();
        Ok(())
    }

    fn preferences(&self) -> Preferences {
        self.store.setting(PREFERENCES).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }

    /// Keeps each of the user's preferences that is newer than its own.
    pub fn set_preferences(&self, newer: Preferences) -> anyhow::Result<()> {
        static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _keeping = KEEPING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut kept = self.preferences();
        if !keep_newer(&mut kept, &newer) {
            return Ok(());
        }
        self.store.set_setting(PREFERENCES, Some(&serde_json::to_string(&kept)?))?;
        self.share_groups();
        self.announce_server();
        Ok(())
    }

    /// Has the agents the last restart cut off go on, where the settings or the update say so, each
    /// apart, so that a slow one holds up none of the others.
    pub fn continue_interrupted(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            if let Some(links) = hub.links() {
                links.access.settled().await;
                if links.access.is_unlinked() {
                    return;
                }
            }
            // Each stays listed until it goes on, which says it still works to the servers that ask.
            let threads = hub.to_continue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            for thread_id in threads {
                let hub = hub.clone();
                tokio::spawn(async move {
                    if let Err(error) = hub.continue_thread(&thread_id, Err(ServerReason::Restart), None).await {
                        tracing::warn!(thread_id, "couldn't continue a thread the restart cut off: {error:#}");
                    }
                    hub.to_continue
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .retain(|id| *id != thread_id);
                });
            }
        });
    }

    /// Has the thread's agent go on with what it was doing: for the client of `by`, or by itself
    /// for its reason.
    pub async fn continue_thread(
        self: &Arc<Self>,
        thread_id: &str,
        by: Result<Sender, ServerReason>,
        runs_with: Option<RunSettings>,
    ) -> anyhow::Result<()> {
        let message = match by {
            Ok(sender) => NewMessage { runs_with, ..NewMessage::from_client(CONTINUE_PROMPT, sender) },
            Err(reason) => NewMessage::text(CONTINUE_PROMPT, Actor::Server { reason }),
        };
        self.send(Some(thread_id.to_string()), None, message).await?;
        Ok(())
    }

    /// Continues the threads whose usage limit has reset, looking every `every`, and reads the limits
    /// every other time while a thread waits for one of the server's own accounts' limit.
    pub fn keep_limits_continued(self: &Arc<Self>, every: Duration) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                if hub.unlinked() {
                    continue;
                }
                if hub.waits_on_own_account().await {
                    hub.read_limits(every * 2).await;
                }
                for thread_id in hub.switch_accounts_at_limits().await {
                    if let Err(error) = hub.continue_thread(&thread_id, Err(ServerReason::SwitchedAccounts), None).await
                    {
                        tracing::warn!(thread_id, "couldn't continue a thread on another account: {error:#}");
                    }
                }
                for thread_id in hub.limits_reset().await {
                    if let Err(error) = hub.continue_thread(&thread_id, Err(ServerReason::Limit), None).await {
                        tracing::warn!(thread_id, "couldn't continue a thread after its usage limit: {error:#}");
                    }
                }
            }
        });
    }

    /// Whether a thread waits for the usage limit of one of the server's own accounts, whose limits
    /// are then read while it waits.
    async fn waits_on_own_account(&self) -> bool {
        let waiting = self
            .each_thread(|live| {
                let limited = matches!(live.stored.thread.interruption, Some(Interruption::Limit { .. }));
                (limited && !self.account_of(&live.stored.thread).gateway).then_some(())
            })
            .await;
        !waiting.is_empty()
    }

    /// Moves the threads the limit of one of the server's own accounts stopped to another account of
    /// their agent with room, when the settings ask for it, and says which moved, to continue there.
    async fn switch_accounts_at_limits(&self) -> Vec<String> {
        if !self.account_switching().at_limits {
            return vec![];
        }
        let Some((read, limits)) = self.limits.lock().await.clone() else { return vec![] };
        let mut working: HashMap<String, u32> = HashMap::new();
        for account in self.each_thread(|live| live.busy().then(|| live.stored.thread.agent_account.clone())).await {
            *working.entry(account).or_default() += 1;
        }
        let accounts = self.agent_accounts();
        let now = now();
        let ranked = select::Accounts {
            accounts: &accounts,
            limits: &limits,
            read_at: Some(now - read.elapsed().as_secs_f64()),
            working: &working,
        };
        self.each_thread(|live| {
            let stored = &live.stored;
            let limited = matches!(stored.thread.interruption, Some(Interruption::Limit { .. }));
            let chat = stored.bot_id.is_some() || stored.group_id.is_some();
            if !limited || chat || live.busy() || stored.thread.archived_at.is_some() {
                return None;
            }
            let current = account_in(&accounts, &stored.thread);
            if current.gateway || !limits_are_of_its_model(live) {
                return None;
            }
            let to = ranked.after_limit(&current, stored.thread.model.as_deref(), now)?.id.clone();
            if let Err(error) = self.move_to_account(live, &to) {
                tracing::warn!(thread_id = live.stored.thread.id, "couldn't move a thread at its limit: {error:#}");
                return None;
            }
            tracing::info!(thread_id = live.stored.thread.id, from = current.id, to, "moved a thread at its limit");
            live.moved_by = Actor::Server { reason: ServerReason::SwitchedAccounts };
            self.stop_waiting(live);
            Some(live.stored.thread.id.clone())
        })
        .await
    }

    /// The threads that wait to continue once their usage limit resets, and whose limit has, or whose
    /// account was refilled before it, as by a reset used elsewhere. The others whose limit has reset
    /// no longer wait.
    async fn limits_reset(&self) -> Vec<String> {
        let gateway = self.gateway.get().map(|way| (way.pool(), way.pool_read()));
        let own = self.limits.lock().await.clone();
        self.each_thread(|live| {
            let Some(Interruption::Limit { resets_at, continues }) = live.stored.thread.interruption else {
                return None;
            };
            let lapsed = resets_at.is_some_and(|at| at <= now());
            let refilled = || {
                let account = self.account_of(&live.stored.thread);
                let since =
                    |read: Option<Instant>| read.zip(live.limited_at).is_some_and(|(read, limited)| read > limited);
                if account.gateway {
                    let Some((pool, read)) = &gateway else { return false };
                    return since(*read) && gateway_refilled(&account, pool);
                }
                let Some((read, agents)) = &own else { return false };
                since(Some(*read)) && limits_are_of_its_model(live) && own_refilled(&account, agents, resets_at)
            };
            if live.busy() || !(lapsed || refilled()) {
                return None;
            }
            if continues && live.stored.thread.archived_at.is_none() {
                return Some(live.stored.thread.id.clone());
            }
            self.stop_waiting(live);
            None
        })
        .await
    }

    /// Wakes the snoozed threads whose time has come, looking every `every`.
    pub fn keep_snoozes_woken(self: &Arc<Self>, every: Duration) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                hub.each_thread(|live| {
                    let due = live.stored.thread.snoozed_until.is_some_and(|until| until <= now());
                    if due && wake(&mut live.stored.thread, true) {
                        hub.save_and_announce(live);
                    }
                    None::<()>
                })
                .await;
            }
        });
    }

    /// Brings a snoozed thread, a resting bot or a resting group chat back when it is written to.
    pub async fn wake(&self, thread_id: &str) {
        self.wake_chat(thread_id).await;
        let Some(mut live) = self.live(thread_id).await else { return };
        if wake(&mut live.stored.thread, false) {
            self.save_and_announce(&live);
        }
    }

    fn save_and_announce(&self, live: &Live) {
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!("couldn't save a thread: {error:#}");
        }
        self.announce(&live.stored.thread);
    }

    /// Lets the agents go before the server stops: nothing new starts, and what runs is stopped
    /// where it is, as the restart finds it. With `continues` the threads they worked in go on
    /// once the server is back.
    pub async fn close(&self, continues: bool) {
        self.closing.store(true, Ordering::SeqCst);
        if continues && let Err(error) = self.store.set_setting(CONTINUE_AFTER_THIS_RESTART, Some("true")) {
            tracing::error!("couldn't note that the threads continue after the restart: {error:#}");
        }
        let mut runners: Vec<(Runner, watch::Receiver<bool>)> = self
            .each_thread(|live| {
                if let Some(preparing) = &live.preparing {
                    preparing.task.abort();
                }
                let run = live.run.as_mut()?;
                run.runner.stop(Stop::Terminate);
                run.input = None;
                Some((run.runner.clone(), run.ended.clone()))
            })
            .await;
        let sessions = runners.iter().any(|(runner, _)| matches!(runner, Runner::Sessions(_)));
        let deadline = Instant::now() + if sessions { SESSIONS_STOP_WITHIN } else { AGENTS_STOP_WITHIN };
        while !runners.is_empty() {
            runners.retain(|(runner, ended)| match runner {
                Runner::Process(process_id) => platform::group_alive(*process_id),
                Runner::Sessions(_) => !*ended.borrow(),
            });
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { break };
            tokio::time::sleep(AGENTS_STOP_POLL.min(remaining)).await;
        }
        for (runner, _) in runners {
            runner.stop(Stop::Kill);
        }
        self.environment.opencode.stop().await;
    }

    fn pull_request_settings(&self) -> PullRequestSettings {
        *self.pull_request_settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_pull_request_settings(
        self: &Arc<Self>,
        done_on_merge: Option<bool>,
        remove_merged_worktrees: Option<bool>,
        clean_merged_worktrees: Option<WorktreeCleanup>,
        pull_default_branch: Option<bool>,
    ) -> anyhow::Result<()> {
        let mut settings = self.pull_request_settings();
        if let Some(on) = done_on_merge {
            self.store.set_setting(DONE_ON_MERGE, Some(if on { "true" } else { "false" }))?;
            settings.done_on_merge = on;
        }
        // A client that only knows deleting turns off deleting, not clearing build files.
        let cleanup = clean_merged_worktrees.or(match remove_merged_worktrees {
            Some(true) => Some(WorktreeCleanup::Delete),
            Some(false) if settings.clean_merged_worktrees == WorktreeCleanup::Delete => Some(WorktreeCleanup::Off),
            _ => None,
        });
        if let Some(cleanup) = cleanup {
            let value = match cleanup {
                WorktreeCleanup::Off => "false",
                WorktreeCleanup::BuildFiles => "build_files",
                WorktreeCleanup::Delete => "true",
            };
            self.store.set_setting(REMOVE_MERGED_WORKTREES, Some(value))?;
            settings.clean_merged_worktrees = cleanup;
        }
        if let Some(on) = pull_default_branch {
            self.store.set_setting(PULL_DEFAULT_BRANCH, Some(if on { "true" } else { "false" }))?;
            settings.pull_default_branch = on;
        }
        *self.pull_request_settings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        if cleanup.is_some() {
            self.merged_cleanups.notify_one();
        }
        if pull_default_branch == Some(true) {
            self.pull_default_branches();
        }
        Ok(())
    }

    /// What changed in the thread after revision `since`, or its last turns and the calls that
    /// started agents before them for a client without a copy, and every change from now on.
    pub async fn open(&self, thread_id: &str, since: u64) -> anyhow::Result<ThreadSubscription> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let continuation = self.continuation(&live.stored.thread);
        let (store, id) = (self.store.clone(), thread_id.to_string());
        // Held meanwhile, so that no change falls between what is read and the updates.
        let (mut live, session, rev, opening) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            let session = store.session(&id, &continuation)?;
            let rev = live.stored.thread.rev;
            let opening = history::opening(&store, &id, since, rev)?;
            Ok((live, session, rev, opening))
        })
        .await??;
        live.context = session.and_then(|session| {
            let tokens = session.session_id.as_ref().and(session.context_used)?;
            Some(ContextUsed { tokens, window: self.context_window(&live.stored.thread, &session) })
        });
        let activity = live.activity();
        Ok(ThreadSubscription {
            reset: opening.reset,
            activity,
            items: opening.items,
            start: opening.start,
            rev,
            updates: live.subscribe(),
        })
    }

    /// A page of the thread's transcript, as clients are sent it.
    pub async fn history(&self, thread_id: &str, at: &PageAt) -> anyhow::Result<Message> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let (store, id, at) = (self.store.clone(), thread_id.to_string(), at.clone());
        let page = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            match history::page(&store, &id, &at) {
                Err(rusqlite::Error::QueryReturnedNoRows) => bail!("That message is no longer in the thread."),
                page => Ok(page?),
            }
        })
        .await??;
        Ok(Message::History { items: page.items, from: page.from, to: page.to })
    }

    /// The thread's own items that finding `query` in it reads, as `find::matching` picks them. The
    /// thread goes on meanwhile, and dropping this ends the search.
    pub async fn find_in_thread(&self, thread_id: &str, query: &str) -> anyhow::Result<Message> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let (store, id, query) = (self.store.clone(), thread_id.to_string(), query.to_string());
        let (search, _wanted) = oneshot::channel::<()>();
        let (items, complete) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            drop(live);
            Ok(find::matching(&store, &id, &query, &|| search.is_closed())?)
        })
        .await??;
        Ok(Message::FoundInThread { items, complete })
    }

    /// The item of a tool call, its output and input in full.
    pub async fn tool_call(&self, thread_id: &str, item_id: &str) -> anyhow::Result<Message> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let (store, id, item_id) = (self.store.clone(), thread_id.to_string(), item_id.to_string());
        let item = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            // What a running call printed isn't stored yet.
            match live.open.get(&item_id) {
                Some(item) => Ok(item.clone()),
                None => store.item(&id, &item_id)?.context("That tool call is no longer in the thread."),
            }
        })
        .await??;
        Ok(Message::Item { item })
    }

    /// Told as the thread's running tool calls print and end.
    pub async fn watch_printed(&self, thread_id: &str) -> anyhow::Result<watch::Receiver<()>> {
        Ok(self.live_or(thread_id, "That thread no longer exists.").await?.printed.subscribe())
    }

    /// What the running tool call printed past the first `known` bytes, and how many that makes.
    /// `None` once it has ended, or when some of it was let go: the call is then read again.
    pub async fn printed_after(&self, thread_id: &str, item_id: &str, known: usize) -> Option<(String, usize)> {
        let live = self.live_or(thread_id, "That thread no longer exists.").await.ok()?;
        let ItemKind::Tool { call } = &live.open.get(item_id)?.kind else { return None };
        let start = known.checked_sub(live.unprinted.get(item_id).copied().unwrap_or_default())?;
        let output = call.output.as_deref().unwrap_or_default();
        let more = output.get(start..).filter(|_| call.status == ToolStatus::Running)?;
        Some((more.to_string(), known + more.len()))
    }

    /// The tool call, and how many bytes it has printed so far.
    pub async fn printing(&self, thread_id: &str, item_id: &str) -> anyhow::Result<(Item, usize)> {
        let live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let dropped = live.unprinted.get(item_id).copied().unwrap_or_default();
        let item = match live.open.get(item_id) {
            Some(item) => item.clone(),
            None => self.store.item(thread_id, item_id)?.context("That tool call is no longer in the thread.")?,
        };
        let ItemKind::Tool { call } = &item.kind else { bail!("That isn't a tool call.") };
        let printed = dropped + call.output.as_ref().map_or(0, String::len);
        Ok((item, printed))
    }

    /// How many images and videos the thread's own items show and the items that show those
    /// within `before` and `after` places of `at`, the oldest first. Those the agent sent the user
    /// count with `sent`.
    pub async fn thread_media(
        &self,
        thread_id: &str,
        at: MediaAt,
        before: u32,
        after: u32,
        sent: bool,
    ) -> anyhow::Result<Message> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let (store, id) = (self.store.clone(), thread_id.to_string());
        tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            live.flush(&store)?;
            let rev = live.stored.thread.rev;
            let counts = store.media_counts(&id, sent)?;
            let starts: Vec<u32> =
                counts.iter().scan(0, |next, (_, count, _)| Some(std::mem::replace(next, *next + count))).collect();
            let total = counts.iter().map(|(_, count, _)| count).sum::<u32>();
            let videos = counts.iter().map(|(_, _, videos)| videos).sum::<u32>();
            let found = match &at {
                MediaAt::Index { index } => total.checked_sub(1).map(|last| (*index).min(last)),
                MediaAt::Shown { item, media } => counts.iter().position(|(on, _, _)| on == item).and_then(|at| {
                    let shown = store.item(&id, item).ok()??;
                    let place = shown.media.iter().filter(|shown| !shown.file).position(|shown| shown.id == *media)?;
                    Some(starts[at] + place as u32)
                }),
            };
            let Some(found) = found else {
                return Ok(Message::ThreadMedia { total, videos, rev, first: 0, items: Vec::new(), found: None });
            };
            let (first, within) = history::media_window(&starts, &counts, found, before, after);
            let items = within.iter().filter_map(|&at| store.item(&id, &counts[at].0).transpose());
            let items = items.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().map(history::for_client).collect();
            Ok(Message::ThreadMedia { total, videos, rev, first, items, found: Some(found) })
        })
        .await?
    }

    /// Starts a turn and returns the thread it runs in.
    pub async fn send(
        self: &Arc<Self>,
        thread_id: Option<String>,
        new_thread: Option<NewThread>,
        message: NewMessage,
    ) -> anyhow::Result<String> {
        self.send_started_by(thread_id, new_thread, message, None).await
    }

    /// Starts a turn as `send` does; a new thread is one the agent of `started_by` made, when given.
    async fn send_started_by(
        self: &Arc<Self>,
        thread_id: Option<String>,
        new_thread: Option<NewThread>,
        message: NewMessage,
        started_by: Option<&Caller>,
    ) -> anyhow::Result<String> {
        let NewMessage { text, attachments, now, context, message_id, by, sender, side_chats, runs_with } = message;
        let uses = activity_uses(&thread_id, &new_thread, &text, now, &context, &side_chats, &runs_with);
        let text = text.trim().to_string();
        if text.is_empty() && attachments.is_empty() && context.is_none() {
            bail!("There is nothing to send.");
        }
        if message_id.as_deref().is_some_and(|id| uuid::Uuid::parse_str(id).is_err()) {
            bail!("The message's id isn't a UUID. Update the client and try again.");
        }
        // A retry of a new thread's first send is told before its attachments are copied again.
        let retried = match (&thread_id, &new_thread, &message_id) {
            (None, Some(NewThread { id: Some(id), .. }), Some(_)) => Some(self.free_thread_id(id)?),
            _ => None,
        };
        if let (Some(known), Some(message_id)) = (thread_id.as_ref().or(retried.as_ref()), &message_id)
            && let Some(live) = self.live(known).await
            && self.has_message(&live, message_id)?
        {
            return Ok(known.clone());
        }
        if self.closing.load(Ordering::SeqCst) {
            bail!("Your server is restarting. Send it again once it is back.");
        }
        if let Some(gone) = attachments.iter().find(|path| !Path::new(path).is_file()) {
            bail!("{} is no longer on your server. Attach it again.", file_name(gone));
        }
        let compacts = agents::compacts(&text, &attachments);
        if compacts && thread_id.is_none() {
            bail!("{NOTHING_TO_COMPACT}");
        }
        if !motile_protocol::skills::mentions(&text).is_empty() {
            self.list_skills_now(thread_id.as_deref(), new_thread.as_ref()).await;
        }
        // Copied before a thread is made or held: a video takes a while. A copy no message keeps
        // is swept.
        let captured = match attachments.is_empty() {
            true => Vec::new(),
            false => {
                let (media, attached) = (self.media.clone(), attachments.clone());
                tokio::task::spawn_blocking(move || media.capture_attached(&attached)).await?
            }
        };
        let (thread_id, is_new) = match (thread_id, new_thread) {
            (Some(thread_id), _) => (thread_id, false),
            (None, Some(mut new_thread)) => 'made: {
                // The client sends again what it can't tell reached the server. A thread made
                // already goes on as any other, so that whichever send gets there first keeps the
                // message, once.
                if let Some(id) = &new_thread.id {
                    let id = self.free_thread_id(id)?;
                    if self.slot(&id).is_some() {
                        let Some(_) = message_id else { return Ok(id) };
                        break 'made (id, true);
                    }
                    new_thread.id = Some(id);
                }
                let from = match &new_thread.from {
                    Some(from) => Some(self.copied_history(from)?),
                    None => None,
                };
                let side_chat = match &new_thread.side_chat_of {
                    Some(parent_id) => Some(self.side_chat_start(parent_id, &new_thread).await?),
                    None => None,
                };
                let folder = side_chat.as_ref().map(|start| start.folder.clone());
                let named = attachment_marks::plain(&text, &attachments);
                let mut stored = self.new_thread(new_thread, &named, &attachments, folder).await?;
                stored.started_by = started_by.map(|caller| caller.thread_id.clone());
                stored.started_on = started_by.and_then(|caller| caller.server().map(str::to_string));
                if let Some(start) = &side_chat {
                    stored.thread.parent = Some(ThreadParent {
                        thread_id: start.parent_id.clone(),
                        server: None,
                        tool_id: None,
                        side: true,
                    });
                }
                if let Some((copied, _)) = &from {
                    stored.thread.title = copied.title.clone();
                    stored.title_source = TitleSource::Generated;
                }
                let thread_id = stored.thread.id.clone();
                // Made under the projects' lock, so that a project removed meanwhile gets no thread
                // and a copy of this send made at the same time doesn't replace it.
                let projects = self.projects.lock().await;
                if self.slot(&thread_id).is_some() {
                    let Some(_) = message_id else { return Ok(thread_id) };
                    break 'made (thread_id, true);
                }
                if !projects.iter().any(|kept| kept.id == stored.thread.project_id) {
                    bail!("That project is no longer on your server.");
                }
                self.store.save_thread(&stored)?;
                if let Some((thread_id, worktree)) = thread_worktree(&stored) {
                    self.lock_worktrees().insert(thread_id, worktree);
                }
                let mut live = Live::new(stored, self.media.clone(), self.readable.clone(), self.highlighted.clone());
                live.fork_from = side_chat.and_then(|start| start.fork_from);
                let slot = Slot::new(live);
                // Held until its history is copied, which needn't hold up the projects.
                let mut held = slot.live.clone().lock_owned().await;
                self.lock_threads().insert(thread_id.clone(), slot);
                drop(projects);
                if let Some((_, items)) = from
                    && let Err(error) = held.take_history(&self.store, items)
                {
                    // Taken back, so that a retry copies the history whole.
                    held.deleted = true;
                    let mut threads = self.lock_threads();
                    threads.remove(&thread_id);
                    self.send_list(Message::ThreadDeleted { thread_id: thread_id.clone() });
                    drop(threads);
                    return Err(error);
                }
                (thread_id, true)
            }
            (None, None) => bail!("No thread was given."),
        };
        let side_chats = self.side_chat_mentions(&thread_id, &side_chats).await?;
        let mut live = self.live_or(&thread_id, "That thread no longer exists.").await?;
        if let Some(message_id) = &message_id
            && self.has_message(&live, message_id)?
        {
            self.forget_media(&captured);
            return Ok(thread_id);
        }
        if compacts && self.saved_session(&live.stored.thread)?.is_none() {
            bail!("{NOTHING_TO_COMPACT}");
        }
        linked::refuse_if_moved(&live)?;
        let live = &mut *live;
        // A bot's chat and a group's run with what their settings say.
        let chat = live.stored.bot_id.is_some() || live.stored.group_id.is_some();
        let runs_with = runs_with.filter(|_| !chat).map(|picked| self.checked_settings(picked)).transpose()?;
        // A message goes on with the thread, so it no longer waits to be continued.
        live.stored.thread.interruption = None;
        let merged = if compacts { None } else { live.carry_merged(&self.store)? };
        if merged.is_some() {
            self.announce(&live.stored.thread);
        }
        let mut message = Queued {
            merged,
            id: message_id.unwrap_or_else(new_id),
            media: self.keep_attached(&thread_id, &attachments, captured)?,
            skills: match &live.stored.group_id {
                Some(group_id) => self.group_mentions(group_id, &text),
                None => self.mentioned_skills(&live.stored.thread, &text),
            },
            programs: Vec::new(),
            text: text.clone(),
            attachments,
            held: false,
            steers: false,
            sending: false,
            notice: None,
            by,
            context,
            side_chats,
            switches_to: runs_with
                .as_ref()
                .map(|picked| self.handoff_end(picked.agent, picked.model.clone(), Some(&picked.agent_account))),
            runs_with,
        };
        // Continuing is a feature of its own, which its request keeps.
        if let Some(sender) = sender.as_ref().filter(|_| text != CONTINUE_PROMPT) {
            let thread = &live.stored.thread;
            activity::keep_used(&self.store, sender, uses, &thread.id, &thread.project_id);
        }
        if live.stored.group_id.is_some() {
            self.send_to_group(live, message)?;
            return Ok(thread_id);
        }
        // What comes while the stopped process ends starts the turn after it.
        if live.preparing.is_some() || live.stopping() {
            let steers = now && !compacts && !live.stopping();
            live.queued.push(Queued { steers, ..message });
            live.save_queued(&self.store)?;
            live.send_activity();
            return Ok(thread_id);
        }
        if let Some(run) = live.run.as_ref().filter(|run| run.resting.is_none()) {
            // An agent that is only monitoring takes the message right away.
            let idle = run.received_result;
            if live.waits_to_switch(&message, idle) {
                live.queued.push(message);
                live.save_queued(&self.store)?;
                live.send_activity();
                return Ok(thread_id);
            }
            if now || idle {
                self.go_on_with(live, &message)?;
            }
            live.note_skills(&message.skills);
            let (sent, memory) = if idle {
                message.programs = untold_programs(&self.store, &thread_id, &message)?;
                live.give_memory(&self.store, prompt(&self.store, &thread_id, &message))
            } else {
                (Prompt::default(), None)
            };
            if !idle || !live.write_prompt(&sent, &message.id) {
                live.queued.push(message);
                if now && !idle && live.quiet.is_none() && live.steer(&self.store, live.queued.len() - 1)? {
                    return Ok(thread_id);
                }
                live.save_queued(&self.store)?;
                live.send_activity();
                return Ok(thread_id);
            }
            live.begin_memory_turn(memory);
            live.append_queued(&self.store, message)?;
            self.resume(live)?;
            return Ok(thread_id);
        }
        self.go_on_with(live, &message)?;
        self.note_handoff(live)?;
        message.programs = untold_programs(&self.store, &thread_id, &message)?;
        let prompt = prompt(&self.store, &thread_id, &message);
        let named = attachment_marks::plain(&text, &message.attachments);
        live.append_queued(&self.store, message)?;
        self.start_turn(live, prompt)?;
        if is_new {
            tokio::spawn(self.clone().title_from_first_message(thread_id.clone(), named));
        }
        Ok(thread_id)
    }

    /// Whether the thread has the message already, queued or in its transcript.
    fn has_message(&self, live: &Live, message_id: &str) -> anyhow::Result<bool> {
        if live.queued.iter().any(|queued| queued.id == message_id) {
            return Ok(true);
        }
        Ok(self.store.item(&live.stored.thread.id, message_id)?.is_some())
    }

    /// Keeps the state the user left a program of an item in. Only the server's own
    /// threads keep it: a removed server's copies are as their server left them.
    pub async fn set_ui(&self, thread_id: &str, item_id: &str, block: u32, state: Value) -> anyhow::Result<()> {
        if state.to_string().len() > ui::MAX_STATE {
            bail!("That program's state is too large to keep.");
        }
        let mut live = self.live_or(thread_id, "That thread isn't one of your server's own.").await?;
        live.set_ui(&self.store, item_id, block, state)
    }

    /// Photos of what `query` names, kept as the thread's media.
    pub async fn ui_images(&self, thread_id: &str, query: &str) -> anyhow::Result<Vec<Media>> {
        self.thread(thread_id).await.context("That thread isn't one of your server's own.")?;
        let images = self.lookups.images(&self.media, &self.store, query).await?;
        for image in &images {
            self.store.save_media(thread_id, &image.id)?;
        }
        Ok(images)
    }

    /// Notes that the thread has the files, and the copies of the images and videos among them.
    fn keep_attached(&self, thread_id: &str, attachments: &[String], media: Vec<Media>) -> anyhow::Result<Vec<Media>> {
        for path in attachments {
            self.store.save_attachment(thread_id, path)?;
        }
        for id in media.iter().flat_map(|media| std::iter::once(&media.id).chain(&media.poster)) {
            self.store.save_media(thread_id, id)?;
        }
        Ok(media)
    }

    /// Keeps the files attached to messages from before the server kept every attached file, so
    /// that they can be downloaded again while their uploads are still here.
    pub fn keep_earlier_attachments(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            let missing = match hub.store.messages_missing_attached() {
                Ok(missing) => missing,
                Err(error) => return tracing::error!("couldn't read the attached files: {error:#}"),
            };
            for (thread_id, item_id) in missing {
                if let Err(error) = hub.keep_attached_to(&thread_id, &item_id).await {
                    tracing::warn!("couldn't keep the files attached to {item_id}: {error:#}");
                }
            }
        });
    }

    async fn keep_attached_to(&self, thread_id: &str, item_id: &str) -> anyhow::Result<()> {
        let Some(item) = self.store.item(thread_id, item_id)? else { return Ok(()) };
        let ItemKind::User { attachments, .. } = &item.kind else { return Ok(()) };
        let unkept: Vec<String> =
            attachments.iter().filter(|path| !item.media.iter().any(|media| &media.src == *path)).cloned().collect();
        let media = self.media.clone();
        let kept = tokio::task::spawn_blocking(move || media.capture_attached(&unkept)).await?;
        if kept.is_empty() {
            return Ok(());
        }
        let Some(mut live) = self.live(thread_id).await else {
            self.forget_media(&kept);
            return Ok(());
        };
        live.keep_attached_media(&self.store, item_id, kept)
    }

    /// Removes copies no thread came to show.
    fn forget_media(&self, kept: &[Media]) {
        for id in kept.iter().flat_map(|media| std::iter::once(&media.id).chain(&media.poster)) {
            if !self.store.shows_media(id).unwrap_or(true) {
                self.media.remove(id);
            }
        }
    }

    /// Removes the uploads that were never sent and the media no thread shows any more, such as
    /// that of the copies of threads another server deleted.
    pub fn keep_files_swept(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                let sweeping = hub.clone();
                let _ = tokio::task::spawn_blocking(move || sweeping.sweep_files()).await;
                tokio::time::sleep(SWEEP_FILES_EVERY).await;
            }
        });
    }

    fn sweep_files(&self) {
        match self.store.attachments(None) {
            Ok(kept) => files::sweep_uploads(&self.attachments_folder, &kept, UNSENT_UPLOADS_STAY),
            Err(error) => tracing::error!("couldn't read the attachments: {error:#}"),
        }
        if let Err(error) = self.store.forget_old_moved_media() {
            tracing::error!("couldn't let go of the files of moved threads: {error:#}");
        }
        if let Err(error) = self.store.fill_item_media() {
            tracing::error!("couldn't note which media the earlier items show: {error:#}");
        }
        match self.store.shown_media() {
            Ok(shown) => self.media.sweep(&shown, UNSHOWN_MEDIA_STAYS),
            Err(error) => tracing::error!("couldn't read which media the threads show: {error:#}"),
        }
    }

    /// A removed server's thread from this server's copy, with its transcript, for a new thread to
    /// go on from.
    fn copied_history(&self, from: &CopiedThread) -> anyhow::Result<(Thread, Vec<Item>)> {
        let thread = self.store.copied_thread(&from.origin, &from.thread_id)?;
        let thread = thread.context("That thread isn't copied to this server yet.")?;
        Ok((thread, self.store.copied_items(&from.origin, &from.thread_id)?))
    }

    /// A new thread from what a client asked for. With `folder` and no worktree it works in that
    /// folder, as a thread an agent started works in the folder of the thread that started it.
    /// The id a thread the client named starts under. A deleted thread's id isn't taken again, so
    /// its message starts a thread under an id made from it, the same each time it comes.
    fn free_thread_id(&self, requested: &str) -> anyhow::Result<String> {
        let Ok(mut uuid) = uuid::Uuid::parse_str(requested) else { bail!("{requested} isn't a thread's id.") };
        let mut id = requested.to_string();
        while self.store.thread_deleted(&id)? {
            uuid = uuid::Uuid::new_v5(&uuid, b"deleted");
            id = uuid.to_string();
        }
        Ok(id)
    }

    async fn new_thread(
        &self,
        new_thread: NewThread,
        text: &str,
        attachments: &[String],
        folder: Option<String>,
    ) -> anyhow::Result<StoredThread> {
        let project = {
            let projects = self.projects.lock().await;
            let project = projects.iter().find(|project| project.id == new_thread.project_id);
            project.context("That project is no longer on your server.")?.clone()
        };
        let account = match &new_thread.agent_account {
            Some(id) => {
                self.agent_accounts().into_iter().find(|account| &account.id == id && account.agent == new_thread.agent)
            }
            None => Some(self.default_account(new_thread.agent)),
        };
        let account = account.context("That account is no longer on your server.")?;
        let created_at = now();
        let id = new_thread.id.clone().unwrap_or_else(new_id);
        let no_project = self.is_no_project(&project);
        let worktree = match new_thread.worktree {
            Some(_) if no_project => bail!("A thread without a project can't have a worktree."),
            // A repository without a commit has nothing for a worktree to start from, so the thread
            // works in the project's folder, as it would have been offered had the client known.
            Some(_) if !git::has_commit(&project.path, &self.environment).await => None,
            Some(new) if new.base.is_empty() || new.base.starts_with('-') => {
                bail!("{} isn't a branch to start from.", new.base)
            }
            Some(new) => {
                let name: String = uuid::Uuid::new_v4().simple().to_string().chars().take(8).collect();
                let folder = self.worktrees_folder.join(file_name(&project.path)).join(&name);
                let branch = match new.branch.filter(|branch| !branch.is_empty() && !branch.starts_with('-')) {
                    Some(wanted) => git::free_branch_name(&project.path, &self.environment, &wanted).await,
                    None => temporary_branch(&folder.to_string_lossy()),
                };
                let worktree = StoredWorktree::new(branch, new.base);
                Some((folder.to_string_lossy().into_owned(), worktree))
            }
            None => None,
        };
        let (cwd, worktree) = match (worktree, folder) {
            (Some((folder, worktree)), _) => (folder, Some(worktree)),
            (None, Some(folder)) => (folder, None),
            (None, None) if no_project => (self.make_no_project_folder(&id, text, created_at)?, None),
            (None, None) => (project.path.clone(), None),
        };
        let terminals = self.terminals.of(&id);
        let thread = Thread {
            id,
            title: title::placeholder(text, attachments),
            project_id: project.id.clone(),
            cwd,
            agent: new_thread.agent,
            agent_account: account.id,
            model: checked_model(new_thread.agent, new_thread.model)?,
            effort: checked("effort", new_thread.effort)?,
            access: new_thread.access,
            created_at,
            updated_at: created_at,
            archived_at: None,
            snoozed_until: None,
            woke_at: None,
            position: created_at,
            working_position: created_at,
            running: false,
            monitoring: false,
            needs_approval: false,
            asking: None,
            agents: 0,
            user_messages: 0,
            turn_ended_at: None,
            last_run: None,
            pull_request: None,
            watching: false,
            git_stage: None,
            interruption: None,
            parent: None,
            moving: None,
            moved_to: None,
            moved_from: None,
            forked_from: None,
            merging: None,
            server_group: new_thread.server_group.clone(),
            terminals,
            dialogs: Vec::new(),
            goal: None,
            rev: 0,
        };
        if !self.projects.lock().await.iter().any(|kept| kept.id == thread.project_id) {
            bail!("That project is no longer on your server.");
        }
        let title_source = TitleSource::Placeholder;
        Ok(StoredThread {
            thread,
            session_id: None,
            title_source,
            next_seq: 0,
            worktree,
            reports: false,
            started_by: None,
            started_on: None,
            bot_id: None,
            group_id: None,
        })
    }

    async fn title_from_first_message(self: Arc<Self>, thread_id: String, text: String) {
        let Some(account) = self.account_of_thread(&thread_id).await else { return };
        let writer = self.writer(&account);
        let generated = title::from_first_message(&self.environment, &writer, &text).await;
        self.keep_written_in(&thread_id, &writer, Purpose::Title).await;
        match generated {
            Some(generated) if !generated.needs_refinement => {
                self.set_generated_title(&thread_id, generated.title).await
            }
            _ => self.refine_title_later(&thread_id).await,
        }
    }

    /// The first message didn't say enough; the transcript will, once the first turn has ended.
    async fn refine_title_later(self: &Arc<Self>, thread_id: &str) {
        let Some(mut live) = self.live(thread_id).await else { return };
        if live.stored.thread.running {
            live.title_needs_refinement = true;
            return;
        }
        tokio::spawn(self.clone().title_from_transcript(thread_id.to_string()));
    }

    async fn title_from_transcript(self: Arc<Self>, thread_id: String) {
        let Some(account) = self.account_of_thread(&thread_id).await else { return };
        let Some(thread) = self.thread(&thread_id).await else { return };
        let Ok(items) = self.store.items_since(&thread_id, 0) else { return };
        let previous_title = thread.title;
        let writer = self.writer(&account);
        let generated = title::from_transcript(&writer, &previous_title, &items).await;
        self.keep_written_in(&thread_id, &writer, Purpose::Title).await;
        let Some(generated) = generated else { return };
        self.set_generated_title(&thread_id, generated.title).await;
    }

    /// Keeps what the writer's answers took, with what the tokens of the turns took.
    fn keep_written(&self, writer: &Writer, purpose: Purpose, project_id: &str, thread_id: Option<&str>) {
        let spent = writer.take_spent();
        let spender = (writer.agent, writer.agent_account.as_str());
        if let Err(error) = self.store.save_written(now(), project_id, thread_id, spender, purpose, &spent) {
            tracing::warn!("couldn't keep what writing took: {error:#}");
        }
    }

    async fn keep_written_in(&self, thread_id: &str, writer: &Writer, purpose: Purpose) {
        let Some(thread) = self.thread(thread_id).await else { return };
        self.keep_written(writer, purpose, &thread.project_id, Some(thread_id));
    }

    /// Who writes titles, commit messages and pull requests: the model and effort the user
    /// picked, or automatic ones of the account's agent.
    fn writer(&self, account: &AgentAccount) -> Writer {
        self.writer_for(account, WriterPurpose::Text)
    }

    /// Who cleans up dictations: the model and effort the user picked, or automatic ones of
    /// the agent that writes when no other is picked.
    fn dictation_writer(&self) -> anyhow::Result<Writer> {
        self.ensure_writer()?;
        Ok(self.writer_for(&self.default_account(self.installed_writer()), WriterPurpose::Dictation))
    }

    /// Who reads what the user asks in the command panel: the model picked for that, or else what
    /// writes text.
    fn ask_writer(&self) -> anyhow::Result<Writer> {
        self.ensure_writer()?;
        let picked = self.writer_pick(WriterPurpose::Ask).model.is_some();
        let purpose = if picked { WriterPurpose::Ask } else { WriterPurpose::Text };
        let writer = self.writer_for(&self.default_account(self.installed_writer()), purpose);
        Ok(writer.quicker(&self.models()))
    }

    /// The account writes when it is of the picked model's agent, that agent's default account
    /// otherwise.
    fn writer_for(&self, account: &AgentAccount, purpose: WriterPurpose) -> Writer {
        let models = self.models();
        let kept = self.kept_writer_pick(purpose);
        let picked = kept.among(&models);
        let agent = picked.map_or(account.agent, |model| model.agent);
        let lists = |account: &AgentAccount| {
            picked.is_none_or(|picked| models.iter().any(|model| model.id == picked.id && model.account == account.id))
        };
        // Accounts of one agent can list different models, as OpenCode's do by their providers.
        let own = Some(account).filter(|account| account.agent == agent).cloned();
        let fallback = own.clone().unwrap_or_else(|| self.default_account(agent));
        let account = own.into_iter().chain([self.default_account(agent)]).chain(self.agent_accounts());
        let account = account.filter(|account| account.agent == agent).find(lists).unwrap_or(fallback);
        let environment = self.account_environment(&account);
        let Some(picked) = picked else { return Writer::automatic(&account, &models, environment) };
        let effort = kept.effort.filter(|effort| writes_at(picked, effort));
        Writer::picked(&account, Some(picked.id.clone()), effort, environment)
    }

    /// The agent that writes when no other is picked: the first of `generate::WRITERS` that is
    /// installed.
    fn installed_writer(&self) -> Agent {
        let installed = generate::WRITERS.into_iter().find(|agent| self.environment.executable(*agent).is_some());
        installed.unwrap_or(Agent::Claude)
    }

    fn ensure_writer(&self) -> anyhow::Result<()> {
        let installed = generate::WRITERS.into_iter().any(|agent| self.environment.executable(agent).is_some());
        anyhow::ensure!(installed, "Install Claude Code, Codex, OpenCode or Antigravity on your server to write this.");
        Ok(())
    }

    /// What the user picked to write with, while the server still has the model and the model
    /// still takes the effort. Either is automatic otherwise.
    fn writer_pick(&self, purpose: WriterPurpose) -> WriterPick {
        let kept = self.kept_writer_pick(purpose);
        let models = self.models();
        let Some(model) = kept.among(&models) else { return WriterPick::default() };
        let effort = kept.effort.filter(|effort| writes_at(model, effort));
        WriterPick { model: Some(model.id.clone()), effort }
    }

    /// What the user picked to write with, whether or not the server still has the model.
    fn kept_writer_pick(&self, purpose: WriterPurpose) -> KeptPick {
        let writers = self.writers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        writers.iter().find(|(of, _)| *of == purpose).map(|(_, kept)| kept.clone()).unwrap_or_default()
    }

    /// Picks what writes for a purpose. An old client picks only the text model, at its own
    /// effort.
    pub fn set_writer(
        &self,
        purpose: WriterPurpose,
        model: Option<String>,
        effort: Option<String>,
    ) -> anyhow::Result<()> {
        let models = self.models();
        let found = match &model {
            Some(id) => Some(
                models
                    .iter()
                    .find(|model| &model.id == id)
                    .with_context(|| format!("{id} isn't a model on your server."))?,
            ),
            None => None,
        };
        if let Some(effort) = &effort {
            let Some(found) = found else { bail!("Pick a model before its effort.") };
            anyhow::ensure!(writes_at(found, effort), "{} doesn't write at the {effort} effort.", found.name);
        }
        self.keep_writer(purpose, found, effort)
    }

    fn keep_writer(
        &self,
        purpose: WriterPurpose,
        model: Option<&ModelInfo>,
        effort: Option<String>,
    ) -> anyhow::Result<()> {
        let kept =
            KeptPick { model: model.map(|model| model.id.clone()), effort, agent: model.map(|model| model.agent) };
        kept.write(&self.store, purpose)?;
        let mut writers = self.writers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for (_, pick) in writers.iter_mut().filter(|(of, _)| *of == purpose) {
            *pick = kept.clone();
        }
        Ok(())
    }

    fn branch_instructions(&self) -> BranchInstructions {
        let picked = self.branch_instructions.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let default = drafts::BRANCH_INSTRUCTIONS.to_string();
        let random_suffix = Some(self.random_branch_suffix.load(Ordering::Relaxed));
        BranchInstructions { text: picked.unwrap_or_else(|| default.clone()), default, random_suffix }
    }

    pub fn set_random_branch_suffix(&self, enabled: bool) -> anyhow::Result<()> {
        self.store.set_setting(RANDOM_BRANCH_SUFFIX, Some(if enabled { "true" } else { "false" }))?;
        self.random_branch_suffix.store(enabled, Ordering::Relaxed);
        self.announce_server();
        Ok(())
    }

    /// `name` as a branch the server makes gets it: with the random suffix unless that is off, and
    /// not taken yet.
    async fn new_branch_name(&self, repository: &str, name: &str) -> String {
        let name = match self.random_branch_suffix.load(Ordering::Relaxed) {
            true => drafts::with_random_suffix(name),
            false => name.to_string(),
        };
        git::free_branch_name(repository, &self.environment, &name).await
    }

    pub fn set_branch_instructions(&self, instructions: Option<String>) -> anyhow::Result<()> {
        let instructions = instructions.map(|text| text.trim().to_string());
        let instructions = instructions.filter(|text| !text.is_empty() && text != drafts::BRANCH_INSTRUCTIONS);
        if instructions.as_ref().is_some_and(|text| text.chars().count() > MAX_INSTRUCTIONS_CHARS) {
            bail!("The instructions can be at most {MAX_INSTRUCTIONS_CHARS} characters.");
        }
        self.store.set_setting(BRANCH_INSTRUCTIONS, instructions.as_deref())?;
        *self.branch_instructions.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = instructions;
        Ok(())
    }

    async fn account_of_thread(&self, thread_id: &str) -> Option<AgentAccount> {
        Some(self.account_of(&self.thread(thread_id).await?))
    }

    async fn set_generated_title(&self, thread_id: &str, title: String) {
        let Some(mut live) = self.live(thread_id).await else { return };
        if live.stored.title_source != TitleSource::Placeholder {
            return;
        }
        live.stored.thread.title = title;
        live.stored.title_source = TitleSource::Generated;
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!(thread_id, "couldn't save a title: {error:#}");
        }
        self.announce(&live.stored.thread);
    }

    /// Allows or refuses a tool call the running turn waits with. `answers` is what the user chose
    /// when the call asked them questions.
    pub async fn answer(
        self: &Arc<Self>,
        thread_id: &str,
        approval_id: &str,
        allow: bool,
        answers: HashMap<String, String>,
        by: Actor,
    ) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let live = &mut *live;
        let waiting = live.activity.approvals.iter().position(|approval| approval.id == approval_id);
        let approval = live.activity.approvals.remove(waiting.context("The agent no longer waits for that answer.")?);
        if let Some(asked) = live.server_asks.remove(approval_id) {
            let _ = asked.send((allow, answers));
            self.announce_approvals(live)?;
            return self.steer_waiting(live);
        }
        let thread = &live.stored.thread;
        let thread_agent = thread.agent;
        let line = agents::answer(thread_agent, &approval, allow, &answers, thread.access);
        if line.is_some_and(|line| !live.write(line)) {
            bail!("The agent is no longer running.");
        }
        match approval.tool_name == QUESTION_TOOL {
            true => live.keep_answers(&self.store, &approval, allow, &answers, by)?,
            false => live.keep_decision(&self.store, &approval, by)?,
        }
        let ended = live.run.as_ref().is_some_and(|run| run.received_result);
        // An agent of OpenCode's asks on its own after the turn that started it, which stays over.
        if ended && thread_agent == Agent::OpenCode {
            self.announce_approvals(live)?;
            let was_running = live.stored.thread.running;
            self.rest(live)?;
            if was_running && !live.stored.thread.running {
                self.after_turn(live);
            }
            return Ok(());
        }
        // Codex presents its plan when the turn has ended: it carries the plan out in a new
        // turn, and has nothing left to do when the plan is refused.
        if ended && allow {
            return self.resume(live);
        }
        if let Some(run) = live.run.as_mut().filter(|_| ended) {
            run.input = None;
        }
        self.announce_approvals(live)?;
        self.steer_waiting(live)
    }

    /// Gives the agent a queued message now: the turn that runs takes it at once, an idle
    /// process starts its next turn with it.
    pub async fn send_queued(self: &Arc<Self>, thread_id: &str, message_id: &str) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let live = &mut *live;
        let index = live.queued_index(message_id)?;
        if live.preparing.is_some() {
            live.queued[index].steers = !live.compacts(index);
            return live.let_wait(&self.store, index);
        }
        if live.stopping() {
            return live.let_wait(&self.store, index);
        }
        let Some(run) = live.run.as_ref().filter(|run| run.resting.is_none()) else {
            let queued = live.queued.remove(index);
            return self.start_next_turn(live, queued);
        };
        let idle = run.received_result;
        if live.waits_to_switch(&live.queued[index], idle) {
            return live.let_wait(&self.store, index);
        }
        self.go_on_with(live, &live.queued[index].clone())?;
        if !idle {
            if live.steer(&self.store, index)? {
                return Ok(());
            }
            if !live.queued[index].steers {
                bail!("The agent isn't ready yet. Send it again in a moment.");
            }
            return live.let_wait(&self.store, index);
        }
        if !live.give(&self.store, index)? {
            // The agent's process takes no more; the message starts the next turn.
            return live.let_wait(&self.store, index);
        }
        self.resume(live)
    }

    /// Takes a queued message back.
    pub async fn cancel_queued(self: &Arc<Self>, thread_id: &str, message_id: &str) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let index = live.queued_index(message_id)?;
        let taken_back = live.queued.remove(index);
        if let Some(merged) = taken_back.merged {
            live.keep_merged(&self.store, merged)?;
            self.announce(&live.stored.thread);
        }
        live.take_back_asked(message_id);
        self.answer_askers(&mut live);
        live.save_queued(&self.store)?;
        live.send_activity();
        Ok(())
    }

    /// Asks the user whether the thread's agent may make `call` of a tool of the gateway's MCP servers,
    /// and waits for the answer: refused when the thread is gone or its turn ends first.
    pub async fn ask_for_mcp_call(&self, thread_id: &str, tool_name: String, input: String) -> bool {
        self.ask_user(thread_id, tool_name, input).await.is_some()
    }

    /// Has the thread wait on an approval the server asks for itself, of `tool_name` with `input`,
    /// and answers with what the user chose once allowed, or `None` once refused.
    async fn ask_user(&self, thread_id: &str, tool_name: String, input: String) -> Option<HashMap<String, String>> {
        let answered = {
            let mut live = self.live(thread_id).await?;
            let live = &mut *live;
            let id = format!("mcp:{}", hex::encode(rand::random::<[u8; 8]>()));
            let (asked, answered) = oneshot::channel();
            live.server_asks.insert(id.clone(), asked);
            live.set_thinking(false);
            live.activity.approvals.push(Approval { id, tool_name, input });
            if let Some(tally) = &mut live.tally {
                tally.asked();
            }
            if let Err(error) = self.announce_approvals(live) {
                tracing::warn!(thread_id, "couldn't ask for a tool call: {error:#}");
            }
            answered
        };
        let (allowed, answers) = answered.await.ok()?;
        allowed.then_some(answers)
    }

    fn announce_approvals(&self, live: &mut Live) -> anyhow::Result<()> {
        let Live { server_asks, activity, .. } = live;
        server_asks.retain(|id, _| activity.approvals.iter().any(|approval| approval.id == *id));
        live.note_waiting();
        let asks = !live.activity.approvals.is_empty();
        if asks && !live.stored.thread.needs_approval {
            wake(&mut live.stored.thread, true);
        }
        live.stored.thread.needs_approval = asks;
        live.stored.thread.asking = live.activity.approvals.first().map(Approval::ask);
        self.note_routine_waiting(live);
        self.store.save_thread(&live.stored)?;
        live.send_activity();
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// Stops the thread's agent and every agent it started, theirs first. What they would have
    /// told it of their ends isn't told: the user stopped it all.
    pub async fn stop(self: &Arc<Self>, thread_id: &str, by: Actor) {
        if let Some(mut live) = self.live(thread_id).await {
            live.queued.retain(|queued| queued.notice.is_none());
        }
        let children = self.started_descendants(thread_id);
        let parents: Vec<String> = children.iter().cloned().chain([thread_id.to_string()]).collect();
        self.stop_agents_elsewhere(&parents);
        for id in &children {
            let Some(mut child) = self.live(id).await else { continue };
            child.stored.reports = false;
            if let Err(error) = self.store.save_thread(&child.stored) {
                tracing::error!(thread_id, "couldn't save a thread: {error:#}");
            }
        }
        for child in children {
            self.stop_one(&child, by.clone()).await;
        }
        self.stop_one(thread_id, by).await;
    }

    async fn stop_one(self: &Arc<Self>, thread_id: &str, by: Actor) {
        let Some(mut live) = self.live(thread_id).await else { return };
        let live = &mut *live;
        live.stopped_by = by;
        if let Some(preparing) = live.preparing.take() {
            preparing.task.abort();
            // What was made of the worktree so far may be half of it.
            if preparing.makes_worktree {
                self.discard_worktree(live).await;
            }
            if let Err(error) = self.end_without_agent(live, None) {
                tracing::error!(thread_id, "couldn't save the end of a turn: {error:#}");
            }
            return;
        }
        let Some(run) = live.run.as_ref().filter(|run| run.resting.is_none()) else {
            if live.limited()
                && let Err(error) = self.stop_waiting_for_limit(live)
            {
                tracing::error!(thread_id, "couldn't stop a thread that waits for its usage limit: {error:#}");
            }
            self.answer_askers(live);
            return;
        };
        run.interrupted.store(true, Ordering::Relaxed);
        let (run_id, runner) = (run.id, run.runner.clone());
        let thread = &live.stored.thread;
        let stop = agents::stop(thread.agent, live.stored.session_id.as_deref(), run.turn_id.as_deref());
        // What the user stopped doesn't go on by itself, not even once its usage limit resets: the
        // messages that waited stay until they are sent. Those sent after the stop start the next turn.
        for queued in &mut live.queued {
            queued.held = true;
        }
        if let Err(error) = live.save_queued(&self.store) {
            tracing::error!(thread_id, "couldn't save the queued messages: {error:#}");
        }
        live.send_activity();
        // A process that is asked to stop ends its turn itself, and is only signalled if it doesn't.
        let asked = stop.is_some_and(|line| live.write(line));
        if !asked && let Some(run) = &mut live.run {
            run.input = None;
            runner.stop(Stop::Interrupt);
        }
        self.end_run(thread_id, run_id, runner);
    }

    /// Lets the thread's resting process go and waits until it has ended, as Windows neither
    /// moves nor deletes a folder a process works in.
    pub async fn let_go_of_folder(&self, thread_id: &str) {
        let ending = match self.live(thread_id).await {
            Some(mut live) => live.let_go_of_processes(),
            None => Vec::new(),
        };
        for ending in ending {
            ending.wait().await;
        }
    }

    fn end_run(self: &Arc<Self>, thread_id: &str, run_id: u64, runner: Runner) {
        // Escalate if the agent ignores the interrupt.
        let hub = self.clone();
        let thread_id = thread_id.to_string();
        tokio::spawn(async move {
            for (delay, stop) in runner.escalation() {
                tokio::time::sleep(Duration::from_millis(*delay)).await;
                let live = hub.live(&thread_id).await;
                let still_running = live.as_ref().and_then(|live| live.run.as_ref());
                if still_running.is_none_or(|run| run.id != run_id) {
                    return;
                }
                runner.stop(*stop);
            }
        });
    }

    pub async fn update(self: &Arc<Self>, thread_id: &str, change: ThreadChange, by: Actor) -> anyhow::Result<()> {
        if self.slot(thread_id).is_some_and(|slot| slot.group.is_some()) {
            bail!("Each member of a group chat answers as itself; change the group chat with update_group.");
        }
        let only_threads = change.title.is_some() || change.archived.is_some() || change.snoozed_until.is_some();
        if only_threads {
            self.refuse_bot_chat(thread_id)?;
        }
        let archives = change.archived.is_some();
        let changes_access = change.access.is_some();
        if change.clear_goal {
            self.stop_for_goal(thread_id, by.clone()).await;
        }
        let (was_archived, archived) = self.update_one(thread_id, change, by).await?;
        if changes_access {
            self.approve_waiting(thread_id).await;
        }
        if archives && was_archived != archived {
            self.archive_side_chats(thread_id, was_archived, archived).await;
        }
        if was_archived.is_none() && archived.is_some() {
            if self.terminals.close_all(thread_id) {
                self.announce_terminals(thread_id).await;
            }
            self.merged_cleanups.notify_one();
        }
        Ok(())
    }

    /// Shows the thread's terminal to a client, started first when `start` asks and the thread
    /// doesn't have it. A thread that hasn't started yet starts it in the folder of the project
    /// `start` names, or in the home folder.
    pub async fn open_terminal<W, R>(
        self: &Arc<Self>,
        thread_id: &str,
        terminal_id: &str,
        shown: Shown,
        start: Option<Option<String>>,
        mut send: W,
        recv: R,
    ) -> anyhow::Result<()>
    where
        W: tokio::io::AsyncWrite + Unpin,
        R: tokio::io::AsyncRead + Unpin,
    {
        let session = match (self.terminals.get(thread_id, terminal_id), start) {
            (Some(session), _) => session,
            (None, None) => return refuse_terminal(&mut send, "This terminal was closed.").await,
            (None, Some(project_id)) => {
                let size = (shown.cols, shown.rows);
                match self.start_terminal(thread_id, terminal_id, project_id, size).await {
                    Ok(session) => session,
                    Err(error) => return refuse_terminal(&mut send, &error.to_string()).await,
                }
            }
        };
        session.serve(shown, send, recv).await
    }

    async fn start_terminal(
        self: &Arc<Self>,
        thread_id: &str,
        terminal_id: &str,
        project_id: Option<String>,
        size: (u16, u16),
    ) -> anyhow::Result<Arc<TerminalSession>> {
        self.refuse_bot_chat(thread_id)?;
        let folder = self.terminal_folder(thread_id, project_id).await?;
        if !folder.is_dir() {
            bail!("The thread's folder isn't there yet. It is made when its agent starts.");
        }
        let variables = &self.environment.variables;
        let start = || TerminalSession::start(&folder, variables, size.0, size.1);
        let (session, started) =
            self.terminals.get_or_start(thread_id, terminal_id, start).context("The shell couldn't start.")?;
        if started {
            self.announce_terminals(thread_id).await;
            let (hub, ended) = (self.clone(), session.clone());
            let (thread_id, terminal_id) = (thread_id.to_string(), terminal_id.to_string());
            tokio::spawn(async move {
                ended.ended().await;
                let forgotten = hub.terminals.remove(&thread_id, &terminal_id);
                if forgotten.is_some_and(|session| Arc::ptr_eq(&session, &ended)) {
                    hub.announce_terminals(&thread_id).await;
                }
            });
        }
        Ok(session)
    }

    /// Where a thread's terminal starts: in the thread's folder, or before the thread starts, in
    /// its project's folder or the home folder.
    async fn terminal_folder(&self, thread_id: &str, project_id: Option<String>) -> anyhow::Result<PathBuf> {
        if let Some(live) = self.live(thread_id).await {
            return Ok(PathBuf::from(&live.stored.thread.cwd));
        }
        let project_id = project_id.context("This thread was deleted.")?;
        let projects = self.projects.lock().await;
        let project = projects
            .iter()
            .find(|project| project.id == project_id)
            .context("That project is no longer on your server.")?;
        if self.is_no_project(project) {
            return crate::agents::environment::home_dir();
        }
        Ok(PathBuf::from(&project.path))
    }

    /// Ends the thread's terminal. One that runs a program is left as it is unless `force`.
    pub async fn close_terminal(&self, thread_id: &str, terminal_id: &str, force: bool) -> Message {
        let Some(session) = self.terminals.get(thread_id, terminal_id) else { return Message::Ok };
        if !force && let Some(program) = session.busy() {
            return Message::TerminalBusy { program };
        }
        session.close();
        if self.terminals.remove(thread_id, terminal_id).is_some() {
            self.announce_terminals(thread_id).await;
        }
        Message::Ok
    }

    /// Tells the clients which terminals the thread has now.
    async fn announce_terminals(&self, thread_id: &str) {
        let Some(mut live) = self.live(thread_id).await else { return };
        live.stored.thread.terminals = self.terminals.of(thread_id);
        self.announce(&live.stored.thread);
    }

    /// Changes the thread, and says when it was archived before and after.
    async fn update_one(
        &self,
        thread_id: &str,
        change: ThreadChange,
        by: Actor,
    ) -> anyhow::Result<(Option<f64>, Option<f64>)> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        let live = &mut *live;
        let was_archived = live.stored.thread.archived_at;
        if let Some(id) = change.agent_account.as_ref().filter(|id| **id != live.stored.thread.agent_account) {
            self.move_to_account(live, id)?;
            live.moved_by = by;
        }
        let thread = &mut live.stored.thread;
        if let Some(title) = change.title {
            let title = title.trim().to_string();
            if title.is_empty() {
                bail!("A thread needs a title.");
            }
            thread.title = title;
            live.stored.title_source = TitleSource::User;
        }
        // What a process that is still there has to be told; a new one starts with it.
        let mut told = Vec::new();
        if let Some(model) = change.model {
            self.set_model(thread, checked_model(thread.agent, Some(model))?)?;
            told.push(claude::model_line(thread.model.as_deref()));
        }
        if let Some(effort) = change.effort {
            thread.effort = checked("effort", Some(effort))?;
            told.push(claude::effort_line(thread.effort.as_deref()));
        }
        if let Some(access) = change.access {
            thread.access = access;
            told.push(claude::access_line(access));
        }
        if let Some(id) = change.dismissed_dialog {
            thread.dialogs.retain(|dialog| dialog.id != id);
        }
        if change.clear_goal {
            thread.goal = None;
        }
        if change.keep_here && thread.moving.take_if(|moving| !moving.under_way).is_none() {
            bail!("The thread is moving already.");
        }
        if let Some(on) = change.continues {
            let Some(Interruption::Limit { resets_at, continues }) = &mut thread.interruption else {
                bail!("The thread no longer waits for its usage limit.");
            };
            *continues = on && resets_at.is_some_and(|at| at > now());
        }
        match change.archived {
            Some(true) if thread.running => {
                bail!("The agent is still working. Archive the thread when it has finished.")
            }
            Some(true) if thread.monitoring => {
                bail!("The agent is still monitoring. Archive the thread when it has stopped.")
            }
            Some(true) if thread.agents > 0 => {
                bail!("Its agents are still working. Archive the thread when they have finished.")
            }
            Some(true) => {
                thread.archived_at = thread.archived_at.or_else(|| Some(now()));
                thread.snoozed_until = None;
            }
            Some(false) if thread.archived_at.is_some() => {
                thread.archived_at = None;
                thread.position = now();
            }
            _ => {}
        }
        match change.snoozed_until {
            Some(until) if !until.is_finite() => bail!("A snooze needs a time to wake at."),
            Some(until) if until > now() => {
                thread.snoozed_until = Some(until);
                thread.archived_at = None;
            }
            Some(_) => {
                wake(thread, false);
            }
            None => {}
        }
        if let Some(position) = change.position {
            if !position.is_finite() {
                bail!("A thread's position must be a number.");
            }
            thread.position = position;
        }
        if let Some(position) = change.working_position {
            if !position.is_finite() {
                bail!("A thread's position must be a number.");
            }
            thread.working_position = position;
        }
        // Codex takes its settings with its next turn.
        if thread.agent == Agent::Claude {
            if thread.running {
                thread.last_run = Some(thread.run_settings());
            }
            for line in told {
                live.write(line);
            }
        }
        if live.stored.thread.archived_at.is_some() {
            live.let_go();
        }
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        self.refresh_context(live)?;
        Ok((was_archived, live.stored.thread.archived_at))
    }

    /// Has the thread go on with another account, in the session it has where that account keeps
    /// its sessions. Without one, a new one starts and is told what was said.
    fn move_to_account(&self, live: &mut Live, id: &str) -> anyhow::Result<()> {
        if live.busy() {
            bail!("The agent is still working. Switch accounts once it has finished.");
        }
        live.let_go();
        let account = self.agent_accounts().into_iter().find(|account| account.id == id);
        let account = account.context("That account is no longer on your server.")?;
        let thread = &mut live.stored.thread;
        if account.agent != thread.agent {
            (thread.model, thread.effort) = (None, None);
        }
        thread.agent = account.agent;
        thread.agent_account = account.id;
        live.stored.session_id = self.saved_session(&live.stored.thread)?;
        live.session_model = None;
        Ok(())
    }

    /// The settings a client picked, once they name an account the server has and hold safe names.
    fn checked_settings(&self, picked: RunSettings) -> anyhow::Result<RunSettings> {
        let account = self.agent_accounts().into_iter().find(|account| account.id == picked.agent_account);
        let agent = account.context("That account is no longer on your server.")?.agent;
        let (model, effort) = (checked_model(agent, picked.model)?, checked("effort", picked.effort)?);
        Ok(RunSettings { agent, model, effort, ..picked })
    }

    /// Has the thread go on with what the user picked for the message.
    fn go_on_with(&self, live: &mut Live, message: &Queued) -> anyhow::Result<()> {
        let Some(picked) = message.runs_with.clone() else { return Ok(()) };
        if picked == live.stored.thread.run_settings() {
            return Ok(());
        }
        if picked.agent_account != live.stored.thread.agent_account {
            self.move_to_account(live, &picked.agent_account)?;
            live.moved_by = message.by.clone();
        }
        let thread = &mut live.stored.thread;
        self.set_model(thread, picked.model)?;
        thread.effort = picked.effort;
        if thread.agent == Agent::Claude {
            if thread.running {
                thread.last_run = Some(thread.run_settings());
            }
            let told = [claude::model_line(thread.model.as_deref()), claude::effort_line(thread.effort.as_deref())];
            for line in told {
                live.write(line);
            }
        }
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        self.refresh_context(live)?;
        Ok(())
    }

    /// Gives the turn that runs the messages that waited to steer it, once it takes them.
    fn steer_waiting(&self, live: &mut Live) -> anyhow::Result<()> {
        let works = live.run.as_ref().is_some_and(|run| !run.received_result) && !live.stopping();
        if !works || !live.takes_messages() {
            return Ok(());
        }
        let steers = |live: &Live| {
            let ready = |queued: &Queued| queued.steers && !queued.held && !live.waits_to_switch(queued, false);
            live.queued.iter().position(ready)
        };
        while let Some(index) = steers(live) {
            self.go_on_with(live, &live.queued[index].clone())?;
            if !live.steer(&self.store, index)? {
                break;
            }
        }
        Ok(())
    }

    /// Gives the idle process the message that waits next, with what was picked for it. `false` when
    /// nothing was given, as when another process has to answer it.
    fn hand_over(&self, live: &mut Live) -> anyhow::Result<bool> {
        let Some(index) = live.next_to_give() else { return Ok(false) };
        if live.waits_to_switch(&live.queued[index], true) {
            return Ok(false);
        }
        self.go_on_with(live, &live.queued[index].clone())?;
        live.give(&self.store, index)
    }

    /// Deletes the thread and the threads its agent started, theirs first.
    pub async fn delete(self: &Arc<Self>, thread_id: &str) -> anyhow::Result<()> {
        self.refuse_bot_chat(thread_id)?;
        let children = self.descendants(thread_id);
        for child in children {
            self.delete_one(&child).await?;
        }
        self.delete_one(thread_id).await
    }

    async fn delete_one(self: &Arc<Self>, thread_id: &str) -> anyhow::Result<()> {
        let Some(mut live) = self.live(thread_id).await else { return Ok(()) };
        live.deleted = true;
        live.take_back_all_asked();
        self.answer_askers(&mut live);
        self.terminals.close_all(thread_id);
        self.lock_threads().remove(thread_id);
        if let Some(run) = &live.run {
            run.runner.stop(Stop::Kill);
        }
        if let Some(preparing) = &live.preparing {
            preparing.task.abort();
        }
        let thread = &live.stored.thread;
        let repository = self.project_path(&thread.project_id).await.unwrap_or_else(|_| thread.cwd.clone());
        if git::in_repository(&repository) {
            let (environment, name) = (self.environment.clone(), thread_id.to_string());
            tokio::spawn(async move { git::forget_snapshots(&repository, &environment, &name).await });
        }
        let worktree = self.lock_worktrees().remove(thread_id);
        let shared = |own: &ThreadWorktree| self.lock_worktrees().values().any(|other| other.path == own.path);
        if worktree.is_some_and(|own| !shared(&own)) {
            self.discard_worktree(&mut live).await;
            self.lock_git().remove(&live.stored.thread.cwd);
            self.announce_projects(&self.projects.lock().await);
        }
        self.mcp_tokens.forget(thread_id);
        let shown = self.store.media_of(thread_id)?;
        let attached = self.store.attachments(Some(thread_id))?;
        let forks = self.store.hand_on_history(thread_id)?;
        self.store.delete_thread(thread_id)?;
        let kept = self.store.attachments(None)?;
        for path in attached.iter().filter(|path| !kept.contains(path)) {
            files::remove_upload(&self.attachments_folder, path);
        }
        for media_id in shown {
            if !self.store.shows_media(&media_id)? {
                self.media.remove(&media_id);
            }
        }
        let is_chat = live.stored.is_chat();
        drop(live);
        if !is_chat {
            self.send_list(Message::ThreadDeleted { thread_id: thread_id.to_string() });
        }
        self.read_forks_elsewhere(forks).await;
        Ok(())
    }

    /// Whether an agent works, or a thread is about to move to another server or on its way there.
    pub async fn any_running(&self) -> bool {
        let runs = |live: &mut Live| (live.busy() || live.stored.thread.moving.is_some()).then_some(());
        !self.each_thread(runs).await.is_empty()
    }

    /// Answers with the project's id, also when the folder was a project already.
    pub async fn add_project(&self, path: &str) -> anyhow::Result<String> {
        let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
        if !Path::new(path).is_absolute() || !Path::new(path).is_dir() {
            bail!("{path} isn't a folder on your server.");
        }
        let icon = icons::find(path, &self.environment).await;
        let mut projects = self.projects.lock().await;
        if let Some(project) = projects.iter().find(|project| project.path == path) {
            return Ok(project.id.clone());
        }
        let project = StoredProject {
            id: new_id(),
            path: path.to_string(),
            created_at: now(),
            icon,
            icon_chosen: false,
            setup: None,
            voice_words: Vec::new(),
        };
        let id = project.id.clone();
        self.store.add_project(&project)?;
        projects.push(project);
        drop(projects);
        // The project arrives with what git says of it, so a client knows at once whether a
        // worktree can start there.
        self.read_git(path, false).await;
        self.announce_projects(&self.projects.lock().await);
        Ok(id)
    }

    /// Where new projects and clones go: `projects` in the server's folder.
    fn projects_folder(&self) -> PathBuf {
        self.no_project_folder.parent().unwrap_or(&self.no_project_folder).join("projects")
    }

    fn projects_root(&self) -> anyhow::Result<PathBuf> {
        let root = self.projects_folder();
        std::fs::create_dir_all(&root).with_context(|| format!("{} can't be made.", root.display()))?;
        Ok(root)
    }

    /// What has the folder `name` would have among the projects, and the first free name beside it.
    async fn folder_taken(&self, root: &Path, name: &str, message: String) -> FolderTaken {
        let path = root.join(name).to_string_lossy().into_owned();
        let projects = self.projects.lock().await;
        let project_id =
            projects.iter().find(|project| same_folder(&project.path, &path)).map(|project| project.id.clone());
        let free_name = relocate::free_name(root, name, |_| false);
        FolderTaken { path, project_id, free_name, message }
    }

    /// Starts a git repository in a new folder named after `name` and adds it as a project.
    pub async fn new_project(&self, name: &str) -> anyhow::Result<String> {
        let folder = folder_name(name).context("A project needs a name with a letter or a digit in it.")?;
        let root = self.projects_root()?;
        let path = root.join(&folder);
        if let Err(error) = std::fs::create_dir(&path) {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                let message =
                    format!("{} already exists. Pick another name, or add it as a local folder.", path.display());
                return Err(self.folder_taken(&root, &folder, message).await.into());
            }
            return Err(error).with_context(|| format!("{} can't be made.", path.display()));
        }
        let path = path.to_string_lossy().into_owned();
        if let Err(error) = git::init(&path, &self.environment).await {
            let _ = std::fs::remove_dir(&path);
            return Err(error);
        }
        self.add_project(&path).await
    }

    pub async fn github(&self) -> GitHubState {
        github::state(&self.environment).await
    }

    pub async fn github_repos(&self) -> anyhow::Result<Message> {
        github::repos(&self.environment).await
    }

    /// Clones `owner/name` from GitHub into a folder named `folder`, or after the repository, and
    /// adds it as a project. A folder that is that repository already is only added.
    pub async fn clone_repo(&self, repo: &str, folder: Option<&str>) -> anyhow::Result<String> {
        let root = self.projects_root()?;
        let name = match folder {
            Some(folder) => folder_name(folder).context("The folder needs a name with a letter or a digit in it.")?,
            None => github::repo_name(repo)?.to_string(),
        };
        let path = root.join(&name);
        let folder = path.to_string_lossy().into_owned();
        if !path.exists() {
            github::clone(repo, &folder, &self.environment).await?;
            return self.add_project(&folder).await;
        }
        let origin = git::origin(&folder, &self.environment).await.unwrap_or_default().to_lowercase();
        let origin = origin.trim_end_matches('/').trim_end_matches(".git");
        let repo = repo.to_lowercase();
        if !origin.ends_with(&format!("/{repo}")) && !origin.ends_with(&format!(":{repo}")) {
            let taken = self.folder_taken(&root, &name, format!("{folder} is already there and isn't {repo}.")).await;
            return Err(FolderTaken { project_id: None, ..taken }.into());
        }
        self.add_project(&folder).await
    }

    pub async fn remove_project(&self, project_id: &str) -> anyhow::Result<()> {
        let mut projects = self.projects.lock().await;
        if projects.iter().any(|project| project.id == project_id && self.is_no_project(project)) {
            bail!("No project stays on your server.");
        }
        self.store.remove_project(project_id)?;
        projects.retain(|project| project.id != project_id);
        self.announce_projects(&projects);
        Ok(())
    }

    pub async fn project_icon(&self, project_id: &str) -> anyhow::Result<Message> {
        let projects = self.projects.lock().await;
        let project = projects.iter().find(|project| project.id == project_id);
        let icon = project.and_then(|project| project.icon.as_deref()).context("That project has no icon.")?;
        Ok(Message::Icon { data: BASE64.encode(icons::read(icon)?) })
    }

    /// Makes the image at `path` the project's icon, or goes back to the one in its folder.
    pub async fn set_project_icon(&self, project_id: &str, path: Option<String>) -> anyhow::Result<()> {
        let found = match path {
            Some(_) => None,
            None => self.find_icon(&self.project_path(project_id).await?).await,
        };
        let mut projects = self.projects.lock().await;
        let project = projects
            .iter_mut()
            .find(|project| project.id == project_id)
            .context("That project is no longer on your server.")?;
        match path {
            Some(path) => {
                if icons::version(&path).is_none() {
                    bail!("{path} isn't an image of at most 1 MB.");
                }
                project.icon = Some(path);
                project.icon_chosen = true;
            }
            None => {
                project.icon = found;
                project.icon_chosen = false;
            }
        }
        self.store.save_project_icon(project)?;
        self.announce_projects(&projects);
        Ok(())
    }

    pub async fn project_images(&self, project_id: &str) -> anyhow::Result<Message> {
        let folder = self.project_path(project_id).await?;
        let paths = icons::all(&folder, &self.environment).await;
        Ok(Message::ProjectImages { folder, paths })
    }

    /// Sets the shell script that runs in every new worktree of the project, or takes it away.
    pub async fn set_project_setup(&self, project_id: &str, script: Option<String>) -> anyhow::Result<()> {
        let script = script.map(|script| script.trim().to_string()).filter(|script| !script.is_empty());
        if script.as_ref().is_some_and(|script| script.chars().count() > MAX_SETUP_CHARS) {
            bail!("The script can be at most {MAX_SETUP_CHARS} characters.");
        }
        let mut projects = self.projects.lock().await;
        let project = projects
            .iter_mut()
            .find(|project| project.id == project_id)
            .context("That project is no longer on your server.")?;
        project.setup = script;
        self.store.save_project_setup(project)?;
        self.announce_projects(&projects);
        Ok(())
    }

    /// Replaces the project's dictionary for dictation.
    pub async fn set_voice_words(&self, project_id: &str, words: Vec<VoiceWord>) -> anyhow::Result<()> {
        let words = crate::voice::checked_words(words)?;
        let mut projects = self.projects.lock().await;
        let project = projects
            .iter_mut()
            .find(|project| project.id == project_id)
            .context("That project is no longer on your server.")?;
        project.voice_words = words;
        self.store.save_voice_words(project)?;
        self.announce_projects(&projects);
        Ok(())
    }

    /// Has the writer clean up a dictation, as `voice::cleanup_prompt` asks.
    pub async fn clean_up_dictation(
        &self,
        text: &str,
        draft: Option<&str>,
        cue: Option<&str>,
    ) -> anyhow::Result<String> {
        anyhow::ensure!(text.len() <= crate::voice::MAX_CLEANUP, "That dictation is too long to clean up.");
        let writer = self.dictation_writer()?;
        let prompt = crate::voice::cleanup_prompt(text, draft, cue);
        let answer = generate::ask(&writer, &prompt, &crate::voice::cleanup_schema()).await;
        self.keep_written(&writer, Purpose::Dictation, "", None);
        let cleaned = answer?["text"].as_str().map(str::trim).unwrap_or_default().to_string();
        Ok(if cleaned.is_empty() { text.to_string() } else { cleaned })
    }

    /// What the user's question in the command panel looks for. Dropped, it stops the writer.
    pub async fn plan_ask(&self, question: &Question) -> anyhow::Result<Plan> {
        anyhow::ensure!(!question.text.trim().is_empty(), "Ask something first.");
        anyhow::ensure!(question.text.len() <= MAX_QUESTION * 4, "That question is too long.");
        let writer = self.ask_writer()?;
        let (prompt, schema) = (ask::prompt(question), ask::schema());
        let answer = tokio::time::timeout(ASK_WITHIN, generate::ask(&writer, &prompt, &schema)).await;
        self.keep_written(&writer, Purpose::Ask, "", None);
        Ok(ask::plan(&answer.context("The model took too long.")??, question))
    }

    /// The branches of the project's repository. The project is announced again when its branch
    /// was switched elsewhere, as in a terminal.
    pub async fn branches(self: &Arc<Self>, project_id: &str) -> anyhow::Result<Message> {
        let path = self.project_path(project_id).await?;
        let branches = git::branches(&path, &self.environment).await?;
        let hub = self.clone();
        tokio::spawn(async move { hub.read_git_now(&path).await });
        Ok(Message::Branches { branches })
    }

    /// What a new worktree on a branch made from `base` would start at. With `fetch` the remote
    /// is asked first, unless it was asked lately.
    pub async fn worktree_start(&self, project_id: &str, base: &str, fetch: bool) -> anyhow::Result<Message> {
        let path = self.project_path(project_id).await?;
        let mut problem = None;
        if fetch && git::in_repository(&path) {
            let fetched;
            (problem, fetched) = git::fetch_unless_fresh(&path, &self.environment).await;
            if fetched {
                self.pull_default_branch(project_id).await;
            }
        }
        let start = git::start(&path, &self.environment, base, false).await;
        Ok(Message::WorktreeStart { start: start.name().to_string(), problem })
    }

    /// The skills each account's agent can run in the project, as last listed, at once. Behind the
    /// answer they are listed again when a skill was added, removed or edited since, or after
    /// `SKILLS_FRESH` for those that come from elsewhere, and what changed goes to the clients that
    /// follow them. Only skills never listed are waited for: those of the account `wanted`, or
    /// without one everyone's.
    pub async fn skills(self: &Arc<Self>, project_id: &str, wanted: Option<&str>) -> anyhow::Result<Message> {
        let asked = Instant::now();
        let path = self.skills_path(project_id).await?;
        let accounts = self.skill_accounts(project_id);
        self.watch_new_skill_folders(project_id, &accounts);
        let mut unlisted = Vec::new();
        for account in accounts {
            let folders = self.skill_folders_stamp(&account, &path);
            let listed = self.listed_skills(project_id, &account.id);
            let is_fresh = |listed: &ListedSkills| listed.folders == folders && listed.at.elapsed() < SKILLS_FRESH;
            if listed.as_ref().is_some_and(is_fresh) {
                continue;
            }
            let is_wanted = wanted.is_none_or(|wanted| wanted == account.id);
            let listing = self.skill_listing(project_id, &path, &account, folders);
            if listing.folders != folders {
                let (hub, project_id, path) = (self.clone(), project_id.to_string(), path.clone());
                tokio::spawn(async move { hub.list_changed_skills_of_account(&project_id, &path, &account).await });
            }
            if listed.is_none() && is_wanted {
                unlisted.push(listing);
            }
        }
        for listing in unlisted {
            listing.wait().await;
        }
        if asked.elapsed() > SLOW_SKILLS {
            tracing::warn!(
                project_id,
                account = wanted,
                took_ms = asked.elapsed().as_millis() as u64,
                "listed skills slowly"
            );
        }
        let listed = self.lock_skills().get(project_id).cloned().unwrap_or_default();
        Ok(Message::Skills { accounts: in_account_order(&self.skill_accounts(project_id), &listed) })
    }

    /// The folder the agents list a project's skills in: a bot's home for its chat's.
    pub(super) async fn skills_path(&self, project_id: &str) -> anyhow::Result<PathBuf> {
        let Some(bot_id) = bot_of_project(project_id) else {
            return Ok(PathBuf::from(self.project_path(project_id).await?));
        };
        anyhow::ensure!(self.lock_bots().contains_key(bot_id), "That bot is no longer on your server.");
        Ok(self.bot_home(bot_id))
    }

    /// The accounts whose agents list a project's skills: only a bot's own for its chat's.
    fn skill_accounts(&self, project_id: &str) -> Vec<AgentAccount> {
        let accounts = self.agent_accounts();
        let bot =
            bot_of_project(project_id).and_then(|bot_id| self.lock_bots().get(bot_id).map(|state| state.bot.clone()));
        let Some(bot) = bot else { return accounts };
        vec![account_for(&accounts, bot.agent, &bot.agent_account)]
    }

    /// Each member's skills, by its id, as its agent last listed them in its home.
    pub(super) fn member_skills(&self, members: &[(String, String)]) -> Vec<(String, Vec<Skill>)> {
        members
            .iter()
            .map(|(bot_id, _)| {
                let project_id = bot_project_id(bot_id);
                let account = self.skill_accounts(&project_id).into_iter().next().map(|account| account.id);
                let listed = account.and_then(|account| self.listed_skills(&project_id, &account));
                (bot_id.clone(), listed.map(|listed| listed.skills).unwrap_or_default())
            })
            .collect()
    }

    fn skill_folders_stamp(&self, account: &AgentAccount, project: &Path) -> u64 {
        skills::folders_stamp(account.agent, &self.account_environment(account), project)
    }

    /// The account's listing of the project's skills under way, or a new one of folders with the
    /// stamp `folders`.
    fn skill_listing(
        self: &Arc<Self>,
        project_id: &str,
        path: &Path,
        account: &AgentAccount,
        folders: u64,
    ) -> SkillListing {
        let of = (project_id.to_string(), account.id.clone());
        let mut listings = self.skill_listings.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(listing) = listings.get(&of).filter(|listing| listing.runs()) {
            return listing.clone();
        }
        let (ending, ended) = watch::channel(());
        let listing = SkillListing { folders, ended };
        listings.insert(of, listing.clone());
        let (hub, project_id, path, account) =
            (self.clone(), project_id.to_string(), path.to_path_buf(), account.clone());
        tokio::spawn(async move {
            hub.ask_skills(&project_id, &path, &account, folders).await;
            drop(ending);
        });
        listing
    }

    /// Asks the account's agent for the skills it can run in the project, and keeps them.
    async fn ask_skills(self: &Arc<Self>, project_id: &str, path: &Path, account: &AgentAccount, folders: u64) {
        let environment = self.account_environment(account);
        let skills = match (account.agent, environment.executable(account.agent)) {
            (_, None) => Some(Vec::new()),
            (Agent::Claude, Some(_)) => skills::claude_skills(&environment, path).await,
            (Agent::Codex, Some(_)) => skills::codex_skills(&environment, path).await,
            (Agent::Antigravity, Some(_)) => Some(Vec::new()),
            (Agent::OpenCode, Some(_)) => opencode::account::skills(&environment, path).await,
        };
        self.keep_skills(project_id, &account.id, folders, skills);
    }

    /// Keeps what the account listed of the project's skills, or what it last did while it doesn't
    /// answer, and tells the clients that follow the skills once every account's are known and they
    /// changed.
    fn keep_skills(&self, project_id: &str, account: &str, folders: u64, skills: Option<Vec<Skill>>) {
        let accounts = self.skill_accounts(project_id);
        let mut lists = self.lock_skills();
        let listed = lists.entry(project_id.to_string()).or_default();
        let before = listed.get(account).map(|listed| listed.skills.clone());
        let skills = skills.or_else(|| before.clone()).unwrap_or_default();
        let changed = before.as_ref() != Some(&skills);
        listed.insert(account.to_string(), ListedSkills { at: Instant::now(), folders, skills });
        let now = in_account_order(&accounts, listed);
        if changed && now.len() == accounts.len() {
            let _ =
                self.skill_updates.send(Message::ProjectSkills { project_id: project_id.to_string(), accounts: now });
        }
    }

    /// What the agents highlight, as they do.
    pub fn watch_highlights(&self) -> broadcast::Receiver<Highlighted> {
        self.highlighted.subscribe()
    }

    /// The skills of each project, whenever they change.
    pub fn watch_skills(&self) -> broadcast::Receiver<Message> {
        self.skill_updates.subscribe()
    }

    /// Has the skills a message to the thread may start listed as they are now: those of its account,
    /// and in a group chat each member's.
    async fn list_skills_now(self: &Arc<Self>, thread_id: Option<&str>, new_thread: Option<&NewThread>) {
        if let Some(group_id) = thread_id.and_then(|thread_id| self.slot(thread_id)?.group) {
            let mut listing = tokio::task::JoinSet::new();
            for (bot_id, _) in self.named_members(&group_id) {
                let hub = self.clone();
                listing.spawn(async move { hub.list_changed_skills_of(&bot_project_id(&bot_id), None).await });
            }
            listing.join_all().await;
            return;
        }
        let (project_id, account) = match (thread_id, new_thread) {
            (Some(thread_id), _) => {
                let Some(thread) = self.thread(thread_id).await else { return };
                let account = self.account_of(&thread);
                (thread.project_id, account)
            }
            (None, Some(new_thread)) => {
                let account = new_thread.agent_account.as_deref().unwrap_or_default();
                let account = account_for(&self.agent_accounts(), new_thread.agent, account);
                (new_thread.project_id.clone(), account)
            }
            (None, None) => return,
        };
        let _ = self.list_changed_skills_of(&project_id, Some(&account.id)).await;
    }

    /// Lists the project's skills again, of the account `wanted` or without one of every account,
    /// and waits for those that aren't listed as they are now.
    async fn list_changed_skills_of(self: &Arc<Self>, project_id: &str, wanted: Option<&str>) -> anyhow::Result<()> {
        let path = self.skills_path(project_id).await?;
        if let Some(way) = self.gateway.get() {
            for agent in agent_accounts::GATEWAY_AGENTS {
                let own = way.folder.join(agent_accounts::usual_id(agent));
                agent_accounts::share_skills(agent, &own, &self.environment);
            }
        }
        let mut accounts = self.skill_accounts(project_id);
        self.watch_new_skill_folders(project_id, &accounts);
        accounts.retain(|account| wanted.is_none_or(|wanted| wanted == account.id));
        let mut listing = tokio::task::JoinSet::new();
        for account in accounts {
            let (hub, project_id, path) = (self.clone(), project_id.to_string(), path.clone());
            listing.spawn(async move { hub.list_changed_skills_of_account(&project_id, &path, &account).await });
        }
        listing.join_all().await;
        Ok(())
    }

    /// Watches the folders of the project's skills once an account is to list them for the first time.
    fn watch_new_skill_folders(self: &Arc<Self>, project_id: &str, accounts: &[AgentAccount]) {
        let mut lists = self.lock_skills();
        let listed = lists.entry(project_id.to_string()).or_default();
        if accounts.iter().all(|account| listed.contains_key(&account.id)) {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move { hub.follow_skill_folders().await });
    }

    async fn list_changed_skills_of_account(self: &Arc<Self>, project_id: &str, path: &Path, account: &AgentAccount) {
        let folders = self.skill_folders_stamp(account, path);
        // The first may have started before the last change, and lack it.
        for _ in 0..2 {
            if self.listed_skills(project_id, &account.id).is_some_and(|listed| listed.folders == folders) {
                return;
            }
            self.skill_listing(project_id, path, account, folders).wait().await;
        }
    }

    fn lock_skills(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashMap<String, ListedSkills>>> {
        self.skills.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn listed_skills(&self, project_id: &str, account: &str) -> Option<ListedSkills> {
        self.lock_skills().get(project_id)?.get(account).cloned()
    }

    /// The skills the thread's account listed in its project that `text` starts.
    fn mentioned_skills(&self, thread: &Thread, text: &str) -> Vec<SkillMention> {
        let listed = self.listed_skills(&thread.project_id, &self.account_of(thread).id);
        skills::mentioned(text, &listed.map(|listed| listed.skills).unwrap_or_default())
    }

    /// Brings the base a new worktree starts from up to the remote's, and says where it starts now.
    pub async fn update_base(&self, project_id: &str, base: &str) -> anyhow::Result<Message> {
        let path = self.project_path(project_id).await?;
        if let Some(problem) = git::start(&path, &self.environment, base, true).await.problem {
            bail!(problem);
        }
        if git::current_branch(&path).as_deref() == Some(base) {
            self.refuse_while_working(&path).await?;
        }
        git::update_base(&path, &self.environment, base).await?;
        self.read_git(&path, false).await;
        let start = git::start(&path, &self.environment, base, false).await;
        Ok(Message::WorktreeStart { start: start.name().to_string(), problem: None })
    }

    /// Checks a branch out in the project's folder, where its threads without a worktree work.
    pub async fn switch_branch(&self, project_id: &str, branch: &str, create: bool) -> anyhow::Result<()> {
        let path = self.project_path(project_id).await?;
        self.refuse_while_working(&path).await?;
        if !create {
            self.take_back_branch(&path, branch).await?;
        }
        git::switch(&path, &self.environment, branch, create).await?;
        self.read_git(&path, false).await;
        self.announce_projects(&self.projects.lock().await);
        Ok(())
    }

    /// A thread's worktree whose agent switched onto `branch` gives it back, so that the project's
    /// folder can check it out. A worktree that isn't a thread's, or whose agent still works, keeps it.
    async fn take_back_branch(&self, path: &str, branch: &str) -> anyhow::Result<()> {
        let Some(holder) = git::worktree_holding(path, &self.environment, branch).await else { return Ok(()) };
        let holders = self
            .each_thread(|live| {
                let holds = same_folder(&live.stored.thread.cwd, &holder);
                let branch = live.stored.worktree.as_ref().map(|worktree| worktree.branch.clone());
                holds.then(|| (live.activity.running, live.stored.thread.title.clone(), branch))
            })
            .await;
        let own = match holders.into_iter().next() {
            None => bail!("{branch} is checked out in the worktree at {holder}."),
            Some((true, title, _)) => {
                bail!("{branch} is checked out in the worktree of “{title}”, which is still working.")
            }
            Some((false, _, own)) => own,
        };
        git::release_branch(&holder, &self.environment, own.as_deref()).await?;
        self.read_git(&holder, false).await;
        Ok(())
    }

    pub async fn init_repository(&self, project_id: &str) -> anyhow::Result<()> {
        let path = self.project_path(project_id).await?;
        if Path::new(&path) == self.no_project_folder {
            bail!("A thread without a project has no repository.");
        }
        if self.in_repository(&path) {
            bail!("This folder is already in a git repository.");
        }
        git::init(&path, &self.environment).await?;
        self.read_git(&path, false).await;
        Ok(())
    }

    async fn refuse_while_working(&self, folder: &str) -> anyhow::Result<()> {
        let working =
            self.each_thread(|live| (live.stored.thread.cwd == folder && live.activity.running).then_some(()));
        if !working.await.is_empty() {
            bail!("An agent is still working. Switch branches when it has finished.");
        }
        Ok(())
    }

    /// What a client shows of git where it looks, read at once. The fetch it asks for, unless one
    /// ran lately, and the pull request run behind the answer, and every client is told what they
    /// changed.
    pub async fn git_status_shown(
        self: &Arc<Self>,
        project_id: &str,
        thread_id: Option<&str>,
        fetch: bool,
    ) -> anyhow::Result<Message> {
        let path = self.git_folder(project_id, thread_id).await?;
        let fetch = fetch && git::in_repository(&path);
        let problem = match fetch {
            true => git::fresh_fetch_problem(&path, &self.environment).await,
            false => None,
        };
        let (status, files, look_up) = self.read_git_now(&path).await;
        if !fetch && !look_up {
            return Ok(Message::GitStatus { status, files, problem });
        }
        let (hub, project_id) = (self.clone(), project_id.to_string());
        tokio::spawn(async move {
            if fetch && git::fetch_unless_fresh(&path, &hub.environment).await.1 {
                hub.pull_default_branch(&project_id).await;
            }
            hub.read_git(&path, fetch).await;
        });
        Ok(Message::GitStatus { status, files, problem })
    }

    /// What git says now about the project's folder, or about the thread's worktree, which every
    /// client is told when it has changed.
    pub async fn git_status(&self, project_id: &str, thread_id: Option<&str>, fetch: bool) -> anyhow::Result<Message> {
        let path = self.git_folder(project_id, thread_id).await?;
        let problem = match fetch && git::in_repository(&path) {
            true => git::fetch(&path, &self.environment).await,
            false => None,
        };
        if fetch {
            self.pull_default_branch(project_id).await;
        }
        let (status, files) = self.read_git(&path, fetch).await;
        Ok(Message::GitStatus { status, files, problem })
    }

    /// The changes in the folder the thread works in, or in the project's folder, as a patch.
    pub async fn diff(&self, project_id: &str, thread_id: Option<&str>, scope: DiffScope) -> anyhow::Result<Message> {
        let folder = self.git_folder(project_id, thread_id).await?;
        let environment = &self.environment;
        let (from, to) = match scope {
            DiffScope::PullRequest { number } => {
                let folder = self.github_folder(project_id, thread_id).await?;
                let (patch, truncated) = pull_requests::diff(&folder, environment, number).await?;
                return Ok(Message::Diff { patch, truncated });
            }
            DiffScope::Commit { sha } => {
                let folder = self.github_folder(project_id, thread_id).await?;
                let (patch, truncated) = pull_requests::commit_diff(&folder, environment, &sha).await?;
                return Ok(Message::Diff { patch, truncated });
            }
            DiffScope::Turn { item_id } => {
                let thread_id = thread_id.context("A turn's changes are asked for with its thread.")?;
                let changes = match self.store.item(thread_id, &item_id)?.map(|item| item.kind) {
                    Some(ItemKind::TurnEnd { summary }) => summary.changes,
                    _ => None,
                };
                let snapshot = changes.context("What that turn changed is no longer known.")?.snapshot;
                (git::before_snapshot(&snapshot), snapshot)
            }
            DiffScope::Uncommitted => git::uncommitted(&folder, environment).await?,
            DiffScope::Branch => {
                let base = self.worktree_base(thread_id).await;
                git::since_branching(&folder, environment, base.as_deref()).await?
            }
        };
        let (patch, truncated) = git::patch_between(&folder, environment, &from, &to).await?;
        Ok(Message::Diff { patch, truncated })
    }

    /// What GitHub says of the pull request, read in the folder the thread works in or the
    /// project's. The threads in that folder that opened it are told what became of it.
    pub async fn pull_request(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        number: u64,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        let pull_request = pull_requests::detail(&folder, &self.environment, number).await?;
        self.keep_pull_request_of(&folder, &pull_request.pull_request).await;
        Ok(Message::PullRequest { pull_request: Box::new(pull_request) })
    }

    /// Does something to the pull request, then reads it and the folder's git state again.
    pub async fn pull_request_action(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        number: u64,
        action: PullRequestAction,
        method: Option<MergeMethod>,
        text: Option<&str>,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        let stage = pull_requests::stage(action);
        let following = match stage {
            Some(_) => self.threads_following(project_id, number).await,
            None => Vec::new(),
        };
        for thread_id in &following {
            self.set_git_stage(Some(thread_id), stage).await;
        }
        let acted = pull_requests::act(&folder, &self.environment, number, action, method, text).await;
        for thread_id in &following {
            self.set_git_stage(Some(thread_id), None).await;
        }
        let (title, url) = acted?;
        let pull_request = pull_requests::detail(&folder, &self.environment, number).await?;
        self.keep_pull_request_of(&folder, &pull_request.pull_request).await;
        self.read_git(&folder, true).await;
        Ok(Message::PullRequestDone { title, url, pull_request: Box::new(pull_request) })
    }

    /// The project's threads whose pull request has that number.
    async fn threads_following(&self, project_id: &str, number: u64) -> Vec<String> {
        self.each_thread(|live| {
            let thread = &live.stored.thread;
            let follows = thread.project_id == project_id
                && thread.pull_request.as_ref().is_some_and(|found| found.number == number);
            follows.then(|| thread.id.clone())
        })
        .await
    }

    /// Changes the pull request as the edit says, then reads it again.
    pub async fn pull_request_edit(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        number: u64,
        edit: PullRequestEdit,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        let title = pull_requests::edit(&folder, &self.environment, number, &edit).await?;
        let pull_request = pull_requests::detail(&folder, &self.environment, number).await?;
        self.keep_pull_request_of(&folder, &pull_request.pull_request).await;
        Ok(Message::PullRequestDone { title, url: None, pull_request: Box::new(pull_request) })
    }

    /// The pull requests of the project's repository.
    pub async fn pull_requests(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        state: PullRequestState,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        Ok(Message::PullRequests { pull_requests: pull_requests::list(&folder, &self.environment, state).await? })
    }

    /// The latest runs of the project's GitHub Actions, with its workflows.
    pub async fn workflow_runs(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        workflow: Option<u64>,
        this_branch: bool,
        state: Option<RunFilter>,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        let branch = match this_branch {
            true => Some(actions::checked_out(&folder, &self.environment).await?),
            false => None,
        };
        let (runs, workflows) = tokio::join!(
            actions::runs(&folder, &self.environment, workflow, branch.as_deref(), state),
            actions::workflows(&folder, &self.environment),
        );
        let (total, runs) = runs?;
        Ok(Message::WorkflowRuns { total, branch, workflows: workflows.unwrap_or_default(), runs })
    }

    /// One run of the project's GitHub Actions.
    pub async fn workflow_run(&self, project_id: &str, thread_id: Option<&str>, id: u64) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        Ok(Message::WorkflowRunDetail { run: Box::new(actions::detail(&folder, &self.environment, id).await?) })
    }

    /// What a job of a run printed.
    pub async fn job_log(&self, project_id: &str, thread_id: Option<&str>, job_id: u64) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        let (steps, log, truncated) = actions::log(&folder, &self.environment, job_id).await?;
        Ok(Message::JobLog { steps, log, truncated })
    }

    /// Cancels or runs again a run, then reads it again.
    pub async fn workflow_run_action(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        id: u64,
        action: WorkflowRunAction,
    ) -> anyhow::Result<Message> {
        let folder = self.github_folder(project_id, thread_id).await?;
        actions::act(&folder, &self.environment, id, action).await?;
        Ok(Message::WorkflowRunDetail { run: Box::new(actions::detail(&folder, &self.environment, id).await?) })
    }

    /// Makes the pull request with that number the thread's own, or takes its own away.
    pub async fn link_pull_request(&self, thread_id: &str, number: Option<u64>) -> anyhow::Result<()> {
        let project_id = self.thread(thread_id).await.context("That thread no longer exists.")?.project_id;
        let found = match number {
            Some(number) => {
                let folder = self.github_folder(&project_id, Some(thread_id)).await?;
                let found = git::pull_request_numbered(&folder, &self.environment, number).await;
                Some(found.with_context(|| format!("GitHub has no pull request #{number} in this repository."))?)
            }
            None => None,
        };
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        live.stored.thread.watching &= found
            .as_ref()
            .is_some_and(|found| live.stored.thread.pull_request.as_ref().map(|own| own.number) == Some(found.number));
        live.stored.thread.pull_request = found;
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// Has the thread's agent told what happens on its pull request, or stops it.
    pub async fn watch_pull_request(&self, thread_id: &str, watch: bool) -> anyhow::Result<()> {
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        if watch && !live.stored.thread.pull_request.as_ref().is_some_and(PullRequest::is_open) {
            bail!("This thread has no open pull request to watch.");
        }
        live.stored.thread.watching = watch;
        self.lock_watched().remove(thread_id);
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    fn lock_watched(&self) -> std::sync::MutexGuard<'_, HashMap<String, Seen>> {
        self.watched.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Fetches the price list from `url` now and once a day, and keeps it for when it can't.
    pub fn keep_prices_current(self: &Arc<Self>, url: String) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                let fetched = pricing::fetch(&url).await;
                let wait = if fetched.is_ok() { PRICES_STALE } else { PRICES_RETRY };
                match fetched {
                    Ok(prices) => hub.set_prices(prices),
                    Err(error) => tracing::warn!("couldn't fetch the price list: {error:#}"),
                }
                hub.price_started_agents().await;
                tokio::time::sleep(wait).await;
            }
        });
    }

    pub fn set_prices(&self, prices: Prices) {
        let saved = serde_json::to_string(&prices).ok();
        if let Err(error) = self.store.set_setting(PRICES, saved.as_deref()) {
            tracing::warn!("couldn't keep the price list: {error:#}");
        }
        *self.prices.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = prices;
    }

    /// What the agents spent from `since` until `until` and what the API would have charged, and
    /// what this server's copies say the agents of the `removed` servers spent.
    pub fn usage(
        &self,
        since: f64,
        until: f64,
        bucket_secs: u32,
        utc_offset_secs: i32,
        removed: &[String],
    ) -> anyhow::Result<Message> {
        let mut buckets = self.store.usage(since, until, bucket_secs, utc_offset_secs)?;
        let accounts = self.agent_accounts();
        let prices = self.prices.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for bucket in &mut buckets {
            prices.price(bucket);
            if let Some(account) = accounts.iter().find(|account| account.id == bucket.account_name) {
                bucket.account_name = account.name.clone();
            }
        }
        let mut copies = Vec::new();
        for origin in removed {
            let mut buckets = self.store.usage_of(Some(origin), since, until, bucket_secs, utc_offset_secs)?;
            buckets.iter_mut().for_each(|bucket| prices.price(bucket));
            copies.push(OriginUsage { origin: origin.clone(), buckets });
        }
        Ok(Message::Usage { buckets, copies })
    }

    /// What was done, as `usage` asks it, with the accounts by their names.
    pub fn activity(
        &self,
        since: f64,
        until: f64,
        bucket_secs: u32,
        utc_offset_secs: i32,
        removed: &[String],
    ) -> anyhow::Result<Message> {
        let mut report = self.store.activity_of(None, since, until, bucket_secs, utc_offset_secs)?;
        let connected = self.connected.lock().unwrap();
        for record in &mut report.clients {
            record.connected = connected.contains_key(&record.device);
        }
        drop(connected);
        let accounts = self.agent_accounts();
        for bucket in &mut report.turns {
            if let Some(account) = accounts.iter().find(|account| account.id == bucket.agent_account) {
                bucket.agent_account = account.name.clone();
            }
        }
        let mut copies = Vec::new();
        for origin in removed {
            let report = self.store.activity_of(Some(origin), since, until, bucket_secs, utc_offset_secs)?;
            copies.push(OriginActivity { origin: origin.clone(), report });
        }
        Ok(Message::ActivityReport { report, copies })
    }

    pub fn client_connected(&self, device: &str) {
        let mut connected = self.connected.lock().unwrap();
        if connected.is_empty() {
            self.client_came.notify_one();
        }
        *connected.entry(device.to_string()).or_default() += 1;
    }

    fn any_client(&self) -> bool {
        !self.connected.lock().unwrap().is_empty()
    }

    pub fn client_disconnected(&self, device: &str) {
        {
            let mut connected = self.connected.lock().unwrap();
            let Some(count) = connected.get_mut(device) else { return };
            *count -= 1;
            if *count > 0 {
                return;
            }
            connected.remove(device);
        }
        let (store, device, at) = (self.store.clone(), device.to_string(), now());
        tokio::task::spawn_blocking(move || {
            if let Err(error) = store.client_left(&device, at) {
                tracing::warn!("couldn't keep when a client left: {error:#}");
            }
        });
    }

    /// What changed in a log after `after`: this server's own, or its copy of `origin`'s. The own
    /// log's projects say which is the "No project", and its usage the names of the accounts.
    pub fn changes(&self, origin: Option<&str>, after: u64, until: Option<u64>) -> anyhow::Result<Message> {
        let Some(origin) = origin else {
            let mut part = self.store.changes(after)?;
            for logged in &mut part.set.projects {
                if Path::new(&logged.value.path) == self.no_project_folder {
                    logged.value.name = "No project".to_string();
                    logged.value.no_project = true;
                }
            }
            let accounts = self.agent_accounts();
            for logged in &mut part.set.usage {
                if let Some(account) = accounts.iter().find(|account| account.id == logged.value.agent_account) {
                    logged.value.agent_account = account.name.clone();
                }
            }
            return Ok(Message::Changes { batch: part.encode()? });
        };
        let part = self.store.copied_changes(origin, after, until)?;
        Ok(Message::Changes { batch: part.encode()? })
    }

    pub fn watermarks(&self, bucket: Vec<String>) -> anyhow::Result<Message> {
        Ok(Message::Watermarks {
            own: self.store.watermark()?,
            copies: self.store.origin_watermarks()?,
            bucket,
            bots: true,
            rereads: self.store.origin_rereads()?,
        })
    }

    /// What the agents' accounts have used of their plans now: read again unless they just were.
    pub async fn limits(&self) -> Message {
        let agents = self.read_limits(LIMITS_ANSWER_WITHIN).await;
        let age_secs = self.limits.lock().await.as_ref().map_or(0.0, |(at, _)| at.elapsed().as_secs_f64());
        Message::Limits { agents, age_secs }
    }

    /// Spends one of the account's limit resets, which ends the wait of its threads its limit stopped.
    /// What the accounts have used, read again.
    pub async fn use_limit_reset(self: &Arc<Self>, account_id: &str, reset: &str) -> anyhow::Result<Vec<AgentLimits>> {
        let account = self.agent_accounts().into_iter().find(|account| account.id == account_id);
        let account = account.context("There is no such account.")?;
        if account.gateway {
            let way = self.gateway.get().context("Your account has no gateway.")?;
            way.tunnel.use_reset(account.agent, account.pin.clone(), reset).await?;
            tracing::info!(account = account_id, "used a limit reset");
            return Ok(self.gateway_limit_reset(account.agent, account.pin.as_deref()).await);
        }
        resets::use_own(&account, &self.account_environment(&account), reset).await?;
        tracing::info!(account = account_id, "used a limit reset");
        *self.limits.lock().await = None;
        self.end_limit_waits(|on| on.id == account.id).await;
        Ok(self.read_limits(LIMITS_ANSWER_WITHIN).await)
    }

    /// One of the gateway's accounts of `agent` was refilled, `account` or the one its threads of the agent
    /// start on: the threads on it, and those the gateway places, stop waiting for their limit. What the
    /// accounts have used, read again.
    pub async fn gateway_limit_reset(self: &Arc<Self>, agent: Agent, account: Option<&str>) -> Vec<AgentLimits> {
        self.follow_gateway().await;
        *self.limits.lock().await = None;
        self.end_limit_waits(|on| {
            on.gateway && on.agent == agent && (on.pin.is_none() || on.pin.as_deref() == account)
        })
        .await;
        self.read_limits(LIMITS_ANSWER_WITHIN).await
    }

    /// Ends the wait of the threads their limit stopped on the accounts that were `refilled`: those to
    /// continue at its reset continue now, and the others no longer wait.
    async fn end_limit_waits(self: &Arc<Self>, refilled: impl Fn(&AgentAccount) -> bool) {
        let continuing = self
            .each_thread(|live| {
                let Some(Interruption::Limit { continues, .. }) = live.stored.thread.interruption else { return None };
                if live.busy() || !refilled(&self.account_of(&live.stored.thread)) {
                    return None;
                }
                if continues && live.stored.thread.archived_at.is_none() {
                    return Some(live.stored.thread.id.clone());
                }
                self.stop_waiting(live);
                None
            })
            .await;
        for thread_id in continuing {
            if let Err(error) = self.continue_thread(&thread_id, Err(ServerReason::Limit), None).await {
                tracing::warn!(thread_id, "couldn't continue a thread after a limit reset: {error:#}");
            }
        }
    }

    /// The thread no longer waits for its usage limit.
    fn stop_waiting(&self, live: &mut Live) {
        live.stored.thread.interruption = None;
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::warn!("couldn't keep a thread that no longer waits for its limit: {error:#}");
        }
        self.announce(&live.stored.thread);
    }

    /// Reads what the agents' accounts have used of their plans, unless they were read within
    /// `kept_for`. An account that can't be read keeps what it said last time, beside why.
    async fn read_limits(&self, kept_for: Duration) -> Vec<AgentLimits> {
        let mut kept = self.limits.lock().await;
        if let Some((_, agents)) = kept.as_ref().filter(|(at, _)| at.elapsed() < kept_for) {
            return agents.clone();
        }
        let (pooled, own): (Vec<_>, Vec<_>) = self.agent_accounts().into_iter().partition(|account| account.gateway);
        let own = own.into_iter().map(|account| {
            let environment = self.account_environment(&account);
            (account, environment)
        });
        let (mut read, pools) = tokio::join!(limits::read(own.collect()), self.read_pools(pooled));
        read.extend(pools);
        let before = kept.as_ref().map(|(_, agents)| agents.as_slice()).unwrap_or_default();
        let agents = limits::kept(read, before);
        self.note_signed_in(&agents);
        *kept = Some((Instant::now(), agents.clone()));
        agents
    }

    /// What the gateway's accounts that new threads of the Gateway accounts would start on have used,
    /// and for each one pinned to an account, what that account has.
    async fn read_pools(&self, accounts: Vec<AgentAccount>) -> Vec<AgentLimits> {
        let Some(way) = self.gateway.get() else { return vec![] };
        let pool = way.pool();
        let (pinned, placing): (Vec<_>, Vec<_>) = accounts.into_iter().partition(|account| account.pin.is_some());
        let pinned = pinned.into_iter().map(|account| {
            let pooled = pool.iter().find(|pooled| account.pin.as_deref() == Some(pooled.id.as_str()));
            limits::pinned(&account, pooled)
        });
        let reads: Vec<_> = placing
            .into_iter()
            .map(|account| {
                let tunnel = way.tunnel.clone();
                tokio::spawn(async move { limits::pooled(&account, tunnel.pool(account.agent).await) })
            })
            .collect();
        let mut read: Vec<AgentLimits> = pinned.collect();
        for task in reads {
            read.extend(task.await.ok());
        }
        read
    }

    /// Puts what the gateway's accounts have used, as `pool` lists them, in the limits read last,
    /// for the accounts pinned to them.
    async fn keep_pinned_limits(&self, accounts: &[AgentAccount], pool: &[GatewayAccount]) {
        let mut kept = self.limits.lock().await;
        let Some((_, agents)) = kept.as_mut() else { return };
        for account in accounts.iter().filter(|account| account.pin.is_some()) {
            let pooled = pool.iter().find(|pooled| account.pin.as_deref() == Some(pooled.id.as_str()));
            let listed = limits::pinned(account, pooled);
            let same = |read: &&mut AgentLimits| read.agent == account.agent && read.account_name == account.name;
            match agents.iter_mut().find(same) {
                Some(read) => *read = listed,
                None => agents.push(listed),
            }
        }
    }

    /// Looks at the watched pull requests every so often and tells their threads' agents what
    /// changed.
    pub fn watch_pull_requests(self: &Arc<Self>, every: Duration) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                hub.look_at_watched().await;
            }
        });
    }

    async fn look_at_watched(self: &Arc<Self>) {
        let watched: Vec<(String, String, u64)> = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                let number = thread.pull_request.as_ref().filter(|_| thread.watching)?.number;
                Some((thread.id.clone(), thread.project_id.clone(), number))
            })
            .await;
        for (thread_id, project_id, number) in watched {
            let Ok(folder) = self.github_folder(&project_id, Some(&thread_id)).await else { continue };
            let Ok(found) = pull_requests::detail(&folder, &self.environment, number).await else { continue };
            self.keep_pull_request_of(&folder, &found.pull_request).await;
            let seen = seen(&found);
            let before = self.lock_watched().insert(thread_id.clone(), seen.clone());
            let Some(before) = before else { continue };
            let Some(text) = news(&found, &before, &seen) else { continue };
            if let Err(error) = self
                .send(
                    Some(thread_id.clone()),
                    None,
                    NewMessage::text(text, Actor::Server { reason: ServerReason::PullRequest }),
                )
                .await
            {
                tracing::warn!(thread_id, "couldn't tell the agent about its pull request: {error:#}");
            }
        }
    }

    /// The folder `gh` is run in for the thread's pull requests: where it works, or the project's
    /// folder while its worktree is gone.
    async fn github_folder(&self, project_id: &str, thread_id: Option<&str>) -> anyhow::Result<String> {
        let folder = self.git_folder(project_id, thread_id).await?;
        if Path::new(&folder).is_dir() {
            return Ok(folder);
        }
        self.project_path(project_id).await
    }

    /// What is in a folder inside the one the thread works in, or inside the project's.
    pub async fn list_files(&self, project_id: &str, thread_id: Option<&str>, path: &str) -> anyhow::Result<Message> {
        let folder = self.git_folder(project_id, thread_id).await?;
        files::list_files(&folder, path, &self.environment).await
    }

    /// The files of the folder the thread works in, or the project's, whose paths fit `query`.
    pub async fn search_paths(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        query: &str,
        limit: u32,
    ) -> anyhow::Result<Message> {
        let folder = self.git_folder(project_id, thread_id).await?;
        let limit = (limit as usize).min(200);
        Ok(crate::project_search::search_paths(&self.searched_folders, &folder, &self.environment, query, limit).await)
    }

    /// The lines of the files of the folder the thread works in, or the project's, that fit `query`.
    pub async fn search_contents(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        query: &str,
        options: motile_protocol::wire::ContentOptions,
        limit: u32,
    ) -> anyhow::Result<Message> {
        let folder = self.git_folder(project_id, thread_id).await?;
        Ok(crate::project_search::search_contents(&folder, query, options, (limit as usize).min(500)).await)
    }

    /// A file inside the folder the thread works in, or inside the project's, or the one git
    /// keeps as `blob` there: its bytes, what kind it is, its size and how many of its bytes to
    /// send.
    pub async fn open_file(
        &self,
        project_id: &str,
        thread_id: Option<&str>,
        path: &str,
        blob: Option<&str>,
    ) -> anyhow::Result<(FileBytes, FileKind, u64, u64)> {
        let Some(blob) = blob else {
            if motile_protocol::paths::is_absolute(path) {
                return files::open_found(&self.readable.file(path)?, path).await;
            }
            let folder = self.git_folder(project_id, thread_id).await?;
            return files::open_file(&folder, path).await;
        };
        let folder = self.github_folder(project_id, thread_id).await?;
        files::open_blob(&folder, &self.environment, path, blob).await
    }

    /// Where the thread works: in its worktree, in its own folder in "No project", or in the
    /// project's folder.
    async fn git_folder(&self, project_id: &str, thread_id: Option<&str>) -> anyhow::Result<String> {
        if let Some(bot_id) = motile_protocol::wire::bot_of_project(project_id) {
            return Ok(self.bot_home(bot_id).to_string_lossy().into_owned());
        }
        let worktree = thread_id.and_then(|thread_id| self.lock_worktrees().get(thread_id).map(|own| own.path.clone()));
        if let Some(path) = worktree {
            return Ok(path);
        }
        let path = self.project_path(project_id).await?;
        let Some(thread_id) = thread_id.filter(|_| Path::new(&path) == self.no_project_folder) else { return Ok(path) };
        let thread = self.thread(thread_id).await.context("That thread is no longer on your server.")?;
        Ok(thread.cwd)
    }

    /// Reads the folder's status. GitHub is asked for the branch's pull request when it was last
    /// asked a while ago or for another commit, and always with `ask_again`. On a detached HEAD
    /// that is the branch a thread's worktree was last on.
    async fn read_git(&self, path: &str, ask_again: bool) -> (Option<GitStatus>, Vec<ChangedFile>) {
        let Some((mut status, files, head)) = git::status(path, &self.environment).await else {
            if self.lock_git().remove(path).is_some() {
                self.announce_projects(&self.projects.lock().await);
            }
            return (None, Vec::new());
        };
        if let Some(branch) = &status.branch {
            self.follow_worktree_branches(path, branch).await;
        }
        let detached_from = match &status.branch {
            Some(_) => None,
            None => self.last_branch_at(path).filter(|branch| status.default_branch.as_ref() != Some(branch)),
        };
        let known = match self.lock_git().get(path) {
            Some(read) if !ask_again && read.head == head && read.status.branch == status.branch => {
                Some((read.status.pull_request.clone(), read.pull_request_read))
            }
            _ => None,
        };
        let pushed = status.upstream || (status.ahead == 0 && !status.default);
        let (pull_request, pull_request_read) = match known {
            Some(known) if known.1.elapsed() < PULL_REQUEST_FRESH => known,
            _ if status.pull_requests && (detached_from.is_some() || (status.branch.is_some() && pushed)) => {
                let found = git::pull_request(path, &self.environment, detached_from.as_deref()).await;
                // On the default branch a merged or closed one is another branch's history.
                (found.filter(|found| found.is_open() || !status.default), Instant::now())
            }
            _ => (None, Instant::now()),
        };
        if let Some(found) = &pull_request {
            self.follow_pull_request_of(path, found).await;
        }
        status.pull_request = pull_request;
        let read = GitRead { status: status.clone(), head, pull_request_read };
        let before = self.lock_git().insert(path.to_string(), read);
        if before.map(|before| before.status).as_ref() != Some(&status) {
            self.announce_projects(&self.projects.lock().await);
        }
        (Some(status), files)
    }

    /// What git says now of the folder, which every client is told when it changed, with the pull
    /// request last looked up for its branch while that is still open or nothing was committed
    /// since. Says too whether the pull request is due to be looked up again; until then, the
    /// threads don't follow it.
    async fn read_git_now(&self, path: &str) -> (Option<GitStatus>, Vec<ChangedFile>, bool) {
        let Some((mut status, files, head)) = git::status(path, &self.environment).await else {
            if self.lock_git().remove(path).is_some() {
                self.announce_projects(&self.projects.lock().await);
            }
            return (None, Vec::new(), false);
        };
        let (before, look_up) = {
            let mut git = self.lock_git();
            let read = git.get(path).filter(|read| read.status.branch == status.branch);
            status.pull_request = read
                .and_then(|read| read.status.pull_request.clone().filter(|found| read.head == head || found.is_open()));
            let look_up =
                read.is_none_or(|read| read.head != head || read.pull_request_read.elapsed() >= PULL_REQUEST_FRESH);
            let (looked_up_at, pull_request_read) =
                read.map_or((String::new(), Instant::now()), |read| (read.head.clone(), read.pull_request_read));
            let read = GitRead { status: status.clone(), head: looked_up_at, pull_request_read };
            (git.insert(path.to_string(), read), look_up)
        };
        if let Some(found) = status.pull_request.as_ref().filter(|_| !look_up) {
            self.follow_pull_request_of(path, found).await;
        }
        if before.map(|before| before.status).as_ref() != Some(&status) {
            self.announce_projects(&self.projects.lock().await);
        }
        (Some(status), files, look_up)
    }

    fn lock_git(&self) -> std::sync::MutexGuard<'_, HashMap<String, GitRead>> {
        self.git.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Who writes for the run and what its thread is about. Without a thread, the first agent
    /// that is installed writes.
    async fn writer_of(&self, thread_id: Option<&str>) -> anyhow::Result<(Writer, drafts::Thread)> {
        let thread = match thread_id {
            Some(thread_id) => self.thread(thread_id).await,
            None => None,
        };
        let Some(thread) = thread else {
            self.ensure_writer()?;
            return Ok((self.writer(&self.default_account(self.installed_writer())), drafts::Thread::default()));
        };
        let items = self.store.items_since(&thread.id, 0).unwrap_or_default();
        let said = items.iter().filter_map(|item| match &item.kind {
            ItemKind::User { text, .. } if !text.is_empty() => Some(format!("USER:\n{text}")),
            _ => None,
        });
        let messages = said.collect::<Vec<_>>().join("\n\n");
        Ok((self.writer(&self.account_of(&thread)), drafts::Thread { title: thread.title.clone(), messages }))
    }

    /// Makes the pull request the thread's own, or keeps what GitHub now says of it.
    async fn set_pull_request(&self, thread_id: Option<&str>, pull_request: PullRequest) {
        let Some(thread_id) = thread_id else { return };
        let Some(mut live) = self.live(thread_id).await else { return };
        let known = live.stored.thread.pull_request.as_ref();
        // A merged one stays merged: what says otherwise was looked up before it merged.
        let stale = known.is_some_and(|own| own.merged && own.url == pull_request.url && !pull_request.merged);
        if known == Some(&pull_request) || stale {
            return;
        }
        let first = live.stored.thread.pull_request.is_none();
        let was_open = live.stored.thread.pull_request.as_ref().is_some_and(PullRequest::is_open);
        let ended = was_open && !pull_request.is_open();
        // One its agent opened and merged before the thread was given it merged all the same, but
        // isn't taken for the thread's end: that agent may still be at work after it.
        let merged = (ended || first) && pull_request.merged;
        live.stored.thread.pull_request = Some(pull_request);
        let settings = self.pull_request_settings();
        let thread = &mut live.stored.thread;
        if ended {
            thread.watching = false;
            if settings.done_on_merge && thread.archived_at.is_none() && !thread.running && !thread.monitoring {
                thread.archived_at = Some(now());
                thread.snoozed_until = None;
            }
        }
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!("couldn't save the thread's pull request: {error:#}");
        }
        self.announce(&live.stored.thread);
        let project_id = live.stored.thread.project_id.clone();
        drop(live);
        if merged {
            self.merged_cleanups.notify_one();
        }
        if merged && settings.pull_default_branch {
            self.fetch_default_branch(&project_id).await;
        }
    }

    /// Fetches every project's folder and pulls its default branch, when the setting says so.
    pub fn pull_default_branches(self: &Arc<Self>) {
        if !self.pull_request_settings().pull_default_branch {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move {
            let projects: Vec<String> = hub.projects.lock().await.iter().map(|project| project.id.clone()).collect();
            for project_id in projects {
                hub.fetch_default_branch(&project_id).await;
            }
        });
    }

    async fn fetch_default_branch(&self, project_id: &str) {
        let Ok(path) = self.project_path(project_id).await else { return };
        if !git::in_repository(&path) {
            return;
        }
        if let Some(problem) = git::fetch(&path, &self.environment).await {
            tracing::warn!(path, "couldn't fetch to pull the default branch: {problem}");
            return;
        }
        self.pull_default_branch(project_id).await;
    }

    /// Fast-forwards the project's folder to its remote when the setting says so and it is on the
    /// default branch, behind, with no changes or commits of its own and no agent at work there.
    async fn pull_default_branch(&self, project_id: &str) {
        if !self.pull_request_settings().pull_default_branch {
            return;
        }
        let Ok(path) = self.project_path(project_id).await else { return };
        let Some((status, _, _)) = git::status(&path, &self.environment).await else { return };
        let behind = status.default && status.upstream && status.behind > 0;
        if !behind || status.ahead > 0 || status.changed > 0 || self.refuse_while_working(&path).await.is_err() {
            return;
        }
        if let Err(error) = git::fast_forward(&path, &self.environment).await {
            tracing::warn!(path, "couldn't pull the default branch: {error:#}");
            return;
        }
        Box::pin(self.read_git(&path, false)).await;
    }

    /// Cleans up the worktrees of the archived threads whose pull requests merged, as the setting
    /// says, whenever one is archived or merges and when the setting changes. A thread archived
    /// again after it went on is cleaned up again.
    pub fn clean_up_merged_worktrees(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut retry = MERGED_CLEANUP_RETRY;
            loop {
                if hub.clean_merged_worktrees().await {
                    retry = MERGED_CLEANUP_RETRY;
                    hub.merged_cleanups.notified().await;
                    continue;
                }
                retry = tokio::select! {
                    () = tokio::time::sleep(retry) => (retry * 2).min(MERGED_CLEANUP_RETRY_AT_MOST),
                    () = hub.merged_cleanups.notified() => MERGED_CLEANUP_RETRY,
                };
            }
        });
    }

    /// Cleans the merged worktrees that are due, and says whether none is left to try again.
    async fn clean_merged_worktrees(&self) -> bool {
        let cleanup = self.pull_request_settings().clean_merged_worktrees;
        if cleanup == WorktreeCleanup::Off {
            return true;
        }
        self.look_up_pull_requests_of_archived().await;
        let due =
            self.each_thread(|live| merged_cleanup_due(live, cleanup).then(|| live.stored.thread.id.clone())).await;
        let mut settled = true;
        // A fork works in the worktree of the thread it was forked from, which is due once both are.
        let used = |live: &mut Live| {
            let thread = &live.stored.thread;
            (live.stored.worktree.is_some() && thread.archived_at.is_none()).then(|| thread.cwd.clone())
        };
        let used: HashSet<String> = self.each_thread(used).await.into_iter().collect();
        for thread_id in due {
            // It may have been brought back meanwhile.
            let Some(live) = self.live(&thread_id).await else { continue };
            if !merged_cleanup_due(&live, cleanup) || used.contains(&live.stored.thread.cwd) {
                continue;
            }
            let (path, project_id) = (live.stored.thread.cwd.clone(), live.stored.thread.project_id.clone());
            drop(live);
            match cleanup {
                WorktreeCleanup::BuildFiles => self.clear_build_files(&path).await,
                WorktreeCleanup::Delete => settled &= self.remove_merged_worktree(&path, &project_id).await,
                WorktreeCleanup::Off => {}
            }
        }
        settled
    }

    /// Asks GitHub for the branch's pull request in the worktree of each archived thread that has
    /// none, once each time it is archived: one its agent opened itself, as with `gh pr create`,
    /// after its folder was last read, which no read of that folder sees again. Following it, the
    /// thread is given it, and cleaned up as any other once it merged.
    async fn look_up_pull_requests_of_archived(&self) {
        let unknown = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                let worktree =
                    live.stored.worktree.as_ref().filter(|_| thread.pull_request.is_none() && !thread.running)?;
                let archived_at = thread.archived_at?;
                Some((thread.id.clone(), archived_at.to_bits(), thread.cwd.clone(), worktree.last_branch().to_string()))
            })
            .await;
        for (thread_id, archived_at, path, last_branch) in unknown {
            let looked_up = self.lock_pull_requests_looked_up().insert(thread_id, archived_at);
            if looked_up == Some(archived_at) || !Path::new(&path).is_dir() {
                continue;
            }
            let Some((status, _, _)) = git::status(&path, &self.environment).await else { continue };
            let detached_from = status.branch.is_none().then_some(last_branch);
            let pushed = status.upstream || status.ahead == 0;
            if !status.pull_requests
                || status.default
                || (detached_from.is_none() && (status.branch.is_none() || !pushed))
            {
                continue;
            }
            if let Some(found) = git::pull_request(&path, &self.environment, detached_from.as_deref()).await {
                self.follow_pull_request_of(&path, &found).await;
            }
        }
    }

    fn lock_pull_requests_looked_up(&self) -> std::sync::MutexGuard<'_, HashMap<String, u64>> {
        self.pull_requests_looked_up.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Deletes the build output and installed dependencies in the worktree of a thread whose pull
    /// request merged. Its next turn runs the setup script again.
    async fn clear_build_files(&self, path: &str) {
        let cleared = match git::clear_build_files(path, &self.environment).await {
            Ok(cleared) => cleared,
            Err(error) => return tracing::warn!(path, "couldn't clear the merged worktree's build files: {error:#}"),
        };
        if cleared == 0 {
            return;
        }
        self.change_worktree(path, |worktree| worktree.setup_due = true).await;
    }

    /// Changes what is kept of the worktree at `path` in each thread that works in it.
    async fn change_worktree(&self, path: &str, change: impl Fn(&mut StoredWorktree)) {
        let saved = self.each_thread(|live| {
            let worktree = live.stored.worktree.as_mut().filter(|_| live.stored.thread.cwd == path)?;
            change(worktree);
            Some(self.store.save_thread(&live.stored))
        });
        for error in saved.await.into_iter().filter_map(Result::err) {
            tracing::error!(path, "couldn't save a thread: {error:#}");
        }
    }

    /// Removes the worktree of a thread whose pull request merged, when all it has is pushed and
    /// committed: on a detached HEAD, when a remote branch holds it. The agents resting there let
    /// go of it first, as Windows moves no folder a process works in. The thread's next turn makes
    /// it again. Says whether that is settled: false when it may go another time.
    async fn remove_merged_worktree(&self, path: &str, project_id: &str) -> bool {
        match self.holds_work(path).await {
            Some(false) => {}
            Some(true) => return true,
            None => return false,
        }
        let Ok(repository) = self.project_path(project_id).await else { return true };
        // An agent at work there, as a side chat can be, may still write what isn't committed.
        let Some(there) = self.idle_in(path).await else { return false };
        for thread_id in there {
            self.let_go_of_folder(&thread_id).await;
        }
        // What an agent wrote on its way out, or one that started meanwhile.
        match self.holds_work(path).await {
            Some(false) => {}
            Some(true) => return true,
            None => return false,
        }
        if self.idle_in(path).await.is_none() {
            return false;
        }
        // Moved first, which git refuses for a worktree it keeps or with submodules, and Windows
        // whole while a program holds a file in it, where removing would leave half of it.
        let going = format!("{path}.removed-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let Some(record) = git::worktree_record(Path::new(path)) else {
            tracing::warn!(path, "couldn't tell where git keeps the merged worktree");
            return false;
        };
        if let Err(error) = git::move_worktree(&repository, &self.environment, path, &going).await {
            tracing::warn!(path, "couldn't take the merged worktree away: {error:#}");
            // Git renames it before it rewrites what links it to the repository, which can fail.
            if Path::new(&going).exists() && !Path::new(path).exists() {
                if let Err(error) = platform::rename(Path::new(&going), Path::new(path)).await {
                    tracing::warn!(going, "couldn't put the merged worktree back: {error:#}");
                    return false;
                }
                git::repair_worktree(&repository, &self.environment, path).await;
            }
            return git::stays_put(Path::new(path));
        }
        // Git's own last look, which refuses what isn't committed, an agent's that started meanwhile too.
        if let Err(error) = git::remove_worktree(&repository, &self.environment, &going).await {
            tracing::warn!(path, "couldn't remove the merged worktree: {error:#}");
            if git::keeps(&record) {
                // Windows refuses it too while a program holds a file in it, for a moment.
                for tried in 1..=MOVE_BACK_TRIES {
                    // Git would move it into what is there now.
                    if Path::new(path).exists() {
                        tracing::warn!(going, "something took the merged worktree's place: it stays aside");
                        break;
                    }
                    let Err(error) = git::move_worktree(&repository, &self.environment, &going, path).await else {
                        return false;
                    };
                    if tried == MOVE_BACK_TRIES {
                        tracing::warn!(going, "couldn't put the merged worktree back: {error:#}");
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100 << tried)).await;
                }
                return false;
            }
            // Git found nothing to keep and forgot it, but couldn't delete all of it.
            if let Err(error) = platform::remove_tree(Path::new(&going)).await {
                tracing::warn!(going, "couldn't delete what's left of the merged worktree: {error:#}");
            }
            git::prune_worktrees(&repository, &self.environment).await;
        }
        self.lock_git().remove(path);
        self.announce_projects(&self.projects.lock().await);
        true
    }

    /// The threads in the folder at `path`, while no agent works in it.
    async fn idle_in(&self, path: &str) -> Option<Vec<String>> {
        let there = self
            .each_thread(|live| (live.stored.thread.cwd == path).then(|| (live.stored.thread.id.clone(), live.works())))
            .await;
        let idle = there.iter().all(|(_, works)| !works);
        idle.then(|| there.into_iter().map(|(thread_id, _)| thread_id).collect())
    }

    /// Whether the worktree at `path` holds what isn't committed or pushed. `None` when git can't say.
    async fn holds_work(&self, path: &str) -> Option<bool> {
        let Some((status, _, _)) = git::status(path, &self.environment).await else {
            tracing::warn!(path, "couldn't read the merged worktree's status");
            return None;
        };
        let pushed = status.upstream || status.branch.is_none();
        Some(status.changed > 0 || !pushed || status.ahead > 0)
    }

    /// Keeps the branch each thread's worktree at `path` is on as the one it was last seen on.
    async fn follow_worktree_branches(&self, path: &str, branch: &str) {
        let behind: Vec<String> = self
            .lock_worktrees()
            .iter()
            .filter(|(_, own)| own.path == path && own.last_branch != branch)
            .map(|(thread_id, _)| thread_id.clone())
            .collect();
        for thread_id in behind {
            if let Some(mut live) = self.live(&thread_id).await {
                self.follow_worktree_branch(&mut live);
            }
        }
    }

    /// Keeps the branch the thread's worktree is on as the one it was last seen on, which its
    /// agent may have renamed or switched to. A detached HEAD leaves it as it was.
    fn follow_worktree_branch(&self, live: &mut Live) {
        let (thread_id, cwd) = (live.stored.thread.id.clone(), live.stored.thread.cwd.clone());
        let Some(worktree) = live.stored.worktree.as_mut() else { return };
        let Some(branch) = git::checked_out_branch(&cwd) else { return };
        if worktree.last_branch() == branch {
            return;
        }
        worktree.last_branch = Some(branch.clone());
        if let Some(own) = self.lock_worktrees().get_mut(&thread_id) {
            own.last_branch = branch;
        }
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!(thread_id, "couldn't save a thread: {error:#}");
        }
    }

    /// The branch the thread's worktree at `path` was last seen on.
    fn last_branch_at(&self, path: &str) -> Option<String> {
        self.lock_worktrees().values().find(|own| own.path == path).map(|own| own.last_branch.clone())
    }

    /// Follows what a shell command of the agent's did to its worktree's branch and to pull
    /// requests, which GitHub sends no word of.
    fn after_command(self: &Arc<Self>, live: &mut Live, tool_id: &str) {
        let Some(call) = live.tool_call(tool_id).filter(|call| motile_protocol::wire::is_shell_tool(&call.name)) else {
            return;
        };
        self.follow_worktree_branch(live);
        let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
        let output = call.output.as_deref().unwrap_or_default();
        let commands = pull_request_commands::read(input["command"].as_str().unwrap_or_default(), output);
        if !commands.any() {
            return;
        }
        live.ended_pull_request |= commands.ended;
        tokio::spawn(self.clone().follow_pull_request_commands(live.stored.thread.id.clone(), commands));
    }

    /// Gives the thread the pull request its agent opened, and reads again the one it merged,
    /// closed or reopened.
    async fn follow_pull_request_commands(self: Arc<Self>, thread_id: String, commands: PullRequestCommands) {
        let Some(thread) = self.thread(&thread_id).await else { return };
        let (folder, environment) = (thread.cwd.as_str(), &self.environment);
        for opened in &commands.opened {
            let found = git::pull_request_numbered(folder, environment, opened.number).await;
            if let Some(found) = found.filter(|found| same_link(&found.url, &opened.url)) {
                self.give_pull_request(&thread_id, found).await;
            }
        }
        let elsewhere =
            commands.head.as_deref().filter(|head| git::checked_out_branch(folder).as_deref() != Some(*head));
        if let Some(head) = elsewhere
            && let Some(found) = git::pull_request(folder, environment, Some(head)).await
        {
            self.give_pull_request(&thread_id, found).await;
        }
        if commands.ended
            && let Some(own) = &thread.pull_request
            && let Some(found) = git::pull_request_numbered(folder, environment, own.number).await
        {
            self.set_pull_request(Some(&thread_id), found).await;
        }
        let (status, _) = self.read_git(folder, true).await;
        if commands.creates
            && let Some(found) = status.and_then(|status| status.pull_request)
        {
            self.give_pull_request(&thread_id, found).await;
        }
    }

    /// Makes the pull request the thread's own, unless it has another that is open.
    async fn give_pull_request(&self, thread_id: &str, found: PullRequest) {
        let Some(thread) = self.thread(thread_id).await else { return };
        if thread.pull_request.as_ref().is_some_and(|own| own.number != found.number && own.is_open()) {
            return;
        }
        self.set_pull_request(Some(thread_id), found).await;
    }

    /// Keeps what GitHub now says of a pull request on the threads in that folder that opened it.
    async fn keep_pull_request_of(&self, folder: &str, found: &PullRequest) {
        self.set_pull_request_where(folder, found, false, |own, _| own.number == found.number).await;
    }

    /// The branch's pull request: kept on the threads in that folder that opened it, given to those
    /// still at work whose own is merged or closed, which went on in the branch, and to the thread
    /// whose worktree the folder is while it has none, as its agent opened it itself.
    async fn follow_pull_request_of(&self, folder: &str, found: &PullRequest) {
        let follows = |own: &PullRequest, thread: &Thread| {
            own.number == found.number || (!own.is_open() && thread.archived_at.is_none())
        };
        self.set_pull_request_where(folder, found, true, follows).await;
    }

    /// Gives the pull request to the threads in the folder whose own is `wanted`. With `to_owner`
    /// the thread that made the folder as its worktree takes it too while it has none. Other
    /// threads at work there without one, such as those its agent started to review its work,
    /// didn't make the branch, so they don't.
    async fn set_pull_request_where(
        &self,
        folder: &str,
        found: &PullRequest,
        to_owner: bool,
        wanted: impl Fn(&PullRequest, &Thread) -> bool,
    ) {
        let owners: HashSet<String> = match to_owner {
            true => {
                self.lock_worktrees().iter().filter(|(_, own)| own.path == folder).map(|(id, _)| id.clone()).collect()
            }
            false => HashSet::new(),
        };
        let chosen = |thread: &Thread| {
            if thread.cwd != folder {
                return false;
            }
            match &thread.pull_request {
                Some(own) => wanted(own, thread),
                None => owners.contains(&thread.id),
            }
        };
        // Picked from what was announced, as this runs with every read of the folder and a busy
        // thread would hold it up, then made sure of under each one's lock.
        let picked: Vec<String> = self
            .lock_threads()
            .values()
            .filter_map(|slot| {
                let thread = slot.announced();
                chosen(&thread).then(|| thread.id.clone())
            })
            .collect();
        for thread_id in picked {
            if self.thread(&thread_id).await.is_some_and(|thread| chosen(&thread)) {
                self.set_pull_request(Some(&thread_id), found.clone()).await;
            }
        }
    }

    /// Asks GitHub every `every` what became of the threads' pull requests: those of the threads
    /// that aren't done unless merged, and those of the done ones while open. While no client is
    /// connected to show them, every `PULL_REQUEST_FRESH_ALONE`.
    pub fn keep_pull_requests_current(self: &Arc<Self>, every: Duration) {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut read = Instant::now();
            loop {
                tokio::time::sleep(every).await;
                if !hub.any_client() && read.elapsed() < PULL_REQUEST_FRESH_ALONE {
                    continue;
                }
                read = Instant::now();
                hub.refresh_pull_requests().await;
            }
        });
    }

    async fn refresh_pull_requests(&self) {
        let followed: Vec<(String, String, u64)> = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                let pull_request = thread.pull_request.as_ref().filter(|found| match thread.archived_at {
                    Some(_) => found.is_open(),
                    None => !found.merged,
                })?;
                Some((thread.id.clone(), thread.project_id.clone(), pull_request.number))
            })
            .await;
        let mut asked: HashMap<(String, u64), Option<PullRequest>> = HashMap::new();
        for (thread_id, project_id, number) in followed {
            let Ok(folder) = self.project_path(&project_id).await else { continue };
            let key = (folder, number);
            if !asked.contains_key(&key) {
                let found = git::pull_request_numbered(&key.0, &self.environment, number).await;
                asked.insert(key.clone(), found);
            }
            let Some(found) = asked.get(&key).cloned().flatten() else { continue };
            self.set_pull_request(Some(&thread_id), found).await;
        }
    }

    /// Carries the action out in the project's folder, or in the worktree of the run's thread,
    /// telling `started` each stage as it starts, and answers with what it did.
    pub async fn git_run(&self, project_id: &str, run: GitRun, started: impl Fn(GitStage)) -> anyhow::Result<Message> {
        let path = self.git_folder(project_id, run.thread_id.as_deref()).await?;
        let done = self.git_stages(project_id, &path, &run, started).await;
        self.set_git_stage(run.thread_id.as_deref(), None).await;
        self.read_git(&path, true).await;
        done
    }

    async fn git_stages(
        &self,
        project_id: &str,
        path: &str,
        run: &GitRun,
        started: impl Fn(GitStage),
    ) -> anyhow::Result<Message> {
        let environment = &self.environment;
        let started = async |stage| {
            self.set_git_stage(run.thread_id.as_deref(), Some(stage)).await;
            started(stage);
        };
        let done = |title: String, description: Option<String>, url: Option<String>, next: Option<GitAction>| {
            Ok(Message::GitDone { title, description: description.filter(|text| !text.is_empty()), url, next })
        };
        if run.action == GitAction::Pull {
            started(GitStage::Pull).await;
            let before = git::head(path, environment).await.ok();
            git::pull(path, environment).await?;
            let pulled = git::head(path, environment).await.ok() != before;
            return done(if pulled { "Pulled" } else { "Already up to date" }.to_string(), None, None, None);
        }

        let read = git::status(path, environment).await.context("This folder isn't a git repository.")?;
        let status = read.0;
        let commits = matches!(run.action, GitAction::Commit | GitAction::CommitPush | GitAction::CommitPushPr);
        let opens = matches!(run.action, GitAction::CreatePr | GitAction::CommitPushPr);
        let pushes = run.action != GitAction::Commit;
        if pushes && status.branch.is_none() {
            bail!("Check out a branch before pushing.");
        }
        let (writer, thread) = self.writer_of(run.thread_id.as_deref()).await?;
        let message = run.message.as_deref().map(str::trim).filter(|message| !message.is_empty());

        let committed = commits && status.changed > 0;
        if committed {
            let draft = match (message, run.new_branch) {
                (Some(_), false) => None,
                _ => {
                    started(GitStage::Message).await;
                    let naming = self.branch_instructions().text;
                    let draft = drafts::commit_message(path, environment, &writer, &thread, &run.paths, &naming).await;
                    self.keep_written(&writer, Purpose::Commit, project_id, run.thread_id.as_deref());
                    Some(draft?)
                }
            };
            if run.new_branch {
                let suggested = draft.as_ref().and_then(|draft| draft.branch.clone());
                self.branch_off(path, suggested).await?;
            }
            started(GitStage::Commit).await;
            let message = message.map(str::to_string).or(draft.map(|draft| draft.message())).unwrap_or_default();
            git::commit(path, environment, &message, &run.paths).await?;
        } else if run.action == GitAction::Commit {
            bail!("There is nothing to commit.");
        } else if run.new_branch {
            let subject = git::head(path, environment).await?.1;
            self.branch_off(path, drafts::branch_name(&subject)).await?;
        }

        let (commit, subject) = git::head(path, environment).await?;
        let mut pushed = None;
        let status = git::status(path, environment).await.map(|read| read.0).unwrap_or(status);
        if pushes && (!status.upstream || status.ahead > 0) {
            started(GitStage::Push).await;
            git::push(path, environment).await?;
            pushed = git::upstream(path, environment).await;
        }
        if opens {
            if let Some(open) = git::pull_request(path, environment, None).await.filter(PullRequest::is_open) {
                self.set_pull_request(run.thread_id.as_deref(), open.clone()).await;
                return done(format!("PR #{} is already open", open.number), Some(open.title), Some(open.url), None);
            }
            started(GitStage::PullRequestText).await;
            let worktree_base = self.worktree_base(run.thread_id.as_deref()).await;
            let base = git::pull_request_base(path, environment, worktree_base.as_deref()).await;
            let base = base.context("Git doesn't know which branch the pull request goes into.")?;
            let draft = drafts::pull_request(path, environment, &base, &writer, &thread).await;
            self.keep_written(&writer, Purpose::PullRequest, project_id, run.thread_id.as_deref());
            let (title, body) = draft?;
            started(GitStage::PullRequest).await;
            let url = git::open_pull_request(path, environment, &base, &title, &body).await?;
            let number = url.rsplit('/').next().unwrap_or_default();
            let opened = match (git::pull_request(path, environment, None).await, number.parse()) {
                (Some(opened), _) => Some(opened),
                (None, Ok(number)) => {
                    let (title, url) = (title.clone(), url.clone());
                    Some(PullRequest { number, title, url, draft: false, merged: false, closed: false })
                }
                (None, Err(_)) => None,
            };
            if let Some(opened) = opened {
                self.set_pull_request(run.thread_id.as_deref(), opened).await;
            }
            return done(format!("Created PR #{number}"), Some(title), Some(url), None);
        }
        if let Some(upstream) = pushed {
            let opened = self
                .lock_git()
                .get(path)
                .and_then(|read| read.status.pull_request.as_ref().map(PullRequest::is_open))
                .unwrap_or(false);
            let next = (!status.default && status.pull_requests && !opened).then_some(GitAction::CreatePr);
            return done(format!("Pushed {commit} to {upstream}"), Some(subject), None, next);
        }
        if committed {
            return done(format!("Committed {commit}"), Some(subject), None, status.remote.then_some(GitAction::Push));
        }
        done("Already up to date".to_string(), None, None, None)
    }

    /// The branch the thread's worktree was made from, when it works in one.
    async fn worktree_base(&self, thread_id: Option<&str>) -> Option<String> {
        let live = self.live(thread_id?).await?;
        live.stored.worktree.as_ref().map(|own| own.base.clone())
    }

    async fn set_git_stage(&self, thread_id: Option<&str>, stage: Option<GitStage>) {
        let Some(thread_id) = thread_id else { return };
        let Some(mut live) = self.live(thread_id).await else { return };
        if live.stored.thread.git_stage == stage {
            return;
        }
        live.stored.thread.git_stage = stage;
        self.announce(&live.stored.thread);
    }

    /// Makes a branch for the work from what is checked out and switches to it.
    async fn branch_off(&self, path: &str, suggested: Option<String>) -> anyhow::Result<()> {
        self.refuse_while_working(path).await?;
        let name = suggested.unwrap_or_else(|| "feature".to_string());
        let name = self.new_branch_name(path, &name).await;
        git::switch(path, &self.environment, &name, true).await
    }

    fn is_no_project(&self, project: &StoredProject) -> bool {
        Path::new(&project.path) == self.no_project_folder
    }

    /// Whether git finds a repository for the folder, which `stop_git_above` keeps it from looking
    /// for above the server's own folder.
    fn in_repository(&self, folder: &str) -> bool {
        let data_folder = self.no_project_folder.parent();
        let mut below = Path::new(folder).ancestors().take_while(|above| Some(*above) != data_folder);
        below.any(|above| above.join(".git").exists())
    }

    /// Makes the folder a thread without a project works in: named after the day and its first
    /// words, so that it can be found among the others.
    fn make_no_project_folder(&self, thread_id: &str, text: &str, created_at: f64) -> anyhow::Result<String> {
        let root = &self.no_project_folder;
        let folder = claim_no_project_folder(root, thread_id, text, created_at)
            .with_context(|| format!("A folder in {} can't be made.", root.display()))?;
        Ok(folder.to_string_lossy().into_owned())
    }

    /// Makes the folder of a thread without a project again when it was deleted, so that its next
    /// turn starts in it, empty.
    fn make_missing_no_project_folder(&self, cwd: &str) {
        let folder = Path::new(cwd);
        if folder.parent() != Some(self.no_project_folder.as_path()) || folder.is_dir() {
            return;
        }
        tracing::warn!(folder = cwd, "a thread's folder without a project was gone; making it again");
        if let Err(error) = std::fs::create_dir_all(folder) {
            tracing::warn!(folder = cwd, "couldn't make a thread's folder again: {error}");
        }
    }

    async fn project_path(&self, project_id: &str) -> anyhow::Result<String> {
        let projects = self.projects.lock().await;
        let project = projects.iter().find(|project| project.id == project_id);
        Ok(project.context("That project is no longer on your server.")?.path.clone())
    }

    /// "No project" has none: the images in its folder belong to its threads' work.
    async fn find_icon(&self, project_path: &str) -> Option<String> {
        if Path::new(project_path) == self.no_project_folder {
            return None;
        }
        icons::find(project_path, &self.environment).await
    }

    /// Looks for the project's icon in its folder again, without holding up the caller.
    pub fn refresh_icon_soon(self: &Arc<Self>, project_id: &str) {
        let (hub, project_id) = (self.clone(), project_id.to_string());
        tokio::spawn(async move {
            if hub.refresh_icon(&project_id).await {
                hub.announce_projects(&hub.projects.lock().await);
            }
        });
    }

    /// Looks for the project's icon in its folder again, unless the user picked one that is still
    /// there. Says whether it changed.
    async fn refresh_icon(&self, project_id: &str) -> bool {
        let projects = self.projects.lock().await;
        let Some(project) = projects.iter().find(|project| project.id == project_id) else { return false };
        let (path, icon, chosen) = (project.path.clone(), project.icon.clone(), project.icon_chosen);
        drop(projects);
        if chosen && icon.as_deref().and_then(icons::version).is_some() {
            return false;
        }
        let found = self.find_icon(&path).await;
        if !chosen && found == icon {
            return false;
        }
        let mut projects = self.projects.lock().await;
        let Some(project) = projects.iter_mut().find(|project| project.id == project_id) else { return false };
        if project.icon != icon || project.icon_chosen != chosen {
            return false;
        }
        project.icon = found;
        project.icon_chosen = false;
        if let Err(error) = self.store.save_project_icon(project) {
            tracing::error!(project_id, "couldn't save a project's icon: {error:#}");
        }
        true
    }

    fn announce_projects(&self, stored: &[StoredProject]) {
        let _ = self.list_updates.send(Message::Projects { projects: self.projects_of(stored) });
    }

    fn projects_of(&self, stored: &[StoredProject]) -> Vec<Project> {
        // Copied out, so that the files below are read without holding up whoever reads git.
        let git: HashMap<String, GitStatus> =
            self.lock_git().iter().map(|(path, read)| (path.clone(), read.status.clone())).collect();
        let status = |path: &str| git.get(path).cloned();
        let worktrees: Vec<ThreadWorktree> = self.lock_worktrees().values().cloned().collect();
        let worktrees_of = |project_id: &str| {
            let own = worktrees.iter().filter(|own| own.project_id == project_id);
            let mut list: Vec<Worktree> = own
                .map(|own| Worktree {
                    path: own.path.clone(),
                    branch: status(&own.path).and_then(|git| git.branch).or_else(|| Some(own.last_branch.clone())),
                    git: status(&own.path),
                })
                .collect();
            list.sort_by(|a, b| a.path.cmp(&b.path));
            list.dedup_by(|a, b| a.path == b.path);
            list
        };
        let project = |stored: &StoredProject| Project {
            id: stored.id.clone(),
            path: stored.path.clone(),
            name: match self.is_no_project(stored) {
                true => NO_PROJECT.to_string(),
                false => file_name(&stored.path).to_string(),
            },
            branch: git::current_branch(&stored.path),
            git: status(&stored.path),
            icon: stored.icon.as_deref().and_then(icons::version),
            worktrees: worktrees_of(&stored.id),
            setup: stored.setup.clone(),
            no_project: self.is_no_project(stored),
            origin: git::origin_of(&stored.path),
            created_at: stored.created_at,
            voice_words: stored.voice_words.clone(),
        };
        stored.iter().map(project).collect()
    }

    fn lock_worktrees(&self) -> std::sync::MutexGuard<'_, HashMap<String, ThreadWorktree>> {
        self.worktrees.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Makes the thread's worktree when it isn't there, or sets it up again, which takes a while,
    /// keeps the folder as the turn finds it, and starts the agent.
    async fn prepare_and_start(
        self: Arc<Self>,
        thread_id: String,
        folder: String,
        prompt: Prompt,
        preparation: Preparation,
        reading_changes: Option<watch::Receiver<()>>,
    ) {
        if let Some(mut reading) = reading_changes {
            let _ = reading.changed().await;
        }
        let made = match preparation {
            Preparation::MakeWorktree => self.make_worktree(&thread_id, &prompt.whole()).await,
            Preparation::SetUpAgain => self.set_up_again(&thread_id, &folder).await,
            Preparation::Snapshot => Ok(()),
        };
        if made.is_ok() {
            self.snapshot(&thread_id, &folder).await;
        }
        let Some(mut live) = self.live(&thread_id).await else { return };
        let live = &mut *live;
        live.preparing = None;
        let started = match made {
            Ok(()) => self.start_agent(live, prompt, false).and_then(|()| self.steer_waiting(live)),
            Err(error) => self.end_without_agent(live, Some(error_text(&error))),
        };
        if let Err(error) = started {
            tracing::error!(thread_id, "couldn't start a turn: {error:#}");
        }
    }

    /// Keeps the thread's folder as it is now, when it is in a repository: the snapshot, and the
    /// one before it.
    async fn snapshot(&self, thread_id: &str, folder: &str) -> Option<(String, Option<String>)> {
        if !git::in_repository(folder) {
            return None;
        }
        let in_order = self.slot(thread_id).map(|slot| slot.snapshotting);
        let _in_order = match in_order {
            Some(snapshotting) => Some(snapshotting.lock_owned().await),
            None => None,
        };
        let _few_at_once = self.snapshots.acquire().await.ok()?;
        match git::snapshot(folder, &self.environment, thread_id).await {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                tracing::warn!(thread_id, "couldn't keep a folder as it is: {error:#}");
                None
            }
        }
    }

    /// Has what the turn that just ended changed read, away from the thread's updates.
    fn read_changes(self: &Arc<Self>, live: &mut Live) {
        let Some(item_id) = live.ended.take() else { return };
        let thread = &live.stored.thread;
        if thread.side_chat_of().is_some() {
            return;
        }
        let (read, reading) = watch::channel(());
        let recorded = self.clone().record_changes(thread.id.clone(), thread.cwd.clone(), item_id);
        tokio::spawn(async move {
            recorded.await;
            drop(read);
        });
        live.reading_changes = Some(reading);
    }

    /// Adds what a turn changed in the thread's folder to the item that ended it.
    async fn record_changes(self: Arc<Self>, thread_id: String, folder: String, item_id: String) {
        let Some((snapshot, Some(before))) = self.snapshot(&thread_id, &folder).await else { return };
        if snapshot == before {
            return;
        }
        let files = match git::changed_between(&folder, &self.environment, &before, &snapshot).await {
            Ok(files) => files,
            Err(error) => return tracing::warn!(thread_id, "couldn't read a turn's changes: {error:#}"),
        };
        let Some(mut live) = self.live(&thread_id).await else { return };
        if let Err(error) = live.set_changes(&self.store, &item_id, TurnChanges { snapshot, files }) {
            tracing::error!(thread_id, "couldn't save a turn's changes: {error:#}");
        }
    }

    /// Makes the worktree on its branch, has the writer name a branch that is new, and runs the
    /// project's setup script there.
    async fn make_worktree(self: &Arc<Self>, thread_id: &str, message: &str) -> anyhow::Result<()> {
        let (project_id, path, worktree) = {
            let live = self.live_or(thread_id, "That thread no longer exists.").await?;
            let stored = &live.stored;
            let worktree = stored.worktree.clone().context("That thread has no worktree.")?;
            (stored.thread.project_id.clone(), stored.thread.cwd.clone(), worktree)
        };
        let (repository, setup) = {
            let projects = self.projects.lock().await;
            let project = projects.iter().find(|project| project.id == project_id);
            let project = project.context("That project is no longer on your server.")?;
            (project.path.clone(), project.setup.clone())
        };
        if let Some(parent) = Path::new(&path).parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("{} can't be made.", parent.display()))?;
        }
        let start = git::start(&repository, &self.environment, &worktree.base, true).await;
        if let Some(problem) = &start.problem {
            self.show_failed_fetch(thread_id, &repository, &worktree.base, problem).await;
        }
        git::add_worktree(&repository, &self.environment, &path, &worktree.branch, &worktree.base, &start).await?;
        if !Path::new(&path).is_dir() {
            bail!("Git didn't make the worktree at {path}.");
        }
        self.announce_projects(&self.projects.lock().await);
        let (hub, folder) = (self.clone(), path.clone());
        tokio::spawn(async move { hub.read_git(&folder, false).await });
        if worktree.branch == temporary_branch(&path) {
            tokio::spawn(self.clone().name_branch(thread_id.to_string(), message.to_string()));
        }
        if let Some(script) = setup {
            self.run_setup(thread_id, &repository, &path, &script).await;
        }
        Ok(())
    }

    /// Runs the project's setup script again in the worktree whose build files were cleared.
    async fn set_up_again(&self, thread_id: &str, worktree: &str) -> anyhow::Result<()> {
        let project_id =
            self.live_or(thread_id, "That thread no longer exists.").await?.stored.thread.project_id.clone();
        let (repository, setup) = {
            let projects = self.projects.lock().await;
            let project = projects.iter().find(|project| project.id == project_id);
            let project = project.context("That project is no longer on your server.")?;
            (project.path.clone(), project.setup.clone())
        };
        if let Some(script) = setup {
            self.run_setup(thread_id, &repository, worktree, &script).await;
        }
        let mut live = self.live_or(thread_id, "That thread no longer exists.").await?;
        if let Some(own) = live.stored.worktree.as_mut() {
            own.setup_due = false;
        }
        self.store.save_thread(&live.stored)?;
        Ok(())
    }

    /// Runs the project's setup script in the new worktree, as a tool call of the turn. The agent
    /// starts after it, also when it failed.
    async fn run_setup(&self, thread_id: &str, repository: &str, worktree: &str, script: &str) {
        let mut call = new_tool_call(new_id(), "Bash".to_string());
        call.input = serde_json::json!({ "command": script }).to_string();
        self.show_setup(thread_id, &call).await;
        let mut command = match platform::shell_script(script) {
            Ok(command) => command,
            Err(error) => {
                call.output = Some(format!("The setup script couldn't be started: {error}"));
                call.status = ToolStatus::Failed;
                return self.show_setup(thread_id, &call).await;
            }
        };
        command
            .current_dir(worktree)
            .env_clear()
            .envs(&self.environment.variables)
            .env("MOTILE_PROJECT", repository)
            .env("MOTILE_WORKTREE", worktree)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let (succeeded, said) = match tokio::time::timeout(SETUP_TIMEOUT, command.output()).await {
            Ok(Ok(output)) => {
                let said = [output.stdout, output.stderr].concat();
                (output.status.success(), String::from_utf8_lossy(&said).into_owned())
            }
            Ok(Err(error)) => (false, format!("The setup script couldn't be started: {error}")),
            Err(_) => (false, "The setup script took too long and was stopped.".to_string()),
        };
        call.output = Some(tail(said.trim(), SETUP_OUTPUT_CHARS).to_string());
        call.status = if succeeded { ToolStatus::Succeeded } else { ToolStatus::Failed };
        self.show_setup(thread_id, &call).await;
    }

    /// Says in the thread that the remote couldn't be asked for the base, so the worktree starts
    /// from what your server fetched last.
    async fn show_failed_fetch(&self, thread_id: &str, repository: &str, base: &str, problem: &str) {
        let remote = git::remote(repository, &self.environment).await.unwrap_or_default();
        let mut call = new_tool_call(new_id(), "Bash".to_string());
        call.input = serde_json::json!({ "command": format!("git fetch {remote} {base}") }).to_string();
        call.output = Some(problem.to_string());
        call.status = ToolStatus::Failed;
        self.show_setup(thread_id, &call).await;
    }

    async fn show_setup(&self, thread_id: &str, call: &ToolCall) {
        let Some(mut live) = self.live(thread_id).await else { return };
        if let Err(error) = live.upsert(&self.store, call.id.clone(), ItemKind::Tool { call: call.clone() }) {
            tracing::error!(thread_id, "couldn't save a thread update: {error:#}");
        }
    }

    /// Renames the branch made for the thread's worktree to what the writer calls the work.
    async fn name_branch(self: Arc<Self>, thread_id: String, message: String) {
        let Some(account) = self.account_of_thread(&thread_id).await else { return };
        let instructions = self.branch_instructions().text;
        let writer = self.writer(&account);
        let name = drafts::branch_for(&writer, &instructions, &message).await;
        self.keep_written_in(&thread_id, &writer, Purpose::Branch).await;
        let name = match name {
            Ok(name) => name,
            Err(error) => return tracing::warn!(thread_id, "couldn't name a branch: {error:#}"),
        };
        let Some(live) = self.live(&thread_id).await else { return };
        let Some(worktree) = live.stored.worktree.clone() else { return };
        let (path, project_id) = (live.stored.thread.cwd.clone(), live.stored.thread.project_id.clone());
        drop(live);
        // The agent may have checked out another branch by now.
        if git::current_branch(&path).as_deref() != Some(worktree.branch.as_str()) {
            return;
        }
        let Ok(repository) = self.project_path(&project_id).await else { return };
        let name = self.new_branch_name(&repository, &name).await;
        if let Err(error) = git::rename_branch(&repository, &self.environment, &worktree.branch, &name).await {
            return tracing::warn!(thread_id, "couldn't rename a branch: {error:#}");
        }
        for own in self.lock_worktrees().values_mut().filter(|own| own.path == path) {
            own.branch = name.clone();
            own.last_branch = name.clone();
        }
        let renamed = |kept: &mut StoredWorktree| {
            *kept = StoredWorktree { branch: name.clone(), last_branch: None, ..kept.clone() };
        };
        self.change_worktree(&path, renamed).await;
        self.read_git(&path, false).await;
        self.announce_projects(&self.projects.lock().await);
    }

    /// Takes the thread's worktree away with everything in it. Its branch stays.
    async fn discard_worktree(&self, live: &mut Live) {
        for ending in live.let_go_of_processes() {
            ending.wait().await;
        }
        let thread = &live.stored.thread;
        // Moved first, so nothing starts in a folder that is going.
        let going = format!("{}.removed", thread.cwd);
        self.terminals.close_all(&thread.id);
        if let Err(error) = platform::rename(Path::new(&thread.cwd), Path::new(&going)).await {
            return tracing::warn!("couldn't take {} away: {error}", thread.cwd);
        }
        let repository = self.project_path(&thread.project_id).await.ok();
        let environment = self.environment.clone();
        tokio::spawn(async move {
            let _ = platform::remove_tree(Path::new(&going)).await;
            if let Some(repository) = repository {
                git::prune_worktrees(&repository, &environment).await;
            }
        });
    }

    /// Ends a turn that has no agent's process: with what went wrong, or because the user
    /// stopped it. The messages that waited stay until they are sent, but for a group chat's
    /// member that failed, after which the next member answers.
    fn end_without_agent(self: &Arc<Self>, live: &mut Live, error: Option<String>) -> anyhow::Result<()> {
        let member_failed = error.is_some() && live.speaking().is_some();
        match error {
            Some(message) => {
                live.append(&self.store, ItemKind::Error { message, sign_in: None })?;
                live.keep_turn(&self.store, new_id(), TurnOutcome::Failed);
            }
            None => live.settle(&self.store, None, None, "", true)?,
        }
        // No agent ran, so nothing changed.
        live.ended = None;
        let thread = &mut live.stored.thread;
        let worked = at_work(thread);
        thread.running = false;
        thread.updated_at = now();
        thread.turn_ended_at = Some(now());
        finish(thread, worked);
        self.settle_bot_turn(live);
        self.answer_askers(live);
        live.activity = Activity::default();
        live.server_asks.clear();
        live.open.clear();
        if !member_failed {
            self.stop_answering(live);
            for queued in &mut live.queued {
                queued.held = true;
            }
        }
        live.save_queued(&self.store)?;
        self.store.save_thread(&live.stored)?;
        live.send_activity();
        self.announce(&live.stored.thread);
        if member_failed {
            self.go_on_in_group(live);
        }
        Ok(())
    }

    /// Ends the turn the usage limit cut off as stopped, so that the thread no longer goes on by
    /// itself once the limit resets. What was queued for it stays, held.
    fn stop_waiting_for_limit(&self, live: &mut Live) -> anyhow::Result<()> {
        live.stored.thread.interruption = None;
        live.settle(&self.store, None, None, "", true)?;
        live.ended = None;
        for queued in &mut live.queued {
            queued.held = true;
        }
        live.save_queued(&self.store)?;
        live.stored.thread.updated_at = now();
        self.store.save_thread(&live.stored)?;
        live.send_activity();
        self.announce(&live.stored.thread);
        Ok(())
    }

    fn announce(&self, thread: &Thread) {
        let slot = self.slot(&thread.id);
        if let Some(slot) = &slot {
            *slot.announced() = thread.clone();
        }
        if let Some(bot_id) = slot.as_ref().and_then(|slot| slot.bot.as_deref()) {
            return self.announce_bot(bot_id, thread);
        }
        if let Some(group_id) = slot.as_ref().and_then(|slot| slot.group.as_deref()) {
            return self.announce_group(group_id, thread);
        }
        self.send_list(Message::ThreadUpsert { thread: thread.clone() });
        if thread.started_from().is_some() || slot.is_some_and(|slot| slot.started_on.is_some()) {
            let _ = self.children_changed.send(thread.id.clone());
        }
    }

    fn start_turn(self: &Arc<Self>, live: &mut Live, prompt: Prompt) -> anyhow::Result<()> {
        live.tally.get_or_insert_with(|| Tally::new(TurnStarter::Server, None, now()));
        if !Path::new(&live.stored.thread.cwd).is_dir() {
            live.let_go();
            self.make_missing_no_project_folder(&live.stored.thread.cwd);
        }
        let thread = &live.stored.thread;
        let preparation = match &live.stored.worktree {
            Some(_) if !Path::new(&thread.cwd).is_dir() => Preparation::MakeWorktree,
            Some(own) if own.setup_due => Preparation::SetUpAgain,
            _ => Preparation::Snapshot,
        };
        // A worktree made again runs the setup script as it is made.
        if preparation == Preparation::MakeWorktree
            && let Some(own) = live.stored.worktree.as_mut().filter(|own| own.setup_due)
        {
            own.setup_due = false;
            self.store.save_thread(&live.stored)?;
        }
        let thread = &live.stored.thread;
        // A side chat keeps no snapshots: they would hold what its parent does in the same folder.
        if preparation == Preparation::Snapshot && thread.side_chat_of().is_some() {
            // Shown before its parent is read for it.
            self.announce_working(live)?;
            let started = self.start_agent(live, prompt, false);
            return started.or_else(|error| self.end_without_agent(live, Some(error_text(&error))));
        }
        if preparation == Preparation::Snapshot && !self.in_repository(&thread.cwd) {
            return self.start_agent(live, prompt, false);
        }
        let (thread_id, cwd) = (thread.id.clone(), thread.cwd.clone());
        let preparing =
            self.clone().prepare_and_start(thread_id, cwd, prompt, preparation, live.reading_changes.clone());
        self.announce_working(live)?;
        let makes_worktree = preparation == Preparation::MakeWorktree;
        live.preparing = Some(Preparing { task: tokio::spawn(preparing).abort_handle(), makes_worktree });
        Ok(())
    }

    /// Starts the agent's process for a turn, in the session of the thread's continuation, told
    /// what the thread said that the session didn't see. `retried` when the session it was to
    /// resume wasn't there.
    fn start_agent(self: &Arc<Self>, live: &mut Live, prompt: Prompt, retried: bool) -> anyhow::Result<()> {
        live.flush(&self.store)?;
        self.renew_model(live)?;
        live.memory = self.memory_of(live);
        if live.has_other_window(&live.stored.thread.run_settings()) {
            live.let_go();
        }
        if live.run.as_ref().is_some_and(|run| run.resting.is_some()) {
            let prompt_id = new_id();
            let (sent, memory) = live.give_memory(&self.store, prompt.clone());
            if live.write_prompt(&sent, &prompt_id) {
                live.begin_memory_turn(memory);
                let message_seq = live.last_message_seq.unwrap_or(live.stored.next_seq);
                live.turn = Some(StartedTurn { prompt_id, prompt, message_seq, retried, accepted: false });
                return self.resume(live);
            }
            live.let_go();
        }
        let mcp = self.mcp_access(live);
        let bot = self.brief_of(live);
        let token = self.thread_token(live);
        let thread = &live.stored.thread;
        let continuation = self.continuation(thread);
        let sessions = self.store.sessions(&thread.id)?;
        // A turn stopped before its agent took it was told too, and this session doesn't know what it was.
        let ran = |session: &Session| session.last_turn_at.is_some() || session.pending_through.is_some();
        let others_ran = sessions.iter().any(|(kept, session)| *kept != continuation && ran(session));
        let found = sessions.into_iter().find(|(kept, _)| *kept == continuation);
        let mut session = found.map(|(_, session)| session).unwrap_or_default();
        // What it was last given may not have reached it; giving it again could tell it twice.
        if session.pending_through.is_some() {
            session.session_id = None;
        }
        let message_seq = live.last_message_seq.unwrap_or(live.stored.next_seq);
        let mut source = session.fork.clone().filter(|_| session.session_id.is_none());
        let range = match (session.session_id.is_some() || source.is_some(), others_ran) {
            (true, false) => None,
            (true, true) => Some(Range::After(session.seen_through)),
            (false, _) => Some(Range::Full),
        };
        let fork_from = live.fork_from.take();
        let repeated = std::mem::take(&mut live.repeated);
        let side_chat = match thread.side_chat_of() {
            Some(parent_id) if session.session_id.is_none() => {
                let items = self.store.items_since(&thread.id, 0)?;
                let answered = |item: &Item| item.seq < message_seq && matches!(item.kind, ItemKind::Assistant { .. });
                (!items.iter().any(answered)).then(|| (parent_id.to_string(), items))
            }
            _ => None,
        };
        let fork_from = fork_from.filter(|_| side_chat.is_some());
        let forked = match session.session_id {
            None => self.fork_told(thread, message_seq)?,
            Some(_) => None,
        };
        let handoff = match (side_chat, range) {
            (Some((parent_id, items)), _) => {
                let budget = self.handoff_budget(thread, &session, &items, message_seq, &prompt.whole());
                let parent = match fork_from {
                    Some(_) => None,
                    None => Some(handoff::Latest::read(&self.store, &parent_id, budget)?),
                };
                match handoff::side_chat(&parent_id, parent.as_ref(), budget) {
                    Ok(handoff) => Some(handoff),
                    Err(handoff::NoRoom) => return self.end_without_agent(live, Some(NO_ROOM_FOR_HANDOFF.to_string())),
                }
            }
            (None, range) if let Some(told) = &forked => {
                let items = self.store.items_since(&thread.id, 0)?;
                let budget = self.handoff_budget(thread, &session, &items, message_seq, &prompt.whole());
                match handoff::fork(&thread.id, told, range.map(|range| (range, &items[..])), message_seq, budget) {
                    Ok(handoff) => Some(handoff),
                    Err(handoff::NoRoom) => return self.end_without_agent(live, Some(NO_ROOM_FOR_HANDOFF.to_string())),
                }
            }
            (None, Some(range)) => {
                let items = self.store.items_since(&thread.id, 0)?;
                let budget = self.handoff_budget(thread, &session, &items, message_seq, &prompt.whole());
                let mut built = handoff::build(&thread.id, &items, range, message_seq, budget);
                // A session too full to be told what it missed is left for a new one, told everything.
                if built.is_err() && (session.session_id.take().is_some() || source.take().is_some()) {
                    session.fork = None;
                    let budget = self.handoff_budget(thread, &session, &items, message_seq, &prompt.whole());
                    built = handoff::build(&thread.id, &items, Range::Full, message_seq, budget);
                }
                match built {
                    Ok(handoff) => handoff,
                    Err(handoff::NoRoom) => return self.end_without_agent(live, Some(NO_ROOM_FOR_HANDOFF.to_string())),
                }
            }
            (None, None) => None,
        };
        live.stored.session_id = session.session_id.clone();
        // A new session reads the bot's memory itself; one resumed is told what changed of it.
        let source = fork_from.map(|session_id| SessionFork { session_id, at: ForkAt::Latest }).or(source);
        let goes_on_from = source.as_ref().map(|source| &source.session_id).or(live.stored.session_id.as_ref());
        let goal = goal_in_session(&mut live.stored.thread, &continuation, goes_on_from.map(String::as_str));
        let resumes = source.is_some() || live.stored.session_id.is_some();
        let (sent, memory) = live.memory_prompt(&self.store, prompt.clone(), resumes);
        let thread = &live.stored.thread;
        let agent = thread.agent;
        let account = self.account_of(thread);
        let config_folder = agent_accounts::config_folder(agent, &self.account_environment(&account));
        let attachments_folder = self.attachments_folder.to_string_lossy();
        let turn = Turn {
            agent,
            model: thread.model.as_deref(),
            effort: thread.effort.as_deref(),
            access: thread.access,
            session_id: source.as_ref().map(|source| &*source.session_id).or(live.stored.session_id.as_deref()),
            fork: source.as_ref().map(|source| &source.at),
            handoff: handoff.as_ref(),
            mcp: mcp.as_ref(),
            bot: bot.as_ref(),
            gateway_token: account.gateway.then_some(token.as_str()),
            config_folder: config_folder.as_deref(),
            skills: &live.skills,
            thread_id: &thread.id,
            attachments_folder: &attachments_folder,
            repeated: &repeated,
            uses_screen: session.session_id.is_some() && session.uses_screen,
        };
        let (spent_before, started) = match (agent, turn.session_id) {
            (Agent::Claude, Some(session_id)) => (
                claude::spent_before(Path::new(&continuation.folder), &thread.cwd, session_id),
                claude::started_agents(&self.store.agent_calls_before(&thread.id, u64::MAX)?),
            ),
            _ => (vec![], vec![]),
        };
        let (input, lines) = mpsc::unbounded_channel();
        let opened = match agent {
            Agent::OpenCode => self.open_sessions(&turn, &thread.cwd, &account, lines),
            _ => self
                .spawn(&turn, &thread.cwd, &account, &token)
                .map(|spawned| Opened::Process(Box::new(spawned), lines)),
        };
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => return self.end_without_agent(live, Some(error.to_string())),
        };
        live.memory_turn = memory;
        if let Some(handoff) = &handoff {
            session.pending_through = Some(handoff.through);
            self.store.save_session(&thread.id, &continuation, &session)?;
        }

        let interrupted = Arc::new(AtomicBool::new(false));
        let (ends, ended) = watch::channel(false);
        let prompt_id = new_id();
        // Codex is given what the thread said as messages of its own once its thread is there.
        let opening = match (agent, &handoff) {
            (Agent::Claude, Some(handoff)) => sent.clone().after_words(&handoff.before_message()),
            _ => sent.clone(),
        };
        let opening = match goal {
            SessionGoal::Agrees => opening,
            SessionGoal::Clears => {
                let _ = input.send(claude::clear_goal_line());
                opening
            }
            SessionGoal::Lacks(goal) => opening.with_goal(goal),
        };
        let _ = input.send(agents::opening(agent, &opening, &live.skills, &prompt_id));
        let parser = Parser::new(&turn, &thread.cwd, &sent.whole(), &prompt_id, spent_before, started);
        live.turn = Some(StartedTurn { prompt_id, prompt, message_seq, retried, accepted: false });
        static RUNS: AtomicU64 = AtomicU64::new(0);
        let run_id = RUNS.fetch_add(1, Ordering::Relaxed);
        let runner = match &opened {
            Opened::Process(spawned, _) => Runner::Process(spawned.group.process_id()),
            Opened::Sessions(_, cutter) => Runner::Sessions(cutter.clone()),
        };
        live.run = Some(Run {
            id: run_id,
            runner,
            started: Instant::now(),
            interrupted: interrupted.clone(),
            received_result: false,
            signed_out: false,
            resting: None,
            window: window_of(agent, live.stored.thread.model.as_deref()),
            input: Some(input),
            background: Background::default(),
            turn_id: None,
            steerable: false,
            cut_off: false,
            instructed: mcp.as_ref().is_some_and(|mcp| mcp.computer_use.is_some()),
            mcp,
            stale: false,
            ended,
        });
        self.announce_working(live)?;

        let thread_id = live.stored.thread.id.clone();
        match opened {
            Opened::Process(spawned, lines) => {
                let driving = self.clone().drive(thread_id, run_id, agent, *spawned, lines, parser, interrupted, ends);
                tokio::spawn(driving);
            }
            Opened::Sessions(lines, _) => {
                tokio::spawn(self.clone().drive_sessions(thread_id, run_id, lines, parser, interrupted, ends));
            }
        }
        Ok(())
    }

    /// How much a handoff may take of the context of the model the turn runs.
    fn handoff_budget(
        &self,
        thread: &Thread,
        session: &Session,
        items: &[Item],
        message_seq: u64,
        prompt: &str,
    ) -> usize {
        let message = items.iter().find(|item| item.seq == message_seq).map(|item| &item.kind);
        let cost = match message {
            Some(ItemKind::User { text, attachments, context, programs, side_chats, .. }) => {
                let told = crate::thread_links::told(ui::told(text, context.as_ref(), programs), side_chats);
                handoff::message_cost(&told, attachments)
            }
            _ => prompt.len(),
        };
        let window = self.context_window(thread, session);
        let used = session.session_id.as_ref().and(session.context_used).unwrap_or(0);
        handoff::budget(window, used, cost)
    }

    /// Finds out whether the goal ended with the turn that did, which Claude Code only writes into its
    /// session, and that soon after.
    fn settle_goal(self: &Arc<Self>, live: &Live) {
        let thread = &live.stored.thread;
        let Some(session_id) = live.stored.session_id.clone() else { return };
        let Some(goal) = thread.goal.clone().filter(Goal::is_active) else { return };
        let (thread_id, cwd, folder) = (thread.id.clone(), thread.cwd.clone(), self.continuation(thread).folder);
        let hub = self.clone();
        tokio::spawn(async move {
            for _ in 0..GOAL_LOOKS {
                let (folder, cwd, session_id) = (folder.clone(), cwd.clone(), session_id.clone());
                let read = move || claude::session_goal(Path::new(&folder), &cwd, &session_id);
                let found = tokio::task::spawn_blocking(read).await.ok().flatten();
                if let Some(ended) = found.filter(|found| found.text == goal.text && !found.is_active()) {
                    return hub.end_goal(&thread_id, ended).await;
                }
                tokio::time::sleep(GOAL_LOOKED_FOR_EVERY).await;
            }
        });
    }

    async fn end_goal(&self, thread_id: &str, ended: Goal) {
        let Some(mut live) = self.live(thread_id).await else { return };
        let goal = &mut live.stored.thread.goal;
        if !goal.as_ref().is_some_and(|goal| goal.is_active() && goal.text == ended.text) {
            return;
        }
        *goal = Some(ended);
        if let Err(error) = self.keep_goal(&live) {
            tracing::warn!(thread_id, "couldn't keep how a goal ended: {error:#}");
        }
    }

    fn keep_goal(&self, live: &Live) -> anyhow::Result<()> {
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// Stops the agent while it works towards the thread's goal, so that it can be cleared.
    async fn stop_for_goal(self: &Arc<Self>, thread_id: &str, by: Actor) {
        let Some(mut live) = self.live(thread_id).await else { return };
        if !live.stored.thread.goal.as_ref().is_some_and(Goal::is_active) {
            return;
        }
        if !live.busy() {
            return live.let_go();
        }
        drop(live);
        self.stop_one(thread_id, by).await;
    }

    fn announce_working(&self, live: &mut Live) -> anyhow::Result<()> {
        let thread = &mut live.stored.thread;
        thread.goal.take_if(|goal| !goal.is_active());
        thread.last_run = Some(thread.run_settings());
        thread.running = true;
        thread.monitoring = false;
        thread.needs_approval = false;
        thread.asking = None;
        thread.interruption = None;
        thread.updated_at = now();
        // New activity brings an archived thread back, to the top of the list.
        if thread.archived_at.take().is_some() {
            thread.position = now();
        }
        let agents = live.stored.thread.agents;
        live.activity = Activity { running: true, started_at: Some(now()), agents, ..Activity::default() };
        self.store.save_thread(&live.stored)?;
        live.send_activity();
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// The idle process is at work again.
    fn resume(&self, live: &mut Live) -> anyhow::Result<()> {
        let Some(run) = live.run.as_mut().filter(|run| run.received_result) else { return Ok(()) };
        run.received_result = false;
        run.resting = None;
        run.started = Instant::now();
        // What an agent in the background asked still waits.
        let waiting = std::mem::take(&mut live.activity.approvals);
        self.announce_working(live)?;
        if waiting.is_empty() {
            return Ok(());
        }
        live.activity.approvals = waiting;
        self.announce_approvals(live)
    }

    /// What the process does once its turn has ended: take the next message that waits, exit,
    /// keep working in the background, monitor, or rest until the next message.
    fn rest(self: &Arc<Self>, live: &mut Live) -> anyhow::Result<()> {
        let Some(run) = live.run.as_ref().filter(|run| run.received_result) else { return Ok(()) };
        // What the agent asks once its turn has ended, it stays to hear the answer to.
        if !live.activity.approvals.is_empty() {
            return Ok(());
        }
        let (interrupted, stale) = (run.interrupted.load(Ordering::Relaxed), run.stale);
        // The process goes, and with it what it watches and what it was given for another turn.
        if live.moves_next() && run.background.agents == 0 {
            let cut_off = !live.given.is_empty() || !run.background.is_empty();
            if cut_off {
                run.runner.stop(Stop::Terminate);
            }
            if let Some(run) = &mut live.run {
                run.input = None;
                run.cut_off = cut_off;
            }
            return Ok(());
        }
        // A message the agent was given too late for this turn starts its next one.
        let given = !live.given.is_empty();
        self.renew_model(live)?;
        // A bot's process that saved its memory goes, so that what waits starts the new session.
        if !interrupted && !stale && (given || self.hand_over(live)?) {
            self.resume(live)?;
            return self.steer_waiting(live);
        }
        let leaves = live.next_to_give().is_some_and(|index| live.waits_to_switch(&live.queued[index], true));
        let Some(run) = &mut live.run else { return Ok(()) };
        let rests = run.background.is_empty()
            && !interrupted
            && !run.stale
            && !leaves
            && live.stored.thread.agent == Agent::Claude;
        if !rests && (run.background.is_empty() || interrupted) {
            run.input = None;
            return Ok(());
        }
        let monitoring = run.background.watches > 0;
        let thread = &mut live.stored.thread;
        if !thread.running && thread.monitoring == monitoring && run.resting.is_some() == rests {
            return Ok(());
        }
        let resting = rests.then(Instant::now);
        run.resting = resting;
        let worked = at_work(thread);
        if std::mem::replace(&mut thread.running, false) {
            thread.turn_ended_at = Some(now());
        }
        thread.monitoring = monitoring;
        thread.updated_at = now();
        finish(thread, worked);
        self.settle_bot_turn(live);
        let thread = &live.stored.thread;
        live.activity = Activity { monitoring, agents: thread.agents, ..Activity::default() };
        live.flush(&self.store)?;
        self.store.save_thread(&live.stored)?;
        live.send_activity();
        self.announce(&live.stored.thread);
        if let Some(since) = resting {
            self.let_go_once_rested(live.stored.thread.id.clone(), since);
        }
        Ok(())
    }

    fn let_go_once_rested(self: &Arc<Self>, thread_id: String, since: Instant) {
        let hub = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(RESTING_PROCESS_STAYS).await;
            let Some(mut live) = hub.live(&thread_id).await else { return };
            if live.run.as_ref().is_some_and(|run| run.resting == Some(since)) {
                live.let_go();
            }
        });
    }

    /// The agent's CLI, to work in `cwd`.
    fn executable_for(&self, agent: Agent, cwd: &str) -> anyhow::Result<PathBuf> {
        let executable = self.environment.executable(agent);
        let executable =
            executable.with_context(|| format!("{} isn't installed on this server.", executable_name(agent)))?;
        if !Path::new(cwd).is_dir() {
            bail!("The folder {cwd} no longer exists.");
        }
        Ok(executable)
    }

    /// Opens the way to the OpenCode server of the account, which starts when it doesn't run. The
    /// commands of the thread's sessions run in the user's own environment, not in the account's.
    fn open_sessions(
        &self,
        turn: &Turn,
        cwd: &str,
        account: &AgentAccount,
        input: mpsc::UnboundedReceiver<String>,
    ) -> anyhow::Result<Opened> {
        self.executable_for(turn.agent, cwd)?;
        let mut variables = self.environment.fresh().variables;
        let driver = turn.mcp.and_then(|mcp| mcp.computer_use.as_ref());
        variables.extend(driver.iter().flat_map(|driver| driver.screen.iter().cloned()));
        let environment = self.account_environment(account);
        let (lines, cutter) = opencode::link::open(environment, variables, input);
        Ok(Opened::Sessions(lines, cutter))
    }

    /// Starts the agent of a turn of the thread whose token is `token`.
    fn spawn(&self, turn: &Turn, cwd: &str, account: &AgentAccount, token: &str) -> anyhow::Result<Spawned> {
        let name = executable_name(turn.agent);
        let executable = self.executable_for(turn.agent, cwd)?;
        agent_accounts::prepare(account, &self.environment)?;
        if let Some(way) = self.gateway.get().filter(|_| account.gateway) {
            let followed = gateway::follow_usual_settings(account.agent, &way.folder, way.port, &self.environment);
            if let Err(error) = followed {
                tracing::warn!("the Gateway account doesn't follow the usual settings: {error:#}");
            }
        }
        let environment = self.account_environment(account).fresh();
        let files = tempfile::Builder::new().prefix("motile-turn-").tempdir()?;
        let arguments = match turn.agent {
            Agent::Claude => agents::claude::into_files(turn.arguments(), files.path())?,
            _ => turn.arguments(),
        };
        let mut command = platform::command(executable);
        command
            .args(arguments)
            .current_dir(cwd)
            .env_clear()
            .envs(&environment.variables)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        platform::lower_child_priority(&mut command);
        let mut may_wait_for_browser = false;
        if turn.agent == Agent::Antigravity {
            may_wait_for_browser = agents::antigravity::goes_on_with_terminal(&environment);
            agents::antigravity::prepare(&mut command, &environment);
        }
        if turn.agent == Agent::Claude
            && let Some(bash) = platform::git_bash()
        {
            command.env("CLAUDE_CODE_GIT_BASH_PATH", bash);
        }
        if turn.agent == Agent::Claude && window_of(turn.agent, turn.model).is_some() {
            command.env(claude::SMALLER_CONTEXT, "1");
        }
        if platform::is_root() {
            command.env(crate::service::SANDBOX_VARIABLE, "1");
        }
        if let Some(mcp) = turn.mcp {
            command.env(mcp::AUTHORIZATION_VARIABLE, format!("Bearer {}", mcp.token));
            command.env("MCP_TOOL_TIMEOUT", (mcp::TOOL_TIMEOUT_SECS * 1000).to_string());
            if let Some(computer_use) = &mcp.computer_use {
                command.envs(computer_use.screen.iter().cloned());
            }
        }
        if account.gateway {
            command.env(gateway::token_variable(account.agent), token);
            if let (Some(way), Some(thread)) = (self.gateway.get(), self.mcp_tokens.thread_of(token)) {
                way.tunnel.pin(&thread, account.pin.as_deref());
            }
        }
        // Its own group, so stopping the turn also stops whatever the agent started.
        let (child, group) =
            platform::spawn_group(&mut command).with_context(|| format!("{name} couldn't be started."))?;
        let antigravity_folder = (turn.agent == Agent::Antigravity).then(|| agents::antigravity::folder(&environment));
        let only_motile = claude::only_motile(turn);
        Ok(Spawned { child, group, files, only_motile, may_wait_for_browser, antigravity_folder })
    }

    #[allow(clippy::too_many_arguments)]
    async fn drive(
        self: Arc<Self>,
        thread_id: String,
        run_id: u64,
        agent: Agent,
        spawned: Spawned,
        mut lines: mpsc::UnboundedReceiver<String>,
        mut parser: Parser,
        interrupted: Arc<AtomicBool>,
        ends: watch::Sender<bool>,
    ) {
        let Spawned { mut child, group, files, only_motile, may_wait_for_browser, mut antigravity_folder } = spawned;
        let mut conversation = None;
        let mut said_at = Instant::now();
        let started = Instant::now();
        let gives_up = (started + agents::antigravity::SIGNS_IN_WITHIN).into();
        let (mcp_sender, mcp_said) = watch::channel(McpSaid::NotReady);
        if let Some(mut stdin) = child.stdin.take() {
            let may_be_early = only_motile.is_some();
            tokio::spawn(async move {
                if agent == Agent::Claude {
                    wait_for_mcp(&mut stdin, mcp_said, may_be_early).await;
                }
                while let Some(line) = lines.recv().await {
                    if stdin.write_all(line.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
        let stderr = child.stderr.take();
        let stderr = tokio::spawn(async move {
            let mut text = String::new();
            if let Some(mut stderr) = stderr {
                let _ = stderr.read_to_string(&mut text).await;
            }
            text
        });

        let mut status = None;
        if let Some(stdout) = child.stdout.take() {
            let mut lines = BufReader::new(stdout).lines();
            loop {
                // Once the agent ended, what it started may still hold its output open: only what is
                // already written is read.
                let line = match status {
                    None => tokio::select! {
                        line = lines.next_line() => line,
                        ended = child.wait() => {
                            status = Some(ended);
                            continue;
                        }
                        () = tokio::time::sleep_until(gives_up), if may_wait_for_browser && parser.is_signing_in() => {
                            self.antigravity_signed_out(&thread_id, parser.never_signed_in(), false).await;
                            let _ = child.start_kill();
                            break;
                        }
                        () = tokio::time::sleep_until((said_at + agents::antigravity::QUIET_FOR).into()),
                            if conversation.is_some() && parser.antigravity().is_some_and(|parser| parser.may_be_finished()) =>
                        {
                            said_at = Instant::now();
                            if !self.end_unanswered(&thread_id, &mut parser, conversation.clone()).await {
                                continue;
                            }
                            let _ = child.start_kill();
                            break;
                        }
                    },
                    Some(_) => match tokio::time::timeout(OUTPUT_DRAINED_WITHIN, lines.next_line()).await {
                        Ok(line) => line,
                        Err(_) => break,
                    },
                };
                let Ok(Some(line)) = line else { break };
                if let Some(servers) = claude::mcp_servers(&line) {
                    let early = only_motile.as_ref().is_some_and(|url| claude::only_motile_is_ready(&servers, url));
                    mcp_sender.send_replace(match early {
                        true => McpSaid::Everything,
                        false if claude::mcp_ready(&servers, started.elapsed()) => McpSaid::Ready,
                        false => McpSaid::NotReady,
                    });
                    continue;
                }
                said_at = Instant::now();
                let events = compact_images(parser.parse(&line)).await;
                if let Some(session_id) = parser.antigravity().and_then(|parser| parser.session().map(String::from))
                    && let Some(folder) = antigravity_folder.take()
                {
                    let read = move || agents::antigravity::conversation::Conversation::from_here(&folder, &session_id);
                    conversation = tokio::task::spawn_blocking(read).await.ok().flatten();
                }
                let signed_out = events.iter().any(|event| matches!(event, AgentEvent::SignedOut));
                if signed_out && agent == Agent::Antigravity {
                    self.antigravity_signed_out(&thread_id, events, true).await;
                    let _ = child.start_kill();
                    break;
                }
                if !events.is_empty() {
                    self.apply(&thread_id, events).await;
                }
            }
        }
        let status = match status {
            Some(status) => status,
            None => child.wait().await,
        };
        let exit_code = status.ok().and_then(|status| status.code());
        // Windows deletes no folder while a process of the group still works in it.
        #[cfg(windows)]
        group.end(Duration::from_secs(5)).await;
        drop((group, files));
        let _ = ends.send(true);
        let stderr =
            tokio::time::timeout(OUTPUT_DRAINED_WITHIN, stderr).await.ok().and_then(Result::ok).unwrap_or_default();
        self.finish_turn(&thread_id, run_id, exit_code, &stderr, interrupted.load(Ordering::Relaxed)).await;
    }

    /// The same for an agent whose sessions run on a server, until its link closes.
    async fn drive_sessions(
        self: Arc<Self>,
        thread_id: String,
        run_id: u64,
        mut lines: mpsc::UnboundedReceiver<String>,
        mut parser: Parser,
        interrupted: Arc<AtomicBool>,
        ends: watch::Sender<bool>,
    ) {
        while let Some(line) = lines.recv().await {
            let events = compact_images(parser.parse(&line)).await;
            if !events.is_empty() {
                self.apply(&thread_id, events).await;
            }
        }
        let _ = ends.send(true);
        self.finish_turn(&thread_id, run_id, None, "", interrupted.load(Ordering::Relaxed)).await;
    }

    /// Ends the turn of an Antigravity that finished its reply and doesn't answer the prompt, once its
    /// conversation says so. Its process is stuck then and takes nothing more.
    async fn end_unanswered(
        self: &Arc<Self>,
        thread_id: &str,
        parser: &mut Parser,
        conversation: Option<agents::antigravity::conversation::Conversation>,
    ) -> bool {
        let (Some(conversation), Some(parser)) = (conversation, parser.antigravity()) else { return false };
        let Ok(Some(read)) = tokio::task::spawn_blocking(move || conversation.finished()).await else { return false };
        let given: Vec<String> = {
            let Some(mut live) = self.live(thread_id).await else { return false };
            let live = &mut *live;
            let Some(run) = live.run.as_mut().filter(|run| !run.interrupted.load(Ordering::Relaxed)) else {
                return false;
            };
            run.stale = true;
            live.given.iter().map(|given| given.id.clone()).collect()
        };
        tracing::warn!(thread_id, "Antigravity finished its reply and didn't answer the prompt");
        self.apply(thread_id, parser.end_unanswered(&given, read)).await;
        true
    }

    async fn apply(self: &Arc<Self>, thread_id: &str, events: Vec<AgentEvent>) {
        // The restart finds the thread as the agent left it.
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        let Some(mut live) = self.live(thread_id).await else { return };
        let live = &mut *live;
        if live.run.as_ref().is_some_and(|run| run.cut_off) {
            return;
        }
        let was_running = live.stored.thread.running;
        // What works in the background after the turn can end without waking the agent, when the
        // usage limit stopped it all, and what it asked can be taken back.
        let settles = events.iter().any(|event| {
            matches!(
                event,
                AgentEvent::Completed { .. } | AgentEvent::Background(_) | AgentEvent::ApprovalWithdrawn { .. }
            )
        });
        let turn_ended = events.iter().any(|event| matches!(event, AgentEvent::Completed { .. }));
        // Streamed text changes nothing the agent that started the thread sees, unless it starts a reply.
        let streams_only = live.stored.thread.started_from().is_some()
            && events.iter().all(|event| matches!(event, AgentEvent::TextDelta { .. } | AgentEvent::ToolOutput { .. }));
        let seen = streams_only.then(|| children::seen_by_parent(live)).flatten();
        for event in events {
            let ended = ended_tool(&event);
            if let Err(error) = self.apply_event(live, event) {
                tracing::error!(thread_id, "couldn't save a thread update: {error:#}");
            }
            if let Some(tool_id) = ended {
                self.after_command(live, &tool_id);
            }
        }
        if turn_ended {
            self.settle_goal(live);
        }
        // Decided once everything the agent said with the turn's end is known.
        if settles && let Err(error) = self.rest(live) {
            tracing::error!(thread_id, "couldn't save a thread update: {error:#}");
        }
        self.answer_askers(live);
        self.read_changes(live);
        if live.stored.thread.started_from().is_some() && (seen.is_none() || seen != children::seen_by_parent(live)) {
            let _ = self.children_changed.send(thread_id.to_string());
        }
        if was_running && !live.stored.thread.running {
            self.after_turn(live);
        }
        if live.last_flush.elapsed() < FLUSH_EVERY {
            return;
        }
        if let Err(error) = live.flush(&self.store) {
            tracing::error!(thread_id, "couldn't save streamed text: {error:#}");
        }
    }

    fn apply_event(&self, live: &mut Live, event: AgentEvent) -> anyhow::Result<()> {
        let store = &self.store;
        let more_text = matches!(
            event,
            AgentEvent::Session { .. }
                | AgentEvent::Background(_)
                | AgentEvent::Mark { .. }
                | AgentEvent::Began { .. }
                | AgentEvent::Sub { .. }
                | AgentEvent::Task { .. }
                | AgentEvent::TextStarted { .. }
                | AgentEvent::TextDelta { .. }
                | AgentEvent::Text { .. }
                | AgentEvent::ToolOutput { .. }
                | AgentEvent::Usage { .. }
        );
        if !more_text {
            live.release_held(store)?;
            live.writing = None;
        }
        match event {
            AgentEvent::Session { id, model } => {
                let thread = &live.stored.thread;
                self.change_session(thread, |session| {
                    // A new session has asked for nothing yet.
                    session.uses_screen &= session.session_id.as_ref() == Some(&id);
                    session.session_id = Some(id.clone());
                    session.model = model.clone().or(session.model.take());
                })?;
                live.stored.session_id = Some(id);
                if let Some(model) = model {
                    self.name_handoff(live, &model)?;
                    self.learn_model(live, &model)?;
                    live.session_model = Some(model);
                }
                self.steer_waiting(live)?;
            }
            AgentEvent::Mark { id } => live.mark = Some(id),
            AgentEvent::Began { id } => {
                if let Some(session_id) = &live.stored.session_id {
                    store.mark_next_turn(session_id, &id)?;
                }
            }
            AgentEvent::Accepted => self.accept(live)?,
            AgentEvent::Fast(fast) => {
                if let Some(tally) = &mut live.tally {
                    tally.fast(fast);
                }
            }
            AgentEvent::Reasoning(tokens) => {
                if let Some(tally) = &mut live.tally {
                    tally.reasoned(tokens);
                }
            }
            AgentEvent::SessionMissing => self.session_missing(live)?,
            AgentEvent::TextStarted { .. } => live.set_thinking(false),
            AgentEvent::TextDelta { id, text } => {
                live.writing = Some(id.clone());
                live.hold_text(store, id, text)?
            }
            AgentEvent::Text { id, text } => {
                live.held.remove(&id);
                if text.is_empty() {
                    return Ok(());
                }
                live.set_thinking(false);
                live.finish_text(store, id.clone(), text)?;
                live.writing = None;
                live.highlight_upcoming(store, &id)?;
            }
            AgentEvent::Thinking { active } => live.set_thinking(active),
            AgentEvent::ThinkingText { id, text } => live.upsert(store, id, ItemKind::Thinking { text })?,
            AgentEvent::ToolStarted { id, name } => {
                live.set_thinking(false);
                self.note_tool(live, &id, &name);
                if !live.open.contains_key(&id) {
                    live.upsert(store, id.clone(), ItemKind::Tool { call: new_tool_call(id, name) })?;
                }
            }
            AgentEvent::ToolInput { id, name, input } => {
                self.note_tool(live, &id, &name);
                live.tool_input(store, id, name, input)?
            }
            AgentEvent::ToolResult { id, output, is_error } => {
                live.tool_result(store, id.clone(), output, is_error)?;
                live.highlight_upcoming(store, &id)?;
            }
            AgentEvent::ToolOutput { id, text } => live.tool_output(&id, &text),
            AgentEvent::ToolExit { id, code } => live.tool_exit(&id, code),
            AgentEvent::ToolImages { id, images } => live.tool_images(store, id, images)?,
            AgentEvent::Tool { mut call } => {
                live.set_thinking(false);
                self.note_tool(live, &call.id, &call.name);
                if let Some(agent) = call.agent.as_mut().filter(|agent| agent.runs_on.is_none()) {
                    agent.runs_on = Some(Box::new(self.runs_on(live, &call.input)));
                }
                let id = call.id.clone();
                live.upsert(store, id.clone(), ItemKind::Tool { call: *call })?;
                live.highlight_upcoming(store, &id)?;
            }
            AgentEvent::Sub { parent, event } => {
                live.parent = Some(parent);
                let added = live.add_from_subagent(store, *event);
                live.parent = None;
                added?;
            }
            AgentEvent::Task { tool_id, mut agent } => {
                live.reopen(store, &tool_id)?;
                if let Some(tally) = &mut live.tally {
                    tally.subagent(&tool_id);
                }
                if agent.runs_on.is_none() {
                    let input = live.tool_call(&tool_id).map(|call| call.input).unwrap_or_default();
                    agent.runs_on = Some(Box::new(self.runs_on(live, &input)));
                }
                live.update_subagent(store, &tool_id, agent)?;
                self.count_agents(live);
            }
            AgentEvent::Compacting { active } => live.set_compacting(active),
            AgentEvent::Compacted { before, after } => {
                let thread = &live.stored.thread;
                let session = self.store.session(&thread.id, &self.continuation(thread))?;
                let before = before.or_else(|| session.and_then(|session| session.context_used));
                let id = new_id();
                live.upsert(store, id.clone(), ItemKind::Compaction { before, after })?;
                live.compaction = live.stored.session_id.clone().map(|session| (session, id));
                self.change_session(&live.stored.thread, |session| session.context_used = after)?;
                self.refresh_context(live)?;
            }
            AgentEvent::Goal(change) => {
                let goal = &mut live.stored.thread.goal;
                match (change, goal.as_mut()) {
                    (GoalChange::Set { text }, _) => {
                        *goal = Some(Goal { text, state: GoalState::Active, reason: None })
                    }
                    (GoalChange::Unmet { reason }, Some(goal)) => goal.reason = Some(reason),
                    (GoalChange::Unmet { .. }, None) => {}
                    (GoalChange::Cleared, _) => *goal = None,
                }
                self.keep_goal(live)?;
            }
            AgentEvent::Usage { spent, context_window, context_used } => {
                let thread = &live.stored.thread;
                let (cost, output) = store.save_usage(now(), thread, &spent)?;
                if let Some(tally) = &mut live.tally {
                    tally.spent(output);
                }
                live.cost_usd = cost.map(|cost| cost + live.cost_usd.unwrap_or_default()).or(live.cost_usd);
                if context_window.is_some() || context_used.is_some() {
                    self.change_session(thread, |session| {
                        session.context_window = context_window.or(session.context_window);
                        session.context_used = context_used.or(session.context_used);
                    })?;
                    let known = live.context.map(|context| context.tokens);
                    self.refresh_context(live)?;
                    if let Some(used) = context_used.filter(|used| known != Some(*used)) {
                        let said: u64 = spent.iter().map(|usage| usage.tokens.output).sum();
                        live.size_compaction(store, used.saturating_sub(said))?;
                    }
                }
            }
            AgentEvent::Completed { mut summary, result_text, preempted } => {
                live.set_thinking(false);
                // A compaction that failed or was cut off doesn't always say so before its turn ends.
                live.set_compacting(false);
                if preempted && live.goes_on_with_given() && !live.moves_next() {
                    return Ok(());
                }
                live.fail_dropped_tools(store)?;
                let mut signed_out = false;
                if let Some(run) = &mut live.run {
                    run.received_result = true;
                    run.turn_id = None;
                    signed_out = std::mem::take(&mut run.signed_out);
                    summary.duration_ms = Some(run.started.elapsed().as_millis() as u64);
                    // Claude Code reports a turn the user stopped as one that failed.
                    if run.interrupted.load(Ordering::Relaxed) {
                        summary.stopped = true;
                        summary.is_error = false;
                    }
                }
                if signed_out || !(summary.is_error || summary.stopped) {
                    self.note_sign_in(&self.account_of(&live.stored.thread).id, !signed_out);
                }
                if summary.is_error {
                    wake(&mut live.stored.thread, true);
                    let message = result_text.filter(|text| !text.is_empty());
                    let message = message.unwrap_or_else(|| "The agent reported an error.".to_string());
                    let sign_in = signed_out.then(|| live.stored.thread.agent_account.clone());
                    live.append(store, ItemKind::Error { message, sign_in })?;
                }
                live.activity.approvals.clear();
                live.server_asks.clear();
                live.note_waiting();
                live.stored.thread.needs_approval = false;
                live.stored.thread.asking = None;
                summary.cost_usd = live.cost_usd.take();
                live.end_turn(store, summary)?;
                self.note_seen(live)?;
                self.mark_turn(live)?;
            }
            AgentEvent::Approval(approval) => {
                if self.approve_at_once(live, &approval)? {
                    return Ok(());
                }
                live.set_thinking(false);
                live.activity.approvals.push(approval);
                if let Some(tally) = &mut live.tally {
                    tally.asked();
                }
                self.announce_approvals(live)?;
            }
            AgentEvent::ApprovalWithdrawn { id } => {
                live.activity.approvals.retain(|approval| approval.id != id);
                self.announce_approvals(live)?;
                self.steer_waiting(live)?;
            }
            AgentEvent::Background(background) => {
                if let Some(run) = &mut live.run {
                    run.background = background;
                }
            }
            AgentEvent::Woke => {
                self.turn_begins(live)?;
                live.untold_memory_turn();
                self.resume(live)?
            }
            AgentEvent::Steerable => {
                if let Some(run) = &mut live.run {
                    run.steerable = true;
                }
                self.steer_waiting(live)?;
            }
            // Nothing starts here once the user stopped the thread. One that moves takes the message along.
            AgentEvent::TooLate { id } if live.stopping() => {
                if !live.moves_next() {
                    live.given.retain(|given| given.id != id);
                }
            }
            AgentEvent::TooLate { id } => {
                let Some(message) = live.given.iter().find(|given| given.id == id) else { return Ok(()) };
                let prompt = prompt(store, &live.stored.thread.id, message);
                let (prompt, memory) = live.give_memory(store, prompt);
                if live.write_prompt(&prompt, &id) && memory.is_some() {
                    live.begin_memory_turn(memory);
                }
            }
            AgentEvent::Taken { id } => {
                self.turn_begins(live)?;
                live.given.retain(|given| given.id != id);
                if live.turn.as_ref().is_some_and(|turn| turn.prompt_id == id) {
                    self.accept(live)?;
                }
            }
            AgentEvent::Turn { id } => {
                live.mark = Some(id.clone());
                if let Some(run) = &mut live.run {
                    run.turn_id = Some(id);
                }
                self.steer_waiting(live)?;
            }
            AgentEvent::Write(lines) => {
                live.write(lines);
            }
            AgentEvent::McpRefused => {
                tracing::warn!(thread_id = live.stored.thread.id, "the agent refused the MCP servers it was given");
                if let Some(run) = &mut live.run {
                    run.stale = true;
                }
                live.let_go();
            }
            AgentEvent::Limited { resets_at } => {
                let noted = self.gateway.get().and_then(|way| way.tunnel.take_limit_reset(&live.stored.thread.id));
                let resets_at = resets_at.or(noted).or_else(|| self.known_limit_reset(live));
                let continues = self.continue_settings().after_limits && resets_at.is_some_and(|at| at > now());
                live.stored.thread.interruption = Some(Interruption::Limit { resets_at, continues });
                live.limited_at = Some(Instant::now());
                wake(&mut live.stored.thread, true);
                store.save_thread(&live.stored)?;
                self.announce(&live.stored.thread);
            }
            AgentEvent::SessionBlocked => {
                self.forget_session(live)?;
                if let Some(run) = &mut live.run {
                    run.stale = true;
                }
            }
            AgentEvent::SignedOut => {
                if let Some(run) = &mut live.run {
                    run.signed_out = true;
                }
            }
            AgentEvent::Trouble { message } => {
                live.append(store, ItemKind::Error { message, sign_in: None })?;
            }
            // The process can't go on, and would stay if it weren't let go.
            AgentEvent::Failed { message } => {
                if let Some(run) = &mut live.run {
                    run.received_result = true;
                    run.input = None;
                }
                live.append(store, ItemKind::Error { message, sign_in: None })?;
                // Its turn ends here, as when the process exits without an answer.
                live.keep_turn(store, new_id(), TurnOutcome::Failed);
            }
        }
        Ok(())
    }

    /// Counts a tool call of the turn's agent, and keeps its use of a motile tool as a feature's.
    fn note_tool(&self, live: &mut Live, id: &str, name: &str) {
        let Some(tally) = &mut live.tally else { return };
        if !tally.tool(id, name) {
            return;
        }
        let Some(feature) = motile_protocol::activity::agent_tool(name) else { return };
        let thread = &live.stored.thread;
        let action = ActionRecord {
            at: now(),
            actor: ActorKind::Agent,
            device: None,
            feature: feature.to_string(),
            variant: String::new(),
            thread_id: thread.id.clone(),
            project_id: thread.project_id.clone(),
            path: None,
            rtt_ms: None,
        };
        if let Err(error) = self.store.save_action(&action) {
            tracing::warn!(thread_id = thread.id, "couldn't keep an agent's use of a tool: {error:#}");
        }
    }

    /// The agent has taken its turn, and with it what it was told of the thread: its session has
    /// seen everything up to the turn's message.
    fn accept(&self, live: &mut Live) -> anyhow::Result<()> {
        let Some(turn) = live.turn.as_mut().filter(|turn| !turn.accepted) else { return Ok(()) };
        turn.accepted = true;
        let message_seq = turn.message_seq;
        let account = live.stored.thread.agent_account.clone();
        self.change_session(&live.stored.thread, |session| {
            session.seen_through = session.seen_through.max(session.pending_through.unwrap_or(0)).max(message_seq);
            session.pending_through = None;
            session.last_turn_at = Some(now());
            session.account = Some(account);
            session.fork = None;
        })?;
        self.turn_begins(live)
    }

    /// Everything in the transcript happened in the session of the turn that ended.
    fn note_seen(&self, live: &Live) -> anyhow::Result<()> {
        if !live.turn.as_ref().is_some_and(|turn| turn.accepted) {
            return Ok(());
        }
        let last = live.stored.next_seq.saturating_sub(1);
        self.change_session(&live.stored.thread, |session| session.seen_through = session.seen_through.max(last))?;
        Ok(())
    }

    /// The session the agent was told to resume isn't there. The turn starts again once, in a new
    /// session that is told what was said.
    fn session_missing(&self, live: &mut Live) -> anyhow::Result<()> {
        self.forget_session(live)?;
        let again = live.turn.as_ref().filter(|turn| !turn.retried && !turn.accepted);
        live.retry = again.map(|turn| turn.prompt.clone());
        if let Some(run) = &mut live.run {
            run.received_result = true;
            run.input = None;
        }
        if live.retry.is_none() {
            let message = "The agent couldn't find its session. Send the message again to start a new one.";
            live.append(&self.store, ItemKind::Error { message: message.to_string(), sign_in: None })?;
        }
        Ok(())
    }

    /// Antigravity isn't signed in, as `events` say. With `again`, the turn starts again once when
    /// the user has signed in in a terminal since the server last asked.
    async fn antigravity_signed_out(self: &Arc<Self>, thread_id: &str, events: Vec<AgentEvent>, again: bool) {
        let Some(live) = self.live(thread_id).await else { return };
        let environment = self.account_environment(&self.account_of(&live.stored.thread));
        drop(live);
        agents::antigravity::look_for_terminal_sign_in(&environment).await;
        if again
            && agents::antigravity::goes_on_with_terminal(&environment)
            && let Some(mut live) = self.live(thread_id).await
            && let Some(turn) = live.turn.as_ref().filter(|turn| !turn.retried && !turn.accepted)
        {
            live.retry = Some(turn.prompt.clone());
            if let Some(run) = &mut live.run {
                run.received_result = true;
                run.input = None;
            }
            return;
        }
        self.apply(thread_id, events).await;
    }

    /// Has the next turn start a new session, told what was said.
    fn forget_session(&self, live: &mut Live) -> rusqlite::Result<()> {
        self.change_session(&live.stored.thread, |session| {
            session.session_id = None;
            session.pending_through = None;
            session.context_used = None;
            session.fork = None;
        })?;
        live.stored.session_id = None;
        self.refresh_context(live)
    }

    /// Tells the clients how many of the agents the thread's agent started in its own session, or
    /// on other servers, still work. Those started through this server work in threads of their own.
    fn count_agents(&self, live: &mut Live) {
        let working = |item: &&Item| {
            matches!(&item.kind, ItemKind::Tool { call } if !children::starts_agent(call)
                && call.agent.as_ref().is_some_and(|agent| agent.status == ToolStatus::Running))
        };
        let elsewhere = self.agents_elsewhere(&live.stored.thread.id);
        let agents = live.open.values().filter(working).count() as u32 + elsewhere;
        if live.stored.thread.agents == agents {
            return;
        }
        live.stored.thread.agents = agents;
        live.activity.agents = agents;
        live.send_activity();
        self.announce(&live.stored.thread);
    }

    async fn finish_turn(
        self: &Arc<Self>,
        thread_id: &str,
        run_id: u64,
        exit_code: Option<i32>,
        stderr: &str,
        interrupted: bool,
    ) {
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        let Some(mut live) = self.live(thread_id).await else { return };
        let live = &mut *live;
        // A process that was let go, or ended as it rested, has told of its turn already.
        let Some(run) = live.run.as_ref().filter(|run| run.id == run_id) else { return };
        if run.resting.is_some() {
            live.run = None;
            return;
        }
        let answered = live.run.as_ref().is_some_and(|run| run.received_result);
        if !answered
            && stderr.contains(claude::NO_CONVERSATION)
            && let Err(error) = self.session_missing(live)
        {
            tracing::error!(thread_id, "couldn't forget a session: {error:#}");
        }
        let run = live.run.take();
        if let Some(prompt) = live.retry.take() {
            let started = live.release_held(&self.store).and_then(|_| self.start_agent(live, prompt, true));
            if let Err(error) = started {
                tracing::error!(thread_id, "couldn't start a turn again: {error:#}");
            }
            return;
        }
        let settled = live.settle(&self.store, run.as_ref(), exit_code, stderr, interrupted);
        // The process is gone with any turn of it: what that changed is found as the next starts.
        live.memory_turn = None;
        if let Err(error) = settled.and_then(|_| self.note_seen(live)).and_then(|_| self.mark_turn(live)) {
            tracing::error!(thread_id, "couldn't save the end of a turn: {error:#}");
        }
        live.turn = None;
        self.read_changes(live);
        let thread = &mut live.stored.thread;
        let worked = at_work(thread);
        // A thread that was monitoring has told of its turn's end already.
        if !thread.monitoring {
            thread.turn_ended_at = Some(now());
        }
        thread.running = false;
        thread.monitoring = false;
        thread.needs_approval = false;
        thread.asking = None;
        thread.agents = self.agents_elsewhere(thread_id);
        thread.updated_at = now();
        finish(thread, worked);
        if interrupted {
            thread.interruption = None;
        }
        self.settle_bot_turn(live);
        self.answer_askers(live);
        live.activity = Activity { agents: live.stored.thread.agents, ..Activity::default() };
        live.server_asks.clear();
        live.open.clear();

        if live.moves_next()
            && let Err(error) = live.take_messages_along(&self.store)
        {
            tracing::error!(thread_id, "couldn't take the waiting messages along: {error:#}");
        }
        // What the agent was given and didn't take starts the next turn, already in the transcript.
        let given = std::mem::take(&mut live.given);
        let group = live.stored.group_id.is_some();
        if !interrupted && !given.is_empty() && !group {
            return self.answer_given(live, given);
        }
        // What waits for an agent at its usage limit goes once the thread continues.
        let waiting = live.queued.iter().position(|queued| !queued.held).filter(|_| !live.limited() && !group);
        if let Some(index) = waiting {
            let queued = live.queued.remove(index);
            if let Err(error) = self.start_next_turn(live, queued) {
                tracing::error!(thread_id, "couldn't start the next turn: {error:#}");
            }
            return;
        }
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!(thread_id, "couldn't save a thread: {error:#}");
        }
        live.send_activity();
        self.announce(&live.stored.thread);
        self.after_turn(live);
    }

    /// Starts a turn that answers messages which are in the transcript already.
    fn answer_given(self: &Arc<Self>, live: &mut Live, given: Vec<Queued>) {
        let Some(first) = given.first() else { return };
        live.tally = Some(Tally::new(starter_of(first), first.by.device_key(), now()));
        let thread_id = live.stored.thread.id.clone();
        let prompts: Vec<Prompt> = given.iter().map(|given| prompt(&self.store, &thread_id, given)).collect();
        live.repeated = given.into_iter().map(|given| given.id).collect();
        if let Err(error) = self.start_turn(live, Prompt::joined(prompts)) {
            tracing::error!(thread_id, "couldn't start the next turn: {error:#}");
        }
    }

    fn start_next_turn(self: &Arc<Self>, live: &mut Live, mut queued: Queued) -> anyhow::Result<()> {
        queued.programs = untold_programs(&self.store, &live.stored.thread.id, &queued)?;
        let prompt = prompt(&self.store, &live.stored.thread.id, &queued);
        live.save_queued(&self.store)?;
        if let Err(error) = self.go_on_with(live, &queued) {
            tracing::warn!("a thread goes on with what it ran, not what was picked: {error:#}");
        }
        self.note_handoff(live)?;
        live.append_queued(&self.store, queued)?;
        self.start_turn(live, prompt)
    }

    /// Notes in the transcript that the thread goes on in another continuation than its last turn
    /// ran in, with another agent or in another sessions folder, from the turn that starts now.
    fn note_handoff(&self, live: &mut Live) -> anyhow::Result<()> {
        let moved_by = std::mem::take(&mut live.moved_by);
        let thread = &live.stored.thread;
        let continuation = self.continuation(thread);
        let sessions = self.store.sessions(&thread.id)?;
        let model_of = |of: &Continuation| {
            sessions.iter().find(|(kept, _)| kept == of).and_then(|(_, session)| session.model.clone())
        };
        let Some((last, from)) = self.last_ran(thread, &sessions) else { return Ok(()) };
        if last == continuation {
            return Ok(());
        }
        let own = model_of(&continuation);
        let from = self.handoff_end(from.agent, model_of(&last).or(from.model), Some(&from.agent_account));
        let to = self.handoff_end(thread.agent, thread.model.clone().or(own), Some(&thread.agent_account));
        let waits_for_model = to.model.is_none();
        let item = live.new_item(new_id(), ItemKind::Handoff { from, to, by: moved_by });
        live.handoff_item = waits_for_model.then(|| item.id.clone());
        live.save(&self.store, item)
    }

    /// Where the thread's last turn ran and with what, whether or not its agent took it. The sessions
    /// tell it for a thread from before `last_run`, or once its account is gone.
    fn last_ran(&self, thread: &Thread, sessions: &[(Continuation, Session)]) -> Option<(Continuation, RunSettings)> {
        let accounts = self.agent_accounts();
        let known = |run: &&RunSettings| accounts.iter().any(|account| account.id == run.agent_account);
        if let Some(run) = thread.last_run.as_ref().filter(known) {
            let (agent, agent_account) = (run.agent, run.agent_account.clone());
            let ran = Thread { agent, agent_account, ..thread.clone() };
            return Some((self.continuation(&ran), run.clone()));
        }
        let ran = sessions.iter().filter_map(|(kept, session)| Some((kept, session, session.last_turn_at?)));
        let (last, session, _) = ran.max_by(|(_, _, one), (_, _, other)| one.total_cmp(other))?;
        let agent_account = session.account.clone().unwrap_or_default();
        Some((
            last.clone(),
            RunSettings { agent: last.agent, agent_account, model: session.model.clone(), effort: None },
        ))
    }

    fn handoff_end(&self, agent: Agent, model: Option<String>, account: Option<&str>) -> HandoffEnd {
        motile_protocol::models::handoff_end(&self.agent_accounts(), &self.models(), agent, model, account)
    }

    fn model_name(&self, agent: Agent, model: &str) -> Option<String> {
        motile_protocol::models::listed_name(&self.models(), agent, model)
    }

    /// What an agent the thread's agent started on its own runs on: the thread's account, and the
    /// model the tool call that started it names, or else the thread's.
    fn runs_on(&self, live: &Live, input: &str) -> RunsOn {
        let thread = &live.stored.thread;
        let account = self.account_of(thread);
        let input: serde_json::Value = serde_json::from_str(input).unwrap_or_default();
        let named = input["model"].as_str().filter(|model| !model.is_empty() && *model != "inherit");
        let listed = |alias: &str| {
            let alias = alias.to_ascii_lowercase();
            let models = self.models().into_iter().filter(|model| model.account == account.id);
            models
                .into_iter()
                .find(|model| model.id.contains(&alias) || model.name.to_ascii_lowercase().contains(&alias))
        };
        let model = match named {
            Some(alias) => listed(alias).map(|model| model.name).or_else(|| Some(alias.to_string())),
            None => thread.model.clone().or_else(|| live.session_model.clone()),
        };
        let model = model.map(|model| self.model_name(thread.agent, &model).unwrap_or(model));
        RunsOn { model, ..self.shown_account(&thread.id, &account) }
    }

    /// Gives the handoff that waited for it the model the new session runs.
    fn name_handoff(&self, live: &mut Live, model: &str) -> anyhow::Result<()> {
        let Some(item_id) = live.handoff_item.take() else { return Ok(()) };
        let Some(mut item) = self.store.item(&live.stored.thread.id, &item_id)? else { return Ok(()) };
        let ItemKind::Handoff { to, .. } = &mut item.kind else { return Ok(()) };
        let named = self.handoff_end(to.agent, Some(model.to_string()), None);
        *to = HandoffEnd { account: to.account.take(), gateway: to.gateway, pinned: to.pinned, ..named };
        item.rev = live.next_rev();
        live.save(&self.store, item)
    }

    fn after_turn(self: &Arc<Self>, live: &mut Live) {
        self.search_files_soon(live);
        self.follow_worktree_branch(live);
        // `gh pr merge --auto` returns before it merges.
        if std::mem::take(&mut live.ended_pull_request) {
            let ended = PullRequestCommands { ended: true, ..PullRequestCommands::default() };
            tokio::spawn(self.clone().follow_pull_request_commands(live.stored.thread.id.clone(), ended));
        }
        self.answer_askers(live);
        self.save_memory_if_full(live);
        self.start_due_routine(live);
        self.go_on_in_group(live);
        self.move_if_idle(live);
        if let Err(error) = self.send_back_programs(live) {
            tracing::error!(thread_id = live.stored.thread.id, "couldn't send programs back to be fixed: {error:#}");
        }
        if std::mem::take(&mut live.title_needs_refinement) && live.stored.title_source == TitleSource::Placeholder {
            tokio::spawn(self.clone().title_from_transcript(live.stored.thread.id.clone()));
        }
        // The turn may have switched branches, or made the project an icon. Waited for apart, so
        // that the thread isn't held while the projects are.
        let thread = &live.stored.thread;
        let (hub, project_id, path) = (self.clone(), thread.project_id.clone(), thread.cwd.clone());
        tokio::spawn(async move {
            {
                let projects = hub.projects.lock().await;
                if !projects.iter().any(|project| project.id == project_id) {
                    return;
                }
                hub.announce_projects(&projects);
            }
            hub.refresh_icon_soon(&project_id);
            hub.read_git(&path, false).await;
        });
    }

    /// Searches by name, apart, for the files the turn's replies name that weren't where they said.
    fn search_files_soon(self: &Arc<Self>, live: &Live) {
        let unfound = live.unfound_files();
        if unfound.is_empty() {
            return;
        }
        let worked_in = live.worked_in();
        let thread = &live.stored.thread;
        let (hub, thread_id, project_id, folder) =
            (self.clone(), thread.id.clone(), thread.project_id.clone(), thread.cwd.clone());
        tokio::spawn(async move {
            if let Err(error) = hub.search_files(&thread_id, &project_id, &folder, &worked_in, unfound).await {
                tracing::warn!(thread_id, "couldn't search for the files a reply names: {error:#}");
            }
        });
    }

    async fn search_files(
        &self,
        thread_id: &str,
        project_id: &str,
        folder: &str,
        worked_in: &[PathBuf],
        unfound: Vec<(String, Vec<String>)>,
    ) -> anyhow::Result<()> {
        let projects = self.projects.lock().await;
        let others = projects.iter().filter(|project| {
            project.id != project_id && project.path != folder && Path::new(&project.path) != self.no_project_folder
        });
        let projects: Vec<String> = others.map(|project| project.path.clone()).collect();
        let search = reply_files::Search {
            folder,
            projects,
            worked_in,
            readable: &self.readable,
            listings: &self.listings,
            environment: &self.environment,
        };
        let names: Vec<String> = unfound.iter().flat_map(|(_, names)| names.iter().cloned()).collect();
        let found = search.find(&names).await;
        if found.is_empty() {
            return Ok(());
        }
        let Some(mut live) = self.live(thread_id).await else { return Ok(()) };
        for (item_id, names) in unfound {
            let files: Vec<PointedFile> = names
                .into_iter()
                .filter_map(|named| Some(PointedFile { path: found.get(&named)?.clone(), named }))
                .collect();
            if !files.is_empty() {
                live.add_files(&self.store, &item_id, files)?;
            }
        }
        Ok(())
    }

    /// Asks the agent to fix the programs of the turn that just ended that the clients can't draw
    /// whole, unless the usage limit ended it. A group chat's member is asked in its round.
    fn send_back_programs(self: &Arc<Self>, live: &mut Live) -> anyhow::Result<()> {
        if live.stored.group_id.is_some() {
            return Ok(());
        }
        let Some((notice, text)) = self.repair_of(live)? else { return Ok(()) };
        self.tell(live, notice, text)
    }

    /// What asks the agent of the turn that just ended to fix its programs, if it has to.
    fn repair_of(&self, live: &mut Live) -> anyhow::Result<Option<(AgentNotice, String)>> {
        if live.limited() {
            return Ok(None);
        }
        live.flush(&self.store)?;
        let thread = &live.stored.thread;
        let Some(repair) = ui::repair(&self.store.program_items(&thread.id)?) else { return Ok(None) };
        let notice = AgentNotice {
            thread_id: thread.id.clone(),
            title: "Program errors".to_string(),
            event: NoticeEvent::Failed,
            agent: thread.agent,
            summary: Some(repair.summary),
            repair: true,
            server: None,
            journal_only: false,
            bot: None,
            chain: Vec::new(),
        };
        Ok(Some((notice, repair.text)))
    }
}

impl Live {
    fn new(
        stored: StoredThread,
        media: MediaStore,
        readable: Readable,
        highlighted: broadcast::Sender<Highlighted>,
    ) -> Self {
        Self {
            stored,
            media,
            readable,
            highlighted,
            upcoming: Vec::new(),
            writing: None,
            open: HashMap::new(),
            unsaved: HashSet::new(),
            printed: watch::Sender::new(()),
            unprinted: HashMap::new(),
            last_flush: Instant::now(),
            held: HashMap::new(),
            last_delivery: None,
            activity: Activity::default(),
            updates: None,
            parent: None,
            run: None,
            let_go_of: Vec::new(),
            preparing: None,
            ended: None,
            reading_changes: None,
            unmarked: None,
            mark: None,
            stopped_by: Actor::Unknown,
            moved_by: Actor::Unknown,
            queued: Vec::new(),
            given: Vec::new(),
            repeated: Vec::new(),
            title_needs_refinement: false,
            ended_pull_request: false,
            cost_usd: None,
            last_message_seq: None,
            turn: None,
            retry: None,
            fork_from: None,
            mcp_token: None,
            told_ask: None,
            told_limit: false,
            askers: Vec::new(),
            asked_through: Vec::new(),
            answers: Vec::new(),
            limited_at: None,
            context: None,
            compaction: None,
            tools: None,
            deleted: false,
            server_asks: HashMap::new(),
            unanswered: Vec::new(),
            tally: None,
            quiet: None,
            routine: None,
            members: None,
            memory: None,
            memory_turn: None,
            session_model: None,
            handoff_item: None,
            skills: Vec::new(),
        }
    }

    fn next_rev(&mut self) -> u64 {
        self.stored.thread.rev += 1;
        self.stored.thread.rev
    }

    /// How many tool calls of its own the transcript has, counted once.
    fn tool_count(&mut self, store: &Store) -> rusqlite::Result<u64> {
        if let Some(tools) = self.tools {
            return Ok(tools);
        }
        let tools = store.tool_count(&self.stored.thread.id)?;
        self.tools = Some(tools);
        Ok(tools)
    }

    /// Keeps the user's answers on the call that asked the questions, so that the transcript shows
    /// them whatever the agent says back. Codex has no item for its questions; they get one here.
    fn keep_answers(
        &mut self,
        store: &Store,
        approval: &Approval,
        allow: bool,
        answers: &HashMap<String, String>,
        by: Actor,
    ) -> anyhow::Result<()> {
        let mut input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
        let waiting: Vec<&ToolCall> = self
            .open
            .values()
            .filter_map(|item| match &item.kind {
                ItemKind::Tool { call } if call.name == QUESTION_TOOL && call.status == ToolStatus::Running => {
                    Some(call)
                }
                _ => None,
            })
            .collect();
        let same = |call: &&&ToolCall| {
            serde_json::from_str::<Value>(&call.input).is_ok_and(|asked| asked["questions"] == input["questions"])
        };
        let asked = waiting.iter().find(same).or(waiting.first()).map(|call| (*call).clone());
        let status = if allow { ToolStatus::Succeeded } else { ToolStatus::Failed };
        let mut call = asked.unwrap_or_else(|| ToolCall {
            id: approval.id.clone(),
            name: QUESTION_TOOL.to_string(),
            input: String::new(),
            output: None,
            status,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        });
        if allow {
            input["answers"] = serde_json::json!(answers);
        }
        call.input = input.to_string();
        call.decided_by = by;
        self.upsert(store, call.id.clone(), ItemKind::Tool { call })
    }

    /// Keeps who allowed or refused a tool call, or the plan, on the call the agent asked for: the
    /// latest of the turn by that tool with that input. A call the turn has no item of keeps nothing.
    fn keep_decision(&mut self, store: &Store, approval: &Approval, by: Actor) -> anyhow::Result<()> {
        let asked: Value = serde_json::from_str(&approval.input).unwrap_or_default();
        let same = |call: &ToolCall| {
            let input = serde_json::from_str::<Value>(&call.input).unwrap_or_default();
            call.name == approval.tool_name && (approval.tool_name == PLAN_TOOL || input == asked)
        };
        let mut calls: Vec<&Item> = self.open.values().collect();
        calls.sort_by_key(|item| std::cmp::Reverse(item.seq));
        let found = calls.into_iter().find_map(|item| match &item.kind {
            ItemKind::Tool { call } if same(call) && call.decided_by.is_unknown() => Some(call.clone()),
            _ => None,
        });
        let Some(mut call) = found else { return Ok(()) };
        call.decided_by = by;
        self.upsert(store, call.id.clone(), ItemKind::Tool { call })
    }

    fn tool_call(&self, id: &str) -> Option<ToolCall> {
        match &self.open.get(id)?.kind {
            ItemKind::Tool { call } => Some(call.clone()),
            _ => None,
        }
    }

    fn activity(&self) -> Activity {
        let running = self.stored.thread.run_settings();
        let shown = |queued: &Queued| {
            let switches = queued.runs_with.as_ref().is_some_and(|picked| picked.switches_from(&running));
            Queued { switches_to: queued.switches_to.clone().filter(|_| switches), ..queued.clone() }
        };
        Activity { queued: self.queued.iter().map(shown).collect(), context: self.context, ..self.activity.clone() }
    }

    fn subscribe(&mut self) -> broadcast::Receiver<Arc<Message>> {
        self.updates.get_or_insert_with(|| broadcast::channel(UPDATES_BUFFER).0).subscribe()
    }

    /// Sends to the clients that have the thread open, and lets go of the channel once none do.
    fn publish(&mut self, message: Message) {
        let Some(updates) = &self.updates else { return };
        if updates.send(Arc::new(message)).is_err() {
            self.updates = None;
        }
    }

    fn send_activity(&mut self) {
        if self.updates.is_none() {
            return;
        }
        self.publish(Message::Activity { activity: self.activity() });
    }

    fn save_queued(&self, store: &Store) -> rusqlite::Result<()> {
        store.save_queued(&self.stored.thread.id, &self.queued)
    }

    fn queued_index(&self, message_id: &str) -> anyhow::Result<usize> {
        let index = self.queued.iter().position(|queued| queued.id == message_id);
        index.context("That message is no longer waiting.")
    }

    /// The agent reached its usage limit and hasn't worked since.
    fn limited(&self) -> bool {
        matches!(self.stored.thread.interruption, Some(Interruption::Limit { .. }))
    }

    /// Ends what the agent was doing when the server stopped, as the transcript shows it: a turn
    /// it was in the middle of, or a watch.
    fn recover(&mut self, store: &Store) -> anyhow::Result<()> {
        let thread = &self.stored.thread;
        let (running, monitoring) = (thread.running, thread.monitoring);
        if !running && !monitoring {
            return Ok(());
        }
        if running {
            let items = store.items_since(&thread.id, 0)?;
            let working = items.iter().filter(|item| matches!(&item.kind, ItemKind::Tool { call } if works(call)));
            self.open = working.map(|item| (item.id.clone(), item.clone())).collect();
            self.cut_off_tools(store, true)?;
            self.open.clear();
            let message = RESTARTED.to_string();
            self.append(store, ItemKind::Error { message, sign_in: None })?;
            let started =
                items.iter().rev().find(|item| matches!(item.kind, ItemKind::User { .. } | ItemKind::Notice { .. }));
            let started_at = started.map_or_else(now, |item| item.created_at);
            self.tally = Some(Tally::new(TurnStarter::Other, None, started_at));
            let summary = TurnSummary { is_error: true, ..TurnSummary::default() };
            self.end_turn_as(store, summary, Some(TurnOutcome::Restart))?;
            self.ended = None;
        }
        let thread = &mut self.stored.thread;
        thread.running = false;
        thread.monitoring = false;
        thread.needs_approval = false;
        thread.asking = None;
        thread.interruption = Some(Interruption::Restart);
        if running {
            thread.turn_ended_at = Some(now());
        }
        finish(thread, true);
        store.save_thread(&self.stored)?;
        Ok(())
    }

    /// The process was stopped and hasn't ended yet.
    fn stopping(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.resting.is_none() && run.interrupted.load(Ordering::Relaxed))
    }

    /// Whether the turn goes on with a message it was given and hasn't taken yet. Once stopped, only
    /// Antigravity's does: it still answers each message, while Claude Code ends the turn just once.
    fn goes_on_with_given(&self) -> bool {
        let answers_each = self.stored.thread.agent == Agent::Antigravity;
        !self.given.is_empty() && (answers_each || !self.stopping())
    }

    /// Whether the thread moves to another server as soon as its turn ends.
    fn moves_next(&self) -> bool {
        self.stored.thread.moving.as_ref().is_some_and(|moving| !moving.under_way)
    }

    /// Puts the messages that wait for the agent in the transcript, for it to answer where the
    /// thread moves to.
    fn take_messages_along(&mut self, store: &Store) -> anyhow::Result<()> {
        self.unanswered = std::mem::take(&mut self.given);
        let queued = std::mem::take(&mut self.queued);
        self.save_queued(store)?;
        for mut queued in queued {
            queued.programs = untold_programs(store, &self.stored.thread.id, &queued)?;
            self.unanswered.push(queued.clone());
            self.append_queued(store, queued)?;
        }
        Ok(())
    }

    /// The first message that waits for the idle process, unless that still has one to take or waits
    /// for an answer itself.
    fn next_to_give(&self) -> Option<usize> {
        // A group chat's next message waits for every member to answer the one before.
        let group = self.stored.group_id.is_some();
        if group || !self.given.is_empty() || !self.activity.approvals.is_empty() || self.limited() {
            return None;
        }
        self.queued.iter().position(|queued| !queued.held)
    }

    /// Whether another agent, account or model answers the message than the thread runs, or one with
    /// another context window, which the process can't take it for: one whose turn is over (`idle`)
    /// can still change its model.
    fn waits_to_switch(&self, message: &Queued, idle: bool) -> bool {
        let running = self.stored.thread.run_settings();
        let picked = message.runs_with.as_ref().unwrap_or(&running);
        let moves = picked.agent_account != running.agent_account;
        moves || self.has_other_window(picked) || (!idle && picked.switches_from(&running))
    }

    /// Whether the process runs with another context window than `settings` ask for.
    fn has_other_window(&self, settings: &RunSettings) -> bool {
        let asked = window_of(settings.agent, settings.model.as_deref());
        self.run.as_ref().is_some_and(|run| run.window != asked)
    }

    /// Writes a prompt to the agent's process, with the thread's settings. `false` when it takes
    /// none.
    fn write_prompt(&mut self, prompt: &Prompt, id: &str) -> bool {
        let prompt = &self.noted(prompt.clone());
        let thread = &self.stored.thread;
        let model = thread.model.as_deref().or(self.session_model.as_deref());
        let settings = Settings { model, effort: thread.effort.as_deref(), access: thread.access };
        if thread.agent == Agent::Claude && !self.write(claude::access_line(thread.access)) {
            return false;
        }
        let line = agents::input(thread.agent, self.stored.session_id.as_deref(), prompt, &self.skills, id, settings);
        line.is_some_and(|line| self.write(line))
    }

    /// Writes the queued message to the idle process, which starts its next turn with it.
    /// `false` when it takes no more.
    fn give(&mut self, store: &Store, index: usize) -> anyhow::Result<bool> {
        self.note_skills(&self.queued[index].skills.clone());
        self.queued[index].programs = untold_programs(store, &self.stored.thread.id, &self.queued[index])?;
        let queued = &self.queued[index];
        let (prompt, id) = (prompt(store, &self.stored.thread.id, queued), queued.id.clone());
        let (prompt, memory) = self.give_memory(store, prompt);
        if !self.write_prompt(&prompt, &id) {
            return Ok(false);
        }
        self.begin_memory_turn(memory);
        self.note_given(store, index)?;
        Ok(true)
    }

    /// Whether the turn that runs takes messages: Codex's does once its id is known, and
    /// Antigravity's once it works on its prompt, except while it waits for the user.
    fn takes_messages(&self) -> bool {
        let Some(run) = &self.run else { return false };
        match self.stored.thread.agent {
            Agent::Claude => true,
            Agent::Codex => self.stored.session_id.is_some() && run.turn_id.is_some(),
            Agent::OpenCode => self.stored.session_id.is_some(),
            Agent::Antigravity => run.steerable && self.activity.approvals.is_empty(),
        }
    }

    fn compacts(&self, index: usize) -> bool {
        agents::compacts(&self.queued[index].text, &self.queued[index].attachments)
    }

    /// Leaves a queued message to go by itself, as soon as the agent can take it.
    fn let_wait(&mut self, store: &Store, index: usize) -> anyhow::Result<()> {
        self.queued[index].held = false;
        self.save_queued(store)?;
        self.send_activity();
        Ok(())
    }

    /// Writes the queued message to the turn that runs, which takes it at once. `false` when the
    /// agent can't take it; one the turn takes later `steers` it then.
    fn steer(&mut self, store: &Store, index: usize) -> anyhow::Result<bool> {
        // Compacting summarizes a conversation that has stopped, so it waits for the turn to end.
        if self.compacts(index) {
            return Ok(false);
        }
        self.queued[index].steers = !self.takes_messages();
        if self.queued[index].steers {
            return Ok(false);
        }
        self.note_skills(&self.queued[index].skills.clone());
        self.queued[index].programs = untold_programs(store, &self.stored.thread.id, &self.queued[index])?;
        let queued = &self.queued[index];
        let (prompt, id) = (prompt(store, &self.stored.thread.id, queued), queued.id.clone());
        let prompt = self.noted(prompt);
        let thread = &self.stored.thread;
        let turn_id = self.run.as_ref().and_then(|run| run.turn_id.as_deref());
        let session_id = self.stored.session_id.as_deref();
        let line = agents::steer(thread.agent, session_id, turn_id, &prompt, &self.skills, &id);
        if !line.is_some_and(|line| self.write(line)) {
            return Ok(false);
        }
        self.note_given(store, index)?;
        Ok(true)
    }

    /// Moves a message the agent was given from the queue into the transcript. Done after it was
    /// written, so that a crash between the two tells the agent twice rather than never.
    fn note_given(&mut self, store: &Store, index: usize) -> anyhow::Result<()> {
        let queued = self.queued.remove(index);
        self.save_queued(store)?;
        self.append_queued(store, queued.clone())?;
        self.given.push(queued);
        self.send_activity();
        Ok(())
    }

    /// Whether an agent still works in its folder: a turn, a watch, or a process that neither
    /// rests nor is on its way out.
    fn works(&self) -> bool {
        let thread = &self.stored.thread;
        let alive = self.run.as_ref().is_some_and(|run| run.resting.is_none() && run.input.is_some());
        thread.running || thread.monitoring || self.preparing.is_some() || alive
    }

    /// Whether the agent works on the thread, or is about to.
    fn busy(&self) -> bool {
        self.preparing.is_some() || self.run.as_ref().is_some_and(|run| run.resting.is_none())
    }

    /// The prompt, after what the process is to be told first of the computer use it got since it
    /// started. One that stands alone leaves it for the next prompt to follow.
    fn noted(&mut self, prompt: Prompt) -> Prompt {
        let stands_alone = prompt.stands_alone(self.stored.thread.agent);
        let Some(run) = self.run.as_mut().filter(|run| !run.instructed && !stands_alone) else {
            return prompt;
        };
        let Some(driver) = run.mcp.as_ref().and_then(|mcp| mcp.computer_use.as_ref()) else {
            return prompt;
        };
        let note = crate::computer_use::note(driver);
        run.instructed = true;
        prompt.after_note(&note)
    }

    /// Lets the resting process go: its stdin closes and it exits. The next turn starts a new one.
    fn let_go(&mut self) {
        self.let_go_of.retain(|ending| !*ending.ended.borrow());
        let Some(run) = self.run.take_if(|run| run.resting.is_some()) else { return };
        self.let_go_of.push(Ending { runner: run.runner, ended: run.ended });
    }

    /// Lets its resting process go and gives the processes that may still work in its folder:
    /// those it let go and one whose turn ended on its way out, its stdin closed.
    fn let_go_of_processes(&mut self) -> Vec<Ending> {
        self.let_go();
        let mut ending = std::mem::take(&mut self.let_go_of);
        if let Some(run) = self.run.as_ref().filter(|run| run.received_result && run.input.is_none()) {
            ending.push(Ending { runner: run.runner.clone(), ended: run.ended.clone() });
        }
        ending
    }

    /// Writes a line to the process's stdin. `false` when it takes no more.
    fn write(&self, line: String) -> bool {
        let input = self.run.as_ref().and_then(|run| run.input.as_ref());
        input.is_some_and(|input| input.send(line).is_ok())
    }

    fn tool_input(&mut self, store: &Store, id: String, name: String, input: String) -> anyhow::Result<()> {
        let mut call = self.tool_call(&id).unwrap_or_else(|| new_tool_call(id.clone(), name));
        call.input = input;
        self.upsert(store, id, ItemKind::Tool { call })
    }

    fn tool_result(&mut self, store: &Store, id: String, output: String, is_error: bool) -> anyhow::Result<()> {
        let Some(mut call) = self.tool_call(&id) else { return Ok(()) };
        call.output = Some(output);
        call.status = if is_error { ToolStatus::Failed } else { ToolStatus::Succeeded };
        self.upsert(store, id, ItemKind::Tool { call })
    }

    fn tool_exit(&mut self, id: &str, code: i32) {
        if let Some(Item { kind: ItemKind::Tool { call }, .. }) = self.open.get_mut(id) {
            call.exit_code = Some(code);
        }
    }

    /// Takes in what a running tool call printed, for those that watch it. It is stored with the call,
    /// once that ends.
    fn tool_output(&mut self, id: &str, text: &str) {
        let Some(Item { kind: ItemKind::Tool { call }, .. }) = self.open.get_mut(id) else { return };
        if call.status != ToolStatus::Running {
            return;
        }
        let output = call.output.get_or_insert_default();
        output.push_str(text);
        if output.len() > MOST_PRINTED {
            let dropped = output.ceil_char_boundary(output.len() - MOST_PRINTED / 2);
            output.drain(..dropped);
            *self.unprinted.entry(id.to_string()).or_default() += dropped;
        }
        self.printed.send_modify(|_| {});
    }

    /// Keeps the images a tool call's result showed the agent, which its row shows.
    fn tool_images(&mut self, store: &Store, id: String, images: Vec<ToolImage>) -> anyhow::Result<()> {
        let Some(call) = self.tool_call(&id) else { return Ok(()) };
        let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
        let read = input["file_path"].as_str().filter(|_| images.len() == 1);
        let mut kept: Vec<Media> = Vec::new();
        for image in &images {
            let media = match image {
                ToolImage::Data(bytes) => self
                    .media
                    .keep_shown(bytes, kept.len() + 1)?
                    .map(|media| Media { src: read.map_or(media.src, String::from), ..media }),
                ToolImage::File(path) => self.media.capture_image(path, &self.stored.thread.cwd),
            };
            kept.extend(media);
        }
        let Some(item) = self.open.get_mut(&id) else { return Ok(()) };
        kept.retain(|media| !item.media.iter().any(|known| known.id == media.id));
        if kept.is_empty() {
            return Ok(());
        }
        for media in &kept {
            store.save_media(&self.stored.thread.id, &media.id)?;
        }
        item.media.extend(kept);
        self.upsert(store, id, ItemKind::Tool { call })
    }

    /// Adds what an agent the thread's agent started said or did to that agent's transcript.
    fn add_from_subagent(&mut self, store: &Store, event: AgentEvent) -> anyhow::Result<()> {
        match event {
            AgentEvent::Text { id, text } if !text.is_empty() => self.upsert(store, id, ItemKind::Assistant { text }),
            AgentEvent::ThinkingText { id, text } => self.upsert(store, id, ItemKind::Thinking { text }),
            AgentEvent::ToolInput { id, name, input } => self.tool_input(store, id, name, input),
            AgentEvent::ToolResult { id, output, is_error } => self.tool_result(store, id, output, is_error),
            AgentEvent::ToolOutput { id, text } => {
                self.tool_output(&id, &text);
                Ok(())
            }
            AgentEvent::ToolExit { id, code } => {
                self.tool_exit(&id, code);
                Ok(())
            }
            AgentEvent::ToolImages { id, images } => self.tool_images(store, id, images),
            AgentEvent::Tool { call } => self.upsert(store, call.id.clone(), ItemKind::Tool { call: *call }),
            _ => Ok(()),
        }
    }

    /// Lets the turn change a stored item again, as an agent an earlier process started is changed
    /// when a message brings it back.
    fn reopen(&mut self, store: &Store, id: &str) -> anyhow::Result<()> {
        if self.open.contains_key(id) {
            return Ok(());
        }
        if let Some(item) = store.item(&self.stored.thread.id, id)? {
            self.open.insert(id.to_string(), item);
        }
        Ok(())
    }

    /// Has the row of the session's last compaction show how large the request after it was: what the
    /// agent says itself is an estimate, and Claude Code's leaves out what every request starts with.
    fn size_compaction(&mut self, store: &Store, after: u64) -> anyhow::Result<()> {
        let session_id = self.stored.session_id.as_deref();
        let compaction = self.compaction.take_if(|(session, _)| session_id == Some(session.as_str()));
        let Some((_, id)) = compaction else { return Ok(()) };
        self.reopen(store, &id)?;
        let Some(ItemKind::Compaction { before, .. }) = self.open.get(&id).map(|item| &item.kind) else {
            return Ok(());
        };
        let compacted = ItemKind::Compaction { before: *before, after: Some(after) };
        self.upsert(store, id, compacted)
    }

    /// Notes how far the agent is that the tool call started.
    fn update_subagent(&mut self, store: &Store, tool_id: &str, update: Subagent) -> anyhow::Result<()> {
        let Some(mut call) = self.tool_call(tool_id) else { return Ok(()) };
        let agent = match call.agent.take() {
            Some(known) => Subagent {
                kind: update.kind.or(known.kind),
                status: update.status,
                progress: update.progress.or(known.progress),
                result: update.result.or(known.result),
                tokens: update.tokens.or(known.tokens),
                tool_uses: update.tool_uses.or(known.tool_uses),
                duration_ms: update.duration_ms.or(known.duration_ms),
                cost_usd: update.cost_usd.or(known.cost_usd),
                workflow: update.workflow.or(known.workflow),
                runs_on: update.runs_on.or(known.runs_on),
                waits: update.waits,
                stopped: update.stopped,
                limited: update.limited,
            },
            None => update,
        };
        call.agent = Some(agent);
        self.upsert(store, tool_id.to_string(), ItemKind::Tool { call })
    }

    fn set_thinking(&mut self, thinking: bool) {
        if self.activity.thinking == thinking {
            return;
        }
        self.activity.thinking = thinking;
        self.send_activity();
    }

    /// An agent may say several times that it still compacts, which goes on counting from the first.
    fn set_compacting(&mut self, compacting: bool) {
        if self.activity.compacting == compacting {
            return;
        }
        self.activity.compacting = compacting;
        self.activity.compacting_since = compacting.then(now);
        self.send_activity();
    }

    /// Adds an item that won't change again.
    fn append(&mut self, store: &Store, kind: ItemKind) -> anyhow::Result<()> {
        let item = self.new_item(new_id(), kind);
        self.save(store, item)
    }

    /// Keeps the item and sends it to everyone with the thread open.
    fn save(&mut self, store: &Store, item: Item) -> anyhow::Result<()> {
        store.save_item(&self.stored.thread.id, &item)?;
        self.publish(Message::Items { items: vec![item] });
        Ok(())
    }

    /// Adds the item that ends a turn. What the turn changed joins it once that has been read.
    fn end_turn(&mut self, store: &Store, summary: TurnSummary) -> anyhow::Result<()> {
        self.end_turn_as(store, summary, None)
    }

    /// `end_turn`, kept as ending with `outcome` in place of what the summary says.
    fn end_turn_as(
        &mut self,
        store: &Store,
        mut summary: TurnSummary,
        outcome: Option<TurnOutcome>,
    ) -> anyhow::Result<()> {
        let stopped_by = std::mem::take(&mut self.stopped_by);
        if summary.stopped {
            summary.stopped_by = stopped_by;
        }
        let limited = matches!(self.stored.thread.interruption, Some(Interruption::Limit { .. }));
        let outcome = outcome.unwrap_or(match () {
            _ if summary.stopped => TurnOutcome::Stopped,
            _ if limited => TurnOutcome::Limit,
            _ if summary.is_error => TurnOutcome::Failed,
            _ => TurnOutcome::Done,
        });
        if outcome == TurnOutcome::Done {
            self.highlight_rest(store)?;
        }
        let item = self.new_item(new_id(), ItemKind::TurnEnd { summary });
        store.save_item(&self.stored.thread.id, &item)?;
        self.ended = Some(item.id.clone());
        self.unmarked = Some(item.id.clone());
        self.note_unmerged(store)?;
        self.keep_turn(store, item.id.clone(), outcome);
        self.publish(Message::Items { items: vec![item] });
        Ok(())
    }

    /// Keeps what the turn that ran did, as ending now with `outcome`.
    fn keep_turn(&mut self, store: &Store, id: String, outcome: TurnOutcome) {
        self.upcoming.clear();
        self.writing = None;
        self.note_answers(store, outcome);
        self.end_memory_turn(store, outcome);
        self.keep_for_journal(store, &id, outcome);
        let started = self.run.as_ref().map(|run| now() - run.started.elapsed().as_secs_f64());
        let tally =
            self.tally.take().unwrap_or_else(|| Tally::new(TurnStarter::Server, None, started.unwrap_or_else(now)));
        let thread = &self.stored.thread;
        let model = self.session_model.as_deref().or(thread.model.as_deref()).unwrap_or_default();
        let turn = tally.record(id, thread, model, outcome, now());
        if let Err(error) = store.save_turn(&turn) {
            tracing::warn!(thread_id = thread.id, "couldn't keep a turn: {error:#}");
        }
        if let Err(error) = self.end_quiet_turn(store, outcome) {
            tracing::error!(thread_id = self.stored.thread.id, "couldn't note a bot's saved memory: {error:#}");
        }
        if let Err(error) = self.end_routine_run(store, outcome) {
            tracing::error!(thread_id = self.stored.thread.id, "couldn't note the end of a routine's run: {error:#}");
        }
        self.end_member_turn(outcome);
    }

    /// Keeps how the turn of an agent another started ended, read as it ends, until the journal of
    /// the bot that started it has it. A turn cut by a usage limit or a restart goes on later.
    fn keep_for_journal(&self, store: &Store, turn_id: &str, outcome: TurnOutcome) {
        let settles = matches!(outcome, TurnOutcome::Done | TurnOutcome::Failed | TurnOutcome::Stopped);
        let thread = &self.stored.thread;
        if !settles || (thread.started_from().is_none() && self.stored.started_on.is_none()) {
            return;
        }
        let kept = children::ended(store, &thread.id).and_then(|ended| {
            let (status, summary) = match ended.status {
                children::Status::Finished => ("finished", ended.reply),
                children::Status::Failed => ("failed", ended.error),
                _ => ("stopped", None),
            };
            let summary = summary.map(|summary| summary.chars().take(2000).collect());
            let pending = crate::bot_memory::Pending {
                thread_id: thread.id.clone(),
                turn_id: turn_id.to_string(),
                status: status.to_string(),
                summary,
                ended_at: now(),
            };
            store.add_pending_journal(&pending)
        });
        if let Err(error) = kept {
            tracing::warn!(thread_id = thread.id, "couldn't keep how a turn ended for a journal: {error:#}");
        }
    }

    /// Notes whether the turn waits for the user now.
    fn note_waiting(&mut self) {
        let waiting = !self.activity.approvals.is_empty();
        if let Some(tally) = &mut self.tally {
            tally.waits(waiting, now());
        }
    }

    fn set_changes(&mut self, store: &Store, item_id: &str, changes: TurnChanges) -> anyhow::Result<()> {
        let Some(mut item) = store.item(&self.stored.thread.id, item_id)? else { return Ok(()) };
        let ItemKind::TurnEnd { summary } = &mut item.kind else { return Ok(()) };
        summary.changes = Some(changes);
        item.rev = self.next_rev();
        store.save_item(&self.stored.thread.id, &item)?;
        self.publish(Message::Items { items: vec![item] });
        Ok(())
    }

    /// Adds to the message the copies of its attached files that it doesn't hold yet.
    fn keep_attached_media(&mut self, store: &Store, item_id: &str, kept: Vec<Media>) -> anyhow::Result<()> {
        let Some(mut item) = store.item(&self.stored.thread.id, item_id)? else { return Ok(()) };
        let new: Vec<Media> =
            kept.into_iter().filter(|media| !item.media.iter().any(|held| held.src == media.src)).collect();
        if new.is_empty() {
            return Ok(());
        }
        for id in new.iter().flat_map(|media| std::iter::once(&media.id).chain(&media.poster)) {
            store.save_media(&self.stored.thread.id, id)?;
        }
        item.media.extend(new);
        item.rev = self.next_rev();
        self.save(store, item)
    }

    fn item(&self, store: &Store, item_id: &str) -> anyhow::Result<Option<Item>> {
        Ok(match self.open.get(item_id) {
            Some(item) => Some(item.clone()),
            None => store.item(&self.stored.thread.id, item_id)?,
        })
    }

    /// Saves an item changed in place, whether the running turn may still change it or not.
    fn replace(&mut self, store: &Store, mut item: Item) -> anyhow::Result<()> {
        item.rev = self.next_rev();
        if let Some(open) = self.open.get_mut(&item.id) {
            open.clone_from(&item);
            self.unsaved.remove(&item.id);
        }
        self.save(store, item)
    }

    fn set_ui(&mut self, store: &Store, item_id: &str, block: u32, state: Value) -> anyhow::Result<()> {
        let mut item = self.item(store, item_id)?.context("That reply is no longer in the thread.")?;
        if item.program_text().is_none() {
            bail!("Only what an agent shows the user has programs.");
        }
        match state {
            Value::Null => item.ui.remove(&block),
            state => item.ui.insert(block, state),
        };
        self.replace(store, item)
    }

    /// Adds a message to the transcript, as the user's message with the images and videos attached
    /// to it, or as the notice it is. A queued message keeps its id, so that the client can tell
    /// which waiting row it replaces.
    fn append_queued(&mut self, store: &Store, queued: Queued) -> anyhow::Result<()> {
        self.take_asked(store, &queued.id, &queued.text, queued.notice.as_ref());
        match &mut self.tally {
            Some(tally) => tally.steered(),
            None => self.tally = Some(Tally::new(starter_of(&queued), queued.by.device_key(), now())),
        }
        let Queued { id, text, attachments, media, skills, notice, context, programs, by, side_chats, .. } = queued;
        let item = match notice {
            Some(notice) => self.new_item(id, ItemKind::Notice { notice, text }),
            None => {
                self.note_skills(&skills);
                self.stored.thread.user_messages += 1;
                let kind = ItemKind::User { text, attachments, skills, context, programs, by, side_chats };
                Item { media, ..self.new_item(id, kind) }
            }
        };
        self.last_message_seq = Some(item.seq);
        self.save(store, item)
    }

    /// Changes a tool call of the transcript, whether the running turn may still change it or not.
    /// `change` says whether it changed anything.
    fn change_tool(
        &mut self,
        store: &Store,
        tool_id: &str,
        change: impl FnOnce(&mut ToolCall) -> bool,
    ) -> anyhow::Result<()> {
        if let Some(mut call) = self.tool_call(tool_id) {
            if !change(&mut call) {
                return Ok(());
            }
            return self.upsert(store, tool_id.to_string(), ItemKind::Tool { call });
        }
        let Some(mut item) = store.item(&self.stored.thread.id, tool_id)? else { return Ok(()) };
        let ItemKind::Tool { call } = &mut item.kind else { return Ok(()) };
        if !change(call) {
            return Ok(());
        }
        item.rev = self.next_rev();
        self.save(store, item)
    }

    /// Makes another thread's transcript the beginning of this one's, which its agent is then told
    /// as the thread's history.
    fn take_history(&mut self, store: &Store, items: Vec<Item>) -> anyhow::Result<()> {
        self.tools = None;
        let mut taken = Vec::with_capacity(items.len());
        for item in items {
            let seq = self.stored.next_seq;
            self.stored.next_seq += 1;
            let item = Item { seq, rev: self.next_rev(), ..item };
            store.save_item(&self.stored.thread.id, &item)?;
            for id in item.media_ids() {
                store.save_media(&self.stored.thread.id, id)?;
            }
            if item.parent.is_none() && matches!(item.kind, ItemKind::User { .. }) {
                self.stored.thread.user_messages += 1;
            }
            taken.push(item);
        }
        self.publish(Message::Items { items: taken });
        Ok(())
    }

    fn note_skills(&mut self, skills: &[SkillMention]) {
        let new: Vec<SkillMention> = skills.iter().filter(|skill| !self.skills.contains(skill)).cloned().collect();
        self.skills.extend(new);
    }

    fn new_item(&mut self, id: String, kind: ItemKind) -> Item {
        let seq = self.stored.next_seq;
        self.stored.next_seq += 1;
        let parent = self.parent.clone().or_else(|| self.quiet.as_ref().and_then(bots::Quiet::parent));
        if parent.is_none()
            && matches!(kind, ItemKind::Tool { .. })
            && let Some(tools) = &mut self.tools
        {
            *tools += 1;
        }
        Item {
            id,
            seq,
            rev: self.next_rev(),
            created_at: now(),
            media: Vec::new(),
            files: Vec::new(),
            parent,
            actor: self.actor(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind,
        }
    }

    /// Adds the item, or replaces what the running turn said about it before.
    fn upsert(&mut self, store: &Store, id: String, kind: ItemKind) -> anyhow::Result<()> {
        let rev = self.next_rev();
        let mut item = match self.open.get_mut(&id) {
            Some(item) => {
                item.kind = with_decision(kind, &item.kind);
                item.rev = rev;
                item.clone()
            }
            None => {
                // `new_item` takes a revision of its own; give back the one taken above.
                self.stored.thread.rev -= 1;
                let item = self.new_item(id.clone(), kind);
                self.open.insert(id.clone(), item.clone());
                item
            }
        };
        let kept_media = self.keep_media(store, &id)?;
        if self.keep_files(&id) || kept_media {
            item = self.open[&id].clone();
        }
        self.unsaved.remove(&id);
        store.save_item(&self.stored.thread.id, &item)?;
        if matches!(&item.kind, ItemKind::Tool { call } if call.status != ToolStatus::Running) {
            self.unprinted.remove(&id);
            self.printed.send_modify(|_| {});
        }
        self.publish(Message::Items { items: vec![item] });
        Ok(())
    }

    /// Copies the images, videos and files a reply, or a message sent to the user, shows that its
    /// item doesn't hold yet. `true` when the item holds more now.
    fn keep_media(&mut self, store: &Store, id: &str) -> anyhow::Result<bool> {
        let Some(item) = self.open.get_mut(id) else { return Ok(false) };
        let text: Cow<str> = match &item.kind {
            ItemKind::Assistant { text } => Cow::Borrowed(text),
            ItemKind::Tool { call } => match call.sent_to_user() {
                Some(message) => Cow::Owned(message),
                None => return Ok(false),
            },
            _ => return Ok(false),
        };
        let kept = self.media.capture_new(&text, &self.stored.thread.cwd, &item.media);
        if kept.is_empty() {
            return Ok(false);
        }
        for id in kept.iter().flat_map(|media| std::iter::once(&media.id).chain(&media.poster)) {
            store.save_media(&self.stored.thread.id, id)?;
        }
        item.media.extend(kept);
        Ok(true)
    }

    /// Notes where the files are that a reply, a thought, a message sent to the user or a plan
    /// names and its item doesn't hold yet, of those that are there now. `true` when the item holds
    /// more now.
    fn keep_files(&mut self, id: &str) -> bool {
        let Some(item) = self.open.get(id) else { return false };
        let Some(text) = pointing_text(&item.kind) else { return false };
        let named: Vec<String> = file_links::names_in(&text)
            .into_iter()
            .filter(|named| !item.files.iter().any(|file| &file.named == named))
            .collect();
        if named.is_empty() {
            return false;
        }
        let cwd = &self.stored.thread.cwd;
        let worked_in = self.worked_in();
        let found: Vec<PointedFile> = named
            .into_iter()
            .filter_map(|named| {
                Some(PointedFile { path: reply_files::find(&self.readable, &named, cwd, &worked_in)?, named })
            })
            .collect();
        let Some(item) = self.open.get_mut(id).filter(|_| !found.is_empty()) else { return false };
        item.files.extend(found);
        true
    }

    /// The names of the files the running turn's replies name that weren't where they said, by
    /// reply, of those that can be searched for.
    fn unfound_files(&self) -> Vec<(String, Vec<String>)> {
        let since = self.last_message_seq.unwrap_or_default();
        let replies = self.open.values().filter(|item| item.seq > since);
        let unfound = replies.filter_map(|item| {
            let text = pointing_text(&item.kind)?;
            let names: Vec<String> = file_links::names_in(&text)
                .into_iter()
                .filter(|named| reply_files::searchable(named) && !item.files.iter().any(|file| &file.named == named))
                .collect();
            (!names.is_empty()).then(|| (item.id.clone(), names))
        });
        unfound.collect()
    }

    /// Adds the files found since the item was written to those it points at.
    fn add_files(&mut self, store: &Store, item_id: &str, files: Vec<PointedFile>) -> anyhow::Result<()> {
        let Some(mut item) = self.item(store, item_id)? else { return Ok(()) };
        let new: Vec<PointedFile> =
            files.into_iter().filter(|file| !item.files.iter().any(|held| held.named == file.named)).collect();
        if new.is_empty() {
            return Ok(());
        }
        item.files.extend(new);
        self.replace(store, item)
    }

    /// The folders the running turn's commands changed into, the last first.
    fn worked_in(&self) -> Vec<PathBuf> {
        let mut commands: Vec<(u64, String)> = self
            .open
            .values()
            .filter_map(|item| match &item.kind {
                ItemKind::Tool { call } if motile_protocol::wire::is_shell_tool(&call.name) => {
                    let input: Value = serde_json::from_str(&call.input).ok()?;
                    Some((item.seq, input["command"].as_str()?.to_string()))
                }
                _ => None,
            })
            .collect();
        commands.sort_by_key(|(seq, _)| std::cmp::Reverse(*seq));
        let mut folders: Vec<PathBuf> = Vec::new();
        let cwd = Path::new(&self.stored.thread.cwd);
        for folder in commands.iter().flat_map(|(_, command)| reply_files::changed_into(command, cwd)) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// Takes streamed text and passes on the blocks it finishes.
    fn hold_text(&mut self, store: &Store, id: String, text: String) -> anyhow::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.set_thinking(false);
        let held = self.held.entry(id.clone()).or_default();
        held.push_str(&text);
        let too_soon = self.last_delivery.is_some_and(|last| last.elapsed() < pacing::DELIVER_EVERY);
        if too_soon || !text.contains('\n') {
            return Ok(());
        }
        let delivered = match self.open.get(&id) {
            Some(Item { kind: ItemKind::Assistant { text }, .. }) => text.as_str(),
            _ => "",
        };
        let ready = pacing::settled_len(&format!("{delivered}{held}")).saturating_sub(delivered.len());
        if ready == 0 {
            return Ok(());
        }
        let finished: String = held.drain(..ready).collect();
        self.last_delivery = Some(Instant::now());
        self.append_text(store, id, finished)
    }

    /// Passes on the text that was waiting to become a block; nothing more of it is coming.
    fn release_held(&mut self, store: &Store) -> anyhow::Result<()> {
        for (id, text) in std::mem::take(&mut self.held) {
            self.append_text(store, id, text)?;
        }
        Ok(())
    }

    fn append_text(&mut self, store: &Store, id: String, text: String) -> anyhow::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let Some(Item { kind: ItemKind::Assistant { text: current }, .. }) = self.open.get_mut(&id) else {
            return self.upsert(store, id, ItemKind::Assistant { text });
        };
        current.push_str(&text);
        let rev = self.next_rev();
        if let Some(item) = self.open.get_mut(&id) {
            item.rev = rev;
        }
        // An item that shows or points at something new is sent whole, with what it shows.
        let kept_media = self.keep_media(store, &id)?;
        if self.keep_files(&id) || kept_media {
            let item = self.open[&id].clone();
            self.unsaved.remove(&id);
            store.save_item(&self.stored.thread.id, &item)?;
            self.publish(Message::Items { items: vec![item] });
            return Ok(());
        }
        self.unsaved.insert(id.clone());
        self.publish(Message::TextDelta { id, text, rev });
        Ok(())
    }

    /// Ends a block of text. The clients that had it stream are sent only what didn't, and that
    /// it is whole.
    fn finish_text(&mut self, store: &Store, id: String, text: String) -> anyhow::Result<()> {
        let streamed = match self.open.get(&id) {
            Some(Item { kind: ItemKind::Assistant { text: streamed }, parent: None, .. }) => streamed,
            _ => return self.upsert(store, id, ItemKind::Assistant { text }),
        };
        let Some(rest) = text.strip_prefix(streamed.as_str()) else {
            return self.upsert(store, id, ItemKind::Assistant { text });
        };
        let rest = rest.to_string();
        self.append_text(store, id.clone(), rest)?;
        let rev = self.next_rev();
        let Some(item) = self.open.get_mut(&id) else { return Ok(()) };
        item.rev = rev;
        let item = item.clone();
        self.unsaved.remove(&id);
        store.save_item(&self.stored.thread.id, &item)?;
        self.publish(Message::TextDone { id, rev, whole: Some(Box::new(item)) });
        Ok(())
    }

    fn flush(&mut self, store: &Store) -> anyhow::Result<()> {
        self.last_flush = Instant::now();
        for id in std::mem::take(&mut self.unsaved) {
            let Some(item) = self.open.get(&id) else { continue };
            store.save_item(&self.stored.thread.id, item)?;
        }
        Ok(())
    }

    /// Fails the thread's tool calls that a turn ended without: the agent dropped them unrun.
    fn fail_dropped_tools(&mut self, store: &Store) -> anyhow::Result<()> {
        let dropped: Vec<(String, ToolCall)> = self
            .open
            .values()
            .filter(|item| item.parent.is_none())
            .filter_map(|item| match &item.kind {
                ItemKind::Tool { call } if call.status == ToolStatus::Running && call.agent.is_none() => {
                    Some((item.id.clone(), call.clone()))
                }
                _ => None,
            })
            .collect();
        for (id, mut call) in dropped {
            call.status = ToolStatus::Failed;
            self.upsert(store, id, ItemKind::Tool { call })?;
        }
        Ok(())
    }

    /// Fails the tools and agents that never reported back: they were cut off.
    fn cut_off_tools(&mut self, store: &Store, interrupted: bool) -> anyhow::Result<()> {
        let working: Vec<Item> = self
            .open
            .values()
            .filter(|item| matches!(&item.kind, ItemKind::Tool { call } if works(call)))
            .cloned()
            .collect();
        for item in working {
            let ItemKind::Tool { mut call } = item.kind else { continue };
            cut_off(&mut call, interrupted);
            self.upsert(store, item.id, ItemKind::Tool { call })?;
        }
        Ok(())
    }

    /// Tidies the transcript once the agent's process has exited.
    fn settle(
        &mut self,
        store: &Store,
        run: Option<&Run>,
        exit_code: Option<i32>,
        stderr: &str,
        interrupted: bool,
    ) -> anyhow::Result<()> {
        self.release_held(store)?;
        self.flush(store)?;
        self.cut_off_tools(store, interrupted)?;

        let received_result = run.is_some_and(|run| run.received_result);
        if interrupted {
            if received_result {
                return Ok(());
            }
            let duration_ms = run.map(|run| run.started.elapsed().as_millis() as u64);
            let summary = TurnSummary { duration_ms, stopped: true, ..TurnSummary::default() };
            return self.end_turn(store, summary);
        }
        if received_result {
            return Ok(());
        }
        let details = stderr.trim();
        let agent = agent_name(self.stored.thread.agent);
        let message = match (details.is_empty(), exit_code) {
            (false, _) if details.contains(ROOT_BYPASS_REFUSAL) => {
                "Claude Code refuses full access when the server runs as root. Run `motile setup` again on the server \
                 to fix the service."
                    .to_string()
            }
            (false, _) => tail(details, 2000).to_string(),
            (true, Some(code)) => format!("{agent} exited unexpectedly (status {code})."),
            (true, None) => format!("{agent} exited unexpectedly."),
        };
        self.append(store, ItemKind::Error { message, sign_in: None })?;
        self.keep_turn(store, new_id(), TurnOutcome::Failed);
        Ok(())
    }
}

fn account_in(accounts: &[AgentAccount], thread: &Thread) -> AgentAccount {
    account_for(accounts, thread.agent, &thread.agent_account)
}

fn account_for(accounts: &[AgentAccount], agent: Agent, account_id: &str) -> AgentAccount {
    let found = accounts.iter().find(|account| account.id == account_id && account.agent == agent);
    found.cloned().unwrap_or_else(|| agent_accounts::default_of(accounts, agent))
}

/// The skills listed by account, in the order of `accounts`, without those never listed.
fn in_account_order(accounts: &[AgentAccount], listed: &HashMap<String, ListedSkills>) -> Vec<AccountSkills> {
    let skills = |account: &AgentAccount| {
        let skills = listed.get(&account.id)?.skills.clone();
        Some(AccountSkills { account: account.id.clone(), skills })
    };
    accounts.iter().filter_map(skills).collect()
}

/// The agent of the thread's account and the folder it keeps its sessions in, of the bot whose
/// chat it is or whose turn of a group chat runs.
fn continuation_of(thread: &Thread, accounts: &[AgentAccount], environment: &Environment) -> Continuation {
    let folder = agent_accounts::sessions_folder(&account_in(accounts, thread), environment);
    let member = bot_of_project(&thread.project_id).unwrap_or_default().to_string();
    Continuation { agent: thread.agent, folder: folder.to_string_lossy().into_owned(), member }
}

fn ensure_idle(threads: &[OwnedMutexGuard<Live>], account_id: &str) -> anyhow::Result<()> {
    if threads.iter().any(|live| live.stored.thread.agent_account == account_id && live.busy()) {
        bail!("An agent still works with this account. Change it once the agent has finished.");
    }
    Ok(())
}

/// A process a thread let go, until it and everything it started have ended.
struct Ending {
    runner: Runner,
    ended: watch::Receiver<bool>,
}

impl Ending {
    /// Waits for it to end, ending it when it doesn't by itself once its stdin closed. What reads
    /// its output may wait for the thread its caller holds, so that is waited for only a while.
    async fn wait(mut self) {
        if tokio::time::timeout(Duration::from_secs(3), self.ended.wait_for(|ended| *ended)).await.is_ok() {
            return;
        }
        self.runner.stop(Stop::Kill);
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ended.wait_for(|ended| *ended)).await;
    }
}

/// Lets the account's resting processes go, so that the next turn starts with what it is now.
fn let_go_of_account(threads: &mut [OwnedMutexGuard<Live>], account_id: &str) {
    for live in threads.iter_mut().filter(|live| live.stored.thread.agent_account == account_id) {
        live.let_go();
    }
}

/// Holds Claude Code's first prompt until its MCP servers are ready, asking it every
/// `MCP_ASK_EVERY` for at most `MCP_WAIT`. It starts a turn without waiting for claude.ai's
/// connectors, which would leave the turn without them. The prompt goes out at once when there is
/// nothing to wait for.
async fn wait_for_mcp(stdin: &mut ChildStdin, mut said: watch::Receiver<McpSaid>, may_be_early: bool) {
    let ready = said.clone();
    let soon = if may_be_early { &MCP_ASK_SOON_MS[..] } else { &[] };
    let asking = async {
        for pause in soon.iter().copied().map(Duration::from_millis).chain(std::iter::repeat(MCP_ASK_EVERY)) {
            if *ready.borrow() != McpSaid::NotReady {
                return;
            }
            if stdin.write_all(claude::mcp_status_line().as_bytes()).await.is_err() {
                return;
            }
            tokio::time::sleep(pause).await;
        }
    };
    tokio::select! {
        Ok(_) = said.wait_for(|said| *said == McpSaid::Everything) => {}
        _ = tokio::time::timeout(MCP_WAIT, asking) => {}
    }
}

/// The model with the default effort it was known to have, where its agent couldn't say it now.
fn with_known_default(model: ModelInfo, known: &[ModelInfo]) -> ModelInfo {
    if model.default_effort.is_some() {
        return model;
    }
    let same = known.iter().find(|before| before.account == model.account && before.id == model.id);
    let default_effort =
        same.and_then(|before| before.default_effort.clone()).filter(|effort| model.efforts.contains(effort));
    ModelInfo { default_effort, ..model }
}

/// Model and effort names end up on the agent's command line and in its config, so they are
/// held to what such names are made of.
fn checked(what: &str, value: Option<String>) -> anyhow::Result<Option<String>> {
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(None) };
    let allowed = |character: char| character.is_ascii_alphanumeric() || "-_.[]".contains(character);
    if value.len() > 100 || !value.chars().all(allowed) {
        bail!("{value} isn't a valid {what}.");
    }
    Ok(Some(value))
}

/// The model's name as `checked`. OpenCode's start with their provider's, may have more folders to
/// them, and only ever go to its server.
fn checked_model(agent: Agent, value: Option<String>) -> anyhow::Result<Option<String>> {
    if agent != Agent::OpenCode {
        return checked("model", value);
    }
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(None) };
    let named = value.split_once('/').is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty());
    if !named || value.len() > 300 || value.chars().any(|character| character.is_control()) {
        bail!("{value} isn't a valid model.");
    }
    Ok(Some(value))
}

/// The name of the server's "No project", whose threads each work in a folder of their own.
pub(super) const NO_PROJECT: &str = "No project";

/// Adds the "No project" project when the server doesn't have it yet, and makes its folder.
fn ensure_no_project(store: &Store, projects: &mut Vec<StoredProject>, folder: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("{} can't be made.", folder.display()))?;
    let path = folder.to_string_lossy().into_owned();
    if projects.iter().any(|project| project.path == path) {
        return Ok(());
    }
    let project = StoredProject {
        id: new_id(),
        path,
        created_at: now(),
        icon: None,
        icon_chosen: false,
        setup: None,
        voice_words: Vec::new(),
    };
    store.add_project(&project)?;
    projects.push(project);
    Ok(())
}

/// Has git stop looking for a repository at the server's own folder, so that a thread without a
/// project never works in one its folder happens to be inside, like a home folder kept in git.
/// The text of a reply, a thought, a message sent to the user or a plan, which may point at files.
fn pointing_text(kind: &ItemKind) -> Option<String> {
    match kind {
        ItemKind::Assistant { text } | ItemKind::Thinking { text } => Some(text.clone()),
        ItemKind::Tool { call } if call.name == PLAN_TOOL => {
            let input: Value = serde_json::from_str(&call.input).ok()?;
            input["plan"].as_str().map(str::to_string)
        }
        ItemKind::Tool { call } => call.sent_to_user(),
        _ => None,
    }
}

fn stop_git_above(environment: Environment, no_project_folder: &Path) -> Environment {
    let Some(data_folder) = no_project_folder.parent() else { return environment };
    let data_folder = data_folder.to_string_lossy();
    let ceilings = match environment.variables.get("GIT_CEILING_DIRECTORIES") {
        Some(others) if !others.is_empty() => format!("{others}{}{data_folder}", if cfg!(windows) { ';' } else { ':' }),
        _ => data_folder.into_owned(),
    };
    environment.with([("GIT_CEILING_DIRECTORIES".to_string(), ceilings)])
}

/// Whether the two paths name one folder, however either is spelled.
fn same_folder(a: &str, b: &str) -> bool {
    let real = |path: &str| crate::platform::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    a == b || real(a) == real(b)
}

/// The tool call the event says has ended.
fn ended_tool(event: &AgentEvent) -> Option<String> {
    match event {
        AgentEvent::ToolResult { id, .. } => Some(id.clone()),
        AgentEvent::Tool { call } if call.output.is_some() && call.status != ToolStatus::Running => {
            Some(call.id.clone())
        }
        AgentEvent::Sub { event, .. } => ended_tool(event),
        _ => None,
    }
}

fn same_link(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
}

fn thread_worktree(stored: &StoredThread) -> Option<(String, ThreadWorktree)> {
    let worktree = stored.worktree.as_ref()?;
    let thread = &stored.thread;
    let own = ThreadWorktree {
        project_id: thread.project_id.clone(),
        path: thread.cwd.clone(),
        branch: worktree.branch.clone(),
        last_branch: worktree.last_branch().to_string(),
    };
    Some((thread.id.clone(), own))
}

/// What the user picked to write with, with the agent the model is of, as Claude Code and
/// Antigravity can list one under the same id.
#[derive(Clone, Default)]
struct KeptPick {
    model: Option<String>,
    effort: Option<String>,
    agent: Option<Agent>,
}

impl KeptPick {
    fn settings(purpose: WriterPurpose) -> [&'static str; 3] {
        match purpose {
            WriterPurpose::Text => [TEXT_MODEL, TEXT_EFFORT, TEXT_AGENT],
            WriterPurpose::Dictation => [DICTATION_MODEL, DICTATION_EFFORT, DICTATION_AGENT],
            WriterPurpose::Ask => [ASK_MODEL, ASK_EFFORT, ASK_AGENT],
        }
    }

    fn read(store: &Store, purpose: WriterPurpose) -> Self {
        let [model, effort, agent] = Self::settings(purpose).map(|name| store.setting(name));
        Self { model, effort, agent: agent.and_then(|agent| serde_json::from_str(&agent).ok()) }
    }

    fn write(&self, store: &Store, purpose: WriterPurpose) -> anyhow::Result<()> {
        let [model, effort, agent] = Self::settings(purpose);
        store.set_setting(model, self.model.as_deref())?;
        store.set_setting(effort, self.effort.as_deref())?;
        let named = self.agent.map(|agent| serde_json::to_string(&agent)).transpose()?;
        store.set_setting(agent, named.as_deref())?;
        Ok(())
    }

    /// Whether the picked model can be one of `agent`'s. A pick from before its agent was kept is
    /// none of Antigravity's, which didn't write then.
    fn can_be_of(&self, agent: Agent) -> bool {
        self.agent.map_or(agent != Agent::Antigravity, |picked| picked == agent)
    }

    fn among<'a>(&self, models: &'a [ModelInfo]) -> Option<&'a ModelInfo> {
        let id = self.model.as_ref()?;
        models.iter().find(|model| &model.id == id && self.can_be_of(model.agent))
    }
}

/// A writer runs at any effort the model offers but ultracode, which plans with agents.
fn writes_at(model: &ModelInfo, effort: &str) -> bool {
    effort != claude::ULTRACODE && model.efforts.iter().any(|offered| offered == effort)
}

/// Whether the thread is archived, its pull request merged, and its worktree is there with what
/// `cleanup` takes away: build files not cleared since its last turn, or the worktree itself.
fn merged_cleanup_due(live: &Live, cleanup: WorktreeCleanup) -> bool {
    let thread = &live.stored.thread;
    let Some(worktree) = &live.stored.worktree else { return false };
    let merged = thread.pull_request.as_ref().is_some_and(|found| found.merged);
    let cleared = cleanup == WorktreeCleanup::BuildFiles && worktree.setup_due;
    merged && thread.archived_at.is_some() && !thread.running && !cleared && Path::new(&thread.cwd).is_dir()
}

/// The branch a worktree is made on, named after its folder until the writer names it.
fn temporary_branch(worktree: &str) -> String {
    format!("{BRANCH_PREFIX}/{}", file_name(worktree))
}

/// A tool call the agent reports again keeps who allowed or refused it.
fn with_decision(mut kind: ItemKind, before: &ItemKind) -> ItemKind {
    if let (ItemKind::Tool { call }, ItemKind::Tool { call: known }) = (&mut kind, before)
        && call.decided_by.is_unknown()
    {
        call.decided_by = known.decided_by.clone();
    }
    // A command cut off as it ran ends without what it had printed.
    if let (ItemKind::Tool { call }, ItemKind::Tool { call: known }) = (&mut kind, before)
        && call.output.is_none()
    {
        call.output = known.output.clone();
    }
    kind
}

/// Ends a tool call its agent will say no more of.
fn cut_off(call: &mut ToolCall, interrupted: bool) {
    if call.status == ToolStatus::Running {
        call.status = ToolStatus::Failed;
        if interrupted {
            call.output.get_or_insert_with(|| "Interrupted".to_string());
        }
    }
    // An agent that works in a thread of its own goes on without the turn that started it.
    let own_thread = |agent: &Subagent| agent.runs_on.as_ref().is_some_and(|on| on.thread_id.is_some());
    if let Some(agent) = call.agent.as_mut().filter(|agent| !own_thread(agent)) {
        agent.status = ToolStatus::Failed;
        agent.stopped = interrupted;
    }
}

/// The tool call, or the agent it started, hasn't reported back yet.
fn works(call: &ToolCall) -> bool {
    let agent_works = call.agent.as_ref().is_some_and(|agent| agent.status == ToolStatus::Running);
    call.status == ToolStatus::Running || agent_works
}

fn new_tool_call(id: String, name: String) -> ToolCall {
    ToolCall {
        id,
        name,
        input: "{}".to_string(),
        output: None,
        status: ToolStatus::Running,
        agent: None,
        decided_by: Actor::Unknown,
        cut: false,
        exit_code: None,
    }
}

/// What a turn the server's restart cut off ends with.
pub(crate) const RESTARTED: &str = "Your server restarted before the agent finished.";

/// A message for a thread, as `Request::Send` carries it.
#[derive(Default)]
pub struct NewMessage {
    pub text: String,
    pub attachments: Vec<String>,
    /// Given to the turn that runs at once, if the agent can take it.
    pub now: bool,
    pub context: Option<Value>,
    /// The thread's side chats the message points the agent at.
    pub side_chats: Vec<String>,
    /// What the user picked to answer it, when that may not be what the thread runs.
    pub runs_with: Option<RunSettings>,
    /// The id the client gave it, which a message sent again is known by.
    pub message_id: Option<String>,
    pub by: Actor,
    /// The client that sent it, whose use of the features it keeps.
    pub sender: Option<Sender>,
}

impl NewMessage {
    pub fn text(text: impl Into<String>, by: Actor) -> Self {
        Self { text: text.into(), by, ..Self::default() }
    }

    pub fn from_client(text: impl Into<String>, sender: Sender) -> Self {
        Self { by: Actor::device(&sender.device), sender: Some(sender), ..Self::text(text, Actor::Unknown) }
    }
}

/// Whether the thread's agent is at work: in a turn or watching what it left running.
fn at_work(thread: &Thread) -> bool {
    thread.running || thread.monitoring
}

/// Puts a thread whose agent was at work and no longer is at the top of the active ones, as the
/// last to finish. Where the user moved it among them lasts until then; where it is among the
/// working ones stays.
fn finish(thread: &mut Thread, worked: bool) {
    if worked && !at_work(thread) {
        thread.position = now();
    }
}

/// Brings a snoozed thread back to the top of the active ones, marked as woken when it woke by
/// itself: its time came, or it needs the user.
fn wake(thread: &mut Thread, by_itself: bool) -> bool {
    if thread.snoozed_until.take().is_none() {
        return false;
    }
    thread.position = now();
    if by_itself {
        thread.woke_at = Some(now());
    }
    true
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn agent_name(agent: Agent) -> &'static str {
    agent_accounts::agent_name(agent)
}

/// What a turn's agent was started as, with the lines it is given or those that come out of it.
enum Opened {
    Process(Box<Spawned>, mpsc::UnboundedReceiver<String>),
    Sessions(mpsc::UnboundedReceiver<String>, Cutter),
}

/// An agent's process, the group of what it starts, and the files its long arguments are in,
/// which it reads as it starts and again when it resumes.
struct Spawned {
    child: Child,
    group: platform::Group,
    files: tempfile::TempDir,
    /// The address of Motile's MCP server, when the agent waits for that one alone.
    only_motile: Option<String>,
    /// Antigravity goes on with the terminal's sign-in, and waits for a browser once that is gone.
    may_wait_for_browser: bool,
    /// Where Antigravity keeps the account's conversations.
    antigravity_folder: Option<PathBuf>,
}

/// What Claude Code last said of its MCP servers.
#[derive(Clone, Copy, PartialEq)]
enum McpSaid {
    NotReady,
    Ready,
    /// Nothing is left that could still come.
    Everything,
}

/// How long the output of an agent that ended is still read.
const OUTPUT_DRAINED_WITHIN: Duration = Duration::from_secs(2);

fn tail(text: &str, max_chars: usize) -> &str {
    let skip = text.chars().count().saturating_sub(max_chars);
    text.char_indices().nth(skip).map_or("", |(index, _)| &text[index..])
}

/// Claims a folder of its own in `root` for a thread without a project: `<day>-<first words>-<the
/// id's start>`, with the whole id when another thread has that, and a random ending after it
/// when even that is taken. Made with `create_dir`, so that no two threads ever share one.
fn claim_no_project_folder(root: &Path, thread_id: &str, text: &str, created_at: f64) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let day = chrono::DateTime::from_timestamp(created_at as i64, 0).unwrap_or_default().format("%Y-%m-%d");
    let words = folder_name(&text.split_whitespace().take(5).collect::<Vec<_>>().join(" "));
    let stem = [Some(day.to_string()), words].into_iter().flatten().collect::<Vec<_>>().join("-");
    let short_id: String = thread_id.chars().take(8).collect();
    let random = || format!("{thread_id}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let endings = [short_id, thread_id.to_string()].into_iter().chain(std::iter::repeat_with(random).take(8));
    for ending in endings {
        let folder = root.join(format!("{stem}-{ending}"));
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "every name for the folder is taken"))
}

/// The folder a project named `name` gets: its letters and digits in lowercase, with Latin
/// accents taken off, and dashes for everything between them.
/// The folder a new project or a clone would have is taken: by a project when `project_id` says
/// which. `free_name` is the first name beside it that isn't.
#[derive(Debug)]
pub struct FolderTaken {
    pub path: String,
    pub project_id: Option<String>,
    pub free_name: String,
    message: String,
}

impl std::fmt::Display for FolderTaken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for FolderTaken {}

impl FolderTaken {
    /// What a client that asked to hear of a taken folder is answered with.
    pub fn answer(error: anyhow::Error, asked: bool) -> anyhow::Result<Message> {
        match error.downcast::<FolderTaken>() {
            Ok(taken) if asked => {
                Ok(Message::ProjectTaken { path: taken.path, project_id: taken.project_id, free_name: taken.free_name })
            }
            Ok(taken) => Err(taken.into()),
            Err(error) => Err(error),
        }
    }
}

fn folder_name(name: &str) -> Option<String> {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let plain: String = name.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    let words = plain.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let folder: String = words.collect::<Vec<_>>().join("-").to_lowercase().chars().take(64).collect();
    let folder = folder.trim_end_matches('-');
    (!folder.is_empty()).then(|| folder.to_string())
}

pub(crate) fn file_name(path: &str) -> &str {
    Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path)
}

/// A message with nothing attached to it.
fn plain_message(text: String, by: Actor) -> Queued {
    Queued {
        id: new_id(),
        text,
        attachments: Vec::new(),
        media: Vec::new(),
        skills: Vec::new(),
        held: false,
        steers: false,
        sending: false,
        notice: None,
        by,
        context: None,
        programs: Vec::new(),
        side_chats: Vec::new(),
        runs_with: None,
        switches_to: None,
        merged: None,
    }
}

/// What a message that starts a turn says started it.
fn starter_of(message: &Queued) -> TurnStarter {
    match (&message.notice, &message.by) {
        (Some(_), _) => TurnStarter::Notice,
        (None, Actor::User { .. } | Actor::Unknown) => TurnStarter::User,
        (None, Actor::Agent { .. } | Actor::Bot { .. }) => TurnStarter::Agent,
        (None, Actor::Server { .. }) => TurnStarter::Server,
    }
}

/// The features a message uses, as the request that sent it says.
fn activity_uses(
    thread_id: &Option<String>,
    new_thread: &Option<NewThread>,
    text: &str,
    now: bool,
    context: &Option<Value>,
    side_chats: &[String],
    runs_with: &Option<RunSettings>,
) -> Vec<motile_protocol::activity::Use> {
    motile_protocol::activity::uses(&Request::Send {
        thread_id: thread_id.clone(),
        new_thread: new_thread.clone().map(Box::new),
        text: text.to_string(),
        attachments: Vec::new(),
        now,
        context: context.clone(),
        message_id: None,
        side_chats: side_chats.to_vec(),
        time_zone: None,
        runs_with: runs_with.clone(),
    })
}

/// How the goal of the session a turn starts in stands to the thread's.
enum SessionGoal {
    Agrees,
    /// It has one the thread doesn't: a fork or a side chat goes on from its thread's session, and one
    /// that was cleared is still in it.
    Clears,
    /// It doesn't have the thread's, which goes on in a new session.
    Lacks(String),
}

/// Compares the thread's goal with that of `session_id`. One that ended there without the server hearing
/// of it ends in the thread, as does one of a thread that goes on with an agent that knows no goals.
fn goal_in_session(thread: &mut Thread, continuation: &Continuation, session_id: Option<&str>) -> SessionGoal {
    if thread.agent != Agent::Claude {
        thread.goal = None;
        return SessionGoal::Agrees;
    }
    let read = |session_id: &str| claude::session_goal(Path::new(&continuation.folder), &thread.cwd, session_id);
    let found = session_id.and_then(read);
    match (thread.goal.as_ref().filter(|goal| goal.is_active()), found) {
        (Some(goal), Some(found)) if goal.text == found.text => {
            thread.goal = Some(found);
            SessionGoal::Agrees
        }
        (Some(goal), _) => SessionGoal::Lacks(goal.text.clone()),
        (None, Some(found)) if found.is_active() => SessionGoal::Clears,
        (None, _) => SessionGoal::Agrees,
    }
}

/// The states of the thread's programs that the message tells the agent of as it is given it: those no
/// message has told yet. A notice and compacting tell none.
fn untold_programs(store: &Store, thread_id: &str, message: &Queued) -> anyhow::Result<Vec<ProgramState>> {
    if message.notice.is_some() || agents::compacts(&message.text, &message.attachments) {
        return Ok(Vec::new());
    }
    Ok(ui::untold(&store.program_states(thread_id)?))
}

fn prompt(store: &Store, thread_id: &str, message: &Queued) -> Prompt {
    if agents::compacts(&message.text, &message.attachments) {
        return agents::COMPACT.into();
    }
    let told = ui::told(&message.text, message.context.as_ref(), &message.programs);
    let told = with_attachments(&crate::thread_links::told(told, &message.side_chats), &message.attachments);
    match message.merged.as_ref().and_then(|merged| forks::merged_text(store, thread_id, merged)) {
        Some(merged) => Prompt::told(&message.text, format!("{told}\n\n{merged}")),
        None => Prompt::told(&message.text, told),
    }
}

fn with_attachments(text: &str, attachments: &[String]) -> String {
    if attachments.is_empty() {
        return text.to_string();
    }
    let list: Vec<String> = match attachment_marks::marks(text, attachments).is_empty() {
        true => attachments.iter().map(|path| format!("- {path}")).collect(),
        false => {
            let labels = attachment_marks::labels(attachments);
            labels.iter().zip(attachments).map(|(label, path)| format!("- [{label}] {path}")).collect()
        }
    };
    let files = format!("Attached files:\n{}", list.join("\n"));
    if text.is_empty() { files } else { format!("{text}\n\n{files}") }
}

/// A message of before as an agent reads it, with its files when it says which is which.
pub(crate) fn with_marked_attachments(text: String, attachments: &[String]) -> String {
    match attachment_marks::marks(&text, attachments).is_empty() {
        true => text,
        false => with_attachments(&text, attachments),
    }
}

/// The checks that failed or were cancelled, by their names.
fn failing(found: &PullRequestDetail) -> Vec<String> {
    let failed =
        found.checks.iter().filter(|check| matches!(check.status, CheckStatus::Failure | CheckStatus::Cancelled));
    failed
        .map(|check| match &check.workflow {
            Some(workflow) => format!("{workflow} / {}", check.name),
            None => check.name.clone(),
        })
        .collect()
}

/// What a watched pull request shows now.
fn seen(found: &PullRequestDetail) -> Seen {
    let mut said: HashSet<String> = HashSet::new();
    for event in &found.activity {
        match &event.kind {
            EventKind::Comment { id, .. } | EventKind::Review { id, .. } => said.insert(id.clone()),
            EventKind::Commit { .. } => continue,
        };
    }
    for thread in &found.threads {
        said.extend(thread.comments.iter().map(|comment| comment.id.clone()));
    }
    Seen {
        checks_running: found.checks.iter().any(|check| check.status == CheckStatus::Pending),
        failing: failing(found).into_iter().collect(),
        conflicting: found.mergeable == Mergeable::Conflicting,
        said,
    }
}

/// What the agent of a thread that watches its pull request is told has changed, if anything.
fn news(found: &PullRequestDetail, before: &Seen, now: &Seen) -> Option<String> {
    let mut lines = Vec::new();
    let failed = failing(found);
    let newly_failed = failed.iter().any(|name| !before.failing.contains(name));
    if !now.checks_running && (before.checks_running || newly_failed) {
        lines.push(match failed.len() {
            0 => "- Its checks finished, and all of them passed.".to_string(),
            count => format!("- Its checks finished: {count} of {} failed: {}.", found.checks.len(), failed.join(", ")),
        });
    }
    if now.conflicting && !before.conflicting {
        lines.push(format!("- It now conflicts with `{}`.", found.base));
    }
    let login = &found.viewer.login;
    let mut said = |author: &str, did: String, id: &str, body: &str| {
        if before.said.contains(id) || author == login {
            return;
        }
        let quote: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect();
        lines.push(if quote.is_empty() {
            format!("- {author} {did}.")
        } else {
            format!("- {author} {did}: \"{quote}\"")
        });
    };
    for event in &found.activity {
        match &event.kind {
            EventKind::Comment { id, body, .. } => said(&event.author, "commented".to_string(), id, body),
            EventKind::Review { id, body, verdict, .. } => {
                let did = match verdict {
                    motile_protocol::wire::Verdict::Approved => "approved it",
                    motile_protocol::wire::Verdict::ChangesRequested => "requested changes",
                    _ => "reviewed it",
                };
                said(&event.author, did.to_string(), id, body)
            }
            EventKind::Commit { .. } => {}
        }
    }
    for thread in &found.threads {
        let place = match thread.line {
            Some(line) => format!("commented on `{}` line {line}", thread.path),
            None => format!("commented on `{}`", thread.path),
        };
        for comment in &thread.comments {
            said(&comment.author, place.clone(), &comment.id, &comment.body);
        }
    }
    if lines.is_empty() {
        return None;
    }
    let number = found.pull_request.number;
    let mut text = vec![format!("PR #{number} ({}) changed on GitHub:", found.pull_request.url)];
    text.extend(lines);
    text.push(motile_protocol::wire::PULL_REQUEST_NEWS_END.to_string());
    Some(text.join("\n"))
}

/// Which account the server's threads take by themselves. A setting the server never kept starts from
/// the account's preference the clients kept before the server did.
fn kept_account_switching(store: &Store) -> AccountSwitching {
    let preferences: Preferences =
        store.setting(PREFERENCES).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default();
    let kept = |setting: &str, preference: &str| match store.setting(setting) {
        Some(value) => value == "true",
        None => preferences.get(preference).is_some_and(|kept| kept.value == true),
    };
    AccountSwitching {
        new_threads: kept(PICK_ACCOUNT_FOR_NEW_THREADS, "providerLimits.manageNewThreads"),
        at_limits: kept(SWITCH_ACCOUNTS_AT_LIMITS, "providerLimits.switchAtLimits"),
    }
}

/// Whether the limits read of the thread's account say anything of its model: OpenCode's are those of
/// its own plan, and the model may be another provider's.
fn limits_are_of_its_model(live: &Live) -> bool {
    let thread = &live.stored.thread;
    let model = live.session_model.as_deref().or(thread.model.as_deref()).unwrap_or_default();
    thread.agent != Agent::OpenCode || model.starts_with("opencode-go/")
}

/// Whether the account a thread waits on reads room in every window again. A limit refuses before
/// its window says 100%, so the window it waits on, the one resetting at `waits_for`, has room only
/// once a refill emptied it or began it again.
fn own_refilled(account: &AgentAccount, agents: &[AgentLimits], waits_for: Option<f64>) -> bool {
    let read = agents.iter().find(|read| read.agent == account.agent && read.account_name == account.name);
    let Some(read) = read.filter(|read| read.error.is_none() && !read.windows.is_empty()) else { return false };
    let waited_on = |window: &motile_protocol::wire::LimitWindow| {
        waits_for.zip(window.resets_at).is_some_and(|(at, resets)| (at - resets).abs() < 60.0)
    };
    let full = |window: &motile_protocol::wire::LimitWindow| {
        window.used_percent >= 100.0 || (waited_on(window) && window.used_percent >= 50.0)
    };
    !read.windows.iter().any(full)
}

/// Whether the gateway lists the account a Gateway account's thread waits on as taking requests with
/// room in every window: the one it is pinned to, or else any of its agent's.
fn gateway_refilled(account: &AgentAccount, pool: &[GatewayAccount]) -> bool {
    if !account.gateway {
        return false;
    }
    let ready = |pooled: &&GatewayAccount| {
        pooled.enabled
            && pooled.status == AccountStatus::Ready
            && pooled.windows.iter().all(|window| window.used_percent < 100.0)
    };
    let mut on = pool.iter().filter(|pooled| pooled.agent == account.agent);
    match &account.pin {
        Some(pin) => on.find(|pooled| &pooled.id == pin).as_ref().is_some_and(ready),
        None => on.any(|pooled| ready(&pooled)),
    }
}

/// The events with their tools' images made as small as the thread keeps them, off the threads
/// that serve.
async fn compact_images(events: Vec<AgentEvent>) -> Vec<AgentEvent> {
    fn shows_image(event: &AgentEvent) -> bool {
        match event {
            AgentEvent::ToolImages { images, .. } => images.iter().any(|image| matches!(image, ToolImage::Data(_))),
            AgentEvent::Sub { event, .. } => shows_image(event),
            _ => false,
        }
    }
    fn compact(event: AgentEvent) -> AgentEvent {
        match event {
            AgentEvent::ToolImages { id, images } => {
                let images = images
                    .into_iter()
                    .map(|image| match image {
                        ToolImage::Data(bytes) => ToolImage::Data(media::compact_shown(bytes)),
                        file => file,
                    })
                    .collect();
                AgentEvent::ToolImages { id, images }
            }
            AgentEvent::Sub { parent, event } => AgentEvent::Sub { parent, event: Box::new(compact(*event)) },
            other => other,
        }
    }
    if !events.iter().any(shows_image) {
        return events;
    }
    match tokio::task::spawn_blocking(move || events.into_iter().map(compact).collect()).await {
        Ok(events) => events,
        Err(error) => {
            tracing::error!("couldn't make a tool's images smaller: {error}");
            Vec::new()
        }
    }
}

/// Tells the client why the terminal can't be shown, which ends its stream.
async fn refuse_terminal<W: tokio::io::AsyncWrite + Unpin>(send: &mut W, message: &str) -> anyhow::Result<()> {
    let update = motile_protocol::terminal::TerminalUpdate::Error { message: message.to_string() };
    motile_protocol::frame::write_frame(send, &update).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_may_start_early_is_asked_no_more_often_and_then_on_the_same_ticks() {
        let soon: Duration = MCP_ASK_SOON_MS.iter().copied().map(Duration::from_millis).sum();
        assert_eq!(soon, MCP_ASK_EVERY * MCP_ASK_SOON_MS.len() as u32);
    }

    #[test]
    fn a_picked_writer_stays_with_its_agent() {
        let opus = |agent: Agent| -> ModelInfo {
            let model =
                serde_json::json!({"id": "claude-opus-5-5", "name": "Claude Opus 5.5", "agent": agent, "efforts": []});
            serde_json::from_value(model).unwrap()
        };
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        store.set_setting(TEXT_MODEL, Some("claude-opus-5-5")).unwrap();
        let both = [opus(Agent::Claude), opus(Agent::Antigravity)];
        let writes =
            |models: &[ModelInfo]| KeptPick::read(&store, WriterPurpose::Text).among(models).map(|model| model.agent);
        assert_eq!(writes(&both), Some(Agent::Claude));
        assert_eq!(writes(&both[1..]), None, "a pick from before Antigravity wrote isn't its model");

        let pick = KeptPick { model: Some("claude-opus-5-5".into()), effort: None, agent: Some(Agent::Antigravity) };
        pick.write(&store, WriterPurpose::Text).unwrap();
        assert_eq!(writes(&both), Some(Agent::Antigravity));
        assert_eq!(writes(&both[..1]), None);
    }

    #[test]
    fn account_switching_starts_from_the_preferences_until_the_server_keeps_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        assert_eq!(kept_account_switching(&store), AccountSwitching::default());

        let preference = |value: bool| motile_protocol::wire::Preference { value: value.into(), changed_at: 1.0 };
        let preferences = Preferences::from([
            ("providerLimits.manageNewThreads".to_string(), preference(true)),
            ("providerLimits.switchAtLimits".to_string(), preference(false)),
        ]);
        store.set_setting(PREFERENCES, Some(&serde_json::to_string(&preferences).unwrap())).unwrap();
        assert_eq!(kept_account_switching(&store), AccountSwitching { new_threads: true, at_limits: false });

        store.set_setting(PICK_ACCOUNT_FOR_NEW_THREADS, Some("false")).unwrap();
        store.set_setting(SWITCH_ACCOUNTS_AT_LIMITS, Some("true")).unwrap();
        assert_eq!(kept_account_switching(&store), AccountSwitching { new_threads: false, at_limits: true });
    }

    #[test]
    fn a_gateway_account_refilled_before_its_reset_ends_the_wait_of_its_threads() {
        let window = |used_percent| motile_protocol::wire::LimitWindow {
            label: "Weekly".into(),
            used_percent,
            resets_at: None,
            window_secs: None,
            warning: false,
        };
        let pooled = |id: &str, status: AccountStatus, used: f64| GatewayAccount {
            id: id.into(),
            agent: Agent::Claude,
            name: id.into(),
            email: None,
            plan: None,
            priority: 0,
            enabled: true,
            status,
            windows: vec![window(used)],
            reset_credits: 0,
            resets: vec![],
            threads: 0,
            next: false,
        };
        let folder = std::path::Path::new("/data/gateway");
        let pinned = agent_accounts::pinned_account(&pooled("motile", AccountStatus::Ready, 0.0), folder);
        let placed = agent_accounts::gateway_account(Agent::Claude, folder);
        let resting = AccountStatus::Resting { until: Some(now() + 3600.0) };

        let refilled = [pooled("motile", AccountStatus::Ready, 10.0), pooled("work", resting.clone(), 100.0)];
        assert!(gateway_refilled(&pinned, &refilled) && gateway_refilled(&placed, &refilled));
        let still = [pooled("motile", resting.clone(), 100.0), pooled("work", AccountStatus::Ready, 100.0)];
        assert!(!gateway_refilled(&pinned, &still) && !gateway_refilled(&placed, &still));
        assert!(!gateway_refilled(&agent_accounts::usual_account(Agent::Claude), &refilled), "not the gateway's");
    }

    #[test]
    fn an_own_account_read_with_room_again_ends_the_wait_of_its_threads() {
        let account = agent_accounts::usual_account(Agent::Codex);
        let read = |used_percent, resets_at: Option<f64>, error: Option<&str>| AgentLimits {
            agent: Agent::Codex,
            account_name: account.name.clone(),
            account: None,
            plan: None,
            windows: vec![motile_protocol::wire::LimitWindow {
                label: "Weekly".into(),
                used_percent,
                resets_at,
                window_secs: None,
                warning: false,
            }],
            resets: vec![],
            error: error.map(String::from),
            next_account: None,
        };
        assert!(own_refilled(&account, &[read(0.0, None, None)], None));
        assert!(!own_refilled(&account, &[read(100.0, None, None)], None), "still used up");
        assert!(!own_refilled(&account, &[read(0.0, None, Some("Codex didn't answer."))], None), "kept from before");
        let waits_for = Some(1_800_000_000.0);
        assert!(!own_refilled(&account, &[read(99.0, waits_for, None)], waits_for), "refused before it read 100%");
        assert!(own_refilled(&account, &[read(0.0, Some(1_800_018_000.0), None)], waits_for), "its window began again");
        assert!(own_refilled(&account, &[read(0.0, waits_for, None)], waits_for), "its window was emptied");
    }

    #[test]
    fn a_new_projects_folder_is_named_after_it() {
        assert_eq!(folder_name("My App!").as_deref(), Some("my-app"));
        assert_eq!(folder_name("  api_v2 / web ").as_deref(), Some("api-v2-web"));
        assert_eq!(folder_name("../.."), None);
        assert_eq!(folder_name(&"a".repeat(80)).map(|folder| folder.len()), Some(64));
        assert_eq!(folder_name("Café crème à Zürich").as_deref(), Some("cafe-creme-a-zurich"));
    }

    #[test]
    fn threads_without_a_project_never_share_a_folder() {
        let root = tempfile::tempdir().unwrap();
        let day = 1_796_774_400.0;
        let (first, second) = ("0d5c3a1e-0000-4000-8000-000000000001", "0d5c3a1e-0000-4000-8000-000000000002");
        let name = |folder: &Path| folder.file_name().unwrap().to_string_lossy().into_owned();
        let claim = |id| claim_no_project_folder(root.path(), id, "Fix the café menu bar please", day).unwrap();

        let claimed = claim(first);
        assert_eq!(name(&claimed), "2026-12-09-fix-the-cafe-menu-bar-0d5c3a1e");
        let same_start = claim(second);
        assert_eq!(name(&same_start), format!("2026-12-09-fix-the-cafe-menu-bar-{second}"));
        let again = claim(second);
        let random = name(&again).strip_prefix(&format!("2026-12-09-fix-the-cafe-menu-bar-{second}-")).map(str::len);
        assert_eq!(random, Some(8), "{}", name(&again));
        assert!([&claimed, &same_start, &again].iter().all(|folder| folder.is_dir()));
    }

    #[test]
    fn a_prompt_tells_what_the_program_sent_before_the_attachments() {
        let message = Queued {
            id: "m".into(),
            text: "Book it".into(),
            attachments: vec!["/a".into()],
            media: Vec::new(),
            skills: Vec::new(),
            held: false,
            steers: false,
            sending: false,
            notice: None,
            by: Actor::Unknown,
            context: Some(serde_json::json!(["User clicked: Book it", {"people": 4}])),
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        };
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();

        assert_eq!(
            prompt(&store, "t", &message).whole(),
            "Book it\ncontext and form values = [\"User clicked: Book it\",{\"people\":4}]\n\nAttached files:\n- /a"
        );
    }

    #[test]
    fn a_message_that_marks_its_attachments_has_them_listed_by_what_it_calls_them() {
        let files = ["/up/a.png", "/up/spec.pdf", "/up/b.png"].map(String::from);

        assert_eq!(
            with_attachments("Make [Image #2] like [Image #1]", &files),
            "Make [Image #2] like [Image #1]\n\nAttached files:\n- [Image #1] /up/a.png\n- [File #1] /up/spec.pdf\n\
             - [Image #2] /up/b.png"
        );
        assert_eq!(with_marked_attachments("Make it red".into(), &files), "Make it red");
    }

    #[test]
    fn model_names_are_held_to_safe_characters() {
        assert_eq!(
            checked_model(Agent::Claude, Some("claude-opus-5-5[1m]".into())).unwrap().as_deref(),
            Some("claude-opus-5-5[1m]")
        );
        assert_eq!(checked_model(Agent::Claude, Some(String::new())).unwrap(), None);
        assert!(checked_model(Agent::Claude, Some("a; rm -rf /".into())).is_err());
        let routed = Some("openrouter/z-ai/glm-5:free".to_string());
        assert!(checked_model(Agent::Codex, routed.clone()).is_err());
        assert_eq!(checked_model(Agent::OpenCode, routed.clone()).unwrap(), routed);
        assert!(checked_model(Agent::OpenCode, Some("glm-5".into())).is_err());
    }
}
