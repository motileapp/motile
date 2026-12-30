//! Asks an agent's CLI for a short piece of text as JSON: a thread's title, a commit message.
//! The model the user picked answers, or a mid-sized one, without tools and outside any checkout.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use motile_protocol::models::newest_of_family;
use motile_protocol::wire::{Agent, AgentAccount, ModelInfo, Tokens};
use serde_json::Value;
use tokio::process::Command;
use tokio::time::error::Elapsed;

use crate::agents::environment::Environment;
use crate::agents::{self, ModelUsage, antigravity, claude, opencode};

/// The agents that write, the one that does when none is picked first.
pub const WRITERS: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Antigravity];
const TIMEOUT: Duration = Duration::from_secs(180);
/// What Claude Code runs as its newest Sonnet, whichever that is.
const CLAUDE_SONNET: &str = "sonnet";
/// The effort Codex writes at unless one is picked.
const CODEX_EFFORT: &str = "low";
const QUICK_EFFORT: &str = "low";

/// Who writes: an agent's CLI under one of its accounts, with the model and effort the user
/// picked or automatic ones.
#[derive(Clone)]
pub struct Writer {
    pub agent: Agent,
    pub agent_account: String,
    pub model: Option<String>,
    /// `None` runs Claude Code's model at its own effort, Codex's at `CODEX_EFFORT`.
    pub effort: Option<String>,
    /// Whether the user picked no model, so that another may answer when this one can't.
    automatic: bool,
    /// The account's environment.
    environment: Environment,
    /// What its answers took, until whoever asked takes it to keep.
    spent: Arc<Mutex<Vec<ModelUsage>>>,
}

impl Writer {
    pub fn picked(
        account: &AgentAccount,
        model: Option<String>,
        effort: Option<String>,
        environment: Environment,
    ) -> Self {
        let agent_account = account.id.clone();
        Self {
            agent: account.agent,
            agent_account,
            model,
            effort,
            automatic: false,
            environment,
            spent: Arc::default(),
        }
    }

    /// Writes with what `automatic_model` finds among `models`.
    pub fn automatic(account: &AgentAccount, models: &[ModelInfo], environment: Environment) -> Self {
        let (model, effort) = automatic_model(models, account);
        Self { automatic: true, ..Self::picked(account, model, effort, environment) }
    }

    /// The same writer at its model's low effort, unless the user picked: for an answer that is waited for.
    pub fn quicker(mut self, models: &[ModelInfo]) -> Self {
        let runs = models.iter().find(|model| {
            model.agent == self.agent && model.account == self.agent_account && Some(&model.id) == self.model.as_ref()
        });
        if self.automatic && runs.is_some_and(|model| model.efforts.iter().any(|effort| effort == QUICK_EFFORT)) {
            self.effort = Some(QUICK_EFFORT.into());
        }
        self
    }

    /// The same writer on the model its agent runs when it is given none.
    fn on_agents_default(&self) -> Self {
        Self { model: None, effort: None, automatic: false, ..self.clone() }
    }

    pub fn take_spent(&self) -> Vec<ModelUsage> {
        std::mem::take(&mut self.spent.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    fn spend(&self, spent: impl IntoIterator<Item = ModelUsage>) {
        self.spent.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(spent);
    }
}

/// The writer's answer to the prompt, in the shape of the JSON schema. When an automatic model
/// can't answer, as one its account may no longer run, the agent's default does.
pub async fn ask(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let error = match ask_model(writer, prompt, schema).await {
        Err(error) if writer.automatic && writer.model.is_some() && !error.is::<Elapsed>() => error,
        answer => return answer,
    };
    tracing::warn!("{:?} couldn't write with {:?}, so its default model does: {error:#}", writer.agent, writer.model);
    ask_model(&writer.on_agents_default(), prompt, schema).await
}

async fn ask_model(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    match writer.agent {
        Agent::Claude => ask_claude(writer, prompt, schema).await,
        Agent::Codex => ask_codex(writer, prompt, schema).await,
        Agent::Antigravity => ask_antigravity(writer, prompt, schema).await,
        Agent::OpenCode => ask_opencode(writer, prompt, schema).await,
    }
}

/// The prompt for an agent that takes no schema, which is told it.
fn with_schema(prompt: &str, schema: &Value) -> String {
    format!(
        "{prompt}\n\nAnswer with only a JSON object that matches this JSON schema, with no other text and without \
         using any tool:\n{schema}"
    )
}

async fn ask_antigravity(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let folder = TempFolder::new("motile-ask-")?;
    let prompt = with_schema(prompt, schema);
    let (model, effort) = (writer.model.as_deref(), writer.effort.as_deref());
    let written = antigravity::write(&writer.environment, folder.path(), model, effort, &prompt);
    let (answer, spent) = tokio::time::timeout(TIMEOUT, written).await??;
    writer.spend(spent);
    json_in(&answer).ok_or_else(|| anyhow::anyhow!("agy answered without JSON"))
}

async fn ask_opencode(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let folder = TempFolder::new("motile-ask-")?;
    let prompt = with_schema(prompt, schema);
    let (model, effort) = (writer.model.as_deref(), writer.effort.as_deref());
    let written = opencode::write::text(&writer.environment, folder.path(), model, effort, &prompt);
    let (answer, spent) = written.await?;
    writer.spend(spent);
    json_in(&answer).ok_or_else(|| anyhow::anyhow!("opencode answered without JSON"))
}

async fn ask_claude(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let environment = &writer.environment;
    let executable = environment.executable(Agent::Claude).ok_or_else(|| anyhow::anyhow!("claude isn't installed"))?;
    let folder = TempFolder::new("motile-ask-")?;
    let mut command = crate::platform::command(executable);
    command.args([
        "-p",
        "--no-session-persistence",
        "--output-format",
        "json",
        "--json-schema",
        &schema.to_string(),
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--tools",
        "",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--permission-mode",
        "dontAsk",
    ]);
    if let Some(model) = &writer.model {
        command.args(["--model", agents::model_and_window(writer.agent, model).0]);
    }
    if let Some(effort) = &writer.effort {
        command.args(["--effort", effort]);
    }
    let output = run(command, environment, folder.path(), prompt).await?;
    let answer: Value = serde_json::from_str(output.trim())?;
    writer.spend(claude::model_usage(&answer["modelUsage"]));
    if answer["structured_output"].is_object() {
        return Ok(answer["structured_output"].clone());
    }
    json_in(answer["result"].as_str().unwrap_or_default())
        .ok_or_else(|| anyhow::anyhow!("claude answered without JSON"))
}

async fn ask_codex(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let environment = &writer.environment;
    let executable = environment.executable(Agent::Codex).ok_or_else(|| anyhow::anyhow!("codex isn't installed"))?;
    let folder = TempFolder::new("motile-ask-")?;
    let schema_file = folder.path().join("schema.json");
    let answer_file = folder.path().join("answer.json");
    std::fs::write(&schema_file, schema.to_string())?;

    let mut command = crate::platform::command(executable);
    command.args(["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only", "--json"]);
    let effort = writer.effort.as_deref().unwrap_or(CODEX_EFFORT);
    command.args(["--config", &format!("model_reasoning_effort=\"{effort}\"")]);
    if let Some(model) = &writer.model {
        command.args(["--model", agents::model_and_window(writer.agent, model).0]);
    }
    command.arg("--output-schema").arg(&schema_file).arg("--output-last-message").arg(&answer_file).arg("-");
    let events = run(command, environment, folder.path(), prompt).await?;
    writer.spend(codex_usage(&events, writer.model.clone().unwrap_or_default()));
    let answer = std::fs::read_to_string(&answer_file)?;
    json_in(&answer).ok_or_else(|| anyhow::anyhow!("codex answered without JSON"))
}

/// What `codex exec --json` says its turn took. It counts what it read from the cache and wrote
/// to it as input too.
fn codex_usage(events: &str, model: String) -> Option<ModelUsage> {
    let mut events = events.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let usage = events.rfind(|event| event["type"] == "turn.completed")?["usage"].clone();
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    let (cache_read, cache_write) = (count("cached_input_tokens"), count("cache_write_input_tokens"));
    let tokens = Tokens {
        input: count("input_tokens").saturating_sub(cache_read + cache_write),
        cache_read,
        cache_write,
        output: count("output_tokens"),
    };
    Some(ModelUsage { model, tokens, cost_usd: None })
}

/// What writes unless the user picks, and its effort: the newest Sonnet the account lists, or what
/// matches it with another agent. Without one, the families after it, then the agent's default.
fn automatic_model(models: &[ModelInfo], account: &AgentAccount) -> (Option<String>, Option<String>) {
    let (families, effort): (&[&str], _) = match account.agent {
        Agent::Claude => (&["sonnet"], Some("medium")),
        Agent::Codex => (&["sol", "terra", "luna"], Some(CODEX_EFFORT)),
        Agent::OpenCode => {
            (&["sonnet", "sol", "terra", "helium", "flash", "haiku", "luna", "mini", "nano", "lite", "small"], None)
        }
        Agent::Antigravity => (&["helium", "neon", "flash"], Some("medium")),
    };
    let of_account = || models.iter().filter(|model| model.agent == account.agent && model.account == account.id);
    // OpenCode lists the provider it runs by default first, and the others may cost extra.
    let provider = of_account().next().and_then(|model| model.provider.as_deref());
    let listed: Vec<&ModelInfo> = of_account().filter(|model| model.provider.as_deref() == provider).collect();
    let Some(model) = families.iter().find_map(|family| newest_of_family(family, &listed)) else {
        return ((account.agent == Agent::Claude).then(|| CLAUDE_SONNET.to_string()), None);
    };
    let effort = effort.filter(|effort| model.efforts.iter().any(|offered| offered == effort));
    (Some(model.id.clone()), effort.map(String::from))
}

async fn run(mut command: Command, environment: &Environment, cwd: &Path, prompt: &str) -> anyhow::Result<String> {
    command
        .current_dir(cwd)
        .env_clear()
        .envs(&environment.variables)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::service::lower_child_priority(&mut command);
    let output = crate::platform::output_given(command.spawn()?, Some(prompt));
    let output = tokio::time::timeout(TIMEOUT, output).await??;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let said: String = stderr.trim().chars().take(400).collect();
        anyhow::ensure!(!said.is_empty(), "The model that answers stopped with {}.", output.status);
        anyhow::bail!(said);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The JSON object in an answer that may have words around it.
fn json_in(text: &str) -> Option<Value> {
    let text = text.trim();
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(text.get(start..=end)?).ok()
}

/// `text` cut to at most `limit` characters, saying so when it was.
pub fn capped(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}\n[Truncated]", &text[..end]),
        None => text.to_string(),
    }
}

struct TempFolder(std::path::PathBuf);

impl TempFolder {
    fn new(prefix: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("{prefix}{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, agent: Agent, efforts: &[&str], provider: Option<&str>) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: id.into(),
            agent,
            account: format!("{agent:?}"),
            efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
            default_effort: None,
            contexts: Vec::new(),
            provider: provider.map(String::from),
        }
    }

    fn automatic(models: &[ModelInfo], agent: Agent) -> (String, String) {
        let account = serde_json::json!({"id": format!("{agent:?}"), "agent": agent, "name": "", "folder": ""});
        let (model, effort) = automatic_model(models, &serde_json::from_value(account).unwrap());
        (model.unwrap_or_default(), effort.unwrap_or_default())
    }

    fn pair(model: &str, effort: &str) -> (String, String) {
        (model.into(), effort.into())
    }

    #[test]
    fn the_newest_sonnet_writes_or_what_matches_it_with_codex() {
        let efforts = ["low", "medium", "high"];
        let claude = |id| model(id, Agent::Claude, &efforts, None);
        let codex = |id| model(id, Agent::Codex, &efforts, None);
        let listed = [
            claude("claude-opus-5-6"),
            claude("claude-sonnet-5-5"),
            claude("claude-sonnet-5-10"),
            claude("claude-haiku-5-5"),
            codex("gpt-6.3-astra"),
            codex("gpt-6.1-sol"),
            codex("gpt-6.2-sol"),
            codex("gpt-6.4-terra"),
            codex("gpt-6-luna"),
        ];
        assert_eq!(automatic(&listed, Agent::Claude), pair("claude-sonnet-5-10", "medium"));
        assert_eq!(automatic(&listed, Agent::Codex), pair("gpt-6.2-sol", "low"));
    }

    #[test]
    fn something_writes_when_an_account_lists_no_such_model() {
        let without_sol = [
            model("gpt-7-nova", Agent::Codex, &["low"], None),
            model("gpt-6-luna", Agent::Codex, &["medium"], None),
            model("gpt-6.1-terra", Agent::Codex, &["medium"], None),
        ];
        assert_eq!(automatic(&without_sol, Agent::Codex), pair("gpt-6.1-terra", ""), "no effort it doesn't take");
        assert_eq!(automatic(&without_sol[..1], Agent::Codex), pair("", ""), "Codex's default");
        assert_eq!(automatic(&[], Agent::Claude), pair("sonnet", ""), "the newest Claude Code knows");
    }

    #[test]
    fn antigravity_writes_with_a_gemini_though_it_runs_claude_too() {
        let antigravity = |id| model(id, Agent::Antigravity, &["low", "medium"], None);
        let listed = ["claude-sonnet-5-5", "gemini-pro-orchestrator-neon", "gemini-4-neon", "gemini-helium"];
        let listed = listed.map(antigravity);
        assert_eq!(automatic(&listed, Agent::Antigravity), pair("gemini-helium", "medium"));
        assert_eq!(automatic(&listed[..3], Agent::Antigravity), pair("gemini-4-neon", "medium"));
        assert_eq!(automatic(&listed[..1], Agent::Antigravity), pair("", ""), "Antigravity's default");
    }

    #[test]
    fn opencode_writes_with_a_model_of_the_provider_it_runs_on() {
        let model = |id, provider| model(id, Agent::OpenCode, &["medium"], Some(provider));
        let google = [model("google/gemini-4-pro", "Google"), model("google/gemini-4-flash", "Google")];
        let sol = model("openai/gpt-6.2-sol", "OpenAI");
        let listed = [google[0].clone(), sol.clone(), google[1].clone()];
        assert_eq!(automatic(&listed, Agent::OpenCode), pair("google/gemini-4-flash", ""));
        assert_eq!(automatic(&[google[0].clone(), sol], Agent::OpenCode), pair("", ""), "\"gemini\" isn't a mini");
        let router = [
            model("openrouter/~anthropic/claude-sonnet-latest", "OpenRouter"),
            model("openrouter/openai/gpt-6.2-sol", "OpenRouter"),
            model("openrouter/anthropic/claude-sonnet-5.5", "OpenRouter"),
            model("openrouter/anthropic/claude-sonnet-5.6", "OpenRouter"),
        ];
        assert_eq!(automatic(&router, Agent::OpenCode), pair("openrouter/anthropic/claude-sonnet-5.6", ""));
    }

    #[test]
    fn what_codex_says_a_turn_took_is_read_without_the_cache_counted_twice() {
        let events = r#"{"type":"thread.started","thread_id":"t"}
not json
{"type":"turn.completed","usage":{"input_tokens":14211,"cached_input_tokens":12000,"cache_write_input_tokens":11,"output_tokens":19,"reasoning_output_tokens":0}}"#;
        let spent = codex_usage(events, "gpt-6-luna".to_string()).unwrap();
        assert_eq!(spent.model, "gpt-6-luna");
        assert_eq!(spent.tokens, Tokens { input: 2200, cache_read: 12000, cache_write: 11, output: 19 });
        assert_eq!(codex_usage(r#"{"type":"turn.started"}"#, String::new()), None);
    }

    #[test]
    fn json_is_read_from_text_around_it() {
        let answer = json_in("Sure:\n{\"title\": \"Speed Up Sync\", \"needsRefinement\": true}\n").unwrap();
        assert_eq!(answer["title"], "Speed Up Sync");
        assert_eq!(answer["needsRefinement"], true);
        assert_eq!(json_in("no json here"), None);
    }
}
