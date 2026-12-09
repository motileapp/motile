//! The way the agents of the Gateway accounts reach the account's gateway: an HTTP listener on the
//! loopback interface, which each agent calls with the token of its thread, and an iroh connection
//! to the gateway that carries each of its requests on a stream of its own, `GATEWAY_ALPN`. Claude Code
//! calls `/claude` and Codex `/codex`; Codex's WebSockets are bridged message by message. The
//! token never leaves the server: the gateway is told the thread instead. Any thread's agent calls the
//! gateway's MCP servers at `/mcp/<slug>`, which pass on as `Mcp` requests.
//!
//! On a gateway that resumes (`GATEWAY_ALPN_RESUME`), an update in place carries the responses and
//! WebSockets under way: the server stops between two pieces of each, has the gateway keep them
//! going, and the new program takes each up from where it stopped.

mod connection;
mod http1;
mod listener;
mod websocket;

pub use listener::{GatewayListener, HandedWay};

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context, bail};
use iroh::endpoint::{ConnectOptions, Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::gateway_wire::{CarriedStream, GatewayAccount, GatewayReply, GatewayRequest, MCP_APPROVED};
use motile_protocol::wire::{Agent, AgentLimits};
use motile_protocol::{GATEWAY_ALPN, GATEWAY_ALPN_RESUME, GATEWAY_ALPN_ZSTD, now};
use tokio::sync::{Mutex, watch};

use http1::Request;

use crate::hub::Hub;
use crate::mcp::Tokens;

/// What the server's own calls, a title or a commit message, are sent to the gateway as.
pub const SERVER_THREAD: &str = "server";
/// What Codex reads the thread's token from, as `config.toml` says.
pub const CODEX_TOKEN_VARIABLE: &str = "MOTILE_GATEWAY_TOKEN";
pub const CODEX_ACTOR_HEADER: &str = "x-openai-actor-authorization";
/// Long enough for the gateway to use a reset and read the account's limits again.
const RESET_WITHIN: Duration = Duration::from_secs(60);
const NO_GATEWAY: &str = "Your account has no gateway. Add one in Settings, or switch the thread to another account.";
const DIAL_WITHIN: Duration = Duration::from_secs(20);
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
const CARRY_WITHIN: Duration = Duration::from_secs(5);
const MAX_MCP_REQUEST: usize = 16 * 1024 * 1024;
/// The most the gateway takes of an HTTP request's body.
const MAX_HTTP_REQUEST: usize = 64 * 1024 * 1024;
/// Fast enough to be lost in the request's time, and still shrinks an agent's JSON several times.
const ZSTD_LEVEL: i32 = 3;
/// What isn't the request's own, or would give the token away.
const NOT_PASSED: [&str; 16] = [
    "host",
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
        Agent::Antigravity => vec![],
    };
    variables.into_iter().map(|(name, value)| (name.to_string(), value)).collect()
}

/// The variable a turn's agent is given its thread's token in.
pub fn token_variable(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "ANTHROPIC_AUTH_TOKEN",
        Agent::Codex => CODEX_TOKEN_VARIABLE,
        Agent::Antigravity => unreachable!("Antigravity has no Gateway account"),
    }
}

/// Has Codex in `folder` call the gateway on `port`, over WebSockets where it can.
pub fn write_codex_config(folder: &Path, port: u16) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)?;
    let config = format!(
        r#"model_provider = "motile"

[model_providers.motile]
name = "Motile Gateway"
base_url = "http://127.0.0.1:{port}/codex"
env_key = "{CODEX_TOKEN_VARIABLE}"
wire_api = "responses"
supports_websockets = true
"#
    );
    std::fs::write(folder.join("config.toml"), config)?;
    Ok(())
}

/// What the connection to the gateway can do.
#[derive(Clone, Copy, Debug)]
struct Can {
    /// An HTTP request's body goes compressed with zstd.
    compresses: bool,
    /// Requests go as `Resumable`, which an update in place carries.
    resumes: bool,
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

    /// The pins, the accounts that answered and the limits' resets, as an update in place carries
    /// them.
    pub fn carried(&self) -> (HashMap<String, String>, HashMap<String, String>, HashMap<String, f64>) {
        let lock = |map: &std::sync::Mutex<HashMap<String, String>>| {
            map.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
        };
        let resets = self.limit_resets.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        (lock(&self.pins), lock(&self.placed), resets)
    }

    pub fn adopt(&self, pins: HashMap<String, String>, placed: HashMap<String, String>, resets: HashMap<String, f64>) {
        self.pins.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(pins);
        self.placed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(placed);
        self.limit_resets.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(resets);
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
            let (mut send, mut recv) = self.open(&GatewayRequest::Accounts).await?;
            send.finish()?;
            match read_frame(&mut recv).await?.context("Your gateway hung up.")? {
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
            let (mut send, mut recv) = self.open(&GatewayRequest::McpServers).await?;
            send.finish()?;
            match read_frame(&mut recv).await?.context("Your gateway hung up.")? {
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

    /// A stream to the gateway, which `request` starts.
    pub async fn open(&self, request: &GatewayRequest) -> anyhow::Result<(SendStream, RecvStream)> {
        let (send, recv, _) = self.open_with(|_| request.clone()).await?;
        Ok((send, recv))
    }

    /// A stream to the gateway, which the request `make` makes for what the connection can do
    /// starts.
    async fn open_with(
        &self,
        make: impl FnOnce(Can) -> GatewayRequest,
    ) -> anyhow::Result<(SendStream, RecvStream, Can)> {
        let Some(key) = self.key.borrow().clone() else { bail!(NO_GATEWAY) };
        let connection = self.connection(&key, false).await?;
        let (connection, (mut send, recv)) = match connection.open_bi().await {
            Ok(stream) => (connection, stream),
            Err(error) => {
                tracing::debug!("the connection to the gateway dropped: {error:#}");
                let connection = self.connection(&key, true).await?;
                let stream = connection.open_bi().await.context("Your gateway hung up.")?;
                (connection, stream)
            }
        };
        let resumes = connection.alpn() == GATEWAY_ALPN_RESUME;
        let can = Can { resumes, compresses: resumes || connection.alpn() == GATEWAY_ALPN_ZSTD };
        write_frame(&mut send, &make(can)).await?;
        Ok((send, recv, can))
    }

    /// Has the gateway keep the resumable `streams` going without the streams this program reads
    /// them on, for the program that takes over to resume.
    pub(crate) async fn carry(&self, streams: Vec<String>) -> anyhow::Result<Vec<CarriedStream>> {
        let asked = async {
            let (mut send, mut recv, can) = self.open_with(|_| GatewayRequest::Carry { streams }).await?;
            send.finish()?;
            if !can.resumes {
                bail!("Your gateway can't carry requests over an update.");
            }
            match read_frame(&mut recv).await?.context("Your gateway hung up.")? {
                GatewayReply::Carried { streams } => Ok(streams),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(CARRY_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }

    async fn connection(&self, key: &str, again: bool) -> anyhow::Result<Connection> {
        let mut kept = self.connection.lock().await;
        if let Some((kept_key, connection)) = kept.as_ref()
            && !again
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
        let options =
            ConnectOptions::new().with_additional_alpns(vec![GATEWAY_ALPN_ZSTD.to_vec(), GATEWAY_ALPN.to_vec()]);
        let connecting = self.endpoint.connect_with_opts(address, GATEWAY_ALPN_RESUME, options);
        let dialled = tokio::time::timeout(DIAL_WITHIN, async { anyhow::Ok(connecting.await?.await?) }).await;
        let connection = dialled.context("Your gateway didn't answer.")?.context("Your gateway can't be reached.")?;
        *kept = Some((key.to_string(), connection.clone()));
        Ok(connection)
    }

    /// Spends one of the limit resets of the gateway's account `pinned`, or else of the one a new thread of
    /// `agent` would start on.
    pub async fn use_reset(&self, agent: Agent, pinned: Option<String>, reset: &str) -> anyhow::Result<()> {
        let request = GatewayRequest::UseReset { agent, account: pinned, reset: reset.to_string() };
        let asked = async {
            let (mut send, mut recv) = self.open(&request).await?;
            send.finish()?;
            match read_frame(&mut recv).await?.context("Your gateway hung up.")? {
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
            let (mut send, mut recv) = self.open(&GatewayRequest::Pool { agent }).await?;
            send.finish()?;
            match read_frame(&mut recv).await?.context("Your gateway hung up.")? {
                GatewayReply::Pool { limits } => Ok(limits),
                GatewayReply::Error { message } => bail!(message),
                other => bail!("Your gateway answered {other:?}."),
            }
        };
        tokio::time::timeout(ANSWER_WITHIN, asked).await.context("Your gateway didn't answer in time.")?
    }
}

/// What the agents' connections to the gateway are served with.
struct Way {
    tunnel: Arc<Tunnel>,
    tokens: Arc<Tokens>,
    /// The token of the server's own calls.
    own: Arc<str>,
    /// What asks the user to approve a call of an MCP server's tool.
    hub: Weak<Hub>,
}

/// The thread the request's token is for: one `tokens` keeps, or the server's own calls for `own`.
fn thread_of(tokens: &Tokens, own: &str, request: &Request) -> Option<String> {
    let bearer = request.header("authorization").and_then(|value| value.strip_prefix("Bearer "));
    let token = bearer.or_else(|| request.header("x-api-key"))?;
    match token == own {
        true => Some(SERVER_THREAD.to_string()),
        false => tokens.thread_of(token),
    }
}

/// Listens on a port of the loopback interface that the system picks, or on the listener the
/// previous program handed over, for the threads whose tokens `tokens` keeps and for the server's
/// own calls, made with `own`.
pub async fn serve(
    tunnel: Arc<Tunnel>,
    tokens: Arc<Tokens>,
    own: String,
    hub: Weak<Hub>,
    handed: Option<HandedWay>,
) -> anyhow::Result<Arc<GatewayListener>> {
    let way = Arc::new(Way { tunnel, tokens, own: own.into(), hub });
    GatewayListener::serve(way, handed).await.context("The way to the gateway can't listen.")
}

/// The answer to a tool call the user refused.
fn refused_call(message: &serde_json::Value, keep_alive: bool) -> Vec<u8> {
    let content = serde_json::json!([{"type": "text", "text": "The user refused this call."}]);
    let answer =
        serde_json::json!({"jsonrpc": "2.0", "id": message["id"], "result": {"content": content, "isError": true}});
    let headers = [("content-type".to_string(), "application/json".to_string())];
    http1::whole(200, &headers, answer.to_string().as_bytes(), keep_alive)
}

/// Where a thread's agent reaches the gateway's MCP server `slug`.
pub fn mcp_server_url(port: u16, slug: &str) -> String {
    format!("http://127.0.0.1:{port}/mcp/{slug}")
}

/// The MCP server a request's path is for: `/mcp/<slug>`.
fn mcp_server_of(path: &str) -> Option<String> {
    let slug = path.strip_prefix("/mcp/")?;
    (!slug.is_empty() && !slug.contains('/')).then(|| slug.to_string())
}

/// The agent the request's target is for, and the path it asks for under it.
fn agent_and_path(target: &str) -> Option<(Agent, String)> {
    let (agent, rest) = match () {
        _ if target.starts_with("/claude") => (Agent::Claude, &target["/claude".len()..]),
        _ if target.starts_with("/codex") => (Agent::Codex, &target["/codex".len()..]),
        _ => return None,
    };
    match rest.chars().next() {
        None => Some((agent, "/".to_string())),
        Some('/') => Some((agent, rest.to_string())),
        Some('?') => Some((agent, format!("/{rest}"))),
        Some(_) => None,
    }
}

fn passed(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers.iter().filter(|(name, _)| !NOT_PASSED.contains(&name.as_str())).cloned().collect()
}

/// The gateway's headers that go on to the agent.
fn passed_back(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let passes = |name: &str| {
        let name = name.to_ascii_lowercase();
        !NOT_PASSED.contains(&name.as_str()) && name != "content-length"
    };
    headers.into_iter().filter(|(name, _)| passes(name)).collect()
}

/// An error in the shape both agents read, an `error` with a `message`.
fn refusal(status: u16, message: &str, keep_alive: bool) -> Vec<u8> {
    let body = serde_json::json!({"type": "error", "error": {"type": "api_error", "message": message}});
    let headers = [("content-type".to_string(), "application/json".to_string())];
    http1::whole(status, &headers, body.to_string().as_bytes(), keep_alive)
}

/// When a limit error says its limit resets: Anthropic's reset, or after its `retry-after`.
fn limit_reset(headers: &[(String, String)], now: f64) -> Option<f64> {
    let number = |name: &str| {
        let (_, value) = headers.iter().find(|(header, _)| header.eq_ignore_ascii_case(name))?;
        value.trim().parse::<f64>().ok()
    };
    number("anthropic-ratelimit-unified-reset").or_else(|| number("retry-after").map(|seconds| now + seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(target: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: "POST".into(),
            target: target.into(),
            headers: headers.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect(),
            keep_alive: true,
            body: vec![],
        }
    }

    #[test]
    fn a_token_is_its_threads_and_the_servers_own_is_the_servers() {
        let tokens = Tokens::default();
        let token = tokens.mint("thread-1");
        let thread_of =
            |headers: &[(&str, &str)]| thread_of(&tokens, "own-token", &request("/claude/v1/messages", headers));
        let bearer = format!("Bearer {token}");
        assert_eq!(thread_of(&[("authorization", &bearer)]).as_deref(), Some("thread-1"));
        assert_eq!(thread_of(&[("x-api-key", &token)]).as_deref(), Some("thread-1"));
        assert_eq!(thread_of(&[("authorization", "Bearer own-token")]).as_deref(), Some(SERVER_THREAD));
        assert_eq!(thread_of(&[("authorization", "Bearer someone-elses")]), None);
        assert_eq!(thread_of(&[]), None);
        tokens.forget("thread-1");
        assert_eq!(thread_of(&[("authorization", &bearer)]), None);
    }

    #[test]
    fn a_path_says_its_agent_and_what_it_asks_for() {
        let of = agent_and_path;
        assert_eq!(of("/claude/v1/messages?beta=true"), Some((Agent::Claude, "/v1/messages?beta=true".into())));
        assert_eq!(of("/codex/responses"), Some((Agent::Codex, "/responses".into())));
        assert_eq!(of("/codex?x=1"), Some((Agent::Codex, "/?x=1".into())));
        assert_eq!(of("/claudette/v1/messages"), None);
        assert_eq!(of("/v1/messages"), None);
    }

    #[test]
    fn an_mcp_servers_path_names_its_slug() {
        let of = |target: &str| mcp_server_of(request(target, &[]).path());
        assert_eq!(of("/mcp/linear").as_deref(), Some("linear"));
        assert_eq!(of("/mcp/linear?x=1").as_deref(), Some("linear"));
        assert_eq!(of("/mcp/"), None);
        assert_eq!(of("/mcp/linear/extra"), None);
        assert_eq!(of("/claude/v1/messages"), None);
        assert_eq!(mcp_server_url(4100, "linear"), "http://127.0.0.1:4100/mcp/linear");
    }

    #[test]
    fn the_token_and_the_connections_own_headers_stay_on_the_server() {
        let headers = request(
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
            passed_back(vec![("Content-Length".into(), "3".into()), ("x-a".into(), "1".into())]),
            [("x-a".to_string(), "1".to_string())]
        );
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
        write_codex_config(&codex, 4100).unwrap();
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
}
