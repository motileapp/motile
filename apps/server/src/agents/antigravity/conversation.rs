//! What Antigravity itself keeps of a conversation. It sometimes finishes its reply and never answers
//! the prompt, and only this tells that from a turn that still works.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

const USER_INPUT: i64 = 14;
const MODEL_STEP: i64 = 15;
const BUSY_FOR: Duration = Duration::from_millis(100);
/// Where a model step keeps what the model said, and there the tools it called.
const SAID: u64 = 20;
const TOOL_CALLS: u64 = 7;

/// The steps of a conversation since a process went on with it.
#[derive(Clone, Debug)]
pub struct Conversation {
    file: PathBuf,
    before: i64,
}

impl Conversation {
    /// `None` when it can't be read, which tells nothing of its turns then.
    pub fn from_here(folder: &Path, session_id: &str) -> Option<Self> {
        let file = folder.join("antigravity-cli").join("conversations").join(format!("{session_id}.db"));
        if !file.exists() {
            return Some(Self { file, before: -1 });
        }
        let last = "SELECT COALESCE(MAX(idx), -1) FROM steps";
        let before = open(&file, !has_log(&file)).and_then(|kept| kept.query_row(last, [], |row| row.get(0))).ok()?;
        Some(Self { file, before })
    }

    /// How many prompts it has read since, once every step is over and the last is a reply that calls no tool.
    pub fn finished(&self) -> Option<usize> {
        let kept = open(&self.file, !has_log(&self.file)).ok()?;
        let over = "SELECT COUNT(*) FROM steps WHERE idx > ?1 AND status NOT IN (3, 6, 7)";
        if kept.query_row(over, [self.before], |row| row.get::<_, i64>(0)).ok()? > 0 {
            return None;
        }
        let last = "SELECT step_type, step_format, step_payload FROM steps WHERE idx > ?1 ORDER BY idx DESC LIMIT 1";
        let (kind, format, payload): (i64, i64, Vec<u8>) =
            kept.query_row(last, [self.before], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).ok()?;
        if (kind, format) != (MODEL_STEP, 0) || field(field(&payload, SAID)?, TOOL_CALLS).is_some() {
            return None;
        }
        let read = "SELECT COUNT(*) FROM steps WHERE idx > ?1 AND step_type = ?2";
        kept.query_row(read, [self.before, USER_INPUT], |row| row.get::<_, i64>(0)).ok()?.try_into().ok()
    }
}

fn has_log(file: &Path) -> bool {
    file.with_extension("db-wal").exists()
}

/// Opens a conversation to read. One that can't change, as `immutable`, gets no files of SQLite's beside it.
pub fn open(file: &Path, immutable: bool) -> rusqlite::Result<Connection> {
    let path = file.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let root = if path.starts_with('/') { "" } else { "/" };
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let only = if immutable { "immutable=1" } else { "mode=ro" };
    let kept = Connection::open_with_flags(format!("file:{root}{path}?{only}"), flags)?;
    kept.busy_timeout(BUSY_FOR)?;
    Ok(kept)
}

/// The first field `number` of a protobuf message that is itself a message or a string.
fn field(mut message: &[u8], number: u64) -> Option<&[u8]> {
    while !message.is_empty() {
        let tag = varint(&mut message)?;
        let length = match tag & 7 {
            0 => {
                varint(&mut message)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(varint(&mut message)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (value, rest) = message.split_at_checked(length)?;
        if tag == number << 3 | 2 {
            return Some(value);
        }
        message = rest;
    }
    None
}

fn varint(message: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = message.split_first()?;
        *message = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOL: i64 = 132;
    const REPLY: &[u8] = b"\x08\x0f\x20\x03\xa2\x01\x06\x0a\x04Done";
    const CALLS_A_TOOL: &[u8] = b"\x08\x0f\x20\x03\xa2\x01\x08\x0a\x02Hm\x3a\x02\x0a\x00";

    #[test]
    fn a_conversation_is_finished_once_its_last_step_is_a_reply_and_nothing_works() {
        let folder = tempfile::tempdir().unwrap();
        let conversations = folder.path().join("antigravity-cli/conversations");
        std::fs::create_dir_all(&conversations).unwrap();
        let new = Conversation::from_here(folder.path(), "s1").unwrap();
        assert_eq!(new.finished(), None, "nothing is kept yet");

        let kept = Connection::open(conversations.join("s1.db")).unwrap();
        let table = "CREATE TABLE steps (idx integer, step_type integer, status integer, step_payload blob, \
                     step_format integer DEFAULT 0)";
        kept.execute(table, []).unwrap();
        let step = |idx: i64, kind: i64, status: i64, payload: &[u8]| {
            let add = "INSERT INTO steps (idx, step_type, status, step_payload) VALUES (?1, ?2, ?3, ?4)";
            kept.execute(add, rusqlite::params![idx, kind, status, payload]).unwrap();
        };
        step(0, USER_INPUT, 3, b"");
        assert_eq!(new.finished(), None, "it hasn't replied");
        step(1, MODEL_STEP, 3, CALLS_A_TOOL);
        assert_eq!(new.finished(), None, "a tool is about to run");
        step(2, TOOL, 2, b"");
        step(3, MODEL_STEP, 3, REPLY);
        assert_eq!(new.finished(), None, "a command runs in the background");
        kept.execute("UPDATE steps SET status = 3 WHERE idx = 2", []).unwrap();
        assert_eq!(new.finished(), Some(1));

        let resumed = Conversation::from_here(folder.path(), "s1").unwrap();
        assert_eq!(resumed.finished(), None, "what was said before isn't this turn's");
        step(4, USER_INPUT, 3, b"");
        step(5, USER_INPUT, 3, b"");
        step(6, MODEL_STEP, 8, REPLY);
        assert_eq!(resumed.finished(), None, "it still writes");
        kept.execute("UPDATE steps SET status = 3 WHERE idx = 6", []).unwrap();
        assert_eq!((resumed.finished(), new.finished()), (Some(2), Some(3)));
    }
}
