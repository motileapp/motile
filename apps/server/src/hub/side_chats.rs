//! Side chats: threads the user starts beside a thread, to ask about it without adding to it. A
//! side chat works in its parent's folder and goes on from the parent's conversation: from its
//! session when the parent rests, or told what the parent said. A message of the parent can point
//! its agent at one of them, which it reads as it needs.

use anyhow::{Context, bail};
use motile_protocol::wire::{NewThread, SideChatMention};

use super::{Hub, continuation_of};

/// Where a new side chat starts from.
pub(super) struct SideChatStart {
    pub parent_id: String,
    pub folder: String,
    /// The parent's session the side chat goes on from, when the parent rests.
    pub fork_from: Option<String>,
}

impl Hub {
    pub(super) async fn side_chat_start(
        &self,
        parent_id: &str,
        new_thread: &NewThread,
    ) -> anyhow::Result<SideChatStart> {
        self.refuse_bot_chat(parent_id)?;
        let parent = self.thread(parent_id).await.context("That thread is no longer on your server.")?;
        if parent.side_chat_of().is_some() {
            bail!("A side chat can't start a side chat of its own.");
        }
        if parent.started_from().is_some() {
            bail!("An agent's thread can't have side chats. Open the thread that started it.");
        }
        if parent.project_id != new_thread.project_id {
            bail!("A side chat works in its thread's project.");
        }
        if !std::path::Path::new(&parent.cwd).is_dir() {
            bail!("{} is still making its worktree. Start the side chat once it is there.", parent.title);
        }
        let accounts = self.agent_accounts();
        let mut side_chat = parent.clone();
        side_chat.agent = new_thread.agent;
        side_chat.agent_account = match &new_thread.agent_account {
            Some(account) => account.clone(),
            None => self.default_account(new_thread.agent).id,
        };
        let continuation = continuation_of(&side_chat, &accounts, &self.environment);
        let same_sessions = continuation_of(&parent, &accounts, &self.environment) == continuation;
        let resting = !parent.running && !parent.monitoring && parent.agents == 0;
        let fork_from = match same_sessions && resting {
            true => self.store.session(parent_id, &continuation)?.filter(|session| session.pending_through.is_none()),
            false => None,
        };
        Ok(SideChatStart {
            parent_id: parent.id,
            folder: parent.cwd,
            fork_from: fork_from.and_then(|session| session.session_id),
        })
    }

    /// The side chats of `thread_id` a message points at, with their titles now.
    pub(super) async fn side_chat_mentions(
        &self,
        thread_id: &str,
        ids: &[String],
    ) -> anyhow::Result<Vec<SideChatMention>> {
        let mut mentions = Vec::new();
        for id in ids {
            if mentions.iter().any(|mention: &SideChatMention| &mention.thread_id == id) {
                continue;
            }
            let side_chat = self.thread(id).await.filter(|side_chat| side_chat.side_chat_of() == Some(thread_id));
            let side_chat = side_chat.context("That side chat is no longer on your server.")?;
            mentions.push(SideChatMention { thread_id: side_chat.id, title: side_chat.title });
        }
        Ok(mentions)
    }

    /// The thread's side chats.
    fn side_chats_of(&self, thread_id: &str) -> Vec<String> {
        let threads = self.lock_threads();
        let side_chat_of = |parent: &motile_protocol::wire::ThreadParent| parent.side && parent.thread_id == thread_id;
        threads
            .iter()
            .filter(|(_, slot)| slot.parent.as_ref().is_some_and(side_chat_of))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Archives the side chats of a thread that was archived, as it was, and brings back with it
    /// those that were archived with it.
    pub(super) async fn archive_side_chats(&self, thread_id: &str, was_archived: Option<f64>, archived: Option<f64>) {
        for id in self.side_chats_of(thread_id) {
            let Some(mut live) = self.live(&id).await else { continue };
            let thread = &mut live.stored.thread;
            match (was_archived, archived) {
                (_, Some(at)) if thread.archived_at.is_none() && !thread.running && !thread.monitoring => {
                    thread.archived_at = Some(at);
                    live.let_go();
                }
                (Some(at), None) if thread.archived_at == Some(at) => thread.archived_at = None,
                _ => continue,
            }
            if let Err(error) = self.store.save_thread(&live.stored) {
                tracing::error!(thread_id = id, "couldn't save a side chat: {error:#}");
            }
            self.announce(&live.stored.thread);
        }
    }
}
