//! The core's one loop. Commands from the client and events from the servers' links arrive on a single
//! channel and are handled in turn, so the state needs no locks. Anything that waits on the
//! network runs in a task of its own and reports back through the same channel.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iroh::Endpoint;
use motile_openui::ToolError;
use motile_protocol::auth_api::{
    DEFAULT_SERVER_ICON, Device, DeviceKind, Me, PushRegistration, ServerLink, device_name, server_icon,
};
use motile_protocol::auth_client::{AuthClient, DeviceDescription};
use motile_protocol::gateway_wire::{GatewayReply, GatewaySignIn, GatewayState, Manage, McpAdding, McpChange};
use motile_protocol::identity::{DeviceKey, random_token};
use motile_protocol::link::{BOTH_WAYS, DIRECTION, LINK_ASK_TOOL, LinkAsk, MOVE_ASK_TOOL, MoveAsk, ONE_WAY};
use motile_protocol::quotes;
use motile_protocol::screen::{Packet, ScreenInput, ScreenUpdate};
use motile_protocol::terminal::TerminalInput;
use motile_protocol::voice::{ModelAction, VoiceEngine, VoiceWord};
use motile_protocol::wire::{
    Access, AccountSkills, AccountSwitching, Activity, Actor, Agent, AgentLimits, AllServers, Bot, BotFile, Bucket,
    ComputerUse, ComputerUseState, ContinueSettings, CopiedBot, EveryServerSetting, FileKind, ForkPoint, GroupChat,
    Highlight, Item, ItemKind, MachineStats, Media, Message, NewThread, PageAt, Preference, Preferences, Project,
    PullRequestSettings, Request, RunSettings, ServerInfo, ServerMap, Skill, Thread, ThreadChange, ThreadMatch,
    ToolStatus, Worktree, WorktreeCleanup, WriterPick, WriterPurpose, bot_of_project, bot_project_id, group_of_project,
};
use motile_protocol::{ASK_PROTOCOL, FORKS_PROTOCOL, HIGHLIGHTS_PROTOCOL, now};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::actions;
use crate::alerts;
use crate::all_servers::{self, AllServersView};
use crate::api::{
    AccountView, BackupView, Children, Command, Config, CopiedBotView, Event, FindFrom, Lit, Moved, MovingTo, Pick,
    ProjectView, ScrollAt, Section, ServerView, SyncState, SyncView, ThreadView, WaitingChild,
};
use crate::away::{Away, STALE_AFTER};
use crate::backup::{self, BACKUP_PROTOCOL};
use crate::bot_mentions::KnownBot;
use crate::bots::groups::{self, GroupView, MemberView};
use crate::bots::{self, BotView, pages};
use crate::browse;
use crate::cache::{self, Cache, Held, Page};
use crate::changes::Turn;
use crate::connection::{MAX_FILE_BYTES, NOT_CONNECTED, ServerAddr, bind, leave_relays, offline};
use crate::engaged::{self, Engagement};
use crate::find::{self, Find};
use crate::follow::{self, Followed};
use crate::gateway::{self, GatewayEvent, GatewayLink};
use crate::git;
use crate::goals::{self, GoalView};
use crate::highlights::{self, Ask as HighlightsAsk, Highlights};
use crate::keybindings::Keybindings;
use crate::limits;
use crate::linear;
use crate::link::{Link, LinkEvent, State, Status};
use crate::mcp_servers;
use crate::media::{self, MediaCache};
use crate::media_list::{AROUND, Answer, Ask, Listed, MediaList, Showing};
use crate::model_mentions::KnownModel;
use crate::outbox::{Outbox, Outgoing};
use crate::picks::Picks;
use crate::preferences;
use crate::pull_request;
use crate::read_ahead::{self, ReadAhead};
use crate::releases;
use crate::render::agents::{self, AgentView, ThreadState};
use crate::render::highlight::{self, Spans};
use crate::render::openui::host::{Out, Programs, TimerKey};
use crate::render::rows::{
    HandoffLabel, OTHER_SERVER, Places, Row, RowKind, Splice, Transcript, Uncoloured, short_model_names,
    with_attachment_chips, with_mentions,
};
use crate::render::{diff, diff_colours};
use crate::ricrac;
use crate::screen::{ScreenStatus, ScreenView};
use crate::search;
use crate::server_groups;
use crate::server_links::{self, LinksView};
use crate::server_mentions::KnownServer;
use crate::server_stats;
use crate::sign_ins::{self, SignIn};
use crate::skills::{self, Named, Offered};
use crate::sync::{self as relay, Origin, SYNC_PROTOCOL};
use crate::terminal::{self, TerminalStatus, TerminalView};
use crate::told::Told;
use crate::voice;
use crate::{activity, usage};
use motile_protocol::alerts::{ENDED_WORK_STAYS_SECS, ServerWork, WorkState};

/// The rows a thread's first event carries: those before its end, or from a little above where the
/// client left it, which fill the tallest viewport. The others follow in pieces of `ROWS_AT_ONCE`, so
/// that the client shows the thread before it has made them ready.
const OPENING_ROWS: usize = 100;
const OPENING_ROWS_ABOVE: usize = 20;
const ROWS_AT_ONCE: usize = 100;
/// How many threads the client left stay open and current, so that going back to one is instant.
const LEFT_OPEN: usize = 10;
/// How recent a press has to be to be told again to a server that connects again: older, the server
/// pushes the phones at once anyway.
const PRESS_RETOLD_WITHIN: Duration = Duration::from_secs(2 * 60);
/// Streamed text is rendered at most this often.
const RENDER_EVERY: Duration = Duration::from_millis(33);
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// How long a tool call isn't followed after its server went away.
const WATCH_AGAIN: Duration = Duration::from_secs(2);
/// How much of what a followed tool call printed is kept while it runs, in bytes.
const PRINTED_KEPT: usize = 128 * 1024;
const TICK: Duration = Duration::from_secs(2);
/// How long a server's update is still shown while the server can't be reached to confirm it.
const UNCONFIRMED_UPDATE: Duration = Duration::from_secs(60);
/// How long a client that asked for earlier turns waits for the answer that there are none to be had,
/// as while the server is away.
const EARLIER_AGAIN: Duration = Duration::from_secs(1);
/// How often the client is told how far a download is.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// How often a thread's agents are sent while they change: many starting at once redraw the
/// client's list a few times a second, not once for each.
const AGENTS_EVERY: Duration = Duration::from_millis(100);
/// Where the images among a server's files are kept while they are shown, in the data folder.
const SHOWN_FILES: &str = "files";
/// How many ticks pass between account checks when nobody is waiting for a server.
const ACCOUNT_CHECK_TICKS: u64 = 30;
/// How often the bots' texts of times are looked at again, every ten seconds.
const BOT_TEXTS_TICKS: u64 = 5;
/// How often the client looks for limits that have grown old, about once a minute.
const LIMITS_CHECK_TICKS: u64 = 30;
/// How often the client looks for read threads that have been quiet long enough to archive.
const AUTO_ARCHIVE_TICKS: u64 = 30;
/// The servers before this one don't keep what their agents spend.
const USAGE_PROTOCOL: u32 = 10;
/// The first protocol whose servers keep what was done.
const ACTIVITY_PROTOCOL: u32 = 40;
/// The servers before this one can't say what the agents' accounts have used of their plans.
const LIMITS_PROTOCOL: u32 = 17;
/// The servers before this one can't search their threads' messages.
const SEARCH_PROTOCOL: u32 = 26;
/// The first protocol whose servers keep the state of programs and run their tools and lookups:
/// `SetUi`, `UiTool`, `UiImages`, `UiRoute`, and a message's `context`.
const UI_PROTOCOL: u32 = 34;
/// The first protocol whose servers know side chats.
const SIDE_CHAT_PROTOCOL: u32 = 44;

/// A fork made on a server that the core waits to hear of, and then answers with.
struct Forking {
    id: u64,
    server_id: String,
    source_id: String,
    thread_id: String,
    /// Its first message.
    message: Option<Outgoing>,
}

/// The first protocol whose servers find in a thread for a client that lacks some of it.
const FIND_PROTOCOL: u32 = 64;
/// How long the search has to stay as it is before the servers are asked.
const SEARCH_DELAY: Duration = Duration::from_millis(120);
/// How long a search waits for a server.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the Limits tab waits for the gateway's accounts.
const GATEWAY_LIMITS_WAIT: Duration = Duration::from_secs(8);
/// How many images, videos and files are fetched at once.
const MEDIA_AT_ONCE: usize = 16;
/// How long a page of images and videos that didn't come waits to be asked for again.
const MEDIA_RETRY: Duration = Duration::from_secs(3);
/// What a server said of its agents' accounts is read again once it is this old.
const LIMITS_STALE: Duration = Duration::from_secs(5 * 60);
/// How long the core may take over one input before the log says so.
const BUSY_AFTER: Duration = Duration::from_secs(1);
/// How long a message that didn't reach its server waits before it is sent again.
const OUTBOX_RETRY: Duration = Duration::from_secs(3);
/// How long a message waits for its server's answer before it is taken as lost and sent again,
/// longer than the server takes over one.
const OUTBOX_ANSWER_WITHIN: Duration = Duration::from_secs(120);
/// How often the user's time that didn't reach its server is sent again, in ticks.
const ENGAGED_RETRY_TICKS: u64 = 30;
/// An endpoint that reached no server for this long is replaced, in case the fault is its own.
const WEDGED_AFTER: Duration = Duration::from_secs(60);
/// How long after a server connects or the account changes the servers' threads are copied.
const RELAY_SOON: Duration = Duration::from_secs(2);
/// How long after a thread changes the servers' threads are copied, so a turn's changes go together.
const RELAY_AFTER_CHANGE: Duration = Duration::from_secs(10);
/// How many ticks pass between rounds of copying when nothing asks for one, about five minutes.
const RELAY_TICKS: u64 = 150;
/// A round of copying that ends sooner than this never shows under its servers: a turn's few
/// changes would only make the line flicker.
const RELAY_QUIET: Duration = Duration::from_secs(3);
/// How often a longer round says how far it is. It carries many batches a second, and every time
/// the clients are told of all their servers.
const RELAY_SHOWN_EVERY: Duration = Duration::from_millis(250);

pub type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Clone)]
pub struct Handle {
    inputs: mpsc::UnboundedSender<Input>,
}

impl Handle {
    pub fn send(&self, id: u64, command: Command) {
        let _ = self.inputs.send(Input::Command { id, command, at: Instant::now() });
    }

    /// Disconnects from the servers and ends the core. What it knows is already in the cache.
    pub fn stop(&self) {
        let _ = self.inputs.send(Input::Stop);
    }
}

enum Input {
    Command {
        id: u64,
        command: Command,
        /// When the client sent it.
        at: Instant,
    },
    /// The rows of an open thread that finding searches, read.
    FindIndexed {
        thread_id: String,
        entries: Vec<find::Entry>,
    },
    Link(String, LinkEvent),
    /// A server answered with a project's skills, or couldn't.
    SkillsListed {
        asked: skill_lists::Asked,
        result: Result<Vec<AccountSkills>, String>,
    },
    Endpoint {
        key: String,
        result: Result<Endpoint, String>,
    },
    AccountChecked {
        key: String,
        result: Result<Me, String>,
    },
    /// The auth server answered the links `SetServerLinks` number `generation` gave it.
    LinksSet {
        generation: u64,
        result: Result<Vec<ServerLink>, String>,
    },
    SignedIn {
        id: u64,
        result: Result<Me, String>,
    },
    Highlighted {
        thread_id: String,
        row_id: String,
        para: Option<usize>,
        code: String,
        spans: Spans,
    },
    IconFetched {
        server_id: String,
    },
    /// A server's machine stopped being followed, as it went away or couldn't say.
    StatsEnded {
        server_id: String,
    },
    /// The server refused to delete the threads, or couldn't be asked.
    DeleteFailed {
        server_id: String,
        thread_ids: Vec<String>,
    },
    /// A server forked a thread, or refused to.
    Forked {
        forking: Forking,
        result: Result<(), String>,
    },
    /// The server refused what a client shows already, which the client takes back.
    ThreadRefused {
        server_id: String,
        thread_id: String,
    },
    /// The auth server didn't delete the server completely.
    ServerDeleteFailed {
        server_id: String,
    },
    /// The server took what a writer of it runs.
    WriterSet {
        server_id: String,
        purpose: WriterPurpose,
        pick: WriterPick,
    },
    /// The server took what it is to do with pull requests by itself.
    PullRequestSettingsSet {
        server_id: String,
        settings: PullRequestSettings,
    },
    /// The server took what it is to go on with by itself.
    ContinueSettingsSet {
        server_id: String,
        settings: ContinueSettings,
    },
    /// The server took which account its threads take by themselves.
    AccountSwitchingSet {
        server_id: String,
        settings: AccountSwitching,
    },
    /// The agents of an open thread changed since they were last sent, and may be sent again.
    AgentsDue {
        thread_id: String,
    },
    /// The server turned computer use on or off; it says how that goes as it does.
    ComputerUseSet {
        server_id: String,
        enabled: bool,
    },
    AnswerDialogsSet {
        server_id: String,
        enabled: bool,
    },
    AutoApproveSet {
        server_id: String,
        enabled: bool,
    },
    AutoUpdateSet {
        server_id: String,
        enabled: bool,
    },
    /// The server took the instructions for naming its branches, or went back to its own.
    BranchInstructionsSet {
        server_id: String,
        instructions: Option<String>,
    },
    RandomBranchSuffixSet {
        server_id: String,
        enabled: bool,
    },
    MediaFetched {
        id: String,
        result: Result<String, String>,
    },
    /// The rows of the thread's messages the server found the query's words in.
    FoundInThread {
        thread_id: String,
        query: String,
        entries: Vec<find::Entry>,
    },
    /// What a server found for the search, and whether it was the last to answer.
    Searched {
        /// The command panel's search, not the sidebar's.
        panel: bool,
        query: String,
        asked: String,
        found: Vec<search::Found>,
        last: bool,
    },
    /// A server took the bucket this device keeps, or couldn't.
    BackupGiven {
        server_id: String,
        result: Result<(), String>,
    },
    /// The auth server answered the push registration, `None` for stopping the pushes.
    PushAnswered {
        sent: Option<PushRegistration>,
        taken: bool,
    },
    /// The first server checked the bucket: this device keeps it now.
    BackupChecked {
        bucket: Option<Bucket>,
    },
    /// Time to copy the servers' threads between them.
    Relay,
    RelayProgress(relay::Progress),
    Relayed(relay::Round),
    /// A server's copy of a removed server's projects and threads.
    CopiesFetched {
        origin: String,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        bots: Vec<CopiedBot>,
    },
    /// A server took over these bots of a removed server, which its copies no longer offer.
    BotsRestored {
        origin: String,
        bot_ids: Vec<String>,
    },
    /// A page of a thread the server sent, and the commands that wait for it.
    PageFetched {
        thread_id: String,
        at: PageAt,
        result: Result<(Vec<Item>, u64, u64), String>,
    },
    /// A page of a thread's images and videos for the list of that id, or why not.
    ThreadMediaFetched {
        thread_id: String,
        listed: Listed,
        list: u64,
        result: Result<Answer, String>,
    },
    /// It is time to ask again for the pages that didn't come.
    ThreadMediaRetry {
        thread_id: String,
    },
    /// A page of the highlights a thread's server has, or why not.
    ThreadHighlightsFetched {
        thread_id: String,
        result: Result<highlights::Answer, String>,
    },
    /// A tool call's item in full.
    /// What a followed tool call printed since.
    ToolPrinted {
        thread_id: String,
        item_id: String,
        text: String,
    },
    ToolCallFetched {
        thread_id: String,
        item_id: String,
        result: Result<Item, String>,
    },
    /// A server deleted a removed server's threads from its copy.
    CopyDeleted {
        origin: String,
        thread_ids: Vec<String>,
    },
    /// What came back for the question `serial` in the command panel.
    Ask {
        serial: u64,
        heard: ask::Heard,
    },
    /// The transcript another server's copy has of a thread whose own server is away.
    CopiedAround {
        thread_id: String,
        item_id: String,
        items: Vec<Item>,
    },
    /// A server's copy of the transcript of a removed server's thread.
    CopyOpened {
        thread_id: String,
        result: Result<Vec<Item>, String>,
    },
    Uploaded {
        key: String,
        result: Result<Value, String>,
    },
    /// What to show again at once next time, kept in the cache.
    Keep {
        key: String,
        value: Value,
    },
    /// A bot's `AGENTS.md`, read or written.
    Instructions {
        server_id: String,
        bot_id: String,
        text: String,
    },
    /// A bot's page that was asked for: it, its program and the state it was left in.
    PageLoaded {
        chat_id: String,
        slug: String,
        result: Result<(motile_protocol::wire::Page, String, Value), String>,
    },
    /// What a program's tool call answered.
    UiToolDone {
        thread_id: String,
        row_id: String,
        serial: u64,
        call: u64,
        result: Result<Value, ToolError>,
    },
    UiTick {
        thread_id: String,
        key: TimerKey,
    },
    /// Time for the programs' saves and lookups that wait.
    UiWake {
        thread_id: String,
    },
    UiImagesFound {
        thread_id: String,
        query: String,
        images: Vec<Media>,
    },
    UiRouted {
        thread_id: String,
        stops: Vec<[f64; 2]>,
        points: Option<Vec<[f64; 2]>>,
    },
    UiHighlighted {
        thread_id: String,
        language: String,
        code: String,
    },
    /// From the link to the gateway with that key.
    Gateway {
        key: String,
        event: GatewayEvent,
    },
    /// What the gateway answered the command `id` with, other than its state.
    GatewayAnswered {
        id: u64,
        answer: GatewayReply,
    },
    /// The gateway finished the sign-in, or couldn't; for the command `reply_to`, when one waits.
    GatewaySignInEnded {
        sign_in: String,
        reply_to: Option<u64>,
        result: Result<GatewayState, String>,
    },
    /// Whether `server_id` kept the stretches that started at `started`.
    EngagedSent {
        server_id: String,
        started: Vec<f64>,
        kept: bool,
    },
    /// What the server answered a message of the outbox with.
    Delivered {
        message_id: String,
        result: Result<Message, String>,
    },
    /// Time to send again what didn't reach its server.
    SendOutbox,
    Render,
    Tick,
    Stop,
}

struct Server {
    device: Device,
    /// The server was removed from the account. Its threads are the copies its account's other
    /// servers keep.
    removed: bool,
    link: Option<Arc<Link>>,
    status: Status,
    /// Since when the server hasn't been reached, while it isn't.
    away_since: Option<Instant>,
    /// When the connection to the server was lost, in seconds since the epoch, while it is.
    lost_at: Option<f64>,
    /// The client failed to reach it and hasn't since: its threads show how they last were.
    out_of_reach: bool,
    info: Option<ServerInfo>,
    /// What its agents' accounts had used when it last said, and when that was.
    limits: Vec<AgentLimits>,
    limits_read_at: Option<f64>,
    /// Its threads, and its bots' chats, which are never listed as threads.
    threads: HashMap<String, Thread>,
    /// Its bots, by their ids.
    bots: HashMap<String, Bot>,
    /// Its group chats, by their ids. Their chats are among `threads`, never listed as threads.
    groups: HashMap<String, GroupChat>,
    /// Its bots' `AGENTS.md` as last read, by their ids, which their settings open with at once.
    instructions: HashMap<String, String>,
    /// A removed server's bots that another server can take over, as the copy has them.
    copied_bots: Vec<CopiedBot>,
}

impl Server {
    fn short_model_names(&self) -> HashMap<String, String> {
        let listed = self.info.iter().flat_map(|info| &info.models);
        let set = self.threads.values().map(|thread| &thread.model).chain(self.bots.values().map(|bot| &bot.model));
        let threads_ran = self.threads.values().map(|thread| &thread.last_run);
        let ran = threads_ran.chain(self.bots.values().map(|bot| &bot.last_run)).flatten().map(|run| &run.model);
        short_model_names(listed, set.chain(ran).flatten())
    }

    /// The icon its machine says it is, or the default one.
    fn detected_icon(&self) -> &'static str {
        let machine = self.info.as_ref().and_then(|info| info.machine.as_ref());
        machine.and_then(|machine| server_icon(machine.icon.as_deref()?)).unwrap_or(DEFAULT_SERVER_ICON)
    }

    fn icon(&self) -> &'static str {
        self.device.icon.as_deref().and_then(server_icon).unwrap_or_else(|| self.detected_icon())
    }

    fn known(&self) -> KnownServer {
        KnownServer {
            id: self.device.public_key.clone(),
            name: short_name(&self.device.name),
            icon: self.icon().to_string(),
            about: self
                .info
                .as_ref()
                .and_then(|info| info.machine.as_ref())
                .map(|machine| machine.os.clone())
                .unwrap_or_default(),
            group: false,
        }
    }
}

/// What a quote's or an answer's chip lights once its reply is in sight, or the row Show in Chat
/// brings into sight and the image or the video it lights there.
#[derive(Clone, Debug)]
enum Pointed {
    /// The words it quotes.
    Words(String),
    Highlight(Highlight),
    /// The whole reply.
    Reply,
    Shown {
        row_id: String,
        media: Option<String>,
    },
    /// The current match of the search in the thread.
    Found,
}

struct OpenThread {
    server_id: String,
    transcript: Transcript,
    /// Whether the thread has turns before the ones in the transcript, in the cache or on the server.
    earlier: bool,
    /// The stretches of `seq` between the loaded turns that a jump went past, shown as gaps.
    unloaded: Vec<Range<u64>>,
    /// The stretch around an item that came from another server's copy while the thread's own is
    /// away. The cache doesn't keep it, as the copy may be behind.
    copied: Option<(String, Range<u64>)>,
    /// What of the thread the cache has every item of. A change to an item outside it is left out:
    /// the item comes whole with its page.
    held: Held,
    /// Set while a thread the cache had no copy of catches up: the copy starts from there once
    /// synced.
    copy_from: Option<u64>,
    /// The item to bring into sight once its page is here, and what of it a quote's chip lights.
    reveal: Option<(String, Option<Pointed>)>,
    /// The page the reveal waits for: no other one takes it.
    reveal_page: Option<String>,
    /// The rows of the page a reveal came with, sent after the reveal: the client stops following
    /// the end before they come, and doesn't trim them away again.
    rows_after_reveal: Vec<Splice>,
    /// The pages and tool calls being fetched, each with the commands that wait for it.
    fetching: HashMap<String, Waiting>,
    /// The server finding the search's words in the thread, for what this device lacks of it.
    finding: Option<AbortHandle>,
    /// Whether the catch-up is done and updates now arrive in revision order.
    live: bool,
    rev: u64,
    /// The tool calls that started an agent, in order.
    agents: Vec<Item>,
    /// How the threads its agents work in are doing, by their ids.
    threads: HashMap<String, ThreadState>,
    /// The agent whose transcript the client shows: the tool call that started it, and what it did.
    agent: Option<(String, Transcript)>,
    /// Items whose streamed text hasn't been rendered yet.
    unrendered: HashSet<String>,
    /// Items whose streamed text isn't in the cache yet.
    unsaved: HashSet<String>,
    saved_at: Instant,
    /// The programs its rows show, running.
    programs: Programs,
    /// The rows the client shows now.
    in_view: HashSet<String>,
    /// The timers of its programs, which stop with it.
    ui_timers: UiTimers,
    /// The open tool rows whose calls run, followed for what they print.
    watched: Watched,
    /// When the client left it. It stays open and current until it is one too many, but the client
    /// isn't told about it.
    left: Option<Instant>,
    /// What the client finds in it, while it does.
    find: Option<Find>,
    /// Its images and videos, once the Media tab or the viewer asked for them.
    media: ThreadMedia,
    /// Its highlights, once the Highlights tab asked for them.
    highlights: Option<Highlights>,
    /// The colours of its last diffs, while the client shows it.
    diff_colours: Arc<diff_colours::Kept>,
    /// When its agents were last sent, and whether a change waits to be.
    agents_sent: Option<Instant>,
    agents_due: bool,
}

/// An image, a video or a file that is fetched, or waits for others to be.
struct MediaFetch {
    link: Arc<Link>,
    /// The commands that wait for it.
    waiting: Vec<u64>,
    /// When it was last asked for, among the others.
    asked: u64,
    running: Option<AbortHandle>,
}

/// The images and videos of a thread that the Media tab has loaded, and those the viewer has.
#[derive(Default)]
struct ThreadMedia {
    tab: Option<MediaList>,
    viewer: Option<MediaList>,
    /// Whether the pages that didn't come are asked for again soon.
    retrying: bool,
}

impl ThreadMedia {
    fn list(&mut self, listed: Listed) -> &mut Option<MediaList> {
        match listed {
            Listed::Tab => &mut self.tab,
            Listed::Viewer => &mut self.viewer,
        }
    }

    fn lists(&mut self) -> impl Iterator<Item = &mut MediaList> {
        self.tab.iter_mut().chain(self.viewer.iter_mut())
    }
}

/// The commands that wait for a fetch, and whether one of them wants every turn back to the first.
#[derive(Default)]
struct Waiting {
    ids: Vec<u64>,
    all: bool,
}

/// A place the client left a transcript at, with the item of its row, which the transcript loads
/// back to when the thread opens again. A thread's own is kept in the cache, so that it opens there
/// after the client quits too.
#[derive(serde::Serialize, serde::Deserialize)]
struct Place {
    at: ScrollAt,
    item: String,
    seq: u64,
}

impl Place {
    /// The place among the rows, or the top of the first row of its item when its row is gone.
    fn among(&self, rows: &[Row]) -> Option<ScrollAt> {
        if rows.iter().any(|row| row.id == self.at.row_id) {
            return Some(self.at.clone());
        }
        let row = rows.iter().find(|row| row.item == self.item)?;
        Some(ScrollAt { row_id: row.id.clone(), delta: 0.0 })
    }
}

/// The thread's items with the loaded ones in place of the cached, in order.
fn loaded_over_cached(mut items: Vec<Item>, loaded: Vec<Item>) -> Vec<Item> {
    let mut indices = HashMap::with_capacity(items.len() + loaded.len());
    for (index, item) in items.iter().enumerate() {
        indices.entry(item.id.clone()).or_insert(index);
    }
    for item in loaded {
        match indices.get(&item.id) {
            Some(&index) => items[index] = item,
            None => {
                indices.insert(item.id.clone(), items.len());
                items.push(item);
            }
        }
    }
    items.sort_by_key(|item| item.seq);
    items
}

fn has_programs(rows: &[Row]) -> bool {
    rows.iter().any(|row| matches!(row.kind, RowKind::Ui { .. }))
}

/// The rows of a thread that opens as the splices that send them: first those at its end, or from
/// a little above the row at `anchor`, then the others in pieces, the ones after them first.
fn opening(mut rows: Vec<Row>, anchor: Option<usize>) -> Vec<Splice> {
    let start = match anchor {
        Some(anchor) => anchor.saturating_sub(OPENING_ROWS_ABOVE),
        None => rows.len().saturating_sub(OPENING_ROWS),
    };
    let after = rows.split_off((start + OPENING_ROWS).min(rows.len()));
    let shown = rows.split_off(start.min(rows.len()));
    let mut count = shown.len();
    let mut splices = vec![Splice { start: 0, remove: 0, rows: shown }];
    let mut after = after.into_iter().peekable();
    while after.peek().is_some() {
        let piece: Vec<Row> = after.by_ref().take(ROWS_AT_ONCE).collect();
        let len = piece.len();
        splices.push(Splice { start: count, remove: 0, rows: piece });
        count += len;
    }
    while !rows.is_empty() {
        let piece = rows.split_off(rows.len().saturating_sub(ROWS_AT_ONCE));
        splices.push(Splice { start: 0, remove: 0, rows: piece });
    }
    splices
}

/// Places the turns the cache holds before the first loaded one in front of it, to be shown with
/// their gaps.
fn put_held_before(cache: &Cache, thread_id: &str, open: &mut OpenThread) {
    let Some(first) = open.transcript.first_seq() else { return };
    open.transcript.place(cache.held_before(thread_id, first));
}

/// Shows the gaps between the transcript's items: what the cache doesn't have, and what a jump
/// went past.
fn regap(open: &mut OpenThread) -> Option<Splice> {
    let (first, last) = (open.transcript.first_seq(), open.transcript.last_seq());
    open.unloaded.retain(|range| first.is_some_and(|first| range.start > first) && !range.is_empty());
    let gaps = match (first, last) {
        (Some(first), Some(last)) => {
            cache::merged(open.held.gaps(first, last).into_iter().chain(open.unloaded.clone()))
        }
        _ => Vec::new(),
    };
    let gaps = match &open.copied {
        Some((_, copied)) => without(&gaps, copied),
        None => gaps,
    };
    open.transcript.set_gaps(gaps)
}

/// The ranges without what `cut` covers.
fn without(ranges: &[Range<u64>], cut: &Range<u64>) -> Vec<Range<u64>> {
    if cut.is_empty() {
        return ranges.to_vec();
    }
    ranges
        .iter()
        .flat_map(|range| [range.start..range.end.min(cut.start), range.start.max(cut.end)..range.end])
        .filter(|range| !range.is_empty())
        .collect()
}

/// Loads a page of turns before the item at `seq` and a page after it from the cache, which holds
/// it, and not the turns between them and the loaded ones, which a gap row stands for until it is
/// reached: going far back costs what is shown, not what lies between.
fn load_around(
    cache: &Cache,
    thread_id: &str,
    transcript: &mut Transcript,
    unloaded: &mut Vec<Range<u64>>,
    earlier: &mut bool,
    seq: u64,
) {
    let items = transcript.items();
    if items.binary_search_by_key(&seq, |item| item.seq).is_ok() {
        return;
    }
    let floor = items.iter().rev().find(|item| item.seq < seq).map_or(0, |item| item.seq + 1);
    let ceiling = items.iter().find(|item| item.seq > seq).map_or(u64::MAX, |item| item.seq);
    let first = transcript.first_seq();
    let before = cache.run_before(thread_id, seq + 1, floor);
    let after = cache.run_after(thread_id, seq + 1, ceiling);
    if first.is_none_or(|first| seq < first) {
        *earlier = before.from > 0;
        unloaded.extend(first.map(|first| after.to..first));
    }
    *unloaded = without(unloaded, &(before.from..after.to));
    transcript.place(before.items.into_iter().chain(after.items).collect());
}

/// The threads the client `had`, with the ones that changed since and without the ones that were
/// deleted, the latest first.
fn with_changes(had: Option<&HashMap<String, Thread>>, changed: Vec<Thread>, removed: &[String]) -> Vec<Thread> {
    let mut threads = had.cloned().unwrap_or_default();
    for id in removed {
        threads.remove(id);
    }
    threads.extend(changed.into_iter().map(|thread| (thread.id.clone(), thread)));
    let mut threads: Vec<Thread> = threads.into_values().collect();
    threads.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
    threads
}

/// The item, with the whole input and output of the tool call `shown` already has when it came
/// cut and is otherwise the same. One that is `followed` keeps what it printed so far: the rest
/// comes with what follows it.
fn keep_whole(mut item: Item, shown: Option<&Item>, followed: bool) -> Item {
    let (ItemKind::Tool { call }, Some(Item { kind: ItemKind::Tool { call: whole }, .. })) = (&mut item.kind, shown)
    else {
        return item;
    };
    if followed && (call.cut || call.status == ToolStatus::Running) && !whole.cut {
        call.input = whole.input.clone();
        call.output = whole.output.clone();
        return item;
    }
    if call.cut && !whole.cut && call.status == whole.status {
        call.input = whole.input.clone();
        call.output = whole.output.clone();
        call.cut = false;
    }
    item
}

/// What a fetch is known by, so that it is asked for once.
fn fetch_key(at: &PageAt) -> String {
    serde_json::to_string(at).unwrap_or_default()
}

#[derive(Default)]
struct UiTimers(HashMap<TimerKey, AbortHandle>);

impl UiTimers {
    fn set(&mut self, key: TimerKey, task: AbortHandle) {
        if let Some(before) = self.0.insert(key, task) {
            before.abort();
        }
    }

    fn stop(&mut self, key: &TimerKey) {
        if let Some(task) = self.0.remove(key) {
            task.abort();
        }
    }
}

impl Drop for UiTimers {
    fn drop(&mut self) {
        self.0.values().for_each(AbortHandle::abort);
    }
}

/// The tool calls a thread follows, by their items, which stop with it.
#[derive(Default)]
struct Watched(HashMap<String, AbortHandle>);

impl Drop for Watched {
    fn drop(&mut self) {
        self.0.values().for_each(AbortHandle::abort);
    }
}

impl Watched {
    fn follows(&self, item_id: &str) -> bool {
        self.0.get(item_id).is_some_and(|task| !task.is_finished())
    }

    fn stop(&mut self, item_id: &str) {
        self.0.remove(item_id).iter().for_each(AbortHandle::abort);
    }
}

/// A bot's page the client shows, running beside its chat.
struct OpenPage {
    server_id: String,
    bot_id: String,
    slug: String,
    /// The version shown, none until it is here.
    version: Option<u64>,
    programs: Programs,
    ui_timers: UiTimers,
}

/// A server's screen a view shows: what it is shown at and where its input goes.
struct WatchedScreen {
    server_id: String,
    /// The bot whose screen of its own it is.
    bot_id: Option<String>,
    inputs: mpsc::UnboundedSender<ScreenInput>,
    task: AbortHandle,
    size: (u32, u32),
}

struct Core {
    config: Config,
    sink: EventSink,
    inputs: mpsc::UnboundedSender<Input>,
    link_events: mpsc::UnboundedSender<(String, LinkEvent)>,
    auth: AuthClient,
    cache: Cache,
    outbox: Outbox,
    picks: Picks,
    /// The user's time in the client, and the stretches of it on their way to the servers.
    engagement: Engagement,
    /// The servers being sent stretches now.
    sending_engaged: HashSet<String>,
    key: Arc<DeviceKey>,
    endpoint: Option<Endpoint>,
    /// The account's relay the endpoint follows; None while it uses Motile's.
    followed_relay: Option<String>,
    /// Whether the client was paused, asleep or suspended, or in the background, where Android
    /// may cut its network without pausing it. The links ask it too.
    away: Away,
    /// When the endpoint last had a server answer it, or was opened.
    reached_at: Instant,
    /// The key of the endpoint being opened, while it is.
    binding: Option<String>,
    me: Me,
    /// The links just given to the auth server, shown until it answers, by the number of the
    /// change.
    links_given: Option<(u64, Vec<ServerLink>)>,
    links_changes: u64,
    account_error: Option<String>,
    servers: Vec<Server>,
    open: HashMap<String, OpenThread>,
    /// The bots' pages the client shows, by their bots' chats.
    pages: HashMap<String, OpenPage>,
    /// Where the client left each transcript, by its thread and its agent.
    places: HashMap<(String, Option<String>), Place>,
    /// How many lists of images and videos were made, which tells them apart.
    media_lists: u64,
    /// How many images, videos and files were asked for, which orders them.
    media_asks: u64,
    /// Active threads that aren't open, kept current in the cache.
    followed: HashMap<String, Followed>,
    /// The secret and the state of the sign-in the browser is busy with.
    pending_sign_in: Option<(String, String)>,
    watch_servers: bool,
    render_scheduled: bool,
    ticks: u64,
    /// The icon files that have been asked for, so none is asked for twice.
    icons_asked: HashSet<String>,
    /// The threads asked to be deleted, until their servers say they are.
    deleting: HashSet<String>,
    forking: Vec<Forking>,
    /// The threads this client asked to archive, with when they had gone quiet then, so a thread
    /// is asked once until something happens in it again.
    auto_archived: HashMap<String, f64>,
    /// The servers being deleted completely, until they leave the account's.
    deleting_servers: HashSet<String>,
    media: Arc<MediaCache>,
    read_ahead: Arc<std::sync::Mutex<ReadAhead>>,
    /// How many bytes the fetched images and videos may take.
    media_limit: u64,
    /// The commands waiting for each image, video or file that is being fetched, and what stops it.
    media_fetches: HashMap<String, MediaFetch>,
    /// The photos each server found for programs' queries, so that a thread opened again shows them
    /// at once.
    photos: HashMap<String, HashMap<String, Vec<Media>>>,
    /// The files on their way to a server, by the key the client gave: the command that waits for
    /// each, and what stops it.
    uploads: HashMap<String, (u64, AbortHandle)>,
    /// The folders last listed for `browse`: of which server and directory, and whether with the
    /// hidden ones.
    browsed: Browsed,
    /// The images last listed for `project_images`: of which server and project, and the
    /// project's folder with the paths inside it.
    searched_images: SearchedImages,
    skills: skill_lists::SkillLists,
    /// The servers that couldn't update themselves, with the version they said it at.
    updates_by_hand: Arc<std::sync::Mutex<HashMap<String, String>>>,
    /// The newest release the client found, and the version each server was last told of.
    latest_release: Option<String>,
    told_of_release: HashMap<String, String>,
    keybindings: Keybindings,
    notifications: alerts::Settings,
    heard: alerts::Heard,
    badge: RefCell<alerts::Badge>,
    /// What the agents do changed since it was last told; it is told on the next tick.
    work_changed: std::cell::Cell<bool>,
    told: RefCell<Told>,
    work: Vec<motile_protocol::alerts::ServerWork>,
    /// What the phone gave for its pushes, sent to the auth server again when the settings change
    /// and until the auth server takes it.
    push_device: Option<alerts::PushDevice>,
    push_retry: alerts::PushRetry,
    /// The client is in front, with a window of it the user can see.
    focused: bool,
    /// When the user last pressed something in the client, which the servers were told.
    pressed: Option<Instant>,
    /// When the user last left the client, before which no press is told again.
    left_at: Option<Instant>,
    search: Search,
    panel: panel::Panel,
    ask: ask::Ask,
    file_searches: panel::FileSearches,
    relay: Relay,
    gateway: Gateway,
    backup: Backup,
    /// Transcripts leave out what each turn changed.
    changes_hidden: bool,
    /// The servers whose machine a dropdown shows, and what follows it.
    watched_stats: HashMap<String, AbortHandle>,
    watched_screens: HashMap<String, WatchedScreen>,
    /// Each bot as the client was last told it, so that a view whose texts went on as time passed
    /// is told again, and an unchanged one isn't.
    shown_bots: HashMap<String, BotView>,
    /// Each group chat as the client was last told it.
    shown_groups: HashMap<String, GroupView>,
    /// The terminals views show, by terminal.
    watched_terminals: HashMap<String, terminal::Watched>,
    voice: Voice,
    /// The preferences set on this device, which the servers are given.
    preferences: Preferences,
    /// The account's preferences as the client was last told them, once it was.
    preferences_shown: Option<BTreeMap<String, Value>>,
    /// What every window has been told of the servers, once they were.
    servers_shown: Option<ShownServers>,
    /// What every window has been told has to be signed in again, once they were.
    sign_ins_shown: Option<Vec<SignIn>>,
}

/// What `emit_servers` tells of the servers.
#[derive(Clone, PartialEq)]
struct ShownServers {
    servers: Vec<ServerView>,
    backup: BackupView,
    all_servers: AllServersView,
    links: LinksView,
}

/// Voice input as the core has it: the device's settings and models, the dictations on their way
/// and the projects' dictionaries last told.
struct Voice {
    settings: voice::Settings,
    device: Arc<motile_voice::Models>,
    sessions: voice::Sessions,
    project_words: HashMap<(String, String), Vec<VoiceWord>>,
}

/// The account's gateway, as far as the client knows it.
#[derive(Default)]
struct Gateway {
    /// A view that shows it is open.
    watching: bool,
    link: Option<Arc<GatewayLink>>,
    status: gateway::Status,
    /// Its last state, with its key.
    state: Option<(String, GatewayState)>,
    /// When it last said its state.
    heard_at: Option<f64>,
    sign_in: Option<gateway::SignIn>,
    /// The account the sign-in being started signs in again.
    signing_in_again: Option<String>,
}

/// The account's bucket, as this device keeps it and gives it to the servers.
struct Backup {
    saved: backup::Saved,
    /// The servers being given the bucket now.
    giving: HashSet<String>,
    /// Why a server couldn't take it, by server id, until it connects again.
    failed: HashMap<String, String>,
}

/// The rounds that copy the servers' threads between them.
#[derive(Default)]
struct Relay {
    running: bool,
    /// Something changed while a round ran: another follows it.
    again: bool,
    timer: Option<AbortHandle>,
    /// The device is on a network that costs by the byte.
    metered: bool,
    /// How far each server's logs went at the last round.
    marks: HashMap<String, relay::Marks>,
    /// The servers that connected again while a round ran, whose marks from it may be behind.
    reconnected: HashSet<String>,
    /// The removed servers whose copies have been read since the client started.
    read: HashSet<String>,
    /// The bots a server took over since the client started, by the removed server they were
    /// on, which the other servers' copies may still list until they hear of it.
    restored: HashSet<(String, String)>,
    /// What the running round carries, with how far each log has reached.
    copying: Vec<(relay::Transfer, u64)>,
    /// When the running round planned what it carries, until the lines under its servers show it.
    quiet_since: Option<Instant>,
    /// When the clients were last told how far the running round is.
    progress_shown: Option<Instant>,
    /// Why the last round couldn't copy to a server, by server id.
    failed: HashMap<String, relay::Failure>,
    /// The servers the last round left behind until a network that isn't metered.
    waiting: HashSet<String>,
    /// When a round last left each server's copies whole.
    synced_at: HashMap<String, f64>,
}

impl Relay {
    /// Whether the clients are told how far the round is at `now`.
    fn shows_progress(&mut self, now: Instant) -> bool {
        let lately = self.progress_shown.is_some_and(|shown| now.duration_since(shown) < RELAY_SHOWN_EVERY);
        if self.quiet_since.is_some() || lately {
            return false;
        }
        self.progress_shown = Some(now);
        true
    }
}

mod ask;
mod panel;
mod skill_lists;

/// A search through the messages: the sidebar's or the command panel's.
#[derive(Default)]
struct Search {
    query: String,
    found: Vec<search::Found>,
    asking: Option<AbortHandle>,
}

type Browsed = Arc<std::sync::Mutex<Option<((String, String, bool), Vec<String>)>>>;
type SearchedImages = Arc<std::sync::Mutex<Option<((String, String), (String, Vec<String>))>>>;

/// The core as it was left on this device, before it does anything.
fn load(
    config: Config,
    sink: EventSink,
    inputs: mpsc::UnboundedSender<Input>,
    link_events: mpsc::UnboundedSender<(String, LinkEvent)>,
) -> anyhow::Result<Core> {
    std::fs::create_dir_all(&config.data_dir)
        .with_context(|| format!("{} can't be created.", config.data_dir.display()))?;
    let key = DeviceKey::load_or_create(&key_file(&config))?;
    let cache_path = config.data_dir.join("cache.sqlite");
    let cache = Cache::open(&cache_path)?;
    let places = cache.places().into_iter().map(|(thread_id, place)| ((thread_id, None), place)).collect();
    let media = Arc::new(MediaCache::new(config.data_dir.join("media")));
    let (swept, started) = (media.clone(), SystemTime::now());
    tokio::task::spawn_blocking(move || {
        if let Err(error) = cache::sweep_media_once(&cache_path, |shown| swept.keep_only(shown, started)) {
            tracing::warn!("couldn't sweep the media no thread shows: {error}");
        }
    });

    // The images of files that were looked at last time.
    let _ = std::fs::remove_dir_all(config.data_dir.join(SHOWN_FILES));
    let settings: voice::Settings = cache.kept(voice::SETTINGS_KEY).unwrap_or_default();
    let mut own: Preferences = cache.kept(preferences::CACHE_KEY).unwrap_or_default();
    let defaults = voice::Settings::default().shared();
    for (name, value) in settings.shared().into_iter().filter(|shared| !defaults.contains(shared)) {
        preferences::seed(&mut own, name, value);
    }
    let voice = Voice {
        settings,
        device: voice::device_models(&config.data_dir),
        sessions: voice::Sessions::default(),
        project_words: HashMap::new(),
    };
    Ok(Core {
        auth: AuthClient::new(&config.auth_url),
        me: cache.account().unwrap_or_default(),
        links_given: None,
        links_changes: 0,
        media,
        read_ahead: Arc::default(),
        media_limit: config.media_limit.unwrap_or(media::LIMIT),
        media_fetches: HashMap::new(),
        photos: HashMap::new(),
        uploads: HashMap::new(),
        browsed: Browsed::default(),
        searched_images: SearchedImages::default(),
        skills: skill_lists::SkillLists::default(),
        updates_by_hand: Arc::default(),
        latest_release: None,
        told_of_release: HashMap::new(),
        keybindings: Keybindings::load(&config.data_dir, &config.platform),
        notifications: alerts::Settings::load(&config.data_dir),
        heard: alerts::Heard::default(),
        badge: RefCell::default(),
        work_changed: std::cell::Cell::new(true),
        told: RefCell::default(),
        work: Vec::new(),
        push_device: None,
        push_retry: alerts::PushRetry::default(),
        focused: true,
        pressed: None,
        left_at: None,
        backup: Backup { saved: backup::Saved::load(&config.data_dir), giving: HashSet::new(), failed: HashMap::new() },
        config,
        sink,
        inputs,
        link_events,
        outbox: Outbox::load(&cache),
        picks: Picks::load(&cache),
        engagement: Engagement::load(&cache),
        sending_engaged: HashSet::new(),
        cache,
        key: Arc::new(key),
        endpoint: None,
        followed_relay: None,
        away: Away::new(),
        reached_at: Instant::now(),
        binding: None,
        account_error: None,
        servers: Vec::new(),
        open: HashMap::new(),
        pages: HashMap::new(),
        places,
        media_lists: 0,
        media_asks: 0,
        followed: HashMap::new(),
        pending_sign_in: None,
        watch_servers: false,
        render_scheduled: false,
        ticks: 0,
        icons_asked: HashSet::new(),
        deleting: HashSet::new(),
        forking: Vec::new(),
        auto_archived: HashMap::new(),
        deleting_servers: HashSet::new(),
        search: Search::default(),
        panel: panel::Panel::default(),
        ask: ask::Ask::default(),
        file_searches: panel::FileSearches::default(),
        relay: Relay::default(),
        gateway: Gateway::default(),
        changes_hidden: false,
        watched_stats: HashMap::new(),
        watched_screens: HashMap::new(),
        shown_bots: HashMap::new(),
        shown_groups: HashMap::new(),
        watched_terminals: HashMap::new(),
        voice,
        preferences: own,
        preferences_shown: None,
        servers_shown: None,
        sign_ins_shown: None,
    })
}

/// Starts the core on the current tokio runtime.
pub fn start(config: Config, sink: EventSink) -> anyhow::Result<Handle> {
    let (inputs, mut received) = mpsc::unbounded_channel();
    let (link_events, mut from_links) = mpsc::unbounded_channel();
    let forward = inputs.clone();
    tokio::spawn(async move {
        while let Some((server_id, event)) = from_links.recv().await {
            if forward.send(Input::Link(server_id, event)).is_err() {
                break;
            }
        }
    });
    let ticker = inputs.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            if ticker.send(Input::Tick).is_err() {
                break;
            }
        }
    });

    let mut core = load(config, sink, inputs.clone(), link_events)?;
    // Loading the syntax definitions takes a moment; better now than at the first code block.
    tokio::task::spawn_blocking(|| highlight::highlight("rust", "fn main() {}"));
    tokio::spawn(async move {
        core.begin();
        core.cache.add_item_indexes();
        while let Some(input) = received.recv().await {
            if matches!(input, Input::Stop) {
                break;
            }
            let started = Instant::now();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core.handle(input))).is_err() {
                tracing::error!("the core went on past a panic");
            }
            if started.elapsed() >= BUSY_AFTER {
                tracing::warn!(took_ms = started.elapsed().as_millis() as u64, "the core was busy");
            }
        }
        core.stop().await;
    });
    Ok(Handle { inputs })
}

fn key_file(config: &Config) -> PathBuf {
    config.data_dir.join("device.key")
}

fn unexpected(answer: &Message) -> String {
    format!("Your server gave an unexpected answer. Update it and try again. It said: {answer:?}")
}

fn error_text(error: anyhow::Error) -> String {
    motile_protocol::error_text(&error)
}

/// How long a server may take to ask the auth server again before the change goes on without it.
const REFRESH_ACCESS_WAIT: Duration = Duration::from_secs(5);

/// Has the servers ask the auth server again at once, as `changed` just changed on the account.
async fn refresh_access(servers: Vec<Arc<Link>>, changed: &str) {
    let refreshing: Vec<_> = servers
        .into_iter()
        .map(|link| {
            tokio::spawn(async move {
                tokio::time::timeout(REFRESH_ACCESS_WAIT, link.request(&Request::RefreshAccess)).await
            })
        })
        .collect();
    for refreshed in refreshing {
        match refreshed.await {
            Ok(Ok(Err(error))) => tracing::warn!("a server didn't hear {changed} changed: {}", error_text(error)),
            Ok(Err(_)) => tracing::warn!("a server didn't hear {changed} changed in time"),
            _ => {}
        }
    }
}

/// Whose skills a composer offers.
enum SkillsOf {
    /// A project's: those of the composer's agent's account there.
    Project { project_id: String, account: String },
    /// A bot's chat's: those of its account in its home, `project_id` its chat's.
    Bot { project_id: String },
    /// A group chat's: each member's.
    Group { members: Vec<MemberView> },
}

impl SkillsOf {
    fn projects(&self) -> Vec<String> {
        match self {
            Self::Project { project_id, .. } | Self::Bot { project_id } => vec![project_id.clone()],
            Self::Group { members } => members.iter().map(|member| bot_project_id(&member.bot_id)).collect(),
        }
    }

    /// The account whose skills alone they are.
    fn account(&self) -> Option<String> {
        match self {
            Self::Project { account, .. } => Some(account.clone()),
            Self::Bot { .. } | Self::Group { .. } => None,
        }
    }
}

impl Core {
    fn emit(&self, event: Event) {
        if transcript_of(&event).is_some_and(|thread_id| self.is_left(thread_id)) {
            return;
        }
        let lists = matches!(
            event,
            Event::ThreadUpsert { .. }
                | Event::Threads { .. }
                | Event::ThreadsChanged { .. }
                | Event::ThreadDeleted { .. }
                | Event::BotUpsert { .. }
                | Event::Bots { .. }
                | Event::BotDeleted { .. }
                | Event::GroupUpsert { .. }
                | Event::Groups { .. }
                | Event::GroupDeleted { .. }
        );
        if lists {
            self.work_changed.set(true);
            self.told.borrow_mut().hear(&event);
        }
        (self.sink)(event);
    }

    fn emit_badge(&self) {
        (self.sink)(Event::Badge { count: self.badge.borrow().count() });
    }

    fn is_left(&self, thread_id: &str) -> bool {
        self.open.get(thread_id).is_some_and(|open| open.left.is_some())
    }

    fn reply(&self, id: u64, result: Result<Value, String>) {
        reply(&self.sink, id, result);
    }

    /// Answers a command that changed the thread's rows, which the client shows before it hears this.
    fn reply_after_rows(&self, thread_id: &str, id: u64, result: Result<Value, String>) {
        self.emit(answer(id, result, Some(thread_id.to_string())));
    }

    /// Whether the thread can have side chats: one of the server's own that no agent started and that
    /// is no side chat itself, on a server that knows side chats.
    fn can_have_side_chats(&self, server_id: &str, thread_id: &str) -> bool {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
            return false;
        };
        let protocol = server.info.as_ref().map_or(0, |info| info.protocol);
        let thread = server.threads.get(thread_id);
        protocol >= SIDE_CHAT_PROTOCOL && thread.is_some_and(|thread| thread.parent.is_none() && !is_chat(thread))
    }

    fn commands_of(&self, server_id: &str, thread_id: Option<&str>) -> skills::Commands {
        let Some(thread_id) = thread_id else { return skills::Commands::default() };
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let thread = server.and_then(|server| server.threads.get(thread_id));
        skills::Commands {
            side_chats: self.can_have_side_chats(server_id, thread_id),
            forks: thread.is_some_and(|thread| !thread.running && has_replies_to_fork(server, thread)),
        }
    }

    /// Has the server fork the thread, and sends the fork its first message once it is there.
    fn fork(&mut self, id: u64, server_id: String, source_id: String, turn: Option<String>, first: Option<Outgoing>) {
        let link = match self.link(&server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let thread_id = uuid::Uuid::new_v4().to_string();
        let message = first.map(|first| Outgoing { thread_id: thread_id.clone(), ..first });
        let at = ForkPoint { thread_id: source_id.clone(), turn };
        let request = Request::Fork { id: thread_id.clone(), at };
        let forking = Forking { id, server_id, source_id, thread_id, message };
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            let result = link.request(&request).await.map_err(error_text);
            let result = match result {
                Ok(Message::Sent { .. }) => Ok(()),
                Ok(other) => Err(unexpected(&other)),
                Err(error) => Err(error),
            };
            let _ = inputs.send(Input::Forked { forking, result });
        });
    }

    fn forked(&mut self, forking: Forking, result: Result<(), String>) {
        if let Err(error) = result {
            return self.reply(forking.id, Err(error));
        }
        self.forking.push(forking);
        self.answer_forks();
    }

    /// Answers with the forks whose servers have told of them by now.
    fn answer_forks(&mut self) {
        let servers = &self.servers;
        let told_of = |forking: &Forking| {
            let server = servers.iter().find(|server| server.device.public_key == forking.server_id);
            server.is_none_or(|server| server.threads.contains_key(&forking.thread_id))
        };
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.forking).into_iter().partition(told_of);
        self.forking = waiting;
        for forking in ready {
            let message_id = forking.message.as_ref().map(|message| message.id.clone());
            let answer =
                json!({ "message_id": message_id, "thread_id": forking.thread_id, "fork_of": forking.source_id });
            self.reply(forking.id, Ok(answer));
            if let Some(message) = forking.message {
                self.outbox.add(&self.cache, message);
                self.emit_outbox();
                self.send_outbox();
            }
        }
    }

    /// The threads the agent of a composer on the server can read, for its `@` menu: those of the
    /// server and of the servers it links to that the user started and keeps, and the side chats
    /// of the thread it writes in, but not that thread.
    fn thread_choices(&self, server_id: &str, writing_in: Option<&str>) -> Vec<skills::ThreadChoice> {
        let mut choices = Vec::new();
        for server in self.reached(server_id) {
            let key = server.device.public_key.as_str();
            let projects: HashMap<String, String> =
                self.cache.projects(key).into_iter().map(|project| (project.id, project.name)).collect();
            let elsewhere = (key != server_id).then(|| short_name(&server.device.name));
            for thread in server.threads.values().filter(|thread| !is_chat(thread)) {
                let side_chat = writing_in.is_some() && thread.side_chat_of() == writing_in && key == server_id;
                let started_by_user = thread.parent.is_none();
                let kept = thread.archived_at.is_none() && thread.moved_to.is_none();
                if Some(thread.id.as_str()) == writing_in || !(side_chat || started_by_user && kept) {
                    continue;
                }
                let project = projects.get(&thread.project_id).cloned().unwrap_or_default();
                let description = match &elsewhere {
                    Some(name) if project.is_empty() => name.clone(),
                    Some(name) => format!("{project} · {name}"),
                    None => project,
                };
                choices.push(skills::ThreadChoice {
                    id: thread.id.clone(),
                    title: thread.title.clone(),
                    link: motile_protocol::thread_links::link(Some(key), &thread.id, &thread.title),
                    description: if side_chat { "Side chat".to_string() } else { description },
                    side_chat,
                    updated_at: thread.updated_at,
                });
            }
        }
        choices
    }

    /// The menu of the `@` word that ends `before_cursor`, in a composer on the server that writes
    /// in `thread_id`. What it may offer is only gathered once such a word is typed.
    fn mention_menu(&self, server_id: &str, thread_id: Option<&str>, before_cursor: &str) -> Option<skills::Menu> {
        skills::mentioned(before_cursor)?;
        let members = thread_id.and_then(|thread| self.chat_of(thread)).unwrap_or_default();
        let group = !members.is_empty();
        // A group chat's members start no agents and work on no other server.
        let models = || if group { Vec::new() } else { self.known_models(Some(server_id)) };
        // A bot's chat names only the servers its server controls, where it can start agents.
        let bot_chat = thread_id.is_some_and(|thread| self.is_bot_chat(thread));
        let links = self.commanding_links();
        let controls = |key: &str| key == server_id || server_links::linked(&links, server_id, key);
        let servers = || {
            if group {
                return Vec::new();
            }
            let others = self.servers.iter().filter(|server| {
                let key = server.device.public_key.as_str();
                !server.removed && key != server_id && (!bot_chat || controls(key))
            });
            let mut known: Vec<KnownServer> = others.map(Server::known).collect();
            let groups = self.account_groups().into_iter().zip(self.known_server_groups());
            let offered = groups.filter(|(of, _)| !bot_chat || of.members.iter().any(|key| controls(key)));
            known.extend(offered.map(|(_, group)| group));
            known
        };
        let offered = skills::Mentionable {
            members: &members,
            about: &if group { self.known_bots() } else { Vec::new() },
            bots: &self.bot_choices(server_id, thread_id),
            servers: &servers(),
            models: &models(),
            threads: &self.thread_choices(server_id, thread_id),
            bots_first: group || bot_chat,
        };
        skills::mention_menu(before_cursor, offered)
    }

    /// A new side chat of the thread, as its composer would start a thread: its project, agent,
    /// account, model, effort and access.
    fn side_chat(&self, server_id: &str, parent_id: &str, id: &str) -> Option<NewThread> {
        if !self.can_have_side_chats(server_id, parent_id) {
            return None;
        }
        let server = self.servers.iter().find(|server| server.device.public_key == server_id)?;
        let parent = server.threads.get(parent_id)?;
        Some(NewThread {
            id: Some(id.to_string()),
            project_id: parent.project_id.clone(),
            agent: parent.agent,
            agent_account: Some(parent.agent_account.clone()),
            model: parent.model.clone(),
            effort: parent.effort.clone(),
            access: parent.access,
            worktree: None,
            from: None,
            side_chat_of: Some(parent_id.to_string()),
            server_group: None,
        })
    }

    /// Answers with what `answer` makes of the skills the composer offers, and of each member's
    /// in a group chat.
    fn answer_with_offers(
        &mut self,
        id: u64,
        server_id: String,
        of: SkillsOf,
        guess: bool,
        answer: impl FnOnce(&[Offered], &[(String, String, Vec<Skill>)]) -> Value + Send + 'static,
    ) {
        let (projects, account) = (of.projects(), of.account());
        self.answer_with_listings(id, server_id, projects, account, guess, move |listings| {
            let first = |accounts: &Vec<AccountSkills>| accounts.first().map(|listed| listed.skills.clone());
            match of {
                SkillsOf::Project { account, .. } => {
                    let accounts = listings.first().map(Vec::as_slice).unwrap_or_default();
                    let listed = accounts.iter().find(|listed| listed.account == account);
                    answer(
                        &skills::offered(listed.map(|listed| listed.skills.as_slice()).unwrap_or_default(), false),
                        &[],
                    )
                }
                SkillsOf::Bot { .. } => {
                    let skills = listings.first().and_then(first).unwrap_or_default();
                    answer(&skills::offered(&skills, true), &[])
                }
                SkillsOf::Group { members } => {
                    let members: Vec<(String, String, Vec<Skill>)> = members
                        .into_iter()
                        .zip(listings)
                        .map(|(member, accounts)| (member.bot_id, member.name, first(accounts).unwrap_or_default()))
                        .collect();
                    let named: Vec<(String, Vec<Skill>)> =
                        members.iter().map(|(_, name, skills)| (name.clone(), skills.clone())).collect();
                    answer(&skills::group_offered(&named), &members)
                }
            }
        })
    }

    /// Whether this device never heard some of the skills there are.
    fn lacks_skills(&mut self, server_id: &str, of: &SkillsOf) -> bool {
        let account = of.account();
        of.projects().iter().any(|project_id| !self.heard_skills(server_id, project_id, account.as_deref()))
    }

    /// Whose skills a composer offers: its project's agent's, the bot's whose chat it writes in, or
    /// a group chat's members'. `None` for one with neither.
    fn skills_of(
        &self,
        server_id: &str,
        project_id: String,
        account: String,
        thread_id: Option<&str>,
    ) -> Option<SkillsOf> {
        if let Some(thread_id) = thread_id {
            if let Some(group) = self.shown_groups.values().find(|view| view.group.chat_id == thread_id) {
                return Some(SkillsOf::Group { members: group.faces.clone() });
            }
            let server = self.servers.iter().find(|server| server.device.public_key == server_id);
            let bot = server.and_then(|server| server.bots.values().find(|bot| bot.chat_id == thread_id));
            if let Some(bot) = bot {
                return Some(SkillsOf::Bot { project_id: bot_project_id(&bot.id) });
            }
        }
        (!project_id.is_empty()).then_some(SkillsOf::Project { project_id, account })
    }

    /// Shows what is known from last time, then goes to find out what is true now.
    fn begin(&mut self) {
        self.emit_keybindings();
        self.emit(Event::Notifications { settings: self.notifications });
        self.emit(Event::Badge { count: 0 });
        self.emit_account();
        self.sync_servers();
        self.emit_outbox();
        self.emit(Event::VoiceSettings { settings: self.voice.settings.clone() });
        self.tell_device_voice_models();
        self.emit(Event::StatsPlaceholders {
            loading: server_stats::placeholder("Loading"),
            unknown: server_stats::placeholder("Unknown"),
        });
        self.emit(Event::Restored);
        self.bind_endpoint();
        self.check_account();
    }

    /// The events that show the account as it is now, for a window that opens beside others.
    /// What one of them says of an open thread still goes to the window that has it open.
    fn replay(&mut self) -> Vec<Event> {
        let collected: Arc<std::sync::Mutex<Vec<Event>>> = Arc::default();
        let into = collected.clone();
        let collect: EventSink =
            Arc::new(move |event| into.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(event));
        let live = std::mem::replace(&mut self.sink, collect);
        self.emit_keybindings();
        self.emit(Event::Notifications { settings: self.notifications });
        self.emit_badge();
        self.emit_account();
        self.preferences_shown = None;
        // The other windows aren't told of these, so what they were told stays.
        let (shown, sign_ins_shown) = (self.servers_shown.take(), self.sign_ins_shown.take());
        self.emit_servers();
        self.servers_shown = shown;
        self.sign_ins_shown = sign_ins_shown;
        let server_ids: Vec<String> = self.servers.iter().map(|server| server.device.public_key.clone()).collect();
        for server_id in &server_ids {
            let projects = self.cache.projects(server_id);
            self.emit_projects(server_id, projects);
            let Some(server) = self.servers.iter().find(|server| &server.device.public_key == server_id) else {
                continue;
            };
            let threads = self.thread_views(server_id, server.threads.values().filter(|thread| !is_chat(thread)));
            self.told.borrow_mut().told_one_window(server_id, &threads);
            (self.sink)(Event::Threads { server_id: server_id.clone(), threads });
            self.emit_bots(server_id);
            self.emit_groups(server_id);
        }
        self.emit(Event::Work { servers: self.work.clone() });
        self.emit_gateway();
        self.emit_outbox();
        self.emit(Event::VoiceSettings { settings: self.voice.settings.clone() });
        self.emit(Event::VoiceModels { machine: None, models: self.voice.device.watch().borrow().clone() });
        self.emit(Event::StatsPlaceholders {
            loading: server_stats::placeholder("Loading"),
            unknown: server_stats::placeholder("Unknown"),
        });
        self.emit(Event::Restored);
        self.sink = live;
        let events = std::mem::take(&mut *collected.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        let (of_threads, events): (Vec<Event>, Vec<Event>) =
            events.into_iter().partition(|event| event.thread_id().is_some());
        for event in of_threads {
            (self.sink)(event);
        }
        events
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Command { id, command, at } => self.command(id, command, at),
            Input::FindIndexed { thread_id, entries } => self.find_indexed(&thread_id, entries),
            Input::FoundInThread { thread_id, query, entries } => self.found_in_thread(&thread_id, &query, entries),
            Input::Link(server_id, event) => self.link_event(&server_id, event),
            Input::SkillsListed { asked, result } => self.skills_listed(asked, result),
            Input::Endpoint { key, result } => self.endpoint_bound(&key, result),
            Input::AccountChecked { key, result } => self.account_checked(&key, result),
            Input::LinksSet { generation, result } => self.links_set(generation, result),
            Input::SignedIn { id, result } => self.signed_in(id, result),
            Input::Highlighted { thread_id, row_id, para, code, spans } => {
                let Some(open) = self.open.get_mut(&thread_id) else { return };
                let of_agent = open.agent.as_mut().map(|(_, transcript)| transcript);
                let Some(para) = para else {
                    let stored = open.transcript.set_spans(&row_id, &code, spans.clone())
                        || of_agent.is_some_and(|transcript| transcript.set_spans(&row_id, &code, spans.clone()));
                    if stored {
                        self.emit(Event::Spans { thread_id, row_id, spans });
                    }
                    return;
                };
                if let Some(splice) = open.transcript.set_para_spans(&row_id, para, &code, spans.clone()) {
                    return self.emit_rows(&thread_id, false, splice);
                }
                let splice = of_agent.and_then(|transcript| transcript.set_para_spans(&row_id, para, &code, spans));
                if let Some(splice) = splice {
                    self.emit_agent_rows(&thread_id, false, splice);
                }
            }
            Input::WriterSet { server_id, purpose, pick } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(info) = &mut server.info else { return };
                if purpose == WriterPurpose::Text {
                    info.text_model = pick.model.clone();
                }
                if let Some(writers) = &mut info.writers {
                    match purpose {
                        WriterPurpose::Text => writers.text = pick,
                        WriterPurpose::Dictation => writers.dictation = pick,
                        WriterPurpose::Ask => writers.ask = pick,
                    }
                }
                let info = info.clone();
                self.cache.set_server_info(&server_id, &info);
                self.emit_servers();
            }
            Input::PullRequestSettingsSet { server_id, settings } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(info) = &mut server.info else { return };
                info.pull_request_settings = settings;
                let info = info.clone();
                self.cache.set_server_info(&server_id, &info);
                self.emit_servers();
            }
            Input::BackupGiven { server_id, result } => {
                self.backup.giving.remove(&server_id);
                match result {
                    Ok(()) => drop(self.backup.failed.remove(&server_id)),
                    Err(error) => drop(self.backup.failed.insert(server_id, error)),
                }
                self.emit_servers();
            }
            Input::BackupChecked { bucket } => {
                if let Err(error) = self.backup.saved.save(bucket) {
                    tracing::warn!("couldn't keep the bucket's keys: {error}");
                }
                self.emit_servers();
            }
            Input::ContinueSettingsSet { server_id, settings } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(info) = &mut server.info else { return };
                info.continue_settings = settings;
                let info = info.clone();
                self.cache.set_server_info(&server_id, &info);
                self.emit_servers();
            }
            Input::AccountSwitchingSet { server_id, settings } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(info) = &mut server.info else { return };
                info.account_switching = settings;
                let info = info.clone();
                self.cache.set_server_info(&server_id, &info);
                self.emit_servers();
            }
            Input::AgentsDue { thread_id } => {
                let Some(open) = self.open.get_mut(&thread_id) else { return };
                open.agents_due = false;
                open.agents_sent = Some(Instant::now());
                let agents = agents_event(&thread_id, &open.agents, &open.threads, open.transcript.places());
                self.emit(agents);
            }
            Input::ComputerUseSet { server_id, enabled } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(computer_use) = server.info.as_mut().and_then(|info| info.computer_use.as_mut()) else {
                    return;
                };
                let state = if enabled { ComputerUseState::Starting } else { ComputerUseState::Off };
                *computer_use = ComputerUse { enabled, state };
                self.emit_servers();
            }
            Input::AnswerDialogsSet { server_id, enabled } => {
                let Some(info) = self.server_mut(&server_id).and_then(|server| server.info.as_mut()) else { return };
                info.answer_dialogs = Some(enabled);
                self.emit_servers();
            }
            Input::AutoApproveSet { server_id, enabled } => {
                let Some(info) = self.server_mut(&server_id).and_then(|server| server.info.as_mut()) else { return };
                info.auto_approve = Some(enabled);
                self.emit_servers();
            }
            Input::AutoUpdateSet { server_id, enabled } => {
                let Some(info) = self.server_mut(&server_id).and_then(|server| server.info.as_mut()) else { return };
                info.auto_update = Some(enabled);
                self.emit_servers();
            }
            Input::BranchInstructionsSet { server_id, instructions } => {
                let Some(server) = self.server_mut(&server_id) else { return };
                let Some(info) = &mut server.info else { return };
                let naming = &mut info.branch_instructions;
                naming.text = instructions.unwrap_or_else(|| naming.default.clone());
                let info = info.clone();
                self.cache.set_server_info(&server_id, &info);
                self.emit_servers();
            }
            Input::RandomBranchSuffixSet { server_id, enabled } => {
                let Some(info) = self.server_mut(&server_id).and_then(|server| server.info.as_mut()) else { return };
                info.branch_instructions.random_suffix = Some(enabled);
                self.emit_servers();
            }
            Input::IconFetched { server_id } => {
                let projects = self.cache.projects(&server_id);
                self.emit_projects(&server_id, projects);
            }
            Input::DeleteFailed { server_id, thread_ids } => self.set_deleting(&server_id, &thread_ids, false),
            Input::Forked { forking, result } => self.forked(forking, result),
            Input::ThreadRefused { server_id, thread_id } => self.tell_again(&server_id, &thread_id),
            Input::ServerDeleteFailed { server_id } => {
                self.deleting_servers.remove(&server_id);
                self.emit_servers();
            }
            Input::MediaFetched { id, result } => {
                let answer = result.map(|path| json!({ "path": path }));
                let waiting = self.media_fetches.remove(&id).map(|fetch| fetch.waiting).unwrap_or_default();
                for waiting in waiting {
                    self.reply(waiting, answer.clone());
                }
                self.fetch_next_media();
            }
            Input::Uploaded { key, result } => {
                let Some((id, _)) = self.uploads.remove(&key) else { return };
                self.reply(id, result);
            }
            Input::Searched { panel, query, asked, found, last } => {
                let searched = if panel { &mut self.panel.search } else { &mut self.search };
                if searched.query != query {
                    return;
                }
                search::merge(&mut searched.found, &asked, found);
                if last {
                    searched.asking = None;
                }
                if panel { self.emit_panel() } else { self.emit_search(!last) }
            }
            Input::Keep { key, value } => {
                self.cache.keep(&key, &value);
                if let Some(server_id) = key.strip_prefix("limits:") {
                    self.limits_kept(server_id);
                }
            }
            Input::Instructions { server_id, bot_id, text } => self.instructions_read(&server_id, &bot_id, text),
            Input::Relay => self.start_relay(),
            Input::RelayProgress(progress) => self.relay_progress(progress),
            Input::Relayed(round) => self.relayed(round),
            Input::CopiesFetched { origin, projects, threads, bots } => {
                self.copies_fetched(&origin, projects, threads, bots)
            }
            Input::BotsRestored { origin, bot_ids } => {
                if let Some(server) = self.server_mut(&origin) {
                    server.copied_bots.retain(|bot| !bot_ids.contains(&bot.id));
                }
                self.relay.restored.extend(bot_ids.into_iter().map(|bot_id| (origin.clone(), bot_id)));
                self.emit_servers();
                self.start_relay();
            }
            Input::Ask { serial, heard } => self.ask_heard(serial, heard),
            Input::CopiedAround { thread_id, item_id, items } => self.copied_around(&thread_id, &item_id, items),
            Input::CopyOpened { thread_id, result } => self.copy_opened(&thread_id, result),
            Input::CopyDeleted { origin, thread_ids } => {
                for thread_id in thread_ids {
                    self.list_message(&origin, Message::ThreadDeleted { thread_id });
                }
            }
            Input::StatsEnded { server_id } => {
                if self.watched_stats.contains_key(&server_id) {
                    self.stats_ended(&server_id);
                }
            }
            Input::PageFetched { thread_id, at, result } => self.page_fetched(&thread_id, at, result),
            Input::ThreadMediaFetched { thread_id, listed, list, result } => {
                self.media_fetched(&thread_id, listed, list, result);
            }
            Input::ThreadHighlightsFetched { thread_id, result } => self.highlights_fetched(&thread_id, result),
            Input::ThreadMediaRetry { thread_id } => {
                if let Some(open) = self.open.get_mut(&thread_id) {
                    open.media.retrying = false;
                }
                self.load_media(&thread_id);
            }
            Input::ToolCallFetched { thread_id, item_id, result } => {
                self.tool_call_fetched(&thread_id, &item_id, result)
            }
            Input::ToolPrinted { thread_id, item_id, text } => self.tool_printed(&thread_id, &item_id, &text),
            Input::PageLoaded { chat_id, slug, result } => self.page_loaded(&chat_id, &slug, result),
            Input::UiToolDone { thread_id, row_id, serial, call, result } => {
                self.with_row_programs(&thread_id, &row_id, |programs| {
                    programs.tool_result(&row_id, serial, call, result)
                })
            }
            Input::UiTick { thread_id, key } => {
                if !pages::is_page_row(&key.row_id) && self.is_left(&thread_id) {
                    return;
                }
                self.with_row_programs(&thread_id, &key.row_id, |programs| programs.tick(&key))
            }
            Input::UiWake { thread_id } => {
                self.with_programs(&thread_id, |programs| programs.wake(Instant::now()));
                self.with_page_programs(&thread_id, |programs| programs.wake(Instant::now()));
            }
            Input::UiImagesFound { thread_id, query, images } => {
                if let Some(server_id) = self.server_of_programs(&thread_id).filter(|_| !images.is_empty()) {
                    self.photos.entry(server_id).or_default().insert(query.clone(), images.clone());
                }
                let found = images.clone();
                self.with_programs(&thread_id, |programs| programs.images(&query, images));
                self.with_page_programs(&thread_id, |programs| programs.images(&query, found));
            }
            Input::UiRouted { thread_id, stops, points } => {
                let found = points.clone();
                self.with_programs(&thread_id, |programs| programs.route(&stops, points));
                self.with_page_programs(&thread_id, |programs| programs.route(&stops, found));
            }
            Input::UiHighlighted { thread_id, language, code } => {
                self.with_programs(&thread_id, |programs| programs.highlighted(&language, &code));
                self.with_page_programs(&thread_id, |programs| programs.highlighted(&language, &code));
            }
            Input::Gateway { key, event } => self.gateway_event(&key, event),
            Input::GatewayAnswered { id, answer } => self.gateway_answered(id, answer),
            Input::GatewaySignInEnded { sign_in, reply_to, result } => {
                self.gateway_sign_in_ended(&sign_in, reply_to, result)
            }
            Input::Delivered { message_id, result } => self.delivered(&message_id, result),
            Input::SendOutbox => self.send_outbox(),
            Input::PushAnswered { sent, taken } => {
                let wanted = self.wanted_push();
                self.push_retry.answered(&sent, &wanted, taken, Instant::now());
            }
            Input::EngagedSent { server_id, started, kept } => {
                self.sending_engaged.remove(&server_id);
                if kept {
                    self.engagement.delivered(&self.cache, &started);
                    self.send_engaged();
                }
            }
            Input::Render => self.render(),
            Input::Stop => {}
            Input::Tick => {
                self.ticks += 1;
                self.emit_work();
                let ended = self.engagement.waiting().len();
                self.engagement.tick(now());
                if self.engagement.save_if_changed(&self.cache, ended) || self.ticks.is_multiple_of(ENGAGED_RETRY_TICKS)
                {
                    self.send_engaged();
                }
                self.retry_push(false);
                self.replace_stale_endpoint();
                self.replace_wedged_endpoint();
                self.forget_unconfirmed_updates();
                for (thread_id, followed) in &mut self.followed {
                    followed.save(&self.cache, thread_id);
                }
                if self.watch_servers || self.ticks.is_multiple_of(ACCOUNT_CHECK_TICKS) {
                    self.check_account();
                }
                if self.ticks.is_multiple_of(RELAY_TICKS) {
                    self.schedule_relay(RELAY_SOON);
                }
                if self.relay.quiet_since.is_some_and(|since| since.elapsed() >= RELAY_QUIET) {
                    self.relay.quiet_since = None;
                    self.emit_servers();
                }
                if self.ticks.is_multiple_of(BOT_TEXTS_TICKS) {
                    let servers: Vec<String> =
                        self.servers.iter().map(|server| server.device.public_key.clone()).collect();
                    for server_id in servers {
                        self.refresh_bots(&server_id);
                    }
                }
                if self.ticks.is_multiple_of(LIMITS_CHECK_TICKS) {
                    let servers: Vec<String> =
                        self.servers.iter().map(|server| server.device.public_key.clone()).collect();
                    for server_id in servers {
                        self.read_limits(&server_id);
                    }
                    self.emit_changed_servers();
                }
                if self.ticks.is_multiple_of(AUTO_ARCHIVE_TICKS) {
                    self.auto_archive();
                }
            }
        }
    }

    async fn stop(mut self) {
        let ended = self.engagement.waiting().len();
        self.engagement.save_if_changed(&self.cache, ended);
        for (thread_id, open) in &mut self.open {
            save_streamed(&self.cache, thread_id, open);
        }
        for (thread_id, followed) in &mut self.followed {
            followed.save(&self.cache, thread_id);
        }
        for server in &self.servers {
            if let Some(link) = &server.link {
                link.shutdown();
            }
        }
        if let Some(link) = self.gateway.link.take() {
            link.shutdown();
        }
        if let Some(timer) = self.relay.timer.take() {
            timer.abort();
        }
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close().await;
        }
    }

    // ---- account ----

    fn signed_in_now(&self) -> bool {
        self.me.user.is_some()
    }

    // ---- alerts ----

    /// The user used the client `idle_secs` before `sent`, and pressed something `pressed_secs`
    /// before it, which the servers are told so that they push the phones nothing meanwhile.
    fn used(&mut self, idle_secs: f64, pressed_secs: Option<f64>, sent: Instant) {
        let ago = Duration::try_from_secs_f64(pressed_secs.unwrap_or(idle_secs)).ok();
        let pressed = ago.and_then(|ago| sent.checked_sub(ago));
        if let Some(at) = pressed.filter(|at| self.pressed.is_none_or(|told| *at > told)) {
            self.pressed = Some(at);
            self.tell_pressed(None);
        }
        let ended = self.engagement.waiting().len();
        self.engagement.input(now(), idle_secs);
        if self.engagement.save_if_changed(&self.cache, ended) {
            self.send_engaged();
        }
    }

    /// Tells the servers, or only `server_id`, when the user last pressed something here, lately.
    fn tell_pressed(&self, server_id: Option<&str>) {
        let lately = |at: &Instant| at.elapsed() < PRESS_RETOLD_WITHIN && self.left_at.is_none_or(|left| *at > left);
        let Some(at) = self.pressed.filter(lately).filter(|_| self.focused) else { return };
        let servers = self.servers.iter().filter(|server| !server.removed);
        let servers = servers.filter(|server| server_id.is_none_or(|id| server.device.public_key == id));
        for link in servers.filter_map(|server| server.link.as_ref()) {
            link.pressed(at);
        }
    }

    /// Tells the servers the user left the client, so that what they pressed before doesn't count.
    fn tell_left(&self) {
        for link in self.servers.iter().filter(|server| !server.removed).filter_map(|server| server.link.as_ref()) {
            link.left();
        }
    }

    fn alert(&mut self, server_id: &str, alert: motile_protocol::alerts::Alert) {
        if !self.heard.first_time(&alert.id) {
            return;
        }
        let at = alerts::Where {
            focused: self.focused,
            on_thread: self
                .open
                .get(&alert.thread_id)
                .is_some_and(|open| open.server_id == server_id && open.left.is_none()),
            pushed: matches!(self.config.platform.as_str(), "ios" | "ipados" | "android"),
        };
        let counts = !at.focused && !at.pushed && self.notifications.choices.wants(&alert);
        if counts && self.badge.borrow_mut().alerted(&alert.thread_id) {
            self.emit_badge();
        }
        let Some(shown) = alerts::shown(&self.notifications, &alert, &at) else { return };
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let server_name = server.map(|server| short_name(&server.device.name)).unwrap_or_default();
        self.emit(Event::Alert { alert, server_name, shown });
    }

    /// Tells the work again when a thread changed, or when a turn that ended may have aged out.
    fn emit_work(&mut self) {
        let at = now();
        let ages_out = self.work.iter().flat_map(|server| &server.items).any(|item| {
            !matches!(item.state, WorkState::Working | WorkState::Waiting) && at - item.since >= ENDED_WORK_STAYS_SECS
        });
        if !self.work_changed.replace(false) && !ages_out {
            return;
        }
        let work: Vec<ServerWork> = self
            .servers
            .iter()
            .filter(|server| !server.removed)
            .map(|server| {
                let server_id = &server.device.public_key;
                let projects: HashMap<String, String> =
                    self.cache.projects(server_id).into_iter().map(|project| (project.id, project.name)).collect();
                let name = short_name(&server.device.name);
                let project = |id: &str| match (bot_of_project(id), group_of_project(id)) {
                    (Some(_), _) => "Bot".to_string(),
                    (_, Some(_)) => "Group".to_string(),
                    _ => projects.get(id).cloned().unwrap_or_default(),
                };
                let muted = |thread: &&Thread| {
                    let bot = bot_of_project(&thread.project_id).and_then(|id| server.bots.get(id));
                    let group = group_of_project(&thread.project_id).and_then(|id| server.groups.get(id));
                    bot.is_some_and(|bot| bot.muted) || group.is_some_and(|group| group.muted)
                };
                let threads = server.threads.values().filter(|thread| !muted(thread));
                alerts::work_of(server_id, &name, threads, project, at)
            })
            .collect();
        let same = work.len() == self.work.len()
            && work.iter().zip(&self.work).all(|(new, old)| new.server_id == old.server_id && new.items == old.items);
        if same {
            return;
        }
        self.work = work.clone();
        self.emit(Event::Work { servers: work });
    }

    fn wanted_push(&self) -> Option<PushRegistration> {
        self.push_device.as_ref().map(|device| alerts::registration(device, &self.notifications))
    }

    /// Sends the auth server what the phone wants pushed to it, or stops its pushes.
    fn send_push(&mut self) {
        if !self.signed_in_now() {
            return;
        }
        self.push_retry.sending();
        let sent = self.wanted_push();
        let (auth, key, inputs) = (self.auth.clone(), self.key.clone(), self.inputs.clone());
        tokio::spawn(async move {
            let result = match &sent {
                Some(registration) => auth.set_push(&key, registration).await,
                None => auth.remove_push(&key).await,
            };
            if let Err(error) = &result {
                tracing::warn!("couldn't register for pushes: {error:#}");
            }
            let _ = inputs.send(Input::PushAnswered { sent, taken: result.is_ok() });
        });
    }

    fn retry_push(&mut self, at_once: bool) {
        if self.push_retry.due(Instant::now(), at_once) {
            self.send_push();
        }
    }

    fn emit_keybindings(&self) {
        self.emit(Event::Keybindings { keybindings: self.keybindings.view() });
    }

    fn keybindings_changed(&self, id: u64, result: Result<(), String>) {
        if result.is_ok() {
            self.emit_keybindings();
        }
        self.reply(id, result.map(|()| json!({})));
    }

    fn emit_account(&self) {
        self.emit(Event::Account {
            account: AccountView {
                signed_in: self.signed_in_now(),
                user: self.me.user.clone(),
                device_key: self.key.public(),
                auth_url: self.auth.base_url().to_string(),
                error: self.account_error.clone(),
                relay: self.me.relay.clone(),
            },
        });
    }

    fn device_description(&self) -> (String, String) {
        (self.config.device_name.clone(), self.config.platform.clone())
    }

    fn check_account(&self) {
        if !self.signed_in_now() {
            return;
        }
        let (auth, key, inputs) = (self.auth.clone(), self.key.clone(), self.inputs.clone());
        tokio::spawn(async move {
            let result = auth.me(&key).await.map_err(error_text);
            let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
        });
    }

    fn account_checked(&mut self, key: &str, result: Result<Me, String>) {
        if key != self.key.public() || !self.signed_in_now() {
            return;
        }
        match result {
            Ok(me) if me.user.is_none() => {
                // The device was removed from the account somewhere else.
                self.forget_account();
            }
            Ok(me) => {
                self.keep_named(&me);
                let changed = me != self.me || self.account_error.is_some();
                self.account_error = None;
                if !changed {
                    return;
                }
                self.cache.set_account(&me);
                self.me = me;
                self.emit_account();
                self.follow_relay();
                self.sync_servers();
            }
            Err(error) => {
                if self.account_error.as_deref() == Some(&error) {
                    return;
                }
                self.account_error = Some(error);
                self.emit_account();
            }
        }
    }

    /// Renames this client on the auth server when the account calls it otherwise, as once its
    /// device was renamed.
    fn keep_named(&self, me: &Me) {
        let own = self.key.public();
        let Some(device) = me.devices.iter().find(|device| device.public_key == own) else { return };
        let name = device_name(&self.config.device_name);
        if name.is_empty() || device.name == name {
            return;
        }
        let (auth, key) = (self.auth.clone(), self.key.clone());
        tokio::spawn(async move {
            if let Err(error) = auth.set_name(&key, &name).await {
                tracing::warn!("couldn't rename this device to {name}: {error:#}");
            }
        });
    }

    fn begin_sign_in(&mut self, page: bool) -> Value {
        let (verifier, state) = (random_token(), random_token());
        let url = self.auth.sign_in_url(&verifier, &state, page);
        self.pending_sign_in = Some((verifier, state));
        json!({ "url": url })
    }

    fn complete_sign_in(&mut self, id: u64, url: &str) -> anyhow::Result<()> {
        let parameters = callback_parameters(url);
        let Some((verifier, state)) = self.pending_sign_in.take() else {
            bail!("No sign-in is in progress.");
        };
        if parameters.get("state") != Some(&state) {
            bail!("That answer belongs to another sign-in. Try again.");
        }
        if parameters.contains_key("error") {
            bail!("The sign-in was cancelled.");
        }
        let code = parameters.get("code").context("The sign-in came back without a code.")?.clone();
        self.exchange(id, code, verifier);
        Ok(())
    }

    fn exchange(&self, id: u64, code: String, verifier: String) {
        let (auth, key, inputs) = (self.auth.clone(), self.key.clone(), self.inputs.clone());
        let (name, platform) = self.device_description();
        tokio::spawn(async move {
            let device = DeviceDescription { name: &name, platform: &platform };
            let result = auth.exchange(&key, &code, &verifier, &device).await.map_err(error_text);
            let _ = inputs.send(Input::SignedIn { id, result });
        });
    }

    fn dev_sign_in(&self, id: u64, email: String) {
        let (auth, key, inputs) = (self.auth.clone(), self.key.clone(), self.inputs.clone());
        let (name, platform) = self.device_description();
        tokio::spawn(async move {
            let verifier = random_token();
            let device = DeviceDescription { name: &name, platform: &platform };
            let signed_in = async {
                let code = auth.dev_login(&verifier, &email).await?;
                auth.exchange(&key, &code, &verifier, &device).await
            };
            let _ = inputs.send(Input::SignedIn { id, result: signed_in.await.map_err(error_text) });
        });
    }

    fn signed_in(&mut self, id: u64, result: Result<Me, String>) {
        let me = match result {
            Ok(me) => me,
            Err(error) => return self.reply(id, Err(error)),
        };
        self.cache.set_account(&me);
        self.me = me;
        self.account_error = None;
        self.emit_account();
        self.follow_relay();
        self.sync_servers();
        self.reply(id, Ok(json!({})));
    }

    /// Tells the auth server this device is gone, then forgets everything about the account.
    fn sign_out(&mut self) {
        let (auth, key) = (self.auth.clone(), self.key.clone());
        tokio::spawn(async move {
            if let Err(error) = auth.remove_device(&key, "self").await {
                tracing::warn!("couldn't remove this device from the account: {error:#}");
            }
        });
        self.forget_account();
    }

    /// Makes this a device nobody knows: no account, no cache, and a new key, so that it is
    /// signed out even if the auth server couldn't be told.
    fn forget_account(&mut self) {
        self.me = Me::default();
        self.account_error = None;
        self.pending_sign_in = None;
        self.sync_servers();
        self.open.clear();
        self.followed.clear();
        self.cache.clear();
        self.preferences.clear();
        self.outbox.clear();
        self.picks.clear();
        self.emit_outbox();
        self.media.clear();
        if let Err(error) = self.backup.saved.save(None) {
            tracing::warn!("couldn't forget the bucket's keys: {error}");
        }
        self.backup.failed.clear();
        if let Some(endpoint) = self.endpoint.take() {
            tokio::spawn(async move { endpoint.close().await });
        }
        let _ = std::fs::remove_file(key_file(&self.config));
        match DeviceKey::load_or_create(&key_file(&self.config)) {
            Ok(key) => self.key = Arc::new(key),
            Err(error) => tracing::error!("couldn't make a new device key: {error}"),
        }
        self.emit_account();
        self.bind_endpoint();
    }

    // ---- servers ----

    /// Has the endpoint look at the network again and the links that wait to dial do it now.
    fn network_changed(&self) {
        if let Some(endpoint) = self.endpoint.clone() {
            tokio::spawn(async move { endpoint.network_change().await });
        }
        for link in self.servers.iter().filter_map(|server| server.link.as_ref()) {
            link.retry_now();
            link.check_now();
        }
        if let Some(link) = &self.gateway.link {
            link.retry_now();
        }
    }

    /// Opens a new endpoint for the links once the client was away, paused or in the background,
    /// for a while, and says whether it does. The system cuts what a paused endpoint had open
    /// without a word, and the endpoint can go on dialing through it for long.
    fn replace_stale_endpoint(&mut self) -> bool {
        let paused = self.away.take();
        if paused < STALE_AFTER || self.endpoint.is_none() {
            return false;
        }
        tracing::info!(paused_ms = paused.as_millis() as u64, "replacing the endpoint after a pause");
        self.bind_endpoint();
        true
    }

    /// Opens a new endpoint when the one there is has long reached none of the servers. They may
    /// all be down, but an endpoint can also get stuck for good, and only a new one tells.
    fn replace_wedged_endpoint(&mut self) {
        let linked: Vec<&Server> =
            self.servers.iter().filter(|server| !server.removed && !server.device.sometimes_off).collect();
        let reaches = linked.iter().any(|server| {
            matches!(server.status.state, State::Connected | State::Refused) || server.status.state.is_outdated()
        });
        if reaches || linked.is_empty() || self.endpoint.is_none() {
            self.reached_at = Instant::now();
            return;
        }
        if self.reached_at.elapsed() < WEDGED_AFTER {
            return;
        }
        self.reached_at = Instant::now();
        tracing::warn!("replacing the endpoint, which reached no server for a minute");
        self.bind_endpoint();
    }

    /// Has the endpoint use the account's relay, or Motile's when it has none.
    fn follow_relay(&mut self) {
        let Some(endpoint) = self.endpoint.clone().filter(|_| !self.config.local_only) else { return };
        if self.me.relay == self.followed_relay {
            return;
        }
        let from = std::mem::replace(&mut self.followed_relay, self.me.relay.clone());
        let to = self.me.relay.clone();
        tokio::spawn(async move { motile_protocol::relay::follow(&endpoint, from.as_deref(), to.as_deref()).await });
    }

    /// Opens a new endpoint once the one there is has let go of the relays. Two endpoints of one
    /// key take the relay from each other.
    fn bind_endpoint(&mut self) {
        if self.binding.as_deref() == Some(self.key.public().as_str()) {
            return;
        }
        self.binding = Some(self.key.public());
        // What ends on the old endpoint ends because it is closed here, which says nothing of the
        // servers: the links show as dialing until the new one is open.
        self.retire_links();
        let (key, inputs, local_only) = (self.key.clone(), self.inputs.clone(), self.config.local_only);
        let (stale, followed) = (self.endpoint.clone(), self.followed_relay.clone());
        tokio::spawn(async move {
            if let Some(stale) = stale {
                leave_relays(&stale, followed.as_deref()).await;
                tokio::spawn(async move { stale.close().await });
            }
            let result = bind(&key, local_only).await.map_err(error_text);
            let _ = inputs.send(Input::Endpoint { key: key.public(), result });
        });
    }

    fn endpoint_bound(&mut self, key: &str, result: Result<Endpoint, String>) {
        if self.binding.as_deref() == Some(key) {
            self.binding = None;
        }
        if key != self.key.public() {
            return;
        }
        match result {
            Ok(endpoint) => {
                tracing::info!("the endpoint is open");
                for link in self.servers.iter().filter_map(|server| server.link.as_ref()) {
                    link.redial_on(endpoint.clone());
                }
                if let Some(link) = &self.gateway.link {
                    link.redial_on(endpoint.clone());
                }
                if let Some(stale) = self.endpoint.replace(endpoint) {
                    tokio::spawn(async move { stale.close().await });
                }
                self.followed_relay = None;
                self.follow_relay();
                self.connect_servers();
                self.sync_gateway();
            }
            Err(error) => {
                tracing::error!("the network endpoint couldn't be opened: {error}");
                let error = format!("The network couldn't be opened: {error}");
                for link in self.servers.iter().filter_map(|server| server.link.as_ref()) {
                    link.no_endpoint(error.clone());
                }
                if let Some(link) = &self.gateway.link {
                    link.no_endpoint(error.clone());
                }
            }
        }
    }

    /// Has the links let go of the endpoint while a new one is bound, and wait for it.
    fn retire_links(&self) {
        for link in self.servers.iter().filter_map(|server| server.link.as_ref()) {
            link.retire();
        }
        if let Some(link) = &self.gateway.link {
            link.retire();
        }
    }

    /// The account's servers and the ones it removed, which aren't deleted completely, each with
    /// whether it was removed.
    fn wanted_servers(&self) -> Vec<(Device, bool)> {
        let linked = self.me.devices.iter().filter(|device| device.kind == DeviceKind::Server);
        let mut wanted: Vec<(Device, bool)> = linked.map(|device| (device.clone(), false)).collect();
        for gone in &self.me.removed {
            let known = wanted.iter().any(|(device, _)| device.public_key == gone.public_key);
            if known || self.me.deleted.contains(&gone.public_key) {
                continue;
            }
            let device = Device {
                public_key: gone.public_key.clone(),
                kind: DeviceKind::Server,
                name: gone.name.clone(),
                platform: gone.platform.clone(),
                created_at: gone.removed_at,
                sometimes_off: false,
                icon: None,
            };
            wanted.push((device, true));
        }
        wanted
    }

    /// Makes the servers match the account's: drops the ones that are gone, adds the new ones,
    /// and keeps the ones it removed as removed.
    fn sync_servers(&mut self) {
        let wanted = self.wanted_servers();
        let (kept, gone): (Vec<Server>, Vec<Server>) = std::mem::take(&mut self.servers)
            .into_iter()
            .partition(|server| wanted.iter().any(|(device, _)| device.public_key == server.device.public_key));
        self.servers = kept;
        for server in gone {
            let server_id = server.device.public_key;
            self.deleting_servers.remove(&server_id);
            if let Some(link) = server.link {
                link.shutdown();
            }
            self.open.retain(|_, open| open.server_id != server_id);
            self.followed.retain(|_, followed| followed.server_id != server_id);
            self.media.remove(&self.cache.remove_server(&server_id));
            self.forget_skills(&server_id);
            self.cache.forget(&bots_key(&server_id));
            self.cache.forget(&groups_key(&server_id));
            self.cache.forget(&instructions_key(&server_id));
            self.shown_bots.retain(|_, view| view.server_id != server_id);
            self.shown_groups.retain(|_, view| view.server_id != server_id);
            self.emit(Event::Threads { server_id: server_id.clone(), threads: Vec::new() });
            self.emit(Event::Bots { server_id: server_id.clone(), bots: Vec::new() });
            self.emit(Event::Groups { server_id: server_id.clone(), groups: Vec::new() });
            self.emit_projects(&server_id, Vec::new());
        }

        let mut added = Vec::new();
        for (device, removed) in wanted {
            if let Some(server) = self.servers.iter_mut().find(|server| server.device.public_key == device.public_key) {
                server.device = device;
                if let Some(link) = &server.link {
                    link.set_sometimes_off(server.device.sometimes_off);
                }
                if server.removed != removed {
                    server.removed = removed;
                    if let Some(link) = server.link.take().filter(|_| removed) {
                        link.shutdown();
                        server.status = Status { state: State::Disconnected, ..Status::default() };
                    }
                }
                continue;
            }
            let server_id = device.public_key.clone();
            // Its link starts out taking it to be off, until it answers.
            let out_of_reach = device.sometimes_off && !removed;
            let cached = self.cache.threads(&server_id);
            let threads: HashMap<String, Thread> =
                cached.iter().map(|cached| (cached.thread.id.clone(), cached.thread.clone())).collect();
            let family = family_of(&threads);
            let views: Vec<ThreadView> = cached
                .iter()
                .filter(|cached| !is_chat(&cached.thread))
                .map(|cached| {
                    let children = children_in(&threads, &family, &cached.thread.id);
                    let moved = Moved::of(&cached.thread, |id| self.server_name(id));
                    let moving_to = MovingTo::of(&cached.thread, |id| self.server_name(id));
                    let view = view_of(&server_id, &cached.thread, cached.seen_at, children, moved, out_of_reach);
                    ThreadView { moving_to, goal_shown: self.goal_shown(&cached.thread), ..view }
                })
                .collect();
            self.servers.push(Server {
                device,
                removed,
                link: None,
                status: Status::default(),
                away_since: Some(Instant::now()),
                lost_at: self.cache.kept(&seen_key(&server_id)),
                out_of_reach,
                info: self.cache.server_info(&server_id),
                limits_read_at: self.limits_read(&server_id).map(|(at, _)| at),
                limits: self.limits_read(&server_id).map(|(_, limits)| limits).unwrap_or_default(),
                threads,
                bots: self
                    .cache
                    .kept::<Vec<Bot>>(&bots_key(&server_id))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|bot| (bot.id.clone(), bot))
                    .collect(),
                groups: self
                    .cache
                    .kept::<Vec<GroupChat>>(&groups_key(&server_id))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|group| (group.id.clone(), group))
                    .collect(),
                instructions: self.cache.kept(&instructions_key(&server_id)).unwrap_or_default(),
                copied_bots: Vec::new(),
            });
            added.push((server_id, views));
        }
        self.connect_servers();
        self.emit_servers();
        let open: Vec<String> = self.open.keys().cloned().collect();
        for thread_id in open {
            self.refresh_places(&thread_id);
        }
        // What the cache remembers of the new servers, until they answer themselves.
        for (server_id, threads) in added {
            let projects = self.cache.projects(&server_id);
            self.emit_projects(&server_id, projects);
            self.emit(Event::Threads { server_id: server_id.clone(), threads });
            self.emit_bots(&server_id);
            self.emit_groups(&server_id);
        }
        self.schedule_relay(RELAY_SOON);
        self.sync_gateway();
    }

    // ---- gateway ----

    fn gateway_device(&self) -> Option<&Device> {
        self.me.devices.iter().find(|device| device.kind == DeviceKind::Gateway)
    }

    /// Connects to the account's gateway, and lets go of it once it is another.
    fn sync_gateway(&mut self) {
        let key = self.gateway_device().map(|device| device.public_key.clone());
        if self.gateway.state.is_none() {
            self.gateway.state = self.cache.kept::<(String, GatewayState)>("gateway");
            self.gateway.heard_at = self.cache.kept("gateway_heard_at");
        }
        if self.gateway.state.as_ref().is_some_and(|(kept, _)| Some(kept) != key.as_ref()) {
            self.gateway.state = None;
            self.gateway.sign_in = None;
        }
        let linked = self.gateway.link.as_ref().map(|link| link.key.clone());
        if key != linked || self.gateway.link.is_some() && self.endpoint.is_none() {
            if let Some(link) = self.gateway.link.take() {
                link.shutdown();
            }
            self.gateway.status = gateway::Status::default();
            if let (Some(key), Some(endpoint)) = (key, self.endpoint.clone()) {
                let direct = self.config.direct_addrs.get(&key).or(self.config.direct_addr.as_ref());
                let address = ServerAddr { key: key.clone(), direct: direct.and_then(|address| address.parse().ok()) };
                let inputs = self.inputs.clone();
                let emit: gateway::Emit = Arc::new(move |event| {
                    let _ = inputs.send(Input::Gateway { key: key.clone(), event });
                });
                let link = GatewayLink::connect(endpoint, address, self.away.clone(), self.gateway.watching, emit);
                if self.binding.is_some() {
                    link.retire();
                }
                self.gateway.link = Some(link);
            }
        }
        if let Some(link) = &self.gateway.link {
            link.set_polling(self.gateway.watching);
        }
        self.emit_gateway();
    }

    fn emit_gateway(&mut self) {
        let shown = gateway::Shown {
            device: self.gateway_device(),
            status: self.gateway.link.as_ref().map(|_| &self.gateway.status),
            state: self.gateway.state.as_ref().map(|(_, state)| state),
            sign_in: self.gateway.sign_in.as_ref(),
            now: now(),
            utc_offset_secs: utc_offset_secs(),
        };
        let view = gateway::view(shown, &Names(&self.servers));
        self.emit(Event::Gateway { gateway: Box::new(view) });
        self.emit_sign_ins();
    }

    /// Tells what has to be signed in again, when that changed.
    fn emit_sign_ins(&mut self) {
        let on_servers = self
            .servers
            .iter()
            .filter(|server| !server.removed && !server.out_of_reach)
            .filter(|server| !self.deleting_servers.contains(&server.device.public_key))
            .filter_map(|server| Some((&server.device, server.info.as_ref()?.agent_accounts.as_slice())));
        let state = self.gateway.state.as_ref().map(|(_, state)| state);
        let accounts = state.map(|state| state.accounts.as_slice()).unwrap_or_default();
        let mcp_servers = state.and_then(|state| state.mcp_servers.as_deref()).unwrap_or_default();
        let sign_ins = sign_ins::needed(on_servers, accounts, mcp_servers);
        if self.sign_ins_shown.as_ref() == Some(&sign_ins) {
            return;
        }
        self.sign_ins_shown = Some(sign_ins.clone());
        self.emit(Event::SignIns { sign_ins });
    }

    fn gateway_event(&mut self, key: &str, event: GatewayEvent) {
        if self.gateway.link.as_ref().is_none_or(|link| link.key != key) {
            return;
        }
        match event {
            GatewayEvent::Status(status) => self.gateway.status = status,
            GatewayEvent::State(state) => {
                self.gateway.heard_at = Some(now());
                self.cache.keep("gateway_heard_at", &self.gateway.heard_at);
                if self.gateway.state.as_ref().is_some_and(|(_, known)| *known == state) {
                    return self.emit_changed_servers();
                }
                let kept = (key.to_string(), state);
                self.cache.keep("gateway", &kept);
                self.gateway.state = Some(kept);
                self.emit_changed_servers();
            }
        }
        self.emit_gateway();
    }

    /// Sends a command to the gateway. The state it answers with is taken in and the command answered
    /// with nothing; any other answer goes to `gateway_answered`.
    fn gateway_manage(&self, id: u64, command: Manage) {
        let Some(link) = self.gateway.link.clone() else {
            return self.reply(id, Err("Open your gateway's settings first.".to_string()));
        };
        let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
        tokio::spawn(async move {
            match link.manage(command).await {
                Ok(GatewayReply::State { state }) => {
                    let _ = inputs.send(Input::Gateway { key: link.key.clone(), event: GatewayEvent::State(state) });
                    reply(&sink, id, Ok(json!({})));
                }
                Ok(GatewayReply::Captured { request: Some(request) }) => {
                    let request = tokio::task::spawn_blocking(move || gateway::readable_request(request)).await;
                    let answer = request.map(|request| GatewayReply::Captured { request: Some(request) });
                    let _ = inputs.send(Input::GatewayAnswered { id, answer: answer.unwrap_or(GatewayReply::Ok) });
                }
                Ok(answer) => {
                    let _ = inputs.send(Input::GatewayAnswered { id, answer });
                }
                Err(error) => reply(&sink, id, Err(error_text(error))),
            }
        });
    }

    /// Has the gateway read every account's limits and resets now, for a view of it that opened: it
    /// shows what was kept until they come.
    fn read_gateway_limits(&self) {
        let Some(link) = self.gateway.link.clone() else { return };
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            if let Ok(GatewayReply::State { state }) = link.manage(Manage::ReadLimits).await {
                let _ = inputs.send(Input::Gateway { key: link.key.clone(), event: GatewayEvent::State(state) });
            }
        });
    }

    /// Uses a limit reset on the server or the gateway its target names. One of the gateway's accounts is
    /// told to the servers that didn't use it, so that their threads stop waiting for its limit.
    fn use_limit_reset(&self, id: u64, target: limits::ResetTarget, reset: String) {
        let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
        match target {
            limits::ResetTarget::Gateway { account_id } => {
                let Some(link) = self.gateway.link.clone() else {
                    return self.reply(id, Err("Open your gateway's settings first.".to_string()));
                };
                let accounts =
                    self.gateway.state.as_ref().map(|(_, state)| state.accounts.as_slice()).unwrap_or_default();
                let agent = accounts.iter().find(|account| account.id == account_id).map(|account| account.agent);
                let told = self.servers_told(None);
                tokio::spawn(async move {
                    let answer = match link.manage(Manage::UseReset { id: account_id.clone(), reset }).await {
                        Ok(GatewayReply::State { state }) => {
                            let _ = inputs
                                .send(Input::Gateway { key: link.key.clone(), event: GatewayEvent::State(state) });
                            Ok(json!({}))
                        }
                        Ok(GatewayReply::Error { message }) => Err(message),
                        Ok(other) => Err(format!("Your gateway gave an unexpected answer: {other:?}")),
                        Err(error) => Err(error_text(error)),
                    };
                    let used = answer.is_ok();
                    reply(&sink, id, answer);
                    if let Some(agent) = agent.filter(|_| used) {
                        tell_gateway_reset(told, agent, Some(account_id), inputs).await;
                    }
                });
            }
            limits::ResetTarget::Server { server_id, account_id } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let accounts =
                    server.and_then(|server| server.info.as_ref()).map(|info| info.agent_accounts.as_slice());
                let account = accounts.unwrap_or_default().iter().find(|account| account.id == account_id);
                let pooled =
                    account.filter(|account| account.gateway).map(|account| (account.agent, account.pin.clone()));
                let told = self.servers_told(Some(&server_id));
                let request = Request::UseLimitReset { account_id, reset };
                tokio::spawn(async move {
                    let answer = match link.request(&request).await {
                        Ok(Message::Limits { agents, age_secs }) => {
                            let _ = inputs.send(keep_limits(&server_id, &agents, age_secs));
                            Ok(json!({}))
                        }
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    let used = answer.is_ok();
                    reply(&sink, id, answer);
                    if let Some((agent, pin)) = pooled.filter(|_| used) {
                        tell_gateway_reset(told, agent, pin, inputs).await;
                    }
                });
            }
        }
    }

    /// The connected servers but `except`, to tell of a reset of the gateway's.
    fn servers_told(&self, except: Option<&str>) -> Vec<(String, Arc<Link>)> {
        self.servers
            .iter()
            .filter(|server| !server.removed && Some(server.device.public_key.as_str()) != except)
            .filter_map(|server| Some((server.device.public_key.clone(), server.link.clone()?)))
            .collect()
    }

    /// The input schema of an MCP server's tool, as the gateway last said it.
    fn mcp_server_tool_schema(&self, mcp_server: &str, tool: &str) -> Option<serde_json::Value> {
        let (_, state) = self.gateway.state.as_ref()?;
        let mcp_server = state.mcp_servers.as_ref()?.iter().find(|kept| kept.id == mcp_server)?;
        Some(mcp_server.tools.iter().find(|kept| kept.name == tool)?.input_schema.clone())
    }

    fn gateway_answered(&mut self, id: u64, answer: GatewayReply) {
        let accounts = self.gateway.state.as_ref().map(|(_, state)| state.accounts.as_slice()).unwrap_or_default();
        let kept_mcp_servers =
            self.gateway.state.as_ref().and_then(|(_, state)| state.mcp_servers.as_deref()).unwrap_or_default();
        let names = Names(&self.servers);
        let rows = |entries: &[_]| gateway::log_rows(entries, accounts, &names, now(), utc_offset_secs());
        let call_rows = |calls: &[_]| mcp_servers::call_rows(calls, kept_mcp_servers, &names, now(), utc_offset_secs());
        match answer {
            GatewayReply::McpAdding { adding } => {
                let answer = match adding {
                    McpAdding::Added { id } => json!({ "added": id }),
                    McpAdding::SignIn { state, url } => json!({ "sign_in": { "state": state, "url": url } }),
                    McpAdding::NeedsKey => json!({ "needs_key": true }),
                };
                self.reply(id, Ok(answer));
                if let Some(link) = self.gateway.link.clone() {
                    let inputs = self.inputs.clone();
                    tokio::spawn(async move {
                        if let Ok(GatewayReply::State { state }) = link.manage(Manage::State).await {
                            let _ = inputs
                                .send(Input::Gateway { key: link.key.clone(), event: GatewayEvent::State(state) });
                        }
                    });
                }
            }
            GatewayReply::McpCalls { calls } => {
                let more = calls.len() as u32 >= mcp_servers::CALLS_PAGE;
                self.reply(id, Ok(json!({ "rows": call_rows(&calls), "more": more })));
            }
            GatewayReply::McpCall { call } => {
                let view = call.map(|detail| {
                    let row = call_rows(std::slice::from_ref(&detail.call)).remove(0);
                    mcp_servers::call_view(detail, row)
                });
                self.reply(id, Ok(json!({ "call": view })));
            }
            GatewayReply::ToolResult { result } => {
                let answered = mcp_servers::answered(&result.result, result.error);
                self.reply(id, Ok(serde_json::to_value(answered).unwrap_or_default()));
            }
            GatewayReply::SignInStarted { sign_in } => self.gateway_sign_in_started(id, sign_in),
            GatewayReply::Log { entries } => {
                let more = entries.len() as u32 >= gateway::LOG_PAGE;
                self.reply(id, Ok(json!({ "rows": rows(&entries), "more": more })));
            }
            GatewayReply::Captured { request } => {
                let view = request.map(|request| {
                    let row = rows(std::slice::from_ref(&request.entry)).remove(0);
                    gateway::captured_view(request, row)
                });
                self.reply(id, Ok(json!({ "request": view })));
            }
            GatewayReply::Ok => self.reply(id, Ok(json!({}))),
            other => self.reply(id, Err(gateway::unexpected(&other))),
        }
    }

    /// Codex's sign-in is finished at once: the gateway answers once the user approved it.
    fn gateway_sign_in_started(&mut self, id: u64, started: GatewaySignIn) {
        self.reply(id, Ok(json!({ "url": started.url, "user_code": started.user_code })));
        let codex = started.agent == Agent::Codex;
        let sign_in_id = started.id.clone();
        let again = self.gateway.signing_in_again.take();
        self.gateway.sign_in = Some(gateway::SignIn { started, again, waiting: codex, error: None, task: None });
        if codex {
            self.gateway_finish_sign_in(sign_in_id, None, None);
        }
        self.emit_gateway();
    }

    fn gateway_finish_sign_in(&mut self, sign_in: String, code: Option<String>, reply_to: Option<u64>) {
        let Some(link) = self.gateway.link.clone() else {
            if let Some(id) = reply_to {
                self.reply(id, Err("Open your gateway's settings first.".to_string()));
            }
            return;
        };
        let inputs = self.inputs.clone();
        let command = Manage::FinishSignIn { id: sign_in.clone(), code };
        let task = tokio::spawn(async move {
            let result = match link.manage(command).await {
                Ok(GatewayReply::State { state }) => Ok(state),
                Ok(other) => Err(gateway::unexpected(&other)),
                Err(error) => Err(error_text(error)),
            };
            let _ = inputs.send(Input::GatewaySignInEnded { sign_in, reply_to, result });
        });
        if let Some(sign_in) = &mut self.gateway.sign_in {
            sign_in.waiting = true;
            sign_in.error = None;
            sign_in.task = Some(task.abort_handle());
        }
    }

    fn gateway_sign_in_ended(&mut self, sign_in: &str, reply_to: Option<u64>, result: Result<GatewayState, String>) {
        if let Some(id) = reply_to {
            self.reply(id, result.as_ref().map(|_| json!({})).map_err(Clone::clone));
        }
        let Some(current) = self.gateway.sign_in.as_mut().filter(|current| current.started.id == sign_in) else {
            return;
        };
        current.task = None;
        match result {
            Ok(state) => {
                self.gateway.sign_in = None;
                if let Some(link) = &self.gateway.link {
                    let key = link.key.clone();
                    return self.gateway_event(&key, GatewayEvent::State(state));
                }
            }
            Err(error) => {
                current.waiting = false;
                current.error = Some(error);
            }
        }
        self.emit_gateway();
    }

    fn connect_servers(&mut self) {
        let Some(endpoint) = &self.endpoint else { return };
        let mut off = Vec::new();
        for server in self.servers.iter_mut().filter(|server| server.link.is_none() && !server.removed) {
            let server_id = server.device.public_key.clone();
            let direct = self.config.direct_addrs.get(&server_id).or(self.config.direct_addr.as_ref());
            let address =
                ServerAddr { key: server_id.clone(), direct: direct.and_then(|address| address.parse().ok()) };
            let sometimes_off = server.device.sometimes_off;
            let link =
                Link::connect(endpoint.clone(), address, self.away.clone(), self.link_events.clone(), sometimes_off);
            server.status = link.status();
            if server.status.state == State::Off && !server.out_of_reach {
                server.out_of_reach = true;
                off.push(server_id.clone());
            }
            if let Some(client) = &self.config.client {
                link.describe(client.info());
            }
            // Threads the client opened before there was a connection to follow them on.
            for (thread_id, open) in self.open.iter().filter(|(_, open)| open.server_id == server_id) {
                link.open(thread_id.clone(), open.rev);
            }
            for (thread_id, followed) in self.followed.iter().filter(|(_, followed)| followed.server_id == server_id) {
                link.open(thread_id.clone(), followed.rev);
            }
            if self.binding.is_some() {
                link.retire();
            }
            server.link = Some(link);
        }
        for server_id in off {
            self.reach_changed(&server_id);
        }
    }

    fn emit_servers(&mut self) {
        let account = self.account_preferences();
        self.show_preferences(&account);
        let shown = self.servers_as_shown(&account);
        self.show_servers(shown);
    }

    /// Shows the servers if anything of them changed since they were last shown.
    fn emit_changed_servers(&mut self) {
        let account = self.account_preferences();
        let now = self.servers_as_shown(&account);
        if self.servers_shown.as_ref() != Some(&now) {
            self.show_preferences(&account);
            self.show_servers(now);
        }
    }

    /// What the server's agents' accounts have used, as the newest word has it: the gateway's own for
    /// its accounts, unless the server read them since.
    fn newest_limits(&self, server: &Server) -> Vec<AgentLimits> {
        let (Some(info), Some((_, gateway))) = (server.info.as_ref(), self.gateway.state.as_ref()) else {
            return server.limits.clone();
        };
        if self.gateway.heard_at < server.limits_read_at {
            return server.limits.clone();
        }
        limits::with_gateway(&server.limits, &info.agent_accounts, &gateway.accounts)
    }

    fn show_servers(&mut self, shown: ShownServers) {
        let ShownServers { servers, backup, all_servers, links } = shown.clone();
        self.servers_shown = Some(shown);
        self.emit(Event::Servers { servers });
        self.emit(Event::Backup { backup });
        self.emit(Event::AllServers { all_servers });
        self.emit(Event::ServerLinks { links });
        self.emit_sign_ins();
    }

    /// Shows the servers after a status of this one's link. While the link stays up, most statuses
    /// only bring another round trip, which goes out alone unless something else has changed since
    /// the servers were last shown, as the limits do by themselves.
    fn emit_status(&mut self, server_id: &str) {
        let account = self.account_preferences();
        self.show_preferences(&account);
        let now = self.servers_as_shown(&account);
        let reached =
            now.servers.iter().find(|server| server.id == server_id).map(|server| (server.path, server.rtt_ms));
        let (Some((path, rtt_ms)), Some(shown)) = (reached, &mut self.servers_shown) else {
            return self.show_servers(now);
        };
        if let Some(server) = shown.servers.iter_mut().find(|server| server.id == server_id) {
            (server.path, server.rtt_ms) = (path, rtt_ms);
        }
        if *shown != now {
            return self.show_servers(now);
        }
        self.emit(Event::ServerPath { server_id: server_id.to_string(), path, rtt_ms });
    }

    fn servers_as_shown(&self, account: &Preferences) -> ShownServers {
        let mut named: Vec<(&str, &str, &str)> = self
            .servers
            .iter()
            .filter(|server| !server.removed)
            .map(|server| (server.device.public_key.as_str(), server.device.name.as_str(), server.icon()))
            .collect();
        preferences::arrange(&mut named, account, |(id, ..)| id);
        let running: HashSet<&String> =
            self.servers.iter().filter(|server| !server.removed).flat_map(|server| server.bots.keys()).collect();
        let restorable = |server: &Server| -> Vec<CopiedBotView> {
            let bots = server.copied_bots.iter().filter(|bot| !running.contains(&bot.id));
            bots.map(CopiedBotView::of).collect()
        };
        let groups = self.account_groups();
        let links = server_groups::with_members_linked(self.current_links(), &groups);
        let view = |server: &Server, known: Vec<AgentLimits>| ServerView {
            id: server.device.public_key.clone(),
            name: server.device.name.clone(),
            short_name: short_name(&server.device.name),
            platform: server.device.platform.clone(),
            sometimes_off: server.device.sometimes_off,
            icon: server.icon().to_string(),
            detected_icon: server.detected_icon().to_string(),
            queued_update: self.queued_update(&server.device.public_key),
            machine: server.info.as_ref().and_then(|info| info.machine.as_ref()).map(crate::server_stats::machine_view),
            removed: server.removed,
            deleting: self.deleting_servers.contains(&server.device.public_key),
            state: server.status.state,
            error: server.status.error.clone(),
            path: server.status.path,
            rtt_ms: server.status.rtt_ms,
            offline_since: server.lost_at,
            info: server.info.clone(),
            short_model_names: server.short_model_names(),
            roomier_accounts: server
                .info
                .as_ref()
                .map(|info| accounts(server, info, &known, &working(server, info)).roomier(&info.models, now()))
                .unwrap_or_default(),
            account_limits: server
                .info
                .as_ref()
                .map(|info| limits::by_account(&info.agent_accounts, &known, now()))
                .unwrap_or_default(),
            account_resets: server
                .info
                .as_ref()
                .map(|info| limits::resets_by_account(&server.device.public_key, &info.agent_accounts, &known, now()))
                .unwrap_or_default(),
            next_accounts: server
                .info
                .as_ref()
                .map(|info| limits::next_accounts(&info.agent_accounts, &known))
                .unwrap_or_default(),
            accounts_by_room: server
                .info
                .as_ref()
                .map(|info| accounts(server, info, &known, &working(server, info)).by_room(now()))
                .unwrap_or_default(),
            sync: self.sync_view(server),
            computer_use: crate::computer_use::view(
                server.info.as_ref().and_then(|info| info.computer_use.as_ref()),
                &server.device.name,
            ),
            screen_setup: crate::computer_use::screen_setup(
                server.info.as_ref().and_then(|info| info.screen.as_ref()),
                server.info.as_ref().and_then(|info| info.computer_use.as_ref()),
                &short_name(&server.device.name),
            ),
            full_disk_access: crate::computer_use::full_disk_access(
                server.info.as_ref().and_then(|info| info.full_disk_access.as_ref()),
                &server.device.name,
            ),
            access: server_links::access(&named, &links, &server.device.public_key),
            bot_takers: match restorable(server).is_empty() {
                true => Vec::new(),
                false => self.bot_takers(&server.device.public_key),
            },
            copied_bots: restorable(server),
        };
        let infos = self.infos();
        let all = all_servers::newest(infos.clone());
        let mut servers: Vec<ServerView> =
            self.servers.iter().map(|server| view(server, self.newest_limits(server))).collect();
        preferences::arrange(&mut servers, account, |server| &server.id);
        ShownServers {
            servers,
            backup: backup::view(self.backup.saved.bucket.as_ref(), infos.clone()),
            all_servers: all_servers::view(all.map(|all| all_servers::shown(all, self.connected_infos()))),
            links: self.links_view(groups),
        }
    }

    /// The links as the user sees them: those on their way to the auth server, or else its own.
    fn current_links(&self) -> &[ServerLink] {
        self.links_given.as_ref().map_or(&self.me.links, |(_, links)| links)
    }

    /// The links as they command: the account's, with the members of each group linked both ways.
    fn commanding_links(&self) -> Vec<ServerLink> {
        server_groups::with_members_linked(self.current_links(), &self.account_groups())
    }

    fn emit_server_links(&self) {
        self.emit(Event::ServerLinks { links: self.links_view(self.account_groups()) });
    }

    fn links_view(&self, groups: Vec<server_groups::ServerGroup>) -> LinksView {
        let servers = self.servers.iter().filter(|server| !server.removed);
        let known = servers.map(|server| (server.device.public_key.as_str(), server.info.as_ref()));
        server_links::view(self.current_links(), groups, known)
    }

    /// The account's server groups of the servers it has.
    fn account_groups(&self) -> Vec<server_groups::ServerGroup> {
        let servers = self.servers.iter().filter(|server| !server.removed);
        let ids: HashSet<&str> = servers.map(|server| server.device.public_key.as_str()).collect();
        server_groups::of_account(&self.account_preferences(), |id| ids.contains(id))
    }

    /// The connected servers that link to others, which hear when the links or the relay change.
    fn linking_servers(&self) -> Vec<Arc<Link>> {
        let linking = |server: &&Server| {
            !server.removed
                && server.status.state == State::Connected
                && server.info.as_ref().is_some_and(server_links::can_link)
        };
        self.servers.iter().filter(linking).filter_map(|server| server.link.clone()).collect()
    }

    /// Shows the links at once and gives them to the auth server, then has every connected server
    /// ask it again. What it does resolves to the links as kept, once the servers have them.
    fn put_links(
        &mut self,
        links: Vec<ServerLink>,
    ) -> impl std::future::Future<Output = Result<Vec<ServerLink>, String>> + Send + 'static {
        let unchanged = links == self.current_links();
        let generation = self.links_changes + 1;
        if !unchanged {
            self.links_changes = generation;
            self.links_given = Some((generation, links.clone()));
            self.emit_servers();
        }
        let (auth, key, inputs, servers) =
            (self.auth.clone(), self.key.clone(), self.inputs.clone(), self.linking_servers());
        async move {
            if unchanged {
                return Ok(links);
            }
            let kept = auth.set_server_links(&key, &links).await.map_err(error_text);
            let _ = inputs.send(Input::LinksSet { generation, result: kept.clone() });
            let kept = kept?;
            refresh_access(servers, "the links").await;
            Ok(kept)
        }
    }

    fn links_set(&mut self, generation: u64, result: Result<Vec<ServerLink>, String>) {
        if let Ok(kept) = result {
            self.me.links = kept;
            self.cache.set_account(&self.me);
        }
        if self.links_given.as_ref().is_some_and(|(given, _)| *given == generation) {
            self.links_given = None;
        }
        self.emit_servers();
    }

    /// What the thread's agent asks with the approval, while it waits with it.
    fn asked<T: serde::de::DeserializeOwned>(&self, thread_id: &str, approval_id: &str, tool: &str) -> Option<T> {
        let activity = self.cache.activity(thread_id)?;
        let approval = activity.approvals.into_iter().find(|approval| approval.id == approval_id)?;
        serde_json::from_str(&approval.input).ok().filter(|_| approval.tool_name == tool)
    }

    /// The links with `from` linked to `to`, both ways where `from` doesn't link to it yet.
    fn links_to_move(&self, from: &str, to: &str) -> Vec<ServerLink> {
        let links = self.current_links();
        match server_links::linked(&self.commanding_links(), from, to) {
            true => links.to_vec(),
            false => server_links::with_link(links, from, to, true),
        }
    }

    /// Gives every connected server that keeps an older map of the servers the account's.
    fn keep_server_map(&mut self) {
        let infos = self.servers.iter().filter(|server| !server.removed).filter_map(|server| server.info.as_ref());
        let Some(map) = server_links::newest_map(infos) else { return };
        if self
            .catch_up_servers("the map of the servers", |info| server_links::catch_up(info, &map).into_iter().collect())
        {
            self.emit_server_links();
        }
    }

    /// Gives every connected server that keeps older copies of some preferences the account's.
    fn keep_preferences(&mut self) {
        let account = self.account_preferences();
        if self.catch_up_servers("the preferences", |info| preferences::catch_up(info, &account).into_iter().collect())
        {
            self.emit_servers();
        }
    }

    /// Archives the threads the user read on this device that have been quiet for as long as the
    /// setting says.
    fn auto_archive(&mut self) {
        let Some(after) = preferences::auto_archive_after(&self.account_preferences()) else { return };
        let at = now();
        for server in &self.servers {
            let Some(link) = server.link.clone().filter(|_| !server.removed && server.status.state == State::Connected)
            else {
                continue;
            };
            let (family, seen) = (family_of(&server.threads), self.cache.seen_all());
            for thread in server.threads.values() {
                if is_chat(thread) || self.open.contains_key(&thread.id) {
                    continue;
                }
                let children = children_in(&server.threads, &family, &thread.id);
                let seen_at = seen.get(&thread.id).copied();
                if !archives_itself(thread, seen_at, children.as_ref(), after, at) {
                    continue;
                }
                let quiet = quiet_since(thread);
                if self.auto_archived.insert(thread.id.clone(), quiet) == Some(quiet) {
                    continue;
                }
                let request = Request::Update {
                    thread_id: thread.id.clone(),
                    change: ThreadChange { archived: Some(true), ..ThreadChange::default() },
                };
                let link = link.clone();
                tokio::spawn(async move {
                    if let Err(error) = link.request(&request).await {
                        tracing::warn!("couldn't archive a quiet thread: {error:#}");
                    }
                });
            }
        }
    }

    fn account_preferences(&self) -> Preferences {
        let infos = self.servers.iter().filter(|server| !server.removed).filter_map(|server| server.info.as_ref());
        preferences::account(&self.preferences, infos)
    }

    /// Tells the client the account's preferences when they changed, and takes those the core
    /// follows itself.
    fn show_preferences(&mut self, account: &Preferences) {
        let values = preferences::values(account);
        if self.preferences_shown.as_ref() == Some(&values) {
            return;
        }
        let hidden = values.get(preferences::TURN_CHANGES).and_then(Value::as_bool).is_some_and(|shown| !shown);
        if hidden != self.changes_hidden {
            self.hide_changes(hidden);
        }
        if self.voice.settings.take_shared(&values) {
            self.cache.keep(voice::SETTINGS_KEY, &self.voice.settings);
            self.emit(Event::VoiceSettings { settings: self.voice.settings.clone() });
        }
        self.emit(Event::Preferences { preferences: values.clone() });
        self.preferences_shown = Some(values);
    }

    /// Sets the preferences on this device, and gives them to every server that keeps them.
    fn set_preferences(&mut self, set: impl IntoIterator<Item = (String, Value)>) {
        let changed_at = now();
        for (name, value) in set {
            self.preferences.insert(name, Preference { value, changed_at });
        }
        self.cache.keep(preferences::CACHE_KEY, &self.preferences);
        self.keep_preferences();
        self.emit_servers();
    }

    /// Turns the settings every server has on wherever a connected server has them off, and gives
    /// it the newest copy.
    fn keep_all_servers(&mut self) {
        let Some(all) = all_servers::newest(self.infos()) else { return };
        if self.give_all_servers(&all) {
            self.emit_servers();
        }
    }

    fn give_all_servers(&mut self, all: &AllServers) -> bool {
        self.catch_up_servers("what every server has on", |info| all_servers::catch_up(info, all))
    }

    /// Has the settings a server alone turns `off` no longer be on for every server, which would turn
    /// them on again. What the server is to be told before it turns them off.
    fn leave_all_servers(&mut self, server_id: &str, off: &[EveryServerSetting]) -> Option<Request> {
        let all = all_servers::without(all_servers::newest(self.infos())?, off, now())?;
        let kept = self.server_mut(server_id)?.info.as_mut()?.all_servers.as_mut();
        let told = kept.map(|kept| {
            *kept = all;
            Request::SetAllServers { settings: all }
        });
        self.give_all_servers(&all);
        told
    }

    fn infos(&self) -> impl Iterator<Item = &ServerInfo> + Clone {
        self.servers.iter().filter(|server| !server.removed).filter_map(|server| server.info.as_ref())
    }

    fn connected_infos(&self) -> impl Iterator<Item = &ServerInfo> + Clone {
        let connected = |server: &&Server| !server.removed && server.status.state == State::Connected;
        self.servers.iter().filter(connected).filter_map(|server| server.info.as_ref())
    }

    /// Sends each connected server the requests `catch_up` makes of what it last said of itself,
    /// which it changes to what the server keeps once they are done. Whether any server was behind.
    fn catch_up_servers(&mut self, what: &'static str, catch_up: impl Fn(&mut ServerInfo) -> Vec<Request>) -> bool {
        let mut caught_up = Vec::new();
        for server in &mut self.servers {
            let Some(link) = server.link.clone().filter(|_| !server.removed && server.status.state == State::Connected)
            else {
                continue;
            };
            let Some(info) = server.info.as_mut() else { continue };
            let requests = catch_up(info);
            if requests.is_empty() {
                continue;
            }
            caught_up.push((server.device.public_key.clone(), info.clone()));
            tokio::spawn(async move {
                for request in requests {
                    if let Err(error) = link.request(&request).await {
                        tracing::warn!("couldn't give a server {what}: {error:#}");
                    }
                }
            });
        }
        for (server_id, info) in &caught_up {
            self.cache.set_server_info(server_id, info);
        }
        !caught_up.is_empty()
    }

    /// Tells each connected server that updates itself and is behind the newest release the client
    /// found, once a release, so it installs it now.
    fn tell_of_release(&mut self) {
        let Some(latest) = self.latest_release.clone() else { return };
        for server in &self.servers {
            let Some(link) = server.link.clone().filter(|_| !server.removed && server.status.state == State::Connected)
            else {
                continue;
            };
            let Some(info) = server.info.as_ref().filter(|info| releases::should_tell(info, &latest)) else { continue };
            let server_id = &server.device.public_key;
            if self.told_of_release.get(server_id) == Some(&latest) {
                continue;
            }
            self.told_of_release.insert(server_id.clone(), latest.clone());
            tracing::info!(server = info.hostname, version = latest, "telling a server of a new release");
            tokio::spawn(async move {
                if let Err(error) = link.request(&Request::ReleaseFound).await {
                    tracing::warn!("couldn't tell a server of a new release: {error:#}");
                }
            });
        }
    }

    /// Forgets the update of a server that has been away too long for it to still be under way.
    fn forget_unconfirmed_updates(&mut self) {
        let mut forgotten = Vec::new();
        for server in &mut self.servers {
            let away_too_long = server.away_since.is_some_and(|since| since.elapsed() > UNCONFIRMED_UPDATE);
            let Some(info) = server.info.as_mut().filter(|info| away_too_long && info.update.is_some()) else {
                continue;
            };
            info.update = None;
            forgotten.push((server.device.public_key.clone(), info.clone()));
        }
        if forgotten.is_empty() {
            return;
        }
        for (server_id, info) in &forgotten {
            self.cache.set_server_info(server_id, info);
        }
        self.emit_servers();
    }

    fn server_mut(&mut self, server_id: &str) -> Option<&mut Server> {
        self.servers.iter_mut().find(|server| server.device.public_key == server_id)
    }

    fn watch_stats(&mut self, server_id: String) {
        let Ok(link) = self.link(&server_id) else {
            return self.stats_ended(&server_id);
        };
        if self.is_offline(&server_id) {
            self.stats_ended(&server_id);
        }
        let (sink, inputs, key) = (self.sink.clone(), self.inputs.clone(), server_id.clone());
        let task = tokio::spawn(async move {
            let mut kept = MachineStats::default();
            let id = server_id.clone();
            let watched = link
                .watch_stats(|stats| {
                    server_stats::merge(&mut kept, stats);
                    let stats = Some(server_stats::view(&kept));
                    sink(Event::ServerStats { server_id: id.clone(), stats });
                })
                .await;
            if let Err(error) = watched {
                tracing::warn!("couldn't follow the stats of {server_id}: {error:#}");
                let _ = inputs.send(Input::StatsEnded { server_id });
            }
        });
        self.watched_stats.insert(key, task.abort_handle());
    }

    /// Tells an open dropdown that its server is offline, or that it can't say what its machine does.
    fn stats_ended(&self, server_id: &str) {
        let stats = self.is_offline(server_id).then(|| server_stats::placeholder(self.offline_word(server_id)));
        self.emit(Event::ServerStats { server_id: server_id.to_string(), stats });
    }

    /// Whether the server is known to be away, rather than on its way to answer.
    fn is_offline(&self, server_id: &str) -> bool {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
            return false;
        };
        server.out_of_reach || matches!(server.status.state, State::Off | State::Disconnected)
    }

    /// "Off" for a server that is sometimes on, "Offline" for one that should be there.
    fn offline_word(&self, server_id: &str) -> &'static str {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        match server.is_some_and(|server| server.out_of_reach || server.status.state == State::Off) {
            true => "Off",
            false => "Offline",
        }
    }

    /// Shows the server's screen, or the bot's screen of its own, until `WatchScreen` turns it
    /// off, or it fails.
    fn watch_screen(&mut self, server_id: String, bot_id: Option<String>, size: (u32, u32)) {
        let sink = self.sink.clone();
        let (inputs, received) = mpsc::unbounded_channel();
        let task = match self.link(&server_id) {
            Err(error) => {
                sink(Event::Screen { screen: ScreenView::failed(&server_id, bot_id.as_deref(), error) });
                tokio::spawn(async {}).abort_handle()
            }
            Ok(link) => {
                let (id, bot) = (server_id.clone(), bot_id.clone());
                tokio::spawn(async move {
                    let mut view = ScreenView::connecting(&id, bot.as_deref());
                    sink(Event::Screen { screen: view.clone() });
                    let events = sink.clone();
                    let watched = link
                        .watch_screen(size, bot.clone(), received, |packet| {
                            if let Packet::Update(ScreenUpdate::Clipboard { text }) = packet {
                                return events(Event::ScreenClipboard { screen_id: view.screen_id.clone(), text });
                            }
                            if view.take(packet) {
                                events(Event::Screen { screen: view.clone() });
                            }
                        })
                        .await;
                    let Err(error) = watched else { return };
                    tracing::info!("stopped showing the screen {}: {error:#}", view.screen_id);
                    // The server's own reason, when it gave one, is what the client keeps showing.
                    if view.status != ScreenStatus::Failed {
                        sink(Event::Screen { screen: ScreenView::failed(&id, bot.as_deref(), error.to_string()) });
                    }
                })
                .abort_handle()
            }
        };
        let screen_id = crate::screen::screen_id(&server_id, bot_id.as_deref());
        self.watched_screens.insert(screen_id, WatchedScreen { server_id, bot_id, inputs, task, size });
    }

    /// The bot whose screen of its own a client asks for: none where the bots share the server's.
    fn own_screen_of(&self, server_id: &str, bot_id: Option<String>) -> Option<String> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id)?;
        bot_id.filter(|bot_id| server.bots.get(bot_id).is_some_and(|bot| bot.own_screen))
    }

    /// Shows the thread's terminal until `WatchTerminal` turns it off, or it ends.
    fn watch_terminal(
        &mut self,
        server_id: String,
        thread_id: String,
        terminal_id: String,
        size: (u16, u16),
        create: bool,
        project_id: Option<String>,
    ) {
        let sink = self.sink.clone();
        let (inputs, received) = mpsc::unbounded_channel();
        let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let task = match self.link(&server_id) {
            Err(error) => {
                sink(Event::Terminal {
                    terminal: TerminalView::status(&terminal_id, TerminalStatus::Failed, Some(error)),
                });
                tokio::spawn(async {}).abort_handle()
            }
            Ok(link) => {
                let (id, ended) = (terminal_id.clone(), over.clone());
                let request = Request::OpenTerminal {
                    thread_id: thread_id.clone(),
                    terminal_id: terminal_id.clone(),
                    cols: size.0,
                    rows: size.1,
                    create,
                    project_id,
                };
                tokio::spawn(async move {
                    sink(Event::Terminal { terminal: TerminalView::status(&id, TerminalStatus::Connecting, None) });
                    let events = sink.clone();
                    let watched = link
                        .watch_terminal(request, received, |update| {
                            let Some(view) = TerminalView::of(&id, update) else { return };
                            if view.status == TerminalStatus::Ended {
                                ended.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            events(Event::Terminal { terminal: view });
                        })
                        .await;
                    let Err(error) = watched else { return };
                    tracing::info!("stopped showing the terminal {id}: {error:#}");
                    sink(Event::Terminal {
                        terminal: TerminalView::status(&id, TerminalStatus::Failed, Some(error.to_string())),
                    });
                })
                .abort_handle()
            }
        };
        let watched = terminal::Watched { server_id, thread_id, size, inputs, task, over };
        if let Some(old) = self.watched_terminals.insert(terminal_id, watched) {
            old.task.abort();
        }
    }

    /// The connected servers that can keep an update for `server_id` until it is back.
    fn update_holders(&self, server_id: &str) -> Vec<Arc<Link>> {
        let holds = |server: &&Server| {
            server.device.public_key != server_id
                && !server.removed
                && server.status.state == State::Connected
                && server.info.as_ref().is_some_and(|info| info.protocol >= motile_protocol::QUEUED_UPDATES_PROTOCOL)
        };
        self.servers.iter().filter(holds).filter_map(|server| server.link.clone()).collect()
    }

    /// Asks every holder at once; answers once one of them has done it, or with the first error.
    fn ask_holders(&self, id: u64, holders: Vec<Arc<Link>>, request: Request) {
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let mut asked = tokio::task::JoinSet::new();
            for holder in holders {
                let request = request.clone();
                asked.spawn(async move { holder.request(&request).await.map_err(error_text) });
            }
            let answers = asked.join_all().await;
            let done = answers.iter().any(Result::is_ok) || answers.is_empty();
            let first_error = answers.into_iter().find_map(Result::err).unwrap_or_default();
            reply(&sink, id, if done { Ok(json!({})) } else { Err(first_error) });
        });
    }

    /// The update the connected servers keep for `server_id`, the newest if they differ.
    fn queued_update(&self, server_id: &str) -> Option<String> {
        let connected = self.servers.iter().filter(|server| server.status.state == State::Connected);
        let kept = connected.filter_map(|server| server.info.as_ref()).flat_map(|info| &info.queued_updates);
        kept.filter(|update| update.server == server_id)
            .map(|update| update.version.clone())
            .max_by_key(|version| version.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>())
    }

    fn link(&self, server_id: &str) -> Result<Arc<Link>, String> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        if let Some(server) = server.filter(|server| server.removed) {
            let name = short_name(&server.device.name);
            return Err(format!(
                "“{name}” is unlinked, so its threads are read-only. You can delete “{name}” in settings to remove them."
            ));
        }
        server.and_then(|server| server.link.clone()).ok_or_else(|| NOT_CONNECTED.to_string())
    }

    /// Tells the client about a server's projects, each with its icon if this device has the file.
    /// Icons it doesn't have yet are fetched, and the projects are told again when they arrive.
    fn emit_projects(&mut self, server_id: &str, projects: Vec<Project>) {
        self.emit_project_words(server_id, &projects);
        let folder = self.config.data_dir.join("icons");
        let threads =
            self.servers.iter().find(|server| server.device.public_key == server_id).map(|server| &server.threads);
        let keys: Vec<String> = projects.iter().map(|project| project_key(server_id, project, &projects)).collect();
        let view = |(project, key): (Project, String)| {
            let file = project.icon.as_ref().map(|icon| folder.join(format!("{}-{icon}", project.id)));
            let icon_path = file.filter(|file| file.is_file()).map(|file| file.to_string_lossy().into_owned());
            let git_control = project.git.as_ref().map(|git| git::control(git, None));
            // A worktree's button names the pull request of the thread that works in it.
            let own = |worktree: &Worktree| {
                let thread =
                    threads?.values().find(|thread| thread.project_id == project.id && thread.cwd == worktree.path);
                thread?.pull_request.as_ref()
            };
            let controlled = |worktree: &Worktree| {
                Some((worktree.path.clone(), git::control(worktree.git.as_ref()?, own(worktree))))
            };
            let worktree_controls = project.worktrees.iter().filter_map(controlled).collect();
            ProjectView { project, key, icon_path, git_control, worktree_controls }
        };
        let views: Vec<ProjectView> = projects.into_iter().zip(keys).map(view).collect();
        for view in views.iter().filter(|view| view.icon_path.is_none()) {
            self.fetch_icon(server_id, &view.project);
        }
        self.emit(Event::Projects { server_id: server_id.to_string(), projects: views });
    }

    fn fetch_icon(&mut self, server_id: &str, project: &Project) {
        let Some(icon) = &project.icon else { return };
        let Ok(link) = self.link(server_id) else { return };
        let name = format!("{}-{icon}", project.id);
        if !self.icons_asked.insert(name.clone()) {
            return;
        }
        let folder = self.config.data_dir.join("icons");
        let (inputs, server_id, project_id) = (self.inputs.clone(), server_id.to_string(), project.id.clone());
        tokio::spawn(async move {
            let fetched = async {
                let request = Request::ProjectIcon { project_id: project_id.clone() };
                let Message::Icon { data } = link.request(&request).await? else {
                    bail!("Your server didn't answer with an icon.");
                };
                save_icon(&folder, &project_id, &name, &BASE64.decode(data)?)
            };
            match fetched.await {
                Ok(()) => drop(inputs.send(Input::IconFetched { server_id })),
                Err(error) => tracing::debug!(project_id, "couldn't fetch a project's icon: {error:#}"),
            }
        });
    }

    fn project_image(&mut self, id: u64, server_id: String, project_id: String, path: String) {
        let folder = self.config.data_dir.join(SHOWN_FILES).join("project-images");
        let kept = shown_file(&folder, &server_id, &format!("{project_id}/{path}"), None);
        if kept.is_file() {
            return self.reply(id, Ok(json!({ "file": kept })));
        }
        let link = match self.link(&server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let unfinished = kept.with_added_extension(format!("{id}.part"));
            let fetched = async {
                std::fs::create_dir_all(&folder)?;
                let request = Request::ReadFile { project_id, thread_id: None, path, blob: None };
                let (kind, ..) = link.file(&request, &unfinished, MAX_FILE_BYTES).await?;
                anyhow::ensure!(kind == FileKind::Image, "That image is too big to show.");
                std::fs::rename(&unfinished, &kept)?;
                Ok(())
            };
            let answer = fetched.await.map(|()| json!({ "file": kept })).map_err(|error| {
                let _ = std::fs::remove_file(&unfinished);
                error_text(error)
            });
            reply(&sink, id, answer);
        });
    }

    /// Answers with where the image, the video or the file is on this device, fetching it first if
    /// it isn't.
    fn find_media(&mut self, id: u64, server_id: &str, media_id: String) {
        if let Some(file) = self.media.get(&media_id) {
            return self.reply(id, Ok(json!({ "path": file.to_string_lossy() })));
        }
        self.media_asks += 1;
        let asked = self.media_asks;
        if let Some(fetch) = self.media_fetches.get_mut(&media_id) {
            fetch.asked = asked;
            return fetch.waiting.push(id);
        }
        if self.media.unfinished(&media_id).is_none() {
            return self.reply(id, Err("That isn't the name of a file your server keeps.".to_string()));
        }
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let link = match server.filter(|server| server.removed) {
            Some(server) => match self.bucket_holder(server_id) {
                Some(link) => link,
                None => {
                    let only_there = format!("Only “{}” had this, and it's unlinked.", short_name(&server.device.name));
                    return self.reply(id, Err(only_there));
                }
            },
            None => match self.link(server_id) {
                Ok(link) => link,
                Err(error) => return self.reply(id, Err(error)),
            },
        };
        self.media_fetches.insert(media_id, MediaFetch { link, waiting: vec![id], asked, running: None });
        self.fetch_next_media();
    }

    /// Fetches what was asked for last first, which is what the client shows now.
    fn fetch_next_media(&mut self) {
        while self.media_fetches.values().filter(|fetch| fetch.running.is_some()).count() < MEDIA_AT_ONCE {
            let waiting = self.media_fetches.iter().filter(|(_, fetch)| fetch.running.is_none());
            let Some((media_id, link)) =
                waiting.max_by_key(|(_, fetch)| fetch.asked).map(|(id, fetch)| (id.clone(), fetch.link.clone()))
            else {
                return;
            };
            let running = self.fetch_media_file(&media_id, link);
            if let Some(fetch) = self.media_fetches.get_mut(&media_id) {
                fetch.running = Some(running);
            }
        }
    }

    fn fetch_media_file(&self, media_id: &str, link: Arc<Link>) -> AbortHandle {
        let (cache, inputs, sink, media_id) =
            (self.media.clone(), self.inputs.clone(), self.sink.clone(), media_id.to_string());
        let limit = self.media_limit;
        let fetch = tokio::spawn(async move {
            let mut told = Instant::now();
            let progress = |received, size| {
                if told.elapsed() < PROGRESS_EVERY {
                    return;
                }
                told = Instant::now();
                sink(Event::MediaProgress { id: media_id.clone(), received, size });
            };
            let fetched = async {
                let unfinished = cache.unfinished(&media_id).context("There's no room for it on this device.")?;
                let fetched = link.media(&media_id, &unfinished, progress).await;
                let finished = fetched.and_then(|()| Ok(media::finish(&unfinished)?));
                if finished.is_err() {
                    let _ = std::fs::remove_file(&unfinished);
                }
                let file = finished?;
                cache.came(&file, limit);
                anyhow::Ok(file.to_string_lossy().into_owned())
            };
            let result = fetched.await.map_err(error_text);
            let _ = inputs.send(Input::MediaFetched { id: media_id, result });
        });
        fetch.abort_handle()
    }

    /// Tells the client of the projects' dictionaries that it doesn't have as they are.
    fn emit_project_words(&mut self, server_id: &str, projects: &[Project]) {
        for project in projects {
            let key = (server_id.to_string(), project.id.clone());
            if self.voice.project_words.get(&key) == Some(&project.voice_words) {
                continue;
            }
            self.voice.project_words.insert(key, project.voice_words.clone());
            let (server, project, words) = (server_id.to_string(), project.id.clone(), project.voice_words.clone());
            self.emit(Event::VoiceProjectWords { server, project, words });
        }
    }

    /// Tells the client of this device's models now and whenever they change.
    fn tell_device_voice_models(&self) {
        let (mut models, sink) = (self.voice.device.watch(), self.sink.clone());
        tokio::spawn(async move {
            loop {
                let shown = models.borrow_and_update().clone();
                sink(Event::VoiceModels { machine: None, models: shown });
                if models.changed().await.is_err() {
                    return;
                }
            }
        });
    }

    /// Asks the server and answers with an empty object once it says `Ok`.
    fn ask_server(&self, id: u64, server_id: &str, request: Request) {
        let link = match self.link(server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let answer = link.request(&request).await.map(|_| json!({})).map_err(error_text);
            reply(&sink, id, answer);
        });
    }

    /// Changes the models of this device, for no `machine`, or asks the server to.
    fn voice_model(
        &self,
        id: u64,
        machine: Option<String>,
        request: Request,
        here: impl FnOnce(&Arc<motile_voice::Models>, Request) -> anyhow::Result<()>,
    ) {
        match machine {
            Some(server) => self.ask_server(id, &server, request),
            None => self.reply(id, here(&self.voice.device, request).map(|()| json!({})).map_err(error_text)),
        }
    }

    /// The project's dictionary, as its server last listed the project.
    fn project_words(&self, server_id: &str, project_id: &str) -> Vec<VoiceWord> {
        let project = self.cache.projects(server_id).into_iter().find(|project| project.id == project_id);
        project.map(|project| project.voice_words).unwrap_or_default()
    }

    /// The project's dictionary with this device's.
    fn voice_words(&self, project: Option<&voice::ProjectRef>) -> Vec<VoiceWord> {
        let words = project.map(|project| self.project_words(&project.server, &project.project)).unwrap_or_default();
        voice::polish::merge(&self.voice.settings.words, &words)
    }

    /// The server that cleans up a dictation: the project's, else the one it went to, else any
    /// connected one that takes dictations.
    fn voice_writer(&self, project: Option<&voice::ProjectRef>, target: Option<&str>) -> Option<Arc<Link>> {
        let takes = |server: &&Server| {
            !server.removed
                && server.status.state == State::Connected
                && server.info.as_ref().is_some_and(|info| info.voice)
        };
        let named = project.map(|project| project.server.as_str()).or(target);
        let chosen = match named {
            Some(named) => self.servers.iter().filter(takes).find(|server| server.device.public_key == named),
            None => self.servers.iter().find(takes),
        };
        chosen.and_then(|server| server.link.clone())
    }

    fn start_dictation(
        &mut self,
        id: u64,
        target: voice::Target,
        project: Option<voice::ProjectRef>,
        sample_rate: u32,
        raw: bool,
    ) {
        let server = match &target {
            voice::Target::Device => None,
            voice::Target::Server { server } | voice::Target::Cloud { server, .. } => Some(server.clone()),
        };
        let route = match &target {
            voice::Target::Device => Ok(voice::Route::Device(self.voice.device.clone())),
            voice::Target::Server { server } => {
                self.voice_link(server).map(|link| voice::Route::Server(link, VoiceEngine::Local))
            }
            voice::Target::Cloud { server, provider } => {
                let engine = VoiceEngine::Cloud { provider: *provider };
                self.voice_link(server).map(|link| voice::Route::Server(link, engine))
            }
        };
        let route = match route {
            Ok(route) => route,
            Err(error) => return self.reply(id, Err(error)),
        };
        let polish = (!raw).then(|| voice::Polish {
            words: self.voice_words(project.as_ref()),
            writer: self.voice_writer(project.as_ref(), server.as_deref()),
        });
        let session = std::sync::Arc::new(std::sync::OnceLock::<String>::new());
        let (sink, named) = (self.sink.clone(), session.clone());
        let text = move |text: String| {
            let Some(session) = named.get() else { return };
            sink(Event::VoiceText { session: session.clone(), text });
        };
        let started = voice::start(&self.voice.sessions, route, &self.voice.settings, polish, sample_rate, text);
        let started = started.inspect(|started| {
            let _ = session.set(started.clone());
        });
        self.reply(id, started.map(|session| json!({ "session": session })).map_err(error_text));
    }

    /// The link to a server that takes dictations, while it is connected.
    fn voice_link(&self, server_id: &str) -> Result<Arc<Link>, String> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let name = server.map(|server| short_name(&server.device.name)).unwrap_or_else(|| "The server".to_string());
        let Some(server) = server.filter(|server| server.status.state == State::Connected) else {
            return Err(format!("{name} is offline, so it can't write out dictation now."));
        };
        if !server.info.as_ref().is_some_and(|info| info.voice) {
            return Err(format!("Update {name} to dictate there."));
        }
        self.link(server_id)
    }

    fn cancel_media(&mut self, media_id: &str) {
        let Some(MediaFetch { waiting, running, .. }) = self.media_fetches.remove(media_id) else { return };
        if let Some(running) = running {
            running.abort();
        }
        if let Some(unfinished) = self.media.unfinished(media_id) {
            let _ = std::fs::remove_file(unfinished);
        }
        for waiting in waiting {
            self.reply(waiting, Err("The download was stopped.".to_string()));
        }
        self.fetch_next_media();
    }

    /// Sends a file to the server and answers with its path there. An image or a video is kept
    /// on this device too, so it shows without being fetched back.
    fn upload(&mut self, id: u64, server_id: &str, key: String, file: String, poster_of: Option<String>) {
        let link = match self.link(server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let (cache, inputs, sink, told_key) = (self.media.clone(), self.inputs.clone(), self.sink.clone(), key.clone());
        let limit = self.media_limit;
        let upload = tokio::spawn(async move {
            let key = &key;
            let mut told = Instant::now();
            let progress = |sent, size| {
                if told.elapsed() < PROGRESS_EVERY && sent < size {
                    return;
                }
                told = Instant::now();
                sink(Event::UploadProgress { key: key.clone(), sent, size });
            };
            let file = PathBuf::from(file);
            let sent = async {
                let (path, media_id) = link.upload(&file, poster_of, progress).await?;
                if let Some(media_id) = media_id.clone() {
                    tokio::task::spawn_blocking(move || {
                        cache.keep(&media_id, &file);
                        cache.trim(limit);
                    })
                    .await?;
                }
                anyhow::Ok(json!({ "path": path, "media": media_id }))
            };
            let result = sent.await.map_err(error_text);
            let _ = inputs.send(Input::Uploaded { key: key.clone(), result });
        });
        if let Some((waiting, replaced)) = self.uploads.insert(told_key, (id, upload.abort_handle())) {
            replaced.abort();
            self.reply(waiting, Err("The upload was stopped.".to_string()));
        }
    }

    fn thread_view(&self, server_id: &str, thread: &Thread) -> ThreadView {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let children = server.and_then(|server| children_of(&server.threads, &thread.id));
        self.view_with(server, server_id, thread, self.cache.seen_at(&thread.id), children)
    }

    /// The views of many of the server's threads, with their children and when they were seen
    /// read once for all of them.
    fn thread_views<'a>(&self, server_id: &str, threads: impl IntoIterator<Item = &'a Thread>) -> Vec<ThreadView> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let family = server.map(|server| family_of(&server.threads)).unwrap_or_default();
        let seen = self.cache.seen_all();
        let view = |thread: &Thread| {
            let children = server.and_then(|server| children_in(&server.threads, &family, &thread.id));
            self.view_with(server, server_id, thread, seen.get(&thread.id).copied(), children)
        };
        threads.into_iter().map(view).collect()
    }

    /// Tells the clients of the forks of a thread that is gone, which can't be merged back any more.
    fn emit_forks_of(&self, server_id: &str, source_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let is_fork = |thread: &&Thread| {
            thread.forked_from.as_ref().is_some_and(|forked| forked.unmerged && forked.thread_id == source_id)
        };
        for view in self.thread_views(server_id, server.threads.values().filter(is_fork)) {
            self.emit(Event::ThreadUpsert { thread: Box::new(view) });
        }
    }

    fn view_with(
        &self,
        server: Option<&Server>,
        server_id: &str,
        thread: &Thread,
        seen_at: Option<f64>,
        children: Option<Children>,
    ) -> ThreadView {
        let changed = server.and_then(|server| server.link.as_ref()?.changes.applied(thread, now()));
        let thread = changed.as_ref().unwrap_or(thread);
        let moved = Moved::of(thread, |id| self.server_name(id));
        let out_of_reach = server.is_some_and(|server| server.out_of_reach);
        let moving_to = MovingTo::of(thread, |id| self.server_name(id));
        let view = view_of(server_id, thread, seen_at, children, moved, out_of_reach);
        let running = thread.run_settings();
        let picked = self.picks.of(&thread.id).filter(|picked| **picked != running);
        let pick = picked.map(|picked| Pick {
            settings: picked.clone(),
            switches_to: picked.switches_from(&running).then(|| settings_label(server, picked)),
        });
        let forks = has_replies_to_fork(server, thread);
        let merges_into = thread.forked_from.as_ref().filter(|forked| forks && forked.unmerged && !thread.running);
        let is_here = |id: &str| server.is_some_and(|server| server.threads.contains_key(id));
        let merges_into = merges_into.filter(|forked| forked.server.is_none() && is_here(&forked.thread_id));
        ThreadView {
            deleting: self.deleting.contains(&thread.id),
            moving_to,
            goal_shown: self.goal_shown(thread),
            pick,
            forks,
            merges_into: merges_into.map(|forked| forked.thread_id.clone()),
            ..view
        }
    }

    fn goal_shown(&self, thread: &Thread) -> Option<GoalView> {
        thread.goal.as_ref().map(|goal| goals::view(goal, &self.named(), thread.running, thread.monitoring))
    }

    /// Keeps what the user picked for the thread's next message, and shows it.
    fn pick_settings(&mut self, server_id: &str, thread_id: &str, settings: RunSettings) -> Result<(), String> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let thread = server.and_then(|server| server.threads.get(thread_id)).cloned();
        let thread = thread.ok_or("That thread no longer exists.")?;
        self.picks.pick(&self.cache, &thread, settings);
        let view = self.thread_view(server_id, &thread);
        self.emit(Event::ThreadUpsert { thread: Box::new(view) });
        Ok(())
    }

    /// Answers an ask of a thread once its servers are linked as allowing it needs.
    fn answer_once_linked(
        &self,
        id: u64,
        link: Arc<Link>,
        linked: impl std::future::Future<Output = Result<Vec<ServerLink>, String>> + Send + 'static,
        answer: Request,
    ) {
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let answered = async {
                linked.await?;
                link.request(&answer).await.map_err(error_text)
            };
            reply(&sink, id, answered.await.map(|message| serde_json::to_value(message).unwrap_or_default()));
        });
    }

    /// How the threads the agents of the thread work in are doing, on its server and on others.
    fn children_states(&self, server_id: &str, thread_id: &str) -> HashMap<String, ThreadState> {
        let threads = self
            .servers
            .iter()
            .flat_map(|server| server.threads.values().map(|thread| (server.device.public_key.as_str(), thread)));
        ThreadState::of_children(threads, server_id, thread_id)
    }

    /// The models the server runs, or every server's.
    fn known_models(&self, server_id: Option<&str>) -> Vec<KnownModel> {
        let servers = self.servers.iter().filter(|server| server_id.is_none_or(|id| server.device.public_key == id));
        KnownModel::of(servers.flat_map(|server| server.info.iter().flat_map(|info| &info.models)))
    }

    /// The account's servers and server groups, which name the chips of those the messages name.
    /// Removed servers too, as messages from before name them.
    fn known_servers(&self) -> Vec<KnownServer> {
        let mut known: Vec<KnownServer> = self.servers.iter().map(Server::known).collect();
        known.extend(self.known_server_groups());
        known
    }

    /// The account's server groups, as the `@` menu offers them and their chips are named.
    fn known_server_groups(&self) -> Vec<KnownServer> {
        let names: HashMap<&str, String> = self
            .servers
            .iter()
            .filter(|server| !server.removed)
            .map(|server| (server.device.public_key.as_str(), short_name(&server.device.name)))
            .collect();
        let name_of = |id: &str| names.get(id).cloned().unwrap_or_default();
        self.account_groups()
            .iter()
            .map(|group| KnownServer {
                id: group.id.clone(),
                name: server_groups::label(group, name_of),
                icon: server_groups::icon(group).to_string(),
                about: server_groups::joined(&group.members.iter().map(|id| name_of(id)).collect::<Vec<_>>()),
                group: true,
            })
            .collect()
    }

    /// The account's bots, which name the chips of the bots the messages name.
    fn known_bots(&self) -> Vec<KnownBot> {
        let bots = self.servers.iter().flat_map(|server| server.bots.values().map(move |bot| (server, bot)));
        let mut known: Vec<KnownBot> = bots
            .map(|(server, bot)| KnownBot {
                server_id: server.device.public_key.clone(),
                id: bot.id.clone(),
                name: bot.name.clone(),
                description: bot.description.clone(),
                face: bot.face,
                resting: bot.asleep_at.is_some(),
            })
            .collect();
        known.sort_by_key(|bot| bot.name.to_lowercase());
        known
    }

    /// The models, the servers and the bots the chips of a message are named by.
    fn named(&self) -> Named {
        Named { models: self.known_models(None), servers: self.known_servers(), bots: self.known_bots() }
    }

    /// The servers a composer's agent on `server_id` reaches: its own and those it links to.
    fn reached(&self, server_id: &str) -> Vec<&Server> {
        let links = self.commanding_links();
        let reached = self.servers.iter().filter(|server| {
            let key = server.device.public_key.as_str();
            !server.removed && (key == server_id || server_links::linked(&links, server_id, key))
        });
        reached.collect()
    }

    /// The bots the agent of a composer on the server can read and ask, for its `@` menu: those of
    /// the servers it reaches, the resting ones last, but not the bot it writes to or a member of
    /// the group chat it writes in.
    fn bot_choices(&self, server_id: &str, writing_in: Option<&str>) -> Vec<KnownBot> {
        let reached: Vec<&str> =
            self.reached(server_id).iter().map(|server| server.device.public_key.as_str()).collect();
        let members = writing_in.and_then(|thread| self.chat_of(thread)).unwrap_or_default();
        let writes_to = |bot: &KnownBot| {
            let server = self.servers.iter().find(|server| server.device.public_key == bot.server_id);
            server
                .and_then(|server| server.bots.get(&bot.id))
                .is_some_and(|known| Some(known.chat_id.as_str()) == writing_in)
        };
        let mut bots = self.known_bots();
        bots.retain(|bot| {
            reached.contains(&bot.server_id.as_str())
                && !writes_to(bot)
                && !members.iter().any(|member| member.bot_id == bot.id)
        });
        bots.sort_by_key(|bot| bot.resting);
        bots
    }

    /// The account's servers' names, by id.
    fn server_names(&self) -> HashMap<String, String> {
        let names =
            self.servers.iter().map(|server| (server.device.public_key.clone(), short_name(&server.device.name)));
        names.collect()
    }

    /// Gives the open thread's transcript its folder, the servers' names and where the thread moved.
    fn refresh_places(&mut self, thread_id: &str) {
        let Some(server_id) = self.open.get(thread_id).map(|open| open.server_id.clone()) else { return };
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let thread = server.and_then(|server| server.threads.get(thread_id));
        let cwd = thread.map(|thread| thread.cwd.clone()).unwrap_or_default();
        let Named { models, servers, bots } = self.named();
        let places = Places { models, servers, bots, ..Places::of(&server_id, thread, self.server_names()) };
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let splices = [open.transcript.set_cwd(&cwd), open.transcript.set_places(places)];
        for splice in splices.into_iter().flatten() {
            self.emit_rows(thread_id, false, splice);
        }
    }

    /// The server's name as the places a long one crowds have it.
    fn server_name(&self, server_id: &str) -> String {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        server.map_or_else(|| OTHER_SERVER.to_string(), |server| short_name(&server.device.name))
    }

    /// The next `Welcome` tells the clients the thread again, as they may show it otherwise than told.
    fn doubt(&self, server_id: &str, thread_id: &str) {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        if server.and_then(|server| server.threads.get(thread_id)).is_some_and(is_chat) {
            return;
        }
        self.told.borrow_mut().doubt(server_id, thread_id);
    }

    /// Tells the clients the thread as it is without the change that failed: the one that made it put
    /// back what it showed before, which may be older than what came since.
    fn tell_again(&self, server_id: &str, thread_id: &str) {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        if let Some(thread) = server.and_then(|server| server.threads.get(thread_id)).filter(|thread| !is_chat(thread))
        {
            let view = self.thread_view(server_id, thread);
            self.emit(Event::ThreadUpsert { thread: Box::new(view) });
        }
        self.doubt(server_id, thread_id);
    }

    /// The request's place among its thread's, for one that changes the thread or has to come after
    /// the changes made before it.
    fn turn(&self, server_id: &str, link: &Link, request: &Request) -> Option<Turn> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id)?;
        let thread_id = match request {
            Request::Update { thread_id, .. }
            | Request::MoveToProject { thread_id, .. }
            | Request::TurnIntoProject { thread_id }
            | Request::Send { thread_id: Some(thread_id), .. }
            | Request::SendQueued { thread_id, .. }
            | Request::Continue { thread_id, .. }
            | Request::Delete { thread_id } => thread_id,
            Request::UpdateBot { bot_id, .. }
            | Request::SleepBot { bot_id }
            | Request::WakeBot { bot_id, .. }
            | Request::DeleteBot { bot_id } => &server.bots.get(bot_id)?.chat_id,
            Request::UpdateGroup { group_id, .. }
            | Request::SleepGroup { group_id }
            | Request::WakeGroup { group_id, .. }
            | Request::DeleteGroup { group_id } => &server.groups.get(group_id)?.chat_id,
            _ => return None,
        };
        Some(link.changes.add(thread_id, request.clone(), now()))
    }

    /// Shows the thread and the threads its agent started as deleting, which its server deletes
    /// with it, and answers with their ids.
    fn start_deleting(&mut self, server_id: &str, thread_id: &str) -> Vec<String> {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
            return Vec::new();
        };
        let mut ids = descendants_of(&server.threads, thread_id);
        ids.push(thread_id.to_string());
        self.set_deleting(server_id, &ids, true);
        ids
    }

    fn set_deleting(&mut self, server_id: &str, thread_ids: &[String], deleting: bool) {
        for id in thread_ids {
            if deleting {
                self.deleting.insert(id.clone());
            } else {
                self.deleting.remove(id);
            }
        }
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let threads: Vec<Thread> = thread_ids.iter().filter_map(|id| server.threads.get(id).cloned()).collect();
        for thread in threads {
            let view = self.thread_view(server_id, &thread);
            self.emit(Event::ThreadUpsert { thread: Box::new(view) });
        }
    }

    /// Shows the open thread's agents again once a thread one of them works in changed how it is
    /// doing, which their tool calls say only later.
    fn refresh_agents(&mut self, thread_id: &str) {
        let Some(server_id) = self.open.get(thread_id).map(|open| open.server_id.clone()) else { return };
        let threads = self.children_states(&server_id, thread_id);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        if threads == open.threads {
            return;
        }
        open.threads = threads;
        let splice = open.transcript.set_agents(&open.agents, &open.threads);
        if let Some(splice) = splice {
            self.emit_rows(thread_id, false, splice);
        }
        self.agents_changed(thread_id);
    }

    /// Sends the thread's agents, or once `AGENTS_EVERY` has passed since they last were.
    fn agents_changed(&mut self, thread_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let wait = open.agents_sent.map_or(Duration::ZERO, |sent| AGENTS_EVERY.saturating_sub(sent.elapsed()));
        if wait.is_zero() {
            open.agents_sent = Some(Instant::now());
            let agents = agents_event(thread_id, &open.agents, &open.threads, open.transcript.places());
            return self.emit(agents);
        }
        if std::mem::replace(&mut open.agents_due, true) {
            return;
        }
        let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let _ = inputs.send(Input::AgentsDue { thread_id });
        });
    }

    /// Tells the clients again of the threads whose agents started the thread's, which show how
    /// it is doing.
    fn emit_ancestors(&mut self, server_id: &str, parent: Option<&str>) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let mut seen = HashSet::new();
        let mut ancestors = Vec::new();
        let mut bot = None;
        let mut next = parent.map(String::from);
        while let Some(id) = next.filter(|id| seen.insert(id.clone())) {
            let Some(thread) = server.threads.get(&id) else { break };
            if is_chat(thread) {
                bot = bot_of_project(&thread.project_id).map(String::from);
                break;
            }
            next = thread.parent.as_ref().map(|parent| parent.thread_id.clone());
            ancestors.push(thread.clone());
        }
        for thread in ancestors {
            let view = self.thread_view(server_id, &thread);
            self.emit(Event::ThreadUpsert { thread: Box::new(view) });
        }
        if let Some(bot_id) = bot {
            self.emit_bot(server_id, &bot_id);
        }
    }

    // ---- copies of the servers' threads ----

    /// Whether the server has every thread of the account's other servers it can reach.
    fn sync_view(&self, server: &Server) -> Option<SyncView> {
        if server.removed {
            return None;
        }
        if let Some(view) = self.backup_line(server) {
            return Some(view);
        }
        let id = &server.device.public_key;
        let synced_at = self.relay.synced_at.get(id).copied();
        let view = |state, text: &str| Some(SyncView { state, text: text.into(), error: None, synced_at });
        let others: Vec<&Server> = self.servers.iter().filter(|other| other.device.public_key != *id).collect();
        if others.is_empty() {
            return Some(SyncView {
                state: SyncState::Off,
                text: "Nothing to sync with yet".into(),
                error: None,
                synced_at: None,
            });
        }
        if server.info.as_ref().is_some_and(|info| info.protocol < SYNC_PROTOCOL) {
            return Some(SyncView {
                state: SyncState::Off,
                text: "Update it to sync".into(),
                error: None,
                synced_at: None,
            });
        }
        if server.status.state != State::Connected {
            return view(SyncState::Off, "Not syncing");
        }
        if self.carries_visibly(id) {
            let copying: Vec<&(relay::Transfer, u64)> =
                self.relay.copying.iter().filter(|(transfer, _)| transfer.target == *id).collect();
            let total: u64 = copying.iter().map(|(transfer, _)| transfer.until.saturating_sub(transfer.after)).sum();
            let done: u64 = copying
                .iter()
                .map(|(transfer, reached)| reached.min(&transfer.until).saturating_sub(transfer.after))
                .sum();
            let text = format!("Syncing · {}%", done * 100 / total.max(1));
            return view(SyncState::Copying, &text);
        }
        if let Some(failure) = self.relay.failed.get(id) {
            let from = failure
                .origin
                .as_ref()
                .and_then(|origin| self.servers.iter().find(|server| server.device.public_key == *origin));
            let text = match from {
                Some(from) => format!("Couldn't sync from {}", from.device.name),
                None => "Couldn't sync".into(),
            };
            return Some(SyncView { state: SyncState::Failed, text, error: Some(failure.error.clone()), synced_at });
        }
        if self.relay.waiting.contains(id) {
            return view(SyncState::Waiting, "Paused until Wi-Fi");
        }
        let peers = self.peers();
        if !others.iter().any(|other| other.removed || peers.contains_key(&other.device.public_key)) {
            return view(SyncState::Waiting, "Others offline");
        }
        match synced_at {
            Some(_) => view(SyncState::Synced, "Synced"),
            None => view(SyncState::Copying, "Syncing"),
        }
    }

    fn backs_up(&self) -> bool {
        let uses_it =
            |server: &Server| !server.removed && server.info.as_ref().is_some_and(|info| info.backup.is_some());
        self.backup.saved.bucket.is_some() || self.servers.iter().any(uses_it)
    }

    /// What the line under a connected server says of its backup, while the account has one and
    /// no client carries threads to it.
    fn backup_line(&self, server: &Server) -> Option<SyncView> {
        let info = server.info.as_ref().filter(|_| self.backs_up() && server.status.state == State::Connected)?;
        if info.protocol < BACKUP_PROTOCOL {
            let view =
                SyncView { state: SyncState::Off, text: "Update it to back up".into(), error: None, synced_at: None };
            return Some(view);
        }
        let id = &server.device.public_key;
        if self.relay.failed.contains_key(id) {
            return None;
        }
        let line = backup::line(info.backup.as_ref(), self.backup.failed.get(id), self.backup.saved.bucket.is_some());
        // The server's own work comes first; what the client carries to it shows only while the
        // backup has nothing to say, so the line never swaps between the two.
        let busy = matches!(line.state, SyncState::Copying | SyncState::Failed);
        if !busy && self.carries_visibly(id) {
            return None;
        }
        Some(line)
    }

    /// Whether the running round still carries to the server and has run long enough to say so.
    fn carries_visibly(&self, id: &str) -> bool {
        self.relay.quiet_since.is_none()
            && self.relay.copying.iter().any(|(transfer, reached)| transfer.target == id && *reached < transfer.until)
    }

    /// Gives the bucket this device keeps to a connected server that has none.
    fn give_backup(&mut self, server_id: &str) {
        let Some(bucket) = self.backup.saved.bucket.clone() else { return };
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let lacks = server.info.as_ref().is_some_and(|info| info.protocol >= BACKUP_PROTOCOL && info.backup.is_none());
        let Some(link) = server.link.clone().filter(|_| lacks && !server.removed) else { return };
        if self.backup.failed.contains_key(server_id) || !self.backup.giving.insert(server_id.to_string()) {
            return;
        }
        let (inputs, server_id) = (self.inputs.clone(), server_id.to_string());
        tokio::spawn(async move {
            let result =
                link.request(&Request::SetBackup { bucket: Some(bucket) }).await.map(|_| ()).map_err(error_text);
            let _ = inputs.send(Input::BackupGiven { server_id, result });
        });
    }

    /// The connected servers that can back up, the first one first.
    fn backup_links(&self) -> Vec<(String, Arc<Link>)> {
        let mut links: Vec<(String, Arc<Link>)> = self
            .servers
            .iter()
            .filter(|server| !server.removed && server.status.state == State::Connected)
            .filter(|server| server.info.as_ref().is_some_and(|info| info.protocol >= BACKUP_PROTOCOL))
            .filter_map(|server| Some((server.device.public_key.clone(), server.link.clone()?)))
            .collect();
        links.sort_by(|a, b| a.0.cmp(&b.0));
        links
    }

    /// Has the first connected server check the bucket, then keeps it and gives it to the others;
    /// or stops every connected server's backup.
    fn set_backup(&mut self, id: u64, bucket: Option<Bucket>) {
        let links = self.backup_links();
        if bucket.is_some() && links.is_empty() {
            return self.reply(id, Err("Connect one of your servers so it can check the bucket.".into()));
        }
        let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
        tokio::spawn(async move {
            let request = Request::SetBackup { bucket: bucket.clone() };
            let mut links = links.into_iter();
            if bucket.is_some() {
                let Some((server_id, first)) = links.next() else { return };
                if let Err(error) = first.request(&request).await {
                    return reply(&sink, id, Err(error_text(error)));
                }
                let _ = inputs.send(Input::BackupGiven { server_id, result: Ok(()) });
            }
            let _ = inputs.send(Input::BackupChecked { bucket });
            reply(&sink, id, Ok(json!({})));
            for (server_id, link) in links {
                let result = link.request(&request).await.map(|_| ()).map_err(error_text);
                let _ = inputs.send(Input::BackupGiven { server_id, result });
            }
        });
    }

    fn schedule_relay(&mut self, delay: Duration) {
        if self.relay.timer.is_some() || !self.signed_in_now() {
            return;
        }
        let inputs = self.inputs.clone();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = inputs.send(Input::Relay);
        });
        self.relay.timer = Some(timer.abort_handle());
    }

    /// The connected servers that keep copies of the others' threads.
    fn peers(&self) -> HashMap<String, Arc<Link>> {
        let syncs = |server: &&Server| {
            server.status.state == State::Connected
                && server.info.as_ref().is_some_and(|info| info.protocol >= SYNC_PROTOCOL)
        };
        let peers = self.servers.iter().filter(syncs);
        peers.filter_map(|server| Some((server.device.public_key.clone(), server.link.clone()?))).collect()
    }

    /// Copies what each connected server lacks of the account's threads, one round at a time.
    fn start_relay(&mut self) {
        self.relay.timer = None;
        if self.relay.running {
            self.relay.again = true;
            return;
        }
        let peers = self.peers();
        if peers.is_empty() {
            return;
        }
        let origin = |server: &Server| {
            let origin = Origin { name: server.device.name.clone(), platform: server.device.platform.clone() };
            (server.device.public_key.clone(), origin)
        };
        let origins = self.servers.iter().map(origin).collect();
        let (inputs, metered) = (self.inputs.clone(), self.relay.metered);
        self.relay.running = true;
        tokio::spawn(async move {
            let progress = inputs.clone();
            let report = move |step| drop(progress.send(Input::RelayProgress(step)));
            let round = relay::round(peers, origins, metered, report).await;
            let _ = inputs.send(Input::Relayed(round));
        });
    }

    fn relay_progress(&mut self, progress: relay::Progress) {
        match progress {
            relay::Progress::Planned(transfers) => {
                self.relay.copying = transfers.into_iter().map(|transfer| (transfer.clone(), transfer.after)).collect();
                self.relay.quiet_since = Some(Instant::now());
            }
            relay::Progress::Carried { origin, target, mark } => {
                let mut copying = self.relay.copying.iter_mut();
                let Some((_, reached)) =
                    copying.find(|(transfer, _)| transfer.origin == origin && transfer.target == target)
                else {
                    return;
                };
                *reached = mark.change;
            }
        }
        if self.relay.shows_progress(Instant::now()) {
            self.emit_servers();
        }
    }

    fn relayed(&mut self, round: relay::Round) {
        self.relay.running = false;
        self.relay.copying.clear();
        self.relay.quiet_since = None;
        let origins: Vec<String> = self.servers.iter().map(|server| server.device.public_key.clone()).collect();
        let behind: HashSet<String> =
            relay::plan(&round.marks, &origins, false).into_iter().map(|transfer| transfer.target).collect();
        self.relay.waiting = if self.relay.metered { behind.clone() } else { HashSet::new() };
        for server_id in round.marks.keys() {
            if !round.failed.contains_key(server_id) && !behind.contains(server_id) {
                self.relay.synced_at.insert(server_id.clone(), now());
            }
        }
        let furthest = |marks: &HashMap<String, relay::Marks>, origin: &str| {
            let copies = marks.values().filter_map(|server| server.copies.get(origin).map(|copy| (server, copy)));
            copies.map(|(server, copy)| (server.whole_to(origin, &copy.log_id), copy.change, copy.log_id.clone())).max()
        };
        let mut changed = round.changed;
        for server in self.servers.iter().filter(|server| server.removed) {
            let origin = &server.device.public_key;
            if furthest(&self.relay.marks, origin) != furthest(&round.marks, origin) {
                changed.insert(origin.clone());
            }
        }
        self.relay.failed = round.failed;
        self.relay.marks = round.marks;
        for server_id in std::mem::take(&mut self.relay.reconnected) {
            self.relay.marks.remove(&server_id);
        }
        self.emit_servers();
        let removed: Vec<String> = self
            .servers
            .iter()
            .filter(|server| server.removed)
            .map(|server| server.device.public_key.clone())
            .collect();
        for origin in removed {
            if changed.contains(&origin) || !self.relay.read.contains(&origin) {
                self.fetch_copies(&origin);
            }
        }
        if std::mem::take(&mut self.relay.again) {
            self.schedule_relay(RELAY_SOON);
        }
    }

    /// The connected server whose copy of the removed server's threads goes furthest.
    fn holder(&self, origin: &str) -> Option<Arc<Link>> {
        let peers = self.peers();
        let holder = relay::best_holder(&self.relay.marks, origin).and_then(|holder| peers.get(&holder).cloned());
        holder.or_else(|| {
            let mut ids: Vec<&String> = peers.keys().collect();
            ids.sort();
            ids.first().and_then(|id| peers.get(*id).cloned())
        })
    }

    /// The connected server that keeps a copy of the removed server's threads and can fetch its
    /// media from the bucket.
    fn bucket_holder(&self, origin: &str) -> Option<Arc<Link>> {
        let peers = self.peers();
        let backs_up = |id: &String| {
            let server = self.servers.iter().find(|server| server.device.public_key == *id);
            server.and_then(|server| server.info.as_ref()).is_some_and(|info| info.backup.is_some())
        };
        let best = relay::best_holder(&self.relay.marks, origin).filter(|id| backs_up(id) && peers.contains_key(id));
        let mut ids: Vec<&String> = peers.keys().filter(|id| backs_up(id)).collect();
        ids.sort();
        let id = best.or_else(|| ids.first().map(|id| (*id).clone()))?;
        peers.get(&id).cloned()
    }

    fn fetch_copies(&mut self, origin: &str) {
        let Some(link) = self.holder(origin) else { return };
        let (inputs, origin) = (self.inputs.clone(), origin.to_string());
        tokio::spawn(async move {
            match link.request(&Request::Copies { origin: origin.clone() }).await {
                Ok(Message::Copies { projects, threads, bots, .. }) => {
                    let _ = inputs.send(Input::CopiesFetched { origin, projects, threads, bots });
                }
                Ok(other) => tracing::debug!("unexpected answer to copies: {other:?}"),
                Err(error) => tracing::debug!(origin, "couldn't read a removed server's threads: {error:#}"),
            }
        });
    }

    /// Shows a removed server's threads as the copy has them. None of them works any more.
    fn copies_fetched(&mut self, origin: &str, projects: Vec<Project>, threads: Vec<Thread>, bots: Vec<CopiedBot>) {
        if !self.servers.iter().any(|server| server.device.public_key == origin && server.removed) {
            return;
        }
        let restored = |bot: &CopiedBot| self.relay.restored.contains(&(origin.to_string(), bot.id.clone()));
        let bots: Vec<CopiedBot> = bots.into_iter().filter(|bot| !restored(bot)).collect();
        if let Some(server) = self.server_mut(origin)
            && server.copied_bots != bots
        {
            server.copied_bots = bots;
            self.emit_servers();
        }
        let threads: Vec<Thread> = threads.into_iter().map(stopped).collect();
        let shown = self.servers.iter().find(|server| server.device.public_key == origin).map(|server| &server.threads);
        let same = shown.is_some_and(|shown| {
            shown.len() == threads.len() && threads.iter().all(|thread| shown.get(&thread.id) == Some(thread))
        });
        if !self.relay.read.insert(origin.to_string()) && same {
            return;
        }
        self.media.remove(&self.cache.set_threads(origin, &threads));
        self.cache.set_projects(origin, &projects);
        let behind: Vec<String> = threads
            .iter()
            .filter(|thread| self.open.contains_key(&thread.id) && self.cache.synced_rev(&thread.id) < thread.rev)
            .map(|thread| thread.id.clone())
            .collect();
        let Some(server) = self.server_mut(origin) else { return };
        server.threads = threads.iter().map(|thread| (thread.id.clone(), thread.clone())).collect();
        let views = self.thread_views(origin, &threads);
        self.emit(Event::Threads { server_id: origin.to_string(), threads: views });
        self.emit_projects(origin, projects);
        for thread_id in behind {
            self.open_copy(origin, &thread_id);
        }
    }

    fn is_away(&self, server_id: &str) -> bool {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        server.is_some_and(|server| !server.removed && server.status.state != State::Connected)
    }

    fn is_removed(&self, server_id: &str) -> bool {
        self.servers.iter().any(|server| server.device.public_key == server_id && server.removed)
    }

    /// The connected servers that keep a copy of the removed server's threads, or the one that
    /// would be asked for them when none is known to.
    fn copy_holders(&self, origin: &str) -> Vec<String> {
        let peers = self.peers();
        let copies = |id: &String| self.relay.marks.get(id).is_some_and(|marks| marks.copies.contains_key(origin));
        let mut ids: Vec<String> = peers.keys().cloned().collect();
        ids.sort();
        let holders: Vec<String> = ids.iter().filter(|id| copies(id)).cloned().collect();
        match holders.is_empty() {
            true => ids.into_iter().take(1).collect(),
            false => holders,
        }
    }

    /// Deletes a removed server's thread and the agents it started from every connected server's
    /// copy. Each logs the deletion, so the copies that aren't connected drop them too.
    fn delete_copy(&mut self, id: u64, origin: &str, thread_id: &str) {
        let name = self.server_name(origin);
        let holders = self.copy_holders(origin);
        if holders.is_empty() {
            return self.reply(id, Err(format!("Connect a server that keeps “{name}”'s threads to delete this one.")));
        }
        let protocol = |id: &String| {
            let server = self.servers.iter().find(|server| server.device.public_key == *id);
            server.and_then(|server| server.info.as_ref()).map_or(0, |info| info.protocol)
        };
        let able: Vec<Arc<Link>> = holders
            .iter()
            .filter(|id| protocol(id) >= motile_protocol::DELETE_COPY_PROTOCOL)
            .filter_map(|id| self.servers.iter().find(|server| server.device.public_key == *id)?.link.clone())
            .collect();
        if able.is_empty() {
            return self.reply(id, Err(format!("Update your servers to delete “{name}”'s threads.")));
        }
        let thread_ids = self.start_deleting(origin, thread_id);
        let request = Request::DeleteCopy { origin: origin.to_string(), thread_id: thread_id.to_string() };
        let (sink, inputs, origin) = (self.sink.clone(), self.inputs.clone(), origin.to_string());
        tokio::spawn(async move {
            let mut asked = tokio::task::JoinSet::new();
            for holder in able {
                let request = request.clone();
                asked.spawn(async move { holder.request(&request).await.map_err(error_text) });
            }
            let answers = asked.join_all().await;
            if answers.iter().any(Result::is_ok) {
                let _ = inputs.send(Input::CopyDeleted { origin, thread_ids });
                return reply(&sink, id, Ok(json!({})));
            }
            let error = answers.into_iter().find_map(Result::err).unwrap_or_default();
            let _ = inputs.send(Input::DeleteFailed { server_id: origin, thread_ids });
            reply(&sink, id, Err(error));
        });
    }

    /// The connected servers that can take over the removed server's bots: those that back up to
    /// the bucket their home folders are in and whose copy of it goes as far as any other, which
    /// the takeover deletes, and has all it logged as far as any other has.
    fn bot_takers(&self, origin: &str) -> Vec<String> {
        let furthest = |log_id: &str| {
            let copies = self.relay.marks.values().filter_map(|marks| marks.copies.get(origin));
            copies.filter(|copy| copy.log_id == log_id).map(|copy| copy.change).max().unwrap_or(0)
        };
        let furthest_whole =
            |log_id: &str| self.relay.marks.values().map(|marks| marks.whole_to(origin, log_id)).max().unwrap_or(0);
        let holds = |id: &String| {
            let Some(marks) = self.relay.marks.get(id) else { return false };
            let Some(copy) = marks.copies.get(origin) else { return false };
            copy.change >= furthest(&copy.log_id)
                && marks.whole_to(origin, &copy.log_id) >= furthest_whole(&copy.log_id)
        };
        // A connected server whose logs weren't read, or that failed partway through taking a copy,
        // may hold more than its marks say, which the handover would delete.
        if self.peers().keys().any(|id| !self.relay.marks.contains_key(id) || self.relay.failed.contains_key(id)) {
            return Vec::new();
        }
        let takes = |server: &&Server| {
            let info = server.info.as_ref();
            !server.removed
                && server.status.state == State::Connected
                && holds(&server.device.public_key)
                && info.is_some_and(|info| {
                    info.protocol >= motile_protocol::RESTORE_BOTS_PROTOCOL && info.backup.is_some()
                })
        };
        self.servers.iter().filter(takes).map(|server| server.device.public_key.clone()).collect()
    }

    /// Has `server_id` take over the removed server's bots.
    fn restore_bots(&mut self, id: u64, server_id: &str, origin: &str) {
        if !self.bot_takers(origin).iter().any(|taker| taker == server_id) {
            return self.reply(id, Err("That server can't take over these bots now.".into()));
        }
        // The round under way may have found a copy that goes further, which the handover would delete.
        if self.relay.running {
            return self
                .reply(id, Err("Your servers are still copying each other's chats. Try again in a moment.".into()));
        }
        let link = match self.link(server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        // Only the bots it offers: another server's copy may still list one taken over meanwhile.
        let running: HashSet<&String> =
            self.servers.iter().filter(|server| !server.removed).flat_map(|server| server.bots.keys()).collect();
        let removed = self.servers.iter().find(|server| server.device.public_key == origin);
        let bot_ids: Vec<String> = removed
            .map(|server| server.copied_bots.iter().filter(|bot| !running.contains(&bot.id)).map(|bot| bot.id.clone()))
            .into_iter()
            .flatten()
            .collect();
        if bot_ids.is_empty() {
            return self.reply(id, Err("That server has no bots left to take over.".into()));
        }
        let request = Request::RestoreBots { origin: origin.to_string(), bot_ids };
        let (sink, inputs, origin) = (self.sink.clone(), self.inputs.clone(), origin.to_string());
        tokio::spawn(async move {
            let answer = match link.request(&request).await {
                Ok(Message::BotsRestored { bot_ids }) => Ok(bot_ids),
                Ok(other) => Err(format!("unexpected answer to restoring bots: {other:?}")),
                Err(error) => Err(error_text(error)),
            };
            if let Ok(bot_ids) = &answer {
                let _ = inputs.send(Input::BotsRestored { origin, bot_ids: bot_ids.clone() });
            }
            reply(&sink, id, answer.map(|bot_ids| json!({ "bot_ids": bot_ids })));
        });
    }

    /// Reads the transcript of a removed server's thread from a server's copy of it.
    fn open_copy(&self, origin: &str, thread_id: &str) {
        let Some(link) = self.holder(origin) else { return };
        let (inputs, origin, thread_id) = (self.inputs.clone(), origin.to_string(), thread_id.to_string());
        tokio::spawn(async move {
            let result = link.open_copy(&origin, &thread_id).await.map_err(error_text);
            let _ = inputs.send(Input::CopyOpened { thread_id, result });
        });
    }

    /// Shows the transcript the copy has, in place of what the cache had.
    fn copy_opened(&mut self, thread_id: &str, result: Result<Vec<Item>, String>) {
        let Some(open) = self.open.get(thread_id) else { return };
        let items = match result {
            Ok(items) => items,
            Err(error) => return tracing::debug!(thread_id, "couldn't read a removed server's thread: {error}"),
        };
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let rev = server.and_then(|server| server.threads.get(thread_id)).map_or(0, |thread| thread.rev);
        let rev = items.iter().map(|item| item.rev).max().unwrap_or(0).max(rev);
        self.thread_message(thread_id, Message::Opened { reset: true, activity: Activity::default(), start: None });
        self.thread_message(thread_id, Message::Items { items });
        self.thread_message(thread_id, Message::Synced { rev });
    }

    // ---- what the servers say ----

    fn link_event(&mut self, server_id: &str, event: LinkEvent) {
        match event {
            LinkEvent::Status(status) => {
                let refused = status.state == State::Refused;
                let connected = status.state == State::Connected;
                let was_offline = self.is_offline(server_id);
                let Some(server) = self.server_mut(server_id) else { return };
                server.away_since = match status.state {
                    State::Connected => None,
                    _ => server.away_since.or_else(|| Some(Instant::now())),
                };
                let changed = (server.status.state == State::Connected) != connected;
                let lost = server.status.state == State::Connected && !connected;
                server.lost_at = match (server.status.state, status.state) {
                    (_, State::Connected) => None,
                    (State::Connected, _) => Some(now()),
                    _ => server.lost_at,
                };
                // An always on server is only ever reconnecting: its threads keep showing as live.
                let out_of_reach = server.device.sometimes_off
                    && match status.state {
                        State::Connected => false,
                        State::Connecting => server.out_of_reach,
                        State::Disconnected
                        | State::Off
                        | State::Refused
                        | State::ClientOutdated
                        | State::ServerOutdated => true,
                    };
                let reach_changed = server.out_of_reach != out_of_reach;
                server.out_of_reach = out_of_reach;
                if let Some(link) = &server.link {
                    link.dialing.send_replace(status.state == State::Connecting);
                }
                server.status = status;
                if changed {
                    self.cache.keep(&seen_key(server_id), &now());
                }
                self.emit_status(server_id);
                if reach_changed {
                    self.reach_changed(server_id);
                }
                let offline = self.is_offline(server_id);
                if offline && !was_offline && self.watched_stats.contains_key(server_id) {
                    self.stats_ended(server_id);
                }
                if connected {
                    self.send_outbox();
                    self.send_engaged();
                    // The server's `Welcome` came just before, while it wasn't connected yet, so
                    // what every server is given skipped it then.
                    if changed {
                        self.keep_all_servers();
                        self.keep_server_map();
                        self.keep_preferences();
                        self.tell_of_release();
                        self.tell_pressed(Some(server_id));
                    }
                    // An open dropdown whose server went away follows it again.
                    if self.watched_stats.get(server_id).is_some_and(AbortHandle::is_finished) {
                        let loading = Some(server_stats::placeholder("Loading"));
                        self.emit(Event::ServerStats { server_id: server_id.to_string(), stats: loading });
                        self.watch_stats(server_id.to_string());
                    }
                    let screens: Vec<(Option<String>, (u32, u32))> = self
                        .watched_screens
                        .values()
                        .filter(|watched| watched.server_id == server_id && watched.task.is_finished())
                        .map(|watched| (watched.bot_id.clone(), watched.size))
                        .collect();
                    for (bot_id, size) in screens {
                        self.watch_screen(server_id.to_string(), bot_id, size);
                    }
                    let terminals: Vec<(String, String, (u16, u16))> = self
                        .watched_terminals
                        .iter()
                        .filter(|(_, watched)| watched.resumes(server_id))
                        .map(|(id, watched)| (id.clone(), watched.thread_id.clone(), watched.size))
                        .collect();
                    for (terminal_id, thread_id, size) in terminals {
                        self.watch_terminal(server_id.to_string(), thread_id, terminal_id, size, false, None);
                    }
                }
                // The server may have been removed from the account, or this device, or moved to the
                // account's new relay, which this device would otherwise follow only within the minute.
                if refused || lost {
                    self.check_account();
                }
            }
            LinkEvent::List(message) => self.list_message(server_id, message),
            LinkEvent::Alert(alert) => self.alert(server_id, alert),
            LinkEvent::Skills { project_id, accounts } => self.skills_sent(server_id, &project_id, accounts),
            LinkEvent::VoiceModels(models) => {
                self.emit(Event::VoiceModels { machine: Some(server_id.to_string()), models });
            }
            LinkEvent::VoiceProviders(providers) => {
                self.emit(Event::VoiceProviders { server: server_id.to_string(), providers });
            }
            LinkEvent::Thread { thread_id, message } if self.open.contains_key(&thread_id) => {
                self.thread_message(&thread_id, message)
            }
            LinkEvent::Thread { thread_id, message } => self.followed_message(&thread_id, message),
        }
    }

    fn list_message(&mut self, server_id: &str, message: Message) {
        match message {
            Message::Welcome { server: info, threads, projects, removed, bots, groups, .. } => {
                let threads = match removed {
                    Some(removed) => {
                        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                        with_changes(server.map(|server| &server.threads), threads, &removed)
                    }
                    None => threads,
                };
                let chats = bots.iter().map(Bot::chat).chain(groups.iter().map(GroupChat::chat));
                let threads: Vec<Thread> = threads.into_iter().filter(|thread| !is_chat(thread)).chain(chats).collect();
                self.cache.set_server_info(server_id, &info);
                self.media.remove(&self.cache.set_threads(server_id, &threads));
                self.cache.set_projects(server_id, &projects);
                self.cache.keep(&bots_key(server_id), &bots);
                self.cache.keep(&groups_key(server_id), &groups);
                let Some(server) = self.server_mut(server_id) else { return };
                server.info = Some(info);
                self.reprogram(server_id, true);
                let Some(server) = self.server_mut(server_id) else { return };
                server.threads = threads.into_iter().map(|thread| (thread.id.clone(), thread)).collect();
                server.bots = bots.into_iter().map(|bot| (bot.id.clone(), bot)).collect();
                server.groups = groups.into_iter().map(|group| (group.id.clone(), group)).collect();
                let bot_ids: Vec<String> = server.bots.keys().cloned().collect();
                server.instructions.retain(|bot_id, _| bot_ids.contains(bot_id));
                self.keep_instructions(server_id);
                for bot_id in &bot_ids {
                    self.read_instructions(server_id, bot_id);
                }
                let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
                    return;
                };
                let listed = || server.threads.values().filter(|thread| !is_chat(thread));
                listed().for_each(|thread| self.picks.settle(&self.cache, thread));
                let (changed, gone) = self.told.borrow().changes(server_id, self.thread_views(server_id, listed()));
                // Threads deleted while the client was away are no longer followed.
                let known: HashSet<String> = server.threads.keys().cloned().collect();
                self.open.retain(|thread_id, open| open.server_id != server_id || known.contains(thread_id));
                self.followed
                    .retain(|thread_id, followed| followed.server_id != server_id || known.contains(thread_id));
                // What it reported before it went may be behind what it took meanwhile.
                self.relay.marks.remove(server_id);
                if self.relay.running {
                    self.relay.reconnected.insert(server_id.to_string());
                }
                self.emit_servers();
                self.emit(Event::ThreadsChanged { server_id: server_id.to_string(), threads: changed, gone });
                self.emit_bots(server_id);
                self.emit_groups(server_id);
                self.emit_projects(server_id, projects);
                for thread_id in known {
                    self.refollow(server_id, &thread_id);
                    self.refresh_agents(&thread_id);
                    self.refresh_places(&thread_id);
                }
                self.read_limits(server_id);
                self.schedule_relay(RELAY_SOON);
                self.backup.failed.remove(server_id);
                self.give_backup(server_id);
                self.keep_all_servers();
                self.keep_server_map();
                self.keep_preferences();
                self.tell_of_release();
            }
            Message::Server { server: info } => {
                self.cache.set_server_info(server_id, &info);
                let Some(server) = self.server_mut(server_id) else { return };
                let backup_changed = server.info.as_ref().map(|before| &before.backup) != Some(&info.backup);
                let before = server.info.as_ref();
                let handed = before
                    .iter()
                    .flat_map(|before| &before.queued_updates)
                    .filter(|kept| !info.queued_updates.iter().any(|now| now.server == kept.server))
                    .map(|kept| kept.server.clone());
                let said_back = info
                    .servers_back
                    .iter()
                    .filter(|(key, at)| {
                        before.and_then(|before| before.servers_back.get(*key)).is_none_or(|was| was < at)
                    })
                    .map(|(key, _)| key.clone());
                let back: HashSet<String> = handed.chain(said_back).collect();
                server.info = Some(info);
                // A server that is back is dialed now, not when its link's wait ends.
                for back in back {
                    let other = self.servers.iter().find(|other| other.device.public_key == back);
                    if let Some(link) = other.and_then(|other| other.link.as_ref()) {
                        link.dial_now();
                    }
                }
                self.reprogram(server_id, false);
                self.emit_servers();
                self.give_backup(server_id);
                if backup_changed {
                    self.schedule_relay(RELAY_SOON);
                }
                self.keep_all_servers();
                self.keep_server_map();
                self.keep_preferences();
                self.tell_of_release();
            }
            Message::Projects { projects } => {
                self.cache.set_projects(server_id, &projects);
                self.emit_projects(server_id, projects);
            }
            Message::ThreadUpsert { thread } => {
                self.cache.upsert_thread(server_id, &thread);
                self.picks.settle(&self.cache, &thread);
                let Some(server) = self.server_mut(server_id) else { return };
                let thread_id = thread.id.clone();
                let pull_request = thread.pull_request.clone();
                let parent = thread.parent.as_ref().map(|parent| parent.thread_id.clone());
                let before = server.threads.insert(thread_id.clone(), thread.clone());
                let view = self.thread_view(server_id, &thread);
                self.emit(Event::ThreadUpsert { thread: Box::new(view) });
                self.refresh_places(&thread_id);
                self.emit_ancestors(server_id, parent.as_deref());
                if let Some(parent) = &parent {
                    self.refresh_agents(parent);
                }
                if before.and_then(|before| before.pull_request) != pull_request {
                    let projects = self.cache.projects(server_id);
                    self.emit_projects(server_id, projects);
                }
                self.refollow(server_id, &thread_id);
                self.answer_forks();
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            Message::ThreadDeleted { thread_id } => {
                self.deleting.remove(&thread_id);
                self.picks.forget(&self.cache, &thread_id);
                self.media.remove(&self.cache.remove_thread(&thread_id));
                self.open.remove(&thread_id);
                self.followed.remove(&thread_id);
                let removed = self.server_mut(server_id).and_then(|server| server.threads.remove(&thread_id));
                self.emit(Event::ThreadDeleted { thread_id: thread_id.clone() });
                self.emit_forks_of(server_id, &thread_id);
                let parent = removed.and_then(|thread| thread.parent).map(|parent| parent.thread_id);
                self.emit_ancestors(server_id, parent.as_deref());
                if let Some(parent) = &parent {
                    self.refresh_agents(parent);
                }
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            Message::BotUpsert { bot } => {
                self.bot_changed(server_id, bot);
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            Message::BotDeleted { bot_id } => {
                self.bot_deleted(server_id, &bot_id);
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            Message::GroupUpsert { group } => {
                self.group_changed(server_id, group);
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            Message::GroupDeleted { group_id } => {
                self.group_deleted(server_id, &group_id);
                self.schedule_relay(RELAY_AFTER_CHANGE);
            }
            other => tracing::debug!("unexpected message on the thread list: {other:?}"),
        }
    }

    /// Reads what the server's agents' accounts have used, unless that is recent, so that the usage
    /// view opens with it current.
    fn read_limits(&self, server_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let (Some(link), Some(info)) = (server.link.clone(), server.info.as_ref()) else { return };
        if server.status.state != State::Connected
            || info.protocol < LIMITS_PROTOCOL
            || self.kept_limits(server_id).is_some_and(|(fresh, _)| fresh)
        {
            return;
        }
        let (inputs, server_id) = (self.inputs.clone(), server_id.to_string());
        tokio::spawn(async move {
            let Ok(Message::Limits { agents, age_secs }) = link.request(&Request::Limits).await else {
                return;
            };
            let _ = inputs.send(keep_limits(&server_id, &agents, age_secs));
        });
    }

    fn limits_kept(&mut self, server_id: &str) {
        let Some((at, limits)) = self.limits_read(server_id) else { return };
        let Some(server) = self.servers.iter_mut().find(|server| server.device.public_key == server_id) else { return };
        if server.limits == limits && server.limits_read_at == Some(at) {
            return;
        }
        server.limits = limits;
        server.limits_read_at = Some(at);
        self.emit_servers();
    }

    /// What the server last said of its agents' accounts, and whether it is recent.
    fn kept_limits(&self, server_id: &str) -> Option<(bool, Vec<AgentLimits>)> {
        let (at, agents) = self.limits_read(server_id)?;
        Some((now() - at < LIMITS_STALE.as_secs_f64(), agents))
    }

    /// What the server last said of its agents' accounts, and when.
    fn limits_read(&self, server_id: &str) -> Option<(f64, Vec<AgentLimits>)> {
        self.cache.kept(&format!("limits:{server_id}"))
    }

    /// Whether active threads no one looks at are kept current, which costs a stream each: not on
    /// a network that costs by the byte, nor in the background.
    fn follows_unseen(&self) -> bool {
        !self.relay.metered && !self.away.in_background()
    }

    /// Follows or stops following every thread no one looks at, as `follows_unseen` says.
    fn refollow_all(&mut self) {
        let mut threads: Vec<(String, String)> = self
            .servers
            .iter()
            .flat_map(|server| server.threads.keys().map(|id| (server.device.public_key.clone(), id.clone())))
            .collect();
        threads.extend(self.followed.iter().map(|(id, followed)| (followed.server_id.clone(), id.clone())));
        for (server_id, thread_id) in threads {
            self.refollow(&server_id, &thread_id);
        }
    }

    /// Follows an active thread that isn't open, until its agent is done.
    fn refollow(&mut self, server_id: &str, thread_id: &str) {
        if self.open.contains_key(thread_id) {
            return;
        }
        let Ok(link) = self.link(server_id) else { return };
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let listed = server.and_then(|server| server.threads.get(thread_id)).is_some_and(follow::is_active);
        let follows = self.follows_unseen();
        let active = listed && follows;
        match self.followed.get_mut(thread_id) {
            Some(followed) if !follows => {
                followed.save(&self.cache, thread_id);
                self.followed.remove(thread_id);
                link.close(thread_id);
            }
            None if active => {
                let since = self.cache.synced_rev(thread_id);
                let followed = Followed::new(server_id.to_string(), since, false, true);
                self.followed.insert(thread_id.to_string(), followed);
                link.open(thread_id.to_string(), since);
            }
            Some(followed) if !active && followed.is_done() => {
                followed.save(&self.cache, thread_id);
                self.followed.remove(thread_id);
                link.close(thread_id);
            }
            _ => {}
        }
    }

    fn followed_message(&mut self, thread_id: &str, message: Message) {
        let Some(followed) = self.followed.get_mut(thread_id) else { return };
        if !followed.take(&self.cache, thread_id, message) {
            self.followed.remove(thread_id);
            return;
        }
        let server_id = followed.server_id.clone();
        self.refollow(&server_id, thread_id);
    }

    /// Whether the server counts what agents sent with `send_to_user` among a thread's media.
    fn counts_sent_media(&self, server_id: &str) -> bool {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let info = server.and_then(|server| server.info.as_ref());
        info.is_some_and(|info| info.protocol >= motile_protocol::SENT_MEDIA_PROTOCOL)
    }

    fn thread_message(&mut self, thread_id: &str, message: Message) {
        let counts_sent = self.open.get(thread_id).is_some_and(|open| self.counts_sent_media(&open.server_id));
        let Some(open) = self.open.get_mut(thread_id) else { return };
        match message {
            Message::Opened { reset, activity, start } => {
                open.live = false;
                open.copy_from = (reset || open.rev == 0).then(|| start.unwrap_or(0));
                let mut cleared = Vec::new();
                if reset {
                    cleared = open.programs.clear();
                    open.transcript.clear();
                    open.agents.clear();
                    if let Some((_, transcript)) = &mut open.agent {
                        transcript.clear();
                    }
                    open.earlier = false;
                    open.unloaded.clear();
                    open.rev = 0;
                    open.unrendered.clear();
                    open.unsaved.clear();
                }
                self.cache.set_activity(thread_id, &activity);
                let (queued, event) = activity_changed(thread_id, &mut open.transcript, activity, false);
                self.carry_out(thread_id, cleared);
                if reset {
                    self.cache.clear_items(thread_id);
                    if let Some(open) = self.open.get_mut(thread_id) {
                        open.held = Held::default();
                    }
                    self.emit_rows(thread_id, true, Splice { start: 0, remove: 0, rows: Vec::new() });
                    self.emit_agent_rows(thread_id, true, Splice { start: 0, remove: 0, rows: Vec::new() });
                    self.emit(Event::Agents { thread_id: thread_id.to_string(), agents: Vec::new() });
                    if let Some(open) = self.open.get_mut(thread_id) {
                        open.media.lists().for_each(MediaList::start_over);
                    }
                }
                if let Some(queued) = queued {
                    self.emit_rows(thread_id, false, queued);
                }
                self.emit(Event::Live { thread_id: thread_id.to_string(), live: false });
                self.emit(event);
            }
            Message::Items { items } => {
                let live = open.live;
                if live {
                    open.rev = items.iter().map(|item| item.rev).fold(open.rev, u64::max);
                }
                let cwd = open.transcript.cwd();
                let highlights_changed = open
                    .highlights
                    .as_mut()
                    .is_some_and(|highlights| highlights.take_items(&items, open.transcript.cwd()));
                let mut media_changed = false;
                for list in open.media.lists() {
                    media_changed |= list.take_items(&items, cwd, counts_sent);
                }
                let items: Vec<Item> = items
                    .into_iter()
                    .filter(|item| cache::copies(open.copy_from, &open.held, item.seq) || cache::starts_agent(item))
                    .map(|item| {
                        let agent = open.agent.as_ref().and_then(|(_, transcript)| transcript.item(&item.id));
                        let shown = open.transcript.item(&item.id).or(agent);
                        let followed = open.watched.follows(&item.id);
                        keep_whole(item, shown, followed)
                    })
                    .collect();
                let mut splices = Vec::new();
                let mut agent_splices = Vec::new();
                let mut agents_changed = false;
                let mut own = Vec::new();
                for item in &items {
                    open.rev = if live { open.rev.max(item.rev) } else { open.rev };
                    open.unrendered.remove(&item.id);
                    open.unsaved.remove(&item.id);
                    if let Some(agent) = agents::view(item, &open.threads) {
                        agents_changed = true;
                        note_agent(&mut open.agents, item);
                        if let Some((_, transcript)) = open.agent.as_mut().filter(|(id, _)| id == &item.id) {
                            agent_splices.extend(transcript.set_settled(agent.status != ToolStatus::Running));
                            let workflow = agents::workflow_items(item);
                            agent_splices
                                .extend(workflow.into_iter().filter_map(|child| transcript.upsert(child, false)));
                        }
                    }
                    // A call that started an agent outside the copy only goes to the agents and the cache.
                    if !cache::copies(open.copy_from, &open.held, item.seq) {
                        continue;
                    }
                    // What an agent did only goes to the cache, unless that agent is being shown.
                    if let Some(parent) = &item.parent {
                        let shown = open.agent.as_mut().filter(|(id, _)| id == parent);
                        agent_splices.extend(shown.and_then(|(_, transcript)| transcript.upsert(item.clone(), false)));
                        continue;
                    }
                    // An item before the loaded turns, or in a stretch a jump went past, only goes to the cache.
                    let loaded = !open.earlier || open.transcript.first_seq().is_none_or(|first| item.seq >= first);
                    if !loaded || open.unloaded.iter().any(|range| range.contains(&item.seq)) {
                        continue;
                    }
                    own.push(item.clone());
                }
                splices.extend(open.transcript.upsert_all(own, live));
                if agents_changed {
                    splices.extend(open.transcript.set_agents(&open.agents, &open.threads));
                }
                let synced = live.then_some(open.rev);
                let mut to_save: Vec<&Item> = items.iter().collect();
                // The revision being recorded covers streamed text that hasn't been saved yet.
                let unsaved: Vec<Item> = match live {
                    true => open.unsaved.drain().filter_map(|id| open.transcript.item(&id).cloned()).collect(),
                    false => Vec::new(),
                };
                to_save.extend(&unsaved);
                self.cache.save_items(thread_id, &to_save, synced);
                open.saved_at = Instant::now();
                let restored: Vec<Out> = items.iter().flat_map(|item| open.programs.saved(item)).collect();
                self.carry_out(thread_id, restored);
                for splice in merge(splices) {
                    self.emit_rows(thread_id, false, splice);
                }
                for splice in merge(agent_splices) {
                    self.emit_agent_rows(thread_id, false, splice);
                }
                if agents_changed {
                    self.agents_changed(thread_id);
                }
                if media_changed {
                    self.load_media(thread_id);
                }
                if highlights_changed {
                    self.emit_highlights(thread_id, None);
                    self.load_highlights(thread_id);
                }
            }
            Message::Synced { rev } => {
                open.live = true;
                open.rev = rev;
                self.cache.save_items(thread_id, &[], Some(rev));
                let copy_from = open.copy_from.take();
                if copy_from.is_some() {
                    open.media.lists().for_each(MediaList::outdate);
                }
                if let Some(from) = copy_from {
                    self.cache.start_copy(thread_id, from);
                    open.held = self.cache.held(thread_id);
                    open.earlier |= from > 0;
                    let dropped = open.transcript.drop_before(from);
                    let gapped = regap(open);
                    for splice in dropped.into_iter().chain(gapped) {
                        self.emit_rows(thread_id, false, splice);
                    }
                    self.emit_rows(thread_id, false, Splice { start: 0, remove: 0, rows: Vec::new() });
                }
                self.emit(Event::Live { thread_id: thread_id.to_string(), live: true });
                self.load_media(thread_id);
                if let Some(highlights) = self.open.get_mut(thread_id).and_then(|open| open.highlights.as_mut()) {
                    highlights.outdate();
                }
                self.load_highlights(thread_id);
                let reveal =
                    self.open.get_mut(thread_id).and_then(|open| open.reveal_page.take().and(open.reveal.take()));
                if let Some((item_id, pointed)) = reveal {
                    self.reveal_again(thread_id, &item_id, pointed);
                }
                self.fetch_again_copied(thread_id);
            }
            Message::TextDone { id, rev, .. } => {
                if !open.transcript.append_text(&id, "", rev) {
                    return;
                }
                open.rev = rev;
                open.unsaved.insert(id);
            }
            Message::TextDelta { id, text, rev } => {
                if !open.transcript.append_text(&id, &text, rev) {
                    return;
                }
                open.rev = rev;
                open.unrendered.insert(id.clone());
                open.unsaved.insert(id);
                self.schedule_render();
            }
            Message::Activity { activity } => {
                if !activity.running {
                    let unrendered: Vec<String> = open.unrendered.drain().collect();
                    let streamed: Vec<Splice> =
                        unrendered.iter().filter_map(|id| open.transcript.refresh(id)).collect();
                    for splice in streamed {
                        self.emit_rows(thread_id, false, splice);
                    }
                }
                let Some(open) = self.open.get_mut(thread_id) else { return };
                let settled = if activity.running { None } else { open.transcript.end_streaming() };
                self.cache.set_activity(thread_id, &activity);
                let (queued, event) = activity_changed(thread_id, &mut open.transcript, activity, false);
                if let Some(settled) = settled {
                    self.emit_rows(thread_id, false, settled);
                }
                if let Some(queued) = queued {
                    self.emit_rows(thread_id, false, queued);
                }
                self.emit(event);
            }
            Message::Error { message } => {
                let left = open.left.is_some();
                self.open.remove(thread_id);
                if left {
                    return;
                }
                self.emit(Event::ThreadError { thread_id: thread_id.to_string(), message });
            }
            other => tracing::debug!("unexpected message on a thread: {other:?}"),
        }
    }

    fn emit_rows(&mut self, thread_id: &str, reset: bool, splice: Splice) {
        let earlier = self.open.get(thread_id).is_some_and(|open| open.earlier);
        self.emit_rows_telling(thread_id, reset, splice, earlier);
    }

    /// Sends the rows. `earlier` tells the client whether to ask for the turns before them.
    fn emit_rows_telling(&mut self, thread_id: &str, reset: bool, mut splice: Splice, earlier: bool) {
        if self.is_left(thread_id) {
            return;
        }
        self.dress(thread_id, &mut splice.rows);
        if self.open.get(thread_id).is_some_and(|open| splice.rows.iter().any(|row| open.in_view.contains(&row.id))) {
            self.read_ahead(thread_id);
        }
        let finds = self.open.get_mut(thread_id).is_some_and(|open| {
            let Some(find) = open.find.as_mut() else { return false };
            for row in &splice.rows {
                let Some(seq) = open.transcript.item(&row.item).map(|item| item.seq) else { continue };
                find.update(seq, row);
            }
            true
        });
        let place = self.opening_place(thread_id).filter(|_| reset);
        let time_after = self.open.get(thread_id).and_then(|open| open.transcript.time_after());
        let loading = reset && splice.rows.is_empty() && self.awaits_items(thread_id);
        self.emit(Event::Rows {
            thread_id: thread_id.to_string(),
            reset,
            start: splice.start,
            remove: splice.remove,
            at: place.and_then(|place| place.among(&splice.rows)),
            rows: splice.rows,
            earlier,
            time_after,
            loading,
        });
        if finds {
            self.emit_found(thread_id);
        }
    }

    /// The thread's server can be reached and has yet to send items this device doesn't have.
    fn awaits_items(&self, thread_id: &str) -> bool {
        let Some(open) = self.open.get(thread_id).filter(|open| !open.live) else { return false };
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == open.server_id) else {
            return false;
        };
        let behind = server.threads.get(thread_id).is_some_and(|thread| open.rev < thread.rev);
        behind && server.link.is_some() && !server.out_of_reach
    }

    /// Reads the text files the replies on screen name, so that their chips open them at once.
    fn read_ahead(&self, thread_id: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == open.server_id) else {
            return;
        };
        let (Some(thread), Some(link)) = (server.threads.get(thread_id), server.link.clone()) else { return };
        let mut keys: Vec<read_ahead::Key> = Vec::new();
        // A thought is seldom opened, so its files don't take the place of a reply's.
        let shown = open
            .transcript
            .rows()
            .iter()
            .rev()
            .filter(|row| open.in_view.contains(&row.id) && !matches!(row.kind, RowKind::Thinking { .. }));
        let named = shown.filter_map(|row| open.transcript.item(&row.item)).flat_map(|item| &item.files);
        for file in named.filter(|file| FileKind::shown(&file.path).is_none()) {
            if keys.len() == read_ahead::MAX_FILES || keys.iter().any(|key| key.path == file.path) {
                continue;
            }
            keys.push(read_ahead::Key {
                server_id: open.server_id.clone(),
                project_id: thread.project_id.clone(),
                thread_id: Some(thread_id.to_string()),
                path: file.path.clone(),
            });
        }
        let asked = Instant::now();
        let Ok(mut read_ahead) = self.read_ahead.lock() else { return };
        for key in read_ahead.want(thread_id, keys, |thread| self.open.contains_key(thread), asked) {
            let (link, kept) = (link.clone(), self.read_ahead.clone());
            let shown = shown_file(&self.config.data_dir.join(SHOWN_FILES), &key.server_id, &key.path, None);
            tokio::spawn(async move {
                let request = Request::ReadFile {
                    project_id: key.project_id.clone(),
                    thread_id: key.thread_id.clone(),
                    path: key.path.clone(),
                    blob: None,
                };
                let read = match link.file(&request, &shown, read_ahead::MAX_BYTES).await {
                    Ok((FileKind::Text, size, bytes)) => {
                        let path = key.path.clone();
                        tokio::task::spawn_blocking(move || read_text(&path, size, &bytes)).await.ok()
                    }
                    _ => None,
                };
                if let Ok(mut kept) = kept.lock() {
                    kept.keep(&key, read, asked);
                }
            });
        }
    }

    /// Has the newest `count` images and videos of the thread loaded for its Media tab.
    fn list_media(&mut self, thread_id: &str, count: usize, again: bool) -> Result<Value, String> {
        let next = self.next_media_list();
        let open = self.open.get_mut(thread_id).ok_or("That thread isn't open.")?;
        let list = open.media.tab.get_or_insert_with(|| {
            let list = MediaList::newest(next, count);
            match self.cache.newest_media(thread_id, count) {
                Some(kept) => list.restore(kept),
                None => list,
            }
        });
        list.want_newest(count);
        if again {
            list.forget_sent();
        }
        self.load_media(thread_id);
        Ok(json!({}))
    }

    /// Has the thread's latest `count` highlights loaded for its Highlights tab, those this device kept first.
    fn list_highlights(&mut self, thread_id: &str, count: usize) -> Result<Value, String> {
        let open = self.open.get_mut(thread_id).ok_or("That thread isn't open.")?;
        let kept = || Highlights::kept(self.cache.highlights(thread_id), open.transcript.cwd());
        open.highlights.get_or_insert_with(kept).want(count);
        self.emit_highlights(thread_id, None);
        self.load_highlights(thread_id);
        Ok(json!({}))
    }

    /// Goes on loading the thread's highlights, once its tab wants them.
    fn load_highlights(&mut self, thread_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let server_id = open.server_id.clone();
        let Some(HighlightsAsk { before, count }) = open.highlights.as_mut().and_then(Highlights::next_ask) else {
            return;
        };
        let link = self.highlights_link(&server_id);
        let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
        tokio::spawn(async move {
            let request = Request::ThreadHighlights { thread_id: thread_id.clone(), before, count };
            let ask = async {
                match link?.request(&request).await {
                    Ok(Message::ThreadHighlights { items, total, end, rev }) => {
                        Ok(highlights::Answer { items, total: total as usize, end, rev })
                    }
                    Ok(other) => Err(unexpected(&other)),
                    Err(error) => Err(error_text(error)),
                }
            };
            let result = ask.await;
            let _ = inputs.send(Input::ThreadHighlightsFetched { thread_id, result });
        });
    }

    fn highlights_fetched(&mut self, thread_id: &str, result: Result<highlights::Answer, String>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let Some(highlights) = open.highlights.as_mut() else { return };
        match result {
            Ok(answer) => {
                highlights.take(answer, open.transcript.cwd());
                self.emit_highlights(thread_id, None);
                self.load_highlights(thread_id);
            }
            Err(error) => {
                highlights.failed();
                self.emit_highlights(thread_id, Some(error));
            }
        }
    }

    fn emit_highlights(&self, thread_id: &str, error: Option<String>) {
        let Some(highlights) = self.open.get(thread_id).and_then(|open| open.highlights.as_ref()) else { return };
        if let Some(kept) = highlights.to_keep() {
            self.cache.keep_highlights(thread_id, &kept);
        }
        self.emit(Event::ThreadHighlights {
            thread_id: thread_id.to_string(),
            highlights: highlights.views(),
            total: highlights.total(),
            loaded: highlights.loaded(),
            error,
        });
    }

    /// The link to a server that keeps highlights.
    fn highlights_link(&self, server_id: &str) -> Result<Arc<Link>, String> {
        let link = self.link(server_id)?;
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let old =
            server.and_then(|server| server.info.as_ref()).is_some_and(|info| info.protocol < HIGHLIGHTS_PROTOCOL);
        if old {
            return Err("Update your server to highlight.".into());
        }
        Ok(link)
    }

    /// Adds or removes a highlight. The server sends its item back, which changes the list.
    fn change_highlights(&self, id: u64, thread_id: &str, request: Request) {
        let Some(open) = self.open.get(thread_id) else {
            return self.reply(id, Err("That thread isn't open.".into()));
        };
        let link = match self.highlights_link(&open.server_id) {
            Ok(link) => link,
            Err(error) => return self.reply(id, Err(error)),
        };
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let result = match link.request(&request).await {
                Ok(Message::Ok) => Ok(json!({})),
                Ok(other) => Err(unexpected(&other)),
                Err(error) => Err(error_text(error)),
            };
            reply(&sink, id, result);
        });
    }

    /// What the server is asked to highlight `text` in the row, unless it is highlighted already.
    fn highlighting(
        &self,
        thread_id: &str,
        item_id: String,
        row_id: &str,
        text: &str,
        start: u32,
    ) -> Result<Option<Request>, String> {
        let open = self.open.get(thread_id).ok_or("That thread isn't open.")?;
        let item = open.transcript.item(&item_id).ok_or("That message isn't shown anymore.")?;
        let rows = crate::render::rows::rendered(item, open.transcript.cwd());
        let row = rows.iter().position(|row| row.id == row_id).ok_or("That message isn't shown anymore.")?;
        let message = crate::render::rows::message(item, &rows);
        let added = highlights::added(&message, &item.highlights, row, start, text)?;
        Ok(added.map(|highlights::Added { place, replaces }| Request::AddHighlight {
            thread_id: thread_id.to_string(),
            item_id,
            highlight_id: uuid::Uuid::new_v4().to_string(),
            start: place.start,
            end: place.end,
            replaces,
        }))
    }

    /// The link that answers a highlight's words.
    fn highlight_link(&self, thread_id: &str, item_id: &str, id: &str) -> Result<String, String> {
        let open = self.open.get(thread_id).ok_or("That thread isn't open.")?;
        let found = open.highlights.as_ref().and_then(|highlights| highlights.find(item_id, id));
        let (_, words) = found.ok_or("That highlight was removed.")?;
        let link = quotes::link(quotes::Kind::Quote, &open.server_id, thread_id, item_id, words);
        link.ok_or_else(|| "Nothing to answer.".into())
    }

    /// Has the images and videos around the one the viewer shows loaded.
    fn view_media(&mut self, thread_id: &str, item: String, media: String, again: bool) -> Result<Value, String> {
        let next = self.next_media_list();
        let open = self.open.get_mut(thread_id).ok_or("That thread isn't open.")?;
        if !open.media.viewer.as_mut().is_some_and(|list| list.want_around(&item, &media)) {
            let kept = self.cache.media_around(thread_id, &item, AROUND);
            let list = MediaList::around(next, item, media);
            open.media.viewer = Some(match kept {
                Some(kept) => list.restore(kept),
                None => list,
            });
        }
        if let Some(list) = open.media.viewer.as_mut().filter(|_| again) {
            list.forget_sent();
        }
        self.load_media(thread_id);
        Ok(json!({}))
    }

    fn next_media_list(&mut self) -> u64 {
        self.media_lists += 1;
        self.media_lists
    }

    /// Goes on loading what the thread's lists of images and videos want, and tells the client what
    /// changed of them.
    fn load_media(&mut self, thread_id: &str) {
        for listed in [Listed::Tab, Listed::Viewer] {
            self.take_kept_media(thread_id, listed);
            let Some(open) = self.open.get_mut(thread_id) else { return };
            let Some(list) = open.media.list(listed) else { continue };
            if let Some(unkept) = list.unkept().filter(|_| listed == Listed::Tab) {
                self.cache.keep_media(thread_id, &unkept);
            }
            let (id, ask, change) = (list.id, list.next_ask(), list.change());
            let (server_id, cwd) = (open.server_id.clone(), open.transcript.cwd().to_string());
            if let Some(change) = change {
                self.emit(Event::ThreadMedia { thread_id: thread_id.to_string(), list: listed, change });
            }
            let Some(ask) = ask else { continue };
            let link = self.link(&server_id);
            let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
            tokio::spawn(async move {
                let result = match link {
                    Ok(link) => fetch_media(&link, &thread_id, ask, cwd).await,
                    Err(error) => Err(error),
                };
                let _ = inputs.send(Input::ThreadMediaFetched { thread_id, listed, list: id, result });
            });
        }
    }

    /// Has the tab's list go on with what this device kept, before the server is asked.
    fn take_kept_media(&mut self, thread_id: &str, listed: Listed) {
        let Some(list) = self.open.get_mut(thread_id).and_then(|open| open.media.list(listed).as_mut()) else { return };
        if let Some((count, before)) = list.lacks_older() {
            list.take_kept(self.cache.media_before(thread_id, before, count));
        }
    }

    /// Takes a page the server sent. One that didn't come is asked for again after a while, and when
    /// the thread is back in sync. Until any came, the list is of the items this device has.
    fn media_fetched(&mut self, thread_id: &str, listed: Listed, id: u64, result: Result<Answer, String>) {
        let local = if result.is_err() { self.local_media(thread_id) } else { Vec::new() };
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let cwd = open.transcript.cwd().to_string();
        let Some(list) = open.media.list(listed).as_mut().filter(|list| list.id == id) else { return };
        match result {
            Ok(answer) => {
                list.take(answer);
                self.load_media(thread_id);
            }
            Err(error) => {
                tracing::debug!(thread_id, "couldn't fetch the thread's media: {error}");
                list.failed();
                list.take_local(local.iter().map(|item| Showing::of(item, &cwd)).collect());
                let change = list.change();
                let retrying = std::mem::replace(&mut open.media.retrying, true);
                if let Some(change) = change {
                    self.emit(Event::ThreadMedia { thread_id: thread_id.to_string(), list: listed, change });
                }
                if retrying {
                    return;
                }
                let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
                tokio::spawn(async move {
                    tokio::time::sleep(MEDIA_RETRY).await;
                    let _ = inputs.send(Input::ThreadMediaRetry { thread_id });
                });
            }
        }
    }

    /// The thread's items with files that this device has.
    fn local_media(&self, thread_id: &str) -> Vec<Item> {
        let Some(open) = self.open.get(thread_id) else { return Vec::new() };
        let mut items = self.cache.items_with_media(thread_id);
        for item in open.transcript.items().iter().filter(|item| !item.media.is_empty()) {
            match items.iter().position(|cached| cached.id == item.id) {
                Some(index) => items[index] = item.clone(),
                None => items.push(item.clone()),
            }
        }
        items
    }

    fn hide_changes(&mut self, hidden: bool) {
        self.changes_hidden = hidden;
        let thread_ids: Vec<String> = self.open.keys().cloned().collect();
        for thread_id in thread_ids {
            let Some(open) = self.open.get_mut(&thread_id) else { continue };
            open.find = None;
            let splice = open.transcript.hide_changes(hidden);
            let of_agent = open.agent.as_mut().and_then(|(_, transcript)| transcript.hide_changes(hidden));
            if let Some(splice) = splice {
                self.emit_rows(&thread_id, false, splice);
            }
            if let Some(splice) = of_agent {
                self.emit_agent_rows(&thread_id, false, splice);
            }
        }
    }

    /// Finds `query` in the thread, reading its rows from the cache the first time.
    fn find(&mut self, thread_id: &str, query: &str, from: Option<FindFrom>, item_id: Option<String>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let place = from.and_then(|from| {
            let row = open.transcript.rows().iter().find(|row| row.id == from.row_id)?;
            Some((open.transcript.item(&row.item)?.seq, find::block(&row.id), from.offset))
        });
        let find = match open.find.as_mut() {
            Some(find) => find,
            None => {
                let (cached, loaded) = (self.cache.thread_items(thread_id), open.transcript.items().to_vec());
                let (inputs, thread_id, cwd) =
                    (self.inputs.clone(), thread_id.to_string(), open.transcript.cwd().to_string());
                let changes_hidden = open.transcript.changes_hidden();
                tokio::task::spawn_blocking(move || {
                    let items = loaded_over_cached(cached, loaded);
                    let entries = find::index(&items, &cwd, changes_hidden);
                    let _ = inputs.send(Input::FindIndexed { thread_id, entries });
                });
                open.find.insert(Find::default())
            }
        };
        find.from = place;
        find.item = item_id.clone();
        let moved = find.search(query, place, item_id.as_deref());
        self.ask_find(thread_id);
        self.emit_found(thread_id);
        self.reveal_searched(thread_id, moved);
    }

    /// Asks the server for the messages with the search's words in them, once it has stayed as it
    /// is for a moment, unless this device holds the whole thread.
    fn ask_find(&mut self, thread_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let Some(find) = open.find.as_mut() else { return };
        let query = find.query().trim().to_string();
        if find.asked.as_deref() == Some(query.as_str()) {
            return;
        }
        if let Some(finding) = open.finding.take() {
            finding.abort();
        }
        (find.asked, find.waiting) = (None, false);
        let whole = open.held.range_of(0).is_some_and(|held| held.end == u64::MAX);
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let finds = server.and_then(|server| server.info.as_ref()).is_some_and(|info| info.protocol >= FIND_PROTOCOL);
        let Some(link) = server.and_then(|server| server.link.clone()).filter(|_| finds && !whole && !query.is_empty())
        else {
            return;
        };
        (find.asked, find.waiting) = (Some(query.clone()), true);
        let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
        let (cwd, changes_hidden) = (open.transcript.cwd().to_string(), open.transcript.changes_hidden());
        let finding = tokio::spawn(async move {
            tokio::time::sleep(SEARCH_DELAY).await;
            let request = Request::FindInThread { thread_id: thread_id.clone(), query: query.clone() };
            let items = match link.request(&request).await {
                Ok(Message::FoundInThread { items, .. }) => items,
                _ => Vec::new(),
            };
            let rows = tokio::task::spawn_blocking(move || find::index(&items, &cwd, changes_hidden));
            let entries = rows.await.unwrap_or_default();
            let _ = inputs.send(Input::FoundInThread { thread_id, query, entries });
        });
        open.finding = Some(finding.abort_handle());
    }

    /// Searches the messages the server found the search's words in as well.
    fn found_in_thread(&mut self, thread_id: &str, query: &str, entries: Vec<find::Entry>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let Some(find) = open.find.as_mut().filter(|find| find.waiting && find.asked.as_deref() == Some(query)) else {
            return;
        };
        open.finding = None;
        find.waiting = false;
        find.add(entries);
        let (query, from, item) = (find.query().to_string(), find.from, find.item.clone());
        let moved = find.search(&query, from, item.as_deref());
        self.emit_found(thread_id);
        self.reveal_searched(thread_id, moved);
    }

    /// Brings the current match into sight when it moved, or the message the sidebar's search
    /// found once the thread is searched and that has no match of its own.
    fn reveal_searched(&mut self, thread_id: &str, moved: bool) {
        let Some(find) = self.open.get(thread_id).and_then(|open| open.find.as_ref()) else { return };
        let item = find.item.clone().filter(|_| find.ready && find.current_index().is_none());
        if let Some(item) = item {
            self.reveal_item(thread_id, &item, None, None);
        } else if moved {
            self.reveal_found(thread_id);
        }
    }

    fn find_indexed(&mut self, thread_id: &str, entries: Vec<find::Entry>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let Some(find) = open.find.as_mut() else { return };
        find.set_entries(entries);
        for row in open.transcript.rows() {
            let Some(seq) = open.transcript.item(&row.item).map(|item| item.seq) else { continue };
            find.update(seq, row);
        }
        let (query, from, item) = (find.query().to_string(), find.from, find.item.clone());
        let moved = find.search(&query, from, item.as_deref());
        self.emit_found(thread_id);
        self.reveal_searched(thread_id, moved);
    }

    fn emit_found(&mut self, thread_id: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        let Some(find) = open.find.as_ref() else { return };
        let event = Event::Found {
            thread_id: thread_id.to_string(),
            query: find.query().to_string(),
            count: find.count(),
            current: find.current_index(),
            rows: find.found_rows(open.transcript.rows()),
            ready: find.ready && !find.waiting && !matches!(open.reveal, Some((_, Some(Pointed::Found)))),
        };
        self.emit(event);
    }

    /// Brings the current match into sight: its turn loaded, its fold open. The client hears of
    /// the reveal first, so that it holds its rows while they come.
    fn reveal_found(&mut self, thread_id: &str) {
        let hit = self.open.get(thread_id).and_then(|open| open.find.as_ref()?.current());
        let Some(hit) = hit else { return };
        self.emit(Event::Reveal {
            thread_id: thread_id.to_string(),
            row_id: hit.row_id.clone(),
            range: Some([hit.start, hit.len]),
            lit: None,
            media: None,
        });
        self.emit_rows_after_reveal(thread_id);
        self.show_row(thread_id, &hit.item_id, hit.seq, &hit.row_id, Some(Pointed::Found));
    }

    /// Brings the row into sight, or without one the item's first, told before its rows come, and
    /// lights the image or the video `media` in it. An item the cache doesn't have comes from the
    /// server with the turns around it.
    fn reveal_item(&mut self, thread_id: &str, item_id: &str, row_id: Option<String>, media: Option<String>) {
        let Some(open) = self.open.get(thread_id) else { return };
        let cached = || self.cache.item(thread_id, item_id).filter(|item| open.held.contains(item.seq));
        let item = open.transcript.item(item_id).cloned().or_else(cached);
        let Some(item) = item else {
            let shown = row_id.map(|row_id| Pointed::Shown { row_id, media });
            return self.fetch_around(thread_id, item_id, shown);
        };
        if row_id.is_none() && self.find_in_searched(thread_id, &item) {
            return;
        }
        let Some(open) = self.open.get(thread_id) else { return };
        let row_id = row_id
            .or_else(|| crate::render::rows::rendered(&item, open.transcript.cwd()).first().map(|row| row.id.clone()));
        let Some(row_id) = row_id else { return };
        let lit = media.is_some().then_some(Lit::Media);
        self.emit(Event::Reveal { thread_id: thread_id.to_string(), row_id: row_id.clone(), range: None, lit, media });
        self.emit_rows_after_reveal(thread_id);
        self.show_row(thread_id, &item.id, item.seq, &row_id, None);
    }

    /// The message a search opened the thread at, once it came from the server after the thread
    /// was searched: its matches are searched now, and its first is brought into sight as the
    /// current one. False when the search has none there.
    fn find_in_searched(&mut self, thread_id: &str, item: &Item) -> bool {
        let Some(open) = self.open.get_mut(thread_id) else { return false };
        let (cwd, changes_hidden) = (open.transcript.cwd().to_string(), open.transcript.changes_hidden());
        let Some(find) = open.find.as_mut().filter(|find| find.item.as_deref() == Some(item.id.as_str())) else {
            return false;
        };
        for row in crate::render::rows::searched_rows(item, &cwd, changes_hidden) {
            find.update(item.seq, &row);
        }
        let query = find.query().to_string();
        find.search(&query, None, Some(&item.id));
        if find.current().is_none() {
            return false;
        }
        self.emit_found(thread_id);
        self.reveal_found(thread_id);
        true
    }

    /// Brings the reply a quote's or an answer's chip points at into sight and has it lit: the words
    /// quoted where they still are, else the outline of the whole reply.
    fn reveal_pointed(&mut self, thread_id: &str, item_id: &str, pointed: Pointed) {
        let Some(open) = self.open.get(thread_id) else { return };
        let cached = || self.cache.item(thread_id, item_id).filter(|item| open.held.contains(item.seq));
        let item = open.transcript.item(item_id).cloned().or_else(cached);
        let Some(item) = item else { return self.fetch_around(thread_id, item_id, Some(pointed)) };
        let rows = crate::render::rows::rendered(&item, open.transcript.cwd());
        let quoted = match &pointed {
            Pointed::Words(words) => rows.iter().find_map(|row| {
                let range = find::locate(&crate::render::rows::searched_text(row)?, words)?;
                Some((row.id.clone(), range))
            }),
            Pointed::Highlight(highlight) => {
                let message = crate::render::rows::message(&item, &rows);
                highlights::first_mark(&message, highlight).map(|(row, range)| (rows[row].id.clone(), range))
            }
            Pointed::Reply | Pointed::Shown { .. } | Pointed::Found => None,
        };
        let (row_id, range, lit) = match quoted {
            Some((row_id, range)) => (row_id, Some(range), Lit::Range),
            None => match rows.first() {
                Some(row) => (row.id.clone(), None, Lit::Reply),
                None => return,
            },
        };
        self.emit(Event::Reveal {
            thread_id: thread_id.to_string(),
            row_id: row_id.clone(),
            range,
            lit: Some(lit),
            media: None,
        });
        self.emit_rows_after_reveal(thread_id);
        self.show_row(thread_id, &item.id, item.seq, &row_id, Some(pointed));
    }

    fn emit_rows_after_reveal(&mut self, thread_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        for splice in std::mem::take(&mut open.rows_after_reveal) {
            self.emit_rows(thread_id, false, splice);
        }
    }

    /// Brings the item into sight once its page came, lit as its chip asked.
    fn reveal_again(&mut self, thread_id: &str, item_id: &str, pointed: Option<Pointed>) {
        match pointed {
            Some(Pointed::Shown { row_id, media }) => self.reveal_item(thread_id, item_id, Some(row_id), media),
            Some(Pointed::Found) => {
                self.emit_found(thread_id);
                self.reveal_found(thread_id);
            }
            Some(pointed) => self.reveal_pointed(thread_id, item_id, pointed),
            None => self.reveal_item(thread_id, item_id, None, None),
        }
    }

    /// The link that answers the message the row `row_id` shows, or the reply of the turn it ends:
    /// the turn's last message.
    fn reply_link(&self, thread_id: &str, row_id: &str) -> Result<String, String> {
        let open = self.open.get(thread_id).ok_or("That thread isn't open.")?;
        let rows = open.transcript.rows();
        let end = rows.iter().position(|row| row.id == row_id).ok_or("That message isn't shown anymore.")?;
        let item = match rows[end].kind {
            RowKind::User { .. } => open.transcript.item(&rows[end].item),
            _ => rows[..end]
                .iter()
                .rev()
                .take_while(|row| !matches!(row.kind, RowKind::User { .. }))
                .filter_map(|row| open.transcript.item(&row.item))
                .find(|item| matches!(item.kind, ItemKind::Assistant { .. })),
        };
        let item = item.ok_or("That turn has no reply to answer.")?;
        let rows = crate::render::rows::rendered(item, open.transcript.cwd());
        let opening = rows.iter().find_map(crate::render::rows::searched_text).unwrap_or_default();
        quotes::link(quotes::Kind::Reply, &open.server_id, thread_id, &item.id, &opening)
            .ok_or_else(|| "Nothing to answer.".into())
    }

    /// Loads the turns around the item at `seq`, from the cache or else the server, without those
    /// between them and the loaded ones, and opens the fold the row is in.
    fn show_row(&mut self, thread_id: &str, item_id: &str, seq: u64, row_id: &str, pointed: Option<Pointed>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        if open.transcript.item(item_id).is_none() && !open.held.contains(seq) {
            return self.fetch_around(thread_id, item_id, pointed);
        }
        // What an earlier reveal still waits for from the server doesn't take the view back there.
        (open.reveal, open.reveal_page) = (None, None);
        if open.transcript.item(item_id).is_none() {
            load_around(&self.cache, thread_id, &mut open.transcript, &mut open.unloaded, &mut open.earlier, seq);
            if let Some(splice) = regap(open) {
                self.emit_rows(thread_id, false, splice);
            }
        }
        let splice = self.open.get_mut(thread_id).and_then(|open| open.transcript.show_row(row_id));
        if let Some(splice) = splice {
            self.emit_rows(thread_id, false, splice);
        }
    }

    fn emit_agent_rows(&mut self, thread_id: &str, reset: bool, mut splice: Splice) {
        let shown = self.open.get(thread_id).filter(|open| open.left.is_none());
        let Some((agent_id, _)) = shown.and_then(|open| open.agent.as_ref()) else { return };
        let agent_id = agent_id.clone();
        self.dress(thread_id, &mut splice.rows);
        let place = self.places.get(&(thread_id.to_string(), Some(agent_id.clone()))).filter(|_| reset);
        self.emit(Event::AgentRows {
            thread_id: thread_id.to_string(),
            agent_id,
            reset,
            start: splice.start,
            remove: splice.remove,
            at: place.and_then(|place| place.among(&splice.rows)),
            rows: splice.rows,
        });
    }

    /// Runs the programs among the rows about to be sent, and puts their trees in them.
    fn dress(&mut self, thread_id: &str, rows: &mut [Row]) {
        if !has_programs(rows) {
            return;
        }
        self.with_saved_programs(thread_id, |programs, saved| programs.dress(rows, saved));
    }

    /// Starts the programs that patches among the rows start from, in their order.
    fn host_bases(&mut self, thread_id: &str, rows: &[Row]) {
        if !has_programs(rows) {
            return;
        }
        self.with_saved_programs(thread_id, |programs, saved| programs.host_bases(rows, saved));
    }

    fn with_saved_programs(
        &mut self,
        thread_id: &str,
        run: impl FnOnce(&mut Programs, &dyn Fn(&str, u32) -> Option<Value>) -> Vec<Out>,
    ) {
        self.refresh_programs(thread_id);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let (transcript, agent) = (&open.transcript, open.agent.as_ref().map(|(_, transcript)| transcript));
        let saved = |item_id: &str, block: u32| {
            let item = transcript.item(item_id).or_else(|| agent.and_then(|agent| agent.item(item_id)));
            item.and_then(|item| item.ui.get(&block).cloned())
        };
        let outs = run(&mut open.programs, &saved);
        self.carry_out(thread_id, outs);
    }

    /// The agent of an open thread, as the agents it starts are told what to do by.
    fn agent_of(&self, thread_id: &str) -> Actor {
        let Some(open) = self.open.get(thread_id) else { return Actor::Unknown };
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let Some(thread) = server.and_then(|server| server.threads.get(thread_id)) else { return Actor::Unknown };
        Actor::Agent {
            thread_id: thread.id.clone(),
            agent: thread.agent,
            account: thread.agent_account.clone(),
            model: thread.model.clone().unwrap_or_default(),
            effort: Some(thread.effort.clone().unwrap_or_default()),
            server: None,
        }
    }

    /// Tells the thread's programs what its server can do and how much the thread may.
    fn refresh_programs(&mut self, thread_id: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let limited = runs_no_programs(server.and_then(|server| server.info.as_ref()));
        let thread = server.and_then(|server| server.threads.get(thread_id));
        let full_access = thread.is_some_and(|thread| thread.access == Access::Full);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        open.programs.limited = limited;
        open.programs.full_access = full_access;
    }

    /// Draws the programs of the server's open threads again once what the server can do is known
    /// or changed, and fetches again what failed once it can run programs or has just `connected`.
    fn reprogram(&mut self, server_id: &str, connected: bool) {
        let thread_ids: Vec<String> =
            self.open.iter().filter(|(_, open)| open.server_id == server_id).map(|(id, _)| id.clone()).collect();
        for thread_id in thread_ids {
            let Some(before) = self.open.get(&thread_id).map(|open| open.programs.limited) else { continue };
            self.refresh_programs(&thread_id);
            let Some(open) = self.open.get_mut(&thread_id) else { continue };
            let limited = open.programs.limited;
            let changed = limited != before;
            if changed {
                self.redraw_programs(&thread_id);
            }
            if !limited && (changed || connected) {
                self.with_programs(&thread_id, Programs::retry);
            }
        }
    }

    fn redraw_programs(&mut self, thread_id: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        let program_rows = |rows: &[Row]| -> Vec<Splice> {
            let programs = rows.iter().enumerate().filter(|(_, row)| matches!(row.kind, RowKind::Ui { .. }));
            programs.map(|(start, row)| Splice { start, remove: 1, rows: vec![row.clone()] }).collect()
        };
        let rows = program_rows(open.transcript.rows());
        let agent_rows = open.agent.as_ref().map(|(_, agent)| program_rows(agent.rows())).unwrap_or_default();
        for splice in rows {
            self.emit_rows(thread_id, false, splice);
        }
        for splice in agent_rows {
            self.emit_agent_rows(thread_id, false, splice);
        }
    }

    /// The programs a row is among: the open page's, or its thread's.
    fn with_row_programs(&mut self, thread_id: &str, row_id: &str, act: impl FnOnce(&mut Programs) -> Vec<Out>) {
        match pages::is_page_row(row_id) {
            true => self.with_page_programs(thread_id, act),
            false => self.with_programs(thread_id, act),
        }
    }

    /// The server of an open thread's programs, or of the open page of the bot it is the chat of.
    fn server_of_programs(&self, thread_id: &str) -> Option<String> {
        let open = self.open.get(thread_id).map(|open| open.server_id.clone());
        open.or_else(|| self.pages.get(thread_id).map(|page| page.server_id.clone()))
    }

    fn ui_timers(&mut self, thread_id: &str, row_id: &str) -> Option<&mut UiTimers> {
        match pages::is_page_row(row_id) {
            true => self.pages.get_mut(thread_id).map(|page| &mut page.ui_timers),
            false => self.open.get_mut(thread_id).map(|open| &mut open.ui_timers),
        }
    }

    fn with_programs(&mut self, thread_id: &str, act: impl FnOnce(&mut Programs) -> Vec<Out>) {
        self.refresh_programs(thread_id);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let outs = act(&mut open.programs);
        self.carry_out(thread_id, outs);
    }

    /// Does what the thread's programs asked for.
    fn carry_out(&mut self, thread_id: &str, outs: Vec<Out>) {
        if outs.is_empty() {
            return;
        }
        let Some(server_id) = self.server_of_programs(thread_id) else { return };
        let link = self.link(&server_id);
        let inputs = self.inputs.clone();
        let mut sends = Vec::new();
        for out in outs {
            let thread_id = thread_id.to_string();
            match out {
                Out::Patch { row_id, ops } => self.emit(Event::UiPatch { thread_id, row_id, ops }),
                Out::Confirm { row_id, call_id, command } => {
                    self.emit(Event::UiConfirm { thread_id, row_id, call_id, command })
                }
                Out::OpenUrl { url } => self.emit(Event::OpenUrl { thread_id, url }),
                Out::Copy { text } => self.emit(Event::Copy { thread_id, text }),
                Out::Send { text, context } => sends.push((text, context)),
                Out::Call { row_id, serial, call, tool, args, confirmed } => {
                    let (link, inputs) = (link.clone(), inputs.clone());
                    tokio::spawn(async move {
                        let request = Request::UiTool { thread_id: thread_id.clone(), tool, args, confirmed };
                        let answer = match link {
                            Ok(link) => link.request(&request).await.map_err(error_text),
                            Err(error) => Err(error),
                        };
                        let result = match answer {
                            Ok(Message::UiToolResult { result }) => Ok(result),
                            Ok(Message::UiToolError { code, .. }) if code == "tool-not-found" => {
                                Err(ToolError::NotFound { available: Vec::new() })
                            }
                            Ok(Message::UiToolError { message, .. } | Message::Error { message }) => {
                                Err(ToolError::Failed(message))
                            }
                            Ok(other) => Err(ToolError::Failed(unexpected(&other))),
                            Err(error) => Err(ToolError::Failed(error)),
                        };
                        let _ = inputs.send(Input::UiToolDone { thread_id, row_id, serial, call, result });
                    });
                }
                Out::Interval { key, seconds } => {
                    let every = Duration::from_secs_f64(seconds.max(1.0));
                    let (inputs, ticking, ticked) = (inputs.clone(), key.clone(), thread_id.clone());
                    let task = tokio::spawn(async move {
                        loop {
                            tokio::time::sleep(every).await;
                            let tick = Input::UiTick { thread_id: ticked.clone(), key: ticking.clone() };
                            if inputs.send(tick).is_err() {
                                return;
                            }
                        }
                    });
                    if let Some(timers) = self.ui_timers(&thread_id, &key.row_id) {
                        timers.set(key, task.abort_handle());
                    }
                }
                Out::Stop { key } => {
                    if let Some(timers) = self.ui_timers(&thread_id, &key.row_id) {
                        timers.stop(&key);
                    }
                }
                Out::Save { item_id, state, .. } if item_id.starts_with(pages::PAGE_ITEM) => {
                    let (Ok(link), Some(page)) = (link.clone(), self.pages.get(&thread_id)) else { continue };
                    let request = Request::SetPageUi { bot_id: page.bot_id.clone(), slug: page.slug.clone(), state };
                    tokio::spawn(async move {
                        if let Err(error) = link.request(&request).await {
                            tracing::debug!("couldn't keep a page's state: {error:#}");
                        }
                    });
                }
                Out::Save { item_id, block, state } => {
                    let Ok(link) = link.clone() else { continue };
                    tokio::spawn(async move {
                        if let Err(error) = link.request(&Request::SetUi { thread_id, item_id, block, state }).await {
                            tracing::debug!("couldn't keep a program's state: {error:#}");
                        }
                    });
                }
                Out::Images { query } => {
                    let (link, inputs) = (link.clone(), inputs.clone());
                    tokio::spawn(async move {
                        let request = Request::UiImages { thread_id: thread_id.clone(), query: query.clone() };
                        let images = match link {
                            Ok(link) => match link.request(&request).await {
                                Ok(Message::UiImages { images }) => images,
                                _ => Vec::new(),
                            },
                            Err(_) => Vec::new(),
                        };
                        let _ = inputs.send(Input::UiImagesFound { thread_id, query, images });
                    });
                }
                Out::Route { stops } => {
                    let (link, inputs) = (link.clone(), inputs.clone());
                    tokio::spawn(async move {
                        let request = Request::UiRoute { stops: stops.clone() };
                        let points = match link {
                            Ok(link) => match link.request(&request).await {
                                Ok(Message::UiRoute { points }) => Some(points),
                                _ => None,
                            },
                            Err(_) => None,
                        };
                        let _ = inputs.send(Input::UiRouted { thread_id, stops, points });
                    });
                }
                Out::Highlight { language, code } => {
                    let inputs = inputs.clone();
                    tokio::task::spawn_blocking(move || {
                        highlight::highlight(&language, &code);
                        let _ = inputs.send(Input::UiHighlighted { thread_id, language, code });
                    });
                }
                Out::Wake { after } => {
                    let inputs = inputs.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(after).await;
                        let _ = inputs.send(Input::UiWake { thread_id });
                    });
                }
            }
        }
        if sends.is_empty() {
            return;
        }
        let Ok(link) = link else { return };
        let thread_id = thread_id.to_string();
        let runs_with = self.picks.of(&thread_id).cloned();
        tokio::spawn(async move {
            for (text, context) in sends {
                let request = Request::Send {
                    thread_id: Some(thread_id.clone()),
                    new_thread: None,
                    text,
                    attachments: Vec::new(),
                    now: false,
                    context,
                    message_id: None,
                    side_chats: Vec::new(),
                    time_zone: crate::outbox::device_time_zone(),
                    runs_with: runs_with.clone(),
                };
                if let Err(error) = link.request(&request).await {
                    tracing::warn!("couldn't send a program's message: {error:#}");
                }
            }
        });
    }

    /// Sends each connected server the stretches of its projects, and one of them those on no
    /// project, unless it is being sent some. Those of a server removed from the account are dropped.
    fn send_engaged(&mut self) {
        let removed: HashSet<String> = self
            .servers
            .iter()
            .filter(|server| server.removed)
            .map(|server| server.device.public_key.clone())
            .collect();
        self.engagement.forget(&self.cache, |server_id| !removed.contains(server_id));
        let mut ready: Vec<(String, Arc<Link>)> = self
            .servers
            .iter()
            .filter(|server| !server.removed && server.status.state == State::Connected)
            .filter(|server| server.info.as_ref().is_some_and(|info| info.protocol >= engaged::ENGAGED_PROTOCOL))
            .filter_map(|server| server.link.clone().map(|link| (server.device.public_key.clone(), link)))
            .collect();
        ready.sort_by(|a, b| a.0.cmp(&b.0));
        let Some(home) = ready.first().map(|(server_id, _)| server_id.clone()) else { return };
        let device = self.key.public();
        for (server_id, link) in ready {
            if self.sending_engaged.contains(&server_id) {
                continue;
            }
            let stretches: Vec<_> = self
                .engagement
                .waiting()
                .iter()
                .filter(|stretch| match stretch.place.server_id.as_str() {
                    "" => server_id == home,
                    other => other == server_id,
                })
                .take(engaged::BATCH)
                .cloned()
                .collect();
            if stretches.is_empty() {
                continue;
            }
            self.sending_engaged.insert(server_id.clone());
            let started: Vec<f64> = stretches.iter().map(|stretch| stretch.started_at).collect();
            let request =
                Request::Engaged { stretches: stretches.iter().map(|stretch| stretch.record(&device)).collect() };
            let inputs = self.inputs.clone();
            tokio::spawn(async move {
                let kept = match link.request(&request).await {
                    Ok(Message::Ok) => true,
                    Ok(other) => {
                        tracing::warn!("a server didn't keep the user's time: {other:?}");
                        false
                    }
                    Err(error) => {
                        tracing::warn!("a server didn't keep the user's time: {}", error_text(error));
                        false
                    }
                };
                let _ = inputs.send(Input::EngagedSent { server_id, started, kept });
            });
        }
    }

    fn emit_outbox(&self) {
        self.emit(Event::Outbox { messages: self.outbox.messages().to_vec() });
    }

    /// Sends each server the next message of the outbox, if it is connected and has none on its
    /// way. A message that may have reached a server already only goes again to one that knows it
    /// by its id; to an older one it goes back to where it was written.
    fn send_outbox(&mut self) {
        for server_id in self.outbox.waiting_servers() {
            let Some(message) = self.outbox.next(&server_id).cloned() else { continue };
            let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
                continue;
            };
            let link = match self.link(&server_id) {
                Ok(link) => link,
                Err(_) if !server.removed => continue,
                Err(error) => {
                    self.unsend(&message.id, error);
                    continue;
                }
            };
            if server.status.state != State::Connected {
                continue;
            }
            let protocol = server.info.as_ref().map_or(0, |info| info.protocol);
            if !message.can_send_again(protocol) {
                let name = short_name(&server.device.name);
                let error = format!(
                    "Your message may not have reached {name}, which is too old to be sent it again safely, so it's back where you wrote it. Update {name}."
                );
                self.unsend(&message.id, error);
                continue;
            }
            let Some(message) = self.outbox.start(&self.cache, &message.id) else { continue };
            let turn = self.turn(&server_id, &link, &message.request());
            let inputs = self.inputs.clone();
            tokio::spawn(async move {
                if let Some(turn) = turn {
                    turn.come().await;
                }
                let sent = async {
                    if let Some(change) = message.change_first(protocol) {
                        link.request_within(&change, OUTBOX_ANSWER_WITHIN).await?;
                    }
                    link.request_within(&message.request(), OUTBOX_ANSWER_WITHIN).await
                };
                let result = sent.await.map_err(error_text);
                let _ = inputs.send(Input::Delivered { message_id: message.id, result });
            });
        }
    }

    fn delivered(&mut self, message_id: &str, result: Result<Message, String>) {
        match result {
            Ok(Message::Sent { thread_id }) => {
                let Some(message) = self.outbox.remove(&self.cache, message_id) else { return };
                let draft_id = message.new_thread.is_some().then_some(message.thread_id);
                self.emit(Event::Sent { message_id: message.id, thread_id, draft_id });
                self.emit_outbox();
            }
            Ok(other) => {
                let error =
                    format!("Your server gave an unexpected answer. Update it and try again. It said: {other:?}");
                self.unsend(message_id, error);
            }
            Err(error) if offline(&error) => {
                tracing::warn!(message_id, "a message didn't reach its server: {error}");
                let error = error.trim_end_matches(" Try again when it is back.");
                let error = format!("{error} It is sent again once your server answers.");
                self.outbox.failed(&self.cache, message_id, error);
                self.emit_outbox();
                let inputs = self.inputs.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(OUTBOX_RETRY).await;
                    let _ = inputs.send(Input::SendOutbox);
                });
            }
            Err(error) => self.unsend(message_id, error),
        }
        self.send_outbox();
    }

    /// Takes the message out of the outbox, for the client to put back where it was written.
    fn unsend(&mut self, message_id: &str, error: String) {
        let Some(message) = self.outbox.remove(&self.cache, message_id) else { return };
        tracing::warn!(message_id, "a message was given back: {error}");
        self.emit(Event::Unsent { message: Box::new(message), error });
        self.emit_outbox();
    }

    fn open_agent(&mut self, thread_id: &str, agent_id: &str) {
        let by = self.agent_of(thread_id);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let call = open.agents.iter().find(|item| item.id == agent_id);
        let started = call.and_then(|call| agents::view(call, &open.threads));
        let workflow = call.map(agents::workflow_items).filter(|items| !items.is_empty());
        let mut items = workflow.unwrap_or_else(|| self.cache.agent_items(thread_id, agent_id));
        // What the agent was asked to do is the message its transcript starts with.
        if let (Some(call), Some(agent)) = (call, &started)
            && !agent.prompt.is_empty()
        {
            let kind = ItemKind::User {
                text: agent.prompt.clone(),
                attachments: Vec::new(),
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by,
                side_chats: Vec::new(),
            };
            items.insert(0, Item { id: format!("{agent_id}/prompt"), kind, ..call.clone() });
        }
        let mut transcript = open.transcript.beside();
        transcript.set_settled(started.is_none_or(|agent| agent.status != ToolStatus::Running));
        transcript.load(items);
        let rows = transcript.rows().to_vec();
        open.agent = Some((agent_id.to_string(), transcript));
        self.emit_agent_rows(thread_id, true, Splice { start: 0, remove: 0, rows });
        // A long prompt comes cut, as the rest of a tool call's input does.
        self.load_tool_call(thread_id, agent_id);
    }

    fn schedule_render(&mut self) {
        if self.render_scheduled {
            return;
        }
        self.render_scheduled = true;
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            tokio::time::sleep(RENDER_EVERY).await;
            let _ = inputs.send(Input::Render);
        });
    }

    /// Renders the text that streamed in since the last time, and saves it now and then.
    fn render(&mut self) {
        self.render_scheduled = false;
        let mut splices = Vec::new();
        for (thread_id, open) in &mut self.open {
            for id in std::mem::take(&mut open.unrendered) {
                let Some(splice) = open.transcript.refresh(&id) else { continue };
                splices.push((thread_id.clone(), splice));
            }
            if open.unsaved.is_empty() || open.saved_at.elapsed() < SAVE_EVERY {
                continue;
            }
            save_streamed(&self.cache, thread_id, open);
        }
        for (thread_id, splice) in splices {
            self.emit_rows(&thread_id, false, splice);
        }
    }

    // ---- commands ----

    /// `at` is when the command came, before it waited behind others.
    fn command(&mut self, id: u64, command: Command, at: Instant) {
        match command {
            Command::BeginSignIn { page } => {
                let url = self.begin_sign_in(page);
                self.reply(id, Ok(url));
            }
            Command::CompleteSignIn { url } => {
                if let Err(error) = self.complete_sign_in(id, &url) {
                    self.reply(id, Err(error_text(error)));
                }
            }
            Command::DevSignIn { email } => self.dev_sign_in(id, email),
            Command::SignOut => {
                self.sign_out();
                self.reply(id, Ok(json!({})));
            }
            Command::RefreshAccount => {
                self.check_account();
                self.reply(id, Ok(json!({})));
            }
            Command::Background => {
                self.away.backgrounded();
                self.refollow_all();
                self.reply(id, Ok(json!({})));
            }
            Command::Foreground => {
                tracing::info!("came back");
                self.away.foregrounded();
                self.refollow_all();
                if !self.replace_stale_endpoint() {
                    self.network_changed();
                }
                self.check_account();
                self.retry_push(true);
                self.reply(id, Ok(json!({})));
            }
            Command::Focus { focused, server_id, project_id } => {
                if self.focused && !focused {
                    self.left_at = Some(at);
                    self.tell_left();
                }
                self.focused = focused;
                if focused && self.badge.borrow_mut().clear() {
                    self.emit_badge();
                }
                let shown = server_id.zip(project_id).filter(|(server_id, _)| {
                    self.servers.iter().any(|server| server.device.public_key == *server_id && !server.removed)
                });
                let place =
                    shown.map(|(server_id, project_id)| engaged::Place { server_id, project_id }).unwrap_or_default();
                let ended = self.engagement.waiting().len();
                self.engagement.focus(now(), focused, place);
                if self.engagement.save_if_changed(&self.cache, ended) {
                    self.send_engaged();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::Input { idle_secs, pressed_secs } => {
                self.used(idle_secs, pressed_secs, at);
                self.reply(id, Ok(json!({})));
            }
            Command::SetClock { hour12 } => {
                if crate::render::clock::set_hour12(hour12) {
                    self.retime();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::SetNotifications { settings } => {
                self.notifications = settings;
                settings.save(&self.config.data_dir);
                self.emit(Event::Notifications { settings });
                if self.push_device.is_some() {
                    self.send_push();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::RegisterPush { service, token, live_start_token, live_token } => {
                self.push_device = Some(alerts::PushDevice { service, token, live_start_token, live_token });
                self.send_push();
                self.reply(id, Ok(json!({})));
            }
            Command::UnregisterPush => {
                self.push_device = None;
                self.send_push();
                self.reply(id, Ok(json!({})));
            }
            Command::PushSecret => {
                let secret = alerts::push_secret(&self.key);
                self.reply(id, Ok(json!({ "secret": secret })));
            }
            Command::OpenPush { sealed } => {
                let opened = motile_protocol::alerts::PushKey::of_device(&self.key).open_pushed(&sealed);
                let result = opened
                    .and_then(|pushed| serde_json::to_value(pushed).ok())
                    .ok_or_else(|| "This push couldn't be opened.".to_string());
                self.reply(id, result);
            }
            Command::NetworkChanged => {
                tracing::info!("the network changed");
                self.network_changed();
                self.retry_push(true);
                self.reply(id, Ok(json!({})));
            }
            Command::WatchServers { on } => {
                self.watch_servers = on;
                if on {
                    self.check_account();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::CreateEnrollToken => {
                let (auth, key, sink) = (self.auth.clone(), self.key.clone(), self.sink.clone());
                tokio::spawn(async move {
                    let token = auth.create_enroll_token(&key).await.map_err(error_text);
                    let token = token.map(|token| {
                        let spans = highlight::command(&token.command);
                        let windows = token.windows_command.map(|command| {
                            let spans = highlight::command(&command);
                            json!({ "command": command, "spans": spans })
                        });
                        json!({
                            "token": token.token,
                            "command": token.command,
                            "expires_at": token.expires_at,
                            "spans": spans,
                            "windows": windows,
                        })
                    });
                    reply(&sink, id, token);
                });
            }
            Command::RemoveServer { server_id } => {
                let (auth, key, sink, inputs) =
                    (self.auth.clone(), self.key.clone(), self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let removed = auth.remove_device(&key, &server_id).await.map_err(error_text);
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, removed.map(|_| json!({})));
                });
            }
            Command::DeleteServerCompletely { server_id } => {
                self.deleting_servers.insert(server_id.clone());
                self.emit_servers();
                let (auth, key, sink, inputs) =
                    (self.auth.clone(), self.key.clone(), self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let deleted = auth.delete_server_completely(&key, &server_id).await.map_err(error_text);
                    if deleted.is_err() {
                        let _ = inputs.send(Input::ServerDeleteFailed { server_id });
                    }
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, deleted.map(|_| json!({})));
                });
            }
            Command::SetServerIcon { server_id, icon } => {
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let detected = server.map(Server::detected_icon);
                let icon = icon.filter(|icon| Some(icon.as_str()) != detected);
                if let Some(device) = self.me.devices.iter_mut().find(|device| device.public_key == server_id) {
                    device.icon = icon.clone();
                }
                self.sync_servers();
                let (auth, key, sink, inputs) =
                    (self.auth.clone(), self.key.clone(), self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = auth.set_server_icon(&key, &server_id, icon.as_deref()).await.map_err(error_text);
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, set.map(|_| json!({})));
                });
            }
            Command::SetSometimesOff { server_id, sometimes_off } => {
                if let Some(device) = self.me.devices.iter_mut().find(|device| device.public_key == server_id) {
                    device.sometimes_off = sometimes_off;
                }
                self.sync_servers();
                let (auth, key, sink, inputs) =
                    (self.auth.clone(), self.key.clone(), self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = auth.set_sometimes_off(&key, &server_id, sometimes_off).await.map_err(error_text);
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, set.map(|_| json!({})));
                });
            }
            Command::SetRelay { url } => {
                let (auth, key, sink, inputs, servers) = (
                    self.auth.clone(),
                    self.key.clone(),
                    self.sink.clone(),
                    self.inputs.clone(),
                    self.linking_servers(),
                );
                tokio::spawn(async move {
                    let set = auth.set_relay(&key, url.as_deref()).await.map_err(error_text);
                    // The servers move to the new relay before this device does, while they can
                    // still be reached, instead of within the minute they next ask the auth server.
                    if set.is_ok() {
                        refresh_access(servers, "the relay").await;
                    }
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, set.map(|_| json!({})));
                });
            }
            Command::WatchServerStats { server_id, on } => {
                if let Some(watch) = self.watched_stats.remove(&server_id) {
                    watch.abort();
                }
                if on {
                    self.watch_stats(server_id);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::WatchScreen { server_id, bot_id, on, width, height } => {
                let size = (width.max(64), height.max(64));
                let bot_id = self.own_screen_of(&server_id, bot_id);
                let screen_id = crate::screen::screen_id(&server_id, bot_id.as_deref());
                let watching = self.watched_screens.get_mut(&screen_id).filter(|watched| !watched.task.is_finished());
                match (on, watching) {
                    (true, Some(watched)) => {
                        if watched.size != size {
                            watched.size = size;
                            let _ = watched.inputs.send(ScreenInput::Resize { width: size.0, height: size.1 });
                        }
                    }
                    (true, None) => self.watch_screen(server_id, bot_id, size),
                    (false, _) => {
                        if let Some(watched) = self.watched_screens.remove(&screen_id) {
                            watched.task.abort();
                        }
                    }
                }
                self.reply(id, Ok(json!({})));
            }
            Command::WatchTerminal { server_id, thread_id, terminal_id, on, cols, rows, create, project_id } => {
                let size = (cols.max(2), rows.max(1));
                let watching =
                    self.watched_terminals.get_mut(&terminal_id).filter(|watched| !watched.task.is_finished());
                match (on, watching) {
                    (true, Some(watched)) => {
                        if watched.size != size {
                            watched.size = size;
                            let _ = watched.inputs.send(TerminalInput::Resize { cols: size.0, rows: size.1 });
                        }
                    }
                    (true, None) => self.watch_terminal(server_id, thread_id, terminal_id, size, create, project_id),
                    (false, _) => {
                        if let Some(watched) = self.watched_terminals.remove(&terminal_id) {
                            watched.task.abort();
                        }
                    }
                }
                self.reply(id, Ok(json!({})));
            }
            Command::TerminalInput { terminal_id, input } => {
                if let Some(watched) = self.watched_terminals.get(&terminal_id) {
                    let _ = watched.inputs.send(input);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::CloseTerminal { server_id, thread_id, terminal_id, force } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::CloseTerminal { thread_id, terminal_id, force };
                    let result = match link.request(&request).await {
                        Ok(Message::TerminalBusy { program }) => Ok(json!({ "busy": program })),
                        Ok(Message::Ok) => Ok(json!({})),
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, result);
                });
            }
            Command::ScreenInput { server_id, bot_id, input } => {
                let screen_id = crate::screen::screen_id(&server_id, self.own_screen_of(&server_id, bot_id).as_deref());
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let platform = server.map(|server| server.device.platform.as_str()).unwrap_or_default();
                let input = crate::screen::for_server(input, &self.config.platform, platform);
                if let Some(watched) = self.watched_screens.get(&screen_id) {
                    let _ = watched.inputs.send(input);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::WatchGateway { on } => {
                let opened = on && !self.gateway.watching;
                self.gateway.watching = on;
                self.sync_gateway();
                if opened {
                    self.read_gateway_limits();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::AddGateway => {
                let (auth, key, sink) = (self.auth.clone(), self.key.clone(), self.sink.clone());
                let auth_url =
                    Some(self.config.auth_url.clone()).filter(|url| url != motile_protocol::DEFAULT_AUTH_URL);
                tokio::spawn(async move {
                    let token = auth.create_enroll_token(&key).await.map_err(error_text);
                    let enroll = token.and_then(|token| {
                        let enroll = gateway::enroll(token.token, token.expires_at, auth_url.as_deref(), now());
                        serde_json::to_value(enroll).map_err(|error| error.to_string())
                    });
                    reply(&sink, id, enroll);
                });
            }
            Command::RemoveGateway => {
                let Some(gateway_key) = self.gateway_device().map(|device| device.public_key.clone()) else {
                    return self.reply(id, Ok(json!({})));
                };
                let (auth, key, sink, inputs) =
                    (self.auth.clone(), self.key.clone(), self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let removed = auth.remove_device(&key, &gateway_key).await.map_err(error_text);
                    let result = auth.me(&key).await.map_err(error_text);
                    let _ = inputs.send(Input::AccountChecked { key: key.public(), result });
                    reply(&sink, id, removed.map(|_| json!({})));
                });
            }
            Command::GatewaySignIn { agent, account } => {
                self.gateway.sign_in = None;
                self.gateway.signing_in_again = account;
                self.gateway_manage(id, Manage::SignIn { agent });
                self.emit_gateway();
            }
            Command::GatewayFinishSignIn { code } => {
                let Some(sign_in) = self.gateway.sign_in.as_ref().map(|sign_in| sign_in.started.id.clone()) else {
                    return self.reply(id, Err("That sign-in is over. Start it again.".to_string()));
                };
                self.gateway_finish_sign_in(sign_in, Some(code.trim().to_string()), Some(id));
                self.emit_gateway();
            }
            Command::GatewayCancelSignIn => {
                self.gateway.sign_in = None;
                self.emit_gateway();
                self.reply(id, Ok(json!({})));
            }
            Command::GatewayUpdateAccount { account, change } => {
                self.gateway_manage(id, Manage::UpdateAccount { id: account, change })
            }
            Command::GatewayRemoveAccount { account } => self.gateway_manage(id, Manage::RemoveAccount { id: account }),
            Command::GatewayLog { before, errors_only } => {
                self.gateway_manage(id, Manage::Log { before, errors_only, limit: gateway::LOG_PAGE })
            }
            Command::GatewayCaptured { entry } => self.gateway_manage(id, Manage::Captured { id: entry }),
            Command::GatewayCapture { capture } => self.gateway_manage(id, Manage::Capture { capture }),
            Command::McpServerAdd { url, name, header, key } => {
                let key = mcp_servers::key(&header, &key);
                self.gateway_manage(id, Manage::AddMcpServer { url: url.trim().to_string(), name, key })
            }
            Command::McpServerSignIn { mcp_server } => {
                self.gateway_manage(id, Manage::SignInMcpServer { id: mcp_server })
            }
            Command::McpServerFinishSignIn { address } => match mcp_servers::sent_back(&address) {
                Ok((state, code)) => self.gateway_manage(id, Manage::FinishMcpSignIn { state, code }),
                Err(error) => self.reply(id, Err(error)),
            },
            Command::McpServerUpdate { mcp_server, change } => {
                self.gateway_manage(id, Manage::UpdateMcpServer { id: mcp_server, change })
            }
            Command::McpServerKey { mcp_server, header, key } => match mcp_servers::key(&header, &key) {
                Some(key) => {
                    self.gateway_manage(id, Manage::UpdateMcpServer { id: mcp_server, change: McpChange::Key { key } })
                }
                None => self.reply(id, Err("Paste the key first.".to_string())),
            },
            Command::McpServerRefresh { mcp_server } => {
                self.gateway_manage(id, Manage::RefreshMcpServer { id: mcp_server })
            }
            Command::McpServerRemove { mcp_server } => {
                self.gateway_manage(id, Manage::RemoveMcpServer { id: mcp_server })
            }
            Command::McpServerCalls { before, errors_only } => {
                self.gateway_manage(id, Manage::McpCalls { before, errors_only, limit: mcp_servers::CALLS_PAGE })
            }
            Command::McpServerCall { call } => self.gateway_manage(id, Manage::McpCall { id: call }),
            Command::McpServerFields { mcp_server, tool } => match self.mcp_server_tool_schema(&mcp_server, &tool) {
                Some(schema) => self.reply(id, Ok(json!({ "fields": mcp_servers::fields(&schema) }))),
                None => self.reply(id, Err("That tool is gone.".to_string())),
            },
            Command::McpServerTry { mcp_server, tool, values } => {
                let Some(schema) = self.mcp_server_tool_schema(&mcp_server, &tool) else {
                    return self.reply(id, Err("That tool is gone.".to_string()));
                };
                match mcp_servers::arguments(&schema, &values) {
                    Ok(arguments) => self.gateway_manage(id, Manage::TryTool { id: mcp_server, tool, arguments }),
                    Err(error) => self.reply(id, Err(error)),
                }
            }
            Command::SetMetered { metered } => {
                let was = std::mem::replace(&mut self.relay.metered, metered);
                if was && !metered {
                    self.relay.waiting.clear();
                    self.schedule_relay(RELAY_SOON);
                }
                if was != metered {
                    self.refollow_all();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::OpenThread { server_id, thread_id } => {
                let result = self.open_thread(&server_id, &thread_id);
                // A bot's or a group's chat has no project the client would ask ahead for.
                let of = self.skills_of(&server_id, String::new(), String::new(), Some(&thread_id));
                for project_id in of.iter().flat_map(SkillsOf::projects) {
                    self.ask_skills(&server_id, &project_id, None);
                }
                self.reply_after_rows(&thread_id, id, result.map(|_| json!({})));
            }
            Command::CloseThread { thread_id } => {
                self.close_thread(&thread_id);
                self.reply(id, Ok(json!({})));
            }
            Command::Replay => {
                let events = self.replay();
                (self.sink)(Event::Replayed { id, events });
            }
            Command::SearchThreads { query } => self.search_threads_in(false, &query),
            Command::RankPanel { session, query, items, chats, current } => {
                self.rank_panel(session, query, items, chats, current)
            }
            Command::AskPanel { session, question, items, current } => self.ask_ai(session, question, items, current),
            Command::StopAsking => self.stop_asking(),
            Command::PanelPicked { query, id: picked } => {
                self.panel_picked(&query, &picked);
                self.reply(id, Ok(json!({})));
            }
            Command::SearchPaths { server_id, project_id, thread_id, query } => {
                self.search_paths(id, &server_id, project_id, thread_id, query)
            }
            Command::SearchContents { server_id, project_id, thread_id, query, options } => {
                self.search_contents(id, &server_id, project_id, thread_id, query, options)
            }
            Command::MarkSeen { thread_id } => {
                self.mark_seen(&thread_id);
                self.reply(id, Ok(json!({})));
            }
            Command::PickSettings { server_id, thread_id, settings } => {
                let picked = self.pick_settings(&server_id, &thread_id, settings);
                if picked.is_err() {
                    self.doubt(&server_id, &thread_id);
                }
                self.reply(id, picked.map(|_| json!({})));
            }
            Command::BotFaces => self.reply(id, Ok(json!({ "faces": bots::face_choices() }))),
            Command::Request { server_id, request: Request::Delete { thread_id } } if self.is_removed(&server_id) => {
                self.delete_copy(id, &server_id, &thread_id);
            }
            Command::Request { server_id, request: Request::RestoreBots { origin, .. } } => {
                self.restore_bots(id, &server_id, &origin);
            }
            Command::Request { server_id, mut request } => {
                if let Request::Continue { thread_id, runs_with } = &mut request {
                    *runs_with = self.picks.of(thread_id).cloned();
                }
                let shown_already = match &request {
                    Request::Update { thread_id, .. } | Request::Delete { thread_id } => Some(thread_id.clone()),
                    _ => None,
                };
                if let Some(thread_id) = &shown_already {
                    self.doubt(&server_id, thread_id);
                }
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                if let Some(refused) = link.refuses(&request) {
                    return self.reply(id, Err(refused.to_string()));
                }
                let deleting = match &request {
                    Request::Delete { .. } if link.status().state != State::Connected => {
                        return self.reply(id, Err(NOT_CONNECTED.to_string()));
                    }
                    Request::Delete { thread_id } => self.start_deleting(&server_id, thread_id),
                    _ => Vec::new(),
                };
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                let turn = self.turn(&server_id, &link, &request);
                tokio::spawn(async move {
                    let answer = link.request_in_turn(&request, turn).await.map_err(error_text);
                    // The instructions read or written are kept, for the bot's settings to open with.
                    let instructions = match (&request, &answer) {
                        (
                            Request::ReadBotFile { bot_id, file: BotFile::Instructions },
                            Ok(Message::BotFile { text }),
                        )
                        | (Request::WriteBotFile { bot_id, file: BotFile::Instructions, text }, Ok(_)) => {
                            Some((bot_id.clone(), text.clone()))
                        }
                        _ => None,
                    };
                    if let Some((bot_id, text)) = instructions {
                        let _ = inputs.send(Input::Instructions { server_id: server_id.clone(), bot_id, text });
                    }
                    if answer.is_err() && !deleting.is_empty() {
                        let _ = inputs.send(Input::DeleteFailed { server_id: server_id.clone(), thread_ids: deleting });
                    }
                    let refused = shown_already.filter(|_| answer.is_err());
                    reply(&sink, id, answer.map(|message| serde_json::to_value(message).unwrap_or_default()));
                    if let Some(thread_id) = refused {
                        let _ = inputs.send(Input::ThreadRefused { server_id, thread_id });
                    }
                });
            }
            Command::Browse { server_id, query } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let home = server.and_then(|server| server.info.as_ref()).map(|info| info.home.clone());
                let Some(typed) = browse::typed(&query, &home.clone().unwrap_or_default()) else {
                    let windows = server.is_some_and(|server| server.device.platform == "windows");
                    let start =
                        if windows { "Start the path with C:\\ or ~\\." } else { "Start the path with / or ~/." };
                    return self.reply(id, Err(start.to_string()));
                };
                let (sink, browsed) = (self.sink.clone(), self.browsed.clone());
                tokio::spawn(async move {
                    let home = home.unwrap_or_default();
                    // Typing a name narrows the folders that are here already.
                    let key = (server_id, typed.directory.clone(), typed.leaf.starts_with('.'));
                    let known =
                        browsed.lock().unwrap().clone().filter(|(known, _)| *known == key && !typed.leaf.is_empty());
                    let folders = match known {
                        Some((_, folders)) => Ok(folders),
                        None => {
                            let list = Request::ListDir { path: Some(key.1.clone()), icons: false, hidden: key.2 };
                            match link.request(&list).await {
                                Ok(Message::Dir { folders, .. }) => {
                                    *browsed.lock().unwrap() = Some((key, folders.clone()));
                                    Ok(folders)
                                }
                                Ok(other) => Err(unexpected(&other)),
                                Err(error) => Err(error_text(error)),
                            }
                        }
                    };
                    let listing =
                        folders.map(|folders| browse::listing(&typed.directory, &typed.leaf, &folders, &home));
                    reply(&sink, id, listing.map(|listing| serde_json::to_value(listing).unwrap_or_default()));
                });
            }
            Command::ProjectImages { server_id, project_id, query } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let (sink, searched) = (self.sink.clone(), self.searched_images.clone());
                tokio::spawn(async move {
                    // Typing narrows the images listed when the search started.
                    let key = (server_id, project_id);
                    let known =
                        searched.lock().unwrap().clone().filter(|(known, _)| *known == key && !query.is_empty());
                    let listed = match known {
                        Some((_, listed)) => Ok(listed),
                        None => match link.request(&Request::ProjectImages { project_id: key.1.clone() }).await {
                            Ok(Message::ProjectImages { folder, paths }) => {
                                *searched.lock().unwrap() = Some((key, (folder.clone(), paths.clone())));
                                Ok((folder, paths))
                            }
                            Ok(other) => Err(unexpected(&other)),
                            Err(error) => Err(error_text(error)),
                        },
                    };
                    let images =
                        listed.map(|(folder, paths)| json!({ "images": browse::images(&folder, &paths, &query) }));
                    reply(&sink, id, images);
                });
            }
            Command::ProjectImage { server_id, project_id, path } => {
                self.project_image(id, server_id, project_id, path)
            }
            Command::SkillMenu { server_id, project_id, account, before_cursor, thread_id } => {
                if let Some(menu) = self.mention_menu(&server_id, thread_id.as_deref(), &before_cursor) {
                    return self.reply(id, Ok(serde_json::to_value(menu).unwrap_or_default()));
                }
                let of = self.skills_of(&server_id, project_id, account, thread_id.as_deref());
                let Some(of) = of.filter(|_| skills::typed(&before_cursor).is_some()) else {
                    return self.reply(id, Ok(serde_json::to_value(skills::Menu::default()).unwrap_or_default()));
                };
                let commands = self.commands_of(&server_id, thread_id.as_deref());
                self.answer_with_offers(id, server_id, of, true, move |offered, _| {
                    let menu = skills::menu(&before_cursor, offered, commands);
                    serde_json::to_value(menu.unwrap_or_default()).unwrap_or_default()
                });
            }
            Command::PrefetchSkills { server_id, project_id } => {
                self.ask_skills(&server_id, &project_id, None);
                self.reply(id, Ok(json!({})));
            }
            Command::SkillChips { server_id, project_id, account, text, thread_id, wait, attachments } => {
                let members = thread_id.as_deref().and_then(|thread| self.chat_of(thread)).unwrap_or_default();
                let commands = self.commands_of(&server_id, thread_id.as_deref());
                let named = self.named();
                let of = self.skills_of(&server_id, project_id, account, thread_id.as_deref());
                let of = of.filter(|_| !motile_protocol::skills::mentions(&text).is_empty());
                let waiting = !wait && of.as_ref().is_some_and(|of| self.lacks_skills(&server_id, of));
                let Some(of) = of.filter(|_| !waiting) else {
                    let chips = with_mentions(skills::chips(&text, &[], &named, commands), &text, &members);
                    let chips = with_attachment_chips(chips, &text, &attachments);
                    return self.reply(id, Ok(json!({ "chips": chips, "waiting": waiting })));
                };
                self.answer_with_offers(id, server_id, of, false, move |offered, listed| {
                    let skills: Vec<Skill> = offered.iter().map(|offer| offer.skill.clone()).collect();
                    let chips = with_mentions(skills::chips(&text, &skills, &named, commands), &text, &members);
                    let chips = with_attachment_chips(chips, &text, &attachments);
                    json!({ "chips": chips, "answering": skills::answering_view(&text, listed) })
                });
            }
            Command::Send { server_id, thread_id, new_thread, text, attachments, now, shown, side_chat_of } => {
                if let Err(error) = self.link(&server_id) {
                    return self.reply(id, Err(error));
                }
                let forked = thread_id.as_ref().filter(|_| side_chat_of.is_none() && new_thread.is_none());
                if let Some(source_id) = forked
                    && let Some(message) = skills::fork_message(&text)
                    && self.commands_of(&server_id, Some(source_id)).forks
                {
                    let message = (!message.is_empty() || !attachments.is_empty()).then(|| message.to_string());
                    let source_id = source_id.clone();
                    let runs_with = self.picks.of(&source_id).cloned();
                    let first = message
                        .map(|text| Outgoing { runs_with, ..outgoing(&server_id, "", text, attachments, now, shown) });
                    return self.fork(id, server_id, source_id, None, first);
                }
                let asked = thread_id.as_deref().and_then(|parent| Some((parent, skills::side_question(&text)?)));
                let (thread_id, mut new_thread, text, side_chat_of) = match (asked, side_chat_of, new_thread) {
                    (Some((parent, question)), None, None) if self.can_have_side_chats(&server_id, parent) => {
                        let question = question.to_string();
                        (None, None, question, Some(parent.to_string()))
                    }
                    (_, side_chat_of, new_thread) => (thread_id, new_thread, text, side_chat_of),
                };
                let moved = thread_id.as_deref().filter(|_| side_chat_of.is_none()).and_then(|thread_id| {
                    let server = self.servers.iter().find(|server| server.device.public_key == server_id)?;
                    server.threads.get(thread_id)?.moved_to.clone()
                });
                if let Some(moved) = moved {
                    let name = self.server_name(&moved.server);
                    return self.reply(id, Err(format!("This thread moved to {name}. Open it there to keep going.")));
                }
                if let Some(parent) = &side_chat_of {
                    let side_chat_id = thread_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                    let Some(started) = self.side_chat(&server_id, parent, &side_chat_id) else {
                        return self.reply(id, Err("That thread can't have side chats.".to_string()));
                    };
                    if text.trim().is_empty() && attachments.is_empty() {
                        return self.reply(
                            id,
                            Ok(json!({ "message_id": null, "thread_id": side_chat_id, "side_chat_of": parent })),
                        );
                    }
                    // A side chat's composer may have changed what it starts with.
                    new_thread = Some(match new_thread {
                        Some(given) => NewThread { id: started.id, side_chat_of: started.side_chat_of, ..given },
                        None => started,
                    });
                }
                let thread_id = thread_id.filter(|_| side_chat_of.is_none());
                let draft_id = new_thread
                    .as_mut()
                    .map(|new_thread| new_thread.id.get_or_insert_with(|| uuid::Uuid::new_v4().to_string()).clone());
                let Some(thread_id) = thread_id.or(draft_id) else {
                    return self.reply(id, Err("No thread was given.".to_string()));
                };
                let runs_with = self.picks.of(&thread_id).filter(|_| new_thread.is_none()).cloned();
                let sent = outgoing(&server_id, &thread_id, text, attachments, now, shown);
                let message = Outgoing { new_thread, runs_with, ..sent };
                let answer = json!({
                    "message_id": message.id,
                    "thread_id": thread_id,
                    "side_chat_of": side_chat_of,
                    "text": message.text,
                });
                self.outbox.add(&self.cache, message);
                self.reply(id, Ok(answer));
                self.emit_outbox();
                self.send_outbox();
            }
            Command::Fork { server_id, thread_id, turn } => self.fork(id, server_id, thread_id, turn, None),
            Command::UpdateServer { server_id, when } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let name = server.map(|server| short_name(&server.device.name)).unwrap_or_default();
                let platform = server.map(|server| server.device.platform.clone()).unwrap_or_default();
                let version = server.and_then(|server| server.info.as_ref()).map(|info| info.version.clone());
                let by_hand = self.updates_by_hand.clone();
                let failed_at =
                    by_hand.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&server_id).cloned();
                if version.is_some() && failed_at == version {
                    return (self.sink)(update_by_hand(id, &name, &platform));
                }
                let sink = self.sink.clone();
                let updating_id = server_id.clone();
                tokio::spawn(async move {
                    let (events, waits) = (sink.clone(), sink.clone());
                    let waiting_id = server_id.clone();
                    let report = move |received, total| {
                        events(Event::ServerUpdate { server_id: server_id.clone(), received, total, waiting: false });
                    };
                    let waiting = move || {
                        let server_id = waiting_id.clone();
                        waits(Event::ServerUpdate { server_id, received: 0, total: None, waiting: true });
                    };
                    let updated = link.update(when, report, waiting).await.map_err(error_text);
                    let Err(error) = &updated else { return reply(&sink, id, Ok(json!({}))) };
                    if !cant_update_itself(error) {
                        return reply(&sink, id, Err(error.clone()));
                    }
                    if let Some(version) = version {
                        by_hand.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(updating_id, version);
                    }
                    sink(update_by_hand(id, &name, &platform));
                });
            }
            Command::QueueUpdate { server_id, version } => {
                let holders = self.update_holders(&server_id);
                if holders.is_empty() {
                    let name = self.server_name(&server_id);
                    let error = format!("None of your other servers is on to keep the update until {name} is back.");
                    return self.reply(id, Err(error));
                }
                self.ask_holders(id, holders, Request::QueueUpdate { server: server_id, version });
            }
            Command::CancelQueuedUpdate { server_id } => {
                let holders = self.update_holders(&server_id);
                self.ask_holders(id, holders, Request::CancelQueuedUpdate { server: server_id });
            }
            Command::GitRun { server_id, project_id, action, thread_id, message, paths, new_branch } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let events = sink.clone();
                    let started = |stage| {
                        events(Event::GitProgress {
                            project_id: project_id.clone(),
                            thread_id: thread_id.clone(),
                            stage,
                        })
                    };
                    let request = Request::GitRun {
                        project_id: project_id.clone(),
                        action,
                        thread_id: thread_id.clone(),
                        message,
                        paths,
                        new_branch,
                    };
                    let done = link.git_run(&request, started).await;
                    reply(
                        &sink,
                        id,
                        done.map(|done| serde_json::to_value(done).unwrap_or_default()).map_err(error_text),
                    );
                });
            }
            Command::SetWriter { server_id, purpose, model, effort } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let server = self.servers.iter().find(|server| server.device.public_key == server_id);
                let info = server.and_then(|server| server.info.as_ref());
                if purpose == WriterPurpose::Ask && info.is_none_or(|info| info.protocol < ASK_PROTOCOL) {
                    return self.reply(id, Err("Update the server to pick what answers in the command panel.".into()));
                }
                let picks_writers = info.is_some_and(|info| info.writers.is_some());
                let request = match picks_writers {
                    true => Request::SetWriter { purpose, model: model.clone(), effort: effort.clone() },
                    false if purpose == WriterPurpose::Text => Request::SetTextModel { model: model.clone() },
                    false => return self.reply(id, Err("Update the server to pick what cleans up dictations.".into())),
                };
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request(&request).await;
                    if set.is_ok() {
                        let pick = WriterPick { model, effort: effort.filter(|_| picks_writers) };
                        let _ = inputs.send(Input::WriterSet { server_id, purpose, pick });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetPullRequestSettings { server_id, settings } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let request = Request::SetPullRequestSettings {
                        done_on_merge: Some(settings.done_on_merge),
                        remove_merged_worktrees: Some(settings.clean_merged_worktrees == WorktreeCleanup::Delete),
                        clean_merged_worktrees: Some(settings.clean_merged_worktrees),
                        pull_default_branch: Some(settings.pull_default_branch),
                    };
                    let set = link.request(&request).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::PullRequestSettingsSet { server_id, settings });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetBackup { bucket } => self.set_backup(id, bucket),
            Command::SetContinueSettings { server_id, settings } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let limits = (!settings.after_limits).then_some(EveryServerSetting::ContinueAfterLimits);
                let restarts = (!settings.after_restarts).then_some(EveryServerSetting::ContinueAfterRestarts);
                let off: Vec<EveryServerSetting> = limits.into_iter().chain(restarts).collect();
                let first = self.leave_all_servers(&server_id, &off);
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let request = Request::SetContinueSettings {
                        after_limits: Some(settings.after_limits),
                        after_restarts: Some(settings.after_restarts),
                    };
                    let set = link.request_after(first, &request).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::ContinueSettingsSet { server_id, settings });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetAccountSwitching { server_id, settings } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let threads = (!settings.new_threads).then_some(EveryServerSetting::PickAccountForNewThreads);
                let limits = (!settings.at_limits).then_some(EveryServerSetting::SwitchAccountsAtLimits);
                let off: Vec<EveryServerSetting> = threads.into_iter().chain(limits).collect();
                let first = self.leave_all_servers(&server_id, &off);
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let request = Request::SetAccountSwitching {
                        new_threads: Some(settings.new_threads),
                        at_limits: Some(settings.at_limits),
                    };
                    let set = link.request_after(first, &request).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::AccountSwitchingSet { server_id, settings });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetAllServers {
                continue_after_limits,
                continue_after_restarts,
                pick_account_for_new_threads,
                switch_accounts_at_limits,
                computer_use,
                answer_dialogs,
                auto_approve,
                auto_update,
            } => {
                let wanted = AllServers {
                    continue_after_limits,
                    continue_after_restarts,
                    pick_account_for_new_threads,
                    switch_accounts_at_limits,
                    computer_use,
                    answer_dialogs,
                    auto_approve,
                    auto_update,
                    ..AllServers::default()
                };
                let connected = self.connected_infos();
                if !connected.clone().any(|info| info.all_servers.is_some()) {
                    return self.reply(id, Err(NOT_CONNECTED.to_string()));
                }
                let all = all_servers::newest(self.infos()).unwrap_or_default();
                let all = all_servers::changed(all, all_servers::shown(all, connected), wanted, now());
                self.give_all_servers(&all);
                self.emit_servers();
                self.reply(id, Ok(json!({})));
            }
            Command::SetServerLinks { links } => {
                let set = self.put_links(links);
                let sink = self.sink.clone();
                tokio::spawn(async move { reply(&sink, id, set.await.map(|links| json!({ "links": links }))) });
            }
            Command::SetServerOrder { servers } => {
                self.set_preferences([(preferences::SERVER_ORDER.to_string(), json!(servers))]);
                self.reply(id, Ok(json!({})));
            }
            Command::SetPreferences { preferences } => {
                self.set_preferences(preferences);
                self.reply(id, Ok(json!({})));
            }
            Command::SeedPreferences { preferences } => {
                let mut seeded = false;
                for (name, value) in preferences {
                    seeded |= preferences::seed(&mut self.preferences, name, value);
                }
                if seeded {
                    self.cache.keep(preferences::CACHE_KEY, &self.preferences);
                    self.keep_preferences();
                    self.emit_servers();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::SetServerMap { map } => {
                let map = ServerMap { changed_at: now().max(map.changed_at), ..map };
                let links: Vec<Arc<Link>> = self.linking_servers();
                if links.is_empty() {
                    return self.reply(id, Err(NOT_CONNECTED.to_string()));
                }
                for server in self.servers.iter_mut().filter(|server| server.status.state == State::Connected) {
                    if let Some(kept) = server.info.as_mut().and_then(|info| info.server_map.as_mut()) {
                        *kept = map.clone();
                    }
                }
                self.emit_server_links();
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::SetServerMap { map };
                    let mut kept = Err(NOT_CONNECTED.to_string());
                    for link in links {
                        let set = link.request(&request).await.map(|_| json!({})).map_err(error_text);
                        kept = kept.or(set);
                    }
                    reply(&sink, id, kept);
                });
            }
            Command::MoveThread { server_id, thread_id, to } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let linked = self.put_links(self.links_to_move(&server_id, &to));
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let moved = async {
                        linked.await?;
                        let request = Request::MoveThread { thread_id: thread_id.clone(), to };
                        let turn = link.changes.add(&thread_id, request.clone(), now());
                        match link.request_in_turn(&request, Some(turn)).await.map_err(error_text)? {
                            Message::Sent { thread_id } => Ok(json!({ "thread_id": thread_id })),
                            other => Err(unexpected(&other)),
                        }
                    };
                    reply(&sink, id, moved.await);
                });
            }
            Command::AnswerLink { server_id, thread_id, approval_id, direction } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let both = match direction.as_deref() {
                    None => None,
                    Some(BOTH_WAYS) => Some(true),
                    Some(ONE_WAY) => Some(false),
                    Some(other) => return self.reply(id, Err(format!("“{other}” isn't a way to link servers."))),
                };
                let ask = both.map(|_| self.asked::<LinkAsk>(&thread_id, &approval_id, LINK_ASK_TOOL));
                if ask.as_ref().is_some_and(Option::is_none) {
                    return self.reply(id, Err("The agent no longer asks to link its server.".to_string()));
                }
                let links = match (ask.flatten(), both) {
                    (Some(ask), Some(both)) => server_links::with_link(self.current_links(), &server_id, &ask.to, both),
                    _ => self.current_links().to_vec(),
                };
                let linked = self.put_links(links);
                let answers: HashMap<String, String> =
                    direction.iter().map(|direction| (DIRECTION.to_string(), direction.clone())).collect();
                let request = Request::Answer { thread_id, approval_id, allow: both.is_some(), answers };
                self.answer_once_linked(id, link, linked, request);
            }
            Command::AnswerMove { server_id, thread_id, approval_id, allow } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let ask = allow.then(|| self.asked::<MoveAsk>(&thread_id, &approval_id, MOVE_ASK_TOOL));
                let links = match ask {
                    Some(None) => return self.reply(id, Err("The agent no longer asks to move.".to_string())),
                    Some(Some(ask)) => self.links_to_move(&server_id, &ask.to),
                    None => self.current_links().to_vec(),
                };
                let linked = self.put_links(links);
                let request = Request::Answer { thread_id, approval_id, allow, answers: HashMap::new() };
                self.answer_once_linked(id, link, linked, request);
            }
            Command::SetComputerUse { server_id, enabled } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let off = (!enabled).then_some(EveryServerSetting::ComputerUse);
                let first = self.leave_all_servers(&server_id, off.as_slice());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request_after(first, &Request::SetComputerUse { enabled }).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::ComputerUseSet { server_id, enabled });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::OpenPrivacySettings { server_id, pane } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let opened = link.request(&Request::OpenPrivacySettings { pane }).await;
                    reply(&sink, id, opened.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetAnswerDialogs { server_id, enabled } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let off = (!enabled).then_some(EveryServerSetting::AnswerDialogs);
                let first = self.leave_all_servers(&server_id, off.as_slice());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request_after(first, &Request::SetAnswerDialogs { enabled }).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::AnswerDialogsSet { server_id, enabled });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetAutoApprove { server_id, enabled } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let off = (!enabled).then_some(EveryServerSetting::AutoApprove);
                let first = self.leave_all_servers(&server_id, off.as_slice());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request_after(first, &Request::SetAutoApprove { enabled }).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::AutoApproveSet { server_id, enabled });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetAutoUpdate { server_id, enabled } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let off = (!enabled).then_some(EveryServerSetting::AutoUpdate);
                let first = self.leave_all_servers(&server_id, off.as_slice());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request_after(first, &Request::SetAutoUpdate { enabled }).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::AutoUpdateSet { server_id, enabled });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::UpdateAgent { server_id, agent } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let started = link.request(&Request::UpdateAgent { agent }).await;
                    reply(&sink, id, started.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::ReleaseFound { version } => {
                self.latest_release = Some(version);
                self.tell_of_release();
                self.reply(id, Ok(json!({})));
            }
            Command::SetBranchInstructions { server_id, instructions } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let instructions = instructions.map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let request = Request::SetBranchInstructions { instructions: instructions.clone() };
                    let set = link.request(&request).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::BranchInstructionsSet { server_id, instructions });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::ResetBranchNames { server_id } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let info = self.server_mut(&server_id).and_then(|server| server.info.as_ref());
                let suffix_off = info.is_some_and(|info| info.branch_instructions.random_suffix == Some(false));
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let mut set = link.request(&Request::SetBranchInstructions { instructions: None }).await;
                    if set.is_ok() {
                        let reset = Input::BranchInstructionsSet { server_id: server_id.clone(), instructions: None };
                        let _ = inputs.send(reset);
                    }
                    if set.is_ok() && suffix_off {
                        set = link.request(&Request::SetRandomBranchSuffix { enabled: true }).await;
                        if set.is_ok() {
                            let _ = inputs.send(Input::RandomBranchSuffixSet { server_id, enabled: true });
                        }
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetRandomBranchSuffix { server_id, enabled } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let set = link.request(&Request::SetRandomBranchSuffix { enabled }).await;
                    if set.is_ok() {
                        let _ = inputs.send(Input::RandomBranchSuffixSet { server_id, enabled });
                    }
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::SetProjectIcon { server_id, project_id, path } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let set = link.request(&Request::SetProjectIcon { project_id, path }).await;
                    reply(&sink, id, set.map(|_| json!({})).map_err(error_text));
                });
            }
            Command::Diff { server_id, project_id, thread_id, scope, path } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                let open = thread_id.as_ref().and_then(|thread_id| self.open.get(thread_id));
                let kept = open.filter(|open| open.left.is_none()).map(|open| open.diff_colours.clone());
                tokio::spawn(async move {
                    let (patch, truncated) = match link.request(&Request::Diff { project_id, thread_id, scope }).await {
                        Ok(Message::Diff { patch, truncated }) => (patch, truncated),
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    // Reading and highlighting a long patch takes a while.
                    diff_colours::behind(move || {
                        let mut files = diff::parse(&patch);
                        if let Some(path) = path {
                            files.retain(|file| file.path == path);
                        }
                        reply(&sink, id, Ok(json!({ "files": files, "truncated": truncated })));
                        let tell = |file, lines| sink(Event::CodeSpans { id, file, lines });
                        diff_colours::colour(files, kept.unwrap_or_default(), diff_colours::threads(), tell);
                    });
                });
            }
            Command::PullRequest { server_id, project_id, thread_id, number, method } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let answer = link.request(&Request::PullRequest { project_id, thread_id, number }).await;
                    let detail = match answer {
                        Ok(Message::PullRequest { pull_request }) => pull_request,
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    // Its Markdown is parsed and its code highlighted.
                    let view = tokio::task::spawn_blocking(move || pull_request::view(&detail, method)).await;
                    reply(&sink, id, view.map(|view| json!(view)).map_err(|error| error.to_string()));
                });
            }
            Command::PullRequestAction { server_id, project_id, thread_id, number, action, method, text } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::PullRequestAction { project_id, thread_id, number, action, method, text };
                    let (title, url, detail) = match link.request(&request).await {
                        Ok(Message::PullRequestDone { title, url, pull_request }) => (title, url, pull_request),
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    let view = tokio::task::spawn_blocking(move || pull_request::view(&detail, method)).await;
                    let answer = view.map(|view| json!({ "title": title, "url": url, "view": view }));
                    reply(&sink, id, answer.map_err(|error| error.to_string()));
                });
            }
            Command::PullRequestEdit { server_id, project_id, thread_id, number, edit, method } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::PullRequestEdit { project_id, thread_id, number, edit };
                    let (title, detail) = match link.request(&request).await {
                        Ok(Message::PullRequestDone { title, pull_request, .. }) => (title, pull_request),
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    let view = tokio::task::spawn_blocking(move || pull_request::view(&detail, method)).await;
                    let answer = view.map(|view| json!({ "title": title, "view": view }));
                    reply(&sink, id, answer.map_err(|error| error.to_string()));
                });
            }
            Command::PullRequests { server_id, project_id, thread_id, state } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let answer = link.request(&Request::PullRequests { project_id, thread_id, state }).await;
                    let answer = match answer {
                        Ok(Message::PullRequests { pull_requests }) => {
                            Ok(json!({ "rows": pull_request::rows(&pull_requests) }))
                        }
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::WorkflowRuns { server_id, project_id, thread_id, workflow, this_branch, state } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::WorkflowRuns { project_id, thread_id, workflow, this_branch, state };
                    let answer = match link.request(&request).await {
                        Ok(Message::WorkflowRuns { total, branch, workflows, runs }) => serde_json::to_value(
                            actions::list(total, branch, &workflows, &runs, motile_protocol::now()),
                        )
                        .map_err(|error| error.to_string()),
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::WorkflowRun { server_id, project_id, thread_id, run_id } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let answer = match link.request(&Request::WorkflowRun { project_id, thread_id, id: run_id }).await {
                        Ok(Message::WorkflowRunDetail { run }) => {
                            Ok(json!({ "page": actions::page(&run, motile_protocol::now()) }))
                        }
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::JobLog { server_id, project_id, thread_id, job_id } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let (steps, log, truncated) =
                        match link.request(&Request::JobLog { project_id, thread_id, job_id }).await {
                            Ok(Message::JobLog { steps, log, truncated }) => (steps, log, truncated),
                            Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                            Err(error) => return reply(&sink, id, Err(error_text(error))),
                        };
                    let steps = tokio::task::spawn_blocking(move || actions::log(&steps, &log)).await;
                    let answer = steps.map(|steps| json!({ "steps": steps, "truncated": truncated }));
                    reply(&sink, id, answer.map_err(|error| error.to_string()));
                });
            }
            Command::WorkflowRunAction { server_id, project_id, thread_id, run_id, action } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::WorkflowRunAction { project_id, thread_id, id: run_id, action };
                    let answer = match link.request(&request).await {
                        Ok(Message::WorkflowRunDetail { run }) => {
                            let page = actions::page(&run, motile_protocol::now());
                            Ok(json!({ "title": actions::done(page.number, action, &page), "page": page }))
                        }
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::LinearIssue { server_id, workspace, issue, comment } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = match comment {
                        Some(body) => Request::LinearComment { workspace, issue, body },
                        None => Request::LinearIssue { workspace, issue },
                    };
                    let detail = match link.request(&request).await {
                        Ok(Message::LinearIssueDetail { detail }) => detail,
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    let page = tokio::task::spawn_blocking(move || linear::page(&detail)).await;
                    reply(&sink, id, page.map(|page| json!({ "page": page })).map_err(|error| error.to_string()));
                });
            }
            Command::LinearIssues { server_id, workspace, team, mine, closed, states, search } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let answer =
                        link.request(&Request::LinearIssues { workspace, team, mine, closed, states, search }).await;
                    let answer = match answer {
                        Ok(Message::LinearIssues { issues }) => Ok(json!({ "groups": linear::groups(&issues) })),
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::RicracIssue { server_id, workspace, issue, comment } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = match comment {
                        Some(body) => Request::RicracComment { workspace, issue, body },
                        None => Request::RicracIssue { workspace, issue },
                    };
                    let detail = match link.request(&request).await {
                        Ok(Message::RicracIssueDetail { detail }) => detail,
                        Ok(other) => return reply(&sink, id, Err(unexpected(&other))),
                        Err(error) => return reply(&sink, id, Err(error_text(error))),
                    };
                    let page = tokio::task::spawn_blocking(move || ricrac::page(&detail)).await;
                    reply(&sink, id, page.map(|page| json!({ "page": page })).map_err(|error| error.to_string()));
                });
            }
            Command::RicracIssues { server_id, workspace, team, mine, closed, states, search } => {
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let answer =
                        link.request(&Request::RicracIssues { workspace, team, mine, closed, states, search }).await;
                    let answer = match answer {
                        Ok(Message::RicracIssues { issues }) => Ok(json!({ "groups": ricrac::groups(&issues) })),
                        Ok(other) => Err(unexpected(&other)),
                        Err(error) => Err(error_text(error)),
                    };
                    reply(&sink, id, answer);
                });
            }
            Command::Usage { bucket_secs, buckets, utc_offset_secs, servers, kept } => {
                let key = usage_key(bucket_secs, buckets, servers.as_ref());
                let window = usage::Window::ending(now(), bucket_secs, buckets, utc_offset_secs);
                if kept {
                    let last: Option<Value> = self.cache.kept(&key);
                    let shown = last.map_or_else(|| serde_json::to_value(usage::loading(&window)), Ok);
                    return self.reply(id, shown.map_err(|error| error.to_string()));
                }
                let mut project_names = HashMap::new();
                let mut server_names = HashMap::new();
                let mut proxied = HashMap::new();
                let (removed, holder) = self.removed_and_holder();
                let removed: Vec<String> = removed
                    .into_iter()
                    .filter(|origin| servers.as_ref().is_none_or(|ids| ids.contains(origin)))
                    .collect();
                for origin in &removed {
                    for project in self.cache.projects(origin) {
                        project_names.insert((origin.clone(), project.id), project.name);
                    }
                    let name = self.servers.iter().find(|server| &server.device.public_key == origin);
                    server_names
                        .insert(origin.clone(), name.map(|server| server.device.name.clone()).unwrap_or_default());
                }
                let holder_link = holder.as_ref().and_then(|holder| self.peers().get(holder).cloned());
                let asked = self
                    .servers
                    .iter()
                    .filter(|server| servers.as_ref().is_none_or(|ids| ids.contains(&server.device.public_key)))
                    .filter(|server| server.info.as_ref().is_some_and(|info| info.protocol >= USAGE_PROTOCOL))
                    .filter(|server| server.status.state == State::Connected);
                let mut links: Vec<(String, Arc<Link>)> = Vec::new();
                for server in asked {
                    let Some(link) = server.link.clone() else { continue };
                    let server_id = server.device.public_key.clone();
                    for (id, name) in
                        self.cache.projects(&server_id).into_iter().map(|p| (p.id, p.name)).chain(chat_names(server))
                    {
                        project_names.insert((server_id.clone(), id), name);
                    }
                    server_names.insert(server_id.clone(), server.device.name.clone());
                    let proxies =
                        server.info.iter().flat_map(|info| &info.agent_accounts).filter(|account| account.gateway);
                    for account in proxies {
                        proxied.insert((server_id.clone(), account.agent, account.name.clone()), account.pin.is_some());
                    }
                    links.push((server_id, link));
                }
                let holder = holder_link.and(holder).filter(|_| !removed.is_empty());
                if let Some(holder) = holder.as_ref().filter(|holder| !links.iter().any(|(id, _)| id == *holder)) {
                    links.extend(self.peers().get(holder).map(|link| (holder.clone(), link.clone())));
                }
                if links.is_empty() {
                    return self.reply(id, Err("None of the servers is connected.".to_string()));
                }
                let mut asked = tokio::task::JoinSet::new();
                let chosen = |server_id: &String| servers.as_ref().is_none_or(|ids| ids.contains(server_id));
                for (server_id, link) in links {
                    // The server that answers for the removed servers counts only its own when it wasn't chosen.
                    let own = chosen(&server_id);
                    let request = Request::Usage {
                        since: window.since,
                        until: window.until,
                        bucket_secs: window.bucket_secs,
                        utc_offset_secs: window.utc_offset_secs,
                        removed: if holder.as_ref() == Some(&server_id) { removed.clone() } else { Vec::new() },
                    };
                    asked.spawn(async move { (server_id, own, link.request(&request).await) });
                }
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let mut spent = Vec::new();
                    let mut failure = None;
                    while let Some(Ok((server_id, own, answer))) = asked.join_next().await {
                        match answer {
                            Ok(Message::Usage { buckets, copies }) => {
                                let of_server = |bucket| usage::Spent { server_id: server_id.clone(), bucket };
                                if own {
                                    spent.extend(buckets.into_iter().map(of_server));
                                }
                                for copy in copies {
                                    let of_origin = |bucket| usage::Spent { server_id: copy.origin.clone(), bucket };
                                    spent.extend(copy.buckets.into_iter().map(of_origin));
                                }
                            }
                            Ok(other) => failure = Some(unexpected(&other)),
                            Err(error) => failure = Some(error_text(error)),
                        }
                    }
                    let answer = match failure {
                        Some(failure) if spent.is_empty() => Err(failure),
                        _ => serde_json::to_value(usage::view(&spent, window, &project_names, &server_names, &proxied))
                            .map_err(|error| error.to_string()),
                    };
                    if let Ok(view) = &answer {
                        let _ = inputs.send(Input::Keep { key, value: view.clone() });
                    }
                    reply(&sink, id, answer);
                });
            }
            Command::Activity { bucket_secs, buckets, utc_offset_secs, servers, kept } => {
                let key = format!(
                    "activity.projects:{}",
                    &usage_key(bucket_secs, buckets, servers.as_ref())["usage:".len()..]
                );
                let window = usage::Window::ending(now(), bucket_secs, buckets, utc_offset_secs);
                let grid = activity::Grid::of(&window, now());
                if kept {
                    let last: Option<Value> = self.cache.kept(&key);
                    let shown = last.map_or_else(|| serde_json::to_value(activity::loading(&window, &grid)), Ok);
                    return self.reply(id, shown.map_err(|error| error.to_string()));
                }
                let mut names = activity::Names::default();
                names.this_device = self.key.public();
                names.devices = self
                    .me
                    .devices
                    .iter()
                    .map(|device| (device.public_key.clone(), (device.name.clone(), device.platform.clone())))
                    .collect();
                let (removed, holder) = self.removed_and_holder();
                let removed: Vec<String> = removed
                    .into_iter()
                    .filter(|origin| servers.as_ref().is_none_or(|ids| ids.contains(origin)))
                    .collect();
                for origin in &removed {
                    names.add_projects(origin, &self.cache.projects(origin));
                    let name = self.servers.iter().find(|server| &server.device.public_key == origin);
                    names
                        .servers
                        .insert(origin.clone(), name.map(|server| server.device.name.clone()).unwrap_or_default());
                }
                let holder_link = holder.as_ref().and_then(|holder| self.peers().get(holder).cloned());
                let asked = self
                    .servers
                    .iter()
                    .filter(|server| servers.as_ref().is_none_or(|ids| ids.contains(&server.device.public_key)))
                    .filter(|server| server.info.as_ref().is_some_and(|info| info.protocol >= ACTIVITY_PROTOCOL))
                    .filter(|server| server.status.state == State::Connected);
                let mut links: Vec<(String, Arc<Link>)> = Vec::new();
                for server in asked {
                    let Some(link) = server.link.clone() else { continue };
                    let server_id = server.device.public_key.clone();
                    names.add_projects(&server_id, &self.cache.projects(&server_id));
                    for (id, name) in chat_names(server) {
                        names.projects.insert((server_id.clone(), id), name);
                    }
                    names.servers.insert(server_id.clone(), server.device.name.clone());
                    links.push((server_id, link));
                }
                let holder = holder_link.and(holder).filter(|_| !removed.is_empty());
                if let Some(holder) = holder.as_ref().filter(|holder| !links.iter().any(|(id, _)| id == *holder)) {
                    links.extend(self.peers().get(holder).map(|link| (holder.clone(), link.clone())));
                }
                if links.is_empty() {
                    let outdated = self.servers.iter().any(|server| {
                        server.status.state == State::Connected
                            && server.info.as_ref().is_some_and(|info| info.protocol < ACTIVITY_PROTOCOL)
                    });
                    let why = if outdated {
                        "Update your servers to see what was done on them."
                    } else {
                        "None of the servers is connected."
                    };
                    return self.reply(id, Err(why.to_string()));
                }
                let every_server = servers.is_none();
                let local: Vec<engaged::Stretch> = self
                    .engagement
                    .open(now())
                    .into_iter()
                    .chain(self.engagement.waiting().iter().cloned())
                    .filter(|stretch| match &servers {
                        None => true,
                        Some(ids) => !stretch.place.project_id.is_empty() && ids.contains(&stretch.place.server_id),
                    })
                    .collect();
                let mut asked = tokio::task::JoinSet::new();
                let chosen = |server_id: &String| servers.as_ref().is_none_or(|ids| ids.contains(server_id));
                for (server_id, link) in links {
                    let own = chosen(&server_id);
                    let request = Request::ActivityReport {
                        since: window.since.min(grid.since),
                        until: window.until,
                        bucket_secs: window.bucket_secs,
                        utc_offset_secs: window.utc_offset_secs,
                        removed: if holder.as_ref() == Some(&server_id) { removed.clone() } else { Vec::new() },
                    };
                    asked.spawn(async move { (server_id, own, link.request(&request).await) });
                }
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                tokio::spawn(async move {
                    let mut done = Vec::new();
                    let mut failure = None;
                    while let Some(Ok((server_id, own, answer))) = asked.join_next().await {
                        match answer {
                            Ok(Message::ActivityReport { report, copies }) => {
                                // A server that wasn't chosen still says which clients it knows.
                                let report = if own {
                                    report
                                } else {
                                    motile_protocol::wire::ActivityReport {
                                        clients: report.clients,
                                        ..Default::default()
                                    }
                                };
                                done.push(activity::Done { server_id, report });
                                for copy in copies {
                                    done.push(activity::Done { server_id: copy.origin, report: copy.report });
                                }
                            }
                            Ok(other) => failure = Some(unexpected(&other)),
                            Err(error) => failure = Some(error_text(error)),
                        }
                    }
                    let answer = match failure {
                        Some(failure) if done.is_empty() => Err(failure),
                        _ => serde_json::to_value(activity::view(&done, window, grid, &names, &local, every_server))
                            .map_err(|error| error.to_string()),
                    };
                    if let Ok(view) = &answer {
                        let _ = inputs.send(Input::Keep { key, value: view.clone() });
                    }
                    reply(&sink, id, answer);
                });
            }
            Command::Limits { kept, servers } => {
                let chosen = self
                    .servers
                    .iter()
                    .filter(|server| !server.removed)
                    .filter(|server| servers.as_ref().is_none_or(|ids| ids.contains(&server.device.public_key)));
                let mut asked = tokio::task::JoinSet::new();
                let mut notes = Vec::new();
                let mut reads = Vec::new();
                let mut proxied: Vec<(String, Agent, String)> = Vec::new();
                let mut account_ids: HashMap<(String, Agent, String), String> = HashMap::new();
                for server in chosen {
                    let Some(info) = server.info.as_ref() else { continue };
                    // The gateway itself answers for the Gateway accounts.
                    if info.agent_accounts.iter().all(|account| account.gateway) {
                        continue;
                    }
                    let name = server.device.name.clone();
                    let server_id = server.device.public_key.clone();
                    for account in &info.agent_accounts {
                        account_ids
                            .insert((server_id.clone(), account.agent, account.name.clone()), account.id.clone());
                    }
                    let proxies = info.agent_accounts.iter().filter(|account| account.gateway);
                    proxied.extend(proxies.map(|account| (server_id.clone(), account.agent, account.name.clone())));
                    if info.protocol < LIMITS_PROTOCOL {
                        notes.push(format!("Update {} to see its limits.", short_name(&name)));
                        continue;
                    }
                    let connected = server.status.state == State::Connected;
                    let Some(link) = server.link.clone().filter(|_| !kept && connected) else {
                        let agents = self.limits_read(&server_id).map(|(_, agents)| agents).unwrap_or_default();
                        reads.extend(agents.into_iter().map(|limits| (server_id.clone(), name.clone(), limits)));
                        continue;
                    };
                    asked.spawn(async move { (server_id, name, link.request(&Request::Limits).await) });
                }
                let kept_accounts =
                    self.gateway.state.as_ref().map(|(_, state)| state.accounts.clone()).unwrap_or_default();
                let gateway_down =
                    matches!(self.gateway.status.state, State::Disconnected | State::Refused | State::Off);
                let gateway_link =
                    self.gateway.link.clone().filter(|_| !kept && !gateway_down && self.gateway_device().is_some());
                let (sink, inputs) = (self.sink.clone(), self.inputs.clone());
                let told = inputs.clone();
                let asked_gateway = tokio::spawn(async move {
                    let link = gateway_link?;
                    let read = tokio::time::timeout(GATEWAY_LIMITS_WAIT, link.manage(Manage::ReadLimits)).await;
                    let state = match read {
                        Ok(Ok(GatewayReply::State { state })) => state,
                        // A gateway from before `ReadLimits`, or one whose accounts were slow to answer.
                        _ => {
                            let kept = tokio::time::timeout(GATEWAY_LIMITS_WAIT, link.manage(Manage::State)).await;
                            let Ok(Ok(GatewayReply::State { state })) = kept else { return None };
                            state
                        }
                    };
                    let accounts = state.accounts.clone();
                    let _ = told.send(Input::Gateway { key: link.key.clone(), event: GatewayEvent::State(state) });
                    Some(accounts)
                });
                tokio::spawn(async move {
                    while let Some(Ok((server_id, server, answer))) = asked.join_next().await {
                        let shown = short_name(&server);
                        let (agents, age_secs) = match answer {
                            Ok(Message::Limits { agents, age_secs }) => (agents, age_secs),
                            Ok(other) => {
                                notes.push(format!("Couldn't read the limits on {shown}. {}", unexpected(&other)));
                                continue;
                            }
                            Err(error) if offline(&error.to_string()) => {
                                notes.push(format!("Couldn't reach {shown}."));
                                continue;
                            }
                            Err(error) => {
                                notes.push(format!("Couldn't read the limits on {shown}. {}", error_text(error)));
                                continue;
                            }
                        };
                        let _ = inputs.send(keep_limits(&server_id, &agents, age_secs));
                        reads.extend(agents.into_iter().map(|limits| (server_id.clone(), server.clone(), limits)));
                    }
                    let accounts = asked_gateway.await.ok().flatten().unwrap_or(kept_accounts);
                    let mut reads: Vec<limits::Read> = reads
                        .into_iter()
                        .map(|(server_id, server, limits)| {
                            let gateway =
                                proxied.contains(&(server_id.clone(), limits.agent, limits.account_name.clone()));
                            let key = (server_id.clone(), limits.agent, limits.account_name.clone());
                            let account_id = account_ids.get(&key).cloned();
                            limits::Read { server_id, server, account_id, limits, gateway }
                        })
                        .collect();
                    reads.sort_by(|a, b| a.server.cmp(&b.server));
                    let sections = limits::sections(reads, &accounts, now());
                    reply(&sink, id, Ok(json!({ "sections": sections, "notes": notes })));
                });
            }
            Command::UseLimitReset { target, reset } => self.use_limit_reset(id, target, reset),
            Command::Markdown { text, memory } => {
                let sink = self.sink.clone();
                tokio::task::spawn_blocking(move || {
                    let blocks = if memory { pull_request::memory_text(&text) } else { pull_request::text(&text) };
                    reply(&sink, id, Ok(json!({ "blocks": blocks })))
                });
            }
            Command::LinePrompt { number, url, head, path, line, code, note } => {
                let prompt = pull_request::line_prompt(number, &url, &head, &path, line, &code, &note);
                self.reply(id, Ok(json!({ "prompt": prompt })));
            }
            Command::File { server_id, project_id, thread_id, path, cached: true, .. } => {
                let key = read_ahead::Key { server_id, project_id, thread_id, path };
                let kept = self.read_ahead.lock().ok().and_then(|kept| kept.get(&key).cloned());
                let answer = kept.map(|read| {
                    json!({
                        "kind": FileKind::Text,
                        "size": read.size,
                        "lines": read.lines,
                        "truncated": read.truncated,
                        "spans": read.spans,
                    })
                });
                self.reply(id, answer.ok_or_else(|| "The file wasn't read ahead.".to_string()));
            }
            Command::File { server_id, project_id, thread_id, path, blob, cached: false } => {
                let shown = shown_file(&self.config.data_dir.join(SHOWN_FILES), &server_id, &path, blob.as_deref());
                // A blob is the same file whenever it is asked for.
                if let Some(kind) = blob.as_ref().and_then(|_| FileKind::shown(&path))
                    && let Ok(kept) = std::fs::metadata(&shown)
                {
                    return self.reply(id, Ok(json!({ "kind": kind, "size": kept.len(), "file": shown })));
                }
                let link = match self.link(&server_id) {
                    Ok(link) => link,
                    Err(error) => return self.reply(id, Err(error)),
                };
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let request = Request::ReadFile { project_id, thread_id, path: path.clone(), blob };
                    let unfinished = shown.with_added_extension(format!("{id}.part"));
                    let read = async {
                        std::fs::create_dir_all(shown.parent().context("Files are kept in a folder.")?)?;
                        link.file(&request, &unfinished, MAX_FILE_BYTES).await
                    };
                    let (kind, size, bytes) = match read.await {
                        Ok(file) => file,
                        Err(error) => {
                            let _ = std::fs::remove_file(&unfinished);
                            return reply(&sink, id, Err(error_text(error)));
                        }
                    };
                    let _ = tokio::task::spawn_blocking(move || match kind {
                        FileKind::Binary => reply(&sink, id, Ok(json!({ "kind": kind, "size": size }))),
                        FileKind::Image | FileKind::Video => {
                            let kept = std::fs::rename(&unfinished, &shown).map_err(|error| error.to_string());
                            reply(&sink, id, kept.map(|_| json!({ "kind": kind, "size": size, "file": shown })));
                        }
                        FileKind::Text => {
                            let truncated = (bytes.len() as u64) < size;
                            let lines = diff::lines_of(&String::from_utf8_lossy(&bytes), truncated);
                            let answer = json!({ "kind": kind, "size": size, "lines": lines, "truncated": truncated });
                            reply(&sink, id, Ok(answer));
                            let lines = diff::highlight_lines(&path, &lines);
                            if lines.iter().any(|spans| !spans.is_empty()) {
                                sink(Event::CodeSpans { id, file: 0, lines });
                            }
                        }
                    })
                    .await;
                });
            }
            Command::Upload { server_id, key, file, poster_of } => self.upload(id, &server_id, key, file, poster_of),
            Command::CancelUpload { key } => {
                if let Some((waiting, upload)) = self.uploads.remove(&key) {
                    upload.abort();
                    self.reply(waiting, Err("The upload was stopped.".to_string()));
                }
                self.reply(id, Ok(json!({})));
            }
            Command::Media { server_id, media_id } => self.find_media(id, &server_id, media_id),
            Command::CancelMedia { media_id } => {
                self.cancel_media(&media_id);
                self.reply(id, Ok(json!({})));
            }
            Command::Storage => {
                let (media, sink, limit) = (self.media.clone(), self.sink.clone(), self.media_limit);
                tokio::task::spawn_blocking(move || {
                    reply(&sink, id, Ok(json!({ "media_bytes": media.size(), "media_limit": limit })));
                });
            }
            Command::ClearMedia => {
                self.media.clear();
                self.reply(id, Ok(json!({})));
            }
            Command::VoiceSet { change } => {
                let before = self.voice.settings.shared();
                self.voice.settings.apply(change);
                self.cache.keep(voice::SETTINGS_KEY, &self.voice.settings);
                self.emit(Event::VoiceSettings { settings: self.voice.settings.clone() });
                let changed: Vec<(String, Value)> =
                    self.voice.settings.shared().into_iter().filter(|shared| !before.contains(shared)).collect();
                if !changed.is_empty() {
                    self.set_preferences(changed);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::VoiceProjectWords { server, project, words } => {
                let request = Request::SetVoiceWords { project_id: project, words };
                self.ask_server(id, &server, request);
            }
            Command::VoiceModelDownload { machine, model } => {
                let action = ModelAction::Download;
                self.voice_model(id, machine, Request::VoiceModel { action, model }, |models, request| {
                    let Request::VoiceModel { model, .. } = request else { return Ok(()) };
                    models.download(&model)
                });
            }
            Command::VoiceModelCancel { machine, model } => {
                let action = ModelAction::Cancel;
                self.voice_model(id, machine, Request::VoiceModel { action, model }, |models, request| {
                    let Request::VoiceModel { model, .. } = request else { return Ok(()) };
                    models.cancel(&model)
                });
            }
            Command::VoiceModelRemove { machine, model } => {
                let action = ModelAction::Remove;
                self.voice_model(id, machine, Request::VoiceModel { action, model }, |models, request| {
                    let Request::VoiceModel { model, .. } = request else { return Ok(()) };
                    models.remove(&model)
                });
            }
            Command::VoiceModelUse { machine, model } => {
                let action = ModelAction::Use;
                self.voice_model(id, machine, Request::VoiceModel { action, model }, |models, request| {
                    let Request::VoiceModel { model, .. } = request else { return Ok(()) };
                    models.use_model(&model)
                });
            }
            Command::VoiceModelUseExisting { machine, path } => {
                self.voice_model(id, machine, Request::VoiceUseExisting { path }, |models, request| {
                    let Request::VoiceUseExisting { path } = request else { return Ok(()) };
                    models.use_existing(&path)
                });
            }
            Command::VoiceModelUnload { machine } => {
                self.voice_model(id, machine, Request::VoiceUnload, |models, _| {
                    models.unload();
                    Ok(())
                });
            }
            Command::VoiceModelSettings { machine, device, idle_unload_secs, streaming } => {
                let request = Request::VoiceModelSettings { device, idle_unload_secs, streaming };
                self.voice_model(id, machine, request, |models, request| {
                    let Request::VoiceModelSettings { device, idle_unload_secs, streaming } = request else {
                        return Ok(());
                    };
                    models.set(device, idle_unload_secs, streaming);
                    Ok(())
                });
            }
            Command::VoiceProviderSet { server, provider, key, model } => {
                self.ask_server(id, &server, Request::VoiceProviderSet { provider, key, model });
            }
            Command::VoiceStart { target, project, sample_rate, raw } => {
                self.start_dictation(id, target, project, sample_rate, raw)
            }
            Command::VoiceProjectWordsGet { server, project } => {
                let words = self.project_words(&server, &project);
                let (told_server, told_project, told) = (server.clone(), project.clone(), words.clone());
                self.emit(Event::VoiceProjectWords { server: told_server, project: told_project, words: told });
                self.reply(id, Ok(json!({ "server": server, "project": project, "words": words })));
            }
            Command::VoiceAudio { session, pcm } => {
                let passed = voice::audio(&self.voice.sessions, &session, &pcm);
                self.reply(id, passed.map(|()| json!({})).map_err(error_text));
            }
            Command::VoiceFinish { session, draft } => {
                let (sessions, settings) = (self.voice.sessions.clone(), self.voice.settings.clone());
                let sink = self.sink.clone();
                tokio::spawn(async move {
                    let phase = |phase| sink(Event::VoicePhase { session: session.clone(), phase });
                    let finished = voice::finish(sessions, session.clone(), settings, draft, phase).await;
                    reply(&sink, id, finished.map(|written| json!(written)).map_err(error_text));
                });
            }
            Command::VoiceCancel { session } => {
                voice::cancel(&self.voice.sessions, &session);
                self.reply(id, Ok(json!({})));
            }
            Command::VoiceSkipCleanup { session } => {
                voice::skip_cleanup(&self.voice.sessions, &session);
                self.reply(id, Ok(json!({})));
            }
            Command::VoicePolish { text, project, draft } => {
                let words = self.voice_words(project.as_ref());
                let writer = self.voice_writer(project.as_ref(), None);
                let (settings, sink) = (self.voice.settings.clone(), self.sink.clone());
                tokio::spawn(async move {
                    let text = voice::polish::polish(&text, &words, settings.remove_fillers);
                    let skip = tokio::sync::Notify::new();
                    let cleaned = voice::clean_up(text, &settings, draft, writer, &skip, || {}).await;
                    reply(&sink, id, Ok(json!(cleaned)));
                });
            }
            Command::VoiceHints { project } => {
                let terms = voice::polish::terms(&self.voice_words(project.as_ref()));
                self.reply(id, Ok(json!({ "terms": terms })));
            }
            Command::ReloadKeybindings => {
                if self.keybindings.reload() {
                    self.emit_keybindings();
                }
                self.reply(id, Ok(json!({})));
            }
            Command::SetKeybinding { command, key, when, replace } => {
                let result = self.keybindings.set(&command, &key, when.as_deref(), replace.as_ref());
                self.keybindings_changed(id, result);
            }
            Command::RemoveKeybinding { rule } => {
                let result = self.keybindings.remove(&rule);
                self.keybindings_changed(id, result);
            }
            Command::ResetKeybinding { command } => {
                let result = self.keybindings.reset(&command);
                self.keybindings_changed(id, result);
            }
            Command::CheckKeybinding { key, when, row } => {
                let check = self.keybindings.check(&key, when.as_deref(), row.as_ref());
                self.reply(id, Ok(check));
            }
            Command::KeybindingsFile => {
                let path = self.keybindings.file().map(|path| json!({ "path": path }));
                self.reply(id, path);
            }
            Command::InView { thread_id, row_ids } => {
                if let Some(open) = self.open.get_mut(&thread_id) {
                    open.in_view = row_ids.into_iter().collect();
                    self.read_ahead(&thread_id);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::Highlight { thread_id, row_ids } => {
                self.highlight(&thread_id, &row_ids);
                self.reply(id, Ok(json!({})));
            }
            Command::Ui { thread_id, row_id, node, event } => {
                self.with_row_programs(&thread_id, &row_id, |programs| programs.event(&row_id, &node, event));
                self.reply(id, Ok(json!({})));
            }
            Command::UiConfirm { thread_id, row_id, call_id, allow } => {
                self.with_row_programs(&thread_id, &row_id, |programs| programs.confirm(&row_id, call_id, allow));
                self.reply(id, Ok(json!({})));
            }
            Command::OpenPage { server_id, bot_id, slug } => {
                self.open_page(&server_id, &bot_id, slug);
                self.reply(id, Ok(json!({})));
            }
            Command::ClosePage { bot_id } => {
                self.pages.retain(|_, page| page.bot_id != bot_id);
                self.reply(id, Ok(json!({})));
            }
            Command::ToggleRow { thread_id, row_id } => {
                let splice = self.open.get_mut(&thread_id).and_then(|open| open.transcript.toggle(&row_id));
                if let Some(splice) = splice {
                    self.emit_rows(&thread_id, false, splice);
                }
                let of_agent = self.open.get_mut(&thread_id).and_then(|open| open.agent.as_mut());
                if let Some(splice) = of_agent.and_then(|(_, transcript)| transcript.toggle(&row_id)) {
                    self.emit_agent_rows(&thread_id, false, splice);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::OpenAgent { thread_id, agent_id } => {
                self.open_agent(&thread_id, &agent_id);
                self.reply(id, Ok(json!({})));
            }
            Command::CloseAgent { thread_id } => {
                if let Some(open) = self.open.get_mut(&thread_id) {
                    open.agent = None;
                }
                self.reply(id, Ok(json!({})));
            }
            Command::KeepPlace { thread_id, agent_id, at } => {
                self.keep_place(thread_id, agent_id, at);
                self.reply(id, Ok(json!({})));
            }
            Command::ListMedia { thread_id, count, again } => {
                let result = self.list_media(&thread_id, count, again);
                self.reply(id, result);
            }
            Command::ListHighlights { thread_id, count } => {
                let result = self.list_highlights(&thread_id, count);
                self.reply(id, result);
            }
            Command::AddHighlight { thread_id, item_id, row_id, text, start } => {
                match self.highlighting(&thread_id, item_id, &row_id, &text, start) {
                    Ok(Some(request)) => self.change_highlights(id, &thread_id, request),
                    Ok(None) => self.reply(id, Ok(json!({}))),
                    Err(error) => self.reply(id, Err(error)),
                }
            }
            Command::RemoveHighlight { thread_id, item_id, highlight_id } => {
                let request = Request::RemoveHighlight { thread_id: thread_id.clone(), item_id, highlight_id };
                self.change_highlights(id, &thread_id, request);
            }
            Command::RevealHighlight { thread_id, item_id, highlight_id } => {
                let highlights = self.open.get(&thread_id).and_then(|open| open.highlights.as_ref());
                let found = highlights.and_then(|highlights| highlights.find(&item_id, &highlight_id));
                if let Some(highlight) = found.map(|(highlight, _)| highlight.clone()) {
                    self.reveal_pointed(&thread_id, &item_id, Pointed::Highlight(highlight));
                }
                self.reply(id, Ok(json!({})));
            }
            Command::HighlightLink { thread_id, item_id, highlight_id } => {
                let link = self.highlight_link(&thread_id, &item_id, &highlight_id);
                self.reply(id, link.map(|link| json!({ "link": link })));
            }
            Command::ViewMedia { thread_id, item, media, again } => {
                let result = self.view_media(&thread_id, item, media, again);
                self.reply(id, result);
            }
            Command::RevealRow { thread_id, item_id, row_id, media } => {
                self.reveal_item(&thread_id, &item_id, Some(row_id), media);
                self.reply(id, Ok(json!({})));
            }
            Command::QuoteLink { server_id, thread_id, item_id, text } => {
                let link = quotes::link(quotes::Kind::Quote, &server_id, &thread_id, &item_id, &text);
                self.reply(
                    id,
                    link.map(|link| json!({ "link": link })).ok_or_else(|| "Select the words to quote.".into()),
                );
            }
            Command::ReplyLink { thread_id, row_id } => {
                let link = self.reply_link(&thread_id, &row_id);
                self.reply(id, link.map(|link| json!({ "link": link })));
            }
            Command::RevealQuote { thread_id, written } => {
                if let Some(pointer) = quotes::pointers(&written).into_iter().next() {
                    let pointed = match pointer.kind {
                        quotes::Kind::Quote => Pointed::Words(pointer.text),
                        quotes::Kind::Reply => Pointed::Reply,
                    };
                    self.reveal_pointed(&thread_id, &pointer.item_id, pointed);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::LoadEarlier { thread_id } => self.load_earlier(&thread_id, Waiting { ids: vec![id], all: false }),
            Command::LoadStart { thread_id } => self.load_start(&thread_id, id),
            Command::LoadGap { thread_id, row_id } => {
                self.load_gap(&thread_id, &row_id);
                self.reply_after_rows(&thread_id, id, Ok(json!({})));
            }
            Command::LeaveToolCall { thread_id, item_id } => {
                if let Some(open) = self.open.get_mut(&thread_id) {
                    open.watched.stop(&item_id);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::LoadToolCall { thread_id, item_id } => {
                self.load_tool_call(&thread_id, &item_id);
                self.reply(id, Ok(json!({})));
            }
            Command::Find { thread_id, query, from, item_id } => {
                self.find(&thread_id, &query, from, item_id);
                self.reply(id, Ok(json!({})));
            }
            Command::FindStep { thread_id, back } => {
                let stepped = self
                    .open
                    .get_mut(&thread_id)
                    .and_then(|open| open.find.as_mut())
                    .is_some_and(|find| find.step(back));
                if stepped {
                    self.emit_found(&thread_id);
                    self.reveal_found(&thread_id);
                }
                self.reply(id, Ok(json!({})));
            }
            Command::FindEnd { thread_id } => {
                if let Some(open) = self.open.get_mut(&thread_id) {
                    open.find = None;
                    if let Some(finding) = open.finding.take() {
                        finding.abort();
                    }
                }
                self.reply(id, Ok(json!({})));
            }
            Command::TrimEarlier { thread_id, keep_rows } => {
                self.trim_earlier(&thread_id, keep_rows);
                self.reply_after_rows(&thread_id, id, Ok(json!({})));
            }
        }
    }

    /// Keeps what was found that still fits the search, and asks the servers again once it has
    /// stayed as it is for a moment: for the sidebar, or with `panel` for the command panel.
    fn search_threads_in(&mut self, panel: bool, query: &str) {
        let query = search::normalized(query);
        let links: Vec<(String, Arc<Link>)> = self
            .servers
            .iter()
            .filter(|server| server.info.as_ref().is_some_and(|info| info.protocol >= SEARCH_PROTOCOL))
            .filter_map(|server| Some((server.device.public_key.clone(), server.link.clone()?)))
            .collect();
        let (removed, holder) = self.removed_and_holder();
        let searched = if panel { &mut self.panel.search } else { &mut self.search };
        if query == searched.query {
            return;
        }
        if let Some(asking) = searched.asking.take() {
            asking.abort();
        }
        search::keep_fitting(&mut searched.found, &query);
        searched.query = query.clone();
        if !search::searchable(&query) || links.is_empty() {
            searched.found.clear();
            return if panel { self.emit_panel() } else { self.emit_search(false) };
        }
        let inputs = self.inputs.clone();
        let asking = tokio::spawn(async move {
            tokio::time::sleep(SEARCH_DELAY).await;
            let mut asked = tokio::task::JoinSet::new();
            for (server_id, link) in links {
                // One server searches its copies of the removed servers' threads too.
                let removed = if holder.as_ref() == Some(&server_id) { removed.clone() } else { Vec::new() };
                let request = Request::SearchThreads { query: query.clone(), limit: search::LIMIT, removed };
                asked.spawn(async move {
                    let answer = tokio::time::timeout(SEARCH_TIMEOUT, link.request(&request)).await;
                    let Ok(Ok(Message::ThreadMatches { matches })) = answer else { return (server_id, Vec::new()) };
                    let found = |thread: ThreadMatch| search::Found {
                        server_id: thread.origin.clone().unwrap_or_else(|| server_id.clone()),
                        asked: server_id.clone(),
                        thread,
                    };
                    let found = matches.into_iter().map(found).collect();
                    (server_id, found)
                });
            }
            while let Some(answer) = asked.join_next().await {
                let (server_id, found) = answer.unwrap_or_default();
                let last = asked.is_empty();
                let _ = inputs.send(Input::Searched { panel, query: query.clone(), asked: server_id, found, last });
            }
        });
        let searched = if panel { &mut self.panel.search } else { &mut self.search };
        searched.asking = Some(asking.abort_handle());
        if !panel {
            self.emit_search(true);
        }
    }

    /// The removed servers, and the connected server that answers for their threads.
    fn removed_and_holder(&self) -> (Vec<String>, Option<String>) {
        let removed: Vec<String> = self
            .servers
            .iter()
            .filter(|server| server.removed)
            .map(|server| server.device.public_key.clone())
            .collect();
        let peers = self.peers();
        let holder = removed
            .iter()
            .find_map(|origin| {
                relay::best_holder(&self.relay.marks, origin).filter(|holder| peers.contains_key(holder))
            })
            .or_else(|| {
                let mut ids: Vec<&String> = peers.keys().collect();
                ids.sort();
                ids.first().map(|id| (*id).clone())
            });
        (removed, holder.filter(|_| !self.servers.iter().all(|server| !server.removed)))
    }

    fn emit_search(&self, searching: bool) {
        let query = &self.search.query;
        let matches = self.search.found.iter().map(|found| search::view(found, query)).collect();
        let chats = self.chats_found(query);
        self.emit(Event::ThreadSearch { query: query.clone(), searching, chats, matches });
    }

    fn keep_place(&mut self, thread_id: String, agent_id: Option<String>, at: Option<ScrollAt>) {
        let open = self.open.get(&thread_id);
        let transcript = match &agent_id {
            None => open.map(|open| &open.transcript),
            Some(agent_id) => open
                .and_then(|open| open.agent.as_ref())
                .filter(|(id, _)| id == agent_id)
                .map(|(_, transcript)| transcript),
        };
        let key = (thread_id, agent_id);
        let Some(at) = at else {
            self.places.remove(&key);
            if key.1.is_none() {
                self.cache.set_place::<Place>(&key.0, None);
            }
            return;
        };
        let Some(transcript) = transcript else { return };
        let row = transcript.rows().iter().find(|row| row.id == at.row_id);
        let Some(item) = row.and_then(|row| transcript.item(&row.item)) else { return };
        let place = Place { item: item.id.clone(), seq: item.seq, at };
        if key.1.is_none() {
            self.cache.set_place(&key.0, Some(&place));
        }
        self.places.insert(key, place);
    }

    fn trim_earlier(&mut self, thread_id: &str, keep_rows: usize) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        save_streamed(&self.cache, thread_id, open);
        let Some(splice) = open.transcript.trim(keep_rows) else { return };
        open.earlier = true;
        let gapped = regap(open);
        for splice in [splice].into_iter().chain(gapped) {
            self.emit_rows(thread_id, false, splice);
        }
    }

    /// Puts the turns before the first row in front of it, from the cache or else from the server,
    /// and then answers the commands waiting.
    fn load_earlier(&mut self, thread_id: &str, waiting: Waiting) {
        while let Some(open) = self.open.get_mut(thread_id).filter(|open| open.earlier) {
            let first = open.transcript.first_seq();
            let page = self.cache.page(thread_id, first);
            if let Some(first) = first.filter(|_| page.items.is_empty() && page.earlier) {
                // The copy has no more before a gap: the turns before the run it holds come from the server.
                let held = first.checked_sub(1).and_then(|last| open.held.range_of(last));
                let seq = held.map_or(first, |range| range.start);
                let stop = open.held.held_below(seq);
                return self.fetch_page(thread_id, PageAt::Before { seq, stop }, waiting);
            }
            open.earlier = page.earlier && !page.items.is_empty();
            let splice =
                open.transcript.prepend(page.items).unwrap_or(Splice { start: 0, remove: 0, rows: Vec::new() });
            let gapped = regap(open);
            for splice in [splice].into_iter().chain(gapped) {
                self.emit_rows(thread_id, false, splice);
            }
            if !waiting.all {
                break;
            }
        }
        for id in waiting.ids {
            self.reply_after_rows(thread_id, id, Ok(json!({})));
        }
    }

    /// Puts the thread's first turns in front of the loaded ones, from the cache or else from the
    /// server, and then answers. An older server sends every turn back to the first instead.
    fn load_start(&mut self, thread_id: &str, id: u64) {
        // What an earlier reveal still waits for from the server doesn't take the view back there.
        if let Some(open) = self.open.get_mut(thread_id) {
            (open.reveal, open.reveal_page) = (None, None);
        }
        let Some(open) = self.open.get(thread_id).filter(|open| open.earlier) else {
            return self.reply_after_rows(thread_id, id, Ok(json!({})));
        };
        let start = Request::History { thread_id: thread_id.to_string(), page: PageAt::Start { stop: None } };
        let refused = self.link(&open.server_id).ok().and_then(|link| link.refuses(&start)).is_some();
        if refused || open.held == Held::default() {
            return self.load_earlier(thread_id, Waiting { ids: vec![id], all: true });
        }
        let Some(open) = self.open.get_mut(thread_id) else { return };
        put_held_before(&self.cache, thread_id, open);
        let started = open.held.contains(0);
        open.earlier = !started;
        let splices: Vec<Splice> = regap(open).into_iter().collect();
        let stop = open.transcript.first_seq();
        for splice in splices {
            self.emit_rows(thread_id, false, splice);
        }
        if started {
            return self.reply_after_rows(thread_id, id, Ok(json!({})));
        }
        self.fetch_page(thread_id, PageAt::Start { stop }, Waiting { ids: vec![id], all: false });
    }

    /// Asks the server for a page of the thread, once however many wait for it.
    fn fetch_page(&mut self, thread_id: &str, at: PageAt, waiting: Waiting) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let key = fetch_key(&at);
        if let Some(fetching) = open.fetching.get_mut(&key) {
            fetching.ids.extend(waiting.ids);
            fetching.all |= waiting.all;
            return;
        }
        open.fetching.insert(key, waiting);
        let server_id = open.server_id.clone();
        let link = match self.link(&server_id) {
            Ok(link) => link,
            Err(error) => return self.page_fetched(thread_id, at, Err(error)),
        };
        let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
        tokio::spawn(async move {
            let request = Request::History { thread_id: thread_id.clone(), page: at.clone() };
            let result = match link.request(&request).await {
                Ok(Message::History { items, from, to }) => Ok((items, from, to)),
                Ok(other) => Err(format!("Your server gave an unexpected answer: {other:?}")),
                Err(error) => Err(error_text(error)),
            };
            let _ = inputs.send(Input::PageFetched { thread_id, at, result });
        });
    }

    /// Keeps a page the server sent and shows its turns among the loaded ones. Without the server,
    /// the turns before a gap show as far as the cache has them.
    fn page_fetched(&mut self, thread_id: &str, at: PageAt, result: Result<(Vec<Item>, u64, u64), String>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let waiting = open.fetching.remove(&fetch_key(&at)).unwrap_or_default();
        let towards_reveal = open.reveal_page.as_ref() == Some(&fetch_key(&at));
        let mut splices = Vec::new();
        let mut page_end = None;
        // Neither the server nor the copy has shown more, and asking again at once wouldn't either.
        let mut stuck = false;
        match result {
            Err(error) => {
                tracing::debug!(thread_id, "couldn't fetch a page of the thread: {error}");
                stuck = true;
                if let PageAt::Before { seq, .. } = at
                    && open.transcript.first_seq() == Some(seq)
                {
                    let page = self.cache.any_page(thread_id, seq);
                    stuck = page.items.is_empty();
                    splices.extend(open.transcript.prepend(page.items));
                }
                if towards_reveal {
                    (open.reveal, open.reveal_page) = (None, None);
                }
            }
            Ok((items, from, to)) => {
                page_end = (!items.is_empty()).then_some(to);
                self.cache.save_items(thread_id, &items.iter().collect::<Vec<_>>(), None);
                self.cache.hold(thread_id, from..to);
                open.held = self.cache.held(thread_id);
                let own: Vec<Item> = items.into_iter().filter(|item| item.parent.is_none()).collect();
                let first = open.transcript.first_seq();
                open.unloaded = without(&open.unloaded, &(from..to));
                match at {
                    // The turns between the page and the loaded ones stay out, behind a gap.
                    PageAt::Around { .. } => {
                        if first.is_none_or(|first| from < first) {
                            open.earlier = from > 0;
                            open.unloaded.extend(first.map(|first| to..first));
                        }
                        open.transcript.place(own);
                    }
                    // With a gap row between the first turns and the loaded ones, as far as the cache has them.
                    PageAt::Start { .. } => {
                        open.earlier = false;
                        put_held_before(&self.cache, thread_id, open);
                    }
                    // A page that isn't next to the loaded turns stays in the cache until they reach it.
                    _ if first.is_some_and(|first| first > to) => {}
                    PageAt::Before { .. } if first.is_none_or(|first| from < first) => {
                        open.earlier = from > 0;
                        open.transcript.place(own);
                    }
                    _ => open.transcript.place(own),
                }
            }
        }
        splices.extend(regap(open));
        splices.push(Splice { start: 0, remove: 0, rows: Vec::new() });
        open.rows_after_reveal = splices;
        let open = self.open.get_mut(thread_id).filter(|_| towards_reveal);
        let reveal = open.and_then(|open| open.reveal_page.take().and(open.reveal.take()));
        if let Some((item_id, pointed)) = reveal {
            let held = |open: &OpenThread| {
                self.cache.item(thread_id, &item_id).is_some_and(|item| open.held.contains(item.seq))
            };
            let reached = self.open.get(thread_id).is_some_and(held);
            // Past what the copy has, and not into more of it, which may be newer than the server's page.
            let next = self.open.get(thread_id).zip(page_end).map(|(open, end)| {
                let from = open.held.range_of(end).map_or(end, |held| held.end);
                (from, open.held.held_after(from.saturating_sub(1)))
            });
            match next.filter(|_| !reached) {
                None => self.reveal_again(thread_id, &item_id, pointed),
                // The page ended in a turn longer than a page, before the item: the next goes on to it.
                Some((from, stop)) if (1..u64::MAX).contains(&from) => {
                    let page = PageAt::After { seq: from - 1, stop };
                    if let Some(open) = self.open.get_mut(thread_id) {
                        (open.reveal, open.reveal_page) = (Some((item_id, pointed)), Some(fetch_key(&page)));
                    }
                    self.fetch_page(thread_id, page, Waiting::default());
                }
                Some(_) => {}
            }
        }
        self.emit_rows_after_reveal(thread_id);
        if towards_reveal {
            self.emit_found(thread_id);
        }
        let before = matches!(at, PageAt::Before { .. });
        if waiting.all && before && !stuck {
            return self.load_earlier(thread_id, waiting);
        }
        let answers = waiting.ids.into_iter().map(|id| answer(id, Ok(json!({})), Some(thread_id.to_string())));
        if !stuck || !before || waiting.all {
            return answers.for_each(|answer| self.emit(answer));
        }
        // A client near its first row asks again as soon as it is answered.
        let (sink, answers) = (self.sink.clone(), answers.collect::<Vec<_>>());
        tokio::spawn(async move {
            tokio::time::sleep(EARLIER_AGAIN).await;
            answers.into_iter().for_each(|answer| sink(answer));
        });
    }

    /// Loads the turns of the gap a gap row shows, a page from each side: from the cache where it
    /// holds them, else from the server.
    fn load_gap(&mut self, thread_id: &str, row_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let Some(gap) =
            open.transcript.gaps().iter().find(|gap| crate::render::rows::gap_row_id(gap) == row_id).cloned()
        else {
            return;
        };
        let mut splices = Vec::new();
        let mut fetch = Vec::new();
        let mut low = gap.start;
        if open.held.contains(gap.start) {
            let run = self.cache.run_after(thread_id, gap.start, gap.end);
            open.unloaded = without(&open.unloaded, &(run.from..run.to));
            open.transcript.place(run.items);
            low = run.to;
        } else {
            let stop = open.held.held_after(gap.start).map_or(gap.end, |start| start.min(gap.end));
            fetch.push(PageAt::After { seq: gap.start.saturating_sub(1), stop: Some(stop) });
        }
        if low < gap.end && open.held.contains(gap.end - 1) {
            let run = self.cache.run_before(thread_id, gap.end, low);
            open.unloaded = without(&open.unloaded, &(run.from..run.to));
            open.transcript.place(run.items);
        } else if low < gap.end {
            let stop =
                open.held.held_below(gap.end).map_or(low.saturating_sub(1), |held| held.max(low.saturating_sub(1)));
            fetch.push(PageAt::Before { seq: gap.end, stop: Some(stop) });
        }
        splices.extend(regap(open));
        for splice in splices {
            self.emit_rows(thread_id, false, splice);
        }
        for at in fetch {
            self.fetch_page(thread_id, at, Waiting::default());
        }
    }

    /// Brings the turns around the item in from the server, and the item into sight once they are
    /// here, with a gap between them and the loaded turns.
    fn fetch_around(&mut self, thread_id: &str, item_id: &str, pointed: Option<Pointed>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let page = PageAt::Around { item_id: item_id.to_string() };
        let finding = matches!(pointed, Some(Pointed::Found));
        (open.reveal, open.reveal_page) = (Some((item_id.to_string(), pointed)), Some(fetch_key(&page)));
        if finding {
            self.emit_found(thread_id);
        }
        let Some(open) = self.open.get(thread_id) else { return };
        if self.is_away(&open.server_id) {
            return self.fetch_copied_around(&open.server_id, thread_id, item_id);
        }
        // A thread with no copy yet records where its copy starts first.
        if !open.live {
            return;
        }
        self.fetch_page(thread_id, page, Waiting::default());
    }

    /// Fetches the whole input and output of a tool call that came cut, or follows one that runs.
    fn load_tool_call(&mut self, thread_id: &str, item_id: &str) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let agent = open.agent.as_ref().and_then(|(_, transcript)| transcript.item(item_id));
        let starting = open.agents.iter().find(|item| item.id == item_id);
        let item = open.transcript.item(item_id).or(agent).or(starting);
        let Some(ItemKind::Tool { call }) = item.map(|item| &item.kind) else { return };
        if call.status == ToolStatus::Running && call.agent.is_none() {
            return self.watch_tool_call(thread_id, item_id);
        }
        if !call.cut || open.watched.follows(item_id) {
            return;
        }
        let key = format!("tool/{item_id}");
        if open.fetching.contains_key(&key) {
            return;
        }
        open.fetching.insert(key, Waiting::default());
        let server_id = open.server_id.clone();
        let link = match self.link(&server_id) {
            Ok(link) => link,
            Err(error) => return self.tool_call_fetched(thread_id, item_id, Err(error)),
        };
        let (inputs, thread_id, item_id) = (self.inputs.clone(), thread_id.to_string(), item_id.to_string());
        tokio::spawn(async move {
            let request = Request::ToolCall { thread_id: thread_id.clone(), item_id: item_id.clone() };
            let result = match link.request(&request).await {
                Ok(Message::Item { item }) => Ok(item),
                Ok(other) => Err(format!("Your server gave an unexpected answer: {other:?}")),
                Err(error) => Err(error_text(error)),
            };
            let _ = inputs.send(Input::ToolCallFetched { thread_id, item_id, result });
        });
    }

    fn watch_tool_call(&mut self, thread_id: &str, item_id: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        if open.watched.0.contains_key(item_id) {
            return;
        }
        let Ok(link) = self.link(&open.server_id.clone()) else { return };
        let (inputs, thread_id, item_id) = (self.inputs.clone(), thread_id.to_string(), item_id.to_string());
        let key = (thread_id.clone(), item_id.clone());
        let task = tokio::spawn(async move {
            let fetched = |item| {
                let (thread_id, item_id) = (thread_id.clone(), item_id.clone());
                let _ = inputs.send(Input::ToolCallFetched { thread_id, item_id, result: Ok(item) });
            };
            loop {
                let mut told = false;
                let watched = link
                    .watch_tool_call(&thread_id, &item_id, |message| match message {
                        Message::Item { item } => {
                            told = true;
                            fetched(item);
                        }
                        Message::ToolOutput { text, .. } => {
                            let (thread_id, item_id) = (thread_id.clone(), item_id.clone());
                            let _ = inputs.send(Input::ToolPrinted { thread_id, item_id, text });
                        }
                        _ => {}
                    })
                    .await;
                if !told {
                    // A server from before calls could be followed.
                    let request = Request::ToolCall { thread_id: thread_id.clone(), item_id: item_id.clone() };
                    if let Ok(Message::Item { item }) = link.request(&request).await {
                        fetched(item);
                    }
                    return;
                }
                if watched.is_ok() {
                    return;
                }
                tokio::time::sleep(WATCH_AGAIN).await;
            }
        });
        let (thread_id, item_id) = key;
        if let Some(open) = self.open.get_mut(&thread_id) {
            open.watched.0.insert(item_id, task.abort_handle());
        }
    }

    fn tool_printed(&mut self, thread_id: &str, item_id: &str, text: &str) {
        let Some(open) = self.open.get(thread_id) else { return };
        let of_agent = open.agent.as_ref().and_then(|(_, transcript)| transcript.item(item_id));
        let Some(mut item) = open.transcript.item(item_id).or(of_agent).cloned() else { return };
        let ItemKind::Tool { call } = &mut item.kind else { return };
        if call.status != ToolStatus::Running {
            return;
        }
        let output = call.output.get_or_insert_default();
        output.push_str(text);
        if output.len() > 2 * PRINTED_KEPT {
            output.drain(..output.ceil_char_boundary(output.len() - PRINTED_KEPT));
        }
        self.show_tool_call(thread_id, item);
    }

    fn tool_call_fetched(&mut self, thread_id: &str, item_id: &str, result: Result<Item, String>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        open.fetching.remove(&format!("tool/{item_id}"));
        let item = match result {
            Ok(item) => item,
            Err(error) => return tracing::debug!(thread_id, item_id, "couldn't fetch a tool call: {error}"),
        };
        self.cache.save_items(thread_id, &[&item], None);
        if let Some(starting) = open.agents.iter_mut().find(|starting| starting.id == item.id) {
            *starting = item.clone();
            if open.agent.as_ref().is_some_and(|(id, _)| *id == item.id) {
                self.open_agent(thread_id, item_id);
            }
        }
        self.show_tool_call(thread_id, item);
    }

    fn show_tool_call(&mut self, thread_id: &str, item: Item) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let of_agent = open.agent.as_mut().filter(|(id, _)| item.parent.as_ref() == Some(id));
        if let Some((_, transcript)) = of_agent {
            let splice = transcript.item(&item.id).is_some().then(|| transcript.upsert(item, false)).flatten();
            if let Some(splice) = splice {
                self.emit_agent_rows(thread_id, false, splice);
            }
            return;
        }
        if open.transcript.item(&item.id).is_none() {
            return;
        }
        if let Some(splice) = open.transcript.upsert(item, false) {
            self.emit_rows(thread_id, false, splice);
        }
    }

    fn out_of_reach(&self, server_id: &str) -> bool {
        self.servers.iter().any(|server| server.device.public_key == server_id && server.out_of_reach)
    }

    /// Tells the client how the server's threads last were, or that they are current again.
    fn reach_changed(&mut self, server_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        let out_of_reach = server.out_of_reach;
        let views = self.thread_views(server_id, server.threads.values().filter(|thread| !is_chat(thread)));
        self.emit(Event::Threads { server_id: server_id.to_string(), threads: views });
        self.emit_bots(server_id);
        self.emit_groups(server_id);
        let open: Vec<(String, bool)> = self
            .open
            .iter()
            .filter(|(_, open)| open.server_id == server_id)
            .map(|(thread_id, open)| (thread_id.clone(), open.live))
            .collect();
        for (thread_id, streamed) in open {
            let Some(activity) = self.last_activity(server_id, &thread_id, streamed) else { continue };
            let Some(open) = self.open.get_mut(&thread_id) else { continue };
            let frozen = open.transcript.freeze(out_of_reach);
            let (queued, event) = activity_changed(&thread_id, &mut open.transcript, activity, out_of_reach);
            for splice in [frozen, queued].into_iter().flatten() {
                self.emit_rows(&thread_id, false, splice);
            }
            self.emit(event);
        }
    }

    /// What the agent was last seen doing, until the server says what it does now. `streamed` when
    /// the thread's stream is caught up, which then has the last word.
    fn last_activity(&self, server_id: &str, thread_id: &str, streamed: bool) -> Option<Activity> {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id)?;
        let thread = server.threads.get(thread_id)?;
        Some(if server.removed {
            Activity::default()
        } else {
            restored_activity(thread, self.cache.activity(thread_id), streamed)
        })
    }

    /// Opens the thread's rows with what the agent does and the agents it started, which come
    /// first so that the client shows them with the rows, not a moment after.
    fn open_thread(&mut self, server_id: &str, thread_id: &str) -> Result<(), String> {
        // A bot's chat taken over by another server keeps its id: what the first server kept open goes.
        if self.open.get(thread_id).is_some_and(|open| open.server_id != server_id) {
            self.open.remove(thread_id);
        }
        if self.followed.get(thread_id).is_some_and(|followed| followed.server_id != server_id) {
            self.followed.remove(thread_id);
        }
        let place = self.opening_place(thread_id).map(|place| place.seq);
        let out_of_reach = self.out_of_reach(server_id);
        if let Some(streamed) = self.open.get(thread_id).map(|open| open.live) {
            let activity = self.last_activity(server_id, thread_id, streamed);
            let open = self.open.get_mut(thread_id).ok_or("The thread closed.")?;
            open.left = None;
            open.transcript.freeze(out_of_reach);
            if let Some(seq) = place.filter(|seq| open.held.contains(*seq)) {
                load_around(&self.cache, thread_id, &mut open.transcript, &mut open.unloaded, &mut open.earlier, seq);
                regap(open);
            }
            let activity =
                activity.map(|activity| activity_changed(thread_id, &mut open.transcript, activity, out_of_reach).1);
            let rows = open.transcript.rows().to_vec();
            let agents = agents_event(thread_id, &open.agents, &open.threads, open.transcript.places());
            let live = open.live;
            if let Some(activity) = activity {
                self.emit(activity);
            }
            self.emit(agents);
            self.emit_opened(thread_id, rows);
            self.emit(Event::Live { thread_id: thread_id.to_string(), live });
            return Ok(());
        }
        let streamed = self.followed.get(thread_id).is_some_and(|followed| followed.live);
        let activity = self.last_activity(server_id, thread_id, streamed);
        let server =
            self.servers.iter().find(|server| server.device.public_key == server_id).ok_or("That server is gone.")?;
        let thread = server.threads.get(thread_id).cloned();
        // A followed thread's stream carries on, and the cache it saves to is where the thread opens from.
        let followed = self.followed.remove(thread_id);
        let (live, copy_from) = followed.map_or((false, None), |mut followed| {
            followed.save(&self.cache, thread_id);
            (followed.live, followed.copy_from)
        });
        let cwd = thread.as_ref().map(|thread| thread.cwd.clone()).unwrap_or_default();
        let link = server.link.clone();
        let removed = server.removed;

        let Page { items, earlier } = self.cache.page(thread_id, None);
        let since = self.cache.synced_rev(thread_id);
        let agents = self.cache.agents(thread_id);
        let threads = self.children_states(server_id, thread_id);
        let Named { models, servers, bots } = self.named();
        let places = Places { models, servers, bots, ..Places::of(server_id, thread.as_ref(), self.server_names()) };
        let mut transcript = Transcript::new(&cwd);
        transcript.hide_changes(self.changes_hidden);
        transcript.set_places(places);
        transcript.set_agents(&agents, &threads);
        transcript.set_chat(self.chat_of(thread_id));
        transcript.set_speaking(self.speaking_in(thread_id));
        transcript.load(items);
        transcript.freeze(out_of_reach);
        let held = self.cache.held(thread_id);
        let mut open = OpenThread {
            server_id: server_id.to_string(),
            transcript,
            agents: agents.clone(),
            threads: threads.clone(),
            agent: None,
            earlier,
            unloaded: Vec::new(),
            copied: None,
            held,
            copy_from,
            reveal: None,
            reveal_page: None,
            rows_after_reveal: Vec::new(),
            fetching: HashMap::new(),
            finding: None,
            live,
            rev: since,
            unrendered: HashSet::new(),
            unsaved: HashSet::new(),
            saved_at: Instant::now(),
            programs: Programs::with_photos(self.photos.get(server_id).unwrap_or(&HashMap::new())),
            in_view: HashSet::new(),
            ui_timers: UiTimers::default(),
            watched: Watched::default(),
            left: None,
            find: None,
            media: ThreadMedia::default(),
            highlights: None,
            diff_colours: Arc::default(),
            agents_sent: None,
            agents_due: false,
        };
        if let Some(seq) = place.filter(|seq| open.held.contains(*seq)) {
            load_around(&self.cache, thread_id, &mut open.transcript, &mut open.unloaded, &mut open.earlier, seq);
        }
        regap(&mut open);
        let activity =
            activity.map(|activity| activity_changed(thread_id, &mut open.transcript, activity, out_of_reach).1);
        let rows = open.transcript.rows().to_vec();
        self.open.insert(thread_id.to_string(), open);
        if let Some(activity) = activity {
            self.emit(activity);
        }
        let open = self.open.get(thread_id).ok_or("The thread closed.")?;
        self.emit(agents_event(thread_id, &agents, &threads, open.transcript.places()));
        self.emit_opened(thread_id, rows);
        if live {
            self.emit(Event::Live { thread_id: thread_id.to_string(), live });
        }
        if let Some(link) = link {
            link.open(thread_id.to_string(), since);
        }
        let behind = thread.as_ref().is_none_or(|thread| since < thread.rev);
        if removed && behind {
            self.open_copy(server_id, thread_id);
        }
        Ok(())
    }

    /// Where the client left the thread. A message still on its way shows at the end, so a thread
    /// with one opens there.
    fn opening_place(&self, thread_id: &str) -> Option<&Place> {
        if self.outbox.messages().iter().any(|message| message.thread_id == thread_id) {
            return None;
        }
        self.places.get(&(thread_id.to_string(), None))
    }

    /// Sends the rows of a thread that opens, those where the client left it first. The programs
    /// that patches build on start first, in the thread's order. Until the rows before the first
    /// piece have come, the client isn't told of turns before them, so that it doesn't ask for those.
    fn emit_opened(&mut self, thread_id: &str, rows: Vec<Row>) {
        self.host_bases(thread_id, &rows);
        let place = self.opening_place(thread_id).and_then(|place| place.among(&rows));
        let anchor = place.and_then(|at| rows.iter().position(|row| row.id == at.row_id));
        let earlier = self.open.get(thread_id).is_some_and(|open| open.earlier);
        let pieces = opening(rows, anchor);
        let last = pieces.len() - 1;
        let before_follow = last > 0 && pieces[last].start == 0;
        for (index, splice) in pieces.into_iter().enumerate() {
            self.emit_rows_telling(thread_id, index == 0, splice, earlier && (index == last || !before_follow));
        }
    }

    /// Keeps the thread open without showing it, and closes the one left longest ago when too many are.
    fn close_thread(&mut self, thread_id: &str) {
        self.with_programs(thread_id, Programs::flush);
        let Some(open) = self.open.get_mut(thread_id) else { return };
        save_streamed(&self.cache, thread_id, open);
        open.left = Some(Instant::now());
        open.highlights = None;
        open.watched = Watched::default();
        open.media = ThreadMedia { retrying: open.media.retrying, ..Default::default() };
        open.diff_colours = Arc::default();
        let left: Vec<(Instant, &String)> =
            self.open.iter().filter_map(|(id, open)| open.left.map(|at| (at, id))).collect();
        if left.len() <= LEFT_OPEN {
            return;
        }
        let Some(oldest) = left.into_iter().min().map(|(_, id)| id.clone()) else { return };
        self.drop_thread(&oldest);
    }

    fn drop_thread(&mut self, thread_id: &str) {
        let Some(mut open) = self.open.remove(thread_id) else { return };
        save_streamed(&self.cache, thread_id, &mut open);
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let active = server.and_then(|server| server.threads.get(thread_id)).is_some_and(follow::is_active);
        if active {
            let working = self.cache.activity(thread_id).is_some_and(|activity| follow::is_working(&activity));
            let mut followed = Followed::new(open.server_id, open.rev, open.live, working);
            followed.copy_from = open.copy_from;
            self.followed.insert(thread_id.to_string(), followed);
            return;
        }
        if let Ok(link) = self.link(&open.server_id) {
            link.close(thread_id);
        }
    }

    fn mark_seen(&mut self, thread_id: &str) {
        self.cache.set_seen(thread_id, now());
        let found = self.servers.iter().find_map(|server| {
            server.threads.get(thread_id).map(|thread| (server.device.public_key.clone(), thread.clone()))
        });
        let Some((server_id, thread)) = found else { return };
        if let Some(bot_id) = bot_of_project(&thread.project_id) {
            return self.emit_bot(&server_id, bot_id);
        }
        if let Some(group_id) = group_of_project(&thread.project_id) {
            return self.emit_group(&server_id, group_id);
        }
        let view = ThreadView { unread: false, ..self.thread_view(&server_id, &thread) };
        self.emit(Event::ThreadUpsert { thread: Box::new(view) });
    }

    // ---- bots ----

    /// The server's bots as the client shows them.
    fn bot_views(&self, server_id: &str) -> Vec<BotView> {
        self.bot_views_where(server_id, |_| true)
    }

    fn bot_views_where(&self, server_id: &str, shown: impl Fn(&Bot) -> bool) -> Vec<BotView> {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
            return Vec::new();
        };
        let holder = server.bots.values().find(|bot| bot.holds_screen).map(|bot| bot.name.as_str());
        let (out_of_reach, seen_at) = (self.out_of_reach(server_id), |bot: &Bot| self.cache.seen_at(&bot.chat_id));
        let family = family_of(&server.threads);
        let view = |bot: &Bot| {
            let mut bot = bot.clone();
            if let Some(link) = &server.link {
                link.changes.apply_rest(&bot.chat_id, &mut bot.asleep_at, &mut bot.position);
            }
            let bot = &bot;
            let view = bots::view(server_id, bot, seen_at(bot), out_of_reach, holder);
            let instructions = server.instructions.get(&bot.id).cloned();
            let goal_shown = bot.goal.as_ref().and_then(|_| {
                let chat = bot.chat();
                let changed = server.link.as_ref().and_then(|link| link.changes.applied(&chat, now()));
                self.goal_shown(&changed.unwrap_or(chat))
            });
            BotView {
                instructions,
                goal_shown,
                ..bots::with_children(view, children_in(&server.threads, &family, &bot.chat_id))
            }
        };
        server.bots.values().filter(|bot| shown(bot)).map(view).collect()
    }

    fn emit_bots(&mut self, server_id: &str) {
        let bots = self.bot_views(server_id);
        for view in &bots {
            self.shown_bots.insert(view.bot.id.clone(), view.clone());
        }
        self.emit(Event::Bots { server_id: server_id.to_string(), bots });
        self.refresh_members();
    }

    fn emit_bot(&mut self, server_id: &str, bot_id: &str) {
        let Some(view) = self.bot_views_where(server_id, |bot| bot.id == bot_id).pop() else { return };
        self.shown_bots.insert(view.bot.id.clone(), view.clone());
        self.emit(Event::BotUpsert { bot: Box::new(view) });
    }

    /// Tells the client of the bots whose views changed since it was last told: their texts of
    /// times, which go on as time passes, and which bot uses the server's screen.
    fn refresh_bots(&mut self, server_id: &str) {
        let views = self.bot_views(server_id);
        for view in bots::changed(&mut self.shown_bots, views) {
            self.emit(Event::BotUpsert { bot: Box::new(view) });
        }
    }

    fn keep_bots(&self, server_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        self.cache.keep(&bots_key(server_id), &server.bots.values().collect::<Vec<_>>());
    }

    fn keep_instructions(&self, server_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        self.cache.keep(&instructions_key(server_id), &server.instructions);
    }

    /// Reads the bot's `AGENTS.md` ahead, so that its settings open with it at once.
    fn read_instructions(&self, server_id: &str, bot_id: &str) {
        let Ok(link) = self.link(server_id) else { return };
        let (inputs, server_id, bot_id) = (self.inputs.clone(), server_id.to_string(), bot_id.to_string());
        tokio::spawn(async move {
            let request = Request::ReadBotFile { bot_id: bot_id.clone(), file: BotFile::Instructions };
            if let Ok(Message::BotFile { text }) = link.request(&request).await {
                let _ = inputs.send(Input::Instructions { server_id, bot_id, text });
            }
        });
    }

    fn instructions_read(&mut self, server_id: &str, bot_id: &str, text: String) {
        let Some(server) = self.server_mut(server_id) else { return };
        if !server.bots.contains_key(bot_id) || server.instructions.get(bot_id) == Some(&text) {
            return;
        }
        server.instructions.insert(bot_id.to_string(), text);
        self.keep_instructions(server_id);
        self.emit_bot(server_id, bot_id);
    }

    fn bot_changed(&mut self, server_id: &str, bot: Bot) {
        self.page_changed(&bot);
        let chat = bot.chat();
        self.cache.upsert_thread(server_id, &chat);
        let Some(server) = self.server_mut(server_id) else { return };
        let (bot_id, chat_id) = (bot.id.clone(), chat.id.clone());
        let new = !server.bots.contains_key(&bot_id);
        // A new bot's instructions are read ahead, and again after a turn, which may have rewritten them.
        let read = server.bots.get(&bot_id).is_none_or(|old| old.turn_ended_at != bot.turn_ended_at);
        // The chips that name it, in whichever thread is open, show its name and face.
        let renamed = server.bots.get(&bot_id).is_none_or(|old| old.name != bot.name || old.face != bot.face);
        server.threads.insert(chat_id.clone(), chat);
        server.bots.insert(bot_id.clone(), bot);
        if read {
            self.read_instructions(server_id, &bot_id);
        }
        if renamed {
            let open: Vec<String> = self.open.keys().cloned().collect();
            open.iter().for_each(|thread_id| self.refresh_places(thread_id));
        }
        self.keep_bots(server_id);
        self.emit_bot(server_id, &bot_id);
        self.refresh_bots(server_id);
        self.refresh_groups(server_id);
        self.refollow(server_id, &chat_id);
        // A bot restored here is no longer offered by the server it came from.
        if new && self.servers.iter().any(|server| server.copied_bots.iter().any(|copied| copied.id == bot_id)) {
            self.emit_servers();
        }
    }

    fn bot_deleted(&mut self, server_id: &str, bot_id: &str) {
        let Some(server) = self.server_mut(server_id) else { return };
        let Some(bot) = server.bots.remove(bot_id) else { return };
        server.threads.remove(&bot.chat_id);
        server.instructions.remove(bot_id);
        self.media.remove(&self.cache.remove_thread(&bot.chat_id));
        self.open.remove(&bot.chat_id);
        self.pages.remove(&bot.chat_id);
        self.followed.remove(&bot.chat_id);
        self.keep_bots(server_id);
        self.keep_instructions(server_id);
        self.shown_bots.remove(bot_id);
        self.emit(Event::BotDeleted { bot_id: bot_id.to_string() });
        self.refresh_bots(server_id);
        self.refresh_groups(server_id);
    }

    // ---- group chats ----

    /// The server's group chats as the client shows them.
    fn group_views(&self, server_id: &str) -> Vec<GroupView> {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else {
            return Vec::new();
        };
        let out_of_reach = self.out_of_reach(server_id);
        let view = |group: &GroupChat| {
            let mut group = group.clone();
            if let Some(link) = &server.link {
                link.changes.apply_rest(&group.chat_id, &mut group.asleep_at, &mut group.position);
            }
            groups::view(server_id, &group, &server.bots, self.cache.seen_at(&group.chat_id), out_of_reach)
        };
        server.groups.values().map(view).collect()
    }

    fn emit_groups(&mut self, server_id: &str) {
        let groups = self.group_views(server_id);
        for view in &groups {
            self.shown_groups.insert(view.group.id.clone(), view.clone());
        }
        self.emit(Event::Groups { server_id: server_id.to_string(), groups });
        self.refresh_members();
    }

    /// Whether the thread is a bot's own chat, not a group chat's.
    fn is_bot_chat(&self, thread_id: &str) -> bool {
        self.servers.iter().any(|server| server.bots.values().any(|bot| bot.chat_id == thread_id))
    }

    /// Whether the thread is a bot's chat, with no members, or a group chat's, with its members.
    fn chat_of(&self, thread_id: &str) -> Option<Vec<MemberView>> {
        if let Some(group) = self.shown_groups.values().find(|view| view.group.chat_id == thread_id) {
            return Some(group.faces.clone());
        }
        self.is_bot_chat(thread_id).then(Vec::new)
    }

    /// In a group chat's thread, the member whose turn runs now, by its bot's id.
    fn speaking_in(&self, thread_id: &str) -> Option<String> {
        let group = &self.shown_groups.values().find(|view| view.group.chat_id == thread_id)?.group;
        group.speaking.clone().filter(|_| group.running)
    }

    /// Shows the open chats as bubbles, the @mentions in group chats of their members as they are
    /// now, and the line of the member whose turn runs.
    fn refresh_members(&mut self) {
        let open: Vec<String> = self.open.keys().cloned().collect();
        for thread_id in open {
            let chat = self.chat_of(&thread_id);
            let speaking = self.speaking_in(&thread_id);
            let Some(open) = self.open.get_mut(&thread_id) else { continue };
            let splices = [open.transcript.set_chat(chat), open.transcript.set_speaking(speaking)];
            for splice in splices.into_iter().flatten() {
                self.emit_rows(&thread_id, false, splice);
            }
        }
    }

    /// Writes the open transcripts' times and the bots' again, on the clock the device shows now.
    fn retime(&mut self) {
        let open: Vec<String> = self.open.keys().cloned().collect();
        for thread_id in open {
            let Some(splice) = self.open.get_mut(&thread_id).and_then(|open| open.transcript.retime()) else {
                continue;
            };
            self.emit_rows(&thread_id, false, splice);
        }
        let servers: Vec<String> = self.servers.iter().map(|server| server.device.public_key.clone()).collect();
        for server_id in servers {
            self.refresh_bots(&server_id);
        }
    }

    fn emit_group(&mut self, server_id: &str, group_id: &str) {
        let Some(view) = self.group_views(server_id).into_iter().find(|view| view.group.id == group_id) else {
            return;
        };
        self.shown_groups.insert(view.group.id.clone(), view.clone());
        self.emit(Event::GroupUpsert { group: Box::new(view) });
        self.refresh_members();
    }

    /// Tells the client of the group chats whose views changed since it was last told, as their
    /// members' faces and names change.
    fn refresh_groups(&mut self, server_id: &str) {
        for view in self.group_views(server_id) {
            if self.shown_groups.get(&view.group.id) == Some(&view) {
                continue;
            }
            self.shown_groups.insert(view.group.id.clone(), view.clone());
            self.emit(Event::GroupUpsert { group: Box::new(view) });
        }
        self.refresh_members();
    }

    fn keep_groups(&self, server_id: &str) {
        let Some(server) = self.servers.iter().find(|server| server.device.public_key == server_id) else { return };
        self.cache.keep(&groups_key(server_id), &server.groups.values().collect::<Vec<_>>());
    }

    fn group_changed(&mut self, server_id: &str, group: GroupChat) {
        let chat = group.chat();
        self.cache.upsert_thread(server_id, &chat);
        let Some(server) = self.server_mut(server_id) else { return };
        let (group_id, chat_id) = (group.id.clone(), chat.id.clone());
        server.threads.insert(chat_id.clone(), chat);
        server.groups.insert(group_id.clone(), group);
        self.keep_groups(server_id);
        self.emit_group(server_id, &group_id);
        self.refollow(server_id, &chat_id);
    }

    fn group_deleted(&mut self, server_id: &str, group_id: &str) {
        let Some(server) = self.server_mut(server_id) else { return };
        let Some(group) = server.groups.remove(group_id) else { return };
        server.threads.remove(&group.chat_id);
        self.media.remove(&self.cache.remove_thread(&group.chat_id));
        self.open.remove(&group.chat_id);
        self.followed.remove(&group.chat_id);
        self.keep_groups(server_id);
        self.shown_groups.remove(group_id);
        self.emit(Event::GroupDeleted { group_id: group_id.to_string() });
    }

    // ---- pages ----

    fn open_page(&mut self, server_id: &str, bot_id: &str, slug: String) {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let Some(chat_id) = server.and_then(|server| server.bots.get(bot_id)).map(|bot| bot.chat_id.clone()) else {
            let message = "That bot is no longer on its server.".to_string();
            return self.emit(Event::PageGone { bot_id: bot_id.to_string(), slug, message });
        };
        let page = OpenPage {
            server_id: server_id.to_string(),
            bot_id: bot_id.to_string(),
            slug,
            version: None,
            programs: Programs::with_photos(self.photos.get(server_id).unwrap_or(&HashMap::new())),
            ui_timers: UiTimers::default(),
        };
        self.pages.insert(chat_id.clone(), page);
        self.fetch_bot_page(&chat_id);
    }

    fn fetch_bot_page(&self, chat_id: &str) {
        let Some(page) = self.pages.get(chat_id) else { return };
        let request = Request::GetPage { bot_id: page.bot_id.clone(), slug: page.slug.clone() };
        let (link, inputs) = (self.link(&page.server_id), self.inputs.clone());
        let (chat_id, slug) = (chat_id.to_string(), page.slug.clone());
        tokio::spawn(async move {
            let answer = match link {
                Ok(link) => link.request(&request).await.map_err(error_text),
                Err(error) => Err(error),
            };
            let result = match answer {
                Ok(Message::PageProgram { page, program, state }) => Ok((page, program, state)),
                Ok(Message::Error { message }) => Err(message),
                Ok(other) => Err(unexpected(&other)),
                Err(error) => Err(error),
            };
            let _ = inputs.send(Input::PageLoaded { chat_id, slug, result });
        });
    }

    /// Runs the page's program that came, from the state it was left in, in place of the version
    /// before.
    fn page_loaded(
        &mut self,
        chat_id: &str,
        slug: &str,
        result: Result<(motile_protocol::wire::Page, String, Value), String>,
    ) {
        let Some(open) = self.pages.get(chat_id).filter(|open| open.slug == slug) else { return };
        let (page, program, state) = match result {
            Ok(loaded) => loaded,
            Err(message) => {
                let bot_id = open.bot_id.clone();
                self.pages.remove(chat_id);
                return self.emit(Event::PageGone { bot_id, slug: slug.to_string(), message });
            }
        };
        if open.version.is_some_and(|version| version >= page.version) {
            return;
        }
        let photos = Programs::with_photos(self.photos.get(&open.server_id).unwrap_or(&HashMap::new()));
        let Some(open) = self.pages.get_mut(chat_id) else { return };
        open.version = Some(page.version);
        open.programs = photos;
        open.ui_timers = UiTimers::default();
        let (server_id, bot_id) = (open.server_id.clone(), open.bot_id.clone());
        self.refresh_page_programs(chat_id);
        let Some(open) = self.pages.get_mut(chat_id) else { return };
        let row_id = pages::row_id(slug);
        let mut rows = [Row {
            id: row_id.clone(),
            item: format!("{}{slug}", pages::PAGE_ITEM),
            nested: false,
            kind: RowKind::Ui { ui: crate::render::openui::UiRow::new(program, true) },
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        }];
        let saved = |_: &str, _: u32| Some(state.clone()).filter(|state| !state.is_null());
        let outs = open.programs.dress(&mut rows, &saved);
        let [Row { kind: RowKind::Ui { ui }, .. }] = rows else { return };
        let view = pages::view(&page, now(), &chrono::Local, crate::render::clock::hour12());
        let chat_id = chat_id.to_string();
        let event =
            Event::Page { server_id, bot_id, chat_id: chat_id.clone(), row_id, page: Box::new(view), ui: Box::new(ui) };
        self.emit(event);
        self.carry_out(&chat_id, outs);
    }

    /// Fetches the open page of the bot again once it is saved anew, and lets it go once deleted.
    fn page_changed(&mut self, bot: &Bot) {
        let Some(open) = self.pages.get(&bot.chat_id) else { return };
        let Some(shown) = open.version else { return };
        match bot.pages.iter().find(|page| page.slug == open.slug) {
            Some(page) if page.version > shown => self.fetch_bot_page(&bot.chat_id),
            Some(_) => {}
            None => {
                let (bot_id, slug) = (open.bot_id.clone(), open.slug.clone());
                self.pages.remove(&bot.chat_id);
                let message = "The bot deleted this page.".to_string();
                self.emit(Event::PageGone { bot_id, slug, message });
            }
        }
    }

    fn with_page_programs(&mut self, chat_id: &str, act: impl FnOnce(&mut Programs) -> Vec<Out>) {
        self.refresh_page_programs(chat_id);
        let Some(open) = self.pages.get_mut(chat_id) else { return };
        let outs = act(&mut open.programs);
        self.carry_out(chat_id, outs);
    }

    /// Tells the page's programs what its server can do and how much its bot may.
    fn refresh_page_programs(&mut self, chat_id: &str) {
        let Some(open) = self.pages.get(chat_id) else { return };
        let server = self.servers.iter().find(|server| server.device.public_key == open.server_id);
        let limited = runs_no_programs(server.and_then(|server| server.info.as_ref()));
        let bot = server.and_then(|server| server.bots.get(&open.bot_id));
        let full_access = bot.is_some_and(|bot| bot.access == Access::Full);
        let Some(open) = self.pages.get_mut(chat_id) else { return };
        open.programs.limited = limited;
        open.programs.full_access = full_access;
    }

    fn highlight(&self, thread_id: &str, row_ids: &[String]) {
        let Some(open) = self.open.get(thread_id) else { return };
        let of_agent = open.agent.iter().flat_map(|(_, transcript)| transcript.unhighlighted(row_ids));
        for Uncoloured { row_id, para, language, code } in
            open.transcript.unhighlighted(row_ids).into_iter().chain(of_agent)
        {
            let (inputs, thread_id) = (self.inputs.clone(), thread_id.to_string());
            tokio::task::spawn_blocking(move || {
                let spans = highlight::highlight(&language, &code);
                let _ = inputs.send(Input::Highlighted { thread_id, row_id, para, code, spans });
            });
        }
    }
}

async fn fetch_media(link: &Link, thread_id: &str, ask: Ask, cwd: String) -> Result<Answer, String> {
    let Ask { at, before, after } = ask;
    let request = Request::ThreadMedia { thread_id: thread_id.to_string(), at, before, after, sent: true };
    match link.request(&request).await.map_err(error_text)? {
        Message::ThreadMedia { total, videos, rev, first, items, found } => {
            let shown = move || items.iter().map(|item| Showing::of(item, &cwd)).collect();
            let items = tokio::task::spawn_blocking(shown).await.map_err(|error| error.to_string())?;
            let (total, videos, first) = (total as usize, videos as usize, first as usize);
            Ok(Answer { total, videos, rev, first, found: found.is_some(), items })
        }
        other => Err(format!("Your server gave an unexpected answer: {other:?}")),
    }
}

/// The thread whose transcript an event is about, which a thread the client left keeps to itself.
fn transcript_of(event: &Event) -> Option<&str> {
    match event {
        Event::Rows { thread_id, .. }
        | Event::Found { thread_id, .. }
        | Event::Reveal { thread_id, .. }
        | Event::Live { thread_id, .. }
        | Event::Agents { thread_id, .. }
        | Event::ThreadMedia { thread_id, .. }
        | Event::ThreadHighlights { thread_id, .. }
        | Event::AgentRows { thread_id, .. }
        | Event::Spans { thread_id, .. }
        | Event::UiPatch { thread_id, .. }
        | Event::UiConfirm { thread_id, .. }
        | Event::Activity { thread_id, .. }
        | Event::ThreadError { thread_id, .. } => Some(thread_id),
        _ => None,
    }
}

/// What the client is told when a thread's activity changes: the rows of the messages that wait
/// for the agent, when those changed, and what the agent is doing.
fn activity_changed(
    thread_id: &str,
    transcript: &mut Transcript,
    activity: Activity,
    out_of_reach: bool,
) -> (Option<Splice>, Event) {
    let queued = transcript.set_activity(&activity, out_of_reach);
    let waiting = activity.approvals.iter().map(|approval| transcript.waiting(approval)).collect();
    let context = activity.context.map(limits::context_fill);
    (queued, Event::Activity { thread_id: thread_id.to_string(), activity, waiting, context, out_of_reach })
}

/// Writes an image among a server's files where the client can read it, and answers with where
/// that is. The same file is written to the same place.
/// Where this device keeps a file it shows of a server's folder, or of one of its blobs.
/// A text file as read ahead: its lines and their highlighting.
fn read_text(path: &str, size: u64, bytes: &[u8]) -> read_ahead::Read {
    let truncated = (bytes.len() as u64) < size;
    let lines = diff::lines_of(&String::from_utf8_lossy(bytes), truncated);
    let spans = diff::highlight_lines(path, &lines);
    read_ahead::Read { size, lines, truncated, spans }
}

fn shown_file(folder: &std::path::Path, server_id: &str, path: &str, blob: Option<&str>) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (server_id, path, blob).hash(&mut hasher);
    let extension = std::path::Path::new(path).extension().and_then(|extension| extension.to_str()).unwrap_or("bin");
    folder.join(format!("{:016x}.{extension}", hasher.finish()))
}

/// Names the project alike on every server that has it, so that a picker lists it once: by its
/// repository's origin, and its folder's name too where its server has more than one clone.
fn project_key(server_id: &str, project: &Project, projects: &[Project]) -> String {
    if project.no_project {
        return "no-project".to_string();
    }
    let Some(origin) = &project.origin else { return format!("{server_id}/{}", project.id) };
    let clones = projects.iter().filter(|other| other.origin.as_ref() == Some(origin)).count();
    if clones > 1 { format!("{origin}#{}", project.name) } else { origin.clone() }
}

pub(crate) fn short_name(name: &str) -> String {
    let short: String = name.chars().take(8).collect();
    short.trim_end().to_string()
}

/// Writes a project's icon where `emit_projects` looks for it, and removes the icons the project
/// had before.
fn save_icon(folder: &std::path::Path, project_id: &str, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)?;
    let unfinished = folder.join(format!("{name}.part"));
    std::fs::write(&unfinished, bytes)?;
    std::fs::rename(&unfinished, folder.join(name))?;
    let older = std::fs::read_dir(folder)?.flatten().filter(|entry| {
        let file = entry.file_name();
        let file = file.to_string_lossy();
        file.starts_with(&format!("{project_id}-")) && file != name
    });
    for entry in older {
        let _ = std::fs::remove_file(entry.path());
    }
    Ok(())
}

/// How the agents the thread's agent started are doing, theirs too: those that work in threads of
/// their own and those that work in its session. `None` when it started none.
/// The threads the thread's agent started, and theirs.
fn descendants_of(threads: &HashMap<String, Thread>, thread_id: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut parents = vec![thread_id.to_string()];
    while let Some(parent) = parents.pop() {
        for child in threads.values().filter(|thread| thread.parent.as_ref().is_some_and(|of| of.thread_id == parent)) {
            if child.id == thread_id || found.contains(&child.id) {
                continue;
            }
            parents.push(child.id.clone());
            found.push(child.id.clone());
        }
    }
    found
}

/// Each thread's children by its id, to find the children of many threads at once.
type Family<'a> = HashMap<&'a str, Vec<&'a Thread>>;

fn family_of(threads: &HashMap<String, Thread>) -> Family<'_> {
    let mut family = Family::new();
    for thread in threads.values() {
        let Some(parent) = &thread.parent else { continue };
        family.entry(parent.thread_id.as_str()).or_default().push(thread);
    }
    family
}

fn children_of<'a>(threads: &'a HashMap<String, Thread>, thread_id: &'a str) -> Option<Children> {
    let of = |parent: &str| -> Vec<&'a Thread> {
        threads.values().filter(|thread| thread.parent.as_ref().is_some_and(|of| of.thread_id == parent)).collect()
    };
    children_with(threads, thread_id, of)
}

fn children_in<'a>(threads: &'a HashMap<String, Thread>, family: &Family<'a>, thread_id: &'a str) -> Option<Children> {
    children_with(threads, thread_id, |parent| family.get(parent).cloned().unwrap_or_default())
}

fn children_with<'a>(
    threads: &'a HashMap<String, Thread>,
    thread_id: &'a str,
    children: impl Fn(&str) -> Vec<&'a Thread>,
) -> Option<Children> {
    let own = threads.get(thread_id).filter(|thread| thread.agents > 0);
    // Each with whether it is a side chat, or works for one: those the user keeps going beside it.
    let mut descendants: Vec<(&Thread, bool)> = Vec::new();
    let mut known: HashSet<&str> = HashSet::new();
    let mut parents = vec![(thread_id, false)];
    while let Some((parent, beside)) = parents.pop() {
        for child in children(parent) {
            if child.id == thread_id || !known.insert(child.id.as_str()) {
                continue;
            }
            let beside = beside || child.side_chat_of().is_some();
            parents.push((child.id.as_str(), beside));
            descendants.push((child, beside));
        }
    }
    if descendants.is_empty() && own.is_none() {
        return None;
    }
    let works = |thread: &Thread| thread.running || thread.monitoring;
    let side_chats_work = descendants.iter().any(|(thread, beside)| *beside && works(thread));
    // A side chat that waits shows on the thread; one that works only keeps the thread working.
    let descendants: Vec<&Thread> = descendants
        .into_iter()
        .filter_map(|(thread, beside)| (!beside || thread.needs_approval).then_some(thread))
        .collect();
    let mut working: Vec<&&Thread> = descendants.iter().filter(|thread| works(thread)).collect();
    working.sort_by(|one, other| one.created_at.total_cmp(&other.created_at));
    let in_session = own.map(|thread| vec![thread.agent; thread.agents as usize]).unwrap_or_default();
    let running = (in_session.len() + working.len()) as u32;
    let running_count = match running {
        0 => None,
        1 => Some("1 agent".to_string()),
        several => Some(format!("{several} agents")),
    };
    let running_text = running_count.as_ref().map(|count| format!("{count} working"));
    let stop_question = match running {
        0 => None,
        1 => Some("Stop 1 Agent?".to_string()),
        several => Some(format!("Stop {several} Agents?")),
    };
    let mut waiting: Vec<&&Thread> = descendants.iter().filter(|thread| thread.needs_approval).collect();
    waiting.sort_by(|one, other| one.updated_at.total_cmp(&other.updated_at));
    let waiting: Vec<WaitingChild> = waiting
        .into_iter()
        .map(|thread| WaitingChild {
            thread_id: thread.id.clone(),
            title: thread.title.clone(),
            ask: thread.asking.unwrap_or(motile_protocol::wire::Ask::Approval),
        })
        .collect();
    let waiting_text = match &waiting[..] {
        [] => None,
        [one] => Some(match one.ask {
            motile_protocol::wire::Ask::Approval => format!("{} needs your approval", one.title),
            motile_protocol::wire::Ask::Question => format!("{} asks a question", one.title),
            motile_protocol::wire::Ask::Plan => format!("{} has a plan for you", one.title),
        }),
        several => Some(format!("{} agents need you", several.len())),
    };
    let working: Vec<Agent> = in_session.into_iter().chain(working.iter().map(|thread| thread.agent)).collect();
    let working = working[..agents::avatars_shown(working.len())].to_vec();
    Some(Children {
        running,
        working,
        waiting,
        waiting_text,
        running_count,
        running_text,
        stop_question,
        side_chats_work,
    })
}

fn agents_event(thread_id: &str, started: &[Item], threads: &HashMap<String, ThreadState>, places: &Places) -> Event {
    let named = |agent: AgentView| AgentView { server: agent.server_id.as_deref().map(|id| places.name(id)), ..agent };
    let agents = agents::listed(started.iter().filter_map(|item| agents::view(item, threads)).map(named));
    Event::Agents { thread_id: thread_id.to_string(), agents }
}

/// Keeps the tool call that started an agent, in the place the thread has it.
fn note_agent(started: &mut Vec<Item>, item: &Item) {
    match started.iter_mut().find(|known| known.id == item.id) {
        Some(known) => *known = item.clone(),
        None => {
            let index = started.partition_point(|known| known.seq <= item.seq);
            started.insert(index, item.clone());
        }
    }
}

fn save_streamed(cache: &Cache, thread_id: &str, open: &mut OpenThread) {
    let unsaved: Vec<Item> = open.unsaved.drain().filter_map(|id| open.transcript.item(&id).cloned()).collect();
    if unsaved.is_empty() {
        return;
    }
    let items: Vec<&Item> = unsaved.iter().collect();
    cache.save_items(thread_id, &items, open.live.then_some(open.rev));
    open.saved_at = Instant::now();
}

/// The server's agents' accounts with what is known of their limits, for choosing where a new
/// thread starts.
fn accounts<'a>(
    server: &Server,
    info: &'a ServerInfo,
    limits: &'a [AgentLimits],
    working: &'a HashMap<String, u32>,
) -> limits::Accounts<'a> {
    limits::Accounts { accounts: &info.agent_accounts, limits, read_at: server.limits_read_at, working }
}

/// How many of the server's threads work now on each of its agents' accounts, by account id. A
/// thread without one works on its agent's first.
fn working(server: &Server, info: &ServerInfo) -> HashMap<String, u32> {
    let mut working: HashMap<String, u32> = HashMap::new();
    for thread in server.threads.values().filter(|thread| thread.running) {
        let first = || info.agent_accounts.iter().find(|account| account.agent == thread.agent);
        let account = match thread.agent_account.as_str() {
            "" => first().map(|account| account.id.clone()),
            id => Some(id.to_string()),
        };
        if let Some(account) = account {
            *working.entry(account).or_default() += 1;
        }
    }
    working
}

/// Names servers and their threads for what the gateway shows.
struct Names<'a>(&'a [Server]);

impl gateway::Naming for Names<'_> {
    fn server(&self, key: &str) -> Option<String> {
        self.0.iter().find(|server| server.device.public_key == key).map(|server| short_name(&server.device.name))
    }

    fn thread(&self, server: &str, thread: &str) -> Option<String> {
        let server = self.0.iter().find(|known| known.device.public_key == server)?;
        server.threads.get(thread).map(|thread| thread.title.clone())
    }
}

fn utc_offset_secs() -> i32 {
    chrono::Local::now().offset().local_minus_utc()
}

/// Tells the servers that one of the gateway's accounts of `agent` was refilled, and keeps what their
/// accounts have used, read again.
async fn tell_gateway_reset(
    servers: Vec<(String, Arc<Link>)>,
    agent: Agent,
    account: Option<String>,
    inputs: tokio::sync::mpsc::UnboundedSender<Input>,
) {
    let request = Request::GatewayLimitReset { agent, account };
    for (server_id, link) in servers {
        match link.request(&request).await {
            Ok(Message::Limits { agents, age_secs }) => {
                let _ = inputs.send(keep_limits(&server_id, &agents, age_secs));
            }
            Ok(_) => {}
            Err(error) => tracing::debug!(server = server_id, "couldn't tell a server of a gateway reset: {error:#}"),
        }
    }
}

fn keep_limits(server_id: &str, agents: &[AgentLimits], age_secs: f64) -> Input {
    Input::Keep { key: format!("limits:{server_id}"), value: json!([now() - age_secs, agents]) }
}

/// Where the usage of a period and of some servers, or all of them, is kept.
fn usage_key(bucket_secs: u32, buckets: u32, servers: Option<&Vec<String>>) -> String {
    let mut servers = servers.cloned().unwrap_or_default();
    servers.sort();
    format!("usage:{bucket_secs}:{buckets}:{}", servers.join(","))
}

/// A server that can't put an update in place itself: from before it could, or one whose program
/// it may not replace.
fn cant_update_itself(error: &str) -> bool {
    error.starts_with(motile_protocol::CANT_REPLACE_PROGRAM) || error.starts_with(crate::link::TOO_OLD_TO_UPDATE)
}

/// The refusal of an update the server can't install itself, with the command that installs it on
/// its machine.
fn update_by_hand(id: u64, name: &str, platform: &str) -> Event {
    let command = motile_protocol::reinstall_command(platform);
    let error = format!(
        "{name} can't install updates by itself. Run this on its machine, as the user the server runs as. From \
         then on it updates itself."
    );
    let install = json!({ "command": command, "spans": highlight::command(command) });
    let value = json!({ "offline": false, "error": error, "install": install });
    Event::Reply { id, ok: false, value, after_rows_of: None }
}

fn reply(sink: &EventSink, id: u64, result: Result<Value, String>) {
    sink(answer(id, result, None));
}

fn answer(id: u64, result: Result<Value, String>, after_rows_of: Option<String>) -> Event {
    let (ok, value) = match result {
        Ok(value) => (true, value),
        Err(error) => (false, json!({ "offline": offline(&error), "error": error })),
    };
    Event::Reply { id, ok, value, after_rows_of }
}

/// What to show before the server answers. A thread whose stream is caught up has its latest
/// activity cached, which the list, a separate stream, may still be behind. Otherwise the cached
/// activity dates from when the thread was last open here, and the thread's flags have the last word.
fn restored_activity(thread: &Thread, cached: Option<Activity>, streamed: bool) -> Activity {
    if streamed {
        return cached.unwrap_or_default();
    }
    if !thread.running && !thread.monitoring {
        return Activity { context: cached.and_then(|cached| cached.context), ..Activity::default() };
    }
    let mut activity = cached.unwrap_or_default();
    activity.running = thread.running;
    activity.monitoring = thread.monitoring;
    if !thread.needs_approval {
        activity.approvals.clear();
    }
    activity
}

/// A thread of a removed server, which nothing works on any more.
fn stopped(thread: Thread) -> Thread {
    Thread {
        running: false,
        monitoring: false,
        needs_approval: false,
        asking: None,
        moving: None,
        agents: 0,
        git_stage: None,
        terminals: Vec::new(),
        dialogs: Vec::new(),
        goal: None,
        ..thread
    }
}

/// The agent, model and account of the settings, as a handoff to them shows them.
fn settings_label(server: Option<&Server>, settings: &RunSettings) -> HandoffLabel {
    let info = server.and_then(|server| server.info.as_ref());
    let (accounts, models) = info.map(|info| (&info.agent_accounts[..], &info.models[..])).unwrap_or_default();
    let (model, account) = (settings.model.clone(), Some(settings.agent_account.as_str()));
    HandoffLabel::new(&motile_protocol::models::handoff_end(accounts, models, settings.agent, model, account))
}

fn view_of(
    server_id: &str,
    thread: &Thread,
    seen_at: Option<f64>,
    children: Option<Children>,
    moved: Option<Moved>,
    out_of_reach: bool,
) -> ThreadView {
    ThreadView {
        moved,
        moving_to: None,
        goal_shown: None,
        out_of_reach,
        read_only: thread.moved_to.is_some(),
        unread: is_unread(thread, seen_at, children.as_ref()),
        woke: thread.woke_at.is_some() && (seen_at.is_none() || after_seen(thread.woke_at, seen_at)),
        section: section_of(thread, children.as_ref(), out_of_reach),
        deleting: false,
        long: thread.is_long(),
        pick: None,
        forks: false,
        merges_into: None,
        thread: thread.clone(),
        server_id: server_id.to_string(),
        children,
    }
}

/// The names of the server's bots and group chats by the projects their turns are counted under.
fn chat_names(server: &Server) -> impl Iterator<Item = (String, String)> + '_ {
    let bots = server.bots.values().map(|bot| (motile_protocol::wire::bot_project_id(&bot.id), bot.name.clone()));
    let groups =
        server.groups.values().map(|group| (motile_protocol::wire::group_project_id(&group.id), group.title.clone()));
    bots.chain(groups)
}

/// Whether the thread has a finished reply a fork can go on from, on a server that knows forks.
fn has_replies_to_fork(server: Option<&Server>, thread: &Thread) -> bool {
    let knows_forks =
        |server: &Server| !server.removed && server.info.as_ref().is_some_and(|info| info.protocol >= FORKS_PROTOCOL);
    server.is_some_and(knows_forks)
        && (thread.turn_ended_at.is_some() || thread.forked_from.is_some())
        && thread.moved_to.is_none()
        && !is_chat(thread)
}

/// A message on its way to the server, which hasn't been sent yet.
fn outgoing(
    server_id: &str,
    thread_id: &str,
    text: String,
    attachments: Vec<String>,
    now: bool,
    shown: Value,
) -> Outgoing {
    Outgoing {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: server_id.to_string(),
        thread_id: thread_id.to_string(),
        new_thread: None,
        text,
        attachments,
        now,
        side_chats: Vec::new(),
        time_zone: crate::outbox::device_time_zone(),
        runs_with: None,
        shown,
        sent_at: motile_protocol::now(),
        tries: 0,
        error: None,
        on_the_way: false,
    }
}

/// A bot's chat, which is never listed as a thread.
pub(crate) fn is_chat(thread: &Thread) -> bool {
    bot_of_project(&thread.project_id).is_some() || group_of_project(&thread.project_id).is_some()
}

/// Where the cache keeps a server's group chats.
fn groups_key(server_id: &str) -> String {
    format!("groups:{server_id}")
}

/// Where the cache keeps a server's bots.
fn bots_key(server_id: &str) -> String {
    format!("bots:{server_id}")
}

/// Where the cache keeps a server's bots' `AGENTS.md`.
fn instructions_key(server_id: &str) -> String {
    format!("instructions:{server_id}")
}

/// Where the cache keeps when the client last had the server connected.
fn seen_key(server_id: &str) -> String {
    format!("seen:{server_id}")
}

fn is_unread(thread: &Thread, seen_at: Option<f64>, children: Option<&Children>) -> bool {
    let agents_work = children.is_some_and(|children| children.running > 0);
    after_seen(thread.turn_ended_at, seen_at) && !thread.running && !thread.monitoring && !agents_work
}

/// A thread the user has read here, which nothing works on or waits in, and nothing has happened
/// in for `after` seconds.
fn archives_itself(thread: &Thread, seen_at: Option<f64>, children: Option<&Children>, after: f64, now: f64) -> bool {
    let listed = thread.archived_at.is_none()
        && thread.snoozed_until.is_none()
        && thread.moving.is_none()
        && thread.moved_to.is_none()
        && thread.side_chat_of().is_none();
    let waits = thread.needs_approval
        || thread.asking.is_some()
        || !thread.dialogs.is_empty()
        || children.is_some_and(|children| !children.waiting.is_empty());
    let idle = thread.agents == 0 && section_of(thread, children, false) == Section::Active;
    let read = seen_at.is_some() && !is_unread(thread, seen_at, children);
    listed && !waits && idle && read && now - quiet_since(thread) >= after
}

/// When something last happened in the thread, or it came back from the archive or a snooze.
fn quiet_since(thread: &Thread) -> f64 {
    thread.updated_at.max(thread.position).max(thread.woke_at.unwrap_or(0.0))
}

fn after_seen(at: Option<f64>, seen_at: Option<f64>) -> bool {
    matches!((at, seen_at), (Some(at), Some(seen)) if at > seen)
}

/// A thread that waits for the user stays among the active ones while its agents work, and so
/// does one whose server is out of reach, as no one knows whether it still works.
fn section_of(thread: &Thread, children: Option<&Children>, out_of_reach: bool) -> Section {
    if thread.archived_at.is_some() {
        return Section::Archived;
    }
    if thread.snoozed_until.is_some() {
        return Section::Snoozed;
    }
    if out_of_reach {
        return Section::Active;
    }
    let waits = thread.needs_approval
        || !thread.dialogs.is_empty()
        || children.is_some_and(|children| !children.waiting.is_empty());
    let works = thread.running
        || thread.monitoring
        || thread.moving.is_some()
        || children.is_some_and(|children| children.running > 0 || children.side_chats_work);
    if works && !waits { Section::Working } else { Section::Active }
}

/// Joins splices that continue one another, as a catch-up's appended items do.
fn merge(splices: Vec<Splice>) -> Vec<Splice> {
    let mut merged: Vec<Splice> = Vec::new();
    for splice in splices {
        match merged.last_mut() {
            Some(last) if splice.remove == 0 && splice.start == last.start + last.rows.len() => {
                last.rows.extend(splice.rows);
            }
            _ => merged.push(splice),
        }
    }
    merged
}

/// What the address a sign-in came back to says. A browser carries the fragment of the page it
/// was sent on from over to that address, and it is no part of the answer.
fn callback_parameters(url: &str) -> HashMap<String, String> {
    let without_fragment = url.split_once('#').map_or(url, |(address, _)| address);
    let query = without_fragment.split_once('?').map(|(_, query)| query).unwrap_or_default();
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), percent_decode(value)))
        .collect()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = (bytes[index] == b'%').then(|| text.get(index + 1..index + 3)).flatten();
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(if bytes[index] == b'+' { b' ' } else { bytes[index] });
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Whether the server can't run programs' tools or keep their state: until its `Welcome` says
/// which protocol it speaks, it is taken for an old one.
fn runs_no_programs(info: Option<&ServerInfo>) -> bool {
    info.is_none_or(|info| info.protocol < UI_PROTOCOL)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use motile_protocol::frame::{read_frame, write_frame};

    use super::*;
    use crate::connection::PathKind;

    #[test]
    fn a_round_of_copying_shows_how_far_it_is_only_once_it_takes_long_and_a_few_times_a_second() {
        let start = Instant::now();
        let mut relay = Relay { quiet_since: Some(start), ..Relay::default() };
        let shown = |relay: &mut Relay, millis: u64| relay.shows_progress(start + Duration::from_millis(millis));
        assert!(!shown(&mut relay, 0));
        assert!(!shown(&mut relay, 2900));
        relay.quiet_since = None;
        assert!(shown(&mut relay, 3000));
        let told = (3001..4000).filter(|millis| shown(&mut relay, *millis)).count();
        assert_eq!(told, 3);
    }

    #[test]
    fn finding_reads_the_loaded_items_over_the_cached_in_order() {
        let item = |id: &str, seq: u64, text: &str| -> Item {
            serde_json::from_value(json!({
                "type": "user", "text": text, "attachments": [], "id": id, "seq": seq, "rev": seq, "created_at": 0.0,
            }))
            .unwrap()
        };
        let cached = vec![item("a", 1, "old"), item("c", 3, "old")];
        let loaded = vec![item("c", 3, "new"), item("b", 2, "new"), item("d", 4, "new")];
        let texts: Vec<(String, String)> = loaded_over_cached(cached, loaded)
            .into_iter()
            .map(|item| match item.kind {
                ItemKind::User { text, .. } => (item.id, text),
                _ => unreachable!(),
            })
            .collect();
        let expected = [("a", "old"), ("b", "new"), ("c", "new"), ("d", "new")];
        assert_eq!(texts, expected.map(|(id, text)| (id.to_string(), text.to_string())));
    }

    #[test]
    fn a_server_shows_the_icon_chosen_for_it_else_the_one_its_machine_says_it_is() {
        let server = |chosen: Option<&str>, detected: Option<&str>| {
            let info = serde_json::from_value(json!({
                "version": "1", "protocol": 1, "hostname": "box", "home": "/", "agents": [], "models": [],
                "machine": { "os": "macOS 27.2", "cores": 10, "memory_total": 1, "icon": detected },
            }));
            Server {
                device: Device {
                    public_key: "s".into(),
                    kind: DeviceKind::Server,
                    name: "studio".into(),
                    platform: "macos".into(),
                    created_at: 0.0,
                    sometimes_off: false,
                    icon: chosen.map(str::to_string),
                },
                removed: false,
                link: None,
                status: Status::default(),
                away_since: None,
                lost_at: None,
                out_of_reach: false,
                info: Some(info.unwrap()),
                limits: Vec::new(),
                limits_read_at: None,
                threads: HashMap::new(),
                bots: HashMap::new(),
                groups: HashMap::new(),
                instructions: HashMap::new(),
                copied_bots: Vec::new(),
            }
        };
        let shown = |server: Server| (server.icon().to_string(), server.detected_icon().to_string());
        assert_eq!(shown(server(None, Some("mac-mini"))), ("mac-mini".into(), "mac-mini".into()));
        assert_eq!(shown(server(Some("laptop"), Some("mac-mini"))), ("laptop".into(), "mac-mini".into()));
        assert_eq!(shown(server(None, None)), ("server".into(), "server".into()));
        assert_eq!(shown(server(Some("toaster"), Some("blender"))), ("server".into(), "server".into()));
    }

    #[test]
    fn an_update_the_server_cant_put_in_place_comes_with_the_command_that_does() {
        let old_server =
            "This server can't replace /usr/local/bin/motile. Run the install command on its machine again.";
        let too_old = "This server is too old to update itself. Run the install command on its machine again.";
        assert!(cant_update_itself(old_server));
        assert!(cant_update_itself(too_old));
        assert!(!cant_update_itself("Agents are still working. Update your server when they have finished."));

        let Event::Reply { ok, value, .. } = update_by_hand(7, "spark", "linux") else { panic!("not a reply") };
        assert!(!ok);
        assert!(value["error"].as_str().unwrap().starts_with("spark can't install updates by itself."));
        assert_eq!(value["install"]["command"], "curl -fsSL https://motile.app/i | sh");
        let Event::Reply { value, .. } = update_by_hand(7, "spark", "windows") else { panic!("not a reply") };
        assert_eq!(value["install"]["command"], "irm https://motile.app/w | iex");
    }

    #[test]
    fn a_project_is_keyed_by_its_origin_and_by_its_name_where_its_server_has_two_clones() {
        let project = |id: &str, name: &str, origin: Option<&str>, no_project: bool| Project {
            id: id.to_string(),
            path: format!("/code/{name}"),
            name: name.to_string(),
            branch: None,
            git: None,
            icon: None,
            worktrees: Vec::new(),
            setup: None,
            no_project,
            origin: origin.map(str::to_string),
            created_at: 0.0,
            voice_words: Vec::new(),
        };
        let projects = [
            project("a", "motile", Some("github.com/o/motile"), false),
            project("b", "api", Some("github.com/o/api"), false),
            project("c", "api-2", Some("github.com/o/api"), false),
            project("d", "notes", None, false),
            project("e", "No project", None, true),
        ];

        let keys: Vec<String> = projects.iter().map(|project| project_key("ymac", project, &projects)).collect();

        assert_eq!(
            keys,
            ["github.com/o/motile", "github.com/o/api#api", "github.com/o/api#api-2", "ymac/d", "no-project"]
        );
    }

    #[test]
    fn a_server_runs_programs_once_it_says_it_speaks_their_protocol() {
        let info = |protocol| ServerInfo {
            protocol,
            ..serde_json::from_value(serde_json::json!({
                "version": "0.1.0", "protocol": 0, "hostname": "box", "home": "/root", "agents": [], "models": [],
            }))
            .unwrap()
        };
        assert!(runs_no_programs(None));
        assert!(runs_no_programs(Some(&info(UI_PROTOCOL - 1))));
        assert!(!runs_no_programs(Some(&info(UI_PROTOCOL))));
    }

    #[test]
    fn a_list_of_changes_updates_the_threads_the_client_had() {
        let at = |id: &str, title: &str, updated_at: f64| Thread {
            id: id.into(),
            title: title.into(),
            updated_at,
            ..thread(false, false, false)
        };
        let had: HashMap<String, Thread> =
            [at("a", "A", 1.0), at("b", "B", 2.0), at("c", "C", 3.0)].into_iter().map(|t| (t.id.clone(), t)).collect();

        let threads = with_changes(Some(&had), vec![at("a", "A again", 4.0), at("d", "D", 0.5)], &["b".into()]);

        let listed: Vec<(&str, &str)> = threads.iter().map(|t| (t.id.as_str(), t.title.as_str())).collect();
        assert_eq!(listed, [("a", "A again"), ("c", "C"), ("d", "D")]);
    }

    /// What a client keeps of the servers, by the core's events.
    #[derive(Default, PartialEq, Debug)]
    struct ServersKept {
        servers: Value,
        backup: Value,
        all_servers: Value,
        links: Value,
    }

    impl ServersKept {
        /// Takes the event in and says its type.
        fn take(&mut self, event: &Event) -> String {
            let mut event = serde_json::to_value(event).unwrap();
            let kind = event["type"].as_str().unwrap().to_string();
            match kind.as_str() {
                "servers" => self.servers = event["servers"].take(),
                "backup" => self.backup = event["backup"].take(),
                "all_servers" => self.all_servers = event["all_servers"].take(),
                "server_links" => self.links = event["links"].take(),
                "server_path" => {
                    let servers = self.servers.as_array_mut().into_iter().flatten();
                    for server in servers.filter(|server| server["id"] == event["server_id"]) {
                        server["path"] = event["path"].clone();
                        server["rtt_ms"] = event["rtt_ms"].clone();
                    }
                }
                _ => {}
            }
            kind
        }
    }

    struct Client {
        core: Core,
        events: mpsc::UnboundedReceiver<Event>,
        kept: ServersKept,
        _folder: tempfile::TempDir,
        _inputs: mpsc::UnboundedReceiver<Input>,
    }

    impl Client {
        /// A client whose servers are known from the cache, each with two accounts whose sessions reset
        /// half an hour past the hour, so that their limits read the same all through a test.
        fn of(ids: &[&str]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (sender, events) = mpsc::unbounded_channel();
            let sink: EventSink = Arc::new(move |event| drop(sender.send(event)));
            let (inputs, received) = mpsc::unbounded_channel();
            let mut core =
                load(offline_config(folder.path().into()), sink, inputs, mpsc::unbounded_channel().0).unwrap();
            let device = |id: &&str| Device {
                public_key: id.to_string(),
                kind: DeviceKind::Server,
                name: id.to_string(),
                platform: "macos".into(),
                created_at: 0.0,
                sometimes_off: *id == "laptop",
                icon: None,
            };
            core.me.devices = ids.iter().map(device).collect();
            core.sync_servers();
            for server in &mut core.servers {
                let account = |id: &str| json!({ "id": id, "agent": "claude", "name": id, "folder": "" });
                let info = json!({
                    "version": "1", "protocol": 1, "hostname": "box", "home": "/", "agents": [],
                    "models": [{ "id": "opus", "name": "Opus", "agent": "claude", "efforts": [], "default_effort": null }],
                    "agent_accounts": [account("work"), account("home")],
                });
                let limits = |id: &str, used: f64, hours: f64| {
                    let window = json!({
                        "label": "Session", "used_percent": used, "warning": false, "window_secs": 18000,
                        "resets_at": now() + hours * 3600.0 + 1830.0,
                    });
                    json!({ "agent": "claude", "account_name": id, "account": null, "plan": "Max", "windows": [window], "error": null })
                };
                server.info = Some(serde_json::from_value(info).unwrap());
                server.limits =
                    serde_json::from_value(json!([limits("work", 20.0, 3.0), limits("home", 30.0, 2.0)])).unwrap();
                server.limits_read_at = Some(now());
            }
            core.emit_servers();
            let mut client = Self { core, events, kept: ServersKept::default(), _folder: folder, _inputs: received };
            client.told();
            client
        }

        fn server(&mut self, id: &str) -> &mut Server {
            self.core.server_mut(id).unwrap()
        }

        /// The types of the events since it was last asked, which it takes in.
        fn told(&mut self) -> Vec<String> {
            std::iter::from_fn(|| self.events.try_recv().ok()).map(|event| self.kept.take(&event)).collect()
        }

        /// What the core tells once the server's link says this.
        fn hears(&mut self, id: &str, state: State, path: Option<PathKind>, rtt_ms: Option<u64>) -> Vec<String> {
            let error = (state == State::Disconnected).then(|| "It stopped answering.".to_string());
            self.core.link_event(id, LinkEvent::Status(Status { state, error, path, rtt_ms }));
            self.told()
        }

        /// What it would keep had it been told all there is of the servers now.
        fn told_anew(&self) -> ServersKept {
            let ShownServers { servers, backup, all_servers, links } =
                self.core.servers_as_shown(&self.core.account_preferences());
            let mut kept = ServersKept::default();
            kept.take(&Event::Servers { servers });
            kept.take(&Event::Backup { backup });
            kept.take(&Event::AllServers { all_servers });
            kept.take(&Event::ServerLinks { links });
            kept
        }
    }

    const ALL_OF_SERVERS: [&str; 4] = ["servers", "backup", "all_servers", "server_links"];

    #[tokio::test]
    async fn another_round_trip_or_path_is_told_alone() {
        let mut client = Client::of(&["studio", "vibe"]);
        client.hears("studio", State::Connected, Some(PathKind::Relay), Some(80));

        client.core.link_event(
            "studio",
            LinkEvent::Status(Status {
                state: State::Connected,
                error: None,
                path: Some(PathKind::Direct),
                rtt_ms: Some(12),
            }),
        );
        let told = client.events.try_recv().unwrap();

        let expected = json!({ "type": "server_path", "server_id": "studio", "path": "direct", "rtt_ms": 12 });
        assert_eq!(serde_json::to_value(told).unwrap(), expected);
        assert!(client.events.try_recv().is_err());
    }

    #[tokio::test]
    async fn what_drifts_between_statuses_comes_with_the_next_one() {
        let mut client = Client::of(&["studio", "vibe"]);
        client.hears("studio", State::Connected, Some(PathKind::Direct), Some(12));
        let hour_passes = |client: &mut Client| {
            let limits = &mut client.server("vibe").limits;
            limits
                .iter_mut()
                .flat_map(|limits| &mut limits.windows)
                .for_each(|window| *window.resets_at.as_mut().unwrap() -= 3600.0);
        };
        let thread_runs_another_model = |client: &mut Client| {
            let mut thread = thread(true, false, false);
            thread.model = Some("claude-opus-4-1".into());
            client.core.link_event("vibe", LinkEvent::List(Message::ThreadUpsert { thread }));
        };
        let account_fills_up = |client: &mut Client| client.server("vibe").limits[1].windows[0].used_percent = 99.0;
        let changes: [&dyn Fn(&mut Client); 3] = [&hour_passes, &thread_runs_another_model, &account_fills_up];
        for (rtt_ms, change) in (20..).step_by(10).zip(changes) {
            change(&mut client);
            client.told();
            let told = client.hears("studio", State::Connected, Some(PathKind::Direct), Some(rtt_ms));
            assert_eq!(told, ALL_OF_SERVERS);
            assert_eq!(client.kept, client.told_anew());
            let told = client.hears("studio", State::Connected, Some(PathKind::Direct), Some(rtt_ms + 1));
            assert_eq!(told, ["server_path"]);
        }
    }

    #[tokio::test]
    async fn a_gateway_accounts_limits_are_the_newest_the_gateway_or_the_server_said() {
        let mut client = Client::of(&["studio"]);
        client.server("studio").info.as_mut().unwrap().agent_accounts[0].gateway = true;
        let read_at = client.server("studio").limits_read_at.unwrap();
        let gateway = json!({
            "version": "1", "capture": { "type": "off" }, "capture_until": null,
            "accounts": [{
                "id": "org", "agent": "claude", "name": "Unbind", "email": null, "plan": "Team", "priority": 0,
                "enabled": true, "status": { "type": "ready" }, "reset_credits": 0, "threads": 0, "next": true,
                "windows": [{ "label": "Session", "used_percent": 0.0, "resets_at": null, "window_secs": 18000 }],
            }],
        });
        client.core.gateway.state = Some(("gateway".into(), serde_json::from_value(gateway).unwrap()));
        let mut shown = |heard_at: f64| {
            client.core.gateway.heard_at = Some(heard_at);
            client.core.emit_changed_servers();
            client.told();
            let server = &client.kept.servers[0];
            ["work", "home"].map(|id| server["account_limits"][id][0]["used"].as_str().unwrap().to_string())
        };

        assert_eq!(shown(read_at + 1.0), ["0%", "30%"]);
        assert_eq!(shown(read_at - 1.0), ["20%", "30%"]);
    }

    #[tokio::test]
    async fn a_client_keeps_the_same_of_the_servers_whichever_way_it_is_told() {
        let mut client = Client::of(&["studio", "laptop"]);
        let direct = Some(PathKind::Direct);
        let statuses = [
            ("studio", State::Connecting, None, None),
            ("studio", State::Connecting, Some(PathKind::Relay), Some(90)),
            ("studio", State::Connected, Some(PathKind::Relay), Some(85)),
            ("laptop", State::Connecting, direct, Some(3)),
            ("laptop", State::Connected, direct, Some(3)),
            ("studio", State::Connected, direct, Some(14)),
            ("studio", State::Connected, direct, Some(15)),
            ("gone", State::Connected, direct, Some(1)),
            ("laptop", State::Off, None, None),
            ("studio", State::Connected, None, None),
            ("studio", State::Connected, direct, Some(15)),
            ("studio", State::Disconnected, None, None),
            ("studio", State::Connecting, None, None),
            ("laptop", State::Connected, direct, Some(4)),
            ("studio", State::Connected, direct, Some(16)),
            ("studio", State::Refused, None, None),
        ];
        let mut alone = 0;
        for (id, state, path, rtt_ms) in statuses {
            alone += client.hears(id, state, path, rtt_ms).iter().filter(|kind| *kind == "server_path").count();
            assert_eq!(client.kept, client.told_anew(), "after {id} was {state:?} over {path:?} in {rtt_ms:?}");
        }
        assert_eq!(alone, 7);
    }

    #[tokio::test]
    async fn a_window_that_opens_later_takes_nothing_from_the_others() {
        let mut client = Client::of(&["studio"]);
        client.hears("studio", State::Connected, Some(PathKind::Direct), Some(12));
        client.server("studio").limits[0].windows[0].used_percent = 50.0;

        client.core.replay();

        assert_eq!(client.told(), Vec::<String>::new());
        assert_eq!(client.hears("studio", State::Connected, Some(PathKind::Direct), Some(13)), ALL_OF_SERVERS);
        assert_eq!(client.kept, client.told_anew());
    }

    #[tokio::test]
    async fn a_dropdown_whose_server_went_away_follows_it_again_with_a_status_of_its_path() {
        let mut client = Client::of(&["studio"]);
        client.hears("studio", State::Connected, Some(PathKind::Direct), Some(12));
        let ended = tokio::spawn(async {});
        client.core.watched_stats.insert("studio".into(), ended.abort_handle());
        ended.await.unwrap();

        let told = client.hears("studio", State::Connected, Some(PathKind::Direct), Some(13));

        assert_eq!(told[..2], ["server_path", "server_stats"]);
    }

    fn offline_config(data_dir: PathBuf) -> Config {
        Config {
            data_dir,
            auth_url: "http://127.0.0.1:9".into(),
            device_name: "test".into(),
            platform: "linux".into(),
            local_only: true,
            direct_addr: None,
            direct_addrs: HashMap::new(),
            media_limit: None,
            client: None,
        }
    }

    #[tokio::test]
    async fn a_window_that_opens_later_is_told_the_account_as_it_is_now() {
        let folder = tempfile::tempdir().unwrap();
        let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
        let sink: EventSink = Arc::new(move |event| {
            let _ = sender.send(event);
        });
        let handle = start(offline_config(folder.path().into()), sink).unwrap();
        handle.send(7, Command::Replay);
        let replayed = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::Replayed { id: 7, events }) = events.recv().await {
                    break events;
                }
            }
        })
        .await
        .unwrap();
        handle.stop();

        let kinds: Vec<String> = replayed
            .iter()
            .map(|event| serde_json::to_value(event).unwrap()["type"].as_str().unwrap().to_string())
            .collect();
        for kind in ["keybindings", "notifications", "account", "preferences", "servers", "outbox", "restored"] {
            assert!(kinds.iter().any(|told| told == kind), "{kind} is missing from {kinds:?}");
        }
        assert_eq!(kinds.last().map(String::as_str), Some("restored"));
        assert!(replayed.iter().all(|event| event.thread_id().is_none()));
    }

    #[test]
    fn a_fragment_on_the_sign_in_callback_is_no_part_of_its_answer() {
        let parameters = callback_parameters("motile://auth?code=abc&state=one%20two#identifier");
        assert_eq!(parameters.get("code").map(String::as_str), Some("abc"));
        assert_eq!(parameters.get("state").map(String::as_str), Some("one two"));
    }

    fn thread(running: bool, monitoring: bool, needs_approval: bool) -> Thread {
        Thread {
            id: "t".into(),
            title: String::new(),
            project_id: "p".into(),
            cwd: "/srv".into(),
            agent: motile_protocol::wire::Agent::Claude,
            agent_account: "claude".into(),
            model: None,
            effort: None,
            access: motile_protocol::wire::Access::Full,
            created_at: 1.0,
            updated_at: 2.0,
            archived_at: None,
            snoozed_until: None,
            woke_at: None,
            position: 1.0,
            working_position: 1.0,
            running,
            monitoring,
            needs_approval,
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
            server_group: None,
            terminals: Vec::new(),
            dialogs: Vec::new(),
            goal: None,
            rev: 3,
        }
    }

    #[test]
    fn only_a_read_idle_thread_quiet_for_long_enough_archives_itself() {
        const DAY: f64 = 86_400.0;
        let now = 10.0 * DAY;
        let quiet = Thread { updated_at: DAY, position: DAY, turn_ended_at: Some(DAY), ..thread(false, false, false) };
        let read = Some(2.0 * DAY);
        let due = |thread: &Thread, seen_at| archives_itself(thread, seen_at, None, 7.0 * DAY, now);

        assert!(due(&quiet, read));
        let with_pull_request = Thread { watching: true, ..quiet.clone() };
        assert!(due(&with_pull_request, read), "a pull request doesn't keep it");
        assert!(!due(&quiet, None), "never opened here");
        assert!(!due(&quiet, Some(0.5 * DAY)), "its last reply is unread");
        assert!(!due(&Thread { updated_at: 4.0 * DAY, ..quiet.clone() }, read), "something happened since");
        assert!(!due(&Thread { position: 4.0 * DAY, ..quiet.clone() }, read), "it came back from the archive");
        assert!(!due(&Thread { snoozed_until: Some(now + DAY), ..quiet.clone() }, read));
        assert!(!due(&Thread { archived_at: Some(DAY), ..quiet.clone() }, read));
        assert!(!due(&Thread { running: true, ..quiet.clone() }, read));
        assert!(!due(&Thread { monitoring: true, ..quiet.clone() }, read));
        assert!(!due(&Thread { needs_approval: true, ..quiet.clone() }, read));
        assert!(!due(&Thread { agents: 1, ..quiet.clone() }, read));
    }

    #[test]
    fn query_values_are_decoded() {
        assert_eq!(percent_decode("a%20b+c%2Fd"), "a b c/d");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn the_agents_strip_counts_the_agents_of_its_session_and_those_with_threads_of_their_own() {
        use motile_protocol::wire::{Agent, ThreadParent};
        let lead = Thread { id: "lead".into(), agents: 2, ..thread(false, false, false) };
        let child = |id: &str, running: bool| Thread {
            id: id.into(),
            agent: Agent::Codex,
            parent: Some(ThreadParent { thread_id: "lead".into(), server: None, tool_id: None, side: false }),
            ..thread(running, false, false)
        };
        let threads: HashMap<String, Thread> = [lead.clone(), child("a", true), child("b", false)]
            .into_iter()
            .map(|thread| (thread.id.clone(), thread))
            .collect();

        let children = children_of(&threads, "lead").unwrap();
        assert_eq!(
            (children.running, children.working, children.running_text.as_deref()),
            (3, vec![Agent::Claude, Agent::Claude, Agent::Codex], Some("3 agents working"))
        );

        let alone: HashMap<String, Thread> = [("lead".to_string(), lead)].into_iter().collect();
        assert_eq!(children_of(&alone, "lead").unwrap().running_text.as_deref(), Some("2 agents working"));
        let rested = Thread { agents: 0, ..thread(false, false, false) };
        assert_eq!(children_of(&[("t".to_string(), rested)].into_iter().collect(), "t"), None);
    }

    #[test]
    fn a_side_chat_keeps_its_thread_working_and_shows_when_it_waits_but_is_none_of_its_agents() {
        use motile_protocol::wire::ThreadParent;
        let side_chat = |running: bool, needs_approval: bool| Thread {
            id: "side".into(),
            parent: Some(ThreadParent { thread_id: "lead".into(), server: None, tool_id: None, side: true }),
            ..thread(running, false, needs_approval)
        };
        let lead = Thread { id: "lead".into(), ..thread(false, false, false) };
        let with = |side_chat: Thread| -> HashMap<String, Thread> {
            [lead.clone(), side_chat].into_iter().map(|thread| (thread.id.clone(), thread)).collect()
        };

        let working = children_of(&with(side_chat(true, false)), "lead").unwrap();
        assert_eq!((working.running, working.stop_question.as_deref(), working.side_chats_work), (0, None, true));
        assert_eq!(section_of(&lead, Some(&working), false), Section::Working);
        assert_eq!(section_of(&lead, Some(&working), true), Section::Active);
        let waiting = children_of(&with(side_chat(false, true)), "lead").unwrap();
        assert_eq!(waiting.waiting.len(), 1);
        assert_eq!(section_of(&lead, Some(&waiting), false), Section::Active);
        let resting = children_of(&with(side_chat(false, false)), "lead").unwrap();
        assert_eq!(section_of(&lead, Some(&resting), false), Section::Active);
    }

    #[test]
    fn a_moving_thread_says_where_it_goes_and_counts_as_working() {
        let shown = |under_way| {
            let moving = Some(motile_protocol::wire::Moving { to: "w".into(), under_way });
            let thread = Thread { moving, ..thread(false, false, false) };
            let label = MovingTo::of(&thread, |_| "workshop".into()).unwrap().label;
            (label, section_of(&thread, None, false))
        };
        assert_eq!(shown(false), ("Moving to workshop once this turn ends".into(), Section::Working));
        assert_eq!(shown(true), ("Moving to workshop".into(), Section::Working));
    }

    #[test]
    fn deleting_a_thread_deletes_the_threads_its_agents_started_and_theirs() {
        use motile_protocol::wire::ThreadParent;
        let started_by = |id: &str, parent: &str| Thread {
            id: id.into(),
            parent: Some(ThreadParent { thread_id: parent.into(), server: None, tool_id: None, side: false }),
            ..thread(false, false, false)
        };
        let lead = Thread { id: "lead".into(), ..thread(false, false, false) };
        let other = Thread { id: "other".into(), ..thread(false, false, false) };
        let threads: HashMap<String, Thread> =
            [lead, other, started_by("a", "lead"), started_by("b", "a"), started_by("c", "other")]
                .into_iter()
                .map(|thread| (thread.id.clone(), thread))
                .collect();

        let mut found = descendants_of(&threads, "lead");
        found.sort();
        assert_eq!(found, vec!["a", "b"]);
        assert!(descendants_of(&threads, "b").is_empty());
    }

    fn approval() -> motile_protocol::wire::Approval {
        motile_protocol::wire::Approval { id: "a".into(), tool_name: "Bash".into(), input: "{}".into() }
    }

    #[test]
    fn an_idle_thread_restores_only_how_full_its_context_is() {
        let context = Some(motile_protocol::wire::ContextUsed { tokens: 15_040, window: Some(258_400) });
        let cached = Activity { running: true, started_at: Some(5.0), context, ..Activity::default() };
        assert_eq!(
            restored_activity(&thread(false, false, false), Some(cached), false),
            Activity { context, ..Activity::default() }
        );
    }

    #[test]
    fn a_working_thread_restores_its_start_and_the_approval_still_waiting() {
        let cached =
            Activity { running: true, started_at: Some(5.0), approvals: vec![approval()], ..Activity::default() };
        let restored = restored_activity(&thread(true, false, true), Some(cached.clone()), false);
        assert_eq!(restored, cached);
    }

    #[test]
    fn a_caught_up_stream_that_saw_the_turn_end_outweighs_a_list_still_saying_it_runs() {
        let ended = Activity {
            context: Some(motile_protocol::wire::ContextUsed { tokens: 9, window: None }),
            ..Activity::default()
        };
        assert_eq!(restored_activity(&thread(true, false, false), Some(ended.clone()), true), ended);
    }

    #[test]
    fn an_approval_answered_since_no_longer_waits() {
        let cached = Activity { running: true, approvals: vec![approval()], ..Activity::default() };
        assert!(restored_activity(&thread(true, false, false), Some(cached), false).approvals.is_empty());
    }

    #[test]
    fn a_thread_opens_where_it_was_left_with_the_turns_around_it_and_a_gap_to_its_last() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let kind = |seq: u64| match seq % 3 {
            0 => ItemKind::User {
                text: format!("message {seq}"),
                attachments: Vec::new(),
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            },
            1 => ItemKind::Assistant { text: format!("reply {seq}") },
            _ => ItemKind::TurnEnd { summary: Default::default() },
        };
        let items: Vec<Item> = (0..600)
            .map(|seq| Item {
                id: format!("i{seq}"),
                seq,
                rev: seq + 1,
                created_at: 0.0,
                media: Vec::new(),
                files: Vec::new(),
                parent: None,
                actor: Default::default(),
                ui: Default::default(),
                highlights: Vec::new(),
                kind: kind(seq),
            })
            .collect();
        cache.save_items("t", &items.iter().collect::<Vec<_>>(), None);
        let Page { items: newest, mut earlier } = cache.page("t", None);
        let mut transcript = Transcript::new("/srv");
        transcript.load(newest);
        let row_of = |transcript: &Transcript, item: &str| {
            transcript.rows().iter().find(|row| row.item == item).map(|row| row.id.clone())
        };
        assert_eq!(row_of(&transcript, "i201"), None);
        let mut unloaded = Vec::new();

        load_around(&cache, "t", &mut transcript, &mut unloaded, &mut earlier, 201);
        transcript.set_gaps(unloaded.clone());

        let row_id = row_of(&transcript, "i201").unwrap();
        let place = Place { at: ScrollAt { row_id: row_id.clone(), delta: 40.0 }, item: "i201".into(), seq: 201 };
        assert_eq!(place.among(transcript.rows()), Some(place.at.clone()));
        let gone = Place { at: ScrollAt { row_id: "i201/gone".into(), delta: 40.0 }, ..place };
        assert_eq!(gone.among(transcript.rows()), Some(ScrollAt { row_id, delta: 0.0 }));
        assert!(earlier);
        let loaded = |seq: u64| transcript.item(&format!("i{seq}")).is_some();
        assert!(!loaded(50) && loaded(51) && loaded(353) && !loaded(354) && !loaded(449) && loaded(450));
        assert_eq!((unloaded.len(), unloaded.first()), (1, Some(&(354..450))));
    }

    #[test]
    fn an_opening_thread_sends_the_rows_where_it_was_left_first_and_the_others_around_them() {
        let row = |index: usize| Row {
            id: format!("r{index}"),
            item: format!("i{index}"),
            nested: false,
            kind: RowKind::Gap,
            after: None,
            bubble: None,
            under_line: false,
            in_fold: false,
            gap_below: false,
            apart: false,
            under_bubble: false,
            at_name: None,
        };
        let rows: Vec<Row> = (0..500).map(row).collect();
        let ids = |rows: &[Row]| rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();

        for anchor in [None, Some(300), Some(495), Some(10), Some(0)] {
            let splices = opening(rows.clone(), anchor);

            let first = ids(&splices[0].rows);
            assert_eq!(
                first.len(),
                OPENING_ROWS.min(rows.len() - anchor.map_or(0, |at| at.saturating_sub(OPENING_ROWS_ABOVE)))
            );
            match anchor {
                Some(anchor) => {
                    assert!(first.iter().take(OPENING_ROWS_ABOVE + 1).any(|id| *id == format!("r{anchor}")))
                }
                None => assert_eq!(first.last(), Some(&"r499".to_string())),
            }
            let mut shown: Vec<Row> = Vec::new();
            for Splice { start, remove, rows } in splices {
                assert!(rows.len() <= ROWS_AT_ONCE.max(OPENING_ROWS));
                shown.splice(start..start + remove, rows);
            }
            assert_eq!(ids(&shown), ids(&rows));
        }
        assert_eq!(opening(Vec::new(), None).len(), 1);
    }

    #[test]
    fn a_monitoring_thread_never_opened_here_restores_from_its_flags() {
        let restored = restored_activity(&thread(false, true, false), None, false);
        assert_eq!(restored, Activity { monitoring: true, ..Activity::default() });
    }

    #[test]
    fn the_thread_list_finds_the_same_children_as_one_thread_does() {
        use motile_protocol::wire::ThreadParent;
        let started_by = |id: &str, parent: &str, running: bool, side: bool| Thread {
            id: id.into(),
            parent: Some(ThreadParent { thread_id: parent.into(), server: None, tool_id: None, side }),
            ..thread(running, false, id == "waits")
        };
        let lead = Thread { id: "lead".into(), agents: 1, ..thread(false, false, false) };
        let threads: HashMap<String, Thread> = [
            lead,
            started_by("a", "lead", true, false),
            started_by("b", "a", true, false),
            started_by("waits", "b", false, false),
            started_by("side", "lead", true, true),
            started_by("loop", "loop2", false, false),
            started_by("loop2", "loop", true, false),
        ]
        .into_iter()
        .map(|thread| (thread.id.clone(), thread))
        .collect();

        let family = family_of(&threads);
        for id in threads.keys() {
            assert_eq!(children_in(&threads, &family, id), children_of(&threads, id), "{id}");
        }
        let lead = children_in(&threads, &family, "lead").unwrap();
        assert_eq!((lead.running, lead.waiting.len(), lead.side_chats_work), (3, 1, true));
        assert_eq!(children_in(&threads, &family, "loop").unwrap().running, 1);
    }

    #[tokio::test]
    async fn a_thread_the_client_leaves_forgets_the_colours_of_its_diffs() {
        let folder = tempfile::tempdir().unwrap();
        let config = offline_config(folder.path().into());
        Cache::open(&folder.path().join("cache.sqlite")).unwrap().set_account(&account(&[("s", "box")]));
        let ((inputs, _inputs), (events, _events)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        let mut core = load(config, Arc::new(|_| {}), inputs, events).unwrap();
        core.sync_servers();
        core.open_thread("s", "t").unwrap();
        let kept = Arc::downgrade(&core.open["t"].diff_colours);
        assert!(kept.upgrade().is_some());
        core.close_thread("t");
        assert!(core.open.contains_key("t") && kept.upgrade().is_none());
    }

    #[tokio::test]
    async fn a_message_found_in_a_copy_is_shown_there_and_never_kept_while_its_server_is_away() {
        let folder = tempfile::tempdir().unwrap();
        let entry = |seq: u64, kind: ItemKind| Item {
            id: format!("i{seq}"),
            seq,
            rev: seq + 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind,
        };
        let entries: Vec<Item> = (0..300)
            .map(|seq| match seq % 2 {
                0 => entry(seq, ItemKind::Assistant { text: format!("The needle is in reply {seq}.") }),
                _ => entry(seq, ItemKind::TurnEnd { summary: Default::default() }),
            })
            .collect();
        {
            let cache = Cache::open(&folder.path().join("cache.sqlite")).unwrap();
            cache.set_account(&account(&[("s", "box")]));
            cache.start_copy("t", 290);
            cache.save_items("t", &entries[290..].iter().collect::<Vec<_>>(), Some(300));
        }
        let (sender, mut events) = mpsc::unbounded_channel();
        let sink: EventSink = Arc::new(move |event| drop(sender.send(event)));
        let ((inputs, _inputs), (links, _links)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        let mut core = load(offline_config(folder.path().into()), sink, inputs, links).unwrap();
        core.sync_servers();
        core.open_thread("s", "t").unwrap();
        assert!(core.open["t"].transcript.item("i100").is_none());

        core.reveal_pointed("t", "i100", Pointed::Words("needle is in reply 100".into()));
        while events.try_recv().is_ok() {}
        core.copied_around("t", "i7", entries.clone());
        assert!(events.try_recv().is_err(), "only what is waited for is shown");
        core.copied_around("t", "i100", entries);

        let told: Vec<Event> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        let lit = told.iter().find_map(|event| match event {
            Event::Reveal { range, lit, .. } => Some((range.is_some(), *lit == Some(Lit::Range))),
            _ => None,
        });
        assert_eq!(lit, Some((true, true)));
        let open = &core.open["t"];
        assert!(open.transcript.item("i100").is_some());
        assert_eq!(open.transcript.gaps(), std::slice::from_ref(&(200..290)));
        assert!(core.cache.item("t", "i100").is_none());
    }

    #[tokio::test]
    async fn a_question_no_server_can_read_says_what_to_do() {
        let mut client = Client::of(&["studio"]);
        let answer = |client: &mut Client| {
            client.core.ask_ai(1, " Where is the needle? ".into(), Vec::new(), None);
            let told = std::iter::from_fn(|| client.events.try_recv().ok());
            let answers = told.filter_map(|event| match event {
                Event::PanelAnswer { answer, .. } => Some(answer),
                _ => None,
            });
            answers.last().unwrap()
        };
        let away = answer(&mut client);
        assert_eq!((away.question.as_str(), away.phase), ("Where is the needle?", crate::ask::Phase::Failed));
        assert_eq!(away.note.as_deref(), Some("Connect to one of your servers to ask AI."));

        client.server("studio").status.state = State::Connected;
        assert_eq!(answer(&mut client).note.as_deref(), Some("Update one of your servers to ask AI."));
    }

    /// A client's list of threads, as every client applies the events.
    #[derive(Default)]
    struct Shown(HashMap<String, ThreadView>);

    impl Shown {
        fn apply(&mut self, event: &Event) {
            match event {
                Event::Threads { server_id, threads } => {
                    self.0.retain(|_, thread| thread.server_id != *server_id);
                    self.0.extend(threads.iter().map(|thread| (thread.thread.id.clone(), thread.clone())));
                }
                Event::ThreadsChanged { server_id, threads, gone } => {
                    self.0.retain(|id, thread| thread.server_id != *server_id || !gone.contains(id));
                    self.0.extend(threads.iter().map(|thread| (thread.thread.id.clone(), thread.clone())));
                }
                Event::ThreadUpsert { thread } => drop(self.0.insert(thread.thread.id.clone(), (**thread).clone())),
                Event::ThreadDeleted { thread_id } => drop(self.0.remove(thread_id)),
                _ => {}
            }
        }
    }

    /// A core whose account has servers it can't reach, which the test speaks for.
    struct Stage {
        handle: Handle,
        events: tokio::sync::mpsc::UnboundedReceiver<Event>,
        folder: tempfile::TempDir,
        shown: Shown,
        key: String,
    }

    impl Stage {
        fn open(servers: &[(&str, &str)]) -> Self {
            Self::open_again(tempfile::tempdir().unwrap(), servers)
        }

        /// Starts on what the last launch kept in the folder.
        fn open_again(folder: tempfile::TempDir, servers: &[(&str, &str)]) -> Self {
            Self::open_at(folder, servers, HashMap::new())
        }

        /// Starts with a server that is away until it opens, and that the client knows from before.
        async fn open_on(server: &HastyServer) -> Self {
            let address = server.endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
            let addresses = HashMap::from([(server.key.clone(), format!("127.0.0.1:{address}"))]);
            let mut stage = Self::open_at(tempfile::tempdir().unwrap(), &[(&server.key, "studio")], addresses);
            let threads = server.threads.lock().unwrap().clone();
            stage.welcome(&server.key, threads, None, vec![bot("scout", "chat")]);
            // Until the core dials the server, what is asked of it fails at once.
            loop {
                stage.request(1, server, Request::Stop { thread_id: "none".into() });
                let (told, _) = stage.settle().await;
                if !told.iter().any(|event| matches!(event, Event::Reply { .. })) {
                    return stage;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }

        fn open_at(folder: tempfile::TempDir, servers: &[(&str, &str)], direct_addrs: HashMap<String, String>) -> Self {
            let config = Config {
                data_dir: folder.path().into(),
                auth_url: "http://127.0.0.1:9".into(),
                device_name: "test".into(),
                platform: "linux".into(),
                local_only: true,
                direct_addr: None,
                direct_addrs,
                media_limit: None,
                client: None,
            };
            let key = DeviceKey::load_or_create(&key_file(&config)).unwrap().public();
            Cache::open(&folder.path().join("cache.sqlite")).unwrap().set_account(&account(servers));
            let (sender, events) = tokio::sync::mpsc::unbounded_channel();
            let sink: EventSink = Arc::new(move |event| {
                let _ = sender.send(event);
            });
            Self { handle: start(config, sink).unwrap(), events, folder, shown: Shown::default(), key }
        }

        fn list(&self, server_id: &str, message: Message) {
            let _ = self.handle.inputs.send(Input::Link(server_id.into(), LinkEvent::List(message)));
        }

        /// The server answers a client that comes back: with what changed, or with everything.
        fn welcome(&self, server_id: &str, threads: Vec<Thread>, removed: Option<Vec<String>>, bots: Vec<Bot>) {
            let server = serde_json::from_value(json!({
                "version": "1", "protocol": 1, "hostname": "box", "home": "/", "agents": [], "models": [],
            }));
            let (server, cursor) = (server.unwrap(), None);
            let welcome =
                Message::Welcome { server, threads, projects: Vec::new(), cursor, removed, bots, groups: Vec::new() };
            self.list(server_id, welcome);
        }

        fn change(&self, id: u64, server: &HastyServer, thread_id: &str, change: ThreadChange) {
            self.request(id, server, Request::Update { thread_id: thread_id.into(), change });
        }

        fn request(&self, id: u64, server: &HastyServer, request: Request) {
            self.handle.send(id, Command::Request { server_id: server.key.clone(), request });
        }

        /// What the core says until it has answered all of `ids`, that included.
        async fn until_answered(&mut self, ids: &[u64]) -> Vec<Event> {
            let mut waiting: HashSet<u64> = ids.iter().copied().collect();
            let answered = |event: &Event| {
                if let Event::Reply { id, .. } = event {
                    waiting.remove(id);
                }
                waiting.is_empty()
            };
            self.until(answered).await
        }

        async fn until(&mut self, mut last: impl FnMut(&Event) -> bool) -> Vec<Event> {
            let mut told = Vec::new();
            let telling = async {
                while let Some(event) = self.events.recv().await {
                    told.push(event);
                    if last(told.last().unwrap()) {
                        return;
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(60), telling).await.unwrap();
            told
        }

        /// Applies what the core has said until now, and gives it with the whole lists it would
        /// tell a client that starts now.
        async fn settle(&mut self) -> (Vec<Event>, Vec<Event>) {
            self.handle.send(1, Command::Replay);
            let mut told = Vec::new();
            loop {
                let event = tokio::time::timeout(Duration::from_secs(60), self.events.recv()).await.unwrap().unwrap();
                if let Event::Replayed { events, .. } = event {
                    return (told, events);
                }
                self.shown.apply(&event);
                told.push(event);
            }
        }
    }

    /// A server that takes the requests that reach it together from the last to the first, as a real
    /// one may, and tells of each change. It refuses the title "Refused", never answers "Unanswered"
    /// and hangs up at "Lost".
    struct HastyServer {
        endpoint: Endpoint,
        key: String,
        threads: Arc<Mutex<Vec<Thread>>>,
        taken: Arc<Mutex<Vec<Request>>>,
        /// How long its list takes to come, as it was when it was asked for.
        list_takes: Duration,
    }

    impl HastyServer {
        async fn away(threads: &[&str]) -> Self {
            let builder = Endpoint::builder(iroh::endpoint::presets::Minimal);
            let endpoint = builder.alpns(vec![motile_protocol::ALPN.to_vec()]).bind().await.unwrap();
            let threads = threads.iter().map(|id| Thread { id: (*id).into(), ..thread(false, false, false) }).collect();
            let key = endpoint.id().to_string();
            Self {
                endpoint,
                key,
                threads: Arc::new(Mutex::new(threads)),
                taken: Arc::default(),
                list_takes: Duration::ZERO,
            }
        }

        fn come_back(&self) {
            let (endpoint, threads, taken) = (self.endpoint.clone(), self.threads.clone(), self.taken.clone());
            let list_takes = self.list_takes;
            tokio::spawn(async move {
                while let Some(incoming) = endpoint.accept().await {
                    let Ok(connection) = incoming.await else { continue };
                    tokio::spawn(Self::serve(connection, threads.clone(), taken.clone(), list_takes));
                }
            });
        }

        async fn serve(
            connection: iroh::endpoint::Connection,
            threads: Arc<Mutex<Vec<Thread>>>,
            taken: Arc<Mutex<Vec<Request>>>,
            list_takes: Duration,
        ) {
            let (tell, told) = tokio::sync::mpsc::unbounded_channel();
            let (asked, asks) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(Self::take(connection.clone(), asks, threads.clone(), taken, tell));
            let mut told = Some(told);
            while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                let Ok(Some(request)) = read_frame::<_, Request>(&mut recv).await else { continue };
                let answer = match request {
                    Request::Update { .. }
                    | Request::Send { .. }
                    | Request::SleepBot { .. }
                    | Request::WakeBot { .. } => {
                        asked.send((request, send)).unwrap();
                        continue;
                    }
                    Request::Subscribe | Request::SubscribeAfter { .. } => {
                        let server = json!({
                            "version": "1", "protocol": motile_protocol::PROTOCOL_VERSION, "hostname": "box",
                            "home": "/", "agents": [], "models": [],
                        });
                        let welcome = Message::Welcome {
                            server: serde_json::from_value(server).unwrap(),
                            threads: threads.lock().unwrap().clone(),
                            projects: Vec::new(),
                            cursor: None,
                            removed: None,
                            bots: vec![bot("scout", "chat")],
                            groups: Vec::new(),
                        };
                        let Some(mut told) = told.take() else { continue };
                        tokio::spawn(async move {
                            tokio::time::sleep(list_takes).await;
                            write_frame(&mut send, &welcome).await.unwrap();
                            while let Some(message) = told.recv().await {
                                write_frame(&mut send, &message).await.unwrap();
                            }
                        });
                        continue;
                    }
                    Request::Ping => Message::Pong,
                    _ => Message::Ok,
                };
                let _ = write_frame(&mut send, &answer).await;
                let _ = send.finish();
            }
        }

        async fn take(
            connection: iroh::endpoint::Connection,
            mut asks: tokio::sync::mpsc::UnboundedReceiver<(Request, iroh::endpoint::SendStream)>,
            threads: Arc<Mutex<Vec<Thread>>>,
            taken: Arc<Mutex<Vec<Request>>>,
            tell: tokio::sync::mpsc::UnboundedSender<Message>,
        ) {
            let mut unanswered = Vec::new();
            while let Some(first) = asks.recv().await {
                let mut together = vec![first];
                while let Ok(Some(next)) = tokio::time::timeout(Duration::from_millis(500), asks.recv()).await {
                    together.push(next);
                }
                for (request, mut send) in together.into_iter().rev() {
                    taken.lock().unwrap().push(request.clone());
                    let answer = match &request {
                        Request::Update { change, .. } if change.title.as_deref() == Some("Unanswered") => {
                            unanswered.push(send);
                            continue;
                        }
                        Request::Update { change, .. } if change.title.as_deref() == Some("Lost") => {
                            return connection.close(0u32.into(), b"");
                        }
                        Request::Update { change, .. } if change.title.as_deref() == Some("Refused") => {
                            Message::Error { message: "Refused.".into() }
                        }
                        Request::Update { thread_id, change } => {
                            let _ =
                                tell.send(Message::ThreadUpsert { thread: Self::change(&threads, thread_id, change) });
                            // The client hears of the thread before the answer, as from a real server.
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            Message::Ok
                        }
                        Request::Send { thread_id, .. } => Message::Sent { thread_id: thread_id.clone().unwrap() },
                        _ => Message::Ok,
                    };
                    let _ = write_frame(&mut send, &answer).await;
                    let _ = send.finish();
                }
            }
        }

        /// Changes the thread as a server does whose clock is an hour behind the client's. It goes by
        /// whole seconds, which come through JSON to the last digit.
        fn change(threads: &Mutex<Vec<Thread>>, thread_id: &str, change: &ThreadChange) -> Thread {
            let at = (now() - 3600.0).floor();
            let mut threads = threads.lock().unwrap();
            let thread = threads.iter_mut().find(|thread| thread.id == *thread_id).unwrap();
            if let Some(title) = &change.title {
                thread.title = title.trim().into();
            }
            match change.archived {
                Some(true) => thread.archived_at = Some(at),
                Some(false) => (thread.archived_at, thread.position) = (None, at),
                None => {}
            }
            match change.snoozed_until {
                Some(until) if until > at => thread.snoozed_until = Some(until),
                Some(_) => (thread.snoozed_until, thread.position) = (None, at),
                None => {}
            }
            thread.clone()
        }

        fn thread(&self, thread_id: &str) -> Thread {
            self.threads.lock().unwrap().iter().find(|thread| thread.id == thread_id).unwrap().clone()
        }

        /// What it took of the thread, in the order it did.
        fn took(&self, thread_id: &str) -> Vec<ThreadChange> {
            let taken = self.taken.lock().unwrap();
            let of_thread = taken.iter().filter_map(|request| match request {
                Request::Update { thread_id: of, change } if of == thread_id => Some(change.clone()),
                _ => None,
            });
            of_thread.collect()
        }
    }

    /// How the thread was told, each time it was.
    fn told_as<'a>(told: &'a [Event], thread_id: &'a str) -> impl Iterator<Item = &'a Thread> {
        let views = told.iter().flat_map(|event| match event {
            Event::Threads { threads, .. } | Event::ThreadsChanged { threads, .. } => threads.iter().collect(),
            Event::ThreadUpsert { thread } => vec![&**thread],
            _ => Vec::new(),
        });
        views.map(|view| &view.thread).filter(move |thread| thread.id == thread_id)
    }

    /// What a change may set by the server's clock or in its own way.
    fn set_by_server(thread: &Thread) -> (&str, Option<f64>, Option<f64>, f64) {
        (&thread.title, thread.archived_at, thread.snoozed_until, thread.position)
    }

    fn snoozed(until: f64) -> ThreadChange {
        ThreadChange { snoozed_until: Some(until), ..ThreadChange::default() }
    }

    fn renamed(title: &str) -> ThreadChange {
        ThreadChange { title: Some(title.into()), ..ThreadChange::default() }
    }

    fn archived(archived: bool) -> ThreadChange {
        ThreadChange { archived: Some(archived), ..ThreadChange::default() }
    }

    fn account(servers: &[(&str, &str)]) -> Me {
        let device = |(key, name): &(&str, &str)| json!({"public_key": key, "kind": "server", "name": name, "platform": "linux", "created_at": 0.0});
        let devices: Vec<Value> = servers.iter().map(device).collect();
        serde_json::from_value(json!({ "user": { "email": "demo@motile.app" }, "devices": devices })).unwrap()
    }

    fn started_by(parent: &str) -> Option<motile_protocol::wire::ThreadParent> {
        Some(motile_protocol::wire::ThreadParent { thread_id: parent.into(), server: None, tool_id: None, side: false })
    }

    fn bot(id: &str, chat_id: &str) -> Bot {
        let face = json!({ "shape": bots::face_choices()[0].shape, "color": "blue" });
        serde_json::from_value(json!({
            "id": id, "chat_id": chat_id, "name": id, "face": face, "time_zone": "UTC", "home": "/", "agent": "claude",
            "model": null, "effort": null, "access": "full", "created_at": 1.0, "updated_at": 1.0, "position": 1.0,
            "working_position": 1.0, "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 1,
        }))
        .unwrap()
    }

    /// The ids `ThreadsChanged` last told, those that changed and those that are gone.
    fn told_changes(told: &[Event]) -> Option<(Vec<&str>, Vec<&str>)> {
        told.iter().rev().find_map(|event| {
            let Event::ThreadsChanged { threads, gone, .. } = event else { return None };
            let mut changed: Vec<&str> = threads.iter().map(|thread| thread.thread.id.as_str()).collect();
            changed.sort();
            Some((changed, gone.iter().map(String::as_str).collect()))
        })
    }

    #[tokio::test]
    async fn a_server_that_comes_back_leaves_the_clients_as_its_whole_list_would() {
        let servers = [("a", "studio"), ("b", "spark")];
        let mut stage = Stage::open(&servers);
        let mut held: HashMap<&str, HashMap<String, Thread>> = servers.map(|(id, _)| (id, HashMap::new())).into();
        // What the clients would show if each server that comes back told its whole list.
        let mut whole = Shown::default();
        let mut seed = 7u64;
        let mut roll = |below: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % below
        };
        for round in 0..150 {
            let server_id = servers[roll(2) as usize].0;
            let changes = [0, 1, 4, 40][roll(4) as usize];
            let one_at_a_time = roll(3) == 0;
            let (mut changed, mut removed) = (HashMap::new(), Vec::new());
            for _ in 0..changes {
                let id = format!("t{}", roll(60));
                let before = held.get_mut(server_id).unwrap().remove(&id);
                // A thread that is elsewhere comes over with its id, as one that moves does.
                if before.is_some() && roll(4) == 0 {
                    changed.remove(&id);
                    removed.push(id);
                    continue;
                }
                let time =
                    |roll: &mut dyn FnMut(u64) -> u64| (roll(2) == 0).then(|| now().floor() - 50.0 + roll(100) as f64);
                let thread = Thread {
                    id: id.clone(),
                    title: format!("{round}"),
                    parent: (roll(2) == 0).then(|| started_by(&format!("t{}", roll(60)))).flatten(),
                    agents: roll(2) as u32,
                    turn_ended_at: time(&mut roll),
                    archived_at: time(&mut roll),
                    snoozed_until: time(&mut roll),
                    woke_at: time(&mut roll),
                    moved_from: (roll(4) == 0)
                        .then(|| serde_json::from_value(json!({ "server": "b", "thread_id": "x" })).unwrap()),
                    rev: round,
                    ..thread(roll(3) == 0, roll(5) == 0, roll(5) == 0)
                };
                removed.retain(|gone| *gone != id);
                changed.insert(id, thread);
            }
            held.get_mut(server_id).unwrap().extend(changed.clone());
            if one_at_a_time {
                removed.into_iter().for_each(|thread_id| stage.list(server_id, Message::ThreadDeleted { thread_id }));
                changed.into_values().for_each(|thread| stage.list(server_id, Message::ThreadUpsert { thread }));
            } else if roll(3) == 0 {
                stage.welcome(server_id, held[server_id].values().cloned().collect(), None, Vec::new());
            } else {
                stage.welcome(server_id, changed.into_values().collect(), Some(removed), Vec::new());
            }
            // What changes how a thread shows without its server saying so.
            let thread_id = format!("t{}", roll(60));
            match roll(6) {
                0 => stage.handle.send(2, Command::MarkSeen { thread_id }),
                1 => {
                    let settings =
                        RunSettings { model: Some("next".into()), ..thread(false, false, false).run_settings() };
                    stage.handle.send(2, Command::PickSettings { server_id: server_id.into(), thread_id, settings });
                }
                2 => {
                    let named = [("a", "studio"), ("b", if roll(2) == 0 { "spark" } else { "forge" })];
                    let checked = Input::AccountChecked { key: stage.key.clone(), result: Ok(account(&named)) };
                    let _ = stage.handle.inputs.send(checked);
                }
                // The other server leaves the account and joins it again, with nothing kept of it.
                3 => {
                    let left = account(&servers.into_iter().filter(|(id, _)| *id == server_id).collect::<Vec<_>>());
                    for me in [left, account(&servers)] {
                        let checked = Input::AccountChecked { key: stage.key.clone(), result: Ok(me) };
                        let _ = stage.handle.inputs.send(checked);
                    }
                    held.iter_mut().filter(|(id, _)| **id != server_id).for_each(|(_, threads)| threads.clear());
                }
                _ => {}
            }
            stage.welcome(server_id, Vec::new(), Some(Vec::new()), Vec::new());
            let (told, lists) = stage.settle().await;
            told.iter()
                .filter(|event| !matches!(event, Event::ThreadsChanged { .. }))
                .for_each(|event| whole.apply(event));
            let of_server = |event: &&Event| matches!(event, Event::Threads { server_id: of, .. } if of == server_id);
            lists.iter().filter(of_server).for_each(|event| whole.apply(event));
            for (id, thread) in &whole.0 {
                assert_eq!(stage.shown.0.get(id), Some(thread), "round {round}");
            }
            assert_eq!(stage.shown.0.len(), whole.0.len(), "round {round}");
        }
        for (server_id, _) in servers {
            stage.welcome(server_id, Vec::new(), Some(Vec::new()), Vec::new());
        }
        stage.settle().await;
        let cache = Cache::open(&stage.folder.path().join("cache.sqlite")).unwrap();
        for (server_id, threads) in held {
            let kept = cache.threads(server_id).into_iter().map(|kept| (kept.thread.id.clone(), kept.thread));
            assert_eq!(kept.collect::<HashMap<_, _>>(), threads);
        }
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_server_that_comes_back_tells_only_what_changed_and_the_threads_above_it() {
        let mut stage = Stage::open(&[("a", "studio")]);
        let named = |id: &str, parent: Option<&str>| Thread {
            id: id.into(),
            parent: parent.and_then(started_by),
            ..thread(false, false, false)
        };
        let threads = [
            named("top", None),
            named("lead", Some("top")),
            named("worker", Some("lead")),
            named("other", None),
            named("asked", Some("chat")),
        ];
        let bots = vec![bot("scout", "chat")];
        stage.welcome("a", threads.to_vec(), None, bots.clone());
        let (told, _) = stage.settle().await;
        assert_eq!(told_changes(&told).unwrap().0.len(), 5);

        stage.welcome("a", threads.to_vec(), None, bots.clone());
        let (told, _) = stage.settle().await;
        assert_eq!(told_changes(&told).unwrap(), (vec![], vec![]));

        let working = Thread { running: true, ..threads[2].clone() };
        stage.welcome("a", vec![working], Some(Vec::new()), bots.clone());
        let (told, _) = stage.settle().await;
        assert_eq!(told_changes(&told).unwrap(), (vec!["lead", "top", "worker"], vec![]));

        // A bot's chat goes with its bot, never as a thread.
        let settings = RunSettings { model: Some("next".into()), ..threads[0].run_settings() };
        let pick = Command::PickSettings { server_id: "a".into(), thread_id: "chat".into(), settings };
        stage.handle.send(2, pick);
        stage.welcome("a", Vec::new(), Some(vec!["worker".into(), "asked".into()]), bots);
        let (told, _) = stage.settle().await;
        let (changed, mut gone) = told_changes(&told).unwrap();
        gone.sort();
        assert_eq!((changed, gone), (vec!["lead", "top"], vec!["asked", "worker"]));
        stage.handle.stop();
    }

    #[tokio::test]
    async fn at_a_launch_the_servers_whole_list_tells_only_what_the_cache_had_otherwise() {
        let mut stage = Stage::open(&[("a", "studio")]);
        let mut threads: Vec<Thread> = (0..200)
            .map(|n| Thread {
                id: format!("t{n}"),
                created_at: now().floor() + f64::from(n),
                ..thread(false, false, false)
            })
            .collect();
        stage.welcome("a", threads.clone(), None, vec![bot("scout", "chat")]);
        stage.settle().await;
        stage.handle.stop();

        let mut stage = Stage::open_again(stage.folder, &[("a", "studio")]);
        threads.remove(0);
        threads[4].title = "Renamed".into();
        stage.welcome("a", threads, None, vec![bot("scout", "chat")]);
        let (told, _) = stage.settle().await;
        let cached = told.iter().find_map(|event| match event {
            Event::Threads { threads, .. } => Some(threads.len()),
            _ => None,
        });
        assert_eq!((cached, told_changes(&told).unwrap()), (Some(200), (vec!["t5"], vec!["t0"])));
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_thread_a_client_changed_before_its_server_is_told_again_when_the_server_comes_back() {
        let mut stage = Stage::open(&[("a", "studio")]);
        let threads = ["renamed", "deleted", "other"].map(|id| Thread { id: id.into(), ..thread(false, false, false) });
        stage.welcome("a", threads.to_vec(), None, Vec::new());
        let change = ThreadChange { title: Some("Mine".into()), ..Default::default() };
        let requests = [
            Request::Update { thread_id: "renamed".into(), change: change.clone() },
            Request::Update { thread_id: "never-there".into(), change },
            Request::Delete { thread_id: "deleted".into() },
        ];
        for request in requests {
            stage.handle.send(2, Command::Request { server_id: "a".into(), request });
        }
        stage.welcome("a", Vec::new(), Some(Vec::new()), Vec::new());
        let (told, _) = stage.settle().await;
        assert_eq!(told_changes(&told).unwrap(), (vec!["deleted", "renamed"], vec!["never-there"]));
        stage.handle.stop();
    }

    #[tokio::test]
    async fn changes_made_while_the_server_is_away_reach_it_in_their_order_and_none_undone_shows() {
        // Long enough for the server to answer two changes meanwhile.
        let list_takes = Duration::from_millis(1500);
        let server = HastyServer { list_takes, ..HastyServer::away(&["undone", "renamed"]).await };
        let mut stage = Stage::open_on(&server).await;
        stage.change(2, &server, "undone", archived(true));
        stage.change(3, &server, "undone", archived(false));
        stage.change(4, &server, "renamed", renamed("First"));
        stage.change(5, &server, "renamed", renamed("Second"));
        stage.request(6, &server, Request::SleepBot { bot_id: "scout".into() });
        stage.request(7, &server, Request::WakeBot { bot_id: "scout".into(), keep_place: true });
        server.come_back();

        let mut told = stage.until_answered(&[2, 3, 4, 5, 6, 7]).await;
        told.extend(stage.settle().await.0);
        assert_eq!(server.took("undone"), [archived(true), archived(false)]);
        assert_eq!(server.took("renamed"), [renamed("First"), renamed("Second")]);
        let taken = server.taken.lock().unwrap().clone();
        let place = |wanted: fn(&Request) -> bool| taken.iter().position(wanted).unwrap();
        assert!(
            place(|taken| matches!(taken, Request::SleepBot { .. }))
                < place(|taken| matches!(taken, Request::WakeBot { .. }))
        );
        assert!(
            told_as(&told, "undone").count() > 0 && told_as(&told, "undone").all(|thread| thread.archived_at.is_none())
        );
        assert!(told_as(&told, "renamed").all(|thread| thread.title == "Second"));
        let last = told_as(&told, "undone").last().unwrap();
        assert_eq!(set_by_server(last), set_by_server(&server.thread("undone")));
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_change_the_server_took_shows_as_the_server_has_it() {
        let server = HastyServer::away(&["archived", "woken", "renamed"]).await;
        server.threads.lock().unwrap()[1].snoozed_until = Some(now() + 3600.0);
        let mut stage = Stage::open_on(&server).await;
        stage.change(2, &server, "archived", archived(true));
        stage.change(3, &server, "woken", snoozed(0.0));
        stage.change(4, &server, "renamed", renamed(" Title "));
        server.come_back();
        let mut told = stage.until_answered(&[2, 3, 4]).await;
        told.extend(stage.settle().await.0);
        assert!(told_as(&told, "archived").all(|thread| thread.archived_at.is_some()));
        assert!(told_as(&told, "woken").all(|thread| thread.snoozed_until.is_none()));
        for id in ["archived", "woken", "renamed"] {
            let last = told_as(&told, id).last().unwrap();
            assert_eq!(set_by_server(last), set_by_server(&server.thread(id)), "{id}");
        }
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_message_reaches_its_thread_after_the_changes_made_before_it() {
        let server = HastyServer::away(&["t"]).await;
        let mut stage = Stage::open_on(&server).await;
        stage.change(2, &server, "t", renamed("First"));
        stage.change(3, &server, "t", renamed("Second"));
        let send = json!({ "id": 4, "type": "send", "server_id": server.key, "thread_id": "t", "text": "Hello" });
        stage.handle.send(4, serde_json::from_value::<crate::api::Envelope>(send).unwrap().command);
        server.come_back();
        stage.until(|event| matches!(event, Event::Sent { .. })).await;
        let taken = server.taken.lock().unwrap().clone();
        assert!(
            matches!(taken[..], [Request::Update { .. }, Request::Update { .. }, Request::Send { .. }]),
            "{taken:?}"
        );
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_change_that_fails_leaves_the_ones_after_it_and_never_shows_over_them() {
        for failed in ["Refused", "Lost"] {
            let server = HastyServer::away(&["t"]).await;
            let mut stage = Stage::open_on(&server).await;
            stage.change(2, &server, "t", renamed(failed));
            stage.change(3, &server, "t", renamed("Wanted"));
            server.come_back();
            let told = stage.until_answered(&[2, 3]).await;
            let answer = |wanted: u64| {
                let mut answers = told.iter().enumerate().filter_map(|(at, event)| match event {
                    Event::Reply { id, ok, .. } if *id == wanted => Some((at, *ok)),
                    _ => None,
                });
                answers.next().unwrap()
            };
            let ((failed_at, first), (answered_at, second)) = (answer(2), answer(3));
            assert_eq!((first, second), (false, true), "{failed}");
            assert_eq!(server.took("t"), [renamed(failed), renamed("Wanted")]);
            // The client that made the change that failed puts back what it showed before it.
            let shown = told_as(&told[failed_at..answered_at], "t").next();
            assert_eq!(shown.map(|thread| thread.title.as_str()), Some("Wanted"), "{failed}");
            stage.handle.stop();
        }
    }

    #[tokio::test]
    async fn a_change_the_server_never_answers_holds_up_no_other_thread_and_its_own_only_for_a_while() {
        let server = HastyServer::away(&["stuck", "other"]).await;
        let mut stage = Stage::open_on(&server).await;
        stage.change(2, &server, "stuck", renamed("Unanswered"));
        stage.change(3, &server, "stuck", renamed("After"));
        stage.change(4, &server, "other", renamed("Other"));
        server.come_back();
        let told = stage.until_answered(&[4]).await;
        assert!(!told.iter().any(|event| matches!(event, Event::Reply { id: 2 | 3, .. })));
        stage.until_answered(&[3]).await;
        assert_eq!(server.took("stuck"), [renamed("Unanswered"), renamed("After")]);
        stage.handle.stop();
    }

    #[tokio::test]
    async fn a_client_that_asks_again_for_turns_the_server_cannot_give_is_not_answered_at_once() {
        let server = HastyServer::away(&["t"]).await;
        let port = server.endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::open(&folder.path().join("cache.sqlite")).unwrap();
        cache.set_threads(&server.key, &[server.thread("t")]);
        let items: Vec<Item> = (100..104).map(said).collect();
        cache.save_items("t", &items.iter().collect::<Vec<_>>(), Some(1));
        cache.start_copy("t", 100);
        drop(cache);
        server.come_back();
        let addresses = HashMap::from([(server.key.clone(), format!("127.0.0.1:{port}"))]);
        let mut stage = Stage::open_at(folder, &[(&server.key, "studio")], addresses);
        stage.handle.send(2, Command::OpenThread { server_id: server.key.clone(), thread_id: "t".into() });
        stage.request(3, &server, Request::Ping);
        stage.until_answered(&[2, 3]).await;

        let asked = std::time::Instant::now();
        stage.handle.send(4, Command::LoadStart { thread_id: "t".into() });
        let start = stage.until_answered(&[4]).await;
        assert_eq!(start.last().unwrap().thread_id(), Some("t"));
        assert!(asked.elapsed() < EARLIER_AGAIN);
        stage.handle.send(5, Command::LoadEarlier { thread_id: "t".into() });
        let earlier = stage.until_answered(&[5]).await;
        assert_eq!(earlier.last().unwrap().thread_id(), Some("t"));
        assert!(asked.elapsed() >= EARLIER_AGAIN);
        stage.handle.stop();
    }

    fn said(seq: u64) -> Item {
        let id = format!("said-{seq}");
        serde_json::from_value(
            json!({ "id": id, "seq": seq, "rev": 1, "created_at": 1.0, "type": "user", "text": "Hello", "attachments": [] }),
        )
        .unwrap()
    }
}
