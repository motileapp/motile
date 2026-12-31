//! The server's group chats: their records, their chats on the threads' runtime, and the turns of
//! their members, one after another, each in a session of its own with its own agent and folder.

use std::sync::Arc;

use anyhow::{Context, bail};
use motile_protocol::now;
use motile_protocol::skills::{Answering, answering, unmet_text};
use motile_protocol::wire::{
    Actor, Bot, GroupChange, GroupChat, GroupMessage, Item, ItemKind, Message, NewGroup, Queued, SkillMention,
    SkillSource, Thread, TurnOutcome, TurnStarter, bot_project_id, group_project_id, members_title, mentioned,
};

use super::{Hub, Live, Slot, new_id};
use crate::activity::Tally;
use crate::agents::skills;
use crate::bots::{self, BotBrief};
use crate::groups::{self, GroupRecord, Seat};
use crate::store::{Store, StoredThread, TitleSource};
use crate::ui;

/// A group chat as the server keeps it, and as the clients were last told.
pub(super) struct GroupState {
    pub(super) record: GroupRecord,
    pub(super) group: GroupChat,
    /// A member answers, or one waits to.
    going: bool,
    /// The member whose turn runs.
    speaking: Option<String>,
}

/// The members still to answer, one after another, and the one that does now.
pub(super) struct Speaking {
    next: Vec<Answer>,
    /// The hand-overs since the user's message.
    hand_overs: u32,
    turn: Option<MemberTurn>,
}

/// A member to answer, and what it answers: who wrote it, and what, and the skills of the user's
/// message that the member runs.
struct Answer {
    bot_id: String,
    from: String,
    text: String,
    skills: Vec<SkillMention>,
}

/// The turn of a member that runs.
pub(super) struct MemberTurn {
    bot_id: String,
    name: String,
    item: Option<Item>,
    nothing_new: bool,
    outcome: Option<TurnOutcome>,
    /// What the chat showed before it, which a member with nothing to add leaves as it was.
    turn_ended_at: Option<f64>,
    position: f64,
}

impl Hub {
    pub(super) fn lock_groups(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, GroupState>> {
        self.groups.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every group chat, as the clients were last told.
    pub fn groups(&self) -> Vec<GroupChat> {
        let mut groups: Vec<GroupChat> = self.lock_groups().values().map(|state| state.group.clone()).collect();
        groups.sort_by(|a, b| a.created_at.total_cmp(&b.created_at));
        groups
    }

    /// The bot whose agent works in the chat: the chat's bot, or the member of the group chat whose
    /// turn runs.
    pub(super) fn acting_bot(&self, chat_id: &str) -> Option<String> {
        let slot = self.slot(chat_id)?;
        if let Some(bot_id) = slot.bot {
            return Some(bot_id);
        }
        self.lock_groups().get(slot.group.as_deref()?)?.speaking.clone()
    }

    pub async fn create_group(self: &Arc<Self>, new: NewGroup) -> anyhow::Result<GroupChat> {
        let id = match new.id {
            Some(id) if uuid::Uuid::parse_str(&id).is_err() => bail!("{id} isn't a group chat's id."),
            Some(id) => id,
            None => new_id(),
        };
        if let Some(state) = self.lock_groups().get(&id) {
            return Ok(state.group.clone());
        }
        let members = self.checked_members(new.members)?;
        let created_at = now();
        let record = GroupRecord {
            id: id.clone(),
            chat_id: new_id(),
            title: new.title.map(|title| title.trim().to_string()).unwrap_or_default(),
            members,
            asleep_at: None,
            woke_at: None,
            muted: false,
            created_at,
            updated_at: created_at,
        };
        let first = self.lock_bots().get(&record.members[0]).map(|state| state.bot.chat());
        let first = first.context("That bot is no longer on your server.")?;
        let chat = Thread {
            id: record.chat_id.clone(),
            project_id: group_project_id(&id),
            created_at,
            updated_at: created_at,
            position: created_at,
            working_position: created_at,
            running: false,
            needs_approval: false,
            asking: None,
            turn_ended_at: None,
            interruption: None,
            dialogs: Vec::new(),
            goal: None,
            rev: 0,
            ..first
        };
        let stored = StoredThread {
            thread: chat,
            session_id: None,
            title_source: TitleSource::User,
            next_seq: 0,
            worktree: None,
            reports: false,
            started_by: None,
            started_on: None,
            bot_id: None,
            group_id: Some(id.clone()),
        };
        self.store.save_thread(&stored)?;
        self.store.save_group(&record)?;
        let live = Live::new(stored, self.media.clone(), self.readable.clone(), self.highlighted.clone());
        let group = self.group_of(&record, &live.stored.thread, false, None);
        self.lock_threads().insert(record.chat_id.clone(), Slot::new(live));
        self.lock_groups()
            .insert(id.clone(), GroupState { record, group: group.clone(), going: false, speaking: None });
        self.send_list(Message::GroupUpsert { group: group.clone() });
        Ok(group)
    }

    pub async fn update_group(&self, group_id: &str, change: GroupChange) -> anyhow::Result<()> {
        let members = change.members.map(|members| self.checked_members(members)).transpose()?;
        let chat_id = self.change_group(group_id, |record| {
            if let Some(title) = &change.title {
                record.title = title.trim().to_string();
            }
            if let Some(members) = members {
                record.members = members;
            }
            if let Some(muted) = change.muted {
                record.muted = muted;
            }
            if change.position.is_some() {
                record.woke_at = None;
            }
        })?;
        let mut live = self.live_or(&chat_id, "The group chat's chat is gone.").await?;
        let thread = &mut live.stored.thread;
        if let Some(position) = change.position {
            thread.position = position;
        }
        if let Some(position) = change.working_position {
            thread.working_position = position;
        }
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    pub async fn sleep_group(&self, group_id: &str) -> anyhow::Result<()> {
        let chat_id = self.change_group(group_id, |record| {
            record.asleep_at = record.asleep_at.or_else(|| Some(now()));
        })?;
        self.announce_group_chat(&chat_id).await;
        Ok(())
    }

    /// Wakes the group chat to the top of the list, or where it was with `keep_place`.
    pub async fn wake_group(&self, group_id: &str, keep_place: bool) -> anyhow::Result<()> {
        let chat_id = self.change_group(group_id, |record| {
            record.asleep_at = None;
            if !keep_place {
                record.woke_at = Some(now());
            }
        })?;
        self.announce_group_chat(&chat_id).await;
        Ok(())
    }

    /// Deletes the group chat and its chat. Its bots stay as they are.
    pub async fn delete_group(self: &Arc<Self>, group_id: &str) -> anyhow::Result<()> {
        let chat_id = self.lock_groups().get(group_id).map(|state| state.record.chat_id.clone());
        let Some(chat_id) = chat_id else { return Ok(()) };
        self.delete_one(&chat_id).await?;
        self.store.delete_group(group_id)?;
        self.lock_groups().remove(group_id);
        self.send_list(Message::GroupDeleted { group_id: group_id.to_string() });
        Ok(())
    }

    /// Takes a deleted bot out of the group chats it was in. One left with fewer than two members can
    /// be read and takes no more messages.
    pub(super) async fn leave_groups(&self, bot_id: &str) {
        let left: Vec<String> = {
            let mut groups = self.lock_groups();
            let within = groups.values_mut().filter(|state| state.record.members.iter().any(|member| member == bot_id));
            within
                .filter_map(|state| {
                    state.record.members.retain(|member| member != bot_id);
                    state.record.updated_at = now();
                    match self.store.save_group(&state.record) {
                        Ok(()) => Some(state.record.chat_id.clone()),
                        Err(error) => {
                            tracing::error!(bot_id, "couldn't take a bot out of a group chat: {error:#}");
                            None
                        }
                    }
                })
                .collect()
        };
        for chat_id in left {
            self.announce_group_chat(&chat_id).await;
        }
    }

    /// Two or more of the server's bots, each once.
    fn checked_members(&self, members: Vec<String>) -> anyhow::Result<Vec<String>> {
        let mut checked: Vec<String> = Vec::new();
        let bots = self.lock_bots();
        for bot_id in members {
            if !bots.contains_key(&bot_id) {
                bail!("That bot is no longer on your server.");
            }
            if !checked.contains(&bot_id) {
                checked.push(bot_id);
            }
        }
        if checked.len() < 2 {
            bail!("A group chat needs two bots or more.");
        }
        Ok(checked)
    }

    /// Changes the group chat's record and keeps it, and answers with its chat's id.
    fn change_group(&self, group_id: &str, change: impl FnOnce(&mut GroupRecord)) -> anyhow::Result<String> {
        let mut groups = self.lock_groups();
        let state = groups.get_mut(group_id).context("That group chat is no longer on your server.")?;
        let mut record = state.record.clone();
        change(&mut record);
        record.updated_at = now();
        self.store.save_group(&record)?;
        state.record = record;
        Ok(state.record.chat_id.clone())
    }

    async fn announce_group_chat(&self, chat_id: &str) {
        let Some(live) = self.live(chat_id).await else { return };
        self.announce(&live.stored.thread);
    }

    /// Tells the clients how the group chat is now, its chat being `chat`. One asleep wakes by
    /// itself once a member said something, or once one needs the user.
    pub(super) fn announce_group(&self, group_id: &str, chat: &Thread) {
        let latest = match chat.running {
            true => None,
            false => self.store.latest_member_reply(&chat.id).ok().flatten(),
        };
        let latest =
            latest.map(|(text, at, bot_id, name)| GroupMessage { text: bots::latest_text(&text), at, bot_id, name });
        let mut groups = self.lock_groups();
        let Some(state) = groups.get_mut(group_id) else { return };
        let before = &state.group;
        let ended = chat.turn_ended_at.is_some_and(|at| before.turn_ended_at.is_none_or(|was| at > was));
        let needs = chat.needs_approval && !before.needs_approval;
        if state.record.asleep_at.is_some() && (ended || needs) {
            state.record.asleep_at = None;
            state.record.woke_at = Some(now());
            if let Err(error) = self.store.save_group(&state.record) {
                tracing::error!(group_id, "couldn't keep a group chat awake: {error:#}");
            }
        }
        let latest = latest.or_else(|| state.group.latest.clone().filter(|_| chat.running));
        let group = self.group_of(&state.record, chat, state.going, state.speaking.clone());
        state.group = GroupChat { latest, ..group };
        let group = state.group.clone();
        let members = state.record.members.clone();
        drop(groups);
        self.send_list(Message::GroupUpsert { group });
        if ended {
            self.note_memory_versions(&members);
        }
    }

    /// The group chat as the clients are told it, its chat being `chat`.
    fn group_of(&self, record: &GroupRecord, chat: &Thread, going: bool, speaking: Option<String>) -> GroupChat {
        let names: Vec<String> = {
            let bots = self.lock_bots();
            record.members.iter().filter_map(|bot_id| Some(bots.get(bot_id)?.record.name.clone())).collect()
        };
        GroupChat {
            id: record.id.clone(),
            chat_id: record.chat_id.clone(),
            title: if record.title.is_empty() { members_title(&names) } else { record.title.clone() },
            titled: !record.title.is_empty(),
            members: record.members.clone(),
            created_at: record.created_at,
            updated_at: record.updated_at.max(chat.updated_at),
            asleep_at: record.asleep_at,
            muted: record.muted,
            position: record.woke_at.map_or(chat.position, |woke_at| chat.position.max(woke_at)),
            working_position: chat.working_position,
            running: going || chat.running,
            speaking,
            needs_approval: chat.needs_approval,
            asking: chat.asking,
            turn_ended_at: chat.turn_ended_at,
            interruption: chat.interruption,
            dialogs: chat.dialogs.clone(),
            latest: None,
            rev: chat.rev,
            closed: record.members.len() < 2,
        }
    }

    /// What the agent of the member whose turn runs is told of who it is and of the group chat.
    pub(super) fn member_brief(&self, live: &Live) -> Option<BotBrief> {
        let group_id = live.stored.group_id.as_deref()?;
        let bot_id = live.speaking()?;
        let brief = self.bot_brief(bot_id)?;
        let groups = self.lock_groups();
        let group = &groups.get(group_id)?.group;
        let bots = self.lock_bots();
        let others: Vec<Seat> = group
            .members
            .iter()
            .filter(|member| *member != bot_id)
            .filter_map(|member| bots.get(member))
            .map(|state| Seat { name: &state.record.name, description: &state.record.description })
            .collect();
        let note = groups::note(&group.title, &brief.name, &others);
        Some(BotBrief { group: Some(note), ..brief })
    }

    /// The user's message to a group chat: answered by the members it @mentions, or else by every
    /// member in order, one after another. It waits while members answer one before it.
    pub(super) fn send_to_group(self: &Arc<Self>, live: &mut Live, message: Queued) -> anyhow::Result<()> {
        let Some(group_id) = live.stored.group_id.clone() else { return Ok(()) };
        if self.lock_groups().get(&group_id).is_none_or(|state| state.group.closed) {
            bail!("This group chat has fewer than two bots left, so it takes no more messages.");
        }
        if let Err(unmet) = self.answerers(&group_id, &message.text, false) {
            bail!("{}. @mention who should answer.", unmet_text(&unmet));
        }
        if live.members.is_some() || live.busy() || live.stored.thread.running {
            live.queued.push(message);
            live.save_queued(&self.store)?;
            live.send_activity();
            return Ok(());
        }
        self.answer_in_group(live, &group_id, message)
    }

    fn answer_in_group(self: &Arc<Self>, live: &mut Live, group_id: &str, mut message: Queued) -> anyhow::Result<()> {
        let text = message.text.clone();
        message.programs = super::untold_programs(&self.store, &live.stored.thread.id, &message)?;
        let told = ui::told(&text, message.context.as_ref(), &message.programs);
        let told = super::with_attachments(&told, &message.attachments);
        live.stored.thread.interruption = None;
        live.append_queued(&self.store, message)?;
        let answering = self.answerers(group_id, &text, true).unwrap_or_default();
        let from = "The user".to_string();
        let next = answering
            .into_iter()
            .map(|(bot_id, skills)| Answer { bot_id, from: from.clone(), text: told.clone(), skills })
            .collect();
        live.members = Some(Speaking { next, hand_overs: 0, turn: None });
        self.set_going(group_id, true, None);
        self.next_member(live)?;
        Ok(())
    }

    /// The members that answer the user's `text`, each with the skills of it that member runs, or
    /// the skills it names that no member has all of. `lenient`, a message already taken goes to
    /// the members that have any of those instead.
    fn answerers(
        &self,
        group_id: &str,
        text: &str,
        lenient: bool,
    ) -> Result<Vec<(String, Vec<SkillMention>)>, Vec<String>> {
        let members = self.named_members(group_id);
        let listed = self.member_skills(&members);
        let of = |bot_id: &str| {
            listed.iter().find(|(id, _)| id == bot_id).map(|(_, skills)| skills.as_slice()).unwrap_or_default()
        };
        // What every agent has, as compacting, chooses no one.
        let has = |bot_id: &str, name: &str| {
            of(bot_id).iter().any(|skill| skill.name == name && skill.source != SkillSource::System)
        };
        let answering: Vec<&str> = match answering(text, &members, has) {
            Answering::Everyone => members.iter().map(|(bot_id, _)| bot_id.as_str()).collect(),
            Answering::Mentioned(bot_ids) | Answering::Skilled(bot_ids) => bot_ids,
            Answering::Unmet(unmet) if !lenient => return Err(unmet),
            Answering::Unmet(unmet) => members
                .iter()
                .map(|(bot_id, _)| bot_id.as_str())
                .filter(|bot_id| unmet.iter().any(|skill| has(bot_id, skill)))
                .collect(),
        };
        Ok(answering.into_iter().map(|bot_id| (bot_id.to_string(), skills::mentioned(text, of(bot_id)))).collect())
    }

    /// The skills the user's `text` names that a member of the group chat has, for its chips.
    pub(super) fn group_mentions(&self, group_id: &str, text: &str) -> Vec<SkillMention> {
        let listed = self.member_skills(&self.named_members(group_id));
        let all: Vec<_> = listed.into_iter().flat_map(|(_, skills)| skills).collect();
        skills::mentioned(text, &all)
    }

    /// The group chat's members that are still bots of the server, by id and name, in order.
    pub(super) fn named_members(&self, group_id: &str) -> Vec<(String, String)> {
        let members = self.lock_groups().get(group_id).map(|state| state.record.members.clone()).unwrap_or_default();
        let bots = self.lock_bots();
        members
            .into_iter()
            .filter_map(|bot_id| Some((bot_id.clone(), bots.get(&bot_id)?.record.name.clone())))
            .collect()
    }

    fn set_going(&self, group_id: &str, going: bool, speaking: Option<String>) {
        if let Some(state) = self.lock_groups().get_mut(group_id) {
            state.going = going;
            state.speaking = speaking;
        }
    }

    /// Starts the turn of the next member to answer that is still in the group chat. `false` when
    /// none is left.
    fn next_member(self: &Arc<Self>, live: &mut Live) -> anyhow::Result<bool> {
        let Some(group_id) = live.stored.group_id.clone() else { return Ok(false) };
        loop {
            let Some(speaking) = live.members.as_mut() else { return Ok(false) };
            if speaking.next.is_empty() {
                return Ok(false);
            }
            let answer = speaking.next.remove(0);
            let Some(bot) = self.member(&group_id, &answer.bot_id) else { continue };
            self.start_member_turn(live, &group_id, bot, &answer)?;
            return Ok(true);
        }
    }

    /// The bot, while it is a member of the group chat.
    fn member(&self, group_id: &str, bot_id: &str) -> Option<Bot> {
        let within = self.lock_groups().get(group_id)?.record.members.iter().any(|member| member == bot_id);
        within.then(|| self.lock_bots().get(bot_id).map(|state| state.bot.clone()))?
    }

    /// Runs the member's turn in the group chat as its own agent would in its own chat: its agent,
    /// account, model, access and home folder, in its session of this group chat.
    fn start_member_turn(
        self: &Arc<Self>,
        live: &mut Live,
        group_id: &str,
        bot: Bot,
        answer: &Answer,
    ) -> anyhow::Result<()> {
        live.let_go();
        let thread = &mut live.stored.thread;
        thread.agent = bot.agent;
        thread.agent_account = bot.agent_account.clone();
        thread.model = bot.model.clone();
        thread.effort = bot.effort.clone();
        thread.access = bot.access;
        thread.cwd = bot.home.clone();
        thread.project_id = bot_project_id(&bot.id);
        live.stored.session_id = None;
        live.session_model = None;
        live.mcp_token = None;
        live.skills = answer.skills.clone();
        let speaking = live.members.as_mut().context("No member answers now.")?;
        speaking.turn = Some(MemberTurn {
            bot_id: bot.id.clone(),
            name: bot.name.clone(),
            item: None,
            nothing_new: false,
            outcome: None,
            turn_ended_at: live.stored.thread.turn_ended_at,
            position: live.stored.thread.position,
        });
        let kind =
            ItemKind::MemberTurn { bot_id: bot.id.clone(), name: bot.name.clone(), face: bot.face, quiet: false };
        let item = live.new_item(new_id(), kind);
        if let Some(turn) = live.members.as_mut().and_then(|speaking| speaking.turn.as_mut()) {
            turn.item = Some(item.clone());
        }
        live.last_message_seq = Some(item.seq);
        live.tally.get_or_insert_with(|| Tally::new(TurnStarter::Server, None, now()));
        live.save(&self.store, item)?;
        self.set_going(group_id, true, Some(bot.id.clone()));
        let told = crate::thread_links::told_in_group(answer.text.clone());
        self.start_turn(live, groups::turn_prompt(&bot.name, &answer.from, &answer.text, told))
    }

    /// Ends the round of the members' turns, as a turn that had no agent ends.
    pub(super) fn stop_answering(&self, live: &mut Live) {
        let Some(group_id) = live.stored.group_id.clone() else { return };
        live.members = None;
        self.set_going(&group_id, false, None);
    }

    /// Once a member's turn has ended, the next member answers: one the member handed over to by
    /// @mentioning it first, then the rest. Once none is left, the message that waited is answered.
    pub(super) fn go_on_in_group(self: &Arc<Self>, live: &mut Live) {
        let Some(group_id) = live.stored.group_id.clone() else { return };
        if live.busy() || live.stored.thread.running {
            return;
        }
        if let Err(error) = self.close_member_turn(live, &group_id) {
            tracing::error!(group_id, "couldn't end a member's turn: {error:#}");
        }
        match self.next_member(live) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => tracing::error!(group_id, "couldn't start a member's turn: {error:#}"),
        }
        live.members = None;
        self.set_going(&group_id, false, None);
        self.announce(&live.stored.thread);
        let Some(index) = live.queued.iter().position(|queued| !queued.held) else { return };
        let message = live.queued.remove(index);
        let answered = live.save_queued(&self.store).map_err(anyhow::Error::from);
        let answered = answered.and_then(|_| self.answer_in_group(live, &group_id, message));
        if let Err(error) = answered {
            tracing::error!(group_id, "couldn't answer the message that waited: {error:#}");
        }
    }

    /// Ends the turn of the member that ran: one with nothing to add leaves nothing of it, one that
    /// @mentions other members hands over to them, and one the user stopped ends the round.
    fn close_member_turn(&self, live: &mut Live, group_id: &str) -> anyhow::Result<()> {
        let Some(speaking) = live.members.as_mut() else { return Ok(()) };
        let Some(turn) = speaking.turn.take() else { return Ok(()) };
        if turn.outcome == Some(TurnOutcome::Stopped) {
            speaking.next.clear();
        }
        let Some(mut item) = turn.item else { return Ok(()) };
        if turn.nothing_new {
            if let ItemKind::MemberTurn { quiet, .. } = &mut item.kind {
                *quiet = true;
            }
            item.rev = live.next_rev();
            live.stored.thread.turn_ended_at = turn.turn_ended_at;
            live.stored.thread.position = turn.position;
            live.save(&self.store, item)?;
            return self.store.save_thread(&live.stored).map_err(Into::into);
        }
        if turn.outcome == Some(TurnOutcome::Stopped) {
            return Ok(());
        }
        let reply = said_since(&self.store.items_since(&live.stored.thread.id, item.seq)?);
        let others: Vec<(String, String)> =
            self.named_members(group_id).into_iter().filter(|(bot_id, _)| *bot_id != turn.bot_id).collect();
        let Some(speaking) = live.members.as_mut() else { return Ok(()) };
        let mut handed: Vec<Answer> = Vec::new();
        for bot_id in mentioned(&reply, &others) {
            if speaking.hand_overs >= groups::MAX_HAND_OVERS {
                break;
            }
            speaking.hand_overs += 1;
            speaking.next.retain(|waiting| waiting.bot_id != bot_id);
            // A member's reply starts no skill, whatever it names.
            let skills = Vec::new();
            handed.push(Answer { bot_id: bot_id.to_string(), from: turn.name.clone(), text: reply.clone(), skills });
        }
        speaking.next.splice(0..0, handed);
        let bot_id = turn.bot_id;
        let Some((notice, text)) = self.repair_of(live)? else { return Ok(()) };
        let told = Queued { notice: Some(notice), ..super::plain_message(text.clone(), Actor::Unknown) };
        live.append_queued(&self.store, told)?;
        let Some(speaking) = live.members.as_mut() else { return Ok(()) };
        speaking.next.insert(0, Answer { bot_id, from: "Motile".to_string(), text, skills: Vec::new() });
        Ok(())
    }
}

impl Live {
    /// The member of the group chat whose turn runs.
    pub(super) fn speaking(&self) -> Option<&str> {
        Some(&self.members.as_ref()?.turn.as_ref()?.bot_id)
    }

    /// Who the items of the turn that runs are by: the member of the group chat whose turn it is.
    pub(super) fn actor(&self) -> Actor {
        match self.members.as_ref().and_then(|speaking| speaking.turn.as_ref()) {
            Some(turn) => Actor::Bot { bot_id: turn.bot_id.clone(), name: turn.name.clone(), face: None },
            None => Actor::Unknown,
        }
    }

    /// Notes how the member's turn ended.
    pub(super) fn end_member_turn(&mut self, outcome: TurnOutcome) {
        if let Some(turn) = self.members.as_mut().and_then(|speaking| speaking.turn.as_mut()) {
            turn.outcome = Some(outcome);
        }
    }

    /// The member whose turn runs had nothing to add. `false` when no member's turn runs.
    pub(super) fn nothing_to_add(&mut self) -> bool {
        let Some(turn) = self.members.as_mut().and_then(|speaking| speaking.turn.as_mut()) else { return false };
        turn.nothing_new = true;
        true
    }
}

/// What a member said in its turn: its replies and what it sent the user, one after another.
fn said_since(items: &[Item]) -> String {
    let said = items.iter().filter(|item| item.parent.is_none()).filter_map(|item| match &item.kind {
        ItemKind::Assistant { text } => Some(text.clone()),
        ItemKind::Tool { call } => call.sent_to_user(),
        _ => None,
    });
    said.collect::<Vec<_>>().join("\n\n")
}

/// The group chats of the store with their chats, as they were when the server stopped.
pub(super) fn load(store: &Store, chats: &[StoredThread]) -> anyhow::Result<Vec<(GroupRecord, Thread)>> {
    let records = store.load_groups()?;
    let found = records.into_iter().filter_map(|record| {
        let chat = chats.iter().find(|chat| chat.thread.id == record.chat_id)?;
        Some((record, chat.thread.clone()))
    });
    Ok(found.collect())
}

impl Hub {
    /// The group chats kept, told as they were when the server stopped.
    pub(super) fn restore_groups(&self, kept: Vec<(GroupRecord, Thread)>) {
        let states: Vec<GroupState> = kept
            .into_iter()
            .map(|(record, chat)| {
                let latest = self.store.latest_member_reply(&record.chat_id).ok().flatten();
                let latest = latest.map(|(text, at, bot_id, name)| GroupMessage {
                    text: bots::latest_text(&text),
                    at,
                    bot_id,
                    name,
                });
                let group = GroupChat { latest, ..self.group_of(&record, &chat, false, None) };
                GroupState { record, group, going: false, speaking: None }
            })
            .collect();
        let mut groups = self.lock_groups();
        for state in states {
            groups.insert(state.record.id.clone(), state);
        }
    }
}
