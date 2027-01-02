//! The `motile` MCP server, on the loopback interface, which only the agents your server started
//! can call, each with the token of its thread: `send_to_user` shows the user a message before the
//! turn ends, `read_thread` reads what a handoff left out, `openui_guide` teaches programs,
//! `check_ui` checks one before the agent shows it, the agent tools start agents on any of your
//! server's accounts and follow and drive them and the other threads, and the rest start, list and
//! change threads, projects and pull requests.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use anyhow::{Context, bail};
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use motile_protocol::highlights;
use motile_protocol::quotes::{self, Kind};
use motile_protocol::wire::{
    Actor, Agent, Day, HandoffEnd, Item, ItemKind, MissedRuns, NewRoutine, Routine, RoutineChange, RunOutcome, Trigger,
    WatchCheck,
};
use rmcp::handler::server::common::Extension;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult, MetaObject,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
};
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::agents::PLAN_TOOL;
use crate::handoff::tool_status;
use crate::hub::Hub;
use crate::store::Store;
use crate::ui;

pub const SERVER_NAME: &str = "motile";
/// The tools as the agents name them.
pub const TOOLS: [&str; 28] = [
    "mcp__motile__read_thread",
    "mcp__motile__list_accounts",
    "mcp__motile__start_agent",
    "mcp__motile__agent_status",
    "mcp__motile__message_agent",
    "mcp__motile__ask_bot",
    "mcp__motile__answer_agent",
    "mcp__motile__approve_agent",
    "mcp__motile__stop_agent",
    "mcp__motile__compact_agent",
    "mcp__motile__create_thread",
    "mcp__motile__fork_thread",
    "mcp__motile__merge_back",
    "mcp__motile__list_threads",
    "mcp__motile__update_thread",
    "mcp__motile__thread_queue",
    "mcp__motile__list_projects",
    "mcp__motile__add_project",
    "mcp__motile__read_pull_request",
    "mcp__motile__link_pull_request",
    "mcp__motile__git_status",
    "mcp__motile__list_servers",
    "mcp__motile__move_thread",
    "mcp__motile__openui_guide",
    "mcp__motile__check_ui",
    "mcp__motile__send_to_user",
    "mcp__motile__highlight_for_user",
    "mcp__motile__list_highlights",
];
/// The tools a bot's agent has, as it names them: the threads' but `move_thread`, and its own.
pub const BOT_TOOLS: [&str; 37] = [
    "mcp__motile__read_thread",
    "mcp__motile__list_accounts",
    "mcp__motile__start_agent",
    "mcp__motile__agent_status",
    "mcp__motile__message_agent",
    "mcp__motile__ask_bot",
    "mcp__motile__answer_agent",
    "mcp__motile__approve_agent",
    "mcp__motile__stop_agent",
    "mcp__motile__compact_agent",
    "mcp__motile__create_thread",
    "mcp__motile__fork_thread",
    "mcp__motile__merge_back",
    "mcp__motile__list_threads",
    "mcp__motile__update_thread",
    "mcp__motile__thread_queue",
    "mcp__motile__list_projects",
    "mcp__motile__add_project",
    "mcp__motile__read_pull_request",
    "mcp__motile__link_pull_request",
    "mcp__motile__git_status",
    "mcp__motile__list_servers",
    "mcp__motile__openui_guide",
    "mcp__motile__check_ui",
    "mcp__motile__send_to_user",
    "mcp__motile__highlight_for_user",
    "mcp__motile__list_highlights",
    "mcp__motile__update_bot",
    "mcp__motile__list_routines",
    "mcp__motile__create_routine",
    "mcp__motile__update_routine",
    "mcp__motile__delete_routine",
    "mcp__motile__nothing_new",
    "mcp__motile__save_page",
    "mcp__motile__list_pages",
    "mcp__motile__read_page",
    "mcp__motile__delete_page",
];
const USE_SCREEN: &str = "use_screen";
/// Where the threads' agents and the bots' reach their tools.
pub const THREADS_PATH: &str = "/mcp";
pub const BOTS_PATH: &str = "/bot";
/// Where a bot's agent reaches the computer use driver, which the server passes its calls on to.
pub const BOT_DRIVER_PATH: &str = "/bot/cua-driver";
/// What Claude Code reads its `Authorization` header from.
pub const AUTHORIZATION_VARIABLE: &str = "MOTILE_MCP_AUTHORIZATION";
/// Longer than the longest an agent's call waits, so that the agent's own client never gives up
/// on it first.
pub const TOOL_TIMEOUT_SECS: u64 = 65 * 60;
const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 100;
const DEFAULT_CHARS: usize = 4_000;
const MAX_CHARS: usize = 20_000;
/// The most a page takes. Codex cuts a tool's result past 10,000 tokens, about 40,000 bytes, and
/// Claude Code saves one past 25,000 to a file.
pub(crate) const PAGE_BYTES: usize = 30_000;
/// The page's own keys and its `next`.
const ENVELOPE_BYTES: usize = 200;
/// How much of a highlighted passage comes beside its message, which has all of it.
const PASSAGE_CHARS: usize = 300;
const CUT_NOTE: &str = "Some items are cut short (`text_truncated`). For the rest of one, read its `item_id` with \
                        `text_offset` set to its `next_text_offset`.";

/// Where an agent reads threads and reaches the gateway's MCP servers, and the token it does both with.
#[derive(Clone, Debug, PartialEq)]
pub struct McpAccess {
    pub url: String,
    pub token: String,
    /// Each MCP server's slug, which the agent knows it by, and its address.
    pub mcp_servers: Vec<(String, String)>,
    /// The computer use driver, while it runs.
    pub computer_use: Option<crate::computer_use::DriverAccess>,
    /// The bot whose chat the agent works in, which has the bots' tools as well as the threads'.
    pub bot: Option<crate::bots::BotBrief>,
}

impl McpAccess {
    /// The motile tools the agent uses without asking.
    pub fn tools(&self) -> &'static [&'static str] {
        match self.bot {
            Some(_) => &BOT_TOOLS,
            None => &TOOLS,
        }
    }
}

/// The threads' tokens, kept only as their hashes, by the thread each is for.
#[derive(Default)]
pub struct Tokens(std::sync::Mutex<HashMap<[u8; 32], Holder>>);

/// The thread a token is for, and whether that is a bot's chat, whose agent reaches the bots' tools.
#[derive(Clone)]
struct Holder {
    thread_id: String,
    bot: bool,
}

impl Tokens {
    pub fn mint(&self, thread_id: &str) -> String {
        self.mint_for(thread_id, false)
    }

    /// A token for the agent of a bot's chat.
    pub fn mint_bot(&self, chat_id: &str) -> String {
        self.mint_for(chat_id, true)
    }

    fn mint_for(&self, thread_id: &str, bot: bool) -> String {
        let token = hex::encode(rand::random::<[u8; 32]>());
        self.lock().insert(hash(&token), Holder { thread_id: thread_id.to_string(), bot });
        token
    }

    /// The thread the token is for.
    pub fn thread_of(&self, token: &str) -> Option<String> {
        self.lock().get(&hash(token)).map(|holder| holder.thread_id.clone())
    }

    fn holder(&self, token: &str) -> Option<Holder> {
        self.lock().get(&hash(token)).cloned()
    }

    pub fn forget(&self, thread_id: &str) {
        self.lock().retain(|_, kept| kept.thread_id != thread_id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 32], Holder>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// The thread whose agent calls.
#[derive(Clone)]
struct Caller(String);

/// Serves the tools on a port of the loopback interface that the system picks, and answers them.
pub async fn serve(hub: Weak<Hub>, tokens: Arc<Tokens>) -> anyhow::Result<u16> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.context("The thread reader can't listen.")?;
    let port = listener.local_addr()?.port();
    let config = StreamableHttpServerConfig::default().with_legacy_session_mode(false).with_json_response(true);
    let threads = hub.clone();
    let tools = move || Ok(Tools { hub: threads.clone(), tool_router: Tools::tool_router() });
    let service = StreamableHttpService::new(tools, Arc::new(LocalSessionManager::default()), config.clone());
    let bots = hub.clone();
    let bot_tools = move || Ok(Tools { hub: bots.clone(), tool_router: Tools::bot_tools() });
    let bot_service = StreamableHttpService::new(bot_tools, Arc::new(LocalSessionManager::default()), config.clone());
    let bot_driver = move || Ok(BotDriver { hub: hub.clone() });
    let driver_service = StreamableHttpService::new(bot_driver, Arc::new(LocalSessionManager::default()), config);
    let app = axum::Router::new()
        .route_service(THREADS_PATH, service)
        .route_service(BOTS_PATH, bot_service)
        .route_service(BOT_DRIVER_PATH, driver_service)
        .layer(middleware::from_fn_with_state(tokens, authorize));
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            tracing::error!("the thread reader stopped: {error:#}");
        }
    });
    Ok(port)
}

async fn authorize(State(tokens): State<Arc<Tokens>>, mut request: Request, next: Next) -> Response {
    let given = request.headers().get(header::AUTHORIZATION).and_then(|value| value.to_str().ok());
    let token = given.and_then(|value| value.strip_prefix("Bearer "));
    let Some(holder) = token.and_then(|token| tokens.holder(token)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let paths: &[&str] = if holder.bot { &[BOTS_PATH, BOT_DRIVER_PATH] } else { &[THREADS_PATH] };
    if !paths.contains(&request.uri().path()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    request.extensions_mut().insert(Caller(holder.thread_id));
    next.run(request).await
}

#[derive(Clone)]
struct Tools {
    hub: Weak<Hub>,
    tool_router: ToolRouter<Self>,
}

impl Tools {
    fn hub(&self) -> anyhow::Result<Arc<Hub>> {
        self.hub.upgrade().context("Your server is stopping.")
    }

    /// Runs `tool` with `request` for the caller, on `server` when it names another of the account's.
    async fn call<T: Serialize>(
        &self,
        parts: &Parts,
        tool: &str,
        server: Option<String>,
        request: &T,
    ) -> anyhow::Result<Value> {
        let (hub, caller) = (self.hub()?, caller(parts)?);
        let mut arguments = serde_json::to_value(request)?;
        if let Some(fields) = arguments.as_object_mut() {
            fields.remove("server");
        }
        match hub.other_server(server.as_deref()).await? {
            Some(server) => hub.forward_tool(&caller, &server, tool, arguments).await,
            None => hub.run_tool(&crate::hub::Caller::local(caller), tool, arguments).await,
        }
    }
}

impl Tools {
    /// A bot's: the threads' tools but `move_thread`, since a bot stays on its server, and its own.
    fn bot_tools() -> ToolRouter<Self> {
        let mut router = Self::tool_router() + Self::bot_router();
        router.remove_route("move_thread");
        router
    }
}

fn caller(parts: &Parts) -> anyhow::Result<String> {
    parts.extensions.get::<Caller>().map(|caller| caller.0.clone()).context("The caller has no thread.")
}

/// Claude Code loads the tool from the start, instead of behind its tool search.
fn always_loaded() -> MetaObject {
    MetaObject(json!({"anthropic/alwaysLoad": true}).as_object().cloned().unwrap_or_default())
}

fn answered<T: Serialize>(result: anyhow::Result<T>) -> CallToolResult {
    match result.and_then(|value| Ok(serde_json::to_string(&value)?)) {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
    }
}

#[tool_router]
impl Tools {
    /// Shows the user a Markdown message in this thread, exactly as written, before your turn ends.
    /// Use it for what the user must see in full mid-turn, such as a screenshot, a draft, a code
    /// block, or what a question you are about to ask refers to. Images, videos, files and programs
    /// in it show as in a reply. Don't repeat it in your reply.
    #[tool(
        name = "send_to_user",
        annotations(title = "Send a message to the user", read_only_hint = true),
        meta = always_loaded()
    )]
    async fn send_to_user(&self, Parameters(request): Parameters<SendToUser>) -> CallToolResult {
        sent_to_user(&request)
    }

    /// Highlights a short passage of a message for the user, lists it in the thread's Highlights tab,
    /// and alerts them. Use it when they ask for a highlight, or, rarely, for something important
    /// they would likely miss in a long thread. Never for progress or summaries.
    #[tool(name = "highlight_for_user", annotations(title = "Highlight for the user", read_only_hint = true))]
    async fn highlight_for_user(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<HighlightForUser>,
    ) -> CallToolResult {
        answered(self.call(&parts, "highlight_for_user", request.server.clone(), &request).await)
    }

    /// Lists what the user and the agents highlighted in your server's threads, the latest first:
    /// in all of them, the archived ones and the bots' chats too, or in one. Use it when the user
    /// asks about their highlights, or to find something they marked. Each comes with its
    /// `passage`, a `link` that shows the user where it is, who highlighted it and when, and the
    /// `thread_id`, `item_id` and `position` to read it at with read_thread. For what led up to it,
    /// give read_thread the position as `before_position`. `threads` says which threads they are in.
    #[tool(name = "list_highlights", annotations(title = "List highlights", read_only_hint = true))]
    async fn list_highlights(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ListHighlights>,
    ) -> CallToolResult {
        answered(self.call(&parts, "list_highlights", request.server.clone(), &request).await)
    }

    /// Reads a thread of this server: its messages, or everything that happened in it, a page at
    /// a time from the latest back. `next` in the answer is what to add to the same call for the
    /// next page, null when there is none. A message with `highlights` has passages the user or an
    /// agent marked as important. To point the user at a message, link to the thread's `reply_url`
    /// with the message's `item_id` after it, as `[how it starts](<reply_url><item_id>)`, or for
    /// words of it, to its `quote_url`, with those words, exactly as it says them, as the link's text.
    #[tool(name = "read_thread", annotations(title = "Read a thread", read_only_hint = true))]
    async fn read_thread(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ReadThread>,
    ) -> CallToolResult {
        let read = self.call(&parts, "read_thread", request.server.clone(), &request).await;
        answered(read.and_then(|read| from_linked(read, &request)))
    }

    /// How to write an openui-lang program: the language, Motile's components and functions, the
    /// tools a program calls and examples, in pages. Read every page before you write a program,
    /// once in a thread.
    #[tool(name = "openui_guide", annotations(title = "Read the OpenUI guide", read_only_hint = true))]
    async fn openui_guide(&self, Parameters(request): Parameters<OpenuiGuide>) -> CallToolResult {
        guide_page(&request)
    }

    /// Checks an openui-lang program, with or without its fence, as Motile's clients will read it:
    /// whether it is valid, its errors with hints, the names it references and never defines
    /// (`unresolved`) and the statements root can't reach (`orphans`). One with no root statement
    /// is a patch, checked merged over this thread's latest program. Call it before sending a
    /// program you aren't sure of.
    #[tool(name = "check_ui", annotations(title = "Check a program", read_only_hint = true))]
    async fn check_ui(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<CheckUi>,
    ) -> CallToolResult {
        answered(checked(self.hub(), &parts, &request))
    }

    /// The servers of the user's account: whether yours links to each, so that you can use it with
    /// `server` on the other tools, whether it answers, whether it is only on some of the time, and
    /// how many of your server's agents work there now. And its server groups with their members,
    /// which start_agent and create_thread take as `server`.
    #[tool(name = "list_servers", annotations(title = "List servers", read_only_hint = true))]
    async fn list_servers(&self) -> CallToolResult {
        let listed = async { self.hub()?.list_servers().await };
        answered(listed.await)
    }

    /// Asks the user to move your thread to another server of the account, with your work: your
    /// commits its remote doesn't have, what you haven't committed and your new files. Allowed, it
    /// moves once your turn ends and you go on there, in a worktree on your branch. When the user
    /// asks for the move, call this first and end your turn: anything else the work needs there can
    /// be brought over once you are there.
    #[tool(name = "move_thread", annotations(title = "Move your thread to another server"))]
    async fn move_thread(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<MoveThread>,
    ) -> CallToolResult {
        let moved = async {
            let hub = self.hub()?;
            let server =
                hub.other_server(Some(&request.server)).await?.context("Your thread is on that server already.")?;
            hub.ask_to_move(&caller(&parts)?, &server, request.reason).await
        };
        answered(moved.await)
    }

    /// Lists the accounts of your server you can start agents on: other Claude Code logins and
    /// Codex, with the models each offers, how much of its plan's limits it has used and the limit
    /// resets it holds. Yours is marked. With a gateway, it lists Gateway, which places agents on the gateway's accounts, and
    /// each of those accounts too, to pin an agent to.
    #[tool(name = "list_accounts", annotations(title = "List accounts", read_only_hint = true))]
    async fn list_accounts(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<OnServer>,
    ) -> CallToolResult {
        answered(self.call(&parts, "list_accounts", request.server.clone(), &request).await)
    }

    /// Gives you the cua-driver tools, which see and use the apps on this server's screen: their
    /// windows, buttons, menus and text. Unless they are loaded already, call it first when a task needs
    /// an app's interface, or a look at the screen. You keep them for the rest of this thread.
    #[tool(name = "use_screen", annotations(title = "Use the screen", read_only_hint = true))]
    async fn use_screen(&self, Extension(parts): Extension<Parts>) -> CallToolResult {
        let loaded = async { self.hub()?.use_screen(&caller(&parts)?).await };
        match loaded.await {
            Ok(names) => CallToolResult::success(vec![ContentBlock::text(format!(
                "The cua-driver tools are loaded. Use them from your next step on: their names start with `{names}`."
            ))]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        }
    }

    /// Spends one of an account's limit resets, refilling its usage limits now. Resets are scarce,
    /// so only use one if the user allowed it earlier. Otherwise, ask them first.
    #[tool(name = "use_limit_reset", annotations(title = "Use a limit reset", destructive_hint = true))]
    async fn use_limit_reset(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<UseLimitReset>,
    ) -> CallToolResult {
        let used = async {
            let hub = self.hub()?;
            hub.use_reset_for(&caller(&parts)?, request.account.as_deref(), request.reset.as_deref()).await
        };
        answered(used.await)
    }

    /// Starts an agent in a thread of its own on one of your server's accounts, another Claude Code
    /// login or Codex, to work on a task while you go on. It is given only `prompt`, none of this
    /// conversation, so say everything it needs. It works in your folder unless `worktree` is set.
    /// Without `wait` this returns at once, and you are told when the agent finishes or asks
    /// something: end your turn then instead of checking on it. With `wait` it returns when the
    /// agent finishes, asks a question, or `timeout_seconds` pass, which never stops the agent.
    /// With `server` it starts there, in `project` or the project with your repository, as a thread
    /// of its own that the user's sidebar lists, not one under yours; you are still told how it does.
    #[tool(name = "start_agent", annotations(title = "Start an agent"))]
    async fn start_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<StartAgent>,
    ) -> CallToolResult {
        let started = async {
            let mut request = request;
            if let Some(placed) = self.hub()?.place_on_group(request.server.as_deref()).await? {
                (request.server, request.server_group) = (placed.server, Some(placed.group));
            }
            self.call(&parts, "start_agent", request.server.clone(), &request).await
        };
        answered(started.await)
    }

    /// How the agents you started are doing, or any threads of your server, with the last reply of
    /// each that has finished, and the questions or the tool call each waits with. Each says what
    /// it does now, its tool calls, how long it has worked, and how full its context is when its
    /// agent has said. With `wait`, returns once all of them have finished, one asks something, or
    /// `timeout_seconds` pass.
    #[tool(name = "agent_status", annotations(title = "Check on agents", read_only_hint = true))]
    async fn agent_status(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<AgentStatus>,
    ) -> CallToolResult {
        answered(self.call(&parts, "agent_status", request.server.clone(), &request).await)
    }

    /// Gives an agent you started, or any thread of your server with no more access than you, another
    /// message. It starts the agent's next turn, or reaches an agent you started at once while it
    /// works; another thread takes it after the turn it works on. You are told when that turn ends.
    #[tool(name = "message_agent", annotations(title = "Message an agent"))]
    async fn message_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(mut request): Parameters<MessageAgent>,
    ) -> CallToolResult {
        let sent = async {
            request.chain = self.hub()?.ask_chain(&caller(&parts)?).await;
            self.call(&parts, "message_agent", request.server.clone(), &request).await
        };
        answered(sent.await)
    }

    /// Asks one of your server's bots something, as a message in its chat from you. It answers in
    /// its own time, after the turn it works on, and you are told its reply when its turn ends. Ask
    /// only when the user wants you to: naming a bot only points you at it, and read_thread reads
    /// its chat.
    #[tool(name = "ask_bot", annotations(title = "Ask a bot"))]
    async fn ask_bot(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(mut request): Parameters<AskBot>,
    ) -> CallToolResult {
        let asked = async {
            let hub = self.hub()?;
            request.chain = hub.ask_chain(&caller(&parts)?).await;
            self.call(&parts, "ask_bot", request.server.clone(), &request).await
        };
        answered(asked.await)
    }

    /// Answers the questions an agent you started asks, or the agent of any thread of your server
    /// with no more access than you, each question's text to the answer.
    #[tool(name = "answer_agent", annotations(title = "Answer an agent"))]
    async fn answer_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<AnswerAgent>,
    ) -> CallToolResult {
        answered(self.call(&parts, "answer_agent", request.server.clone(), &request).await)
    }

    /// Allows or refuses the tool call or the plan a thread waits with, which agent_status and the
    /// notice you are given show with its approval_id: a thread you started, with start_agent or
    /// create_thread, or one those started. The user allows what the user's threads ask. Allowing
    /// needs full access, yours and the thread's; with less, ask the user to allow it in its thread.
    #[tool(name = "approve_agent", annotations(title = "Approve an agent's tool call"))]
    async fn approve_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ApproveAgent>,
    ) -> CallToolResult {
        answered(self.call(&parts, "approve_agent", request.server.clone(), &request).await)
    }

    /// Stops an agent you started and the agents it started, or any thread of your server with no
    /// more access than you.
    #[tool(name = "stop_agent", annotations(title = "Stop an agent"))]
    async fn stop_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<StopAgent>,
    ) -> CallToolResult {
        answered(self.call(&parts, "stop_agent", request.server.clone(), &request).await)
    }

    /// Compacts the context of an agent you started, or of any thread of your server with no more
    /// access than you: its agent summarizes its conversation so far, which frees the context that
    /// agent_status says is full. An agent at work compacts once its turn ends. You are told when
    /// it has, as for a message.
    #[tool(name = "compact_agent", annotations(title = "Compact an agent's context"))]
    async fn compact_agent(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<CompactAgent>,
    ) -> CallToolResult {
        answered(self.call(&parts, "compact_agent", request.server.clone(), &request).await)
    }

    /// Starts a thread of its own, which the user's sidebar lists, as the user starts one: not an
    /// agent of yours, so you aren't told how it does. Follow it with agent_status if you need to.
    /// It works in its project's folder unless `worktree` is set.
    #[tool(name = "create_thread", annotations(title = "Create a thread"))]
    async fn create_thread(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<CreateThread>,
    ) -> CallToolResult {
        let created = async {
            let mut request = request;
            if let Some(placed) = self.hub()?.place_on_group(request.server.as_deref()).await? {
                (request.server, request.server_group) = (placed.server, Some(placed.group));
            }
            self.call(&parts, "create_thread", request.server.clone(), &request).await
        };
        answered(created.await)
    }

    /// Forks a thread, yours or one of your server's with no more access than you: a thread of its own,
    /// which the user's sidebar lists, that goes on from its conversation up to the end of a turn, on
    /// the same account and in the same folder. What is said there doesn't reach the thread it is
    /// from until it is merged back. You aren't told how it does: follow it with agent_status.
    #[tool(name = "fork_thread", annotations(title = "Fork a thread"))]
    async fn fork_thread(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ForkThread>,
    ) -> CallToolResult {
        answered(self.call(&parts, "fork_thread", request.server.clone(), &request).await)
    }

    /// Merges a fork back into the thread it was forked from: that thread's agent is told what was
    /// said and done in the fork with its next message, and starts no turn before. Both must be idle.
    /// The fork stays, and can be merged back again once more was said in it.
    #[tool(name = "merge_back", annotations(title = "Merge a fork back"))]
    async fn merge_back(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<MergeBack>,
    ) -> CallToolResult {
        answered(self.call(&parts, "merge_back", request.server.clone(), &request).await)
    }

    /// Lists your server's threads, the last active first, or searches them with `query`, by their
    /// titles and what was said in them, the best first. Each comes with what agent_status says of
    /// its work, and one found by a message with `found`: an excerpt of its best message, a `link` that
    /// shows the user that message, and the `item_id` and `position` to read it at with read_thread.
    /// For what led up to it, give read_thread the position as `before_position`, for what came after
    /// it, as `after_position`.
    #[tool(name = "list_threads", annotations(title = "List threads", read_only_hint = true))]
    async fn list_threads(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ListThreads>,
    ) -> CallToolResult {
        answered(self.call(&parts, "list_threads", request.server.clone(), &request).await)
    }

    /// Changes a thread's title, model, effort, account, access, archive, snooze or project: yours,
    /// or one of your server's with no more access than you. A field not given stays as it is.
    #[tool(name = "update_thread", annotations(title = "Update a thread"))]
    async fn update_thread(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<UpdateThread>,
    ) -> CallToolResult {
        answered(self.call(&parts, "update_thread", request.server.clone(), &request).await)
    }

    /// The messages that wait for a thread's agent to take them. `send_now` gives one to the agent
    /// at once, `cancel` takes it back, in a thread with no more access than you.
    #[tool(name = "thread_queue", annotations(title = "Manage a thread's queue"))]
    async fn thread_queue(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ThreadQueue>,
    ) -> CallToolResult {
        answered(self.call(&parts, "thread_queue", request.server.clone(), &request).await)
    }

    /// Your server's projects, the folders its threads work in.
    #[tool(name = "list_projects", annotations(title = "List projects", read_only_hint = true))]
    async fn list_projects(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<OnServer>,
    ) -> CallToolResult {
        answered(self.call(&parts, "list_projects", request.server.clone(), &request).await)
    }

    /// Adds a project to your server: a folder that is there with `path`, a new empty repository with
    /// `name`, or a clone of a GitHub repository with `repo`. Give one of them.
    #[tool(name = "add_project", annotations(title = "Add a project"))]
    async fn add_project(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<AddProject>,
    ) -> CallToolResult {
        answered(self.call(&parts, "add_project", request.server.clone(), &request).await)
    }

    /// What GitHub says of a thread's pull request, or of another one of its repository by number:
    /// its state, checks, review and latest activity.
    #[tool(name = "read_pull_request", annotations(title = "Read a pull request", read_only_hint = true))]
    async fn read_pull_request(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<ReadPullRequest>,
    ) -> CallToolResult {
        answered(self.call(&parts, "read_pull_request", request.server.clone(), &request).await)
    }

    /// Links a pull request to a thread, yours unless `thread_id` is given, or unlinks its own. With
    /// `watch` its agent is told when the pull request's checks finish, someone comments on it or it
    /// starts to conflict; the thread is settled once it merges.
    #[tool(name = "link_pull_request", annotations(title = "Link a pull request"))]
    async fn link_pull_request(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<LinkPullRequest>,
    ) -> CallToolResult {
        answered(self.call(&parts, "link_pull_request", request.server.clone(), &request).await)
    }

    /// What git says about the folder a thread works in, yours unless `thread_id` is given: its
    /// branch, how far it is from the remote, and the files that changed.
    #[tool(name = "git_status", annotations(title = "Read git status", read_only_hint = true))]
    async fn git_status(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<GitStatusOf>,
    ) -> CallToolResult {
        answered(self.call(&parts, "git_status", request.server.clone(), &request).await)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    /// `use_screen` is listed only for the agents that get the cua-driver tools with it.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, rmcp::ErrorData> {
        let thread_id = context.extensions.get::<Parts>().and_then(|parts| caller(parts).ok());
        let on_request = match self.hub.upgrade().zip(thread_id) {
            Some((hub, thread_id)) => hub.gets_screen_on_request(&thread_id).await,
            None => false,
        };
        let mut tools = self.tool_router.list_all();
        tools.retain(|tool| on_request || tool.name != USE_SCREEN);
        let listed = ListToolsResult::with_all_items(tools);
        Ok(match context.protocol_version().is_some_and(|version| version >= ProtocolVersion::V_2026_07_28) {
            true => listed.with_ttl_ms(0).with_cache_scope(CacheScope::Private),
            false => listed,
        })
    }
}

fn sent_to_user(request: &SendToUser) -> CallToolResult {
    if request.message.trim().is_empty() {
        return CallToolResult::error(vec![ContentBlock::text("The message is empty.")]);
    }
    CallToolResult::success(vec![ContentBlock::text("Shown to the user.")])
}

fn guide_page(request: &OpenuiGuide) -> CallToolResult {
    let page = request.page.unwrap_or(1);
    match ui::guide_page(page) {
        Some(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        None => CallToolResult::error(vec![ContentBlock::text(format!("The guide has no page {page}."))]),
    }
}

fn checked(hub: anyhow::Result<Arc<Hub>>, parts: &Parts, request: &CheckUi) -> anyhow::Result<Value> {
    let items = hub?.store().program_items(&caller(parts)?)?;
    Ok(serde_json::to_value(ui::check(&request.program, ui::latest(&items).as_deref()))?)
}

/// The tools only a bot's agent has, beside the threads' (`move_thread` aside): its description,
/// routines and pages.
#[tool_router(router = bot_router)]
impl Tools {
    /// Sets your one-line description, which the user sees under your name: what you are for.
    #[tool(name = "update_bot", annotations(title = "Update your description"))]
    async fn update_bot(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<UpdateBot>,
    ) -> CallToolResult {
        let updated = async {
            let (hub, chat_id) = (self.hub()?, caller(&parts)?);
            hub.describe_bot(&chat_id, &request.description).await?;
            Ok(json!({"description": request.description.trim()}))
        };
        answered(updated.await)
    }

    /// Your routines: what each tells you, when it runs, whether it is on, and how its last run went.
    #[tool(name = "list_routines", annotations(title = "List your routines", read_only_hint = true))]
    async fn list_routines(&self, Extension(parts): Extension<Parts>) -> CallToolResult {
        let listed = async { Ok(self.hub()?.routines_of_chat(&caller(&parts)?)?.1) };
        answered(listed.await)
    }

    /// Makes a routine: a prompt you are given by yourself, on a schedule or when what a command or
    /// a page returns changes. Times are in the user's time zone unless you name another.
    #[tool(name = "create_routine", annotations(title = "Make a routine"))]
    async fn create_routine(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<CreateRoutine>,
    ) -> CallToolResult {
        let created = async {
            let hub = self.hub()?;
            let (bot_id, _) = hub.routines_of_chat(&caller(&parts)?)?;
            let new = NewRoutine {
                id: None,
                name: request.name,
                prompt: request.prompt,
                trigger: request.trigger.into(),
                time_zone: request.time_zone,
                missed: request.missed.map(Into::into).unwrap_or_default(),
            };
            let (routine, check_returns_now) = hub.create_routine(&bot_id, new).await?;
            Ok(RoutineMade { routine, check_returns_now })
        };
        answered(created.await)
    }

    /// Changes a routine of yours, or switches it on or off. What you leave out stays as it is.
    #[tool(name = "update_routine", annotations(title = "Change a routine"))]
    async fn update_routine(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<UpdateRoutine>,
    ) -> CallToolResult {
        let updated = async {
            let hub = self.hub()?;
            let (bot_id, _) = hub.routines_of_chat(&caller(&parts)?)?;
            let change = RoutineChange {
                name: request.name,
                prompt: request.prompt,
                trigger: request.trigger.map(Into::into),
                time_zone: request.time_zone,
                missed: request.missed.map(Into::into),
                enabled: request.enabled,
            };
            let check_returns_now = hub.update_routine(&bot_id, &request.id, change).await?;
            let routines = hub.routines(&bot_id)?;
            let routine =
                routines.into_iter().find(|routine| routine.id == request.id).context("The routine is gone.")?;
            Ok(RoutineMade { routine, check_returns_now })
        };
        answered(updated.await)
    }

    /// Deletes a routine of yours. "Tidy memory" can only be switched off.
    #[tool(name = "delete_routine", annotations(title = "Delete a routine", destructive_hint = true))]
    async fn delete_routine(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<RoutineId>,
    ) -> CallToolResult {
        let deleted = async {
            let hub = self.hub()?;
            let (bot_id, _) = hub.routines_of_chat(&caller(&parts)?)?;
            hub.delete_routine(&bot_id, &request.id)?;
            Ok(json!({"deleted": request.id}))
        };
        answered(deleted.await)
    }

    /// Ends the routine's run that runs now quietly: you found nothing worth telling the user. The
    /// run folds away in your chat and the user isn't alerted. Then end your turn with one short line.
    #[tool(name = "nothing_new", annotations(title = "Nothing new"))]
    async fn nothing_new(&self, Extension(parts): Extension<Parts>) -> CallToolResult {
        let quiet = async {
            self.hub()?.nothing_new(&caller(&parts)?).await?;
            Ok(json!({"quiet": true}))
        };
        answered(quiet.await)
    }

    /// Saves a page: an openui-lang program the user opens apart from your chat, kept as
    /// pages/<slug>.oui in your home folder. Build one when the user wants something to look at
    /// again, and keep it current from your routines. It is checked first, as check_ui checks a
    /// program; one with errors isn't saved and they come back to fix. A program with no root
    /// statement is a patch, merged over the page's program. Its Query and Mutation tools run in
    /// your home folder whenever the user opens it.
    #[tool(name = "save_page", annotations(title = "Save a page"))]
    async fn save_page(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<SavePage>,
    ) -> CallToolResult {
        let saved = async {
            let hub = self.hub()?;
            let bot_id = hub.bot_of_page_tools(&caller(&parts)?)?;
            let draft = crate::pages::PageDraft {
                slug: request.slug,
                title: request.title,
                description: request.description.unwrap_or_default(),
                program: request.program,
            };
            hub.save_page(&bot_id, draft)
        };
        answered(saved.await)
    }

    /// Your pages: their slugs, titles, descriptions, when each was saved and by which routine.
    #[tool(name = "list_pages", annotations(title = "List your pages", read_only_hint = true))]
    async fn list_pages(&self, Extension(parts): Extension<Parts>) -> CallToolResult {
        let listed = async {
            let hub = self.hub()?;
            hub.pages(&hub.bot_of_page_tools(&caller(&parts)?)?)
        };
        answered(listed.await)
    }

    /// A page of yours with its program, to change it.
    #[tool(name = "read_page", annotations(title = "Read a page", read_only_hint = true))]
    async fn read_page(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<PageSlug>,
    ) -> CallToolResult {
        let read = async {
            let hub = self.hub()?;
            let (page, program) = hub.read_page(&hub.bot_of_page_tools(&caller(&parts)?)?, &request.slug)?;
            Ok(json!({"page": page, "program": program}))
        };
        answered(read.await)
    }

    /// Deletes a page of yours and its program.
    #[tool(name = "delete_page", annotations(title = "Delete a page", destructive_hint = true))]
    async fn delete_page(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(request): Parameters<PageSlug>,
    ) -> CallToolResult {
        let deleted = async {
            let hub = self.hub()?;
            hub.delete_page(&hub.bot_of_page_tools(&caller(&parts)?)?, &request.slug)?;
            Ok(json!({"deleted": request.slug}))
        };
        answered(deleted.await)
    }
}

/// The computer use driver of a bot's agent, on `BOT_DRIVER_PATH`: the server passes its calls on to
/// the bot's screen.
#[derive(Clone)]
struct BotDriver {
    hub: Weak<Hub>,
}

impl ServerHandler for BotDriver {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, rmcp::ErrorData> {
        let listed = async { self.hub.upgrade().context("Your server is stopping.")?.bot_driver_tools().await };
        let tools = listed.await.map_err(|error| rmcp::ErrorData::internal_error(format!("{error:#}"), None))?;
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let called = async {
            let hub = self.hub.upgrade().context("Your server is stopping.")?;
            let caller = context.extensions.get::<Parts>().context("The caller has no thread.").and_then(caller)?;
            hub.call_bot_driver(&caller, request).await
        };
        Ok(called
            .await
            .unwrap_or_else(|error| CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]).into()))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateRoutine {
    /// A short name the user sees, such as "Check the deploys".
    pub name: String,
    /// What you are told when it runs: what to do, and what to tell the user.
    pub prompt: String,
    pub trigger: TriggerInput,
    /// An IANA time zone for the times, only when they were given in another zone than the user's,
    /// such as UTC for a reset at 12:00 UTC. Left out, they are the user's.
    pub time_zone: Option<String>,
    /// What to do about a run missed while the server was off: run once when it is back (the
    /// default), or skip it.
    pub missed: Option<MissedInput>,
}

/// A routine made or changed, with what a watch's check returns now when it just ran.
#[derive(Serialize)]
struct RoutineMade {
    #[serde(flatten)]
    routine: Routine,
    #[serde(skip_serializing_if = "Option::is_none")]
    check_returns_now: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct UpdateRoutine {
    /// The routine's id, from list_routines.
    pub id: String,
    pub name: Option<String>,
    pub prompt: Option<String>,
    pub trigger: Option<TriggerInput>,
    pub time_zone: Option<String>,
    pub missed: Option<MissedInput>,
    /// Switches it on or off.
    pub enabled: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
pub struct RoutineId {
    /// The routine's id, from list_routines.
    pub id: String,
}

/// When a routine runs. Times are "HH:MM", 24-hour.
#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TriggerInput {
    /// Every day at a time.
    Daily { at: String },
    /// On some days of the week at a time; days are "mon" … "sun".
    Weekly { days: Vec<DayInput>, at: String },
    /// Every so many minutes. When they are whole days (1440 each), `at` sets the time of day. It
    /// first runs that many days after its last run, or after the day it was made when it hasn't run.
    Every { minutes: u32, at: Option<String> },
    /// Every so many minutes the server runs a shell command in your home folder, or fetches a
    /// page, and runs the routine only when what it returns changed, telling you what it returned.
    /// The check also runs once as you make or change it, and you are told what it returns now: the
    /// routine runs only when that changes, so what is already there now is yours to act on. A
    /// check that can't run is refused. Give `command` or `url`.
    Watch { command: Option<String>, url: Option<String>, every_minutes: u32 },
}

impl From<TriggerInput> for Trigger {
    fn from(input: TriggerInput) -> Self {
        match input {
            TriggerInput::Daily { at } => Self::Daily { at },
            TriggerInput::Weekly { days, at } => Self::Weekly { days: days.into_iter().map(Into::into).collect(), at },
            TriggerInput::Every { minutes, at } => Self::Every { minutes, at },
            TriggerInput::Watch { url: Some(url), every_minutes, .. } => {
                Self::Watch { check: WatchCheck::Url(url), every_minutes }
            }
            TriggerInput::Watch { command, every_minutes, .. } => {
                Self::Watch { check: WatchCheck::Command(command.unwrap_or_default()), every_minutes }
            }
        }
    }
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum DayInput {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl From<DayInput> for Day {
    fn from(input: DayInput) -> Self {
        Day::ALL[input as usize]
    }
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum MissedInput {
    RunOnce,
    Skip,
}

impl From<MissedInput> for MissedRuns {
    fn from(input: MissedInput) -> Self {
        match input {
            MissedInput::RunOnce => Self::RunOnce,
            MissedInput::Skip => Self::Skip,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SavePage {
    /// What names the page: lowercase letters, digits and dashes, such as "ci-health". Saving
    /// under a slug you have already replaces that page.
    pub slug: String,
    /// A few words the user sees, such as "CI health".
    pub title: String,
    /// One short line under the title: what it shows.
    pub description: Option<String>,
    /// The openui-lang program, with or without its fence.
    pub program: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct PageSlug {
    /// The page's slug, from list_pages.
    pub slug: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct UpdateBot {
    /// One short line, such as "Watches the deploys and tells you when one fails".
    pub description: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct SendToUser {
    /// Markdown, shown as written.
    pub message: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct HighlightForUser {
    /// Another server of your account, by its name or key from list_servers, to highlight in a thread
    /// there: give its `thread_id` too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The passage's first few words, exactly as written, or all of it when it is that short.
    pub start: String,
    /// Its last few words, exactly as written. Leave it out when `start` is all of it.
    pub end: Option<String>,
    /// `sent` for a message in the thread, the user's or yours. `upcoming` for one you write after
    /// this call, such as the reply you end your turn with. `sent` when not given.
    #[serde(rename = "where")]
    pub within: Option<Where>,
    /// Another thread the message is in, by its id. Yours when not given.
    pub thread_id: Option<String>,
    /// The message's id, when several read alike.
    pub item_id: Option<String>,
    /// Which of the places in that message that read alike, from 1.
    #[serde(rename = "match")]
    pub nth: Option<usize>,
}

#[derive(Serialize, Deserialize, JsonSchema, Default)]
pub struct ListHighlights {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Only those in this thread, by its id, or its first 8 characters or more, or a bot's id or name
    /// for its chat. `current` for the thread you work in. Every thread's when not given.
    pub thread_id: Option<String>,
    /// Only those in the threads of this project, by its id, name or folder.
    pub project: Option<String>,
    /// Only those with every word of it in the passage, in any order.
    pub query: Option<String>,
    /// Only those the user made, or those agents and bots made.
    pub by: Option<Highlighter>,
    /// How many, at most 100. 30 when not given. A page of long ones holds fewer.
    pub limit: Option<usize>,
    /// How many to skip, for the next page: `next_offset` of the last one.
    pub offset: Option<usize>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Highlighter {
    User,
    Agent,
}

impl Highlighter {
    pub fn of(by: &Actor) -> Self {
        match by {
            Actor::Agent { .. } | Actor::Bot { .. } => Self::Agent,
            Actor::User { .. } | Actor::Server { .. } | Actor::Unknown => Self::User,
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Sent,
    Upcoming,
}

#[derive(Deserialize, JsonSchema)]
pub struct UseLimitReset {
    /// The account whose reset to use, by its name or id from list_accounts. Yours when not given.
    pub account: Option<String>,
    /// The reset's id from list_accounts. The first one it can use now when not given.
    pub reset: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StartAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there. Or
    /// a server group, by its name or id, to start on the member that runs the fewest threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The group `server` named, which the new thread was started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub server_group: Option<String>,
    /// Everything the agent needs to know to do the task. It sees nothing of your conversation.
    pub prompt: String,
    /// A few words its thread is called by.
    pub title: Option<String>,
    /// The part it plays, such as "reviewer". Its prompt starts by telling it.
    pub role: Option<String>,
    /// The account it runs on, by its name or id from list_accounts. Yours when neither this nor
    /// `agent` is given. With a gateway, Gateway places the agent on whichever of the gateway's
    /// accounts has room, and you can pin it to one of them instead when you'd rather choose.
    pub account: Option<String>,
    /// "claude", "codex", "antigravity" or "opencode": that agent's default account, or yours when you are that agent.
    pub agent: Option<String>,
    /// A model the account offers, by its id, its name or the `model` of one of its `contexts`.
    /// Yours when it runs your agent, and the account's default otherwise.
    pub model: Option<String>,
    /// A reasoning effort the model offers. Without it, yours or the user's last chosen, or the
    /// strongest below it that the model offers.
    pub effort: Option<String>,
    /// "supervised", "accept_edits", "auto" or "full", never more than yours, which it has when
    /// this isn't given. Leave it unless the user asks: a supervised agent waits for the user at
    /// every action that needs approval.
    pub access: Option<String>,
    /// Works in a new git worktree from your branch instead of your folder. Changes you haven't
    /// committed aren't in it.
    #[serde(default)]
    pub worktree: bool,
    /// Returns once the agent finishes, asks a question, or `timeout_seconds` pass.
    #[serde(default)]
    pub wait: bool,
    /// How long `wait` waits: 600 when not given, at most 3600.
    pub timeout_seconds: Option<u64>,
    /// The same id for each retry of one request, so that a retry doesn't start a second agent.
    pub request_id: Option<String>,
    /// With `server`, or when you are a bot, the project it works in, by its id, name or folder from
    /// list_projects. Not given, the one with your repository, or for a bot a fresh empty folder in
    /// "No project": a bot names one only for work in its repository.
    pub project: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct OnServer {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct MoveThread {
    /// The server, by its name or key from list_servers.
    pub server: String,
    /// Why, in a sentence the user reads.
    pub reason: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct OpenuiGuide {
    /// The page, from 1, which it is when not given.
    page: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct CheckUi {
    /// The program's openui-lang text.
    program: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct AgentStatus {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The ids start_agent gave you, or the ids of any threads of your server. The first 8 characters
    /// of an id or more do too.
    pub ids: Vec<String>,
    /// Returns once all of them have finished, one asks a question, or `timeout_seconds` pass.
    #[serde(default)]
    pub wait: bool,
    /// How long `wait` waits: 600 when not given, at most 3600.
    pub timeout_seconds: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct MessageAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub id: String,
    pub text: String,
    /// The threads the message came through, which the server fills in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub chain: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct AskBot {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The bot's id or name.
    pub bot: String,
    /// What you ask it, with what it needs to know: it sees nothing of your conversation.
    pub question: String,
    /// The threads the question came through, which the server fills in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub chain: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct CompactAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct AnswerAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub id: String,
    /// Each question's text, as the agent asked it, to the answer.
    pub answers: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ApproveAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub id: String,
    /// The approval_id agent_status or the notice gave you, so that you allow only what you read.
    pub approval_id: String,
    /// `true` allows it, `false` refuses it.
    pub allow: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StopAgent {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct CreateThread {
    /// Another server of your account, by its name or key from list_servers, to do this there. Or
    /// a server group, by its name or id, to start on the member that runs the fewest threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The group `server` named, which the new thread was started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub server_group: Option<String>,
    /// The thread's first message: everything its agent needs to know. It sees nothing of your
    /// conversation.
    pub prompt: String,
    /// A few words the thread is called by. Its first message names it when this isn't given.
    pub title: Option<String>,
    /// The project it works in, by its id, name or folder from list_projects. Not given, yours, or
    /// for a bot a fresh empty folder in "No project": a bot names one only for work in its repository.
    pub project: Option<String>,
    /// The account it runs on, by its name or id from list_accounts. Yours when neither this nor
    /// `agent` is given.
    pub account: Option<String>,
    /// "claude", "codex", "antigravity" or "opencode": that agent's default account, or yours when you are that agent.
    pub agent: Option<String>,
    /// A model the account offers, by its id, its name or the `model` of one of its `contexts`.
    /// Yours when it runs your agent, and the account's default otherwise.
    pub model: Option<String>,
    /// A reasoning effort the model offers. Without it, yours or the user's last chosen, or the
    /// strongest below it that the model offers.
    pub effort: Option<String>,
    /// "supervised", "accept_edits", "auto" or "full", never more than yours, which it has when
    /// this isn't given. Leave it unless the user asks.
    pub access: Option<String>,
    /// Works in a new git worktree on a branch of its own instead of the project's folder.
    #[serde(default)]
    pub worktree: bool,
    /// The branch the worktree starts from: yours when the thread is in your project, the project's
    /// otherwise.
    pub base: Option<String>,
    /// The same id for each retry of one request, so that a retry doesn't start a second thread.
    pub request_id: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ForkThread {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more. Yours when not given.
    pub thread_id: Option<String>,
    /// An item of the turn to fork it after, by its `item_id` from read_thread. The last finished turn
    /// when not given.
    pub item_id: Option<String>,
    /// The fork's first message. Without it, the fork waits for the user's.
    pub prompt: Option<String>,
    /// What the fork is called. "<the thread's title> fork" when not given.
    pub title: Option<String>,
    /// The same id for each retry of one request, so that a retry doesn't fork it twice.
    pub request_id: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct MergeBack {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The fork's id, or its first 8 characters or more.
    pub thread_id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ListThreads {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Only the threads of this project, by its id, name or folder.
    pub project: Option<String>,
    /// Only the threads with every word of it in their title or in one of their messages, in any
    /// order. A few telling words find more than a sentence. Messages are only searched with a word
    /// of three letters or more.
    pub query: Option<String>,
    /// Archived threads too, which finished work often is in.
    #[serde(default)]
    pub archived: bool,
    /// The threads agents started too, which the user's sidebar doesn't list.
    #[serde(default)]
    pub agents: bool,
    /// How many, at most 100. 30 when not given.
    pub limit: Option<usize>,
    /// How many to skip, for the next page: `next_offset` of the last one.
    pub offset: Option<usize>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct UpdateThread {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more. Yours when not given.
    pub thread_id: Option<String>,
    pub title: Option<String>,
    /// A model its account offers; empty for the account's default.
    pub model: Option<String>,
    /// A reasoning effort the model offers; empty for the model's default.
    pub effort: Option<String>,
    /// Moves it to another account, by its name or id from list_accounts. Its agent goes on with
    /// the conversation so far.
    pub account: Option<String>,
    /// "supervised", "accept_edits", "auto" or "full", never more than yours.
    pub access: Option<String>,
    /// `true` archives it, `false` brings it back.
    pub archived: Option<bool>,
    /// Snoozes it until then, an RFC 3339 time. A time that has passed wakes it.
    pub snoozed_until: Option<String>,
    /// Moves it, idle, to another project of its server, by its name or id from list_projects: into
    /// the project's folder, or a new empty folder of its own for "No project". Its files stay
    /// where they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum QueueAction {
    List,
    SendNow,
    Cancel,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ThreadQueue {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more.
    pub thread_id: String,
    pub action: QueueAction,
    /// The message `send_now` and `cancel` act on, as `list` names it.
    pub message_id: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct AddProject {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// A folder on your server.
    pub path: Option<String>,
    /// The name of a new project, made where your server keeps new projects, with a git repository.
    pub name: Option<String>,
    /// A GitHub repository to clone, as owner/name.
    pub repo: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ReadPullRequest {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread whose repository it is in, by its id or its first 8 characters or more. Yours when
    /// not given.
    pub thread_id: Option<String>,
    /// The pull request's number. The thread's own when not given.
    pub number: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct LinkPullRequest {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more. Yours when not given.
    pub thread_id: Option<String>,
    /// The pull request to link, by its number in the thread's repository.
    pub number: Option<u64>,
    /// Unlinks the thread's pull request.
    #[serde(default)]
    pub unlink: bool,
    /// `true` has the thread's agent told what happens on its open pull request, `false` stops it.
    pub watch: Option<bool>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct GitStatusOf {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more. Yours when not given.
    pub thread_id: Option<String>,
    /// Asks the remote first, to say how far behind the branch is.
    #[serde(default)]
    pub fetch: bool,
}

#[derive(Serialize, Deserialize, JsonSchema, Default)]
pub struct ReadThread {
    /// Another server of your account, by its name or key from list_servers, to do this there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The thread's id, or its first 8 characters or more, or a bot's id or name for its chat.
    /// `current` for the thread you work in. A bot leaves it empty for its own chat.
    #[serde(default)]
    pub thread_id: String,
    /// `messages` for what the user and the agents said, the plans they made and the errors that
    /// stopped them, `activity` for everything, the agents' tool calls and the agents they started
    /// included.
    #[serde(default)]
    pub view: View,
    /// Only items before this position, the latest of them first. With neither position, the
    /// thread's latest.
    pub before_position: Option<i64>,
    /// Only items after this position, the earliest of them first. -1 to start from the first.
    /// With `before_position`, the items between the two.
    // Named `after` before, which running agents still send and servers not yet updated still read.
    #[serde(rename(serialize = "after"), alias = "after")]
    pub after_position: Option<i64>,
    /// How many items, at most 100. 50 when not given. A page of long items holds fewer.
    pub limit: Option<usize>,
    /// Only this item.
    pub item_id: Option<String>,
    /// Where each item's text starts, in characters. Page through a long one with
    /// `next_text_offset`.
    pub text_offset: Option<usize>,
    /// How much of each item's text, at most 20,000 characters. 4,000 when not given.
    pub max_chars_per_item: Option<usize>,
}

impl ReadThread {
    fn reads_back(&self) -> bool {
        self.before_position.is_some() || self.after_position.is_none()
    }
}

#[derive(Serialize, Deserialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    Messages,
    Activity,
}

/// A page of the thread's items, the oldest first, with what to add to the same call for the next, and
/// how the addresses of its messages start on `server`, this one.
pub fn read_thread(store: &Store, server: Option<&str>, request: &ReadThread) -> anyhow::Result<Value> {
    let thread_id = &request.thread_id;
    let thread = store.thread_summary(thread_id)?.context("No thread on this server has that id.")?;
    let mut thread = json!({"id": thread_id, "title": thread.title, "project": thread.project,
                            "agent": agent_name(thread.agent), "model": thread.model});
    if let Some(server) = server {
        thread["reply_url"] = json!(quotes::url(Kind::Reply, server, thread_id, ""));
        thread["quote_url"] = json!(quotes::url(Kind::Quote, server, thread_id, ""));
    }
    let limit = request.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let room = PAGE_BYTES.saturating_sub(json_bytes(&thread) + CUT_NOTE.len() + ENVELOPE_BYTES);
    let mut page = Page { entries: Vec::new(), room, more: false };
    let back = request.reads_back();
    match &request.item_id {
        Some(item_id) => {
            let item = store.item(thread_id, item_id)?.context("That thread has no item with that id.")?;
            page.add(&item, request);
        }
        None => {
            let after = request.after_position.and_then(|position| u64::try_from(position).ok());
            let from = match request.before_position {
                Some(position) => u64::try_from(position).ok().and_then(|position| position.checked_sub(1)),
                None if back => Some(u64::MAX),
                None => after.map_or(Some(0), |position| position.checked_add(1)),
            };
            if let Some(from) = from {
                store.walk_items(thread_id, from, back, |item| {
                    if back && after.is_some_and(|after| item.seq <= after) {
                        return false;
                    }
                    if !shown(&item, request.view) {
                        return true;
                    }
                    page.more = page.entries.len() == limit || !page.add(&item, request);
                    !page.more
                })?;
            }
        }
    }
    let reached = page.entries.last().map(|entry| entry["position"].clone());
    let next = reached.filter(|_| page.more).map(|reached| match (back, request.after_position) {
        (true, Some(after)) => json!({"after_position": after, "before_position": reached}),
        (true, None) => json!({"before_position": reached}),
        (false, _) => json!({"after_position": reached}),
    });
    if back {
        page.entries.reverse();
    }
    let cut = page.entries.iter().any(|entry| entry["text_truncated"] == true);
    let mut read = json!({"thread": thread, "items": page.entries, "next": next});
    if cut {
        read["note"] = json!(CUT_NOTE);
    }
    Ok(read)
}

/// The entries of a page as it fills, and the bytes it has left.
struct Page {
    entries: Vec<Value>,
    room: usize,
    more: bool,
}

impl Page {
    /// Adds the item unless the page is too full for it. The first one always fits, its text cut.
    fn add(&mut self, item: &Item, request: &ReadThread) -> bool {
        let offset = request.text_offset.unwrap_or(0);
        let mut max_chars = request.max_chars_per_item.unwrap_or(DEFAULT_CHARS).clamp(1, MAX_CHARS);
        let mut added = entry(item, offset, max_chars);
        let mut bytes = json_bytes(&added) + 1;
        while self.entries.is_empty() && bytes > self.room && max_chars > 1 {
            max_chars = (max_chars * self.room / bytes).clamp(1, max_chars - 1);
            added = entry(item, offset, max_chars);
            bytes = json_bytes(&added) + 1;
        }
        if !self.entries.is_empty() && bytes > self.room {
            return false;
        }
        self.room = self.room.saturating_sub(bytes);
        self.entries.push(added);
        true
    }
}

pub(crate) fn json_bytes(value: &Value) -> usize {
    value.to_string().len()
}

/// What a linked server answered. One from before `next` only reads on from a position, so it is
/// never taken for the latest page.
fn from_linked(read: Value, request: &ReadThread) -> anyhow::Result<Value> {
    if read.get("next").is_some() || request.item_id.is_some() {
        return Ok(read);
    }
    if request.reads_back() {
        bail!(
            "That server needs an update to read a thread back from its latest. Until then, read it from its start \
             with `after_position` -1."
        );
    }
    let mut read = read;
    let next = (read["has_more"] == true).then(|| json!({"after_position": read["next_position"]}));
    read["next"] = json!(next);
    Ok(read)
}

fn shown(item: &Item, view: View) -> bool {
    if view == View::Activity {
        return true;
    }
    let message = match &item.kind {
        ItemKind::User { .. } | ItemKind::Assistant { .. } | ItemKind::Notice { .. } | ItemKind::Error { .. } => true,
        ItemKind::Tool { call } => call.name == PLAN_TOOL || call.sent_to_user().is_some(),
        _ => false,
    };
    message && item.parent.is_none()
}

fn entry(item: &Item, offset: usize, max_chars: usize) -> Value {
    let (kind, status, text) = described(item);
    let length = text.chars().count();
    let slice: String = text.chars().skip(offset).take(max_chars).collect();
    let end = offset.saturating_add(max_chars);
    let created_at = chrono::DateTime::from_timestamp_millis((item.created_at * 1000.0) as i64);
    let mut read = json!({
        "position": item.seq,
        "item_id": item.id,
        "parent": item.parent,
        "type": kind,
        "status": status,
        "text": slice,
        "text_truncated": end < length,
        "next_text_offset": (end < length).then_some(end),
        "created_at": created_at.map(|at| at.to_rfc3339()),
    });
    let highlights: Vec<Value> = highlights::passages(item)
        .into_iter()
        .map(|(highlight, passage)| {
            let passage = cut(&passage, max_chars.min(PASSAGE_CHARS));
            json!({"passage": passage, "by": Highlighter::of(&highlight.by)})
        })
        .collect();
    if !highlights.is_empty() {
        read["highlights"] = json!(highlights);
    }
    read
}

/// The text up to so many characters, with "…" where it was cut.
pub(crate) fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn described(item: &Item) -> (&'static str, &'static str, String) {
    match &item.kind {
        ItemKind::User { text, attachments, context, programs, side_chats, .. } => {
            let told = crate::thread_links::told(ui::told(text, context.as_ref(), programs), side_chats);
            ("user", "done", crate::hub::with_marked_attachments(told, attachments))
        }
        ItemKind::Assistant { text } => match &item.actor {
            Actor::Bot { name, .. } => ("assistant", "done", format!("{name}: {text}")),
            _ => ("assistant", "done", text.clone()),
        },
        ItemKind::Thinking { text } => ("thinking", "done", text.clone()),
        ItemKind::Tool { call } if let Some(message) = call.sent_to_user() => ("assistant", "done", message),
        ItemKind::Tool { call } => {
            let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
            let output = call.output.as_deref().map(|output| format!("\n{output}")).unwrap_or_default();
            let status = tool_status(call.status);
            match call.name.as_str() {
                "Bash" | "PowerShell" => {
                    ("command", status, format!("$ {}{output}", input["command"].as_str().unwrap_or_default()))
                }
                PLAN_TOOL => ("plan", status, input["plan"].as_str().unwrap_or_default().to_string()),
                name => ("tool", status, format!("{name} {}{output}", call.input)),
            }
        }
        ItemKind::Error { message, .. } => ("error", "done", message.clone()),
        ItemKind::TurnEnd { summary } if summary.stopped => ("turn_end", "done", "Turn stopped".to_string()),
        ItemKind::TurnEnd { .. } => ("turn_end", "done", "Turn ended".to_string()),
        ItemKind::Handoff { from, to, .. } => ("handoff", "done", format!("{} → {}", end_name(from), end_name(to))),
        ItemKind::Forked { thread_id, title, .. } => {
            ("forked", "done", format!("Forked from the thread \"{title}\" ({thread_id})"))
        }
        ItemKind::MergedBack { thread_id, title, .. } => {
            ("merged_back", "done", format!("The fork \"{title}\" ({thread_id}) was merged back"))
        }
        ItemKind::Notice { text, .. } => ("notice", "done", text.clone()),
        ItemKind::Compaction { before, after } => {
            let tokens = |count: &Option<u64>| count.map_or("?".to_string(), |count| count.to_string());
            ("compaction", "done", format!("Context compacted from {} to {} tokens", tokens(before), tokens(after)))
        }
        ItemKind::MemorySaved => ("memory_saved", "done", "Memory saved; a new session started".to_string()),
        ItemKind::RoutineRun { name, outcome, .. } => {
            let how = outcome.map_or("running", |outcome| match outcome {
                RunOutcome::Done => "done",
                RunOutcome::NothingNew => "nothing new",
                RunOutcome::Failed => "failed",
                RunOutcome::Skipped => "skipped",
            });
            ("routine_run", "done", format!("The routine \"{name}\" ran: {how}"))
        }
        ItemKind::MemberTurn { name, quiet, .. } => {
            let how = if *quiet { "had nothing to add" } else { "answered" };
            ("member_turn", "done", format!("{name} {how}"))
        }
        ItemKind::Unknown => ("unknown", "done", String::new()),
    }
}

fn end_name(end: &HandoffEnd) -> String {
    end.name.clone().or_else(|| end.model.clone()).unwrap_or_else(|| agent_name(end.agent).to_string())
}

fn agent_name(agent: Agent) -> &'static str {
    crate::agent_accounts::agent_name(agent)
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{Actor, Highlight, Thread, ToolCall, ToolStatus};

    use super::*;
    use crate::store::{StoredThread, TitleSource};

    /// A bot's agent is served every tool a thread's is but move_thread, and is told it has them.
    #[test]
    fn a_bot_is_served_the_threads_tools_but_move_thread_and_its_own() {
        let served = |router: ToolRouter<Tools>| -> Vec<String> {
            router.list_all().into_iter().map(|tool| format!("mcp__{SERVER_NAME}__{}", tool.name)).collect()
        };
        let (threads, bots) = (served(Tools::tool_router()), served(Tools::bot_tools()));
        assert!(TOOLS.iter().all(|tool| threads.iter().any(|served| served == tool)), "{threads:?}");
        assert!(BOT_TOOLS.iter().all(|tool| bots.iter().any(|served| served == tool)), "{bots:?}");
        let moving = "mcp__motile__move_thread";
        assert!(threads.iter().filter(|tool| *tool != moving).all(|tool| bots.contains(tool)), "{bots:?}");
        assert!(!bots.iter().any(|tool| tool == moving) && !BOT_TOOLS.contains(&moving));
        let told: Vec<&str> = TOOLS.into_iter().filter(|tool| *tool != moving).collect();
        assert!(told.iter().all(|tool| BOT_TOOLS.contains(tool)), "a bot is told it has the threads' tools");
    }

    fn store_with_thread() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        let thread = Thread {
            id: "t".into(),
            title: "Fix the login".into(),
            project_id: "p".into(),
            cwd: "/tmp".into(),
            agent: Agent::Codex,
            agent_account: "codex".into(),
            model: Some("gpt-6.1-sol".into()),
            effort: None,
            access: Default::default(),
            created_at: 0.0,
            updated_at: 0.0,
            archived_at: None,
            snoozed_until: None,
            woke_at: None,
            position: 0.0,
            working_position: 0.0,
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
            server_group: None,
            terminals: Vec::new(),
            dialogs: Vec::new(),
            goal: None,
            rev: 0,
        };
        let stored = StoredThread {
            thread,
            session_id: None,
            title_source: TitleSource::User,
            next_seq: 0,
            worktree: None,
            reports: false,
            started_by: None,
            started_on: None,
            bot_id: None,
            group_id: None,
        };
        store.save_thread(&stored).unwrap();
        let call = |name: &str, input: &str| ToolCall {
            id: String::new(),
            name: name.into(),
            input: input.into(),
            output: Some("ok".into()),
            status: ToolStatus::Succeeded,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        let kinds = [
            ItemKind::User {
                text: "Fix the login".into(),
                attachments: vec![],
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            },
            ItemKind::Thinking { text: "hmm".into() },
            ItemKind::Tool { call: call("Bash", r#"{"command":"cargo test"}"#) },
            ItemKind::Tool { call: call("Read", r#"{"file_path":"/a"}"#) },
            ItemKind::Assistant { text: "x".repeat(25) },
            ItemKind::TurnEnd { summary: Default::default() },
        ];
        for (seq, kind) in kinds.into_iter().enumerate() {
            let item = Item {
                id: format!("i{seq}"),
                seq: seq as u64,
                rev: 1,
                created_at: 0.0,
                media: vec![],
                files: Vec::new(),
                parent: None,
                actor: Default::default(),
                ui: Default::default(),
                highlights: Vec::new(),
                kind,
            };
            store.save_item("t", &item).unwrap();
        }
        (folder, store)
    }

    fn read(store: &Store, request: ReadThread) -> Value {
        read_thread(store, None, &request).unwrap()
    }

    #[test]
    fn the_messages_and_the_activity_are_read_a_page_at_a_time() {
        let (_folder, store) = store_with_thread();
        let messages = read(&store, ReadThread { thread_id: "t".into(), ..Default::default() });
        assert_eq!(
            messages["thread"],
            json!({"id": "t", "title": "Fix the login", "project": "", "agent": "Codex", "model": "gpt-6.1-sol"})
        );
        let types: Vec<&str> =
            messages["items"].as_array().unwrap().iter().map(|item| item["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["user", "assistant"]);
        assert_eq!((messages.get("next"), messages.get("note")), (Some(&Value::Null), None));

        let request = |after_position| ReadThread {
            thread_id: "t".into(),
            view: View::Activity,
            after_position: Some(after_position),
            limit: Some(2),
            ..Default::default()
        };
        let first = read(&store, request(-1));
        assert_eq!(first["items"][1]["text"], "hmm");
        assert_eq!(first["next"], json!({"after_position": 1}));
        let second = read(&store, request(1));
        assert_eq!(second["items"][0]["text"], "$ cargo test\nok");
        assert_eq!(second["items"][0]["status"], "succeeded");
        assert_eq!(second["items"][1]["text"], "Read {\"file_path\":\"/a\"}\nok");
        let last = read(&store, request(4));
        assert_eq!(last["items"][0]["text"], "Turn ended");
        assert_eq!(last["next"], Value::Null);
    }

    #[test]
    fn a_thread_says_how_to_link_to_its_messages_within_its_page() {
        let (_folder, store) = store_with_thread();
        let request = ReadThread { thread_id: "t".into(), ..Default::default() };
        let read = read_thread(&store, Some("s1"), &request).unwrap();
        let address = |key: &str| format!("{}msg_1#1", read["thread"][key].as_str().unwrap());
        assert_eq!(address("reply_url"), "motile://reply/s1/t/msg_1#1");
        let quoted = &quotes::pointers(&format!("[Fix the login]({})", address("quote_url")))[0];
        assert_eq!((quoted.kind, quoted.thread_id.as_str(), quoted.item_id.as_str()), (Kind::Quote, "t", "msg_1#1"));
    }

    #[test]
    fn a_message_comes_with_what_was_highlighted_in_it() {
        let (_folder, store) = store_with_thread();
        let mut item = store.item("t", "i4").unwrap().unwrap();
        item.kind = ItemKind::Assistant { text: format!("It **ships** Friday. {}", "x".repeat(900)) };
        let highlight = |id: &str, end, by| Highlight { id: id.into(), start: 0, end, by, at: 0.0 };
        item.highlights = vec![highlight("a", 19, Actor::device("phone")), highlight("b", 921, Actor::Unknown)];
        store.save_item("t", &item).unwrap();

        let request = ReadThread { thread_id: "t".into(), view: View::Activity, ..Default::default() };
        let read = read(&store, request);
        let items = read["items"].as_array().unwrap();
        let highlights = &items.iter().find(|item| item["item_id"] == "i4").unwrap()["highlights"];
        assert_eq!(highlights[0], json!({"passage": "It ships Friday", "by": "user"}));
        let long = highlights[1]["passage"].as_str().unwrap();
        assert!(long.chars().count() == PASSAGE_CHARS + 1 && long.ends_with("x…"), "{long}");
        assert_eq!(items.iter().filter(|item| item.get("highlights").is_some()).count(), 1);
    }

    #[test]
    fn the_messages_say_the_error_a_turn_failed_with() {
        let (_folder, store) = store_with_thread();
        let mut item = store.item("t", "i5").unwrap().unwrap();
        (item.id, item.seq) = ("i6".into(), 6);
        item.kind = serde_json::from_value(json!({"type": "error", "message": "This content was flagged."})).unwrap();
        store.save_item("t", &item).unwrap();
        let messages = read(&store, ReadThread { thread_id: "t".into(), ..Default::default() });
        let last = messages["items"].as_array().unwrap().last().unwrap();
        assert_eq!((&last["type"], &last["text"]), (&json!("error"), &json!("This content was flagged.")));
    }

    /// The positions of a page of the thread's activity, and its `next`.
    fn positions(store: &Store, before: Option<i64>, after: Option<i64>, limit: usize) -> (Vec<u64>, Value) {
        let request = ReadThread {
            thread_id: "t".into(),
            view: View::Activity,
            before_position: before,
            after_position: after,
            limit: Some(limit),
            ..Default::default()
        };
        let page = read(store, request);
        let items = page["items"].as_array().unwrap();
        (items.iter().map(|item| item["position"].as_u64().unwrap()).collect(), page["next"].clone())
    }

    #[test]
    fn a_thread_is_read_back_from_its_latest_and_between_two_positions() {
        let (_folder, store) = store_with_thread();
        assert_eq!(positions(&store, None, None, 4), (vec![2, 3, 4, 5], json!({"before_position": 2})));
        assert_eq!(positions(&store, Some(2), None, 4), (vec![0, 1], Value::Null));
        assert_eq!(positions(&store, Some(2), None, 2), (vec![0, 1], Value::Null));
        assert_eq!(positions(&store, Some(0), None, 4), (vec![], Value::Null));
        assert_eq!(positions(&store, None, Some(5), 4), (vec![], Value::Null));

        let between = json!({"after_position": 0, "before_position": 3});
        assert_eq!(positions(&store, Some(5), Some(0), 2), (vec![3, 4], between));
        assert_eq!(positions(&store, Some(3), Some(0), 2), (vec![1, 2], Value::Null));
    }

    #[test]
    fn a_page_of_long_items_stays_small_and_the_next_ones_hold_the_rest() {
        let (_folder, store) = store_with_thread();
        for seq in 6..30 {
            let mut item = store.item("t", "i4").unwrap().unwrap();
            (item.id, item.seq) = (format!("i{seq}"), seq);
            item.kind = ItemKind::Assistant { text: "\u{1f600}\"\n".repeat(3_000) };
            store.save_item("t", &item).unwrap();
        }
        for (before, after) in [(None, None), (None, Some(-1))] {
            let (mut before, mut after, mut seen) = (before, after, Vec::new());
            loop {
                let request = ReadThread {
                    thread_id: "t".into(),
                    view: View::Activity,
                    before_position: before,
                    after_position: after,
                    limit: Some(100),
                    ..Default::default()
                };
                let page = read(&store, request);
                assert!(json_bytes(&page) <= PAGE_BYTES, "{}", json_bytes(&page));
                seen.extend(page["items"].as_array().unwrap().iter().map(|item| item["position"].as_u64().unwrap()));
                if page["next"].is_null() {
                    break;
                }
                (before, after) = (page["next"]["before_position"].as_i64(), page["next"]["after_position"].as_i64());
            }
            seen.sort();
            assert_eq!(seen, (0..30).collect::<Vec<u64>>());
        }

        let mut item = store.item("t", "i4").unwrap().unwrap();
        item.kind = ItemKind::Assistant { text: "\u{1f600}\u{1}".repeat(10_000) };
        store.save_item("t", &item).unwrap();
        let request = ReadThread {
            thread_id: "t".into(),
            item_id: Some("i4".into()),
            max_chars_per_item: Some(MAX_CHARS),
            ..Default::default()
        };
        let page = read(&store, request);
        assert!((PAGE_BYTES / 2..=PAGE_BYTES).contains(&json_bytes(&page)), "{}", json_bytes(&page));
        let read = page["items"][0]["text"].as_str().unwrap().chars().count();
        assert_eq!((&page["items"][0]["next_text_offset"], &page["note"]), (&json!(read), &json!(CUT_NOTE)));
    }

    #[test]
    fn a_position_is_read_by_its_old_name_which_agents_are_not_told() {
        let request: ReadThread = serde_json::from_value(json!({"thread_id": "t", "after": 3})).unwrap();
        assert_eq!(request.after_position, Some(3));
        assert_eq!(serde_json::to_value(&request).unwrap()["after"], 3, "a server not yet updated reads it");
        let tools = Tools::tool_router().list_all();
        let tool = tools.iter().find(|tool| tool.name == "read_thread").unwrap();
        let told = tool.input_schema["properties"].as_object().unwrap();
        assert!(told.contains_key("after_position") && !told.contains_key("after"), "{told:?}");
    }

    #[test]
    fn a_linked_server_not_yet_updated_is_only_read_on_from_a_position() {
        let page = json!({"items": [], "next_position": 7, "has_more": true});
        let request =
            |before_position, after_position| ReadThread { before_position, after_position, ..Default::default() };
        let on = from_linked(page.clone(), &request(None, Some(-1))).unwrap();
        assert_eq!(on["next"], json!({"after_position": 7}));
        assert!(from_linked(page.clone(), &request(None, None)).is_err());
        assert!(from_linked(page, &request(Some(9), Some(2))).is_err());
        let updated = json!({"items": [], "next": null});
        assert_eq!(from_linked(updated.clone(), &request(None, None)).unwrap(), updated);
    }

    #[test]
    fn a_long_item_is_read_in_slices_until_none_is_left() {
        let (_folder, store) = store_with_thread();
        let slice = |offset| {
            let request = ReadThread {
                thread_id: "t".into(),
                item_id: Some("i4".into()),
                text_offset: offset,
                max_chars_per_item: Some(10),
                ..Default::default()
            };
            read(&store, request)["items"][0].clone()
        };
        let first = slice(None);
        assert_eq!((&first["text_truncated"], &first["next_text_offset"]), (&json!(true), &json!(10)));
        assert_eq!(slice(Some(20))["text"], "xxxxx");
        assert_eq!(slice(Some(20))["next_text_offset"], Value::Null);
        assert!(read_thread(&store, None, &ReadThread { thread_id: "nope".into(), ..Default::default() }).is_err());
    }

    #[test]
    fn a_token_is_known_by_its_hash_only() {
        let tokens = Tokens::default();
        let token = tokens.mint("t");
        assert_eq!(token.len(), 64);
        assert_eq!((tokens.thread_of(&token).as_deref(), tokens.thread_of("guess")), (Some("t"), None));
        assert!(!tokens.lock().keys().any(|kept| hex::encode(kept) == token));
    }
}
