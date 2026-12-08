//! What this server's agents do on the servers it links to, with no more access than they have,
//! and the notices of the agents they start there.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use iroh::endpoint::RecvStream;
use motile_protocol::link::{LINK_ASK_TOOL, LinkAsk, LinkReply, LinkRequest, MOVE_ASK_TOOL, MoveAsk, RemoteCaller};
use motile_protocol::wire::{
    Agent, AgentNotice, Ask, LinkActivity, NoticeEvent, Project, RunsOn, ServerMap, Subagent, Thread, ToolStatus,
};
use motile_protocol::{error_text, now};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::children::{start_call, wait_for};
use super::{Hub, Live, file_name};
use crate::links::Links;
use crate::mcp::{
    AgentStatus, AnswerAgent, ApproveAgent, CompactAgent, GitStatusOf, LinkPullRequest, MessageAgent, ReadPullRequest,
    ReadThread, StopAgent, ThreadQueue, UpdateThread,
};
use crate::store::Store;

const LINK_USE: &str = "link_use";
const SERVER_MAP: &str = "server_map";
const NO_LINKS: &str = "This server can't reach the account's other servers.";
/// How long a notice that didn't arrive waits before it is sent again, at first and at most.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(300);
const REASON_CHARS: usize = 300;
/// How long a call that came again waits for the first one with its id, as long as a call waits.
const CALL_RUNS_WITHIN: Duration = Duration::from_secs(crate::mcp::TOOL_TIMEOUT_SECS);
/// The tools that change nothing, which are sent again without an id.
const READ_ONLY_TOOLS: [&str; 10] = [
    "read_thread",
    "openui_guide",
    "check_ui",
    "list_servers",
    "list_accounts",
    "agent_status",
    "list_threads",
    "list_projects",
    "read_pull_request",
    "git_status",
];
const HOW_TO_USE: &str = "Give a motile tool `server`, a server's name or key, to use it on that server. A server \
     this one doesn't link to asks the user to link them first.";

/// The agent that calls a `motile` tool: of one of this server's threads, or of a thread of the
/// server `remote` names, which links to this one and calls over the link.
#[derive(Clone, Debug)]
pub struct Caller {
    pub thread_id: String,
    pub remote: Option<(String, RemoteCaller)>,
}

impl Caller {
    pub fn local(thread_id: impl Into<String>) -> Self {
        Self { thread_id: thread_id.into(), remote: None }
    }

    /// The server the caller's thread is on, when it is another one.
    pub fn server(&self) -> Option<&str> {
        self.remote.as_ref().map(|(server, _)| server.as_str())
    }

    /// The caller, told apart from the agents of other servers.
    pub(super) fn key(&self) -> String {
        match self.server() {
            Some(server) => format!("{server}/{}", self.thread_id),
            None => self.thread_id.clone(),
        }
    }
}

/// What this server's agents do on other servers, kept but for the calls on their way.
#[derive(Serialize, Deserialize, Default)]
pub(super) struct LinkUse {
    /// The agents they started there that still work.
    agents: Vec<RemoteAgent>,
    /// When they last used each server, by key.
    used: HashMap<String, f64>,
    #[serde(skip)]
    calls: HashMap<String, u32>,
}

impl LinkUse {
    pub(super) fn read(store: &Store) -> Self {
        store.setting(LINK_USE).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct RemoteAgent {
    server: String,
    thread_id: String,
    parent_thread_id: String,
    /// The call in the parent's transcript that started it.
    tool_id: Option<String>,
}

/// Refuses a message to a thread that went on on another server.
pub(super) fn refuse_if_moved(live: &Live) -> anyhow::Result<()> {
    if live.moving {
        bail!("This thread is moving to another server.");
    }
    if live.stored.thread.moved_to.is_some() {
        bail!("This thread moved to another server. Go on with it there.");
    }
    Ok(())
}

impl Hub {
    /// Reaches the account's other servers through `links`, and delivers the notices they wait for.
    pub fn serve_links(self: &Arc<Self>, links: Arc<Links>) {
        if self.links.set(links.clone()).is_err() {
            return;
        }
        tokio::spawn(self.clone().deliver_link_notices(links.clone()));
        tokio::spawn(self.clone().deliver_queued_updates(links.clone()));
        tokio::spawn(Self::say_back(links.clone()));
        tokio::spawn(Self::say_back_on_wake(links));
        self.finish_moves();
    }

    pub fn links(&self) -> Option<Arc<Links>> {
        self.links.get().cloned()
    }

    /// The link to a thread of this server, as an agent writes it for the user.
    pub fn thread_link(&self, thread_id: &str, title: &str) -> String {
        let links = self.links();
        motile_protocol::thread_links::link(links.as_ref().map(|links| links.me()), thread_id, title)
    }

    /// The caller's thread: its own, or for an agent of another server, a thread as that agent's
    /// is, in the project here with the same repository as its own.
    pub(super) async fn own_thread(&self, caller: &Caller) -> anyhow::Result<Thread> {
        let Some((_, remote)) = &caller.remote else {
            return self.thread(&caller.thread_id).await.context("Your thread is no longer on your server.");
        };
        let projects = self.projects_of(&self.projects.lock().await);
        let project = projects.into_iter().find(|project| project.origin.is_some() && project.origin == remote.origin);
        Ok(stand_in(remote, project))
    }

    /// The caller's thread as `own_thread` gives it, in the project of its repository, which is
    /// cloned when an agent of another server works here and this server lacks it.
    pub(super) async fn own_thread_in_project(&self, caller: &Caller) -> anyhow::Result<Thread> {
        let own = self.own_thread(caller).await?;
        let origin = caller.remote.as_ref().and_then(|(_, remote)| remote.origin.as_deref());
        let Some(origin) = origin.filter(|_| own.project_id.is_empty()) else { return Ok(own) };
        let project = self.project_of_origin(origin, file_name(origin)).await?;
        Ok(Thread { project_id: project.id, cwd: project.path, ..own })
    }

    /// Why the thread can't use this server's links, when it can't: it came over a link.
    async fn linked_in(&self, thread_id: &str) -> Option<&'static str> {
        let slot = self.slot(thread_id)?;
        if slot.parent.as_ref().is_some_and(|parent| parent.server.is_some()) || slot.started_on.is_some() {
            return Some("An agent of another server started your thread, so it can't use this server's links.");
        }
        let moved = self.thread(thread_id).await?.moved_from.is_some();
        moved.then_some("Your thread moved here from another server, so it can't use this server's links.")
    }

    /// The key of the server `named`, by its name or key, when it is another one.
    pub async fn other_server(&self, named: Option<&str>) -> anyhow::Result<Option<String>> {
        let Some(named) = named.map(str::trim).filter(|named| !named.is_empty()) else { return Ok(None) };
        let links = self.links().context(NO_LINKS)?;
        let servers = links.access.account_servers().await;
        let key = match servers.contains_key(named) {
            true => named.to_string(),
            false => {
                let found: Vec<&String> = servers
                    .iter()
                    .filter(|(_, server)| server.name.eq_ignore_ascii_case(named))
                    .map(|(key, _)| key)
                    .collect();
                match found[..] {
                    [key] => key.clone(),
                    [] => bail!("Your account has no server called {named}. list_servers lists them."),
                    _ => bail!("Several of your servers are called {named}. Name it by its key."),
                }
            }
        };
        Ok((key != links.me()).then_some(key))
    }

    /// What an agent of another server is told of reaching a thread of this one.
    pub(super) async fn reached_here(&self) -> String {
        let Some(links) = self.links() else { return String::new() };
        let name = self.server_name(&links, links.me()).await;
        format!("\n\nIt works on {name}: give `server` \"{name}\" to reach it.")
    }

    async fn server_name(&self, links: &Links, key: &str) -> String {
        let servers = links.access.account_servers().await;
        servers.get(key).map(|server| server.name.clone()).unwrap_or_else(|| key.chars().take(8).collect())
    }

    async fn project_origin(&self, project_id: &str) -> Option<String> {
        let projects = self.projects_of(&self.projects.lock().await);
        projects.into_iter().find(|project| project.id == project_id)?.origin
    }

    /// Runs one of the `motile` tools for the caller, of this server or of one that links to it.
    pub async fn run_tool(self: &Arc<Self>, caller: &Caller, tool: &str, arguments: Value) -> anyhow::Result<Value> {
        let thread_id = |id: Option<String>| id.map(|id| self.thread_id_of(&id)).transpose();
        let result = match tool {
            "read_thread" => {
                let mut request: ReadThread = read(arguments)?;
                request.thread_id = self.thread_id_of(&request.thread_id)?;
                crate::mcp::read_thread(self.store(), &request)?
            }
            "list_accounts" => self.accounts_for(caller).await?,
            "start_agent" => serde_json::to_value(self.start_child(caller, read(arguments)?).await?)?,
            "agent_status" => {
                let request: AgentStatus = read(arguments)?;
                let wait = request.wait.then(|| wait_for(request.timeout_seconds));
                let ids = request.ids.iter().map(|id| self.thread_id_of(id)).collect::<anyhow::Result<Vec<_>>>()?;
                serde_json::to_value(self.child_states(caller, &ids, wait).await?)?
            }
            "message_agent" => {
                let request: MessageAgent = read(arguments)?;
                serde_json::to_value(self.message_child(caller, &self.thread_id_of(&request.id)?, request.text).await?)?
            }
            "compact_agent" => {
                let request: CompactAgent = read(arguments)?;
                let compact = crate::agents::COMPACT.to_string();
                serde_json::to_value(self.message_child(caller, &self.thread_id_of(&request.id)?, compact).await?)?
            }
            "answer_agent" => {
                let request: AnswerAgent = read(arguments)?;
                let id = self.thread_id_of(&request.id)?;
                serde_json::to_value(self.answer_child(caller, &id, request.answers).await?)?
            }
            "approve_agent" => {
                let request: ApproveAgent = read(arguments)?;
                let id = self.thread_id_of(&request.id)?;
                serde_json::to_value(self.approve_child(caller, &id, &request.approval_id, request.allow).await?)?
            }
            "stop_agent" => {
                let request: StopAgent = read(arguments)?;
                serde_json::to_value(self.stop_child(caller, &self.thread_id_of(&request.id)?).await?)?
            }
            "create_thread" => self.create_thread(caller, read(arguments)?).await?,
            "list_threads" => self.list_threads(read(arguments)?).await?,
            "update_thread" => {
                let mut request: UpdateThread = read(arguments)?;
                request.thread_id = thread_id(request.thread_id.take())?;
                self.update_thread(caller, request).await?
            }
            "thread_queue" => {
                let mut request: ThreadQueue = read(arguments)?;
                request.thread_id = self.thread_id_of(&request.thread_id)?;
                self.thread_queue(caller, request).await?
            }
            "list_projects" => self.projects_json().await,
            "add_project" => self.add_project_for(read(arguments)?).await?,
            "read_pull_request" => {
                let mut request: ReadPullRequest = read(arguments)?;
                request.thread_id = thread_id(request.thread_id.take())?;
                self.pull_request_for(caller, request).await?
            }
            "link_pull_request" => {
                let mut request: LinkPullRequest = read(arguments)?;
                request.thread_id = thread_id(request.thread_id.take())?;
                self.link_pull_request_for(caller, request).await?
            }
            "git_status" => {
                let request: GitStatusOf = read(arguments)?;
                self.git_status_for(caller, thread_id(request.thread_id)?, request.fetch).await?
            }
            _ => bail!("{tool} isn't a motile tool another server can call."),
        };
        Ok(result)
    }

    /// Calls one of the `motile` tools on `server` for the agent of `caller`, after the user links the
    /// servers when this one doesn't link to it.
    pub async fn forward_tool(
        self: &Arc<Self>,
        caller: &str,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> anyhow::Result<Value> {
        let links = self.links().context(NO_LINKS)?;
        if let Some(reason) = self.linked_in(caller).await {
            bail!(reason);
        }
        let own = self.thread(caller).await.context("Your thread is no longer on your server.")?;
        let name = self.server_name(&links, server).await;
        if !links.access.links_to(links.me(), server).await {
            let reason = ["prompt", "text"].iter().find_map(|key| arguments[key].as_str()).map(cut);
            self.ask_to_link(caller, &links, server, &name, reason).await?;
        }
        let remote = RemoteCaller {
            thread_id: own.id.clone(),
            title: own.title.clone(),
            agent: own.agent,
            account: own.agent_account.clone(),
            model: own.model.clone().unwrap_or_default(),
            access: own.access,
            origin: self.project_origin(&own.project_id).await,
        };
        let prompt = arguments["prompt"].as_str().map(|prompt| prompt.trim().to_string());
        if let Some(prompt) = prompt.as_ref().filter(|_| tool == "start_agent") {
            self.wait_for_start_call(&Caller::local(caller), prompt).await;
        }
        self.count_call(server, true);
        let read_only = READ_ONLY_TOOLS.contains(&tool);
        let keeps_ids = !read_only && links.keeps_ids(server).await;
        let request_id = keeps_ids.then(|| uuid::Uuid::now_v7().to_string());
        let request = LinkRequest::Tool { caller: remote, tool: tool.to_string(), arguments, request_id };
        // A call that only reads, as one that waits for agents does, is answered early for an update.
        let reply = tokio::select! {
            reply = links.request_again(server, &request, read_only || keeps_ids) => reply,
            () = crate::cutover::closing_out(), if read_only => {
                self.count_call(server, false);
                bail!("Your server is updating. Call this again in a moment.");
            }
        };
        self.count_call(server, false);
        let sometimes_off = links.access.account_servers().await.get(server).is_some_and(|named| named.sometimes_off);
        let reply = reply.map_err(|error| {
            tracing::info!(server, "couldn't reach a linked server: {error:#}");
            match sometimes_off {
                true => anyhow::anyhow!(
                    "{name} is off now: it is only on some of the time. Try again later or use another server."
                ),
                false => anyhow::anyhow!(
                    "{name} can't be reached now. It may be offline; try again later or use another server."
                ),
            }
        });
        let result = match reply? {
            LinkReply::Tool { result } => result,
            LinkReply::Error { message } => bail!(message),
            other => bail!("{name} answered {other:?}."),
        };
        if let Some(prompt) = prompt.filter(|_| tool == "start_agent") {
            self.show_remote_start(caller, server, &prompt, &result).await?;
        }
        Ok(result)
    }

    /// Has the thread wait for the user to link this server to `server`, which the client does, and
    /// reads the links again once allowed.
    async fn ask_to_link(
        &self,
        caller: &str,
        links: &Links,
        server: &str,
        name: &str,
        reason: Option<String>,
    ) -> anyhow::Result<()> {
        let ask = LinkAsk { from: links.me().to_string(), to: server.to_string(), reason };
        if self.ask_user(caller, LINK_ASK_TOOL.to_string(), serde_json::to_string(&ask)?).await.is_none() {
            bail!(
                "The user didn't link this server to {name}, so you can't use it. Go on without it, or ask the user \
                 to link them in Settings > Servers."
            );
        }
        links.access.refresh().await;
        if !links.access.links_to(links.me(), server).await {
            bail!("The user allowed it, but this server doesn't link to {name} yet. Try again in a moment.");
        }
        Ok(())
    }

    /// Shows the agent the caller started on `server` in the call that started it, and follows it
    /// until it ends.
    async fn show_remote_start(&self, caller: &str, server: &str, prompt: &str, state: &Value) -> anyhow::Result<()> {
        let Some(child) = state["id"].as_str() else { return Ok(()) };
        let status = state["status"].as_str().unwrap_or("running");
        let settled = matches!(status, "finished" | "failed" | "stopped");
        let agent = match state["agent"].as_str() {
            Some("Codex") => Agent::Codex,
            Some("Antigravity") => Agent::Antigravity,
            _ => Agent::Claude,
        };
        let model = state["model"].as_str().map(|model| self.model_name(agent, model).unwrap_or(model.to_string()));
        let runs_on = RunsOn {
            agent,
            model,
            account: state["account"].as_str().map(str::to_string),
            gateway: false,
            pinned: false,
            thread_id: Some(child.to_string()),
            server: Some(server.to_string()),
        };
        let mut agent = Subagent {
            kind: None,
            status: ToolStatus::Running,
            progress: state["activity"].as_str().map(str::to_string),
            result: None,
            tokens: None,
            tool_uses: state["tools"].as_u64(),
            duration_ms: None,
            cost_usd: None,
            workflow: None,
            runs_on: Some(Box::new(runs_on)),
            waits: None,
            stopped: false,
            limited: false,
        };
        let event = match status {
            "finished" => NoticeEvent::Finished,
            "failed" => NoticeEvent::Failed,
            "stopped" => NoticeEvent::Stopped,
            "asking" => NoticeEvent::Asked,
            "needs_approval" => NoticeEvent::NeedsApproval,
            "waiting_for_usage_limit" => NoticeEvent::Limited,
            _ => NoticeEvent::Unknown,
        };
        let summary = state["reply"].as_str().or(state["error"].as_str()).map(str::to_string);
        told(&mut agent, event, summary);
        let Some(mut live) = self.live(caller).await else { return Ok(()) };
        let tool_id = start_call(&live, prompt);
        if !settled {
            let started = RemoteAgent {
                server: server.to_string(),
                thread_id: child.to_string(),
                parent_thread_id: caller.to_string(),
                tool_id: tool_id.clone(),
            };
            self.change_link_use(|used| used.agents.push(started));
        }
        if let Some(tool_id) = &tool_id {
            live.change_tool(&self.store, tool_id, |call| {
                call.agent = Some(agent);
                true
            })?;
        }
        self.count_agents(&mut live);
        Ok(())
    }

    /// The account's servers, whether this one links to each, answers and has agents there.
    pub async fn list_servers(&self, caller: &str) -> anyhow::Result<Value> {
        let links = self.links().context(NO_LINKS)?;
        let me = links.me().to_string();
        let mut servers: Vec<_> = links.access.account_servers().await.into_iter().collect();
        servers.sort_by(|(_, one), (_, other)| one.name.cmp(&other.name));
        let linked: HashSet<String> =
            links.access.links().await.into_iter().filter(|link| link.from == me).map(|link| link.to).collect();
        let mut asking = tokio::task::JoinSet::new();
        for (key, _) in servers.iter().filter(|(key, _)| *key != me) {
            let (links, key) = (links.clone(), key.clone());
            asking.spawn(async move { (links.answers(&key).await, key) });
        }
        let answering: HashSet<String> =
            asking.join_all().await.into_iter().filter(|(answers, _)| *answers).map(|(_, key)| key).collect();
        let working = self.agents_working_on();
        let listed: Vec<Value> = servers
            .iter()
            .map(|(key, server)| {
                if *key == me {
                    return json!({"name": server.name, "key": key, "platform": server.platform, "this": true});
                }
                json!({"name": server.name, "key": key, "platform": server.platform,
                       "linked": linked.contains(key), "answers": answering.contains(key),
                       "sometimes_off": server.sometimes_off, "agents": working.get(key).copied().unwrap_or(0)})
            })
            .collect();
        let note = self.linked_in(caller).await.unwrap_or(HOW_TO_USE);
        Ok(json!({"servers": listed, "note": note}))
    }

    /// Has the thread wait for the user to move it to `server`; allowed, it moves once its turn ends.
    pub async fn ask_to_move(&self, caller: &str, server: &str, reason: Option<String>) -> anyhow::Result<Value> {
        let links = self.links().context(NO_LINKS)?;
        if let Some(reason) = self.linked_in(caller).await {
            bail!(reason);
        }
        let name = self.server_name(&links, server).await;
        let linked = links.access.links_to(links.me(), server).await;
        let ask = MoveAsk { to: server.to_string(), linked, reason: reason.as_deref().map(cut) };
        if self.ask_user(caller, MOVE_ASK_TOOL.to_string(), serde_json::to_string(&ask)?).await.is_none() {
            bail!("The user didn't move this thread to {name}. Go on here.");
        }
        let mut live = self.live_or(caller, "Your thread is no longer on your server.").await?;
        live.move_after_turn = Some(server.to_string());
        Ok(
            json!({"moves_to": name, "note": "The user allowed it. The thread moves there with your work once your turn \
            ends: end your turn now, and go on there."}),
        )
    }

    /// How many of the agents the thread's agent started on other servers still work.
    pub(super) fn agents_elsewhere(&self, thread_id: &str) -> u32 {
        let used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        used.agents.iter().filter(|agent| agent.parent_thread_id == thread_id).count() as u32
    }

    /// Stops the agents that the threads started on other servers, as stopping a thread stops the
    /// ones it started here.
    pub(super) fn stop_agents_elsewhere(self: &Arc<Self>, thread_ids: &[String]) {
        let started: Vec<RemoteAgent> = {
            let used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            used.agents.iter().filter(|agent| thread_ids.contains(&agent.parent_thread_id)).cloned().collect()
        };
        for agent in started {
            let hub = self.clone();
            let stopping = crate::cutover::work_now("stopping an agent on another server");
            tokio::spawn(async move {
                let _stopping = stopping;
                let Some(links) = hub.links() else { return };
                if !links.access.links_to(links.me(), &agent.server).await {
                    return;
                }
                let arguments = serde_json::json!({ "id": agent.thread_id });
                if let Err(error) =
                    hub.forward_tool(&agent.parent_thread_id, &agent.server, "stop_agent", arguments).await
                {
                    tracing::warn!(thread_id = agent.thread_id, "couldn't stop an agent on another server: {error:#}");
                }
            });
        }
    }

    /// The agents this server's agents started on each server that still work, by server.
    fn agents_working_on(&self) -> HashMap<String, u32> {
        let used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut working = HashMap::new();
        for agent in &used.agents {
            *working.entry(agent.server.clone()).or_default() += 1;
        }
        working
    }

    pub(super) fn link_activity(&self) -> Vec<LinkActivity> {
        let working = self.agents_working_on();
        let used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let servers: BTreeSet<&String> = used.used.keys().chain(used.calls.keys()).chain(working.keys()).collect();
        servers
            .into_iter()
            .map(|server| LinkActivity {
                server: server.clone(),
                agents: working.get(server).copied().unwrap_or(0),
                calls: used.calls.get(server).copied().unwrap_or(0),
                last_used_at: used.used.get(server).copied(),
            })
            .collect()
    }

    /// Changes what this server's agents do on other servers, keeps it and tells the clients.
    fn change_link_use(&self, change: impl FnOnce(&mut LinkUse)) {
        {
            let mut used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            change(&mut used);
            let kept = serde_json::to_string(&*used).unwrap_or_default();
            if let Err(error) = self.store.set_setting(LINK_USE, Some(&kept)) {
                tracing::warn!("couldn't keep what the agents do on other servers: {error:#}");
            }
        }
        self.announce_server();
    }

    fn count_call(&self, server: &str, starts: bool) {
        self.change_link_use(|used| {
            let calls = used.calls.entry(server.to_string()).or_default();
            match starts {
                true => *calls += 1,
                false => *calls = calls.saturating_sub(1),
            }
            used.used.insert(server.to_string(), now());
        });
    }

    /// Keeps what the agent of `parent_thread_id` on `server` is to be told, until it reaches it.
    pub(super) fn send_link_notice(
        &self,
        server: &str,
        parent_thread_id: &str,
        notice: AgentNotice,
        text: String,
    ) -> anyhow::Result<()> {
        let request = LinkRequest::Notice { parent_thread_id: parent_thread_id.to_string(), notice, text };
        self.store.save_link_notice(server, &request)?;
        self.notices_due.notify_one();
        Ok(())
    }

    /// Sends the notices other servers wait for, in their order, again and again further apart while
    /// a server can't be reached.
    async fn deliver_link_notices(self: Arc<Self>, links: Arc<Links>) {
        let mut retry = FIRST_RETRY;
        loop {
            let pending = self.store.link_notices().unwrap_or_else(|error| {
                tracing::warn!("couldn't read the notices for other servers: {error:#}");
                Vec::new()
            });
            let mut unreached = HashSet::new();
            for (id, server, request) in pending {
                if unreached.contains(&server) {
                    continue;
                }
                // Delivered and forgotten in one go, so that an update in place doesn't send it twice.
                let _telling = crate::cutover::work("telling another server").await;
                match links.request(&server, &request).await {
                    Ok(LinkReply::Ok) => {}
                    Ok(LinkReply::Error { message }) => tracing::warn!(server, "a notice was refused: {message}"),
                    Ok(other) => tracing::warn!(server, "a notice was answered {other:?}"),
                    Err(error) => {
                        tracing::debug!(server, "couldn't deliver a notice: {error:#}");
                        unreached.insert(server);
                        continue;
                    }
                }
                if let Err(error) = self.store.forget_link_notice(id) {
                    tracing::warn!("couldn't forget a delivered notice: {error:#}");
                }
            }
            if unreached.is_empty() {
                retry = FIRST_RETRY;
                self.notices_due.notified().await;
                continue;
            }
            tokio::select! {
                _ = tokio::time::sleep(retry) => {}
                _ = self.notices_due.notified() => {}
            }
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    /// Tells the agent of `parent_thread_id` what happened to an agent it started on `from`.
    async fn hear_notice(
        self: &Arc<Self>,
        from: &str,
        parent_thread_id: &str,
        notice: AgentNotice,
        text: String,
    ) -> anyhow::Result<()> {
        let notice = AgentNotice { server: Some(from.to_string()), ..notice };
        let started = {
            let used = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let started = used.agents.iter().find(|agent| agent.server == from && agent.thread_id == notice.thread_id);
            started.cloned()
        };
        let mut live = self.live_or(parent_thread_id, "That thread is no longer on this server.").await?;
        if started.is_some()
            && matches!(notice.event, NoticeEvent::Finished | NoticeEvent::Failed | NoticeEvent::Stopped)
        {
            self.change_link_use(|used| {
                used.agents.retain(|agent| !(agent.server == from && agent.thread_id == notice.thread_id));
            });
        }
        if let Some(tool_id) = started.as_ref().and_then(|started| started.tool_id.as_ref()) {
            live.change_tool(&self.store, tool_id, |call| {
                let Some(agent) = call.agent.as_mut() else { return false };
                told(agent, notice.event, notice.summary.clone());
                true
            })?;
        }
        self.count_agents(&mut live);
        self.tell(&mut live, notice, text)
    }

    /// Answers a request of another server of the account, along a link the account has: a call or
    /// a move from a server that links to this one, a notice from one this one links to.
    pub async fn answer_link(self: &Arc<Self>, from: &str, request: LinkRequest, recv: &mut RecvStream) -> LinkReply {
        let Some(links) = self.links() else { return LinkReply::Error { message: NO_LINKS.to_string() } };
        let me = links.me().to_string();
        if let Some(reply) = self.hear_update(from, &request).await {
            return reply;
        }
        let (source, target) = match &request {
            LinkRequest::Tool { .. } | LinkRequest::Move { .. } => (from, me.as_str()),
            LinkRequest::Notice { .. } => (me.as_str(), from),
            LinkRequest::Ping | LinkRequest::Update { .. } | LinkRequest::Back | LinkRequest::Ids => {
                return LinkReply::Ok;
            }
        };
        if !links.access.links_to(source, target).await {
            // The user may have just drawn it.
            links.access.refresh().await;
        }
        if !links.access.links_to(source, target).await {
            return LinkReply::Error { message: "These servers aren't linked that way.".to_string() };
        }
        let answered = match request {
            LinkRequest::Tool { caller, tool, arguments, request_id } => {
                let caller = Caller { thread_id: caller.thread_id.clone(), remote: Some((from.to_string(), caller)) };
                let call = async {
                    match self.run_tool(&caller, &tool, arguments).await {
                        Ok(result) => LinkReply::Tool { result },
                        Err(error) => LinkReply::Error { message: error_text(&error) },
                    }
                };
                match request_id {
                    Some(id) => self.run_once(&format!("server:{from}"), &id, CALL_RUNS_WITHIN, call).await,
                    None => Ok(call.await),
                }
            }
            LinkRequest::Notice { parent_thread_id, notice, text } => {
                self.hear_notice(from, &parent_thread_id, notice, text).await.map(|_| LinkReply::Ok)
            }
            LinkRequest::Move { moved } => {
                self.receive_move(from, *moved, recv).await.map(|thread_id| LinkReply::Moved { thread_id })
            }
            LinkRequest::Ping | LinkRequest::Update { .. } | LinkRequest::Back | LinkRequest::Ids => Ok(LinkReply::Ok),
        };
        answered.unwrap_or_else(|error| LinkReply::Error { message: error_text(&error) })
    }

    pub(super) fn server_map(&self) -> ServerMap {
        self.store.setting(SERVER_MAP).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }

    /// Keeps where the servers sit on the links canvas, unless the server already has a newer copy.
    pub fn set_server_map(&self, map: ServerMap) -> anyhow::Result<()> {
        if map.changed_at <= self.server_map().changed_at {
            return Ok(());
        }
        self.store.set_setting(SERVER_MAP, Some(&serde_json::to_string(&map)?))?;
        self.announce_server();
        Ok(())
    }
}

fn read<T: DeserializeOwned>(arguments: Value) -> anyhow::Result<T> {
    serde_json::from_value(arguments).context("Those arguments don't fit the tool.")
}

/// Shows on the call that started an agent what was last heard of it.
fn told(agent: &mut Subagent, event: NoticeEvent, summary: Option<String>) {
    let settled = matches!(event, NoticeEvent::Finished | NoticeEvent::Failed | NoticeEvent::Stopped);
    agent.status = match event {
        NoticeEvent::Finished => ToolStatus::Succeeded,
        NoticeEvent::Failed | NoticeEvent::Stopped => ToolStatus::Failed,
        _ => ToolStatus::Running,
    };
    agent.stopped = event == NoticeEvent::Stopped;
    agent.limited = event == NoticeEvent::Limited;
    agent.waits = match event {
        NoticeEvent::Asked => Some(Ask::Question),
        NoticeEvent::NeedsApproval => Some(Ask::Approval),
        _ => None,
    };
    if settled {
        agent.progress = None;
        agent.result = summary;
    }
}

/// The thread of an agent of another server, as the tools here read it.
fn stand_in(remote: &RemoteCaller, project: Option<Project>) -> Thread {
    let (project_id, cwd) = project.map(|project| (project.id, project.path)).unwrap_or_default();
    Thread {
        id: remote.thread_id.clone(),
        title: remote.title.clone(),
        project_id,
        cwd,
        agent: remote.agent,
        agent_account: remote.account.clone(),
        model: Some(remote.model.clone()).filter(|model| !model.is_empty()),
        effort: None,
        access: remote.access,
        created_at: 0.0,
        updated_at: 0.0,
        archived_at: None,
        snoozed_until: None,
        woke_at: None,
        position: 0.0,
        working_position: 0.0,
        running: true,
        monitoring: false,
        needs_approval: false,
        asking: None,
        agents: 0,
        turn_ended_at: None,
        pull_request: None,
        watching: false,
        git_stage: None,
        interruption: None,
        parent: None,
        moved_to: None,
        moved_from: None,
        terminals: Vec::new(),
        dialogs: Vec::new(),
        rev: 0,
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(REASON_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}
