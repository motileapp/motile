//! Forks in the database: a fork holds only its own items, and those before them are read from the
//! threads it was forked from. A fork that changes one of those keeps a copy of it, which it reads in
//! its place. Once a thread is deleted, the fork that shows the most of it takes over what the forks
//! still show.

use motile_protocol::wire::{ForkedFrom, HistoryPart, Item};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, named_params, params};
use serde::{Deserialize, Serialize};

use crate::store::{Continuation, Store, as_text, from_text};

/// Up to where a session is forked.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ForkAt {
    Latest,
    /// With this message, or this turn, and nothing after it.
    Through(String),
    /// With what came before this message.
    Before(String),
}

/// The session a fork's first turn goes on from.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SessionFork {
    pub session_id: String,
    pub at: ForkAt,
}

/// Where a turn ended in its agent's session.
#[derive(Clone, PartialEq, Debug)]
pub struct TurnMark {
    pub continuation: Continuation,
    pub session_id: String,
    pub through: Option<String>,
    pub before: Option<String>,
}

impl TurnMark {
    /// Where to fork the session so that it ends with the turn, if that is still known.
    pub fn fork(self) -> Option<SessionFork> {
        let at = match (self.through, self.before) {
            (Some(through), _) => ForkAt::Through(through),
            (None, None) => ForkAt::Latest,
            (None, Some(before)) if before.is_empty() => return None,
            (None, Some(before)) => ForkAt::Before(before),
        };
        Some(SessionFork { session_id: self.session_id, at })
    }
}

/// A run of a thread's items that one thread holds, from one position through another.
#[derive(Debug, PartialEq)]
pub struct Span {
    pub holder: String,
    from: i64,
    through: i64,
    /// The revision no item of it is past, for a thread's that isn't the reading one's.
    pub rev: Option<u64>,
}

impl Span {
    /// The positions it runs from and through.
    pub fn range(&self) -> (i64, i64) {
        (self.from, self.through)
    }

    pub fn holds(&self, seq: u64) -> bool {
        (self.from..=self.through).contains(&as_position(seq))
    }
}

/// Where the thread's items are, oldest first: its own come last.
pub fn spans(connection: &Connection, thread_id: &str) -> rusqlite::Result<Vec<Span>> {
    let forked_from: Option<String> = connection
        .prepare_cached("SELECT forked_from FROM threads WHERE id = ?1")?
        .query_row([thread_id], |row| row.get(0))
        .optional()?
        .flatten();
    let forked_from = forked_from.and_then(|json| serde_json::from_str::<ForkedFrom>(&json).ok());
    let mut spans = Vec::new();
    let mut from = 0;
    for part in forked_from.iter().flat_map(|forked| forked.history.iter().map(|part| (part, forked.rev))) {
        let (HistoryPart { thread_id, through }, rev) = part;
        let through = as_position(*through);
        spans.push(Span { holder: thread_id.clone(), from, through, rev: Some(rev) });
        from = through + 1;
    }
    spans.push(Span { holder: thread_id.to_string(), from, through: i64::MAX, rev: None });
    Ok(spans)
}

fn as_position(seq: u64) -> i64 {
    seq.min(i64::MAX as u64) as i64
}

/// The thread's items that `filter` picks from the position `from` through `through`, in order or from
/// the last back, until `each` answers false. `columns` are read before the item's `seq`.
pub fn walk(
    connection: &Connection,
    thread_id: &str,
    (columns, filter): (&str, &str),
    (from, through): (u64, u64),
    back: bool,
    each: &mut dyn FnMut(&Row, &Span) -> rusqlite::Result<bool>,
) -> rusqlite::Result<()> {
    walk_in(connection, "items", thread_id, (columns, filter), (from, through), back, each)
}

/// The same of `table`, which holds some of the items by their threads and positions.
pub fn walk_in(
    connection: &Connection,
    table: &str,
    thread_id: &str,
    (columns, filter): (&str, &str),
    (from, through): (u64, u64),
    back: bool,
    each: &mut dyn FnMut(&Row, &Span) -> rusqlite::Result<bool>,
) -> rusqlite::Result<()> {
    // One look at the database, so that nothing is handed on between two spans.
    let connection = &connection.unchecked_transaction()?;
    let mut spans = spans(connection, thread_id)?;
    if back {
        spans.reverse();
    }
    let order = if back { "ORDER BY seq DESC" } else { "ORDER BY seq" };
    let of = |holder: &str| {
        format!(
            "SELECT {columns}, seq FROM {table} AS items WHERE thread_id = {holder} AND seq >= :from AND seq <= :through AND {filter}"
        )
    };
    let own = format!("{} {order}", of(":thread"));
    // What the fork keeps a changed copy of is read from it alone.
    let shared = format!(
        "{} AND NOT EXISTS (SELECT 1 FROM items AS changed WHERE changed.thread_id = :thread AND changed.id = items.id)
         UNION ALL {} {order}",
        of(":holder"),
        of(":thread")
    );
    for span in &spans {
        let (from, through) = (span.from.max(as_position(from)), span.through.min(as_position(through)));
        if from > through {
            continue;
        }
        let bounds: &[(&str, &dyn ToSql)] = named_params! {":thread": thread_id, ":from": from, ":through": through};
        let mut statement = connection.prepare(if span.rev.is_some() { &shared } else { &own })?;
        for (name, value) in bounds {
            statement.raw_bind_parameter(*name, value)?;
        }
        if span.rev.is_some() {
            statement.raw_bind_parameter(":holder", &span.holder)?;
        }
        let mut rows = statement.raw_query();
        while let Some(row) = rows.next()? {
            if !each(row, span)? {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// The item in `payload` as the thread that reads it through `span` has it.
pub fn read(payload: &str, span: &Span) -> Option<Item> {
    let mut item: Item = serde_json::from_str(payload).ok()?;
    if let Some(rev) = span.rev
        && as_position(item.seq) <= span.through
    {
        item.rev = item.rev.min(rev);
    }
    Some(item)
}

/// The history of `reader` once `heir` holds what `gone` did.
fn handed_on(history: &[HistoryPart], gone: &str, heir: &str, reader: &str) -> Vec<HistoryPart> {
    let mut parts: Vec<HistoryPart> = Vec::new();
    for part in history {
        let holder = if part.thread_id == gone { heir } else { part.thread_id.as_str() };
        match parts.last_mut().filter(|last| last.thread_id == holder) {
            Some(last) => last.through = part.through,
            None => parts.push(HistoryPart { thread_id: holder.to_string(), through: part.through }),
        }
    }
    // What it holds itself right before its own items needs no part.
    parts.pop_if(|last| last.thread_id == reader);
    parts
}

impl Store {
    /// Sets where the thread was forked, which `save_thread` leaves as it is.
    pub fn save_forked_from(&self, thread_id: &str, forked_from: &ForkedFrom) -> rusqlite::Result<()> {
        write_forked_from(&self.connection(), thread_id, forked_from)
    }

    /// Notes how far the fork was merged back, and whether a turn ended since.
    pub fn save_merged(&self, thread_id: &str, merged_through: u64, unmerged: bool) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE threads SET forked_from = json_set(forked_from, '$.merged_through', ?2, '$.unmerged', json(?3))
             WHERE id = ?1 AND forked_from IS NOT NULL",
            params![thread_id, as_position(merged_through), if unmerged { "true" } else { "false" }],
        )?;
        Ok(())
    }

    /// The copies `thread_id` keeps of items before its own, up to `through`.
    pub fn changed_history(&self, thread_id: &str, through: u64) -> rusqlite::Result<Vec<Item>> {
        let connection = self.reader();
        let own_from = spans(&connection, thread_id)?.last().map_or(0, |own| own.from);
        let mut statement = connection
            .prepare("SELECT payload FROM items WHERE thread_id = ?1 AND seq < ?2 AND seq <= ?3 ORDER BY seq")?;
        let payloads =
            statement.query_map(params![thread_id, own_from, as_position(through)], |row| row.get::<_, String>(0))?;
        Ok(payloads.flatten().filter_map(|payload| serde_json::from_str(&payload).ok()).collect())
    }

    /// Notes that a fork shows the files another thread's items do.
    pub fn share_media(&self, from: &str, to: &str) -> rusqlite::Result<()> {
        let connection = self.connection();
        connection.execute(
            "INSERT OR IGNORE INTO media (thread_id, id) SELECT ?2, id FROM media WHERE thread_id = ?1",
            [from, to],
        )?;
        connection.execute(
            "INSERT OR IGNORE INTO attachments (thread_id, path) SELECT ?2, path FROM attachments WHERE thread_id = ?1",
            [from, to],
        )?;
        Ok(())
    }

    /// Hands what forks still show of a thread that is being deleted to the one of them that shows the
    /// most, and answers with every fork that reads it elsewhere now, and where.
    pub fn hand_on_history(&self, thread_id: &str) -> rusqlite::Result<Vec<(String, ForkedFrom)>> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        let readers: Vec<(String, ForkedFrom)> = {
            let mut statement = transaction
                .prepare("SELECT id, forked_from FROM threads WHERE forked_from IS NOT NULL AND id != ?1")?;
            let rows =
                statement.query_map([thread_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .filter_map(|(id, json)| Some((id, serde_json::from_str::<ForkedFrom>(&json).ok()?)))
                .filter(|(_, forked)| forked.history.iter().any(|part| part.thread_id == thread_id))
                .collect()
        };
        let shown = |forked: &ForkedFrom| {
            forked.history.iter().filter(|part| part.thread_id == thread_id).map(|part| part.through).max().unwrap_or(0)
        };
        let Some((heir, heir_rev, through)) = readers
            .iter()
            .map(|(id, forked)| (id.clone(), forked.rev, shown(forked)))
            .max_by_key(|(_, _, through)| *through)
        else {
            return Ok(Vec::new());
        };
        transaction.execute(
            "UPDATE items SET rev = ?2, payload = json_set(payload, '$.rev', ?2)
             WHERE thread_id = ?1 AND rev > ?2 AND seq <= ?3",
            params![thread_id, as_position(heir_rev), as_position(through)],
        )?;
        transaction.execute(
            "UPDATE OR IGNORE items SET thread_id = ?2 WHERE thread_id = ?1 AND seq <= ?3",
            params![thread_id, heir, as_position(through)],
        )?;
        transaction.execute("UPDATE turn_marks SET thread_id = ?2 WHERE thread_id = ?1", [thread_id, &heir])?;
        let mut moved = Vec::new();
        for (id, forked) in readers {
            let history = handed_on(&forked.history, thread_id, &heir, &id);
            let forked = ForkedFrom { history, ..forked };
            write_forked_from(&transaction, &id, &forked)?;
            moved.push((id, forked));
        }
        transaction.commit()?;
        Ok(moved)
    }

    /// Notes where the turn that ended is in its session. What came of an earlier turn there whose end
    /// no message marked can't be told from this one's any more.
    pub fn mark_turn(&self, turn_id: &str, thread_id: &str, mark: &TurnMark) -> rusqlite::Result<()> {
        let connection = self.connection();
        connection.execute(
            "UPDATE turn_marks SET before = '' WHERE session_id = ?1 AND before IS NULL",
            [&mark.session_id],
        )?;
        connection.execute(
            "INSERT OR REPLACE INTO turn_marks (turn_id, thread_id, agent, sessions_folder, session_id, through, before)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                turn_id,
                thread_id,
                as_text(&mark.continuation.agent),
                mark.continuation.folder,
                mark.session_id,
                mark.through,
                mark.before,
            ],
        )?;
        Ok(())
    }

    /// Notes the message that starts the session's next turn, which the last one ended before.
    pub fn mark_next_turn(&self, session_id: &str, message: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE turn_marks SET before = ?2 WHERE session_id = ?1 AND before IS NULL",
            [session_id, message],
        )?;
        Ok(())
    }

    pub fn turn_mark(&self, turn_id: &str) -> rusqlite::Result<Option<TurnMark>> {
        self.reader()
            .query_row(
                "SELECT agent, sessions_folder, session_id, through, before FROM turn_marks WHERE turn_id = ?1",
                [turn_id],
                |row| {
                    let agent = from_text(&row.get::<_, String>(0)?);
                    Ok(agent.map(|agent| {
                        Ok(TurnMark {
                            continuation: Continuation { agent, folder: row.get(1)?, member: String::new() },
                            session_id: row.get(2)?,
                            through: row.get(3)?,
                            before: row.get(4)?,
                        })
                    }))
                },
            )
            .optional()?
            .flatten()
            .transpose()
    }
}

fn write_forked_from(connection: &Connection, thread_id: &str, forked_from: &ForkedFrom) -> rusqlite::Result<()> {
    connection.execute(
        "UPDATE threads SET forked_from = ?2 WHERE id = ?1",
        params![thread_id, serde_json::to_string(forked_from).unwrap_or_default()],
    )?;
    Ok(())
}
