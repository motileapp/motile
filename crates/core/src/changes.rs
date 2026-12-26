//! The changes of threads on their way to one server. A server takes what comes at once in any
//! order, so each change goes once the one made before it in its thread is answered.

use std::sync::Arc;

use motile_protocol::wire::{Interruption, Request, Thread, ThreadChange};
use tokio::sync::watch;

struct Change {
    thread_id: String,
    request: Request,
    made_at: f64,
}

/// Those that wait and those that aren't answered yet, in the order they were made.
#[derive(Clone, Default)]
pub struct Changes(Arc<watch::Sender<Vec<Arc<Change>>>>);

/// A request's place among its thread's, until it is dropped.
pub struct Turn {
    changes: Changes,
    change: Arc<Change>,
}

impl Changes {
    pub fn add(&self, thread_id: &str, request: Request, made_at: f64) -> Turn {
        let change = Arc::new(Change { thread_id: thread_id.to_string(), request, made_at });
        self.0.send_modify(|changes| changes.push(change.clone()));
        Turn { changes: self.clone(), change }
    }

    fn of(&self, thread_id: &str) -> Vec<Arc<Change>> {
        self.0.borrow().iter().filter(|change| change.thread_id == thread_id).cloned().collect()
    }

    /// The thread as its changes on their way leave it, which is how the client that made them
    /// shows it already. Nothing when it has none.
    pub fn applied(&self, thread: &Thread) -> Option<Thread> {
        let changes = self.of(&thread.id);
        if changes.is_empty() {
            return None;
        }
        let mut thread = thread.clone();
        for change in changes {
            let Request::Update { change: update, .. } = &change.request else { continue };
            apply(update, change.made_at, &mut thread);
        }
        Some(thread)
    }

    /// Puts a bot's or a group chat's chat to rest or wakes it as its changes on their way do.
    pub fn apply_rest(&self, chat_id: &str, asleep_at: &mut Option<f64>, position: &mut f64) {
        for change in self.of(chat_id) {
            match &change.request {
                Request::SleepBot { .. } | Request::SleepGroup { .. } => *asleep_at = Some(change.made_at),
                Request::WakeBot { keep_place, .. } | Request::WakeGroup { keep_place, .. } => {
                    *asleep_at = None;
                    if !keep_place {
                        *position = position.max(change.made_at);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Turn {
    /// Waits for what was made before it in the thread. A change keeps its turn from then on; what
    /// only has to come after the changes lets go of it.
    pub async fn come(self) -> Option<Self> {
        let is_next = |changes: &Vec<Arc<Change>>| {
            let next = changes.iter().find(|change| change.thread_id == self.change.thread_id);
            next.is_some_and(|next| Arc::ptr_eq(next, &self.change))
        };
        let _ = self.changes.0.subscribe().wait_for(is_next).await;
        let only_follows = matches!(
            self.change.request,
            Request::Send { .. }
                | Request::Continue { .. }
                | Request::SendQueued { .. }
                | Request::MoveThread { .. }
                | Request::TurnIntoProject { .. }
        );
        (!only_follows).then_some(self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.changes.0.send_modify(|changes| changes.retain(|change| !Arc::ptr_eq(change, &self.change)));
    }
}

fn apply(change: &ThreadChange, made_at: f64, thread: &mut Thread) {
    if let Some(title) = &change.title {
        thread.title = title.clone();
    }
    if let Some(access) = change.access {
        thread.access = access;
    }
    if let Some(archived) = change.archived {
        thread.archived_at = archived.then_some(made_at);
        thread.snoozed_until = None;
    }
    if let Some(until) = change.snoozed_until {
        let snoozes = until > made_at;
        thread.snoozed_until = snoozes.then_some(until);
        if snoozes {
            thread.archived_at = None;
        } else {
            thread.position = made_at;
        }
    }
    if let Some(position) = change.position {
        thread.position = position;
    }
    if let Some(position) = change.working_position {
        thread.working_position = position;
    }
    if let (Some(on), Some(Interruption::Limit { continues, .. })) = (change.continues, &mut thread.interruption) {
        *continues = on;
    }
    if let Some(dismissed) = &change.dismissed_dialog {
        thread.dialogs.retain(|dialog| dialog.id != *dismissed);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn thread() -> Thread {
        serde_json::from_value(json!({
            "id": "t", "title": "Old", "project_id": "p", "cwd": "/", "agent": "claude", "model": null, "effort": null,
            "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null, "position": 1.0,
            "working_position": 1.0, "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 1,
        }))
        .unwrap()
    }

    fn update(change: ThreadChange) -> Request {
        Request::Update { thread_id: "t".into(), change }
    }

    #[test]
    fn a_thread_shows_as_its_changes_on_their_way_leave_it() {
        let changes = Changes::default();
        let snooze = |until| update(ThreadChange { snoozed_until: Some(until), ..ThreadChange::default() });
        let archive = |archived| update(ThreadChange { archived: Some(archived), ..ThreadChange::default() });
        let _snoozed = changes.add("t", snooze(100.0), 10.0);
        let shown = changes.applied(&thread()).unwrap();
        assert_eq!((shown.snoozed_until, shown.archived_at, shown.position), (Some(100.0), None, 1.0));
        let woken = changes.add("t", snooze(0.0), 11.0);
        let shown = changes.applied(&thread()).unwrap();
        assert_eq!((shown.snoozed_until, shown.position), (None, 11.0));
        drop(woken);
        let _archived = changes.add("t", archive(true), 12.0);
        let shown = changes.applied(&thread()).unwrap();
        assert_eq!((shown.snoozed_until, shown.archived_at), (None, Some(12.0)));
        let _unarchived = changes.add("t", archive(false), 13.0);
        assert_eq!(changes.applied(&thread()).unwrap().archived_at, None);
        assert!(changes.applied(&Thread { id: "other".into(), ..thread() }).is_none());
    }

    #[test]
    fn a_bots_rest_shows_as_its_changes_on_their_way_leave_it() {
        let changes = Changes::default();
        let shown = || {
            let (mut asleep_at, mut position) = (None, 1.0);
            changes.apply_rest("chat", &mut asleep_at, &mut position);
            (asleep_at, position)
        };
        let _rested = changes.add("chat", Request::SleepBot { bot_id: "b".into() }, 10.0);
        assert_eq!(shown(), (Some(10.0), 1.0));
        let undone = changes.add("chat", Request::WakeBot { bot_id: "b".into(), keep_place: true }, 11.0);
        assert_eq!(shown(), (None, 1.0));
        drop(undone);
        let _woken = changes.add("chat", Request::WakeBot { bot_id: "b".into(), keep_place: false }, 12.0);
        assert_eq!(shown(), (None, 12.0));
    }

    #[tokio::test]
    async fn a_change_given_up_while_it_waits_lets_none_after_it_overtake_one_before_it() {
        let changes = Changes::default();
        let add = || changes.add("t", update(ThreadChange::default()), 1.0);
        let first = add().come().await;
        let (given_up, last) = (add(), add());
        drop(given_up);
        let mut last = std::pin::pin!(last.come());
        assert!(futures_lite::future::poll_once(&mut last).await.is_none());
        drop(first);
        assert!(futures_lite::future::poll_once(&mut last).await.is_some());
    }
}
