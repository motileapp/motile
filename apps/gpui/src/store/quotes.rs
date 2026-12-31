//! Quoting a reply's words and answering a reply in the draft beside it, and bringing the reply a
//! quote's or an answer's chip points at into sight. `Quotes.swift`.

use gpui_kit::*;
use motile_core::api::Command;
use motile_core::render::rows::ChipQuote;

use super::side_chats::with_link;
use super::skills::Spanned;
use super::{ComposerScope, Reply, Store};

impl Store {
    /// Brings the reply a quote's or an answer's chip points at into sight, its thread opened
    /// first, with the words quoted or the reply lit for a while.
    pub fn open_quote(&mut self, quote: &ChipQuote, cx: &mut Context<Self>) {
        self.open_quoted(&quote.thread_id, quote.written.clone(), cx);
    }

    /// Opens the thread at what the link `written` quotes. A side chat of the open thread shows it
    /// in its tab.
    pub fn open_quoted(&mut self, thread_id: &str, written: String, cx: &mut Context<Self>) {
        if !self.threads.contains_key(thread_id) {
            return self.fail("That reply's thread isn't on any of your servers.");
        }
        let parent = self.threads.get(thread_id).and_then(|thread| thread.side_chat_of());
        let beside = parent.is_some() && parent == self.selected_thread().map(|thread| thread.id.as_str());
        if beside && self.starts_side_chats() {
            self.show_side_chat(thread_id.to_string(), cx);
            self.send(Command::RevealQuote { thread_id: thread_id.to_string(), written });
            return;
        }
        if self.transcript.read(cx).thread_id.as_deref() != Some(thread_id) {
            self.open_started_thread(thread_id, cx);
        }
        if self.panel_maximized() {
            self.set_panel_open(false);
        }
        self.send(Command::RevealQuote { thread_id: thread_id.to_string(), written });
    }

    /// Quotes `words` of the reply `item_id` in the draft beside it, for its agent to read.
    pub fn quote(&mut self, words: String, item_id: &str, scope: ComposerScope, cx: &mut Context<Self>) {
        let Some(command) = self.quote_link(words, item_id, &scope, cx) else { return };
        self.ask(command, move |store, answer, cx| store.append_to_draft(answer, scope, cx));
    }

    /// Opens a new side chat of the open thread with `words` of the reply `item_id` quoted in its
    /// composer, for the user to ask about.
    pub fn side_chat_quoting(&mut self, words: String, item_id: &str, cx: &mut Context<Self>) {
        if !self.starts_side_chats() {
            return;
        }
        let Some(command) = self.quote_link(words, item_id, &ComposerScope::Main, cx) else { return };
        self.ask(command, |store, answer, cx| {
            let link = match answer {
                Ok(answer) => answer["link"].as_str().unwrap_or_default().to_string(),
                Err(error) => return store.fail(error),
            };
            if link.is_empty() {
                return;
            }
            let thread_id = uuid::Uuid::new_v4().to_string();
            let draft = with_link("", &link);
            store.read_skill_spans(&ComposerScope::Main, draft.clone(), false, cx, move |store, spans, _, cx| {
                store.skills.chipped = Some((draft.clone(), spans));
                store.set_text(draft, &thread_id);
                store.open_side_chat(thread_id, cx);
                cx.notify();
            });
        });
    }

    fn quote_link(&self, words: String, item_id: &str, scope: &ComposerScope, cx: &App) -> Option<Command> {
        let thread_id = self.composer_transcript(scope).read(cx).thread_id.clone()?;
        let server_id = self.threads.get(&thread_id)?.server_id.clone();
        Some(Command::QuoteLink { server_id, thread_id, item_id: item_id.to_string(), text: words })
    }

    /// Answers the message the row `row_id` shows, or the reply of the turn it ends, in the draft
    /// beside it.
    pub fn reply_to(&mut self, row_id: &str, scope: ComposerScope, cx: &mut Context<Self>) {
        let Some(thread_id) = self.composer_transcript(&scope).read(cx).thread_id.clone() else { return };
        let command = Command::ReplyLink { thread_id, row_id: row_id.to_string() };
        self.ask(command, move |store, answer, cx| store.append_to_draft(answer, scope, cx));
    }

    /// Puts the link the core wrote after the draft, its chips read first so that the composer
    /// shows it as a chip at once, and the composer takes the keys.
    pub(super) fn append_to_draft(&mut self, answer: Reply, scope: ComposerScope, cx: &mut Context<Self>) {
        let link = match answer {
            Ok(answer) => answer["link"].as_str().unwrap_or_default().to_string(),
            Err(error) => return self.fail(error),
        };
        if link.is_empty() {
            return;
        }
        let key = self.composer_key(&scope);
        let draft = with_link(&self.text(&key), &link);
        self.read_skill_spans(&scope.clone(), draft.clone(), false, cx, move |store, spans, _, cx| {
            store.put_chipped_draft(draft, spans, &key, &scope, cx)
        });
    }

    fn put_chipped_draft(
        &mut self,
        draft: String,
        spans: Vec<Spanned>,
        key: &str,
        scope: &ComposerScope,
        cx: &mut Context<Self>,
    ) {
        if self.composer_key(scope) != key {
            return;
        }
        self.skills.chipped = Some((draft.clone(), spans));
        self.set_text(draft, key);
        self.composer_text_changed(scope);
        if *scope == ComposerScope::Main && self.panel_maximized() {
            self.set_panel_open(false);
        }
        self.focus_composer(scope);
        cx.notify();
    }
}
