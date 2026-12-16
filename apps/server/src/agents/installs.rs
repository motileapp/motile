//! Notices an agent's CLI being installed, upgraded or removed while the server runs, by watching
//! the folders it would be in. Nothing runs while nothing in them changes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc;

use super::environment::Environment;
use super::executable_name;

/// How long an installer gets to finish writing before the CLI is asked its version.
const SETTLE: Duration = Duration::from_secs(2);

/// Calls `changed` whenever what is installed changes, until it returns false.
pub fn watch(environment: Environment, changed: impl Fn() -> bool + Send + 'static) {
    let folders = environment.search_folders();
    let (nudge, mut nudged) = mpsc::channel::<()>(1);
    let names: HashSet<&str> = crate::agent_accounts::AGENTS.into_iter().map(executable_name).collect();
    let wanted: HashSet<PathBuf> = folders.iter().flat_map(|folder| [folder.clone(), resolved(folder)]).collect();
    let handler = move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if event.kind.is_access() {
            return;
        }
        let relevant = event.paths.iter().map(|path| dunce::simplified(path)).any(|path| {
            path.file_stem()
                .and_then(|name| name.to_str())
                .is_some_and(|name| names.contains(name.to_ascii_lowercase().as_str()))
                || wanted.iter().any(|folder| folder.starts_with(path))
        });
        if relevant {
            let _ = nudge.try_send(());
        }
    };
    let mut watcher = match notify::recommended_watcher(handler) {
        Ok(watcher) => watcher,
        Err(error) => return tracing::warn!("can't notice agents being installed: {error}"),
    };
    // Watching from before this returns, so nothing installed after it is missed.
    let mut watched = HashSet::new();
    follow(&mut watcher, &folders, &mut watched);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                nudge = nudged.recv() => if nudge.is_none() { return },
                () = super::environment::path_changed() => {}
            }
            tokio::time::sleep(SETTLE).await;
            while nudged.try_recv().is_ok() {}
            // A folder just made is watched before it is looked in, so that a CLI installed into
            // it meanwhile is still noticed.
            follow(&mut watcher, &folders, &mut watched);
            if environment.refresh().await && !changed() {
                return;
            }
        }
    });
}

/// Watches each folder, or its parent while it doesn't exist yet, so that it is noticed once made.
fn follow(watcher: &mut impl Watcher, folders: &HashSet<PathBuf>, watched: &mut HashSet<PathBuf>) {
    let wanted: HashSet<PathBuf> = folders.iter().filter_map(|folder| watchable(folder)).collect();
    for gone in watched.difference(&wanted) {
        let _ = watcher.unwatch(gone);
    }
    watched.retain(|folder| wanted.contains(folder));
    for folder in wanted {
        if watched.contains(&folder) {
            continue;
        }
        match watcher.watch(&folder, RecursiveMode::NonRecursive) {
            Ok(()) => _ = watched.insert(folder),
            Err(error) => tracing::debug!("can't watch {} for agents: {error}", folder.display()),
        }
    }
}

/// The folder with the links on its way followed, as some watchers name what changed.
fn resolved(folder: &Path) -> PathBuf {
    if let Ok(folder) = crate::platform::canonicalize(folder) {
        return folder;
    }
    let parent = folder.parent().and_then(|parent| crate::platform::canonicalize(parent).ok());
    match (parent, folder.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => folder.to_path_buf(),
    }
}

fn watchable(folder: &Path) -> Option<PathBuf> {
    if folder.is_dir() {
        return Some(folder.to_path_buf());
    }
    folder.parent().filter(|parent| parent.is_dir()).map(Path::to_path_buf)
}

#[cfg(all(test, unix))]
mod tests {
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::Duration;

    use motile_protocol::wire::Agent;

    use super::super::environment::Environment;

    fn install(folder: &Path, version: &str) {
        let path = folder.join("agy");
        let staged = folder.join(".agy.new");
        std::fs::write(&staged, format!("#!/bin/sh\necho 'agy {version}'\n")).unwrap();
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(staged, path).unwrap();
    }

    fn environment(home: &Path) -> Environment {
        let bin = home.join("bin");
        let variables = HashMap::from([
            ("HOME".to_string(), home.display().to_string()),
            ("PATH".to_string(), format!("{}:/bin:/usr/bin", bin.display())),
        ]);
        Environment::fixed(variables, HashMap::new())
    }

    #[tokio::test]
    async fn finds_a_cli_installed_upgraded_and_removed() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let environment = environment(home.path());

        install(&bin, "1.0.0");
        assert!(environment.refresh().await);
        assert_eq!(environment.executable(Agent::Antigravity), Some(bin.join("agy")));
        assert_eq!(environment.version(Agent::Antigravity).as_deref(), Some("1.0.0"));
        assert!(!environment.refresh().await);

        install(&bin, "1.0.1");
        assert!(environment.refresh().await);
        assert_eq!(environment.version(Agent::Antigravity).as_deref(), Some("1.0.1"));

        std::fs::remove_file(bin.join("agy")).unwrap();
        assert!(environment.refresh().await);
        assert_eq!(environment.executable(Agent::Antigravity), None);
    }

    #[tokio::test]
    async fn tells_of_a_cli_installed_while_watching_even_into_a_new_folder() {
        let home = tempfile::tempdir().unwrap();
        let environment = environment(home.path());
        let (changed, mut told) = tokio::sync::mpsc::unbounded_channel();
        super::watch(environment.clone(), move || changed.send(()).is_ok());

        let bin = home.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        install(&bin, "2.0.0");

        tokio::time::timeout(Duration::from_secs(10), told.recv()).await.unwrap();
        assert_eq!(environment.version(Agent::Antigravity).as_deref(), Some("2.0.0"));
    }
}
