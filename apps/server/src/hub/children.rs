//! The agents an agent starts through the `motile` MCP server, on any of your server's accounts.
//! Each works in a thread of its own, which knows the thread and the tool call that started it.
//! That tool call follows how the agent is doing, and the agent that started it is told when the
//! turn it gave the thread ends, when the thread asks a question, or when a thread with full access
//! waits for a tool call to be allowed, unless a call of its own was waiting for just that. The same
//! tools follow and drive any other thread of your server that has no more access than the caller.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::models::is_named;
use motile_protocol::now;
use motile_protocol::wire::{
    Access, Actor, Agent, AgentAccount, AgentNotice, Approval, Ask, Interruption, ItemKind, Message, NewThread,
    NewWorktree, NoticeEvent, Queued, RunsOn, ServerReason, Subagent, Thread, ThreadParent, ToolCall, ToolStatus,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::{Caller, Hub, Live, NewMessage, Slot, TitleSource, agent_name, new_id, plain_message, thread_worktree};
use crate::mcp::StartAgent;
use crate::reply_line::reply_line;
use crate::{bot_memory, git};

/// The tool call that starts an agent, whatever the agent calls the server.
const START_TOOL: &str = "__start_agent";
pub const WAIT: Duration = Duration::from_secs(600);
pub const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// How long a call that starts an agent waits for its own tool call to show in the transcript.
const LINK_WITHIN: Duration = Duration::from_secs(3);
const LINK_EVERY: Duration = Duration::from_millis(50);
/// How much of a reply a notice or an answer carries; `read_thread` reads the rest.
pub(super) const NOTICE_REPLY_CHARS: usize = 6000;
const STATE_REPLY_CHARS: usize = 20_000;
/// How much of a tool call's input an approval shows.
const APPROVAL_INPUT_CHARS: usize = 4000;
const PROGRESS_CHARS: usize = 120;
/// How much of a reply the notice of it shows.
pub(super) const SUMMARY_CHARS: usize = PROGRESS_CHARS * 2;

#[derive(Serialize, Clone)]
pub struct ChildState {
    pub id: String,
    pub title: String,
    /// The thread's link, which the user's clients show as its chip.
    pub link: String,
    pub agent: &'static str,
    /// The account's name, when its agent has more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub model: Option<String>,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What it asks, while it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub questions: Option<Value>,
    /// The tool call it waits to have allowed, while it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<Value>,
    /// When its usage limit resets, while it waits for that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_resets: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wait_timed_out: bool,
    #[serde(flatten)]
    pub work: Work,
}

/// How far the thread's agent has got, as the clients' Agents view shows it.
#[derive(Serialize, Clone, Default)]
pub struct Work {
    /// The tool calls of its own the transcript has.
    pub tools: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    /// What it is doing now, while it works or waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// How long it has worked since it started, or worked until its last turn ended.
    pub elapsed_seconds: u64,
}

/// How much of its model's context the session the thread resumes takes, as its agent last said.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ContextUse {
    pub tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u64>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    NeedsApproval,
    Asking,
    WaitingForUsageLimit,
    Finished,
    Failed,
    Stopped,
}

impl Status {
    fn settled(self) -> bool {
        matches!(self, Self::Finished | Self::Failed | Self::Stopped)
    }
}

/// The threads under `thread_id`, deepest first; with `side_chats`, its side chats and theirs too.
fn descendants_in(threads: &HashMap<String, Slot>, thread_id: &str, side_chats: bool) -> Vec<String> {
    let mut found = Vec::new();
    for (id, slot) in threads {
        let under = |parent: &ThreadParent| parent.thread_id == thread_id && parent.server.is_none();
        if slot.parent.as_ref().is_some_and(|parent| under(parent) && (side_chats || !parent.side)) {
            found.extend(descendants_in(threads, id, side_chats));
            found.push(id.clone());
        }
    }
    found
}

/// Counts a call that waits for agents while it does; the agents are looked at again once it no
/// longer waits, for what it didn't take.
struct Waiting {
    hub: Arc<Hub>,
    ids: Vec<String>,
}

impl Waiting {
    fn new(hub: &Arc<Hub>, ids: &[String]) -> Self {
        let mut waiting = hub.lock_waiting();
        for id in ids {
            *waiting.entry(id.clone()).or_default() += 1;
        }
        Self { hub: hub.clone(), ids: ids.to_vec() }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut waiting = self.hub.lock_waiting();
        for id in &self.ids {
            if let Some(count) = waiting.get_mut(id) {
                *count -= 1;
                if *count == 0 {
                    waiting.remove(id);
                }
            }
        }
        drop(waiting);
        for id in &self.ids {
            let _ = self.hub.children_changed.send(id.clone());
        }
    }
}

/// How the gateway's accounts work, said to an agent that lists the accounts while there is a gateway.
const GATEWAY_ACCOUNTS: &str = "Accounts with \"gateway\": true run on your gateway. The one named Gateway, \
     not pinned, puts each agent on whichever of the gateway's accounts has room for it and moves it when \
     that account runs out. Each pinned one is one of the gateway's accounts: an agent started on it stays \
     there, and stops when that account reaches its limit. Gateway suits most work. Pin an agent when \
     choosing its account yourself is better: one the user named, one with more of its limits left, or a \
     different account for each of several agents. Claude Code's and Codex's are both named Gateway, so \
     give `agent` with the name, or the id.";

impl Hub {
    /// What the first tool call the thread waits to have allowed does, as the transcript words it.
    pub async fn waiting_call(&self, thread_id: &str) -> Option<String> {
        let live = self.live(thread_id).await?;
        let approval = live.activity.approvals.first()?;
        let call = ToolCall {
            id: approval.id.clone(),
            name: approval.tool_name.clone(),
            input: approval.input.clone(),
            output: None,
            status: ToolStatus::Running,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        Some(doing(&call, &live.stored.thread.cwd))
    }

    /// The threads the thread's agent started and its side chats, theirs before them, deepest first.
    pub(super) fn descendants(&self, thread_id: &str) -> Vec<String> {
        descendants_in(&self.lock_threads(), thread_id, true)
    }

    /// The threads the thread's agent started, theirs before them, deepest first: not its side
    /// chats, which the user keeps going beside it.
    pub(super) fn started_descendants(&self, thread_id: &str) -> Vec<String> {
        descendants_in(&self.lock_threads(), thread_id, false)
    }

    /// Whether the caller's agent may drive the thread: one it started, or another of your server's
    /// with no more access than it has.
    pub(super) async fn reach(&self, caller: &Caller, thread_id: &str) -> anyhow::Result<()> {
        if self.in_routine(caller).await && !self.started_under(thread_id, caller) {
            bail!("While a routine runs, you only drive the threads you started.");
        }
        if self.started_under(thread_id, caller) {
            return Ok(());
        }
        if caller.remote.is_none() && thread_id == caller.thread_id {
            bail!("That is your own thread.");
        }
        let own = self.own_thread(caller).await?;
        let thread = self.thread(thread_id).await.context("Your server has no thread with that id.")?;
        if rank(thread.access) > rank(own.access) {
            bail!("That thread has more access than you have, so only the user can drive it.");
        }
        Ok(())
    }

    /// Whether the caller's agent started the thread itself and hears of its turns, so that it steers it.
    fn drives(&self, thread_id: &str, caller: &Caller) -> bool {
        self.reports_to_caller(thread_id, caller) && self.started_under(thread_id, caller)
    }

    /// Whether the caller's agent is the one told of the thread's turns.
    fn reports_to_caller(&self, thread_id: &str, caller: &Caller) -> bool {
        let reports = self.lock_threads().get(thread_id).and_then(Slot::reports_to);
        reports
            .is_some_and(|parent| parent.thread_id == caller.thread_id && parent.server.as_deref() == caller.server())
    }

    /// Whether the caller's agent started the thread, with start_agent or create_thread, or
    /// started one that did, at any depth. Where a thread sits (`parent`) doesn't say: the user's
    /// threads, subthreads or not, no agent started.
    pub(super) fn started_under(&self, thread_id: &str, caller: &Caller) -> bool {
        let threads = self.lock_threads();
        let starter = |id: &str| {
            let slot = threads.get(id)?;
            Some((slot.started_by.clone()?, slot.started_on.clone()))
        };
        let mut seen = HashSet::new();
        let mut found = starter(thread_id);
        while let Some((id, on)) = found {
            if id == caller.thread_id && on.as_deref() == caller.server() {
                return true;
            }
            if on.is_some() {
                return false;
            }
            if !seen.insert(id.clone()) {
                return false;
            }
            found = starter(&id);
        }
        false
    }

    fn lock_waiting(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.waiting_on.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The account's name, when its agent has more than one.
    pub(super) fn account_name(&self, account: &AgentAccount) -> Option<String> {
        let accounts = self.agent_accounts();
        let several = accounts.iter().filter(|kept| kept.agent == account.agent).count() > 1;
        several.then(|| account.name.clone())
    }

    /// What a thread on the account runs on, as its agent's row names it, without its model: through
    /// the gateway, the gateway's account it is pinned to, or the one that last answered it.
    pub(super) fn shown_account(&self, thread_id: &str, account: &AgentAccount) -> RunsOn {
        let shown = |name, gateway, pinned| RunsOn {
            agent: account.agent,
            model: None,
            account: name,
            gateway,
            pinned,
            thread_id: None,
            server: None,
        };
        if !account.gateway {
            return shown(self.account_name(account), false, false);
        }
        if account.pin.is_some() {
            return shown(Some(account.name.clone()), true, true);
        }
        let Some(way) = self.gateway.get() else { return shown(None, true, false) };
        let placed = way.tunnel.placed(thread_id);
        let name =
            placed.and_then(|id| way.pool().into_iter().find(|pooled| pooled.id == id).map(|pooled| pooled.name));
        shown(name, true, false)
    }

    pub(super) fn lock_started(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), String>> {
        self.started.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Your server's accounts an agent can start agents on, with their models and how much of
    /// their plans they have used.
    pub async fn accounts_for(self: &Arc<Self>, caller: &Caller) -> anyhow::Result<Value> {
        self.follow_gateway().await;
        let own = self.own_thread(caller).await?;
        let own = self.account_of(&own).id;
        let limits = match self.limits().await {
            Message::Limits { agents, .. } => agents,
            _ => Vec::new(),
        };
        let models = self.models();
        let accounts: Vec<Value> = self
            .agent_accounts()
            .into_iter()
            .map(|account| {
                let models: Vec<Value> = models
                    .iter()
                    .filter(|model| model.account == account.id)
                    .map(|model| {
                        let mut told = json!({"id": model.id, "name": model.name, "efforts": model.efforts,
                                              "default_effort": model.default_effort});
                        if !model.contexts.is_empty() {
                            told["contexts"] = json!(model.contexts);
                        }
                        told
                    })
                    .collect();
                let read = limits.iter().find(|read| read.agent == account.agent && read.account_name == account.name);
                let windows = read.map(|read| read.windows.iter().map(window_json).collect::<Vec<_>>());
                let resets: Vec<Value> = read.into_iter().flat_map(|read| &read.resets).map(reset_json).collect();
                json!({
                    "id": account.id,
                    "name": account.name,
                    "agent": agent_key(account.agent),
                    "yours": caller.remote.is_none() && account.id == own,
                    "signed_in_as": account.email,
                    "plan": account.plan,
                    "installed": self.environment.executable(account.agent).is_some(),
                    "models": models,
                    "limits": windows,
                    "resets": resets,
                    "gateway": account.gateway,
                    "pinned": account.pin.is_some(),
                })
            })
            .collect();
        let has_gateway = accounts.iter().any(|account| account["gateway"] == true);
        match has_gateway {
            true => Ok(json!({ "accounts": accounts, "gateway": GATEWAY_ACCOUNTS })),
            false => Ok(json!({ "accounts": accounts })),
        }
    }

    /// Spends one of the limit resets of the account `named`, or the caller's, `reset` or the first
    /// it can use now. What the account has used and the resets it has left, read again.
    pub async fn use_reset_for(
        self: &Arc<Self>,
        caller: &str,
        named: Option<&str>,
        reset: Option<&str>,
    ) -> anyhow::Result<Value> {
        let own = self.thread(caller).await.context("Your thread is no longer on your server.")?;
        let account = self.pick_account(&own, named, None)?;
        let held = |agents: &[motile_protocol::wire::AgentLimits]| {
            let read = agents.iter().find(|read| read.agent == account.agent && read.account_name == account.name);
            read.map(|read| read.resets.clone()).unwrap_or_default()
        };
        let reset = match reset.map(str::trim).filter(|reset| !reset.is_empty()) {
            Some(reset) => reset.to_string(),
            None => {
                let agents = match self.limits().await {
                    Message::Limits { agents, .. } => agents,
                    _ => Vec::new(),
                };
                let usable = held(&agents).into_iter().find(|reset| reset.usable && reset.left > 0);
                let usable = usable.with_context(|| format!("{} has no reset it can use now.", account.name))?;
                usable.id
            }
        };
        let agents = self.use_limit_reset(&account.id, &reset).await?;
        let read = agents.iter().find(|read| read.agent == account.agent && read.account_name == account.name);
        let windows = read.map(|read| read.windows.iter().map(window_json).collect::<Vec<_>>());
        let left: Vec<Value> = held(&agents).iter().map(reset_json).collect();
        Ok(json!({"used": true, "account": account.name, "limits": windows, "resets": left}))
    }

    /// Starts an agent in a thread of its own for the caller's agent, which goes on meanwhile
    /// unless it waits.
    pub async fn start_child(self: &Arc<Self>, caller: &Caller, start: StartAgent) -> anyhow::Result<ChildState> {
        let text = start.prompt.trim().to_string();
        if text.is_empty() {
            bail!("Give the agent a prompt. It knows nothing of your conversation.");
        }
        let request = start.request_id.clone().filter(|id| !id.is_empty()).map(|id| (caller.key(), id));
        let started = request.as_ref().and_then(|request| self.lock_started().get(request).cloned());
        let wait = start.wait.then(|| wait_for(start.timeout_seconds));
        if let Some(child) = started {
            return Ok(self.child_states(caller, &[child], wait).await?.remove(0));
        }
        self.refuse_group_agents(caller)?;
        let agent = start.agent.as_deref().map(parse_agent).transpose()?;
        self.wait_for_start_call(caller, &text).await;
        let project = self.project_for(caller, start.project.clone());
        let named = project.as_deref().filter(|_| caller.remote.is_some() || self.calls_from_chat(caller));
        let own = match named {
            Some(named) => {
                let project = self.project_named(named).await?;
                Thread { project_id: project.id, cwd: project.path, ..self.own_thread(caller).await? }
            }
            None => self.own_thread_in_project(caller).await?,
        };
        if own.project_id.is_empty() {
            bail!("{} Name one with `project`: list_projects lists them.", self.no_project(caller));
        }
        let account = self.pick_account(&own, start.account.as_deref(), agent)?;
        let (model, effort) = self.pick_model(&own, &account, start.model, start.effort)?;
        let access = pick_access(own.access, start.access.as_deref())?;
        let worktree = match start.worktree {
            true => {
                let base =
                    git::current_branch(&own.cwd).context("Your folder has no branch for a worktree to start from.")?;
                Some(NewWorktree { base, branch: None })
            }
            false => None,
        };
        let role = start.role.map(|role| role.trim().to_string()).filter(|role| !role.is_empty());
        let prompt = match &role {
            Some(role) => format!("Act as the {role} agent for this task.\n\n{text}"),
            None => text.clone(),
        };
        let new_thread = NewThread {
            id: None,
            project_id: own.project_id.clone(),
            agent: account.agent,
            agent_account: Some(account.id.clone()),
            model,
            effort,
            access,
            worktree,
            from: None,
            side_chat_of: None,
            server_group: start.server_group.clone(),
        };
        // A project named from another server is started in as the user starts one there: in its
        // folder, or a folder of its own without a project.
        let folder = (!start.worktree && named.is_none()).then(|| own.cwd.clone());
        let mut stored = self.new_thread(new_thread, &prompt, &[], folder).await?;
        let child_id = stored.thread.id.clone();
        let model = stored.thread.model.clone().map(|model| self.model_name(account.agent, &model).unwrap_or(model));
        let runs_on = RunsOn { model, thread_id: Some(child_id.clone()), ..self.shown_account(&child_id, &account) };
        let tool_id = self.show_started(caller, &text, role, runs_on).await?;
        let server = caller.server().map(str::to_string);
        // An agent of another server starts a root thread here, never a subthread.
        if server.is_none() {
            stored.thread.parent =
                Some(ThreadParent { thread_id: caller.thread_id.clone(), server: None, tool_id, side: false });
        }
        stored.started_by = Some(caller.thread_id.clone());
        stored.started_on = server;
        stored.reports = true;
        let title = start.title.map(|title| title.trim().to_string()).filter(|title| !title.is_empty());
        if let Some(title) = &title {
            stored.thread.title = title.clone();
            stored.title_source = TitleSource::Generated;
        }
        self.store.save_thread(&stored)?;
        if let Some((thread_id, worktree)) = thread_worktree(&stored) {
            self.lock_worktrees().insert(thread_id, worktree);
        }
        self.add_thread(Live::new(stored, self.media.clone(), self.readable.clone(), self.highlighted.clone()));
        let by = self.agent_actor(caller).await;
        let mut live = self.live_or(&child_id, "The agent's thread is gone.").await?;
        live.append_queued(&self.store, plain_message(prompt.clone(), by))?;
        self.start_turn(&mut live, prompt.into())?;
        drop(live);
        if let Some(request) = request {
            self.lock_started().insert(request, child_id.clone());
        }
        if title.is_none() {
            tokio::spawn(self.clone().title_from_first_message(child_id.clone(), text));
        }
        Ok(self.child_states(caller, &[child_id], wait).await?.remove(0))
    }

    /// Gives the agent's own tool call a moment to show in its transcript, so that the agent it
    /// starts is shown there.
    pub(super) async fn wait_for_start_call(&self, caller: &Caller, prompt: &str) {
        if caller.remote.is_some() {
            return;
        }
        let started = Instant::now();
        while started.elapsed() < LINK_WITHIN {
            if self.live(&caller.thread_id).await.is_none_or(|live| start_call(&live, prompt).is_some()) {
                return;
            }
            tokio::time::sleep(LINK_EVERY).await;
        }
    }

    /// Shows the agent in the caller's tool call that started it, which no other agent can take
    /// then, and answers with that call's id.
    pub(super) async fn show_started(
        &self,
        caller: &Caller,
        prompt: &str,
        kind: Option<String>,
        runs_on: RunsOn,
    ) -> anyhow::Result<Option<String>> {
        if caller.remote.is_some() {
            return Ok(None);
        }
        let mut parent = self.live_or(&caller.thread_id, "Your thread is no longer on your server.").await?;
        let Some(tool_id) = start_call(&parent, prompt) else { return Ok(None) };
        let agent = Subagent {
            kind,
            status: ToolStatus::Running,
            progress: None,
            result: None,
            tokens: None,
            tool_uses: None,
            duration_ms: None,
            cost_usd: None,
            workflow: None,
            runs_on: Some(Box::new(runs_on)),
            waits: None,
            stopped: false,
            limited: false,
        };
        parent.change_tool(&self.store, &tool_id, |call| {
            call.agent = Some(agent);
            true
        })?;
        self.count_agents(&mut parent);
        Ok(Some(tool_id))
    }

    pub(super) fn pick_account(
        &self,
        own: &Thread,
        named: Option<&str>,
        agent: Option<Agent>,
    ) -> anyhow::Result<AgentAccount> {
        let accounts = self.agent_accounts();
        let own_account = self.account_of(own);
        let account = match named.map(str::trim).filter(|named| !named.is_empty()) {
            Some(named) => {
                let by_id = accounts.iter().find(|account| account.id == named);
                let by_name = || {
                    let of_agent = |account: &&AgentAccount| agent.is_none_or(|agent| agent == account.agent);
                    accounts.iter().filter(of_agent).find(|account| account.name.eq_ignore_ascii_case(named))
                };
                let found = by_id.or_else(by_name).cloned();
                found
                    .with_context(|| format!("Your server has no account called {named}. list_accounts lists them."))?
            }
            None => match agent {
                Some(agent) if agent != own_account.agent => self.default_account(agent),
                _ => own_account,
            },
        };
        if let Some(agent) = agent.filter(|agent| *agent != account.agent) {
            bail!("{} is a {} account, not a {} one.", account.name, agent_name(account.agent), agent_name(agent));
        }
        if self.environment.executable(account.agent).is_none() {
            bail!("{} isn't installed on your server.", agent_name(account.agent));
        }
        Ok(account)
    }

    /// The model and effort the agent runs: the ones asked for, which the account must list, or
    /// the caller's own model when it runs the same agent, or the account's default. Without an
    /// effort, the first of the caller's and the user's last chosen that the model offers.
    pub(super) fn pick_model(
        &self,
        own: &Thread,
        account: &AgentAccount,
        model: Option<String>,
        effort: Option<String>,
    ) -> anyhow::Result<(Option<String>, Option<String>)> {
        let listed: Vec<_> = self.models().into_iter().filter(|model| model.account == account.id).collect();
        let model = match model.map(|model| model.trim().to_string()).filter(|model| !model.is_empty()) {
            Some(wanted) => {
                match listed.iter().find(|model| is_named(model, &wanted) || model.name.eq_ignore_ascii_case(&wanted)) {
                    Some(found) if is_named(found, &wanted) => Some(wanted),
                    Some(found) => Some(found.id.clone()),
                    None if listed.is_empty() => Some(wanted),
                    None => {
                        let offered: Vec<&str> = listed.iter().map(|model| model.id.as_str()).collect();
                        bail!("{} doesn't offer {wanted}. It offers {}.", account.name, offered.join(", "))
                    }
                }
            }
            None if account.agent == own.agent => own.model.clone(),
            None => None,
        };
        let known = model.as_ref().and_then(|id| listed.iter().find(|listed| is_named(listed, id)));
        let effort = match effort.map(|effort| effort.trim().to_string()).filter(|effort| !effort.is_empty()) {
            Some(wanted) => {
                if let Some(known) = known.filter(|known| !known.efforts.is_empty() && !known.efforts.contains(&wanted))
                {
                    bail!("{} runs at {}, not {wanted}.", known.name, known.efforts.join(", "));
                }
                Some(wanted)
            }
            None => match known {
                Some(known) => {
                    let chosen = [own.effort.clone(), self.chosen_effort()];
                    fallback_effort(&known.efforts, chosen.iter().flatten().map(String::as_str))
                }
                None if account.agent == own.agent && model == own.model => own.effort.clone(),
                None => None,
            },
        };
        Ok((model, effort))
    }

    /// The effort the user last chose for a new thread on this server.
    fn chosen_effort(&self) -> Option<String> {
        let links = self.links()?;
        let chosen = self.preferences().remove(&format!("new.effort-{}", links.me()))?;
        chosen.value.as_str().map(str::to_string)
    }

    /// How the threads are doing: the agents the caller started, or any of your server's. With
    /// `wait`, once all of them have ended, one asks something, or `wait` is over. What it is
    /// answered here of an agent it started, it isn't told again.
    pub async fn child_states(
        self: &Arc<Self>,
        caller: &Caller,
        ids: &[String],
        wait: Option<Duration>,
    ) -> anyhow::Result<Vec<ChildState>> {
        if ids.is_empty() {
            bail!("Name the threads by their ids.");
        }
        let (own, others): (Vec<String>, Vec<String>) =
            ids.iter().cloned().partition(|id| self.reports_to_caller(id, caller));
        let deadline = wait.map(|wait| Instant::now() + wait);
        let _waiting = Waiting::new(self, &own);
        let mut told = self.children_told.subscribe();
        let mut listed = self.list_updates.subscribe();
        loop {
            let timed_out = deadline.is_some_and(|deadline| Instant::now() >= deadline);
            if deadline.is_none() || timed_out || self.wait_answered_now(ids).await {
                let mut seen = Vec::new();
                for id in ids {
                    let mut live = self.live_or(id, "Your server has no thread with that id.").await?;
                    let asked = live.activity.approvals.first().map(|approval| approval.id.clone());
                    seen.push((self.state_of(&mut live)?, asked, live.told_limit));
                }
                let statuses: Vec<(Status, bool)> =
                    seen.iter().map(|(state, _, told_limit)| (state.status, *told_limit)).collect();
                let answered = wait_answered(&statuses);
                if deadline.is_none() || timed_out || answered {
                    let mut states = Vec::new();
                    for (mut state, asked, _) in seen {
                        state.wait_timed_out = timed_out && !answered;
                        if own.contains(&state.id)
                            && let Some(mut live) = self.live(&state.id).await
                        {
                            self.taken(&mut live, state.status, asked)?;
                        }
                        states.push(state);
                    }
                    return Ok(states);
                }
            }
            let Some(deadline) = deadline else { unreachable!("a call that doesn't wait has returned") };
            tokio::select! {
                _ = told_of(&mut told, &own) => {}
                _ = listed_of(&mut listed, &others) => {}
                _ = tokio::time::sleep_until(deadline.into()) => {}
            }
            // The states are read again as they are now, which takes in what was said until then.
            drain(&mut told);
            drain(&mut listed);
        }
    }

    /// `wait_answered` of the threads as they are, without reading their states whole. A thread
    /// that is gone answers it, with the error reading its state gives.
    async fn wait_answered_now(&self, ids: &[String]) -> bool {
        let mut seen = Vec::new();
        for id in ids {
            let Some(live) = self.live(id).await else { return true };
            // A turn that ended did so as finished, failed or stopped: settled, whichever it is.
            seen.push((self.now_doing(&live).unwrap_or(Status::Stopped), live.told_limit));
        }
        wait_answered(&seen)
    }

    /// The caller's agent was told what this state says: it needn't be told again.
    fn taken(&self, live: &mut Live, status: Status, asked: Option<String>) -> anyhow::Result<()> {
        if status.settled() && live.stored.reports {
            live.stored.reports = false;
            self.store.save_thread(&live.stored)?;
        }
        if matches!(status, Status::Asking | Status::NeedsApproval) {
            live.told_ask = asked;
        }
        live.told_limit = status == Status::WaitingForUsageLimit;
        Ok(())
    }

    /// Gives a thread another message. An agent the caller started tells it when that turn ends.
    pub async fn message_child(
        self: &Arc<Self>,
        caller: &Caller,
        id: &str,
        text: String,
        chain: Vec<String>,
    ) -> anyhow::Result<ChildState> {
        self.reach(caller, id).await?;
        // A routine waits on no reply.
        if !self.drives(id, caller) && !self.in_routine(caller).await {
            self.message_peer(caller, id, text, chain).await?;
            return Ok(self.child_states(caller, &[id.to_string()], None).await?.remove(0));
        }
        self.steer_child(caller, id, text).await
    }

    /// Compacts a thread's context, at once, without waiting on a reply.
    pub async fn compact_child(self: &Arc<Self>, caller: &Caller, id: &str) -> anyhow::Result<ChildState> {
        self.reach(caller, id).await?;
        self.steer_child(caller, id, crate::agents::COMPACT.to_string()).await
    }

    async fn steer_child(self: &Arc<Self>, caller: &Caller, id: &str, text: String) -> anyhow::Result<ChildState> {
        self.wake(id).await;
        if self.drives(id, caller) {
            let mut live = self.live_or(id, "That agent's thread is gone.").await?;
            live.stored.reports = true;
            self.store.save_thread(&live.stored)?;
        }
        let by = self.agent_actor(caller).await;
        self.send(Some(id.to_string()), None, NewMessage { now: true, ..NewMessage::text(text, by) }).await?;
        Ok(self.child_states(caller, &[id.to_string()], None).await?.remove(0))
    }

    /// Answers the questions a thread's agent asks, by question.
    pub async fn answer_child(
        self: &Arc<Self>,
        caller: &Caller,
        id: &str,
        answers: HashMap<String, String>,
    ) -> anyhow::Result<ChildState> {
        self.reach(caller, id).await?;
        let approval_id = {
            let live = self.live_or(id, "That agent's thread is gone.").await?;
            let asking = live.activity.approvals.iter().find(|approval| approval.ask() == Ask::Question);
            asking.context("That agent isn't asking anything now.")?.id.clone()
        };
        self.answer(id, &approval_id, true, answers, self.agent_actor(caller).await).await?;
        Ok(self.child_states(caller, &[id.to_string()], None).await?.remove(0))
    }

    /// Allows or refuses the tool call or the plan a thread's agent waits with. Only an agent with
    /// full access allows one, and only in a thread with full access, whose agent asks of itself.
    pub async fn approve_child(
        self: &Arc<Self>,
        caller: &Caller,
        id: &str,
        approval_id: &str,
        allow: bool,
    ) -> anyhow::Result<ChildState> {
        // Unlike the other tools, only on the threads it started and theirs, not any thread it reaches.
        if !self.started_under(id, caller) {
            bail!(
                "You can only allow or refuse what a thread you started asks, or one it started. \
                 Tell the user it waits for them in its thread."
            );
        }
        {
            let live = self.live_or(id, "That agent's thread is gone.").await?;
            let waiting = live.activity.approvals.iter().find(|approval| approval.id == approval_id);
            let waiting = waiting.context("That agent no longer waits for that approval.")?;
            if waiting.ask() == Ask::Question {
                bail!("That is a question. Answer it with answer_agent.");
            }
        }
        let own = self.own_thread(caller).await?;
        let thread = self.thread(id).await.context("That agent's thread is gone.")?;
        if allow && (own.access != Access::Full || thread.access != Access::Full) {
            bail!(
                "Only the user can allow this: an agent allows what another asks only when both have full access. \
                 Tell the user it waits for them in its thread."
            );
        }
        self.answer(id, approval_id, allow, HashMap::new(), self.agent_actor(caller).await).await?;
        Ok(self.child_states(caller, &[id.to_string()], None).await?.remove(0))
    }

    /// Stops a thread's agent, and the agents it started.
    pub async fn stop_child(self: &Arc<Self>, caller: &Caller, id: &str) -> anyhow::Result<ChildState> {
        self.reach(caller, id).await?;
        if self.reports_to_caller(id, caller) {
            let mut live = self.live_or(id, "That agent's thread is gone.").await?;
            live.stored.reports = false;
            self.store.save_thread(&live.stored)?;
        }
        self.stop(id, self.agent_actor(caller).await).await;
        Ok(self.child_states(caller, &[id.to_string()], None).await?.remove(0))
    }

    /// What the thread's agent is doing now, or `None` once its turn has ended. One the restart cut
    /// off that is about to go on still works.
    fn now_doing(&self, live: &Live) -> Option<Status> {
        let goes_on = || {
            self.to_continue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&live.stored.thread.id)
        };
        live_status(live).or_else(|| goes_on().then_some(Status::Running))
    }

    pub(super) fn state_of(&self, live: &mut Live) -> anyhow::Result<ChildState> {
        let now_doing = self.now_doing(live);
        let work = self.work_of(live, now_doing)?;
        let thread = &live.stored.thread;
        let account = self.account_of(thread);
        let approval = live.activity.approvals.first();
        let mut state = ChildState {
            id: thread.id.clone(),
            title: thread.title.clone(),
            link: self.thread_link(&thread.id, &thread.title),
            agent: agent_name(thread.agent),
            account: self.account_name(&account),
            model: thread.model.clone().or_else(|| live.session_model.clone()),
            status: Status::Running,
            reply: None,
            error: None,
            questions: None,
            approval: None,
            limit_resets: None,
            wait_timed_out: false,
            work,
        };
        state.status = match now_doing {
            Some(status) => status,
            None => {
                let ended = ended(&self.store, &thread.id)?;
                (state.reply, state.error) = (ended.reply, ended.error);
                ended.status
            }
        };
        if state.status == Status::WaitingForUsageLimit {
            state.limit_resets = limit_resets(thread);
        }
        if state.status == Status::Asking {
            let input: Value =
                approval.and_then(|approval| serde_json::from_str(&approval.input).ok()).unwrap_or_default();
            state.questions = Some(input["questions"].clone());
        }
        if state.status == Status::NeedsApproval {
            state.approval = approval.map(approval_json);
        }
        state.reply = state.reply.map(|reply| cut(&reply, STATE_REPLY_CHARS, &thread.id));
        Ok(state)
    }

    /// Has the agents that started others see how those are doing the moment they change, and hear
    /// what they are to hear. What changed while one was being told is told next, once.
    pub fn keep_parents_told(self: &Arc<Self>) {
        let changes = self.children_changes.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        let Some(mut changes) = changes else { return };
        let hub = self.clone();
        tokio::spawn(async move {
            hub.flush_journals().await;
            while let Some(first) = changes.recv().await {
                let mut changed = vec![first];
                while let Ok(more) = changes.try_recv() {
                    if !changed.contains(&more) {
                        changed.push(more);
                    }
                }
                for child in changed {
                    if let Err(error) = hub.tell_parent(&child).await {
                        tracing::warn!(child, "couldn't tell an agent of the agent it started: {error:#}");
                    }
                    let _ = hub.children_told.send(child);
                }
            }
        });
    }

    /// Shows how the agent is doing in the tool call that started it, and tells the agent that
    /// started it what it is to hear.
    async fn tell_parent(self: &Arc<Self>, child_id: &str) -> anyhow::Result<()> {
        let Some(parent) = self.slot(child_id).and_then(|slot| slot.reports_to()) else { return Ok(()) };
        let (agent, notice, told) = {
            let Some(mut child) = self.live(child_id).await else { return Ok(()) };
            let state = self.state_of(&mut child)?;
            let agent = self.subagent_of(&child, &state)?;
            let resumed = child.told_limit && state.status == Status::Running;
            if state.status != Status::WaitingForUsageLimit {
                child.told_limit = false;
            }
            let waited_on = self.lock_waiting().contains_key(child_id);
            let notice = if waited_on { None } else { self.notice_due(&mut child, &state)? };
            // A parent on another server only hears of this agent: it is told it works again.
            let notice = match notice {
                None if resumed && parent.server.is_some() && child.stored.reports => Some(working_notice(&child)),
                notice => notice,
            };
            // The turn a notice tells of, which the parent's server keeps in its bot's journal then.
            let settled = |notice: &AgentNotice| {
                matches!(notice.event, NoticeEvent::Finished | NoticeEvent::Failed | NoticeEvent::Stopped)
            };
            let told = match &notice {
                Some((notice, _)) if parent.server.is_some() && settled(notice) => {
                    self.store.last_turn_end(child_id)?
                }
                _ => None,
            };
            (agent, notice, told)
        };
        let told_turn = told.as_ref().map(|(turn, _)| turn.clone());
        let heard = self.hear_of_child(&parent, agent, notice, told).await;
        // After the notice, which may say the turn the journal is to have, is kept to be sent.
        let told_turn = told_turn.filter(|_| heard.is_ok());
        self.flush_journal_of(child_id, told_turn.as_deref()).await;
        heard
    }

    /// Has the parent's tool call show the agent as it is, and tells it the notice.
    async fn hear_of_child(
        self: &Arc<Self>,
        parent: &ThreadParent,
        agent: Subagent,
        notice: Option<(AgentNotice, String)>,
        told: Option<(String, f64)>,
    ) -> anyhow::Result<()> {
        if let Some(server) = &parent.server {
            if let Some((notice, text)) = notice {
                let text = text + &self.reached_here().await;
                self.send_link_notice(server, &parent.thread_id, notice, text, told)?;
            }
            return Ok(());
        }
        let Some(mut live) = self.live(&parent.thread_id).await else { return Ok(()) };
        if let Some(tool_id) = &parent.tool_id {
            live.change_tool(&self.store, tool_id, |call| shows(call, agent))?;
            self.count_agents(&mut live);
        }
        match notice {
            Some((notice, text)) => self.tell(&mut live, notice, text),
            None => Ok(()),
        }
    }

    /// What a thread's agent did and does, as `Work` says it and with the state it is in.
    pub(super) fn work_of(&self, live: &mut Live, now_doing: Option<Status>) -> anyhow::Result<Work> {
        let tools = live.tool_count(&self.store)?;
        let activity = activity_of(live, now_doing);
        let thread = &live.stored.thread;
        let working = now_doing.is_some_and(|status| status != Status::WaitingForUsageLimit);
        Ok(Work {
            tools,
            context: self.context_of(thread)?,
            activity,
            elapsed_seconds: worked_secs(thread, working) as u64,
        })
    }

    fn context_of(&self, thread: &Thread) -> rusqlite::Result<Option<ContextUse>> {
        let Some(used) = self.context_used(thread)? else { return Ok(None) };
        let percent = used.window.map(|window| (used.tokens * 100 + window / 2) / window);
        Ok(Some(ContextUse { tokens: used.tokens, window: used.window, percent }))
    }

    fn subagent_of(&self, live: &Live, state: &ChildState) -> anyhow::Result<Subagent> {
        let thread = &live.stored.thread;
        let status = match state.status {
            Status::Finished => ToolStatus::Succeeded,
            Status::Failed | Status::Stopped => ToolStatus::Failed,
            _ => ToolStatus::Running,
        };
        Ok(Subagent {
            kind: None,
            status,
            // What it waits for the clients read from its thread; this says what it is doing.
            progress: state.work.activity.clone(),
            result: state.reply.clone().or_else(|| state.error.clone()).filter(|_| state.status.settled()),
            tokens: state.work.context.as_ref().map(|context| context.tokens),
            tool_uses: Some(state.work.tools),
            duration_ms: (state.status.settled() || state.status == Status::WaitingForUsageLimit)
                .then(|| (worked_secs(thread, false) * 1000.0) as u64),
            cost_usd: self.spent_in(&thread.id)?,
            workflow: None,
            runs_on: Some(Box::new(RunsOn {
                model: state.model.clone().map(|model| self.model_name(thread.agent, &model).unwrap_or(model)),
                thread_id: Some(thread.id.clone()),
                ..self.shown_account(&thread.id, &self.account_of(thread))
            })),
            waits: match state.status {
                Status::NeedsApproval => live.activity.approvals.first().map(Approval::ask),
                Status::Asking => Some(Ask::Question),
                _ => None,
            },
            stopped: state.status == Status::Stopped,
            limited: state.status == Status::WaitingForUsageLimit,
        })
    }

    /// Shows what each agent spent on the call that started it: agents that ended before calls
    /// carried a cost lack it, and so do agents on a model the price list has only now priced.
    pub async fn price_started_agents(&self) {
        let started: Vec<(String, ThreadParent)> =
            self.lock_threads().iter().filter_map(|(id, slot)| Some((id.clone(), slot.parent.clone()?))).collect();
        for (child_id, parent) in started {
            let Some(tool_id) = parent.tool_id else { continue };
            if let Err(error) = self.price_started(&child_id, &parent.thread_id, &tool_id).await {
                tracing::warn!(child_id, "couldn't show what an agent spent: {error:#}");
            }
        }
    }

    async fn price_started(&self, child_id: &str, parent_id: &str, tool_id: &str) -> anyhow::Result<()> {
        let Some(cost) = self.spent_in(child_id)? else { return Ok(()) };
        let Some(mut live) = self.live(parent_id).await else { return Ok(()) };
        live.change_tool(&self.store, tool_id, |call| {
            let Some(agent) = call.agent.as_mut() else { return false };
            if agent.cost_usd == Some(cost) {
                return false;
            }
            agent.cost_usd = Some(cost);
            true
        })
    }

    /// What the thread's agents have spent at the API's prices, as far as the price list knows.
    fn spent_in(&self, thread_id: &str) -> rusqlite::Result<Option<f64>> {
        let usage = self.store.thread_usage(thread_id)?;
        let prices = self.prices.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(usage.iter().filter_map(|usage| prices.cost(usage)).reduce(|total, cost| total + cost))
    }

    /// Gives the journal of the bot whose chat started the agent the turns of it that it is yet to
    /// have: on this server, or by a notice only for the journal to the server the chat is on,
    /// unless the notice the chat is told now, of the turn `told`, says it. Each is kept until it
    /// has gone.
    fn flush_journal(&self, child: &Live, told: Option<&str>) -> anyhow::Result<()> {
        let thread = &child.stored.thread;
        let pending = self.store.pending_journal(&thread.id)?;
        if pending.is_empty() {
            return Ok(());
        }
        let parent = self.slot(&thread.id).and_then(|slot| slot.reports_to());
        let mut written = false;
        for turn in pending {
            let (outcome, event) = match turn.status.as_str() {
                "finished" => ("Finished", NoticeEvent::Finished),
                "failed" => ("Failed", NoticeEvent::Failed),
                _ => ("Stopped", NoticeEvent::Stopped),
            };
            match &parent {
                Some(ThreadParent { server: None, thread_id: parent_id, .. }) => {
                    let line = bot_memory::Unwritten {
                        chat_id: parent_id.clone(),
                        thread_id: thread.id.clone(),
                        turn_id: turn.turn_id.clone(),
                        title: thread.title.clone(),
                        server: None,
                        outcome: outcome.to_string(),
                        summary: turn.summary.clone(),
                        at: turn.ended_at,
                    };
                    self.store.add_unwritten(&line)?;
                    written = true;
                }
                Some(ThreadParent { server: Some(server), thread_id: parent_id, .. })
                    if told != Some(turn.turn_id.as_str()) =>
                {
                    let notice = AgentNotice {
                        thread_id: thread.id.clone(),
                        title: thread.title.clone(),
                        event,
                        agent: thread.agent,
                        summary: turn.summary.as_deref().map(|summary| reply_line(summary, SUMMARY_CHARS)),
                        repair: false,
                        server: None,
                        journal_only: true,
                        bot: None,
                        chain: Vec::new(),
                    };
                    // Said only by a server from before `journal_only`, which tells it.
                    let text = format!("Agent \"{}\" ({}) {}.", thread.title, thread.id, outcome.to_lowercase());
                    let ended = Some((turn.turn_id.clone(), turn.ended_at));
                    self.send_link_notice(server, parent_id, notice, text, ended)?;
                }
                _ => {}
            }
            self.store.journal_has(&thread.id, &turn.turn_id)?;
        }
        if written {
            self.write_journals();
        }
        Ok(())
    }

    /// `flush_journal` of the agent of `child_id`, whose failure is only noted: what it couldn't
    /// do is kept, and done with the agent's next change or as the server starts.
    async fn flush_journal_of(&self, child_id: &str, told: Option<&str>) {
        let Some(child) = self.live(child_id).await else { return };
        if let Err(error) = self.flush_journal(&child, told) {
            tracing::warn!(child_id, "couldn't add to a bot's journal: {error:#}");
        }
    }

    /// Gives the journals the turns they are yet to have, as the server starts: those that ended
    /// as it stopped.
    pub(super) async fn flush_journals(self: &Arc<Self>) {
        let threads = self.store.threads_pending_journal().unwrap_or_else(|error| {
            tracing::warn!("couldn't read the turns the journals are yet to have: {error:#}");
            Vec::new()
        });
        for thread_id in threads {
            self.flush_journal_of(&thread_id, None).await;
        }
        self.write_journals();
    }

    /// What the agent that started the thread is to be told of it now, once.
    fn notice_due(&self, live: &mut Live, state: &ChildState) -> anyhow::Result<Option<(AgentNotice, String)>> {
        if !live.stored.reports {
            return Ok(None);
        }
        let thread = &live.stored.thread;
        let on = match &state.account {
            Some(account) => format!("{} ({account})", state.agent),
            None => state.agent.to_string(),
        };
        let named = format!("Agent \"{}\" ({}, on {on})", thread.title, thread.id);
        let (event, text) = match state.status {
            Status::Asking => {
                let Some(approval) = live.activity.approvals.first() else { return Ok(None) };
                if live.told_ask.as_ref() == Some(&approval.id) {
                    return Ok(None);
                }
                live.told_ask = Some(approval.id.clone());
                let questions = questions_text(state.questions.as_ref());
                let text = format!(
                    "{named} asks:\n{questions}\nAnswer it with answer_agent when the answer follows from your task or what the \
                     user told you. Otherwise ask the user, then answer it."
                );
                (NoticeEvent::Asked, text)
            }
            // One with less access waits for the user, who chose to supervise it.
            Status::NeedsApproval if thread.access == Access::Full => {
                let Some(approval) = live.activity.approvals.first() else { return Ok(None) };
                if live.told_ask.as_ref() == Some(&approval.id) {
                    return Ok(None);
                }
                live.told_ask = Some(approval.id.clone());
                let text = format!(
                    "{named} waits for this to be allowed:\n{}\nAllow or refuse it with approve_agent, approval_id {}, when \
                     that follows from your task or what the user told you. Otherwise ask the user, then answer it.",
                    approval_text(approval),
                    approval.id
                );
                (NoticeEvent::NeedsApproval, text)
            }
            Status::Finished => {
                let reply = state.reply.as_deref().unwrap_or("It finished without a reply.");
                (
                    NoticeEvent::Finished,
                    format!("{named} finished. Its reply:\n\n{}", cut(reply, NOTICE_REPLY_CHARS, &thread.id)),
                )
            }
            Status::Failed => {
                let error = state.error.as_deref().unwrap_or("It reported an error.");
                (NoticeEvent::Failed, format!("{named} failed: {error}"))
            }
            Status::Stopped => (NoticeEvent::Stopped, format!("{named} was stopped before it finished.")),
            Status::WaitingForUsageLimit => {
                if live.told_limit {
                    return Ok(None);
                }
                live.told_limit = true;
                let resets =
                    state.limit_resets.as_deref().map(|at| format!(" The limit resets at {at}.")).unwrap_or_default();
                let continues = if limit_continues(thread) {
                    " It goes on by itself once the limit resets."
                } else {
                    " It won't go on by itself: message it with message_agent once the limit resets."
                };
                let text = format!(
                    "{named} reached its account's usage limit and waits.{resets}{continues} To go on sooner, stop it with \
                     stop_agent and start the work again with start_agent on an account that has room left: list_accounts \
                     says how much of its limits each account has used."
                );
                (NoticeEvent::Limited, text)
            }
            _ => return Ok(None),
        };
        if state.status.settled() {
            live.stored.reports = false;
            self.store.save_thread(&live.stored)?;
        }
        let summary = match state.status {
            Status::Finished => state.reply.as_deref().map(|reply| reply_line(reply, SUMMARY_CHARS)),
            Status::Failed => state.error.as_deref().map(one_line),
            Status::Asking => {
                state.questions.as_ref().and_then(|questions| questions[0]["question"].as_str()).map(one_line)
            }
            Status::NeedsApproval => live.activity.approvals.first().map(|approval| one_line(&approval_text(approval))),
            _ => None,
        };
        let notice = AgentNotice {
            thread_id: thread.id.clone(),
            title: thread.title.clone(),
            event,
            agent: thread.agent,
            summary,
            repair: false,
            server: None,
            journal_only: false,
            bot: None,
            chain: Vec::new(),
        };
        Ok(Some((notice, text)))
    }

    /// Tells the thread's agent what the notice is about: at once while it works, in a turn of its
    /// own when it doesn't, and after the turn it is about to start otherwise.
    pub(super) fn tell(self: &Arc<Self>, live: &mut Live, notice: AgentNotice, text: String) -> anyhow::Result<()> {
        self.tell_as(live, notice, text, new_id())
    }

    /// `tell`, as the message `id`, which it keeps when it waits and in the transcript.
    pub(super) fn tell_as(
        self: &Arc<Self>,
        live: &mut Live,
        notice: AgentNotice,
        text: String,
        id: String,
    ) -> anyhow::Result<()> {
        let queued = Queued {
            id,
            text,
            attachments: Vec::new(),
            media: Vec::new(),
            skills: Vec::new(),
            held: false,
            steers: false,
            sending: false,
            notice: Some(notice),
            by: Actor::Server { reason: ServerReason::Unknown },
            context: None,
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        };
        let waits = live.preparing.is_some() || live.limited() || live.stopping();
        let Some(run) = live.run.as_ref().filter(|run| run.resting.is_none()).filter(|_| !waits) else {
            if waits {
                live.queued.push(queued);
                live.save_queued(&self.store)?;
                live.send_activity();
                return Ok(());
            }
            return self.start_next_turn(live, queued);
        };
        let idle = run.received_result;
        live.queued.push(queued);
        let index = live.queued.len() - 1;
        if !idle && live.steer(&self.store, index)? {
            return Ok(());
        }
        if idle && live.give(&self.store, index)? {
            return self.resume(live);
        }
        live.save_queued(&self.store)?;
        live.send_activity();
        Ok(())
    }
}

/// That the thread's agent works again after its usage limit, which a parent on another server
/// only shows.
fn working_notice(live: &Live) -> (AgentNotice, String) {
    let thread = &live.stored.thread;
    let notice = AgentNotice {
        thread_id: thread.id.clone(),
        title: thread.title.clone(),
        event: NoticeEvent::Working,
        agent: thread.agent,
        summary: None,
        repair: false,
        server: None,
        journal_only: true,
        bot: None,
        chain: Vec::new(),
    };
    (notice, format!("Agent \"{}\" ({}) works again after its usage limit.", thread.title, thread.id))
}

/// The agent's tool call shows the agent as it is now. `false` when it did already.
fn shows(call: &mut ToolCall, agent: Subagent) -> bool {
    let kind = call.agent.as_ref().and_then(|known| known.kind.clone());
    let agent = Some(Subagent { kind, ..agent });
    if call.agent == agent {
        return false;
    }
    call.agent = agent;
    true
}

/// Whether a call that waits for the threads, by their status and whether their agent was told
/// they reached their usage limit, is answered: once all have ended, or one asks something. One
/// that reached its usage limit is worth hearing of once, not waited for.
fn wait_answered(seen: &[(Status, bool)]) -> bool {
    seen.iter().all(|(status, _)| status.settled())
        || seen.iter().any(|(status, told_limit)| {
            matches!(status, Status::Asking | Status::NeedsApproval)
                || (*status == Status::WaitingForUsageLimit && !told_limit)
        })
}

fn drain<T: Clone>(updates: &mut broadcast::Receiver<T>) {
    while !matches!(
        updates.try_recv(),
        Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed)
    ) {}
}

/// Waits until the agent that started one of the agents was told how it is doing.
async fn told_of(told: &mut broadcast::Receiver<String>, ids: &[String]) {
    while let Ok(id) = told.recv().await {
        if ids.contains(&id) {
            return;
        }
    }
}

/// Waits until your server's list shows one of the threads changed.
async fn listed_of(listed: &mut broadcast::Receiver<Message>, ids: &[String]) {
    if ids.is_empty() {
        return std::future::pending().await;
    }
    loop {
        match listed.recv().await {
            Ok(Message::ThreadUpsert { thread }) if ids.contains(&thread.id) => return,
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(_)) => return,
            Err(broadcast::error::RecvError::Closed) => return std::future::pending().await,
        }
    }
}

/// The tool call or the plan an agent waits to have allowed, as another agent reads it.
fn approval_text(approval: &Approval) -> String {
    let input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
    if approval.ask() == Ask::Plan {
        let plan = input["plan"].as_str().unwrap_or(&approval.input);
        return format!("Its plan:\n{}", cut_input(plan));
    }
    format!("{} {}", approval.tool_name, cut_input(&approval.input))
}

fn approval_json(approval: &Approval) -> Value {
    json!({"approval_id": approval.id, "tool": approval.tool_name, "input": cut_input(&approval.input)})
}

fn cut_input(input: &str) -> String {
    match input.char_indices().nth(APPROVAL_INPUT_CHARS) {
        Some((end, _)) => format!("{}…", &input[..end]),
        None => input.to_string(),
    }
}

/// The tool call of the thread's turn that started an agent with `prompt`, and hasn't been
/// given that agent yet.
pub(super) fn starts_agent(call: &ToolCall) -> bool {
    call.name.ends_with(START_TOOL)
}

pub(super) fn start_call(live: &Live, prompt: &str) -> Option<String> {
    let mut calls: Vec<_> = live
        .open
        .values()
        .filter(|item| item.parent.is_none())
        .filter_map(|item| match &item.kind {
            ItemKind::Tool { call } if starts_agent(call) && call.agent.is_none() => Some((item.seq, call)),
            _ => None,
        })
        .filter(|(_, call)| {
            let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
            input["prompt"].as_str().is_some_and(|given| given.trim() == prompt)
        })
        .collect();
    calls.sort_by_key(|(seq, _)| *seq);
    calls.first().map(|(_, call)| call.id.clone())
}

/// What a tool call does, on one line, as the transcript words it: "Running cargo test", with a
/// path in the thread's folder from there.
fn doing(call: &ToolCall, cwd: &str) -> String {
    let input: Value = serde_json::from_str(&call.input).unwrap_or_default();
    let name = call.name.rsplit("__").next().unwrap_or(&call.name);
    let (verb, keys): (&str, &[&str]) = match name {
        "Bash" | "PowerShell" => ("Running", &["command"]),
        "Read" => ("Reading", &["file_path"]),
        "Write" => ("Writing", &["file_path"]),
        "Edit" | "MultiEdit" | "NotebookEdit" => ("Editing", &["file_path"]),
        "Grep" | "Glob" => ("Searching for", &["pattern"]),
        "WebSearch" => ("Searching the web for", &["query"]),
        "WebFetch" => ("Fetching", &["url"]),
        "Task" | "Agent" => ("Running an agent:", &["description"]),
        _ => ("Using", &[]),
    };
    let folder = format!("{}/", cwd.trim_end_matches('/'));
    let target =
        keys.iter().find_map(|key| input[key].as_str()).map(|target| target.strip_prefix(&folder).unwrap_or(target));
    let line = match target {
        Some(target) => format!("{verb} {target}"),
        None if verb == "Using" => format!("Using {name}"),
        None => verb.to_string(),
    };
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(PROGRESS_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// The start of a text, on one line, without Markdown's marks of code and emphasis.
pub(super) fn one_line(text: &str) -> String {
    let plain = text.replace("**", "").replace('`', "");
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SUMMARY_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn questions_text(questions: Option<&Value>) -> String {
    let Some(questions) = questions.and_then(Value::as_array) else { return String::new() };
    let question = |question: &Value| {
        let text = question["question"].as_str().unwrap_or_default();
        let options: Vec<&str> = question["options"]
            .as_array()
            .map(|options| options.iter().filter_map(|option| option["label"].as_str()).collect())
            .unwrap_or_default();
        match options.is_empty() {
            true => format!("- {text}"),
            false => format!("- {text} Options: {}.", options.join(", ")),
        }
    };
    questions.iter().map(question).collect::<Vec<_>>().join("\n")
}

/// The reply, cut to `chars` with where to read the rest.
pub(super) fn cut(reply: &str, chars: usize, thread_id: &str) -> String {
    match reply.char_indices().nth(chars) {
        Some((end, _)) => {
            format!("{}\n\n[Cut short. read_thread with thread_id {thread_id} reads all of it.]", &reply[..end])
        }
        None => reply.to_string(),
    }
}

/// When the thread's usage limit resets, in UTC, when its agent said.
fn limit_resets(thread: &Thread) -> Option<String> {
    let Some(Interruption::Limit { resets_at: Some(at), .. }) = thread.interruption else { return None };
    let at = chrono::DateTime::from_timestamp(at as i64, 0)?;
    Some(at.format("%Y-%m-%d %H:%M UTC").to_string())
}

/// What the thread's agent is doing now, or `None` once its turn has ended.
pub(super) fn live_status(live: &Live) -> Option<Status> {
    match live.activity.approvals.first().map(Approval::ask) {
        Some(Ask::Question) => Some(Status::Asking),
        Some(_) => Some(Status::NeedsApproval),
        None if live.busy() || live.stored.thread.monitoring => Some(Status::Running),
        None if live.limited() => Some(Status::WaitingForUsageLimit),
        None => None,
    }
}

fn compacted_text(before: Option<u64>, after: Option<u64>) -> String {
    match (before, after) {
        (Some(before), Some(after)) => format!("It compacted its context from {before} to {after} tokens."),
        (Some(before), None) => format!("It compacted its context of {before} tokens."),
        _ => "It compacted its context.".to_string(),
    }
}

/// What the thread's agent is doing now, as `Work` says it.
fn activity_of(live: &Live, now_doing: Option<Status>) -> Option<String> {
    let thread = &live.stored.thread;
    match now_doing? {
        Status::WaitingForUsageLimit if limit_continues(thread) => {
            Some("Waiting for its usage limit to reset".to_string())
        }
        Status::WaitingForUsageLimit => Some("Reached its usage limit".to_string()),
        _ if live.activity.compacting => Some("Compacting its context".to_string()),
        _ => live.open.values().filter(|item| item.parent.is_none()).max_by_key(|item| item.seq).and_then(|item| {
            match &item.kind {
                ItemKind::Tool { call } => Some(doing(call, &thread.cwd)),
                ItemKind::Thinking { .. } => Some("Thinking".to_string()),
                ItemKind::Assistant { .. } => Some("Writing its reply".to_string()),
                _ => None,
            }
        }),
    }
}

/// What the agent that started the thread sees of it that doesn't come from the store, while its
/// turn goes on; `None` once it has ended, when its reply is read from the store.
pub(super) fn seen_by_parent(live: &Live) -> Option<(Status, Option<String>)> {
    let status = live_status(live)?;
    Some((status, activity_of(live, Some(status))))
}

/// From the thread's start until now while it works, or until its last turn ended.
fn worked_secs(thread: &Thread, working: bool) -> f64 {
    let until = if working { now() } else { thread.turn_ended_at.unwrap_or_else(now) };
    (until - thread.created_at).max(0.0)
}

/// Whether the thread goes on by itself once its usage limit resets.
fn limit_continues(thread: &Thread) -> bool {
    matches!(thread.interruption, Some(Interruption::Limit { continues: true, .. }))
}

pub(super) fn wait_for(seconds: Option<u64>) -> Duration {
    seconds.map(Duration::from_secs).unwrap_or(WAIT).min(LONGEST_WAIT)
}

pub(super) fn parse_agent(name: &str) -> anyhow::Result<Agent> {
    match name.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude code" | "claude_code" => Ok(Agent::Claude),
        "codex" => Ok(Agent::Codex),
        "antigravity" | "agy" => Ok(Agent::Antigravity),
        "opencode" | "open code" => Ok(Agent::OpenCode),
        _ => bail!("agent is claude, codex, antigravity or opencode."),
    }
}

pub(super) fn agent_key(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    }
}

pub(super) fn rank(access: Access) -> u8 {
    match access {
        Access::Supervised => 0,
        Access::AcceptEdits => 1,
        Access::Auto => 2,
        Access::Full => 3,
    }
}

/// The access an agent starts with: what was asked, never more than the caller's own.
pub(super) fn pick_access(own: Access, wanted: Option<&str>) -> anyhow::Result<Access> {
    let Some(wanted) = wanted.map(str::trim).filter(|wanted| !wanted.is_empty()) else { return Ok(own) };
    let access: Access =
        serde_json::from_value(json!(wanted)).ok().context("access is supervised, accept_edits, auto or full.")?;
    if rank(access) > rank(own) {
        let named = serde_json::to_value(own).ok().and_then(|own| own.as_str().map(String::from)).unwrap_or_default();
        bail!("An agent you start can't have more access than you, and you have {named}.");
    }
    Ok(access)
}

/// The efforts the agents offer, weakest first. Claude Code runs ultracode at xhigh.
const EFFORTS: [&str; 8] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

fn effort_rank(effort: &str) -> Option<usize> {
    let effort = if effort == crate::agents::claude::ULTRACODE { "xhigh" } else { effort };
    EFFORTS.iter().position(|known| *known == effort)
}

/// The first chosen effort the model offers, or else its strongest at or below the first chosen
/// it can be compared with; `None` for the model's default.
fn fallback_effort<'a>(offered: &[String], mut chosen: impl Iterator<Item = &'a str> + Clone) -> Option<String> {
    if let Some(found) = chosen.clone().find(|chosen| offered.iter().any(|offered| offered == chosen)) {
        return Some(found.to_string());
    }
    let ceiling = chosen.find_map(effort_rank)?;
    offered
        .iter()
        .filter(|offered| offered.as_str() != crate::agents::claude::ULTRACODE)
        .filter(|offered| effort_rank(offered).is_some_and(|rank| rank <= ceiling))
        .max_by_key(|offered| effort_rank(offered))
        .cloned()
}

fn window_json(window: &motile_protocol::wire::LimitWindow) -> Value {
    let resets_at = window.resets_at.and_then(|at| chrono::DateTime::from_timestamp(at as i64, 0));
    json!({"window": window.label, "used_percent": window.used_percent.round(),
           "resets_at": resets_at.map(|at| at.to_rfc3339())})
}

fn reset_json(reset: &motile_protocol::wire::LimitReset) -> Value {
    use motile_protocol::wire::ResetKind;
    let refills = match &reset.kind {
        ResetKind::Session => "the session limit".to_string(),
        ResetKind::Weekly => "the weekly limit".to_string(),
        ResetKind::Full => "every limit".to_string(),
        ResetKind::Model { name } => format!("{name}'s weekly allowance"),
        ResetKind::Other => "some limits".to_string(),
    };
    let expires_at = reset.expires_at.and_then(|at| chrono::DateTime::from_timestamp(at as i64, 0));
    json!({"id": reset.id, "refills": refills, "left": reset.left, "expires_at": expires_at.map(|at| at.to_rfc3339()),
           "usable_now": reset.usable, "only_at_a_limit": reset.needs_limit})
}

/// How a thread's last turn ended, with its reply or its error.
pub(super) struct Ended {
    pub status: Status,
    pub reply: Option<String>,
    pub error: Option<String>,
}

/// How the thread's last turn ended, as its items say.
pub(super) fn ended(store: &crate::store::Store, thread_id: &str) -> rusqlite::Result<Ended> {
    ended_before(store, thread_id, &[])
}

/// How the thread's last turn ended, leaving out the messages `later` that start the next one.
pub(super) fn ended_before(store: &crate::store::Store, thread_id: &str, later: &[String]) -> rusqlite::Result<Ended> {
    let items = store.last_turn(thread_id, later)?;
    let summary = items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::TurnEnd { summary } => Some(summary.clone()),
        _ => None,
    });
    let reply = items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::Assistant { text } => Some(text.clone()),
        ItemKind::Compaction { before, after } => Some(compacted_text(*before, *after)),
        _ => None,
    });
    let error = items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::Error { message, .. } => Some(message.clone()),
        _ => None,
    });
    let status = match summary {
        Some(summary) if summary.stopped => Status::Stopped,
        Some(summary) if summary.is_error => Status::Failed,
        _ if error.is_some() => Status::Failed,
        Some(_) => Status::Finished,
        None => Status::Stopped,
    };
    Ok(Ended { status, reply, error })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_gets_at_most_the_access_of_the_one_that_starts_it() {
        assert_eq!(pick_access(Access::Auto, None).unwrap(), Access::Auto);
        assert_eq!(pick_access(Access::Auto, Some("supervised")).unwrap(), Access::Supervised);
        assert!(pick_access(Access::Auto, Some("full")).is_err());
        assert!(pick_access(Access::Full, Some("everything")).is_err());
    }

    #[test]
    fn an_agent_runs_at_the_chosen_effort_or_the_strongest_below_it() {
        let offered = |efforts: &[&str]| efforts.iter().map(|effort| effort.to_string()).collect::<Vec<_>>();
        let codex = offered(&["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        let antigravity = offered(&["low", "medium", "high"]);
        let pick = |offered: &[String], chosen: &[&str]| fallback_effort(offered, chosen.iter().copied());
        assert_eq!(pick(&codex, &["high", "low"]).as_deref(), Some("high"), "the caller's own");
        assert_eq!(pick(&codex, &["ultracode", "high"]).as_deref(), Some("high"), "the user's when not the caller's");
        assert_eq!(pick(&codex, &["ultracode"]).as_deref(), Some("xhigh"), "ultracode runs at xhigh");
        assert_eq!(pick(&antigravity, &["max", "max"]).as_deref(), Some("high"), "the strongest below");
        assert_eq!(pick(&antigravity, &["turbo", "xhigh"]).as_deref(), Some("high"), "below one it can compare");
        assert_eq!(pick(&antigravity, &["turbo"]), None, "the model's default");
        assert_eq!(pick(&antigravity, &[]), None);
        assert_eq!(pick(&offered(&["xhigh", "ultracode"]), &["max"]).as_deref(), Some("xhigh"), "never ultracode");
    }

    #[test]
    fn a_long_reply_is_cut_with_where_to_read_the_rest() {
        assert_eq!(cut("short", 10, "t"), "short");
        assert!(cut(&"x".repeat(20), 10, "t").starts_with(&format!("{}\n\n[Cut short. read_thread", "x".repeat(10))));
    }

    #[test]
    fn a_tool_call_is_told_on_one_short_line() {
        let call = |name: &str, input: Value| ToolCall {
            id: String::new(),
            name: name.into(),
            input: input.to_string(),
            output: None,
            status: ToolStatus::Running,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        assert_eq!(doing(&call("Bash", json!({"command": "cargo\n  test"})), "/srv"), "Running cargo test");
        assert_eq!(doing(&call("mcp__motile__read_thread", json!({"thread_id": "t"})), "/srv"), "Using read_thread");
        assert!(doing(&call("Grep", json!({"pattern": "x".repeat(200)})), "/srv").ends_with('…'));
        assert_eq!(doing(&call("Read", json!({"file_path": "/srv/api/a.rs"})), "/srv/"), "Reading api/a.rs");
    }
}
