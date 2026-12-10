//! The text files the replies on screen name, read before their chips are tapped, so that a file
//! opens at once while its server is asked for it again.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A larger file isn't read ahead.
pub const MAX_BYTES: u64 = 512 * 1024;
/// At most this many files on screen are read ahead, the newest replies' first.
pub const MAX_FILES: usize = 12;
/// A file read longer ago than this is read again when its reply changes or comes on screen
/// again, as a turn may have changed it.
const FRESH: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub server_id: String,
    pub project_id: String,
    pub thread_id: Option<String>,
    pub path: String,
}

/// A text file as the `file` command answers with it, and its highlighting.
#[derive(Clone, PartialEq, Debug)]
pub struct Read {
    pub size: u64,
    pub lines: Vec<String>,
    pub truncated: bool,
    pub spans: Vec<Vec<u32>>,
}

struct File {
    read: Option<Read>,
    asked: Instant,
    reading: bool,
}

#[derive(Default)]
pub struct ReadAhead {
    files: HashMap<Key, File>,
}

impl ReadAhead {
    pub fn get(&self, key: &Key) -> Option<&Read> {
        self.files.get(key)?.read.as_ref()
    }

    /// Keeps only the files of open threads, and of `thread_id` only those its screen names, and
    /// takes the ones to read now: those not read lately nor being read.
    pub fn want(&mut self, thread_id: &str, keys: Vec<Key>, is_open: impl Fn(&str) -> bool, now: Instant) -> Vec<Key> {
        self.files.retain(|key, _| match key.thread_id.as_deref() {
            Some(thread) if thread == thread_id => keys.contains(key),
            thread => thread.is_some_and(&is_open),
        });
        let mut asked = Vec::new();
        for key in keys {
            if let Some(file) = self.files.get(&key)
                && (file.reading || now.duration_since(file.asked) < FRESH)
            {
                continue;
            }
            let read = self.files.remove(&key).and_then(|file| file.read);
            self.files.insert(key.clone(), File { read, asked: now, reading: true });
            asked.push(key);
        }
        asked
    }

    /// Keeps what the read asked for at `asked` found, unless the file left the screen or was
    /// asked for again since.
    pub fn keep(&mut self, key: &Key, read: Option<Read>, asked: Instant) {
        let Some(file) = self.files.get_mut(key).filter(|file| file.asked == asked) else { return };
        file.reading = false;
        if read.is_some() {
            file.read = read;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(thread: &str, path: &str) -> Key {
        Key { server_id: "s".into(), project_id: "p".into(), thread_id: Some(thread.into()), path: path.into() }
    }

    fn read(line: &str) -> Read {
        Read { size: line.len() as u64, lines: vec![line.into()], truncated: false, spans: vec![vec![]] }
    }

    #[test]
    fn a_file_on_screen_is_read_once_until_it_is_no_longer_fresh() {
        let mut ahead = ReadAhead::default();
        let start = Instant::now();
        let open = |_: &str| true;
        assert_eq!(
            ahead.want("t", vec![key("t", "a"), key("t", "b")], open, start),
            vec![key("t", "a"), key("t", "b")]
        );
        assert_eq!(ahead.want("t", vec![key("t", "a")], open, start + Duration::from_secs(1)), Vec::<Key>::new());
        ahead.keep(&key("t", "a"), Some(read("one")), start);
        assert_eq!(ahead.get(&key("t", "a")), Some(&read("one")));
        assert_eq!(ahead.want("t", vec![key("t", "a")], open, start + Duration::from_secs(2)), Vec::<Key>::new());
        assert_eq!(ahead.want("t", vec![key("t", "a")], open, start + FRESH), vec![key("t", "a")]);
    }

    #[test]
    fn a_file_off_screen_or_of_a_closed_thread_is_let_go() {
        let mut ahead = ReadAhead::default();
        let start = Instant::now();
        ahead.want("t", vec![key("t", "a"), key("t", "b")], |_| true, start);
        ahead.want("u", vec![key("u", "c")], |_| true, start);
        ahead.keep(&key("t", "a"), Some(read("a")), start);
        ahead.keep(&key("t", "b"), Some(read("b")), start);
        ahead.keep(&key("u", "c"), Some(read("c")), start);
        ahead.want("t", vec![key("t", "b")], |thread| thread == "t", start);
        assert_eq!(ahead.get(&key("t", "a")), None);
        assert_eq!(ahead.get(&key("t", "b")), Some(&read("b")));
        assert_eq!(ahead.get(&key("u", "c")), None);
    }

    #[test]
    fn an_answer_to_an_earlier_read_is_dropped() {
        let mut ahead = ReadAhead::default();
        let start = Instant::now();
        let later = start + FRESH;
        ahead.want("t", vec![key("t", "a")], |_| true, start);
        ahead.keep(&key("t", "a"), None, start);
        ahead.want("t", vec![key("t", "a")], |_| true, later);
        ahead.keep(&key("t", "a"), Some(read("old")), start);
        assert_eq!(ahead.get(&key("t", "a")), None);
        ahead.keep(&key("t", "a"), Some(read("new")), later);
        assert_eq!(ahead.get(&key("t", "a")), Some(&read("new")));
    }
}
