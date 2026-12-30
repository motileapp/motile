//! Asking AI in the command panel: a server's writer reads the question, then every server looks for what
//! it made of it, those that are away through another's copies of their threads.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::ASK_PROTOCOL;
use motile_protocol::ask::{Asked, LookIn, MAX_QUESTION, Plan, Question, Sighting};
use motile_protocol::wire::{Item as Entry, ItemKind, Message, PageAt, Request, bot_project_id, group_project_id};
use tokio::task::AbortHandle;

use super::{Core, Input, Splice, Waiting, error_text, regap, relay, short_name, unexpected, without};
use crate::api::Event;
use crate::ask::{self, Answer, Found, Missed, Phase};
use crate::link::{Link, State};
use crate::palette::Item;

/// Longer than a server gives its writer, which says why it gave up.
const READ_WITHIN: Duration = Duration::from_secs(25);
const LOOK_WITHIN: Duration = Duration::from_secs(15);
/// How many servers are tried when one's writer fails.
const READERS: usize = 2;
/// How much of a name list goes with a question.
const MOST_NAMES: usize = 150;
/// How many items a copy shows before and after the one it was read for.
const AROUND: usize = 100;
const NO_SERVER: &str = "Connect to one of your servers to ask AI.";
const NO_NEW_SERVER: &str = "Update one of your servers to ask AI.";

#[derive(Default)]
pub(super) struct Ask {
    session: u64,
    /// Which question this is, so that what comes late for another is dropped.
    serial: u64,
    items: Vec<Item>,
    /// The thread that was open when it was asked.
    open: Option<String>,
    running: Option<AbortHandle>,
    /// The question the shown answer is to, which the next one may go on from.
    before: Option<Asked>,
    plan: Plan,
    found: Vec<Found>,
    missed: Missed,
    answer: Option<Answer>,
}

/// What comes back while a question is answered.
pub(super) enum Heard {
    Planned(Result<Plan, String>),
    /// What a server found, or that it couldn't look, `last` once every server answered.
    Looked {
        server_id: String,
        result: Option<(Vec<Sighting>, bool)>,
        last: bool,
    },
}

impl Core {
    pub(super) fn ask_ai(&mut self, session: u64, question: String, items: Vec<Item>, open: Option<String>) {
        let question: String = question.trim().chars().take(MAX_QUESTION).collect();
        self.stop_asking();
        if question.is_empty() {
            return;
        }
        let before = std::mem::take(&mut self.ask);
        self.ask = Ask {
            session,
            serial: before.serial + 1,
            items,
            open,
            before: before.before.filter(|_| before.session == session),
            ..Ask::default()
        };
        self.answer(&question, Phase::Reading, "Thinking");
        let readers = self.readers();
        if readers.is_empty() {
            let connected = self.servers.iter().any(|server| server.status.state == State::Connected);
            let why = if connected { NO_NEW_SERVER } else { NO_SERVER };
            return self.ask_failed(why.to_string());
        }
        let request = Request::PlanAsk { question: self.question(question) };
        let (inputs, serial) = (self.inputs.clone(), self.ask.serial);
        let running = tokio::spawn(async move {
            let mut result = Err(String::new());
            for reader in readers.into_iter().take(READERS) {
                result = match reader.request_within(&request, READ_WITHIN).await {
                    Ok(Message::AskPlanned { plan }) => Ok(plan),
                    Ok(other) => Err(unexpected(&other)),
                    Err(error) => Err(error_text(error)),
                };
                if result.is_ok() {
                    break;
                }
            }
            let _ = inputs.send(Input::Ask { serial, heard: Heard::Planned(result) });
        });
        self.ask.running = Some(running.abort_handle());
    }

    /// Stops what still runs for the question, on its server too.
    pub(super) fn stop_asking(&mut self) {
        if let Some(running) = self.ask.running.take() {
            running.abort();
        }
        self.ask.serial += 1;
    }

    pub(super) fn ask_heard(&mut self, serial: u64, heard: Heard) {
        if serial != self.ask.serial {
            return;
        }
        match heard {
            Heard::Planned(Ok(plan)) => self.look_up(plan),
            Heard::Planned(Err(error)) => self.ask_failed(error),
            Heard::Looked { server_id, result, last } => self.looked(&server_id, result, last),
        }
    }

    /// The servers whose writer can read a question, the open thread's first.
    fn readers(&self) -> Vec<Arc<Link>> {
        let of_open = |id: &str| {
            let open = self.ask.open.as_deref();
            open.is_some_and(|open| {
                self.servers.iter().any(|server| server.device.public_key == id && server.threads.contains_key(open))
            })
        };
        let mut readers = self.lookers();
        readers.sort_by_key(|(id, _)| (!of_open(id), id.clone()));
        readers.into_iter().map(|(_, link)| link).collect()
    }

    /// The connected servers that can look something up.
    fn lookers(&self) -> Vec<(String, Arc<Link>)> {
        let looks = |server: &&super::Server| {
            server.status.state == State::Connected
                && server.info.as_ref().is_some_and(|info| info.protocol >= ASK_PROTOCOL)
        };
        let lookers = self.servers.iter().filter(looks);
        lookers.filter_map(|server| Some((server.device.public_key.clone(), server.link.clone()?))).collect()
    }

    fn question(&self, text: String) -> Question {
        let mut projects: Vec<String> = self.named_projects().into_keys().collect();
        projects.sort_by_key(|name| name.to_lowercase());
        projects.truncate(MOST_NAMES);
        let mut servers: Vec<String> = self.servers.iter().map(|server| short_name(&server.device.name)).collect();
        servers.dedup();
        Question {
            text,
            today: chrono::Local::now().format("%A, %Y-%m-%d").to_string(),
            rows: ask::offered(&self.ask.items),
            projects,
            servers,
            in_thread: self.ask.open.is_some(),
            before: self.ask.before.clone().map(Box::new),
        }
    }

    /// The projects, the bots and the group chats by name, each with its ids on every server.
    fn named_projects(&self) -> HashMap<String, Vec<String>> {
        let mut named: HashMap<String, Vec<String>> = HashMap::new();
        for server in &self.servers {
            let projects = self.cache.projects(&server.device.public_key);
            let projects = projects.into_iter().map(|project| (project.name, project.id));
            let bots = server.bots.values().map(|bot| (bot.name.clone(), bot_project_id(&bot.id)));
            let groups = server.groups.values().map(|group| (group.title.clone(), group_project_id(&group.id)));
            for (name, id) in projects.chain(bots).chain(groups).filter(|(name, _)| !name.trim().is_empty()) {
                named.entry(name).or_default().push(id);
            }
        }
        named
    }

    fn look_up(&mut self, plan: Plan) {
        let question = self.ask.answer.as_ref().map(|answer| answer.question.clone()).unwrap_or_default();
        self.ask.before = Some(Asked { text: question.clone(), plan: plan.clone() });
        self.ask.plan = plan;
        let lookers = if self.ask.plan.look_in == LookIn::App { Vec::new() } else { self.shared_out() };
        if lookers.is_empty() {
            return self.ask_done();
        }
        let status = match lookers.iter().map(|(_, _, origins)| origins.len() + 1).sum::<usize>() {
            1 => "Searching".to_string(),
            servers => format!("Searching {servers} servers"),
        };
        self.answer(&question, Phase::Searching, &status);
        let lookup = ask::lookup(&self.ask.plan, &self.named_projects(), self.ask.open.as_deref());
        let (inputs, serial) = (self.inputs.clone(), self.ask.serial);
        let running = tokio::spawn(async move {
            let mut asked = tokio::task::JoinSet::new();
            for (server_id, link, origins) in lookers {
                let request = Request::LookUp { lookup: lookup.clone(), limit: ask::LIMIT, origins };
                asked.spawn(async move {
                    let result = match link.request_within(&request, LOOK_WITHIN).await {
                        Ok(Message::LookedUp { found, reading }) => Some((found, reading)),
                        other => {
                            tracing::warn!(server_id, "couldn't look up a question: {other:?}");
                            None
                        }
                    };
                    (server_id, result)
                });
            }
            while let Some(answered) = asked.join_next().await {
                let Ok((server_id, result)) = answered else { continue };
                let heard = Heard::Looked { server_id, result, last: asked.is_empty() };
                let _ = inputs.send(Input::Ask { serial, heard });
            }
        });
        self.ask.running = Some(running.abort_handle());
    }

    /// The servers to ask, each with the ones it answers for from its copies: those that are away, were
    /// removed or run an older version. What no server has is noted as missed.
    fn shared_out(&mut self) -> Vec<(String, Arc<Link>, Vec<String>)> {
        let named = &self.ask.plan.servers;
        let wanted = |server: &super::Server| named.is_empty() || named.contains(&short_name(&server.device.name));
        let lookers = self.lookers();
        let looks: HashSet<&String> = lookers.iter().map(|(id, _)| id).collect();
        let marks = self.relay.marks.iter().filter(|(id, _)| looks.contains(id));
        let marks = marks.map(|(id, marks)| (id.clone(), marks.clone())).collect();
        let mut origins: HashMap<String, Vec<String>> = HashMap::new();
        let mut missed = Missed::default();
        for server in self.servers.iter().filter(|server| wanted(server)) {
            let id = &server.device.public_key;
            if looks.contains(id) {
                origins.entry(id.clone()).or_default();
                continue;
            }
            let holder = relay::best_holder(&marks, id);
            match holder {
                Some(holder) => origins.entry(holder).or_default().push(id.clone()),
                None if server.removed => {}
                None if server.status.state == State::Connected => {
                    missed.outdated.push(short_name(&server.device.name));
                }
                None => missed.away.push(short_name(&server.device.name)),
            }
        }
        let shares =
            lookers.into_iter().filter_map(|(id, link)| origins.remove(&id).map(|origins| (id, link, origins)));
        let shares = shares.collect();
        self.ask.missed = missed;
        shares
    }

    fn looked(&mut self, server_id: &str, result: Option<(Vec<Sighting>, bool)>, last: bool) {
        let name = self.servers.iter().find(|server| server.device.public_key == server_id);
        let name = name.map(|server| short_name(&server.device.name)).unwrap_or_default();
        let wanted = self.ask.plan.servers.is_empty() || self.ask.plan.servers.contains(&name);
        match result {
            None => self.ask.missed.away.push(name),
            Some((found, reading)) => {
                if reading {
                    self.ask.missed.reading.push(name);
                }
                // One asked only for its copies answers with its own threads too.
                self.ask.found.extend(found.into_iter().filter(|sighting| wanted || sighting.origin.is_some()).map(
                    |sighting| Found {
                        server_id: sighting.origin.clone().unwrap_or_else(|| server_id.to_string()),
                        sighting,
                    },
                ));
            }
        }
        if last {
            return self.ask_done();
        }
        let answer = self.ask.answer.clone();
        if let Some(answer) = answer {
            self.answer(&answer.question, Phase::Searching, &answer.status);
        }
    }

    fn ask_done(&mut self) {
        self.ask.running = None;
        let question = self.ask.answer.as_ref().map(|answer| answer.question.clone()).unwrap_or_default();
        self.answer(&question, Phase::Done, "");
    }

    fn ask_failed(&mut self, why: String) {
        self.ask.running = None;
        let Some(answer) = &mut self.ask.answer else { return };
        (answer.phase, answer.status) = (Phase::Failed, String::new());
        answer.note = Some(if why.is_empty() { "That didn't work.".into() } else { why });
        self.emit_answer();
    }

    fn answer(&mut self, question: &str, phase: Phase, status: &str) {
        let chats = if self.ask.found.is_empty() { Vec::new() } else { self.chats(&self.known()) };
        let sections = ask::sections(&self.ask.plan, &self.ask.items, &self.ask.found, &chats);
        self.ask.answer = Some(Answer {
            question: question.to_string(),
            phase,
            status: status.to_string(),
            first_acts: ask::first_acts(&sections),
            sections,
            note: self.ask.missed.note().filter(|_| phase == Phase::Done),
        });
        self.emit_answer();
    }

    fn emit_answer(&self) {
        let Some(answer) = self.ask.answer.clone() else { return };
        self.emit(Event::PanelAnswer { session: self.ask.session, answer });
    }

    /// Reads what is around the item from another server's copy of the thread, as its own server is away.
    pub(super) fn fetch_copied_around(&self, server_id: &str, thread_id: &str, item_id: &str) {
        let Some(link) = self.holder(server_id) else { return };
        let (inputs, origin) = (self.inputs.clone(), server_id.to_string());
        let (thread_id, item_id) = (thread_id.to_string(), item_id.to_string());
        tokio::spawn(async move {
            match link.open_copy(&origin, &thread_id).await {
                Ok(items) => drop(inputs.send(Input::CopiedAround { thread_id, item_id, items })),
                Err(error) => tracing::debug!(thread_id, "couldn't read a copy of the thread: {error:#}"),
            }
        });
    }

    /// Shows what is around the item as the copy has it, and brings the item into sight.
    pub(super) fn copied_around(&mut self, thread_id: &str, item_id: &str, items: Vec<Entry>) {
        let Some(open) = self.open.get_mut(thread_id) else { return };
        let waits = open.reveal.as_ref().is_some_and(|(waiting, _)| waiting == item_id);
        if !waits || open.reveal_page.is_none() {
            return;
        }
        let around = around(items, item_id);
        let (Some(from), Some(to)) = (around.first().map(|item| item.seq), around.last().map(|item| item.seq + 1))
        else {
            return;
        };
        open.reveal_page = None;
        let pointed = open.reveal.take().and_then(|(_, pointed)| pointed);
        let first = open.transcript.first_seq();
        open.unloaded = without(&open.unloaded, &(from..to));
        if first.is_none_or(|first| from < first) {
            open.earlier = from > 0;
            open.unloaded.extend(first.map(|first| to..first));
        }
        open.copied = Some((item_id.to_string(), from..to));
        open.transcript.place(around);
        let mut splices: Vec<Splice> = regap(open).into_iter().collect();
        splices.push(Splice { start: 0, remove: 0, rows: Vec::new() });
        open.rows_after_reveal = splices;
        self.reveal_again(thread_id, item_id, pointed);
        self.emit_rows_after_reveal(thread_id);
    }

    /// Reads what came from a copy again from the thread's own server, once it is back.
    pub(super) fn fetch_again_copied(&mut self, thread_id: &str) {
        let copied = self.open.get(thread_id).and_then(|open| open.copied.as_ref());
        let Some(item_id) = copied.map(|(item_id, _)| item_id.clone()) else { return };
        self.fetch_page(thread_id, PageAt::Around { item_id }, Waiting::default());
    }
}

/// The item's turn from its start, as far as a page goes, and what comes after.
fn around(mut items: Vec<Entry>, item_id: &str) -> Vec<Entry> {
    items.retain(|item| item.parent.is_none());
    items.sort_by_key(|item| item.seq);
    let Some(at) = items.iter().position(|item| item.id == item_id) else { return Vec::new() };
    let turn = items[..at].iter().rposition(|item| matches!(item.kind, ItemKind::TurnEnd { .. }));
    let from = turn.map_or(0, |end| end + 1).max(at.saturating_sub(AROUND));
    items.truncate(at + AROUND);
    items.split_off(from)
}
