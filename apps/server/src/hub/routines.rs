//! Running the bots' routines: each falls due by the clock, waits for the turn that runs, and runs
//! as a turn of its own, which stays quiet when the bot finds nothing new.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::now;
use motile_protocol::wire::{
    Bot, Item, ItemKind, Message, MissedRuns, NewRoutine, Routine, RoutineChange, RoutineRun, RunOutcome, Trigger,
    TurnOutcome, TurnStarter, WatchCheck,
};

use super::{Hub, Live, bots::BotState, new_id};
use crate::activity::Tally;
use crate::routines::{self, RoutineRecord};
use crate::store::Store;

/// How often the routines are looked at when the clock isn't set.
const LOOK_EVERY: Duration = Duration::from_secs(30);

/// A run waiting for the turn that runs to end, with what its check returned when it is a watch's.
pub(super) struct Pending {
    routine_id: String,
    returned: Option<String>,
    /// The user asked for it, so it runs even while the routine is off.
    asked: bool,
}

impl Pending {
    pub(super) fn of(routine_id: &str) -> Self {
        Self { routine_id: routine_id.to_string(), returned: None, asked: false }
    }
}

/// The run of a routine that the chat's turn is.
pub(super) struct RoutineTurn {
    routine_id: String,
    item: Item,
    /// When it started, by the clock.
    at: f64,
    started: f64,
    /// What the chat showed before it, which a quiet run leaves as it was.
    turn_ended_at: Option<f64>,
    position: f64,
    nothing_new: bool,
    /// Since when, by the clock, it waits for the user's approval.
    waiting_since: Option<f64>,
    outcome: Option<RunOutcome>,
}

impl RoutineTurn {
    pub(super) fn routine_id(&self) -> &str {
        &self.routine_id
    }

    /// It runs still: the routine's run hasn't ended.
    pub(super) fn runs(&self) -> bool {
        self.outcome.is_none()
    }
}

impl Hub {
    pub fn clock(&self) -> &routines::Clock {
        &self.clock
    }

    /// Looks at the routines every so often, and whenever the clock is set.
    pub fn keep_routines_running(self: &Arc<Self>) {
        let hub = self.clone();
        tokio::spawn(async move {
            if let Some(links) = hub.links() {
                links.access.settled().await;
            }
            loop {
                hub.run_due_routines().await;
                let _ = tokio::time::timeout(LOOK_EVERY, hub.clock.changed()).await;
            }
        });
    }

    fn any_due(&self, now: f64) -> bool {
        let bots = self.lock_bots();
        let mut routines = bots.values().flat_map(|state| state.routines.iter());
        routines.any(|record| record.routine.enabled && record.routine.next_run_at.is_some_and(|at| at <= now))
    }

    /// Whether the account unlinked this server, whose bots another server may run now.
    pub(super) fn unlinked(&self) -> bool {
        self.links().is_some_and(|links| links.access.is_unlinked())
    }

    async fn run_due_routines(self: &Arc<Self>) {
        let now = self.clock.now();
        // The account may have unlinked this server since it last asked, and its bots run elsewhere.
        if let Some(links) = self.links().filter(|_| !self.unlinked() && self.any_due(now)) {
            links.access.checked().await;
        }
        if self.unlinked() {
            return;
        }
        let mut checks = Vec::new();
        let mut waiting = Vec::new();
        let mut retimed = Vec::new();
        {
            let mut bots = self.lock_bots();
            for (bot_id, state) in bots.iter_mut() {
                let mut fell_due = false;
                for record in state.routines.iter_mut().filter(|record| record.routine.enabled) {
                    let Some(due) = self.fall_due(record, now) else { continue };
                    match &record.routine.trigger {
                        Trigger::Watch { check, .. } => {
                            checks.push((bot_id.clone(), record.routine.id.clone(), check.clone()));
                        }
                        _ if due.missed && record.routine.missed == MissedRuns::Skip => fell_due = true,
                        _ if state.pending.iter().any(|pending| pending.routine_id == record.routine.id) => {
                            fell_due = true
                        }
                        _ => {
                            fell_due = true;
                            record.due_at = Some(now);
                            state.pending.push(Pending::of(&record.routine.id));
                        }
                    }
                    self.keep_routine(record);
                }
                if fell_due {
                    retimed.push(bot_for_clients(state));
                }
                if !state.pending.is_empty() || state.running.is_some() {
                    waiting.push(state.record.chat_id.clone());
                }
            }
        }
        for bot in retimed {
            self.send_list(Message::BotUpsert { bot });
        }
        for (bot_id, routine_id, check) in checks {
            tokio::spawn(self.clone().watch(bot_id, routine_id, check));
        }
        for chat_id in waiting {
            let Some(mut live) = self.live(&chat_id).await else { continue };
            self.skip_if_waited_too_long(&mut live, now);
            self.start_due_routine(&mut live);
        }
    }

    /// Moves the routine on to its next run once its time has come, and says whether the run it
    /// was due for was missed.
    fn fall_due(&self, record: &mut RoutineRecord, now: f64) -> Option<Due> {
        let routine = &mut record.routine;
        let Some(at) = routine.next_run_at else {
            routine.next_run_at = routines::next_run(&routine.trigger, &routine.time_zone, now);
            self.keep_routine(record);
            return None;
        };
        if at > now {
            return None;
        }
        routine.next_run_at = routines::run_after(&routine.trigger, &routine.time_zone, at, now);
        Some(Due { missed: now - at > routines::MISSED_AFTER })
    }

    fn keep_routine(&self, record: &RoutineRecord) {
        if let Err(error) = self.store.save_routine(record) {
            tracing::error!(routine_id = record.routine.id, "couldn't keep a routine: {error:#}");
        }
    }

    async fn check(&self, bot_id: &str, check: &WatchCheck) -> routines::Check {
        let returned = routines::run_check(check, &self.bot_home(bot_id), &self.environment).await;
        routines::Check { at: self.clock.now(), returned }
    }

    /// Runs a watch's check as it is made or changed, for its changes to count from what it returns
    /// now. A check that can't run is refused.
    async fn first_check(&self, bot_id: &str, check: &WatchCheck) -> anyhow::Result<routines::Check> {
        let check = self.check(bot_id, check).await;
        if let Err(error) = &check.returned {
            bail!("The check didn't run, so nothing was changed: {error:#}");
        }
        Ok(check)
    }

    /// Runs the watch's check, and the bot once what it returns changed.
    async fn watch(self: Arc<Self>, bot_id: String, routine_id: String, check: WatchCheck) {
        let ran = self.check(&bot_id, &check).await;
        if let Err(error) = &ran.returned {
            tracing::info!(routine_id, "a watch's check didn't run: {error:#}");
        }
        let noted = self.change_routines(&bot_id, |hub, state| {
            let record = state.routines.iter_mut().find(|record| record.routine.id == routine_id);
            let record = record.context("That routine is no longer there.")?;
            let current = record.routine.enabled.then(|| routines::watched(&record.routine.trigger)).flatten();
            if current != Some(&check) {
                bail!("The routine changed while its check ran.");
            }
            let changed = ran.note(record);
            if changed {
                record.due_at = Some(hub.clock.now());
                let returned = ran.returned.as_ref().ok().cloned();
                state.pending.retain(|pending| pending.routine_id != routine_id);
                state.pending.push(Pending { routine_id: routine_id.clone(), returned, asked: false });
            }
            hub.keep_routine(record);
            Ok(changed.then(|| state.record.chat_id.clone()))
        });
        let Ok(Some(chat_id)) = noted else { return };
        let Some(mut live) = self.live(&chat_id).await else { return };
        self.start_due_routine(&mut live);
    }

    /// Starts the run that waits first, unless the chat is at work or waits for the user.
    pub(super) fn start_due_routine(self: &Arc<Self>, live: &mut Live) {
        let Some(bot_id) = live.stored.bot_id.clone() else { return };
        let occupied = live.busy() || live.routine.is_some() || live.quiet.is_some() || live.stored.thread.running;
        if occupied || live.queued.iter().any(|queued| !queued.held) || self.unlinked() {
            return;
        }
        let taken = {
            let mut bots = self.lock_bots();
            let Some(state) = bots.get_mut(&bot_id) else { return };
            self.take_pending(state)
        };
        let Some((routine, returned)) = taken else { return };
        live.settle_cut_askers(&self.store, "");
        if let Err(error) = self.note_handoff(live) {
            tracing::error!(routine_id = routine.id, "couldn't note a handoff: {error:#}");
        }
        let item = live.new_item(
            new_id(),
            ItemKind::RoutineRun {
                routine_id: routine.id.clone(),
                name: routine.name.clone(),
                outcome: None,
                ended_at: None,
            },
        );
        let thread = &live.stored.thread;
        live.routine = Some(RoutineTurn {
            routine_id: routine.id.clone(),
            item: item.clone(),
            at: self.clock.now(),
            started: now(),
            turn_ended_at: thread.turn_ended_at,
            position: thread.position,
            nothing_new: false,
            waiting_since: None,
            outcome: None,
        });
        live.tally = Some(Tally::new(TurnStarter::Server, None, now()));
        let started = live
            .save(&self.store, item)
            .and_then(|_| self.start_turn(live, routines::run_prompt(&routine, returned.as_deref()).into()));
        if let Err(error) = started {
            tracing::error!(routine_id = routine.id, "couldn't run a routine: {error:#}");
            if let Err(error) = live.close_routine_run(&self.store, RunOutcome::Failed) {
                tracing::error!(routine_id = routine.id, "couldn't note a routine's run: {error:#}");
            }
            self.settle_routine_run(live);
            self.announce(&live.stored.thread);
        }
    }

    /// The first run that waits, of a routine that is still on, and notes that it runs.
    fn take_pending(&self, state: &mut BotState) -> Option<(Routine, Option<String>)> {
        while !state.pending.is_empty() {
            let pending = state.pending.remove(0);
            let found = state.routines.iter_mut().find(|record| record.routine.id == pending.routine_id);
            let Some(record) = found.filter(|record| record.routine.enabled || pending.asked) else { continue };
            record.due_at = None;
            self.keep_routine(record);
            state.running = Some(record.routine.id.clone());
            return Some((record.routine.clone(), pending.returned));
        }
        None
    }

    /// Notes when, by the clock, the run of the routine started waiting for the user's approval.
    pub(super) fn note_routine_waiting(&self, live: &mut Live) {
        let waits = live.stored.thread.needs_approval;
        let Some(run) = live.routine.as_mut().filter(|run| run.outcome.is_none()) else { return };
        run.waiting_since = waits.then(|| run.waiting_since.unwrap_or_else(|| self.clock.now()));
    }

    /// A run that waited for the user's approval for over an hour is skipped; the approval stays.
    fn skip_if_waited_too_long(&self, live: &mut Live, now: f64) {
        self.note_routine_waiting(live);
        let Some(run) = live.routine.as_mut().filter(|run| run.outcome.is_none()) else { return };
        let Some(since) = run.waiting_since else { return };
        if now - since <= routines::APPROVAL_WAITS {
            return;
        }
        if let Err(error) = live.close_routine_run(&self.store, RunOutcome::Skipped) {
            tracing::error!(thread_id = live.stored.thread.id, "couldn't skip a routine's run: {error:#}");
        }
        self.settle_routine_run(live);
        self.announce(&live.stored.thread);
    }

    /// What a bot's turn that ended leaves: the memory it saved, the run of its routine.
    pub(super) fn settle_bot_turn(&self, live: &mut Live) {
        live.settle_quiet();
        if live.routine.as_ref().is_some_and(|run| run.outcome.is_none())
            && let Err(error) = live.close_routine_run(&self.store, RunOutcome::Skipped)
        {
            tracing::error!(thread_id = live.stored.thread.id, "couldn't note a routine's run: {error:#}");
        }
        self.settle_routine_run(live);
    }

    /// Once the run has ended: a quiet one leaves the chat as it was, and the routine notes how it
    /// went. The third failure in a row pauses it, which the bot says.
    fn settle_routine_run(&self, live: &mut Live) {
        let Some(run) = live.routine.take_if(|run| run.outcome.is_some()) else { return };
        let Some(outcome) = run.outcome else { return };
        if outcome == RunOutcome::NothingNew {
            live.stored.thread.turn_ended_at = run.turn_ended_at;
            live.stored.thread.position = run.position;
        }
        let Some(bot_id) = live.stored.bot_id.clone() else { return };
        let last = RoutineRun { at: run.at, took: (now() - run.started).max(0.0), outcome };
        let paused = self.note_run(&bot_id, &run.routine_id, last);
        let Some(name) = paused else { return };
        let text = routines::paused_message(&name);
        if let Err(error) = live.append(&self.store, ItemKind::Assistant { text }) {
            tracing::error!(thread_id = live.stored.thread.id, "couldn't say a routine paused: {error:#}");
        }
    }

    /// Notes the routine's last run. The name of the routine, when it paused.
    fn note_run(&self, bot_id: &str, routine_id: &str, run: RoutineRun) -> Option<String> {
        let mut bots = self.lock_bots();
        let state = bots.get_mut(bot_id)?;
        if state.running.as_deref() == Some(routine_id) {
            state.running = None;
        }
        let record = state.routines.iter_mut().find(|record| record.routine.id == routine_id)?;
        let routine = &mut record.routine;
        routine.last_run = Some(run);
        routine.failures = match run.outcome {
            RunOutcome::Failed => routine.failures + 1,
            RunOutcome::Skipped => routine.failures,
            RunOutcome::Done | RunOutcome::NothingNew => 0,
        };
        let pauses = routine.enabled && routine.failures >= routines::PAUSES_AFTER;
        if pauses {
            routine.enabled = false;
            routine.next_run_at = None;
            record.due_at = None;
        }
        self.keep_routine(record);
        pauses.then(|| record.routine.name.clone())
    }

    /// The bot's agent found nothing worth telling the user in the run of its routine.
    pub async fn nothing_new(&self, chat_id: &str) -> anyhow::Result<()> {
        let mut live = self.live_or(chat_id, "Your chat is gone.").await?;
        if live.nothing_to_add() {
            return Ok(());
        }
        let run = live.routine.as_mut().filter(|run| run.outcome.is_none());
        let run = run.context("No routine runs now: nothing_new only ends a routine's run quietly.")?;
        run.nothing_new = true;
        Ok(())
    }

    pub fn routines(&self, bot_id: &str) -> anyhow::Result<Vec<Routine>> {
        let bots = self.lock_bots();
        let state = bots.get(bot_id).context("That bot is no longer on your server.")?;
        Ok(state.routines.iter().map(|record| record.routine.clone()).collect())
    }

    /// Makes the routine. A watch's check runs at once, so that its changes count from what it
    /// returns now, which is returned too.
    pub async fn create_routine(&self, bot_id: &str, new: NewRoutine) -> anyhow::Result<(Routine, Option<String>)> {
        let mut record = {
            let bots = self.lock_bots();
            let state = bots.get(bot_id).context("That bot is no longer on your server.")?;
            if let Some(kept) = new.id.as_ref().and_then(|id| state.routines.iter().find(|kept| &kept.routine.id == id))
            {
                return Ok((kept.routine.clone(), None));
            }
            routines::new_routine(bot_id, &state.record.time_zone, new, self.clock.now())?
        };
        let check = match routines::watched(&record.routine.trigger) {
            Some(check) => Some(self.first_check(bot_id, check).await?),
            None => None,
        };
        if let Some(check) = &check {
            check.note(&mut record);
        }
        let routine = self.change_routines(bot_id, |hub, state| {
            if let Some(kept) = state.routines.iter().find(|kept| kept.routine.id == record.routine.id) {
                return Ok(kept.routine.clone());
            }
            hub.store.save_routine(&record)?;
            state.routines.push(record.clone());
            Ok(record.routine)
        })?;
        Ok((routine, check.and_then(|check| check.told())))
    }

    /// Changes the routine. A watch whose check changed runs it at once, as a new one does, and
    /// returns what it returns now.
    pub async fn update_routine(
        &self,
        bot_id: &str,
        routine_id: &str,
        change: RoutineChange,
    ) -> anyhow::Result<Option<String>> {
        let new_check = {
            let bots = self.lock_bots();
            let state = bots.get(bot_id).context("That bot is no longer on your server.")?;
            let record = state.routines.iter().find(|kept| kept.routine.id == routine_id);
            let record = record.context("That routine is no longer there.")?;
            let mut changed = record.clone();
            routines::change_routine(&mut changed, change.clone(), self.clock.now())?;
            let check = routines::watched(&changed.routine.trigger);
            check.filter(|check| routines::watched(&record.routine.trigger) != Some(*check)).cloned()
        };
        let check = match &new_check {
            Some(check) => Some(self.first_check(bot_id, check).await?),
            None => None,
        };
        self.change_routines(bot_id, |hub, state| {
            let record = state.routines.iter_mut().find(|kept| kept.routine.id == routine_id);
            let record = record.context("That routine is no longer there.")?;
            let mut changed = record.clone();
            routines::change_routine(&mut changed, change, hub.clock.now())?;
            if let Some(check) = &check {
                changed.watched = None;
                changed.due_at = None;
                check.note(&mut changed);
            }
            hub.store.save_routine(&changed)?;
            *record = changed;
            if check.is_some() {
                state.pending.retain(|pending| pending.routine_id != routine_id || pending.asked);
            }
            if !record.routine.enabled {
                state.pending.retain(|pending| pending.routine_id != routine_id);
            }
            Ok(())
        })?;
        Ok(check.and_then(|check| check.told()))
    }

    pub fn delete_routine(&self, bot_id: &str, routine_id: &str) -> anyhow::Result<()> {
        self.change_routines(bot_id, |hub, state| {
            let Some(record) = state.routines.iter().find(|kept| kept.routine.id == routine_id) else { return Ok(()) };
            if record.routine.built_in {
                bail!("\"{}\" comes with every bot: it can be switched off, not deleted.", record.routine.name);
            }
            hub.store.delete_routine(routine_id)?;
            state.routines.retain(|kept| kept.routine.id != routine_id);
            state.pending.retain(|pending| pending.routine_id != routine_id);
            Ok(())
        })
    }

    /// Runs the routine now, once the turn that runs has ended.
    pub async fn run_routine(self: &Arc<Self>, bot_id: &str, routine_id: &str) -> anyhow::Result<()> {
        let chat_id = self.change_routines(bot_id, |_, state| {
            if !state.routines.iter().any(|kept| kept.routine.id == routine_id) {
                bail!("That routine is no longer there.");
            }
            state.pending.retain(|pending| pending.routine_id != routine_id);
            state.pending.push(Pending { asked: true, ..Pending::of(routine_id) });
            Ok(state.record.chat_id.clone())
        })?;
        let mut live = self.live_or(&chat_id, "The bot's chat is gone.").await?;
        self.start_due_routine(&mut live);
        Ok(())
    }

    /// The bot's agent's routines, by its chat.
    pub fn routines_of_chat(&self, chat_id: &str) -> anyhow::Result<(String, Vec<Routine>)> {
        let bot_id = self.bot_of_chat(chat_id).context("Only a bot has routines.")?;
        let routines = self.routines(&bot_id)?;
        Ok((bot_id, routines))
    }

    /// Changes the bot's routines, and tells the clients.
    fn change_routines<T>(
        &self,
        bot_id: &str,
        change: impl FnOnce(&Self, &mut BotState) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let mut bots = self.lock_bots();
        let state = bots.get_mut(bot_id).context("That bot is no longer on your server.")?;
        let changed = change(self, state)?;
        let bot = bot_for_clients(state);
        drop(bots);
        self.send_list(Message::BotUpsert { bot });
        Ok(changed)
    }
}

/// The bot the clients are told of, with its routines as they are now.
fn bot_for_clients(state: &mut BotState) -> Bot {
    state.bot.routines = state.routines.iter().map(|record| record.routine.clone()).collect();
    state.bot.running_routine = state.running.clone();
    state.bot.clone()
}

struct Due {
    missed: bool,
}

impl Live {
    /// Notes how the routine's run ended with its turn.
    pub(super) fn end_routine_run(&mut self, store: &Store, outcome: TurnOutcome) -> anyhow::Result<()> {
        let Some(run) = self.routine.as_ref().filter(|run| run.outcome.is_none()) else { return Ok(()) };
        let outcome = match outcome {
            TurnOutcome::Done if run.nothing_new => RunOutcome::NothingNew,
            TurnOutcome::Done => RunOutcome::Done,
            TurnOutcome::Failed | TurnOutcome::Other => RunOutcome::Failed,
            TurnOutcome::Stopped | TurnOutcome::Limit | TurnOutcome::Restart => RunOutcome::Skipped,
        };
        self.close_routine_run(store, outcome)
    }

    /// Ends the run with `outcome`: its line in the chat says how it went.
    fn close_routine_run(&mut self, store: &Store, outcome: RunOutcome) -> anyhow::Result<()> {
        let rev = self.next_rev();
        let Some(run) = self.routine.as_mut().filter(|run| run.outcome.is_none()) else { return Ok(()) };
        run.outcome = Some(outcome);
        let mut item = run.item.clone();
        if let ItemKind::RoutineRun { outcome: ended, ended_at, .. } = &mut item.kind {
            *ended = Some(outcome);
            *ended_at = Some(now());
        }
        item.rev = rev;
        self.save(store, item)
    }
}
