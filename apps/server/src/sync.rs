//! The server's change log and its copies of the account's other servers' logs, which the clients
//! carry between servers. A batch of a log holds every row written after one change and up to
//! another; a copy keeps each row with the change its origin gave it, so a copy can be passed on.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use motile_protocol::wire::{
    Agent, ChangeBatch, ChangeSet, CopiedBot, CopiedChat, CopiedGroup, CopiedMemoryVersion, CopyDeletion, Item, Logged,
    LoggedItem, OriginWatermark, Project, Removal, RemovalKind, Routine, Thread, Tombstone, TombstoneKind, UsageRecord,
    Watermark,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};

use crate::activity::{
    ACTION_COLUMNS, CLIENT_COLUMNS, ENGAGED_COLUMNS, TURN_COLUMNS, action_record, action_values, client_record,
    client_values, engaged_record, engaged_values, placeholders, turn_record, turn_values,
};

use crate::ask::index::{self, Source};
use crate::bot_memory::KEPT as KEPT_MEMORY;
use crate::bots::bots_where;
use crate::groups::groups_where;
use crate::hub::file_name;
use crate::pages::copied_pages;
use crate::routines::routines_where;
use crate::store::{Store, as_text, from_text, threads_where, tokens_at};

/// How many rows of each kind a batch holds at most.
const BATCH_ROWS: usize = 2000;
/// How much JSON a batch holds, about, before it is compressed.
const BATCH_BYTES: usize = 4 * 1024 * 1024;
const COMPRESSION_LEVEL: i32 = 3;
const TRANSCRIPT_PIECE: usize = 200;

/// The rows of one kind after a change, and whether there were more than a batch holds.
struct Rows<T> {
    rows: Vec<(u64, T)>,
    full: bool,
}

impl<T> Rows<T> {
    fn last(&self) -> Option<u64> {
        self.full.then(|| self.rows.last().map(|(change, _)| *change)).flatten()
    }

    fn up_to(self, cut: u64) -> Vec<(u64, T)> {
        self.rows.into_iter().filter(|(change, _)| *change <= cut).collect()
    }
}

/// Reads rows of `(change, payload)` until a batch is full.
fn read_rows<T, P: rusqlite::Params>(
    connection: &Connection,
    sql: &str,
    parameters: P,
    mut decode: impl FnMut(&rusqlite::Row) -> rusqlite::Result<Option<(T, usize)>>,
) -> rusqlite::Result<Rows<T>> {
    let mut statement = connection.prepare(sql)?;
    let mut found = statement.query(parameters)?;
    let (mut rows, mut bytes) = (Vec::new(), 0);
    while let Some(row) = found.next()? {
        if rows.len() >= BATCH_ROWS || bytes >= BATCH_BYTES {
            return Ok(Rows { rows, full: true });
        }
        let change = row.get::<_, i64>(0)? as u64;
        let Some((value, size)) = decode(row)? else { continue };
        bytes += size;
        rows.push((change, value));
    }
    Ok(Rows { rows, full: false })
}

/// Rows read with their changes, after the most a batch holds.
fn rows_of<T>(found: Vec<(T, u64)>) -> Rows<T> {
    let full = found.len() > BATCH_ROWS;
    let rows = found.into_iter().take(BATCH_ROWS).map(|(value, change)| (change, value)).collect();
    Rows { rows, full }
}

fn json<T: serde::de::DeserializeOwned>(row: &rusqlite::Row, index: usize) -> rusqlite::Result<Option<(T, usize)>> {
    let payload: String = row.get(index)?;
    Ok(serde_json::from_str(&payload).ok().map(|value| (value, payload.len())))
}

/// A project as a copy shows it: no git and no icon, which only its own server can read, but the
/// repository it was cloned from, so that another server's clone of it is known as the same.
fn copied_project(id: String, path: String, created_at: f64, setup: Option<String>) -> Project {
    Project {
        origin: crate::git::origin_of(&path),
        id,
        name: file_name(&path).to_string(),
        path,
        branch: None,
        git: None,
        icon: None,
        worktrees: Vec::new(),
        setup,
        no_project: false,
        created_at,
        voice_words: Vec::new(),
    }
}

fn kind_text(kind: TombstoneKind) -> &'static str {
    match kind {
        TombstoneKind::Project => "project",
        TombstoneKind::Thread => "thread",
    }
}

fn removal_text(kind: RemovalKind) -> Option<&'static str> {
    match kind {
        RemovalKind::Bot => Some("bot"),
        RemovalKind::Group => Some("group"),
        RemovalKind::Unknown => None,
    }
}

fn removal_of(text: &str) -> RemovalKind {
    match text {
        "bot" => RemovalKind::Bot,
        "group" => RemovalKind::Group,
        _ => RemovalKind::Unknown,
    }
}

/// The kinds of `tombstones` an older server reads; the others are `removed`.
const TOMBSTONE_KINDS: &str = "kind IN ('project', 'thread')";
const REMOVAL_KINDS: &str = "kind IN ('bot', 'group')";

/// The bots logged after `at`, each with its routines and pages.
fn changed_bots(connection: &Connection, at: i64, limit: i64) -> rusqlite::Result<Rows<CopiedBot>> {
    let found = bots_where(connection, "change > ?1", "ORDER BY change LIMIT ?2", params![at, limit])?;
    let mut bots = Vec::with_capacity(found.len());
    for (bot, change) in found {
        let routines = routines_where(connection, "bot_id = ?1", [&bot.id])?
            .into_iter()
            .map(|record| Routine { next_run_at: None, checked: None, ..record.routine })
            .collect();
        let copied = CopiedBot {
            routines,
            pages: copied_pages(connection, &bot.id)?,
            id: bot.id,
            chat_id: bot.chat_id,
            name: bot.name,
            description: bot.description,
            face: bot.face,
            time_zone: bot.time_zone,
            asleep_at: bot.asleep_at,
            woke_at: bot.woke_at,
            muted: bot.muted,
            created_at: bot.created_at,
            updated_at: bot.updated_at,
        };
        bots.push((copied, change));
    }
    Ok(rows_of(bots))
}

fn changed_groups(connection: &Connection, at: i64, limit: i64) -> rusqlite::Result<Rows<CopiedGroup>> {
    let found = groups_where(connection, "change > ?1", "ORDER BY change LIMIT ?2", params![at, limit])?;
    let groups = found.into_iter().map(|(group, change)| {
        let copied = CopiedGroup {
            id: group.id,
            chat_id: group.chat_id,
            title: group.title,
            members: group.members,
            asleep_at: group.asleep_at,
            woke_at: group.woke_at,
            muted: group.muted,
            created_at: group.created_at,
            updated_at: group.updated_at,
        };
        (copied, change)
    });
    Ok(rows_of(groups.collect()))
}

fn memory_version(row: &rusqlite::Row) -> rusqlite::Result<Option<(CopiedMemoryVersion, usize)>> {
    let version = CopiedMemoryVersion {
        id: row.get(1)?,
        bot_id: row.get(2)?,
        path: row.get(3)?,
        text: row.get(4)?,
        added: row.get(5)?,
        removed: row.get(6)?,
        by: row.get(7)?,
        saved_at: row.get(8)?,
        restored_from: row.get(9)?,
    };
    let size = version.text.as_ref().map_or(0, String::len) + 200;
    Ok(Some((version, size)))
}

fn kind_of(text: &str) -> TombstoneKind {
    match text {
        "project" => TombstoneKind::Project,
        _ => TombstoneKind::Thread,
    }
}

/// Where the batch ends: before the first row a full kind left out, or at the end of the log.
fn cut(end: u64, lasts: &[Option<u64>]) -> (u64, bool) {
    match lasts.iter().flatten().min() {
        Some(last) => (*last, true),
        None => (end, false),
    }
}

/// Where a copy is read again from and how many batches it took in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Stamp {
    pub reread: Option<u64>,
    applied: i64,
}

/// A part of a log, before it is compressed into a `ChangeBatch`.
pub struct LogPart {
    pub log_id: String,
    pub after: u64,
    pub up_to: u64,
    pub more: bool,
    pub set: ChangeSet,
}

impl LogPart {
    pub fn encode(&self) -> anyhow::Result<ChangeBatch> {
        Ok(ChangeBatch {
            log_id: self.log_id.clone(),
            after: self.after,
            up_to: self.up_to,
            more: self.more,
            data: STANDARD.encode(self.compress()?),
        })
    }

    /// The set as zstd-compressed JSON.
    pub fn compress(&self) -> anyhow::Result<Vec<u8>> {
        Ok(zstd::encode_all(serde_json::to_vec(&self.set)?.as_slice(), COMPRESSION_LEVEL)?)
    }

    pub fn decompress(log_id: &str, after: u64, up_to: u64, compressed: &[u8]) -> anyhow::Result<Self> {
        let json = zstd::decode_all(compressed).context("The batch can't be decompressed.")?;
        let set = serde_json::from_slice(&json)?;
        Ok(Self { log_id: log_id.to_string(), after, up_to, more: false, set })
    }

    pub fn decode(batch: &ChangeBatch) -> anyhow::Result<Self> {
        let compressed = STANDARD.decode(&batch.data).context("The batch isn't base64.")?;
        Self::decompress(&batch.log_id, batch.after, batch.up_to, &compressed)
    }
}

fn own_watermark(connection: &Connection) -> rusqlite::Result<Watermark> {
    connection.query_row("SELECT log_id, change FROM sync", [], |row| {
        Ok(Watermark { log_id: row.get(0)?, change: row.get::<_, i64>(1)? as u64 })
    })
}

fn origin_watermark(connection: &Connection, origin: &str) -> rusqlite::Result<Option<Watermark>> {
    connection
        .query_row("SELECT log_id, change FROM origins WHERE id = ?1", [origin], |row| {
            Ok(Watermark { log_id: row.get(0)?, change: row.get::<_, i64>(1)? as u64 })
        })
        .optional()
}

/// Whether the copy keeps a thread or chat of this id written after `change`, made again after a
/// deletion that comes late, as a copy read again from the start has them.
fn copied_since(connection: &Connection, origin: &str, id: &str, change: u64) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM copied_threads WHERE origin = ?1 AND id = ?2 AND change > ?3)
             OR EXISTS (SELECT 1 FROM copied_chats WHERE origin = ?1 AND id = ?2 AND change > ?3)",
        params![origin, id, change as i64],
        |row| row.get(0),
    )
}

/// How far the copy of `origin` went reading its log again from the start, while it does.
fn origin_reread(connection: &Connection, origin: &str) -> rusqlite::Result<Option<u64>> {
    let reread =
        connection.query_row("SELECT reread FROM origins WHERE id = ?1", [origin], |row| row.get::<_, Option<i64>>(0));
    Ok(reread.optional()?.flatten().map(|reread| reread as u64))
}

/// When the copy of `origin` last heard of each project, thread, bot and group deleted, by kind
/// and id, which a copy read again doesn't bring back from before.
fn copied_deaths(connection: &Connection, origin: &str) -> rusqlite::Result<HashMap<(String, String), u64>> {
    let mut statement = connection.prepare("SELECT kind, id, change FROM copied_tombstones WHERE origin = ?1")?;
    let deaths = statement.query_map([origin], |row| Ok(((row.get(0)?, row.get(1)?), row.get::<_, i64>(2)? as u64)))?;
    deaths.collect()
}

fn drop_copies(transaction: &Transaction, origin: &str) -> rusqlite::Result<()> {
    let tables = [
        "copied_projects",
        "copied_threads",
        "copied_items",
        "copied_usage",
        "copied_clients",
        "copied_turns",
        "copied_actions",
        "copied_engaged",
        "copied_tombstones",
        "copied_copy_deletions",
        "copied_bots",
        "copied_groups",
        "copied_chats",
        "copied_memory",
        "origins",
    ];
    for table in tables {
        let column = if table == "origins" { "id" } else { "origin" };
        transaction.execute(&format!("DELETE FROM {table} WHERE {column} = ?1"), [origin])?;
    }
    Ok(())
}

/// Drops a thread of `origin` from the copy, and the bot or group chat whose chat it is.
fn drop_copied_thread(transaction: &Connection, origin: &str, thread_id: &str) -> rusqlite::Result<()> {
    transaction.execute("DELETE FROM copied_threads WHERE origin = ?1 AND id = ?2", [origin, thread_id])?;
    transaction.execute("DELETE FROM copied_chats WHERE origin = ?1 AND id = ?2", [origin, thread_id])?;
    transaction.execute(
        "DELETE FROM copied_memory WHERE origin = ?1
             AND bot_id IN (SELECT id FROM copied_bots WHERE origin = ?1 AND json_extract(payload, '$.chat_id') = ?2)",
        [origin, thread_id],
    )?;
    for table in ["copied_bots", "copied_groups"] {
        transaction.execute(
            &format!("DELETE FROM {table} WHERE origin = ?1 AND json_extract(payload, '$.chat_id') = ?2"),
            [origin, thread_id],
        )?;
    }
    transaction.execute("DELETE FROM copied_items WHERE origin = ?1 AND thread_id = ?2", [origin, thread_id])?;
    Ok(())
}

/// The threads of `origin` the user deleted from the copies, here or on another server.
fn deleted_copies(transaction: &Transaction, origin: &str) -> rusqlite::Result<HashSet<String>> {
    let mut statement = transaction.prepare(
        "SELECT thread_id FROM copy_deletions WHERE server = ?1
         UNION SELECT thread_id FROM copied_copy_deletions WHERE server = ?1",
    )?;
    let ids = statement.query_map([origin], |row| row.get(0))?;
    ids.collect()
}

fn copy_deletion(row: &rusqlite::Row) -> rusqlite::Result<Option<(CopyDeletion, usize)>> {
    Ok(Some((CopyDeletion { origin: row.get(1)?, thread_id: row.get(2)? }, 100)))
}

impl Store {
    pub fn watermark(&self) -> rusqlite::Result<Watermark> {
        own_watermark(&self.connection())
    }

    pub fn origin_watermark(&self, origin: &str) -> rusqlite::Result<Option<Watermark>> {
        origin_watermark(&self.connection(), origin)
    }

    /// Where the copy of `origin` is read again from and how many batches it took in, which every
    /// batch changes.
    pub(crate) fn origin_stamp(connection: &Connection, origin: &str) -> rusqlite::Result<Option<Stamp>> {
        connection
            .query_row("SELECT reread, applied FROM origins WHERE id = ?1", [origin], |row| {
                Ok(Stamp { reread: row.get::<_, Option<i64>>(0)?.map(|reread| reread as u64), applied: row.get(1)? })
            })
            .optional()
    }

    /// How far the copy of `origin` has to be read from: where it reads its log again, while it does.
    pub fn origin_wanted(&self, origin: &str) -> rusqlite::Result<Option<Watermark>> {
        let connection = self.connection();
        let Some(mut copy) = origin_watermark(&connection, origin)? else { return Ok(None) };
        if let Some(reread) = origin_reread(&connection, origin)? {
            copy.change = reread;
        }
        Ok(Some(copy))
    }

    /// The copies read again from the start, and how far each went.
    pub fn origin_rereads(&self) -> rusqlite::Result<Vec<OriginWatermark>> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT id, log_id, reread FROM origins WHERE reread IS NOT NULL ORDER BY id")?;
        let origins = statement.query_map([], |row| {
            Ok(OriginWatermark {
                origin: row.get(0)?,
                watermark: Watermark { log_id: row.get(1)?, change: row.get::<_, i64>(2)? as u64 },
            })
        })?;
        origins.collect()
    }

    pub fn origin_watermarks(&self) -> rusqlite::Result<Vec<OriginWatermark>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT id, log_id, change FROM origins ORDER BY id")?;
        let origins = statement.query_map([], |row| {
            Ok(OriginWatermark {
                origin: row.get(0)?,
                watermark: Watermark { log_id: row.get(1)?, change: row.get::<_, i64>(2)? as u64 },
            })
        })?;
        origins.collect()
    }

    /// What changed in this server's own log after `after`.
    pub fn changes(&self, after: u64) -> anyhow::Result<LogPart> {
        let connection = self.connection();
        let own = own_watermark(&connection)?;
        let after = after.min(own.change);
        let at = after as i64;
        let limit = (BATCH_ROWS + 1) as i64;
        let projects = read_rows(
            &connection,
            "SELECT change, id, path, created_at, setup FROM projects WHERE change > ?1 ORDER BY change LIMIT ?2",
            params![at, limit],
            |row| Ok(Some((copied_project(row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?), 200))),
        )?;
        let threads = {
            let found = threads_where(
                &connection,
                "t.change > ?1 AND t.bot_id IS NULL AND t.group_id IS NULL",
                "ORDER BY t.change LIMIT ?2",
                params![at, limit],
            )?;
            rows_of(found.into_iter().map(|(stored, change)| (stored.thread, change)).collect())
        };
        let chats = {
            let found = threads_where(
                &connection,
                "t.change > ?1 AND (t.bot_id IS NOT NULL OR t.group_id IS NOT NULL)",
                "ORDER BY t.change LIMIT ?2",
                params![at, limit],
            )?;
            let chats = found.into_iter().map(|(stored, change)| {
                (CopiedChat { bot_id: stored.bot_id, group_id: stored.group_id, thread: stored.thread }, change)
            });
            rows_of(chats.collect())
        };
        let bots = changed_bots(&connection, at, limit)?;
        let groups = changed_groups(&connection, at, limit)?;
        let memory = read_rows(
            &connection,
            "SELECT change, id, bot_id, path, text, added, removed, by, saved_at, restored_from
             FROM bot_memory_versions WHERE change > ?1 ORDER BY change LIMIT ?2",
            params![at, limit],
            memory_version,
        )?;
        let items = read_rows(
            &connection,
            "SELECT change, thread_id, payload FROM items WHERE change > ?1 ORDER BY change LIMIT ?2",
            params![at, limit],
            |row| {
                let thread_id: String = row.get(1)?;
                Ok(json::<Item>(row, 2)?.map(|(item, size)| ((thread_id, item), size)))
            },
        )?;
        let usage = read_rows(
            &connection,
            "SELECT change, at, thread_id, project_id, agent, agent_account, model, input, cache_read, cache_write,
                    output, cost_usd, purpose
             FROM usage WHERE change > ?1 ORDER BY change LIMIT ?2",
            params![at, limit],
            |row| Ok(Some((usage_record(row, 1)?, 200))),
        )?;
        let tombstones = read_rows(
            &connection,
            &format!(
                "SELECT change, kind, id FROM tombstones WHERE change > ?1 AND {TOMBSTONE_KINDS} ORDER BY change LIMIT ?2"
            ),
            params![at, limit],
            |row| Ok(Some(((kind_of(&row.get::<_, String>(1)?), row.get::<_, String>(2)?), 100))),
        )?;
        let removed = read_rows(
            &connection,
            &format!(
                "SELECT change, kind, id FROM tombstones WHERE change > ?1 AND {REMOVAL_KINDS} ORDER BY change LIMIT ?2"
            ),
            params![at, limit],
            |row| Ok(Some(((removal_of(&row.get::<_, String>(1)?), row.get::<_, String>(2)?), 100))),
        )?;
        let own_rows = |table: &str, columns: &str| {
            format!("SELECT change, {columns} FROM {table} WHERE change > ?1 ORDER BY change LIMIT ?2")
        };
        let clients = read_rows(&connection, &own_rows("clients", CLIENT_COLUMNS), params![at, limit], |row| {
            Ok(Some((client_record(row, 1)?, 150)))
        })?;
        let turns = read_rows(&connection, &own_rows("turns", TURN_COLUMNS), params![at, limit], |row| {
            Ok(Some((turn_record(row, 1)?, 400)))
        })?;
        let actions = read_rows(&connection, &own_rows("actions", ACTION_COLUMNS), params![at, limit], |row| {
            Ok(Some((action_record(row, 1)?, 200)))
        })?;
        let engaged = read_rows(&connection, &own_rows("engaged", ENGAGED_COLUMNS), params![at, limit], |row| {
            Ok(Some((engaged_record(row, 1)?, 120)))
        })?;
        let copy_deletions = read_rows(
            &connection,
            &own_rows("copy_deletions", "server, thread_id"),
            params![at, limit],
            copy_deletion,
        )?;
        let lasts = [
            projects.last(),
            threads.last(),
            items.last(),
            usage.last(),
            tombstones.last(),
            clients.last(),
            turns.last(),
            actions.last(),
            engaged.last(),
            copy_deletions.last(),
            chats.last(),
            bots.last(),
            groups.last(),
            memory.last(),
            removed.last(),
        ];
        let (up_to, more) = cut(own.change, &lasts);
        let set = ChangeSet {
            projects: projects.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            threads: threads.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            items: items
                .up_to(up_to)
                .into_iter()
                .map(|(change, (thread_id, item))| LoggedItem { change, thread_id, item })
                .collect(),
            usage: usage.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            tombstones: tombstones
                .up_to(up_to)
                .into_iter()
                .map(|(change, (kind, id))| Tombstone { kind, id, change })
                .collect(),
            clients: logged(clients.up_to(up_to)),
            turns: logged(turns.up_to(up_to)),
            actions: logged(actions.up_to(up_to)),
            engaged: logged(engaged.up_to(up_to)),
            copy_deletions: logged(copy_deletions.up_to(up_to)),
            bots: logged(bots.up_to(up_to)),
            groups: logged(groups.up_to(up_to)),
            chats: logged(chats.up_to(up_to)),
            memory: logged(memory.up_to(up_to)),
            removed: removed
                .up_to(up_to)
                .into_iter()
                .map(|(change, (kind, id))| Removal { kind, id, change })
                .collect(),
        };
        Ok(LogPart { log_id: own.log_id, after, up_to, more, set })
    }

    /// What changed in this server's copy of `origin`'s log after `after`.
    pub fn copied_changes(&self, origin: &str, after: u64, until: Option<u64>) -> anyhow::Result<LogPart> {
        let connection = self.connection();
        let Some(copy) = origin_watermark(&connection, origin)? else {
            bail!("This server has no copy of that server's threads.");
        };
        let after = after.min(copy.change);
        let at = after as i64;
        let limit = (BATCH_ROWS + 1) as i64;
        let payloads = |table: &str| {
            format!("SELECT change, payload FROM {table} WHERE origin = ?1 AND change > ?2 ORDER BY change LIMIT ?3")
        };
        let projects = read_rows(&connection, &payloads("copied_projects"), params![origin, at, limit], |row| {
            json::<Project>(row, 1)
        })?;
        let threads = read_rows(&connection, &payloads("copied_threads"), params![origin, at, limit], |row| {
            json::<Thread>(row, 1)
        })?;
        let chats = read_rows(&connection, &payloads("copied_chats"), params![origin, at, limit], |row| {
            json::<CopiedChat>(row, 1)
        })?;
        let bots = read_rows(&connection, &payloads("copied_bots"), params![origin, at, limit], |row| {
            json::<CopiedBot>(row, 1)
        })?;
        let groups = read_rows(&connection, &payloads("copied_groups"), params![origin, at, limit], |row| {
            json::<CopiedGroup>(row, 1)
        })?;
        let memory = read_rows(&connection, &payloads("copied_memory"), params![origin, at, limit], |row| {
            json::<CopiedMemoryVersion>(row, 1)
        })?;
        let items = read_rows(
            &connection,
            "SELECT change, thread_id, payload FROM copied_items
             WHERE origin = ?1 AND change > ?2 ORDER BY change LIMIT ?3",
            params![origin, at, limit],
            |row| {
                let thread_id: String = row.get(1)?;
                Ok(json::<Item>(row, 2)?.map(|(item, size)| ((thread_id, item), size)))
            },
        )?;
        let usage = read_rows(
            &connection,
            "SELECT change, at, thread_id, project_id, agent, agent_account, model, input, cache_read, cache_write,
                    output, cost_usd, purpose
             FROM copied_usage WHERE origin = ?1 AND change > ?2 ORDER BY change LIMIT ?3",
            params![origin, at, limit],
            |row| Ok(Some((usage_record(row, 1)?, 200))),
        )?;
        let copied_tombstones = |kinds: &str| {
            format!(
                "SELECT change, kind, id FROM copied_tombstones WHERE origin = ?1 AND change > ?2 AND {kinds}
                 ORDER BY change LIMIT ?3"
            )
        };
        let tombstones =
            read_rows(&connection, &copied_tombstones(TOMBSTONE_KINDS), params![origin, at, limit], |row| {
                Ok(Some(((kind_of(&row.get::<_, String>(1)?), row.get::<_, String>(2)?), 100)))
            })?;
        let removed = read_rows(&connection, &copied_tombstones(REMOVAL_KINDS), params![origin, at, limit], |row| {
            Ok(Some(((removal_of(&row.get::<_, String>(1)?), row.get::<_, String>(2)?), 100)))
        })?;
        let copied_rows = |table: &str, columns: &str| {
            format!("SELECT change, {columns} FROM {table} WHERE origin = ?1 AND change > ?2 ORDER BY change LIMIT ?3")
        };
        let clients = read_rows(
            &connection,
            &copied_rows("copied_clients", CLIENT_COLUMNS),
            params![origin, at, limit],
            |row| Ok(Some((client_record(row, 1)?, 150))),
        )?;
        let turns =
            read_rows(&connection, &copied_rows("copied_turns", TURN_COLUMNS), params![origin, at, limit], |row| {
                Ok(Some((turn_record(row, 1)?, 400)))
            })?;
        let actions = read_rows(
            &connection,
            &copied_rows("copied_actions", ACTION_COLUMNS),
            params![origin, at, limit],
            |row| Ok(Some((action_record(row, 1)?, 200))),
        )?;
        let engaged = read_rows(
            &connection,
            &copied_rows("copied_engaged", ENGAGED_COLUMNS),
            params![origin, at, limit],
            |row| Ok(Some((engaged_record(row, 1)?, 120))),
        )?;
        let copy_deletions = read_rows(
            &connection,
            &copied_rows("copied_copy_deletions", "server, thread_id"),
            params![origin, at, limit],
            copy_deletion,
        )?;
        let lasts = [
            projects.last(),
            threads.last(),
            items.last(),
            usage.last(),
            tombstones.last(),
            clients.last(),
            turns.last(),
            actions.last(),
            engaged.last(),
            copy_deletions.last(),
            chats.last(),
            bots.last(),
            groups.last(),
            memory.last(),
            removed.last(),
        ];
        let end = until.map_or(copy.change, |until| until.clamp(after, copy.change));
        let (up_to, more) = match cut(end, &lasts) {
            (up_to, _) if up_to >= end => (end, false),
            cut => cut,
        };
        let set = ChangeSet {
            projects: projects.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            threads: threads.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            items: items
                .up_to(up_to)
                .into_iter()
                .map(|(change, (thread_id, item))| LoggedItem { change, thread_id, item })
                .collect(),
            usage: usage.up_to(up_to).into_iter().map(|(change, value)| Logged { change, value }).collect(),
            tombstones: tombstones
                .up_to(up_to)
                .into_iter()
                .map(|(change, (kind, id))| Tombstone { kind, id, change })
                .collect(),
            clients: logged(clients.up_to(up_to)),
            turns: logged(turns.up_to(up_to)),
            actions: logged(actions.up_to(up_to)),
            engaged: logged(engaged.up_to(up_to)),
            copy_deletions: logged(copy_deletions.up_to(up_to)),
            bots: logged(bots.up_to(up_to)),
            groups: logged(groups.up_to(up_to)),
            chats: logged(chats.up_to(up_to)),
            memory: logged(memory.up_to(up_to)),
            removed: removed
                .up_to(up_to)
                .into_iter()
                .map(|(change, (kind, id))| Removal { kind, id, change })
                .collect(),
        };
        Ok(LogPart { log_id: copy.log_id, after, up_to, more, set })
    }

    /// Keeps a batch of `origin`'s log in this server's copy of it, in one transaction. Only what
    /// the copy doesn't have yet is written, so a batch that comes twice changes nothing. A batch
    /// of another log than the copy's, or with `reset`, replaces the copy, and must start at the
    /// beginning of the log.
    pub fn apply(
        &self,
        origin: &str,
        name: &str,
        platform: &str,
        batch: &ChangeBatch,
        reset: bool,
        whole: bool,
    ) -> anyhow::Result<()> {
        self.apply_part(origin, name, platform, &LogPart::decode(batch)?, reset, whole)
    }

    pub fn apply_part(
        &self,
        origin: &str,
        name: &str,
        platform: &str,
        batch: &LogPart,
        reset: bool,
        whole: bool,
    ) -> anyhow::Result<()> {
        let set = &batch.set;
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        if own_watermark(&transaction)?.log_id == batch.log_id {
            bail!("That is this server's own log.");
        }
        let (have, reread) = match origin_watermark(&transaction, origin)? {
            Some(copy) if copy.log_id == batch.log_id && !reset => (copy.change, origin_reread(&transaction, origin)?),
            Some(_) | None => {
                if batch.after != 0 {
                    bail!("The copy starts with a batch from the beginning of the log.");
                }
                drop_copies(&transaction, origin)?;
                (0, None)
            }
        };
        if batch.after > have {
            bail!("The batch starts after what the copy has.");
        }
        let floor = reread.map_or(have, |reread| reread.min(batch.after));
        let fresh = |change: u64| change > floor;
        let deaths = copied_deaths(&transaction, origin)?;
        let buried = |kind: &str, id: &str, change: u64| {
            deaths.get(&(kind.to_string(), id.to_string())).is_some_and(|died| *died > change)
        };
        for logged in set.copy_deletions.iter().filter(|logged| fresh(logged.change)) {
            let deletion = &logged.value;
            transaction.execute(
                "INSERT OR REPLACE INTO copied_copy_deletions (origin, server, thread_id, change)
                 VALUES (?1, ?2, ?3, ?4)",
                params![origin, deletion.origin, deletion.thread_id, logged.change as i64],
            )?;
            drop_copied_thread(&transaction, &deletion.origin, &deletion.thread_id)?;
        }
        let deleted = deleted_copies(&transaction, origin)?;
        let kept = |thread_id: &str| !deleted.contains(thread_id);
        for project in set
            .projects
            .iter()
            .filter(|logged| fresh(logged.change) && !buried("project", &logged.value.id, logged.change))
        {
            transaction.execute(
                "INSERT INTO copied_projects (origin, id, change, payload) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (origin, id) DO UPDATE SET change = excluded.change, payload = excluded.payload
                 WHERE excluded.change > copied_projects.change",
                params![origin, project.value.id, project.change as i64, serde_json::to_string(&project.value)?],
            )?;
        }
        let alive = |kind: &str, id: &str, change: u64| fresh(change) && kept(id) && !buried(kind, id, change);
        for thread in set.threads.iter().filter(|logged| alive("thread", &logged.value.id, logged.change)) {
            transaction.execute(
                "INSERT INTO copied_threads (origin, id, change, payload) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (origin, id) DO UPDATE SET change = excluded.change, payload = excluded.payload
                 WHERE excluded.change > copied_threads.change",
                params![origin, thread.value.id, thread.change as i64, serde_json::to_string(&thread.value)?],
            )?;
        }
        for logged in set.items.iter().filter(|logged| alive("thread", &logged.thread_id, logged.change)) {
            let mut write = transaction.prepare_cached(
                "INSERT INTO copied_items (origin, thread_id, id, seq, change, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (origin, thread_id, id) DO UPDATE SET
                     seq = excluded.seq, change = excluded.change, payload = excluded.payload
                 WHERE excluded.change > copied_items.change
                 RETURNING rowid",
            )?;
            let values = params![
                origin,
                logged.thread_id,
                logged.item.id,
                logged.item.seq as i64,
                logged.change as i64,
                serde_json::to_string(&logged.item)?
            ];
            if let Some(row) = write.query_row(values, |row| row.get(0)).optional()? {
                index::keep(&transaction, Source::Copied, row, origin, &logged.thread_id, &logged.item)?;
            }
        }
        for logged in set.chats.iter().filter(|logged| alive("thread", &logged.value.thread.id, logged.change)) {
            upsert_copy(&transaction, "copied_chats", origin, &logged.value.thread.id, logged.change, &logged.value)?;
        }
        let kept_bot = |bot: &CopiedBot, change: u64| {
            kept(&bot.chat_id) && !buried("thread", &bot.chat_id, change) && alive("bot", &bot.id, change)
        };
        for logged in set.bots.iter().filter(|logged| kept_bot(&logged.value, logged.change)) {
            upsert_copy(&transaction, "copied_bots", origin, &logged.value.id, logged.change, &logged.value)?;
        }
        for logged in set
            .groups
            .iter()
            .filter(|logged| kept(&logged.value.chat_id) && alive("group", &logged.value.id, logged.change))
        {
            upsert_copy(&transaction, "copied_groups", origin, &logged.value.id, logged.change, &logged.value)?;
        }
        let mut remembering = HashSet::new();
        for logged in set.memory.iter().filter(|logged| alive("bot", &logged.value.bot_id, logged.change)) {
            let version = &logged.value;
            transaction.execute(
                "INSERT OR IGNORE INTO copied_memory (origin, id, bot_id, change, payload) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![origin, version.id, version.bot_id, logged.change as i64, serde_json::to_string(version)?],
            )?;
            remembering.insert(version.bot_id.as_str());
        }
        for bot_id in remembering {
            prune_copied_memory(&transaction, origin, bot_id)?;
        }
        for logged in set.usage.iter().filter(|logged| fresh(logged.change)) {
            let usage = &logged.value;
            transaction.execute(
                "INSERT OR IGNORE INTO copied_usage (origin, change, at, thread_id, project_id, agent, agent_account,
                     model, input, cache_read, cache_write, output, cost_usd, purpose)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    origin,
                    logged.change as i64,
                    usage.at,
                    usage.thread_id,
                    usage.project_id,
                    as_text(&usage.agent),
                    usage.agent_account,
                    usage.model,
                    usage.tokens.input as i64,
                    usage.tokens.cache_read as i64,
                    usage.tokens.cache_write as i64,
                    usage.tokens.output as i64,
                    usage.cost_usd,
                    usage.purpose,
                ],
            )?;
        }
        for logged in set.clients.iter().filter(|logged| fresh(logged.change)) {
            let mut values: Vec<rusqlite::types::Value> =
                vec![origin.to_string().into(), (logged.change as i64).into()];
            values.extend(client_values(&logged.value));
            transaction.execute(
                &format!(
                    "INSERT INTO copied_clients (origin, change, {CLIENT_COLUMNS}) VALUES ({})
                     ON CONFLICT (origin, device) DO UPDATE SET change = excluded.change, kind = excluded.kind,
                         system = excluded.system, form = excluded.form, version = excluded.version,
                         seen_at = excluded.seen_at
                     WHERE excluded.change > copied_clients.change",
                    placeholders(0, 8)
                ),
                params_from_iter(values),
            )?;
        }
        for logged in set.turns.iter().filter(|logged| fresh(logged.change)) {
            let mut values: Vec<rusqlite::types::Value> =
                vec![origin.to_string().into(), (logged.change as i64).into()];
            values.extend(turn_values(&logged.value));
            transaction.execute(
                &format!(
                    "INSERT INTO copied_turns (origin, change, {TURN_COLUMNS}) VALUES ({})
                     ON CONFLICT (origin, id) DO UPDATE SET change = excluded.change, starter = excluded.starter,
                         device = excluded.device
                     WHERE excluded.change > copied_turns.change",
                    placeholders(0, 24)
                ),
                params_from_iter(values),
            )?;
        }
        for logged in set.actions.iter().filter(|logged| fresh(logged.change)) {
            let mut values: Vec<rusqlite::types::Value> =
                vec![origin.to_string().into(), (logged.change as i64).into()];
            values.extend(action_values(&logged.value));
            transaction.execute(
                &format!(
                    "INSERT OR IGNORE INTO copied_actions (origin, change, {ACTION_COLUMNS}) VALUES ({})",
                    placeholders(0, 11)
                ),
                params_from_iter(values),
            )?;
        }
        for logged in set.engaged.iter().filter(|logged| fresh(logged.change)) {
            let mut values: Vec<rusqlite::types::Value> =
                vec![origin.to_string().into(), (logged.change as i64).into()];
            values.extend(engaged_values(&logged.value));
            transaction.execute(
                &format!(
                    "INSERT OR IGNORE INTO copied_engaged (origin, change, {ENGAGED_COLUMNS}) VALUES ({})",
                    placeholders(0, 6)
                ),
                params_from_iter(values),
            )?;
        }
        for tombstone in set.tombstones.iter().filter(|tombstone| fresh(tombstone.change)) {
            let id = tombstone.id.as_str();
            match tombstone.kind {
                TombstoneKind::Thread if copied_since(&transaction, origin, id, tombstone.change)? => {}
                TombstoneKind::Project => {
                    transaction.execute(
                        "DELETE FROM copied_projects WHERE origin = ?1 AND id = ?2",
                        [origin, tombstone.id.as_str()],
                    )?;
                }
                TombstoneKind::Thread => drop_copied_thread(&transaction, origin, &tombstone.id)?,
            }
            transaction.execute(
                "INSERT INTO copied_tombstones (origin, kind, id, change) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO UPDATE SET change = MAX(copied_tombstones.change, excluded.change)",
                params![origin, kind_text(tombstone.kind), tombstone.id, tombstone.change as i64],
            )?;
        }
        for removal in set.removed.iter().filter(|removal| fresh(removal.change)) {
            let Some(kind) = removal_text(removal.kind) else { continue };
            let id = removal.id.as_str();
            match removal.kind {
                RemovalKind::Bot => {
                    transaction.execute(
                        "DELETE FROM copied_bots WHERE origin = ?1 AND id = ?2 AND change < ?3",
                        params![origin, id, removal.change as i64],
                    )?;
                    transaction.execute(
                        "DELETE FROM copied_memory WHERE origin = ?1 AND bot_id = ?2 AND change < ?3",
                        params![origin, id, removal.change as i64],
                    )?;
                }
                RemovalKind::Group => {
                    transaction.execute(
                        "DELETE FROM copied_groups WHERE origin = ?1 AND id = ?2 AND change < ?3",
                        params![origin, id, removal.change as i64],
                    )?;
                }
                RemovalKind::Unknown => {}
            }
            transaction.execute(
                "INSERT INTO copied_tombstones (origin, kind, id, change) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO UPDATE SET change = MAX(copied_tombstones.change, excluded.change)",
                params![origin, kind, id, removal.change as i64],
            )?;
        }
        transaction.execute(
            "INSERT INTO origins (id, log_id, change, name, platform) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET
                 log_id = excluded.log_id, change = MAX(origins.change, excluded.change),
                 name = excluded.name, platform = excluded.platform",
            params![origin, batch.log_id, batch.up_to.max(have) as i64, name, platform],
        )?;
        let reread = match reread {
            _ if !whole && batch.up_to > have => Some(reread.unwrap_or(have)),
            _ if !whole => reread,
            Some(reread) if batch.after <= reread => Some(batch.up_to.max(reread)).filter(|reached| *reached < have),
            reread => reread,
        };
        transaction.execute(
            "UPDATE origins SET reread = ?2, applied = applied + 1 WHERE id = ?1",
            params![origin, reread.map(|reread| reread as i64)],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Deletes a thread of `origin` and the agents it started from this server's copy, and logs the
    /// deletion of each so that no copy keeps them or brings them back. Answers with their ids.
    pub fn delete_copy(&self, origin: &str, thread_id: &str) -> anyhow::Result<Vec<String>> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        if origin_watermark(&transaction, origin)?.is_none() {
            bail!("This server has no copy of that server's threads.");
        }
        let mut statement = transaction.prepare("SELECT payload FROM copied_threads WHERE origin = ?1")?;
        let payloads = statement.query_map([origin], |row| row.get::<_, String>(0))?;
        let threads: Vec<Thread> = payloads.filter_map(|payload| serde_json::from_str(&payload.ok()?).ok()).collect();
        drop(statement);
        let mut ids = vec![thread_id.to_string()];
        let mut next = 0;
        while let Some(parent) = ids.get(next).cloned() {
            next += 1;
            let children = threads.iter().filter(|thread| {
                thread.parent.as_ref().is_some_and(|of| of.thread_id == parent && of.server.is_none())
            });
            for child in children {
                if !ids.contains(&child.id) {
                    ids.push(child.id.clone());
                }
            }
        }
        for id in &ids {
            transaction.execute(
                "INSERT OR IGNORE INTO copy_deletions (server, thread_id) VALUES (?1, ?2)",
                [origin, id.as_str()],
            )?;
            drop_copied_thread(&transaction, origin, id)?;
        }
        transaction.commit()?;
        Ok(ids)
    }

    /// Drops every copy of these servers' threads.
    pub fn drop_origins(&self, origins: &[String]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        for origin in origins {
            drop_copies(&transaction, origin)?;
        }
        transaction.commit()
    }

    /// The projects and threads of this server's copy of `origin`.
    pub fn copies(&self, origin: &str) -> rusqlite::Result<(Vec<Project>, Vec<Thread>)> {
        let connection = self.connection();
        let payloads = |table: &str| -> rusqlite::Result<Vec<String>> {
            let mut statement = connection.prepare(&format!(
                "SELECT payload FROM {table} WHERE origin = ?1 ORDER BY json_extract(payload, '$.created_at')"
            ))?;
            let rows = statement.query_map([origin], |row| row.get(0))?;
            rows.collect()
        };
        let projects = payloads("copied_projects")?.iter().filter_map(|json| serde_json::from_str(json).ok()).collect();
        let threads = payloads("copied_threads")?.iter().filter_map(|json| serde_json::from_str(json).ok()).collect();
        Ok((projects, threads))
    }

    /// The bots of `origin` in this server's copy, the oldest first.
    pub fn copied_bots(&self, origin: &str) -> rusqlite::Result<Vec<CopiedBot>> {
        self.copied_payloads("copied_bots", origin)
    }

    pub fn copied_groups(&self, origin: &str) -> rusqlite::Result<Vec<CopiedGroup>> {
        self.copied_payloads("copied_groups", origin)
    }

    fn copied_payloads<T: serde::de::DeserializeOwned>(&self, table: &str, origin: &str) -> rusqlite::Result<Vec<T>> {
        let connection = self.connection();
        let mut statement = connection.prepare(&format!(
            "SELECT payload FROM {table} WHERE origin = ?1 ORDER BY json_extract(payload, '$.created_at')"
        ))?;
        let payloads = statement.query_map([origin], |row| row.get::<_, String>(0))?;
        let mut found = Vec::new();
        for payload in payloads {
            if let Ok(value) = serde_json::from_str(&payload?) {
                found.push(value);
            }
        }
        Ok(found)
    }

    pub fn copied_chat(&self, origin: &str, chat_id: &str) -> rusqlite::Result<Option<CopiedChat>> {
        let payload: Option<String> = self
            .connection()
            .query_row("SELECT payload FROM copied_chats WHERE origin = ?1 AND id = ?2", [origin, chat_id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(payload.and_then(|payload| serde_json::from_str(&payload).ok()))
    }

    /// The bot's memory versions in this server's copy of `origin`, the oldest first.
    pub fn copied_memory(&self, origin: &str, bot_id: &str) -> rusqlite::Result<Vec<CopiedMemoryVersion>> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT payload FROM copied_memory WHERE origin = ?1 AND bot_id = ?2 ORDER BY id")?;
        let payloads = statement.query_map([origin, bot_id], |row| row.get::<_, String>(0))?;
        let mut versions = Vec::new();
        for payload in payloads {
            if let Ok(version) = serde_json::from_str(&payload?) {
                versions.push(version);
            }
        }
        Ok(versions)
    }

    /// Drops the bots and chats of `origin` this server took over from its copy, and logs each as a deleted
    /// copy, so that no other server's copy offers them again.
    pub fn hand_over_copies(&self, origin: &str, chat_ids: &[String], bot_ids: &[String]) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        Self::write_hand_over(&transaction, origin, chat_ids, bot_ids)?;
        transaction.commit()
    }

    pub(crate) fn write_hand_over(
        connection: &Connection,
        origin: &str,
        chat_ids: &[String],
        bot_ids: &[String],
    ) -> rusqlite::Result<()> {
        for bot_id in bot_ids {
            connection.execute(
                "INSERT OR IGNORE INTO copy_deletions (server, thread_id) VALUES (?1, ?2)",
                [origin, bot_id.as_str()],
            )?;
        }
        for chat_id in chat_ids {
            connection.execute(
                "INSERT OR IGNORE INTO copy_deletions (server, thread_id) VALUES (?1, ?2)",
                [origin, chat_id.as_str()],
            )?;
            drop_copied_thread(connection, origin, chat_id)?;
        }
        Ok(())
    }

    /// The transcript of a thread of `origin`, from this server's copy, in pieces.
    pub fn copied_transcript(&self, origin: &str, thread_id: &str) -> rusqlite::Result<Vec<Vec<Item>>> {
        let items = self.copied_items(origin, thread_id)?;
        Ok(items.chunks(TRANSCRIPT_PIECE).map(<[Item]>::to_vec).collect())
    }

    pub fn copied_items(&self, origin: &str, thread_id: &str) -> rusqlite::Result<Vec<Item>> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT payload FROM copied_items WHERE origin = ?1 AND thread_id = ?2 ORDER BY seq")?;
        let mut held_by = |holder: &str| -> rusqlite::Result<Vec<Item>> {
            let payloads = statement.query_map([origin, holder], |row| row.get::<_, String>(0))?;
            let payloads = payloads.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(payloads.iter().filter_map(|payload| serde_json::from_str(payload).ok()).collect())
        };
        let own = held_by(thread_id)?;
        let forked_from = read_copied_thread(&connection, origin, thread_id)?.and_then(|thread| thread.forked_from);
        let Some(forked) = forked_from.filter(|forked| !forked.history.is_empty()) else { return Ok(own) };
        let mut items = BTreeMap::new();
        let mut from = 0;
        for part in &forked.history {
            let held = held_by(&part.thread_id)?.into_iter().filter(|item| (from..=part.through).contains(&item.seq));
            items.extend(held.map(|item| (item.seq, item)));
            from = part.through + 1;
        }
        items.extend(own.into_iter().map(|item| (item.seq, item)));
        Ok(items.into_values().collect())
    }

    /// Whether the copy of another server holds a thread whose id starts with `prefix`.
    pub fn copies_thread(&self, prefix: &str) -> rusqlite::Result<bool> {
        let query = "SELECT EXISTS(SELECT 1 FROM copied_threads WHERE substr(id, 1, length(?1)) = ?1)";
        self.connection().query_row(query, [prefix], |row| row.get(0))
    }

    pub fn copied_thread(&self, origin: &str, thread_id: &str) -> rusqlite::Result<Option<Thread>> {
        read_copied_thread(&self.connection(), origin, thread_id)
    }
}

fn read_copied_thread(connection: &Connection, origin: &str, thread_id: &str) -> rusqlite::Result<Option<Thread>> {
    let payload: Option<String> = connection
        .query_row("SELECT payload FROM copied_threads WHERE origin = ?1 AND id = ?2", [origin, thread_id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(payload.and_then(|payload| serde_json::from_str(&payload).ok()))
}

/// Keeps a row of a copy unless the copy has it from a later change.
fn upsert_copy(
    transaction: &Transaction,
    table: &str,
    origin: &str,
    id: &str,
    change: u64,
    value: &impl serde::Serialize,
) -> anyhow::Result<()> {
    transaction.execute(
        &format!(
            "INSERT INTO {table} (origin, id, change, payload) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (origin, id) DO UPDATE SET change = excluded.change, payload = excluded.payload
             WHERE excluded.change > {table}.change"
        ),
        params![origin, id, change as i64, serde_json::to_string(value)?],
    )?;
    Ok(())
}

/// Keeps what the bot's own server keeps of its memory: its latest versions and the latest of
/// each of its files.
fn prune_copied_memory(transaction: &Transaction, origin: &str, bot_id: &str) -> rusqlite::Result<()> {
    transaction.execute(
        "DELETE FROM copied_memory WHERE origin = ?1 AND bot_id = ?2
             AND id NOT IN (SELECT max(id) FROM copied_memory WHERE origin = ?1 AND bot_id = ?2
                            GROUP BY json_extract(payload, '$.path'))
             AND id NOT IN (SELECT id FROM copied_memory WHERE origin = ?1 AND bot_id = ?2
                            ORDER BY id DESC LIMIT ?3)",
        params![origin, bot_id, KEPT_MEMORY],
    )?;
    Ok(())
}

fn logged<T>(rows: Vec<(u64, T)>) -> Vec<Logged<T>> {
    rows.into_iter().map(|(change, value)| Logged { change, value }).collect()
}

fn usage_record(row: &rusqlite::Row, first: usize) -> rusqlite::Result<UsageRecord> {
    Ok(UsageRecord {
        at: row.get(first)?,
        thread_id: row.get(first + 1)?,
        project_id: row.get(first + 2)?,
        agent: from_text(&row.get::<_, String>(first + 3)?).unwrap_or(Agent::Claude),
        agent_account: row.get(first + 4)?,
        model: row.get(first + 5)?,
        tokens: tokens_at(row, first + 6)?,
        cost_usd: row.get(first + 10)?,
        purpose: row.get(first + 11)?,
    })
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Page;

    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        (folder, store)
    }

    fn add_thread(store: &Store, id: &str, items: usize) {
        let connection = store.connection();
        connection
            .execute(
                "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
                 VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 1)",
                [id],
            )
            .unwrap();
        drop(connection);
        for seq in 0..items {
            let item = serde_json::json!({
                "id": format!("{id}-{seq}"), "seq": seq, "rev": seq + 1, "created_at": 0.0,
                "type": "assistant", "text": format!("Reply {seq} in {id}")
            });
            store.save_item(id, &serde_json::from_value(item).unwrap()).unwrap();
        }
    }

    fn set(part: &LogPart) -> ChangeSet {
        LogPart::decode(&part.encode().unwrap()).unwrap().set
    }

    /// Carries the whole log of `from` (its own, or its copy of `origin`) to `to`.
    fn carry(from: &Store, origin: &str, own: bool, to: &Store) -> usize {
        let mut batches = 0;
        loop {
            let after = to.origin_wanted(origin).unwrap().map_or(0, |copy| copy.change);
            let part =
                if own { from.changes(after).unwrap() } else { from.copied_changes(origin, after, None).unwrap() };
            to.apply(origin, "build-box", "linux", &part.encode().unwrap(), false, true).unwrap();
            batches += 1;
            if !part.more {
                return batches;
            }
        }
    }

    #[test]
    fn every_write_takes_the_next_change_and_a_delete_leaves_a_tombstone() {
        let (_folder, store) = store();
        add_thread(&store, "a", 2);
        let first = set(&store.changes(0).unwrap());
        assert_eq!(first.threads.len(), 1);
        assert_eq!(first.items.iter().map(|logged| logged.change).collect::<Vec<_>>(), vec![2, 3]);

        let after = store.watermark().unwrap().change;
        store.connection().execute("UPDATE threads SET title = 'Renamed' WHERE id = 'a'", []).unwrap();
        let renamed = set(&store.changes(after).unwrap());
        assert_eq!(renamed.threads[0].value.title, "Renamed");
        assert!(renamed.items.is_empty());

        let after = store.watermark().unwrap().change;
        store.delete_thread("a").unwrap();
        let deleted = store.changes(after).unwrap();
        assert_eq!(deleted.set.tombstones.len(), 1);
        assert_eq!(deleted.set.tombstones[0].id, "a");
        assert_eq!(deleted.up_to, store.watermark().unwrap().change);
        assert!(!deleted.more);
    }

    #[test]
    fn a_long_log_comes_in_batches_that_leave_nothing_out() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_thread(&from, "a", BATCH_ROWS + 10);
        add_thread(&from, "b", 3);

        assert!(carry(&from, "origin", true, &to) > 1);

        assert_eq!(to.copied_items("origin", "a").unwrap().len(), BATCH_ROWS + 10);
        assert_eq!(to.copied_items("origin", "b").unwrap().len(), 3);
        let (_, threads) = to.copies("origin").unwrap();
        assert_eq!(threads.len(), 2);
        let copy = &to.origin_watermarks().unwrap()[0];
        assert_eq!(copy.watermark, from.watermark().unwrap());
    }

    #[test]
    fn a_batch_that_comes_twice_changes_nothing_and_one_after_a_gap_is_refused() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_thread(&from, "a", 2);
        let first = from.changes(0).unwrap().encode().unwrap();
        let middle = from.watermark().unwrap().change;
        from.delete_thread("a").unwrap();
        add_thread(&from, "b", 1);
        let middle_part = from.changes(middle).unwrap().encode().unwrap();

        assert!(
            to.apply("origin", "box", "linux", &middle_part, false, true).is_err(),
            "it starts after what the copy has"
        );
        to.apply("origin", "box", "linux", &first, false, true).unwrap();
        to.apply("origin", "box", "linux", &middle_part, false, true).unwrap();
        // The first batch again doesn't bring back the thread that was deleted since.
        to.apply("origin", "box", "linux", &first, false, true).unwrap();

        let (_, threads) = to.copies("origin").unwrap();
        assert_eq!(threads.iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert!(to.copied_items("origin", "a").unwrap().is_empty());
        assert_eq!(to.origin_watermarks().unwrap()[0].watermark.change, from.watermark().unwrap().change);
    }

    #[test]
    fn a_copy_of_another_log_is_made_again_from_its_beginning() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_thread(&from, "a", 1);
        carry(&from, "origin", true, &to);

        let (_restored, again) = store();
        add_thread(&again, "c", 1);
        let later = again.changes(1).unwrap().encode().unwrap();
        assert!(to.apply("origin", "box", "linux", &later, false, true).is_err(), "a new log starts at its beginning");
        to.apply("origin", "box", "linux", &again.changes(0).unwrap().encode().unwrap(), false, true).unwrap();

        let (_, threads) = to.copies("origin").unwrap();
        assert_eq!(threads.iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), vec!["c"]);
        assert_eq!(to.origin_watermarks().unwrap()[0].watermark, again.watermark().unwrap());

        let reset = from.changes(0).unwrap().encode().unwrap();
        let (_, threads) = {
            let (_copy, copy) = store();
            copy.apply("origin", "box", "linux", &reset, false, true).unwrap();
            add_thread(&from, "d", 1);
            copy.apply("origin", "box", "linux", &from.changes(0).unwrap().encode().unwrap(), true, true).unwrap();
            copy.copies("origin").unwrap()
        };
        assert_eq!(threads.len(), 2);
    }

    #[test]
    fn a_server_refuses_its_own_log() {
        let (_folder, store) = store();
        add_thread(&store, "a", 1);
        let own = store.changes(0).unwrap().encode().unwrap();
        assert!(store.apply("me", "box", "linux", &own, false, true).is_err());
    }

    #[test]
    fn a_copy_passed_on_keeps_its_origins_changes_and_tombstones() {
        let (_a, a) = store();
        let (_b, b) = store();
        let (_c, c) = store();
        add_thread(&a, "kept", 2);
        add_thread(&a, "gone", 2);
        carry(&a, "a", true, &b);
        a.delete_thread("gone").unwrap();
        carry(&a, "a", true, &b);

        carry(&b, "a", false, &c);

        assert_eq!(c.origin_watermarks().unwrap(), b.origin_watermarks().unwrap());
        let (_, threads) = c.copies("a").unwrap();
        assert_eq!(threads.iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), vec!["kept"]);
        assert_eq!(c.copied_items("a", "kept").unwrap().len(), 2);
        assert!(c.copied_items("a", "gone").unwrap().is_empty());
        let tombstones = set(&c.copied_changes("a", 0, None).unwrap()).tombstones;
        assert_eq!(tombstones.iter().map(|tombstone| tombstone.id.as_str()).collect::<Vec<_>>(), vec!["gone"]);
    }

    #[test]
    fn the_media_shown_is_what_the_threads_left_show_their_own_and_the_copies() {
        let shows = |store: &Store, thread_id: &str, media: &[(&str, Option<&str>)]| {
            let media: Vec<_> = media
                .iter()
                .map(|(id, poster)| serde_json::json!({ "id": id, "src": id, "video": false, "size": 1, "poster": poster }))
                .collect();
            let item = serde_json::json!({
                "id": format!("{thread_id}-shows"), "seq": 9, "rev": 9, "created_at": 0.0,
                "type": "assistant", "text": "Look", "media": media
            });
            store.save_item(thread_id, &serde_json::from_value(item).unwrap()).unwrap();
        };
        let (_a, a) = store();
        let (_b, b) = store();
        add_thread(&a, "kept", 1);
        add_thread(&a, "gone", 1);
        shows(&a, "kept", &[("video.mp4", Some("poster.png"))]);
        shows(&a, "gone", &[("gone.png", None)]);
        add_thread(&b, "own", 1);
        shows(&b, "own", &[("own.png", None)]);
        b.save_media("own", "photo.jpg").unwrap();
        carry(&a, "a", true, &b);
        let shown = |store: &Store| {
            let mut shown: Vec<String> = store.shown_media().unwrap().into_iter().collect();
            shown.sort();
            shown
        };
        assert_eq!(shown(&b), ["gone.png", "own.png", "photo.jpg", "poster.png", "video.mp4"]);

        a.delete_thread("gone").unwrap();
        carry(&a, "a", true, &b);
        b.delete_thread("own").unwrap();

        assert_eq!(shown(&b), ["poster.png", "video.mp4"]);
    }

    #[test]
    fn a_copy_tells_which_thread_ids_are_another_servers() {
        let (_a, a) = store();
        let (_b, b) = store();
        add_thread(&a, "1b949867-aaaa", 1);
        carry(&a, "a", true, &b);

        assert!(b.copies_thread("1b949867").unwrap());
        assert!(b.copies_thread("1b949867-aaaa").unwrap());
        assert!(!b.copies_thread("1b949868").unwrap());
        assert!(!a.copies_thread("1b949867").unwrap(), "a server's own threads aren't copies");
    }

    #[test]
    fn usage_is_copied_and_counted_by_its_origin() {
        let (_a, a) = store();
        let (_b, b) = store();
        a.connection()
            .execute(
                "INSERT INTO usage (at, thread_id, project_id, agent, model, input, cache_read, cache_write, output,
                                    agent_account)
                 VALUES (10, 't', 'p', 'codex', 'gpt-6', 5, 0, 0, 7, 'codex')",
                [],
            )
            .unwrap();
        carry(&a, "a", true, &b);

        assert!(b.usage(0.0, 100.0, 3600, 0).unwrap().is_empty());
        let copied = b.usage_of(Some("a"), 0.0, 100.0, 3600, 0).unwrap();
        assert_eq!((copied[0].tokens.input, copied[0].tokens.output), (5, 7));
        assert!(b.usage_of(Some("other"), 0.0, 100.0, 3600, 0).unwrap().is_empty());
    }

    #[test]
    fn activity_is_copied_counted_by_its_origin_and_passed_on() {
        use motile_protocol::wire::{
            ActionRecord, ActorKind, ClientForm, ClientInfo, ClientKind, ClientRecord, EngagedRecord, TurnRecord,
        };
        let (_a, a) = store();
        let (_b, b) = store();
        let (_c, c) = store();
        let ipad = ClientInfo {
            kind: ClientKind::Ios,
            system: "ipados".into(),
            form: ClientForm::Tablet,
            version: "1".into(),
        };
        a.save_client(&ClientRecord { device: "ipad".into(), client: ipad, seen_at: 5.0, connected: false }).unwrap();
        let turn: TurnRecord = serde_json::from_value(serde_json::json!({
            "id": "end", "thread_id": "t", "project_id": "p", "agent": "codex", "agent_account": "", "model": "gpt-6",
            "effort": "", "access": "full", "starter": "user", "device": "ipad", "started_at": 10.0, "ended_at": 40.0,
            "outcome": "done", "waited_secs": 0.0, "asks": 0, "steers": 1, "tools": 4, "agents": 0, "subagents": 0,
            "output_tokens": 90, "reasoning_tokens": 30, "fast": null
        }))
        .unwrap();
        a.save_turn(&turn).unwrap();
        let action = ActionRecord {
            at: 12.0,
            actor: ActorKind::User,
            device: Some("ipad".into()),
            feature: "thread.archive".into(),
            variant: String::new(),
            thread_id: "t".into(),
            project_id: "p".into(),
            path: None,
            rtt_ms: None,
        };
        a.save_action(&action).unwrap();
        let stretch = EngagedRecord { device: String::new(), project_id: "p".into(), started_at: 20.0, ended_at: 50.0 };
        a.save_engaged("ipad", &[stretch]).unwrap();
        carry(&a, "a", true, &b);
        carry(&b, "a", false, &c);

        for copy in [&b, &c] {
            assert!(copy.activity_of(None, 0.0, 100.0, 3600, 0).unwrap().turns.is_empty());
            let copied = copy.activity_of(Some("a"), 0.0, 100.0, 3600, 0).unwrap();
            let turns: Vec<_> = copied
                .turns
                .iter()
                .map(|bucket| (bucket.turns, bucket.steers, bucket.tools, bucket.reasoning_tokens))
                .collect();
            assert_eq!(turns, [(1, 1, 4, 30)]);
            assert_eq!(copied.actions[0].feature, "thread.archive");
            assert_eq!(copied.clients[0].client.form, ClientForm::Tablet);
            assert_eq!(copied.engaged[0].device, "ipad");
            assert_eq!(copied.engaged[0].spans, [[20, 50]]);
        }
    }

    fn copied_ids(store: &Store, origin: &str) -> Vec<String> {
        let mut ids: Vec<String> = store.copies(origin).unwrap().1.into_iter().map(|thread| thread.id).collect();
        ids.sort();
        ids
    }

    #[test]
    fn a_deleted_copy_goes_from_every_copy_and_never_comes_back() {
        let (_r, removed) = store();
        let (_a, a) = store();
        let (_b, b) = store();
        let (_c, c) = store();
        add_thread(&removed, "kept", 1);
        add_thread(&removed, "gone", 2);
        add_thread(&removed, "agent", 1);
        removed.connection().execute("UPDATE threads SET parent_thread = 'gone' WHERE id = 'agent'", []).unwrap();
        for store in [&a, &b] {
            carry(&removed, "r", true, store);
        }

        assert!(a.delete_copy("nobody", "gone").is_err(), "a has no copy of that server");
        assert_eq!(a.delete_copy("r", "gone").unwrap(), ["gone", "agent"]);
        assert_eq!(copied_ids(&a, "r"), ["kept"]);
        assert!(a.copied_items("r", "gone").unwrap().is_empty());
        assert!(a.search_threads_with("reply 1", 10, &["r".to_string()]).unwrap().is_empty());

        carry(&a, "a", true, &b);
        assert_eq!(copied_ids(&b, "r"), ["kept"]);
        assert!(b.copied_items("r", "gone").unwrap().is_empty());

        let rebuilt = removed.changes(0).unwrap().encode().unwrap();
        b.apply("r", "box", "linux", &rebuilt, true, true).unwrap();
        a.apply("r", "box", "linux", &rebuilt, true, true).unwrap();
        assert_eq!(copied_ids(&b, "r"), ["kept"], "a copy made again leaves the deleted thread out");
        assert_eq!(copied_ids(&a, "r"), ["kept"]);

        carry(&removed, "r", true, &c);
        assert_eq!(copied_ids(&c, "r"), ["agent", "gone", "kept"]);
        carry(&b, "a", false, &c);
        assert_eq!(copied_ids(&c, "r"), ["kept"], "the deletion is passed on with a copy of a's log");
        assert!(c.copied_items("r", "agent").unwrap().is_empty());
    }

    #[test]
    fn a_search_finds_a_removed_servers_threads_only_when_asked_to() {
        let (_a, a) = store();
        let (_b, b) = store();
        add_thread(&a, "far", 1);
        add_thread(&b, "near", 1);
        carry(&a, "a", true, &b);

        let own = b.search_threads_with("reply 0", 10, &[]).unwrap();
        assert_eq!(own.iter().map(|found| found.thread_id.as_str()).collect::<Vec<_>>(), vec!["near"]);
        let both = b.search_threads_with("reply 0", 10, &["a".to_string()]).unwrap();
        let origins: Vec<_> = both.iter().map(|found| (found.thread_id.as_str(), found.origin.as_deref())).collect();
        assert!(origins.contains(&("far", Some("a"))) && origins.contains(&("near", None)), "{origins:?}");
    }

    #[test]
    fn dropping_an_origin_leaves_no_copy_of_it() {
        let (_a, a) = store();
        let (_b, b) = store();
        add_thread(&a, "t", 2);
        carry(&a, "a", true, &b);

        b.drop_origins(&["a".to_string()]).unwrap();

        assert!(b.origin_watermarks().unwrap().is_empty());
        assert_eq!(b.copies("a").unwrap().1.len(), 0);
        assert!(b.copied_items("a", "t").unwrap().is_empty());
    }

    #[test]
    fn a_copied_project_says_where_its_repository_was_cloned_from() {
        let (folder, store) = store();
        let repository = folder.path().join("motile");
        std::fs::create_dir_all(repository.join(".git")).unwrap();
        std::fs::write(
            repository.join(".git/config"),
            "[remote \"origin\"]\n\turl = git@github.com:owner/motile.git\n",
        )
        .unwrap();
        store
            .connection()
            .execute("INSERT INTO projects (id, path, created_at) VALUES ('p', ?1, 0)", [repository.to_string_lossy()])
            .unwrap();

        let projects = set(&store.changes(0).unwrap()).projects;

        assert_eq!(projects[0].value.origin.as_deref(), Some("github.com/owner/motile"));
    }

    #[test]
    fn a_database_from_before_the_log_has_its_rows_numbered() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in crate::store::MIGRATIONS.iter().take(17).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            connection
                .execute_batch(
                    "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at)
                     VALUES ('t', 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0);
                     INSERT INTO items (thread_id, id, seq, rev, payload)
                     VALUES ('t', 'i', 0, 1, '{\"id\":\"i\",\"seq\":0,\"rev\":1,\"created_at\":0,\"type\":\"assistant\",\"text\":\"Hi\"}');",
                )
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let changes = set(&store.changes(0).unwrap());
        assert_eq!((changes.threads[0].change, changes.items[0].change), (1, 2));
        assert_eq!(store.watermark().unwrap().change, 2);
        add_thread(&store, "u", 0);
        assert_eq!(store.watermark().unwrap().change, 3);
    }

    #[test]
    fn bots_the_log_passed_over_go_in_it_and_every_copy_is_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        let uploaded = {
            let connection = Connection::open(&path).unwrap();
            for (index, migration) in crate::store::MIGRATIONS.iter().take(50).enumerate() {
                connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            connection
                .execute_batch(
                    "INSERT INTO bots (id, chat_id, name, shape, color, time_zone, created_at, updated_at)
                     VALUES ('scout', 'chat', 'Scout', 'round', 'blue', 'UTC', 0, 0);
                     INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at, updated_at,
                                          bot_id)
                     VALUES ('chat', 'Scout', 'user', 'bot:scout', '/tmp', 'claude', 'full', 0, 0, 'scout');
                     INSERT INTO items (thread_id, id, seq, rev, payload)
                     VALUES ('chat', 'i', 0, 1, '{\"id\":\"i\",\"seq\":0,\"rev\":1,\"created_at\":0,\"type\":\"assistant\",\"text\":\"Hi\"}');
                     INSERT INTO bot_memory_versions (bot_id, path, text, by, saved_at)
                     VALUES ('scout', 'MEMORY.md', '- Hi', '\"user\"', 0);
                     INSERT INTO origins (id, log_id, change, name, platform) VALUES ('other', 'log', 40, 'box', 'linux');",
                )
                .unwrap();
            connection.query_row("SELECT change FROM sync", [], |row| row.get::<_, i64>(0)).unwrap() as u64
        };
        let store = Store::open(&path).unwrap();

        let changes = set(&store.changes(uploaded).unwrap());
        assert_eq!(changes.bots.iter().map(|logged| logged.value.id.as_str()).collect::<Vec<_>>(), ["scout"]);
        assert_eq!(changes.chats.iter().map(|logged| logged.value.thread.id.as_str()).collect::<Vec<_>>(), ["chat"]);
        assert_eq!(changes.items.len(), 1);
        assert_eq!(changes.memory.len(), 1);
        assert_eq!(store.origin_watermark("other").unwrap().unwrap().change, 40);
        assert_eq!(store.origin_wanted("other").unwrap().unwrap().change, 0);
    }

    #[test]
    fn a_copy_hands_out_its_log_no_further_than_asked() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_thread(&from, "plain", 3);
        carry(&from, "origin", true, &to);
        let have = to.origin_watermark("origin").unwrap().unwrap().change;

        let part = to.copied_changes("origin", 0, Some(have - 1)).unwrap();

        assert_eq!((part.up_to, part.more), (have - 1, false));
        assert!(part.set.items.iter().all(|logged| logged.change < have));
    }

    #[test]
    fn a_copy_read_again_from_an_older_log_doesnt_bring_back_a_bot_it_heard_was_deleted() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_bot(&from, "scout");
        let older = from.changes(0).unwrap().encode().unwrap();
        carry(&from, "origin", true, &to);
        from.delete_thread("scout-chat").unwrap();
        from.delete_bot("scout").unwrap();
        carry(&from, "origin", true, &to);
        to.connection().execute("UPDATE origins SET reread = 0", []).unwrap();

        to.apply("origin", "build-box", "linux", &older, false, true).unwrap();

        assert!(to.copied_bots("origin").unwrap().is_empty());
        assert!(to.copied_chat("origin", "scout-chat").unwrap().is_none());
    }

    #[test]
    fn a_copy_read_again_fills_in_what_it_dropped_and_serves_what_it_had_meanwhile() {
        let (_folder, from) = store();
        let (_other, to) = store();
        let (_third, third) = store();
        add_bot(&from, "scout");
        add_thread(&from, "plain", 1);
        carry(&from, "origin", true, &to);
        let have = to.origin_watermark("origin").unwrap().unwrap().change;
        to.connection()
            .execute_batch(
                "DELETE FROM copied_bots; DELETE FROM copied_chats; DELETE FROM copied_memory;
                 UPDATE origins SET reread = 0;",
            )
            .unwrap();

        let served = set(&to.copied_changes("origin", 0, None).unwrap());
        assert_eq!(served.threads.iter().map(|logged| logged.value.id.as_str()).collect::<Vec<_>>(), ["plain"]);
        carry(&to, "origin", false, &third);
        assert_eq!(third.origin_watermark("origin").unwrap().unwrap().change, have);

        carry(&from, "origin", true, &to);
        assert_eq!(copied::<CopiedBot>(&to, "copied_bots", "origin").len(), 1);
        assert_eq!(copied::<CopiedMemoryVersion>(&to, "copied_memory", "origin").len(), 1);
        assert!(to.origin_rereads().unwrap().is_empty());
        assert_eq!(to.origin_watermark("origin").unwrap().unwrap().change, have);

        let (_fourth, fourth) = store();
        fourth.apply("origin", "box", "linux", &from.changes(0).unwrap().encode().unwrap(), false, false).unwrap();
        assert_eq!(
            fourth.origin_wanted("origin").unwrap().unwrap().change,
            0,
            "a batch that may lack bots is read again"
        );
        carry(&from, "origin", true, &fourth);
        assert!(fourth.origin_rereads().unwrap().is_empty());
    }

    #[test]
    fn a_bot_made_again_after_it_was_deleted_reaches_every_copy_with_only_its_new_memory() {
        let (_folder, from) = store();
        let (_other, kept) = store();
        let (_third, fresh) = store();
        add_bot(&from, "scout");
        carry(&from, "origin", true, &kept);
        let mut bot = from.load_bots().unwrap().remove(0);
        from.delete_bot("scout").unwrap();
        from.delete_memory_of("scout").unwrap();
        from.delete_thread("scout-chat").unwrap();
        bot.chat_id = "scout-chat-2".to_string();
        from.save_bot(&bot).unwrap();
        add_thread(&from, "scout-chat-2", 1);
        from.connection()
            .execute(
                "INSERT INTO bot_memory_versions (bot_id, path, text, by, saved_at) VALUES ('scout', 'MEMORY.md', '- Again', '\"user\"', 1)",
                [],
            )
            .unwrap();

        carry(&from, "origin", true, &kept);
        carry(&from, "origin", true, &fresh);

        for copy in [&kept, &fresh] {
            let bots: Vec<CopiedBot> = copied(copy, "copied_bots", "origin");
            assert_eq!(bots.iter().map(|bot| bot.chat_id.as_str()).collect::<Vec<_>>(), ["scout-chat-2"]);
            let memory: Vec<CopiedMemoryVersion> = copied(copy, "copied_memory", "origin");
            assert_eq!(memory.iter().filter_map(|version| version.text.as_deref()).collect::<Vec<_>>(), ["- Again"]);
        }
    }

    fn add_bot(store: &Store, id: &str) {
        let bot = crate::bots::BotRecord {
            id: id.to_string(),
            chat_id: format!("{id}-chat"),
            name: "Scout".to_string(),
            description: String::new(),
            face: Default::default(),
            time_zone: "UTC".to_string(),
            asleep_at: None,
            woke_at: None,
            muted: false,
            created_at: 0.0,
            updated_at: 0.0,
        };
        store.save_bot(&bot).unwrap();
        add_thread(store, &bot.chat_id, 2);
        store.connection().execute("UPDATE threads SET bot_id = ?1 WHERE id = ?2", [id, &bot.chat_id]).unwrap();
        store.save_routine(&crate::routines::tidy_memory(id, "UTC", 0.0)).unwrap();
        let page = Page {
            id: format!("{id}-page"),
            slug: "deploys".to_string(),
            title: "Deploys".to_string(),
            description: String::new(),
            updated_at: 0.0,
            updated_by: None,
            version: 1,
        };
        store.save_page(&crate::pages::PageRecord { bot_id: id.to_string(), page }).unwrap();
        store.set_page_state(&format!("{id}-page"), &serde_json::json!({"tab": 2})).unwrap();
        store
            .connection()
            .execute(
                "INSERT INTO bot_memory_versions (bot_id, path, text, by, saved_at) VALUES (?1, 'MEMORY.md', '- Hi', '\"user\"', 0)",
                [id],
            )
            .unwrap();
    }

    fn copied<T: serde::de::DeserializeOwned>(store: &Store, table: &str, origin: &str) -> Vec<T> {
        let connection = store.connection();
        let mut statement = connection.prepare(&format!("SELECT payload FROM {table} WHERE origin = ?1")).unwrap();
        let payloads = statement.query_map([origin], |row| row.get::<_, String>(0)).unwrap();
        payloads.map(|payload| serde_json::from_str(&payload.unwrap()).unwrap()).collect()
    }

    #[test]
    fn a_bot_with_its_chat_routines_pages_and_memory_reaches_a_copy_and_goes_on_to_a_third() {
        let (_folder, from) = store();
        let (_other, to) = store();
        let (_third, third) = store();
        add_bot(&from, "scout");

        carry(&from, "origin", true, &to);
        carry(&to, "origin", false, &third);

        for copy in [&to, &third] {
            let bots: Vec<CopiedBot> = copied(copy, "copied_bots", "origin");
            assert_eq!(bots.len(), 1);
            assert_eq!(
                bots[0].routines.iter().map(|routine| routine.name.as_str()).collect::<Vec<_>>(),
                ["Tidy memory"]
            );
            assert_eq!(bots[0].pages[0].page.slug, "deploys");
            assert_eq!(bots[0].pages[0].state, serde_json::json!({"tab": 2}));
            let chats: Vec<CopiedChat> = copied(copy, "copied_chats", "origin");
            assert_eq!(chats[0].bot_id.as_deref(), Some("scout"));
            assert_eq!(copy.copied_items("origin", "scout-chat").unwrap().len(), 2);
            let memory: Vec<CopiedMemoryVersion> = copied(copy, "copied_memory", "origin");
            assert_eq!(memory[0].text.as_deref(), Some("- Hi"));
            let (_, threads) = copy.copies("origin").unwrap();
            assert!(threads.is_empty(), "a bot's chat isn't listed as a thread");
        }
    }

    #[test]
    fn a_routine_logs_its_bot_again_only_for_what_a_copy_keeps() {
        let (_folder, store) = store();
        add_bot(&store, "scout");
        let mut routine = store.load_routines().unwrap().remove(0);

        let before = store.watermark().unwrap().change;
        routine.routine.next_run_at = Some(100.0);
        routine.due_at = Some(90.0);
        store.save_routine(&routine).unwrap();
        assert_eq!(store.watermark().unwrap().change, before, "running on schedule logs nothing");

        routine.routine.enabled = false;
        store.save_routine(&routine).unwrap();
        let changed = set(&store.changes(before).unwrap());
        assert_eq!(changed.bots.len(), 1);
        assert!(!changed.bots[0].value.routines[0].enabled);
        assert_eq!(changed.bots[0].value.routines[0].next_run_at, None);
    }

    #[test]
    fn a_deleted_bot_and_group_chat_leave_the_copies_as_removals_an_older_server_never_reads() {
        let (_folder, from) = store();
        let (_other, to) = store();
        add_bot(&from, "scout");
        let group = crate::groups::GroupRecord {
            id: "crew".to_string(),
            chat_id: "crew-chat".to_string(),
            title: String::new(),
            members: vec!["scout".to_string(), "ledger".to_string()],
            asleep_at: None,
            woke_at: None,
            muted: false,
            created_at: 0.0,
            updated_at: 0.0,
        };
        from.save_group(&group).unwrap();
        carry(&from, "origin", true, &to);
        let groups: Vec<CopiedGroup> = copied(&to, "copied_groups", "origin");
        assert_eq!(groups[0].members, ["scout", "ledger"]);

        let after = from.watermark().unwrap().change;
        from.delete_bot("scout").unwrap();
        from.delete_thread("scout-chat").unwrap();
        from.delete_group("crew").unwrap();
        let deleted = set(&from.changes(after).unwrap());
        assert_eq!(
            deleted.removed.iter().map(|removal| removal.kind).collect::<Vec<_>>(),
            [RemovalKind::Bot, RemovalKind::Group]
        );
        assert_eq!(
            deleted.tombstones.iter().map(|tombstone| tombstone.id.as_str()).collect::<Vec<_>>(),
            ["scout-chat"]
        );
        carry(&from, "origin", true, &to);

        assert!(copied::<CopiedBot>(&to, "copied_bots", "origin").is_empty());
        assert!(copied::<CopiedGroup>(&to, "copied_groups", "origin").is_empty());
        assert!(copied::<CopiedChat>(&to, "copied_chats", "origin").is_empty());
        assert!(copied::<CopiedMemoryVersion>(&to, "copied_memory", "origin").is_empty());
        assert!(to.copied_items("origin", "scout-chat").unwrap().is_empty());
    }
}
