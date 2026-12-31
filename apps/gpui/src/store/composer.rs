//! Which composer something is of, and what each composer writes in: the open thread or draft,
//! or the side chat the right panel shows. Both are the same composer, each writing in its own
//! thread, as the Mac app's `Core/Composer.swift` has them.

use std::sync::LazyLock;

use gpui_kit::Entity;
use gpui_kit::prelude::*;
use motile_core::limits::ContextFill;
use motile_core::render::rows::Waiting;
use motile_protocol::wire::{Access, AgentAccount, ModelContext, ModelInfo};

use super::side_chats::SideChat;
use super::{Store, ThreadDraft};
use crate::models::*;
use crate::transcript::model::Transcript;
use crate::ui::GatewayMark;

/// What a side chat that the panel no longer shows does: nothing.
static AT_REST: LazyLock<Activity> = LazyLock::new(Activity::default);

/// Where the app goes once the core has a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AfterSending {
    Stay,
    NextThread,
    NewThread,
}

/// Which composer a view is part of: the open thread's or draft's, or a side chat's, by its thread.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum ComposerScope {
    #[default]
    Main,
    SideChat(String),
}

impl Store {
    /// The side chat the scope is of, while the panel shows it.
    pub fn scoped_side_chat(&self, scope: &ComposerScope) -> Option<&SideChat> {
        let ComposerScope::SideChat(thread_id) = scope else { return None };
        self.side_chat.as_ref().filter(|side_chat| &side_chat.thread_id == thread_id)
    }

    pub(super) fn scoped_side_chat_mut(&mut self, scope: &ComposerScope) -> Option<&mut SideChat> {
        let ComposerScope::SideChat(thread_id) = scope else { return None };
        self.side_chat.as_mut().filter(|side_chat| &side_chat.thread_id == thread_id)
    }

    /// The thread the composer writes in. A side chat that hasn't started has its parent's
    /// settings, as its composer changed them.
    pub fn composer_thread(&self, scope: &ComposerScope) -> Option<&ThreadInfo> {
        let ComposerScope::SideChat(thread_id) = scope else { return self.selected_thread() };
        self.threads.get(thread_id).or_else(|| self.scoped_side_chat(scope).map(|side_chat| &side_chat.settings))
    }

    /// The draft the composer starts a thread from.
    pub fn composer_draft(&self, scope: &ComposerScope) -> Option<&ThreadDraft> {
        match scope {
            ComposerScope::Main => self.selected_draft(),
            ComposerScope::SideChat(_) => None,
        }
    }

    pub fn composer_activity(&self, scope: &ComposerScope) -> &Activity {
        match scope {
            ComposerScope::Main => &self.activity,
            ComposerScope::SideChat(_) => {
                self.scoped_side_chat(scope).map_or(&AT_REST, |side_chat| &side_chat.activity)
            }
        }
    }

    /// What the composer's text and attachments are kept under.
    pub fn composer_key(&self, scope: &ComposerScope) -> String {
        match scope {
            ComposerScope::Main => self.draft_key(),
            ComposerScope::SideChat(thread_id) => thread_id.clone(),
        }
    }

    /// The counts that go up when the composer's text changed outside it, and when it is to take
    /// the keys.
    pub fn composer_counts(&self, scope: &ComposerScope) -> (u64, u64) {
        match scope {
            ComposerScope::Main => (self.draft_version, self.composer_focus),
            ComposerScope::SideChat(_) => {
                self.scoped_side_chat(scope).map_or((0, 0), |side_chat| (side_chat.version, side_chat.focus))
            }
        }
    }

    /// The transcript over the composer.
    pub(super) fn composer_transcript(&self, scope: &ComposerScope) -> &Entity<Transcript> {
        match scope {
            ComposerScope::Main => &self.transcript,
            ComposerScope::SideChat(_) => &self.side_transcript,
        }
    }

    /// Has the composer read its text again, which changed outside it.
    pub(super) fn composer_text_changed(&mut self, scope: &ComposerScope) {
        if *scope == ComposerScope::Main {
            self.draft_version += 1;
        } else if let Some(side_chat) = self.scoped_side_chat_mut(scope) {
            side_chat.version += 1;
        }
    }

    /// Has the composer take the keys.
    pub fn focus_composer(&mut self, scope: &ComposerScope) {
        match self.scoped_side_chat_mut(scope) {
            Some(side_chat) => side_chat.focus += 1,
            None => self.composer_focus += 1,
        }
    }

    /// The tool call with questions the composer's agent waits on. While it shows, the composer
    /// writes the answer to its question in place of a message.
    pub fn asking(&self, scope: &ComposerScope) -> Option<&Waiting> {
        self.composer_thread(scope)?;
        self.composer_activity(scope).approvals.first().filter(|approval| !approval.questions.is_empty())
    }

    /// What the composer says: its text, or while the agent asks questions, the answer written to
    /// the one that shows.
    pub fn draft(&self, scope: &ComposerScope) -> String {
        if let Some(asking) = self.asking(scope) {
            return self.typed_answer(asking);
        }
        self.text(&self.composer_key(scope))
    }

    /// What the composer says as it is typed in.
    pub fn set_draft(&mut self, scope: &ComposerScope, text: String) {
        if let Some(asking) = self.asking(scope).cloned() {
            return self.write_answer(&asking, text);
        }
        if *scope == ComposerScope::Main && !text.contains('$') {
            self.skills.answering = None;
        }
        let key = self.composer_key(scope);
        self.set_text(text, &key);
    }

    pub fn attachments(&self, scope: &ComposerScope) -> Vec<Attachment> {
        self.attachments_by_key.get(&self.composer_key(scope)).cloned().unwrap_or_default()
    }

    /// Whether the composer holds something to send, whether or not it can be sent now.
    pub fn has_message(&self, scope: &ComposerScope) -> bool {
        !self.draft(scope).trim().is_empty() || !self.attachments(scope).is_empty()
    }

    pub fn can_send(&self, scope: &ComposerScope) -> bool {
        if let Some(asking) = self.asking(scope) {
            return self.composer_server(scope).is_some_and(Server::connected) && self.can_go_on(asking);
        }
        let starting = match scope {
            ComposerScope::Main => self.is_sending(&self.draft_key()),
            ComposerScope::SideChat(_) => self.scoped_side_chat(scope).is_none_or(SideChat::starting),
        };
        if starting {
            return false;
        }
        let Some(server) = self.composer_server(scope).filter(|server| server.connected()) else { return false };
        if self.composer_thread(scope).is_none() && self.composer_project(scope).is_none() {
            return false;
        }
        // It goes along to the server the thread is on its way to, and is sent there.
        if self.composer_thread(scope).is_some_and(ThreadInfo::is_under_way) {
            return false;
        }
        let attachments = self.attachments(scope);
        if !attachments
            .iter()
            .all(|attachment| attachment.state == UploadState::Ready && attachment.server_id == server.id)
        {
            return false;
        }
        self.has_message(scope)
    }

    /// Why a message with the composer's attachments can't be sent yet.
    pub fn attachments_hold(&self, scope: &ComposerScope) -> Option<&'static str> {
        let attachments = self.attachments(scope);
        if attachments.iter().any(|attachment| matches!(attachment.state, UploadState::Failed(_))) {
            return Some("Try the attachment that failed again, or remove it");
        }
        attachments
            .iter()
            .any(|attachment| attachment.state != UploadState::Ready)
            .then_some("Waiting for the attachments to upload")
    }

    /// Sends what the composer holds. While the agent works, `alternate` sends it the other way
    /// than the settings say: queued instead of steering, or the other way round.
    pub fn send_message(&mut self, scope: &ComposerScope, alternate: bool, cx: &mut Context<Self>) {
        match scope {
            ComposerScope::Main => self.send_in_thread(alternate, AfterSending::Stay, cx),
            ComposerScope::SideChat(_) => self.send_in_side_chat(alternate, cx),
        }
    }

    /// Whether what is written follows up on the open thread's turn, or on what it left running, so
    /// that keys which steer or queue while a turn runs don't leave the thread as it ends.
    fn follows_up(&self) -> bool {
        let others = ["composer.sendAlternate", "thread.steerQueuedMessage"];
        self.shortcuts.share_keys("composer.sendAndNextThread", &others)
            && (self.follow_ups.contains(&self.draft_key())
                || !self.activity.queued.is_empty()
                || self.activity.agents > 0)
    }

    /// Sends what is written and opens the next thread in the sidebar, or a new one after the last.
    pub(super) fn send_and_show_next_thread(&mut self, cx: &mut Context<Self>) {
        let next = if self.follows_up() { AfterSending::Stay } else { AfterSending::NextThread };
        self.send_in_thread(false, next, cx);
    }

    pub(super) fn holds_message(&self, key: &str) -> bool {
        !self.text(key).trim().is_empty()
            || self.attachments_by_key.get(key).is_some_and(|attached| !attached.is_empty())
    }

    /// Keeps that the message written under `key`, if any, was begun while a turn ran.
    pub(super) fn keep_follow_up(&mut self, key: &str) {
        if self.holds_message(key) {
            self.follow_ups.insert(key.to_string());
        }
    }

    pub(super) fn drop_empty_follow_ups(&mut self) {
        let mut follow_ups = std::mem::take(&mut self.follow_ups);
        follow_ups.retain(|key| self.holds_message(key));
        self.follow_ups = follow_ups;
    }

    /// Whether the composer's agent runs a turn that can be stopped.
    pub fn composer_runs(&self, scope: &ComposerScope) -> bool {
        let exists = match scope {
            ComposerScope::Main => self.selected_thread().is_some(),
            ComposerScope::SideChat(thread_id) => self.threads.contains_key(thread_id),
        };
        exists && self.composer_activity(scope).running
    }

    /// Stops the turn the composer's agent runs.
    pub fn stop_turn(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        match scope {
            ComposerScope::Main => self.stop_thread(cx),
            ComposerScope::SideChat(thread_id) => self.stop_thread_id(thread_id, cx),
        }
    }

    /// The project the composer's thread works in, or the one the open draft would start in.
    pub fn composer_project(&self, scope: &ComposerScope) -> Option<Project> {
        if scope == &ComposerScope::Main {
            return self
                .thread_project()
                .or_else(|| self.project(self.selected_draft()?.project_id.as_deref()).cloned());
        }
        let thread = self.composer_thread(scope)?;
        Some(self.project(Some(&thread.project_id))?.seen(thread))
    }

    /// The server the composer is talking to: its thread's, or the open draft's project's.
    pub fn composer_server(&self, scope: &ComposerScope) -> Option<&Server> {
        if let Some(thread) = self.composer_thread(scope) {
            return self.server(Some(&thread.server_id));
        }
        self.composer_draft(scope).and_then(|draft| self.server_of(draft))
    }

    /// The models the composer offers. A thread on a server from before accounts stays with its
    /// agent.
    pub fn composer_models(&self, scope: &ComposerScope) -> Vec<&ModelInfo> {
        let Some(server) = self.composer_server(scope) else { return Vec::new() };
        let Some(thread) = self.composer_thread(scope).filter(|_| !server.switches_accounts()) else {
            return server.models.iter().collect();
        };
        server.models.iter().filter(|model| model.agent == thread.agent).collect()
    }

    /// The id of the account the thread works with, or the draft starts with.
    fn composer_account_id(&self, scope: &ComposerScope) -> Option<&str> {
        let id = match self.composer_thread(scope) {
            Some(thread) => {
                Some(thread.pick.as_ref().map_or(&thread.agent_account, |pick| &pick.settings.agent_account).as_str())
            }
            None => self.composer_draft(scope)?.agent_account.as_deref(),
        };
        id.filter(|id| !id.is_empty())
    }

    /// The model id the thread or the draft has.
    fn composer_model_id(&self, scope: &ComposerScope) -> Option<String> {
        match self.composer_thread(scope) {
            Some(thread) => thread.next().model,
            None => self.composer_draft(scope).and_then(|draft| draft.model.clone()),
        }
    }

    /// The model the thread runs, or the one the draft starts with: the first one offered when its
    /// own isn't.
    pub fn composer_model(&self, scope: &ComposerScope) -> Option<ModelInfo> {
        if let Some(thread) = self.composer_thread(scope) {
            let next = thread.next();
            let (model, effort) = (next.model.as_deref(), next.effort.as_deref());
            return self.composer_server(scope)?.running(model, &next.agent_account, next.agent, effort);
        }
        let id = self.composer_model_id(scope);
        Server::model(id.as_deref(), self.composer_account_id(scope), self.composer_models(scope)).cloned()
    }

    /// The account of the composer's model's agent the thread works with.
    pub fn composer_account(&self, scope: &ComposerScope) -> Option<AgentAccount> {
        let model = self.composer_model(scope)?;
        self.composer_server(scope)?.account(self.composer_account_id(scope), model.agent).cloned()
    }

    /// The model the composer shows, with the account when its agent has more than one.
    pub fn composer_model_label(&self, scope: &ComposerScope) -> Option<String> {
        let model = self.composer_model(scope)?;
        let account = self.composer_account_id(scope);
        let label = self.composer_server(scope).map(|server| server.label(&model, account));
        Some(label.unwrap_or_else(|| model.name.clone()))
    }

    /// The model's short name, without its account.
    pub fn composer_model_short_name(&self, scope: &ComposerScope) -> Option<String> {
        let model = self.composer_model(scope)?;
        let short = self.composer_server(scope).map(|server| server.short_name(&model).to_string());
        Some(short.unwrap_or_else(|| model.name.clone()))
    }

    /// The gateway's mark after the composer's model: it runs through the gateway, pinned or not.
    pub fn composer_gateway_mark(&self, scope: &ComposerScope) -> GatewayMark {
        let Some(model) = self.composer_model(scope) else { return GatewayMark::Hidden };
        let Some(server) = self.composer_server(scope) else { return GatewayMark::Hidden };
        let account = self.composer_account_id(scope);
        GatewayMark::of(server.runs_through_gateway(account, model.agent), server.runs_pinned(account, model.agent))
    }

    /// What the model picker lists for the composer, as `model_choices` gives them.
    pub fn composer_choices(&self, scope: &ComposerScope) -> Vec<ModelChoices> {
        let Some(server) = self.composer_server(scope) else { return Vec::new() };
        model_choices(server, self.composer_models(scope))
    }

    /// The effort the thread or the draft runs at: "" where the agent applies its own default.
    pub fn composer_effort(&self, scope: &ComposerScope) -> Option<String> {
        let effort = match self.composer_thread(scope) {
            Some(thread) => thread.next().effort,
            None => self.composer_draft(scope).and_then(|draft| draft.effort.clone()),
        };
        let model = self.composer_model(scope)?;
        if model.efforts.is_empty() {
            return None;
        }
        if let Some(effort) = effort.filter(|effort| model.efforts.contains(effort)) {
            return Some(effort);
        }
        Some(model.default_effort.clone().unwrap_or_default())
    }

    /// The context window the thread or the draft runs with, when its model offers more than one.
    pub fn composer_context(&self, scope: &ComposerScope) -> Option<ModelContext> {
        let id = self.composer_model_id(scope);
        self.composer_model(scope)?.context(id.as_deref()).cloned()
    }

    pub fn composer_access(&self, scope: &ComposerScope) -> Access {
        self.composer_thread(scope)
            .map(|thread| thread.access)
            .or_else(|| self.composer_draft(scope).map(|draft| draft.access))
            .unwrap_or(Access::Full)
    }

    /// How much of its context window the composer's agent session takes, or an empty bar until
    /// it has one.
    pub fn composer_context_fill(&self, scope: &ComposerScope) -> ContextFill {
        let fill = match scope {
            ComposerScope::Main => self.selected_thread().and(self.context.clone()),
            ComposerScope::SideChat(_) => self.scoped_side_chat(scope).and_then(|side_chat| side_chat.context.clone()),
        };
        fill.unwrap_or_else(ContextFill::empty)
    }
}

/// A section of the model picker: its agent's name or its models' provider's, its account's name
/// where the agent has more than one, the account, and the models it runs.
pub type ModelChoices = (String, Option<String>, AgentAccount, Vec<ModelInfo>);

/// What the model picker lists of the server's `models`: each account with its agent's models,
/// titled with its agent's name, and named when its agent has more than one. The models of an agent
/// with several providers are listed by provider, titled with its name. Each agent's account that a
/// new thread would start on comes first. The Gateway account goes unnamed, as the gateway's symbol
/// follows its title.
pub fn model_choices<'a>(server: &Server, models: impl IntoIterator<Item = &'a ModelInfo>) -> Vec<ModelChoices> {
    let models: Vec<&ModelInfo> = models.into_iter().collect();
    let place = |account: &&AgentAccount| {
        server.accounts_by_room.iter().position(|id| id == &account.id).unwrap_or(server.accounts_by_room.len())
    };
    AGENTS
        .into_iter()
        .filter(|agent| models.iter().any(|model| model.agent == *agent))
        .flat_map(|agent| {
            let mut accounts = server.accounts(agent);
            accounts.sort_by_key(place);
            accounts
        })
        .flat_map(|account| {
            let several = server.accounts(account.agent).len() > 1;
            let name = (several && !account.gateway).then(|| account.name.clone());
            let offered: Vec<&ModelInfo> = models.iter().copied().filter(|model| model.runs_under(account)).collect();
            let mut providers: Vec<Option<&str>> = Vec::new();
            for model in &offered {
                if !providers.contains(&model.provider.as_deref()) {
                    providers.push(model.provider.as_deref());
                }
            }
            let section = |provider: Option<&str>| {
                let title = provider.unwrap_or_else(|| agent_name(account.agent)).to_string();
                let models = offered.iter().filter(|model| model.provider.as_deref() == provider);
                (title, name.clone(), account.clone(), models.map(|model| (*model).clone()).collect())
            };
            providers.into_iter().map(section).collect::<Vec<_>>()
        })
        .collect()
}
