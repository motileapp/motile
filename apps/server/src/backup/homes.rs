//! The bots' home folders in the bucket: each file once, named by what it holds, under
//! `<key>/bot-files/<id>`, and the list of a bot's files at `<key>/bots/<bot id>.json`, written
//! once every file it names is there, so that a restore always finds a whole home.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, bail, ensure};
use futures_lite::StreamExt;
use motile_protocol::media::{Namer, is_id};
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use serde::{Deserialize, Serialize};

/// A file bigger than this stays out of the backup.
const FILE_MOST: u64 = 25 << 20;
/// A home's files past this stay out, the smaller ones first in.
const HOME_MOST: u64 = 512 << 20;
/// What tools rebuild, which stays out wherever it is.
const LEFT_OUT: &[&str] =
    &[".git", "node_modules", "target", ".venv", "venv", "__pycache__", ".cache", ".DS_Store", ".next", "dist"];

/// The files of a bot's home, by their paths in it with `/` between folders.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Manifest {
    pub files: Vec<HomeFile>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct HomeFile {
    pub path: String,
    pub id: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
}

/// What the bucket has of this server's homes, once listed, and the ids of the files a pass
/// already read, so that one reads only what changed.
#[derive(Default)]
pub struct Kept {
    listed: Option<Listed>,
    named: Named,
}

/// The ids of the files read before, with what would show their contents changed since.
type Named = HashMap<PathBuf, (Stamp, String)>;

/// A file's size and times and, on unix, which file it is and its status change time, which writing
/// or replacing it always moves, unlike a modification time that can be set back.
type Stamp = (u64, SystemTime, (u64, u64), i64, i64);

fn stamp(meta: &std::fs::Metadata) -> Stamp {
    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.len(), modified, (meta.dev(), meta.ino()), meta.ctime(), meta.ctime_nsec())
    }
    #[cfg(not(unix))]
    (meta.len(), modified, (0, 0), 0, 0)
}

struct Listed {
    files: HashSet<String>,
    manifests: HashMap<String, Manifest>,
}

fn file_key(me: &str, id: &str) -> Key {
    Key::from(format!("{me}/bot-files/{id}"))
}

fn manifest_key(me: &str, bot_id: &str) -> Key {
    Key::from(format!("{me}/bots/{bot_id}.json"))
}

fn left_out(name: &str) -> bool {
    LEFT_OUT.contains(&name) || name.ends_with(".part") || (name.starts_with('.') && name.ends_with(".tmp"))
}

/// The files of `home` the backup keeps, with their ids, the smallest kept first past the cap. A
/// folder or a file in it that can't be read keeps what `before` had of it.
pub fn scan(home: &Path, before: Option<&Manifest>, named: &mut Named) -> anyhow::Result<Manifest> {
    let root = std::fs::symlink_metadata(home)?;
    if !root.is_dir() {
        bail!("{} isn't a folder.", home.display());
    }
    let relative = |path: &Path| {
        let relative = path.strip_prefix(home).ok()?.to_str()?;
        #[cfg(windows)]
        return Some(relative.replace('\\', "/"));
        #[cfg(not(windows))]
        Some(relative.to_string())
    };
    let mut found = Vec::new();
    let mut unread = Vec::new();
    let mut folders = vec![(home.to_path_buf(), Some(root))];
    while let Some((folder, listed)) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(_) if !still(&folder, listed.as_ref()) => Err(std::io::Error::other("it was made a link")),
            entries => entries,
        };
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) if folder == home => return Err(error.into()),
            Err(error) => {
                tracing::warn!(folder = %folder.display(), "couldn't read a folder of a bot's home: {error}");
                unread.extend(relative(&folder));
                continue;
            }
        };
        let (had_found, had_folders) = (found.len(), folders.len());
        let mut broken = None;
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    broken = Some(error.to_string());
                    break;
                }
            };
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Ok(meta) = entry.metadata() else {
                unread.extend(relative(&entry.path()));
                continue;
            };
            if left_out(&name) || meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                folders.push((entry.path(), Some(meta)));
            } else if meta.is_file() && meta.len() <= FILE_MOST {
                found.push((entry.path(), meta));
            }
        }
        let broken = broken.or_else(|| (!still(&folder, listed.as_ref())).then(|| "it was made a link".into()));
        if let Some(error) = broken {
            if folder == home {
                bail!("Couldn't read {}: {error}", home.display());
            }
            tracing::warn!(folder = %folder.display(), "couldn't read a folder of a bot's home: {error}");
            found.truncate(had_found);
            folders.truncate(had_folders);
            unread.extend(relative(&folder));
        }
    }
    found.sort_by_key(|(_, meta)| meta.len());
    let before: &[HomeFile] = before.map_or(&[], |before| &before.files);
    let unread = |path: &str| {
        unread.iter().any(|it| path == it || path.strip_prefix(it.as_str()).is_some_and(|rest| rest.starts_with('/')))
    };
    let mut files: Vec<HomeFile> = before.iter().filter(|file| unread(&file.path)).cloned().collect();
    let mut total: u64 = files.iter().map(|file| file.size).sum();
    for (path, meta) in found {
        if total + meta.len() > HOME_MOST {
            tracing::warn!(home = %home.display(), "a bot's home is too big to back up whole");
            break;
        }
        let Some(relative) = relative(&path) else { continue };
        let stamped = stamp(&meta);
        let (id, size) = match named.get(&path) {
            Some((was, id)) if *was == stamped => (id.clone(), meta.len()),
            _ => match read_listed(&path, &meta) {
                Ok(bytes) if bytes.len() as u64 <= FILE_MOST && total + bytes.len() as u64 <= HOME_MOST => {
                    let (id, size) = (id_of(&bytes), bytes.len() as u64);
                    // A write since the listing moves its status change time, so this id is read again next pass.
                    named.insert(path.clone(), (stamped, id.clone()));
                    (id, size)
                }
                Ok(_) => continue,
                Err(_) => {
                    let kept = before.iter().find(|file| file.path == relative && total + file.size <= HOME_MOST);
                    total += kept.map_or(0, |file| file.size);
                    files.extend(kept.cloned());
                    continue;
                }
            },
        };
        total += size;
        files.push(HomeFile { path: relative, id, size, executable: executable(&meta) });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Manifest { files })
}

/// Whether `folder` is still the folder listed as `listed`, not a link put in its place.
fn still(folder: &Path, listed: Option<&std::fs::Metadata>) -> bool {
    let Some(listed) = listed else { return true };
    let Ok(now) = std::fs::symlink_metadata(folder) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        now.is_dir() && (now.dev(), now.ino()) == (listed.dev(), listed.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = listed;
        now.is_dir()
    }
}

/// The bytes of the file listed as `listed`, unless it or a folder above it was made a link to
/// another since.
fn read_listed(path: &Path, listed: &std::fs::Metadata) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        if (opened.dev(), opened.ino()) != (listed.dev(), listed.ino()) {
            return Err(std::io::Error::other("the file changed since it was listed"));
        }
    }
    #[cfg(not(unix))]
    let _ = listed;
    let mut bytes = Vec::new();
    file.take(FILE_MOST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_MOST {
        return Err(std::io::Error::other("the file grew past what a home keeps of one"));
    }
    Ok(bytes)
}

fn id_of(bytes: &[u8]) -> String {
    let mut namer = Namer::default();
    namer.update(bytes);
    namer.id("")
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

async fn list(bucket: &dyn ObjectStore, me: &str, goes_on: impl Fn() -> bool) -> anyhow::Result<Listed> {
    let files: Vec<_> = bucket.list(Some(&Key::from(format!("{me}/bot-files")))).try_collect().await?;
    let files = files.into_iter().filter_map(|meta| meta.location.filename().map(String::from)).collect();
    ensure!(goes_on(), super::SET_ANEW);
    let listed: Vec<_> = bucket.list(Some(&Key::from(format!("{me}/bots")))).try_collect().await?;
    let mut manifests = HashMap::new();
    for meta in listed {
        ensure!(goes_on(), super::SET_ANEW);
        let Some(bot_id) = meta.location.filename().and_then(|name| name.strip_suffix(".json")) else { continue };
        let bytes = bucket.get(&meta.location).await?.bytes().await?;
        manifests.insert(bot_id.to_string(), serde_json::from_slice(&bytes).unwrap_or_default());
    }
    Ok(Listed { files, manifests })
}

/// Puts each bot's home in the bucket as it is now, and deletes what no bot's home has any more.
/// After a failure the bucket is listed again, as a put that seemed to fail may have gone in. Leaves
/// the rest out once it no longer `goes_on`.
pub async fn upload(
    bucket: Arc<dyn ObjectStore>,
    me: &str,
    homes: Vec<(String, PathBuf)>,
    kept: &mut Kept,
    goes_on: impl Fn() -> bool,
) -> anyhow::Result<()> {
    let uploaded = upload_listed(bucket, me, homes, kept, goes_on).await;
    if uploaded.is_err() {
        kept.listed = None;
    }
    uploaded
}

async fn upload_listed(
    bucket: Arc<dyn ObjectStore>,
    me: &str,
    homes: Vec<(String, PathBuf)>,
    kept: &mut Kept,
    goes_on: impl Fn() -> bool,
) -> anyhow::Result<()> {
    if kept.listed.is_none() {
        kept.listed = Some(list(bucket.as_ref(), me, &goes_on).await?);
    }
    let Some(listed) = kept.listed.as_mut() else { return Ok(()) };
    let live: HashSet<String> = homes.iter().map(|(bot_id, _)| bot_id.clone()).collect();
    let mut scanned = HashSet::new();
    let mut failed = None;
    for (bot_id, home) in homes {
        if !goes_on() {
            return Ok(());
        }
        let named = std::mem::take(&mut kept.named);
        let before = listed.manifests.get(&bot_id).cloned();
        let read = tokio::task::spawn_blocking(move || {
            let mut named = named;
            let manifest = scan(&home, before.as_ref(), &mut named);
            (named, manifest.map(|manifest| (home, manifest)))
        })
        .await?;
        kept.named = read.0;
        let put = async {
            let (home, mut manifest) = read.1?;
            scanned.extend(manifest.files.iter().map(|file| file.id.clone()));
            if listed.manifests.get(&bot_id) == Some(&manifest) {
                return anyhow::Ok(());
            }
            let (files, named) = (&mut listed.files, &mut kept.named);
            let put = put_files(bucket.as_ref(), me, &home, &mut manifest, files, named, &goes_on).await;
            scanned.extend(manifest.files.iter().map(|file| file.id.clone()));
            if !goes_on() {
                return Ok(());
            }
            if !put? {
                // Its last manifest still restores it; a bot with none has nothing in the bucket yet.
                if !listed.manifests.contains_key(&bot_id) {
                    bail!("Its home changed while it was backed up. It goes up on the next pass.");
                }
                return Ok(());
            }
            bucket.put(&manifest_key(me, &bot_id), PutPayload::from(serde_json::to_vec(&manifest)?)).await?;
            listed.manifests.insert(bot_id.clone(), manifest);
            Ok(())
        };
        if let Err(error) = put.await {
            tracing::warn!(bot_id, "couldn't back up a bot's home: {error:#}");
            failed.get_or_insert(error);
        }
    }
    let gone: Vec<String> = listed.manifests.keys().filter(|bot_id| !live.contains(*bot_id)).cloned().collect();
    for bot_id in gone {
        if !goes_on() {
            return Ok(());
        }
        bucket.delete(&manifest_key(me, &bot_id)).await?;
        listed.manifests.remove(&bot_id);
    }
    let named: HashSet<&String> =
        listed.manifests.values().flat_map(|manifest| &manifest.files).map(|file| &file.id).collect();
    let unnamed: Vec<String> =
        listed.files.iter().filter(|id| !named.contains(id) && !scanned.contains(*id)).cloned().collect();
    for id in unnamed {
        if !goes_on() {
            return Ok(());
        }
        bucket.delete(&file_key(me, &id)).await?;
        listed.files.remove(&id);
    }
    failed.map_or(Ok(()), Err)
}

/// Puts the files the bucket lacks, as they are now: a file that changed since it was scanned goes
/// up as it reads now and one that went leaves the manifest. False when what changed would take
/// the home past its cap, for the next pass to scan it again, or it no longer `goes_on`.
async fn put_files(
    bucket: &dyn ObjectStore,
    me: &str,
    home: &Path,
    manifest: &mut Manifest,
    files: &mut HashSet<String>,
    named: &mut Named,
    goes_on: impl Fn() -> bool,
) -> anyhow::Result<bool> {
    let mut total = manifest.files.iter().map(|file| file.size).sum::<u64>();
    let mut gone = Vec::new();
    for file in &mut manifest.files {
        if !is_relative(&file.path) {
            total -= file.size;
            gone.push(file.path.clone());
            continue;
        }
        if files.contains(&file.id) {
            continue;
        }
        if !goes_on() {
            return Ok(false);
        }
        let path = home.join(&file.path);
        let read = async {
            use tokio::io::AsyncReadExt;
            let mut options = tokio::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let opened = options.open(&path).await?;
            let meta = opened.metadata().await?;
            if !meta.is_file() {
                return Ok(None);
            }
            let mut bytes = Vec::new();
            opened.take(FILE_MOST + 1).read_to_end(&mut bytes).await?;
            std::io::Result::Ok(Some((bytes, meta)))
        };
        let (bytes, meta) = match read.await {
            Ok(Some((bytes, meta))) if bytes.len() as u64 <= FILE_MOST => (bytes, meta),
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == ErrorKind::NotFound || is_link(&error) => {
                named.remove(&path);
                total -= file.size;
                gone.push(file.path.clone());
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let id = id_of(&bytes);
        if id != file.id {
            // Only the file the scan listed, written since, not one reached through a link put in a folder's place.
            // Without inodes, as on Windows, there is no telling, and it goes up on the next pass.
            let listed = named.remove(&path).is_some_and(|(was, _)| cfg!(unix) && was.2 == stamp(&meta).2);
            total = total - file.size + bytes.len() as u64;
            if total > HOME_MOST || !listed || !inside(home, &file.path) {
                return Ok(false);
            }
            (file.id, file.size, file.executable) = (id, bytes.len() as u64, executable(&meta));
            if files.contains(&file.id) {
                continue;
            }
        }
        bucket.put(&file_key(me, &file.id), PutPayload::from(bytes)).await?;
        files.insert(file.id.clone());
    }
    manifest.files.retain(|file| !gone.contains(&file.path));
    Ok(true)
}

/// Whether `path` names a file inside a home, by normal names only.
fn is_relative(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

/// Whether opening a file failed because it is a link.
fn is_link(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    return error.raw_os_error() == Some(libc::ELOOP);
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// Whether `home` and every folder between it and its file at `relative` are still folders, not
/// links.
fn inside(home: &Path, relative: &str) -> bool {
    let mut folder = home.to_path_buf();
    let folders: Vec<&str> = relative.split('/').collect();
    let home_is_folder = std::fs::symlink_metadata(home).is_ok_and(|meta| meta.is_dir());
    home_is_folder
        && folders[..folders.len().saturating_sub(1)].iter().all(|name| {
            folder.push(name);
            std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir())
        })
}

/// Whether the bucket has `origin`'s home of the bot.
pub async fn has_home(bucket: &dyn ObjectStore, origin: &str, bot_id: &str) -> anyhow::Result<bool> {
    match bucket.head(&manifest_key(origin, bot_id)).await {
        Ok(_) => Ok(true),
        Err(object_store::Error::NotFound { .. }) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Writes `origin`'s home of the bot into `into`, every file checked against its name, and no more
/// than a home the backup keeps.
pub async fn download(bucket: &dyn ObjectStore, origin: &str, bot_id: &str, into: &Path) -> anyhow::Result<()> {
    let bytes =
        bucket.get(&manifest_key(origin, bot_id)).await.context("The bucket has no backup of its home folder.")?;
    let manifest: Manifest = serde_json::from_slice(&bytes.bytes().await?)?;
    if manifest.files.iter().map(|file| file.size).fold(0, u64::saturating_add) > HOME_MOST {
        bail!("The backup of its home folder is bigger than a home the backup keeps.");
    }
    tokio::fs::create_dir_all(into).await?;
    set_private(into)?;
    for file in &manifest.files {
        if !is_id(&file.id) || !is_relative(&file.path) || file.size > FILE_MOST {
            bail!("The backup of its home folder names a file it can't have: {}.", file.path);
        }
        let found = bucket.get(&file_key(origin, &file.id)).await?;
        if found.meta.size != file.size {
            bail!("The bucket's copy of {} isn't the size its backup says.", file.path);
        }
        let bytes = found.bytes().await?;
        if id_of(&bytes) != file.id {
            bail!("The bucket's copy of {} isn't what its name says.", file.path);
        }
        let path = into.join(&file.path);
        let made = match path.parent() {
            Some(folder) => tokio::fs::create_dir_all(folder).await,
            None => Ok(()),
        };
        let placed = match made {
            Err(error) if matches!(error.kind(), ErrorKind::AlreadyExists | ErrorKind::NotADirectory) => false,
            Err(error) => return Err(error.into()),
            Ok(()) => true,
        };
        if !placed || tokio::fs::try_exists(&path).await? {
            tracing::warn!(
                path = file.path,
                "left out a file of a bot's home that another differs from only by case here"
            );
            continue;
        }
        tokio::fs::write(&path, &bytes).await?;
        set_mode(&path, file.executable)?;
    }
    Ok(())
}

/// Only the server's user reads a restored home, as the backup doesn't keep who else could: its
/// folder is closed to others before any file is written in it.
#[cfg(unix)]
fn set_private(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn set_private(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, executable: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 }))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: bool) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use object_store::memory::InMemory;

    use super::*;

    async fn objects(bucket: &InMemory, prefix: &str) -> Vec<String> {
        let listed: Vec<_> = bucket.list(Some(&Key::from(prefix))).try_collect().await.unwrap();
        listed.into_iter().map(|meta| meta.location.to_string()).collect()
    }

    #[cfg(unix)]
    fn lock(folder: &Path, locked: bool) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(if locked { 0o000 } else { 0o755 })).unwrap();
    }

    #[cfg(not(unix))]
    fn lock(_: &Path, _: bool) {}

    /// Each object with the tag the bucket gave it when it was last put.
    async fn tags(bucket: &InMemory) -> Vec<(String, Option<String>)> {
        let listed: Vec<_> = bucket.list(None).try_collect().await.unwrap();
        listed.into_iter().map(|meta| (meta.location.to_string(), meta.e_tag)).collect()
    }

    #[tokio::test]
    async fn a_home_goes_up_once_comes_back_whole_and_goes_when_its_bot_does() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("scout");
        std::fs::create_dir_all(home.join("memory")).unwrap();
        std::fs::create_dir_all(home.join("node_modules/x")).unwrap();
        std::fs::write(home.join("AGENTS.md"), "Be brief.").unwrap();
        std::fs::write(home.join("memory/deploys.md"), "- Fridays").unwrap();
        std::fs::write(home.join("node_modules/x/index.js"), "rebuilt").unwrap();
        std::fs::write(home.join(".MEMORY.md.tmp"), "half").unwrap();
        // Only unix can lock a folder from its owner.
        if cfg!(unix) {
            std::fs::create_dir_all(home.join("locked")).unwrap();
            std::fs::write(home.join("locked/secret"), "root's").unwrap();
            lock(&home.join("locked"), true);
        }
        let bucket = Arc::new(InMemory::new());
        let mut kept = Kept::default();
        let homes = vec![("scout".to_string(), home.clone())];

        upload(bucket.clone(), "me", homes.clone(), &mut kept, || true).await.unwrap();
        assert_eq!(objects(&bucket, "me/bot-files").await.len(), 2);
        let first = tags(&bucket).await;
        upload(bucket.clone(), "me", homes.clone(), &mut kept, || true).await.unwrap();
        let mut fresh = Kept::default();
        upload(bucket.clone(), "me", homes, &mut fresh, || true).await.unwrap();
        assert_eq!(tags(&bucket).await, first, "nothing changed, so nothing went up again");

        let restored = folder.path().join("restored");
        download(bucket.as_ref(), "me", "scout", &restored).await.unwrap();
        assert_eq!(std::fs::read_to_string(restored.join("memory/deploys.md")).unwrap(), "- Fridays");
        assert!(!restored.join("node_modules").exists());
        assert!(!restored.join("locked").exists(), "a folder it can't read stays out, and the rest goes up");
        if cfg!(unix) {
            lock(&home.join("locked"), false);
            std::fs::remove_dir_all(home.join("locked")).unwrap();
        }

        lock(&home.join("memory"), true);
        upload(bucket.clone(), "me", vec![("scout".to_string(), home.clone())], &mut kept, || true).await.unwrap();
        lock(&home.join("memory"), false);
        let again = folder.path().join("again");
        download(bucket.as_ref(), "me", "scout", &again).await.unwrap();
        assert!(again.join("memory/deploys.md").exists(), "a folder it once read keeps its files while it can't");

        std::fs::remove_file(home.join("memory/deploys.md")).unwrap();
        upload(bucket.clone(), "me", vec![("scout".to_string(), home)], &mut kept, || true).await.unwrap();
        assert_eq!(objects(&bucket, "me/bot-files").await.len(), 1, "a file no home has is deleted");
        upload(bucket.clone(), "me", Vec::new(), &mut kept, || true).await.unwrap();
        assert!(objects(&bucket, "me").await.is_empty());
        assert!(!has_home(bucket.as_ref(), "me", "scout").await.unwrap());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_that_changes_after_the_scan_goes_up_as_it_reads_and_one_that_went_or_became_a_link_leaves() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("journal.md"), "- Monday").unwrap();
        std::fs::write(folder.path().join("draft.md"), "half").unwrap();
        std::fs::write(folder.path().join("notes.md"), "mine").unwrap();
        let secret = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(secret.path(), "not the bot's").unwrap();
        let mut named = HashMap::new();
        let mut manifest = scan(folder.path(), None, &mut named).unwrap();
        std::fs::write(folder.path().join("journal.md"), "- Monday\n- Tuesday").unwrap();
        std::fs::remove_file(folder.path().join("draft.md")).unwrap();
        std::fs::remove_file(folder.path().join("notes.md")).unwrap();
        std::os::unix::fs::symlink(secret.path(), folder.path().join("notes.md")).unwrap();
        let bucket = InMemory::new();

        let mut files = HashSet::new();
        let put = put_files(&bucket, "me", folder.path(), &mut manifest, &mut files, &mut named, || true);
        assert!(put.await.unwrap());

        let id = id_of(b"- Monday\n- Tuesday");
        let paths: Vec<(&str, &str)> =
            manifest.files.iter().map(|file| (file.path.as_str(), file.id.as_str())).collect();
        assert_eq!(paths, [("journal.md", id.as_str())]);
        assert!(bucket.head(&file_key("me", &id)).await.is_ok());
        assert!(bucket.head(&file_key("me", &id_of(b"not the bot's"))).await.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_name_with_backslashes_stays_one_name_inside_its_home() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("..\\..\\outside.md"), "x").unwrap();

        let manifest = scan(folder.path(), None, &mut HashMap::new()).unwrap();

        let paths: Vec<&str> = manifest.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["..\\..\\outside.md"]);
        assert!(is_relative(paths[0]));
    }

    #[tokio::test]
    async fn a_home_that_names_a_file_outside_it_is_refused() {
        let bucket = InMemory::new();
        let manifest = Manifest {
            files: vec![HomeFile { path: "../escape".to_string(), id: id_of(b"x"), size: 1, executable: false }],
        };
        bucket
            .put(&manifest_key("me", "scout"), PutPayload::from(serde_json::to_vec(&manifest).unwrap()))
            .await
            .unwrap();
        bucket.put(&file_key("me", &id_of(b"x")), PutPayload::from_static(b"x")).await.unwrap();
        let folder = tempfile::tempdir().unwrap();

        assert!(download(&bucket, "me", "scout", &folder.path().join("home")).await.is_err());
        assert!(!folder.path().join("escape").exists());
    }
}
