//! What a thread's link says, read into events: the answers that ready the thread's session, then
//! what the session and its subagents do. It answers with the requests that come next.

use std::collections::{BTreeMap, HashMap, HashSet};

use motile_protocol::wire::{Access, Approval, QUESTION_TOOL, Subagent, ToolStatus, TurnSummary};
use serde_json::{Value, json};

use super::link::{Command, Request};
use super::tools::{self, McpServers, has_driver_first, shows_all};
use super::{FORM, MESSAGE, Next, PERMISSION, location, model_id, model_ref, query};
use crate::agents::{AgentEvent, Background, COMPACT, Turn};
use crate::forks::ForkAt;

const CANT_BE_SHOWN: &str = "The user can't be shown this form. Continue without it, or ask them in your reply.";
const SIGN_IN_AGAIN: &str = "OpenCode isn't signed in to this model's provider. Sign in to it again.";
/// How often what runs in the background is looked at once the turn has ended.
const LOOKS_EVERY_MS: u64 = 3000;
/// How often it is while something is about to change, and how many times at most.
const SETTLES_EVERY_MS: u64 = 200;
const SETTLES_AT_MOST: u32 = 25;

pub struct Parser {
    folder: String,
    /// The session the turn goes on from, and whether in a session of its own.
    resumes: Option<String>,
    fork: Option<ForkAt>,
    prompt: Next,
    /// The messages the prompt repeats, which the session may still have unread.
    repeated: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    access: Access,
    instructions: String,
    attachments: String,
    mcp: McpServers,
    uses_screen: bool,

    /// The folder's models by id: their context windows and variants.
    models: HashMap<String, Value>,
    /// The folders OpenCode's own agent may use without asking.
    kept_rules: Vec<Value>,
    root: Option<String>,
    /// The prompts that wait until the session is readied for them, and how much of that has still
    /// to be answered. Once some of it is refused they are never sent.
    unsent: Vec<Next>,
    readying: usize,
    accepted: bool,
    ended: bool,
    /// Nothing of the next turn has come yet.
    between: bool,
    /// How the turn ended, held until what it was given meanwhile has been read.
    ending: Option<Ending>,
    settles: u32,
    context_used: Option<u64>,
    /// The model OpenCode chose for a thread that names none, once told.
    chosen_model: Option<String>,
    /// The model of each message the sessions write.
    writing: HashMap<String, String>,
    tools: HashMap<String, (String, Value)>,
    /// The thinking under way, by its row's id. It is said to end only after what follows it began.
    thought: Option<(String, String)>,
    /// The texts and thoughts that are whole. After the stream was cut, pieces of one can come once
    /// more.
    whole: HashSet<String>,
    subagents: BTreeMap<String, Child>,
    waiting: Vec<Approval>,
    /// The approvals that waited when a look was asked for after events may have been missed.
    reconciles: Option<HashSet<String>>,
    /// What was answered since, which what was asked before the answer may still list.
    answered_since: HashSet<String>,
    background: Background,
}

#[derive(Default)]
struct Ending {
    summary: TurnSummary,
    said: Option<String>,
    before: Vec<AgentEvent>,
}

/// A subagent's session.
#[derive(Default)]
struct Child {
    /// The call that started it, once known, or last brought it back.
    tool: Option<String>,
    /// What it did before the call was known.
    held: Vec<AgentEvent>,
    said: Option<String>,
    status: Option<ToolStatus>,
    /// How its last run ended, in the words its job would have.
    ended: Option<&'static str>,
    tokens: u64,
    tool_uses: u64,
    cost_usd: Option<f64>,
}

impl Parser {
    pub fn new(turn: &Turn, folder: &str, prompt: &str, prompt_id: &str) -> Self {
        Self {
            folder: folder.to_string(),
            resumes: turn.session_id.map(String::from),
            fork: turn.fork.cloned(),
            prompt: Next {
                prompt: turn.handoff.map_or_else(|| prompt.to_string(), |handoff| handoff.inline(prompt)),
                id: prompt_id.to_string(),
                skills: turn.skills.to_vec(),
                settings: None,
            },
            repeated: turn.repeated.to_vec(),
            model: turn.model.map(String::from),
            effort: turn.effort.map(String::from),
            access: turn.access,
            instructions: crate::agents::instructions(turn),
            attachments: turn.attachments_folder.replace('\\', "/"),
            mcp: McpServers::of(turn.mcp, turn.thread_id),
            uses_screen: turn.uses_screen,
            models: HashMap::new(),
            kept_rules: vec![],
            root: None,
            unsent: vec![],
            readying: 0,
            accepted: false,
            ended: false,
            between: true,
            ending: None,
            settles: 0,
            context_used: None,
            chosen_model: None,
            writing: HashMap::new(),
            tools: HashMap::new(),
            thought: None,
            whole: HashSet::new(),
            subagents: BTreeMap::new(),
            waiting: vec![],
            reconciles: None,
            answered_since: HashSet::new(),
            background: Background::default(),
        }
    }

    pub fn parse(&mut self, line: &str) -> Vec<AgentEvent> {
        let Ok(mut line) = serde_json::from_str::<Value>(line) else { return vec![] };
        if let Some(id) = line["answer"].as_str() {
            let (id, status) = (id.to_string(), line["status"].as_u64().unwrap_or_default());
            return self.answered(&id, status, &line["body"]);
        }
        if let Some(kind) = line["type"].as_str().map(String::from) {
            return self.happened(&kind, &line["data"]);
        }
        if line["check"].is_object() {
            return self.checked(&line["check"].take());
        }
        if line["next"].is_object() {
            return self.next_prompt(&line["next"].take());
        }
        if let Some(why) = line["gone"].as_str() {
            return self.gone(why);
        }
        if line["resynced"] == true {
            self.answered_since.clear();
            self.reconciles = Some(self.waiting.iter().map(|approval| approval.id.clone()).collect());
            return self.look(0).into_iter().collect();
        }
        if line["stopped"] == true {
            return self.stopped();
        }
        vec![]
    }

    fn answered(&mut self, id: &str, status: u64, body: &Value) -> Vec<AgentEvent> {
        let refused = !(200..300).contains(&status);
        let data = &body["data"];
        match id {
            "hello" if refused => failed(status, body),
            "hello" => vec![write(&[
                Command::AtEnd { requests: self.mcp.removed(&self.folder) },
                Command::Ask { requests: self.opening_requests() },
                Command::Ask { requests: self.folder_requests() },
            ])],
            "models" => {
                let models = data.as_array().map(Vec::as_slice).unwrap_or_default();
                self.models = models.iter().filter_map(|model| Some((model_id(model)?, model.clone()))).collect();
                vec![]
            }
            "agents" => {
                self.kept_rules = kept_rules(data);
                let requests = self.driver_request().into_iter().chain([self.session_request()]).collect();
                vec![write(&[Command::Ask { requests }])]
            }
            "session" if status == 404 && self.resumes.is_some() => vec![AgentEvent::SessionMissing],
            // A thread that never got to say anything has nothing to go on from.
            "session" if refused && body["kind"] == "empty_session" => vec![AgentEvent::SessionMissing],
            "session" if refused => failed(status, body),
            "session" => self.session_found(data),
            // Nothing runs with more access, in another folder or on another model than it is to.
            "rules" | "folder" | "model" if refused => failed(status, body),
            "rules" | "folder" | "model" => self.readied(),
            "instructions" => {
                if refused {
                    tracing::warn!("OpenCode took no instructions: {}", super::server::refusal(status as u16, body));
                }
                self.readied().into_iter().chain([AgentEvent::Thinking { active: true }]).collect()
            }
            // An answer that comes after the next step has said it already is out of date.
            "context" if !refused && self.context_used.is_none() => {
                let context_used = data["estimatedTotal"].as_u64();
                vec![AgentEvent::Usage { spent: vec![], context_window: None, context_used }]
            }
            "prompt" if status == 404 && !self.accepted => vec![AgentEvent::SessionMissing],
            "prompt" if refused => failed(status, body),
            _ if refused && id.starts_with(super::ANSWER) => {
                self.answer_refused(&id[super::ANSWER.len()..], status, body)
            }
            _ if refused && status != 404 => {
                tracing::warn!("OpenCode refused {id}: {}", super::server::refusal(status as u16, body));
                vec![]
            }
            _ => vec![],
        }
    }

    /// Adds the thread's MCP servers and waits for the plugins, which OpenCode lists once it has read
    /// the settings of a folder it opens. Its models and agents are only some of them until then.
    fn opening_requests(&self) -> Vec<Request> {
        let plugins = Request::new("plugins", "GET", format!("/api/plugin?{}", location(&self.folder))).filled();
        self.mcp.added(&self.folder).into_iter().chain([plugins]).collect()
    }

    fn folder_requests(&self) -> Vec<Request> {
        let at = location(&self.folder);
        vec![
            Request::new("models", "GET", format!("/api/model?{at}")),
            Request::new("agents", "GET", format!("/api/agent?{at}")),
        ]
    }

    /// Adds the computer use driver to a session that has asked for it, or that can't get it later.
    fn driver_request(&self) -> Option<Request> {
        let model = self.model.as_deref().and_then(|model| self.models.get(model));
        let wanted = self.uses_screen || model.is_some_and(|model| has_driver_first(&model["limit"]));
        self.mcp.driver_added(&self.folder).filter(|_| wanted)
    }

    fn session_request(&self) -> Request {
        match (&self.resumes, &self.fork) {
            (Some(session), Some(at)) => {
                let up_to = match at {
                    ForkAt::Before(message) => json!({ "before": message }),
                    ForkAt::Latest | ForkAt::Through(_) => json!({}),
                };
                Request::new("session", "POST", format!("/api/session/{session}/fork")).with(up_to)
            }
            (Some(session), None) => Request::new("session", "GET", format!("/api/session/{session}")),
            (None, _) => {
                let title: String = self.prompt.prompt.lines().next().unwrap_or_default().chars().take(80).collect();
                let mut session = json!({
                    "location": {"directory": self.folder},
                    "agent": super::AGENT,
                    // Without one OpenCode has a model write it.
                    "title": if title.is_empty() { "Motile".to_string() } else { title },
                    "permissions": self.rules(),
                });
                if let Some(model) = self.wanted_model() {
                    session["model"] = model;
                }
                Request::new("session", "POST", "/api/session").with(session)
            }
        }
    }

    fn rules(&self) -> Vec<Value> {
        self.mcp.rules(self.access, &self.kept_rules, &self.attachments)
    }

    /// The thread's model with its effort, when the model has it.
    fn wanted_model(&self) -> Option<Value> {
        let id = self.model.as_deref()?;
        let variants = self.models.get(id).and_then(|model| model["variants"].as_array());
        let offered = |effort: &&str| variants.is_none_or(|all| all.iter().any(|variant| variant["id"] == *effort));
        model_ref(id, self.effort.as_deref().filter(offered))
    }

    fn session_found(&mut self, session: &Value) -> Vec<AgentEvent> {
        let Some(id) = session["id"].as_str().map(String::from) else {
            return vec![AgentEvent::Failed { message: "OpenCode started no session.".to_string() }];
        };
        self.root = Some(id.clone());
        let mut readies = Vec::new();
        if self.resumes.is_some() {
            let moved = session["location"]["directory"].as_str() != Some(self.folder.as_str());
            if moved {
                let request = Request::new("folder", "POST", format!("/api/session/{id}/move"));
                readies.push(ask(request.with(json!({ "directory": self.folder }))));
            }
            // A session has the rules of the one it goes on from, whose tools are another thread's.
            readies.push(Command::Allow { session: id.clone(), rules: self.rules() });
            readies.extend(self.model_request(&id, &session["model"]).map(ask));
        }
        let instructions = format!("/api/experimental/session/{id}/instructions/entries/motile");
        readies
            .push(ask(Request::new("instructions", "PUT", instructions).with(json!({ "value": self.instructions }))));
        self.readying = readies.len();
        let unread = self.repeated.iter().map(|message| {
            ask(Request::new("unread", "DELETE", format!("/api/session/{id}/inbox/{MESSAGE}{message}")))
        });
        let commands: Vec<Command> =
            std::iter::once(Command::Follow { session: id.clone() }).chain(unread).chain(readies).collect();
        // What a turn that was cut off was given and never read is still there, and read with it.
        self.unsent.insert(0, std::mem::take(&mut self.prompt));
        let model = self.model.clone().or_else(|| model_id(&json!(session["model"])));
        vec![AgentEvent::Session { id, model }, write(&commands)]
    }

    /// One more thing the prompts waited for is done.
    fn readied(&mut self) -> Vec<AgentEvent> {
        self.readying = self.readying.saturating_sub(1);
        self.send_prompts()
    }

    fn send_prompts(&mut self) -> Vec<AgentEvent> {
        let Some(session) = self.root.as_deref().filter(|_| self.readying == 0) else { return vec![] };
        let prompts = self.unsent.drain(..).map(|next| ask(prompt_request(session, &next)));
        let prompts: Vec<Command> = prompts.collect();
        if prompts.is_empty() { vec![] } else { vec![write(&prompts)] }
    }

    /// The agent still waits for an answer that didn't reach it, so the user is asked again.
    fn answer_refused(&mut self, key: &str, status: u64, body: &Value) -> Vec<AgentEvent> {
        tracing::warn!("OpenCode took no answer: {}", super::server::refusal(status as u16, body));
        if status == 404 {
            return self.withdrawn(key);
        }
        let waits = self.waiting.iter().filter(|approval| key_of(&approval.id) == key);
        waits.cloned().map(AgentEvent::Approval).collect()
    }

    /// Switches the session's model when it runs another.
    fn model_request(&self, session: &str, now: &Value) -> Option<Request> {
        let wanted = self.wanted_model()?;
        let variant =
            |model: &Value| model["variant"].as_str().filter(|variant| *variant != "default").map(String::from);
        let same =
            now["id"] == wanted["id"] && now["providerID"] == wanted["providerID"] && variant(now) == variant(&wanted);
        let request = Request::new("model", "POST", format!("/api/session/{session}/model"));
        (!same).then(|| request.with(json!({ "model": wanted })))
    }

    /// A message for the turn that runs, or for the session's next one: that comes with the
    /// thread's settings, which may have changed.
    fn next_prompt(&mut self, next: &Value) -> Vec<AgentEvent> {
        let Ok(mut next) = serde_json::from_value::<Next>(next.clone()) else { return vec![] };
        let settings = next.settings.take();
        self.unsent.push(next);
        let (Some(session), Some(settings)) = (self.root.clone(), settings) else { return self.send_prompts() };
        let mut readies = Vec::new();
        let model_changed = self.model != settings.model || self.effort != settings.effort;
        (self.model, self.effort) = (settings.model, settings.effort);
        let switched = model_changed.then(|| self.model_request(&session, &Value::Null)).flatten();
        let told = switched.is_some().then(|| AgentEvent::Session { id: session.clone(), model: self.model.clone() });
        readies.extend(switched.map(ask));
        if std::mem::replace(&mut self.access, settings.access) != self.access {
            readies.push(Command::Allow { session, rules: self.rules() });
        }
        if readies.is_empty() {
            return self.send_prompts();
        }
        self.readying += readies.len();
        told.into_iter().chain([write(&readies)]).collect()
    }

    /// Asks what still runs, after a while.
    fn look(&self, after_ms: u64) -> Option<AgentEvent> {
        let session = self.root.clone()?;
        Some(write(&[Command::Check { session, after_ms }]))
    }

    fn happened(&mut self, kind: &str, data: &Value) -> Vec<AgentEvent> {
        let session = data["sessionID"].as_str().or_else(|| data["form"]["sessionID"].as_str());
        match kind {
            "permission.asked" => return self.asked(permission(data, self)),
            "permission.replied" => return self.withdrawn(&approval_id(PERMISSION, data, "requestID")),
            "form.created" => return self.form_asked(&data["form"]),
            "form.replied" | "form.cancelled" => return self.withdrawn(&form_key(data)),
            "experimental.job.updated" => return self.job_changed(&data["info"]),
            _ => {}
        }
        let Some(session) = session else { return vec![] };
        match self.root.as_deref() == Some(session) {
            true => self.root_did(kind, data),
            false => self.child_did(session, kind, data),
        }
    }

    fn root_did(&mut self, kind: &str, data: &Value) -> Vec<AgentEvent> {
        match kind {
            "session.inbox.delivered" => self.taken(&data["inboxID"]),
            "session.execution.started" => {
                self.ending = None;
                self.settles = 0;
                match std::mem::take(&mut self.ended) {
                    true => vec![AgentEvent::Woke, AgentEvent::Thinking { active: true }],
                    false => vec![AgentEvent::Thinking { active: true }],
                }
            }
            "session.execution.succeeded" => self.ends(Ending::default()),
            "session.execution.interrupted" => {
                let by_the_user = data["reason"] == "user" || data["reason"] == "superseded";
                let summary = TurnSummary { stopped: by_the_user, is_error: !by_the_user, ..Default::default() };
                let said = (!by_the_user).then(|| "OpenCode was stopped before it was done.".to_string());
                self.ends(Ending { summary, said, before: vec![] })
            }
            "session.execution.failed" => self.ends(failure(&data["error"])),
            "session.deleted" => vec![AgentEvent::Failed { message: "The session was deleted in OpenCode.".into() }],
            "session.step.started" => {
                let mut events: Vec<AgentEvent> = self.began("").into_iter().collect();
                events.push(AgentEvent::Thinking { active: true });
                let model = self.step_started(data);
                events.extend(model.as_deref().and_then(|model| self.chose(model)));
                events.extend(model.and_then(|model| {
                    let window = self.models.get(&model)?["limit"]["context"].as_u64();
                    window.map(|window| AgentEvent::Usage {
                        spent: vec![],
                        context_window: Some(window),
                        context_used: None,
                    })
                }));
                events
            }
            "session.step.ended" | "session.step.failed" => {
                let used = context_of(&data["tokens"]);
                self.context_used = used.or(self.context_used);
                self.spent(data, used).into_iter().collect()
            }
            "session.compaction.started" => {
                let mut events = self.taken(&data["inputID"]);
                events.push(AgentEvent::Compacting { active: true });
                events
            }
            "session.compaction.ended" => {
                let before = self.context_used.take();
                let spent = self.compaction_spent(data);
                let done = [AgentEvent::Compacting { active: false }, AgentEvent::Compacted { before, after: None }];
                done.into_iter().chain(spent).chain(self.context_asked()).collect()
            }
            "session.compaction.failed" => {
                let spent = self.compaction_spent(data);
                let error = &data["error"];
                let told = data["reason"] == "manual" && error["type"] != "aborted";
                let message = format!("OpenCode couldn't compact its context. {}", text(&error["message"]));
                let trouble = told.then(|| AgentEvent::Trouble { message: message.trim_end().to_string() });
                std::iter::once(AgentEvent::Compacting { active: false }).chain(spent).chain(trouble).collect()
            }
            "session.reasoning.delta" if self.whole.contains(&block(data, "reasoning")) => vec![],
            "session.text.delta" if self.whole.contains(&block(data, "text")) => vec![],
            "session.reasoning.delta" => {
                let id = block(data, "reasoning");
                let thought = self.thought.take().filter(|(thinking, _)| *thinking == id);
                let mut thought = thought.unwrap_or((id, String::new()));
                thought.1.push_str(text(&data["delta"]));
                self.thought = Some(thought);
                vec![]
            }
            "session.text.ended" => {
                self.whole.insert(block(data, "text"));
                self.did(kind, data)
            }
            "session.reasoning.ended" => {
                self.thought = None;
                self.whole.insert(block(data, "reasoning"));
                self.did(kind, data)
            }
            "session.text.started" => {
                let started = AgentEvent::TextStarted { id: block(data, "text") };
                self.thought_first().into_iter().chain([started]).collect()
            }
            "session.text.delta" => {
                let text = data["delta"].as_str().unwrap_or_default().to_string();
                vec![AgentEvent::TextDelta { id: block(data, "text"), text }]
            }
            "session.tool.input.started" => {
                self.names_tool(data);
                let name = self.mcp.shown(text(&data["name"]), &Value::Null, &self.folder).0;
                let started = AgentEvent::ToolStarted { id: call(data), name };
                self.thought_first().into_iter().chain([started]).collect()
            }
            _ => self.did(kind, data),
        }
    }

    /// The thinking so far, which takes its place before what it led to.
    fn thought_first(&mut self) -> Option<AgentEvent> {
        let (id, text) = self.thought.take().filter(|(_, text)| !text.trim().is_empty())?;
        Some(AgentEvent::ThinkingText { id, text })
    }

    /// What the thread's own session and its subagents' tell alike.
    fn did(&mut self, kind: &str, data: &Value) -> Vec<AgentEvent> {
        match kind {
            "session.text.ended" => {
                vec![AgentEvent::Text { id: block(data, "text"), text: said(data) }]
            }
            "session.reasoning.ended" if !said(data).trim().is_empty() => {
                vec![AgentEvent::ThinkingText { id: block(data, "reasoning"), text: said(data) }]
            }
            "session.tool.called" => self.tool_called(data),
            "session.tool.progress" => self.names_child(data),
            "session.tool.success" => self.tool_ended(data, false),
            "session.tool.failed" => self.tool_ended(data, true),
            _ => vec![],
        }
    }

    /// What calls a tool says its name only as its input starts.
    fn names_tool(&mut self, data: &Value) {
        self.tools.insert(call(data), (text(&data["name"]).to_string(), Value::Null));
    }

    fn tool_called(&mut self, data: &Value) -> Vec<AgentEvent> {
        let id = call(data);
        let called = self.tools.get(&id).map(|(name, _)| name.clone());
        let Some(name) = data["name"].as_str().map(String::from).or(called) else { return vec![] };
        let (shown, input) = self.mcp.shown(&name, &data["input"], &self.folder);
        self.tools.insert(id.clone(), (name, data["input"].clone()));
        vec![
            AgentEvent::Thinking { active: false },
            AgentEvent::ToolInput { id, name: shown, input: input.to_string() },
        ]
    }

    fn tool_ended(&mut self, data: &Value, is_error: bool) -> Vec<AgentEvent> {
        let id = call(data);
        let mut events = self.names_child(data);
        let (mut output, images) = tools::output(data);
        // Of a subagent that still works it only says so, to the agent.
        if data["metadata"]["sessionID"].is_string() && data["metadata"]["status"] == "running" {
            output.clear();
        }
        if let Some(code) = data["metadata"]["exit"].as_i64() {
            events.push(AgentEvent::ToolExit { id: id.clone(), code: code as i32 });
        }
        events.push(AgentEvent::ToolResult { id: id.clone(), output, is_error });
        if !images.is_empty() {
            events.push(AgentEvent::ToolImages { id, images });
        }
        events
    }

    /// A call that started a subagent, or gave one more to do, names its session. What that did
    /// before is told now.
    fn names_child(&mut self, data: &Value) -> Vec<AgentEvent> {
        let id = call(data);
        let Some(session) = data["metadata"]["sessionID"].as_str() else { return vec![] };
        let Some((_, input)) = self.tools.get(&id).filter(|(name, _)| name == "subagent") else { return vec![] };
        let kind = input["agent"].as_str().map(String::from);
        let child = self.subagents.entry(session.to_string()).or_default();
        if child.tool.as_ref() == Some(&id) {
            return vec![];
        }
        // More to do for one that still works joins its run, which the new call shows from here on.
        let works = matches!(child.status, None | Some(ToolStatus::Running));
        let before = child.tool.replace(id.clone()).filter(|_| works);
        let joined = before.map(|tool_id| AgentEvent::Task { tool_id, agent: child.shown(ToolStatus::Succeeded) });
        // One that had ended works again, before its job says so.
        if !works && data["metadata"]["status"] == "running" {
            child.status = Some(ToolStatus::Running);
        }
        let status = child.status.unwrap_or(ToolStatus::Running);
        let started = AgentEvent::Task { tool_id: id.clone(), agent: Subagent { kind, ..child.shown(status) } };
        let held = std::mem::take(&mut child.held);
        let told = held.into_iter().map(|event| AgentEvent::Sub { parent: id.clone(), event: Box::new(event) });
        joined.into_iter().chain([started]).chain(told).collect()
    }

    fn child_did(&mut self, session: &str, kind: &str, data: &Value) -> Vec<AgentEvent> {
        self.subagents.entry(session.to_string()).or_default();
        if kind == "session.tool.input.started" {
            self.names_tool(data);
        }
        let mut events: Vec<AgentEvent> = match kind {
            "session.step.started" => {
                self.step_started(data);
                vec![]
            }
            "session.step.ended" | "session.step.failed" => self.spent(data, None).into_iter().collect(),
            "session.compaction.ended" | "session.compaction.failed" => {
                self.compaction_spent(data).into_iter().collect()
            }
            _ => vec![],
        };
        let did = self.did(kind, data);
        let Some(child) = self.subagents.get_mut(session) else { return events };
        match kind {
            "session.step.ended" | "session.step.failed" => {
                child.tokens += total(&data["tokens"]);
                child.cost_usd = data["cost"].as_f64().map(|cost| cost + child.cost_usd.unwrap_or_default());
            }
            "session.tool.called" => child.tool_uses += 1,
            "session.text.ended" => child.said = Some(said(data)).filter(|said| !said.is_empty()),
            "session.execution.started" => (child.said, child.ended) = (None, None),
            "session.execution.failed" => child.ended = Some("error"),
            "session.execution.interrupted" => child.ended = Some("cancelled"),
            _ => {}
        }
        for event in did {
            // A subagent of a subagent has a row of its own, which is changed as it is.
            match (&child.tool, event) {
                (_, AgentEvent::Task { tool_id, agent }) => events.push(AgentEvent::Task { tool_id, agent }),
                (_, event @ AgentEvent::Sub { .. }) => events.push(event),
                (Some(tool), event) => {
                    events.push(AgentEvent::Sub { parent: tool.clone(), event: Box::new(event) });
                }
                (None, event) => child.held.push(event),
            }
        }
        if let Some(tool) = child.tool.as_ref().filter(|_| kind == "session.tool.called") {
            events.push(AgentEvent::Task { tool_id: tool.clone(), agent: child.shown(ToolStatus::Running) });
        }
        events
    }

    /// Something that runs in the background started or ended. A subagent's call shows how it
    /// does; what the agent is told of it, and does then, comes after.
    fn job_changed(&mut self, job: &Value) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        if let Some(session) = job["childSessionID"].as_str() {
            let child = self.subagents.entry(session.to_string()).or_default();
            let status = match job["status"].as_str() {
                Some("running") => ToolStatus::Running,
                Some("completed") => ToolStatus::Succeeded,
                _ => ToolStatus::Failed,
            };
            child.status = Some(status);
            let time = &job["time"];
            let duration_ms =
                time["completed"].as_u64().zip(time["started"].as_u64()).map(|(to, from)| to - from.min(to));
            let result = child.said.clone().filter(|_| status != ToolStatus::Running);
            let stopped = job["status"] == "cancelled";
            let agent = Subagent { duration_ms, result, stopped, ..child.shown(status) };
            events.extend(child.tool.clone().map(|tool_id| AgentEvent::Task { tool_id, agent }));
        }
        if self.ended {
            events.extend(self.look(0));
        }
        events
    }

    /// The session has read what it was given.
    fn taken(&mut self, id: &Value) -> Vec<AgentEvent> {
        let Some(id) = id.as_str().and_then(|id| id.strip_prefix(MESSAGE)) else { return vec![] };
        self.accepted = true;
        let taken = AgentEvent::Taken { id: id.to_string() };
        self.began(&format!("{MESSAGE}{id}")).into_iter().chain([taken]).collect()
    }

    fn began(&mut self, id: &str) -> Option<AgentEvent> {
        std::mem::take(&mut self.between).then(|| AgentEvent::Began { id: id.to_string() })
    }

    fn ends(&mut self, ending: Ending) -> Vec<AgentEvent> {
        if self.ended {
            return vec![];
        }
        self.ending = Some(ending);
        self.settles = 0;
        self.look(0).into_iter().collect()
    }

    /// What the sessions do now. A turn has only ended once its session rests with nothing left to
    /// read, as a message or a subagent's report that came as it ended goes on with it.
    fn checked(&mut self, found: &Value) -> Vec<AgentEvent> {
        let mut events = self.reconcile(found);
        if !found["error"].is_null() {
            self.settles += 1;
            if self.settles < SETTLES_AT_MOST {
                events.extend(self.look(SETTLES_EVERY_MS));
                return events;
            }
        }
        let list = |key: &str| found[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let working = list("active").iter().any(|session| session.as_str() == self.root.as_deref());
        let unread = !list("inbox").is_empty();
        let running = |kinds: &[&str]| {
            let runs = |job: &&Value| {
                job["status"] == "running" && job["kind"].as_str().is_some_and(|kind| kinds.contains(&kind))
            };
            list("jobs").iter().filter(runs).count()
        };
        let background =
            Background { watches: running(&["shell", "codemode"]), agents: running(&["subagent", "image", "video"]) };
        // What ended and is still listed hasn't been told to the agent yet.
        let untold = list("jobs").iter().any(|job| job["status"] != "running");
        let moving = working || unread || (background.is_empty() && untold);
        if !self.ended && self.ending.is_none() {
            // Its end was missed with the stream.
            if self.accepted && !moving && self.reconciles.is_none() && found["error"].is_null() && self.root.is_some()
            {
                self.ending = Some(Ending::default());
                events.extend(self.look(SETTLES_EVERY_MS));
            }
            return events;
        }
        if moving && self.settles < SETTLES_AT_MOST {
            self.settles += 1;
            events.extend(self.look(SETTLES_EVERY_MS));
            return events;
        }
        self.settles = 0;
        if background != self.background || self.ending.is_some() {
            self.background = background;
            events.push(AgentEvent::Background(background));
        }
        if let Some(ending) = self.ending.take() {
            self.ended = true;
            self.between = true;
            events.extend(ending.before);
            let Ending { summary, said: result_text, .. } = ending;
            events.push(AgentEvent::Completed { summary, result_text, preempted: false });
            // What a subagent asks still waits once the turn has ended.
            events.extend(self.waiting.iter().cloned().map(AgentEvent::Approval));
        }
        if !background.is_empty() {
            events.extend(self.look(LOOKS_EVERY_MS));
        }
        events
    }

    /// Brings what waits for the user up to date after events may have been missed.
    fn reconcile(&mut self, found: &Value) -> Vec<AgentEvent> {
        let Some(waited) = self.reconciles.take() else { return vec![] };
        let list = |key: &str| found[key].as_array().cloned().unwrap_or_default();
        if !found["error"].is_null() {
            self.reconciles = Some(waited);
            return vec![];
        }
        let mut events = Vec::new();
        let mut still = HashSet::new();
        let answered = std::mem::take(&mut self.answered_since);
        for asked in list("permissions") {
            let approval = permission(&asked, self);
            if answered.contains(&key_of(&approval.id)) {
                continue;
            }
            still.insert(approval.id.clone());
            events.extend(self.asked(approval));
        }
        for form in list("forms").iter().filter(|form| !answered.contains(&form_key(form))) {
            still.insert(form_key(form));
            events.extend(self.form_asked(form));
        }
        for id in waited.iter().filter(|id| !still.contains(&key_of(id))) {
            events.extend(self.withdrawn(&key_of(id)));
        }
        events.extend(self.agents_that_ended(&list("jobs")));
        events
    }

    /// Says how the subagents ended that ended while events were missed. One is no longer listed
    /// once its parent has read its report, and then ended as its own events say.
    fn agents_that_ended(&mut self, jobs: &[Value]) -> Vec<AgentEvent> {
        let working = |child: &Child| child.tool.is_some() && matches!(child.status, None | Some(ToolStatus::Running));
        let shown = self.subagents.iter().filter(|(_, child)| working(child));
        let job_of = |(session, child): (&String, &Child)| {
            let listed = jobs.iter().find(|job| job["childSessionID"] == session.as_str()).cloned();
            listed.unwrap_or_else(|| json!({"childSessionID": session, "status": child.ended.unwrap_or("completed")}))
        };
        let ended: Vec<Value> = shown.map(job_of).filter(|job| job["status"] != "running").collect();
        ended.iter().flat_map(|job| self.job_changed(job)).collect()
    }

    fn asked(&mut self, approval: Approval) -> Vec<AgentEvent> {
        if self.waiting.iter().any(|waiting| key_of(&waiting.id) == key_of(&approval.id)) {
            return vec![];
        }
        self.waiting.push(approval.clone());
        vec![AgentEvent::Thinking { active: false }, AgentEvent::Approval(approval)]
    }

    fn withdrawn(&mut self, key: &str) -> Vec<AgentEvent> {
        if self.reconciles.is_some() {
            self.answered_since.insert(key.to_string());
        }
        let gone: Vec<Approval> = self.waiting.extract_if(.., |approval| key_of(&approval.id) == key).collect();
        gone.into_iter().map(|approval| AgentEvent::ApprovalWithdrawn { id: approval.id }).collect()
    }

    /// The questions the agent asks the user. Any other form, as one of an MCP server, is one no
    /// client can show, and is cancelled so that the turn goes on.
    fn form_asked(&mut self, form: &Value) -> Vec<AgentEvent> {
        let (Some(id), Some(session)) = (form["id"].as_str(), form["sessionID"].as_str()) else { return vec![] };
        let fields = form["fields"].as_array().map(Vec::as_slice).unwrap_or_default();
        let answerable = |field: &Value| {
            field["options"].is_array() && matches!(field["type"].as_str(), Some("string" | "multiselect"))
        };
        if form["metadata"]["kind"] != "question" || fields.is_empty() || !fields.iter().all(answerable) {
            let told = query("message", CANT_BE_SHOWN);
            let cancel = Request::new("cancelled", "DELETE", format!("/api/session/{session}/form/{id}?{told}"));
            return vec![write(&[ask(cancel)])];
        }
        let source = &form["metadata"]["tool"];
        let asked = self.tools.get(&format!("{}:{}", text(&source["messageID"]), text(&source["id"])));
        let input = asked
            .map(|(name, input)| self.mcp.shown(name, input, &self.folder).1)
            .filter(|input| input["questions"].as_array().is_some_and(|questions| questions.len() == fields.len()));
        let input = input.unwrap_or_else(|| {
            let question = |field: &Value| {
                let options = field["options"].as_array().map(Vec::as_slice).unwrap_or_default();
                let option = |option: &Value| json!({"label": option["label"], "description": option["description"]});
                json!({"question": field["description"], "header": field["title"],
                    "options": options.iter().map(option).collect::<Vec<_>>(),
                    "multiSelect": field["type"] == "multiselect"})
            };
            json!({ "questions": fields.iter().map(question).collect::<Vec<_>>() })
        });
        let fields: Vec<Value> = fields
            .iter()
            .map(|field| json!({"key": field["key"], "multiple": field["type"] == "multiselect"}))
            .collect();
        let id = format!("{FORM}{session}/{id}/{}", json!(fields));
        self.asked(Approval { id, tool_name: QUESTION_TOOL.to_string(), input: input.to_string() })
    }

    /// The model that writes the message of this step.
    fn step_started(&mut self, data: &Value) -> Option<String> {
        let model = model_id(&data["model"])?;
        self.writing.insert(text(&data["assistantMessageID"]).to_string(), model.clone());
        Some(model)
    }

    fn chose(&mut self, model: &str) -> Option<AgentEvent> {
        if self.model.is_some() || self.chosen_model.as_deref() == Some(model) {
            return None;
        }
        self.chosen_model = Some(model.to_string());
        Some(AgentEvent::Session { id: self.root.clone()?, model: self.chosen_model.clone() })
    }

    fn spent(&mut self, data: &Value, context_used: Option<u64>) -> Option<AgentEvent> {
        let model = self.writing.get(text(&data["assistantMessageID"])).cloned();
        usage(model.or_else(|| self.model.clone()), data, context_used)
    }

    /// Asks how much a compaction left, which it doesn't say itself.
    fn context_asked(&self) -> Option<AgentEvent> {
        let path = format!("/api/experimental/session/{}/context/usage?topItems=1", self.root.as_deref()?);
        Some(write(&[ask(Request::new("context", "GET", path))]))
    }

    fn compaction_spent(&self, data: &Value) -> Option<AgentEvent> {
        usage(model_id(&data["model"]).or_else(|| self.model.clone()), data, None)
    }

    fn gone(&mut self, why: &str) -> Vec<AgentEvent> {
        if self.ended {
            let mut events = self.stopped();
            events.push(AgentEvent::Trouble { message: why.to_string() });
            return events;
        }
        self.ended = true;
        vec![AgentEvent::Failed { message: why.to_string() }]
    }

    fn stopped(&mut self) -> Vec<AgentEvent> {
        let mut events: Vec<AgentEvent> = Vec::new();
        for child in self.subagents.values().filter(|child| child.status == Some(ToolStatus::Running)) {
            let agent = Subagent { stopped: true, ..child.shown(ToolStatus::Failed) };
            events.extend(child.tool.clone().map(|tool_id| AgentEvent::Task { tool_id, agent }));
        }
        let waited = std::mem::take(&mut self.waiting);
        events.extend(waited.into_iter().map(|approval| AgentEvent::ApprovalWithdrawn { id: approval.id }));
        self.background = Background::default();
        events.push(AgentEvent::Background(self.background));
        if !std::mem::replace(&mut self.ended, true) {
            let summary = TurnSummary { stopped: true, ..Default::default() };
            events.push(AgentEvent::Completed { summary, result_text: None, preempted: false });
        }
        events
    }
}

impl Child {
    fn shown(&self, status: ToolStatus) -> Subagent {
        Subagent {
            kind: None,
            status,
            progress: None,
            result: None,
            tokens: Some(self.tokens).filter(|tokens| *tokens > 0),
            tool_uses: Some(self.tool_uses).filter(|uses| *uses > 0),
            duration_ms: None,
            cost_usd: self.cost_usd.filter(|cost| *cost > 0.0),
            workflow: None,
            runs_on: None,
            waits: None,
            stopped: false,
            limited: false,
        }
    }
}

fn ask(request: Request) -> Command {
    Command::Ask { requests: vec![request] }
}

fn write(commands: &[Command]) -> AgentEvent {
    AgentEvent::Write(commands.iter().map(Command::line).collect())
}

fn failed(status: u64, body: &Value) -> Vec<AgentEvent> {
    vec![AgentEvent::Failed { message: super::server::refusal(status as u16, body) }]
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn said(data: &Value) -> String {
    text(&data["text"]).to_string()
}

/// The id of the row a tool call shows as. Some providers count their calls from zero in each
/// message.
fn call(data: &Value) -> String {
    format!("{}:{}", text(&data["assistantMessageID"]), text(&data["id"]))
}

fn block(data: &Value, kind: &str) -> String {
    format!("{}:{kind}:{}", text(&data["assistantMessageID"]), data["ordinal"])
}

fn prompt_request(session: &str, next: &Next) -> Request {
    let Next { prompt, id, skills, .. } = next;
    let id = format!("{MESSAGE}{id}");
    if prompt == COMPACT {
        return Request::new("prompt", "POST", format!("/api/session/{session}/compact")).with(json!({ "id": id }));
    }
    let mut body = json!({"id": id, "text": prompt});
    let named: Vec<&str> = motile_protocol::skills::mentions(prompt).into_iter().map(|(_, name)| name).collect();
    let started = skills.iter().filter(|skill| named.contains(&skill.name.as_str()));
    let started: Vec<Value> = started.map(|skill| json!({ "id": skill.name })).collect();
    if !started.is_empty() {
        body["skills"] = json!(started);
    }
    Request::new("prompt", "POST", format!("/api/session/{session}/prompt")).with(body)
}

/// The folders the agent the sessions run as may use without asking, which asking about every
/// other would take back.
fn kept_rules(agents: &Value) -> Vec<Value> {
    let agents = agents.as_array().map(Vec::as_slice).unwrap_or_default();
    let ours = agents.iter().find(|agent| agent["id"] == super::AGENT);
    let rules = ours.and_then(|agent| agent["permissions"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let kept = |rule: &&Value| {
        rule["effect"] == "allow"
            && rule["resource"] != "*"
            && (rule["action"] == "edit" || rule["action"] == "external_directory")
    };
    rules.iter().filter(kept).cloned().collect()
}

/// `permission:<session>/<request>` of what the user is asked to allow.
fn permission(data: &Value, parser: &Parser) -> Approval {
    let source = &data["source"];
    let asked = parser.tools.get(&format!("{}:{}", text(&source["messageID"]), text(&source["id"])));
    let resources = data["resources"].as_array().map(Vec::as_slice).unwrap_or_default();
    let resources: Vec<&str> = resources.iter().filter_map(Value::as_str).collect();
    let action = text(&data["action"]);
    let call = asked.filter(|(name, _)| name != "execute" && action != "external_directory");
    let shown = call.map(|(name, input)| parser.mcp.shown(name, input, &parser.folder));
    let (tool_name, input) = shown
        .filter(|(_, input)| shows_all(action, input, &resources, &parser.folder))
        .unwrap_or_else(|| parser.mcp.shown_request(action, &resources, &data["metadata"]["input"], &parser.folder));
    Approval { id: approval_id(PERMISSION, data, "id"), tool_name, input: input.to_string() }
}

fn approval_id(kind: &str, data: &Value, key: &str) -> String {
    format!("{kind}{}/{}", text(&data["sessionID"]), text(&data[key]))
}

fn form_key(data: &Value) -> String {
    approval_id(FORM, data, "id")
}

/// An approval's id without the questions a form's holds.
fn key_of(id: &str) -> String {
    id.splitn(3, '/').take(2).collect::<Vec<_>>().join("/")
}

fn total(tokens: &Value) -> u64 {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let cache = &tokens["cache"];
    [&tokens["input"], &tokens["output"], &tokens["reasoning"], &cache["read"], &cache["write"]]
        .into_iter()
        .map(count)
        .sum()
}

fn context_of(tokens: &Value) -> Option<u64> {
    Some(total(tokens)).filter(|total| *total > 0)
}

fn usage(model: Option<String>, data: &Value, context_used: Option<u64>) -> Option<AgentEvent> {
    let spent = vec![super::usage(&model.unwrap_or_default(), data)?];
    Some(AgentEvent::Usage { spent, context_window: None, context_used })
}

/// How a turn ends that failed: at the usage limit, with a sign-in that no longer works, or with
/// what the provider said.
fn failure(error: &Value) -> Ending {
    let message = text(&error["message"]).to_string();
    let summary = TurnSummary { is_error: true, ..Default::default() };
    if let Some(resets_at) = super::limit_reset(error) {
        let blocked = super::blocks_session(error).then_some(AgentEvent::SessionBlocked);
        let before = std::iter::once(AgentEvent::Limited { resets_at }).chain(blocked).collect();
        return Ending { summary, said: Some(message), before };
    }
    if error["type"] == "provider.auth" {
        let said = if message.is_empty() { SIGN_IN_AGAIN.to_string() } else { format!("{SIGN_IN_AGAIN} {message}") };
        return Ending { summary, said: Some(said), before: vec![AgentEvent::SignedOut] };
    }
    Ending { summary, said: Some(message), before: vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computer_use::DriverAccess;
    use crate::mcp::McpAccess;

    const ROOT: &str = "ses_1";

    fn new_turn() -> Turn<'static> {
        Turn {
            agent: motile_protocol::wire::Agent::OpenCode,
            model: Some("opencode/big-pickle"),
            effort: None,
            access: Access::Full,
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

    fn started() -> Parser {
        let mut parser = Parser::new(&new_turn(), "/work", "Say hello", "p1");
        let session = json!({"data": {"id": ROOT, "location": {"directory": "/work"}}});
        parser.parse(&json!({"answer": "session", "status": 200, "body": session}).to_string());
        parser
    }

    /// What the parser tells of the events, without what it writes and the "thinking" it shows.
    fn told(parser: &mut Parser, events: &[(&str, &str, Value)]) -> Vec<AgentEvent> {
        let mut told = Vec::new();
        for (session, kind, data) in events {
            let mut data = data.clone();
            data["sessionID"] = json!(session);
            data["assistantMessageID"] = json!(format!("msg_of_{session}"));
            told.extend(parser.parse(&json!({"type": kind, "data": data}).to_string()));
        }
        told.retain(|event| !matches!(event, AgentEvent::Write(_) | AgentEvent::Thinking { .. }));
        told
    }

    /// The requests the parser sends.
    fn requests(events: Vec<AgentEvent>) -> Vec<Request> {
        let lines = events.into_iter().filter_map(|event| match event {
            AgentEvent::Write(lines) => Some(lines),
            _ => None,
        });
        let commands = lines.flat_map(|lines| {
            lines.lines().map(|line| serde_json::from_str::<Command>(line).unwrap()).collect::<Vec<_>>()
        });
        let requests = commands.flat_map(|command| match command {
            Command::Ask { requests } => requests,
            _ => vec![],
        });
        requests.collect()
    }

    /// The texts of the prompts the parser sends.
    fn prompts(events: Vec<AgentEvent>) -> Vec<String> {
        let prompts = requests(events).into_iter().filter(|request| request.id == "prompt");
        prompts.map(|request| text(&request.body["text"]).into()).collect()
    }

    #[test]
    fn only_a_model_with_answers_too_long_for_the_screens_tools_to_come_later_starts_with_them() {
        let driver = DriverAccess {
            command: "/data/cua-driver".into(),
            arguments: vec![],
            variables: vec![],
            screen: vec![],
            own_display: None,
            through: None,
            lent: false,
            answers_dialogs: false,
        };
        let mcp = McpAccess {
            url: "http://127.0.0.1:8/mcp".into(),
            token: "secret".into(),
            mcp_servers: vec![],
            computer_use: Some(driver),
            bot: None,
        };
        let starts_with_them = |context: u64, answer: u64| {
            let limit = json!({"context": context, "output": answer});
            let model = json!({"providerID": "opencode", "id": "big-pickle", "limit": limit});
            let mut parser = Parser::new(&Turn { mcp: Some(&mcp), ..new_turn() }, "/work", "Say hello", "p1");
            let answers = [("models", json!([model])), ("agents", json!([]))]
                .map(|(id, listed)| json!({"answer": id, "status": 200, "body": {"data": listed}}).to_string());
            let asked = answers.iter().flat_map(|answer| requests(parser.parse(answer)));
            asked.map(|request| request.id).collect::<Vec<_>>().contains(&"mcp:cua-driver".to_string())
        };
        assert!(starts_with_them(262_144, 262_144));
        assert!(starts_with_them(204_800, 131_072));
        assert!(!starts_with_them(200_000, 32_000));
        assert!(!starts_with_them(1_048_576, 1_048_576), "OpenCode asks for 256,000 at most");
        assert!(!starts_with_them(65_536, 65_536), "they would take most of its context");
    }

    #[test]
    fn a_message_sent_while_the_session_is_readied_comes_after_the_prompt() {
        let mut parser = started();
        let steer = json!({"next": {"prompt": "And goodbye", "id": "p2", "skills": [], "settings": null}});
        assert!(prompts(parser.parse(&steer.to_string())).is_empty());
        let readied = json!({"answer": "instructions", "status": 204, "body": null});
        assert_eq!(prompts(parser.parse(&readied.to_string())), ["Say hello", "And goodbye"]);
    }

    #[test]
    fn a_prompt_waits_for_the_access_it_is_to_have() {
        let mut parser = started();
        parser.parse(&json!({"answer": "instructions", "status": 204, "body": null}).to_string());
        let settings = json!({"model": "opencode/big-pickle", "effort": null, "access": Access::Supervised});
        let next = json!({"next": {"prompt": "Go on", "id": "p2", "skills": [], "settings": settings}});
        assert!(prompts(parser.parse(&next.to_string())).is_empty());
        let mut refused = parser.parse(&json!({"answer": "rules", "status": 500, "body": null}).to_string());
        assert!(matches!(refused.pop(), Some(AgentEvent::Failed { .. })) && prompts(refused).is_empty());
    }

    #[test]
    fn a_request_for_several_files_names_them_all() {
        let asked_by = |tool: &str, input: Value, action: &str, resources: Value| {
            let source = json!({"messageID": format!("msg_of_{ROOT}"), "id": "c1"});
            let call = json!({"id": "c1", "name": tool, "input": input});
            let asked = json!({"id": "per_1", "action": action, "resources": resources, "source": source});
            let events =
                told(&mut started(), &[(ROOT, "session.tool.called", call), (ROOT, "permission.asked", asked)]);
            let Some(AgentEvent::Approval(approval)) = events.last() else { panic!("{events:?}") };
            (approval.tool_name.clone(), serde_json::from_str::<Value>(&approval.input).unwrap())
        };
        let files = json!(["a.rs", "/web/b.rs"]);
        let (tool, input) = asked_by("execute", json!({"code": "await tools.patch()"}), "edit", files.clone());
        let changes = json!([{"path": "/work/a.rs"}, {"path": "/web/b.rs"}]);
        assert_eq!((tool.as_str(), &input["changes"]), ("Edit", &changes));

        let patch = "*** Begin Patch\n*** Update File: a.rs\n-a\n+b\n*** Add File: /web/b.rs\n+c\n*** End Patch";
        let (_, input) = asked_by("patch", json!({"patchText": patch}), "edit", files);
        assert_eq!(input["changes"][1], json!({"path": "/web/b.rs", "kind": "add", "diff": "+c"}));

        let (tool, input) = asked_by("glob", json!({"pattern": "*"}), "external_directory", json!(["/etc/*"]));
        assert_eq!((tool.as_str(), &input["permissions"]), ("Permissions", &json!(["/etc/*"])));
    }

    #[test]
    fn a_request_of_a_tool_called_from_code_shows_what_it_is_called_with() {
        let source = json!({"messageID": format!("msg_of_{ROOT}"), "id": "c1"});
        let call = json!({"id": "c1", "name": "execute", "input": {"code": "await tools.motile.start_agent(task)"}});
        let input = json!({"prompt": "Look over greet.py", "account": "codex"});
        let asked = json!({"id": "per_1", "action": "motile-0123456789abcdef_start_agent", "resources": ["*"],
            "metadata": {"input": input}, "source": source});
        let events = told(&mut started(), &[(ROOT, "session.tool.called", call), (ROOT, "permission.asked", asked)]);
        let Some(AgentEvent::Approval(approval)) = events.last() else { panic!("{events:?}") };
        assert_eq!(approval.tool_name, "mcp__motile__start_agent");
        assert_eq!(serde_json::from_str::<Value>(&approval.input).unwrap(), input);
    }

    #[test]
    fn a_later_message_says_which_model_it_switched_to() {
        let mut parser = started();
        parser.parse(&json!({"answer": "instructions", "status": 204, "body": null}).to_string());
        let mut switched_to = |model: &str, id: &str| {
            let settings = json!({"model": model, "effort": null, "access": Access::Full});
            let next = json!({"next": {"prompt": "Go on", "id": id, "skills": [], "settings": settings}});
            parser.parse(&next.to_string()).into_iter().find_map(|event| match event {
                AgentEvent::Session { model, .. } => model,
                _ => None,
            })
        };
        assert_eq!(switched_to("opencode/big-pickle", "p2"), None);
        assert_eq!(switched_to("opencode-go/glm", "p3").as_deref(), Some("opencode-go/glm"));
    }

    #[test]
    fn a_thread_that_names_no_model_is_told_the_one_opencode_chose() {
        let mut parser = started();
        parser.model = None;
        let step = || {
            let model = json!({"providerID": "opencode-go", "id": "glm"});
            (ROOT, "session.step.started", json!({"assistantMessageID": "msg_1", "model": model}))
        };
        let chosen = AgentEvent::Session { id: ROOT.to_string(), model: Some("opencode-go/glm".to_string()) };
        assert!(told(&mut parser, &[step()]).contains(&chosen));
        assert!(!told(&mut parser, &[step()]).contains(&chosen));
    }

    #[test]
    fn a_side_chat_of_a_session_with_nothing_in_it_starts_its_own() {
        let empty = json!({"message": "Nothing to fork.", "kind": "empty_session"});
        let refused = started().parse(&json!({"answer": "session", "status": 400, "body": empty}).to_string());
        assert_eq!(refused, [AgentEvent::SessionMissing]);
    }

    #[test]
    fn thinking_comes_before_what_it_led_to_though_it_ends_after() {
        let events = told(
            &mut started(),
            &[
                (ROOT, "session.reasoning.delta", json!({"ordinal": 0, "delta": "A greeting."})),
                (ROOT, "session.text.started", json!({"ordinal": 1})),
                (ROOT, "session.text.delta", json!({"ordinal": 1, "delta": "Hel"})),
                (ROOT, "session.reasoning.ended", json!({"ordinal": 0, "text": "A greeting."})),
            ],
        );
        let thought = AgentEvent::ThinkingText { id: format!("msg_of_{ROOT}:reasoning:0"), text: "A greeting.".into() };
        let text = format!("msg_of_{ROOT}:text:1");
        let started = AgentEvent::TextStarted { id: text.clone() };
        assert_eq!(events, [thought.clone(), started, AgentEvent::TextDelta { id: text, text: "Hel".into() }, thought]);
    }

    #[test]
    fn the_pieces_of_a_whole_text_that_come_again_are_left_out() {
        let piece = (ROOT, "session.text.delta", json!({"ordinal": 0, "delta": "Hello"}));
        let mut parser = started();
        told(&mut parser, &[piece.clone(), (ROOT, "session.text.ended", json!({"ordinal": 0, "text": "Hello"}))]);
        assert_eq!(told(&mut parser, &[piece]), []);
    }

    #[test]
    fn a_call_ends_when_the_next_one_gives_its_working_subagent_more_to_do() {
        let call = |id: &str| json!({"id": id, "name": "subagent", "input": {"agent": "general"}});
        let named = |id: &str| json!({"id": id, "metadata": {"sessionID": "ses_2"}});
        let job = |status: &str| json!({"info": {"childSessionID": "ses_2", "status": status}});
        let events = told(
            &mut started(),
            &[
                (ROOT, "session.tool.called", call("first")),
                (ROOT, "session.tool.progress", named("first")),
                (ROOT, "experimental.job.updated", job("running")),
                (ROOT, "session.tool.called", call("second")),
                (ROOT, "session.tool.progress", named("second")),
                (ROOT, "experimental.job.updated", job("completed")),
            ],
        );
        let mut shown = HashMap::new();
        for event in events {
            let AgentEvent::Task { tool_id, agent } = event else { continue };
            shown.insert(tool_id, agent.status);
        }
        let call = |id: &str| (format!("msg_of_{ROOT}:{id}"), ToolStatus::Succeeded);
        assert_eq!(shown, HashMap::from([call("first"), call("second")]));
    }

    #[test]
    fn a_subagent_that_had_ended_works_again_as_soon_as_it_is_given_more_to_do() {
        let call = |id: &str| json!({"id": id, "name": "subagent", "input": {"agent": "general"}});
        let named = |id: &str| json!({"id": id, "metadata": {"sessionID": "ses_2", "status": "running"}});
        let ended = json!({"info": {"childSessionID": "ses_2", "status": "completed"}});
        let mut parser = started();
        let first = [
            (ROOT, "session.tool.called", call("first")),
            (ROOT, "session.tool.progress", named("first")),
            (ROOT, "experimental.job.updated", ended),
            (ROOT, "session.tool.called", call("second")),
        ];
        told(&mut parser, &first);
        let events = told(&mut parser, &[(ROOT, "session.tool.progress", named("second"))]);
        let [AgentEvent::Task { tool_id, agent }] = &events[..] else { panic!("{events:?}") };
        assert_eq!((tool_id.as_str(), agent.status), ("msg_of_ses_1:second", ToolStatus::Running));
    }

    #[test]
    fn what_was_answered_while_the_events_were_read_again_is_not_asked_again() {
        let asked = |id: &str| json!({"id": id, "sessionID": ROOT, "action": "shell", "resources": ["ls"]});
        let mut parser = started();
        told(&mut parser, &[(ROOT, "permission.asked", asked("per_1"))]);
        parser.parse(&json!({"resynced": true}).to_string());
        told(&mut parser, &[(ROOT, "permission.replied", json!({"requestID": "per_1"}))]);
        let found = json!({"active": [ROOT], "inbox": [], "jobs": [], "forms": [],
            "permissions": [asked("per_1"), asked("per_2")]});
        let events = parser.parse(&json!({ "check": found }).to_string());
        let asks = events.iter().filter(|event| matches!(event, AgentEvent::Approval(_))).count();
        assert_eq!(asks, 1, "{events:?}");
    }

    #[test]
    fn a_subagent_whose_failure_was_missed_did_not_succeed() {
        let mut parser = started();
        let call = json!({"id": "first", "name": "subagent", "input": {"agent": "general"}});
        let named = json!({"id": "first", "metadata": {"sessionID": "ses_2", "status": "running"}});
        told(&mut parser, &[(ROOT, "session.tool.called", call), (ROOT, "session.tool.progress", named)]);
        told(&mut parser, &[("ses_2", "session.execution.failed", json!({"error": {"message": "No."}}))]);
        parser.parse(&json!({"resynced": true}).to_string());
        let found = json!({"active": [ROOT], "inbox": [], "jobs": [], "forms": [], "permissions": []});
        let events = parser.parse(&json!({ "check": found }).to_string());
        let ended = events.iter().find_map(|event| match event {
            AgentEvent::Task { agent, .. } => Some(agent.status),
            _ => None,
        });
        assert_eq!(ended, Some(ToolStatus::Failed), "{events:?}");
    }

    #[test]
    fn a_compaction_says_what_it_left_unless_the_next_step_has() {
        let sizes = |next: &[(&str, &str, Value)]| {
            let mut parser = started();
            let step = |input: u64| (ROOT, "session.step.ended", json!({"tokens": {"input": input, "output": 0}}));
            let mut events = told(&mut parser, &[step(170_000), (ROOT, "session.compaction.ended", json!({}))]);
            events.extend(told(&mut parser, next));
            let answer = json!({"answer": "context", "status": 200, "body": {"data": {"estimatedTotal": 28_000}}});
            events.extend(parser.parse(&answer.to_string()));
            let size = |event: AgentEvent| match event {
                AgentEvent::Compacted { before, after } => Some((before, after)),
                AgentEvent::Usage { context_used, .. } => Some((None, context_used)),
                _ => None,
            };
            events.into_iter().filter_map(size).skip(1).collect::<Vec<_>>()
        };
        assert_eq!(sizes(&[]), [(Some(170_000), None), (None, Some(28_000))]);
        let step = (ROOT, "session.step.ended", json!({"tokens": {"input": 29_000, "output": 0}}));
        assert_eq!(sizes(&[step]), [(Some(170_000), None), (None, Some(29_000))]);
    }

    #[test]
    fn a_compaction_the_user_asked_for_says_why_it_failed() {
        let failed = |reason: &str, kind: &str| {
            let error = json!({"type": kind, "message": "No summary."});
            let events =
                told(&mut started(), &[(ROOT, "session.compaction.failed", json!({"reason": reason, "error": error}))]);
            events.into_iter().filter(|event| matches!(event, AgentEvent::Trouble { .. })).collect::<Vec<_>>()
        };
        let message = "OpenCode couldn't compact its context. No summary.".to_string();
        assert_eq!(failed("manual", "compaction.failed"), [AgentEvent::Trouble { message }]);
        assert_eq!(failed("manual", "aborted"), []);
        assert_eq!(failed("auto", "compaction.failed"), []);
    }

    #[test]
    fn what_goes_wrong_after_the_turn_is_told() {
        let mut parser = started();
        parser.parse(&json!({"stopped": true}).to_string());
        let events = parser.parse(&json!({"gone": "OpenCode stopped."}).to_string());
        assert_eq!(events.last(), Some(&AgentEvent::Trouble { message: "OpenCode stopped.".into() }));
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::Completed { .. })));
    }

    #[test]
    fn what_a_subagent_costs_is_spent_by_the_turn_and_shown_on_its_call() {
        let step = |cost: f64| json!({"cost": cost, "tokens": {"input": 10, "output": 5}});
        let model = json!({"model": {"id": "big-pickle", "providerID": "opencode"}});
        let call = |more: Value| {
            let mut data = json!({"id": "call_1", "name": "subagent", "input": {"agent": "explore"}});
            data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            data
        };
        let events = told(
            &mut started(),
            &[
                (ROOT, "session.tool.called", call(json!({}))),
                (ROOT, "session.tool.progress", call(json!({"metadata": {"sessionID": "ses_2"}}))),
                ("ses_2", "session.step.started", model),
                ("ses_2", "session.step.ended", step(0.25)),
                ("ses_2", "session.step.ended", step(0.5)),
                ("ses_2", "session.tool.called", json!({"id": "call_2", "name": "read", "input": {}})),
            ],
        );
        let spent: f64 = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Usage { spent, .. } => spent[0].cost_usd,
                _ => None,
            })
            .sum();
        assert_eq!(spent, 0.75);
        let shown = events.iter().rev().find_map(|event| match event {
            AgentEvent::Task { tool_id, agent } => {
                Some((tool_id.clone(), agent.cost_usd, agent.tokens, agent.tool_uses))
            }
            _ => None,
        });
        assert_eq!(shown, Some((format!("msg_of_{ROOT}:call_1"), Some(0.75), Some(30), Some(1))));
    }
}
