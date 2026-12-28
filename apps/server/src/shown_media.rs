//! Which media the threads show, which the sweep and the backup keep: a file missing from the answer
//! is deleted. `item_media` and `copied_item_media` hold each item's, kept by triggers. The items from
//! before those tables are filled in behind, and until all of them are, the items themselves are read.

use std::collections::HashSet;

use crate::store::Store;

/// Set once the tables hold the media of every item, which the triggers keep true from then on.
const FILLED: &str = "item_media_filled";

/// What a batch reads before it writes, so that a write waits for a few items' media at most.
const BATCH_ROWS: usize = 500;
const BATCH_FOUND: usize = 8;

struct Source {
    items: &'static str,
    media: &'static str,
    key: &'static [&'static str],
}

const SOURCES: [Source; 2] = [
    Source { items: "items", media: "item_media", key: &["thread_id", "id"] },
    Source { items: "copied_items", media: "copied_item_media", key: &["origin", "thread_id", "id"] },
];

/// The ids and posters of the files the items show, from the tables of their media.
fn kept_media(source: &Source) -> String {
    format!(
        "SELECT json_extract(m.value, '$.id'), json_extract(m.value, '$.poster')
         FROM {0}, json_each({0}.media) AS m",
        source.media
    )
}

/// The same, from the items themselves.
fn read_media(source: &Source) -> String {
    format!(
        r#"SELECT json_extract(m.value, '$.id'), json_extract(m.value, '$.poster')
           FROM {0}, json_each({0}.payload, '$.media') AS m
           WHERE instr({0}.payload, '"media":[') > 0"#,
        source.items
    )
}

impl Store {
    /// Every file a thread shows, of the server's own threads and of its copies of the others', and
    /// those kept for the servers threads moved to.
    pub fn shown_media(&self) -> rusqlite::Result<HashSet<String>> {
        self.media_in(if self.setting(FILLED).is_some() { kept_media } else { read_media })
    }

    fn media_in(&self, query: fn(&Source) -> String) -> rusqlite::Result<HashSet<String>> {
        let kept = "SELECT id, NULL FROM media UNION SELECT id, NULL FROM owed_media".to_string();
        let connection = self.reader();
        let mut shown = HashSet::new();
        for query in std::iter::once(kept).chain(SOURCES.iter().map(query)) {
            let mut statement = connection.prepare(&query)?;
            let rows = statement.query_map([], |row| Ok([row.get::<_, Option<String>>(0)?, row.get(1)?]))?;
            for ids in rows {
                shown.extend(ids?.into_iter().flatten());
            }
        }
        Ok(shown)
    }

    /// Notes the media of the items from before `item_media`, once. A server that stops meanwhile starts over.
    pub fn fill_item_media(&self) -> rusqlite::Result<()> {
        if self.setting(FILLED).is_some() {
            return Ok(());
        }
        for source in &SOURCES {
            let mut after = i64::MIN;
            while let Some(last) = self.fill_batch(source, after)? {
                after = last;
            }
        }
        self.set_setting(FILLED, Some("1"))
    }

    /// Notes the media of the next items after the row `after` and answers with the last row it read.
    /// Only the few that have any are read again while writes wait, as they are by then.
    fn fill_batch(&self, source: &Source, after: i64) -> rusqlite::Result<Option<i64>> {
        let (last, found) = self.rows_with_media(source, after)?;
        if found.is_empty() {
            return Ok(last);
        }
        let Source { items, media, key } = source;
        let columns = key.join(", ");
        let same = key.iter().map(|key| format!("kept.{key} = {items}.{key}")).collect::<Vec<_>>().join(" AND ");
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        {
            let mut keep = transaction.prepare(&format!(
                r#"INSERT INTO {media} ({columns}, media) SELECT {columns}, json_extract(payload, '$.media') FROM {items}
                   WHERE rowid = ?1 AND json_extract(payload, '$.media') IS NOT NULL
                       AND NOT EXISTS (SELECT 1 FROM {media} AS kept WHERE {same})"#
            ))?;
            for row in found {
                keep.execute([row])?;
            }
        }
        transaction.commit()?;
        Ok(last)
    }

    /// The last of the next rows after `after`, if there are more, and those of them that have media.
    fn rows_with_media(&self, source: &Source, after: i64) -> rusqlite::Result<(Option<i64>, Vec<i64>)> {
        let connection = self.reader();
        let mut statement = connection.prepare(&format!(
            r#"SELECT rowid, instr(payload, '"media":[') > 0 FROM {} WHERE rowid > ?1 ORDER BY rowid"#,
            source.items
        ))?;
        let rows = statement.query_map([after], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)))?;
        let (mut last, mut found) = (None, Vec::new());
        for row in rows.take(BATCH_ROWS) {
            let (row, has_media) = row?;
            last = Some(row);
            if has_media {
                found.push(row);
            }
            if found.len() == BATCH_FOUND {
                break;
            }
        }
        Ok((last, found))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use motile_protocol::wire::Item;
    use rusqlite::{Connection, params};

    use super::*;
    use crate::store::MIGRATIONS;

    /// The migrations before `item_media`.
    const BEFORE: usize = 56;

    struct Random(u64);

    impl Random {
        fn below(&mut self, end: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % end
        }
    }

    fn older_database(path: &Path) -> Connection {
        let connection = Connection::open(path).unwrap();
        for (index, migration) in MIGRATIONS.iter().take(BEFORE).enumerate() {
            connection.execute_batch(&format!("{migration} PRAGMA user_version = {};", index + 1)).unwrap();
        }
        connection
    }

    /// The connection an older version writes with, which knows nothing of the tables.
    fn older_version(path: &Path) -> Connection {
        let connection = Connection::open(path).unwrap();
        connection.pragma_update(None, "foreign_keys", true).unwrap();
        connection
    }

    /// Writes an item as the versions before the tables did.
    fn write_as_older(connection: &Connection, thread: &str, item: &Item) {
        let write = "INSERT INTO items (thread_id, id, seq, rev, payload) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(thread_id, id) DO UPDATE SET rev = excluded.rev, payload = excluded.payload";
        let payload = serde_json::to_string(item).unwrap();
        connection.execute(write, params![thread, item.id, item.seq as i64, item.rev as i64, payload]).unwrap();
    }

    fn add_thread(connection: &Connection, id: &str) {
        let insert = "INSERT OR IGNORE INTO threads (id, title, title_source, project_id, cwd, agent, access,
                                                     created_at, updated_at)
                      VALUES (?1, 'Title', 'user', 'p', '/tmp', 'claude', 'full', 0, 0)";
        connection.execute(insert, [id]).unwrap();
    }

    /// An item that shows `files`, every third with a poster, and says what looks like media.
    fn item(id: &str, seq: u64, files: &[u64]) -> Item {
        let media: Vec<_> = files
            .iter()
            .map(|file| {
                let poster = (file % 3 == 0).then(|| format!("{file}-poster.png"));
                serde_json::json!({ "id": format!("{file}.png"), "src": "a", "video": false, "size": 1, "poster": poster })
            })
            .collect();
        let item = serde_json::json!({
            "id": id, "seq": seq, "rev": seq, "created_at": 0.0, "media": media,
            "type": "assistant", "text": r#"{"media":[{"id":"said.png"}]}"#,
        });
        serde_json::from_value(item).unwrap()
    }

    fn random_item(random: &mut Random) -> Item {
        let files: Vec<u64> = (0..random.below(4)).map(|_| random.below(200)).collect();
        let id = random.below(12);
        item(&format!("i{id}"), id, &files)
    }

    fn carry(from: &Store, to: &Store) {
        loop {
            let after = to.origin_wanted("other").unwrap().map_or(0, |copy| copy.change);
            let part = from.changes(after).unwrap();
            to.apply_part("other", "Other", "linux", &part, false, true).unwrap();
            if !part.more {
                return;
            }
        }
    }

    fn filled(store: &Store) -> bool {
        store.setting(FILLED).is_some()
    }

    fn assert_as_read(store: &Store) {
        assert_eq!(store.shown_media().unwrap(), store.media_in(read_media).unwrap());
    }

    #[test]
    fn the_media_shown_is_what_the_items_say_whatever_writes_them() {
        for seed in 0..3 {
            let mut random = Random(seed);
            let folder = tempfile::tempdir().unwrap();
            let (path, other_path) = (folder.path().join("motile.db"), folder.path().join("other.db"));
            let older = older_database(&path);
            for thread in 0..8 {
                add_thread(&older, &format!("t{thread}"));
                for _ in 0..12 {
                    write_as_older(&older, &format!("t{thread}"), &random_item(&mut random));
                }
            }
            drop(older);
            let other = Store::open(&other_path).unwrap();
            let mut store = Store::open(&path).unwrap();
            let mut after = i64::MIN;
            for step in 0..200 {
                let thread = format!("t{}", random.below(8));
                match random.below(12) {
                    0 => store.delete_thread(&thread).unwrap(),
                    1 => {
                        add_thread(&other.connection(), &thread);
                        other.save_item(&thread, &random_item(&mut random)).unwrap();
                    }
                    2 => other.delete_thread(&thread).unwrap(),
                    3 => carry(&other, &store),
                    4 => {
                        let moved = store.copied_items("other", &thread).unwrap();
                        add_thread(&store.connection(), &thread);
                        for item in moved {
                            store.save_item(&thread, &item).unwrap();
                        }
                    }
                    5 => {
                        drop(store);
                        let older = older_version(&path);
                        add_thread(&older, &thread);
                        for _ in 0..6 {
                            write_as_older(&older, &thread, &random_item(&mut random));
                        }
                        let gone = format!("t{}", random.below(8));
                        older.execute("DELETE FROM threads WHERE id = ?1", [gone]).unwrap();
                        drop(older);
                        store = Store::open(&path).unwrap();
                    }
                    6 if step < 120 => {
                        after = store.fill_batch(&SOURCES[0], after).unwrap().unwrap_or(i64::MIN);
                    }
                    _ => {
                        add_thread(&store.connection(), &thread);
                        store.save_item(&thread, &random_item(&mut random)).unwrap();
                    }
                }
                if step == 120 {
                    assert!(!filled(&store));
                    store.fill_item_media().unwrap();
                }
                assert_eq!(filled(&store), step >= 120);
                assert_as_read(&store);
            }
            assert!(!store.shown_media().unwrap().is_empty());
        }
    }

    #[test]
    fn tables_filled_in_part_answer_nothing_and_a_restart_fills_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("motile.db");
        let older = older_database(&path);
        add_thread(&older, "t");
        let files = 3 * BATCH_FOUND as u64;
        let last = format!("{}.png", files - 1);
        for file in 0..files {
            write_as_older(&older, "t", &item(&format!("i{file}"), file, &[file]));
        }
        drop(older);

        let store = Store::open(&path).unwrap();
        store.fill_batch(&SOURCES[0], i64::MIN).unwrap();
        let kept = store.media_in(kept_media).unwrap();
        assert!(kept.contains("0.png") && !kept.contains(&last), "one batch is a part of them");
        assert!(store.shown_media().unwrap().contains(&last));
        drop(store);

        let store = Store::open(&path).unwrap();
        assert!(store.shown_media().unwrap().contains(&last));
        store.fill_item_media().unwrap();
        assert_eq!(store.media_in(kept_media).unwrap(), store.media_in(read_media).unwrap());
        assert!(filled(&store));
    }

    #[test]
    fn a_new_database_is_filled_at_once_and_follows_what_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("motile.db")).unwrap();
        store.fill_item_media().unwrap();
        assert!(filled(&store) && store.shown_media().unwrap().is_empty());
        add_thread(&store.connection(), "t");
        store.save_item("t", &item("a", 0, &[3])).unwrap();
        assert_eq!(store.shown_media().unwrap(), ["3.png", "3-poster.png"].map(String::from).into());
        store.save_item("t", &item("a", 0, &[])).unwrap();
        assert!(store.shown_media().unwrap().is_empty());
    }
}
