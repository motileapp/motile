//! What this server's agents do on the servers it links to, with no more access than they have,
//! and the notices of the agents they start there.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use iroh::endpoint::RecvStream;
use motile_protocol::link::{
    CallerBot, LINK_ASK_TOOL, LinkAsk, LinkReply, LinkRequest, MOVE_ASK_TOOL, MoveAsk, RemoteCaller,
};
use motile_protocol::quotes::{self, Kind};
use motile_protocol::wire::{
    Access, Agent, AgentNotice, Ask, ItemKind, LinkActivity, Moving, NoticeEvent, Project, RunsOn, ServerMap, Subagent,
    Thread, ToolStatus,
};
use motile_protocol::{error_text, now};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::children::{start_call, wait_for};
use super::routines::RoutineTurn;
use super::{Hub, LINK_USE_TOLD_AFTER, Live, file_name};
use crate::links::Links;
use crate::mcp::{
    AgentStatus, AnswerAgent, ApproveAgent, CompactAgent, ForkThread, GitStatusOf, LinkPullRequest, MergeBack,
    MessageAgent, ReadPullRequest, ReadThread, StopAgent, ThreadQueue, UpdateThread,
};
use crate::store::Store;

const LINK_USE: &str = "link_use";
pub(super) const SERVER_MAP: &str = "server_map";
/// The caller's own thread, as the tools that read threads take it.
const CURRENT: &str = "current";
const NO_LINKS: &str = "This server can't reach the account's other servers.";
/// How long a notice that didn't arrive waits before it is sent again, at first and at most.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(300);
const REASON_CHARS: usize = 300;
const HOW_TO_USE: &str = "Give a motile tool `server`, a server's name or key, to use it on that server. A server \
     this one doesn't link to asks the user to link them first. Give start_agent or create_thread a group's name or id \
     to start on the member that runs the fewest threads.";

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
    /// The last notices of agents heard before the replies that started them, newest last.
    #[serde(skip)]
    early: Vec<EarlyNotice>,
}

impl LinkUse {
    pub(super) fn read(store: &Store) -> Self {
        store.setting(LINK_USE).and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }

    /// How many of the agents the thread's agent started on other servers still work: not those
    /// that wait for their usage limit to reset.
    pub(super) fn working_for(&self, thread_id: &str) -> u32 {
        self.agents.iter().filter(|agent| agent.parent_thread_id == thread_id && !agent.limited).count() as u32
    }
}

/// How many early notices are kept.
const EARLY_NOTICES: usize = 16;

struct EarlyNotice {
    server: String,
    thread_id: String,
    parent_thread_id: String,
    event: NoticeEvent,
    summary: Option<String>,
}

impl EarlyNotice {
    fn of(&self, agent: &RemoteAgent) -> bool {
        agent.is(&self.server, &self.thread_id, &self.parent_thread_id)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
struct RemoteAgent {
    server: String,
    thread_id: String,
    parent_thread_id: String,
    /// The call in the parent's transcript that started it.
    tool_id: Option<String>,
    /// It waits for its usage limit to reset, and doesn't count as working meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    limited: bool,
}

impl RemoteAgent {
    fn is(&self, server: &str, thread_id: &str, parent_thread_id: &str) -> bool {
        self.server == server && self.thread_id == thread_id && self.parent_thread_id == parent_thread_id
    }
}

/// Refuses a message to a thread that went on on another server.
pub(super) fn refuse_if_moved(live: &Live) -> anyhow::Result<()> {
    if live.stored.thread.moving.as_ref().is_some_and(|moving| moving.under_way) {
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
        self.share_groups();
        tokio::spawn(self.clone().keep_link_use_told());
        tokio::spawn(self.clone().deliver_link_notices(links.clone()));
        tokio::spawn(self.clone().deliver_queued_updates(links.clone()));
        tokio::spawn(self.clone().fetch_moved_media());
        tokio::spawn(self.clone().check_remote_agents(links.clone(), None));
        tokio::spawn(Self::say_back(links.clone()));
        tokio::spawn(Self::say_back_on_wake(links));
    }

    pub fn links(&self) -> Option<Arc<Links>> {
        self.links.get().cloned()
    }

    /// The link to a thread of this server, as an agent writes it for the user.
    pub fn thread_link(&self, thread_id: &str, title: &str) -> String {
        let links = self.links();
        motile_protocol::thread_links::link(links.as_ref().map(|links| links.me()), thread_id, title)
    }

    /// A Markdown link to a message of a thread here, or to `text` of it, which the clients show as a
    /// chip that brings it into sight. None on a server with no account.
    pub(super) fn message_link(&self, kind: Kind, thread_id: &str, item_id: &str, text: &str) -> Option<String> {
        quotes::link(kind, self.links()?.me(), thread_id, item_id, text)
    }

    /// The caller's thread: its own, or for an agent of another server, a thread as that agent's
    /// is, in the project here with the same repository as its own. A bot's chat, or a group
    /// chat's, is in no project: the one it is kept in holds no repository.
    pub(super) async fn own_thread(&self, caller: &Caller) -> anyhow::Result<Thread> {
        let Some((_, remote)) = &caller.remote else {
            let own = self.thread(&caller.thread_id).await.context("Your thread is no longer on your server.")?;
            return Ok(match self.calls_from_chat(caller) {
                true => Thread { project_id: String::new(), ..own },
                false => own,
            });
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

    /// Whether the caller is the agent of a bot's chat or a group chat of this server.
    pub(super) fn calls_from_chat(&self, caller: &Caller) -> bool {
        caller.remote.is_none() && self.slot(&caller.thread_id).is_some_and(|slot| slot.is_chat())
    }

    /// The project the caller names, or for a bot's agent that names none, "No project" by its folder.
    pub(super) fn project_for(&self, caller: &Caller, named: Option<String>) -> Option<String> {
        let named = named.filter(|named| !named.trim().is_empty());
        named.or_else(|| self.calls_from_chat(caller).then(|| self.no_project_folder.to_string_lossy().into_owned()))
    }

    /// Why the caller has no project to start in.
    pub(super) fn no_project(&self, caller: &Caller) -> &'static str {
        match self.calls_from_chat(caller) {
            true => "You are a bot, which has no project of its own.",
            false => "This server has no project with your repository.",
        }
    }

    /// Whether the caller's turn is a bot's routine, which may run while the user is away.
    pub(super) async fn in_routine(&self, caller: &Caller) -> bool {
        if let Some((_, remote)) = &caller.remote {
            return remote.routine;
        }
        let Some(live) = self.live(&caller.thread_id).await else { return false };
        live.routine.as_ref().is_some_and(RoutineTurn::runs)
    }

    /// Refuses to start an agent for a group chat's member: its notices would reach the group chat,
    /// whose members answer only the user and each other.
    pub(super) fn refuse_group_agents(&self, caller: &Caller) -> anyhow::Result<()> {
        let in_group = caller.remote.is_none() && self.slot(&caller.thread_id).is_some_and(|slot| slot.group.is_some());
        if in_group {
            bail!("A group chat can't wait on agents. Start a thread with create_thread instead.");
        }
        Ok(())
    }

    /// The thread `given` names for the caller to read: a thread of this server, a bot's chat by the
    /// bot's id or name, or a bot's own chat, by its id or, given none, as the chat it works in.
    /// `current` is the one the caller works in.
    pub(super) fn readable_thread(&self, caller: &Caller, given: &str) -> anyhow::Result<String> {
        let given = given.trim();
        let own = &caller.thread_id;
        if given == CURRENT {
            if caller.remote.is_some() {
                bail!("The thread you work in is on your own server. Leave out `server`.");
            }
            return Ok(own.clone());
        }
        let names_own = given.is_empty() || given == own || (given.len() >= 8 && own.starts_with(given));
        if self.calls_from_chat(caller) && names_own {
            return Ok(own.clone());
        }
        match self.thread_id_of(given) {
            Ok(thread_id) => Ok(thread_id),
            Err(error) => match self.bot_named(given) {
                Ok(bot) => Ok(bot.chat_id),
                Err(_) if !self.bot_name_taken(given) => Err(error),
                Err(named) => Err(named),
            },
        }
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

    pub(super) async fn server_name(&self, links: &Links, key: &str) -> String {
        let servers = links.access.account_servers().await;
        servers.get(key).map(|server| server.name.clone()).unwrap_or_else(|| key.chars().take(8).collect())
    }

    async fn in_no_project(&self, project_id: &str) -> bool {
        let projects = self.projects.lock().await;
        projects.iter().any(|project| project.id == project_id && self.is_no_project(project))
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
                request.thread_id = self.readable_thread(caller, &request.thread_id)?;
                // A few at a time, so that the agents reading threads leave readers to the clients.
                let _turn = self.thread_reads.acquire().await?;
                let (store, server) = (self.store.clone(), self.links().map(|links| links.me().to_string()));
                tokio::task::spawn_blocking(move || crate::mcp::read_thread(&store, server.as_deref(), &request))
                    .await??
            }
            "ask_bot" => self.ask_bot(caller, read(arguments)?).await?,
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
                let id = self.thread_id_of(&request.id)?;
                serde_json::to_value(self.message_child(caller, &id, request.text, request.chain).await?)?
            }
            "compact_agent" => {
                let request: CompactAgent = read(arguments)?;
                serde_json::to_value(self.compact_child(caller, &self.thread_id_of(&request.id)?).await?)?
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
            "fork_thread" => {
                let mut request: ForkThread = read(arguments)?;
                request.thread_id = thread_id(request.thread_id.take())?;
                self.fork_thread(caller, request).await?
            }
            "merge_back" => {
                let request: MergeBack = read(arguments)?;
                self.merge_thread_back(caller, &self.thread_id_of(&request.thread_id)?).await?
            }
            "list_threads" => self.list_threads(read(arguments)?).await?,
            "highlight_for_user" => self.highlight_for_user(caller, read(arguments)?).await?,
            "list_highlights" => self.list_highlights(caller, read(arguments)?).await?,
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
            super::server_groups::RUNNING_THREADS => json!({ "running": self.running_threads().await }),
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
        mut arguments: Value,
    ) -> anyhow::Result<Value> {
        let local = Caller::local(caller);
        if ["start_agent", "ask_bot", "message_agent"].contains(&tool) {
            self.refuse_group_agents(&local)?;
        }
        let own = self.thread(caller).await.context("Your thread is no longer on your server.")?;
        let names_none = arguments["project"].as_str().is_none_or(|named| named.trim().is_empty());
        let without_project = self.calls_from_chat(&local) || self.in_no_project(&own.project_id).await;
        if ["start_agent", "create_thread"].contains(&tool) && names_none && without_project {
            arguments["project"] = Value::String(super::NO_PROJECT.to_string());
        }
        let links = self.links().context(NO_LINKS)?;
        let name = self.server_name(&links, server).await;
        let routine = self.in_routine(&local).await;
        if !links.access.links_to(links.me(), server).await {
            if routine {
                bail!(
                    "Your server doesn't control {name} yet, and a routine doesn't stop to ask the user. Tell the \
                     user to link them."
                );
            }
            let reason = ["prompt", "text"].iter().find_map(|key| arguments[key].as_str()).map(cut);
            self.ask_to_link(caller, &links, server, &name, reason).await?;
        }
        let remote = RemoteCaller {
            thread_id: own.id.clone(),
            title: own.title.clone(),
            agent: own.agent,
            account: own.agent_account.clone(),
            model: own.model.clone().unwrap_or_default(),
            effort: Some(own.effort.clone().unwrap_or_default()),
            access: own.access,
            origin: self.project_origin(&own.project_id).await,
            routine,
            bot: self.caller_bot(&local).map(|bot| CallerBot { id: bot.id, name: bot.name, face: bot.face }),
        };
        let prompt = arguments["prompt"].as_str().map(|prompt| prompt.trim().to_string());
        if let Some(prompt) = prompt.as_ref().filter(|_| tool == "start_agent") {
            self.wait_for_start_call(&Caller::local(caller), prompt).await;
        }
        self.count_call(server, true);
        let named = match arguments["ids"].as_array() {
            Some(ids) => ids.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            None => arguments["id"].as_str().map(str::to_string).into_iter().collect::<Vec<_>>(),
        };
        if let [id] = &named[..]
            && ["message_agent", "compact_agent"].contains(&tool)
            && !id.trim().is_empty()
        {
            // What is heard of its next turn from now on is newer than the reply.
            self.change_link_use(|used| {
                used.early.retain(|early| {
                    !(early.server == server
                        && early.parent_thread_id == caller
                        && early.thread_id.starts_with(id.trim()))
                });
            });
        }
        let request = LinkRequest::Tool { caller: remote, tool: tool.to_string(), arguments };
        let reply = links.request(server, &request).await;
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
            LinkReply::Error { message } => {
                if let [id] = &named[..]
                    && STATE_TOOLS.contains(&tool)
                    && thread_gone(&message)
                {
                    self.forget_gone_agent(caller, server, id).await;
                }
                bail!(message)
            }
            other => bail!("{name} answered {other:?}."),
        };
        if let Some(prompt) = prompt.filter(|_| tool == "start_agent") {
            self.show_remote_start(caller, server, &prompt, &result).await?;
        }
        if STATE_TOOLS.contains(&tool)
            && let Err(error) = self.hear_remote_states(caller, server, tool, &result).await
        {
            tracing::warn!(caller, "couldn't keep how the agents on another server are doing: {error:#}");
        }
        Ok(result)
    }

    /// Keeps what the agent of `caller` heard of the agents it started on `server` in a tool's
    /// result, as a notice would have: it isn't told of them again.
    async fn hear_remote_states(&self, caller: &str, server: &str, tool: &str, result: &Value) -> anyhow::Result<()> {
        let states = match result {
            Value::Array(states) => states.iter().collect(),
            state => vec![state],
        };
        // Locked first, so that the thread counts its agents again before the link's use shows them gone.
        let live = self.live(caller).await;
        let mut heard = Vec::new();
        for state in states {
            let (Some(child), Some(status)) = (state["id"].as_str(), state["status"].as_str()) else { continue };
            let event = match event_of(status) {
                // It reports nothing more once stopped, which happens a moment after the reply.
                event if tool == "stop_agent" && !settled(event) => NoticeEvent::Stopped,
                event => event,
            };
            let summary = summary_of(state);
            if let Some(started) = self.note_remote_agent(server, caller, child, event, None) {
                heard.push((started, event, summary));
            } else if ["message_agent", "compact_agent"].contains(&tool) && !settled(event) {
                // Messaged again after it ended, it reports to its parent again.
                heard.extend(self.restart_remote_agent(server, caller, child, event, summary)?);
            }
        }
        if heard.is_empty() {
            return Ok(());
        }
        let Some(mut live) = live else { return Ok(()) };
        for (started, event, summary) in heard {
            self.show_heard(&mut live, Some(started), event, summary)?;
        }
        Ok(())
    }

    /// Notes what was heard of an agent `parent_thread_id` started on `server`: forgotten once it
    /// ended, and not counted as working while it waits for its usage limit. The agent as it was
    /// kept, when it was; a notice of one not kept yet is kept for the reply that starts it, which
    /// may still be on its way.
    fn note_remote_agent(
        &self,
        server: &str,
        parent_thread_id: &str,
        thread_id: &str,
        event: NoticeEvent,
        notice: Option<&AgentNotice>,
    ) -> Option<RemoteAgent> {
        let (mut started, mut changed) = (None, false);
        self.change_link_use(|used| {
            let Some(index) = used.agents.iter().position(|agent| agent.is(server, thread_id, parent_thread_id)) else {
                if let Some(notice) = notice {
                    if used.early.len() == EARLY_NOTICES {
                        used.early.remove(0);
                    }
                    used.early.push(EarlyNotice {
                        server: server.to_string(),
                        thread_id: thread_id.to_string(),
                        parent_thread_id: parent_thread_id.to_string(),
                        event,
                        summary: notice.summary.clone(),
                    });
                }
                return;
            };
            started = Some(used.agents[index].clone());
            let limited = event == NoticeEvent::Limited;
            let is = |agent: &RemoteAgent| agent.is(server, thread_id, parent_thread_id);
            if settled(event) {
                used.agents.retain(|agent| !is(agent));
                changed = true;
            } else if used.agents.iter().any(|agent| is(agent) && agent.limited != limited) {
                used.agents.iter_mut().filter(|agent| is(agent)).for_each(|agent| agent.limited = limited);
                changed = true;
            }
        });
        if changed {
            self.keep_link_use();
        }
        started
    }

    /// Forgets the agent `caller` started on `server` whose thread is no longer there, by its id or
    /// the start of it: it reports nothing more.
    async fn forget_gone_agent(&self, caller: &str, server: &str, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        let kept = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).agents.clone();
        let named = kept.iter().filter(|agent| {
            agent.server == server && agent.parent_thread_id == caller && agent.thread_id.starts_with(id)
        });
        let named: BTreeSet<&String> = named.map(|agent| &agent.thread_id).collect();
        let [gone] = &named.into_iter().collect::<Vec<_>>()[..] else { return };
        let live = self.live(caller).await;
        let started = self.note_remote_agent(server, caller, gone, NoticeEvent::Stopped, None);
        let Some(mut live) = live else { return };
        if let Err(error) = self.show_heard(&mut live, started, NoticeEvent::Stopped, None) {
            tracing::warn!(caller, "couldn't forget an agent whose thread is gone: {error:#}");
        }
    }

    /// Keeps the agent as `event` says, forgotten once it ended, or as a notice heard before the
    /// reply says, which is newer. What it is kept as and what it said, and the calls that started
    /// it before, of a retry of the same start.
    fn keep_remote_agent(
        &self,
        started: RemoteAgent,
        event: NoticeEvent,
        summary: Option<String>,
    ) -> (NoticeEvent, Option<String>, Vec<String>) {
        let (mut kept, mut before) = ((event, summary), Vec::new());
        self.change_link_use(|used| {
            if let Some(index) = used.early.iter().rposition(|notice| notice.of(&started)) {
                let notice = used.early.remove(index);
                kept = (notice.event, notice.summary);
            }
            used.early.retain(|notice| !notice.of(&started));
            let is = |agent: &RemoteAgent| agent.is(&started.server, &started.thread_id, &started.parent_thread_id);
            let calls = used.agents.iter().filter(|agent| is(agent)).filter_map(|agent| agent.tool_id.clone());
            before = calls.filter(|tool_id| started.tool_id.as_ref() != Some(tool_id)).collect();
            used.agents.retain(|agent| !is(agent));
            if !settled(kept.0) {
                used.agents.push(RemoteAgent { limited: kept.0 == NoticeEvent::Limited, ..started });
            }
        });
        self.keep_link_use();
        (kept.0, kept.1, before)
    }

    /// Keeps again an agent that `parent_thread_id` started on `server` with the call its
    /// transcript has, which ended and works again.
    fn restart_remote_agent(
        &self,
        server: &str,
        parent_thread_id: &str,
        thread_id: &str,
        event: NoticeEvent,
        summary: Option<String>,
    ) -> anyhow::Result<Option<(RemoteAgent, NoticeEvent, Option<String>)>> {
        let calls = self.store.agent_calls_before(parent_thread_id, u64::MAX)?;
        let started = calls.iter().find(|item| {
            let ItemKind::Tool { call } = &item.kind else { return false };
            let runs_on = call.agent.as_ref().and_then(|agent| agent.runs_on.as_ref());
            runs_on.is_some_and(|on| on.server.as_deref() == Some(server) && on.thread_id.as_deref() == Some(thread_id))
        });
        let Some(item) = started else { return Ok(None) };
        let agent = RemoteAgent {
            server: server.to_string(),
            thread_id: thread_id.to_string(),
            parent_thread_id: parent_thread_id.to_string(),
            tool_id: Some(item.id.clone()),
            limited: false,
        };
        let (event, summary, _) = self.keep_remote_agent(agent.clone(), event, summary);
        Ok(Some((agent, event, summary)))
    }

    /// Shows on the call that started the agent what was heard of it, and counts the agents again.
    fn show_heard(
        &self,
        live: &mut Live,
        started: Option<RemoteAgent>,
        event: NoticeEvent,
        summary: Option<String>,
    ) -> anyhow::Result<()> {
        if let Some(tool_id) = started.and_then(|started| started.tool_id) {
            live.change_tool(&self.store, &tool_id, |call| {
                let Some(agent) = call.agent.as_mut() else { return false };
                told(agent, event, summary.clone());
                true
            })?;
        }
        self.count_agents(live);
        Ok(())
    }

    /// Asks the other servers how the agents kept as started there are doing, once the links are
    /// known, or only `server` once it says it is back: what this server missed meanwhile, or heard
    /// before it kept their states.
    pub(super) async fn check_remote_agents(self: Arc<Self>, links: Arc<Links>, server: Option<String>) {
        links.access.settled().await;
        let kept = self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).agents.clone();
        // One agent a call, so that one whose thread is gone is forgotten without the others.
        for agent in kept.into_iter().filter(|agent| server.as_ref().is_none_or(|server| agent.server == *server)) {
            if !links.access.links_to(links.me(), &agent.server).await {
                continue;
            }
            let (hub, links) = (self.clone(), links.clone());
            tokio::spawn(async move { hub.check_remote_agent(&links, agent).await });
        }
    }

    /// Asks as no thread of this server how the agent is doing, which its server reads without
    /// taking it as told to the agent that started it.
    async fn check_remote_agent(&self, links: &Links, agent: RemoteAgent) {
        let (parent, server) = (agent.parent_thread_id.as_str(), agent.server.as_str());
        if self.live(parent).await.is_none() {
            // Its parent is gone, which nothing will tell of it.
            self.note_remote_agent(server, parent, &agent.thread_id, NoticeEvent::Stopped, None);
            return;
        }
        let caller = RemoteCaller {
            thread_id: String::new(),
            title: String::new(),
            agent: Agent::Claude,
            account: String::new(),
            model: String::new(),
            effort: None,
            access: Access::Supervised,
            origin: None,
            routine: true,
            bot: None,
        };
        let arguments = json!({ "ids": [agent.thread_id] });
        let request = LinkRequest::Tool { caller, tool: "agent_status".to_string(), arguments };
        match links.request(server, &request).await {
            Ok(LinkReply::Tool { result }) => {
                if let Err(error) = self.hear_remote_states(parent, server, "agent_status", &result).await {
                    tracing::warn!(parent, "couldn't keep how an agent on another server is doing: {error:#}");
                }
            }
            Ok(LinkReply::Error { message }) if thread_gone(&message) => {
                self.forget_gone_agent(parent, server, &agent.thread_id).await;
            }
            Ok(other) => tracing::info!(server, "asked how an agent is doing, a server answered {other:?}"),
            Err(error) => tracing::debug!(server, "couldn't ask how an agent on another server is doing: {error:#}"),
        }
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
        let Some(mut live) = self.live(caller).await else { return Ok(()) };
        let tool_id = start_call(&live, prompt);
        let started = RemoteAgent {
            server: server.to_string(),
            thread_id: child.to_string(),
            parent_thread_id: caller.to_string(),
            tool_id: tool_id.clone(),
            limited: false,
        };
        let event = event_of(state["status"].as_str().unwrap_or("running"));
        let (event, summary, before) = self.keep_remote_agent(started, event, summary_of(state));
        let agent = match state["agent"].as_str() {
            Some("Codex") => Agent::Codex,
            Some("Antigravity") => Agent::Antigravity,
            Some("OpenCode") => Agent::OpenCode,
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
        told(&mut agent, event, summary.clone());
        if let Some(tool_id) = &tool_id {
            live.change_tool(&self.store, tool_id, |call| {
                call.agent = Some(agent);
                true
            })?;
        }
        for tool_id in before {
            let started = RemoteAgent { tool_id: Some(tool_id), ..RemoteAgent::default() };
            self.show_heard(&mut live, Some(started), event, summary.clone())?;
        }
        self.count_agents(&mut live);
        Ok(())
    }

    /// The account's servers, whether this one links to each, answers and has agents there, and
    /// its server groups.
    pub async fn list_servers(&self) -> anyhow::Result<Value> {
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
        let groups = self.groups_json(&links).await;
        if groups.is_empty() {
            return Ok(json!({"servers": listed, "note": HOW_TO_USE}));
        }
        Ok(json!({"servers": listed, "groups": groups, "note": HOW_TO_USE}))
    }

    /// Has the thread wait for the user to move it to `server`; allowed, it moves once its turn ends.
    pub async fn ask_to_move(
        self: &Arc<Self>,
        caller: &str,
        server: &str,
        reason: Option<String>,
    ) -> anyhow::Result<Value> {
        let links = self.links().context(NO_LINKS)?;
        let name = self.server_name(&links, server).await;
        let linked = links.access.links_to(links.me(), server).await;
        let ask = MoveAsk { to: server.to_string(), linked, reason: reason.as_deref().map(cut) };
        if self.ask_user(caller, MOVE_ASK_TOOL.to_string(), serde_json::to_string(&ask)?).await.is_none() {
            bail!("The user didn't move this thread to {name}. Go on here.");
        }
        let mut live = self.live_or(caller, "Your thread is no longer on your server.").await?;
        live.stored.thread.moving = Some(Moving { to: server.to_string(), under_way: false });
        self.announce(&live.stored.thread);
        self.move_if_idle(&mut live);
        Ok(
            json!({"moves_to": name, "note": "The user allowed it. The thread moves there with your work once your turn \
            ends: end your turn now, and go on there."}),
        )
    }

    /// How many of the agents the thread's agent started on other servers still work: not those
    /// that wait for their usage limit to reset.
    pub(super) fn agents_elsewhere(&self, thread_id: &str) -> u32 {
        self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).working_for(thread_id)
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
            tokio::spawn(async move {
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
        for agent in used.agents.iter().filter(|agent| !agent.limited) {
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

    /// Changes what this server's agents do on other servers, which is kept and told the clients
    /// a moment later, once for every change meanwhile.
    fn change_link_use(&self, change: impl FnOnce(&mut LinkUse)) {
        change(&mut self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        self.link_use_changed.notify_one();
    }

    /// Keeps the agents started on other servers at once, so that their parents still hear how
    /// they did after a restart.
    fn keep_link_use(&self) {
        let kept = serde_json::to_string(&*self.link_use.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        if let Err(error) = self.store.set_setting(LINK_USE, Some(&kept.unwrap_or_default())) {
            tracing::warn!("couldn't keep what the agents do on other servers: {error:#}");
        }
    }

    async fn keep_link_use_told(self: Arc<Self>) {
        loop {
            self.link_use_changed.notified().await;
            tokio::time::sleep(LINK_USE_TOLD_AFTER).await;
            self.keep_link_use();
            self.announce_server();
        }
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
        ended: Option<(String, f64)>,
    ) -> anyhow::Result<()> {
        let key = Some(super::new_id());
        let parent_thread_id = parent_thread_id.to_string();
        let (turn, ended_at) = ended.unzip();
        let request = LinkRequest::Notice { parent_thread_id, notice, text, key, turn, ended_at };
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
                match links.request(&server, &request).await {
                    Ok(LinkReply::Ok) => {}
                    Ok(LinkReply::Error { message }) => tracing::warn!(server, "a notice was refused: {message}"),
                    Ok(LinkReply::Retry { message }) if !self.store.link_notice_older_than(id, GIVE_UP_AFTER) => {
                        tracing::debug!(server, "a notice is to be sent again: {message}");
                        unreached.insert(server);
                        continue;
                    }
                    Ok(LinkReply::Retry { message }) => {
                        tracing::warn!(server, "a notice couldn't be heard for a day, and is let go: {message}");
                    }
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

    /// `hear_notice`, once for each `key`: a notice sent again, its answer lost on the way, is only
    /// answered.
    async fn hear_notice_once(
        self: &Arc<Self>,
        from: &str,
        parent_thread_id: &str,
        heard: Heard,
        key: Option<&str>,
    ) -> anyhow::Result<()> {
        let Some(key) = key else { return self.hear_notice(from, parent_thread_id, heard).await };
        let id = (from.to_string(), key.to_string());
        let one = self.lock_hearing().entry(id.clone()).or_default().clone();
        let heard = {
            let _hearing = one.lock().await;
            if self.store.heard_link_notice(from, key)? {
                Ok(())
            } else {
                // Kept as heard once it has been, so that one lost on the way is heard when it comes again.
                let heard = self.hear_notice(from, parent_thread_id, heard).await;
                if heard.is_ok() {
                    self.store.note_link_notice_heard(from, key)?;
                }
                heard
            }
        };
        let mut hearing = self.lock_hearing();
        if hearing.get(&id).is_some_and(|kept| Arc::ptr_eq(kept, &one) && Arc::strong_count(kept) == 2) {
            hearing.remove(&id);
        }
        heard
    }

    fn lock_hearing(&self) -> std::sync::MutexGuard<'_, Hearing> {
        self.hearing.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Tells the agent of `parent_thread_id` what happened to an agent it started on `from`.
    async fn hear_notice(self: &Arc<Self>, from: &str, parent_thread_id: &str, heard: Heard) -> anyhow::Result<()> {
        let Heard { notice, text, turn, key } = heard;
        let notice = AgentNotice { server: Some(from.to_string()), ..notice };
        const GONE: &str = "That thread is no longer on this server.";
        if notice.event == NoticeEvent::Working {
            let live = self.live(parent_thread_id).await;
            let started =
                self.note_remote_agent(from, parent_thread_id, &notice.thread_id, notice.event, Some(&notice));
            let mut live = live.context(GONE)?;
            return self.show_heard(&mut live, started, notice.event, None);
        }
        if notice.journal_only {
            // Only for the journal: of a turn the agent that started it saw, or wasn't told of. What
            // this server keeps of the agent changes with what it is told.
            let live = self.live_or(parent_thread_id, GONE).await?;
            return self.journal_heard(&live, &notice, from, turn).await;
        }
        // Forgotten even when the parent is gone, as a deleted bot's chat is.
        let early = notice.bot.is_none().then_some(&notice);
        let live = self.live(parent_thread_id).await;
        let started = self.note_remote_agent(from, parent_thread_id, &notice.thread_id, notice.event, early);
        let mut live = live.context(GONE)?;
        self.show_heard(&mut live, started, notice.event, notice.summary.clone())?;
        // Kept for the journal before the agent is told: the whole notice comes again when it can't be.
        self.journal_heard(&live, &notice, from, turn).await?;
        let Some(key) = key else { return self.tell(&mut live, notice, text) };
        // Told as the message `key`: one sent again after the server stopped as it was told isn't
        // told twice.
        let told =
            live.queued.iter().any(|queued| queued.id == key) || self.store.item(parent_thread_id, &key)?.is_some();
        if told {
            return Ok(());
        }
        self.tell_as(&mut live, notice, text, key)
    }

    /// Adds what the notice from `from` says to the journal of the bot whose chat `live` is.
    async fn journal_heard(
        &self,
        live: &Live,
        notice: &AgentNotice,
        from: &str,
        turn: Option<(String, f64)>,
    ) -> anyhow::Result<()> {
        if live.stored.bot_id.is_none() {
            return Ok(());
        }
        let name = match self.links() {
            Some(links) => self.server_name(&links, from).await,
            None => from.chars().take(8).collect(),
        };
        let turn = turn.as_ref().map(|(turn, at)| (turn.as_str(), *at));
        self.note_in_journal(live, notice, &name, turn)
    }

    /// Answers a request of another server of the account, along a link the account has: a call or
    /// a move from a server that links to this one, a notice or a moved thread's file from one this
    /// one links to.
    pub async fn answer_link(self: &Arc<Self>, from: &str, request: LinkRequest, recv: &mut RecvStream) -> LinkReply {
        let Some(links) = self.links() else { return LinkReply::Error { message: NO_LINKS.to_string() } };
        let me = links.me().to_string();
        if let Some(reply) = self.hear_update(from, &request).await {
            return reply;
        }
        let (source, target) = match &request {
            LinkRequest::Tool { .. } | LinkRequest::Move { .. } | LinkRequest::Moved { .. } => (from, me.as_str()),
            LinkRequest::Notice { .. } | LinkRequest::Media { .. } => (me.as_str(), from),
            LinkRequest::Ping | LinkRequest::Update { .. } | LinkRequest::Back => return LinkReply::Ok,
        };
        if !links.access.links_to(source, target).await {
            // The user may have just drawn it.
            links.access.refresh().await;
        }
        if !links.access.links_to(source, target).await {
            let message = "These servers aren't linked that way.".to_string();
            return match request {
                // They may be linked again.
                LinkRequest::Media { .. } => LinkReply::Retry { message },
                _ => LinkReply::Error { message },
            };
        }
        let answered = match request {
            LinkRequest::Tool { caller, tool, arguments } => {
                let caller = Caller { thread_id: caller.thread_id.clone(), remote: Some((from.to_string(), caller)) };
                self.run_tool(&caller, &tool, arguments).await.map(|result| LinkReply::Tool { result })
            }
            LinkRequest::Notice { parent_thread_id, notice, text, key, turn, ended_at } => {
                let turn = turn.map(|turn| (turn, ended_at.unwrap_or_else(now)));
                let heard = Heard { notice, text, turn, key: key.clone() };
                if self.live(&parent_thread_id).await.is_none() {
                    // The agent to tell is gone: there is no one to tell, then or later.
                    return LinkReply::Error { message: "That thread is no longer on this server.".to_string() };
                }
                // What fails on the way is this server's own, such as its database: told again later.
                let heard = self.hear_notice_once(from, &parent_thread_id, heard, key.as_deref()).await;
                heard.context(TryAgain).map(|_| LinkReply::Ok)
            }
            LinkRequest::Move { moved } => {
                self.receive_move(from, *moved, recv).await.map(|thread_id| LinkReply::Moved { thread_id })
            }
            LinkRequest::Moved { thread_id } => self.moved_here(from, &thread_id).await,
            LinkRequest::Media { id, .. } => self.offer_media(from, &id),
            LinkRequest::Ping | LinkRequest::Update { .. } | LinkRequest::Back => Ok(LinkReply::Ok),
        };
        answered.unwrap_or_else(|error| match error.downcast_ref::<TryAgain>() {
            Some(_) => LinkReply::Retry { message: error_text(&error) },
            None => LinkReply::Error { message: error_text(&error) },
        })
    }

    pub(super) fn server_map(&self) -> ServerMap {
        self.server_map.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Keeps where the servers sit on the links canvas, unless the server already has a newer copy.
    pub fn set_server_map(&self, map: ServerMap) -> anyhow::Result<()> {
        if map.changed_at <= self.server_map().changed_at {
            return Ok(());
        }
        self.store.set_setting(SERVER_MAP, Some(&serde_json::to_string(&map)?))?;
        *self.server_map.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = map;
        self.announce_server();
        Ok(())
    }
}

fn read<T: DeserializeOwned>(arguments: Value) -> anyhow::Result<T> {
    serde_json::from_value(arguments).context("Those arguments don't fit the tool.")
}

/// The tools whose results say how the agents they name are doing.
const STATE_TOOLS: [&str; 6] =
    ["agent_status", "message_agent", "compact_agent", "answer_agent", "approve_agent", "stop_agent"];

/// Whether a server's error says the thread named is no longer there.
fn thread_gone(message: &str) -> bool {
    let gone = ["has no thread", "thread is gone", "thread is on another", "thread moved to another"];
    gone.iter().any(|says| message.contains(says))
}

fn settled(event: NoticeEvent) -> bool {
    matches!(event, NoticeEvent::Finished | NoticeEvent::Failed | NoticeEvent::Stopped)
}

/// What an agent's state, as the tools on another server say it, tells of it.
fn event_of(status: &str) -> NoticeEvent {
    match status {
        "finished" => NoticeEvent::Finished,
        "failed" => NoticeEvent::Failed,
        "stopped" => NoticeEvent::Stopped,
        "asking" => NoticeEvent::Asked,
        "needs_approval" => NoticeEvent::NeedsApproval,
        "waiting_for_usage_limit" => NoticeEvent::Limited,
        "running" => NoticeEvent::Working,
        _ => NoticeEvent::Unknown,
    }
}

fn summary_of(state: &Value) -> Option<String> {
    state["reply"].as_str().or(state["error"].as_str()).map(str::to_string)
}

/// Shows on the call that started an agent what was last heard of it.
fn told(agent: &mut Subagent, event: NoticeEvent, summary: Option<String>) {
    let settled = settled(event);
    agent.status = match event {
        NoticeEvent::Finished => ToolStatus::Succeeded,
        NoticeEvent::Failed | NoticeEvent::Stopped => ToolStatus::Failed,
        _ => ToolStatus::Running,
    };
    agent.stopped = event == NoticeEvent::Stopped;
    if agent.limited && event == NoticeEvent::Working {
        agent.progress = None;
    }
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
        user_messages: 0,
        turn_ended_at: None,
        last_run: None,
        pull_request: None,
        watching: false,
        git_stage: None,
        interruption: None,
        parent: None,
        moving: None,
        moved_to: None,
        moved_from: None,
        forked_from: None,
        merging: None,
        server_group: None,
        terminals: Vec::new(),
        dialogs: Vec::new(),
        goal: None,
        rev: 0,
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(REASON_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// How long a notice the other server can't hear yet is sent again for, in seconds.
const GIVE_UP_AFTER: f64 = 24.0 * 60.0 * 60.0;

/// What another server asked couldn't be done now, but can be later: it is to send it again.
#[derive(Debug)]
pub(super) struct TryAgain;

impl std::fmt::Display for TryAgain {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Try again later.")
    }
}

/// The notices of other servers being heard, by server and key, each held while it is.
pub(super) type Hearing = HashMap<(String, String), Arc<tokio::sync::Mutex<()>>>;

/// A notice another server sent, with what its agent is told and the turn it tells of.
struct Heard {
    notice: AgentNotice,
    text: String,
    /// The turn it tells the end of, and when that was.
    turn: Option<(String, f64)>,
    /// The same each time it is sent.
    key: Option<String>,
}
