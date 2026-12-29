//! The way the agents of the Gateway accounts reach the account's gateway: an HTTP listener on the
//! loopback interface, which each agent calls with the token of its thread, and an iroh connection
//! to the gateway that carries each of its requests on a stream of its own, `GATEWAY_ALPN`. Claude Code
//! calls `/claude` and Codex `/codex`; Codex's WebSockets are bridged message by message. The
//! token never leaves the server: the gateway is told the thread instead. Any thread's agent calls the
//! gateway's MCP servers at `/mcp/<slug>`, which pass on as `Mcp` requests.

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context, bail};
use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message as WebSocketMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_lite::StreamExt;
use iroh::endpoint::{ConnectOptions, Connection, PathEvent, PathEventStream, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use motile_protocol::frame::{read_frame, write_frame, write_frame_packed};
use motile_protocol::gateway_wire::{
    GatewayAccount, GatewayReply, GatewayRequest, MCP_APPROVED, MCP_NEEDS_APPROVAL, WsMessage,
};
use motile_protocol::wire::{Agent, AgentLimits};
use motile_protocol::{GATEWAY_ALPN, GATEWAY_ALPN_PACKED, GATEWAY_ALPN_ZSTD, now};
use tokio::sync::{Mutex, mpsc, watch};

use crate::agent_accounts;
use crate::agents::environment::Environment;
use crate::hub::Hub;
use crate::mcp::Tokens;

/// What the server's own calls, a title or a commit message, are sent to the gateway as.
pub const SERVER_THREAD: &str = "server";
/// What a local app's calls are sent to the gateway as, followed by the app's own thread.
pub const APP_THREAD: &str = "app";
/// Where a local app names its own thread, so that each of its threads keeps its account and cache.
pub const APP_THREAD_HEADER: &str = "x-motile-app-thread";
/// The file a local app reads the way to the gateway from: its port and the apps' token.
pub const WAY_FILE: &str = "way.json";
/// What Codex reads the thread's token from, as `config.toml` says.
pub const CODEX_TOKEN_VARIABLE: &str = "MOTILE_GATEWAY_TOKEN";
pub const CODEX_ACTOR_HEADER: &str = "x-openai-actor-authorization";
/// Long enough for the gateway to use a reset and read the account's limits again.
const RESET_WITHIN: Duration = Duration::from_secs(60);
const NO_GATEWAY: &str = "Your account has no gateway. Add one in Settings, or switch the thread to another account.";
const DIAL_WITHIN: Duration = Duration::from_secs(20);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long a request waits for the gateway's first answer before it asks whether the connection
/// still carries anything. A path can die without the connection closing until its idle timeout.
const SUSPECT_AFTER: Duration = Duration::from_secs(3);
/// How long the gateway has to answer that. A connection that doesn't is closed with every request
/// on it, so this is long enough for a slow path to answer.
const CHECK_WITHIN: Duration = Duration::from_secs(5);
/// How long an agent's MCP request waits for the gateway to come back, as from a restart. Within
/// Claude Code's 60 seconds for an MCP request.
const MCP_WAITS_FOR_GATEWAY: Duration = Duration::from_secs(45);
const MCP_TRIES_AGAIN_AFTER: Duration = Duration::from_secs(2);
const CHUNK: usize = 64 * 1024;
const MAX_MCP_REQUEST: usize = 16 * 1024 * 1024;
/// The most the gateway takes of an HTTP request's body.
const MAX_HTTP_REQUEST: usize = 64 * 1024 * 1024;
/// Fast enough to be lost in the request's time, and still shrinks an agent's JSON several times.
const ZSTD_LEVEL: i32 = 3;
/// What isn't the request's own, or would give the token away.
const NOT_PASSED: [&str; 17] = [
    "host",
    APP_THREAD_HEADER,
    MCP_APPROVED,
    "authorization",
    CODEX_ACTOR_HEADER,
    "x-api-key",
    "connection",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "sec-websocket-key",
    "sec-websocket-version",
    "sec-websocket-extensions",
    "sec-websocket-accept",
];

/// The variables the agent of a Gateway account runs with: where the gateway is, and `token`.
pub fn variables(agent: Agent, port: u16, token: &str) -> Vec<(String, String)> {
    let variables = match agent {
        Agent::Claude => vec![
            ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}/claude")),
            ("ANTHROPIC_AUTH_TOKEN", token.to_string()),
            // A conversation's cache lasts an hour, as it does on a subscription, and not five minutes.
            ("ENABLE_PROMPT_CACHING_1H", "1".to_string()),
        ],
        Agent::Codex => vec![(CODEX_TOKEN_VARIABLE, token.to_string())],
        Agent::Antigravity | Agent::OpenCode => vec![],
    };
    variables.into_iter().map(|(name, value)| (name.to_string(), value)).collect()
}

/// The variable a turn's agent is given its thread's token in.
pub fn token_variable(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "ANTHROPIC_AUTH_TOKEN",
        Agent::Codex => CODEX_TOKEN_VARIABLE,
        Agent::Antigravity | Agent::OpenCode => unreachable!("only Claude Code and Codex have a Gateway account"),
    }
}

/// Has the Gateway account of `agent`, whose folder is in `folder`, follow the user's own settings
/// and skills as they are now, and Codex call the gateway on `port`.
pub fn follow_usual_settings(agent: Agent, folder: &Path, port: u16, environment: &Environment) -> anyhow::Result<()> {
    static FOLLOWING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _following = FOLLOWING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let own = folder.join(agent_accounts::usual_id(agent));
    std::fs::create_dir_all(&own)?;
    agent_accounts::share_settings(agent, &own, environment);
    agent_accounts::share_skills(agent, &own, environment);
    if agent == Agent::Codex {
        write_codex_config(&own, port, &agent_accounts::usual_folder(agent, environment))?;
    }
    Ok(())
}

/// Has Codex in `folder` call the gateway on `port`, over WebSockets where it can, and otherwise
/// go by the `config.toml` of its usual folder, `usual`.
pub fn write_codex_config(folder: &Path, port: u16, usual: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)?;
    let text = match std::fs::read_to_string(usual.join("config.toml")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            agent_accounts::warn_once(format!(
                "Codex's usual config.toml can't be read for the Gateway account: {error}"
            ));
            String::new()
        }
    };
    let mut config = text.parse::<toml_edit::DocumentMut>().unwrap_or_else(|error| {
        agent_accounts::warn_once(format!("Codex's usual config.toml isn't followed by the Gateway account: {error}"));
        toml_edit::DocumentMut::new()
    });
    config["model_provider"] = toml_edit::value("motile");
    let mut provider = toml_edit::Table::new();
    provider["name"] = toml_edit::value("Motile Gateway");
    provider["base_url"] = toml_edit::value(format!("http://127.0.0.1:{port}/codex"));
    provider["env_key"] = toml_edit::value(CODEX_TOKEN_VARIABLE);
    provider["wire_api"] = toml_edit::value("responses");
    provider["supports_websockets"] = toml_edit::value(true);
    if !config.get("model_providers").is_some_and(toml_edit::Item::is_table_like) {
        let mut providers = toml_edit::Table::new();
        providers.set_implicit(true);
        config["model_providers"] = toml_edit::Item::Table(providers);
    }
    config["model_providers"]["motile"] = toml_edit::Item::Table(provider);
    trust_shared_hooks(&mut config, usual, folder);
    let path = folder.join("config.toml");
    let kept = match std::fs::read_to_string(&path) {
        Ok(kept) => Some(kept),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("{} can't be read", path.display())),
    };
    if let Some(own) = kept.as_deref().and_then(|kept| kept.parse::<toml_edit::DocumentMut>().ok()) {
        keep_own_trust(&mut config, &own);
    }
    let text = config.to_string();
    if kept.as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    let mut written = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut written, text.as_bytes())?;
    written.persist(path)?;
    Ok(())
}

/// Keeps the projects and hooks that Codex trusted in the Gateway account's sessions, which it
/// writes into that account's config, where the usual config says nothing of them.
fn keep_own_trust(config: &mut toml_edit::DocumentMut, own: &toml_edit::DocumentMut) {
    for path in [&["projects"][..], &["hooks", "state"]] {
        let Some(own) = path.iter().try_fold(own.as_item(), |item, key| item.get(key)) else { continue };
        let Some(own) = own.as_table_like() else { continue };
        let Some(table) = table_at(config.as_item_mut(), path) else { continue };
        for (key, item) in own.iter() {
            if table.contains_key(key) {
                continue;
            }
            let mut item = item.clone();
            unplace(&mut item);
            table.insert(key, item);
        }
    }
}

/// The table at `path`, made where it is missing, unless something else is in its way.
fn table_at<'a>(mut item: &'a mut toml_edit::Item, path: &[&str]) -> Option<&'a mut dyn toml_edit::TableLike> {
    for key in path {
        let table = item.as_table_like_mut()?;
        if !table.contains_key(key) {
            let mut made = toml_edit::Table::new();
            made.set_implicit(true);
            table.insert(key, toml_edit::Item::Table(made));
        }
        item = table.get_mut(key)?;
    }
    item.as_table_like_mut()
}

/// Lets a table taken from another document be written where it now is, not where it was there.
fn unplace(item: &mut toml_edit::Item) {
    let Some(table) = item.as_table_mut() else { return };
    table.set_position(None);
    for (_, child) in table.iter_mut() {
        unplace(child);
    }
}

/// Codex trusts a hook by the path of the file it read it from, `hooks.json` or `config.toml`, with
/// its folder resolved when `CODEX_HOME` names it, so the trust given in the usual folder goes to the
/// Gateway account's copies.
fn trust_shared_hooks(config: &mut toml_edit::DocumentMut, usual: &Path, own: &Path) {
    let Some(state) = config.get_mut("hooks").and_then(|hooks| hooks.get_mut("state")) else { return };
    let Some(state) = state.as_table_like_mut() else { return };
    let own = dunce::canonicalize(own).unwrap_or_else(|_| own.to_path_buf());
    let usuals = [Some(usual.to_path_buf()), dunce::canonicalize(usual).ok()];
    let moves: Vec<(String, String)> = usuals
        .iter()
        .flatten()
        .flat_map(|usual| ["hooks.json", "config.toml"].map(|file| (usual.join(file), own.join(file))))
        .map(|(from, to)| (from.to_string_lossy().into_owned(), to.to_string_lossy().into_owned()))
        .collect();
    let renamed: Vec<(String, String)> = state
        .iter()
        .filter_map(|(key, _)| {
            moves.iter().find_map(|(from, to)| {
                let rest = key.strip_prefix(from.as_str()).filter(|rest| rest.starts_with(':'))?;
                Some((key.to_string(), format!("{to}{rest}")))
            })
        })
        .collect();
    for (key, renamed) in renamed {
        if let Some(item) = state.remove(&key) {
            state.insert(&renamed, item);
        }
    }
}

/// The connection to the account's gateway, dialled when a request needs it and again when it drops.
pub struct Tunnel {
    endpoint: Endpoint,
    key: watch::Receiver<Option<String>>,
    connection: Mutex<Option<(String, Connection)>>,
    /// The gateway's account each pinned thread goes to.
    pins: std::sync::Mutex<HashMap<String, String>>,
    /// The gateway's account that last answered each thread.
    placed: std::sync::Mutex<HashMap<String, String>>,
    /// When the limit that last refused each thread resets, which Claude Code doesn't say on a
    /// Gateway account.
    limit_resets: std::sync::Mutex<HashMap<String, f64>>,
}

impl Tunnel {
    pub fn new(endpoint: Endpoint, key: watch::Receiver<Option<String>>) -> Arc<Self> {
        Arc::new(Self {
            endpoint,
            key,
            connection: Mutex::default(),
            pins: std::sync::Mutex::default(),
            placed: std::sync::Mutex::default(),
            limit_resets: std::sync::Mutex::default(),
        })
    }

    /// Pins the thread's requests to one of the gateway's accounts, or lets the gateway place them.
    pub fn pin(&self, thread: &str, pin: Option<&str>) {
        let mut pins = self.pins.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match pin {
            Some(pin) => pins.insert(thread.to_string(), pin.to_string()),
            None => pins.remove(thread),
        };
    }

    fn pin_of(&self, thread: &str) -> Option<String> {
        self.pins.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(thread).cloned()
    }

    /// The id of the gateway's account that last answered the thread.
    pub fn placed(&self, thread: &str) -> Option<String> {
        self.placed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(thread).cloned()
    }

    fn answered(&self, thread: &str, account: Option<String>) {
        let Some(account) = account else { return };
        self.placed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(thread.to_string(), account);
    }

    /// When the limit that last refused the thread resets, if it is yet to.
    pub fn take_limit_reset(&self, thread: &str) -> Option<f64> {
        let reset = self.limit_resets.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(thread);
        reset.filter(|at| *at > now())
    }

    fn note_limit(&self, thread: &str, status: u16, headers: &[(String, String)]) {
        if status != 429 {
            return;
        }
        let mut resets = self.limit_resets.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match limit_reset(headers, now()) {
            Some(at) => resets.insert(thread.to_string(), at),
            None => resets.remove(thread),
        };
    }

    /// The gateway's accounts, which the server's agents can be pinned to.
    pub async fn accounts(&self) -> anyhow::Result<Vec<GatewayAccount>> {
        let asked = async {
            match self.ask(&GatewayRequest::Accounts).await? {
                GatewayReply::Accounts { accounts } => Ok(accounts),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(ANSWER_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }

    /// The slugs of the gateway's MCP servers that are on.
    pub async fn mcp_servers(&self) -> anyhow::Result<Vec<String>> {
        let asked = async {
            match self.ask(&GatewayRequest::McpServers).await? {
                GatewayReply::McpServers { mcp_servers } => Ok(mcp_servers),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(ANSWER_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }

    pub fn has_gateway(&self) -> bool {
        self.key.borrow().is_some()
    }

    /// The gateway's answer to a request with nothing more to it.
    async fn ask(&self, request: &GatewayRequest) -> anyhow::Result<GatewayReply> {
        let Opened { connection, mut send, mut recv, .. } = self.open(request).await?;
        send.finish()?;
        reply(&connection, &mut recv).await
    }

    /// A stream to the gateway, which `request` starts.
    async fn open(&self, request: &GatewayRequest) -> anyhow::Result<Opened> {
        let Some(key) = self.key.borrow().clone() else { return Err(Unsent(anyhow::anyhow!(NO_GATEWAY)).into()) };
        let connection = self.connection(&key, None).await.map_err(Unsent::from)?;
        let (connection, (mut send, recv)) = match connection.open_bi().await {
            Ok(stream) => (connection, stream),
            Err(error) => {
                tracing::debug!("the connection to the gateway dropped: {error:#}");
                let connection = self.connection(&key, Some(&connection)).await.map_err(Unsent::from)?;
                let stream = connection.open_bi().await.context("Your gateway hung up.").map_err(Unsent::from)?;
                (connection, stream)
            }
        };
        write_frame(&mut send, request).await?;
        let packs = connection.alpn() == GATEWAY_ALPN_PACKED;
        let compresses = packs || connection.alpn() == GATEWAY_ALPN_ZSTD;
        Ok(Opened { connection, send, recv, compresses, packs })
    }

    /// The connection to the gateway, dialled again when it closed or is `failed`, unless another
    /// request already did.
    async fn connection(&self, key: &str, failed: Option<&Connection>) -> anyhow::Result<Connection> {
        let mut kept = self.connection.lock().await;
        if let Some((kept_key, connection)) = kept.as_ref()
            && failed.is_none_or(|failed| failed.stable_id() != connection.stable_id())
            && kept_key == key
            && connection.close_reason().is_none()
        {
            return Ok(connection.clone());
        }
        let id = EndpointId::from_str(key).context("Your gateway's key isn't one.")?;
        let mut address = EndpointAddr::new(id);
        if let Some(direct) = std::env::var("MOTILE_GATEWAY_ADDR").ok().and_then(|direct| direct.parse().ok()) {
            address = address.with_ip_addr(direct);
        }
        let older = vec![GATEWAY_ALPN_ZSTD.to_vec(), GATEWAY_ALPN.to_vec()];
        let options = ConnectOptions::new().with_additional_alpns(older);
        let connecting = self.endpoint.connect_with_opts(address, GATEWAY_ALPN_PACKED, options);
        let dialled = tokio::time::timeout(DIAL_WITHIN, async { anyhow::Ok(connecting.await?.await?) }).await;
        let connection = dialled.context("Your gateway didn't answer.")?.context("Your gateway can't be reached.")?;
        tokio::spawn(log_paths(connection.path_events()));
        *kept = Some((key.to_string(), connection.clone()));
        Ok(connection)
    }

    /// Spends one of the limit resets of the gateway's account `pinned`, or else of the one a new thread of
    /// `agent` would start on.
    pub async fn use_reset(&self, agent: Agent, pinned: Option<String>, reset: &str) -> anyhow::Result<()> {
        let request = GatewayRequest::UseReset { agent, account: pinned, reset: reset.to_string() };
        let asked = async {
            match self.ask(&request).await? {
                GatewayReply::Ok => Ok(()),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(RESET_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }

    /// The limits of the account a new thread of `agent` would start on, if the gateway has one.
    pub async fn pool(&self, agent: Agent) -> anyhow::Result<Option<AgentLimits>> {
        let asked = async {
            match self.ask(&GatewayRequest::Pool { agent }).await? {
                GatewayReply::Pool { limits } => Ok(limits),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(ANSWER_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }
}

/// A request that failed before it could reach the gateway, so sending it again can't run it twice.
#[derive(Debug)]
struct Unsent(anyhow::Error);

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for Unsent {}

impl From<anyhow::Error> for Unsent {
    fn from(error: anyhow::Error) -> Self {
        Self(error)
    }
}

/// A request's stream to the gateway, on the connection it went out on.
struct Opened {
    connection: Connection,
    send: SendStream,
    recv: RecvStream,
    /// Whether the gateway takes an HTTP request's body compressed with zstd.
    compresses: bool,
    /// Whether the gateway takes a WebSocket's messages packed.
    packs: bool,
}

/// The gateway's first answer on `recv`. While it doesn't come, the connection is asked every
/// `SUSPECT_AFTER` whether it still carries anything; one that doesn't is closed, so that this and
/// every other request on it fail at once and the next ones dial again.
async fn reply(connection: &Connection, recv: &mut RecvStream) -> anyhow::Result<GatewayReply> {
    let reply = read_frame(recv);
    tokio::pin!(reply);
    loop {
        tokio::select! {
            reply = &mut reply => return reply?.context("Your gateway hung up."),
            () = tokio::time::sleep(SUSPECT_AFTER) => {}
        }
        tokio::select! {
            reply = &mut reply => return reply?.context("Your gateway hung up."),
            carries = carries(connection) => if carries { continue },
        }
        tracing::warn!("the connection to the gateway stopped carrying anything, so it is dialled again");
        connection.close(0u32.into(), b"stopped answering");
        bail!("Your gateway stopped answering.");
    }
}

/// Whether the gateway answers a small request on the connection within `CHECK_WITHIN`.
async fn carries(connection: &Connection) -> bool {
    let asked = async {
        let (mut send, mut recv) = connection.open_bi().await?;
        write_frame(&mut send, &GatewayRequest::McpServers).await?;
        send.finish()?;
        anyhow::Ok(read_frame::<_, GatewayReply>(&mut recv).await?.is_some())
    };
    matches!(tokio::time::timeout(CHECK_WITHIN, asked).await, Ok(Ok(true)))
}

/// Says in the log whether the traffic to the gateway goes straight to it or through a relay, each
/// time that changes.
async fn log_paths(mut events: PathEventStream) {
    while let Some(event) = events.next().await {
        let PathEvent::Selected { remote_addr, .. } = event else { continue };
        let path = if remote_addr.is_relay() { "relayed" } else { "direct" };
        tracing::info!(path, "the gateway's traffic path");
    }
}

#[derive(Clone)]
struct Way {
    tunnel: Arc<Tunnel>,
    tokens: Arc<Tokens>,
    /// The token of the server's own calls.
    own: Arc<str>,
    /// The token of local apps' calls, which reach the agents' providers but not the MCP servers.
    app: Arc<str>,
    /// What asks the user to approve a call of an MCP server's tool.
    hub: Weak<Hub>,
}

/// Whose a request is.
#[derive(Debug, PartialEq)]
enum Caller {
    Thread(String),
    /// A local app, with the thread it is sent to the gateway as.
    App(String),
}

/// The caller the request's token is for: a thread `tokens` keeps, the server's own calls for `own`,
/// or a local app for `app`.
fn caller_of(tokens: &Tokens, own: &str, app: &str, headers: &HeaderMap) -> Option<Caller> {
    let header = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    let bearer = header(header::AUTHORIZATION).and_then(|value| value.strip_prefix("Bearer "));
    let token = bearer.or_else(|| header(HeaderName::from_static("x-api-key")))?;
    if token == own {
        return Some(Caller::Thread(SERVER_THREAD.to_string()));
    }
    if token == app {
        return Some(Caller::App(app_thread(header(HeaderName::from_static(APP_THREAD_HEADER)))));
    }
    tokens.thread_of(token).map(Caller::Thread)
}

/// The thread a local app's call is sent as: `app`, or `app:<its own thread>` when it names one.
fn app_thread(named: Option<&str>) -> String {
    let named: String = named
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    match named.is_empty() {
        true => APP_THREAD.to_string(),
        false => format!("{APP_THREAD}:{named}"),
    }
}

/// The apps' token kept in `folder`'s way file, or a new one, written there with `port` for local
/// apps to read. Only the server's user can read the file.
pub fn write_way(folder: &Path, port: u16) -> anyhow::Result<String> {
    let path = folder.join(WAY_FILE);
    let kept = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let token = match kept.as_ref().and_then(|way| way["token"].as_str()) {
        Some(token) if token.len() >= 32 => token.to_string(),
        _ => hex::encode(rand::random::<[u8; 32]>()),
    };
    std::fs::create_dir_all(folder)?;
    let way = serde_json::json!({"port": port, "token": token, "claude": format!("http://127.0.0.1:{port}/claude")});
    let staged = folder.join(format!("{WAY_FILE}.new"));
    std::fs::write(&staged, serde_json::to_vec_pretty(&way)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&staged, &path)?;
    Ok(token)
}

/// Listens on a port of the loopback interface that the system picks, for the threads whose tokens
/// `tokens` keeps, for the server's own calls, made with `own`, and for local apps', whose token is
/// kept in `folder`'s way file with the port.
pub async fn serve(
    tunnel: Arc<Tunnel>,
    tokens: Arc<Tokens>,
    own: String,
    folder: &Path,
    hub: Weak<Hub>,
) -> anyhow::Result<u16> {
    let listener =
        tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.context("The way to the gateway can't listen.")?;
    let port = listener.local_addr()?.port();
    let apps = write_way(folder, port).context("The way file for local apps can't be written.")?;
    let way = Way { tunnel, tokens, own: own.into(), app: apps.into(), hub };
    let app = axum::Router::new().fallback(handle).with_state(way);
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            tracing::error!("the way to the gateway stopped: {error:#}");
        }
    });
    Ok(port)
}

async fn handle(State(way): State<Way>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let Some(caller) = caller_of(&way.tokens, &way.own, &way.app, &parts.headers) else {
        return refused(StatusCode::UNAUTHORIZED, "This token isn't one of your server's threads.");
    };
    if !way.tunnel.has_gateway() {
        return refused(StatusCode::SERVICE_UNAVAILABLE, NO_GATEWAY);
    }
    let headers = passed(&parts.headers);
    let mcp_server = mcp_server_of(&parts);
    let thread = match caller {
        Caller::App(_) if mcp_server.is_some() => {
            return refused(StatusCode::FORBIDDEN, "A local app can't call your MCP servers.");
        }
        Caller::App(thread) | Caller::Thread(thread) => thread,
    };
    if let Some(mcp_server) = mcp_server {
        let answered = mcp(&way, thread, mcp_server, parts.method.to_string(), headers, body).await;
        return answered.unwrap_or_else(|error| refused(StatusCode::BAD_GATEWAY, &motile_protocol::error_text(&error)));
    }
    let Some((agent, path)) = agent_and_path(&parts) else {
        return refused(StatusCode::NOT_FOUND, "Call /claude, /codex or /mcp.");
    };
    let pin = way.tunnel.pin_of(&thread);
    let asking = thread.clone();
    let upgrading =
        parts.headers.get(header::UPGRADE).is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let answered = match upgrading {
        true => match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(upgrade) => {
                bridge(&way.tunnel, &asking, GatewayRequest::WebSocket { thread, agent, path, headers, pin }, upgrade)
                    .await
            }
            Err(rejection) => return rejection.into_response(),
        },
        false => {
            let request = GatewayRequest::Http { thread, agent, method: parts.method.to_string(), path, headers, pin };
            tunnel(&way.tunnel, &asking, request, body).await
        }
    };
    answered.unwrap_or_else(|error| refused(StatusCode::BAD_GATEWAY, &motile_protocol::error_text(&error)))
}

/// An agent's request to the gateway's MCP server `mcp_server`. A call that waits for the user's
/// approval is asked of the user in the thread, and sent again approved, or refused.
async fn mcp(
    way: &Way,
    thread: String,
    mcp_server: String,
    method: String,
    mut headers: Vec<(String, String)>,
    body: Body,
) -> anyhow::Result<Response> {
    let body = axum::body::to_bytes(body, MAX_MCP_REQUEST).await.context("The request's body didn't arrive whole.")?;
    let request = |headers: &[(String, String)]| GatewayRequest::Mcp {
        thread: thread.clone(),
        mcp_server: mcp_server.clone(),
        method: method.clone(),
        headers: headers.to_vec(),
    };
    let message: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let calls_tool = match &message {
        serde_json::Value::Object(_) => message["method"] == "tools/call",
        _ => !body.is_empty(),
    };
    let answered = |sent: anyhow::Result<Response>| match sent {
        Err(error) if calls_tool && message.is_object() => Ok(unanswered_call(&message, &error)),
        sent => sent,
    };
    let response = answered(patiently(way, &thread, request(&headers), &body, calls_tool).await)?;
    if !response.headers().contains_key(MCP_NEEDS_APPROVAL) {
        return Ok(response);
    }
    let Some(hub) = way.hub.upgrade() else { return Ok(response) };
    let tool = message["params"]["name"].as_str().unwrap_or_default();
    let arguments = &message["params"]["arguments"];
    let input = if arguments.is_object() { arguments.to_string() } else { "{}".to_string() };
    if !hub.ask_for_mcp_call(&thread, format!("mcp__{mcp_server}__{tool}"), input).await {
        return Ok(refused_call(&message));
    }
    headers.push((MCP_APPROVED.to_string(), "1".to_string()));
    answered(patiently(way, &thread, request(&headers), &body, calls_tool).await)
}

/// Sends an MCP request, and again while the gateway can't be reached, as while it restarts, so that
/// the agent's MCP server doesn't drop. A tool call is sent again only if it never left, as it may
/// have run. An attempt isn't cut short, as a tool can take long to answer.
async fn patiently(
    way: &Way,
    thread: &str,
    request: GatewayRequest,
    body: &axum::body::Bytes,
    calls_tool: bool,
) -> anyhow::Result<Response> {
    let deadline = tokio::time::Instant::now() + MCP_WAITS_FOR_GATEWAY;
    loop {
        let error = match tunnel(&way.tunnel, thread, request.clone(), Body::from(body.clone())).await {
            Ok(response) => return Ok(response),
            Err(error) => error,
        };
        let unsent = error.downcast_ref::<Unsent>().is_some();
        let waited_out = tokio::time::Instant::now() + MCP_TRIES_AGAIN_AFTER >= deadline;
        if (calls_tool && !unsent) || waited_out || !way.tunnel.has_gateway() {
            return Err(error);
        }
        tracing::debug!("an MCP request is sent to the gateway again: {error:#}");
        tokio::time::sleep(MCP_TRIES_AGAIN_AFTER).await;
    }
}

/// The answer to a tool call the gateway didn't answer, as a tool's error, so that the agent's MCP
/// server stays connected.
fn unanswered_call(message: &serde_json::Value, error: &anyhow::Error) -> Response {
    let text = match error.downcast_ref::<Unsent>() {
        Some(_) => format!("Your gateway can't be reached, so this call didn't run: {error:#}"),
        None => format!(
            "This call may have run or not, so if it changes something, check before calling it again. \
             Your gateway's connection failed: {error:#}"
        ),
    };
    let content = serde_json::json!([{"type": "text", "text": text}]);
    let answer =
        serde_json::json!({"jsonrpc": "2.0", "id": message["id"], "result": {"content": content, "isError": true}});
    axum::Json(answer).into_response()
}

/// The answer to a tool call the user refused.
fn refused_call(message: &serde_json::Value) -> Response {
    let content = serde_json::json!([{"type": "text", "text": "The user refused this call."}]);
    let answer =
        serde_json::json!({"jsonrpc": "2.0", "id": message["id"], "result": {"content": content, "isError": true}});
    axum::Json(answer).into_response()
}

/// Where a thread's agent reaches the gateway's MCP server `slug`.
pub fn mcp_server_url(port: u16, slug: &str) -> String {
    format!("http://127.0.0.1:{port}/mcp/{slug}")
}

/// The MCP server a request's path is for: `/mcp/<slug>`.
fn mcp_server_of(parts: &Parts) -> Option<String> {
    let slug = parts.uri.path().strip_prefix("/mcp/")?;
    (!slug.is_empty() && !slug.contains('/')).then(|| slug.to_string())
}

/// The agent the request's path is for, and the path it asks for under it.
fn agent_and_path(parts: &Parts) -> Option<(Agent, String)> {
    let path = parts.uri.path_and_query().map(|path| path.as_str()).unwrap_or("/");
    let (agent, rest) = match () {
        _ if path.starts_with("/claude") => (Agent::Claude, &path["/claude".len()..]),
        _ if path.starts_with("/codex") => (Agent::Codex, &path["/codex".len()..]),
        _ => return None,
    };
    match rest.chars().next() {
        None => Some((agent, "/".to_string())),
        Some('/') => Some((agent, rest.to_string())),
        Some('?') => Some((agent, format!("/{rest}"))),
        Some(_) => None,
    }
}

fn passed(headers: &HeaderMap) -> Vec<(String, String)> {
    let kept = headers.iter().filter(|(name, _)| !NOT_PASSED.contains(&name.as_str()));
    kept.filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_string()))).collect()
}

/// An error in the shape both agents read, an `error` with a `message`.
fn refused(status: StatusCode, message: &str) -> Response {
    let body = serde_json::json!({"type": "error", "error": {"type": "api_error", "message": message}});
    (status, axum::Json(body)).into_response()
}

/// Sends the request and its body to the gateway, and answers with what it answers, its body as it
/// comes. An HTTP request's body goes compressed, whole, to a gateway that takes it so; any other
/// goes as it comes.
async fn tunnel(tunnel: &Tunnel, thread: &str, request: GatewayRequest, body: Body) -> anyhow::Result<Response> {
    let is_http = matches!(request, GatewayRequest::Http { .. });
    let Opened { connection, mut send, mut recv, compresses, .. } = tunnel.open(&request).await?;
    tokio::spawn(async move {
        if is_http && compresses {
            let compressed = match axum::body::to_bytes(body, MAX_HTTP_REQUEST).await {
                Ok(bytes) => tokio::task::spawn_blocking(move || zstd::bulk::compress(&bytes, ZSTD_LEVEL)).await,
                Err(_) => return drop(send.reset(0u32.into())),
            };
            let Ok(Ok(compressed)) = compressed else { return drop(send.reset(0u32.into())) };
            if send.write_all(&compressed).await.is_err() {
                let _ = send.reset(0u32.into());
                return;
            }
            let _ = send.finish();
            return;
        }
        let mut chunks = body.into_data_stream();
        while let Some(chunk) = chunks.next().await {
            let written = match chunk {
                Ok(chunk) => send.write_all(&chunk).await.is_ok(),
                Err(_) => false,
            };
            if !written {
                let _ = send.reset(0u32.into());
                return;
            }
        }
        let _ = send.finish();
    });
    let (status, headers) = match reply(&connection, &mut recv).await? {
        GatewayReply::HttpHead { status, headers, account } => {
            tunnel.answered(thread, account);
            tunnel.note_limit(thread, status, &headers);
            (status, headers)
        }
        GatewayReply::Error { message } => return Ok(refused(StatusCode::BAD_GATEWAY, &message)),
        other => bail!("Your gateway answered {other:?}."),
    };
    let mut response = Response::new(body_of(recv));
    *response.status_mut() = StatusCode::from_u16(status).context("Your gateway answered with no status.")?;
    add_headers(response.headers_mut(), headers);
    Ok(response)
}

/// When a limit error says its limit resets: Anthropic's reset, or after its `retry-after`.
fn limit_reset(headers: &[(String, String)], now: f64) -> Option<f64> {
    let number = |name: &str| {
        let (_, value) = headers.iter().find(|(header, _)| header.eq_ignore_ascii_case(name))?;
        value.trim().parse::<f64>().ok()
    };
    number("anthropic-ratelimit-unified-reset").or_else(|| number("retry-after").map(|seconds| now + seconds))
}

fn add_headers(to: &mut HeaderMap, headers: Vec<(String, String)>) {
    for (name, value) in headers {
        if NOT_PASSED.contains(&name.to_ascii_lowercase().as_str()) || name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(&value)) else {
            continue;
        };
        to.append(name, value);
    }
}

fn body_of(recv: RecvStream) -> Body {
    let chunks = futures_lite::stream::unfold(Some(recv), |recv| async move {
        let mut recv = recv?;
        match recv.read_chunk(CHUNK).await {
            Ok(Some(bytes)) => Some((Ok(bytes), Some(recv))),
            Ok(None) => None,
            Err(error) => Some((Err(std::io::Error::other(error)), None)),
        }
    });
    Body::from_stream(chunks)
}

/// Opens the WebSocket at the gateway, and once it is open there, the agent's, passing each message
/// on until either side closes.
async fn bridge(
    tunnel: &Tunnel,
    thread: &str,
    request: GatewayRequest,
    upgrade: WebSocketUpgrade,
) -> anyhow::Result<Response> {
    let Opened { connection, send, mut recv, packs, .. } = tunnel.open(&request).await?;
    let headers = match reply(&connection, &mut recv).await? {
        GatewayReply::WebSocketOpen { headers, account } => {
            tunnel.answered(thread, account);
            headers
        }
        GatewayReply::Error { message } => return Ok(refused(StatusCode::BAD_GATEWAY, &message)),
        other => bail!("Your gateway answered {other:?}."),
    };
    let mut response = upgrade.on_upgrade(move |socket| pass_messages(socket, send, recv, packs));
    add_headers(response.headers_mut(), headers);
    Ok(response)
}

async fn pass_messages(mut socket: WebSocket, mut send: SendStream, mut recv: RecvStream, packs: bool) {
    let (from_gateway, mut gateway_messages) = mpsc::channel(16);
    let reading = tokio::spawn(async move {
        while let Ok(Some(message)) = read_frame::<_, WsMessage>(&mut recv).await {
            if from_gateway.send(message).await.is_err() {
                return;
            }
        }
    });
    loop {
        tokio::select! {
            message = socket.recv() => {
                let Some(Ok(message)) = message else { break };
                let Some(message) = to_wire(message) else { continue };
                let closing = matches!(message, WsMessage::Close { .. });
                if write_frame_packed(&mut send, &message, packs).await.is_err() || closing {
                    break;
                }
            }
            message = gateway_messages.recv() => {
                let Some(message) = message else {
                    let _ = socket.send(WebSocketMessage::Close(None)).await;
                    break;
                };
                let closing = matches!(message, WsMessage::Close { .. });
                let Some(message) = from_wire(message) else { break };
                if socket.send(message).await.is_err() || closing {
                    break;
                }
            }
        }
    }
    let _ = send.finish();
    reading.abort();
}

fn to_wire(message: WebSocketMessage) -> Option<WsMessage> {
    Some(match message {
        WebSocketMessage::Text(text) => WsMessage::Text { text: text.to_string() },
        WebSocketMessage::Binary(data) => WsMessage::Binary { data: BASE64.encode(data) },
        WebSocketMessage::Close(frame) => {
            let (code, reason) =
                frame.map(|frame| (frame.code, frame.reason.to_string())).unwrap_or((1000, String::new()));
            WsMessage::Close { code, reason }
        }
        WebSocketMessage::Ping(_) | WebSocketMessage::Pong(_) => return None,
    })
}

fn from_wire(message: WsMessage) -> Option<WebSocketMessage> {
    Some(match message {
        WsMessage::Text { text } => WebSocketMessage::Text(text.into()),
        WsMessage::Binary { data } => WebSocketMessage::Binary(BASE64.decode(data).ok()?.into()),
        WsMessage::Close { code, reason } => WebSocketMessage::Close(Some(CloseFrame { code, reason: reason.into() })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(uri: &str, headers: &[(&str, &str)]) -> Parts {
        let mut request = axum::http::Request::builder().uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(()).unwrap().into_parts().0
    }

    #[test]
    fn a_token_is_its_threads_and_the_servers_own_is_the_servers() {
        let tokens = Tokens::default();
        let token = tokens.mint("thread-1");
        let caller_of = |headers: &[(&str, &str)]| {
            caller_of(&tokens, "own-token", "app-token", &parts("/claude/v1/messages", headers).headers)
        };
        let thread = |name: &str| Some(Caller::Thread(name.to_string()));
        let bearer = format!("Bearer {token}");
        assert_eq!(caller_of(&[("authorization", &bearer)]), thread("thread-1"));
        assert_eq!(caller_of(&[("x-api-key", &token)]), thread("thread-1"));
        assert_eq!(caller_of(&[("authorization", "Bearer own-token")]), thread(SERVER_THREAD));
        assert_eq!(caller_of(&[("authorization", "Bearer someone-elses")]), None);
        assert_eq!(caller_of(&[]), None);
        tokens.forget("thread-1");
        assert_eq!(caller_of(&[("authorization", &bearer)]), None);
    }

    #[test]
    fn a_local_apps_calls_go_as_the_thread_it_names() {
        let tokens = Tokens::default();
        let caller_of = |headers: &[(&str, &str)]| {
            caller_of(&tokens, "own-token", "app-token", &parts("/claude/v1/messages", headers).headers)
        };
        let app = |thread: &str| Some(Caller::App(thread.to_string()));
        assert_eq!(caller_of(&[("authorization", "Bearer app-token")]), app("app"));
        assert_eq!(caller_of(&[("x-api-key", "app-token"), (APP_THREAD_HEADER, "t-42")]), app("app:t-42"));
        assert_eq!(caller_of(&[("x-api-key", "app-token"), (APP_THREAD_HEADER, "../a b/c")]), app("app:abc"));
        assert_eq!(caller_of(&[("x-api-key", "app-token"), (APP_THREAD_HEADER, "///")]), app("app"));
    }

    #[test]
    fn the_way_file_keeps_the_apps_token_and_says_the_new_port() {
        let folder = tempfile::tempdir().unwrap();
        let token = write_way(folder.path(), 4100).unwrap();
        let again = write_way(folder.path(), 4200).unwrap();
        assert_eq!(token, again);
        let way: serde_json::Value =
            serde_json::from_slice(&std::fs::read(folder.path().join(WAY_FILE)).unwrap()).unwrap();
        assert_eq!(way["port"], 4200);
        assert_eq!(way["token"], token.as_str());
        assert_eq!(way["claude"], "http://127.0.0.1:4200/claude");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.path().join(WAY_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_path_says_its_agent_and_what_it_asks_for() {
        let of = |uri: &str| agent_and_path(&parts(uri, &[]));
        assert_eq!(of("/claude/v1/messages?beta=true"), Some((Agent::Claude, "/v1/messages?beta=true".into())));
        assert_eq!(of("/codex/responses"), Some((Agent::Codex, "/responses".into())));
        assert_eq!(of("/codex?x=1"), Some((Agent::Codex, "/?x=1".into())));
        assert_eq!(of("/claudette/v1/messages"), None);
        assert_eq!(of("/v1/messages"), None);
    }

    #[test]
    fn an_mcp_servers_path_names_its_slug() {
        let of = |uri: &str| mcp_server_of(&parts(uri, &[]));
        assert_eq!(of("/mcp/linear").as_deref(), Some("linear"));
        assert_eq!(of("/mcp/linear?x=1").as_deref(), Some("linear"));
        assert_eq!(of("/mcp/"), None);
        assert_eq!(of("/mcp/linear/extra"), None);
        assert_eq!(of("/claude/v1/messages"), None);
        assert_eq!(mcp_server_url(4100, "linear"), "http://127.0.0.1:4100/mcp/linear");
    }

    #[test]
    fn the_token_and_the_connections_own_headers_stay_on_the_server() {
        let headers = parts(
            "/claude/v1/messages",
            &[
                ("authorization", "Bearer secret"),
                (CODEX_ACTOR_HEADER, "Bearer secret"),
                ("x-api-key", "secret"),
                ("host", "127.0.0.1"),
                ("anthropic-version", "2023-06-01"),
                ("content-type", "application/json"),
            ],
        )
        .headers;
        let passed = passed(&headers);
        assert_eq!(
            passed,
            [
                ("anthropic-version".to_string(), "2023-06-01".to_string()),
                ("content-type".to_string(), "application/json".to_string())
            ]
        );
    }

    #[test]
    fn each_agent_is_pointed_at_the_gateway_with_the_token() {
        let claude: std::collections::HashMap<_, _> = variables(Agent::Claude, 4100, "t").into_iter().collect();
        assert_eq!(claude["ANTHROPIC_BASE_URL"], "http://127.0.0.1:4100/claude");
        assert_eq!(claude["ANTHROPIC_AUTH_TOKEN"], "t");
        assert_eq!(claude["ENABLE_PROMPT_CACHING_1H"], "1");
        let codex: std::collections::HashMap<_, _> = variables(Agent::Codex, 4100, "t").into_iter().collect();
        assert_eq!(codex.get(CODEX_TOKEN_VARIABLE).map(String::as_str), Some("t"));

        // Codex reads its endpoint and where to find the token from its config.
        let folder = tempfile::tempdir().unwrap();
        let codex = folder.path().join("codex");
        write_codex_config(&codex, 4100, &folder.path().join("usual")).unwrap();
        let config = std::fs::read_to_string(codex.join("config.toml")).unwrap();
        let env_key = format!("env_key = \"{CODEX_TOKEN_VARIABLE}\"");
        for line in [
            "model_provider = \"motile\"",
            "[model_providers.motile]",
            "base_url = \"http://127.0.0.1:4100/codex\"",
            &env_key,
            "wire_api = \"responses\"",
            "supports_websockets = true",
        ] {
            assert!(config.lines().any(|kept| kept.trim() == line), "{line} in {config}");
        }
        // Below a table's header it would be that table's key, and Codex would not take it.
        let before_tables = config.lines().take_while(|line| !line.trim_start().starts_with('['));
        assert!(before_tables.into_iter().any(|line| line.trim() == "model_provider = \"motile\""), "{config}");
    }

    #[test]
    fn codex_on_the_gateway_follows_the_usual_config_and_trusts_its_hooks() {
        let folder = tempfile::tempdir().unwrap();
        let (usual, codex) = (folder.path().join("usual"), folder.path().join("codex"));
        std::fs::create_dir_all(&usual).unwrap();
        let hooks = |folder: &Path| folder.join("hooks.json").to_string_lossy().into_owned();
        let usual_config = format!(
            r#"model_provider = "openai"
model = "gpt-5"

[features]
hooks = true

[mcp_servers.docs]
url = "https://docs.example.com/mcp"

[hooks.state.'{}:pre_tool_use:0:0']
trusted_hash = "sha256:abc"

[hooks.state.'{}:stop:0:0']
trusted_hash = "sha256:def"
"#,
            hooks(&usual),
            usual.join("config.toml").display()
        );
        std::fs::write(usual.join("config.toml"), usual_config).unwrap();
        write_codex_config(&codex, 4100, &usual).unwrap();

        let config: toml_edit::DocumentMut =
            std::fs::read_to_string(codex.join("config.toml")).unwrap().parse().unwrap();
        assert_eq!(config["model_provider"].as_str(), Some("motile"));
        assert_eq!(config["model_providers"]["motile"]["base_url"].as_str(), Some("http://127.0.0.1:4100/codex"));
        assert_eq!(config["model"].as_str(), Some("gpt-5"));
        assert_eq!(config["features"]["hooks"].as_bool(), Some(true));
        assert_eq!(config["mcp_servers"]["docs"]["url"].as_str(), Some("https://docs.example.com/mcp"));
        let state = config["hooks"]["state"].as_table_like().unwrap();
        let trusted = format!("{}:pre_tool_use:0:0", hooks(&dunce::canonicalize(&codex).unwrap()));
        assert_eq!(state.get(&trusted).and_then(|hook| hook["trusted_hash"].as_str()), Some("sha256:abc"));
        let in_config = format!("{}:stop:0:0", dunce::canonicalize(&codex).unwrap().join("config.toml").display());
        assert_eq!(state.get(&in_config).and_then(|hook| hook["trusted_hash"].as_str()), Some("sha256:def"));
        assert_eq!(state.len(), 2);
    }

    #[test]
    fn codex_on_the_gateway_keeps_the_trust_it_gave_in_its_own_sessions() {
        let folder = tempfile::tempdir().unwrap();
        let (usual, codex) = (folder.path().join("usual"), folder.path().join("codex"));
        std::fs::create_dir_all(&usual).unwrap();
        std::fs::write(usual.join("config.toml"), "[projects.\"/work/shared\"]\ntrust_level = \"trusted\"\n").unwrap();
        write_codex_config(&codex, 4100, &usual).unwrap();
        let path = codex.join("config.toml");
        let by_codex = std::fs::read_to_string(&path).unwrap().replace("\"trusted\"", "\"untrusted\"")
            + "\n[projects.\"/work/gateway\"]\ntrust_level = \"trusted\"\n"
            + "\n[hooks.state.\"/gateway/hooks.json:stop:0:0\"]\ntrusted_hash = \"sha256:own\"\n";
        std::fs::write(&path, by_codex).unwrap();

        write_codex_config(&codex, 4100, &usual).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        let config: toml_edit::DocumentMut = written.parse().unwrap();
        assert_eq!(config["projects"]["/work/shared"]["trust_level"].as_str(), Some("trusted"));
        assert_eq!(config["projects"]["/work/gateway"]["trust_level"].as_str(), Some("trusted"));
        let own_hook = &config["hooks"]["state"]["/gateway/hooks.json:stop:0:0"]["trusted_hash"];
        assert_eq!(own_hook.as_str(), Some("sha256:own"));
        assert_eq!(config["model_providers"]["motile"]["env_key"].as_str(), Some(CODEX_TOKEN_VARIABLE));
        write_codex_config(&codex, 4100, &usual).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), written);

        std::fs::write(&path, "projects = [").unwrap();
        write_codex_config(&codex, 4100, &usual).unwrap();
        let config: toml_edit::DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(config["projects"].get("/work/gateway").is_none());
        assert_eq!(config["projects"]["/work/shared"]["trust_level"].as_str(), Some("trusted"));
    }

    #[test]
    fn codex_on_the_gateway_takes_a_usual_config_whose_providers_codex_would_refuse() {
        let folder = tempfile::tempdir().unwrap();
        let (usual, codex) = (folder.path().join("usual"), folder.path().join("codex"));
        std::fs::create_dir_all(&usual).unwrap();
        for providers in ["model_providers = \"oops\"\n", "[[model_providers]]\nname = \"x\"\n"] {
            std::fs::write(usual.join("config.toml"), providers).unwrap();
            write_codex_config(&codex, 4100, &usual).unwrap();
            let config: toml_edit::DocumentMut =
                std::fs::read_to_string(codex.join("config.toml")).unwrap().parse().unwrap();
            assert_eq!(config["model_providers"]["motile"]["env_key"].as_str(), Some(CODEX_TOKEN_VARIABLE));
        }
    }
}
