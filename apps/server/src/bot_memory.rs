//! A bot's memory: `MEMORY.md` and `memory/<topic>.md` in its home folder. Every version of them
//! the server sees is kept in `bot_memory_versions`, outside the home, where the bot's own tools
//! can't rewrite it: as each of the bot's turns starts and ends, and as the user writes or restores
//! one. A session is told what changed since it last saw its memory, and the server writes the
//! journal of the agents the bot started in `memory/journal/`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, bail};
use motile_protocol::now;
use motile_protocol::wire::{CopiedMemoryVersion, MemoryFileKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::reply_line::reply_line;
use crate::store::Store;

pub const MEMORY: &str = "MEMORY.md";
pub const TOPICS: &str = "memory";
const JOURNAL: &str = "journal";
/// How many versions a bot keeps, beside the latest of each of its files.
pub(crate) const KEPT: i64 = 300;
/// The longest file kept, in characters: as long as a client may write.
pub const MAX_CHARS: usize = 200_000;
/// How long a note of what changed may be before the session is told to read its memory again.
const NOTE_CHARS: usize = 4000;
const TITLE_CHARS: usize = 120;
const SUMMARY_CHARS: usize = 300;
const PREVIEW_LINES: usize = 5;
const PREVIEW_CHARS: usize = 200;
/// The most of a month of the journal read for its latest entries.
const JOURNAL_BYTES: u64 = 16 << 20;

const READ_AGAIN: &str = "Your memory may have changed since this session last read it: read MEMORY.md and the \
     files of memory/ that it names again before you rely on them.";

/// Each bot's lock, which its memory's scans, writes, restores and journal take one at a time. A
/// bot's is made once and kept as long as the server runs.
static LOCKS: Mutex<BTreeMap<String, &'static Mutex<()>>> = Mutex::new(BTreeMap::new());

fn one_at_a_time(bot_id: &str) -> MutexGuard<'static, ()> {
    let lock: &'static Mutex<()> = {
        let mut locks = LOCKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        locks.entry(bot_id.to_string()).or_insert_with(|| Box::leak(Box::default()))
    };
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Who changed a version of the memory.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    /// The bot, in a turn of `thread_id`, its own chat or a group chat: of the routine `routine`
    /// when the turn was one's run, or `saving` its memory before a new session.
    Bot {
        thread_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        routine: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        saving: bool,
    },
    /// The user, from a client.
    User,
    /// Changed outside a turn the server saw end, and found as another began.
    Outside,
    /// The memory as it was when the server began to keep its versions.
    Start,
}

/// A version of one of the memory's files.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub id: i64,
    pub path: String,
    /// `None` where the file was deleted.
    pub text: Option<String>,
    /// The lines it has and hasn't against the version of the same file before it.
    pub added: u32,
    pub removed: u32,
    pub by: Author,
    pub saved_at: f64,
    pub restored_from: Option<i64>,
}

/// Whether `path` is one of the memory's files: `MEMORY.md`, or `memory/<topic>.md`.
pub fn tracked(path: &str) -> bool {
    path == MEMORY || path.strip_prefix("memory/").is_some_and(is_topic)
}

/// A topic file's name: `<topic>.md`, in `memory/` itself.
fn is_topic(name: &str) -> bool {
    name.len() > 3 && name.ends_with(".md") && !name.starts_with('.') && !name.contains(['/', '\\'])
}

fn is_journal(path: &str) -> bool {
    path.strip_prefix("memory/journal/").is_some_and(is_month)
}

/// A month of the journal's name: `YYYY-MM.md`.
fn is_month(name: &str) -> bool {
    let Some((year, month)) = name.strip_suffix(".md").and_then(|stem| stem.split_once('-')) else { return false };
    let digits = |part: &str, count: usize| part.len() == count && part.bytes().all(|byte| byte.is_ascii_digit());
    digits(year, 4) && digits(month, 2) && (1..=12).contains(&month.parse::<u8>().unwrap_or(0))
}

/// One of the memory's files on disk, as the clients list it.
pub struct Listed {
    pub path: String,
    pub kind: MemoryFileKind,
    pub bytes: u64,
    pub lines: u32,
    pub preview: String,
    pub changed_at: f64,
}

/// `MEMORY.md`, there even before it is written, the topics by name, and the journal's months, the
/// latest first.
pub fn list(home: &Path) -> Vec<Listed> {
    let index = listed(home, MEMORY, MemoryFileKind::Index).unwrap_or(Listed {
        path: MEMORY.to_string(),
        kind: MemoryFileKind::Index,
        bytes: 0,
        lines: 0,
        preview: String::new(),
        changed_at: 0.0,
    });
    let topics = names(&home.join(TOPICS), is_topic)
        .into_iter()
        .filter_map(|name| listed(home, &format!("{TOPICS}/{name}"), MemoryFileKind::Topic));
    let months = names(&home.join(TOPICS).join(JOURNAL), is_month)
        .into_iter()
        .rev()
        .filter_map(|name| listed(home, &format!("{TOPICS}/{JOURNAL}/{name}"), MemoryFileKind::Journal));
    std::iter::once(index).chain(topics).chain(months).collect()
}

/// The names `keep` takes in a folder that is no link, sorted.
fn names(folder: &Path, keep: fn(&str) -> bool) -> Vec<String> {
    if !std::fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<String> =
        entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| keep(name)).collect();
    names.sort();
    names
}

fn listed(home: &Path, path: &str, kind: MemoryFileKind) -> Option<Listed> {
    let full = home.join(path);
    let found = std::fs::symlink_metadata(&full).ok().filter(|found| found.is_file())?;
    let changed_at = found
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0.0, |since| since.as_secs_f64());
    let text = match kind {
        MemoryFileKind::Journal => read_within(&full, JOURNAL_BYTES).ok().flatten(),
        _ => read_bounded(&full).ok().flatten(),
    };
    let text = text.unwrap_or_default();
    let (lines, preview) = match kind {
        MemoryFileKind::Journal => {
            let entries: Vec<&str> = text.lines().filter_map(|line| line.strip_prefix("- ")).collect();
            (entries.len(), entries.last().map(|entry| one_line(entry, PREVIEW_CHARS)).unwrap_or_default())
        }
        _ => (lines(&text).count(), preview(&text)),
    };
    Some(Listed { path: path.to_string(), kind, bytes: found.len(), lines: lines as u32, preview, changed_at })
}

/// The first lines of text the file says, past its front matter and headings, without their list
/// marks.
fn preview(text: &str) -> String {
    let mut rest = text.lines().map(str::trim).peekable();
    if rest.peek() == Some(&"---") {
        rest.next();
        rest.by_ref().find(|line| *line == "---");
    }
    rest.filter(|line| !line.is_empty() && !line.starts_with('#') && *line != "---")
        .map(|line| line.trim_start_matches(['-', '*', '+', '>']).trim_start())
        .filter(|line| !line.is_empty())
        .take(PREVIEW_LINES)
        .map(|line| one_line(&plain(line), PREVIEW_CHARS))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A line without its inline marks: code, bold, and links as their text.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|close| Some((close, rest[open + close..].find(')')?)));
        let Some((close, end)) = link else {
            text += &rest[..=open];
            rest = &rest[open + 1..];
            continue;
        };
        text += &rest[..open];
        text += &rest[open + 1..open + close];
        rest = &rest[open + close + end + 1..];
    }
    text += rest;
    text.replace("**", "").replace("__", "").replace('`', "")
}

/// The text of one of the memory's files, or of a month of its journal with only its latest
/// `entries` when given, and how many earlier entries it leaves out.
pub fn read_entries(home: &Path, path: &str, entries: Option<u32>) -> anyhow::Result<(String, u32)> {
    let Some(entries) = entries.filter(|_| is_journal(path)) else { return Ok((read(home, path)?, 0)) };
    refuse_link(&home.join(TOPICS))?;
    refuse_link(&home.join(TOPICS).join(JOURNAL))?;
    let full = home.join(path);
    match std::fs::symlink_metadata(&full) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((String::new(), 0)),
        Ok(found) if found.is_file() => {}
        _ => bail!("{path} isn't a file the server reads."),
    }
    let text =
        read_within(&full, JOURNAL_BYTES)?.with_context(|| format!("{path} is too long to show, or isn't text."))?;
    Ok(latest_entries(&text, entries as usize))
}

/// The month's header and its latest `count` entries, and how many before them it leaves out. An
/// entry is a line that starts with `- `, with the lines under it.
fn latest_entries(text: &str, count: usize) -> (String, u32) {
    let starts: Vec<usize> = text
        .split_inclusive('\n')
        .scan(0, |at, line| {
            let start = *at;
            *at += line.len();
            Some((start, line))
        })
        .filter(|(_, line)| line.starts_with("- "))
        .map(|(start, _)| start)
        .collect();
    if starts.len() <= count {
        return (text.to_string(), 0);
    }
    let earlier = starts.len() - count;
    let kept = match count {
        0 => "",
        _ => &text[starts[earlier]..],
    };
    (format!("{}{kept}", &text[..starts[0]]), earlier as u32)
}

/// When one of the memory's files or the journal's months last changed on disk.
pub fn changed_at(home: &Path) -> f64 {
    let modified = |path: &Path| {
        std::fs::symlink_metadata(path)
            .and_then(|found| found.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0.0, |since| since.as_secs_f64())
    };
    let topics = home.join(TOPICS);
    let journal = topics.join(JOURNAL);
    let files = names(&topics, is_topic)
        .into_iter()
        .map(|name| topics.join(name))
        .chain(names(&journal, is_month).into_iter().map(|name| journal.join(name)));
    [home.join(MEMORY), topics.clone(), journal.clone()]
        .into_iter()
        .chain(files)
        .map(|path| modified(&path))
        .fold(0.0, f64::max)
}

/// The text of one of the memory's files or a month of its journal; empty when it isn't there.
pub fn read(home: &Path, path: &str) -> anyhow::Result<String> {
    if !tracked(path) && !is_journal(path) {
        bail!("{path} isn't one of the memory's files.");
    }
    if path != MEMORY {
        refuse_link(&home.join(TOPICS))?;
    }
    if is_journal(path) {
        refuse_link(&home.join(TOPICS).join(JOURNAL))?;
    }
    let full = home.join(path);
    match std::fs::symlink_metadata(&full) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Ok(found) if found.is_file() => {}
        _ => bail!("{path} isn't a file the server reads."),
    }
    read_bounded(&full)?.with_context(|| format!("{path} is too long to show, or isn't text."))
}

/// What the memory's files hold on disk.
#[derive(Default)]
struct Scan {
    files: BTreeMap<String, String>,
    /// Files that are there but couldn't be read or are too long to keep: never taken as deleted.
    unread: BTreeSet<String>,
    /// Every topic file was looked at, so those missing are gone.
    topics_read: bool,
}

fn scan(home: &Path) -> Scan {
    let mut scan = Scan::default();
    read_into(&mut scan, home, MEMORY);
    let folder = home.join(TOPICS);
    match std::fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => scan.topics_read = true,
        Ok(found) if found.is_dir() => {
            let Ok(entries) = std::fs::read_dir(&folder) else { return scan };
            scan.topics_read = true;
            for entry in entries {
                let Ok(entry) = entry else {
                    scan.topics_read = false;
                    continue;
                };
                let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
                if is_topic(&name) {
                    read_into(&mut scan, home, &format!("{TOPICS}/{name}"));
                }
            }
        }
        _ => {}
    }
    scan
}

fn read_into(scan: &mut Scan, home: &Path, path: &str) {
    let full = home.join(path);
    match std::fs::symlink_metadata(&full) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Ok(found) if found.is_file() => {}
        _ => {
            scan.unread.insert(path.to_string());
            return;
        }
    }
    match read_bounded(&full) {
        Ok(Some(text)) => {
            scan.files.insert(path.to_string(), text);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => {
            scan.unread.insert(path.to_string());
        }
    }
}

/// The file's text, read no further than the longest file kept can be: `None` when it is longer,
/// or isn't text.
fn read_bounded(path: &Path) -> std::io::Result<Option<String>> {
    Ok(read_within(path, 4 * MAX_CHARS as u64)?.filter(|text| text.chars().count() <= MAX_CHARS))
}

/// The file's text, when it is text of at most `most` bytes.
fn read_within(path: &Path, most: u64) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Ok(None);
    }
    Ok(String::from_utf8(bytes).ok())
}

/// The lines of a file that count: without what ends them, and not empty.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim_end).filter(|line| !line.is_empty())
}

/// The lines `new` has that `old` hasn't, and those `old` has that `new` hasn't, each in its order.
/// The memory is a line per fact, so lines that moved are no change.
fn line_changes<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for line in lines(old) {
        *left.entry(line).or_default() += 1;
    }
    let mut added = Vec::new();
    for line in lines(new) {
        match left.get_mut(line) {
            Some(count) if *count > 0 => *count -= 1,
            _ => added.push(line),
        }
    }
    let mut removed = Vec::new();
    for line in lines(old) {
        if let Some(count) = left.get_mut(line).filter(|count| **count > 0) {
            *count -= 1;
            removed.push(line);
        }
    }
    (added, removed)
}

/// Keeps each of the memory's files that differs from its latest version as a new version by
/// `by`, or by `Start` when the bot has none yet. The ids of the versions kept.
fn record(store: &Store, bot_id: &str, home: &Path, by: &Author) -> anyhow::Result<Vec<i64>> {
    record_of(store, bot_id, home, by, None)
}

/// `record`, of the file `only` when it is given, which a restore of version `restored` wrote.
fn record_of(
    store: &Store,
    bot_id: &str,
    home: &Path,
    by: &Author,
    only: Option<(&str, Option<i64>)>,
) -> anyhow::Result<Vec<i64>> {
    keep_scan(store, bot_id, scan(home), by, only)
}

/// Keeps what `scan` read that differs from the latest versions.
fn keep_scan(
    store: &Store,
    bot_id: &str,
    mut scan: Scan,
    by: &Author,
    only: Option<(&str, Option<i64>)>,
) -> anyhow::Result<Vec<i64>> {
    let restored_from = only.and_then(|(_, restored)| restored);
    if let Some((path, _)) = only {
        scan.files.retain(|kept, _| kept == path);
    }
    let latest = store.latest_memory(bot_id)?;
    let by = if latest.is_empty() { &Author::Start } else { by };
    let at = now();
    let mut kept = Vec::new();
    for (path, text) in &scan.files {
        let before = latest.get(path);
        if before.is_some_and(|before| before.as_deref() == Some(text.as_str())) {
            continue;
        }
        let old = before.and_then(|before| before.as_deref()).unwrap_or_default();
        let (added, removed) = line_changes(old, text);
        let version = (added.len() as u32, removed.len() as u32);
        kept.push(store.add_memory_version(bot_id, path, Some(text), version, by, at, restored_from)?);
    }
    for (path, before) in &latest {
        let Some(old) = before.as_ref().filter(|_| only.is_none_or(|(only, _)| only == path)) else { continue };
        let there = scan.files.contains_key(path) || scan.unread.contains(path);
        if there || (path != MEMORY && !scan.topics_read) {
            continue;
        }
        let removed = lines(old).count() as u32;
        kept.push(store.add_memory_version(bot_id, path, None, (0, removed), by, at, None)?);
    }
    if !kept.is_empty() {
        store.prune_memory(bot_id, KEPT)?;
    }
    Ok(kept)
}

/// What a turn of a session is to be told of its memory, and the latest version there is.
pub struct Prepared {
    pub note: Option<String>,
    pub latest: i64,
}

/// As a turn of the bot starts in `thread_id`: keeps what changed on disk since the server last
/// looked, and says what changed since the session last saw version `seen`. A session that
/// doesn't `resume` reads its memory itself, and is told nothing.
pub fn prepare(
    store: &Store,
    bot_id: &str,
    home: &Path,
    thread_id: &str,
    seen: Option<i64>,
    resumes: bool,
) -> anyhow::Result<Prepared> {
    let _one = one_at_a_time(bot_id);
    record(store, bot_id, home, &Author::Outside)?;
    let latest = store.latest_memory_id(bot_id)?;
    let note = match seen {
        _ if !resumes => None,
        Some(seen) if seen >= latest => None,
        Some(seen) => changes_since(store, bot_id, thread_id, seen)?,
        // A session from before the server kept versions saw the memory as its history began, or
        // earlier: it is told what changed since, if anything did.
        None => match store.memory_started(bot_id)? {
            Some(start) if start >= latest => None,
            Some(start) => changes_since(store, bot_id, thread_id, start)?,
            None => Some(READ_AGAIN.to_string()),
        },
    };
    Ok(Prepared { note, latest })
}

/// As a turn of the bot ends: keeps what it changed, by `by`. The version the session has seen
/// now: the latest when nothing but its own changes came after the version it was `offered`, and
/// that one otherwise, so that it is told of the others next. `None` when it was offered none.
pub fn end_turn(
    store: &Store,
    bot_id: &str,
    home: &Path,
    by: &Author,
    offered: Option<i64>,
) -> anyhow::Result<Option<i64>> {
    let _one = one_at_a_time(bot_id);
    let kept = record(store, bot_id, home, by)?;
    let Some(offered) = offered else { return Ok(None) };
    let since = store.memory_after(bot_id, offered)?;
    let own = since.iter().all(|(id, _, _)| kept.contains(id));
    Ok(Some(if own { store.latest_memory_id(bot_id)? } else { offered }))
}

/// The user's text for `MEMORY.md` or a topic, kept as theirs once what was there is kept too.
/// Refused when the file no longer has `base`, the text the user changed.
pub fn write_by_user(
    store: &Store,
    bot_id: &str,
    home: &Path,
    path: &str,
    text: &str,
    base: Option<&str>,
) -> anyhow::Result<()> {
    if !tracked(path) {
        bail!("{path} isn't one of the memory's files you can write.");
    }
    let _one = one_at_a_time(bot_id);
    replace(store, bot_id, home, path, text, None, base)
}

/// Writes the version back to its file, kept as the user's once what was there is kept too.
pub fn restore(store: &Store, bot_id: &str, home: &Path, version_id: i64) -> anyhow::Result<()> {
    let _one = one_at_a_time(bot_id);
    let Some(version) = store.memory_version(bot_id, version_id)? else {
        bail!("That version of the memory is no longer kept.");
    };
    let Some(text) = version.text else {
        bail!("That version is where {} was deleted, which can't be restored.", version.path);
    };
    if !tracked(&version.path) {
        bail!("{} isn't one of the memory's files.", version.path);
    }
    replace(store, bot_id, home, &version.path, &text, Some(version_id), None)
}

/// Writes the user's text over one of the memory's files once what was there is kept, and keeps
/// it as theirs. A file there that couldn't be kept, or that no longer has `base`, isn't written
/// over.
fn replace(
    store: &Store,
    bot_id: &str,
    home: &Path,
    path: &str,
    text: &str,
    restored: Option<i64>,
    base: Option<&str>,
) -> anyhow::Result<()> {
    if path != MEMORY {
        refuse_link(&home.join(TOPICS))?;
    }
    record(store, bot_id, home, &Author::Outside)?;
    // What is written over is kept as it was read just now, should the bot have written it since.
    let mut there = Scan { topics_read: true, ..Scan::default() };
    read_into(&mut there, home, path);
    if !there.unread.is_empty() {
        bail!("{path} is too long, or isn't text, so the server can't keep it before writing over it.");
    }
    if base.is_some_and(|base| there.files.get(path).map_or("", String::as_str) != base) {
        bail!("{path} changed while you edited it. Save again to replace it with your text.");
    }
    keep_scan(store, bot_id, there, &Author::Outside, Some((path, None)))?;
    write(home, path, text)?;
    record_of(store, bot_id, home, &Author::User, Some((path, restored)))?;
    Ok(())
}

/// Writes one of the memory's files whole, by a new file moved over it.
fn write(home: &Path, path: &str, text: &str) -> anyhow::Result<()> {
    if text.chars().count() > MAX_CHARS {
        bail!("That is too long for {path}.");
    }
    if path != MEMORY {
        refuse_link(&home.join(TOPICS))?;
    }
    let full = home.join(path);
    refuse_link(&full)?;
    let folder = full.parent().context("A memory file has no folder.")?;
    std::fs::create_dir_all(folder)?;
    let name = full.file_name().and_then(|name| name.to_str()).unwrap_or("memory");
    let temporary = folder.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temporary, text)?;
    if let Err(error) = std::fs::rename(&temporary, &full) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

fn refuse_link(path: &Path) -> anyhow::Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink()) {
        bail!("{} is a link, which the server doesn't write through.", path.display());
    }
    Ok(())
}

/// What changed of the memory since version `seen`, as the session of `thread_id` is told it:
/// `MEMORY.md`'s lines, or the whole of it when that is shorter, and which topic files changed.
/// `None` when it reads as it did.
fn changes_since(store: &Store, bot_id: &str, thread_id: &str, seen: i64) -> anyhow::Result<Option<String>> {
    let since = store.memory_after(bot_id, seen)?;
    let latest = store.latest_memory(bot_id)?;
    let mut said = Vec::new();
    let paths: BTreeSet<&str> = since.iter().map(|(_, path, _)| path.as_str()).collect();
    if paths.contains(MEMORY) {
        let now = latest.get(MEMORY).cloned().flatten().unwrap_or_default();
        match store.memory_text_at(bot_id, MEMORY, seen)? {
            Some(before) => {
                let before = before.unwrap_or_default();
                let (added, removed) = line_changes(&before, &now);
                if !added.is_empty() || !removed.is_empty() {
                    said.push(memory_lines(&added, &removed, &now));
                }
            }
            None => said.push("MEMORY.md changed: read it again.".to_string()),
        }
    }
    let mut topics: Vec<String> = Vec::new();
    for path in paths.iter().filter(|path| **path != MEMORY) {
        let now = latest.get(*path).cloned().flatten();
        let change = match (store.memory_text_at(bot_id, path, seen)?, now) {
            (Some(Some(before)), Some(now)) if before == now => continue,
            (Some(Some(_)), Some(_)) => "changed",
            (Some(Some(_)), None) => "was deleted",
            (Some(None), Some(_)) => "is new",
            (None, Some(_)) => "is new or changed",
            (Some(None), None) => continue,
            (None, None) => "was deleted",
        };
        topics.push(format!("{path} {change}."));
    }
    if !topics.is_empty() {
        said.push(format!("{} Read what you need of them again.", topics.join(" ")));
    }
    if said.is_empty() {
        return Ok(None);
    }
    let mut by: Vec<&str> = Vec::new();
    for (_, _, author) in &since {
        let phrase = match author {
            Author::Bot { thread_id: there, .. } if there == thread_id => "by you in this chat",
            Author::Bot { .. } => "by you in another chat",
            Author::User => "by the user",
            Author::Outside => "outside your turns",
            Author::Start => continue,
        };
        if !by.contains(&phrase) {
            by.push(phrase);
        }
    }
    let by = if by.is_empty() { String::new() } else { format!(", {}", by.join(" and ")) };
    let note = format!("Your memory changed since your last turn here{by}.\n{}", said.join("\n"));
    if note.chars().count() > NOTE_CHARS {
        return Ok(Some(format!("Your memory changed a lot since your last turn here{by}. {READ_AGAIN}")));
    }
    Ok(Some(note))
}

/// What `MEMORY.md` has now and hasn't, or the whole of it when that is shorter.
fn memory_lines(added: &[&str], removed: &[&str], now: &str) -> String {
    let mut text = String::new();
    if !added.is_empty() {
        text += "MEMORY.md has these lines now:\n";
        for line in added {
            text += &format!("+ {line}\n");
        }
    }
    if !removed.is_empty() {
        text += if added.is_empty() { "MEMORY.md no longer has these lines:\n" } else { "and no longer has these:\n" };
        for line in removed {
            text += &format!("- {line}\n");
        }
    }
    let whole = format!("MEMORY.md reads now:\n{}", now.trim_end());
    if whole.len() < text.len() { whole } else { text.trim_end().to_string() }
}

/// What came of an agent the bot started, as its journal keeps it.
pub struct Entry<'a> {
    pub at: f64,
    /// Finished, Failed or Stopped.
    pub outcome: &'a str,
    pub title: &'a str,
    pub thread_id: &'a str,
    /// The server it worked on, when it is another one.
    pub server: Option<&'a str>,
    pub summary: Option<&'a str>,
    /// The id of the turn that ended, by which it is written once.
    pub turn: &'a str,
}

/// A line a bot's journal is yet to have, kept until it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Unwritten {
    /// The bot's chat.
    pub chat_id: String,
    pub thread_id: String,
    pub turn_id: String,
    pub title: String,
    pub server: Option<String>,
    /// Finished, Failed or Stopped.
    pub outcome: String,
    pub summary: Option<String>,
    pub at: f64,
}

impl Unwritten {
    pub fn entry(&self) -> Entry<'_> {
        Entry {
            at: self.at,
            outcome: &self.outcome,
            title: &self.title,
            thread_id: &self.thread_id,
            server: self.server.as_deref(),
            summary: self.summary.as_deref(),
            turn: &self.turn_id,
        }
    }
}

/// How a turn of an agent another started ended, kept until the bot's journal has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub thread_id: String,
    pub turn_id: String,
    /// finished, failed or stopped.
    pub status: String,
    pub summary: Option<String>,
    pub ended_at: f64,
}

/// Adds a line to the journal of the month, in the bot's time zone, in its home's
/// `memory/journal/YYYY-MM.md`.
pub fn journal(store: &Store, bot_id: &str, home: &Path, time_zone: &str, entry: &Entry) -> anyhow::Result<()> {
    let zone = jiff::tz::TimeZone::get(time_zone).unwrap_or(jiff::tz::TimeZone::UTC);
    let at = jiff::Timestamp::from_second(entry.at as i64)?.to_zoned_datetime(zone);
    let folder = home.join(TOPICS).join(JOURNAL);
    refuse_link(&home.join(TOPICS))?;
    refuse_link(&folder)?;
    let _one = one_at_a_time(bot_id);
    let file = folder.join(format!("{}.md", at.strftime("%Y-%m")));
    let length = match std::fs::symlink_metadata(&file) {
        Ok(found) if found.is_file() => Some(found.len()),
        Ok(_) => bail!("{} isn't a file the server writes to.", file.display()),
        Err(_) => None,
    };
    let new = length.is_none();
    // A file that doesn't end its last line, as the bot may leave it, has it ended first.
    let ends = match length {
        Some(length) if length > 0 => last_byte(&file)? == Some(b'\n'),
        _ => true,
    };
    let starts_at = length.unwrap_or(0) + u64::from(!ends);
    let line = journal_line(&at.strftime("%Y-%m-%d %H:%M").to_string(), entry);
    match store.journaled(entry.thread_id, entry.turn)? {
        Some((true, _)) => return Ok(()),
        // Begun before the server stopped: written when the file has the line where it was to go.
        Some((false, Some(offset))) if wrote_at(&file, offset, &line)? => {
            return Ok(store.note_journaled(entry.thread_id, entry.turn, true, Some(offset))?);
        }
        _ => store.note_journaled(entry.thread_id, entry.turn, false, Some(starts_at))?,
    }
    std::fs::create_dir_all(&folder)?;
    let mut text = String::new();
    if !ends {
        text.push('\n');
    }
    if new {
        let month = at.strftime("%B %Y");
        text += &format!(
            "# {month}\n\nThe server writes this: a line each time an agent you started finishes, fails or is stopped.\n\n"
        );
    }
    text += &format!("{line}\n");
    let mut opened = std::fs::OpenOptions::new().create(true).append(true).open(&file)?;
    // Written at once, and taken back when it couldn't be whole, as when the disk is full.
    if let Err(error) = opened.write_all(text.as_bytes()) {
        let _ = opened.set_len(length.unwrap_or(0));
        return Err(error.into());
    }
    store.note_journaled(entry.thread_id, entry.turn, true, None)?;
    Ok(())
}

/// The file's last byte, when it has one.
fn last_byte(file: &Path) -> std::io::Result<Option<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut opened = std::fs::File::open(file)?;
    if opened.seek(SeekFrom::End(-1)).is_err() {
        return Ok(None);
    }
    let mut byte = [0u8; 1];
    opened.read_exact(&mut byte)?;
    Ok(Some(byte[0]))
}

/// Whether the journal has `line` from byte `offset`, after its heading when it starts there.
fn wrote_at(file: &Path, offset: u64, line: &str) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut opened = match std::fs::File::open(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        opened => opened?,
    };
    opened.seek(SeekFrom::Start(offset))?;
    let mut written = Vec::new();
    // The heading and the line, at most.
    opened.take(4096 + line.len() as u64).read_to_end(&mut written)?;
    let written = String::from_utf8_lossy(&written);
    let after_heading =
        if offset == 0 { written.split_once("\n\n- ").map(|(_, rest)| format!("- {rest}")) } else { None };
    Ok(after_heading.as_deref().unwrap_or(&written).starts_with(&format!("{line}\n")))
}

fn journal_line(at: &str, entry: &Entry) -> String {
    let on = entry.server.map(|server| format!(", on {}", one_line(server, TITLE_CHARS))).unwrap_or_default();
    let title = one_line(entry.title, TITLE_CHARS);
    let mut line = format!("- {at} {} \"{title}\" (thread {}{on})", entry.outcome, entry.thread_id);
    if let Some(summary) =
        entry.summary.map(|summary| reply_line(summary, SUMMARY_CHARS)).filter(|text| !text.is_empty())
    {
        line += &format!(": {summary}");
    }
    line
}

/// The text on one line, cut to `chars` with an ellipsis.
fn one_line(text: &str, chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

impl Store {
    /// Whether a journal has the thread's turn, and while its line is being written, the byte of
    /// the journal it goes at.
    fn journaled(&self, thread_id: &str, turn_id: &str) -> rusqlite::Result<Option<(bool, Option<u64>)>> {
        self.connection()
            .query_row(
                "SELECT written, offset FROM journaled_turns WHERE thread_id = ?1 AND turn_id = ?2",
                [thread_id, turn_id],
                |row| Ok((row.get(0)?, row.get::<_, Option<i64>>(1)?.map(|offset| offset as u64))),
            )
            .optional()
    }

    fn note_journaled(
        &self,
        thread_id: &str,
        turn_id: &str,
        written: bool,
        offset: Option<u64>,
    ) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT INTO journaled_turns (thread_id, turn_id, written, offset) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (thread_id, turn_id) DO UPDATE SET written = excluded.written, offset = excluded.offset",
            params![thread_id, turn_id, written, offset.map(|offset| offset as i64)],
        )?;
        Ok(())
    }

    /// Keeps a line until the bot's journal has it.
    pub fn add_unwritten(&self, line: &Unwritten) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT OR IGNORE INTO journal_entries (chat_id, thread_id, turn_id, title, server, outcome, summary, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                line.chat_id,
                line.thread_id,
                line.turn_id,
                line.title,
                line.server,
                line.outcome,
                line.summary,
                line.at
            ],
        )?;
        Ok(())
    }

    /// The lines the journals are yet to have, the first first.
    pub fn unwritten(&self) -> rusqlite::Result<Vec<Unwritten>> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT chat_id, thread_id, turn_id, title, server, outcome, summary, at FROM journal_entries ORDER BY at",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Unwritten {
                chat_id: row.get(0)?,
                thread_id: row.get(1)?,
                turn_id: row.get(2)?,
                title: row.get(3)?,
                server: row.get(4)?,
                outcome: row.get(5)?,
                summary: row.get(6)?,
                at: row.get(7)?,
            })
        })?;
        rows.collect()
    }

    pub fn written(&self, thread_id: &str, turn_id: &str) -> rusqlite::Result<()> {
        self.connection()
            .execute("DELETE FROM journal_entries WHERE thread_id = ?1 AND turn_id = ?2", [thread_id, turn_id])?;
        Ok(())
    }

    /// Keeps how a turn ended until the journal of the bot that started its agent has it.
    pub fn add_pending_journal(&self, pending: &Pending) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT OR IGNORE INTO journal_outbox (thread_id, turn_id, status, summary, ended_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![pending.thread_id, pending.turn_id, pending.status, pending.summary, pending.ended_at],
        )?;
        Ok(())
    }

    /// The thread's turns a journal is yet to have, the first first.
    pub fn pending_journal(&self, thread_id: &str) -> rusqlite::Result<Vec<Pending>> {
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT thread_id, turn_id, status, summary, ended_at FROM journal_outbox WHERE thread_id = ?1
             ORDER BY ended_at",
        )?;
        let rows = statement.query_map([thread_id], |row| {
            Ok(Pending {
                thread_id: row.get(0)?,
                turn_id: row.get(1)?,
                status: row.get(2)?,
                summary: row.get(3)?,
                ended_at: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// The threads with turns a journal is yet to have.
    pub fn threads_pending_journal(&self) -> rusqlite::Result<Vec<String>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT DISTINCT thread_id FROM journal_outbox")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect()
    }

    pub fn journal_has(&self, thread_id: &str, turn_id: &str) -> rusqlite::Result<()> {
        self.connection()
            .execute("DELETE FROM journal_outbox WHERE thread_id = ?1 AND turn_id = ?2", [thread_id, turn_id])?;
        Ok(())
    }
    /// The latest version of each of the bot's memory files: its text, or `None` where it was
    /// deleted.
    fn latest_memory(&self, bot_id: &str) -> rusqlite::Result<BTreeMap<String, Option<String>>> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT path, text FROM bot_memory_versions
             WHERE id IN (SELECT max(id) FROM bot_memory_versions WHERE bot_id = ?1 GROUP BY path)",
        )?;
        let rows = statement.query_map([bot_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn add_memory_version(
        &self,
        bot_id: &str,
        path: &str,
        text: Option<&str>,
        (added, removed): (u32, u32),
        by: &Author,
        at: f64,
        restored_from: Option<i64>,
    ) -> rusqlite::Result<i64> {
        let connection = self.connection();
        connection.execute(
            "INSERT INTO bot_memory_versions (bot_id, path, text, added, removed, by, saved_at, restored_from)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                bot_id,
                path,
                text,
                added,
                removed,
                serde_json::to_string(by).unwrap_or_default(),
                at,
                restored_from
            ],
        )?;
        Ok(connection.last_insert_rowid())
    }

    /// The id of the bot's latest version of its memory, 0 when it has none.
    pub fn latest_memory_id(&self, bot_id: &str) -> rusqlite::Result<i64> {
        self.connection().query_row(
            "SELECT coalesce(max(id), 0) FROM bot_memory_versions WHERE bot_id = ?1",
            [bot_id],
            |row| row.get(0),
        )
    }

    /// The last of the versions the bot's history began with, while it is kept.
    fn memory_started(&self, bot_id: &str) -> rusqlite::Result<Option<i64>> {
        let start = serde_json::to_string(&Author::Start).unwrap_or_default();
        self.connection().query_row(
            "SELECT max(id) FROM bot_memory_versions WHERE bot_id = ?1 AND by = ?2",
            params![bot_id, start],
            |row| row.get(0),
        )
    }

    /// The bot's versions after `after`, the first first: their ids, files and authors.
    fn memory_after(&self, bot_id: &str, after: i64) -> rusqlite::Result<Vec<(i64, String, Author)>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT id, path, by FROM bot_memory_versions WHERE bot_id = ?1 AND id > ?2 ORDER BY id")?;
        let rows = statement.query_map(params![bot_id, after], |row| {
            let by = author(&row.get::<_, String>(2)?);
            Ok((row.get(0)?, row.get(1)?, by))
        })?;
        rows.collect()
    }

    /// The file as it was at version `at`: `None` when no version of it so early is kept, and
    /// `Some(None)` when it was deleted then.
    fn memory_text_at(&self, bot_id: &str, path: &str, at: i64) -> rusqlite::Result<Option<Option<String>>> {
        self.connection()
            .query_row(
                "SELECT text FROM bot_memory_versions WHERE bot_id = ?1 AND path = ?2 AND id <= ?3
                 ORDER BY id DESC LIMIT 1",
                params![bot_id, path, at],
                |row| row.get(0),
            )
            .optional()
    }

    /// The bot's versions, the latest first, without their texts.
    pub fn memory_versions(&self, bot_id: &str) -> rusqlite::Result<Vec<Version>> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT id, path, CASE WHEN text IS NULL THEN NULL ELSE '' END, added, removed, by, saved_at, restored_from
             FROM bot_memory_versions WHERE bot_id = ?1 ORDER BY id DESC",
        )?;
        let rows = statement.query_map([bot_id], version)?;
        rows.collect()
    }

    pub fn memory_version(&self, bot_id: &str, id: i64) -> rusqlite::Result<Option<Version>> {
        self.connection()
            .query_row(
                "SELECT id, path, text, added, removed, by, saved_at, restored_from
                 FROM bot_memory_versions WHERE bot_id = ?1 AND id = ?2",
                params![bot_id, id],
                version,
            )
            .optional()
    }

    /// Keeps the bot's latest `kept` versions and the latest of each of its files.
    fn prune_memory(&self, bot_id: &str, kept: i64) -> rusqlite::Result<()> {
        self.connection().execute(
            "DELETE FROM bot_memory_versions WHERE bot_id = ?1
                 AND id NOT IN (SELECT max(id) FROM bot_memory_versions WHERE bot_id = ?1 GROUP BY path)
                 AND id NOT IN (SELECT id FROM bot_memory_versions WHERE bot_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![bot_id, kept],
        )?;
        Ok(())
    }

    /// Keeps the versions of a bot's memory another server kept, the oldest first, each restored
    /// from the one it was restored from there, in place of any it has.
    pub fn restore_memory(&self, bot_id: &str, versions: &[CopiedMemoryVersion]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        Self::write_restored_memory(&transaction, bot_id, versions)?;
        transaction.commit()
    }

    pub(crate) fn write_restored_memory(
        connection: &Connection,
        bot_id: &str,
        versions: &[CopiedMemoryVersion],
    ) -> rusqlite::Result<()> {
        connection.execute("DELETE FROM bot_memory_versions WHERE bot_id = ?1", [bot_id])?;
        let mut ids = std::collections::HashMap::new();
        for version in versions {
            connection.execute(
                "INSERT INTO bot_memory_versions (bot_id, path, text, added, removed, by, saved_at, restored_from)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    bot_id,
                    version.path,
                    version.text,
                    version.added,
                    version.removed,
                    version.by,
                    version.saved_at,
                    version.restored_from.and_then(|from| ids.get(&from).copied())
                ],
            )?;
            ids.insert(version.id, connection.last_insert_rowid());
        }
        Ok(())
    }

    pub fn delete_memory_of(&self, bot_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM bot_memory_versions WHERE bot_id = ?1", [bot_id])?;
        Ok(())
    }
}

fn author(text: &str) -> Author {
    serde_json::from_str(text).unwrap_or(Author::Outside)
}

fn version(row: &rusqlite::Row) -> rusqlite::Result<Version> {
    Ok(Version {
        id: row.get(0)?,
        path: row.get(1)?,
        text: row.get(2)?,
        added: row.get(3)?,
        removed: row.get(4)?,
        by: author(&row.get::<_, String>(5)?),
        saved_at: row.get(6)?,
        restored_from: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> (tempfile::TempDir, Store, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        let home = folder.path().join("bots/b1");
        std::fs::create_dir_all(home.join(TOPICS)).unwrap();
        (folder, store, home)
    }

    fn put(home: &Path, path: &str, text: &str) {
        std::fs::write(home.join(path), text).unwrap();
    }

    fn by_bot() -> Author {
        Author::Bot { thread_id: "chat".into(), routine: None, saving: false }
    }

    #[test]
    fn the_first_versions_are_the_start_and_each_change_after_is_kept_once_with_its_lines() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "2026-12-01 likes tea\n");
        let first = end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        assert_eq!(first, None);
        put(&home, MEMORY, "2026-12-02 lives in Izmir\n2026-12-01 likes coffee\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        let versions = store.memory_versions("b1").unwrap();
        assert_eq!(versions.len(), 2, "{versions:?}");
        assert_eq!((versions[0].added, versions[0].removed, &versions[0].by), (2, 1, &by_bot()));
        assert_eq!(versions[1].by, Author::Start);
    }

    #[test]
    fn a_topic_file_gone_is_kept_as_deleted_but_one_unreadable_or_too_long_never_is() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "a\n");
        put(&home, "memory/trips.md", "Izmir in May\n");
        put(&home, "memory/big.md", "small\n");
        std::fs::create_dir_all(home.join("memory/journal")).unwrap();
        put(&home, "memory/journal/2026-12.md", "- a line\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        std::fs::remove_file(home.join("memory/trips.md")).unwrap();
        put(&home, "memory/big.md", &"x".repeat(MAX_CHARS + 1));
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        let latest = store.latest_memory("b1").unwrap();
        assert_eq!(latest.get("memory/trips.md"), Some(&None));
        assert_eq!(latest.get("memory/big.md"), Some(&Some("small\n".to_string())));
        assert!(!latest.keys().any(|path| path.contains("journal")), "{latest:?}");
    }

    #[test]
    fn a_session_is_told_what_changed_since_it_last_saw_its_memory_and_by_whom() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "2026-12-01 likes tea\n2026-12-01 has a cat\n");
        let started = prepare(&store, "b1", &home, "chat", None, false).unwrap();
        assert_eq!(started.note, None, "a new session reads its memory itself");
        let seen = end_turn(&store, "b1", &home, &by_bot(), Some(started.latest)).unwrap().unwrap();
        write_by_user(&store, "b1", &home, MEMORY, "2026-12-03 likes coffee\n2026-12-01 has a cat\n", None).unwrap();
        put(&home, "memory/cat.md", "Her name is Pamuk.\n");
        let next = prepare(&store, "b1", &home, "chat", Some(seen), true).unwrap();
        let note = next.note.unwrap();
        assert!(note.starts_with("Your memory changed since your last turn here, by the user and outside your turns."));
        assert!(note.contains("MEMORY.md reads now:\n2026-12-03 likes coffee\n2026-12-01 has a cat\n"), "{note}");
        assert!(note.contains("memory/cat.md is new or changed."), "{note}");
        assert_eq!(prepare(&store, "b1", &home, "chat", Some(next.latest), true).unwrap().note, None);
        let unknown = prepare(&store, "b1", &home, "chat", None, true).unwrap().note.unwrap();
        assert!(unknown.contains("by the user and outside your turns"), "told what changed since the start: {unknown}");
    }

    #[test]
    fn a_session_from_before_the_history_hears_nothing_until_the_memory_changes() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "likes tea\n");
        put(&home, "memory/cat.md", "Her name is Pamuk.\n");
        let first = prepare(&store, "b1", &home, "chat", None, true).unwrap();
        assert_eq!(first.note, None, "the memory as it was when the server was updated");
        assert_eq!(prepare(&store, "b1", &home, "group", None, true).unwrap().note, None);
        write_by_user(&store, "b1", &home, MEMORY, "2026-12-14 likes coffee\n", None).unwrap();
        let note = prepare(&store, "b1", &home, "group", None, true).unwrap().note.unwrap();
        assert!(note.starts_with("Your memory changed since your last turn here, by the user."), "{note}");
        assert!(note.contains("2026-12-14 likes coffee"), "{note}");
    }

    #[test]
    fn memorys_lines_are_said_when_shorter_than_the_whole_of_it() {
        let long: String = (0..30).map(|day| format!("2026-11-{:02} a fact of its own\n", day % 28 + 1)).collect();
        let now = format!("2026-12-03 likes coffee\n{long}");
        let (added, removed) = line_changes(&long, &now);
        assert_eq!((added.clone(), removed.clone()), (vec!["2026-12-03 likes coffee"], vec![]));
        assert_eq!(memory_lines(&added, &removed, &long), "MEMORY.md has these lines now:\n+ 2026-12-03 likes coffee");
    }

    #[test]
    fn a_turn_that_missed_the_users_edit_keeps_what_it_was_offered_so_that_it_hears_of_it_next() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "one\n");
        let offered = prepare(&store, "b1", &home, "chat", None, false).unwrap().latest;
        write_by_user(&store, "b1", &home, MEMORY, "one\ntwo\n", None).unwrap();
        put(&home, MEMORY, "one\ntwo\nthree\n");
        assert_eq!(end_turn(&store, "b1", &home, &by_bot(), Some(offered)).unwrap(), Some(offered));
        let offered = prepare(&store, "b1", &home, "chat", Some(offered), true).unwrap().latest;
        put(&home, MEMORY, "one\ntwo\nthree\nfour\n");
        let seen = end_turn(&store, "b1", &home, &by_bot(), Some(offered)).unwrap();
        assert_eq!(seen, Some(store.latest_memory_id("b1").unwrap()), "only its own changes came after");
    }

    #[test]
    fn a_version_restored_is_written_back_and_kept_as_the_users_but_never_another_bots() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "first\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        let first = store.latest_memory_id("b1").unwrap();
        put(&home, MEMORY, "overwritten\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        assert!(restore(&store, "b2", &home, first).is_err());
        restore(&store, "b1", &home, first).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(MEMORY)).unwrap(), "first\n");
        let latest = store.memory_versions("b1").unwrap().remove(0);
        assert_eq!((latest.by, latest.restored_from), (Author::User, Some(first)));
    }

    #[test]
    fn a_file_the_server_couldnt_keep_is_never_written_over() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, &"x".repeat(MAX_CHARS + 1));
        assert!(write_by_user(&store, "b1", &home, MEMORY, "mine\n", None).is_err());
        assert_eq!(std::fs::read_to_string(home.join(MEMORY)).unwrap().len(), MAX_CHARS + 1);
    }

    #[test]
    fn a_restore_claims_only_its_own_file() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "first\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        let first = store.latest_memory_id("b1").unwrap();
        put(&home, MEMORY, "second\n");
        put(&home, "memory/notes.md", "the bot's\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        put(&home, "memory/notes.md", "the bot's, changed\n");
        restore(&store, "b1", &home, first).unwrap();
        let versions = store.memory_versions("b1").unwrap();
        let notes = versions.iter().find(|version| version.path == "memory/notes.md").unwrap();
        assert_eq!(notes.by, Author::Outside, "{versions:?}");
        assert_eq!(versions[0].path, MEMORY);
    }

    #[test]
    fn a_session_hears_a_topic_was_deleted_even_once_its_text_is_no_longer_kept() {
        let (_folder, store, home) = bot();
        put(&home, "memory/old.md", "gone soon\n");
        let seen = prepare(&store, "b1", &home, "chat", None, false).unwrap().latest;
        std::fs::remove_file(home.join("memory/old.md")).unwrap();
        for turn in 0..(KEPT + 5) {
            put(&home, MEMORY, &format!("turn {turn}\n"));
            end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        }
        let note = prepare(&store, "b1", &home, "other", Some(seen), true).unwrap().note.unwrap();
        assert!(note.contains("memory/old.md was deleted."), "{note}");
        assert!(note.contains("MEMORY.md changed: read it again."), "{note}");
    }

    #[test]
    fn a_deletion_is_never_restored() {
        let (_folder, store, home) = bot();
        put(&home, "memory/trips.md", "Izmir\n");
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        std::fs::remove_file(home.join("memory/trips.md")).unwrap();
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        let deleted = store.latest_memory_id("b1").unwrap();
        assert!(restore(&store, "b1", &home, deleted).is_err());
        assert!(!home.join("memory/trips.md").exists());
    }

    #[test]
    fn pruning_keeps_the_latest_of_a_quiet_file() {
        let (_folder, store, home) = bot();
        put(&home, "memory/quiet.md", "still here\n");
        for turn in 0..(KEPT + 5) {
            put(&home, MEMORY, &format!("turn {turn}\n"));
            end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        }
        let versions = store.memory_versions("b1").unwrap();
        assert_eq!(versions.len() as i64, KEPT + 1);
        assert!(versions.iter().any(|version| version.path == "memory/quiet.md"));
        end_turn(&store, "b1", &home, &by_bot(), None).unwrap();
        assert_eq!(store.memory_versions("b1").unwrap().len() as i64, KEPT + 1, "nothing new was found");
    }

    #[test]
    fn the_journal_has_a_line_for_each_turn_that_ended_in_its_month_once() {
        let (_folder, store, home) = bot();
        let at = "2026-12-14T12:05:00Z".parse::<jiff::Timestamp>().unwrap().as_second() as f64;
        let entry = |outcome, summary, turn: &'static str| Entry {
            at,
            outcome,
            title: "Fix the\nlogin",
            thread_id: "t1",
            server: Some("studio"),
            summary,
            turn,
        };
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Finished", Some("It fixed it."), "u1")).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Finished", Some("It fixed it."), "u1")).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Failed", None, "u2")).unwrap();
        let text = std::fs::read_to_string(home.join("memory/journal/2026-12.md")).unwrap();
        assert!(text.starts_with("# December 2026\n"), "{text}");
        assert!(
            text.ends_with(
                "\n\n- 2026-12-14 15:05 Finished \"Fix the login\" (thread t1, on studio): It fixed it.\n\
             - 2026-12-14 15:05 Failed \"Fix the login\" (thread t1, on studio)\n"
            ),
            "a turn heard of again is written once: {text}"
        );

        // The server stopped as it wrote a line: written once, whether or not it got there.
        let length = || std::fs::metadata(home.join("memory/journal/2026-12.md")).unwrap().len();
        let at = length();
        let failed_at =
            text.len() as u64 - "- 2026-12-14 15:05 Failed \"Fix the login\" (thread t1, on studio)\n".len() as u64;
        store.note_journaled("t1", "u2", false, Some(failed_at)).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Failed", None, "u2")).unwrap();
        assert_eq!(length(), at, "it was written before the server stopped");
        store.note_journaled("t1", "u3", false, Some(at)).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Stopped", None, "u3")).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Stopped", None, "u3")).unwrap();
        let text = std::fs::read_to_string(home.join("memory/journal/2026-12.md")).unwrap();
        assert_eq!(text.matches(" Failed ").count(), 1, "{text}");
        assert_eq!(text.matches(" Stopped ").count(), 1, "{text}");

        // A last line the bot left unended is ended first, and the next is found where it went.
        std::fs::write(home.join("memory/journal/2026-12.md"), format!("{text}a note")).unwrap();
        let at = length() + 1;
        store.note_journaled("t1", "u4", false, Some(at)).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Stopped", Some("By hand."), "u4")).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Stopped", Some("By hand."), "u4")).unwrap();
        let text = std::fs::read_to_string(home.join("memory/journal/2026-12.md")).unwrap();
        assert!(
            text.ends_with("a note\n- 2026-12-14 15:05 Stopped \"Fix the login\" (thread t1, on studio): By hand.\n"),
            "{text}"
        );
        store.note_journaled("t1", "u4", false, Some(at)).unwrap();
        journal(&store, "b1", &home, "Europe/Istanbul", &entry("Stopped", Some("By hand."), "u4")).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("memory/journal/2026-12.md")).unwrap(),
            text,
            "found where it went"
        );
    }

    #[test]
    fn a_card_is_journaled_as_what_it_says() {
        let entry = Entry {
            at: 0.0,
            outcome: "Finished",
            title: "Redeem",
            thread_id: "t1",
            server: None,
            summary: Some("```openui-lang\nroot = Card([Caption(\"Cash\"), Title(\"$66.00\")])\n```"),
            turn: "u1",
        };
        assert_eq!(journal_line("now", &entry), "- now Finished \"Redeem\" (thread t1): Cash: $66.00");
    }

    #[test]
    fn the_memory_lists_its_index_topics_by_name_and_the_journals_months_latest_first() {
        let (_folder, _store, home) = bot();
        put(&home, MEMORY, "# Memory\n\n## Work\n- 2026-12-14 ships on Fridays\n- 2026-12-13 likes tea\n");
        put(&home, "memory/trips.md", "---\nname: trips\n---\n# Trips\nIzmir in May\n");
        put(&home, "memory/accounts.md", "* the **bank** is [Ziraat](https://ziraat.com.tr) for `eft`\n");
        put(&home, "memory/.hidden.md", "no\n");
        std::fs::create_dir_all(home.join("memory/journal")).unwrap();
        put(&home, "memory/journal/2026-11.md", "# November 2026\n\n- 2026-11-30 Finished \"a\"\n");
        put(&home, "memory/journal/2026-12.md", "# December 2026\n\n- first\n- 2026-12-14 Failed \"b\"\n");
        put(&home, "memory/journal/notes.md", "no\n");
        let listed = list(&home);
        let paths: Vec<&str> = listed.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "MEMORY.md",
                "memory/accounts.md",
                "memory/trips.md",
                "memory/journal/2026-12.md",
                "memory/journal/2026-11.md"
            ]
        );
        assert_eq!(
            (listed[0].lines, listed[0].preview.as_str()),
            (4, "2026-12-14 ships on Fridays\n2026-12-13 likes tea")
        );
        assert_eq!(listed[1].preview, "the bank is Ziraat for eft", "without its inline marks");
        assert_eq!(listed[2].preview, "Izmir in May", "past its front matter and heading");
        assert_eq!((listed[3].kind, listed[3].lines), (MemoryFileKind::Journal, 2));
        assert_eq!(listed[3].preview, "2026-12-14 Failed \"b\"", "the latest entry");

        std::fs::remove_file(home.join(MEMORY)).unwrap();
        assert_eq!((list(&home)[0].path.as_str(), list(&home)[0].bytes), (MEMORY, 0), "listed before it is written");
    }

    #[test]
    fn only_the_memorys_files_and_journal_are_read_and_only_its_own_written() {
        let (_folder, store, home) = bot();
        put(&home, "memory/trips.md", "Izmir in May\n");
        put(&home, "AGENTS.md", "instructions\n");
        std::fs::create_dir_all(home.join("memory/journal")).unwrap();
        put(&home, "memory/journal/2026-12.md", "- one\n");
        assert_eq!(read(&home, "memory/trips.md").unwrap(), "Izmir in May\n");
        assert_eq!(read(&home, "memory/journal/2026-12.md").unwrap(), "- one\n");
        assert_eq!(read(&home, "memory/gone.md").unwrap(), "");
        for path in [
            "AGENTS.md",
            "memory/../AGENTS.md",
            "memory/journal/../../AGENTS.md",
            "/etc/hosts",
            "memory/journal/2026-13.md",
        ] {
            assert!(read(&home, path).is_err(), "{path}");
        }

        write_by_user(&store, "b1", &home, "memory/trips.md", "Izmir in June\n", None).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("memory/trips.md")).unwrap(), "Izmir in June\n");
        let latest = &store.memory_versions("b1").unwrap()[0];
        assert_eq!((latest.path.as_str(), &latest.by), ("memory/trips.md", &Author::User));
        assert!(write_by_user(&store, "b1", &home, "memory/journal/2026-12.md", "mine\n", None).is_err());
        assert!(write_by_user(&store, "b1", &home, "AGENTS.md", "mine\n", None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_neither_listed_nor_read() {
        let (folder, _store, home) = bot();
        std::fs::write(folder.path().join("secret.md"), "secret\n").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret.md"), home.join("memory/secret.md")).unwrap();
        assert!(list(&home).iter().all(|file| file.path != "memory/secret.md"));
        assert!(read(&home, "memory/secret.md").is_err());
    }

    #[test]
    fn a_turn_is_kept_until_the_journal_has_it() {
        let (_folder, store, _home) = bot();
        let pending = |turn: &str, ended_at| Pending {
            thread_id: "t1".into(),
            turn_id: turn.into(),
            status: "finished".into(),
            summary: None,
            ended_at,
        };
        store.add_pending_journal(&pending("u2", 2.0)).unwrap();
        store.add_pending_journal(&pending("u1", 1.0)).unwrap();
        store.add_pending_journal(&pending("u1", 1.0)).unwrap();
        assert_eq!(store.pending_journal("t1").unwrap(), [pending("u1", 1.0), pending("u2", 2.0)]);
        assert_eq!(store.threads_pending_journal().unwrap(), ["t1"]);
        store.journal_has("t1", "u1").unwrap();
        assert_eq!(store.pending_journal("t1").unwrap(), [pending("u2", 2.0)]);
    }

    #[test]
    fn a_save_is_refused_once_the_file_changed_under_it_and_kept_once_saved_again() {
        let (_folder, store, home) = bot();
        put(&home, MEMORY, "2026-12-01 likes tea\n");
        put(&home, MEMORY, "2026-12-02 likes coffee\n");
        let refused = write_by_user(&store, "b1", &home, MEMORY, "mine\n", Some("2026-12-01 likes tea\n"));
        assert!(refused.unwrap_err().to_string().contains("changed while you edited it"));
        assert_eq!(read(&home, MEMORY).unwrap(), "2026-12-02 likes coffee\n");
        write_by_user(&store, "b1", &home, MEMORY, "mine\n", Some("2026-12-02 likes coffee\n")).unwrap();
        assert_eq!(read(&home, MEMORY).unwrap(), "mine\n");
        write_by_user(&store, "b1", &home, "memory/new.md", "fresh\n", Some("")).unwrap();
        assert_eq!(read(&home, "memory/new.md").unwrap(), "fresh\n");
    }

    #[test]
    fn a_month_of_the_journal_is_read_by_its_latest_entries_under_its_header() {
        let (_folder, _store, home) = bot();
        std::fs::create_dir_all(home.join("memory/journal")).unwrap();
        let header = "# December 2026\n\nThe server writes this.\n\n";
        let lines: String = (1..=5).map(|day| format!("- 2026-12-0{day} entry {day}\n  more of {day}\n")).collect();
        put(&home, "memory/journal/2026-12.md", &format!("{header}{lines}"));
        let (text, earlier) = read_entries(&home, "memory/journal/2026-12.md", Some(2)).unwrap();
        assert_eq!(earlier, 3);
        assert_eq!(text, format!("{header}- 2026-12-04 entry 4\n  more of 4\n- 2026-12-05 entry 5\n  more of 5\n"));
        let (all, earlier) = read_entries(&home, "memory/journal/2026-12.md", Some(10)).unwrap();
        assert_eq!((all, earlier), (format!("{header}{lines}"), 0));
        assert_eq!(read_entries(&home, "memory/journal/2026-11.md", Some(2)).unwrap(), (String::new(), 0));
        assert_eq!(read_entries(&home, MEMORY, Some(2)).unwrap().1, 0);
    }

    #[test]
    fn the_memory_changes_when_any_of_its_files_does() {
        let (_folder, _store, home) = bot();
        let before = changed_at(&home);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::create_dir_all(home.join("memory/journal")).unwrap();
        put(&home, "memory/journal/2026-12.md", "- a line\n");
        assert!(changed_at(&home) > before);
    }
}
