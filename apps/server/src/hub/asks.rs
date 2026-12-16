//! Agents asking a bot of the server with ask_bot, and writing to a thread they didn't start with
//! message_agent. Either is answered once the turn that takes the message ends: its reply goes back
//! to the agent that wrote, here or on the server it is on.

use std::sync::Arc;

use anyhow::{Context, bail};
use motile_protocol::wire::{Actor, AgentNotice, Bot, CONTINUE_PROMPT, NoticeBot, NoticeEvent, TurnOutcome};
use serde_json::{Value, json};

use super::children::{Ended, NOTICE_REPLY_CHARS, Status, cut, ended_before, one_line, rank};
use super::{Caller, Hub, Live, NewMessage};
use crate::mcp::AskBot;
use crate::store::Store;

/// How many askers a question may pass through, each asking the next bot.
const MOST_ASKERS: usize = 3;
const YOUR_REPLY: &str = "Your reply goes back to it when your turn ends.";

/// An agent that wrote to the thread and hears the reply of the turn that takes its message.
#[derive(Clone, Debug)]
pub(super) struct Asker {
    message_id: String,
    thread_id: String,
    /// The server its thread is on, when it is another one.
    server: Option<String>,
    /// The threads the question came through, the first asker first, each as `<server>/<thread>`.
    chain: Vec<String>,
    /// Its message is in the transcript, so the turn that ends next answers it.
    taken: bool,
}

/// What the askers of a turn are told: how the turn that took their messages ended, read as it
/// ended, or that their message was taken back before a turn took it.
pub(super) struct Answer {
    askers: Vec<Asker>,
    ended: Option<Ended>,
}

impl Live {
    /// Notes that the turn took the message, which an asker waits to hear the reply to. A turn starts
    /// the agent's asking afresh, but for the chain a reply to what it asked brings back.
    pub(super) fn take_asked(&mut self, store: &Store, message_id: &str, text: &str, notice: Option<&AgentNotice>) {
        if self.tally.is_none() && text != CONTINUE_PROMPT {
            self.settle_cut_askers(store, message_id);
            self.asked_through.clear();
        }
        for key in notice.map(|notice| notice.chain.iter()).into_iter().flatten() {
            if !self.asked_through.contains(key) {
                self.asked_through.push(key.clone());
            }
        }
        if let Some(asker) = self.askers.iter_mut().find(|asker| asker.message_id == message_id) {
            asker.taken = true;
        }
    }

    /// A new turn that doesn't continue one a limit or a restart cut answers the askers of that one
    /// with how it ended.
    pub(super) fn settle_cut_askers(&mut self, store: &Store, starting: &str) {
        self.settle_askers(store, |live, asker| {
            asker.taken && asker.message_id != starting && !live.given.iter().any(|given| given.id == asker.message_id)
        });
    }

    /// Reads the reply of the turn that ended for the askers whose messages it took, before the
    /// next message starts another. A turn that goes on later, after a limit or a restart, answers
    /// them then.
    pub(super) fn note_answers(&mut self, store: &Store, outcome: TurnOutcome) {
        if !matches!(outcome, TurnOutcome::Done | TurnOutcome::Failed | TurnOutcome::Stopped) {
            return;
        }
        // A message given too late for the turn starts the next one, which answers it.
        let stopped = outcome == TurnOutcome::Stopped;
        self.settle_askers(store, |live, asker| {
            asker.taken && (stopped || !live.given.iter().any(|given| given.id == asker.message_id))
        });
    }

    /// Answers the askers `answered` picks with how the thread's last turn ended.
    fn settle_askers(&mut self, store: &Store, answered: impl Fn(&Live, &Asker) -> bool) {
        let (askers, waiting): (Vec<Asker>, _) =
            std::mem::take(&mut self.askers).into_iter().partition(|asker| answered(self, asker));
        self.askers = waiting;
        if askers.is_empty() {
            return;
        }
        let thread_id = self.stored.thread.id.clone();
        if let Err(error) = self.flush(store) {
            tracing::error!(thread_id, "couldn't save streamed text: {error:#}");
        }
        let later: Vec<String> = self.given.iter().map(|given| given.id.clone()).collect();
        match ended_before(store, &thread_id, &later) {
            Ok(ended) => self.answers.push(Answer { askers, ended: Some(ended) }),
            Err(error) => tracing::error!(thread_id, "couldn't read the reply to an asker: {error:#}"),
        }
    }

    /// The asker of a message taken back before a turn took it is told so.
    pub(super) fn take_back_asked(&mut self, message_id: &str) {
        let Some(index) = self.askers.iter().position(|asker| asker.message_id == message_id) else { return };
        let asker = self.askers.remove(index);
        self.answers.push(Answer { askers: vec![asker], ended: None });
    }

    /// Every asker of a thread that goes away is told it gets no reply.
    pub(super) fn take_back_all_asked(&mut self) {
        let askers = std::mem::take(&mut self.askers);
        if !askers.is_empty() {
            self.answers.push(Answer { askers, ended: None });
        }
    }
}

impl Hub {
    /// The bot of this server named by its id, its name or its chat's id.
    pub(super) fn bot_named(&self, given: &str) -> anyhow::Result<Bot> {
        let given = given.trim();
        let bots = self.lock_bots();
        if let Some(bot) = bots.values().map(|state| &state.bot).find(|bot| bot.id == given || bot.chat_id == given) {
            return Ok(bot.clone());
        }
        let named: Vec<&Bot> =
            bots.values().map(|state| &state.bot).filter(|bot| bot.name.eq_ignore_ascii_case(given)).collect();
        match named[..] {
            [bot] => Ok(bot.clone()),
            [] => bail!("Your server has no bot {given}."),
            _ => bail!("Several bots are named {given}. Name the one you mean by its id."),
        }
    }

    /// Whether a bot of this server is called `name`.
    pub(super) fn bot_name_taken(&self, name: &str) -> bool {
        self.lock_bots().values().any(|state| state.bot.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Asks a bot: its chat gets the question as a message from the caller, which hears its reply.
    pub async fn ask_bot(self: &Arc<Self>, caller: &Caller, ask: AskBot) -> anyhow::Result<Value> {
        let question = ask.question.trim().to_string();
        if question.is_empty() {
            bail!("Give the bot a question.");
        }
        let bot = self.bot_named(&ask.bot)?;
        if caller.remote.is_none() && caller.thread_id == bot.chat_id {
            bail!("That bot is you.");
        }
        if bot.asleep_at.is_some() {
            bail!("{} is resting. Only the user brings it back.", bot.name);
        }
        if self.in_routine(caller).await {
            bail!("While a routine runs, you don't ask bots.");
        }
        let chain = self.may_wait(caller, ask.chain, &bot.chat_id, &bot.name).await?;
        let from = self.asked_by(caller).await;
        let by = self.asker_actor(caller).await;
        let context = json!({ "asked_by": from, "with": "ask_bot", "your_reply": YOUR_REPLY });
        self.write_and_hear(caller, &bot.chat_id, question, by, context, chain).await?;
        Ok(json!({
            "bot": { "id": bot.id, "name": bot.name },
            "status": if bot.running { "queued" } else { "asked" },
            "note": "You are told its reply when its turn ends. End your turn instead of waiting for it.",
        }))
    }

    /// Writes to a thread the caller didn't start, which waits for the turn that runs to end, and
    /// has the caller hear its reply.
    pub(super) async fn message_peer(
        self: &Arc<Self>,
        caller: &Caller,
        thread_id: &str,
        text: String,
        chain: Vec<String>,
    ) -> anyhow::Result<()> {
        if self.slot(thread_id).is_some_and(|slot| slot.group.is_some()) {
            bail!("That is a group chat, which answers the user. Read it with read_thread instead.");
        }
        let bot = self.bot_named(thread_id).ok();
        if let Some(bot) = bot.as_ref().filter(|bot| bot.asleep_at.is_some()) {
            bail!("{} is resting. Only the user brings it back.", bot.name);
        }
        let title = self.thread(thread_id).await.map(|thread| thread.title).unwrap_or_default();
        let name = bot.map_or_else(|| format!("\"{title}\""), |bot| bot.name);
        let chain = self.may_wait(caller, chain, thread_id, &name).await?;
        self.wake(thread_id).await;
        let from = self.asked_by(caller).await;
        let context = json!({ "sent_by": from, "with": "message_agent", "your_reply": YOUR_REPLY });
        let by = self.asker_actor(caller).await;
        self.write_and_hear(caller, thread_id, text, by, context, chain).await
    }

    /// Whether the caller may wait on the reply of the thread `to`, named `name`: not from a group
    /// chat, not with more access than its own, and not back to one the question came through. Gives
    /// the chain the question goes on with.
    async fn may_wait(
        &self,
        caller: &Caller,
        mut chain: Vec<String>,
        to: &str,
        name: &str,
    ) -> anyhow::Result<Vec<String>> {
        self.refuse_group_agents(caller)?;
        let own = self.own_thread(caller).await?;
        let thread = self.thread(to).await.context("Your server has no thread with that id.")?;
        if rank(thread.access) > rank(own.access) {
            bail!("{name} has more access than you have, so only the user can drive it.");
        }
        chain.push(self.full_key(caller.server(), &caller.thread_id));
        if chain.contains(&self.full_key(None, to)) {
            bail!("{name} asked you, or asked who asks you. Answer it instead of asking it back.");
        }
        if chain.len() > MOST_ASKERS {
            bail!("This question came through {MOST_ASKERS} agents already. Answer with what you know.");
        }
        Ok(chain)
    }

    /// The questions that reach the caller's thread come through, so that it asks none of them back:
    /// those it works on, and those whose replies woke it.
    pub async fn ask_chain(&self, caller_thread: &str) -> Vec<String> {
        let Some(live) = self.live(caller_thread).await else { return Vec::new() };
        let mut chain = live.asked_through.clone();
        for key in live.askers.iter().filter(|asker| asker.taken).flat_map(|asker| asker.chain.iter()) {
            if !chain.contains(key) {
                chain.push(key.clone());
            }
        }
        chain
    }

    async fn write_and_hear(
        self: &Arc<Self>,
        caller: &Caller,
        thread_id: &str,
        text: String,
        by: Actor,
        context: Value,
        chain: Vec<String>,
    ) -> anyhow::Result<()> {
        let message_id = uuid::Uuid::new_v4().to_string();
        let asker = Asker {
            message_id: message_id.clone(),
            thread_id: caller.thread_id.clone(),
            server: caller.server().map(str::to_string),
            chain,
            taken: false,
        };
        self.live_or(thread_id, "That thread no longer exists.").await?.askers.push(asker);
        let message =
            NewMessage { context: Some(context), message_id: Some(message_id.clone()), ..NewMessage::text(text, by) };
        let sent = self.send(Some(thread_id.to_string()), None, message).await;
        if sent.is_err()
            && let Some(mut live) = self.live(thread_id).await
        {
            live.askers.retain(|asker| asker.message_id != message_id);
        }
        sent.map(drop)
    }

    /// Tells the askers what the turns that ended replied to them.
    pub(super) fn answer_askers(self: &Arc<Self>, live: &mut Live) {
        for answer in std::mem::take(&mut live.answers) {
            let (notice, text) = self.answer_notice(live, answer.ended);
            let hub = self.clone();
            tokio::spawn(async move {
                for asker in answer.askers {
                    // Its own key, last, is left out: the chain it asked through.
                    let chain = asker.chain[..asker.chain.len().saturating_sub(1)].to_vec();
                    let notice = AgentNotice { chain, ..notice.clone() };
                    if let Err(error) = hub.tell_asker(&asker, notice, text.clone()).await {
                        tracing::warn!(asker.thread_id, "couldn't tell an agent the reply it waited for: {error:#}");
                    }
                }
            });
        }
    }

    fn answer_notice(&self, live: &Live, ended: Option<Ended>) -> (AgentNotice, String) {
        let thread = &live.stored.thread;
        let bot = live.stored.bot_id.as_deref().and_then(|bot_id| self.bot_named(bot_id).ok());
        let named = match &bot {
            Some(bot) => format!("The bot {} ({})", bot.name, bot.id),
            None => format!("Agent \"{}\" ({})", thread.title, thread.id),
        };
        let (event, text, summary) = match ended {
            None => {
                let text = format!("{named} won't reply: your message was taken back, or its thread is gone.");
                (NoticeEvent::Stopped, text, None)
            }
            Some(Ended { status: Status::Failed, error, .. }) => {
                let error = error.unwrap_or_else(|| "It reported an error.".to_string());
                (NoticeEvent::Failed, format!("{named} failed: {error}"), Some(one_line(&error)))
            }
            Some(Ended { status: Status::Stopped, .. }) => {
                (NoticeEvent::Stopped, format!("{named} was stopped before it replied."), None)
            }
            Some(Ended { reply, .. }) => {
                let reply = reply.unwrap_or_else(|| "It finished without a reply.".to_string());
                let text = format!("{named} replied:\n\n{}", cut(&reply, NOTICE_REPLY_CHARS, &thread.id));
                (NoticeEvent::Finished, text, Some(one_line(&reply)))
            }
        };
        let notice = AgentNotice {
            thread_id: thread.id.clone(),
            title: bot.as_ref().map_or_else(|| thread.title.clone(), |bot| bot.name.clone()),
            event,
            agent: thread.agent,
            summary,
            repair: false,
            server: None,
            journal_only: false,
            bot: bot.map(|bot| NoticeBot { id: bot.id, face: bot.face }),
            chain: Vec::new(),
        };
        (notice, text)
    }

    async fn tell_asker(self: &Arc<Self>, asker: &Asker, notice: AgentNotice, text: String) -> anyhow::Result<()> {
        if let Some(server) = &asker.server {
            let text = text + &self.reached_here().await;
            return self.send_link_notice(server, &asker.thread_id, notice, text, None);
        }
        let Some(mut live) = self.live(&asker.thread_id).await else { return Ok(()) };
        self.tell(&mut live, notice, text)
    }

    /// Who writes, as the thread written to is told.
    async fn asked_by(&self, caller: &Caller) -> String {
        if let Some((_, remote)) = &caller.remote {
            return match &remote.bot {
                Some(bot) => format!("the bot {} ({}) on another server", bot.name, bot.id),
                None => {
                    format!("the agent of the thread \"{}\" ({}) on another server", remote.title, remote.thread_id)
                }
            };
        }
        if let Some(bot) = self.caller_bot(caller) {
            return format!("the bot {} ({})", bot.name, bot.id);
        }
        match self.thread(&caller.thread_id).await {
            Some(thread) => format!("the agent of the thread \"{}\" ({})", thread.title, thread.id),
            None => "another agent".to_string(),
        }
    }

    /// The bot asks as itself, with its face; another agent as the agent of its thread.
    async fn asker_actor(&self, caller: &Caller) -> Actor {
        let remote = caller.remote.as_ref().and_then(|(_, remote)| remote.bot.clone());
        let bot = remote.map(|bot| (bot.id, bot.name, bot.face));
        let bot = bot.or_else(|| self.caller_bot(caller).map(|bot| (bot.id, bot.name, bot.face)));
        match bot {
            Some((bot_id, name, face)) => Actor::Bot { bot_id, name, face: Some(face) },
            None => self.agent_actor(caller).await,
        }
    }

    pub(super) fn caller_bot(&self, caller: &Caller) -> Option<Bot> {
        let bot_id = self.slot(&caller.thread_id).filter(|_| caller.remote.is_none())?.bot?;
        self.bot_named(&bot_id).ok()
    }

    /// A thread as `<server>/<thread>`, alike whichever server says it.
    fn full_key(&self, server: Option<&str>, thread_id: &str) -> String {
        let me = self.links().map(|links| links.me().to_string()).unwrap_or_default();
        format!("{}/{thread_id}", server.unwrap_or(&me))
    }
}
