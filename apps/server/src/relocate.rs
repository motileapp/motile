//! Moving a server's folder from `~/.local/share/motile` to `~/.motile`, and the projects of
//! `~/projects` into its `projects`, with everything that names them: the database, the worktrees,
//! the agents' sessions and settings, and the service.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// Written into the old folder before it moves, and taken away once everything names the new one,
/// so that a move cut off goes on at the next start.
const MARKER: &str = "relocating.json";
const MARKER_KEY: &str = "device.key";
const ACCOUNT: &str = "account.json";

#[derive(Serialize, Deserialize, Default)]
struct Marker {
    data: String,
    /// The folders of `~/projects` that moved, each from where it was to where it went: the whole
    /// folder at once, or those whose names were free. Set once they moved.
    #[serde(default)]
    projects: Option<Vec<(String, String)>>,
    /// Projects that were turned into one from a thread's folder without a project, and where
    /// they go among the projects. Worked out once.
    #[serde(default)]
    turned: Option<Vec<(String, String)>>,
}

/// Where a server keeps its files when it isn't told: `MOTILE_HOME`, or `~/.motile`.
pub fn default_folder() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("MOTILE_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(home));
    }
    Some(home()?.join(".motile"))
}

/// Whether `path` is where servers kept their files before `~/.motile`.
pub fn is_former(path: &Path) -> bool {
    former_folders().iter().any(|former| former == path)
}

/// The server folder from before `~/.motile` still waiting to move into `target`.
pub fn waiting(target: &Path) -> Option<PathBuf> {
    if target.join(MARKER_KEY).exists() {
        return None;
    }
    former_folders().into_iter().find(|former| {
        let real_folder = std::fs::symlink_metadata(former).is_ok_and(|meta| meta.is_dir());
        real_folder && former.join(MARKER_KEY).is_file()
    })
}

/// The server folder from before `~/.motile` that is a link to one kept elsewhere, as on another
/// disk, which stays where it is while `target` isn't linked to an account.
pub fn linked_elsewhere(target: &Path) -> Option<PathBuf> {
    linked_among(former_folders(), target)
}

fn linked_among(formers: Vec<PathBuf>, target: &Path) -> Option<PathBuf> {
    if target.join(ACCOUNT).is_file() {
        return None;
    }
    formers.into_iter().find(|former| {
        let link = std::fs::symlink_metadata(former).is_ok_and(|meta| meta.file_type().is_symlink());
        link && former.join(ACCOUNT).is_file()
    })
}

fn former_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        return Vec::new();
    }
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(|data| PathBuf::from(data).join("motile"));
    let local = home().map(|home| home.join(".local/share/motile"));
    xdg.into_iter().chain(local).collect()
}

pub fn home() -> Option<PathBuf> {
    if cfg!(windows) {
        return crate::platform::home_dir().ok();
    }
    std::env::var_os("HOME").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Moves the server's folder `from` to `to`. `finish` moves the projects and changes what names them.
pub fn move_folders(from: &Path, to: &Path) -> anyhow::Result<()> {
    let marker = Marker { data: from.to_string_lossy().into_owned(), ..Marker::default() };
    std::fs::write(from.join(MARKER), serde_json::to_string(&marker)?)?;
    tracing::info!(from = %from.display(), to = %to.display(), "moving the server's folder");
    if std::fs::remove_dir(to).is_err() && to.exists() {
        anyhow::bail!(
            "{} is in the way of the server's folder. Move it away and start the server again.",
            to.display()
        );
    }
    move_folder(from, to)
}

/// Takes away the links to `data` that moves used to leave where the server's folder was.
pub fn remove_former_links(data: &Path) {
    for former in former_folders() {
        remove_link(&former, data);
    }
}

fn remove_link(former: &Path, data: &Path) {
    let is_link = std::fs::symlink_metadata(former).is_ok_and(|meta| meta.file_type().is_symlink());
    if !is_link || crate::platform::canonicalize(former).ok().as_deref() != Some(data) {
        return;
    }
    if let Err(error) = std::fs::remove_file(former) {
        tracing::warn!(at = %former.display(), "couldn't remove the link to the server's folder: {error}");
    }
}

fn move_folder(from: &Path, to: &Path) -> anyhow::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another disk: copied whole, then taken away.
    let copied = Command::new("cp").arg("-a").arg(from).arg(to).status()?;
    anyhow::ensure!(copied.success(), "{} couldn't be copied to {}.", from.display(), to.display());
    std::fs::remove_dir_all(from).with_context(|| format!("{} was copied but can't be removed.", from.display()))
}

/// `~/projects` into `to`, at once when `to` isn't there yet, or folder by folder, leaving those
/// whose name is taken where they are. Answers with what moved where.
fn move_projects(from: &Path, to: &Path) -> Vec<(String, String)> {
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let real_folder = std::fs::symlink_metadata(from).is_ok_and(|meta| meta.is_dir());
    if !real_folder {
        return Vec::new();
    }
    if !to.exists() && move_folder(from, to).is_ok() {
        return vec![(path(from), path(to))];
    }
    let _ = std::fs::create_dir_all(to);
    let Ok(entries) = std::fs::read_dir(from) else { return Vec::new() };
    let mut moved = Vec::new();
    for entry in entries.flatten() {
        let target = to.join(entry.file_name());
        if target.exists() {
            tracing::warn!(folder = %entry.path().display(), "left where it was: its name is taken among the projects");
            continue;
        }
        match move_folder(&entry.path(), &target) {
            Ok(()) => moved.push((path(&entry.path()), path(&target))),
            Err(error) => {
                tracing::warn!(folder = %entry.path().display(), "couldn't move it among the projects: {error:#}")
            }
        }
    }
    let _ = std::fs::remove_dir(from);
    moved
}

fn save(marker: &Marker, path: &Path) -> anyhow::Result<()> {
    std::fs::write(path, serde_json::to_string(marker)?).context("The note of the server's move can't be written.")
}

/// Has everything that named the old folders name the new ones, when a move is under way in `data`.
/// Answers with the folder it moved from once it is done.
pub fn finish(data: &Path, home: &Path) -> anyhow::Result<Option<String>> {
    let marker_path = data.join(MARKER);
    let Ok(text) = std::fs::read_to_string(&marker_path) else { return Ok(None) };
    let mut marker: Marker = serde_json::from_str(&text).context("The note of the server's move can't be read.")?;
    let database = data.join("motile.sqlite");
    let projects = data.join("projects");
    let moved_projects = match marker.projects.take() {
        Some(moved) => moved,
        None => move_projects(&home.join("projects"), &projects),
    };
    marker.projects = Some(moved_projects.clone());
    save(&marker, &marker_path)?;
    let data_move = (marker.data.clone(), data.to_string_lossy().into_owned());
    let mut moves = Moves::new(std::iter::once(data_move).chain(moved_projects).collect());

    let turned = match marker.turned.take() {
        Some(turned) => turned,
        None => turned_projects(&database, &moves, data, &projects)?,
    };
    marker.turned = Some(turned.clone());
    save(&marker, &marker_path)?;
    for (from, to) in &turned {
        let now_at = moves.path(from).unwrap_or_else(|| from.clone());
        if Path::new(&now_at).is_dir() && !Path::new(to).exists() {
            std::fs::rename(&now_at, to).with_context(|| format!("{now_at} can't be moved to {to}."))?;
        }
    }
    moves = Moves::new(moves.0.into_iter().chain(turned).collect());

    let folders = rewrite_database(&database, &moves)?;
    repair_worktrees(&database, &projects, &moves);
    let agent_folders =
        folders.into_iter().chain(["claude", "codex", "gemini"].map(|agent| home.join(format!(".{agent}"))));
    for folder in agent_folders {
        rewrite_agent_folder(&folder, &moves);
    }
    rewrite_file(&home.join(".claude.json"), &moves);
    std::fs::remove_file(&marker_path)?;
    tracing::info!(folder = %data.display(), "the server's folder moved");
    Ok(Some(marker.data))
}

/// Has the service run the server in `data` instead of the folder it moved from.
pub fn point_service(from: &str, data: &Path) {
    let moves = Moves::new(vec![(from.to_string(), data.to_string_lossy().into_owned())]);
    for file in crate::service::definitions() {
        rewrite_file(&file, &moves);
    }
    crate::service::reread_definitions();
}

/// The projects that were a thread's folder without a project, each with a free folder among the
/// projects named after its words.
fn turned_projects(
    database: &Path,
    moves: &Moves,
    data: &Path,
    projects: &Path,
) -> anyhow::Result<Vec<(String, String)>> {
    let no_project = data.join("no-project");
    let paths = project_paths(database)?;
    let mut taken = Vec::new();
    let mut turned = Vec::new();
    for path in paths {
        let now_at = moves.path(&path).unwrap_or_else(|| path.clone());
        let Some(folder) = Path::new(&now_at).strip_prefix(&no_project).ok().and_then(|rest| rest.to_str()) else {
            continue;
        };
        if folder.is_empty() || folder.contains('/') {
            continue;
        }
        let name = free_name(projects, &project_name(folder), |name| taken.iter().any(|taken: &String| taken == name));
        taken.push(name.clone());
        turned.push((path, projects.join(name).to_string_lossy().into_owned()));
    }
    Ok(turned)
}

fn project_paths(database: &Path) -> rusqlite::Result<Vec<String>> {
    let connection = Connection::open(database)?;
    let mut statement = connection.prepare("SELECT path FROM projects")?;
    statement.query_map([], |row| row.get(0))?.collect()
}

/// The words of a folder of a thread without a project, without its day before them and its
/// thread's id after.
pub fn project_name(folder: &str) -> String {
    let parts: Vec<&str> = folder.split('-').collect();
    let is_day = parts.len() > 3
        && parts[..3]
            .iter()
            .zip([4, 2, 2])
            .all(|(part, len)| part.len() == len && part.chars().all(|c| c.is_ascii_digit()));
    let words = if is_day { &parts[3..] } else { &parts[..] };
    let words = match words.len() > 1 && words[words.len() - 1].len() == 8 {
        true => &words[..words.len() - 1],
        false => words,
    };
    match words.join("-") {
        name if name.is_empty() => "project".to_string(),
        name => name,
    }
}

/// `name`, or `name-2`, `name-3` and on: the first that isn't a folder in `root` nor `taken`.
pub fn free_name(root: &Path, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let free = |candidate: &str| !root.join(candidate).exists() && !taken(candidate);
    if free(name) {
        return name.to_string();
    }
    (2..).map(|n| format!("{name}-{n}")).find(|candidate| free(candidate)).unwrap_or_default()
}

/// Rewrites the paths the server keeps, all at once. Answers with the folders its agents' sessions
/// are kept in, as they are now.
fn rewrite_database(database: &Path, moves: &Moves) -> anyhow::Result<Vec<PathBuf>> {
    let mut connection = Connection::open(database)?;
    let transaction = connection.transaction()?;
    for (table, column) in [
        ("projects", "path"),
        ("projects", "icon"),
        ("threads", "cwd"),
        ("attachments", "path"),
        ("thread_sessions", "sessions_folder"),
    ] {
        rewrite_column(&transaction, table, column, moves)?;
    }
    transaction.commit()?;
    let mut statement = connection.prepare("SELECT DISTINCT sessions_folder FROM thread_sessions")?;
    let folders = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(folders.into_iter().map(PathBuf::from).collect())
}

fn rewrite_column(connection: &Connection, table: &str, column: &str, moves: &Moves) -> rusqlite::Result<()> {
    let has_table: Option<String> = connection
        .query_row("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |row| row.get(0))
        .optional()?;
    if has_table.is_none() {
        return Ok(());
    }
    let select = format!("SELECT rowid, {column} FROM {table} WHERE {column} IS NOT NULL");
    let rows: Vec<(i64, String)> = {
        let mut statement = connection.prepare(&select)?;
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?
    };
    let update = format!("UPDATE {table} SET {column} = ?2 WHERE rowid = ?1");
    for (rowid, value) in rows {
        if let Some(moved) = moves.path(&value) {
            connection.execute(&update, params![rowid, moved])?;
        }
    }
    Ok(())
}

/// Has git find the worktrees again, now that the repositories and the worktrees both moved: every
/// project's, and every repository's among the projects.
fn repair_worktrees(database: &Path, projects: &Path, moves: &Moves) {
    let mut repositories: Vec<PathBuf> =
        project_paths(database).unwrap_or_default().into_iter().map(PathBuf::from).collect();
    if let Ok(entries) = std::fs::read_dir(projects) {
        repositories.extend(entries.flatten().map(|entry| entry.path()));
    }
    repositories.sort();
    repositories.dedup();
    for repository in repositories.iter().filter(|repository| repository.join(".git").is_dir()) {
        let linked = linked_worktrees(repository, moves);
        let mut command = Command::new("git");
        command.arg("-C").arg(repository).args(["worktree", "repair"]).args(&linked);
        match command.output() {
            Ok(output) if output.status.success() => {}
            Ok(output) => tracing::warn!(
                repository = %repository.display(),
                "git couldn't repair its worktrees: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            Err(error) => tracing::warn!(repository = %repository.display(), "git couldn't be run: {error}"),
        }
    }
}

/// Where the repository's linked worktrees are now: where it last knew them, moved.
fn linked_worktrees(repository: &Path, moves: &Moves) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(repository.join(".git/worktrees")) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("gitdir")).ok())
        .filter_map(|gitdir| {
            let gitdir = gitdir.trim();
            let folder = gitdir.strip_suffix("/.git").unwrap_or(gitdir).to_string();
            let folder = moves.path(&folder).unwrap_or(folder);
            Path::new(&folder).is_dir().then_some(folder)
        })
        .collect()
}

/// Claude Code's, Codex's and Antigravity's folder: the paths in their settings, Codex's sessions
/// and Claude Code's folders of sessions named after their folders.
fn rewrite_agent_folder(folder: &Path, moves: &Moves) {
    if !folder.is_dir() {
        return;
    }
    for name in [".claude.json", "settings.json", "settings.local.json", "config.toml"] {
        rewrite_file(&folder.join(name), moves);
    }
    if let Ok(entries) = std::fs::read_dir(folder.join("config")) {
        for entry in entries.flatten().filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json")) {
            rewrite_file(&entry.path(), moves);
        }
    }
    if let Ok(entries) = std::fs::read_dir(folder) {
        let codex_states = entries.flatten().map(|entry| entry.path()).filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            name.starts_with("state_") && name.ends_with(".sqlite")
        });
        for state in codex_states {
            if let Err(error) = rewrite_codex_state(&state, moves) {
                tracing::warn!(file = %state.display(), "couldn't move Codex's sessions: {error:#}");
            }
        }
    }
    rename_claude_sessions(&folder.join("projects"), moves);
}

fn rewrite_codex_state(state: &Path, moves: &Moves) -> rusqlite::Result<()> {
    let mut connection = Connection::open(state)?;
    let transaction = connection.transaction()?;
    rewrite_column(&transaction, "threads", "rollout_path", moves)?;
    rewrite_column(&transaction, "threads", "cwd", moves)?;
    transaction.commit()
}

/// Claude Code keeps a folder's sessions in one named after it; each takes its folder's new name,
/// joining one that is there already.
fn rename_claude_sessions(sessions: &Path, moves: &Moves) {
    let Ok(entries) = std::fs::read_dir(sessions) else { return };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(String::from) else { continue };
        let Some(renamed) = moves.claude_folder(&name) else { continue };
        let target = sessions.join(&renamed);
        if !target.exists() {
            if let Err(error) = std::fs::rename(entry.path(), &target) {
                tracing::warn!(folder = name, "couldn't rename Claude Code's sessions: {error}");
            }
            continue;
        }
        let Ok(files) = std::fs::read_dir(entry.path()) else { continue };
        for file in files.flatten() {
            let _ = std::fs::rename(file.path(), target.join(file.file_name()));
        }
        let _ = std::fs::remove_dir(entry.path());
    }
}

fn rewrite_file(file: &Path, moves: &Moves) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    let Some(rewritten) = moves.text(&text) else { return };
    let staged = file.with_extension("motile-moving");
    let written = std::fs::write(&staged, rewritten).and_then(|_| std::fs::rename(&staged, file));
    if let Err(error) = written {
        tracing::warn!(file = %file.display(), "couldn't name the server's new folder in it: {error}");
    }
}

/// Folders that moved, each from where it was to where it is, the deepest first.
pub struct Moves(Vec<(String, String)>);

impl Moves {
    pub fn new(mut moves: Vec<(String, String)>) -> Self {
        moves.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        Self(moves)
    }

    /// Where `path` is now, when it was in a folder that moved.
    pub fn path(&self, path: &str) -> Option<String> {
        self.0.iter().find_map(|(from, to)| {
            let end = from.len();
            let inside = path.len() >= end
                && same(&path.as_bytes()[..end], from.as_bytes())
                && (path.len() == end || path.as_bytes()[end] == b'/');
            inside.then(|| format!("{to}{}", &path[end..]))
        })
    }

    /// `text` with every path in a folder that moved where it is now, when there is one.
    pub fn text(&self, text: &str) -> Option<String> {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut at = 0;
        while at < bytes.len() {
            let starts_path = at == 0 || !is_path_byte(bytes[at - 1]);
            let found = starts_path.then(|| {
                self.0.iter().find(|(from, _)| {
                    let end = at + from.len();
                    end <= bytes.len()
                        && same(&bytes[at..end], from.as_bytes())
                        && (end == bytes.len() || !is_path_byte(bytes[end]) || bytes[end] == b'/')
                })
            });
            match found.flatten() {
                Some((from, to)) => {
                    out.push_str(&text[copied..at]);
                    out.push_str(to);
                    at += from.len();
                    copied = at;
                }
                None => at += 1,
            }
        }
        (copied > 0).then(|| out + &text[copied..])
    }

    /// The new name of a folder of Claude Code's sessions, named after the folder they were in.
    pub fn claude_folder(&self, name: &str) -> Option<String> {
        self.0.iter().find_map(|(from, to)| {
            let from = claude_name(from);
            let end = from.len();
            let inside = name.len() >= end
                && same(&name.as_bytes()[..end], from.as_bytes())
                && (name.len() == end || name.as_bytes()[end] == b'-');
            inside.then(|| format!("{}{}", claude_name(to), &name[end..]))
        })
    }
}

/// The name Claude Code gives the folder it keeps a folder's sessions in.
fn claude_name(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/' | b'~')
}

/// Whether two spellings name the same folder: on a Mac and on Windows, whatever their case.
fn same(a: &[u8], b: &[u8]) -> bool {
    match cfg!(any(target_os = "macos", windows)) {
        true => a.eq_ignore_ascii_case(b),
        false => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moves() -> Moves {
        Moves::new(vec![
            ("/home/ann/.local/share/motile".into(), "/home/ann/.motile".into()),
            ("/home/ann/projects".into(), "/home/ann/.motile/projects".into()),
            (
                "/home/ann/.local/share/motile/no-project/2026-12-10-menu-bar-1a2b3c4d".into(),
                "/home/ann/.motile/projects/menu-bar".into(),
            ),
        ])
    }

    #[test]
    fn moves_paths_in_folders_that_moved() {
        let moves = moves();
        assert_eq!(moves.path("/home/ann/projects/api").as_deref(), Some("/home/ann/.motile/projects/api"));
        assert_eq!(moves.path("/home/ann/projects").as_deref(), Some("/home/ann/.motile/projects"));
        assert_eq!(
            moves.path("/home/ann/.local/share/motile/worktrees/api/1").as_deref(),
            Some("/home/ann/.motile/worktrees/api/1")
        );
        assert_eq!(
            moves.path("/home/ann/.local/share/motile/no-project/2026-12-10-menu-bar-1a2b3c4d/src").as_deref(),
            Some("/home/ann/.motile/projects/menu-bar/src")
        );
        assert_eq!(moves.path("/home/ann/projects-old/api"), None);
        assert_eq!(moves.path("/home/ann/code/api"), None);
    }

    #[test]
    fn moves_paths_written_in_settings() {
        let settings = r#"{"command": "/home/ann/projects/studio/bin/serve", "cwd": "/home/ann/projects", "other": "/srv/home/ann/projects/x", "next": "/home/ann/projectsX"}"#;
        assert_eq!(
            moves().text(settings).as_deref(),
            Some(
                r#"{"command": "/home/ann/.motile/projects/studio/bin/serve", "cwd": "/home/ann/.motile/projects", "other": "/srv/home/ann/projects/x", "next": "/home/ann/projectsX"}"#
            )
        );
        assert_eq!(moves().text("nothing here"), None);
        let unit = "ExecStart=/home/ann/.local/bin/motile run --data-dir /home/ann/.local/share/motile\n";
        assert_eq!(
            moves().text(unit).as_deref(),
            Some("ExecStart=/home/ann/.local/bin/motile run --data-dir /home/ann/.motile\n")
        );
    }

    #[test]
    fn renames_claude_codes_folders_of_sessions() {
        let moves = moves();
        assert_eq!(moves.claude_folder("-home-ann-projects-api").as_deref(), Some("-home-ann--motile-projects-api"));
        assert_eq!(
            moves.claude_folder("-home-ann--local-share-motile-worktrees-api-1").as_deref(),
            Some("-home-ann--motile-worktrees-api-1")
        );
        assert_eq!(moves.claude_folder("-home-ann-projectsx"), None);
        assert_eq!(moves.claude_folder("-home-ann-code"), None);
    }

    #[test]
    fn names_a_turned_project_after_its_words() {
        assert_eq!(project_name("2026-12-10-fix-the-menu-bar-1a2b3c4d"), "fix-the-menu-bar");
        assert_eq!(project_name("2026-12-10-1a2b3c4d"), "1a2b3c4d");
        assert_eq!(project_name("notes"), "notes");
    }

    #[cfg(unix)]
    fn git(folder: &Path, arguments: &[&str]) {
        let output = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(arguments)
            .current_dir(folder)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    #[cfg(unix)]
    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    // A server only ever moved from `~/.local/share/motile`, where none ran on Windows.
    #[cfg(unix)]
    #[test]
    fn moves_a_server_and_its_projects_with_everything_that_names_them() {
        let root = tempfile::tempdir().unwrap();
        let root = crate::platform::canonicalize(root.path()).unwrap();
        let home = root.join("home");
        let former = home.join(".local/share/motile");
        let api = home.join("projects/api");
        let worktree = former.join("worktrees/api/t1");
        let turned = former.join("no-project/2026-12-10-menu-bar-1a2b3c4d");
        let claude = former.join("gateway/claude");
        let codex = former.join("gateway/codex");
        for folder in [&api, &turned, &claude.join("projects"), &codex] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(former.join("device.key"), "key").unwrap();
        git(&api, &["init", "-q", "-b", "main"]);
        git(&api, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&api, &["worktree", "add", "-q", "-b", "t1", worktree.to_str().unwrap()]);

        let path = |path: &Path| path.to_string_lossy().into_owned();
        drop(crate::store::Store::open(&former.join("motile.sqlite")).unwrap());
        let database = Connection::open(former.join("motile.sqlite")).unwrap();
        for (id, folder) in [("p1", &api), ("p2", &turned)] {
            database
                .execute("INSERT INTO projects (id, path, created_at) VALUES (?1, ?2, 0)", params![id, path(folder)])
                .unwrap();
        }
        let insert_thread =
            "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
            VALUES (?1, 'T', 'generated', ?2, ?3, 'claude', 'full', 0, 0)";
        for (id, project, cwd) in [("t1", "p1", &worktree), ("t2", "p1", &api), ("t3", "p2", &turned)] {
            database.execute(insert_thread, params![id, project, path(cwd)]).unwrap();
        }
        for (agent, folder) in [("claude", &claude), ("codex", &codex)] {
            database
                .execute(
                    "INSERT INTO thread_sessions (thread_id, agent, sessions_folder) VALUES ('t1', ?1, ?2)",
                    params![agent, path(folder)],
                )
                .unwrap();
        }
        drop(database);

        let serve = api.join("bin/serve");
        std::fs::write(
            claude.join(".claude.json"),
            format!(r#"{{"mcpServers": {{"a": {{"command": "{}"}}}}}}"#, serve.display()),
        )
        .unwrap();
        let sessions = claude.join("projects").join(claude_name(&path(&api)));
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(sessions.join("s1.jsonl"), "{}").unwrap();
        let rollout = codex.join("sessions/rollout-1.jsonl");
        let state = Connection::open(codex.join("state_5.sqlite")).unwrap();
        state
            .execute("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL, cwd TEXT NOT NULL)", [])
            .unwrap();
        state.execute("INSERT INTO threads VALUES ('c1', ?1, ?2)", params![path(&rollout), path(&worktree)]).unwrap();
        drop(state);

        let target = home.join(".motile");
        move_folders(&former, &target).unwrap();
        assert_eq!(finish(&target, &home).unwrap().as_deref(), Some(path(&former).as_str()));

        assert!(std::fs::symlink_metadata(&former).is_err(), "no link is left where it was");
        assert!(!home.join("projects").exists());
        let moved_api = target.join("projects/api");
        let menu_bar = target.join("projects/menu-bar");
        let moved_worktree = target.join("worktrees/api/t1");
        assert!(menu_bar.is_dir() && !target.join("no-project/2026-12-10-menu-bar-1a2b3c4d").exists());

        let database = Connection::open(target.join("motile.sqlite")).unwrap();
        let column = |sql: &str| -> Vec<String> {
            let mut statement = database.prepare(sql).unwrap();
            statement.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(column("SELECT path FROM projects ORDER BY id"), [path(&moved_api), path(&menu_bar)]);
        assert_eq!(
            column("SELECT cwd FROM threads ORDER BY id"),
            [path(&moved_worktree), path(&moved_api), path(&menu_bar)]
        );
        let gateway = target.join("gateway");
        assert_eq!(
            column("SELECT sessions_folder FROM thread_sessions ORDER BY agent"),
            [path(&gateway.join("claude")), path(&gateway.join("codex"))]
        );

        git(&moved_worktree, &["status", "--short"]);
        git(&moved_api, &["worktree", "list"]);
        assert!(text(&moved_worktree.join(".git")).contains(&path(&moved_api)));

        assert!(text(&gateway.join("claude/.claude.json")).contains(&path(&moved_api.join("bin/serve"))));
        let moved_sessions = gateway.join("claude/projects").join(claude_name(&path(&moved_api)));
        assert!(moved_sessions.join("s1.jsonl").is_file());
        let state = Connection::open(gateway.join("codex/state_5.sqlite")).unwrap();
        let (rollout, cwd): (String, String) =
            state.query_row("SELECT rollout_path, cwd FROM threads", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!((rollout, cwd), (path(&gateway.join("codex/sessions/rollout-1.jsonl")), path(&moved_worktree)));

        assert_eq!(finish(&target, &home).unwrap(), None, "once moved, it is done");
    }

    #[cfg(unix)]
    #[test]
    fn keeps_a_linked_server_folder_where_it_points() {
        let root = tempfile::tempdir().unwrap();
        let root = crate::platform::canonicalize(root.path()).unwrap();
        let kept = root.join("disk/motile");
        let former = root.join("home/.local/share/motile");
        let target = root.join("home/.motile");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::create_dir_all(former.parent().unwrap()).unwrap();
        std::fs::write(kept.join(ACCOUNT), "{}").unwrap();
        std::os::unix::fs::symlink(&kept, &former).unwrap();

        assert_eq!(linked_among(vec![former.clone()], &target), Some(former.clone()));

        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join(ACCOUNT), "{}").unwrap();
        assert_eq!(linked_among(vec![former.clone()], &target), None, "a linked ~/.motile wins");

        std::fs::remove_file(target.join(ACCOUNT)).unwrap();
        std::fs::remove_file(&former).unwrap();
        std::os::unix::fs::symlink(&target, &former).unwrap();
        assert_eq!(linked_among(vec![former], &target), None, "the link a move leaves isn't kept");
    }

    #[cfg(unix)]
    #[test]
    fn removes_only_a_link_to_the_servers_folder() {
        let root = tempfile::tempdir().unwrap();
        let root = crate::platform::canonicalize(root.path()).unwrap();
        let (data, other) = (root.join(".motile"), root.join("other"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&other).unwrap();
        let (to_data, to_other, real) = (root.join("to-data"), root.join("to-other"), root.join("real"));
        std::os::unix::fs::symlink(&data, &to_data).unwrap();
        std::os::unix::fs::symlink(&other, &to_other).unwrap();
        std::fs::create_dir(&real).unwrap();
        for former in [&to_data, &to_other, &real] {
            remove_link(former, &data);
        }
        assert!(std::fs::symlink_metadata(&to_data).is_err());
        assert!(to_other.is_dir() && real.is_dir() && data.is_dir());
    }

    #[test]
    fn finds_a_free_name() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("api")).unwrap();
        std::fs::create_dir(root.path().join("api-2")).unwrap();
        assert_eq!(free_name(root.path(), "api", |_| false), "api-3");
        assert_eq!(free_name(root.path(), "web", |name| name == "web"), "web-2");
        assert_eq!(free_name(root.path(), "cli", |_| false), "cli");
    }
}
