use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use motile_protocol::wire::{Item, MediaAt};
use serde::{Deserialize, Serialize};

use crate::gallery::{self, Shown};

/// How many the viewer has loaded on either side of the one it shows, and how few it lets that get.
pub const AROUND: usize = 30;
const FEW: usize = 10;
/// How many are checked with the server at once, at most.
const MOST_CHECKED: usize = 500;

/// Which of a thread's lists of images and videos: the Media tab's, from the newest down, or the
/// viewer's, around one that was opened from the chat.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Listed {
    Tab,
    Viewer,
}

/// What a client does with the images and videos it is sent: they are all of its list, or go on it
/// at one side.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Placed {
    All,
    Older,
    Newer,
}

/// What changed of a list since the client was last told: the images and videos, the oldest first,
/// and how many the thread has on either side of those loaded.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Change {
    pub placed: Placed,
    pub media: Vec<Shown>,
    pub older: usize,
    pub newer: usize,
    /// How many of all of the thread's are videos.
    pub videos: usize,
}

/// The images and videos an item shows, as of its revision.
#[derive(Clone, PartialEq, Debug)]
pub struct Showing {
    pub item: String,
    pub seq: u64,
    pub rev: u64,
    pub media: Vec<Shown>,
}

impl Showing {
    pub fn of(item: &Item, cwd: &str) -> Self {
        Self { item: item.id.clone(), seq: item.seq, rev: item.rev, media: gallery::of_item(item, cwd) }
    }

    fn videos(&self) -> usize {
        self.media.iter().filter(|shown| shown.video).count()
    }
}

/// A stretch of a thread's images and videos as this device kept it.
#[derive(Default, PartialEq, Debug)]
pub struct Kept {
    pub items: Vec<Showing>,
    pub older: usize,
    pub newer: usize,
    pub videos: usize,
}

/// What this device has to keep of a change: the stretches of `seq` that are no longer as kept, then
/// the items, and how many images and videos the thread has.
#[derive(PartialEq, Debug)]
pub struct Unkept {
    pub outdated: Vec<RangeInclusive<u64>>,
    pub items: Vec<Showing>,
    pub total: usize,
    pub videos: usize,
}

/// What to ask the server for: those up to `before` and `after` on either side of `at`.
#[derive(Clone, PartialEq, Debug)]
pub struct Ask {
    pub at: MediaAt,
    pub before: u32,
    pub after: u32,
}

/// What the server answered: the items, how many images and videos the thread has before the first
/// of them and in all, and whether it still has the one asked for.
pub struct Answer {
    pub total: usize,
    pub videos: usize,
    pub rev: u64,
    pub first: usize,
    pub found: bool,
    pub items: Vec<Showing>,
}

/// What a client wants loaded.
#[derive(Clone, PartialEq, Debug)]
enum Wanted {
    Newest(usize),
    Around { item: String, media: String },
}

#[derive(Clone, PartialEq, Debug)]
enum Page {
    /// The newest, or those around the one the viewer opened at.
    First,
    /// Those kept here before that one, which the server may have others for.
    Check {
        at: MediaAt,
        before: usize,
    },
    Older(usize),
    Newer(usize),
}

/// A thread's images and videos as far as they are loaded: a stretch without holes, by the item
/// that shows them. What this device kept shows at once and is checked with the server behind it.
/// It goes on a page at a time from the image or the video at its end, and an item that arrives or
/// changes brings its own.
pub struct MediaList {
    /// Told apart from the list it took the place of, whose answers may still come.
    pub id: u64,
    items: HashMap<String, Showing>,
    older: usize,
    newer: usize,
    /// How many of those not loaded are videos.
    videos_beyond: usize,
    wanted: Wanted,
    /// Whether what is loaded is a stretch of the thread's, with the counts around it.
    loaded: bool,
    /// Whether the first page is to be asked for.
    unchecked: bool,
    checks: Vec<Page>,
    /// Whether some came after those loaded, which only the server can count.
    uncounted: bool,
    under_way: Option<Page>,
    /// What came while the first page was awaited, which may be newer than it.
    arrived: HashMap<String, Showing>,
    outdated: Vec<RangeInclusive<u64>>,
    unkept: HashSet<String>,
    sent: Option<(Vec<Shown>, usize, usize, usize)>,
}

impl MediaList {
    /// The newest `count`.
    pub fn newest(id: u64, count: usize) -> Self {
        Self::new(id, Wanted::Newest(count))
    }

    /// Those around that file of that item.
    pub fn around(id: u64, item: String, media: String) -> Self {
        Self::new(id, Wanted::Around { item, media })
    }

    fn new(id: u64, wanted: Wanted) -> Self {
        Self {
            id,
            items: HashMap::new(),
            older: 0,
            newer: 0,
            videos_beyond: 0,
            wanted,
            loaded: false,
            unchecked: true,
            checks: Vec::new(),
            uncounted: false,
            under_way: None,
            arrived: HashMap::new(),
            outdated: Vec::new(),
            unkept: HashSet::new(),
            sent: None,
        }
    }

    /// Starts with what this device kept, until the server says what it is now.
    pub fn restore(mut self, kept: Kept) -> Self {
        let videos: usize = kept.items.iter().map(Showing::videos).sum();
        self.items = by_item(kept.items);
        (self.older, self.newer) = (kept.older, kept.newer);
        self.videos_beyond = kept.videos.saturating_sub(videos);
        self.loaded = true;
        self
    }

    /// Has at least the newest `count` loaded.
    pub fn want_newest(&mut self, count: usize) {
        if let Wanted::Newest(wanted) = &mut self.wanted {
            *wanted = count.max(*wanted);
        }
    }

    /// Has those around that file of that item loaded. Gives whether the list goes on to it.
    pub fn want_around(&mut self, item: &str, media: &str) -> bool {
        let has = |showing: &Showing| showing.media.iter().any(|shown| shown.media == media);
        if !self.items.get(item).is_some_and(has) {
            return false;
        }
        self.wanted = Wanted::Around { item: item.into(), media: media.into() };
        true
    }

    /// How many more older ones are wanted than are loaded, and the `seq` they come before.
    pub fn lacks_older(&self) -> Option<(usize, u64)> {
        let Wanted::Newest(wanted) = self.wanted else { return None };
        let lacking = wanted.saturating_sub(self.count()).min(self.older);
        let oldest = self.shows().map(|showing| showing.seq).min()?;
        (self.loaded && lacking > 0).then_some((lacking, oldest))
    }

    /// Goes on with older ones this device kept, which are checked with the server behind it.
    pub fn take_kept(&mut self, items: Vec<Showing>) {
        let Some((oldest, _)) = self.ends() else { return };
        let count: usize = items.iter().map(|showing| showing.media.len()).sum();
        if count == 0 {
            return;
        }
        self.videos_beyond = self.videos_beyond.saturating_sub(items.iter().map(Showing::videos).sum());
        self.older = self.older.saturating_sub(count);
        self.items.extend(by_item(items));
        self.checks.push(Page::Check { at: oldest, before: count });
    }

    /// The thread may have changed unseen: what is loaded stays until the server says what it is now.
    pub fn outdate(&mut self) {
        self.unchecked = true;
    }

    /// The same, of a thread sent anew, whose revisions say nothing about the ones before.
    pub fn start_over(&mut self) {
        self.items.values_mut().for_each(|showing| showing.rev = 0);
        self.arrived.clear();
        self.outdate();
    }

    /// The next page to ask for, one at a time.
    pub fn next_ask(&mut self) -> Option<Ask> {
        if self.under_way.is_some() {
            return None;
        }
        let page = self.next_page()?;
        let ask = self.ask(&page)?;
        match &page {
            Page::First => self.unchecked = false,
            Page::Check { .. } => drop(self.checks.remove(0)),
            Page::Newer(_) => self.uncounted = false,
            Page::Older(_) => {}
        }
        self.under_way = Some(page);
        Some(ask)
    }

    fn next_page(&self) -> Option<Page> {
        let gone = self.ends().is_none() && self.older + self.newer > 0;
        if self.unchecked || !self.loaded || gone {
            return Some(Page::First);
        }
        if let Some(check) = self.checks.first() {
            return Some(check.clone());
        }
        let (older, newer) = self.lacking();
        if older > 0 {
            return Some(Page::Older(older));
        }
        (newer > 0 || self.uncounted).then_some(Page::Newer(newer))
    }

    /// How many to load on either side.
    fn lacking(&self) -> (usize, usize) {
        if let Wanted::Newest(_) = self.wanted {
            return (self.lacks_older().map_or(0, |(lacking, _)| lacking), 0);
        }
        let (Some(place), count) = (self.place(), self.count()) else { return (0, 0) };
        let more = |loaded: usize, left: usize| if loaded < FEW.min(loaded + left) { AROUND } else { 0 };
        (more(place, self.older), more(count - 1 - place, self.newer))
    }

    /// Where the one the viewer shows is among those loaded.
    fn place(&self) -> Option<usize> {
        let Wanted::Around { item, media } = &self.wanted else { return None };
        self.all().iter().position(|shown| shown.item == *item && shown.media == *media)
    }

    fn ask(&self, page: &Page) -> Option<Ask> {
        let ask = |at, before: usize, after: usize| Ask { at, before: before as u32, after: after as u32 };
        Some(match page {
            Page::First => match &self.wanted {
                Wanted::Around { item, media } => {
                    ask(MediaAt::Shown { item: item.clone(), media: media.clone() }, AROUND, AROUND)
                }
                Wanted::Newest(wanted) => {
                    let count = (*wanted).max(self.count()).clamp(1, MOST_CHECKED);
                    ask(MediaAt::Index { index: u32::MAX }, count - 1, 0)
                }
            },
            Page::Check { at, before } => ask(at.clone(), *before, 0),
            Page::Older(before) => ask(self.ends()?.0, *before, 0),
            Page::Newer(after) => ask(self.ends()?.1, 0, *after),
        })
    }

    /// The page under way didn't come, so it is to be asked for again.
    pub fn failed(&mut self) {
        match self.under_way.take() {
            Some(Page::First) => self.unchecked = true,
            Some(check @ Page::Check { .. }) => self.checks.insert(0, check),
            Some(Page::Newer(_)) => self.uncounted = true,
            Some(Page::Older(_)) | None => {}
        }
    }

    /// Without the server and anything kept, those of the items this device has.
    pub fn take_local(&mut self, items: Vec<Showing>) {
        if !self.loaded && self.items.is_empty() {
            self.items = by_item(items);
        }
    }

    pub fn take(&mut self, answer: Answer) {
        let Some(page) = self.under_way.take() else { return };
        // The one it was to go on from is gone, so it starts from the newest.
        if !answer.found && answer.total > 0 {
            self.unchecked = true;
            if page == Page::First {
                self.wanted = Wanted::Newest(AROUND);
            }
            return;
        }
        let shown: usize = answer.items.iter().map(|showing| showing.media.len()).sum();
        let after = answer.total.saturating_sub(answer.first + shown);
        let seqs = || answer.items.iter().map(|showing| showing.seq);
        let low = if answer.first == 0 { 0 } else { seqs().min().unwrap_or(0) };
        let high = if after == 0 { u64::MAX } else { seqs().max().unwrap_or(u64::MAX) };

        let meets = answer.items.iter().any(|showing| self.items.contains_key(&showing.item));
        if !self.loaded || !meets {
            self.items.clear();
            self.checks.clear();
            self.outdated.push(0..=u64::MAX);
        }
        let sent: HashSet<&str> = answer.items.iter().map(|showing| showing.item.as_str()).collect();
        self.items.retain(|item, showing| {
            !(low..=high).contains(&showing.seq) || showing.rev > answer.rev || sent.contains(item.as_str())
        });
        self.outdated.push(low..=high);
        self.unkept
            .extend(self.items.values().filter(|showing| showing.seq >= low).map(|showing| showing.item.clone()));
        answer.items.into_iter().for_each(|showing| self.keep(showing));

        // Those that came since the answer aren't in its counts.
        let counted = |within: &dyn Fn(u64) -> bool| -> usize {
            let items = self.items.values().filter(|showing| within(showing.seq) && showing.rev <= answer.rev);
            items.map(|showing| showing.media.len()).sum()
        };
        let (below, above) = (counted(&|seq| seq < low), counted(&|seq| seq > high));
        self.older = answer.first.saturating_sub(below);
        self.newer = after.saturating_sub(above);
        if below > answer.first {
            self.items.retain(|_, showing| showing.seq >= low);
            self.checks.clear();
            self.outdated.push(0..=low.saturating_sub(1));
            self.older = answer.first;
        }
        let from_newest = matches!(self.wanted, Wanted::Newest(_));
        self.unchecked |= above > after || from_newest && self.newer > 0;
        let counted = self.items.values().filter(|showing| showing.rev <= answer.rev);
        self.videos_beyond = answer.videos.saturating_sub(counted.map(Showing::videos).sum());
        self.loaded = true;
        if page == Page::First {
            let arrived = std::mem::take(&mut self.arrived).into_values();
            arrived.filter(|showing| showing.rev > answer.rev).for_each(|showing| self.arrive(showing));
        }
    }

    /// Takes what the items show now, as they come and change, without what the agent sent when the
    /// server doesn't count that. Gives whether any is of the list.
    pub fn take_items(&mut self, items: &[Item], cwd: &str, counts_sent: bool) -> bool {
        let mut taken = false;
        for item in items {
            let known = self.items.contains_key(&item.id) || self.arrived.contains_key(&item.id);
            let counted = gallery::has_media(item) && (counts_sent || !item.is_sent_to_user());
            if !known && !counted {
                continue;
            }
            taken = true;
            let showing = Showing::of(item, cwd);
            if !self.loaded || self.unchecked || self.under_way == Some(Page::First) {
                self.arrived.insert(showing.item.clone(), showing);
            } else {
                self.arrive(showing);
            }
        }
        taken
    }

    fn arrive(&mut self, showing: Showing) {
        if self.items.contains_key(&showing.item) {
            return self.keep(showing);
        }
        let seqs = || self.shows().map(|known| known.seq);
        if self.older > 0 && seqs().min().is_none_or(|oldest| showing.seq < oldest) {
            return;
        }
        if self.newer > 0 && seqs().max().is_none_or(|newest| showing.seq > newest) {
            self.uncounted = true;
            return;
        }
        self.keep(showing);
    }

    fn keep(&mut self, showing: Showing) {
        if self.items.get(&showing.item).is_none_or(|known| known.rev <= showing.rev) {
            self.unkept.insert(showing.item.clone());
            self.items.insert(showing.item.clone(), showing);
        }
    }

    fn shows(&self) -> impl Iterator<Item = &Showing> {
        self.items.values().filter(|showing| !showing.media.is_empty())
    }

    fn count(&self) -> usize {
        self.items.values().map(|showing| showing.media.len()).sum()
    }

    fn videos(&self) -> usize {
        self.videos_beyond + self.items.values().map(Showing::videos).sum::<usize>()
    }

    /// The oldest and the newest loaded, which the pages go on from.
    fn ends(&self) -> Option<(MediaAt, MediaAt)> {
        let at = |shown: &Shown| MediaAt::Shown { item: shown.item.clone(), media: shown.media.clone() };
        let oldest = self.shows().min_by_key(|showing| (showing.seq, &showing.item))?.media.first()?;
        let newest = self.shows().max_by_key(|showing| (showing.seq, &showing.item))?.media.last()?;
        Some((at(oldest), at(newest)))
    }

    /// Those loaded, the oldest first.
    fn all(&self) -> Vec<Shown> {
        let mut items: Vec<&Showing> = self.items.values().collect();
        items.sort_by_key(|showing| (showing.seq, &showing.item));
        items.into_iter().flat_map(|showing| showing.media.iter().cloned()).collect()
    }

    /// What the client has to be told, if anything.
    pub fn change(&mut self) -> Option<Change> {
        if !self.loaded && self.items.is_empty() {
            return None;
        }
        let now = (self.all(), self.older, self.newer, self.videos());
        if self.sent.as_ref() == Some(&now) {
            return None;
        }
        let before = self.sent.as_ref().map_or(&[][..], |(media, ..)| media);
        let (placed, media) = match &now.0 {
            all if before.is_empty() => (Placed::All, all.clone()),
            all if all.starts_with(before) => (Placed::Newer, all[before.len()..].to_vec()),
            all if all.ends_with(before) => (Placed::Older, all[..all.len() - before.len()].to_vec()),
            all => (Placed::All, all.clone()),
        };
        let (older, newer, videos) = (now.1, now.2, now.3);
        self.sent = Some(now);
        Some(Change { placed, media, older, newer, videos })
    }

    /// Has the client told of all of it again.
    pub fn forget_sent(&mut self) {
        self.sent = None;
    }

    /// What this device has to keep since it was last asked, if anything.
    pub fn unkept(&mut self) -> Option<Unkept> {
        if !self.loaded || self.outdated.is_empty() && self.unkept.is_empty() {
            return None;
        }
        let unkept = std::mem::take(&mut self.unkept);
        Some(Unkept {
            outdated: std::mem::take(&mut self.outdated),
            items: unkept.iter().filter_map(|item| self.items.get(item)).cloned().collect(),
            total: self.older + self.count() + self.newer,
            videos: self.videos(),
        })
    }
}

fn by_item(items: Vec<Showing>) -> HashMap<String, Showing> {
    items.into_iter().map(|showing| (showing.item.clone(), showing)).collect()
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::SEND_TO_USER_TOOL;

    use super::*;
    use serde_json::json;

    /// A server with one image in each of its messages, `m0` the oldest.
    #[derive(Default)]
    struct Server {
        items: Vec<Item>,
        added: u64,
        rev: u64,
    }

    impl Server {
        fn with(count: usize) -> Self {
            let mut server = Self::default();
            (0..count).for_each(|_| drop(server.add()));
            server
        }

        fn add(&mut self) -> Item {
            let item = item(self.added, self.rev + 1, &[&format!("{}.png", self.added)]);
            self.added += 1;
            self.rev += 1;
            self.items.push(item.clone());
            item
        }

        fn answer(&self, ask: &Ask) -> Answer {
            let all: Vec<Shown> = self.items.iter().flat_map(|item| gallery::of_item(item, "/")).collect();
            let found = match &ask.at {
                MediaAt::Index { .. } => all.len().checked_sub(1),
                MediaAt::Shown { item, media } => {
                    all.iter().position(|shown| shown.item == *item && shown.media == *media)
                }
            };
            let window = found.map_or(0..0, |at| {
                at.saturating_sub(ask.before as usize)..(at + 1).saturating_add(ask.after as usize).min(all.len())
            });
            let within: HashSet<&str> = all[window.clone()].iter().map(|shown| shown.item.as_str()).collect();
            let items = self.items.iter().filter(|item| within.contains(item.id.as_str()));
            Answer {
                total: all.len(),
                videos: 0,
                rev: self.rev,
                first: window.start,
                found: found.is_some(),
                items: items.map(|item| Showing::of(item, "/")).collect(),
            }
        }

        /// Answers all the list asks for. Gives how many pages that took.
        fn serve(&self, list: &mut MediaList) -> usize {
            let mut pages = 0;
            while let Some(ask) = list.next_ask() {
                pages += 1;
                assert!(pages < 10, "it keeps asking");
                list.take(self.answer(&ask));
            }
            pages
        }

        /// What a device kept of `seqs` while the thread had `total`.
        fn kept(&self, seqs: std::ops::Range<usize>, total: usize) -> Kept {
            let items = self.items[seqs.clone()].iter().map(|item| Showing::of(item, "/")).collect();
            Kept { items, older: seqs.start, newer: total - seqs.end, videos: 0 }
        }
    }

    fn item(seq: u64, rev: u64, media: &[&str]) -> Item {
        let text: String = media.iter().map(|name| format!("![{name}](/out/{name})\n\n")).collect();
        let media: Vec<_> = media
            .iter()
            .map(|name| json!({ "id": name, "src": format!("/out/{name}"), "video": false, "size": 1 }))
            .collect();
        serde_json::from_value(json!({
            "id": format!("m{seq}"), "seq": seq, "rev": rev, "created_at": 0.0,
            "type": "assistant", "text": text, "media": media,
        }))
        .unwrap()
    }

    fn names(media: &[Shown]) -> Vec<&str> {
        media.iter().map(|shown| shown.media.trim_end_matches(".png")).collect()
    }

    fn opened(server: &Server, count: usize) -> MediaList {
        let mut list = MediaList::newest(1, count);
        assert_eq!(server.serve(&mut list), 1);
        list
    }

    #[test]
    fn opens_with_the_newest_and_how_many_there_are_beyond() {
        let mut list = opened(&Server::with(10_000), 3);

        let change = list.change().unwrap();

        assert_eq!((change.placed, change.older, change.newer), (Placed::All, 9_997, 0));
        assert_eq!(names(&change.media), ["9997", "9998", "9999"]);
        assert!(list.change().is_none(), "the client has been told");
    }

    #[test]
    fn goes_on_from_the_oldest_loaded_and_sends_only_the_new_page() {
        let server = Server::with(10);
        let mut list = opened(&server, 3);
        list.change();

        list.want_newest(7);
        let ask = list.next_ask().unwrap();
        assert_eq!(ask, Ask { at: MediaAt::Shown { item: "m7".into(), media: "7.png".into() }, before: 4, after: 0 });
        list.want_newest(7);
        list.take(server.answer(&ask));
        assert_eq!(list.next_ask(), None, "asking twice loads one page");

        let change = list.change().unwrap();
        assert_eq!((change.placed, change.older), (Placed::Older, 3));
        assert_eq!(names(&change.media), ["3", "4", "5", "6"]);

        list.want_newest(11);
        server.serve(&mut list);
        assert_eq!(names(&list.change().unwrap().media), ["0", "1", "2"]);
        list.want_newest(20);
        assert_eq!(list.next_ask(), None, "there are no more");
    }

    #[test]
    fn a_new_one_is_added_without_asking_the_server() {
        let mut server = Server::with(10);
        let mut list = opened(&server, 3);
        list.change();

        assert!(list.take_items(&[server.add()], "/", true));

        assert_eq!(list.next_ask(), None);
        let change = list.change().unwrap();
        assert_eq!((change.placed, change.older), (Placed::Newer, 7));
        assert_eq!(names(&change.media), ["10"]);
    }

    #[test]
    fn a_message_that_changes_brings_its_own_and_nothing_when_it_shows_the_same() {
        let server = Server::with(5);
        let mut list = opened(&server, 5);
        list.change();

        list.take_items(&[item(4, 6, &["4.png"])], "/", true);
        assert!(list.change().is_none());
        list.take_items(&[item(4, 7, &["4.png", "more.png"])], "/", true);
        assert_eq!(names(&list.change().unwrap().media), ["more"]);
        list.take_items(&[item(2, 8, &[])], "/", true);
        let change = list.change().unwrap();
        assert_eq!((change.placed, names(&change.media)), (Placed::All, vec!["0", "1", "3", "4", "more"]));
        assert_eq!(list.next_ask(), None);
        assert!(!list.take_items(&[item(6, 9, &[])], "/", true));
    }

    #[test]
    fn what_came_during_a_page_is_neither_lost_nor_counted_twice() {
        let mut server = Server::with(10);
        let mut list = MediaList::newest(1, 3);
        let ask = list.next_ask().unwrap();
        let counted = server.add();
        let answer = server.answer(&ask);
        list.take_items(&[counted, server.add()], "/", true);
        list.take(answer);
        assert_eq!(names(&list.change().unwrap().media), ["8", "9", "10", "11"]);

        list.want_newest(6);
        let ask = list.next_ask().unwrap();
        let unseen = server.add();
        list.take(server.answer(&ask));
        list.take_items(&[unseen], "/", true);
        server.serve(&mut list);
        let change = list.change().unwrap();
        assert_eq!((change.older, change.newer), (6, 0));
        assert_eq!(names(&list.all()), ["6", "7", "8", "9", "10", "11", "12"]);
    }

    #[test]
    fn a_page_that_failed_is_asked_for_again() {
        let server = Server::with(100);
        let mut list = MediaList::newest(1, 3);
        let first = list.next_ask();
        list.failed();
        assert_eq!(list.next_ask(), first);
        list.failed();
        server.serve(&mut list);

        list.want_newest(5);
        let older = list.next_ask();
        list.failed();
        assert_eq!(list.next_ask(), older);
        assert!(older.is_some());
    }

    #[test]
    fn what_was_kept_shows_at_once_and_is_then_checked() {
        let mut server = Server::with(20);
        let kept = server.kept(15..20, 20);
        server.items.remove(17);
        server.add();
        let mut list = MediaList::newest(1, 5).restore(kept);

        let change = list.change().unwrap();
        assert_eq!((names(&change.media), change.older), (vec!["15", "16", "17", "18", "19"], 15));

        assert_eq!(server.serve(&mut list), 1);
        let change = list.change().unwrap();
        assert_eq!((names(&change.media), change.older), (vec!["15", "16", "18", "19", "20"], 15));
    }

    #[test]
    fn what_was_kept_and_is_still_so_sends_nothing_more() {
        let server = Server::with(20);
        let mut list = MediaList::newest(1, 5).restore(server.kept(15..20, 20));
        list.change();

        server.serve(&mut list);

        assert!(list.change().is_none());
    }

    #[test]
    fn older_ones_kept_show_at_once_and_are_then_checked() {
        let mut server = Server::with(20);
        let mut list = opened(&server, 5);
        list.change();
        let kept = server.kept(10..15, 20).items;
        server.items.remove(12);

        list.want_newest(10);
        assert_eq!(list.lacks_older(), Some((5, 15)));
        list.take_kept(kept);
        let change = list.change().unwrap();
        assert_eq!((change.placed, names(&change.media)), (Placed::Older, vec!["10", "11", "12", "13", "14"]));
        assert_eq!(list.lacks_older(), None);

        server.serve(&mut list);
        let change = list.change().unwrap();
        assert_eq!((change.older, change.media.len()), (9, 10));
        assert!(!names(&change.media).contains(&"12"));
    }

    #[test]
    fn what_was_kept_goes_when_too_much_came_since_to_go_on_from_it() {
        let mut server = Server::with(20);
        let kept = server.kept(15..20, 20);
        (0..30).for_each(|_| drop(server.add()));
        let mut list = MediaList::newest(1, 5).restore(kept);

        server.serve(&mut list);

        let change = list.change().unwrap();
        assert_eq!((change.older, names(&change.media)), (45, vec!["45", "46", "47", "48", "49"]));
        assert!(list.unkept().unwrap().outdated.contains(&(0..=u64::MAX)));
    }

    #[test]
    fn a_thread_sent_anew_is_checked_without_losing_how_far_it_was_loaded() {
        let mut server = Server::with(10);
        let mut list = opened(&server, 5);
        list.change();
        server.items.remove(7);
        server.add();
        server.rev = 1;

        list.start_over();
        assert_eq!(server.serve(&mut list), 1);

        let change = list.change().unwrap();
        assert_eq!((change.placed, change.older), (Placed::All, 5));
        assert_eq!(names(&change.media), ["5", "6", "8", "9", "10"]);
    }

    #[test]
    fn starts_from_the_newest_again_once_the_one_it_goes_on_from_is_gone() {
        let mut server = Server::with(10);
        let mut list = opened(&server, 3);
        server.items.remove(7);

        list.want_newest(5);
        server.serve(&mut list);

        assert_eq!(names(&list.all()), ["4", "5", "6", "8", "9"]);
    }

    #[test]
    fn the_viewer_loads_around_the_one_it_shows_and_goes_on_as_it_nears_an_end() {
        let server = Server::with(1_000);
        let mut list = MediaList::around(1, "m500".into(), "500.png".into());
        assert_eq!(server.serve(&mut list), 1);
        let change = list.change().unwrap();
        assert_eq!((change.older, change.media.len(), change.newer), (470, 61, 469));

        assert!(list.want_around("m515", "515.png"));
        assert_eq!(list.next_ask(), None);
        assert!(list.want_around("m521", "521.png"));
        assert_eq!(server.serve(&mut list), 1);
        let change = list.change().unwrap();
        assert_eq!((change.placed, change.media.len(), change.newer), (Placed::Newer, 30, 439));
        assert!(!list.want_around("m10", "10.png"));
    }

    #[test]
    fn the_viewer_has_the_only_one_and_asks_for_no_more() {
        let server = Server::with(1);
        let mut list = MediaList::around(1, "m0".into(), "0.png".into());
        assert_eq!(server.serve(&mut list), 1);
        assert_eq!(list.change().unwrap().media.len(), 1);
    }

    #[test]
    fn one_the_viewer_opened_at_that_the_server_lacks_ends_with_the_newest() {
        let server = Server::with(3);
        let mut list = MediaList::around(1, "gone".into(), "gone.png".into());
        server.serve(&mut list);
        assert_eq!(names(&list.change().unwrap().media), ["0", "1", "2"]);
    }

    #[test]
    fn what_the_agent_sent_is_taken_only_when_the_server_counts_it() {
        let server = Server::with(3);
        let input = json!({ "message": "![one](/one.png)" }).to_string();
        let sent: Item = serde_json::from_value(json!({
            "id": "sent", "seq": 3, "rev": 4, "created_at": 0.0, "type": "tool",
            "media": [{ "id": "one.png", "src": "/one.png", "video": false, "size": 1 }],
            "call": { "id": "sent", "name": SEND_TO_USER_TOOL, "input": input, "output": null, "status": "succeeded" },
        }))
        .unwrap();
        let mut list = opened(&server, 10);
        list.change();

        assert!(!list.take_items(std::slice::from_ref(&sent), "/", false));
        assert_eq!(list.change(), None);
        assert!(list.take_items(&[sent], "/", true));
        assert_eq!(names(&list.change().unwrap().media), ["one"]);
    }

    #[test]
    fn one_that_arrives_beyond_what_the_viewer_loaded_changes_only_the_counts() {
        let mut server = Server::with(1_000);
        let mut list = MediaList::around(1, "m500".into(), "500.png".into());
        server.serve(&mut list);
        list.change();

        let new = server.add();
        list.take_items(std::slice::from_ref(&new), "/", true);
        list.take_items(&[new], "/", true);
        assert_eq!(server.serve(&mut list), 1);

        let change = list.change().unwrap();
        assert_eq!((change.media.len(), change.older, change.newer), (0, 470, 470));
    }

    #[test]
    fn says_what_to_keep_once() {
        let mut server = Server::with(10);
        let mut list = opened(&server, 3);
        let unkept = list.unkept().unwrap();
        assert_eq!((unkept.items.len(), unkept.total), (3, 10));
        assert!(list.unkept().is_none());

        list.take_items(&[server.add()], "/", true);
        let unkept = list.unkept().unwrap();
        assert_eq!((unkept.items.len(), unkept.total), (1, 11));
        assert!(unkept.outdated.is_empty());
    }
}
