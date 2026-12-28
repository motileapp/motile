//! A thread's images and videos, which its Media tab and the viewer step through, and what can be
//! done with one from there. `Gallery.swift`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::gallery::Shown;
use motile_core::media_list::{Change, Listed, Placed};

use super::{ComposerScope, Store};
use crate::media::MediaFiles;
use crate::models::{MediaSource, ShownIn, ViewedMedia, Viewing};

/// How few images and videos the viewer lets be left before it has the core load more, and how many
/// more those are.
const FEW: usize = 10;
const PAGE: usize = 30;

/// A thread's images and videos as far as the core has loaded them, the oldest first, and how many
/// the thread has on either side of those.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct ThreadMedia {
    pub items: Vec<Shown>,
    pub older: usize,
    pub newer: usize,
    pub videos: usize,
}

impl ThreadMedia {
    pub fn count(&self) -> usize {
        self.older + self.items.len() + self.newer
    }

    /// The list with the change made to it. One that only goes on a list that isn't here is dropped.
    fn taking(media: Option<Self>, change: Change) -> Option<Self> {
        if media.is_none() && change.placed != Placed::All {
            return None;
        }
        let mut items = media.unwrap_or_default().items;
        match change.placed {
            Placed::All => items = change.media,
            Placed::Older => drop(items.splice(0..0, change.media)),
            Placed::Newer => items.extend(change.media),
        }
        Some(Self { items, older: change.older, newer: change.newer, videos: change.videos })
    }
}

impl Viewing {
    pub fn of(items: Vec<ViewedMedia>, index: usize, thread_id: Option<String>) -> Self {
        Self { items, older: 0, newer: 0, index, thread_id, list: None }
    }

    /// The thread's image or video among all of them.
    fn among(id: &str, media: &ThreadMedia, thread_id: &str) -> Option<Self> {
        let place = media.items.iter().position(|shown| shown.id == id)?;
        Some(Self {
            items: media.items.iter().map(viewed).collect(),
            older: media.older,
            newer: media.newer,
            index: media.older + place,
            thread_id: Some(thread_id.into()),
            list: Some(Listed::Tab),
        })
    }

    pub fn count(&self) -> usize {
        self.older + self.items.len() + self.newer
    }

    /// Whether it goes from the newest to the oldest, as the Media tab shows them.
    fn newest_first(&self) -> bool {
        self.list == Some(Listed::Tab)
    }

    pub fn item(&self) -> Option<&ViewedMedia> {
        self.items.get(self.index.checked_sub(self.older)?)
    }

    /// Goes `step` further through them, around the ends, unless that one isn't loaded.
    pub fn go(&mut self, step: isize) -> bool {
        if self.count() == 0 {
            return false;
        }
        let step = if self.newest_first() { -step } else { step };
        let to = (self.index as isize + step).rem_euclid(self.count() as isize) as usize;
        let loaded = (self.older..self.older + self.items.len()).contains(&to);
        if loaded {
            self.index = to;
        }
        loaded
    }

    /// Whether more are to be loaded before the viewer comes to the last of those that are.
    fn runs_out(&self) -> bool {
        let before = self.index.saturating_sub(self.older);
        let after = (self.older + self.items.len()).saturating_sub(self.index + 1);
        before < FEW && self.older > 0 || after < FEW && self.newer > 0
    }

    /// Takes what the core has loaded of the thread now, and stays on what is shown wherever it now
    /// is. Once that is gone, it shows what took its place. One that isn't among them stays alone.
    fn take(&mut self, media: &ThreadMedia, list: Listed) {
        let near = self.list.and(self.index.checked_sub(media.older));
        let kept = self.item().cloned().and_then(|shown| Some((place(&shown, &media.items, near)?, shown)));
        if kept.is_none() && self.list.is_none() {
            return;
        }
        self.items = media.items.iter().map(viewed).collect();
        (self.older, self.newer, self.list) = (media.older, media.newer, Some(list));
        let Some((place, shown)) = kept else {
            let last = (self.older + self.items.len()).saturating_sub(1);
            self.index = self.index.max(self.older).min(last);
            return;
        };
        self.index = self.older + place;
        self.items[place] = shown;
    }
}

/// Where the image or video is among the thread's. A message can show the same file twice, so where
/// it was comes first, then the row.
fn place(media: &ViewedMedia, all: &[Shown], near: Option<usize>) -> Option<usize> {
    let in_item = |shown: &Shown| {
        media.source == MediaSource::Media(shown.media.clone())
            && media.shown_in.as_ref().is_some_and(|shown_in| shown_in.item == shown.item)
    };
    let in_row = |shown: &Shown| in_item(shown) && media.shown_in.as_ref().is_some_and(|at| at.row == shown.row);
    near.filter(|&near| all.get(near).is_some_and(in_row))
        .or_else(|| all.iter().position(in_row))
        .or_else(|| all.iter().position(in_item))
}

/// The row Show in Chat is looking for.
#[derive(Clone, PartialEq)]
pub struct Finding {
    pub thread_id: String,
    pub row_id: String,
    pub shown_at: Option<Instant>,
}

impl Finding {
    const SHOW_AFTER: Duration = Duration::from_millis(150);
    /// So that it doesn't flash when the row comes just after it shows.
    const SHOWN_AT_LEAST: Duration = Duration::from_millis(150);
    pub const GIVE_UP_AFTER: Duration = Duration::from_secs(15);
}

/// The image a square shows: the image itself, or a video's poster.
pub fn picture(shown: &Shown) -> Option<&str> {
    if shown.video { shown.poster.as_deref() } else { Some(&shown.media) }
}

pub fn viewed(shown: &Shown) -> ViewedMedia {
    ViewedMedia {
        name: shown.name.clone(),
        video: shown.video,
        source: MediaSource::Media(shown.media.clone()),
        attachment: None,
        opens_at: None,
        pixels: shown.width.zip(shown.height),
        shown_in: Some(shown_in(shown)),
    }
}

pub fn shown_in(shown: &Shown) -> ShownIn {
    ShownIn { item: shown.item.clone(), row: shown.row.clone() }
}

/// The summary of a thread without any.
pub const NO_MEDIA: &str = "0 images · 0 videos";

/// "20 images · 1 video", leaving out what there is none of.
pub fn summary(media: &ThreadMedia) -> String {
    if media.count() == 0 {
        return NO_MEDIA.to_string();
    }
    [(media.count() - media.videos.min(media.count()), "image"), (media.videos, "video")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, word)| format!("{count} {word}{}", if count == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" · ")
}

impl Store {
    /// Opens an image or a video at once among `media`, and goes on among all of the thread's
    /// images and videos once the core has loaded those around it.
    pub fn view_in_thread(&mut self, media: Vec<ViewedMedia>, index: usize, thread_id: &str) {
        if index >= media.len() {
            return;
        }
        self.show_viewer(Viewing::of(media, index, Some(thread_id.to_string())));
        self.viewer_media = None;
        self.load_around_viewed(true);
    }

    /// Opens the thread's image or video among all of them, in the Media tab's order.
    pub fn view_thread_media(&mut self, thread_id: &str, id: &str) {
        let viewing = self.thread_media.get(thread_id).and_then(|media| Viewing::among(id, media, thread_id));
        let Some(viewing) = viewing else { return };
        self.show_viewer(viewing);
        self.load_around_viewed(false);
    }

    /// Has the core load at least the newest `count` of the thread's images and videos.
    pub fn list_media(&mut self, thread_id: &str, count: usize) {
        let again = !self.thread_media.contains_key(thread_id);
        self.send(Command::ListMedia { thread_id: thread_id.to_string(), count, again });
    }

    /// Has the core load more before the viewer comes to the last of those loaded.
    pub(super) fn load_around_viewed(&mut self, again: bool) {
        let Some(viewing) = self.viewing.as_ref().filter(|viewing| again || viewing.runs_out()) else { return };
        let (Some(thread_id), Some(item)) = (viewing.thread_id.clone(), viewing.item()) else { return };
        if viewing.list == Some(Listed::Tab) {
            let count = viewing.items.len() + PAGE;
            return self.list_media(&thread_id, count);
        }
        let (Some(shown_in), MediaSource::Media(media)) = (&item.shown_in, &item.source) else { return };
        let (item, media) = (shown_in.item.clone(), media.clone());
        self.send(Command::ViewMedia { thread_id, item, media, again });
    }

    pub(super) fn apply_thread_media(&mut self, thread_id: String, list: Listed, change: Change) {
        let media = match list {
            Listed::Tab => {
                let media = ThreadMedia::taking(self.thread_media.remove(&thread_id), change);
                media.map(|media| &*self.thread_media.entry(thread_id.clone()).insert_entry(media).into_mut())
            }
            Listed::Viewer => {
                self.viewer_media = ThreadMedia::taking(self.viewer_media.take(), change);
                self.viewer_media.as_ref()
            }
        };
        let (Some(media), Some(viewing)) = (media, self.viewing.as_mut()) else { return };
        if viewing.thread_id.as_ref() != Some(&thread_id) || viewing.list.unwrap_or(Listed::Viewer) != list {
            return;
        }
        if media.count() == 0 && viewing.list.is_some() {
            return self.close_viewer();
        }
        viewing.take(media, list);
        self.load_around_viewed(false);
    }

    pub fn viewed(&self) -> Option<ViewedMedia> {
        self.viewing.as_ref()?.item().cloned()
    }

    /// How many images and videos the viewer steps through.
    pub fn viewing_count(&self) -> usize {
        self.viewing.as_ref().map_or(0, Viewing::count)
    }

    /// Scrolls the open thread to where it shows the image or the video `media`, out from behind
    /// the viewer and the panel, and lights it there.
    pub fn show_in_chat(&mut self, shown_in: &ShownIn, media: Option<String>, cx: &mut Context<Self>) {
        let Some(thread_id) = self.transcript.read(cx).thread_id.clone() else { return };
        self.uncover_thread();
        let looking = Finding { thread_id: thread_id.clone(), row_id: shown_in.row.clone(), shown_at: None };
        self.finding = Some(looking.clone());
        let shown = looking.clone();
        self.after(Finding::SHOW_AFTER, cx, move |store| {
            let Some(finding) = store.finding.as_mut().filter(|finding| **finding == shown) else { return };
            finding.shown_at = Some(Instant::now());
        });
        self.after(Finding::GIVE_UP_AFTER, cx, move |store| {
            if store.finding.as_ref().is_some_and(|finding| finding.row_id == looking.row_id) {
                store.finding = None;
            }
        });
        self.send(Command::RevealRow {
            thread_id,
            item_id: shown_in.item.clone(),
            row_id: shown_in.row.clone(),
            media,
        });
    }

    /// The transcript brought the row into sight.
    pub fn revealed(&mut self, row_id: &str, cx: &mut Context<Self>) {
        let Some(looking) = self.finding.clone().filter(|finding| finding.row_id == row_id) else { return };
        let left = looking.shown_at.map_or(Duration::ZERO, |at| Finding::SHOWN_AT_LEAST.saturating_sub(at.elapsed()));
        if left.is_zero() {
            self.finding = None;
            cx.notify();
            return;
        }
        self.after(left, cx, move |store| {
            if store.finding.as_ref() == Some(&looking) {
                store.finding = None;
            }
        });
    }

    /// Whether the open thread shows that Show in Chat is still looking.
    pub fn shows_finding(&self, cx: &App) -> bool {
        let Some(finding) = self.finding.as_ref().filter(|finding| finding.shown_at.is_some()) else { return false };
        self.transcript.read(cx).thread_id.as_deref() == Some(&finding.thread_id)
    }

    fn after(&self, delay: Duration, cx: &mut Context<Self>, then: impl FnOnce(&mut Self) + 'static) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |store, cx| {
                then(store);
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes the viewer and the maximized panel away from over the thread.
    pub fn uncover_thread(&mut self) {
        if self.viewing.is_some() {
            self.close_viewer();
        }
        if self.panel_maximized() {
            self.toggle_panel_maximized();
        }
    }

    /// Puts the image or the video in the composer, under its name.
    pub fn add_to_message(&mut self, media: &str, name: &str, cx: &mut Context<Self>) {
        let (store, weak, name) = (cx.entity(), cx.entity().downgrade(), name.to_string());
        MediaFiles::fetch(&store, media, cx, move |file, cx| {
            let Ok(file) = file else { return };
            let copying = cx.background_executor().spawn(async move { attachable_copy(&file, &name) });
            cx.spawn(async move |cx| {
                let copy = copying.await;
                let _ = weak.update(cx, |store, cx| {
                    store.uncover_thread();
                    store.attach(&ComposerScope::Main, vec![copy]);
                    cx.notify();
                });
            })
            .detach();
        });
    }
}

/// A copy of the file under its name, in a folder of its own, so that two of the same name are
/// both attached.
fn attachable_copy(file: &Path, name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join("motile-attachments/gallery").join(uuid::Uuid::new_v4().to_string());
    let Some(named) = Path::new(name).file_name().or_else(|| file.file_name()) else { return file.to_path_buf() };
    let copy = folder.join(named);
    if std::fs::create_dir_all(&folder).is_err() || std::fs::copy(file, &copy).is_err() {
        return file.to_path_buf();
    }
    copy
}

#[cfg(test)]
mod tests {
    use super::{Change, Listed, Placed, Shown, ThreadMedia, Viewing, attachable_copy, summary, viewed};

    fn shown(media: &str, video: bool) -> Shown {
        Shown {
            id: format!("{media}/{media}"),
            media: media.into(),
            row: format!("{media}/0"),
            item: media.into(),
            name: media.into(),
            video,
            poster: video.then(|| "poster.png".into()),
            width: Some(4),
            height: Some(3),
            size: 10,
            at: 1.,
        }
    }

    fn change(placed: Placed, names: &[&str], older: usize, newer: usize) -> Change {
        Change { placed, media: names.iter().map(|name| shown(name, false)).collect(), older, newer, videos: 0 }
    }

    fn loaded(names: &[&str], older: usize, newer: usize) -> ThreadMedia {
        ThreadMedia::taking(None, change(Placed::All, names, older, newer)).unwrap()
    }

    #[test]
    fn the_summary_counts_images_and_videos_leaving_out_what_there_is_none_of() {
        let media = |older, videos| ThreadMedia { items: vec![shown("a", false)], older, newer: 0, videos };
        assert_eq!(summary(&media(175, 11)), "165 images · 11 videos");
        assert_eq!(summary(&media(0, 0)), "1 image");
        assert_eq!(summary(&media(1, 2)), "2 videos");
        assert_eq!(summary(&ThreadMedia { items: Vec::new(), older: 0, newer: 0, videos: 0 }), "0 images · 0 videos");
    }

    #[test]
    fn pages_go_on_the_list_at_their_side() {
        let media = ThreadMedia::taking(Some(loaded(&["c", "d"], 2, 0)), change(Placed::Older, &["a", "b"], 0, 0));
        let media = ThreadMedia::taking(media, change(Placed::Newer, &["e"], 0, 0)).unwrap();

        assert_eq!(media, loaded(&["a", "b", "c", "d", "e"], 0, 0));
        assert!(ThreadMedia::taking(None, change(Placed::Older, &["a"], 0, 0)).is_none());
    }

    #[test]
    fn one_opened_from_its_row_goes_on_among_the_threads_and_keeps_what_it_opened_with() {
        let mut pressed = viewed(&shown("b", false));
        pressed.opens_at = Some((24., 24.));
        let mut viewing = Viewing::of(vec![pressed.clone()], 0, Some("t".into()));

        viewing.take(&loaded(&["x"], 3, 0), Listed::Viewer);
        assert_eq!((viewing.list, viewing.item()), (None, Some(&pressed)));

        viewing.take(&loaded(&["a", "b", "c"], 172, 15), Listed::Viewer);
        assert_eq!((viewing.index, viewing.count()), (173, 190));
        assert_eq!(viewing.item(), Some(&pressed));
    }

    #[test]
    fn the_viewer_stays_on_what_it_shows_as_pages_load_and_others_come_and_go() {
        let mut viewing = Viewing::among("b/b", &loaded(&["b", "c"], 1, 0), "t").unwrap();
        let shows = |viewing: &Viewing| (viewing.index, viewing.item().unwrap().name.clone());
        assert_eq!(shows(&viewing), (1, "b".into()));

        viewing.take(&loaded(&["a", "b", "c", "d"], 0, 0), Listed::Tab);
        assert_eq!(shows(&viewing), (1, "b".into()));
        viewing.take(&loaded(&["b", "c"], 0, 0), Listed::Tab);
        assert_eq!(shows(&viewing), (0, "b".into()));
        viewing.take(&loaded(&["c"], 0, 0), Listed::Tab);
        assert_eq!(shows(&viewing), (0, "c".into()));
    }

    #[test]
    fn the_viewer_goes_around_the_ends_only_to_what_is_loaded() {
        let mut viewing = Viewing::among("c/c", &loaded(&["b", "c"], 1, 0), "t").unwrap();
        assert!(!viewing.go(-1));
        assert!(viewing.go(1));
        assert!(!viewing.go(1));

        viewing.take(&loaded(&["a", "b", "c"], 0, 0), Listed::Tab);
        assert!(viewing.go(2));
        assert_eq!(viewing.index, 2);
    }

    #[test]
    fn the_viewer_goes_through_the_media_tabs_in_its_order_and_the_transcripts_in_its_own() {
        let name = |viewing: &Viewing| viewing.item().unwrap().name.clone();
        let mut tab = Viewing::among("c/c", &loaded(&["a", "b", "c"], 0, 0), "t").unwrap();
        assert_eq!(tab.index, 2, "the newest is the last of them");
        assert!(tab.go(1));
        assert_eq!((name(&tab), tab.index), ("b".into(), 1), "next is older");
        tab.take(&loaded(&["a", "b", "c", "d"], 0, 0), Listed::Tab);
        assert_eq!((name(&tab), tab.index), ("b".into(), 1), "a new one leaves it where it is");

        let mut transcript = Viewing::of(vec![viewed(&shown("b", false))], 0, Some("t".into()));
        transcript.take(&loaded(&["a", "b", "c"], 0, 0), Listed::Viewer);
        assert_eq!(transcript.index, 1);
        assert!(transcript.go(1));
        assert_eq!(name(&transcript), "c", "next is newer");
    }

    #[test]
    fn a_file_is_attached_as_a_copy_under_its_name_apart_from_others_of_that_name() {
        let source = std::env::temp_dir().join(format!("motile-gallery-test-{}", uuid::Uuid::new_v4()));
        std::fs::write(&source, b"picture").unwrap();

        let (one, other) = (attachable_copy(&source, "shot.png"), attachable_copy(&source, "shot.png"));

        assert_eq!(one.file_name().unwrap(), "shot.png");
        assert_ne!(one, other);
        assert_eq!(std::fs::read(&other).unwrap(), b"picture");
        for file in [&source, &one, &other] {
            let _ = std::fs::remove_file(file);
        }
    }
}
