//! Forks: threads that go on from another one's conversation up to one of its replies, and tell it
//! what was said in them once they are merged back.

use gpui_kit::prelude::*;
use motile_core::api::Command;
use motile_protocol::FORKS_PROTOCOL;
use motile_protocol::wire::Request;
use serde_json::Value;

use super::Store;
use crate::models::{Attachment, ThreadInfo};

impl Store {
    /// Whether the thread's replies offer to fork it.
    pub fn forks_replies(&self, thread_id: &str) -> bool {
        let Some(thread) = self.threads.get(thread_id) else { return false };
        if thread.is_chat() || thread.read_only || self.on_removed_server(thread) {
            return false;
        }
        self.server(Some(&thread.server_id)).is_some_and(|server| server.protocol_version >= FORKS_PROTOCOL)
    }

    /// Whether what is written in the thread's composer forks it: `/fork`, then the fork's first message.
    pub(super) fn asks_to_fork(&self, thread: &ThreadInfo, text: &str) -> bool {
        thread.can_fork() && motile_core::skills::fork_message(text).is_some()
    }

    /// Forks the thread after the turn that ended with the item `turn`, or after its last one, and opens
    /// the fork.
    pub fn fork(&mut self, thread_id: &str, turn: Option<String>) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let command = Command::Fork { server_id: thread.server_id.clone(), thread_id: thread_id.to_string(), turn };
        self.ask(command, |store, result, cx| match result {
            Ok(answer) => store.open_fork(&answer, cx),
            Err(error) => store.fail(error),
        });
    }

    /// Sends the `/fork` written under `key`, which comes back there when it can't be sent.
    pub(super) fn send_fork(&mut self, command: Command, key: String, text: String, attached: Vec<Attachment>) {
        self.ask(command, move |store, result, cx| {
            let error = match result {
                Ok(answer) => return store.open_fork(&answer, cx),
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

    fn open_fork(&mut self, answer: &Value, cx: &mut Context<Self>) {
        let Some(thread_id) = answer["thread_id"].as_str().filter(|_| answer["fork_of"].is_string()) else { return };
        self.fork_to_open = Some(thread_id.to_string());
        self.open_fork_once_here(cx);
    }

    /// Opens the fork just made as soon as its server told of it.
    pub(super) fn open_fork_once_here(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.fork_to_open.take_if(|id| self.threads.contains_key(id.as_str())) else { return };
        self.show_in_place(&thread_id, cx);
    }

    /// Has the thread the fork is from tell its agent what was said in the fork with its next message,
    /// and opens that thread.
    pub fn merge_back(&mut self, fork_id: &str) {
        let Some(fork) = self.threads.get(fork_id) else { return };
        let Some(source_id) = fork.merges_into.clone() else { return };
        let server_id = fork.server_id.clone();
        let request = Request::MergeBack { thread_id: fork_id.to_string() };
        self.request_then(&server_id, request, move |store, result, cx| match result {
            Ok(_) => store.show_in_place(&source_id, cx),
            Err(error) => store.fail(error),
        });
    }

    fn show_in_place(&mut self, thread_id: &str, cx: &mut Context<Self>) {
        self.open_started_thread(thread_id, cx);
        if self.panel_maximized() {
            self.set_panel_open(false);
        }
        self.composer_focus += 1;
        cx.notify();
    }
}
