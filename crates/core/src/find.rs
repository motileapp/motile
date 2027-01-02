//! Finding in the open thread, as a browser finds in a page: a phrase as it is written, whatever
//! its case and accents, through every message the thread has and not only the turns loaded. Each
//! row of a message is searched as it reads: the user's text, a reply's prose without its
//! Markdown, its code and its errors. So are the lines across a thread: where it compacted, where
//! it went on with another model, and the files each turn changed.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use motile_protocol::search::{self, Folded, fold_char};
use motile_protocol::wire::Item;
use serde::Serialize;

use crate::render::rows::{self, Row};

/// A row's text, ready to be searched.
pub struct Entry {
    seq: u64,
    block: usize,
    row_id: String,
    item_id: String,
    text: String,
    folded: Folded,
    /// Where the phrase is in the text, `[start, length]` in UTF-16 units.
    hits: Vec<[u32; 2]>,
}

/// Where a row stands in the thread: its item's place, then its own among the item's rows.
pub type Place = (u64, usize);

/// A point in the thread's text: a row's place, and an offset in its text in UTF-16 units.
pub type At = (u64, usize, u32);

/// A match: its row and where it is in the row's text, in UTF-16 units.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Hit {
    pub row_id: String,
    pub item_id: String,
    #[serde(skip)]
    pub seq: u64,
    pub start: u32,
    pub len: u32,
}

/// The matches in one row the client has.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct FoundRow {
    pub row_id: String,
    /// `[start, length]` in UTF-16 units.
    pub ranges: Vec<[u32; 2]>,
    /// Which of them is the current match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<usize>,
}

#[derive(Default)]
pub struct Find {
    query: String,
    phrase: Option<Folded>,
    entries: Vec<Entry>,
    /// Each row's index in `entries`, by its id.
    indices: HashMap<String, usize>,
    /// The current match by its row and start, which stays on it while what is around it changes.
    current: Option<(String, u32)>,
    /// Whether the thread's rows have been read.
    pub ready: bool,
    /// Where the search started, for once the thread's rows have been read.
    pub from: Option<At>,
    /// The query the server was asked the messages of, which this device may lack, and whether
    /// its answer is still to come.
    pub asked: Option<String>,
    pub waiting: bool,
    pub item: Option<String>,
}

/// The rows of `items` that are searched, in order.
pub fn index(items: &[Item], cwd: &str, changes_hidden: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    for item in items.iter().filter(|item| search::findable(item)) {
        for row in rows::searched_rows(item, cwd, changes_hidden) {
            let Some(text) = rows::searched_text(&row) else { continue };
            entries.push(entry(item.seq, &row, text.into_owned()));
        }
    }
    entries
}

fn entry(seq: u64, row: &Row, text: String) -> Entry {
    Entry {
        seq,
        block: block(&row.id),
        row_id: row.id.clone(),
        item_id: row.item.clone(),
        folded: Folded::new(&text),
        text,
        hits: Vec::new(),
    }
}

/// Where `quote` is in `text`, whatever its case, accents and spaces, `[start, length]` in UTF-16
/// units. A quote cut with "…" is found by what it kept.
pub fn locate(text: &str, quote: &str) -> Option<[u32; 2]> {
    let letters = |text: &str| {
        let mut at = 0;
        let mut letters = Vec::new();
        for character in text.chars() {
            let len = character.len_utf16() as u32;
            if !character.is_whitespace() {
                letters.push((fold_char(character), at, at + len));
            }
            at += len;
        }
        letters
    };
    let (text, quote) = (letters(text), letters(quote.trim_end_matches('…')));
    if quote.is_empty() || quote.len() > text.len() {
        return None;
    }
    let same = |start: usize| text[start..start + quote.len()].iter().zip(&quote).all(|(a, b)| a.0 == b.0);
    let start = (0..=text.len() - quote.len()).find(|&start| same(start))?;
    let (first, last) = (text[start].1, text[start + quote.len() - 1].2);
    Some([first, last - first])
}

/// A row's place among its item's rows, from its id: `<item>/<index>`.
pub fn block(row_id: &str) -> usize {
    row_id.rsplit_once('/').and_then(|(_, index)| index.parse().ok()).unwrap_or(0)
}

impl Find {
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Takes the thread's rows once they are read, and keeps the current match where it was. What
    /// came meanwhile is newer than they are.
    pub fn set_entries(&mut self, entries: Vec<Entry>) {
        let newer = std::mem::take(&mut self.entries);
        self.ready = true;
        self.put_over(entries, newer);
    }

    /// Takes the rows of the messages the server found.
    pub fn add(&mut self, found: Vec<Entry>) {
        let known = std::mem::take(&mut self.entries);
        self.put_over(known, found);
    }

    fn put_over(&mut self, mut entries: Vec<Entry>, newer: Vec<Entry>) {
        let replaced: HashSet<&str> = newer.iter().map(|entry| entry.row_id.as_str()).collect();
        entries.retain(|entry| !replaced.contains(entry.row_id.as_str()));
        entries.extend(newer);
        entries.sort_by_key(|entry| (entry.seq, entry.block));
        self.indices.clear();
        for (index, entry) in entries.iter().enumerate() {
            self.indices.entry(entry.row_id.clone()).or_insert(index);
        }
        self.entries = entries;
        self.match_all();
    }

    /// Searches for `query`. With `item`, the message the sidebar's search found, the current match
    /// is its first, once the whole thread is searched, and none when it has none. Without, it is
    /// the first at or after the current match, or without one `from`, round from the start.
    /// Whether it moved.
    pub fn search(&mut self, query: &str, from: Option<At>, item: Option<&str>) -> bool {
        let before = self.current.clone();
        let from = self.current_at().or(from);
        self.query = query.to_string();
        self.phrase = Some(Folded::new(query.trim())).filter(|phrase| !phrase.is_empty());
        self.match_all();
        if let Some(item) = item {
            let in_item = self.entries.iter().find(|entry| entry.item_id == item && !entry.hits.is_empty());
            let in_item = in_item.filter(|_| self.ready);
            self.current = in_item.map(|entry| (entry.row_id.clone(), entry.hits[0][0]));
            return self.current != before;
        }
        self.current = self.first_from(from);
        self.current != before
    }

    /// Moves to the next match, or with `back` the one before, round from either end.
    pub fn step(&mut self, back: bool) -> bool {
        let count = self.count();
        if count == 0 {
            return false;
        }
        let next = match self.current_index() {
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            None if back => count - 1,
            None => 0,
        };
        self.current = self.nth(next);
        true
    }

    /// Takes a row as it is now, after it grew or came in. The current match stays on its place.
    pub fn update(&mut self, seq: u64, row: &Row) {
        let Some(text) = rows::searched_text(row) else { return };
        let index = self.index_of(&row.id);
        if index.and_then(|index| self.entries.get(index)).is_some_and(|entry| entry.text == text) {
            return self.settle_current();
        }
        let mut new = entry(seq, row, text.into_owned());
        if let Some(phrase) = &self.phrase {
            new.hits = hits_in(&new.text, &new.folded, phrase);
        }
        match index {
            Some(index) => self.entries[index] = new,
            None => self.insert(new),
        }
        self.settle_current();
    }

    fn insert(&mut self, new: Entry) {
        let key = (new.seq, new.block);
        let at = self.entries.partition_point(|entry| (entry.seq, entry.block) < key);
        if at < self.entries.len() {
            self.indices.values_mut().filter(|index| **index >= at).for_each(|index| *index += 1);
        }
        self.indices.insert(new.row_id.clone(), at);
        self.entries.insert(at, new);
    }

    /// Every match, in the thread's order.
    pub fn hits(&self) -> Vec<Hit> {
        let hits = self.entries.iter().flat_map(|entry| {
            entry.hits.iter().map(|[start, len]| Hit {
                row_id: entry.row_id.clone(),
                item_id: entry.item_id.clone(),
                seq: entry.seq,
                start: *start,
                len: *len,
            })
        });
        hits.collect()
    }

    pub fn count(&self) -> usize {
        self.entries.iter().map(|entry| entry.hits.len()).sum()
    }

    pub fn current_index(&self) -> Option<usize> {
        let (row_id, start) = self.current.as_ref()?;
        let index = self.index_of(row_id)?;
        let (before, from) = self.entries.split_at(index);
        let at = from.first()?.hits.iter().position(|hit| hit[0] == *start)?;
        Some(before.iter().map(|entry| entry.hits.len()).sum::<usize>() + at)
    }

    pub fn current(&self) -> Option<Hit> {
        let (row_id, start) = self.current.as_ref()?;
        let entry = self.entry(row_id)?;
        let [start, len] = *entry.hits.iter().find(|hit| hit[0] == *start)?;
        Some(Hit { row_id: row_id.clone(), item_id: entry.item_id.clone(), seq: entry.seq, start, len })
    }

    /// The matches in the rows the client has.
    pub fn found_rows(&self, rows: &[Row]) -> Vec<FoundRow> {
        let shown: std::collections::HashSet<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        let current = self.current.as_ref();
        let found = self.entries.iter().filter(|entry| !entry.hits.is_empty() && shown.contains(entry.row_id.as_str()));
        found
            .map(|entry| FoundRow {
                row_id: entry.row_id.clone(),
                ranges: entry.hits.clone(),
                current: current
                    .filter(|(row_id, _)| *row_id == entry.row_id)
                    .and_then(|(_, start)| entry.hits.iter().position(|hit| hit[0] == *start)),
            })
            .collect()
    }

    fn match_all(&mut self) {
        for entry in &mut self.entries {
            entry.hits = match &self.phrase {
                Some(phrase) => hits_in(&entry.text, &entry.folded, phrase),
                None => Vec::new(),
            };
        }
        self.settle_current();
    }

    /// Keeps the current match on its place, or the first match after it once it is gone.
    fn settle_current(&mut self) {
        let Some((row_id, start)) = self.current.as_ref() else { return };
        let entry = self.entry(row_id);
        if entry.is_some_and(|entry| entry.hits.iter().any(|hit| hit[0] == *start)) {
            return;
        }
        let from = entry.map(|entry| (entry.seq, entry.block, *start));
        self.current = self.first_from(from);
    }

    /// The first match at or after `from` in the thread's order, else the first of all.
    fn first_from(&self, from: Option<At>) -> Option<(String, u32)> {
        let (seq, block, start) = from.unwrap_or((0, 0, 0));
        let after = self.entries.iter().find_map(|entry| {
            let hit = match (entry.seq, entry.block).cmp(&(seq, block)) {
                Ordering::Less => None,
                Ordering::Equal => entry.hits.iter().find(|hit| hit[0] >= start),
                Ordering::Greater => entry.hits.first(),
            }?;
            Some((entry.row_id.clone(), hit[0]))
        });
        after.or_else(|| self.nth(0))
    }

    fn nth(&self, mut index: usize) -> Option<(String, u32)> {
        for entry in &self.entries {
            if let Some(hit) = entry.hits.get(index) {
                return Some((entry.row_id.clone(), hit[0]));
            }
            index -= entry.hits.len();
        }
        None
    }

    fn current_at(&self) -> Option<At> {
        let (row_id, start) = self.current.as_ref()?;
        self.entry(row_id).map(|entry| (entry.seq, entry.block, *start))
    }

    fn entry(&self, row_id: &str) -> Option<&Entry> {
        self.entries.get(self.index_of(row_id)?)
    }

    /// The row's index in `entries`, only where that row still is.
    fn index_of(&self, row_id: &str) -> Option<usize> {
        let index = *self.indices.get(row_id)?;
        self.entries.get(index).filter(|entry| entry.row_id == row_id).map(|_| index)
    }
}

/// Where the phrase is in a row's text, in UTF-16 units.
fn hits_in(text: &str, folded: &Folded, phrase: &Folded) -> Vec<[u32; 2]> {
    let starts = folded.find(phrase);
    if starts.is_empty() {
        return Vec::new();
    }
    let mut units = Vec::with_capacity(folded.len() + 1);
    let mut at = 0;
    for character in text.chars() {
        units.push(at);
        at += character.len_utf16() as u32;
    }
    units.push(at);
    let end = |start: usize| units[(start + phrase.len()).min(units.len() - 1)];
    starts.into_iter().map(|start| [units[start], end(start) - units[start]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_found_whatever_its_spaces_and_case() {
        let text = "First line.\nThe Clamp keeps\n  the value — in range.";
        let [start, len] = locate(text, "the clamp keeps the value").unwrap();
        let found: String =
            text.encode_utf16().skip(start as usize).take(len as usize).map(|unit| unit as u8 as char).collect();
        assert_eq!(found, "The Clamp keeps\n  the value");
        assert_eq!(locate(text, "keeps the val…").map(|[_, len]| len), Some(15));
        assert_eq!(locate(text, "not here"), None);
        assert_eq!(locate(text, " "), None);
    }

    fn item(id: &str, seq: u64, mut payload: serde_json::Value) -> Item {
        payload["id"] = id.into();
        payload["seq"] = seq.into();
        payload["rev"] = seq.into();
        payload["created_at"] = (seq as f64).into();
        serde_json::from_value(payload).unwrap()
    }

    fn user(id: &str, seq: u64, text: &str) -> Item {
        item(id, seq, serde_json::json!({"type": "user", "text": text, "attachments": []}))
    }

    fn reply(id: &str, seq: u64, text: &str) -> Item {
        item(id, seq, serde_json::json!({"type": "assistant", "text": text}))
    }

    fn find(items: &[Item], query: &str) -> Find {
        let mut find = Find::default();
        find.set_entries(index(items, "/tmp", false));
        find.search(query, None, None);
        find
    }

    #[test]
    fn finds_the_phrase_as_it_reads_whatever_its_case_and_accents() {
        let items = [user("a", 1, "Café au lait"), reply("b", 2, "A **CAFE** with `cafe` in it")];
        let find = find(&items, "cafe");
        let hits: Vec<(String, u32, u32)> =
            find.hits().into_iter().map(|hit| (hit.row_id, hit.start, hit.len)).collect();
        assert_eq!(hits, [("a/0".into(), 0, 4), ("b/0".into(), 2, 4), ("b/0".into(), 12, 4)]);
    }

    #[test]
    fn counts_in_utf16_units() {
        let find = find(&[user("a", 1, "😀 the deploy")], "deploy");
        let hit = find.current().unwrap();
        assert_eq!((hit.start, hit.len), (7, 6));
    }

    #[test]
    fn only_searches_what_reads_as_a_message() {
        let items = [item("t", 1, serde_json::json!({"type": "thinking", "text": "deploy"})), reply("b", 2, "No")];
        assert_eq!(find(&items, "deploy").count(), 0);
    }

    #[test]
    fn searches_the_lines_across_the_thread_by_their_labels() {
        let end = |model: &str, account: serde_json::Value| serde_json::json!({"agent": "claude", "model": model, "name": null, "account": account});
        let file = |path: &str| serde_json::json!({"path": path, "from": null, "change": "modified", "added": 1, "removed": 0});
        let items = [
            item("c", 1, serde_json::json!({"type": "compaction", "before": 21000, "after": 2900})),
            item(
                "h",
                2,
                serde_json::json!({"type": "handoff", "from": end("opus", "Work".into()), "to": end("sonnet", serde_json::Value::Null)}),
            ),
            item(
                "e",
                3,
                serde_json::json!({"type": "turn_end", "summary": {
                    "duration_ms": 1, "cost_usd": null, "is_error": false,
                    "changes": {"snapshot": "s", "files": [file("src/hub.rs"), file("README.md")]},
                }}),
            ),
        ];
        let hits = |query: &str| -> Vec<(String, u32, u32)> {
            find(&items, query).hits().into_iter().map(|hit| (hit.row_id, hit.start, hit.len)).collect()
        };
        assert_eq!(hits("compacted"), [("c/0".into(), 8, 9)]);
        assert_eq!(hits("sonnet"), [("h/0".into(), 10, 6)], "opus, Work, sonnet and no account, a line each");
        assert_eq!(hits("work"), [("h/0".into(), 5, 4)]);
        assert_eq!(hits("hub"), [("e/changes".into(), 4, 3)], "the folder src, then its file, then README.md");
        assert_eq!(hits("readme"), [("e/changes".into(), 11, 6)]);
    }

    #[test]
    fn starts_at_the_first_match_from_where_the_client_is() {
        let items = [user("a", 1, "deploy"), user("b", 2, "deploy"), user("c", 3, "deploy")];
        let mut find = Find::default();
        find.set_entries(index(&items, "/tmp", false));
        find.search("depl", Some((2, 0, 0)), None);
        assert_eq!(find.current_index(), Some(1));
        find.search("deploy", Some((1, 0, 0)), None);
        assert_eq!(find.current_index(), Some(1), "a longer search keeps the current match");
        find.search("deploy", None, Some("c"));
        assert_eq!(find.current_index(), Some(2), "the message it was found by comes first");
    }

    #[test]
    fn starts_where_the_client_is_in_a_long_row() {
        let items = [reply("a", 1, "not one, not two, not three"), user("b", 2, "not four")];
        let mut find = Find::default();
        find.set_entries(index(&items, "/tmp", false));
        find.search("n", Some((1, 0, 9)), None);
        assert_eq!(find.current().map(|hit| hit.start), Some(9), "not the row's first match");
        find.search("no", Some((1, 0, 0)), None);
        assert_eq!(find.current().map(|hit| hit.start), Some(9), "a longer search stays on the current match");
        find.search("not th", Some((1, 0, 0)), None);
        assert_eq!(find.current().map(|hit| hit.start), Some(18), "and moves on from it when it is gone");
        let mut find = Find::default();
        find.set_entries(index(&items, "/tmp", false));
        find.search("not", Some((1, 0, 25)), None);
        assert_eq!(find.current().map(|hit| hit.row_id), Some("b/0".into()), "past the row's last match");
    }

    #[test]
    fn the_message_it_was_found_by_has_the_current_match_or_none() {
        let items = [user("a", 1, "deploy it"), user("b", 2, "it was a deploy")];
        let mut find = Find::default();
        find.search("deploy", None, Some("b"));
        assert_eq!(find.current_index(), None, "it waits for the whole thread");
        find.set_entries(index(&items, "/tmp", false));
        find.search("deploy", None, Some("b"));
        assert_eq!(find.current_index(), Some(1));
        find.search("deploy it", None, Some("b"));
        assert_eq!((find.count(), find.current_index()), (1, None), "the words are apart in that message");
    }

    #[test]
    fn what_the_server_found_before_the_thread_was_read_stays() {
        let mut find = Find::default();
        find.search("deploy", None, None);
        find.add(index(&[user("a", 1, "deploy"), user("b", 2, "deploy deploy")], "/tmp", false));
        find.set_entries(index(&[user("b", 2, "deploy"), user("c", 3, "deploy")], "/tmp", false));
        find.search("deploy", None, None);
        let hits: Vec<String> = find.hits().into_iter().map(|hit| hit.row_id).collect();
        assert_eq!(hits, ["a/0", "b/0", "b/0", "c/0"], "in the thread's order, with the server's newer message");
        find.add(index(&[user("d", 0, "deploy")], "/tmp", false));
        assert_eq!((find.count(), find.current_index()), (5, Some(1)), "the current match stays on its place");
    }

    #[test]
    fn steps_round_from_either_end() {
        let mut find = find(&[user("a", 1, "go go"), user("b", 2, "go")], "go");
        assert_eq!(find.current_index(), Some(0));
        find.step(true);
        assert_eq!(find.current_index(), Some(2));
        find.step(false);
        assert_eq!(find.current_index(), Some(0));
    }

    #[test]
    fn keeps_the_current_match_while_a_reply_grows() {
        let mut find = find(&[user("a", 1, "deploy"), reply("b", 2, "the deploy")], "deploy");
        find.step(false);
        let mut grown = rows::rendered(&reply("b", 2, "the deploy is green, deploy again"), "/tmp");
        find.update(2, &grown.remove(0));
        assert_eq!(find.count(), 3);
        assert_eq!(find.current().map(|hit| (hit.row_id, hit.start)), Some(("b/0".into(), 4)));
    }

    #[test]
    fn starts_round_from_the_first_past_the_last_match() {
        let items = [user("a", 1, "deploy"), user("b", 2, "deploy")];
        let mut find = Find::default();
        find.set_entries(index(&items, "/tmp", false));
        find.search("deploy", Some((3, 0, 0)), None);
        assert_eq!(find.current_index(), Some(0));
    }

    #[test]
    fn keeps_the_current_match_as_rows_come_in_before_it() {
        let mut find = find(&[user("a", 1, "deploy"), user("c", 3, "deploy")], "deploy");
        find.step(false);
        let mut earlier = rows::rendered(&user("b", 2, "deploy deploy"), "/tmp");
        find.update(2, &earlier.remove(0));
        assert_eq!((find.count(), find.current_index()), (4, Some(3)));
        find.step(true);
        assert_eq!(find.current().map(|hit| (hit.row_id, hit.start)), Some(("b/0".into(), 7)));
        let mut gone = rows::rendered(&user("b", 2, "shipped"), "/tmp");
        find.update(2, &gone.remove(0));
        assert_eq!(find.current().map(|hit| hit.row_id), Some("c/0".into()), "the next match after it");
        let mut gone = rows::rendered(&user("c", 3, "shipped"), "/tmp");
        find.update(3, &gone.remove(0));
        assert_eq!(find.current().map(|hit| hit.row_id), Some("a/0".into()), "round from the start");
    }

    #[test]
    fn says_the_matches_of_the_rows_the_client_has() {
        let items = [user("a", 1, "deploy"), user("b", 2, "deploy deploy")];
        let find = find(&items, "deploy");
        let shown = rows::rendered(&items[1], "/tmp");
        let found = find.found_rows(&shown);
        assert_eq!(found, [FoundRow { row_id: "b/0".into(), ranges: vec![[0, 6], [7, 6]], current: None }]);
    }
}
