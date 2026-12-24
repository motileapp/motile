//! A thread's images and videos, which its Media tab and the viewer step through, and what can be
//! done with one from there. `Gallery.swift`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::gallery::Shown;
use motile_protocol::wire::MediaAt;
use serde_json::Value;

use super::{ComposerScope, Store};
use crate::media::MediaFiles;
use crate::models::{Among, MediaSource, Order, ShownIn, ViewedMedia, Viewing};

/// What the core has sent of a thread's images and videos: how many there are, and those it
/// fetched, by their place, the oldest first.
#[derive(Default, Debug)]
pub struct ThreadMedia {
    pub total: usize,
    pub videos: usize,
    pub known: HashMap<usize, Shown>,
}

impl ThreadMedia {
    fn take(&mut self, total: usize, videos: usize, reset: bool, start: usize, media: Vec<Shown>) {
        if reset {
            self.known.clear();
        }
        (self.total, self.videos) = (total, videos);
        self.known.extend(media.into_iter().enumerate().map(|(offset, shown)| (start + offset, shown)));
        self.known.retain(|place, _| *place < total);
    }

    /// What the viewer shows at the place: the one pressed as it opened, wherever it now is, or
    /// the one the core sent. Nothing while it is on its way.
    fn viewed_at(&self, place: usize, opened: Option<&(usize, ViewedMedia)>) -> Option<ViewedMedia> {
        let known = self.known.get(&place);
        match (opened, known) {
            (Some((at, opened)), None) if *at == place => Some(opened.clone()),
            (Some((_, opened)), Some(shown)) if is(opened, shown) => Some(opened.clone()),
            (_, known) => known.map(viewed),
        }
    }
}

fn is(viewed: &ViewedMedia, shown: &Shown) -> bool {
    viewed.source == MediaSource::Media(shown.media.clone())
        && viewed.shown_in.as_ref().is_some_and(|shown_in| shown_in.item == shown.item)
}

/// The place a cell of the Media tab shows, the newest in the first.
pub fn place_of_cell(total: usize, cell: usize) -> usize {
    total - 1 - cell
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

/// "20 images · 1 video", leaving out what there is none of.
pub fn summary(total: usize, videos: usize) -> String {
    [(total.saturating_sub(videos), "image"), (videos, "video")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, word)| format!("{count} {word}{}", if count == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" · ")
}

impl Store {
    /// Opens an image or a video at once among `media`, and goes on among all of the thread's
    /// images and videos, as its Media tab has them, once the core says where it is among them.
    pub fn view_in_thread(&mut self, media: Vec<ViewedMedia>, index: usize, thread_id: &str) {
        let Some(opened) = media.get(index).filter(|opened| opened.shown_in.is_some()).cloned() else {
            return self.view(media, index);
        };
        let (MediaSource::Media(id), Some(shown_in)) = (&opened.source, &opened.shown_in) else {
            return self.view(media, index);
        };
        let at = MediaAt::Shown { item: shown_in.item.clone(), media: id.clone() };
        self.view(media, index);
        let opening = uuid::Uuid::new_v4();
        self.viewer_opening = Some(opening);
        let thread_id = thread_id.to_string();
        self.ask(Command::MediaAround { thread_id: thread_id.clone(), at }, move |store, answer, cx| {
            let Some(place) = answer.ok().and_then(|answer| store.counted(&thread_id, &answer)) else { return };
            if store.viewer_opening != Some(opening) || store.viewed().as_ref() != Some(&opened) {
                return;
            }
            let among = Among::Thread { thread_id, opened: Some((place, opened)), order: Order::OldestFirst };
            store.show_viewer(Viewing { among, index: place });
            cx.notify();
        });
    }

    /// Opens the image or video at the place among all of the thread's, in the Media tab's order.
    pub fn view_thread_media(&mut self, thread_id: &str, place: usize) {
        self.show_viewer(Viewing {
            among: Among::Thread { thread_id: thread_id.to_string(), opened: None, order: Order::NewestFirst },
            index: place,
        });
        self.want_media(thread_id, place);
    }

    /// Keeps how many images and videos the thread has, from the core's answer, and gives the
    /// place the answer is about.
    fn counted(&mut self, thread_id: &str, answer: &Value) -> Option<usize> {
        let (Some(total), Some(videos)) = (answer["total"].as_u64(), answer["videos"].as_u64()) else { return None };
        let media = self.thread_media.entry(thread_id.to_string()).or_default();
        (media.total, media.videos) = (total as usize, videos as usize);
        answer["index"].as_u64().map(|index| index as usize)
    }

    /// Has the core count the thread's images and videos, for its Media tab.
    pub fn count_media(&mut self, thread_id: &str) {
        let at = MediaAt::Index { index: u32::MAX };
        let thread = thread_id.to_string();
        self.ask(Command::MediaAround { thread_id: thread_id.to_string(), at }, move |store, answer, _| match answer {
            Ok(answer) => {
                store.counted(&thread, &answer);
            }
            Err(_) => {
                store.thread_media.entry(thread).or_default();
            }
        });
    }

    /// The viewer or the Media tab shows the place: the core fetches those around it unless it has.
    pub fn want_media(&mut self, thread_id: &str, place: usize) {
        self.send(Command::WantMedia { thread_id: thread_id.to_string(), index: place });
    }

    pub(super) fn apply_thread_media(
        &mut self,
        thread_id: String,
        total: usize,
        videos: usize,
        reset: bool,
        start: usize,
        media: Vec<Shown>,
    ) {
        self.thread_media.entry(thread_id.clone()).or_default().take(total, videos, reset, start, media);
        let Some(viewing) = self.viewing.as_mut() else { return };
        let Among::Thread { thread_id: viewed, .. } = &viewing.among else { return };
        if *viewed != thread_id || viewing.index < total {
            return;
        }
        match total.checked_sub(1) {
            Some(last) => viewing.index = last,
            None => self.close_viewer(),
        }
    }

    /// What the viewer shows, nothing while it is on its way.
    pub fn viewed(&self) -> Option<ViewedMedia> {
        let viewing = self.viewing.as_ref()?;
        match &viewing.among {
            Among::Listed(items) => items.get(viewing.index).cloned(),
            Among::Thread { thread_id, opened, .. } => {
                let media = self.thread_media.get(thread_id)?;
                media.viewed_at(viewing.index, opened.as_ref())
            }
        }
    }

    /// How many images and videos the viewer steps through.
    pub fn viewing_count(&self) -> usize {
        let Some(viewing) = self.viewing.as_ref() else { return 0 };
        match &viewing.among {
            Among::Listed(items) => items.len(),
            Among::Thread { thread_id, .. } => self.thread_media.get(thread_id).map_or(0, |media| media.total),
        }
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
    use super::{Shown, ThreadMedia, attachable_copy, place_of_cell, summary};
    use crate::models::{Among, MediaSource, Order, ShownIn, ViewedMedia, Viewing};

    fn shown(media: &str, video: bool) -> Shown {
        Shown {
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

    #[test]
    fn the_summary_counts_images_and_videos_leaving_out_what_there_is_none_of() {
        assert_eq!(summary(3, 1), "2 images · 1 video");
        assert_eq!(summary(1, 0), "1 image");
        assert_eq!(summary(2, 2), "2 videos");
    }

    #[test]
    fn the_newest_is_in_the_first_cell() {
        assert_eq!(place_of_cell(2000, 0), 1999);
        assert_eq!(place_of_cell(2000, 1999), 0);
    }

    #[test]
    fn what_the_core_sends_is_kept_at_its_places_until_a_reset_drops_it() {
        let mut media = ThreadMedia::default();
        media.take(100, 1, true, 40, vec![shown("a.png", false), shown("b.mp4", true)]);
        media.take(100, 1, false, 90, vec![shown("c.png", false)]);

        assert_eq!(media.known.len(), 3);
        assert_eq!(media.known[&41].media, "b.mp4");
        assert_eq!(media.known[&90].media, "c.png");

        media.take(50, 0, true, 0, vec![shown("d.png", false)]);

        assert_eq!((media.total, media.videos, media.known.len()), (50, 0, 1));
        assert_eq!(media.known[&0].media, "d.png");
    }

    fn opened(media: &str) -> ViewedMedia {
        ViewedMedia {
            name: "drawn.svg".into(),
            video: false,
            source: MediaSource::Media(media.into()),
            attachment: None,
            opens_at: Some((24., 24.)),
            pixels: None,
            shown_in: Some(ShownIn { item: media.into(), row: format!("{media}/0") }),
        }
    }

    #[test]
    fn the_pressed_one_keeps_what_it_opened_with_and_the_others_are_the_cores_or_on_their_way() {
        let mut media = ThreadMedia::default();
        let pressed = (5, opened("b.svg"));
        media.take(10, 1, true, 4, vec![shown("a.png", false)]);

        assert_eq!(media.viewed_at(5, Some(&pressed)), Some(opened("b.svg")));
        assert_eq!(media.viewed_at(6, Some(&pressed)), None);
        let before = media.viewed_at(4, Some(&pressed)).unwrap();
        assert_eq!((before.source, before.pixels), (MediaSource::Media("a.png".into()), Some((4, 3))));

        media.take(10, 1, false, 5, vec![shown("b.svg", false), shown("c.mp4", true)]);

        assert_eq!(media.viewed_at(5, Some(&pressed)), Some(opened("b.svg")));
        assert!(media.viewed_at(6, Some(&pressed)).unwrap().video);
    }

    fn viewing(order: Order, index: usize) -> Viewing {
        Viewing { among: Among::Thread { thread_id: "t".into(), opened: None, order }, index }
    }

    #[test]
    fn the_viewer_goes_through_the_media_tabs_in_its_order_and_the_transcripts_in_its_own() {
        let mut tab = viewing(Order::NewestFirst, 9);
        assert_eq!(tab.position(10), 0, "the newest comes first");
        tab.move_by(1, 10);
        assert_eq!((tab.index, tab.position(10)), (8, 1), "next is older");
        assert_eq!(tab.position(11), 2, "a new one comes before it");
        tab.move_by(-2, 10);
        assert_eq!((tab.index, tab.position(10)), (0, 9), "around the end");

        let mut transcript = viewing(Order::OldestFirst, 8);
        transcript.move_by(1, 10);
        assert_eq!((transcript.index, transcript.position(10)), (9, 9), "next is newer");
        transcript.move_by(1, 10);
        assert_eq!(transcript.index, 0);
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
