//! What the right panel shows of an open bot or group chat: its own tabs in place of a thread's.

use motile_core::screen::screen_id;
use motile_protocol::wire::bot_project_id;

use super::{Store, preferences};
use crate::panel::state::{BOT_TABS, PanelDetail, PanelTab, PanelTarget, place_in_order, saved_order};

impl Store {
    /// The right panel's target while a bot or a group chat is open.
    pub(super) fn chat_panel_target(&self) -> Option<PanelTarget> {
        // A bot's folder is its home, which its server knows as a project of its own.
        let (chat_id, server_id, name, project_id) = match (self.selected_bot(), self.selected_group()) {
            (Some(bot), _) => (
                bot.bot.chat_id.clone(),
                bot.server_id.clone(),
                bot.bot.name.clone(),
                Some(bot_project_id(&bot.bot.id)),
            ),
            (None, Some(group)) => {
                (group.group.chat_id.clone(), group.server_id.clone(), group.group.title.clone(), None)
            }
            (None, None) => return None,
        };
        Some(PanelTarget {
            key: chat_id.clone(),
            server_id,
            has_folder: project_id.is_some(),
            project_id: project_id.unwrap_or_default(),
            thread_id: Some(chat_id),
            name,
            repository: false,
            worktree: false,
            awaits_worktree: false,
            pull_request: None,
        })
    }

    /// The folder a chat's file or change is in: the bot's home, or a group chat member's.
    pub fn detail_target(&self, detail: &PanelDetail) -> Option<PanelTarget> {
        let Some(group) = self.selected_group() else { return self.panel_target() };
        let bot = self.bot(detail.bot_id.as_deref()?)?;
        Some(PanelTarget {
            // Each member's is another folder, so two members' files of one name never share what was read.
            key: format!("{}/{}", group.group.chat_id, bot.bot.id),
            server_id: group.server_id.clone(),
            project_id: bot_project_id(&bot.bot.id),
            thread_id: None,
            name: bot.bot.name.clone(),
            has_folder: true,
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
        let page = self.shown_page().is_some();
        self.selected_bot().map(|_| page.then_some(PanelTab::Chat).into_iter().chain(self.bot_tabs()).collect())
    }

    /// The open bot's tabs, in the order the user put them: its Screen only where it has one.
    pub(crate) fn bot_tabs(&self) -> Vec<PanelTab> {
        let screen = self.selected_bot().is_some_and(|bot| {
            bot.bot.own_screen || self.server(Some(&bot.server_id)).is_some_and(|server| server.screen.is_some())
        });
        self.bot_order().into_iter().filter(|tab| *tab != PanelTab::Screen || screen).collect()
    }

    /// A bot's tabs, hidden ones too, in the order the user put them, alike for every bot.
    fn bot_order(&self) -> Vec<PanelTab> {
        saved_order(&BOT_TABS, &self.saved_ids(preferences::PANEL_BOT_TABS))
    }

    /// Moves a bot's tab to `index` among the tabs it shows without it, for every bot.
    pub fn move_bot_tab(&mut self, tab: &PanelTab, index: usize) {
        if *tab == PanelTab::Chat {
            return;
        }
        let index = if self.shown_page().is_some() { index.saturating_sub(1) } else { index };
        let shown = self.bot_tabs();
        let mut order = self.bot_order();
        place_in_order(&mut order, &shown, tab, index);
        let saved: Vec<String> = order.iter().map(PanelTab::id).collect();
        self.set_preference(preferences::PANEL_BOT_TABS, saved);
    }

    /// The screen the open thread's Screen tab shows: the open bot's own, or its server's.
    pub fn panel_screen_id(&self) -> Option<String> {
        let target = self.panel_target()?;
        let own = self.selected_bot().filter(|bot| bot.bot.own_screen).map(|bot| bot.bot.id.as_str());
        Some(screen_id(&target.server_id, own))
    }
}
