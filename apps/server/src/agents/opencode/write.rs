//! Asking one of the account's models for a short piece of text, in a session of its own that is
//! deleted once it has answered.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::server::{Lease, Server, refusal};
use super::{MESSAGE, model_id, model_ref, usage};
use crate::agents::ModelUsage;
use crate::agents::environment::Environment;

const ANSWERS_WITHIN: Duration = Duration::from_secs(180);
/// How long what a session told before it was seen to rest may take to come.
const LAST_EVENTS_WITHIN: Duration = Duration::from_secs(1);
const NO_TOOLS: &str = "Tools are not available while generating text.";

/// What the model answers to `prompt` in `folder`, and what that took.
pub async fn text(
    environment: &Environment,
    folder: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: &str,
) -> anyhow::Result<(String, Vec<ModelUsage>)> {
    let server = environment.opencode.lease(environment).await?;
    let folder = folder.to_string_lossy();
    server.settings_read(&super::location(&folder)).await?;
    let mut session = json!({
        "location": {"directory": folder},
        "agent": super::AGENT,
        "title": "Motile",
        "permissions": rules(),
    });
    if let Some(model) = model.and_then(|model| model_ref(model, effort)) {
        session["model"] = model;
    }
    let created = server.post("/api/session", &session).await?;
    let id = created["data"]["id"].as_str().context("OpenCode started no session.")?.to_string();
    let session = Session { server, id };
    let answered = tokio::time::timeout(ANSWERS_WITHIN, answer(&session.server, &session.id, prompt)).await;
    answered.context("OpenCode took too long to answer.")?
}

/// A session deleted once what it was for is over, however that ended.
struct Session {
    server: Lease,
    id: String,
}

impl Drop for Session {
    fn drop(&mut self) {
        let (server, path) = (self.server.clone_server(), format!("/api/session/{}", self.id));
        tokio::spawn(async move {
            let _ = server.ask(Method::DELETE, &path, None).await;
        });
    }
}

/// Every tool asks, and is refused: the free models take no request without the tools that read and
/// run commands. Those that never ask are left out.
fn rules() -> Value {
    let rule = |action: &str, effect: &str| json!({"action": action, "resource": "*", "effect": effect});
    json!([
        rule("*", "ask"),
        rule("opencode_session_*", "deny"),
        rule("automation_*", "deny"),
        rule("question", "deny"),
    ])
}

async fn answer(server: &Arc<Server>, session: &str, prompt: &str) -> anyhow::Result<(String, Vec<ModelUsage>)> {
    let (lines, mut events) = mpsc::unbounded_channel();
    let thread = server.attach(lines, HashMap::new());
    let _attached = Attached { server, thread };
    server.follow(thread, session).await?;
    let id = format!("{MESSAGE}{}", uuid::Uuid::new_v4());
    server.post(&format!("/api/session/{session}/prompt"), &json!({"id": id, "text": prompt})).await?;
    let mut texts: Vec<String> = Vec::new();
    let mut spent: Vec<ModelUsage> = Vec::new();
    let mut writes = String::new();
    let mut rests = false;
    loop {
        let line = match rests {
            true => tokio::time::timeout(LAST_EVENTS_WITHIN, events.recv()).await.ok().flatten(),
            false => events.recv().await,
        };
        let Some(line) = line else { break };
        let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(why) = event["gone"].as_str() {
            bail!("{why}");
        }
        // Its end, or a tool that waits to be refused, may have been missed while the events were cut.
        if event["resynced"] == true {
            rests = server.get("/api/session/active").await?.get(session).is_none();
            let waiting = server.get(&format!("/api/session/{session}/permission")).await?;
            for asked in waiting.as_array().into_iter().flatten() {
                refuse(server, session, asked).await?;
            }
        }
        let data = &event["data"];
        match event["type"].as_str().unwrap_or_default() {
            "session.step.started" => writes = model_id(&data["model"]).unwrap_or_default(),
            "session.step.ended" | "session.step.failed" => spent.extend(usage(&writes, data)),
            "session.text.ended" => texts.push(data["text"].as_str().unwrap_or_default().to_string()),
            "permission.asked" => refuse(server, session, data).await?,
            "session.execution.succeeded" => return Ok((texts.join("\n"), spent)),
            "session.execution.failed" => {
                bail!("{}", data["error"]["message"].as_str().unwrap_or("OpenCode couldn't write the text."))
            }
            "session.execution.interrupted" => bail!("OpenCode was stopped before it was done."),
            _ => {}
        }
    }
    anyhow::ensure!(rests, "OpenCode stopped.");
    anyhow::ensure!(!texts.is_empty(), "OpenCode's answer was lost.");
    Ok((texts.join("\n"), spent))
}

async fn refuse(server: &Server, session: &str, asked: &Value) -> anyhow::Result<()> {
    let path = format!("/api/session/{session}/permission/{}/reply", asked["id"].as_str().unwrap_or_default());
    let refused = json!({"decision": "reject", "message": NO_TOOLS});
    let (status, answer) = server.ask(Method::POST, &path, Some(&refused)).await?;
    // Refusing one call refuses the others of its message, which are gone then.
    if status >= 400 && status != 404 {
        bail!("{}", refusal(status, &answer));
    }
    Ok(())
}

struct Attached<'a> {
    server: &'a Server,
    thread: u64,
}

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        self.server.detach(self.thread);
    }
}
