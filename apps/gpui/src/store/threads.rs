//! The threads and drafts: opening them, sending, and changing a thread's settings.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::prelude::*;
use motile_core::api::{Command, Moved, Pick, Section};
use motile_core::outbox::Outgoing;
use motile_core::snooze::{self, Choice, Shows, Times};
use motile_protocol::attachment_marks;
use motile_protocol::wire::{
    Access, AgentAccount, CopiedThread, Interruption, ModelContext, ModelInfo, NewThread, NewWorktree, Request,
    RunSettings, ThreadChange,
};

use super::composer::AfterSending;
use super::git::Toast;
use super::sidebar::UNDO_FOR;
use super::thread_lists::following;
use super::{
    ClearGoalQuestion, ComposerScope, Continuation, PanelPage, Reply, Selection, SendingDraft, StopQuestion, Store,
    ThreadDraft, UndoKind, UndoNotice, shown_files,
};
use crate::models::*;
use crate::panel::state::PanelTab;
use crate::transcript::model::RowModel;

/// How many changed threads are moved in their lists; for more, sorting the lists again is faster.
const PLACED_ONE_BY_ONE: usize = 64;

/// Where to go once a message is sent: the first of the `following` threads that is still awake, or
/// a new thread in the project, set up like the draft that was `sent`.
struct GoingOn {
    following: Vec<String>,
    project_id: Option<String>,
    sent: Option<ThreadDraft>,
}

impl Store {
    /// Whether a message sent while the agent works steers the turn that runs instead of
    /// waiting for it.
    pub fn steers(&self) -> bool {
        self.preferences.bool_or(super::preferences::STEERS, true)
    }

    pub fn set_steers(&mut self, steers: bool) {
        self.set_preference(super::preferences::STEERS, steers);
    }

    pub(super) fn apply_threads(&mut self, new: Vec<ThreadInfo>, server_id: &str, cx: &mut Context<Self>) {
        let mut kept: HashMap<String, ThreadInfo> =
            self.threads.drain().filter(|(_, thread)| thread.server_id != server_id || thread.is_chat()).collect();
        for thread in new {
            kept.insert(thread.id.clone(), thread);
        }
        let deleted: Vec<String> =
            self.deletions.iter().filter(|(_, server)| *server == server_id).map(|(id, _)| id.clone()).collect();
        for id in deleted {
            let Some(thread) = kept.remove(&id) else {
                self.deleted_threads.remove(&id);
                self.drop_deletion(&id);
                continue;
            };
            self.deleted_threads.insert(id, thread);
        }
        self.set_threads(kept);
        self.threads_arrived(cx);
    }

    /// Leaves the server's threads as `apply_threads` would with its whole list.
    pub(super) fn apply_changed(
        &mut self,
        changed: Vec<ThreadInfo>,
        gone: Vec<String>,
        server_id: &str,
        cx: &mut Context<Self>,
    ) {
        let of_server = |thread: &ThreadInfo| thread.server_id == server_id;
        let shown = |id: &String| self.threads.get(id).or_else(|| self.deleted_threads.get(id));
        let left: Vec<String> = gone.into_iter().filter(|id| shown(id).is_none_or(of_server)).collect();
        let sorts_again = changed.len() + left.len() > PLACED_ONE_BY_ONE;
        let left = left.into_iter().map(|id| (id, None));
        for (id, thread) in left.chain(changed.into_iter().map(|thread| (thread.id.clone(), Some(thread)))) {
            if !sorts_again || self.deletions.contains_key(&id) {
                self.set_thread(thread, &id);
                continue;
            }
            match thread {
                Some(thread) => self.threads.insert(id, thread),
                None => self.threads.remove(&id),
            };
        }
        if sorts_again {
            let threads = std::mem::take(&mut self.threads);
            self.set_threads(threads);
        }
        self.threads_arrived(cx);
    }

    fn threads_arrived(&mut self, cx: &mut Context<Self>) {
        self.open_arrived_threads(cx);
        if let Selection::Thread(id) = &self.selection
            && !self.threads.contains_key(id)
        {
            self.open_empty_draft(cx);
        }
        self.mark_open_thread_seen();
        self.restore_selection(cx);
    }

    pub(super) fn upsert(&mut self, thread: ThreadInfo, cx: &mut Context<Self>) {
        let before = self.threads.get(&thread.id).cloned();
        if before.as_ref() == Some(&thread) {
            return;
        }
        self.set_thread(Some(thread.clone()), &thread.id);
        self.mark_open_thread_seen();
        let Some(before) = before else { return };
        if !before.is_archived() && thread.is_archived() && before.pull_request != thread.pull_request {
            self.sidebar.revealed_thread_id = Some(thread.id.clone());
        }
        if self.selection != Selection::Thread(thread.id.clone()) {
            return;
        }
        if before.turn_ended_at != thread.turn_ended_at || (before.running && !thread.running) {
            self.workspace_version += 1;
        }
        if before.moving_to.is_some()
            && let Some(moved) = thread.moved.as_ref().filter(|moved| moved.to)
        {
            self.go_on_there(&thread.id, moved, cx);
        }
    }

    /// Opens the thread that moved while it was open on the server it moved to, with what was written
    /// and attached in the meantime.
    fn go_on_there(&mut self, thread_id: &str, moved: &Moved, cx: &mut Context<Self>) {
        let written = self.text(thread_id);
        if !written.is_empty() {
            self.set_text(written, &moved.thread_id);
            self.set_text(String::new(), thread_id);
        }
        if let Some(attached) = self.attachments_by_key.remove(thread_id) {
            self.attachments_by_key.insert(moved.thread_id.clone(), attached.clone());
            self.upload_to(&attached, &moved.server_id);
        }
        self.open_thread_on(&moved.server_id, &moved.thread_id, cx);
    }

    /// Takes back the move that waits for the thread's turn to end.
    pub fn keep_here(&mut self, thread_id: &str) {
        let Some(thread) = self.threads.get(thread_id).cloned() else { return };
        let change = ThreadChange { keep_here: true, ..Default::default() };
        self.update_thread(&thread, change, |thread| thread.moving_to = None);
    }

    /// A reply in the open thread has been seen once Motile is in front.
    pub(super) fn mark_open_thread_seen(&mut self) {
        if !self.app_active {
            return;
        }
        let Some(thread) = self.selected_thread().filter(|thread| thread.unread || thread.woke) else { return };
        let thread_id = thread.id.clone();
        self.send(Command::MarkSeen { thread_id });
    }

    pub(super) fn remove_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        self.set_thread(None, id);
        self.forget_tabs(id);
        self.forget_side_chat_tab(id);
        if self.selection == Selection::Thread(id.to_string()) {
            self.open_empty_draft(cx);
        }
    }

    pub fn select(&mut self, new: Selection, cx: &mut Context<Self>) {
        if let Selection::Thread(id) = &new
            && let Some(port) = self.opened_elsewhere(id)
        {
            cx.defer(move |cx| crate::windows::bring_forward_port(port, cx));
            return;
        }
        self.set_last_selection(None);
        self.shows_usage = false;
        self.bots.new_bot = None;
        // A chat's settings page goes for the chat picked, as New Bot does.
        self.bots.editing = None;
        self.bots.editing_group = None;
        let reopens = self.selected_thread().is_some() && self.open_thread_id.is_none();
        if new == self.selection && !reopens {
            return;
        }
        self.leave_side_chat(cx);
        self.close_find(cx);
        self.leave_dictation(&ComposerScope::Main, cx);
        if let Some(open) = self.open_thread_id.take() {
            if self.activity.running {
                self.keep_follow_up(&open);
            }
            self.keep_place(open.clone(), None, cx);
            self.thread_media.remove(&open);
            self.send(Command::CloseThread { thread_id: open });
        }
        let left = self.selected_draft().cloned();
        self.set_selection(new.clone());
        self.follow_pages(cx);
        if self.sidebar.revealed_thread_id.as_ref().map(|id| Selection::Thread(id.clone())) != Some(new.clone()) {
            self.sidebar.revealed_thread_id = None;
        }
        self.sidebar.stepped_to = None;
        // A draft that only has a terminal open keeps it, for the next new thread to take up.
        if let Some(left) = left
            && !self.is_sending(&left.id)
            && self.preview(&left).is_none()
            && self.terminals_of(&left.id).is_empty()
        {
            self.remove_draft(&left.id);
        }
        let preview = self.selected_draft().cloned().and_then(|draft| self.preview(&draft));
        self.set_opened_draft_preview(preview);
        self.activity = Activity::default();
        self.context = None;
        self.transcript_is_empty = true;
        self.transcript_is_loading = false;
        self.right_panel.turns.clear();
        self.show_agents(cx);
        self.agents.clear();
        self.draft_version += 1;
        let thread = match &new {
            Selection::Thread(id) => self.threads.get(id).cloned(),
            Selection::Draft(_) => None,
        };
        let Some(thread) = thread else {
            self.transcript.update(cx, |transcript, cx| {
                transcript.begin(None, false, false);
                cx.notify();
            });
            self.show_sending_message(cx);
            self.ensure_draft_project();
            self.read_git(
                true,
                None::<fn(&mut Store, Vec<motile_protocol::wire::ChangedFile>, &mut Context<Store>)>,
                cx,
            );
            self.refresh_composer_models();
            return;
        };
        self.open(&thread, cx);
    }

    /// A draft whose first message is still on its way shows it as it was sent.
    pub(super) fn show_sending_message(&mut self, cx: &mut Context<Self>) {
        let Some(sending) = self.selected_draft().and_then(|draft| self.sending_drafts.get(&draft.id)).cloned() else {
            return;
        };
        self.activity = sending.activity();
        let activity = self.activity.clone();
        let pending = RowModel::pending(sending.text, sending.attachments, None, Vec::new());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_activity(activity);
            transcript.set_pending(Some(pending));
            cx.notify();
        });
        self.transcript_is_empty = false;
    }

    /// Has the core open the thread's transcript, or its agent's, where the transcript leaves it,
    /// unless its rows haven't come.
    pub(crate) fn keep_place(&mut self, thread_id: String, agent_id: Option<String>, cx: &Context<Self>) {
        let transcript = if agent_id.is_some() { &self.agent_transcript } else { &self.transcript }.read(cx);
        if transcript.awaits_rows || transcript.thread_id.as_deref() != Some(&thread_id) {
            return;
        }
        let at = transcript.place_to_keep();
        self.send(Command::KeepPlace { thread_id, agent_id, at });
    }

    fn open(&mut self, thread: &ThreadInfo, cx: &mut Context<Self>) {
        self.open_thread_id = Some(thread.id.clone());
        // What the cached thread says, so Stop and the monitoring strip show at once.
        self.activity = Activity {
            running: thread.running,
            monitoring: thread.monitoring,
            out_of_reach: thread.out_of_reach,
            ..Activity::default()
        };
        let id = thread.id.clone();
        self.transcript.update(cx, |transcript, cx| {
            transcript.begin(Some(id.clone()), false, true);
            cx.notify();
        });
        // Until the thread's rows arrive it shows what was shown before, never a chat's welcome,
        // which would flash over them.
        self.transcript_is_empty = false;
        let then = move |store: &mut Store, result: Reply, cx: &mut Context<Store>| {
            if result.is_ok() || store.transcript.read(cx).thread_id.as_deref() != Some(&id) {
                return;
            }
            store.transcript.update(cx, |transcript, cx| {
                transcript.drop_kept_rows(true);
                cx.notify();
            });
            store.show_what_loaded(cx);
        };
        self.open_thread_showing(thread.server_id.clone(), thread.id.clone(), then, cx);
        self.show_loading_later(thread.id.clone(), cx);
        self.send(Command::MarkSeen { thread_id: thread.id.clone() });
        self.forget_alerts_of(&thread.id, cx);
        self.read_git(true, None::<fn(&mut Store, Vec<motile_protocol::wire::ChangedFile>, &mut Context<Store>)>, cx);
        self.show_outbox_message(cx);
    }

    fn show_loading_later(&self, thread_id: String, cx: &mut Context<Self>) {
        cx.spawn(async move |store, cx| {
            cx.background_executor().timer(super::KEEPS_ROWS_FOR).await;
            let _ = store.update(cx, |store, cx| {
                let transcript = store.transcript.read(cx);
                if transcript.thread_id.as_deref() != Some(&thread_id) || !transcript.is_loading() {
                    return;
                }
                store.transcript.update(cx, |transcript, cx| {
                    transcript.drop_kept_rows(false);
                    cx.notify();
                });
                store.transcript_is_loading = true;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn show_what_loaded(&mut self, cx: &Context<Self>) {
        let transcript = self.transcript.read(cx);
        self.transcript_is_empty = transcript.is_empty();
        self.transcript_is_loading &= transcript.is_loading();
    }

    /// What the toolbar button and ⌘N do: with one project there is nothing to pick and the draft
    /// opens at once, without one it starts without a project, and with more the panel asks which.
    pub fn new_thread(&mut self, cx: &mut Context<Self>) {
        let picked: Vec<&Project> =
            self.pickable_projects().into_iter().filter(|project| !project.no_project).collect();
        if picked.len() > 1 {
            return self.open_panel(PanelPage::Projects);
        }
        let first = picked.first().copied().or_else(|| self.preferred_copy(Project::NO_PROJECT_KEY));
        let first = first.map(|project| project.id.clone());
        self.start_new_thread(first, cx);
    }

    /// Opens a draft of a new thread that goes on from the open thread, whose server was removed,
    /// in its project on a server that has it, or else in "No project".
    pub fn continue_on_another_server(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread().filter(|thread| self.is_removed(&thread.server_id)) else { return };
        let from = Continuation {
            origin: thread.server_id.clone(),
            thread_id: thread.id.clone(),
            title: thread.title.clone(),
        };
        let project = self
            .project(Some(&thread.project_id))
            .and_then(|project| self.continuation(project))
            .or_else(|| self.preferred_copy(Project::NO_PROJECT_KEY));
        let project_id = project.map(|project| project.id.clone());
        self.start_new_thread(project_id, cx);
        self.update_draft(|draft| draft.from = Some(from));
        self.composer_focus += 1;
    }

    /// The removed server's project on a server that has it: the same repository, or else a folder
    /// of the same name, for an older copy that doesn't say its repository.
    fn continuation(&self, project: &Project) -> Option<&Project> {
        if let Some(copy) = self.preferred_copy(&project.key) {
            return Some(copy);
        }
        let named =
            self.projects.iter().find(|other| !self.is_removed(&other.server_id) && other.name == project.name)?;
        self.preferred_copy(&named.key)
    }

    /// The open draft no longer goes on from a removed server's thread.
    pub fn drop_continuation(&mut self) {
        self.update_draft(|draft| draft.from = None);
    }

    /// Opens an empty draft. The one that was open stays in the sidebar if something was written
    /// in it.
    pub fn start_new_thread(&mut self, project_id: Option<String>, cx: &mut Context<Self>) {
        self.open_empty_draft(cx);
        if let Some(project_id) = project_id {
            self.set_new_thread_project(Some(project_id), cx);
        }
    }

    /// Opens a new thread with the question in its composer, for an agent to look into.
    pub fn start_new_thread_asking(&mut self, question: String, cx: &mut Context<Self>) {
        self.open_empty_draft(cx);
        self.set_draft(&ComposerScope::Main, question);
        self.draft_version += 1;
        self.focus_composer(&ComposerScope::Main);
    }

    /// Where the app goes when what was open is gone.
    pub(crate) fn open_empty_draft(&mut self, cx: &mut Context<Self>) {
        let draft = self.empty_draft();
        self.select(Selection::Draft(draft.id), cx);
    }

    pub fn set_new_thread_project(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.move_draft(id);
        self.upload_to_composer_server();
        self.read_git(true, None::<fn(&mut Store, Vec<motile_protocol::wire::ChangedFile>, &mut Context<Store>)>, cx);
    }

    pub fn discard(&mut self, draft: &ThreadDraft, cx: &mut Context<Self>) {
        if self.is_sending(&draft.id) {
            return;
        }
        let Some(at) = self.thread_drafts.iter().position(|kept| kept.id == draft.id) else { return };
        let was_open = self.selection == Selection::Draft(draft.id.clone());
        let draft = self.thread_drafts.remove(at);
        self.save_thread_drafts();
        let kind = UndoKind::Discard { draft: Box::new(draft), at, was_open };
        let notice = UndoNotice { kind, thread_ids: Vec::new(), text: "Discarded".to_string() };
        self.show_undo(notice, UNDO_FOR, cx);
        if !was_open {
            return;
        }
        let next = self.thread_drafts.iter().rev().find(|draft| !self.is_sending(&draft.id)).cloned();
        if let Some(next) = next {
            return self.select(Selection::Draft(next.id), cx);
        }
        let next = self.listed_threads().next().map(|thread| thread.id.clone());
        if let Some(next) = next {
            return self.select(Selection::Thread(next), cx);
        }
        self.open_empty_draft(cx);
    }

    /// What to open once the core has the message of the open thread or draft, worked out before it
    /// is sent: sending can move the thread in the sidebar.
    fn going_on(&self, next: AfterSending) -> Option<GoingOn> {
        if next == AfterSending::Stay {
            return None;
        }
        let open = self.selected_thread();
        let project = self.composer_project(&ComposerScope::Main).filter(|_| !open.is_some_and(ThreadInfo::is_chat));
        let following = match open {
            Some(open) if next == AfterSending::NextThread => following(&open.id, &self.next_threads()),
            _ => Vec::new(),
        };
        Some(GoingOn {
            following,
            project_id: project.and_then(|project| self.preferred_copy(&project.key)).map(|project| project.id.clone()),
            sent: self.selected_draft().cloned(),
        })
    }

    fn go_on_to(&mut self, next: GoingOn, cx: &mut Context<Self>) {
        let awake = |id: &&String| self.threads.get(*id).is_some_and(ThreadInfo::is_awake);
        if let Some(id) = next.following.iter().find(awake).cloned() {
            return self.select(Selection::Thread(id), cx);
        }
        self.start_new_thread(next.project_id, cx);
        let Some(sent) = next.sent else { return };
        self.start_like(&sent, cx);
        if self.open_toast().is_some_and(|toast| toast.failed || toast.pending) {
            return;
        }
        let started = Toast { thread_id: Some(sent.id), ..Toast::new("Started in the background".to_string(), None) };
        self.show_toast_for(started, Duration::from_secs(5), cx);
    }

    /// Has the open draft start in a worktree as `sent` did, from the same branch.
    fn start_like(&mut self, sent: &ThreadDraft, cx: &mut Context<Self>) {
        let Some(draft) = self.selected_draft() else { return };
        let base = if draft.project_id == sent.project_id { sent.base.clone() } else { draft.base.clone() };
        if draft.worktree == sent.worktree && draft.base == base {
            return;
        }
        self.update_draft(|draft| {
            draft.worktree = sent.worktree;
            draft.base = base;
        });
        self.read_git(true, None::<fn(&mut Store, Vec<motile_protocol::wire::ChangedFile>, &mut Context<Store>)>, cx);
    }

    /// Opens the thread the toast says started, or the draft it is still sent from.
    pub fn open_toast_thread(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.toast.as_ref().and_then(|toast| toast.thread_id.clone()) else { return };
        self.clear_toast();
        if self.threads.contains_key(&id) {
            return self.select(Selection::Thread(id), cx);
        }
        if self.thread_drafts.iter().any(|draft| draft.id == id) {
            self.select(Selection::Draft(id), cx);
        }
    }

    /// Sends what the open thread's or draft's composer holds. Once the core has it, the app goes
    /// on to `next`.
    pub(super) fn send_in_thread(&mut self, alternate: bool, next: AfterSending, cx: &mut Context<Self>) {
        let main = ComposerScope::Main;
        if let Some(asking) = self.asking(&main).cloned() {
            return self.go_on(&asking);
        }
        if !self.can_send(&main) {
            return;
        }
        let written = self.draft(&main);
        let text = written.trim().to_string();
        let shown = self.shown_chips(&text, &written).unwrap_or_default();
        let attached = self.attachments(&main);
        let key = self.draft_key();
        let paths: Vec<String> = attached.iter().filter_map(|attachment| attachment.path.clone()).collect();
        let existing = self.selected_thread().cloned();
        // Another model can't join the turn that runs.
        let switches_to = existing.as_ref().and_then(|thread| thread.switches_to().cloned());
        let steers = existing.is_some() && self.steers() != alternate && switches_to.is_none();
        let asks_on_the_side = self.asks_on_the_side(&text);
        let forks = existing.as_ref().is_some_and(|thread| self.asks_to_fork(thread, &text));
        let command = if let Some(thread) = &existing {
            Command::Send {
                server_id: thread.server_id.clone(),
                thread_id: Some(thread.id.clone()),
                new_thread: None,
                text: text.clone(),
                attachments: paths,
                now: steers,
                shown: shown_value(&attached),
                side_chat_of: None,
            }
        } else {
            let draft = self.selected_draft().cloned();
            let project = draft.as_ref().and_then(|draft| self.project(draft.project_id.as_deref()).cloned());
            let (Some(draft), Some(project), Some(model)) = (draft, project, self.composer_model(&main)) else {
                self.fail(
                    "No provider is installed. Install Claude Code, Codex, Antigravity or OpenCode on your server and try again.",
                );
                return;
            };
            let worktree = if self.draft_uses_worktree() {
                self.draft_base().map(|base| NewWorktree { base, branch: None })
            } else {
                None
            };
            let account = self.composer_account(&main).map(|account| account.id);
            let new_thread = NewThread {
                id: Some(draft.id.clone()),
                project_id: project.id.clone(),
                agent: model.agent,
                agent_account: account,
                model: Some(self.composer_context(&main).map_or(model.id.clone(), |context| context.model)),
                effort: self.composer_effort(&main),
                access: draft.access,
                worktree,
                from: draft
                    .from
                    .as_ref()
                    .map(|from| CopiedThread { origin: from.origin.clone(), thread_id: from.thread_id.clone() }),
                side_chat_of: None,
                server_group: self.draft_server_group().map(|group| group.id.clone()),
            };
            let command = Command::Send {
                server_id: project.server_id.clone(),
                thread_id: None,
                new_thread: Some(new_thread),
                text: text.clone(),
                attachments: paths.clone(),
                now: false,
                shown: shown_value(&attached),
                side_chat_of: None,
            };
            let sending = SendingDraft {
                text: text.clone(),
                attachments: attached.iter().map(Attachment::attached).collect(),
                started_at: now(),
                server_id: project.server_id.clone(),
                paths,
            };
            self.activity = sending.activity();
            let activity = self.activity.clone();
            self.sending_drafts.insert(draft.id.clone(), sending);
            if self.working_shelf() {
                self.sidebar.revealed_thread_id = Some(draft.id.clone());
            }
            self.transcript.update(cx, |transcript, cx| {
                transcript.set_activity(activity);
                cx.notify();
            });
            command
        };
        let going_on = self.going_on(next);
        self.set_draft(&main, String::new());
        self.draft_version += 1;
        self.attachments_by_key.remove(&key);
        self.drop_empty_follow_ups();
        if asks_on_the_side {
            let question = motile_core::skills::side_question(&text).unwrap_or_default().to_string();
            return self.ask_on_the_side(command, key, text, question, attached);
        }
        if forks {
            return self.send_fork(command, key, text, attached);
        }
        // The server queues what is sent while the agent works, unless the message steers it.
        let queued = existing.is_some() && self.activity.running && !steers;
        // Otherwise the message starts the agent, which shows at work under it at once, as it will
        // once the server has the message, so that the line doesn't push the message up then.
        let starting = (existing.is_some() && !self.activity.running && !self.activity.out_of_reach)
            .then(|| Activity { running: true, started_at: Some(now()), ..self.activity.clone() });
        if let Some(starting) = &starting {
            self.activity = starting.clone();
            self.started_by_sending = Some(starting.clone());
        }
        let files = attached.iter().map(Attachment::attached).collect();
        let pending = RowModel::pending(text.clone(), files, queued.then_some(switches_to), shown);
        self.transcript.update(cx, |transcript, cx| {
            if let Some(starting) = starting {
                transcript.set_activity(starting);
            }
            transcript.set_pending(Some(pending));
            cx.notify();
        });
        self.transcript_is_empty = false;
        if existing.is_none() {
            self.ask(command, move |store, result, cx| {
                let Err(error) = result else { return store.sent_from(&key, going_on, cx) };
                let files = store.sending_drafts.get(&key).map(|sending| sending.paths.clone()).unwrap_or_default();
                store.put_text_back(&key, &text, &files);
                store.unsend(&key, cx);
                store.fail(error);
            });
            return;
        }

        // The core keeps the message until its server has it, so only a server it doesn't know
        // refuses it here.
        self.ask(command, move |store, result, cx| {
            let Err(error) = result else { return store.sent_from(&key, going_on, cx) };
            // The message goes back to where it was written, wherever the app is now.
            store.set_text(text, &key);
            store.draft_version += 1;
            if !attached.is_empty() {
                store.attachments_by_key.insert(key.clone(), attached);
            }
            store.fail(error);
            if store.draft_key() != key {
                return;
            }
            store.stop_started_by_sending();
            let activity = store.activity.clone();
            let is_empty = store.transcript.update(cx, |transcript, cx| {
                transcript.set_pending(None);
                transcript.set_activity(activity);
                cx.notify();
                transcript.is_empty()
            });
            store.transcript_is_empty = is_empty;
        });
    }

    /// The core has the message written under `key`: the app goes on, unless it left already.
    fn sent_from(&mut self, key: &str, going_on: Option<GoingOn>, cx: &mut Context<Self>) {
        let Some(next) = going_on.filter(|_| self.draft_key() == key) else { return };
        self.go_on_to(next, cx);
        cx.notify();
    }

    /// Starts a side chat of the open thread with what is written, and the files attached.
    pub fn send_as_side_chat(&mut self) {
        let main = ComposerScope::Main;
        if self.asking(&main).is_some() || !self.can_send(&main) || !self.starts_side_chats() {
            return;
        }
        let Some(thread) = self.selected_thread().cloned() else { return };
        let text = self.draft(&main).trim().to_string();
        let attached = self.attachments(&main);
        let key = self.draft_key();
        let command = Command::Send {
            server_id: thread.server_id.clone(),
            thread_id: None,
            new_thread: None,
            text: text.clone(),
            attachments: attached.iter().filter_map(|attachment| attachment.path.clone()).collect(),
            now: false,
            shown: shown_value(&attached),
            side_chat_of: Some(thread.id.clone()),
        };
        self.set_draft(&main, String::new());
        self.draft_version += 1;
        self.attachments_by_key.remove(&key);
        self.ask_on_the_side(command, key, text.clone(), text, attached);
    }

    /// Starts the side chat the command asks for, and shows it beside the thread with its question.
    fn ask_on_the_side(
        &mut self,
        command: Command,
        key: String,
        text: String,
        question: String,
        attached: Vec<Attachment>,
    ) {
        self.ask(command, move |store, result, cx| {
            let error = match result {
                Ok(answer) => return store.open_started_side_chat(&answer, &question, cx),
                Err(error) => error,
            };
            store.set_text(text, &key);
            store.draft_version += 1;
            if !attached.is_empty() {
                store.attachments_by_key.insert(key, attached);
            }
            store.fail(error);
        });
    }

    /// Takes in the core's outbox: the drafts whose first message is on its way, the drafts kept
    /// for them after a restart, and the errors of the messages that haven't reached their servers.
    pub(super) fn apply_outbox(&mut self, messages: Vec<Outgoing>, cx: &mut Context<Self>) {
        for message in &messages {
            if let Some(error) = &message.error
                && self.told_outbox_errors.get(&message.id) != Some(error)
            {
                self.told_outbox_errors.insert(message.id.clone(), error.clone());
                self.error_message = Some(error.clone());
            }
            let Some(new_thread) = message.new_thread.as_ref().filter(|new_thread| new_thread.side_chat_of.is_none())
            else {
                continue;
            };
            if !self.thread_drafts.iter().any(|draft| draft.id == message.thread_id) {
                self.thread_drafts.push(ThreadDraft::of(&message.thread_id, new_thread));
                let saved: Vec<ThreadDraft> = self.prefs.get("threadDrafts").unwrap_or_default();
                if !saved.iter().any(|draft| draft.id == message.thread_id) {
                    self.own_drafts.insert(message.thread_id.clone());
                }
                self.save_thread_drafts();
            }
            self.sending_drafts.entry(message.thread_id.clone()).or_insert_with(|| SendingDraft::of(message));
        }
        self.told_outbox_errors.retain(|id, _| messages.iter().any(|message| &message.id == id));
        self.outbox = messages;
        if !self.transcript.read(cx).has_pending() {
            self.show_sending_message(cx);
        }
        self.show_outbox_message(cx);
    }

    /// Shows the open thread's message that is still in the outbox, as after a restart, unless
    /// the transcript shows it already.
    pub(super) fn show_outbox_message(&mut self, cx: &mut Context<Self>) {
        let Selection::Thread(thread_id) = &self.selection else { return };
        let outgoing =
            self.outbox.iter().rev().find(|message| &message.thread_id == thread_id && message.new_thread.is_none());
        let Some(message) = outgoing else { return };
        let transcript = self.transcript.read(cx);
        let shown = transcript.has_pending() || transcript.rows.iter().any(|row| row.row.item == message.id);
        if shown || transcript.thread_id.as_deref() != Some(thread_id) {
            return;
        }
        let pending = RowModel::pending(message.text.clone(), shown_files(&message.shown), None, Vec::new());
        self.transcript.update(cx, |transcript, cx| {
            transcript.set_pending(Some(pending));
            cx.notify();
        });
        self.transcript_is_empty = false;
    }

    /// A message the core won't send goes back to where it was written, and says why.
    pub(super) fn unsent(&mut self, message: Outgoing, error: String, cx: &mut Context<Self>) {
        self.error_message = Some(error);
        // Every window hears of it, and one of them writes it back.
        if crate::windows::first_to_put_back(&message.id, cx) {
            self.put_text_back(&message.thread_id, &message.text, &message.attachments);
        }
        let side_chat = message.new_thread.as_ref().is_some_and(|new_thread| new_thread.side_chat_of.is_some());
        if side_chat || self.side_chat.as_ref().is_some_and(|side_chat| side_chat.thread_id == message.thread_id) {
            return self.unsent_side_chat(&message, cx);
        }
        if message.new_thread.is_some() {
            self.sending_drafts.entry(message.thread_id.clone()).or_insert_with(|| SendingDraft::of(&message));
            return self.unsend(&message.thread_id, cx);
        }
        let key = message.thread_id.clone();
        self.put_back(&key, &SendingDraft::of(&message));
        if self.draft_key() != key {
            return;
        }
        self.stop_started_by_sending();
        let activity = self.activity.clone();
        let is_empty = self.transcript.update(cx, |transcript, cx| {
            transcript.set_pending(None);
            transcript.set_activity(activity);
            cx.notify();
            transcript.is_empty()
        });
        self.transcript_is_empty = is_empty;
    }

    /// The agent shown at work since a message was sent to it rests again, as the message is back
    /// in its composer, unless its server said how it is since.
    fn stop_started_by_sending(&mut self) {
        let Some(started) = self.started_by_sending.take() else { return };
        if self.activity == started {
            self.activity.running = false;
            self.activity.started_at = None;
        }
    }

    /// Puts a message's text back under `key`, before what was written there since, whose marks
    /// count on from the message's `files`, which go back before the ones attached since.
    pub(super) fn put_text_back(&mut self, key: &str, text: &str, files: &[String]) {
        let written = attachment_marks::after(self.text(key).trim(), &self.attachment_names(key), files);
        let text = if written.is_empty() { text.to_string() } else { format!("{text}\n\n{written}") };
        self.set_text(text, key);
    }

    /// Shows a message that is back in the composer of `key`, with its attachments.
    pub(super) fn put_back(&mut self, key: &str, message: &SendingDraft) {
        self.draft_version += 1;
        let mut back: Vec<Attachment> = message
            .paths
            .iter()
            .zip(message.attachments.iter().map(Some).chain(std::iter::repeat(None)))
            .map(|(path, shown)| Attachment::from_server(path, shown, &message.server_id))
            .collect();
        back.extend(self.attachments_by_key.remove(key).unwrap_or_default());
        if !back.is_empty() {
            self.attachments_by_key.insert(key.to_string(), back);
        }
    }

    /// Shows a draft's first message back in its composer, with its attachments.
    fn unsend(&mut self, draft_id: &str, cx: &mut Context<Self>) {
        let Some(sending) = self.sending_drafts.remove(draft_id) else { return };
        self.put_back(draft_id, &sending);
        if self.draft_key() != draft_id {
            return;
        }
        self.activity = Activity::default();
        let is_empty = self.transcript.update(cx, |transcript, cx| {
            transcript.set_pending(None);
            transcript.set_activity(Activity::default());
            cx.notify();
            transcript.is_empty()
        });
        self.transcript_is_empty = is_empty;
    }

    /// Replaces the drafts whose threads the client now has with them.
    pub(super) fn open_arrived_threads(&mut self, cx: &mut Context<Self>) {
        let drafts: Vec<String> = self.thread_drafts.iter().map(|draft| draft.id.clone()).collect();
        for draft_id in drafts {
            let awaited = self.awaited_threads.iter().find(|(_, draft)| **draft == draft_id).map(|(id, _)| id.clone());
            let thread_id = if self.threads.contains_key(&draft_id) {
                draft_id.clone()
            } else {
                match awaited.filter(|id| self.threads.contains_key(id)) {
                    Some(id) => id,
                    None => continue,
                }
            };
            self.awaited_threads.remove(&thread_id);
            let server_id = self.threads[&thread_id].server_id.clone();
            self.open_new_thread(thread_id, server_id, draft_id, cx);
        }
    }

    /// Replaces a draft with the thread its first message started. What was written or attached
    /// in the meantime stays in the composer, which is the thread's now. If the draft is still
    /// open, the thread opens in its place with the message kept on screen.
    fn open_new_thread(&mut self, id: String, server_id: String, draft_id: String, cx: &mut Context<Self>) {
        let was_open = self.selection == Selection::Draft(draft_id.clone());
        self.sending_drafts.remove(&draft_id);
        self.thread_drafts.retain(|draft| draft.id != draft_id);
        self.save_thread_drafts();
        if id != draft_id {
            let written = self.text(&draft_id);
            if !written.is_empty() {
                self.set_text(written, &id);
                self.set_text(String::new(), &draft_id);
            }
            if let Some(attachments) = self.attachments_by_key.remove(&draft_id) {
                self.attachments_by_key.insert(id.clone(), attachments);
            }
            self.move_tabs(&draft_id, &id);
        }
        if !was_open {
            return;
        }
        self.set_selection(Selection::Thread(id.clone()));
        self.open_thread_id = Some(id.clone());
        let adopted = id.clone();
        self.transcript.update(cx, |transcript, _| transcript.adopt(adopted));
        self.send(Command::OpenThread { server_id, thread_id: id.clone() });
        self.send(Command::MarkSeen { thread_id: id });
    }

    /// The open thread, unless it is a removed server's, which nothing can be asked of.
    pub fn changeable_thread(&self) -> Option<&ThreadInfo> {
        self.selected_thread().filter(|thread| !self.on_removed_server(thread) && !thread.deleting)
    }

    pub fn stop_thread(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread() else { return };
        let id = thread.id.clone();
        self.stop_thread_id(&id, cx);
    }

    /// Stops the thread's agent, and the agents it started, asking first while those work.
    pub fn stop_thread_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.threads.get(id).filter(|thread| !self.on_removed_server(thread)) else { return };
        let Some(question) = thread.children.as_ref().and_then(|children| children.stop_question.clone()) else {
            return self.stop_now(id);
        };
        self.stopping = Some(StopQuestion { thread_id: id.to_string(), question });
        cx.notify();
    }

    pub fn stop_now(&mut self, id: &str) {
        let Some(thread) = self.threads.get(id).filter(|thread| !self.on_removed_server(thread)) else { return };
        let (server_id, thread_id) = (thread.server_id.clone(), thread.id.clone());
        self.request(&server_id, Request::Stop { thread_id });
    }

    /// Opens the thread an agent the open thread's agent started works in, or the one whose agent
    /// started it.
    pub fn open_started_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.threads.contains_key(id) {
            return;
        }
        // The agents stay in view on the way between a thread and the agents it started.
        let shows_agents = self.right_panel.is_open && self.panel_tabs().active == Some(PanelTab::Agents);
        self.select(Selection::Thread(id.to_string()), cx);
        if shows_agents {
            self.open_tab(PanelTab::Agents);
        }
    }

    /// Allows or refuses a tool call the agent waits with. `answers` is what was chosen, by
    /// question, when the call asks questions.
    pub fn answer(&mut self, approval_id: &str, allow: bool, answers: HashMap<String, String>) {
        let Some((server_id, thread_id)) = self.asked_in(approval_id) else { return };
        self.request(&server_id, Request::Answer { thread_id, approval_id: approval_id.to_string(), allow, answers });
        self.question_answers.remove(approval_id);
    }

    /// Gives the agent of the thread a queued message now, in the turn that runs.
    pub fn send_now(&mut self, thread_id: &str, message_id: &str) {
        let Some(thread) = self.threads.get(thread_id).filter(|thread| !self.on_removed_server(thread)) else {
            return;
        };
        let (server_id, thread_id) = (thread.server_id.clone(), thread.id.clone());
        self.request(&server_id, Request::SendQueued { thread_id, message_id: message_id.to_string() });
    }

    /// Takes a queued message back into the composer of its thread, after what is written there.
    pub fn take_back(&mut self, thread_id: &str, message_id: &str) {
        let Some(thread) = self.threads.get(thread_id).filter(|thread| !self.on_removed_server(thread)).cloned() else {
            return;
        };
        let side_chat = self.side_chat.as_ref().filter(|side_chat| side_chat.thread_id == thread_id);
        let queued = side_chat.map_or(&self.activity.queued, |side_chat| &side_chat.activity.queued);
        let Some(message) = queued.iter().find(|queued| queued.id == message_id).cloned() else { return };
        let key = thread.id.clone();
        let request = Request::CancelQueued { thread_id: thread.id.clone(), message_id: message_id.to_string() };
        let server_id = thread.server_id.clone();
        self.request_then(&server_id, request, move |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
                return;
            }
            let text = attachment_marks::after(&message.text, &message.attachments, &store.attachment_names(&key));
            let written: Vec<String> = [store.text(&key), text].into_iter().filter(|text| !text.is_empty()).collect();
            store.set_text(written.join("\n\n"), &key);
            let back: Vec<Attachment> = message
                .attachments
                .iter()
                .map(|path| {
                    let shown = message.media.iter().find(|media| &media.src == path && !media.file).map(|media| {
                        AttachedFile {
                            name: String::new(),
                            media: Some(media.id.clone()),
                            video: media.video,
                            poster: media.poster.clone(),
                            ..AttachedFile::default()
                        }
                    });
                    Attachment::from_server(path, shown.as_ref(), &thread.server_id)
                })
                .collect();
            let mut attached = store.attachments_by_key.get(&key).cloned().unwrap_or_default();
            attached.extend(back);
            if attached.is_empty() {
                store.attachments_by_key.remove(&key);
            } else {
                store.attachments_by_key.insert(key.clone(), attached);
            }
            if let (Some(settings), Some(thread)) = (message.runs_with, store.threads.get(&key).cloned()) {
                store.pick_settings(&ComposerScope::Main, &thread, settings);
            }
            if let Some(side_chat) = store.side_chat.as_mut().filter(|side_chat| side_chat.thread_id == key) {
                side_chat.version += 1;
                side_chat.focus += 1;
                return;
            }
            store.draft_version += 1;
            store.composer_focus += 1;
        });
    }

    pub fn rename(&mut self, thread_id: &str, title: &str) {
        let title = title.trim().to_string();
        let Some(thread) = self.threads.get(thread_id).cloned() else { return };
        if title.is_empty() || title == thread.title {
            return;
        }
        let change = ThreadChange { title: Some(title.clone()), ..Default::default() };
        self.update_thread(&thread, change, |thread| thread.thread.title = title);
    }

    /// Hides the thread at once, and deletes it on its server once the offer to undo it goes.
    pub fn delete(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.threads.get(thread_id).cloned() else { return };
        if self.deletions.contains_key(thread_id) {
            return;
        }
        // The offer this one replaces sends its deletions, which this one's must not join.
        self.end_undo();
        let was_open = self.selection == Selection::Thread(thread.id.clone());
        self.leave(std::slice::from_ref(&thread), cx);
        self.set_thread(None, thread_id);
        self.deletions.insert(thread.id.clone(), thread.server_id.clone());
        self.save_deletions();
        self.deleted_threads.insert(thread.id.clone(), thread);
        let kind = UndoKind::Delete { was_open };
        let notice = UndoNotice { kind, thread_ids: vec![thread_id.to_string()], text: "Deleted".to_string() };
        self.show_undo(notice, UNDO_FOR, cx);
    }

    /// Deletes the threads, bots and group chats whose offer to undo it has gone on their servers,
    /// once they are connected.
    pub(super) fn send_deletions(&mut self) {
        let threads = self.deletions.clone();
        self.send_pending(threads, |thread_id| Request::Delete { thread_id }, Self::restore_deleted);
        let bots = self.bots.deletions.clone();
        self.send_pending(bots, |bot_id| Request::DeleteBot { bot_id }, Self::restore_deleted_bot);
        let groups = self.bots.group_deletions.clone();
        self.send_pending(groups, |group_id| Request::DeleteGroup { group_id }, Self::restore_deleted_group);
    }

    fn send_pending(
        &mut self,
        pending: HashMap<String, String>,
        deletion: fn(String) -> Request,
        restore: fn(&mut Self, &str),
    ) {
        let offered = self.offered_deletions();
        for (id, server_id) in pending {
            if offered.contains(&id) || self.sending_deletions.contains(&id) || !self.deletes_now(&server_id) {
                continue;
            }
            self.sending_deletions.insert(id.clone());
            self.request_then(&server_id, deletion(id.clone()), move |store, result, _| {
                store.sending_deletions.remove(&id);
                if let Err(error) = result {
                    restore(store, &id);
                    store.fail(error);
                }
            });
        }
    }

    /// Whether a deletion on the server can go now: it is connected, or for a removed server's
    /// thread, one that keeps a copy of it may be.
    fn deletes_now(&self, server_id: &str) -> bool {
        if self.is_removed(server_id) {
            return self.live_servers().any(Server::connected);
        }
        self.server(Some(server_id)).is_some_and(Server::connected)
    }

    fn offered_deletions(&self) -> Vec<String> {
        match &self.undo {
            Some(UndoNotice { kind: UndoKind::Delete { .. }, thread_ids, .. }) => thread_ids.clone(),
            Some(UndoNotice {
                kind: UndoKind::DeleteBot { bot_id: id, .. } | UndoKind::DeleteGroup { group_id: id, .. },
                ..
            }) => vec![id.clone()],
            _ => Vec::new(),
        }
    }

    fn restore_deleted(&mut self, id: &str) {
        self.drop_deletion(id);
        let Some(thread) = self.deleted_threads.remove(id) else { return };
        self.set_thread(Some(thread), id);
    }

    pub(super) fn drop_deletion(&mut self, id: &str) {
        if self.deletions.remove(id).is_some() {
            self.save_deletions();
        }
    }

    pub(super) fn save_deletions(&mut self) {
        let deletions = self.deletions.clone();
        self.prefs.set("deletions", deletions);
    }

    /// Has the thread or the draft work with `model` under `account`. A thread that moves to an
    /// account without its session goes on in a new one, which is told what was said.
    /// The model's context window stays the one the composer had where the model offers it.
    pub fn set_model(&mut self, scope: &ComposerScope, model: &ModelInfo, account: &AgentAccount) {
        let label = self.composer_context(scope).map(|context| context.label);
        let same = model.contexts.iter().find(|context| Some(&context.label) == label.as_ref());
        let id = same.or_else(|| model.context(None)).map_or(model.id.clone(), |context| context.model.clone());
        let Some(thread) = self.composer_thread(scope).cloned() else {
            let account = account.id.clone();
            self.update_draft(|draft| {
                draft.model = Some(id);
                draft.agent_account = Some(account);
            });
            return;
        };
        let effort = thread.next().effort.filter(|effort| model.efforts.contains(effort));
        let settings = RunSettings { agent: model.agent, agent_account: account.id.clone(), model: Some(id), effort };
        self.pick_settings(scope, &thread, settings);
    }

    /// Has the user's next message to the thread run with `settings`: until it is sent, the thread
    /// goes on as it was. A side chat that hasn't started starts with them.
    fn pick_settings(&mut self, scope: &ComposerScope, thread: &ThreadInfo, settings: RunSettings) {
        if !self.threads.contains_key(&thread.id) {
            let side_chat = self.side_chat.as_mut().filter(|side_chat| side_chat.scope() == *scope);
            let Some(side_chat) = side_chat else { return };
            let starts = &mut side_chat.settings.thread;
            (starts.agent, starts.agent_account) = (settings.agent, settings.agent_account);
            (starts.model, starts.effort) = (settings.model, settings.effort);
            return;
        }
        if self.on_removed_server(thread) {
            return;
        }
        let switches_to = thread.switches_to().cloned();
        let differs = settings != thread.run_settings();
        let mut picked = thread.clone();
        picked.pick = differs.then(|| Pick { settings: settings.clone(), switches_to });
        self.set_thread(Some(picked), &thread.id);
        let (server_id, thread_id, before) = (thread.server_id.clone(), thread.id.clone(), thread.clone());
        self.ask(Command::PickSettings { server_id, thread_id, settings }, move |store, result, _| {
            let Err(error) = result else { return };
            let id = before.id.clone();
            store.set_thread(Some(before), &id);
            store.fail(error);
        });
    }

    /// Has the thread or the draft run its model with the context window.
    pub fn set_context(&mut self, scope: &ComposerScope, context: &ModelContext) {
        let id = context.model.clone();
        let Some(thread) = self.composer_thread(scope).cloned() else {
            self.update_draft(|draft| draft.model = Some(id));
            return;
        };
        self.pick_settings(scope, &thread, RunSettings { model: Some(id), ..thread.next() });
    }

    pub fn set_effort(&mut self, scope: &ComposerScope, effort: &str) {
        let effort = effort.to_string();
        let Some(thread) = self.composer_thread(scope).cloned() else {
            self.update_draft(|draft| draft.effort = Some(effort));
            return;
        };
        let effort = Some(effort).filter(|effort| !effort.is_empty());
        self.pick_settings(scope, &thread, RunSettings { effort, ..thread.next() });
    }

    pub fn set_access(&mut self, scope: &ComposerScope, access: Access) {
        let Some(thread) = self.composer_thread(scope).cloned() else {
            self.update_draft(|draft| draft.access = access);
            return;
        };
        let change = ThreadChange { access: Some(access), ..Default::default() };
        self.update_composer_thread(scope, &thread, change, |thread| thread.thread.access = access);
    }

    /// Changes the composer's thread. A side chat that hasn't started keeps the change until its
    /// first message.
    fn update_composer_thread(
        &mut self,
        scope: &ComposerScope,
        thread: &ThreadInfo,
        change: ThreadChange,
        locally: impl FnOnce(&mut ThreadInfo),
    ) {
        if self.threads.contains_key(&thread.id) {
            return self.update_thread(thread, change, locally);
        }
        if let Some(side_chat) = self.side_chat.as_mut().filter(|side_chat| side_chat.scope() == *scope) {
            locally(&mut side_chat.settings);
        }
    }

    /// Has the agent of the open thread go on with what it was doing when it was interrupted.
    pub fn continue_thread(&mut self) {
        let Some(thread) = self.changeable_thread() else { return };
        let (server_id, thread_id) = (thread.server_id.clone(), thread.id.clone());
        self.request(&server_id, Request::Continue { thread_id, runs_with: None });
    }

    /// Whether the open thread goes on by itself once its usage limit resets.
    pub fn set_continues(&mut self, on: bool) {
        let Some(thread) = self.selected_thread().cloned() else { return };
        let Some(Interruption::Limit { resets_at, .. }) = thread.interruption else { return };
        let change = ThreadChange { continues: Some(on), ..Default::default() };
        self.update_thread(&thread, change, |thread| {
            thread.thread.interruption = Some(Interruption::Limit { resets_at, continues: on })
        });
    }

    /// The dialogs open on the screen aren't the thread's: it stops showing and waiting on them.
    pub fn dismiss_dialogs(&mut self, thread_id: &str) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let ids: Vec<String> = thread.dialogs.iter().map(|dialog| dialog.id.clone()).collect();
        for id in ids {
            let Some(thread) = self.threads.get(thread_id).cloned() else { return };
            let change = ThreadChange { dismissed_dialog: Some(id.clone()), ..Default::default() };
            self.update_thread(&thread, change, |thread| thread.thread.dialogs.retain(|dialog| dialog.id != id));
        }
    }

    /// Clears the thread's goal, asking first, or puts away one that ended.
    pub fn clear_goal(&mut self, thread_id: &str) {
        let goal = self.threads.get(thread_id).and_then(|thread| thread.goal_shown.as_ref());
        let Some(consequence) = goal.and_then(|goal| goal.consequence) else { return self.clear_goal_now(thread_id) };
        self.clearing_goal = Some(ClearGoalQuestion { thread_id: thread_id.to_string(), consequence });
    }

    /// Stops the agent too, while it works towards the goal.
    pub fn clear_goal_now(&mut self, thread_id: &str) {
        let Some(thread) = self.threads.get(thread_id).cloned() else { return };
        let change = ThreadChange { clear_goal: true, ..Default::default() };
        self.update_thread(&thread, change, |thread| {
            thread.thread.goal = None;
            thread.goal_shown = None;
        });
    }

    /// Archives threads or brings them back. A thread that is working or monitoring can't be
    /// archived.
    pub fn set_archived(&mut self, ids: &[String], archived: bool, cx: &mut Context<Self>) {
        let changed: Vec<ThreadInfo> = ids
            .iter()
            .filter_map(|id| self.threads.get(id))
            .filter(|thread| {
                !thread.is_chat()
                    && thread.is_archived() != archived
                    && !(archived && thread.unfinished())
                    && !self.on_removed_server(thread)
            })
            .cloned()
            .collect();
        if changed.is_empty() {
            return;
        }
        let was_open = changed.iter().any(|thread| self.selection == Selection::Thread(thread.id.clone()));
        if archived {
            self.leave(&changed, cx);
        }
        let now = now();
        for thread in &changed {
            let change = ThreadChange { archived: Some(archived), ..Default::default() };
            self.update_thread(thread, change, |thread| {
                thread.thread.archived_at = archived.then_some(now);
                thread.thread.snoozed_until = None;
                thread.section = if archived { Section::Archived } else { thread.awake_section() };
            });
        }
        if !archived {
            return self.end_undo();
        }
        let text =
            if changed.len() == 1 { "Archived".to_string() } else { format!("Archived {} threads", changed.len()) };
        let thread_ids = changed.iter().map(|thread| thread.id.clone()).collect();
        self.show_undo(UndoNotice { kind: UndoKind::Archive { was_open }, thread_ids, text }, UNDO_FOR, cx);
    }

    /// Snoozes threads until `until`, out of the sidebar's way until then.
    pub fn snooze(&mut self, ids: &[String], until: f64, from_sidebar: bool, cx: &mut Context<Self>) {
        let changed: Vec<ThreadInfo> =
            ids.iter().filter_map(|id| self.threads.get(id)).filter(|thread| self.snoozes(thread)).cloned().collect();
        if changed.is_empty() {
            return;
        }
        if from_sidebar {
            self.leave(&changed, cx);
        }
        for thread in &changed {
            let change = ThreadChange { snoozed_until: Some(until), ..Default::default() };
            self.update_thread(thread, change, |thread| {
                thread.thread.snoozed_until = Some(until);
                thread.thread.archived_at = None;
                thread.section = Section::Snoozed;
            });
        }
        let text =
            if changed.len() == 1 { "Snoozed".to_string() } else { format!("Snoozed {} threads", changed.len()) };
        let thread_ids = changed.iter().map(|thread| thread.id.clone()).collect();
        self.show_undo(UndoNotice { kind: UndoKind::Snooze, thread_ids, text }, UNDO_FOR, cx);
    }

    /// Brings snoozed threads back among the active ones.
    pub fn wake(&mut self, ids: &[String]) {
        let now = now();
        let snoozed: Vec<ThreadInfo> = ids
            .iter()
            .filter_map(|id| self.threads.get(id))
            .filter(|thread| thread.section == Section::Snoozed && !self.on_removed_server(thread))
            .cloned()
            .collect();
        for thread in &snoozed {
            let change = ThreadChange { snoozed_until: Some(0.), ..Default::default() };
            self.update_thread(thread, change, |thread| {
                thread.thread.snoozed_until = None;
                thread.thread.position = now;
                thread.section = thread.awake_section();
            });
        }
    }

    /// Snoozes the open thread until a choice a menu offered, timed from now.
    pub fn snooze_open_thread(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let Some(thread) = self.changeable_thread() else { return };
        let id = thread.id.clone();
        self.snooze_until_choice(&[id], choice, false, cx);
    }

    /// Snoozes threads until a choice a menu offered, timed from now: the menu may have been built long
    /// before, and "In 1 Hour" means an hour from the click.
    pub fn snooze_until_choice(&mut self, ids: &[String], choice: &Choice, from_sidebar: bool, cx: &mut Context<Self>) {
        let Some(until) = choice.until(chrono::Local::now()) else { return };
        self.snooze(ids, until, from_sidebar, cx);
    }

    /// When the snooze menus' days wake, which the settings change.
    pub fn snooze_times(&self) -> Times {
        snooze::times(self.preferences.get(snooze::TIMES).as_ref())
    }

    /// Whether the times are other than Motile's own.
    pub fn snooze_times_changed(&self) -> bool {
        self.snooze_times() != Times::default()
    }

    pub fn change_snooze_times(&mut self, change: impl FnOnce(&mut Times)) {
        let mut times = self.snooze_times();
        change(&mut times);
        self.set_preference(snooze::TIMES, times);
    }

    pub fn reset_snooze_times(&mut self) {
        self.set_preference(snooze::TIMES, serde_json::Value::Null);
    }

    /// What a snooze menu offers now, in the sections it draws, each choice with its title: "In 1 Hour",
    /// "Tomorrow (9:00 AM)", "Next Week (Mon 9:00 AM)".
    pub fn snooze_menu(&self) -> Vec<Vec<(Choice, String)>> {
        let titled = |preset: snooze::Preset| {
            let name = preset.label;
            let title = match preset.shows {
                Shows::Nothing => name,
                Shows::Time => format!("{name} ({})", crate::format::date(preset.until, "jmm", "%H:%M")),
                Shows::Weekday => format!("{name} ({})", crate::format::date(preset.until, "EEEjmm", "%a %H:%M")),
            };
            (preset.choice, title)
        };
        snooze::menu(&self.snooze_times(), chrono::Local::now())
            .into_iter()
            .map(|section| section.into_iter().map(titled).collect())
            .collect()
    }

    pub fn snoozes(&self, thread: &ThreadInfo) -> bool {
        !thread.is_chat()
            && !self.on_removed_server(thread)
            && !thread.deleting
            && self.server(Some(&thread.server_id)).is_some_and(Server::snoozes)
    }

    /// Leaves the open thread when it is put away, for the next bot, active or working thread the
    /// sidebar lists.
    pub(super) fn leave(&mut self, threads: &[ThreadInfo], cx: &mut Context<Self>) {
        let Selection::Thread(open) = self.selection.clone() else { return };
        if !threads.iter().any(|thread| thread.id == open) {
            return;
        }
        let listed: Vec<String> = self.listed_threads().map(|thread| thread.id.clone()).collect();
        let position = listed.iter().position(|id| *id == open).unwrap_or(0);
        let remaining: Vec<&String> =
            listed.iter().filter(|id| !threads.iter().any(|thread| &thread.id == *id)).collect();
        match remaining.get(position.min(remaining.len().saturating_sub(1))) {
            Some(next) => self.select(Selection::Thread((*next).clone()), cx),
            None => self.open_empty_draft(cx),
        }
    }

    pub fn toggle_archived(&mut self, cx: &mut Context<Self>) {
        if self.toggle_chat_asleep(cx) {
            return;
        }
        let Some(thread) = self.changeable_thread() else { return };
        let (id, archived) = (thread.id.clone(), thread.is_archived());
        self.set_archived(&[id], !archived, cx);
    }

    pub(super) fn show_undo(&mut self, notice: UndoNotice, time: Duration, cx: &mut Context<Self>) {
        self.end_undo();
        self.undo = Some(notice);
        self.typed_since_undo = false;
        self.schedule_undo_dismissal(time, cx);
    }

    pub fn perform_undo(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.clear_undo() else { return };
        match notice.kind {
            UndoKind::Archive { was_open } => {
                self.set_archived(&notice.thread_ids, false, cx);
                let reopened = notice.thread_ids.first().filter(|id| was_open && self.threads.contains_key(*id));
                if let Some(id) = reopened {
                    self.select(Selection::Thread(id.clone()), cx);
                }
            }
            UndoKind::Snooze => self.wake(&notice.thread_ids),
            UndoKind::Rest => {
                for chat_id in &notice.thread_ids {
                    if let Some(bot_id) = self.bot_of_chat(chat_id).map(|bot| bot.bot.id.clone()) {
                        self.wake_bot(&bot_id, true);
                    } else if let Some(group_id) = self.group_of_chat(chat_id).map(|group| group.group.id.clone()) {
                        self.wake_group(&group_id, true);
                    }
                }
            }
            UndoKind::Discard { draft, at, was_open } => {
                let id = draft.id.clone();
                self.thread_drafts.insert(at.min(self.thread_drafts.len()), *draft);
                self.save_thread_drafts();
                if was_open {
                    self.select(Selection::Draft(id), cx);
                }
            }
            UndoKind::Delete { was_open } => {
                for id in &notice.thread_ids {
                    self.restore_deleted(id);
                }
                let reopened = notice.thread_ids.first().filter(|id| was_open && self.threads.contains_key(*id));
                if let Some(id) = reopened {
                    self.select(Selection::Thread(id.clone()), cx);
                }
            }
            UndoKind::DeleteBot { bot_id, was_open } => {
                self.restore_deleted_bot(&bot_id);
                let reopened = self.bot(&bot_id).filter(|_| was_open).map(|bot| bot.bot.chat_id.clone());
                if let Some(chat_id) = reopened {
                    self.select(Selection::Thread(chat_id), cx);
                }
            }
            UndoKind::DeleteGroup { group_id, was_open } => {
                self.restore_deleted_group(&group_id);
                let reopened = self.group(&group_id).filter(|_| was_open).map(|group| group.group.chat_id.clone());
                if let Some(chat_id) = reopened {
                    self.select(Selection::Thread(chat_id), cx);
                }
            }
        }
    }

    /// Changes a thread on its server, and here at once so the app doesn't wait for the answer.
    pub(super) fn update_thread(
        &mut self,
        thread: &ThreadInfo,
        change: ThreadChange,
        locally: impl FnOnce(&mut ThreadInfo),
    ) {
        if self.on_removed_server(thread) {
            return;
        }
        let mut changed = thread.clone();
        locally(&mut changed);
        self.set_thread(Some(changed), &thread.id);
        let before = thread.clone();
        let request = Request::Update { thread_id: thread.id.clone(), change };
        self.request_then(&thread.server_id, request, move |store, result, _| {
            if let Err(error) = result {
                let id = before.id.clone();
                store.set_thread(Some(before), &id);
                store.fail(error);
            }
        });
    }
}

/// What the client shows of a message's attachments while it travels, kept with it in the outbox.
fn shown_value(attached: &[Attachment]) -> serde_json::Value {
    let files: Vec<AttachedFile> = attached.iter().map(Attachment::attached).collect();
    serde_json::to_value(files).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use gpui_kit::gpui::{Entity, TestAppContext};
    use motile_core::api::{Event, ThreadView};
    use serde_json::{Value, json};

    use super::*;
    use crate::prefs::Prefs;

    type Listed = HashMap<String, ThreadView>;

    /// Two clients as they launch: the first is told whole lists, the second what changed.
    struct Clients {
        cx: TestAppContext,
        stores: [Entity<Store>; 2],
        folder: std::path::PathBuf,
    }

    impl Drop for Clients {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    impl Clients {
        fn launch(last_open: Option<&str>) -> Self {
            let folder = std::env::temp_dir().join(format!("motile-threads-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&folder).unwrap();
            let mut cx = TestAppContext::single();
            let stores = ["whole", "changed"].map(|name| {
                let mut prefs = Prefs::load(folder.join(name));
                if let Some(id) = last_open {
                    prefs.set("selection", id);
                }
                cx.new(|cx| Store::with_prefs(prefs, true, None, cx))
            });
            Self { cx, stores, folder }
        }

        fn each<T>(&mut self, mut act: impl FnMut(&mut Store, &mut Context<Store>) -> T) -> [T; 2] {
            let stores = self.stores.clone();
            stores.map(|store| store.update(&mut self.cx, &mut act))
        }

        /// The server comes back with `after` where it had `before`.
        fn come_back(&mut self, server_id: &str, before: &Listed, after: &Listed) {
            let whole = Event::Threads { server_id: server_id.into(), threads: after.values().cloned().collect() };
            let changed = after.iter().filter(|(id, thread)| before.get(*id) != Some(thread));
            let changed = Event::ThreadsChanged {
                server_id: server_id.into(),
                threads: changed.map(|(_, thread)| thread.clone()).collect(),
                gone: before.keys().filter(|id| !after.contains_key(*id)).cloned().collect(),
            };
            let stores = self.stores.clone();
            for (store, event) in stores.iter().zip([whole, changed]) {
                store.update(&mut self.cx, |store, cx| store.apply_event(event, cx));
            }
        }

        fn assert_alike(&mut self, message: &str) {
            let [whole, changed] = self.each(|store, _| {
                let lists = &store.lists;
                let lists = [&lists.active, &lists.working, &lists.snoozed, &lists.archived].map(Clone::clone);
                let revealed = store.sidebar.revealed_thread_id.clone();
                (lists, store.threads.clone(), opened(store), revealed, store.workspace_version)
            });
            assert!(whole == changed, "{message}");
        }
    }

    fn opened(store: &Store) -> Option<String> {
        store.selected_thread().map(|thread| thread.id.clone())
    }

    fn view(id: &str, server_id: &str, more: Value, section: Section) -> ThreadView {
        let mut thread = json!({
            "id": id, "title": id, "project_id": "api", "cwd": "", "agent": "claude", "model": null, "effort": null,
            "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null, "running": false,
            "needs_approval": false, "turn_ended_at": null, "rev": 0,
        });
        thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ThreadView {
            thread: serde_json::from_value(thread).unwrap(),
            server_id: server_id.into(),
            unread: false,
            woke: false,
            section,
            deleting: false,
            children: None,
            moved: None,
            moving_to: None,
            read_only: false,
            out_of_reach: false,
            forks: false,
            merges_into: None,
            goal_shown: None,
            long: false,
            pick: None,
        }
    }

    fn listed(ids: &[&str], server_id: &str) -> Listed {
        ids.iter().map(|id| (id.to_string(), view(id, server_id, json!({}), Section::Active))).collect()
    }

    /// A client with the threads, listed in this order, and the first of them open.
    fn listing(threads: &[(&str, Section)]) -> Clients {
        let mut clients = Clients::launch(None);
        let listed = threads.iter().enumerate().map(|(index, (id, section))| {
            let place = 100.0 - index as f64;
            let running = *section == Section::Working;
            let more = json!({ "position": place, "working_position": place, "running": running });
            (id.to_string(), view(id, "studio", more, *section))
        });
        clients.come_back("studio", &Listed::new(), &listed.collect());
        clients.each(|store, cx| store.select(Selection::Thread(threads[0].0.into()), cx));
        clients
    }

    /// What is open after each time the command runs.
    fn steps(clients: &mut Clients, command: &str, count: usize) -> Vec<String> {
        let mut step = || {
            let [open, _] = clients.each(|store, cx| {
                store.perform(command, cx);
                let (Selection::Draft(id) | Selection::Thread(id)) = store.selection.clone();
                id
            });
            open
        };
        (0..count).map(|_| step()).collect()
    }

    fn open(clients: &mut Clients, id: &str) {
        clients.each(|store, cx| store.select(Selection::Thread(id.into()), cx));
    }

    #[test]
    fn steps_go_round_through_the_working_threads() {
        let (active, working) = (Section::Active, Section::Working);
        let mut clients = listing(&[("a", active), ("b", active), ("c", working), ("d", working)]);
        assert_eq!(steps(&mut clients, "thread.next", 4), ["b", "c", "d", "a"]);
        assert_eq!(steps(&mut clients, "thread.previous", 4), ["d", "c", "b", "a"]);
    }

    #[test]
    fn steps_and_jumps_go_through_the_drafts() {
        let mut clients = listing(&[("a", Section::Active), ("b", Section::Active)]);
        let [draft, _] = clients.each(|store, cx| {
            store.start_new_thread(None, cx);
            let Selection::Draft(id) = store.selection.clone() else { unreachable!() };
            store.set_text("Look into the sync".into(), &id);
            id
        });
        open(&mut clients, "a");
        assert_eq!(steps(&mut clients, "thread.previous", 2), [draft.as_str(), "b"]);
        assert_eq!(steps(&mut clients, "thread.next", 2), [draft.as_str(), "a"]);
        assert_eq!(steps(&mut clients, "thread.jump.1", 1), [draft.as_str()]);
        assert_eq!(steps(&mut clients, "thread.jump.3", 1), ["b"]);
    }

    #[test]
    fn a_shelfs_threads_are_stepped_through_once_it_is_open() {
        let mut clients = listing(&[("a", Section::Active), ("b", Section::Snoozed), ("c", Section::Archived)]);
        assert_eq!(steps(&mut clients, "thread.next", 1), ["a"]);
        assert!(!clients.each(|store, cx| store.perform("thread.jump.2", cx))[0]);
        clients.each(|store, _| {
            store.prefs.set(crate::store::SNOOZED_EXPANDED, true);
            store.prefs.set(crate::store::ARCHIVED_EXPANDED, true);
        });
        assert_eq!(steps(&mut clients, "thread.next", 3), ["b", "c", "a"]);
        assert_eq!(steps(&mut clients, "thread.jump.2", 1), ["b"]);
    }

    #[test]
    fn the_open_thread_keeps_its_place_on_a_closed_shelf() {
        let (working, archived) = (Section::Working, Section::Archived);
        let mut clients = listing(&[("a", Section::Active), ("b", working), ("c", working), ("d", archived)]);
        clients.each(|store, _| {
            store.prefs.set(crate::store::WORKING_EXPANDED, false);
            store.prefs.set(crate::store::ARCHIVED_EXPANDED, true);
        });
        open(&mut clients, "c");
        assert_eq!(steps(&mut clients, "thread.next", 2), ["d", "a"]);
        open(&mut clients, "c");
        assert_eq!(steps(&mut clients, "thread.previous", 1), ["a"]);
        open(&mut clients, "c");
        assert_eq!(steps(&mut clients, "thread.jump.2", 1), ["d"]);
    }

    #[test]
    fn archiving_goes_down_to_the_working_threads_and_no_further() {
        let (active, working) = (Section::Active, Section::Working);
        let (snoozed, archived) = (Section::Snoozed, Section::Archived);
        let mut clients = listing(&[("a", active), ("b", active), ("c", working), ("d", snoozed), ("e", archived)]);
        assert_eq!(steps(&mut clients, "thread.done", 2), ["b", "c"]);
        assert_eq!(steps(&mut clients, "thread.undo", 1), ["b"]);
        let mut clients = listing(&[("a", active), ("d", snoozed), ("e", archived)]);
        steps(&mut clients, "thread.done", 1);
        assert!(clients.each(|store, _| matches!(store.selection, Selection::Draft(_)))[0]);
    }

    #[test]
    fn a_step_closes_the_settings_over_the_thread() {
        let mut clients = listing(&[("a", Section::Active), ("b", Section::Active)]);
        clients.each(|store, _| store.settings.section = Some(Default::default()));
        assert_eq!(steps(&mut clients, "thread.next", 1), ["b"]);
        assert!(clients.each(|store, _| store.settings.section.is_none())[0]);
    }

    #[test]
    fn a_side_chat_that_works_shows_before_one_that_only_monitors() {
        let mut clients = listing(&[("main", Section::Active)]);
        let parent = json!({ "thread_id": "main", "side": true });
        let watches = json!({ "parent": parent, "monitoring": true, "created_at": 3.0 });
        let works = json!({ "parent": parent, "running": true, "created_at": 2.0 });
        let main = listed(&["main"], "studio");
        let mut monitoring = main.clone();
        monitoring.insert("watches".into(), view("watches", "studio", watches, Section::Working));
        let mut both = monitoring.clone();
        both.insert("works".into(), view("works", "studio", works, Section::Working));
        let shown =
            |store: &mut Store, _: &mut Context<Store>| store.side_chat_to_show().map(|thread| thread.id.clone());
        clients.come_back("studio", &main, &both);
        assert_eq!(clients.each(shown)[0].as_deref(), Some("works"));
        clients.come_back("studio", &both, &monitoring);
        assert_eq!(clients.each(shown)[0].as_deref(), Some("watches"));
    }

    #[test]
    fn what_changed_leaves_the_lists_as_the_whole_list_does() {
        let mut clients = Clients::launch(None);
        let mut held = [("studio", Listed::new()), ("spark", Listed::new())];
        let mut seed = 7u64;
        let mut roll = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let sections = [Section::Active, Section::Working, Section::Snoozed, Section::Archived];
        for round in 0..120 {
            let (server_id, threads) = &mut held[roll(2)];
            let before = threads.clone();
            for _ in 0..[0, 1, 5, 150][roll(4)] {
                let id = format!("{server_id}-{}", roll(200));
                if roll(4) == 0 {
                    threads.remove(&id);
                    continue;
                }
                let mut time = || 1.0 + roll(50) as f64;
                let more = json!({
                    "title": round.to_string(), "position": time(), "working_position": time(), "done_at": time(),
                    "snoozed_until": time(), "turn_ended_at": time(), "running": roll(2) == 0,
                    "parent": (roll(2) == 0).then(|| json!({ "thread_id": format!("{server_id}-1") })),
                });
                threads.insert(id.clone(), view(&id, server_id, more, sections[roll(4)]));
            }
            clients.come_back(server_id, &before, threads);
            clients.assert_alike(&format!("round {round}"));
            // One is opened or deleted here in between, as the user does.
            let mut ids: Vec<&String> = threads.keys().collect();
            ids.sort();
            let Some(id) = (!ids.is_empty()).then(|| ids[roll(ids.len())].clone()) else { continue };
            clients.each(|store, cx| {
                if !store.threads.contains_key(&id) {
                    return;
                }
                match round % 3 {
                    0 => store.delete(&id, cx),
                    _ => store.select(Selection::Thread(id.clone()), cx),
                }
                if round % 6 == 0 {
                    store.perform_undo(cx);
                }
            });
            clients.assert_alike(&format!("round {round}, changed here"));
        }
    }

    #[test]
    fn the_thread_open_at_the_last_launch_opens_once_its_server_has_it() {
        let mut clients = Clients::launch(Some("late"));
        let (other, late) = (listed(&["other"], "studio"), listed(&["other", "late"], "studio"));
        clients.come_back("studio", &Listed::new(), &other);
        assert_eq!(clients.each(|store, _| opened(store)), [None, None]);
        clients.come_back("studio", &other, &late);
        assert_eq!(clients.each(|store, _| opened(store)), [Some("late".into()), Some("late".into())]);
    }

    #[test]
    fn an_open_thread_that_is_gone_leaves_a_new_one() {
        let mut clients = Clients::launch(None);
        let open = listed(&["open"], "studio");
        clients.come_back("studio", &Listed::new(), &open);
        clients.each(|store, cx| store.select(Selection::Thread("open".into()), cx));
        clients.come_back("studio", &open, &Listed::new());
        let drafts = clients.each(|store, _| matches!(store.selection, Selection::Draft(_)));
        assert_eq!(drafts, [true, true]);
    }

    #[test]
    fn a_deleted_thread_stays_hidden_until_its_server_has_deleted_it() {
        let mut clients = Clients::launch(None);
        let before = listed(&["a", "b"], "studio");
        clients.come_back("studio", &Listed::new(), &before);
        clients.each(|store, cx| store.delete("a", cx));
        let mut renamed = before.clone();
        renamed.insert("a".into(), view("a", "studio", json!({ "title": "Renamed" }), Section::Active));
        clients.come_back("studio", &before, &renamed);
        assert_eq!(clients.each(|store, _| store.threads.len()), [1, 1]);
        clients.each(|store, cx| store.perform_undo(cx));
        clients.each(|store, _| assert_eq!(store.threads["a"].title, "Renamed"));

        clients.each(|store, cx| store.delete("a", cx));
        clients.come_back("studio", &renamed, &listed(&["b"], "studio"));
        assert_eq!(clients.each(|store, _| store.deletions.len()), [0, 0]);
    }

    #[test]
    fn a_thread_another_server_has_by_now_stays() {
        let mut clients = Clients::launch(None);
        let here = listed(&["moves"], "studio");
        clients.come_back("studio", &Listed::new(), &here);
        clients.come_back("spark", &Listed::new(), &listed(&["moves"], "spark"));
        clients.come_back("studio", &here, &Listed::new());
        clients.each(|store, _| assert_eq!(store.threads["moves"].server_id, "spark"));
    }
}
