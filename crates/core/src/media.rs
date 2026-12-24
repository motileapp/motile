//! The images, videos and files this device has fetched from its servers. The servers keep them
//! all; this copy only makes them show at once, and without a connection. When it grows past its
//! limit, what was looked at longest ago goes first.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Two gigabytes, counted the way the Mac counts a file's size.
pub const LIMIT: u64 = 2_000_000_000;
const UNFINISHED: &str = "part";

/// The share of the limit that may come before the files are gone through again to trim them.
const UNTRIMMED: u64 = 50;

pub struct MediaCache {
    folder: PathBuf,
    /// How many bytes came since the files were last trimmed. A new one is due.
    untrimmed: AtomicU64,
}

impl MediaCache {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, untrimmed: AtomicU64::new(u64::MAX / 2) }
    }

    /// The file if this device has it, marked as looked at now.
    pub fn get(&self, id: &str) -> Option<PathBuf> {
        let file = self.file(id)?;
        let opened = std::fs::File::options().write(true).open(&file).ok()?;
        let _ = opened.set_modified(SystemTime::now());
        Some(file)
    }

    /// Where the file is kept. `None` for a name that isn't a plain file's.
    pub fn file(&self, id: &str) -> Option<PathBuf> {
        let plain =
            !id.starts_with('.') && id.chars().all(|character| character.is_ascii_alphanumeric() || character == '.');
        (plain && !id.is_empty()).then(|| self.folder.join(id))
    }

    /// Where a download is written until all of it has arrived.
    pub fn unfinished(&self, id: &str) -> Option<PathBuf> {
        std::fs::create_dir_all(&self.folder).ok()?;
        Some(self.file(id)?.with_added_extension(UNFINISHED))
    }

    /// Keeps a copy of a file this device sent to a server, under the name the server gives it.
    pub fn keep(&self, id: &str, file: &Path) {
        let Some(unfinished) = self.unfinished(id) else { return };
        if self.file(id).is_some_and(|kept| kept.exists()) {
            return;
        }
        if std::fs::copy(file, &unfinished).is_err() || finish(&unfinished).is_err() {
            let _ = std::fs::remove_file(&unfinished);
        }
    }

    pub fn size(&self) -> u64 {
        self.files().iter().map(|(_, size, _)| size).sum()
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }

    pub fn remove(&self, ids: &[String]) {
        for file in ids.iter().filter_map(|id| self.file(id)) {
            let _ = std::fs::remove_file(file);
        }
    }

    /// Removes the files `shown` doesn't name that were last looked at before `before`.
    pub fn keep_only(&self, shown: &HashSet<String>, before: SystemTime) {
        for (file, _, seen) in self.files() {
            let named = file.file_name().and_then(|name| name.to_str()).is_some_and(|name| shown.contains(name));
            if !named && seen < before {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    /// The file has come: trims them all once enough have, as going through thousands takes a while.
    pub fn came(&self, file: &Path, limit: u64) {
        let size = file.metadata().map_or(0, |details| details.len());
        if self.untrimmed.fetch_add(size, Ordering::Relaxed) + size < limit / UNTRIMMED {
            return;
        }
        self.untrimmed.store(0, Ordering::Relaxed);
        self.trim(limit);
    }

    /// Removes the files looked at longest ago until the rest fit in `limit`.
    pub fn trim(&self, limit: u64) {
        let mut files = self.files();
        files.sort_by_key(|(_, _, seen)| *seen);
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        for (file, size, _) in files {
            if total <= limit {
                return;
            }
            if std::fs::remove_file(&file).is_ok() {
                total -= size;
            }
        }
    }

    fn files(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let Ok(entries) = std::fs::read_dir(&self.folder) else { return Vec::new() };
        let files = entries.flatten().filter_map(|entry| {
            let details = entry.metadata().ok().filter(|details| details.is_file())?;
            let path = entry.path();
            let finished = path.extension().is_none_or(|extension| extension != UNFINISHED);
            finished.then(|| (path, details.len(), details.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
        });
        files.collect()
    }
}

/// Puts a finished download in its place.
pub fn finish(unfinished: &Path) -> std::io::Result<PathBuf> {
    let file = unfinished.with_extension("");
    std::fs::rename(unfinished, &file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn put(cache: &MediaCache, id: &str, bytes: usize, seen_ago: u64) {
        let unfinished = cache.unfinished(id).unwrap();
        std::fs::write(&unfinished, vec![0u8; bytes]).unwrap();
        let file = finish(&unfinished).unwrap();
        let seen = SystemTime::now() - Duration::from_secs(seen_ago);
        std::fs::File::options().write(true).open(file).unwrap().set_modified(seen).unwrap();
    }

    #[test]
    fn what_was_looked_at_longest_ago_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(dir.path().join("media"));
        put(&cache, "old.png", 400, 300);
        put(&cache, "older.mp4", 400, 600);
        put(&cache, "new.png", 400, 10);
        assert_eq!(cache.size(), 1200);

        // Looking at the oldest makes it the newest.
        assert!(cache.get("older.mp4").is_some());
        cache.trim(900);

        assert_eq!(cache.size(), 800);
        assert!(cache.get("old.png").is_none());
        assert!(cache.get("older.mp4").is_some() && cache.get("new.png").is_some());
    }

    #[test]
    fn the_files_are_trimmed_again_only_once_enough_have_come() {
        let folder = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(folder.path().to_path_buf());
        let come = |id: &str, bytes: usize, seen_ago: u64| {
            put(&cache, id, bytes, seen_ago);
            cache.came(&folder.path().join(id), 1000);
        };
        come("first.png", 1000, 30);
        come("small.png", 10, 20);
        assert!(cache.get("first.png").is_some());
        put(&cache, "first.png", 1000, 30);

        come("next.png", 15, 10);

        assert!(cache.get("first.png").is_none());
        assert!(cache.get("small.png").is_some());
    }

    #[test]
    fn only_what_is_shown_or_was_looked_at_since_stays_and_what_is_removed_goes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(dir.path().join("media"));
        put(&cache, "shown.png", 1, 600);
        put(&cache, "unshown.png", 1, 600);
        put(&cache, "seen.png", 1, 10);

        cache.keep_only(&HashSet::from(["shown.png".to_string()]), SystemTime::now() - Duration::from_secs(60));

        assert!(cache.get("unshown.png").is_none());
        assert!(cache.get("shown.png").is_some() && cache.get("seen.png").is_some());
        cache.remove(&["seen.png".to_string(), "../cache.sqlite".to_string()]);
        assert!(cache.get("seen.png").is_none() && cache.get("shown.png").is_some());
    }

    #[test]
    fn a_download_counts_once_it_has_finished_and_clearing_removes_everything() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(dir.path().join("media"));
        let unfinished = cache.unfinished("shot.png").unwrap();
        std::fs::write(&unfinished, [0u8; 100]).unwrap();
        assert_eq!(cache.size(), 0);
        assert!(cache.get("shot.png").is_none());

        assert_eq!(finish(&unfinished).unwrap(), cache.file("shot.png").unwrap());
        assert_eq!(cache.size(), 100);

        let sent = dir.path().join("sent.png");
        std::fs::write(&sent, [0u8; 40]).unwrap();
        cache.keep("sent.png", &sent);
        assert_eq!(cache.size(), 140);

        cache.clear();
        assert_eq!(cache.size(), 0);
        assert!(cache.file("../cache.sqlite").is_none());
    }
}
