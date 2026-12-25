//! How the clients were last told each server's listed threads, so that a server that comes back
//! tells only what differs from what they show.

use std::collections::{HashMap, HashSet};

use crate::api::{Event, ThreadView};
use crate::core::is_chat;

/// By server, then by thread. A thread is None when a client may show it another way than it was
/// last told, so that it is told again.
#[derive(Default)]
pub struct Told(HashMap<String, HashMap<String, Option<Box<ThreadView>>>>);

impl Told {
    pub fn hear(&mut self, event: &Event) {
        match event {
            Event::Threads { server_id, threads } => {
                self.0.remove(server_id);
                threads.iter().for_each(|thread| self.set(thread));
            }
            Event::ThreadsChanged { server_id, threads, gone } => {
                if let Some(told) = self.0.get_mut(server_id) {
                    gone.iter().for_each(|id| drop(told.remove(id)));
                }
                threads.iter().for_each(|thread| self.set(thread));
            }
            Event::ThreadUpsert { thread } => self.set(thread),
            Event::ThreadDeleted { thread_id } => self.0.values_mut().for_each(|told| drop(told.remove(thread_id))),
            _ => {}
        }
    }

    /// The bots' and the group chats' chats are never listed: they come with `Bots` and `Groups`.
    fn set(&mut self, view: &ThreadView) {
        if is_chat(&view.thread) {
            return;
        }
        let id = &view.thread.id;
        // The clients show a thread two servers have as the last one told it.
        for (_, told) in self.0.iter_mut().filter(|(server_id, _)| **server_id != view.server_id) {
            told.entry(id.clone()).and_modify(|last| *last = None);
        }
        self.0.entry(view.server_id.clone()).or_default().insert(id.clone(), Some(Box::new(view.clone())));
    }

    /// A client may show the thread as nobody told it to: it changed it before its server did, or
    /// put it back.
    pub fn doubt(&mut self, server_id: &str, thread_id: &str) {
        self.0.entry(server_id.to_string()).or_default().insert(thread_id.to_string(), None);
    }

    /// Only a new window was told these threads.
    pub fn told_one_window(&mut self, server_id: &str, threads: &[ThreadView]) {
        for thread in threads {
            let id = &thread.thread.id;
            let elsewhere = self.0.iter().any(|(server, told)| server != server_id && told.contains_key(id));
            if elsewhere || self.last(server_id, id) != Some(thread) {
                self.doubt(server_id, id);
            }
        }
    }

    fn last(&self, server_id: &str, thread_id: &str) -> Option<&ThreadView> {
        self.0.get(server_id)?.get(thread_id)?.as_deref()
    }

    /// What makes the clients' list of the server `threads`: those they show otherwise or not at
    /// all, and the ids of those that are gone.
    pub fn changes(&self, server_id: &str, threads: Vec<ThreadView>) -> (Vec<ThreadView>, Vec<String>) {
        let listed: HashSet<&str> = threads.iter().map(|thread| thread.thread.id.as_str()).collect();
        let told = self.0.get(server_id).into_iter().flat_map(HashMap::keys);
        let gone = told.filter(|id| !listed.contains(id.as_str())).cloned().collect();
        let differs = |thread: &ThreadView| self.last(server_id, &thread.thread.id) != Some(thread);
        (threads.iter().filter(|thread| differs(thread)).cloned().collect(), gone)
    }
}
