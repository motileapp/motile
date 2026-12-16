//! The bot's page that is open: its program, run by the core, in place of the main area beside
//! the bot's chat. The Mac app's `Pages.swift`.

use std::collections::HashMap;

use gpui_kit::prelude::*;
use motile_core::api::Command;
use motile_core::bots::PageView;
use motile_core::render::openui::{UiOp, UiRow};

use super::{Selection, Store, Toast};
use crate::panel::state::PanelTab;

#[derive(Default)]
pub struct Pages {
    pub open: Option<OpenPage>,
    /// The page each bot's chat was left on, by bot, which it opens on again.
    pub left: HashMap<String, String>,
}

/// The page that is open, and its program once the core sends it.
pub struct OpenPage {
    pub bot_id: String,
    pub slug: String,
    /// The bot's chat, which the program's events go to.
    pub chat_id: String,
    /// The row the core runs the program as, which its patches and events name.
    pub row_id: String,
    /// Until the core sends it.
    pub page: Option<PageView>,
    pub ui: Option<UiRow>,
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_page(
        &mut self,
        _server_id: String,
        bot_id: String,
        chat_id: String,
        row_id: String,
        page: PageView,
        ui: UiRow,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.pages.open.as_mut() else { return };
        if open.bot_id != bot_id || open.slug != page.page.slug {
            return;
        }
        open.chat_id = chat_id;
        open.row_id = row_id;
        open.page = Some(page);
        open.ui = Some(ui);
        cx.notify();
    }

    /// Applies a program's patch to the open page, when it is the page's.
    pub(super) fn patch_page(&mut self, thread_id: &str, row_id: &str, ops: &[UiOp], cx: &mut Context<Self>) {
        let Some(open) = self.pages.open.as_mut() else { return };
        if open.chat_id != thread_id || open.row_id != row_id {
            return;
        }
        let Some(ui) = open.ui.as_mut() else { return };
        crate::transcript::openui::patch::apply(&mut ui.tree, &mut ui.errors, ops);
        cx.notify();
    }

    pub(super) fn page_gone(&mut self, bot_id: String, slug: String, message: String, cx: &mut Context<Self>) {
        if self.pages.left.get(&bot_id) == Some(&slug) {
            self.pages.left.remove(&bot_id);
        }
        let Some(open) = &self.pages.open else { return };
        if open.bot_id != bot_id || open.slug != slug {
            return;
        }
        self.pages.open = None;
        if !message.is_empty() {
            self.show_toast(Toast::new(message, None), cx);
        }
        cx.notify();
    }

    /// The bot is gone, and its page with it.
    pub(super) fn bot_gone(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        self.pages.left.remove(bot_id);
        if self.pages.open.as_ref().is_some_and(|open| open.bot_id == bot_id) {
            self.pages.open = None;
            cx.notify();
        }
    }
}

impl Store {
    /// Opens the bot's page beside its chat, in place of whichever of its pages was open.
    pub fn open_page(&mut self, bot_id: &str, slug: &str, cx: &mut Context<Self>) {
        if self.pages.open.as_ref().is_some_and(|open| open.bot_id == bot_id && open.slug == slug) {
            return;
        }
        let Some(bot) = self.bot(bot_id) else { return };
        let (server_id, chat_id) = (bot.server_id.clone(), bot.bot.chat_id.clone());
        self.pages.left.remove(bot_id);
        if self.selected_bot().map(|bot| bot.bot.id.as_str()) != Some(bot_id) {
            self.select(Selection::Thread(chat_id.clone()), cx);
        }
        if let Some(open) = self.pages.open.take()
            && open.bot_id != bot_id
        {
            self.send(Command::ClosePage { bot_id: open.bot_id });
        }
        self.pages.open = Some(OpenPage {
            bot_id: bot_id.to_string(),
            slug: slug.to_string(),
            chat_id,
            row_id: String::new(),
            page: None,
            ui: None,
        });
        self.send(Command::OpenPage { server_id, bot_id: bot_id.to_string(), slug: slug.to_string() });
        cx.notify();
    }

    /// Opens a page of the chat's bot, or of the group chat's member that saved it, from the chat,
    /// which goes on beside it in the panel.
    pub fn open_page_of_chat(&mut self, chat_id: &str, bot_id: Option<&str>, slug: &str, cx: &mut Context<Self>) {
        let owner = bot_id.filter(|id| self.bot(id).is_some()).map(str::to_string);
        let Some(owner) = owner.or_else(|| self.bot_of_chat(chat_id).map(|bot| bot.bot.id.clone())) else { return };
        self.open_page(&owner, slug, cx);
        self.show_chat();
    }

    /// Closes the page. The chat the panel showed beside it takes the window back, without the panel.
    pub fn close_page(&mut self) {
        let chat_beside =
            self.shown_page().is_some() && self.right_panel.is_open && self.panel_tabs().active == Some(PanelTab::Chat);
        self.end_page();
        if chat_beside {
            self.set_panel_open(false);
        }
    }

    fn end_page(&mut self) {
        let Some(open) = self.pages.open.take() else { return };
        self.send(Command::ClosePage { bot_id: open.bot_id });
    }

    /// Closes the page as its bot's chat is left, to open it again when the chat is back.
    pub fn leave_page(&mut self) {
        let Some(open) = self.pages.open.as_ref() else { return };
        self.pages.left.insert(open.bot_id.clone(), open.slug.clone());
        self.end_page();
    }

    /// Leaves the open page when another chat is picked, and opens again the one the picked bot's
    /// chat was left on.
    pub(super) fn follow_pages(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_bot().map(|bot| bot.bot.id.clone());
        if self.pages.open.as_ref().is_some_and(|open| Some(&open.bot_id) != selected.as_ref()) {
            self.leave_page();
        }
        let Some(bot_id) = selected.filter(|_| self.pages.open.is_none()) else { return };
        let Some(slug) = self.pages.left.remove(&bot_id) else { return };
        let kept = self.bot(&bot_id).is_some_and(|bot| bot.pages.iter().any(|page| page.page.slug == slug));
        if kept {
            self.open_page(&bot_id, &slug, cx);
        }
    }

    /// The open page, while its bot's chat is the open thread.
    pub fn shown_page(&self) -> Option<&OpenPage> {
        let open = self.pages.open.as_ref()?;
        let selected = self.selected_bot()?;
        (selected.bot.id == open.bot_id).then_some(open)
    }
}
