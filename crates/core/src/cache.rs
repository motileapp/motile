//! The client's copy of what its servers hold, in SQLite, so the client shows where it left off before
//! it has connected to anything.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

use motile_protocol::auth_api::Me;
use motile_protocol::wire::{AccountSkills, Activity, ITEMS_FORMAT, Item, ItemKind, Project, ServerInfo, Thread};
use rusqlite::{Connection, OptionalExtension, Params, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::highlights::Answer;
use crate::media_list::{Kept, Showing, Unkept};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS servers (id TEXT PRIMARY KEY, info TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS projects (
    server_id TEXT NOT NULL,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (server_id, id)
);
CREATE TABLE IF NOT EXISTS threads (
    server_id TEXT NOT NULL,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    -- When the user last looked at the thread on this device.
    seen_at REAL,
    -- The transcript revision the items below are complete up to.
    synced_rev INTEGER NOT NULL DEFAULT 0,
    -- What the agent was last seen doing, while the thread was open here.
    activity TEXT,
    PRIMARY KEY (server_id, id)
);
-- A thread is mostly looked up by its id alone, which the primary key can't find.
CREATE INDEX IF NOT EXISTS threads_by_id ON threads(id);
CREATE TABLE IF NOT EXISTS items (
    thread_id TEXT NOT NULL,
    id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (thread_id, id)
);
CREATE INDEX IF NOT EXISTS items_by_seq ON items(thread_id, seq);
-- The ranges of seq a thread's copy has every item of, `end` left out. A thread without any has
-- whatever it has, as copies made before threads came in pages do.
CREATE TABLE IF NOT EXISTS held (
    thread_id TEXT NOT NULL,
    start INTEGER NOT NULL,
    end INTEGER NOT NULL,
    PRIMARY KEY (thread_id, start)
);
-- Where the client last left each thread's transcript, which it opens at again. `places` held
-- those from when a thread left right above its end was kept there too.
DROP TABLE IF EXISTS places;
CREATE TABLE IF NOT EXISTS kept_places (thread_id TEXT PRIMARY KEY, payload TEXT NOT NULL);
-- Each thread's latest highlights, as its server last had them.
CREATE TABLE IF NOT EXISTS highlights (thread_id TEXT PRIMARY KEY, payload TEXT NOT NULL);
-- What each server last listed of its projects' skills, which the composers offer at once.
CREATE TABLE IF NOT EXISTS skills (
    server_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (server_id, project_id)
);
-- The images and videos of a thread by the item that shows them: a stretch from the newest back,
-- as far as the Media tab loaded it. `rev` is 0 once the item's revision says nothing any more.
CREATE TABLE IF NOT EXISTS media_items (
    thread_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    rev INTEGER NOT NULL,
    count INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (thread_id, item_id)
);
CREATE INDEX IF NOT EXISTS media_items_by_seq ON media_items(thread_id, seq);
-- How many images and videos the thread has in all, and how many of them are videos.
CREATE TABLE IF NOT EXISTS media_totals (
    thread_id TEXT PRIMARY KEY,
    total INTEGER NOT NULL,
    videos INTEGER NOT NULL
);
";

const MEDIA_SWEPT: &str = "media_swept";

pub struct Cache {
    connection: Mutex<Connection>,
}

/// How much of a thread is read at a time: whole turns, until they come to this many items or
/// bytes. A thread of any length then costs what is looked at.
const PAGE_ITEMS: usize = 150;
const PAGE_BYTES: usize = 1 << 20;
/// As much as a page takes in a turn longer than a page, which it cuts.
const MOST_ITEMS: usize = 4 * PAGE_ITEMS;
const MOST_BYTES: usize = 4 * PAGE_BYTES;

/// Some turns of a thread, in order, and whether the thread has items before them.
#[derive(Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub earlier: bool,
}

/// Some turns of a thread, in order, and the stretch of `seq` they are all of, `from..to`.
pub struct Run {
    pub items: Vec<Item>,
    pub from: u64,
    pub to: u64,
}

/// The ranges of `seq` a thread's copy has every item of, in order and apart.
#[derive(Clone, PartialEq, Debug)]
pub struct Held(Vec<Range<u64>>);

impl Default for Held {
    fn default() -> Self {
        Self(std::iter::once(0..u64::MAX).collect())
    }
}

impl Held {
    pub fn new(ranges: Vec<Range<u64>>) -> Self {
        Self(merged(ranges))
    }

    pub fn contains(&self, seq: u64) -> bool {
        self.range_of(seq).is_some()
    }

    pub fn range_of(&self, seq: u64) -> Option<&Range<u64>> {
        self.0.iter().find(|range| range.contains(&seq))
    }

    /// The last item held below `seq`, which a page fetched for the gap before `seq` goes no
    /// further than.
    pub fn held_below(&self, seq: u64) -> Option<u64> {
        self.0.iter().rev().find(|range| range.end <= seq).map(|range| range.end - 1)
    }

    /// Where the first run held after `seq` starts.
    pub fn held_after(&self, seq: u64) -> Option<u64> {
        self.0.iter().find(|range| range.start > seq).map(|range| range.start)
    }

    /// The ranges not held between the items at `first` and `last`.
    pub fn gaps(&self, first: u64, last: u64) -> Vec<Range<u64>> {
        let ends = self.0.iter().map(|range| range.end);
        let starts = self.0.iter().skip(1).map(|range| range.start);
        ends.zip(starts).filter(|(end, start)| *end > first && *start <= last).map(|(end, start)| end..start).collect()
    }
}

/// The ranges in order, those that touch or overlap made one, the empty ones left out.
pub fn merged(ranges: impl IntoIterator<Item = Range<u64>>) -> Vec<Range<u64>> {
    let mut ranges: Vec<Range<u64>> = ranges.into_iter().filter(|range| !range.is_empty()).collect();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<u64>> = Vec::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// Whether the item at `seq` belongs in the copy: the stretch being copied, or what it holds.
pub fn copies(copy_from: Option<u64>, held: &Held, seq: u64) -> bool {
    copy_from.map_or_else(|| held.contains(seq), |from| seq >= from)
}

/// Whether the item is a tool call that started an agent, which the agents tab lists and keeps
/// up to date wherever it is in the thread.
pub fn starts_agent(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Tool { call } if call.agent.is_some())
}

pub struct CachedThread {
    pub thread: Thread,
    pub seen_at: Option<f64>,
}

impl Cache {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let connection = match Self::connect(path) {
            Ok(connection) => connection,
            // The cache only mirrors the servers, so a damaged one is thrown away.
            Err(_) => {
                let _ = std::fs::remove_file(path);
                Self::connect(path)?
            }
        };
        Ok(Self { connection: Mutex::new(connection) })
    }

    fn connect(path: &Path) -> rusqlite::Result<Connection> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        rename_hosts(&connection)?;
        connection.execute_batch(SCHEMA)?;
        add_activity(&connection)?;
        refresh_older_items(&connection)?;
        Ok(connection)
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn account(&self) -> Option<Me> {
        let text: Option<String> = self
            .connection()
            .query_row("SELECT value FROM kv WHERE key = 'account'", [], |row| row.get(0))
            .optional()
            .ok()?;
        serde_json::from_str(&text?).ok()
    }

    pub fn set_account(&self, me: &Me) {
        let text = serde_json::to_string(me).unwrap_or_default();
        let _ = self.connection().execute(
            "INSERT INTO kv (key, value) VALUES ('account', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [text],
        );
    }

    /// What the client last showed under `key`, like the usage, to show again at once.
    pub fn kept<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let text: Option<String> = self
            .connection()
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |row| row.get(0))
            .optional()
            .ok()?;
        serde_json::from_str(&text?).ok()
    }

    pub fn keep<T: Serialize>(&self, key: &str, value: &T) {
        let text = serde_json::to_string(value).unwrap_or_default();
        let _ = self.connection().execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, &text],
        );
    }

    pub fn forget(&self, key: &str) {
        let _ = self.connection().execute("DELETE FROM kv WHERE key = ?1", [key]);
    }

    /// Forgets everything, as signing out does.
    pub fn clear(&self) {
        let _ = self.connection().execute_batch(
            "DELETE FROM kv; DELETE FROM servers; DELETE FROM projects; DELETE FROM threads; DELETE FROM items;
             DELETE FROM held; DELETE FROM kept_places; DELETE FROM skills; DELETE FROM media_items; DELETE FROM media_totals;
             DELETE FROM highlights;",
        );
    }

    pub fn server_info(&self, server_id: &str) -> Option<ServerInfo> {
        let text: Option<String> = self
            .connection()
            .query_row("SELECT info FROM servers WHERE id = ?1", [server_id], |row| row.get(0))
            .optional()
            .ok()?;
        serde_json::from_str(&text?).ok()
    }

    pub fn set_server_info(&self, server_id: &str, info: &ServerInfo) {
        let text = serde_json::to_string(info).unwrap_or_default();
        let _ = self.connection().execute(
            "INSERT INTO servers (id, info) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET info = excluded.info",
            [server_id, &text],
        );
    }

    /// Forgets the server, and says which files only its threads showed.
    pub fn remove_server(&self, server_id: &str) -> Vec<String> {
        let connection = self.connection();
        let unshown = drop_items(&connection, "SELECT id FROM threads WHERE server_id = ?1", [server_id]);
        let _ = connection.execute("DELETE FROM threads WHERE server_id = ?1", [server_id]);
        let _ = connection.execute("DELETE FROM projects WHERE server_id = ?1", [server_id]);
        let _ = connection.execute("DELETE FROM skills WHERE server_id = ?1", [server_id]);
        let _ = connection.execute("DELETE FROM servers WHERE id = ?1", [server_id]);
        unshown
    }

    pub fn skills(&self, server_id: &str, project_id: &str) -> Option<Vec<AccountSkills>> {
        let select = "SELECT payload FROM skills WHERE server_id = ?1 AND project_id = ?2";
        let text: Option<String> =
            self.connection().query_row(select, [server_id, project_id], |row| row.get(0)).optional().ok()?;
        serde_json::from_str(&text?).ok()
    }

    /// The projects of the server whose skills are kept.
    pub fn projects_with_skills(&self, server_id: &str) -> Vec<String> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT project_id FROM skills WHERE server_id = ?1") else {
            return Vec::new();
        };
        let Ok(rows) = statement.query_map([server_id], |row| row.get(0)) else { return Vec::new() };
        rows.flatten().collect()
    }

    pub fn set_skills(&self, server_id: &str, project_id: &str, accounts: &[AccountSkills]) {
        let text = serde_json::to_string(accounts).unwrap_or_default();
        let _ = self.connection().execute(
            "INSERT INTO skills (server_id, project_id, payload) VALUES (?1, ?2, ?3)
             ON CONFLICT(server_id, project_id) DO UPDATE SET payload = excluded.payload",
            [server_id, project_id, &text],
        );
    }

    pub fn projects(&self, server_id: &str) -> Vec<Project> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT payload FROM projects WHERE server_id = ?1") else {
            return Vec::new();
        };
        let Ok(rows) = statement.query_map([server_id], |row| row.get::<_, String>(0)) else { return Vec::new() };
        let mut projects: Vec<Project> = rows.flatten().filter_map(|text| serde_json::from_str(&text).ok()).collect();
        projects.sort_by(|a, b| a.created_at.total_cmp(&b.created_at));
        projects
    }

    pub fn set_projects(&self, server_id: &str, projects: &[Project]) {
        let mut connection = self.connection();
        let Ok(transaction) = connection.transaction() else { return };
        let _ = transaction.execute("DELETE FROM projects WHERE server_id = ?1", [server_id]);
        for project in projects {
            let _ = transaction.execute(
                "INSERT INTO projects (server_id, id, payload) VALUES (?1, ?2, ?3)",
                params![server_id, project.id, serde_json::to_string(project).unwrap_or_default()],
            );
        }
        let _ = transaction.commit();
    }

    pub fn threads(&self, server_id: &str) -> Vec<CachedThread> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT payload, seen_at FROM threads WHERE server_id = ?1") else {
            return Vec::new();
        };
        let Ok(rows) = statement.query_map([server_id], |row| Ok((row.get::<_, String>(0)?, row.get(1)?))) else {
            return Vec::new();
        };
        let threads = rows.flatten().filter_map(|(text, seen_at)| {
            let thread: Thread = serde_json::from_str(&text).ok()?;
            Some(CachedThread { thread, seen_at })
        });
        threads.collect()
    }

    /// Replaces the server's threads with the list it sent, writing only what differs. Threads it
    /// no longer has are dropped, and the files only they showed are told.
    pub fn set_threads(&self, server_id: &str, threads: &[Thread]) -> Vec<String> {
        let mut connection = self.connection();
        let Ok(transaction) = connection.transaction() else { return Vec::new() };
        let mut kept = payloads(&transaction, server_id).unwrap_or_default();
        for thread in threads {
            if kept.remove(&thread.id) != serde_json::to_string(thread).ok() {
                let _ = upsert_thread(&transaction, server_id, thread);
            }
        }
        let mut unshown = Vec::new();
        if !kept.is_empty() {
            let gone = serde_json::to_string(&kept.keys().collect::<Vec<_>>()).unwrap_or_default();
            unshown = drop_items(&transaction, "SELECT value FROM json_each(?1)", [&gone]);
            let _ = transaction.execute(
                "DELETE FROM threads WHERE server_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
                [server_id, &gone],
            );
        }
        match transaction.commit() {
            Ok(()) => unshown,
            Err(_) => Vec::new(),
        }
    }

    pub fn upsert_thread(&self, server_id: &str, thread: &Thread) {
        let _ = upsert_thread(&self.connection(), server_id, thread);
    }

    /// Forgets the thread, and says which files only it showed.
    pub fn remove_thread(&self, thread_id: &str) -> Vec<String> {
        let connection = self.connection();
        let unshown = drop_items(&connection, "SELECT ?1", [thread_id]);
        let _ = connection.execute("DELETE FROM threads WHERE id = ?1", [thread_id]);
        unshown
    }

    pub fn seen_at(&self, thread_id: &str) -> Option<f64> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare_cached("SELECT seen_at FROM threads WHERE id = ?1") else {
            return None;
        };
        statement.query_row([thread_id], |row| row.get(0)).optional().ok().flatten().flatten()
    }

    /// When each thread was last looked at on this device.
    pub fn seen_all(&self) -> HashMap<String, f64> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT id, seen_at FROM threads WHERE seen_at IS NOT NULL") else {
            return HashMap::new();
        };
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?)));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    pub fn set_seen(&self, thread_id: &str, at: f64) {
        let _ = self.connection().execute("UPDATE threads SET seen_at = ?2 WHERE id = ?1", params![thread_id, at]);
    }

    pub fn activity(&self, thread_id: &str) -> Option<Activity> {
        let text: Option<String> = self
            .connection()
            .query_row("SELECT activity FROM threads WHERE id = ?1", [thread_id], |row| row.get(0))
            .optional()
            .ok()
            .flatten()
            .flatten();
        serde_json::from_str(&text?).ok()
    }

    pub fn set_activity(&self, thread_id: &str, activity: &Activity) {
        let text = serde_json::to_string(activity).unwrap_or_default();
        let _ = self.connection().execute("UPDATE threads SET activity = ?2 WHERE id = ?1", params![thread_id, text]);
    }

    pub fn synced_rev(&self, thread_id: &str) -> u64 {
        let rev: Option<i64> = self
            .connection()
            .query_row("SELECT synced_rev FROM threads WHERE id = ?1", [thread_id], |row| row.get(0))
            .optional()
            .ok()
            .flatten();
        rev.unwrap_or(0) as u64
    }

    /// The turns right before the item at `before`, or the thread's last ones, as far back as the
    /// copy has every item. `earlier` says there is more before them, here or on the server.
    pub fn page(&self, thread_id: &str, before: Option<u64>) -> Page {
        let before = before.unwrap_or(u64::MAX);
        let Some(last) = before.checked_sub(1) else { return Page::default() };
        let held = self.held(thread_id);
        let Some(range) = held.range_of(last) else { return Page { items: Vec::new(), earlier: true } };
        let mut page = self.read_page(thread_id, before, range.start);
        page.earlier |= range.start > 0;
        page
    }

    /// The turns right before the item at `before`, back no further than `floor`, in the run the
    /// copy holds. A thread far back is read a page at a time from where it is looked at.
    pub fn run_before(&self, thread_id: &str, before: u64, floor: u64) -> Run {
        let held = self.held(thread_id);
        let Some(range) = before.checked_sub(1).and_then(|last| held.range_of(last)) else {
            return Run { items: Vec::new(), from: before, to: before };
        };
        let from = range.start.max(floor);
        let page = self.read_page(thread_id, before, from);
        let from = match (page.earlier, page.items.first()) {
            (true, Some(first)) => first.seq,
            _ => from,
        };
        Run { items: page.items, from, to: before }
    }

    /// The turns from the item at `from` on, as far as `until` and the run the copy holds.
    pub fn run_after(&self, thread_id: &str, from: u64, until: u64) -> Run {
        let held = self.held(thread_id);
        let Some(range) = held.range_of(from) else { return Run { items: Vec::new(), from, to: from } };
        let until = until.min(range.end);
        let connection = self.connection();
        let query = "SELECT payload FROM items
                     WHERE thread_id = ?1 AND seq >= ?2 AND seq < ?3 AND json_extract(payload, '$.parent') IS NULL
                     ORDER BY seq";
        let Ok(mut statement) = connection.prepare(query) else { return Run { items: Vec::new(), from, to: from } };
        let rows = statement.query_map(params![thread_id, to_sql(from), to_sql(until)], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else { return Run { items: Vec::new(), from, to: from } };
        let (mut items, mut bytes, mut to) = (Vec::new(), 0, until);
        for text in rows.flatten() {
            let Ok(item) = serde_json::from_str::<Item>(&text) else { continue };
            let ends_turn = matches!(item.kind, ItemKind::TurnEnd { .. });
            bytes += text.len();
            let seq = item.seq;
            items.push(item);
            let full = items.len() >= PAGE_ITEMS || bytes >= PAGE_BYTES;
            if (full && ends_turn) || items.len() >= MOST_ITEMS || bytes >= MOST_BYTES {
                to = seq + 1;
                break;
            }
        }
        Run { items, from, to }
    }

    /// The thread's own items before `before` in the ranges the copy holds, the first first.
    pub fn held_before(&self, thread_id: &str, before: u64) -> Vec<Item> {
        let held = self.held(thread_id);
        let connection = self.connection();
        let query = "SELECT payload FROM items
                     WHERE thread_id = ?1 AND seq < ?2 AND json_extract(payload, '$.parent') IS NULL
                     ORDER BY seq";
        let Ok(mut statement) = connection.prepare(query) else { return Vec::new() };
        let rows = statement.query_map(params![thread_id, to_sql(before)], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|text| serde_json::from_str::<Item>(&text).ok())
            .filter(|item| held.contains(item.seq))
            .collect()
    }

    /// The turns before the item at `before` that the copy has, whether or not it has all of them:
    /// what can be read while the server can't be asked.
    pub fn any_page(&self, thread_id: &str, before: u64) -> Page {
        let mut page = self.read_page(thread_id, before, 0);
        page.earlier |= page.items.first().is_none_or(|first| first.seq > 0);
        page
    }

    fn read_page(&self, thread_id: &str, before: u64, from: u64) -> Page {
        let connection = self.connection();
        let query = "SELECT payload FROM items
                     WHERE thread_id = ?1 AND seq < ?2 AND seq >= ?3 AND json_extract(payload, '$.parent') IS NULL
                     ORDER BY seq DESC";
        let Ok(mut statement) = connection.prepare(query) else { return Page::default() };
        let rows = statement.query_map(params![thread_id, to_sql(before), to_sql(from)], |row| row.get::<_, String>(0));
        let Ok(rows) = rows else { return Page::default() };
        let mut page = Page::default();
        let mut bytes = 0;
        for text in rows.flatten() {
            let Ok(item) = serde_json::from_str::<Item>(&text) else { continue };
            // The item that ends a turn is where the turn after it starts.
            let full = page.items.len() >= PAGE_ITEMS || bytes >= PAGE_BYTES;
            let most = page.items.len() >= MOST_ITEMS || bytes >= MOST_BYTES;
            if (full && matches!(item.kind, ItemKind::TurnEnd { .. })) || most {
                page.earlier = true;
                break;
            }
            bytes += text.len();
            page.items.push(item);
        }
        page.items.reverse();
        page
    }

    /// Where the client left each thread, by the thread's id.
    pub fn places<T: DeserializeOwned>(&self) -> Vec<(String, T)> {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT thread_id, payload FROM kept_places") else {
            return Vec::new();
        };
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)));
        let Ok(rows) = rows else { return Vec::new() };
        rows.flatten().filter_map(|(thread_id, text)| Some((thread_id, serde_json::from_str(&text).ok()?))).collect()
    }

    /// Keeps where the client left the thread, or without a place, that it left it at the end.
    pub fn set_place<T: Serialize>(&self, thread_id: &str, place: Option<&T>) {
        let connection = self.connection();
        let _ = match place {
            Some(place) => connection.execute(
                "INSERT INTO kept_places (thread_id, payload) VALUES (?1, ?2)
                 ON CONFLICT(thread_id) DO UPDATE SET payload = excluded.payload",
                params![thread_id, serde_json::to_string(place).unwrap_or_default()],
            ),
            None => connection.execute("DELETE FROM kept_places WHERE thread_id = ?1", [thread_id]),
        };
    }

    /// Builds the indexes a cache from before them lacks, which reads all of its items once. It is
    /// done on the cache's own connection, so that no write waits on it and fails; a cache without
    /// them still works.
    pub fn add_item_indexes(&self) {
        if let Err(error) = self.connection().execute_batch(ITEM_INDEXES) {
            tracing::warn!("couldn't index the cache's items: {error}");
        }
    }

    /// What of the thread the copy has every item of.
    pub fn held(&self, thread_id: &str) -> Held {
        let connection = self.connection();
        let Ok(mut statement) = connection.prepare("SELECT start, end FROM held WHERE thread_id = ?1") else {
            return Held::default();
        };
        let rows = statement.query_map([thread_id], |row| Ok(from_sql(row.get(0)?)..from_sql(row.get(1)?)));
        let ranges: Vec<Range<u64>> = rows.map(|rows| rows.flatten().collect()).unwrap_or_default();
        if ranges.is_empty() { Held::default() } else { Held::new(ranges) }
    }

    /// Records that the copy now has every item in `range`.
    pub fn hold(&self, thread_id: &str, range: Range<u64>) {
        let held = self.held(thread_id);
        if held == Held::default() {
            return;
        }
        let mut ranges = held.0;
        ranges.push(range);
        self.set_held(thread_id, Held::new(ranges));
    }

    /// Starts the copy again from the thread's items from `from` on.
    pub fn start_copy(&self, thread_id: &str, from: u64) {
        self.set_held(thread_id, Held::new(std::iter::once(from..u64::MAX).collect()));
    }

    fn set_held(&self, thread_id: &str, held: Held) {
        let mut connection = self.connection();
        let Ok(transaction) = connection.transaction() else { return };
        let _ = transaction.execute("DELETE FROM held WHERE thread_id = ?1", [thread_id]);
        if held != Held::default() {
            for range in &held.0 {
                let _ = transaction.execute(
                    "INSERT INTO held (thread_id, start, end) VALUES (?1, ?2, ?3)",
                    params![thread_id, to_sql(range.start), to_sql(range.end)],
                );
            }
        }
        let _ = transaction.commit();
    }

    /// The tool calls of the thread that started an agent, in order.
    pub fn agents(&self, thread_id: &str) -> Vec<Item> {
        self.items_where(thread_id, "json_extract(payload, '$.call.agent') IS NOT NULL", None)
    }

    /// What the agent that the tool call `parent` started said and did, in order.
    pub fn agent_items(&self, thread_id: &str, parent: &str) -> Vec<Item> {
        self.items_where(thread_id, "json_extract(payload, '$.parent') = ?2", Some(parent))
    }

    /// The thread's own items, without what the agents its agent started said, in order.
    pub fn thread_items(&self, thread_id: &str) -> Vec<Item> {
        self.items_where(thread_id, "json_extract(payload, '$.parent') IS NULL", None)
    }

    /// The thread's items that show an image, a video or a file, without its agents'.
    pub fn items_with_media(&self, thread_id: &str) -> Vec<Item> {
        let condition = "instr(payload, '\"media\":[') > 0 AND json_extract(payload, '$.parent') IS NULL";
        self.items_where(thread_id, condition, None)
    }

    pub fn item(&self, thread_id: &str, id: &str) -> Option<Item> {
        self.items_where(thread_id, "id = ?2", Some(id)).pop()
    }

    fn items_where(&self, thread_id: &str, condition: &str, value: Option<&str>) -> Vec<Item> {
        let connection = self.connection();
        let query = format!("SELECT payload FROM items WHERE thread_id = ?1 AND {condition} ORDER BY seq");
        let Ok(mut statement) = connection.prepare(&query) else { return Vec::new() };
        let payload = |row: &rusqlite::Row| row.get::<_, String>(0);
        let rows = match value {
            Some(value) => statement.query_map(params![thread_id, value], payload),
            None => statement.query_map(params![thread_id], payload),
        };
        let Ok(rows) = rows else { return Vec::new() };
        rows.flatten().filter_map(|text| serde_json::from_str(&text).ok()).collect()
    }

    /// Stores the items and, in the same step, how far the copy is now complete. `synced_rev`
    /// is `None` while a catch-up is still arriving, because its items come in transcript order.
    pub fn save_items(&self, thread_id: &str, items: &[&Item], synced_rev: Option<u64>) {
        let mut connection = self.connection();
        let Ok(transaction) = connection.transaction() else { return };
        for item in items {
            let _ = transaction.execute(
                "INSERT INTO items (thread_id, id, seq, payload) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(thread_id, id) DO UPDATE SET seq = excluded.seq, payload = excluded.payload",
                params![thread_id, item.id, item.seq as i64, serde_json::to_string(item).unwrap_or_default()],
            );
        }
        if let Some(rev) = synced_rev {
            let _ =
                transaction.execute("UPDATE threads SET synced_rev = ?2 WHERE id = ?1", params![thread_id, rev as i64]);
        }
        let _ = transaction.commit();
    }

    pub fn clear_items(&self, thread_id: &str) {
        let connection = self.connection();
        let _ = connection.execute("DELETE FROM items WHERE thread_id = ?1", [thread_id]);
        let _ = connection.execute("DELETE FROM held WHERE thread_id = ?1", [thread_id]);
        let _ = connection.execute("UPDATE media_items SET rev = 0 WHERE thread_id = ?1", [thread_id]);
        let _ = connection.execute("UPDATE threads SET synced_rev = 0 WHERE id = ?1", [thread_id]);
    }

    /// The thread's latest highlights, as last kept.
    pub fn highlights(&self, thread_id: &str) -> Answer {
        let select = "SELECT payload FROM highlights WHERE thread_id = ?1";
        let kept: Option<String> =
            self.connection().query_row(select, [thread_id], |row| row.get(0)).optional().ok().flatten();
        kept.and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default()
    }

    pub fn keep_highlights(&self, thread_id: &str, latest: &Answer) {
        let _ = self.connection().execute(
            "INSERT OR REPLACE INTO highlights (thread_id, payload) VALUES (?1, ?2)",
            params![thread_id, serde_json::to_string(latest).unwrap_or_default()],
        );
    }

    /// The thread's newest `count` images and videos, as last kept.
    pub fn newest_media(&self, thread_id: &str, count: usize) -> Option<Kept> {
        let (total, videos) = self.media_totals(thread_id)?;
        let items = self.media_before(thread_id, u64::MAX, count);
        let older = total.saturating_sub(media_in(&items));
        Some(Kept { items, older, newer: 0, videos }).filter(|kept| total == 0 || !kept.items.is_empty())
    }

    /// The `count` kept images and videos on either side of the item, when it is kept.
    pub fn media_around(&self, thread_id: &str, item_id: &str, count: usize) -> Option<Kept> {
        let (total, videos) = self.media_totals(thread_id)?;
        let select = "SELECT seq FROM media_items WHERE thread_id = ?1 AND item_id = ?2";
        let seq: Option<i64> =
            self.connection().query_row(select, [thread_id, item_id], |row| row.get(0)).optional().ok()?;
        let seq = from_sql(seq?);
        let mut items = self.media_before(thread_id, seq, count);
        items.extend(self.media_rows(thread_id, "seq >= ?2 ORDER BY seq", seq, count + 1));
        let newest = items.last()?.seq;
        let select = "SELECT COALESCE(SUM(count), 0) FROM media_items WHERE thread_id = ?1 AND seq > ?2";
        let newer: i64 =
            self.connection().query_row(select, params![thread_id, to_sql(newest)], |row| row.get(0)).ok()?;
        let newer = newer as usize;
        let older = total.saturating_sub(media_in(&items) + newer);
        Some(Kept { items, older, newer, videos })
    }

    /// The kept images and videos of the items before `seq`, the oldest first, up to the item that
    /// makes them `count`.
    pub fn media_before(&self, thread_id: &str, seq: u64, count: usize) -> Vec<Showing> {
        let mut items = self.media_rows(thread_id, "seq < ?2 ORDER BY seq DESC", seq, count);
        items.reverse();
        items
    }

    fn media_rows(&self, thread_id: &str, condition: &str, seq: u64, count: usize) -> Vec<Showing> {
        let connection = self.connection();
        let query = format!("SELECT item_id, seq, rev, payload FROM media_items WHERE thread_id = ?1 AND {condition}");
        let Ok(mut statement) = connection.prepare_cached(&query) else { return Vec::new() };
        let Ok(mut rows) = statement.query(params![thread_id, to_sql(seq)]) else { return Vec::new() };
        let mut items = Vec::new();
        let mut taken = 0;
        while let (true, Ok(Some(row))) = (taken < count, rows.next()) {
            let Ok(showing) = media_row(row) else { return Vec::new() };
            taken += showing.media.len();
            items.push(showing);
        }
        items
    }

    fn media_totals(&self, thread_id: &str) -> Option<(usize, usize)> {
        let select = "SELECT total, videos FROM media_totals WHERE thread_id = ?1";
        let row = |row: &rusqlite::Row| Ok((row.get::<_, i64>(0)? as usize, row.get::<_, i64>(1)? as usize));
        self.connection().query_row(select, [thread_id], row).optional().ok()?
    }

    pub fn keep_media(&self, thread_id: &str, unkept: &Unkept) {
        let mut connection = self.connection();
        let Ok(transaction) = connection.transaction() else { return };
        for range in &unkept.outdated {
            let _ = transaction.execute(
                "DELETE FROM media_items WHERE thread_id = ?1 AND seq BETWEEN ?2 AND ?3",
                params![thread_id, to_sql(*range.start()), to_sql(*range.end())],
            );
        }
        for showing in &unkept.items {
            let payload = serde_json::to_string(&showing.media).unwrap_or_default();
            let _ = transaction.execute(
                "INSERT OR REPLACE INTO media_items (thread_id, item_id, seq, rev, count, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    thread_id,
                    showing.item,
                    to_sql(showing.seq),
                    showing.rev as i64,
                    showing.media.len() as i64,
                    payload
                ],
            );
        }
        let _ = transaction.execute(
            "INSERT OR REPLACE INTO media_totals (thread_id, total, videos) VALUES (?1, ?2, ?3)",
            params![thread_id, unkept.total as i64, unkept.videos as i64],
        );
        let _ = transaction.commit();
    }
}

fn media_in(items: &[Showing]) -> usize {
    items.iter().map(|showing| showing.media.len()).sum()
}

fn media_row(row: &rusqlite::Row) -> anyhow::Result<Showing> {
    let payload: String = row.get(3)?;
    Ok(Showing {
        item: row.get(0)?,
        seq: from_sql(row.get(1)?),
        rev: row.get::<_, i64>(2)? as u64,
        media: serde_json::from_str(&payload)?,
    })
}

/// A `seq` as SQLite keeps it: the end of what goes on is its largest integer.
fn to_sql(seq: u64) -> i64 {
    seq.min(i64::MAX as u64) as i64
}

fn from_sql(seq: i64) -> u64 {
    if seq == i64::MAX { u64::MAX } else { seq as u64 }
}

/// Raised when copies an older client kept may have missed changes, so that clients read their
/// threads again. 1: the calls that started agents before the stretch a copy holds.
const COPY_REPAIRS: u32 = 1;

/// Has every thread read again from the start the next time it opens or works, when its items were
/// kept in an older shape, which lost what that shape didn't have, or by a client that missed
/// changes. They show as they were meanwhile.
fn refresh_older_items(connection: &Connection) -> rusqlite::Result<()> {
    let format = format!("{ITEMS_FORMAT}.{COPY_REPAIRS}");
    let kept: Option<String> =
        connection.query_row("SELECT value FROM kv WHERE key = 'items_format'", [], |row| row.get(0)).optional()?;
    if kept.as_deref() == Some(format.as_str()) {
        return Ok(());
    }
    connection.execute("UPDATE threads SET synced_rev = 0", [])?;
    connection.execute(
        "INSERT INTO kv (key, value) VALUES ('items_format', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [format],
    )?;
    Ok(())
}

/// Finds a thread's own items, the calls that started agents and what each agent did without
/// reading every item the thread ever had.
const ITEM_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS items_of_threads ON items(thread_id, seq) WHERE json_extract(payload, '$.parent') IS NULL;
CREATE INDEX IF NOT EXISTS items_starting_agents ON items(thread_id, seq)
    WHERE json_extract(payload, '$.call.agent') IS NOT NULL;
CREATE INDEX IF NOT EXISTS items_by_parent ON items(thread_id, json_extract(payload, '$.parent'), seq)
    WHERE json_extract(payload, '$.parent') IS NOT NULL;
";

/// Runs `sweep` with the files the cached items show, once per cache: before a thread that went
/// took its files with it, they stayed.
pub fn sweep_media_once(path: &Path, sweep: impl FnOnce(&HashSet<String>)) -> rusqlite::Result<()> {
    let connection = Connection::open(path)?;
    let swept: bool =
        connection.query_row("SELECT EXISTS (SELECT 1 FROM kv WHERE key = ?1)", [MEDIA_SWEPT], |row| row.get(0))?;
    if swept {
        return Ok(());
    }
    sweep(&shown_media(&connection, "1", []));
    connection.execute("INSERT OR REPLACE INTO kv (key, value) VALUES (?1, 'true')", [MEDIA_SWEPT])?;
    Ok(())
}

/// Deletes the items of the threads `threads` selects, and says which files no other thread's
/// items show.
fn drop_items<P: Params + Clone>(connection: &Connection, threads: &str, parameters: P) -> Vec<String> {
    let dropped = shown_media(connection, &format!("thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM held WHERE thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM kept_places WHERE thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM highlights WHERE thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM media_items WHERE thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM media_totals WHERE thread_id IN ({threads})"), parameters.clone());
    let _ = connection.execute(&format!("DELETE FROM items WHERE thread_id IN ({threads})"), parameters);
    if dropped.is_empty() {
        return Vec::new();
    }
    let left = shown_media(connection, "1", []);
    dropped.difference(&left).cloned().collect()
}

/// The ids and posters of the files the items `filter` selects show.
fn shown_media<P: Params>(connection: &Connection, filter: &str, parameters: P) -> HashSet<String> {
    let query = format!(
        "SELECT json_extract(m.value, '$.id'), json_extract(m.value, '$.poster')
         FROM items, json_each(items.payload, '$.media') AS m
         WHERE instr(items.payload, '\"media\":[') > 0 AND {filter}"
    );
    let Ok(mut statement) = connection.prepare(&query) else { return HashSet::new() };
    let Ok(rows) = statement.query_map(parameters, |row| Ok([row.get::<_, Option<String>>(0)?, row.get(1)?])) else {
        return HashSet::new();
    };
    rows.flatten().flatten().flatten().collect()
}

fn payloads(connection: &Connection, server_id: &str) -> rusqlite::Result<HashMap<String, String>> {
    let mut statement = connection.prepare("SELECT id, payload FROM threads WHERE server_id = ?1")?;
    statement.query_map([server_id], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
}

fn upsert_thread(connection: &Connection, server_id: &str, thread: &Thread) -> rusqlite::Result<usize> {
    connection.execute(
        "INSERT INTO threads (server_id, id, payload) VALUES (?1, ?2, ?3)
         ON CONFLICT(server_id, id) DO UPDATE SET payload = excluded.payload",
        params![server_id, thread.id, serde_json::to_string(thread).unwrap_or_default()],
    )
}

/// A cache written by 0.1.6 or older calls a server a host.
fn rename_hosts(connection: &Connection) -> rusqlite::Result<()> {
    let old: Option<i64> =
        connection.query_row("SELECT 1 FROM sqlite_master WHERE name = 'hosts'", [], |row| row.get(0)).optional()?;
    if old.is_none() {
        return Ok(());
    }
    connection.execute_batch(
        "BEGIN;
         ALTER TABLE hosts RENAME TO servers;
         ALTER TABLE projects RENAME COLUMN host_id TO server_id;
         ALTER TABLE threads RENAME COLUMN host_id TO server_id;
         COMMIT;",
    )
}

/// A cache written by 0.1.8 or older has no activity column.
fn add_activity(connection: &Connection) -> rusqlite::Result<()> {
    let present: Option<i64> = connection
        .query_row("SELECT 1 FROM pragma_table_info('threads') WHERE name = 'activity'", [], |row| row.get(0))
        .optional()?;
    if present.is_some() {
        return Ok(());
    }
    connection.execute("ALTER TABLE threads ADD COLUMN activity TEXT", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Actor;

    use super::*;

    #[test]
    fn a_cache_written_before_servers_were_renamed_keeps_what_it_held() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let info =
            r#"{"version": "0.1.6", "protocol": 1, "hostname": "box", "home": "/root", "agents": [], "models": []}"#;
        let project = r#"{"id": "p", "path": "/srv", "name": "srv", "branch": null, "created_at": 1.0}"#;
        let thread = r#"{"id": "t", "title": "T", "project_id": "p", "cwd": "/srv", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 2.0, "done_at": null,
            "undone_at": null, "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 3}"#;
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE hosts (id TEXT PRIMARY KEY, info TEXT NOT NULL);
             CREATE TABLE projects (host_id TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL);
             CREATE TABLE threads (host_id TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL, seen_at REAL,
                 synced_rev INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (host_id, id));",
        )
        .unwrap();
        old.execute("INSERT INTO hosts (id, info) VALUES ('h', ?1)", [info]).unwrap();
        old.execute("INSERT INTO projects (host_id, id, payload) VALUES ('h', 'p', ?1)", [project]).unwrap();
        old.execute("INSERT INTO threads (host_id, id, payload, seen_at) VALUES ('h', 't', ?1, 5.0)", [thread])
            .unwrap();
        drop(old);

        let cache = Cache::open(&path).unwrap();

        assert_eq!(cache.server_info("h").map(|info| info.hostname), Some("box".to_string()));
        assert_eq!(cache.projects("h").iter().map(|project| project.id.as_str()).collect::<Vec<_>>(), ["p"]);
        let threads = cache.threads("h");
        assert_eq!(
            threads.iter().map(|cached| (cached.thread.id.as_str(), cached.seen_at)).collect::<Vec<_>>(),
            [("t", Some(5.0))]
        );
        assert_eq!(cache.activity("t"), None);
    }

    #[test]
    fn places_kept_right_above_a_threads_end_go_once_and_new_ones_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE places (thread_id TEXT PRIMARY KEY, payload TEXT NOT NULL);
             INSERT INTO places VALUES ('t', '1');",
        )
        .unwrap();
        drop(old);

        let cache = Cache::open(&path).unwrap();
        assert_eq!(cache.places::<u64>(), []);
        cache.set_place("t", Some(&2));
        drop(cache);

        assert_eq!(Cache::open(&path).unwrap().places::<u64>(), [("t".to_string(), 2)]);
    }

    #[test]
    fn what_is_kept_is_there_after_reopening_until_signing_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        Cache::open(&path).unwrap().keep("limits:h", &(5.0, vec!["claude"]));

        let cache = Cache::open(&path).unwrap();

        assert_eq!(cache.kept::<(f64, Vec<String>)>("limits:h"), Some((5.0, vec!["claude".to_string()])));
        cache.clear();
        assert_eq!(cache.kept::<(f64, Vec<String>)>("limits:h"), None);
    }

    #[test]
    fn threads_kept_in_an_older_shape_are_read_again_once_and_show_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let thread: Thread = serde_json::from_str(
            r#"{"id": "t", "title": "T", "project_id": "p", "cwd": "/srv", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 2.0, "running": false,
            "needs_approval": false, "turn_ended_at": null, "rev": 5}"#,
        )
        .unwrap();
        let item: Item = serde_json::from_str(
            r#"{"id": "u", "seq": 1, "rev": 5, "created_at": 1.0, "type": "user", "text": "Hi", "attachments": []}"#,
        )
        .unwrap();
        let cache = Cache::open(&path).unwrap();
        cache.set_threads("s", std::slice::from_ref(&thread));
        cache.save_items("t", &[&item], Some(5));
        drop(cache);
        assert_eq!(Cache::open(&path).unwrap().synced_rev("t"), 5);

        let older = Connection::open(&path).unwrap();
        older.execute("UPDATE kv SET value = '0' WHERE key = 'items_format'", []).unwrap();
        drop(older);
        let cache = Cache::open(&path).unwrap();

        assert_eq!((cache.synced_rev("t"), cache.page("t", None).items), (0, vec![item]));
        cache.save_items("t", &[], Some(5));
        drop(cache);
        assert_eq!(Cache::open(&path).unwrap().synced_rev("t"), 5);
    }

    fn thread_showing(cache: &Cache, server_id: &str, id: &str, media: &[&str]) -> Thread {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": id, "title": "T", "project_id": "p", "cwd": "/srv", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 2.0, "running": false,
            "needs_approval": false, "turn_ended_at": null, "rev": 1
        }))
        .unwrap();
        let media: Vec<_> = media
            .iter()
            .map(|file| serde_json::json!({ "id": file, "src": file, "video": false, "size": 1, "poster": "poster.png" }))
            .collect();
        let item: Item = serde_json::from_value(serde_json::json!({
            "id": "a", "seq": 1, "rev": 1, "created_at": 1.0, "type": "assistant", "text": "Look", "media": media
        }))
        .unwrap();
        cache.upsert_thread(server_id, &thread);
        cache.save_items(id, &[&item], Some(1));
        thread
    }

    fn sorted(mut files: Vec<String>) -> Vec<String> {
        files.sort();
        files
    }

    #[test]
    fn a_thread_that_goes_says_which_files_no_other_thread_shows() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let kept = thread_showing(&cache, "s", "kept", &["shared.png"]);
        thread_showing(&cache, "s", "listed", &["listed.png", "shared.png"]);
        thread_showing(&cache, "s", "deleted", &["deleted.png"]);
        thread_showing(&cache, "removed", "elsewhere", &["elsewhere.png"]);

        assert_eq!(cache.remove_thread("deleted"), ["deleted.png"]);
        assert_eq!(cache.set_threads("s", &[kept]), ["listed.png"]);
        assert_eq!(sorted(cache.remove_server("removed")), ["elsewhere.png"]);
        assert_eq!(sorted(cache.remove_server("s")), ["poster.png", "shared.png"]);
    }

    #[test]
    fn the_items_with_media_are_those_of_the_thread_that_show_some_without_its_agents() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let item = |id: &str, seq: u64, extra: serde_json::Value| -> Item {
            let mut payload = serde_json::json!({ "id": id, "seq": seq, "rev": 1, "created_at": 1.0, "type": "assistant", "text": "Look" });
            payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(payload).unwrap()
        };
        let media = serde_json::json!([{ "id": "a.png", "src": "a.png", "video": false, "size": 1 }]);
        let shown = item("shown", 1, serde_json::json!({ "media": media }));
        let plain = item("plain", 2, serde_json::json!({}));
        let agents = item("agents", 3, serde_json::json!({ "media": media, "parent": "call" }));
        cache.save_items("t", &[&shown, &plain, &agents], Some(1));

        assert_eq!(cache.items_with_media("t"), [shown]);
    }

    #[test]
    fn the_files_no_thread_shows_are_swept_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        thread_showing(&Cache::open(&path).unwrap(), "s", "t", &["shown.png"]);

        let mut swept = Vec::new();
        sweep_media_once(&path, |shown| swept.push(shown.clone())).unwrap();
        sweep_media_once(&path, |shown| swept.push(shown.clone())).unwrap();

        let shown = HashSet::from(["shown.png", "poster.png"].map(String::from));
        assert_eq!(swept, [shown]);
    }

    #[test]
    fn a_thread_keeps_what_its_agent_was_doing() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let mut thread: Thread = serde_json::from_str(
            r#"{"id": "t", "title": "T", "project_id": "p", "cwd": "/srv", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 2.0, "done_at": null,
            "undone_at": null, "running": false, "monitoring": true, "needs_approval": false, "turn_ended_at": null,
            "rev": 3}"#,
        )
        .unwrap();
        cache.set_threads("s", std::slice::from_ref(&thread));
        let activity = Activity { monitoring: true, started_at: Some(2.0), ..Activity::default() };
        cache.set_activity("t", &activity);

        assert!(cache.threads("s")[0].thread.monitoring);
        assert_eq!(cache.activity("t"), Some(activity.clone()));

        // The list replacing the thread keeps the activity; a change to the thread does too.
        thread.title = "Renamed".into();
        cache.set_threads("s", std::slice::from_ref(&thread));
        cache.upsert_thread("s", &thread);
        assert_eq!(cache.activity("t"), Some(activity));
    }

    #[test]
    fn what_an_agent_did_is_kept_apart_from_the_thread_and_found_by_the_call_that_started_it() {
        use motile_protocol::wire::{Subagent, ToolCall, ToolStatus};

        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let agent = Subagent {
            kind: None,
            status: ToolStatus::Running,
            progress: None,
            result: None,
            tokens: None,
            tool_uses: None,
            duration_ms: None,
            cost_usd: None,
            workflow: None,
            runs_on: None,
            waits: None,
            stopped: false,
            limited: false,
        };
        let call = |id: &str, agent| ToolCall {
            id: id.into(),
            name: "Agent".into(),
            input: "{}".into(),
            output: None,
            status: ToolStatus::Running,
            agent,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        };
        let item = |id: &str, seq, parent: Option<&str>, kind| Item {
            id: id.into(),
            seq,
            rev: seq + 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: parent.map(String::from),
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind,
        };
        let items = [
            item(
                "u",
                0,
                None,
                ItemKind::User {
                    text: "Go".into(),
                    attachments: Vec::new(),
                    skills: Vec::new(),
                    context: None,
                    programs: Vec::new(),
                    by: Actor::Unknown,
                    side_chats: Vec::new(),
                },
            ),
            item("a", 1, None, ItemKind::Tool { call: call("a", Some(agent)) }),
            item("r", 2, Some("a"), ItemKind::Tool { call: call("r", None) }),
            item("s", 3, Some("a"), ItemKind::Assistant { text: "Found it".into() }),
        ];
        cache.save_items("t", &items.iter().collect::<Vec<_>>(), None);
        let ids = |items: Vec<Item>| items.into_iter().map(|item| item.id).collect::<Vec<_>>();

        assert_eq!(ids(cache.page("t", None).items), ["u", "a"]);
        assert_eq!(ids(cache.agents("t")), ["a"]);
        assert_eq!(ids(cache.agent_items("t", "a")), ["r", "s"]);
        assert_eq!(ids(cache.agent_items("t", "r")), Vec::<String>::new());
    }

    #[test]
    fn a_programs_state_and_what_a_message_sent_are_kept() {
        use motile_protocol::wire::ProgramState;
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let item = |id: &str, seq, kind| Item {
            id: id.into(),
            seq,
            rev: seq + 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind,
        };
        let mut reply = item("a", 0, ItemKind::Assistant { text: "```openui-lang\n```".into() });
        reply.ui.insert(1, json!({ "$days": "30" }));
        let state = ProgramState { item_id: "a".into(), block: 1, state: json!({ "$days": "30" }) };
        let context = Some(json!(["User clicked: Go", {}]));
        let message = ItemKind::User {
            text: "Go".into(),
            attachments: Vec::new(),
            skills: Vec::new(),
            context,
            programs: vec![state],
            by: Actor::Unknown,
            side_chats: Vec::new(),
        };
        let message = item("u", 1, message);

        cache.save_items("t", &[&reply, &message], None);

        assert_eq!(cache.page("t", None).items, [reply, message]);
    }

    #[test]
    fn a_thread_is_read_a_few_whole_turns_at_a_time() {
        use motile_protocol::wire::TurnSummary;

        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        // Three turns of a message, 99 replies and an end.
        let item = |seq: u64| {
            let kind = match seq % 101 {
                0 => ItemKind::User {
                    text: "Go on".into(),
                    attachments: Vec::new(),
                    skills: Vec::new(),
                    context: None,
                    programs: Vec::new(),
                    by: Actor::Unknown,
                    side_chats: Vec::new(),
                },
                100 => ItemKind::TurnEnd { summary: TurnSummary::default() },
                _ => ItemKind::Assistant { text: "Done".into() },
            };
            Item {
                id: seq.to_string(),
                seq,
                rev: seq + 1,
                created_at: 0.0,
                media: Vec::new(),
                files: Vec::new(),
                parent: None,
                actor: Default::default(),
                ui: Default::default(),
                highlights: Vec::new(),
                kind,
            }
        };
        let items: Vec<Item> = (0..303).map(item).collect();
        cache.save_items("t", &items.iter().collect::<Vec<_>>(), None);
        let seqs = |page: &Page| (page.items.first().map(|item| item.seq), page.items.last().map(|item| item.seq));

        let last = cache.page("t", None);
        assert_eq!((seqs(&last), last.earlier), ((Some(101), Some(302)), true));

        let first = cache.page("t", Some(101));
        assert_eq!((seqs(&first), first.earlier), ((Some(0), Some(100)), false));
    }

    #[test]
    fn a_copy_that_starts_at_the_end_reads_back_to_its_start_and_then_says_the_server_has_more() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let item = |seq: u64| Item {
            id: seq.to_string(),
            seq,
            rev: seq + 1,
            created_at: 0.0,
            media: Vec::new(),
            files: Vec::new(),
            parent: None,
            actor: Default::default(),
            ui: Default::default(),
            highlights: Vec::new(),
            kind: ItemKind::Assistant { text: "Done".into() },
        };
        let items: Vec<Item> = [0, 1, 2, 3, 8, 9].into_iter().map(item).collect();
        cache.save_items("t", &items.iter().collect::<Vec<_>>(), None);
        let seqs = |page: Page| (page.items.iter().map(|item| item.seq).collect::<Vec<_>>(), page.earlier);

        // A copy made whole, before threads came in pages, has whatever it has.
        assert_eq!(seqs(cache.page("t", None)), (vec![0, 1, 2, 3, 8, 9], false));

        cache.start_copy("t", 8);
        assert_eq!(seqs(cache.page("t", None)), (vec![8, 9], true));
        assert_eq!(seqs(cache.page("t", Some(8))), (vec![], true));
        assert_eq!(seqs(cache.any_page("t", 8)), (vec![0, 1, 2, 3], false));

        cache.hold("t", 2..4);
        let held = cache.held("t");
        assert_eq!(
            (held.gaps(2, 9), held.held_below(8), held.contains(5)),
            (std::iter::once(4..8).collect(), Some(3), false)
        );
        assert_eq!(seqs(cache.page("t", Some(4))), (vec![2, 3], true));

        cache.hold("t", 0..8);
        assert_eq!(seqs(cache.page("t", None)), (vec![0, 1, 2, 3, 8, 9], false));
        assert_eq!(cache.held("t"), Held::default());
    }

    #[test]
    fn keeps_a_stretch_of_a_threads_media_and_gives_it_back_in_pages() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(&dir.path().join("cache.sqlite")).unwrap();
        let showing = |seq: u64| {
            let media = serde_json::json!([{
                "id": format!("m{seq}/f"), "media": "f", "row": "r", "item": format!("m{seq}"),
                "name": "f.png", "size": 1, "at": 1.0,
            }]);
            let media = serde_json::from_value(media).unwrap();
            Showing { item: format!("m{seq}"), seq, rev: 7, media }
        };
        let seqs = |items: &[Showing]| items.iter().map(|showing| showing.seq).collect::<Vec<_>>();
        assert!(cache.newest_media("t", 2).is_none());

        let items = (10..20).map(showing).collect();
        cache.keep_media(
            "t",
            &Unkept { outdated: std::iter::once(0..=u64::MAX).collect(), items, total: 20, videos: 3 },
        );

        let newest = cache.newest_media("t", 2).unwrap();
        assert_eq!((seqs(&newest.items), newest.older, newest.newer, newest.videos), (vec![18, 19], 18, 0, 3));
        assert_eq!(seqs(&cache.media_before("t", 12, 5)), [10, 11]);
        let around = cache.media_around("t", "m15", 2).unwrap();
        assert_eq!((seqs(&around.items), around.older, around.newer), (vec![13, 14, 15, 16, 17], 13, 2));
        assert!(cache.media_around("t", "m3", 2).is_none());

        cache.keep_media(
            "t",
            &Unkept { outdated: std::iter::once(0..=14).collect(), items: vec![showing(14)], total: 16, videos: 3 },
        );
        assert_eq!(seqs(&cache.media_before("t", 16, 9)), [14, 15]);
        cache.clear_items("t");
        assert_eq!(cache.media_before("t", 16, 1)[0].rev, 0);
        cache.remove_thread("t");
        assert!(cache.newest_media("t", 2).is_none());
    }
}
