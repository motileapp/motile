//! Asks an agent's CLI for a short piece of text as JSON: a thread's title, a commit message.
//! The model the user picked answers, or a light one, without tools and outside any checkout.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use motile_protocol::wire::{Agent, AgentAccount, ModelInfo, Tokens};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::agents::environment::Environment;
use crate::agents::{ModelUsage, claude, opencode};

/// The agents that write, the one that does when none is picked first.
pub const WRITERS: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::OpenCode];
const TIMEOUT: Duration = Duration::from_secs(180);
const CLAUDE_MODEL: &str = "claude-haiku-4-5";
/// What Claude Code runs as its newest Sonnet, whichever that is.
const CLAUDE_SONNET: &str = "sonnet";
/// The effort Codex writes at unless one is picked.
const CODEX_EFFORT: &str = "low";

/// Who writes: an agent's CLI under one of its accounts, with the model and effort the user
/// picked or the ones picked for them.
#[derive(Clone)]
pub struct Writer {
    pub agent: Agent,
    pub agent_account: String,
    pub model: Option<String>,
    /// `None` runs Claude Code's model at its own effort, Codex's at `CODEX_EFFORT`.
    pub effort: Option<String>,
    /// The account's environment.
    environment: Environment,
    /// What its answers took, until whoever asked takes it to keep.
    spent: Arc<Mutex<Vec<ModelUsage>>>,
}

impl Writer {
    pub fn new(
        account: &AgentAccount,
        model: Option<String>,
        effort: Option<String>,
        environment: Environment,
    ) -> Self {
        let agent_account = account.id.clone();
        Self { agent: account.agent, agent_account, model, effort, environment, spent: Arc::default() }
    }

    pub fn take_spent(&self) -> Vec<ModelUsage> {
        std::mem::take(&mut self.spent.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    fn spend(&self, spent: impl IntoIterator<Item = ModelUsage>) {
        self.spent.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(spent);
    }
}

/// The writer's answer to the prompt, in the shape of the JSON schema.
pub async fn ask(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    match writer.agent {
        Agent::Claude => ask_claude(writer, prompt, schema).await,
        Agent::Codex => ask_codex(writer, prompt, schema).await,
        Agent::Antigravity => anyhow::bail!("Antigravity doesn't write for Motile."),
        Agent::OpenCode => ask_opencode(writer, prompt, schema).await,
    }
}

/// OpenCode takes no schema, so it is told it.
async fn ask_opencode(writer: &Writer, prompt: &str, schema: &Value) -> anyhow::Result<Value> {
    let folder = TempFolder::new("motile-ask-")?;
    let prompt = format!(
        "{prompt}\n\nAnswer with only a JSON object that matches this JSON schema, with no other text and without \
         using any tool:\n{schema}"
    );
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
        "--model",
        writer.model.as_deref().unwrap_or(CLAUDE_MODEL),
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--tools",
        "",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--permission-mode",
        "dontAsk",
    ]);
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
        command.args(["--model", model]);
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

/// The lightest model Codex lists for the account, or OpenCode of the provider it runs by default,
/// which is plenty for a title. Claude Code's needs no looking up.
pub fn small_model(models: &[ModelInfo], account: &AgentAccount) -> Option<String> {
    let hints: &[&str] = match account.agent {
        Agent::Claude | Agent::Antigravity => return None,
        Agent::Codex => &["luna", "mini", "nano"],
        Agent::OpenCode => &["haiku", "luna", "mini", "nano", "flash", "lite", "small"],
    };
    let of_account = |model: &&ModelInfo| model.agent == account.agent && model.account == account.id;
    let provider = models.iter().find(of_account)?.provider.as_deref();
    let mut listed = models.iter().filter(of_account).filter(|model| model.provider.as_deref() == provider);
    // Whole words, as "gemini" holds "mini".
    let light = |model: &&ModelInfo| {
        let mut words = model.id.split(|character: char| !character.is_ascii_alphanumeric());
        words.any(|word| hints.contains(&word))
    };
    listed.find(light).map(|model| model.id.clone())
}

/// What cleans up a dictation unless the user picks: the account's newest Sonnet at medium effort
/// under Claude Code, its newest Sol at low under Codex. Without one listed, Claude Code's own
/// newest Sonnet at its own effort, or Codex's lightest model.
pub fn dictation_model(models: &[ModelInfo], account: &AgentAccount) -> (Option<String>, Option<String>) {
    let (family, effort) = match account.agent {
        Agent::OpenCode => return (small_model(models, account), None),
        Agent::Codex => ("sol", "low"),
        _ => ("sonnet", "medium"),
    };
    let mut listed = models.iter().filter(|model| model.agent == account.agent && model.account == account.id);
    let found = listed.find(|model| model.id.to_lowercase().contains(family));
    match found {
        Some(model) => {
            let takes = model.efforts.iter().any(|offered| offered == effort);
            (Some(model.id.clone()), takes.then(|| effort.to_string()))
        }
        None if account.agent == Agent::Codex => (small_model(models, account), None),
        None => (Some(CLAUDE_SONNET.to_string()), None),
    }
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
    let mut child = command.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).await?;
    }
    let output = tokio::time::timeout(TIMEOUT, child.wait_with_output()).await??;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("exited with {}: {}", output.status, stderr.trim().chars().take(400).collect::<String>());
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

    #[test]
    fn a_dictation_is_cleaned_up_by_a_mid_sized_model_unless_one_is_picked() {
        let model = |id: &str, agent, efforts: &[&str]| ModelInfo {
            id: id.into(),
            name: id.into(),
            agent,
            account: format!("{agent:?}"),
            efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
            default_effort: None,
            contexts: Vec::new(),
            provider: None,
        };
        let account = |agent: Agent| -> AgentAccount {
            serde_json::from_value(
                serde_json::json!({"id": format!("{agent:?}"), "agent": agent, "name": "", "folder": ""}),
            )
            .unwrap()
        };
        let (claude, codex) = (account(Agent::Claude), account(Agent::Codex));
        let pick =
            |picked: (Option<String>, Option<String>)| (picked.0.unwrap_or_default(), picked.1.unwrap_or_default());
        let listed = [
            model("claude-opus-5-5", Agent::Claude, &["low", "medium", "high"]),
            model("claude-sonnet-5-5", Agent::Claude, &["low", "medium", "high"]),
            model("gpt-6-luna", Agent::Codex, &["medium"]),
            model("gpt-6.2-sol", Agent::Codex, &["low", "high"]),
        ];
        assert_eq!(pick(dictation_model(&listed, &claude)), ("claude-sonnet-5-5".into(), "medium".into()));
        assert_eq!(pick(dictation_model(&listed, &codex)), ("gpt-6.2-sol".into(), "low".into()));

        let older = [model("claude-sonnet-4-5", Agent::Claude, &[]), model("gpt-6-luna", Agent::Codex, &["medium"])];
        assert_eq!(
            pick(dictation_model(&older, &claude)),
            ("claude-sonnet-4-5".into(), String::new()),
            "no effort to take"
        );
        assert_eq!(pick(dictation_model(&older, &codex)), ("gpt-6-luna".into(), String::new()), "no Sol listed");
        assert_eq!(pick(dictation_model(&[], &claude)), ("sonnet".into(), String::new()), "nothing listed");
    }

    #[test]
    fn opencode_writes_with_a_light_model_of_the_provider_it_runs_on() {
        let model = |id: &str, provider: &str| ModelInfo {
            id: id.into(),
            name: id.into(),
            agent: Agent::OpenCode,
            account: "opencode".into(),
            efforts: vec![],
            default_effort: None,
            contexts: Vec::new(),
            provider: Some(provider.into()),
        };
        let account: AgentAccount = serde_json::from_value(
            serde_json::json!({"id": "opencode", "agent": Agent::OpenCode, "name": "", "folder": ""}),
        )
        .unwrap();
        let other = model("openai/gpt-6-luna", "OpenAI");
        let listed = [model("google/gemini-4-pro", "Google"), other.clone(), model("google/gemini-4-flash", "Google")];
        assert_eq!(small_model(&listed, &account).as_deref(), Some("google/gemini-4-flash"));
        assert_eq!(small_model(&[model("google/gemini-4-pro", "Google"), other], &account), None);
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
