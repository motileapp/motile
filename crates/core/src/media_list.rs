use std::collections::BTreeMap;

use motile_protocol::wire::{Item, MediaAt};

use crate::gallery::{self, Shown};

/// How many places on either side of the one shown are fetched.
pub const AROUND: u32 = 20;
/// How near to one not fetched yet the one shown comes before those around it are fetched.
const NEAR: usize = 10;

/// What the server says of a thread's images and videos: how many there are, at revision `rev`,
/// and the items that show those around the one asked for, the first item's first at `first`.
pub struct Answer {
    pub total: usize,
    pub videos: usize,
    pub rev: u64,
    pub first: usize,
    pub items: Vec<Item>,
    pub found: Option<usize>,
}

/// A thread's images and videos as the viewer and the Media tab step through them: how many the
/// thread has, and those fetched around where the client is, by their place, the oldest first.
#[derive(Default)]
pub struct MediaList {
    pub total: usize,
    pub videos: usize,
    /// The thread's revision when they were counted, none before.
    pub rev: Option<u64>,
    pub known: BTreeMap<usize, Shown>,
    /// The place the client shows, which is kept fetched around.
    pub at: Option<usize>,
    pub fetching: bool,
    /// Where to fetch once the fetch under way ends.
    pub next: Option<MediaAt>,
    /// The commands that wait for the place of an image or a video.
    pub waiting: Vec<(u64, MediaAt)>,
}

impl MediaList {
    /// The place of the one at `at`, once it is known.
    pub fn place(&self, at: &MediaAt) -> Option<usize> {
        self.rev?;
        match at {
            MediaAt::Index { index } => self.total.checked_sub(1).map(|last| (*index as usize).min(last)),
            MediaAt::Shown { item, media } => self
                .known
                .iter()
                .find(|(_, shown)| shown.item == *item && shown.media == *media)
                .map(|(place, _)| *place),
        }
    }

    /// Whether those near the place still have to be fetched.
    pub fn wants_around(&self, place: usize) -> bool {
        let Some(_) = self.rev else { return true };
        let end = (place + NEAR + 1).min(self.total);
        (place.saturating_sub(NEAR)..end).any(|near| !self.known.contains_key(&near))
    }

    /// Keeps what the server answered. Gives whether what was known before is gone, and the
    /// images and videos from the place they start at.
    pub fn take(&mut self, answer: Answer, cwd: &str) -> (bool, usize, Vec<Shown>) {
        let shown: Vec<Shown> = answer.items.iter().flat_map(|item| gallery::of_item(item, cwd)).collect();
        self.counted(answer.total, answer.videos, answer.rev, answer.first, shown)
    }

    /// Keeps every one of them, the oldest first, as a server that can't count them has them.
    pub fn take_all(&mut self, shown: Vec<Shown>, rev: u64) -> (bool, usize, Vec<Shown>) {
        let videos = shown.iter().filter(|shown| shown.video).count();
        self.counted(shown.len(), videos, rev, 0, shown)
    }

    fn counted(
        &mut self,
        total: usize,
        videos: usize,
        rev: u64,
        first: usize,
        shown: Vec<Shown>,
    ) -> (bool, usize, Vec<Shown>) {
        let reset = self.rev != Some(rev) || self.total != total;
        if reset {
            self.known.clear();
        }
        (self.total, self.videos, self.rev) = (total, videos, Some(rev));
        let shown: Vec<Shown> = shown.into_iter().take(total.saturating_sub(first)).collect();
        for (offset, one) in shown.iter().enumerate() {
            self.known.insert(first + offset, one.clone());
        }
        (reset, first, shown)
    }

    /// Those known, as runs of consecutive places: each run's first place and its images and
    /// videos, the oldest first.
    pub fn known_runs(&self) -> Vec<(usize, Vec<Shown>)> {
        let mut runs: Vec<(usize, Vec<Shown>)> = Vec::new();
        for (&place, shown) in &self.known {
            match runs.last_mut() {
                Some((start, run)) if *start + run.len() == place => run.push(shown.clone()),
                _ => runs.push((place, vec![shown.clone()])),
            }
        }
        runs
    }

    /// Whether the item changed them: it changed after they were counted, and shows some or
    /// showed some.
    pub fn outdated_by(&self, item: &Item) -> bool {
        let Some(rev) = self.rev else { return false };
        item.rev > rev && (gallery::has_media(item) || self.known.values().any(|shown| shown.item == item.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, rev: u64, media: &[&str]) -> Item {
        let text: String = media.iter().map(|name| format!("![{name}](/out/{name})\n\n")).collect();
        let media: Vec<_> = media
            .iter()
            .map(
                |name| json!({ "id": name, "src": format!("/out/{name}"), "video": name.ends_with(".mp4"), "size": 1 }),
            )
            .collect();
        serde_json::from_value(json!({
            "id": id, "seq": rev, "rev": rev, "created_at": 0.0, "type": "assistant", "text": text, "media": media,
        }))
        .unwrap()
    }

    fn answer(rev: u64, total: usize, first: usize, items: Vec<Item>) -> Answer {
        Answer { total, videos: 0, rev, first, items, found: None }
    }

    #[test]
    fn keeps_what_comes_at_its_places_and_knows_the_rest_is_missing() {
        let mut list = MediaList::default();
        assert!(list.wants_around(0));

        let (reset, start, shown) =
            list.take(answer(7, 100, 40, vec![item("a", 3, &["a.png", "b.mp4"]), item("b", 4, &["c.png"])]), "/");

        assert!(reset);
        assert_eq!(start, 40);
        assert_eq!(shown.len(), 3);
        assert_eq!(list.place(&MediaAt::Shown { item: "a".into(), media: "b.mp4".into() }), Some(41));
        assert_eq!(list.place(&MediaAt::Index { index: 500 }), Some(99));
        assert!(list.wants_around(41), "the places around 41 aren't all fetched");
    }

    #[test]
    fn a_later_answer_adds_to_what_is_known_until_the_thread_changes() {
        let mut list = MediaList::default();
        list.take(answer(7, 3, 0, vec![item("a", 3, &["a.png", "b.png"])]), "/");
        let (reset, _, _) = list.take(answer(7, 3, 2, vec![item("b", 4, &["c.png"])]), "/");
        assert!(!reset);
        assert_eq!(list.known.len(), 3);
        assert!(!list.wants_around(1));

        let (reset, _, _) = list.take(answer(9, 4, 3, vec![item("c", 9, &["d.png"])]), "/");
        assert!(reset);
        assert_eq!(list.known.keys().copied().collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn gives_what_it_knows_in_runs_of_consecutive_places() {
        let mut list = MediaList::default();
        assert!(list.known_runs().is_empty());
        list.take(answer(7, 10, 2, vec![item("a", 3, &["a.png", "b.png"])]), "/");
        list.take(answer(7, 10, 6, vec![item("b", 4, &["c.png"]), item("c", 5, &["d.png"])]), "/");
        list.take(answer(7, 10, 4, vec![item("d", 4, &["e.png"])]), "/");

        let runs: Vec<(usize, Vec<String>)> = list
            .known_runs()
            .into_iter()
            .map(|(start, run)| (start, run.into_iter().map(|shown| shown.media).collect()))
            .collect();

        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(runs, [(2, names(&["a.png", "b.png", "e.png"])), (6, names(&["c.png", "d.png"]))]);
    }

    #[test]
    fn only_a_change_after_the_count_outdates_it() {
        let mut list = MediaList::default();
        list.take(answer(7, 2, 0, vec![item("a", 3, &["a.png", "b.png"])]), "/");

        assert!(!list.outdated_by(&item("old", 5, &["x.png"])), "an item from before the count, arriving late");
        assert!(list.outdated_by(&item("new", 8, &["y.png"])));
        assert!(list.outdated_by(&item("a", 8, &[])), "an item that showed some and shows none now");
        assert!(!list.outdated_by(&item("text", 8, &[])));
    }
}
