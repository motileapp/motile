//! Every call that differs between the operating systems the server runs on.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Output;

use tokio::io::AsyncWriteExt;

/// How a process group is asked to stop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    Interrupt,
    Terminate,
    Kill,
}

/// A command that opens no console window on Windows, and on a Mac keeps nothing of the server's open.
pub fn command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    hide_window(command.as_std_mut());
    #[cfg(target_os = "macos")]
    inherit_only_stdio(&mut command);
    command
}

pub fn std_command(program: impl AsRef<OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    hide_window(&mut command);
    command
}

/// What the child prints, read while it is given its input: one that answers as it reads stops
/// reading once nobody takes its answer. Input it didn't read fails only a child that says it succeeded.
pub async fn output_given(mut child: tokio::process::Child, input: Option<&str>) -> std::io::Result<Output> {
    let stdin = child.stdin.take();
    let write = async move {
        let (Some(mut stdin), Some(input)) = (stdin, input) else { return Ok(()) };
        stdin.write_all(input.as_bytes()).await
    };
    let (written, output) = tokio::join!(write, child.wait_with_output());
    let output = output?;
    if output.status.success() {
        written?;
    }
    Ok(output)
}

/// Stops the group once dropped, unless its program ended by itself.
pub struct StopOnDrop(Option<Group>);

impl StopOnDrop {
    pub fn new(group: Group) -> Self {
        Self(Some(group))
    }

    /// What the program left running, such as a daemon of git's, goes on.
    pub fn ended(mut self) {
        if let Some(group) = self.0.take() {
            group.let_go();
        }
    }
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        if let Some(group) = &self.0 {
            stop_group(group.process_id(), Stop::Kill);
        }
    }
}

/// The path with its links resolved, refused when it is on another machine. On Windows it has no
/// `\\?\` in front where it can do without.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let path = path.as_ref();
    refuse_remote(path)?;
    let resolved = dunce::canonicalize(path)?;
    refuse_remote(&resolved)?;
    Ok(resolved)
}

pub async fn canonicalize_async(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let path = path.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || canonicalize(path)).await.map_err(std::io::Error::other)?
}

/// A path on another machine (`\\host\share`, `//host/x`, a device path): opening one would
/// make Windows sign in to that host with the user's credentials.
pub fn is_remote(path: &Path) -> bool {
    motile_protocol::paths::is_remote(&path.to_string_lossy())
}

fn refuse_remote(path: &Path) -> std::io::Result<()> {
    match is_remote(path) {
        true => {
            Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Paths on other machines aren't opened."))
        }
        false => Ok(()),
    }
}

/// The path when it, and every link on the way to it, stays on this machine.
pub fn local_path(path: &Path) -> std::io::Result<PathBuf> {
    refuse_remote(path)?;
    let mut walked = PathBuf::new();
    for component in path.components() {
        walked.push(component);
        let Ok(metadata) = std::fs::symlink_metadata(&walked) else { continue };
        if !metadata.file_type().is_symlink() && !is_reparse_point(&metadata) {
            continue;
        }
        if let Ok(target) = std::fs::read_link(&walked) {
            refuse_remote(&target)?;
        }
    }
    Ok(path.to_path_buf())
}

/// The programs `name` may be on this OS: `claude` and, on Windows, `claude.exe`, `claude.cmd`….
pub fn executable_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    names.extend(executable_extensions().into_iter().map(|extension| format!("{name}{extension}")));
    names
}

/// The first of `names` in `folders` that can be run.
pub fn find_executable(name: &str, folders: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let names = executable_names(name);
    folders
        .into_iter()
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|path| is_executable(path))
}

/// A command that runs `script` with `sh`: Git Bash on Windows, so a script is the same on every
/// server.
pub fn shell_script(script: &str) -> std::io::Result<tokio::process::Command> {
    shell(script)
}

/// How often a move or a delete Windows refuses is tried: Defender and the indexer hold files open
/// for a moment after they are written.
const TRIES: u32 = if cfg!(windows) { 10 } else { 1 };

/// Renames `from` to `to`, again for a while when another program holds a file in it.
pub async fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tried = 1;
    loop {
        match std::fs::rename(from, to) {
            Err(_) if tried < TRIES => tried += 1,
            done => return done,
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// Removes the folder and everything in it, read-only files too (git's packs are, on Windows),
/// again for a while when another program holds a file in it.
pub async fn remove_tree(path: &Path) -> std::io::Result<()> {
    let mut tried = 1;
    loop {
        let path = path.to_path_buf();
        let removed = tokio::task::spawn_blocking(move || {
            if cfg!(windows) {
                make_writable(&path);
            }
            std::fs::remove_dir_all(&path)
        })
        .await
        .map_err(std::io::Error::other)?;
        match removed {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) if tried < TRIES => tried += 1,
            done => return done,
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

fn make_writable(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else { continue };
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            make_writable(&entry.path());
        } else if metadata.permissions().readonly() {
            let mut permissions = metadata.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(entry.path(), permissions);
        }
    }
}
