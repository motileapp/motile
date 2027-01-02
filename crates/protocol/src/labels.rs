//! What the lines across a thread say: where it compacted, went on with another model, was forked or
//! had its server speak. The clients draw these words and the server finds them in a thread, though
//! no item has them written in it.

use serde_json::Value;

use crate::wire::{
    Agent, CONTINUE_PROMPT, HandoffEnd, Item, ItemKind, ServerReason, ToolCall, ToolStatus, is_pull_request_news,
};

/// Where a bot saved its memory as its context filled and went on in a new session.
pub const MEMORY_SAVED: &str = "Memory saved · New session";

/// The line the item shows, unless what it shows is written in it.
pub fn of(item: &Item) -> Option<String> {
    match &item.kind {
        ItemKind::Compaction { before, after } => Some(compaction(*before, *after)),
        ItemKind::Handoff { from, to, .. } => Some(format!("{}\n{}", handoff(from), handoff(to))),
        ItemKind::Forked { title, .. } => Some(forked(title)),
        ItemKind::MergedBack { title, told, .. } => Some(merged_back(title, *told)),
        ItemKind::MemorySaved => Some(MEMORY_SAVED.to_string()),
        ItemKind::User { text, by: crate::wire::Actor::Server { reason }, .. } => {
            Some(server_note(noted(text, *reason)).to_string())
        }
        ItemKind::Tool { call } => bot_event(call),
        _ => None,
    }
}

/// "1.2k", "21k", "3M".
pub fn count(n: u64) -> String {
    match n {
        n if n < 1000 => n.to_string(),
        n if n < 10_000 => format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k"),
        n if n < 1_000_000 => format!("{}k", (n as f64 / 1000.0).round()),
        n => format!("{:.1}M", n as f64 / 1_000_000.0).replace(".0M", "M"),
    }
}

pub fn compaction(before: Option<u64>, after: Option<u64>) -> String {
    match (before, after) {
        (Some(before), Some(after)) => format!("Context compacted · {} → {} tokens", count(before), count(after)),
        (Some(before), None) => format!("Context compacted · {} tokens before", count(before)),
        _ => "Context compacted".to_string(),
    }
}

pub fn forked(title: &str) -> String {
    format!("Forked from {title}")
}

pub fn merged_back(title: &str, told: bool) -> String {
    let waits = if told { "" } else { " · Goes with your next message" };
    format!("Merged back from {title}{waits}")
}

pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Antigravity => "Antigravity",
        Agent::OpenCode => "OpenCode",
    }
}

/// The model's short name, "Opus 5.5", or else its id, or else the agent's name.
pub fn handoff(end: &HandoffEnd) -> String {
    match (&end.name, &end.model) {
        (Some(name), _) => short_model_name(name).unwrap_or_else(|| name.clone()),
        (None, Some(model)) => model.clone(),
        (None, None) => agent_name(end.agent).to_string(),
    }
}

/// A model's name without its maker: "Opus 5.5" for "Claude Opus 5.5", "6.1-Sol" for "GPT-6.1-Sol",
/// "4 Neon" for "Gemini 4 Neon". Antigravity's "Orchestrator (Neon)" is "Orchestrator: Neon".
pub fn short_model_name(name: &str) -> Option<String> {
    if let Some(model) = name.strip_prefix("Orchestrator (").and_then(|rest| rest.strip_suffix(')')) {
        return Some(format!("Orchestrator: {model}"));
    }
    ["Claude ", "GPT-", "Gemini "].iter().find_map(|maker| name.strip_prefix(maker)).map(String::from)
}

/// Why the server sent the message, told from its text when it was kept before reasons were.
pub fn noted(text: &str, reason: ServerReason) -> ServerReason {
    match reason {
        ServerReason::Unknown if is_pull_request_news(text) => ServerReason::PullRequest,
        ServerReason::Unknown if text == CONTINUE_PROMPT => ServerReason::Moved,
        reason => reason,
    }
}

pub fn server_note(reason: ServerReason) -> &'static str {
    match reason {
        ServerReason::Restart => "Server restarted",
        ServerReason::Limit => "Usage limit reset",
        ServerReason::PullRequest => "Pull request changed",
        ServerReason::Dialog => "A dialog popped up",
        ServerReason::Moved => "Told to continue",
        ServerReason::SwitchedAccounts => "Switched accounts at the usage limit",
        ServerReason::Unknown => "Server note",
    }
}

/// What a bot's call that changed its routines or pages did, said as a line across its chat.
pub fn bot_event(call: &ToolCall) -> Option<String> {
    if call.status != ToolStatus::Succeeded {
        return None;
    }
    let tool = call.name.strip_prefix("mcp__motile__")?;
    let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
    let output: Value = call.output.as_deref().and_then(|output| serde_json::from_str(output).ok()).unwrap_or_default();
    let name = output["name"].as_str().or(input["name"].as_str()).map(str::trim).filter(|name| !name.is_empty());
    let (done, what) = match tool {
        "create_routine" => ("Created routine", name),
        "update_routine" if input["enabled"] == Value::Bool(false) => ("Switched off routine", name),
        "update_routine" if input["enabled"] == Value::Bool(true) => ("Switched on routine", name),
        "update_routine" => ("Changed routine", name),
        "delete_routine" => ("Deleted a routine", None),
        "delete_page" => ("Deleted page", input["slug"].as_str()),
        "update_bot" => ("Updated description", None),
        _ => return None,
    };
    Some(what.map_or(done.to_string(), |what| format!("{done} · {what}")))
}
