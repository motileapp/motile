//! A thread's highlights: where its rows show them, what a selection makes of them, and the list of
//! the panel's Highlights tab, which shows at once as last kept on this device.

use std::cmp::Ordering;

use motile_protocol::highlights::{Place, Said};
use motile_protocol::models;
use motile_protocol::search::fold_char;
use motile_protocol::wire::{Actor, Highlight, HighlightAt, Item};
use serde::{Deserialize, Serialize};

use crate::pull_request::Text;
use crate::render::markdown::{self, ParaKind, Prose, Source};
use crate::render::rows::{self, ChipMember, MessageAvatar};
use crate::usage::agent_name;

mod excerpt;

/// How many highlights the tab loads at a time, and how many are checked with the server at once.
const PAGE: usize = 30;
const MOST_CHECKED: usize = 300;
/// How many this device keeps, to show at once.
const MOST_KEPT: usize = 60;

/// Highlighted words in a row's text, in UTF-16 units.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Mark {
    pub start: u32,
    pub len: u32,
    pub id: String,
}

/// The highlights of an open thread, once its Highlights tab asked for them: the latest, as far as
/// they are loaded, a page at a time.
#[derive(Default)]
pub struct Highlights {
    listed: Vec<Listed>,
    /// How many the thread has, as its server said.
    total: usize,
    /// The last of those loaded, when the thread has more before it.
    end: Option<HighlightAt>,
    wanted: usize,
    /// They are the server's, not only what this device kept.
    loaded: bool,
    /// Whether what is loaded is to be checked with the server.
    unchecked: bool,
    /// Whether only the server can say how many there are now.
    uncounted: bool,
    under_way: Option<Page>,
    /// The items that changed since the server was asked.
    changed: Vec<Item>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Latest,
    Before,
    Count,
}

/// What to ask the server for: the latest `count`, or those before one.
#[derive(Clone, PartialEq, Debug)]
pub struct Ask {
    pub before: Option<HighlightAt>,
    pub count: u32,
}

/// What the server answered.
#[derive(Serialize, Deserialize, Default)]
pub struct Answer {
    pub items: Vec<Item>,
    pub total: usize,
    pub end: Option<HighlightAt>,
    #[serde(skip)]
    pub rev: u64,
}

/// An item with highlights, and how the tab shows them.
struct Listed {
    item: Item,
    views: Vec<HighlightView>,
}

/// A highlight as the client lists it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct HighlightView {
    pub id: String,
    pub item_id: String,
    /// The words, to copy.
    pub text: String,
    /// The words as they look in the chat.
    pub excerpt: Prose,
    /// Who highlighted it: an agent by its avatar, a bot by its face, and the user by neither.
    pub avatar: MessageAvatar,
    pub bot: Option<ChipMember>,
    /// Their name: the agent's is its model's.
    pub author: String,
    pub at: f64,
}

fn author(by: &Actor) -> String {
    match by {
        Actor::Agent { model, .. } if !model.is_empty() => models::name(model),
        Actor::Agent { agent, .. } => agent_name(*agent).to_string(),
        Actor::Bot { name, .. } => name.clone(),
        Actor::User { .. } | Actor::Server { .. } | Actor::Unknown => "You".to_string(),
    }
}

impl Listed {
    fn new(item: Item, cwd: &str) -> Self {
        let rows = rows::rendered(&item, cwd);
        let message = rows::message(&item, &rows);
        let views = item.highlights.iter().map(|highlight| {
            let shown = excerpt::of(&rows, &message, highlight).unwrap_or_else(|| {
                let read = Said::of(&item).map(|said| said.read(&(highlight.start..highlight.end)));
                excerpt::plain(&read.unwrap_or_default())
            });
            HighlightView {
                id: highlight.id.clone(),
                item_id: item.id.clone(),
                text: excerpt::text(&shown),
                excerpt: excerpt::start(shown),
                avatar: MessageAvatar::of(&highlight.by),
                bot: rows::acting_bot(&highlight.by),
                author: author(&highlight.by),
                at: highlight.at,
            }
        });
        Self { views: views.collect(), item }
    }

    fn shows(&self, item: &Item) -> bool {
        self.item.highlights == item.highlights && self.item.message() == item.message()
    }
}

/// The latest first.
fn latest(a: &HighlightView, b: &HighlightView) -> Ordering {
    b.at.total_cmp(&a.at).then_with(|| b.id.cmp(&a.id))
}

impl Highlights {
    pub fn kept(kept: Answer, cwd: &str) -> Self {
        let listed = kept.items.into_iter().map(|item| Listed::new(item, cwd)).collect();
        Self { listed, total: kept.total, end: kept.end, unchecked: true, ..Self::default() }
    }

    /// The latest of what the server has, for this device to keep.
    pub fn to_keep(&self) -> Option<Answer> {
        if !self.loaded {
            return None;
        }
        let views = self.shown();
        let cut = views.get(MOST_KEPT - 1).filter(|_| views.len() > MOST_KEPT);
        let end = cut.map(|view| HighlightAt { id: view.id.clone(), at: view.at }).or(self.end.clone());
        let kept = &views[..views.len().min(MOST_KEPT)];
        let holds = |listed: &&Listed| kept.iter().any(|view| view.item_id == listed.item.id);
        let items = self.listed.iter().filter(holds).map(|listed| listed.item.clone()).collect();
        Some(Answer { items, total: self.total(), end, rev: 0 })
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Has at least the latest `count` loaded.
    pub fn want(&mut self, count: usize) {
        self.wanted = self.wanted.max(count);
    }

    /// The thread may have changed unseen: what is loaded stays until the server says what it is now.
    pub fn outdate(&mut self) {
        self.unchecked = true;
    }

    /// What to ask the server for next, one page at a time.
    pub fn next_ask(&mut self) -> Option<Ask> {
        if self.under_way.is_some() {
            return None;
        }
        let shown = self.shown().len();
        let (page, before, count) = match &self.end {
            _ if self.unchecked => (Page::Latest, None, self.wanted.max(shown).clamp(PAGE, MOST_CHECKED)),
            Some(end) if shown < self.wanted => {
                (Page::Before, Some(end.clone()), (self.wanted - shown).clamp(PAGE, MOST_CHECKED))
            }
            Some(_) if self.uncounted => (Page::Count, None, 0),
            _ => return None,
        };
        self.under_way = Some(page);
        self.uncounted = false;
        self.unchecked = false;
        self.changed.clear();
        Some(Ask { before, count: count as u32 })
    }

    /// The page under way didn't come, so it is to be asked for again.
    pub fn failed(&mut self) {
        match self.under_way.take() {
            Some(Page::Latest) => self.unchecked = true,
            Some(Page::Count) => self.uncounted = true,
            Some(Page::Before) | None => {}
        }
    }

    /// Takes the page the server has, with what changed since.
    pub fn take(&mut self, answer: Answer, cwd: &str) {
        let Some(page) = self.under_way.take() else { return };
        self.total = answer.total;
        if page == Page::Latest {
            self.listed.retain(|listed| answer.items.iter().any(|item| item.id == listed.item.id));
            self.loaded = true;
        }
        if page != Page::Count {
            self.end = answer.end;
        }
        for item in answer.items {
            self.put(&item, cwd);
        }
        let changed = std::mem::take(&mut self.changed).into_iter().filter(|item| item.rev > answer.rev);
        let changed: Vec<Item> = changed.collect();
        self.take_items(&changed, cwd);
    }

    /// Whether the items' highlights changed the list.
    pub fn take_items(&mut self, items: &[Item], cwd: &str) -> bool {
        let mut changed = false;
        for item in items {
            if self.under_way.is_some() {
                self.changed.push(item.clone());
            }
            changed |= self.put(item, cwd);
        }
        self.uncounted |= changed;
        changed
    }

    fn put(&mut self, item: &Item, cwd: &str) -> bool {
        let held = self.listed.iter().position(|listed| listed.item.id == item.id);
        if held.map_or(item.highlights.is_empty(), |index| self.listed[index].shows(item)) {
            return false;
        }
        if let Some(index) = held {
            self.listed.remove(index);
        }
        if !item.highlights.is_empty() {
            self.listed.push(Listed::new(item.clone(), cwd));
        }
        true
    }

    /// Those loaded, the latest first. An item may have others, from before what is loaded.
    fn shown(&self) -> Vec<&HighlightView> {
        let mut views: Vec<&HighlightView> = self.listed.iter().flat_map(|listed| &listed.views).collect();
        views.sort_by(|a, b| latest(a, b));
        let Some(end) = &self.end else { return views };
        let last = views.iter().position(|view| view.id == end.id);
        views.truncate(last.map_or_else(|| views.partition_point(|view| view.at >= end.at), |last| last + 1));
        views
    }

    /// The highlights as the tab lists them, the latest first.
    pub fn views(&self) -> Vec<HighlightView> {
        self.shown().into_iter().cloned().collect()
    }

    /// How many the thread has, with those not loaded.
    pub fn total(&self) -> usize {
        let shown = self.shown().len();
        if self.end.is_none() { shown } else { self.total.max(shown + 1) }
    }

    /// The highlight, and its words as they read in the chat.
    pub fn find(&self, item_id: &str, id: &str) -> Option<(&Highlight, &str)> {
        let listed = self.listed.iter().find(|listed| listed.item.id == item_id)?;
        let at = listed.item.highlights.iter().position(|highlight| highlight.id == id)?;
        Some((&listed.item.highlights[at], &listed.views[at].text))
    }
}

fn plain(markdown: &str) -> String {
    let blocks = crate::pull_request::text(markdown);
    let texts = blocks.iter().map(|block| match block {
        Text::Prose { prose } => unmarked(prose),
        Text::Code { code, .. } => code.clone(),
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// The text without the markers of its lists' items.
fn unmarked(prose: &Prose) -> String {
    let units: Vec<u16> = prose.text.encode_utf16().collect();
    let paras = prose.paras.iter().map(|para| {
        let text = String::from_utf16_lossy(&units[para.start as usize..(para.start + para.len) as usize]);
        let marked = matches!(para.kind, ParaKind::ListItem { marker: true, .. });
        let words = text.split_once('\t').filter(|_| marked).map_or(text.as_str(), |(_, words)| words);
        words.trim_end().to_string()
    });
    paras.collect::<Vec<_>>().join("\n")
}

/// An item's message, and the rows that show it.
pub struct Message<'a> {
    pub written: String,
    pub rows: Vec<Shown<'a>>,
}

/// What a row says, as far as highlights go, and where that was written.
pub struct Shown<'a> {
    pub text: &'a str,
    /// Code, which a highlight goes over but doesn't mark.
    pub code: bool,
    pub sources: Vec<Source>,
}

impl Message<'_> {
    /// The bytes of `source` that its text up to `units` past its start was written in.
    fn bytes(&self, source: &Source, units: u32) -> u32 {
        let mut left = units;
        let written = self.written.get(source.from as usize..).unwrap_or_default();
        let before = written.chars().take_while(|character| {
            let within = left > 0;
            left = left.saturating_sub(character.len_utf16() as u32);
            within
        });
        before.map(char::len_utf8).sum::<usize>() as u32
    }

    /// Where what is at `at` or first after it in the row was written.
    fn starts(&self, (row, at): At) -> Option<u32> {
        let after = |source: &&Source| source.start + source.len > at;
        let source = self.rows[row].sources.iter().filter(after).min_by_key(|source| source.start)?;
        let into = at.saturating_sub(source.start);
        Some(if source.exact { source.from + self.bytes(source, into) } else { source.from })
    }

    /// Where what ends at `at` or last before it in the row was written.
    fn ends(&self, (row, at): At) -> Option<u32> {
        let before = |source: &&Source| source.start < at;
        let source = self.rows[row].sources.iter().filter(before).max_by_key(|source| source.start)?;
        let into = source.len.min(at - source.start);
        Some(if source.exact { source.from + self.bytes(source, into) } else { source.to })
    }

    /// Where the row shows what was written in the place.
    fn shows(&self, row: &Shown, place: &Place) -> Option<(u32, u32)> {
        let units = |from: u32, to: u32| {
            let written = self.written.get(from as usize..to as usize);
            written.map_or(0, markdown::utf16_len)
        };
        let parts = row.sources.iter().filter(|source| source.from < place.end && place.start < source.to);
        let parts = parts.map(|source| {
            let end = source.start + source.len;
            if !source.exact {
                return (source.start, end);
            }
            let first = source.start + units(source.from, place.start.max(source.from));
            (first, end.min(source.start + units(source.from, place.end.min(source.to))))
        });
        let place = parts.reduce(|(start, end), (from, to)| (start.min(from), end.max(to)));
        place.filter(|(start, end)| start < end)
    }
}

/// A place in an item: the row, and how far in its text.
type At = (usize, u32);

struct Letter {
    folded: char,
    row: usize,
    start: u32,
    end: u32,
}

/// What the texts say one after the other, without their spaces, and with `bare` without their
/// punctuation and their lists' numbers, which Markdown writes otherwise.
fn letters<'a>(texts: impl IntoIterator<Item = &'a str>, bare: bool) -> Vec<Letter> {
    let mut letters = Vec::new();
    for (row, text) in texts.into_iter().enumerate() {
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let number = if bare { number(line) } else { 0 };
            for (at, character) in line.char_indices() {
                let end = start + character.len_utf16() as u32;
                let said = if bare { character.is_alphanumeric() } else { !character.is_whitespace() };
                if said && at >= number {
                    letters.push(Letter { folded: fold_char(character), row, start, end });
                }
                start = end;
            }
        }
    }
    letters
}

/// How long the number is that a list's item starts with.
fn number(line: &str) -> usize {
    let number = line.split_once('\t').map_or("", |(marker, _)| marker);
    let numbers = number.chars().all(|character| character.is_ascii_digit() || ".)".contains(character));
    if numbers { number.len() } else { 0 }
}

/// Every place of a message's rows that says `words`, from its first letter through its last, but those in code alone.
fn places(rows: &[Shown], words: &str, bare: bool) -> Vec<(At, At)> {
    let said = if bare { plain(words) } else { words.to_string() };
    let (letters, said) = (letters(rows.iter().map(|row| row.text), bare), letters([said.as_str()], bare));
    if said.is_empty() {
        return Vec::new();
    }
    let same = letters.windows(said.len()).filter(|run| run.iter().zip(&said).all(|(a, b)| a.folded == b.folded));
    let places = same.map(|run| {
        let (first, last) = (&run[0], &run[run.len() - 1]);
        ((first.row, first.start), (last.row, last.end))
    });
    places.filter(|(from, to)| rows[from.0..=to.0].iter().any(|row| !row.code && !row.text.is_empty())).collect()
}

/// The marks of each row, in order, none over another.
pub fn marks(message: &Message, highlights: &[Highlight]) -> Vec<Vec<Mark>> {
    let marked = message.rows.iter().map(|row| {
        let shown = highlights.iter().filter(|_| !row.code).filter_map(|highlight| {
            let (start, end) = message.shows(row, &(highlight.start..highlight.end))?;
            Some(Mark { start, len: end - start, id: highlight.id.clone() })
        });
        let mut marks: Vec<Mark> = shown.collect();
        marks.sort_by_key(|mark| mark.start);
        let mut free = 0;
        marks.retain_mut(|mark| {
            let end = mark.start + mark.len;
            mark.start = mark.start.max(free);
            mark.len = end.saturating_sub(mark.start);
            free = free.max(end);
            mark.len > 0
        });
        marks
    });
    marked.collect()
}

/// The first row a highlight is in, and where in its text.
pub fn first_mark(message: &Message, highlight: &Highlight) -> Option<(usize, [u32; 2])> {
    let marks = marks(message, std::slice::from_ref(highlight));
    marks.iter().enumerate().find_map(|(row, marks)| marks.first().map(|mark| (row, [mark.start, mark.len])))
}

/// What highlighting selected words adds.
#[derive(Debug, PartialEq)]
pub struct Added {
    pub place: Place,
    /// The highlights it grew out of.
    pub replaces: Vec<String>,
}

/// What highlighting `words`, selected about `start` in the text of `row`, adds. `None` if they
/// are highlighted already.
pub fn added(
    message: &Message,
    held: &[Highlight],
    row: usize,
    start: u32,
    words: &str,
) -> Result<Option<Added>, &'static str> {
    let closest = |bare| {
        let selected = places(&message.rows, words, bare).into_iter().filter(|(from, _)| from.0 == row);
        selected.min_by_key(|(from, _)| from.1.abs_diff(start))
    };
    // A client that copies a link as Markdown selects it so too.
    let selected = closest(false).or_else(|| closest(true));
    let written = selected.and_then(|(from, to)| Some(message.starts(from)?..message.ends(to)?));
    let mut place = written.filter(|place| place.start < place.end).ok_or("That can't be highlighted.")?;
    let mut others: Vec<&Highlight> = held.iter().collect();
    let mut replaces = Vec::new();
    while let Some(index) = others.iter().position(|held| held.start < place.end && place.start < held.end) {
        let held = others.swap_remove(index);
        if held.start <= place.start && place.end <= held.end {
            return Ok(None);
        }
        replaces.push(held.id.clone());
        place = place.start.min(held.start)..place.end.max(held.end);
    }
    Ok(Some(Added { place, replaces }))
}

#[cfg(test)]
pub fn an_agent() -> Actor {
    let fields = serde_json::json!({
        "type": "agent", "thread_id": "t", "agent": "claude", "account": "", "model": "claude-opus-5-6"
    });
    serde_json::from_value(fields).unwrap()
}

/// A highlight of the first `words` in `message`, as they are written there.
#[cfg(test)]
pub fn highlight_of(message: &str, id: &str, words: &str, at: f64) -> Highlight {
    let start = message.find(words).expect("the message has the words") as u32;
    Highlight { id: id.into(), start, end: start + words.len() as u32, by: Actor::Unknown, at }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{Item, PointedFile};

    use super::*;
    use crate::render::rows::Row;

    const REPLY: &str = "All **three** run `1.4`, see [the log](https://a.b/c).\n\n```sh\nnpm test\n```\n\n\
                         1. Stop \u{1f600} it\n2. Wait &amp; rest\n\nThen rest, then rest.";

    fn item(id: &str, rev: u64, kind: &str, text: &str, highlights: Vec<Highlight>) -> Item {
        let fields = serde_json::json!({
            "id": id, "seq": rev, "rev": rev, "created_at": 0.0, "type": kind, "text": text, "attachments": [],
            "highlights": highlights
        });
        serde_json::from_value(fields).unwrap()
    }

    fn slice(text: &str, start: u32, len: u32) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[start as usize..(start + len) as usize]).unwrap()
    }

    /// What each row marks of the message for the words highlighted, as it reads there.
    fn marked(item: &Item, words: &[(&str, &str)]) -> Vec<Vec<(String, String)>> {
        let rows = rows::rendered(item, "/");
        let message = rows::message(item, &rows);
        let highlights: Vec<Highlight> =
            words.iter().map(|(id, words)| highlight_of(&message.written, id, words, 0.0)).collect();
        let read = |(row, marks): (&Shown, Vec<Mark>)| {
            marks.into_iter().map(|mark| (mark.id, slice(row.text, mark.start, mark.len))).collect()
        };
        message.rows.iter().zip(marks(&message, &highlights)).map(read).collect()
    }

    /// What the selection of `words` in the row highlights, as it is written.
    fn selected(item: &Item, row: usize, words: &str, nth: usize) -> String {
        let rows = rows::rendered(item, "/");
        let message = rows::message(item, &rows);
        let first = words.lines().next().unwrap();
        let start = message.rows[row].text.match_indices(first).nth(nth).map_or(0, |(at, _)| at) as u32;
        let added = added(&message, &[], row, start, words).unwrap().unwrap();
        message.written[added.place.start as usize..added.place.end as usize].to_string()
    }

    #[test]
    fn a_place_is_marked_in_every_row_that_shows_it_but_code() {
        let reply = item("a", 1, "assistant", REPLY, vec![]);
        let of = |words: &str| marked(&reply, &[("a", words)]);
        let mark = |text: &str| vec![("a".to_string(), text.to_string())];
        assert_eq!(of("three** run `1.4`, see [the log"), [mark("three run 1.4, see the log"), vec![], vec![]]);
        let through = of("the log](https://a.b/c).\n\n```sh\nnpm test\n```\n\n1. Stop \u{1f600}");
        assert_eq!(through, [mark("the log."), vec![], mark("Stop \u{1f600}")]);
        assert_eq!(of("it\n2. Wait &amp;")[2], mark("it\n2.\tWait &"));
        assert!(of("npm test").iter().all(Vec::is_empty));
        let over = marked(&reply, &[("b", "run `1.4`"), ("a", "three** run")]);
        assert_eq!(over[0], [mark("three run"), vec![("b".to_string(), " 1.4".to_string())]].concat());
        let mine = item("a", 1, "user", "Run **it** \u{1f600} on Friday", vec![]);
        assert_eq!(marked(&mine, &[("a", "it** \u{1f600} on")]), [mark("it** \u{1f600} on")]);
    }

    #[test]
    fn a_selection_is_the_place_it_was_written_in() {
        let reply = item("a", 1, "assistant", REPLY, vec![]);
        assert_eq!(selected(&reply, 0, "three run 1.4", 0), "three** run `1.4");
        assert_eq!(selected(&reply, 0, "[the log](https://a.b/c).", 0), "the log");
        assert_eq!(selected(&reply, 2, "rest", 0), "rest");
        assert_eq!(
            selected(&reply, 2, "1.\tStop \u{1f600} it\n2.\tWait & rest", 0),
            "Stop \u{1f600} it\n2. Wait &amp; rest"
        );
        assert!(selected(&reply, 0, "log.\nnpm test\n1.\tStop", 0).ends_with("1. Stop"));
        let last = "First then rest, then rest.";
        let mine = item("a", 1, "user", last, vec![]);
        let rows = rows::rendered(&mine, "/");
        let second = added(&rows::message(&mine, &rows), &[], 0, 17, "then rest").unwrap().unwrap();
        assert_eq!(second.place, 17..26, "the one that was selected");
    }

    #[test]
    fn a_chip_is_highlighted_whole() {
        let mut reply = item("a", 1, "assistant", "See `src/hub.rs` and [Fix it](motile://thread/s1/t1).", vec![]);
        reply.files = vec![PointedFile { named: "src/hub.rs".into(), path: "src/hub.rs".into() }];
        assert_eq!(selected(&reply, 0, "See hub.rs", 0), "See `src/hub.rs");
        assert_eq!(marked(&reply, &[("a", "hub.rs` and")])[0][0].1.trim(), "hub.rs and");
        assert_eq!(selected(&reply, 0, "and Fix it", 0), "and [Fix it");
        let quote = item("a", 1, "assistant", "Read [it is up](motile://quote/s1/t1/i1) first.", vec![]);
        assert_eq!(selected(&quote, 0, "Read it is up", 0), "Read [it is up](motile://quote/s1/t1/i1)");
    }

    #[test]
    fn a_selection_over_a_highlight_grows_it() {
        let text = "One **two** three four.\n\nFive six.";
        let reply = item("a", 1, "assistant", text, vec![]);
        let rows: Vec<Row> = rows::rendered(&reply, "/");
        let message = rows::message(&reply, &rows);
        let held = [highlight_of(text, "a", "two** three", 0.0), highlight_of(text, "b", "four.\n\nFive", 0.0)];
        let adds = |words: &str| {
            let added = added(&message, &held, 0, 0, words).unwrap()?;
            Some((text[added.place.start as usize..added.place.end as usize].to_string(), added.replaces.join(" ")))
        };
        assert_eq!(adds("One two"), Some(("One **two** three".into(), "a".into())));
        assert_eq!(adds("two"), None, "it is highlighted already");
        assert_eq!(adds("three four"), Some(("two** three four.\n\nFive".into(), "a b".into())));
        assert!(added(&message, &held, 0, 0, "gone").is_err());
    }

    #[test]
    fn highlights_list_the_latest_first_and_whose_they_are() {
        let by_agent = |highlight| Highlight { by: an_agent(), ..highlight };
        let (first, second) = ("All **three** run `1.4`", "Deploy it\nthen rest");
        let items = vec![
            item("a", 1, "assistant", first, vec![by_agent(highlight_of(first, "1", "three", 5.0))]),
            item("b", 2, "user", second, vec![highlight_of(second, "2", "it\nthen", 9.0)]),
        ];
        let views = Highlights::kept(Answer { items, ..Answer::default() }, "/").views();
        let read: Vec<(&str, &str, MessageAvatar)> =
            views.iter().map(|view| (view.text.as_str(), view.author.as_str(), view.avatar)).collect();
        let opus = ("three", "Claude Opus 5.6", MessageAvatar::Claude);
        assert_eq!(read, [("it\nthen", "You", MessageAvatar::None), opus]);
    }

    fn one(id: &str, rev: u64, at: f64) -> Item {
        item(id, rev, "assistant", "one two", vec![highlight_of("one two", id, "one", at)])
    }

    fn ids(highlights: &Highlights) -> Vec<String> {
        highlights.views().into_iter().map(|view| view.id).collect()
    }

    #[test]
    fn what_changed_while_the_server_was_asked_stays() {
        let kept = || Answer { items: vec![one("old", 1, 1.0)], total: 1, end: None, rev: 7 };
        let mut highlights = Highlights::kept(kept(), "/");
        assert!(highlights.next_ask().is_some() && highlights.next_ask().is_none());
        assert!(highlights.take_items(&[item("old", 8, "assistant", "one two", vec![])], "/"), "removed since");
        assert!(highlights.take_items(&[one("new", 9, 2.0)], "/"));
        highlights.take(kept(), "/");
        assert_eq!((ids(&highlights), highlights.total()), (vec!["new".to_string()], 1));
        assert!(!highlights.take_items(&[item("c", 10, "assistant", "one two", vec![])], "/"));
        assert!(highlights.next_ask().is_none(), "all of them are here");
    }

    #[test]
    fn older_highlights_load_a_page_at_a_time() {
        let end = |id: &str, at| Some(HighlightAt { id: id.into(), at });
        let mut highlights = Highlights::kept(Answer::default(), "/");
        highlights.want(1);
        assert_eq!(highlights.next_ask(), Some(Ask { before: None, count: PAGE as u32 }));
        // An item brings its highlights from before the page too, which don't show yet.
        let both = vec![highlight_of("one two", "4", "one", 4.0), highlight_of("one two", "1", "two", 1.0)];
        let items = vec![one("5", 5, 5.0), item("both", 4, "assistant", "one two", both)];
        highlights.take(Answer { items, total: 5, end: end("4", 4.0), rev: 9 }, "/");
        assert_eq!((ids(&highlights), highlights.total()), (vec!["5".to_string(), "4".to_string()], 5));
        assert!(highlights.next_ask().is_none(), "as many as were wanted are here");

        assert!(highlights.take_items(&[one("6", 10, 6.0)], "/"));
        assert_eq!(highlights.next_ask(), Some(Ask { before: None, count: 0 }), "only the server can count them");
        highlights.take(Answer { total: 6, rev: 10, ..Answer::default() }, "/");
        assert_eq!((highlights.views().len(), highlights.total()), (3, 6));

        highlights.want(4);
        assert_eq!(highlights.next_ask(), Some(Ask { before: end("4", 4.0), count: PAGE as u32 }));
        highlights.failed();
        assert!(highlights.next_ask().is_some(), "it is asked for again");
        let items = vec![one("3", 3, 3.0), one("2", 2, 2.0)];
        highlights.take(Answer { items, total: 6, end: None, rev: 10 }, "/");
        assert_eq!((ids(&highlights).join(" "), highlights.total()), ("6 5 4 3 2 1".to_string(), 6));
    }

    #[test]
    fn only_the_latest_are_kept_on_this_device() {
        let items: Vec<Item> = (0..MOST_KEPT as u64 + 5).map(|at| one(&format!("{at:03}"), at, at as f64)).collect();
        let mut highlights = Highlights::kept(Answer::default(), "/");
        assert!(highlights.to_keep().is_none() && highlights.next_ask().is_some());
        highlights.take(Answer { total: items.len(), items, end: None, rev: 1 }, "/");
        let kept = Highlights::kept(highlights.to_keep().unwrap(), "/");
        assert_eq!((kept.views().len(), kept.total()), (MOST_KEPT, MOST_KEPT + 5));
        assert_eq!(kept.views()[..], highlights.views()[..MOST_KEPT]);
    }
}
