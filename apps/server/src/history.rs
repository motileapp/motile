//! What a client is sent of a thread's transcript: its last turns first, earlier pages as it
//! scrolls, and tool calls with their long output and input cut to their start.

use motile_protocol::wire::{Item, ItemKind, PageAt, QUESTION_TOOL, ToolCall};
use serde_json::Value;

use crate::store::Store;

/// A page ends at the start of a turn once it holds this many items or bytes,
pub const PAGE_ITEMS: usize = 150;
pub const PAGE_BYTES: usize = 256 * 1024;
/// and in the middle of a turn that alone is longer than this.
pub const MOST_ITEMS: usize = 4 * PAGE_ITEMS;
pub const MOST_BYTES: usize = 1024 * 1024;

/// Output longer than this goes as its start: the collapsed row only shows that there is some, and
/// an agent's first words.
const OUTPUT_HEAD: usize = 400;
/// An input longer than this has the fields only an opened row shows cut to their first line.
const LONG_INPUT: usize = 1024;
const FIELD_HEAD: usize = 200;
/// An agent's prompt shows whole only in its opened row and its own transcript.
const OPENED_FIELDS: [&str; 7] = ["command", "content", "old_string", "new_string", "new_source", "diff", "prompt"];

/// Every item of the thread with `from <= seq < to`.
pub struct Page {
    pub items: Vec<Item>,
    pub from: u64,
    pub to: u64,
}

/// The item as clients are sent it.
pub fn for_client(mut item: Item) -> Item {
    match &mut item.kind {
        ItemKind::Tool { call } => cut(call),
        ItemKind::MergedBack { text, .. } => text.clear(),
        _ => {}
    }
    item
}

fn cut(call: &mut ToolCall) {
    if call.name == QUESTION_TOOL {
        return;
    }
    if let Some(output) = &mut call.output
        && output.len() > OUTPUT_HEAD
    {
        output.truncate(output.floor_char_boundary(OUTPUT_HEAD));
        call.cut = true;
    }
    if call.input.len() <= LONG_INPUT {
        return;
    }
    let Ok(mut input) = serde_json::from_str::<Value>(&call.input) else { return };
    if shorten(&mut input, None) {
        call.input = input.to_string();
        call.cut = true;
    }
}

/// Cuts the strings of `OPENED_FIELDS` to their first line, and says whether any was.
fn shorten(value: &mut Value, key: Option<&str>) -> bool {
    match value {
        Value::String(text) if key.is_some_and(|key| OPENED_FIELDS.contains(&key)) && text.len() > FIELD_HEAD => {
            let line = text.find('\n').unwrap_or(text.len());
            text.truncate(line.min(text.floor_char_boundary(FIELD_HEAD)));
            true
        }
        Value::Array(values) => values.iter_mut().fold(false, |cut, value| shorten(value, key) | cut),
        Value::Object(fields) => fields.iter_mut().fold(false, |cut, (key, value)| shorten(value, Some(key)) | cut),
        _ => false,
    }
}

/// A client whose copy is behind by more changed items than this starts a copy again from the
/// last turns, which is quicker than catching up.
const MOST_CHANGED: usize = MOST_ITEMS;

/// What a client that opens a thread is sent before the changes as they happen.
pub struct Opening {
    /// The client's copy is dropped, and starts again from `start`.
    pub reset: bool,
    pub items: Vec<Item>,
    pub start: Option<u64>,
}

/// The items changed after revision `since`, or the last turns and the calls that started agents
/// before them for a client without a copy, or one too far behind. `rev` is the thread's.
pub fn opening(store: &Store, thread_id: &str, since: u64, rev: u64) -> rusqlite::Result<Opening> {
    // A client ahead of the server has a copy from before the server's data was replaced.
    if since > 0 && since <= rev {
        let changed = store.items_since_at_most(thread_id, since, MOST_CHANGED)?;
        if let Some(changed) = changed {
            return Ok(Opening { reset: false, items: changed.into_iter().map(for_client).collect(), start: None });
        }
    }
    let last = last(store, thread_id)?;
    let agents = store.agent_calls_before(thread_id, last.from)?;
    let items = agents.into_iter().map(for_client).chain(last.items).collect();
    Ok(Opening { reset: since > 0, items, start: Some(last.from).filter(|from| *from > 0) })
}

/// The thread's last turns, which a client without a copy opens with.
pub fn last(store: &Store, thread_id: &str) -> rusqlite::Result<Page> {
    page(store, thread_id, &PageAt::Before { seq: u64::MAX, stop: None })
}

pub fn page(store: &Store, thread_id: &str, at: &PageAt) -> rusqlite::Result<Page> {
    match *at {
        PageAt::Before { seq, stop } => {
            let Some(last) = seq.checked_sub(1) else { return Ok(Page { items: Vec::new(), from: 0, to: 0 }) };
            let (mut items, more) = collect(store, thread_id, last, true, stop)?;
            items.reverse();
            let from = match (more, items.first()) {
                (true, Some(first)) => first.seq,
                _ => stop.map_or(0, |stop| stop + 1),
            };
            Ok(Page { items, from, to: seq })
        }
        PageAt::After { seq, stop } => forward(store, thread_id, seq + 1, stop),
        PageAt::Start { stop } => forward(store, thread_id, 0, stop),
        PageAt::Around { ref item_id } => {
            let Some(item) = store.item(thread_id, item_id)? else {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            };
            forward(store, thread_id, turn_start(store, thread_id, item.seq)?, None)
        }
    }
}

fn forward(store: &Store, thread_id: &str, from: u64, stop: Option<u64>) -> rusqlite::Result<Page> {
    let (items, more) = collect(store, thread_id, from, false, stop)?;
    let to = match (more, items.last()) {
        (true, Some(last)) => last.seq + 1,
        _ => stop.unwrap_or(u64::MAX),
    };
    Ok(Page { items, from, to })
}

/// Where the turn of the item at `seq` starts, or a page before it when the turn is longer.
fn turn_start(store: &Store, thread_id: &str, seq: u64) -> rusqlite::Result<u64> {
    let Some(before) = seq.checked_sub(1) else { return Ok(0) };
    let (mut start, mut seen, mut found) = (0, 0, false);
    store.walk_items(thread_id, before, true, |item| {
        seen += 1;
        start = if ends_turn(&item) { item.seq + 1 } else { item.seq };
        found = ends_turn(&item) || seen >= PAGE_ITEMS;
        !found
    })?;
    Ok(if found { start } else { 0 })
}

/// The items from `seq` on, backwards when `back`, as far as the budget and `stop` let a page go,
/// and whether there are more beyond them.
fn collect(
    store: &Store,
    thread_id: &str,
    seq: u64,
    back: bool,
    stop: Option<u64>,
) -> rusqlite::Result<(Vec<Item>, bool)> {
    let (mut items, mut bytes, mut more) = (Vec::<Item>::new(), 0, false);
    store.walk_items(thread_id, seq, back, |item| {
        if stop.is_some_and(|stop| if back { item.seq <= stop } else { item.seq >= stop }) {
            return false;
        }
        let item = for_client(item);
        let full = items.len() >= PAGE_ITEMS || bytes >= PAGE_BYTES;
        // Going back, the item that ends a turn is where the page starts; going on, it is the last.
        let turn_starts = if back { ends_turn(&item) } else { items.last().is_some_and(ends_turn) };
        if (full && turn_starts) || items.len() >= MOST_ITEMS || bytes >= MOST_BYTES {
            more = true;
            return false;
        }
        bytes += serde_json::to_string(&item).map_or(0, |text| text.len());
        items.push(item);
        true
    })?;
    Ok((items, more))
}

fn ends_turn(item: &Item) -> bool {
    item.parent.is_none() && matches!(item.kind, ItemKind::TurnEnd { .. })
}

/// The items that show the images and videos from `before` places before the one at `found` to
/// `after` places after it, by their places in `counts`, and the place of the first one's first.
/// `starts` is where each item's first is.
pub fn media_window(
    starts: &[u32],
    counts: &[(String, u32, u32)],
    found: u32,
    before: u32,
    after: u32,
) -> (u32, Vec<usize>) {
    let (from, to) = (found.saturating_sub(before), found.saturating_add(after));
    let within: Vec<usize> =
        (0..counts.len()).filter(|&at| starts[at] <= to && starts[at] + counts[at].1 > from).collect();
    (within.first().map_or(0, |&at| starts[at]), within)
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{Actor, SEND_TO_USER_TOOL, ToolStatus};

    use super::*;

    #[test]
    fn the_media_window_has_every_item_that_shows_one_of_its_places() {
        let counts: Vec<(String, u32, u32)> =
            [3, 1, 4, 2].iter().enumerate().map(|(at, count)| (format!("i{at}"), *count, 0)).collect();
        let starts = [0, 3, 4, 8];

        assert_eq!(media_window(&starts, &counts, 4, 1, 1), (3, vec![1, 2]));
        assert_eq!(media_window(&starts, &counts, 0, 20, 20), (0, vec![0, 1, 2, 3]));
        assert_eq!(media_window(&starts, &counts, 9, 0, 0), (8, vec![3]));
    }

    fn call(name: &str, input: Value, output: &str) -> ToolCall {
        ToolCall {
            id: "c".into(),
            name: name.into(),
            input: input.to_string(),
            output: Some(output.into()),
            status: ToolStatus::Succeeded,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        }
    }

    #[test]
    fn long_output_and_the_bodies_only_an_opened_row_shows_are_cut_to_their_start() {
        let body = format!("first line\n{}", "x".repeat(4000));
        let mut long = call("Write", serde_json::json!({"file_path": "/a.rs", "content": body}), &"é".repeat(1000));
        cut(&mut long);

        let input: Value = serde_json::from_str(&long.input).unwrap();
        assert_eq!(input, serde_json::json!({"file_path": "/a.rs", "content": "first line"}));
        assert!(long.output.as_ref().is_some_and(|output| output.len() <= OUTPUT_HEAD && output.starts_with('é')));
        assert!(long.cut);

        let mut short = call("Bash", serde_json::json!({"command": "ls"}), "a\nb");
        let before = short.clone();
        cut(&mut short);
        assert_eq!(short, before);

        let question = serde_json::json!({"questions": [{"question": "x".repeat(2000)}]});
        let mut asked = call(QUESTION_TOOL, question, &"\"Which?\"=\"Blue\" ".repeat(100));
        let before = asked.clone();
        cut(&mut asked);
        assert_eq!(asked, before);

        let program = format!("```openui-lang\nroot = Text(\"{}\")\n```", "x".repeat(4000));
        let mut sent = call(SEND_TO_USER_TOOL, serde_json::json!({ "message": program }), "Shown to the user.");
        let before = sent.clone();
        cut(&mut sent);
        assert_eq!(sent, before);
    }
}
