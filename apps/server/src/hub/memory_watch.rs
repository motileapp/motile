//! Watches each bot's memory, `MEMORY.md` in its home, its topics and the journal's months, and
//! tells the clients once one of them changed, by whoever, so that those showing them read them
//! again. Nothing runs while nothing in them changes.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use motile_protocol::wire::Message;
use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc;

use super::Hub;
use crate::bot_memory;

/// How long a file being written gets to be whole before the clients are told.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct MemoryWatch {
    watcher: Option<notify::RecommendedWatcher>,
    watched: HashSet<PathBuf>,
}

impl Hub {
    /// Tells the clients whenever a bot's memory changes on disk.
    pub fn keep_memory_watched(self: &Arc<Self>) {
        let (nudge, mut nudged) = mpsc::unbounded_channel::<PathBuf>();
        let handler = move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            if event.kind.is_access() {
                return;
            }
            for path in event.paths {
                let _ = nudge.send(path);
            }
        };
        let watcher = match notify::recommended_watcher(handler) {
            Ok(watcher) => watcher,
            Err(error) => return tracing::warn!("can't notice bots' memory changing: {error}"),
        };
        self.lock_memory_watch().watcher = Some(watcher);
        self.follow_memory_folders(&[]);
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(path) = nudged.recv().await {
                let mut paths = vec![path];
                tokio::time::sleep(SETTLE).await;
                while let Ok(path) = nudged.try_recv() {
                    paths.push(path);
                }
                let Some(hub) = hub.upgrade() else { return };
                hub.memory_changed(&paths);
            }
        });
    }

    /// Watches each bot's home, its topics' folder and its journal's, those that are there. Those
    /// in `changed` or under one are watched again, as one may have been made anew where one was.
    pub(super) fn follow_memory_folders(&self, changed: &[PathBuf]) {
        let mut watch = self.lock_memory_watch();
        let homes: Vec<PathBuf> = self.lock_bots().keys().map(|bot_id| self.bot_home(bot_id)).collect();
        let targets: HashSet<PathBuf> = homes
            .iter()
            .flat_map(|home| {
                [home.clone(), home.join(bot_memory::TOPICS), home.join(bot_memory::TOPICS).join("journal")]
            })
            .filter(|folder| std::fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()))
            .collect();
        let MemoryWatch { watcher, watched } = &mut *watch;
        let Some(watcher) = watcher else { return };
        let stale = |folder: &PathBuf| !targets.contains(folder) || changed.iter().any(|path| folder.starts_with(path));
        for gone in watched.iter().filter(|folder| stale(folder)) {
            let _ = watcher.unwatch(gone);
        }
        watched.retain(|folder| !stale(folder));
        for target in targets {
            if watched.contains(&target) {
                continue;
            }
            match watcher.watch(&target, RecursiveMode::NonRecursive) {
                Ok(()) => _ = watched.insert(target),
                Err(error) => tracing::debug!("can't watch {} for a bot's memory: {error}", target.display()),
            }
        }
    }

    /// Tells the clients of each bot whose memory the paths changed, once it did.
    fn memory_changed(&self, paths: &[PathBuf]) {
        let canonical = crate::platform::canonicalize(&self.bots_folder).unwrap_or_default();
        let paths: Vec<PathBuf> = paths
            .iter()
            .map(|path| match path.strip_prefix(&canonical) {
                Ok(rest) => self.bots_folder.join(rest),
                Err(_) => path.clone(),
            })
            .collect();
        let bot_ids: BTreeSet<String> = paths.iter().filter_map(|path| memory_of(&self.bots_folder, path)).collect();
        if bot_ids.is_empty() {
            return;
        }
        self.follow_memory_folders(&paths);
        for bot_id in bot_ids {
            let mut bots = self.lock_bots();
            let Some(state) = bots.get_mut(&bot_id) else { continue };
            state.memory_changed();
            let bot = state.bot.clone();
            drop(bots);
            self.send_list(Message::BotUpsert { bot });
        }
    }

    fn lock_memory_watch(&self) -> std::sync::MutexGuard<'_, MemoryWatch> {
        self.memory_watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The bot whose memory the path is part of, in the folder of the bots' homes.
fn memory_of(folder: &Path, path: &Path) -> Option<String> {
    let mut rest = path.strip_prefix(folder).ok()?.components();
    let bot_id = rest.next()?.as_os_str().to_str()?.to_string();
    let first = rest.next()?.as_os_str();
    (first == bot_memory::MEMORY || first == bot_memory::TOPICS).then_some(bot_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_memorys_files_are_its_changes() {
        let folder = Path::new("/data/bots");
        let of = |path: &str| memory_of(folder, Path::new(path));
        assert_eq!(of("/data/bots/b1/MEMORY.md"), Some("b1".into()));
        assert_eq!(of("/data/bots/b1/memory"), Some("b1".into()));
        assert_eq!(of("/data/bots/b1/memory/journal/2026-12.md"), Some("b1".into()));
        assert_eq!(of("/data/bots/b1/AGENTS.md"), None);
        assert_eq!(of("/data/bots/b1"), None);
        assert_eq!(of("/data/projects/b1/MEMORY.md"), None);
    }
}
