//! What the user picked for a thread's next message, by thread: the agent, the account, the model and
//! the effort. The thread goes on as it was until the message is sent, which carries the pick.

use std::collections::HashMap;

use motile_protocol::wire::{RunSettings, Thread};

use crate::cache::Cache;

const KEY: &str = "picks";

#[derive(Default)]
pub struct Picks {
    by_thread: HashMap<String, RunSettings>,
}

impl Picks {
    pub fn load(cache: &Cache) -> Self {
        Self { by_thread: cache.kept(KEY).unwrap_or_default() }
    }

    /// What was picked for the thread's next message, also while the thread runs the same: a message
    /// that waits before it may switch the thread first.
    pub fn of(&self, thread_id: &str) -> Option<&RunSettings> {
        self.by_thread.get(thread_id)
    }

    pub fn pick(&mut self, cache: &Cache, thread: &Thread, picked: RunSettings) {
        self.by_thread.insert(thread.id.clone(), picked);
        cache.keep(KEY, &self.by_thread);
        self.settle(cache, thread);
    }

    /// Forgets the pick once the thread rests with it.
    pub fn settle(&mut self, cache: &Cache, thread: &Thread) {
        if thread.running || self.of(&thread.id) != Some(&thread.run_settings()) {
            return;
        }
        self.forget(cache, &thread.id);
    }

    pub fn forget(&mut self, cache: &Cache, thread_id: &str) {
        if self.by_thread.remove(thread_id).is_some() {
            cache.keep(KEY, &self.by_thread);
        }
    }

    pub fn clear(&mut self) {
        self.by_thread.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::Agent;

    fn runs(model: &str) -> RunSettings {
        let (agent, agent_account) = (Agent::Claude, "claude".to_string());
        RunSettings { agent, agent_account, model: Some(model.to_string()), effort: None }
    }

    fn thread(model: &str, running: bool) -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": "t", "title": "Greeter", "project_id": "p", "cwd": "/", "agent": "claude", "agent_account": "claude",
            "model": model, "effort": null, "access": "full", "created_at": 0.0, "updated_at": 0.0, "done_at": null,
            "running": running, "needs_approval": false, "turn_ended_at": null, "rev": 0
        }))
        .unwrap()
    }

    #[test]
    fn a_pick_is_kept_until_the_thread_rests_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::open(&folder.path().join("cache.db")).unwrap();
        let mut picks = Picks::load(&cache);
        picks.pick(&cache, &thread("opus", true), runs("sonnet"));
        picks.settle(&cache, &thread("opus", false));
        assert_eq!(Picks::load(&cache).of("t"), Some(&runs("sonnet")), "it survives a restart");

        picks.settle(&cache, &thread("sonnet", true));
        assert!(picks.of("t").is_some(), "a message that waits may switch the thread before it");
        picks.settle(&cache, &thread("sonnet", false));
        assert_eq!(picks.of("t"), None);

        picks.pick(&cache, &thread("opus", false), runs("sonnet"));
        picks.pick(&cache, &thread("opus", false), runs("opus"));
        assert_eq!(Picks::load(&cache).of("t"), None, "what the thread runs already needs no pick");
    }
}
