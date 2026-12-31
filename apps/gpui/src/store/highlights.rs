//! A thread's highlights, which its Highlights tab lists, and changing them. `Highlights.swift`.

use std::sync::Arc;

use gpui_kit::*;
use motile_core::api::Command;
use motile_core::highlights::HighlightView;

use super::{ComposerScope, Store};
use crate::transcript::prose::{self, PreparedProse};

/// A highlight with its words ready to draw.
#[derive(Clone, Debug)]
pub struct ThreadHighlight {
    pub view: HighlightView,
    pub excerpt: Arc<PreparedProse>,
}

impl ThreadHighlight {
    pub fn new(view: HighlightView) -> Self {
        Self { excerpt: Arc::new(prose::prepare(&view.excerpt)), view }
    }
}

/// How many are loaded at a time, and how few more than those in sight are let to be left.
const PAGE: usize = 30;
const FEW: usize = 10;

/// A thread's highlights as the core last sent them, the latest first: those loaded so far.
#[derive(Clone, Debug)]
pub struct ThreadHighlights {
    pub highlights: Vec<ThreadHighlight>,
    /// How many the thread has in all.
    pub total: usize,
    /// They are the server's, not only what this device kept.
    pub loaded: bool,
    pub error: Option<String>,
}

impl ThreadHighlights {
    /// How many to have loaded with that one in sight.
    pub fn wanted(index: usize) -> usize {
        ((index + FEW) / PAGE + 1) * PAGE
    }
}

/// What a selection's Highlight does: it highlights the words, or removes their highlights when all
/// of them are highlighted.
#[derive(Clone, Debug, PartialEq)]
pub enum HighlightChange {
    /// `start` is about where the words start in the row's text, in UTF-16 units.
    Add {
        words: String,
        start: u32,
    },
    Remove(Vec<String>),
}

impl HighlightChange {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Add { .. } => "Highlight",
            Self::Remove(_) => "Remove Highlight",
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            Self::Add { .. } => "highlighter",
            Self::Remove(_) => "trash-2",
        }
    }
}

impl Store {
    /// Has the core send the thread's latest `count` highlights, now and whenever they change.
    pub fn list_highlights(&mut self, thread_id: &str, count: usize) {
        self.send(Command::ListHighlights { thread_id: thread_id.to_string(), count });
    }

    /// Highlights words of the row of the message `item_id` of the open thread, or removes their
    /// highlights.
    pub fn highlight(&mut self, change: HighlightChange, row_id: &str, item_id: &str, cx: &App) {
        let Some(thread_id) = self.transcript.read(cx).thread_id.clone() else { return };
        match change {
            HighlightChange::Add { words, start } => self.ask_or_fail(Command::AddHighlight {
                thread_id,
                item_id: item_id.to_string(),
                row_id: row_id.to_string(),
                text: words,
                start,
            }),
            HighlightChange::Remove(ids) => {
                for id in ids {
                    self.remove_highlight(&id, item_id, &thread_id);
                }
            }
        }
    }

    pub fn remove_highlight(&mut self, id: &str, item_id: &str, thread_id: &str) {
        let (thread_id, item_id) = (thread_id.to_string(), item_id.to_string());
        self.ask_or_fail(Command::RemoveHighlight { thread_id, item_id, highlight_id: id.to_string() });
    }

    /// Brings the highlight into sight in the chat, and lights it for a while.
    pub fn show_highlight_in_chat(&mut self, highlight: &HighlightView, thread_id: &str) {
        self.uncover_thread();
        let (thread_id, item_id) = (thread_id.to_string(), highlight.item_id.clone());
        self.send(Command::RevealHighlight { thread_id, item_id, highlight_id: highlight.id.clone() });
    }

    /// Answers the highlight in the open thread's draft.
    pub fn reply_to_highlight(&mut self, highlight: &HighlightView, thread_id: &str) {
        let (thread_id, item_id) = (thread_id.to_string(), highlight.item_id.clone());
        let command = Command::HighlightLink { thread_id, item_id, highlight_id: highlight.id.clone() };
        self.ask(command, |store, answer, cx| store.append_to_draft(answer, ComposerScope::Main, cx));
    }

    fn ask_or_fail(&mut self, command: Command) {
        self.ask(command, |store, answer, _| {
            if let Err(error) = answer {
                store.fail(error);
            }
        });
    }
}
