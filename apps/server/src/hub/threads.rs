//! What an agent does through the `motile` MCP server to your server's threads, projects and pull
//! requests besides following the agents it started: it starts threads of their own, lists and
//! changes them, and reads and links their pull requests. A thread it changes has no more access
//! than it has.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, bail};
use motile_protocol::quotes::Kind;
use motile_protocol::search::{self, Matcher};
use motile_protocol::wire::{
    Ask, ForkPoint, Interruption, ItemKind, Message, NewThread, NewWorktree, Project, Speaker, Thread, ThreadChange,
    ThreadMatch,
};
use serde_json::{Value, json};

use super::children::{agent_key, live_status, parse_agent, pick_access};
use super::{Caller, Hub, NewMessage, new_id};
use crate::git;
use crate::mcp::{
    AddProject, CreateThread, ForkThread, LinkPullRequest, ListThreads, QueueAction, ReadPullRequest, ThreadQueue,
    UpdateThread, cut,
};
use crate::reply_line::reply_line;

pub(super) const LISTED: usize = 30;
pub(super) const MOST_LISTED: usize = 100;
/// How much of a message's start its link says.
const OPENING_CHARS: usize = 80;
const QUEUED_CHARS: usize = 2000;
const BODY_CHARS: usize = 6000;
const PULL_REQUEST_EVENTS: usize = 20;
const CHANGED_FILES: usize = 200;
/// The fewest characters of a thread's id that find it.
const SHORTEST_ID: usize = 8;

impl Hub {
    /// The thread of this server whose id is `given`, or the only one whose id starts with it.
    pub fn thread_id_of(&self, given: &str) -> anyhow::Result<String> {
        let given = given.trim();
        let found: Vec<String> = {
            let threads = self.lock_threads();
            if threads.get(given).is_some_and(|slot| !slot.is_chat()) {
                return Ok(given.to_string());
            }
            if given.len() < SHORTEST_ID {
                bail!("Give at least the first {SHORTEST_ID} characters of the thread's id, or all of it.");
            }
            let threads = threads.iter().filter(|(_, slot)| !slot.is_chat());
            threads.filter(|(id, _)| id.starts_with(given)).map(|(id, _)| id.clone()).collect()
        };
        match &found[..] {
            [id] => Ok(id.clone()),
            [] if self.store.copies_thread(given)? => {
                bail!("That thread is on another of your servers. Give `server` to reach it there.")
            }
            [] => bail!("Your server has no thread whose id is or starts with {given}."),
            _ => bail!("{} threads' ids start with {given}. Give more of the id.", found.len()),
        }
    }

    /// Starts a thread of its own, which the sidebar lists, as the user starts one.
    pub async fn create_thread(self: &Arc<Self>, caller: &Caller, create: CreateThread) -> anyhow::Result<Value> {
        let text = create.prompt.trim().to_string();
        if text.is_empty() {
            bail!("Give the thread a prompt. Its agent knows nothing of your conversation.");
        }
        let request = create.request_id.clone().filter(|id| !id.is_empty()).map(|id| (caller.key(), id));
        if let Some(created) = request.as_ref().and_then(|request| self.lock_started().get(request).cloned()) {
            return self.thread_json_of(&created).await;
        }
        let named = self.project_for(caller, create.project.clone());
        let own = match named {
            Some(_) => self.own_thread(caller).await?,
            None => self.own_thread_in_project(caller).await?,
        };
        let project = match named.as_deref() {
            Some(named) => self.project_named(named).await?,
            None if own.project_id.is_empty() => {
                bail!("{} Name one with `project`: list_projects lists them.", self.no_project(caller))
            }
            None => self.project_named(&own.project_id).await?,
        };
        let agent = create.agent.as_deref().map(parse_agent).transpose()?;
        let account = self.pick_account(&own, create.account.as_deref(), agent)?;
        let (model, effort) = self.pick_model(&own, &account, create.model, create.effort)?;
        let access = pick_access(own.access, create.access.as_deref())?;
        let worktree = match create.worktree {
            true => {
                let folder = if project.id == own.project_id { &own.cwd } else { &project.path };
                let base = create.base.filter(|base| !base.trim().is_empty()).or_else(|| git::current_branch(folder));
                Some(NewWorktree {
                    base: base.context("The project has no branch for a worktree to start from.")?,
                    branch: None,
                })
            }
            false => None,
        };
        let new_thread = NewThread {
            id: None,
            project_id: project.id,
            agent: account.agent,
            agent_account: Some(account.id),
            model,
            effort,
            access,
            worktree,
            from: None,
            side_chat_of: None,
            server_group: create.server_group.clone(),
        };
        let message = NewMessage::text(text, self.agent_actor(caller).await);
        let thread_id = self.send_started_by(None, Some(new_thread), message, Some(caller)).await?;
        if let Some(request) = request {
            self.lock_started().insert(request, thread_id.clone());
        }
        if let Some(title) = create.title.filter(|title| !title.trim().is_empty()) {
            let change = ThreadChange { title: Some(title), ..ThreadChange::default() };
            self.update(&thread_id, change, self.agent_actor(caller).await).await?;
        }
        self.thread_json_of(&thread_id).await
    }

    /// Forks a thread after one of its turns, as the user forks one, and sends the fork its first
    /// message when there is one.
    pub async fn fork_thread(self: &Arc<Self>, caller: &Caller, fork: ForkThread) -> anyhow::Result<Value> {
        let request = fork.request_id.clone().filter(|id| !id.is_empty()).map(|id| (caller.key(), id));
        if let Some(forked) = request.as_ref().and_then(|request| self.lock_started().get(request).cloned()) {
            return self.thread_json_of(&forked).await;
        }
        let source_id = self.own_or_reached(caller, fork.thread_id).await?;
        let turn = match fork.item_id.filter(|id| !id.is_empty()) {
            Some(item_id) => Some(self.turn_of(&source_id, &item_id)?),
            None => None,
        };
        let thread_id = self.fork(&new_id(), &ForkPoint { thread_id: source_id, turn }).await?;
        if let Some(request) = request {
            self.lock_started().insert(request, thread_id.clone());
        }
        if let Some(title) = fork.title.filter(|title| !title.trim().is_empty()) {
            let change = ThreadChange { title: Some(title), ..ThreadChange::default() };
            self.update(&thread_id, change, self.agent_actor(caller).await).await?;
        }
        if let Some(prompt) = fork.prompt.map(|prompt| prompt.trim().to_string()).filter(|prompt| !prompt.is_empty()) {
            let message = NewMessage::text(prompt, self.agent_actor(caller).await);
            self.send_started_by(Some(thread_id.clone()), None, message, Some(caller)).await?;
        }
        self.thread_json_of(&thread_id).await
    }

    /// The end of the turn an item of the thread is in.
    fn turn_of(&self, thread_id: &str, item_id: &str) -> anyhow::Result<String> {
        let item = self.store.item(thread_id, item_id)?.context("That thread has no item with that id.")?;
        let mut end = None;
        self.store.walk_items(thread_id, item.seq, false, |item| {
            let ends = item.parent.is_none() && matches!(item.kind, ItemKind::TurnEnd { .. });
            end = ends.then_some(item.id);
            end.is_none()
        })?;
        end.context("That turn hasn't ended yet.")
    }

    /// Merges a fork back, when the caller may drive both it and the thread it is from.
    pub async fn merge_thread_back(self: &Arc<Self>, caller: &Caller, thread_id: &str) -> anyhow::Result<Value> {
        self.own_or_reached(caller, Some(thread_id.to_string())).await?;
        let fork = self.thread(thread_id).await.context("That thread is no longer on your server.")?;
        let forked = fork.forked_from.context("That thread isn't a fork.")?;
        if forked.server.is_none() && self.slot(&forked.thread_id).is_some() {
            self.own_or_reached(caller, Some(forked.thread_id)).await?;
        }
        let source_id = self.merge_back(thread_id).await?;
        self.thread_json_of(&source_id).await
    }

    /// Your server's threads, the last active first, or those a search finds, the best first.
    pub async fn list_threads(self: &Arc<Self>, list: ListThreads) -> anyhow::Result<Value> {
        let project_id = match list.project.as_deref() {
            Some(named) => Some(self.project_named(named).await?.id),
            None => None,
        };
        let mut threads: Vec<Thread> =
            self.each_thread(|live| (!live.stored.is_chat()).then(|| live.stored.thread.clone())).await;
        threads.retain(|thread| project_id.as_ref().is_none_or(|id| *id == thread.project_id));
        threads.retain(|thread| list.archived || thread.archived_at.is_none());
        threads.retain(|thread| thread.side_chat_of().is_none() && (list.agents || thread.parent.is_none()));
        threads.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        let mut messages = HashMap::new();
        if let Some(query) = list.query.filter(|query| !query.trim().is_empty()) {
            let hub = self.clone();
            (threads, messages) = tokio::task::spawn_blocking(move || hub.search_in(threads, &query)).await??;
        }
        let total = threads.len();
        let offset = list.offset.unwrap_or(0);
        let limit = list.limit.unwrap_or(LISTED).clamp(1, MOST_LISTED);
        let projects = self.project_names().await;
        let mut listed = Vec::new();
        for thread in threads.iter().skip(offset).take(limit) {
            let mut json = self.thread_json(thread, &projects);
            if let Some(message) = messages.get(&thread.id) {
                json["found"] = self.found_json(message)?;
            }
            if let Some(mut live) = self.live(&thread.id).await {
                let now_doing = live_status(&live);
                let work = self.work_of(&mut live, now_doing)?;
                let (Value::Object(json), Value::Object(work)) = (&mut json, serde_json::to_value(work)?) else {
                    unreachable!("a thread and its work are objects")
                };
                json.extend(work);
            }
            listed.push(json);
        }
        let next = (offset + listed.len() < total).then_some(offset + listed.len());
        Ok(json!({"threads": listed, "total": total, "next_offset": next}))
    }

    /// Those of `threads` with every word of `query` in their title, then those with them in a
    /// message, the best first, and the best message of each that has one.
    fn search_in(
        &self,
        threads: Vec<Thread>,
        query: &str,
    ) -> anyhow::Result<(Vec<Thread>, HashMap<String, ThreadMatch>)> {
        if search::tokens(query).words.is_empty() {
            return Ok(Default::default());
        }
        let ids: Vec<&str> = threads.iter().map(|thread| thread.id.as_str()).collect();
        let messages = self.store.search_among(query, &ids)?;
        let places: HashMap<&str, usize> =
            messages.iter().enumerate().map(|(place, message)| (message.thread_id.as_str(), place)).collect();
        let matcher = Matcher::new(query);
        let mut found: Vec<(f64, usize, Thread)> = threads
            .into_iter()
            .filter_map(|thread| {
                let title = matcher.grade(&thread.title).map(|graded| graded.quality);
                let place = places.get(thread.id.as_str()).copied();
                if title.is_none() && place.is_none() {
                    return None;
                }
                // A title with the words only inside its own comes after the messages.
                let title = title.filter(|quality| *quality >= search::PREFIX).unwrap_or(0.0);
                Some((title, place.unwrap_or(usize::MAX), thread))
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let threads = found.into_iter().map(|(_, _, thread)| thread).collect();
        Ok((threads, messages.into_iter().map(|message| (message.thread_id.clone(), message)).collect()))
    }

    /// The message a search found a thread by, and where `read_thread` reads it.
    fn found_json(&self, message: &ThreadMatch) -> anyhow::Result<Value> {
        let item = self.store.item(&message.thread_id, &message.item_id)?;
        let said = item.as_ref().and_then(|item| item.message()).unwrap_or_default();
        let opening = reply_line(&said, OPENING_CHARS);
        Ok(json!({
            "said_by": match message.speaker {
                Speaker::User => "user",
                Speaker::Agent => "agent",
            },
            "excerpt": message.excerpt,
            "link": self.message_link(Kind::Reply, &message.thread_id, &message.item_id, &opening),
            "item_id": message.item_id,
            "position": item.map(|item| item.seq),
        }))
    }

    /// Changes a thread's title, model, account, access, archive or snooze: the caller's own, or one
    /// it may drive.
    pub async fn update_thread(self: &Arc<Self>, caller: &Caller, update: UpdateThread) -> anyhow::Result<Value> {
        let thread_id = self.own_or_reached(caller, update.thread_id).await?;
        let own = self.own_thread(caller).await?;
        let thread = self.thread(&thread_id).await.context("That thread is no longer on your server.")?;
        if let Some(named) = update.project.as_deref() {
            let project = self.project_named(named).await?;
            if project.id != thread.project_id {
                self.move_to_project(&thread_id, &project.id).await?;
            }
        }
        let mut change = ThreadChange { title: update.title, archived: update.archived, ..ThreadChange::default() };
        if let Some(access) = update.access.as_deref() {
            change.access = Some(pick_access(own.access, Some(access))?);
        }
        if let Some(at) = update.snoozed_until.as_deref() {
            let at = chrono::DateTime::parse_from_rfc3339(at).context("snoozed_until is an RFC 3339 time.")?;
            change.snoozed_until = Some(at.timestamp() as f64);
        }
        if update.account.is_some() || update.model.is_some() || update.effort.is_some() {
            let account = match update.account.as_deref() {
                Some(named) => self.pick_account(&thread, Some(named), None)?,
                None => self.account_of(&thread),
            };
            let moves = account.id != thread.agent_account;
            let given = (update.model.is_some(), update.effort.is_some());
            let defaults = update.effort.as_deref().is_some_and(|effort| effort.trim().is_empty());
            let (model, effort) = self.pick_model(&thread, &account, update.model, update.effort)?;
            let effort = effort.filter(|_| !defaults);
            if moves || given.0 {
                change.model = Some(model.unwrap_or_default());
            }
            if moves || given.1 {
                change.effort = Some(effort.unwrap_or_default());
            }
            change.agent_account = moves.then_some(account.id);
        }
        self.update(&thread_id, change, self.agent_actor(caller).await).await?;
        self.thread_json_of(&thread_id).await
    }

    /// The messages that wait for a thread's agent, after sending one now or taking one back.
    pub async fn thread_queue(self: &Arc<Self>, caller: &Caller, queue: ThreadQueue) -> anyhow::Result<Value> {
        if queue.action != QueueAction::List {
            self.reach(caller, &queue.thread_id).await?;
            let message_id = queue.message_id.as_deref().filter(|id| !id.is_empty());
            let message_id = message_id.context("Name the message by its message_id.")?;
            match queue.action {
                QueueAction::SendNow => self.send_queued(&queue.thread_id, message_id).await?,
                _ => self.cancel_queued(&queue.thread_id, message_id).await?,
            }
        }
        let live = self.live_or(&queue.thread_id, "Your server has no thread with that id.").await?;
        let queued: Vec<Value> = live
            .queued
            .iter()
            .filter(|queued| queued.notice.is_none())
            .map(
                |queued| json!({"message_id": queued.id, "text": cut(&queued.text, QUEUED_CHARS), "held": queued.held}),
            )
            .collect();
        Ok(json!({"queued": queued}))
    }

    pub async fn projects_json(&self) -> Value {
        let projects = self.projects_of(&self.projects.lock().await);
        json!({"projects": projects.iter().map(project_json).collect::<Vec<_>>()})
    }

    /// Adds a folder of your server as a project, makes a new one, or clones one from GitHub.
    pub async fn add_project_for(&self, add: AddProject) -> anyhow::Result<Value> {
        let given = |value: Option<String>| value.filter(|value| !value.trim().is_empty());
        let project_id = match (given(add.path), given(add.name), given(add.repo)) {
            (Some(path), None, None) => self.add_project(&path).await?,
            (None, Some(name), None) => self.new_project(&name).await?,
            (None, None, Some(repo)) => self.clone_repo(&repo, None).await?,
            _ => bail!("Give one of path, name or repo."),
        };
        Ok(project_json(&self.project_named(&project_id).await?))
    }

    /// What GitHub says of a thread's pull request, or of another of its repository's.
    pub async fn pull_request_for(&self, caller: &Caller, read: ReadPullRequest) -> anyhow::Result<Value> {
        let thread_id = self.own_or_named(caller, read.thread_id)?;
        let thread = self.thread(&thread_id).await.context("Your server has no thread with that id.")?;
        let linked = thread.pull_request.as_ref().map(|pull_request| pull_request.number);
        let number = read.number.or(linked).context("That thread has no pull request. Give its number.")?;
        let Message::PullRequest { pull_request } =
            self.pull_request(&thread.project_id, Some(&thread_id), number).await?
        else {
            bail!("GitHub didn't say what pull request #{number} is.");
        };
        let mut read = serde_json::to_value(&*pull_request)?;
        let Some(fields) = read.as_object_mut() else { return Ok(read) };
        for unwanted in ["id", "viewer", "merge_methods", "auto_merge_allowed", "repository_labels"] {
            fields.remove(unwanted);
        }
        if let Some(body) = fields.get("body").and_then(Value::as_str) {
            fields.insert("body".into(), json!(cut(body, BODY_CHARS)));
        }
        if let Some(Value::Array(events)) = fields.get_mut("activity") {
            let shown = events.len().saturating_sub(PULL_REQUEST_EVENTS);
            events.drain(..shown);
        }
        Ok(read)
    }

    /// Links a pull request to a thread or unlinks its own, and has its agent told what happens
    /// on it, or no longer.
    pub async fn link_pull_request_for(&self, caller: &Caller, link: LinkPullRequest) -> anyhow::Result<Value> {
        let thread_id = self.own_or_reached(caller, link.thread_id).await?;
        if link.unlink {
            self.link_pull_request(&thread_id, None).await?;
        } else if let Some(number) = link.number {
            self.link_pull_request(&thread_id, Some(number)).await?;
        }
        if let Some(watch) = link.watch {
            self.watch_pull_request(&thread_id, watch).await?;
        }
        self.thread_json_of(&thread_id).await
    }

    /// What git says about the folder a thread works in.
    pub async fn git_status_for(
        &self,
        caller: &Caller,
        thread_id: Option<String>,
        fetch: bool,
    ) -> anyhow::Result<Value> {
        let thread_id = self.own_or_named(caller, thread_id)?;
        let thread = self.thread(&thread_id).await.context("Your server has no thread with that id.")?;
        let Message::GitStatus { status, mut files, problem } =
            self.git_status(&thread.project_id, Some(&thread_id), fetch).await?
        else {
            bail!("Git didn't say how the folder is.");
        };
        let more = files.len().saturating_sub(CHANGED_FILES);
        files.truncate(CHANGED_FILES);
        let mut read = json!({"folder": self.git_folder(&thread.project_id, Some(&thread_id)).await?,
                              "status": status, "files": files});
        if more > 0 {
            read["more_files"] = json!(more);
        }
        if let Some(problem) = problem {
            read["problem"] = json!(problem);
        }
        Ok(read)
    }

    /// The thread to change: the caller's own when none is named, or another it may drive.
    async fn own_or_reached(&self, caller: &Caller, thread_id: Option<String>) -> anyhow::Result<String> {
        let thread_id = thread_id.filter(|id| !id.is_empty());
        let own = caller.remote.is_none() && thread_id.as_ref().is_none_or(|id| *id == caller.thread_id);
        if own && !self.calls_from_chat(caller) {
            return Ok(caller.thread_id.clone());
        }
        let thread_id = self.own_or_named(caller, thread_id)?;
        self.reach(caller, &thread_id).await?;
        Ok(thread_id)
    }

    /// The thread named, or the caller's own when none is.
    fn own_or_named(&self, caller: &Caller, thread_id: Option<String>) -> anyhow::Result<String> {
        match thread_id.filter(|id| !id.is_empty()) {
            Some(thread_id) => Ok(thread_id),
            None if caller.remote.is_some() => bail!("Name the thread with thread_id: yours is on another server."),
            None if self.calls_from_chat(caller) => bail!("Name the thread with thread_id: your chat isn't a thread."),
            None => Ok(caller.thread_id.clone()),
        }
    }

    /// A project by its id, its name or its folder.
    pub(super) async fn project_named(&self, named: &str) -> anyhow::Result<Project> {
        let named = named.trim();
        let projects = self.projects_of(&self.projects.lock().await);
        let by_id = projects.iter().find(|project| project.id == named || project.path == named);
        let found = by_id.or_else(|| projects.iter().find(|project| project.name.eq_ignore_ascii_case(named)));
        found.cloned().with_context(|| format!("Your server has no project {named}. list_projects lists them."))
    }

    async fn thread_json_of(&self, thread_id: &str) -> anyhow::Result<Value> {
        let thread = self.thread(thread_id).await.context("That thread is no longer on your server.")?;
        Ok(self.thread_json(&thread, &self.project_names().await))
    }

    fn thread_json(&self, thread: &Thread, projects: &HashMap<String, String>) -> Value {
        let mut read = json!({
            "id": thread.id,
            "title": thread.title,
            "link": self.thread_link(&thread.id, &thread.title),
            "project": projects.get(&thread.project_id),
            "folder": thread.cwd,
            "agent": agent_key(thread.agent),
            "account": self.account_of(thread).name,
            "model": thread.model,
            "effort": thread.effort,
            "access": thread.access,
            "status": status_of(thread),
            "created_at": time_text(thread.created_at),
            "updated_at": time_text(thread.updated_at),
        });
        if thread.archived_at.is_some() {
            read["archived"] = json!(true);
        }
        if let Some(at) = thread.snoozed_until {
            read["snoozed_until"] = json!(time_text(at));
        }
        if let Some(pull_request) = &thread.pull_request {
            read["pull_request"] = json!({"number": pull_request.number, "title": pull_request.title,
                                         "url": pull_request.url, "merged": pull_request.merged,
                                         "closed": pull_request.closed, "watching": thread.watching});
        }
        if let Some(parent) = thread.started_from() {
            read["started_by"] = json!(parent);
        }
        if let Some(parent) = thread.side_chat_of() {
            read["side_chat_of"] = json!(parent);
        }
        if let Some(forked) = &thread.forked_from {
            read["forked_from"] = json!({"thread_id": forked.thread_id, "server": forked.server});
        }
        if let Some(at) = &thread.moved_to {
            read["moved_to"] = json!(at);
        }
        if let Some(at) = &thread.moved_from {
            read["moved_from"] = json!(at);
        }
        read
    }
}

fn status_of(thread: &Thread) -> &'static str {
    match (thread.needs_approval, thread.asking) {
        (true, Some(Ask::Question)) => "asking",
        (true, _) => "needs_approval",
        _ if thread.running => "running",
        _ if thread.monitoring => "monitoring",
        _ if matches!(thread.interruption, Some(Interruption::Limit { .. })) => "waiting_for_usage_limit",
        _ => "idle",
    }
}

fn project_json(project: &Project) -> Value {
    json!({"id": project.id, "name": project.name, "folder": project.path, "branch": project.branch})
}

pub(super) fn time_text(at: f64) -> String {
    chrono::DateTime::from_timestamp(at as i64, 0).unwrap_or_default().to_rfc3339()
}
