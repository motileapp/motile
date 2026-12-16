//! Watches the folders the agents find their skills in, for every project they were listed in
//! and every bot's home, and lists a project's skills again as soon as one is added, removed or edited there, for the
//! clients that follow them. Nothing runs while nothing in them changes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use motile_protocol::wire::bot_of_project;
use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc;

use super::Hub;
use crate::agents::skills;

/// How long a skill being written gets to be whole before it is listed.
const SETTLE: Duration = Duration::from_millis(300);
/// How recently a project's skills were listed for them to be listed again as they change. The
/// others are when they are next asked for, as their folders aren't as they were.
const RECENT: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct SkillWatch {
    watcher: Option<notify::RecommendedWatcher>,
    /// The folders and files skills are found by, and the same with their links followed, as some
    /// watchers name what changed.
    wanted: Arc<Mutex<HashSet<PathBuf>>>,
    watched: HashSet<PathBuf>,
}

impl Hub {
    /// Lists a project's skills again whenever one changes where its agents find them.
    pub fn keep_skills_watched(self: &Arc<Self>) {
        let (nudge, mut nudged) = mpsc::channel::<()>(1);
        let wanted = self.lock_skill_watch().wanted.clone();
        let handler = move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            if event.kind.is_access() {
                return;
            }
            let wanted = wanted.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let near =
                |path: &PathBuf| wanted.iter().any(|folder| path.starts_with(folder) || folder.starts_with(path));
            if event.paths.iter().any(near) {
                let _ = nudge.try_send(());
            }
        };
        let watcher = match notify::recommended_watcher(handler) {
            Ok(watcher) => watcher,
            Err(error) => return tracing::warn!("can't notice skills being added: {error}"),
        };
        self.lock_skill_watch().watcher = Some(watcher);
        let hub = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(hub) = hub.upgrade() {
                hub.follow_skill_folders().await;
            }
            while nudged.recv().await.is_some() {
                tokio::time::sleep(SETTLE).await;
                while nudged.try_recv().is_ok() {}
                let Some(hub) = hub.upgrade() else { return };
                hub.list_changed_skills().await;
            }
        });
    }

    async fn list_changed_skills(&self) {
        // A folder just made is watched before it is looked in, so that a skill put in it meanwhile
        // is still noticed.
        self.follow_skill_folders().await;
        let mut listed: Vec<(String, u64, Instant)> = self
            .lock_skills()
            .iter()
            .filter(|(_, listed)| listed.at.elapsed() < RECENT)
            .map(|(project_id, listed)| (project_id.clone(), listed.folders, listed.at))
            .collect();
        listed.sort_by_key(|(_, _, at)| std::cmp::Reverse(*at));
        for (project_id, folders, _) in listed {
            let Ok(path) = self.skills_path(&project_id).await else { continue };
            if self.skill_folders_stamp(&path) != folders {
                self.ask_skills(&project_id, &path).await;
            }
        }
    }

    /// Watches where the agents find the skills of each project they were listed in: each folder,
    /// or one above it while it isn't there yet, so that it is noticed once made.
    pub(super) async fn follow_skill_folders(&self) {
        let projects: Vec<String> = self.lock_skills().keys().cloned().collect();
        let mut paths: Vec<PathBuf> = {
            let stored = self.projects.lock().await;
            let listed = stored.iter().filter(|project| projects.contains(&project.id));
            listed.map(|project| PathBuf::from(&project.path)).collect()
        };
        let bots = self.lock_bots();
        let homes = projects
            .iter()
            .filter_map(|project_id| bot_of_project(project_id))
            .filter(|bot_id| bots.contains_key(*bot_id));
        paths.extend(homes.map(|bot_id| self.bot_home(bot_id)).collect::<Vec<_>>());
        drop(bots);
        let home = PathBuf::from(self.environment.variables.get("HOME").cloned().unwrap_or_default());
        let agents: Vec<_> =
            self.agent_accounts().iter().map(|account| (account.agent, self.account_environment(account))).collect();
        let found: HashSet<PathBuf> = paths
            .iter()
            .flat_map(|path| {
                agents.iter().flat_map(|(agent, environment)| skills::skill_folders(*agent, environment, path))
            })
            .collect();
        let mut watch = self.lock_skill_watch();
        let SkillWatch { watcher, wanted, watched } = &mut *watch;
        let Some(watcher) = watcher else { return };
        let targets: HashSet<PathBuf> = found.iter().filter_map(|path| watchable(path, &home, &paths)).collect();
        for gone in watched.difference(&targets) {
            let _ = watcher.unwatch(gone);
        }
        watched.retain(|folder| targets.contains(folder));
        for target in targets {
            if watched.contains(&target) {
                continue;
            }
            let inside = target.file_name().is_some_and(|name| name == "skills" || name == "commands");
            let mode =
                if inside && found.contains(&target) { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
            match watcher.watch(&target, mode) {
                Ok(()) => _ = watched.insert(target),
                Err(error) => tracing::debug!("can't watch {} for skills: {error}", target.display()),
            }
        }
        *wanted.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            found.iter().flat_map(|path| [path.clone(), resolved(path)]).collect();
    }

    fn lock_skill_watch(&self) -> std::sync::MutexGuard<'_, SkillWatch> {
        self.skill_watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The folder itself, or for a file or a folder not yet made the nearest folder above it, while
/// that is in a project or in the home folder's own, never one the projects or the home are in.
fn watchable(path: &Path, home: &Path, projects: &[PathBuf]) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    let folder = path.ancestors().skip(1).find(|folder| folder.is_dir())?;
    let in_project = projects.iter().any(|project| folder.starts_with(project));
    let holds_project = projects.iter().any(|project| project.starts_with(folder) && project != folder);
    let in_home = !home.as_os_str().is_empty() && folder.starts_with(home) && folder != home;
    (in_project || in_home && !holds_project).then(|| folder.to_path_buf())
}

/// The path with the links on its way followed.
fn resolved(path: &Path) -> PathBuf {
    if let Ok(path) = crate::platform::canonicalize(path) {
        return path;
    }
    let parent = path.parent().and_then(|parent| crate::platform::canonicalize(parent).ok());
    match (parent, path.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => path.to_path_buf(),
    }
}
