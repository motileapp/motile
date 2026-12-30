//! What a question is looked up in beside the messages' letters (`item_search`): where each message is, its
//! words too short for that, and the copied items with highlights. Written with each item. What was there
//! before, and what a server gone back to an older version wrote meanwhile, is filled in behind.

use motile_protocol::ask::short_words;
use motile_protocol::wire::{Actor, Item, ItemKind};
use rusqlite::{Connection, OptionalExtension, params};

use crate::store::Store;

/// Set once the copies from before `copied_highlights` were read for highlights.
const HIGHLIGHTS_FILLED: &str = "copied_highlights_filled";
/// What a batch reads before it writes, so that other writes wait for a few messages at most.
const BATCH_MESSAGES: usize = 300;
const BATCH_ROWS: usize = 2000;

/// The server's own items, or its copies of other servers'.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Own,
    Copied,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Own, Source::Copied];

    pub fn items(self) -> &'static str {
        match self {
            Source::Own => "items",
            Source::Copied => "copied_items",
        }
    }

    pub fn letters(self) -> &'static str {
        match self {
            Source::Own => "item_search",
            Source::Copied => "copied_item_search",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Source::Own => "item_words",
            Source::Copied => "copied_item_words",
        }
    }

    pub fn places(self) -> &'static str {
        match self {
            Source::Own => "item_places",
            Source::Copied => "copied_item_places",
        }
    }

    fn origin(self) -> &'static str {
        match self {
            Source::Own => "''",
            Source::Copied => "origin",
        }
    }

    /// The messages the search finds that have no place yet.
    fn missing(self) -> String {
        format!("FROM {}_docsize WHERE id NOT IN (SELECT message FROM {})", self.letters(), self.places())
    }
}

/// Whether the user wrote it, and what it says, when it is a message of the thread's own.
fn message(item: &Item) -> Option<(bool, &str)> {
    if item.parent.is_some() {
        return None;
    }
    match &item.kind {
        ItemKind::User { text, by, .. } => Some((matches!(by, Actor::User { .. } | Actor::Unknown), text)),
        ItemKind::Assistant { text } => Some((false, text)),
        _ => None,
    }
}

/// Keeps where the item in row `row` is, as it reads now.
pub fn keep(
    connection: &Connection,
    source: Source,
    row: i64,
    origin: &str,
    thread_id: &str,
    item: &Item,
) -> rusqlite::Result<()> {
    if source == Source::Copied {
        keep_highlighted(connection, origin, thread_id, item)?;
    }
    let Some((user, text)) = message(item) else { return Ok(()) };
    let mut number =
        connection.prepare_cached("SELECT number FROM message_threads WHERE origin = ?1 AND thread_id = ?2")?;
    let known = number.query_row([origin, thread_id], |row| row.get::<_, i64>(0)).optional()?;
    let thread = match known {
        Some(thread) => thread,
        None => connection.query_row(
            "INSERT INTO message_threads (origin, thread_id) VALUES (?1, ?2) RETURNING number",
            [origin, thread_id],
            |row| row.get(0),
        )?,
    };
    connection
        .prepare_cached(&format!(
            "INSERT OR REPLACE INTO {} (message, thread, seq, user, at) VALUES (?1, ?2, ?3, ?4, ?5)",
            source.places()
        ))?
        .execute(params![row, thread, item.seq as i64, user, item.created_at as i64])?;
    let table = source.words();
    connection.prepare_cached(&format!("DELETE FROM {table} WHERE rowid = ?1"))?.execute([row])?;
    let words = short_words(text);
    if !words.is_empty() {
        connection
            .prepare_cached(&format!("INSERT INTO {table} (rowid, words) VALUES (?1, ?2)"))?
            .execute(params![row, words.join(" ")])?;
    }
    Ok(())
}

fn keep_highlighted(connection: &Connection, origin: &str, thread_id: &str, item: &Item) -> rusqlite::Result<()> {
    let change = match item.highlights.is_empty() {
        true => "DELETE FROM copied_highlights WHERE origin = ?1 AND thread_id = ?2 AND id = ?3",
        false => "INSERT OR IGNORE INTO copied_highlights (origin, thread_id, id) VALUES (?1, ?2, ?3)",
    };
    connection.prepare_cached(change)?.execute([origin, thread_id, &item.id])?;
    Ok(())
}

/// Fills in what isn't kept yet, in the background.
pub fn fill_soon(hub: &std::sync::Arc<crate::hub::Hub>) {
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = hub.store().fill_message_index() {
            tracing::error!("couldn't read the earlier messages for Ask AI: {error:#}");
        }
    });
}

impl Store {
    /// Whether messages or copied highlights from before are still to be read.
    pub fn message_index_fills(&self) -> rusqlite::Result<bool> {
        if self.setting(HIGHLIGHTS_FILLED).is_none() {
            return Ok(true);
        }
        let connection = self.reader();
        for source in Source::ALL {
            let some = format!("SELECT EXISTS (SELECT 1 {})", source.missing());
            if connection.query_row(&some, [], |row| row.get(0))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn fill_message_index(&self) -> rusqlite::Result<()> {
        for source in Source::ALL {
            let missing: Vec<i64> = {
                let connection = self.reader();
                let mut statement = connection.prepare(&format!("SELECT id {} ORDER BY id DESC", source.missing()))?;
                statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for rows in missing.chunks(BATCH_MESSAGES) {
                self.fill_messages(source, rows)?;
            }
        }
        if self.setting(HIGHLIGHTS_FILLED).is_some() {
            return Ok(());
        }
        let mut after = i64::MIN;
        while let Some(last) = self.fill_highlights(after)? {
            after = last;
        }
        self.set_setting(HIGHLIGHTS_FILLED, Some("1"))
    }

    /// Reads the messages before writes wait, and writes those that no one wrote meanwhile.
    fn fill_messages(&self, source: Source, rows: &[i64]) -> rusqlite::Result<()> {
        let mut read = Vec::with_capacity(rows.len());
        {
            let connection = self.reader();
            let mut statement = connection.prepare(&format!(
                "SELECT {}, thread_id, payload FROM {} WHERE rowid = ?1",
                source.origin(),
                source.items()
            ))?;
            for row in rows {
                let found = statement
                    .query_row([row], |found| {
                        let item = serde_json::from_str::<Item>(found.get_ref(2)?.as_str()?).ok();
                        Ok((found.get::<_, String>(0)?, found.get::<_, String>(1)?, item))
                    })
                    .optional()?;
                if let Some((origin, thread_id, Some(item))) = found {
                    read.push((*row, origin, thread_id, item));
                }
            }
        }
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        {
            // Its row may be gone by now, or hold another item.
            let mut still = transaction.prepare(&format!(
                "SELECT 1 FROM {items} WHERE rowid = ?1 AND thread_id = ?2 AND id = ?3
                     AND NOT EXISTS (SELECT 1 FROM {places} WHERE message = ?1)",
                items = source.items(),
                places = source.places()
            ))?;
            for (row, origin, thread_id, item) in &read {
                if still.exists(params![row, thread_id, item.id])? {
                    keep(&transaction, source, *row, origin, thread_id, item)?;
                }
            }
        }
        transaction.commit()
    }

    /// Notes which of the next copied items after the row `after` have highlights, and answers with the
    /// last row it read.
    fn fill_highlights(&self, after: i64) -> rusqlite::Result<Option<i64>> {
        let (mut last, mut found) = (None, Vec::new());
        {
            let connection = self.reader();
            let mut statement = connection.prepare(
                r#"SELECT rowid, instr(payload, '"highlights":[') > 0 FROM copied_items WHERE rowid > ?1 ORDER BY rowid"#,
            )?;
            let mut rows = statement.query([after])?;
            for _ in 0..BATCH_ROWS {
                let Some(row) = rows.next()? else { break };
                last = Some(row.get(0)?);
                if row.get(1)? {
                    found.extend(last);
                }
            }
        }
        if !found.is_empty() {
            let connection = self.connection();
            let mut note = connection.prepare(
                "INSERT OR IGNORE INTO copied_highlights (origin, thread_id, id)
                 SELECT origin, thread_id, id FROM copied_items
                 WHERE rowid = ?1 AND json_array_length(payload, '$.highlights') > 0",
            )?;
            for row in found {
                note.execute([row])?;
            }
        }
        Ok(last)
    }
}
