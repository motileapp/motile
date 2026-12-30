//! What the sidebar keeps that no thread owns: the search through the threads and what the
//! servers found in their messages, the thread it brings into sight, moving threads among the
//! active ones, and the offer to undo putting them away, deleting them or discarding a draft.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use motile_core::api::{Command, Section};
use motile_core::palette::{Row, RowKind};
use motile_core::search::{MatchView, Part};
use motile_protocol::wire::{Agent, ThreadChange};
use serde::{Deserialize, Serialize};

use super::{ListedDraft, Selection, Store, UndoKind, UndoNotice};
use crate::models::{ModelInfoExt, Server, ThreadInfo, now};
use crate::prefs::Prefs;
use crate::ui::GatewayMark;

const DELETION_OFFER: &str = "deletionOffer";
/// Whether each shelf is open.
pub const BOTS_EXPANDED: &str = "sidebar.botsExpanded";
pub const THREADS_EXPANDED: &str = "sidebar.threadsExpanded";
pub const WORKING_EXPANDED: &str = "sidebar.workingExpanded";
pub const SLEEPING_EXPANDED: &str = "sidebar.sleepingExpanded";
pub const SNOOZED_EXPANDED: &str = "sidebar.snoozedExpanded";
pub const ARCHIVED_EXPANDED: &str = "sidebar.doneExpanded";

/// Whether the shelf of the key is open. The awake bots, the active and the working threads and
/// the sleeping bots are, until the user closes them.
pub fn shelf_expanded(prefs: &Prefs, key: &str) -> bool {
    let open = [BOTS_EXPANDED, THREADS_EXPANDED, WORKING_EXPANDED, SLEEPING_EXPANDED].contains(&key);
    prefs.get(key).unwrap_or(open)
}

/// How long the offer to undo stays once the pointer isn't on it.
pub(super) const UNDO_FOR: Duration = Duration::from_secs(10);

/// What is left of the offer to undo a deletion, kept for when the app starts again.
#[derive(Serialize, Deserialize)]
struct DeletionOffer {
    threads: Vec<String>,
    was_open: bool,
    /// Seconds.
    left: f64,
}

/// The list a thread moves among in the sidebar: the Bots shelf for an awake bot's or group chat's
/// chat, else its section's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidebarList {
    Bots,
    Section(Section),
}

impl SidebarList {
    pub fn of(thread: &ThreadInfo) -> Self {
        if super::thread_lists::on_bots_shelf(thread) {
            return SidebarList::Bots;
        }
        SidebarList::Section(thread.section)
    }
}

#[derive(Default)]
pub struct SidebarState {
    /// The thread the sidebar brings into sight, opening its shelf if it is on one: the one its
    /// pull request's end last archived, the one opened from the search, or the one just started.
    /// It stays until another is opened.
    pub revealed_thread_id: Option<String>,
    /// The row the keys last opened, which the sidebar keeps in sight until another is opened.
    pub stepped_to: Option<Selection>,
    /// What the threads are searched for. Their messages are searched on the servers.
    pub search: String,
    pub message_search: MessageSearch,
    /// The pointer is on the offer to undo, which stays while it is.
    undo_held: bool,
    undo_ends_at: Option<Instant>,
}

/// The threads, bots and group chats whose names have what is searched for, and what the
/// servers found in the threads' messages, by thread.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MessageSearch {
    pub query: String,
    /// Some server may still answer.
    pub searching: bool,
    /// Found by their names, best first, as the core ranks them.
    pub chats: Vec<Row>,
    pub matches: HashMap<String, MatchView>,
    /// The threads found, best first, then what servers that answered later found.
    pub order: Vec<String>,
}

impl MessageSearch {
    pub fn new(query: String, searching: bool, chats: Vec<Row>, matches: Vec<MatchView>) -> Self {
        let mut found = HashMap::new();
        let mut order = Vec::new();
        for matched in matches {
            if !found.contains_key(&matched.thread_id) {
                order.push(matched.thread_id.clone());
                found.insert(matched.thread_id.clone(), matched);
            }
        }
        Self { query, searching, chats, matches: found, order }
    }
}

/// A draft or a thread the search found: with its title's parts, what fits set off, when found by
/// its name, or with the message it was found by.
#[derive(Clone, Debug)]
pub enum SearchResult {
    Draft(ListedDraft),
    Thread(Box<ThreadInfo>, Option<MatchView>, Vec<Part>),
}

impl SearchResult {
    pub fn id(&self) -> String {
        match self {
            SearchResult::Draft(listed) => format!("draft:{}", listed.draft.id),
            SearchResult::Thread(thread, ..) => thread.id.clone(),
        }
    }

    pub fn selection(&self) -> Selection {
        match self {
            SearchResult::Draft(listed) => Selection::Draft(listed.draft.id.clone()),
            SearchResult::Thread(thread, ..) => Selection::Thread(thread.id.clone()),
        }
    }

    pub fn thread(&self) -> Option<&ThreadInfo> {
        match self {
            SearchResult::Draft(_) => None,
            SearchResult::Thread(thread, ..) => Some(thread.as_ref()),
        }
    }
}

fn contains(text: &str, search: &str) -> bool {
    text.to_lowercase().contains(&search.to_lowercase())
}

impl Store {
    /// What the threads are searched for. The servers are asked about their messages; the core
    /// waits for the typing to stop.
    pub fn set_thread_search(&mut self, search: String) {
        if self.sidebar.search == search {
            return;
        }
        self.sidebar.search = search.clone();
        self.send(Command::SearchThreads { query: search });
    }

    pub(super) fn apply_thread_search(&mut self, search: MessageSearch) {
        if self.sidebar.message_search != search {
            self.sidebar.message_search = search;
        }
    }

    fn trimmed_search(&self) -> &str {
        self.sidebar.search.trim()
    }

    pub fn is_searching_threads(&self) -> bool {
        !self.trimmed_search().is_empty()
    }

    /// The thread of a chat the search found by its name: the thread's own, or a bot's or a
    /// group chat's chat.
    pub fn found_chat_thread(&self, row: &Row) -> Option<&ThreadInfo> {
        let thread_id = match row.kind {
            RowKind::Thread => row.id.as_str(),
            RowKind::Bot => self.bot(&row.id)?.bot.chat_id.as_str(),
            RowKind::Group => self.group(&row.id)?.group.chat_id.as_str(),
            RowKind::Item => return None,
        };
        self.threads.get(thread_id)
    }

    /// The drafts whose text or project matches what is being searched for.
    fn searched(&self, drafts: Vec<ListedDraft>, search: &str) -> Vec<ListedDraft> {
        if search.is_empty() {
            return drafts;
        }
        drafts
            .into_iter()
            .filter(|listed| {
                let project = self.project(listed.draft.project_id.as_deref()).map(|project| project.name.as_str());
                contains(&listed.preview, search) || contains(project.unwrap_or_default(), search)
            })
            .collect()
    }

    /// What the sidebar lists while it searches, in one list: the drafts, the threads and the bots'
    /// and group chats' chats found by their names, as the core ranks them, then the ones found by
    /// a message. What the servers find later only ever comes below.
    pub fn search_results(&self) -> Vec<SearchResult> {
        let search = self.trimmed_search();
        if search.is_empty() {
            return Vec::new();
        }
        let threads = || self.all_threads().chain(self.sleeping_chats());
        let by_id: HashMap<&str, &ThreadInfo> = threads().map(|thread| (thread.id.as_str(), thread)).collect();
        let message_search = &self.sidebar.message_search;
        let named: Vec<(&ThreadInfo, &Row)> = message_search
            .chats
            .iter()
            .filter_map(|row| Some((*by_id.get(self.found_chat_thread(row)?.id.as_str())?, row)))
            .collect();
        let found = &message_search.matches;
        let by_message = message_search
            .order
            .iter()
            .filter(|id| !named.iter().any(|(named, _)| &named.id == *id))
            .filter_map(|id| by_id.get(id.as_str()).copied());
        let mut results: Vec<SearchResult> =
            self.searched(self.listed_drafts(), search).into_iter().map(SearchResult::Draft).collect();
        results.extend(
            named
                .iter()
                .map(|(thread, row)| SearchResult::Thread(Box::new((*thread).clone()), None, row.title.clone())),
        );
        results.extend(
            by_message.map(|thread| {
                SearchResult::Thread(Box::new(thread.clone()), found.get(&thread.id).cloned(), Vec::new())
            }),
        );
        results
    }

    /// Whether the search found any thread, without listing them.
    pub fn found_threads(&self) -> bool {
        let message_search = &self.sidebar.message_search;
        let named = message_search.chats.iter().any(|row| self.found_chat_thread(row).is_some());
        named || message_search.order.iter().any(|id| self.threads.contains_key(id))
    }

    /// Opens what the search found and ends the search, then shows it in the sidebar. A thread
    /// found by a message opens at that message, with what was searched for lit.
    pub fn open_search_result(&mut self, result: &SearchResult, cx: &mut Context<Self>) {
        let search = self.sidebar.search.trim().to_string();
        self.select(result.selection(), cx);
        self.set_thread_search(String::new());
        self.sidebar.revealed_thread_id = result.thread().map(|thread| thread.id.clone());
        let SearchResult::Thread(_, Some(found), _) = result else { return };
        let item_id = Some(found.item_id.clone()).filter(|item_id| !item_id.is_empty());
        self.light_found(search, item_id, cx);
    }

    /// The section of the shelf the thread, or the draft that starts it, is listed on.
    pub fn shelf_of(&self, id: &str) -> Option<Section> {
        if let Some(thread) = self.threads.get(id) {
            return Some(thread.section).filter(|section| *section != Section::Active || thread.asleep.is_some());
        }
        self.starting_drafts().iter().any(|listed| listed.draft.id == id).then_some(Section::Working)
    }

    /// Opens the thread and brings its row into sight in the sidebar.
    pub fn reveal_thread(&mut self, thread_id: String, cx: &mut Context<Self>) {
        self.select(Selection::Thread(thread_id.clone()), cx);
        self.sidebar.revealed_thread_id = Some(thread_id);
    }

    /// Whether the sidebar offers to start a thread: there is somewhere to start it, and nothing
    /// above the offer.
    pub fn offers_new_thread(&self, drafts: &[ListedDraft]) -> bool {
        let listed = !self.bot_chats().is_empty() || !self.active_threads().is_empty();
        if self.is_searching_threads() || !drafts.is_empty() || listed {
            return false;
        }
        !self.recent_projects().is_empty() || self.live_no_projects().next().is_some()
    }

    /// The agent a draft starts with: its model's, or its server's first model's.
    pub fn agent_of(&self, draft: &super::ThreadDraft) -> Option<Agent> {
        let project = self.project(draft.project_id.as_deref());
        let server = self.server(project.map(|project| project.server_id.as_str())).or(self.live_servers().next())?;
        let model = Server::model(draft.model.as_deref(), draft.agent_account.as_deref(), &server.models);
        model.map(|model| model.agent)
    }

    /// The model the thread's last turn ran, with the account when its agent has more than one.
    pub fn model_label(&self, thread: &ThreadInfo) -> String {
        let ran = thread.ran();
        self.label_of_model(ran.model.as_deref(), &ran.agent_account, ran.agent, &thread.server_id)
    }

    /// The model as the composer names it, run by the account of the agent on the server.
    pub fn label_of_model(&self, model: Option<&str>, account: &str, agent: Agent, server_id: &str) -> String {
        let Some(server) = self.server(Some(server_id)) else {
            return model.unwrap_or(crate::models::agent_name(agent)).to_string();
        };
        let Some(running) = server.running(model, account, agent, None) else {
            return server.name_of_model(model, agent);
        };
        server.label(&running, Some(account).filter(|account| !account.is_empty()))
    }

    /// The effort a model runs at, the model's own when it is given none, where the model takes one;
    /// the one it was given while the server's models are not known.
    pub fn effort_of(
        &self,
        effort: Option<&str>,
        model: Option<&str>,
        account: &str,
        agent: Agent,
        server_id: &str,
    ) -> Option<String> {
        let given = effort.filter(|effort| !effort.is_empty()).map(str::to_string);
        let server = self.server(Some(server_id));
        let Some(offer) = server.and_then(|server| server.running(model, account, agent, effort)) else { return given };
        if offer.efforts.is_empty() {
            return None;
        }
        match given {
            Some(effort) if offer.effort_choices().contains(&effort) => Some(effort),
            _ => Some(offer.default_effort.clone().unwrap_or_default()),
        }
    }

    /// The gateway's mark after a model: it runs through the gateway, pinned or not.
    pub fn gateway_mark_of(&self, account: &str, agent: Agent, server_id: &str) -> GatewayMark {
        let account = Some(account).filter(|account| !account.is_empty());
        let Some(server) = self.server(Some(server_id)) else { return GatewayMark::Hidden };
        GatewayMark::of(server.runs_through_gateway(account, agent), server.runs_pinned(account, agent))
    }

    /// Whether the bots and the threads at the top each sit under a line: only while both are there.
    pub fn shows_top_shelves(&self, drafts: &[ListedDraft]) -> bool {
        !self.bot_chats().is_empty() && (!self.active_threads().is_empty() || !drafts.is_empty())
    }

    /// The bots and the active threads in the sidebar's order, those of the shelves that are open.
    pub fn top_threads(&self) -> impl Iterator<Item = &ThreadInfo> {
        let shelves = self.shows_top_shelves(&self.listed_drafts());
        let open = |key| !shelves || shelf_expanded(&self.prefs, key);
        let bots = if open(BOTS_EXPANDED) { self.bot_chats() } else { &[] };
        let threads = if open(THREADS_EXPANDED) { self.active_threads() } else { &[] };
        bots.iter().chain(threads)
    }

    /// The rows that open a draft or a thread, in the sidebar's order: those of the open shelves
    /// and `kept`, which has its place on a closed one too, or what the search found.
    pub(super) fn sidebar_rows(&self, kept: Option<&Selection>) -> Vec<Selection> {
        if self.is_searching_threads() {
            return self.search_results().iter().map(SearchResult::selection).collect();
        }
        let (drafts, starting) = (self.listed_drafts(), self.starting_drafts());
        let lined = self.shows_top_shelves(&drafts);
        let open = |key| shelf_expanded(&self.prefs, key);
        let shelves: [(bool, &[ListedDraft], &[ThreadInfo]); 6] = [
            (!lined || open(BOTS_EXPANDED), &[], self.bot_chats()),
            (!lined || open(THREADS_EXPANDED), &drafts, self.active_threads()),
            (open(WORKING_EXPANDED), &starting, self.working_threads()),
            (open(SLEEPING_EXPANDED), &[], self.sleeping_chats()),
            (open(SNOOZED_EXPANDED), &[], self.snoozed_threads()),
            (open(ARCHIVED_EXPANDED), &[], self.archived_threads()),
        ];
        let rows = shelves.into_iter().flat_map(|(shown, drafts, threads)| {
            let drafts = drafts.iter().map(|listed| Selection::Draft(listed.draft.id.clone()));
            let threads = threads.iter().map(|thread| Selection::Thread(thread.id.clone()));
            drafts.chain(threads).filter(move |row| shown || Some(row) == kept)
        });
        rows.collect()
    }

    /// Whether the sidebar lists anything to step to, on a closed shelf too.
    pub fn has_steps(&self) -> bool {
        if self.is_searching_threads() {
            return self.found_threads() || !self.searched(self.listed_drafts(), self.trimmed_search()).is_empty();
        }
        self.all_threads().chain(self.bot_chats()).chain(self.sleeping_chats()).next().is_some()
            || !self.listed_drafts().is_empty()
            || !self.starting_drafts().is_empty()
    }

    /// Whether the user can move the thread among the others of its list: the awake bots, the
    /// active or the working ones, never a sleeping chat.
    pub fn moves(&self, thread: &ThreadInfo) -> bool {
        if thread.asleep.is_some() {
            return false;
        }
        let list = match SidebarList::of(thread) {
            SidebarList::Bots => self.bot_chats(),
            SidebarList::Section(Section::Active) => self.active_threads(),
            SidebarList::Section(Section::Working) => self.working_threads(),
            SidebarList::Section(Section::Snoozed | Section::Archived) => return false,
        };
        list.len() > 1
            && !self.on_removed_server(thread)
            && self.server(Some(&thread.server_id)).is_some_and(Server::moves_threads)
    }

    /// Puts the thread where `index` is among the sidebar's rows without it: `rows` has the id
    /// of each row's thread that is in its list, or `None` for a row that isn't one.
    pub fn move_thread(&mut self, thread: &ThreadInfo, index: usize, rows: &[Option<String>]) {
        let others: Vec<&Option<String>> = rows.iter().filter(|row| row.as_deref() != Some(&thread.id)).collect();
        let neighbour = |at: Option<usize>| {
            let id = at.and_then(|at| others.get(at)).and_then(|row| row.as_ref())?;
            self.threads.get(id)
        };
        let (above, below) = (neighbour(index.checked_sub(1)), neighbour(Some(index)));
        let Some(position) = moved_position(thread.listed_at(), above, below, now()) else { return };
        if !self.moves(thread) {
            return;
        }
        if thread.is_chat() {
            return self.move_chat(thread, position);
        }
        if thread.section == Section::Working {
            let change = ThreadChange { working_position: Some(position), ..Default::default() };
            self.update_thread(thread, change, |thread| thread.thread.working_position = position);
            return;
        }
        let change = ThreadChange { position: Some(position), ..Default::default() };
        self.update_thread(thread, change, |thread| thread.thread.position = position);
    }

    /// Keeps the offer to undo while the pointer is on it, and gives it its full time again once
    /// the pointer leaves.
    pub fn hold_undo(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.sidebar.undo_held == held {
            return;
        }
        self.sidebar.undo_held = held;
        self.schedule_undo_dismissal(UNDO_FOR, cx);
    }

    /// Takes the offer to undo away; the pointer that held it holds nothing now.
    pub(super) fn clear_undo(&mut self) -> Option<UndoNotice> {
        self.sidebar.undo_held = false;
        self.undo_task = None;
        let notice = self.undo.take();
        self.save_deletion_offer();
        notice
    }

    /// Takes the offer to undo away and carries out what it held back.
    pub(super) fn end_undo(&mut self) {
        let Some(notice) = self.clear_undo() else { return };
        match notice.kind {
            UndoKind::Archive { .. } | UndoKind::Snooze | UndoKind::Rest => {}
            UndoKind::Discard { draft, .. } => self.forget_draft(&draft),
            UndoKind::Delete { .. } | UndoKind::DeleteBot { .. } | UndoKind::DeleteGroup { .. } => {
                self.send_deletions()
            }
        }
    }

    /// Keeps the time left of the offer to undo a deletion, for it to go on from there after a
    /// restart.
    pub fn save_deletion_offer(&mut self) {
        let Some(UndoNotice { kind: UndoKind::Delete { was_open }, thread_ids, .. }) = &self.undo else {
            return self.prefs.remove(DELETION_OFFER);
        };
        let left = match self.sidebar.undo_ends_at {
            Some(end) if !self.sidebar.undo_held => end.saturating_duration_since(Instant::now()),
            _ => UNDO_FOR,
        };
        let offer = DeletionOffer { threads: thread_ids.clone(), was_open: *was_open, left: left.as_secs_f64() };
        self.prefs.set(DELETION_OFFER, offer);
    }

    /// Brings back the offer to undo a deletion the app was closed with, for the time it had left.
    pub(super) fn resume_deletion_offer(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = self.prefs.get::<DeletionOffer>(DELETION_OFFER) else { return };
        let thread_ids: Vec<String> = saved.threads.into_iter().filter(|id| self.deletions.contains_key(id)).collect();
        if thread_ids.is_empty() {
            return self.prefs.remove(DELETION_OFFER);
        }
        let kind = UndoKind::Delete { was_open: saved.was_open };
        let time = Duration::try_from_secs_f64(saved.left).unwrap_or(UNDO_FOR);
        self.show_undo(UndoNotice { kind, thread_ids, text: "Deleted".to_string() }, time, cx);
    }

    /// Whether ⌘Z undoes what the offer says: until something is typed, even from a field.
    pub fn undo_takes_keys(&self) -> bool {
        self.undo.is_some() && !self.typed_since_undo
    }

    pub(super) fn schedule_undo_dismissal(&mut self, time: Duration, cx: &mut Context<Self>) {
        self.undo_task = None;
        self.sidebar.undo_ends_at = Some(Instant::now() + time);
        self.save_deletion_offer();
        if self.undo.is_none() || self.sidebar.undo_held {
            return;
        }
        self.undo_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |store, cx| {
                store.end_undo();
                cx.notify();
            });
        }));
    }

    /// Tells the servers that update themselves of the newest release, so they install it now.
    pub fn tell_servers_of_release(&mut self) {
        let Some(version) = self.updater.latest.clone() else { return };
        self.send(Command::ReleaseFound { version });
    }

    /// Opens the sidebar's servers on an update one of them needs: once for each release, or
    /// whenever the user looked for one.
    pub fn show_server_updates(&mut self, asked: bool) {
        let Some(latest) = self.updater.latest.clone() else { return };
        if !self.servers.iter().any(|server| self.is_outdated(server)) {
            return;
        }
        if !asked && self.prefs.string("sidebar.serversOpenedFor").as_deref() == Some(latest.as_str()) {
            return;
        }
        self.prefs.set("sidebar.serversOpenedFor", latest);
        self.prefs.set("sidebar.serversExpanded", true);
    }
}

/// Where a thread goes between two active ones, or at the top or the bottom when one of them is
/// missing. `None` when it stays where it is.
fn moved_position(current: f64, above: Option<&ThreadInfo>, below: Option<&ThreadInfo>, at: f64) -> Option<f64> {
    let position = match (above, below) {
        (None, None) => return None,
        (None, Some(below)) => at.max(below.listed_at() + 1.),
        (Some(above), None) => above.listed_at() - 1.,
        (Some(above), Some(below)) => (above.listed_at() + below.listed_at()) / 2.,
    };
    (position != current).then_some(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(position: f64) -> ThreadInfo {
        let value = serde_json::json!({
            "id": "t", "title": "", "project_id": "", "cwd": "", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null,
            "position": position, "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 0,
        });
        ThreadInfo {
            thread: serde_json::from_value(value).unwrap(),
            pick: None,
            server_id: String::new(),
            unread: false,
            woke: false,
            section: Section::Active,
            deleting: false,
            children: None,
            moved: None,
            moving_to: None,
            read_only: false,
            out_of_reach: false,
            forks: false,
            merges_into: None,
            goal_shown: None,
            asleep: None,
        }
    }

    #[test]
    fn a_moved_thread_goes_between_its_neighbours() {
        let (high, low) = (thread(30.), thread(10.));
        assert_eq!(moved_position(5., Some(&high), Some(&low), 100.), Some(20.));
        assert_eq!(moved_position(5., None, Some(&high), 100.), Some(100.));
        assert_eq!(moved_position(5., None, Some(&high), 20.), Some(31.));
        assert_eq!(moved_position(5., Some(&low), None, 100.), Some(9.));
        assert_eq!(moved_position(20., Some(&high), Some(&low), 100.), None);
        assert_eq!(moved_position(5., None, None, 100.), None);
    }

    #[test]
    fn working_threads_stay_in_their_own_order_when_they_finish() {
        let working = |position, working_position| {
            let mut thread = thread(position);
            thread.thread.working_position = working_position;
            thread.section = Section::Working;
            thread
        };
        let (finished_last, created_last) = (working(50., 2.), working(10., 5.));
        assert_eq!(ThreadInfo::listed_order(&created_last, &finished_last), std::cmp::Ordering::Less);
        assert_eq!(moved_position(2., None, Some(&created_last), 3.), Some(6.));
    }
}
