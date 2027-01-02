//! Finding in a thread: the items a client may lack that have what was typed in them. A thread's
//! messages are looked up in `item_search`, all else that reads as text in `item_lines`, so that what
//! a search costs is what it finds and not how long the thread is.

use motile_protocol::wire::Item;
use motile_protocol::{labels, search};
use rusqlite::params;
use serde_json::Value;

use crate::forks::{self, Span};
use crate::history;
use crate::store::Store;

/// The most items a search is sent, the newest.
pub const FOUND_ITEMS: usize = 2000;
/// Words in more of the server's messages than this are read for in the thread, newest first, which
/// soon has enough of them, rather than looked up.
const MOST_LOOKED_UP: usize = 20_000;

/// Written as `items_messages` is, so that it reads only those.
const MESSAGES: &str = "json_extract(payload, '$.parent') IS NULL
     AND (json_extract(payload, '$.type') IN ('user', 'assistant')
          OR json_extract(payload, '$.call.name') IN ('mcp__motile__send_to_user', 'ExitPlanMode'))";

/// What the triggers of `item_lines` keep there.
const LINES: &str = "json_extract(payload, '$.parent') IS NULL
     AND (json_extract(payload, '$.type') IN ('error', 'handoff', 'compaction', 'memory_saved', 'forked', 'merged_back')
          OR json_extract(payload, '$.summary.changes.files[0]') IS NOT NULL
          OR json_extract(payload, '$.by.type') = 'server'
          OR json_extract(payload, '$.call.name') IN (
              'mcp__motile__send_to_user', 'ExitPlanMode', 'mcp__motile__create_routine', 'mcp__motile__update_routine',
              'mcp__motile__delete_routine', 'mcp__motile__delete_page', 'mcp__motile__update_bot'))";

/// Set once `item_lines` has those of every item, which the triggers keep true from then on.
const FILLED: &str = "item_lines_filled";
/// What a batch reads before it writes, so that a write waits for a few items at most.
const BATCH_ROWS: i64 = 2000;

/// The thread's own items that finding in it reads with every word of `query` in them, whatever
/// their case and accents, the newest `FOUND_ITEMS` of them, oldest first, and whether they are all.
/// The client finds the phrase in them as their rows read. Nothing once it is `dropped`.
pub fn matching(
    store: &Store,
    thread_id: &str,
    query: &str,
    dropped: &dyn Fn() -> bool,
) -> rusqlite::Result<(Vec<Item>, bool)> {
    let words = Words::new(query);
    if words.folded.is_empty() {
        return Ok((Vec::new(), true));
    }
    let mut items = Vec::new();
    for messages in [false, true] {
        let mut found = Vec::new();
        let mut each = |payload: &str, span: &Span| {
            if dropped() {
                return false;
            }
            // A message has its words written in it, so most are passed over unread.
            if !messages || words.are_in(payload) {
                found.extend(forks::read(payload, span).map(history::for_client).filter(|item| words.find(item)));
            }
            found.len() <= FOUND_ITEMS
        };
        match messages {
            true => store.walk_candidates(thread_id, &words, &mut each)?,
            false => store.walk_lines(thread_id, &mut each)?,
        }
        items.extend(found);
    }
    if dropped() {
        return Ok((Vec::new(), false));
    }
    items.sort_by_key(|item| item.seq);
    items.dedup_by(|later, item| later.id == item.id);
    let over = items.len().saturating_sub(FOUND_ITEMS);
    items.drain(..over);
    Ok((items, over == 0))
}

struct Words {
    folded: Vec<Vec<char>>,
    /// What `item_search` looks up: the words long enough for it. They are letters and digits alone.
    looked_up: String,
}

impl Words {
    fn new(query: &str) -> Self {
        let words = query.split(|character: char| !character.is_alphanumeric()).filter(|word| !word.is_empty());
        let long = words.clone().flat_map(|word| search::tokens(word).long);
        Self {
            folded: words.map(search::fold).collect(),
            looked_up: long.map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" "),
        }
    }

    fn are_in(&self, text: &str) -> bool {
        let text = search::fold(text);
        self.folded.iter().all(|word| search::position(&text, word, 0).is_some())
    }

    fn find(&self, item: &Item) -> bool {
        if !search::findable(item) {
            return false;
        }
        let mut texts = labels::of(item).unwrap_or_default();
        texts.push('\n');
        add_texts(&serde_json::to_value(item).unwrap_or_default(), &mut texts);
        self.are_in(&texts)
    }
}

/// The item's texts, without its ids.
fn add_texts(value: &Value, texts: &mut String) {
    match value {
        Value::String(text) => {
            texts.push_str(text);
            texts.push('\n');
        }
        Value::Array(values) => values.iter().for_each(|value| add_texts(value, texts)),
        Value::Object(fields) => {
            fields.iter().filter(|(key, _)| *key != "id").for_each(|(_, value)| add_texts(value, texts));
        }
        _ => {}
    }
}

/// Fills in what isn't kept yet, in the background.
pub fn fill_soon(hub: &std::sync::Arc<crate::hub::Hub>) {
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = hub.store().fill_item_lines() {
            tracing::error!("couldn't keep the earlier lines for finding in threads: {error:#}");
        }
    });
}

impl Store {
    /// The thread's messages that may have the words in them, the newest first, until `each` answers false.
    fn walk_candidates(
        &self,
        thread_id: &str,
        words: &Words,
        each: &mut dyn FnMut(&str, &Span) -> bool,
    ) -> rusqlite::Result<()> {
        let connection = self.reader();
        let looked_up = !words.looked_up.is_empty() && {
            let found = "SELECT count(*) FROM (SELECT 1 FROM item_search WHERE item_search MATCH ?1 LIMIT ?2)";
            let most = MOST_LOOKED_UP as i64 + 1;
            connection.query_row(found, params![words.looked_up, most], |row| row.get::<_, i64>(0))? < most
        };
        // `+` keeps the thread's messages read in order, by their index, and not each one found.
        let narrowed = format!(
            "{MESSAGES} AND +items.rowid IN (SELECT rowid FROM item_search WHERE item_search MATCH '{}')",
            words.looked_up
        );
        let filter = if looked_up { &narrowed } else { MESSAGES };
        forks::walk(&connection, thread_id, ("payload", filter), (0, u64::MAX), true, &mut |row, span| {
            Ok(each(row.get_ref(0)?.as_str()?, span))
        })
    }

    /// What else of the thread reads as text, the newest first, until `each` answers false.
    fn walk_lines(&self, thread_id: &str, each: &mut dyn FnMut(&str, &Span) -> bool) -> rusqlite::Result<()> {
        let (table, filter) = match self.setting(FILLED) {
            Some(_) => ("item_lines", "TRUE"),
            None => ("items", LINES),
        };
        let all = (0, u64::MAX);
        forks::walk_in(&self.reader(), table, thread_id, ("payload", filter), all, true, &mut |row, span| {
            Ok(each(row.get_ref(0)?.as_str()?, span))
        })
    }

    /// Keeps the lines of the items from before `item_lines`, once. A server that stops meanwhile starts over.
    pub fn fill_item_lines(&self) -> rusqlite::Result<()> {
        if self.setting(FILLED).is_some() {
            return Ok(());
        }
        let last: i64 = self.reader().query_row("SELECT coalesce(max(rowid), 0) FROM items", [], |row| row.get(0))?;
        for after in (0..last).step_by(BATCH_ROWS as usize) {
            let rows = self.rows_with_lines(after)?;
            if rows.is_empty() {
                continue;
            }
            let mut connection = self.connection();
            let transaction = connection.transaction()?;
            {
                // As they are by now, and not over what a trigger has kept meanwhile.
                let mut keep = transaction.prepare(&format!(
                    "INSERT OR IGNORE INTO item_lines (thread_id, seq, id, payload)
                     SELECT thread_id, seq, id, payload FROM items WHERE rowid = ?1 AND {LINES}"
                ))?;
                for row in rows {
                    keep.execute([row])?;
                }
            }
            transaction.commit()?;
        }
        self.set_setting(FILLED, Some("1"))
    }

    /// Those of the `BATCH_ROWS` rows after `after` that `item_lines` keeps.
    fn rows_with_lines(&self, after: i64) -> rusqlite::Result<Vec<i64>> {
        let connection = self.reader();
        let query = format!("SELECT rowid FROM items WHERE rowid > ?1 AND rowid <= ?2 AND {LINES}");
        let mut statement = connection.prepare(&query)?;
        statement.query_map([after, after + BATCH_ROWS], |row| row.get(0))?.collect()
    }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{ForkedFrom, HistoryPart, ItemKind, ToolStatus};
    use serde_json::json;

    use super::*;
    use crate::store::MIGRATIONS;

    const BEFORE: usize = 61;

    fn add_thread(connection: &rusqlite::Connection, id: &str, forked_from: Option<&ForkedFrom>) {
        let insert = "INSERT INTO threads (id, title, title_source, project_id, cwd, agent, access, created_at,
                                           updated_at, forked_from)
                      VALUES (?1, 'T', 'user', 'p', '/tmp', 'claude', 'full', 0, 1, ?2)";
        let forked_from = forked_from.map(|forked| serde_json::to_string(forked).unwrap());
        connection.execute(insert, params![id, forked_from]).unwrap();
    }

    fn item(seq: u64, mut payload: Value) -> Item {
        payload["id"] = format!("i{seq}").into();
        payload["seq"] = seq.into();
        payload["rev"] = seq.into();
        payload["created_at"] = (seq as f64).into();
        serde_json::from_value(payload).unwrap()
    }

    fn store_with(items: &[(u64, Value)]) -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        add_thread(&store.connection(), "t", None);
        for (seq, payload) in items {
            store.save_item("t", &item(*seq, payload.clone())).unwrap();
        }
        store.fill_item_lines().unwrap();
        (folder, store)
    }

    fn found(store: &Store, thread_id: &str, query: &str) -> (Vec<Item>, bool) {
        matching(store, thread_id, query, &|| false).unwrap()
    }

    fn ids(items: &[Item]) -> Vec<String> {
        items.iter().map(|item| item.id.clone()).collect()
    }

    fn call(name: &str, input: Value, output: &str) -> Value {
        let (input, status) = (input.to_string(), ToolStatus::Succeeded);
        let call = json!({"id": "c", "name": name, "input": input, "output": output, "status": status});
        json!({"type": "tool", "call": call})
    }

    /// One of each item that reads as text without being a message, and a search that finds it.
    fn lines() -> Vec<(Value, &'static str)> {
        let end = |name: Value| json!({"agent": "claude", "model": null, "name": name});
        let file = json!({"path": "src/hub.rs", "from": null, "change": "modified", "added": 1, "removed": 0});
        let changes = json!({"snapshot": "s", "files": [file]});
        let summary = json!({"duration_ms": 1, "cost_usd": null, "is_error": false, "changes": changes});
        let note = json!({"type": "server", "reason": "restart"});
        vec![
            (json!({"type": "compaction", "before": 367_305, "after": 91_397}), "context compacted 367k"),
            (json!({"type": "handoff", "from": end("Claude Opus 5.5".into()), "to": end(Value::Null)}), "claude code"),
            (json!({"type": "error", "message": "The network is down"}), "network"),
            (json!({"type": "turn_end", "summary": summary}), "hub.rs"),
            (json!({"type": "user", "text": "Go on.", "attachments": [], "by": note}), "server restarted"),
            (json!({"type": "memory_saved"}), "memory saved"),
            (json!({"type": "forked", "thread_id": "o", "title": "Fix the login"}), "forked from fix"),
            (json!({"type": "merged_back", "thread_id": "o", "title": "Login", "text": "hidden"}), "merged back"),
            (call("ExitPlanMode", json!({"plan": "Paint the shed"}), ""), "shed"),
            (call("mcp__motile__send_to_user", json!({"message": "Here it is"}), ""), "here it is"),
            (call("mcp__motile__create_routine", json!({"name": "Water"}), "{}"), "created routine"),
        ]
    }

    #[test]
    fn finding_in_a_thread_sends_its_messages_with_every_word_whatever_their_case_accents_and_order() {
        let bash = call("Bash", json!({"command": "ls"}), "deploy done");
        let (_folder, store) = store_with(&[
            (1, json!({"type": "user", "text": "Is the Déploy DONE?", "attachments": []})),
            (2, json!({"type": "assistant", "text": "Done: the deploy went out."})),
            (3, bash),
            (4, json!({"type": "assistant", "text": "The deploy is still running."})),
            (5, json!({"type": "assistant", "text": "deploy done", "parent": "i3"})),
        ]);

        let (items, complete) = found(&store, "t", "deploy done");
        assert_eq!(ids(&items), ["i1", "i2"], "the oldest first, without a plain tool call or an agent's");
        assert!(complete);
        assert!(found(&store, "t", " ?! ").0.is_empty(), "a query without words finds nothing");
    }

    #[test]
    fn finding_in_a_thread_sends_the_newest_of_too_many() {
        let many: Vec<(u64, Value)> = (0..FOUND_ITEMS as u64 + 5)
            .map(|seq| (seq, json!({"type": "assistant", "text": "the same words"})))
            .collect();
        let (_folder, store) = store_with(&many);

        let (items, complete) = found(&store, "t", "same");
        assert_eq!(items.len(), FOUND_ITEMS);
        assert_eq!(items.first().map(|item| item.seq), Some(5));
        assert_eq!(items.last().map(|item| item.seq), Some(FOUND_ITEMS as u64 + 4));
        assert!(!complete);
    }

    #[test]
    fn finds_every_line_by_what_it_reads_as() {
        let items: Vec<(u64, Value)> = (1..).zip(lines().into_iter().map(|(payload, _)| payload)).collect();
        let (_folder, store) = store_with(&items);

        for (seq, (_, query)) in (1..).zip(lines()) {
            assert_eq!(ids(&found(&store, "t", query).0), [format!("i{seq}")], "{query}");
        }
        assert!(found(&store, "t", "hidden").0.is_empty(), "what a client isn't sent");
    }

    #[test]
    fn finds_the_lines_from_before_while_they_are_filled_in_and_after() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        {
            let older = rusqlite::Connection::open(&path).unwrap();
            for (index, migration) in MIGRATIONS.iter().take(BEFORE).enumerate() {
                older.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
            }
            add_thread(&older, "t", None);
            for (seq, (payload, _)) in (1..).zip(lines()) {
                let payload = serde_json::to_string(&item(seq, payload)).unwrap();
                let insert = "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES ('t', ?1, ?2, ?2, ?3)";
                older.execute(insert, params![format!("i{seq}"), seq as i64, payload]).unwrap();
            }
        }
        let store = Store::open(&path).unwrap();
        let all = || lines().iter().map(|(_, query)| found(&store, "t", query)).collect::<Vec<_>>();
        let before = all();
        assert!(before.iter().all(|(items, _)| items.len() == 1), "read from the items themselves");

        store.fill_item_lines().unwrap();

        assert!(store.setting(FILLED).is_some());
        assert_eq!(all(), before);
    }

    #[test]
    fn a_line_changes_and_goes_with_its_item() {
        let (_folder, store) = store_with(&[(1, json!({"type": "error", "message": "No network"}))]);
        store.save_item("t", &item(1, json!({"type": "error", "message": "No power"}))).unwrap();
        assert!(found(&store, "t", "network").0.is_empty());
        assert_eq!(ids(&found(&store, "t", "power").0), ["i1"]);

        store.connection().execute("DELETE FROM items", []).unwrap();
        assert!(found(&store, "t", "power").0.is_empty());
    }

    #[test]
    fn words_too_short_to_look_up_are_found_inside_others() {
        let (_folder, store) = store_with(&[
            (1, json!({"type": "assistant", "text": "sqlite_db is up"})),
            (2, json!({"type": "assistant", "text": "nothing"})),
        ]);
        assert_eq!(ids(&found(&store, "t", "db").0), ["i1"]);
        assert_eq!(ids(&found(&store, "t", "db sqlite").0), ["i1"]);
    }

    #[test]
    fn a_fork_finds_what_it_was_forked_with_as_it_has_it() {
        let compacted = |before: u64| json!({"type": "compaction", "before": before, "after": null});
        let (_folder, store) = store_with(&[
            (1, json!({"type": "assistant", "text": "The deploy"})),
            (2, compacted(21_000)),
            (3, compacted(50_000)),
            (4, json!({"type": "assistant", "text": "A later deploy"})),
        ]);
        let history = vec![HistoryPart { thread_id: "t".into(), through: 3 }];
        let forked: ForkedFrom =
            serde_json::from_value(json!({"thread_id": "t", "title": "T", "rev": 4, "history": history})).unwrap();
        add_thread(&store.connection(), "fork", Some(&forked));
        store.save_item("fork", &item(3, compacted(60_000))).unwrap();

        assert_eq!(ids(&found(&store, "fork", "deploy").0), ["i1"]);
        let (items, _) = found(&store, "fork", "compacted");
        let before = |item: &Item| match item.kind {
            ItemKind::Compaction { before, .. } => before,
            _ => None,
        };
        assert_eq!(items.iter().map(before).collect::<Vec<_>>(), [Some(21_000), Some(60_000)]);
    }

    #[test]
    fn a_dropped_search_stops_reading() {
        let many: Vec<(u64, Value)> =
            (0..50).map(|seq| (seq, json!({"type": "assistant", "text": "the same words"}))).collect();
        let (_folder, store) = store_with(&many);
        let asked = std::cell::Cell::new(0);
        let dropped = || {
            asked.set(asked.get() + 1);
            asked.get() > 3
        };

        let (items, complete) = matching(&store, "t", "same", &dropped).unwrap();

        assert!(items.is_empty() && !complete);
        assert!(asked.get() < 10, "it read on for {} items", asked.get());
    }
}
