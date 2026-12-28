//! `agy acp`, Google's Antigravity through the Agent Client Protocol: JSON-RPC over stdin and
//! stdout, one message a line. The process is asked to initialize, to authenticate with the
//! account's own Google sign-in, to start or resume a session, and to run a prompt; what the turn
//! does comes back as `session/update` notifications, and the prompt's answer ends it. A prompt sent
//! while another runs joins its turn: the one before is answered at once, the last one ends it. It asks
//! before a tool call that needs approval, and asks the user its questions the same way. The prompt
//! stays open while a command, a timer or a subagent works in the background.
//!
//! Google allows Antigravity in other apps only through this unmodified server signed in with its
//! own `agy login`, so it runs on the server's own accounts and never through the gateway.

pub mod conversation;
pub mod leftovers;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Context;

use motile_protocol::wire::{
    Access, Actor, Agent, Approval, ModelInfo, QUESTION_TOOL, Tokens, ToolCall, ToolStatus, TurnSummary,
};
use reqwest::Url;
use serde_json::{Value, json};

use super::ask::Acp;
use super::environment::Environment;
use super::updates::is_older;
use super::{AgentEvent, ModelUsage, Settings, ToolImage, Turn};

const INITIALIZE: u64 = 1;
const AUTHENTICATE: u64 = 2;
const SESSION: u64 = 3;
const FIRST_TURN: u64 = 4;
/// How the ids of what readies the session before its first prompt start.
const SETUP: &str = "setup:";
/// How the id of a prompt for a turn after the first starts.
const MESSAGE: &str = "message:";
/// The first version that takes a prompt into the turn that runs. The ones before queue it.
const STEERS_SINCE: &str = "1.5.0";
/// How long it says nothing after a reply before its conversation is asked whether that was the last.
pub const QUIET_FOR: Duration = Duration::from_secs(10);
/// How it refuses a prompt while its turn waits for an answer of the user's.
const CANT_JOIN: &str = "Can't add this prompt";
/// The sign-in the CLI's `--login` keeps, a Google account's.
const AUTH_METHOD: &str = "oauth-personal";
/// What the CLI answers a session with when it has no sign-in.
const SIGN_IN_REQUIRED: i64 = -32000;
/// What it answers `authenticate` with when it has no sign-in and can't open a browser.
const NO_SIGN_IN: &str = "No browser is available here";
/// How the id of the questions of an ask_question form starts.
const FORM: &str = "form:";
/// How the id of a tool call that asks the user a question starts.
const INTERACTION: &str = "interaction_";
const SIGN_IN_AGAIN: &str = "Antigravity isn't signed in. Sign in to its account again.";
/// All Antigravity says when Google wants its account verified; the link is only in its log.
const VERIFICATION_REQUIRED: &str = "⚠ Verification Required";
const VERIFY: &str = "Google wants this Google account verified before Antigravity runs. The link to verify it is in \
     Antigravity's newest acp-server log on the server, in the account's folder under antigravity-cli/log. Verify it, then \
     try again.";

/// What tells `agy` that it runs over SSH.
const SSH_VARIABLES: [&str; 3] = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"];
/// How long a session may take to sign in. `agy` waits for a browser when the terminal signed out
/// since it was last asked.
pub const SIGNS_IN_WITHIN: Duration = Duration::from_secs(20);
/// How long `agy login --status` may take.
const CLI_ANSWERS_WITHIN: Duration = Duration::from_secs(30);
/// How long deleting conversations may take: it is waited for by no one, and stalls at times.
const CLI_DELETES_WITHIN: Duration = Duration::from_secs(5 * 60);

/// The folder an Antigravity account keeps its sign-in and conversations in.
pub const FOLDER_VARIABLE: &str = "GEMINI_HOME";

pub fn arguments(access: Access) -> Vec<String> {
    let mut arguments = vec!["acp".to_string()];
    if access == Access::Full {
        arguments.push("--dangerously-skip-permissions".to_string());
    }
    arguments
}

/// The account's folder, which `agy` only reads from its arguments: the account's own, or the
/// usual `~/.gemini`.
pub fn folder(environment: &Environment) -> PathBuf {
    match environment.variables.get(FOLDER_VARIABLE).filter(|folder| !folder.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => {
            PathBuf::from(environment.variables.get("HOME").map(String::as_str).unwrap_or_default()).join(".gemini")
        }
    }
}

/// Points `agy` at the account's folder and its sign-in, once `command` has its environment.
pub fn prepare(command: &mut tokio::process::Command, environment: &Environment) {
    command.arg("--gemini-dir").arg(folder(environment));
    command.env("BROWSER", crate::platform::no_browser());
    if goes_on_with_terminal(environment) {
        return use_terminal_sign_in(command);
    }
    // As over SSH, it says that it isn't signed in instead of opening a browser on the server.
    if !environment.variables.contains_key("SSH_CONNECTION") {
        command.env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0");
    }
    keep_sign_in_in_folder(command);
}

/// Keeps the sign-in in the account's folder, not in the one keychain entry all folders share.
fn keep_sign_in_in_folder(command: &mut tokio::process::Command) {
    command.env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1").env("AGY_ACP_FORCE_FILE_STORAGE", "1");
}

/// Over SSH `agy` doesn't look in the keychain, where `agy login` in a terminal keeps its sign-in.
fn use_terminal_sign_in(command: &mut tokio::process::Command) {
    for remote in SSH_VARIABLES {
        command.env_remove(remote);
    }
}

/// Whether the account has the terminal's sign-in to go on with: only the one of the usual folder,
/// while it has none of its own and the terminal was signed in when last asked.
pub fn goes_on_with_terminal(environment: &Environment) -> bool {
    environment.antigravity_in_terminal.load(Ordering::Relaxed) && may_use_terminal(environment)
}

fn may_use_terminal(environment: &Environment) -> bool {
    let folder = folder(environment);
    let is_usual = environment.variables.get("HOME").is_some_and(|home| folder == Path::new(home).join(".gemini"));
    let has_own = ["antigravity-oauth-token", "antigravity-oauth-token-unified"]
        .iter()
        .any(|name| folder.join("antigravity-cli").join(name).metadata().is_ok_and(|sign_in| sign_in.len() > 0));
    is_usual && !has_own
}

/// Asks whether the terminal is signed in, for the account that may go on with that. Without a
/// sign-in `agy` opens a browser on the server, unless it is told to keep to the folder.
pub async fn look_for_terminal_sign_in(environment: &Environment) {
    if may_use_terminal(environment)
        && let Err(error) = signed_in_as(environment).await
    {
        tracing::debug!("Antigravity didn't say whether the terminal is signed in: {error:#}");
    }
}

/// The plan of who is signed in, as `authenticate` answered: `Google AI Pro`.
pub fn plan(authenticated: &Value) -> Option<String> {
    authenticated["_meta"]["antigravity"]["tier"]["name"].as_str().map(String::from)
}

/// Who `agy login --status` says is signed in to the account, or `None` when it says no one is.
/// `agy acp` doesn't say who it signed in as.
pub async fn signed_in_as(environment: &Environment) -> anyhow::Result<Option<String>> {
    let in_terminal = may_use_terminal(environment);
    let (mut command, _home) = command(environment, &["login", "--status"])?;
    match in_terminal {
        true => use_terminal_sign_in(&mut command),
        false => keep_sign_in_in_folder(&mut command),
    }
    let output = output_within(CLI_ANSWERS_WITHIN, command).await;
    if in_terminal {
        let signed_in = output.as_ref().is_ok_and(|output| output.status.success());
        environment.antigravity_in_terminal.store(signed_in, Ordering::Relaxed);
    }
    let output = output?;
    let said = String::from_utf8_lossy(&output.stdout);
    match output.status.code() {
        Some(0) => Ok(said.lines().find_map(status_email)),
        Some(1) => Ok(None),
        _ => anyhow::bail!("{}", String::from_utf8_lossy(&output.stderr).trim()),
    }
}

/// The email of `Signed in as someone@gmail.com (Google OAuth).`
fn status_email(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("Signed in as ")?;
    let email = rest.split(" (").next()?.trim_end_matches('.');
    email.contains('@').then(|| email.to_string())
}

/// A home whose `.gemini` leads to an account's folder.
pub struct LinkedHome(tempfile::TempDir);

impl Drop for LinkedHome {
    fn drop(&mut self) {
        let _ = crate::platform::remove_link(&self.0.path().join(".gemini"));
    }
}

/// `agy` with `arguments` on the account's folder. Its commands other than `acp` take no folder and
/// use `~/.gemini`, so they run with a home whose `.gemini` is the account's folder, which has to
/// be kept while they run.
fn command(
    environment: &Environment,
    arguments: &[&str],
) -> anyhow::Result<(tokio::process::Command, Option<LinkedHome>)> {
    let executable = environment.executable(Agent::Antigravity).context("Antigravity isn't installed.")?;
    let folder = folder(environment);
    let usual = folder.file_name().is_some_and(|name| name == ".gemini");
    let linked = match usual {
        true => None,
        false => {
            let home = LinkedHome(tempfile::tempdir()?);
            std::fs::create_dir_all(&folder)?;
            crate::platform::link_folder(&folder, &home.0.path().join(".gemini"))?;
            Some(home)
        }
    };
    let home = match &linked {
        Some(linked) => linked.0.path().to_path_buf(),
        None => folder.parent().map(PathBuf::from).unwrap_or_default(),
    };
    let mut command = crate::platform::command(executable);
    command
        .args(arguments)
        .current_dir(std::env::temp_dir())
        .env_clear()
        .envs(&environment.variables)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("NO_COLOR", "1")
        .kill_on_drop(true);
    Ok((command, linked))
}

/// `agy login`, which leaves who is signed in to the account's folder until someone else is. With
/// the user's browser on this machine, Google's page comes back to it by itself; otherwise the page
/// shows a code. The client opens the page.
pub fn login(
    environment: &Environment,
    browser_here: bool,
) -> anyhow::Result<(tokio::process::Command, Option<LinkedHome>)> {
    let arguments: &[&str] = if browser_here { &["login"] } else { &["login", "--no-browser"] };
    let (mut command, home) = command(environment, arguments)?;
    keep_sign_in_in_folder(&mut command);
    command.env("BROWSER", crate::platform::no_browser());
    if !browser_here {
        return Ok((command, home));
    }
    for remote in SSH_VARIABLES {
        command.env_remove(remote);
    }
    // A service has no display, without which `agy` thinks that no browser can come back to it.
    let has_display = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| environment.variables.contains_key(*name));
    if cfg!(target_os = "linux") && !has_display {
        command.env("DISPLAY", ":0");
    }
    Ok((command, home))
}

/// Where Google's page ends with a code to paste.
const CODE_PAGE: &str = "https://antigravity.google/oauth-callback";

/// Google's page to sign in on, as `agy login` links to it.
#[derive(Clone, Debug, PartialEq)]
pub struct SignInPage {
    pub url: String,
    state: String,
    /// Where the page goes once the user signed in.
    returns_to: Url,
}

impl SignInPage {
    /// The page on a line of its own, only when it is Google's and goes back to `agy` alone.
    pub fn linked(line: &str) -> Option<Self> {
        let link = line.trim();
        let url = Url::parse(link).ok()?;
        let is_google = url.origin().ascii_serialization() == "https://accounts.google.com"
            && url.username().is_empty()
            && url.password().is_none()
            && matches!(url.path(), "/o/oauth2/auth" | "/o/oauth2/v2/auth");
        if !is_google || only(&url, "response_type")? != "code" {
            return None;
        }
        let state = only(&url, "state").filter(|state| !state.is_empty())?;
        let returns_to = Url::parse(&only(&url, "redirect_uri")?).ok()?;
        let page = Self { url: link.to_string(), state, returns_to };
        (page.returns_to.as_str() == CODE_PAGE || page.comes_back()).then_some(page)
    }

    /// Google's page goes back to `agy` itself, on the machine it runs on.
    pub fn comes_back(&self) -> bool {
        self.returns_to.scheme() == "http"
            && matches!(self.returns_to.host_str(), Some("localhost" | "127.0.0.1"))
            && self.returns_to.port().is_some()
    }

    /// The code the page showed, or the address it ended on, as `agy` reads it. `None` for anything
    /// that isn't the end of this sign-in.
    pub fn code(&self, pasted: &str) -> Option<String> {
        let pasted = pasted.trim();
        if pasted.starts_with("http") {
            return self.end(pasted).map(String::from);
        }
        let is_code = !pasted.is_empty() && pasted.chars().all(|character| character.is_ascii_graphic());
        is_code.then(|| pasted.to_string())
    }

    /// The address the page ended on, when it is this sign-in's.
    pub fn end(&self, address: &str) -> Option<Url> {
        let address = Url::parse(address.trim()).ok()?;
        let returned = address.origin() == self.returns_to.origin()
            && address.path() == self.returns_to.path()
            && address.username().is_empty()
            && address.password().is_none();
        let ended = only(&address, "code").is_some() || only(&address, "error").is_some();
        (returned && ended && only(&address, "state")? == self.state).then_some(address)
    }
}

/// The value the address gives `name`, unless it gives it more than once.
fn only(address: &Url, name: &str) -> Option<String> {
    let mut values = address.query_pairs().filter(|(key, _)| key == name);
    let (_, value) = values.next()?;
    values.next().is_none().then(|| value.into_owned())
}

/// Deletes the conversations of `ids`, of which there must be one: without any it would take all.
async fn delete(environment: &Environment, ids: &[&str]) -> anyhow::Result<()> {
    anyhow::ensure!(!ids.is_empty() && ids.iter().all(|id| !id.is_empty()), "No conversation to delete.");
    let arguments = [&["conversations", "clean", "--yes"], ids].concat();
    let (mut command, _home) = command(environment, &arguments)?;
    match goes_on_with_terminal(environment) {
        true => use_terminal_sign_in(&mut command),
        false => keep_sign_in_in_folder(&mut command),
    }
    let output = output_within(CLI_DELETES_WITHIN, command).await?;
    anyhow::ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(())
}

async fn output_within(limit: Duration, mut command: tokio::process::Command) -> anyhow::Result<std::process::Output> {
    crate::platform::lower_child_priority(&mut command);
    let output = tokio::time::timeout(limit, command.stdin(std::process::Stdio::null()).output()).await;
    output.map_err(|_| anyhow::anyhow!("Antigravity didn't answer in time."))?.map_err(Into::into)
}

/// What the model answers to `prompt` in `folder`, and what that took, in a conversation of its own
/// that is deleted after. Every tool that asks is refused.
pub async fn write(
    environment: &Environment,
    folder: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: &str,
) -> anyhow::Result<(String, Vec<ModelUsage>)> {
    let (mut acp, _) = Acp::signed_in(environment).await?;
    let mut session = acp.ask("session/new", json!({"cwd": folder, "mcpServers": []})).await?;
    let conversation = Conversation::of(&session, environment).context("Antigravity started no session.")?;
    let id = conversation.id.as_str();
    let options = [("mode", mode(Access::Supervised)), ("model", model), ("thought_level", effort)];
    for (option, value) in options {
        let Some(value) = value else { continue };
        let params = json!({"sessionId": id, "configId": option, "value": value});
        session = acp.ask("session/set_config_option", params).await?;
    }
    let (answer, usage) = acp.prompt(id, prompt).await?;
    let model = current(&session, "model").unwrap_or_default();
    Ok((answer, vec![ModelUsage { model, tokens: tokens(&usage), cost_usd: None }]))
}

/// A conversation deleted once what it was for is over, however that ended.
pub struct Conversation {
    id: String,
    environment: Environment,
}

impl Conversation {
    /// The one `session/new` answered with.
    pub fn of(session: &Value, environment: &Environment) -> Option<Self> {
        let id = session["sessionId"].as_str().filter(|id| !id.is_empty())?.to_string();
        Some(Self { id, environment: environment.clone() })
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        let (id, environment) = (std::mem::take(&mut self.id), self.environment.clone());
        tokio::spawn(async move {
            if let Err(error) = delete(&environment, &[&id]).await {
                tracing::debug!("couldn't delete Antigravity's conversation {id}: {error:#}");
            }
        });
    }
}

/// Its input leaves out what came from the cache, and its output holds the thinking.
fn tokens(usage: &Value) -> Tokens {
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    Tokens {
        input: count("inputTokens"),
        cache_read: count("cachedReadTokens"),
        cache_write: count("cachedWriteTokens"),
        output: count("outputTokens"),
    }
}

/// Refuses what `request` asks, with the option for that where it offers one.
pub fn refusal(request: &Value) -> Value {
    let options = request["params"]["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    let refuses = options.iter().find(|option| option["kind"].as_str().is_some_and(|kind| kind.starts_with("reject")));
    let outcome = match refuses {
        Some(option) => json!({"outcome": "selected", "optionId": option["optionId"]}),
        None => json!({"outcome": "cancelled"}),
    };
    json!({"jsonrpc": "2.0", "id": request["id"], "result": {"outcome": outcome}})
}

fn line(message: Value) -> String {
    format!("{message}\n")
}

fn request(id: impl Into<Value>, method: &str, params: Value) -> String {
    line(json!({"jsonrpc": "2.0", "id": id.into(), "method": method, "params": params}))
}

/// The first line a new process is given. The parser asks for the rest as the answers arrive.
pub fn opening() -> String {
    let client = json!({"name": "motile", "title": "Motile", "version": env!("CARGO_PKG_VERSION")});
    // With forms, its ask_question asks the user instead of failing.
    let capabilities =
        json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "elicitation": {"form": {}}});
    request(
        INITIALIZE,
        "initialize",
        json!({"protocolVersion": 1, "clientInfo": client, "clientCapabilities": capabilities}),
    )
}

fn prompt_line(id: impl Into<Value>, session_id: &str, prompt: &str) -> String {
    let params = json!({"sessionId": session_id, "prompt": [{"type": "text", "text": prompt}]});
    request(id, "session/prompt", params)
}

/// Sets the session's config option `option`: `model`, `thought_level` or `mode`.
fn option_line(session_id: &str, option: &str, value: &str) -> String {
    let params = json!({"sessionId": session_id, "configId": option, "value": value});
    request(format!("{SETUP}{option}"), "session/set_config_option", params)
}

/// Antigravity's own mode for the thread's access. Full access skips its asking altogether.
fn mode(access: Access) -> Option<&'static str> {
    match access {
        Access::Supervised => Some("default"),
        Access::AcceptEdits => Some("accept-edits"),
        Access::Auto => Some("auto"),
        Access::Full => None,
    }
}

/// A prompt for a process whose turn has ended, run with the thread's model and effort.
pub fn input(session_id: &str, prompt: &str, id: &str, settings: Settings) -> String {
    let model = settings.model.map(|model| option_line(session_id, "model", model));
    let effort = settings.effort.map(|effort| option_line(session_id, "thought_level", effort));
    let settings: String = model.into_iter().chain(effort).collect();
    settings + &prompt_line(format!("{MESSAGE}{id}"), session_id, prompt)
}

/// A prompt for the turn that runs, which reads it once its tool call or its reply is done.
pub fn steer(session_id: &str, prompt: &str, id: &str) -> String {
    prompt_line(format!("{MESSAGE}{id}"), session_id, prompt)
}

/// Stops the turn that runs; its prompt then answers that it was cancelled.
pub fn stop(session_id: &str) -> String {
    line(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session_id}}))
}

/// The line that answers what the process asked: the option the user's choice is, or that the
/// request was cancelled.
pub fn answer(approval: &Approval, allow: bool, answers: &HashMap<String, String>) -> Option<String> {
    if let Some(form) = approval.id.strip_prefix(FORM) {
        return answer_form(serde_json::from_str(form).ok()?, allow, answers);
    }
    let asked: Value = serde_json::from_str(approval.id.strip_prefix("permission:")?).ok()?;
    let options = asked["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    let chosen = match approval.tool_name.as_str() {
        QUESTION_TOOL => {
            let question = asked["question"].as_str().unwrap_or_default();
            let answer = answers.get(question).filter(|_| allow);
            options.iter().find(|option| answer.is_some_and(|answer| option["name"] == answer.as_str()))
        }
        _ => {
            let kinds: &[&str] =
                if allow { &["allow_once", "allow_always"] } else { &["reject_once", "reject_always"] };
            kinds.iter().find_map(|kind| options.iter().find(|option| option["kind"] == *kind))
        }
    };
    let outcome = match chosen {
        Some(option) => json!({"outcome": "selected", "optionId": option["optionId"]}),
        None => json!({"outcome": "cancelled"}),
    };
    Some(line(json!({"jsonrpc": "2.0", "id": asked["request"], "result": {"outcome": outcome}})))
}

/// The answers to its ask_question form: each chosen label as its option's value, and what the
/// user wrote of their own, which matches none, in the question's `_other` field.
fn answer_form(asked: Value, allow: bool, answers: &HashMap<String, String>) -> Option<String> {
    let mut content = serde_json::Map::new();
    let fields = asked["fields"].as_array().map(Vec::as_slice).unwrap_or_default();
    for field in fields.iter().filter(|_| allow) {
        let (Some(key), Some(question)) = (field["key"].as_str(), field["question"].as_str()) else { continue };
        let Some(answer) = answers.get(question).filter(|answer| !answer.is_empty()) else { continue };
        let options = field["options"].as_array().map(Vec::as_slice).unwrap_or_default();
        let value =
            |label: &str| options.iter().find(|option| option["title"] == label).map(|option| option["const"].clone());
        let multiple = field["multiple"] == true;
        let parts: Vec<&str> = if multiple { answer.split(", ").collect() } else { vec![answer.as_str()] };
        let chosen: Vec<Value> = parts.iter().filter_map(|part| value(part)).collect();
        let written: Vec<&str> = parts.into_iter().filter(|part| value(part).is_none()).collect();
        match (multiple, chosen.first()) {
            (true, Some(_)) => _ = content.insert(key.to_string(), Value::Array(chosen.clone())),
            (false, Some(one)) => _ = content.insert(key.to_string(), one.clone()),
            _ => {}
        }
        if !written.is_empty() {
            content.insert(format!("{key}_other"), json!(written.join("\n")));
        }
    }
    let result = match allow {
        true => json!({"action": "accept", "content": content}),
        false => json!({"action": "cancel"}),
    };
    Some(line(json!({"jsonrpc": "2.0", "id": asked["request"], "result": result})))
}

/// The questions of its ask_question form, `q1` … `q10` in order, each a choice with an `Other`
/// field beside it. `None` for any other form.
fn form_questions(schema: &Value) -> Option<Vec<Value>> {
    let properties = schema["properties"].as_object()?;
    let mut keys: Vec<(u32, &String)> =
        properties.keys().filter_map(|key| Some((key.strip_prefix('q')?.parse().ok()?, key))).collect();
    keys.sort();
    let fields: Vec<Value> = keys
        .into_iter()
        .filter_map(|(_, key)| {
            let field = &properties[key];
            let multiple = field["type"] == "array";
            let listed = if multiple { &field["items"]["anyOf"] } else { &field["oneOf"] };
            let options = listed.as_array()?;
            Some(json!({"key": key, "question": field["title"].as_str()?, "options": options, "multiple": multiple}))
        })
        .collect();
    (!fields.is_empty()).then_some(fields)
}

/// The models the account's Antigravity offers, from its session's model option, each with the
/// efforts the session offers until it is switched to it.
pub fn models(session: &Value) -> Vec<ModelInfo> {
    let (efforts, default_effort) = efforts(session);
    let offered = option(session, "model").and_then(|option| option["options"].as_array());
    let models = offered.map(Vec::as_slice).unwrap_or_default().iter().filter_map(|model| {
        let id = model["value"].as_str()?;
        Some(ModelInfo {
            id: id.to_string(),
            name: model["name"].as_str().unwrap_or(id).to_string(),
            agent: Agent::Antigravity,
            account: String::new(),
            efforts: efforts.clone(),
            default_effort: default_effort.clone(),
            contexts: Vec::new(),
            provider: None,
        })
    });
    models.collect()
}

/// The efforts the session's model takes, from its thinking level option, and the one it runs at.
/// A model with no such option takes none.
pub fn efforts(session: &Value) -> (Vec<String>, Option<String>) {
    let Some(level) = option(session, "thought_level") else { return (Vec::new(), None) };
    let offered = level["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    let efforts = offered.iter().filter_map(|effort| effort["value"].as_str().map(String::from)).collect();
    (efforts, current(session, "thought_level"))
}

/// The session's config option of `id`: `model`, `thought_level` or `mode`.
fn option<'a>(session: &'a Value, id: &str) -> Option<&'a Value> {
    let options = session["configOptions"].as_array()?;
    options.iter().find(|option| option["id"] == id || option["configId"] == id)
}

/// What the session runs with now of the config option `id`.
fn current(session: &Value, id: &str) -> Option<String> {
    option(session, id)?["currentValue"].as_str().map(String::from)
}

pub struct Parser {
    access: Access,
    /// What the session is started or resumed with, and how.
    session: Value,
    method: &'static str,
    resumes: bool,
    /// The first prompt, after what the thread said before when the session didn't see it.
    prompt: String,
    model: Option<String>,
    effort: Option<String>,
    session_id: Option<String>,
    /// What readies the session before the first prompt, sent one after the other.
    setup: VecDeque<String>,
    prompted: bool,
    accepted: bool,
    /// This version takes prompts into the turn that runs, which the hub isn't told yet.
    steers: bool,
    /// How many of its prompts it answered.
    answered: usize,
    /// It is in the middle of a reply, which a prompt that joins the turn doesn't end.
    replying: bool,
    /// The last it did was to finish a reply.
    replied: bool,
    /// The messages the turn refused as it waited for the user, which follow it.
    refused: Vec<String>,
    /// It hasn't answered yet whether it is signed in.
    signing_in: bool,
    /// The turn has ended; the next one starts in the same process.
    ended: bool,
    /// The text or thinking that streams, by the id the row has.
    text: Option<(String, String)>,
    thought: Option<(String, String)>,
    /// What this process names its blocks with, as each process of a session counts them from one.
    process: String,
    blocks: u64,
    /// What each tool call has said of itself so far.
    tools: HashMap<String, Value>,
    /// The MCP servers it was given, which name their tools' calls.
    servers: Vec<String>,
    /// The turn said only that Google wants the account verified.
    unverified: bool,
}

impl Parser {
    pub fn new(turn: &Turn, cwd: &str, prompt: &str) -> Self {
        let mut servers = Vec::new();
        let mut given = Vec::new();
        if let Some(mcp) = turn.mcp {
            let headers = json!([{"name": "Authorization", "value": format!("Bearer {}", mcp.token)}]);
            let http = |name: &str, url: &str| json!({"type": "http", "name": name, "url": url, "headers": headers});
            given.push(http(crate::mcp::SERVER_NAME, &mcp.url));
            given.extend(mcp.mcp_servers.iter().map(|(slug, url)| http(slug, url)));
            if let Some(url) = mcp.computer_use.as_ref().and_then(|driver| driver.through.as_ref()) {
                given.push(http(crate::computer_use::SERVER_NAME, url));
            } else if let Some(driver) = &mcp.computer_use {
                let variables: Vec<Value> =
                    driver.variables.iter().map(|(name, value)| json!({"name": name, "value": value})).collect();
                given.push(json!({
                    "name": crate::computer_use::SERVER_NAME,
                    "command": driver.command,
                    "args": driver.arguments,
                    "env": variables,
                }));
            }
            servers = given.iter().filter_map(|server| server["name"].as_str().map(String::from)).collect();
        }
        let mut session = json!({"cwd": cwd, "mcpServers": given});
        let method = match (turn.session_id, turn.fork.is_some()) {
            (Some(_), true) => "session/fork",
            (Some(_), false) => "session/resume",
            (None, _) => "session/new",
        };
        match turn.session_id {
            Some(session_id) => session["sessionId"] = json!(session_id),
            None => session["_meta"] = json!({"antigravity": {"systemPrompt": {"append": super::instructions(turn)}}}),
        }
        Self {
            access: turn.access,
            session,
            method,
            resumes: turn.session_id.is_some(),
            prompt: turn.handoff.map_or_else(|| prompt.to_string(), |handoff| handoff.inline(prompt)),
            model: turn.model.map(String::from),
            effort: turn.effort.map(String::from),
            session_id: None,
            setup: VecDeque::new(),
            prompted: false,
            accepted: false,
            steers: false,
            answered: 0,
            replying: false,
            replied: false,
            refused: Vec::new(),
            signing_in: true,
            ended: false,
            text: None,
            thought: None,
            process: uuid::Uuid::new_v4().simple().to_string()[..8].to_string(),
            blocks: 0,
            tools: HashMap::new(),
            servers,
            unverified: false,
        }
    }

    pub fn parse(&mut self, line: &str) -> Vec<AgentEvent> {
        let Ok(message) = serde_json::from_str::<Value>(line) else { return vec![] };
        match (message["method"].as_str(), message.get("id")) {
            (Some(method), Some(id)) => self.parse_request(method, id, &message["params"]),
            (Some("session/update"), None) => self.parse_update(&message["params"]["update"]),
            (Some(_), None) => vec![],
            (None, Some(id)) => self.parse_answer(id, &message),
            (None, None) => vec![],
        }
    }

    fn parse_answer(&mut self, id: &Value, message: &Value) -> Vec<AgentEvent> {
        let error = &message["error"];
        if let Some(id) = id.as_str() {
            if id.starts_with(SETUP) {
                return self.next_setup();
            }
            if let Some(message_id) = id.strip_prefix(MESSAGE) {
                if error["message"].as_str().is_some_and(|said| said.starts_with(CANT_JOIN)) {
                    self.refused.push(message_id.to_string());
                    return vec![];
                }
                self.answered += 1;
                let mut events = vec![AgentEvent::Taken { id: message_id.to_string() }];
                events.extend(self.turn_end(message));
                return events;
            }
            return vec![];
        }
        if id.as_u64() == Some(AUTHENTICATE) {
            self.signing_in = false;
        }
        match (id.as_u64(), error.is_null()) {
            (Some(INITIALIZE), true) => {
                let version = message["result"]["agentInfo"]["version"].as_str();
                self.steers = version.is_some_and(|version| !is_older(version, STEERS_SINCE));
                vec![AgentEvent::Write(request(AUTHENTICATE, "authenticate", json!({"methodId": AUTH_METHOD})))]
            }
            (Some(AUTHENTICATE | SESSION), false) if signed_out(error) => self.signed_out(),
            (Some(AUTHENTICATE), true) => vec![AgentEvent::Write(request(SESSION, self.method, self.session.clone()))],
            (Some(SESSION), false) if self.resumes => vec![AgentEvent::SessionMissing],
            (Some(SESSION), true) => self.session_started(&message["result"]),
            (Some(FIRST_TURN), _) => {
                self.answered += 1;
                self.turn_end(message)
            }
            (_, false) => {
                let text = error["message"].as_str().unwrap_or("Antigravity refused to start.").to_string();
                vec![AgentEvent::Failed { message: text }]
            }
            _ => vec![],
        }
    }

    pub fn is_signing_in(&self) -> bool {
        self.signing_in
    }

    /// The session, once its first prompt is about to be sent.
    pub fn session(&self) -> Option<&str> {
        self.session_id.as_deref().filter(|_| self.prompted)
    }

    /// Whether the turn may be over though its prompt has no answer: it finished a reply, no tool runs,
    /// and it has no subagents, which it waits for without a word.
    pub fn may_be_finished(&self) -> bool {
        let works = |tool: &Value| {
            let ended = matches!(tool["status"].as_str(), Some("completed" | "failed"));
            let name = tool["name"].as_str().or(tool["title"].as_str()).unwrap_or_default();
            !ended || name.to_lowercase().contains("agent")
        };
        self.replied && !self.tools.values().any(works)
    }

    /// The end of a turn that never answered the last of the `read` prompts it read. Of the messages
    /// it was `given` and didn't answer, those it didn't read are left for the next turn.
    pub fn end_unanswered(&mut self, given: &[String], read: usize) -> Vec<AgentEvent> {
        let unanswered = read.saturating_sub(self.answered.max(1));
        let took = given.iter().filter(|id| !self.refused.contains(id)).take(unanswered);
        let mut events: Vec<AgentEvent> = took.map(|id| AgentEvent::Taken { id: id.clone() }).collect();
        self.refused.clear();
        events.extend(self.turn_end(&json!({"result": {"stopReason": "end_turn"}})));
        for event in &mut events {
            if let AgentEvent::Completed { preempted, .. } = event {
                *preempted = false;
            }
        }
        events
    }

    pub fn signed_out(&mut self) -> Vec<AgentEvent> {
        self.ended = true;
        let summary = TurnSummary { is_error: true, ..Default::default() };
        let result_text = Some(SIGN_IN_AGAIN.to_string());
        vec![AgentEvent::SignedOut, AgentEvent::Completed { summary, result_text, preempted: false }]
    }

    fn session_started(&mut self, result: &Value) -> Vec<AgentEvent> {
        let Some(session_id) = result["sessionId"].as_str().or(self.session["sessionId"].as_str()) else {
            return vec![AgentEvent::Failed { message: "Antigravity started no session.".to_string() }];
        };
        let session_id = session_id.to_string();
        let wanted =
            [("model", self.model.as_deref()), ("thought_level", self.effort.as_deref()), ("mode", mode(self.access))];
        for (option, value) in wanted {
            let Some(value) = value.filter(|value| current(result, option).as_deref() != Some(*value)) else {
                continue;
            };
            self.setup.push_back(option_line(&session_id, option, value));
        }
        self.model = self.model.take().or_else(|| current(result, "model"));
        self.session_id = Some(session_id.clone());
        let mut events = vec![AgentEvent::Session { id: session_id, model: self.model.clone() }];
        events.extend(self.next_setup());
        events
    }

    /// The next of what readies the session, or the first prompt once it is ready.
    fn next_setup(&mut self) -> Vec<AgentEvent> {
        if let Some(next) = self.setup.pop_front() {
            return vec![AgentEvent::Write(next)];
        }
        let Some(session_id) = self.session_id.as_deref().filter(|_| !self.prompted) else { return vec![] };
        self.prompted = true;
        let prompt = prompt_line(FIRST_TURN, session_id, &self.prompt);
        vec![AgentEvent::Write(prompt), AgentEvent::Thinking { active: true }]
    }

    fn turn_end(&mut self, message: &Value) -> Vec<AgentEvent> {
        let error = &message["error"];
        let result = &message["result"];
        let goes_on = self.text.clone().filter(|_| self.replying && result["stopReason"] == "end_turn");
        let mut events = self.flush();
        (self.replying, self.replied) = (goes_on.is_some(), false);
        self.text = goes_on;
        if !std::mem::replace(&mut self.accepted, true) {
            events.push(AgentEvent::Accepted);
        }
        self.ended = true;
        let stopped = result["stopReason"] == "cancelled";
        let refused_messages = std::mem::take(&mut self.refused);
        if !stopped {
            events.extend(refused_messages.into_iter().map(|id| AgentEvent::TooLate { id }));
        }
        if signed_out(error) {
            events.extend(self.signed_out());
            return events;
        }
        events.extend(self.usage(&result["usage"]));
        let error_text = error["message"].as_str().map(String::from);
        let limited = error_text.as_deref().is_some_and(is_limit);
        if limited {
            events.push(AgentEvent::Limited { resets_at: None });
        }
        let refused = result["stopReason"] == "refusal";
        let unverified = std::mem::take(&mut self.unverified);
        let summary =
            TurnSummary { is_error: error_text.is_some() || refused || unverified, stopped, ..Default::default() };
        let result_text = error_text
            .or_else(|| refused.then(|| "Antigravity refused to go on.".to_string()))
            .or_else(|| unverified.then(|| VERIFY.to_string()));
        // Whether a message joined the turn, which then goes on, only the hub knows.
        let preempted = !summary.is_error && !stopped;
        events.push(AgentEvent::Completed { summary, result_text, preempted });
        events
    }

    fn usage(&self, usage: &Value) -> Option<AgentEvent> {
        let tokens = tokens(usage);
        if tokens == Tokens::default() {
            return None;
        }
        let model = self.model.clone().unwrap_or_default();
        let spent = vec![ModelUsage { model, tokens, cost_usd: None }];
        Some(AgentEvent::Usage { spent, context_window: None, context_used: None })
    }

    fn parse_update(&mut self, update: &Value) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        // The session also tells of its commands, its title and its context, before a prompt too.
        if works_on_prompt(update) {
            self.replied = false;
            if std::mem::take(&mut self.ended) {
                events.push(AgentEvent::Woke);
                events.extend(self.text.is_none().then_some(AgentEvent::Thinking { active: true }));
            }
            if !std::mem::replace(&mut self.accepted, true) {
                events.push(AgentEvent::Accepted);
            }
            events.extend(std::mem::take(&mut self.steers).then_some(AgentEvent::Steerable));
        }
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                let Some(text) = update["content"]["text"].as_str() else { return events };
                if self.text.is_none() {
                    events.extend(self.flush());
                    let id = self.block_id();
                    events.extend([AgentEvent::Thinking { active: false }, AgentEvent::TextStarted { id: id.clone() }]);
                    self.text = Some((id, String::new()));
                }
                let Some((id, streamed)) = self.text.as_mut() else { return events };
                streamed.push_str(text);
                self.replying = true;
                events.push(AgentEvent::TextDelta { id: id.clone(), text: text.to_string() });
            }
            Some("agent_thought_chunk") => {
                let Some(text) = update["content"]["text"].as_str() else { return events };
                if self.thought.is_none() {
                    events.extend(self.flush());
                    self.thought = Some((self.block_id(), String::new()));
                }
                if let Some((_, thought)) = self.thought.as_mut() {
                    thought.push_str(text);
                }
            }
            Some("tool_call" | "tool_call_update") => {
                events.extend(self.flush());
                let Some(state) = self.note_tool(update) else { return events };
                events.extend(tool_events(&state, &self.servers));
            }
            Some("plan") => {
                events.extend(self.flush());
                events.push(self.todos(&update["entries"]));
            }
            // Each step of the model's ends with one.
            Some("usage_update") => {
                if std::mem::take(&mut self.replying) {
                    events.extend(self.flush());
                    self.replied = true;
                }
                let context_used = update["used"].as_u64();
                if context_used.is_some() {
                    let context_window = update["size"].as_u64();
                    events.push(AgentEvent::Usage { spent: vec![], context_window, context_used });
                }
            }
            _ => {}
        }
        events
    }

    fn block_id(&mut self) -> String {
        self.blocks += 1;
        format!("{}:{}", self.process, self.blocks)
    }

    /// Ends the text or the thinking that streamed, once something else comes.
    fn flush(&mut self) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        self.replying = false;
        if let Some((id, text)) = self.thought.take().filter(|(_, text)| !text.trim().is_empty()) {
            events.push(AgentEvent::ThinkingText { id, text });
        }
        if let Some((id, text)) = self.text.take() {
            self.unverified = text.trim() == VERIFICATION_REQUIRED;
            events.push(AgentEvent::Text { id, text });
        }
        events
    }

    /// The tool call as everything it has said of itself so far.
    fn note_tool(&mut self, update: &Value) -> Option<Value> {
        let id = update["toolCallId"].as_str()?;
        let state = self.tools.entry(id.to_string()).or_insert_with(|| json!({}));
        for (key, value) in update.as_object()?.iter().filter(|(_, value)| !value.is_null()) {
            state[key] = value.clone();
        }
        Some(state.clone())
    }

    /// The steps it set itself, as one tool call that is replaced when they change.
    fn todos(&self, entries: &Value) -> AgentEvent {
        let entries = entries.as_array().map(Vec::as_slice).unwrap_or_default();
        let todos: Vec<Value> =
            entries.iter().map(|entry| json!({"content": entry["content"], "status": entry["status"]})).collect();
        let call = ToolCall {
            id: format!("{}:todos", self.session_id.as_deref().unwrap_or_default()),
            name: "TodoWrite".to_string(),
            input: json!({ "todos": todos }).to_string(),
            output: None,
            status: ToolStatus::Succeeded,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        AgentEvent::Tool { call: Box::new(call) }
    }

    /// Its ask_question form, as the questions the user answers. Any other form is declined.
    fn ask_form(&mut self, id: &Value, params: &Value) -> Vec<AgentEvent> {
        let mut events = self.flush();
        let Some(fields) = form_questions(&params["requestedSchema"]) else {
            let declined = json!({"jsonrpc": "2.0", "id": id, "result": {"action": "decline"}});
            events.push(AgentEvent::Write(line(declined)));
            return events;
        };
        let questions: Vec<Value> = fields
            .iter()
            .map(|field| {
                let options = field["options"].as_array().map(Vec::as_slice).unwrap_or_default();
                let labels: Vec<Value> = options.iter().map(|option| json!({"label": option["title"]})).collect();
                json!({"question": field["question"], "header": "", "options": labels, "multiSelect": field["multiple"]})
            })
            .collect();
        let asked = json!({"request": id, "fields": fields});
        let input = json!({ "questions": questions }).to_string();
        events.push(AgentEvent::Approval(Approval {
            id: format!("{FORM}{asked}"),
            tool_name: QUESTION_TOOL.to_string(),
            input,
        }));
        events
    }

    /// What the process asks before it goes on. What nobody can be asked is refused.
    fn parse_request(&mut self, method: &str, id: &Value, params: &Value) -> Vec<AgentEvent> {
        self.replied = false;
        if method == "elicitation/create" {
            return self.ask_form(id, params);
        }
        if method != "session/request_permission" {
            let error = json!({"code": -32601, "message": format!("Motile doesn't answer {method}.")});
            return vec![AgentEvent::Write(line(json!({"jsonrpc": "2.0", "id": id, "error": error})))];
        }
        let mut events = self.flush();
        let state = self.note_tool(&params["toolCall"]).unwrap_or_else(|| params["toolCall"].clone());
        let options = params["options"].clone();
        let question = state["toolCallId"].as_str().is_some_and(|id| id.starts_with(INTERACTION));
        if question {
            let asked = state["title"].as_str().unwrap_or("Antigravity asks").to_string();
            let choices = options.as_array().map(Vec::as_slice).unwrap_or_default();
            let labels: Vec<Value> = choices.iter().map(|option| json!({"label": option["name"]})).collect();
            let input =
                json!({"questions": [{"question": asked, "header": "", "options": labels, "multiSelect": false}]});
            let id = json!({"request": id, "options": options, "question": asked});
            let approval = Approval {
                id: format!("permission:{id}"),
                tool_name: QUESTION_TOOL.to_string(),
                input: input.to_string(),
            };
            events.push(AgentEvent::Approval(approval));
            return events;
        }
        let (name, input) = tool_input(&state, &self.servers);
        let approval = Approval {
            id: format!("permission:{}", json!({"request": id, "options": options})),
            tool_name: name,
            input: input.to_string(),
        };
        events.push(AgentEvent::Approval(approval));
        events
    }
}

fn works_on_prompt(update: &Value) -> bool {
    let works = ["agent_message_chunk", "agent_thought_chunk", "tool_call", "tool_call_update", "plan"];
    update["sessionUpdate"].as_str().is_some_and(|update| works.contains(&update))
}

fn signed_out(error: &Value) -> bool {
    let code = error["code"].as_i64();
    let message = error["message"].as_str().unwrap_or_default();
    code == Some(SIGN_IN_REQUIRED) || message.starts_with(NO_SIGN_IN)
}

/// Whether an error says the account's quota ran out.
fn is_limit(message: &str) -> bool {
    ["RESOURCE_EXHAUSTED", "quota", "rate limit", "QUOTA_EXHAUSTED"].iter().any(|said| message.contains(said))
}

/// The row a tool call shows as: the name of the tool it is most like, and its input as that
/// tool's would be.
fn tool_input(state: &Value, servers: &[String]) -> (String, Value) {
    let raw = &state["rawInput"];
    let field = |names: &[&str]| names.iter().find_map(|name| raw[*name].as_str()).map(String::from);
    let title = state["title"].as_str().unwrap_or_default();
    let location = state["locations"][0]["path"].as_str().map(String::from);
    let path = location.or_else(|| field(&["path", "file_path", "filePath", "AbsolutePath", "TargetFile"]));
    let diff = diffs(state).next();
    if let Some(tool) = mcp_tool(title, servers) {
        let input = if raw.is_object() { raw.clone() } else { json!({}) };
        return (tool, input);
    }
    match state["kind"].as_str() {
        Some("execute") => {
            let command =
                field(&["command", "CommandLine", "commandLine", "command_line"]).unwrap_or(title.to_string());
            ("Bash".to_string(), json!({ "command": command }))
        }
        Some("read") => ("Read".to_string(), json!({ "file_path": path.unwrap_or_default() })),
        Some("edit") => match (field(&["Target"]), field(&["Replacement"]), diff) {
            (Some(old), Some(new), _) => (
                "Edit".to_string(),
                json!({"file_path": path.unwrap_or_default(), "old_string": old, "new_string": new}),
            ),
            (_, _, Some(diff)) if diff["oldText"].is_null() => {
                ("Write".to_string(), json!({"file_path": diff["path"], "content": diff["newText"]}))
            }
            (_, _, Some(diff)) => (
                "Edit".to_string(),
                json!({"file_path": diff["path"], "old_string": diff["oldText"], "new_string": diff["newText"]}),
            ),
            _ => ("Edit".to_string(), json!({ "file_path": path.unwrap_or_default() })),
        },
        Some("search") => {
            let pattern =
                field(&["pattern", "query", "Query", "SearchPattern", "Pattern"]).unwrap_or(title.to_string());
            ("Grep".to_string(), json!({ "pattern": pattern }))
        }
        Some("fetch") => match field(&["url", "Url"]) {
            Some(url) => ("WebFetch".to_string(), json!({ "url": url })),
            None => {
                ("WebSearch".to_string(), json!({ "query": field(&["query", "Query"]).unwrap_or(title.to_string()) }))
            }
        },
        _ => {
            let input = if raw.is_object() { raw.clone() } else { json!({}) };
            (if title.is_empty() { "Tool".to_string() } else { title.to_string() }, input)
        }
    }
}

/// `mcp__motile__list_threads` for the call Antigravity titles `Run mcp_motile_list_threads`.
fn mcp_tool(title: &str, servers: &[String]) -> Option<String> {
    let called = title.strip_prefix("Run ").unwrap_or(title).trim_end_matches('?');
    let named = called.strip_prefix("mcp_")?;
    let server = servers.iter().find(|server| named.starts_with(&format!("{server}_")))?;
    let tool = &named[server.len() + 1..];
    Some(format!("mcp__{server}__{tool}"))
}

fn diffs(state: &Value) -> impl Iterator<Item = &Value> {
    let content = state["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    content.iter().filter(|block| block["type"] == "diff")
}

/// The tool call as the row it shows as, with the images its result showed the agent.
fn tool_events(state: &Value, servers: &[String]) -> Vec<AgentEvent> {
    let Some(id) = state["toolCallId"].as_str() else { return vec![] };
    // Its questions show as the form it asks them with.
    if state["name"] == "ask_question" {
        return vec![];
    }
    let status = match state["status"].as_str() {
        Some("completed") => ToolStatus::Succeeded,
        Some("failed") => ToolStatus::Failed,
        _ => ToolStatus::Running,
    };
    let exit_code = state["rawOutput"]["exit_code"].as_i64().and_then(|code| i32::try_from(code).ok());
    let status = if exit_code.is_some_and(|code| code != 0) { ToolStatus::Failed } else { status };
    let (name, input) = tool_input(state, servers);
    let content = state["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let blocks = content.iter().filter(|block| block["type"] == "content").map(|block| &block["content"]);
    let texts: Vec<&str> = blocks.clone().filter_map(|block| block["text"].as_str()).collect();
    let images: Vec<ToolImage> = blocks
        .filter(|block| block["type"] == "image")
        .filter_map(|block| {
            use base64::Engine;
            let data = block["data"].as_str()?;
            base64::engine::general_purpose::STANDARD.decode(data).ok().map(ToolImage::Data)
        })
        .collect();
    let raw_output = state["rawOutput"]["combinedOutput"].as_str().or(state["rawOutput"]["output"].as_str());
    let output = match (texts.is_empty(), raw_output) {
        (false, _) if name == "Bash" => Some(command_output(&texts.join("\n"))),
        (false, _) => Some(texts.join("\n")),
        (true, Some(output)) => Some(output.to_string()),
        (true, None) if status != ToolStatus::Running => {
            let lines: Vec<String> = diffs(state).filter_map(|diff| diff["path"].as_str()).map(String::from).collect();
            Some(lines.join("\n"))
        }
        (true, None) => None,
    };
    let call = ToolCall {
        id: id.to_string(),
        name,
        input: input.to_string(),
        output,
        status,
        agent: None,
        decided_by: Actor::Unknown,
        cut: false,
        exit_code,
    };
    let mut events = vec![AgentEvent::Thinking { active: false }, AgentEvent::Tool { call: Box::new(call) }];
    if status != ToolStatus::Running && !images.is_empty() {
        events.push(AgentEvent::ToolImages { id: id.to_string(), images });
    }
    events
}

/// What a command printed, without the line Antigravity puts before it: "Command exited with code
/// 0.", then "Command output:".
fn command_output(said: &str) -> String {
    let printed = said.split_once("Command output:\n").map_or(said, |(_, printed)| printed);
    printed.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_signed_in_and_their_plan_are_read_from_what_agy_says() {
        assert_eq!(
            status_email("Signed in as someone@gmail.com (Google OAuth).\n").as_deref(),
            Some("someone@gmail.com")
        );
        assert_eq!(status_email("Signed in as someone@gmail.com.").as_deref(), Some("someone@gmail.com"));
        assert_eq!(status_email("Error: not signed in; run 'agy login' to sign in"), None);
        let authenticated = json!({"_meta": {"antigravity": {"tier": {"name": "Google AI Pro", "id": "g1-pro-tier"}}}});
        assert_eq!(plan(&authenticated).as_deref(), Some("Google AI Pro"));
        assert_eq!(plan(&json!({})), None);
    }

    #[test]
    fn only_the_usual_account_without_a_sign_in_of_its_own_goes_on_with_the_terminals() {
        let home = tempfile::tempdir().unwrap();
        let account = |folder: Option<&str>| {
            let variables = [
                ("HOME", Some(home.path().to_path_buf())),
                (FOLDER_VARIABLE, folder.map(|folder| home.path().join(folder))),
            ];
            let variables = variables
                .into_iter()
                .filter_map(|(name, path)| Some((name.to_string(), path?.to_string_lossy().into_owned())));
            Environment::fixed(variables.collect(), HashMap::new())
        };
        let usual = account(None);
        assert!(!goes_on_with_terminal(&usual), "nothing says yet that the terminal is signed in");
        let work = account(Some(".gemini-work"));
        for environment in [&usual, &work] {
            environment.antigravity_in_terminal.store(true, Ordering::Relaxed);
        }
        assert!(goes_on_with_terminal(&usual));
        assert!(!goes_on_with_terminal(&work), "an account with a folder of its own never shares a sign-in");

        let variables = |environment: &Environment| {
            let mut command = tokio::process::Command::new("agy");
            command.env("SSH_CONNECTION", "from a shell");
            prepare(&mut command, environment);
            let set = |name: &str| command.as_std().get_envs().any(|(set, value)| set == name && value.is_some());
            (set("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"), set("SSH_CONNECTION"))
        };
        assert_eq!(variables(&usual), (false, false));
        assert_eq!(variables(&work), (true, true));

        let own = home.path().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("antigravity-oauth-token-unified"), "{}").unwrap();
        assert!(!goes_on_with_terminal(&usual), "its own sign-in comes first");
        assert_eq!(variables(&usual), (true, true));
    }

    fn turn(access: Access) -> Turn<'static> {
        Turn {
            agent: motile_protocol::wire::Agent::Antigravity,
            model: None,
            effort: None,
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

    /// A new session as Antigravity 1.5.25 starts one, with fewer models.
    fn session() -> Value {
        let select = |id: &str, current: &str, values: &[&str]| {
            let options: Vec<Value> = values.iter().map(|value| json!({"value": value, "name": value})).collect();
            json!({"id": id, "category": id, "type": "select", "currentValue": current, "options": options})
        };
        json!({
            "sessionId": "s1",
            "configOptions": [
                {"id": "model", "category": "model", "type": "select", "currentValue": "gemini-4-neon", "options": [
                    {"value": "gemini-4-neon", "name": "Gemini 4 Neon"},
                    {"value": "gemini-pro-orchestrator", "name": "Orchestrator (Carbon)"},
                    {"value": "claude-opus-5-5", "name": "Claude Opus 5.5"},
                ]},
                select("thought_level", "high", &["low", "medium", "high", "xhigh"]),
                select("mode", "default", &["default", "accept-edits", "auto", "plan"]),
            ],
        })
    }

    fn started(parser: &mut Parser) -> Vec<Value> {
        let initialized = parser.parse(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#);
        let authenticated = parser.parse(r#"{"jsonrpc":"2.0","id":2,"result":{}}"#);
        let session = parser.parse(&json!({"jsonrpc": "2.0", "id": 3, "result": session()}).to_string());
        [written(&initialized), written(&authenticated), written(&session)].concat()
    }

    #[test]
    fn it_signs_in_starts_a_session_told_the_instructions_and_runs_the_prompt() {
        let mut parser = Parser::new(&turn(Access::Supervised), "/srv/api", "Fix it");
        let sent = started(&mut parser);
        let methods: Vec<&str> = sent.iter().filter_map(|message| message["method"].as_str()).collect();
        assert_eq!(methods, ["authenticate", "session/new", "session/prompt"]);
        assert_eq!(sent[0]["params"]["methodId"], "oauth-personal");
        assert_eq!(sent[1]["params"]["cwd"], "/srv/api");
        let instructions = sent[1]["params"]["_meta"]["antigravity"]["systemPrompt"]["append"].as_str().unwrap();
        assert!(instructions.contains("through the Antigravity harness"), "{instructions}");
        assert_eq!(sent[2]["params"]["prompt"][0]["text"], "Fix it");
        assert_eq!(sent[2]["params"]["sessionId"], "s1");
    }

    #[test]
    fn a_thread_sets_its_model_effort_and_access_one_after_the_other_before_its_prompt() {
        let mut picked = turn(Access::AcceptEdits);
        (picked.model, picked.effort) = (Some("claude-opus-5-5"), Some("low"));
        let mut parser = Parser::new(&picked, "/srv/api", "Fix it");
        let mut set = vec![started(&mut parser).pop().unwrap()];
        while set.last().unwrap()["method"] == "session/set_config_option" {
            let answer = json!({"jsonrpc": "2.0", "id": set.last().unwrap()["id"], "result": {}});
            set.extend(written(&parser.parse(&answer.to_string())));
        }
        let options: Vec<(&str, &str)> = set
            .iter()
            .map(|sent| {
                (
                    sent["params"]["configId"].as_str().unwrap_or("prompt"),
                    sent["params"]["value"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            options,
            [("model", "claude-opus-5-5"), ("thought_level", "low"), ("mode", "accept-edits"), ("prompt", "")]
        );

        let next = written(&[AgentEvent::Write(input(
            "s1",
            "And the tests",
            "m2",
            Settings { model: Some("gemini-4-neon"), ..Settings::default() },
        ))]);
        let methods: Vec<&str> = next.iter().filter_map(|sent| sent["method"].as_str()).collect();
        assert_eq!(methods, ["session/set_config_option", "session/prompt"]);
    }

    #[test]
    fn a_session_that_isnt_there_is_said_so_and_a_missing_sign_in_ends_the_turn() {
        let mut resumed = turn(Access::Supervised);
        resumed.session_id = Some("s0");
        let mut parser = Parser::new(&resumed, "/srv/api", "Go on");
        parser.parse(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
        let session = written(&parser.parse(r#"{"jsonrpc":"2.0","id":2,"result":{}}"#));
        assert_eq!(
            (session[0]["method"].as_str(), session[0]["params"]["sessionId"].as_str()),
            (Some("session/resume"), Some("s0"))
        );
        let missing = parser.parse(r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32602,"message":"Unknown session"}}"#);
        assert_eq!(missing, [AgentEvent::SessionMissing]);

        let mut parser = Parser::new(&turn(Access::Supervised), "/srv/api", "Go on");
        parser.parse(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
        let refused = parser.parse(
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32603,"message":"No browser is available here (this is a remote (SSH) session)"}}"#,
        );
        assert!(
            matches!(&refused[..], [AgentEvent::SignedOut, AgentEvent::Completed { summary, .. }] if summary.is_error)
        );
    }

    fn update(update: Value) -> String {
        let params = json!({"sessionId": "s1", "update": update});
        json!({"jsonrpc": "2.0", "method": "session/update", "params": params}).to_string()
    }

    fn chunk(kind: &str, text: &str) -> String {
        update(json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}}))
    }

    #[test]
    fn a_turn_may_be_finished_after_a_reply_unless_something_works() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
        started(&mut parser);
        let mut may_be = |line: String| {
            parser.parse(&line);
            parser.may_be_finished()
        };
        let step_ended = || update(json!({"sessionUpdate": "usage_update"}));
        let tool = |id: &str, name: &str, status: &str| {
            update(json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": "Work", "name": name,
                "kind": "other", "status": status}))
        };
        assert!(!may_be(step_ended()), "it hasn't replied");
        assert!(!may_be(chunk("agent_message_chunk", "I'll wait.")), "it still writes");
        assert!(may_be(step_ended()));
        assert!(!may_be(tool("c1", "schedule", "in_progress")));
        may_be(chunk("agent_message_chunk", "A timer runs."));
        assert!(!may_be(step_ended()), "the timer has it go on");
        may_be(tool("c1", "schedule", "completed"));
        may_be(chunk("agent_message_chunk", "It rang."));
        assert!(may_be(step_ended()));
        may_be(tool("c2", "invoke_subagent", "completed"));
        may_be(chunk("agent_message_chunk", "A subagent looks."));
        assert!(!may_be(step_ended()), "a subagent works on after its call completed");
    }

    #[test]
    fn what_the_turn_says_streams_as_blocks_and_the_answer_ends_it() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
        started(&mut parser);
        let thought = parser.parse(&chunk("agent_thought_chunk", "Looking"));
        assert_eq!(thought, [AgentEvent::Accepted]);
        let first = parser.parse(&chunk("agent_message_chunk", "Fixed "));
        let (thinking, text) = (format!("{}:1", parser.process), format!("{}:2", parser.process));
        assert_eq!(
            first,
            [
                AgentEvent::ThinkingText { id: thinking, text: "Looking".into() },
                AgentEvent::Thinking { active: false },
                AgentEvent::TextStarted { id: text.clone() },
                AgentEvent::TextDelta { id: text, text: "Fixed ".into() },
            ]
        );
        let next_process = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
        assert_ne!(
            next_process.process, parser.process,
            "a resumed session's blocks don't take the last process's ids"
        );
        parser.parse(&chunk("agent_message_chunk", "it."));
        let replied = parser.parse(&update(json!({"sessionUpdate": "usage_update"})));
        assert!(matches!(&replied[..], [AgentEvent::Text { text, .. }] if text == "Fixed it."), "{replied:?}");
        let ended = parser.parse(
            r#"{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn","usage":{"inputTokens":900,
                "cachedReadTokens":600,"outputTokens":40,"thoughtTokens":10}}}"#,
        );
        let [AgentEvent::Usage { spent, .. }, AgentEvent::Completed { summary, .. }] = &ended[..] else {
            panic!("{ended:?}")
        };
        assert_eq!(spent[0].tokens, Tokens { input: 900, cache_read: 600, cache_write: 0, output: 40 });
        assert!(!summary.is_error && !summary.stopped);

        let next = written(&[AgentEvent::Write(input("s1", "And the tests", "m2", Settings::default()))]);
        assert_eq!((next[0]["id"].as_str(), next[0]["method"].as_str()), (Some("message:m2"), Some("session/prompt")));
        let woke = parser.parse(&chunk("agent_message_chunk", "Done"));
        assert_eq!(woke[..2], [AgentEvent::Woke, AgentEvent::Thinking { active: true }]);
        let taken = parser.parse(r#"{"jsonrpc":"2.0","id":"message:m2","result":{"stopReason":"cancelled"}}"#);
        assert!(
            matches!(&taken[..], [AgentEvent::Taken { id }, AgentEvent::Text { .. }, AgentEvent::Completed { summary, .. }]
            if id == "m2" && summary.stopped)
        );
    }

    #[test]
    fn what_the_session_tells_before_its_prompt_doesnt_keep_the_prompt_from_being_sent() {
        let mut picked = turn(Access::Supervised);
        picked.model = Some("claude-opus-5-5");
        let mut parser = Parser::new(&picked, "/srv/api", "Fix it");
        let set = started(&mut parser).pop().unwrap();
        for told in ["available_commands_update", "usage_update", "session_info_update"] {
            let update = json!({"jsonrpc": "2.0", "method": "session/update",
                "params": {"sessionId": "s1", "update": {"sessionUpdate": told}}});
            assert_eq!(parser.parse(&update.to_string()), []);
        }
        let mut sent = vec![set];
        while sent.last().unwrap()["method"] == "session/set_config_option" {
            let answer = json!({"jsonrpc": "2.0", "id": sent.last().unwrap()["id"], "result": {}});
            sent.extend(written(&parser.parse(&answer.to_string())));
        }
        assert_eq!(sent.last().unwrap()["method"], "session/prompt");
    }

    #[test]
    fn a_turn_takes_messages_from_1_5_on_once_it_works_on_its_prompt() {
        let steerable = |version: &str| {
            let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
            parser
                .parse(&json!({"jsonrpc": "2.0", "id": 1, "result": {"agentInfo": {"version": version}}}).to_string());
            parser.parse(r#"{"jsonrpc":"2.0","id":2,"result":{}}"#);
            parser.parse(&json!({"jsonrpc": "2.0", "id": 3, "result": session()}).to_string());
            parser.parse(
                &json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update":
                    {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Looking"}}}})
                .to_string(),
            )
        };
        assert_eq!(steerable("1.4.5"), [AgentEvent::Accepted]);
        assert_eq!(steerable("1.5.0"), [AgentEvent::Accepted, AgentEvent::Steerable]);
        assert_eq!(steerable("1.6.4"), [AgentEvent::Accepted, AgentEvent::Steerable]);

        let sent = written(&[AgentEvent::Write(steer("s1", "And the tests", "m2"))]);
        assert_eq!((sent[0]["id"].as_str(), sent[0]["method"].as_str()), (Some("message:m2"), Some("session/prompt")));
    }

    #[test]
    fn a_message_refused_while_the_turn_waits_for_the_user_follows_it_unless_it_was_stopped() {
        // As Antigravity 1.6.4 refuses it.
        let refused = json!({"jsonrpc": "2.0", "id": "message:m2", "error": {"code": -32603, "message":
            "Can't add this prompt to session s1: the running prompt is waiting for a permission or question answer; \
             answer it or send session/cancel, then send this prompt again"}})
        .to_string();
        let ends = |stop_reason: &str| {
            let mut parser = Parser::new(&turn(Access::Supervised), "/srv/api", "Fix it");
            started(&mut parser);
            assert_eq!(parser.parse(&refused), [], "the turn goes on");
            parser.parse(&json!({"jsonrpc": "2.0", "id": 4, "result": {"stopReason": stop_reason}}).to_string())
        };
        let ended = ends("end_turn");
        assert!(
            matches!(&ended[..], [AgentEvent::Accepted, AgentEvent::TooLate { id }, AgentEvent::Completed { preempted: true, .. }] if id == "m2"),
            "{ended:?}"
        );
        let stopped = ends("cancelled");
        assert!(
            matches!(&stopped[..], [AgentEvent::Accepted, AgentEvent::Completed { preempted: false, .. }]),
            "{stopped:?}"
        );
    }

    #[test]
    fn a_turn_that_only_says_google_wants_the_account_verified_ends_saying_where_to_verify_it() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
        started(&mut parser);
        let said = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "\n⚠ Verification Required\n"}}}});
        parser.parse(&said.to_string());
        let ended = parser.parse(r#"{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}"#);
        let Some(AgentEvent::Completed { summary, result_text, .. }) = ended.last() else { panic!("{ended:?}") };
        assert!(summary.is_error);
        assert!(result_text.as_deref().is_some_and(|text| text.contains("antigravity-cli/log")), "{result_text:?}");
    }

    #[test]
    fn tool_calls_show_as_the_tools_they_are_like() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Fix it");
        started(&mut parser);
        let update = |update: Value| {
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": update}})
                .to_string()
        };
        let call = |events: Vec<AgentEvent>| {
            events.into_iter().find_map(|event| match event {
                AgentEvent::Tool { call } => Some(*call),
                _ => None,
            })
        };
        // As Antigravity 1.5.25 runs `ls` and edits a file.
        let ran = call(
            parser.parse(&update(json!({"sessionUpdate": "tool_call", "toolCallId": "c1",
            "name": "run_command", "status": "in_progress", "kind": "execute", "title": "ls",
            "rawInput": {"CommandLine": "ls", "WaitMsBeforeAsync": 5000, "toolSummary": "List workspace directory"}}))),
        )
        .unwrap();
        assert_eq!(
            (ran.name.as_str(), ran.input.as_str(), ran.status),
            ("Bash", r#"{"command":"ls"}"#, ToolStatus::Running)
        );
        let printed = "Command exited with code 0.\n\nCommand output:\ngreet.py\r\n";
        let done = call(parser.parse(&update(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
            "status": "completed", "rawOutput": {"output": printed, "exit_code": 0},
            "content": [{"type": "content", "content": {"type": "text", "text": printed}}]}))))
        .unwrap();
        assert_eq!((done.output.as_deref(), done.status), (Some("greet.py\n"), ToolStatus::Succeeded));
        let failed = call(parser.parse(&update(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
            "status": "completed", "rawOutput": {"output": "", "exit_code": 2}}))))
        .unwrap();
        assert_eq!(failed.status, ToolStatus::Failed);

        let whole = |text: &str| format!("def greet(name):\n    {text}\n");
        let edited = call(parser.parse(&update(json!({"sessionUpdate": "tool_call", "toolCallId": "c2",
            "name": "edit_file", "status": "completed", "kind": "edit", "title": "File greet.py",
            "locations": [{"path": "/srv/api/greet.py"}],
            "rawInput": {"Path": "/srv/api/greet.py", "Target": "print(\"Hello \" + name)", "Replacement": "print(f\"Hello {name}\")"},
            "content": [{"type": "diff", "path": "/srv/api/greet.py",
                "oldText": whole("print(\"Hello \" + name)"), "newText": whole("print(f\"Hello {name}\")")}]}))))
        .unwrap();
        let input: Value = serde_json::from_str(&edited.input).unwrap();
        assert_eq!(edited.name, "Edit");
        assert_eq!(
            input,
            json!({"file_path": "/srv/api/greet.py", "old_string": "print(\"Hello \" + name)", "new_string": "print(f\"Hello {name}\")"}),
            "the lines it changed, not the whole file"
        );

        let servers = ["motile".to_string(), "cua-driver".to_string()];
        assert_eq!(mcp_tool("Run mcp_motile_list_threads", &servers).as_deref(), Some("mcp__motile__list_threads"));
        assert_eq!(mcp_tool("Run mcp_cua-driver_click?", &servers).as_deref(), Some("mcp__cua-driver__click"));
        assert_eq!(mcp_tool("Run mcp_other_tool", &servers), None);
    }

    #[test]
    fn a_tool_call_it_asks_about_is_answered_with_the_option_the_user_chose() {
        let mut parser = Parser::new(&turn(Access::Supervised), "/srv/api", "Fix it");
        started(&mut parser);
        let asked = parser.parse(
            &json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission", "params": {"sessionId": "s1",
                "toolCall": {"toolCallId": "t1", "title": "Run command", "kind": "execute", "rawInput": {"CommandLine": "rm -r build"}},
                "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                            {"optionId": "always", "name": "Always", "kind": "allow_always"},
                            {"optionId": "no", "name": "Deny", "kind": "reject_once"}]}})
            .to_string(),
        );
        let [AgentEvent::Approval(approval)] = &asked[..] else { panic!("{asked:?}") };
        assert_eq!((approval.tool_name.as_str(), approval.input.as_str()), ("Bash", r#"{"command":"rm -r build"}"#));
        let allowed: Value = serde_json::from_str(&answer(approval, true, &HashMap::new()).unwrap()).unwrap();
        assert_eq!(
            allowed,
            json!({"jsonrpc": "2.0", "id": 7, "result": {"outcome": {"outcome": "selected", "optionId": "yes"}}})
        );
        let refused: Value = serde_json::from_str(&answer(approval, false, &HashMap::new()).unwrap()).unwrap();
        assert_eq!(refused["result"]["outcome"]["optionId"], "no");
    }

    #[test]
    fn a_question_is_asked_of_the_user_and_answered_with_the_option_they_chose() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Pick");
        started(&mut parser);
        let events = parser.parse(
            &json!({"jsonrpc": "2.0", "id": 9, "method": "session/request_permission", "params": {"sessionId": "s1",
                "toolCall": {"toolCallId": "interaction_1", "title": "Which color?", "kind": "other"},
                "options": [{"optionId": "o1", "name": "Blue", "kind": "allow_once"},
                            {"optionId": "o2", "name": "Red", "kind": "allow_once"}]}})
            .to_string(),
        );
        let [AgentEvent::Approval(approval)] = &events[..] else { panic!("{events:?}") };
        assert_eq!(approval.ask(), motile_protocol::wire::Ask::Question);
        let answers = HashMap::from([("Which color?".to_string(), "Red".to_string())]);
        let answered: Value = serde_json::from_str(&answer(approval, true, &answers).unwrap()).unwrap();
        assert_eq!(answered["result"]["outcome"], json!({"outcome": "selected", "optionId": "o2"}));
        let skipped: Value = serde_json::from_str(&answer(approval, false, &answers).unwrap()).unwrap();
        assert_eq!(skipped["result"]["outcome"], json!({"outcome": "cancelled"}));
    }

    #[test]
    fn its_ask_question_form_is_asked_of_the_user_and_answered_with_the_chosen_values() {
        let mut parser = Parser::new(&turn(Access::Full), "/srv/api", "Pick");
        started(&mut parser);
        let other = json!({"type": "string", "title": "Other"});
        let schema = json!({"type": "object", "properties": {
            "q1": {"type": "string", "title": "Which color?", "oneOf": [{"const": "1", "title": "Blue"}, {"const": "2", "title": "Red"}]},
            "q1_other": other,
            "q2": {"type": "array", "title": "Which checks?", "items": {"anyOf": [{"const": "1", "title": "Lint"}, {"const": "2", "title": "Tests"}]}},
            "q2_other": other,
        }});
        let events = parser.parse(
            &json!({"jsonrpc": "2.0", "id": 9, "method": "elicitation/create",
                "params": {"sessionId": "s1", "mode": "form", "message": "2 questions", "requestedSchema": schema}})
            .to_string(),
        );
        let [AgentEvent::Approval(approval)] = &events[..] else { panic!("{events:?}") };
        let input: Value = serde_json::from_str(&approval.input).unwrap();
        assert_eq!(approval.ask(), motile_protocol::wire::Ask::Question);
        assert_eq!(input["questions"][1]["multiSelect"], true);
        let answers = HashMap::from([
            ("Which color?".to_string(), "Red".to_string()),
            ("Which checks?".to_string(), "Lint, Tests, Fuzzing".to_string()),
        ]);
        let answered: Value = serde_json::from_str(&answer(approval, true, &answers).unwrap()).unwrap();
        assert_eq!(
            answered["result"],
            json!({"action": "accept", "content": {"q1": "2", "q2": ["1", "2"], "q2_other": "Fuzzing"}})
        );
        let skipped: Value = serde_json::from_str(&answer(approval, false, &answers).unwrap()).unwrap();
        assert_eq!(skipped["result"], json!({"action": "cancel"}));

        let asking = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {
            "sessionUpdate": "tool_call", "toolCallId": "c9", "name": "ask_question", "kind": "other",
            "title": "Run ask_question", "status": "in_progress"}}});
        let shown = parser.parse(&asking.to_string());
        assert!(!shown.iter().any(|event| matches!(event, AgentEvent::Tool { .. })), "the form is the question's row");

        let other_form = json!({"jsonrpc": "2.0", "id": 10, "method": "elicitation/create",
            "params": {"sessionId": "s1", "mode": "form", "message": "Your name", "requestedSchema": {"type": "object",
                "properties": {"name": {"type": "string"}}}}});
        let declined = written(&parser.parse(&other_form.to_string()));
        assert_eq!(declined[0]["result"], json!({"action": "decline"}));
    }

    #[test]
    fn the_models_are_the_sessions_model_option_and_each_takes_the_efforts_it_offers_once_switched_to() {
        let listed = models(&session());
        let names: Vec<(&str, &str)> = listed.iter().map(|model| (model.id.as_str(), model.name.as_str())).collect();
        assert_eq!(
            names,
            [
                ("gemini-4-neon", "Gemini 4 Neon"),
                ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
                ("claude-opus-5-5", "Claude Opus 5.5")
            ]
        );
        assert_eq!(listed[0].efforts, ["low", "medium", "high", "xhigh"]);
        assert_eq!(listed[0].default_effort.as_deref(), Some("high"));

        let mut opus = session();
        opus["configOptions"][1]["currentValue"] = json!("medium");
        opus["configOptions"][1]["options"].as_array_mut().unwrap().pop();
        assert_eq!(efforts(&opus), (vec!["low".into(), "medium".into(), "high".into()], Some("medium".into())));
        let mut orchestrator = session();
        orchestrator["configOptions"].as_array_mut().unwrap().remove(1);
        assert_eq!(efforts(&orchestrator), (vec![], None), "an orchestrator takes no effort");
    }

    const GOOGLE: &str = "https://accounts.google.com/o/oauth2/auth";

    fn page(base: &str, returns_to: &str) -> Option<SignInPage> {
        SignInPage::linked(&format!("  {base}?response_type=code&redirect_uri={returns_to}&state=s1&scope=openid"))
    }

    #[test]
    fn only_googles_page_that_goes_back_to_agy_is_signed_in_on() {
        assert!(!page(GOOGLE, CODE_PAGE).unwrap().comes_back());
        assert!(page(GOOGLE, "http://localhost:4100/auth/callback").unwrap().comes_back());
        for returns_to in
            ["https://evil.example/cb", "http://evil.example:80/cb", "http://localhost/cb", "https://localhost:1/cb"]
        {
            assert_eq!(page(GOOGLE, returns_to), None, "{returns_to}");
        }
        for base in [
            "http://accounts.google.com/o/oauth2/auth",
            "https://accounts.google.com.evil.example/o/oauth2/auth",
            "https://accounts.google.com@evil.example/o/oauth2/auth",
            "https://accounts.google.com/signin",
        ] {
            assert_eq!(page(base, CODE_PAGE), None, "{base}");
        }
        assert_eq!(SignInPage::linked("Read https://antigravity.google/docs/plans first"), None);
    }

    #[test]
    fn a_sign_in_ends_with_its_own_code_or_address() {
        let shows_code = page(GOOGLE, CODE_PAGE).unwrap();
        assert_eq!(shows_code.code(" 4/0Ab-code\n").as_deref(), Some("4/0Ab-code"));
        let address = format!("{CODE_PAGE}?state=s1&code=4%2F0Ab");
        assert_eq!(shows_code.code(&address).as_deref(), Some(address.as_str()));
        for pasted in ["", "two words", "two\nlines", "https://evil.example/?state=s1&code=a"] {
            assert_eq!(shows_code.code(pasted), None, "{pasted}");
        }

        let comes_back = page(GOOGLE, "http://localhost:4100/auth/callback").unwrap();
        assert!(comes_back.end("http://localhost:4100/auth/callback?state=s1&code=a").is_some());
        assert!(comes_back.end("http://localhost:4100/auth/callback?state=s1&error=access_denied").is_some());
        for address in [
            "http://localhost:4100/auth/callback?state=other&code=a",
            "http://localhost:4100/auth/callback?state=s1&state=other&code=a",
            "http://localhost:4100/auth/callback?state=s1",
            "http://localhost:4100/elsewhere?state=s1&code=a",
            "http://localhost:4101/auth/callback?state=s1&code=a",
            "http://localhost.evil.example:4100/auth/callback?state=s1&code=a",
        ] {
            assert!(comes_back.end(address).is_none(), "{address}");
        }
    }
}
