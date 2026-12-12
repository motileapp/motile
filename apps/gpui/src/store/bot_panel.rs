//! What the right panel shows of an open bot or group chat: its own tabs in place of a thread's.

use motile_core::screen::screen_id;

use super::Store;
use crate::panel::state::{PanelTab, PanelTarget};

impl Store {
    /// The right panel's target while a bot or a group chat is open.
    pub(super) fn chat_panel_target(&self) -> Option<PanelTarget> {
        let (chat_id, server_id, name) = match (self.selected_bot(), self.selected_group()) {
            (Some(bot), _) => (bot.bot.chat_id.clone(), bot.server_id.clone(), bot.bot.name.clone()),
            (None, Some(group)) => (group.group.chat_id.clone(), group.server_id.clone(), group.group.title.clone()),
            (None, None) => return None,
        };
        Some(PanelTarget {
            key: chat_id.clone(),
            server_id,
            project_id: String::new(),
            thread_id: Some(chat_id),
            name,
            has_folder: false,
            repository: false,
            worktree: false,
            awaits_worktree: false,
            pull_request: None,
        })
    }

    /// The open bot's or group chat's tabs, which are always all open.
    pub(crate) fn chat_tabs(&self) -> Option<Vec<PanelTab>> {
        if self.selected_group().is_some() {
            return Some(PanelTab::group());
        }
        let bot = self.selected_bot()?;
        let server_screen = self.server(Some(&bot.server_id)).is_some_and(|server| server.screen.is_some());
        Some(PanelTab::bot(server_screen || bot.bot.own_screen))
    }

    /// The screen the open thread's Screen tab shows: the open bot's own, or its server's.
    pub fn panel_screen_id(&self) -> Option<String> {
        let target = self.panel_target()?;
        let own = self.selected_bot().filter(|bot| bot.bot.own_screen).map(|bot| bot.bot.id.as_str());
        Some(screen_id(&target.server_id, own))
    }
}
