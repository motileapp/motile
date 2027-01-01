//! `claude -p --input-format stream-json --output-format stream-json --verbose
//! --include-partial-messages --replay-user-messages --permission-prompt-tool stdio`. Prompts are
//! written to stdin one JSON line each, and the process stays for as long as stdin is open or
//! something it started is still running. A prompt written once the turn has ended starts the
//! next one. One written with priority `now` while it works is taken at once: what the turn runs
//! moves to the background, or the turn is stopped, with a result that says so, and the prompt is
//! answered next. It repeats a prompt on stdout when it takes it. It asks on stdout before a tool
//! call that needs approval and reads the answer from stdin, where it also takes changed settings.
//! It says which MCP servers have connected when asked, before its first turn too.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use motile_protocol::wire::{
    Access, Agent, Approval, Goal, GoalState, Item, ItemKind, SkillMention, Subagent, Tokens, ToolStatus, TurnSummary,
    Workflow, WorkflowAgent,
};
use serde_json::{Value, json};

use super::{AgentEvent, Background, GoalChange, ModelUsage, Prompt, Turn, content_images};
use crate::computer_use::{self, DriverAccess};
use crate::forks::ForkAt;
use crate::mcp::McpAccess;

/// Background tasks that watch a command: the Monitor tool's and shells left running.
const WATCH_TASKS: [&str; 4] = ["local_bash", "shell", "monitor", "monitor_mcp"];
/// Background tasks that are only bookkeeping.
const IDLE_TASKS: [&str; 2] = ["plan", "dream"];
/// A background task that runs a workflow, a script that starts agents of its own.
const WORKFLOW_TASK: &str = "local_workflow";
/// Where the reply of the call that started an agent says its id, which a message to it names.
const AGENT_ID: &str = "agentId: ";
/// What Claude Code says when the session it was told to resume isn't in its folder.
pub const NO_CONVERSATION: &str = "No conversation found";
/// What it says when the session it is to fork has no such message.
const NO_MESSAGE: &str = "No message found with message.uuid";
/// The model of what Claude Code says itself.
const SYNTHETIC: &str = "<synthetic>";
/// What the answer to `mcp_lines` is known by.
const MCP_SETUP: &str = "mcp_setup:";
/// How claude.ai's connectors are named among the MCP servers.
const CONNECTOR: &str = "claude.ai ";
/// How long Claude Code may take to list claude.ai's connectors once it has started.
const CONNECTORS_LISTED_WITHIN: Duration = Duration::from_secs(2);

fn permission_mode(access: Access) -> &'static str {
    match access {
        Access::Supervised => "default",
        Access::AcceptEdits => "acceptEdits",
        Access::Auto => "auto",
        Access::Full => "bypassPermissions",
    }
}

pub fn arguments(turn: &Turn) -> Vec<String> {
    let mut arguments: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(String::from)
    .into();
    if let Some(mcp) = turn.mcp {
        let setup = McpSetup::of(mcp);
        arguments.extend([
            "--mcp-config".to_string(),
            json!({"mcpServers": setup.servers}).to_string(),
            "--allowedTools".to_string(),
            setup.allowed.join(","),
        ]);
        if !setup.hidden.is_empty() {
            arguments.extend(["--disallowedTools".to_string(), setup.hidden.join(",")]);
        }
    }
    arguments.extend(
        [
            // Lets a thread be given full access while its process runs.
            "--allow-dangerously-skip-permissions",
            "--permission-mode",
            permission_mode(turn.access),
        ]
        .map(String::from),
    );
    if let Some(model) = turn.model {
        arguments.extend(["--model".to_string(), called(model).to_string()]);
    }
    if let Some(effort) = turn.effort {
        arguments.extend(["--effort".to_string(), effort.to_string()]);
    }
    if let Some(session_id) = turn.session_id {
        arguments.extend(["--resume".to_string(), session_id.to_string()]);
    }
    if let Some(at) = turn.fork {
        arguments.push("--fork-session".to_string());
        if let ForkAt::Through(message) = at {
            arguments.extend(["--resume-session-at".to_string(), message.clone()]);
        }
    }
    arguments.extend(["--append-system-prompt".to_string(), super::instructions(turn)]);
    arguments
}

/// The variable that has a process run every model with the smaller context window.
pub const SMALLER_CONTEXT: &str = "CLAUDE_CODE_DISABLE_1M_CONTEXT";

fn called(model: &str) -> &str {
    super::model_and_window(Agent::Claude, model).0
}

/// The arguments with the long ones moved into files in `folder`, which has to last as long as the
/// process: Windows caps a command line at 32767 characters, and the instructions alone come close.
pub fn into_files(arguments: Vec<String>, folder: &Path) -> std::io::Result<Vec<String>> {
    let mut moved = Vec::with_capacity(arguments.len());
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let file = match argument.as_str() {
            "--append-system-prompt" => Some(("--append-system-prompt-file", "instructions.md")),
            "--mcp-config" => Some(("--mcp-config", "mcp.json")),
            _ => None,
        };
        let (Some((flag, name)), Some(value)) = (file, arguments.as_slice().first()) else {
            moved.push(argument);
            continue;
        };
        let path = folder.join(name);
        std::fs::write(&path, value)?;
        arguments.next();
        moved.extend([flag.to_string(), path.to_string_lossy().into_owned()]);
    }
    Ok(moved)
}

/// The MCP servers a process is given, the tools it uses without asking and those it doesn't get.
struct McpSetup {
    servers: serde_json::Map<String, Value>,
    allowed: Vec<String>,
    hidden: Vec<String>,
}

impl McpSetup {
    fn of(mcp: &McpAccess) -> Self {
        // The token is read from the environment, so that it never shows among the arguments.
        let headers = json!({"Authorization": format!("${{{}}}", crate::mcp::AUTHORIZATION_VARIABLE)});
        let server = |url: &str| json!({"type": "http", "url": url, "headers": headers});
        let mut servers = serde_json::Map::new();
        for (slug, url) in &mcp.mcp_servers {
            servers.insert(slug.clone(), server(url));
        }
        servers.insert(crate::mcp::SERVER_NAME.to_string(), server(&mcp.url));
        // The gateway's MCP servers ask for approval themselves, as their tools' permissions say.
        let gateway_tools = mcp.mcp_servers.iter().map(|(slug, _)| format!("mcp__{slug}"));
        let mut allowed: Vec<String> = mcp.tools().iter().map(|tool| tool.to_string()).chain(gateway_tools).collect();
        let mut hidden = Vec::new();
        if let Some(driver) = &mcp.computer_use {
            let driver = match &driver.through {
                Some(url) => server(url),
                None => computer_use_server(driver),
            };
            servers.insert(computer_use::SERVER_NAME.to_string(), driver);
            allowed.extend(computer_use::LOOKING_TOOLS.iter().map(|tool| computer_use_tool(tool)));
            hidden.extend(computer_use::HIDDEN_TOOLS.iter().map(|tool| computer_use_tool(tool)));
        }
        Self { servers, allowed, hidden }
    }
}

/// Lines that give a running process the MCP servers it is to have now, in place of all it had,
/// with the tools it uses without asking. Unchanged servers stay connected.
pub fn mcp_lines(mcp: &McpAccess) -> String {
    let setup = McpSetup::of(mcp);
    let servers = json!({"subtype": "mcp_set_servers", "servers": setup.servers, "denied_tools": setup.hidden});
    let allowed = json!({"subtype": "apply_flag_settings", "settings": {"permissions": {"allow": setup.allowed}}});
    let request_id = format!("{MCP_SETUP}{}", random_id());
    let servers = format!("{}\n", json!({"type": "control_request", "request_id": request_id, "request": servers}));
    servers + &control(allowed)
}

/// The computer use driver as a server Claude Code starts, which every tool its access allows
/// reaches: the ones that act ask for approval as the thread's access says.
fn computer_use_server(driver: &DriverAccess) -> Value {
    let variables: serde_json::Map<String, Value> =
        driver.variables.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
    json!({"type": "stdio", "command": driver.command, "args": driver.arguments, "env": variables})
}

fn computer_use_tool(tool: &str) -> String {
    format!("mcp__{}__{tool}", computer_use::SERVER_NAME)
}

/// Starts the ids of the lines that clear a goal without the user having asked in a message, so that
/// nothing of what they do shows.
const QUIET: &str = "60a1c1ea-0000-4000-8000-";

/// The line that clears the goal the session has.
pub fn clear_goal_line() -> String {
    let id = format!("{QUIET}{}", &random_id()[QUIET.len()..]);
    format!("{}\n", json!({"type": "user", "uuid": id, "message": {"role": "user", "content": "/goal clear"}}))
}

fn is_quiet(id: &Value) -> bool {
    id.as_str().is_some_and(|id| id.starts_with(QUIET))
}

/// The line that gives Claude Code `prompt`, where it runs the last of `skills` the prompt names.
pub fn input(prompt: &Prompt, skills: &[SkillMention], id: &str) -> String {
    let content = prompt.claude_content(skills);
    format!("{}\n", json!({"type": "user", "uuid": id, "message": {"role": "user", "content": content}}))
}

pub fn steer(prompt: &Prompt, skills: &[SkillMention], id: &str) -> String {
    let message = json!({"role": "user", "content": prompt.claude_content(skills)});
    let line = json!({"type": "user", "uuid": id, "message": message, "priority": "now", "origin": {"kind": "human"}});
    format!("{line}\n")
}

fn leaves_plan_mode(approval: &Approval) -> bool {
    approval.tool_name == super::PLAN_TOOL
}

/// The line that allows or refuses the tool call the process asked about. `answers` is what the
/// user chose when the call asked them questions, and `access` what an approved plan is carried
/// out with.
pub fn answer(approval: &Approval, allow: bool, answers: &HashMap<String, String>, access: Access) -> String {
    let mut decision = json!({"behavior": "deny", "message": "The user refused this."});
    if allow {
        let mut input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
        if !answers.is_empty() {
            input["answers"] = json!(answers);
        }
        decision = json!({"behavior": "allow", "updatedInput": input});
    }
    if allow && leaves_plan_mode(approval) {
        let mode = json!({"type": "setMode", "mode": permission_mode(access), "destination": "session"});
        decision["updatedPermissions"] = json!([mode]);
    }
    let response = json!({"subtype": "success", "request_id": approval.id, "response": decision});
    format!("{}\n", json!({"type": "control_response", "response": response}))
}

fn control(request: Value) -> String {
    format!("{}\n", json!({"type": "control_request", "request_id": random_id(), "request": request}))
}

/// The line that stops the turn the process is on, as its SDK's `interrupt()` does.
pub fn interrupt() -> String {
    control(json!({"subtype": "interrupt"}))
}

/// Lines that give a running process the settings of its thread that changed.
pub fn model_line(model: Option<&str>) -> String {
    control(json!({"subtype": "set_model", "model": model.map(called)}))
}

/// Offered as an effort, though to Claude Code it is `xhigh` with a setting that has it plan a
/// workflow of agents for every task.
pub const ULTRACODE: &str = "ultracode";

pub fn effort_line(effort: Option<&str>) -> String {
    let ultracode = effort == Some(ULTRACODE);
    let level = if ultracode { Some("xhigh") } else { effort };
    let settings = json!({"effortLevel": level, "ultracode": ultracode});
    control(json!({"subtype": "apply_flag_settings", "settings": settings}))
}

/// The line that puts the process in the thread's mode: as its access changes, and before each
/// prompt, since Claude Code leaves a process it entered plan mode with by itself in that mode.
pub fn access_line(access: Access) -> String {
    control(json!({"subtype": "set_permission_mode", "mode": permission_mode(access)}))
}

/// Asks which MCP servers are connected, which Claude Code answers before its first turn too.
pub fn mcp_status_line() -> String {
    control(json!({"subtype": "mcp_status"}))
}

/// The MCP servers the answer to `mcp_status_line` lists. `None` for any other line.
pub fn mcp_servers(line: &str) -> Option<Vec<Value>> {
    let mut object: Value = serde_json::from_str(line).ok()?;
    if object["type"] != "control_response" {
        return None;
    }
    match object["response"]["response"]["mcpServers"].take() {
        Value::Array(servers) => Some(servers),
        _ => None,
    }
}

/// Whether the MCP servers are ready for a turn, `waited` after the process started: none still
/// connects, and claude.ai's connectors, which it fetches as it starts, are listed, unless they had
/// the time to be.
pub fn mcp_ready(servers: &[Value], waited: Duration) -> bool {
    if servers.iter().any(|server| server["status"] == "pending") {
        return false;
    }
    let listed = servers.iter().any(|server| server["name"].as_str().is_some_and(|name| name.starts_with(CONNECTOR)));
    listed || waited >= CONNECTORS_LISTED_WITHIN
}

/// The address of Motile's MCP server, if the process of `turn` is given that one alone and runs on a
/// Gateway account, where Claude Code leaves claude.ai's connectors out. Any other server may list
/// more tools after it connects, so a process with one waits as long as ever.
pub fn only_motile(turn: &Turn) -> Option<String> {
    if turn.agent != Agent::Claude || turn.gateway_token.is_none() {
        return None;
    }
    let mcp = turn.mcp.filter(|mcp| mcp.mcp_servers.is_empty() && mcp.computer_use.is_none())?;
    Some(mcp.url.clone())
}

/// Whether `servers` are Motile's at `url` alone, connected with its tools, which never change.
pub fn only_motile_is_ready(servers: &[Value], url: &str) -> bool {
    let [server] = servers else { return false };
    let is_motile = server["name"] == crate::mcp::SERVER_NAME && server["config"]["url"] == url;
    let has_tools = server["tools"].as_array().is_some_and(|tools| !tools.is_empty());
    is_motile && has_tools && server["status"] == "connected"
}

#[derive(Default)]
pub struct Parser {
    message_id: String,
    open_block: Option<(u64, String)>,
    /// The tool calls that started streaming and aren't written out yet.
    unwritten_tools: Vec<String>,
    anonymous_blocks: u64,
    /// The turn has ended; the next one starts in the same process.
    ended: bool,
    /// The turn ended with an error, such as the usage limit, after which a task that settles
    /// doesn't always wake the agent.
    ended_in_error: bool,
    /// The agents it started, by its name for each: the tool call that started one, and whether
    /// it still works.
    tasks: HashMap<String, (String, bool)>,
    limited_workflows: HashMap<String, String>,
    compacting: bool,
    /// The turn ran a command of Claude Code's own, such as `/compact`, which ends it with a result
    /// of no turns.
    local_command: bool,
    /// A command the user didn't send runs, such as the one that clears a goal, up to its result.
    quiet: bool,
    /// The turn compacted the conversation, which says so in a row of its own.
    compacted: bool,
    /// What Claude Code said about a failed API call, which it reports again as the turn's error.
    api_error: Option<String>,
    /// The failed API call was refused for the usage limit.
    rate_limited: bool,
    /// The failed API call was refused because the account is no longer signed in.
    signed_out: bool,
    /// The usage limits that refuse the agent, by window, with when each resets.
    refused: HashMap<String, Option<f64>>,
    /// The model the session runs, as it said when it started.
    model: Option<String>,
    /// How large the session's conversation was at its last answer.
    context_used: Option<u64>,
    /// What the session had spent on each model at the last result, which Claude Code counts from.
    spent: Vec<ModelUsage>,
}

impl Parser {
    /// Reads a process that resumes or forks a session which had spent `spent`, and had started
    /// the agents in `started`, which a message brings back on the calls that started them.
    pub fn resuming(spent: Vec<ModelUsage>, started: Vec<StartedAgent>) -> Self {
        let tasks = started.into_iter().map(|agent| (agent.id, (agent.tool_id, false))).collect();
        Self { spent, tasks, ..Self::default() }
    }

    pub fn parse(&mut self, line: &str) -> Vec<AgentEvent> {
        let Ok(object) = serde_json::from_str::<Value>(line) else { return vec![] };
        if let Some(parent) = object["parent_tool_use_id"].as_str() {
            return self.parse_subagent(parent, &object);
        }
        if self.quiet && self.is_of_quiet_command(&object) {
            return vec![];
        }
        match object["type"].as_str() {
            Some("system") => self.parse_system(&object),
            Some("stream_event") => self.parse_stream_event(&object["event"]),
            Some("assistant") if object["error"].is_string() => {
                self.api_error = Some(content_text(&object["message"]["content"]));
                self.rate_limited = object["error"] == "rate_limit";
                self.signed_out = object["error"] == "authentication_failed";
                self.cut_off_tools()
            }
            Some("rate_limit_event") => {
                self.note_rate_limit(&object["rate_limit_info"]);
                vec![]
            }
            Some("assistant") if goal_set(&object).is_some() => goal_set(&object).into_iter().collect(),
            Some("assistant") => {
                let grown = self.note_context(&object["message"]["usage"]);
                let mark = object["uuid"].as_str().map(|id| AgentEvent::Mark { id: id.to_string() });
                let cleared = says(&object, "Goal cleared").then_some(AgentEvent::Goal(GoalChange::Cleared));
                self.parse_assistant(&object["message"]).into_iter().chain(cleared).chain(grown).chain(mark).collect()
            }
            Some("user") if object["isReplay"] == true => {
                let taken = object["uuid"].as_str().map(|id| AgentEvent::Taken { id: id.to_string() });
                taken.into_iter().chain(self.local_output(&object)).collect()
            }
            Some("command_lifecycle") if is_quiet(&object["command_uuid"]) => {
                self.quiet = object["state"] == "started";
                vec![]
            }
            // A message the next one cut off before the model answered it is never repeated.
            Some("command_lifecycle") if matches!(object["state"].as_str(), Some("started" | "completed")) => {
                match object["command_uuid"].as_str() {
                    Some(id) => vec![AgentEvent::Taken { id: id.to_string() }],
                    None => vec![],
                }
            }
            Some("user") if object["goal_not_met"] == true => unmet_goal(&object["message"]).into_iter().collect(),
            Some("user") => parse_user(&object["message"]),
            Some("control_request") => parse_control_request(&object),
            Some("control_response") => mcp_refused(&object["response"]),
            Some("control_cancel_request") => {
                let id = object["request_id"].as_str().unwrap_or_default().to_string();
                vec![AgentEvent::ApprovalWithdrawn { id }]
            }
            // A resumed session whose monitor was cut off starts by ending a turn nobody took.
            Some("result") if ran_nothing(&object) && !self.local_command && object["local_command"].is_null() => {
                vec![]
            }
            Some("result") if missing_session(&object) => vec![AgentEvent::SessionMissing],
            Some("result") => {
                self.compacting = false;
                self.ended = true;
                self.ended_in_error = object["is_error"] == true;
                self.local_command = false;
                self.compacted = false;
                let usage = self.parse_usage(&object["modelUsage"]);
                let limited = self.limit(&object);
                let signed_out = std::mem::take(&mut self.signed_out).then_some(AgentEvent::SignedOut);
                let result = parse_result(&object, self.api_error.take());
                let taken = consumed(&object, &result);
                let fast = object["fast_mode_state"].as_str().map(|state| AgentEvent::Fast(state == "on"));
                usage.into_iter().chain(limited).chain(signed_out).chain(taken).chain(fast).chain([result]).collect()
            }
            _ => vec![],
        }
    }

    fn is_of_quiet_command(&mut self, object: &Value) -> bool {
        match object["type"].as_str() {
            Some("assistant") => object["message"]["model"] == SYNTHETIC,
            Some("user") => is_quiet(&object["uuid"]),
            Some("result") if ran_nothing(object) => {
                self.quiet = false;
                true
            }
            _ => false,
        }
    }

    fn note_context(&mut self, usage: &Value) -> Option<AgentEvent> {
        let counts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens", "output_tokens"];
        let used: u64 = counts.iter().filter_map(|count| usage[count].as_u64()).sum();
        if used == 0 || self.context_used == Some(used) {
            return None;
        }
        self.context_used = Some(used);
        Some(AgentEvent::Usage { spent: vec![], context_window: None, context_used: Some(used) })
    }

    /// What the session spent on each model since the last result, from what it has spent since it
    /// began, which every result repeats, and how much of its model's context it takes.
    fn parse_usage(&mut self, models: &Value) -> Option<AgentEvent> {
        let totals = model_usage(models);
        if totals.is_empty() {
            return None;
        }
        let spent = totals.iter().map(|total| added(total, &self.spent)).collect();
        self.spent = totals;
        let window_of = |model: &str| models[model]["contextWindow"].as_u64();
        let any_window = || models.as_object()?.values().filter_map(|usage| usage["contextWindow"].as_u64()).max();
        let context_window = self.model.as_deref().and_then(window_of).or_else(any_window);
        Some(AgentEvent::Usage { spent, context_window, context_used: self.context_used })
    }

    /// Keeps which usage limits refuse the agent. One that allows overage doesn't.
    fn note_rate_limit(&mut self, info: &Value) {
        let window = info["rateLimitType"].as_str().unwrap_or("unknown").to_string();
        let overage = matches!(info["overageStatus"].as_str(), Some("allowed" | "allowed_warning"))
            || info["isUsingOverage"] == true
            || info["overageInUse"] == true;
        match info["status"].as_str() {
            Some("rejected") if !overage => self.refused.insert(window, info["resetsAt"].as_f64()),
            Some(_) => self.refused.remove(&window),
            None => None,
        };
    }

    /// The usage limit that ended the turn this result ends, if one did.
    fn limit(&mut self, result: &Value) -> Option<AgentEvent> {
        let is_error =
            result["is_error"].as_bool().unwrap_or(result["subtype"] != "success") || self.api_error.is_some();
        let reason = result["terminal_reason"].as_str();
        let status = result["api_error_status"].as_u64();
        let limited = std::mem::take(&mut self.rate_limited)
            || !self.refused.is_empty()
            || status == Some(429)
            || reason == Some("blocking_limit");
        let for_limit =
            matches!(reason, None | Some("api_error" | "blocking_limit")) && matches!(status, None | Some(429));
        if !is_error || !limited || !for_limit {
            return None;
        }
        Some(AgentEvent::Limited { resets_at: super::latest_reset(self.refused.values().copied()) })
    }

    /// What an agent the thread's agent started says and does, which arrives in whole messages.
    fn parse_subagent(&mut self, parent: &str, object: &Value) -> Vec<AgentEvent> {
        let events = match object["type"].as_str() {
            Some("assistant") => self.parse_assistant(&object["message"]),
            Some("user") => parse_user(&object["message"]),
            Some("control_request") => return parse_control_request(object),
            _ => vec![],
        };
        let sub = |event| AgentEvent::Sub { parent: parent.to_string(), event: Box::new(event) };
        events.into_iter().map(sub).collect()
    }

    fn task_started(&mut self, object: &Value) -> Vec<AgentEvent> {
        let kind = object["task_type"].as_str().unwrap_or_default();
        if WATCH_TASKS.contains(&kind) || IDLE_TASKS.contains(&kind) {
            return vec![];
        }
        let (Some(task_id), Some(tool_id)) = (object["task_id"].as_str(), object["tool_use_id"].as_str()) else {
            return vec![];
        };
        // An agent that is sent a message later starts again; it stays with the call that made it.
        let task = self.tasks.entry(task_id.to_string()).or_insert_with(|| (tool_id.to_string(), true));
        task.1 = true;
        self.limited_workflows.remove(task_id);
        let workflow = (kind == WORKFLOW_TASK).then(|| workflow(&object["description"], &[]));
        let agent =
            Subagent { kind: text(&object["subagent_type"]), workflow, ..subagent(ToolStatus::Running, object) };
        vec![AgentEvent::Task { tool_id: task.0.clone(), agent }]
    }

    fn task_progress(&mut self, object: &Value) -> Vec<AgentEvent> {
        let task_id = object["task_id"].as_str().unwrap_or_default();
        let Some((tool_id, true)) = self.tasks.get(task_id) else {
            return vec![];
        };
        let progress = object["workflow_progress"].as_array();
        let workflow = progress.map(|progress| workflow(&object["summary"], progress));
        let exhausted = workflow.as_ref().and_then(|workflow| {
            workflow
                .agents
                .iter()
                .filter(|agent| agent.status == ToolStatus::Failed)
                .filter_map(|agent| agent.result.as_deref())
                .find(|error| exhausted_usage(error))
        });
        let stop = exhausted.filter(|_| !self.limited_workflows.contains_key(task_id)).map(|error| {
            self.limited_workflows.insert(task_id.to_string(), error.to_string());
            AgentEvent::Write(control(json!({"subtype": "stop_task", "task_id": task_id})))
        });
        let limited = self.limited_workflows.contains_key(task_id);
        let progress = match limited {
            true => Some("Stopping at its usage limit".to_string()),
            false => text(&object["description"]),
        };
        let agent = Subagent { progress, workflow, limited, ..subagent(ToolStatus::Running, object) };
        std::iter::once(AgentEvent::Task { tool_id: tool_id.clone(), agent }).chain(stop).collect()
    }

    fn task_ended(&mut self, object: &Value) -> Vec<AgentEvent> {
        let task_id = object["task_id"].as_str().unwrap_or_default();
        let Some((tool_id, working)) = self.tasks.get_mut(task_id) else {
            return vec![];
        };
        *working = false;
        let status = if object["status"] == "completed" { ToolStatus::Succeeded } else { ToolStatus::Failed };
        let limit = self.limited_workflows.get(task_id);
        let result = limit.cloned().or_else(|| text(&object["summary"]));
        let status = if limit.is_some() { ToolStatus::Failed } else { status };
        let stopped = limit.is_none() && object["status"] == "stopped";
        let agent = Subagent { result, stopped, limited: limit.is_some(), ..subagent(status, object) };
        vec![AgentEvent::Task { tool_id: tool_id.clone(), agent }]
    }

    /// A task of its own that settles once the turn has ended well wakes the agent with it, before
    /// the task leaves the background and the next turn starts.
    fn woken_by_task(&mut self, object: &Value) -> Option<AgentEvent> {
        let settled = matches!(object["status"].as_str(), Some("completed" | "failed"));
        if !settled || object["owned_by_subagent"] == true || self.ended_in_error {
            return None;
        }
        std::mem::take(&mut self.ended).then_some(AgentEvent::Woke)
    }

    fn set_compacting(&mut self, active: bool) -> Vec<AgentEvent> {
        if std::mem::replace(&mut self.compacting, active) == active {
            return vec![];
        }
        vec![AgentEvent::Compacting { active }]
    }

    /// The conversation was summarized: the row that says so, and the context it takes now.
    fn compacted(&mut self, metadata: &Value) -> Vec<AgentEvent> {
        self.local_command = true;
        self.compacted = true;
        let (before, after) = (metadata["pre_tokens"].as_u64(), metadata["post_tokens"].as_u64());
        self.context_used = after.or(self.context_used);
        let mut events = self.set_compacting(false);
        events.push(AgentEvent::Compacted { before, after });
        if let Some(after) = after {
            events.push(AgentEvent::Usage { spent: vec![], context_window: None, context_used: Some(after) });
        }
        events
    }

    /// A command of Claude Code's own that ran, and what it printed unless it compacted.
    fn local_output(&mut self, object: &Value) -> Vec<AgentEvent> {
        let content = content_text(&object["message"]["content"]);
        let Some(output) = content.strip_prefix("<local-command-stdout>") else { return vec![] };
        self.local_command = true;
        let output = output.strip_suffix("</local-command-stdout>").unwrap_or(output).trim();
        let Some(id) = object["uuid"].as_str().filter(|_| !self.compacted && !output.is_empty()) else {
            return vec![];
        };
        vec![AgentEvent::Text { id: id.to_string(), text: output.to_string() }]
    }

    fn parse_system(&mut self, object: &Value) -> Vec<AgentEvent> {
        match object["subtype"].as_str() {
            Some("task_started") => self.task_started(object),
            Some("task_progress") => self.task_progress(object),
            Some("task_notification") => {
                let mut events = self.task_ended(object);
                events.extend(self.woken_by_task(object));
                events
            }
            // A new permission mode comes with no status, and ends no compaction.
            Some("status") if is_only_a_new_mode(object) => vec![],
            Some("status") => self.set_compacting(object["status"] == "compacting"),
            Some("compact_boundary") => self.compacted(&object["compact_metadata"]),
            Some("init") => {
                self.model = text(&object["model"]).or(self.model.take());
                let session_id = object["session_id"].as_str();
                let model = self.model.clone();
                let session = session_id.map(|id| AgentEvent::Session { id: id.to_string(), model });
                let woke = std::mem::take(&mut self.ended).then_some(AgentEvent::Woke);
                session.into_iter().chain(woke).collect()
            }
            Some("informational") if content_text(&object["content"]).starts_with("Goal cleared") => {
                vec![AgentEvent::Goal(GoalChange::Cleared)]
            }
            Some("background_tasks_changed") => vec![AgentEvent::Background(background(&object["tasks"]))],
            _ => vec![],
        }
    }

    fn block_id(&self, index: u64) -> String {
        format!("{}#{index}", self.message_id)
    }

    fn parse_stream_event(&mut self, event: &Value) -> Vec<AgentEvent> {
        let index = event["index"].as_u64().unwrap_or(0);
        match event["type"].as_str() {
            Some("message_start") => {
                self.message_id = event["message"]["id"].as_str().map(String::from).unwrap_or_else(random_id);
                self.cut_off_tools()
            }
            Some("content_block_start") => {
                let block = &event["content_block"];
                let block_type = block["type"].as_str().unwrap_or_default().to_string();
                self.open_block = Some((index, block_type.clone()));
                match block_type.as_str() {
                    "text" => vec![AgentEvent::TextStarted { id: self.block_id(index) }],
                    "thinking" | "redacted_thinking" => vec![AgentEvent::Thinking { active: true }],
                    "tool_use" => match (block["id"].as_str(), block["name"].as_str()) {
                        (Some(id), Some(name)) => {
                            self.unwritten_tools.push(id.to_string());
                            vec![AgentEvent::ToolStarted { id: id.to_string(), name: name.to_string() }]
                        }
                        _ => vec![],
                    },
                    _ => vec![],
                }
            }
            Some("content_block_delta") => {
                let delta = &event["delta"];
                match (delta["type"].as_str(), delta["text"].as_str()) {
                    (Some("text_delta"), Some(text)) => {
                        vec![AgentEvent::TextDelta { id: self.block_id(index), text: text.to_string() }]
                    }
                    _ => vec![],
                }
            }
            Some("content_block_stop") => {
                let was_thinking =
                    matches!(&self.open_block, Some((_, kind)) if kind == "thinking" || kind == "redacted_thinking");
                self.open_block = None;
                if was_thinking { vec![AgentEvent::Thinking { active: false }] } else { vec![] }
            }
            _ => vec![],
        }
    }

    fn parse_assistant(&mut self, message: &Value) -> Vec<AgentEvent> {
        let message_id = message["id"].as_str().unwrap_or_default();
        let blocks = message["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut events = Vec::new();
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    let Some(text) = block["text"].as_str() else { continue };
                    events.push(AgentEvent::Text { id: self.completed_block_id(message_id), text: text.to_string() });
                }
                Some("thinking") => {
                    let Some(text) = block["thinking"].as_str().filter(|text| !text.is_empty()) else { continue };
                    let id = self.completed_block_id(message_id);
                    events.push(AgentEvent::ThinkingText { id, text: text.to_string() });
                }
                Some("tool_use") => {
                    let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) else { continue };
                    self.unwritten_tools.retain(|unwritten| unwritten != id);
                    events.push(AgentEvent::ToolInput {
                        id: id.to_string(),
                        name: name.to_string(),
                        input: object_json(&block["input"]),
                    });
                }
                _ => {}
            }
        }
        events
    }

    /// Fails the tool calls the connection was lost in the middle of. Claude Code drops them and
    /// asks the model again, so they never run.
    fn cut_off_tools(&mut self) -> Vec<AgentEvent> {
        let output = "The connection to the model was lost while the agent wrote this call, so it never ran.";
        let cut_off = std::mem::take(&mut self.unwritten_tools);
        cut_off
            .into_iter()
            .map(|id| AgentEvent::ToolResult { id, output: output.to_string(), is_error: true })
            .collect()
    }

    /// The id of the block that streamed this content, when partial messages are on.
    fn completed_block_id(&mut self, message_id: &str) -> String {
        if let (true, Some((index, _))) = (message_id == self.message_id, &self.open_block) {
            return self.block_id(*index);
        }
        self.anonymous_blocks += 1;
        format!("{message_id}#done{}", self.anonymous_blocks)
    }
}

/// A result that ends no turn of the model's.
fn ran_nothing(result: &Value) -> bool {
    result["num_turns"] == 0 && result["is_error"] == false
}

fn is_only_a_new_mode(status: &Value) -> bool {
    status["status"].is_null() && status["compact_result"].is_null() && status["permissionMode"].is_string()
}

/// Whether Claude Code says this itself, in place of its model.
fn says(object: &Value, start: &str) -> bool {
    object["message"]["model"] == SYNTHETIC && content_text(&object["message"]["content"]).starts_with(start)
}

/// The goal it says is set, which shows as the thread's goal and not as a reply.
fn goal_set(object: &Value) -> Option<AgentEvent> {
    const SET: &str = "Goal set: ";
    if !says(object, SET) {
        return None;
    }
    let said = content_text(&object["message"]["content"]);
    let goal = object["local_command_run"]["args"].as_str().unwrap_or(&said[SET.len()..]);
    Some(AgentEvent::Goal(GoalChange::Set { text: goal.trim().to_string() }))
}

/// What a check that found the goal not met says of why, after the goal itself.
fn unmet_goal(message: &Value) -> Option<AgentEvent> {
    let said = content_text(&message["content"]);
    let (_, reason) = said.split_once("]: ")?;
    Some(AgentEvent::Goal(GoalChange::Unmet { reason: reason.trim().to_string() }))
}

fn parse_user(message: &Value) -> Vec<AgentEvent> {
    let blocks = message["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    blocks
        .iter()
        .filter(|block| block["type"] == "tool_result")
        .flat_map(|block| {
            let Some(id) = block["tool_use_id"].as_str() else { return vec![] };
            let output = content_text(&block["content"]);
            let is_error = block["is_error"].as_bool().unwrap_or(false);
            let mut events = vec![AgentEvent::ToolResult { id: id.to_string(), output, is_error }];
            let images = content_images(&block["content"]);
            if !images.is_empty() {
                events.push(AgentEvent::ToolImages { id: id.to_string(), images });
            }
            events
        })
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(String::from)
}

/// What a message about an agent says of how much it has used.
fn subagent(status: ToolStatus, object: &Value) -> Subagent {
    let usage = &object["usage"];
    Subagent {
        kind: None,
        status,
        progress: None,
        result: None,
        tokens: usage["total_tokens"].as_u64(),
        tool_uses: usage["tool_uses"].as_u64(),
        duration_ms: usage["duration_ms"].as_u64(),
        cost_usd: None,
        workflow: None,
        runs_on: None,
        waits: None,
        stopped: false,
        limited: false,
    }
}

/// A workflow as its progress lists it, whole each time: its phases, then its agents.
fn workflow(title: &Value, progress: &[Value]) -> Workflow {
    let listed = |kind: &'static str| progress.iter().filter(move |entry| entry["type"] == kind);
    let phases = listed("workflow_phase").filter_map(|phase| text(&phase["title"])).collect();
    let agents = listed("workflow_agent").map(workflow_agent).collect();
    Workflow { title: text(title).unwrap_or_default(), phases, agents }
}

fn exhausted_usage(error: &str) -> bool {
    let gateway = error.starts_with("API Error: Request rejected (429)")
        && (error.ends_with("account of your gateway is at its limit.") || error.ends_with(" is at its limit."));
    gateway || error.starts_with("You've hit your limit") || error.starts_with("You've hit your usage limit")
}

fn workflow_agent(agent: &Value) -> WorkflowAgent {
    let status = match agent["state"].as_str() {
        Some("done") => ToolStatus::Succeeded,
        Some("error") => ToolStatus::Failed,
        _ => ToolStatus::Running,
    };
    WorkflowAgent {
        label: text(&agent["label"]).unwrap_or_default(),
        phase: text(&agent["phaseTitle"]),
        status,
        model: text(&agent["model"]),
        prompt: text(&agent["promptPreview"]),
        result: text(&agent["error"]).or_else(|| text(&agent["resultPreview"])),
        started_at: agent["startedAt"].as_f64().map(|millis| millis / 1000.0),
        tokens: agent["tokens"].as_u64(),
        tool_uses: agent["toolCalls"].as_u64(),
        duration_ms: agent["durationMs"].as_u64(),
    }
}

fn background(tasks: &Value) -> Background {
    let tasks = tasks.as_array().map(Vec::as_slice).unwrap_or_default();
    let kinds = tasks.iter().map(|task| task["task_type"].as_str().unwrap_or_default());
    let working: Vec<&str> = kinds.filter(|kind| !IDLE_TASKS.contains(kind)).collect();
    let watches = working.iter().filter(|kind| WATCH_TASKS.contains(kind)).count();
    Background { watches, agents: working.len() - watches }
}

fn parse_control_request(object: &Value) -> Vec<AgentEvent> {
    let request = &object["request"];
    if request["subtype"] != "can_use_tool" {
        return vec![];
    }
    let (Some(id), Some(tool_name)) = (object["request_id"].as_str(), request["tool_name"].as_str()) else {
        return vec![];
    };
    let approval =
        Approval { id: id.to_string(), tool_name: tool_name.to_string(), input: object_json(&request["input"]) };
    vec![AgentEvent::Approval(approval)]
}

/// The result Claude Code ends with when it was told to resume a session that isn't there.
fn missing_session(result: &Value) -> bool {
    let errors = result["errors"].as_array().map(Vec::as_slice).unwrap_or_default();
    let said = errors.iter().chain([&result["result"]]).filter_map(Value::as_str);
    result["is_error"] == true
        && said.into_iter().any(|text| text.contains(NO_CONVERSATION) || text.contains(NO_MESSAGE))
}

/// A result's `modelUsage`: what its process's session has spent on each model.
pub fn model_usage(models: &Value) -> Vec<ModelUsage> {
    let spent = |(model, usage): (&String, &Value)| ModelUsage {
        model: model.clone(),
        tokens: Tokens {
            input: usage["inputTokens"].as_u64().unwrap_or_default(),
            cache_read: usage["cacheReadInputTokens"].as_u64().unwrap_or_default(),
            cache_write: usage["cacheCreationInputTokens"].as_u64().unwrap_or_default(),
            output: usage["outputTokens"].as_u64().unwrap_or_default(),
        },
        cost_usd: usage["costUSD"].as_f64(),
    };
    models.as_object().into_iter().flatten().map(spent).collect()
}

/// What `total` added to the last total of its model. A smaller total counts a session that began
/// again.
fn added(total: &ModelUsage, last: &[ModelUsage]) -> ModelUsage {
    let last = last.iter().find(|last| last.model == total.model);
    let Some(last) = last.filter(|last| grew_from(&total.tokens, &last.tokens)) else { return total.clone() };
    let tokens = Tokens {
        input: total.tokens.input - last.tokens.input,
        cache_read: total.tokens.cache_read - last.tokens.cache_read,
        cache_write: total.tokens.cache_write - last.tokens.cache_write,
        output: total.tokens.output - last.tokens.output,
    };
    let cost_usd = total.cost_usd.map(|cost| (cost - last.cost_usd.unwrap_or_default()).max(0.0));
    ModelUsage { model: total.model.clone(), tokens, cost_usd }
}

fn grew_from(total: &Tokens, last: &Tokens) -> bool {
    total.input >= last.input
        && total.cache_read >= last.cache_read
        && total.cache_write >= last.cache_write
        && total.output >= last.output
}

/// An agent the session started, by its id, and the tool call that started it.
pub struct StartedAgent {
    pub id: String,
    pub tool_id: String,
}

/// The agents the session's calls started, which a later process brings back on those calls when
/// it sends one of them a message. Claude Code says each one's id in its call's reply.
pub fn started_agents(calls: &[Item]) -> Vec<StartedAgent> {
    let started = |item: &Item| {
        let ItemKind::Tool { call } = &item.kind else { return None };
        let (_, after) = call.output.as_deref()?.rsplit_once(AGENT_ID)?;
        let id = after.split_whitespace().next()?.to_string();
        Some(StartedAgent { id, tool_id: call.id.clone() })
    };
    calls.iter().filter_map(started).collect()
}

/// What the session had spent when its last process ended, which a process that resumes or forks
/// it counts on from. Claude Code keeps it in the session's file as its last `cost-state`.
pub fn spent_before(sessions_folder: &Path, cwd: &str, session_id: &str) -> Vec<ModelUsage> {
    let Some(path) = session_file(sessions_folder, cwd, session_id) else { return vec![] };
    let Ok(mut file) = File::open(path) else { return vec![] };
    let Ok(Some(line)) = last_line_with(&mut file, COST_STATE, 1 << 20) else { return vec![] };
    let Ok(state) = serde_json::from_slice::<Value>(&line) else { return vec![] };
    model_usage(&state["modelUsage"])
}

/// The goal the session has, or how its last one ended, as its last `goal_status` says. `None` once it was
/// cleared.
pub fn session_goal(sessions_folder: &Path, cwd: &str, session_id: &str) -> Option<Goal> {
    let mut file = File::open(session_file(sessions_folder, cwd, session_id)?).ok()?;
    let line = last_line_with(&mut file, GOAL_STATUS, 1 << 20).ok()??;
    goal_of(&serde_json::from_slice::<Value>(&line).ok()?["attachment"])
}

/// A `sentinel` is the user setting the goal, or clearing it; the others are what a check found.
fn goal_of(status: &Value) -> Option<Goal> {
    let (met, by_user) = (status["met"] == true, status["sentinel"] == true);
    if met && by_user {
        return None;
    }
    let state = match (status["failed"] == true, met) {
        (true, _) => GoalState::Failed,
        (false, true) => GoalState::Met,
        (false, false) => GoalState::Active,
    };
    Some(Goal { text: text(&status["condition"])?.trim().to_string(), state, reason: text(&status["reason"]) })
}

/// The session's file, looked for in the folder Claude Code keeps `cwd`'s sessions in before every
/// other: a session can have moved, and a long folder's name is shortened.
fn session_file(sessions_folder: &Path, cwd: &str, session_id: &str) -> Option<PathBuf> {
    let projects = sessions_folder.join("projects");
    let file_name = format!("{session_id}.jsonl");
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let usual = projects.join(folder).join(&file_name);
    if usual.is_file() {
        return Some(usual);
    }
    let listed = std::fs::read_dir(projects).ok()?;
    listed.flatten().map(|project| project.path().join(&file_name)).find(|path| path.is_file())
}

const COST_STATE: &[u8] = br#""type":"cost-state""#;
const GOAL_STATUS: &[u8] = br#""type":"goal_status""#;

/// The last line of `file` with `marker` in it, read from the end a `chunk` at a time.
fn last_line_with(file: &mut File, marker: &[u8], chunk: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut end = file.metadata()?.len();
    // The start of a line read already, which began before it.
    let mut carried = Vec::new();
    while end > 0 {
        let start = end.saturating_sub(chunk);
        let mut block = vec![0; (end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut block)?;
        block.extend_from_slice(&carried);
        end = start;
        let whole_from = match start {
            0 => 0,
            _ => match block.iter().position(|byte| *byte == b'\n') {
                Some(index) => index + 1,
                None => {
                    carried = block;
                    continue;
                }
            },
        };
        let lines = &block[whole_from..];
        if let Some(at) = memchr::memmem::rfind(lines, marker) {
            let from = memchr::memrchr(b'\n', &lines[..at]).map_or(0, |index| index + 1);
            let to = memchr::memchr(b'\n', &lines[at..]).map_or(lines.len(), |index| at + index);
            return Ok(Some(lines[from..to].to_vec()));
        }
        block.truncate(whole_from);
        carried = block;
    }
    Ok(None)
}

fn parse_result(object: &Value, api_error: Option<String>) -> AgentEvent {
    let is_error = object["is_error"].as_bool().unwrap_or(object["subtype"] != "success");
    let result_text = object["result"].as_str().filter(|text| is_error && !text.is_empty()).map(String::from);
    let summary = TurnSummary {
        duration_ms: object["duration_ms"].as_u64(),
        is_error: is_error || api_error.is_some(),
        ..TurnSummary::default()
    };
    let reason = object["terminal_reason"].as_str().unwrap_or_default();
    AgentEvent::Completed {
        summary,
        result_text: result_text.or(api_error),
        preempted: matches!(reason, "aborted_streaming" | "aborted_tools"),
    }
}

/// The messages a turn that ended took. A turn cut short for a message goes on with it, which
/// says itself when it takes it.
fn consumed(object: &Value, result: &AgentEvent) -> Vec<AgentEvent> {
    if matches!(result, AgentEvent::Completed { preempted: true, .. }) {
        return vec![];
    }
    let ids = object["user_message_uuids"].as_array().map(Vec::as_slice).unwrap_or_default();
    ids.iter().filter_map(Value::as_str).map(|id| AgentEvent::Taken { id: id.to_string() }).collect()
}

fn content_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_string();
    }
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let parts: Vec<&str> = blocks
        .iter()
        .filter_map(|block| match block["type"].as_str() {
            Some("text") => block["text"].as_str(),
            _ => None,
        })
        .collect();
    parts.join("\n")
}

fn object_json(value: &Value) -> String {
    if value.is_object() { value.to_string() } else { "{}".to_string() }
}

/// Whether the answer is Claude Code's refusal of the MCP servers `mcp_lines` gave it.
fn mcp_refused(response: &Value) -> Vec<AgentEvent> {
    let ours = response["request_id"].as_str().is_some_and(|id| id.starts_with(MCP_SETUP));
    if !ours || response["subtype"] == "success" {
        return vec![];
    }
    vec![AgentEvent::McpRefused]
}

fn random_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::ToolImage;

    #[test]
    fn a_result_says_what_the_session_has_spent_on_each_model() {
        let result = r#"{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.5,"modelUsage":{
            "claude-haiku-4-5-20251001":{"inputTokens":28,"outputTokens":197,"cacheReadInputTokens":58455,
            "cacheCreationInputTokens":14737,"costUSD":0.0363325}}}"#;
        let events = Parser::default().parse(result);
        let [AgentEvent::Usage { spent, .. }, AgentEvent::Completed { summary, .. }] = &events[..] else {
            panic!("expected what it spent and then the turn's end, got {events:?}")
        };
        let tokens = Tokens { input: 28, cache_read: 58455, cache_write: 14737, output: 197 };
        let haiku = ModelUsage { model: "claude-haiku-4-5-20251001".to_string(), tokens, cost_usd: Some(0.0363325) };
        assert_eq!(spent, &vec![haiku]);
        assert_eq!(summary.cost_usd, None, "the session's cost isn't the turn's");
    }

    fn opus(input: u64, cache_read: u64, cost_usd: f64) -> ModelUsage {
        let tokens = Tokens { input, cache_read, cache_write: 0, output: 0 };
        ModelUsage { model: "claude-opus-5-5".to_string(), tokens, cost_usd: Some(cost_usd) }
    }

    fn result(spent: &ModelUsage) -> String {
        let usage = json!({"inputTokens": spent.tokens.input, "cacheReadInputTokens": spent.tokens.cache_read,
            "costUSD": spent.cost_usd});
        json!({"type": "result", "subtype": "success", "is_error": false, "modelUsage": {&spent.model: usage}})
            .to_string()
    }

    fn spent(events: &[AgentEvent]) -> Vec<ModelUsage> {
        let Some(AgentEvent::Usage { spent, .. }) = events.first() else { panic!("no usage in {events:?}") };
        spent.clone()
    }

    #[test]
    fn a_process_counts_only_what_its_turns_added_to_the_session_it_resumed() {
        let mut parser = Parser::resuming(vec![opus(100, 900_000, 2786.5)], vec![]);

        let first = spent(&parser.parse(&result(&opus(104, 1_815_000, 2787.0))));
        assert_eq!(first, vec![opus(4, 915_000, 0.5)]);
        let second = spent(&parser.parse(&result(&opus(106, 2_731_000, 2787.25))));
        assert_eq!(second, vec![opus(2, 916_000, 0.25)]);
    }

    #[test]
    fn a_session_that_counts_from_nothing_spent_all_it_says() {
        let mut parser = Parser::resuming(vec![opus(100, 900_000, 2786.5)], vec![]);
        assert_eq!(spent(&parser.parse(&result(&opus(4, 915_000, 0.5)))), vec![opus(4, 915_000, 0.5)]);
    }

    #[test]
    fn a_session_had_spent_what_its_last_cost_state_says() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("projects").join("-srv-api");
        std::fs::create_dir_all(&project).unwrap();
        let cost_state = |cache_read: u64| {
            json!({"type": "cost-state", "sessionId": "s1", "modelUsage": {"claude-opus-5-5":
                {"inputTokens": 100, "cacheReadInputTokens": cache_read, "costUSD": 2786.5}}})
        };
        let assistant =
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "x".repeat(300)}]}});
        let lines = [cost_state(1), assistant.clone(), cost_state(900_000), assistant.clone(), assistant];
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(project.join("s1.jsonl"), &text).unwrap();

        assert_eq!(spent_before(folder.path(), "/srv/api", "s1"), vec![opus(100, 900_000, 2786.5)]);
        assert_eq!(spent_before(folder.path(), "/srv/moved", "s1"), vec![opus(100, 900_000, 2786.5)]);
        assert_eq!(spent_before(folder.path(), "/srv/api", "s2"), vec![]);
        let mut file = File::open(project.join("s1.jsonl")).unwrap();
        for chunk in [7, 64, 1 << 20] {
            let line = last_line_with(&mut file, COST_STATE, chunk).unwrap().unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&line).unwrap(), cost_state(900_000), "{chunk}");
        }
    }

    #[test]
    fn the_images_a_tool_result_shows_come_after_its_text() {
        use base64::Engine;
        let png = b"\x89PNG\r\n\x1a\nimage".to_vec();
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let line = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1",
            "content": [{"type": "text", "text": "Read it"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}}]}]}});

        let events = Parser::default().parse(&line.to_string());

        let result = AgentEvent::ToolResult { id: "toolu_1".into(), output: "Read it".into(), is_error: false };
        let images = AgentEvent::ToolImages { id: "toolu_1".into(), images: vec![ToolImage::Data(png)] };
        assert_eq!(events, vec![result, images]);
    }

    #[test]
    fn a_result_says_whether_the_turn_ran_in_fast_mode() {
        let result = |state: &str| {
            format!(r#"{{"type":"result","subtype":"success","is_error":false,"fast_mode_state":"{state}"}}"#)
        };
        let fast = |events: Vec<AgentEvent>| {
            events.iter().find_map(|event| match event {
                AgentEvent::Fast(fast) => Some(*fast),
                _ => None,
            })
        };
        assert_eq!(fast(Parser::default().parse(&result("on"))), Some(true));
        assert_eq!(fast(Parser::default().parse(&result("cooldown"))), Some(false));
        let without = r#"{"type":"result","subtype":"success","is_error":false}"#;
        assert_eq!(fast(Parser::default().parse(without)), None);
    }

    #[test]
    fn a_watch_that_outlives_the_turn_is_reported_and_wakes_the_agent() {
        let mut parser = Parser::default();
        let tasks = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[
            {"task_id":"a","task_type":"local_bash","description":"deploy status"},
            {"task_id":"b","task_type":"local_agent","description":"review"},
            {"task_id":"c","task_type":"plan"}]}"#;
        let init = r#"{"type":"system","subtype":"init","session_id":"s1"}"#;
        let session = AgentEvent::Session { id: "s1".to_string(), model: None };

        assert_eq!(parser.parse(init), vec![session.clone()]);
        assert_eq!(parser.parse(tasks), vec![AgentEvent::Background(Background { watches: 1, agents: 1 })]);
        let ended = parser.parse(r#"{"type":"result","subtype":"success","is_error":false}"#);
        assert!(matches!(ended[..], [AgentEvent::Completed { .. }]));
        assert_eq!(parser.parse(init), vec![session.clone(), AgentEvent::Woke]);
        assert_eq!(parser.parse(init), vec![session]);
    }

    #[test]
    fn a_watch_that_ends_after_the_turn_wakes_the_agent_before_it_leaves_the_background() {
        let mut parser = Parser::default();
        let result = r#"{"type":"result","subtype":"success","is_error":false}"#;
        let notification = |status: &str, owner: bool| {
            format!(
                r#"{{"type":"system","subtype":"task_notification","task_id":"b1","status":"{status}","owned_by_subagent":{owner}}}"#
            )
        };
        let init = r#"{"type":"system","subtype":"init","session_id":"s1"}"#;
        let session = AgentEvent::Session { id: "s1".to_string(), model: None };

        assert_eq!(parser.parse(&notification("completed", false)), vec![], "a task that ends in the turn");
        parser.parse(result);
        assert_eq!(parser.parse(&notification("completed", true)), vec![], "a task of an agent it started");
        assert_eq!(parser.parse(&notification("stopped", false)), vec![], "a task the user stopped");
        assert_eq!(parser.parse(&notification("completed", false)), vec![AgentEvent::Woke]);
        assert_eq!(parser.parse(init), vec![session]);

        parser.parse(result);
        assert_eq!(parser.parse(&notification("failed", false)), vec![AgentEvent::Woke]);

        parser.parse(r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429}"#);
        assert_eq!(parser.parse(&notification("failed", false)), vec![], "a task the usage limit stopped");
        assert_eq!(
            parser.parse(init),
            vec![AgentEvent::Session { id: "s1".to_string(), model: None }, AgentEvent::Woke]
        );
    }

    #[test]
    fn an_agent_an_earlier_process_started_goes_on_under_its_call_when_a_message_starts_it_again() {
        let call = |id: &str, name: &str, output: &str| Item {
            id: id.into(),
            seq: 1,
            rev: 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind: ItemKind::Tool {
                call: motile_protocol::wire::ToolCall {
                    id: id.into(),
                    name: name.into(),
                    input: "{}".into(),
                    output: Some(output.into()),
                    status: ToolStatus::Succeeded,
                    agent: None,
                    decided_by: motile_protocol::wire::Actor::Unknown,
                    cut: false,
                    exit_code: None,
                },
            },
        };
        let calls = [
            call(
                "toolu_bg",
                "Agent",
                "Async agent launched successfully.\nagentId: ae08b1 (internal ID - do not mention to user.)",
            ),
            call(
                "toolu_fg",
                "Agent",
                "Two files.\nagentId: a37d02 (use SendMessage with to: 'a37d02' to continue this agent)",
            ),
            call("toolu_ls", "Bash", "a.txt"),
        ];
        let mut parser = Parser::resuming(vec![], started_agents(&calls));
        let again = r#"{"type":"system","subtype":"task_started","task_id":"ae08b1","tool_use_id":"toolu_send",
            "description":"Record the videos","task_type":"local_agent"}"#;
        let ended = r#"{"type":"system","subtype":"task_notification","task_id":"ae08b1","status":"completed",
            "summary":"Recorded"}"#;

        let tool_ids = |events: Vec<AgentEvent>| {
            let ids = events.into_iter().filter_map(|event| match event {
                AgentEvent::Task { tool_id, .. } => Some(tool_id),
                _ => None,
            });
            ids.collect::<Vec<_>>()
        };
        assert_eq!(tool_ids(parser.parse(again)), ["toolu_bg"]);
        assert_eq!(tool_ids(parser.parse(ended)), ["toolu_bg"]);
        let progress = r#"{"type":"system","subtype":"task_progress","task_id":"a37d02","description":"Reading"}"#;
        assert_eq!(tool_ids(parser.parse(progress)), Vec::<String>::new(), "it doesn't work until started again");
    }

    #[test]
    fn an_agent_it_starts_reports_how_far_it_is_and_what_it_does() {
        let mut parser = Parser::default();
        let started = r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_1",
            "description":"Count the files","subagent_type":"Explore","task_type":"local_agent"}"#;
        let shell = r#"{"type":"system","subtype":"task_started","task_id":"b1","tool_use_id":"toolu_2",
            "task_type":"local_bash"}"#;
        let read = r#"{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"id":"m1","content":[
            {"type":"tool_use","id":"toolu_3","name":"Read","input":{"file_path":"a.txt"}}]}}"#;
        let progress = r#"{"type":"system","subtype":"task_progress","task_id":"a1","description":"Reading a.txt",
            "usage":{"total_tokens":20840,"tool_uses":3,"duration_ms":29021}}"#;
        let ended = r#"{"type":"system","subtype":"task_notification","task_id":"a1","status":"completed",
            "summary":"Three files","usage":{"total_tokens":21059,"tool_uses":3,"duration_ms":30714}}"#;
        let agent = |status| Subagent {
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
        };
        let task = |agent| vec![AgentEvent::Task { tool_id: "toolu_1".to_string(), agent }];

        let explore = Subagent { kind: Some("Explore".into()), ..agent(ToolStatus::Running) };
        assert_eq!(parser.parse(started), task(explore));
        assert_eq!(parser.parse(shell), vec![]);
        let input = AgentEvent::ToolInput {
            id: "toolu_3".into(),
            name: "Read".into(),
            input: r#"{"file_path":"a.txt"}"#.into(),
        };
        let sub = AgentEvent::Sub { parent: "toolu_1".into(), event: Box::new(input) };
        assert_eq!(parser.parse(read), vec![sub]);
        let reading = Subagent {
            progress: Some("Reading a.txt".into()),
            tokens: Some(20840),
            tool_uses: Some(3),
            duration_ms: Some(29021),
            ..agent(ToolStatus::Running)
        };
        assert_eq!(parser.parse(progress), task(reading));
        let done = Subagent {
            result: Some("Three files".into()),
            tokens: Some(21059),
            tool_uses: Some(3),
            duration_ms: Some(30714),
            ..agent(ToolStatus::Succeeded)
        };
        assert_eq!(parser.parse(ended), task(done));
        assert_eq!(parser.parse(progress), vec![]);

        parser.parse(started);
        let stopped = r#"{"type":"system","subtype":"task_notification","task_id":"a1","status":"stopped"}"#;
        let ended_by_its_agent = Subagent { stopped: true, ..agent(ToolStatus::Failed) };
        assert_eq!(parser.parse(stopped), task(ended_by_its_agent));
        parser.parse(started);
        let failed = r#"{"type":"system","subtype":"task_notification","task_id":"a1","status":"failed"}"#;
        let crashed = agent(ToolStatus::Failed);
        assert_eq!(parser.parse(failed), task(crashed));
    }

    #[test]
    fn only_a_workflow_whose_own_agent_exhausts_its_usage_is_stopped_once() {
        let mut parser = Parser::default();
        for id in ["w1", "w2"] {
            parser.parse(
                &json!({"type":"system", "subtype":"task_started", "task_id":id,
                "tool_use_id":id, "task_type":"local_workflow"})
                .to_string(),
            );
        }
        let result = parser.parse(r#"{"type":"result","is_error":true,"api_error_status":429}"#);
        assert!(result.iter().any(|event| matches!(event, AgentEvent::Limited { .. })));
        assert!(!result.iter().any(|event| matches!(event, AgentEvent::Write(_))), "the parent's limit stops no child");
        let progress = |id: &str, state: &str, error: &str| {
            json!({
                "type":"system", "subtype":"task_progress", "task_id":id,
                "workflow_progress":[{"type":"workflow_agent", "label":"review", "state":state, "error":error}]
            })
            .to_string()
        };
        let transient = parser.parse(&progress("w1", "error", "API Error: Request rejected (429) · Try again later."));
        assert!(!transient.iter().any(|event| matches!(event, AgentEvent::Write(_))));
        let error = "API Error: Request rejected (429) · Every Claude account of your gateway is at its limit.";
        let exhausted = progress("w1", "error", error);
        let events = parser.parse(&exhausted);
        let [AgentEvent::Task { agent, .. }, AgentEvent::Write(line)] = &events[..] else { panic!("{events:?}") };
        assert!(agent.limited);
        let request: Value = serde_json::from_str(line).unwrap();
        assert_eq!(request["request"], json!({"subtype":"stop_task", "task_id":"w1"}));
        assert!(!parser.parse(&exhausted).iter().any(|event| matches!(event, AgentEvent::Write(_))));
        let healthy = parser.parse(&progress("w2", "start", ""));
        assert!(
            matches!(&healthy[..], [AgentEvent::Task { agent, .. }] if !agent.limited && agent.status == ToolStatus::Running)
        );
        let ended =
            parser.parse(r#"{"type":"system","subtype":"task_notification","task_id":"w1","status":"stopped"}"#);
        assert!(matches!(&ended[..], [AgentEvent::Task { agent, .. }]
            if agent.limited && agent.status == ToolStatus::Failed && agent.result.as_deref() == Some(error)));
        assert!(parser.parse(&exhausted).is_empty());
    }

    #[test]
    fn a_workflow_it_starts_reports_its_phases_and_each_of_its_agents() {
        let mut parser = Parser::default();
        let started = r#"{"type":"system","subtype":"task_started","task_id":"w1","tool_use_id":"toolu_1",
            "description":"Say colours","task_type":"local_workflow","workflow_name":"colours"}"#;
        let progress = r#"{"type":"system","subtype":"task_progress","task_id":"w1","description":"Ask: red",
            "summary":"Say colours","usage":{"total_tokens":900,"tool_uses":0,"duration_ms":1600},"workflow_progress":[
            {"type":"workflow_phase","index":1,"title":"Ask"},{"type":"workflow_phase","index":2,"title":"Join"},
            {"type":"workflow_agent","index":1,"label":"red","phaseTitle":"Ask","model":"claude-haiku-5-5",
             "state":"done","startedAt":1792074641616,"promptPreview":"Say red","resultPreview":"red",
             "tokens":900,"toolCalls":0,"durationMs":1608},
            {"type":"workflow_agent","index":2,"label":"blue","phaseTitle":"Ask","state":"error",
             "error":"blocked","promptPreview":"Say blue"},
            {"type":"workflow_agent","index":3,"label":"join","phaseTitle":"Join","state":"start"}]}"#;
        let agent = |label: &str, status, phase: &str| WorkflowAgent {
            label: label.into(),
            phase: Some(phase.into()),
            status,
            model: None,
            prompt: None,
            result: None,
            started_at: None,
            tokens: None,
            tool_uses: None,
            duration_ms: None,
        };
        let red = WorkflowAgent {
            model: Some("claude-haiku-5-5".into()),
            prompt: Some("Say red".into()),
            result: Some("red".into()),
            started_at: Some(1792074641.616),
            tokens: Some(900),
            tool_uses: Some(0),
            duration_ms: Some(1608),
            ..agent("red", ToolStatus::Succeeded, "Ask")
        };
        let blue = WorkflowAgent {
            prompt: Some("Say blue".into()),
            result: Some("blocked".into()),
            ..agent("blue", ToolStatus::Failed, "Ask")
        };
        let workflow =
            |agents| Workflow { title: "Say colours".into(), phases: vec!["Ask".into(), "Join".into()], agents };

        let [AgentEvent::Task { agent: begun, .. }] = &parser.parse(started)[..] else { panic!() };
        let begun = begun.workflow.as_ref();
        assert_eq!(begun, Some(&Workflow { title: "Say colours".into(), ..Workflow::default() }));
        let [AgentEvent::Task { tool_id, agent: going }] = &parser.parse(progress)[..] else { panic!() };
        assert_eq!((tool_id.as_str(), going.tokens), ("toolu_1", Some(900)));
        let going = going.workflow.clone().unwrap();
        assert_eq!(going, workflow(vec![red, blue, agent("join", ToolStatus::Running, "Join")]));
    }

    #[test]
    fn a_compact_command_ends_its_turn_with_how_far_it_shrank_the_context() {
        let mut parser = Parser::default();
        let lines = [
            r#"{"type":"command_lifecycle","state":"started","command_uuid":"m2"}"#,
            r#"{"type":"system","subtype":"status","status":"compacting"}"#,
            r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":21438,"post_tokens":2856}}"#,
            r#"{"type":"user","uuid":"s1","isReplay":false,"message":{"role":"user","content":"This session is being continued"}}"#,
            r#"{"type":"user","uuid":"r1","isReplay":true,"message":{"role":"user","content":"<local-command-stdout>Compacted </local-command-stdout>"}}"#,
        ];
        let events: Vec<AgentEvent> = lines.iter().flat_map(|line| parser.parse(line)).collect();
        assert_eq!(
            events,
            [
                AgentEvent::Taken { id: "m2".into() },
                AgentEvent::Compacting { active: true },
                AgentEvent::Compacting { active: false },
                AgentEvent::Compacted { before: Some(21438), after: Some(2856) },
                AgentEvent::Usage { spent: vec![], context_window: None, context_used: Some(2856) },
                AgentEvent::Taken { id: "r1".into() },
            ]
        );
        let ended = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}"#;
        assert!(matches!(parser.parse(ended)[..], [AgentEvent::Completed { .. }]));
    }

    #[test]
    fn a_compaction_begins_once_and_ends_as_it_fails_or_its_turn_ends() {
        let mut parser = Parser::default();
        let mut compacts = |line: &str| {
            let events = parser.parse(line).into_iter();
            let said = events.filter_map(|event| match event {
                AgentEvent::Compacting { active } => Some(active),
                _ => None,
            });
            said.collect::<Vec<_>>()
        };
        let begins = r#"{"type":"system","subtype":"status","status":"compacting"}"#;
        let new_mode = r#"{"type":"system","subtype":"status","status":null,"permissionMode":"plan"}"#;
        let fails = r#"{"type":"system","subtype":"status","status":null,"compact_result":"failed","compact_error":"API Error: 502"}"#;
        let cut_off = r#"{"type":"result","subtype":"error_during_execution","is_error":false,"num_turns":1,"terminal_reason":"aborted_streaming"}"#;

        assert_eq!(compacts(begins), [true]);
        assert_eq!(compacts(new_mode), [false; 0], "a new permission mode doesn't end it");
        assert_eq!(compacts(begins), [false; 0], "it still runs");
        assert_eq!(compacts(fails), [false]);
        assert_eq!(compacts(begins), [true], "it is tried again");
        compacts(cut_off);
        assert_eq!(compacts(begins), [true], "the one cut off with its turn isn't taken for the next");
    }

    #[test]
    fn what_a_command_of_claude_codes_own_prints_is_its_reply() {
        let mut parser = Parser::default();
        let printed = r#"{"type":"user","uuid":"r1","isReplay":true,"message":{"role":"user","content":"<local-command-stdout>Context: 12k of 200k</local-command-stdout>"}}"#;
        assert_eq!(
            parser.parse(printed),
            [
                AgentEvent::Taken { id: "r1".into() },
                AgentEvent::Text { id: "r1".into(), text: "Context: 12k of 200k".into() }
            ]
        );
        let ended = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}"#;
        assert!(matches!(parser.parse(ended)[..], [AgentEvent::Completed { .. }]));
        assert_eq!(parser.parse(ended), vec![], "the next empty result is a resumed session's again");
    }

    #[test]
    fn a_goal_is_told_as_the_thread_s_and_not_as_a_reply() {
        let mut parser = Parser::default();
        let says = |text: &str, run: Value| {
            let content = json!([{"type": "text", "text": text}]);
            let message = json!({"id": "g", "model": SYNTHETIC, "content": content});
            json!({"type": "assistant", "uuid": "u", "message": message, "local_command_run": run}).to_string()
        };
        let set = |text: &str| AgentEvent::Goal(GoalChange::Set { text: text.into() });
        let run = json!({"command": "goal", "args": "all green"});
        assert_eq!(parser.parse(&says("Goal set: all green", run)), [set("all green")]);
        assert_eq!(parser.parse(&says("Goal set: all green", Value::Null)), [set("all green")]);

        let unmet = json!({"type": "user", "isSynthetic": true, "goal_not_met": true, "message": {"content":
            [{"type": "text", "text": "Stop hook feedback:\n[all green]: two tests fail"}]}});
        let reason = "two tests fail".to_string();
        assert_eq!(parser.parse(&unmet.to_string()), [AgentEvent::Goal(GoalChange::Unmet { reason })]);

        let cleared = parser.parse(&says("Goal cleared: all green", Value::Null));
        assert!(cleared.contains(&AgentEvent::Goal(GoalChange::Cleared)));
        assert!(matches!(&cleared[0], AgentEvent::Text { text, .. } if text == "Goal cleared: all green"));
        let ended = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"local_command":"goal"}"#;
        assert!(parser.parse(ended).iter().any(|event| matches!(event, AgentEvent::Completed { .. })));
    }

    #[test]
    fn a_goal_the_server_clears_leaves_no_trace_and_the_prompt_after_it_does() {
        let line: Value = serde_json::from_str(&clear_goal_line()).unwrap();
        let id = line["uuid"].as_str().unwrap();
        assert!(uuid::Uuid::parse_str(id).is_ok());
        let step = |id: &str, state: &str| {
            json!({"type": "command_lifecycle", "command_uuid": id, "state": state}).to_string()
        };
        let mut parser = Parser::default();
        let content = json!([{"type": "text", "text": "Goal cleared: all green"}]);
        let lines = [
            step(id, "queued"),
            step(id, "started"),
            json!({"type": "assistant", "message": {"id": "g", "model": SYNTHETIC, "content": content}}).to_string(),
            json!({"type": "user", "uuid": id, "isReplay": true, "message": {"content": "x"}}).to_string(),
            json!({"type": "result", "is_error": false, "num_turns": 0, "local_command": "goal"}).to_string(),
            step(id, "completed"),
        ];
        assert_eq!(lines.iter().flat_map(|line| parser.parse(line)).collect::<Vec<_>>(), []);
        assert_eq!(parser.parse(&step("m1", "started")), [AgentEvent::Taken { id: "m1".into() }]);
    }

    #[test]
    fn a_session_s_file_says_whether_its_goal_was_met_or_cleared() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("projects/-srv");
        std::fs::create_dir_all(&project).unwrap();
        let mut lines = vec![json!({"type": "user"}).to_string()];
        let mut goal = |status: Value| {
            lines.push(json!({"attachment": status}).to_string());
            lines.push(json!({"type": "assistant"}).to_string());
            let text = lines.join("\n").replace(r#"{"condition"#, r#"{"type":"goal_status","condition"#);
            std::fs::write(project.join("s.jsonl"), text).unwrap();
            session_goal(folder.path(), "/srv", "s").map(|goal| (goal.state, goal.reason))
        };
        assert_eq!(goal(json!({"condition": "x", "met": false, "sentinel": true})), Some((GoalState::Active, None)));
        let reason = || Some("why".to_string());
        assert_eq!(goal(json!({"condition": "x", "met": false, "reason": "why"})), Some((GoalState::Active, reason())));
        assert_eq!(goal(json!({"condition": "x", "met": true, "reason": "why"})), Some((GoalState::Met, reason())));
        assert_eq!(
            goal(json!({"condition": "x", "met": false, "failed": true, "reason": "why"})),
            Some((GoalState::Failed, reason()))
        );
        assert_eq!(goal(json!({"condition": "x", "met": true, "sentinel": true})), None);
    }

    #[test]
    fn the_empty_turn_a_resumed_session_starts_with_is_left_out() {
        let mut parser = Parser::default();
        let empty = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}"#;
        let init = r#"{"type":"system","subtype":"init","session_id":"s1"}"#;

        assert_eq!(parser.parse(empty), vec![]);
        assert_eq!(parser.parse(init), vec![AgentEvent::Session { id: "s1".to_string(), model: None }]);
        let failed = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0}"#;
        assert!(matches!(parser.parse(failed)[..], [AgentEvent::Completed { .. }]));
    }

    #[test]
    fn a_tool_call_the_connection_was_lost_in_fails_with_why() {
        let mut parser = Parser::default();
        let start = |message: &str| {
            format!(r#"{{"type":"stream_event","event":{{"type":"message_start","message":{{"id":"{message}"}}}}}}"#)
        };
        let tool = |id: &str| {
            format!(
                r#"{{"type":"stream_event","event":{{"type":"content_block_start","index":0,
                "content_block":{{"type":"tool_use","id":"{id}","name":"mcp__motile__start_agent","input":{{}}}}}}}}"#
            )
        };
        let written = r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1",
            "name":"mcp__motile__start_agent","input":{"prompt":"Look over"}}]}}"#;
        let lost = r#"{"type":"assistant","error":"server_error","message":{"id":"e","model":"<synthetic>",
            "content":[{"type":"text","text":"API Error: Connection lost mid-response."}]}}"#;
        let cut_off = |events: Vec<AgentEvent>| -> Vec<String> {
            events
                .into_iter()
                .filter_map(|event| match event {
                    AgentEvent::ToolResult { id, is_error: true, .. } => Some(id),
                    _ => None,
                })
                .collect()
        };

        parser.parse(&start("m1"));
        parser.parse(&tool("t1"));
        parser.parse(written);
        parser.parse(&start("m2"));
        parser.parse(&tool("t2"));
        assert_eq!(cut_off(parser.parse(lost)), ["t2"]);
        assert!(cut_off(parser.parse(&start("m3"))).is_empty());

        parser.parse(&tool("t3"));
        assert_eq!(cut_off(parser.parse(&start("m4"))), ["t3"], "a message that starts after it was cut off");
    }

    #[test]
    fn a_failed_api_call_is_reported_once_as_the_turns_error() {
        let mut parser = Parser::default();
        let message = r#"{"type":"assistant","error":"billing_error","message":{"id":"m1","model":"<synthetic>",
            "content":[{"type":"text","text":"You're out of usage credits."}]}}"#;
        let failed = r#"{"type":"result","subtype":"success","is_error":true,"result":"You're out of usage credits."}"#;
        let ended = r#"{"type":"result","subtype":"success","is_error":false,"result":"Cut off"}"#;

        assert_eq!(parser.parse(message), vec![]);
        let [AgentEvent::Completed { summary, result_text, .. }] = &parser.parse(failed)[..] else { panic!() };
        assert!(summary.is_error);
        assert_eq!(result_text.as_deref(), Some("You're out of usage credits."));

        assert_eq!(parser.parse(message), vec![]);
        let [AgentEvent::Completed { summary, result_text, .. }] = &parser.parse(ended)[..] else { panic!() };
        assert!(summary.is_error);
        assert_eq!(result_text.as_deref(), Some("You're out of usage credits."));
    }

    #[test]
    fn a_turn_the_usage_limit_ends_says_when_the_limit_resets() {
        let mut parser = Parser::default();
        let refused = |window: &str, resets: u64| {
            format!(
                r#"{{"type":"rate_limit_event","rate_limit_info":{{"status":"rejected","rateLimitType":"{window}",
                "resetsAt":{resets},"overageStatus":"rejected"}}}}"#
            )
        };
        let message = r#"{"type":"assistant","error":"rate_limit","message":{"id":"m1","model":"<synthetic>",
            "content":[{"type":"text","text":"You've hit your limit"}]}}"#;
        let failed = r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit"}"#;

        assert_eq!(parser.parse(&refused("five_hour", 1_800_000_000)), vec![]);
        assert_eq!(parser.parse(&refused("seven_day", 1_800_003_600)), vec![]);
        assert_eq!(parser.parse(message), vec![]);
        let events = parser.parse(failed);
        let [AgentEvent::Limited { resets_at }, AgentEvent::Completed { summary, result_text, .. }] = &events[..]
        else {
            panic!("expected the limit and then the turn's end, got {events:?}")
        };
        assert_eq!(*resets_at, Some(1_800_003_600.0), "the agent works again once both limits reset");
        assert!(summary.is_error);
        assert_eq!(result_text.as_deref(), Some("You've hit your limit"));
    }

    #[test]
    fn a_turn_an_expired_sign_in_ends_says_the_account_is_signed_out() {
        let mut parser = Parser::default();
        let text = "Failed to authenticate: OAuth session expired and could not be refreshed";
        let message = format!(
            r#"{{"type":"assistant","error":"authentication_failed","message":{{"id":"m1","model":"<synthetic>",
            "content":[{{"type":"text","text":"{text}"}}]}}}}"#
        );
        let failed = format!(
            r#"{{"type":"result","subtype":"success","is_error":true,"result":"{text}","api_error_status":401}}"#
        );

        assert_eq!(parser.parse(&message), vec![]);
        let events = parser.parse(&failed);
        let [AgentEvent::SignedOut, AgentEvent::Completed { summary, result_text, .. }] = &events[..] else {
            panic!("expected the sign-out and then the turn's end, got {events:?}")
        };
        assert!(summary.is_error);
        assert_eq!(result_text.as_deref(), Some(text));
        let next = parser.parse(r#"{"type":"result","subtype":"success","is_error":true,"result":"Overloaded"}"#);
        assert!(matches!(next[..], [AgentEvent::Completed { .. }]), "the next turn's failure is its own");
    }

    #[test]
    fn a_limit_that_allows_overage_or_was_lifted_ends_no_turn() {
        let mut parser = Parser::default();
        let overage = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour",
            "resetsAt":1800000000,"overageStatus":"allowed"}}"#;
        let refused = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour",
            "resetsAt":1800000000}}"#;
        let allowed =
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour"}}"#;
        let failed =
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"model_error"}"#;
        let ended = r#"{"type":"result","subtype":"success","is_error":false}"#;

        parser.parse(overage);
        assert!(matches!(parser.parse(failed)[..], [AgentEvent::Completed { .. }]));
        parser.parse(refused);
        parser.parse(allowed);
        assert!(matches!(parser.parse(failed)[..], [AgentEvent::Completed { .. }]));
        parser.parse(refused);
        assert!(
            matches!(parser.parse(ended)[..], [AgentEvent::Completed { .. }]),
            "a turn that ended well wasn't limited"
        );
        let blocked = r#"{"type":"result","subtype":"success","is_error":true,"terminal_reason":"blocking_limit"}"#;
        assert!(matches!(
            parser.parse(blocked)[..],
            [AgentEvent::Limited { resets_at: Some(_) }, AgentEvent::Completed { .. }]
        ));
    }

    #[test]
    fn a_tool_call_that_needs_approval_is_asked_about_and_answered() {
        let mut parser = Parser::default();
        let asked = r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool",
            "tool_name":"Bash","input":{"command":"touch x"},"tool_use_id":"toolu_1"}}"#;
        let approval = Approval { id: "r1".into(), tool_name: "Bash".into(), input: r#"{"command":"touch x"}"#.into() };
        assert_eq!(parser.parse(asked), vec![AgentEvent::Approval(approval.clone())]);
        let withdrawn = r#"{"type":"control_cancel_request","request_id":"r1"}"#;
        assert_eq!(parser.parse(withdrawn), vec![AgentEvent::ApprovalWithdrawn { id: "r1".into() }]);

        let nothing = HashMap::new();
        let allowed: Value = serde_json::from_str(&answer(&approval, true, &nothing, Access::Full)).unwrap();
        assert_eq!(allowed["response"]["request_id"], "r1");
        assert_eq!(
            allowed["response"]["response"],
            json!({"behavior": "allow", "updatedInput": {"command": "touch x"}})
        );
        let refused: Value = serde_json::from_str(&answer(&approval, false, &nothing, Access::Full)).unwrap();
        assert_eq!(refused["response"]["response"]["behavior"], "deny");
    }

    #[test]
    fn questions_are_answered_and_an_approved_plan_is_carried_out_with_the_threads_access() {
        let questions =
            Approval { id: "r1".into(), tool_name: "AskUserQuestion".into(), input: r#"{"questions":[]}"#.into() };
        let answers = HashMap::from([("Which color?".to_string(), "Blue".to_string())]);
        let answered: Value = serde_json::from_str(&answer(&questions, true, &answers, Access::Full)).unwrap();
        let input = &answered["response"]["response"]["updatedInput"];
        assert_eq!(input, &json!({"questions": [], "answers": {"Which color?": "Blue"}}));

        let plan =
            Approval { id: "r2".into(), tool_name: "ExitPlanMode".into(), input: r#"{"plan":"1. Do it"}"#.into() };
        let approved: Value = serde_json::from_str(&answer(&plan, true, &HashMap::new(), Access::AcceptEdits)).unwrap();
        let permissions = &approved["response"]["response"]["updatedPermissions"];
        assert_eq!(permissions, &json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]));
    }

    #[test]
    fn a_message_cut_off_before_it_was_answered_is_still_taken() {
        let mut parser = Parser::default();
        let taken = |id: &str| AgentEvent::Taken { id: id.to_string() };
        let started = r#"{"type":"command_lifecycle","command_uuid":"m2","state":"started"}"#;
        assert_eq!(parser.parse(started), vec![taken("m2")]);
        let queued = r#"{"type":"command_lifecycle","command_uuid":"m3","state":"queued"}"#;
        assert_eq!(parser.parse(queued), vec![]);

        let cut = r#"{"type":"result","subtype":"error_during_execution","is_error":true,
            "terminal_reason":"aborted_streaming","user_message_uuids":["m2"]}"#;
        assert!(matches!(parser.parse(cut)[..], [AgentEvent::Completed { preempted: true, .. }]));
        let ended = r#"{"type":"result","subtype":"success","is_error":false,"terminal_reason":"completed",
            "user_message_uuids":["m2","m3"]}"#;
        let events = parser.parse(ended);
        assert_eq!(events[..2], [taken("m2"), taken("m3")]);
        assert!(matches!(events[2], AgentEvent::Completed { preempted: false, .. }));
    }

    #[test]
    fn a_session_says_its_model_and_how_much_of_its_context_it_takes() {
        let mut parser = Parser::default();
        let init = r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-opus-5-5"}"#;
        let session = AgentEvent::Session { id: "s1".to_string(), model: Some("claude-opus-5-5".to_string()) };
        assert_eq!(parser.parse(init), vec![session]);
        let answer = parser.parse(
            r#"{"type":"assistant","message":{"id":"m1","content":[],"usage":{"input_tokens":12,
            "cache_read_input_tokens":40000,"cache_creation_input_tokens":3000,"output_tokens":90}}}"#,
        );
        let grown = AgentEvent::Usage { spent: vec![], context_window: None, context_used: Some(43_102) };
        assert_eq!(answer, vec![grown]);
        let result = r#"{"type":"result","subtype":"success","is_error":false,"modelUsage":{
            "claude-haiku-4-5":{"inputTokens":1,"outputTokens":1,"contextWindow":100000},
            "claude-opus-5-5":{"inputTokens":12,"outputTokens":90,"contextWindow":1000000}}}"#;
        let events = parser.parse(result);
        let [AgentEvent::Usage { context_window, context_used, .. }, _] = &events[..] else { panic!("{events:?}") };
        assert_eq!((*context_window, *context_used), (Some(1_000_000), Some(43_102)));
    }

    #[test]
    fn a_session_that_isnt_there_is_said_so_and_ends_nothing() {
        let mut parser = Parser::default();
        let missing = r#"{"type":"result","subtype":"error_during_execution","is_error":true,
            "errors":["No conversation found with session ID: s0"]}"#;
        assert_eq!(parser.parse(missing), vec![AgentEvent::SessionMissing]);
    }

    #[test]
    fn the_thread_is_read_through_motiles_tool_with_a_token_from_the_environment() {
        let mcp_servers = vec![("linear".to_string(), "http://127.0.0.1:8/mcp/linear".to_string())];
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers,
            computer_use: None,
            bot: None,
        };
        let turn = Turn {
            agent: motile_protocol::wire::Agent::Claude,
            model: None,
            effort: None,
            access: Access::Supervised,
            session_id: None,
            fork: None,
            handoff: None,
            mcp: Some(&mcp),
            bot: None,
            gateway_token: None,
            config_folder: None,
            skills: &[],
            thread_id: "t1",
            attachments_folder: "/files",
            repeated: &[],
            uses_screen: false,
        };
        let arguments = arguments(&turn);
        let at = arguments.iter().position(|argument| argument == "--mcp-config").unwrap();
        let config: Value = serde_json::from_str(&arguments[at + 1]).unwrap();
        let server = &config["mcpServers"]["motile"];
        assert_eq!((&server["type"], &server["url"]), (&json!("http"), &json!("http://127.0.0.1:9/mcp")));
        assert_eq!(server["headers"]["Authorization"], "${MOTILE_MCP_AUTHORIZATION}");
        let linear = &config["mcpServers"]["linear"];
        assert_eq!(linear["url"], "http://127.0.0.1:8/mcp/linear");
        assert_eq!(linear["headers"]["Authorization"], "${MOTILE_MCP_AUTHORIZATION}");
        assert_eq!(arguments[at + 2], "--allowedTools");
        let allowed: Vec<&str> = arguments[at + 3].split(',').collect();
        assert_eq!(allowed[..2], ["mcp__motile__read_thread", "mcp__motile__list_accounts"]);
        assert!(allowed.contains(&"mcp__motile__start_agent"), "{allowed:?}");
        assert!(allowed.contains(&"mcp__linear"), "the gateway's MCP servers ask as their tools' permissions say");
        assert!(!arguments.iter().any(|argument| argument.contains("secret")));
    }

    #[test]
    fn the_long_arguments_go_through_files() {
        let folder = tempfile::tempdir().unwrap();
        let arguments =
            ["-p", "--mcp-config", "{\"mcpServers\":{}}", "--append-system-prompt", "Be brief.", "--model", "opus"]
                .map(String::from)
                .into();
        let moved = into_files(arguments, folder.path()).unwrap();
        let instructions = folder.path().join("instructions.md").to_string_lossy().into_owned();
        let config = folder.path().join("mcp.json").to_string_lossy().into_owned();
        assert_eq!(
            moved,
            ["-p", "--mcp-config", &config, "--append-system-prompt-file", &instructions, "--model", "opus"]
        );
        assert_eq!(std::fs::read_to_string(&instructions).unwrap(), "Be brief.");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "{\"mcpServers\":{}}");
    }

    #[test]
    fn the_computer_use_driver_is_started_with_its_looking_tools_allowed_and_its_own_tools_hidden() {
        let driver = DriverAccess {
            command: "/data/computer-use/cua-driver-0.55.0/cua-driver".into(),
            arguments: vec!["mcp".into(), "--embedded".into()],
            variables: vec![("CUA_DRIVER_RS_TELEMETRY_ENABLED".into(), "false".into())],
            screen: vec![("DISPLAY".into(), ":90".into())],
            own_display: Some(":90".into()),
            through: None,
            lent: false,
            answers_dialogs: false,
        };
        let mcp_servers = vec![(computer_use::SERVER_NAME.to_string(), "http://127.0.0.1:8/mcp/cua".to_string())];
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers,
            computer_use: Some(driver),
            bot: None,
        };
        let turn = Turn {
            agent: motile_protocol::wire::Agent::Claude,
            model: None,
            effort: None,
            access: Access::Supervised,
            session_id: None,
            fork: None,
            handoff: None,
            mcp: Some(&mcp),
            bot: None,
            gateway_token: None,
            config_folder: None,
            skills: &[],
            thread_id: "t1",
            attachments_folder: "/files",
            repeated: &[],
            uses_screen: false,
        };
        let arguments = arguments(&turn);
        let after = |flag: &str| &arguments[arguments.iter().position(|argument| argument == flag).unwrap() + 1];
        let config: Value = serde_json::from_str(after("--mcp-config")).unwrap();
        let server = &config["mcpServers"]["cua-driver"];
        assert_eq!(server["type"], "stdio", "the driver wins over a gateway server of its name");
        assert_eq!(server["command"], "/data/computer-use/cua-driver-0.55.0/cua-driver");
        assert_eq!(server["args"], json!(["mcp", "--embedded"]));
        assert_eq!(server["env"]["CUA_DRIVER_RS_TELEMETRY_ENABLED"], "false");
        let allowed: Vec<&str> = after("--allowedTools").split(',').collect();
        assert!(allowed.contains(&"mcp__cua-driver__get_window_state"), "{allowed:?}");
        assert!(!allowed.contains(&"mcp__cua-driver__click"), "acting asks as the access says");
        let hidden: Vec<&str> = after("--disallowedTools").split(',').collect();
        assert!(hidden.contains(&"mcp__cua-driver__set_config"), "{hidden:?}");
        assert!(super::super::instructions(&turn).contains("The cua-driver tools see and use the apps"));

        let through = DriverAccess {
            through: Some("http://127.0.0.1:9/bot/cua-driver".into()),
            lent: true,
            own_display: None,
            ..mcp.computer_use.clone().unwrap()
        };
        let bot = crate::mcp::McpAccess { computer_use: Some(through), ..mcp.clone() };
        let arguments = super::arguments(&Turn { mcp: Some(&bot), ..turn });
        let after = |flag: &str| &arguments[arguments.iter().position(|argument| argument == flag).unwrap() + 1];
        let config: Value = serde_json::from_str(after("--mcp-config")).unwrap();
        let server = &config["mcpServers"]["cua-driver"];
        assert_eq!(
            (&server["type"], &server["url"], &server["headers"]["Authorization"]),
            (&json!("http"), &json!("http://127.0.0.1:9/bot/cua-driver"), &json!("${MOTILE_MCP_AUTHORIZATION}")),
            "a bot's agent reaches the driver through the server"
        );
        assert!(after("--allowedTools").split(',').any(|tool| tool == "mcp__cua-driver__get_window_state"));
        assert!(super::super::instructions(&Turn { mcp: Some(&bot), ..turn }).contains("one bot at a time"));
    }

    #[test]
    fn the_instructions_point_to_the_guide_and_teach_programs_without_it() {
        let mcp = crate::mcp::McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers: vec![],
            computer_use: None,
            bot: None,
        };
        let turn = |mcp| Turn {
            agent: motile_protocol::wire::Agent::Claude,
            model: None,
            effort: None,
            access: Access::Supervised,
            session_id: None,
            fork: None,
            handoff: None,
            mcp,
            bot: None,
            gateway_token: None,
            config_folder: None,
            skills: &[],
            thread_id: "t1",
            attachments_folder: "/files",
            repeated: &[],
            uses_screen: false,
        };
        let pointed = super::super::instructions(&turn(Some(&mcp)));
        assert!(pointed.contains("read the motile tool openui_guide"));
        assert!(!pointed.contains("## Component Signatures"));
        let windows = if cfg!(windows) { super::super::ON_WINDOWS.len() } else { 0 };
        assert!(pointed.len() - windows < 5 * 1024 + 256, "{} bytes", pointed.len());

        let taught = super::super::instructions(&turn(None));
        assert!(!taught.contains("openui_guide") && !taught.contains("start_agent"));
        assert!(taught.contains("- run(command: string) → {exit_code?: number | null"));
        // Linux takes no single argument longer than 32 pages (MAX_ARG_STRLEN).
        assert!(taught.len() < 128 * 1024, "{} bytes", taught.len());
    }

    #[test]
    fn an_agent_whose_folder_is_elsewhere_is_told_where() {
        let turn = |config_folder| Turn {
            agent: motile_protocol::wire::Agent::Claude,
            model: None,
            effort: None,
            access: Access::Full,
            session_id: None,
            fork: None,
            handoff: None,
            mcp: None,
            gateway_token: None,
            config_folder,
            skills: &[],
            thread_id: "t1",
            attachments_folder: "/files",
            repeated: &[],
            uses_screen: false,
            bot: None,
        };
        let told = super::super::instructions(&turn(Some("/root/.motile/gateway/claude")));
        assert!(told.contains("folder is /root/.motile/gateway/claude (CLAUDE_CONFIG_DIR)"), "{told}");
        assert!(!super::super::instructions(&turn(None)).contains("CLAUDE_CONFIG_DIR"));
    }

    #[test]
    fn mcp_servers_are_ready_once_none_connects_and_the_connectors_are_listed() {
        let ready = |servers: Value, waited| mcp_ready(servers.as_array().unwrap(), waited);
        let early = Duration::from_millis(300);
        let motile = json!({"name": "motile", "status": "connected"});
        assert!(!ready(json!([motile, {"name": "claude.ai Compend", "status": "pending"}]), early));
        assert!(ready(json!([motile, {"name": "claude.ai Compend", "status": "connected"}]), early));
        assert!(!ready(json!([motile]), early));
        assert!(ready(json!([motile]), Duration::from_secs(3)));
        assert!(!ready(json!([]), early));
        assert!(ready(json!([]), Duration::from_secs(2)));
        assert!(!ready(json!([{"name": "slow", "status": "pending"}]), Duration::from_secs(4)));
        assert!(ready(json!([{"name": "broken", "status": "failed"}]), Duration::from_secs(2)));
    }

    #[test]
    fn only_motiles_own_server_alone_is_ready_early() {
        let url = "http://127.0.0.1:9/mcp";
        let motile = json!({"name": "motile", "status": "connected", "config": {"url": url}, "tools": [{"name": "read_thread"}]});
        let ready = |servers: Value| only_motile_is_ready(servers.as_array().unwrap(), url);
        assert!(ready(json!([motile])));
        assert!(!ready(json!([])));
        for status in ["connected", "pending", "failed", "needs-auth", "disabled", "something new"] {
            let other = json!({"name": "notes", "status": status, "tools": [{"name": "note"}]});
            assert!(!ready(json!([motile, other])), "{status}");
        }
        for (field, value) in [
            ("status", json!("pending")),
            ("status", json!("failed")),
            ("status", Value::Null),
            ("tools", json!([])),
            ("tools", Value::Null),
            ("name", json!("claude.ai Linear")),
            ("config", json!({"url": "http://127.0.0.1:9/elsewhere"})),
            ("config", Value::Null),
        ] {
            let mut odd = motile.clone();
            odd[field] = value;
            assert!(!ready(json!([odd])), "{odd}");
        }
    }

    #[test]
    fn only_a_gateway_accounts_process_with_no_other_server_can_start_early() {
        let access = |slugs: &[&str]| McpAccess {
            url: "http://127.0.0.1:9/mcp".into(),
            token: "secret".into(),
            mcp_servers: slugs.iter().map(|slug| (slug.to_string(), format!("http://127.0.0.1:9/{slug}"))).collect(),
            computer_use: None,
            bot: None,
        };
        let (alone, more) = (access(&[]), access(&["tracker"]));
        let url = |agent, gateway_token, mcp, session_id: Option<&str>| {
            only_motile(&Turn {
                agent,
                model: None,
                effort: None,
                access: Access::Full,
                session_id,
                fork: session_id.map(|_| &ForkAt::Latest),
                handoff: None,
                mcp,
                bot: None,
                gateway_token,
                config_folder: None,
                skills: &[],
                thread_id: "t1",
                attachments_folder: "/files",
                repeated: &[],
                uses_screen: false,
            })
        };
        assert_eq!(url(Agent::Claude, Some("token"), Some(&alone), None), Some(alone.url.clone()));
        assert_eq!(url(Agent::Claude, Some("token"), Some(&alone), Some("s1")), Some(alone.url.clone()));
        assert_eq!(url(Agent::Claude, Some("token"), Some(&more), None), None);
        assert_eq!(url(Agent::Claude, Some("token"), None, None), None);
        assert_eq!(url(Agent::Claude, None, Some(&alone), None), None);
        assert_eq!(url(Agent::Codex, Some("token"), Some(&alone), None), None);
    }

    #[test]
    fn only_an_answer_that_lists_mcp_servers_is_read_as_one() {
        let answer = |response: Value| {
            let response = json!({"subtype": "success", "request_id": "r1", "response": response});
            mcp_servers(&json!({"type": "control_response", "response": response}).to_string())
        };
        let motile = json!({"name": "motile", "status": "connected"});
        assert_eq!(answer(json!({"mcpServers": [motile]})), Some(vec![motile]));
        assert_eq!(answer(json!({"mcpServers": []})), Some(vec![]));
        assert_eq!(answer(json!({"mcpServers": {"motile": "connected"}})), None);
        assert_eq!(answer(json!({"servers": []})), None);
        assert_eq!(
            mcp_servers(r#"{"type":"control_response","response":{"subtype":"success","request_id":"r2"}}"#),
            None
        );
        assert_eq!(mcp_servers(r#"{"type":"system","subtype":"init"}"#), None);
        assert_eq!(mcp_servers("not JSON"), None);
    }
}
