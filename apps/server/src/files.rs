//! The server's folders, for choosing where a chat works, the files in the folders threads work
//! in, and files the client sends as attachments.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::media::MAX_SIZE;
use motile_protocol::wire::{FileEntry, FileKind, Message};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::agents::environment::Environment;
use crate::git;

use crate::media::POSTER;

const MAX_UPLOAD: u64 = 500 * 1024 * 1024;
/// How many entries a folder that isn't a repository is walked through at most.
const MAX_WALKED: usize = 50_000;
/// Folders a walk skips, which git would mostly ignore.
const SKIPPED: [&str; 4] = ["node_modules", "target", "build", "dist"];
const LISTING: Duration = Duration::from_secs(1);
/// A text is sent up to here; nobody reads more of it in a client.
const MAX_TEXT: u64 = 1024 * 1024;
const MAX_IMAGE: u64 = 20 * 1024 * 1024;
/// How much of a file is looked at to tell text from other data.
const SNIFFED: usize = 8000;

/// Where `path` is inside `root`. One that leads out of it, also through a link, is refused,
/// and so is git's own folder.
pub(crate) fn inside(root: &str, path: &str) -> anyhow::Result<PathBuf> {
    plain(path)?;
    let root = crate::platform::canonicalize(Path::new(root)).with_context(|| format!("{root} can't be opened."))?;
    crate::platform::local_path(&root.join(path)).with_context(|| format!("{path} can't be opened."))?;
    let found = crate::platform::canonicalize(root.join(path)).with_context(|| format!("{path} can't be opened."))?;
    if !found.starts_with(&root) {
        bail!("{path} leads out of the folder.");
    }
    Ok(found)
}

/// Refuses a path that could lead out of the folder it is taken in, or into git's own folder.
pub(crate) fn plain(path: &str) -> anyhow::Result<()> {
    let plain = Path::new(path).components().all(|part| matches!(part, Component::Normal(name) if plain_name(name)));
    if !plain {
        bail!("{path} isn't a path inside the folder.");
    }
    Ok(())
}

/// A name that is no way into git's folder: on Windows neither `.GIT`, `.git.` nor `GIT~1`, and no
/// name with a stream (`a:b`) or of a device.
fn plain_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    if !cfg!(windows) {
        return name != ".git";
    }
    let trimmed = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    let stem = trimmed.split('.').next().unwrap_or_default();
    let device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4 && ["com", "lpt"].contains(&&stem[..3]) && stem.as_bytes()[3].is_ascii_digit());
    trimmed != ".git" && trimmed != "git~1" && !name.contains(':') && !device
}

/// Which files outside a thread's folder the clients may read: any of the machine's, but what the
/// server keeps for itself outside the folders its threads work in.
#[derive(Clone)]
pub struct Readable {
    home: PathBuf,
    data: PathBuf,
    /// The folders inside `data` the threads work in.
    worked_in: Vec<PathBuf>,
}

impl Readable {
    pub fn new(home: &str, data: &Path, worked_in: &[&Path]) -> Self {
        let real = |path: &Path| crate::platform::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Self {
            home: PathBuf::from(home),
            data: real(data),
            worked_in: worked_in.iter().map(|path| real(path)).collect(),
        }
    }

    /// `path`, absolute or from `~/`, as an absolute path.
    pub fn absolute(&self, path: &str) -> Option<PathBuf> {
        if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\").filter(|_| cfg!(windows))) {
            return Some(self.home.join(rest));
        }
        if crate::platform::is_remote(Path::new(path)) {
            return None;
        }
        Path::new(path).is_absolute().then(|| PathBuf::from(path))
    }

    /// The file at `path`, absolute or from `~/`, when the clients may read it.
    pub fn file(&self, path: &str) -> anyhow::Result<PathBuf> {
        let absolute = self.absolute(path).with_context(|| format!("{path} isn't an absolute path."))?;
        crate::platform::local_path(&absolute).with_context(|| format!("{path} can't be opened."))?;
        let found = crate::platform::canonicalize(absolute).with_context(|| format!("{path} can't be opened."))?;
        let kept = found.starts_with(&self.data) && !self.worked_in.iter().any(|folder| found.starts_with(folder));
        if kept {
            bail!("{path} is the server's own.");
        }
        if !found.is_file() {
            bail!("{path} isn't a file.");
        }
        Ok(found)
    }
}

/// The files in the project's folder, by their paths inside it: what git tracks or doesn't
/// ignore, or in a folder that isn't a repository, what isn't hidden.
pub async fn listed(project: &str, environment: &Environment) -> Vec<String> {
    let arguments = ["ls-files", "-z", "--cached", "--others", "--exclude-standard"];
    let listed = git::run(git::command("git", project, environment, &arguments), None, LISTING).await;
    if let Ok(listed) = listed {
        return listed.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect();
    }
    let project = PathBuf::from(project);
    tokio::task::spawn_blocking(move || walk(&project)).await.unwrap_or_default()
}

/// The files under `root`, by their paths inside it, but for hidden ones and those in `SKIPPED`.
fn walk(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    let mut walked = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(root.join(&folder)) else { continue };
        for entry in entries.flatten() {
            walked += 1;
            if walked > MAX_WALKED {
                return files;
            }
            let Ok(name) = entry.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = folder.join(&name);
            if kind.is_dir() && !SKIPPED.contains(&name.as_str()) {
                folders.push(path);
            } else if kind.is_file() {
                files.push(path.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    files
}

/// What is in the folder at `path` inside `root`: folders first, each kind by name.
pub async fn list_files(root: &str, path: &str, environment: &Environment) -> anyhow::Result<Message> {
    let folder = inside(root, path)?;
    let listed = std::fs::read_dir(&folder).with_context(|| format!("{path} can't be opened."))?;
    let mut entries = Vec::new();
    for entry in listed.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        entries.push(FileEntry { folder: entry.path().is_dir(), name, ignored: false });
    }
    entries.sort_by_key(|entry| (!entry.folder, entry.name.to_lowercase()));
    let from_root = |entry: &FileEntry| match path.trim_matches('/') {
        "" => entry.name.clone(),
        folder => format!("{folder}/{}", entry.name),
    };
    let ignored = git::ignored(root, environment, &entries.iter().map(from_root).collect::<Vec<_>>()).await;
    for entry in &mut entries {
        entry.ignored = ignored.contains(&from_root(entry));
    }
    Ok(Message::Files { entries })
}

pub type FileBytes = Box<dyn AsyncRead + Unpin + Send>;

/// The file at `path` inside `root`: its bytes, what kind it is, its size and how many of its
/// bytes to send.
pub async fn open_file(root: &str, path: &str) -> anyhow::Result<(FileBytes, FileKind, u64, u64)> {
    let found = inside(root, path)?;
    if !found.is_file() {
        bail!("{path} isn't a file.");
    }
    open_found(&found, path).await
}

/// The file found at `path`, as `open_file` answers.
pub async fn open_found(found: &Path, path: &str) -> anyhow::Result<(FileBytes, FileKind, u64, u64)> {
    let mut file = tokio::fs::File::open(&found).await.with_context(|| format!("{path} can't be opened."))?;
    let size = file.metadata().await?.len();
    if let Some(kind) = FileKind::shown(path) {
        let (kind, sent) = shown(kind, size);
        return Ok((Box::new(file), kind, size, sent));
    }
    let mut start = vec![0; SNIFFED.min(size as usize)];
    file.read_exact(&mut start).await?;
    file.rewind().await?;
    if start.contains(&0) {
        return Ok((Box::new(file), FileKind::Binary, size, 0));
    }
    Ok((Box::new(file), FileKind::Text, size, size.min(MAX_TEXT)))
}

/// The image or the video called `path` that git keeps as `blob`, as `open_file` answers.
pub async fn open_blob(
    folder: &str,
    environment: &Environment,
    path: &str,
    blob: &str,
) -> anyhow::Result<(FileBytes, FileKind, u64, u64)> {
    let Some(kind) = FileKind::shown(path) else {
        return Ok((Box::new(tokio::io::empty()), FileKind::Binary, 0, 0));
    };
    let (size, bytes) = git::read_blob(folder, environment, blob).await?;
    let (kind, sent) = shown(kind, size);
    Ok((Box::new(bytes), kind, size, sent))
}

/// The kind an image or a video of `size` bytes is shown as, and how many of its bytes are sent:
/// one too large to show isn't.
fn shown(kind: FileKind, size: u64) -> (FileKind, u64) {
    let limit = if kind == FileKind::Video { MAX_SIZE } else { MAX_IMAGE };
    if size > limit {
        return (FileKind::Binary, 0);
    }
    (kind, size)
}

/// What the folder browser lists the drives of a Windows server as, above each drive's root.
pub const DRIVES: &str = "/";

pub fn list_dir(path: Option<&str>, home: &str, icons: bool, hidden: bool) -> anyhow::Result<Message> {
    let path = PathBuf::from(path.filter(|path| !path.is_empty()).unwrap_or(home));
    if cfg!(windows) && path == Path::new(DRIVES) {
        return Ok(Message::Dir {
            path: DRIVES.to_string(),
            parent: None,
            folders: crate::platform::drives(),
            files: Vec::new(),
        });
    }
    if !path.is_absolute() || crate::platform::is_remote(&path) {
        bail!("{} isn't an absolute path.", path.display());
    }
    let entries = std::fs::read_dir(&path).with_context(|| format!("{} can't be opened.", path.display()))?;
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else { continue };
        if (name.starts_with('.') || crate::platform::is_hidden(&metadata)) && !hidden {
            continue;
        }
        // A link is followed only when it stays on this machine: opening a share signs in to it.
        if crate::platform::local_path(&entry.path()).is_err() {
            continue;
        }
        if entry.path().is_dir() {
            folders.push(name);
        } else if icons && crate::icons::is_icon(&entry.path()) {
            files.push(name);
        }
    }
    folders.sort_by_key(|name| name.to_lowercase());
    files.sort_by_key(|name| name.to_lowercase());
    Ok(Message::Dir {
        path: path.to_string_lossy().into_owned(),
        parent: match path.parent() {
            None if cfg!(windows) => Some(DRIVES.to_string()),
            parent => parent.map(|parent| parent.to_string_lossy().into_owned()),
        },
        folders,
        files,
    })
}

/// Saves the next `size` bytes of the stream and returns where the file is. A poster is saved in
/// the folder of the video it stands for.
pub async fn receive_upload<R: AsyncRead + Unpin>(
    reader: &mut R,
    attachments: &Path,
    name: &str,
    size: u64,
    poster_of: Option<&str>,
) -> anyhow::Result<String> {
    if size > MAX_UPLOAD {
        bail!("Attachments can be at most 500 MB.");
    }
    let name =
        Path::new(name).file_name().and_then(|name| name.to_str()).context("The attachment needs a file name.")?;
    let name = &upload_name(name);
    let (folder, path) = match poster_of {
        Some(video) => {
            let folder = upload_folder(attachments, video).context("That video isn't on your server.")?;
            (folder.clone(), folder.join(POSTER))
        }
        None => {
            let folder = attachments.join(uuid::Uuid::new_v4().simple().to_string());
            (folder.clone(), folder.join(name))
        }
    };
    tokio::fs::create_dir_all(&folder).await?;

    let mut file = tokio::fs::File::create(&path).await?;
    let copied = tokio::io::copy(&mut reader.take(size), &mut file).await?;
    file.flush().await?;
    if copied != size {
        let cut_off = if poster_of.is_some() {
            tokio::fs::remove_file(&path).await
        } else {
            tokio::fs::remove_dir_all(&folder).await
        };
        let _ = cut_off;
        bail!("The upload was cut off.");
    }
    Ok(path.to_string_lossy().into_owned())
}

/// A name Windows takes for a file: a Mac's screenshot at `10:30:00` is kept as `10.30.00`, and
/// what Windows refuses in a name is left out. Elsewhere the name stays.
fn upload_name(name: &str) -> String {
    if !cfg!(windows) {
        return name.to_string();
    }
    let replaced: String = name
        .chars()
        .filter(|character| !character.is_control())
        .map(|character| match character {
            ':' => '.',
            '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();
    let trimmed = replaced.trim_end_matches(['.', ' ']);
    match trimmed.is_empty() || !plain_name(std::ffi::OsStr::new(trimmed)) {
        true => format!("_{trimmed}"),
        false => trimmed.to_string(),
    }
}

/// The folder an uploaded file was given, if `path` is one of this server's uploads.
fn upload_folder(attachments: &Path, path: &str) -> Option<PathBuf> {
    let folder = Path::new(path).parent()?;
    let named_by_server = folder.file_name()?.to_str()?.chars().all(|character| character.is_ascii_hexdigit());
    (named_by_server && folder.parent()? == attachments && folder.is_dir()).then(|| folder.to_path_buf())
}

/// Removes an uploaded file. Files that were attached from elsewhere on the server stay.
pub fn remove_upload(attachments: &Path, path: &str) {
    let Some(folder) = upload_folder(attachments, path) else { return };
    let _ = std::fs::remove_dir_all(folder);
}

/// Removes the uploads that are older than `age` and that no message in `kept` has.
pub fn sweep_uploads(attachments: &Path, kept: &[String], age: Duration) {
    let Ok(folders) = std::fs::read_dir(attachments) else { return };
    let kept: HashSet<&Path> = kept.iter().filter_map(|path| Path::new(path).parent()).collect();
    for folder in folders.flatten() {
        let old = folder
            .metadata()
            .and_then(|details| details.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|elapsed| elapsed > age));
        if old && !kept.contains(folder.path().as_path()) {
            let _ = std::fs::remove_dir_all(folder.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_stays_inside_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.path().join("secret"), "token").unwrap();
        let linked = link(&dir.path().join("secret"), &root.join("link"));
        let root = root.to_string_lossy().into_owned();

        assert!(inside(&root, "src/main.rs").unwrap().ends_with(Path::new("project").join("src").join("main.rs")));
        assert!(inside(&root, "").unwrap().ends_with("project"));
        let outside = if cfg!(windows) { r"C:\Windows\win.ini" } else { "/etc/hosts" };
        for refused in ["../secret", "src/../../secret", outside, ".git", ".git/config", "missing"] {
            assert!(inside(&root, refused).is_err(), "{refused}");
        }
        assert!(!linked || inside(&root, "link").is_err());
        if cfg!(windows) {
            for refused in [".GIT/config", ".git./config", "GIT~1/config", "src/main.rs:stream", "con", r"\\host\share"]
            {
                assert!(inside(&root, refused).is_err(), "{refused}");
            }
        }
    }

    /// Links `link` to the file `target`; false where the machine can't (Windows outside Developer
    /// Mode).
    fn link(target: &Path, link: &Path) -> bool {
        crate::platform::link_file(target, link).unwrap()
    }

    #[test]
    fn files_outside_the_folders_threads_work_in_are_read_but_the_servers_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let worktrees = data.join("worktrees");
        let home = dir.path().join("home");
        for (path, text) in [
            (data.join("device.key"), "key"),
            (worktrees.join("a/notes.md"), "notes"),
            (home.join("clone/src/keys.ts"), "keys"),
        ] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let linked = link(&data.join("device.key"), &home.join("key"));
        let readable = Readable::new(&home.to_string_lossy(), &data, &[&worktrees]);
        let at = |path: &Path| path.to_string_lossy().into_owned();

        assert!(readable.file(&at(&home.join("clone/src/keys.ts"))).is_ok());
        assert!(readable.file("~/clone/src/keys.ts").is_ok());
        assert!(readable.file(&at(&worktrees.join("a/notes.md"))).is_ok());
        for refused in [at(&data.join("device.key")), at(&home.join("clone")), "clone/src/keys.ts".into()] {
            assert!(readable.file(&refused).is_err(), "{refused}");
        }
        assert!(!linked || readable.file(&at(&home.join("key"))).is_err());
        assert!(readable.file(r"\\host\share\x.png").is_err(), "a path on another machine is never opened");
    }

    async fn upload(attachments: &Path, name: &str, poster_of: Option<&str>) -> anyhow::Result<String> {
        receive_upload(&mut &b"bytes"[..], attachments, name, 5, poster_of).await
    }

    #[tokio::test]
    async fn a_poster_goes_next_to_its_video_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let attachments = dir.path().join("attachments");
        let video = upload(&attachments, "demo.mov", None).await.unwrap();

        let poster = upload(&attachments, "poster.jpg", Some(&video)).await.unwrap();
        assert_eq!(Path::new(&poster), Path::new(&video).with_file_name(POSTER));

        let outside = dir.path().join("elsewhere/demo.mov");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        assert!(upload(&attachments, "poster.jpg", outside.to_str()).await.is_err());
        assert!(!outside.with_file_name(POSTER).exists());
    }

    #[tokio::test]
    async fn only_uploads_are_removed_and_only_old_unsent_ones_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let attachments = dir.path().join("attachments");
        let sent = upload(&attachments, "sent.png", None).await.unwrap();
        let unsent = upload(&attachments, "unsent.png", None).await.unwrap();
        let own = dir.path().join("project/own.png");
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, b"bytes").unwrap();

        sweep_uploads(&attachments, &[], Duration::from_secs(3600));
        assert!(Path::new(&unsent).exists(), "a new upload may still be sent");

        sweep_uploads(&attachments, std::slice::from_ref(&sent), Duration::ZERO);
        assert!(Path::new(&sent).exists() && !Path::new(&unsent).exists());

        remove_upload(&attachments, own.to_str().unwrap());
        remove_upload(&attachments, &sent);
        assert!(own.exists() && !Path::new(&sent).exists());
    }
}
