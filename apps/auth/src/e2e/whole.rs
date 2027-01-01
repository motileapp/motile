//! The three programs together: a client's core signs in, the install command's token links a
//! server, the server accepts the client because the auth server says they share an account, and a
//! thread runs with `scripts/fake-agent` as its agent.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use motile_core::all_servers::AllServersView;
use motile_core::api::{AccountView, Command, Config, Event, ProjectView, ScrollAt, ServerView, ThreadView};
use motile_core::bots::{BotSection, BotView};
use motile_core::core::{Handle, start};
use motile_core::link::State;
use motile_core::render::rows::{Row, RowKind};
use motile_core::search::{MatchView, Part};
use motile_protocol::identity::DeviceKey;
use motile_protocol::wire::{
    Access as AgentAccess, Actor, Agent, BotColor, BotFace, BotShape, Item, ItemKind, NewBot, NewThread, Request,
    Speaker, ToolCall, ToolStatus, TurnSummary,
};
use motile_server::access::{Access, AccountSource};
use motile_server::agents::environment::Environment;
use motile_server::alerts::Alerts;
use motile_server::backup::Backup;
use motile_server::config::DataDir;
use motile_server::hub::Hub;
use motile_server::serve::{BindOptions, Server, bind};
use motile_server::setup;
use motile_server::store::Store;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::Auth;

const TIMEOUT: Duration = Duration::from_secs(30);

fn repo_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path).canonicalize().unwrap()
}

/// A client: the core, and what the client would be showing from the events it has been sent.
struct Client {
    handle: Handle,
    events: mpsc::UnboundedReceiver<Event>,
    next_id: u64,
    account: AccountView,
    servers: Vec<ServerView>,
    all_servers: AllServersView,
    threads: HashMap<String, ThreadView>,
    bots: HashMap<String, BotView>,
    projects: Vec<ProjectView>,
    /// Every server's projects, "No project" too.
    projects_of: HashMap<String, Vec<ProjectView>>,
    rows: Vec<Row>,
    /// The thread has turns before the rows.
    earlier: bool,
    /// Where the rows were last opened at.
    at: Option<ScrollAt>,
    running: bool,
    live: bool,
    /// The search through the messages: what was searched for, whether servers may still answer,
    /// and what they found.
    search: (String, bool, Vec<MatchView>),
    /// The command panel: what it ranked for, whether servers may still find messages, and its
    /// sections by title with their rows' ids.
    panel: (String, bool, Vec<(String, Vec<String>)>),
    /// What Ask AI answered last.
    answer: Option<motile_core::ask::Answer>,
    /// The thread whose rows the last answer said it follows.
    answered_after: Option<String>,
    /// The row the client was last told to bring into sight.
    revealed: Option<String>,
}

impl Client {
    fn start(data_dir: &Path, auth_url: &str, server_port: u16) -> Self {
        Self::dialing(data_dir, auth_url, Some(format!("127.0.0.1:{server_port}")), HashMap::new())
    }

    fn dialing(
        data_dir: &Path,
        auth_url: &str,
        direct_addr: Option<String>,
        direct_addrs: HashMap<String, String>,
    ) -> Self {
        let config = Config {
            data_dir: data_dir.to_path_buf(),
            auth_url: auth_url.to_string(),
            device_name: "Ann's Mac".into(),
            platform: "macos".into(),
            local_only: true,
            direct_addr,
            direct_addrs,
            media_limit: None,
            client: None,
        };
        let (sender, events) = mpsc::unbounded_channel();
        let sink = Arc::new(move |event: Event| {
            let _ = sender.send(event);
        });
        Self {
            handle: start(config, sink).unwrap(),
            events,
            next_id: 0,
            account: AccountView::default(),
            servers: Vec::new(),
            all_servers: AllServersView::default(),
            threads: HashMap::new(),
            bots: HashMap::new(),
            projects: Vec::new(),
            projects_of: HashMap::new(),
            rows: Vec::new(),
            earlier: false,
            at: None,
            running: false,
            live: false,
            search: Default::default(),
            panel: Default::default(),
            answer: None,
            answered_after: None,
            revealed: None,
        }
    }

    fn apply(&mut self, event: &Event) {
        match event.clone() {
            Event::Account { account } => self.account = account,
            Event::Reveal { row_id, .. } => self.revealed = Some(row_id),
            Event::Servers { servers } => self.servers = servers,
            Event::AllServers { all_servers } => self.all_servers = all_servers,
            Event::ServerPath { server_id, path, rtt_ms } => {
                if let Some(server) = self.servers.iter_mut().find(|server| server.id == server_id) {
                    (server.path, server.rtt_ms) = (path, rtt_ms);
                }
            }
            Event::Threads { server_id, threads } => {
                self.threads.retain(|_, thread| thread.server_id != server_id);
                self.threads.extend(threads.into_iter().map(|thread| (thread.thread.id.clone(), thread)));
            }
            Event::ThreadsChanged { server_id, threads, gone } => {
                self.threads.retain(|id, thread| thread.server_id != server_id || !gone.contains(id));
                self.threads.extend(threads.into_iter().map(|thread| (thread.thread.id.clone(), thread)));
            }
            Event::ThreadUpsert { thread } => {
                self.threads.insert(thread.thread.id.clone(), *thread);
            }
            Event::ThreadDeleted { thread_id } => {
                self.threads.remove(&thread_id);
            }
            Event::Bots { server_id, bots } => {
                self.bots.retain(|_, bot| bot.server_id != server_id);
                self.bots.extend(bots.into_iter().map(|bot| (bot.bot.id.clone(), bot)));
            }
            Event::BotUpsert { bot } => {
                self.bots.insert(bot.bot.id.clone(), *bot);
            }
            Event::BotDeleted { bot_id } => {
                self.bots.remove(&bot_id);
            }
            Event::Projects { server_id, projects } => {
                self.projects = projects.iter().filter(|view| !view.project.no_project).cloned().collect();
                self.projects_of.insert(server_id, projects);
            }
            Event::Rows { reset, start, remove, rows, earlier, at, .. } => {
                if reset {
                    self.rows.clear();
                    self.at = at;
                }
                self.rows.splice(start..start + remove, rows);
                self.earlier = earlier;
            }
            Event::Spans { row_id, spans, .. } => {
                let row = self.rows.iter_mut().find(|row| row.id == row_id);
                if let Some(Row { kind: RowKind::Code { spans: slot, .. }, .. }) = row {
                    *slot = Some(spans);
                }
            }
            Event::Activity { activity, .. } => self.running = activity.running,
            Event::Live { live, .. } => self.live = live,
            Event::ThreadError { message, .. } => panic!("a thread couldn't be opened: {message}"),
            Event::Unsent { error, .. } => panic!("a message was given back: {error}"),
            Event::ThreadSearch { query, searching, matches, .. } => self.search = (query, searching, matches),
            Event::Panel { query, searching, sections, .. } => {
                let sections = sections
                    .into_iter()
                    .map(|section| (section.title, section.rows.into_iter().map(|row| row.id).collect()));
                self.panel = (query, searching, sections.collect());
            }
            Event::PanelAnswer { answer, .. } => self.answer = Some(answer),
            Event::Restored
            | Event::Backup { .. }
            | Event::ServerLinks { .. }
            | Event::Keybindings { .. }
            | Event::Reply { .. }
            | Event::Replayed { .. }
            | Event::ServerUpdate { .. }
            | Event::GitProgress { .. }
            | Event::MediaProgress { .. }
            | Event::CodeSpans { .. }
            | Event::Agents { .. }
            | Event::ThreadMedia { .. }
            | Event::AgentRows { .. }
            | Event::UiPatch { .. }
            | Event::UiConfirm { .. }
            | Event::OpenUrl { .. }
            | Event::Copy { .. }
            | Event::UploadProgress { .. }
            | Event::Outbox { .. }
            | Event::Sent { .. }
            | Event::Found { .. }
            | Event::Gateway { .. }
            | Event::SignIns { .. }
            | Event::Preferences { .. }
            | Event::ServerStats { .. }
            | Event::SkillsChanged { .. }
            | Event::Screen { .. }
            | Event::ScreenClipboard { .. }
            | Event::Terminal { .. }
            | Event::StatsPlaceholders { .. }
            | Event::Notifications { .. }
            | Event::Alert { .. }
            | Event::Work { .. }
            | Event::VoiceSettings { .. }
            | Event::VoiceProjectWords { .. }
            | Event::VoiceModels { .. }
            | Event::VoiceProviders { .. }
            | Event::VoiceText { .. }
            | Event::VoicePhase { .. }
            | Event::Badge { .. }
            | Event::Page { .. }
            | Event::PageGone { .. }
            | Event::Groups { .. }
            | Event::GroupUpsert { .. }
            | Event::GroupDeleted { .. }
            | Event::ThreadHighlights { .. } => {}
        }
    }

    /// Takes events until the client's state is as wanted.
    async fn until(&mut self, what: &str, wanted: impl Fn(&Client) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !wanted(self) {
            let event = self.next_event(deadline, &format!("until {what}")).await;
            self.apply(&event);
        }
    }

    /// The next event, failing once `deadline` passes, however many other events came meanwhile.
    async fn next_event(&mut self, deadline: Instant, what: &str) -> Event {
        let event = tokio::time::timeout_at(deadline, self.events.recv()).await;
        event.unwrap_or_else(|_| panic!("timed out waiting {what}")).expect("the core stopped")
    }

    /// Sends a command and returns its answer, applying the events that arrive before it.
    async fn ask(&mut self, command: Command) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.handle.send(id, command);
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let event = self.next_event(deadline, &format!("for the answer to {id}")).await;
            self.apply(&event);
            if event.answers() == Some(id) {
                self.answered_after = event.thread_id().map(String::from);
            }
            match event {
                Event::Reply { id: answered, ok: true, value, .. } if answered == id => return Ok(value),
                Event::Reply { id: answered, value, .. } if answered == id => {
                    return Err(value["error"].as_str().unwrap_or_default().to_string());
                }
                _ => {}
            }
        }
    }

    fn connected(&self) -> bool {
        self.servers.first().is_some_and(|server| server.state == State::Connected)
    }

    fn turn_ended(&self) -> bool {
        !self.running && matches!(self.rows.last(), Some(Row { kind: RowKind::TurnEnd { .. }, .. }))
    }
}

/// A server that has run the install command's `motile setup <token>` and is now serving.
async fn run_server(data: &DataDir, endpoint: iroh::Endpoint, key: DeviceKey) {
    let fake_agent = repo_file("scripts/fake-agent");
    let variables = HashMap::from([
        ("PATH".to_string(), std::env::var("PATH").unwrap_or_default()),
        ("HOME".to_string(), data.path().to_string_lossy().into_owned()),
    ]);
    let executables = HashMap::from([(Agent::Claude, fake_agent.clone()), (Agent::Codex, fake_agent)]);
    let environment = Environment::fixed(variables, executables);
    let store = Store::open(&data.database()).unwrap();
    let hub = Hub::new(
        store,
        data.media(),
        data.attachments(),
        data.worktrees(),
        data.no_project(),
        data.computer_use(),
        environment,
    )
    .unwrap();
    hub.refresh_models().await;

    let account = data.account().expect("setup linked the server");
    let me = key.public();
    let source = AccountSource { auth_url: account.auth_url, key, cache: data.account_keys(), name: account.name };
    let access = Access::new(Vec::new(), Some(source));
    access.keep_fresh();
    let alerts = Alerts::start(hub.clone(), access.clone(), me.clone()).await;
    let backup = Backup::new(hub.clone(), access.clone(), me, data.media());
    let voice = motile_server::voice::Voice::new(data.voice());
    let server =
        Server { hub, access, alerts, attachments: data.attachments(), backup, voice, clients: Default::default() };
    tokio::spawn(server.run(endpoint));
}

fn kinds(client: &Client) -> Vec<&'static str> {
    let kinds = client.rows.iter().map(|row| match &row.kind {
        RowKind::User { .. } => "user",
        RowKind::Prose { .. } => "prose",
        RowKind::Code { .. } => "code",
        RowKind::Ui { .. } => "ui",
        RowKind::Tool { .. } => "tool",
        RowKind::Thinking { .. } => "thinking",
        RowKind::Media { .. } => "media",
        RowKind::File { .. } => "file",
        RowKind::Group { .. } => "group",
        RowKind::Fold { .. } => "fold",
        RowKind::FoldEnd => "fold_end",
        RowKind::Error { .. } => "error",
        RowKind::Changes { .. } => "changes",
        RowKind::TurnEnd { .. } => "turn_end",
        RowKind::Queued { .. } => "queued",
        RowKind::Gap => "gap",
        RowKind::Handoff { .. } => "handoff",
        RowKind::Compaction { .. } => "compaction",
        RowKind::Routine { .. } => "routine",
        RowKind::Page { .. } => "page",
        RowKind::Member { .. } => "member",
        RowKind::Time { .. } => "time",
        RowKind::ServerNote { .. } => "server_note",
        RowKind::ShowScreen => "show_screen",
        RowKind::Agent { .. } => "agent",
        RowKind::Agents { .. } => "agents",
        RowKind::Moved { .. } => "moved",
        RowKind::Fork { .. } => "fork",
    });
    kinds.collect()
}

#[sqlx::test]
async fn a_renamed_server_and_client_take_their_machines_new_names(db: PgPool) {
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let server_data = DataDir::new(Some(folder.path().join("server"))).unwrap();
    let server_key = server_data.device_key().unwrap();
    let server_endpoint = bind(&server_key, &BindOptions { local_only: true, ..BindOptions::default() }).await.unwrap();
    let server_port = server_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let mut client = Client::start(&folder.path().join("app"), &auth.base, server_port);
    client.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    client.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    client.ask(Command::WatchServers { on: true }).await.unwrap();
    let token = client.ask(Command::CreateEnrollToken).await.unwrap();
    let setup_options = setup::Options {
        token: Some(token["token"].as_str().unwrap().to_string()),
        auth_url: auth.base.clone(),
        name: None,
        assume_defaults: true,
        install_nothing: true,
        skip_service: true,
    };
    setup::setup(&server_data, setup_options).await.unwrap();

    // Both machines were named otherwise when they were linked.
    let rename = "UPDATE devices SET name = 'old-name'";
    sqlx::query(rename).execute(&auth.db).await.unwrap();
    run_server(&server_data, server_endpoint, server_data.device_key().unwrap()).await;

    let hostname = Environment::hostname();
    let named = |client: &Client| client.servers.first().is_some_and(|server| server.name == hostname);
    client.until("the server takes its machine's name", named).await;
    let client_key = client.account.device_key.clone();
    for _ in 0..100 {
        let name: String = sqlx::query_scalar("SELECT name FROM devices WHERE public_key = $1")
            .bind(&client_key)
            .fetch_one(&auth.db)
            .await
            .unwrap();
        if name == "Ann's Mac" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the client kept its old name");
}

#[sqlx::test]
async fn a_bot_shows_apart_from_the_threads_chats_through_its_thread_and_is_kept_after_a_restart(db: PgPool) {
    const SCOUT: &str = "6f1c2a9e-0000-4000-8000-000000000001";
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let server_data = DataDir::new(Some(folder.path().join("server"))).unwrap();
    let server_key = server_data.device_key().unwrap();
    let server_endpoint = bind(&server_key, &BindOptions { local_only: true, ..BindOptions::default() }).await.unwrap();
    let server_port = server_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
    let client_data = folder.path().join("app");
    let mut client = Client::start(&client_data, &auth.base, server_port);
    client.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    client.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    client.ask(Command::WatchServers { on: true }).await.unwrap();
    let token = client.ask(Command::CreateEnrollToken).await.unwrap();
    let setup_options = setup::Options {
        token: Some(token["token"].as_str().unwrap().to_string()),
        auth_url: auth.base.clone(),
        name: Some("build-box".into()),
        assume_defaults: true,
        install_nothing: true,
        skip_service: true,
    };
    setup::setup(&server_data, setup_options).await.unwrap();
    run_server(&server_data, server_endpoint.clone(), server_data.device_key().unwrap()).await;
    client.until("the server is connected", Client::connected).await;
    let server_id = client.servers[0].id.clone();

    let new = NewBot {
        id: Some(SCOUT.into()),
        name: "Scout".into(),
        face: BotFace { shape: BotShape::Drop, color: BotColor::Teal },
        agent: Agent::Claude,
        agent_account: None,
        model: None,
        effort: None,
        access: AgentAccess::Auto,
        time_zone: "Europe/London".into(),
    };
    let request = Request::CreateBot { bot: new };
    client.ask(Command::Request { server_id: server_id.clone(), request }).await.unwrap();
    let greeted =
        |client: &Client| client.bots.get(SCOUT).is_some_and(|bot| !bot.bot.running && bot.bot.latest.is_some());
    client.until("the bot has greeted the user", greeted).await;
    let bot = client.bots[SCOUT].clone();
    assert_eq!(bot.preview, "Hi, I'm Scout. What would you like me to do for you?");
    assert_eq!((bot.section, bot.color, bot.server_id.as_str()), (BotSection::Active, "bot-teal", server_id.as_str()));
    assert!(matches!(bot.drawing.body.first(), Some(motile_core::bots::face::Segment::Move { .. })));
    assert!(!client.threads.contains_key(&bot.bot.chat_id), "a bot's chat is never listed as a thread");

    let chat_id = bot.bot.chat_id.clone();
    client.ask(Command::OpenThread { server_id: server_id.clone(), thread_id: chat_id.clone() }).await.unwrap();
    client.ask(Command::MarkSeen { thread_id: chat_id.clone() }).await.unwrap();
    let send = Command::Send {
        server_id: server_id.clone(),
        thread_id: Some(chat_id.clone()),
        new_thread: None,
        text: "Remember that the deploys go out at 9".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    client.ask(send).await.unwrap();
    let remembered = |client: &Client| client.bots[SCOUT].preview == "I'll remember that.";
    client.until("the bot has answered", remembered).await;
    client.until("the turn has ended", |client| !client.bots[SCOUT].bot.running).await;
    let first = kinds(&client).into_iter().find(|kind| *kind != "time");
    assert_eq!(first, Some("prose"), "the hidden first prompt shows no message of the user");
    assert!(kinds(&client).contains(&"user"));
    assert!(!client.threads.contains_key(&chat_id));

    client.ask(Command::MarkSeen { thread_id: chat_id.clone() }).await.unwrap();
    assert!(!client.bots[SCOUT].unread);
    let request = Request::SleepBot { bot_id: SCOUT.into() };
    client.ask(Command::Request { server_id: server_id.clone(), request }).await.unwrap();
    client.until("the bot sleeps", |client| client.bots[SCOUT].section == BotSection::Asleep).await;

    client.handle.stop();
    server_endpoint.close().await;
    let mut reopened = Client::start(&client_data, &auth.base, server_port);
    reopened.until("the cached bot is listed", |client| client.bots.contains_key(SCOUT)).await;
    let cached = &reopened.bots[SCOUT];
    assert_eq!((cached.section, cached.preview.as_str()), (BotSection::Asleep, "I'll remember that."));
    assert!(reopened.threads.is_empty(), "the cached chat is not listed as a thread");
}

#[sqlx::test]
async fn a_client_signs_in_links_a_server_and_runs_a_thread_it_still_has_after_a_restart(db: PgPool) {
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let server_data = DataDir::new(Some(folder.path().join("server"))).unwrap();
    let server_key = server_data.device_key().unwrap();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let server_endpoint = bind(&server_key, &options).await.unwrap();
    let server_port = server_endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();

    // Signed out at first, then signed in, with no servers yet.
    let client_data = folder.path().join("app");
    let mut client = Client::start(&client_data, &auth.base, server_port);
    client.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    assert!(!client.account.signed_in);
    client.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    assert_eq!(client.account.user.as_ref().unwrap().email, "ann@example.com");
    assert!(client.servers.is_empty());

    // The install command's token links the server, and the client notices.
    client.ask(Command::WatchServers { on: true }).await.unwrap();
    let token = client.ask(Command::CreateEnrollToken).await.unwrap();
    assert!(token["command"].as_str().unwrap().ends_with(token["token"].as_str().unwrap()));
    let setup_options = setup::Options {
        token: Some(token["token"].as_str().unwrap().to_string()),
        auth_url: auth.base.clone(),
        name: Some("build-box".into()),
        assume_defaults: true,
        install_nothing: true,
        skip_service: true,
    };
    setup::setup(&server_data, setup_options).await.unwrap();
    run_server(&server_data, server_endpoint.clone(), server_data.device_key().unwrap()).await;

    client.until("the server is connected", Client::connected).await;
    let server = client.servers[0].clone();
    assert_eq!((server.name.as_str(), server.platform.as_str()), ("build-box", std::env::consts::OS));
    assert_eq!(server.id, server_key.public());
    assert!(server.info.as_ref().unwrap().models.iter().any(|model| model.agent == Agent::Claude));

    // A project, and a thread in it.
    let project_folder = folder.path().join("api");
    std::fs::create_dir_all(&project_folder).unwrap();
    std::fs::write(project_folder.join("favicon.svg"), "<svg>api</svg>").unwrap();
    let add = Request::AddProject { path: project_folder.to_string_lossy().into_owned() };
    client.ask(Command::Request { server_id: server.id.clone(), request: add }).await.unwrap();
    client.until("the project is listed", |client| client.projects.len() == 1).await;
    assert_eq!(client.projects[0].project.name, "api");

    // Its icon is fetched from the server into a file, and so is another image picked on the server.
    client.until("the project's icon arrives", |client| client.projects[0].icon_path.is_some()).await;
    assert_eq!(std::fs::read_to_string(client.projects[0].icon_path.as_ref().unwrap()).unwrap(), "<svg>api</svg>");
    let picked = folder.path().join("picked.png");
    std::fs::write(&picked, "picked").unwrap();
    let project_id = client.projects[0].project.id.clone();
    let pick = Command::SetProjectIcon {
        server_id: server.id.clone(),
        project_id,
        path: Some(picked.to_string_lossy().into_owned()),
    };
    client.ask(pick).await.unwrap();
    client
        .until("the picked icon arrives", |client| {
            client.projects[0].icon_path.as_ref().is_some_and(|path| path.ends_with(".png"))
        })
        .await;
    assert_eq!(std::fs::read_to_string(client.projects[0].icon_path.as_ref().unwrap()).unwrap(), "picked");

    let new_thread = NewThread {
        id: None,
        project_id: client.projects[0].project.id.clone(),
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
    let send = Command::Send {
        server_id: server.id.clone(),
        thread_id: None,
        new_thread: Some(new_thread.clone()),
        text: "Add a rate limiter to the API".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let sent = client.ask(send).await.unwrap();
    let thread_id = sent["thread_id"].as_str().unwrap().to_string();
    client.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    client.ask(Command::MarkSeen { thread_id: thread_id.clone() }).await.unwrap();
    client.until("the turn has ended", Client::turn_ended).await;
    client.until("the thread has caught up with its server", |client| client.live).await;

    // The finished turn shows its last message; what led to it is behind the fold.
    assert_eq!(kinds(&client), ["user", "fold", "prose", "code", "prose", "code", "prose", "turn_end"]);
    for (open, len) in [("fold", 13), ("group", 15), ("group", 18)] {
        let closed = |row: &&Row| match &row.kind {
            RowKind::Fold { open, .. } | RowKind::Group { open, .. } => !open,
            _ => false,
        };
        let row_id = client.rows.iter().find(closed).unwrap().id.clone();
        client.ask(Command::ToggleRow { thread_id: thread_id.clone(), row_id }).await.unwrap();
        client.until(&format!("the {open} has opened"), |client| client.rows.len() == len).await;
    }
    assert_eq!(
        kinds(&client),
        [
            "user", "fold", "prose", "group", "tool", "tool", "prose", "group", "tool", "tool", "tool", "fold_end",
            "prose", "code", "prose", "code", "prose", "turn_end"
        ]
    );
    let tools: Vec<(&str, &str, ToolStatus)> = client
        .rows
        .iter()
        .filter_map(|row| match &row.kind {
            RowKind::Tool { tool } => Some((tool.verb.as_str(), tool.target.as_str(), tool.status)),
            _ => None,
        })
        .collect();
    assert_eq!(tools[1], ("Read", "/srv/api/src/middleware.rs", ToolStatus::Succeeded));
    assert_eq!(tools[4], ("Ran", "cargo test --quiet", ToolStatus::Succeeded));
    let highlighted = client
        .rows
        .iter()
        .filter(|row| matches!(&row.kind, RowKind::Code { spans: Some(spans), .. } if !spans.is_empty()));
    assert_eq!(highlighted.count(), 2, "code that streamed in arrives highlighted");

    client
        .until("the thread has its generated title", |client| {
            client.threads[&thread_id].thread.title == "Add API Rate Limiting"
        })
        .await;
    client.until("the thread is at rest", |client| !client.threads[&thread_id].thread.running).await;
    assert!(client.threads[&thread_id].thread.turn_ended_at.is_some());

    // The search finds the thread by the user's message, with what was searched for set off.
    client.handle.send(0, Command::SearchThreads { query: "  RATE limiter ".into() });
    client.until("the search is asked", |client| client.search == ("RATE limiter".into(), true, Vec::new())).await;
    client.until("the server has answered", |client| !client.search.1).await;
    let part = |text: &str, matched| Part { text: text.into(), matched };
    let found = MatchView {
        server_id: server.id.clone(),
        thread_id: thread_id.clone(),
        speaker: Speaker::User,
        parts: vec![
            part("Add a ", false),
            part("rate", true),
            part(" ", false),
            part("limiter", true),
            part(" to the API", false),
        ],
        item_id: client.search.2[0].item_id.clone(),
        bot_id: None,
        group_id: None,
        quote: None,
        passage: None,
        at: None,
    };
    assert!(!found.item_id.is_empty(), "the thread opens at the message it was found by");
    assert_eq!(client.search.2, [found]);
    // A longer search keeps what still fits until the server answers it.
    client.handle.send(0, Command::SearchThreads { query: "rate limiter API".into() });
    client.until("the search is longer", |client| client.search.0 == "rate limiter API").await;
    assert_eq!(client.search.2[0].parts[5], part("API", true));
    client.handle.send(0, Command::SearchThreads { query: "x".into() });
    client.until("a search too short is left alone", |client| client.search == ("x".into(), false, Vec::new())).await;

    // The command panel finds the thread by its title, and by its message once the server answers.
    let rank = |query: &str| Command::RankPanel {
        session: 1,
        query: query.into(),
        items: Vec::new(),
        chats: motile_core::palette::Chats::Recent,
        current: None,
    };
    client.handle.send(0, rank(""));
    client
        .until("the panel lists the thread as recent", |client| {
            client.panel.2 == [("Recent".to_string(), vec![thread_id.clone()])]
        })
        .await;
    client.handle.send(0, rank("rate limting"));
    client
        .until("the panel finds the title with a typo", |client| {
            client.panel.2.first() == Some(&("Threads and Bots".to_string(), vec![thread_id.clone()]))
        })
        .await;
    client.handle.send(0, rank("rate limiter"));
    client
        .until("the panel finds the message", |client| {
            !client.panel.1 && client.panel.2 == [("Messages".to_string(), vec![thread_id.clone()])]
        })
        .await;

    // Ask AI finds the message too, with the link that opens the thread at it.
    let question = "Where did I ask about the limiter?".to_string();
    client.handle.send(0, Command::AskPanel { session: 1, question, items: Vec::new(), current: None });
    let done =
        |client: &Client| client.answer.as_ref().is_some_and(|answer| answer.phase == motile_core::ask::Phase::Done);
    client.until("Ask AI answers", done).await;
    let sections = &client.answer.as_ref().unwrap().sections;
    assert_eq!(sections[0].rows[0].id, thread_id);
    let message = sections[0].rows[0].message.as_ref().unwrap();
    assert!(message.quote.as_ref().unwrap().contains(&thread_id));

    // Going to a file, and searching the files' contents, in the project's folder.
    let project_id = client.projects[0].project.id.clone();
    let paths = Command::SearchPaths {
        server_id: server.id.clone(),
        project_id: project_id.clone(),
        thread_id: None,
        query: "fav".into(),
    };
    let found = client.ask(paths).await.unwrap();
    assert_eq!(found["files"][0]["path"], "favicon.svg");
    assert_eq!(found["files"][0]["name"][0], serde_json::json!({"text": "fav", "matched": true}));
    let contents = Command::SearchContents {
        server_id: server.id.clone(),
        project_id,
        thread_id: None,
        query: "API".into(),
        options: Default::default(),
    };
    let found = client.ask(contents).await.unwrap();
    assert_eq!(found["files"], serde_json::json!([]), "a capital makes the search match case");
    let contents = Command::SearchContents {
        server_id: server.id.clone(),
        project_id: client.projects[0].project.id.clone(),
        thread_id: None,
        query: "api".into(),
        options: Default::default(),
    };
    let found = client.ask(contents).await.unwrap();
    assert_eq!(found["matches"], 1);
    assert_eq!(found["files"][0]["lines"][0]["matches"], serde_json::json!([[5, 8]]));

    // Closed and opened again with the server gone: everything is there from the cache, folded as
    // a finished turn is.
    let fold = client.rows.iter().find(|row| matches!(row.kind, RowKind::Fold { .. })).unwrap().id.clone();
    client.ask(Command::ToggleRow { thread_id: thread_id.clone(), row_id: fold }).await.unwrap();
    client.until("the fold has closed", |client| client.rows.len() == 8).await;
    let before = client.rows.clone();

    // An image the agent shows has its size before the file is here. The file is fetched from
    // the server when it is asked for, and kept.
    let send = Command::Send {
        server_id: server.id.clone(),
        thread_id: None,
        new_thread: Some(new_thread.clone()),
        text: "Show the screenshot".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let showing = client.ask(send).await.unwrap()["thread_id"].as_str().unwrap().to_string();
    client.ask(Command::CloseThread { thread_id: thread_id.clone() }).await.unwrap();
    client.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: showing.clone() }).await.unwrap();
    client.until("the image is shown", |client| client.turn_ended() && kinds(client).contains(&"media")).await;
    assert_eq!(kinds(&client), ["user", "fold", "prose", "media", "prose", "turn_end"]);
    let RowKind::Media { media, width, height, size, alt, name, .. } = client.rows[3].kind.clone() else {
        panic!("the reply shows an image")
    };
    assert_eq!((width, height), (Some(960), Some(600)));
    assert_eq!((alt.as_str(), name.as_str()), ("The landing page", "screenshot.png"));
    let screenshot = std::fs::read(project_folder.join("screenshot.png")).unwrap();
    let find = || Command::Media { server_id: server.id.clone(), media_id: media.clone() };

    // A fetch that is stopped answers with an error and leaves nothing behind.
    let (fetch, cancel) = (client.next_id + 1, client.next_id + 2);
    client.next_id = cancel;
    client.handle.send(fetch, find());
    client.handle.send(cancel, Command::CancelMedia { media_id: media.clone() });
    let mut answers = HashMap::new();
    let deadline = Instant::now() + TIMEOUT;
    while answers.len() < 2 {
        let event = client.next_event(deadline, "for the stopped download's answers").await;
        client.apply(&event);
        if let Event::Reply { id, ok, value, .. } = event {
            answers.insert(id, (ok, value["error"].as_str().map(str::to_string)));
        }
    }
    assert_eq!(answers[&fetch], (false, Some("The download was stopped.".to_string())));
    assert_eq!(answers[&cancel], (true, None));
    let left = std::fs::read_dir(client_data.join("media")).map(|entries| entries.count()).unwrap_or(0);
    assert_eq!(left, 0);

    let fetched = client.ask(find()).await.unwrap()["path"].as_str().unwrap().to_string();
    assert!(Path::new(&fetched).starts_with(&client_data));
    assert_eq!(std::fs::read(&fetched).unwrap(), screenshot);
    let storage = client.ask(Command::Storage).await.unwrap();
    assert_eq!((storage["media_bytes"].as_u64(), storage["media_limit"].as_u64()), (Some(size), Some(2_000_000_000)));

    // A thread left for another is back at once as it was left, highlighted and folded.
    client.ask(Command::CloseThread { thread_id: showing.clone() }).await.unwrap();
    client.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    assert_eq!(client.rows, before);

    // One left while its agent works keeps up without the client hearing of it.
    let ended = client.threads[&showing].thread.turn_ended_at;
    let more = Command::Send {
        server_id: server.id.clone(),
        thread_id: Some(showing.clone()),
        new_thread: None,
        text: "Show the screenshot".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    client.ask(more).await.unwrap();
    client
        .until("the left thread's turn has ended", |client| {
            let thread = &client.threads[&showing].thread;
            !thread.running && thread.turn_ended_at != ended
        })
        .await;
    assert_eq!(client.rows, before);
    client.ask(Command::CloseThread { thread_id: thread_id.clone() }).await.unwrap();
    client.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: showing }).await.unwrap();
    assert_eq!(kinds(&client).iter().filter(|kind| **kind == "media").count(), 2);

    // A thread that is never opened here is followed while its agent works.
    let send = Command::Send {
        server_id: server.id.clone(),
        thread_id: None,
        new_thread: Some(new_thread),
        text: "Add a rate limiter to the API".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let unopened = client.ask(send).await.unwrap()["thread_id"].as_str().unwrap().to_string();
    client
        .until("the unopened thread is at rest with its title", |client| {
            let thread = client.threads.get(&unopened).map(|view| &view.thread);
            thread.is_some_and(|thread| !thread.running && thread.title == "Add API Rate Limiting")
        })
        .await;

    // The composer's menu offers the project's skills, one added since too, and without the server.
    let listed_in = client.projects[0].project.id.clone();
    let menu = || Command::SkillMenu {
        server_id: server.id.clone(),
        project_id: listed_in.clone(),
        account: "claude".into(),
        before_cursor: "$".into(),
        thread_id: None,
    };
    let offered = |menu: Value| -> Vec<String> {
        menu["rows"].as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap().to_string()).collect()
    };
    let names = offered(client.ask(menu()).await.unwrap());
    assert!(names.contains(&"review".to_string()) && !names.contains(&"deploy".to_string()), "{names:?}");
    let skill = project_folder.join(".claude/skills/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: deploy\ndescription: Deploy the app\n---\n").unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let names = loop {
        let names = offered(client.ask(menu()).await.unwrap());
        if names.contains(&"deploy".to_string()) {
            break names;
        }
        assert!(Instant::now() < deadline, "the skill just added is never offered: {names:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    // In a project whose skills were never heard it opens at once with the account's own.
    let new_folder = folder.path().join("web");
    let skill = new_folder.join(".claude/skills/preview");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: preview\ndescription: Preview the site\n---\n").unwrap();
    let add = Request::AddProject { path: new_folder.to_string_lossy().into_owned() };
    client.ask(Command::Request { server_id: server.id.clone(), request: add }).await.unwrap();
    client.until("the new project is listed", |client| client.projects.len() == 2).await;
    let new_project = client.projects.iter().find(|view| view.project.name == "web").unwrap().project.id.clone();
    let new_menu = || Command::SkillMenu {
        server_id: server.id.clone(),
        project_id: new_project.clone(),
        account: "claude".into(),
        before_cursor: "$".into(),
        thread_id: None,
    };
    let at_once = offered(client.ask(new_menu()).await.unwrap());
    assert!(at_once.contains(&"review".to_string()), "{at_once:?}");
    assert!(!at_once.contains(&"preview".to_string()) && !at_once.contains(&"deploy".to_string()), "{at_once:?}");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let event = client.next_event(deadline, "until the new project's skills are heard").await;
        client.apply(&event);
        if matches!(&event, Event::SkillsChanged { project_id, .. } if *project_id == new_project) {
            break;
        }
    }
    assert!(offered(client.ask(new_menu()).await.unwrap()).contains(&"preview".to_string()));

    // A message pasted in another new project names its models at once, and its skill once it is heard.
    let docs_folder = folder.path().join("docs");
    let skill = docs_folder.join(".claude/skills/polish");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: polish\ndescription: Polish the words\n---\n").unwrap();
    let add = Request::AddProject { path: docs_folder.to_string_lossy().into_owned() };
    client.ask(Command::Request { server_id: server.id.clone(), request: add }).await.unwrap();
    client.until("the docs project is listed", |client| client.projects.len() == 3).await;
    let docs_project = client.projects.iter().find(|view| view.project.name == "docs").unwrap().project.id.clone();
    let pasted = |project_id: &str, wait: bool| Command::SkillChips {
        server_id: server.id.clone(),
        project_id: project_id.to_string(),
        account: "claude".into(),
        text: "$polish it, but your $goal is quality. You can use model:claude-code/claude-opus-5-6, \
               model:claude-code/claude-fable-5-2 and model:codex/gpt-6.3-astra. Launch them"
            .into(),
        thread_id: None,
        wait,
        attachments: Vec::new(),
    };
    let chipped = |answer: &Value| -> Vec<String> {
        answer["chips"].as_array().unwrap().iter().map(|chip| chip["name"].as_str().unwrap().to_string()).collect()
    };
    let models = ["claude-opus-5-6", "claude-fable-5-2", "gpt-6.3-astra"];
    let at_once = client.ask(pasted(&docs_project, false)).await.unwrap();
    assert_eq!((chipped(&at_once), &at_once["waiting"]), (models.map(String::from).to_vec(), &Value::Bool(true)));
    let whole = client.ask(pasted(&docs_project, true)).await.unwrap();
    assert_eq!(chipped(&whole).len(), 4, "{whole}");
    assert!(chipped(&whole).contains(&"polish".to_string()), "{whole}");
    let heard = client.ask(pasted(&docs_project, false)).await.unwrap();
    assert_eq!((chipped(&heard), heard["waiting"].as_bool().unwrap_or_default()), (chipped(&whole), false));
    let refused = client.ask(pasted("never-heard", true)).await.unwrap();
    assert_eq!(chipped(&refused), models, "only the skill is missing when the server can't list them");
    let remove = Request::RemoveProject { project_id: docs_project };
    client.ask(Command::Request { server_id: server.id.clone(), request: remove }).await.unwrap();

    let remove = Request::RemoveProject { project_id: new_project.clone() };
    client.ask(Command::Request { server_id: server.id.clone(), request: remove }).await.unwrap();
    client.until("the new project is gone", |client| client.projects.len() == 1).await;

    client.handle.stop();
    server_endpoint.close().await;
    let mut reopened = Client::start(&client_data, &auth.base, server_port);
    reopened.until("the cached thread is listed", |client| client.threads.contains_key(&thread_id)).await;
    let menu = tokio::time::timeout(Duration::from_secs(5), reopened.ask(menu())).await;
    let menu = menu.expect("the menu doesn't wait for the server").unwrap();
    assert_eq!(offered(menu), names, "the skills are offered without the server");
    let unheard = tokio::time::timeout(Duration::from_secs(5), reopened.ask(pasted("never-heard", false))).await;
    let unheard = unheard.expect("the chips don't wait for a server out of reach").unwrap();
    assert_eq!(chipped(&unheard), models, "only the skill is missing without the server");
    assert!(reopened.account.signed_in);
    assert_eq!(reopened.servers[0].name, "build-box");
    assert_eq!(reopened.projects.len(), 1);
    assert!(reopened.projects[0].icon_path.is_some(), "the icon is shown from the cache, without the server");
    reopened.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    reopened.until("the cached rows are shown", |client| client.rows.len() == before.len()).await;
    assert!(!reopened.live, "rows from the cache are not news");
    reopened
        .ask(Command::Highlight {
            thread_id: thread_id.clone(),
            row_ids: before.iter().map(|row| row.id.clone()).collect(),
        })
        .await
        .unwrap();
    reopened.until("the code is highlighted again", |client| client.rows == before).await;
    reopened.ask(Command::OpenThread { server_id: server.id.clone(), thread_id: unopened }).await.unwrap();
    assert_eq!(kinds(&reopened), ["user", "fold", "prose", "code", "prose", "code", "prose", "turn_end"]);

    // The image is here without the server, until the copies on this device are cleared.
    assert_eq!(reopened.ask(find()).await.unwrap()["path"], fetched.as_str());
    reopened.ask(Command::ClearMedia).await.unwrap();
    assert_eq!(reopened.ask(Command::Storage).await.unwrap()["media_bytes"], 0);
    assert!(reopened.ask(find()).await.is_err());

    // Signing out makes the device a stranger and empties the client.
    let old_key = reopened.account.device_key.clone();
    reopened.ask(Command::SignOut).await.unwrap();
    reopened.until("the client is signed out", |client| !client.account.signed_in && client.threads.is_empty()).await;
    assert_ne!(reopened.account.device_key, old_key);
    assert!(reopened.servers.is_empty());
}

/// How far `server`'s own log goes, and its copy of `origin`'s.
async fn logs(client: &mut Client, server: &str, origin: &str) -> (u64, Option<u64>) {
    let asked = client.ask(Command::Request { server_id: server.to_string(), request: Request::Watermarks }).await;
    let answer = asked.unwrap();
    let copy = answer["copies"].as_array().unwrap().iter().find(|copy| copy["origin"] == origin);
    (answer["own"]["change"].as_u64().unwrap(), copy.and_then(|copy| copy["change"].as_u64()))
}

#[sqlx::test]
async fn a_removed_servers_threads_stay_readable_from_the_copies_until_it_is_deleted_completely(db: PgPool) {
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let mut servers = Vec::new();
    for name in ["build-box", "spare-box"] {
        let data = DataDir::new(Some(folder.path().join(name))).unwrap();
        let key = data.device_key().unwrap();
        let endpoint = bind(&key, &options).await.unwrap();
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        servers.push((name, data, key, endpoint, port));
    }
    let addresses = servers.iter().map(|(_, _, key, _, port)| (key.public(), format!("127.0.0.1:{port}"))).collect();
    let mut client = Client::dialing(&folder.path().join("app"), &auth.base, None, addresses);
    client.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    client.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    client.ask(Command::WatchServers { on: true }).await.unwrap();
    for (name, data, key, endpoint, _) in &servers {
        let token = client.ask(Command::CreateEnrollToken).await.unwrap();
        let setup_options = setup::Options {
            token: Some(token["token"].as_str().unwrap().to_string()),
            auth_url: auth.base.clone(),
            name: Some(name.to_string()),
            assume_defaults: true,
            install_nothing: true,
            skip_service: true,
        };
        setup::setup(data, setup_options).await.unwrap();
        run_server(data, endpoint.clone(), DeviceKey::from_bytes(key.to_bytes())).await;
    }
    client
        .until("both servers are connected", |client| {
            client.servers.len() == 2 && client.servers.iter().all(|server| server.state == State::Connected)
        })
        .await;
    let (build, spare) = (servers[0].2.public(), servers[1].2.public());

    // A thread runs on the first server.
    let project_folder = folder.path().join("api");
    std::fs::create_dir_all(&project_folder).unwrap();
    let add = Request::AddProject { path: project_folder.to_string_lossy().into_owned() };
    client.ask(Command::Request { server_id: build.clone(), request: add }).await.unwrap();
    client
        .until("the project is listed", |client| client.projects_of.get(&build).is_some_and(|all| all.len() == 2))
        .await;
    let project_id =
        client.projects_of[&build].iter().find(|view| !view.project.no_project).unwrap().project.id.clone();
    let new_thread = |project_id: String| NewThread {
        id: None,
        project_id,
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
    let send = Command::Send {
        server_id: build.clone(),
        thread_id: None,
        new_thread: Some(new_thread(project_id)),
        text: "Add a rate limiter to the API".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let thread_id = client.ask(send).await.unwrap()["thread_id"].as_str().unwrap().to_string();
    client.ask(Command::OpenThread { server_id: build.clone(), thread_id: thread_id.clone() }).await.unwrap();
    client.until("the turn has ended", Client::turn_ended).await;
    client.until("the thread is at rest", |client| !client.threads[&thread_id].thread.running).await;
    let finished = kinds(&client).iter().map(|kind| kind.to_string()).collect::<Vec<_>>();
    client.ask(Command::CloseThread { thread_id: thread_id.clone() }).await.unwrap();

    // The client copies it to the other server by itself.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (own, _) = logs(&mut client, &build, &build).await;
        let (_, copy) = logs(&mut client, &spare, &build).await;
        if copy == Some(own) {
            break;
        }
        assert!(Instant::now() < deadline, "the thread wasn't copied: {own} and {copy:?}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // Removed, the server's thread is still there, read from the copy.
    client.ask(Command::RemoveServer { server_id: build.clone() }).await.unwrap();
    client
        .until("the server shows as removed", |client| {
            client.servers.iter().any(|server| server.id == build && server.removed)
        })
        .await;
    assert_eq!(client.threads[&thread_id].server_id, build);
    client.ask(Command::OpenThread { server_id: build.clone(), thread_id: thread_id.clone() }).await.unwrap();
    let expected: Vec<&str> = finished.iter().map(String::as_str).collect();
    client.until("the thread opens from the copy", |client| kinds(client) == expected).await;
    let more = Command::Send {
        server_id: build.clone(),
        thread_id: Some(thread_id.clone()),
        new_thread: None,
        text: "Go on".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let refused =
        "“build-bo” is unlinked, so its threads are read-only. You can delete “build-bo” in settings to remove them.";
    assert_eq!(client.ask(more).await.unwrap_err(), refused);

    // The search finds it on the server that keeps its copy.
    client.handle.send(0, Command::SearchThreads { query: "rate limiter".into() });
    client.until("the search is answered", |client| !client.search.1 && !client.search.2.is_empty()).await;
    assert_eq!(client.search.2[0].server_id, build);
    assert_eq!(client.search.2[0].thread_id, thread_id);

    // It goes on on the other server, with what happened in it.
    let no_project = client.projects_of[&spare].iter().find(|view| view.project.no_project).unwrap().project.id.clone();
    let from = motile_protocol::wire::CopiedThread { origin: build.clone(), thread_id: thread_id.clone() };
    let send = Command::Send {
        server_id: spare.clone(),
        thread_id: None,
        new_thread: Some(NewThread { from: Some(from), ..new_thread(no_project) }),
        text: "Now test it".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let continued = client.ask(send).await.unwrap()["thread_id"].as_str().unwrap().to_string();
    client.ask(Command::OpenThread { server_id: spare.clone(), thread_id: continued.clone() }).await.unwrap();
    client.until("the continued turn has ended", Client::turn_ended).await;
    let users = client.rows.iter().filter(|row| matches!(row.kind, RowKind::User { .. })).count();
    assert_eq!(users, 2);
    assert_eq!(client.threads[&continued].thread.title, client.threads[&thread_id].thread.title);

    // Deleted completely, it is gone from the client.
    client.ask(Command::DeleteServerCompletely { server_id: build.clone() }).await.unwrap();
    client
        .until("the server and its thread are gone", |client| {
            client.servers.iter().all(|server| server.id != build) && !client.threads.contains_key(&thread_id)
        })
        .await;
    assert!(client.threads.contains_key(&continued));
}

/// Adds `turns` long turns to the thread in the server's store, each a message, tool calls with
/// long output, a reply and an end, and says where the message of each is.
fn lengthen(store: &Store, thread_id: &str, turns: u64) -> Vec<u64> {
    let kept = store.items_since(thread_id, 0).unwrap();
    let mut seq = kept.iter().map(|item| item.seq).max().unwrap() + 1;
    let rev = kept.iter().map(|item| item.rev).max().unwrap() + 1;
    let mut messages = Vec::new();
    for turn in 0..turns {
        messages.push(seq);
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
            kinds.push(ItemKind::Tool {
                call: ToolCall {
                    id: format!("call-{turn}-{call}"),
                    name: "Bash".into(),
                    input: serde_json::json!({ "command": "cat notes.txt" }).to_string(),
                    output: Some("line of output\n".repeat(1500)),
                    status: ToolStatus::Succeeded,
                    agent: None,
                    decided_by: Actor::Unknown,
                    cut: false,
                    exit_code: None,
                },
            });
        }
        kinds.push(ItemKind::Assistant { text: "Done.".into() });
        kinds.push(ItemKind::TurnEnd { summary: TurnSummary::default() });
        for kind in kinds {
            let (id, media, ui) = (format!("long-{seq}"), Vec::new(), Default::default());
            let item = Item {
                id,
                seq,
                rev: rev + seq,
                created_at: 0.0,
                media,
                files: Vec::new(),
                parent: None,
                actor: Default::default(),
                highlights: Vec::new(),
                ui,
                kind,
            };
            store.save_item(thread_id, &item).unwrap();
            seq += 1;
        }
    }
    messages
}

fn messages(client: &Client) -> Vec<String> {
    let texts = client.rows.iter().filter_map(|row| match &row.kind {
        RowKind::User { text, .. } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

fn gap(client: &Client) -> Option<String> {
    client.rows.iter().find(|row| matches!(row.kind, RowKind::Gap)).map(|row| row.id.clone())
}

#[sqlx::test]
async fn a_long_thread_opens_on_a_new_device_with_its_last_turns_and_the_rest_as_it_is_reached(db: PgPool) {
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let server_data = DataDir::new(Some(folder.path().join("server"))).unwrap();
    let server_key = server_data.device_key().unwrap();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let endpoint = bind(&server_key, &options).await.unwrap();
    let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();

    let mut first = Client::start(&folder.path().join("first"), &auth.base, port);
    first.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    first.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    first.ask(Command::WatchServers { on: true }).await.unwrap();
    let token = first.ask(Command::CreateEnrollToken).await.unwrap();
    let setup_options = setup::Options {
        token: Some(token["token"].as_str().unwrap().to_string()),
        auth_url: auth.base.clone(),
        name: Some("build-box".into()),
        assume_defaults: true,
        install_nothing: true,
        skip_service: true,
    };
    setup::setup(&server_data, setup_options).await.unwrap();
    run_server(&server_data, endpoint.clone(), server_data.device_key().unwrap()).await;
    first.until("the server is connected", Client::connected).await;
    let server_id = first.servers[0].id.clone();
    let project_folder = folder.path().join("api");
    std::fs::create_dir_all(&project_folder).unwrap();
    let add = Request::AddProject { path: project_folder.to_string_lossy().into_owned() };
    first.ask(Command::Request { server_id: server_id.clone(), request: add }).await.unwrap();
    first.until("the project is listed", |client| client.projects.len() == 1).await;
    let new_thread = NewThread {
        id: None,
        project_id: first.projects[0].project.id.clone(),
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
    let send = Command::Send {
        server_id: server_id.clone(),
        thread_id: None,
        new_thread: Some(new_thread),
        text: "Add a rate limiter to the API".into(),
        attachments: Vec::new(),
        now: false,
        shown: serde_json::Value::Null,
        side_chat_of: None,
    };
    let thread_id = first.ask(send).await.unwrap()["thread_id"].as_str().unwrap().to_string();
    first
        .until("the thread is at rest", |client| {
            client
                .threads
                .get(&thread_id)
                .is_some_and(|view| !view.thread.running && view.thread.turn_ended_at.is_some())
        })
        .await;
    let turns = 120;
    let starts = lengthen(&Store::open(&server_data.database()).unwrap(), &thread_id, turns);

    // Another device has no copy: it opens with the last turns, and earlier ones are there to load.
    let mut second = Client::start(&folder.path().join("second"), &auth.base, port);
    second.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    second.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    second.until("the server is connected", Client::connected).await;
    second.until("the thread is listed", |client| client.threads.contains_key(&thread_id)).await;
    second.ask(Command::OpenThread { server_id: server_id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    second.until("the last turns are shown", |client| client.live && client.earlier).await;
    let shown = messages(&second);
    assert!(!shown.is_empty() && shown.len() < 20, "{} messages at first", shown.len());
    assert_eq!(shown.last().map(String::as_str), Some("Turn 119"));

    // A tool call comes with the start of its output, and whole once its row opens.
    let fold =
        second.rows.iter().rfind(|row| matches!(row.kind, RowKind::Fold { open: false, .. })).unwrap().id.clone();
    second.ask(Command::ToggleRow { thread_id: thread_id.clone(), row_id: fold }).await.unwrap();
    second
        .until("the fold opens", |client| client.rows.iter().any(|row| matches!(row.kind, RowKind::Group { .. })))
        .await;
    let group = second.rows.iter().rfind(|row| matches!(row.kind, RowKind::Group { .. })).unwrap().id.clone();
    second.ask(Command::ToggleRow { thread_id: thread_id.clone(), row_id: group }).await.unwrap();
    let cut = |client: &Client| {
        client.rows.iter().rev().find_map(|row| match &row.kind {
            RowKind::Tool { tool } => {
                Some((row.item.clone(), tool.cut, tool.parts.iter().map(|part| part.text.len()).sum::<usize>()))
            }
            _ => None,
        })
    };
    second.until("the group opens", |client| cut(client).is_some()).await;
    let (item_id, was_cut, length) = cut(&second).unwrap();
    assert!(was_cut && length < 1000, "the call came with {length} bytes of output");
    second.ask(Command::LoadToolCall { thread_id: thread_id.clone(), item_id: item_id.clone() }).await.unwrap();
    second
        .until("the call is whole", |client| {
            cut(client).is_some_and(|(id, cut, length)| id == item_id && !cut && length > 10_000)
        })
        .await;

    // The turns before come from the server as they are scrolled to.
    second.ask(Command::LoadEarlier { thread_id: thread_id.clone() }).await.unwrap();
    assert_eq!(second.answered_after.as_ref(), Some(&thread_id));
    assert!(messages(&second).len() > shown.len());

    // A message far back opens with the turns around it, and a gap to the ones loaded.
    let far = format!("long-{}", starts[3]);
    let find = Command::Find { thread_id: thread_id.clone(), query: "Turn 3".into(), from: None, item_id: Some(far) };
    second.ask(find).await.unwrap();
    let reached = |client: &Client| messages(client).contains(&"Turn 3".to_string()) && gap(client).is_some();
    second.until("the message far back is here, with a gap below", reached).await;
    assert!(!messages(&second).contains(&"Turn 60".to_string()));

    // Left there, the thread opens there again after the client quits, at once and past the gap.
    let user_row = |client: &Client, wanted: &str| {
        let row = client.rows.iter().find(|row| matches!(&row.kind, RowKind::User { text, .. } if text == wanted));
        row.map(|row| row.id.clone())
    };
    let place = ScrollAt { row_id: user_row(&second, "Turn 3").unwrap(), delta: 12.0 };
    let keep = Command::KeepPlace { thread_id: thread_id.clone(), agent_id: None, at: Some(place.clone()) };
    second.ask(keep).await.unwrap();
    second.handle.stop();
    let mut second = Client::start(&folder.path().join("second"), &auth.base, port);
    second.until("the cached thread is listed", |client| client.threads.contains_key(&thread_id)).await;
    second.ask(Command::OpenThread { server_id: server_id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    assert_eq!(second.at, Some(place));
    assert!(gap(&second).is_some() && user_row(&second, "Turn 119").is_some());
    second.until("the server is connected", Client::connected).await;
    second.until("the thread has caught up", |client| client.live).await;

    let first = "Add a rate limiter to the API".to_string();
    second.ask(Command::LoadStart { thread_id: thread_id.clone() }).await.unwrap();
    assert!(!second.earlier && second.answered_after.as_ref() == Some(&thread_id));

    while let Some(row_id) = gap(&second) {
        second.ask(Command::LoadGap { thread_id: thread_id.clone(), row_id: row_id.clone() }).await.unwrap();
        second.until("the gap shrinks", |client| gap(client) != Some(row_id.clone())).await;
    }
    let wanted: Vec<String> = std::iter::once(first).chain((0..turns).map(|turn| format!("Turn {turn}"))).collect();
    assert_eq!(messages(&second), wanted);

    // Once the copy has every turn, the way to the top reads them from it.
    second.ask(Command::TrimEarlier { thread_id: thread_id.clone(), keep_rows: 10 }).await.unwrap();
    assert!(second.earlier && messages(&second).len() < wanted.len());
    second.ask(Command::LoadStart { thread_id: thread_id.clone() }).await.unwrap();
    assert!(!second.earlier && second.answered_after.as_ref() == Some(&thread_id));
    assert_eq!(messages(&second), wanted);

    // A message far back that the copy has comes with the turns around it alone, and those between
    // come from the copy as the gap is reached.
    second.ask(Command::TrimEarlier { thread_id: thread_id.clone(), keep_rows: 10 }).await.unwrap();
    let far = format!("long-{}", starts[3]);
    let reveal = Command::RevealRow {
        thread_id: thread_id.clone(),
        item_id: far.clone(),
        row_id: format!("{far}/0"),
        media: None,
    };
    second.ask(reveal).await.unwrap();
    second.until("the message far back is here, with a gap below", reached).await;
    assert!(!messages(&second).contains(&"Turn 60".to_string()));
    while let Some(row_id) = gap(&second) {
        second.ask(Command::LoadGap { thread_id: thread_id.clone(), row_id: row_id.clone() }).await.unwrap();
        second.until("the gap shrinks", |client| gap(client) != Some(row_id.clone())).await;
    }
    assert_eq!(messages(&second), wanted);

    // A device with only the last turns goes to the top with the first page alone, and a gap to them.
    let mut third = Client::start(&folder.path().join("third"), &auth.base, port);
    third.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    third.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    third.until("the server is connected", Client::connected).await;
    third.until("the thread is listed", |client| client.threads.contains_key(&thread_id)).await;
    third.ask(Command::OpenThread { server_id: server_id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    third.until("the last turns are shown", |client| client.live && client.earlier).await;
    third.ask(Command::LoadStart { thread_id: thread_id.clone() }).await.unwrap();
    assert!(!third.earlier && gap(&third).is_some());
    assert_eq!(third.answered_after.as_ref(), Some(&thread_id));
    let shown = messages(&third);
    assert_eq!(shown.first().map(String::as_str), Some("Add a rate limiter to the API"));
    assert_eq!(shown.last().map(String::as_str), Some("Turn 119"));
    assert!(!shown.contains(&"Turn 60".to_string()));

    // The way to the top is the last word over a message whose turns are still on their way from the server.
    let between = format!("long-{}", starts[60]);
    let reveal = Command::RevealRow {
        thread_id: thread_id.clone(),
        item_id: between.clone(),
        row_id: format!("{between}/0"),
        media: None,
    };
    third.handle.send(u64::MAX, reveal);
    third.ask(Command::LoadStart { thread_id: thread_id.clone() }).await.unwrap();
    third.until("the turns between are here", |client| messages(client).contains(&"Turn 60".to_string())).await;
    third.ask(Command::LoadStart { thread_id: thread_id.clone() }).await.unwrap();
    assert_eq!(third.revealed, None);

    // A message after more of its turn than a page holds comes all the same, a page after the other.
    let store = Store::open(&server_data.database()).unwrap();
    let answer = format!("long-{}", lengthen_turn(&store, &thread_id, 200) + 201);
    lengthen(&store, &thread_id, 30);
    let mut fourth = Client::start(&folder.path().join("fourth"), &auth.base, port);
    fourth.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    fourth.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    fourth.until("the server is connected", Client::connected).await;
    fourth.until("the thread is listed", |client| client.threads.contains_key(&thread_id)).await;
    fourth.ask(Command::OpenThread { server_id: server_id.clone(), thread_id: thread_id.clone() }).await.unwrap();
    fourth.until("the last turns are shown", |client| client.live && client.earlier).await;
    assert!(!fourth.rows.iter().any(|row| row.item == answer));
    let reveal = Command::RevealRow {
        thread_id: thread_id.clone(),
        item_id: answer.clone(),
        row_id: format!("{answer}/0"),
        media: None,
    };
    fourth.ask(reveal).await.unwrap();
    fourth
        .until("the answer after the long turn is here", |client| client.rows.iter().any(|row| row.item == answer))
        .await;
}

/// Adds a turn of `notes` long notes, more than a page of the server's history, before its answer.
/// Returns where it starts.
fn lengthen_turn(store: &Store, thread_id: &str, notes: u64) -> u64 {
    let kept = store.items_since(thread_id, 0).unwrap();
    let start = kept.iter().map(|item| item.seq).max().unwrap() + 1;
    let rev = kept.iter().map(|item| item.rev).max().unwrap() + 1;
    let message = ItemKind::User {
        text: "Read every log".into(),
        attachments: Vec::new(),
        skills: Vec::new(),
        context: None,
        programs: Vec::new(),
        by: Actor::Unknown,
        side_chats: Vec::new(),
    };
    let notes = (0..notes).map(|_| ItemKind::Assistant { text: "A line of the log. ".repeat(500) });
    let answer =
        [ItemKind::Assistant { text: "Read them all.".into() }, ItemKind::TurnEnd { summary: TurnSummary::default() }];
    for (offset, kind) in std::iter::once(message).chain(notes).chain(answer).enumerate() {
        let seq = start + offset as u64;
        let item = Item {
            id: format!("long-{seq}"),
            seq,
            rev: rev + seq,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            highlights: Vec::new(),
            ui: Default::default(),
            kind,
        };
        store.save_item(thread_id, &item).unwrap();
    }
    start
}

#[sqlx::test]
async fn a_server_linked_later_has_the_settings_every_server_has_on_at_once(db: PgPool) {
    let auth = Auth::start(db).await;
    let folder = tempfile::tempdir().unwrap();
    let options = BindOptions { local_only: true, ..BindOptions::default() };
    let mut servers = Vec::new();
    for name in ["first-box", "new-box"] {
        let data = DataDir::new(Some(folder.path().join(name))).unwrap();
        let key = data.device_key().unwrap();
        let endpoint = bind(&key, &options).await.unwrap();
        let port = endpoint.bound_sockets().iter().find(|address| address.is_ipv4()).unwrap().port();
        servers.push((name, data, key, endpoint, port));
    }
    let addresses = servers.iter().map(|(_, _, key, _, port)| (key.public(), format!("127.0.0.1:{port}"))).collect();
    let mut client = Client::dialing(&folder.path().join("app"), &auth.base, None, addresses);
    client.until("the account is known", |client| !client.account.device_key.is_empty()).await;
    client.ask(Command::DevSignIn { email: "ann@example.com".into() }).await.unwrap();
    client.ask(Command::WatchServers { on: true }).await.unwrap();
    for (name, data, key, endpoint, _) in &servers {
        // Every server of the account updates itself before the second is linked: it is given the
        // setting as soon as the client reaches it.
        if *name == "new-box" {
            let all = Command::SetAllServers {
                continue_after_limits: true,
                continue_after_restarts: true,
                pick_account_for_new_threads: true,
                switch_accounts_at_limits: true,
                computer_use: false,
                answer_dialogs: true,
                auto_approve: true,
                auto_update: true,
            };
            client.ask(all).await.unwrap();
        }
        let token = client.ask(Command::CreateEnrollToken).await.unwrap();
        let setup_options = setup::Options {
            token: Some(token["token"].as_str().unwrap().to_string()),
            auth_url: auth.base.clone(),
            name: Some(name.to_string()),
            assume_defaults: true,
            install_nothing: true,
            skip_service: true,
        };
        setup::setup(data, setup_options).await.unwrap();
        run_server(data, endpoint.clone(), DeviceKey::from_bytes(key.to_bytes())).await;
        let id = key.public();
        let connected =
            |client: &Client| client.servers.iter().any(|server| server.id == id && server.state == State::Connected);
        client.until(&format!("{name} is connected"), connected).await;
    }
    let store = Store::open(&servers[1].1.database()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let caught_up = || {
        store.setting("auto_update").as_deref() == Some("true")
            && store.setting("switch_accounts_at_limits").as_deref() == Some("true")
            && store.setting("answer_dialogs").as_deref() == Some("true")
            && store.setting("auto_approve").as_deref() == Some("true")
            && store.setting("all_servers").is_some_and(|kept| kept.contains("\"auto_update\":true"))
    };
    while !caught_up() {
        assert!(Instant::now() < deadline, "the new server doesn't update itself");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Turned off on one server, a setting stays on on the other; turned off for all, it goes off there too.
    let stores: Vec<Store> = servers.iter().map(|(_, data, ..)| Store::open(&data.database()).unwrap()).collect();
    let kept = |name: &str| -> Vec<bool> {
        stores.iter().map(|store| store.setting(name).as_deref() == Some("true")).collect()
    };
    let first = servers[0].2.public();
    client.ask(Command::SetAutoUpdate { server_id: first.clone(), enabled: false }).await.unwrap();
    client.until("one server alone doesn't update itself", |client| !client.all_servers.auto_update).await;
    assert_eq!(kept("auto_update"), [false, true]);
    let all = Command::SetAllServers {
        continue_after_limits: true,
        continue_after_restarts: true,
        pick_account_for_new_threads: true,
        switch_accounts_at_limits: true,
        computer_use: false,
        answer_dialogs: true,
        auto_approve: false,
        auto_update: false,
    };
    client.ask(all).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while kept("auto_approve") != [false, false] {
        assert!(Instant::now() < deadline, "a server still approves by itself");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(kept("auto_update"), [false, true], "only what was on for every server is turned off");
    assert_eq!(kept("answer_dialogs"), [true, true]);
}
