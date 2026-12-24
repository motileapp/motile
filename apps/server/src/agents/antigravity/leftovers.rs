//! Deleting the empty conversations that listing Antigravity's models left in an account's folder,
//! one each time, before Motile deleted them itself.

use std::path::Path;
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags};

use crate::agents::environment::Environment;

/// One younger than this may still be in use.
const OLD_AFTER: Duration = Duration::from_secs(60 * 60);
/// How many one command deletes, which Windows takes only so long.
const AT_ONCE: usize = 200;

/// Deletes them, and says how many there were.
pub async fn clear(environment: &Environment) -> anyhow::Result<usize> {
    let conversations = super::folder(environment).join("antigravity-cli").join("conversations");
    let found = tokio::task::spawn_blocking(move || find(&conversations, &std::env::temp_dir())).await?;
    for ids in found.chunks(AT_ONCE) {
        super::delete(environment, &ids.iter().map(String::as_str).collect::<Vec<_>>()).await?;
    }
    Ok(found.len())
}

/// The ids of the old conversations in which nothing was said, opened in `opened_in` itself.
fn find(conversations: &Path, opened_in: &Path) -> Vec<String> {
    let Some(opened_in) = folder_field(opened_in) else { return Vec::new() };
    let Ok(files) = std::fs::read_dir(conversations) else { return Vec::new() };
    let files =
        files.flatten().map(|file| file.path()).filter(|file| file.extension().is_some_and(|kind| kind == "db"));
    let left = files.filter(|file| is_old(file) && is_settled(file) && is_empty(file, &opened_in).unwrap_or(false));
    left.filter_map(|file| Some(file.file_stem()?.to_str()?.to_string())).collect()
}

fn is_old(file: &Path) -> bool {
    let changed = std::fs::metadata(file).and_then(|metadata| metadata.modified());
    changed.is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age > OLD_AFTER))
}

/// Whether all that was said is in the file itself, and none of it in the log beside it.
fn is_settled(file: &Path) -> bool {
    std::fs::metadata(file.with_extension("db-wal")).map_or(true, |log| log.len() == 0)
}

fn is_empty(file: &Path, opened_in: &[u8]) -> rusqlite::Result<bool> {
    // As it can't change, SQLite leaves no files of its own beside it.
    let path = file.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let root = if path.starts_with('/') { "" } else { "/" };
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let kept = Connection::open_with_flags(format!("file:{root}{path}?immutable=1"), flags)?;
    let said: bool = kept.query_row("SELECT EXISTS (SELECT 1 FROM steps)", [], |row| row.get(0))?;
    if said {
        return Ok(false);
    }
    let about: Vec<u8> = kept.query_row("SELECT data FROM trajectory_metadata_blob", [], |row| row.get(0))?;
    Ok(about.windows(opened_in.len()).any(|bytes| bytes == opened_in))
}

/// How a conversation keeps the folder it was opened in: a protobuf string, whose length tells it
/// from the folders inside it.
fn folder_field(folder: &Path) -> Option<Vec<u8>> {
    let path = folder.to_str()?.replace('\\', "/");
    let path = path.trim_end_matches('/');
    let uri = if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") };
    let length = u8::try_from(uri.len()).ok().filter(|length| *length < 128)?;
    Some([&[0x0a, length], uri.as_bytes()].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_empty_conversations_opened_in_the_folder_itself_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let keep = |id: &str, opened_in: &str, steps: u32, age: Duration| {
            let file = folder.path().join(format!("{id}.db"));
            let kept = Connection::open(&file).unwrap();
            let tables =
                "CREATE TABLE steps (idx integer); CREATE TABLE trajectory_metadata_blob (id text, data blob);";
            kept.execute_batch(tables).unwrap();
            for step in 0..steps {
                kept.execute("INSERT INTO steps VALUES (?1)", [step]).unwrap();
            }
            let about = [b"\x0a\x3b", &folder_field(Path::new(opened_in)).unwrap()[..], b"\x1a\x00"].concat();
            kept.execute("INSERT INTO trajectory_metadata_blob VALUES ('main', ?1)", [about]).unwrap();
            drop(kept);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - age).unwrap();
        };
        let day = Duration::from_secs(24 * 60 * 60);
        keep("left", "/tmp", 0, day);
        keep("said-something", "/tmp", 1, day);
        keep("opened-just-now", "/tmp", 0, Duration::ZERO);
        keep("in-a-project", "/tmp/project", 0, day);
        keep("still-written", "/tmp", 0, day);
        std::fs::write(folder.path().join("still-written.db-wal"), "a step").unwrap();
        std::fs::write(folder.path().join("not-a-database.db"), "nothing").unwrap();
        assert_eq!(find(folder.path(), Path::new("/tmp/")), ["left"]);
    }
}
