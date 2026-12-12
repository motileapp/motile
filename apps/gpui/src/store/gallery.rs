//! The images and videos of the open thread, which its Media tab shows, and what can be done with
//! one from there or the viewer. `Gallery.swift`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::gallery::Shown;
use serde_json::Value;

use super::{ComposerScope, Store};
use crate::media::MediaFiles;
use crate::models::{MediaSource, ShownIn, ViewedMedia};

/// The images and videos of one thread, the newest first.
pub struct Gallery {
    pub thread_id: String,
    pub media: Rc<Vec<Shown>>,
}

/// The row Show in Chat is looking for.
#[derive(Clone, PartialEq)]
pub struct Finding {
    pub thread_id: String,
    pub row_id: String,
    pub shown_at: Option<Instant>,
}

/// How long the viewer waits for the thread's images and videos before it opens without them.
const THREAD_MEDIA_WAIT: Duration = Duration::from_millis(300);

impl Finding {
    const SHOW_AFTER: Duration = Duration::from_millis(150);
    /// So that it doesn't flash when the row comes just after it shows.
    const SHOWN_AT_LEAST: Duration = Duration::from_millis(150);
    const GIVE_UP_AFTER: Duration = Duration::from_secs(15);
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

/// The thread's images and videos with `opened` in its own place among them, and that place.
/// Nothing when it isn't one of them, as an image a tool call showed isn't.
fn among_thread(answer: &Value, opened: &ViewedMedia) -> Option<(Vec<ViewedMedia>, usize)> {
    let shown: Vec<Shown> = serde_json::from_value(answer["media"].clone()).ok()?;
    let mut thread: Vec<ViewedMedia> = shown.iter().map(viewed).collect();
    let found = thread.iter().position(|item| item.shown_in == opened.shown_in && item.source == opened.source)?;
    thread[found] = opened.clone();
    Some((thread, found))
}

/// "20 images · 1 video", leaving out what there is none of.
pub fn summary(media: &[Shown]) -> String {
    let videos = media.iter().filter(|shown| shown.video).count();
    [(media.len() - videos, "image"), (videos, "video")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, word)| format!("{count} {word}{}", if count == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" · ")
}

impl Store {
    /// Opens an image or a video the thread shows among all of its images and videos, as its
    /// Media tab has them, or among `media` when it isn't one of them or the core is slow to say.
    pub fn view_in_thread(&mut self, media: Vec<ViewedMedia>, index: usize, thread_id: &str, cx: &mut Context<Self>) {
        let Some(opened) = media.get(index).filter(|opened| opened.shown_in.is_some()).cloned() else {
            return self.view(media, index);
        };
        let opening = uuid::Uuid::new_v4();
        self.viewer_opening = Some(opening);
        let fallback = media.clone();
        let command = Command::ThreadMedia { thread_id: thread_id.to_string() };
        self.ask_read(
            command,
            move |answer| among_thread(&answer, &opened),
            move |store, found, cx| {
                let (items, at) = found.ok().flatten().unwrap_or((fallback, index));
                store.open_viewer(opening, items, at);
                cx.notify();
            },
        );
        self.after(THREAD_MEDIA_WAIT, cx, move |store| store.open_viewer(opening, media, index));
    }

    fn open_viewer(&mut self, opening: uuid::Uuid, media: Vec<ViewedMedia>, index: usize) {
        if self.viewer_opening != Some(opening) {
            return;
        }
        self.view(media, index);
    }

    pub(super) fn apply_gallery(&mut self, thread_id: String, media: Vec<Shown>, cx: &App) {
        if self.transcript.read(cx).thread_id.as_deref() != Some(&thread_id) {
            return;
        }
        self.gallery = Some(Gallery { thread_id, media: Rc::new(media) });
    }

    /// Has the core send the thread's images and videos, and again whenever one is added.
    pub fn watch_gallery(&mut self, thread_id: &str, watch: bool) {
        if !watch && self.gallery.as_ref().is_some_and(|gallery| gallery.thread_id == thread_id) {
            self.gallery = None;
        }
        self.send(Command::WatchGallery { thread_id: thread_id.to_string(), watch });
    }

    /// Scrolls the open thread to where it shows the image or the video, out from behind the
    /// viewer and the panel.
    pub fn show_in_chat(&mut self, shown_in: &ShownIn, cx: &mut Context<Self>) {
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
        self.send(Command::RevealRow { thread_id, item_id: shown_in.item.clone(), row_id: shown_in.row.clone() });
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
    use serde_json::json;

    use super::{Shown, among_thread, attachable_copy, summary};
    use crate::models::{MediaSource, ShownIn, ViewedMedia};

    fn shown(media: &str, video: bool) -> Shown {
        Shown {
            media: media.into(),
            row: "r/1".into(),
            item: "r".into(),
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
        assert_eq!(
            summary(&[shown("a.png", false), shown("b.png", false), shown("c.mp4", true)]),
            "2 images · 1 video"
        );
        assert_eq!(summary(&[shown("a.png", false)]), "1 image");
        assert_eq!(summary(&[shown("c.mp4", true), shown("d.mp4", true)]), "2 videos");
    }

    fn opened(media: &str, row: &str) -> ViewedMedia {
        ViewedMedia {
            name: "drawn.svg".into(),
            video: false,
            source: MediaSource::Media(media.into()),
            attachment: None,
            opens_at: Some((24., 24.)),
            pixels: None,
            shown_in: Some(ShownIn { item: "i2".into(), row: row.into() }),
        }
    }

    #[test]
    fn an_image_opens_in_its_place_among_the_threads_keeping_what_it_opened_with() {
        let answer = json!({ "media": [
            { "media": "a.png", "row": "i1/0", "item": "i1", "name": "a.png", "width": 4, "height": 3, "size": 1, "at": 1. },
            { "media": "b.svg", "row": "i2/0", "item": "i2", "name": "b.svg", "size": 1, "at": 2. },
            { "media": "c.mp4", "row": "i3/0", "item": "i3", "name": "c.mp4", "video": true, "poster": "p.png", "size": 1, "at": 3. },
        ]});

        let (items, at) = among_thread(&answer, &opened("b.svg", "i2/0")).unwrap();

        assert_eq!(at, 1);
        assert_eq!(items[1], opened("b.svg", "i2/0"));
        assert_eq!(items[0].source, MediaSource::Media("a.png".into()));
        assert_eq!(items[0].pixels, Some((4, 3)));
        assert!(items[2].video);
        assert_eq!(items[2].shown_in, Some(ShownIn { item: "i3".into(), row: "i3/0".into() }));
    }

    #[test]
    fn an_image_the_thread_does_not_list_opens_alone() {
        let answer = json!({ "media": [
            { "media": "b.svg", "row": "i2/0", "item": "i2", "name": "b.svg", "size": 1, "at": 2. },
        ]});

        assert_eq!(among_thread(&answer, &opened("b.svg", "i2/1")), None);
        assert_eq!(among_thread(&answer, &opened("other.png", "i2/0")), None);
        assert_eq!(among_thread(&json!({}), &opened("b.svg", "i2/0")), None);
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
