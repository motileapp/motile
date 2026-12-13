//! What the user would want to hear of the server's threads: an agent finished, failed, waits for
//! the user or reached its usage limit, and what the agents are doing. The clients that watch hear
//! each alert as it happens; the account's phones are pushed it through the auth server, sealed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::alerts::{
    Alert, AlertKind, ENDED_WORK_STAYS_SECS, NewAlert, Pushed, ServerWork, Started, WorkItem, WorkState, seal_pushed,
};
use motile_protocol::auth_api::{PushTarget, PushWork, SealedAlert, SealedFor};
use motile_protocol::now;
use motile_protocol::wire::{
    Ask, Bot, Dialog, GroupChat, Interruption, Message, Project, Thread, TurnOutcome, TurnStarter,
};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;

use crate::access::Access;
use crate::hub::Hub;

/// How long the end of a turn the server started by itself waits, as its agent may go on at once.
const WOKEN_END_WAITS: Duration = Duration::from_secs(5);
const WORK_EVERY: Duration = Duration::from_secs(2);
const WORK_TITLE_CHARS: usize = 60;
const DIALOG_CHARS: usize = 160;
/// How much of what a bot said its notification shows, which keeps a sealed push well inside the
/// 4 KB that APNs and FCM take.
const SAID_CHARS: usize = 300;
const TARGETS_STAY: Duration = Duration::from_secs(5 * 60);
const ALERTS_BUFFER: usize = 256;
/// How many parents up a thread's top parent is looked for.
const DEEPEST_PARENT: usize = 32;

pub struct Alerts {
    sender: broadcast::Sender<Alert>,
}

impl Alerts {
    /// Follows the hub's threads from now on. `server_id` is the server's device key.
    pub async fn start(hub: Arc<Hub>, access: Arc<Access>, server_id: String) -> Arc<Self> {
        let (sender, _) = broadcast::channel(ALERTS_BUFFER);
        let pushes = access.auth().is_some().then(|| Pusher::start(access.clone()));
        let subscription = hub.subscribe(None).await;
        let (releases, released) = mpsc::unbounded_channel();
        let watcher = Watcher {
            hub,
            server_id,
            access,
            alerts: sender.clone(),
            pushes,
            threads: HashMap::new(),
            bots: HashMap::new(),
            groups: HashMap::new(),
            routine_chats: HashSet::new(),
            projects: HashMap::new(),
            states: HashMap::new(),
            releases,
            sent: None,
            sent_at: None,
            held: false,
        };
        tokio::spawn(watcher.run(subscription.first, subscription.updates, released));
        Arc::new(Self { sender })
    }

    pub fn watch(&self) -> broadcast::Receiver<Alert> {
        self.sender.subscribe()
    }
}

/// A thread as last seen, with the latest end of a turn it alerted for or let pass.
struct Watched {
    thread: Thread,
    handled: Option<f64>,
}

/// The end of a turn the server started by itself, once it has waited.
struct Release {
    thread_id: String,
    at: f64,
    kind: AlertKind,
}

enum Push {
    Alert(Alert),
    Work(ServerWork),
}

struct Watcher {
    hub: Arc<Hub>,
    server_id: String,
    access: Arc<Access>,
    alerts: broadcast::Sender<Alert>,
    pushes: Option<mpsc::UnboundedSender<Push>>,
    threads: HashMap<String, Watched>,
    /// The bots, by their chats' ids, whose chats are watched as threads.
    bots: HashMap<String, Bot>,
    /// The group chats, by their chats' ids, whose chats are watched as threads.
    groups: HashMap<String, GroupChat>,
    /// The bots' chats whose turn runs or ran one of their routines.
    routine_chats: HashSet<String>,
    /// The projects' names, by id.
    projects: HashMap<String, String>,
    /// What each thread is doing and since when, for the work.
    states: HashMap<String, (WorkState, f64)>,
    releases: mpsc::UnboundedSender<Release>,
    /// The work last pushed, when, and whether newer work waits to be.
    sent: Option<ServerWork>,
    sent_at: Option<Instant>,
    held: bool,
}

impl Watcher {
    async fn run(
        mut self,
        first: Message,
        mut updates: broadcast::Receiver<Message>,
        mut released: mpsc::UnboundedReceiver<Release>,
    ) {
        self.take(first).await;
        loop {
            let due = self.work_due();
            tokio::select! {
                update = updates.recv() => match update {
                    Ok(message) => self.take(message).await,
                    Err(RecvError::Lagged(_)) => {
                        let subscription = self.hub.subscribe(None).await;
                        updates = subscription.updates;
                        self.take(subscription.first).await;
                    }
                    Err(RecvError::Closed) => return,
                },
                Some(release) = released.recv() => self.release(release),
                _ = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {}
            }
            self.keep_work_sent();
        }
    }

    async fn take(&mut self, message: Message) {
        match message {
            Message::Welcome { threads, projects, bots, groups, .. } => {
                self.projects = names(projects);
                self.bots = bots.into_iter().map(|bot| (bot.chat_id.clone(), bot)).collect();
                self.groups = groups.into_iter().map(|group| (group.chat_id.clone(), group)).collect();
                let chats = self.bots.values().map(Bot::chat).chain(self.groups.values().map(GroupChat::chat));
                let chats: Vec<Thread> = chats.collect();
                let threads: Vec<Thread> = threads.into_iter().chain(chats).collect();
                let listed: HashSet<&str> = threads.iter().map(|thread| thread.id.as_str()).collect();
                self.threads.retain(|id, _| listed.contains(id.as_str()));
                self.states.retain(|id, _| listed.contains(id.as_str()));
                for thread in threads {
                    self.observe(thread).await;
                }
            }
            Message::BotUpsert { bot } => {
                let chat = bot.chat();
                if bot.running_routine.is_some() {
                    self.routine_chats.insert(bot.chat_id.clone());
                } else if bot.running {
                    self.routine_chats.remove(&bot.chat_id);
                }
                self.bots.insert(bot.chat_id.clone(), bot);
                self.observe(chat).await;
            }
            Message::BotDeleted { bot_id } => {
                let chat_id = self.bots.values().find(|bot| bot.id == bot_id).map(|bot| bot.chat_id.clone());
                let Some(chat_id) = chat_id else { return };
                self.bots.remove(&chat_id);
                self.routine_chats.remove(&chat_id);
                self.threads.remove(&chat_id);
                self.states.remove(&chat_id);
            }
            Message::GroupUpsert { group } => {
                let chat = group.chat();
                self.groups.insert(group.chat_id.clone(), group);
                self.observe(chat).await;
            }
            Message::GroupDeleted { group_id } => {
                let chat_id =
                    self.groups.values().find(|group| group.id == group_id).map(|group| group.chat_id.clone());
                let Some(chat_id) = chat_id else { return };
                self.groups.remove(&chat_id);
                self.threads.remove(&chat_id);
                self.states.remove(&chat_id);
            }
            Message::Projects { projects } => self.projects = names(projects),
            Message::ThreadUpsert { thread } => self.observe(thread).await,
            Message::ThreadDeleted { thread_id } => {
                self.threads.remove(&thread_id);
                self.states.remove(&thread_id);
            }
            _ => {}
        }
    }

    async fn observe(&mut self, thread: Thread) {
        let agents_work = self.agents_work(&thread);
        let watched = self.threads.get(&thread.id);
        let prior = watched.map(|watched| &watched.thread);
        let observed = observe(prior, &thread, watched.and_then(|watched| watched.handled), agents_work, now());
        note_state(&mut self.states, &thread, agents_work, now());
        self.threads.insert(thread.id.clone(), Watched { thread: thread.clone(), handled: observed.handled });
        self.note_top_state(&thread);
        for call in observed.calls {
            self.answer(&thread, call).await;
        }
    }

    fn agents_work(&self, thread: &Thread) -> bool {
        Started::of(self.threads.values().map(|watched| &watched.thread)).agents_work(thread)
    }

    /// A thread an agent started works for its top parent too.
    fn note_top_state(&mut self, thread: &Thread) {
        let top = top_of(thread, |id| self.threads.get(id).map(|watched| &watched.thread));
        if top.id == thread.id {
            return;
        }
        let top = top.clone();
        let agents_work = self.agents_work(&top);
        note_state(&mut self.states, &top, agents_work, now());
    }

    async fn answer(&mut self, thread: &Thread, call: Call) {
        match call {
            Call::Waits(kind) => {
                let top = top_of(thread, |id| self.threads.get(id).map(|watched| &watched.thread)).clone();
                if top.archived_at.is_some() {
                    return;
                }
                let detail = match (top.id == thread.id, kind) {
                    (false, _) => Some(thread.title.clone()),
                    (true, AlertKind::Approval) => self.hub.waiting_call(&thread.id).await,
                    (true, _) => None,
                };
                self.alert(&top, kind, detail);
            }
            Call::Dialog(dialog) => {
                let top = top_of(thread, |id| self.threads.get(id).map(|watched| &watched.thread)).clone();
                if top.archived_at.is_some() {
                    return;
                }
                let said = dialog.text.unwrap_or_else(|| dialog.kind.name().to_string());
                self.alert(&top, AlertKind::Dialog, Some(cut(&said, DIALOG_CHARS)));
            }
            Call::Limit => self.alert(thread, AlertKind::Limit, None),
            Call::Ended { at, after } => {
                let turn = match self.hub.store().turn_ended_since(&thread.id, after, at) {
                    Ok(turn) => turn,
                    Err(error) => {
                        tracing::warn!(thread_id = thread.id, "couldn't read how a turn ended: {error:#}");
                        return;
                    }
                };
                let Some((starter, kind)) = turn.and_then(|(starter, outcome)| Some((starter, ended_kind(outcome)?)))
                else {
                    return;
                };
                let kind = self.chat_kind(thread, kind);
                if starter != TurnStarter::Server {
                    return self.ended(thread, kind, at);
                }
                let releases = self.releases.clone();
                let thread_id = thread.id.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(WOKEN_END_WAITS).await;
                    let _ = releases.send(Release { thread_id, at, kind });
                });
            }
        }
    }

    /// Alerts for the end of a turn the server started by itself, if the thread still rests there.
    fn release(&mut self, release: Release) {
        let Some(watched) = self.threads.get(&release.thread_id) else { return };
        let thread = &watched.thread;
        let still = settled(thread) && !self.agents_work(thread) && thread.turn_ended_at == Some(release.at);
        if !still || thread.archived_at.is_some() || snoozed(thread, release.at, now()) {
            return;
        }
        let thread = thread.clone();
        self.ended(&thread, release.kind, release.at);
    }

    /// A bot's or a group chat's turn that ended well replied, or ran one of the bot's routines.
    fn chat_kind(&mut self, thread: &Thread, kind: AlertKind) -> AlertKind {
        let routine = self.routine_chats.remove(&thread.id);
        let chat = self.bots.contains_key(&thread.id) || self.groups.contains_key(&thread.id);
        match (kind, chat, routine) {
            (AlertKind::Finished, true, true) => AlertKind::Routine,
            (AlertKind::Finished, true, false) => AlertKind::Replied,
            _ => kind,
        }
    }

    fn ended(&mut self, thread: &Thread, kind: AlertKind, at: f64) {
        let state = if kind == AlertKind::Failed { WorkState::Failed } else { WorkState::Finished };
        self.states.insert(thread.id.clone(), (state, at));
        let said = match kind.says_what_was_said() && self.bots.contains_key(&thread.id) {
            true => self.hub.store().latest_reply(&thread.id).ok().flatten().and_then(|(text, _)| said(&text)),
            false => None,
        };
        self.alert(thread, kind, said);
    }

    fn alert(&self, thread: &Thread, kind: AlertKind, detail: Option<String>) {
        let (bot, group) = (self.bots.get(&thread.id), self.groups.get(&thread.id));
        if bot.is_some_and(|bot| bot.muted) || group.is_some_and(|group| group.muted) {
            return;
        }
        let new = NewAlert {
            server_id: self.server_id.clone(),
            thread_id: thread.id.clone(),
            kind,
            thread_title: thread.title.clone(),
            project: self.projects.get(&thread.project_id).cloned().unwrap_or_default(),
            detail,
            bot_id: bot.map(|bot| bot.id.clone()),
            group_id: group.map(|group| group.id.clone()),
            face: bot.map(|bot| bot.face),
        };
        let alert = Alert::new(new, uuid::Uuid::new_v4().to_string(), now());
        let _ = self.alerts.send(alert.clone());
        if let Some(pushes) = &self.pushes {
            let _ = pushes.send(Push::Alert(alert));
        }
    }

    /// Pushes the work when it changed, at most once every `WORK_EVERY`, and once on start, so that
    /// what the server said before it stopped doesn't stay on the phones.
    fn keep_work_sent(&mut self) {
        let Some(pushes) = &self.pushes else { return };
        let now = now();
        self.states.retain(|_, (state, since)| !ended(*state) || *since + ENDED_WORK_STAYS_SECS > now);
        let threads = self.threads.values().map(|watched| &watched.thread);
        let items = work_items(threads, &self.states, &self.projects, &self.bots, &self.groups);
        let unchanged = self.sent.as_ref().is_some_and(|sent| sent.items == items);
        self.held = !unchanged;
        if unchanged || self.sent_at.is_some_and(|at| at.elapsed() < WORK_EVERY) {
            return;
        }
        let work = ServerWork::new(self.server_id.clone(), self.access.name(), items, now);
        let _ = pushes.send(Push::Work(work.clone()));
        self.sent = Some(work);
        self.sent_at = Some(Instant::now());
        self.held = false;
    }

    /// When the work is to be looked at again: once held work may go, or an ended thread leaves it.
    fn work_due(&self) -> Option<Instant> {
        self.pushes.as_ref()?;
        let held = self.sent_at.filter(|_| self.held).map(|at| at + WORK_EVERY);
        let leaves = self
            .states
            .values()
            .filter(|(state, _)| ended(*state))
            .map(|(_, since)| since + ENDED_WORK_STAYS_SECS)
            .min_by(f64::total_cmp)
            .map(|at| Instant::now() + Duration::from_secs_f64((at - now()).max(0.0)));
        held.into_iter().chain(leaves).min()
    }
}

/// What a thread's change calls for.
#[derive(Debug, PartialEq)]
enum Call {
    /// It waits for the user.
    Waits(AlertKind),
    /// A dialog opened on the screen that may hold it up.
    Dialog(Dialog),
    Limit,
    /// Its turn ended at `at`; how is up to the turns that ended after `after`.
    Ended {
        at: f64,
        after: Option<f64>,
    },
}

#[derive(Debug, PartialEq)]
struct Observed {
    calls: Vec<Call>,
    /// The latest end of a turn alerted for or let pass, now.
    handled: Option<f64>,
}

/// What the change from `prior` to `next` calls for, given the latest end of a turn `handled`. The
/// first sight of a thread calls for nothing, and nor does an archived thread. A thread another
/// thread's agent started only calls for what it waits for, which its top parent alerts for. An end
/// while agents the thread started still work is let pass: the turn their report wakes ends it.
fn observe(prior: Option<&Thread>, next: &Thread, handled: Option<f64>, agents_work: bool, now: f64) -> Observed {
    let fresh_end = next.turn_ended_at.filter(|at| settled(next) && handled.is_none_or(|handled| *at > handled));
    let mut observed = Observed { calls: Vec::new(), handled: fresh_end.or(handled) };
    let Some(prior) = prior else { return observed };
    if next.archived_at.is_some() {
        return observed;
    }
    if next.needs_approval && (!prior.needs_approval || prior.asking != next.asking) {
        observed.calls.push(Call::Waits(waiting_kind(next.asking)));
    }
    let opened = next.dialogs.iter().find(|dialog| !prior.dialogs.iter().any(|kept| kept.id == dialog.id));
    if let Some(dialog) = opened {
        observed.calls.push(Call::Dialog(dialog.clone()));
    }
    if next.parent.is_some() {
        return observed;
    }
    if limited(next) && !limited(prior) {
        observed.calls.push(Call::Limit);
    }
    if let Some(at) = fresh_end
        && !agents_work
        && !snoozed(next, at, now)
    {
        observed.calls.push(Call::Ended { at, after: handled });
    }
    observed
}

/// The thread at the top of the threads whose agents started `thread`, as far as `find` knows them.
fn top_of<'a>(thread: &'a Thread, find: impl Fn(&str) -> Option<&'a Thread>) -> &'a Thread {
    let mut top = thread;
    for _ in 0..DEEPEST_PARENT {
        let Some(parent) = top.parent.as_ref().and_then(|parent| find(&parent.thread_id)) else { break };
        top = parent;
    }
    top
}

/// The threads the phones show, the ones waiting for the user first, then those that work, then
/// those that ended, each the most recent first.
fn work_items<'a>(
    threads: impl Iterator<Item = &'a Thread>,
    states: &HashMap<String, (WorkState, f64)>,
    projects: &HashMap<String, String>,
    bots: &HashMap<String, Bot>,
    groups: &HashMap<String, GroupChat>,
) -> Vec<WorkItem> {
    let shown = threads.filter(|thread| thread.parent.is_none() && thread.archived_at.is_none());
    let items: Vec<WorkItem> = shown
        .filter_map(|thread| {
            let (state, since) = *states.get(&thread.id)?;
            let (bot, group) = (bots.get(&thread.id), groups.get(&thread.id));
            if bot.is_some_and(|bot| bot.muted) || group.is_some_and(|group| group.muted) {
                return None;
            }
            Some(WorkItem {
                thread_id: thread.id.clone(),
                title: cut(&thread.title, WORK_TITLE_CHARS),
                project: projects.get(&thread.project_id).cloned().unwrap_or_default(),
                state,
                since,
                bot_id: bot.map(|bot| bot.id.clone()),
                group_id: group.map(|group| group.id.clone()),
            })
        })
        .collect();
    items
}

/// Keeps what the thread is doing now and since when; an ended turn is noted once it alerts.
fn note_state(states: &mut HashMap<String, (WorkState, f64)>, thread: &Thread, agents_work: bool, now: f64) {
    let state = match () {
        _ if thread.needs_approval || !thread.dialogs.is_empty() => WorkState::Waiting,
        _ if thread.running || thread.monitoring || agents_work => WorkState::Working,
        _ => {
            if states.get(&thread.id).is_some_and(|(state, _)| !ended(*state)) {
                states.remove(&thread.id);
            }
            return;
        }
    };
    if states.get(&thread.id).is_none_or(|(kept, _)| *kept != state) {
        states.insert(thread.id.clone(), (state, now));
    }
}

fn settled(thread: &Thread) -> bool {
    !thread.running && !thread.monitoring && !thread.needs_approval
}

fn limited(thread: &Thread) -> bool {
    matches!(thread.interruption, Some(Interruption::Limit { .. }))
}

/// Snoozed now, or when its turn ended at `at`.
fn snoozed(thread: &Thread, at: f64, now: f64) -> bool {
    thread.snoozed_until.is_some_and(|until| until > at.min(now))
}

fn ended(state: WorkState) -> bool {
    matches!(state, WorkState::Finished | WorkState::Failed)
}

fn waiting_kind(asking: Option<Ask>) -> AlertKind {
    match asking {
        Some(Ask::Question) => AlertKind::Question,
        Some(Ask::Plan) => AlertKind::Plan,
        _ => AlertKind::Approval,
    }
}

fn ended_kind(outcome: TurnOutcome) -> Option<AlertKind> {
    match outcome {
        TurnOutcome::Done => Some(AlertKind::Finished),
        TurnOutcome::Failed => Some(AlertKind::Failed),
        _ => None,
    }
}

fn names(projects: Vec<Project>) -> HashMap<String, String> {
    projects.into_iter().map(|project| (project.id, project.name)).collect()
}

/// What a bot's reply says, as a notification shows it: on one line, its quotes as their words and
/// its code and programs left out. None when nothing is left.
fn said(text: &str) -> Option<String> {
    let mut fenced = false;
    let mut words = Vec::new();
    for line in motile_protocol::quotes::plain(text).lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            words.extend(line.split_whitespace().map(str::to_owned));
        }
    }
    let line = words.join(" ");
    (!line.is_empty()).then(|| cut(&line, SAID_CHARS))
}

fn cut(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_string();
    }
    let kept: String = text.chars().take(chars - 1).collect();
    format!("{}…", kept.trim_end())
}

/// Pushes alerts and work to the account's phones through the auth server, one after another.
struct Pusher {
    access: Arc<Access>,
    targets: Option<(Instant, Vec<PushTarget>)>,
}

impl Pusher {
    fn start(access: Arc<Access>) -> mpsc::UnboundedSender<Push> {
        let (sender, pushes) = mpsc::unbounded_channel();
        tokio::spawn(Self { access, targets: None }.run(pushes));
        sender
    }

    async fn run(mut self, mut pushes: mpsc::UnboundedReceiver<Push>) {
        while let Some(push) = pushes.recv().await {
            if let Err(error) = self.push(push).await {
                tracing::warn!("couldn't push to the account's phones: {error:#}");
                self.targets = None;
            }
        }
    }

    async fn push(&mut self, push: Push) -> anyhow::Result<()> {
        let access = self.access.clone();
        let Some((auth, key)) = access.auth() else { return Ok(()) };
        let targets = match &self.targets {
            Some((at, targets)) if at.elapsed() < TARGETS_STAY => targets.clone(),
            _ => {
                let targets = auth.push_targets(key).await?;
                self.targets = Some((Instant::now(), targets.clone()));
                targets
            }
        };
        match push {
            Push::Alert(alert) => {
                let sealed = seal_alert(&targets, alert);
                if sealed.is_empty() {
                    return Ok(());
                }
                auth.push_alerts(key, &sealed).await
            }
            Push::Work(work) => {
                let (working, waiting) = (work.working, work.waiting);
                let sealed = seal_work(&targets, work);
                if sealed.is_empty() {
                    return Ok(());
                }
                auth.push_work(key, &PushWork { working, waiting, sealed }).await
            }
        }
    }
}

/// The alert sealed for each phone that wants its kind.
fn seal_alert(targets: &[PushTarget], alert: Alert) -> Vec<SealedAlert> {
    let (thread_id, kind) = (alert.thread_id.clone(), alert.kind);
    let wanting: Vec<&PushTarget> = targets.iter().filter(|target| target.choices.wants(&alert)).collect();
    let pushed = Pushed::Alert(alert);
    wanting
        .into_iter()
        .filter_map(|target| {
            let sealed = seal_pushed(&target.device, &pushed)?;
            Some(SealedAlert { device: target.device.clone(), thread_id: thread_id.clone(), kind, sealed })
        })
        .collect()
}

/// The work sealed for each phone that shows it.
fn seal_work(targets: &[PushTarget], work: ServerWork) -> Vec<SealedFor> {
    let pushed = Pushed::Work(work);
    let showing = targets.iter().filter(|target| target.live);
    showing
        .filter_map(|target| {
            let sealed = seal_pushed(&target.device, &pushed)?;
            Some(SealedFor { device: target.device.clone(), sealed })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use motile_protocol::alerts::{AlertChoices, PushKey};
    use motile_protocol::identity::DeviceKey;
    use motile_protocol::wire::{Area, DialogKind, ThreadParent};

    use super::*;

    fn thread(id: &str) -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": format!("Thread {id}"), "project_id": "p", "cwd": "/tmp", "agent": "claude",
            "model": null, "effort": null, "access": "full", "created_at": 0.0, "updated_at": 0.0, "done_at": null,
            "running": false, "needs_approval": false, "turn_ended_at": 10.0, "rev": 0
        }))
        .unwrap()
    }

    fn running(id: &str) -> Thread {
        Thread { running: true, ..thread(id) }
    }

    fn asking(id: &str, ask: Ask) -> Thread {
        Thread { needs_approval: true, asking: Some(ask), ..running(id) }
    }

    fn ended_at(id: &str, at: f64) -> Thread {
        Thread { turn_ended_at: Some(at), ..thread(id) }
    }

    fn child_of(parent: &str, thread: Thread) -> Thread {
        Thread {
            parent: Some(ThreadParent { thread_id: parent.into(), server: None, tool_id: None, side: false }),
            ..thread
        }
    }

    fn limit() -> Option<Interruption> {
        Some(Interruption::Limit { resets_at: None, continues: false })
    }

    fn calls(prior: &Thread, next: &Thread) -> Vec<Call> {
        observe(Some(prior), next, prior.turn_ended_at, false, 100.0).calls
    }

    #[test]
    fn a_thread_seen_first_or_archived_never_alerts() {
        let first = observe(None, &asking("t", Ask::Approval), None, false, 100.0);
        assert_eq!(first, Observed { calls: vec![], handled: None });
        let first_ended = observe(None, &ended_at("t", 50.0), Some(10.0), false, 100.0);
        assert_eq!(first_ended, Observed { calls: vec![], handled: Some(50.0) }, "its end is let pass");

        let archived = Thread { archived_at: Some(1.0), ..ended_at("t", 50.0) };
        let observed = observe(Some(&running("t")), &archived, Some(10.0), false, 100.0);
        assert_eq!(observed, Observed { calls: vec![], handled: Some(50.0) });
        assert_eq!(calls(&running("t"), &Thread { archived_at: Some(1.0), ..asking("t", Ask::Approval) }), vec![]);
    }

    #[test]
    fn waiting_for_the_user_alerts_once_for_each_ask() {
        assert_eq!(calls(&running("t"), &asking("t", Ask::Approval)), vec![Call::Waits(AlertKind::Approval)]);
        assert_eq!(calls(&running("t"), &asking("t", Ask::Question)), vec![Call::Waits(AlertKind::Question)]);
        assert_eq!(calls(&asking("t", Ask::Question), &asking("t", Ask::Plan)), vec![Call::Waits(AlertKind::Plan)]);
        assert_eq!(calls(&asking("t", Ask::Approval), &asking("t", Ask::Approval)), vec![]);
        let unasked = Thread { asking: None, ..asking("t", Ask::Approval) };
        assert_eq!(calls(&running("t"), &unasked), vec![Call::Waits(AlertKind::Approval)]);

        let snoozed = Thread { snoozed_until: Some(1000.0), ..asking("t", Ask::Approval) };
        assert_eq!(calls(&running("t"), &snoozed), vec![Call::Waits(AlertKind::Approval)], "a snooze lets it through");
    }

    #[test]
    fn a_dialog_that_opens_alerts_once() {
        let dialog = |id: &str| Dialog {
            id: id.into(),
            kind: DialogKind::Password,
            text: None,
            area: Area { x: 0.4, y: 0.3, width: 0.2, height: 0.2 },
            at: 1.0,
        };
        let held = Thread { dialogs: vec![dialog("d")], ..running("t") };
        assert_eq!(calls(&running("t"), &held), vec![Call::Dialog(dialog("d"))]);
        assert_eq!(calls(&held, &held), vec![]);
        assert_eq!(calls(&held, &running("t")), vec![], "closing alerts for nothing");
        let another = Thread { dialogs: vec![dialog("d"), dialog("e")], ..running("t") };
        assert_eq!(calls(&held, &another), vec![Call::Dialog(dialog("e"))]);
    }

    #[test]
    fn reaching_the_usage_limit_alerts_once() {
        let limited = Thread { interruption: limit(), ..running("t") };
        assert_eq!(calls(&running("t"), &limited), vec![Call::Limit]);
        assert_eq!(calls(&limited, &limited), vec![]);
        let restarted = Thread { interruption: Some(Interruption::Restart), ..running("t") };
        assert_eq!(calls(&running("t"), &restarted), vec![]);
    }

    #[test]
    fn a_turn_that_ends_alerts_once_the_thread_settles() {
        assert_eq!(calls(&running("t"), &ended_at("t", 50.0)), vec![Call::Ended { at: 50.0, after: Some(10.0) }]);

        let monitoring = Thread { monitoring: true, ..ended_at("t", 50.0) };
        let observed = observe(Some(&running("t")), &monitoring, Some(10.0), false, 100.0);
        assert_eq!(observed, Observed { calls: vec![], handled: Some(10.0) }, "it still watches");
        let observed = observe(Some(&monitoring), &ended_at("t", 50.0), Some(10.0), false, 100.0);
        assert_eq!(observed.calls, vec![Call::Ended { at: 50.0, after: Some(10.0) }]);

        let observed = observe(Some(&ended_at("t", 50.0)), &ended_at("t", 50.0), Some(50.0), false, 100.0);
        assert_eq!(observed, Observed { calls: vec![], handled: Some(50.0) }, "that end was alerted for");
    }

    #[test]
    fn a_turn_that_ends_while_its_agents_work_lets_its_end_pass() {
        let observed = observe(Some(&running("t")), &ended_at("t", 50.0), Some(10.0), true, 100.0);
        assert_eq!(observed, Observed { calls: vec![], handled: Some(50.0) });
        let woken = observe(Some(&running("t")), &ended_at("t", 80.0), Some(50.0), false, 100.0);
        assert_eq!(woken.calls, vec![Call::Ended { at: 80.0, after: Some(50.0) }], "the last turn ends it");
    }

    #[test]
    fn a_snoozed_thread_lets_its_end_pass() {
        let snoozed = Thread { snoozed_until: Some(1000.0), ..ended_at("t", 50.0) };
        let observed = observe(Some(&running("t")), &snoozed, Some(10.0), false, 100.0);
        assert_eq!(observed, Observed { calls: vec![], handled: Some(50.0) });

        let snoozed_then = Thread { snoozed_until: Some(60.0), ..ended_at("t", 50.0) };
        assert_eq!(observe(Some(&running("t")), &snoozed_then, Some(10.0), false, 100.0).calls, vec![]);
        let woke_before = Thread { snoozed_until: Some(40.0), ..ended_at("t", 50.0) };
        assert_eq!(observe(Some(&running("t")), &woke_before, Some(10.0), false, 100.0).calls.len(), 1);
    }

    #[test]
    fn a_thread_an_agent_started_only_alerts_for_what_it_waits_for() {
        let child = |thread| child_of("parent", thread);
        assert_eq!(
            calls(&child(running("c")), &child(asking("c", Ask::Question))),
            vec![Call::Waits(AlertKind::Question)]
        );
        assert_eq!(calls(&child(running("c")), &child(ended_at("c", 50.0))), vec![]);
        let limited = Thread { interruption: limit(), ..running("c") };
        assert_eq!(calls(&child(running("c")), &child(limited)), vec![]);

        let top = thread("top");
        let middle = child_of("top", thread("middle"));
        let bottom = child_of("middle", thread("bottom"));
        let threads: HashMap<&str, &Thread> = [("top", &top), ("middle", &middle)].into();
        assert_eq!(top_of(&bottom, |id| threads.get(id).copied()).id, "top");
        assert_eq!(top_of(&top, |id| threads.get(id).copied()).id, "top");
        let orphan = child_of("gone", thread("orphan"));
        assert_eq!(top_of(&orphan, |id| threads.get(id).copied()).id, "orphan", "it alerts for itself");
    }

    #[test]
    fn the_work_shows_the_waiting_then_the_working_then_the_ended_top_threads() {
        let long = Thread { title: "A".repeat(80), ..running("long") };
        let threads = [
            asking("waits", Ask::Approval),
            running("works"),
            long,
            ended_at("finished", 50.0),
            child_of("works", running("child")),
            Thread { archived_at: Some(1.0), ..running("archived") },
            thread("idle"),
        ];
        let mut states = HashMap::new();
        for (index, thread) in threads.iter().enumerate() {
            note_state(&mut states, thread, false, index as f64);
        }
        states.insert("finished".into(), (WorkState::Finished, 50.0));
        let projects = HashMap::from([("p".to_string(), "motile".to_string())]);
        let items = ServerWork::new(
            String::new(),
            String::new(),
            work_items(threads.iter(), &states, &projects, &HashMap::new(), &HashMap::new()),
            0.0,
        )
        .items;
        let shown: Vec<(&str, WorkState)> = items.iter().map(|item| (item.thread_id.as_str(), item.state)).collect();
        assert_eq!(
            shown,
            [
                ("waits", WorkState::Waiting),
                ("long", WorkState::Working),
                ("works", WorkState::Working),
                ("finished", WorkState::Finished),
            ]
        );
        assert_eq!(items[1].title.chars().count(), WORK_TITLE_CHARS);
        assert!(items[1].title.ends_with('…'));
        assert_eq!(items[0].project, "motile");

        let many: Vec<Thread> = (0..10).map(|index| running(&index.to_string())).collect();
        for thread in &many {
            note_state(&mut states, thread, false, 1.0);
        }
        let work = ServerWork::new(
            String::new(),
            String::new(),
            work_items(many.iter(), &states, &projects, &HashMap::new(), &HashMap::new()),
            0.0,
        );
        assert_eq!((work.items.len(), work.working), (motile_protocol::alerts::WORK_ITEMS, 10));
    }

    #[test]
    fn a_thread_keeps_its_state_since_it_came_to_it() {
        let mut states = HashMap::new();
        note_state(&mut states, &running("t"), false, 1.0);
        note_state(&mut states, &running("t"), false, 2.0);
        assert_eq!(states["t"], (WorkState::Working, 1.0));
        note_state(&mut states, &asking("t", Ask::Approval), false, 3.0);
        assert_eq!(states["t"], (WorkState::Waiting, 3.0));
        note_state(&mut states, &thread("t"), false, 4.0);
        assert!(!states.contains_key("t"), "it rests");
        states.insert("t".into(), (WorkState::Finished, 5.0));
        note_state(&mut states, &thread("t"), false, 6.0);
        assert_eq!(states["t"], (WorkState::Finished, 5.0), "its end stays");
        note_state(&mut states, &thread("t"), true, 7.0);
        assert_eq!(states["t"], (WorkState::Working, 7.0), "its agents work");
    }

    #[test]
    fn a_bots_reply_is_told_on_one_line_without_its_code() {
        let reply = "Deploys went out **fine**.\n\n```openui-lang\nroot = Card([])\n```\nAll  green.";
        assert_eq!(said(reply).as_deref(), Some("Deploys went out **fine**. All green."));
        assert_eq!(said("```openui-lang\nroot = Card([])\n```"), None);
        let long = said(&"word ".repeat(200)).unwrap();
        assert!(long.ends_with('…') && long.chars().count() <= SAID_CHARS);
    }

    #[test]
    fn an_alert_is_sealed_for_each_phone_that_wants_it() {
        let (phone, quiet, other) = (DeviceKey::generate(), DeviceKey::generate(), DeviceKey::generate());
        let target = |key: &DeviceKey, choices, live| PushTarget { device: key.public(), choices, live };
        let targets = [
            target(&phone, AlertChoices::default(), true),
            target(&quiet, AlertChoices { finished: false, ..AlertChoices::default() }, false),
        ];
        let new = NewAlert {
            server_id: "s".into(),
            thread_id: "t".into(),
            kind: AlertKind::Finished,
            thread_title: "Fix the login".into(),
            project: "motile".into(),
            detail: None,
            bot_id: None,
            group_id: None,
            face: None,
        };
        let alert = Alert::new(new, "a".into(), 1.0);
        let sealed = seal_alert(&targets, alert.clone());
        assert_eq!(sealed.len(), 1);
        assert_eq!((sealed[0].device.as_str(), sealed[0].thread_id.as_str()), (phone.public().as_str(), "t"));
        assert_eq!(PushKey::of_device(&phone).open_pushed(&sealed[0].sealed), Some(Pushed::Alert(alert)));
        assert_eq!(PushKey::of_device(&other).open(&sealed[0].sealed), None);

        let work = ServerWork::new("s".into(), "studio".into(), vec![], 1.0);
        let sealed = seal_work(&targets, work.clone());
        assert_eq!(sealed.len(), 1, "only the phone that shows the work");
        assert_eq!(PushKey::of_device(&phone).open_pushed(&sealed[0].sealed), Some(Pushed::Work(work)));
    }
}
