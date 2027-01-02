//! The server and a client's connection talking over real iroh connections on this machine, with
//! `scripts/fake-agent` standing in for Claude Code and Codex.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures_util::{SinkExt, StreamExt};
use motile_core::away::Away;
use motile_core::cache::Cache;
use motile_core::connection::{Connection, Follow, MAX_FILE_BYTES, ServerAddr, bind};
use motile_core::link::{Link, LinkEvent, State};
use motile_core::outbox::{Outbox, Outgoing};
use motile_core::sync::{self as relay, Origin};
use motile_protocol::alerts::AlertKind;
use motile_protocol::ask::{AskRow, LookIn, Lookup, Plan, Question};
use motile_protocol::auth_api::ServerLink;
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::gateway_wire::{AccountStatus, GatewayAccount, GatewayReply, GatewayRequest, WsMessage};
use motile_protocol::identity::DeviceKey;
use motile_protocol::link::{
    BOTH_WAYS, DIRECTION, LINK_ASK_TOOL, LinkAsk, LinkReply, LinkRequest, MOVE_ASK_TOOL, MoveAsk, RemoteCaller,
};
use motile_protocol::paths;
use motile_protocol::voice::{ModelStatus, Provider, VoiceEngine, VoiceModels, VoiceWord};
use motile_protocol::wire::{
    Access as AgentAccess, Activity, Actor, Agent, AgentAccount, AgentLimits, AllServers, Approval, Ask, Bot,
    BotChange, BotColor, BotFace, BotFile, BotShape, CONTINUE_PROMPT, Change, CheckStatus, ClientForm, ClientInfo,
    ClientKind, ComputerUse, ComputerUseState, ContextUsed, CopiedThread, DialogKind, DiffScope, EngagedRecord,
    EventKind, EveryServerSetting, FileKind, ForkPoint, GitAction, GitHubState, GitStage, GitStatus, Goal, GoalState,
    GroupChat, Highlight, HighlightAt, Interruption, Item, ItemKind, LimitWindow, LineComment, MemoryVersion,
    MergeMethod, Mergeable, Message, MissedRuns, Moving, NewBot, NewGroup, NewRoutine, NewThread, NewWorktree,
    Preference, Preferences, Project, ProviderSignIn, PullRequestAction, PullRequestDetail, PullRequestEdit,
    PullRequestState, Queued, ReactionKind, Request, RestartWhen, ReviewVerdict, Routine, RunFilter, RunOutcome,
    RunSettings, RunState, ServerInfo, ServerReason, ServerUpdate, Side, SignInEnd, Skill, SkillMention, SkillSource,
    Thread, ThreadChange, Tokens, ToolCall, ToolStatus, Trigger, TurnChanges, TurnOutcome, TurnStarter, TurnSummary,
    UsageBucket, Variable, WatchCheck, WorkflowRunAction, WorktreeCleanup, WriterPurpose, bot_project_id,
};
use motile_server::access::{Access, Named};
use motile_server::agents::environment::Environment;
use motile_server::alerts::Alerts;
use motile_server::backup::{Backup, homes};
use motile_server::gateway;
use motile_server::hub::{Caller, Hub};
use motile_server::links::Links;
use motile_server::mcp;
use motile_server::serve::{BindOptions, Server};
use motile_server::store::{Store, TitleSource};
use motile_server::voice::Voice;
use serde_json::json;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WebSocketMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// When something that should have come counts as never coming. A busy Windows runner holds a process
/// up for half a minute.
const TIMEOUT: Duration = Duration::from_secs(120);

fn repo_file(path: &str) -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)).unwrap()
}

/// Puts one of the repo's Python stand-ins in `bin` as the program `name`: on Windows, which
/// runs no script by its first line, as a `.cmd` that runs it with Python, and as an `sh` script
/// that does for Git Bash, which runs no `.cmd` by its bare name.
fn place_program(bin: &Path, name: &str, script: &Path) -> PathBuf {
    std::fs::create_dir_all(bin).unwrap();
    if cfg!(windows) {
        let launcher = bin.join(format!("{name}.cmd"));
        let state = if name == "gh" { "@set \"FAKE_GH_STATE=%~dp0fake-gh.json\"\r\n" } else { "" };
        let python = python().display().to_string();
        std::fs::write(&launcher, format!("{state}@\"{python}\" \"{}\" %*\r\n", script.display())).unwrap();
        let forward = |path: &Path| path.display().to_string().replace('\\', "/");
        let state = match name {
            "gh" => format!("export FAKE_GH_STATE=\"{}\"\n", forward(&bin.join("fake-gh.json"))),
            _ => String::new(),
        };
        let sh = format!("#!/bin/sh\n{state}exec \"{}\" \"{}\" \"$@\"\n", forward(Path::new(&python)), forward(script));
        std::fs::write(bin.join(name), sh).unwrap();
        return launcher;
    }
    let program = bin.join(name);
    std::fs::copy(script, &program).unwrap();
    program
}

/// Python as the tests' machine finds it, which the agents' cleared `PATH` may not.
fn python() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    motile_server::platform::find_executable("python", std::env::split_paths(&path)).expect("Python is installed")
}

/// The program `name` placed in `bin`, as Windows runs it.
fn program_in(bin: &Path, name: &str) -> PathBuf {
    if cfg!(windows) { bin.join(format!("{name}.cmd")) } else { bin.join(name) }
}

/// Puts the `sh` script `text` in `bin` as the program `name`, run by Git Bash on Windows.
fn place_sh(bin: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(bin).unwrap();
    let script = bin.join(name);
    std::fs::write(&script, text).unwrap();
    motile_server::platform::make_executable(&script).unwrap();
    if let Some(bash) = motile_server::platform::git_bash() {
        let launcher = format!("@\"{}\" \"{}\" %*\r\n", bash.display(), script.display());
        std::fs::write(bin.join(format!("{name}.cmd")), launcher).unwrap();
    }
}

/// The test's `PATH`: `bin` first, then the machine's.
fn test_path(bin: &Path) -> String {
    let machine = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&machine));
    std::env::join_paths(folders).unwrap().to_string_lossy().into_owned()
}

/// What Windows programs need of the machine's environment, which the agents' is cleared of.
fn system_variables() -> Vec<(String, String)> {
    let names: &[&str] = if cfg!(windows) {
        &[
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "PATHEXT",
            "TEMP",
            "TMP",
            "APPDATA",
            "LOCALAPPDATA",
            "PROGRAMDATA",
            "USERNAME",
        ]
    } else {
        &[]
    };
    let mut variables: Vec<(String, String)> =
        names.iter().filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?))).collect();
    if cfg!(windows) {
        variables.push(("PYTHONUTF8".to_string(), "1".to_string()));
        // Git for Windows' own config turns LF into CRLF in the files it checks out.
        variables.push(("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()));
    }
    variables
}

struct Harness {
    dir: tempfile::TempDir,
    server_key: DeviceKey,
    app_key: DeviceKey,
    address: ServerAddr,
    endpoint: Option<iroh::Endpoint>,
    hub: Arc<Hub>,
    access: Arc<Access>,
    variables: HashMap<String, String>,
    /// The account's servers and links, which the server is given again when it restarts.
    account: Option<AccountLinks>,
    /// What the server runs on, which ends with it.
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Harness {
    /// Waits for the server's tasks to drop, which ends the agents' processes before the test's does.
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            let _ = std::thread::spawn(move || runtime.shutdown_timeout(TIMEOUT)).join();
        }
    }
}

/// The account's servers and links as a test has them, and where each server is.
#[derive(Clone, Default)]
struct AccountLinks {
    servers: HashMap<String, Named>,
    links: Vec<ServerLink>,
    addresses: HashMap<String, std::net::SocketAddr>,
}

impl Harness {
    /// A server whose agents replay `fixture`, pausing `delay` seconds between lines.
    async fn start(fixture: &str, delay: &str) -> Self {
        Self::start_with(fixture, delay, &[]).await
    }

    /// `with_sessions`, as another server of `account`'s account.
    async fn with_sessions_as(fixture: &str, account: &Harness) -> Self {
        let variables = [("FAKE_AGENT_SESSIONS_FILE", "sessions.txt"), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
        Self::start_as(fixture, "0", &variables, DeviceKey::from_bytes(account.app_key.to_bytes())).await
    }

    /// A server whose agents keep a session of their own for each thread, refuse to resume one
    /// they never started, and record the prompts they are given.
    async fn with_sessions(fixture: &str, more: &[(&str, &str)]) -> Self {
        let mut variables =
            vec![("FAKE_AGENT_SESSIONS_FILE", "sessions.txt"), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
        variables.extend(more);
        Self::start_with(fixture, "0", &variables).await
    }

    /// Another server of the same account, which takes this one's client.
    async fn another(&self, fixture: &str) -> Self {
        let app_key = DeviceKey::from_bytes(self.app_key.to_bytes());
        Self::start_as(fixture, "0", &[], app_key).await
    }

    /// With `more` variables for the agents; a value that names a file names it in the server's folder.
    async fn start_with(fixture: &str, delay: &str, more: &[(&str, &str)]) -> Self {
        Self::start_as(fixture, delay, more, DeviceKey::generate()).await
    }

    async fn start_as(fixture: &str, delay: &str, more: &[(&str, &str)], app_key: DeviceKey) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let arguments_file = dir.path().join("arguments.txt");
        let mut variables = HashMap::from([
            // Programs a test stands in for, like GitHub's `gh`, are found in `bin` first.
            ("PATH".to_string(), test_path(&dir.path().join("bin"))),
            ("HOME".to_string(), dir.path().to_string_lossy().into_owned()),
            ("USERPROFILE".to_string(), dir.path().to_string_lossy().into_owned()),
            ("FAKE_AGENT_FIXTURE".to_string(), repo_file(fixture).to_string_lossy().into_owned()),
            ("FAKE_AGENT_DELAY".to_string(), delay.to_string()),
            ("FAKE_AGENT_RESET".to_string(), "2".to_string()),
            ("FAKE_AGENT_ARGUMENTS_FILE".to_string(), arguments_file.to_string_lossy().into_owned()),
        ]);
        variables.extend(system_variables());
        for (name, value) in more {
            let value = match value.ends_with(".txt") {
                true => dir.path().join(value).to_string_lossy().into_owned(),
                false => value.to_string(),
            };
            variables.insert(name.to_string(), value);
        }
        let server_key = DeviceKey::generate();
        let (served, runtime) = serve_apart(dir.path(), &server_key, &app_key, &variables, None, None, true).await;
        let (endpoint, address, hub, access) = served;
        let endpoint = Some(endpoint);
        let runtime = Some(runtime);
        Self { dir, server_key, app_key, address, endpoint, hub, access, variables, account: None, runtime }
    }

    /// Stops the server and starts it again on the same data and the same address.
    async fn restart(&mut self) {
        self.restart_and(true).await;
    }

    /// As `restart`, for a server that stops again before it continues the threads it cut off.
    async fn restart_before_continuing(&mut self) {
        self.restart_and(false).await;
    }

    /// Stops the server until it is restarted.
    async fn stop(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close().await;
        }
        // Everything the server started ends with it, as it does when a server's process stops.
        if let Some(runtime) = self.runtime.take() {
            tokio::task::spawn_blocking(move || runtime.shutdown_timeout(TIMEOUT)).await.unwrap();
        }
    }

    async fn restart_and(&mut self, continues: bool) {
        self.stop().await;
        let port = self.address.direct.map(|address| address.port());
        let account = self.account.as_ref();
        let (served, runtime) =
            serve_apart(self.dir.path(), &self.server_key, &self.app_key, &self.variables, port, account, continues)
                .await;
        let (endpoint, address, hub, access) = served;
        self.runtime = Some(runtime);
        self.endpoint = Some(endpoint);
        self.address = address;
        self.hub = hub;
        self.access = access;
    }

    async fn connect(&self) -> Connection {
        self.connect_as(&self.app_key).await
    }

    /// Serves the way to the account's gateway, as the server does, with the Gateway accounts' folders
    /// in `gateway`, on the server's runtime, so that what it starts ends with the server.
    async fn serve_gateway(&self) {
        let (hub, endpoint) = (self.hub.clone(), self.endpoint.clone().unwrap());
        let (key, folder) = (self.access.watch_gateway(), self.dir.path().join("gateway"));
        let runtime = self.runtime.as_ref().unwrap();
        runtime.spawn(async move { hub.serve_gateway(endpoint, key, folder).await }).await.unwrap().unwrap();
    }

    async fn connect_as(&self, key: &DeviceKey) -> Connection {
        let endpoint = bind(key, true).await.unwrap();
        Connection::dial(&endpoint, &self.address).await.unwrap()
    }

    fn folder(&self, name: &str) -> String {
        let folder = self.dir.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder.to_string_lossy().into_owned()
    }

    /// A project to start threads in, added the way the client adds one.
    async fn project(&self, connection: &Connection) -> Project {
        let path = self.folder("project");
        assert_eq!(connection.request(&Request::AddProject { path: path.clone() }).await.unwrap(), Message::Ok);
        let mut list = connection.follow(&Request::Subscribe).await.unwrap();
        let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
        projects.into_iter().find(|project| project.path == path).expect("the project was added")
    }

    async fn new_thread(&self, connection: &Connection, agent: Agent) -> Option<NewThread> {
        let project = self.project(connection).await;
        Some(NewThread {
            id: None,
            project_id: project.id,
            agent,
            agent_account: None,
            model: None,
            effort: None,
            access: AgentAccess::Supervised,
            worktree: None,
            from: None,
            side_chat_of: None,
            server_group: None,
        })
    }

    /// The arguments the agent got for each turn, one per line, leaving out the calls that only
    /// asked for a title.
    fn recorded_turns(&self) -> Vec<String> {
        self.recorded_turns_in("arguments.txt")
    }

    fn recorded_turns_in(&self, file: &str) -> Vec<String> {
        let recorded = std::fs::read_to_string(self.dir.path().join(file)).unwrap_or_default();
        let calls = recorded.lines().filter_map(|line| serde_json::from_str::<Vec<String>>(line).ok());
        // What writes titles and what asks Claude Code what was used run without hooks, and aren't turns.
        let is_turn = |arguments: &Vec<String>| {
            !arguments.iter().any(|argument| {
                ["--json-schema", "--output-last-message", "--bare", r#"{"disableAllHooks":true}"#]
                    .contains(&argument.as_str())
            })
        };
        calls.filter(is_turn).map(|arguments| arguments.join("\n")).collect()
    }

    /// The prompts Claude Code read, in their order.
    fn recorded_prompts(&self) -> Vec<String> {
        let recorded = std::fs::read_to_string(self.dir.path().join("prompts.txt")).unwrap_or_default();
        recorded.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// What Codex was asked with `method`, in order.
    fn recorded_requests(&self, method: &str) -> Vec<serde_json::Value> {
        self.recorded_changes().into_iter().filter_map(|line| line.get(method).cloned()).collect()
    }

    /// The settings a running agent was told to change, leaving out what it was asked about its models
    /// and MCP servers.
    fn recorded_changes(&self) -> Vec<serde_json::Value> {
        let recorded = std::fs::read_to_string(self.dir.path().join("arguments.txt")).unwrap_or_default();
        let lines = recorded.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok());
        let asked = |line: &serde_json::Value| {
            ["list_models", "get_settings", "get_context_usage", "mcp_status"]
                .iter()
                .any(|subtype| line["subtype"] == *subtype)
        };
        lines.filter(|line| line.is_object() && !asked(line)).collect()
    }
}

/// `serve` on a runtime of its own, which a restart shuts down.
async fn serve_apart(
    dir: &Path,
    server_key: &DeviceKey,
    app_key: &DeviceKey,
    variables: &HashMap<String, String>,
    port: Option<u16>,
    account: Option<&AccountLinks>,
    continues: bool,
) -> ((iroh::Endpoint, ServerAddr, Arc<Hub>, Arc<Access>), tokio::runtime::Runtime) {
    // What the server logs is shown with a test that fails.
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("motile_server=debug").try_init();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (dir, variables, account) = (dir.to_path_buf(), variables.clone(), account.cloned());
    let server_key = DeviceKey::from_bytes(server_key.to_bytes());
    let app_key = DeviceKey::from_bytes(app_key.to_bytes());
    let served = runtime
        .spawn(async move { serve(&dir, &server_key, &app_key, &variables, port, account.as_ref(), continues).await });
    (served.await.unwrap(), runtime)
}

async fn serve(
    dir: &Path,
    server_key: &DeviceKey,
    app_key: &DeviceKey,
    variables: &HashMap<String, String>,
    port: Option<u16>,
    account: Option<&AccountLinks>,
    continues: bool,
) -> (iroh::Endpoint, ServerAddr, Arc<Hub>, Arc<Access>) {
    let stand_in = |name: &str| {
        let script = repo_file(&format!("scripts/{name}"));
        if cfg!(windows) { place_program(&dir.join(".bin"), name, &script) } else { script }
    };
    let (fake_agent, fake_opencode) = (stand_in("fake-agent"), stand_in("fake-opencode"));
    let executables = HashMap::from([
        (Agent::Claude, fake_agent.clone()),
        (Agent::Codex, fake_agent.clone()),
        (Agent::Antigravity, fake_agent),
        (Agent::OpenCode, fake_opencode),
    ]);
    let environment = Environment::fixed(variables.clone(), executables);
    let store = Store::open(&dir.join("motile.sqlite")).unwrap();
    // SAFETY: every test's server stands in the same screen.
    unsafe { std::env::set_var(motile_server::screen::STAND_IN, screen_folder()) };
    let hub = Hub::new(
        store,
        dir.join("media"),
        dir.join("attachments"),
        dir.join("worktrees"),
        dir.join("no-project"),
        dir.join("computer-use"),
        environment,
    )
    .unwrap();
    hub.serve_mcp().await.unwrap();
    hub.refresh_models().await;
    hub.keep_pull_requests_current(Duration::from_millis(200));
    hub.clean_up_merged_worktrees();
    hub.watch_pull_requests(Duration::from_millis(300));
    hub.keep_limits_continued(Duration::from_millis(200));
    hub.keep_snoozes_woken(Duration::from_millis(100));
    hub.keep_opencode_models_current();
    hub.keep_routines_running();
    if continues {
        hub.continue_interrupted();
    }
    hub.keep_parents_told();
    // SAFETY: every test's server stands in the same driver.
    unsafe { std::env::set_var("MOTILE_CUA_DRIVER", repo_file("scripts/fake-cua-driver")) };
    hub.keep_computer_use_running();

    // After a restart the old endpoint may take a moment to let go of the port.
    let options = BindOptions { local_only: true, port, ..BindOptions::default() };
    let mut endpoint = motile_server::serve::bind(server_key, &options).await;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        if endpoint.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        endpoint = motile_server::serve::bind(server_key, &options).await;
    }
    let endpoint = endpoint.unwrap();
    let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let address = format!("{}@127.0.0.1:{port}", server_key.public()).parse().unwrap();

    let access = Access::new(vec![app_key.public()], None);
    let backup = Backup::new(hub.clone(), access.clone(), server_key.public(), dir.join("media"));
    let alerts = Alerts::start(hub.clone(), access.clone(), server_key.public()).await;
    let attachments = dir.join("attachments");
    if let Some(account) = account {
        join_account(&hub, &access, server_key, &endpoint, account).await;
    }
    let voice = Voice::with_engine(dir.join("voice"), Some(Arc::new(Timing)), true);
    let server = Server {
        hub: hub.clone(),
        access: access.clone(),
        alerts,
        attachments,
        backup,
        voice,
        clients: Default::default(),
    };
    tokio::spawn(server.run(endpoint.clone()));
    (endpoint, address, hub, access)
}

/// Stands in for Whisper: says how long the recording was, and in which language.
struct Timing;

impl motile_voice::Transcriber for Timing {
    fn load(&self, _: &Path, _: bool) -> anyhow::Result<()> {
        Ok(())
    }

    fn transcribe(
        &self,
        _: &Path,
        _: bool,
        samples: &[f32],
        options: &motile_voice::Options,
    ) -> anyhow::Result<String> {
        let language = options.language.as_deref().unwrap_or("auto");
        Ok(format!("um, {} seconds on the motel in {language}", samples.len() / 16_000))
    }

    fn unload(&self) {}

    fn is_loaded(&self) -> bool {
        false
    }
}

/// The stand-in screen's folder, one for the whole run.
fn screen_folder() -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("motile-screen-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// What the agent replays for a prompt it has no script for.
fn fixture(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "fixtures/read-and-bash.jsonl",
        Agent::Codex => "fixtures/codex-edit-and-run.jsonl",
        Agent::Antigravity | Agent::OpenCode => "fixtures/read-and-bash.jsonl",
    }
}

async fn next(follow: &mut Follow) -> Message {
    let message = tokio::time::timeout(TIMEOUT, follow.next()).await.expect("the server went quiet");
    message.unwrap().expect("the stream ended")
}

/// The next change to a thread on the list, skipping the project and server updates in between.
async fn next_thread(list: &mut Follow) -> Thread {
    loop {
        match next(list).await {
            Message::ThreadUpsert { thread } => return thread,
            Message::Projects { .. } | Message::Server { .. } => {}
            other => panic!("expected a thread to be announced, got {other:?}"),
        }
    }
}

async fn thread_where(list: &mut Follow, mut wanted: impl FnMut(&Thread) -> bool) -> Thread {
    loop {
        let thread = next_thread(list).await;
        if wanted(&thread) {
            return thread;
        }
    }
}

async fn send(connection: &Connection, thread_id: Option<String>, new_thread: Option<NewThread>, text: &str) -> String {
    let request = Request::Send {
        thread_id,
        new_thread: new_thread.map(Box::new),
        text: text.to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    match connection.request(&request).await.unwrap() {
        Message::Sent { thread_id } => thread_id,
        other => panic!("unexpected answer to send: {other:?}"),
    }
}

/// Sends a message that carries what the user picked to answer it.
async fn send_picking(connection: &Connection, thread_id: &str, picked: RunSettings, now: bool, text: &str) {
    let request = Request::Send {
        thread_id: Some(thread_id.to_string()),
        new_thread: None,
        text: text.to_string(),
        attachments: Vec::new(),
        now,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: Some(picked),
    };
    let answer = connection.request(&request).await.unwrap();
    assert!(matches!(answer, Message::Sent { .. }), "{answer:?}");
}

fn picking(agent: Agent, model: Option<&str>) -> RunSettings {
    RunSettings { agent, agent_account: account_of(agent).to_string(), model: model.map(str::to_string), effort: None }
}

async fn update(connection: &Connection, thread_id: &str, change: ThreadChange) -> Message {
    connection.request(&Request::Update { thread_id: thread_id.to_string(), change }).await.unwrap()
}

/// Applies a thread's updates the way the client does.
#[derive(Default)]
struct Transcript {
    items: Vec<Item>,
    running: bool,
    approvals: Vec<Approval>,
    queued: Vec<Queued>,
    synced: Option<u64>,
    /// The latest revision seen once live.
    rev: u64,
    /// The streamed pieces of text, as they arrived.
    pieces: Vec<String>,
    resets: usize,
    /// The replies that streamed and were then said to be whole, by id.
    done: Vec<String>,
}

impl Transcript {
    fn apply(&mut self, message: Message) {
        match message {
            Message::Opened { reset, activity, .. } => {
                if reset {
                    self.items.clear();
                    self.resets += 1;
                }
                self.running = activity.running;
                self.approvals = activity.approvals;
                self.queued = activity.queued;
            }
            Message::Items { items } => {
                for item in items {
                    if self.synced.is_some() {
                        self.rev = self.rev.max(item.rev);
                    }
                    match self.items.iter().position(|existing| existing.id == item.id) {
                        Some(position) => self.items[position] = item,
                        None => {
                            if let ItemKind::Assistant { text } = &item.kind {
                                self.pieces.push(text.clone());
                            }
                            self.items.push(item)
                        }
                    }
                }
                self.items.sort_by_key(|item| item.seq);
            }
            Message::Synced { rev } => {
                self.synced = Some(rev);
                self.rev = rev;
            }
            Message::TextDelta { id, text, rev } => {
                self.pieces.push(text.clone());
                self.rev = rev;
                let item = self.items.iter_mut().find(|item| item.id == id).expect("a delta for an unknown item");
                let ItemKind::Assistant { text: current } = &mut item.kind else {
                    panic!("a delta for a non-text item")
                };
                current.push_str(&text);
                item.rev = rev;
            }
            Message::TextDone { id, rev, .. } => {
                self.rev = rev;
                self.done.push(id.clone());
                let item = self.items.iter_mut().find(|item| item.id == id).expect("an end of an unknown item");
                item.rev = rev;
            }
            Message::Activity { activity } => {
                self.running = activity.running;
                self.approvals = activity.approvals;
                self.queued = activity.queued;
            }
            other => panic!("unexpected thread update: {other:?}"),
        }
    }

    async fn follow_until_idle(&mut self, follow: &mut Follow) {
        while self.synced.is_none() || self.running {
            self.apply(next(follow).await);
        }
    }

    fn texts(&self) -> Vec<&str> {
        let texts = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Assistant { text } => Some(text.as_str()),
            _ => None,
        });
        texts.collect()
    }

    /// Who sent each message, in order.
    fn senders(&self) -> Vec<&Actor> {
        let senders = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::User { by, .. } => Some(by),
            _ => None,
        });
        senders.collect()
    }

    fn user_texts(&self) -> Vec<&str> {
        let texts = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::User { text, .. } => Some(text.as_str()),
            _ => None,
        });
        texts.collect()
    }

    fn tools(&self) -> Vec<(&str, ToolStatus)> {
        let tools = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Tool { call } => Some((call.name.as_str(), call.status)),
            _ => None,
        });
        tools.collect()
    }

    fn errors(&self) -> Vec<&str> {
        let errors = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Error { message, .. } => Some(message.as_str()),
            _ => None,
        });
        errors.collect()
    }

    /// Each handoff's agents, and the message of the turn it starts.
    fn handoffs(&self) -> Vec<(Agent, Agent, &str)> {
        let handoffs = self.items.windows(2).filter_map(|pair| match (&pair[0].kind, &pair[1].kind) {
            (ItemKind::Handoff { from, to, .. }, ItemKind::User { text, .. }) => {
                Some((from.agent, to.agent, text.as_str()))
            }
            (ItemKind::Handoff { .. }, other) => panic!("a handoff is followed by {other:?}"),
            _ => None,
        });
        handoffs.collect()
    }

    fn turn_ends(&self) -> Vec<&TurnSummary> {
        let summaries = self.items.iter().filter_map(|item| match &item.kind {
            ItemKind::TurnEnd { summary } => Some(summary),
            _ => None,
        });
        summaries.collect()
    }

    /// How large the context was before each compaction, and after it.
    fn compactions(&self) -> Vec<(Option<u64>, Option<u64>)> {
        let compactions = self.items.iter().filter_map(|item| match item.kind {
            ItemKind::Compaction { before, after } => Some((before, after)),
            _ => None,
        });
        compactions.collect()
    }
}

async fn open(connection: &Connection, thread_id: &str, since: u64) -> Follow {
    connection.follow(&Request::Open { thread_id: thread_id.to_string(), since }).await.unwrap()
}

async fn finished_transcript(connection: &Connection, thread_id: &str) -> Transcript {
    let mut transcript = Transcript::default();
    transcript.follow_until_idle(&mut open(connection, thread_id, 0).await).await;
    transcript
}

#[tokio::test]
async fn a_claude_turn_streams_into_the_transcript_and_survives_a_restart() {
    let mut harness = Harness::start("fixtures/edit-and-run.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Use an f-string in greet.py").await;

    let live = finished_transcript(&connection, &thread_id).await;

    assert_eq!(live.user_texts(), vec!["Use an f-string in greet.py"]);
    assert!(live.texts().last().unwrap().contains("| Change | Why |"));
    assert!(live.tools().contains(&("Edit", ToolStatus::Succeeded)));
    assert_eq!(live.turn_ends().len(), 1);
    let seqs: Vec<u64> = live.items.iter().map(|item| item.seq).collect();
    assert_eq!(seqs, (0..live.items.len() as u64).collect::<Vec<_>>());

    harness.restart().await;
    let reopened = finished_transcript(&harness.connect().await, &thread_id).await;
    assert_eq!(reopened.items, live.items);
    assert_eq!(reopened.synced, live.synced.map(|_| live.rev));
}

#[tokio::test]
async fn a_codex_turn_shows_its_commands_and_edits() {
    let harness = Harness::start("fixtures/codex-edit-and-run.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { effort: Some("high".into()), access: AgentAccess::AcceptEdits, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Use an f-string in greet.py").await;

    let transcript = finished_transcript(&connection, &thread_id).await;

    assert_eq!(transcript.user_texts(), vec!["Use an f-string in greet.py"]);
    assert_eq!(
        transcript.texts().last().unwrap(),
        &"Updated [greet.py](/tmp/cctest/greet.py:2) to use `f\"Hello {name}\"`. Verified it prints `Hello world`."
    );
    assert_eq!(
        transcript.tools(),
        vec![
            ("Bash", ToolStatus::Succeeded),
            ("Bash", ToolStatus::Succeeded),
            ("Edit", ToolStatus::Succeeded),
            ("Bash", ToolStatus::Failed),
            ("Bash", ToolStatus::Succeeded)
        ]
    );
    let ran = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.input.contains("python3 greet.py") => call.output.clone(),
        _ => None,
    });
    assert_eq!(ran.as_deref(), Some("Hello world\n"));
    assert!(matches!(transcript.items.last().unwrap().kind, ItemKind::TurnEnd { .. }));
    assert!(transcript.errors().is_empty());

    // The next message resumes Codex's own thread in a new process, with the thread's settings.
    let low = ThreadChange { effort: Some("low".into()), access: Some(AgentAccess::Full), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, low).await, Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    let resumed = finished_transcript(&connection, &thread_id).await;
    assert_eq!(resumed.turn_ends().len(), 2);
    assert_eq!(resumed.tools().len(), 10, "the second turn's items don't replace the first's");

    assert_eq!(harness.recorded_turns(), vec!["app-server", "app-server"]);
    let asked = harness.recorded_changes();
    let started = &asked[0]["thread/start"];
    assert_eq!((&started["approvalPolicy"], &started["sandbox"]), (&json!("on-request"), &json!("workspace-write")));
    let instructions = started["developerInstructions"].as_str().unwrap();
    assert!(instructions.starts_with("You run in Motile through the Codex harness"), "{instructions}");
    assert!(instructions.ends_with("\n\nIn case you're asked, you run with high reasoning effort."), "{instructions}");
    let first_turn = &asked[1]["turn/start"];
    assert_eq!(
        (&first_turn["effort"], &first_turn["input"][0]["text"]),
        (&json!("high"), &json!("Use an f-string in greet.py"))
    );
    let resumed = &asked[2]["thread/resume"];
    assert_eq!(resumed["threadId"], "01a0f557-4a9b-74a0-b330-f6c4d13b2880");
    assert_eq!((&resumed["approvalPolicy"], &resumed["sandbox"]), (&json!("never"), &json!("danger-full-access")));
    assert_eq!(asked[3]["turn/start"]["effort"], "low");
}

#[tokio::test]
async fn a_message_starts_the_skills_the_agent_lists_in_the_project() {
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let skill = Path::new(&harness.folder("project")).join(".claude/skills/ship-it");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: ship-it\ndescription: Commit and open a pull request\n---\n")
        .unwrap();

    let request = Request::Skills { project_id: new_thread.project_id.clone(), account: None };
    let Message::Skills { accounts } = connection.request(&request).await.unwrap() else { panic!("skills answer") };
    let claude = accounts.iter().find(|listed| listed.account == "claude").unwrap();
    let skill = |name: &str, description: &str, source| Skill {
        name: name.into(),
        label: name.into(),
        description: description.into(),
        source,
    };
    assert_eq!(
        claude.skills,
        [
            skill("compact", "Free up context by summarizing the conversation so far", SkillSource::System),
            skill("goal", "Set a goal that Claude keeps working towards until it is met", SkillSource::System),
            skill("ship-it", "Commit and open a pull request", SkillSource::Project),
            skill("review", "Review the changes on this branch for bugs", SkillSource::Personal),
            skill("pdf", "Read, fill in and make PDF files", SkillSource::Plugin),
        ]
    );
    let codex = accounts.iter().find(|listed| listed.account == "codex").unwrap();
    assert_eq!(codex.skills[0].label, "Image Gen");
    assert_eq!(
        codex.skills.last().map(|skill| (skill.name.as_str(), skill.source)),
        Some(("compact", SkillSource::System))
    );

    let text = "First $review it, then $ship-it with $HOME";
    let thread_id = send(&connection, None, Some(new_thread), text).await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let mention = |name: &str| SkillMention { name: name.into(), label: name.into() };
    let message = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::User { skills, .. } => Some(skills.clone()),
        _ => None,
    });
    assert_eq!(message, Some(vec![mention("review"), mention("ship-it")]));
    assert_eq!(transcript.texts().last().unwrap(), &"I followed the `ship-it` skill for: with $HOME.");
    let prompts = std::fs::read_to_string(harness.dir.path().join("prompts.txt")).unwrap();
    let given: serde_json::Value = serde_json::from_str(prompts.lines().next().unwrap()).unwrap();
    assert_eq!(
        given,
        json!([{"type": "text", "text": "First /review it, then"}, {"type": "text", "text": "/ship-it with $HOME"}])
    );
}

#[tokio::test]
async fn listed_skills_are_offered_at_once_while_a_skill_just_added_is_listed_behind_them() {
    let holding = [("FAKE_AGENT_SKILLS_HELD_FILE", "held.txt")];
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &holding).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let request = Request::Skills { project_id: new_thread.project_id.clone(), account: None };
    let claude_skills = |answer: Message| {
        let Message::Skills { accounts } = answer else { panic!("skills answer") };
        let claude = accounts.into_iter().find(|listed| listed.account == "claude").unwrap();
        claude.skills.into_iter().map(|skill| skill.name).collect::<Vec<_>>()
    };
    assert!(!claude_skills(connection.request(&request).await.unwrap()).contains(&"deploy".to_string()));

    let skill = Path::new(&harness.folder("project")).join(".claude/skills/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: deploy\ndescription: Deploy the app\n---\n").unwrap();
    let held = harness.dir.path().join("held.txt");
    std::fs::write(&held, "claude").unwrap();
    assert!(!claude_skills(connection.request(&request).await.unwrap()).contains(&"deploy".to_string()));

    // A message that names it waits for it, so that it runs. Windows refuses to delete a file being read.
    std::fs::write(held, "nobody").unwrap();
    let thread_id = send(&connection, None, Some(new_thread), "$deploy the app").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts().last().unwrap(), &"I followed the `deploy` skill for: the app.");
    assert!(claude_skills(connection.request(&request).await.unwrap()).contains(&"deploy".to_string()));
}

#[tokio::test]
async fn an_account_s_skills_never_listed_dont_wait_for_another_account_s() {
    let holding = [("FAKE_AGENT_SKILLS_HELD_FILE", "held.txt")];
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &holding).await;
    let held = harness.dir.path().join("held.txt");
    std::fs::write(&held, "codex").unwrap();
    let connection = harness.connect().await;
    let project_id = harness.new_thread(&connection, Agent::Claude).await.unwrap().project_id;
    let listed = |answer: Message| {
        let Message::Skills { accounts } = answer else { panic!("skills answer") };
        accounts.into_iter().filter(|listed| !listed.skills.is_empty()).map(|listed| listed.account).collect::<Vec<_>>()
    };

    let request = Request::Skills { project_id: project_id.clone(), account: Some("claude".into()) };
    let answered = listed(connection.request(&request).await.unwrap());
    assert!(answered.contains(&"claude".to_string()) && !answered.contains(&"codex".to_string()), "{answered:?}");

    std::fs::write(held, "nobody").unwrap();
    let request = Request::Skills { project_id, account: None };
    assert_eq!(listed(connection.request(&request).await.unwrap()), ["claude", "codex", "opencode"]);
}

#[tokio::test]
async fn a_skill_changed_while_the_skills_are_listed_has_no_account_wait_for_another() {
    let holding = [("FAKE_AGENT_SKILLS_HELD_FILE", "held.txt")];
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &holding).await;
    let held = harness.dir.path().join("held.txt");
    std::fs::write(&held, "claude codex").unwrap();
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let request = Request::Skills { project_id: new_thread.project_id.clone(), account: Some("claude".into()) };
    let ask = || {
        let (connection, request) = (connection.clone(), request.clone());
        tokio::spawn(async move { connection.request(&request).await.unwrap() })
    };

    let first = ask();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let skill = Path::new(&harness.folder("project")).join(".claude/skills/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: deploy\ndescription: Deploy the app\n---\n").unwrap();
    let second = ask();
    tokio::time::sleep(Duration::from_millis(200)).await;
    std::fs::write(&held, "codex").unwrap();
    for asked in [first, second] {
        let answer = tokio::time::timeout(Duration::from_secs(10), asked).await;
        let Message::Skills { accounts } = answer.expect("it doesn't wait for Codex").unwrap() else {
            panic!("skills")
        };
        let claude = accounts.iter().find(|listed| listed.account == "claude").expect("Claude's skills");
        assert!(claude.skills.iter().any(|skill| skill.name == "review"));
    }

    let sent =
        tokio::time::timeout(Duration::from_secs(10), send(&connection, None, Some(new_thread), "$deploy the app"));
    let thread_id = sent.await.expect("a message doesn't wait for Codex's skills");
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts().last().unwrap(), &"I followed the `deploy` skill for: the app.");
}

#[tokio::test]
async fn a_skill_added_is_listed_and_sent_to_the_clients_that_follow_the_skills_without_asking() {
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &[]).await;
    harness.hub.keep_skills_watched();
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let project_id = new_thread.project_id.clone();
    connection.request(&Request::Skills { project_id: project_id.clone(), account: None }).await.unwrap();
    let mut follow = connection.follow(&Request::WatchSkills).await.unwrap();

    // The client isn't told when the server starts sending, so the skill is written until it is sent.
    let skill = Path::new(&harness.folder("project")).join(".claude/skills/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    let writing = tokio::spawn(async move {
        for edit in 0..TIMEOUT.as_millis() / 500 {
            let text = format!("---\nname: deploy\ndescription: Deploy the app {edit}\n---\n");
            // Whole, so that it is never read half-written; Windows refuses it while it is read.
            let _ = std::fs::write(skill.join("SKILL.tmp"), text);
            let _ = std::fs::rename(skill.join("SKILL.tmp"), skill.join("SKILL.md"));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });

    // Each account's are sent as it answers, so another's may come first.
    let sent = tokio::time::timeout(TIMEOUT, async {
        loop {
            let pushed = follow.next().await;
            let Ok(Some(Message::ProjectSkills { project_id: pushed_project, accounts })) = pushed else {
                panic!("skills sent: {pushed:?}")
            };
            assert_eq!(pushed_project, project_id);
            let claude = accounts.iter().find(|listed| listed.account == "claude").unwrap();
            if claude.skills.iter().any(|skill| skill.name == "deploy") {
                return;
            }
        }
    });
    sent.await.expect("the skill is sent");
    writing.abort();
}

#[tokio::test]
async fn compacting_a_thread_shrinks_its_context_in_a_turn_of_its_own() {
    let cases = [
        (Agent::Claude, "fixtures/edit-and-run.jsonl", Some(21_438), Some(2_856), Some(21_928)),
        (Agent::Codex, "fixtures/codex-edit-and-run.jsonl", Some(15_040), Some(4_100), Some(14_800)),
    ];
    for (agent, fixture, before, after, next) in cases {
        let harness = Harness::with_sessions(fixture, &[]).await;
        let connection = harness.connect().await;
        let new_thread = harness.new_thread(&connection, agent).await.unwrap();
        let new_thread = Some(new_thread);
        let request = |thread_id: Option<String>, new_thread: Option<NewThread>| Request::Send {
            thread_id,
            new_thread: new_thread.map(Box::new),
            text: "$compact".to_string(),
            attachments: Vec::new(),
            now: true,
            context: None,
            message_id: None,
            side_chats: Vec::new(),
            time_zone: None,
            runs_with: None,
        };
        let refused = connection.request(&request(None, new_thread.clone())).await.unwrap();
        assert!(
            matches!(&refused, Message::Error { message } if message.contains("nothing to compact")),
            "{refused:?}"
        );

        let thread_id = send(&connection, None, new_thread, "Use an f-string in greet.py").await;
        finished_transcript(&connection, &thread_id).await;
        let sent = connection.request(&request(Some(thread_id.clone()), None)).await.unwrap();
        assert!(matches!(sent, Message::Sent { .. }), "{sent:?}");
        let compacted = |transcript: &Transcript| {
            transcript.items.iter().any(|item| matches!(item.kind, ItemKind::Compaction { .. }))
        };
        let transcript = transcript_once(&connection, &thread_id, compacted).await;
        assert_eq!(transcript.compactions(), [(before, after)], "{agent:?}");
        let ends = transcript.items.iter().filter(|item| matches!(item.kind, ItemKind::TurnEnd { .. })).count();
        assert_eq!(ends, 2, "{agent:?}: the compaction ends a turn of its own");
        match agent {
            Agent::Claude => {
                let prompts = std::fs::read_to_string(harness.dir.path().join("prompts.txt")).unwrap();
                assert_eq!(prompts.lines().last(), Some(r#""/compact""#), "Claude Code is given the bare command");
            }
            Agent::Codex => assert_eq!(harness.recorded_requests("thread/compact/start").len(), 1),
            Agent::Antigravity | Agent::OpenCode => unreachable!("only Claude Code and Codex compact here"),
        }

        let transcript = turn(&connection, &thread_id, "Use an f-string in greet.py").await;
        assert_eq!(transcript.compactions(), [(before, next)], "{agent:?}: the next request says what it left");
    }
}

/// The activities a thread sends, up to the first that `done` wants, which comes last.
async fn activities_until(follow: &mut Follow, done: impl Fn(&Activity) -> bool) -> Vec<Activity> {
    let mut activities = Vec::new();
    loop {
        let (Message::Activity { activity } | Message::Opened { activity, .. }) = next(follow).await else { continue };
        activities.push(activity);
        if activities.last().is_some_and(&done) {
            return activities;
        }
    }
}

/// When each compaction among `activities` began, in order.
fn compactions_began(activities: &[Activity]) -> Vec<f64> {
    for activity in activities {
        assert_eq!(activity.compacting, activity.compacting_since.is_some(), "{activity:?}");
    }
    let mut began: Vec<f64> = activities.iter().filter_map(|activity| activity.compacting_since).collect();
    began.dedup();
    began
}

#[tokio::test]
async fn each_compaction_counts_from_its_own_start_and_the_turn_from_its_own() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_CHILD_STEP", "0.3")]).await;
    let (connection, other) = (harness.connect().await, harness.connect().await);
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Compact along the way").await;
    let mut follow = open(&connection, &thread_id, 0).await;

    let mut activities = activities_until(&mut follow, |activity| activity.compacting).await;
    let joined = activities_until(&mut open(&other, &thread_id, 0).await, |_| true).await;
    assert_eq!(joined.last(), activities.last(), "a client that connects midway is told the same start");
    activities.extend(activities_until(&mut follow, |activity| !activity.running).await);

    let began = compactions_began(&activities);
    assert_eq!(began.len(), 3, "the try that failed, the one after it and the second compaction: {began:?}");
    assert!(began.is_sorted(), "{began:?}");
    let ended = activities.pop().unwrap();
    assert_eq!((ended.started_at, ended.compacting_since), (None, None));
    let started = activities[0].started_at.unwrap();
    assert!(started < began[0]);
    assert!(activities.iter().all(|activity| activity.started_at == Some(started)), "the turn's time goes on");
}

#[tokio::test]
async fn a_compaction_cut_off_by_a_message_or_a_stop_leaves_no_start_behind() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_CHILD_STEP", "0.05")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Compact until I write").await;
    let mut follow = open(&connection, &thread_id, 0).await;
    let compacting = activities_until(&mut follow, |activity| activity.compacting).await.pop().unwrap();

    steer(&connection, &thread_id, "Say pineapple").await;
    let after = activities_until(&mut follow, |activity| !activity.compacting).await.pop().unwrap();
    assert!(after.running);
    assert_eq!((after.started_at, after.compacting_since), (compacting.started_at, None));
    let rest = activities_until(&mut follow, |activity| !activity.running).await;
    assert!(compactions_began(&rest).is_empty());

    // The same process compacts again, which counts from then.
    send(&connection, Some(thread_id.clone()), None, "Compact until I write").await;
    let again = activities_until(&mut follow, |activity| activity.compacting).await.pop().unwrap();
    assert!(again.compacting_since > compacting.compacting_since);

    assert_eq!(connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap(), Message::Ok);
    let stopped = activities_until(&mut follow, |activity| !activity.running).await.pop().unwrap();
    assert_eq!((stopped.compacting, stopped.compacting_since), (false, None));
    send(&connection, Some(thread_id), None, "Use an f-string in greet.py").await;
    activities_until(&mut follow, |activity| activity.running).await;
    let next_turn = activities_until(&mut follow, |activity| !activity.running).await;
    assert!(compactions_began(&next_turn).is_empty());
}

/// What Claude Code was given, prompt by prompt: the text of each block.
fn recorded_blocks(harness: &Harness) -> Vec<Vec<String>> {
    let recorded = std::fs::read_to_string(harness.dir.path().join("prompts.txt")).unwrap_or_default();
    let prompts = recorded.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    let texts = |prompt: serde_json::Value| match prompt {
        serde_json::Value::String(text) => vec![text],
        blocks => blocks.as_array().unwrap().iter().map(|block| block["text"].as_str().unwrap().to_string()).collect(),
    };
    prompts.map(texts).collect()
}

#[tokio::test]
async fn a_goal_is_the_user_s_words_alone_and_shows_as_the_threads_until_the_message_after_it_is_met() {
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &[]).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let goal = "every test passes, says model:codex/gpt-6-luna";
    let thread_id = send(&connection, None, new_thread, &format!("$goal {goal}")).await;

    let working = thread_where(&mut list, |thread| thread.goal.is_some()).await;
    assert_eq!(working.goal, Some(Goal { text: goal.into(), state: GoalState::Active, reason: None }));
    let checked =
        thread_where(&mut list, |thread| thread.goal.as_ref().is_some_and(|goal| goal.reason.is_some())).await;
    assert_eq!(checked.goal.unwrap().reason.unwrap(), "test_greet still fails, so the tests don't all pass yet.");
    let met = thread_where(&mut list, |thread| thread.goal.as_ref().is_some_and(|goal| !goal.is_active())).await;
    let reason = Some("The last run says that all 12 tests pass.".to_string());
    assert_eq!(met.goal, Some(Goal { text: goal.into(), state: GoalState::Met, reason }));

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts(), ["I'll look at where it stands.", "All twelve tests pass now."]);
    let given = recorded_blocks(&harness).pop().unwrap();
    assert_eq!(given.last().unwrap(), &format!("/goal {goal}"));
    assert!(given[..given.len() - 1].concat().contains("names a model"), "{given:?}");

    turn(&connection, &thread_id, "Use an f-string in greet.py").await;
    assert_eq!(thread_now(&connection, &thread_id).await.goal, None);
    let blocks = recorded_blocks(&harness);
    assert_eq!(blocks.len(), 2, "a goal that ended isn't cleared again: {blocks:?}");
}

#[tokio::test]
async fn clearing_a_goal_stops_the_agent_and_clears_it_in_its_session_with_the_next_message() {
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &[("FAKE_AGENT_CHILD_STEP", "0.1")]).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "$goal go on until I stop you").await;
    thread_where(&mut list, |thread| thread.goal.as_ref().is_some_and(|goal| goal.reason.is_some())).await;

    let clear = ThreadChange { clear_goal: true, ..Default::default() };
    assert_eq!(update(&connection, &thread_id, clear.clone()).await, Message::Ok);
    assert_eq!(thread_now(&connection, &thread_id).await.goal, None);
    finished_transcript(&connection, &thread_id).await;

    let transcript = turn(&connection, &thread_id, "Use an f-string in greet.py").await;
    assert!(!transcript.texts().iter().any(|text| text.starts_with("Goal")), "{:?}", transcript.texts());
    assert_eq!(transcript.user_texts().len(), 2);
    let given: Vec<String> = recorded_blocks(&harness).into_iter().map(|blocks| blocks.join("\n")).collect();
    assert_eq!(given[1], "/goal clear");
    assert!(given[2].ends_with("Use an f-string in greet.py"), "{given:?}");
    turn(&connection, &thread_id, "Use an f-string in greet.py").await;
    assert_eq!(recorded_blocks(&harness).len(), 4, "it is cleared once");

    turn(&connection, &thread_id, "$goal what never happens").await;
    let failed = thread_where(&mut list, |thread| thread.goal.as_ref().is_some_and(|goal| !goal.is_active())).await;
    assert_eq!(failed.goal.unwrap().state, GoalState::Failed);
    assert_eq!(update(&connection, &thread_id, clear).await, Message::Ok);
    assert_eq!(thread_now(&connection, &thread_id).await.goal, None);
}

#[tokio::test]
async fn a_goal_outlives_a_stop_and_stays_the_threads_own_when_it_is_forked() {
    let harness = Harness::with_sessions("fixtures/edit-and-run.jsonl", &[("FAKE_AGENT_CHILD_STEP", "0.1")]).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Use an f-string in greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    send(&connection, Some(thread_id.clone()), None, "$goal go on until I stop you").await;
    thread_where(&mut list, |thread| thread.goal.as_ref().is_some_and(|goal| goal.reason.is_some())).await;
    assert_eq!(connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap(), Message::Ok);
    finished_transcript(&connection, &thread_id).await;
    assert!(thread_now(&connection, &thread_id).await.goal.is_some_and(|goal| goal.is_active()));

    let forked = fork(&connection, &thread_id, None).await;
    let transcript = turn(&connection, &forked, "Use an f-string in greet.py").await;
    assert!(!transcript.texts().iter().any(|text| text.starts_with("Goal cleared")), "{:?}", transcript.texts());
    assert_eq!(thread_now(&connection, &forked).await.goal, None);
    let given = recorded_blocks(&harness);
    assert_eq!(given[given.len() - 2], ["/goal clear"]);
    assert!(thread_now(&connection, &thread_id).await.goal.is_some_and(|goal| goal.is_active()));
}

#[tokio::test]
async fn a_reply_from_a_new_process_of_the_agent_follows_the_replies_before_it() {
    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Show the ui gdp").await;
    finished_transcript(&connection, &thread_id).await;

    harness.restart().await;
    let connection = harness.connect().await;
    send(&connection, Some(thread_id.clone()), None, "Show the ui gdp").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let programs = transcript.texts().into_iter().filter(|text| text.contains("```openui-lang")).count();
    assert_eq!((programs, transcript.turn_ends().len()), (2, 2), "{:?}", transcript.texts());
    let seqs: Vec<u64> = transcript.items.iter().map(|item| item.seq).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
}

#[tokio::test]
async fn a_streamed_reply_arrives_in_finished_blocks() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Look around").await;
    finished_transcript(&connection, &thread_id).await;

    // Following the thread before the reply starts, the client is sent it as it streams.
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    transcript.follow_until_idle(&mut follow).await;
    send(&connection, Some(thread_id.clone()), None, "Add a rate limiter to the API").await;
    while transcript.turn_ends().len() < 2 || transcript.running {
        transcript.apply(next(&mut follow).await);
    }

    // The fake agent writes its long reply 24 characters at a time. What reaches the client are
    // whole lines that end a paragraph, a list item or a line of code, a few times a second.
    let reply = *transcript.texts().last().unwrap();
    assert!(reply.starts_with("The API now limits each client") && reply.ends_with("in total.\n"), "{reply}");
    let start = transcript.pieces.iter().position(|piece| piece.starts_with("The API now limits")).unwrap();
    let pieces = &transcript.pieces[start..];
    assert!(pieces.len() > 1 && pieces.len() < 12, "{} pieces", pieces.len());
    assert!(pieces.iter().all(|piece| piece.ends_with('\n')), "{pieces:?}");
    assert!(reply.starts_with(&pieces.concat()));

    // Once the block is whole, it isn't sent again: the client is told only that it is.
    let reply_id = &transcript.items.iter().rfind(|item| matches!(item.kind, ItemKind::Assistant { .. })).unwrap().id;
    assert!(transcript.done.contains(reply_id), "{:?}", transcript.done);
    let whole = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.items, whole.items);
}

#[tokio::test]
async fn a_client_that_reconnects_mid_turn_is_sent_only_what_it_missed() {
    let harness = Harness::start("fixtures/edit-and-run.jsonl", "0.02").await;
    let first = harness.connect().await;
    let new_thread = harness.new_thread(&first, Agent::Claude).await;
    let thread_id = send(&first, None, new_thread, "Use an f-string in greet.py").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&first, &thread_id, 0).await;
    while transcript.items.len() < 3 {
        transcript.apply(next(&mut follow).await);
    }
    first.close();
    let had = transcript.items.len();

    // The turn keeps running without the client. Back again, it asks for what came after its revision.
    let second = harness.connect().await;
    let mut watching = Transcript::default();
    let mut watch = open(&second, &thread_id, 0).await;
    while watching.synced.is_none() || watching.rev <= transcript.rev {
        watching.apply(next(&mut watch).await);
    }
    let mut follow = open(&second, &thread_id, transcript.rev).await;
    transcript.synced = None;
    let mut resent = 0;
    while transcript.synced.is_none() {
        let message = next(&mut follow).await;
        if let Message::Items { items } = &message {
            resent += items.len();
        }
        transcript.apply(message);
    }
    assert!(transcript.running, "the turn is still running");
    assert!(resent > 0 && resent <= transcript.items.len() - had + 1, "resent {resent} of {}", transcript.items.len());
    assert_eq!(transcript.resets, 0);

    transcript.follow_until_idle(&mut follow).await;
    let whole = finished_transcript(&second, &thread_id).await;
    assert_eq!(transcript.items, whole.items, "catching up gives the same transcript as reading it whole");

    // Up to date, there is nothing to send.
    let mut follow = open(&second, &thread_id, whole.rev).await;
    assert!(matches!(next(&mut follow).await, Message::Opened { reset: false, .. }));
    assert_eq!(next(&mut follow).await, Message::Synced { rev: whole.rev });
}

#[tokio::test]
async fn a_client_ahead_of_the_server_starts_over() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    let whole = finished_transcript(&connection, &thread_id).await;

    let mut stale = Transcript::default();
    stale.follow_until_idle(&mut open(&connection, &thread_id, whole.rev + 1000).await).await;

    assert_eq!(stale.resets, 1);
    assert_eq!(stale.items, whole.items);
}

/// A thread of `turns` long turns after its first, each a message, tool calls with long output
/// and a long command, a reply and an end, kept as the agent would have.
fn lengthen(store: &Store, thread_id: &str, turns: u64) -> u64 {
    let kept = store.items_since(thread_id, 0).unwrap();
    let mut seq = kept.iter().map(|item| item.seq).max().unwrap() + 1;
    let rev = kept.iter().map(|item| item.rev).max().unwrap() + 1;
    for turn in 0..turns {
        let message = ItemKind::User {
            text: format!("Turn {turn}"),
            attachments: Vec::new(),
            skills: Vec::new(),
            context: None,
            programs: Vec::new(),
            by: Actor::Unknown,
            side_chats: Vec::new(),
        };
        let mut kinds = vec![message];
        for call in 0..8 {
            let command = format!("cat > notes.txt <<'EOF'\n{}\nEOF", "note ".repeat(1000));
            kinds.push(ItemKind::Tool {
                call: ToolCall {
                    id: format!("call-{turn}-{call}"),
                    name: "Bash".into(),
                    input: json!({ "command": command, "description": "Write the notes" }).to_string(),
                    output: Some("line of output\n".repeat(1500)),
                    status: ToolStatus::Succeeded,
                    agent: None,
                    decided_by: Actor::Unknown,
                    cut: false,
                    exit_code: None,
                },
            });
        }
        kinds.push(ItemKind::Assistant { text: "Done. ".repeat(80) });
        kinds.push(ItemKind::TurnEnd { summary: TurnSummary::default() });
        for kind in kinds {
            let id = format!("long-{seq}");
            let (media, ui) = (Vec::new(), Default::default());
            let item = Item {
                id,
                seq,
                rev: rev + seq,
                created_at: 0.0,
                media,
                files: Vec::new(),
                parent: None,
                actor: Default::default(),
                ui,
                highlights: Vec::new(),
                kind,
            };
            store.save_item(thread_id, &item).unwrap();
            seq += 1;
        }
    }
    seq
}

/// The bytes the items of a message take on the wire.
fn wire_bytes(items: &[Item]) -> usize {
    serde_json::to_vec(&Message::Items { items: items.to_vec() }).unwrap().len()
}

#[tokio::test]
async fn a_long_thread_opens_with_its_last_turns_and_pages_back_within_the_budget() {
    use motile_protocol::wire::PageAt;
    use motile_server::history::{MOST_BYTES, MOST_ITEMS, PAGE_BYTES};

    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    finished_transcript(&connection, &thread_id).await;
    let store = Store::open(&harness.dir.path().join("motile.sqlite")).unwrap();
    let end = lengthen(&store, &thread_id, 300);
    let started = |item: &Item| matches!(&item.kind, ItemKind::Tool { call } if call.id == "call-0-0");
    let mut agent_call = store.items_since(&thread_id, 0).unwrap().into_iter().find(started).unwrap();
    let ItemKind::Tool { call } = &mut agent_call.kind else { panic!("not a tool call") };
    call.agent = Some(serde_json::from_value(json!({"status": "succeeded"})).unwrap());
    store.save_item(&thread_id, &agent_call).unwrap();
    let whole = wire_bytes(&store.items_since(&thread_id, 0).unwrap());
    harness.restart().await;
    let connection = harness.connect().await;

    let mut follow = open(&connection, &thread_id, 0).await;
    let Message::Opened { start: Some(start), .. } = next(&mut follow).await else { panic!("the open said no start") };
    let mut opening = Vec::new();
    loop {
        match next(&mut follow).await {
            Message::Items { items } => opening.extend(items),
            Message::Synced { .. } => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    let (agents, last): (Vec<Item>, Vec<Item>) = opening.into_iter().partition(|item| item.seq < start);
    let agents: Vec<&str> = agents.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(agents, [agent_call.id.as_str()], "the calls that started agents come before the last turns");
    let opened = wire_bytes(&last);
    assert!(opened <= PAGE_BYTES + 64 * 1024, "the open took {opened} bytes of {whole}");
    assert_eq!((last.first().map(|item| item.seq), last.last().map(|item| item.seq)), (Some(start), Some(end - 1)));
    assert!(matches!(&last[0].kind, ItemKind::User { .. }), "the open starts at a turn");
    let ItemKind::Tool { call } = &last[1].kind else { panic!("{:?}", last[1]) };
    assert!(call.cut && call.output.as_ref().is_some_and(|output| output.len() < 1000) && call.input.len() < 1000);

    let request = Request::ToolCall { thread_id: thread_id.clone(), item_id: last[1].id.clone() };
    let Message::Item { item } = connection.request(&request).await.unwrap() else { panic!("no tool call came") };
    let ItemKind::Tool { call: whole_call } = item.kind else { panic!("not a tool call") };
    assert!(!whole_call.cut && whole_call.output.is_some_and(|output| output.len() > 20_000));

    let mut seqs: Vec<u64> = last.iter().map(|item| item.seq).collect();
    let mut before = start;
    let mut pages = 0;
    while before > 0 {
        let page = PageAt::Before { seq: before, stop: None };
        let request = Request::History { thread_id: thread_id.clone(), page };
        let Message::History { items, from, to } = connection.request(&request).await.unwrap() else {
            panic!("no page came")
        };
        let bytes = wire_bytes(&items);
        assert!(bytes <= MOST_BYTES && items.len() <= MOST_ITEMS, "a page took {bytes} bytes");
        assert!(bytes <= PAGE_BYTES + 64 * 1024, "a page took {bytes} bytes");
        assert_eq!((to, items.first().map_or(from, |item| item.seq)), (before, from));
        seqs.splice(0..0, items.iter().map(|item| item.seq));
        before = from;
        pages += 1;
    }
    assert!(pages > 10, "{pages} pages");
    assert_eq!(seqs, (0..end).collect::<Vec<_>>());

    let middle = format!("long-{}", end / 2);
    let item = store.item(&thread_id, &middle).unwrap().unwrap();
    let request = Request::History { thread_id: thread_id.clone(), page: PageAt::Around { item_id: middle } };
    let Message::History { items, from, .. } = connection.request(&request).await.unwrap() else { panic!("no page") };
    assert!(matches!(&items[0].kind, ItemKind::User { .. }) && items[0].seq == from && from <= item.seq);
    assert!(items.iter().any(|around| around.id == item.id) && wire_bytes(&items) <= PAGE_BYTES + 64 * 1024);

    let request = Request::FindInThread { thread_id: thread_id.clone(), query: "TURN 150".into() };
    let Message::FoundInThread { items, complete } = connection.request(&request).await.unwrap() else {
        panic!("nothing was found")
    };
    let asked: Vec<&str> = items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::User { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(asked, ["Turn 150"], "a message far before the last turns is found");
    assert!(complete);
}

#[tokio::test]
async fn a_threads_media_is_counted_whole_and_sent_around_the_one_asked_for() {
    use motile_protocol::wire::{Media, MediaAt, SEND_TO_USER_TOOL};

    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    finished_transcript(&connection, &thread_id).await;
    let store = Store::open(&harness.dir.path().join("motile.sqlite")).unwrap();
    let kept = store.items_since(&thread_id, 0).unwrap();
    let first_seq = kept.iter().map(|item| item.seq).max().unwrap() + 1;
    let media = |name: String, video: bool, file: bool| Media {
        id: name.clone(),
        src: format!("/out/{name}"),
        video,
        file,
        size: 1,
        width: None,
        height: None,
        poster: None,
    };
    for at in 0..300u64 {
        let (seq, shot, clip) = (first_seq + at, format!("shot-{at}.png"), format!("clip-{at}.mp4"));
        let text = format!("![shot](/out/{shot})\n\n![clip](/out/{clip})");
        let shown =
            vec![media(shot, false, false), media(clip, true, false), media(format!("notes-{at}.txt"), false, true)];
        let item = Item {
            id: format!("shows-{at}"),
            seq,
            rev: 10_000 + seq,
            created_at: 0.0,
            media: shown,
            files: Vec::new(),
            parent: None,
            ui: Default::default(),
            highlights: Vec::new(),
            actor: Default::default(),
            kind: ItemKind::Assistant { text },
        };
        store.save_item(&thread_id, &item).unwrap();
    }
    let input = json!({ "message": "![sent](/out/sent.png)" }).to_string();
    let sent: Item = serde_json::from_value(json!({
        "id": "sends", "seq": first_seq + 300, "rev": 10_300 + first_seq, "created_at": 0.0, "type": "tool",
        "media": [media("sent.png".into(), false, false)],
        "call": { "id": "sends", "name": SEND_TO_USER_TOOL, "input": input, "output": null, "status": "succeeded" },
    }))
    .unwrap();
    store.save_item(&thread_id, &sent).unwrap();
    harness.restart().await;
    let connection = harness.connect().await;

    let at = MediaAt::Shown { item: "shows-150".into(), media: "clip-150.mp4".into() };
    let request = Request::ThreadMedia { thread_id: thread_id.clone(), at, before: 20, after: 20, sent: false };
    let Message::ThreadMedia { total, videos, first, items, found, .. } = connection.request(&request).await.unwrap()
    else {
        panic!("no media came")
    };
    assert_eq!((total, videos, found), (600, 300, Some(301)));
    assert_eq!(first, 280);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, (140..=160).map(|at| format!("shows-{at}")).collect::<Vec<_>>());
    let shown = motile_core::gallery::gallery(&items, "/");
    assert_eq!(shown[(301 - first) as usize].media, "clip-150.mp4");

    let request = Request::ThreadMedia {
        thread_id: thread_id.clone(),
        at: MediaAt::Index { index: u32::MAX },
        before: 20,
        after: 20,
        sent: false,
    };
    let Message::ThreadMedia { found, items, .. } = connection.request(&request).await.unwrap() else {
        panic!("no media")
    };
    assert_eq!(found, Some(599));
    assert_eq!(items.last().map(|item| item.id.as_str()), Some("shows-299"));

    let at = MediaAt::Shown { item: "shows-150".into(), media: "notes-150.txt".into() };
    let request = Request::ThreadMedia { thread_id: thread_id.clone(), at, before: 20, after: 20, sent: false };
    let Message::ThreadMedia { found, items, .. } = connection.request(&request).await.unwrap() else {
        panic!("no media")
    };
    assert_eq!((found, items.len()), (None, 0), "a plain file isn't among them");

    let at = MediaAt::Shown { item: "sends".into(), media: "sent.png".into() };
    let request = Request::ThreadMedia { thread_id, at, before: 20, after: 20, sent: true };
    let Message::ThreadMedia { total, videos, first, found, items, .. } = connection.request(&request).await.unwrap()
    else {
        panic!("no media")
    };
    assert_eq!(
        (total, videos, found),
        (601, 300, Some(600)),
        "what the agent sent counts for a client that knows of it"
    );
    let shown = motile_core::gallery::gallery(&items, "/");
    assert_eq!((first as usize + shown.len(), shown.last().unwrap().media.as_str()), (601, "sent.png"));
}

/// The states a new link goes through until it is connected, past the one it starts in. Its path
/// can show up while it still dials, which says nothing new of its state.
async fn states_until_connected(events: &mut mpsc::UnboundedReceiver<(String, LinkEvent)>) -> Vec<State> {
    let mut states = Vec::new();
    let mut last = State::default();
    while last != State::Connected {
        let (_, event) = tokio::time::timeout(TIMEOUT, events.recv()).await.expect("the link didn't connect").unwrap();
        let LinkEvent::Status(status) = event else { continue };
        if status.state != last {
            last = status.state;
            states.push(last);
        }
    }
    states
}

/// Waits for the link to say `state`, past what the connection before it still says.
async fn reaches(events: &mut mpsc::UnboundedReceiver<(String, LinkEvent)>, state: State) {
    loop {
        let (_, event) = tokio::time::timeout(TIMEOUT, events.recv()).await.expect("the link didn't change").unwrap();
        if let LinkEvent::Status(status) = event
            && status.state == state
        {
            return;
        }
    }
}

#[tokio::test]
async fn a_link_given_a_new_endpoint_leaves_the_old_one_and_connects_again() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let (events, mut received) = mpsc::unbounded_channel();
    let stale = bind(&harness.app_key, true).await.unwrap();
    let link = Link::connect(stale.clone(), harness.address.clone(), Away::new(), events, false);
    assert_eq!(states_until_connected(&mut received).await, [State::Connected]);

    link.redial_on(bind(&harness.app_key, true).await.unwrap());
    reaches(&mut received, State::Connecting).await;
    reaches(&mut received, State::Connected).await;

    stale.close().await;
    let add = Request::AddProject { path: harness.folder("project") };
    assert_eq!(link.request(&add).await.unwrap(), Message::Ok);
    link.shutdown();
}

/// What the server next says it has for dictation.
async fn voice_models(events: &mut mpsc::UnboundedReceiver<(String, LinkEvent)>) -> VoiceModels {
    loop {
        let (_, event) = tokio::time::timeout(TIMEOUT, events.recv()).await.expect("no voice models came").unwrap();
        if let LinkEvent::VoiceModels(models) = event {
            return models;
        }
    }
}

#[tokio::test]
async fn a_dictation_goes_to_the_server_and_comes_back_written_out_and_polished() {
    use base64::Engine;
    use motile_core::voice::{self, Phase, Polish, Route, Sessions, Settings};
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let (events, mut received) = mpsc::unbounded_channel();
    let link =
        Link::connect(bind(&harness.app_key, true).await.unwrap(), harness.address.clone(), Away::new(), events, false);
    let models = voice_models(&mut received).await;
    let turbo = models.models.iter().find(|model| model.id == "large-v3-turbo").unwrap();
    assert!(turbo.selected && turbo.status == ModelStatus::Missing && models.supported);

    let file = harness.dir.path().join("whisper.bin");
    std::fs::write(&file, b"ggml").unwrap();
    let path = file.to_string_lossy().into_owned();
    assert_eq!(link.request(&Request::VoiceUseExisting { path }).await.unwrap(), Message::Ok);
    let mut models = voice_models(&mut received).await;
    while !models.models.iter().any(|model| model.id == "existing" && model.selected) {
        models = voice_models(&mut received).await;
    }

    let sessions = Sessions::default();
    let settings = Settings { remove_fillers: true, language: "tr-TR".into(), ..Settings::default() };
    let words = vec![VoiceWord { term: "Motile".into(), aliases: vec!["motel".into()] }];
    let (told, mut previews) = mpsc::unbounded_channel();
    let route = Route::Server(link.clone(), VoiceEngine::Local);
    let preview = move |text| told.send(text).unwrap();
    let polish = Some(Polish { words, writer: None });
    let session = voice::start(&sessions, route, &settings, polish, 48_000, preview).unwrap();
    let tone: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
    let pcm = base64::engine::general_purpose::STANDARD.encode(motile_protocol::voice::pcm_bytes(&tone));
    for _ in 0..30 {
        voice::audio(&sessions, &session, &pcm).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let phases = std::sync::Mutex::new(Vec::new());
    let phase = |phase| phases.lock().unwrap().push(phase);
    let written = voice::finish(sessions.clone(), session, settings.clone(), None, phase).await.unwrap();

    assert_eq!(written.text, "3 seconds on the Motile in tr-TR");
    assert_eq!(*phases.lock().unwrap(), [Phase::Transcribing]);
    assert!(previews.try_recv().unwrap().ends_with("seconds on the motel in tr-TR"));
    let route = Route::Server(link.clone(), VoiceEngine::Local);
    let session = voice::start(&sessions, route, &settings, None, 16_000, |_| {}).unwrap();
    voice::audio(&sessions, &session, &pcm).unwrap();
    let raw = voice::finish(sessions.clone(), session, settings.clone(), None, |_| {}).await.unwrap();
    assert_eq!(raw.text, "um, 0 seconds on the motel in tr-TR");
    let route = Route::Server(link.clone(), VoiceEngine::Cloud { provider: Provider::Openai });
    let session = voice::start(&sessions, route, &settings, None, 16_000, |_| {}).unwrap();
    voice::audio(&sessions, &session, &pcm).unwrap();
    let refused = voice::finish(sessions, session, settings.clone(), None, |_| {}).await.unwrap_err();
    assert_eq!(refused.to_string(), "Add a key for OpenAI on this server first.");
    let settings = Settings { cleanup: true, ..settings };
    let skip = tokio::sync::Notify::new();
    let unwritten = voice::clean_up("so um".into(), &settings, None, None, &skip, || panic!("no server can")).await;
    assert_eq!((unwritten.text.as_str(), unwritten.notice), ("so um", None));
    let long = "so um ".repeat(4_000);
    let failed = voice::clean_up(long.clone(), &settings, None, Some(link.clone()), &skip, || {}).await;
    assert_eq!(failed.text, long);
    assert_eq!(failed.notice.as_deref(), Some("The cleanup didn't work, so it went in as heard."));
    link.shutdown();
}

#[tokio::test]
async fn a_request_made_while_the_link_dials_waits_for_the_connection() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let (events, _received) = mpsc::unbounded_channel();
    let link =
        Link::connect(bind(&harness.app_key, true).await.unwrap(), harness.address.clone(), Away::new(), events, false);

    let add = Request::AddProject { path: harness.folder("project") };
    assert_eq!(link.request(&add).await.unwrap(), Message::Ok);
    link.shutdown();
}

#[tokio::test]
async fn an_upload_the_connection_dropped_on_the_way_is_sent_again() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let (events, mut received) = mpsc::unbounded_channel();
    let link =
        Link::connect(bind(&harness.app_key, true).await.unwrap(), harness.address.clone(), Away::new(), events, false);
    assert_eq!(states_until_connected(&mut received).await, [State::Connected]);
    let file = harness.dir.path().join("archive.zip");
    let bytes: Vec<u8> = (0..4_000_000u32).map(|index| (index % 251) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();

    let mut next = Some(bind(&harness.app_key, true).await.unwrap());
    let (path, _) = link
        .upload(&file, None, |sent, size| {
            if sent > size / 2
                && let Some(endpoint) = next.take()
            {
                link.redial_on(endpoint);
            }
        })
        .await
        .unwrap();

    assert!(next.is_none(), "the connection was dropped during the upload");
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    link.shutdown();
}

#[tokio::test]
async fn the_thread_list_follows_new_retitled_and_deleted_threads() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, threads, .. } = next(&mut list).await else {
        panic!("the list starts with a welcome")
    };
    assert!(threads.is_empty());
    assert_eq!(server.agents.len(), 4);

    let text = "Please look at README.md and tell me what this project is actually for.\nBe brief.";
    let thread_id = send(&connection, None, new_thread, text).await;
    let first = next_thread(&mut list).await;
    assert_eq!(first.id, thread_id);
    assert_eq!(first.title, "Please look at README.md and tell me what this pro...");
    assert!(first.running);

    // The agent's title replaces the placeholder, and the turn ends.
    let titled = thread_where(&mut list, |thread| thread.title == "Use an F-String in Greet").await;
    assert_eq!(titled.id, thread_id);
    let ended = if titled.running { thread_where(&mut list, |thread| !thread.running).await } else { titled };
    assert!(ended.turn_ended_at.is_some());
    assert!(ended.rev > 0);

    let renamed = ThreadChange { title: Some(" Readme ".to_string()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, renamed).await, Message::Ok);
    assert_eq!(next_thread(&mut list).await.title, "Readme");

    // A thread that finishes goes to the top of the active ones, until the user moves it.
    assert!(ended.position > ended.created_at);
    let moved = ThreadChange { position: Some(1234.5), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, moved).await, Message::Ok);
    assert_eq!(next_thread(&mut list).await.position, 1234.5);

    // Among the working ones it stays where it was created, however often it finishes.
    assert_eq!(ended.working_position, ended.created_at);
    let moved = ThreadChange { working_position: Some(4321.5), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, moved).await, Message::Ok);
    assert_eq!(next_thread(&mut list).await.working_position, 4321.5);

    // Where the user moved it among the active ones lasts until it finishes again; among the
    // working ones it lasts.
    send(&connection, Some(thread_id.clone()), None, "And once more").await;
    thread_where(&mut list, |thread| thread.running).await;
    let again = thread_where(&mut list, |thread| !thread.running).await;
    assert!(again.position > ended.position);
    assert_eq!(again.working_position, 4321.5);

    connection.request(&Request::Delete { thread_id: thread_id.clone() }).await.unwrap();
    let mut deleted = next(&mut list).await;
    while matches!(deleted, Message::Projects { .. }) {
        deleted = next(&mut list).await;
    }
    assert_eq!(deleted, Message::ThreadDeleted { thread_id: thread_id.clone() });
    let Message::Error { .. } = next(&mut open(&connection, &thread_id, 0).await).await else {
        panic!("a deleted thread can't be opened");
    };
}

#[tokio::test]
async fn a_client_that_comes_back_to_the_list_is_sent_only_the_threads_that_changed() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let mut watching = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut watching).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let kept = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    let gone = send(&connection, None, new_thread.clone(), "And the other one?").await;
    let untouched = send(&connection, None, new_thread, "And the last one?").await;
    for thread_id in [&kept, &gone, &untouched] {
        finished_transcript(&connection, thread_id).await;
    }
    // Titled from the transcript once its turn ends, which would be a change after the cursor.
    titles_written(&harness, &[&kept, &gone, &untouched]).await;
    let stored = harness.hub.store().load_threads().unwrap();
    let titles: HashMap<String, String> =
        stored.into_iter().map(|stored| (stored.thread.id, stored.thread.title)).collect();
    // Seen on a list, a title is in the list's log, where the cursor comes from.
    let mut seen = HashSet::new();
    while seen.len() < 3 {
        let thread = next_thread(&mut watching).await;
        if titles.get(&thread.id) == Some(&thread.title) {
            seen.insert(thread.id);
        }
    }
    // A thread says its turn ended, and its title, a moment after its transcript does: the cursor
    // is taken once all of them have, so that they don't count as changes after it.
    let (mut list, cursor) = loop {
        let mut list = connection.follow(&Request::Subscribe).await.unwrap();
        let Message::Welcome { threads, cursor: Some(cursor), removed: None, .. } = next(&mut list).await else {
            panic!("the whole list comes with a cursor")
        };
        assert_eq!(threads.len(), 3);
        let ended = |thread: &Thread| {
            !thread.running && thread.turn_ended_at.is_some() && titles.get(&thread.id) == Some(&thread.title)
        };
        let Some(going) = threads.iter().find(|thread| !ended(thread)) else { break (list, cursor) };
        thread_where(&mut list, |thread| thread.id == going.id && ended(thread)).await;
    };

    let renamed = ThreadChange { title: Some("Notes".to_string()), ..Default::default() };
    assert_eq!(update(&connection, &kept, renamed).await, Message::Ok);
    connection.request(&Request::Delete { thread_id: gone.clone() }).await.unwrap();
    while next(&mut list).await != (Message::ThreadDeleted { thread_id: gone.clone() }) {}

    let mut after = connection.follow(&Request::SubscribeAfter { cursor }).await.unwrap();
    let Message::Welcome { threads, removed: Some(removed), .. } = next(&mut after).await else {
        panic!("a cursor of this run of the server gets the changes")
    };
    assert!(threads.iter().all(|thread| thread.id != untouched), "{threads:?}");
    assert!(threads.iter().any(|thread| thread.id == kept && thread.title == "Notes"), "{threads:?}");
    assert_eq!(removed, [gone]);

    // A cursor of another run of the server gets the whole list.
    let cursor = "another:1".to_string();
    let mut after = connection.follow(&Request::SubscribeAfter { cursor }).await.unwrap();
    let Message::Welcome { threads, removed: None, .. } = next(&mut after).await else {
        panic!("the whole list comes")
    };
    assert_eq!(threads.len(), 2);
}

#[tokio::test]
async fn a_client_from_before_packed_messages_is_sent_them_plain_and_streamed_replies_whole() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let endpoint = bind(&harness.app_key, true).await.unwrap();
    let old = Connection::dial_on(&endpoint, &harness.address, &[], &[motile_protocol::ALPN]).await.unwrap();
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Look around").await;
    finished_transcript(&connection, &thread_id).await;

    let mut transcript = Transcript::default();
    let mut follow = open(&old, &thread_id, 0).await;
    transcript.follow_until_idle(&mut follow).await;
    send(&connection, Some(thread_id.clone()), None, "Add a rate limiter to the API").await;
    while transcript.turn_ends().len() < 2 || transcript.running {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.done.is_empty());
    assert_eq!(transcript.items, finished_transcript(&connection, &thread_id).await.items);
}

#[tokio::test]
async fn a_thread_the_client_names_starts_once_however_often_it_is_sent() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let id = "6F1C2E0A-3B4D-4E5F-8A9B-0C1D2E3F4A5B".to_string();
    let new_thread = harness
        .new_thread(&connection, Agent::Claude)
        .await
        .map(|new_thread| NewThread { id: Some(id.clone()), ..new_thread });
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;

    assert_eq!(send(&connection, None, new_thread.clone(), "Tell me about README.md").await, id);
    assert_eq!(next_thread(&mut list).await.id, id);
    assert_eq!(send(&connection, None, new_thread.clone(), "Tell me about README.md").await, id);
    let transcript = finished_transcript(&connection, &id).await;
    assert_eq!(messages_and_turn_ends(&transcript), ["Tell me about README.md", "(turn end)"]);

    // Once the thread is deleted, its message starts a thread of its own, once.
    connection.request(&Request::Delete { thread_id: id.clone() }).await.unwrap();
    while next(&mut list).await != (Message::ThreadDeleted { thread_id: id.clone() }) {}
    let again = send(&connection, None, new_thread.clone(), "Tell me about README.md").await;
    assert_ne!(again, id);
    assert_eq!(thread_where(&mut list, |thread| thread.id == again).await.id, again);
    assert_eq!(send(&connection, None, new_thread.clone(), "Tell me about README.md").await, again);

    let made_up = new_thread.map(|new_thread| NewThread { id: Some("../threads".to_string()), ..new_thread });
    let request = Request::Send {
        thread_id: None,
        new_thread: made_up.map(Box::new),
        text: "Hello".to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let refused = connection.request(&request).await.unwrap();
    assert!(matches!(refused, Message::Error { .. }), "{refused:?}");
}

fn outgoing(thread_id: &str, text: &str) -> Outgoing {
    Outgoing {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: "server".to_string(),
        thread_id: thread_id.to_string(),
        new_thread: None,
        text: text.to_string(),
        attachments: Vec::new(),
        now: false,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
        shown: serde_json::Value::Null,
        sent_at: 0.0,
        tries: 0,
        error: None,
        on_the_way: false,
    }
}

#[tokio::test]
async fn a_message_sent_again_by_its_id_reaches_its_thread_once() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.05").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Tell me about README.md").await;
    let sent = Message::Sent { thread_id: thread_id.clone() };
    let folder = tempfile::tempdir().unwrap();
    let cache = Cache::open(&folder.path().join("cache.sqlite")).unwrap();
    let mut outbox = Outbox::load(&cache);

    // Sent while the turn runs, so the server queues it, then again as if the answer was lost.
    let queued = outgoing(&thread_id, "And the tests?");
    outbox.add(&cache, queued.clone());
    assert_eq!(connection.request(&queued.request()).await.unwrap(), sent);
    assert_eq!(connection.request(&queued.request()).await.unwrap(), sent);

    // The client restarted before it heard, and sends what its outbox kept on a new connection.
    let restarted = Outbox::load(&cache);
    let again = harness.connect().await;
    assert_eq!(again.request(&restarted.messages()[0].request()).await.unwrap(), sent);
    finished_transcript(&connection, &thread_id).await;

    let after = outgoing(&thread_id, "Thanks");
    assert_eq!(connection.request(&after.request()).await.unwrap(), sent);
    assert_eq!(again.request(&after.request()).await.unwrap(), sent);

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(
        messages_and_turn_ends(&transcript),
        ["Tell me about README.md", "(turn end)", "And the tests?", "(turn end)", "Thanks", "(turn end)"]
    );
    let mut made_up = after.request();
    if let Request::Send { message_id, .. } = &mut made_up {
        *message_id = Some("not-a-uuid".to_string());
    }
    assert!(matches!(connection.request(&made_up).await.unwrap(), Message::Error { .. }));
}

#[tokio::test]
async fn a_vague_first_message_is_titled_from_the_transcript_once_the_turn_ends() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.01").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;

    send(&connection, None, new_thread, "fix this").await;
    let mut seen = Vec::new();
    let refined = thread_where(&mut list, |thread| {
        seen.push((thread.title.clone(), thread.running));
        thread.title == "Refined From Transcript"
    })
    .await;

    assert!(!refined.running);
    assert!(seen.iter().all(|(title, _)| title == "fix this" || title == "Refined From Transcript"), "{seen:?}");
    assert!(
        seen.contains(&("fix this".to_string(), false)),
        "the placeholder stays until the turn has ended: {seen:?}"
    );
}

#[tokio::test]
async fn a_tool_call_of_claude_that_needs_approval_waits_for_the_answer() {
    a_tool_call_that_needs_approval_waits_for_the_answer(Agent::Claude).await;
}

#[tokio::test]
async fn a_tool_call_of_codex_that_needs_approval_waits_for_the_answer() {
    a_tool_call_that_needs_approval_waits_for_the_answer(Agent::Codex).await;
}

async fn a_tool_call_that_needs_approval_waits_for_the_answer(agent: Agent) {
    let harness = Harness::start(fixture(agent), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Use an f-string and run greet.py").await;
    let answer = |approval_id: String, allow| {
        let request = Request::Answer { thread_id: thread_id.clone(), approval_id, allow, answers: HashMap::new() };
        let connection = &connection;
        async move { connection.request(&request).await }
    };

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let edit = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(edit.tool_name, "Edit");
    assert!(edit.input.contains("greet.py"));
    let waiting = thread_where(&mut list, |thread| thread.needs_approval).await;
    assert!(waiting.running, "the turn stands still, it has not ended");
    assert_eq!(waiting.asking, Some(Ask::Approval));

    assert_eq!(answer(edit.id.clone(), true).await.unwrap(), Message::Ok);
    while transcript.approvals.first().is_none_or(|approval| approval.id == edit.id) {
        transcript.apply(next(&mut follow).await);
    }
    let bash = transcript.approvals[0].clone();
    assert_eq!(bash.tool_name, "Bash");
    let twice = answer(edit.id, true).await.unwrap();
    assert!(matches!(twice, Message::Error { message } if message.contains("no longer waits")));

    assert_eq!(answer(bash.id, false).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.tools(), vec![("Edit", ToolStatus::Succeeded), ("Bash", ToolStatus::Failed)]);
    let user = Actor::device(harness.app_key.public());
    let deciders: Vec<&Actor> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Tool { call } => Some(&call.decided_by),
            _ => None,
        })
        .collect();
    assert_eq!(deciders, [&user, &user], "the transcript keeps who allowed and refused each call");
    assert_eq!(transcript.texts().last().unwrap(), &"`greet` uses an f-string now. I didn't run it.");
    assert!(transcript.approvals.is_empty());
    let ended = thread_where(&mut list, |thread| !thread.running).await;
    assert!(!ended.needs_approval);
    assert_eq!(ended.asking, None);
    assert_eq!(harness.recorded_turns().len(), 1, "the answers reach the process that asked");
}

/// Follows the thread until the turn waits with a tool call.
async fn first_approval(transcript: &mut Transcript, follow: &mut Follow) -> Approval {
    while transcript.approvals.is_empty() {
        transcript.apply(next(follow).await);
    }
    transcript.approvals[0].clone()
}

#[tokio::test]
async fn a_client_watching_alerts_hears_each_approval_and_the_end_of_the_turn() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let thread_id = send(&connection, None, new_thread, "Use an f-string and run greet.py").await;
    let answer = |approval_id: String, allow| {
        let request = Request::Answer { thread_id: thread_id.clone(), approval_id, allow, answers: HashMap::new() };
        let connection = &connection;
        async move { connection.request(&request).await }
    };
    let mut next_alert = async || match next(&mut alerts).await {
        Message::Alert { alert } => alert,
        other => panic!("expected an alert, got {other:?}"),
    };

    let edit = next_alert().await;
    assert_eq!((edit.thread_id.as_str(), edit.kind), (thread_id.as_str(), AlertKind::Approval));
    assert_eq!(edit.server_id, harness.server_key.public());
    assert_eq!(edit.project, "project");
    assert_eq!(edit.body, "Needs your approval · Editing /srv/api/greet.py");
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(answer(approval.id.clone(), true).await.unwrap(), Message::Ok);

    let bash = next_alert().await;
    assert_eq!(bash.kind, AlertKind::Approval);
    assert!(bash.body.starts_with("Needs your approval · Running"), "{}", bash.body);
    while transcript.approvals.first().is_none_or(|waiting| waiting.id == approval.id) {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(answer(transcript.approvals[0].id.clone(), false).await.unwrap(), Message::Ok);

    let finished = next_alert().await;
    assert_eq!((finished.thread_id.as_str(), finished.kind), (thread_id.as_str(), AlertKind::Finished));
    assert_eq!(finished.body, "Finished");
    assert_ne!(finished.id, edit.id);
}

#[tokio::test]
async fn a_dialog_that_holds_up_a_command_shows_on_its_thread_alerts_is_told_to_its_agent_and_can_be_dismissed() {
    let screen = tempfile::tempdir().unwrap();
    let folder = screen.path().to_string_lossy().into_owned();
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("MOTILE_SCREEN_STAND_IN", &folder)]).await;
    harness.hub.keep_dialogs_watched(Some(screen.path().to_path_buf()));
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let thread_id = send(&connection, None, new_thread, "Resolve the package").await;

    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!((alert.thread_id.as_str(), alert.kind), (thread_id.as_str(), AlertKind::Dialog));
    assert!(alert.body.starts_with("Waits on a dialog on the screen · swift-package wants to use"), "{}", alert.body);
    let dialogs = thread_now(&connection, &thread_id).await.dialogs;
    assert_eq!(dialogs.len(), 1);
    assert_eq!((dialogs[0].kind, dialogs[0].area), (DialogKind::Password, motile_server::dialogs::STAND_IN_AREA));

    let dismissed = ThreadChange { dismissed_dialog: Some(dialogs[0].id.clone()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, dismissed).await, Message::Ok);
    assert!(thread_now(&connection, &thread_id).await.dialogs.is_empty(), "a dismissed dialog leaves the thread");
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(thread_now(&connection, &thread_id).await.dialogs.is_empty(), "and doesn't come back while it is open");

    std::fs::remove_file(screen.path().join("dialog")).unwrap();
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.senders()[1], &Actor::Server { reason: ServerReason::Dialog }, "the agent was told");
    assert!(transcript.user_texts()[1].contains("“swift-package wants to use"), "{}", transcript.user_texts()[1]);
    assert!(transcript.texts().last().unwrap().starts_with("The keychain dialog"), "the agent read it");
    while !thread_now(&connection, &thread_id).await.dialogs.is_empty() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn an_agent_that_may_answer_dialogs_is_told_to_and_the_user_isnt_alerted_of_one_it_answers() {
    let screen = tempfile::tempdir().unwrap();
    let folder = screen.path().to_string_lossy().into_owned();
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("MOTILE_SCREEN_STAND_IN", &folder)]).await;
    harness.hub.keep_dialogs_watched(Some(screen.path().to_path_buf()));
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    server_until(&mut list, "it starts off", |server| server.answer_dialogs == Some(false)).await;
    assert_eq!(connection.request(&Request::SetAnswerDialogs { enabled: true }).await.unwrap(), Message::Ok);
    server_until(&mut list, "it says so", |server| server.answer_dialogs == Some(true)).await;
    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    computer_use_until(&mut list, |computer_use| matches!(computer_use.state, ComputerUseState::Ready { .. })).await;

    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let thread_id = send(&connection, None, new_thread, "Resolve the package").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.senders()[1], &Actor::Server { reason: ServerReason::Dialog }, "the agent was told");
    assert!(
        transcript.user_texts()[1].contains("answer it with the cua-driver tools"),
        "{}",
        transcript.user_texts()[1]
    );
    assert!(transcript.texts().last().unwrap().starts_with("I denied the keychain dialog"), "the agent answered it");
    assert!(harness.recorded_turns().pop().unwrap().contains("lets you answer the system's dialogs"));

    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!(
        (alert.thread_id.as_str(), alert.kind),
        (thread_id.as_str(), AlertKind::Finished),
        "no alert of the dialog"
    );
    assert!(thread_now(&connection, &thread_id).await.dialogs.is_empty(), "nor does the thread show it");
}

#[tokio::test]
async fn a_server_that_auto_approves_allows_what_agents_with_full_access_still_ask_for() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    server_until(&mut list, "it starts off", |server| server.auto_approve == Some(false)).await;
    let with = async |access| {
        harness.new_thread(&connection, Agent::Claude).await.map(|thread| NewThread { access, ..thread })
    };
    let deciders = |transcript: &Transcript| -> Vec<Actor> {
        let tools = transcript.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Tool { call } => Some(call.decided_by.clone()),
            _ => None,
        });
        tools.collect()
    };
    let by_itself = Actor::Server { reason: ServerReason::Unknown };

    let full = with(AgentAccess::Full).await;
    let waits = send(&connection, None, full.clone(), "Change the settings").await;
    thread_where(&mut list, |thread| thread.id == waits && thread.needs_approval).await;
    let supervised = with(AgentAccess::Supervised).await;
    let watched = send(&connection, None, supervised, "Use an f-string and run greet.py").await;
    thread_where(&mut list, |thread| thread.id == watched && thread.needs_approval).await;

    assert_eq!(connection.request(&Request::SetAutoApprove { enabled: true }).await.unwrap(), Message::Ok);
    let transcript = finished_transcript(&connection, &waits).await;
    assert_eq!(transcript.texts().last().unwrap(), &"The settings allow pushes now.", "what waited goes on");
    assert_eq!(deciders(&transcript), std::slice::from_ref(&by_itself));
    assert!(thread_now(&connection, &watched).await.needs_approval, "a supervised agent still waits for the user");

    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let thread_id = send(&connection, None, full.clone(), "Change the settings").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts().last().unwrap(), &"The settings allow pushes now.");
    assert_eq!(deciders(&transcript), std::slice::from_ref(&by_itself));
    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!((alert.thread_id, alert.kind), (thread_id, AlertKind::Finished), "the user is never asked");

    let change = ThreadChange { access: Some(AgentAccess::Full), ..ThreadChange::default() };
    let update = Request::Update { thread_id: watched.clone(), change };
    assert_eq!(connection.request(&update).await.unwrap(), Message::Ok);
    let transcript = finished_transcript(&connection, &watched).await;
    assert_eq!(deciders(&transcript), [by_itself.clone(), by_itself], "given full access, it goes on");

    let asks = send(&connection, None, full, "Which color?").await;
    let asking = thread_where(&mut list, |thread| thread.id == asks && thread.needs_approval).await;
    assert_eq!(asking.asking, Some(Ask::Question), "a question still waits for the user");
}

#[tokio::test]
async fn a_question_claude_asks_is_answered_by_the_user() {
    a_question_the_agent_asks_is_answered_by_the_user(Agent::Claude).await;
}

#[tokio::test]
async fn a_question_antigravity_asks_is_answered_by_the_user() {
    a_question_the_agent_asks_is_answered_by_the_user(Agent::Antigravity).await;
}

#[tokio::test]
async fn an_antigravity_turn_runs_through_its_acp_server_and_resumes_its_session() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { mut server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let listed = |server: &ServerInfo| {
        let models = server.models.iter().filter(|model| model.agent == Agent::Antigravity);
        models
            .map(|model| (model.id.clone(), model.efforts.join(" "), model.default_effort.clone()))
            .collect::<Vec<_>>()
    };
    while listed(&server).is_empty() {
        let Message::Server { server: told } = next(&mut list).await else { continue };
        server = told;
    }
    assert_eq!(
        listed(&server),
        [
            ("gemini-fake-pro".to_string(), "low medium high xhigh".to_string(), Some("high".to_string())),
            ("gemini-fake-flash".to_string(), "low medium high".to_string(), Some("medium".to_string())),
            ("gemini-fake-orchestrator".to_string(), String::new(), None),
        ],
        "each model takes the efforts the session offers once switched to it"
    );
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await.unwrap();
    let new_thread = NewThread { model: Some("gemini-fake-flash".into()), ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Look around").await;

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts(), vec!["Antigravity here. You said: Look around"]);
    assert_eq!(transcript.tools(), vec![("TodoWrite", ToolStatus::Succeeded), ("Bash", ToolStatus::Succeeded)]);
    let ran = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.name == "Bash" => Some((call.input.clone(), call.output.clone())),
        _ => None,
    });
    assert_eq!(ran, Some((r#"{"command":"ls"}"#.to_string(), Some("greet.py\nREADME.md\n".to_string()))));
    assert!(transcript.errors().is_empty());

    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    let resumed = finished_transcript(&connection, &thread_id).await;
    assert_eq!(resumed.turn_ends().len(), 2);
    assert_eq!(
        resumed.texts(),
        vec!["Antigravity here. You said: Look around", "Antigravity here. You said: Thanks"],
        "the resumed turn's reply doesn't take the place of the first one's"
    );

    let turns = harness.recorded_turns();
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert!(turns.iter().all(|turn| turn.starts_with("acp\n--gemini-dir\n")), "{turns:?}");
    let mut asked = harness.recorded_changes();
    // Its title is written in a conversation of its own.
    asked.retain(|line| line.get("written").is_none());
    let method = |line: &serde_json::Value| line.as_object().and_then(|line| line.keys().next().cloned());
    let methods: Vec<String> = asked.iter().filter_map(method).collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "authenticate",
            "session/new",
            "session/set_config_option",
            "session/prompt",
            "initialize",
            "authenticate",
            "session/resume",
            "session/set_config_option",
            "session/prompt"
        ]
    );
    assert_eq!(asked[1]["authenticate"]["methodId"], "oauth-personal");
    let started = &asked[2]["session/new"];
    let instructions = started["_meta"]["antigravity"]["systemPrompt"]["append"].as_str().unwrap();
    assert!(instructions.starts_with("You run in Motile through the Antigravity harness"), "{instructions}");
    let servers: Vec<&str> =
        started["mcpServers"].as_array().unwrap().iter().filter_map(|server| server["name"].as_str()).collect();
    assert!(servers.contains(&"motile"), "{servers:?}");
    assert_eq!(asked[3]["session/set_config_option"]["value"], "gemini-fake-flash");
    assert_eq!(asked[7]["session/resume"]["sessionId"], asked[9]["session/prompt"]["sessionId"]);
}

#[tokio::test]
async fn antigravity_writes_with_its_tools_refused_and_leaves_no_conversation() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let titled = async |list: &mut Follow| {
        let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
        let thread_id = send(&connection, None, new_thread, "Add a rate limiter").await;
        thread_where(list, |thread| thread.id == thread_id && thread.title == "Add API Rate Limiting").await;
    };
    titled(&mut list).await;
    let [title] = &written(&connection, Agent::Antigravity).await[..] else { panic!("one model wrote") };
    assert_eq!(title.model, "gemini-fake-flash");
    assert_eq!(title.tokens, Tokens { input: 5834, cache_read: 9672, cache_write: 0, output: 24 });

    let pick = Request::SetWriter {
        purpose: WriterPurpose::Text,
        model: Some("gemini-fake-pro".into()),
        effort: Some("low".into()),
    };
    assert_eq!(connection.request(&pick).await.unwrap(), Message::Ok);
    titled(&mut list).await;
    let ran = |model: &str, effort: &str| json!({"model": model, "thought_level": effort, "mode": "default"});
    assert_eq!(
        harness.recorded_requests("written"),
        [ran("gemini-fake-flash", "medium"), ran("gemini-fake-pro", "low")],
        "an automatic model, then the picked one"
    );
    let mut cleaned = Vec::new();
    for _ in 0..TIMEOUT.as_millis() / 50 {
        cleaned = harness.recorded_turns_in("cleaned.txt");
        if cleaned.len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(cleaned.len(), 3, "the two that wrote, and the one that listed the models");
    assert!(
        cleaned.iter().all(|cleaned| cleaned.strip_prefix("--yes\n").is_some_and(|id| !id.is_empty())),
        "{cleaned:?}"
    );
}

#[tokio::test]
async fn an_antigravity_tool_call_waits_for_the_users_answer_under_supervised_access() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
    let thread_id = send(&connection, None, new_thread, "Please run greet.py").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    assert_eq!((approval.tool_name.as_str(), approval.input.as_str()), ("Bash", r#"{"command":"python3 greet.py"}"#));
    let allow = Request::Answer {
        thread_id: thread_id.clone(),
        approval_id: approval.id,
        allow: true,
        answers: HashMap::new(),
    };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.texts().last().unwrap(), &"It printed Hello, world!");
    assert_eq!(transcript.tools().last(), Some(&("Bash", ToolStatus::Succeeded)));
    assert!(transcript.approvals.is_empty());
}

#[tokio::test]
async fn a_client_watching_the_machine_gets_the_kept_samples_then_each_new_one() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut stats = connection.follow(&Request::WatchStats).await.unwrap();
    assert!(matches!(next(&mut stats).await, Message::Stats { .. }));
    let Message::Stats { stats: sampled } = next(&mut stats).await else { panic!("the server sent something else") };
    assert_eq!(sampled.samples.len(), 1);
    assert!(sampled.cores > 0 && sampled.memory_total > 0 && sampled.disk_total > 0);
    assert!(sampled.samples[0].memory_used > 0 && sampled.disk_used <= sampled.disk_total);
}

#[tokio::test]
async fn a_terminal_runs_a_shell_in_the_thread_folder_until_it_is_closed() {
    use motile_protocol::terminal::{Line, TerminalInput, TerminalUpdate};
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert!(server.terminals);
    let thread_id = send(&connection, None, new_thread, "Hello").await;
    thread_where(&mut list, |thread| thread.id == thread_id && !thread.running).await;

    let terminal_id = "first".to_string();
    let open = |create| Request::OpenTerminal {
        thread_id: thread_id.clone(),
        terminal_id: terminal_id.clone(),
        cols: 40,
        rows: 10,
        create,
        project_id: None,
    };
    let (mut send, mut recv) = connection.open(&open(true)).await.unwrap();
    let mut rows: Vec<Line> = Vec::new();
    let mut next_update = async || {
        tokio::time::timeout(TIMEOUT, read_frame::<_, TerminalUpdate>(&mut recv))
            .await
            .expect("the terminal went quiet")
            .unwrap()
            .unwrap()
    };
    let TerminalUpdate::Screen(first) = next_update().await else { panic!("the terminal starts with its screen") };
    assert_eq!(first.size, Some((40, 10)));
    assert_eq!(first.history, Some(vec![]));
    rows.resize(10, Line::default());
    let listed = thread_where(&mut list, |thread| thread.id == thread_id && !thread.terminals.is_empty()).await;
    assert_eq!(listed.terminals, vec![terminal_id.clone()]);

    // The shell is the login shell, and PowerShell on Windows.
    let (sums, runs, program) = if cfg!(windows) {
        (
            "\"motile-$(6*7)\"; (Get-Location).Path\n",
            "cmd /c \"echo started& %SystemRoot%\\System32\\PING.EXE -n 30 127.0.0.1 >nul\"\n",
            "PING",
        )
    } else {
        ("echo motile-$((6*7)) && pwd\n", "sh -c 'echo started; exec sleep 30'\n", "sleep")
    };
    write_frame(&mut send, &TerminalInput::Text { text: sums.into() }).await.unwrap();
    let folder = listed.cwd.clone();
    loop {
        let TerminalUpdate::Screen(change) = next_update().await else { panic!("the shell ended") };
        for changed in change.rows {
            rows[changed.row as usize] = changed.line;
        }
        let texts: Vec<String> = rows.iter().map(Line::text).collect();
        let folder_name = Path::new(&folder).file_name().unwrap().to_string_lossy().into_owned();
        if texts.iter().any(|text| text == "motile-42") && texts.iter().any(|text| text.ends_with(&folder_name)) {
            break;
        }
    }

    // A terminal that runs a program is only closed when the user insists.
    write_frame(&mut send, &TerminalInput::Text { text: runs.into() }).await.unwrap();
    loop {
        let TerminalUpdate::Screen(change) = next_update().await else { panic!("the shell ended") };
        if change.rows.iter().any(|changed| changed.line.text() == "started") {
            break;
        }
    }
    let close =
        |force| Request::CloseTerminal { thread_id: thread_id.clone(), terminal_id: terminal_id.clone(), force };
    // The shell's child execs `sleep` once it has echoed; until then it is that child that runs.
    let busy = async || loop {
        let Message::TerminalBusy { program: running } = connection.request(&close(false)).await.unwrap() else {
            panic!("a busy terminal was closed")
        };
        if running.eq_ignore_ascii_case(program) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    tokio::time::timeout(TIMEOUT, busy()).await.expect("the terminal runs its program");
    assert_eq!(connection.request(&close(true)).await.unwrap(), Message::Ok);
    loop {
        match next_update().await {
            TerminalUpdate::Exited { .. } => break,
            TerminalUpdate::Screen(_) => {}
            other => panic!("unexpected update: {other:?}"),
        }
    }
    thread_where(&mut list, |thread| thread.id == thread_id && thread.terminals.is_empty()).await;

    let (_send, mut recv) = connection.open(&open(false)).await.unwrap();
    let closed = read_frame::<_, TerminalUpdate>(&mut recv).await.unwrap().unwrap();
    assert_eq!(closed, TerminalUpdate::Error { message: "This terminal was closed.".into() });
}

#[tokio::test]
async fn a_terminal_opened_before_its_thread_starts_runs_in_the_project_and_is_the_threads() {
    use motile_protocol::terminal::{Line, TerminalInput, TerminalUpdate};
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let mut new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let draft_id = uuid::Uuid::new_v4().to_string();
    new_thread.id = Some(draft_id.clone());
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    assert!(matches!(next(&mut list).await, Message::Welcome { .. }));

    let open = Request::OpenTerminal {
        thread_id: draft_id.clone(),
        terminal_id: "early".into(),
        cols: 40,
        rows: 10,
        create: true,
        project_id: Some(new_thread.project_id.clone()),
    };
    let (mut send_input, mut recv) = connection.open(&open).await.unwrap();
    // PowerShell's `pwd` is a table, cut to the terminal's width.
    let pwd = if cfg!(windows) { "(Get-Location).Path\n" } else { "pwd\n" };
    write_frame(&mut send_input, &TerminalInput::Text { text: pwd.into() }).await.unwrap();
    let folder_name = Path::new(&harness.folder("project")).file_name().unwrap().to_string_lossy().into_owned();
    let mut rows = vec![Line::default(); 10];
    loop {
        let update = tokio::time::timeout(TIMEOUT, read_frame::<_, TerminalUpdate>(&mut recv))
            .await
            .expect("the terminal went quiet")
            .unwrap()
            .unwrap();
        let TerminalUpdate::Screen(change) = update else { panic!("the shell ended") };
        for changed in change.rows {
            rows[changed.row as usize] = changed.line;
        }
        if rows.iter().any(|line| line.text().ends_with(&folder_name)) {
            break;
        }
    }

    let thread_id = send(&connection, None, Some(new_thread), "Hello").await;
    assert_eq!(thread_id, draft_id);
    let started = thread_where(&mut list, |thread| thread.id == thread_id).await;
    assert_eq!(started.terminals, vec!["early".to_string()]);
}

/// What a client of a terminal has of it, and how it came.
#[derive(Default)]
struct ShownTerminal {
    rows: Vec<motile_protocol::terminal::Line>,
    history: Vec<motile_protocol::terminal::Line>,
    bytes: usize,
    packed_frames: usize,
}

impl ShownTerminal {
    /// Takes updates until a row says `text`, or until the shell ends, whose exit code it returns.
    async fn follow(&mut self, recv: &mut iroh::endpoint::RecvStream, text: Option<&str>) -> Option<i32> {
        use motile_protocol::terminal::TerminalUpdate;
        loop {
            let mut frame = vec![0u8; 4];
            tokio::time::timeout(TIMEOUT, recv.read_exact(&mut frame)).await.expect("the terminal went quiet").unwrap();
            let header = u32::from_be_bytes(frame[..4].try_into().unwrap());
            frame.resize(4 + (header & !(1 << 31)) as usize, 0);
            recv.read_exact(&mut frame[4..]).await.unwrap();
            self.bytes += frame.len();
            self.packed_frames += (header >> 31) as usize;
            let change = match read_frame(&mut frame.as_slice()).await.unwrap().unwrap() {
                TerminalUpdate::Screen(change) => change,
                TerminalUpdate::Exited { code } => return code,
                other => panic!("unexpected update: {other:?}"),
            };
            if let Some((_, rows)) = change.size {
                self.rows = vec![Default::default(); rows as usize];
            }
            if let Some(history) = change.history {
                self.history = history;
            }
            self.history.extend(change.scrolled);
            for changed in change.rows {
                self.rows[changed.row as usize] = changed.line;
            }
            if text.is_some_and(|text| self.rows.iter().any(|line| line.text() == text)) {
                return None;
            }
        }
    }
}

#[tokio::test]
async fn a_terminal_is_sent_packed_to_a_client_that_reads_it_so_and_plain_to_one_from_before() {
    use motile_protocol::terminal::TerminalInput;
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let packed = harness.connect().await;
    let endpoint = bind(&harness.app_key, true).await.unwrap();
    let plain = Connection::dial_on(&endpoint, &harness.address, &[], &[motile_protocol::ALPN]).await.unwrap();
    let project_id = harness.project(&packed).await.id;
    let open = Request::OpenTerminal {
        thread_id: uuid::Uuid::new_v4().to_string(),
        terminal_id: "first".into(),
        cols: 80,
        rows: 24,
        create: true,
        project_id: Some(project_id),
    };
    let lines = |count: u32, end: &str| match cfg!(windows) {
        true => format!("1..{count} | % {{ \"$([char]27)[32mline $_$([char]27)[0m is built\" }}; \"{end}-$(6*7)\"\n"),
        false => format!(
            "for i in $(seq {count}); do printf '\\033[32mline %s\\033[0m is built\\n' $i; done; echo {end}-$((6*7))\n"
        ),
    };
    let text = |text: String| TerminalInput::Text { text };

    let (mut send, mut recv) = packed.open(&open).await.unwrap();
    write_frame(&mut send, &text(lines(3000, "first"))).await.unwrap();
    ShownTerminal::default().follow(&mut recv, Some("first-42")).await;
    drop((send, recv));

    let (mut old, mut new) = (ShownTerminal::default(), ShownTerminal::default());
    let (_old_send, mut old_recv) = plain.open(&open).await.unwrap();
    let (mut new_send, mut new_recv) = packed.open(&open).await.unwrap();
    old.follow(&mut old_recv, Some("first-42")).await;
    new.follow(&mut new_recv, Some("first-42")).await;
    // Only what opening it sends: how the lines after it split into updates, the short of which go
    // plain, depends on how fast the machine is.
    assert!(new.bytes < old.bytes / 4, "{} bytes packed, {} plain", new.bytes, old.bytes);
    write_frame(&mut new_send, &text(lines(500, "second"))).await.unwrap();
    old.follow(&mut old_recv, Some("second-42")).await;
    new.follow(&mut new_recv, Some("second-42")).await;
    write_frame(&mut new_send, &text("exit 7\n".into())).await.unwrap();
    assert_eq!(old.follow(&mut old_recv, None).await, Some(7));
    assert_eq!(new.follow(&mut new_recv, None).await, Some(7));

    assert!(new.history.len() > 3000, "{} lines", new.history.len());
    assert_eq!(new.history, old.history);
    assert_eq!(new.rows, old.rows);
    assert_eq!(old.packed_frames, 0);
}

#[tokio::test]
async fn a_client_watches_the_screen_controls_it_unlocks_it_hears_when_nothing_is_open_and_shares_copies() {
    use motile_protocol::screen::{Packet, ScreenInput, ScreenUpdate, read_packet};
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let folder = screen_folder();
    let _ = std::fs::remove_file(folder.join("locked"));
    let _ = std::fs::remove_file(folder.join("empty"));
    let (mut send, mut recv) =
        connection.open(&Request::WatchScreen { width: 640, height: 640, bot_id: None }).await.unwrap();
    let mut next_packet = async || {
        tokio::time::timeout(TIMEOUT, read_packet(&mut recv)).await.expect("the screen went quiet").unwrap().unwrap()
    };
    let picture = |width, height, locked| Packet::Update(ScreenUpdate::Picture { width, height, locked });
    assert_eq!(next_packet().await, picture(640, 360, false), "the screen fits what the client shows");
    let Packet::Frame(first) = next_packet().await else { panic!("a frame should follow") };
    assert!(first.keyframe, "the picture starts with a keyframe");

    let pointer = ScreenInput::Pointer { x: 0.25, y: 0.5, buttons: 1 };
    write_frame(&mut send, &pointer).await.unwrap();
    write_frame(&mut send, &ScreenInput::Resize { width: 320, height: 320 }).await.unwrap();
    let mut told_pointer = false;
    loop {
        match next_packet().await {
            Packet::Update(ScreenUpdate::Pointer { x, y }) => told_pointer |= (x, y) == (0.25, 0.5),
            Packet::Update(update) => {
                assert_eq!(update, ScreenUpdate::Picture { width: 320, height: 180, locked: false });
                break;
            }
            Packet::Frame(_) => {}
        }
    }
    let resized = loop {
        match next_packet().await {
            Packet::Update(ScreenUpdate::Pointer { x, y }) => told_pointer |= (x, y) == (0.25, 0.5),
            Packet::Update(update) => panic!("a frame should follow, not {update:?}"),
            Packet::Frame(frame) => break frame,
        }
    };
    assert!(resized.keyframe, "a new size starts with a keyframe");
    while !told_pointer {
        if let Packet::Update(ScreenUpdate::Pointer { x, y }) = next_packet().await {
            told_pointer = (x, y) == (0.25, 0.5);
        }
    }
    let input = std::fs::read_to_string(folder.join("input.jsonl")).unwrap();
    assert!(input.lines().any(|line| serde_json::from_str::<ScreenInput>(line).unwrap() == pointer));

    std::fs::write(folder.join("locked"), "").unwrap();
    let mut until = async |wanted: Packet| loop {
        if next_packet().await == wanted {
            break;
        }
    };
    until(picture(320, 180, true)).await;
    let enter =
        [ScreenInput::Key { code: "Enter".into(), down: true }, ScreenInput::Key { code: "Enter".into(), down: false }];
    for typed in [ScreenInput::Text { text: "wrong".into() }, enter[0].clone(), enter[1].clone()] {
        write_frame(&mut send, &typed).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(folder.join("locked").exists(), "a wrong password typed on the lock screen leaves it locked");
    for typed in [ScreenInput::Text { text: "right".into() }, enter[0].clone(), enter[1].clone()] {
        write_frame(&mut send, &typed).await.unwrap();
    }
    until(picture(320, 180, false)).await;

    std::fs::write(folder.join("empty"), "").unwrap();
    until(Packet::Update(ScreenUpdate::Empty { empty: true })).await;
    std::fs::remove_file(folder.join("empty")).unwrap();
    until(Packet::Update(ScreenUpdate::Empty { empty: false })).await;

    // What the client copies is copied on the server, and what is copied there comes back, but not
    // the client's own.
    let ours = "copied on the client";
    write_frame(&mut send, &ScreenInput::Clipboard { text: ours.into() }).await.unwrap();
    let copied = || std::fs::read_to_string(folder.join("clipboard")).is_ok_and(|copied| copied == ours);
    assert!(eventually(copied).await, "the client's copy isn't on the server");
    std::fs::write(folder.join("clipboard"), "copied on the server").unwrap();
    loop {
        match next_packet().await {
            Packet::Update(ScreenUpdate::Clipboard { text }) if text == ours => {
                panic!("the client's own copy came back")
            }
            Packet::Update(ScreenUpdate::Clipboard { text }) => break assert_eq!(text, "copied on the server"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_question_codex_asks_is_answered_by_the_user() {
    a_question_the_agent_asks_is_answered_by_the_user(Agent::Codex).await;
}

#[tokio::test]
async fn a_question_opencode_asks_is_answered_by_the_user() {
    a_question_the_agent_asks_is_answered_by_the_user(Agent::OpenCode).await;
}

async fn a_question_the_agent_asks_is_answered_by_the_user(agent: Agent) {
    let harness = Harness::start(fixture(agent), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Which color should the button be? Ask me.").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let asked = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(asked.tool_name, "AskUserQuestion");
    assert_eq!(thread_where(&mut list, |thread| thread.needs_approval).await.asking, Some(Ask::Question));
    let answers = HashMap::from([("Which color should the button be?".to_string(), "Blue".to_string())]);
    let answer = Request::Answer { thread_id: thread_id.clone(), approval_id: asked.id, allow: true, answers };
    assert_eq!(connection.request(&answer).await.unwrap(), Message::Ok);

    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.texts(), vec!["The button will be blue."]);
    // The question keeps its answer in the transcript, Codex's too, which has no item of its own for it.
    let questions: Vec<serde_json::Value> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Tool { call } if call.name == "AskUserQuestion" => serde_json::from_str(&call.input).ok(),
            _ => None,
        })
        .collect();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0]["answers"], json!({"Which color should the button be?": "Blue"}));
    let user = Actor::device(harness.app_key.public());
    let actors: Vec<&Actor> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::User { by, .. } => Some(by),
            ItemKind::Tool { call } if call.name == "AskUserQuestion" => Some(&call.decided_by),
            _ => None,
        })
        .collect();
    assert_eq!(actors, [&user, &user], "the user sent the message and answered the question");
}

#[tokio::test]
async fn an_approved_plan_is_carried_out_with_the_threads_access() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::AcceptEdits, ..new_thread };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, Some(new_thread), "Plan the hello function").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let plan = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(plan.tool_name, "ExitPlanMode");
    let waiting = thread_where(&mut list, |thread| thread.needs_approval).await;
    assert_eq!(waiting.asking, Some(Ask::Plan));
    let approve =
        Request::Answer { thread_id: thread_id.clone(), approval_id: plan.id, allow: true, answers: HashMap::new() };
    assert_eq!(connection.request(&approve).await.unwrap(), Message::Ok);

    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.texts(), vec!["`hello()` is in place. I worked in acceptEdits mode."]);
    thread_where(&mut list, |thread| !thread.running).await;
}

#[tokio::test]
async fn a_plan_codex_presents_is_carried_out_in_a_turn_of_its_own_or_left() {
    let harness = Harness::start(fixture(Agent::Codex), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::AcceptEdits, ..new_thread };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let answer = |thread_id: &str, approval_id, allow| {
        let request = Request::Answer { thread_id: thread_id.to_string(), approval_id, allow, answers: HashMap::new() };
        let connection = &connection;
        async move { connection.request(&request).await.unwrap() }
    };

    let left = send(&connection, None, Some(new_thread.clone()), "Plan the hello function").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &left, 0).await;
    let plan = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(plan.tool_name, "ExitPlanMode");
    assert_eq!(transcript.turn_ends().len(), 1, "Codex presents its plan when the turn has ended");
    assert_eq!(answer(&left, plan.id, false).await, Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    thread_where(&mut list, |thread| thread.id == left && !thread.running).await;
    assert_eq!(transcript.turn_ends().len(), 1);
    assert!(transcript.errors().is_empty());

    let carried_out = send(&connection, None, Some(new_thread), "Plan the hello function").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &carried_out, 0).await;
    let plan = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(answer(&carried_out, plan.id, true).await, Message::Ok);
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(transcript.texts(), vec!["`hello()` is in place. I worked in default mode."]);
    assert_eq!(transcript.user_texts(), vec!["Plan the hello function"]);
    thread_where(&mut list, |thread| thread.id == carried_out && !thread.running).await;
    assert_eq!(harness.recorded_turns().len(), 2, "the process that planned carries the plan out");
}

#[tokio::test]
async fn settings_changed_while_the_agent_is_there_reach_its_process() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Watch the deploy").await;
    thread_where(&mut list, |thread| thread.monitoring).await;

    let model = ThreadChange { model: Some("sonnet".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, model).await, Message::Ok);
    let effort = ThreadChange { effort: Some("high".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, effort).await, Message::Ok);
    let ultracode = ThreadChange { effort: Some("ultracode".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, ultracode).await, Message::Ok);
    let access = ThreadChange { access: Some(AgentAccess::Full), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, access).await, Message::Ok);
    thread_where(&mut list, |thread| !thread.monitoring && !thread.running).await;

    assert_eq!(
        harness.recorded_changes(),
        vec![
            serde_json::json!({"subtype": "set_model", "model": "sonnet"}),
            serde_json::json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "high", "ultracode": false}}),
            serde_json::json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "xhigh", "ultracode": true}}),
            serde_json::json!({"subtype": "set_permission_mode", "mode": "bypassPermissions"}),
        ]
    );
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn stopping_a_turn_ends_it_and_says_so() {
    let harness = Harness::start("fixtures/edit-and-run.jsonl", "0.2").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Use an f-string in greet.py").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    transcript.apply(next(&mut follow).await);
    assert!(transcript.running);
    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    transcript.follow_until_idle(&mut follow).await;

    let summary = transcript.turn_ends().pop().expect("a stopped turn still ends with a summary");
    assert!(summary.stopped && !summary.is_error);
    assert!(transcript.errors().is_empty());
    assert!(transcript.tools().iter().all(|(_, status)| *status != ToolStatus::Running));
}

#[tokio::test]
async fn the_activity_says_which_client_started_each_turn_and_what_it_used() {
    let harness = Harness::start("fixtures/edit-and-run.jsonl", "0").await;
    let connection = harness.connect().await;
    let client = ClientInfo {
        kind: ClientKind::Ios,
        system: "ipados".into(),
        form: ClientForm::Tablet,
        version: "0.1.9".into(),
    };
    connection.request(&Request::Hello { client: client.clone() }).await.unwrap();
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Use an f-string in greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    let archive = ThreadChange { archived: Some(true), ..ThreadChange::default() };
    update(&connection, &thread_id, archive).await;
    let started_at = motile_protocol::now() - 600.0;
    let stretch = EngagedRecord {
        device: "another device".into(),
        project_id: String::new(),
        started_at,
        ended_at: started_at + 90.0,
    };
    let stretches = vec![stretch.clone(), stretch];
    connection.request(&Request::Engaged { stretches }).await.unwrap();

    let request = Request::ActivityReport {
        since: 0.0,
        until: f64::MAX,
        bucket_secs: 86400,
        utc_offset_secs: 0,
        removed: Vec::new(),
    };
    let Message::ActivityReport { report, .. } = connection.request(&request).await.unwrap() else {
        panic!("no activity came")
    };
    let device = harness.app_key.public();
    let [turn] = &report.turns[..] else { panic!("one turn: {:?}", report.turns) };
    assert_eq!(
        (turn.device.as_deref(), turn.starter, turn.outcome),
        (Some(device.as_str()), TurnStarter::User, TurnOutcome::Done)
    );
    assert!(turn.tools >= 2, "its edit and its command are counted: {turn:?}");
    let features: Vec<_> =
        report.actions.iter().map(|bucket| (bucket.feature.as_str(), bucket.variant.as_str())).collect();
    assert!(features.contains(&("message", "new")) && features.contains(&("thread.new", "local")), "{features:?}");
    assert!(features.contains(&("thread.archive", "")), "{features:?}");
    let message = report.actions.iter().find(|bucket| bucket.feature == "message").unwrap();
    assert_eq!(
        (message.device.as_deref(), message.direct + message.relay, message.timed),
        (Some(device.as_str()), 1, 1)
    );
    assert_eq!(
        report.clients.iter().map(|record| (&record.device, &record.client)).collect::<Vec<_>>(),
        [(&device, &client)]
    );
    let hour: u32 = report.hours.iter().map(|hour| hour.messages).sum();
    assert_eq!(hour, 1);
    let [engaged] = &report.engaged[..] else { panic!("one device's time: {:?}", report.engaged) };
    let [[start, end]] = engaged.spans[..] else { panic!("one stretch: {:?}", engaged.spans) };
    assert_eq!((engaged.device.as_str(), end - start), (device.as_str(), 90));
}

/// Where the user's messages and the turns' ends are in the transcript, in order.
fn messages_and_turn_ends(transcript: &Transcript) -> Vec<&str> {
    let marks = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::User { text, .. } => Some(text.as_str()),
        ItemKind::TurnEnd { .. } => Some("(turn end)"),
        _ => None,
    });
    marks.collect()
}

#[tokio::test]
async fn a_thread_the_usage_limit_stopped_continues_once_the_limit_resets() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Hit the limit").await;

    let limited = thread_where(&mut list, |thread| thread.interruption.is_some()).await;
    assert!(
        matches!(limited.interruption, Some(Interruption::Limit { resets_at: Some(_), continues: true })),
        "{:?}",
        limited.interruption
    );
    let continued = thread_where(&mut list, |thread| thread.running && thread.interruption.is_none()).await;
    assert_eq!(continued.id, thread_id);

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.user_texts(), vec!["Hit the limit", CONTINUE_PROMPT]);
    assert_eq!(transcript.senders().last(), Some(&&Actor::Server { reason: ServerReason::Limit }));
    let errors = transcript.errors();
    assert!(matches!(&errors[..], [limit] if limit.starts_with("You've hit your limit")), "{errors:?}");
}

#[tokio::test]
async fn an_error_from_a_sign_in_that_stopped_working_names_the_account_to_sign_in_again() {
    for agent in [Agent::Claude, Agent::Codex, Agent::OpenCode] {
        let harness = Harness::start(fixture(agent), "0").await;
        let connection = harness.connect().await;
        let new_thread = harness.new_thread(&connection, agent).await;
        let mut list = connection.follow(&Request::Subscribe).await.unwrap();
        let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
        let account = server.agent_accounts.iter().find(|account| account.agent == agent && !account.gateway).unwrap();
        let thread_id = send(&connection, None, new_thread, "Lose the sign-in").await;
        thread_where(&mut list, |thread| thread.id == thread_id && !thread.running).await;

        let transcript = finished_transcript(&connection, &thread_id).await;
        let errors = transcript.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Error { sign_in, .. } => Some(sign_in.as_deref()),
            _ => None,
        });
        assert_eq!(errors.collect::<Vec<_>>(), [Some(account.id.as_str())], "{agent:?}");
        assert_eq!(transcript.items.last().map(|item| matches!(item.kind, ItemKind::TurnEnd { .. })), Some(true));
    }
}

/// The accounts the server says have to be signed in again.
async fn to_sign_in_again(connection: &Connection) -> Vec<String> {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    server.agent_accounts.into_iter().filter(|account| account.sign_in_again).map(|account| account.id).collect()
}

#[tokio::test]
async fn an_account_has_to_be_signed_in_again_until_a_turn_on_it_works() {
    for agent in [Agent::Claude, Agent::Codex] {
        let harness = Harness::start(fixture(agent), "0").await;
        let connection = harness.connect().await;
        let new_thread = harness.new_thread(&connection, agent).await;
        let mut list = connection.follow(&Request::Subscribe).await.unwrap();
        let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
        let account = server.agent_accounts.iter().find(|account| account.agent == agent && !account.gateway).unwrap();
        assert!(to_sign_in_again(&connection).await.is_empty());

        let thread_id = send(&connection, None, new_thread, "Lose the sign-in").await;
        finished_transcript(&connection, &thread_id).await;
        assert_eq!(to_sign_in_again(&connection).await, [account.id.as_str()], "{agent:?}");

        // The usual account's stand-in works again at once, as one signed in to in a terminal does.
        send(&connection, Some(thread_id.clone()), None, "Edit the file").await;
        finished_transcript(&connection, &thread_id).await;
        assert!(to_sign_in_again(&connection).await.is_empty(), "{agent:?}");
    }
}

#[tokio::test]
async fn an_exhausted_workflow_stops_retrying_without_stopping_a_healthy_sibling() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_RESET", "600")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Workflow hits the limit").await;
    thread_where(&mut list, |thread| thread.id == thread_id && thread.interruption.is_some() && thread.agents == 0)
        .await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let agents: Vec<_> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Tool { call } => call.agent.as_ref(),
            _ => None,
        })
        .collect();
    let healthy = agents.iter().find(|agent| agent.workflow.is_none()).unwrap();
    assert_eq!(healthy.status, ToolStatus::Succeeded);
    assert_eq!(healthy.result.as_deref(), Some("The healthy agent finished its work."));
    let workflow = agents.iter().find(|agent| agent.workflow.is_some()).unwrap();
    assert_eq!(workflow.status, ToolStatus::Failed);
    assert!(workflow.limited);
    assert_eq!(workflow.workflow.as_ref().unwrap().agents.len(), 1, "the workflow stops before retrying");
    assert_eq!(transcript.user_texts(), ["Workflow hits the limit"]);
}

#[tokio::test]
async fn a_thread_whose_agents_the_usage_limit_stopped_after_its_turn_rests_and_continues() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Agents hit the limit").await;

    let limited = thread_where(&mut list, |thread| !thread.running && thread.interruption.is_some()).await;
    assert_eq!(limited.agents, 2, "the turn ends while its agents work");
    thread_where(&mut list, |thread| !thread.running && thread.agents == 0).await;
    thread_where(&mut list, |thread| thread.running && thread.interruption.is_none()).await;

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.user_texts(), vec!["Agents hit the limit", CONTINUE_PROMPT]);
    let stopped = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Tool { call } => call.agent.as_ref().map(|agent| agent.status),
        _ => None,
    });
    assert_eq!(stopped.collect::<Vec<_>>(), [ToolStatus::Failed, ToolStatus::Failed]);
    assert_eq!(harness.recorded_turns().len(), 1, "the resting process takes the prompt that continues");
}

#[tokio::test]
async fn a_thread_stopped_while_its_agents_work_past_its_usage_limit_stays_stopped_once_the_limit_resets() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_STEP", "3")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Agents hit the limit").await;

    let limited = thread_where(&mut list, |thread| thread.interruption.is_some() && thread.agents == 2).await;
    assert_eq!(limited.id, thread_id);
    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    thread_where(&mut list, |thread| !thread.running && thread.interruption.is_none()).await;

    tokio::time::sleep(Duration::from_millis(3000)).await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.user_texts(), vec!["Agents hit the limit"], "the limit has reset, and it stays stopped");
}

#[tokio::test]
async fn a_limit_reset_refills_the_account_and_ends_its_threads_wait() {
    let variables = [("FAKE_AGENT_RESETS_FILE", "resets.txt"), ("FAKE_AGENT_RESET", "600")];
    let harness = Harness::start_with(fixture(Agent::Codex), "0", &variables).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let limited = |continues: bool| {
        let (harness, connection) = (&harness, &connection);
        async move {
            let new_thread = harness.new_thread(connection, Agent::Codex).await.unwrap();
            let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
            let thread_id = send(connection, None, Some(new_thread), "Hit the limit").await;
            finished_transcript(connection, &thread_id).await;
            let change = ThreadChange { continues: Some(continues), ..ThreadChange::default() };
            assert_eq!(update(connection, &thread_id, change).await, Message::Ok);
            thread_id
        }
    };
    let manual = limited(false).await;
    let continuing = limited(true).await;

    let reset = Request::UseLimitReset { account_id: "codex".into(), reset: "credit-1".into() };
    let Message::Limits { agents, .. } = connection.request(&reset).await.unwrap() else {
        panic!("the limits, read again")
    };
    let codex = agents.iter().find(|limits| limits.agent == Agent::Codex).unwrap();
    assert!(codex.resets.is_empty(), "{:?}", codex.resets);
    assert!(codex.windows.iter().all(|window| window.used_percent == 0.0));
    thread_where(&mut list, |thread| thread.id == manual && thread.interruption.is_none()).await;
    thread_where(&mut list, |thread| thread.id == continuing && thread.running).await;
    let transcript = finished_transcript(&connection, &continuing).await;
    assert_eq!(transcript.user_texts(), vec!["Hit the limit", CONTINUE_PROMPT], "it was to continue at the reset");
    let transcript = finished_transcript(&connection, &manual).await;
    assert_eq!(transcript.user_texts(), vec!["Hit the limit"], "the reset only ends its wait");

    let again = connection.request(&reset).await.unwrap();
    assert!(
        matches!(&again, Message::Error { message } if message == "This account has no reset left to use."),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_thread_stops_waiting_once_its_account_reads_room_again_before_the_reset() {
    let harness = Harness::start_with(fixture(Agent::Codex), "0", &[("FAKE_AGENT_RESET", "600")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, Some(new_thread), "Hit the limit").await;
    thread_where(&mut list, |thread| thread.interruption.is_some()).await;
    let change = ThreadChange { continues: Some(false), ..ThreadChange::default() };
    assert_eq!(update(&connection, &thread_id, change).await, Message::Ok);

    let cleared = |thread: &Thread| thread.id == thread_id && thread.interruption.is_none();
    let early = tokio::time::timeout(Duration::from_millis(1500), thread_where(&mut list, cleared)).await;
    assert!(early.is_err(), "its limits still read used up");
    // A reset used elsewhere, as on ChatGPT's page.
    std::fs::remove_file(harness.dir.path().join("limited-codex")).unwrap();
    thread_where(&mut list, cleared).await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.user_texts(), vec!["Hit the limit"], "it was to wait, so it doesn't continue");
}

#[tokio::test]
async fn a_thread_at_its_accounts_limit_goes_on_with_another_account_that_has_room_when_asked_to() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_RESET", "600")]).await;
    let connection = harness.connect().await;
    let switches = Request::SetAccountSwitching { new_threads: None, at_limits: Some(true) };
    assert_eq!(connection.request(&switches).await.unwrap(), Message::Ok);
    let work_limit = harness.dir.path().join("limited-work").to_string_lossy().into_owned();
    let work = AgentAccount {
        id: String::new(),
        agent: Agent::Claude,
        name: "Work".into(),
        folder: "~/.claude-work".into(),
        shares_sessions: false,
        variables: vec![Variable { name: "FAKE_AGENT_LIMIT_FILE".into(), value: work_limit, sensitive: false }],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    };
    assert_eq!(connection.request(&Request::SaveAgentAccount { account: work }).await.unwrap(), Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let work_id = server.agent_accounts.iter().find(|account| account.name == "Work").unwrap().id.clone();
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Hit the limit").await;

    let limited = thread_where(&mut list, |thread| thread.id == thread_id && thread.interruption.is_some()).await;
    assert_eq!(limited.agent_account, "claude");
    thread_where(&mut list, |thread| thread.id == thread_id && thread.running && thread.agent_account == work_id).await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let switched = Actor::Server { reason: ServerReason::SwitchedAccounts };
    assert_eq!(transcript.user_texts(), vec!["Hit the limit", CONTINUE_PROMPT]);
    assert_eq!(transcript.senders().last(), Some(&&switched));
    let handoff = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Handoff { from, to, by } => Some((from.account.as_deref(), to.account.as_deref(), by.clone())),
        _ => None,
    });
    assert_eq!(handoff, Some((Some("Default"), Some("Work"), switched)));
}

#[tokio::test]
async fn a_thread_the_usage_limit_stopped_stops_waiting_at_the_reset_when_it_is_not_to_continue() {
    let harness = Harness::start(fixture(Agent::Codex), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, Some(new_thread), "Hit the limit").await;

    thread_where(&mut list, |thread| thread.interruption.is_some()).await;
    let change = ThreadChange { continues: Some(false), ..ThreadChange::default() };
    assert_eq!(update(&connection, &thread_id, change).await, Message::Ok);
    thread_where(&mut list, |thread| {
        !thread.running && matches!(thread.interruption, Some(Interruption::Limit { continues: false, .. }))
    })
    .await;

    thread_where(&mut list, |thread| thread.id == thread_id && thread.interruption.is_none()).await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.user_texts(), vec!["Hit the limit"], "the limit has reset, and the thread didn't continue");
    assert_eq!(transcript.errors(), vec!["You've hit your usage limit."]);
}

#[tokio::test]
async fn a_turn_a_restart_cuts_off_says_so_and_continues_once_the_server_is_back() {
    let mut harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    first_approval(&mut transcript, &mut open(&connection, &thread_id, 0).await).await;

    harness.restart().await;
    let connection = harness.connect().await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while !transcript.user_texts().contains(&CONTINUE_PROMPT) {
        transcript.apply(next(&mut follow).await);
    }
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(transcript.errors(), vec!["Your server restarted before the agent finished."]);
    assert_eq!(transcript.senders().last(), Some(&&Actor::Server { reason: ServerReason::Restart }));
    assert_eq!(transcript.tools()[0], ("Edit", ToolStatus::Failed), "the call the restart cut off failed");
    assert_eq!(messages_and_turn_ends(&transcript), vec!["Run greet.py", "(turn end)", CONTINUE_PROMPT, "(turn end)"]);
}

#[tokio::test]
async fn a_turn_a_restart_cuts_off_continues_after_another_restart_comes_first() {
    let mut harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    first_approval(&mut transcript, &mut open(&connection, &thread_id, 0).await).await;

    harness.restart_before_continuing().await;
    harness.restart().await;
    let connection = harness.connect().await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while !transcript.user_texts().contains(&CONTINUE_PROMPT) {
        transcript.apply(next(&mut follow).await);
    }
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(transcript.errors(), vec!["Your server restarted before the agent finished."]);
    assert_eq!(messages_and_turn_ends(&transcript), vec!["Run greet.py", "(turn end)", CONTINUE_PROMPT, "(turn end)"]);
}

#[tokio::test]
async fn every_client_hears_where_the_update_of_the_server_is() {
    // Nothing listens there, so the download fails at once and the test's program stays as it is.
    unsafe { std::env::set_var("MOTILE_DOWNLOAD_URL", "http://127.0.0.1:9") };
    motile_server::update::set_relaunches(true);
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert_eq!(server.update, None);

    let other = harness.connect().await;
    let reply = other.request(&Request::UpdateServer { when: Some(RestartWhen::Idle) }).await.unwrap();
    assert!(matches!(reply, Message::Error { .. }), "the download failed: {reply:?}");

    let Message::Server { server } = next(&mut list).await else { panic!("the list says the update began") };
    assert_eq!(server.update, Some(ServerUpdate::Installing { percent: None }));
    let Message::Server { server } = next(&mut list).await else { panic!("the list says the update ended") };
    assert_eq!(server.update, None);
}

#[tokio::test]
async fn a_message_sent_while_claude_works_starts_the_next_turn_when_this_one_ends() {
    a_message_sent_while_a_turn_runs_starts_the_next_turn_when_it_ends(Agent::Claude).await;
}

#[tokio::test]
async fn a_message_sent_while_codex_works_starts_the_next_turn_when_this_one_ends() {
    a_message_sent_while_a_turn_runs_starts_the_next_turn_when_it_ends(Agent::Codex).await;
}

async fn a_message_sent_while_a_turn_runs_starts_the_next_turn_when_it_ends(agent: Agent) {
    let harness = Harness::start(fixture(agent), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Run greet.py").await;
    send(&connection, Some(thread_id.clone()), None, "Use single quotes").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    transcript.apply(next(&mut follow).await);
    let waiting: Vec<&str> = transcript.queued.iter().map(|queued| queued.text.as_str()).collect();
    assert_eq!(waiting, vec!["Use single quotes"], "the message waits outside the transcript");
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }

    assert!(transcript.queued.is_empty());
    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Run greet.py", "(turn end)", "Use single quotes", "(turn end)"]
    );
    assert!(
        !transcript.texts().iter().any(|text| text.contains("You also said")),
        "the turn it waited for never took it"
    );
    assert_eq!(harness.recorded_turns().len(), 1, "the process that worked takes the message");
}

#[tokio::test]
async fn a_message_sent_now_while_claude_writes_stops_the_reply_and_is_answered_next() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Give me a long reply with a lot of code").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let queued = queue_while_waiting(&connection, &thread_id, "Just say pineapple", &mut transcript, &mut follow).await;

    let send_now = Request::SendQueued { thread_id: thread_id.clone(), message_id: queued.id };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Give me a long reply with a lot of code", "Just say pineapple", "(turn end)"],
        "the stopped reply and its answer are one turn"
    );
    assert!(transcript.texts().last().unwrap().ends_with("You also said: Just say pineapple"));
    assert!(transcript.errors().is_empty());
    assert!(transcript.queued.is_empty());
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn a_message_sent_now_that_the_next_one_cuts_off_before_its_answer_lets_the_thread_rest() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Give me a long reply with a lot of code").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;

    steer(&connection, &thread_id, "Wait for more").await;
    steer(&connection, &thread_id, "Just say pineapple").await;
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Give me a long reply with a lot of code", "Wait for more", "Just say pineapple", "(turn end)"]
    );
    assert!(transcript.texts().last().unwrap().ends_with("You also said: Just say pineapple"));
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn a_message_codex_refuses_as_its_turn_ends_starts_the_next_turn() {
    let harness = Harness::start_with(fixture(Agent::Codex), "0", &[("FAKE_AGENT_CHILD_STEP", "0.05")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Look over greet.py until I write").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.tools().is_empty() {
        transcript.apply(next(&mut follow).await);
    }

    steer(&connection, &thread_id, "Too late: look over the tests too").await;
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Look over greet.py until I write", "Too late: look over the tests too", "(turn end)", "(turn end)"]
    );
    assert_eq!(transcript.texts().len(), 2, "both messages were answered");
    assert_eq!(harness.recorded_turns().len(), 1, "the process that worked takes the message");
}

#[tokio::test]
async fn a_command_that_runs_is_followed_as_it_prints_until_it_ends() {
    let harness = Harness::start_with(fixture(Agent::Codex), "0", &[("FAKE_AGENT_PRINTS", "12")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Watch the tests").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let item_id = loop {
        let call = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::Tool { .. }));
        if let Some(call) = call {
            break call.id.clone();
        }
        transcript.apply(next(&mut follow).await);
    };

    let watch = Request::WatchToolCall { thread_id: thread_id.clone(), item_id: item_id.clone() };
    let mut watched = connection.follow(&watch).await.unwrap();
    let call_of = |message: Message| match message {
        Message::Item { item: Item { kind: ItemKind::Tool { call }, .. } } => call,
        other => panic!("not the tool call: {other:?}"),
    };
    let call = call_of(next(&mut watched).await);
    assert_eq!(call.status, ToolStatus::Running);
    let mut printed = call.output.unwrap_or_default();
    let mut pieces = 0;
    let ended = loop {
        match next(&mut watched).await {
            Message::ToolOutput { id, text } => {
                assert_eq!(id, item_id);
                printed.push_str(&text);
                pieces += 1;
            }
            message => break call_of(message),
        }
    };
    assert!(pieces > 1, "it came in {pieces} pieces");
    assert_eq!((ended.status, ended.exit_code), (ToolStatus::Failed, Some(101)));
    let output = ended.output.unwrap();
    assert!(output.starts_with(&printed) && printed.contains("case_000"), "{printed}");
    assert!(watched.next().await.unwrap().is_none(), "nothing comes after its end");
}

/// A thread of Antigravity's that looks over greet.py until it is written to.
async fn antigravity_that_works(harness: &Harness, connection: &Connection) -> (String, Transcript, Follow) {
    antigravity_working_on(harness, connection, "Look over greet.py until I write").await
}

/// A thread of Antigravity's that has run the command its prompt starts with.
async fn antigravity_working_on(
    harness: &Harness,
    connection: &Connection,
    prompt: &str,
) -> (String, Transcript, Follow) {
    let new_thread = harness.new_thread(connection, Agent::Antigravity).await;
    let thread_id = send(connection, None, new_thread, prompt).await;
    let mut transcript = Transcript::default();
    let mut follow = open(connection, &thread_id, 0).await;
    while !transcript.tools().contains(&("Bash", ToolStatus::Succeeded)) {
        transcript.apply(next(&mut follow).await);
    }
    (thread_id, transcript, follow)
}

#[tokio::test]
async fn messages_sent_now_join_the_turn_antigravity_works_on() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.05").await;
    let connection = harness.connect().await;
    let (thread_id, mut transcript, mut follow) = antigravity_that_works(&harness, &connection).await;

    steer(&connection, &thread_id, "Say pineapple").await;
    steer(&connection, &thread_id, "Say mango").await;
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Look over greet.py until I write", "Say pineapple", "Say mango", "(turn end)"],
        "only the last one's answer ends the turn"
    );
    assert_eq!(
        transcript.texts().concat(),
        "I looked over greet.py.You also said: Say pineappleYou also said: Say mango"
    );
    assert!(transcript.errors().is_empty() && transcript.queued.is_empty());
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn a_message_sent_now_while_antigravity_replies_is_answered_below_the_whole_reply() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.05").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
    // A reply shows a paragraph at a time, and goes on for a while after its first.
    let long = format!("Say pineapple\n\n{}", ["mango"; 100].join(" "));
    let thread_id = send(&connection, None, new_thread, &long).await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.texts().is_empty() {
        transcript.apply(next(&mut follow).await);
    }

    steer(&connection, &thread_id, "Say papaya").await;
    transcript.follow_until_idle(&mut follow).await;

    let said: Vec<&str> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::User { text, .. } | ItemKind::Assistant { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let reply = format!("Antigravity here. You said: {long}");
    assert_eq!(said, [long.as_str(), &reply, "Say papaya", "You also said: Say papaya"]);
    assert_eq!(transcript.turn_ends().len(), 1);
}

#[tokio::test]
async fn a_turn_antigravity_finishes_without_answering_ends_and_the_next_message_is_answered() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let prompt = "Look over greet.py until I write, and never answer";
    let (thread_id, mut transcript, mut follow) = antigravity_working_on(&harness, &connection, prompt).await;

    steer(&connection, &thread_id, "Say pineapple").await;
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(messages_and_turn_ends(&transcript), [prompt, "Say pineapple", "(turn end)"]);
    let ended = transcript.turn_ends()[0];
    assert!(!ended.is_error && !ended.stopped);

    send(&connection, Some(thread_id), None, "And now?").await;
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(
        transcript.texts(),
        ["I looked over greet.py.", "You also said: Say pineapple", "Antigravity here. You said: And now?"],
        "what it read isn't given to it again"
    );
    assert!(transcript.errors().is_empty());
}

#[tokio::test]
async fn a_message_antigravity_refuses_is_answered_once_it_can_be() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let (thread_id, mut transcript, mut follow) = antigravity_that_works(&harness, &connection).await;

    steer(&connection, &thread_id, "Too late: look at the tests too").await;
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Look over greet.py until I write", "Too late: look at the tests too", "(turn end)"]
    );
    assert_eq!(
        transcript.texts(),
        ["I looked over greet.py.", "Antigravity here. You said: Too late: look at the tests too"]
    );
    assert!(transcript.errors().is_empty());
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn a_message_sent_now_before_antigravity_says_anything_joins_the_turn_once_it_does() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.05").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
    let prompt = "After a while, look over greet.py until I write";
    let thread_id = send(&connection, None, new_thread, prompt).await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;

    send(&connection, Some(thread_id.clone()), None, "Say papaya").await;
    steer(&connection, &thread_id, "Say pineapple").await;
    steer(&connection, &thread_id, "Say mango").await;
    while transcript.queued.len() < 3 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(transcript.queued.iter().map(|queued| queued.steers).collect::<Vec<_>>(), [false, true, true]);
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }

    assert_eq!(
        messages_and_turn_ends(&transcript),
        [prompt, "Say pineapple", "Say mango", "(turn end)", "Say papaya", "(turn end)"],
        "what was queued still waits for the turn to end"
    );
    assert!(transcript.errors().is_empty());
}

#[tokio::test]
async fn a_queued_message_sent_before_antigravity_says_anything_joins_the_turn_once_it_does() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.05").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
    let prompt = "After a while, look over greet.py until I write";
    let thread_id = send(&connection, None, new_thread, prompt).await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;

    let queued = queue_while_waiting(&connection, &thread_id, "Say pineapple", &mut transcript, &mut follow).await;
    let send_now = Request::SendQueued { thread_id, message_id: queued.id };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), [prompt, "Say pineapple", "(turn end)"]);
}

#[tokio::test]
async fn a_message_sent_now_while_antigravity_waits_for_an_answer_joins_its_turn_once_answered() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.05").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;

    steer(&connection, &thread_id, "Say pineapple").await;
    while transcript.queued.is_empty() {
        transcript.apply(next(&mut follow).await);
    }
    let message_id = transcript.queued[0].id.clone();
    let send_now = Request::SendQueued { thread_id: thread_id.clone(), message_id };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);

    let allow = Request::Answer { thread_id, approval_id: approval.id, allow: true, answers: HashMap::new() };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), ["Run greet.py", "Say pineapple", "(turn end)"]);
    assert!(transcript.errors().is_empty() && transcript.queued.is_empty());
}

#[tokio::test]
async fn stopping_antigravity_ends_a_turn_a_message_joined() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.3").await;
    let connection = harness.connect().await;
    let (thread_id, mut transcript, mut follow) = antigravity_that_works(&harness, &connection).await;

    steer(&connection, &thread_id, "Say pineapple").await;
    assert_eq!(connection.request(&Request::Stop { thread_id }).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Look over greet.py until I write", "Say pineapple", "(turn end)"]
    );
    assert!(transcript.turn_ends()[0].stopped);
    assert_eq!(harness.recorded_turns().len(), 1);
}

#[tokio::test]
async fn stopping_antigravity_once_it_answers_the_message_that_joined_ends_the_turn() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0.3").await;
    let connection = harness.connect().await;
    let (thread_id, mut transcript, mut follow) = antigravity_that_works(&harness, &connection).await;

    // A reply shows a paragraph at a time, and goes on for a while after its first.
    let long = format!("Say pineapple\n\n{}", ["mango"; 100].join(" "));
    steer(&connection, &thread_id, &long).await;
    while !transcript.texts().concat().contains("You also said") {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(connection.request(&Request::Stop { thread_id }).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), vec!["Look over greet.py until I write", &long, "(turn end)"]);
    assert!(transcript.turn_ends()[0].stopped);
}

/// Stops Antigravity after it was `sent` messages, none of which it says anything about until then.
async fn ends_once_as_it_answers_the_stop(sent: &[&str]) {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let connection = harness.connect().await;
    let prompt = "Look over greet.py until I stop you";
    let (thread_id, mut transcript, mut follow) = antigravity_working_on(&harness, &connection, prompt).await;

    for message in sent {
        steer(&connection, &thread_id, message).await;
    }
    let stop = Request::Stop { thread_id: thread_id.clone() };
    assert_eq!(connection.request(&stop).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), [&[prompt], sent, &["(turn end)"]].concat());
    assert!(transcript.turn_ends()[0].stopped);
    assert!(transcript.texts().is_empty(), "nothing is answered after the stop");
    assert!(transcript.errors().is_empty());

    send(&connection, Some(thread_id), None, "And now?").await;
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(transcript.texts().concat(), "Antigravity here. You said: And now?");
}

#[tokio::test]
async fn a_turn_of_antigravitys_that_ends_as_it_is_stopped_ends_once() {
    ends_once_as_it_answers_the_stop(&[]).await;
}

#[tokio::test]
async fn a_turn_of_antigravitys_stopped_before_it_answers_the_message_that_joined_ends_once() {
    ends_once_as_it_answers_the_stop(&["Say pineapple"]).await;
}

#[tokio::test]
async fn a_turn_of_antigravitys_stopped_after_several_messages_joined_ends_once() {
    ends_once_as_it_answers_the_stop(&["Say pineapple", "Say mango"]).await;
}

#[tokio::test]
async fn a_message_antigravity_refused_isnt_given_to_it_again_once_it_is_stopped() {
    ends_once_as_it_answers_the_stop(&["Too late: say mango"]).await;
}

/// Sends a message to the turn that runs, which takes it at once.
async fn steer(connection: &Connection, thread_id: &str, text: &str) {
    let request = Request::Send {
        thread_id: Some(thread_id.to_string()),
        new_thread: None,
        text: text.to_string(),
        attachments: Vec::new(),
        now: true,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    assert_eq!(connection.request(&request).await.unwrap(), Message::Sent { thread_id: thread_id.to_string() });
}

/// Sends a message to a thread whose turn waits for an approval, and follows the thread until
/// the message is queued.
async fn queue_while_waiting(
    connection: &Connection,
    thread_id: &str,
    text: &str,
    transcript: &mut Transcript,
    follow: &mut Follow,
) -> Queued {
    send(connection, Some(thread_id.to_string()), None, text).await;
    loop {
        if let Some(queued) = transcript.queued.iter().find(|queued| queued.text == text) {
            return queued.clone();
        }
        transcript.apply(next(follow).await);
    }
}

#[tokio::test]
async fn a_queued_message_survives_a_restart_and_waits_to_be_sent() {
    let mut harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let set = Request::SetContinueSettings { after_limits: None, after_restarts: Some(false) };
    assert_eq!(connection.request(&set).await.unwrap(), Message::Ok);
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    first_approval(&mut transcript, &mut follow).await;
    let queued = queue_while_waiting(&connection, &thread_id, "Use single quotes", &mut transcript, &mut follow).await;

    harness.restart().await;
    let mut reopened = Transcript::default();
    reopened.apply(next(&mut open(&harness.connect().await, &thread_id, 0).await).await);
    assert_eq!(reopened.queued, vec![Queued { held: true, ..queued }]);
}

#[tokio::test]
async fn a_message_queued_for_claude_is_sent_now_or_taken_back() {
    a_queued_message_is_sent_now_or_taken_back(Agent::Claude).await;
}

#[tokio::test]
async fn a_message_queued_for_codex_is_sent_now_or_taken_back() {
    a_queued_message_is_sent_now_or_taken_back(Agent::Codex).await;
}

async fn a_queued_message_is_sent_now_or_taken_back(agent: Agent) {
    let harness = Harness::start(fixture(agent), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let edit = first_approval(&mut transcript, &mut follow).await;

    let dropped = queue_while_waiting(&connection, &thread_id, "Never mind", &mut transcript, &mut follow).await;
    let kept = queue_while_waiting(&connection, &thread_id, "Use single quotes", &mut transcript, &mut follow).await;

    let cancel = Request::CancelQueued { thread_id: thread_id.clone(), message_id: dropped.id.clone() };
    assert_eq!(connection.request(&cancel).await.unwrap(), Message::Ok);
    let again = connection.request(&cancel).await.unwrap();
    assert!(matches!(again, Message::Error { message } if message.contains("no longer waiting")));
    let send_now = Request::SendQueued { thread_id: thread_id.clone(), message_id: kept.id.clone() };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    while !transcript.queued.is_empty() || !messages_and_turn_ends(&transcript).contains(&"Use single quotes") {
        transcript.apply(next(&mut follow).await);
    }
    let too_late = Request::CancelQueued { thread_id: thread_id.clone(), message_id: kept.id };
    let refused = connection.request(&too_late).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("no longer waiting")));

    let allow = |approval_id| Request::Answer {
        thread_id: thread_id.clone(),
        approval_id,
        allow: true,
        answers: HashMap::new(),
    };
    assert_eq!(connection.request(&allow(edit.id.clone())).await.unwrap(), Message::Ok);
    while transcript.approvals.first().is_none_or(|approval| approval.id == edit.id) {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(connection.request(&allow(transcript.approvals[0].id.clone())).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), vec!["Run greet.py", "Use single quotes", "(turn end)"]);
    assert!(transcript.texts().last().unwrap().ends_with("You also said: Use single quotes"));
    assert!(transcript.queued.is_empty());
}

#[tokio::test]
async fn stopping_claude_keeps_its_queued_messages_until_they_are_sent() {
    stopping_a_turn_keeps_its_queued_messages_until_they_are_sent(Agent::Claude).await;
}

#[tokio::test]
async fn stopping_codex_keeps_its_queued_messages_until_they_are_sent() {
    stopping_a_turn_keeps_its_queued_messages_until_they_are_sent(Agent::Codex).await;
}

async fn stopping_a_turn_keeps_its_queued_messages_until_they_are_sent(agent: Agent) {
    let harness = Harness::start(fixture(agent), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    first_approval(&mut transcript, &mut follow).await;
    let queued =
        queue_while_waiting(&connection, &thread_id, "What does the note say?", &mut transcript, &mut follow).await;

    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(messages_and_turn_ends(&transcript), vec!["Run greet.py", "(turn end)"]);
    assert!(transcript.queued.len() == 1 && transcript.queued[0].held, "the message stays, and waits to be sent");
    assert_eq!(harness.recorded_turns().len(), 1);

    let send_now = Request::SendQueued { thread_id: thread_id.clone(), message_id: queued.id };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(
        messages_and_turn_ends(&transcript),
        vec!["Run greet.py", "(turn end)", "What does the note say?", "(turn end)"]
    );
    assert!(transcript.queued.is_empty());
    assert_eq!(harness.recorded_turns().len(), 2);
}

#[tokio::test]
async fn a_message_sent_to_claude_as_it_stops_starts_the_next_turn() {
    a_message_sent_as_a_turn_stops_starts_the_next_turn(Agent::Claude).await;
}

#[tokio::test]
async fn a_message_sent_to_codex_as_it_stops_starts_the_next_turn() {
    a_message_sent_as_a_turn_stops_starts_the_next_turn(Agent::Codex).await;
}

async fn a_message_sent_as_a_turn_stops_starts_the_next_turn(agent: Agent) {
    let harness = Harness::start_with(fixture(agent), "0", &[("FAKE_AGENT_CHILD_STEP", "0.3")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, agent).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Look over greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.tools().is_empty() {
        transcript.apply(next(&mut follow).await);
    }
    send(&connection, Some(thread_id.clone()), None, "What does the note say?").await;

    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    steer(&connection, &thread_id, "Say hi.").await;
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(messages_and_turn_ends(&transcript), vec!["Look over greet.py", "(turn end)", "Say hi.", "(turn end)"]);
    let queued: Vec<(&str, bool)> =
        transcript.queued.iter().map(|queued| (queued.text.as_str(), queued.held)).collect();
    assert_eq!(queued, [("What does the note say?", true)], "what waited before the stop stays until it is sent");
    assert_eq!(harness.recorded_turns().len(), 2);
}

#[tokio::test]
async fn a_turn_ends_while_its_background_agent_works_and_the_agent_wakes_once_it_reports() {
    let harness = Harness::start_with("fixtures/read-and-bash.jsonl", "0", &[("FAKE_AGENT_CHILD_STEP", "0.3")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Ask a background agent").await;

    let resting = thread_where(&mut list, |thread| !thread.running && thread.agents == 1).await;
    assert!(!resting.monitoring && resting.turn_ended_at.is_some());
    let done = ThreadChange { archived: Some(true), ..Default::default() };
    let refused = update(&connection, &thread_id, done).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("agents are still working")));

    let woken = thread_where(&mut list, |thread| thread.running).await;
    assert_eq!(woken.agents, 0);
    thread_where(&mut list, |thread| !thread.running).await;

    let transcript = finished_transcript(&connection, &thread_id).await;
    let own: Vec<&str> = transcript
        .items
        .iter()
        .filter(|item| item.parent.is_none())
        .filter_map(|item| match &item.kind {
            ItemKind::Assistant { text } => Some(text.as_str()),
            ItemKind::TurnEnd { .. } => Some("(turn end)"),
            _ => None,
        })
        .collect();
    assert_eq!(
        own,
        [
            "An agent is reading greet.py in the background. I'll tell you what it finds.",
            "(turn end)",
            "The agent finished: `greet.py` defines `greet(name)`, which returns a greeting.",
            "(turn end)",
        ]
    );
    let read = transcript
        .items
        .iter()
        .any(|item| item.parent.is_some() && matches!(&item.kind, ItemKind::Tool { call } if call.name == "Read"));
    assert!(read, "the agent's tool call after the turn ended is kept under its call");
    assert_eq!(harness.recorded_turns().len(), 1, "the same process wakes");
}

#[tokio::test]
async fn an_agent_a_message_starts_again_in_a_new_process_goes_on_under_the_call_that_started_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Leave an agent working").await;
    thread_where(&mut list, |thread| !thread.running && thread.agents == 1).await;
    let mut working = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let agents_read =
        |item: &Item| item.parent.is_some() && matches!(&item.kind, ItemKind::Tool { call } if call.name == "Read");
    while !working.items.iter().any(agents_read) {
        working.apply(next(&mut follow).await);
    }
    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    thread_where(&mut list, |thread| thread.agents == 0).await;

    send(&connection, Some(thread_id.clone()), None, "Go on with the agent").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(harness.recorded_turns().len(), 2);
    let call = |name: &str| {
        transcript.items.iter().find_map(|item| match &item.kind {
            ItemKind::Tool { call } if call.name == name && item.parent.is_none() => Some(call.clone()),
            _ => None,
        })
    };
    let started = call("Agent").expect("the call that started the agent");
    let agent = started.agent.expect("the call's agent");
    assert_eq!((agent.status, agent.stopped), (ToolStatus::Succeeded, false));
    assert_eq!(agent.result.as_deref(), Some("`greet.py` defines `greet(name)`, which returns a greeting."));
    assert_eq!(call("SendMessage").expect("the message to the agent").agent, None);
    let reads = transcript.items.iter().filter(|item| {
        item.parent.as_deref() == Some(started.id.as_str())
            && matches!(&item.kind, ItemKind::Tool { call } if call.name == "Read")
    });
    assert_eq!(reads.count(), 2, "what it did in both processes is under its call");
}

#[tokio::test]
async fn an_agent_that_monitors_takes_messages_and_wakes_by_itself() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Watch the deploy").await;

    let monitoring = thread_where(&mut list, |thread| thread.monitoring).await;
    assert!(!monitoring.running && monitoring.turn_ended_at.is_some());
    let done = ThreadChange { archived: Some(true), ..Default::default() };
    let refused = update(&connection, &thread_id, done).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("still monitoring")));

    send(&connection, Some(thread_id.clone()), None, "How far is it?").await;
    thread_where(&mut list, |thread| thread.running).await;
    thread_where(&mut list, |thread| thread.monitoring).await;
    let woken = loop {
        let thread = next_thread(&mut list).await;
        if thread.running {
            break thread;
        }
        assert!(thread.monitoring, "it monitors until the watch that ended wakes it");
    };
    assert!(!woken.monitoring);
    let ended = thread_where(&mut list, |thread| !thread.running).await;
    assert!(!ended.monitoring);

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(
        transcript.texts(),
        vec![
            "The deploy is rolling out. I'm watching it and will tell you when it is healthy.",
            "Still rolling out; 2 of 3 services are up. You said: How far is it?",
            "The deploy finished: all 3 services are healthy.",
        ]
    );
    assert_eq!(transcript.turn_ends().len(), 3);
    assert_eq!(transcript.tools(), vec![("Monitor", ToolStatus::Succeeded)]);
    assert!(transcript.errors().is_empty());
    assert_eq!(harness.recorded_turns().len(), 1, "the process that monitors takes the message");
}

#[tokio::test]
async fn what_an_agent_codex_starts_does_neither_joins_its_turn_nor_ends_it() {
    let harness = Harness::start(fixture(Agent::Codex), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Ask an agent").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let tools = |of_agent: bool| -> Vec<&ToolCall> {
        let items = transcript.items.iter().filter(|item| item.parent.is_some() == of_agent);
        let calls = items.filter_map(|item| match &item.kind {
            ItemKind::Tool { call } => Some(call),
            _ => None,
        });
        calls.collect()
    };
    let [started] = &tools(false)[..] else { panic!("expected the call that started the agent") };
    let agent = started.agent.as_ref().expect("the call started an agent");
    assert_eq!((started.input.as_str(), agent.status), (r#"{"description":"Read greet"}"#, ToolStatus::Succeeded));
    assert_eq!(agent.result.as_deref(), Some("`greet.py` defines `greet(name)`."));
    assert_eq!(tools(true).iter().map(|call| call.name.as_str()).collect::<Vec<_>>(), ["Bash"]);
    assert_eq!(messages_and_turn_ends(&transcript), ["Ask an agent", "(turn end)"]);
    let last = transcript.items.iter().rfind(|item| matches!(item.kind, ItemKind::Assistant { .. })).unwrap();
    assert_eq!(last.parent, None);
}

#[tokio::test]
async fn stopping_an_agent_that_monitors_ends_the_watch() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "Watch the deploy").await;
    let monitoring = thread_where(&mut list, |thread| thread.monitoring).await;

    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    let stopped = thread_where(&mut list, |thread| !thread.monitoring).await;
    assert!(!stopped.running);
    assert_eq!(stopped.turn_ended_at, monitoring.turn_ended_at);

    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts().len(), 1, "the watch ended before it saw anything");
    assert_eq!(transcript.turn_ends().len(), 1);
    assert!(transcript.errors().is_empty());

    send(&connection, Some(thread_id.clone()), None, "What does the note say?").await;
    finished_transcript(&connection, &thread_id).await;
    let turns = harness.recorded_turns();
    assert_eq!(turns.len(), 2);
    assert!(turns[1].contains("--resume\n00000000-0000-4000-8000-00000000d00d"), "{}", turns[1]);
}

#[tokio::test]
async fn a_thread_is_archived_and_comes_back_with_new_activity() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.1").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;

    let done = ThreadChange { archived: Some(true), ..Default::default() };
    let refused = update(&connection, &thread_id, done.clone()).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("still working")));

    finished_transcript(&connection, &thread_id).await;
    assert_eq!(update(&connection, &thread_id, done).await, Message::Ok);
    let marked = thread_where(&mut list, |thread| thread.archived_at.is_some()).await;

    // Coming back from the archive puts the thread at the top of the active ones.
    let undone = ThreadChange { archived: Some(false), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, undone).await, Message::Ok);
    let back = thread_where(&mut list, |thread| thread.archived_at.is_none()).await;
    assert!(back.position > marked.position);

    let done = ThreadChange { archived: Some(true), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, done).await, Message::Ok);
    thread_where(&mut list, |thread| thread.archived_at.is_some()).await;
    send(&connection, Some(thread_id.clone()), None, "One more thing").await;
    let reopened = thread_where(&mut list, |thread| thread.running).await;
    assert_eq!(reopened.archived_at, None);
    assert!(reopened.position > back.position);
}

#[tokio::test]
async fn a_snoozed_thread_wakes_on_time_or_when_written_to() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    finished_transcript(&connection, &thread_id).await;

    let soon = ThreadChange { snoozed_until: Some(motile_protocol::now() + 0.5), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, soon).await, Message::Ok);
    let snoozed = thread_where(&mut list, |thread| thread.snoozed_until.is_some()).await;
    let woke = thread_where(&mut list, |thread| thread.snoozed_until.is_none()).await;
    assert!(woke.woke_at.is_some_and(|at| at >= snoozed.snoozed_until.unwrap()));
    assert!(woke.position > snoozed.position);

    // Writing to a snoozed thread wakes it without saying it woke by itself.
    let later = ThreadChange { snoozed_until: Some(motile_protocol::now() + 3600.0), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, later).await, Message::Ok);
    thread_where(&mut list, |thread| thread.snoozed_until.is_some()).await;
    send(&connection, Some(thread_id.clone()), None, "One more thing").await;
    let written = thread_where(&mut list, |thread| thread.snoozed_until.is_none()).await;
    assert_eq!(written.woke_at, woke.woke_at);

    // Archiving ends a snooze.
    finished_transcript(&connection, &thread_id).await;
    let later = ThreadChange { snoozed_until: Some(motile_protocol::now() + 3600.0), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, later).await, Message::Ok);
    thread_where(&mut list, |thread| thread.snoozed_until.is_some()).await;
    let archive = ThreadChange { archived: Some(true), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, archive).await, Message::Ok);
    let archived = thread_where(&mut list, |thread| thread.archived_at.is_some()).await;
    assert_eq!(archived.snoozed_until, None);
}

#[tokio::test]
async fn a_device_outside_the_account_is_refused() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let stranger = harness.connect_as(&DeviceKey::generate()).await;

    let closed = tokio::time::timeout(TIMEOUT, stranger.closed()).await.unwrap();
    assert!(closed.refused && closed.reason.contains("isn't linked"), "{}", closed.reason);
    assert!(stranger.request(&Request::ListDir { path: None, icons: false, hidden: false }).await.is_err());
}

#[tokio::test]
async fn the_model_effort_and_access_chosen_for_a_thread_reach_the_agent() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let project = harness.project(&connection).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let opus = server.models.iter().find(|model| model.id == "claude-opus-5-5").expect("Claude's models are offered");
    assert_eq!((opus.agent, opus.account.as_str(), opus.name.as_str()), (Agent::Claude, "claude", "Claude Opus 5.5"));
    assert!(opus.efforts.ends_with(&["xhigh".to_string(), "max".to_string(), "ultracode".to_string()]));
    assert_eq!(opus.default_effort.as_deref(), Some("medium"), "the effort Claude Code would apply");
    let default_effort =
        |id: &str| server.models.iter().find(|model| model.id == id).and_then(|model| model.default_effort.clone());
    assert_eq!(default_effort("claude-fable-5-1").as_deref(), Some("high"), "each model's own");
    assert_eq!(default_effort("gpt-6.1-sol").as_deref(), Some("low"), "Codex's are listed with theirs");
    assert!(server.models.iter().all(|model| model.id != "default"), "the picker's default row isn't a model");

    let new_thread = NewThread {
        id: None,
        project_id: project.id,
        agent: Agent::Claude,
        agent_account: None,
        model: Some(opus.id.clone()),
        effort: Some("xhigh".to_string()),
        access: AgentAccess::Full,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    let first = &harness.recorded_turns()[0];
    assert!(
        first.contains("--permission-mode\nbypassPermissions\n--model\nclaude-opus-5-5\n--effort\nxhigh"),
        "{first}"
    );
    assert!(first.contains("--append-system-prompt\nYou run in Motile through the Claude Code harness"), "{first}");

    // The process that rests is told what changed, and takes the next message.
    let change =
        ThreadChange { effort: Some("low".to_string()), access: Some(AgentAccess::AcceptEdits), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, change).await, Message::Ok);
    turn(&connection, &thread_id, "And in LICENSE?").await;
    assert_eq!(harness.recorded_turns().len(), 1);
    let told = harness.recorded_changes();
    assert!(
        told.contains(
            &json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "low", "ultracode": false}})
        )
    );
    assert!(told.contains(&json!({"subtype": "set_permission_mode", "mode": "acceptEdits"})));
    // A new one starts with it.
    let_agent_go(&connection, &thread_id).await;
    turn(&connection, &thread_id, "And in Cargo.toml?").await;
    let second = &harness.recorded_turns()[1];
    assert!(second.contains("--permission-mode\nacceptEdits\n--model\nclaude-opus-5-5\n--effort\nlow"), "{second}");
    assert!(second.contains("--resume"), "{second}");

    let odd = ThreadChange { effort: Some("low\" sandbox".to_string()), ..Default::default() };
    assert!(matches!(update(&connection, &thread_id, odd).await, Message::Error { .. }));
}

#[tokio::test]
async fn a_thread_works_with_the_account_it_was_started_with_and_moves_to_another() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let project = harness.project(&connection).await;
    let recorded = harness.dir.path().join("personal.txt").to_string_lossy().into_owned();
    let personal = AgentAccount {
        id: String::new(),
        agent: Agent::Claude,
        name: "Personal".into(),
        folder: "~/.claude-personal".into(),
        shares_sessions: false,
        variables: vec![Variable { name: "FAKE_AGENT_ARGUMENTS_FILE".into(), value: recorded, sensitive: true }],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    };
    let saved = connection.request(&Request::SaveAgentAccount { account: personal }).await.unwrap();
    assert_eq!(saved, Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let names: Vec<&str> = server.agent_accounts.iter().map(|account| account.name.as_str()).collect();
    assert_eq!(names, ["Default", "Personal", "Default", "Default", "Default"]);
    let personal_id = server.agent_accounts[1].id.clone();
    assert!(uuid::Uuid::parse_str(&personal_id).is_ok(), "{personal_id}");
    assert_eq!(server.agent_accounts[1].variables[0].value, "", "a sensitive value stays on the server");
    // The new account's agent is asked what models it runs, and the clients are told once it answered.
    let lists_for = |server: &ServerInfo, account: &str| {
        server.models.iter().any(|model| model.account == account && model.id == "claude-opus-5-5")
    };
    let mut server = server;
    while !lists_for(&server, &personal_id) {
        let Message::Server { server: told } = next(&mut list).await else { continue };
        server = told;
    }
    assert!(lists_for(&server, "claude"));

    let new_thread = NewThread {
        id: None,
        project_id: project.id,
        agent: Agent::Claude,
        agent_account: Some(personal_id.clone()),
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    send(&connection, Some(thread_id.clone()), None, "And in LICENSE?").await;
    finished_transcript(&connection, &thread_id).await;
    // Reading what the accounts have used, which saving one does, starts their agents too.
    let turns_in = |file: &str| -> Vec<String> {
        let turns = harness.recorded_turns_in(file).into_iter();
        turns.filter(|arguments| arguments.contains("--append-system-prompt")).collect()
    };
    let turns = turns_in("personal.txt");
    assert_eq!(turns.len(), 1, "the process that rests takes the second message: {turns:?}");
    assert!(turns_in("arguments.txt").is_empty());

    let change = ThreadChange { agent_account: Some("claude".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, change).await, Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "And in Cargo.toml?").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let handoff = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Handoff { from, to, by } => Some((from.account.as_deref(), to.account.as_deref(), by.clone())),
        _ => None,
    });
    let user = Actor::device(harness.app_key.public());
    assert_eq!(handoff, Some((Some("Personal"), Some("Default"), user)), "the user moved it");
    let moved = turns_in("arguments.txt");
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert!(!moved[0].contains("--resume"), "a new session starts where the old one isn't: {moved:?}");

    let made = connection.request(&Request::MakeAgentAccountDefault { id: personal_id.clone() }).await.unwrap();
    assert_eq!(made, Message::Ok);
    let removed = connection.request(&Request::RemoveAgentAccount { id: "claude".into() }).await.unwrap();
    assert_eq!(removed, Message::Ok);
    let (mut listed, mut moved) = (Vec::new(), false);
    while listed != [personal_id.clone(), "codex".to_string(), "antigravity".to_string(), "opencode".to_string()]
        || !moved
    {
        match next(&mut list).await {
            Message::Server { server } => {
                listed = server.agent_accounts.into_iter().map(|account| account.id).collect()
            }
            Message::ThreadUpsert { thread } if thread.id == thread_id => moved = thread.agent_account == personal_id,
            _ => {}
        }
    }
    let removed = connection.request(&Request::RemoveAgentAccount { id: personal_id }).await.unwrap();
    assert!(matches!(removed, Message::Error { .. }), "an agent's only account stays");
}

#[tokio::test]
async fn an_account_signs_in_with_the_code_its_page_showed_and_is_saved() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let work = AgentAccount {
        id: String::new(),
        agent: Agent::Claude,
        name: "Work".into(),
        folder: "~/.claude-work".into(),
        shares_sessions: false,
        variables: vec![],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    };
    let start = async || connection.request(&Request::StartSignIn { account: work.clone(), provider: None }).await;
    let finish = async |id: &str, code: &str, account: &AgentAccount| {
        let request = Request::FinishSignIn { id: id.into(), code: code.into(), account: account.clone() };
        connection.request(&request).await
    };
    let Message::SignInLink { id, url, code, .. } = start().await.unwrap() else {
        panic!("a sign-in starts with its link")
    };
    assert!(url.starts_with("https://claude.com/cai/oauth/authorize"), "{url}");
    assert_eq!(code, None, "Claude Code's page shows the code to bring back");
    let refused = finish(&id, "wrong#code", &work).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("didn't work")));
    assert!(matches!(finish(&id, "abc#def", &work).await.unwrap(), Message::Error { .. }), "a refused sign-in is over");

    let Message::SignInLink { id, .. } = start().await.unwrap() else { panic!("a sign-in starts with its link") };
    let unnamed = AgentAccount { name: " ".into(), ..work.clone() };
    let refused = finish(&id, "abc#def", &unnamed).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("needs a name")));
    let moved = AgentAccount { folder: "~/.claude-elsewhere".into(), ..work.clone() };
    let refused = finish(&id, "abc#def", &moved).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("folder changed")));

    let Message::SignInLink { id, .. } = start().await.unwrap() else { panic!("a sign-in starts with its link") };
    let Message::SignedIn { account, email, plan } = finish(&id, "abc#def", &work).await.unwrap() else {
        panic!("the code signs in")
    };
    assert_eq!((email.as_deref(), plan.as_deref()), (Some("work@motile.app"), Some("Max")));
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let saved = server.agent_accounts.iter().find(|saved| saved.id == account).unwrap();
    assert_eq!(saved.name, "Work");
    assert_eq!((saved.email.as_deref(), saved.plan.as_deref()), (Some("work@motile.app"), Some("Max")));

    let Message::SignInLink { id, .. } = start().await.unwrap() else { panic!("a sign-in starts with its link") };
    assert_eq!(connection.request(&Request::CancelSignIn { id: id.clone() }).await.unwrap(), Message::Ok);
    assert!(matches!(finish(&id, "abc#def", &work).await.unwrap(), Message::Error { .. }));

    let codex = AgentAccount { agent: Agent::Codex, folder: "~/.codex-work".into(), ..work.clone() };
    let started = connection.request(&Request::StartSignIn { account: codex.clone(), provider: None }).await.unwrap();
    let Message::SignInLink { id, url, code, .. } = started else { panic!("a Codex sign-in starts with its link") };
    assert_eq!((url.as_str(), code.as_deref()), ("https://auth.openai.com/codex/device", Some("FAKE-C0DE")));
    let Message::SignedIn { email, .. } = finish(&id, "", &codex).await.unwrap() else {
        panic!("Codex signs in once its code was entered on the page")
    };
    assert_eq!(email.as_deref(), Some("work@motile.app"));

    let antigravity = AgentAccount { agent: Agent::Antigravity, folder: "~/.gemini-work".into(), ..work.clone() };
    let started =
        connection.request(&Request::StartSignIn { account: antigravity.clone(), provider: None }).await.unwrap();
    let Message::SignInLink { id, url, code, ends_with, .. } = started else {
        panic!("an Antigravity sign-in starts with its link")
    };
    assert!(url.starts_with("https://accounts.google.com/o/oauth2/auth"), "{url}");
    assert_eq!((code, ends_with), (None, SignInEnd::Address), "the client's browser is on the server");
    let elsewhere = "https://evil.example/auth/callback?code=x&state=y";
    let refused = finish(&id, elsewhere, &antigravity).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("isn't the address")));
    let refused = finish(&id, &came_back(&url, "wrong-code"), &antigravity).await.unwrap();
    let Message::Error { message } = refused else { panic!("a refused code doesn't sign in: {refused:?}") };
    assert!(message.contains("didn't sign in") && message.ends_with("Sign in again."), "{message}");
    assert!(!harness.dir.path().join(".gemini-work/fake-login.json").exists());

    // The page comes back to agy by itself while the client waits.
    let begin = Request::StartSignIn { account: antigravity.clone(), provider: None };
    let Message::SignInLink { id, url, .. } = connection.request(&begin).await.unwrap() else {
        panic!("a sign-in starts with its link")
    };
    let browser = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        reqwest::get(came_back(&url, "4/0Ab-code")).await.unwrap()
    };
    let (finished, _) = tokio::join!(finish(&id, "", &antigravity), browser);
    let Message::SignedIn { account, email, .. } = finished.unwrap() else { panic!("Antigravity signs in by itself") };
    assert_eq!(email.as_deref(), Some("work@motile.app"));

    // Where no browser can come back to the server, the page shows a code.
    std::fs::write(harness.dir.path().join(".gemini-work/fake-no-browser"), "").unwrap();
    let antigravity = AgentAccount { id: account, ..antigravity };
    let begin = Request::StartSignIn { account: antigravity.clone(), provider: None };
    let Message::SignInLink { id, ends_with, .. } = connection.request(&begin).await.unwrap() else {
        panic!("a sign-in starts with its link")
    };
    assert_eq!(ends_with, SignInEnd::Code);
    let refused = finish(&id, "two words", &antigravity).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("Paste the code")));
    let Message::SignedIn { email, .. } = finish(&id, "4/0Ab-code", &antigravity).await.unwrap() else {
        panic!("Antigravity signs in with the code its page showed")
    };
    assert_eq!(email.as_deref(), Some("work@motile.app"));
}

/// The address Google's page of an `agy login` ends on, with `code`.
fn came_back(url: &str, code: &str) -> String {
    let query: HashMap<_, _> = reqwest::Url::parse(url).unwrap().query_pairs().into_owned().collect();
    format!("{}?code={code}&state={}", query["redirect_uri"], query["state"])
}

#[tokio::test]
async fn an_antigravity_account_shows_who_is_signed_in_until_someone_else_is() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    // `agy login` signed the folder in on the server, not Motile.
    let folder = harness.dir.path().join(".gemini-cli");
    std::fs::create_dir_all(&folder).unwrap();
    let login = folder.join("fake-login.json");
    std::fs::write(&login, r#"{"email": "before@motile.app"}"#).unwrap();
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let cli = AgentAccount {
        id: String::new(),
        agent: Agent::Antigravity,
        name: "CLI".into(),
        folder: "~/.gemini-cli".into(),
        shares_sessions: false,
        variables: vec![],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    };
    assert_eq!(connection.request(&Request::SaveAgentAccount { account: cli.clone() }).await.unwrap(), Message::Ok);
    let saved = tokio::time::timeout(TIMEOUT, async {
        loop {
            let (Message::Welcome { server, .. } | Message::Server { server }) = next(&mut list).await else {
                continue;
            };
            let saved = server.agent_accounts.into_iter().find(|account| account.name == "CLI");
            if let Some(saved) = saved.filter(|saved| saved.email.is_some()) {
                return saved;
            }
        }
    })
    .await
    .expect("who agy says is signed in is noted");
    assert_eq!((saved.email.as_deref(), saved.plan.as_deref()), (Some("before@motile.app"), Some("Google AI Pro")));

    let begin = Request::StartSignIn { account: saved.clone(), provider: None };
    let Message::SignInLink { id, .. } = connection.request(&begin).await.unwrap() else { panic!("no page") };
    assert_eq!(connection.request(&Request::CancelSignIn { id: id.clone() }).await.unwrap(), Message::Ok);
    let finish = Request::FinishSignIn { id, code: String::new(), account: saved.clone() };
    let refused = connection.request(&finish).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.ends_with("Sign in again.")));
    assert!(std::fs::read_to_string(&login).unwrap().contains("before@"), "leaving the page signs no one out");

    let Message::SignInLink { id, url, .. } = connection.request(&begin).await.unwrap() else { panic!("no page") };
    let finish = Request::FinishSignIn { id, code: came_back(&url, "4/0Ab-code"), account: saved.clone() };
    let Message::SignedIn { email, plan, .. } = connection.request(&finish).await.unwrap() else {
        panic!("Antigravity signs in with the address its page ended on")
    };
    assert_eq!((email.as_deref(), plan.as_deref()), (Some("cli@motile.app"), Some("Google AI Pro")));

    // A sign-in that fails before its page says why.
    std::fs::write(folder.join("fake-login-error"), "the sign-in service is unavailable").unwrap();
    let refused = connection.request(&begin).await.unwrap();
    let Message::Error { message } = refused else { panic!("a sign-in without a page fails: {refused:?}") };
    assert_eq!(message, "Antigravity didn't give a page to sign in on. It said: the sign-in service is unavailable");
}

/// An error of the transcript that offers to sign in, or not.
fn sign_in_errors(transcript: &Transcript) -> Vec<bool> {
    let errors = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Error { sign_in, .. } => Some(sign_in.is_some()),
        _ => None,
    });
    errors.collect()
}

#[tokio::test]
async fn the_usual_antigravity_account_goes_on_with_the_terminals_sign_in() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let folder = harness.dir.path().join(".gemini");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("fake-signed-out"), "").unwrap();
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await.unwrap();
    let thread_id = send(&connection, None, Some(new_thread), "Look around").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(sign_in_errors(&transcript), [true], "no one is signed in");

    // `agy login` in a terminal, which nothing tells the server of.
    std::fs::remove_file(folder.join("fake-signed-out")).unwrap();
    std::fs::write(folder.join("fake-terminal-login.json"), r#"{"email": "terminal@motile.app"}"#).unwrap();
    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(sign_in_errors(&transcript), [true], "the message is answered without another error");
    assert!(transcript.texts().iter().any(|text| text.ends_with("You said: Thanks") || text.contains("Thanks")));
}

#[tokio::test]
async fn an_antigravity_turn_ends_when_its_sign_in_waits_for_a_browser() {
    let harness = Harness::start(fixture(Agent::Antigravity), "0").await;
    let folder = harness.dir.path().join(".gemini");
    std::fs::create_dir_all(&folder).unwrap();
    let waits = r#"{"email": "terminal@motile.app", "waits": true}"#;
    std::fs::write(folder.join("fake-terminal-login.json"), waits).unwrap();
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Antigravity).await.unwrap();
    let thread_id = send(&connection, None, Some(new_thread), "Look around").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(sign_in_errors(&transcript), [true]);
}

#[tokio::test]
async fn projects_are_added_and_removed_and_show_their_branch() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert!(own(projects).is_empty());

    let repository = harness.dir.path().join("repository");
    std::fs::create_dir_all(repository.join(".git")).unwrap();
    std::fs::write(repository.join(".git/HEAD"), "ref: refs/heads/feature/login\n").unwrap();
    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path: format!("{path}/") }).await.unwrap(), Message::Ok);
    let Message::Projects { projects } = next(&mut list).await else { panic!("expected the projects") };
    let projects = own(projects);
    assert_eq!(projects.len(), 1);
    assert_eq!((projects[0].name.as_str(), projects[0].branch.as_deref()), ("repository", Some("feature/login")));

    // Adding the same folder again changes nothing.
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let missing = Request::AddProject { path: "/no/such/folder".to_string() };
    assert!(matches!(connection.request(&missing).await.unwrap(), Message::Error { .. }));

    // Only folders are listed, and the images among the files when an icon is being chosen.
    std::fs::write(harness.dir.path().join("logo.png"), "png").unwrap();
    std::fs::write(harness.dir.path().join("notes.txt"), "notes").unwrap();
    let here = Some(harness.dir.path().to_string_lossy().into_owned());
    for (icons, images) in [(false, Vec::new()), (true, vec!["logo.png".to_string()])] {
        let Message::Dir { folders, files, .. } =
            connection.request(&Request::ListDir { path: here.clone(), icons, hidden: false }).await.unwrap()
        else {
            panic!("expected the folder's contents")
        };
        // macOS's python3, which runs the fake agent, caches under ~/Library.
        let folders: Vec<_> = folders.into_iter().filter(|folder| folder != "Library").collect();
        assert_eq!(folders, vec!["bots", "no-project", "projects", "repository"]);
        assert_eq!(files, images);
    }

    let remove = Request::RemoveProject { project_id: projects[0].id.clone() };
    assert_eq!(connection.request(&remove).await.unwrap(), Message::Ok);
    let Message::Projects { projects } = next(&mut list).await else { panic!("expected the projects") };
    assert!(own(projects).is_empty());
}

/// Stands in for a GitHub login with two repositories, once `signed-in` is next to it.
const FAKE_GH_ACCOUNT: &str = r#"#!/bin/sh
case "$1 $2" in
"auth token")
    [ -f "$(dirname "$0")/signed-in" ] || { echo "no oauth token found for github.com" >&2; exit 1; }
    echo token ;;
"api user/repos"*)
    [ -f "$(dirname "$0")/signed-in" ] || { echo "To get started with GitHub CLI, please run:  gh auth login" >&2; exit 4; }
    case "$2" in
    *"&page=1")
        echo '{"full_name":"acme/app","description":"The app","private":true}'
        echo '{"full_name":"me/notes","description":null,"private":false}' ;;
    esac ;;
"repo clone")
    git init --quiet "$4" && git -C "$4" remote add origin "https://github.com/$3.git" ;;
esac
"#;

#[tokio::test]
async fn a_project_is_started_from_a_name_or_cloned_from_github() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let bin = harness.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    place_sh(&bin, "gh", FAKE_GH_ACCOUNT);
    let added = |answer: Message| match answer {
        Message::ProjectAdded { project_id } => project_id,
        other => panic!("expected the added project, got {other:?}"),
    };
    let path_of =
        |projects: Vec<Project>, id: &str| projects.into_iter().find(|project| project.id == id).unwrap().path;
    let projects = harness.dir.path().join("projects");

    let named = added(
        connection.request(&Request::NewProject { name: "My App!".to_string(), ask_when_taken: false }).await.unwrap(),
    );
    let folder = projects.join("my-app");
    let listed = projects_now(&connection).await;
    assert_eq!(path_of(listed.clone(), &named), folder.to_string_lossy());
    assert!(folder.join(".git").is_dir());
    // The project arrives knowing its branch has no commit yet, so no client offers a worktree.
    let project = listed.into_iter().find(|project| project.id == named).unwrap();
    assert!(project.git.as_ref().is_some_and(|git| git.no_commit), "{:?}", project.git);
    // A thread asked to start in a worktree anyway works in the project's folder.
    let new_thread = NewThread {
        id: None,
        project_id: named.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(thread_now(&connection, &thread_id).await.cwd, folder.to_string_lossy());
    assert!(folder.join("greet.py").is_file());
    let again =
        connection.request(&Request::NewProject { name: "my app".to_string(), ask_when_taken: false }).await.unwrap();
    assert!(matches!(again, Message::Error { message } if message.contains("already exists")));
    // A client that asks is told what has the folder and the name beside it that is free.
    let asked = Request::NewProject { name: "my app".to_string(), ask_when_taken: true };
    let taken = Message::ProjectTaken {
        path: folder.to_string_lossy().into_owned(),
        project_id: Some(named.clone()),
        free_name: "my-app-2".to_string(),
    };
    assert_eq!(connection.request(&asked).await.unwrap(), taken);
    std::fs::create_dir_all(projects.join("plain")).unwrap();
    let plain =
        connection.request(&Request::NewProject { name: "Plain".to_string(), ask_when_taken: true }).await.unwrap();
    let taken = Message::ProjectTaken {
        path: projects.join("plain").to_string_lossy().into_owned(),
        project_id: None,
        free_name: "plain-2".to_string(),
    };
    assert_eq!(plain, taken);
    let beside = added(
        connection.request(&Request::NewProject { name: "plain-2".to_string(), ask_when_taken: true }).await.unwrap(),
    );
    assert_eq!(path_of(projects_now(&connection).await, &beside), projects.join("plain-2").to_string_lossy());

    // Nobody is signed in to gh yet.
    let signed_out = Message::Github { state: GitHubState::SignedOut };
    assert_eq!(connection.request(&Request::GithubStatus).await.unwrap(), signed_out);
    assert_eq!(connection.request(&Request::GithubRepos).await.unwrap(), signed_out);

    std::fs::write(bin.join("signed-in"), "").unwrap();
    let ready = Message::Github { state: GitHubState::Ready };
    assert_eq!(connection.request(&Request::GithubStatus).await.unwrap(), ready);
    let Message::Repos { repos } = connection.request(&Request::GithubRepos).await.unwrap() else {
        panic!("expected the repositories")
    };
    let listed: Vec<_> = repos.iter().map(|repo| (repo.name.as_str(), repo.private)).collect();
    assert_eq!(listed, vec![("acme/app", true), ("me/notes", false)]);

    let clone = Request::CloneRepo { repo: "acme/app".to_string(), folder: None, ask_when_taken: true };
    let cloned = added(connection.request(&clone).await.unwrap());
    assert_eq!(path_of(projects_now(&connection).await, &cloned), projects.join("app").to_string_lossy());
    // A folder that is the repository already is the same project.
    assert_eq!(added(connection.request(&clone).await.unwrap()), cloned);
    // One that is something else is left alone.
    let other = Request::CloneRepo { repo: "acme/my-app".to_string(), folder: None, ask_when_taken: false };
    let refused = connection.request(&other).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("isn't acme/my-app")));
    let other = Request::CloneRepo { repo: "acme/my-app".to_string(), folder: None, ask_when_taken: true };
    let taken = Message::ProjectTaken {
        path: folder.to_string_lossy().into_owned(),
        project_id: None,
        free_name: "my-app-2".to_string(),
    };
    assert_eq!(connection.request(&other).await.unwrap(), taken);
    let beside = Request::CloneRepo {
        repo: "acme/my-app".to_string(),
        folder: Some("my-app-2".to_string()),
        ask_when_taken: true,
    };
    let cloned = added(connection.request(&beside).await.unwrap());
    assert_eq!(path_of(projects_now(&connection).await, &cloned), projects.join("my-app-2").to_string_lossy());
}

fn git(folder: &Path, arguments: &[&str]) {
    let run = || {
        std::process::Command::new("git")
            .args(arguments)
            .current_dir(folder)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap()
    };
    let mut output = run();
    // The server takes the index's lock for a moment as it saves what it read, as git does.
    let started = std::time::Instant::now();
    while String::from_utf8_lossy(&output.stderr).contains("index.lock': File exists") && started.elapsed() < TIMEOUT {
        std::thread::sleep(Duration::from_millis(50));
        output = run();
    }
    assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
}

async fn branches(connection: &Connection, project_id: &str) -> Vec<(String, bool, bool, bool)> {
    let request = Request::Branches { project_id: project_id.to_string() };
    let Message::Branches { branches } = connection.request(&request).await.unwrap() else {
        panic!("expected branches")
    };
    branches.into_iter().map(|branch| (branch.name, branch.current, branch.default, branch.remote)).collect()
}

async fn switch(connection: &Connection, project_id: &str, branch: &str, create: bool) -> Message {
    let request = Request::SwitchBranch { project_id: project_id.to_string(), branch: branch.to_string(), create };
    connection.request(&request).await.unwrap()
}

#[tokio::test]
async fn a_projects_branches_are_listed_switched_and_created() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.2").await;
    let connection = harness.connect().await;
    let origin = harness.dir.path().join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    std::fs::write(origin.join("README"), "one").unwrap();
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-q", "-m", "one"]);
    git(&origin, &["switch", "-q", "-c", "fix/typo"]);
    std::fs::write(origin.join("README"), "two").unwrap();
    git(&origin, &["commit", "-q", "-am", "two"]);
    git(&origin, &["switch", "-q", "main"]);
    let repository = harness.dir.path().join("repository");
    git(harness.dir.path(), &["clone", "-q", "origin", "repository"]);
    git(&repository, &["switch", "-q", "-c", "feature/login"]);

    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    assert_eq!(project.branch.as_deref(), Some("feature/login"));

    // The checked-out branch leads, the default follows, and a branch only on the remote is last.
    let name = |name: &str, current, default, remote| (name.to_string(), current, default, remote);
    assert_eq!(
        branches(&connection, &project.id).await,
        [
            name("feature/login", true, false, false),
            name("main", false, true, false),
            name("fix/typo", false, false, true)
        ]
    );

    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    assert_eq!(switch(&connection, &project.id, "main", false).await, Message::Ok);
    let Message::Projects { projects } = next(&mut list).await else { panic!("expected the projects") };
    assert_eq!(own(projects)[0].branch.as_deref(), Some("main"));

    // Switching to a remote's branch makes the local one.
    assert_eq!(switch(&connection, &project.id, "fix/typo", false).await, Message::Ok);
    assert_eq!(std::fs::read_to_string(repository.join("README")).unwrap(), "two");
    assert!(branches(&connection, &project.id).await.contains(&name("fix/typo", true, false, false)));

    assert_eq!(switch(&connection, &project.id, "feature/pay", true).await, Message::Ok);
    assert_eq!(branches(&connection, &project.id).await[0], name("feature/pay", true, false, false));
    assert!(matches!(switch(&connection, &project.id, "feature/pay", true).await, Message::Error { .. }));
    assert!(matches!(switch(&connection, &project.id, "no such", true).await, Message::Error { .. }));

    // A change that the switch would lose stops it, in git's words.
    std::fs::write(repository.join("README"), "three").unwrap();
    let Message::Error { message } = switch(&connection, &project.id, "main", false).await else {
        panic!("a switch that loses a change is refused")
    };
    assert!(message.contains("README") && message.contains("overwritten"), "{message}");
    git(&repository, &["checkout", "-q", "README"]);

    // Not while an agent works in the project.
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Supervised,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Look at the README").await;
    let Message::Error { message } = switch(&connection, &project.id, "main", false).await else {
        panic!("a switch while an agent works is refused")
    };
    assert!(message.contains("working"), "{message}");
    connection.request(&Request::Stop { thread_id }).await.unwrap();

    let plain = harness.folder("plain");
    assert_eq!(connection.request(&Request::AddProject { path: plain }).await.unwrap(), Message::Ok);
    let plain = projects_now(&connection).await.into_iter().find(|project| project.branch.is_none()).unwrap();
    let request = Request::Branches { project_id: plain.id };
    assert!(matches!(connection.request(&request).await.unwrap(), Message::Error { .. }));
}

async fn pull_request_action(
    connection: &Connection,
    project_id: &str,
    action: PullRequestAction,
    method: Option<MergeMethod>,
    text: Option<&str>,
) -> Result<(String, Option<String>, PullRequestDetail), String> {
    let request = Request::PullRequestAction {
        project_id: project_id.to_string(),
        thread_id: None,
        number: 7,
        action,
        method,
        text: text.map(str::to_string),
    };
    match connection.request(&request).await.unwrap() {
        Message::PullRequestDone { title, url, pull_request } => Ok((title, url, *pull_request)),
        Message::Error { message } => Err(message),
        other => panic!("expected what the action did: {other:?}"),
    }
}

#[tokio::test]
async fn a_folder_without_git_is_never_fetched_and_can_be_made_a_repository() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.2").await;
    let connection = harness.connect().await;
    let folder = harness.dir.path().join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    assert_eq!(project.branch, None);

    let status = Request::GitStatus { project_id: project.id.clone(), thread_id: None, fetch: true };
    assert!(matches!(
        connection.request(&status).await.unwrap(),
        Message::GitStatus { status: None, problem: None, .. }
    ));

    let init = Request::InitRepository { project_id: project.id.clone() };
    assert_eq!(connection.request(&init).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    assert!(project.branch.is_some() && project.git.is_some());
    assert!(matches!(connection.request(&init).await.unwrap(), Message::Error { .. }));
}

#[tokio::test]
async fn a_pull_request_is_read_reviewed_and_merged_from_its_folder() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.2").await;
    let connection = harness.connect().await;
    let root = harness.dir.path();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    place_program(&bin, "gh", &repo_file("scripts/fake-gh"));

    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(root, &["clone", "-q", "origin.git", "repository"]);
    let repository = root.join("repository");
    std::fs::write(repository.join("greet.py"), "print('hello')\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Add the greeting"]);
    git(&repository, &["push", "-q", "-u", "origin", "main"]);
    git(&repository, &["switch", "-q", "-c", "greet"]);
    std::fs::write(repository.join("greet.py"), "print('hello you')\n").unwrap();
    git(&repository, &["commit", "-q", "-am", "Greet you"]);

    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    let (_, end) = git_run(&connection, &project.id, run(GitAction::CreatePr)).await;
    assert_eq!(done(end).0, "Created PR #7");

    // The tab reads where it stands, and what it changes.
    let request = Request::PullRequest { project_id: project.id.clone(), thread_id: None, number: 7 };
    let Message::PullRequest { pull_request } = connection.request(&request).await.unwrap() else {
        panic!("expected the pull request")
    };
    assert_eq!((pull_request.base.as_str(), pull_request.head.as_str()), ("main", "greet"));
    assert_eq!(
        (pull_request.commits, pull_request.changed_files, pull_request.mergeable),
        (1, 1, Mergeable::Mergeable)
    );
    assert_eq!(pull_request.merge_methods, [MergeMethod::Squash, MergeMethod::Merge, MergeMethod::Rebase]);
    assert!(pull_request.checks.iter().all(|check| check.status == CheckStatus::Success));
    assert!(matches!(&pull_request.activity[0].kind, EventKind::Commit { headline, .. } if headline == "Greet you"));
    let diff =
        Request::Diff { project_id: project.id.clone(), thread_id: None, scope: DiffScope::PullRequest { number: 7 } };
    let Message::Diff { patch, truncated: false } = connection.request(&diff).await.unwrap() else {
        panic!("expected the pull request's patch")
    };
    assert!(patch.contains("+print('hello you')"), "{patch}");

    // A comment joins its activity.
    let (title, _, commented) =
        pull_request_action(&connection, &project.id, PullRequestAction::Comment, None, Some("Looks good"))
            .await
            .unwrap();
    assert_eq!(title, "Commented on PR #7");
    assert!(
        commented
            .activity
            .iter()
            .any(|event| matches!(&event.kind, EventKind::Comment { body, .. } if body == "Looks good"))
    );

    // GitHub's refusal is said as it is, and nothing changes.
    change_pull_request(&bin, json!({"mergeable": "CONFLICTING"}));
    let refused =
        pull_request_action(&connection, &project.id, PullRequestAction::Merge, Some(MergeMethod::Squash), None).await;
    assert!(refused.unwrap_err().contains("is not mergeable"));
    change_pull_request(&bin, json!({"mergeable": "MERGEABLE"}));

    // Merged, it is merged for the git button too, and can be reverted.
    let (title, _, merged) =
        pull_request_action(&connection, &project.id, PullRequestAction::Merge, Some(MergeMethod::Squash), None)
            .await
            .unwrap();
    assert_eq!(title, "Squashed and merged PR #7");
    assert!(merged.pull_request.merged && merged.merged_at.is_some());
    let (status, _) = git_status(&connection, &project.id, false).await;
    assert_eq!(status.pull_request.map(|found| found.merged), Some(true));
    let (title, url, _) =
        pull_request_action(&connection, &project.id, PullRequestAction::Revert, None, None).await.unwrap();
    assert_eq!(
        (title.as_str(), url.as_deref()),
        ("Opened PR #8 to revert PR #7", Some("https://github.com/acme/app/pull/8"))
    );
    let refused = pull_request_action(&connection, &project.id, PullRequestAction::Close, None, None).await;
    assert!(refused.unwrap_err().contains("is not open"));
}

async fn git_status(connection: &Connection, project_id: &str, fetch: bool) -> (GitStatus, Vec<String>) {
    let request = Request::GitStatus { project_id: project_id.to_string(), thread_id: None, fetch };
    let Message::GitStatus { status, files, .. } = connection.request(&request).await.unwrap() else {
        panic!("expected the status")
    };
    (status.expect("the folder is a repository"), files.into_iter().map(|file| file.path).collect())
}

struct GitRun<'a> {
    action: GitAction,
    message: Option<&'a str>,
    paths: &'a [&'a str],
    new_branch: bool,
    thread_id: Option<&'a str>,
}

fn run(action: GitAction) -> GitRun<'static> {
    GitRun { action, message: None, paths: &[], new_branch: false, thread_id: None }
}

/// The stages the server went through, and how the run ended.
async fn git_run(connection: &Connection, project_id: &str, run: GitRun<'_>) -> (Vec<GitStage>, Message) {
    let request = Request::GitRun {
        project_id: project_id.to_string(),
        action: run.action,
        thread_id: run.thread_id.map(str::to_string),
        message: run.message.map(str::to_string),
        paths: run.paths.iter().map(|path| path.to_string()).collect(),
        new_branch: run.new_branch,
    };
    let mut follow = connection.follow(&request).await.unwrap();
    let mut stages = Vec::new();
    loop {
        match next(&mut follow).await {
            Message::GitProgress { stage } => stages.push(stage),
            end => return (stages, end),
        }
    }
}

/// What a run that worked said it did: its title, its description and what follows.
fn done(end: Message) -> (String, String, Option<GitAction>) {
    let Message::GitDone { title, description, next, .. } = end else { panic!("the run failed: {end:?}") };
    (title, description.unwrap_or_default(), next)
}

#[tokio::test]
async fn changes_are_committed_pushed_and_opened_as_a_pull_request() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0.2").await;
    let connection = harness.connect().await;
    let root = harness.dir.path();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    place_program(&bin, "gh", &repo_file("scripts/fake-gh"));

    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(root, &["clone", "-q", "origin.git", "repository"]);
    let repository = root.join("repository");
    git(&repository, &["config", "user.name", "Test"]);
    git(&repository, &["config", "user.email", "test@example.com"]);
    std::fs::write(repository.join("greet.py"), "print('hello')\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Add the greeting"]);
    git(&repository, &["push", "-q", "-u", "origin", "main"]);

    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    let (status, files) = git_status(&connection, &project.id, false).await;
    assert_eq!(
        (status.branch.as_deref(), status.default, status.upstream, status.changed),
        (Some("main"), true, true, 0)
    );
    assert!(status.pull_requests && files.is_empty());

    std::fs::write(repository.join("greet.py"), "name = 'you'\nprint(f'hello {name}')\n").unwrap();
    std::fs::write(repository.join("notes.txt"), "later\n").unwrap();
    let (status, files) = git_status(&connection, &project.id, false).await;
    assert_eq!((status.changed, status.added, status.removed), (2, 2, 1));
    assert_eq!(files, ["greet.py", "notes.txt"]);

    // One run takes the picked file from the default branch to a pull request: the agent names
    // the branch and writes the commit message and the pull request.
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let plain = Request::SetRandomBranchSuffix { enabled: false };
    assert_eq!(connection.request(&plain).await.unwrap(), Message::Ok);
    server_until(&mut list, "it says so", |server| server.branch_instructions.random_suffix == Some(false)).await;
    let whole = GitRun { paths: &["greet.py"], new_branch: true, ..run(GitAction::CommitPushPr) };
    let (stages, end) = git_run(&connection, &project.id, whole).await;
    use GitStage::{Commit, Message as Written, Pull, PullRequest, PullRequestText, Push};
    assert_eq!(stages, [Written, Commit, Push, PullRequestText, PullRequest]);
    let Message::GitDone { title, description, url, next: None } = end else { panic!("the run failed: {end:?}") };
    assert_eq!((title.as_str(), description.as_deref()), ("Created PR #7", Some("Greet with an f-string")));
    assert_eq!(url.as_deref(), Some("https://github.com/acme/app/pull/7"));
    git(&root.join("origin.git"), &["rev-parse", "--verify", "-q", "refs/heads/greet-f-string"]);
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(bin.join("fake-gh.json")).unwrap()).unwrap();
    assert_eq!(state["pulls"][0]["body"].as_str().unwrap().trim(), "Greets by name.\n\nGreet with an f-string");

    let (status, files) = git_status(&connection, &project.id, false).await;
    assert_eq!((status.branch.as_deref(), status.default, status.upstream), (Some("greet-f-string"), false, true));
    assert_eq!((status.ahead, status.ahead_of_default, files), (0, 1, vec!["notes.txt".to_string()]));
    assert_eq!(status.default_branch.as_deref(), Some("main"));
    assert_eq!(
        status.pull_request.map(|opened| (opened.number, opened.title)),
        Some((7, "Greet with an f-string".to_string()))
    );
    let Message::Projects { projects } = next(&mut list).await else { panic!("expected the projects") };
    assert_eq!(own(projects)[0].git.as_ref().map(|git| git.ahead_of_default), Some(1));

    // A message that is given is used as it is, and a commit says that a push follows.
    let (stages, end) =
        git_run(&connection, &project.id, GitRun { message: Some("Add notes"), ..run(GitAction::Commit) }).await;
    let (title, description, follows) = done(end);
    assert_eq!((stages, description.as_str(), follows), (vec![Commit], "Add notes", Some(GitAction::Push)));
    assert!(title.starts_with("Committed "), "{title}");
    let (stages, end) = git_run(&connection, &project.id, run(GitAction::Push)).await;
    let (title, description, follows) = done(end);
    assert_eq!((stages, description.as_str(), follows), (vec![Push], "Add notes", None));
    assert!(title.starts_with("Pushed ") && title.ends_with(" to origin/greet-f-string"), "{title}");

    // A commit on the remote is seen once it is fetched, and pulled.
    git(root, &["clone", "-q", "-b", "greet-f-string", "origin.git", "other"]);
    let other = root.join("other");
    std::fs::write(other.join("greet.py"), "print('hi')\n").unwrap();
    git(&other, &["commit", "-q", "-am", "Say hi"]);
    git(&other, &["push", "-q"]);
    assert_eq!(git_status(&connection, &project.id, false).await.0.behind, 0);
    // The fetch runs behind the answer.
    let mut behind = 0;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        behind = git_status(&connection, &project.id, true).await.0.behind;
        if behind == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(behind, 1);
    let (stages, end) = git_run(&connection, &project.id, run(GitAction::Pull)).await;
    assert_eq!((stages, done(end).0.as_str()), (vec![Pull], "Pulled"));
    assert_eq!(std::fs::read_to_string(repository.join("greet.py")).unwrap(), "print('hi')\n");
    assert_eq!(done(git_run(&connection, &project.id, run(GitAction::Pull)).await.1).0, "Already up to date");

    let (_, end) = git_run(&connection, &project.id, run(GitAction::Commit)).await;
    assert_eq!(end, Message::Error { message: "There is nothing to commit.".to_string() });

    // The model picked for the server writes the next message.
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let model = server.models.iter().find(|model| model.agent == Agent::Claude).unwrap().id.clone();
    assert_eq!(server.text_model, None);
    let unknown = Request::SetTextModel { model: Some("no-such-model".to_string()) };
    assert!(matches!(connection.request(&unknown).await.unwrap(), Message::Error { .. }));
    let pick = Request::SetTextModel { model: Some(model.clone()) };
    assert_eq!(connection.request(&pick).await.unwrap(), Message::Ok);
    let writer = |purpose, model: Option<&str>, effort: &str| Request::SetWriter {
        purpose,
        model: model.map(String::from),
        effort: Some(effort.to_string()),
    };
    let refused = [
        writer(WriterPurpose::Text, Some(&model), "ultracode"),
        writer(WriterPurpose::Text, Some(&model), "no-such-effort"),
        writer(WriterPurpose::Dictation, None, "low"),
    ];
    for request in refused {
        assert!(matches!(connection.request(&request).await.unwrap(), Message::Error { .. }), "{request:?}");
    }
    let low = writer(WriterPurpose::Text, Some(&model), "low");
    assert_eq!(connection.request(&low).await.unwrap(), Message::Ok);
    std::fs::write(repository.join("notes.txt"), "sooner\n").unwrap();
    let (stages, end) = git_run(&connection, &project.id, run(GitAction::Commit)).await;
    assert_eq!((stages, done(end).1.as_str()), (vec![Written, Commit], "Greet with an f-string"));
    let recorded = std::fs::read_to_string(root.join("arguments.txt")).unwrap();
    let written_by: Vec<String> = recorded.lines().last().map(|line| serde_json::from_str(line).unwrap()).unwrap();
    assert!(written_by.windows(2).any(|pair| pair[0] == "--model" && pair[1] == model), "{written_by:?}");
    assert!(written_by.windows(2).any(|pair| pair[0] == "--effort" && pair[1] == "low"), "{written_by:?}");

    // A merged pull request stays the branch's until the branch has a commit it doesn't.
    let head = git_says(&repository, &["rev-parse", "HEAD"]);
    change_pull_request(&bin, json!({"state": "MERGED", "headOid": head}));
    // The pull request is looked up again behind the answer.
    let mut merged = None;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        let (status, _) = git_status(&connection, &project.id, true).await;
        merged = status.pull_request.map(|merged| (merged.number, merged.merged));
        if merged == Some((7, true)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(merged, Some((7, true)));
    std::fs::write(repository.join("notes.txt"), "now\n").unwrap();
    git(&repository, &["commit", "-q", "-am", "Note it now"]);
    assert_eq!(git_status(&connection, &project.id, false).await.0.pull_request, None);

    // A pull request opened for a thread is that thread's own: it stays with it whatever the
    // folder's branch does, and follows what GitHub says of it, done or not.
    change_pull_request(&bin, json!({"state": "OPEN"}));
    let new_thread =
        NewThread { project_id: project.id.clone(), ..harness.new_thread(&connection, Agent::Claude).await.unwrap() };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by an f-string").await;
    finished_transcript(&connection, &thread_id).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let (_, end) =
        git_run(&connection, &project.id, GitRun { thread_id: Some(&thread_id), ..run(GitAction::CreatePr) }).await;
    assert_eq!(done(end).0, "PR #7 is already open");
    let linked = thread_where(&mut list, |thread| thread.pull_request.is_some()).await;
    assert_eq!(linked.pull_request.map(|opened| (opened.number, opened.is_open())), Some((7, true)));
    let done = ThreadChange { archived: Some(true), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, done).await, Message::Ok);
    let branch = git_says(&repository, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&repository, &["checkout", "-q", "main"]);
    change_pull_request(&bin, json!({"state": "CLOSED"}));
    let closed = thread_where(&mut list, |thread| thread.pull_request.as_ref().is_some_and(|found| found.closed)).await;
    assert_eq!(closed.id, thread_id);

    // A thread at work whose pull request is over goes on with the one its branch gets, however
    // it was opened; a done thread keeps its own.
    git(&repository, &["checkout", "-q", &branch]);
    std::fs::write(repository.join("notes.txt"), "again\n").unwrap();
    git(&repository, &["commit", "-q", "-am", "Note it again"]);
    let created = std::process::Command::new(program_in(&bin, "gh"))
        .args(["pr", "create", "--title", "Note it again", "--body", "Again"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
    let mut number = None;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        number = git_status(&connection, &project.id, false).await.0.pull_request.map(|found| found.number);
        if number == Some(8) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(number, Some(8));
    assert_eq!(thread_now(&connection, &thread_id).await.pull_request.map(|found| found.number), Some(7));
    let undone = ThreadChange { archived: Some(false), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, undone).await, Message::Ok);
    git_status(&connection, &project.id, false).await;
    let moved_on =
        thread_where(&mut list, |thread| thread.pull_request.as_ref().is_some_and(|found| found.number == 8)).await;
    assert_eq!((moved_on.id, moved_on.pull_request.map(|found| found.is_open())), (thread_id, Some(true)));
}

/// Edits the pull request with the number 7 through the server, as the tab does.
async fn pull_request_edit(
    connection: &Connection,
    project_id: &str,
    edit: PullRequestEdit,
) -> Result<(String, PullRequestDetail), String> {
    let request = Request::PullRequestEdit { project_id: project_id.to_string(), thread_id: None, number: 7, edit };
    match connection.request(&request).await.unwrap() {
        Message::PullRequestDone { title, pull_request, .. } => Ok((title, *pull_request)),
        Message::Error { message } => Err(message),
        other => panic!("expected what the edit did: {other:?}"),
    }
}

/// A repository with a remote, `greet.py` on `main` and a branch `greet` that changes it, added
/// as a project, with `scripts/fake-gh` as GitHub's `gh`.
async fn project_with_a_branch(harness: &Harness, connection: &Connection) -> (Project, PathBuf) {
    let root = harness.dir.path();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    place_program(&bin, "gh", &repo_file("scripts/fake-gh"));
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(root, &["clone", "-q", "origin.git", "repository"]);
    let repository = root.join("repository");
    std::fs::write(repository.join("greet.py"), "print('hello')\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Add the greeting"]);
    git(&repository, &["push", "-q", "-u", "origin", "main"]);
    git(&repository, &["switch", "-q", "-c", "greet"]);
    std::fs::write(repository.join("greet.py"), "print('hello you')\n").unwrap();
    git(&repository, &["commit", "-q", "-am", "Greet you"]);
    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    (projects_now(connection).await.remove(0), bin)
}

/// The text of the first message the thread's agent was given that has `wanted` in it.
async fn told(connection: &Connection, thread_id: &str, wanted: &str) -> String {
    let mut follow = open(connection, thread_id, 0).await;
    loop {
        let Message::Items { items } = next(&mut follow).await else { continue };
        for item in items {
            if let ItemKind::User { text, .. } = item.kind
                && text.contains(wanted)
            {
                return text;
            }
        }
    }
}

#[tokio::test]
async fn workflow_runs_are_listed_read_cancelled_and_run_again() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let list = |this_branch, state| Request::WorkflowRuns {
        project_id: project.id.clone(),
        thread_id: None,
        workflow: None,
        this_branch,
        state,
    };
    let Message::WorkflowRuns { total, branch, workflows, runs } =
        connection.request(&list(false, None)).await.unwrap()
    else {
        panic!("expected the runs")
    };
    assert_eq!((total, branch, workflows.len()), (7, None, 3));
    let states: Vec<(u64, RunState)> = runs[..3].iter().map(|run| (run.id, run.state)).collect();
    assert_eq!(states, [(9014, RunState::Queued), (9013, RunState::Waiting), (9012, RunState::Running)]);
    let Message::WorkflowRuns { branch, runs, .. } = connection.request(&list(true, None)).await.unwrap() else {
        panic!("expected the branch's runs")
    };
    assert_eq!((branch.as_deref(), runs.iter().map(|run| run.id).collect::<Vec<_>>()), (Some("greet"), vec![9041]));
    let Message::WorkflowRuns { runs, .. } = connection.request(&list(false, Some(RunFilter::Failure))).await.unwrap()
    else {
        panic!("expected the failed runs")
    };
    assert_eq!(runs.iter().map(|run| run.id).collect::<Vec<_>>(), vec![9041]);

    let read = Request::WorkflowRun { project_id: project.id.clone(), thread_id: None, id: 9041 };
    let Message::WorkflowRunDetail { run } = connection.request(&read).await.unwrap() else {
        panic!("expected the run")
    };
    let jobs: Vec<(&str, RunState)> = run.jobs.iter().map(|job| (job.name.as_str(), job.state)).collect();
    assert_eq!(jobs, [("test", RunState::Failure), ("lint", RunState::Success)]);
    let log = Request::JobLog { project_id: project.id.clone(), thread_id: None, job_id: run.jobs[0].id };
    let Message::JobLog { steps, log, truncated } = connection.request(&log).await.unwrap() else {
        panic!("expected the log")
    };
    assert_eq!((steps.len(), truncated), (4, false));
    assert!(log.contains("##[error]Process completed with exit code 1."));

    let act = |id, action| Request::WorkflowRunAction { project_id: project.id.clone(), thread_id: None, id, action };
    let Message::WorkflowRunDetail { run } =
        connection.request(&act(9041, WorkflowRunAction::RerunFailed)).await.unwrap()
    else {
        panic!("expected the run again")
    };
    assert_eq!((run.run.state, run.run.attempt), (RunState::Running, 2));
    let Message::WorkflowRunDetail { run } = connection.request(&act(9012, WorkflowRunAction::Cancel)).await.unwrap()
    else {
        panic!("expected the cancelled run")
    };
    assert_eq!(run.run.state, RunState::Cancelled);
    let Message::Error { message } = connection.request(&act(9012, WorkflowRunAction::Cancel)).await.unwrap() else {
        panic!("expected a refusal")
    };
    assert!(message.contains("completed"), "{message}");
}

#[tokio::test]
async fn a_pull_request_is_listed_edited_reviewed_on_its_lines_and_reacted_to() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, bin) = project_with_a_branch(&harness, &connection).await;
    let (_, end) = git_run(&connection, &project.id, run(GitAction::CreatePr)).await;
    assert_eq!(done(end).0, "Created PR #7");

    let list = Request::PullRequests { project_id: project.id.clone(), thread_id: None, state: PullRequestState::Open };
    let Message::PullRequests { pull_requests } = connection.request(&list).await.unwrap() else {
        panic!("expected the list")
    };
    let listed: Vec<(u64, &str, Option<CheckStatus>)> =
        pull_requests.iter().map(|found| (found.pull_request.number, found.head.as_str(), found.checks)).collect();
    assert_eq!(listed, [(7, "greet", Some(CheckStatus::Success))]);

    let (title, edited) =
        pull_request_edit(&connection, &project.id, PullRequestEdit::Title { title: "Greet whoever".into() })
            .await
            .unwrap();
    assert_eq!((title.as_str(), edited.pull_request.title.as_str()), ("Renamed PR #7", "Greet whoever"));
    let body = PullRequestEdit::Body { body: "Says hello **to you**.".into() };
    assert_eq!(pull_request_edit(&connection, &project.id, body).await.unwrap().1.body, "Says hello **to you**.");
    let labels = PullRequestEdit::Labels { add: vec!["bug".into()], remove: Vec::new() };
    let labelled = pull_request_edit(&connection, &project.id, labels).await.unwrap().1;
    assert_eq!(labelled.labels.iter().map(|label| label.name.as_str()).collect::<Vec<_>>(), ["bug"]);
    assert_eq!(labelled.repository_labels.len(), 3);
    let unknown = PullRequestEdit::Labels { add: vec!["nope".into()], remove: Vec::new() };
    assert!(pull_request_edit(&connection, &project.id, unknown).await.unwrap_err().contains("'nope' not found"));
    let reviewers = PullRequestEdit::Reviewers { add: vec!["ana".into()], remove: Vec::new() };
    let asked = pull_request_edit(&connection, &project.id, reviewers).await.unwrap().1;
    assert_eq!(
        asked.reviewers.iter().map(|reviewer| (reviewer.name.as_str(), reviewer.requested)).collect::<Vec<_>>(),
        [("ana", true)]
    );

    // A review with a comment on a line opens a conversation there, which is answered and resolved.
    let comment = LineComment { path: "greet.py".into(), line: 1, side: Side::Right, body: "Who is you?".into() };
    let review =
        PullRequestEdit::Review { verdict: ReviewVerdict::Comment, body: String::new(), comments: vec![comment] };
    let (title, reviewed) = pull_request_edit(&connection, &project.id, review).await.unwrap();
    assert_eq!(title, "Reviewed PR #7 with a comment");
    let thread = reviewed.threads[0].clone();
    assert_eq!((thread.path.as_str(), thread.line, thread.side), ("greet.py", Some(1), Side::Right));
    let reply = PullRequestEdit::Reply { thread: thread.id.clone(), body: "The reader".into() };
    let replied = pull_request_edit(&connection, &project.id, reply).await.unwrap().1;
    assert_eq!(replied.threads[0].comments.len(), 2);
    let resolve = PullRequestEdit::Resolve { thread: thread.id.clone(), resolved: true };
    assert!(pull_request_edit(&connection, &project.id, resolve).await.unwrap().1.threads[0].resolved);

    let subject = thread.comments[0].id.clone();
    let react = PullRequestEdit::React { subject: subject.clone(), reaction: ReactionKind::Heart, on: true };
    let (title, reacted) = pull_request_edit(&connection, &project.id, react).await.unwrap();
    assert!(title.is_empty());
    let reactions = &reacted.threads[0].comments[0].reactions;
    assert_eq!(
        reactions.iter().map(|reaction| (reaction.kind, reaction.count, reaction.mine)).collect::<Vec<_>>(),
        [(ReactionKind::Heart, 1, true)]
    );
    let unreact = PullRequestEdit::React { subject, reaction: ReactionKind::Heart, on: false };
    assert!(
        pull_request_edit(&connection, &project.id, unreact).await.unwrap().1.threads[0].comments[0]
            .reactions
            .is_empty()
    );

    let viewed = PullRequestEdit::Viewed { path: "greet.py".into(), viewed: true };
    let files = pull_request_edit(&connection, &project.id, viewed).await.unwrap().1.files;
    assert_eq!(files.iter().map(|file| (file.path.as_str(), file.viewed)).collect::<Vec<_>>(), [("greet.py", true)]);

    // A commit's changes are read by its whole name.
    let sha = reviewed
        .activity
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Commit { sha, .. } => Some(sha.clone()),
            _ => None,
        })
        .unwrap();
    let diff = Request::Diff { project_id: project.id.clone(), thread_id: None, scope: DiffScope::Commit { sha } };
    let Message::Diff { patch, .. } = connection.request(&diff).await.unwrap() else { panic!("expected the patch") };
    assert!(patch.contains("+print('hello you')"), "{patch}");
    let wrong = Request::Diff {
        project_id: project.id.clone(),
        thread_id: None,
        scope: DiffScope::Commit { sha: "x; rm".into() },
    };
    assert_eq!(connection.request(&wrong).await.unwrap(), Message::Error { message: "That isn't a commit.".into() });

    // A stack GitHub keeps it in is read with it.
    let file = bin.join("fake-gh.json");
    let mut state: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    state["stacks"] = json!([{"number": 2, "url": "api", "html_url": "https://github.com/acme/app/stacks/2", "base": {"ref": "main"},
        "pull_requests": [{"number": 7, "title": "Greet whoever", "head": {"ref": "greet"}, "state": "open", "merged_at": null}]}]);
    std::fs::write(&file, state.to_string()).unwrap();
    let read = Request::PullRequest { project_id: project.id.clone(), thread_id: None, number: 7 };
    let Message::PullRequest { pull_request } = connection.request(&read).await.unwrap() else { panic!("expected it") };
    assert_eq!(pull_request.stack.map(|stack| (stack.number, stack.layers.len())), Some((2, 1)));
}

#[tokio::test]
async fn a_linked_pull_request_is_watched_for_the_agent_until_it_merges_and_settles_the_thread() {
    let harness =
        Harness::start_with("fixtures/read-and-bash.jsonl", "0", &[("FAKE_GH_CALLS_FILE", "gh-calls.txt")]).await;
    let connection = harness.connect().await;
    let (project, bin) = project_with_a_branch(&harness, &connection).await;
    let (_, end) = git_run(&connection, &project.id, run(GitAction::CreatePr)).await;
    assert_eq!(done(end).0, "Created PR #7");
    let new_thread =
        NewThread { project_id: project.id.clone(), ..harness.new_thread(&connection, Agent::Claude).await.unwrap() };
    let thread_id = send(&connection, None, Some(new_thread), "Look around").await;
    finished_transcript(&connection, &thread_id).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;

    let settings = Request::SetPullRequestSettings {
        done_on_merge: Some(true),
        remove_merged_worktrees: None,
        clean_merged_worktrees: None,
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);
    let refused = Request::WatchPullRequest { thread_id: thread_id.clone(), watch: true };
    assert!(matches!(connection.request(&refused).await.unwrap(), Message::Error { .. }));
    let link = Request::LinkPullRequest { thread_id: thread_id.clone(), number: Some(7) };
    assert_eq!(connection.request(&link).await.unwrap(), Message::Ok);
    let linked = thread_where(&mut list, |thread| thread.pull_request.is_some()).await;
    assert_eq!(linked.pull_request.map(|found| found.number), Some(7));
    let watch = Request::WatchPullRequest { thread_id: thread_id.clone(), watch: true };
    assert_eq!(connection.request(&watch).await.unwrap(), Message::Ok);
    assert!(thread_where(&mut list, |thread| thread.watching).await.watching);

    // Once the server has looked, a comment and checks that finish are told to the agent.
    let calls = harness.dir.path().join("gh-calls.txt");
    change_pull_request(&bin, json!({"checks": [["build", "pending"]]}));
    // `gh` writes a call down with the checks it read, so this is the watch having seen them pending.
    let looked = || {
        let read = std::fs::read_to_string(&calls).unwrap_or_default();
        read.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()).any(|call| {
            let arguments = call["arguments"].as_array().cloned().unwrap_or_default();
            let has = |wanted: &str| arguments.iter().any(|argument| argument.as_str() == Some(wanted));
            has("graphql") && has("head=refs/pull/7/head") && call["checks"]["7"] == json!([["build", "pending"]])
        })
    };
    assert!(eventually(looked).await, "the server sees the checks pending");
    change_pull_request(
        &bin,
        json!({"checks": [["build", "failure"]], "comments": [{"id": "IC_99", "author": {"login": "ana"},
            "body": "Please greet by name", "createdAt": "2026-10-05T04:00:00Z", "url": "u"}]}),
    );
    let text = told(&connection, &thread_id, "changed on GitHub").await;
    assert!(text.starts_with("PR #7 (https://github.com/acme/app/pull/7) changed on GitHub:"), "{text}");
    assert!(text.contains("- Its checks finished: 1 of 1 failed: CI / build."), "{text}");
    assert!(text.contains("- ana commented: \"Please greet by name\""), "{text}");
    finished_transcript(&connection, &thread_id).await;

    // Merged, the thread is done and no longer watches.
    let merge = Request::PullRequestAction {
        project_id: project.id.clone(),
        thread_id: None,
        number: 7,
        action: PullRequestAction::Merge,
        method: Some(MergeMethod::Squash),
        text: None,
    };
    assert!(matches!(connection.request(&merge).await.unwrap(), Message::PullRequestDone { .. }));
    let merging = thread_where(&mut list, |thread| thread.git_stage.is_some()).await;
    assert_eq!(merging.git_stage, Some(GitStage::Merge));
    let settled = thread_where(&mut list, |thread| thread.archived_at.is_some()).await;
    assert!(!settled.watching && settled.pull_request.is_some_and(|found| found.merged));

    let unlink = Request::LinkPullRequest { thread_id: thread_id.clone(), number: None };
    assert_eq!(connection.request(&unlink).await.unwrap(), Message::Ok);
    assert!(thread_where(&mut list, |thread| thread.pull_request.is_none()).await.pull_request.is_none());

    let settings = Request::SetPullRequestSettings {
        done_on_merge: Some(false),
        remove_merged_worktrees: Some(true),
        clean_merged_worktrees: None,
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert!(!server.pull_request_settings.done_on_merge);
    assert_eq!(server.pull_request_settings.clean_merged_worktrees, WorktreeCleanup::Delete);
}

#[tokio::test]
async fn a_branch_a_threads_worktree_took_is_given_back_when_the_project_switches_to_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let repository = harness.dir.path().join("repository");
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: Some("ada/checkout-main".to_string()) }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    finished_transcript(&connection, &thread_id).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let worktree = PathBuf::from(&threads.iter().find(|thread| thread.id == thread_id).unwrap().cwd);

    // The agent, asked to switch to main, did so in its worktree, which now keeps the project from it.
    git(&worktree, &["switch", "-q", "main"]);
    assert_eq!(switch(&connection, &project.id, "main", false).await, Message::Ok);
    assert_eq!(git_says(&repository, &["branch", "--show-current"]), "main");
    assert_eq!(git_says(&worktree, &["branch", "--show-current"]), "ada/checkout-main");

    // A worktree that is no thread's is left alone, and named.
    let other = harness.dir.path().join("other");
    git(&repository, &["worktree", "add", "-q", other.to_str().unwrap(), "greet"]);
    let Message::Error { message } = switch(&connection, &project.id, "greet", false).await else {
        panic!("a branch another worktree holds can't be switched to")
    };
    assert!(message.contains("greet") && message.contains("other"), "{message}");
}

#[tokio::test]
async fn a_merged_worktree_is_removed_once_archived_when_nothing_in_it_is_lost() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let repository = harness.dir.path().join("repository");
    git(&repository, &["config", "user.name", "Test"]);
    git(&repository, &["config", "user.email", "test@example.com"]);
    git(&repository, &["switch", "-q", "main"]);
    let settings = Request::SetPullRequestSettings {
        done_on_merge: None,
        remove_merged_worktrees: Some(true),
        clean_merged_worktrees: None,
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);

    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    finished_transcript(&connection, &thread_id).await;
    let mut announced = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut announced).await;
    let opened = GitRun { thread_id: Some(&thread_id), ..run(GitAction::CommitPushPr) };
    let (_, end) = git_run(&connection, &project.id, opened).await;
    assert!(done(end).0.starts_with("Created PR #"));
    // The thread says what its run is at to every client, and nothing once it is over.
    let mut stages = Vec::new();
    loop {
        match next_thread(&mut announced).await.git_stage {
            Some(stage) if stages.last() != Some(&stage) => stages.push(stage),
            None if !stages.is_empty() => break,
            _ => {}
        }
    }
    use GitStage::{Commit, PullRequest, PullRequestText, Push};
    assert_eq!(stages, [GitStage::Message, Commit, Push, PullRequestText, PullRequest]);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let worktree = PathBuf::from(&threads.iter().find(|thread| thread.id == thread_id).unwrap().cwd);
    assert!(worktree.is_dir());

    let merge = Request::PullRequestAction {
        project_id: project.id.clone(),
        thread_id: Some(thread_id.clone()),
        number: 7,
        action: PullRequestAction::Merge,
        method: Some(MergeMethod::Squash),
        text: None,
    };
    assert!(matches!(connection.request(&merge).await.unwrap(), Message::PullRequestDone { .. }));
    let merged = thread_where(&mut list, |thread| thread.pull_request.as_ref().is_some_and(|found| found.merged)).await;
    assert_eq!((merged.id, merged.archived_at), (thread_id.clone(), None));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(worktree.is_dir(), "a thread that isn't archived keeps its worktree");

    archive(&connection, &thread_id).await;
    // Removed, not only moved aside, nor moved back.
    let removed = || {
        let mut list = std::process::Command::new("git");
        let listed = list.args(["worktree", "list", "--porcelain"]).current_dir(&repository).output().unwrap();
        let listed = !listed.status.success() || String::from_utf8_lossy(&listed.stdout).contains(".removed-");
        let mut siblings = std::fs::read_dir(worktree.parent().unwrap()).unwrap().flatten();
        let aside = siblings.any(|entry| entry.file_name().to_string_lossy().contains(".removed-"));
        !worktree.exists() && !listed && !aside
    };
    assert!(eventually(removed).await, "the merged worktree is still there");
    // Its branch stays, for the thread to work on again.
    let branch = git_says(&repository, &["branch", "--list", "--format=%(refname:short)"]);
    assert!(branch.lines().count() > 2, "{branch}");
}

#[tokio::test]
async fn a_message_sent_now_while_a_worktree_is_made_joins_the_turn_that_starts_in_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let setup = Request::SetProjectSetup { project_id: project.id.clone(), script: Some("sleep 1".to_string()) };
    assert_eq!(connection.request(&setup).await.unwrap(), Message::Ok);

    for agent in [Agent::Claude, Agent::Codex] {
        let new_thread = NewThread {
            agent,
            worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
            ..new_thread_in(&project, AgentAccess::Supervised).unwrap()
        };
        let thread_id = send(&connection, None, Some(new_thread), "Run greet.py").await;
        let mut transcript = Transcript::default();
        let mut follow = open(&connection, &thread_id, 0).await;

        steer(&connection, &thread_id, "Use single quotes").await;
        while transcript.queued.is_empty() {
            transcript.apply(next(&mut follow).await);
        }
        assert!(transcript.queued[0].steers);
        while !transcript.queued.is_empty() {
            transcript.apply(next(&mut follow).await);
        }
        assert_eq!(messages_and_turn_ends(&transcript), ["Run greet.py", "Use single quotes"], "the turn took it");
    }
}

#[tokio::test]
async fn a_merged_worktree_loses_only_its_build_folders_and_is_set_up_again() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let repository = harness.dir.path().join("repository");
    git(&repository, &["config", "user.name", "Test"]);
    git(&repository, &["config", "user.email", "test@example.com"]);
    git(&repository, &["switch", "-q", "main"]);
    std::fs::write(repository.join(".gitignore"), "target/\nnode_modules/\n.env\n.idea/\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Ignore what is built"]);
    git(&repository, &["push", "-q"]);
    let script = "mkdir -p node_modules && echo installed >> node_modules/installed; echo ready".to_string();
    let setup = Request::SetProjectSetup { project_id: project.id.clone(), script: Some(script) };
    assert_eq!(connection.request(&setup).await.unwrap(), Message::Ok);
    let settings = |cleanup| Request::SetPullRequestSettings {
        done_on_merge: Some(true),
        remove_merged_worktrees: None,
        clean_merged_worktrees: Some(cleanup),
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings(WorktreeCleanup::Off)).await.unwrap(), Message::Ok);

    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    finished_transcript(&connection, &thread_id).await;
    let opened = GitRun { thread_id: Some(&thread_id), ..run(GitAction::CommitPushPr) };
    let (_, end) = git_run(&connection, &project.id, opened).await;
    assert!(done(end).0.starts_with("Created PR #"));
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let worktree = PathBuf::from(&threads.iter().find(|thread| thread.id == thread_id).unwrap().cwd);
    let installed = worktree.join("node_modules/installed");
    let setups = || std::fs::read_to_string(&installed).map_or(0, |text| text.lines().count());
    assert_eq!(setups(), 1);
    // Noted after the build files go, which a turn started before it would miss.
    let set_up_due = || {
        let stored = harness.hub.store().load_threads().unwrap();
        stored
            .iter()
            .any(|stored| stored.thread.id == thread_id && stored.worktree.as_ref().is_some_and(|own| own.setup_due))
    };
    let build = || {
        std::fs::create_dir_all(worktree.join("target/debug")).unwrap();
        std::fs::write(worktree.join("target/debug/app"), "built").unwrap();
    };
    build();
    for (path, text) in [(".env", "SECRET=1"), (".idea/workspace.xml", "<x/>"), ("notes.txt", "not committed")] {
        std::fs::create_dir_all(worktree.join(path).parent().unwrap()).unwrap();
        std::fs::write(worktree.join(path), text).unwrap();
    }

    // Merged and archived while the setting is off, nothing is cleared.
    let merge = Request::PullRequestAction {
        project_id: project.id.clone(),
        thread_id: Some(thread_id.clone()),
        number: 7,
        action: PullRequestAction::Merge,
        method: Some(MergeMethod::Squash),
        text: None,
    };
    assert!(matches!(connection.request(&merge).await.unwrap(), Message::PullRequestDone { .. }));
    thread_where(&mut list, |thread| thread.id == thread_id && thread.archived_at.is_some()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(worktree.join("target").is_dir());

    // Turning it on clears the threads archived before.
    assert_eq!(connection.request(&settings(WorktreeCleanup::BuildFiles)).await.unwrap(), Message::Ok);
    assert!(eventually(|| !worktree.join("target").exists()).await, "the build files are still there");
    assert!(eventually(set_up_due).await, "the setup isn't due again");
    assert!(!worktree.join("node_modules").exists());
    for kept in [".env", ".idea/workspace.xml", "notes.txt", "greet.py"] {
        assert!(worktree.join(kept).is_file(), "{kept} was deleted");
    }

    // The next turn runs the setup script again, and the one after doesn't.
    send(&connection, Some(thread_id.clone()), None, "Look around").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(setups(), 1);
    send(&connection, Some(thread_id.clone()), None, "Look around").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(setups(), 1);

    // Archived again after it went on, it is cleared again.
    build();
    archive(&connection, &thread_id).await;
    assert!(eventually(|| !worktree.join("target").exists()).await, "the build files are still there");
    assert!(eventually(set_up_due).await, "the setup isn't due again");
    assert!(!worktree.join("node_modules").exists());
    send(&connection, Some(thread_id.clone()), None, "Look around").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(setups(), 1);
}

#[tokio::test]
async fn a_worktree_whose_agent_opened_its_pull_request_is_cleaned_up_once_it_merged() {
    let mut harness =
        Harness::start_with("fixtures/read-and-bash.jsonl", "0", &[("FAKE_GH_CALLS_FILE", "gh-calls.txt")]).await;
    let connection = harness.connect().await;
    let (project, bin) = project_with_a_branch(&harness, &connection).await;
    let repository = harness.dir.path().join("repository");
    git(&repository, &["switch", "-q", "main"]);
    std::fs::write(repository.join(".gitignore"), "target/\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Ignore what is built"]);
    git(&repository, &["push", "-q"]);
    let settings = Request::SetPullRequestSettings {
        done_on_merge: Some(true),
        remove_merged_worktrees: None,
        clean_merged_worktrees: Some(WorktreeCleanup::BuildFiles),
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    // The agent commits on a branch of its own in its worktree, pushes and opens the pull request
    // with `gh`, as the land skill does, without the git button.
    let gh = |folder: &Path, arguments: &[&str]| {
        let done =
            std::process::Command::new(program_in(&bin, "gh")).args(arguments).current_dir(folder).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    let worked = async |branch: &str| {
        let thread_id = send(&connection, None, Some(new_thread.clone()), "Greet by name").await;
        finished_transcript(&connection, &thread_id).await;
        let worktree = PathBuf::from(thread_now(&connection, &thread_id).await.cwd);
        git(&worktree, &["switch", "-q", "-c", branch]);
        std::fs::write(worktree.join("greet.py"), format!("print('hello {branch}')\n")).unwrap();
        git(&worktree, &["commit", "-q", "-am", branch]);
        git(&worktree, &["push", "-q", "-u", "origin", branch]);
        std::fs::create_dir_all(worktree.join("target/debug")).unwrap();
        std::fs::write(worktree.join("target/debug/app"), "built").unwrap();
        (thread_id, worktree)
    };

    // Archived while its pull request is open, the thread is given it, and not the side chat
    // working in the same folder, which didn't open it.
    let (thread_id, worktree) = worked("greet-by-name").await;
    let side_chat = NewThread { worktree: None, side_chat_of: Some(thread_id.clone()), ..new_thread.clone() };
    let side_chat = send(&connection, None, Some(side_chat), "Review the greeting").await;
    finished_transcript(&connection, &side_chat).await;
    assert_eq!(thread_now(&connection, &side_chat).await.cwd, worktree.to_string_lossy());
    gh(&worktree, &["pr", "create", "--title", "Greet by name", "--body", "By name"]);
    archive(&connection, &thread_id).await;
    let given = thread_where(&mut list, |thread| thread.pull_request.is_some()).await;
    assert_eq!(
        (given.id.as_str(), given.pull_request.map(|found| (found.number, found.merged))),
        (&*thread_id, Some((7, false)))
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(worktree.join("target").is_dir(), "an open pull request's worktree was cleaned up");

    // Once it merges, its build files are cleared.
    gh(&worktree, &["pr", "merge", "7", "--squash"]);
    assert!(eventually(|| !worktree.join("target").exists()).await, "the build files are still there");
    assert!(thread_now(&connection, &thread_id).await.pull_request.is_some_and(|found| found.merged));
    assert_eq!(thread_now(&connection, &side_chat).await.pull_request, None);

    // A thread archived before its agent's pull request was opened, which merged while the server
    // was stopped, is cleaned up once it starts again.
    let (thread_id, worktree) = worked("greet-loudly").await;
    // `gh` writes down the folder of each call, so this counts the server's looks for a pull
    // request in this worktree; the one on archiving has to find none.
    let (calls, folder) = (harness.dir.path().join("gh-calls.txt"), dunce::canonicalize(&worktree).unwrap());
    let looks = || {
        let read = std::fs::read_to_string(&calls).unwrap_or_default();
        let looks = read.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok());
        looks
            .filter(|call| {
                call["arguments"]
                    .as_array()
                    .is_some_and(|arguments| arguments.starts_with(&[json!("pr"), json!("view")]))
                    && call["folder"]
                        .as_str()
                        .is_some_and(|ran_in| dunce::canonicalize(ran_in).is_ok_and(|ran_in| ran_in == folder))
            })
            .count()
    };
    let looked = looks();
    archive(&connection, &thread_id).await;
    assert!(eventually(|| looks() > looked).await, "the archived thread's pull request wasn't looked up");
    harness.stop().await;
    gh(&worktree, &["pr", "create", "--title", "Greet loudly", "--body", "Loudly"]);
    gh(&worktree, &["pr", "merge", "8", "--squash"]);
    assert!(worktree.join("target").is_dir());
    harness.restart().await;
    let connection = harness.connect().await;
    assert!(eventually(|| !worktree.join("target").exists()).await, "the build files are still there");
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let given = |thread: &Thread| thread.id == thread_id && thread.pull_request.is_some();
    let merged = match threads.into_iter().find(given) {
        Some(thread) => thread,
        None => thread_where(&mut list, given).await,
    };
    assert_eq!(merged.pull_request.map(|found| (found.number, found.merged)), Some((8, true)));
}

#[tokio::test]
async fn a_pull_request_its_agent_opened_and_merged_in_a_shell_is_the_threads_after_it_left_the_branch() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    git(&harness.dir.path().join("repository"), &["switch", "-q", "main"]);
    let settings = Request::SetPullRequestSettings {
        done_on_merge: None,
        remove_merged_worktrees: Some(true),
        clean_merged_worktrees: None,
        pull_default_branch: None,
    };
    assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { .. } = next(&mut list).await else { panic!("the list starts with a welcome") };

    // Its agent renames the branch, opens the pull request with `gh` without printing its link,
    // then merges it and checks out the merged `main` in one command.
    let thread_id = send(&connection, None, Some(new_thread), "Open and merge the pull request").await;
    let merged = thread_where(&mut list, |thread| {
        thread.id == thread_id && thread.pull_request.as_ref().is_some_and(|found| found.merged)
    })
    .await;
    assert_eq!(merged.pull_request.map(|found| found.number), Some(7));
    finished_transcript(&connection, &thread_id).await;
    let worktree = PathBuf::from(&merged.cwd);
    assert_eq!(git_says(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD");

    // Detached on a commit the remote holds, nothing in it is lost.
    archive(&connection, &thread_id).await;
    assert!(eventually(|| !worktree.exists()).await, "the merged worktree is still there");
}

async fn archive(connection: &Connection, thread_id: &str) {
    let change = ThreadChange { archived: Some(true), ..Default::default() };
    let update = Request::Update { thread_id: thread_id.to_string(), change };
    assert_eq!(connection.request(&update).await.unwrap(), Message::Ok);
}

/// Whether `holds` comes to hold within `TIMEOUT`.
async fn eventually(holds: impl Fn() -> bool) -> bool {
    for _ in 0..TIMEOUT.as_millis() / 100 {
        if holds() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    holds()
}

/// Waits until the threads have their generated titles, which come behind their turns.
async fn titles_written(harness: &Harness, thread_ids: &[&str]) {
    let written = || {
        let stored = harness.hub.store().load_threads().unwrap();
        let ours = stored.iter().filter(|stored| thread_ids.contains(&stored.thread.id.as_str()));
        ours.filter(|stored| stored.title_source == TitleSource::Generated).count() == thread_ids.len()
    };
    assert!(eventually(written).await, "the titles weren't written");
}

/// Changes what `scripts/fake-gh` in `bin` says of the first pull request it opened.
fn change_pull_request(bin: &Path, change: serde_json::Value) {
    let file = bin.join("fake-gh.json");
    let mut state: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for (key, value) in change.as_object().unwrap() {
        state["pulls"][0][key] = value.clone();
    }
    std::fs::write(file, state.to_string()).unwrap();
}

fn git_says(folder: &Path, arguments: &[&str]) -> String {
    let output = std::process::Command::new("git").args(arguments).current_dir(folder).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[tokio::test]
async fn the_default_branch_is_pulled_unless_turned_off_and_only_when_nothing_of_its_own_is_there() {
    let harness =
        Harness::start_with("fixtures/read-and-bash.jsonl", "0", &[("MOTILE_FETCH_FRESH_SECONDS", "0")]).await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let root = harness.dir.path();
    let repository = root.join("repository");
    git(&repository, &["switch", "-q", "main"]);
    git(root, &["clone", "-q", "origin.git", "other"]);
    let other = root.join("other");
    let push = |subject: &str| {
        std::fs::write(other.join("notes.txt"), subject).unwrap();
        git(&other, &["add", "."]);
        git(&other, &["commit", "-q", "-m", subject]);
        git(&other, &["push", "-q"]);
    };
    let head = || git_says(&repository, &["log", "-1", "--format=%s"]);
    // Where a new worktree starts is said once the remote was fetched and the default branch pulled.
    let fetch = async || {
        let request = Request::WorktreeStart { project_id: project.id.clone(), base: "main".to_string(), fetch: true };
        assert!(matches!(connection.request(&request).await.unwrap(), Message::WorktreeStart { problem: None, .. }));
        head()
    };

    let pulls = async |on| {
        let settings = Request::SetPullRequestSettings {
            done_on_merge: None,
            remove_merged_worktrees: None,
            clean_merged_worktrees: None,
            pull_default_branch: Some(on),
        };
        assert_eq!(connection.request(&settings).await.unwrap(), Message::Ok);
    };

    push("First");
    assert_eq!(fetch().await, "First", "a new server pulls");
    pulls(false).await;
    push("Second");
    assert_eq!(fetch().await, "First");

    // Turning it on pulls at once.
    pulls(true).await;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        if head() == "Second" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(head(), "Second");

    // A change of its own keeps the folder where it is, and so does another branch.
    push("Third");
    std::fs::write(repository.join("greet.py"), "print('changed')\n").unwrap();
    assert_eq!(fetch().await, "Second");
    git(&repository, &["checkout", "-q", "--", "greet.py"]);
    assert_eq!(fetch().await, "Third");
    push("Fourth");
    git(&repository, &["switch", "-q", "greet"]);
    assert_eq!(fetch().await, "Greet you");
    assert_eq!(git_says(&repository, &["log", "-1", "--format=%s", "main"]), "Third");
}

#[tokio::test]
async fn where_a_new_worktree_starts_is_said_and_so_is_a_remote_that_cannot_be_fetched_from() {
    let harness =
        Harness::start_with("fixtures/read-and-bash.jsonl", "0", &[("MOTILE_FETCH_FRESH_SECONDS", "2")]).await;
    let connection = harness.connect().await;
    let (project, _) = project_with_a_branch(&harness, &connection).await;
    let root = harness.dir.path();
    let repository = root.join("repository");
    let start = async |fetch| {
        let request = Request::WorktreeStart { project_id: project.id.clone(), base: "main".to_string(), fetch };
        let Message::WorktreeStart { start, problem } = connection.request(&request).await.unwrap() else {
            panic!("expected where the worktree starts")
        };
        (start, problem)
    };
    // A fetch that ended lately stands for the ones asked for after it.
    let fetched = async |done: fn(&str, &Option<String>) -> bool| {
        for _ in 0..TIMEOUT.as_millis() / 100 {
            let said = start(true).await;
            if done(&said.0, &said.1) {
                return said;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        start(true).await
    };
    assert_eq!(start(true).await, ("main".to_string(), None));
    let status = Request::GitStatus { project_id: project.id.clone(), thread_id: None, fetch: true };
    assert!(matches!(connection.request(&status).await.unwrap(), Message::GitStatus { problem: None, .. }));

    // A commit on the remote is only known once fetched, and pulling it makes the local base
    // the start again.
    git(root, &["clone", "-q", "origin.git", "other"]);
    std::fs::write(root.join("other/greet.py"), "print('hi')\n").unwrap();
    git(&root.join("other"), &["commit", "-q", "-am", "Say hi"]);
    git(&root.join("other"), &["push", "-q"]);
    assert_eq!(start(false).await, ("main".to_string(), None));
    assert_eq!(fetched(|start, _| start == "origin/main").await, ("origin/main".to_string(), None));
    let update = Request::UpdateBase { project_id: project.id.clone(), base: "main".to_string() };
    let Message::WorktreeStart { start: updated, .. } = connection.request(&update).await.unwrap() else {
        panic!("expected where the worktree starts")
    };
    assert_eq!(updated, "main");
    assert_eq!(git_says(&repository, &["log", "-1", "--format=%s", "main"]), "Say hi");
    assert_eq!(start(false).await, ("main".to_string(), None));

    // A remote that is gone is said, and the thread shows it before it starts from what was
    // fetched last.
    std::fs::rename(root.join("origin.git"), root.join("gone.git")).unwrap();
    let (said, problem) = fetched(|_, problem| problem.is_some()).await;
    assert_eq!(said, "main");
    assert!(problem.is_some_and(|problem| problem.contains("origin.git")));
    let status = Request::GitStatus { project_id: project.id.clone(), thread_id: None, fetch: true };
    let mut problem = None;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        let Message::GitStatus { problem: said, .. } = connection.request(&status).await.unwrap() else {
            panic!("expected the status")
        };
        problem = said;
        if problem.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(problem.is_some_and(|problem| problem.contains("origin.git")));
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Show the screenshot").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let ItemKind::Tool { call } = &transcript.items[1].kind else { panic!("the failed fetch is shown first") };
    assert_eq!(call.input, json!({ "command": "git fetch origin main" }).to_string());
    assert_eq!(call.status, ToolStatus::Failed);
}

#[tokio::test]
async fn a_thread_works_in_a_worktree_of_its_own_on_a_branch_named_for_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let root = harness.dir.path();
    git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    git(root, &["clone", "-q", "origin.git", "repository"]);
    let repository = root.join("repository");
    git(&repository, &["config", "user.name", "Test"]);
    git(&repository, &["config", "user.email", "test@example.com"]);
    std::fs::write(repository.join("greet.py"), "print('hello')\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Add the greeting"]);
    git(&repository, &["push", "-q", "-u", "origin", "main"]);
    // The remote is a commit ahead of the project's folder.
    git(root, &["clone", "-q", "origin.git", "other"]);
    std::fs::write(root.join("other/greet.py"), "print('hi')\n").unwrap();
    git(&root.join("other"), &["commit", "-q", "-am", "Say hi"]);
    git(&root.join("other"), &["push", "-q"]);
    let latest = git_says(&root.join("other"), &["rev-parse", "HEAD"]);

    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path: path.clone() }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    let script = "echo \"$MOTILE_PROJECT\" > setup.txt; echo ready".to_string();
    let setup = Request::SetProjectSetup { project_id: project.id.clone(), script: Some(script.clone()) };
    assert_eq!(connection.request(&setup).await.unwrap(), Message::Ok);
    let instructions = Some("Start it with team/ and say what the work is.".to_string());
    let named = Request::SetBranchInstructions { instructions: instructions.clone() };
    assert_eq!(connection.request(&named).await.unwrap(), Message::Ok);

    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: Some(NewWorktree { base: "main".to_string(), branch: None }),
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Show the screenshot").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    // The agent worked in the worktree, which started from what the remote has, after the
    // project's setup script ran there. The project's folder is as it was.
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, threads, projects, .. } = next(&mut list).await else {
        panic!("the list starts with a welcome")
    };
    let worktree = PathBuf::from(&threads[0].cwd);
    assert!(worktree.starts_with(root.join("worktrees/repository")), "{worktree:?}");
    assert!(worktree.join("screenshot.png").is_file() && !repository.join("screenshot.png").exists());
    assert_eq!(std::fs::read_to_string(worktree.join("greet.py")).unwrap(), "print('hi')\n");
    assert_eq!(std::fs::read_to_string(worktree.join("setup.txt")).unwrap().trim(), path);
    let ItemKind::Tool { call } = &transcript.items[1].kind else { panic!("the setup script is shown first") };
    assert_eq!(
        (call.input.as_str(), call.output.as_deref()),
        (json!({ "command": script }).to_string().as_str(), Some("ready"))
    );
    assert_eq!(call.status, ToolStatus::Succeeded);
    assert_eq!(git_says(&repository, &["status", "--porcelain", "--branch"]), "## main...origin/main [behind 1]");
    assert_eq!(server.branch_instructions.text, instructions.clone().unwrap());

    // The writer named the branch the way the instructions say, and the server ended it with
    // random characters, as it does until it is told not to.
    assert_eq!(server.branch_instructions.random_suffix, Some(true));
    let mut worktrees = own(projects)[0].worktrees.clone();
    let branch = loop {
        if let Some(branch) = worktrees[0].branch.clone().filter(|name| name.starts_with("team/greet-f-string-")) {
            break branch;
        }
        let Message::Projects { projects } = next(&mut list).await else { continue };
        worktrees = own(projects)[0].worktrees.clone();
    };
    let branch = branch.as_str();
    let suffix = branch.trim_start_matches("team/greet-f-string-");
    assert!(suffix.len() == 4 && suffix.chars().all(|character| character.is_ascii_hexdigit()), "{branch}");
    assert_eq!((worktrees.len(), worktrees[0].path.as_str()), (1, threads[0].cwd.as_str()));
    assert_eq!(git_says(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]), branch);
    assert_eq!(
        git_says(&repository, &["rev-parse", "main", branch]),
        format!("{}\n{latest}", git_says(&repository, &["rev-parse", "main"]))
    );

    // Git works in the thread's worktree.
    let status =
        Request::GitStatus { project_id: project.id.clone(), thread_id: Some(thread_id.clone()), fetch: false };
    let Message::GitStatus { status: Some(status), files, .. } = connection.request(&status).await.unwrap() else {
        panic!("expected the status")
    };
    assert_eq!((status.branch.as_deref(), status.default, status.changed), (Some(branch), false, files.len() as u32));
    let commit = Request::GitRun {
        project_id: project.id.clone(),
        action: GitAction::Commit,
        thread_id: Some(thread_id.clone()),
        message: Some("Take a screenshot".to_string()),
        paths: Vec::new(),
        new_branch: false,
    };
    let mut follow = connection.follow(&commit).await.unwrap();
    assert_eq!(next(&mut follow).await, Message::GitProgress { stage: GitStage::Commit });
    assert!(matches!(next(&mut follow).await, Message::GitDone { .. }));
    assert_eq!(git_says(&repository, &["log", "-1", "--format=%s", branch]), "Take a screenshot");
    assert_eq!(git_says(&repository, &["log", "-1", "--format=%s", "main"]), "Add the greeting");

    // A worktree that has gone is made again on its branch for the next turn.
    // Windows deletes no folder a process works in; elsewhere the agent goes on without it.
    if cfg!(windows) {
        harness.hub.let_go_of_folder(&thread_id).await;
    }
    motile_server::platform::remove_tree(Path::new(&worktree)).await.unwrap();
    send(&connection, Some(thread_id.clone()), None, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(git_says(&worktree, &["log", "-1", "--format=%s"]), "Take a screenshot");

    // Taking the instructions back names branches the server's own way again.
    let reset = Request::SetBranchInstructions { instructions: None };
    assert_eq!(connection.request(&reset).await.unwrap(), Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert_eq!(server.branch_instructions.text, server.branch_instructions.default);
    assert!(server.branch_instructions.default.contains("fix/login-redirect"));

    // The worktree goes with its thread, and the branch stays.
    connection.request(&Request::Delete { thread_id }).await.unwrap();
    assert!(!worktree.exists());
    assert!(projects_now(&connection).await[0].worktrees.is_empty());
    assert_eq!(git_says(&repository, &["log", "-1", "--format=%s", branch]), "Take a screenshot");
}

/// The item that ends the thread's last turn and what that turn changed, once the server has read it.
async fn last_turns_changes(connection: &Connection, thread_id: &str) -> (String, TurnChanges) {
    let mut follow = open(connection, thread_id, 0).await;
    let mut transcript = Transcript::default();
    loop {
        transcript.apply(next(&mut follow).await);
        let last_turn_end = transcript.items.iter().rev().find(|item| matches!(item.kind, ItemKind::TurnEnd { .. }));
        let Some(Item { id, kind: ItemKind::TurnEnd { summary }, .. }) = last_turn_end else { continue };
        if let Some(changes) = &summary.changes {
            return (id.clone(), changes.clone());
        }
    }
}

#[tokio::test]
async fn what_a_turn_changed_is_listed_with_the_turn_and_shown_as_a_diff() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let repository = PathBuf::from(harness.folder("repository"));
    git(&repository, &["init", "-q", "-b", "main"]);
    git(&repository, &["config", "user.name", "Test"]);
    git(&repository, &["config", "user.email", "test@example.com"]);
    std::fs::write(repository.join("greet.py"), "print('hello')\n").unwrap();
    std::fs::write(repository.join(".gitignore"), "build/\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Add the greeting"]);
    // What the user left there before the turn isn't the turn's.
    std::fs::write(repository.join("mine.txt"), "mine\n").unwrap();
    std::fs::create_dir(repository.join("build")).unwrap();
    std::fs::write(repository.join("build/out.bin"), [0, 1, 2]).unwrap();

    let path = repository.to_string_lossy().into_owned();
    assert_eq!(connection.request(&Request::AddProject { path }).await.unwrap(), Message::Ok);
    let project = projects_now(&connection).await.remove(0);
    let new_thread = NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    let (turn, changes) = last_turns_changes(&connection, &thread_id).await;
    let files: Vec<_> =
        changes.files.iter().map(|file| (file.path.as_str(), file.change, file.added, file.removed)).collect();
    assert_eq!(files, [("docs/greeting.md", Change::Added, 3, 0), ("greet.py", Change::Modified, 5, 1)]);

    let diff = async |scope: DiffScope| {
        let request = Request::Diff { project_id: project.id.clone(), thread_id: Some(thread_id.clone()), scope };
        match connection.request(&request).await.unwrap() {
            Message::Diff { patch, truncated: false } => patch,
            other => panic!("expected a diff, got {other:?}"),
        }
    };
    let patch = diff(DiffScope::Turn { item_id: turn.clone() }).await;
    assert!(patch.contains("+++ b/docs/greeting.md") && patch.contains("-print('hello')"), "{patch}");
    assert!(patch.contains("+def greet(name):") && !patch.contains("mine.txt"), "{patch}");
    // What isn't committed is the turn's work and the user's, without what git ignores.
    for scope in [DiffScope::Uncommitted, DiffScope::Branch] {
        let patch = diff(scope).await;
        assert!(patch.contains("+++ b/mine.txt") && patch.contains("+++ b/greet.py"), "{patch}");
        assert!(patch.contains("+++ b/docs/greeting.md") && !patch.contains("out.bin"), "{patch}");
    }
    // Nothing of it was staged in the repository.
    assert_eq!(git_says(&repository, &["status", "--porcelain"]), "M greet.py\n?? docs/\n?? mine.txt");

    // A turn that changes nothing has no changes, whatever the user did before it.
    std::fs::write(repository.join("mine.txt"), "mine, changed\n").unwrap();
    send(&connection, Some(thread_id.clone()), None, "What is in README.md?").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.turn_ends().len(), 2);
    send(&connection, Some(thread_id.clone()), None, "Show the screenshot").await;
    let (shot_turn, changes) = last_turns_changes(&connection, &thread_id).await;
    assert_eq!(changes.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["screenshot.png"]);
    let shot_patch = diff(DiffScope::Turn { item_id: shot_turn }).await;
    let blob =
        shot_patch.lines().find_map(|line| line.strip_prefix("index 0000000000000000000000000000000000000000.."));
    let shot_blob = blob.map(|blob| blob.split(' ').next().unwrap().to_string()).expect(&shot_patch);
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.turn_ends()[1].changes, None);
    // The first turn's diff is still what it was.
    assert_eq!(diff(DiffScope::Turn { item_id: turn }).await, patch);

    // The folder's files are listed and read, and nothing outside it.
    let list = async |path: &str| {
        let request = Request::ListFiles {
            project_id: project.id.clone(),
            thread_id: Some(thread_id.clone()),
            path: path.into(),
        };
        connection.request(&request).await.unwrap()
    };
    let Message::Files { entries } = list("").await else { panic!("expected the files") };
    let listed: Vec<_> = entries.iter().map(|entry| (entry.name.as_str(), entry.folder, entry.ignored)).collect();
    assert_eq!(
        listed,
        [
            ("build", true, true),
            ("docs", true, false),
            (".gitignore", false, false),
            ("greet.py", false, false),
            ("mine.txt", false, false),
            ("screenshot.png", false, false)
        ]
    );
    let Message::Files { entries } = list("docs").await else { panic!("expected the files") };
    assert_eq!(entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["greeting.md"]);
    let shown = harness.dir.path().join("shown.png");
    let read_blob = async |path: &str, blob: Option<&str>| {
        let request = Request::ReadFile {
            project_id: project.id.clone(),
            thread_id: Some(thread_id.clone()),
            path: path.into(),
            blob: blob.map(str::to_string),
        };
        connection.file(&request, &shown, MAX_FILE_BYTES).await
    };
    let read = async |path: &str| read_blob(path, None).await;
    let (kind, size, bytes) = read("docs/greeting.md").await.unwrap();
    assert_eq!((kind, size as usize), (FileKind::Text, bytes.len()));
    assert!(String::from_utf8(bytes).unwrap().starts_with("# Greeting"));
    let (kind, size, _) = read("screenshot.png").await.unwrap();
    let screenshot = std::fs::read(repository.join("screenshot.png")).unwrap();
    assert_eq!(
        (kind, size as usize, std::fs::read(&shown).unwrap()),
        (FileKind::Image, screenshot.len(), screenshot.clone())
    );
    let (kind, _, bytes) = read("build/out.bin").await.unwrap();
    assert_eq!((kind, bytes.len()), (FileKind::Binary, 0));
    // An image a diff shows is read as git keeps it.
    std::fs::remove_file(&shown).unwrap();
    let (kind, _, _) = read_blob("screenshot.png", Some(&shot_blob)).await.unwrap();
    assert_eq!((kind, std::fs::read(&shown).unwrap()), (FileKind::Image, screenshot));
    assert!(read_blob("screenshot.png", Some("--output=x")).await.is_err());
    for refused in ["../motile.sqlite", ".git/config", "/etc/hosts", "docs"] {
        assert!(matches!(list(&format!("{refused}/..")).await, Message::Error { .. }), "{refused}");
    }
    let database = harness.dir.path().join("motile.sqlite").to_string_lossy().into_owned();
    for refused in ["../motile.sqlite", ".git/config", "docs", &database] {
        assert!(read(refused).await.is_err(), "{refused}");
    }

    // The snapshots go with their thread.
    assert!(git_says(&repository, &["for-each-ref", "refs/motile"]).contains(&thread_id));
    connection.request(&Request::Delete { thread_id }).await.unwrap();
    for _ in 0..TIMEOUT.as_millis() / 100 {
        if git_says(&repository, &["for-each-ref", "refs/motile"]).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(git_says(&repository, &["for-each-ref", "refs/motile"]), "");

    // A folder that is no repository has neither.
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let project_id = new_thread.project_id.clone();
    let thread_id = send(&connection, None, Some(new_thread), "Greet by name").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.turn_ends()[0].changes, None);
    let request = Request::Diff { project_id, thread_id: Some(thread_id), scope: DiffScope::Uncommitted };
    assert!(matches!(connection.request(&request).await.unwrap(), Message::Error { .. }));
}

async fn thread_now(connection: &Connection, thread_id: &str) -> Thread {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    threads.into_iter().find(|thread| thread.id == thread_id).expect("the thread is listed")
}

async fn projects_now(connection: &Connection) -> Vec<Project> {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    own(projects)
}

/// The projects the user added, without the server's "No project".
fn own(projects: Vec<Project>) -> Vec<Project> {
    projects.into_iter().filter(|project| !project.no_project).collect()
}

async fn icon_bytes(connection: &Connection, project_id: &str) -> Vec<u8> {
    use base64::Engine;
    let request = Request::ProjectIcon { project_id: project_id.to_string() };
    let Message::Icon { data } = connection.request(&request).await.unwrap() else { panic!("expected an icon") };
    base64::engine::general_purpose::STANDARD.decode(data).unwrap()
}

#[tokio::test]
async fn a_project_shows_the_icon_in_its_folder_until_another_is_chosen() {
    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let folder = harness.folder("project/public");
    std::fs::write(format!("{folder}/favicon.svg"), "<svg>found</svg>").unwrap();

    let project = harness.project(&connection).await;
    assert!(project.icon.as_deref().is_some_and(|icon| icon.ends_with(".svg")), "{:?}", project.icon);
    assert_eq!(icon_bytes(&connection, &project.id).await, b"<svg>found</svg>");

    // Another image on the server takes its place.
    let image = format!("{folder}/chosen.png");
    std::fs::write(&image, "png bytes").unwrap();
    let choose = Request::SetProjectIcon { project_id: project.id.clone(), path: Some(image) };
    assert_eq!(connection.request(&choose).await.unwrap(), Message::Ok);
    let chosen = projects_now(&connection).await.remove(0).icon.unwrap();
    assert!(chosen.ends_with(".png"), "{chosen}");
    assert_eq!(icon_bytes(&connection, &project.id).await, b"png bytes");

    let not_an_image = Request::SetProjectIcon { project_id: project.id.clone(), path: Some("/etc/hostname".into()) };
    assert!(matches!(connection.request(&not_an_image).await.unwrap(), Message::Error { .. }));

    // The choice is kept across a restart.
    harness.restart().await;
    let connection = harness.connect().await;
    assert_eq!(projects_now(&connection).await.remove(0).icon, Some(chosen));

    let reset = Request::SetProjectIcon { project_id: project.id.clone(), path: None };
    assert_eq!(connection.request(&reset).await.unwrap(), Message::Ok);
    assert_eq!(projects_now(&connection).await.remove(0).icon, project.icon);
}

#[tokio::test]
async fn no_project_never_takes_an_icon_from_its_threads_folders() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let no_project = no_project_of(&connection).await;
    let checkout = format!("{}/a-thread/checkout/public", no_project.path);
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(format!("{checkout}/favicon.svg"), "<svg/>").unwrap();

    let reset = Request::SetProjectIcon { project_id: no_project.id.clone(), path: None };
    assert_eq!(connection.request(&reset).await.unwrap(), Message::Ok);
    assert_eq!(no_project_of(&connection).await.icon, None);

    // Its icon is looked for again when the one it had is gone.
    let chosen = format!("{checkout}/chosen.png");
    std::fs::write(&chosen, "png").unwrap();
    let choose = Request::SetProjectIcon { project_id: no_project.id.clone(), path: Some(chosen.clone()) };
    assert_eq!(connection.request(&choose).await.unwrap(), Message::Ok);
    assert!(no_project_of(&connection).await.icon.is_some());
    std::fs::remove_file(&chosen).unwrap();
    let status = Request::GitStatus { project_id: no_project.id.clone(), thread_id: None, fetch: false };
    connection.request(&status).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(no_project_of(&connection).await.icon, None);
}

#[tokio::test]
async fn a_project_without_an_icon_has_none_until_one_appears_in_its_folder() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let project = harness.project(&connection).await;
    assert_eq!(project.icon, None);
    let request = Request::ProjectIcon { project_id: project.id.clone() };
    assert!(matches!(connection.request(&request).await.unwrap(), Message::Error { .. }));

    // It is looked for again when a client opens one of the project's threads.
    std::fs::write(format!("{}/icon.png", project.path), "png").unwrap();
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let request = Request::GitStatus { project_id: project.id.clone(), thread_id: None, fetch: false };
    connection.request(&request).await.unwrap();
    loop {
        let Message::Projects { projects } = next(&mut list).await else { continue };
        if own(projects).remove(0).icon.is_some() {
            break;
        }
    }
}

#[tokio::test]
async fn an_image_the_agent_shows_is_kept_as_it_was_and_goes_with_its_thread() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Show the screenshot").await;

    // The image arrives with the block that shows it, while the reply is still streaming.
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let showing = |item: &Item| matches!(item.kind, ItemKind::Assistant { .. }) && !item.media.is_empty();
    while !transcript.items.iter().any(showing) {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.running);
    transcript.follow_until_idle(&mut follow).await;

    let screenshot = PathBuf::from(harness.folder("project")).join("screenshot.png");
    let shown = std::fs::read(&screenshot).unwrap();
    let reply = transcript.items.iter().find(|item| showing(item)).unwrap();
    assert!(matches!(&reply.kind, ItemKind::Assistant { text } if text.ends_with("The header is in place.")));
    let [media] = &reply.media[..] else { panic!("the reply shows one image: {:?}", reply.media) };
    // On a Mac the temporary folder is reached through a link, which the agent's paths have resolved.
    assert_eq!(
        (std::fs::canonicalize(&media.src).unwrap(), media.video),
        (std::fs::canonicalize(&screenshot).unwrap(), false)
    );
    assert_eq!((media.width, media.height, media.size), (Some(960), Some(600), shown.len() as u64));

    // The image the agent read is kept with its Read too, by the file's name, and stored once.
    let read =
        transcript.items.iter().find(|item| matches!(&item.kind, ItemKind::Tool { call } if call.name == "Read"));
    let [seen] = &read.unwrap().media[..] else { panic!("the Read shows one image: {read:?}") };
    assert_eq!(
        (seen.id.as_str(), std::fs::canonicalize(&seen.src).unwrap()),
        (media.id.as_str(), std::fs::canonicalize(&screenshot).unwrap())
    );

    // The agent's file changes; the thread still shows what it showed.
    std::fs::write(&screenshot, "something else").unwrap();
    let fetched = harness.dir.path().join("fetched.png");
    let mut progress = Vec::new();
    connection.media(&media.id, &fetched, |received, size| progress.push((received, size))).await.unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), shown);
    assert_eq!(progress.last(), Some(&(media.size, media.size)));
    assert_eq!(finished_transcript(&connection, &thread_id).await.items, transcript.items);

    let nowhere = connection.media("../motile.sqlite", &fetched, |_, _| {}).await;
    assert!(nowhere.is_err());

    let kept = harness.dir.path().join("media").join(&media.id);
    assert!(kept.is_file());
    let delete = Request::Delete { thread_id: thread_id.clone() };
    assert_eq!(connection.request(&delete).await.unwrap(), Message::Ok);
    assert!(!kept.exists());
}

#[tokio::test]
async fn an_image_the_agent_sends_mid_turn_is_kept_with_its_message() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Send the screenshot along the way").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let sent = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Tool { call } => call.sent_to_user().map(|message| (item, call, message)),
        _ => None,
    });
    let Some((item, call, message)) = sent else { panic!("the agent sent a message: {:?}", transcript.items) };
    assert!(message.starts_with("The landing page as it looks now:"));
    assert_eq!(call.output.as_deref(), Some("Shown to the user."));
    let screenshot = PathBuf::from(harness.folder("project")).join("screenshot.png");
    let [media] = &item.media[..] else { panic!("the message shows one image: {:?}", item.media) };
    assert_eq!(std::fs::canonicalize(&media.src).unwrap(), std::fs::canonicalize(&screenshot).unwrap());
    assert_eq!((media.width, media.height), (Some(960), Some(600)));
}

/// The thread's highlights, each with the id of its item.
async fn highlights_of(connection: &Connection, thread_id: &str) -> Vec<(String, Highlight)> {
    let (items, ..) = highlights_page(connection, thread_id, None, 100).await;
    let highlights = |item: Item| item.highlights.into_iter().map(move |highlight| (item.id.clone(), highlight));
    items.into_iter().flat_map(highlights).collect()
}

async fn highlights_page(
    connection: &Connection,
    thread_id: &str,
    before: Option<HighlightAt>,
    count: u32,
) -> (Vec<Item>, u32, Option<HighlightAt>) {
    let request = Request::ThreadHighlights { thread_id: thread_id.to_string(), before, count };
    let answer = connection.request(&request).await.unwrap();
    let Message::ThreadHighlights { items, total, end, .. } = answer else { panic!("no highlights") };
    (items, total, end)
}

/// What is highlighted, as it is written in the item's message.
fn highlighted(items: &[Item], (item_id, highlight): &(String, Highlight)) -> String {
    let message = items.iter().find(|item| item.id == *item_id).and_then(|item| item.message().map(|m| m.into_owned()));
    message.unwrap()[highlight.start as usize..highlight.end as usize].to_string()
}

/// Has the fake agent call `highlight_for_user` with `asked`, and gives what it answered.
async fn highlight_with(connection: &Connection, thread_id: &str, asked: serde_json::Value) -> serde_json::Value {
    // Escaped, so that the message that asks doesn't read like the passage.
    let escaped = |text: &str| text.chars().map(|c| format!("\\u{:04x}", c as u32)).collect::<String>();
    let mut fields = Vec::new();
    for (key, value) in asked.as_object().unwrap() {
        let value = value.as_str().map_or_else(|| value.to_string(), |text| format!("\"{}\"", escaped(text)));
        fields.push(format!("\"{key}\": {value}"));
    }
    let answers = |transcript: &Transcript| -> Vec<serde_json::Value> {
        let answers = transcript.items.iter().filter_map(|item| match &item.kind {
            ItemKind::Assistant { text } => text.strip_prefix("The tool says: "),
            _ => None,
        });
        answers.map(|answer| serde_json::from_str(answer).unwrap()).collect()
    };
    let known = answers(&finished_transcript(connection, thread_id).await).len();
    let text = format!("Highlight with {{{}}}", fields.join(", "));
    send(connection, Some(thread_id.to_string()), None, &text).await;
    let transcript = transcript_once(connection, thread_id, |transcript| answers(transcript).len() > known).await;
    answers(&transcript).pop().unwrap()
}

#[tokio::test]
async fn what_an_agent_highlights_in_its_last_reply_is_listed_and_alerts_in_place_of_the_turns_end() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let thread_id = send(&connection, None, new_thread, "Deploy it, then highlight the version").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let highlights = highlights_of(&connection, &thread_id).await;
    let [(item_id, highlight)] = &highlights[..] else { panic!("one highlight is kept: {highlights:?}") };
    let words = "All three services run 1.4.2 now, and the health checks pass";
    assert_eq!(highlighted(&transcript.items, &highlights[0]), words.replace("1.4.2", "**1.4.2**"));
    let Actor::Agent { thread_id: by, agent: Agent::Claude, .. } = &highlight.by else { panic!("{:?}", highlight.by) };
    assert_eq!(*by, thread_id);
    let item = transcript.items.iter().find(|item| item.id == *item_id).unwrap();
    assert_eq!(item.highlights, std::slice::from_ref(highlight));
    assert!(matches!(&item.kind, ItemKind::Assistant { text } if text.starts_with("All three")), "in the reply");

    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!((alert.thread_id.as_str(), alert.kind), (thread_id.as_str(), AlertKind::Highlight));
    assert_eq!(alert.body, format!("Highlighted for you · {words}"));
    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!((alert.kind, alert.after_highlight), (AlertKind::Finished, true));

    let remove = Request::RemoveHighlight {
        thread_id: thread_id.clone(),
        item_id: item_id.clone(),
        highlight_id: highlight.id.clone(),
    };
    assert_eq!(connection.request(&remove).await.unwrap(), Message::Ok);
    assert!(highlights_of(&connection, &thread_id).await.is_empty());

    send(&connection, Some(thread_id.clone()), None, "Deploy it again, then highlight the version").await;
    let again = async {
        loop {
            let highlights = highlights_of(&connection, &thread_id).await;
            if let [(item_id, _)] = &highlights[..] {
                return item_id.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let again = tokio::time::timeout(Duration::from_secs(20), again).await.expect("a highlight");
    assert_ne!(again, *item_id, "in the new reply, though the first one says the same");
}

#[tokio::test]
async fn a_highlight_says_which_of_the_threads_agents_made_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Highlight the version").await;
    finished_transcript(&connection, &thread_id).await;
    let highlights = highlights_of(&connection, &thread_id).await;
    let [(_, highlight)] = &highlights[..] else { panic!("one highlight is kept: {highlights:?}") };
    assert!(matches!(&highlight.by, Actor::Agent { agent: Agent::Codex, .. }), "{:?}", highlight.by);
}

#[tokio::test]
async fn what_an_agent_highlights_of_what_it_said_is_highlighted_where_it_said_it() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "If staging needs me, highlight it").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let highlights = highlights_of(&connection, &thread_id).await;
    let [(item_id, _)] = &highlights[..] else { panic!("one highlight is kept: {highlights:?}") };
    let item = transcript.items.iter().find(|item| item.id == *item_id).unwrap();
    assert!(matches!(&item.kind, ItemKind::Assistant { text } if text.starts_with("The staging database")));
}

#[tokio::test]
async fn words_the_user_highlights_are_kept_once_grow_and_a_fork_keeps_its_own() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let mine = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::User { .. })).unwrap();
    let add = |id: &str, (start, end): (u32, u32), replaces: &[&str]| Request::AddHighlight {
        thread_id: thread_id.clone(),
        item_id: mine.id.clone(),
        highlight_id: id.into(),
        start,
        end,
        replaces: replaces.iter().map(|id| id.to_string()).collect(),
    };
    for nothing in [(9, 10), (5, 5), (4, 900)] {
        let answer = connection.request(&add("a", nothing, &[])).await;
        assert!(matches!(answer, Ok(Message::Error { .. }) | Err(_)), "there is nothing to highlight at {nothing:?}");
    }
    for _ in 0..2 {
        assert_eq!(connection.request(&add("a", (10, 18), &[])).await.unwrap(), Message::Ok);
    }
    let kept = highlights_of(&connection, &thread_id).await;
    let [(item_id, highlight)] = &kept[..] else { panic!("one highlight is kept: {kept:?}") };
    assert_eq!((item_id.as_str(), highlight.start, highlight.end), (mine.id.as_str(), 10, 18));
    assert!(matches!(highlight.by, Actor::User { .. }), "{:?}", highlight.by);

    assert_eq!(connection.request(&add("b", (10, 22), &["a"])).await.unwrap(), Message::Ok);
    let grown = highlights_of(&connection, &thread_id).await;
    let [(_, highlight)] = &grown[..] else { panic!("it grew into one: {grown:?}") };
    assert_eq!((highlight.id.as_str(), highlight.start, highlight.end), ("b", 10, 22));

    let fork = fork(&connection, &thread_id, None).await;
    assert_eq!(highlights_of(&connection, &fork).await, grown, "a fork has those of what it was forked from");
    let remove =
        Request::RemoveHighlight { thread_id: fork.clone(), item_id: mine.id.clone(), highlight_id: "b".into() };
    assert_eq!(connection.request(&remove).await.unwrap(), Message::Ok);
    assert!(highlights_of(&connection, &fork).await.is_empty());
    assert_eq!(highlights_of(&connection, &thread_id).await, grown, "removed in the fork alone");
}

#[tokio::test]
async fn an_agent_lists_the_highlights_of_every_thread_or_of_one() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let first = send(&connection, None, new_thread, "Highlight the version").await;
    finished_transcript(&connection, &first).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let second = send(&connection, None, new_thread, "What does the note say?").await;
    let transcript = finished_transcript(&connection, &second).await;
    let mine = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::User { .. })).unwrap();
    let add = Request::AddHighlight {
        thread_id: second.clone(),
        item_id: mine.id.clone(),
        highlight_id: "note".into(),
        start: 10,
        end: 18,
        replaces: Vec::new(),
    };
    assert_eq!(connection.request(&add).await.unwrap(), Message::Ok);
    let fork = fork(&connection, &second, None).await;
    let archive = ThreadChange { archived: Some(true), ..ThreadChange::default() };
    harness.hub.update(&first, archive, Actor::Unknown).await.unwrap();

    let caller = Caller::local(second.clone());
    let list = async |arguments| harness.hub.run_tool(&caller, "list_highlights", arguments).await.unwrap();
    let all = list(json!({})).await;
    let found: Vec<_> = all["highlights"].as_array().unwrap().iter().map(|h| (&h["thread_id"], &h["by"])).collect();
    assert_eq!(found, [(&json!(second), &json!("user")), (&json!(first), &json!("agent"))], "a fork's once");
    assert_eq!(all["highlights"][0]["item_id"], json!(mine.id));
    let archived = |id: &str| {
        let thread = all["threads"].as_array().unwrap().iter().find(|thread| thread["id"] == id);
        thread.unwrap()["archived"].clone()
    };
    assert_eq!((archived(&first), archived(&second)), (json!(true), json!(false)));

    let passage = |listed: &serde_json::Value| {
        assert_eq!(listed["total"], 1, "{listed}");
        listed["highlights"][0]["passage"].as_str().unwrap().to_string()
    };
    assert_eq!(passage(&list(json!({"thread_id": "current"})).await), "the note");
    assert_eq!(passage(&list(json!({"thread_id": fork})).await), "the note", "a fork has what it was forked with");
    assert!(passage(&list(json!({"thread_id": first[..8]})).await).starts_with("All three services run 1.4.2"));
    assert_eq!(passage(&list(json!({"query": "note"})).await), "the note");
    assert_eq!(list(json!({"project": "project"})).await["total"], 2);
}

#[tokio::test]
async fn an_agent_highlights_any_message_it_can_name() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "The **launch** is on Friday, tell nobody").await;
    finished_transcript(&connection, &thread_id).await;

    let answer = highlight_with(&connection, &thread_id, json!({"start": "The **launch**", "end": "Friday"})).await;
    assert_eq!(answer["passage"], "The **launch** is on Friday", "the user's message reads as it was written");
    let answer = highlight_with(&connection, &thread_id, json!({"start": "It is up"})).await;
    let told = answer["error"].as_str().expect("it is in several places");
    assert!(told.starts_with("Several places read like that") && told.contains("match 2, by the agent"), "{told}");
    let item_id = told.split("item_id ").nth(2).unwrap().split(',').next().unwrap();
    let asked = json!({"start": "It is up", "item_id": item_id, "match": 2});
    assert_eq!(highlight_with(&connection, &thread_id, asked).await["item_id"], item_id);
    let answer = highlight_with(&connection, &thread_id, json!({"start": "Nobody said this"})).await;
    assert!(answer["error"].as_str().unwrap().starts_with("No message reads like that"), "{answer}");

    let transcript = finished_transcript(&connection, &thread_id).await;
    let kept = highlights_of(&connection, &thread_id).await;
    let mut words: Vec<(String, u32)> =
        kept.iter().map(|kept| (highlighted(&transcript.items, kept), kept.1.start)).collect();
    words.sort();
    assert_eq!(words, [("It is up".to_string(), 10), ("The **launch** is on Friday".to_string(), 0)]);

    let (first, total, end) = highlights_page(&connection, &thread_id, None, 1).await;
    assert_eq!((first.len(), first[0].id.as_str(), total), (1, item_id, 2), "the latest first");
    let (second, _, end) = highlights_page(&connection, &thread_id, Some(end.unwrap()), 1).await;
    assert_eq!((second[0].id.as_str(), end), (transcript.items[0].id.as_str(), None));

    let other = harness.new_thread(&connection, Agent::Claude).await;
    let other = send(&connection, None, other, "What does the note say?").await;
    finished_transcript(&connection, &other).await;
    let asked = json!({"start": "tell nobody", "thread_id": thread_id});
    assert_eq!(highlight_with(&connection, &other, asked).await["status"], "highlighted");
    let kept = highlights_of(&connection, &thread_id).await;
    let by_other = |by: &Actor| matches!(by, Actor::Agent { thread_id, .. } if *thread_id == other);
    assert_eq!(kept.iter().filter(|(_, highlight)| by_other(&highlight.by)).count(), 1, "from the other thread");
}

#[tokio::test]
async fn a_highlight_in_a_group_chat_is_the_members_who_made_it() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    let group = create_group(&connection, &[&scout, &ledger]).await;
    send(&connection, Some(group.chat_id.clone()), None, "Highlight the version").await;
    group_rested_after(&mut list, None).await;

    let transcript = finished_transcript(&connection, &group.chat_id).await;
    let kept = highlights_of(&connection, &group.chat_id).await;
    let [(item_id, highlight)] = &kept[..] else { panic!("one highlight is kept: {kept:?}") };
    assert!(matches!(&highlight.by, Actor::Bot { bot_id, .. } if *bot_id == scout.id), "{:?}", highlight.by);
    let said = transcript.items.iter().find(|item| item.id == *item_id).unwrap();
    assert!(matches!(&said.actor, Actor::Bot { bot_id, .. } if *bot_id == scout.id), "in Scout's own message");
}

#[tokio::test]
async fn what_an_agent_never_goes_on_to_write_is_not_highlighted() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What does the note say?").await;
    finished_transcript(&connection, &thread_id).await;
    let asked = json!({"start": "It is up, and", "where": "upcoming"});
    assert_eq!(highlight_with(&connection, &thread_id, asked).await["status"], "pending");
    highlight_with(&connection, &thread_id, json!({"start": "Nobody said this"})).await;
    assert!(highlights_of(&connection, &thread_id).await.is_empty(), "said before it asked, and in a later turn");
}

#[tokio::test]
async fn a_file_the_agent_sends_is_kept_to_download() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Send the report").await;
    let transcript = finished_transcript(&connection, &thread_id).await;

    let report = std::fs::read(PathBuf::from(harness.folder("project")).join("signups.csv")).unwrap();
    let reply = transcript.items.iter().find(|item| !item.media.is_empty()).unwrap();
    let [media] = &reply.media[..] else { panic!("the reply sends one file: {:?}", reply.media) };
    assert_eq!((media.file, media.video, media.size), (true, false, report.len() as u64));
    assert!(media.id.ends_with(".csv"));

    let fetched = harness.dir.path().join("fetched.csv");
    connection.media(&media.id, &fetched, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), report);
}

#[tokio::test]
async fn a_reply_holds_the_files_it_points_at_where_they_are_and_a_client_reads_them() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    std::fs::write(Path::new(&harness.folder("project")).join("greet.py"), "print('hi')\n").unwrap();
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let project_id = new_thread.as_ref().unwrap().project_id.clone();
    let thread_id = send(&connection, None, new_thread, "Point at the files").await;
    // The bare name is searched for once the turn has ended.
    let mut reply = None;
    for _ in 0..TIMEOUT.as_millis() / 100 {
        let transcript = finished_transcript(&connection, &thread_id).await;
        let found = transcript.items.into_iter().find(|item| matches!(item.kind, ItemKind::Assistant { .. }));
        if found.as_ref().is_some_and(|reply| reply.files.iter().any(|file| file.named == "style.py")) {
            reply = found;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let reply = reply.expect("the reply holds the files it points at");
    let files: Vec<(&str, &str)> = reply.files.iter().map(|file| (file.named.as_str(), file.path.as_str())).collect();
    let [inside @ .., ("src/greeting/style.py", guide), ("style.py", searched)] = &files[..] else {
        panic!("the style guide is found: {files:?}")
    };
    let [
        ("lib/greeting.py", "lib/greeting.py"),
        ("lib/__init__.py", "lib/__init__.py"),
        (absolute, "lib/greeting.py"),
        ("greet.py", "greet.py"),
    ] = inside
    else {
        panic!("the files of the project are found where they are: {inside:?}")
    };
    assert!(paths::is_absolute(absolute) && Path::new(absolute).ends_with("project/lib/greeting.py"), "{absolute}");
    let guide_file = "fake-agent-style-guide/src/greeting/style.py";
    assert!(paths::is_absolute(guide) && Path::new(guide).ends_with(guide_file), "{guide}");
    assert_eq!(searched, guide);

    let shown = harness.dir.path().join("shown.py");
    let read = async |path: &str| {
        let request = Request::ReadFile {
            project_id: project_id.clone(),
            thread_id: Some(thread_id.clone()),
            path: path.into(),
            blob: None,
        };
        connection.file(&request, &shown, MAX_FILE_BYTES).await
    };
    let (kind, _, bytes) = read(guide).await.unwrap();
    assert_eq!(kind, FileKind::Text);
    assert!(String::from_utf8(bytes).unwrap().contains("def shout"));
    let database = harness.dir.path().join("motile.sqlite");
    assert!(read(&database.to_string_lossy()).await.is_err());
}

#[tokio::test]
async fn attached_files_are_kept_in_the_message_and_go_with_its_thread() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let local = harness.dir.path().join("local");
    std::fs::create_dir_all(&local).unwrap();
    // The start of a PNG that is 640 by 400; enough to read its size from.
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.extend([0, 0, 2, 128, 0, 0, 1, 144, 8, 6, 0, 0, 0, 0, 0, 0, 0]);
    for (name, bytes) in [("shot.png", &png[..]), ("demo.mov", b"a video"), ("notes.txt", b"notes")] {
        std::fs::write(local.join(name), bytes).unwrap();
    }

    let mut progress = Vec::new();
    let (shot, shot_id) =
        connection.upload(&local.join("shot.png"), None, |sent, size| progress.push((sent, size))).await.unwrap();
    assert_eq!(progress.last(), Some(&(png.len() as u64, png.len() as u64)));
    let (video, video_id) = connection.upload(&local.join("demo.mov"), None, |_, _| {}).await.unwrap();
    let (poster, poster_id) = connection.upload(&local.join("shot.png"), Some(video.clone()), |_, _| {}).await.unwrap();
    let (notes, notes_id) = connection.upload(&local.join("notes.txt"), None, |_, _| {}).await.unwrap();
    let (unsent, _) = connection.upload(&local.join("notes.txt"), None, |_, _| {}).await.unwrap();
    assert_eq!(notes_id, None);

    let attachments = vec![shot.clone(), video.clone(), notes.clone()];
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let request = Request::Send {
        thread_id: None,
        new_thread: new_thread.map(Box::new),
        text: "Look".to_string(),
        attachments,
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let Message::Sent { thread_id } = connection.request(&request).await.unwrap() else { panic!("not sent") };
    let transcript = finished_transcript(&connection, &thread_id).await;

    // The client that sent the files named their contents the way the server did.
    let message = &transcript.items[0];
    let shown: Vec<_> =
        message.media[..2].iter().map(|media| (media.src.as_str(), Some(&media.id), media.poster.as_ref())).collect();
    assert_eq!(
        shown,
        vec![(shot.as_str(), shot_id.as_ref(), None), (video.as_str(), video_id.as_ref(), poster_id.as_ref())]
    );
    assert_eq!((message.media[1].width, message.media[1].height), (Some(640), Some(400)));

    // Any other file is kept for the user to download again.
    let [.., kept_notes] = &message.media[..] else { panic!("no media") };
    assert_eq!((kept_notes.src.as_str(), kept_notes.file, kept_notes.size), (notes.as_str(), true, 5));
    let fetched = harness.dir.path().join("fetched.txt");
    connection.media(&kept_notes.id, &fetched, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), b"notes");

    let gone = Request::Send {
        thread_id: None,
        new_thread: None,
        text: String::new(),
        attachments: vec![poster.clone() + "x"],
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    assert!(matches!(connection.request(&gone).await.unwrap(), Message::Error { .. }));

    let kept = harness.dir.path().join("media").join(shot_id.unwrap());
    assert!(kept.is_file());
    let delete = Request::Delete { thread_id: thread_id.clone() };
    assert_eq!(connection.request(&delete).await.unwrap(), Message::Ok);
    assert!(!kept.exists());
    for path in [&shot, &video, &poster, &notes] {
        assert!(!Path::new(path).exists(), "{path} went with its thread");
    }
    assert!(Path::new(&unsent).exists(), "a file that was never sent waits for its message");
}

#[tokio::test]
async fn a_file_attached_before_files_were_kept_is_kept_once_the_server_starts() {
    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let notes = harness.dir.path().join("notes.txt");
    std::fs::write(&notes, b"notes").unwrap();
    let (uploaded, _) = connection.upload(&notes, None, |_, _| {}).await.unwrap();
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let request = Request::Send {
        thread_id: None,
        new_thread: new_thread.map(Box::new),
        text: "Look".to_string(),
        attachments: vec![uploaded.clone()],
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let Message::Sent { thread_id } = connection.request(&request).await.unwrap() else { panic!("not sent") };
    let sent = finished_transcript(&connection, &thread_id).await.items.remove(0);

    // The message as a server that kept only images and videos left it.
    let store = Store::open(&harness.dir.path().join("motile.sqlite")).unwrap();
    let mut earlier = store.item(&thread_id, &sent.id).unwrap().unwrap();
    earlier.media.clear();
    store.save_item(&thread_id, &earlier).unwrap();
    harness.restart().await;
    harness.hub.keep_earlier_attachments();

    let connection = harness.connect().await;
    let mut follow = open(&connection, &thread_id, 0).await;
    let mut transcript = Transcript::default();
    while transcript.items.first().is_none_or(|message| message.media.is_empty()) {
        transcript.apply(next(&mut follow).await);
    }
    let message = &transcript.items[0];
    assert!(message.rev > earlier.rev, "clients that have the message are sent it again");
    let [kept] = &message.media[..] else { panic!("one file is kept: {:?}", message.media) };
    assert_eq!((kept.src.as_str(), kept.file), (uploaded.as_str(), true));
    let fetched = harness.dir.path().join("fetched.txt");
    connection.media(&kept.id, &fetched, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), b"notes");
}

async fn usage(connection: &Connection, agent: Agent, writing: bool) -> Vec<UsageBucket> {
    let request =
        Request::Usage { since: 0.0, until: f64::MAX, bucket_secs: 86400, utc_offset_secs: 3600, removed: Vec::new() };
    let Message::Usage { buckets, .. } = connection.request(&request).await.unwrap() else { panic!("no usage came") };
    buckets.into_iter().filter(|bucket| bucket.agent == agent && bucket.writing == writing).collect()
}

/// What the agent's turns spent.
async fn spent(connection: &Connection, agent: Agent) -> Vec<UsageBucket> {
    usage(connection, agent, false).await
}

/// What writing titles, branch names, commit messages and pull requests took, once some did.
async fn written(connection: &Connection, agent: Agent) -> Vec<UsageBucket> {
    for _ in 0..TIMEOUT.as_millis() / 50 {
        let written = usage(connection, agent, true).await;
        if !written.is_empty() {
            return written;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("nothing was written")
}

#[tokio::test]
async fn the_agents_say_what_their_accounts_have_used_of_their_plans() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let Message::Limits { agents, .. } = connection.request(&Request::Limits).await.unwrap() else {
        panic!("no limits came")
    };
    let [claude, codex] = &agents[..] else { panic!("both agents answered") };
    let windows = |limits: &AgentLimits| -> Vec<(String, f64, bool)> {
        limits.windows.iter().map(|window| (window.label.clone(), window.used_percent, window.warning)).collect()
    };
    assert_eq!(
        (claude.agent, claude.account.as_deref(), claude.plan.as_deref()),
        (Agent::Claude, Some("demo@motile.app"), Some("Max"))
    );
    let expected = [("Session", 34.0, false), ("Weekly", 61.0, false), ("Weekly · Fable", 82.0, true)];
    assert_eq!(windows(claude), expected.map(|(label, used, warning)| (label.to_string(), used, warning)));
    assert_eq!((codex.agent, codex.plan.as_deref()), (Agent::Codex, Some("Pro")));
    let resets: Vec<_> = codex.resets.iter().map(|reset| (reset.id.as_str(), reset.left, reset.usable)).collect();
    assert_eq!(resets, [("credit-1", 1, true)]);
    assert_eq!(windows(codex), [("Session".to_string(), 12.0, false), ("Weekly".to_string(), 48.0, false)]);
    assert!(codex.windows.iter().all(|window| window.resets_at.is_some_and(|at| at > motile_protocol::now())));
}

#[tokio::test]
async fn what_the_agents_spend_is_kept_by_model_and_counted_once() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let project_id = new_thread.project_id.clone();
    let thread_id = send(&connection, None, Some(new_thread), "Read greet.py and run it").await;
    let first = finished_transcript(&connection, &thread_id).await;

    let [claude] = &spent(&connection, Agent::Claude).await[..] else { panic!("one model in one project spent") };
    assert_eq!((claude.model.as_str(), &claude.project_id), ("claude-haiku-4-5-20251001", &project_id));
    assert_eq!(claude.tokens, Tokens { input: 932, cache_read: 35573, cache_write: 8487, output: 261 });
    assert_eq!((claude.cost_usd, claude.costs), (Some(0.022768299999999995), None));
    assert_eq!(claude.start % 86400.0, 82800.0, "a day starts at the midnight of the client's clock");
    assert_eq!(first.turn_ends()[0].cost_usd, claude.cost_usd);

    // The session reports what it has spent since it began, which the replay never adds to.
    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    let second = finished_transcript(&connection, &thread_id).await;
    assert_eq!(second.turn_ends()[1].cost_usd, None);
    assert_eq!(spent(&connection, Agent::Claude).await, vec![claude.clone()]);

    let new_thread = NewThread { agent: Agent::Codex, ..harness.new_thread(&connection, Agent::Claude).await.unwrap() };
    let codex_thread = send(&connection, None, Some(new_thread), "Long reply with a lot of code").await;
    finished_transcript(&connection, &codex_thread).await;
    send(&connection, Some(codex_thread.clone()), None, "Long reply with a lot of code").await;
    finished_transcript(&connection, &codex_thread).await;

    let [codex] = &spent(&connection, Agent::Codex).await[..] else { panic!("one model in one project spent") };
    let twice = Tokens { input: 2 * 2512, cache_read: 2 * 12288, cache_write: 0, output: 2 * 240 };
    assert_eq!((codex.model.as_str(), codex.tokens, codex.cost_usd), ("gpt-fake", twice, None));

    // Each thread's title was written by its agent's automatic model, which is kept apart.
    let [title] = &written(&connection, Agent::Claude).await[..] else { panic!("one model wrote for Claude") };
    assert_eq!((title.model.as_str(), &title.project_id), ("claude-sonnet-5-5", &project_id));
    assert_eq!(title.tokens, Tokens { input: 19, cache_read: 7279, cache_write: 0, output: 120 });
    assert_eq!(title.cost_usd, Some(0.0013));
    let [title] = &written(&connection, Agent::Codex).await[..] else { panic!("one model wrote for Codex") };
    assert_eq!(title.model, "gpt-6.1-sol");
    assert_eq!(title.tokens, Tokens { input: 2211, cache_read: 12000, cache_write: 0, output: 19 });

    assert_eq!(connection.request(&Request::Delete { thread_id }).await.unwrap(), Message::Ok);
    assert_eq!(spent(&connection, Agent::Claude).await, vec![claude.clone()], "it was spent all the same");
}

#[tokio::test]
async fn a_title_is_written_by_the_agents_default_when_its_automatic_model_is_refused() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    for agent in [Agent::Claude, Agent::Codex, Agent::Antigravity] {
        let new_thread = NewThread { agent, ..harness.new_thread(&connection, Agent::Claude).await.unwrap() };
        let thread_id = send(&connection, None, Some(new_thread), "Lose the model that writes").await;
        thread_where(&mut list, |thread| thread.id == thread_id && thread.title == "Written by the Default Model")
            .await;
    }
}

/// Stands in for GitHub: it knows one pull request.
const FAKE_GH_SUBJECT: &str = r#"#!/bin/sh
case "$1 $2" in
"api repos/acme/app/issues/7") echo '{"title":"Stream Replies in Finished Blocks","body":"Passes a reply on in blocks."}' ;;
*) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
esac
"#;

#[tokio::test]
async fn a_thread_about_a_linked_pull_request_is_titled_after_what_that_is_about() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let bin = harness.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    place_sh(&bin, "gh", FAKE_GH_SUBJECT);
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;

    let message = "Take over https://github.com/acme/app/pull/7 and https://github.com/acme/app/issues/9.";
    send(&connection, None, new_thread, message).await;

    thread_where(&mut list, |thread| thread.title == "Stream Replies in Finished Blocks").await;
}

#[tokio::test]
async fn a_thread_without_a_project_works_in_a_folder_of_its_own() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let in_git = std::process::Command::new("git").arg("init").arg("-q").arg(harness.dir.path()).status().unwrap();
    assert!(in_git.success());
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let no_project = projects.into_iter().find(|project| project.no_project).expect("every server has No project");
    assert_eq!(no_project.name, "No project");

    let new_thread = NewThread {
        id: None,
        project_id: no_project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Supervised,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let first_id = send(&connection, None, Some(new_thread.clone()), "Sketch a parser, for JSON").await;
    let first = thread_where(&mut list, |thread| thread.id == first_id).await;
    let second_id = send(&connection, None, Some(new_thread), "Sketch a parser, for JSON").await;
    let second = thread_where(&mut list, |thread| thread.id == second_id).await;
    assert_ne!(first.cwd, second.cwd);
    for thread in [&first, &second] {
        assert_eq!(Path::new(&thread.cwd).parent().unwrap(), Path::new(&no_project.path));
        assert!(Path::new(&thread.cwd).is_dir());
        let name = Path::new(&thread.cwd).file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.ends_with(&format!("-sketch-a-parser-for-json-{}", &thread.id[..8])), "{name}");
    }

    // The repository the server's folder happens to be in isn't the thread's.
    let status = Request::GitStatus { project_id: no_project.id.clone(), thread_id: Some(first_id), fetch: false };
    let Message::GitStatus { status, .. } = connection.request(&status).await.unwrap() else { panic!("a git status") };
    assert_eq!(status, None);

    let init = Request::InitRepository { project_id: no_project.id.clone() };
    assert!(matches!(connection.request(&init).await.unwrap(), Message::Error { .. }));
    assert!(!Path::new(&no_project.path).join(".git").exists());

    let remove = Request::RemoveProject { project_id: no_project.id };
    assert!(matches!(connection.request(&remove).await.unwrap(), Message::Error { .. }));
}

#[tokio::test]
async fn a_thread_without_a_project_whose_folder_was_deleted_goes_on_in_it_made_again() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let no_project = no_project_of(&connection).await;
    let thread_id = send(&connection, None, new_thread_in(&no_project, AgentAccess::Auto), "Look around").await;
    finished_transcript(&connection, &thread_id).await;
    let folder = harness.hub.thread(&thread_id).await.unwrap().cwd;
    // Windows deletes no folder a process works in; elsewhere the agent goes on without it.
    if cfg!(windows) {
        harness.hub.let_go_of_folder(&thread_id).await;
    }
    motile_server::platform::remove_tree(Path::new(&folder)).await.unwrap();

    let mut follow = open(&connection, &thread_id, 0).await;
    let mut transcript = Transcript::default();
    send(&connection, Some(thread_id.clone()), None, "Look around again").await;
    while transcript.turn_ends().len() < 2 || transcript.running {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
    assert!(Path::new(&folder).is_dir());
}

#[tokio::test]
async fn a_thread_moves_between_a_project_and_no_project_and_its_folder_becomes_a_project() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let in_git = std::process::Command::new("git").arg("init").arg("-q").arg(harness.dir.path()).status().unwrap();
    assert!(in_git.success());
    let connection = harness.connect().await;
    let project = harness.project(&connection).await;
    let no_project = no_project_of(&connection).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Auto), "Look around").await;
    finished_transcript(&connection, &thread_id).await;

    let to_no_project = Request::MoveToProject { thread_id: thread_id.clone(), project_id: no_project.id.clone() };
    assert_eq!(connection.request(&to_no_project).await.unwrap(), Message::Ok);
    let moved = harness.hub.thread(&thread_id).await.unwrap();
    assert_eq!(moved.project_id, no_project.id);
    assert_eq!(Path::new(&moved.cwd).parent().unwrap(), Path::new(&no_project.path), "in a folder of its own");
    assert_eq!(std::fs::read_dir(&moved.cwd).unwrap().count(), 0, "which starts empty");
    let again = connection.request(&to_no_project).await.unwrap();
    assert!(matches!(again, Message::Error { message } if message.contains("in that project already")));

    // Its agent goes on in the new folder, told the conversation so far.
    another_turn(&connection, &thread_id, "Look around here").await;
    let told = harness.recorded_prompts().pop().unwrap();
    assert!(told.contains("Look around") && told.contains("Look around here"), "{told}");
    assert_ne!(told, "Look around here");

    std::fs::write(Path::new(&moved.cwd).join("notes.md"), "kept").unwrap();
    let turned = connection.request(&Request::TurnIntoProject { thread_id: thread_id.clone() }).await.unwrap();
    let Message::ProjectAdded { project_id } = turned else { panic!("the folder is added as a project: {turned:?}") };
    // Its folder moves among the projects, named after its words.
    let thread = harness.hub.thread(&thread_id).await.unwrap();
    let words = motile_server::relocate::project_name(Path::new(&moved.cwd).file_name().unwrap().to_str().unwrap());
    let turned_folder = harness.dir.path().join("projects").join(words).to_string_lossy().into_owned();
    assert_eq!((thread.project_id.as_str(), thread.cwd.as_str()), (project_id.as_str(), turned_folder.as_str()));
    assert!(Path::new(&turned_folder).join("notes.md").is_file());
    assert!(!Path::new(&moved.cwd).exists());
    let prompts = harness.recorded_prompts().len();
    another_turn(&connection, &thread_id, "Go on").await;
    assert_eq!(harness.recorded_prompts()[prompts..], ["Go on"], "it resumes its session");

    // Git starts there, though the server's folder is in a repository of its own.
    let init = connection.request(&Request::InitRepository { project_id: project_id.clone() }).await.unwrap();
    assert_eq!(init, Message::Ok);
    assert!(Path::new(&turned_folder).join(".git").is_dir());

    let back = Request::MoveToProject { thread_id: thread_id.clone(), project_id: project.id.clone() };
    assert_eq!(connection.request(&back).await.unwrap(), Message::Ok);
    let thread = harness.hub.thread(&thread_id).await.unwrap();
    assert_eq!((thread.project_id.as_str(), thread.cwd.as_str()), (project.id.as_str(), project.path.as_str()));
    assert!(Path::new(&turned_folder).join("notes.md").is_file(), "its files stay where they were");
    let turned = connection.request(&Request::TurnIntoProject { thread_id }).await.unwrap();
    assert!(matches!(turned, Message::Error { .. }), "a project's thread is in a project already");
}

/// Sends the thread another message and waits for its turn to end.
async fn another_turn(connection: &Connection, thread_id: &str, text: &str) -> Transcript {
    let mut follow = open(connection, thread_id, 0).await;
    let mut transcript = Transcript::default();
    transcript.follow_until_idle(&mut follow).await;
    let ended = transcript.turn_ends().len();
    send(connection, Some(thread_id.to_string()), None, text).await;
    while transcript.turn_ends().len() == ended || transcript.running {
        transcript.apply(next(&mut follow).await);
    }
    transcript
}

async fn no_project_of(connection: &Connection) -> Project {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    projects.into_iter().find(|project| project.no_project).expect("every server has No project")
}

/// Switches the thread to the default account of `agent`.
async fn switch_to(connection: &Connection, thread_id: &str, agent: Agent) {
    let change = ThreadChange { agent_account: Some(account_of(agent).into()), ..Default::default() };
    assert_eq!(update(connection, thread_id, change).await, Message::Ok);
}

/// The agent's own account, which every server has.
fn account_of(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    }
}

/// A thread of `agent` that never waits for approval. Codex works by script: "Run greet.py".
async fn full_access(harness: &Harness, connection: &Connection, agent: Agent) -> Option<NewThread> {
    let new_thread = harness.new_thread(connection, agent).await.unwrap();
    Some(NewThread { access: AgentAccess::Full, ..new_thread })
}

async fn turn(connection: &Connection, thread_id: &str, text: &str) -> Transcript {
    send(connection, Some(thread_id.to_string()), None, text).await;
    finished_transcript(connection, thread_id).await
}

/// Archives the thread, which lets the process of its agent that rests go.
async fn let_agent_go(connection: &Connection, thread_id: &str) {
    let done = ThreadChange { archived: Some(true), ..Default::default() };
    assert_eq!(update(connection, thread_id, done).await, Message::Ok);
}

/// The arguments of each of Claude Code's turns.
fn claude_turns(harness: &Harness) -> Vec<String> {
    let turns = harness.recorded_turns().into_iter();
    turns.filter(|arguments| arguments.contains("--append-system-prompt")).collect()
}

const FULL_HANDOFF: &str = "This thread went on with another agent before you.";
const DELTA_HANDOFF: &str = "This thread went on with another agent since you last took part.";

#[tokio::test]
async fn a_thread_handed_from_claude_to_codex_and_back_tells_each_what_it_missed() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    let first = finished_transcript(&connection, &thread_id).await;
    let claude_said = first.texts().last().unwrap().to_string();

    switch_to(&connection, &thread_id, Agent::Codex).await;
    let second = turn(&connection, &thread_id, "Run greet.py").await;
    assert!(harness.recorded_requests("thread/resume").is_empty(), "Codex starts a thread of its own");
    let injected = &harness.recorded_requests("thread/inject_items")[0]["items"];
    let texts: Vec<&str> =
        injected.as_array().unwrap().iter().map(|item| item["content"][0]["text"].as_str().unwrap()).collect();
    assert!(texts[0].starts_with(&format!("{FULL_HANDOFF} Thread: {thread_id}.")), "{}", texts[0]);
    assert!(texts[1].ends_with("\nWhat is in README.md?"), "{}", texts[1]);
    assert!(texts.iter().any(|text| text.ends_with(&claude_said)), "{texts:?}");
    let started = harness.recorded_requests("turn/start");
    assert_eq!(started[0]["input"][0]["text"], "Run greet.py", "the turn has the user's message alone");
    assert_eq!(second.handoffs(), [(Agent::Claude, Agent::Codex, "Run greet.py")]);
    let codex_said = second.texts().last().unwrap().to_string();

    switch_to(&connection, &thread_id, Agent::Claude).await;
    let third = turn(&connection, &thread_id, "And in Cargo.toml?").await;
    let resumed = &claude_turns(&harness)[1];
    let session =
        resumed.split("--resume\n").nth(1).and_then(|rest| rest.lines().next()).expect("Claude's session is resumed");
    let sessions = std::fs::read_to_string(harness.dir.path().join("sessions.txt")).unwrap();
    assert!(sessions.contains(session) && !codex_said.contains(session));
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with(&format!("{DELTA_HANDOFF} Thread: {thread_id}.")), "{prompt}");
    assert!(prompt.contains("\nRun greet.py\n\n") && prompt.contains(&codex_said), "{prompt}");
    assert!(!prompt.contains("What is in README.md?"), "what Claude saw itself isn't told again: {prompt}");
    assert!(prompt.ends_with("\n\nUser message:\nAnd in Cargo.toml?"), "{prompt}");
    let handoffs = third.handoffs();
    assert_eq!(handoffs[1], (Agent::Codex, Agent::Claude, "And in Cargo.toml?"));
    let names: Vec<(Option<&str>, Option<&str>)> = third
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Handoff { from, to, .. } => Some((from.model.as_deref(), to.model.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(names[0].1, Some("gpt-fake"), "the new session's model, once it said");
    assert_eq!(names[1].0, Some("gpt-fake"));
}

#[tokio::test]
async fn a_thread_opens_with_how_much_of_its_context_the_session_it_resumes_takes() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;

    let context = opened_context(&connection, &thread_id).await.expect("the session's context");
    assert!(context.tokens >= 13_689, "{context:?}");
    assert_eq!(context.window, Some(200_000));

    switch_to(&connection, &thread_id, Agent::Codex).await;
    assert_eq!(opened_context(&connection, &thread_id).await, None, "Codex starts a session of its own");
}

async fn opened_context(connection: &Connection, thread_id: &str) -> Option<ContextUsed> {
    let mut follow = open(connection, thread_id, 0).await;
    let Message::Opened { activity, .. } = next(&mut follow).await else { panic!("the thread didn't open") };
    activity.context
}

#[tokio::test]
async fn a_session_too_full_to_be_told_what_it_missed_is_left_for_a_new_one() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[("FAKE_AGENT_CONTEXT", "190000")]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    switch_to(&connection, &thread_id, Agent::Codex).await;
    turn(&connection, &thread_id, "Run greet.py").await;
    switch_to(&connection, &thread_id, Agent::Claude).await;
    let third = turn(&connection, &thread_id, "And in Cargo.toml?").await;

    assert!(third.errors().is_empty(), "{:?}", third.errors());
    let turns = claude_turns(&harness);
    assert!(!turns.last().unwrap().contains("--resume"), "{turns:?}");
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with(FULL_HANDOFF), "{prompt}");
    assert!(prompt.contains("What is in README.md?") && prompt.contains("\nRun greet.py\n\n"), "{prompt}");
}

#[tokio::test]
async fn switching_agents_and_back_before_sending_hands_nothing_over() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    switch_to(&connection, &thread_id, Agent::Codex).await;
    switch_to(&connection, &thread_id, Agent::Claude).await;
    let second = turn(&connection, &thread_id, "And in LICENSE?").await;

    assert!(second.handoffs().is_empty());
    assert_eq!(harness.recorded_prompts().last().unwrap(), "And in LICENSE?");
    assert!(claude_turns(&harness)[1].contains("--resume"));
}

/// Has Claude Code list Opus 5.6 in place of Opus 5.5, for a harness with `NEWER_OPUS`.
async fn release_newer_opus(harness: &Harness) {
    std::fs::write(harness.dir.path().join("newer.txt"), "").unwrap();
    harness.hub.refresh_models().await;
}

const NEWER_OPUS: (&str, &str) = ("FAKE_AGENT_NEWER_OPUS_FILE", "newer.txt");

#[tokio::test]
async fn what_names_a_model_that_left_the_list_goes_on_with_the_newest_of_its_family() {
    let mut harness = Harness::with_sessions(fixture(Agent::Claude), &[NEWER_OPUS]).await;
    Harness::link(&mut [&mut harness], &[]).await;
    let connection = harness.connect().await;
    let started = async |model: &str, effort: &str| {
        let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
        let new_thread = NewThread { model: Some(model.into()), effort: Some(effort.into()), ..new_thread };
        let thread_id = send(&connection, None, Some(new_thread), "What is in README.md?").await;
        finished_transcript(&connection, &thread_id).await;
        thread_id
    };
    let opus = started("claude-opus-5-5[200k]", "high").await;
    let sonnet = started("claude-sonnet-5-5", "low").await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let Request::CreateBot { mut bot } = new_bot("Juniper") else { unreachable!() };
    bot.model = Some("claude-opus-5-5".into());
    let Message::BotCreated { bot } = connection.request(&Request::CreateBot { bot }).await.unwrap() else {
        panic!("expected the bot")
    };
    bot_where(&mut list, |greeted| greeted.id == bot.id && !greeted.running && greeted.turn_ended_at.is_some()).await;
    let name = |kind: &str| format!("{kind}-{}", harness.key());
    let chosen = |value: &str, changed_at| Preference { value: json!(value), changed_at };
    let preferences = Preferences::from([
        (name("new.model"), chosen("claude-opus-5-5", 5.0)),
        (name("new.agentAccount"), chosen("claude", 5.0)),
        ("new.model-another-server".to_string(), chosen("claude-opus-5-5", 5.0)),
    ]);
    assert_eq!(connection.request(&Request::SetPreferences { preferences }).await.unwrap(), Message::Ok);
    let pick = Request::SetTextModel { model: Some("claude-opus-5-5".into()) };
    assert_eq!(connection.request(&pick).await.unwrap(), Message::Ok);

    release_newer_opus(&harness).await;

    let thread = harness.hub.thread(&opus).await.unwrap();
    assert_eq!((thread.model.as_deref(), thread.effort.as_deref()), (Some("claude-opus-5-6[200k]"), Some("high")));
    let ran = thread.ran();
    assert_eq!((ran.model.as_deref(), ran.effort.as_deref()), (Some("claude-opus-5-5[200k]"), Some("high")));
    let thread = harness.hub.thread(&sonnet).await.unwrap();
    assert_eq!(thread.model.as_deref(), Some("claude-sonnet-5-5"), "a model still listed stays");
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, bots, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let bot = bots.into_iter().find(|listed| listed.id == bot.id).unwrap();
    assert_eq!(bot.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(bot.last_run.unwrap().model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(server.text_model.as_deref(), Some("claude-opus-5-6"));
    let preferences = server.preferences.unwrap();
    let renewed = &preferences[&name("new.model")];
    assert_eq!(renewed.value, json!("claude-opus-5-6"));
    assert!(renewed.changed_at > 5.0 && renewed.changed_at < 6.0, "a choice made since stays the newest");
    assert_eq!(preferences["new.model-another-server"].value, json!("claude-opus-5-5"), "each server renews its own");

    turn(&connection, &opus, "And in LICENSE?").await;
    assert!(harness.recorded_changes().contains(&json!({"subtype": "set_model", "model": "claude-opus-5-6"})));
    let thread = harness.hub.thread(&opus).await.unwrap();
    assert_eq!(thread.ran().model.as_deref(), Some("claude-opus-5-6[200k]"));
}

#[tokio::test]
async fn each_model_is_offered_with_the_context_windows_its_agent_runs_it_with() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    harness.hub.refresh_models().await;
    let models = harness.hub.models();
    let offered = |id: &str| {
        let contexts = models.iter().find(|model| model.id == id).unwrap().contexts.iter();
        contexts.map(|context| format!("{} {} {}", context.label, context.model, context.default)).collect::<Vec<_>>()
    };
    assert_eq!(offered("claude-opus-5-5"), ["200k claude-opus-5-5[200k] false", "1M claude-opus-5-5 true"]);
    assert!(offered("claude-haiku-4-5-20251001").is_empty(), "it has only the smaller one");
    assert_eq!(offered("gpt-6.1-sol"), ["500k gpt-6.1-sol true", "872k gpt-6.1-sol[872k] false"]);
}

/// Starts a thread that runs `model` and waits for its first turn to end.
async fn thread_running(harness: &Harness, connection: &Connection, agent: Agent, model: &str) -> String {
    let new_thread = harness.new_thread(connection, agent).await.unwrap();
    let new_thread = NewThread { model: Some(model.into()), ..new_thread };
    let thread_id = send(connection, None, Some(new_thread), "What is in README.md?").await;
    finished_transcript(connection, &thread_id).await;
    thread_id
}

/// The context window of the turn that answers a message sent with `model` picked.
async fn window_with(connection: &Connection, thread_id: &str, agent: Agent, model: &str) -> Option<u64> {
    send_picking(connection, thread_id, picking(agent, Some(model)), false, "And in LICENSE?").await;
    finished_transcript(connection, thread_id).await;
    opened_context(connection, thread_id).await.unwrap().window
}

#[tokio::test]
async fn a_context_window_picked_in_a_thread_starts_claude_code_again_with_it() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let thread_id = thread_running(&harness, &connection, Agent::Claude, "claude-opus-5-5").await;
    let window = async |model: &str| window_with(&connection, &thread_id, Agent::Claude, model).await;

    assert_eq!(opened_context(&connection, &thread_id).await.unwrap().window, Some(1_000_000));
    assert_eq!(window("claude-opus-5-5[200k]").await, Some(200_000));
    assert_eq!(window("claude-sonnet-5-5[200k]").await, Some(200_000));
    let turns = claude_turns(&harness);
    assert_eq!(turns.len(), 2, "another model with the same window is run by the same process");
    assert!(turns[1].contains("--resume") && turns[1].contains("--model\nclaude-opus-5-5\n"), "{}", turns[1]);
    assert_eq!(window("claude-sonnet-5-5").await, Some(1_000_000));
}

#[tokio::test]
async fn a_context_window_picked_in_a_thread_starts_codex_again_with_it() {
    let harness = Harness::with_sessions(fixture(Agent::Codex), &[]).await;
    let connection = harness.connect().await;
    let thread_id = thread_running(&harness, &connection, Agent::Codex, "gpt-6-luna").await;
    let window = async |model: &str| window_with(&connection, &thread_id, Agent::Codex, model).await;

    assert_eq!(opened_context(&connection, &thread_id).await.unwrap().window, Some(258_400));
    assert_eq!(window("gpt-6-luna[872k]").await, Some(828_400));
    assert_eq!(window("gpt-6-luna").await, Some(258_400));
    let resumed = harness.recorded_requests("thread/resume");
    assert_eq!(resumed[0]["model"], "gpt-6-luna");
    assert_eq!(resumed[0]["config"]["model_context_window"], 872_000);
    assert!(resumed[1]["config"]["model_context_window"].is_null());
    let turns = harness.recorded_requests("turn/start");
    assert!(turns.iter().all(|turn| turn["model"] == "gpt-6-luna"), "{turns:?}");
}

#[tokio::test]
async fn a_turn_ends_on_the_model_it_started_with_when_that_leaves_the_list() {
    let harness = Harness::start_with("fixtures/read-and-bash.jsonl", "0.3", &[NEWER_OPUS]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let new_thread = NewThread { model: Some("claude-opus-5-5".into()), ..new_thread };
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = send(&connection, None, Some(new_thread), "What is in README.md?").await;
    thread_where(&mut list, |thread| thread.id == thread_id && thread.running).await;

    release_newer_opus(&harness).await;

    let thread = harness.hub.thread(&thread_id).await.unwrap();
    assert_eq!((thread.running, thread.model.as_deref()), (true, Some("claude-opus-5-5")));
    let ended = thread_where(&mut list, |thread| thread.id == thread_id && !thread.running).await;
    assert_eq!(ended.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(ended.ran().model.as_deref(), Some("claude-opus-5-5"));
}

#[tokio::test]
async fn another_model_of_the_same_agent_keeps_the_session_and_reaches_a_running_codex() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let new_thread = NewThread { model: Some("claude-opus-5-5".into()), ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    let sonnet = ThreadChange { model: Some("claude-sonnet-5-5".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, sonnet).await, Message::Ok);
    let ran = async || harness.hub.thread(&thread_id).await.unwrap().ran().model;
    assert_eq!(ran().await.as_deref(), Some("claude-opus-5-5"), "choosing a model runs nothing");
    let second = turn(&connection, &thread_id, "And in LICENSE?").await;
    assert_eq!(ran().await.as_deref(), Some("claude-sonnet-5-5"));
    assert!(second.handoffs().is_empty());
    assert_eq!(claude_turns(&harness).len(), 1);
    assert!(harness.recorded_changes().contains(&json!({"subtype": "set_model", "model": "claude-sonnet-5-5"})));
    assert_eq!(harness.recorded_prompts().last().unwrap(), "And in LICENSE?");

    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let new_thread = NewThread { access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Run greet.py").await;
    let luna = ThreadChange { model: Some("gpt-6-luna".into()), effort: Some("low".into()), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, luna).await, Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "Run greet.py again").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    let started = harness.recorded_requests("turn/start");
    let queued = started.iter().find(|params| params["input"][0]["text"] == "Run greet.py again").unwrap();
    assert_eq!((&queued["model"], &queued["effort"]), (&json!("gpt-6-luna"), &json!("low")));
    assert_eq!(queued["collaborationMode"]["settings"]["model"], "gpt-6-luna");
}

#[tokio::test]
async fn a_handoff_that_may_not_have_arrived_is_given_again_in_a_new_session() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    switch_to(&connection, &thread_id, Agent::Claude).await;
    let crashed = turn(&connection, &thread_id, "Now crash before taking this").await;
    assert_eq!(crashed.errors().len(), 1, "the agent exited before it took the turn");
    turn(&connection, &thread_id, "What is in README.md?").await;

    let turns = claude_turns(&harness);
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert!(!turns[1].contains("--resume"), "the session that may hold the handoff isn't resumed: {}", turns[1]);
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with(FULL_HANDOFF), "{prompt}");
    assert!(prompt.contains("Run greet.py") && prompt.contains("Now crash before taking this"), "{prompt}");
}

#[tokio::test]
async fn a_switch_whose_turn_its_agent_never_took_still_shows_the_switch_back() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    switch_to(&connection, &thread_id, Agent::Claude).await;
    turn(&connection, &thread_id, "Now crash before taking this").await;
    switch_to(&connection, &thread_id, Agent::Codex).await;
    let back = turn(&connection, &thread_id, "Run greet.py again").await;

    assert_eq!(
        back.handoffs(),
        [
            (Agent::Codex, Agent::Claude, "Now crash before taking this"),
            (Agent::Claude, Agent::Codex, "Run greet.py again")
        ]
    );
    let told = harness.recorded_requests("thread/inject_items").pop().unwrap().to_string();
    assert!(told.contains("Now crash before taking this"), "Codex is told what it missed: {told}");
}

#[tokio::test]
async fn a_message_for_another_model_waits_for_the_turn_and_is_answered_by_it() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    first_approval(&mut transcript, &mut follow).await;

    let codex = || picking(Agent::Codex, None);
    send_picking(&connection, &thread_id, codex(), true, "Never mind").await;
    send_picking(&connection, &thread_id, codex(), true, "Run greet.py again").await;
    while transcript.queued.len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    let switches: Vec<Option<Agent>> =
        transcript.queued.iter().map(|queued| queued.switches_to.as_ref().map(|to| to.agent)).collect();
    assert_eq!(switches, [Some(Agent::Codex), Some(Agent::Codex)], "it isn't steered into the turn");
    assert_eq!(harness.hub.thread(&thread_id).await.unwrap().agent, Agent::Claude, "the turn goes on as it was");

    let ids: Vec<String> = transcript.queued.iter().map(|queued| queued.id.clone()).collect();
    let cancel = Request::CancelQueued { thread_id: thread_id.clone(), message_id: ids[0].clone() };
    assert_eq!(connection.request(&cancel).await.unwrap(), Message::Ok);
    let send_now = Request::SendQueued { thread_id: thread_id.clone(), message_id: ids[1].clone() };
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    while transcript.queued.len() != 1 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(messages_and_turn_ends(&transcript), ["Run greet.py"], "it still waits");

    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();
    transcript.follow_until_idle(&mut follow).await;
    assert!(transcript.queued[0].held && transcript.queued[0].switches_to.is_some());
    let access = ThreadChange { access: Some(AgentAccess::Full), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, access).await, Message::Ok);
    assert_eq!(connection.request(&send_now).await.unwrap(), Message::Ok);
    while transcript.turn_ends().len() < 2 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(transcript.handoffs(), [(Agent::Claude, Agent::Codex, "Run greet.py again")]);
    assert_eq!(harness.hub.thread(&thread_id).await.unwrap().ran().agent, Agent::Codex);
}

#[tokio::test]
async fn a_message_for_another_model_starts_once_the_turn_before_it_ends() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let new_thread = NewThread { model: Some("claude-opus-5-5".into()), access: AgentAccess::Full, ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Look over greet.py").await;
    let sonnet = picking(Agent::Claude, Some("claude-sonnet-5-5"));
    send_picking(&connection, &thread_id, sonnet, true, "What is in README.md?").await;
    send_picking(&connection, &thread_id, picking(Agent::Codex, None), true, "Run greet.py").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.turn_ends().len() < 3 {
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(
        messages_and_turn_ends(&transcript),
        ["Look over greet.py", "(turn end)", "What is in README.md?", "(turn end)", "Run greet.py", "(turn end)"]
    );
    assert!(harness.recorded_changes().contains(&json!({"subtype": "set_model", "model": "claude-sonnet-5-5"})));
    assert_eq!(transcript.handoffs(), [(Agent::Claude, Agent::Codex, "Run greet.py")]);
}

#[tokio::test]
async fn an_effort_sent_with_a_message_steers_the_turn_that_runs() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    first_approval(&mut transcript, &mut follow).await;

    let runs = harness.hub.thread(&thread_id).await.unwrap().run_settings();
    let low = RunSettings { effort: Some("low".into()), ..runs };
    send_picking(&connection, &thread_id, low, true, "Use single quotes").await;
    while !messages_and_turn_ends(&transcript).contains(&"Use single quotes") {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.turn_ends().is_empty(), "the turn took it");
    assert_eq!(harness.hub.thread(&thread_id).await.unwrap().effort.as_deref(), Some("low"));
}

#[tokio::test]
async fn a_message_can_not_pick_an_account_the_server_does_not_have() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    let request = Request::Send {
        thread_id: Some(thread_id.clone()),
        new_thread: None,
        text: "And in LICENSE?".to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: Some(RunSettings { agent_account: "gone".to_string(), ..picking(Agent::Claude, None) }),
    };
    let refused = connection.request(&request).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("no longer on your server")));
    assert_eq!(finished_transcript(&connection, &thread_id).await.user_texts(), ["What is in README.md?"]);
}

#[tokio::test]
async fn a_session_that_is_gone_is_started_again_once_with_what_was_said() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &thread_id).await;
    let_agent_go(&connection, &thread_id).await;
    std::fs::write(harness.dir.path().join("sessions.txt"), "").unwrap();
    let second = turn(&connection, &thread_id, "And in LICENSE?").await;

    let turns = claude_turns(&harness);
    assert_eq!(turns.len(), 3, "{turns:?}");
    assert!(turns[1].contains("--resume") && !turns[2].contains("--resume"), "{turns:?}");
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with(FULL_HANDOFF) && prompt.contains("What is in README.md?"), "{prompt}");
    assert!(second.errors().is_empty(), "{:?}", second.errors());
    assert!(second.handoffs().is_empty(), "the thread stayed with its agent");
    assert_eq!(second.turn_ends().len(), 2);

    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    std::fs::write(harness.dir.path().join("sessions.txt"), "").unwrap();
    let second = turn(&connection, &thread_id, "Run greet.py again").await;
    assert_eq!(harness.recorded_requests("thread/resume").len(), 1);
    assert_eq!(harness.recorded_requests("thread/start").len(), 2, "a new thread after the one that was gone");
    assert!(second.errors().is_empty(), "{:?}", second.errors());
    let injected = &harness.recorded_requests("thread/inject_items")[0]["items"][1]["content"][0]["text"];
    assert!(injected.as_str().unwrap().ends_with("\nRun greet.py"), "{injected}");
}

/// Calls the thread reader's tool, as an agent does.
async fn read_thread(url: &str, token: Option<&str>, arguments: serde_json::Value) -> (u16, serde_json::Value) {
    motile_protocol::tls::install();
    let client = reqwest::Client::new();
    let post = |body: serde_json::Value| {
        let mut request = client
            .post(url)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .json(&body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request.send()
    };
    let client_info = json!({"name": "test", "version": "1"});
    let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client_info}});
    let response = post(initialize).await.unwrap();
    if !response.status().is_success() {
        return (response.status().as_u16(), serde_json::Value::Null);
    }
    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "read_thread", "arguments": arguments}});
    let response = post(call).await.unwrap();
    let status = response.status().as_u16();
    let answer: serde_json::Value = response.json().await.unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));
    (status, serde_json::from_str(text).unwrap())
}

#[tokio::test]
async fn an_agent_reads_any_thread_of_its_server_with_its_threads_token() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let claude_thread = send(&connection, None, new_thread, "What is in README.md?").await;
    finished_transcript(&connection, &claude_thread).await;
    let arguments = &claude_turns(&harness)[0];
    assert!(
        arguments.contains("--mcp-config\n") && arguments.contains("--allowedTools\nmcp__motile__read_thread"),
        "{arguments}"
    );

    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let codex_thread = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &codex_thread).await;
    let server = &harness.recorded_requests("thread/start")[0]["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/mcp"), "{url}");

    let (status, _) = read_thread(url, None, json!({"thread_id": claude_thread})).await;
    assert_eq!(status, 401);
    let (status, _) = read_thread(url, Some("guess"), json!({"thread_id": claude_thread})).await;
    assert_eq!(status, 401);

    let (_, messages) = read_thread(url, Some(token), json!({"thread_id": claude_thread})).await;
    assert_eq!(messages["thread"]["agent"], "Claude Code");
    let types: Vec<&str> =
        messages["items"].as_array().unwrap().iter().map(|item| item["type"].as_str().unwrap()).collect();
    assert_eq!(types.first(), Some(&"user"));
    assert!(types.iter().all(|kind| ["user", "assistant", "plan"].contains(kind)), "{types:?}");
    let (_, latest) =
        read_thread(url, Some(token), json!({"thread_id": claude_thread, "view": "activity", "limit": 2})).await;
    assert_eq!((latest["items"].as_array().unwrap().len(), &latest["items"][1]["type"]), (2, &json!("turn_end")));
    let mut earlier = json!({"thread_id": claude_thread, "view": "activity"});
    earlier["before_position"] = latest["next"]["before_position"].clone();
    let (_, earlier) = read_thread(url, Some(token), earlier).await;
    assert_eq!((&earlier["items"][0]["type"], &earlier["next"]), (&json!("user"), &serde_json::Value::Null));
    let last = earlier["items"].as_array().unwrap().last().unwrap();
    assert!(last["position"].as_u64() < latest["items"][0]["position"].as_u64());

    let item_id = messages["items"][0]["item_id"].as_str().unwrap();
    let mut offset = json!(0);
    let mut read = String::new();
    while !offset.is_null() {
        let slice =
            json!({"thread_id": claude_thread, "item_id": item_id, "text_offset": offset, "max_chars_per_item": 7});
        let (_, page) = read_thread(url, Some(token), slice).await;
        read += page["items"][0]["text"].as_str().unwrap();
        offset = page["items"][0]["next_text_offset"].clone();
    }
    assert_eq!(read, "What is in README.md?");
}

// ---- agents that agents start on the server's accounts ----

/// A server whose agents start others, which work a step every few hundredths of a second.
async fn with_children() -> (Harness, Connection, Follow) {
    let variables = [("FAKE_AGENT_CHILD_STEP", "0.05"), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &variables).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    (harness, connection, list)
}

/// The tool calls that started agents in their own threads, by the thread each started.
fn started_agents(transcript: &Transcript) -> HashMap<String, motile_protocol::wire::Subagent> {
    let started = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.name == "mcp__motile__start_agent" => call.agent.clone(),
        _ => None,
    });
    started.filter_map(|agent| Some((agent.runs_on.as_ref()?.thread_id.clone()?, agent))).collect()
}

fn notices(transcript: &Transcript) -> Vec<(String, motile_protocol::wire::NoticeEvent)> {
    let notices = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::Notice { notice, .. } => Some((notice.title.clone(), notice.event)),
        _ => None,
    });
    notices.collect()
}

/// The thread's transcript once `done` says it is as the test waits for.
async fn transcript_once(connection: &Connection, thread_id: &str, done: impl Fn(&Transcript) -> bool) -> Transcript {
    let mut transcript = Transcript::default();
    let mut follow = open(connection, thread_id, 0).await;
    while transcript.synced.is_none() || transcript.running || !done(&transcript) {
        transcript.apply(next(&mut follow).await);
    }
    transcript
}

const REVIEW: &str = "`greet.py` is fine. I'd add a docstring to `greet` and a test for an empty name.";

#[tokio::test]
async fn an_agent_starts_codex_in_a_thread_of_its_own_and_waits_for_its_reply() {
    let (harness, connection, mut list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread, "Ask another account").await;

    let child = thread_where(&mut list, |thread| thread.parent.is_some()).await;
    assert_eq!(child.parent.as_ref().map(|parent| parent.thread_id.as_str()), Some(parent.as_str()));
    assert_eq!((child.agent, child.title.as_str(), child.access), (Agent::Codex, "Review greet.py", AgentAccess::Full));
    let transcript = finished_transcript(&connection, &parent).await;
    assert_eq!(transcript.texts().last().copied(), Some(format!("Codex looked it over: {REVIEW}").as_str()));

    let told = transcript_once(&connection, &parent, |transcript| {
        started_agents(transcript).get(&child.id).is_some_and(|agent| agent.status == ToolStatus::Succeeded)
    })
    .await;
    let agent = &started_agents(&told)[&child.id];
    assert_eq!((agent.kind.as_deref(), agent.result.as_deref()), (Some("reviewer"), Some(REVIEW)));
    let runs_on = agent.runs_on.as_ref().map(|on| (on.agent, on.account.clone(), on.model.clone()));
    assert_eq!(runs_on, Some((Agent::Codex, None, Some("GPT-6.1-Sol".to_string()))));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(notices(&finished_transcript(&connection, &parent).await).is_empty(), "the reply was waited for");

    let child_transcript = finished_transcript(&connection, &child.id).await;
    let asked = child_transcript.user_texts()[0];
    assert!(asked.starts_with("Act as the reviewer agent for this task.\n\nLook over greet.py"), "{asked}");
    assert_eq!(child_transcript.texts().last().copied(), Some(REVIEW));
}

#[tokio::test]
async fn agents_started_in_the_background_wake_the_agent_that_started_them() {
    let (harness, connection, mut list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread, "Ask agents in the background").await;
    // An agent may finish and wake it before this reads its first turn.
    let first = finished_transcript(&connection, &parent).await;
    let first_turn = first.items.iter().take_while(|item| !matches!(item.kind, ItemKind::TurnEnd { .. }));
    let first_reply = first_turn.filter_map(|item| match &item.kind {
        ItemKind::Assistant { text } => Some(text.as_str()),
        _ => None,
    });
    assert_eq!(first_reply.last(), Some("Both are working. I'll tell you what they find."));

    // The notice comes a moment before the parent is said to work again: done is its turn's end.
    let answered = |transcript: &Transcript| {
        matches!(transcript.items.last().map(|item| &item.kind), Some(ItemKind::TurnEnd { .. }))
    };
    let woken =
        transcript_once(&connection, &parent, |transcript| notices(transcript).len() == 2 && answered(transcript))
            .await;
    let mut told = notices(&woken);
    told.sort_by(|one, other| one.0.cmp(&other.0));
    use motile_protocol::wire::NoticeEvent::Finished;
    assert_eq!(told, [("Check the tests".to_string(), Finished), ("Review greet.py".to_string(), Finished)]);
    assert!(woken.user_texts().len() == 1, "the notices aren't the user's messages");
    // What the agent read: each notice once, with what the agent it names replied. One that reaches it
    // while it answers the other is taken into that answer.
    let read = harness.recorded_prompts();
    for title in ["Check the tests", "Review greet.py"] {
        let notices: Vec<&String> =
            read.iter().filter(|prompt| prompt.starts_with(&format!("Agent \"{title}\""))).collect();
        assert_eq!(notices.len(), 1, "{read:?}");
        assert!(notices[0].ends_with(&format!("finished. Its reply:\n\n{REVIEW}")), "{}", notices[0]);
    }
    let spent: HashMap<Agent, Option<f64>> =
        started_agents(&woken).values().map(|agent| (agent.runs_on.as_ref().unwrap().agent, agent.cost_usd)).collect();
    assert!(spent[&Agent::Claude].is_some_and(|cost| cost >= 0.0138), "{spent:?}");
    assert_eq!(spent[&Agent::Codex], None, "no price names the fake Codex's model");

    let price = json!({"litellm_provider": "openai", "input_cost_per_token": 1e-6, "output_cost_per_token": 1e-5});
    harness.hub.set_prices(motile_server::pricing::Prices::from_list(&json!({"gpt-6.1-sol": price})));
    harness.hub.price_started_agents().await;
    let priced = transcript_once(&connection, &parent, |transcript| {
        started_agents(transcript).values().all(|agent| agent.cost_usd.is_some())
    })
    .await;
    let codex =
        started_agents(&priced).into_values().find(|agent| agent.runs_on.as_ref().unwrap().agent == Agent::Codex);
    assert!(codex.and_then(|agent| agent.cost_usd).is_some_and(|cost| cost > 0.0), "once the price is known");

    let children: Vec<Thread> = [thread_where(&mut list, |thread| thread.parent.is_some()).await].into();
    assert!(children.iter().all(|child| child.parent.as_ref().unwrap().thread_id == parent));
}

#[tokio::test]
async fn an_agent_hears_once_that_an_agent_it_started_reached_its_usage_limit() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let parent = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &parent).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    // A call that waits for it hears of the limit at once, with when the limit resets.
    let start = json!({"prompt": "hit the limit", "title": "Limited", "agent": "claude", "wait": true});
    let (said, failed) = call_tool(url, token, "start_agent", start).await;
    let state: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(!failed, "{said}");
    assert_eq!(state["status"], "waiting_for_usage_limit", "{said}");
    assert!(state["limit_resets"].as_str().is_some_and(|at| at.ends_with("UTC")), "{said}");

    // One that nothing waits for is told to its agent.
    let start = json!({"prompt": "hit the limit", "title": "Limited too", "agent": "claude"});
    let (said, failed) = call_tool(url, token, "start_agent", start).await;
    assert!(!failed, "{said}");
    use motile_protocol::wire::NoticeEvent::Limited;
    let told = |transcript: &Transcript| notices(transcript).contains(&("Limited too".to_string(), Limited));
    let woken = transcript_once(&connection, &parent, told).await;
    let limits = notices(&woken).into_iter().filter(|(_, event)| *event == Limited).count();
    assert_eq!(limits, 1, "{:?}", notices(&woken));
}

#[tokio::test]
async fn an_agent_stopped_at_its_usage_limit_stays_stopped_once_the_limit_resets() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let parent = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &parent).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    let start = json!({"prompt": "hit the limit", "title": "Limited", "agent": "claude", "wait": true});
    let (said, _) = call_tool(url, token, "start_agent", start).await;
    let state: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(state["status"], "waiting_for_usage_limit", "{said}");
    let child = state["id"].as_str().unwrap().to_string();

    let (said, failed) = call_tool(url, token, "stop_agent", json!({"id": child})).await;
    assert!(!failed, "{said}");
    let state: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(state["status"], "stopped", "{said}");

    tokio::time::sleep(Duration::from_millis(2500)).await;
    let transcript = finished_transcript(&connection, &child).await;
    assert!(!transcript.user_texts().contains(&CONTINUE_PROMPT), "the limit has reset, and it stays stopped");
    let stoppers: Vec<&Actor> = transcript
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::TurnEnd { summary } if summary.stopped => Some(&summary.stopped_by),
            _ => None,
        })
        .collect();
    let thread = harness.hub.thread(&parent).await.unwrap();
    let lead = Actor::Agent {
        thread_id: parent,
        agent: Agent::Codex,
        account: thread.agent_account,
        model: thread.model.unwrap_or_default(),
        effort: Some(thread.effort.unwrap_or_default()),
        server: None,
    };
    assert_eq!(stoppers, [&lead], "the agent that stopped it is kept");
}

#[tokio::test]
async fn an_agent_answers_the_question_an_agent_it_started_asks() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread, "Ask an agent which color").await;

    use motile_protocol::wire::NoticeEvent::{Asked, Finished};
    // The agent hears it finished while it still answers, or after.
    let finished = |transcript: &Transcript| notices(transcript).iter().any(|(_, event)| *event == Finished);
    let told = transcript_once(&connection, &parent, finished).await;
    let events: Vec<_> = notices(&told).into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [Asked, Finished]);
    let answered = told.items.iter().any(|item| match &item.kind {
        ItemKind::Tool { call } => call.name == "mcp__motile__answer_agent" && call.input.contains("Blue"),
        _ => false,
    });
    assert!(answered, "{:?}", told.texts());
    let finished_text = told.items.iter().find_map(|item| match &item.kind {
        ItemKind::Notice { notice, text } if notice.event == Finished => Some(text.as_str()),
        _ => None,
    });
    assert!(
        finished_text.is_some_and(|text| text.ends_with("Its reply:\n\nThe button will be blue.")),
        "{finished_text:?}"
    );
    let thread = harness.hub.thread(&parent).await.unwrap();
    let lead = Actor::Agent {
        thread_id: parent.clone(),
        agent: Agent::Claude,
        account: thread.agent_account,
        model: thread.model.unwrap_or_default(),
        effort: Some(thread.effort.unwrap_or_default()),
        server: None,
    };
    let child = started_agents(&told).into_keys().next().unwrap();
    let child = finished_transcript(&connection, &child).await;
    let actors: Vec<&Actor> = child
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::User { by, .. } => Some(by),
            ItemKind::Tool { call } if call.name == "AskUserQuestion" => Some(&call.decided_by),
            _ => None,
        })
        .collect();
    assert_eq!(actors, [&lead, &lead], "the agent that started it sent its prompt and answered its question");
}

#[tokio::test]
async fn an_agent_allows_what_an_agent_with_full_access_it_started_asks() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread, "Ask an agent to change the settings").await;

    use motile_protocol::wire::NoticeEvent::{Finished, NeedsApproval};
    let finished = |transcript: &Transcript| notices(transcript).iter().any(|(_, event)| *event == Finished);
    let told = transcript_once(&connection, &parent, finished).await;
    let events: Vec<_> = notices(&told).into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [NeedsApproval, Finished]);
    let allowed = told.items.iter().any(|item| match &item.kind {
        ItemKind::Tool { call } => call.name == "mcp__motile__approve_agent",
        _ => false,
    });
    assert!(allowed, "{:?}", told.texts());
    let finished_text = told.items.iter().find_map(|item| match &item.kind {
        ItemKind::Notice { notice, text } if notice.event == Finished => Some(text.as_str()),
        _ => None,
    });
    assert!(
        finished_text.is_some_and(|text| text.ends_with("Its reply:\n\nThe settings allow pushes now.")),
        "{finished_text:?}"
    );
}

#[tokio::test]
async fn an_agent_drives_other_threads_only_within_its_own_access() {
    let (harness, connection, mut list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    // Its agent is Claude Code's, so the last Codex thread to start is the caller.
    send(&connection, None, new_thread, "Ask an agent which color").await;
    let child = thread_where(&mut list, |thread| thread.parent.is_some()).await;

    let new_thread = harness.new_thread(&connection, Agent::Codex).await.unwrap();
    let supervised = NewThread { access: AgentAccess::Supervised, ..new_thread };
    let caller = send(&connection, None, Some(supervised), "Look over greet.py").await;
    // Supervised, it waits for the user before its tool calls, but its token works from its start.
    thread_where(&mut list, |thread| thread.id == caller && (thread.needs_approval || thread.turn_ended_at.is_some()))
        .await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    let message = json!({"id": child.id, "text": "Stop there."});
    let (said, failed) = call_tool(url, token, "message_agent", message).await;
    assert!(failed && said.contains("more access than you have"), "{said}");
    let approve = json!({"id": child.id, "approval_id": "nope", "allow": false});
    let (said, failed) = call_tool(url, token, "approve_agent", approve).await;
    assert!(failed && said.contains("only allow or refuse what a thread you started"), "{said}");
    let create = json!({"prompt": "Say hello", "access": "full"});
    let (said, failed) = call_tool(url, token, "create_thread", create).await;
    assert!(failed && said.contains("can't have more access"), "{said}");

    let create = json!({"prompt": "Say hello", "title": "Greeter"});
    let (said, failed) = call_tool(url, token, "create_thread", create).await;
    assert!(!failed, "{said}");
    let created: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        (&created["title"], &created["access"], &created["agent"]),
        (&json!("Greeter"), &json!("supervised"), &json!("codex"))
    );
    let greeter = created["id"].as_str().unwrap().to_string();

    let listed = |said: String| -> Vec<String> {
        let listed: serde_json::Value = serde_json::from_str(&said).unwrap();
        listed["threads"].as_array().unwrap().iter().map(|thread| thread["id"].as_str().unwrap().to_string()).collect()
    };
    let active = listed(call_tool(url, token, "list_threads", json!({})).await.0);
    assert!(active.contains(&greeter) && active.contains(&caller) && !active.contains(&child.id), "{active:?}");
    let with_agents = listed(call_tool(url, token, "list_threads", json!({"agents": true})).await.0);
    assert!(with_agents.contains(&child.id), "{with_agents:?}");

    let rename = json!({"thread_id": greeter, "title": "Say Hello"});
    let (said, failed) = call_tool(url, token, "update_thread", rename).await;
    assert!(!failed && said.contains("\"title\":\"Say Hello\""), "{said}");
    let (said, _) = call_tool(url, token, "list_threads", json!({"query": "hello"})).await;
    let message: serde_json::Value = serde_json::from_str(&said).unwrap();
    let message = &message["threads"][0]["found"];
    assert_eq!(listed(said), std::slice::from_ref(&greeter));
    let read = json!({"thread_id": greeter, "after_position": message["position"].as_i64().unwrap() - 1, "limit": 1});
    let (said, _) = call_tool(url, token, "read_thread", read).await;
    let read: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(read["items"][0]["item_id"], message["item_id"]);
    let (said, failed) = call_tool(url, token, "read_thread", json!({"thread_id": "current"})).await;
    assert!(!failed && said.contains(&format!("\"id\":\"{caller}\"")), "{said}");

    let rename = json!({"thread_id": greeter, "title": "Zebra crossing"});
    let (said, failed) = call_tool(url, token, "update_thread", rename).await;
    assert!(!failed, "{said}");
    let titled = listed(call_tool(url, token, "list_threads", json!({"query": "crossing zebra"})).await.0);
    assert_eq!(titled, [greeter]);
    let query = json!({"query": "color"});
    let without_agents = listed(call_tool(url, token, "list_threads", query).await.0);
    assert!(!without_agents.is_empty() && !without_agents.contains(&child.id), "{without_agents:?}");
    let query = json!({"query": "color", "agents": true});
    let with_agents = listed(call_tool(url, token, "list_threads", query).await.0);
    assert!(with_agents.contains(&child.id), "{with_agents:?}");
    let (said, failed) = call_tool(url, token, "update_thread", json!({"project": "No project"})).await;
    assert!(failed && said.contains("Move it once its turn has ended"), "{said}");
}

#[tokio::test]
async fn stopping_a_thread_stops_the_agents_it_started_and_deleting_it_deletes_them() {
    let (harness, connection, mut list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread, "Ask a supervised agent").await;
    let child = thread_where(&mut list, |thread| thread.parent.is_some() && thread.needs_approval).await;
    assert_eq!(child.access, AgentAccess::Supervised);

    assert_eq!(connection.request(&Request::Stop { thread_id: parent.clone() }).await.unwrap(), Message::Ok);
    thread_where(&mut list, |thread| thread.id == child.id && !thread.running).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let transcript = finished_transcript(&connection, &parent).await;
    assert!(notices(&transcript).is_empty(), "a stop the user made isn't told to the agent");

    let delete = Request::Delete { thread_id: parent.clone() };
    assert_eq!(connection.request(&delete).await.unwrap(), Message::Ok);
    let mut deleted = Vec::new();
    while deleted.len() < 2 {
        if let Message::ThreadDeleted { thread_id } = next(&mut list).await {
            deleted.push(thread_id);
        }
    }
    assert_eq!(deleted, [child.id, parent]);
}

/// What the `motile` MCP server answers a request of an agent's with.
async fn ask_motile(url: &str, token: &str, method: &str, params: serde_json::Value) -> serde_json::Value {
    motile_protocol::tls::install();
    let client = reqwest::Client::new();
    let post = |body: serde_json::Value| {
        client
            .post(url)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .bearer_auth(token)
            .json(&body)
            .send()
    };
    let client_info = json!({"name": "test", "version": "1"});
    let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client_info}});
    post(initialize).await.unwrap();
    let request = json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params});
    let mut answer: serde_json::Value = post(request).await.unwrap().json().await.unwrap();
    answer["result"].take()
}

/// Calls a tool of the `motile` MCP server, as an agent does, and returns what it answered and
/// whether that is an error.
async fn call_tool(url: &str, token: &str, name: &str, arguments: serde_json::Value) -> (String, bool) {
    let result = ask_motile(url, token, "tools/call", json!({"name": name, "arguments": arguments})).await;
    (result["content"][0]["text"].as_str().unwrap_or_default().to_string(), result["isError"] == true)
}

#[tokio::test]
async fn an_agent_follows_any_thread_and_starts_agents_only_on_accounts_that_exist() {
    let (harness, connection, mut list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    send(&connection, None, new_thread, "Ask agents in the background").await;
    let child = thread_where(&mut list, |thread| thread.parent.is_some()).await;

    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let other = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &other).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    assert_eq!(server["tool_timeout_sec"], 3900);
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    let (said, failed) = call_tool(url, token, "agent_status", json!({"ids": [child.id]})).await;
    assert!(!failed && said.contains(&child.id), "{said}");
    let (said, failed) = call_tool(url, token, "agent_status", json!({"ids": [&child.id[..8]]})).await;
    assert!(!failed && said.contains(&child.id), "the first 8 characters of its id find it: {said}");
    let (said, failed) = call_tool(url, token, "agent_status", json!({"ids": [&child.id[..7]]})).await;
    assert!(failed && said.contains("at least the first 8 characters"), "{said}");
    let (said, failed) = call_tool(url, token, "agent_status", json!({"ids": ["nope-nope"]})).await;
    assert!(failed && said.starts_with("Your server has no thread whose id is or starts with nope-nope"), "{said}");

    // How far it got, as Codex last said: its last call read 14,800 tokens and wrote 240.
    let (said, failed) = call_tool(url, token, "agent_status", json!({"ids": [other]})).await;
    assert!(!failed, "{said}");
    let state = &serde_json::from_str::<serde_json::Value>(&said).unwrap()[0];
    assert_eq!(state["context"], json!({"tokens": 15040, "window": 258400, "percent": 6}));
    assert!(state["tools"].as_u64().is_some_and(|tools| tools > 0), "{state}");
    assert!(state["elapsed_seconds"].is_u64() && state.get("activity").is_none(), "{state}");
    let (said, _) = call_tool(url, token, "list_threads", json!({})).await;
    let listed: serde_json::Value = serde_json::from_str(&said).unwrap();
    let listed = listed["threads"].as_array().unwrap().iter().find(|thread| thread["id"] == other).unwrap();
    assert_eq!((&listed["context"], &listed["tools"]), (&state["context"], &state["tools"]));
    // It follows another's agent, but only the user allows what that one asks, full access or not.
    let approve = json!({"id": child.id, "approval_id": "nope", "allow": true});
    let (said, failed) = call_tool(url, token, "approve_agent", approve).await;
    assert!(failed && said.contains("only allow or refuse what a thread you started"), "{said}");
    // A thread it made the sidebar lists is still its own to allow, unlike the user's.
    let (said, failed) = call_tool(url, token, "create_thread", json!({"prompt": "Say hello"})).await;
    assert!(!failed, "{said}");
    let created: serde_json::Value = serde_json::from_str(&said).unwrap();
    let approve = json!({"id": created["id"], "approval_id": "nope", "allow": true});
    let (said, failed) = call_tool(url, token, "approve_agent", approve).await;
    assert!(failed && said.contains("no longer waits for that approval"), "{said}");
    let start = json!({"prompt": "Look over greet.py", "account": "nope"});
    let (said, failed) = call_tool(url, token, "start_agent", start).await;
    assert!(failed && said.contains("no account called nope"), "{said}");
    let start = json!({"prompt": "Look over greet.py", "access": "everything"});
    let (said, failed) = call_tool(url, token, "start_agent", start).await;
    assert!(failed && said.contains("access is supervised"), "{said}");

    let (said, failed) = call_tool(url, token, "list_accounts", json!({})).await;
    let accounts: serde_json::Value = serde_json::from_str(&said).unwrap();
    let named: Vec<(&str, bool)> = accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| (account["agent"].as_str().unwrap(), account["yours"] == true))
        .collect();
    assert!(!failed);
    assert_eq!(named, [("claude", false), ("codex", true), ("antigravity", false), ("opencode", false)]);
    let codex = &accounts["accounts"][1]["resets"][0];
    assert_eq!((codex["id"].as_str(), codex["refills"].as_str()), (Some("credit-1"), Some("every limit")));

    let (said, failed) = call_tool(url, token, "use_limit_reset", json!({})).await;
    assert!(!failed && said.contains(r#""used":true"#), "{said}");
    let used = harness.recorded_requests("account/rateLimitResetCredit/consume");
    assert_eq!(used.last().unwrap()["creditId"], "credit-1", "its own account's reset it can use now");

    let greeter = created["id"].as_str().unwrap();
    finished_transcript(&connection, greeter).await;
    let (said, failed) = call_tool(url, token, "compact_agent", json!({"id": greeter})).await;
    assert!(!failed, "{said}");
    let compacted =
        |transcript: &Transcript| transcript.items.iter().any(|item| matches!(item.kind, ItemKind::Compaction { .. }));
    transcript_once(&connection, greeter, compacted).await;
}

#[tokio::test]
async fn an_agent_names_the_gateway_account_of_the_agent_it_asks_for() {
    let (harness, connection, mut list) = with_children().await;
    harness.serve_gateway().await;
    harness.access.set_gateway(Some(DeviceKey::generate().public()));
    accounts_until(&mut list, &["claude", "gateway-claude", "codex", "gateway-codex", "antigravity", "opencode"]).await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    // Past the account, the access it can't have is what stops it.
    let start = json!({"prompt": "Look over greet.py", "account": "Gateway", "agent": "codex", "access": "everything"});
    let (said, failed) = call_tool(url, token, "start_agent", start).await;
    assert!(failed && said.contains("access is supervised"), "{said}");
}

// ---- copies of the account's threads on its other servers ----

/// The servers as a client connected to all of them sees them, by their keys.
async fn peers(servers: &[&Harness]) -> HashMap<String, Connection> {
    let mut peers = HashMap::new();
    for server in servers {
        peers.insert(server.server_key.public(), server.connect().await);
    }
    peers
}

fn named(servers: &[&Harness]) -> HashMap<String, Origin> {
    let origin = |(index, server): (usize, &&Harness)| {
        (server.server_key.public(), Origin { name: format!("server-{index}"), platform: "linux".into() })
    };
    servers.iter().enumerate().map(origin).collect()
}

async fn copies(connection: &Connection, origin: &Harness) -> (Vec<Project>, Vec<Thread>) {
    let request = Request::Copies { origin: origin.server_key.public() };
    match connection.request(&request).await.unwrap() {
        Message::Copies { projects, threads, .. } => (projects, threads),
        other => panic!("unexpected answer to copies: {other:?}"),
    }
}

async fn copied_transcript(connection: &Connection, origin: &Harness, thread_id: &str) -> Vec<Item> {
    let request = Request::OpenCopy { origin: origin.server_key.public(), thread_id: thread_id.to_string() };
    let mut follow = connection.follow(&request).await.unwrap();
    let mut items = Vec::new();
    while let Some(message) = follow.next().await.unwrap() {
        let Message::Items { items: piece } = message else { panic!("a copy's transcript comes as items") };
        items.extend(piece);
    }
    items
}

#[tokio::test]
async fn a_servers_threads_are_copied_to_the_accounts_other_servers_and_their_deletes_too() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = a.another("fixtures/read-and-bash.jsonl").await;
    let on_a = a.connect().await;
    let kept = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Look around").await;
    let deleted = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Look again").await;
    let transcript = finished_transcript(&on_a, &kept).await;
    finished_transcript(&on_a, &deleted).await;
    // Titled from the transcript once its turn ends, which would be a change after the last round.
    titles_written(&a, &[&kept, &deleted]).await;

    let round = relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;
    assert!(round.changed.contains(&a.server_key.public()));

    let on_b = b.connect().await;
    let (projects, threads) = copies(&on_b, &a).await;
    let shown: Vec<(&str, bool)> = projects.iter().map(|project| (project.name.as_str(), project.no_project)).collect();
    assert_eq!(shown, vec![("No project", true), ("project", false)]);
    let mut ids: Vec<&str> = threads.iter().map(|thread| thread.id.as_str()).collect();
    ids.sort();
    let mut expected = vec![kept.as_str(), deleted.as_str()];
    expected.sort();
    assert_eq!(ids, expected);
    assert_eq!(copied_transcript(&on_b, &a, &kept).await, transcript.items);

    assert_eq!(update(&on_a, &deleted, ThreadChange::default()).await, Message::Ok);
    assert_eq!(on_a.request(&Request::Delete { thread_id: deleted.clone() }).await.unwrap(), Message::Ok);
    let again = relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;
    assert!(again.changed.contains(&a.server_key.public()));
    let (_, threads) = copies(&on_b, &a).await;
    assert_eq!(threads.iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), vec![kept.as_str()]);
    assert!(copied_transcript(&on_b, &a, &deleted).await.is_empty());

    // A round with nothing new moves nothing.
    let quiet = relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;
    assert!(quiet.changed.is_empty());
}

#[tokio::test]
async fn a_removed_servers_threads_reach_a_new_server_from_a_copy_and_are_searched_there() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = a.another("fixtures/read-and-bash.jsonl").await;
    let on_a = a.connect().await;
    let thread_id = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Find the needle").await;
    let transcript = finished_transcript(&on_a, &thread_id).await;
    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;

    // A is removed: no client reaches it any more, and a new server joins.
    let c = a.another("fixtures/read-and-bash.jsonl").await;
    let round = relay::round(peers(&[&b, &c]).await, named(&[&a, &b, &c]), false, |_| {}).await;
    assert!(round.changed.contains(&a.server_key.public()));
    let copy_of_a = |server: &Harness| round.marks[&server.server_key.public()].copies[&a.server_key.public()].clone();
    assert_eq!(copy_of_a(&c), copy_of_a(&b), "the round's marks say how far the copies went after it");

    let on_c = c.connect().await;
    assert_eq!(copied_transcript(&on_c, &a, &thread_id).await, transcript.items);
    let search = |removed: Vec<String>| Request::SearchThreads { query: "needle".into(), limit: 10, removed };
    let Message::ThreadMatches { matches } = on_c.request(&search(Vec::new())).await.unwrap() else { panic!() };
    assert!(matches.is_empty(), "a copy is searched only when asked to");
    let Message::ThreadMatches { matches } = on_c.request(&search(vec![a.server_key.public()])).await.unwrap() else {
        panic!("a search answers with matches")
    };
    assert_eq!(matches.len(), 1);
    assert_eq!(
        (matches[0].thread_id.as_str(), matches[0].origin.clone()),
        (thread_id.as_str(), Some(a.server_key.public()))
    );

    let usage = Request::Usage {
        since: 0.0,
        until: f64::MAX,
        bucket_secs: 86400,
        utc_offset_secs: 0,
        removed: vec![a.server_key.public()],
    };
    let Message::Usage { buckets, copies } = on_c.request(&usage).await.unwrap() else { panic!("no usage came") };
    assert!(buckets.is_empty());
    assert_eq!(copies[0].origin, a.server_key.public());
    assert!(copies[0].buckets.iter().any(|bucket| bucket.tokens.output > 0), "{copies:?}");
}

#[tokio::test]
async fn a_question_finds_messages_and_highlights_on_the_server_and_in_its_copies() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = a.another("fixtures/read-and-bash.jsonl").await;
    let on_a = a.connect().await;
    let thread_id = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Find the brass needle").await;
    let transcript = finished_transcript(&on_a, &thread_id).await;
    let asked = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::User { .. })).unwrap();
    let highlight = Request::AddHighlight {
        thread_id: thread_id.clone(),
        item_id: asked.id.clone(),
        highlight_id: "lit".into(),
        start: 9,
        end: 21,
        replaces: Vec::new(),
    };
    assert_eq!(on_a.request(&highlight).await.unwrap(), Message::Ok);
    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;

    let on_b = b.connect().await;
    let question =
        |text: &str| Question { text: text.into(), today: "Wednesday, 2026-12-30".into(), ..Question::default() };
    let look_in = |look_in, plan: &Plan| Lookup { look_in, ideas: plan.ideas.clone(), ..Lookup::default() };
    for (text, place, words) in [
        ("Where did I ask about the needle?", LookIn::Threads, "Find the brass needle"),
        ("What did I say about the needle?", LookIn::Quotes, "Find the brass needle"),
        ("What did I highlight about the needle?", LookIn::Highlights, "brass needle"),
    ] {
        let answer = on_b.request(&Request::PlanAsk { question: question(text) }).await.unwrap();
        let Message::AskPlanned { plan } = answer else { panic!("{answer:?}") };
        assert_eq!((plan.look_in, &plan.ideas), (place, &vec![vec!["needle".to_string()]]));
        for (connection, origins, origin) in
            [(&on_a, Vec::new(), None), (&on_b, vec![a.server_key.public()], Some(a.server_key.public()))]
        {
            let lookup = look_in(plan.look_in, &plan);
            let answer = connection.request(&Request::LookUp { lookup, limit: 5, origins }).await.unwrap();
            let Message::LookedUp { found, .. } = answer else { panic!("{answer:?}") };
            let found: Vec<_> = found.iter().map(|one| (&one.thread_id, &one.item_id, one.words.as_str())).collect();
            assert_eq!(found, [(&thread_id, &asked.id, words)], "{origin:?}");
        }
    }

    let answer = on_b.request(&Request::PlanAsk { question: question("Fail to answer") }).await.unwrap();
    assert!(matches!(answer, Message::Error { .. }), "{answer:?}");
    let row = |id: &str, title: &str| AskRow { id: id.into(), title: title.into(), detail: "Settings".into() };
    let rows = vec![row("fonts", "Fonts"), row("text", "Text Generation")];
    let asked = Question { rows, ..question("Where do I change text generation?") };
    let answer = on_b.request(&Request::PlanAsk { question: asked }).await.unwrap();
    let Message::AskPlanned { plan } = answer else { panic!("{answer:?}") };
    assert_eq!((plan.look_in, plan.rows), (LookIn::App, vec!["text".to_string()]));
}

#[tokio::test]
async fn a_removed_servers_thread_deleted_on_one_server_goes_from_the_others_copies() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = a.another("fixtures/read-and-bash.jsonl").await;
    let c = a.another("fixtures/read-and-bash.jsonl").await;
    let on_a = a.connect().await;
    let kept = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Look around").await;
    let gone = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Look again").await;
    finished_transcript(&on_a, &kept).await;
    finished_transcript(&on_a, &gone).await;
    relay::round(peers(&[&a, &b, &c]).await, named(&[&a, &b, &c]), false, |_| {}).await;

    // A is removed, and its thread is deleted on B.
    let on_b = b.connect().await;
    let delete = |origin: String| Request::DeleteCopy { origin, thread_id: gone.clone() };
    assert_eq!(on_b.request(&delete(a.server_key.public())).await.unwrap(), Message::Ok);
    let unknown = on_b.request(&delete(DeviceKey::generate().public())).await.unwrap();
    assert!(matches!(unknown, Message::Error { .. }), "{unknown:?}");
    relay::round(peers(&[&b, &c]).await, named(&[&a, &b, &c]), false, |_| {}).await;

    for server in [&b, &c] {
        let (_, threads) = copies(&server.connect().await, &a).await;
        assert_eq!(threads.iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), vec![kept.as_str()]);
    }
    assert!(copied_transcript(&c.connect().await, &a, &gone).await.is_empty());
}

#[tokio::test]
async fn two_clients_relaying_at_once_leave_the_same_copy_as_one() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = a.another("fixtures/read-and-bash.jsonl").await;
    let on_a = a.connect().await;
    for text in ["One", "Two", "Three"] {
        let thread_id = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, text).await;
        finished_transcript(&on_a, &thread_id).await;
    }

    tokio::join!(
        relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}),
        relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}),
    );

    let Message::Watermarks { own, .. } = on_a.request(&Request::Watermarks).await.unwrap() else { panic!() };
    let Message::Watermarks { copies: held, .. } = b.connect().await.request(&Request::Watermarks).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(held[0].watermark, own);
    let (_, threads) = copies(&b.connect().await, &a).await;
    assert_eq!(threads.len(), 3);
}

#[tokio::test]
async fn a_removed_servers_bots_are_taken_over_with_their_chats_memory_and_paused_routines() {
    let a = Harness::start(fixture(Agent::Claude), "0").await;
    let b = a.another(fixture(Agent::Claude)).await;
    let on_a = a.connect().await;
    let mut list = on_a.follow(&Request::Subscribe).await.unwrap();
    let bot = create_bot(&on_a, "Scout").await;
    bot_rested_after(&mut list, None).await;
    create_routine(&on_a, &bot.id, "Deploys", "Check the deploys", MissedRuns::Skip).await;
    let write = Request::WriteBotFile { bot_id: bot.id.clone(), file: BotFile::Memory, text: "- Fridays\n".into() };
    assert_eq!(on_a.request(&write).await.unwrap(), Message::Ok);
    let chat = finished_transcript(&on_a, &bot.chat_id).await;
    let bucket: Arc<dyn object_store::ObjectStore> = Arc::new(object_store::memory::InMemory::new());
    let home = vec![(bot.id.clone(), PathBuf::from(&bot.home))];
    homes::upload(bucket.clone(), &a.server_key.public(), home, &mut homes::Kept::default(), || true).await.unwrap();
    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;

    let ids = [bot.id.clone()];
    b.hub.restore_bots(&a.server_key.public(), &ids, bucket.clone()).await.unwrap();

    let on_b = b.connect().await;
    let restored = b.hub.bots().into_iter().find(|kept| kept.id == bot.id).expect("B runs the bot now");
    assert_eq!(routine_named(&restored, "Deploys").map(|routine| routine.enabled), Some(false));
    assert_eq!(routine_named(&restored, "Tidy memory").map(|routine| routine.enabled), Some(true));
    assert_eq!(bot_file(&on_b, &bot.id, BotFile::Memory).await, "- Fridays\n");
    assert_eq!(memory_history(&on_b, &bot.id).await.len(), memory_history(&on_a, &bot.id).await.len());
    assert_eq!(finished_transcript(&on_b, &bot.chat_id).await.texts(), chat.texts());
    assert!(b.hub.store().copied_bots(&a.server_key.public()).unwrap().is_empty(), "its copy is handed over");
    assert!(b.hub.restore_bots(&a.server_key.public(), &ids, bucket).await.is_err(), "a bot is taken over once");
}

#[tokio::test]
async fn a_removed_servers_thread_goes_on_on_another_server_with_its_history() {
    let a = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let b = Harness::with_sessions_as("fixtures/read-and-bash.jsonl", &a).await;
    let on_a = a.connect().await;
    let thread_id = send(&on_a, None, a.new_thread(&on_a, Agent::Claude).await, "Remember the word heron").await;
    let history = finished_transcript(&on_a, &thread_id).await;
    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;

    let on_b = b.connect().await;
    let new_thread = b.new_thread(&on_b, Agent::Claude).await.map(|new_thread| NewThread {
        from: Some(CopiedThread { origin: a.server_key.public(), thread_id: thread_id.clone() }),
        ..new_thread
    });
    let continued = send(&on_b, None, new_thread, "Which word was it?").await;
    let transcript = finished_transcript(&on_b, &continued).await;

    assert_eq!(transcript.user_texts(), vec!["Remember the word heron", "Which word was it?"]);
    assert_eq!(transcript.items[0].id, history.items[0].id);
    let prompts = b.recorded_prompts();
    assert!(prompts.last().unwrap().contains("Remember the word heron"), "{prompts:?}");
    assert!(prompts.last().unwrap().contains("Which word was it?"));

    let missing = b.new_thread(&on_b, Agent::Claude).await.map(|new_thread| NewThread {
        from: Some(CopiedThread { origin: "elsewhere".into(), thread_id: thread_id.clone() }),
        ..new_thread
    });
    let request = Request::Send {
        thread_id: None,
        new_thread: missing.map(Box::new),
        text: "Go on".into(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    assert!(matches!(on_b.request(&request).await.unwrap(), Message::Error { .. }));
}

#[tokio::test]
async fn a_program_keeps_its_state_and_a_message_tells_the_agent_what_it_sent() {
    let a = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let b = a.another(fixture(Agent::Claude)).await;
    let connection = a.connect().await;
    let new_thread = a.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Ask with a form").await;
    let mut follow = open(&connection, &thread_id, 0).await;
    let mut transcript = Transcript::default();
    transcript.follow_until_idle(&mut follow).await;

    let reply = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::Assistant { .. })).unwrap().clone();
    let ItemKind::Assistant { text } = &reply.kind else { unreachable!() };
    assert!(text.contains("```openui-lang\nroot = Card(") && text.contains("@ToAssistant(\"Customize my trip\""));

    let state = json!({ "$name": "Ada", "$people": 4 });
    let set = |item_id: &str, state: serde_json::Value| Request::SetUi {
        thread_id: thread_id.clone(),
        item_id: item_id.to_string(),
        block: 1,
        state,
    };
    assert_eq!(connection.request(&set(&reply.id, state.clone())).await.unwrap(), Message::Ok);
    let Message::Items { items } = next(&mut follow).await else { panic!("the change is sent to the open thread") };
    assert_eq!((items[0].id.as_str(), &items[0].ui[&1]), (reply.id.as_str(), &state));
    assert!(items[0].rev > transcript.rev);
    let reopened = finished_transcript(&connection, &thread_id).await;
    assert_eq!(reopened.items.iter().find(|item| item.id == reply.id).unwrap().ui[&1], state);
    let message_id = transcript.items[0].id.clone();
    assert!(matches!(connection.request(&set(&message_id, json!(1))).await.unwrap(), Message::Error { .. }));

    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;
    let copied = copied_transcript(&b.connect().await, &a, &thread_id).await;
    assert_eq!(copied.iter().find(|item| item.id == reply.id).unwrap().ui[&1], state);
    let on_b = b.connect().await;
    let on_copy = Request::SetUi { thread_id: thread_id.clone(), item_id: reply.id.clone(), block: 1, state: json!(2) };
    assert!(matches!(on_b.request(&on_copy).await.unwrap(), Message::Error { .. }));

    let context = json!(["User clicked: Customize my trip", { "name": { "value": "Ada", "componentType": "input" } }, { "people": 4 }]);
    let request = Request::Send {
        thread_id: Some(thread_id.clone()),
        new_thread: None,
        text: "Customize my trip".into(),
        attachments: Vec::new(),
        now: false,
        context: Some(context.clone()),
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    assert_eq!(connection.request(&request).await.unwrap(), Message::Sent { thread_id: thread_id.clone() });
    transcript.running = true;
    transcript.follow_until_idle(&mut follow).await;

    let told = format!(
        "Customize my trip\ncontext and form values = {context}\ncontext and form values = {}",
        json!({ "item": reply.id, "block": 1, "state": state })
    );
    assert_eq!(a.recorded_prompts().last().unwrap(), &told);
    let message = transcript.items.iter().rev().find(|item| matches!(item.kind, ItemKind::User { .. })).unwrap();
    let ItemKind::User { context: kept, programs, .. } = &message.kind else { unreachable!() };
    assert_eq!((kept.as_ref(), programs.len()), (Some(&context), 1));
    assert!(transcript.texts().last().unwrap().contains("name is \"Ada\", people is 4"));

    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(a.recorded_prompts().last().unwrap(), "Thanks", "a state is told once");
}

#[tokio::test]
async fn a_program_sent_mid_turn_is_patched_and_keeps_its_state_as_a_replys_does() {
    let a = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let b = a.another(fixture(Agent::Claude)).await;
    let connection = a.connect().await;
    let new_thread = a.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Send a form along the way").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts().last().unwrap(), &"A change to the form's button fits.");

    let sent = transcript.items.iter().find(|item| item.is_sent_to_user()).unwrap();
    let set = |item_id: &str, state: &serde_json::Value| Request::SetUi {
        thread_id: thread_id.clone(),
        item_id: item_id.to_string(),
        block: 1,
        state: state.clone(),
    };
    let state = json!({ "$name": "Ada", "$people": 2 });
    assert_eq!(connection.request(&set(&sent.id, &state)).await.unwrap(), Message::Ok);
    let another = transcript
        .items
        .iter()
        .find(|item| matches!(&item.kind, ItemKind::Tool { call } if call.name.ends_with("check_ui")));
    assert!(matches!(connection.request(&set(&another.unwrap().id, &state)).await.unwrap(), Message::Error { .. }));

    let reopened = finished_transcript(&connection, &thread_id).await;
    let kept = reopened.items.iter().find(|item| item.id == sent.id).unwrap();
    assert_eq!((&kept.ui[&1], kept.message()), (&state, sent.message()));
    relay::round(peers(&[&a, &b]).await, named(&[&a, &b]), false, |_| {}).await;
    let copied = copied_transcript(&b.connect().await, &a, &thread_id).await;
    assert_eq!(copied.iter().find(|item| item.id == sent.id).unwrap().ui[&1], state);

    send(&connection, Some(thread_id.clone()), None, "Plan it").await;
    finished_transcript(&connection, &thread_id).await;
    let told = json!({ "item": sent.id, "block": 1, "state": state });
    assert_eq!(a.recorded_prompts().last().unwrap(), &format!("Plan it\ncontext and form values = {told}"));
    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(a.recorded_prompts().last().unwrap(), "Thanks", "a state is told once");
}

/// A thread whose reply is a program with a form, that reply's id, and a request that sets its state.
async fn thread_with_a_form(
    harness: &Harness,
    connection: &Connection,
) -> (String, impl Fn(&serde_json::Value) -> Request) {
    let new_thread = harness.new_thread(connection, Agent::Claude).await;
    let thread_id = send(connection, None, new_thread, "Ask with a form").await;
    let transcript = finished_transcript(connection, &thread_id).await;
    let reply = transcript.items.iter().find(|item| matches!(item.kind, ItemKind::Assistant { .. })).unwrap();
    let (of, item_id) = (thread_id.clone(), reply.id.clone());
    let set = move |state: &serde_json::Value| Request::SetUi {
        thread_id: of.clone(),
        item_id: item_id.clone(),
        block: 1,
        state: state.clone(),
    };
    (thread_id, set)
}

#[tokio::test]
async fn a_message_that_waited_tells_the_state_its_program_is_in_once_the_agent_is_given_it() {
    let variables = [("FAKE_AGENT_CHILD_STEP", "0.2"), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &variables).await;
    let connection = harness.connect().await;
    let (thread_id, set) = thread_with_a_form(&harness, &connection).await;

    send(&connection, Some(thread_id.clone()), None, "Look over greet.py slowly").await;
    assert_eq!(connection.request(&set(&json!({ "$name": "Ada" }))).await.unwrap(), Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "Plan it").await;
    let state = json!({ "$name": "Ada", "$people": 0.1 + 0.2 });
    assert_eq!(connection.request(&set(&state)).await.unwrap(), Message::Ok);
    transcript_once(&connection, &thread_id, |transcript| transcript.turn_ends().len() == 3).await;

    let told = harness.recorded_prompts().pop().unwrap();
    assert!(told.starts_with("Plan it\ncontext and form values = "), "{told}");
    assert!(told.contains(&state.to_string()), "{told}");
    send(&connection, Some(thread_id.clone()), None, "Thanks").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(harness.recorded_prompts().last().unwrap(), "Thanks", "a state is told once");
}

#[tokio::test]
async fn compacting_leaves_the_state_of_a_program_for_the_next_message_to_tell() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let (thread_id, set) = thread_with_a_form(&harness, &connection).await;

    assert_eq!(connection.request(&set(&json!({ "$name": "Ada" }))).await.unwrap(), Message::Ok);
    for text in ["/compact", "Plan it"] {
        send(&connection, Some(thread_id.clone()), None, text).await;
        finished_transcript(&connection, &thread_id).await;
    }

    let told = harness.recorded_prompts();
    assert_eq!(told[told.len() - 2], "/compact");
    assert!(told.last().unwrap().contains(r#""state":{"$name":"Ada"}"#), "{told:?}");
}

#[tokio::test]
async fn a_group_chats_members_are_told_what_a_program_sent_and_fix_their_own() {
    let variables = [("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &variables).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    bots_until(&mut list, &mut HashMap::new(), |bots| {
        rests_saying(bots, &scout.id, "Hi") && rests_saying(bots, &ledger.id, "Hi")
    })
    .await;
    let group = create_group(&connection, &[&scout, &ledger]).await;

    send(&connection, Some(group.chat_id.clone()), None, "Show a broken ui").await;
    let shown = group_rested_after(&mut list, None).await;
    let said = group_said(&finished_transcript(&connection, &group.chat_id).await);
    let [_, broken, fixed, last] = &said[..] else { panic!("the member that showed it fixes it: {said:?}") };
    assert!(broken.starts_with("Scout: Scout here:") && broken.contains("BarChart"), "{said:?}");
    assert!(fixed.starts_with("Scout: ```openui-lang\nchart = Chart("), "{said:?}");
    assert_eq!(last, "Ledger: Ledger here: all good on my side.");

    let context = json!(["User clicked: Book it", { "people": 4 }]);
    let request = Request::Send {
        thread_id: Some(group.chat_id.clone()),
        new_thread: None,
        text: "Book it".into(),
        attachments: Vec::new(),
        now: false,
        context: Some(context.clone()),
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    assert!(matches!(connection.request(&request).await.unwrap(), Message::Sent { .. }));
    group_rested_after(&mut list, shown.turn_ended_at).await;
    let told = harness.recorded_prompts();
    let booked = told.iter().filter(|told| told.contains(&format!("Book it\ncontext and form values = {context}")));
    assert!(booked.count() >= 2, "each member is told: {told:?}");
}

#[tokio::test]
async fn a_program_with_errors_goes_back_to_its_agent_until_a_patch_fixes_it() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Show a broken ui").await;

    let fixed = transcript_once(&connection, &thread_id, |transcript| transcript.turn_ends().len() == 2).await;
    use motile_protocol::wire::NoticeEvent::Failed;
    assert_eq!(notices(&fixed), [("Program errors".to_string(), Failed)]);
    let repairs =
        fixed.items.iter().filter(|item| matches!(&item.kind, ItemKind::Notice { notice, .. } if notice.repair));
    assert_eq!(repairs.count(), 1);
    let told = harness.recorded_prompts();
    let asked = told.last().unwrap();
    assert!(asked.starts_with("Motile's clients can't draw all of what you showed:"), "{told:?}");
    assert!(asked.contains("- unknown-component in `chart` (BarChart): Unknown component \"BarChart\". Hint:"));
    assert!(asked.contains("- missing-required in `note` (Badge)"), "{asked}");
    let patch = fixed.texts().last().unwrap().to_string();
    assert!(patch.starts_with("```openui-lang\nchart = Chart(\"bar\""), "{patch}");

    tokio::time::sleep(Duration::from_secs(1)).await;
    let settled = finished_transcript(&connection, &thread_id).await;
    assert_eq!((settled.turn_ends().len(), notices(&settled).len()), (2, 1), "the patch fixed it");
    assert_eq!(harness.recorded_prompts().len(), 2);
}

#[tokio::test]
async fn an_agent_reads_the_guide_and_checks_a_program_before_it_shows_it() {
    let (harness, connection, _list) = with_children().await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    let program = json!({"program": "```openui-lang\nroot = Col([t, gone])\nt = Title()\n```"});
    let (said, failed) = call_tool(url, token, "check_ui", program).await;
    let checked: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(!failed, "{said}");
    assert_eq!(
        (&checked["valid"], &checked["patch"], &checked["unresolved"]),
        (&json!(false), &json!(false), &json!(["gone"]))
    );
    assert_eq!(checked["errors"][0]["code"], "missing-required", "{said}");
    assert_eq!(checked["errors"][0]["statementId"], "t", "{said}");
    let (said, _) = call_tool(url, token, "check_ui", json!({"program": "root = Col([Title(\"Hi\")])"})).await;
    assert_eq!(serde_json::from_str::<serde_json::Value>(&said).unwrap()["valid"], true, "{said}");

    let (first, failed) = call_tool(url, token, "openui_guide", json!({})).await;
    assert!(!failed && first.starts_with("You can show an answer with openui-lang"), "{first}");
    assert!(first.ends_with("read page 2 too.)"), "{first}");
    let (second, failed) = call_tool(url, token, "openui_guide", json!({"page": 2})).await;
    assert!(!failed && second.contains("## Available Tools\n"), "{second}");
    let (said, failed) = call_tool(url, token, "openui_guide", json!({"page": 9})).await;
    assert!(failed && said == "The guide has no page 9.", "{said}");
}

#[tokio::test]
async fn a_programs_tools_read_the_threads_folder_and_run_only_what_its_access_allows() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    std::fs::write(Path::new(&harness.folder("project")).join("notes.txt"), "Hello\n").unwrap();
    let tool = |tool: &str, args: serde_json::Value, confirmed: bool| Request::UiTool {
        thread_id: thread_id.clone(),
        tool: tool.to_string(),
        args,
        confirmed,
    };

    let read = connection.request(&tool("read_file", json!({ "path": "notes.txt" }), false)).await.unwrap();
    let outside = connection.request(&tool("read_file", json!({ "path": "../motile.sqlite" }), false)).await.unwrap();
    let unknown = connection.request(&tool("get_orders", json!({}), false)).await.unwrap();
    let unconfirmed = connection.request(&tool("run", json!({ "command": "touch made" }), false)).await.unwrap();
    let confirmed = connection.request(&tool("run", json!({ "command": "cat notes.txt" }), true)).await.unwrap();

    let Message::UiToolResult { result } = read else { panic!("{read:?}") };
    assert_eq!(result["text"], "Hello\n");
    assert!(matches!(outside, Message::UiToolError { code, .. } if code == "tool-error"));
    assert!(matches!(unknown, Message::UiToolError { code, .. } if code == "tool-not-found"));
    assert!(matches!(unconfirmed, Message::UiToolError { code, .. } if code == "tool-error"));
    assert!(!Path::new(&harness.folder("project")).join("made").exists(), "a supervised thread waits for the user");
    assert_eq!(
        confirmed,
        Message::UiToolResult {
            result: json!({ "exit_code": 0, "stdout": "Hello\n", "stderr": "", "truncated": false })
        }
    );
}

/// The ids of the server's accounts once the clients are told they are `wanted`, and the server.
async fn computer_use_until(list: &mut Follow, wanted: impl Fn(&ComputerUse) -> bool) -> ComputerUse {
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(list).await {
            let computer_use = server.computer_use.expect("every server can give its agents its screen");
            if wanted(&computer_use) {
                return computer_use;
            }
        }
    }
}

/// Follows the server until its computer use driver runs.
async fn computer_use_runs(connection: &Connection) {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    computer_use_until(&mut list, |computer_use| matches!(computer_use.state, ComputerUseState::Ready { .. })).await;
}

async fn turn_computer_use_on(connection: &Connection) {
    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    computer_use_runs(connection).await;
}

#[tokio::test]
async fn the_agents_started_while_computer_use_runs_get_the_driver() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    computer_use_until(&mut list, |computer_use| computer_use.state == ComputerUseState::Off).await;

    let on = connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap();
    assert_eq!(on, Message::Ok);
    let ready = computer_use_until(&mut list, |computer_use| computer_use.state != ComputerUseState::Starting).await;
    assert_eq!(ready, ComputerUse { enabled: true, state: ComputerUseState::Ready { virtual_screen: false } });
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    let turn = harness.recorded_turns().pop().unwrap();
    let config = turn.lines().skip_while(|line| *line != "--mcp-config").nth(1).unwrap();
    let driver = &serde_json::from_str::<serde_json::Value>(config).unwrap()["mcpServers"]["cua-driver"];
    // On Windows the stand-in, a script, runs under Python, which takes it first.
    let own = if cfg!(windows) { 1 } else { 0 };
    assert_eq!(driver["args"][own], "mcp", "{config}");
    assert!(turn.contains("The cua-driver tools see and use the apps"));

    let off = connection.request(&Request::SetComputerUse { enabled: false }).await.unwrap();
    assert_eq!(off, Message::Ok);
    computer_use_until(&mut list, |computer_use| computer_use.state == ComputerUseState::Off).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    assert!(!harness.recorded_turns().pop().unwrap().contains("cua-driver"), "agents started after go without");
}

#[tokio::test]
async fn codex_which_starts_with_the_driver_is_not_offered_to_ask_for_it() {
    let harness = Harness::start(fixture(Agent::Codex), "0").await;
    let connection = harness.connect().await;
    turn_computer_use_on(&connection).await;
    let new_thread = full_access(&harness, &connection, Agent::Codex).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    finished_transcript(&connection, &thread_id).await;

    let servers = &harness.recorded_requests("thread/start")[0]["config"]["mcp_servers"];
    assert!(servers["cua-driver"].is_object(), "{servers}");
    let url = servers["motile"]["url"].as_str().unwrap();
    let token = servers["motile"]["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();
    let listed = ask_motile(url, token, "tools/list", json!({})).await;
    let tools: Vec<&str> =
        listed["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert!(tools.contains(&"read_thread") && !tools.contains(&"use_screen"), "{tools:?}");
}

/// The last change of `subtype` Claude Code was given while it ran, once `wanted` holds of it.
async fn given_until(
    harness: &Harness,
    subtype: &str,
    wanted: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    for _ in 0..TIMEOUT.as_millis() / 50 {
        let given = harness.recorded_changes().into_iter().rfind(|change| change["subtype"] == subtype);
        if let Some(given) = given.filter(|given| wanted(given)) {
            return given;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Claude Code wasn't given that {subtype}: {:?}", harness.recorded_changes());
}

async fn mcp_given_until(harness: &Harness, wanted: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    given_until(harness, "mcp_set_servers", wanted).await
}

#[tokio::test]
async fn a_running_claude_code_gets_the_driver_once_it_is_ready_and_loses_it_once_it_is_off() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;

    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    let given = mcp_given_until(&harness, |given| given["servers"]["cua-driver"].is_object()).await;
    assert!(given["servers"]["motile"].is_object(), "the servers it had stay: {given}");
    assert!(given["denied_tools"].as_array().unwrap().contains(&json!("mcp__cua-driver__set_config")), "{given}");
    let allows_looking = |given: &serde_json::Value| {
        let allowed = given["settings"]["permissions"]["allow"].as_array();
        allowed.is_some_and(|allowed| allowed.contains(&json!("mcp__cua-driver__get_window_state")))
    };
    given_until(&harness, "apply_flag_settings", allows_looking).await;

    send(&connection, Some(thread_id.clone()), None, "Say hello again").await;
    finished_transcript(&connection, &thread_id).await;
    assert_eq!(harness.recorded_turns().len(), 1, "the process that ran took the driver");
    let told = harness.recorded_prompts().pop().unwrap();
    assert!(told.starts_with("Computer use is on now. The cua-driver tools see and use the apps"), "{told}");
    assert!(told.ends_with("\n\nSay hello again"), "{told}");

    assert_eq!(connection.request(&Request::SetComputerUse { enabled: false }).await.unwrap(), Message::Ok);
    mcp_given_until(&harness, |given| given["servers"]["cua-driver"].is_null()).await;
}

#[tokio::test]
async fn a_turn_a_restart_cut_off_gets_the_driver_once_it_is_ready() {
    let mut harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    computer_use_until(&mut list, |computer_use| matches!(computer_use.state, ComputerUseState::Ready { .. })).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Run greet.py").await;
    first_approval(&mut Transcript::default(), &mut open(&connection, &thread_id, 0).await).await;

    let state = harness.dir.path().join("computer-use/state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("starts-after"), "1").unwrap();
    harness.restart().await;
    let connection = harness.connect().await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while !transcript.user_texts().contains(&CONTINUE_PROMPT) {
        transcript.apply(next(&mut follow).await);
    }
    transcript.follow_until_idle(&mut follow).await;
    let turns = harness.recorded_turns();
    assert_eq!(turns.len(), 2);
    assert!(!turns[1].contains("cua-driver"), "it continued before the driver was up");
    mcp_given_until(&harness, |given| given["servers"]["cua-driver"].is_object()).await;
}

#[tokio::test]
async fn a_claude_code_that_refuses_the_driver_is_left_for_a_new_one_that_starts_with_it() {
    let variables = [("FAKE_AGENT_REFUSES_MCP", "1"), ("FAKE_AGENT_ENDS_FILE", "ends.txt")];
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &variables).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;

    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    mcp_given_until(&harness, |given| given["servers"]["cua-driver"].is_object()).await;
    // Refused, the process is let go: its input closes and it ends.
    let ended = || harness.recorded_turns_in("ends.txt").len() == 1;
    assert!(eventually(ended).await, "the process that refused was let go");
    send(&connection, Some(thread_id.clone()), None, "Say hello again").await;
    finished_transcript(&connection, &thread_id).await;
    let turns = harness.recorded_turns();
    assert_eq!(turns.len(), 2, "the next turn started a new process");
    assert!(turns[1].contains("cua-driver"), "which has the driver");
}

#[tokio::test]
async fn a_running_claude_code_gets_the_mcp_servers_of_a_gateway_that_comes_later() {
    let (gateway, _asked) = fake_gateway(Arc::new(tokio::sync::Notify::new())).await;
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Say hello").await;
    finished_transcript(&connection, &thread_id).await;

    reach(harness.endpoint.as_ref().unwrap(), &gateway);
    harness.access.set_gateway(Some(gateway.id().to_string()));
    harness.serve_gateway().await;
    let given = mcp_given_until(&harness, |given| given["servers"]["tracker"].is_object()).await;
    assert!(given["servers"]["motile"].is_object(), "{given}");
}

async fn all_servers_kept(list: &mut Follow) -> AllServers {
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(list).await {
            return server.all_servers.expect("every server keeps a copy");
        }
    }
}

#[tokio::test]
async fn a_server_keeps_the_newest_copy_of_what_every_server_has_on() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let all = |changed_at| AllServers {
        continue_after_limits: true,
        continue_after_restarts: false,
        pick_account_for_new_threads: true,
        switch_accounts_at_limits: false,
        computer_use: true,
        answer_dialogs: true,
        auto_approve: true,
        auto_update: true,
        changed_at,
        ..AllServers::default()
    };
    assert_eq!(all_servers_kept(&mut list).await, AllServers::default());

    let newer = connection.request(&Request::SetAllServers { settings: all(9.0) }).await.unwrap();
    assert_eq!(newer, Message::Ok);
    assert_eq!(all_servers_kept(&mut list).await, all(9.0));
    let older = AllServers { computer_use: false, ..all(5.0) };
    assert_eq!(connection.request(&Request::SetAllServers { settings: older }).await.unwrap(), Message::Ok);
    drop(list);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    assert_eq!(all_servers_kept(&mut list).await, all(9.0), "an older copy is ignored");
}

#[tokio::test]
async fn a_server_turns_off_what_was_turned_off_for_every_server() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let ask = async |request: Request| assert_eq!(connection.request(&request).await.unwrap(), Message::Ok);
    ask(Request::SetAutoApprove { enabled: true }).await;
    ask(Request::SetAutoUpdate { enabled: true }).await;
    let on = async || {
        let mut list = connection.follow(&Request::Subscribe).await.unwrap();
        let Message::Welcome { server, .. } = next(&mut list).await else { panic!("a server welcomes first") };
        (server.auto_approve, server.auto_update)
    };

    let mut settings = AllServers { changed_at: 5.0, ..AllServers::default() };
    ask(Request::SetAllServers { settings }).await;
    assert_eq!(on().await, (Some(true), Some(true)), "each keeps its own while none was turned off for all");
    settings.turn_off_everywhere(EveryServerSetting::AutoApprove, 9.0);
    settings.changed_at = 9.0;
    ask(Request::SetAllServers { settings }).await;
    assert_eq!(on().await, (Some(false), Some(true)));

    ask(Request::SetAutoApprove { enabled: true }).await;
    ask(Request::SetAllServers { settings: AllServers { changed_at: 12.0, ..settings } }).await;
    assert_eq!(on().await, (Some(true), Some(true)), "it goes off once, not with every copy");
}

async fn preferences_kept(list: &mut Follow) -> Preferences {
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(list).await {
            return server.preferences.expect("every server keeps a copy");
        }
    }
}

#[tokio::test]
async fn a_server_keeps_the_newest_of_each_preference() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let set = |name: &str, value: serde_json::Value, changed_at| {
        Preferences::from([(name.to_string(), Preference { value, changed_at })])
    };
    assert_eq!(preferences_kept(&mut list).await, Preferences::new());

    let steers = set("send.steers", json!(false), 9.0);
    assert_eq!(
        connection.request(&Request::SetPreferences { preferences: steers.clone() }).await.unwrap(),
        Message::Ok
    );
    assert_eq!(preferences_kept(&mut list).await, steers);
    let older = Preferences::from_iter(set("send.steers", json!(true), 5.0).into_iter().chain(set(
        "sidebar.workingShelf",
        json!(true),
        3.0,
    )));
    assert_eq!(connection.request(&Request::SetPreferences { preferences: older }).await.unwrap(), Message::Ok);
    drop(list);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let kept = preferences_kept(&mut list).await;
    assert_eq!(kept["send.steers"].value, json!(false), "an older copy of one is ignored");
    assert_eq!(kept["sidebar.workingShelf"].value, json!(true), "one it didn't have is kept");
}

#[tokio::test]
async fn a_turn_on_the_screen_keeps_the_screenshot_its_driver_showed() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let thread_id = send(&connection, None, new_thread, "Use the calculator").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    let driven = ["mcp__cua-driver__launch_app", "mcp__cua-driver__run_steps", "mcp__cua-driver__hotkey"];
    assert_eq!(transcript.tools(), driven.map(|name| (name, ToolStatus::Succeeded)));
    let shown: Vec<usize> = transcript.items.iter().map(|item| item.media.len()).filter(|count| *count > 0).collect();
    assert_eq!(shown, vec![1], "the screenshot is kept with the call that showed it");
}

async fn accounts_until(list: &mut Follow, wanted: &[&str]) -> ServerInfo {
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(list).await {
            let ids: Vec<&str> = server.agent_accounts.iter().map(|account| account.id.as_str()).collect();
            if ids == wanted {
                return server;
            }
        }
    }
}

#[tokio::test]
async fn the_gateway_accounts_are_there_while_the_account_has_a_gateway() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    harness.serve_gateway().await;
    let connection = harness.connect().await;
    let project = harness.project(&connection).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    accounts_until(&mut list, &["claude", "codex", "antigravity", "opencode"]).await;

    harness.access.set_gateway(Some(DeviceKey::generate().public()));
    let server =
        accounts_until(&mut list, &["claude", "gateway-claude", "codex", "gateway-codex", "antigravity", "opencode"])
            .await;
    let gateway = &server.agent_accounts[1];
    assert!(
        gateway.gateway && gateway.name == "Gateway" && Path::new(&gateway.folder).ends_with("gateway/claude"),
        "{gateway:?}"
    );
    let config = std::fs::read_to_string(harness.dir.path().join("gateway/codex/config.toml")).unwrap();
    assert!(config.contains("model_provider = \"motile\""), "{config}");

    let removed = connection.request(&Request::RemoveAgentAccount { id: "gateway-claude".into() }).await.unwrap();
    assert!(matches!(removed, Message::Error { .. }), "{removed:?}");
    let renamed = AgentAccount { name: "Mine".into(), ..gateway.clone() };
    let saved = connection.request(&Request::SaveAgentAccount { account: renamed }).await.unwrap();
    assert!(matches!(saved, Message::Error { .. }), "{saved:?}");
    let made = connection.request(&Request::MakeAgentAccountDefault { id: "gateway-claude".into() }).await.unwrap();
    assert_eq!(made, Message::Ok);
    accounts_until(&mut list, &["gateway-claude", "claude", "codex", "gateway-codex", "antigravity", "opencode"]).await;

    let new_thread = NewThread {
        id: None,
        project_id: project.id,
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Full,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    };
    let skills = |folder: &str| harness.dir.path().join(folder).join("skills");
    for skill in [skills(".claude").join("deploy"), skills("gateway/claude").join("ship-it")] {
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "Added while the server runs").unwrap();
    }
    let thread_id = send(&connection, None, Some(new_thread), "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    assert!(skills("gateway/claude").join("deploy/SKILL.md").is_file(), "the usual skills are offered");
    assert!(!skills(".claude").join("ship-it").exists(), "a regular account is left as it is");
    let thread = loop {
        if let Message::ThreadUpsert { thread } = next(&mut list).await
            && thread.id == thread_id
        {
            break thread;
        }
    };
    assert_eq!(thread.agent_account, "gateway-claude", "a new thread starts on the default account");

    harness.access.set_gateway(None);
    let (mut listed, mut moved) = (false, false);
    while !listed || !moved {
        match next(&mut list).await {
            Message::Server { server } => {
                let ids: Vec<String> = server.agent_accounts.into_iter().map(|account| account.id).collect();
                listed = ids == ["claude", "codex", "antigravity", "opencode"];
            }
            Message::ThreadUpsert { thread } if thread.id == thread_id => moved = thread.agent_account == "claude",
            _ => {}
        }
    }
}

/// Lets `endpoint` reach `gateway` on this machine.
fn reach(endpoint: &iroh::Endpoint, gateway: &iroh::Endpoint) {
    let port = gateway.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let lookup = iroh::address_lookup::MemoryLookup::new();
    lookup.add_endpoint_info(iroh::EndpointAddr::new(gateway.id()).with_ip_addr(([127, 0, 0, 1], port).into()));
    endpoint.address_lookup().unwrap().add(lookup);
}

/// What the agents' accounts have used, once `done` says it is all there.
async fn limits_until(connection: &Connection, done: impl Fn(&[AgentLimits]) -> bool) -> Vec<AgentLimits> {
    let read = async {
        loop {
            let Message::Limits { agents, .. } = connection.request(&Request::Limits).await.unwrap() else {
                panic!("no limits came")
            };
            if done(&agents) {
                return agents;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, read).await.expect("the limits came")
}

#[tokio::test]
async fn a_restarted_server_reads_what_the_gateways_accounts_used_once_the_gateway_answers() {
    let (gateway, _asked) = fake_gateway(Arc::new(tokio::sync::Notify::new())).await;
    let mut harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    reach(harness.endpoint.as_ref().unwrap(), &gateway);
    harness.access.set_gateway(Some(gateway.id().to_string()));
    harness.serve_gateway().await;
    let connection = harness.connect().await;
    let pinned = |agents: &[AgentLimits]| {
        agents.iter().any(|limits| limits.account_name == "work@example.com" && limits.error.is_none())
    };
    limits_until(&connection, pinned).await;
    drop(connection);

    // As the server starts: it reads the limits before it reaches the gateway, with the Gateway
    // accounts it kept already offered. The old server's way to the gateway can hold its port a
    // while, so it comes back on another.
    harness.address.direct = None;
    harness.restart().await;
    let connection = harness.connect().await;
    let Message::Limits { agents, .. } = connection.request(&Request::Limits).await.unwrap() else {
        panic!("no limits came")
    };
    assert!(!pinned(&agents), "the gateway's accounts aren't listed yet: {agents:?}");
    reach(harness.endpoint.as_ref().unwrap(), &gateway);
    harness.access.set_gateway(Some(gateway.id().to_string()));
    harness.serve_gateway().await;
    let agents = limits_until(&connection, pinned).await;
    assert!(agents.iter().any(|limits| limits.account_name == "Gateway"), "{agents:?}");

    // Each time the server lists the gateway's accounts, the pinned one says what it has used then.
    let used = |agents: &[AgentLimits]| {
        let pinned = agents.iter().find(|limits| limits.account_name == "work@example.com");
        pinned.and_then(|limits| limits.windows.first()).map(|window| window.used_percent)
    };
    let before = used(&agents).expect("the pinned account says what it has used");
    harness.hub.follow_gateway().await;
    let Message::Limits { agents, .. } = connection.request(&Request::Limits).await.unwrap() else {
        panic!("no limits came")
    };
    assert!(used(&agents).is_some_and(|now| now > before), "{before} then {agents:?}");
}

/// A server whose Claude Code lists the MCP servers it is given, once it offers the Gateway accounts,
/// with a connection to it, a thread to start and the gateway, which answers every request.
async fn on_a_gateway(mcp_servers: &'static [&'static str]) -> (Harness, Connection, NewThread, iroh::Endpoint) {
    let answers = Arc::new(tokio::sync::Notify::new());
    let (gateway, _asked) = fake_gateway_with(answers.clone(), mcp_servers).await;
    tokio::spawn(async move {
        loop {
            answers.notify_waiters();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let harness = Harness::start_with(
        fixture(Agent::Claude),
        "0",
        &[("FAKE_AGENT_MCP_FILE", "asked.txt"), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")],
    )
    .await;
    reach(harness.endpoint.as_ref().unwrap(), &gateway);
    harness.access.set_gateway(Some(gateway.id().to_string()));
    harness.serve_gateway().await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(&mut list).await
            && server.agent_accounts.iter().any(|account| account.id == "gateway-claude")
        {
            return (harness, connection, new_thread, gateway);
        }
    }
}

/// How often the last process was asked of its MCP servers before its first prompt, and when that came.
fn first_prompt(harness: &Harness) -> (usize, SystemTime) {
    let prompts = std::fs::read_to_string(harness.dir.path().join("asked.txt")).unwrap();
    let (asked, at) = prompts.lines().last().unwrap().split_once(' ').unwrap();
    (asked.parse().unwrap(), SystemTime::UNIX_EPOCH + Duration::from_secs_f64(at.parse().unwrap()))
}

fn assert_waited_whole(harness: &Harness, sent: SystemTime) {
    let waited = first_prompt(harness).1.duration_since(sent).unwrap();
    assert!(
        waited >= Duration::from_secs(2),
        "more MCP servers or tools may still come, yet it waited only {waited:?}"
    );
}

#[tokio::test]
async fn a_gateway_threads_prompt_goes_out_once_motiles_own_server_is_all_there_is_and_ready() {
    let (harness, connection, new_thread, _gateway) = on_a_gateway(&[]).await;
    let start = async |account: &str| {
        let new_thread = NewThread { agent_account: Some(account.into()), ..new_thread.clone() };
        let thread_id = send(&connection, None, Some(new_thread), "Say hello").await;
        finished_transcript(&connection, &thread_id).await;
        (thread_id, first_prompt(&harness).0)
    };
    let (mut thread_id, mut asked) = start("gateway-claude").await;
    let mut tries = 0;
    // An agent that takes two seconds to start is asked as often as one that waits them, so a busy
    // machine gets more tries.
    while asked >= 8 {
        tries += 1;
        assert!(tries < 10, "the prompt always waited, though there was nothing to wait for");
        (thread_id, asked) = start("gateway-claude").await;
    }
    let sent = SystemTime::now();
    start("claude").await;
    assert_waited_whole(&harness, sent);

    // A thread that leaves the gateway waits as its new account does.
    let sent = SystemTime::now();
    send_picking(&connection, &thread_id, picking(Agent::Claude, None), false, "Say hello again").await;
    finished_transcript(&connection, &thread_id).await;
    assert_waited_whole(&harness, sent);
}

#[tokio::test]
async fn a_gateway_thread_with_another_mcp_server_waits_as_long_as_ever() {
    let (harness, connection, new_thread, _gateway) = on_a_gateway(&["tracker"]).await;
    for _ in 0..2 {
        let new_thread = NewThread { agent_account: Some("gateway-claude".into()), ..new_thread.clone() };
        let sent = SystemTime::now();
        let thread_id = send(&connection, None, Some(new_thread), "Say hello").await;
        finished_transcript(&connection, &thread_id).await;
        assert_waited_whole(&harness, sent);
    }
}

#[tokio::test]
async fn what_happens_while_claude_code_waits_for_its_mcp_servers_is_carried_out_in_order() {
    for mcp_servers in [&[][..], &["tracker"]] {
        let (harness, connection, new_thread, _gateway) = on_a_gateway(mcp_servers).await;
        let account = "gateway-claude";
        let new_thread = || Some(NewThread { agent_account: Some(account.into()), ..new_thread.clone() });
        let thread_id = send(&connection, None, new_thread(), "Say one").await;
        let same = || RunSettings { agent_account: account.into(), ..picking(Agent::Claude, None) };
        send_picking(&connection, &thread_id, same(), true, "Say two").await;
        send_picking(&connection, &thread_id, same(), true, "Say three").await;
        let transcript = finished_transcript(&connection, &thread_id).await;
        assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
        assert_eq!(harness.recorded_prompts(), ["Say one", "Say two", "Say three"]);

        let stopped = send(&connection, None, new_thread(), "Say hello").await;
        connection.request(&Request::Stop { thread_id: stopped.clone() }).await.unwrap();
        finished_transcript(&connection, &stopped).await;
        let went_on = turn(&connection, &stopped, "Say hello again").await;
        assert!(went_on.errors().is_empty(), "{:?}", went_on.errors());

        let crashed = send(&connection, None, new_thread(), "Now crash before taking this").await;
        assert_eq!(finished_transcript(&connection, &crashed).await.errors().len(), 1);
        turn(&connection, &crashed, "Say hello").await;
        assert!(harness.recorded_prompts().last().unwrap().contains("Say hello"));
    }
}

#[tokio::test]
async fn a_gateway_threads_limit_resets_when_the_gateway_said() {
    let (gateway, _asked) = fake_gateway(Arc::new(tokio::sync::Notify::new())).await;
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    reach(harness.endpoint.as_ref().unwrap(), &gateway);
    harness.access.set_gateway(Some(gateway.id().to_string()));
    harness.serve_gateway().await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await.unwrap();
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    loop {
        if let Message::Server { server } | Message::Welcome { server, .. } = next(&mut list).await
            && server.agent_accounts.iter().any(|account| account.id == "gateway-claude")
        {
            break;
        }
    }

    let new_thread = NewThread { agent_account: Some("gateway-claude".into()), ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Over the gateway's limit").await;
    let limited = loop {
        if let Message::ThreadUpsert { thread } = next(&mut list).await
            && thread.id == thread_id
            && thread.interruption.is_some()
        {
            break thread;
        }
    };
    assert!(
        matches!(limited.interruption, Some(Interruption::Limit { resets_at: Some(at), continues: true }) if at == GATEWAY_RESET),
        "{:?}",
        limited.interruption
    );
}

/// When the fake gateway says the limit of a message over it resets.
const GATEWAY_RESET: f64 = 4_000_000_000.0;

/// How many times a fake gateway listed its accounts, which its account says it has used of its
/// session, so that each listing says more.
static LISTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What the fake gateway was asked, with the body of each HTTP request.
type Asked = mpsc::UnboundedReceiver<(GatewayRequest, Vec<u8>)>;

/// A gateway that answers an HTTP request with two pieces of a stream, the second once `release`
/// is notified, echoes a WebSocket's texts, and says its pool's limits.
async fn fake_gateway(release: Arc<tokio::sync::Notify>) -> (iroh::Endpoint, Asked) {
    fake_gateway_with(release, &["tracker"]).await
}

async fn fake_gateway_with(
    release: Arc<tokio::sync::Notify>,
    mcp_servers: &'static [&'static str],
) -> (iroh::Endpoint, Asked) {
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .alpns(vec![motile_protocol::GATEWAY_ALPN.to_vec()])
        .bind()
        .await
        .unwrap();
    let (asked, asks) = mpsc::unbounded_channel();
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        while let Some(incoming) = accepting.accept().await {
            let Ok(connection) = incoming.await else { continue };
            let (asked, release) = (asked.clone(), release.clone());
            tokio::spawn(async move {
                while let Ok((send, recv)) = connection.accept_bi().await {
                    tokio::spawn(answer_as_gateway(send, recv, asked.clone(), release.clone(), mcp_servers));
                }
            });
        }
    });
    (endpoint, asks)
}

async fn answer_as_gateway(
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
    asked: mpsc::UnboundedSender<(GatewayRequest, Vec<u8>)>,
    release: Arc<tokio::sync::Notify>,
    mcp_servers: &[&str],
) {
    let request: GatewayRequest = read_frame(&mut recv).await.unwrap().unwrap();
    match &request {
        GatewayRequest::Http { .. } => {
            let body = recv.read_to_end(1 << 20).await.unwrap();
            if String::from_utf8_lossy(&body).contains("gateway's limit") {
                let reset = (GATEWAY_RESET as u64).to_string();
                let head = vec![("anthropic-ratelimit-unified-reset".to_string(), reset)];
                write_frame(&mut send, &GatewayReply::HttpHead { status: 429, headers: head, account: None })
                    .await
                    .unwrap();
                send.write_all(
                    br#"{"type":"error","error":{"type":"rate_limit_error","message":"work is at its limit."}}"#,
                )
                .await
                .unwrap();
                send.finish().unwrap();
                return;
            }
            asked.send((request, body)).unwrap();
            let head = vec![("content-type".to_string(), "text/event-stream".to_string())];
            write_frame(&mut send, &GatewayReply::HttpHead { status: 200, headers: head, account: None })
                .await
                .unwrap();
            send.write_all(b"data: first\n\n").await.unwrap();
            release.notified().await;
            send.write_all(b"data: second\n\n").await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::WebSocket { .. } => {
            asked.send((request, vec![])).unwrap();
            write_frame(&mut send, &GatewayReply::WebSocketOpen { headers: vec![], account: None }).await.unwrap();
            while let Ok(Some(message)) = read_frame::<_, WsMessage>(&mut recv).await {
                let WsMessage::Text { text } = message else { break };
                write_frame(&mut send, &WsMessage::Text { text: format!("echo {text}") }).await.unwrap();
            }
            let _ = send.finish();
        }
        GatewayRequest::Pool { agent } => {
            let limits = AgentLimits {
                agent: *agent,
                account_name: "work".into(),
                account: Some("work@example.com".into()),
                plan: Some("Pro".into()),
                windows: vec![],
                resets: vec![],
                error: None,
                next_account: None,
            };
            write_frame(&mut send, &GatewayReply::Pool { limits: Some(limits) }).await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::Accounts => {
            let account = GatewayAccount {
                id: "org-1".into(),
                agent: Agent::Claude,
                name: "work@example.com".into(),
                email: Some("work@example.com".into()),
                plan: Some("Max 20x".into()),
                priority: 0,
                enabled: true,
                status: AccountStatus::Ready,
                windows: vec![LimitWindow {
                    label: "Session".into(),
                    used_percent: LISTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as f64,
                    resets_at: None,
                    window_secs: None,
                    warning: false,
                }],
                reset_credits: 0,
                resets: vec![],
                threads: 0,
                next: true,
            };
            write_frame(&mut send, &GatewayReply::Accounts { accounts: vec![account] }).await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::McpServers => {
            let mcp_servers = mcp_servers.iter().map(|slug| slug.to_string()).collect();
            write_frame(&mut send, &GatewayReply::McpServers { mcp_servers }).await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::Mcp { .. } => {
            let body = recv.read_to_end(1 << 20).await.unwrap();
            asked.send((request, body)).unwrap();
            let head = vec![("content-type".to_string(), "application/json".to_string())];
            write_frame(&mut send, &GatewayReply::HttpHead { status: 200, headers: head, account: None })
                .await
                .unwrap();
            send.write_all(br#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#).await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::UseReset { reset, .. } => {
            let reply = match reset.as_str() {
                "gone" => GatewayReply::Error { message: "This account no longer has that reset.".into() },
                _ => GatewayReply::Ok,
            };
            asked.send((request.clone(), Vec::new())).unwrap();
            write_frame(&mut send, &reply).await.unwrap();
            send.finish().unwrap();
        }
        GatewayRequest::Manage { .. } => panic!("a server never manages the gateway"),
    }
}

#[tokio::test]
async fn an_agents_request_reaches_the_gateway_as_its_threads_and_streams_back() {
    let release = Arc::new(tokio::sync::Notify::new());
    let (gateway_endpoint, mut asked) = fake_gateway(release.clone()).await;
    let gateway_port = gateway_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let endpoint = motile_server::serve::bind(&DeviceKey::generate(), &options).await.unwrap();
    let lookup = iroh::address_lookup::MemoryLookup::new();
    lookup.add_endpoint_info(
        iroh::EndpointAddr::new(gateway_endpoint.id()).with_ip_addr(([127, 0, 0, 1], gateway_port).into()),
    );
    endpoint.address_lookup().unwrap().add(lookup);

    let (gateway_key, key) = tokio::sync::watch::channel(Some(gateway_endpoint.id().to_string()));
    let tunnel = gateway::Tunnel::new(endpoint, key);
    let tokens = Arc::new(mcp::Tokens::default());
    let token = tokens.mint("thread-1");
    let folder = tempfile::tempdir().unwrap();
    let port =
        gateway::serve(tunnel.clone(), tokens, "own".to_string(), folder.path(), std::sync::Weak::new()).await.unwrap();

    motile_protocol::tls::install();
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/claude/v1/messages?beta=true");
    let post = || client.post(&url).header("anthropic-version", "2023-06-01").body(r#"{"model":"claude-opus-5-5"}"#);
    let mut response = tokio::time::timeout(TIMEOUT, post().bearer_auth(&token).send()).await.unwrap().unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let first = tokio::time::timeout(TIMEOUT, response.chunk()).await.unwrap().unwrap();
    assert_eq!(first.as_deref(), Some(&b"data: first\n\n"[..]), "the first piece arrives before the second is sent");
    release.notify_one();
    let mut rest = Vec::new();
    while let Some(chunk) = tokio::time::timeout(TIMEOUT, response.chunk()).await.unwrap().unwrap() {
        rest.extend_from_slice(&chunk);
    }
    assert_eq!(rest, b"data: second\n\n");
    let (request, body) = asked.recv().await.unwrap();
    let GatewayRequest::Http { thread, agent, method, path, headers, pin } = request else { panic!("{request:?}") };
    assert_eq!((thread.as_str(), agent, method.as_str(), pin), ("thread-1", Agent::Claude, "POST", None));
    assert_eq!(path, "/v1/messages?beta=true");
    assert!(headers.contains(&("anthropic-version".to_string(), "2023-06-01".to_string())), "{headers:?}");
    assert!(!headers.iter().any(|(name, _)| name == "authorization"), "the token stays on the server: {headers:?}");
    assert_eq!(body, br#"{"model":"claude-opus-5-5"}"#);

    let refused = post().bearer_auth("not-a-thread").send().await.unwrap();
    assert_eq!(refused.status(), 401);

    let mut request = format!("ws://127.0.0.1:{port}/codex/responses").into_client_request().unwrap();
    request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (mut socket, _) =
        tokio::time::timeout(TIMEOUT, tokio_tungstenite::connect_async(request)).await.unwrap().unwrap();
    socket.send(WebSocketMessage::Text("hello".into())).await.unwrap();
    let echoed = tokio::time::timeout(TIMEOUT, socket.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(echoed, WebSocketMessage::Text("echo hello".into()));
    socket.close(None).await.unwrap();
    let (request, _) = asked.recv().await.unwrap();
    let GatewayRequest::WebSocket { thread, agent, path, .. } = request else { panic!("{request:?}") };
    assert_eq!((thread.as_str(), agent, path.as_str()), ("thread-1", Agent::Codex, "/responses"));

    let pool = tunnel.pool(Agent::Codex).await.unwrap().unwrap();
    assert_eq!(pool.account.as_deref(), Some("work@example.com"));
    let accounts = tunnel.accounts().await.unwrap();
    assert_eq!(accounts.iter().map(|account| account.id.as_str()).collect::<Vec<_>>(), ["org-1"]);

    tunnel.pin("thread-1", Some("org-1"));
    let pinned = tokio::time::timeout(TIMEOUT, post().bearer_auth(&token).send()).await.unwrap().unwrap();
    release.notify_one();
    let _ = pinned.bytes().await;
    let (request, _) = asked.recv().await.unwrap();
    let GatewayRequest::Http { pin, .. } = request else { panic!("{request:?}") };
    assert_eq!(pin.as_deref(), Some("org-1"), "a pinned thread's requests name its account");

    tunnel.use_reset(Agent::Claude, Some("org-1".into()), "week").await.unwrap();
    let (request, _) = asked.recv().await.unwrap();
    let used = GatewayRequest::UseReset { agent: Agent::Claude, account: Some("org-1".into()), reset: "week".into() };
    assert_eq!(request, used, "a pinned account's reset is its gateway account's");
    let gone = tunnel.use_reset(Agent::Claude, None, "gone").await.unwrap_err();
    assert_eq!(gone.to_string(), "This account no longer has that reset.");
    asked.recv().await.unwrap();

    assert_eq!(tunnel.mcp_servers().await.unwrap(), ["tracker"]);
    let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let mcp_server = client.post(gateway::mcp_server_url(port, "tracker")).bearer_auth(&token).body(list).send();
    let answered = tokio::time::timeout(TIMEOUT, mcp_server).await.unwrap().unwrap();
    assert_eq!(answered.status(), 200);
    assert!(answered.text().await.unwrap().contains("\"tools\""));
    let (request, body) = asked.recv().await.unwrap();
    let GatewayRequest::Mcp { thread, mcp_server, method, headers } = request else { panic!("{request:?}") };
    assert_eq!((thread.as_str(), mcp_server.as_str(), method.as_str()), ("thread-1", "tracker", "POST"));
    assert!(!headers.iter().any(|(name, _)| name == "authorization"), "the token stays on the server: {headers:?}");
    assert_eq!(body, list.as_bytes());

    gateway_key.send(None).unwrap();
    let without = post().bearer_auth(&token).send().await.unwrap();
    assert_eq!(without.status(), 503);
    assert!(without.text().await.unwrap().contains("no gateway"));
}

/// A gateway on `alpn` that echoes a WebSocket's texts, packed when `alpn` takes them so, and says
/// of each text it got whether it came packed.
async fn echoing_gateway(alpn: &'static [u8]) -> (iroh::Endpoint, mpsc::UnboundedReceiver<bool>) {
    let endpoint =
        iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).alpns(vec![alpn.to_vec()]).bind().await.unwrap();
    let (got, packed) = mpsc::unbounded_channel();
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        let Some(incoming) = accepting.accept().await else { return };
        let connection = incoming.await.unwrap();
        let (mut send, mut recv) = connection.accept_bi().await.unwrap();
        let _: GatewayRequest = read_frame(&mut recv).await.unwrap().unwrap();
        write_frame(&mut send, &GatewayReply::WebSocketOpen { headers: vec![], account: None }).await.unwrap();
        let packs = alpn == motile_protocol::GATEWAY_ALPN_PACKED;
        loop {
            let mut header = [0u8; 4];
            if recv.read_exact(&mut header).await.is_err() {
                break;
            }
            let header = u32::from_be_bytes(header);
            let mut body = vec![0u8; (header & !(1 << 31)) as usize];
            recv.read_exact(&mut body).await.unwrap();
            let came_packed = header >> 31 == 1;
            let json = if came_packed { zstd::stream::decode_all(body.as_slice()).unwrap() } else { body };
            let WsMessage::Text { text } = serde_json::from_slice(&json).unwrap() else { break };
            got.send(came_packed).unwrap();
            let echo = WsMessage::Text { text };
            motile_protocol::frame::write_frame_packed(&mut send, &echo, packs).await.unwrap();
        }
        let _ = send.finish();
        connection.closed().await;
    });
    (endpoint, packed)
}

#[tokio::test]
async fn a_codex_sockets_long_messages_go_packed_only_to_a_gateway_that_takes_them() {
    let cases = [(motile_protocol::GATEWAY_ALPN_PACKED, true), (motile_protocol::GATEWAY_ALPN_ZSTD, false)];
    for (alpn, packs) in cases {
        let (gateway_endpoint, mut packed) = echoing_gateway(alpn).await;
        let gateway_port = gateway_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        let options = BindOptions { local_only: true, ..BindOptions::default() };
        let endpoint = motile_server::serve::bind(&DeviceKey::generate(), &options).await.unwrap();
        let lookup = iroh::address_lookup::MemoryLookup::new();
        lookup.add_endpoint_info(
            iroh::EndpointAddr::new(gateway_endpoint.id()).with_ip_addr(([127, 0, 0, 1], gateway_port).into()),
        );
        endpoint.address_lookup().unwrap().add(lookup);
        let (_gateway_key, key) = tokio::sync::watch::channel(Some(gateway_endpoint.id().to_string()));
        let tokens = Arc::new(mcp::Tokens::default());
        let token = tokens.mint("thread-1");
        let folder = tempfile::tempdir().unwrap();
        let tunnel = gateway::Tunnel::new(endpoint, key);
        let port =
            gateway::serve(tunnel, tokens, "own".to_string(), folder.path(), std::sync::Weak::new()).await.unwrap();

        let mut request = format!("ws://127.0.0.1:{port}/codex/responses").into_client_request().unwrap();
        request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (mut socket, _) =
            tokio::time::timeout(TIMEOUT, tokio_tungstenite::connect_async(request)).await.unwrap().unwrap();
        let file = "fn main() {\n    println!(\"hello, \\\"world\\\"\");\n}\n".repeat(40_000);
        let input = json!([{"type": "message", "role": "user", "content": [{"type": "input_text", "text": file}]}]);
        let create = json!({"type": "response.create", "model": "gpt-5", "input": input}).to_string();
        for text in [create.as_str(), "hi"] {
            socket.send(WebSocketMessage::Text(text.into())).await.unwrap();
            let echoed = tokio::time::timeout(TIMEOUT, socket.next()).await.unwrap().unwrap().unwrap();
            assert_eq!(echoed, WebSocketMessage::Text(text.into()), "it arrives whole either way");
        }
        assert_eq!(packed.recv().await, Some(packs), "a long message goes packed only on {alpn:?}");
        assert_eq!(packed.recv().await, Some(false), "a short one goes as it is");
        socket.close(None).await.unwrap();
    }
}

/// A gateway whose first `stalls` connections take requests and never answer, as one whose path died
/// does until its idle timeout, and whose later connections answer an HTTP or MCP request after `slow`.
async fn stalling_gateway(slow: Duration, stalls: usize) -> iroh::Endpoint {
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .alpns(vec![motile_protocol::GATEWAY_ALPN.to_vec()])
        .bind()
        .await
        .unwrap();
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        let mut stalling = stalls;
        while let Some(incoming) = accepting.accept().await {
            let Ok(connection) = incoming.await else { continue };
            let stalls = stalling > 0;
            stalling = stalling.saturating_sub(1);
            tokio::spawn(async move {
                let mut held = Vec::new();
                while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                    if stalls {
                        held.push((send, recv));
                        continue;
                    }
                    tokio::spawn(async move {
                        let request: GatewayRequest = read_frame(&mut recv).await.unwrap().unwrap();
                        let reply = match request {
                            GatewayRequest::McpServers => GatewayReply::McpServers { mcp_servers: vec![] },
                            GatewayRequest::Http { .. } | GatewayRequest::Mcp { .. } => {
                                recv.read_to_end(1 << 20).await.unwrap();
                                tokio::time::sleep(slow).await;
                                GatewayReply::HttpHead { status: 200, headers: vec![], account: None }
                            }
                            other => panic!("{other:?}"),
                        };
                        write_frame(&mut send, &reply).await.unwrap();
                        let _ = send.write_all(b"answered").await;
                        let _ = send.finish();
                    });
                }
            });
        }
    });
    endpoint
}

#[tokio::test]
async fn a_request_to_a_gateway_that_stopped_answering_fails_soon_and_the_next_dials_again() {
    let gateway_endpoint = stalling_gateway(Duration::from_secs(5), 1).await;
    let gateway_port = gateway_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let endpoint = motile_server::serve::bind(&DeviceKey::generate(), &options).await.unwrap();
    let lookup = iroh::address_lookup::MemoryLookup::new();
    lookup.add_endpoint_info(
        iroh::EndpointAddr::new(gateway_endpoint.id()).with_ip_addr(([127, 0, 0, 1], gateway_port).into()),
    );
    endpoint.address_lookup().unwrap().add(lookup);
    let (_gateway_key, key) = tokio::sync::watch::channel(Some(gateway_endpoint.id().to_string()));
    let tunnel = gateway::Tunnel::new(endpoint, key);
    let tokens = Arc::new(mcp::Tokens::default());
    let token = tokens.mint("thread-1");
    let folder = tempfile::tempdir().unwrap();
    let port = gateway::serve(tunnel, tokens, "own".to_string(), folder.path(), std::sync::Weak::new()).await.unwrap();

    motile_protocol::tls::install();
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/claude/v1/messages");
    let post = || client.post(&url).bearer_auth(&token).body("{}").send();
    let asked = std::time::Instant::now();
    let stalled = tokio::time::timeout(Duration::from_secs(30), post()).await.unwrap().unwrap();
    assert_eq!(stalled.status(), 502, "an agent asks again on a bad gateway");
    assert!(stalled.text().await.unwrap().contains("Your gateway stopped answering."));
    assert!(asked.elapsed() < Duration::from_secs(12), "failed after {:?}", asked.elapsed());

    let slow = tokio::time::timeout(Duration::from_secs(20), post()).await.unwrap().unwrap();
    assert_eq!(slow.status(), 200, "a gateway that still answers is waited for");
    assert_eq!(slow.text().await.unwrap(), "answered");
}

#[tokio::test]
async fn an_mcp_request_waits_out_a_gateway_that_stopped_answering_but_a_tool_call_is_never_sent_twice() {
    let gateway_endpoint = stalling_gateway(Duration::ZERO, 2).await;
    let gateway_port = gateway_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let endpoint = motile_server::serve::bind(&DeviceKey::generate(), &options).await.unwrap();
    let lookup = iroh::address_lookup::MemoryLookup::new();
    lookup.add_endpoint_info(
        iroh::EndpointAddr::new(gateway_endpoint.id()).with_ip_addr(([127, 0, 0, 1], gateway_port).into()),
    );
    endpoint.address_lookup().unwrap().add(lookup);
    let (_gateway_key, key) = tokio::sync::watch::channel(Some(gateway_endpoint.id().to_string()));
    let tunnel = gateway::Tunnel::new(endpoint, key);
    let tokens = Arc::new(mcp::Tokens::default());
    let token = tokens.mint("thread-1");
    let folder = tempfile::tempdir().unwrap();
    let port = gateway::serve(tunnel, tokens, "own".to_string(), folder.path(), std::sync::Weak::new()).await.unwrap();

    motile_protocol::tls::install();
    let client = reqwest::Client::new();
    let ask = |message: &'static str| {
        client.post(gateway::mcp_server_url(port, "tracker")).bearer_auth(&token).body(message).send()
    };
    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"create_issue"}}"#;
    let called = tokio::time::timeout(TIMEOUT, ask(call)).await.unwrap().unwrap();
    assert_eq!(called.status(), 200, "the agent's MCP server stays connected");
    let called: serde_json::Value = called.json().await.unwrap();
    assert_eq!(called["result"]["isError"], true, "{called}");
    let said = called["result"]["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("may have run or not"), "a tool call that may have run isn't sent again: {said}");

    let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
    let listed = tokio::time::timeout(TIMEOUT, ask(list)).await.unwrap().unwrap();
    assert_eq!(listed.status(), 200, "anything else is sent again until the gateway answers");
    assert_eq!(listed.text().await.unwrap(), "answered");
}

/// A side chat of `parent`, started with the settings `new_thread` has.
fn side_chat_of(new_thread: &Option<NewThread>, parent: &str) -> Option<NewThread> {
    Some(NewThread { side_chat_of: Some(parent.to_string()), ..new_thread.clone().unwrap() })
}

async fn send_pointing_at(connection: &Connection, thread_id: &str, text: &str, side_chats: &[&str]) -> Message {
    let request = Request::Send {
        thread_id: Some(thread_id.to_string()),
        new_thread: None,
        text: text.to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: side_chats.iter().map(|id| id.to_string()).collect(),
        time_zone: None,
        runs_with: None,
    };
    connection.request(&request).await.unwrap()
}

/// The sessions the fake agent made, in the order it made them.
fn recorded_sessions(harness: &Harness) -> Vec<String> {
    let recorded = std::fs::read_to_string(harness.dir.path().join("sessions.txt")).unwrap_or_default();
    recorded.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[tokio::test]
async fn a_side_chat_of_a_working_thread_is_told_what_it_said_and_answers_beside_it() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[("FAKE_AGENT_CHILD_STEP", "0.3")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let parent = send(&connection, None, new_thread.clone(), "Look over greet.py slowly").await;
    thread_where(&mut list, |thread| thread.id == parent && thread.running).await;

    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    let transcript = finished_transcript(&connection, &side_chat).await;
    assert!(transcript.texts().last().unwrap().starts_with("The main thread is still on it"));
    let announced = thread_where(&mut list, |thread| thread.id == side_chat).await;
    assert_eq!(announced.side_chat_of(), Some(parent.as_str()));
    assert_eq!(announced.cwd, harness.dir.path().join("project").to_string_lossy());

    let prompts = harness.recorded_prompts();
    let prompt = prompts.iter().find(|prompt| prompt.contains("Why does greet join strings?")).unwrap();
    assert!(prompt.contains(&format!("side chat beside the main thread {parent}.")));
    assert!(prompt.contains("Here is what the main thread said so far."));
    assert!(prompt.contains("Look over greet.py slowly"));
    assert!(!harness.recorded_turns().iter().any(|turn| turn.contains("--fork-session")));
    // The parent works on, and keeps its snapshots; the side chat keeps none.
    let parent_transcript = finished_transcript(&connection, &parent).await;
    assert!(parent_transcript.user_texts() == ["Look over greet.py slowly"]);
    assert!(transcript.turn_ends().iter().all(|summary| summary.changes.is_none()));
}

#[tokio::test]
async fn a_side_chat_of_a_resting_thread_goes_on_from_its_session_in_one_of_its_own() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    let parent_session = session_of(&harness, &parent);

    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    finished_transcript(&connection, &side_chat).await;
    let forked = harness.recorded_turns().pop().unwrap();
    assert!(forked.contains(&format!("--resume\n{parent_session}\n--fork-session")));
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.contains(&format!("side chat beside the main thread {parent}.")));
    assert!(!prompt.contains("Here is what the main thread said so far."));
    let side_session = session_of(&harness, &side_chat);
    assert_ne!(side_session, parent_session);
    assert!(recorded_sessions(&harness).contains(&side_session));
    assert_eq!(session_of(&harness, &parent), parent_session);
}

/// The session the thread's agent works in.
fn session_of(harness: &Harness, thread_id: &str) -> String {
    let sessions = harness.hub.store().sessions(thread_id).unwrap();
    sessions.into_iter().find_map(|(_, session)| session.session_id).expect("the thread has a session")
}

#[tokio::test]
async fn a_side_chat_of_a_resting_codex_thread_forks_its_thread() {
    let harness = Harness::with_sessions(fixture(Agent::Codex), &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Codex).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    send(&connection, Some(parent.clone()), None, "And in LICENSE?").await;
    finished_transcript(&connection, &parent).await;
    let parent_session = harness.recorded_requests("thread/resume")[0]["threadId"].clone();

    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    finished_transcript(&connection, &side_chat).await;
    let forks = harness.recorded_requests("thread/fork");
    assert_eq!(forks.len(), 1);
    assert_eq!(forks[0]["threadId"], parent_session);
}

#[tokio::test]
async fn a_message_points_its_agent_at_the_threads_own_side_chats_only() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    finished_transcript(&connection, &side_chat).await;
    let other = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &other).await;

    let refused = send_pointing_at(&connection, &other, "Go on", &[&side_chat]).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("no longer on your server")));
    let sent = send_pointing_at(&connection, &parent, "Go on with that", &[&side_chat]).await;
    assert_eq!(sent, Message::Sent { thread_id: parent.clone() });
    let transcript = finished_transcript(&connection, &parent).await;
    let pointed = transcript.items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::User { side_chats, .. } => Some(side_chats.clone()),
        _ => None,
    });
    assert_eq!(pointed.unwrap()[0].thread_id, side_chat);
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with("Go on with that\nThe user points you at the thread \""));
    assert!(prompt.contains(&format!(r#"{{"thread_id":"{side_chat}","view":"activity"}}"#)));
    assert!(transcript.texts().last().unwrap().starts_with("I read “"));
}

#[tokio::test]
async fn a_message_that_links_to_a_thread_has_its_agent_read_it() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let linked = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &linked).await;
    let thread = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &thread).await;

    let link = motile_protocol::thread_links::link(None, &linked, "The note");
    send(&connection, Some(thread.clone()), None, &format!("Go on from {link}")).await;
    let transcript = finished_transcript(&connection, &thread).await;
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with(&format!("Go on from {link}\nThe user points you at the thread \"The note\".")));
    let read = transcript.items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.name == "mcp__motile__read_thread" => call.output.clone(),
        _ => None,
    });
    assert!(read.as_deref().is_some_and(|output| output.contains("What does the note say?")), "{read:?}");
    assert_eq!(
        transcript.texts().last().unwrap(),
        &"I read “The note”. I'll switch `greet` to an f-string and add a test for an empty name."
    );
}

#[tokio::test]
async fn the_motile_tools_give_each_thread_its_link() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let first = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &first).await;
    let asking = send(&connection, None, new_thread.clone(), "Link a thread").await;
    let transcript = finished_transcript(&connection, &asking).await;
    let reply = transcript.texts().last().unwrap().to_string();
    let links = motile_protocol::thread_links::links(&reply);
    assert_eq!(links.len(), 1, "{reply}");
    assert_eq!(links[0].thread_id, first);
}

#[tokio::test]
async fn side_chats_go_with_their_thread_and_start_none_of_their_own() {
    let harness = Harness::start("fixtures/read-and-bash.jsonl", "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    finished_transcript(&connection, &side_chat).await;

    let nested = Request::Send {
        thread_id: None,
        new_thread: side_chat_of(&new_thread, &side_chat).map(Box::new),
        text: "And this?".to_string(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let refused = connection.request(&nested).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("can't start a side chat")));

    let done = ThreadChange { archived: Some(true), ..Default::default() };
    assert_eq!(update(&connection, &parent, done).await, Message::Ok);
    let archived = thread_where(&mut list, |thread| thread.id == side_chat && thread.archived_at.is_some()).await;
    let back = ThreadChange { archived: Some(false), ..Default::default() };
    assert_eq!(update(&connection, &parent, back).await, Message::Ok);
    thread_where(&mut list, |thread| thread.id == side_chat && thread.archived_at.is_none()).await;
    assert!(archived.archived_at.is_some());

    connection.request(&Request::Delete { thread_id: parent.clone() }).await.unwrap();
    let mut deleted = Vec::new();
    while deleted.len() < 2 {
        if let Message::ThreadDeleted { thread_id } = next(&mut list).await {
            deleted.push(thread_id);
        }
    }
    deleted.sort();
    let mut expected = vec![parent, side_chat];
    expected.sort();
    assert_eq!(deleted, expected);
}

#[tokio::test]
async fn a_side_chat_whose_fork_fails_is_told_what_its_thread_said_instead() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    // The agent no longer has the parent's session, as when another machine's agent holds it.
    std::fs::write(harness.dir.path().join("sessions.txt"), "").unwrap();

    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    let transcript = finished_transcript(&connection, &side_chat).await;
    assert!(transcript.errors().is_empty());
    assert!(transcript.texts().last().unwrap().starts_with("The main thread is still on it"));
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.contains("Here is what the main thread said so far."));
    assert!(prompt.contains("What does the note say?"));
}

/// Forks the thread after its turn that ended with `turn`, or the last one, and answers with the fork.
async fn fork(connection: &Connection, thread_id: &str, turn: Option<String>) -> String {
    let at = ForkPoint { thread_id: thread_id.to_string(), turn };
    match connection.request(&Request::Fork { id: uuid::Uuid::new_v4().to_string(), at }).await.unwrap() {
        Message::Sent { thread_id } => thread_id,
        other => panic!("unexpected answer to a fork: {other:?}"),
    }
}

async fn merge_back(connection: &Connection, thread_id: &str) -> Message {
    connection.request(&Request::MergeBack { thread_id: thread_id.to_string() }).await.unwrap()
}

/// The ids of the ends of a thread's turns, in order.
fn turn_end_ids(transcript: &Transcript) -> Vec<String> {
    let ends = transcript.items.iter().filter(|item| matches!(item.kind, ItemKind::TurnEnd { .. }));
    ends.map(|item| item.id.clone()).collect()
}

/// A thread of the agent whose turns answered `texts`, with what it shows.
async fn thread_that_said(
    harness: &Harness,
    connection: &Connection,
    agent: Agent,
    texts: &[&str],
) -> (String, Transcript) {
    let new_thread = full_access(harness, connection, agent).await;
    let thread_id = send(connection, None, new_thread, texts[0]).await;
    let mut transcript = finished_transcript(connection, &thread_id).await;
    for text in &texts[1..] {
        send(connection, Some(thread_id.clone()), None, text).await;
        transcript = finished_transcript(connection, &thread_id).await;
    }
    (thread_id, transcript)
}

#[tokio::test]
async fn a_fork_shows_the_conversation_up_to_its_reply_and_goes_on_from_the_session_there() {
    let mut harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let (source, said) = thread_that_said(&harness, &connection, Agent::Claude, &["First", "Second"]).await;
    let turns = harness.recorded_turns().len();
    let source_session = session_of(&harness, &source);
    titles_written(&harness, &[&source]).await;

    let earlier = fork(&connection, &source, Some(turn_end_ids(&said)[0].clone())).await;
    let transcript = finished_transcript(&connection, &earlier).await;
    assert_eq!(transcript.user_texts(), ["First"]);
    let end = said.items.iter().position(|item| matches!(item.kind, ItemKind::TurnEnd { .. })).unwrap();
    let ids = |items: &[Item]| items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&transcript.items[..=end]), ids(&said.items[..=end]), "it reads them from the thread");
    let ItemKind::Forked { thread_id, .. } = &transcript.items[end + 1].kind else {
        panic!("it says where it is from")
    };
    assert_eq!(*thread_id, source);
    assert_eq!(harness.recorded_turns().len(), turns, "no agent runs before it is sent a message");
    let thread = harness.hub.thread(&earlier).await.unwrap();
    let source_thread = harness.hub.thread(&source).await.unwrap();
    assert_eq!(thread.title, format!("{} fork", source_thread.title));
    assert_eq!((thread.cwd, thread.parent), (source_thread.cwd, None));
    assert!(!thread.forked_from.unwrap().unmerged);

    harness.restart().await;
    let connection = harness.connect().await;
    send(&connection, Some(earlier.clone()), None, "Another way").await;
    let transcript = finished_transcript(&connection, &earlier).await;
    assert_eq!(transcript.user_texts(), ["First", "Another way"]);
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
    let forked = harness.recorded_turns().pop().unwrap();
    assert!(forked.contains(&format!("--resume\n{source_session}\n--fork-session\n--resume-session-at\n")), "{forked}");
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.contains(&format!("({source})")) && prompt.contains("read a file again"), "{prompt}");
    assert!(!prompt.contains("Here is what was said before"), "its session has it: {prompt}");
    assert_ne!(session_of(&harness, &earlier), source_session);

    let started = harness.recorded_turns().len();
    send(&connection, Some(earlier.clone()), None, "And then?").await;
    let transcript = finished_transcript(&connection, &earlier).await;
    assert_eq!(transcript.user_texts().len(), 3);
    let again = harness.recorded_turns().into_iter().skip(started).any(|turn| turn.contains("--fork-session"));
    assert!(!again, "it goes on in its own session");
    assert!(!harness.recorded_prompts().pop().unwrap().contains("was forked from"));
    let source_transcript = finished_transcript(&connection, &source).await;
    assert_eq!(source_transcript.user_texts(), ["First", "Second"]);
}

#[tokio::test]
async fn codex_and_opencode_forks_cut_their_sessions_after_the_turn() {
    let harness = Harness::with_sessions(fixture(Agent::Codex), &[]).await;
    let connection = harness.connect().await;
    let (source, said) = thread_that_said(&harness, &connection, Agent::Codex, &["First", "Second"]).await;
    let forked = fork(&connection, &source, Some(turn_end_ids(&said)[0].clone())).await;
    send(&connection, Some(forked.clone()), None, "Another way").await;
    let transcript = finished_transcript(&connection, &forked).await;
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
    let forks = harness.recorded_requests("thread/fork");
    assert_eq!(forks.len(), 1);
    assert!(forks[0]["lastTurnId"].is_string(), "{}", forks[0]);
    let told = harness.recorded_requests("thread/inject_items").pop().unwrap().to_string();
    assert!(told.contains("was forked from") && !told.contains("said before"), "its session has it: {told}");

    let (source, said) = thread_that_said(&harness, &connection, Agent::OpenCode, &["First", "Second"]).await;
    let ends = turn_end_ids(&said);
    let earlier = fork(&connection, &source, Some(ends[0].clone())).await;
    send(&connection, Some(earlier.clone()), None, "Another way").await;
    let transcript = finished_transcript(&connection, &earlier).await;
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
    let latest = fork(&connection, &source, Some(ends[1].clone())).await;
    send(&connection, Some(latest.clone()), None, "Go on").await;
    finished_transcript(&connection, &latest).await;
    let turns: Vec<serde_json::Value> = harness.recorded_changes();
    let forks: Vec<_> = turns.iter().filter(|turn| turn.get("fork").is_some()).collect();
    assert_eq!(forks.len(), 2, "{turns:?}");
    assert!(forks[0]["before"].is_string(), "it is cut before the second message: {}", forks[0]);
    assert!(forks[1].get("before").is_none(), "nothing came after: {}", forks[1]);
}

#[tokio::test]
async fn an_antigravity_fork_of_an_earlier_reply_is_told_what_was_said() {
    let harness = Harness::with_sessions(fixture(Agent::Antigravity), &[]).await;
    let connection = harness.connect().await;
    let (source, said) = thread_that_said(&harness, &connection, Agent::Antigravity, &["First", "Second"]).await;
    let ends = turn_end_ids(&said);
    let earlier = fork(&connection, &source, Some(ends[0].clone())).await;
    send(&connection, Some(earlier.clone()), None, "Another way").await;
    finished_transcript(&connection, &earlier).await;
    assert!(harness.recorded_requests("session/fork").is_empty());
    let prompt = harness.recorded_requests("session/prompt").pop().unwrap().to_string();
    assert!(prompt.contains("Here is what was said before.") && prompt.contains("First"), "{prompt}");
    assert!(!prompt.contains("Second"), "{prompt}");

    let latest = fork(&connection, &source, None).await;
    send(&connection, Some(latest.clone()), None, "Go on").await;
    finished_transcript(&connection, &latest).await;
    assert_eq!(harness.recorded_requests("session/fork").len(), 1);
}

#[tokio::test]
async fn a_working_thread_is_forked_from_its_last_finished_reply() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[("FAKE_AGENT_CHILD_STEP", "0.3")]).await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::Claude).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let source = send(&connection, None, new_thread, "Look over greet.py slowly").await;
    let at = ForkPoint { thread_id: source.clone(), turn: None };
    let early = connection.request(&Request::Fork { id: uuid::Uuid::new_v4().to_string(), at }).await.unwrap();
    assert!(matches!(early, Message::Error { message } if message.contains("no finished reply")));
    finished_transcript(&connection, &source).await;

    send(&connection, Some(source.clone()), None, "Look over greet.py slowly again").await;
    thread_where(&mut list, |thread| thread.id == source && thread.running).await;
    let forked = fork(&connection, &source, None).await;
    let transcript = finished_transcript(&connection, &forked).await;
    assert_eq!(transcript.user_texts(), ["Look over greet.py slowly"]);
    send(&connection, Some(forked.clone()), None, "What does the note say?").await;
    let transcript = finished_transcript(&connection, &forked).await;
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
    assert!(harness.recorded_turns().pop().unwrap().contains("--resume-session-at"));
    finished_transcript(&connection, &source).await;
}

#[tokio::test]
async fn forks_keep_what_they_show_of_a_deleted_thread() {
    let mut harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let (source, said) = thread_that_said(&harness, &connection, Agent::Claude, &["First", "Second"]).await;
    let earlier = fork(&connection, &source, Some(turn_end_ids(&said)[0].clone())).await;
    let later = fork(&connection, &source, None).await;
    send(&connection, Some(later.clone()), None, "Third").await;
    finished_transcript(&connection, &later).await;
    let nested = fork(&connection, &later, None).await;
    let before = finished_transcript(&connection, &nested).await;
    assert_eq!(before.user_texts(), ["First", "Second", "Third"]);

    let search = Request::SearchThreads { query: "Second".into(), limit: 10, removed: Vec::new() };
    let Message::ThreadMatches { matches } = connection.request(&search).await.unwrap() else { panic!() };
    assert_eq!(matches.iter().filter(|found| found.excerpt.contains("Second")).count(), 1, "{matches:?}");

    for gone in [&source, &later] {
        connection.request(&Request::Delete { thread_id: gone.clone() }).await.unwrap();
        assert_eq!(finished_transcript(&connection, &earlier).await.user_texts(), ["First"]);
        assert_eq!(finished_transcript(&connection, &nested).await.items, before.items);
    }
    harness.restart().await;
    let connection = harness.connect().await;
    assert_eq!(finished_transcript(&connection, &nested).await.user_texts(), ["First", "Second", "Third"]);
    send(&connection, Some(nested.clone()), None, "Fourth").await;
    let transcript = finished_transcript(&connection, &nested).await;
    assert_eq!(transcript.user_texts(), ["First", "Second", "Third", "Fourth"]);
    connection.request(&Request::Delete { thread_id: nested }).await.unwrap();
    assert_eq!(finished_transcript(&connection, &earlier).await.user_texts(), ["First"]);
}

#[tokio::test]
async fn a_side_chats_fork_is_a_thread_that_knows_it_no_longer_is_one() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let parent = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &parent).await;
    let side_chat = send(&connection, None, side_chat_of(&new_thread, &parent), "Why does greet join strings?").await;
    finished_transcript(&connection, &side_chat).await;
    let forked = fork(&connection, &side_chat, None).await;
    assert_eq!(harness.hub.thread(&forked).await.unwrap().parent, None);
    connection.request(&Request::Delete { thread_id: parent }).await.unwrap();
    send(&connection, Some(forked.clone()), None, "Do it then").await;
    let transcript = finished_transcript(&connection, &forked).await;
    assert_eq!(transcript.user_texts(), ["Why does greet join strings?", "Do it then"]);
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.contains("That one is a side chat, and this one isn't"), "{prompt}");
}

#[tokio::test]
async fn a_fork_merged_back_is_told_to_its_thread_with_the_next_message() {
    let mut harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let (source, _) = thread_that_said(&harness, &connection, Agent::Claude, &["First"]).await;
    let forked = fork(&connection, &source, None).await;
    let refused = merge_back(&connection, &forked).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("nothing new")));
    send(&connection, Some(forked.clone()), None, "Try the blue one").await;
    finished_transcript(&connection, &forked).await;
    assert!(harness.hub.thread(&forked).await.unwrap().forked_from.unwrap().unmerged);

    let turns = harness.recorded_turns().len();
    assert_eq!(merge_back(&connection, &forked).await, Message::Sent { thread_id: source.clone() });
    let transcript = finished_transcript(&connection, &source).await;
    let merged = |transcript: &Transcript| {
        let merged = transcript.items.iter().filter_map(|item| match &item.kind {
            ItemKind::MergedBack { thread_id, text, told, .. } => Some((thread_id.clone(), text.clone(), *told)),
            _ => None,
        });
        merged.collect::<Vec<_>>()
    };
    assert_eq!(merged(&transcript), [(forked.clone(), String::new(), false)], "clients aren't sent what it tells");
    assert_eq!(harness.recorded_turns().len(), turns, "no turn starts for it");
    let refused = merge_back(&connection, &forked).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("nothing new")));

    // Another fork waits for it to be told; the same one takes its place.
    let other = fork(&connection, &source, None).await;
    send(&connection, Some(other.clone()), None, "Try the red one").await;
    finished_transcript(&connection, &other).await;
    let refused = merge_back(&connection, &other).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("Another fork")));
    send(&connection, Some(forked.clone()), None, "Or the green one").await;
    finished_transcript(&connection, &forked).await;
    assert_eq!(merge_back(&connection, &forked).await, Message::Sent { thread_id: source.clone() });

    harness.restart().await;
    let connection = harness.connect().await;
    send(&connection, Some(source.clone()), None, "Go with it").await;
    let transcript = finished_transcript(&connection, &source).await;
    assert_eq!(merged(&transcript), [(forked.clone(), String::new(), true)], "it is one merge");
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.starts_with("Go with it"), "{prompt}");
    assert!(prompt.contains("Try the blue one") && prompt.contains("Or the green one"), "{prompt}");
    assert!(!prompt.contains("]\nFirst"), "the thread knows what was said before the fork: {prompt}");

    send(&connection, Some(forked.clone()), None, "One more").await;
    finished_transcript(&connection, &forked).await;
    assert_eq!(merge_back(&connection, &forked).await, Message::Sent { thread_id: source.clone() });
    send(&connection, Some(source.clone()), None, "And that").await;
    finished_transcript(&connection, &source).await;
    let prompt = harness.recorded_prompts().pop().unwrap();
    assert!(prompt.contains("One more") && !prompt.contains("Try the blue one"), "only what is new: {prompt}");

    connection.request(&Request::Delete { thread_id: source }).await.unwrap();
    send(&connection, Some(forked.clone()), None, "Still here").await;
    finished_transcript(&connection, &forked).await;
    let refused = merge_back(&connection, &forked).await;
    assert!(matches!(refused, Message::Error { message } if message.contains("was deleted")));
}

#[tokio::test]
async fn an_agent_forks_a_thread_and_merges_the_fork_back() {
    let harness = Harness::with_sessions("fixtures/read-and-bash.jsonl", &[]).await;
    let connection = harness.connect().await;
    let (source, _) = thread_that_said(&harness, &connection, Agent::Claude, &["First"]).await;
    thread_that_said(&harness, &connection, Agent::Codex, &["Hello"]).await;
    let started = harness.recorded_requests("thread/start");
    let server = &started.last().unwrap()["config"]["mcp_servers"]["motile"];
    let url = server["url"].as_str().unwrap();
    let token = server["http_headers"]["Authorization"].as_str().unwrap().strip_prefix("Bearer ").unwrap();

    let forking = json!({"thread_id": source, "prompt": "Try the blue one", "title": "Blue", "request_id": "1"});
    let (said, failed) = call_tool(url, token, "fork_thread", forking.clone()).await;
    assert!(!failed, "{said}");
    let read: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!((read["title"].as_str(), read["forked_from"]["thread_id"].as_str()), (Some("Blue"), Some(&source[..])));
    let forked = read["id"].as_str().unwrap().to_string();
    let (again, _) = call_tool(url, token, "fork_thread", forking).await;
    assert!(again.contains(&forked), "a retry forks nothing: {again}");
    let transcript = finished_transcript(&connection, &forked).await;
    assert_eq!(transcript.user_texts(), ["First", "Try the blue one"]);

    let (said, failed) = call_tool(url, token, "merge_back", json!({"thread_id": forked})).await;
    assert!(!failed && said.contains(&source), "{said}");
    send(&connection, Some(source.clone()), None, "Go with it").await;
    finished_transcript(&connection, &source).await;
    assert!(harness.recorded_prompts().pop().unwrap().contains("Try the blue one"));
}

/// Gives a server the account's servers and links, and the way to the others, before it serves.
async fn join_account(
    hub: &Arc<Hub>,
    access: &Arc<Access>,
    server_key: &DeviceKey,
    endpoint: &iroh::Endpoint,
    account: &AccountLinks,
) {
    access.set_links(account.servers.clone(), account.links.clone()).await;
    if hub.links().is_some() {
        return;
    }
    let links = Links::new(server_key.public(), endpoint.clone(), access.clone());
    for (key, address) in &account.addresses {
        links.set_address(key, *address);
    }
    hub.serve_links(links);
}

const SERVER_NAMES: [&str; 2] = ["studio", "workshop"];

impl Harness {
    fn key(&self) -> String {
        self.server_key.public()
    }

    /// Makes the servers the account's, `studio` and `workshop`, linked as `links` says by their
    /// places in `servers`.
    async fn link(servers: &mut [&mut Harness], links: &[(usize, usize)]) {
        let named = |index: usize| Named {
            name: SERVER_NAMES[index].to_string(),
            platform: "linux".to_string(),
            sometimes_off: false,
        };
        let account = AccountLinks {
            servers: servers.iter().enumerate().map(|(index, server)| (server.key(), named(index))).collect(),
            links: links
                .iter()
                .map(|(from, to)| ServerLink { from: servers[*from].key(), to: servers[*to].key() })
                .collect(),
            addresses: servers.iter().map(|server| (server.key(), server.address.direct.unwrap())).collect(),
        };
        for server in servers.iter_mut() {
            let endpoint = server.endpoint.clone().unwrap();
            join_account(&server.hub, &server.access, &server.server_key, &endpoint, &account).await;
            server.account = Some(account.clone());
        }
    }
}

fn git_output(folder: &Path, arguments: &[&str]) -> String {
    let output = std::process::Command::new("git").args(arguments).current_dir(folder).output().unwrap();
    assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A repository with `greet.py` on main, which the servers clone from.
fn origin_repository(folder: &Path) -> PathBuf {
    let origin = folder.join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--quiet", "--bare", "--initial-branch=main"]);
    let seed = folder.join("seed");
    git(folder, &["clone", "--quiet", &origin.to_string_lossy(), &seed.to_string_lossy()]);
    git(&seed, &["checkout", "--quiet", "-b", "main"]);
    std::fs::write(seed.join("greet.py"), "def greet(name):\n    return 'Hello, ' + name\n").unwrap();
    std::fs::write(seed.join(".gitignore"), "*.log\n").unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "--quiet", "-m", "Greet"]);
    git(&seed, &["push", "--quiet", "origin", "main"]);
    origin
}

/// Two servers of one account, each with a clone of one repository as its project, and their clients.
async fn linked_servers(links: &[(usize, usize)]) -> (Harness, Harness, Connection, Project) {
    linked_servers_at_step(links, "0.05").await
}

/// The linked servers, whose agents take `step` seconds for each of their slow steps.
async fn linked_servers_at_step(links: &[(usize, usize)], step: &str) -> (Harness, Harness, Connection, Project) {
    let variables = [("FAKE_AGENT_CHILD_STEP", step), ("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")];
    let mut studio = Harness::start_with(fixture(Agent::Claude), "0", &variables).await;
    let app_key = DeviceKey::from_bytes(studio.app_key.to_bytes());
    let mut workshop = Harness::start_as(fixture(Agent::Claude), "0", &variables, app_key).await;
    let origin = origin_repository(studio.dir.path());
    for server in [&studio, &workshop] {
        let project = server.dir.path().join("project");
        git(server.dir.path(), &["clone", "--quiet", &origin.to_string_lossy(), &project.to_string_lossy()]);
    }
    workshop.project(&workshop.connect().await).await;
    Harness::link(&mut [&mut studio, &mut workshop], links).await;
    let connection = studio.connect().await;
    let project = studio.project(&connection).await;
    (studio, workshop, connection, project)
}

fn new_thread_in(project: &Project, access: AgentAccess) -> Option<NewThread> {
    Some(NewThread {
        id: None,
        project_id: project.id.clone(),
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access,
        worktree: None,
        from: None,
        side_chat_of: None,
        server_group: None,
    })
}

fn remote_caller(access: AgentAccess, origin: Option<String>) -> RemoteCaller {
    RemoteCaller {
        thread_id: "lead".into(),
        title: "Lead".into(),
        agent: Agent::Claude,
        account: "claude".into(),
        model: String::new(),
        effort: Some("high".into()),
        access,
        origin,
        routine: false,
        bot: None,
    }
}

fn tool_call(caller: RemoteCaller, tool: &str, arguments: serde_json::Value) -> LinkRequest {
    LinkRequest::Tool { caller, tool: tool.to_string(), arguments }
}

#[tokio::test]
async fn a_server_calls_another_only_along_a_link_and_with_no_more_access_than_its_agent() {
    let (mut studio, mut workshop, _connection, project) = linked_servers(&[]).await;
    let links = studio.hub.links().unwrap();
    let caller = |access| remote_caller(access, project.origin.clone());
    let list = tool_call(caller(AgentAccess::Full), "list_projects", json!({}));
    let refused = links.request(&workshop.key(), &list).await.unwrap();
    assert!(matches!(refused, LinkReply::Error { message } if message.contains("aren't linked")));

    Harness::link(&mut [&mut studio, &mut workshop], &[(0, 1)]).await;
    let LinkReply::Tool { result } = links.request(&workshop.key(), &list).await.unwrap() else {
        panic!("a call along the link is answered")
    };
    assert_eq!(result["projects"].as_array().unwrap().iter().filter(|project| project["name"] == "project").count(), 1);
    let back = workshop.hub.links().unwrap().request(&studio.key(), &list).await.unwrap();
    assert!(matches!(back, LinkReply::Error { .. }), "the link goes one way");

    let more =
        tool_call(caller(AgentAccess::AcceptEdits), "start_agent", json!({"prompt": "Say hello.", "access": "full"}));
    let refused = links.request(&workshop.key(), &more).await.unwrap();
    assert!(matches!(refused, LinkReply::Error { message } if message.contains("more access than you")));
    let start =
        tool_call(caller(AgentAccess::AcceptEdits), "start_agent", json!({"prompt": "Say hello.", "wait": true}));
    let LinkReply::Tool { result } = links.request(&workshop.key(), &start).await.unwrap() else {
        panic!("the agent starts")
    };
    assert_eq!(result["status"], "finished", "{result}");
    let child = workshop.hub.thread(result["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(child.access, AgentAccess::AcceptEdits, "it has the caller's access");
    assert!(child.parent.is_none(), "an agent of another server starts a root thread");
    let senders = finished_transcript(&workshop.connect().await, &child.id).await;
    let lead = Actor::Agent {
        thread_id: "lead".into(),
        agent: Agent::Claude,
        account: "claude".into(),
        model: String::new(),
        effort: Some("high".into()),
        server: Some(studio.key()),
    };
    assert_eq!(senders.senders(), [&lead], "its first message is the agent's of the other server");

    let workshop_connection = workshop.connect().await;
    let full = send(
        &workshop_connection,
        None,
        new_thread_in(&project_of(&workshop, &workshop_connection).await, AgentAccess::Full),
        "Say hello",
    )
    .await;
    let rename = tool_call(caller(AgentAccess::Auto), "update_thread", json!({"thread_id": full, "title": "Mine"}));
    let refused = links.request(&workshop.key(), &rename).await.unwrap();
    assert!(matches!(refused, LinkReply::Error { message } if message.contains("more access than you")));
}

/// The project a server has in its `project` folder.
async fn project_of(harness: &Harness, connection: &Connection) -> Project {
    let path = harness.dir.path().join("project").to_string_lossy().into_owned();
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    projects.into_iter().find(|project| project.path == path).expect("the project is there")
}

#[tokio::test]
async fn an_agent_links_to_the_messages_of_a_thread_and_to_those_on_another_server() {
    use motile_protocol::quotes::{self, Kind};
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let new_thread = new_thread_in(&project, AgentAccess::Full);
    let first = send(&connection, None, new_thread.clone(), "Say hello").await;
    let said = finished_transcript(&connection, &first).await;
    let asking = send(&connection, None, new_thread, "Link a message").await;
    let transcript = finished_transcript(&connection, &asking).await;
    let reply = transcript.texts().last().unwrap().to_string();
    let linked = quotes::pointers(&reply);
    assert_eq!(linked.iter().map(|link| link.kind).collect::<Vec<_>>(), [Kind::Reply, Kind::Quote], "{reply}");
    for link in &linked {
        assert_eq!((&link.server, &link.thread_id), (&studio.key(), &first));
        let item = said.items.iter().find(|item| item.id == link.item_id).expect("a message of the thread");
        assert!(item.message().unwrap().contains(link.text.trim_end_matches('…')), "{reply}");
    }

    let there = workshop.connect().await;
    let new_thread = new_thread_in(&project_of(&workshop, &there).await, AgentAccess::Full);
    let far = send(&there, None, new_thread, "Say hello to the zebra").await;
    let said = finished_transcript(&there, &far).await;
    let ask = async |tool, arguments| studio.hub.forward_tool(&first, &workshop.key(), tool, arguments).await.unwrap();
    let found = ask("list_threads", json!({"query": "zebra"})).await["threads"][0]["found"]["link"].clone();
    let found = quotes::pointers(found.as_str().unwrap()).remove(0);
    assert_eq!((found.server, &found.thread_id, found.text.as_str()), (workshop.key(), &far, "Say hello to the zebra"));
    assert!(said.items.iter().any(|item| item.id == found.item_id));
    let read = ask("read_thread", json!({"thread_id": far})).await;
    assert_eq!(read["thread"]["quote_url"], quotes::url(Kind::Quote, &workshop.key(), &far, ""));
}

#[tokio::test]
async fn a_bot_starts_an_agent_in_a_fresh_folder_on_a_server_its_server_controls() {
    let (studio, workshop, connection, _project) = linked_servers(&[(0, 1)]).await;
    let bot = create_bot(&connection, "Juniper").await;
    let start = json!({"prompt": "Say hello."});
    let started = studio.hub.forward_tool(&bot.chat_id, &workshop.key(), "start_agent", start).await.unwrap();
    let child = workshop.hub.thread(started["id"].as_str().unwrap()).await.unwrap();
    let no_project = workshop.dir.path().join("no-project");
    assert_eq!(Path::new(&child.cwd).parent(), Some(no_project.as_path()), "{}", child.cwd);
}

#[tokio::test]
async fn a_message_that_names_a_bot_of_a_linked_server_has_its_agent_ask_it_and_hear_its_reply() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let on_workshop = workshop.connect().await;
    let mut bots = on_workshop.follow(&Request::Subscribe).await.unwrap();
    let bot = create_bot(&on_workshop, "Juniper").await;
    bot_rested_after(&mut bots, None).await;

    let named = motile_protocol::bot_mentions::written(&workshop.key(), &bot.id, "Juniper");
    let asking = format!("Ask {named} how the deploys are going");
    let thread = send(&connection, None, new_thread_in(&project, AgentAccess::Full), &asking).await;
    let deadline = std::time::Instant::now() + TIMEOUT;
    let transcript = loop {
        let transcript = finished_transcript(&connection, &thread).await;
        if transcript.texts().last().is_some_and(|text| text.starts_with("Juniper says")) {
            break transcript;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", transcript.texts());
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let mut texts = transcript.texts();
    let heard = texts.pop();
    assert_eq!(heard, Some("Juniper says: All three deploys went out fine this morning, the last one at 9:02."));
    // The reply may come while the agent still says it asked, which stops it there or before it began.
    let cut_short = |asked: &&str| "I asked Juniper. I'll tell you what it says.".starts_with(asked);
    assert!(texts.len() <= 1 && texts.iter().all(|asked| !asked.is_empty() && cut_short(asked)), "{texts:?}");
    let heard = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Notice { notice, .. } => Some(notice.clone()),
        _ => None,
    });
    let heard = heard.expect("the reply comes back as a notice");
    assert_eq!(
        (heard.bot.map(|bot| bot.id), heard.server, heard.title),
        (Some(bot.id.clone()), Some(workshop.key()), "Juniper".to_string())
    );

    let chat = finished_transcript(&on_workshop, &bot.chat_id).await;
    let asked = chat.items.iter().find_map(|item| match &item.kind {
        ItemKind::User { text, by: Actor::Agent { thread_id, server, .. }, .. } => {
            Some((text.clone(), thread_id.clone(), server.clone()))
        }
        _ => None,
    });
    assert_eq!(asked, Some(("Ask Juniper how the deploys are going".to_string(), thread.clone(), Some(studio.key()))));

    let read = json!({"thread_id": "juniper"});
    let read = studio.hub.forward_tool(&thread, &workshop.key(), "read_thread", read).await.unwrap();
    assert!(read.to_string().contains("the last one at 9:02"), "a bot's chat is read by its name: {read}");
    let sleep = Request::SleepBot { bot_id: bot.id.clone() };
    assert_eq!(on_workshop.request(&sleep).await.unwrap(), Message::Ok);
    let ask = json!({"bot": bot.id, "question": "Still fine?"});
    let asked = studio.hub.forward_tool(&thread, &workshop.key(), "ask_bot", ask).await.unwrap();
    assert_eq!(asked["status"], "asked", "a resting bot is asked as any other: {asked}");
    let own = json!({"bot": "Juniper", "question": "Who are you?"});
    let refused = workshop.hub.run_tool(&Caller::local(bot.chat_id.clone()), "ask_bot", own).await.unwrap_err();
    assert!(format!("{refused:#}").contains("That bot is you"), "{refused:#}");
}

#[tokio::test]
async fn questions_that_wait_for_a_busy_bot_are_each_answered_by_the_turn_that_took_them() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut bots = connection.follow(&Request::Subscribe).await.unwrap();
    let bot = create_bot(&connection, "Juniper").await;
    let greeted = bot_rested_after(&mut bots, None).await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let new_thread = new_thread.map(|thread| NewThread { access: AgentAccess::Full, ..thread });
    let mut askers = Vec::new();
    for _ in 0..2 {
        let asker = send(&connection, None, new_thread.clone(), "What does the note say?").await;
        finished_transcript(&connection, &asker).await;
        askers.push(asker);
    }

    send(&connection, Some(bot.chat_id.clone()), None, "Work for a while").await;
    bot_where(&mut bots, |bot| bot.running).await;
    for (asker, question) in askers.iter().zip(["How the deploys are going?", "Look it up, please."]) {
        let ask = json!({"bot": "Juniper", "question": question});
        let asked = harness.hub.run_tool(&Caller::local(asker.clone()), "ask_bot", ask).await.unwrap();
        assert_eq!(asked["status"], "queued");
    }
    bot_rested_after(&mut bots, greeted.turn_ended_at).await;

    let deadline = std::time::Instant::now() + TIMEOUT;
    let mut heard = Vec::new();
    for asker in &askers {
        let told = loop {
            let transcript = finished_transcript(&connection, asker).await;
            let told = transcript.items.iter().find_map(|item| match &item.kind {
                ItemKind::Notice { text, .. } => Some(text.clone()),
                _ => None,
            });
            if let Some(told) = told {
                break told;
            }
            assert!(std::time::Instant::now() < deadline, "{asker} heard nothing");
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        heard.push(told);
    }
    assert!(heard[0].contains("the last one at 9:02") && !heard[0].contains("I looked it up"), "{}", heard[0]);
    assert!(heard[1].contains("I looked it up") && !heard[1].contains("9:02"), "{}", heard[1]);
}

#[tokio::test]
async fn a_thread_messaged_by_an_agent_that_didnt_start_it_replies_to_it() {
    let harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_PROMPTS_FILE", "prompts.txt")]).await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::Claude).await;
    let new_thread = new_thread.map(|thread| NewThread { access: AgentAccess::Full, ..thread });
    let asker = send(&connection, None, new_thread.clone(), "What does the note say?").await;
    finished_transcript(&connection, &asker).await;
    let other = send(&connection, None, new_thread, "What does the note say?").await;
    finished_transcript(&connection, &other).await;

    let message = json!({"id": other, "text": "Say hello."});
    harness.hub.run_tool(&Caller::local(asker.clone()), "message_agent", message).await.unwrap();
    let deadline = std::time::Instant::now() + TIMEOUT;
    let notice = loop {
        let transcript = finished_transcript(&connection, &asker).await;
        let notice = transcript.items.iter().find_map(|item| match &item.kind {
            ItemKind::Notice { notice, text } => Some((notice.thread_id.clone(), text.clone())),
            _ => None,
        });
        if let Some(notice) = notice {
            break notice;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", transcript.texts());
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(notice.0, other);
    assert!(notice.1.contains(") replied:\n\n"), "{}", notice.1);
    let prompt = harness.recorded_prompts().into_iter().find(|prompt| prompt.contains("Say hello.")).unwrap();
    assert!(prompt.contains(r#""with":"message_agent""#) && prompt.contains("Your reply goes back"), "{prompt}");
}

#[tokio::test]
async fn a_routine_over_a_link_drives_only_the_threads_it_started() {
    let (studio, workshop, _connection, project) = linked_servers(&[(0, 1)]).await;
    let links = studio.hub.links().unwrap();
    let lead = remote_caller(AgentAccess::Full, project.origin.clone());
    let other = RemoteCaller { thread_id: "other".into(), ..lead.clone() };
    let routine = RemoteCaller { routine: true, ..lead.clone() };
    let mut started = Vec::new();
    for caller in [lead, other] {
        let start = tool_call(caller, "start_agent", json!({"prompt": "Say hello.", "wait": true}));
        let LinkReply::Tool { result } = links.request(&workshop.key(), &start).await.unwrap() else {
            panic!("the agent starts")
        };
        started.push(result["id"].as_str().unwrap().to_string());
    }

    let message = |id: &str| tool_call(routine.clone(), "message_agent", json!({"id": id, "text": "Say hello again."}));
    let own = links.request(&workshop.key(), &message(&started[0])).await.unwrap();
    assert!(matches!(own, LinkReply::Tool { .. }), "{own:?}");
    let LinkReply::Error { message } = links.request(&workshop.key(), &message(&started[1])).await.unwrap() else {
        panic!("a routine drives only what it started")
    };
    assert!(message.contains("While a routine runs"), "{message}");
}

#[tokio::test]
async fn a_thread_started_over_a_link_uses_the_links_of_its_server() {
    let (studio, workshop, _connection, project) = linked_servers(&[(0, 1), (1, 0)]).await;
    let start = tool_call(
        remote_caller(AgentAccess::Full, project.origin.clone()),
        "start_agent",
        json!({"prompt": "Say hello."}),
    );
    let LinkReply::Tool { result } = studio.hub.links().unwrap().request(&workshop.key(), &start).await.unwrap() else {
        panic!("the agent starts")
    };
    let child = result["id"].as_str().unwrap();

    let listed = workshop.hub.forward_tool(child, &studio.key(), "list_projects", json!({})).await.unwrap();
    assert!(listed["projects"].as_array().unwrap().iter().any(|project| project["name"] == "project"), "{listed}");
}

#[tokio::test]
async fn an_agent_of_another_server_starts_a_thread_without_a_project_in_a_folder_of_its_own() {
    let (studio, workshop, _connection, project) = linked_servers(&[(0, 1)]).await;
    let start = tool_call(
        remote_caller(AgentAccess::Full, project.origin.clone()),
        "start_agent",
        json!({"prompt": "Say hello.", "project": "No project"}),
    );
    let links = studio.hub.links().unwrap();
    let mut folders = Vec::new();
    for _ in 0..2 {
        let LinkReply::Tool { result } = links.request(&workshop.key(), &start).await.unwrap() else {
            panic!("the agent starts")
        };
        let child = workshop.hub.thread(result["id"].as_str().unwrap()).await.unwrap();
        folders.push(PathBuf::from(child.cwd));
    }
    let root = workshop.dir.path().join("no-project");
    assert!(folders.iter().all(|folder| folder.parent() == Some(root.as_path()) && folder.is_dir()), "{folders:?}");
    assert_ne!(folders[0], folders[1]);
}

#[tokio::test]
async fn a_thread_in_no_project_starts_agents_in_no_project_on_another_server() {
    let (studio, workshop, connection, _project) = linked_servers(&[(0, 1)]).await;
    let thread_id =
        send(&connection, None, new_thread_in(&no_project_of(&connection).await, AgentAccess::Full), "Say hello").await;
    let root = workshop.dir.path().join("no-project");
    for tool in ["start_agent", "create_thread"] {
        let started = studio.hub.forward_tool(&thread_id, &workshop.key(), tool, json!({"prompt": "Say hello."})).await;
        let thread = workshop.hub.thread(started.unwrap()["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(Path::new(&thread.cwd).parent(), Some(root.as_path()), "{tool}: {}", thread.cwd);
    }

    let without_remote =
        tool_call(remote_caller(AgentAccess::Full, None), "start_agent", json!({"prompt": "Say hello."}));
    let reply = studio.hub.links().unwrap().request(&workshop.key(), &without_remote).await.unwrap();
    let LinkReply::Error { message } = reply else { panic!("a project with no remote names one: {reply:?}") };
    assert!(message.contains("Name one with `project`"), "{message}");
}

#[tokio::test]
async fn an_agent_given_a_server_group_starts_on_the_member_that_runs_the_fewest_threads() {
    let (studio, workshop, connection, project) = linked_servers(&[]).await;
    assert!(!studio.hub.links().unwrap().access.links_to(&studio.key(), &workshop.key()).await);
    let group = json!([{"id": "g-1", "name": "Minis", "members": [studio.key(), workshop.key()]}]);
    let groups = Preferences::from([("servers.groups".to_string(), Preference { value: group, changed_at: 1.0 })]);
    for server in [&studio, &workshop] {
        server.hub.set_preferences(groups.clone()).unwrap();
        let access = &server.hub.links().unwrap().access;
        assert!(access.links_to(&studio.key(), &workshop.key()).await, "members command each other unlinked");
        assert!(access.links_to(&workshop.key(), &studio.key()).await);
    }
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Watch the deploy").await;
    thread_where(&mut list, |thread| thread.monitoring).await;

    for named in ["Minis", "g-1"] {
        let placed = studio.hub.place_on_group(Some(named)).await.unwrap().expect("it names the group");
        assert_eq!((placed.server, placed.group.as_str()), (Some(workshop.key()), "g-1"));
    }
    assert!(studio.hub.place_on_group(Some("workshop")).await.unwrap().is_none(), "a server is no group");
    let listed = studio.hub.list_servers().await.unwrap();
    assert_eq!(listed["groups"], json!([{"id": "g-1", "name": "Minis", "members": ["studio", "workshop"]}]));
}

#[tokio::test]
async fn an_agent_starts_an_agent_on_a_linked_server_and_waits_for_its_reply() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask another server").await;
    let transcript = finished_transcript(&connection, &parent).await;
    assert_eq!(
        transcript.texts().last().copied(),
        Some(format!("The agent on workshop looked it over: {REVIEW}").as_str())
    );
    let (child, agent) = started_agents(&transcript).into_iter().next().expect("the call shows the agent");
    let runs_on = agent.runs_on.unwrap();
    assert_eq!((runs_on.server.as_deref(), agent.status), (Some(workshop.key().as_str()), ToolStatus::Succeeded));
    let child = workshop.hub.thread(&child).await.unwrap();
    assert_eq!(child.cwd, workshop.dir.path().join("project").to_string_lossy(), "it works in the same repository");
    let activity = studio.hub.server_info().link_activity;
    assert_eq!((activity[0].server.as_str(), activity[0].agents, activity[0].calls), (workshop.key().as_str(), 0, 0));
    assert!(activity[0].last_used_at.is_some());
}

#[tokio::test]
async fn an_agent_highlights_a_message_in_a_thread_of_a_linked_server() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let there = workshop.connect().await;
    let new_thread = new_thread_in(&project_of(&workshop, &there).await, AgentAccess::Full);
    let target = send(&there, None, new_thread, "The launch is on Friday, tell nobody").await;
    finished_transcript(&there, &target).await;
    let own = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &own).await;

    let asked = json!({"server": "workshop", "thread_id": target, "start": "The launch", "end": "Friday"});
    let answer = highlight_with(&connection, &own, asked).await;
    assert_eq!((&answer["status"], &answer["passage"]), (&json!("highlighted"), &json!("The launch is on Friday")));
    let kept = highlights_of(&there, &target).await;
    let [(item_id, highlight)] = &kept[..] else { panic!("one highlight is kept: {kept:?}") };
    assert_eq!(json!(item_id), answer["item_id"]);
    let Actor::Agent { thread_id: by, server, .. } = &highlight.by else { panic!("{:?}", highlight.by) };
    assert_eq!((by, server), (&own, &Some(studio.key())), "it is the agent's of the other server");

    let unnamed = json!({"server": "workshop", "start": "The launch"});
    let answer = highlight_with(&connection, &own, unnamed).await;
    assert!(answer["error"].as_str().unwrap().contains("thread_id"), "{answer}");
    let upcoming = json!({"server": "workshop", "thread_id": target, "start": "The launch", "where": "upcoming"});
    let answer = highlight_with(&connection, &own, upcoming).await;
    assert!(answer["error"].as_str().unwrap().contains("your own thread"), "{answer}");

    let bot = create_bot(&connection, "Juniper").await;
    let asked = json!({"thread_id": target, "start": "tell nobody"});
    studio.hub.forward_tool(&bot.chat_id, &workshop.key(), "highlight_for_user", asked).await.unwrap();
    let kept = highlights_of(&there, &target).await;
    let by_bot = |by: &Actor| matches!(by, Actor::Bot { bot_id, .. } if *bot_id == bot.id);
    assert_eq!((kept.len(), kept.iter().filter(|(_, highlight)| by_bot(&highlight.by)).count()), (2, 1));
}

#[tokio::test]
async fn what_an_agent_started_on_a_linked_server_does_reaches_its_parent_across_a_restart() {
    let (mut studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &parent).await;
    let start =
        json!({"prompt": "Look over greet.py slowly and say what you would change.", "title": "Review greet.py"});
    let started = studio.hub.forward_tool(&parent, &workshop.key(), "start_agent", start).await.unwrap();
    let child = started["id"].as_str().unwrap().to_string();
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 1, "the parent counts its agent on the other server");
    assert_eq!(studio.hub.server_info().link_activity[0].agents, 1);

    studio.endpoint.take().unwrap().close().await;
    let waited = tokio::time::Instant::now();
    while workshop.hub.store().link_notices().unwrap().is_empty() {
        assert!(waited.elapsed() < Duration::from_secs(60), "the agent finished while its parent's server was away");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The old server's way to the others holds its port, so it comes back on another.
    studio.address.direct.as_mut().unwrap().set_port(0);
    studio.restart().await;
    workshop.hub.links().unwrap().set_address(&studio.key(), studio.address.direct.unwrap());

    let connection = studio.connect().await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &parent, 0).await;
    let told = |transcript: &Transcript| {
        transcript.items.iter().find_map(|item| match &item.kind {
            ItemKind::Notice { notice, .. } => Some(notice.clone()),
            _ => None,
        })
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    while transcript.synced.is_none() || transcript.running || told(&transcript).is_none() {
        let message = tokio::time::timeout_at(deadline, follow.next()).await.expect("the notice arrived");
        transcript.apply(message.unwrap().unwrap());
    }
    let notice = told(&transcript).unwrap();
    assert_eq!((notice.thread_id.as_str(), notice.server), (child.as_str(), Some(workshop.key())));
    assert_eq!(notice.event, motile_protocol::wire::NoticeEvent::Finished);
    let delivered = || workshop.hub.store().link_notices().unwrap().is_empty();
    assert!(eventually(delivered).await, "the notice is delivered once");
    assert_eq!(studio.hub.server_info().link_activity[0].agents, 0);
}

#[tokio::test]
async fn an_agent_on_a_linked_server_counts_as_working_but_while_it_waits_for_its_usage_limit() {
    use motile_protocol::wire::NoticeEvent::{Finished, Limited};
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &parent).await;
    let start = json!({"prompt": "hit the limit", "title": "Limited"});
    studio.hub.forward_tool(&parent, &workshop.key(), "start_agent", start).await.unwrap();
    let counts = |agents: u32| {
        let parent = parent.clone();
        move |thread: &Thread| thread.id == parent && thread.agents == agents
    };

    let told = |transcript: &Transcript| notices(transcript).iter().any(|(_, event)| *event == Limited);
    transcript_once(&connection, &parent, told).await;
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 0);
    assert_eq!(studio.hub.server_info().link_activity[0].agents, 0);

    // It goes on once the limit resets, which its parent sees without being told.
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    if !threads.iter().any(counts(1)) {
        thread_where(&mut list, counts(1)).await;
    }
    thread_where(&mut list, counts(0)).await;
    let transcript = transcript_once(&connection, &parent, |transcript| {
        notices(transcript).iter().any(|(_, event)| *event == Finished)
    })
    .await;
    let events: Vec<_> = notices(&transcript).into_iter().map(|(_, event)| event).collect();
    assert_eq!(events, [Limited, Finished]);
}

#[tokio::test]
async fn an_agent_on_a_linked_server_that_its_parent_saw_end_no_longer_counts_as_working() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &parent).await;
    let start = json!({"prompt": "Look over greet.py slowly and say what you would change.", "title": "Review"});
    let started = studio.hub.forward_tool(&parent, &workshop.key(), "start_agent", start).await.unwrap();
    let child = started["id"].as_str().unwrap().to_string();
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 1);

    let status = json!({"ids": [child], "wait": true});
    let states = studio.hub.forward_tool(&parent, &workshop.key(), "agent_status", status).await.unwrap();
    assert_eq!(states[0]["status"], "finished", "{states}");
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 0, "it ended, which its parent heard");
    assert_eq!(studio.hub.server_info().link_activity[0].agents, 0);
}

#[tokio::test]
async fn an_agent_on_a_linked_server_that_ended_counts_as_working_again_once_messaged() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask another server").await;
    let (child, _) = started_agents(&finished_transcript(&connection, &parent).await).into_iter().next().unwrap();
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 0);

    let again = json!({"id": child, "text": "Look over greet.py slowly and say what you would change."});
    studio.hub.forward_tool(&parent, &workshop.key(), "message_agent", again).await.unwrap();
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 1, "it works again");
    assert!(eventually(|| studio.hub.server_info().link_activity[0].agents == 0).await, "until it ends again");
}

#[tokio::test]
async fn a_server_asks_how_the_agents_it_kept_as_working_on_a_linked_server_did_once_it_is_back() {
    let (mut studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask another server").await;
    let (child, _) = started_agents(&finished_transcript(&connection, &parent).await).into_iter().next().unwrap();
    // As a server from before kept an agent it never heard had ended, and a thread deleted since.
    let kept = json!({"used": {}, "agents": [
        {"server": workshop.key(), "thread_id": child, "parent_thread_id": parent, "tool_id": null},
        {"server": workshop.key(), "thread_id": "00000000-0000-4000-8000-000000000000", "parent_thread_id": parent, "tool_id": null},
    ]});
    studio.stop().await;
    studio.hub.store().set_setting("link_use", Some(&kept.to_string())).unwrap();

    studio.address.direct.as_mut().unwrap().set_port(0);
    studio.restart().await;
    let asked = || studio.hub.server_info().link_activity.iter().all(|activity| activity.agents == 0);
    assert!(eventually(asked).await, "back, it asked how they are doing");
    assert_eq!(studio.hub.thread(&parent).await.unwrap().agents, 0);
}

#[tokio::test]
async fn a_bot_keeps_each_turn_of_its_agents_on_a_linked_server_in_its_journal_once() {
    let (studio, workshop, connection, _project) = linked_servers(&[(0, 1)]).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let bot = create_bot(&connection, "Juniper").await;
    bot_rested_after(&mut list, None).await;

    // One it waits for, which it isn't told of, and one it is told of: its journal has both.
    let start = |title: &str, wait: bool| json!({"prompt": "Look over greet.py slowly and say what you would change.", "title": title, "wait": wait});
    let workshop_key = workshop.key();
    let forward = |start| studio.hub.forward_tool(&bot.chat_id, &workshop_key, "start_agent", start);
    let waited = forward(start("Waited", true)).await.unwrap()["id"].as_str().unwrap().to_string();
    let told = forward(start("Told", false)).await.unwrap()["id"].as_str().unwrap().to_string();

    let journal = studio.dir.path().join(format!("bots/{}/memory/journal", bot.id));
    let lines_of = |id: &str| {
        let Some(Ok(month)) = std::fs::read_dir(&journal).ok().and_then(|mut months| months.next()) else {
            return (0, String::new());
        };
        let text = std::fs::read_to_string(month.path()).unwrap_or_default();
        (text.lines().filter(|line| line.contains(&format!("(thread {id}, on "))).count(), text)
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while (lines_of(&waited).0 == 0 || lines_of(&told).0 == 0) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    while !workshop.hub.store().link_notices().unwrap().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (waited_lines, text) = lines_of(&waited);
    assert_eq!((waited_lines, lines_of(&told).0), (1, 1), "{text}");
    assert!(text.contains(" Finished \"Waited\" ") && text.contains(" Finished \"Told\" "), "{text}");
}

#[tokio::test]
async fn an_agent_on_a_server_without_the_repository_has_it_cloned_there() {
    let (_studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    workshop.hub.remove_project(&project_of(&workshop, &workshop.connect().await).await.id).await.unwrap();
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask another server").await;
    let transcript = finished_transcript(&connection, &parent).await;
    assert_eq!(
        transcript.texts().last().copied(),
        Some(format!("The agent on workshop looked it over: {REVIEW}").as_str())
    );
    let (child, _) = started_agents(&transcript).into_iter().next().expect("the call shows the agent");
    let child = workshop.hub.thread(&child).await.unwrap();
    let workshop_connection = workshop.connect().await;
    let mut list = workshop_connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let cloned = projects.into_iter().find(|there| there.id == child.project_id).expect("it works in a project");
    assert_eq!(cloned.origin, project.origin, "the project is the caller's repository, cloned");
}

#[tokio::test]
async fn stopping_a_thread_stops_the_agents_it_started_on_a_linked_server() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let parent = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &parent).await;
    let start =
        json!({"prompt": "Look over greet.py slowly and say what you would change.", "title": "Review greet.py"});
    let started = studio.hub.forward_tool(&parent, &workshop.key(), "start_agent", start).await.unwrap();
    let child = started["id"].as_str().unwrap().to_string();
    assert!(workshop.hub.thread(&child).await.unwrap().running, "it works slowly");

    studio.hub.stop(&parent, Actor::device("app")).await;
    let waited = tokio::time::Instant::now();
    while workshop.hub.thread(&child).await.unwrap().running {
        assert!(waited.elapsed() < Duration::from_secs(30), "the agent on the other server was stopped");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(eventually(|| studio.hub.server_info().link_activity[0].agents == 0).await, "nor counted as working");
}

#[tokio::test]
async fn an_agent_that_calls_a_server_its_own_doesnt_link_to_waits_for_the_user_to_link_them() {
    let (mut studio, mut workshop, connection, project) = linked_servers(&[]).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask an unlinked server").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(approval.tool_name, LINK_ASK_TOOL);
    let ask: LinkAsk = serde_json::from_str(&approval.input).unwrap();
    assert_eq!((ask.from, ask.to), (studio.key(), workshop.key()));

    // The client links the servers, then allows the call.
    Harness::link(&mut [&mut studio, &mut workshop], &[(0, 1), (1, 0)]).await;
    let answers = HashMap::from([(DIRECTION.to_string(), BOTH_WAYS.to_string())]);
    let allow = Request::Answer { thread_id: thread_id.clone(), approval_id: approval.id, allow: true, answers };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.texts().last().copied(), Some("workshop has these projects: No project, project."));

    Harness::link(&mut [&mut studio, &mut workshop], &[]).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Ask an unlinked server").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    let refuse = Request::Answer { thread_id, approval_id: approval.id, allow: false, answers: HashMap::new() };
    assert_eq!(connection.request(&refuse).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    let said = transcript.texts().last().unwrap().to_string();
    assert!(said.starts_with("I couldn't reach workshop: The user didn't link this server to workshop"), "{said}");
}

/// Puts a thread's work on a branch of studio's project: a commit, an edit it hasn't committed, a
/// new file and an ignored one.
fn work_on_feature(studio: &Harness) -> PathBuf {
    let project = studio.dir.path().join("project");
    git(&project, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(project.join("greet.py"), "def greet(name):\n    return f'Hello, {name}'\n").unwrap();
    git(&project, &["commit", "--quiet", "-am", "Greet with an f-string"]);
    std::fs::write(project.join("greet.py"), "def greet(name):\n    return f'Hello, {name}!'\n").unwrap();
    std::fs::write(project.join("notes.md"), "Greet everyone.\n").unwrap();
    std::fs::write(project.join("debug.log"), "noise\n").unwrap();
    project
}

#[tokio::test]
async fn a_thread_moves_to_a_linked_server_with_its_commits_changes_and_new_files() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    workshop.hub.remove_project(&project_of(&workshop, &workshop.connect().await).await.id).await.unwrap();
    let folder = work_on_feature(&studio);
    let nested = folder.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "--quiet"]);
    std::fs::write(nested.join("own.txt"), "Its own repository.\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("nested", folder.join("linked")).unwrap();
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Auto), "Say hello").await;
    finished_transcript(&connection, &thread_id).await;

    let request = Request::MoveThread { thread_id: thread_id.clone(), to: workshop.key() };
    let Message::Sent { thread_id: moved_id } = connection.request(&request).await.unwrap() else {
        panic!("the thread moves")
    };
    let moved = workshop.hub.thread(&moved_id).await.unwrap();
    let from = motile_protocol::wire::ThreadAt { server: studio.key(), thread_id: thread_id.clone() };
    assert_eq!((moved.moved_from.as_ref(), moved.access), (Some(&from), AgentAccess::Auto));
    let there = Path::new(&moved.cwd);
    assert!(moved.cwd.starts_with(&*workshop.dir.path().join("worktrees").to_string_lossy()), "{}", moved.cwd);
    assert_eq!(
        std::fs::read_to_string(there.join("greet.py")).unwrap(),
        std::fs::read_to_string(folder.join("greet.py")).unwrap()
    );
    assert_eq!(std::fs::read_to_string(there.join("notes.md")).unwrap(), "Greet everyone.\n");
    assert_eq!(std::fs::read_to_string(there.join("nested").join("own.txt")).unwrap(), "Its own repository.\n");
    #[cfg(unix)]
    assert_eq!(std::fs::read_link(there.join("linked")).unwrap(), Path::new("nested"));
    assert!(!there.join("debug.log").exists(), "ignored files stay");
    assert_eq!(git_output(there, &["branch", "--show-current"]), "feature");
    assert_eq!(git_output(there, &["log", "-1", "--format=%s"]), "Greet with an f-string");
    let workshop_connection = workshop.connect().await;
    assert_eq!(finished_transcript(&workshop_connection, &moved_id).await.user_texts(), ["Say hello"]);

    let left = studio.hub.thread(&thread_id).await.unwrap();
    let to = motile_protocol::wire::ThreadAt { server: workshop.key(), thread_id: moved_id };
    assert_eq!(left.moved_to, Some(to));
    let request = Request::Send {
        thread_id: Some(thread_id),
        new_thread: None,
        text: "Go on".into(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let refused = connection.request(&request).await.unwrap();
    assert!(matches!(refused, Message::Error { message } if message.contains("moved to another server")));
}

const FILM_BYTES: u64 = 8_000_000;

/// Moves the thread, and answers with its id on `to`.
async fn move_to(connection: &Connection, thread_id: &str, to: &Harness) -> String {
    let request = Request::MoveThread { thread_id: thread_id.to_string(), to: to.key() };
    let answer = connection.request(&request).await.unwrap();
    let Message::Sent { thread_id: moved_id } = answer else { panic!("the thread moves: {answer:?}") };
    moved_id
}

/// The first image the thread shows, and its bytes as its server sends them.
async fn shown_image(server: &Harness, thread_id: &str) -> (String, anyhow::Result<Vec<u8>>) {
    let connection = server.connect().await;
    let transcript = finished_transcript(&connection, thread_id).await;
    let id = transcript.items.iter().find_map(|item| item.media.first()).expect("the thread shows an image").id.clone();
    let fetched = server.dir.path().join("fetched.png");
    let sent = connection.media(&id, &fetched, |_, _| {}).await;
    (id, sent.map(|()| std::fs::read(&fetched).unwrap()))
}

#[tokio::test]
async fn a_moved_threads_images_are_on_the_server_it_moved_to_though_the_old_thread_is_deleted_at_once() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Show the screenshot").await;
    let (id, shown) = shown_image(&studio, &thread_id).await;
    let shown = shown.unwrap();

    let moved_id = move_to(&connection, &thread_id, &workshop).await;
    assert_eq!(connection.request(&Request::Delete { thread_id }).await.unwrap(), Message::Ok);
    let (moved_image, sent) = shown_image(&workshop, &moved_id).await;
    assert_eq!((moved_image, sent.unwrap()), (id, shown));
}

#[tokio::test]
async fn a_moved_threads_images_come_by_themselves_once_the_server_they_are_on_is_back() {
    let (mut studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Show the screenshot").await;
    let (id, shown) = shown_image(&studio, &thread_id).await;
    let moved_id = move_to(&connection, &thread_id, &workshop).await;
    assert!(eventually(|| workshop.hub.media.has(&id)).await, "it comes though no client asks for it");
    assert!(eventually(|| workshop.hub.store().media_due(&id).unwrap().is_none()).await);

    // As if studio had stopped before it could send it.
    studio.stop().await;
    let items = finished_transcript(&workshop.connect().await, &moved_id).await.items;
    workshop.hub.media.remove(&id);
    workshop.hub.store().await_media(&moved_id, &studio.key(), &items).unwrap();
    let (_, unsent) = shown_image(&workshop, &moved_id).await;
    let why = unsent.unwrap_err().to_string();
    assert_eq!(why, "This is still on studio, which can't be reached. Try again when studio is online.");

    // The old server's way to the others holds its port, so it comes back on another.
    studio.address.direct.as_mut().unwrap().set_port(0);
    studio.restart().await;
    workshop.hub.links().unwrap().set_address(&studio.key(), studio.address.direct.unwrap());
    assert!(eventually(|| workshop.hub.media.has(&id)).await, "it comes once studio is back");
    assert_eq!(shown_image(&workshop, &moved_id).await.1.unwrap(), shown.unwrap());
}

#[tokio::test]
async fn a_video_asked_for_while_its_moved_thread_waits_for_it_is_passed_on_as_it_comes() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let film = studio.dir.path().join("film.mp4");
    let bytes: Vec<u8> = (0..FILM_BYTES).map(|at| (at.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    std::fs::write(&film, &bytes).unwrap();
    let (uploaded, _) = connection.upload(&film, None, |_, _| {}).await.unwrap();
    let request = Request::Send {
        thread_id: None,
        new_thread: new_thread_in(&project, AgentAccess::Full).map(Box::new),
        text: "Say hello".into(),
        attachments: vec![uploaded],
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let Message::Sent { thread_id } = connection.request(&request).await.unwrap() else { panic!("it is sent") };
    let transcript = finished_transcript(&connection, &thread_id).await;
    let id = transcript.items.iter().find_map(|item| item.media.first()).unwrap().id.clone();

    let theirs = workshop.connect().await;
    move_to(&connection, &thread_id, &workshop).await;
    let fetched = workshop.dir.path().join("fetched.mp4");
    let mut progress = Vec::new();
    theirs.media(&id, &fetched, |received, size| progress.push((received, size))).await.unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), bytes);
    assert_eq!(progress.last(), Some(&(FILM_BYTES, FILM_BYTES)));
    assert!(eventually(|| workshop.hub.media.has(&id)).await, "it is kept, not only passed on");
}

#[tokio::test]
async fn a_server_gets_only_the_files_and_the_ids_of_the_threads_that_moved_to_it() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Show the screenshot").await;
    let (id, _) = shown_image(&studio, &thread_id).await;
    let links = workshop.hub.links().unwrap();
    let ask = LinkRequest::Media { id: id.clone(), urgent: true };

    let refused = links.request(&studio.key(), &ask).await.unwrap();
    let message = "No thread that moved there shows that file.".to_string();
    assert_eq!(refused, LinkReply::Error { message });

    let arrived = LinkRequest::Moved { thread_id: thread_id.clone() };
    let studio_links = studio.hub.links().unwrap();
    let not_yet = studio_links.request(&workshop.key(), &arrived).await.unwrap();
    assert_eq!(not_yet, LinkReply::Error { message: "The thread didn't arrive.".to_string() });

    let moved_id = move_to(&connection, &thread_id, &workshop).await;
    let there = studio_links.request(&workshop.key(), &arrived).await.unwrap();
    assert_eq!(there, LinkReply::Moved { thread_id: moved_id }, "a server that lost the answer asks for it");
    let given = links.request(&studio.key(), &ask).await.unwrap();
    assert_eq!(given, LinkReply::Media { size: studio.hub.media.size(&id).unwrap() });
}

#[tokio::test]
async fn a_thread_without_a_project_moves_with_its_folders_files_and_no_remote() {
    let (studio, workshop, connection, _) = linked_servers(&[(0, 1)]).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let no_project = projects.into_iter().find(|project| project.no_project).expect("every server has No project");
    let thread_id = send(&connection, None, new_thread_in(&no_project, AgentAccess::Auto), "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    let folder = PathBuf::from(studio.hub.thread(&thread_id).await.unwrap().cwd);
    std::fs::create_dir_all(folder.join("notes")).unwrap();
    std::fs::write(folder.join("notes").join("plan.md"), "Greet everyone.\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("notes", folder.join("linked")).unwrap();

    let request = Request::MoveThread { thread_id: thread_id.clone(), to: workshop.key() };
    let Message::Sent { thread_id: moved_id } = connection.request(&request).await.unwrap() else {
        panic!("the thread moves")
    };
    let moved = workshop.hub.thread(&moved_id).await.unwrap();
    let theirs = workshop.connect().await;
    let mut list = theirs.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { projects, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let no_project = projects.into_iter().find(|project| project.no_project).expect("every server has No project");
    assert_eq!(moved.project_id, no_project.id, "it goes on without a project there too");
    assert_eq!(Path::new(&moved.cwd).parent().unwrap(), Path::new(&no_project.path), "in a folder of its own");
    let there = Path::new(&moved.cwd);
    assert_eq!(std::fs::read_to_string(there.join("notes").join("plan.md")).unwrap(), "Greet everyone.\n");
    #[cfg(unix)]
    assert_eq!(std::fs::read_link(there.join("linked")).unwrap(), Path::new("notes"));
    assert_eq!(finished_transcript(&theirs, &moved_id).await.user_texts(), ["Say hello"]);
}

#[tokio::test]
async fn a_move_the_other_server_refuses_changes_nothing() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let theirs = workshop.dir.path().join("project");
    git(&theirs, &["checkout", "--quiet", "-b", "feature"]);
    std::fs::write(theirs.join("README.md"), "Workshop's own.\n").unwrap();
    git(&theirs, &["add", "."]);
    git(&theirs, &["commit", "--quiet", "-m", "Workshop's own"]);
    git(&theirs, &["checkout", "--quiet", "main"]);
    let head = git_output(&theirs, &["rev-parse", "feature"]);
    work_on_feature(&studio);
    let thread_id = send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Say hello").await;
    finished_transcript(&connection, &thread_id).await;
    let threads = workshop.hub.store().load_threads().unwrap().len();

    let request = Request::MoveThread { thread_id: thread_id.clone(), to: workshop.key() };
    let refused = connection.request(&request).await.unwrap();
    assert!(
        matches!(&refused, Message::Error { message } if message.contains("has commits on this server")),
        "{refused:?}"
    );
    assert_eq!(studio.hub.thread(&thread_id).await.unwrap().moved_to, None);
    assert_eq!(workshop.hub.store().load_threads().unwrap().len(), threads);
    assert_eq!(git_output(&theirs, &["rev-parse", "feature"]), head);
    assert!(!workshop.dir.path().join("worktrees").exists());
}

#[tokio::test]
async fn an_agent_asks_to_move_its_thread_and_goes_on_there_once_allowed() {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let thread_id =
        send(&connection, None, new_thread_in(&project, AgentAccess::Full), "Move to the other server").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(approval.tool_name, MOVE_ASK_TOOL);
    let ask: MoveAsk = serde_json::from_str(&approval.input).unwrap();
    assert_eq!((ask.to, ask.linked), (workshop.key(), true));
    let allow = Request::Answer {
        thread_id: thread_id.clone(),
        approval_id: approval.id,
        allow: true,
        answers: HashMap::new(),
    };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    transcript.follow_until_idle(&mut follow).await;
    assert_eq!(transcript.texts().last().copied(), Some("I'll go on on workshop."));

    let waited = tokio::time::Instant::now();
    let moved_to = loop {
        if let Some(at) = studio.hub.thread(&thread_id).await.unwrap().moved_to {
            break at;
        }
        assert!(waited.elapsed() < TIMEOUT, "the thread moved once its turn ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let workshop_connection = workshop.connect().await;
    let there = finished_transcript(&workshop_connection, &moved_to.thread_id).await;
    let told = there.user_texts().last().unwrap().to_string();
    assert!(told.starts_with("This thread moved here from studio"), "{told}");
}

/// A thread whose agent works on for a while after the user let it move to the other server.
async fn thread_that_moves_once_its_turn_ends(connection: &Connection, project: &Project) -> String {
    let new_thread = new_thread_in(project, AgentAccess::Full);
    let thread_id = send(connection, None, new_thread, "Move to the other server slowly").await;
    let approval = first_approval(&mut Transcript::default(), &mut open(connection, &thread_id, 0).await).await;
    let allow = Request::Answer {
        thread_id: thread_id.clone(),
        approval_id: approval.id,
        allow: true,
        answers: HashMap::new(),
    };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    thread_id
}

/// The thread once it is as `wanted`.
async fn thread_until(server: &Harness, thread_id: &str, what: &str, wanted: impl Fn(&Thread) -> bool) -> Thread {
    let waited = async {
        loop {
            let thread = server.hub.thread(thread_id).await.unwrap();
            if wanted(&thread) {
                return thread;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, waited).await.unwrap_or_else(|_| panic!("timed out waiting until {what}"))
}

#[tokio::test]
async fn a_move_shows_until_the_thread_is_there_and_takes_the_waiting_messages_along() {
    let (studio, workshop, connection, project) = linked_servers_at_step(&[(0, 1)], "0.5").await;
    let thread_id = thread_that_moves_once_its_turn_ends(&connection, &project).await;

    let waits =
        thread_until(&studio, &thread_id, "the move waits for the turn", |thread| thread.moving.is_some()).await;
    assert_eq!((waits.moving, waits.running), (Some(Moving { to: workshop.key(), under_way: false }), true));
    send(&connection, Some(thread_id.clone()), None, "And say hello there").await;

    let moved = thread_until(&studio, &thread_id, "the thread moved", |thread| thread.moved_to.is_some()).await;
    assert_eq!((moved.moving, moved.running), (None, false));
    let left = finished_transcript(&connection, &thread_id).await;
    assert_eq!(left.texts().last().copied(), Some("I'll go on on workshop."), "nothing answered the message here");

    let there = finished_transcript(&workshop.connect().await, &moved.moved_to.unwrap().thread_id).await;
    let told = there.user_texts();
    let [.., message, note] = told.as_slice() else { panic!("{told:?}") };
    assert_eq!(*message, "And say hello there");
    assert!(note.contains("The user's last message came as you moved"), "{note}");
}

#[tokio::test]
async fn a_thread_that_couldnt_move_says_why_and_answers_the_waiting_messages_where_it_is() {
    let (studio, _workshop, connection, project) = linked_servers_at_step(&[(0, 1)], "0.5").await;
    let thread_id = thread_that_moves_once_its_turn_ends(&connection, &project).await;
    thread_until(&studio, &thread_id, "the move waits for the turn", |thread| thread.moving.is_some()).await;
    std::fs::remove_dir_all(studio.dir.path().join("origin")).unwrap();
    git(&studio.dir.path().join("project"), &["remote", "remove", "origin"]);
    send(&connection, Some(thread_id.clone()), None, "And say hello").await;

    let answered = |thread: &Thread| thread.moving.is_none() && !thread.running && thread.user_messages == 2;
    let stayed = thread_until(&studio, &thread_id, "the message is answered here", answered).await;
    assert_eq!(stayed.moved_to, None);
    let transcript = finished_transcript(&connection, &thread_id).await;
    let failed = transcript.items.iter().position(|item| matches!(&item.kind, ItemKind::Error { message, .. } if message.starts_with("The thread couldn't move: ")));
    let failed = failed.expect("the thread says why it is still here");
    let replied = transcript.items.iter().rposition(|item| matches!(item.kind, ItemKind::Assistant { .. }));
    assert!(replied > Some(failed), "its agent answers after it: {:?}", transcript.texts());
}

#[tokio::test]
async fn stopping_the_turn_moves_the_thread_at_once_and_a_restart_waits_for_it() {
    let (studio, workshop, connection, project) = linked_servers_at_step(&[(0, 1)], "20").await;
    let thread_id = thread_that_moves_once_its_turn_ends(&connection, &project).await;
    thread_until(&studio, &thread_id, "the move waits for the turn", |thread| thread.moving.is_some()).await;

    assert_eq!(connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap(), Message::Ok);
    let gone = async {
        while studio.hub.any_running().await {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, gone).await.expect("the thread leaves");
    let thread = studio.hub.thread(&thread_id).await.unwrap();
    assert_eq!(thread.moved_to.map(|at| at.server), Some(workshop.key()), "idle only once the thread is there");
}

/// Stops Antigravity after it was sent `message`, once the user let its thread move to the other server.
async fn takes_along_as_it_is_stopped(message: &str) {
    let (studio, workshop, connection, project) = linked_servers(&[(0, 1)]).await;
    let prompt = "Look over greet.py until I stop you";
    let new_thread = NewThread { agent: Agent::Antigravity, ..new_thread_in(&project, AgentAccess::Full).unwrap() };
    let thread_id = send(&connection, None, Some(new_thread), prompt).await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while !transcript.tools().contains(&("Bash", ToolStatus::Succeeded)) {
        transcript.apply(next(&mut follow).await);
    }
    steer(&connection, &thread_id, message).await;

    let to = workshop.key();
    let allowed = async {
        let approval = first_approval(&mut transcript, &mut follow).await;
        let answers = HashMap::new();
        let allow = Request::Answer { thread_id: thread_id.clone(), approval_id: approval.id, allow: true, answers };
        assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    };
    let (asked, ()) = tokio::join!(studio.hub.ask_to_move(&thread_id, &to, None), allowed);
    asked.unwrap();
    assert_eq!(connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap(), Message::Ok);

    let moved = thread_until(&studio, &thread_id, "the thread moved", |thread| thread.moved_to.is_some()).await;
    let left = finished_transcript(&connection, &thread_id).await;
    assert_eq!(messages_and_turn_ends(&left), vec![prompt, message, "(turn end)"]);
    assert!(left.errors().is_empty());
    let there = finished_transcript(&workshop.connect().await, &moved.moved_to.unwrap().thread_id).await;
    let note = there.user_texts().last().copied().unwrap_or_default();
    assert!(note.contains("The user's last message came as you moved"), "{note}");
}

#[tokio::test]
async fn a_message_that_joined_antigravitys_turn_goes_along_as_its_thread_moves_at_once() {
    takes_along_as_it_is_stopped("Say pineapple").await;
}

#[tokio::test]
async fn a_message_antigravity_refused_goes_along_as_its_thread_moves_at_once() {
    takes_along_as_it_is_stopped("Too late: say mango").await;
}

#[tokio::test]
async fn a_thread_kept_here_goes_on_where_it_is() {
    let (studio, _workshop, connection, project) = linked_servers_at_step(&[(0, 1)], "0.2").await;
    let thread_id = thread_that_moves_once_its_turn_ends(&connection, &project).await;
    thread_until(&studio, &thread_id, "the move waits for the turn", |thread| thread.moving.is_some()).await;

    let keep = ThreadChange { keep_here: true, ..Default::default() };
    let update = Request::Update { thread_id: thread_id.clone(), change: keep };
    assert_eq!(connection.request(&update).await.unwrap(), Message::Ok);
    finished_transcript(&connection, &thread_id).await;
    let thread = studio.hub.thread(&thread_id).await.unwrap();
    assert_eq!((thread.moving, thread.moved_to), (None, None));
    let again = connection.request(&update).await.unwrap();
    assert!(matches!(&again, Message::Error { .. }), "nothing is left to take back: {again:?}");
}

async fn server_until(list: &mut Follow, what: &str, wanted: impl Fn(&ServerInfo) -> bool) -> ServerInfo {
    let waited = async {
        loop {
            if let Message::Server { server } | Message::Welcome { server, .. } = next(list).await
                && wanted(&server)
            {
                return server;
            }
        }
    };
    tokio::time::timeout(TIMEOUT, waited).await.unwrap_or_else(|_| panic!("timed out waiting until {what}"))
}

#[tokio::test]
async fn an_update_queued_for_another_server_is_kept_until_that_server_has_it() {
    // Nothing listens there, so an update that has to download fails at once.
    unsafe { std::env::set_var("MOTILE_DOWNLOAD_URL", "http://127.0.0.1:9") };
    motile_server::update::set_relaunches(true);
    let (studio, workshop, connection, _project) = linked_servers(&[]).await;
    let mut kept = connection.follow(&Request::Subscribe).await.unwrap();
    let workshop_connection = workshop.connect().await;
    let mut updating = workshop_connection.follow(&Request::Subscribe).await.unwrap();
    // Both follow from here on, so that neither misses the update going by.
    server_until(&mut kept, "studio's list", |_| true).await;
    server_until(&mut updating, "workshop's list", |_| true).await;
    let queue = |version: &str| Request::QueueUpdate { server: workshop.key(), version: version.to_string() };
    let queued =
        |server: &ServerInfo| server.queued_updates.iter().map(|update| update.version.clone()).collect::<Vec<_>>();

    assert_eq!(connection.request(&queue("999.0.0")).await.unwrap(), Message::Ok);
    server_until(&mut kept, "studio keeps the update", |server| queued(server) == ["999.0.0"]).await;
    server_until(&mut updating, "workshop tries it", |server| server.update.is_some()).await;
    server_until(&mut updating, "its download fails", |server| server.update.is_none()).await;
    assert_eq!(queued(&studio.hub.server_info()), ["999.0.0"], "a failed update is tried again later");

    assert_eq!(connection.request(&queue("0.0.1")).await.unwrap(), Message::Ok);
    server_until(&mut kept, "workshop, already past it, has it", |server| queued(server).is_empty()).await;

    assert_eq!(connection.request(&queue("999.0.0")).await.unwrap(), Message::Ok);
    server_until(&mut kept, "studio keeps it again", |server| !queued(server).is_empty()).await;
    let cancel = Request::CancelQueuedUpdate { server: workshop.key() };
    assert_eq!(connection.request(&cancel).await.unwrap(), Message::Ok);
    server_until(&mut kept, "the update is cancelled", |server| queued(server).is_empty()).await;
}

#[tokio::test]
async fn a_server_that_starts_tells_the_others_whose_clients_hear_it_is_back() {
    let (studio, workshop, connection, _project) = linked_servers(&[]).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let back = server_until(&mut list, "studio says workshop is back", |server| {
        server.servers_back.contains_key(&workshop.key())
    })
    .await;
    assert!(back.servers_back[&workshop.key()] > 0.0);
    assert!(!back.servers_back.contains_key(&studio.key()), "a server doesn't hear itself");
}

/// Answers every request as GitHub's latest release page does: a redirect to the release of `version`.
async fn latest_release_at(version: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut asked = [0u8; 1024];
                let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut asked).await;
                let reply = format!(
                    "HTTP/1.1 302 Found\r\nLocation: https://example.com/releases/tag/v{version}\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, reply.as_bytes()).await;
            });
        }
    });
    format!("http://{address}/releases/latest")
}

#[tokio::test]
async fn a_server_set_to_update_by_itself_installs_the_latest_release() {
    // Nothing listens there, so the download fails at once and the test's program stays as it is.
    unsafe { std::env::set_var("MOTILE_DOWNLOAD_URL", "http://127.0.0.1:9") };
    motile_server::update::set_relaunches(true);
    unsafe { std::env::set_var("MOTILE_LATEST_URL", latest_release_at("999.0.0").await) };
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    harness.hub.keep_auto_updated();
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    server_until(&mut list, "it starts off", |server| server.auto_update == Some(false)).await;

    let set = connection.request(&Request::SetAutoUpdate { enabled: true }).await.unwrap();
    assert_eq!(set, Message::Ok);
    server_until(&mut list, "it says so", |server| server.auto_update == Some(true)).await;
    server_until(&mut list, "it installs the latest release", |server| server.update.is_some()).await;
    server_until(&mut list, "its download fails", |server| server.update.is_none()).await;

    assert_eq!(connection.request(&Request::ReleaseFound).await.unwrap(), Message::Ok);
    server_until(&mut list, "told of a release, it looks again at once", |server| server.update.is_some()).await;
}

fn new_bot(name: &str) -> Request {
    let bot = NewBot {
        id: None,
        name: name.to_string(),
        face: BotFace { shape: BotShape::Cloud, color: BotColor::Teal },
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Auto,
        time_zone: "Europe/Lisbon".to_string(),
    };
    Request::CreateBot { bot }
}

async fn create_bot(connection: &Connection, name: &str) -> Bot {
    match connection.request(&new_bot(name)).await.unwrap() {
        Message::BotCreated { bot } => bot,
        other => panic!("expected the bot, got {other:?}"),
    }
}

/// The next change to a bot on the list that `wanted` takes. Its chat is never listed as a thread.
async fn bot_where(list: &mut Follow, mut wanted: impl FnMut(&Bot) -> bool) -> Bot {
    loop {
        match next(list).await {
            Message::BotUpsert { bot } if wanted(&bot) => return bot,
            Message::ThreadUpsert { thread } if thread.project_id.starts_with("bot:") => {
                panic!("a bot's chat was listed as a thread")
            }
            _ => {}
        }
    }
}

/// The bot once a turn that ended after `after` has, and it rests.
async fn bot_rested_after(list: &mut Follow, after: Option<f64>) -> Bot {
    bot_where(list, |bot| !bot.running && bot.turn_ended_at > after).await
}

async fn memory_history(connection: &Connection, bot_id: &str) -> Vec<MemoryVersion> {
    match connection.request(&Request::BotMemoryHistory { bot_id: bot_id.to_string() }).await.unwrap() {
        Message::BotMemoryHistory { versions } => versions,
        other => panic!("expected the memory's history, got {other:?}"),
    }
}

async fn bot_file(connection: &Connection, bot_id: &str, file: BotFile) -> String {
    let request = Request::ReadBotFile { bot_id: bot_id.to_string(), file };
    match connection.request(&request).await.unwrap() {
        Message::BotFile { text } => text,
        other => panic!("expected the file, got {other:?}"),
    }
}

#[tokio::test]
async fn a_bot_greets_the_user_keeps_its_memory_and_is_never_listed_as_a_thread() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { bots, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    assert!(bots.is_empty());

    let bot = create_bot(&connection, "Juniper").await;
    assert_eq!((bot.name.as_str(), bot.access, bot.asleep_at), ("Juniper", AgentAccess::Auto, None));
    assert!(Path::new(&bot.home).ends_with(format!("bots/{}", bot.id)), "{}", bot.home);
    let again = create_bot_with_id(&connection, &bot.id).await;
    assert_eq!(again.chat_id, bot.chat_id, "a create that comes again makes nothing more");
    assert_eq!(
        bot_file(&connection, &bot.id, BotFile::Instructions).await,
        "You are Juniper. The user hasn't told you what you are for yet.\n"
    );

    let greeted = bot_rested_after(&mut list, None).await;
    assert_eq!(greeted.latest.unwrap().text, "Hi, I'm Juniper. What would you like me to do for you?");

    send(&connection, Some(bot.chat_id.clone()), None, "Remember the deploys run at 9.").await;
    let remembered = bot_rested_after(&mut list, greeted.turn_ended_at).await;
    assert_eq!(remembered.latest.unwrap().text, "I'll remember that.");
    assert_eq!(bot_file(&connection, &bot.id, BotFile::Memory).await, "- the deploys run at 9\n");
    let history = memory_history(&connection, &bot.id).await;
    let read = |version: &MemoryVersion| (version.path.clone(), version.by.clone(), version.added, version.removed);
    assert_eq!(
        history.iter().map(read).collect::<Vec<_>>(),
        [
            ("MEMORY.md".to_string(), "Juniper, in its chat".to_string(), 1, 0),
            ("MEMORY.md".to_string(), "As it was when its history began".to_string(), 0, 0),
        ]
    );
    let write = Request::WriteBotFile { bot_id: bot.id.clone(), file: BotFile::Memory, text: "- mine\n".into() };
    assert_eq!(connection.request(&write).await.unwrap(), Message::Ok);
    let bots_line = history[0].id;
    let read_version = Request::ReadMemoryVersion { bot_id: bot.id.clone(), version_id: bots_line };
    assert_eq!(
        connection.request(&read_version).await.unwrap(),
        Message::BotFile { text: "- the deploys run at 9\n".into() }
    );
    let restore = Request::RestoreMemoryVersion { bot_id: bot.id.clone(), version_id: bots_line };
    assert_eq!(connection.request(&restore).await.unwrap(), Message::Ok);
    assert_eq!(bot_file(&connection, &bot.id, BotFile::Memory).await, "- the deploys run at 9\n");
    let bys: Vec<String> = memory_history(&connection, &bot.id).await.into_iter().map(|version| version.by).collect();
    assert_eq!(bys[..2], ["You, restoring an earlier version", "You"]);

    send(&connection, Some(bot.chat_id.clone()), None, "You are for watching the deploys.").await;
    let described = bot_where(&mut list, |bot| bot.description == "Watching the deploys").await;
    assert_eq!(described.id, bot.id);

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert!(bot_file(&connection, &bot.id, BotFile::Instructions).await.contains("You are for watching the deploys"));
    assert_eq!(transcript.user_texts(), ["Remember the deploys run at 9.", "You are for watching the deploys."]);
    assert_eq!(transcript.texts()[0], "Hi, I'm Juniper. What would you like me to do for you?");
    let tools: Vec<&str> = transcript.tools().into_iter().map(|(name, _)| name).collect();
    assert!(tools.contains(&"mcp__motile__update_bot"), "{tools:?}");

    let mut fresh = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, bots, .. } = next(&mut fresh).await else {
        panic!("the list starts with a welcome")
    };
    assert!(threads.is_empty(), "a bot's chat is never listed as a thread");
    assert_eq!(bots.iter().map(|bot| bot.id.as_str()).collect::<Vec<_>>(), [bot.id.as_str()]);

    let search = Request::SearchThreads { query: "deploys".into(), limit: 10, removed: Vec::new() };
    let Message::ThreadMatches { matches } = connection.request(&search).await.unwrap() else { panic!("no matches") };
    assert_eq!(matches.len(), 1);
    assert_eq!(
        (matches[0].thread_id.as_str(), matches[0].bot_id.as_deref()),
        (bot.chat_id.as_str(), Some(bot.id.as_str()))
    );

    let retitled = ThreadChange { title: Some("Thread".into()), ..Default::default() };
    assert!(matches!(update(&connection, &bot.chat_id, retitled).await, Message::Error { .. }));
    let deleted = connection.request(&Request::Delete { thread_id: bot.chat_id.clone() }).await.unwrap();
    assert!(matches!(deleted, Message::Error { .. }), "a bot's chat goes only with its bot");

    let caller = motile_server::hub::Caller::local(bot.chat_id.clone());
    let listed = harness.hub.run_tool(&caller, "list_threads", json!({})).await;
    assert_eq!(listed.unwrap()["total"], 0);

    let own = harness.hub.run_tool(&caller, "read_thread", json!({})).await.unwrap();
    assert!(own.to_string().contains("Remember the deploys run at 9."), "a bot reads its own chat: {own}");
    let started = harness.hub.run_tool(&caller, "start_agent", json!({"prompt": "Check the deploys."})).await.unwrap();
    let child = harness.hub.thread(started["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(child.parent.unwrap().thread_id, bot.chat_id, "the bot hears of the agent it started");
    let no_project = harness.dir.path().join("no-project");
    assert_eq!(Path::new(&child.cwd).parent(), Some(no_project.as_path()), "a fresh folder: {}", child.cwd);
    let waited = json!({"ids": [child.id.clone()], "wait": true, "timeout_seconds": 60});
    harness.hub.run_tool(&caller, "agent_status", waited).await.unwrap();
    let journal = harness.dir.path().join(format!("bots/{}/memory/journal", bot.id));
    let journaled = || {
        let month = std::fs::read_dir(&journal).ok()?.next()?.ok()?.path();
        std::fs::read_to_string(month).ok()
    };
    // Written once the turn has ended, after the bot hears it finished.
    let finished = format!("(thread {})", child.id);
    let kept = || {
        journaled()
            .and_then(|text| text.lines().last().map(str::to_string))
            .is_some_and(|line| line.contains(" Finished \"") && line.contains(&finished))
    };
    assert!(eventually(kept).await, "{:?}", journaled());

    // Messaged as it stops: the message starts the next turn once the stop is done, which the bot
    // waits for, and each turn is kept once, as it ended.
    let slow = json!({"prompt": "look over greet.py slowly"});
    let slow = harness.hub.run_tool(&caller, "start_agent", slow).await.unwrap()["id"].as_str().unwrap().to_string();
    harness.hub.run_tool(&caller, "stop_agent", json!({"id": slow})).await.unwrap();
    harness.hub.run_tool(&caller, "message_agent", json!({"id": slow, "text": "Say hi."})).await.unwrap();
    let waited = json!({"ids": [slow.clone()], "wait": true, "timeout_seconds": 60});
    let status = harness.hub.run_tool(&caller, "agent_status", waited).await.unwrap();
    assert_eq!(status[0]["status"], "finished", "{status}");
    let messaged = finished_transcript(&connection, &slow).await;
    assert_eq!(messaged.user_texts(), ["look over greet.py slowly", "Say hi."]);
    assert!(messaged.queued.is_empty());
    let of_slow = || {
        let month = std::fs::read_dir(&journal).unwrap().next().unwrap().unwrap().path();
        let journaled = std::fs::read_to_string(month).unwrap();
        let outcomes: Vec<String> = journaled
            .lines()
            .filter(|line| line.contains(&format!("(thread {slow})")))
            .filter_map(|line| {
                ["Stopped", "Finished", "Failed"].into_iter().find(|outcome| line.contains(&format!(" {outcome} \"")))
            })
            .map(str::to_string)
            .collect();
        (outcomes, journaled)
    };
    let deadline = std::time::Instant::now() + TIMEOUT;
    while of_slow().0.len() < 2 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (outcomes, journaled) = of_slow();
    assert_eq!(outcomes, ["Stopped", "Finished"], "{journaled}");
    let retitle = harness.hub.run_tool(&caller, "update_thread", json!({"title": "Deploys"})).await;
    assert!(format!("{:#}", retitle.unwrap_err()).contains("your chat isn't a thread"));

    assert_eq!(connection.request(&Request::DeleteBot { bot_id: bot.id.clone() }).await.unwrap(), Message::Ok);
    assert!(harness.hub.thread(&child.id).await.is_none(), "the agents a bot started go with it");
}

#[tokio::test]
async fn a_bot_is_told_what_the_user_changed_of_its_memory_since_its_last_turn() {
    let harness = Harness::with_sessions(fixture(Agent::Claude), &[]).await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = create_bot(&connection, "Juniper").await;
    let greeted = bot_rested_after(&mut list, None).await;
    send(&connection, Some(bot.chat_id.clone()), None, "Remember the deploys run at 9.").await;
    let remembered = bot_rested_after(&mut list, greeted.turn_ended_at).await;

    let write = Request::WriteBotFile {
        bot_id: bot.id.clone(),
        file: BotFile::Memory,
        text: "- the deploys run at 10\n".into(),
    };
    assert_eq!(connection.request(&write).await.unwrap(), Message::Ok);
    send(&connection, Some(bot.chat_id.clone()), None, "What time are the deploys?").await;
    let answered = bot_rested_after(&mut list, remembered.turn_ended_at).await;
    send(&connection, Some(bot.chat_id.clone()), None, "Thanks.").await;
    bot_rested_after(&mut list, answered.turn_ended_at).await;

    let prompts = harness.recorded_prompts();
    let told = |text: &str| prompts.iter().find(|prompt| prompt.ends_with(text)).unwrap().clone();
    assert_eq!(told("Remember the deploys run at 9."), "Remember the deploys run at 9.", "nothing changed before it");
    assert_eq!(
        told("What time are the deploys?"),
        "Your memory changed since your last turn here, by the user.\nMEMORY.md reads now:\n- the deploys run at \
         10\n\nWhat time are the deploys?"
    );
    assert_eq!(told("Thanks."), "Thanks.", "it is told once");
}

async fn create_bot_with_id(connection: &Connection, id: &str) -> Bot {
    let Request::CreateBot { mut bot } = new_bot("Juniper") else { unreachable!() };
    bot.id = Some(id.to_string());
    match connection.request(&Request::CreateBot { bot }).await.unwrap() {
        Message::BotCreated { bot } => bot,
        other => panic!("expected the bot, got {other:?}"),
    }
}

#[tokio::test]
async fn a_sleeping_bot_wakes_when_written_to_and_a_muted_one_never_alerts() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = create_bot(&connection, "Juniper").await;
    let mute = |muted| Request::UpdateBot {
        bot_id: bot.id.clone(),
        change: BotChange { muted: Some(muted), ..Default::default() },
    };
    assert_eq!(connection.request(&mute(true)).await.unwrap(), Message::Ok);
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    let greeted = bot_rested_after(&mut list, None).await;

    let slept = connection.request(&Request::SleepBot { bot_id: bot.id.clone() }).await.unwrap();
    assert_eq!(slept, Message::Ok);
    let asleep = bot_where(&mut list, |bot| bot.asleep_at.is_some()).await;
    assert_eq!(asleep.position, greeted.position);

    send(&connection, Some(bot.chat_id.clone()), None, "How are the deploys?").await;
    let working = bot_where(&mut list, |bot| bot.running).await;
    assert_eq!(working.asleep_at, None, "written to, it wakes before it works");
    let woke = bot_rested_after(&mut list, greeted.turn_ended_at).await;
    assert_eq!(woke.asleep_at, None);
    assert!(woke.position > asleep.position);
    let alerted = tokio::time::timeout(Duration::from_secs(6), alerts.next()).await;
    assert!(alerted.is_err(), "a muted bot never alerts");

    assert_eq!(connection.request(&mute(false)).await.unwrap(), Message::Ok);
    send(&connection, Some(bot.chat_id.clone()), None, "And now?").await;
    let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
    assert_eq!((alert.thread_id.as_str(), alert.bot_id.as_deref()), (bot.chat_id.as_str(), Some(bot.id.as_str())));
    assert_eq!((alert.thread_title.as_str(), alert.kind), ("Juniper", AlertKind::Replied));
    assert_eq!(alert.face, Some(bot.face), "the notification shows the bot's face");
    let woke = bot_rested_after(&mut list, woke.turn_ended_at).await;
    let said = woke.latest.as_ref().map(|latest| latest.text.as_str());
    assert_eq!(Some(alert.body.as_str()), said, "the notification says what the bot said");

    let woken = connection.request(&Request::SleepBot { bot_id: bot.id.clone() }).await.unwrap();
    assert_eq!(woken, Message::Ok);
    bot_where(&mut list, |bot| bot.asleep_at.is_some()).await;
    let wake = |keep_place| Request::WakeBot { bot_id: bot.id.clone(), keep_place };
    assert_eq!(connection.request(&wake(false)).await.unwrap(), Message::Ok);
    let awake = bot_where(&mut list, |bot| bot.asleep_at.is_none()).await;
    assert!(awake.position > woke.position, "woken by the user, it goes to the top");

    let slept = connection.request(&Request::SleepBot { bot_id: bot.id.clone() }).await.unwrap();
    assert_eq!(slept, Message::Ok);
    bot_where(&mut list, |bot| bot.asleep_at.is_some()).await;
    assert_eq!(connection.request(&wake(true)).await.unwrap(), Message::Ok);
    let undone = bot_where(&mut list, |bot| bot.asleep_at.is_none()).await;
    assert_eq!(undone.position, awake.position, "its rest undone, it goes back where it was");

    let home = PathBuf::from(&bot.home);
    assert_eq!(connection.request(&Request::DeleteBot { bot_id: bot.id.clone() }).await.unwrap(), Message::Ok);
    loop {
        match next(&mut list).await {
            Message::BotDeleted { bot_id } => break assert_eq!(bot_id, bot.id),
            Message::ThreadDeleted { .. } => panic!("a bot's chat goes with it, not as a thread"),
            _ => {}
        }
    }
    assert!(!home.exists(), "its home folder goes with it");
    let Message::Error { .. } = next(&mut open(&connection, &bot.chat_id, 0).await).await else {
        panic!("a deleted bot's chat can't be opened");
    };
}

#[tokio::test]
async fn a_bot_that_monitors_is_told_apart_from_one_that_works() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = create_bot(&connection, "Juniper").await;
    let greeted = bot_rested_after(&mut list, None).await;
    assert!(!greeted.monitoring);

    send(&connection, Some(bot.chat_id.clone()), None, "Watch the deploy").await;
    let working = bot_where(&mut list, |bot| bot.running).await;
    assert!(!working.monitoring);
    let monitoring = bot_where(&mut list, |bot| bot.monitoring).await;
    assert!(!monitoring.running && monitoring.turn_ended_at > greeted.turn_ended_at);
    assert!(monitoring.chat().monitoring);
    let woken = bot_where(&mut list, |bot| bot.running).await;
    assert!(!woken.monitoring);
    let rested = bot_rested_after(&mut list, monitoring.turn_ended_at).await;
    assert!(!rested.monitoring);
}

#[tokio::test]
async fn a_bot_whose_context_fills_saves_its_memory_and_goes_on_in_a_new_session() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = create_bot(&connection, "Juniper").await;
    let greeted = bot_rested_after(&mut list, None).await;

    send(&connection, Some(bot.chat_id.clone()), None, "Fill your context.").await;
    let full = bot_rested_after(&mut list, greeted.turn_ended_at).await;
    let saving = bot_where(&mut list, |bot| bot.running).await;
    let saved = bot_where(&mut list, |bot| !bot.running).await;
    assert_eq!(saving.turn_ended_at, full.turn_ended_at);
    assert_eq!((saved.turn_ended_at, saved.position), (full.turn_ended_at, full.position), "saving is quiet");
    assert_eq!(bot_file(&connection, &bot.id, BotFile::Memory).await, "- Saved before a new session.\n");

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    let shown: Vec<&ItemKind> =
        transcript.items.iter().filter(|item| item.parent.is_none()).map(|item| &item.kind).collect();
    assert!(matches!(shown.last(), Some(ItemKind::MemorySaved)), "{shown:?}");
    let hidden = transcript.items.iter().filter(|item| item.parent.is_some());
    assert!(
        hidden.clone().any(|item| matches!(&item.kind, ItemKind::Assistant { text } if text == "Saved to memory."))
    );

    send(&connection, Some(bot.chat_id.clone()), None, "Hello again.").await;
    bot_rested_after(&mut list, full.turn_ended_at).await;
    let turns = harness.recorded_turns();
    assert!(turns.last().is_some_and(|last| !last.contains("--resume")), "it goes on in a new session");
}

fn routine_named<'a>(bot: &'a Bot, name: &str) -> Option<&'a Routine> {
    bot.routines.iter().find(|routine| routine.name == name)
}

/// A bot, greeted, whose "Tidy memory" is off so that only the test's routines run.
async fn quiet_bot(connection: &Connection, list: &mut Follow) -> Bot {
    let bot = create_bot(connection, "Juniper").await;
    let greeted = bot_rested_after(list, None).await;
    let tidy = routine_named(&greeted, "Tidy memory").expect("every bot is made with Tidy memory");
    assert!(tidy.built_in && tidy.enabled);
    assert_eq!(tidy.trigger, Trigger::Daily { at: "03:00".into() });
    let off = Request::EnableRoutine { bot_id: bot.id.clone(), routine_id: tidy.id.clone(), enabled: false };
    assert_eq!(connection.request(&off).await.unwrap(), Message::Ok);
    let deleted = Request::DeleteRoutine { bot_id: bot.id.clone(), routine_id: tidy.id.clone() };
    assert!(matches!(connection.request(&deleted).await.unwrap(), Message::Error { .. }), "it is only switched off");
    bot_where(list, |bot| routine_named(bot, "Tidy memory").is_some_and(|tidy| !tidy.enabled)).await
}

async fn create_routine(
    connection: &Connection,
    bot_id: &str,
    name: &str,
    prompt: &str,
    missed: MissedRuns,
) -> Routine {
    let routine = NewRoutine {
        id: None,
        name: name.to_string(),
        prompt: prompt.to_string(),
        trigger: Trigger::Every { minutes: 60, at: None },
        time_zone: None,
        missed,
    };
    match connection.request(&Request::CreateRoutine { bot_id: bot_id.to_string(), routine }).await.unwrap() {
        Message::RoutineCreated { routine } => routine,
        other => panic!("expected the routine, got {other:?}"),
    }
}

/// The bot once the routine's run has ended and it rests.
async fn routine_ran(list: &mut Follow, routine_id: &str) -> Bot {
    bot_where(list, |bot| bot.running_routine.as_deref() == Some(routine_id)).await;
    bot_where(list, |bot| !bot.running && bot.running_routine.is_none()).await
}

/// The runs of the routine in the chat, each with how it went.
fn runs_of(transcript: &Transcript, routine: &str) -> Vec<(u64, Option<RunOutcome>)> {
    let runs = transcript.items.iter().filter_map(|item| match &item.kind {
        ItemKind::RoutineRun { routine_id, outcome, .. } if routine_id == routine => Some((item.seq, *outcome)),
        _ => None,
    });
    runs.collect()
}

#[tokio::test]
async fn a_bot_makes_a_routine_that_runs_on_schedule_and_a_run_with_nothing_new_stays_quiet() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = quiet_bot(&connection, &mut list).await;

    let from_tokyo = Request::Send {
        thread_id: Some(bot.chat_id.clone()),
        new_thread: None,
        text: "Check the deploys every morning at 9.".into(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: Some("Asia/Tokyo".into()),
        runs_with: None,
    };
    assert!(matches!(connection.request(&from_tokyo).await.unwrap(), Message::Sent { .. }));
    let made = bot_where(&mut list, |bot| routine_named(bot, "Check the deploys").is_some()).await;
    let daily = routine_named(&made, "Check the deploys").unwrap().clone();
    assert_eq!(
        (daily.trigger.clone(), daily.time_zone.as_str()),
        (Trigger::Daily { at: "09:00".into() }, "Asia/Tokyo"),
        "a bot made in Lisbon reads 9 where the client that asked is"
    );
    let tidy = routine_named(&made, "Tidy memory").unwrap();
    assert_eq!(tidy.time_zone, "Europe/Lisbon", "a routine made before stays where it was");
    let asked = bot_where(&mut list, |bot| !bot.running).await;

    let due = daily.next_run_at.expect("a routine that is on runs next");
    let mut alerts = connection.follow(&Request::WatchAlerts).await.unwrap();
    harness.hub.clock().set(due + 1.0);
    let ran = routine_ran(&mut list, &daily.id).await;
    let run = routine_named(&ran, "Check the deploys").unwrap();
    assert_eq!(run.last_run.map(|last| (last.at, last.outcome)), Some((due + 1.0, RunOutcome::Done)));
    assert!(run.next_run_at > Some(due + 86_000.0), "it runs again tomorrow");
    assert_eq!(ran.latest.unwrap().text, "Check the deploys: all 3 deploys went out fine.");
    assert!(ran.turn_ended_at > asked.turn_ended_at);
    // The reply to the message that made the routine may alert only after this follows the alerts.
    let alert = loop {
        let Message::Alert { alert } = next(&mut alerts).await else { panic!("expected an alert") };
        if alert.kind != AlertKind::Replied {
            break alert;
        }
    };
    assert_eq!(
        (alert.bot_id.as_deref(), alert.kind),
        (Some(bot.id.as_str()), AlertKind::Routine),
        "a run with news alerts"
    );

    let quiet = create_routine(
        &connection,
        &bot.id,
        "Look around",
        "Look around; there is nothing to report.",
        MissedRuns::RunOnce,
    )
    .await;
    assert_eq!(connection.request(&Request::SleepBot { bot_id: bot.id.clone() }).await.unwrap(), Message::Ok);
    let asleep = bot_where(&mut list, |bot| bot.asleep_at.is_some()).await;
    harness.hub.clock().set(quiet.next_run_at.unwrap() + 1.0);
    let after = routine_ran(&mut list, &quiet.id).await;
    let looked = routine_named(&after, "Look around").unwrap();
    assert_eq!(looked.last_run.map(|last| last.outcome), Some(RunOutcome::NothingNew));
    assert!(after.asleep_at.is_some(), "a quiet run doesn't wake the bot");
    assert_eq!((after.turn_ended_at, after.position), (asleep.turn_ended_at, asleep.position), "nor bumps it");
    assert_eq!(after.latest, asleep.latest, "what it said quietly isn't its latest");
    let alerted = tokio::time::timeout(Duration::from_secs(7), alerts.next()).await;
    assert!(alerted.is_err(), "a quiet run never alerts");

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert_eq!(runs_of(&transcript, &daily.id).len(), 1);
    assert_eq!(
        runs_of(&transcript, &quiet.id).iter().map(|(_, outcome)| *outcome).collect::<Vec<_>>(),
        [Some(RunOutcome::NothingNew)]
    );
    let tools: Vec<&str> = transcript.tools().into_iter().map(|(name, _)| name).collect();
    assert!(tools.contains(&"mcp__motile__create_routine") && tools.contains(&"mcp__motile__nothing_new"), "{tools:?}");
    let listed = connection.request(&Request::ListRoutines { bot_id: bot.id.clone() }).await.unwrap();
    let Message::Routines { routines } = listed else { panic!("expected the routines") };
    assert_eq!(
        routines.iter().map(|routine| routine.name.as_str()).collect::<Vec<_>>(),
        ["Tidy memory", "Check the deploys", "Look around"]
    );
}

#[tokio::test]
async fn a_routine_waits_for_the_turn_that_runs_and_runs_a_missed_run_only_once() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = quiet_bot(&connection, &mut list).await;
    let hourly = create_routine(&connection, &bot.id, "Report", "Report on the deploys.", MissedRuns::RunOnce).await;

    send(&connection, Some(bot.chat_id.clone()), None, "Work for a while.").await;
    bot_where(&mut list, |bot| bot.running).await;
    harness.hub.clock().set(hourly.next_run_at.unwrap() + 1.0);
    let worked = bot_where(&mut list, |bot| !bot.running).await;
    assert_eq!(worked.latest.unwrap().text, "Done working.", "the user's turn ends before the routine runs");
    routine_ran(&mut list, &hourly.id).await;

    let skips = create_routine(&connection, &bot.id, "Skipper", "Report on the deploys too.", MissedRuns::Skip).await;
    let later = harness.hub.clock().now() + 3.0 * 86_400.0;
    harness.hub.clock().set(later);
    let caught_up = routine_ran(&mut list, &hourly.id).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let skipped = routine_named(&caught_up, "Skipper").unwrap();
    assert_eq!((skipped.last_run, skipped.next_run_at), (None, Some(later + 3600.0)), "a missed run it skips");

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert_eq!(runs_of(&transcript, &hourly.id).len(), 2, "one run on time and one catch-up, however many it missed");
    assert!(runs_of(&transcript, &skips.id).is_empty());
    let reply = transcript
        .items
        .iter()
        .find(|item| matches!(&item.kind, ItemKind::Assistant { text } if text == "Done working."));
    assert!(reply.unwrap().seq < runs_of(&transcript, &hourly.id)[0].0, "the run came after the user's turn");
}

#[tokio::test]
async fn three_failed_runs_in_a_row_pause_a_routine_and_the_bot_says_so() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = quiet_bot(&connection, &mut list).await;
    let failing =
        create_routine(&connection, &bot.id, "Deploys", "Check the deploys, which fail.", MissedRuns::RunOnce).await;
    let run_now = Request::RunRoutine { bot_id: bot.id.clone(), routine_id: failing.id.clone() };
    let mut ran = bot.clone();
    for failures in 1..=3 {
        assert_eq!(connection.request(&run_now).await.unwrap(), Message::Ok);
        ran = routine_ran(&mut list, &failing.id).await;
        let routine = routine_named(&ran, "Deploys").unwrap();
        assert_eq!((routine.failures, routine.last_run.map(|last| last.outcome)), (failures, Some(RunOutcome::Failed)));
    }
    let paused = routine_named(&ran, "Deploys").unwrap();
    assert_eq!((paused.enabled, paused.next_run_at), (false, None));
    let said = ran.latest.as_ref().map(|latest| latest.text.as_str()).unwrap_or_default();
    assert!(said.starts_with("I paused the routine \"Deploys\""), "{said}");

    let on = Request::EnableRoutine { bot_id: bot.id.clone(), routine_id: failing.id.clone(), enabled: true };
    assert_eq!(connection.request(&on).await.unwrap(), Message::Ok);
    let again = bot_where(&mut list, |bot| routine_named(bot, "Deploys").is_some_and(|routine| routine.enabled)).await;
    assert_eq!(routine_named(&again, "Deploys").unwrap().failures, 0, "switched back on, it starts afresh");
}

#[tokio::test]
async fn a_watch_runs_the_bot_once_what_its_check_returned_as_it_was_made_changes() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = quiet_bot(&connection, &mut list).await;
    let state = PathBuf::from(&bot.home).join("state.txt");
    std::fs::write(&state, "green\n").unwrap();
    let check = WatchCheck::Command("cat state.txt".into());
    let routine = NewRoutine {
        id: None,
        name: "Watch the state".into(),
        prompt: "Say what changed.".into(),
        trigger: Trigger::Watch { check, every_minutes: 5 },
        time_zone: None,
        missed: MissedRuns::RunOnce,
    };
    let Message::RoutineCreated { routine } =
        connection.request(&Request::CreateRoutine { bot_id: bot.id.clone(), routine }).await.unwrap()
    else {
        panic!("expected the routine")
    };
    assert!(routine.checked.is_some_and(|checked| !checked.failed), "its check runs as it is made");
    std::fs::write(&state, "red\n").unwrap();
    harness.hub.clock().set(routine.next_run_at.unwrap() + 1.0);
    let ran = routine_ran(&mut list, &routine.id).await;
    assert_eq!(ran.latest.as_ref().unwrap().text, "Watch the state: all 3 deploys went out fine.");

    let at = routine_named(&ran, "Watch the state").unwrap().next_run_at.unwrap();
    harness.hub.clock().set(at + 1.0);
    let checked = bot_where(&mut list, |bot| {
        routine_named(bot, "Watch the state").is_some_and(|routine| routine.checked.is_some_and(|c| c.at > at))
    })
    .await;
    let watch = routine_named(&checked, "Watch the state").unwrap();
    assert_eq!(watch.next_run_at, Some(at + 301.0), "the clients hear when it checks next");

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert_eq!(runs_of(&transcript, &routine.id).len(), 1, "a check that returns the same stays quiet");
}

fn page_named<'a>(bot: &'a Bot, slug: &str) -> Option<&'a motile_protocol::wire::Page> {
    bot.pages.iter().find(|page| page.slug == slug)
}

async fn page_program(connection: &Connection, bot_id: &str, slug: &str) -> (String, serde_json::Value) {
    let request = Request::GetPage { bot_id: bot_id.to_string(), slug: slug.to_string() };
    match connection.request(&request).await.unwrap() {
        Message::PageProgram { program, state, .. } => (program, state),
        other => panic!("expected the page's program, got {other:?}"),
    }
}

#[tokio::test]
async fn a_bot_saves_pages_whose_programs_a_client_runs_apart_from_the_chat() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let bot = quiet_bot(&connection, &mut list).await;

    send(&connection, Some(bot.chat_id.clone()), None, "Make a page.").await;
    let made = bot_where(&mut list, |bot| page_named(bot, "ci-health").is_some()).await;
    let page = page_named(&made, "ci-health").unwrap().clone();
    assert_eq!((page.title.as_str(), page.version, page.updated_by.as_deref()), ("CI health", 1, None));
    assert_eq!(page.description, "Builds and tests of the last week");
    bot_where(&mut list, |bot| !bot.running).await;
    let (program, state) = page_program(&connection, &bot.id, "ci-health").await;
    assert!(program.contains("Chart(\"bar\"") && program.contains("Table("), "{program}");
    assert_eq!(std::fs::read_to_string(Path::new(&bot.home).join("pages/ci-health.oui")).unwrap(), program);
    assert!(state.is_null());

    let kept = json!({ "tab": 1 });
    let set = Request::SetPageUi { bot_id: bot.id.clone(), slug: "ci-health".into(), state: kept.clone() };
    assert_eq!(connection.request(&set).await.unwrap(), Message::Ok);
    assert_eq!(
        page_program(&connection, &bot.id, "ci-health").await.1,
        kept,
        "the page keeps the state it was left in"
    );

    let read = Request::UiTool {
        thread_id: bot.chat_id.clone(),
        tool: "read_file".into(),
        args: json!({ "path": "pages/ci-health.oui" }),
        confirmed: false,
    };
    let Message::UiToolResult { result } = connection.request(&read).await.unwrap() else {
        panic!("a page's tools run on its bot's chat")
    };
    assert_eq!(result["text"], program.as_str());

    send(&connection, Some(bot.chat_id.clone()), None, "Make a broken page.").await;
    let fixed = bot_where(&mut list, |bot| page_named(bot, "deploys").is_some()).await;
    assert_eq!(page_named(&fixed, "deploys").unwrap().version, 1, "the program Motile can't draw wasn't saved");
    let rested = bot_where(&mut list, |bot| !bot.running).await;
    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    let saves: Vec<ToolStatus> = transcript
        .tools()
        .into_iter()
        .filter(|(name, _)| *name == "mcp__motile__save_page")
        .map(|(_, status)| status)
        .collect();
    assert_eq!(saves, [ToolStatus::Succeeded, ToolStatus::Failed, ToolStatus::Succeeded]);
    let refused = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.status == ToolStatus::Failed => call.output.clone(),
        _ => None,
    });
    assert!(refused.unwrap_or_default().contains("Sparkline"), "the bot is told what to fix");
    assert_eq!(rested.pages.iter().map(|page| page.slug.as_str()).collect::<Vec<_>>(), ["deploys", "ci-health"]);

    let routine =
        create_routine(&connection, &bot.id, "Nightly CI sweep", "Update the CI health page.", MissedRuns::RunOnce)
            .await;
    harness.hub.clock().set(routine.next_run_at.unwrap() + 1.0);
    let swept = routine_ran(&mut list, &routine.id).await;
    let updated = page_named(&swept, "ci-health").unwrap();
    assert_eq!((updated.version, updated.updated_by.as_deref()), (2, Some("Nightly CI sweep")));
    assert_eq!(updated.id, page.id);
    assert!(page_program(&connection, &bot.id, "ci-health").await.0.contains("passed: 52"));

    for (asked, slug) in [("Make a diagram page.", "pipeline"), ("Make a heatmap page.", "activity")] {
        send(&connection, Some(bot.chat_id.clone()), None, asked).await;
        bot_where(&mut list, |bot| page_named(bot, slug).is_some()).await;
        bot_where(&mut list, |bot| !bot.running).await;
    }

    send(&connection, Some(bot.chat_id.clone()), None, "Delete the page.").await;
    let deleted = bot_where(&mut list, |bot| page_named(bot, "deploys").is_none()).await;
    assert!(page_named(&deleted, "ci-health").is_some(), "only the page it was told of goes");
    assert!(!Path::new(&bot.home).join("pages/deploys.oui").exists());
    let gone = Request::GetPage { bot_id: bot.id.clone(), slug: "deploys".into() };
    assert!(matches!(connection.request(&gone).await.unwrap(), Message::Error { .. }));
}

/// Each bot as the list last said, once `wanted` holds of them, with whether each ever held the
/// server's screen.
async fn bots_until(
    list: &mut Follow,
    bots: &mut HashMap<String, (Bot, bool)>,
    wanted: impl Fn(&HashMap<String, (Bot, bool)>) -> bool,
) {
    while !wanted(bots) {
        if let Message::BotUpsert { bot } = next(list).await {
            let held = bots.get(&bot.id).is_some_and(|(_, held)| *held) || bot.holds_screen;
            bots.insert(bot.id.clone(), (bot, held));
        }
    }
}

fn said(bots: &HashMap<String, (Bot, bool)>, bot_id: &str) -> String {
    let latest = bots.get(bot_id).and_then(|(bot, _)| bot.latest.as_ref());
    latest.map(|latest| latest.text.clone()).unwrap_or_default()
}

fn rests_saying(bots: &HashMap<String, (Bot, bool)>, bot_id: &str, start: &str) -> bool {
    bots.get(bot_id).is_some_and(|(bot, _)| !bot.running) && said(bots, bot_id).starts_with(start)
}

/// Two bots, greeted, on a server whose computer use runs, followed on `list`.
async fn bots_with_computer_use(
    harness: &Harness,
    connection: &Connection,
    list: &mut Follow,
) -> (Bot, Bot, HashMap<String, (Bot, bool)>) {
    computer_use_until(list, |computer_use| computer_use.state == ComputerUseState::Off).await;
    assert_eq!(connection.request(&Request::SetComputerUse { enabled: true }).await.unwrap(), Message::Ok);
    computer_use_until(list, |computer_use| matches!(computer_use.state, ComputerUseState::Ready { .. })).await;
    let atlas = create_bot(connection, "Atlas").await;
    let scout = create_bot(connection, "Scout").await;
    let mut bots = HashMap::new();
    bots_until(list, &mut bots, |bots| rests_saying(bots, &atlas.id, "Hi") && rests_saying(bots, &scout.id, "Hi"))
        .await;
    let config = harness.recorded_turns().pop().unwrap();
    assert!(config.contains("/bot/cua-driver"), "a bot's agent reaches the driver through the server: {config}");
    (atlas, scout, bots)
}

#[tokio::test]
async fn bots_share_the_servers_screen_one_at_a_time() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    harness.hub.bot_screens().set_own(false);
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let (atlas, scout, mut bots) = bots_with_computer_use(&harness, &connection, &mut list).await;
    assert!(!bots[&atlas.id].0.own_screen);

    send(&connection, Some(atlas.chat_id.clone()), None, "Use the screen for a while.").await;
    bots_until(&mut list, &mut bots, |bots| bots[&atlas.id].0.holds_screen).await;
    send(&connection, Some(scout.chat_id.clone()), None, "Use the screen.").await;
    let done = |bots: &HashMap<String, (Bot, bool)>| {
        rests_saying(bots, &atlas.id, "The screen said") && rests_saying(bots, &scout.id, "The screen said")
    };
    bots_until(&mut list, &mut bots, done).await;
    let (atlas_ended, scout_ended) = (bots[&atlas.id].0.turn_ended_at, bots[&scout.id].0.turn_ended_at);
    assert!(scout_ended > atlas_ended, "Scout waited for the screen until Atlas's turn ended");
    assert!(bots[&scout.id].1, "then Scout held it");
    assert!(said(&bots, &scout.id).starts_with("The screen said: click on motile-cua-"), "{}", said(&bots, &scout.id));
    assert_eq!(said(&bots, &atlas.id), said(&bots, &scout.id), "both reached the server's one driver");
    bots_until(&mut list, &mut bots, |bots| bots.values().all(|(bot, _)| !bot.holds_screen)).await;
    assert_eq!(harness.hub.bot_screens().holder(), None, "the screen goes back once the turn ends");

    let transcript = finished_transcript(&connection, &scout.chat_id).await;
    let tools: Vec<&str> = transcript.tools().into_iter().map(|(name, _)| name).collect();
    assert!(tools.contains(&"mcp__cua-driver__click"), "{tools:?}");
}

#[tokio::test]
async fn each_bot_has_a_screen_of_its_own_with_a_driver_of_its_own() {
    use motile_protocol::screen::{Packet, ScreenInput, ScreenUpdate, read_packet};
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    harness.hub.bot_screens().set_own(true);
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let (atlas, scout, mut bots) = bots_with_computer_use(&harness, &connection, &mut list).await;
    assert!(bots[&atlas.id].0.own_screen && bots[&scout.id].0.own_screen);

    send(&connection, Some(atlas.chat_id.clone()), None, "Use the screen for a while.").await;
    send(&connection, Some(scout.chat_id.clone()), None, "Use the screen.").await;
    let done = |bots: &HashMap<String, (Bot, bool)>| {
        rests_saying(bots, &atlas.id, "The screen said") && rests_saying(bots, &scout.id, "The screen said")
    };
    bots_until(&mut list, &mut bots, done).await;
    assert!(bots[&scout.id].0.turn_ended_at < bots[&atlas.id].0.turn_ended_at, "Scout didn't wait for Atlas");
    assert!(bots.values().all(|(_, held)| !held), "no bot holds the server's screen");
    assert_ne!(said(&bots, &atlas.id), said(&bots, &scout.id), "each reached a driver of its own");

    let watch = Request::WatchScreen { width: 640, height: 640, bot_id: Some(atlas.id.clone()) };
    let (mut send, mut recv) = connection.open(&watch).await.unwrap();
    let mut next_packet = async || {
        tokio::time::timeout(TIMEOUT, read_packet(&mut recv)).await.expect("the screen went quiet").unwrap().unwrap()
    };
    assert_eq!(next_packet().await, Packet::Update(ScreenUpdate::Picture { width: 640, height: 360, locked: false }));
    let pointer = ScreenInput::Pointer { x: 0.75, y: 0.25, buttons: 1 };
    write_frame(&mut send, &pointer).await.unwrap();
    let input = screen_folder().join("bots").join(&atlas.id).join("input.jsonl");
    for _ in 0..TIMEOUT.as_millis() / 50 {
        let written = std::fs::read_to_string(&input).unwrap_or_default();
        if written.lines().any(|line| serde_json::from_str::<ScreenInput>(line).unwrap() == pointer) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the pointer didn't reach Atlas's screen");
}

#[tokio::test]
async fn a_routine_run_that_waits_over_an_hour_for_an_approval_is_skipped_and_the_approval_stays() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let Request::CreateBot { mut bot } = new_bot("Juniper") else { unreachable!() };
    bot.access = AgentAccess::Supervised;
    let Message::BotCreated { bot } = connection.request(&Request::CreateBot { bot }).await.unwrap() else {
        panic!("expected the bot")
    };
    bot_rested_after(&mut list, None).await;
    let routine = create_routine(&connection, &bot.id, "Greeter", "Run greet.py.", MissedRuns::RunOnce).await;

    let started = routine.next_run_at.unwrap() + 1.0;
    harness.hub.clock().set(started);
    let waits = bot_where(&mut list, |bot| bot.needs_approval).await;
    assert_eq!(waits.running_routine.as_deref(), Some(routine.id.as_str()));
    harness.hub.clock().set(started + 3601.0);
    let skipped = bot_where(&mut list, |bot| {
        routine_named(bot, "Greeter")
            .is_some_and(|routine| routine.last_run.is_some_and(|last| last.outcome == RunOutcome::Skipped))
    })
    .await;
    assert!(skipped.needs_approval && skipped.running, "the approval stays, and the bot needs you");
    assert_eq!(skipped.running_routine, None);
    let greeter = routine_named(&skipped, "Greeter").unwrap();
    assert_eq!((greeter.failures, greeter.enabled), (0, true), "a skipped run is no failure");

    let off = Request::EnableRoutine { bot_id: bot.id.clone(), routine_id: routine.id.clone(), enabled: false };
    assert_eq!(connection.request(&off).await.unwrap(), Message::Ok, "so that the run due meanwhile doesn't follow");
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &bot.chat_id, 0).await;
    let approval = first_approval(&mut transcript, &mut follow).await;
    let allow = Request::Answer {
        thread_id: bot.chat_id.clone(),
        approval_id: approval.id,
        allow: true,
        answers: HashMap::new(),
    };
    assert_eq!(connection.request(&allow).await.unwrap(), Message::Ok);
    let ran = bot_where(&mut list, |bot| !bot.running && !bot.needs_approval).await;
    assert_eq!(ran.latest.unwrap().text, "Greeter: greet.py printed Hello, world!");
    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert_eq!(
        runs_of(&transcript, &routine.id).iter().map(|(_, outcome)| *outcome).collect::<Vec<_>>(),
        [Some(RunOutcome::Skipped)]
    );
}

async fn create_group(connection: &Connection, members: &[&Bot]) -> GroupChat {
    let members = members.iter().map(|bot| bot.id.clone()).collect();
    let group = NewGroup { id: None, title: None, members };
    match connection.request(&Request::CreateGroup { group }).await.unwrap() {
        Message::GroupCreated { group } => group,
        other => panic!("expected the group chat, got {other:?}"),
    }
}

/// The next change to a group chat on the list that `wanted` takes. Its chat is never listed as a
/// thread.
async fn group_where(list: &mut Follow, mut wanted: impl FnMut(&GroupChat) -> bool) -> GroupChat {
    loop {
        match next(list).await {
            Message::GroupUpsert { group } if wanted(&group) => return group,
            Message::ThreadUpsert { thread } if thread.project_id.starts_with("group:") => {
                panic!("a group chat was listed as a thread")
            }
            _ => {}
        }
    }
}

async fn group_rested_after(list: &mut Follow, after: Option<f64>) -> GroupChat {
    group_where(list, |group| !group.running && group.turn_ended_at > after).await
}

/// What the group chat shows: the user's messages and each member's replies by its name, without
/// the turns of members that had nothing to add.
fn group_said(transcript: &Transcript) -> Vec<String> {
    let mut quiet = false;
    let mut said = Vec::new();
    for item in transcript.items.iter().filter(|item| item.parent.is_none()) {
        match (&item.kind, &item.actor) {
            (ItemKind::User { text, .. }, _) => {
                quiet = false;
                said.push(format!("user: {text}"));
            }
            (ItemKind::MemberTurn { quiet: was_quiet, .. }, _) => quiet = *was_quiet,
            (ItemKind::Assistant { text }, Actor::Bot { name, .. }) if !quiet => said.push(format!("{name}: {text}")),
            _ => {}
        }
    }
    said
}

#[tokio::test]
async fn a_group_chats_members_answer_in_turn_hand_over_and_keep_quiet_with_nothing_to_add() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    let mut greeted = HashMap::new();
    bots_until(&mut list, &mut greeted, |bots| {
        rests_saying(bots, &scout.id, "Hi") && rests_saying(bots, &ledger.id, "Hi")
    })
    .await;

    let group = create_group(&connection, &[&scout, &ledger]).await;
    assert_eq!(
        (group.title.as_str(), group.members.clone(), group.closed),
        ("Scout & Ledger", vec![scout.id.clone(), ledger.id.clone()], false)
    );
    let too_few = NewGroup { id: None, title: None, members: vec![scout.id.clone()] };
    let refused = connection.request(&Request::CreateGroup { group: too_few }).await.unwrap();
    assert!(matches!(refused, Message::Error { .. }), "a group chat needs two bots");

    send(&connection, Some(group.chat_id.clone()), None, "How are things?").await;
    let answered = group_rested_after(&mut list, None).await;
    assert_eq!(answered.latest.as_ref().map(|latest| latest.name.as_str()), Some("Ledger"));
    assert_eq!(
        group_said(&finished_transcript(&connection, &group.chat_id).await),
        [
            "user: How are things?",
            "Scout: Scout here: all good on my side.",
            "Ledger: Ledger here: all good on my side.",
        ]
    );

    send(&connection, Some(group.chat_id.clone()), None, "@ledger what is due?").await;
    let mentioned = group_rested_after(&mut list, answered.turn_ended_at).await;
    send(&connection, Some(group.chat_id.clone()), None, "@Scout look and hand over").await;
    let handed = group_rested_after(&mut list, mentioned.turn_ended_at).await;
    send(&connection, Some(group.chat_id.clone()), None, "This one is for only Scout.").await;
    let quiet = group_rested_after(&mut list, handed.turn_ended_at).await;
    assert_eq!(
        quiet.latest.as_ref().map(|latest| latest.name.as_str()),
        Some("Scout"),
        "nothing to add leaves nothing"
    );
    assert_eq!(
        group_said(&finished_transcript(&connection, &group.chat_id).await)[3..],
        [
            "user: @ledger what is due?",
            "Ledger: Ledger here: all good on my side.",
            "user: @Scout look and hand over",
            "Scout: Scout here: I looked. Over to you, @Ledger.",
            "Ledger: Ledger here: Scout handed over to me, and I agree.",
            "user: This one is for only Scout.",
            "Scout: Scout here: all good on my side.",
        ]
    );
    let turns = harness.recorded_turns();
    let ledgers = turns.iter().filter(|turn| turn.contains("You are Ledger in the group chat")).count();
    assert_eq!(ledgers, 4, "each member's agent is told of the group chat");

    let mut fresh = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { threads, groups, .. } = next(&mut fresh).await else {
        panic!("the list starts with a welcome")
    };
    assert!(threads.is_empty(), "a group chat is never listed as a thread");
    assert_eq!(groups.iter().map(|group| group.id.as_str()).collect::<Vec<_>>(), [group.id.as_str()]);
    let caller = motile_server::hub::Caller::local(scout.chat_id.clone());
    let listed = harness.hub.run_tool(&caller, "list_threads", json!({})).await;
    assert_eq!(listed.unwrap()["total"], 0);
    let start = json!({"prompt": "Check the deploys.", "project": "No project"});
    let in_group = motile_server::hub::Caller::local(group.chat_id.clone());
    let refused = format!("{:#}", harness.hub.run_tool(&in_group, "start_agent", start).await.unwrap_err());
    assert!(refused.contains("create_thread"), "a group chat's member starts threads, not agents: {refused}");
    let deleted = connection.request(&Request::Delete { thread_id: group.chat_id.clone() }).await.unwrap();
    assert!(matches!(deleted, Message::Error { .. }), "a group chat goes only with its group");

    assert_eq!(connection.request(&Request::DeleteBot { bot_id: ledger.id.clone() }).await.unwrap(), Message::Ok);
    let left = group_where(&mut list, |group| group.closed).await;
    assert_eq!(left.members, std::slice::from_ref(&scout.id));
    let request = Request::Send {
        thread_id: Some(group.chat_id.clone()),
        new_thread: None,
        text: "Anyone?".into(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let refused = connection.request(&request).await.unwrap();
    assert!(matches!(refused, Message::Error { .. }), "a group chat of one bot takes no messages");
    assert_eq!(finished_transcript(&connection, &group.chat_id).await.user_texts().len(), 4, "it stays readable");

    assert_eq!(connection.request(&Request::DeleteGroup { group_id: group.id.clone() }).await.unwrap(), Message::Ok);
    loop {
        match next(&mut list).await {
            Message::GroupDeleted { group_id } => break assert_eq!(group_id, group.id),
            Message::BotDeleted { bot_id } => assert_ne!(bot_id, scout.id, "deleting a group chat keeps its bots"),
            _ => {}
        }
    }
    let Message::Welcome { bots, .. } = next(&mut connection.follow(&Request::Subscribe).await.unwrap()).await else {
        panic!("the list starts with a welcome")
    };
    assert_eq!(bots.iter().map(|bot| bot.id.as_str()).collect::<Vec<_>>(), [scout.id.as_str()]);
}

#[tokio::test]
async fn a_bot_runs_its_own_skills_and_a_group_chat_sends_a_skill_to_the_members_that_have_it() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    let mut greeted = HashMap::new();
    bots_until(&mut list, &mut greeted, |bots| {
        rests_saying(bots, &scout.id, "Hi") && rests_saying(bots, &ledger.id, "Hi")
    })
    .await;
    let add_skill = |bot: &Bot, name: &str| {
        let folder = Path::new(&bot.home).join(".claude/skills").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\ndescription: Do {name}\n---\n")).unwrap();
    };
    add_skill(&scout, "deploy-check");
    add_skill(&ledger, "close-books");

    let request = Request::Skills { project_id: bot_project_id(&scout.id), account: None };
    let Message::Skills { accounts } = connection.request(&request).await.unwrap() else { panic!("skills answer") };
    assert_eq!(accounts.len(), 1, "only the bot's account lists its skills");
    let listed: Vec<(&str, SkillSource)> =
        accounts[0].skills.iter().map(|skill| (skill.name.as_str(), skill.source)).collect();
    assert!(listed.contains(&("deploy-check", SkillSource::Project)), "its home's: {listed:?}");
    assert!(listed.contains(&("review", SkillSource::Personal)), "its account's: {listed:?}");
    assert!(!listed.iter().any(|(name, _)| *name == "close-books"), "not another bot's");

    send(&connection, Some(scout.chat_id.clone()), None, "$deploy-check the release").await;
    let chat = finished_transcript(&connection, &scout.chat_id).await;
    assert_eq!(chat.texts().last().unwrap(), &"I followed the `deploy-check` skill for: the release.");

    let group = create_group(&connection, &[&scout, &ledger]).await;
    let request = Request::Send {
        thread_id: Some(group.chat_id.clone()),
        new_thread: None,
        text: "$deploy-check then $close-books".into(),
        attachments: Vec::new(),
        now: false,
        context: None,
        message_id: None,
        side_chats: Vec::new(),
        time_zone: None,
        runs_with: None,
    };
    let Message::Error { message, .. } = connection.request(&request).await.unwrap() else {
        panic!("no bot has both skills")
    };
    assert_eq!(message, "No bot here has both $deploy-check and $close-books. @mention who should answer.");

    send(&connection, Some(group.chat_id.clone()), None, "$close-books for March").await;
    let closed = group_rested_after(&mut list, None).await;
    send(&connection, Some(group.chat_id.clone()), None, "@Scout $review and $close-books").await;
    group_rested_after(&mut list, closed.turn_ended_at).await;
    assert_eq!(
        group_said(&finished_transcript(&connection, &group.chat_id).await),
        [
            "user: $close-books for March",
            "Ledger: I followed the `close-books` skill for: for March.",
            "user: @Scout $review and $close-books",
            "Scout: I followed the `review` skill for: and $close-books.",
        ],
        "a skill goes to the members that have it, and a mention to those it names, each running only its own"
    );
}

#[tokio::test]
async fn a_group_chats_member_whose_agent_fails_or_cant_start_leaves_the_round_to_the_next() {
    let harness = Harness::start(fixture(Agent::Claude), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    let mut greeted = HashMap::new();
    bots_until(&mut list, &mut greeted, |bots| {
        rests_saying(bots, &scout.id, "Hi") && rests_saying(bots, &ledger.id, "Hi")
    })
    .await;
    let group = create_group(&connection, &[&scout, &ledger]).await;

    send(&connection, Some(group.chat_id.clone()), None, "Scout, crash before taking this").await;
    let answered = group_rested_after(&mut list, None).await;
    assert_eq!(answered.latest.as_ref().map(|latest| latest.name.as_str()), Some("Ledger"));
    let transcript = finished_transcript(&connection, &group.chat_id).await;
    assert_eq!(transcript.errors().len(), 1, "Scout's agent exited before it took its turn");
    assert_eq!(
        group_said(&transcript),
        ["user: Scout, crash before taking this", "Ledger: Ledger here: all good on my side."]
    );

    // Windows deletes no folder a process works in; elsewhere the agent goes on without it.
    if cfg!(windows) {
        harness.hub.let_go_of_folder(&scout.chat_id).await;
    }
    motile_server::platform::remove_tree(Path::new(&scout.home)).await.unwrap();
    send(&connection, Some(group.chat_id.clone()), None, "Still there?").await;
    let after = group_rested_after(&mut list, answered.turn_ended_at).await;
    assert_eq!(after.latest.as_ref().map(|latest| latest.name.as_str()), Some("Ledger"));
    let transcript = finished_transcript(&connection, &group.chat_id).await;
    assert_eq!(transcript.errors().len(), 2, "Scout's agent couldn't start in a folder that is gone");
    assert_eq!(group_said(&transcript)[2..], ["user: Still there?", "Ledger: Ledger here: all good on my side."]);
}

/// The bots and the group chats as a client that comes back is told them.
async fn listed_chats(connection: &Connection) -> (Vec<Bot>, Vec<GroupChat>) {
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { bots, groups, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    (bots, groups)
}

#[tokio::test]
async fn a_restart_ends_the_turn_of_a_group_chat_and_of_a_bot_and_both_answer_the_next_message() {
    let mut harness = Harness::start_with(fixture(Agent::Claude), "0", &[("FAKE_AGENT_CHILD_STEP", "20")]).await;
    let connection = harness.connect().await;
    let stays = Request::SetContinueSettings { after_limits: None, after_restarts: Some(false) };
    assert_eq!(connection.request(&stays).await.unwrap(), Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let scout = create_bot(&connection, "Scout").await;
    let ledger = create_bot(&connection, "Ledger").await;
    let mut greeted = HashMap::new();
    bots_until(&mut list, &mut greeted, |bots| {
        rests_saying(bots, &scout.id, "Hi") && rests_saying(bots, &ledger.id, "Hi")
    })
    .await;
    let group = create_group(&connection, &[&scout, &ledger]).await;
    send(&connection, Some(group.chat_id.clone()), None, "@Scout hand over slowly").await;
    group_where(&mut list, |group| group.speaking.as_deref() == Some(ledger.id.as_str())).await;
    send(&connection, Some(scout.chat_id.clone()), None, "Look into it slowly").await;
    bot_where(&mut list, |bot| bot.id == scout.id && bot.running).await;

    harness.restart().await;
    let connection = harness.connect().await;
    let (bots, groups) = listed_chats(&connection).await;
    let cut_off = &groups[0];
    assert!(!cut_off.running, "no member answers any more");
    assert_eq!((cut_off.speaking.as_deref(), cut_off.interruption), (None, Some(Interruption::Restart)));
    let bot = bots.iter().find(|bot| bot.id == scout.id).unwrap();
    assert!(!bot.running, "nor does the bot");
    assert_eq!(bot.interruption, Some(Interruption::Restart));
    for chat_id in [&group.chat_id, &scout.chat_id] {
        let transcript = finished_transcript(&connection, chat_id).await;
        assert_eq!(transcript.errors(), ["Your server restarted before the agent finished."]);
        assert!(transcript.turn_ends().last().unwrap().is_error, "the turn it cut off ended");
    }

    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    send(&connection, Some(group.chat_id.clone()), None, "Still there?").await;
    let answered = group_rested_after(&mut list, cut_off.turn_ended_at).await;
    assert_eq!(answered.interruption, None);
    assert_eq!(
        group_said(&finished_transcript(&connection, &group.chat_id).await)[2..],
        ["user: Still there?", "Scout: Scout here: all good on my side.", "Ledger: Ledger here: all good on my side.",]
    );
    let transcript = turn(&connection, &scout.chat_id, "Still there?").await;
    assert_eq!(transcript.texts().last(), Some(&"Got it. Still there?"));
}

/// A thread of OpenCode's that runs `first` without asking.
async fn opencode_thread(harness: &Harness, connection: &Connection, first: &str) -> String {
    let new_thread = full_access(harness, connection, Agent::OpenCode).await;
    send(connection, None, new_thread, first).await
}

/// Follows the thread until it has said something that starts with `start`.
async fn until_said(connection: &Connection, thread_id: &str, start: &str) -> Transcript {
    let mut transcript = Transcript::default();
    let mut follow = open(connection, thread_id, 0).await;
    while transcript.running || !transcript.texts().iter().any(|text| text.starts_with(start)) {
        transcript.apply(next(&mut follow).await);
    }
    transcript
}

/// Follows the thread until it runs the shell command.
async fn runs_command(connection: &Connection, thread_id: &str, command: &str) -> Transcript {
    let mut transcript = Transcript::default();
    let mut follow = open(connection, thread_id, 0).await;
    let runs = |item: &Item| matches!(&item.kind, ItemKind::Tool { call } if call.input.contains(command));
    while !transcript.items.iter().any(runs) {
        transcript.apply(next(&mut follow).await);
    }
    transcript
}

#[tokio::test]
async fn an_opencode_turn_runs_on_its_server_and_the_next_goes_on_after_a_restart() {
    let mut harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let listed: Vec<_> = server.models.iter().filter(|model| model.agent == Agent::OpenCode).collect();
    let ids: Vec<&str> = listed.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["opencode/big-pickle", "opencode/tiny-pickle-mini"]);
    assert_eq!((listed[1].provider.as_deref(), listed[1].efforts.join(" ")), (Some("OpenCode"), "low high".into()));

    let new_thread = harness.new_thread(&connection, Agent::OpenCode).await.unwrap();
    let new_thread = NewThread {
        model: Some("opencode/tiny-pickle-mini".into()),
        effort: Some("high".into()),
        access: AgentAccess::Full,
        ..new_thread
    };
    let thread_id = send(&connection, None, Some(new_thread), "Look around").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts(), ["OpenCode here. You said: Look around"]);
    assert_eq!(transcript.tools(), [("Bash", ToolStatus::Succeeded)]);
    let thinking = transcript.items.iter().position(|item| matches!(item.kind, ItemKind::Thinking { .. }));
    let tool = transcript.items.iter().position(|item| matches!(item.kind, ItemKind::Tool { .. }));
    assert!(thinking.is_some() && thinking < tool, "it thought before it called the tool");
    assert_eq!(transcript.turn_ends()[0].cost_usd, Some(0.025), "each of its steps says what it cost");
    let context = opened_context(&connection, &thread_id).await.unwrap();
    assert_eq!(context.window, Some(200_000), "its model is listed only once OpenCode has read the folder's settings");
    let instructions = harness.recorded_requests("instructions");
    let instructions = instructions[0].as_str().unwrap();
    assert!(instructions.starts_with("You run in Motile through the OpenCode harness"), "{instructions}");

    harness.restart().await;
    let connection = harness.connect().await;
    let supervised = ThreadChange {
        access: Some(AgentAccess::Supervised),
        model: Some("opencode/big-pickle".into()),
        effort: Some(String::new()),
        ..Default::default()
    };
    assert_eq!(update(&connection, &thread_id, supervised).await, Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "Run greet.py").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let edit = first_approval(&mut transcript, &mut follow).await;
    assert_eq!(edit.tool_name, "Edit");
    let answer = async |approval_id: String, allow| {
        let request = Request::Answer { thread_id: thread_id.clone(), approval_id, allow, answers: HashMap::new() };
        assert_eq!(connection.request(&request).await.unwrap(), Message::Ok);
    };
    answer(edit.id.clone(), true).await;
    while transcript.approvals.first().is_none_or(|approval| approval.id == edit.id) {
        transcript.apply(next(&mut follow).await);
    }
    let bash = transcript.approvals[0].clone();
    assert_eq!((bash.tool_name.as_str(), bash.input.as_str()), ("Bash", r#"{"command":"python3 greet.py"}"#));
    answer(bash.id, false).await;
    transcript.follow_until_idle(&mut follow).await;

    assert_eq!(transcript.texts().last(), Some(&"I didn't run greet.py."), "its turn went on without the command");
    assert_eq!(transcript.tools()[1..], [("Edit", ToolStatus::Succeeded), ("Bash", ToolStatus::Failed)]);
    assert!(transcript.errors().is_empty());
    let sessions = harness.recorded_requests("session").into_iter();
    let threads = sessions.filter(|session| session["permissions"][0]["effect"] == "allow").count();
    assert_eq!(threads, 1, "the second turn is of the first one's session");
    let switched = harness.recorded_requests("model");
    assert_eq!(switched, [json!({"providerID": "opencode", "id": "big-pickle"})]);
}

#[tokio::test]
async fn the_skills_of_a_project_opencode_has_not_opened_yet_are_all_listed() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let project_id = harness.new_thread(&connection, Agent::OpenCode).await.unwrap().project_id;
    let skill = Path::new(&harness.folder("project")).join(".opencode/skills/ship-it");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: ship-it\ndescription: Ship it\n---\n").unwrap();
    let answer = connection.request(&Request::Skills { project_id, account: None }).await.unwrap();
    let Message::Skills { accounts } = answer else { panic!("skills answer") };
    let listed = accounts.iter().find(|listed| listed.account == "opencode").unwrap();
    let names: Vec<&str> = listed.skills.iter().map(|skill| skill.name.as_str()).collect();
    assert_eq!(names, ["opencode", "ship-it", "compact"]);
}

#[tokio::test]
async fn an_opencode_thread_gets_the_screens_tools_once_it_asks_and_keeps_them() {
    let mut harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Use the calculator").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.texts(), ["I can't use the screen. There is no tool use_screen."], "computer use is off");

    turn_computer_use_on(&connection).await;
    let transcript = turn(&connection, &thread_id, "Use the calculator").await;
    let said = transcript.texts()[1];
    assert!(said.starts_with("I asked for the screen. It said: click on "), "{said}");
    let done = |name| (name, ToolStatus::Succeeded);
    let (asked, clicked) = (done("mcp__motile__use_screen"), done("mcp__cua-driver__click"));
    assert_eq!(transcript.tools()[1..], [asked, clicked]);
    let instructions = harness.recorded_requests("instructions").pop().unwrap();
    assert!(instructions.as_str().unwrap().contains("call the motile tool use_screen before your first of them"));

    harness.restart().await;
    let connection = harness.connect().await;
    computer_use_runs(&connection).await;
    let transcript = turn(&connection, &thread_id, "Use the calculator").await;
    let said = transcript.texts()[2];
    assert!(said.starts_with("I had the screen. It said: click on "), "{said}");
    assert_eq!(transcript.tools()[3..], [clicked]);

    let other = opencode_thread(&harness, &connection, "Use the calculator").await;
    let transcript = finished_transcript(&connection, &other).await;
    assert_eq!(transcript.tools(), [asked, clicked], "another thread in the folder asks for its own");
}

#[tokio::test]
async fn a_bot_on_opencode_asks_for_the_screen_it_reaches_through_the_server() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    harness.hub.bot_screens().set_own(false);
    let connection = harness.connect().await;
    turn_computer_use_on(&connection).await;
    let Request::CreateBot { mut bot } = new_bot("Atlas") else { unreachable!() };
    (bot.agent, bot.access) = (Agent::OpenCode, AgentAccess::Full);
    let Message::BotCreated { bot } = connection.request(&Request::CreateBot { bot }).await.unwrap() else {
        panic!("expected the bot")
    };
    finished_transcript(&connection, &bot.chat_id).await;
    let transcript = turn(&connection, &bot.chat_id, "Use the calculator").await;
    let said = transcript.texts().pop().unwrap();
    assert!(said.starts_with("I asked for the screen. It said: click on motile-cua-"), "{said}");
}

#[tokio::test]
async fn an_opencode_agent_in_the_background_wakes_the_thread_with_what_it_found() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Ask an agent to look over greet.py").await;

    let transcript = until_said(&connection, &thread_id, "The agent is done.").await;
    let own: Vec<&str> = transcript.items.iter().filter(|item| item.parent.is_none()).filter_map(text_of).collect();
    assert_eq!(
        own,
        ["I started an agent, and will say what it finds.", "The agent is done. It said: greet.py is fine as it is."]
    );
    let agent = opencode_agent(&transcript);
    assert_eq!((agent.status, agent.result.as_deref()), (ToolStatus::Succeeded, Some("greet.py is fine as it is.")));
    assert_eq!(agent.tool_uses, Some(1));
}

/// The subagent the thread's first agent call started.
fn opencode_agent(transcript: &Transcript) -> motile_protocol::wire::Subagent {
    let started = transcript.items.iter().find_map(|item| match &item.kind {
        ItemKind::Tool { call } if call.name == "Agent" => call.agent.clone(),
        _ => None,
    });
    started.expect("the call says how its agent does")
}

fn text_of(item: &Item) -> Option<&str> {
    match &item.kind {
        ItemKind::Assistant { text } => Some(text.as_str()),
        _ => None,
    }
}

#[tokio::test]
async fn opencode_threads_in_one_folder_and_their_agents_reach_only_their_own_motile_tools() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let new_thread = full_access(&harness, &connection, Agent::OpenCode).await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let first = send(&connection, None, new_thread.clone(), "Name your thread First").await;
    let second = send(&connection, None, new_thread, "Name your thread Second").await;
    for thread_id in [&first, &second] {
        let transcript = until_said(&connection, thread_id, "The agent is done.").await;
        assert!(transcript.tools().contains(&("mcp__motile__update_thread", ToolStatus::Succeeded)));
    }
    let mut named = HashMap::new();
    while named.len() < 2 {
        let called = thread_where(&mut list, |thread| ["First", "Second"].contains(&thread.title.as_str())).await;
        named.insert(called.title.clone(), called.id);
    }
    assert_eq!(named, HashMap::from([("First".to_string(), first), ("Second".to_string(), second)]));
}

#[tokio::test]
async fn stopping_an_opencode_turn_stops_its_agents_and_commands_and_the_next_message_runs_once() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Ask an agent to look over greet.py slowly").await;
    runs_command(&connection, &thread_id, "sleep 4").await;
    send(&connection, Some(thread_id.clone()), None, "Work slowly for long").await;
    runs_command(&connection, &thread_id, "sleep 60").await;
    connection.request(&Request::Stop { thread_id: thread_id.clone() }).await.unwrap();

    let stopped = finished_transcript(&connection, &thread_id).await;
    assert!(stopped.turn_ends().last().unwrap().stopped);
    assert!(stopped.tools().iter().all(|(_, status)| *status != ToolStatus::Running), "{:?}", stopped.tools());
    let agent = opencode_agent(&stopped);
    assert!(agent.status != ToolStatus::Running && agent.stopped, "{agent:?}");

    send(&connection, Some(thread_id.clone()), None, "Look around").await;
    let transcript = until_said(&connection, &thread_id, "OpenCode here.").await;
    let answered = transcript.texts().iter().filter(|text| text.starts_with("OpenCode here.")).count();
    assert_eq!((answered, transcript.turn_ends().len()), (1, stopped.turn_ends().len() + 1));
    assert!(!transcript.texts().iter().any(|text| text.starts_with("The agent is done.")), "no report wakes it");
}

#[tokio::test]
async fn what_opencode_does_while_its_events_are_cut_is_neither_lost_nor_doubled() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::OpenCode).await;
    let thread_id = send(&connection, None, new_thread, "Lose the stream").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    let mut allowed = Vec::new();
    while transcript.running || !transcript.texts().iter().any(|text| text.starts_with("The agent is done.")) {
        for approval in transcript.approvals.clone() {
            if allowed.contains(&approval.id) {
                continue;
            }
            allowed.push(approval.id.clone());
            let (thread_id, approval_id) = (thread_id.clone(), approval.id);
            let request = Request::Answer { thread_id, approval_id, allow: true, answers: HashMap::new() };
            assert_eq!(connection.request(&request).await.unwrap(), Message::Ok);
        }
        transcript.apply(next(&mut follow).await);
    }

    assert_eq!(allowed.len(), 2, "the agent's edit and its command each asked once");
    assert_eq!(
        transcript.tools(),
        [("Agent", ToolStatus::Succeeded), ("Edit", ToolStatus::Succeeded), ("Bash", ToolStatus::Succeeded)]
    );
    let back = transcript.texts().iter().filter(|text| **text == "The stream is back.").count();
    assert_eq!(back, 1, "{:?}", transcript.texts());
}

#[tokio::test]
async fn a_thread_whose_opencode_session_was_deleted_unseen_says_so_once() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Lose the stream and the session").await;
    let asked = tokio::time::Instant::now();
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert_eq!(transcript.errors(), ["The session was deleted in OpenCode."]);
    assert!(asked.elapsed() < Duration::from_secs(6), "nothing is left to stop");
}

#[tokio::test]
async fn a_thread_whose_opencode_log_cant_be_read_leaves_the_others_at_their_work() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let other = opencode_thread(&harness, &connection, "Work slowly for long").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &other, 0).await;
    while transcript.tools().is_empty() {
        transcript.apply(next(&mut follow).await);
    }
    let lost = opencode_thread(&harness, &connection, "Lose the stream and the log").await;
    let told = finished_transcript(&connection, &lost).await;
    assert_eq!(told.errors(), ["OpenCode couldn't say what this thread did."]);

    let stop = Request::Stop { thread_id: other.clone() };
    assert_eq!(connection.request(&stop).await.unwrap(), Message::Ok);
    while transcript.running {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.errors().is_empty(), "{:?}", transcript.errors());
}

#[tokio::test]
async fn what_opencodes_agents_ask_after_the_turn_is_answered_one_by_one() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::OpenCode).await;
    let thread_id = send(&connection, None, new_thread, "Ask two agents that run greet.py").await;

    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.approvals.len() < 2 || transcript.turn_ends().is_empty() {
        transcript.apply(next(&mut follow).await);
    }
    let mut answered: Vec<String> = Vec::new();
    let reported = |transcript: &Transcript| {
        transcript.texts().iter().filter(|text| text.starts_with("The agent is done.")).count()
    };
    while transcript.running || reported(&transcript) < 2 {
        let waiting = transcript.approvals.iter().find(|approval| !answered.contains(&approval.id));
        if let Some(approval_id) = waiting.map(|approval| approval.id.clone()) {
            // The first is declined, which leaves the other agent at its work.
            let allow = !answered.is_empty();
            answered.push(approval_id.clone());
            let request = Request::Answer { thread_id: thread_id.clone(), approval_id, allow, answers: HashMap::new() };
            assert_eq!(connection.request(&request).await.unwrap(), Message::Ok);
        }
        transcript.apply(next(&mut follow).await);
    }
    assert_eq!(answered.len(), 4, "each agent's edit and command asked once");
    let of = |name: &str| {
        transcript.tools().iter().filter(|(tool, _)| *tool == name).map(|(_, status)| *status).collect::<Vec<_>>()
    };
    assert_eq!(of("Agent"), [ToolStatus::Succeeded; 2]);
    assert_eq!(of("Bash"), [ToolStatus::Succeeded; 2]);
    assert_eq!(of("Edit").iter().filter(|status| **status == ToolStatus::Failed).count(), 1);
}

#[tokio::test]
async fn a_thread_rests_once_declining_one_of_opencodes_calls_takes_back_the_others() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let new_thread = harness.new_thread(&connection, Agent::OpenCode).await;
    let thread_id = send(&connection, None, new_thread, "Ask an agent that runs two commands").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    while transcript.approvals.len() < 2 || transcript.turn_ends().is_empty() {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.running, "the turn stays open for the answers");
    let approval_id = transcript.approvals[0].id.clone();
    let decline = Request::Answer { thread_id: thread_id.clone(), approval_id, allow: false, answers: HashMap::new() };
    assert_eq!(connection.request(&decline).await.unwrap(), Message::Ok);
    while transcript.running {
        transcript.apply(next(&mut follow).await);
    }
    assert!(transcript.approvals.is_empty());
    let works = |item: &Item| matches!(&item.kind, ItemKind::Tool { call } if call.agent.as_ref().is_some_and(|agent| agent.status == ToolStatus::Running));
    assert!(transcript.items.iter().any(works), "its agent still works");
}

#[tokio::test]
async fn an_opencode_agent_given_more_to_do_asks_as_the_threads_access_says_now() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Ask an agent to look over greet.py").await;
    until_said(&connection, &thread_id, "The agent is done.").await;
    let supervised = ThreadChange { access: Some(AgentAccess::Supervised), ..Default::default() };
    assert_eq!(update(&connection, &thread_id, supervised).await, Message::Ok);
    send(&connection, Some(thread_id.clone()), None, "Go on with the agent").await;
    let mut transcript = Transcript::default();
    let mut follow = open(&connection, &thread_id, 0).await;
    assert_eq!(first_approval(&mut transcript, &mut follow).await.tool_name, "Edit");
}

#[tokio::test]
async fn a_message_opencode_had_not_read_when_the_server_restarted_reaches_it_once() {
    unread_message_after_a_restart(false).await;
}

#[tokio::test]
async fn a_message_opencode_had_not_read_when_the_server_was_updated_reaches_it_once() {
    unread_message_after_a_restart(true).await;
}

/// `closes` when the server lets its agents go before it ends, as for an update.
async fn unread_message_after_a_restart(closes: bool) {
    let mut harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Work slowly for long").await;
    runs_command(&connection, &thread_id, "sleep 60").await;
    steer(&connection, &thread_id, "Say pineapple").await;
    while !harness.recorded_requests("prompt").iter().any(|prompt| prompt["text"] == "Say pineapple") {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    if closes {
        harness.hub.close(true).await;
    }
    harness.restart().await;
    let connection = harness.connect().await;
    let transcript = until_said(&connection, &thread_id, "OpenCode here.").await;
    assert_eq!(transcript.user_texts(), ["Work slowly for long", "Say pineapple", CONTINUE_PROMPT]);
    assert_eq!(
        transcript.texts(),
        ["OpenCode here. You said: Say pineapple".to_string(), format!("OpenCode here. You said: {CONTINUE_PROMPT}")]
    );
}

#[tokio::test]
async fn the_commands_of_opencode_see_neither_its_password_nor_the_accounts_folder() {
    let mut harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let folder = harness.folder("opencode-work");
    let work = AgentAccount {
        id: String::new(),
        agent: Agent::OpenCode,
        name: "Work".into(),
        folder: folder.clone(),
        shares_sessions: false,
        variables: vec![],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    };
    let saved = connection.request(&Request::SaveAgentAccount { account: work }).await.unwrap();
    assert_eq!(saved, Message::Ok);
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let account = server.agent_accounts.iter().find(|account| account.name == "Work").unwrap().id.clone();
    let new_thread = full_access(&harness, &connection, Agent::OpenCode).await.unwrap();
    let new_thread = NewThread { agent_account: Some(account), ..new_thread };
    let thread_id = send(&connection, None, Some(new_thread), "Say your environment").await;
    finished_transcript(&connection, &thread_id).await;
    assert!(Path::new(&folder).join("opencode/fake.json").exists(), "the account keeps its data in its folder");

    harness.restart().await;
    let connection = harness.connect().await;
    let transcript = turn(&connection, &thread_id, "Say your environment").await;
    assert_eq!(transcript.texts().len(), 2);
    for environment in transcript.texts() {
        assert!(environment.contains("HOME="), "{environment}");
        assert!(!environment.contains("OPENCODE_PASSWORD") && !environment.contains(&folder), "{environment}");
    }
}

/// The server as the list tells it once it is as `wanted`.
async fn server_where(list: &mut Follow, wanted: impl Fn(&ServerInfo) -> bool) -> ServerInfo {
    loop {
        if let Message::Server { server } = next(list).await
            && wanted(&server)
        {
            return server;
        }
    }
}

#[tokio::test]
async fn an_opencode_account_signs_in_to_its_providers_and_out_of_them() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    let Message::Welcome { server, .. } = next(&mut list).await else { panic!("the list starts with a welcome") };
    let account = server.agent_accounts.iter().find(|account| account.agent == Agent::OpenCode).unwrap().clone();
    let folder_of_its_own = harness.folder("opencode-second");
    let start = async |id: &str, method: &str, values: &[(&str, &str)]| {
        let values = values.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        let provider = Some(ProviderSignIn { id: id.into(), method: method.into(), values });
        connection.request(&Request::StartSignIn { account: account.clone(), provider }).await.unwrap()
    };
    let finish = async |id: &str, code: &str| {
        let request = Request::FinishSignIn { id: id.into(), code: code.into(), account: account.clone() };
        connection.request(&request).await.unwrap()
    };
    let signed_in = |message: Message| match message {
        Message::SignInProviders { providers } => {
            providers.into_iter().filter(|provider| provider.signed_in).map(|provider| provider.id).collect::<Vec<_>>()
        }
        other => panic!("expected the providers, got {other:?}"),
    };

    let refused = start("groq", "key", &[("key", "wrong-key")]).await;
    assert!(matches!(refused, Message::Error { message } if message == "That key doesn't work."));
    let Message::SignedIn { email, .. } = start("groq", "key", &[("key", "gsk-1")]).await else {
        panic!("a key signs in at once")
    };
    assert_eq!(email.as_deref(), Some("Groq"));

    // The page of a browser's sign-in ends on an address only the server could open.
    let Message::SignInLink { id, code, ends_with, notice, .. } = start("openai", "chatgpt-browser", &[]).await else {
        panic!("a browser's sign-in starts with its page")
    };
    assert_eq!((code, ends_with), (None, SignInEnd::Address));
    assert_eq!(notice.as_deref(), Some("OpenAI may use what you send to improve its models."));
    let refused = finish(&id, "http://localhost:1455/wrong").await;
    assert!(matches!(refused, Message::Error { message } if message == "That address has no code."));
    let Message::SignedIn { email, .. } = finish(&id, "http://localhost:1455/auth/callback?code=1").await else {
        panic!("the address signs in, after one that didn't")
    };
    assert_eq!(email.as_deref(), Some("OpenAI, Groq"));

    // A client finishes a new account's page with the address while it waits for it to finish by itself.
    let new = AgentAccount { id: String::new(), name: "Second".into(), folder: folder_of_its_own, ..account.clone() };
    let provider = ProviderSignIn { id: "openai".into(), method: "chatgpt-browser".into(), values: HashMap::new() };
    let begin = Request::StartSignIn { account: new.clone(), provider: Some(provider) };
    let Message::SignInLink { id, .. } = connection.request(&begin).await.unwrap() else { panic!("no page") };
    let finish_new = async |code: &str| {
        let request = Request::FinishSignIn { id: id.clone(), code: code.into(), account: new.clone() };
        connection.request(&request).await.unwrap()
    };
    let address = "http://localhost:1455/auth/callback?code=1";
    let (waited, pasted) = tokio::join!(finish_new(""), finish_new(address));
    assert!(matches!(waited, Message::SignedIn { .. }), "{waited:?}");
    assert_eq!((&pasted, &finish_new(address).await), (&waited, &waited), "it is saved once");

    let refused = start("github-copilot", "device", &[("deploymentType", "enterprise")]).await;
    assert!(matches!(refused, Message::Error { message } if message.ends_with("URL or domain is needed.")));
    let Message::SignInLink { id, code, .. } =
        start("github-copilot", "device", &[("deploymentType", "github.com")]).await
    else {
        panic!("a device's sign-in starts with its page")
    };
    assert_eq!(code.as_deref(), Some("FAKE-C0DE"));
    assert!(matches!(finish(&id, "").await, Message::SignedIn { .. }));

    let Message::SignInLink { id, .. } = start("openai", "chatgpt-browser", &[]).await else { panic!("no page") };
    assert_eq!(connection.request(&Request::CancelSignIn { id: id.clone() }).await.unwrap(), Message::Ok);
    assert!(matches!(finish(&id, "code").await, Message::Error { message } if message.ends_with("Sign in again.")));

    let groq = |server: &ServerInfo| server.models.iter().any(|model| model.id == "groq/meta-llama/llama-fake");
    server_where(&mut list, groq).await;
    let out = Request::SignOutOfProvider { account: account.clone(), provider: "groq".into() };
    let left = signed_in(connection.request(&out).await.unwrap());
    assert_eq!(left, ["openai", "github-copilot"]);
    let signed_out = |server: &ServerInfo| {
        let saved = server.agent_accounts.iter().find(|kept| kept.id == account.id).unwrap();
        !groq(server) && saved.email.as_deref() == Some("OpenAI, GitHub Copilot")
    };
    server_where(&mut list, signed_out).await;

    // OpenCode's own provider says which models it has a while after the sign-in.
    assert!(matches!(start("opencode", "key", &[("key", "zen-1")]).await, Message::SignedIn { .. }));
    let offered = |server: &ServerInfo| server.models.iter().any(|model| model.id == "opencode/paid-pickle");
    server_where(&mut list, offered).await;
}

#[tokio::test]
async fn opencode_compacts_writes_titles_and_says_what_each_cost() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    // What writes the title calls two commands first, which are refused.
    let thread_id = opencode_thread(&harness, &connection, "Look around after two commands").await;
    thread_where(&mut list, |thread| thread.id == thread_id && thread.title == "Titled by OpenCode").await;
    finished_transcript(&connection, &thread_id).await;
    let written =
        harness.recorded_requests("session").into_iter().find(|session| session["title"] == "Motile").unwrap();
    assert_eq!(
        written["model"]["id"], "tiny-pickle-mini",
        "a light one, as the default model's provider has no Sonnet"
    );

    let transcript = turn(&connection, &thread_id, "/compact").await;
    assert_eq!(transcript.compactions(), [(Some(5_560), Some(1_200))]);
    assert_eq!(transcript.turn_ends()[1].cost_usd, Some(0.02));
}

#[tokio::test]
async fn a_title_is_written_though_what_its_writer_asked_was_missed() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = opencode_thread(&harness, &connection, "Look around after two unseen commands").await;
    thread_where(&mut list, |thread| thread.id == thread_id && thread.title == "Titled by OpenCode").await;
}

#[tokio::test]
async fn an_opencode_thread_goes_on_in_a_new_session_after_the_free_limit() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let thread_id = opencode_thread(&harness, &connection, "Say pineapple").await;
    finished_transcript(&connection, &thread_id).await;

    let transcript = turn(&connection, &thread_id, "Hit the free limit").await;
    assert_eq!(transcript.errors(), ["Free usage limit reached."]);
    let limit = Some(Interruption::Limit { resets_at: None, continues: false });
    thread_where(&mut list, |thread| thread.id == thread_id && !thread.running && thread.interruption == limit).await;

    let transcript = turn(&connection, &thread_id, "Say mango").await;
    assert_eq!(transcript.errors().len(), 1, "the new session isn't refused");
    assert_eq!(transcript.texts().last(), Some(&"OpenCode here. You said: Say mango"));
    let prompts = harness.recorded_requests("prompt");
    let told = prompts.last().unwrap()["text"].as_str().unwrap();
    assert!(told.contains("Say pineapple") && told.ends_with("Say mango"), "it is told what was said: {told}");

    turn(&connection, &thread_id, "Say papaya").await;
    let prompts = harness.recorded_requests("prompt");
    assert_eq!(prompts.last().unwrap()["text"], "Say papaya", "the new session is kept");
}

#[tokio::test]
async fn an_opencode_bot_goes_on_in_a_new_session_after_the_free_limit() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let mut list = connection.follow(&Request::Subscribe).await.unwrap();
    next(&mut list).await;
    let Request::CreateBot { mut bot } = new_bot("Juniper") else { unreachable!() };
    (bot.agent, bot.access) = (Agent::OpenCode, AgentAccess::Full);
    let Message::BotCreated { bot } = connection.request(&Request::CreateBot { bot }).await.unwrap() else {
        panic!("expected the bot");
    };
    let greeted = bot_rested_after(&mut list, None).await;

    send(&connection, Some(bot.chat_id.clone()), None, "Hit the free limit").await;
    let limited = bot_rested_after(&mut list, greeted.turn_ended_at).await;
    send(&connection, Some(bot.chat_id.clone()), None, "Say mango").await;
    bot_rested_after(&mut list, limited.turn_ended_at).await;

    let transcript = finished_transcript(&connection, &bot.chat_id).await;
    assert_eq!(transcript.errors(), ["Free usage limit reached."]);
    assert_eq!(transcript.texts().last(), Some(&"OpenCode here. You said: Say mango"));
}

#[tokio::test]
async fn a_thread_goes_on_when_opencodes_server_crashes() {
    let harness = Harness::start(fixture(Agent::OpenCode), "0").await;
    let connection = harness.connect().await;
    let thread_id = opencode_thread(&harness, &connection, "Crash").await;
    let transcript = finished_transcript(&connection, &thread_id).await;
    assert!(matches!(&transcript.errors()[..], [error] if error.starts_with("OpenCode stopped")));
    let transcript = turn(&connection, &thread_id, "Look around").await;
    assert_eq!(transcript.texts(), ["OpenCode here. You said: Look around"]);

    send(&connection, Some(thread_id.clone()), None, "Crash once told").await;
    // Sent before it reads the first, it would read both at once.
    while harness.recorded_requests("waits").is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    steer(&connection, &thread_id, "Say pineapple").await;
    let transcript = until_said(&connection, &thread_id, "OpenCode here. You said: Say pineapple").await;
    let answers = transcript.texts().iter().filter(|text| text.ends_with("Say pineapple")).count();
    assert_eq!(answers, 1, "what it hadn't read is given to it once: {:?}", transcript.texts());
}
