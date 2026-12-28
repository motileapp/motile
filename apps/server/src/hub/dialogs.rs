//! The system dialogs on the server's screen, for the threads they may hold up: those whose agents
//! ran commands as one opened, or only the one that ran the program the dialog names. Each shows it
//! until it closes, and an agent that is working is told, to make of it what it will. An agent that
//! may answer dialogs has a minute to, before its thread shows it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::wire::{Actor, Dialog, Queued, ServerReason};
use sysinfo::{ProcessesToUpdate, System};

use super::{Hub, Live, new_id, wake};
use crate::dialogs;

/// How long an agent that may answer a dialog has to, before the user is told of it.
const ANSWERED_WITHIN: Duration = Duration::from_secs(60);

impl Hub {
    /// Has the server watch for dialogs from now on: on the screen, or in the stand-in screen's folder.
    pub fn keep_dialogs_watched(self: &Arc<Self>, stand_in: Option<PathBuf>) {
        dialogs::keep_watching(self, stand_in);
    }

    pub(crate) async fn dialog_opened(self: &Arc<Self>, dialog: Dialog) {
        self.open_dialogs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(dialog.id.clone());
        let working = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                let works = thread.archived_at.is_none() && (thread.running || thread.monitoring);
                works.then(|| (thread.id.clone(), live.run.as_ref().and_then(|run| run.process_id())))
            })
            .await;
        let asker = dialog.text.as_deref().and_then(dialogs::asker);
        let roots: Vec<(String, u32)> = working.iter().filter_map(|(id, pid)| Some((id.clone(), (*pid)?))).collect();
        let asked = match asker {
            Some(name) => tokio::task::spawn_blocking(move || running_under(&roots, &name)).await.unwrap_or_default(),
            None => HashSet::new(),
        };
        let held: Vec<String> = match asked.is_empty() {
            true => working.into_iter().map(|(id, _)| id).collect(),
            false => asked.into_iter().collect(),
        };
        let mut answering = Vec::new();
        for thread_id in held {
            let Some(mut live) = self.live(&thread_id).await else { continue };
            let answers =
                self.computer_use.access().is_some_and(|driver| driver.answers_dialogs) && given_answering(&live);
            if !answers {
                self.show_dialog(&mut live, &dialog);
            }
            let told = self.tell_of_dialog(&mut live, &dialog, answers).unwrap_or_else(|error| {
                tracing::warn!(thread_id, "couldn't tell the agent of a dialog: {error:#}");
                false
            });
            match (answers, told) {
                (true, true) => answering.push(thread_id),
                (true, false) => self.show_dialog(&mut live, &dialog),
                (false, _) => {}
            }
        }
        if !answering.is_empty() {
            self.show_dialog_unanswered(dialog, answering);
        }
    }

    /// Shows the dialog in the threads whose agents were told to answer it, if it is still open a
    /// while later.
    fn show_dialog_unanswered(self: &Arc<Self>, dialog: Dialog, thread_ids: Vec<String>) {
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(ANSWERED_WITHIN).await;
            let Some(hub) = hub.upgrade() else { return };
            for thread_id in thread_ids {
                let Some(mut live) = hub.live(&thread_id).await else { continue };
                // Looked at with the thread held, so that a dialog closing now is taken off it after.
                if !hub.open_dialogs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&dialog.id) {
                    return;
                }
                let thread = &live.stored.thread;
                if thread.archived_at.is_some() || thread.moved_to.is_some() {
                    continue;
                }
                hub.show_dialog(&mut live, &dialog);
            }
        });
    }

    /// Shows the dialog in the thread until it closes, which marks it as needing the user.
    fn show_dialog(&self, live: &mut Live, dialog: &Dialog) {
        let thread = &mut live.stored.thread;
        if thread.dialogs.iter().any(|shown| shown.id == dialog.id) {
            return;
        }
        wake(thread, true);
        thread.dialogs.push(dialog.clone());
        if let Err(error) = self.store.save_thread(&live.stored) {
            tracing::error!(thread_id = live.stored.thread.id, "couldn't save a thread: {error:#}");
        }
        self.announce(&live.stored.thread);
    }

    pub(crate) async fn dialog_closed(&self, dialog_id: &str) {
        self.open_dialogs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(dialog_id);
        let held = self
            .each_thread(|live| {
                let thread = &live.stored.thread;
                thread.dialogs.iter().any(|dialog| dialog.id == dialog_id).then(|| thread.id.clone())
            })
            .await;
        for thread_id in held {
            let Some(mut live) = self.live(&thread_id).await else { continue };
            live.stored.thread.dialogs.retain(|dialog| dialog.id != dialog_id);
            if let Err(error) = self.store.save_thread(&live.stored) {
                tracing::error!(thread_id, "couldn't save a thread: {error:#}");
            }
            self.announce(&live.stored.thread);
        }
    }

    /// Tells an agent in the middle of a turn of the dialog, alongside what it does, and says whether
    /// it was told. One that rests isn't woken for it.
    fn tell_of_dialog(&self, live: &mut Live, dialog: &Dialog, answers: bool) -> anyhow::Result<bool> {
        let working = live.run.as_ref().is_some_and(|run| run.resting.is_none() && !run.received_result);
        if !working || !live.stored.thread.running {
            return Ok(false);
        }
        live.queued.push(Queued {
            id: new_id(),
            text: dialog_note(dialog, answers),
            attachments: Vec::new(),
            media: Vec::new(),
            skills: Vec::new(),
            held: false,
            steers: false,
            sending: false,
            notice: None,
            by: Actor::Server { reason: ServerReason::Dialog },
            context: None,
            programs: Vec::new(),
            side_chats: Vec::new(),
            runs_with: None,
            switches_to: None,
            merged: None,
        });
        let index = live.queued.len() - 1;
        let steered = live.steer(&self.store, index)?;
        if !steered {
            live.queued.remove(index);
        }
        Ok(steered)
    }
}

/// Whether the thread's agent was given a driver that answers dialogs.
fn given_answering(live: &Live) -> bool {
    let driver = live.run.as_ref().and_then(|run| run.mcp.as_ref()).and_then(|mcp| mcp.computer_use.as_ref());
    driver.is_some_and(|driver| driver.answers_dialogs)
}

/// What an agent is told of a dialog: that it may answer it, or that the user will.
pub fn dialog_note(dialog: &Dialog, answers: bool) -> String {
    let name = dialog.kind.name().to_lowercase();
    let said = dialog.text.as_ref().map(|text| format!(", which says: “{text}”")).unwrap_or_default();
    match answers {
        true => format!(
            "A {name} opened on this server's screen{said}. It may be what a command of yours waits on: such a command goes on only once someone answers it. If it is yours, answer it with the cua-driver tools, or cancel it and find another way if it needs a password you weren't given, and keep it from coming back where you can; if it belongs to other work, leave it. The user is alerted only if it is still open in a minute."
        ),
        false => format!(
            "A {name} opened on this server's screen{said}. It may be what a command of yours waits on: such a command goes on only once someone answers it, and your tools can't reach it. The user was told and can answer it from Motile."
        ),
    }
}

/// The threads under whose agents a program of that name runs.
fn running_under(roots: &[(String, u32)], name: &str) -> HashSet<String> {
    let Ok(mut system) = System::new() else { return HashSet::new() };
    system.refresh_processes(ProcessesToUpdate::All, true);
    let parents: HashMap<u32, u32> = system
        .processes()
        .iter()
        .filter_map(|(pid, process)| Some((pid.as_u32(), process.parent()?.as_u32())))
        .collect();
    let named = system.processes().iter().filter(|(_, process)| {
        let process_name = process.name().to_string_lossy();
        let file = process.exe().and_then(|exe| exe.file_name()).map(|file| file.to_string_lossy().into_owned());
        process_name.eq_ignore_ascii_case(name) || file.is_some_and(|file| file.eq_ignore_ascii_case(name))
    });
    let mut found = HashSet::new();
    for (pid, _) in named {
        let mut at = pid.as_u32();
        for _ in 0..64 {
            if let Some((thread_id, _)) = roots.iter().find(|(_, root)| *root == at) {
                found.insert(thread_id.clone());
                break;
            }
            let Some(parent) = parents.get(&at) else { break };
            at = *parent;
        }
    }
    found
}
