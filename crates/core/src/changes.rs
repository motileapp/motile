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
    pub fn applied(&self, thread: &Thread, now: f64) -> Option<Thread> {
        let changes = self.of(&thread.id);
        if changes.is_empty() {
            return None;
        }
        let mut thread = thread.clone();
        for change in changes {
            let Request::Update { change: update, .. } = &change.request else { continue };
            apply(update, change.made_at, now, &mut thread);
        }
        Some(thread)
    }

    /// Puts a bot's or a group chat's chat to rest or wakes it as its changes on their way do.
    pub fn apply_rest(&self, chat_id: &str, asleep_at: &mut Option<f64>, position: &mut f64) {
        for change in self.of(chat_id) {
            match &change.request {
                Request::SleepBot { .. } | Request::SleepGroup { .. } => {
                    *asleep_at = asleep_at.or(Some(change.made_at));
                }
                Request::WakeBot { keep_place, .. } | Request::WakeGroup { keep_place, .. } if asleep_at.is_some() => {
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

/// Changes the thread as its server will. What the server has already is left as it has it, as it
/// goes by its own clock.
fn apply(change: &ThreadChange, made_at: f64, now: f64, thread: &mut Thread) {
    if let Some(title) = &change.title {
        thread.title = title.trim().to_string();
    }
    if let Some(access) = change.access {
        thread.access = access;
    }
    match change.archived {
        Some(true) => {
            thread.archived_at = thread.archived_at.or(Some(made_at));
            thread.snoozed_until = None;
        }
        Some(false) => thread.archived_at = None,
        None => {}
    }
    match change.snoozed_until {
        Some(until) if until > now => {
            thread.snoozed_until = Some(until);
            thread.archived_at = None;
        }
        Some(_) if thread.snoozed_until.take().is_some() => thread.position = made_at,
        _ => {}
    }
    if let Some(position) = change.position {
        thread.position = position;
    }
    if let Some(position) = change.working_position {
        thread.working_position = position;
    }
    if let (Some(on), Some(Interruption::Limit { resets_at, continues })) = (change.continues, &mut thread.interruption)
    {
        *continues = on && resets_at.is_some_and(|at| at > now);
    }
    if let Some(dismissed) = &change.dismissed_dialog {
        thread.dialogs.retain(|dialog| dialog.id != *dismissed);
    }
    if change.clear_goal {
        thread.goal = None;
    }
    if change.keep_here {
        thread.moving.take_if(|moving| !moving.under_way);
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

    fn snooze(until: f64) -> Request {
        update(ThreadChange { snoozed_until: Some(until), ..ThreadChange::default() })
    }

    fn archive(archived: bool) -> Request {
        update(ThreadChange { archived: Some(archived), ..ThreadChange::default() })
    }

    #[test]
    fn a_thread_shows_as_its_changes_on_their_way_leave_it() {
        let changes = Changes::default();
        let shown = || changes.applied(&thread(), 20.0).unwrap();
        let _snoozed = changes.add("t", snooze(100.0), 10.0);
        assert_eq!((shown().snoozed_until, shown().archived_at, shown().position), (Some(100.0), None, 1.0));
        let woken = changes.add("t", snooze(0.0), 11.0);
        assert_eq!((shown().snoozed_until, shown().position), (None, 11.0));
        drop(woken);
        let _archived = changes.add("t", archive(true), 12.0);
        assert_eq!((shown().snoozed_until, shown().archived_at), (None, Some(12.0)));
        let _unarchived = changes.add("t", archive(false), 13.0);
        assert_eq!((shown().archived_at, shown().position), (None, 1.0));
        assert!(changes.applied(&Thread { id: "other".into(), ..thread() }, 20.0).is_none());
    }

    #[test]
    fn keeping_a_thread_here_takes_back_only_a_move_that_waits() {
        let moving = |under_way| Some(motile_protocol::wire::Moving { to: "workshop".into(), under_way });
        let changes = Changes::default();
        let _kept = changes.add("t", update(ThreadChange { keep_here: true, ..ThreadChange::default() }), 10.0);
        let shown =
            |under_way| changes.applied(&Thread { moving: moving(under_way), ..thread() }, 20.0).unwrap().moving;
        assert_eq!((shown(false), shown(true)), (None, moving(true)));
    }

    #[test]
    fn what_the_server_has_already_stays_as_it_has_it() {
        let limit = |resets_at, continues| Some(Interruption::Limit { resets_at: Some(resets_at), continues });
        let go_on = || update(ThreadChange { continues: Some(true), ..ThreadChange::default() });
        let taken = [
            (archive(true), Thread { archived_at: Some(5.0), ..thread() }),
            (archive(false), Thread { position: 5.0, snoozed_until: Some(100.0), ..thread() }),
            (snooze(100.0), Thread { snoozed_until: Some(100.0), ..thread() }),
            (snooze(0.0), Thread { position: 5.0, ..thread() }),
            (snooze(15.0), Thread { position: 5.0, ..thread() }),
            (go_on(), Thread { interruption: limit(100.0, true), ..thread() }),
            (go_on(), Thread { interruption: limit(15.0, false), ..thread() }),
        ];
        for (request, thread) in taken {
            let changes = Changes::default();
            let _turn = changes.add("t", request.clone(), 10.0);
            let shown = changes.applied(&thread, 20.0).unwrap();
            assert_eq!(serde_json::to_value(shown).unwrap(), serde_json::to_value(thread).unwrap(), "{request:?}");
        }
    }

    #[test]
    fn a_bots_rest_shows_as_its_changes_on_their_way_leave_it() {
        let rest = || Request::SleepBot { bot_id: "b".into() };
        let wake = |keep_place| Request::WakeBot { bot_id: "b".into(), keep_place };
        let shown = |requests: Vec<Request>, mut asleep_at, mut position| {
            let changes = Changes::default();
            let _turns: Vec<_> = requests.into_iter().map(|request| changes.add("chat", request, 10.0)).collect();
            changes.apply_rest("chat", &mut asleep_at, &mut position);
            (asleep_at, position)
        };
        assert_eq!(shown(vec![rest()], None, 1.0), (Some(10.0), 1.0));
        assert_eq!(shown(vec![rest(), wake(true)], None, 1.0), (None, 1.0));
        assert_eq!(shown(vec![rest(), wake(false)], None, 1.0), (None, 10.0));
        assert_eq!(shown(vec![rest()], Some(5.0), 1.0), (Some(5.0), 1.0), "the server has it already");
        assert_eq!(shown(vec![wake(false)], None, 5.0), (None, 5.0), "the server has it already");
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
