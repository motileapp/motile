//! The bots and the group chats of every server. Each one's chat is kept among the threads, so
//! that it opens, sends, stops and shows as a thread does, and is listed beside them; what only a
//! thread has never applies to it. The Mac app's `Bots.swift`.

use std::collections::HashMap;

use gpui_kit::prelude::*;
use motile_core::api::Section;
use motile_core::bots::groups::GroupView;
use motile_core::bots::{BotSection, BotView};
use motile_protocol::wire::{
    Access, AgentAccount, Bot, BotChange, BotColor, BotFace, BotFile, BotShape, GroupChange, MemoryFile, MemoryVersion,
    ModelInfo, NewBot, NewGroup, NewRoutine, Request, RoutineChange,
};

use super::sidebar::UNDO_FOR;
use super::{ComposerScope, Reply, Selection, Store, UndoKind, UndoNotice, preferences};
use crate::models::{Server, ThreadInfo, now};

/// What the store keeps of the bots and the group chats, and of the forms that make and change them.
#[derive(Default)]
pub struct Bots {
    pub bots: HashMap<String, BotView>,
    pub groups: HashMap<String, GroupView>,
    /// The New Bot page, while it is open.
    pub new_bot: Option<NewBotForm>,
    /// The bot whose settings are open.
    pub editing: Option<String>,
    /// The bot whose routine form is open.
    pub routine_bot: Option<String>,
    /// The routine that form changes; none when it makes a new one.
    pub editing_routine: Option<String>,
    /// The bot that waits for the user to say it may be deleted.
    pub deleting: Option<String>,
    /// The New Group Chat form, while it is open.
    pub new_group: Option<NewGroupForm>,
    /// The group chat whose settings are open.
    pub editing_group: Option<String>,
    /// The group chat that waits for the user to say it may be deleted.
    pub deleting_group: Option<String>,
    /// The servers of the bots and the group chats deleted here, hidden as the threads are.
    pub(super) deletions: HashMap<String, String>,
    pub(super) group_deletions: HashMap<String, String>,
    /// The deleted bots and group chats as their servers last had them, to bring back on undo.
    deleted: HashMap<String, BotView>,
    deleted_groups: HashMap<String, GroupView>,
}

pub(super) const BOT_DELETIONS: &str = "botDeletions";
pub(super) const GROUP_DELETIONS: &str = "groupDeletions";

/// The bot the New Bot page makes.
#[derive(Clone, PartialEq, Debug)]
pub struct NewBotForm {
    pub name: String,
    pub shape: BotShape,
    pub color: BotColor,
    /// The server it is made on, where there is a choice.
    pub server_id: Option<String>,
    /// The model picked for it, the account it runs under and its effort; until one is picked,
    /// the composer's last choices on its server.
    pub model: Option<String>,
    pub agent_account: Option<String>,
    pub effort: Option<String>,
    pub access: Access,
    /// Its model picker is open.
    pub picking: bool,
    /// Its server is making it.
    pub creating: bool,
}

impl NewBotForm {
    /// A bot of a face picked at random, made with `access`.
    pub fn new(name: String, server_id: Option<String>, access: Access) -> Self {
        Self {
            name,
            shape: BotShape::ALL[pick(BotShape::ALL.len())],
            color: BotColor::ALL[pick(BotColor::ALL.len())],
            server_id,
            model: None,
            agent_account: None,
            effort: None,
            access,
            picking: false,
            creating: false,
        }
    }

    pub fn trimmed_name(&self) -> &str {
        self.name.trim()
    }

    /// Makes it on another server, where the model picked for it may not run.
    pub fn move_to(&mut self, server_id: Option<String>) {
        self.server_id = server_id;
        self.model = None;
        self.agent_account = None;
        self.effort = None;
    }
}

/// What a new bot runs with: its model, the account it runs under, and its effort where the model
/// offers a choice.
pub struct NewBotRuns {
    pub model: ModelInfo,
    pub account: AgentAccount,
    pub effort: Option<String>,
}

/// The group chat the New Group Chat form makes: two or more bots of one server.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct NewGroupForm {
    pub server_id: Option<String>,
    /// Left empty, it is the members' names.
    pub title: String,
    /// The bots picked, in the order they answer.
    pub members: Vec<String>,
    pub creating: bool,
}

/// A number from 0 to `below`, for a new bot's face.
fn pick(below: usize) -> usize {
    let bytes = uuid::Uuid::new_v4();
    bytes.as_bytes()[0] as usize % below
}

/// The client's IANA time zone, which a new bot keeps its routines in.
pub fn time_zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into())
}

/// The bot's chat as the threads keep it, in the part of the sidebar the bot is in.
pub fn bot_chat(view: &BotView) -> ThreadInfo {
    let asleep = view.section == BotSection::Asleep;
    ThreadInfo {
        thread: view.bot.chat(),
        pick: None,
        server_id: view.server_id.clone(),
        unread: view.unread,
        woke: false,
        section: if view.section == BotSection::Working { Section::Working } else { Section::Active },
        deleting: view.deleting,
        children: view.children.clone(),
        moved: None,
        moving_to: None,
        read_only: false,
        out_of_reach: view.out_of_reach,
        forks: false,
        merges_into: None,
        goal_shown: view.goal_shown.clone(),
        asleep: asleep.then(|| view.bot.asleep_at.unwrap_or(view.bot.updated_at)),
    }
}

/// The bot put to rest at `at`, or woken with `None`, as its server will say it is once it has
/// done it: here at once, as an archived thread leaves at once.
fn resting_bot(mut view: BotView, at: Option<f64>, keep_place: bool) -> BotView {
    view.bot.asleep_at = at;
    view.section = match at {
        Some(_) => BotSection::Asleep,
        None if view.bot.busy() && !view.needs_you && !view.out_of_reach => BotSection::Working,
        None => BotSection::Active,
    };
    if at.is_none() && !keep_place {
        view.bot.position = view.bot.position.max(now());
    }
    view
}

/// The group chat put to rest at `at`, or woken with `None`, here at once as a bot is.
fn resting_group(mut view: GroupView, at: Option<f64>, keep_place: bool) -> GroupView {
    view.group.asleep_at = at;
    view.section = match at {
        Some(_) => BotSection::Asleep,
        None if view.group.running && !view.needs_you && !view.out_of_reach => BotSection::Working,
        None => BotSection::Active,
    };
    if at.is_none() && !keep_place {
        view.group.position = view.group.position.max(now());
    }
    view
}

/// The group chat's chat as the threads keep it, in the part of the sidebar the group is in.
pub fn group_chat(view: &GroupView) -> ThreadInfo {
    let asleep = view.section == BotSection::Asleep;
    ThreadInfo {
        thread: view.group.chat(),
        pick: None,
        server_id: view.server_id.clone(),
        unread: view.unread,
        woke: false,
        section: if view.section == BotSection::Working { Section::Working } else { Section::Active },
        deleting: false,
        children: None,
        moved: None,
        moving_to: None,
        read_only: false,
        out_of_reach: view.out_of_reach,
        forks: false,
        merges_into: None,
        goal_shown: None,
        asleep: asleep.then(|| view.group.asleep_at.unwrap_or(view.group.updated_at)),
    }
}

impl Store {
    // The core's events

    /// All of a server's bots, in place of what it had.
    pub(super) fn apply_bots(&mut self, server_id: &str, views: Vec<BotView>, cx: &mut Context<Self>) {
        let shown = self.bots.bots.values().map(|old| (&old.bot.id, &old.server_id));
        let gone: Vec<String> = shown
            .chain(&self.bots.deletions)
            .filter(|(id, server)| *server == server_id && !views.iter().any(|view| view.bot.id == **id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.remove_bot(&id, cx);
        }
        for view in views {
            self.put_bot(view);
        }
        self.mark_open_thread_seen();
        self.restore_selection(cx);
    }

    pub(super) fn upsert_bot(&mut self, view: BotView) {
        if self.bots.bots.get(&view.bot.id) == Some(&view) {
            return;
        }
        self.put_bot(view);
        self.mark_open_thread_seen();
    }

    fn put_bot(&mut self, view: BotView) {
        if self.bots.deletions.contains_key(&view.bot.id) {
            self.bots.deleted.insert(view.bot.id.clone(), view);
            return;
        }
        let chat = bot_chat(&view);
        let id = chat.id.clone();
        self.bots.bots.insert(view.bot.id.clone(), view);
        self.set_thread(Some(chat), &id);
    }

    pub(super) fn remove_bot(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        self.forget_bot_deletion(bot_id);
        self.hide_bot(bot_id, cx);
    }

    /// Takes the bot out of every list and out of view.
    fn hide_bot(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.bots.bots.remove(bot_id) else { return };
        for id in [&mut self.bots.editing, &mut self.bots.routine_bot, &mut self.bots.deleting] {
            if id.as_deref() == Some(bot_id) {
                *id = None;
            }
        }
        self.bot_gone(bot_id, cx);
        self.remove_thread(&view.bot.chat_id, cx);
    }

    pub(super) fn apply_groups(&mut self, server_id: &str, views: Vec<GroupView>, cx: &mut Context<Self>) {
        let shown = self.bots.groups.values().map(|old| (&old.group.id, &old.server_id));
        let gone: Vec<String> = shown
            .chain(&self.bots.group_deletions)
            .filter(|(id, server)| *server == server_id && !views.iter().any(|view| view.group.id == **id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.remove_group(&id, cx);
        }
        for view in views {
            self.put_group(view);
        }
        self.mark_open_thread_seen();
        self.restore_selection(cx);
    }

    pub(super) fn upsert_group(&mut self, view: GroupView) {
        if self.bots.groups.get(&view.group.id) == Some(&view) {
            return;
        }
        self.put_group(view);
        self.mark_open_thread_seen();
    }

    fn put_group(&mut self, view: GroupView) {
        if self.bots.group_deletions.contains_key(&view.group.id) {
            self.bots.deleted_groups.insert(view.group.id.clone(), view);
            return;
        }
        let chat = group_chat(&view);
        let id = chat.id.clone();
        self.bots.groups.insert(view.group.id.clone(), view);
        self.set_thread(Some(chat), &id);
    }

    pub(super) fn remove_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.forget_group_deletion(group_id);
        self.hide_group(group_id, cx);
    }

    /// Takes the group chat out of every list and out of view.
    fn hide_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.bots.groups.remove(group_id) else { return };
        for id in [&mut self.bots.editing_group, &mut self.bots.deleting_group] {
            if id.as_deref() == Some(group_id) {
                *id = None;
            }
        }
        self.remove_thread(&view.group.chat_id, cx);
    }

    // Deleting, with an offer to undo it

    /// Hides the bot at once, and deletes it with its chat and its home folder on its server once
    /// the offer to undo it goes.
    pub fn delete_bot(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        let Some(bot) = self.bot(bot_id).cloned() else { return };
        // The offer this one replaces sends its deletions, which this one's must not join.
        self.end_undo();
        let chat_id = bot.bot.chat_id.clone();
        let was_open = self.selection == Selection::Thread(chat_id.clone());
        if let Some(chat) = self.threads.get(&chat_id).cloned() {
            self.leave(&[chat], cx);
        }
        self.bots.deletions.insert(bot_id.to_string(), bot.server_id.clone());
        self.save_bot_deletions();
        self.bots.deleted.insert(bot_id.to_string(), bot);
        self.hide_bot(bot_id, cx);
        let kind = UndoKind::DeleteBot { bot_id: bot_id.to_string(), was_open };
        self.show_undo(UndoNotice { kind, thread_ids: vec![chat_id], text: "Deleted".to_string() }, UNDO_FOR, cx);
    }

    /// Hides the group chat at once, and deletes it on its server once the offer to undo it goes.
    /// Its bots stay.
    pub fn delete_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let Some(group) = self.group(group_id).cloned() else { return };
        self.end_undo();
        let chat_id = group.group.chat_id.clone();
        let was_open = self.selection == Selection::Thread(chat_id.clone());
        if let Some(chat) = self.threads.get(&chat_id).cloned() {
            self.leave(&[chat], cx);
        }
        self.bots.group_deletions.insert(group_id.to_string(), group.server_id.clone());
        self.save_group_deletions();
        self.bots.deleted_groups.insert(group_id.to_string(), group);
        self.hide_group(group_id, cx);
        let kind = UndoKind::DeleteGroup { group_id: group_id.to_string(), was_open };
        self.show_undo(UndoNotice { kind, thread_ids: vec![chat_id], text: "Deleted".to_string() }, UNDO_FOR, cx);
    }

    pub(super) fn restore_deleted_bot(&mut self, bot_id: &str) {
        let view = self.bots.deleted.remove(bot_id);
        self.forget_bot_deletion(bot_id);
        let Some(view) = view else { return };
        self.put_bot(view);
    }

    pub(super) fn restore_deleted_group(&mut self, group_id: &str) {
        let view = self.bots.deleted_groups.remove(group_id);
        self.forget_group_deletion(group_id);
        let Some(view) = view else { return };
        self.put_group(view);
    }

    fn forget_bot_deletion(&mut self, bot_id: &str) {
        self.bots.deleted.remove(bot_id);
        if self.bots.deletions.remove(bot_id).is_some() {
            self.save_bot_deletions();
        }
    }

    fn forget_group_deletion(&mut self, group_id: &str) {
        self.bots.deleted_groups.remove(group_id);
        if self.bots.group_deletions.remove(group_id).is_some() {
            self.save_group_deletions();
        }
    }

    fn save_bot_deletions(&mut self) {
        let deletions = self.bots.deletions.clone();
        self.prefs.set(BOT_DELETIONS, deletions);
    }

    fn save_group_deletions(&mut self) {
        let deletions = self.bots.group_deletions.clone();
        self.prefs.set(GROUP_DELETIONS, deletions);
    }

    /// Forgets the bots and the group chats deleted here, for the account signed out of.
    pub(super) fn forget_bot_deletions(&mut self) {
        self.bots.deletions.clear();
        self.bots.group_deletions.clear();
        self.bots.deleted.clear();
        self.bots.deleted_groups.clear();
        self.save_bot_deletions();
        self.save_group_deletions();
    }

    // Lookups

    pub fn bot(&self, id: &str) -> Option<&BotView> {
        self.bots.bots.get(id)
    }

    pub fn group(&self, id: &str) -> Option<&GroupView> {
        self.bots.groups.get(id)
    }

    /// The bot whose chat this is.
    pub fn bot_of_chat(&self, chat_id: &str) -> Option<&BotView> {
        self.threads.get(chat_id)?.bot_id().and_then(|id| self.bots.bots.get(id))
    }

    /// The group chat whose chat this is.
    pub fn group_of_chat(&self, chat_id: &str) -> Option<&GroupView> {
        self.threads.get(chat_id)?.group_id().and_then(|id| self.bots.groups.get(id))
    }

    /// The open bot.
    pub fn selected_bot(&self) -> Option<&BotView> {
        self.selected_thread()?.bot_id().and_then(|id| self.bots.bots.get(id))
    }

    /// The open group chat.
    pub fn selected_group(&self) -> Option<&GroupView> {
        self.selected_thread()?.group_id().and_then(|id| self.bots.groups.get(id))
    }

    /// Whether a bot or a group chat is open, in place of a thread.
    pub fn chat_open(&self) -> bool {
        self.selected_thread().is_some_and(ThreadInfo::is_chat)
    }

    /// The sleeping bots' and group chats' chats, the last to fall asleep first.
    pub fn sleeping_chats(&self) -> &[ThreadInfo] {
        &self.lists.sleeping
    }

    /// The bots of a server, by name, for picking a group chat's members.
    pub fn bots_of_server(&self, server_id: &str) -> Vec<&BotView> {
        let mut bots: Vec<&BotView> =
            self.bots.bots.values().filter(|view| view.server_id == server_id && !view.deleting).collect();
        bots.sort_by_key(|bot| bot.bot.name.to_lowercase());
        bots
    }

    /// The servers a bot can be made on: the connected ones, the composer's first.
    pub fn bot_servers(&self) -> Vec<&Server> {
        let current = self.composer_server(&ComposerScope::Main).map(|server| server.id.clone());
        let mut servers: Vec<&Server> = self.live_servers().filter(|server| server.connected()).collect();
        servers.sort_by_key(|server| Some(&server.id) != current.as_ref());
        servers
    }

    /// The servers a group chat can be made on: the connected ones with two bots or more.
    pub fn group_servers(&self) -> Vec<&Server> {
        self.bot_servers().into_iter().filter(|server| self.bots_of_server(&server.id).len() >= 2).collect()
    }

    /// The line under a bot's name in its header: what it is for, and its server.
    pub fn bot_subtitle(&self, bot: &BotView) -> String {
        let server = self.server(Some(&bot.server_id)).map(|server| server.short_name.as_str());
        [bot.bot.description.as_str(), server.unwrap_or_default()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    // Making and changing bots

    /// Opens the New Bot page, named as given, on the server the last bot was made on.
    pub fn open_new_bot(&mut self, name: String) {
        self.close_route();
        self.set_panel_open(false);
        let last = self.preferences.string(preferences::NEW_BOT_SERVER);
        let servers = self.bot_servers();
        let server = servers.iter().find(|server| Some(&server.id) == last.as_ref()).or(servers.first());
        let server_id = server.map(|server| server.id.clone());
        self.bots.new_bot = Some(self.remembered_new_bot(name, server_id));
    }

    /// A new bot on `server_id` with the access the last one was made with; it runs the last one's
    /// model there.
    pub fn remembered_new_bot(&self, name: String, server_id: Option<String>) -> NewBotForm {
        let access = self.preferences.get(preferences::NEW_BOT_ACCESS).unwrap_or(Access::Auto);
        NewBotForm::new(name, server_id, access)
    }

    /// The server a new bot is made on: its own, or the first it can be made on.
    pub fn new_bot_server(&self, form: &NewBotForm) -> Option<&Server> {
        let first = self.bot_servers().first().map(|server| server.id.clone());
        self.server(form.server_id.as_deref().or(first.as_deref()))
    }

    /// What a new bot runs with on `server`: what was picked for it, else the last bot's there,
    /// else the composer's last choices there, else the first model offered. It keeps the account
    /// only where its model runs under it.
    pub fn new_bot_runs(&self, form: &NewBotForm, server: &Server) -> Option<NewBotRuns> {
        let remembered = |bot: String, composer: String| {
            self.preferences.string(&bot).or_else(|| self.preferences.string(&composer))
        };
        let id = &server.id;
        let model =
            form.model.clone().or_else(|| remembered(preferences::new_bot_model(id), preferences::new_model(id)));
        let account = form
            .agent_account
            .clone()
            .or_else(|| remembered(preferences::new_bot_agent_account(id), preferences::new_agent_account(id)));
        let (model, account) = server.runs(model.as_deref(), account.as_deref())?;
        let effort =
            form.effort.clone().or_else(|| remembered(preferences::new_bot_effort(id), preferences::new_effort(id)));
        let effort = (!model.efforts.is_empty()).then(|| match effort {
            Some(effort) if model.efforts.contains(&effort) => effort,
            _ => model.default_effort.clone().unwrap_or_default(),
        });
        Some(NewBotRuns { model: model.clone(), account: account.clone(), effort })
    }

    /// Makes the bot on its server with the composer's last choices there, and opens it once its
    /// server has it; its greeting comes from the server. Without `form`, the New Bot page's.
    pub fn create_bot(&mut self, form: Option<NewBotForm>) {
        let from_page = form.is_none();
        let Some(mut form) = form.or_else(|| self.bots.new_bot.clone()) else { return };
        let name = form.trimmed_name().to_string();
        if form.creating || name.is_empty() {
            return;
        }
        let Some(server) = self.new_bot_server(&form).cloned() else { return };
        let Some(runs) = self.new_bot_runs(&form, &server) else { return };
        form.creating = true;
        form.picking = false;
        if from_page {
            self.bots.new_bot = Some(form.clone());
        }
        let bot = NewBot {
            id: Some(uuid::Uuid::new_v4().to_string()),
            name,
            face: BotFace { shape: form.shape, color: form.color },
            agent: runs.model.agent,
            agent_account: Some(runs.account.id),
            model: Some(runs.model.id),
            effort: runs.effort,
            access: form.access,
            time_zone: time_zone(),
        };
        let server_id = server.id.clone();
        let made_with = bot.clone();
        self.request_then(&server.id, Request::CreateBot { bot }, move |store, reply: Reply, cx| {
            let made = reply.map(|answer| serde_json::from_value::<Bot>(answer["bot"].clone()));
            match made {
                Ok(Ok(bot)) => {
                    if !store.bots.bots.contains_key(&bot.id) {
                        store.put_bot(motile_core::bots::view(&server_id, &bot, None, false, None));
                    }
                    store.remember_new_bot(&server_id, &made_with);
                    if from_page {
                        store.bots.new_bot = None;
                    }
                    store.select(Selection::Thread(bot.chat_id.clone()), cx);
                    store.sidebar.revealed_thread_id = Some(bot.chat_id);
                    store.focus_composer(&ComposerScope::Main);
                }
                Ok(Err(error)) => {
                    store.stop_creating_bot(from_page);
                    store.fail(error.to_string());
                }
                Err(error) => {
                    store.stop_creating_bot(from_page);
                    store.fail(error);
                }
            }
            cx.notify();
        });
    }

    /// Keeps what a bot was made with for the next one: its server, its access, and its model,
    /// account and effort on that server.
    fn remember_new_bot(&mut self, server_id: &str, bot: &NewBot) {
        self.set_preference(preferences::NEW_BOT_SERVER, server_id);
        self.set_preference(preferences::NEW_BOT_ACCESS, bot.access);
        self.set_preference(&preferences::new_bot_model(server_id), &bot.model);
        self.set_preference(&preferences::new_bot_agent_account(server_id), &bot.agent_account);
        self.set_preference(&preferences::new_bot_effort(server_id), &bot.effort);
    }

    fn stop_creating_bot(&mut self, from_page: bool) {
        if let Some(form) = self.bots.new_bot.as_mut().filter(|_| from_page) {
            form.creating = false;
        }
    }

    /// Changes the bot's settings on its server.
    pub fn update_bot(&mut self, bot_id: &str, change: BotChange) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        self.request(&server_id, Request::UpdateBot { bot_id: bot_id.to_string(), change });
    }

    /// Puts the bot to sleep: from the sidebar, the open one gives way to the next one listed.
    pub fn sleep_bot(&mut self, bot_id: &str, from_sidebar: bool, cx: &mut Context<Self>) {
        let Some(bot) = self.bot(bot_id).filter(|bot| bot.bot.asleep_at.is_none()).cloned() else { return };
        if from_sidebar && let Some(chat) = self.threads.get(&bot.bot.chat_id).cloned() {
            self.leave(&[chat], cx);
        }
        let (server_id, chat_id) = (bot.server_id.clone(), bot.bot.chat_id.clone());
        self.put_bot(resting_bot(bot, Some(now()), false));
        self.request(&server_id, Request::SleepBot { bot_id: bot_id.to_string() });
        self.show_rested(chat_id, cx);
    }

    /// Wakes the bot to the top of the list, or where it was before it rested with `keep_place`.
    pub fn wake_bot(&mut self, bot_id: &str, keep_place: bool) {
        let Some(bot) = self.bot(bot_id).filter(|bot| bot.bot.asleep_at.is_some()).cloned() else { return };
        self.end_undo();
        let server_id = bot.server_id.clone();
        self.put_bot(resting_bot(bot, None, keep_place));
        self.request(&server_id, Request::WakeBot { bot_id: bot_id.to_string(), keep_place });
    }

    pub fn set_bot_muted(&mut self, bot_id: &str, muted: bool) {
        self.update_bot(bot_id, BotChange { muted: Some(muted), ..Default::default() });
    }

    /// Opens the bot's settings, a page in place of the chat, for any other page shown.
    pub fn open_bot_settings(&mut self, bot_id: &str) {
        self.close_panel();
        self.close_route();
        self.bots.editing = Some(bot_id.to_string());
    }

    /// Sleeps the open bot or group chat, or wakes it: what Archive does for a thread.
    pub fn toggle_chat_asleep(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(bot) = self.selected_bot().map(|bot| (bot.bot.id.clone(), bot.bot.asleep_at.is_some())) {
            match bot.1 {
                true => self.wake_bot(&bot.0, false),
                false => self.sleep_bot(&bot.0, true, cx),
            }
            return true;
        }
        if let Some(group) =
            self.selected_group().map(|group| (group.group.id.clone(), group.group.asleep_at.is_some()))
        {
            match group.1 {
                true => self.wake_group(&group.0, false),
                false => self.sleep_group(&group.0, true, cx),
            }
            return true;
        }
        false
    }

    /// Moves a bot's or a group chat's chat among the threads of its list, to `position`.
    pub(super) fn move_chat(&mut self, chat: &ThreadInfo, position: f64) {
        let working = chat.section == Section::Working;
        if let Some(bot_id) = chat.bot_id() {
            let change = match working {
                true => BotChange { working_position: Some(position), ..Default::default() },
                false => BotChange { position: Some(position), ..Default::default() },
            };
            return self.update_bot(bot_id, change);
        }
        if let Some(group_id) = chat.group_id() {
            let change = match working {
                true => GroupChange { working_position: Some(position), ..Default::default() },
                false => GroupChange { position: Some(position), ..Default::default() },
            };
            self.update_group(group_id, change);
        }
    }

    // A bot's routines and files

    pub fn enable_routine(&mut self, bot_id: &str, routine_id: &str, enabled: bool) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let (bot_id, routine_id) = (bot_id.to_string(), routine_id.to_string());
        self.request(&server_id, Request::EnableRoutine { bot_id, routine_id, enabled });
    }

    pub fn run_routine(&mut self, bot_id: &str, routine_id: &str) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let (bot_id, routine_id) = (bot_id.to_string(), routine_id.to_string());
        self.request(&server_id, Request::RunRoutine { bot_id, routine_id });
    }

    pub fn delete_routine(&mut self, bot_id: &str, routine_id: &str) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let (bot_id, routine_id) = (bot_id.to_string(), routine_id.to_string());
        self.request(&server_id, Request::DeleteRoutine { bot_id, routine_id });
    }

    /// Opens the routine form on the routine, or on a new one.
    pub fn open_routine_form(&mut self, bot_id: &str, routine_id: Option<&str>) {
        self.bots.routine_bot = Some(bot_id.to_string());
        self.bots.editing_routine = routine_id.map(str::to_string);
    }

    pub fn close_routine_form(&mut self) {
        self.bots.routine_bot = None;
        self.bots.editing_routine = None;
    }

    /// Changes what `change` says of the routine. `done` hears whether its server took it.
    pub fn update_routine(
        &mut self,
        bot_id: &str,
        routine_id: &str,
        change: RoutineChange,
        done: impl FnOnce(&mut Store, bool, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::UpdateRoutine { bot_id: bot_id.to_string(), routine_id: routine_id.to_string(), change };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let changed = reply.is_ok();
            if let Err(error) = reply {
                store.fail(error);
            }
            done(store, changed, cx);
            cx.notify();
        });
    }

    /// Makes a routine for the bot. `done` hears whether its server took it.
    pub fn create_routine(
        &mut self,
        bot_id: &str,
        mut routine: NewRoutine,
        done: impl FnOnce(&mut Store, bool, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        routine.id = Some(uuid::Uuid::new_v4().to_string());
        let request = Request::CreateRoutine { bot_id: bot_id.to_string(), routine };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let made = reply.is_ok();
            if let Err(error) = reply {
                store.fail(error);
            }
            done(store, made, cx);
            cx.notify();
        });
    }

    /// Reads the bot's `AGENTS.md`.
    pub fn read_bot_file(
        &mut self,
        bot_id: &str,
        file: BotFile,
        then: impl FnOnce(&mut Store, Result<String, String>, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        self.request_then(
            &server_id,
            Request::ReadBotFile { bot_id: bot_id.to_string(), file },
            move |store, reply, cx| {
                let text = reply
                    .map(|answer| answer["text"].as_str().unwrap_or_default().to_string())
                    .map_err(|error| error.message);
                then(store, text, cx);
                cx.notify();
            },
        );
    }

    /// Writes the bot's `AGENTS.md`. `done` hears whether it was written.
    pub fn write_bot_file(
        &mut self,
        bot_id: &str,
        file: BotFile,
        text: String,
        done: impl FnOnce(&mut Store, bool, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::WriteBotFile { bot_id: bot_id.to_string(), file, text };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let written = reply.is_ok();
            if let Err(error) = reply {
                store.fail(error);
            }
            done(store, written, cx);
            cx.notify();
        });
    }

    /// The bot's memory files: `MEMORY.md`, its topics by name, then the journal's months, the
    /// latest first.
    pub fn memory_files(
        &mut self,
        bot_id: &str,
        then: impl FnOnce(&mut Store, Result<Vec<MemoryFile>, String>, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::BotMemoryFiles { bot_id: bot_id.to_string() };
        let command = motile_core::api::Command::Request { server_id, request };
        let read = |mut answer: serde_json::Value| {
            serde_json::from_value::<Vec<MemoryFile>>(answer["files"].take()).unwrap_or_default()
        };
        self.ask_read(command, read, move |store, files, cx| {
            then(store, files.map_err(|error| error.message), cx);
            cx.notify();
        });
    }

    /// One of the bot's memory files, by its path: of a journal's month, its latest `entries`. `then`
    /// gets its text and how many earlier entries it leaves out.
    pub fn read_memory(
        &mut self,
        bot_id: &str,
        path: &str,
        entries: Option<u32>,
        then: impl FnOnce(&mut Store, Result<(String, u32), String>, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::ReadBotMemory { bot_id: bot_id.to_string(), path: path.to_string(), entries };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let text = reply
                .map(|answer| {
                    let text = answer["text"].as_str().unwrap_or_default().to_string();
                    (text, answer["earlier"].as_u64().unwrap_or_default() as u32)
                })
                .map_err(|error| error.message);
            then(store, text, cx);
            cx.notify();
        });
    }

    /// Writes `MEMORY.md` or a topic, unless it no longer has `base`, the text the edit began from.
    /// `done` hears whether it was written.
    pub fn write_memory(
        &mut self,
        bot_id: &str,
        path: &str,
        text: String,
        base: Option<String>,
        done: impl FnOnce(&mut Store, bool, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::WriteBotMemory { bot_id: bot_id.to_string(), path: path.to_string(), text, base };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let written = reply.is_ok();
            if let Err(error) = reply {
                store.fail(error);
            }
            done(store, written, cx);
            cx.notify();
        });
    }

    /// The versions of the bot's memory its server keeps, the latest first.
    pub fn memory_history(
        &mut self,
        bot_id: &str,
        then: impl FnOnce(&mut Store, Result<Vec<MemoryVersion>, String>, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::BotMemoryHistory { bot_id: bot_id.to_string() };
        let command = motile_core::api::Command::Request { server_id, request };
        let read = |mut answer: serde_json::Value| {
            serde_json::from_value::<Vec<MemoryVersion>>(answer["versions"].take()).unwrap_or_default()
        };
        self.ask_read(command, read, move |store, versions, cx| {
            then(store, versions.map_err(|error| error.message), cx);
            cx.notify();
        });
    }

    /// The text of a version of the bot's memory.
    pub fn read_memory_version(
        &mut self,
        bot_id: &str,
        version_id: i64,
        then: impl FnOnce(&mut Store, Result<String, String>, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::ReadMemoryVersion { bot_id: bot_id.to_string(), version_id };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let text = reply
                .map(|answer| answer["text"].as_str().unwrap_or_default().to_string())
                .map_err(|error| error.message);
            then(store, text, cx);
            cx.notify();
        });
    }

    /// Writes a version of the bot's memory back to its file. `done` hears whether it was.
    pub fn restore_memory_version(
        &mut self,
        bot_id: &str,
        version_id: i64,
        done: impl FnOnce(&mut Store, bool, &mut Context<Store>) + 'static,
    ) {
        let Some(server_id) = self.bot(bot_id).map(|bot| bot.server_id.clone()) else { return };
        let request = Request::RestoreMemoryVersion { bot_id: bot_id.to_string(), version_id };
        self.request_then(&server_id, request, move |store, reply, cx| {
            let restored = reply.is_ok();
            if let Err(error) = reply {
                store.fail(error);
            }
            done(store, restored, cx);
            cx.notify();
        });
    }

    // Group chats

    /// Opens the New Group Chat form, with `members` picked, on their server or the first one
    /// that has two bots.
    pub fn open_new_group(&mut self, members: Vec<String>) {
        let server_id = members
            .first()
            .and_then(|id| self.bot(id))
            .map(|bot| bot.server_id.clone())
            .or_else(|| self.group_servers().first().map(|server| server.id.clone()));
        self.bots.new_group = Some(NewGroupForm { server_id, members, ..NewGroupForm::default() });
    }

    /// Makes the group chat of the form's bots and opens it once its server has it.
    pub fn create_group(&mut self) {
        let Some(form) = self.bots.new_group.as_mut() else { return };
        let Some(server_id) = form.server_id.clone() else { return };
        if form.creating || form.members.len() < 2 {
            return;
        }
        form.creating = true;
        let title = Some(form.title.trim().to_string()).filter(|title| !title.is_empty());
        let group = NewGroup { id: Some(uuid::Uuid::new_v4().to_string()), title, members: form.members.clone() };
        let server = server_id.clone();
        self.request_then(&server_id, Request::CreateGroup { group }, move |store, reply, cx| {
            let made =
                reply.map(|answer| serde_json::from_value::<motile_protocol::wire::GroupChat>(answer["group"].clone()));
            match made {
                Ok(Ok(group)) => {
                    if !store.bots.groups.contains_key(&group.id) {
                        let bots: HashMap<String, Bot> =
                            store.bots.bots.values().map(|view| (view.bot.id.clone(), view.bot.clone())).collect();
                        store.put_group(motile_core::bots::groups::view(&server, &group, &bots, None, false));
                    }
                    store.bots.new_group = None;
                    store.select(Selection::Thread(group.chat_id.clone()), cx);
                    store.sidebar.revealed_thread_id = Some(group.chat_id);
                    store.focus_composer(&ComposerScope::Main);
                }
                Ok(Err(error)) => {
                    store.stop_creating_group();
                    store.fail(error.to_string());
                }
                Err(error) => {
                    store.stop_creating_group();
                    store.fail(error);
                }
            }
            cx.notify();
        });
    }

    fn stop_creating_group(&mut self) {
        if let Some(form) = self.bots.new_group.as_mut() {
            form.creating = false;
        }
    }

    pub fn update_group(&mut self, group_id: &str, change: GroupChange) {
        let Some(server_id) = self.group(group_id).map(|group| group.server_id.clone()) else { return };
        self.request(&server_id, Request::UpdateGroup { group_id: group_id.to_string(), change });
    }

    pub fn sleep_group(&mut self, group_id: &str, from_sidebar: bool, cx: &mut Context<Self>) {
        let Some(group) = self.group(group_id).filter(|group| group.group.asleep_at.is_none()).cloned() else {
            return;
        };
        if from_sidebar && let Some(chat) = self.threads.get(&group.group.chat_id).cloned() {
            self.leave(&[chat], cx);
        }
        let (server_id, chat_id) = (group.server_id.clone(), group.group.chat_id.clone());
        self.put_group(resting_group(group, Some(now()), false));
        self.request(&server_id, Request::SleepGroup { group_id: group_id.to_string() });
        self.show_rested(chat_id, cx);
    }

    fn show_rested(&mut self, chat_id: String, cx: &mut Context<Self>) {
        let notice = UndoNotice { kind: UndoKind::Rest, thread_ids: vec![chat_id], text: "Rested".to_string() };
        self.show_undo(notice, UNDO_FOR, cx);
    }

    pub fn wake_group(&mut self, group_id: &str, keep_place: bool) {
        let Some(group) = self.group(group_id).filter(|group| group.group.asleep_at.is_some()).cloned() else {
            return;
        };
        self.end_undo();
        let server_id = group.server_id.clone();
        self.put_group(resting_group(group, None, keep_place));
        self.request(&server_id, Request::WakeGroup { group_id: group_id.to_string(), keep_place });
    }

    pub fn set_group_muted(&mut self, group_id: &str, muted: bool) {
        self.update_group(group_id, GroupChange { muted: Some(muted), ..Default::default() });
    }

    /// Opens the group chat's settings, a page in place of the chat, for any other page shown.
    pub fn open_group_settings(&mut self, group_id: &str) {
        self.close_panel();
        self.close_route();
        self.bots.editing_group = Some(group_id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::Agent;

    fn bot(asleep_at: Option<f64>) -> Bot {
        Bot {
            id: "scout".into(),
            chat_id: "chat".into(),
            name: "Scout".into(),
            description: String::new(),
            face: BotFace { shape: BotShape::Circle, color: BotColor::Blue },
            time_zone: "UTC".into(),
            home: "/home/me/.motile/bots/scout".into(),
            agent: Agent::Claude,
            agent_account: String::new(),
            model: None,
            effort: None,
            access: Access::Auto,
            created_at: 1.,
            updated_at: 2.,
            asleep_at,
            muted: false,
            position: 3.,
            working_position: 3.,
            running: false,
            monitoring: false,
            agents: 0,
            memory_changed_at: 0.,
            needs_approval: false,
            asking: None,
            turn_ended_at: None,
            last_run: None,
            interruption: None,
            dialogs: Vec::new(),
            goal: None,
            latest: None,
            rev: 0,
            routines: Vec::new(),
            running_routine: None,
            pages: Vec::new(),
            own_screen: false,
            holds_screen: false,
        }
    }

    #[test]
    fn a_bots_chat_is_its_chat_named_as_it_and_asleep_while_it_sleeps() {
        let awake = bot_chat(&motile_core::bots::view("studio", &bot(None), None, false, None));
        assert_eq!((awake.id.as_str(), awake.title.as_str(), awake.bot_id()), ("chat", "Scout", Some("scout")));
        assert_eq!((awake.section, awake.asleep, awake.listed_at()), (Section::Active, None, 3.));
        assert!(awake.is_chat());

        let asleep = bot_chat(&motile_core::bots::view("studio", &bot(Some(9.)), None, false, None));
        assert_eq!((asleep.asleep, asleep.listed_at()), (Some(9.), 9.));
    }
}
