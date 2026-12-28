//! Files attached to what is being written, and the images and videos the threads show.

use std::path::PathBuf;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::attachment_marks::{FileMark, file_marks};
use motile_protocol::attachment_marks;

use super::{ComposerScope, MediaStorage, Store};
use crate::media::markup::MarkupResult;
use crate::models::*;

impl Store {
    /// The file of an image, a video or a file the open thread shows, or why it can't be had.
    /// The core fetches it from the thread's server if this device doesn't have it.
    pub fn media(
        &mut self,
        id: &str,
        done: impl FnOnce(&mut Store, Result<PathBuf, String>, &mut Context<Store>) + 'static,
        cx: &mut Context<Store>,
    ) {
        let server_id = self
            .selected_thread()
            .map(|thread| thread.server_id.clone())
            .or_else(|| self.composer_server(&ComposerScope::Main).map(|server| server.id.clone()));
        let Some(server_id) = server_id else {
            cx.spawn(async move |this, cx| {
                let error = "That server isn't connected. Try again when it is back.".to_string();
                let _ = this.update(cx, |store, cx| done(store, Err(error), cx));
            })
            .detach();
            return;
        };
        self.ask(Command::Media { server_id, media_id: id.to_string() }, move |store, result, cx| {
            let path = result.map_err(|error| error.to_string()).and_then(|value| {
                value["path"].as_str().map(PathBuf::from).ok_or_else(|| "Something went wrong.".to_string())
            });
            done(store, path, cx);
        });
    }

    /// Stops fetching the file; whoever waits for it is told it failed.
    pub fn cancel_media(&mut self, id: &str) {
        self.send(Command::CancelMedia { media_id: id.to_string() });
    }

    pub fn refresh_media_storage(&mut self) {
        self.ask(Command::Storage, |store, result, _| {
            let Ok(value) = result else { return };
            store.media_storage = Some(MediaStorage {
                used: value["media_bytes"].as_u64().unwrap_or(0),
                limit: value["media_limit"].as_u64().unwrap_or(0),
            });
        });
    }

    /// Removes the images and videos kept on this device. The servers still have them.
    pub fn clear_media(&mut self) {
        self.ask(Command::ClearMedia, |store, _, _| store.refresh_media_storage());
    }

    /// Adds the files to what the composer holds and starts sending them to its server, so they
    /// are there when the message is sent.
    pub fn attach(&mut self, scope: &ComposerScope, files: Vec<PathBuf>) {
        let Some(server_id) = self.composer_server(scope).map(|server| server.id.clone()) else { return };
        let key = self.composer_key(scope);
        for file in files {
            let attached = self.attachments(scope);
            if let Some(index) = attached.iter().position(|attachment| attachment.file.as_ref() == Some(&file)) {
                self.add_mark(&attached[index].id, &key);
                continue;
            }
            let attachment = Attachment::from_file(file, &server_id);
            let id = attachment.id.clone();
            self.attachments_by_key.entry(key.clone()).or_default().push(attachment);
            self.add_mark(&id, &key);
            self.upload(&id);
        }
        self.focus_composer(scope);
    }

    /// Attaches an image that was pasted, written to a file as a PNG first, off the main thread.
    pub fn attach_image(&mut self, scope: &ComposerScope, image: Image, cx: &mut Context<Self>) {
        let scope = scope.clone();
        let saving = cx.background_executor().spawn(async move {
            let png = match image.format {
                ImageFormat::Png => image.bytes,
                _ => crate::media::pictures::png(&image.bytes)?,
            };
            save_for_attaching(&png, "png")
        });
        cx.spawn(async move |this, cx| {
            let Some(file) = saving.await else { return };
            let _ = this.update(cx, |store, cx| {
                store.attach(&scope, vec![file]);
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts an image marked up in the viewer in the composer, in the place of the attachment it was
    /// or after the others, and its pins' notes in the message, in the place of those it had.
    pub fn attach_markup(&mut self, result: MarkupResult, replacing: Option<&str>) {
        let main = ComposerScope::Main;
        let Some(server_id) =
            self.composer_server(&main).filter(|server| !server.removed).map(|server| server.id.clone())
        else {
            return;
        };
        let key = self.draft_key();
        let mut attachment = Attachment::from_file(result.file, &server_id);
        attachment.markup = Some(result.saved);
        let attached = self.attachments(&main);
        let replaced = replacing.and_then(|id| attached.iter().position(|attachment| attachment.id == id));
        let earlier = replaced.and_then(|index| attached[index].markup.as_ref()?.notes.clone());
        let id = attachment.id.clone();
        match replaced {
            // It is called as the one it replaces, whose marks point at it now.
            Some(index) => {
                self.cancel_upload(&attached[index]);
                self.attachments_by_key.entry(key).or_default()[index] = attachment;
            }
            None => {
                self.attachments_by_key.entry(key.clone()).or_default().push(attachment);
                self.add_mark(&id, &key);
            }
        }
        self.upload(&id);
        let draft = motile_core::markup::place_notes(result.notes.as_deref(), earlier.as_deref(), &self.draft(&main));
        self.set_draft(&main, draft);
        self.draft_version += 1;
        self.composer_focus += 1;
    }

    /// The names of the files attached to what is written under the key, in their order, by which
    /// its marks count them.
    pub(super) fn attachment_names(&self, key: &str) -> Vec<String> {
        self.attachments_by_key.get(key).into_iter().flatten().map(|attachment| attachment.name.clone()).collect()
    }

    /// Has the file marked in what is written with it. A message with nothing written has no place
    /// to mark.
    fn add_mark(&mut self, id: &str, key: &str) {
        if attachment_marks::plain(&self.text(key), &self.attachment_names(key)).is_empty() {
            return;
        }
        self.added_marks.push(id.to_string());
    }

    /// Whether the composer has marks to put in. One that writes an answer to a question has none:
    /// they wait for its message.
    pub fn has_added_marks(&self, scope: &ComposerScope) -> bool {
        self.asking(scope).is_none() && self.attachments(scope).iter().any(|it| self.added_marks.contains(&it.id))
    }

    /// The marks the composer is to put in, once.
    pub fn take_added_marks(&mut self, scope: &ComposerScope) -> Vec<FileMark> {
        let attached = self.attachments(scope);
        let marks = file_marks(&self.attachment_names(&self.composer_key(scope)));
        let place = |id: &String| attached.iter().position(|attachment| attachment.id == *id);
        let added: Vec<String> = self.added_marks.extract_if(.., |id| place(id).is_some()).collect();
        added.iter().filter_map(|id| marks.get(place(id)?).cloned()).collect()
    }

    /// Takes the file's marks out of what is written with it, where the others count anew.
    fn unmark_attachment(&mut self, id: &str) {
        let found = self.attachments_by_key.iter().find_map(|(key, attached)| {
            Some((key.clone(), attached.iter().position(|attachment| attachment.id == id)?))
        });
        let Some((key, index)) = found else { return };
        let written = self.text(&key);
        let left = attachment_marks::without(&written, &self.attachment_names(&key), index);
        if left == written {
            return;
        }
        self.set_text(left, &key);
        self.draft_version += 1;
        if let Some(side_chat) = self.side_chat.as_mut().filter(|side_chat| side_chat.thread_id == key) {
            side_chat.version += 1;
        }
    }

    /// Attaches the servers' files to what is written, as if they were just uploaded.
    #[cfg(test)]
    pub(crate) fn attach_uploaded(&mut self, paths: &[&str], scope: &ComposerScope) {
        let key = self.composer_key(scope);
        for path in paths {
            let attachment = Attachment::from_server(path, None, "studio");
            let id = attachment.id.clone();
            self.attachments_by_key.entry(key.clone()).or_default().push(attachment);
            self.add_mark(&id, &key);
        }
    }

    fn cancel_upload(&mut self, attachment: &Attachment) {
        if matches!(attachment.state, UploadState::Uploading(_)) {
            self.send(Command::CancelUpload { key: attachment.id.clone() });
        }
    }

    /// Takes the attachment out of the composer it is in, and its marks out of the text.
    pub fn remove_attachment(&mut self, id: &str) {
        let Some(attachment) = self.find_attachment(id) else { return };
        self.cancel_upload(&attachment);
        self.unmark_attachment(id);
        for attached in self.attachments_by_key.values_mut() {
            attached.retain(|attachment| attachment.id != id);
        }
        self.attachments_by_key.retain(|_, attached| !attached.is_empty());
        self.drop_empty_follow_ups();
    }

    pub fn retry_attachment(&mut self, id: &str) {
        self.upload(id);
    }

    pub(super) fn change_attachment(&mut self, id: &str, change: impl FnOnce(&mut Attachment)) {
        for attached in self.attachments_by_key.values_mut() {
            if let Some(attachment) = attached.iter_mut().find(|attachment| attachment.id == id) {
                change(attachment);
                return;
            }
        }
    }

    fn find_attachment(&self, id: &str) -> Option<Attachment> {
        self.attachments_by_key.values().flatten().find(|attachment| attachment.id == id).cloned()
    }

    fn upload(&mut self, id: &str) {
        let Some(attachment) = self.find_attachment(id) else { return };
        let Some(file) = attachment.file.clone() else { return };
        let server_id = attachment.server_id.clone();
        self.change_attachment(id, |attachment| attachment.state = UploadState::Uploading(0.));
        let command = Command::Upload {
            server_id: server_id.clone(),
            key: id.to_string(),
            file: file.to_string_lossy().to_string(),
            poster_of: None,
        };
        let id = id.to_string();
        self.ask(command, move |store, result, cx| match result {
            Err(error) => store.change_attachment(&id, |attachment| {
                // An upload that was stopped to go to another server is on its way there.
                if attachment.server_id == server_id {
                    attachment.state = UploadState::Failed(error.into());
                }
            }),
            Ok(value) => {
                let path = value["path"].as_str().unwrap_or_default().to_string();
                let media = value["media"].as_str().map(String::from);
                let shown = media.is_some();
                store.change_attachment(&id, |attachment| {
                    attachment.path = Some(path.clone());
                    attachment.media = media;
                });
                if !(attachment.video && shown) {
                    return store.change_attachment(&id, |attachment| attachment.state = UploadState::Ready);
                }
                store.upload_poster(id, file, path, server_id, cx);
            }
        });
    }

    /// Sends the first frame of a video after it, which stands for it wherever it isn't played.
    /// A video without one is sent all the same.
    fn upload_poster(&mut self, id: String, file: PathBuf, path: String, server_id: String, cx: &mut Context<Self>) {
        let frame =
            cx.background_executor().spawn(async move { crate::media::poster::first_frame_jpeg(&file, 1280).await });
        cx.spawn(async move |this, cx| {
            let poster = frame.await;
            let _ = this.update(cx, |store, cx| {
                let Some(poster) = poster else { return store.poster_ready(&id, &path, None) };
                let command = Command::Upload {
                    server_id,
                    key: format!("{id}.poster"),
                    file: poster.to_string_lossy().to_string(),
                    poster_of: Some(path.clone()),
                };
                store.ask(command, move |store, result, _| {
                    let _ = std::fs::remove_file(&poster);
                    let media = result.ok().and_then(|value| value["media"].as_str().map(String::from));
                    store.poster_ready(&id, &path, media);
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn poster_ready(&mut self, id: &str, path: &str, poster: Option<String>) {
        self.change_attachment(id, |attachment| {
            if attachment.path.as_deref() == Some(path) {
                attachment.poster = poster;
                attachment.state = UploadState::Ready;
            }
        });
    }

    /// Sends the open draft's files again when its project is on another server than they are.
    pub(super) fn upload_to_composer_server(&mut self) {
        let main = ComposerScope::Main;
        let Some(server_id) = self.composer_server(&main).map(|server| server.id.clone()) else { return };
        self.upload_to(&self.attachments(&main), &server_id);
    }

    /// Sends the files again that are on another server than `server_id`.
    pub(super) fn upload_to(&mut self, attachments: &[Attachment], server_id: &str) {
        let moving: Vec<String> = attachments
            .iter()
            .filter(|attachment| attachment.server_id != server_id && attachment.file.is_some())
            .map(|attachment| attachment.id.clone())
            .collect();
        for id in moving {
            self.send(Command::CancelUpload { key: id.clone() });
            let server = server_id.to_string();
            self.change_attachment(&id, |attachment| {
                attachment.server_id = server;
                attachment.path = None;
                attachment.media = None;
                attachment.poster = None;
            });
            self.upload(&id);
        }
    }

    // Viewer

    pub fn view(&mut self, media: Vec<ViewedMedia>, index: usize) {
        if index >= media.len() {
            return;
        }
        self.show_viewer(Viewing::of(media, index, None));
    }

    pub(super) fn show_viewer(&mut self, viewing: Viewing) {
        self.viewing = Some(viewing);
    }

    /// Shows the image or video before or after the one that is shown, around the ends.
    pub fn view_next(&mut self, step: isize) {
        if self.viewing.as_mut().is_some_and(|viewing| viewing.go(step)) {
            self.load_around_viewed(false);
        }
    }

    pub fn close_viewer(&mut self) {
        self.viewing = None;
        self.composer_focus += 1;
    }
}

/// Writes a pasted or dropped image to a file, which is what gets attached.
fn save_for_attaching(bytes: &[u8], extension: &str) -> Option<PathBuf> {
    let folder = std::env::temp_dir().join("motile-attachments");
    std::fs::create_dir_all(&folder).ok()?;
    let stamp = chrono_like_stamp();
    let file = folder.join(format!("Image {stamp}.{extension}"));
    std::fs::write(&file, bytes).ok()?;
    Some(file)
}

/// "2026-10-04 at 14.03.27.512", as the Mac names a screenshot.
fn chrono_like_stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d at %H.%M.%S%.3f").to_string()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use gpui_kit::gpui::{Entity, TestAppContext};

    use super::super::SendingDraft;
    use super::*;
    use crate::prefs::Prefs;

    const KEY: &str = "thread";

    /// What the store has written and attached under `KEY` after `act`.
    fn after(text: &str, files: &[&str], act: impl FnOnce(&mut Store, &mut Context<Store>)) -> (String, Vec<String>) {
        let folder = std::env::temp_dir().join(format!("motile-attachments-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut cx = TestAppContext::single();
        let store: Entity<Store> = cx.new(|cx| Store::with_prefs(Prefs::load(folder.join("prefs")), true, None, cx));
        let kept = store.update(&mut cx, |store, cx| {
            store.set_text(text.to_string(), KEY);
            let attached = files.iter().map(|file| Attachment::from_server(file, None, "studio")).collect();
            store.attachments_by_key.insert(KEY.to_string(), attached);
            act(store, cx);
            (store.text(KEY), store.attachment_names(KEY))
        });
        let _ = std::fs::remove_dir_all(&folder);
        kept
    }

    #[test]
    fn a_removed_file_leaves_the_text_with_the_others_marked_as_they_count_now() {
        let written = "Make [Image #1] like [Image #2]";
        let (text, files) = after(written, &["/up/a.png", "/up/b.png"], |store, _| {
            let id = store.attachments_by_key[KEY][0].id.clone();
            store.remove_attachment(&id);
        });
        assert_eq!((text.as_str(), files.as_slice()), ("Make like [Image #1]", &["b.png".to_string()][..]));
    }

    #[test]
    fn an_attached_file_is_marked_once_as_it_counts_when_the_composer_takes_its_mark() {
        after("", &[], |store, _| {
            let scope = ComposerScope::Main;
            store.set_draft(&scope, "Make it like".into());
            store.attach_uploaded(&["/up/a.png", "/up/b.png", "/up/notes.txt"], &scope);
            let first = store.attachments(&scope)[0].id.clone();
            store.remove_attachment(&first);
            let marks = store.take_added_marks(&scope).into_iter().map(|mark| (mark.written, mark.label));
            let expected = [("[Image #1]", "b.png"), ("[File #1]", "notes.txt")];
            assert_eq!(marks.collect::<Vec<_>>(), expected.map(|(written, label)| (written.into(), label.into())));
            assert!(!store.has_added_marks(&scope));
        });
    }

    #[test]
    fn a_file_is_marked_only_in_a_message_with_something_written() {
        after("", &[], |store, _| {
            let scope = ComposerScope::Main;
            for (written, marks) in [("", false), (" \n", false), ("[Image #1] ", false), ("Make it like", true)] {
                for file in ["/up/a.png", "/up/demo.mov", "/up/notes.pdf"] {
                    let key = store.composer_key(&scope);
                    store.attachments_by_key.remove(&key);
                    store.set_draft(&scope, written.into());
                    store.attach_uploaded(&["/up/first.png", file], &scope);
                    assert_eq!(store.has_added_marks(&scope), marks, "{file} in {written:?}");
                }
            }
        });
    }

    #[test]
    fn a_message_put_back_before_what_was_written_since_keeps_each_mark_on_its_file() {
        let sent = SendingDraft {
            text: "Fix [Image #1]".into(),
            attachments: Vec::new(),
            started_at: 0.,
            server_id: "studio".into(),
            paths: vec!["/up/sent.png".into()],
        };
        let (text, files) = after("And [Image #1]", &["/up/since.png"], |store, _| {
            store.put_text_back(KEY, &sent.text, &sent.paths);
            store.put_back(KEY, &sent);
        });
        assert_eq!(text, "Fix [Image #1]\n\nAnd [Image #2]");
        assert_eq!(files, ["sent.png", "since.png"]);
    }
}
