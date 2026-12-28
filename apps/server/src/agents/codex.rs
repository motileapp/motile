//! `codex app-server`: JSON-RPC over stdin and stdout, one message a line. The process is asked
//! to initialize, to start or resume the thread, and to start a turn; what the turn does comes
//! back as notifications. It asks before a command or an edit that needs approval and waits for
//! the answer. A prompt steered into a running turn joins it after its next tool call, and comes
//! back as an item when it does; one that comes once the turn has ended starts the next turn. A
//! plan is presented when its turn has ended, and carried out in a turn of its own. An agent it
//! starts is a thread of its own, whose notifications arrive among the others.

use std::collections::HashMap;

use motile_protocol::wire::{
    Access, Actor, Agent, Approval, QUESTION_TOOL, Subagent, Tokens, ToolCall, ToolStatus, TurnSummary,
};
use serde_json::{Value, json};

use super::{AgentEvent, ModelUsage, PLAN_TOOL, Settings, ToolImage, Turn, content_images};
use crate::computer_use::{self, DriverAccess};
use crate::forks::ForkAt;

const INITIALIZE: u64 = 1;
const THREAD: u64 = 2;
const INJECT: u64 = 3;
const FIRST_TURN: u64 = 4;
/// What a Codex too old to take messages before a turn answers `thread/inject_items` with.
const METHOD_NOT_FOUND: i64 = -32601;
/// How the id of a message steered into a running turn starts.
const STEER: &str = "steer:";
/// How the id of the command that compacts the thread starts.
const COMPACT: &str = "compact:";
/// The id of the question for the account's limits, asked when a limit ended a turn before
/// Codex said how full they are.
const LIMITS: &str = "limits";

pub fn arguments() -> Vec<String> {
    vec!["app-server".to_string()]
}

fn line(message: Value) -> String {
    format!("{message}\n")
}

/// The first line a new process is given. The parser asks for the rest as the answers arrive.
pub fn opening() -> String {
    let client = json!({"name": "motile", "title": "Motile", "version": env!("CARGO_PKG_VERSION")});
    let params = json!({"clientInfo": client, "capabilities": {"experimentalApi": true}});
    line(json!({"id": INITIALIZE, "method": "initialize", "params": params}))
}

fn turn_params(thread_id: &str, prompt: &str, id: &str) -> Value {
    json!({"threadId": thread_id, "input": [{"type": "text", "text": prompt}], "clientUserMessageId": id})
}

/// A prompt for a process whose turn has ended; it starts the next one with the thread's settings.
pub fn input(thread_id: &str, prompt: &str, id: &str, settings: Settings) -> String {
    if prompt == super::COMPACT {
        return compact(&format!("{COMPACT}{id}"), thread_id);
    }
    let mut params = turn_params(thread_id, prompt, id);
    with_settings(&mut params, settings);
    line(json!({"id": format!("message:{id}"), "method": "turn/start", "params": params}))
}

fn with_settings(params: &mut Value, settings: Settings) {
    if let Some(model) = settings.model.map(called) {
        params["model"] = json!(model);
        params["collaborationMode"] = collaboration_mode(model, settings.effort);
    }
    if let Some(effort) = settings.effort {
        params["effort"] = json!(effort);
    }
}

fn called(model: &str) -> &str {
    super::model_and_window(Agent::Codex, model).0
}

/// A prompt for the turn that runs, which takes it after its next tool call.
pub fn steer(thread_id: &str, turn_id: &str, prompt: &str, id: &str) -> String {
    let mut params = turn_params(thread_id, prompt, id);
    params["expectedTurnId"] = json!(turn_id);
    line(json!({"id": format!("{STEER}{id}"), "method": "turn/steer", "params": params}))
}

/// Has Codex summarize the thread so far in a turn of its own, which frees its context.
fn compact(id: &str, thread_id: &str) -> String {
    line(json!({"id": id, "method": "thread/compact/start", "params": {"threadId": thread_id}}))
}

pub fn stop(thread_id: &str, turn_id: &str) -> String {
    let params = json!({"threadId": thread_id, "turnId": turn_id});
    line(json!({"id": "stop", "method": "turn/interrupt", "params": params}))
}

fn collaboration_mode(model: &str, effort: Option<&str>) -> Value {
    let settings = json!({"model": model, "reasoning_effort": effort, "developer_instructions": null});
    json!({"mode": "default", "settings": settings})
}

/// What marks an MCP elicitation as Codex asking before one of the server's tools runs.
const APPROVAL_KIND: &str = "codex_approval_kind";
const MCP_TOOL_CALL: &str = "mcp_tool_call";

/// How long a computer use call may take: a script of many steps, or one waiting on a slow app.
const COMPUTER_USE_TIMEOUT_SECS: u64 = 10 * 60;

/// The computer use driver as a server Codex starts. The tools that only look never ask; those
/// that act ask as the thread's access says, and full access lets them through, since Codex
/// would otherwise refuse what it can't ask about.
fn computer_use_server(driver: &DriverAccess, access: Access, headers: &Value) -> Value {
    let variables: serde_json::Map<String, Value> =
        driver.variables.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
    let looking: serde_json::Map<String, Value> = computer_use::LOOKING_TOOLS
        .iter()
        .map(|tool| (tool.to_string(), json!({"approval_mode": "approve"})))
        .collect();
    let mut server = match &driver.through {
        Some(url) => json!({"url": url, "http_headers": headers}),
        None => json!({"command": driver.command, "args": driver.arguments, "env": variables}),
    };
    server["tool_timeout_sec"] = json!(COMPUTER_USE_TIMEOUT_SECS);
    server["disabled_tools"] = json!(computer_use::HIDDEN_TOOLS);
    server["tools"] = json!(looking);
    if access == Access::Full {
        server["default_tools_approval_mode"] = json!("approve");
    }
    server
}

/// What Codex asks about, how its sandbox is set, and who answers what it asks.
fn permissions(access: Access) -> (&'static str, &'static str, &'static str) {
    match access {
        Access::Supervised => ("untrusted", "read-only", "user"),
        Access::AcceptEdits => ("on-request", "workspace-write", "user"),
        Access::Auto => ("on-request", "workspace-write", "auto_review"),
        Access::Full => ("never", "danger-full-access", "user"),
    }
}

/// The line that answers what the process asked. `None` when there is nothing to tell it: a
/// plan that is refused only ends there.
pub fn answer(approval: &Approval, allow: bool, answers: &HashMap<String, String>) -> Option<String> {
    let (kind, request_id) = approval.id.split_once(':')?;
    let input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
    let result = match kind {
        "command" | "file" => json!({"decision": if allow { "accept" } else { "decline" }}),
        "mcp" if allow => json!({"action": "accept", "content": {}}),
        "mcp" => json!({"action": "decline", "content": null}),
        "permissions" => json!({"permissions": if allow { input["permissions"].clone() } else { json!({}) }}),
        "questions" => {
            let questions = input["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
            let chosen = questions.iter().filter_map(|question| {
                let answer = answers.get(question["question"].as_str()?).filter(|_| allow)?;
                Some((question["id"].as_str()?.to_string(), json!({"answers": [answer]})))
            });
            json!({"answers": chosen.collect::<serde_json::Map<String, Value>>()})
        }
        "plan" if allow => {
            let codex = &input["codex"];
            let mut params = turn_params(codex["thread_id"].as_str()?, "Implement the plan.", "implement");
            params["collaborationMode"] = collaboration_mode(codex["model"].as_str()?, codex["effort"].as_str());
            return Some(line(json!({"id": "implement", "method": "turn/start", "params": params})));
        }
        _ => return None,
    };
    let id: Value = serde_json::from_str(request_id).ok()?;
    Some(line(json!({"id": id, "result": result})))
}

/// Whether what Codex says of an error is that a usage limit was reached. It names the error, or
/// is an object keyed by its name.
fn is_limit(info: &Value) -> bool {
    matches!(error_name(info), Some("usageLimitExceeded" | "rateLimitExceeded"))
}

/// Whether what Codex says of an error is that its account is no longer signed in.
fn is_signed_out(info: &Value) -> bool {
    error_name(info) == Some("unauthorized")
}

fn error_name(info: &Value) -> Option<&str> {
    info.as_str().or_else(|| info.as_object()?.keys().next().map(String::as_str))
}

/// An MCP tool's result as JSON, without the images it showed, which the row shows apart. `None`
/// when nothing else is left.
fn without_images(result: &Value) -> Option<String> {
    let mut result = result.clone();
    if let Some(blocks) = result["content"].as_array_mut() {
        blocks.retain(|block| block["type"] != "image");
    }
    let empty = result["content"].as_array().is_some_and(Vec::is_empty) && result["structuredContent"].is_null();
    (!empty).then(|| result.to_string())
}

/// Codex runs commands as `/bin/bash -lc '<command>'`, and on Windows as
/// `powershell.exe -NoProfile -Command '<command>'`; this is the command inside.
fn shell_command(command: &str) -> String {
    if let Some(inner) = powershell_command(command) {
        return inner;
    }
    let Some(quoted) = ["/bin/bash -lc ", "bash -lc ", "/bin/zsh -lc ", "/bin/sh -c "]
        .iter()
        .find_map(|prefix| command.strip_prefix(prefix))
    else {
        return command.to_string();
    };
    if let Some(inner) = quoted.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
        return inner.replace("'\\''", "'");
    }
    let Some(inner) = quoted.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return quoted.to_string();
    };
    let mut unescaped = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        match (character, characters.clone().next()) {
            ('\\', Some(next @ ('"' | '\\' | '$' | '`'))) => {
                unescaped.push(next);
                characters.next();
            }
            _ => unescaped.push(character),
        }
    }
    unescaped
}

/// The command inside `[path\]powershell.exe|pwsh.exe [-NoLogo] [-NoProfile] -Command <command>`.
fn powershell_command(command: &str) -> Option<String> {
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => command.split_once(' ')?,
    };
    let name = program.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    if !matches!(name.as_str(), "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe") {
        return None;
    }
    let mut rest = rest.trim_start();
    loop {
        let (word, after) = rest.split_once(' ')?;
        match word.to_ascii_lowercase().as_str() {
            "-nologo" | "-noprofile" | "-noninteractive" => rest = after.trim_start(),
            "-command" | "-c" => {
                rest = after.trim();
                break;
            }
            _ => return None,
        }
    }
    if let Some(inner) = rest.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
        return Some(inner.replace("''", "'"));
    }
    if let Some(inner) = rest.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        return Some(inner.replace("\\\"", "\"").replace("`\"", "\""));
    }
    Some(rest.to_string())
}

pub struct Parser {
    /// What the thread and its first turn are asked for with.
    thread: Value,
    resumes: bool,
    /// The thread it resumes is another's, which it goes on from in a thread of its own.
    forks: bool,
    prompt: String,
    prompt_id: String,
    /// What the thread said before, given as messages once the thread is there.
    inject: Option<Vec<Value>>,
    /// The prompt with what the thread said before, for a Codex that takes no messages.
    inline_prompt: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    thread_id: Option<String>,
    /// The turn has ended; the next one starts in the same process.
    ended: bool,
    /// The plan the running turn has presented.
    presented: Option<String>,
    /// The edits that have started, by item: Codex asks about one by its item alone.
    edits: HashMap<String, Value>,
    /// What the process waits for an answer to, by its request.
    asked: HashMap<String, String>,
    /// The agents it started, by the thread of each.
    agents: HashMap<String, Started>,
    /// What each of them said last, which is what it reports.
    reports: HashMap<String, String>,
    /// What each thread, its own and its agents', had spent in all when it last said.
    spent: HashMap<String, [u64; 4]>,
    /// The output tokens that went into reasoning, as its own thread's total last said.
    reasoned: Option<u64>,
    /// The usage limit stopped the turn that runs.
    limited: bool,
    /// The account's sign-in stopped working in the turn that runs.
    signed_out: bool,
    /// How full the account's usage limits are and when each resets, as Codex last said.
    windows: Vec<(f64, Option<f64>)>,
    /// The end of a turn a limit stopped, held until Codex says how full the limits are.
    held: Option<Vec<AgentEvent>>,
    /// Codex can say how full its account's limits are: it is signed in itself, not through the
    /// gateway, which the server asks instead.
    reads_limits: bool,
    /// How large its own thread's conversation was at its last answer, until it is compacted.
    context_used: Option<u64>,
    /// What the compaction that runs leaves of it, which Codex says just before it is done.
    left: Option<u64>,
}

impl Parser {
    pub fn new(turn: &Turn, cwd: &str, prompt: &str, prompt_id: &str) -> Self {
        let (approval_policy, sandbox, reviewer) = permissions(turn.access);
        let mut thread = json!({
            "cwd": cwd,
            "approvalPolicy": approval_policy,
            "sandbox": sandbox,
            "approvalsReviewer": reviewer,
            "developerInstructions": super::instructions(turn),
        });
        if let Some(model) = turn.model.map(called) {
            thread["model"] = json!(model);
        }
        if let Some(session_id) = turn.session_id {
            thread["threadId"] = json!(session_id);
            thread["excludeTurns"] = json!(true);
            if let Some(ForkAt::Through(turn_id)) = turn.fork {
                thread["lastTurnId"] = json!(turn_id);
            }
        }
        if let Some(mcp) = turn.mcp {
            let headers = json!({"Authorization": format!("Bearer {}", mcp.token)});
            let server = |url: &str| json!({"url": url, "http_headers": headers, "tool_timeout_sec": crate::mcp::TOOL_TIMEOUT_SECS});
            let mut servers = serde_json::Map::new();
            // The gateway's MCP servers ask for approval themselves, as their tools' permissions say.
            for (slug, url) in &mcp.mcp_servers {
                let mut gateway_server = server(url);
                gateway_server["default_tools_approval_mode"] = json!("approve");
                servers.insert(slug.clone(), gateway_server);
            }
            servers.insert(crate::mcp::SERVER_NAME.to_string(), server(&mcp.url));
            if let Some(driver) = &mcp.computer_use {
                let driver = computer_use_server(driver, turn.access, &headers);
                servers.insert(computer_use::SERVER_NAME.to_string(), driver);
            }
            thread["config"] = json!({"mcp_servers": servers});
        }
        if let Some(token) = turn.gateway_token {
            // Codex exposes native image tools for delegated OpenAI actor authentication.
            let headers = json!({(crate::gateway::CODEX_ACTOR_HEADER): format!("Bearer {token}")});
            thread["config"]["model_providers"]["motile"]["http_headers"] = headers;
        }
        if let Some(window) = super::window_of(Agent::Codex, turn.model) {
            thread["config"]["model_context_window"] = json!(window);
        }
        Self {
            thread,
            resumes: turn.session_id.is_some(),
            forks: turn.fork.is_some(),
            prompt: prompt.to_string(),
            prompt_id: prompt_id.to_string(),
            inject: turn.handoff.map(|handoff| handoff.codex_items()),
            inline_prompt: turn.handoff.map(|handoff| handoff.inline(prompt)),
            model: turn.model.map(|model| called(model).to_string()),
            effort: turn.effort.map(String::from),
            thread_id: None,
            ended: false,
            presented: None,
            edits: HashMap::new(),
            asked: HashMap::new(),
            agents: HashMap::new(),
            reports: HashMap::new(),
            spent: HashMap::new(),
            reasoned: None,
            limited: false,
            signed_out: false,
            windows: vec![],
            held: None,
            reads_limits: turn.gateway_token.is_none(),
            context_used: None,
            left: None,
        }
    }

    pub fn parse(&mut self, line: &str) -> Vec<AgentEvent> {
        let Ok(message) = serde_json::from_str::<Value>(line) else { return vec![] };
        match (message["method"].as_str(), message.get("id")) {
            (Some(method), Some(id)) => self.parse_request(method, id, &message["params"]),
            (Some(method), None) => self.parse_notification(method, &message["params"]),
            (None, Some(id)) => self.parse_answer(id, &message),
            (None, None) => vec![],
        }
    }

    /// The answers to what starts the thread: each leads to the next request.
    fn parse_answer(&mut self, id: &Value, message: &Value) -> Vec<AgentEvent> {
        // Codex refuses a message steered into a turn that ended before it got there.
        if let Some(steered) = id.as_str().and_then(|id| id.strip_prefix(STEER)) {
            if message["error"].is_null() {
                return vec![];
            }
            return vec![AgentEvent::TooLate { id: steered.to_string() }];
        }
        // It has no message of its own to come back as taken; its answer says it was.
        if let Some(compacted) = id.as_str().and_then(|id| id.strip_prefix(COMPACT)) {
            return match message["error"]["message"].as_str() {
                Some(error) => vec![AgentEvent::Failed { message: error.to_string() }],
                None => vec![AgentEvent::Taken { id: compacted.to_string() }],
            };
        }
        if id == LIMITS {
            let snapshot = match &message["result"]["rateLimitsByLimitId"]["codex"] {
                Value::Null => &message["result"]["rateLimits"],
                codex => codex,
            };
            self.note_rate_limits(snapshot);
            let Some(held) = self.held.take() else { return vec![] };
            return std::iter::once(AgentEvent::Limited { resets_at: self.limit_reset() }).chain(held).collect();
        }
        let Some(id) = id.as_u64() else { return vec![] };
        if let Some(error) = message["error"]["message"].as_str() {
            return self.refused(id, &message["error"], error);
        }
        match id {
            INITIALIZE => {
                let method = match (self.forks, self.resumes) {
                    (true, _) => "thread/fork",
                    (false, true) => "thread/resume",
                    (false, false) => "thread/start",
                };
                let request = json!({"id": THREAD, "method": method, "params": self.thread});
                vec![AgentEvent::Write(line(json!({"method": "initialized"})) + &line(request))]
            }
            THREAD => {
                let result = &message["result"];
                let Some(thread_id) = result["thread"]["id"].as_str() else { return vec![] };
                self.thread_id = Some(thread_id.to_string());
                self.model = self.model.take().or_else(|| result["model"].as_str().map(String::from));
                let session = AgentEvent::Session { id: thread_id.to_string(), model: self.model.clone() };
                let next = match self.inject.take() {
                    Some(items) => {
                        let params = json!({"threadId": thread_id, "items": items});
                        line(json!({"id": INJECT, "method": "thread/inject_items", "params": params}))
                    }
                    None => self.first_turn(&self.prompt),
                };
                vec![session, AgentEvent::Write(next)]
            }
            INJECT => vec![AgentEvent::Accepted, AgentEvent::Write(self.first_turn(&self.prompt))],
            FIRST_TURN => vec![AgentEvent::Accepted],
            _ => vec![],
        }
    }

    /// What follows a request Codex refused: a thread to resume that isn't there is said so, and
    /// one too old to take messages is told the thread before the prompt.
    fn refused(&mut self, id: u64, error: &Value, message: &str) -> Vec<AgentEvent> {
        match id {
            THREAD if self.resumes => vec![AgentEvent::SessionMissing],
            INJECT if error["code"].as_i64() == Some(METHOD_NOT_FOUND) => {
                let prompt = self.inline_prompt.take().unwrap_or_else(|| self.prompt.clone());
                vec![AgentEvent::Write(self.first_turn(&prompt))]
            }
            _ => vec![AgentEvent::Failed { message: message.to_string() }],
        }
    }

    fn first_turn(&self, prompt: &str) -> String {
        let Some(thread_id) = self.thread_id.as_deref() else { return String::new() };
        if prompt == super::COMPACT {
            return compact(&format!("{COMPACT}{}", self.prompt_id), thread_id);
        }
        let mut params = turn_params(thread_id, prompt, &self.prompt_id);
        let settings = Settings { model: self.model.as_deref(), effort: self.effort.as_deref(), ..Settings::default() };
        with_settings(&mut params, settings);
        line(json!({"id": FIRST_TURN, "method": "turn/start", "params": params}))
    }

    fn parse_notification(&mut self, method: &str, params: &Value) -> Vec<AgentEvent> {
        if method == "thread/tokenUsage/updated" {
            return self.parse_usage(params);
        }
        if method == "account/rateLimits/updated" {
            self.note_rate_limits(&params["rateLimits"]);
            return vec![];
        }
        let own = self.thread_id.as_deref();
        if let Some(thread_id) = params["threadId"].as_str().filter(|id| own.is_some_and(|own| own != *id)) {
            return self.parse_subagent(method, thread_id, params);
        }
        match method {
            "turn/started" => {
                self.presented = None;
                let woke = std::mem::take(&mut self.ended).then_some(AgentEvent::Woke);
                let turn = params["turn"]["id"].as_str().map(|id| AgentEvent::Turn { id: id.to_string() });
                woke.into_iter().chain(turn).chain([AgentEvent::Thinking { active: true }]).collect()
            }
            "item/started" => self.parse_item(&params["item"], false),
            "item/completed" => self.parse_item(&params["item"], true),
            "item/agentMessage/delta" => match (params["itemId"].as_str(), params["delta"].as_str()) {
                (Some(id), Some(text)) => vec![AgentEvent::TextDelta { id: id.to_string(), text: text.to_string() }],
                _ => vec![],
            },
            "item/commandExecution/outputDelta" => printed(params).into_iter().collect(),
            "turn/plan/updated" => todo_list(params),
            "turn/completed" => self.parse_turn_end(&params["turn"]),
            "error" if params["willRetry"] != true => {
                self.limited |= is_limit(&params["error"]["codexErrorInfo"]);
                self.signed_out |= is_signed_out(&params["error"]["codexErrorInfo"]);
                vec![]
            }
            "serverRequest/resolved" => match self.asked.remove(&params["requestId"].to_string()) {
                Some(id) => vec![AgentEvent::ApprovalWithdrawn { id }],
                None => vec![],
            },
            _ => vec![],
        }
    }

    /// What happens in the thread of an agent it started.
    fn parse_subagent(&mut self, method: &str, thread_id: &str, params: &Value) -> Vec<AgentEvent> {
        let Some(started) = self.agents.get_mut(thread_id) else { return vec![] };
        started.working = method != "turn/completed" && (started.working || method == "turn/started");
        let (parent, tokens) = (started.tool_id.clone(), started.tokens);
        let stopped = params["turn"]["status"] == "interrupted";
        let task = |status, result: Option<String>| {
            let duration_ms = params["turn"]["durationMs"].as_u64();
            let limited = is_limit(&params["turn"]["error"]["codexErrorInfo"]);
            let result = result.or_else(|| params["turn"]["error"]["message"].as_str().map(String::from));
            let agent = Subagent { result, tokens, duration_ms, stopped, limited, ..subagent(status) };
            vec![AgentEvent::Task { tool_id: parent.clone(), agent }]
        };
        match method {
            "turn/started" => task(ToolStatus::Running, None),
            "turn/completed" => {
                let ended_early = stopped || params["turn"]["status"] == "failed";
                let status = if ended_early { ToolStatus::Failed } else { ToolStatus::Succeeded };
                task(status, self.reports.remove(thread_id))
            }
            "item/started" | "item/completed" => {
                let events = self.parse_item(&params["item"], method == "item/completed");
                let shown = events.into_iter().filter(|event| {
                    matches!(
                        event,
                        AgentEvent::Text { .. }
                            | AgentEvent::ThinkingText { .. }
                            | AgentEvent::Tool { .. }
                            | AgentEvent::ToolImages { .. }
                    )
                });
                let mut events = Vec::new();
                for event in shown {
                    if let AgentEvent::Text { text, .. } = &event {
                        self.reports.insert(thread_id.to_string(), text.clone());
                    }
                    events.push(AgentEvent::Sub { parent: parent.clone(), event: Box::new(event) });
                }
                events
            }
            "item/commandExecution/outputDelta" => {
                let printed = printed(params).into_iter();
                printed.map(|event| AgentEvent::Sub { parent: parent.clone(), event: Box::new(event) }).collect()
            }
            _ => vec![],
        }
    }

    /// What a thread spent since it last said: how far its total has grown, or its last answer
    /// alone when the total is one this process hasn't seen grow, as a resumed thread's is. An
    /// agent it started shows how large its conversation has grown.
    fn parse_usage(&mut self, params: &Value) -> Vec<AgentEvent> {
        let usage = &params["tokenUsage"];
        let counts = |counts: &Value| {
            ["inputTokens", "cachedInputTokens", "cacheWriteInputTokens", "outputTokens"]
                .map(|name| counts[name].as_u64().unwrap_or_default())
        };
        let (total, last) = (counts(&usage["total"]), counts(&usage["last"]));
        let Some(thread_id) = params["threadId"].as_str() else { return vec![] };
        let own = self.thread_id.as_deref().is_none_or(|own| own == thread_id);
        let context_window = usage["modelContextWindow"].as_u64().filter(|_| own);
        // Codex counts what it read from the cache and wrote to it as input too.
        let size = Some(last[0] + last[3]).filter(|size| *size > 0);
        let context_used = size.filter(|_| own);
        self.context_used = context_used.or(self.context_used);
        if own && size.is_none() {
            self.left = usage["last"]["totalTokens"].as_u64().filter(|left| *left > 0);
        }
        let grown = size.filter(|_| !own).and_then(|size| self.grow_agent(thread_id, size));
        let known = self.spent.insert(thread_id.to_string(), total);
        let [input, cache_read, cache_write, output] = match known {
            Some(known) if (0..4).all(|index| total[index] >= known[index]) => {
                [0, 1, 2, 3].map(|index| total[index] - known[index])
            }
            _ => last,
        };
        let input = input.saturating_sub(cache_read + cache_write);
        let tokens = Tokens { input, cache_read, cache_write, output };
        let model = self.model.clone().unwrap_or_default();
        let spent = (tokens != Tokens::default()).then(|| AgentEvent::Usage {
            spent: vec![ModelUsage { model, tokens, cost_usd: None }],
            context_window,
            context_used,
        });
        let reasoned = own.then(|| self.reasoned(usage)).flatten();
        spent.into_iter().chain(reasoned).chain(grown).collect()
    }

    /// The reasoning tokens added since the own thread's total last said, or its last answer's
    /// when the total didn't grow from what was known.
    fn reasoned(&mut self, usage: &Value) -> Option<AgentEvent> {
        let reasoning = |counts: &Value| counts["reasoningOutputTokens"].as_u64().unwrap_or_default();
        let (total, last) = (reasoning(&usage["total"]), reasoning(&usage["last"]));
        let added = match self.reasoned.replace(total) {
            Some(known) if total >= known => total - known,
            _ => last,
        };
        (added > 0).then_some(AgentEvent::Reasoning(added))
    }

    /// Keeps how large the conversation of an agent it started is, and shows it while it works.
    fn grow_agent(&mut self, thread_id: &str, size: u64) -> Option<AgentEvent> {
        let started = self.agents.get_mut(thread_id)?;
        started.tokens = Some(size);
        let agent = Subagent { tokens: Some(size), ..subagent(ToolStatus::Running) };
        started.working.then(|| AgentEvent::Task { tool_id: started.tool_id.clone(), agent })
    }

    /// Keeps how full the account's own limits are, not a model's.
    fn note_rate_limits(&mut self, limits: &Value) {
        if limits["limitId"].as_str().is_some_and(|id| id != "codex") {
            return;
        }
        let windows = [&limits["primary"], &limits["secondary"]].into_iter();
        let windows: Vec<_> =
            windows.filter_map(|window| Some((window["usedPercent"].as_f64()?, window["resetsAt"].as_f64()))).collect();
        if !windows.is_empty() {
            self.windows = windows;
        }
    }

    fn limit_reset(&self) -> Option<f64> {
        super::fullest_reset(&self.windows)
    }

    fn parse_turn_end(&mut self, turn: &Value) -> Vec<AgentEvent> {
        self.ended = true;
        let failed = turn["status"] == "failed";
        let summary = TurnSummary { is_error: failed, ..Default::default() };
        let result_text = turn["error"]["message"].as_str().map(String::from);
        let limited = std::mem::take(&mut self.limited) || is_limit(&turn["error"]["codexErrorInfo"]);
        let signed_out = std::mem::take(&mut self.signed_out) || is_signed_out(&turn["error"]["codexErrorInfo"]);
        let mut events: Vec<AgentEvent> = (failed && signed_out).then_some(AgentEvent::SignedOut).into_iter().collect();
        events.push(AgentEvent::Completed { summary, result_text, preempted: false });
        events.extend(self.plan_approval());
        if !(failed && limited) {
            return events;
        }
        if self.windows.is_empty() && self.reads_limits {
            self.held = Some(events);
            return vec![AgentEvent::Write(line(json!({"id": LIMITS, "method": "account/rateLimits/read"})))];
        }
        std::iter::once(AgentEvent::Limited { resets_at: self.limit_reset() }).chain(events).collect()
    }

    /// Asks what to do with the plan the turn presented.
    fn plan_approval(&mut self) -> Option<AgentEvent> {
        let plan = self.presented.take()?;
        let codex = json!({"thread_id": self.thread_id, "model": self.model, "effort": self.effort});
        let approval = Approval {
            id: format!("plan:{}", uuid::Uuid::new_v4()),
            tool_name: PLAN_TOOL.to_string(),
            input: json!({"plan": plan, "codex": codex}).to_string(),
        };
        Some(AgentEvent::Approval(approval))
    }

    fn parse_item(&mut self, item: &Value, completed: bool) -> Vec<AgentEvent> {
        let Some(id) = item["id"].as_str().map(String::from) else { return vec![] };
        let status = match item["status"].as_str() {
            Some("failed" | "declined") => ToolStatus::Failed,
            Some("inProgress") => ToolStatus::Running,
            _ if completed => ToolStatus::Succeeded,
            _ => ToolStatus::Running,
        };
        let tool = |name: &str, input: Value, output: Option<String>| {
            let call = ToolCall {
                id: id.clone(),
                name: name.to_string(),
                input: input.to_string(),
                output,
                status,
                agent: None,
                decided_by: Actor::Unknown,
                cut: false,
                exit_code: None,
            };
            vec![AgentEvent::Thinking { active: false }, AgentEvent::Tool { call: Box::new(call) }]
        };

        match item["type"].as_str() {
            Some("userMessage") => match item["clientId"].as_str() {
                Some(message_id) if !completed => vec![AgentEvent::Taken { id: message_id.to_string() }],
                _ => vec![],
            },
            Some("contextCompaction") if !completed => {
                self.left = None;
                vec![AgentEvent::Compacting { active: true }]
            }
            Some("contextCompaction") => {
                let after = self.left.take();
                let before = std::mem::replace(&mut self.context_used, after);
                vec![AgentEvent::Compacting { active: false }, AgentEvent::Compacted { before, after }]
            }
            Some("agentMessage") if !completed => vec![AgentEvent::TextStarted { id }],
            Some("agentMessage") => {
                let text = item["text"].as_str().unwrap_or_default().to_string();
                vec![AgentEvent::Thinking { active: false }, AgentEvent::Text { id, text }]
            }
            Some("reasoning") => {
                let parts = item["summary"].as_array().map(Vec::as_slice).unwrap_or_default();
                let text = parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n");
                if text.is_empty() { vec![] } else { vec![AgentEvent::ThinkingText { id, text }] }
            }
            Some("commandExecution") => {
                let output = item["aggregatedOutput"].as_str().filter(|output| !output.is_empty() || completed);
                let command = shell_command(item["command"].as_str().unwrap_or_default());
                let mut events = tool("Bash", json!({ "command": command }), output.map(String::from));
                if let (Some(code), Some(AgentEvent::Tool { call })) = (item["exitCode"].as_i64(), events.last_mut()) {
                    call.exit_code = i32::try_from(code).ok();
                    if code != 0 {
                        call.status = ToolStatus::Failed;
                    }
                }
                events
            }
            Some("fileChange") => {
                let edit = edit_input(item);
                let changes = edit["changes"].as_array().map(Vec::as_slice).unwrap_or_default();
                let lines: Vec<String> = changes
                    .iter()
                    .map(|change| {
                        let kind = change["kind"].as_str().unwrap_or("update");
                        format!("{kind} {}", change["path"].as_str().unwrap_or_default())
                    })
                    .collect();
                match completed {
                    true => self.edits.remove(&id),
                    false => self.edits.insert(id.clone(), edit.clone()),
                };
                tool("Edit", edit, completed.then(|| lines.join("\n")))
            }
            Some("mcpToolCall") => {
                let name = format!(
                    "mcp__{}__{}",
                    item["server"].as_str().unwrap_or_default(),
                    item["tool"].as_str().unwrap_or_default()
                );
                let images = content_images(&item["result"]["content"]);
                let output = match (item["error"]["message"].as_str(), &item["result"]) {
                    (Some(message), _) => Some(message.to_string()),
                    (None, Value::Null) => None,
                    (None, result) => without_images(result),
                };
                let input = if item["arguments"].is_object() { item["arguments"].clone() } else { json!({}) };
                let mut events = tool(&name, input, output);
                if !images.is_empty() {
                    events.push(AgentEvent::ToolImages { id: id.clone(), images });
                }
                events
            }
            Some("imageView") => {
                let path = item["path"].as_str().unwrap_or_default().to_string();
                let mut events = tool("Read", json!({ "file_path": path }), None);
                if completed && !path.is_empty() {
                    events.push(AgentEvent::ToolImages { id: id.clone(), images: vec![ToolImage::File(path)] });
                }
                events
            }
            Some("webSearch") => tool("WebSearch", json!({ "query": item["query"] }), None),
            Some("subAgentActivity") if item["kind"] == "started" && !completed => {
                let Some(thread_id) = item["agentThreadId"].as_str() else { return vec![] };
                let started = Started { tool_id: id.clone(), tokens: None, working: true };
                self.agents.insert(thread_id.to_string(), started);
                let agent = subagent(ToolStatus::Running);
                let description = agent_title(item["agentPath"].as_str().unwrap_or_default());
                let call = ToolCall {
                    id: id.clone(),
                    name: "Agent".to_string(),
                    input: json!({ "description": description }).to_string(),
                    output: None,
                    status: ToolStatus::Succeeded,
                    agent: Some(agent),
                    decided_by: Actor::Unknown,
                    cut: false,
                    exit_code: None,
                };
                vec![AgentEvent::Thinking { active: false }, AgentEvent::Tool { call: Box::new(call) }]
            }
            Some("plan") if completed => {
                let plan = item["text"].as_str().unwrap_or_default();
                self.presented = Some(plan.to_string());
                tool(PLAN_TOOL, json!({ "plan": plan }), None)
            }
            _ => vec![],
        }
    }

    /// What the process asks before it goes on. What nobody can be asked is refused, so that the
    /// turn doesn't wait for it.
    fn parse_request(&mut self, method: &str, id: &Value, params: &Value) -> Vec<AgentEvent> {
        let (kind, tool_name, input) = match method {
            "item/commandExecution/requestApproval" => {
                let command = shell_command(params["command"].as_str().unwrap_or_default());
                ("command", "Bash".to_string(), json!({ "command": command }))
            }
            "item/fileChange/requestApproval" => {
                let edit = params["itemId"].as_str().and_then(|item| self.edits.get(item));
                ("file", "Edit".to_string(), edit.cloned().unwrap_or_else(|| json!({})))
            }
            "item/permissions/requestApproval" => {
                let input = json!({"description": params["reason"], "permissions": params["permissions"]});
                ("permissions", "Permissions".to_string(), input)
            }
            "item/tool/requestUserInput" => {
                let asked = params["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
                let question = |asked: &Value| {
                    json!({
                        "id": asked["id"],
                        "question": asked["question"],
                        "header": asked["header"],
                        "options": asked["options"],
                        "multiSelect": false,
                    })
                };
                let questions: Vec<Value> = asked.iter().map(question).collect();
                ("questions", QUESTION_TOOL.to_string(), json!({ "questions": questions }))
            }
            // Reading the thread through Motile's own tool needs nobody to allow it.
            "mcpServer/elicitation/request" if params["serverName"] == crate::mcp::SERVER_NAME => {
                return vec![AgentEvent::Write(line(json!({"id": id, "result": {"action": "accept", "content": {}}})))];
            }
            // An MCP tool the thread's access doesn't let through, as the row of its call is named.
            "mcpServer/elicitation/request" if params["_meta"][APPROVAL_KIND] == MCP_TOOL_CALL => {
                let server = params["serverName"].as_str().unwrap_or_default();
                let tool = params["_meta"]["tool_name"].as_str().unwrap_or_default();
                let input = params["_meta"]["tool_params"].clone();
                ("mcp", format!("mcp__{server}__{tool}"), if input.is_null() { json!({}) } else { input })
            }
            "mcpServer/elicitation/request" => {
                return vec![AgentEvent::Write(line(json!({"id": id, "result": {"action": "decline"}})))];
            }
            _ => {
                let error = json!({"code": -32601, "message": format!("Motile doesn't answer {method}.")});
                return vec![AgentEvent::Write(line(json!({"id": id, "error": error})))];
            }
        };
        let approval = Approval { id: format!("{kind}:{id}"), tool_name, input: input.to_string() };
        self.asked.insert(id.to_string(), approval.id.clone());
        vec![AgentEvent::Approval(approval)]
    }
}

/// What a command that still runs printed since it last said.
fn printed(params: &Value) -> Option<AgentEvent> {
    let (id, text) = (params["itemId"].as_str()?, params["delta"].as_str()?);
    Some(AgentEvent::ToolOutput { id: id.to_string(), text: text.to_string() })
}

/// Codex names an agent by a path, `/root/review_auth`; this is its last part as words.
fn agent_title(path: &str) -> String {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().replace('_', " ");
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Agent".to_string(),
    }
}

/// A file change as the `Edit` tool call it is shown as.
fn edit_input(item: &Value) -> Value {
    let changed = item["changes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let change =
        |change: &Value| json!({"path": change["path"], "kind": change["kind"]["type"], "diff": change["diff"]});
    let changes: Vec<Value> = changed.iter().map(change).collect();
    let file_path = changed.first().and_then(|change| change["path"].as_str()).unwrap_or_default();
    json!({ "file_path": file_path, "changes": changes })
}

/// The steps Codex has set itself, as one tool call that is replaced when they change.
fn todo_list(params: &Value) -> Vec<AgentEvent> {
    let Some(turn_id) = params["turnId"].as_str() else { return vec![] };
    let steps = params["plan"].as_array().map(Vec::as_slice).unwrap_or_default();
    let todo = |step: &Value| {
        let status = match step["status"].as_str() {
            Some("inProgress") => "in_progress",
            Some("completed") => "completed",
            _ => "pending",
        };
        json!({ "content": step["step"], "status": status })
    };
    let todos: Vec<Value> = steps.iter().map(todo).collect();
    let call = ToolCall {
        id: format!("{turn_id}:todos"),
        name: "TodoWrite".to_string(),
        input: json!({ "todos": todos }).to_string(),
        output: None,
        status: ToolStatus::Succeeded,
        agent: None,
        decided_by: Actor::Unknown,
        cut: false,
        exit_code: None,
    };
    vec![AgentEvent::Tool { call: Box::new(call) }]
}

/// An agent the turn started: the item that started it, how large its conversation was at its
/// last answer, and whether it works.
struct Started {
    tool_id: String,
    tokens: Option<u64>,
    working: bool,
}

fn subagent(status: ToolStatus) -> Subagent {
    Subagent {
        kind: None,
        status,
        progress: None,
        result: None,
        tokens: None,
        tool_uses: None,
        duration_ms: None,
        cost_usd: None,
        workflow: None,
        runs_on: None,
        waits: None,
        stopped: false,
        limited: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser(turn: Turn) -> Parser {
        Parser::new(&turn, "/srv/api", "Fix it", "m1")
    }

    fn turn(access: Access) -> Turn<'static> {
        Turn {
            agent: motile_protocol::wire::Agent::Codex,
            model: None,
            effort: Some("high"),
            access,
            session_id: None,
            fork: None,
            handoff: None,
            mcp: None,
            bot: None,
            gateway_token: None,
            config_folder: None,
            skills: &[],
            thread_id: "t1",
            attachments_folder: "/files",
            repeated: &[],
            uses_screen: false,
        }
    }

    fn written(events: &[AgentEvent]) -> Vec<Value> {
        let lines = events.iter().filter_map(|event| match event {
            AgentEvent::Write(lines) => Some(lines.lines().map(|line| serde_json::from_str(line).unwrap())),
            _ => None,
        });
        lines.flatten().collect()
    }

    #[test]
    fn a_command_says_what_it_prints_as_it_runs_and_what_it_ends_with() {
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let printed = parser.parse(
            r#"{"method":"item/commandExecution/outputDelta","params":{"threadId":"t1","turnId":"u1","itemId":"e1","delta":"ok\n"}}"#,
        );
        assert!(matches!(&printed[..], [AgentEvent::ToolOutput { id, text }] if id == "e1" && text == "ok\n"));
        let ended = parser.parse(
            r#"{"method":"item/completed","params":{"threadId":"t1","item":{"type":"commandExecution","id":"e1",
                "command":"/bin/zsh -lc make","status":"failed","aggregatedOutput":"ok\n","exitCode":2}}}"#,
        );
        let call = ended.iter().find_map(|event| match event {
            AgentEvent::Tool { call } => Some(call),
            _ => None,
        });
        assert_eq!(call.map(|call| (call.exit_code, call.status)), Some((Some(2), ToolStatus::Failed)));
    }

    #[test]
    fn what_an_agent_it_started_does_stays_out_of_its_own_turn() {
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let started = parser.parse(
            r#"{"method":"item/started","params":{"threadId":"t1","item":{"type":"subAgentActivity","id":"c1",
                "kind":"started","agentThreadId":"t2","agentPath":"/root/read_a"}}}"#,
        );
        let [_, AgentEvent::Tool { call }] = &started[..] else { panic!("{started:?}") };
        assert_eq!((call.name.as_str(), call.input.as_str()), ("Agent", r#"{"description":"Read a"}"#));
        assert_eq!(call.agent.as_ref().map(|agent| agent.status), Some(ToolStatus::Running));

        let ran = parser.parse(
            r#"{"method":"item/completed","params":{"threadId":"t2","item":{"type":"commandExecution","id":"e1",
                "command":"/bin/zsh -lc ls","status":"completed","aggregatedOutput":"a.txt\n","exitCode":0}}}"#,
        );
        assert!(matches!(&ran[..], [AgentEvent::Sub { parent, event }]
            if parent == "c1" && matches!(&**event, AgentEvent::Tool { call } if call.name == "Bash")));
        parser.parse(
            r#"{"method":"item/completed","params":{"threadId":"t2","item":{"type":"agentMessage","id":"m1",
                "text":"It says hi"}}}"#,
        );
        let answered = r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"t2","tokenUsage":{
            "total":{"inputTokens":900,"outputTokens":40},"last":{"inputTokens":700,"cachedInputTokens":600,
            "outputTokens":30}}}}"#;
        let grown = parser.parse(answered);
        let [AgentEvent::Usage { .. }, AgentEvent::Task { tool_id, agent }] = &grown[..] else { panic!("{grown:?}") };
        assert_eq!((tool_id.as_str(), agent.status, agent.tokens), ("c1", ToolStatus::Running, Some(730)));
        let ended = parser.parse(
            r#"{"method":"turn/completed","params":{"threadId":"t2","turn":{"status":"completed","durationMs":1800}}}"#,
        );
        let [AgentEvent::Task { tool_id, agent }] = &ended[..] else { panic!("{ended:?}") };
        assert_eq!((tool_id.as_str(), agent.status, agent.duration_ms), ("c1", ToolStatus::Succeeded, Some(1800)));
        assert_eq!((agent.result.as_deref(), agent.tokens), (Some("It says hi"), Some(730)));
        let late = parser.parse(&answered.replace("900", "950"));
        assert!(matches!(&late[..], [AgentEvent::Usage { .. }]), "an agent that ended stays ended: {late:?}");

        parser.parse(r#"{"method":"turn/started","params":{"threadId":"t2","turn":{"id":"retry"}}}"#);
        let limited = parser.parse(r#"{"method":"turn/completed","params":{"threadId":"t2","turn":{
            "status":"failed","error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}"#);
        assert!(matches!(&limited[..], [AgentEvent::Task { agent, .. }]
            if agent.status == ToolStatus::Failed && agent.limited));

        parser.parse(r#"{"method":"turn/started","params":{"threadId":"t2","turn":{"id":"again"}}}"#);
        let interrupted =
            parser.parse(r#"{"method":"turn/completed","params":{"threadId":"t2","turn":{"status":"interrupted"}}}"#);
        assert!(matches!(&interrupted[..], [AgentEvent::Task { agent, .. }]
            if agent.status == ToolStatus::Failed && agent.stopped && !agent.limited));

        let stranger = r#"{"method":"turn/completed","params":{"threadId":"t9","turn":{"status":"completed"}}}"#;
        assert_eq!(parser.parse(stranger), vec![]);
    }

    #[test]
    fn the_images_a_tool_showed_codex_are_kept_apart_from_its_output() {
        use base64::Engine;
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let completed = |item: Value| json!({"method": "item/completed", "params": {"threadId": "t1", "item": item}});

        let viewed =
            parser.parse(&completed(json!({"type": "imageView", "id": "v1", "path": "/tmp/shot.png"})).to_string());
        let [_, AgentEvent::Tool { call }, AgentEvent::ToolImages { id, images }] = &viewed[..] else {
            panic!("{viewed:?}")
        };
        assert_eq!((call.name.as_str(), call.input.as_str()), ("Read", r#"{"file_path":"/tmp/shot.png"}"#));
        assert_eq!((id.as_str(), images), ("v1", &vec![ToolImage::File("/tmp/shot.png".into())]));

        let png = b"\x89PNG\r\n\x1a\nimage".to_vec();
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let rendered = completed(json!({"type": "mcpToolCall", "id": "x1", "server": "cad", "tool": "render",
            "status": "completed", "arguments": {}, "result": {"content": [{"type": "text", "text": "Rendered"},
                {"type": "image", "data": data, "mimeType": "image/png"}]}}));
        let events = parser.parse(&rendered.to_string());
        let [_, AgentEvent::Tool { call }, AgentEvent::ToolImages { images, .. }] = &events[..] else {
            panic!("{events:?}")
        };
        assert_eq!(call.output.as_deref(), Some(r#"{"content":[{"text":"Rendered","type":"text"}]}"#));
        assert_eq!(images, &vec![ToolImage::Data(png)]);
    }

    #[test]
    fn reasoning_is_how_far_the_own_threads_total_grew() {
        let said = |thread: &str, total: u64, last: u64| {
            let usage = json!({"total": {"outputTokens": 90, "reasoningOutputTokens": total},
                               "last": {"outputTokens": 30, "reasoningOutputTokens": last}});
            json!({"method": "thread/tokenUsage/updated", "params": {"threadId": thread, "tokenUsage": usage}})
                .to_string()
        };
        let reasoned = |events: Vec<AgentEvent>| {
            events.into_iter().find_map(|event| match event {
                AgentEvent::Reasoning(tokens) => Some(tokens),
                _ => None,
            })
        };
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-6"}}"#);

        assert_eq!(reasoned(parser.parse(&said("t1", 50, 50))), Some(50));
        assert_eq!(reasoned(parser.parse(&said("t1", 80, 30))), Some(30));
        assert_eq!(reasoned(parser.parse(&said("t1", 80, 30))), None);
        assert_eq!(reasoned(parser.parse(&said("t2", 400, 40))), None);
    }

    #[test]
    fn what_a_thread_spent_is_how_far_its_total_grew() {
        let said = |thread: &str, total: [u64; 4], last: [u64; 4]| {
            let counts = |[input, cached, written, output]: [u64; 4]| {
                json!({"inputTokens": input, "cachedInputTokens": cached, "cacheWriteInputTokens": written,
                       "outputTokens": output})
            };
            let usage = json!({"total": counts(total), "last": counts(last)});
            json!({"method": "thread/tokenUsage/updated", "params": {"threadId": thread, "tokenUsage": usage}})
                .to_string()
        };
        let spent = |events: Vec<AgentEvent>| match &events[..] {
            [AgentEvent::Usage { spent, .. }] => (spent[0].model.clone(), spent[0].tokens),
            other => panic!("expected what it spent, got {other:?}"),
        };
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-6"}}"#);

        // A resumed thread's total counts what was spent before: only its last answer is new.
        let resumed = spent(parser.parse(&said("t1", [90_000, 80_000, 0, 900], [15_000, 12_000, 0, 50])));
        let tokens = Tokens { input: 3_000, cache_read: 12_000, cache_write: 0, output: 50 };
        assert_eq!(resumed, ("gpt-6".to_string(), tokens));

        let grown = spent(parser.parse(&said("t1", [120_000, 108_000, 500, 1_000], [1, 1, 1, 1])));
        assert_eq!(grown.1, Tokens { input: 1_500, cache_read: 28_000, cache_write: 500, output: 100 });
        assert_eq!(parser.parse(&said("t1", [120_000, 108_000, 500, 1_000], [1, 1, 1, 1])), vec![]);

        let agent = spent(parser.parse(&said("t2", [700, 0, 0, 30], [700, 0, 0, 30])));
        assert_eq!(agent.1, Tokens { input: 700, cache_read: 0, cache_write: 0, output: 30 });
    }

    #[test]
    fn shell_wrapper_is_removed_from_commands() {
        assert_eq!(shell_command("/bin/bash -lc 'cat greet.py'"), "cat greet.py");
        assert_eq!(
            shell_command(r#"/bin/bash -lc "pwd; rg -g 'AGENTS.md' \"a b\" $HOME""#),
            r#"pwd; rg -g 'AGENTS.md' "a b" $HOME"#
        );
        assert_eq!(shell_command("ls -la"), "ls -la");
    }

    #[test]
    fn the_thread_and_its_first_turn_are_asked_for_as_the_answers_arrive() {
        let mut parser = parser(turn(Access::Supervised));
        let asked = written(&parser.parse(r#"{"id":1,"result":{}}"#));
        assert_eq!(asked[0], json!({"method": "initialized"}));
        assert_eq!(asked[1]["method"], "thread/start");
        let thread = &asked[1]["params"];
        assert_eq!(
            (&thread["cwd"], &thread["approvalPolicy"], &thread["sandbox"]),
            (&json!("/srv/api"), &json!("untrusted"), &json!("read-only"))
        );

        let events = parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-6"}}"#);
        assert_eq!(events[0], AgentEvent::Session { id: "t1".to_string(), model: Some("gpt-6".to_string()) });
        let first_turn = &written(&events)[0];
        assert_eq!(first_turn["method"], "turn/start");
        let params = &first_turn["params"];
        assert_eq!(params["input"][0]["text"], "Fix it");
        assert_eq!(
            (&params["threadId"], &params["clientUserMessageId"], &params["effort"]),
            (&json!("t1"), &json!("m1"), &json!("high"))
        );
        assert_eq!(params["collaborationMode"]["mode"], "default");
        assert_eq!(params["collaborationMode"]["settings"]["model"], "gpt-6", "the model Codex chose is named");

        let resumed = Turn { session_id: Some("t0"), ..turn(Access::Full) };
        let asked = written(&self::parser(resumed).parse(r#"{"id":1,"result":{}}"#));
        assert_eq!((&asked[1]["method"], &asked[1]["params"]["threadId"]), (&json!("thread/resume"), &json!("t0")));
        assert_eq!(asked[1]["params"]["sandbox"], "danger-full-access");
    }

    #[test]
    fn gateway_sessions_delegate_openai_auth_and_direct_sessions_keep_their_own() {
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "thread-token".into(),
            mcp_servers: vec![],
            computer_use: None,
            bot: None,
        };
        for session_id in [None, Some("existing-session")] {
            for gateway_token in [None, Some("thread-token")] {
                let turn = Turn { session_id, gateway_token, mcp: Some(&mcp), ..turn(Access::Full) };
                let asked = written(&parser(turn).parse(r#"{"id":1,"result":{}}"#));
                let config = &asked[1]["params"]["config"];
                assert_eq!(config["mcp_servers"]["motile"]["http_headers"]["Authorization"], "Bearer thread-token");
                let provider = &config["model_providers"]["motile"];
                match gateway_token {
                    Some(_) => {
                        assert_eq!(provider["http_headers"][crate::gateway::CODEX_ACTOR_HEADER], "Bearer thread-token")
                    }
                    None => assert!(provider.is_null()),
                }
            }
        }
        let asked = written(
            &parser(Turn { gateway_token: Some("thread-token"), ..turn(Access::Full) })
                .parse(r#"{"id":1,"result":{}}"#),
        );
        assert_eq!(
            asked[1]["params"]["config"]["model_providers"]["motile"]["http_headers"]
                [crate::gateway::CODEX_ACTOR_HEADER],
            "Bearer thread-token"
        );
    }

    #[test]
    fn a_start_that_is_refused_fails_the_turn_and_a_resume_says_the_session_is_missing() {
        let mut parser = parser(turn(Access::Full));
        let refused = parser.parse(r#"{"id":2,"error":{"code":-32600,"message":"no rollout found"}}"#);
        assert_eq!(refused, vec![AgentEvent::Failed { message: "no rollout found".to_string() }]);

        let mut parser = self::parser(Turn { session_id: Some("t0"), ..turn(Access::Full) });
        let refused = parser.parse(r#"{"id":2,"error":{"code":-32600,"message":"no rollout found"}}"#);
        assert_eq!(refused, vec![AgentEvent::SessionMissing]);
    }

    fn handoff() -> crate::handoff::Handoff {
        let item = motile_protocol::wire::Item {
            id: "i0".into(),
            seq: 0,
            rev: 0,
            created_at: 0.0,
            media: vec![],
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind: motile_protocol::wire::ItemKind::User {
                text: "Earlier".into(),
                attachments: vec![],
                skills: Vec::new(),
                context: None,
                programs: Vec::new(),
                by: Actor::Unknown,
                side_chats: Vec::new(),
            },
        };
        let range = crate::handoff::Range::Full;
        crate::handoff::build("t", &[item], range, 1, crate::handoff::HANDOFF_CAP).unwrap().unwrap()
    }

    #[test]
    fn the_computer_use_driver_looks_freely_and_acts_as_the_access_says() {
        let driver = DriverAccess {
            command: "/data/computer-use/cua-driver-0.55.0/cua-driver".into(),
            arguments: vec!["mcp".into(), "--embedded".into()],
            variables: vec![("CUA_DRIVER_RS_HOME".into(), "/data/computer-use/state".into())],
            screen: vec![],
            own_display: None,
            through: None,
            lent: false,
            answers_dialogs: false,
        };
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers: vec![],
            computer_use: Some(driver),
            bot: None,
        };
        let server = |access| {
            let asked = written(&parser(Turn { mcp: Some(&mcp), ..turn(access) }).parse(r#"{"id":1,"result":{}}"#));
            asked[1]["params"]["config"]["mcp_servers"]["cua-driver"].clone()
        };
        let supervised = server(Access::Supervised);
        assert_eq!(supervised["command"], "/data/computer-use/cua-driver-0.55.0/cua-driver");
        assert_eq!(supervised["env"]["CUA_DRIVER_RS_HOME"], "/data/computer-use/state");
        assert_eq!(supervised["tools"]["get_window_state"]["approval_mode"], "approve");
        assert!(supervised["tools"].get("click").is_none());
        assert!(supervised["disabled_tools"].as_array().unwrap().contains(&json!("set_config")));
        assert!(supervised.get("default_tools_approval_mode").is_none());
        assert_eq!(server(Access::Full)["default_tools_approval_mode"], "approve");
    }

    #[test]
    fn what_the_thread_said_before_is_injected_before_the_first_turn() {
        let handoff = handoff();
        let mcp_servers = vec![("linear".to_string(), "http://127.0.0.1:8/mcp/linear".to_string())];
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers,
            computer_use: None,
            bot: None,
        };
        let mut parser = parser(Turn { handoff: Some(&handoff), mcp: Some(&mcp), ..turn(Access::Full) });
        let asked = written(&parser.parse(r#"{"id":1,"result":{}}"#));
        let server = &asked[1]["params"]["config"]["mcp_servers"]["motile"];
        assert_eq!(
            server,
            &json!({"url": "http://127.0.0.1:9/mcp", "http_headers": {"Authorization": "Bearer secret"},
                    "tool_timeout_sec": 3900})
        );
        let linear = &asked[1]["params"]["config"]["mcp_servers"]["linear"];
        assert_eq!(linear["url"], "http://127.0.0.1:8/mcp/linear");
        assert_eq!(linear["default_tools_approval_mode"], "approve");
        assert_eq!(linear["http_headers"]["Authorization"], "Bearer secret");

        let events = parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-6"}}"#);
        let inject = &written(&events)[0];
        assert_eq!((&inject["method"], &inject["id"]), (&json!("thread/inject_items"), &json!(3)));
        assert_eq!(inject["params"]["threadId"], "t1");
        assert_eq!(inject["params"]["items"], json!(handoff.codex_items()));

        let events = parser.parse(r#"{"id":3,"result":{}}"#);
        assert_eq!(events[0], AgentEvent::Accepted);
        let first_turn = &written(&events)[0];
        assert_eq!(first_turn["params"]["input"][0]["text"], "Fix it", "the turn has the user's message alone");
        assert_eq!(parser.parse(r#"{"id":4,"result":{"turn":{"id":"u1"}}}"#), vec![AgentEvent::Accepted]);
    }

    #[test]
    fn a_codex_that_takes_no_messages_is_told_the_thread_before_the_prompt() {
        let handoff = handoff();
        let mut parser = parser(Turn { handoff: Some(&handoff), ..turn(Access::Full) });
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let events = parser.parse(r#"{"id":3,"error":{"code":-32601,"message":"unknown method"}}"#);
        let text = written(&events)[0]["params"]["input"][0]["text"].as_str().unwrap().to_string();
        assert!(text.starts_with(&handoff.header) && text.ends_with("User message:\nFix it"), "{text}");

        let mut parser = self::parser(Turn { handoff: Some(&handoff), ..turn(Access::Full) });
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let failed = parser.parse(r#"{"id":3,"error":{"code":-32000,"message":"too many items"}}"#);
        assert_eq!(failed, vec![AgentEvent::Failed { message: "too many items".to_string() }]);
    }

    #[test]
    fn compacting_asks_codex_for_a_compaction_and_says_how_large_the_context_was_and_is() {
        let settings = Settings::default();
        let request: Value = serde_json::from_str(&input("thread1", "/compact", "m2", settings)).unwrap();
        assert_eq!(
            (&request["method"], &request["params"]),
            (&json!("thread/compact/start"), &json!({"threadId": "thread1"}))
        );

        let mut parser = parser(turn(Access::Full));
        let started = format!(r#"{{"id":{},"result":{{}}}}"#, request["id"]);
        assert_eq!(parser.parse(&started), vec![AgentEvent::Taken { id: "m2".into() }]);
        let usage = r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"thread1","tokenUsage":{"total":{},"last":{"inputTokens":14800,"outputTokens":240}}}}"#;
        parser.parse(usage);
        let item = |method: &str| {
            format!(r#"{{"method":"{method}","params":{{"item":{{"type":"contextCompaction","id":"c1"}}}}}}"#)
        };
        assert_eq!(parser.parse(&item("item/started")), vec![AgentEvent::Compacting { active: true }]);
        let left = r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"thread1","tokenUsage":{"total":{},"last":{"totalTokens":4100,"inputTokens":0,"outputTokens":0}}}}"#;
        assert_eq!(parser.parse(left), vec![]);
        let compacted = AgentEvent::Compacted { before: Some(15040), after: Some(4100) };
        assert_eq!(parser.parse(&item("item/completed")), vec![AgentEvent::Compacting { active: false }, compacted]);
        let refused = format!(r#"{{"id":{},"error":{{"message":"no rollout"}}}}"#, request["id"]);
        assert_eq!(parser.parse(&refused), vec![AgentEvent::Failed { message: "no rollout".into() }]);
    }

    #[test]
    fn a_prompt_sent_now_steers_the_turn_that_runs() {
        let request: Value = serde_json::from_str(&steer("thread1", "turn1", "Also this", "m2")).unwrap();
        assert_eq!(request["method"], "turn/steer");
        assert_eq!(request["params"]["threadId"], "thread1");
        assert_eq!(request["params"]["expectedTurnId"], "turn1");
        assert_eq!(request["params"]["clientUserMessageId"], "m2");
        assert_eq!(request["params"]["input"][0]["text"], "Also this");

        let mut parser = parser(turn(Access::Full));
        let steered = format!(r#"{{"id":{},"result":{{"turnId":"turn1"}}}}"#, request["id"]);
        assert_eq!(parser.parse(&steered), vec![]);
        let refused =
            format!(r#"{{"id":{},"error":{{"code":-32600,"message":"no active turn to steer"}}}}"#, request["id"]);
        assert_eq!(parser.parse(&refused), vec![AgentEvent::TooLate { id: "m2".to_string() }]);
    }

    #[test]
    fn a_prompt_the_turn_took_and_a_turn_that_follows_are_reported() {
        let mut parser = parser(turn(Access::Full));
        let taken = r#"{"method":"item/started","params":{"item":{"type":"userMessage","id":"u","clientId":"m2"}}}"#;
        assert_eq!(parser.parse(taken), vec![AgentEvent::Taken { id: "m2".to_string() }]);

        let started = r#"{"method":"turn/started","params":{"turn":{"id":"turn1"}}}"#;
        let turn = AgentEvent::Turn { id: "turn1".to_string() };
        assert_eq!(parser.parse(started), vec![turn.clone(), AgentEvent::Thinking { active: true }]);
        let ended = parser.parse(r#"{"method":"turn/completed","params":{"turn":{"id":"turn1","status":"failed","error":{"message":"Out of credits"}}}}"#);
        let summary = TurnSummary { is_error: true, ..Default::default() };
        let completed =
            AgentEvent::Completed { summary, result_text: Some("Out of credits".to_string()), preempted: false };
        assert_eq!(ended, vec![completed]);
        assert_eq!(parser.parse(started), vec![AgentEvent::Woke, turn, AgentEvent::Thinking { active: true }]);
    }

    #[test]
    fn a_limit_codex_refuses_at_before_saying_it_is_full_still_says_when_it_resets() {
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let limits = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"codex",
            "primary":{"usedPercent":99,"resetsAt":1800000000},"secondary":{"usedPercent":58,"resetsAt":1800500000}}}}"#;
        let premium = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"premium",
            "primary":null,"secondary":null}}}"#;
        let failed = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"u1","status":"failed",
            "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}"#;

        parser.parse(limits);
        parser.parse(premium);
        let ended = parser.parse(failed);
        assert!(
            matches!(&ended[..], [AgentEvent::Limited { resets_at: Some(at) }, AgentEvent::Completed { .. }] if *at == 1_800_000_000.0)
        );
    }

    #[test]
    fn a_limit_codex_said_nothing_of_is_asked_about_before_the_turn_ends() {
        let failed = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"u1","status":"failed",
            "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}"#;
        let mut signed_in = parser(turn(Access::Full));
        signed_in.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);

        let asked = written(&signed_in.parse(failed));
        assert_eq!((&asked[0]["id"], &asked[0]["method"]), (&json!("limits"), &json!("account/rateLimits/read")));
        let read = r#"{"id":"limits","result":{"rateLimits":{"limitId":"premium"},"rateLimitsByLimitId":{"codex":{
            "limitId":"codex","primary":{"usedPercent":99,"resetsAt":1800000000},"secondary":{"usedPercent":58,"resetsAt":1800500000}}}}}"#;
        let ended = signed_in.parse(read);
        assert!(
            matches!(&ended[..], [AgentEvent::Limited { resets_at: Some(at) }, AgentEvent::Completed { .. }] if *at == 1_800_000_000.0)
        );

        let mut unanswered = parser(turn(Access::Full));
        unanswered.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        unanswered.parse(failed);
        let refused = unanswered.parse(r#"{"id":"limits","error":{"message":"not signed in"}}"#);
        assert!(
            matches!(&refused[..], [AgentEvent::Limited { resets_at: None }, AgentEvent::Completed { .. }]),
            "a question Codex can't answer still ends the turn: {refused:?}"
        );

        let mut gateway = parser(Turn { gateway_token: Some("thread-token"), ..turn(Access::Full) });
        gateway.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let ended = gateway.parse(failed);
        assert!(
            matches!(&ended[..], [AgentEvent::Limited { resets_at: None }, AgentEvent::Completed { .. }]),
            "the server asks the gateway instead: {ended:?}"
        );
    }

    #[test]
    fn a_turn_both_full_limits_end_waits_for_the_later_reset() {
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let limits = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"codex",
            "primary":{"usedPercent":100,"resetsAt":1800000000},"secondary":{"usedPercent":100,"resetsAt":1800500000}}}}"#;
        let failed = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"u1","status":"failed",
            "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}}"#;

        parser.parse(limits);
        let ended = parser.parse(failed);
        assert!(
            matches!(&ended[..], [AgentEvent::Limited { resets_at: Some(at) }, AgentEvent::Completed { .. }] if *at == 1_800_500_000.0)
        );
    }

    #[test]
    fn a_turn_the_usage_limit_ends_says_when_the_limit_resets() {
        let mut parser = parser(turn(Access::Full));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"}}}"#);
        let limits = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"codex",
            "primary":{"usedPercent":100,"resetsAt":1800000000},"secondary":{"usedPercent":40,"resetsAt":1800500000}}}}"#;
        let model = r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"spark",
            "primary":{"usedPercent":100,"resetsAt":1900000000}}}}"#;
        let error = r#"{"method":"error","params":{"threadId":"t1","turnId":"u1","willRetry":false,
            "error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}"#;
        let failed = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"u1","status":"failed",
            "error":{"message":"You've hit your usage limit."}}}}"#;

        assert_eq!(parser.parse(limits), vec![]);
        assert_eq!(parser.parse(model), vec![], "a model's own limit isn't the account's");
        assert_eq!(parser.parse(error), vec![]);
        let ended = parser.parse(failed);
        assert!(
            matches!(&ended[..], [AgentEvent::Limited { resets_at: Some(at) }, AgentEvent::Completed { .. }] if *at == 1_800_000_000.0)
        );

        let other = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"status":"failed",
            "error":{"message":"Bad request","codexErrorInfo":{"badRequest":{}}}}}}"#;
        assert!(matches!(parser.parse(other)[..], [AgentEvent::Completed { .. }]));
    }

    #[test]
    fn a_turn_an_expired_sign_in_ends_says_the_account_is_signed_out() {
        let mut parser = parser(turn(Access::Full));
        let failed = r#"{"method":"turn/completed","params":{"threadId":"t1","turn":{"id":"u1","status":"failed",
            "error":{"message":"Your access token could not be refreshed.","codexErrorInfo":"unauthorized"}}}}"#;

        assert!(matches!(parser.parse(failed)[..], [AgentEvent::SignedOut, AgentEvent::Completed { .. }]));
    }

    #[test]
    fn an_mcp_tool_codex_asks_about_is_asked_of_the_user_as_its_call() {
        let mut parser = parser(turn(Access::Supervised));
        let asked = parser.parse(
            r#"{"id":7,"method":"mcpServer/elicitation/request","params":{"threadId":"t1","turnId":"u1",
            "serverName":"cua-driver","mode":"form","message":"Allow cua-driver to run tool \"click\"?",
            "requestedSchema":{"type":"object","properties":{}},
            "_meta":{"codex_approval_kind":"mcp_tool_call","tool_name":"click","tool_params":{"pid":4,"element_token":"s1:3"}}}}"#,
        );
        let [AgentEvent::Approval(click)] = &asked[..] else { panic!("expected an approval, got {asked:?}") };
        assert_eq!(click.tool_name, "mcp__cua-driver__click");
        assert_eq!(serde_json::from_str::<Value>(&click.input).unwrap(), json!({"pid": 4, "element_token": "s1:3"}));
        let nothing = HashMap::new();
        let allowed: Value = serde_json::from_str(&answer(click, true, &nothing).unwrap()).unwrap();
        assert_eq!(allowed, json!({"id": 7, "result": {"action": "accept", "content": {}}}));
        let refused: Value = serde_json::from_str(&answer(click, false, &nothing).unwrap()).unwrap();
        assert_eq!(refused["result"]["action"], "decline");

        let form = parser.parse(
            r#"{"id":8,"method":"mcpServer/elicitation/request","params":{"serverName":"forms","mode":"form",
            "message":"Your name?","requestedSchema":{"type":"object","properties":{"name":{"type":"string"}}}}}"#,
        );
        let [AgentEvent::Write(declined)] = &form[..] else { panic!("expected a refusal, got {form:?}") };
        assert!(declined.contains("decline"), "a form Motile can't show is refused");
    }

    #[test]
    fn a_command_and_an_edit_that_need_approval_are_asked_about_and_answered() {
        let mut parser = parser(turn(Access::Supervised));
        let asked = parser.parse(
            r#"{"id":0,"method":"item/commandExecution/requestApproval","params":{"itemId":"c","command":"/bin/bash -lc 'touch x'"}}"#,
        );
        let [AgentEvent::Approval(command)] = &asked[..] else { panic!("expected an approval, got {asked:?}") };
        assert_eq!((command.tool_name.as_str(), command.input.as_str()), ("Bash", r#"{"command":"touch x"}"#));
        let nothing = HashMap::new();
        let allowed: Value = serde_json::from_str(&answer(command, true, &nothing).unwrap()).unwrap();
        assert_eq!(allowed, json!({"id": 0, "result": {"decision": "accept"}}));
        let refused: Value = serde_json::from_str(&answer(command, false, &nothing).unwrap()).unwrap();
        assert_eq!(refused["result"]["decision"], "decline");
        let resolved = parser.parse(r#"{"method":"serverRequest/resolved","params":{"requestId":0}}"#);
        assert_eq!(resolved, vec![AgentEvent::ApprovalWithdrawn { id: command.id.clone() }]);

        parser.parse(
            r#"{"method":"item/started","params":{"item":{"type":"fileChange","id":"e","status":"inProgress",
            "changes":[{"path":"/srv/api/a.rs","kind":{"type":"update"},"diff":"-a\n+b"}]}}}"#,
        );
        let asked = parser.parse(r#"{"id":"r2","method":"item/fileChange/requestApproval","params":{"itemId":"e"}}"#);
        let [AgentEvent::Approval(edit)] = &asked[..] else { panic!("expected an approval, got {asked:?}") };
        let input: Value = serde_json::from_str(&edit.input).unwrap();
        assert_eq!((edit.tool_name.as_str(), &input["file_path"]), ("Edit", &json!("/srv/api/a.rs")));
        let allowed: Value = serde_json::from_str(&answer(edit, true, &nothing).unwrap()).unwrap();
        assert_eq!(allowed["id"], "r2", "the answer names the request as Codex did");
    }

    #[test]
    fn questions_are_answered_by_their_ids() {
        let mut parser = parser(turn(Access::Full));
        let asked = parser.parse(
            r#"{"id":4,"method":"item/tool/requestUserInput","params":{"itemId":"q","questions":[{"id":"color",
            "header":"Color","question":"Which color?","options":[{"label":"Blue","description":"Calm"}]}]}}"#,
        );
        let [AgentEvent::Approval(questions)] = &asked[..] else { panic!("expected questions, got {asked:?}") };
        assert_eq!(questions.tool_name, "AskUserQuestion");
        let chosen = HashMap::from([("Which color?".to_string(), "Blue".to_string())]);
        let answered: Value = serde_json::from_str(&answer(questions, true, &chosen).unwrap()).unwrap();
        assert_eq!(answered, json!({"id": 4, "result": {"answers": {"color": {"answers": ["Blue"]}}}}));
    }

    #[test]
    fn a_plan_is_presented_when_its_turn_ends_and_carried_out_in_the_next() {
        let mut parser = parser(turn(Access::AcceptEdits));
        parser.parse(r#"{"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-6"}}"#);
        let plan = parser
            .parse(r###"{"method":"item/completed","params":{"item":{"type":"plan","id":"p","text":"## Do it"}}}"###);
        assert!(
            matches!(&plan[..], [_, AgentEvent::Tool { call }] if call.name == "ExitPlanMode" && call.status == ToolStatus::Succeeded)
        );
        let ended =
            parser.parse(r#"{"method":"turn/completed","params":{"turn":{"id":"turn1","status":"completed"}}}"#);
        let [AgentEvent::Completed { .. }, AgentEvent::Approval(approval)] = &ended[..] else {
            panic!("expected the turn's end and then the plan, got {ended:?}")
        };

        let nothing = HashMap::new();
        assert_eq!(answer(approval, false, &nothing), None);
        let implement: Value = serde_json::from_str(&answer(approval, true, &nothing).unwrap()).unwrap();
        assert_eq!(implement["method"], "turn/start");
        assert_eq!(implement["params"]["threadId"], "t1");
        assert_eq!(implement["params"]["collaborationMode"]["mode"], "default");
        assert_eq!(implement["params"]["collaborationMode"]["settings"]["model"], "gpt-6");
    }

    #[test]
    fn reads_the_command_inside_powershell() {
        let full = r#""C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command 'Get-ChildItem -Name ''a b'''"#;
        assert_eq!(super::shell_command(full), "Get-ChildItem -Name 'a b'");
        assert_eq!(super::shell_command("pwsh.exe -Command git status"), "git status");
        assert_eq!(super::shell_command("powershell.exe -File x.ps1"), "powershell.exe -File x.ps1");
        assert_eq!(super::shell_command("cargo test"), "cargo test");
    }
}
