//! Moving what names a model its account no longer lists on to the newest of the same family there:
//! the threads and the bots, what new ones start with, and what writes for Motile.

use motile_protocol::models::{continued, is_named, successor};
use motile_protocol::wire::{Agent, ModelInfo, Preference, Preferences, Thread, WriterPurpose};

use super::{Hub, Live, writes_at};
use crate::agents::claude;

/// How much later than the choice it renews a renewed one counts as made, in seconds, so that a
/// choice made since on a device the server hasn't heard from stays the newest.
const RENEWED_AFTER: f64 = 0.001;
/// What a new thread and a new bot start with on a server, by the names of the preferences before
/// the server's id.
const NEW_CHOICES: [(&str, &str); 2] = [("new.model-", "new.agentAccount-"), ("newBot.model-", "newBot.agentAccount-")];

/// The model to go on with, and what its agent is told to run.
struct Renewal {
    model: ModelInfo,
    runs: String,
}

impl Renewal {
    fn of<'a>(id: &str, listed: impl Iterator<Item = &'a ModelInfo>) -> Option<Self> {
        let model = successor(id, &listed.collect::<Vec<_>>())?;
        Some(Self { model: model.clone(), runs: continued(id, model) })
    }
}

impl Hub {
    /// Renews all that names a model. A thread whose agent works is renewed as its turn ends.
    pub(super) async fn renew_models(&self) {
        let models = self.models();
        let slots: Vec<_> = self.lock_threads().values().cloned().collect();
        for slot in slots {
            let due = self.renewal_of(&slot.announced(), &models).is_some();
            if !due {
                continue;
            }
            let mut live = slot.live.lock().await;
            if live.deleted || live.busy() {
                continue;
            }
            if let Err(error) = self.renew_model(&mut live) {
                tracing::warn!("couldn't renew the model of {}: {error:#}", live.stored.thread.id);
            }
        }
        self.renew_new_choices(&models);
        self.renew_writers();
    }

    fn renewal_of(&self, thread: &Thread, models: &[ModelInfo]) -> Option<Renewal> {
        let id = thread.model.as_deref()?;
        let account = self.account_of(thread).id;
        Renewal::of(id, models.iter().filter(|model| model.account == account))
    }

    /// Renews the thread's model, between its turns, and tells the process that is still there.
    pub(super) fn renew_model(&self, live: &mut Live) -> anyhow::Result<()> {
        let Some(renewal) = self.renewal_of(&live.stored.thread, &self.models()) else { return Ok(()) };
        let thread = &mut live.stored.thread;
        tracing::info!("{} goes on with {} after {:?}", thread.id, renewal.runs, thread.model);
        self.set_model(thread, Some(renewal.runs))?;
        let mut told = vec![claude::model_line(thread.model.as_deref())];
        if thread.effort.take_if(|effort| !renewal.model.efforts.contains(effort)).is_some() {
            told.push(claude::effort_line(None));
        }
        if thread.agent == Agent::Claude {
            for line in told {
                live.write(line);
            }
        }
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        self.refresh_context(live)?;
        Ok(())
    }

    /// Keeps the model the agent says it runs for a thread that was started without one, so that the
    /// clients show it.
    pub(super) fn learn_model(&self, live: &mut Live, running: &str) -> anyhow::Result<()> {
        if live.stored.thread.model.is_some() {
            return Ok(());
        }
        let account = self.account_of(&live.stored.thread).id;
        if !self.models().iter().any(|model| model.account == account && is_named(model, running)) {
            return Ok(());
        }
        let thread = &mut live.stored.thread;
        thread.model = Some(running.to_string());
        if thread.running {
            thread.last_run = Some(thread.run_settings());
        }
        self.store.save_thread(&live.stored)?;
        self.announce(&live.stored.thread);
        Ok(())
    }

    /// Renews what new threads and new bots start with on this server.
    fn renew_new_choices(&self, models: &[ModelInfo]) {
        let Some(links) = self.links() else { return };
        let me = links.me();
        let chosen = self.preferences();
        let mut renewed = Preferences::new();
        for (model, account) in NEW_CHOICES {
            let name = format!("{model}{me}");
            let Some(choice) = chosen.get(&name) else { continue };
            let Some(id) = choice.value.as_str() else { continue };
            let account = chosen.get(&format!("{account}{me}")).and_then(|account| account.value.as_str());
            let listed = models.iter().filter(|model| match account {
                Some(account) => model.account == account,
                None => model.agent != Agent::Antigravity,
            });
            let Some(renewal) = Renewal::of(id, listed) else { continue };
            let changed_at = choice.changed_at + RENEWED_AFTER;
            renewed.insert(name, Preference { value: renewal.runs.into(), changed_at });
        }
        if renewed.is_empty() {
            return;
        }
        if let Err(error) = self.set_preferences(renewed) {
            tracing::warn!("couldn't renew what new threads start with: {error:#}");
        }
    }

    fn renew_writers(&self) {
        let models = self.models();
        let mut renewed = false;
        for purpose in [WriterPurpose::Text, WriterPurpose::Dictation] {
            let pick = self.kept_writer_pick(purpose);
            let listed = models.iter().filter(|model| pick.can_be_of(model.agent));
            let Some(renewal) = pick.model.as_ref().and_then(|id| Renewal::of(id, listed)) else { continue };
            let effort = pick.effort.filter(|effort| writes_at(&renewal.model, effort));
            match self.keep_writer(purpose, Some(&renewal.model), effort) {
                Ok(()) => renewed = true,
                Err(error) => tracing::warn!("couldn't renew the model that writes: {error:#}"),
            }
        }
        if renewed {
            self.announce_server();
        }
    }
}
