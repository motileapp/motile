//! Asking an agent's CLI what it knows without running a turn: Claude Code answers control
//! requests, `codex app-server` and `agy acp` JSON-RPC requests, one JSON object a line. Only
//! `Acp::prompt` spends tokens.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use motile_protocol::wire::Agent;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

use super::environment::Environment;

const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// What each request was answered, under its id, or what the CLI refused it with, or that it
/// didn't answer in time.
pub type Answers = HashMap<String, Result<Value, String>>;

/// Claude Code's answers to the control requests of `subtypes`, each under its subtype, with
/// `arguments` added to the ones that have it read them.
pub async fn claude(environment: &Environment, arguments: &[&str], subtypes: &[&str]) -> anyhow::Result<Answers> {
    claude_in(environment, &std::env::temp_dir(), arguments, subtypes).await
}

/// The same, asked in `folder`, which is what a project's skills are read from.
pub async fn claude_in(
    environment: &Environment,
    folder: &Path,
    arguments: &[&str],
    subtypes: &[&str],
) -> anyhow::Result<Answers> {
    let mut command = vec!["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"];
    command.extend(arguments);
    let requests: Vec<Value> = subtypes
        .iter()
        .map(|subtype| json!({"type": "control_request", "request_id": subtype, "request": {"subtype": subtype}}))
        .collect();
    converse(environment, Agent::Claude, folder, &command, &requests, |message| {
        let response = &message["response"];
        let id = response["request_id"].as_str().filter(|_| message["type"] == "control_response")?;
        let answer = match response["subtype"].as_str() {
            Some("success") => Ok(response["response"].clone()),
            _ => Err(response["error"].as_str().unwrap_or("Claude Code refused").to_string()),
        };
        Some((id.to_string(), answer))
    })
    .await
}

/// `codex app-server`'s answers to `requests`, each a method and its parameters, under its method.
pub async fn codex(environment: &Environment, requests: &[(&str, Value)]) -> anyhow::Result<Answers> {
    let client = json!({"name": "motile", "title": "Motile", "version": env!("CARGO_PKG_VERSION")});
    let mut sent = vec![
        json!({"id": "initialize", "method": "initialize", "params": {"clientInfo": client}}),
        json!({"method": "initialized"}),
    ];
    sent.extend(requests.iter().map(|(method, params)| {
        let mut request = json!({"id": method, "method": method});
        if !params.is_null() {
            request["params"] = params.clone();
        }
        request
    }));
    converse(environment, Agent::Codex, &std::env::temp_dir(), &["app-server"], &sent, |message| {
        let id = message["id"].as_str()?;
        let answer = match message["error"]["message"].as_str() {
            Some(error) => Err(error.to_string()),
            None => Ok(message["result"].clone()),
        };
        Some((id.to_string(), answer))
    })
    .await
}

/// The models Codex knows under the account, with what `model/list` leaves out, as their context
/// windows.
pub async fn codex_catalog(environment: &Environment) -> anyhow::Result<Value> {
    let executable = environment.executable(Agent::Codex).ok_or_else(|| anyhow::anyhow!("It isn't installed."))?;
    let mut command = crate::platform::command(executable);
    command
        .args(["debug", "models"])
        .current_dir(std::env::temp_dir())
        .env_clear()
        .envs(&environment.variables)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    crate::service::lower_child_priority(&mut command);
    let output = tokio::time::timeout(ANSWER_WITHIN, command.output()).await??;
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// `agy acp`, asked one request at a time once it has signed in with the account's Google sign-in.
pub struct Acp {
    _child: Child,
    /// Ends what it started too once it is dropped, as a launcher on Windows leaves its program running.
    _group: crate::platform::Group,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    asked: u64,
}

impl Acp {
    /// Starts it and signs it in, with what `authenticate` answered.
    pub async fn signed_in(environment: &Environment) -> anyhow::Result<(Self, Value)> {
        let executable =
            environment.executable(Agent::Antigravity).ok_or_else(|| anyhow::anyhow!("It isn't installed."))?;
        super::antigravity::look_for_terminal_sign_in(environment).await;
        let mut command = crate::platform::command(executable);
        command.arg("acp");
        command
            .current_dir(std::env::temp_dir())
            .env_clear()
            .envs(&environment.variables)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        super::antigravity::prepare(&mut command, environment);
        crate::service::lower_child_priority(&mut command);
        let (mut child, group) = crate::platform::spawn_group(&mut command)?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow::anyhow!("no stdout"))?;
        let mut acp = Self { _child: child, _group: group, stdin, lines: BufReader::new(stdout).lines(), asked: 0 };
        acp.ask("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}})).await?;
        let signed_in = acp.ask("authenticate", json!({"methodId": "oauth-personal"})).await?;
        Ok((acp, signed_in))
    }

    pub async fn ask(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.asked += 1;
        let id = self.asked;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        let answer = async {
            loop {
                let Some(line) = self.lines.next_line().await? else { anyhow::bail!("It stopped before it answered.") };
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                if message["id"] != id {
                    continue;
                }
                if let Some(error) = message["error"]["message"].as_str() {
                    anyhow::bail!("{error}");
                }
                return Ok(message["result"].clone());
            }
        };
        tokio::time::timeout(ANSWER_WITHIN, answer).await.map_err(|_| anyhow::anyhow!("It didn't answer in time."))?
    }
}

impl Acp {
    /// What a prompt in the session is answered, and the usage its turn reports. Whatever the turn
    /// asks is refused.
    pub async fn prompt(&mut self, session: &str, text: &str) -> anyhow::Result<(String, Value)> {
        self.asked += 1;
        let id = self.asked;
        let params = json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]});
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": params})).await?;
        let mut said = String::new();
        loop {
            let Some(line) = self.lines.next_line().await? else { anyhow::bail!("It stopped before it answered.") };
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            let update = &message["params"]["update"];
            if update["sessionUpdate"] == "agent_message_chunk" {
                said.push_str(update["content"]["text"].as_str().unwrap_or_default());
                continue;
            }
            if message["method"].is_string() {
                if !message["id"].is_null() {
                    self.send(&super::antigravity::refusal(&message)).await?;
                }
                continue;
            }
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message["error"]["message"].as_str() {
                anyhow::bail!("{error}");
            }
            return Ok((said, message["result"]["usage"].clone()));
        }
    }

    async fn send(&mut self, message: &Value) -> anyhow::Result<()> {
        Ok(self.stdin.write_all(format!("{message}\n").as_bytes()).await?)
    }
}

/// Writes `requests` to the agent's CLI and gathers what `answer` picks out of its lines, until
/// every request with an id has its answer.
async fn converse(
    environment: &Environment,
    agent: Agent,
    folder: &Path,
    arguments: &[&str],
    requests: &[Value],
    answer: impl Fn(&Value) -> Option<(String, Result<Value, String>)>,
) -> anyhow::Result<Answers> {
    let executable = environment.executable(agent).ok_or_else(|| anyhow::anyhow!("It isn't installed."))?;
    let mut command = crate::platform::command(executable);
    command
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .envs(&environment.variables)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    crate::service::lower_child_priority(&mut command);
    // In a group, so that what it started ends with it, as a launcher on Windows leaves its program running.
    let (mut child, _group) = crate::platform::spawn_group(&mut command)?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow::anyhow!("no stdout"))?;
    let input: String = requests.iter().map(|request| format!("{request}\n")).collect();
    stdin.write_all(input.as_bytes()).await?;
    let awaited: Vec<&str> =
        requests.iter().filter_map(|request| request["id"].as_str().or(request["request_id"].as_str())).collect();
    let mut answers = Answers::new();
    let gather = async {
        let mut lines = BufReader::new(stdout).lines();
        while answers.len() < awaited.len() {
            let Some(line) = lines.next_line().await? else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            answers.extend(answer(&message));
        }
        anyhow::Ok(())
    };
    match tokio::time::timeout(ANSWER_WITHIN, gather).await {
        Ok(gathered) => gathered?,
        Err(_) => {
            for id in awaited {
                answers.entry(id.to_string()).or_insert_with(|| Err("It didn't answer in time.".to_string()));
            }
        }
    }
    drop(stdin);
    Ok(answers)
}
