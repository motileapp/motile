//! The thread list the clients follow: whole on `Subscribe`, and on `SubscribeAfter` only the
//! threads that changed since the `Welcome` the client last had, when this run of the server gave it.
//! The bots and the group chats come whole with every `Welcome`, and their chats never as threads.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use motile_protocol::wire::{Message, Thread};

use super::{Hub, ListSubscription, Slot};

/// The revision of the list at each thread's last change in this run of the server. A cursor of
/// another run says nothing of what changed, so the list goes whole.
pub(super) struct ListChanges {
    run: String,
    rev: u64,
    changed: HashMap<String, u64>,
}

impl ListChanges {
    pub(super) fn new() -> Self {
        Self { run: uuid::Uuid::new_v4().simple().to_string(), rev: 0, changed: HashMap::new() }
    }

    fn note(&mut self, thread_id: &str) {
        self.rev += 1;
        self.changed.insert(thread_id.to_string(), self.rev);
    }

    fn cursor(&self) -> String {
        format!("{}:{}", self.run, self.rev)
    }

    /// The threads that changed after `cursor`, or `None` when it can't be told.
    fn since(&self, cursor: &str) -> Option<HashSet<String>> {
        let (run, rev) = cursor.split_once(':')?;
        let rev: u64 = rev.parse().ok()?;
        if run != self.run || rev > self.rev {
            return None;
        }
        Some(self.changed.iter().filter(|(_, changed)| **changed > rev).map(|(id, _)| id.clone()).collect())
    }
}

impl Hub {
    fn lock_list_changes(&self) -> std::sync::MutexGuard<'_, ListChanges> {
        self.list_changes.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Tells the clients following the list, noting which thread changed first.
    pub(super) fn send_list(&self, message: Message) {
        match &message {
            Message::ThreadUpsert { thread } => self.lock_list_changes().note(&thread.id),
            Message::ThreadDeleted { thread_id } => self.lock_list_changes().note(thread_id),
            _ => {}
        }
        let _ = self.list_updates.send(message);
    }

    /// The list as it is, or with `cursor` the threads that changed since, then every change.
    pub async fn subscribe(self: &Arc<Self>, cursor: Option<&str>) -> ListSubscription {
        let updates = self.list_updates.subscribe();
        let (now, changed) = {
            let changes = self.lock_list_changes();
            (changes.cursor(), cursor.and_then(|cursor| changes.since(cursor)))
        };
        let slots: Vec<(String, Slot)> = {
            let threads = self.lock_threads();
            match &changed {
                Some(changed) => changed.iter().filter_map(|id| Some((id.clone(), threads.get(id)?.clone()))).collect(),
                None => threads
                    .iter()
                    .filter(|(_, slot)| !slot.is_chat())
                    .map(|(id, slot)| (id.clone(), slot.clone()))
                    .collect(),
            }
        };
        // A thread that is busy is listed as last announced, which the updates go on from.
        let listed = slots.iter().filter_map(|(_, slot)| match slot.live.try_lock() {
            Ok(live) => (!live.deleted).then(|| live.stored.thread.clone()),
            Err(_) => Some(slot.announced().clone()),
        });
        let mut threads: Vec<Thread> = listed.collect();
        threads.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        let removed = changed.map(|changed| {
            let listed: HashSet<&str> = threads.iter().map(|thread| thread.id.as_str()).collect();
            changed.into_iter().filter(|id| !listed.contains(id.as_str())).collect()
        });
        let server = self.server_info();
        let stored = self.projects.lock().await.clone();
        let hub = self.clone();
        let projects = tokio::task::spawn_blocking(move || hub.projects_of(&stored)).await.unwrap_or_default();
        let (bots, groups) = (self.bots(), self.groups());
        let first = Message::Welcome { server, threads, projects, cursor: Some(now), removed, bots, groups };
        ListSubscription { first, updates }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_of_this_run_gives_the_threads_changed_after_it_and_any_other_gives_none() {
        let mut changes = ListChanges::new();
        changes.note("a");
        let before = changes.cursor();
        changes.note("b");
        changes.note("a");
        let mut since: Vec<String> = changes.since(&before).unwrap().into_iter().collect();
        since.sort();
        assert_eq!(since, ["a", "b"]);
        assert!(changes.since(&changes.cursor()).unwrap().is_empty());

        assert!(ListChanges::new().since(&before).is_none());
        assert!(changes.since(&format!("{}:99", changes.run)).is_none());
        assert!(changes.since("nonsense").is_none());
    }
}
