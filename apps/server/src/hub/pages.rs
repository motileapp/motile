//! The bots' pages: saved by the bot's agent, checked first, and shown by the clients apart from
//! the chat. A page's `Query` and `Mutation` tools run on the bot's chat, as its replies' do.

use anyhow::Context;
use motile_protocol::now;
use motile_protocol::wire::{Message, Page};
use serde_json::Value;

use super::bots::BotState;
use super::{Hub, new_id};
use crate::pages::{self, PageDraft, PageRecord};
use crate::ui;

impl Hub {
    pub fn pages(&self, bot_id: &str) -> anyhow::Result<Vec<Page>> {
        let bots = self.lock_bots();
        let state = bots.get(bot_id).context("That bot is no longer on your server.")?;
        Ok(state.pages.clone())
    }

    /// The bot whose chat this is, for its agent's page tools.
    pub fn bot_of_page_tools(&self, chat_id: &str) -> anyhow::Result<String> {
        self.bot_of_chat(chat_id).context("Only a bot has pages.")
    }

    /// Saves the page the bot's agent wrote, once its program is whole, as the routine that runs
    /// when it is one's run that saves it.
    pub fn save_page(&self, bot_id: &str, draft: PageDraft) -> anyhow::Result<Page> {
        let home = self.bot_home(bot_id);
        let current = self.page_named(bot_id, &draft.slug)?;
        let program = current.as_ref().and_then(|page| pages::read_program(&home, &page.slug).ok());
        let program = pages::program_of(&draft, program.as_deref())?;
        pages::write_program(&home, &draft.slug, &program)?;
        self.change_pages(bot_id, |hub, state| {
            let updated_by = state.running.as_ref().and_then(|running| {
                let routine = state.routines.iter().find(|record| &record.routine.id == running)?;
                Some(routine.routine.name.clone())
            });
            let kept = state.pages.iter().find(|page| page.slug == draft.slug);
            let page = Page {
                id: kept.map_or_else(new_id, |page| page.id.clone()),
                slug: draft.slug.clone(),
                title: draft.title.trim().to_string(),
                description: draft.description.split_whitespace().collect::<Vec<_>>().join(" "),
                updated_at: now(),
                updated_by,
                version: kept.map_or(1, |page| page.version + 1),
            };
            hub.store.save_page(&PageRecord { bot_id: bot_id.to_string(), page: page.clone() })?;
            state.pages.retain(|kept| kept.slug != page.slug);
            state.pages.push(page.clone());
            Ok(page)
        })
    }

    /// The page and its program.
    pub fn read_page(&self, bot_id: &str, slug: &str) -> anyhow::Result<(Page, String)> {
        let page = self.page_named(bot_id, slug)?.with_context(|| format!("There is no page \"{slug}\"."))?;
        let program = pages::read_program(&self.bot_home(bot_id), slug)?;
        Ok((page, program))
    }

    /// The page, its program and the state the user left it in.
    pub fn page_program(&self, bot_id: &str, slug: &str) -> anyhow::Result<Message> {
        let (page, program) = self.read_page(bot_id, slug)?;
        let state = self.store.page_state(&page.id)?;
        Ok(Message::PageProgram { page, program, state })
    }

    pub fn set_page_ui(&self, bot_id: &str, slug: &str, state: Value) -> anyhow::Result<()> {
        if state.to_string().len() > ui::MAX_STATE {
            anyhow::bail!("That page's state is too large to keep.");
        }
        let page = self.page_named(bot_id, slug)?.with_context(|| format!("There is no page \"{slug}\"."))?;
        self.store.set_page_state(&page.id, &state)?;
        Ok(())
    }

    pub fn delete_page(&self, bot_id: &str, slug: &str) -> anyhow::Result<()> {
        let home = self.bot_home(bot_id);
        self.change_pages(bot_id, |hub, state| {
            let Some(page) = state.pages.iter().find(|page| page.slug == slug) else { return Ok(()) };
            hub.store.delete_page(&page.id)?;
            pages::remove_program(&home, slug);
            state.pages.retain(|page| page.slug != slug);
            Ok(())
        })
    }

    fn page_named(&self, bot_id: &str, slug: &str) -> anyhow::Result<Option<Page>> {
        Ok(self.pages(bot_id)?.into_iter().find(|page| page.slug == slug))
    }

    /// Changes the bot's pages, and tells the clients.
    fn change_pages<T>(
        &self,
        bot_id: &str,
        change: impl FnOnce(&Self, &mut BotState) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let mut bots = self.lock_bots();
        let state = bots.get_mut(bot_id).context("That bot is no longer on your server.")?;
        let changed = change(self, state)?;
        state.pages = pages::sorted(std::mem::take(&mut state.pages));
        state.bot.pages = state.pages.clone();
        let bot = state.bot.clone();
        drop(bots);
        self.send_list(Message::BotUpsert { bot });
        Ok(changed)
    }
}
