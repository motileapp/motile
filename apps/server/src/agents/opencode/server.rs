//! The `opencode serve` processes, one for each account in use, which every thread of the account
//! shares. Each is reached over HTTP on this machine with a password of its own, and says what its
//! sessions do in one stream of events, which is split among the threads here.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use motile_protocol::wire::Agent;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Notify, mpsc, watch};

use crate::agents::environment::Environment;
use crate::platform::{self, Stop};

/// The first OpenCode whose server Motile speaks to.
const OLDEST: (u64, u64) = (2, 6);
const TOO_OLD: &str = "Motile needs OpenCode 2.6 or later. Update it on the server with `opencode upgrade`.";
const STARTS_WITHIN: Duration = Duration::from_secs(30);
const ANSWERS_WITHIN: Duration = Duration::from_secs(60);
const EXITS_WITHIN: Duration = Duration::from_secs(5);
/// How long a server stays once nothing uses it.
const IDLE_STAYS: Duration = Duration::from_secs(30);
/// How long reading a session's kept events may take: no thread is told anything while one is read.
const READS_WITHIN: Duration = Duration::from_secs(10);
/// How long OpenCode may take to read the settings of a folder it opens.
const OPENS_WITHIN: Duration = Duration::from_secs(10);
/// The stream says something at least every 10 seconds.
const SILENT_FOR: Duration = Duration::from_secs(45);
const RECONNECTS: u32 = 5;
const USERNAME: &str = "opencode";
/// How an event line says that events may have been missed, which is then asked about.
pub const RESYNCED: &str = r#"{"resynced":true}"#;

/// The running servers, by what they were started with.
#[derive(Default)]
pub struct Servers {
    running: Mutex<HashMap<String, Slot>>,
    models_changed: Arc<Notify>,
}

type Slot = Arc<tokio::sync::Mutex<Option<Arc<Server>>>>;

/// Keeps a server running for as long as it is held.
pub struct Lease {
    server: Arc<Server>,
    slot: Slot,
}

impl std::ops::Deref for Lease {
    type Target = Arc<Server>;

    fn deref(&self) -> &Arc<Server> {
        &self.server
    }
}

impl Lease {
    /// The server itself, which this doesn't keep running.
    pub fn clone_server(&self) -> Arc<Server> {
        self.server.clone()
    }

    fn new(server: Arc<Server>, slot: Slot) -> Self {
        server.leases.fetch_add(1, Ordering::SeqCst);
        Self { server, slot }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let used = self.server.uses.fetch_add(1, Ordering::SeqCst) + 1;
        if self.server.leases.fetch_sub(1, Ordering::SeqCst) > 1 {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (server, slot) = (self.server.clone(), self.slot.clone());
        runtime.spawn(async move {
            tokio::time::sleep(IDLE_STAYS).await;
            let mut held = slot.lock().await;
            let unused = server.leases.load(Ordering::SeqCst) == 0 && server.uses.load(Ordering::SeqCst) == used;
            if unused && held.as_ref().is_some_and(|held| Arc::ptr_eq(held, &server)) {
                *held = None;
            }
        });
    }
}

impl Servers {
    /// The server of the account `environment` is for, started when it doesn't run.
    pub async fn lease(&self, environment: &Environment) -> anyhow::Result<Lease> {
        let environment = &environment.fresh();
        let slot = lock(&self.running).entry(key(environment)).or_default().clone();
        let mut held = slot.lock().await;
        if let Some(server) = held.as_ref().filter(|server| !server.is_gone()) {
            return Ok(Lease::new(server.clone(), slot.clone()));
        }
        let server = Server::start(environment, self.models_changed.clone()).await?;
        *held = Some(server.clone());
        Ok(Lease::new(server, slot.clone()))
    }

    /// Waits until an account's models may have changed since this last returned: a provider's can
    /// come seconds after its sign-in.
    pub async fn models_changed(&self) {
        self.models_changed.notified().await;
    }

    /// Stops every server and waits until they have ended.
    pub async fn stop(&self) {
        let slots = lock(&self.running).drain().map(|(_, slot)| slot).collect();
        self.end(slots, |_| true).await;
    }

    /// Stops the servers nothing uses and waits until they have ended.
    pub async fn stop_idle(&self) {
        let slots = lock(&self.running).values().cloned().collect();
        self.end(slots, |server| server.leases.load(Ordering::SeqCst) == 0).await;
    }

    async fn end(&self, slots: Vec<Slot>, ends: impl Fn(&Server) -> bool) {
        let mut ending = Vec::new();
        for slot in slots {
            let Some(server) = slot.lock().await.take_if(|server| ends(server)) else { continue };
            server.closing.send_replace(true);
            ending.push(server.gone.subscribe());
        }
        for mut gone in ending {
            let _ = tokio::time::timeout(EXITS_WITHIN, gone.wait_for(Option::is_some)).await;
        }
    }
}

/// An account whose folder or variables changed, and an OpenCode that was updated, get a server of
/// their own; the one before ends once nothing uses it.
fn key(environment: &Environment) -> String {
    let mut variables: Vec<_> = environment.variables.iter().collect();
    variables.sort();
    let started_with = (environment.executable(Agent::OpenCode), environment.version(Agent::OpenCode), variables);
    hex::encode(Sha256::digest(format!("{started_with:?}")))
}

/// Why a thread ends whose sessions OpenCode can't tell of.
const UNKNOWN: &str = "OpenCode couldn't say what this thread did.";

pub struct Server {
    url: String,
    authorization: String,
    http: reqwest::Client,
    leases: AtomicUsize,
    /// Counts the leases that ended, so that an idle wait knows whether the server was used since.
    uses: AtomicU64,
    routes: Mutex<Routes>,
    threads: AtomicU64,
    models_changed: Arc<Notify>,
    closing: watch::Sender<bool>,
    /// Why the server ended, once it has.
    gone: watch::Sender<Option<String>>,
}

#[derive(Default)]
struct Routes {
    threads: HashMap<u64, Thread>,
    sessions: HashMap<String, Route>,
}

struct Thread {
    lines: mpsc::UnboundedSender<String>,
    /// Its own session, once it is followed.
    root: Option<String>,
    /// The environment of its sessions' shells, which OpenCode keeps only in memory.
    variables: Arc<Value>,
    /// What its sessions were last allowed.
    rules: Option<Arc<Value>>,
}

struct Route {
    thread: u64,
    /// The last of the session's kept events that was passed on.
    seq: Option<u64>,
}

/// What of an event says whose it is.
#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    durable: Option<Durable>,
    #[serde(default)]
    location: Option<Location>,
    #[serde(default)]
    data: Ids,
}

#[derive(Deserialize)]
struct Location {
    directory: String,
}

#[derive(Deserialize)]
struct Durable {
    seq: u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ids {
    #[serde(rename = "sessionID")]
    session: Option<String>,
    #[serde(rename = "parentID")]
    parent: Option<String>,
    form: Option<Owned>,
    info: Option<Owned>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Owned {
    id: Option<Value>,
    #[serde(rename = "sessionID")]
    session: Option<Value>,
}

impl Owned {
    fn session(&self) -> Option<&str> {
        self.session.as_ref()?.as_str()
    }
}

/// An answer: its status and its JSON, `null` when it has none.
pub type Answer = (u16, Value);

impl Server {
    async fn start(environment: &Environment, models_changed: Arc<Notify>) -> anyhow::Result<Arc<Self>> {
        motile_protocol::tls::install();
        let executable = environment.executable(Agent::OpenCode).context("opencode isn't installed on this server.")?;
        if environment.version(Agent::OpenCode).is_some_and(|version| too_old(&version)) {
            bail!("{TOO_OLD}");
        }
        let password = uuid::Uuid::new_v4().simple().to_string() + &uuid::Uuid::new_v4().simple().to_string();
        let mut command = platform::command(executable);
        command
            .args(["serve", "--stdio", "--hostname=127.0.0.1", "--port=0"])
            .current_dir(std::env::temp_dir())
            .env_clear()
            .envs(variables(&environment.variables))
            .env("OPENCODE_PASSWORD", &password)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        platform::lower_child_priority(&mut command);
        let (mut child, group) = platform::spawn_group(&mut command).context("opencode couldn't be started.")?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let said = keep_tail(child.stderr.take());
        let mut lines = BufReader::new(stdout).lines();
        let first = async {
            while let Ok(Some(line)) = lines.next_line().await {
                let listening = serde_json::from_str::<Value>(&line).ok();
                if let Some(url) = listening.as_ref().and_then(|line| line["url"].as_str()) {
                    return Some(url.trim_end_matches('/').to_string());
                }
            }
            None
        };
        let Ok(Some(url)) = tokio::time::timeout(STARTS_WITHIN, first).await else {
            platform::stop_group(group.process_id(), Stop::Kill);
            let said = lock(&said).trim().to_string();
            bail!("{}", if said.is_empty() { "OpenCode didn't start.".to_string() } else { said });
        };
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

        let token = base64::engine::general_purpose::STANDARD.encode(format!("{USERNAME}:{password}"));
        let http = reqwest::Client::builder().no_proxy().connect_timeout(Duration::from_secs(5)).build()?;
        let (closing, closes) = watch::channel(false);
        let server = Arc::new(Self {
            url,
            authorization: format!("Basic {token}"),
            http,
            leases: AtomicUsize::new(0),
            uses: AtomicU64::new(0),
            routes: Mutex::default(),
            threads: AtomicU64::new(0),
            models_changed,
            closing,
            gone: watch::channel(None).0,
        });
        tokio::spawn(watch_over(Arc::downgrade(&server), server.gone.clone(), child, group, stdin, closes, said));

        let (status, info) = server.ask(Method::GET, "/api/info", None).await?;
        if status != 200 || info["version"].as_str().is_none_or(too_old) {
            bail!("{TOO_OLD}");
        }
        let events = server.connect().await?;
        tokio::spawn(read_events(Arc::downgrade(&server), events));
        Ok(server)
    }

    pub fn is_gone(&self) -> bool {
        self.gone.borrow().is_some()
    }

    /// Waits until the server has ended.
    pub async fn ended(&self) {
        let _ = self.gone.subscribe().wait_for(Option::is_some).await;
    }

    /// Asks the server, and once more when the first try didn't get through and asking twice does
    /// no harm.
    pub async fn ask(&self, method: Method, path: &str, body: Option<&Value>) -> anyhow::Result<Answer> {
        let again = method != Method::POST || path.ends_with("/prompt");
        match self.ask_once(method.clone(), path, body).await {
            Err(error) if !self.is_gone() && (again || error.is_connect()) => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(self.ask_once(method, path, body).await?)
            }
            answered => Ok(answered?),
        }
    }

    async fn ask_once(&self, method: Method, path: &str, body: Option<&Value>) -> reqwest::Result<Answer> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.url))
            .header("authorization", &self.authorization)
            .timeout(ANSWERS_WITHIN);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        let text = response.text().await?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// What `path` answers under `data`, or what it was refused with.
    pub async fn get(&self, path: &str) -> anyhow::Result<Value> {
        let (status, mut answer) = self.ask(Method::GET, path, None).await?;
        if status >= 400 {
            bail!(Refused(status, refusal(status, &answer)));
        }
        Ok(answer["data"].take())
    }

    /// Posts `body` to `path`, and answers with what came back or what it was refused with.
    pub async fn post(&self, path: &str, body: &Value) -> anyhow::Result<Value> {
        let (status, answer) = self.ask(Method::POST, path, Some(body)).await?;
        if status >= 400 {
            bail!(Refused(status, refusal(status, &answer)));
        }
        Ok(answer)
    }

    /// Waits until OpenCode has read the settings of a folder, which it opens as it is first asked
    /// about it. Until then it lists no plugins, and only some of the models, agents and skills.
    pub async fn settings_read(&self, at: &str) -> anyhow::Result<()> {
        self.get_filled(&format!("/api/plugin?{at}")).await.map(drop)
    }

    /// What `path` lists, asked again for a while as long as it lists nothing.
    pub async fn get_filled(&self, path: &str) -> anyhow::Result<Value> {
        let deadline = tokio::time::Instant::now() + OPENS_WITHIN;
        loop {
            let listed = self.get(path).await?;
            let empty = listed.is_null() || listed.as_array().is_some_and(Vec::is_empty);
            if !empty || tokio::time::Instant::now() >= deadline {
                return Ok(listed);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Passes on to `lines` what the sessions the thread follows do, until `detach`, or that the
    /// server has ended.
    pub fn attach(&self, lines: mpsc::UnboundedSender<String>, variables: HashMap<String, String>) -> u64 {
        let thread = self.threads.fetch_add(1, Ordering::SeqCst);
        let variables = Arc::new(json!({ "variables": variables }));
        let mut routes = lock(&self.routes);
        if let Some(why) = self.gone.borrow().as_deref() {
            let _ = lines.send(json!({ "gone": why }).to_string());
            return thread;
        }
        routes.threads.insert(thread, Thread { lines, root: None, variables, rules: None });
        thread
    }

    pub fn detach(&self, thread: u64) {
        let mut routes = lock(&self.routes);
        routes.threads.remove(&thread);
        routes.sessions.retain(|_, route| route.thread != thread);
    }

    /// Follows the session and its subagents' from here on, and gives their shells the thread's
    /// environment.
    pub async fn follow(self: &Arc<Self>, thread: u64, root: &str) -> anyhow::Result<()> {
        if let Some(thread) = lock(&self.routes).threads.get_mut(&thread) {
            thread.root = Some(root.to_string());
        }
        for session in self.descendants(root).await? {
            let seq = self.last_seq(&session).await?;
            self.add_route(thread, &session, seq);
            self.give_environment(thread, &session).await?;
        }
        // Those started while the others were read.
        self.follow_new_children(thread, root).await
    }

    /// The sessions the thread follows.
    pub fn followed(&self, thread: u64) -> Vec<String> {
        let routes = lock(&self.routes);
        routes.sessions.iter().filter(|(_, route)| route.thread == thread).map(|(id, _)| id.clone()).collect()
    }

    fn add_route(&self, thread: u64, session: &str, seq: Option<u64>) -> bool {
        let mut routes = lock(&self.routes);
        if !routes.threads.contains_key(&thread) || routes.sessions.contains_key(session) {
            return false;
        }
        routes.sessions.insert(session.to_string(), Route { thread, seq });
        true
    }

    /// Gives a new subagent the thread's rules: they can have changed while OpenCode started it from
    /// the ones before.
    async fn give_rules(&self, thread: u64, session: &str) -> anyhow::Result<()> {
        let current = || lock(&self.routes).threads.get(&thread).and_then(|thread| thread.rules.clone());
        let mut rules = current();
        while let Some(given) = rules {
            let (status, answer) = self.ask(Method::PATCH, &format!("/api/session/{session}"), Some(&given)).await?;
            if status >= 400 {
                bail!(Refused(status, refusal(status, &answer)));
            }
            rules = current().filter(|current| !Arc::ptr_eq(current, &given));
        }
        Ok(())
    }

    async fn give_environment(&self, thread: u64, session: &str) -> anyhow::Result<()> {
        let variables = lock(&self.routes).threads.get(&thread).map(|thread| thread.variables.clone());
        let Some(variables) = variables else { return Ok(()) };
        let path = format!("/api/session/{session}/environment");
        let (status, answer) = self.ask(Method::PUT, &path, Some(&variables)).await?;
        if status >= 400 {
            bail!(Refused(status, refusal(status, &answer)));
        }
        Ok(())
    }

    /// Gives the session and those under it these rules, and answers with what one of them was
    /// refused with, if any was.
    pub async fn allow(&self, thread: u64, root: &str, rules: &[Value]) -> anyhow::Result<Answer> {
        let rules = Arc::new(json!({ "permissions": rules }));
        if let Some(thread) = lock(&self.routes).threads.get_mut(&thread) {
            thread.rules = Some(rules.clone());
        }
        let mut sessions = vec![root.to_string()];
        // Each before those under it are listed, as one it starts from then on has its new rules.
        while let Some(session) = sessions.pop() {
            let session = session.as_str();
            let (status, answer) = self.ask(Method::PATCH, &format!("/api/session/{session}"), Some(&rules)).await?;
            let deleted = status == 404 && session != root;
            if status >= 400 && !deleted {
                return Ok((status, answer));
            }
            sessions.extend(self.children(session).await?);
        }
        Ok((200, Value::Null))
    }

    /// The session and every session under it, itself first.
    pub async fn descendants(&self, root: &str) -> anyhow::Result<Vec<String>> {
        let mut sessions = vec![root.to_string()];
        let mut next = 0;
        while let Some(parent) = sessions.get(next).cloned() {
            next += 1;
            sessions.extend(self.children(&parent).await?);
        }
        Ok(sessions)
    }

    async fn children(&self, parent: &str) -> anyhow::Result<Vec<String>> {
        let children = self.get(&format!("/api/session?parentID={parent}&limit=1000")).await?;
        let children = children.as_array().map(Vec::as_slice).unwrap_or_default();
        Ok(children.iter().filter_map(|child| child["id"].as_str().map(String::from)).collect())
    }

    async fn last_seq(&self, session: &str) -> anyhow::Result<Option<u64>> {
        let (_, seq) = self.log(session, Some(u32::MAX.into())).await?;
        Ok(seq)
    }

    /// The session's kept events after `after`, as they came, and where they end.
    async fn log(&self, session: &str, after: Option<u64>) -> anyhow::Result<(Vec<String>, Option<u64>)> {
        let after = after.map(|after| format!("?after={after}")).unwrap_or_default();
        let request = self
            .http
            .get(format!("{}/api/experimental/session/{session}/log{after}", self.url))
            .header("authorization", &self.authorization)
            .timeout(READS_WITHIN);
        let mut events = Events::new(request.send().await?.error_for_status()?);
        let mut lines = Vec::new();
        while let Some(line) = events.next().await? {
            let synced = serde_json::from_str::<Value>(&line).ok().filter(|event| event["type"] == "log.synced");
            if let Some(synced) = synced {
                return Ok((lines, synced["seq"].as_u64()));
            }
            lines.push(line);
        }
        bail!("The session's log ended early.")
    }

    /// The stream of events, once the server says that it has started.
    async fn connect(&self) -> anyhow::Result<Events> {
        let request = self
            .http
            .get(format!("{}/api/event", self.url))
            .header("authorization", &self.authorization)
            .header("accept", "text/event-stream");
        let opened = async {
            let mut events = Events::new(request.send().await?.error_for_status()?);
            while let Some(line) = events.next().await? {
                if serde_json::from_str::<Envelope>(&line).is_ok_and(|event| event.kind == "server.connected") {
                    return Ok(events);
                }
            }
            bail!("OpenCode's events ended before they started.")
        };
        tokio::time::timeout(Duration::from_secs(15), opened).await.context("OpenCode sent no events.")?
    }

    /// Gives the event to the thread whose session it is of. A subagent's session is its parent's
    /// thread's.
    fn route(self: &Arc<Self>, line: String) {
        let Ok(event) = serde_json::from_str::<Envelope>(&line) else { return };
        if event.kind == "model.updated" {
            // Each folder it opens says it too. The account's are asked for outside them all.
            if event.location.is_none_or(|at| super::account::is_nowhere(&at.directory)) {
                self.models_changed.notify_one();
            }
            return;
        }
        let ids = &event.data;
        let owner = |owned: &Option<Owned>| owned.as_ref().and_then(Owned::session).map(String::from);
        let Some(session) = ids.session.clone().or_else(|| owner(&ids.form)).or_else(|| owner(&ids.info)) else {
            return;
        };
        if event.kind == "form.created" && session == "global" {
            return self.cancel_form_of_no_session(&event);
        }
        if let Some(parent) = ids.parent.as_ref().filter(|_| event.kind == "session.created") {
            self.follow_child(parent, &session);
        }
        let mut routes = lock(&self.routes);
        let Some(route) = routes.sessions.get_mut(&session) else { return };
        if let Some(durable) = &event.durable {
            if route.seq.is_some_and(|seen| durable.seq <= seen) {
                return;
            }
            route.seq = Some(durable.seq);
        }
        let thread = route.thread;
        if let Some(thread) = routes.threads.get(&thread) {
            let _ = thread.lines.send(line);
        }
    }

    fn follow_child(self: &Arc<Self>, parent: &str, child: &str) {
        let Some(thread) = lock(&self.routes).sessions.get(parent).map(|route| route.thread) else { return };
        if !self.add_route(thread, child, None) {
            return;
        }
        let (server, child) = (self.clone(), child.to_string());
        tokio::spawn(async move {
            let (rules, environment) =
                tokio::join!(server.give_rules(thread, &child), server.give_environment(thread, &child));
            if let Err(error) = environment {
                tracing::warn!("couldn't give a subagent of OpenCode its environment: {error:#}");
            }
            if let Err(error) = rules {
                tracing::warn!("stopping a subagent of OpenCode that couldn't be given its rules: {error:#}");
                let _ = server.ask(Method::POST, &format!("/api/session/{child}/interrupt"), None).await;
            }
        });
    }

    /// A question of an MCP server that belongs to no thread: nobody sees it to answer it.
    fn cancel_form_of_no_session(self: &Arc<Self>, asked: &Envelope) {
        let id = asked.data.form.as_ref().and_then(|form| form.id.as_ref()?.as_str());
        let Some(id) = id else { return };
        // It is of the folder it was asked in.
        let folder = asked.location.as_ref().map(|at| format!("?{}", super::location(&at.directory)));
        let path = format!("/api/session/global/form/{id}{}", folder.unwrap_or_default());
        let server = self.clone();
        tokio::spawn(async move {
            match server.ask(Method::DELETE, &path, None).await {
                Ok((status, _)) if status < 400 => {}
                refused => tracing::warn!("couldn't cancel a question of OpenCode's that has no thread: {refused:?}"),
            }
        });
    }

    /// Passes on what the followed sessions did while the stream was cut: the subagents started
    /// meanwhile, then every kept event. What isn't kept, as a question that waits, is asked about.
    async fn catch_up(self: &Arc<Self>, last_try: bool) -> anyhow::Result<()> {
        let known: Vec<(String, u64)> =
            lock(&self.routes).sessions.iter().map(|(id, route)| (id.clone(), route.thread)).collect();
        for (session, thread) in &known {
            let followed = tokio::time::timeout(READS_WITHIN, self.follow_new_children(*thread, session)).await;
            match followed.context("OpenCode didn't list them in time.").flatten() {
                Err(error) if last_try => {
                    tracing::warn!("couldn't list the subagents of a session of OpenCode's: {error:#}");
                    self.lose(session, UNKNOWN);
                }
                followed => followed?,
            }
        }
        let followed: Vec<(String, Option<u64>)> =
            lock(&self.routes).sessions.iter().map(|(id, route)| (id.clone(), route.seq)).collect();
        for (session, seen) in followed {
            let error = match self.log(&session, seen).await {
                Ok((lines, _)) => {
                    lines.into_iter().for_each(|line| self.route(line));
                    continue;
                }
                Err(error) => error,
            };
            tracing::warn!("couldn't read what a session of OpenCode's did: {error:#}");
            match status_of(&error) {
                Some(..500) if self.is_root(&session) => self.lose(&session, "The session was deleted in OpenCode."),
                Some(..500) => {}
                _ if last_try => self.lose(&session, UNKNOWN),
                _ => return Err(error),
            }
        }
        for thread in lock(&self.routes).threads.values() {
            let _ = thread.lines.send(RESYNCED.to_string());
        }
        Ok(())
    }

    async fn follow_new_children(&self, thread: u64, session: &str) -> anyhow::Result<()> {
        for child in unless_refused(self.descendants(session).await)?.unwrap_or_default() {
            if lock(&self.routes).sessions.contains_key(&child) {
                continue;
            }
            unless_refused(self.give_rules(thread, &child).await)?;
            unless_refused(self.give_environment(thread, &child).await)?;
            self.add_route(thread, &child, None);
        }
        Ok(())
    }

    fn is_root(&self, session: &str) -> bool {
        lock(&self.routes).threads.values().any(|thread| thread.root.as_deref() == Some(session))
    }

    /// Ends the turn of the session's thread, which would wait for the session for good.
    fn lose(&self, session: &str, why: &str) {
        let mut routes = lock(&self.routes);
        let thread = routes.sessions.get(session).map(|route| route.thread);
        if let Some(thread) = thread.and_then(|thread| routes.threads.remove(&thread)) {
            let _ = thread.lines.send(json!({ "gone": why }).to_string());
        }
    }

    /// Stops what the session and its subagents do, and what they left running, until none of it
    /// runs: an agent whose subagent ends is woken by its report. True once all of it rests, seen
    /// twice in a row, as what starts while it is looked at can be missed once.
    pub async fn stop_all_of(&self, root: &str, keeps_unread: bool, within: Duration) -> bool {
        let stopping = async {
            let mut rested = 0;
            while rested < 2 {
                rested = match self.stop_round(root, keeps_unread).await {
                    Ok(true) => rested + 1,
                    _ => 0,
                };
                tokio::time::sleep(Duration::from_millis(if rested == 0 { 100 } else { 20 })).await;
            }
        };
        tokio::time::timeout(within, stopping).await.is_ok()
    }

    /// Asks everything of the session to stop once. True when there was nothing to stop. What
    /// works is asked last, as what waits to be read leaves the inbox for it.
    async fn stop_round(&self, root: &str, keeps_unread: bool) -> anyhow::Result<bool> {
        let mut rested = true;
        let jobs = match self.jobs(root).await {
            // Nothing runs of a session that was deleted.
            Err(error) if status_of(&error) == Some(404) => return Ok(true),
            jobs => jobs?,
        };
        for job in jobs {
            let Some(id) = job["id"].as_str().filter(|_| job["status"] == "running") else { continue };
            rested = false;
            self.ask(Method::POST, &format!("/api/experimental/job/{id}/cancel?quiet=true"), None).await?;
        }
        let sessions = self.descendants(root).await?;
        for session in sessions.iter().filter(|session| !keeps_unread || *session != root) {
            for id in self.inbox(session).await? {
                rested = false;
                self.ask(Method::DELETE, &format!("/api/session/{session}/inbox/{id}"), None).await?;
            }
        }
        let active = self.get("/api/session/active").await?;
        for session in sessions.iter().filter(|session| active.get(session.as_str()).is_some()) {
            rested = false;
            self.ask(Method::POST, &format!("/api/session/{session}/interrupt"), None).await?;
        }
        Ok(rested)
    }

    /// What the session and its subagents have in the background: what runs, and what ended and
    /// hasn't been told to the agent yet.
    pub async fn jobs(&self, root: &str) -> anyhow::Result<Vec<Value>> {
        let jobs = self.get(&format!("/api/experimental/job?sessionID={root}&descendants=true")).await?;
        Ok(jobs.as_array().cloned().unwrap_or_default())
    }

    /// The ids of what the session was given and hasn't read yet.
    pub async fn inbox(&self, session: &str) -> anyhow::Result<Vec<String>> {
        let items = self.get(&format!("/api/session/{session}/inbox")).await?;
        let items = items.as_array().map(Vec::as_slice).unwrap_or_default();
        Ok(items.iter().filter_map(|item| item["id"].as_str().map(String::from)).collect())
    }

    /// Every thread is told, and finds the server ended once it is: one that saw it still running
    /// would try to stop its sessions.
    fn end(&self, why: String) {
        let mut routes = lock(&self.routes);
        let line = json!({ "gone": why }).to_string();
        self.gone.send_replace(Some(why));
        for thread in std::mem::take(&mut routes.threads).into_values() {
            let _ = thread.lines.send(line.clone());
        }
    }
}

/// Waits for the process to end, or ends it once nothing holds the server any more: it exits by
/// itself when its stdin closes.
async fn watch_over(
    server: Weak<Server>,
    gone: watch::Sender<Option<String>>,
    mut child: Child,
    group: platform::Group,
    stdin: ChildStdin,
    mut closes: watch::Receiver<bool>,
    said: Arc<Mutex<String>>,
) {
    let ended_itself = tokio::select! {
        _ = child.wait() => true,
        _ = closes.wait_for(|closing| *closing) => false,
    };
    drop(stdin);
    if !ended_itself && tokio::time::timeout(EXITS_WITHIN, child.wait()).await.is_err() {
        platform::stop_group(group.process_id(), Stop::Kill);
        let _ = child.wait().await;
    }
    let said = lock(&said).trim().to_string();
    let why = match said.lines().last().filter(|_| ended_itself) {
        Some(last) => format!("OpenCode stopped: {last}"),
        None => "OpenCode stopped.".to_string(),
    };
    match server.upgrade() {
        Some(server) => server.end(why),
        None => {
            gone.send_replace(Some(why));
        }
    }
}

/// Reads the events until the server ends, connecting again when the stream breaks or goes silent.
async fn read_events(server: Weak<Server>, mut events: Events) {
    loop {
        while let Ok(Some(line)) = events.next().await {
            let Some(server) = server.upgrade() else { return };
            server.route(line);
        }
        let Some(connected) = reconnect(&server).await else { return };
        events = connected;
    }
}

/// `None` when the server is gone, or can't be reached any more and is ended for it.
async fn reconnect(server: &Weak<Server>) -> Option<Events> {
    for attempt in 0..RECONNECTS {
        tokio::time::sleep(Duration::from_millis(200) * attempt * attempt).await;
        let server = server.upgrade().filter(|server| !server.is_gone())?;
        let connected = async {
            let events = server.connect().await?;
            server.catch_up(attempt + 1 == RECONNECTS).await?;
            anyhow::Ok(events)
        };
        match connected.await {
            Ok(events) => return Some(events),
            Err(error) => tracing::warn!("couldn't read OpenCode's events again: {error:#}"),
        }
    }
    if let Some(server) = server.upgrade() {
        server.closing.send_replace(true);
    }
    None
}

/// The events of a `text/event-stream`, each on one line.
struct Events {
    response: reqwest::Response,
    read: Vec<u8>,
    taken: usize,
}

impl Events {
    fn new(response: reqwest::Response) -> Self {
        Self { response, read: Vec::new(), taken: 0 }
    }

    async fn next(&mut self) -> anyhow::Result<Option<String>> {
        loop {
            while let Some(end) = self.read[self.taken..].iter().position(|byte| *byte == b'\n') {
                let line = String::from_utf8_lossy(&self.read[self.taken..self.taken + end]).into_owned();
                self.taken += end + 1;
                if let Some(event) = line.trim_end().strip_prefix("data:") {
                    return Ok(Some(event.trim_start().to_string()));
                }
            }
            self.read.drain(..self.taken);
            self.taken = 0;
            // Its heartbeats are comments, which are no events but show that the stream lives.
            let read = tokio::time::timeout(SILENT_FOR, self.response.chunk()).await;
            let Some(chunk) = read.context("OpenCode's events went silent.")?? else { return Ok(None) };
            self.read.extend_from_slice(&chunk);
        }
    }
}

/// What OpenCode answered a request with that it didn't take.
#[derive(Debug)]
struct Refused(u16, String);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.1)
    }
}

impl std::error::Error for Refused {}

/// The status OpenCode answered with, when it answered.
fn status_of(error: &anyhow::Error) -> Option<u16> {
    match error.downcast_ref::<Refused>() {
        Some(Refused(status, _)) => Some(*status),
        None => error.downcast_ref::<reqwest::Error>()?.status().map(|status| status.as_u16()),
    }
}

/// What came back, or nothing when OpenCode refused it, as for a session that was deleted: one of
/// them must not end the server for all the others. What didn't get through whole, or what OpenCode
/// failed at, is to be asked again.
fn unless_refused<T>(answered: anyhow::Result<T>) -> anyhow::Result<Option<T>> {
    match answered {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if status_of(&error).is_some_and(|status| status < 500) => {
            tracing::warn!("couldn't catch up with a session of OpenCode's: {error:#}");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The last of what the process writes to its stderr.
fn keep_tail(stderr: Option<tokio::process::ChildStderr>) -> Arc<Mutex<String>> {
    const KEPT: usize = 4000;
    let said = Arc::new(Mutex::new(String::new()));
    let Some(mut stderr) = stderr else { return said };
    let kept = said.clone();
    tokio::spawn(async move {
        let mut buffer = [0; 2048];
        while let Ok(read @ 1..) = stderr.read(&mut buffer).await {
            let mut kept = lock(&kept);
            kept.push_str(&String::from_utf8_lossy(&buffer[..read]));
            let mut start = kept.len().saturating_sub(KEPT);
            while !kept.is_char_boundary(start) {
                start += 1;
            }
            kept.drain(..start);
        }
    });
    said
}

/// The server's environment: the account's, without what OpenCode's own programs set for
/// themselves, and with the automations off, which the user's own OpenCode runs.
fn variables(account: &HashMap<String, String>) -> HashMap<String, String> {
    const DROPPED: [&str; 5] = [
        "OPENCODE_SERVER_PASSWORD",
        "OPENCODE_SERVER_USERNAME",
        "OPENCODE_PTY_HANDOFF",
        "OPENCODE_FLAGS",
        "OPENCODE_SESSION_ID",
    ];
    const CONFIG: &str = "OPENCODE_CONFIG_CONTENT";
    let mut variables = account.clone();
    variables.retain(|name, _| !DROPPED.contains(&name.as_str()));
    // One that doesn't parse is one OpenCode leaves out too.
    let inline = variables.get(CONFIG).filter(|config| !config.trim().is_empty());
    let config = inline.map(|config| parsed(config, &variables));
    if config == Some(None) {
        tracing::warn!("{CONFIG} isn't JSON, and is left out");
    }
    let mut config = config.flatten().unwrap_or_else(|| json!({}));
    config["automations"] = json!(false);
    variables.insert(CONFIG.to_string(), config.to_string());
    variables.insert("OPENCODE_DISABLE_AUTOUPDATE".to_string(), "1".to_string());
    variables
}

/// An inline config as OpenCode reads it: with the values of its `{env:NAME}`, as they are or, where
/// that breaks the JSON, escaped.
fn parsed(config: &str, environment: &HashMap<String, String>) -> Option<Value> {
    let filled = |escaped: bool| {
        let mut filled = String::new();
        let mut rest = config;
        while let Some((before, (name, after))) =
            rest.split_once("{env:").and_then(|(before, after)| Some((before, after.split_once('}')?)))
        {
            let value = environment.get(name).map(String::as_str).unwrap_or_default();
            let quoted = json!(value).to_string();
            filled.extend([before, if escaped { &quoted[1..quoted.len() - 1] } else { value }]);
            rest = after;
        }
        filled + rest
    };
    let parse = |text: String| serde_json::from_str::<Value>(&plain_json(&text)).ok();
    parse(filled(false)).or_else(|| parse(filled(true))).filter(Value::is_object)
}

/// The JSON without the comments and the trailing commas OpenCode takes in its config.
fn plain_json(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut quoted = false;
    while let Some(character) = characters.next() {
        match (character, characters.peek()) {
            ('\\', _) if quoted => {
                plain.push(character);
                plain.extend(characters.next());
                continue;
            }
            ('"', _) => quoted = !quoted,
            ('/', Some('/')) if !quoted => {
                characters.by_ref().find(|next| *next == '\n');
                continue;
            }
            ('/', Some('*')) if !quoted => {
                characters.next();
                let mut before = ' ';
                characters.by_ref().find(|next| std::mem::replace(&mut before, *next) == '*' && *next == '/');
                continue;
            }
            ('}' | ']', _) if !quoted && plain.trim_end().ends_with(',') => {
                plain.truncate(plain.trim_end().len() - 1);
            }
            _ => {}
        }
        plain.push(character);
    }
    plain
}

fn too_old(version: &str) -> bool {
    let mut numbers = version.trim_start_matches('v').split(['.', '-']).map(|part| part.parse::<u64>());
    let (Some(Ok(major)), Some(Ok(minor))) = (numbers.next(), numbers.next()) else { return false };
    (major, minor) < OLDEST
}

/// What an answer that isn't one says went wrong.
pub fn refusal(status: u16, answer: &Value) -> String {
    let said = answer["message"].as_str().or_else(|| answer["error"]["message"].as_str());
    said.map_or_else(|| format!("OpenCode answered with HTTP {status}."), String::from)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_versions_from_2_6_run() {
        for version in ["1.2.10", "2.5.9", "v2.0.0"] {
            assert!(too_old(version), "{version}");
        }
        for version in ["2.6.0", "v2.6.6", "2.10.0", "3.0.0-beta.1", "test"] {
            assert!(!too_old(version), "{version}");
        }
    }

    #[test]
    fn the_server_keeps_the_users_inline_config_and_runs_no_automations() {
        let given = |config: &str| {
            let account = [("OPENCODE_CONFIG_CONTENT", config), ("OPENCODE_SERVER_PASSWORD", "old"), ("HOME", "/h")];
            variables(&account.map(|(name, value)| (name.to_string(), value.to_string())).into())
        };
        let started = given(r#"{"model":"a/b","automations":true}"#);
        let config: Value = serde_json::from_str(&started["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config, json!({"model": "a/b", "automations": false}));
        assert_eq!(started.get("OPENCODE_SERVER_PASSWORD"), None);
        assert_eq!(started["HOME"], "/h");
        let config = |given: HashMap<String, String>| -> Value {
            serde_json::from_str(&given["OPENCODE_CONFIG_CONTENT"]).unwrap()
        };
        let commented =
            "{ // mine\n \"model\": \"a//b\", /* on */ \"automations\": true, \"plugins\": [\"x,]\\\"\",\n ], }";
        assert_eq!(config(given(commented)), json!({"model": "a//b", "automations": false, "plugins": ["x,]\""]}));
        let filled = r#"{"username": "{env:HOME}", "snapshots": {env:HAS}, "model": "{env:NONE}"}"#;
        let account = [("OPENCODE_CONFIG_CONTENT", filled), ("HOME", r"C:\users"), ("HAS", "false")];
        let started = variables(&account.map(|(name, value)| (name.to_string(), value.to_string())).into());
        let expected = json!({"username": r"C:\users", "snapshots": false, "model": "", "automations": false});
        assert_eq!(config(started), expected);
        assert_eq!(config(given("{ broken")), json!({"automations": false}));
    }
}
