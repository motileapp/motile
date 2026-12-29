//! Forks: threads that go on from another one's conversation up to one of its replies, in the same
//! folder. A fork's agent goes on from the session of the thread it was forked from, cut at that reply
//! where the agent can, and is told the conversation otherwise. A fork can be merged back: the next
//! message of the thread it is from tells that thread's agent what was said in the fork.

use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::wire::{Agent, ForkPoint, ForkSource, ForkedFrom, HistoryPart, Item, ItemKind, Merging, Thread};

use super::linked::refuse_if_moved;
use super::{Hub, Live, cut_off, new_id, now, thread_worktree, works};
use crate::forks::{ForkAt, SessionFork, TurnMark};
use crate::store::{Continuation, Session, Store, StoredThread, StoredWorktree, TitleSource};
use crate::{git, handoff};

/// How long a fork waits for what the last turn changed, which its transcript shows.
const CHANGES_READ_WITHIN: Duration = Duration::from_secs(3);
/// A fork that is merged back is told with this much, however full the context of the agent is.
const LEAST_MERGED: usize = 8_000;

impl Hub {
    /// Forks a thread at the end of one of its turns, as the thread `id`, and answers with its id.
    pub async fn fork(&self, id: &str, at: &ForkPoint) -> anyhow::Result<String> {
        let id = self.free_thread_id(id)?;
        if self.slot(&id).is_some() {
            return Ok(id);
        }
        self.refuse_bot_chat(&at.thread_id)?;
        const GONE: &str = "That thread is no longer on your server.";
        let reading = self.live_or(&at.thread_id, GONE).await?.reading_changes.clone();
        if let Some(mut reading) = reading {
            let _ = tokio::time::timeout(CHANGES_READ_WITHIN, reading.changed()).await;
        }
        let titles: Vec<String> = self.lock_threads().values().map(|slot| slot.announced().title.clone()).collect();
        let worktree = self.worktree_of(&at.thread_id).await;
        let mut source = self.live_or(&at.thread_id, GONE).await?;
        refuse_if_moved(&source)?;
        source.flush(&self.store)?;
        let end = self.fork_end(&source.stored.thread, at)?;
        let stored = fork_of(&source.stored, &end, &id, &titles, worktree);
        let session = self.session_to_fork(&source, &end)?;
        let (from, folder) = (source.stored.thread.clone(), stored.thread.cwd.clone());
        if git::in_repository(&folder) {
            git::share_snapshots(&folder, &self.environment, &from.id, &id).await;
        }
        let projects = self.projects.lock().await;
        if !projects.iter().any(|kept| kept.id == from.project_id) {
            bail!("That project is no longer on your server.");
        }
        if self.slot(&id).is_some() {
            return Ok(id);
        }
        self.store.save_thread(&stored)?;
        self.store.share_media(&from.id, &id)?;
        let worktree = thread_worktree(&stored);
        let mut live = Live::new(stored, self.media.clone(), self.readable.clone(), self.highlighted.clone());
        for item in self.store.changed_history(&from.id, end.seq)? {
            self.store.save_item(&id, &item)?;
        }
        for item in source.open.values().filter(|item| item.seq <= end.seq) {
            live.cut_off_copy(&self.store, item)?;
        }
        if let Some((continuation, session)) = session {
            self.store.save_session(&id, &continuation, &session)?;
        }
        live.append(&self.store, ItemKind::Forked { thread_id: from.id, title: from.title, server: None })?;
        if let Some((id, worktree)) = worktree {
            self.lock_worktrees().insert(id, worktree);
        }
        let thread = live.stored.thread.clone();
        self.add_thread(live);
        self.announce(&thread);
        drop(projects);
        Ok(id)
    }

    /// The end of the turn the thread is forked after.
    fn fork_end(&self, thread: &Thread, at: &ForkPoint) -> anyhow::Result<Item> {
        let ends = |item: &Item| item.parent.is_none() && matches!(item.kind, ItemKind::TurnEnd { .. });
        if let Some(turn) = &at.turn {
            let found = self.store.item(&thread.id, turn)?.filter(ends);
            return found.context("That reply is no longer in the thread.");
        }
        let mut last = None;
        self.store.walk_items(&thread.id, u64::MAX, true, |item| {
            last = Some(item).filter(ends);
            last.is_none()
        })?;
        last.with_context(|| format!("{} has no finished reply to fork from yet.", thread.title))
    }

    /// The session a fork at `end` goes on from, with the continuation it is of. `None` when it can't be
    /// cut there, and the fork's agent is told the conversation instead.
    fn session_to_fork(&self, source: &Live, end: &Item) -> anyhow::Result<Option<(Continuation, Session)>> {
        let thread = &source.stored.thread;
        let resting = !source.busy() && !thread.running && !thread.monitoring && thread.agents == 0;
        let (continuation, fork) = match self.store.turn_mark(&end.id)? {
            Some(mark) => {
                let continuation = mark.continuation.clone();
                let Some(fork) = mark.fork().filter(|fork| resting || fork.at != ForkAt::Latest) else {
                    return Ok(None);
                };
                (continuation, fork)
            }
            // A turn from before its end was kept: its session still ends with it if nothing came after.
            None => {
                let continuation = self.continuation(thread);
                let session = self.store.session(&thread.id, &continuation)?;
                let session = session.filter(|session| resting && session.pending_through.is_none());
                let Some(session) = session.filter(|session| session.seen_through >= end.seq) else { return Ok(None) };
                let mut later = false;
                self.store.walk_items(&thread.id, end.seq + 1, false, |item| {
                    later = !matches!(item.kind, ItemKind::Forked { .. } | ItemKind::MergedBack { .. });
                    !later
                })?;
                match (later, session.session_id, session.fork) {
                    (false, Some(session_id), _) => (continuation, SessionFork { session_id, at: ForkAt::Latest }),
                    (false, None, Some(fork)) => (continuation, fork),
                    _ => return Ok(None),
                }
            }
        };
        let ran = self.store.session(&thread.id, &continuation)?.unwrap_or_default();
        let session = Session {
            model: ran.model,
            context_window: ran.context_window,
            seen_through: end.seq,
            fork: Some(fork),
            ..Session::default()
        };
        Ok(Some((continuation, session)))
    }

    /// The worktree the thread works in, its own or that of the thread it works beside.
    async fn worktree_of(&self, thread_id: &str) -> Option<StoredWorktree> {
        let folder = self.live(thread_id).await?.stored.thread.cwd.clone();
        let owner = self.lock_worktrees().iter().find(|(_, own)| own.path == folder).map(|(id, _)| id.clone())?;
        self.live(&owner).await?.stored.worktree.clone()
    }

    /// Notes where the turn that ended is in its agent's session, for a fork at it.
    pub(super) fn mark_turn(&self, live: &mut Live) -> anyhow::Result<()> {
        let Some(turn_id) = live.unmarked.take() else { return Ok(()) };
        let through = live.mark.take();
        let accepted = live.turn.as_ref().is_some_and(|turn| turn.accepted);
        let Some(session_id) = live.stored.session_id.clone().filter(|_| accepted && !live.stored.is_chat()) else {
            return Ok(());
        };
        let thread = &live.stored.thread;
        let mark = TurnMark { continuation: self.continuation(thread), session_id, through, before: None };
        self.store.mark_turn(&turn_id, &thread.id, &mark)?;
        Ok(())
    }

    /// Antigravity names nothing of its sessions, which only fork as they are now.
    pub(super) fn turn_begins(&self, live: &Live) -> anyhow::Result<()> {
        if live.stored.thread.agent == Agent::Antigravity
            && let Some(session_id) = &live.stored.session_id
        {
            self.store.mark_next_turn(session_id, "")?;
        }
        Ok(())
    }

    /// What the fork's agent is told before its first message, until it has answered one.
    pub(super) fn fork_told(&self, thread: &Thread, message_seq: u64) -> anyhow::Result<Option<String>> {
        let Some(forked) = &thread.forked_from else { return Ok(None) };
        let own = self.store.items_since(&thread.id, forked.rev)?;
        let answered = |item: &Item| item.seq < message_seq && matches!(item.kind, ItemKind::Assistant { .. });
        if own.iter().any(answered) {
            return Ok(None);
        }
        let title = own.iter().find_map(|item| match &item.kind {
            ItemKind::Forked { title, .. } => Some(title.as_str()),
            _ => None,
        });
        Ok(Some(handoff::fork_framing(forked, title.unwrap_or_default(), &thread.cwd)))
    }

    /// Has the next message of the thread the fork is from tell its agent what was said in the fork, and
    /// answers with that thread's id.
    pub async fn merge_back(&self, thread_id: &str) -> anyhow::Result<String> {
        self.refuse_bot_chat(thread_id)?;
        let (fork, forked, through) = {
            let mut live = self.live_or(thread_id, "That thread is no longer on your server.").await?;
            refuse_if_moved(&live)?;
            let thread = live.stored.thread.clone();
            let forked = thread.forked_from.clone().context("That thread isn't a fork.")?;
            if forked.server.is_some() {
                bail!("The thread it was forked from is on another server.");
            }
            if live.busy() || thread.running {
                bail!("{} is still working. Merge it back once its turn has ended.", thread.title);
            }
            if !forked.unmerged {
                bail!("{} has nothing new to merge back.", thread.title);
            }
            live.flush(&self.store)?;
            let end = self.fork_end(&thread, &ForkPoint { thread_id: thread.id.clone(), turn: None })?;
            (thread, forked, end.seq)
        };
        let source_id = forked.thread_id.clone();
        let mut source = self.live_or(&source_id, "The thread it was forked from was deleted.").await?;
        self.refuse_merge(&source, thread_id).await?;
        let pending = source.stored.thread.merging.clone();
        let after = pending.as_ref().map_or(forked.merged_through, |pending| pending.after);
        let items = self.store.items_since(&fork.id, forked.rev)?;
        let thread = &source.stored.thread;
        let session = self.store.session(&thread.id, &self.continuation(thread))?.unwrap_or_default();
        let used = session.session_id.as_ref().and(session.context_used).unwrap_or(0);
        let budget = handoff::budget(self.context_window(thread, &session), used, 0).max(LEAST_MERGED);
        let text = handoff::merged_back(&fork.id, &fork.title, &items, after, through, budget);
        let text = text.with_context(|| format!("{} has nothing new to merge back.", fork.title))?;
        let kind =
            ItemKind::MergedBack { thread_id: fork.id.clone(), title: fork.title, server: None, text, told: false };
        let item_id = match pending {
            Some(pending) => {
                source.set_item(&self.store, &pending.item_id, |kept| *kept = kind)?;
                pending.item_id
            }
            None => {
                let item = source.new_item(new_id(), kind);
                let id = item.id.clone();
                source.save(&self.store, item)?;
                id
            }
        };
        source.stored.thread.merging = Some(Merging { thread_id: fork.id.clone(), item_id, after });
        source.stored.thread.updated_at = now();
        self.store.save_thread(&source.stored)?;
        self.announce(&source.stored.thread);
        drop(source);
        if let Some(mut live) = self.live(&fork.id).await {
            let unmerged = live.stored.thread.turn_ended_at != fork.turn_ended_at;
            live.set_merged(&self.store, through, unmerged)?;
            self.announce(&live.stored.thread);
        }
        Ok(source_id)
    }

    /// Refuses to merge the fork back into a thread that can't take it now.
    async fn refuse_merge(&self, source: &Live, fork_id: &str) -> anyhow::Result<()> {
        refuse_if_moved(source)?;
        let thread = &source.stored.thread;
        if thread.archived_at.is_some() {
            bail!("{} is archived. Bring it back first.", thread.title);
        }
        if source.busy() || thread.running || thread.monitoring {
            bail!("{} is working. Merge back once its turn has ended.", thread.title);
        }
        if !source.queued.is_empty() {
            bail!("Messages wait in {}. Send or remove them first.", thread.title);
        }
        if thread.merging.as_ref().is_some_and(|merging| merging.thread_id != fork_id) {
            bail!("Another fork was merged back into {} already. Send a message there first.", thread.title);
        }
        Ok(())
    }

    /// Takes in that forks read what they show of a deleted thread elsewhere now.
    pub(super) async fn read_forks_elsewhere(&self, forks: Vec<(String, ForkedFrom)>) {
        for (id, forked) in forks {
            let Some(mut live) = self.live(&id).await else { continue };
            let Some(kept) = live.stored.thread.forked_from.as_mut() else { continue };
            kept.history = forked.history;
            self.announce(&live.stored.thread);
        }
    }
}

impl Live {
    /// Keeps the fork's own copy of a tool call its source's agent still works on, as cut off.
    fn cut_off_copy(&mut self, store: &Store, item: &Item) -> anyhow::Result<()> {
        let mut item = item.clone();
        let ItemKind::Tool { call } = &mut item.kind else { return Ok(()) };
        if !works(call) {
            return Ok(());
        }
        cut_off(call, true);
        item.rev = self.next_rev();
        store.save_item(&self.stored.thread.id, &item)?;
        Ok(())
    }

    fn set_item(&mut self, store: &Store, item_id: &str, change: impl FnOnce(&mut ItemKind)) -> anyhow::Result<()> {
        let Some(mut item) = store.item(&self.stored.thread.id, item_id)? else { return Ok(()) };
        change(&mut item.kind);
        item.rev = self.next_rev();
        self.save(store, item)
    }

    /// Hands the fork that was merged back to the message that tells the agent of it.
    pub(super) fn carry_merged(&mut self, store: &Store) -> anyhow::Result<Option<Merging>> {
        let Some(merging) = self.stored.thread.merging.take() else { return Ok(None) };
        self.set_told(store, &merging, true)?;
        store.save_thread(&self.stored)?;
        Ok(Some(merging))
    }

    /// Keeps the fork a message was to tell the agent of for the next one, as the message was taken back.
    pub(super) fn keep_merged(&mut self, store: &Store, merging: Merging) -> anyhow::Result<()> {
        if self.stored.thread.merging.is_some() {
            return Ok(());
        }
        self.set_told(store, &merging, false)?;
        self.stored.thread.merging = Some(merging);
        store.save_thread(&self.stored)?;
        Ok(())
    }

    fn set_told(&mut self, store: &Store, merging: &Merging, now_told: bool) -> anyhow::Result<()> {
        self.set_item(store, &merging.item_id, |kind| {
            if let ItemKind::MergedBack { told, .. } = kind {
                *told = now_told;
            }
        })
    }

    /// Notes that a turn of the fork ended, which can be merged back.
    pub(super) fn note_unmerged(&mut self, store: &Store) -> anyhow::Result<()> {
        match &self.stored.thread.forked_from {
            Some(forked) if !forked.unmerged => {
                let through = forked.merged_through;
                self.set_merged(store, through, true)
            }
            _ => Ok(()),
        }
    }

    fn set_merged(&mut self, store: &Store, through: u64, unmerged: bool) -> anyhow::Result<()> {
        let Some(forked) = &mut self.stored.thread.forked_from else { return Ok(()) };
        (forked.merged_through, forked.unmerged) = (through, unmerged);
        store.save_merged(&self.stored.thread.id, through, unmerged)?;
        Ok(())
    }
}

/// What a message tells the agent of the fork it carries.
pub(super) fn merged_text(store: &Store, thread_id: &str, merging: &Merging) -> Option<String> {
    match store.item(thread_id, &merging.item_id).ok()??.kind {
        ItemKind::MergedBack { text, .. } => Some(text),
        _ => None,
    }
}

/// A fork of `source` after the turn that ended with `end`.
fn fork_of(
    source: &StoredThread,
    end: &Item,
    id: &str,
    titles: &[String],
    worktree: Option<StoredWorktree>,
) -> StoredThread {
    let from = &source.thread;
    let own_turns = from.forked_from.as_ref().is_none_or(|forked| forked.unmerged || from.turn_ended_at.is_some());
    let was = match &from.forked_from {
        _ if from.side_chat_of().is_some() => ForkSource::SideChat,
        _ if from.started_from().is_some() || source.started_on.is_some() => ForkSource::Agent,
        // Its agent was never told that it is no longer what the thread before was.
        Some(forked) if !own_turns => forked.was,
        _ => ForkSource::Thread,
    };
    let forked_from = ForkedFrom {
        thread_id: from.id.clone(),
        server: None,
        history: history_through(from, end.seq),
        rev: from.rev,
        merged_through: end.seq,
        was,
        unmerged: false,
    };
    let created_at = now();
    let thread = Thread {
        id: id.to_string(),
        title: fork_title(&from.title, titles),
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
        user_messages: 0,
        turn_ended_at: None,
        watching: false,
        git_stage: None,
        interruption: None,
        parent: None,
        moving: None,
        moved_to: None,
        moved_from: None,
        forked_from: Some(forked_from),
        merging: None,
        terminals: Vec::new(),
        dialogs: Vec::new(),
        goal: None,
        ..from.clone()
    };
    StoredThread {
        thread,
        session_id: None,
        title_source: TitleSource::Generated,
        next_seq: end.seq + 1,
        worktree,
        reports: false,
        started_by: None,
        started_on: None,
        bot_id: None,
        group_id: None,
    }
}

/// Which threads hold the items of `thread` up to `through`.
fn history_through(thread: &Thread, through: u64) -> Vec<HistoryPart> {
    let before = thread.forked_from.iter().flat_map(|forked| &forked.history);
    let mut parts: Vec<HistoryPart> = Vec::new();
    for part in before.cloned().chain([HistoryPart { thread_id: thread.id.clone(), through: u64::MAX }]) {
        if part.through >= through {
            parts.push(HistoryPart { through, ..part });
            break;
        }
        parts.push(part);
    }
    parts
}

/// "<title> fork", numbered from the second on.
fn fork_title(title: &str, taken: &[String]) -> String {
    let unnumbered = title.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let base = title.strip_suffix(" fork").or_else(|| unnumbered.strip_suffix(" fork")).unwrap_or(title);
    let first = format!("{base} fork");
    let numbered = (2..).map(|number| format!("{first} {number}"));
    let is_free = |title: &String| !taken.contains(title);
    std::iter::once(first.clone()).chain(numbered).find(is_free).unwrap_or(first)
}

/// The items of a thread that comes here from the server `from`, whose links to threads there keep
/// naming that server.
pub(super) fn moved_links(items: Vec<Item>, from: &str) -> Vec<Item> {
    let mut items = items;
    for item in &mut items {
        if let ItemKind::Forked { server, .. } | ItemKind::MergedBack { server, .. } = &mut item.kind {
            server.get_or_insert_with(|| from.to_string());
        }
    }
    items
}

/// Where a thread that comes here from the server `from` was forked: it brings its whole history.
pub(super) fn moved_fork(forked: &ForkedFrom, from: &str) -> ForkedFrom {
    ForkedFrom {
        thread_id: forked.thread_id.clone(),
        server: Some(forked.server.clone().unwrap_or_else(|| from.to_string())),
        history: Vec::new(),
        rev: 0,
        merged_through: 0,
        was: forked.was,
        unmerged: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_is_named_after_its_thread_and_numbered_once_the_name_is_taken() {
        let taken = |titles: &[&str]| titles.iter().map(|title| title.to_string()).collect::<Vec<_>>();
        assert_eq!(fork_title("Fix login", &[]), "Fix login fork");
        assert_eq!(fork_title("Fix login", &taken(&["Fix login fork"])), "Fix login fork 2");
        assert_eq!(fork_title("Fix login fork", &taken(&["Fix login fork", "Fix login fork 2"])), "Fix login fork 3");
        assert_eq!(fork_title("Fix login fork 2", &taken(&["Fix login fork 2"])), "Fix login fork");
        assert_eq!(fork_title("Release 42", &[]), "Release 42 fork");
    }
}
