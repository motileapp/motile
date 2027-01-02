//! Side chats: threads the user starts beside a thread, their parent, to ask about it without
//! adding to its context. The right panel shows one at a time, as a tab of the parent with its own
//! transcript and composer. One that waits for its first message is only a draft.

use gpui_kit::prelude::*;
use motile_core::api::Command;
use motile_core::limits::ContextFill;
use motile_core::outbox::Outgoing;
use motile_core::render::rows::HandoffLabel;
use motile_protocol::thread_links;
use motile_protocol::wire::{NewThread, Request, Thread, ThreadParent};
use serde_json::Value;

use super::{ComposerScope, SendingDraft, Store};
use crate::models::{Activity, AttachedFile, Attachment, ThreadInfo};
use crate::panel::state::PanelTab;
use crate::transcript::model::RowModel;

/// The first protocol whose servers know side chats.
const SIDE_CHAT_PROTOCOL: u32 = 44;

/// The side chat the right panel shows, beside its parent.
pub struct SideChat {
    pub thread_id: String,
    pub parent_id: String,
    pub server_id: String,
    /// What it starts with until its server has it: its parent's project, model, effort, account
    /// and access, or what its composer changed them to.
    pub settings: ThreadInfo,
    pub activity: Activity,
    /// Its agent shown at work since a message was sent to it, until its server says how it is.
    started_by_sending: Option<Activity>,
    /// How much of its context window its session takes, once it is known.
    pub context: Option<ContextFill>,
    /// Its server has it, and the core has its transcript open.
    pub opened: bool,
    /// Counts up when its composer should take the keyboard.
    pub focus: u64,
    /// Counts up when its text changed outside its composer.
    pub version: u64,
    /// The end of the turn it was last marked seen at.
    seen_turn: Option<f64>,
}

impl SideChat {
    pub fn scope(&self) -> ComposerScope {
        ComposerScope::SideChat(self.thread_id.clone())
    }

    /// Its first message is on its way, before its server has it.
    pub fn starting(&self) -> bool {
        !self.opened && self.activity.running
    }
}

impl Store {
    /// Whether the open thread can have side chats: one no agent started, on a server that knows them.
    pub fn starts_side_chats(&self) -> bool {
        let Some(thread) = self.changeable_thread().filter(|thread| thread.parent.is_none() && !thread.is_chat())
        else {
            return false;
        };
        self.server(Some(&thread.server_id)).is_some_and(|server| server.protocol_version >= SIDE_CHAT_PROTOCOL)
    }

    /// Why the open thread can't have a side chat, when it can't.
    pub fn side_chat_unavailable(&self) -> Option<String> {
        if self.starts_side_chats() {
            return None;
        }
        let Some(thread) = self.selected_thread() else { return Some("Available once the thread starts.".into()) };
        if let Some(note) = self.removed_note(&thread.server_id) {
            return Some(note);
        }
        if thread.deleting {
            return Some("This thread is being deleted.".into());
        }
        if thread.parent.is_some() {
            return Some("Available in threads you started.".into());
        }
        let server = self.server(Some(&thread.server_id))?;
        Some(format!("Update {} to start side chats.", server.short_name))
    }

    /// The thread's side chats its server has, the newest first.
    pub fn side_chats_of(&self, thread_id: &str) -> Vec<&ThreadInfo> {
        let mut side_chats: Vec<&ThreadInfo> =
            self.threads.values().filter(|thread| thread.side_chat_of() == Some(thread_id)).collect();
        side_chats.sort_by(|one, other| other.created_at.total_cmp(&one.created_at));
        side_chats
    }

    /// Opens a side chat of the open thread that waits for its first message in the right panel.
    pub fn start_side_chat(&mut self, cx: &mut Context<Self>) {
        if !self.starts_side_chats() {
            return;
        }
        let thread_id = self.side_chat_to_write();
        self.open_side_chat(thread_id, cx);
    }

    /// The side chat left with something written in it, or else an empty one.
    fn side_chat_to_write(&mut self) -> String {
        self.take_unsent_side_chat().unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    }

    pub(crate) fn is_unsent_side_chat(&self, thread_id: &str) -> bool {
        !self.threads.contains_key(thread_id) && self.holds_message(thread_id)
    }

    /// Shows the side chat as a tab of the right panel, its composer taking the keys.
    pub fn open_side_chat(&mut self, thread_id: String, cx: &mut Context<Self>) {
        self.show_side_chat(thread_id, cx);
        if let Some(side_chat) = self.side_chat.as_mut() {
            side_chat.focus += 1;
            self.right_panel.keyboard_asked += 1;
        }
    }

    /// Shows the side chat as a tab of the right panel.
    pub(super) fn show_side_chat(&mut self, thread_id: String, cx: &mut Context<Self>) {
        self.open_tab(PanelTab::SideChat(thread_id));
        self.follow_side_chat(cx);
    }

    /// Opens what a strip or a list of the thread points at: its side chat beside it, or else the
    /// thread an agent started.
    pub fn open_child(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let beside = self.threads.get(thread_id).and_then(|thread| thread.side_chat_of());
        if beside.is_some() && beside == self.selected_thread().map(|thread| thread.id.as_str()) {
            return self.open_side_chat(thread_id.to_string(), cx);
        }
        self.open_started_thread(thread_id, cx);
    }

    /// Opens the thread a message's chip links to, as `open_child` does, from behind the maximized panel.
    pub fn open_thread_link(&mut self, url: &str, cx: &mut Context<Self>) {
        let known = thread_links::parse(url).map(|(_, id)| id).filter(|id| self.threads.contains_key(*id));
        let Some(thread_id) = known else {
            return self.fail("That thread isn't on any of your servers.");
        };
        self.open_child(thread_id, cx);
        if self.panel_maximized() {
            self.set_panel_open(false);
        }
    }

    /// The side chat the panel shows: its active tab's, of the open thread.
    fn shown_side_chat(&self) -> Option<String> {
        if !self.right_panel.is_open {
            return None;
        }
        self.selected_thread()?;
        Some(self.panel_tabs().active?.side_chat()?.to_string())
    }

    /// Joins the side chat the panel shows to its transcript, lets go of the one it showed before,
    /// and opens it once its server has it.
    pub(super) fn follow_side_chat(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown_side_chat();
        if self.side_chat.as_ref().map(|side_chat| &side_chat.thread_id) != wanted.as_ref() {
            self.leave_side_chat(cx);
            if let Some(thread_id) = wanted {
                self.join_side_chat(thread_id, cx);
            }
        }
        self.open_side_chat_thread(cx);
        self.mark_side_chat_seen();
    }

    fn join_side_chat(&mut self, thread_id: String, cx: &mut Context<Self>) {
        let Some(parent) = self.selected_thread() else { return };
        self.side_chat = Some(SideChat {
            thread_id: thread_id.clone(),
            parent_id: parent.id.clone(),
            server_id: parent.server_id.clone(),
            settings: settings_of(parent, &thread_id),
            activity: Activity::default(),
            started_by_sending: None,
            context: None,
            opened: false,
            focus: 0,
            // Not 0, which its composer counts while the panel shows none, so that it reads its text again.
            version: 1,
            seen_turn: None,
        });
        self.side_transcript.update(cx, |transcript, cx| {
            transcript.begin(Some(thread_id), false, false);
            cx.notify();
        });
    }

    /// Has the core open the side chat's transcript once its server has it.
    fn open_side_chat_thread(&mut self, cx: &mut Context<Self>) {
        let Some(side_chat) = self.side_chat.as_ref().filter(|side_chat| !side_chat.opened) else { return };
        let Some(thread) = self.threads.get(&side_chat.thread_id) else { return };
        let (thread_id, server_id) = (thread.id.clone(), thread.server_id.clone());
        let resting = Activity { running: thread.running, monitoring: thread.monitoring, ..Activity::default() };
        let sending = self.side_transcript.read(cx).has_pending();
        let Some(side_chat) = self.side_chat.as_mut() else { return };
        side_chat.opened = true;
        if !sending {
            side_chat.activity = resting.clone();
            self.side_transcript.update(cx, |transcript, cx| {
                transcript.set_activity(resting);
                cx.notify();
            });
        }
        self.send(Command::OpenThread { server_id, thread_id: thread_id.clone() });
        self.send(Command::MarkSeen { thread_id });
    }

    /// The panel no longer shows the side chat.
    pub(super) fn leave_side_chat(&mut self, cx: &mut Context<Self>) {
        let Some(side_chat) = self.side_chat.take() else { return };
        if side_chat.opened {
            self.thread_media.remove(&side_chat.thread_id);
            self.thread_highlights.remove(&side_chat.thread_id);
            self.send(Command::CloseThread { thread_id: side_chat.thread_id });
        }
        self.side_transcript.update(cx, |transcript, cx| {
            transcript.begin(None, false, false);
            cx.notify();
        });
    }

    /// What the side chat's agent does, and what waits for the user.
    pub(super) fn apply_side_chat_activity(
        &mut self,
        activity: Activity,
        context: Option<ContextFill>,
        cx: &mut Context<Self>,
    ) {
        let Some(side_chat) = self.side_chat.as_mut() else { return };
        side_chat.context = context;
        if side_chat.activity != activity {
            side_chat.activity = activity.clone();
        }
        self.side_transcript.update(cx, |transcript, cx| {
            transcript.set_activity(activity);
            cx.notify();
        });
    }

    /// A turn of the side chat shown ended: it has been seen once Motile is in front.
    fn mark_side_chat_seen(&mut self) {
        if !self.app_active {
            return;
        }
        let Some(side_chat) = self.side_chat.as_ref().filter(|side_chat| side_chat.opened) else { return };
        let Some(thread) = self.threads.get(&side_chat.thread_id).filter(|thread| thread.unread) else { return };
        let (thread_id, turn) = (thread.id.clone(), thread.turn_ended_at);
        if side_chat.seen_turn == turn {
            return;
        }
        if let Some(side_chat) = self.side_chat.as_mut() {
            side_chat.seen_turn = turn;
        }
        self.send(Command::MarkSeen { thread_id });
    }

    /// Sends what is written in the side chat, with the files attached. Its first message starts
    /// it beside its parent, with the settings its composer shows. While its agent works,
    /// `alternate` sends it the other way than the settings say.
    pub(super) fn send_in_side_chat(&mut self, alternate: bool, cx: &mut Context<Self>) {
        let Some(scope) = self.side_chat.as_ref().map(SideChat::scope) else { return };
        if let Some(asking) = self.asking(&scope).cloned() {
            return self.go_on(&asking);
        }
        if !self.can_send(&scope) {
            return;
        }
        let text = self.draft(&scope).trim().to_string();
        let attached = self.attachments(&scope);
        let switches_to = self.composer_thread(&scope).and_then(|thread| thread.switches_to().cloned());
        let steers = self.steers() != alternate && switches_to.is_none();
        let forks = self.side_chat.as_ref().filter(|side_chat| side_chat.opened);
        let forks = forks.and_then(|side_chat| self.threads.get(&side_chat.thread_id));
        let forks = forks.is_some_and(|thread| self.asks_to_fork(thread, &text));
        let Some(side_chat) = self.side_chat.as_mut() else { return };
        let (thread_id, starts) = (side_chat.thread_id.clone(), !side_chat.opened);
        let steers = steers && !starts;
        let new_thread = starts.then(|| {
            let settings = &side_chat.settings;
            NewThread {
                id: Some(thread_id.clone()),
                project_id: settings.project_id.clone(),
                agent: settings.agent,
                agent_account: Some(settings.agent_account.clone()).filter(|account| !account.is_empty()),
                model: settings.model.clone(),
                effort: settings.effort.clone(),
                access: settings.access,
                worktree: None,
                from: None,
                side_chat_of: Some(side_chat.parent_id.clone()),
                server_group: None,
            }
        });
        let command = Command::Send {
            server_id: side_chat.server_id.clone(),
            thread_id: Some(thread_id.clone()),
            new_thread,
            text: text.clone(),
            attachments: attached.iter().filter_map(|attachment| attachment.path.clone()).collect(),
            now: steers,
            shown: serde_json::to_value(attached.iter().map(Attachment::attached).collect::<Vec<_>>())
                .unwrap_or_default(),
            side_chat_of: starts.then(|| side_chat.parent_id.clone()),
        };
        side_chat.version += 1;
        if forks {
            self.set_text(String::new(), &thread_id);
            self.attachments_by_key.remove(&thread_id);
            return self.send_fork(command, thread_id, text, attached);
        }
        let queued = side_chat.activity.running && !steers && !starts;
        if starts {
            side_chat.activity = Activity::starting();
        } else if let Some(starting) = side_chat.activity.started_by_sending() {
            side_chat.activity = starting.clone();
            side_chat.started_by_sending = Some(starting);
        }
        let activity = side_chat.activity.clone();
        self.set_text(String::new(), &thread_id);
        self.attachments_by_key.remove(&thread_id);
        let files = attached.iter().map(Attachment::attached).collect();
        self.show_side_chat_message(&text, files, queued.then_some(switches_to), activity, cx);
        self.ask(command, move |store, result, cx| {
            let Err(error) = result else { return };
            store.set_text(text, &thread_id);
            if !attached.is_empty() {
                store.attachments_by_key.insert(thread_id.clone(), attached);
            }
            store.fail(error);
            store.take_back_side_chat_message(&thread_id, cx);
        });
    }

    /// Shows the side chat's message on its way, as it will show once its server has it.
    fn show_side_chat_message(
        &mut self,
        text: &str,
        files: Vec<AttachedFile>,
        queued: Option<Option<HandoffLabel>>,
        activity: Activity,
        cx: &mut Context<Self>,
    ) {
        let pending = RowModel::pending(text.to_string(), files, queued, Vec::new());
        self.side_transcript.update(cx, |transcript, cx| {
            transcript.set_activity(activity);
            transcript.set_pending(Some(pending));
            cx.notify();
        });
    }

    /// The side chat's message didn't go: its transcript no longer shows it, and its composer has
    /// it again.
    fn take_back_side_chat_message(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let Some(side_chat) = self.side_chat.as_mut().filter(|side_chat| side_chat.thread_id == thread_id) else {
            return;
        };
        side_chat.version += 1;
        let started = side_chat.started_by_sending.take();
        match side_chat.opened {
            true => side_chat.activity.rest_if_still(started),
            false => side_chat.activity = Activity::default(),
        }
        let activity = side_chat.activity.clone();
        self.side_transcript.update(cx, |transcript, cx| {
            transcript.set_pending(None);
            transcript.set_activity(activity);
            cx.notify();
        });
    }

    /// Whether the message starts a side chat of the open thread: `/side` or `/btw`, then the question.
    pub(super) fn asks_on_the_side(&self, text: &str) -> bool {
        self.starts_side_chats() && motile_core::skills::side_question(text).is_some()
    }

    /// Opens the side chat a message of the thread started, which shows its question on its way.
    pub(super) fn open_started_side_chat(&mut self, answer: &Value, question: &str, cx: &mut Context<Self>) {
        let Some(thread_id) = answer["thread_id"].as_str().filter(|_| answer["side_chat_of"].is_string()) else {
            return;
        };
        self.open_side_chat(thread_id.to_string(), cx);
        if answer["message_id"].is_null() || question.is_empty() {
            return;
        }
        let Some(side_chat) = self.side_chat.as_mut().filter(|side_chat| !side_chat.opened) else { return };
        side_chat.activity = Activity::starting();
        let activity = side_chat.activity.clone();
        self.show_side_chat_message(question, Vec::new(), None, activity, cx);
    }

    /// A side chat's message the core won't send goes back to its composer.
    pub(super) fn unsent_side_chat(&mut self, message: &Outgoing, cx: &mut Context<Self>) {
        self.put_back(&message.thread_id, &SendingDraft::of(message));
        self.take_back_side_chat_message(&message.thread_id, cx);
    }

    /// Links the side chat at the end of its parent's draft, and has the parent's composer take
    /// the keys.
    pub fn add_to_chat(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let Some(parent) = thread.side_chat_of().map(str::to_string) else { return };
        let link = thread_links::link(Some(&thread.server_id), &thread.id, &thread.title);
        let draft = with_link(&self.text(&parent), &link);
        self.read_skill_spans(&ComposerScope::Main, draft.clone(), false, cx, move |store, spans, _, cx| {
            store.skills.chipped = Some((draft.clone(), spans));
            store.set_text(draft, &parent);
            if parent == store.draft_key() {
                store.draft_version += 1;
            }
            if store.panel_maximized() {
                store.toggle_panel_maximized();
            }
            store.composer_focus += 1;
            cx.notify();
        });
    }

    /// Deletes the side chat, or drops the draft of one. Its tab shows the other side chats in its
    /// place when it is the one shown, and closes when it isn't.
    pub fn delete_side_chat(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let tab = PanelTab::SideChat(thread_id.to_string());
        if self.panel_tabs().active.as_ref() == Some(&tab) {
            self.show_side_chats(thread_id, cx);
        } else {
            self.close_tab(&tab);
            self.follow_side_chat(cx);
        }
        self.set_text(String::new(), thread_id);
        self.attachments_by_key.remove(thread_id);
        let Some(thread) = self.threads.get(thread_id).filter(|thread| !self.on_removed_server(thread)) else { return };
        let server_id = thread.server_id.clone();
        self.request(&server_id, Request::Delete { thread_id: thread_id.to_string() });
    }

    /// Opens the side chat in the thread's place, as a thread of its own. Its tab stays, to be
    /// there again on the way back to the thread.
    pub fn open_side_chat_as_thread(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        if !self.threads.contains_key(thread_id) {
            return;
        }
        self.leave_side_chat(cx);
        self.open_started_thread(thread_id, cx);
    }

    /// Shows the side chat that waits for its first message, over the list of the others, in the
    /// side chat's tab.
    pub fn show_side_chats(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        let unsent = self.side_chat_to_write();
        self.replace_side_chat(thread_id, unsent, cx);
    }

    /// Shows an earlier side chat in the tab of the one that waits for its first message.
    pub fn switch_side_chat(&mut self, from: &str, to: String, cx: &mut Context<Self>) {
        if self.is_unsent_side_chat(from) {
            self.keep_unsent_side_chat(from);
        }
        self.replace_side_chat(from, to, cx);
    }

    fn replace_side_chat(&mut self, from: &str, to: String, cx: &mut Context<Self>) {
        self.replace_tab(&PanelTab::SideChat(from.to_string()), PanelTab::SideChat(to));
        self.follow_side_chat(cx);
        if let Some(side_chat) = self.side_chat.as_mut() {
            side_chat.focus += 1;
        }
    }

    /// A side chat that never started is dropped with its tab, unless it is kept to go back to.
    pub(crate) fn drop_side_chat_draft(&mut self, tab: &PanelTab) {
        let Some(thread_id) = tab.side_chat().filter(|thread_id| !self.threads.contains_key(*thread_id)) else {
            return;
        };
        if self.panel_tabs().unsent_side_chats.iter().any(|kept| kept == thread_id) {
            return;
        }
        let thread_id = thread_id.to_string();
        self.set_text(String::new(), &thread_id);
        self.attachments_by_key.remove(&thread_id);
    }

    /// The tabs of a side chat that is gone close.
    pub(super) fn forget_side_chat_tab(&mut self, thread_id: &str) {
        let tab = PanelTab::SideChat(thread_id.to_string());
        let mut changed = false;
        for tabs in self.right_panel.tabs_by_key.values_mut() {
            let Some(index) = tabs.tabs.iter().position(|open| *open == tab) else { continue };
            tabs.tabs.remove(index);
            if tabs.active.as_ref() == Some(&tab) {
                tabs.active = tabs.tabs.get(index.min(tabs.tabs.len().saturating_sub(1))).cloned();
            }
            changed = true;
        }
        if changed {
            self.save_panel_tabs();
        }
    }

    /// The open thread's side chat that waits for the user, or else one that works, or else one that
    /// monitors, unless the panel shows it: the strip over the composer opens it.
    pub fn side_chat_to_show(&self) -> Option<&ThreadInfo> {
        let thread = self.selected_thread().filter(|thread| thread.parent.is_none())?;
        let shown = self.side_chat.as_ref().map(|side_chat| side_chat.thread_id.as_str());
        let side_chats: Vec<&ThreadInfo> = self
            .side_chats_of(&thread.id)
            .into_iter()
            .filter(|side_chat| Some(side_chat.id.as_str()) != shown)
            .collect();
        side_chats
            .iter()
            .find(|side_chat| side_chat.needs_approval)
            .or_else(|| side_chats.iter().find(|side_chat| side_chat.running))
            .or_else(|| side_chats.iter().find(|side_chat| side_chat.monitoring))
            .copied()
    }
}

/// What a side chat starts with until its server has it: its parent's settings, under its own id.
fn settings_of(parent: &ThreadInfo, thread_id: &str) -> ThreadInfo {
    let parent_link = ThreadParent { thread_id: parent.id.clone(), server: None, tool_id: None, side: true };
    let thread = Thread {
        id: thread_id.to_string(),
        title: "Side Chat".into(),
        parent: Some(parent_link),
        running: false,
        monitoring: false,
        needs_approval: false,
        asking: None,
        agents: 0,
        interruption: None,
        archived_at: None,
        snoozed_until: None,
        pull_request: None,
        git_stage: None,
        terminals: Vec::new(),
        ..parent.thread.clone()
    };
    ThreadInfo {
        thread,
        pick: None,
        unread: false,
        woke: false,
        deleting: false,
        children: None,
        moved: None,
        moving_to: None,
        read_only: false,
        ..parent.clone()
    }
}

/// A draft with a link after what it says, a space between them.
pub(super) fn with_link(draft: &str, link: &str) -> String {
    match draft.is_empty() || draft.ends_with(char::is_whitespace) {
        true => format!("{draft}{link} "),
        false => format!("{draft} {link} "),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_side_chat_added_to_the_chat_is_linked_after_the_draft() {
        let link = "[Why clamp](motile://thread/s1/t1)";
        assert_eq!(super::with_link("", link), "[Why clamp](motile://thread/s1/t1) ");
        assert_eq!(super::with_link("Go on", link), "Go on [Why clamp](motile://thread/s1/t1) ");
        assert_eq!(super::with_link("Go on\n", link), "Go on\n[Why clamp](motile://thread/s1/t1) ");
    }
}
