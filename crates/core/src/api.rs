//! What a client says to the core and what the core tells it, as JSON.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use motile_protocol::alerts::Alert;
use motile_protocol::auth_api::{PushService, ServerLink, User};
use motile_protocol::gateway_wire::{AccountChange, Capture, McpChange};
use motile_protocol::voice::{Device, Provider, VoiceModels, VoiceProvider, VoiceWord};
use motile_protocol::wire::{
    AccountSwitching, Activity, Agent, Bucket, ClientForm, ClientInfo, ClientKind, ContinueSettings, DiffScope,
    GitAction, GitStage, LinearStateKind, MergeMethod, NewThread, Project, PullRequestAction, PullRequestEdit,
    PullRequestSettings, PullRequestState, Request, RestartWhen, RicracStateKind, RunFilter, RunSettings, ServerInfo,
    ServerMap, Thread, WorkflowRunAction, WriterPurpose,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::alerts;
use crate::connection::PathKind;
use crate::find::FoundRow;
use crate::gateway;
use crate::git::Control;
use crate::goals::GoalView;
use crate::highlights::HighlightView;
use crate::keybindings::{Rule, View as KeybindingsView};
use crate::limits;
use crate::link::State;
use crate::media_list::{Change, Listed};
use crate::outbox::Outgoing;
use crate::render::agents::AgentView;
use crate::render::highlight::Spans;
use crate::render::openui::UiOp;
use crate::render::openui::host::UiEvent;
use crate::render::rows::HandoffLabel;
pub use crate::render::rows::{Moved, MovingTo};
use crate::render::rows::{Row, Waiting};
use crate::search::MatchView;
use crate::sign_ins::SignIn;

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    /// Where the device key and the cache are kept.
    pub data_dir: PathBuf,
    pub auth_url: String,
    /// How this device appears in the account.
    pub device_name: String,
    pub platform: String,
    /// No relays and no address lookup; every server is dialed at `direct_addr`. For tests and demos.
    #[serde(default)]
    pub local_only: bool,
    #[serde(default)]
    pub direct_addr: Option<String>,
    /// The address each server is dialed at, by its key, in place of `direct_addr`.
    #[serde(default)]
    pub direct_addrs: HashMap<String, String>,
    /// How many bytes the fetched images and videos may take on this device. Two gigabytes
    /// without it.
    #[serde(default)]
    pub media_limit: Option<u64>,
    /// Which client this is, which every server is told once it connects.
    #[serde(default)]
    pub client: Option<ClientDescription>,
}

/// Which client this is and where it runs. The core adds its version.
#[derive(Deserialize, Clone, Debug)]
pub struct ClientDescription {
    pub kind: ClientKind,
    /// `macos`, `ios`, `ipados`, `android`, `linux` or `windows`.
    pub system: String,
    pub form: ClientForm,
}

impl ClientDescription {
    pub fn info(&self) -> ClientInfo {
        ClientInfo {
            kind: self.kind,
            system: self.system.clone(),
            form: self.form,
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// Where finding in a thread starts: the first row that shows below the client's bars, and how
/// far into its text it shows, in UTF-16 units: the first character of its first whole line there.
/// A long reply is a single row, so its first match can be far above what the client shows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FindFrom {
    pub row_id: String,
    #[serde(default)]
    pub offset: u32,
}

/// A place in a transcript: the row at the top of the viewport, and how far the viewport's top is
/// below the row's.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ScrollAt {
    pub row_id: String,
    pub delta: f64,
}

#[derive(Deserialize, Debug)]
pub struct Envelope {
    /// Echoed in the `reply` event.
    pub id: u64,
    #[serde(flatten)]
    pub command: Command,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Answers with the `url` to open in a browser. With `page` it ends on a page that opens the
    /// client, for one that opens it in the user's own browser.
    BeginSignIn {
        #[serde(default)]
        page: bool,
    },
    /// Given the `motile://auth?…` address the browser was sent back to.
    CompleteSignIn {
        url: String,
    },
    /// Signs in without Google, on an auth server that allows it.
    DevSignIn {
        email: String,
    },
    SignOut,
    RefreshAccount,
    /// The client went to the background.
    Background,
    /// The client is in front again: what waits to dial again dials now, and if the system had
    /// the client paused, or it was in the background for a while, every server is dialed again.
    Foreground,
    /// Whether the client is focused: the app in front with a window of it the user can see, the
    /// screen awake and unlocked. With the project on screen, of `server_id`, when one is: a thread
    /// of it, or a new thread's draft for it. Sent whenever any of it changes.
    Focus {
        focused: bool,
        #[serde(default)]
        server_id: Option<String>,
        #[serde(default)]
        project_id: Option<String>,
    },
    /// The user used the client, `idle_secs` ago: a key, a click, a scroll, the pointer or a touch.
    /// Sent at most every few seconds while focused, and only when they did.
    Input {
        #[serde(default)]
        idle_secs: f64,
        /// How long ago the user last pressed a key, clicked, scrolled or touched, where the client
        /// tells it apart from the pointer only moving; `idle_secs` otherwise.
        #[serde(default)]
        pressed_secs: Option<f64>,
    },
    /// The device changed networks: what waits to dial again dials now.
    NetworkChanged,
    /// The device shows times on a 12-hour clock: the times the core writes follow it. Sent at
    /// start and whenever it changes.
    SetClock {
        hour12: bool,
    },
    /// This device's notification settings; `Notifications` tells them back.
    SetNotifications {
        settings: alerts::Settings,
    },
    /// The phone's push token and its Live Activity tokens, at start and whenever one changes: the
    /// auth server pushes the servers' alerts to it, sealed to this device's key.
    RegisterPush {
        service: PushService,
        token: String,
        #[serde(default)]
        live_start_token: Option<String>,
        #[serde(default)]
        live_token: Option<String>,
    },
    /// Stops the pushes to this phone.
    UnregisterPush,
    /// Answers with `secret`: this device's key as an X25519 secret, in base64, for the part of
    /// the app that opens pushes without the core.
    PushSecret,
    /// Answers with what a push carried, `{"type": "alert", …}` or `{"type": "work", …}`.
    OpenPush {
        sealed: String,
    },
    /// Asks the auth server about the account every couple of seconds, while waiting for a server.
    WatchServers {
        on: bool,
    },
    /// Answers with `token`, `command`, its `spans`, `expires_at`, and `windows`, the `command` and
    /// `spans` for a Windows server when the auth server gives one.
    CreateEnrollToken,
    /// Removes the server from the account. Its threads stay readable from the copies the
    /// account's other servers keep, and it shows as `removed`.
    RemoveServer {
        server_id: String,
    },
    /// Removes the server if it is still linked and drops every copy of its threads, on every
    /// server and client.
    DeleteServerCompletely {
        server_id: String,
    },
    /// Whether the device is on a network that costs by the byte, where a server's copy of
    /// another isn't started from the beginning.
    SetMetered {
        metered: bool,
    },
    /// Sends the thread's rows from the cache, then keeps them current.
    OpenThread {
        server_id: String,
        thread_id: String,
    },
    CloseThread {
        thread_id: String,
    },
    /// What a window that opens beside others needs to show the account as it is now: answered
    /// with a `replayed` event that carries the events the core would send it from the start.
    Replay,
    MarkSeen {
        thread_id: String,
    },
    /// The shapes a bot's face can have, with how each is drawn. Answers with `faces`, each a
    /// `bots::FaceChoice`.
    BotFaces,
    /// Any request to a server; answers with the server's message.
    Request {
        server_id: String,
        request: Request,
    },
    /// The folders on the server under the path typed in `query`, which starts at `/` or `~/`:
    /// those of its directory whose names start with what follows the last slash. Answers with a
    /// `browse::Listing`.
    Browse {
        server_id: String,
        query: String,
    },
    /// The images in the project's folder that can be its icon and fit `query`, the best first.
    /// Answers with `images`, each a `browse::Image`.
    ProjectImages {
        server_id: String,
        project_id: String,
        query: String,
    },
    /// The image at `path` inside the project's folder, fetched once while the client runs.
    /// Answers with the `file` it is in on this device.
    ProjectImage {
        server_id: String,
        project_id: String,
        path: String,
    },
    /// The skills of the agent's `account` in the project that fit the word that ends
    /// `before_cursor`, the composer's text up to its cursor, when it starts with `$` or `/`; when
    /// it starts with `@`, the threads the composer's agent can read whose titles fit, each row
    /// with the `link` that names it. Answers with a `skills::Menu`, without rows when none fits.
    SkillMenu {
        server_id: String,
        project_id: String,
        account: String,
        before_cursor: String,
        /// The thread the composer writes in. `/side` and `/btw` are offered in a thread that can
        /// have side chats, and a word that starts with `@` lists its side chats first.
        #[serde(default)]
        thread_id: Option<String>,
    },
    /// Has the skills of the project's agents asked for ahead of the composer's menu, which opens
    /// at once with the last ones heard. A composer sends it each time it opens. Answers at once;
    /// `SkillsChanged` says when they changed.
    PrefetchSkills {
        server_id: String,
        project_id: String,
    },
    /// The `$name`s of `text` that are skills of the agent's `account` in the project, the threads
    /// it links to, and in a `thread_id` that can have side chats the `/side` or `/btw` it starts
    /// with. Answers with them as `chips`, each a `SkillChip`. Skills this device never heard are
    /// left out and the answer says it is `waiting` for them; with `wait` it comes once they have.
    /// The text's marks of the `attachments`, the names of the files attached to it, are chips too.
    SkillChips {
        server_id: String,
        project_id: String,
        account: String,
        text: String,
        #[serde(default)]
        thread_id: Option<String>,
        #[serde(default)]
        wait: bool,
        #[serde(default)]
        attachments: Vec<String>,
    },
    /// Picks what the thread's next message runs with, which its view then has as `pick`. Nothing
    /// is changed on its server until that message is sent, which carries it, as `continue` does.
    PickSettings {
        server_id: String,
        thread_id: String,
        settings: RunSettings,
    },
    /// Sends the message with `attachments`, the paths `upload` answered with. Answers with
    /// `thread_id`. With `now`, a turn that runs takes the message at once instead of the next
    /// turn starting with it. With `side_chat_of`, the message starts a side chat of that thread,
    /// as `/side <question>` or `/btw <question>` sent in the thread does; the answer then says
    /// `side_chat_of`, and without a question has no `message_id`: the side chat waits for one.
    /// `/fork <message>` forks the thread after its last turn, sends the fork the message when there is
    /// one, and answers with the fork's `thread_id` and `fork_of`, once the core has the fork.
    /// A side chat's first message may give `new_thread`, the settings it starts with; without it,
    /// it starts with its parent's. A thread the message points its agent at is a link in its text.
    /// Keeps the message in the outbox and answers with its `message_id` at once; the core sends
    /// it as soon as its server is connected, and again after a lost connection or a restart, until
    /// its server has it. `sent` and `unsent` say how it went, `outbox` what still waits.
    Send {
        server_id: String,
        thread_id: Option<String>,
        new_thread: Option<NewThread>,
        text: String,
        #[serde(default)]
        attachments: Vec<String>,
        #[serde(default)]
        now: bool,
        /// What the client shows of the message while it travels, kept with it as given.
        #[serde(default)]
        shown: Value,
        #[serde(default)]
        side_chat_of: Option<String>,
    },
    /// Forks the thread after the turn that ended with `turn`, a turn's end row's item, or after its last
    /// one. Answers with the fork's `thread_id` once the core has the fork.
    Fork {
        server_id: String,
        thread_id: String,
        #[serde(default)]
        turn: Option<String>,
    },
    /// Sends a file of this device to the server, for a message to be sent with. Answers with
    /// its `path` there, and for an image or a video with `media`, the name the `media` command
    /// finds it under; `upload_progress` events with `key` say how far it is. With
    /// `poster_of`, the path of a video on the server, the file is the image that stands for it.
    Upload {
        server_id: String,
        key: String,
        file: String,
        #[serde(default)]
        poster_of: Option<String>,
    },
    /// Stops the upload, which then answers with an error.
    CancelUpload {
        key: String,
    },
    /// Has the server install the latest release and restart: `when` its agents work, once they
    /// have finished or at once. `server_update` events say how far the download is, and that the
    /// server waits for its agents; the answer comes when the server is about to restart. A server
    /// that can't update itself fails with `install`, the `command` and `spans` that update it on
    /// its machine, and says so at once once it has.
    UpdateServer {
        server_id: String,
        #[serde(default)]
        when: Option<RestartWhen>,
    },
    /// Has the server update the agent's CLI, or install it when it isn't there. Answers at once;
    /// the agent's `update` in the server's info says how it goes.
    UpdateAgent {
        server_id: String,
        agent: Agent,
    },
    /// Has the account's other servers keep an update to `version` for the server while it is off,
    /// and hand it over once it is back.
    QueueUpdate {
        server_id: String,
        version: String,
    },
    /// Drops the update the other servers keep for the server.
    CancelQueuedUpdate {
        server_id: String,
    },
    /// Commits, pushes, opens a pull request or pulls in the project's folder, or in the worktree
    /// of the thread; the server writes
    /// the commit message that isn't given and the pull request. `git_progress` events say which
    /// stage runs. Answers with `title`, `description`, the pull request's `url` and the `next`
    /// action, where there is one.
    GitRun {
        server_id: String,
        project_id: String,
        action: GitAction,
        #[serde(default)]
        thread_id: Option<String>,
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        new_branch: bool,
    },
    /// The changes in the folder the thread works in, or in the project's folder, read for
    /// drawing. Answers with the `files`, each a `render::diff::FileDiff`, and `truncated` when
    /// the server cut them short. A `code_spans` event follows for each file's highlighting.
    /// With a `path`, only that file's changes.
    Diff {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        scope: DiffScope,
        #[serde(default)]
        path: Option<String>,
    },
    /// The pull request with that number, read in the folder the thread works in or the
    /// project's, as the tab shows it: a `pull_request::View`, merging with `method` when the
    /// repository allows it.
    PullRequest {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        number: u64,
        #[serde(default)]
        method: Option<MergeMethod>,
    },
    /// Does `action` to the pull request. Answers with the `title` of what it did, the `url` of a
    /// pull request it opened, and the pull request's `view` afterwards.
    PullRequestAction {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        number: u64,
        action: PullRequestAction,
        #[serde(default)]
        method: Option<MergeMethod>,
        #[serde(default)]
        text: Option<String>,
    },
    /// Changes the pull request as `edit` says. Answers with the `title` of what it did and the
    /// pull request's `view` afterwards.
    PullRequestEdit {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        number: u64,
        edit: PullRequestEdit,
        #[serde(default)]
        method: Option<MergeMethod>,
    },
    /// The repository's pull requests in that state, as the list shows them: `rows`, each a
    /// `pull_request::Row`.
    PullRequests {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        state: PullRequestState,
    },
    /// The repository's latest GitHub Actions runs as the list shows them: an `actions::List`.
    WorkflowRuns {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        #[serde(default)]
        workflow: Option<u64>,
        #[serde(default)]
        this_branch: bool,
        #[serde(default)]
        state: Option<RunFilter>,
    },
    /// One run as its tab shows it: `page`, an `actions::Page`.
    WorkflowRun {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        run_id: u64,
    },
    /// What a finished job printed: `steps`, each an `actions::StepLog`, and whether its start was
    /// cut off, `truncated`.
    JobLog {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        job_id: u64,
    },
    /// Cancels or runs again the run. Answers with the `title` of what it did and the run's
    /// `page` afterwards.
    WorkflowRunAction {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        run_id: u64,
        action: WorkflowRunAction,
    },
    /// The issues of a Linear workspace the server is connected to, as the list shows them:
    /// `groups`, each a `linear::Group`. They are of one team or of all, assigned to the user or
    /// to anyone, and in a status of one of the kinds in `states` (without them `closed` says
    /// whether the completed and cancelled ones are among them), or with `search` the ones that
    /// have the words.
    LinearIssues {
        server_id: String,
        workspace: String,
        #[serde(default)]
        team: Option<String>,
        mine: bool,
        closed: bool,
        #[serde(default)]
        states: Vec<LinearStateKind>,
        #[serde(default)]
        search: Option<String>,
    },
    /// One issue as its tab shows it: `page`, a `linear::Page`. With `comment` that is said on
    /// the issue first.
    LinearIssue {
        server_id: String,
        workspace: String,
        issue: String,
        #[serde(default)]
        comment: Option<String>,
    },
    /// The issues of a Ricrac workspace the server is connected to, as the list shows them:
    /// `groups`, each a `ricrac::Group`, chosen as `LinearIssues` chooses them.
    RicracIssues {
        server_id: String,
        workspace: String,
        #[serde(default)]
        team: Option<String>,
        mine: bool,
        closed: bool,
        #[serde(default)]
        states: Vec<RicracStateKind>,
        #[serde(default)]
        search: Option<String>,
    },
    /// One Ricrac issue as its tab shows it: `page`, a `ricrac::Page`. With `comment` that is
    /// said on the issue first.
    RicracIssue {
        server_id: String,
        workspace: String,
        issue: String,
        #[serde(default)]
        comment: Option<String>,
    },
    /// What was done on the connected `servers`, or all of them, in the last `buckets` spans of
    /// `bucket_secs`, on a clock `utc_offset_secs` ahead of UTC: an `activity::View`. `kept`
    /// answers at once with what was last read, or the period's shape while nothing was.
    Activity {
        bucket_secs: u32,
        buckets: u32,
        utc_offset_secs: i32,
        #[serde(default)]
        servers: Option<Vec<String>>,
        #[serde(default)]
        kept: bool,
    },
    /// What the agents spent on the connected `servers`, or all of them, in the last `buckets`
    /// spans of `bucket_secs`, on a clock `utc_offset_secs` ahead of UTC: a `usage::View`. `kept`
    /// answers at once with what was last read, or the period with nothing in it while nothing was.
    Usage {
        bucket_secs: u32,
        buckets: u32,
        utc_offset_secs: i32,
        #[serde(default)]
        servers: Option<Vec<String>>,
        #[serde(default)]
        kept: bool,
    },
    /// How much of their plans the agents' accounts on the connected `servers`, or all of them,
    /// have used, asked of the servers: `sections`, each a `limits::Section`. `kept` answers at
    /// once with what was last read.
    Limits {
        #[serde(default)]
        kept: bool,
        #[serde(default)]
        servers: Option<Vec<String>>,
    },
    /// Uses one of an account's limit resets, `reset` being one of its options' ids, as its `target`
    /// says: a server's account or one of the gateway's. The threads its limit stopped stop waiting:
    /// those to continue at its reset continue. Answers once it is used.
    UseLimitReset {
        target: limits::ResetTarget,
        reset: String,
    },
    /// Searches the messages of every connected server's threads for `query`, a little after the
    /// last time it changed. `thread_search` events tell what was found; there is no reply.
    SearchThreads {
        query: String,
    },
    /// Ranks what the command panel offers for `query`: the client's `items`, with the chats
    /// `chats` asks for and, for a search, the threads whose messages have it. `panel` events
    /// answer, again as the servers find messages; there is no reply.
    RankPanel {
        /// A new number each time the panel opens: what is used and picked holds still until then.
        session: u64,
        query: String,
        #[serde(default)]
        items: Vec<crate::palette::Item>,
        #[serde(default)]
        chats: crate::palette::Chats,
        /// The thread shown now, which Recent leaves out.
        #[serde(default)]
        current: Option<String>,
    },
    /// Asks AI the `question` in the command panel, in place of the one before, whose answer it may
    /// go on from within a session. `items` are what the panel offers. `panel_answer` events tell how
    /// far it is; there is no reply.
    AskPanel {
        session: u64,
        question: String,
        #[serde(default)]
        items: Vec<crate::palette::Item>,
        #[serde(default)]
        current: Option<String>,
    },
    /// Stops answering the question asked last. There is no reply.
    StopAsking,
    /// The user picked the row `id` after typing `query`: it ranks first for that search a while.
    PanelPicked {
        query: String,
        id: String,
    },
    /// The files of the folder the thread works in, or the project's, whose paths fit `query`, a
    /// moment after it stops changing. Answers with a `project_search::FoundPaths`; one asked for
    /// since answers with an error.
    SearchPaths {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        query: String,
    },
    /// The lines of that folder's files that fit `query`, as `SearchPaths` is asked. Answers with
    /// a `project_search::FoundContents`.
    SearchContents {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        query: String,
        #[serde(default)]
        options: motile_protocol::wire::ContentOptions,
    },
    /// Markdown set for drawing, as `blocks`: what a description looks like before it is saved.
    /// A bot's `memory` has the files it names linked, `motile-memory:<path>`.
    Markdown {
        text: String,
        #[serde(default)]
        memory: bool,
    },
    /// The prompt that hands a line of a pull request and the user's note on it to the agent.
    /// Answers with `prompt`.
    LinePrompt {
        number: u64,
        url: String,
        head: String,
        path: String,
        line: u32,
        code: String,
        #[serde(default)]
        note: String,
    },
    /// The file at `path` in that folder, or with `blob` the image or the video a diff calls so.
    /// Answers with its `kind` and `size`, and for a text with its `lines` and `truncated` when
    /// they are only its start, for an image or a video with the `file` it is in on this device.
    /// A `code_spans` event follows with a text's highlighting. With `cached`, answers at once
    /// with the text as it was read ahead for a reply on screen, its `spans` with it, or fails.
    File {
        server_id: String,
        project_id: String,
        #[serde(default)]
        thread_id: Option<String>,
        path: String,
        #[serde(default)]
        blob: Option<String>,
        #[serde(default)]
        cached: bool,
    },
    /// Picks the model and effort a writer of the server runs, each automatic without. A server
    /// without `writers` in its info takes only the text model.
    SetWriter {
        server_id: String,
        purpose: WriterPurpose,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
    },
    /// What the server does with pull requests by itself: archiving threads and removing
    /// worktrees once their pull requests merge.
    SetPullRequestSettings {
        server_id: String,
        settings: PullRequestSettings,
    },
    /// Shows the server with one of `SERVER_ICONS` on every device of the account; `None`, or the
    /// icon its machine says it is, goes back to that one.
    SetServerIcon {
        server_id: String,
        #[serde(default)]
        icon: Option<String>,
    },
    /// Takes the server to be off some of the time, as a machine that sleeps, for the whole account:
    /// out of reach, it shows as off instead of failing.
    SetSometimesOff {
        server_id: String,
        sometimes_off: bool,
    },
    /// Has every device of the account use this iroh relay; `None` goes back to Motile's.
    SetRelay {
        url: Option<String>,
    },
    /// Backs every server up to the bucket, and keeps its keys on this device to give a server
    /// that has none; `None` stops. The first connected server checks the bucket before it is kept.
    SetBackup {
        bucket: Option<Bucket>,
    },
    /// What the server goes on with by itself: threads that reached their usage limit, and
    /// threads whose agents worked when it restarted.
    SetContinueSettings {
        server_id: String,
        settings: ContinueSettings,
    },
    /// Which account of its agent the server's threads take by themselves: new threads, and threads
    /// whose account reached its usage limit.
    SetAccountSwitching {
        server_id: String,
        settings: AccountSwitching,
    },
    /// Lets the server's agents see and use the apps on its screen, from each agent's next start.
    SetComputerUse {
        server_id: String,
        enabled: bool,
    },
    /// Has a Mac server open a page of System Settings → Privacy & Security, for whoever is at it.
    OpenPrivacySettings {
        server_id: String,
        pane: motile_protocol::wire::PrivacyPane,
    },
    /// Lets the server's agents answer the system's dialogs themselves, which hold the user's alert of
    /// one for a minute.
    SetAnswerDialogs {
        server_id: String,
        enabled: bool,
    },
    /// Has the server allow every tool call that agents with full access still ask for.
    SetAutoApprove {
        server_id: String,
        enabled: bool,
    },
    /// Has the server install each new release by itself, once no agent works there.
    SetAutoUpdate {
        server_id: String,
        enabled: bool,
    },
    /// The newest release the client found, which the servers that update themselves are told of.
    ReleaseFound {
        version: String,
    },
    /// The settings every server of the account has on, those linked later too.
    SetAllServers {
        continue_after_limits: bool,
        continue_after_restarts: bool,
        #[serde(default)]
        pick_account_for_new_threads: bool,
        #[serde(default)]
        switch_accounts_at_limits: bool,
        computer_use: bool,
        #[serde(default)]
        answer_dialogs: bool,
        #[serde(default)]
        auto_approve: bool,
        #[serde(default)]
        auto_update: bool,
    },
    /// Replaces which servers command which. Shown at once; the links as they were come back,
    /// and the answer carries the error, when the auth server doesn't keep them.
    SetServerLinks {
        links: Vec<ServerLink>,
    },
    /// Lists the servers in this order, by id, on every device: the `servers.order` preference.
    SetServerOrder {
        servers: Vec<String>,
    },
    /// Sets preferences, by name, on every device. Kept here until a server takes them.
    SetPreferences {
        preferences: BTreeMap<String, Value>,
    },
    /// This device's values from before preferences were kept on the servers, which count only
    /// while no device has set one since. Each name is taken once.
    SeedPreferences {
        preferences: BTreeMap<String, Value>,
    },
    /// Keeps where the servers sit on the links canvas, on every server.
    SetServerMap {
        map: ServerMap,
    },
    /// Moves an idle thread to the server `to`, linking the two both ways first where they aren't.
    /// Answers with the `thread_id` it goes on as there.
    MoveThread {
        server_id: String,
        thread_id: String,
        to: String,
    },
    /// Answers a thread's ask to link its server to another: links them `direction`, `"both"` or
    /// `"one_way"`, then allows it; without one refuses it.
    AnswerLink {
        server_id: String,
        thread_id: String,
        approval_id: String,
        #[serde(default)]
        direction: Option<String>,
    },
    /// Answers a thread's ask to move to another server, linking the two both ways first where
    /// they aren't.
    AnswerMove {
        server_id: String,
        thread_id: String,
        approval_id: String,
        allow: bool,
    },
    /// Says how the server's writer names the branches it makes. Without `instructions` the
    /// server goes back to its own.
    SetBranchInstructions {
        server_id: String,
        #[serde(default)]
        instructions: Option<String>,
    },
    /// Puts the server's own instructions for naming its branches back, and the random suffix on.
    ResetBranchNames {
        server_id: String,
    },
    /// Has the server end the name of each branch it makes with random characters.
    SetRandomBranchSuffix {
        server_id: String,
        enabled: bool,
    },
    /// Makes the image at `path` on the server the project's icon. Without `path` the project
    /// goes back to the icon found in its folder.
    SetProjectIcon {
        server_id: String,
        project_id: String,
        #[serde(default)]
        path: Option<String>,
    },
    /// Answers with the `path` of an image, a video or a file an agent sent on this device, once it
    /// is here: one that isn't is fetched from the server, and `media_progress` events say how far
    /// that is.
    Media {
        server_id: String,
        media_id: String,
    },
    /// Stops fetching the image, the video or the file. The `media` commands waiting for it answer
    /// with an error.
    CancelMedia {
        media_id: String,
    },
    /// Answers with `media_bytes`, what the fetched images, videos and files take on this device,
    /// and `media_limit`, what they may take.
    Storage,
    /// Removes the fetched images, videos and files. The servers still have them.
    ClearMedia,
    /// Changes this device's voice settings: the fields given. `voice_settings` follows.
    VoiceSet {
        #[serde(flatten)]
        change: crate::voice::Change,
    },
    /// Replaces the dictionary of the project on the server, which every device then uses.
    VoiceProjectWords {
        server: String,
        project: String,
        words: Vec<VoiceWord>,
    },
    /// The project's dictionary as this device last heard it: answers with `server`, `project` and
    /// `words`, and a `voice_project_words` event says the same.
    VoiceProjectWordsGet {
        server: String,
        project: String,
    },
    /// Starts fetching the model on `machine`, this device for `null` or a server, or goes on with it.
    /// Its progress comes as `voice_models` events.
    VoiceModelDownload {
        #[serde(default)]
        machine: Option<String>,
        model: String,
    },
    /// Stops fetching the model and removes what came of it.
    VoiceModelCancel {
        #[serde(default)]
        machine: Option<String>,
        model: String,
    },
    /// Removes the model from the machine; a file of the user's is only forgotten.
    VoiceModelRemove {
        #[serde(default)]
        machine: Option<String>,
        model: String,
    },
    /// Selects a model that is on the machine.
    VoiceModelUse {
        #[serde(default)]
        machine: Option<String>,
        model: String,
    },
    /// Selects a Whisper file at `path` on the machine; it is listed as the model `existing`.
    VoiceModelUseExisting {
        #[serde(default)]
        machine: Option<String>,
        path: String,
    },
    /// Frees the memory the machine's model takes.
    VoiceModelUnload {
        #[serde(default)]
        machine: Option<String>,
    },
    /// How the machine runs its models; those left out stay.
    VoiceModelSettings {
        #[serde(default)]
        machine: Option<String>,
        #[serde(default)]
        device: Option<Device>,
        #[serde(default)]
        idle_unload_secs: Option<u64>,
        #[serde(default)]
        streaming: Option<bool>,
    },
    /// Keeps a cloud provider's key or model on the server. The key never comes back.
    VoiceProviderSet {
        server: String,
        provider: Provider,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        model: Option<String>,
    },
    /// Starts a dictation of 16-bit samples at `sample_rate`, with the dictionary of `project` if
    /// one is given. Answers with its `session`. A `raw` one, a test of the model, finishes without
    /// the dictionaries, the fillers and the cleanup.
    VoiceStart {
        target: crate::voice::Target,
        #[serde(default)]
        project: Option<crate::voice::ProjectRef>,
        sample_rate: u32,
        #[serde(default)]
        raw: bool,
    },
    /// What was recorded since the last: 16-bit little-endian mono samples, in base64.
    VoiceAudio {
        session: String,
        pcm: String,
    },
    /// Ends the dictation. Answers with its `text`, written out and polished as the settings say,
    /// and a `notice` when the cleanup failed and it went in as heard; an error only when it
    /// couldn't be written out. `draft` is what it goes into, for the cleanup. Empty when nothing
    /// was said. `voice_phase` events say what it does meanwhile.
    VoiceFinish {
        session: String,
        #[serde(default)]
        draft: Option<String>,
    },
    /// Drops the dictation.
    VoiceCancel {
        session: String,
    },
    /// Has a finishing dictation answer without the cleanup.
    VoiceSkipCleanup {
        session: String,
    },
    /// Polishes what the client's own recognizer wrote out: the dictionaries, the fillers and the
    /// cleanup. Answers with `text`, and a `notice` when the cleanup failed and it is as heard.
    VoicePolish {
        text: String,
        #[serde(default)]
        project: Option<crate::voice::ProjectRef>,
        #[serde(default)]
        draft: Option<String>,
    },
    /// The terms a recognizer should expect: the project's dictionary and this device's. Answers
    /// with `terms`.
    VoiceHints {
        #[serde(default)]
        project: Option<crate::voice::ProjectRef>,
    },
    /// The rows of the thread the client shows now. The text files their replies name are read
    /// ahead, for `file` with `cached`.
    InView {
        thread_id: String,
        row_ids: Vec<String>,
    },
    /// Asks for the highlighting of the code in rows that came without it.
    Highlight {
        thread_id: String,
        row_ids: Vec<String>,
    },
    /// What the user did to the node `node` of the program in the row: its id in the row's tree.
    Ui {
        thread_id: String,
        row_id: String,
        node: String,
        event: UiEvent,
    },
    /// Whether the user allows the command a program asked to run with a `ui_confirm` event.
    UiConfirm {
        thread_id: String,
        row_id: String,
        call_id: u64,
        allow: bool,
    },
    /// Opens a bot's page: `page` follows with its program's tree, again whenever the bot saves it,
    /// and `page_gone` once it is deleted. The tree changes through `ui_patch` events of the bot's
    /// chat with the page's `row_id`, and `ui` and `ui_confirm` take that row id. One page of a bot
    /// is open at a time.
    OpenPage {
        server_id: String,
        bot_id: String,
        slug: String,
    },
    ClosePage {
        bot_id: String,
    },
    /// Opens or closes a group of tool calls or a turn's fold.
    ToggleRow {
        thread_id: String,
        row_id: String,
    },
    /// Sends the rows of what the agent did that the tool call `agent_id` started, as
    /// `agent_rows` events, then keeps them current. One agent of a thread is open at a time.
    OpenAgent {
        thread_id: String,
        agent_id: String,
    },
    CloseAgent {
        thread_id: String,
    },
    /// Where the client left the thread's transcript, or with `agent_id` the agent's: `at` a row,
    /// or without it at or near the end. The transcript opens there again; an agent's until the client quits.
    KeepPlace {
        thread_id: String,
        #[serde(default)]
        agent_id: Option<String>,
        #[serde(default)]
        at: Option<ScrollAt>,
    },
    /// Finds `query` in the thread, as a browser finds in a page, and answers with `found`. The
    /// current match is the one in `item_id` when it has one, or else the first from the current
    /// match, or without one from `from`, where the client shows the thread. Each time the current
    /// match moves, `reveal` brings it into sight.
    Find {
        thread_id: String,
        query: String,
        #[serde(default)]
        from: Option<FindFrom>,
        #[serde(default)]
        item_id: Option<String>,
    },
    /// Moves to the next match, or with `back` the one before.
    FindStep {
        thread_id: String,
        #[serde(default)]
        back: bool,
    },
    FindEnd {
        thread_id: String,
    },
    /// Has at least the newest `count` of the thread's images and videos loaded for the Media tab,
    /// and sends them with `thread_media`: those kept on this device at once, and what the server
    /// has behind them. What changes of them comes the same way as long as the thread is open.
    /// `again` sends all that are loaded, for a view that has none of them yet.
    ListMedia {
        thread_id: String,
        count: usize,
        #[serde(default)]
        again: bool,
    },
    /// The same for the viewer, which shows that file of that item: loads those around it.
    ViewMedia {
        thread_id: String,
        item: String,
        media: String,
        #[serde(default)]
        again: bool,
    },
    /// Has the thread's latest `count` highlights loaded for its Highlights tab, and sends them with
    /// `thread_highlights`, those kept on this device at once. What changes of them comes the same
    /// way as long as the thread is open.
    ListHighlights {
        thread_id: String,
        count: usize,
    },
    /// Highlights `text`, selected in the row's text about `start`, in UTF-16 units. A highlight it
    /// overlaps grows into it.
    AddHighlight {
        thread_id: String,
        item_id: String,
        row_id: String,
        text: String,
        start: u32,
    },
    RemoveHighlight {
        thread_id: String,
        item_id: String,
        highlight_id: String,
    },
    /// Brings the highlight into sight and has it lit with `reveal`.
    RevealHighlight {
        thread_id: String,
        item_id: String,
        highlight_id: String,
    },
    /// Answers with `link`, the link a message writes to answer the highlight.
    HighlightLink {
        thread_id: String,
        item_id: String,
        highlight_id: String,
    },
    /// Brings the row of the item into sight, its turn loaded and its fold open, with `reveal`,
    /// lighting the image or the video `media` in it.
    RevealRow {
        thread_id: String,
        item_id: String,
        row_id: String,
        #[serde(default)]
        media: Option<String>,
    },
    /// Answers with `link`, the link a message writes to quote `text` of the reply `item_id`.
    QuoteLink {
        server_id: String,
        thread_id: String,
        item_id: String,
        text: String,
    },
    /// Answers with `link`, the link a message writes to answer the reply of the turn whose end is
    /// the row `row_id`.
    ReplyLink {
        thread_id: String,
        row_id: String,
    },
    /// Brings the reply a quote's or an answer's chip points at into sight, its thread open, and
    /// has it lit with `reveal`: the words quoted, or the reply's first row.
    RevealQuote {
        thread_id: String,
        written: String,
    },
    /// Asks for the turns before the first row, when the rows said there are some.
    LoadEarlier {
        thread_id: String,
    },
    /// Puts the thread's first turns in front of the loaded ones, with a gap row between them while
    /// turns are missing. Answers once they are here.
    LoadStart {
        thread_id: String,
    },
    /// Fetches the turns of a gap row that shows, a page from each side. Its rows come with a new
    /// gap row while turns are still missing.
    LoadGap {
        thread_id: String,
        row_id: String,
    },
    /// A tool row is open: fetches the whole input and output of one that came `cut`, and follows what
    /// one that runs prints until `LeaveToolCall`. Sent again each time such a row changes.
    LoadToolCall {
        thread_id: String,
        item_id: String,
    },
    LeaveToolCall {
        thread_id: String,
        item_id: String,
    },
    /// Lets go of the turns before the one that has the first of the last `keep_rows` rows.
    /// The client asks while it shows the end of a thread; the turns come back with `LoadEarlier`.
    TrimEarlier {
        thread_id: String,
        keep_rows: usize,
    },
    /// Reads `keybindings.json` again, and sends `keybindings` if it changed.
    ReloadKeybindings,
    /// Gives the command the key, in place of `replace` when that is one of its rules.
    SetKeybinding {
        command: String,
        key: String,
        #[serde(default)]
        when: Option<String>,
        #[serde(default)]
        replace: Option<Rule>,
    },
    RemoveKeybinding {
        rule: Rule,
    },
    /// Gives the command its default keys back.
    ResetKeybinding {
        command: String,
    },
    /// Answers with how a key being chosen reads (`caps`), the commands it clashes with
    /// (`conflicts`), the condition's unknown names (`unknown`) and what is wrong with it
    /// (`when_error`). `row` is the rule it takes the place of.
    CheckKeybinding {
        key: String,
        #[serde(default)]
        when: Option<String>,
        #[serde(default)]
        row: Option<Rule>,
    },
    /// Answers with the `path` of `keybindings.json`, made if there was none.
    KeybindingsFile,
    /// Whether the dropdown that shows a server's machine is open. While it is, `server_stats`
    /// events follow what the machine does.
    WatchServerStats {
        server_id: String,
        on: bool,
    },
    /// Whether a view shows the server's screen, at most `width` by `height` pixels. While one does,
    /// `screen` events say how it stands and its frames go to the frame sink; turning it on again
    /// only tells the server the new size. With a bot that has a screen of its own, that screen.
    WatchScreen {
        server_id: String,
        #[serde(default)]
        bot_id: Option<String>,
        on: bool,
        #[serde(default)]
        width: u32,
        #[serde(default)]
        height: u32,
    },
    /// What the user does to the server's screen, or the bot's, while it is watched.
    ScreenInput {
        server_id: String,
        #[serde(default)]
        bot_id: Option<String>,
        input: motile_protocol::screen::ScreenInput,
    },
    /// Whether a view shows the thread's terminal, `cols` by `rows`. While one does, `terminal`
    /// events say how it stands and what changed of it; turning it on again only tells the server
    /// the new size. `create` starts the terminal when the thread doesn't have it; a draft's, whose
    /// thread hasn't started, starts in `project_id`'s folder.
    WatchTerminal {
        server_id: String,
        thread_id: String,
        terminal_id: String,
        on: bool,
        #[serde(default)]
        cols: u16,
        #[serde(default)]
        rows: u16,
        #[serde(default)]
        create: bool,
        #[serde(default)]
        project_id: Option<String>,
    },
    /// What the user does to a terminal while it is watched.
    TerminalInput {
        terminal_id: String,
        input: motile_protocol::terminal::TerminalInput,
    },
    /// Ends the thread's terminal. Unless `force`, one that runs a program is left as it is, and
    /// the reply names the program as `busy`.
    CloseTerminal {
        server_id: String,
        thread_id: String,
        terminal_id: String,
        #[serde(default)]
        force: bool,
    },
    /// Whether a view that shows the account's gateway is open: the Gateway page or the Limits tab.
    /// While one is, the core stays connected to the gateway and `gateway` events follow its state.
    WatchGateway {
        on: bool,
    },
    /// Makes the code a gateway joins the account with. Answers with a `gateway::Enroll`.
    AddGateway,
    /// Removes the gateway from the account. The servers' Gateway accounts go with it.
    RemoveGateway,
    /// Starts signing an account of `agent` in on the gateway. Answers with the `url` to open and, for
    /// Codex, the `user_code` to enter there; the `gateway` event's `sign_in` follows it. `account` is
    /// the one it signs in again, if any.
    GatewaySignIn {
        agent: Agent,
        #[serde(default)]
        account: Option<String>,
    },
    /// Finishes Claude's sign-in with the code its page showed. Answers once the account is added.
    GatewayFinishSignIn {
        code: String,
    },
    /// Forgets the sign-in under way.
    GatewayCancelSignIn,
    /// Renames an account, sets its priority, or turns it on or off.
    GatewayUpdateAccount {
        account: String,
        change: AccountChange,
    },
    GatewayRemoveAccount {
        account: String,
    },
    /// A page of the gateway's request log, newest first, before the entry `before`, or only the
    /// requests that failed. Answers with `rows`, each a `gateway::LogRow`, and `more` when there are
    /// older ones.
    GatewayLog {
        #[serde(default)]
        before: Option<i64>,
        #[serde(default)]
        errors_only: bool,
    },
    /// A captured request in full. Answers with `request`, a `gateway::CapturedView`, or null when the
    /// gateway no longer has it.
    GatewayCaptured {
        entry: i64,
    },
    /// Starts or stops capturing requests in full: every request of one thread, or the next few.
    GatewayCapture {
        capture: Capture,
    },
    /// Adds the MCP at `url` to the gateway, with a key when `key` holds one (`header` empty for
    /// `Authorization`). Answers with `added`, the MCP server's id; or `sign_in`, the `url` to open
    /// and the `state` to finish with; or `needs_key` when it takes a key.
    McpServerAdd {
        url: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        header: String,
        #[serde(default)]
        key: String,
    },
    /// Signs an MCP server in again. Answers as `ConnectorAdd` does.
    McpServerSignIn {
        mcp_server: String,
    },
    /// Finishes a sign-in with the `motile://mcp` address it came back to. Answers with
    /// `added`.
    McpServerFinishSignIn {
        address: String,
    },
    /// Renames an MCP server, changes its slug or key, turns it or one of its tools on or off.
    McpServerUpdate {
        mcp_server: String,
        change: McpChange,
    },
    /// Gives an MCP server a new key.
    McpServerKey {
        mcp_server: String,
        #[serde(default)]
        header: String,
        key: String,
    },
    /// Asks an MCP server for its tools again.
    McpServerRefresh {
        mcp_server: String,
    },
    McpServerRemove {
        mcp_server: String,
    },
    /// A page of the calls agents made, newest first, before the call `before`, or only the ones
    /// that failed. Answers with `rows`, each a `MCP servers::CallRow`, and `more`.
    McpServerCalls {
        #[serde(default)]
        before: Option<i64>,
        #[serde(default)]
        errors_only: bool,
    },
    /// A call with its arguments and result. Answers with `call`, a `MCP servers::CallView`, or null.
    McpServerCall {
        call: i64,
    },
    /// The fields a tool is tried with. Answers with `fields`, each a `MCP servers::Field`.
    McpServerFields {
        mcp_server: String,
        tool: String,
    },
    /// Calls a tool with what its fields hold, by name. Answers with a `MCP servers::Answered`.
    McpServerTry {
        mcp_server: String,
        tool: String,
        #[serde(default)]
        values: serde_json::Map<String, serde_json::Value>,
    },
}

/// What a reveal lights for a while: part of the row's text, as finding lights its current match,
/// the outline of the whole reply the row starts, or the edge of an image or a video in the row.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Lit {
    Range,
    Reply,
    Media,
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// This device's notification settings, at start and whenever they change.
    Notifications {
        settings: alerts::Settings,
    },
    /// A server's alert, to show as `shown` says.
    Alert {
        alert: Alert,
        server_name: String,
        shown: alerts::Shown,
    },
    /// What every server's agents are doing, for the widgets, at start and whenever it changes.
    Work {
        servers: Vec<motile_protocol::alerts::ServerWork>,
    },
    /// How many threads alerted while the user was away from the client, for the app's badge, at
    /// start and whenever it changes. It is back to none once the client is in front.
    Badge {
        count: usize,
    },
    /// The threads whose names have `query`, and those whose messages have it, as far as the servers have answered:
    /// `searching` while some still may. What was found for a shorter search stays while it fits.
    ThreadSearch {
        query: String,
        searching: bool,
        /// The threads, bots and group chats whose names fit, best first, as the command panel
        /// ranks them.
        chats: Vec<crate::palette::Row>,
        matches: Vec<MatchView>,
    },
    /// What the command panel shows for `query`, `searching` while servers may still find
    /// messages.
    Panel {
        session: u64,
        query: String,
        sections: Vec<crate::palette::Section>,
        searching: bool,
    },
    /// The answer to the question asked last in the command panel, as far as it has come.
    PanelAnswer {
        session: u64,
        #[serde(flatten)]
        answer: crate::ask::Answer,
    },
    /// The keyboard shortcuts, at start and whenever they change.
    Keybindings {
        keybindings: KeybindingsView,
    },
    Account {
        account: AccountView,
    },
    /// Everything known from last time has been sent: the account, servers, projects and threads.
    Restored,
    Servers {
        servers: Vec<ServerView>,
    },
    /// A server of the last `Servers` is reached another way or in another time, and nothing else of
    /// what `Servers` says has changed.
    ServerPath {
        server_id: String,
        path: Option<PathKind>,
        rtt_ms: Option<u64>,
    },
    /// The account's preferences by name, the newest of each: before `Restored`, and whenever they
    /// change.
    Preferences {
        preferences: BTreeMap<String, Value>,
    },
    /// The account's backup, which follows `Servers`.
    Backup {
        backup: BackupView,
    },
    /// The settings every server has on, which follow `Servers`.
    AllServers {
        all_servers: crate::all_servers::AllServersView,
    },
    /// Which servers command which, where they sit on the canvas and what their agents do over
    /// each link, which follow `Servers`.
    ServerLinks {
        links: crate::server_links::LinksView,
    },
    /// All of a server's threads, replacing what the client had for it.
    Threads {
        server_id: String,
        threads: Vec<ThreadView>,
    },
    /// What makes the client's list of a server's threads whole again once it is back: those that are
    /// new or differ, and the ids of those that are gone, unless another server has them by now.
    ThreadsChanged {
        server_id: String,
        threads: Vec<ThreadView>,
        gone: Vec<String>,
    },
    ThreadUpsert {
        thread: Box<ThreadView>,
    },
    ThreadDeleted {
        thread_id: String,
    },
    /// All of a server's bots, replacing what the client had for it.
    Bots {
        server_id: String,
        bots: Vec<crate::bots::BotView>,
    },
    BotUpsert {
        bot: Box<crate::bots::BotView>,
    },
    BotDeleted {
        bot_id: String,
    },
    /// All of a server's group chats, replacing what the client had for it. Sent after `bots`.
    Groups {
        server_id: String,
        groups: Vec<crate::bots::groups::GroupView>,
    },
    GroupUpsert {
        group: Box<crate::bots::groups::GroupView>,
    },
    GroupDeleted {
        group_id: String,
    },
    /// The open page of a bot, with its program's tree in `ui`, as a program row's.
    Page {
        server_id: String,
        bot_id: String,
        chat_id: String,
        row_id: String,
        page: Box<crate::bots::PageView>,
        ui: Box<crate::render::openui::UiRow>,
    },
    /// The open page couldn't be shown: it was deleted, or its server couldn't send it.
    PageGone {
        bot_id: String,
        slug: String,
        message: String,
    },
    Projects {
        server_id: String,
        projects: Vec<ProjectView>,
    },
    /// The skills of a project on a server changed: a menu of them that is open asks again.
    SkillsChanged {
        server_id: String,
        project_id: String,
    },
    /// What a server's machine does while its dropdown is open, the rows saying "Offline" while it
    /// is away, or none when it can't say.
    ServerStats {
        server_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        stats: Option<crate::server_stats::StatsView>,
    },
    /// This device's voice settings, at start and whenever they change.
    VoiceSettings {
        #[serde(flatten)]
        settings: crate::voice::Settings,
    },
    /// A project's dictionary, when it is first known and whenever it changes.
    VoiceProjectWords {
        server: String,
        project: String,
        words: Vec<VoiceWord>,
    },
    /// The voice models of `machine`, `null` for this device, whenever they change. A server that
    /// never sends them takes no dictations.
    VoiceModels {
        machine: Option<String>,
        #[serde(flatten)]
        models: VoiceModels,
    },
    /// The cloud providers a server forwards dictations to.
    VoiceProviders {
        server: String,
        providers: Vec<VoiceProvider>,
    },
    /// All a dictation says so far, while it is recorded.
    VoiceText {
        session: String,
        text: String,
    },
    /// What a finishing dictation does: `transcribing`, then `cleaning_up` once the cleanup starts.
    VoicePhase {
        session: String,
        phase: crate::voice::Phase,
    },
    /// How a watched server's screen stands.
    Screen {
        screen: crate::screen::ScreenView,
    },
    /// The text copied on a watched screen's server, for the client to copy too.
    ScreenClipboard {
        screen_id: String,
        text: String,
    },
    /// How a watched terminal stands, and what changed of it.
    Terminal {
        terminal: crate::terminal::TerminalView,
    },
    /// What a server's dropdown shows before its machine answers, and once it can't, at start.
    StatsPlaceholders {
        loading: crate::server_stats::StatsView,
        unknown: crate::server_stats::StatsView,
    },
    /// How far a server's download of its update is. `total` is missing when it isn't known. With
    /// `waiting` the update is installed and the server restarts once its agents have finished.
    ServerUpdate {
        server_id: String,
        received: u64,
        total: Option<u64>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        waiting: bool,
    },
    /// A stage of a `git_run` has started, in the project's folder or in the worktree of the thread.
    GitProgress {
        project_id: String,
        thread_id: Option<String>,
        stage: GitStage,
    },
    /// How much of an image, a video or a file an agent sent has arrived from its server.
    MediaProgress {
        id: String,
        received: u64,
        size: u64,
    },
    /// How much of a file has been sent to its server.
    UploadProgress {
        key: String,
        sent: u64,
        size: u64,
    },
    /// Replace `remove` rows at `start` with `rows`. With `reset` the client's rows are dropped first.
    /// `earlier` says that the thread has turns before the first row.
    Rows {
        thread_id: String,
        reset: bool,
        start: usize,
        remove: usize,
        rows: Vec<Row>,
        earlier: bool,
        /// With `reset`, where the client left the transcript, which shows that in place of the end.
        #[serde(skip_serializing_if = "Option::is_none")]
        at: Option<ScrollAt>,
        /// In a chat, when a message sent from then on gets the time above it: the client shows
        /// the time above the message on its way too, so that nothing moves when it arrives.
        #[serde(skip_serializing_if = "Option::is_none")]
        time_after: Option<f64>,
        /// With `reset`, the thread has rows its server hasn't sent yet, and none are here. They come
        /// next, or `live` without them.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        loading: bool,
    },
    /// What finding in the thread found: how many matches, which is the current one, and where
    /// they are in the rows the client has. Sent again whenever those rows change. `ready` once
    /// the whole thread has been searched.
    Found {
        thread_id: String,
        query: String,
        count: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        current: Option<usize>,
        rows: Vec<FoundRow>,
        ready: bool,
    },
    /// Scroll the row into sight, and with `range` that part of its text, `[start, length]` in
    /// UTF-16 units. With `lit`, light it for a while: the range as finding lights its current
    /// match, or the row.
    Reveal {
        thread_id: String,
        row_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        range: Option<[u32; 2]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        lit: Option<Lit>,
        /// The image or the video of the row a `media` lighting lights.
        #[serde(skip_serializing_if = "Option::is_none")]
        media: Option<String>,
    },
    /// Whether the thread has caught up with its server, so that what arrives from now on is new.
    Live {
        thread_id: String,
        live: bool,
    },
    /// Some of the thread's images and videos, the oldest first, and where they go in the list.
    ThreadMedia {
        thread_id: String,
        list: Listed,
        #[serde(flatten)]
        change: Change,
    },
    /// The thread's highlights as far as they are loaded, the latest first, and how many it has in all.
    /// `loaded` once they are the server's, and `error` when the server couldn't be asked.
    ThreadHighlights {
        thread_id: String,
        highlights: Vec<HighlightView>,
        total: usize,
        loaded: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The agents the thread's agent has started, in the order it started them.
    Agents {
        thread_id: String,
        agents: Vec<AgentView>,
    },
    /// The same as `rows`, for the transcript of the agent that is open.
    AgentRows {
        thread_id: String,
        agent_id: String,
        reset: bool,
        start: usize,
        remove: usize,
        rows: Vec<Row>,
        #[serde(skip_serializing_if = "Option::is_none")]
        at: Option<ScrollAt>,
    },
    Spans {
        thread_id: String,
        row_id: String,
        spans: Spans,
    },
    /// Changes the tree of a program row, in the transcript or in the open agent's.
    UiPatch {
        thread_id: String,
        row_id: String,
        ops: Vec<UiOp>,
    },
    /// A program asks to run `command` in the thread's folder: the client asks the user, and
    /// answers with `ui_confirm`.
    UiConfirm {
        thread_id: String,
        row_id: String,
        call_id: u64,
        command: String,
    },
    /// A program of the thread opens a web page in the browser.
    OpenUrl {
        thread_id: String,
        url: String,
    },
    /// A program of the thread copies text to the clipboard.
    Copy {
        thread_id: String,
        text: String,
    },
    /// The highlighting of what the command `id` answered with: the spans of each line of its
    /// file number `file`, counted from the line's start.
    CodeSpans {
        id: u64,
        file: usize,
        lines: Vec<Vec<u32>>,
    },
    Activity {
        thread_id: String,
        activity: Activity,
        /// The tool calls the turn waits with, worded for a person.
        waiting: Vec<Waiting>,
        /// How much of its context window the session takes, worded.
        #[serde(skip_serializing_if = "Option::is_none")]
        context: Option<limits::ContextFill>,
        /// Its server is out of reach: this is what the agent did when the client last reached it.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        out_of_reach: bool,
    },
    /// The thread couldn't be opened on its server.
    ThreadError {
        thread_id: String,
        message: String,
    },
    /// The account's gateway, as the Gateway page shows it, whenever that changes.
    Gateway {
        gateway: Box<gateway::View>,
    },
    /// The sign-ins that stopped working, of the servers' and the gateway's accounts and its MCP
    /// servers, at start and whenever that changes.
    SignIns {
        sign_ins: Vec<SignIn>,
    },
    /// The messages on their way to their servers, oldest first, at start and whenever that
    /// changes. One that couldn't be sent yet says why in `error`.
    Outbox {
        messages: Vec<Outgoing>,
    },
    /// A message of the outbox reached its server, in `thread_id`. `draft_id` is the draft the
    /// thread was started from, whose id a server from before thread ids doesn't give it.
    Sent {
        message_id: String,
        thread_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        draft_id: Option<String>,
    },
    /// A message of the outbox won't be sent, for `error`: it goes back to where it was written.
    Unsent {
        message: Box<Outgoing>,
        error: String,
    },
    Reply {
        id: u64,
        ok: bool,
        /// The answer, or `{"error": …, "offline": …}`, `offline` when the server couldn't be reached.
        value: Value,
        /// The thread whose rows the command changed, which the client has to show before it hears
        /// the answer.
        #[serde(skip)]
        after_rows_of: Option<String>,
    },
    /// The answer to the `replay` command `id`.
    Replayed {
        id: u64,
        events: Vec<Event>,
    },
}

impl Event {
    /// The thread the event belongs to, which only the window that has it open is told of. Its events
    /// reach the client in order, an answer that follows its rows among them.
    pub fn thread_id(&self) -> Option<&str> {
        match self {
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
            | Event::ThreadError { thread_id, .. }
            | Event::OpenUrl { thread_id, .. }
            | Event::Copy { thread_id, .. } => Some(thread_id),
            Event::Page { chat_id, .. } => Some(chat_id),
            Event::Reply { after_rows_of, .. } => after_rows_of.as_deref(),
            _ => None,
        }
    }

    /// The command the event answers, or highlights the answer of.
    pub fn answers(&self) -> Option<u64> {
        match self {
            Event::Reply { id, .. } | Event::CodeSpans { id, .. } => Some(*id),
            _ => None,
        }
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct AccountView {
    pub signed_in: bool,
    pub user: Option<User>,
    pub device_key: String,
    pub auth_url: String,
    /// Set when the auth server couldn't be reached and this is the last known state.
    pub error: Option<String>,
    /// The account's own iroh relay, which its devices use in place of Motile's.
    pub relay: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ServerView {
    pub id: String,
    pub name: String,
    /// The name cut short, for the places a long name crowds.
    pub short_name: String,
    pub platform: String,
    /// Off some of the time: out of reach, it shows as off.
    pub sometimes_off: bool,
    /// The icon it is shown with, one of `SERVER_ICONS`: the one chosen for it, else `detected_icon`.
    pub icon: String,
    /// The icon its machine says it is, or the default one.
    pub detected_icon: String,
    /// The version the account's other servers keep an update to for it, until it is back.
    pub queued_update: Option<String>,
    /// What its machine has, once it has said.
    pub machine: Option<crate::server_stats::MachineView>,
    /// The server was removed from the account: its threads are copies, which can be read and
    /// searched and go on only on another server.
    pub removed: bool,
    /// It is being deleted completely.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleting: bool,
    pub state: State,
    pub error: Option<String>,
    pub path: Option<PathKind>,
    pub rtt_ms: Option<u64>,
    /// When this client lost its connection to the server, in seconds since the epoch, while it is
    /// lost; none for a server it hasn't reached since it started.
    pub offline_since: Option<f64>,
    /// From the server itself; from the cache until it has connected.
    pub info: Option<ServerInfo>,
    /// The names of its models that have a shorter one, by model id, for the model picker, and of
    /// those its threads and bots run that it doesn't list.
    pub short_model_names: HashMap<String, String>,
    /// The account a new thread is better off starting on, by account id and model id: the one of
    /// the same agent that runs the model and that `motile_protocol::select` ranks first.
    pub roomier_accounts: HashMap<String, HashMap<String, String>>,
    /// What each of its agents' accounts has used of its limits, by account id.
    pub account_limits: HashMap<String, Vec<limits::Row>>,
    /// The limit resets of each of its agents' accounts that holds some, by account id.
    pub account_resets: HashMap<String, limits::Resets>,
    /// The name of the gateway's account whose limits a Gateway account's are: the one a new thread
    /// would start on, by account id.
    pub next_accounts: HashMap<String, String>,
    /// Its agents' accounts, each agent's in the order a new thread would choose them.
    pub accounts_by_room: Vec<String>,
    /// How its copies of the account's other servers' threads stand. None for a removed server.
    pub sync: Option<SyncView>,
    /// None for a server that can't give its agents its screen.
    pub computer_use: Option<crate::computer_use::ComputerUseView>,
    /// What the Screen tab shows in place of the picture: what the server's screen still needs.
    pub screen_setup: Option<crate::computer_use::ScreenSetupView>,
    /// What a Mac server says while its program lacks Full Disk Access.
    pub full_disk_access: Option<crate::computer_use::FullDiskAccessView>,
    /// The servers it controls over its links, and those that control it.
    pub access: ServerAccess,
    /// A removed server's bots that another server can take over.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub copied_bots: Vec<CopiedBotView>,
    /// The connected servers that can take them over, by id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bot_takers: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CopiedBotView {
    pub id: String,
    pub name: String,
    pub face: motile_protocol::wire::BotFace,
}

impl CopiedBotView {
    pub fn of(bot: &motile_protocol::wire::CopiedBot) -> Self {
        Self { id: bot.id.clone(), name: bot.name.clone(), face: bot.face }
    }
}

/// The servers a server's threads and bots work on, it first then those it links to, and the
/// servers that link to it, whose threads and bots work on it.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct ServerAccess {
    pub controls: Vec<AccessServer>,
    /// "Controls", over `controls_text`.
    pub controls_title: String,
    /// Their names on a line: "studio, lab, workshop".
    pub controls_text: String,
    pub controlled_by: Vec<AccessServer>,
    /// "Controlled By", over `controlled_by_text`.
    pub controlled_by_title: String,
    /// "laptop, office", or empty when none does.
    pub controlled_by_text: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct AccessServer {
    pub id: String,
    pub name: String,
    /// Its icon, one of `SERVER_ICONS`, as it is shown everywhere else.
    pub icon: String,
}

/// The account's S3 bucket, which every server backs up to and syncs through.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BackupView {
    /// From this device, or from a server that uses it; its secret only when this device keeps it.
    /// None while there is no backup.
    pub bucket: Option<Bucket>,
    /// "motile on 4f1c.r2.cloudflarestorage.com", or what a backup does while there is none.
    pub description: String,
    /// This device keeps the keys and gives them to a server that has none.
    pub saved: bool,
}

/// What the settings say under a server of the copies it keeps of the others' threads.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SyncView {
    pub state: SyncState,
    /// "Synced", "Syncing · 48%", "Couldn't sync from vibe", "Not syncing".
    pub text: String,
    /// Why the last round couldn't copy to it.
    pub error: Option<String>,
    /// When a round last left its copies whole, in seconds since the epoch.
    pub synced_at: Option<f64>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Synced,
    Copying,
    Waiting,
    Failed,
    Off,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ProjectView {
    #[serde(flatten)]
    pub project: Project,
    /// The same on every server that has the project: its repository's origin, or "no-project".
    pub key: String,
    /// The project's icon as a file on this device, once it has been fetched from the server.
    pub icon_path: Option<String>,
    /// The git button for its repository: what it does and the menu behind it.
    pub git_control: Option<Control>,
    /// The same for each of its worktrees that git has been read in, by the worktree's path.
    pub worktree_controls: HashMap<String, Control>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ThreadView {
    #[serde(flatten)]
    pub thread: Thread,
    pub server_id: String,
    /// A turn ended since the user last looked at the thread on this device.
    pub unread: bool,
    /// It woke from a snooze by itself since the user last looked at it on this device.
    pub woke: bool,
    /// Where the sidebar lists it.
    pub section: Section,
    /// Its server was asked to delete it and hasn't yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleting: bool,
    /// How the agents its agent started are doing, theirs too, when it started any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Children>,
    /// It moved to another server, or came from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved: Option<Moved>,
    /// It goes to another server and isn't there yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moving_to: Option<MovingTo>,
    /// Its goal as the line at the end of its transcript shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_shown: Option<GoalView>,
    /// It moved on to another server and is kept here to read: it has no composer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Its server is out of reach: this is how the thread was when the client last reached it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub out_of_reach: bool,
    /// It holds so many of the user's messages that deleting it asks for words to be typed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub long: bool,
    /// What the user picked for its next message, where that isn't what it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick: Option<Pick>,
    /// Its replies can be forked. It can be forked from its last one while its agent rests.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forks: bool,
    /// The thread it was forked from, by its id, while it has something new to merge back there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merges_into: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Pick {
    #[serde(flatten)]
    pub settings: RunSettings,
    /// What the message switches the thread to, when another agent, account or model answers it. Sent
    /// while the agent works, it waits for the turn to end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switches_to: Option<HandoffLabel>,
}

/// The part of the sidebar a thread is listed in.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Active,
    /// Its agent, or an agent it started, works or monitors, and nothing waits for the user.
    Working,
    Snoozed,
    Archived,
}

/// The agents a thread's agent started, and theirs, as the thread shows them.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Children {
    /// How many of them work.
    pub running: u32,
    /// The agents of the first few that work, the first started first, whose avatars stand side
    /// by side.
    pub working: Vec<motile_protocol::wire::Agent>,
    /// The ones that wait for the user, the one that has waited longest first.
    pub waiting: Vec<WaitingChild>,
    /// What the thread says of those that wait: "Run greet.py needs your approval",
    /// "2 agents need you".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_text: Option<String>,
    /// How many work, as the agents strip says it before "working": "1 agent", "3 agents".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_count: Option<String>,
    /// What the thread says while they work: "1 agent working", "3 agents working".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_text: Option<String>,
    /// What stopping the thread asks first while they work: "Stop 1 Agent?", "Stop 3 Agents?".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_question: Option<String>,
    /// A side chat of the thread works. Its agents aren't the thread's, and stopping it leaves them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub side_chats_work: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WaitingChild {
    pub thread_id: String,
    pub title: String,
    pub ask: motile_protocol::wire::Ask,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_flat_json_objects_tagged_by_type() {
        let json = r#"{"id": 7, "type": "request", "server_id": "h",
            "request": {"type": "update", "thread_id": "t", "change": {"done": true}}}"#;
        let envelope: Envelope = serde_json::from_str(json).unwrap();

        assert_eq!(envelope.id, 7);
        let Command::Request { server_id, request: Request::Update { thread_id, change } } = envelope.command else {
            panic!("expected an update request");
        };
        assert_eq!(
            (server_id.as_str(), thread_id.as_str(), change.archived, change.title),
            ("h", "t", Some(true), None)
        );

        let send: Envelope = serde_json::from_str(
            r#"{"id": 8, "type": "send", "server_id": "h", "thread_id": "t", "new_thread": null, "text": "hi"}"#,
        )
        .unwrap();
        assert!(matches!(send.command, Command::Send { attachments, .. } if attachments.is_empty()));

        let media: Envelope =
            serde_json::from_str(r#"{"id": 9, "type": "media", "server_id": "h", "media_id": "m.png"}"#).unwrap();
        assert!(matches!(media.command, Command::Media { media_id, .. } if media_id == "m.png"));
    }

    #[test]
    fn gateway_commands_name_their_account_and_entry_apart_from_the_commands_id() {
        let json = r#"{"id": 3, "type": "gateway_update_account", "account": "org-1",
            "change": {"type": "priority", "priority": 2}}"#;
        let envelope: Envelope = serde_json::from_str(json).unwrap();
        let Command::GatewayUpdateAccount { account, change: AccountChange::Priority { priority } } = envelope.command
        else {
            panic!("expected an account's priority");
        };
        assert_eq!((envelope.id, account.as_str(), priority), (3, "org-1", 2));

        let capture: Envelope = serde_json::from_str(
            r#"{"id": 4, "type": "gateway_capture", "capture": {"type": "thread", "server": "s", "thread": "t"}}"#,
        )
        .unwrap();
        assert!(matches!(capture.command, Command::GatewayCapture { capture: Capture::Thread { .. } }));

        let captured: Envelope = serde_json::from_str(r#"{"id": 5, "type": "gateway_captured", "entry": 9}"#).unwrap();
        assert!(matches!(captured.command, Command::GatewayCaptured { entry: 9 }));
    }

    #[test]
    fn a_thread_is_sent_flat_with_its_server() {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "t", "title": "T", "project_id": "p", "cwd": "/srv", "agent": "claude", "model": null,
            "effort": null, "access": "accept_edits", "created_at": 1.0, "updated_at": 2.0,
            "done_at": null, "undone_at": null, "running": true, "needs_approval": false, "turn_ended_at": null, "rev": 3,
        }))
        .unwrap();
        let event = Event::ThreadUpsert {
            thread: Box::new(ThreadView {
                thread,
                server_id: "h".into(),
                unread: false,
                woke: false,
                section: Section::Active,
                deleting: false,
                children: None,
                moved: None,
                moving_to: None,
                goal_shown: None,
                read_only: false,
                out_of_reach: false,
                long: false,
                pick: None,
                forks: false,
                merges_into: None,
            }),
        };
        let json = serde_json::to_value(event).unwrap();

        assert_eq!(json["type"], "thread_upsert");
        assert_eq!(json["thread"]["server_id"], "h");
        assert_eq!(json["thread"]["access"], "accept_edits");
        assert_eq!(json["thread"]["running"], true);
    }
}
