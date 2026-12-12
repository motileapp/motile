//! The server's bots: their records, their chats on the threads' runtime, sleeping and waking, and
//! the session a bot goes on in once its context fills.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use motile_protocol::now;
use motile_protocol::wire::{
    Actor, Bot, BotChange, BotFile, BotMessage, ItemKind, Message, NewBot, Page, Thread, ThreadChange, TurnOutcome,
    TurnStarter, bot_project_id,
};
use rmcp::model::{CallToolRequestParams, CallToolResponse};

use super::routines::Pending;
use super::{Hub, Live, Slot, checked, new_id};
use crate::activity::Tally;
use crate::agents::environment::Environment;
use crate::bots::{self, BotBrief, BotRecord};
use crate::computer_use::DriverAccess;
use crate::computer_use::bots::{BotScreens, Refused};
use crate::mcp::ReadThread;
use crate::routines::{self as routine, RoutineRecord};
use crate::store::{Store, StoredThread, TitleSource};

/// A bot as the server keeps it, and as the clients were last told.
pub(super) struct BotState {
    pub(super) record: BotRecord,
    pub(super) bot: Bot,
    pub(super) routines: Vec<RoutineRecord>,
    /// The routine whose run is the turn that runs.
    pub(super) running: Option<String>,
    /// The runs that wait for the turn that runs to end, the first first.
    pub(super) pending: Vec<Pending>,
    /// The latest changed first.
    pub(super) pages: Vec<Page>,
}

impl BotState {
    /// The bot as the clients are to be told it, its chat being `chat`.
    fn of(&self, chat: &Thread, latest: Option<BotMessage>) -> Bot {
        Bot { pages: self.pages.clone(), ..bot_of(&self.record, &self.routines, self.running.as_ref(), chat, latest) }
    }
}

/// The hidden turn that has the bot save its memory, whose items hang under the line that says so.
pub(super) struct Quiet {
    pub(super) item_id: String,
    /// What the chat showed before it, which the turn leaves as it was.
    turn_ended_at: Option<f64>,
    position: f64,
    done: bool,
}

impl Quiet {
    /// The item the turn's own items hang under while it runs.
    pub(super) fn parent(&self) -> Option<String> {
        (!self.done).then(|| self.item_id.clone())
    }
}

impl Hub {
    pub(super) fn lock_bots(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, BotState>> {
        self.bots.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every bot, as the clients were last told.
    pub fn bots(&self) -> Vec<Bot> {
        let mut bots: Vec<Bot> = self.lock_bots().values().map(|state| state.bot.clone()).collect();
        bots.sort_by(|a, b| a.created_at.total_cmp(&b.created_at));
        bots
    }

    pub(super) fn bot_home(&self, bot_id: &str) -> PathBuf {
        bots::home(&self.bots_folder, bot_id)
    }

    /// The bot whose agent works in the chat: the chat's own, or the member of the group chat whose
    /// turn runs.
    pub(super) fn bot_of_chat(&self, chat_id: &str) -> Option<String> {
        self.acting_bot(chat_id)
    }

    /// Refuses what only a thread does for a bot's chat or a group chat's.
    pub(super) fn refuse_bot_chat(&self, thread_id: &str) -> anyhow::Result<()> {
        let Some(slot) = self.slot(thread_id) else { return Ok(()) };
        if slot.bot.is_some() {
            bail!("That is a bot's chat, not a thread.");
        }
        if slot.group.is_some() {
            bail!("That is a group chat, not a thread.");
        }
        Ok(())
    }

    /// What the agent of the chat is told of who it is: the chat's bot, or the member of the group
    /// chat whose turn runs.
    pub(super) fn brief_of(&self, live: &Live) -> Option<BotBrief> {
        match live.stored.bot_id.as_deref() {
            Some(bot_id) => self.bot_brief(bot_id),
            None => self.member_brief(live),
        }
    }

    /// What the bot's agent is told of who it is.
    pub(super) fn bot_brief(&self, bot_id: &str) -> Option<BotBrief> {
        let name = self.lock_bots().get(bot_id)?.record.name.clone();
        let server = self.links().map(|links| links.access.name()).unwrap_or_else(Environment::hostname);
        Some(BotBrief { name, server, home: self.bot_home(bot_id).to_string_lossy().into_owned(), group: None })
    }

    pub async fn create_bot(self: &Arc<Self>, new: NewBot) -> anyhow::Result<Bot> {
        let name = new.name.trim().to_string();
        if name.is_empty() {
            bail!("A bot needs a name.");
        }
        let id = match new.id {
            Some(id) if uuid::Uuid::parse_str(&id).is_err() => bail!("{id} isn't a bot's id."),
            Some(id) => id,
            None => new_id(),
        };
        if let Some(state) = self.lock_bots().get(&id) {
            return Ok(state.bot.clone());
        }
        let account = match &new.agent_account {
            Some(id) => {
                self.agent_accounts().into_iter().find(|account| &account.id == id && account.agent == new.agent)
            }
            None => Some(self.default_account(new.agent)),
        };
        let account = account.context("That account is no longer on your server.")?;
        let home = self.bot_home(&id);
        bots::make_home(&home, &name)?;
        let created_at = now();
        let record = BotRecord {
            id: id.clone(),
            chat_id: new_id(),
            name: name.clone(),
            description: String::new(),
            face: new.face,
            time_zone: new.time_zone,
            asleep_at: None,
            woke_at: None,
            muted: false,
            created_at,
            updated_at: created_at,
        };
        let chat = Thread {
            id: record.chat_id.clone(),
            title: name.clone(),
            project_id: bot_project_id(&id),
            cwd: home.to_string_lossy().into_owned(),
            agent: new.agent,
            agent_account: account.id,
            model: checked("model", new.model)?,
            effort: checked("effort", new.effort)?,
            access: new.access,
            created_at,
            updated_at: created_at,
            archived_at: None,
            snoozed_until: None,
            woke_at: None,
            position: created_at,
            working_position: created_at,
            running: false,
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
            bot_id: Some(id.clone()),
            group_id: None,
        };
        let tidy = routine::tidy_memory(&id, &record.time_zone, self.clock.now());
        self.store.save_thread(&stored)?;
        self.store.save_bot(&record)?;
        self.store.save_routine(&tidy)?;
        let live = Live::new(stored, self.media.clone(), self.readable.clone());
        let routines = vec![tidy];
        let bot =
            Bot { own_screen: self.bot_screens.own(), ..bot_of(&record, &routines, None, &live.stored.thread, None) };
        let state = BotState { record, bot, routines, running: None, pending: Vec::new(), pages: Vec::new() };
        let slot = Slot::new(live);
        let mut live = slot.live.clone().lock_owned().await;
        self.lock_threads().insert(state.record.chat_id.clone(), slot);
        self.lock_bots().insert(id.clone(), state);
        self.start_turn(&mut live, bots::greeting_prompt(&name))?;
        let bot = self.lock_bots().get(&id).map(|state| state.bot.clone());
        bot.context("The bot was deleted as it was made.")
    }

    pub async fn update_bot(self: &Arc<Self>, bot_id: &str, change: BotChange) -> anyhow::Result<()> {
        let chat_id = self.change_record(bot_id, |record| {
            if let Some(name) = &change.name {
                let name = name.trim();
                if name.is_empty() {
                    bail!("A bot needs a name.");
                }
                record.name = name.to_string();
            }
            if let Some(description) = &change.description {
                record.description = one_line(description);
            }
            if let Some(face) = change.face {
                record.face = face;
            }
            if let Some(muted) = change.muted {
                record.muted = muted;
            }
            if change.position.is_some() {
                record.woke_at = None;
            }
            Ok(())
        })?;
        let chat_change = ThreadChange {
            model: change.model,
            effort: change.effort,
            access: change.access,
            agent_account: change.agent_account,
            position: change.position,
            working_position: change.working_position,
            ..ThreadChange::default()
        };
        if chat_change != ThreadChange::default() {
            self.update_one(&chat_id, chat_change, Actor::Unknown).await?;
        }
        self.announce_chat(&chat_id).await;
        Ok(())
    }

    /// Sets the description the bot's own agent gives itself.
    pub async fn describe_bot(&self, chat_id: &str, description: &str) -> anyhow::Result<()> {
        let bot_id = self.bot_of_chat(chat_id).context("Only a bot has a description.")?;
        if description.trim().is_empty() {
            bail!("The description is empty.");
        }
        self.change_record(&bot_id, |record| {
            record.description = one_line(description);
            Ok(())
        })?;
        self.announce_chat(chat_id).await;
        Ok(())
    }

    pub async fn sleep_bot(&self, bot_id: &str) -> anyhow::Result<()> {
        let chat_id = self.change_record(bot_id, |record| {
            record.asleep_at = record.asleep_at.or_else(|| Some(now()));
            Ok(())
        })?;
        self.announce_chat(&chat_id).await;
        Ok(())
    }

    /// Wakes the bot to the top of the list, as a thread brought back is.
    pub async fn wake_bot(&self, bot_id: &str) -> anyhow::Result<()> {
        let chat_id = self.change_record(bot_id, |record| {
            record.asleep_at = None;
            record.woke_at = Some(now());
            Ok(())
        })?;
        self.announce_chat(&chat_id).await;
        Ok(())
    }

    pub async fn delete_bot(&self, bot_id: &str) -> anyhow::Result<()> {
        let chat_id = self.lock_bots().get(bot_id).map(|state| state.record.chat_id.clone());
        let Some(chat_id) = chat_id else { return Ok(()) };
        self.delete_one(&chat_id).await?;
        self.store.delete_bot(bot_id)?;
        self.store.delete_routines_of(bot_id)?;
        self.store.delete_pages_of(bot_id)?;
        self.lock_bots().remove(bot_id);
        self.bot_screens.forget(bot_id).await;
        self.leave_groups(bot_id).await;
        let home = self.bot_home(bot_id);
        if let Err(error) = std::fs::remove_dir_all(&home)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(bot_id, "couldn't remove a bot's folder: {error:#}");
        }
        self.send_list(Message::BotDeleted { bot_id: bot_id.to_string() });
        Ok(())
    }

    pub fn read_bot_file(&self, bot_id: &str, file: BotFile) -> anyhow::Result<String> {
        self.known_bot(bot_id)?;
        bots::read_file(&self.bot_home(bot_id), file)
    }

    pub fn write_bot_file(&self, bot_id: &str, file: BotFile, text: &str) -> anyhow::Result<()> {
        self.known_bot(bot_id)?;
        bots::write_file(&self.bot_home(bot_id), file, text)
    }

    fn known_bot(&self, bot_id: &str) -> anyhow::Result<()> {
        if !self.lock_bots().contains_key(bot_id) {
            bail!("That bot is no longer on your server.");
        }
        Ok(())
    }

    /// Changes the bot's record and keeps it, and answers with its chat's id.
    fn change_record(
        &self,
        bot_id: &str,
        change: impl FnOnce(&mut BotRecord) -> anyhow::Result<()>,
    ) -> anyhow::Result<String> {
        let mut bots = self.lock_bots();
        let state = bots.get_mut(bot_id).context("That bot is no longer on your server.")?;
        let mut record = state.record.clone();
        change(&mut record)?;
        record.updated_at = now();
        self.store.save_bot(&record)?;
        state.record = record;
        Ok(state.record.chat_id.clone())
    }

    async fn announce_chat(&self, chat_id: &str) {
        let Some(live) = self.live(chat_id).await else { return };
        self.announce(&live.stored.thread);
    }

    /// Tells the clients how the bot is now, its chat being `chat`. A bot asleep wakes by itself once
    /// a turn ends with something for the user, or once it needs the user.
    pub(super) fn announce_bot(&self, bot_id: &str, chat: &Thread) {
        let latest = match chat.running {
            true => None,
            false => self.store.latest_reply(&chat.id).ok().flatten(),
        };
        self.bot_screens.set_busy(bot_id, chat.running);
        let mut bots = self.lock_bots();
        let Some(state) = bots.get_mut(bot_id) else { return };
        let before = &state.bot;
        let ended = chat.turn_ended_at.is_some_and(|at| before.turn_ended_at.is_none_or(|was| at > was));
        let needs = chat.needs_approval && !before.needs_approval;
        if state.record.asleep_at.is_some() && (ended || needs) {
            state.record.asleep_at = None;
            state.record.woke_at = Some(now());
            if let Err(error) = self.store.save_bot(&state.record) {
                tracing::error!(bot_id, "couldn't keep a bot awake: {error:#}");
            }
        }
        let latest = latest.map(|(text, at)| BotMessage { text: bots::latest_text(&text), at });
        let latest = latest.or_else(|| state.bot.latest.clone().filter(|_| chat.running));
        let (own_screen, holds_screen) = (self.bot_screens.own(), self.bot_screens.holder().as_deref() == Some(bot_id));
        state.bot = Bot { own_screen, holds_screen, ..state.of(chat, latest) };
        let bot = state.bot.clone();
        drop(bots);
        self.send_list(Message::BotUpsert { bot });
    }

    /// What the bot's agent is given of the computer use driver, which it reaches `through` the server.
    /// Its screen of its own starts with it, for the apps its shell starts.
    pub(super) fn bot_driver_access(&self, bot_id: &str, driver: DriverAccess, through: String) -> DriverAccess {
        if self.bot_screens.own() {
            let (screens, bot_id) = (self.bot_screens.clone(), bot_id.to_string());
            tokio::spawn(async move { screens.prepare(&bot_id).await });
        }
        self.bot_screens.access(bot_id, driver, through)
    }

    /// The driver's tools a bot's agent gets.
    pub async fn bot_driver_tools(&self) -> anyhow::Result<Vec<rmcp::model::Tool>> {
        self.bot_screens.tools().await
    }

    /// Passes a call of a bot's agent on to the driver of its screen: its own, or the server's once
    /// the bot holds it.
    pub async fn call_bot_driver(
        &self,
        chat_id: &str,
        call: CallToolRequestParams,
    ) -> anyhow::Result<CallToolResponse> {
        let bot_id = self.bot_of_chat(chat_id).context("Only a bot's agent reaches the driver here.")?;
        match self.bot_screens.call(&bot_id, call).await {
            Ok(answered) => Ok(answered),
            Err(Refused::Failed(error)) => Err(error),
            Err(Refused::Held { by }) => {
                let name = self.lock_bots().get(&by).map(|state| state.record.name.clone());
                let name = name.unwrap_or_else(|| "Another bot".to_string());
                bail!(
                    "{name} is using the server's screen, which it lends to one bot at a time, and kept it all the \
                     while you waited. Go on without the screen for now, or try again later."
                )
            }
        }
    }

    /// Shows a client the bot's screen of its own where bots have one, and the server's otherwise.
    pub async fn watch_screen(
        &self,
        bot_id: Option<String>,
        width: u32,
        height: u32,
        send: iroh::endpoint::SendStream,
        recv: iroh::endpoint::RecvStream,
    ) -> anyhow::Result<()> {
        let Some(bot_id) = bot_id.filter(|_| self.bot_screens.own()) else {
            return self.screen.serve(width, height, send, recv).await;
        };
        let watching = match self.known_bot(&bot_id) {
            Ok(()) => self.bot_screens.watch(&bot_id).await,
            Err(error) => Err(error),
        };
        self.screen.serve_bot(&bot_id, watching, width, height, send, recv).await
    }

    /// Stops the bots' screens nothing uses, and tells the clients which bot holds the server's.
    pub(super) fn keep_bot_screens(self: &Arc<Self>) {
        self.bot_screens.keep_tidy();
        let mut changes = self.bot_screens.holder_changes();
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let holder = changes.borrow_and_update().clone();
                let Some(hub) = hub.upgrade() else { return };
                hub.mark_screen_holder(holder.as_deref());
            }
        });
    }

    fn mark_screen_holder(&self, holder: Option<&str>) {
        let mut changed = Vec::new();
        for (bot_id, state) in self.lock_bots().iter_mut() {
            let holds = holder == Some(bot_id.as_str());
            if state.bot.holds_screen != holds {
                state.bot.holds_screen = holds;
                changed.push(state.bot.clone());
            }
        }
        changed.sort_by_key(|bot| bot.holds_screen);
        for bot in changed {
            self.send_list(Message::BotUpsert { bot });
        }
    }

    /// Each bot has a screen of its own, or they share the server's. For the tests.
    pub fn bot_screens(&self) -> &BotScreens {
        &self.bot_screens
    }

    /// Reads the bot's own chat for its agent.
    pub async fn read_own_chat(&self, chat_id: String, mut request: ReadThread) -> anyhow::Result<serde_json::Value> {
        request.thread_id = chat_id;
        let _turn = self.thread_reads.acquire().await?;
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || crate::mcp::read_thread(&store, &request)).await?
    }

    /// Once a turn of a bot's chat leaves its context nearly full, has the bot save what matters to
    /// its memory in a hidden turn, after which it goes on in a new session.
    pub(super) fn save_memory_if_full(self: &Arc<Self>, live: &mut Live) {
        if live.stored.bot_id.is_none() || live.quiet.is_some() || live.busy() {
            return;
        }
        let Ok(Some(context)) = self.context_used(&live.stored.thread) else { return };
        let Some(window) = context.window.filter(|window| *window > 0) else { return };
        if (context.tokens as f64) < window as f64 * bots::ROTATE_AT {
            return;
        }
        let thread = &live.stored.thread;
        live.quiet = Some(Quiet {
            item_id: new_id(),
            turn_ended_at: thread.turn_ended_at,
            position: thread.position,
            done: false,
        });
        live.tally = Some(Tally::new(TurnStarter::Server, None, now()));
        if let Err(error) = self.start_turn(live, bots::SAVE_MEMORY_PROMPT.to_string()) {
            live.quiet = None;
            tracing::error!(thread_id = live.stored.thread.id, "couldn't have a bot save its memory: {error:#}");
        }
    }
}

impl Live {
    /// Ends the hidden turn that saved the bot's memory: the chat shows that it did, and the next
    /// turn starts a new session, told what was said.
    pub(super) fn end_quiet_turn(&mut self, store: &Store, outcome: TurnOutcome) -> anyhow::Result<()> {
        let Some(quiet) = self.quiet.as_mut().filter(|quiet| !quiet.done) else { return Ok(()) };
        quiet.done = true;
        if outcome != TurnOutcome::Done {
            return Ok(());
        }
        let item_id = quiet.item_id.clone();
        let item = self.new_item(item_id, ItemKind::MemorySaved);
        store.save_item(&self.stored.thread.id, &item)?;
        self.publish(Message::Items { items: vec![item] });
        store.forget_sessions(&self.stored.thread.id)?;
        self.stored.session_id = None;
        if let Some(run) = &mut self.run {
            run.stale = true;
        }
        Ok(())
    }

    /// Once the hidden turn has ended, the chat shows what it did before it.
    pub(super) fn settle_quiet(&mut self) {
        let Some(quiet) = self.quiet.take_if(|quiet| quiet.done) else { return };
        self.stored.thread.turn_ended_at = quiet.turn_ended_at;
        self.stored.thread.position = quiet.position;
    }
}

/// The bot as the clients are told it, its chat being `chat`.
fn bot_of(
    record: &BotRecord,
    routines: &[RoutineRecord],
    running: Option<&String>,
    chat: &Thread,
    latest: Option<BotMessage>,
) -> Bot {
    Bot {
        id: record.id.clone(),
        chat_id: record.chat_id.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        face: record.face,
        time_zone: record.time_zone.clone(),
        home: chat.cwd.clone(),
        agent: chat.agent,
        agent_account: chat.agent_account.clone(),
        model: chat.model.clone(),
        effort: chat.effort.clone(),
        access: chat.access,
        created_at: record.created_at,
        updated_at: record.updated_at.max(chat.updated_at),
        asleep_at: record.asleep_at,
        muted: record.muted,
        position: record.woke_at.map_or(chat.position, |woke_at| chat.position.max(woke_at)),
        working_position: chat.working_position,
        running: chat.running || chat.monitoring,
        needs_approval: chat.needs_approval,
        asking: chat.asking,
        turn_ended_at: chat.turn_ended_at,
        interruption: chat.interruption,
        dialogs: chat.dialogs.clone(),
        latest,
        rev: chat.rev,
        routines: routines.iter().map(|record| record.routine.clone()).collect(),
        running_routine: running.cloned(),
        pages: Vec::new(),
        own_screen: false,
        holds_screen: false,
    }
}

/// The bots of the store with their chats, as they were when the server stopped.
/// `own_screen` when each bot has a screen of its own.
pub(super) fn load(store: &Store, chats: &[StoredThread], own_screen: bool) -> anyhow::Result<Vec<BotState>> {
    let records = store.load_bots()?;
    let mut routines = store.load_routines()?;
    let pages = store.load_pages()?;
    let states = records.into_iter().filter_map(|record| {
        let chat = chats.iter().find(|chat| chat.thread.id == record.chat_id)?;
        let latest = store.latest_reply(&record.chat_id).ok().flatten();
        let latest = latest.map(|(text, at)| BotMessage { text: bots::latest_text(&text), at });
        let (own, others) = std::mem::take(&mut routines).into_iter().partition(|kept| kept.bot_id == record.id);
        routines = others;
        let own: Vec<RoutineRecord> = own;
        let pending =
            own.iter().filter(|kept| kept.due_at.is_some()).map(|kept| Pending::of(&kept.routine.id)).collect();
        let kept = pages.iter().filter(|kept| kept.bot_id == record.id).map(|kept| kept.page.clone()).collect();
        let pages = crate::pages::sorted(kept);
        let bot = Bot { pages: pages.clone(), own_screen, ..bot_of(&record, &own, None, &chat.thread, latest) };
        Some(BotState { record, bot, routines: own, running: None, pending, pages })
    });
    Ok(states.collect())
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
