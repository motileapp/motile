//! The images and videos agents show in their replies, the other files agents send, and the files
//! users attach to their messages. The server copies each one when it is shown, named by its contents, so
//! a thread keeps showing it after the file has changed or gone.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::file_links;
use motile_protocol::media::{MAX_SIZE, Namer, bracket_spaced_images, extension, is_id, kind};
use motile_protocol::wire::Media;
use pulldown_cmark::{Event, Options, Parser, Tag};
use tokio::io::AsyncWriteExt;

/// The image a client made to stand for a video it attached, in the video's folder.
pub const POSTER: &str = ".poster.jpg";
/// The longest side a tool's image is kept at, which the transcript shows it within.
const SHOWN_SIDE: u32 = 1920;
/// The largest a tool's image is kept as a lossless PNG: a screenshot's sharp text fits, a photo doesn't.
const SHOWN_LOSSLESS_BYTES: usize = 256 * 1024;
const SHOWN_QUALITY: u8 = 85;

/// A tool's image as the thread keeps it: the agent saw it whole, the transcript only shows it. No
/// longer on a side than `SHOWN_SIDE`, a PNG unless that is over `SHOWN_LOSSLESS_BYTES` and it can't
/// be seen through, and a JPEG then. As it was when it fits and re-encoding it wouldn't make it
/// smaller, when it is a GIF, which may move, or when it isn't an image.
pub fn compact_shown(bytes: Vec<u8>) -> Vec<u8> {
    let format = imagesize::image_type(&bytes);
    if matches!(format, Ok(imagesize::ImageType::Gif)) {
        return bytes;
    }
    let Ok(image) = image::load_from_memory(&bytes) else { return bytes };
    let fits = image.width().max(image.height()) <= SHOWN_SIDE;
    if fits && (bytes.len() <= SHOWN_LOSSLESS_BYTES || matches!(format, Ok(imagesize::ImageType::Jpeg))) {
        return bytes;
    }
    let image = match fits {
        true => image,
        false => image.resize(SHOWN_SIDE, SHOWN_SIDE, image::imageops::FilterType::Lanczos3),
    };
    let Some(compacted) = encode_shown(&image) else { return bytes };
    if fits && compacted.len() >= bytes.len() {
        return bytes;
    }
    compacted
}

fn encode_shown(image: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    let see_through = image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel[3] < u8::MAX);
    if png.len() <= SHOWN_LOSSLESS_BYTES || see_through {
        return Some(png);
    }
    let mut jpeg = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, SHOWN_QUALITY);
    image.to_rgb8().write_with_encoder(encoder).ok()?;
    Some(jpeg)
}

/// An image's width and height in pixels; an SVG's as it asks to be drawn.
fn dimensions(path: &Path) -> Option<(u32, u32)> {
    if path.extension().is_some_and(|extension| extension == "svg") {
        let tree = usvg::Tree::from_data(&std::fs::read(path).ok()?, &usvg::Options::default()).ok()?;
        let size = tree.size();
        return Some((size.width().ceil() as u32, size.height().ceil() as u32));
    }
    let dimensions = imagesize::size(path).ok()?;
    Some((u32::try_from(dimensions.width).ok()?, u32::try_from(dimensions.height).ok()?))
}

#[derive(Clone)]
pub struct MediaStore {
    folder: PathBuf,
    home: String,
    /// The files removed since the backup last took them, for it to delete from the bucket too.
    removed: Arc<Mutex<HashSet<String>>>,
}

impl MediaStore {
    pub fn new(folder: PathBuf, home: &str) -> Self {
        Self { folder, home: home.to_string(), removed: Arc::default() }
    }

    /// Copies what `text` shows or sends and `known` doesn't hold yet, each video with the image
    /// its title names as its poster. Paths are taken from `cwd`.
    pub fn capture_new(&self, text: &str, cwd: &str, known: &[Media]) -> Vec<Media> {
        if !text.contains("![") {
            return Vec::new();
        }
        let mut captured: Vec<Media> = Vec::new();
        for (src, title) in images(text) {
            if known.iter().chain(&captured).any(|media| media.src == src) {
                continue;
            }
            let Some(mut media) = self.capture(&src, cwd, true) else { continue };
            if media.video && !title.is_empty() {
                self.give_poster(&mut media, &title, cwd);
            }
            captured.push(media);
        }
        captured
    }

    /// Copies the files attached to a message, each video with the poster that was uploaded for it.
    pub fn capture_attached(&self, attachments: &[String]) -> Vec<Media> {
        let mut captured: Vec<Media> = Vec::new();
        for path in attachments {
            if captured.iter().any(|media| &media.src == path) {
                continue;
            }
            let Some(mut media) = self.capture(path, "/", true) else { continue };
            if let Some(poster) = Path::new(path).with_file_name(POSTER).to_str().filter(|_| media.video) {
                self.give_poster(&mut media, poster, "/");
            }
            captured.push(media);
        }
        captured
    }

    /// Has the image at `poster` stand for the video until it plays, and give it its size.
    fn give_poster(&self, video: &mut Media, poster: &str, cwd: &str) {
        let Some(poster) = self.capture(poster, cwd, false).filter(|poster| !poster.video) else { return };
        (video.width, video.height) = (poster.width, poster.height);
        video.poster = Some(poster.id);
    }

    /// Copies the image or the video at `src`, or with `any_file` whatever file is there.
    fn capture(&self, src: &str, cwd: &str, any_file: bool) -> Option<Media> {
        let path = self.file_shown(src, cwd)?;
        let shown = kind(&path);
        if shown.is_none() && !any_file {
            return None;
        }
        let size = std::fs::metadata(&path).ok().filter(|file| file.is_file())?.len();
        if size == 0 || size > MAX_SIZE {
            return None;
        }
        let (extension, video) = shown.clone().unwrap_or_else(|| (extension(&path), false));
        let (id, size) = match self.copy(&path, &extension) {
            Ok(copied) => copied,
            Err(error) => {
                tracing::warn!("couldn't keep {}: {error}", path.display());
                return None;
            }
        };
        let media = Media {
            id,
            src: src.to_string(),
            video,
            file: shown.is_none(),
            size,
            width: None,
            height: None,
            poster: None,
        };
        if video || media.file {
            return Some(media);
        }
        // A file that only has an image's name isn't shown as one.
        let Some((width, height)) = dimensions(&self.folder.join(&media.id)) else {
            if any_file {
                return Some(Media { file: true, ..media });
            }
            self.remove(&media.id);
            return None;
        };
        Some(Media { width: Some(width), height: Some(height), ..media })
    }

    /// The file a reply's image points at, if it is one on this machine.
    fn file_shown(&self, src: &str, cwd: &str) -> Option<PathBuf> {
        if motile_protocol::paths::is_remote(src) {
            return None;
        }
        let src = src.strip_prefix("file://").unwrap_or(src);
        // `file:///C:/x` is `C:/x`.
        let src = match src.strip_prefix('/') {
            Some(drive) if motile_protocol::paths::is_drive_path(drive) => drive,
            _ => src,
        };
        if src.contains("://") || src.starts_with("data:") {
            return None;
        }
        let located = |text: &str| {
            let home = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\").filter(|_| cfg!(windows)));
            let path = match home {
                Some(rest) => Path::new(&self.home).join(rest),
                None => Path::new(cwd).join(text),
            };
            crate::platform::local_path(&path).ok()?;
            crate::platform::canonicalize(path).ok()
        };
        located(src).or_else(|| located(&percent_decode(src)))
    }

    /// Copies the file into the store and returns the name its contents give it, and its size.
    fn copy(&self, path: &Path, extension: &str) -> std::io::Result<(String, u64)> {
        std::fs::create_dir_all(&self.folder)?;
        let unfinished = self.folder.join(format!("{}.part", uuid::Uuid::new_v4().simple()));
        let copied = (|| {
            let mut source = std::fs::File::open(path)?;
            let mut copy = std::fs::File::create(&unfinished)?;
            let mut namer = Namer::default();
            let mut buffer = vec![0u8; 64 * 1024];
            let mut size = 0u64;
            loop {
                let read = source.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                namer.update(&buffer[..read]);
                copy.write_all(&buffer[..read])?;
                size += read as u64;
            }
            let id = namer.id(extension);
            keep_as(&unfinished, &self.folder.join(&id))?;
            Ok((id, size))
        })();
        if copied.is_err() {
            let _ = std::fs::remove_file(&unfinished);
        }
        copied
    }

    /// Copies the image at `path`, which a tool call showed its agent.
    pub fn capture_image(&self, path: &str, cwd: &str) -> Option<Media> {
        self.capture(path, cwd, false).filter(|media| !media.video)
    }

    /// Keeps the `number`th image a tool call's result showed its agent, named `image-<number>`.
    /// `None` when the bytes aren't one, or are too many.
    pub fn keep_shown(&self, bytes: &[u8], number: usize) -> anyhow::Result<Option<Media>> {
        if bytes.len() as u64 > MAX_SIZE {
            return Ok(None);
        }
        let kept = self.keep_photo(bytes, "")?;
        Ok(kept.map(|media| Media { src: format!("image-{number}.{}", extension(Path::new(&media.id))), ..media }))
    }

    /// Keeps a photo that was downloaded from `src`. `None` when the bytes aren't one.
    pub fn keep_photo(&self, bytes: &[u8], src: &str) -> anyhow::Result<Option<Media>> {
        let extension = match imagesize::image_type(bytes) {
            Ok(imagesize::ImageType::Png) => "png",
            Ok(imagesize::ImageType::Jpeg) => "jpg",
            Ok(imagesize::ImageType::Gif) => "gif",
            Ok(imagesize::ImageType::Webp) => "webp",
            _ => return Ok(None),
        };
        let Ok(dimensions) = imagesize::blob_size(bytes) else { return Ok(None) };
        let mut namer = Namer::default();
        namer.update(bytes);
        let id = namer.id(extension);
        std::fs::create_dir_all(&self.folder)?;
        let unfinished = self.folder.join(format!("{}.part", uuid::Uuid::new_v4().simple()));
        std::fs::write(&unfinished, bytes)?;
        keep_as(&unfinished, &self.folder.join(&id))?;
        Ok(Some(Media {
            id,
            src: src.to_string(),
            video: false,
            file: false,
            size: bytes.len() as u64,
            width: u32::try_from(dimensions.width).ok(),
            height: u32::try_from(dimensions.height).ok(),
            poster: None,
        }))
    }

    /// Whether the store still has the file.
    pub fn has(&self, id: &str) -> bool {
        is_id(id) && self.folder.join(id).is_file()
    }

    /// The file's size, if the store still has it.
    pub fn size(&self, id: &str) -> Option<u64> {
        is_id(id).then(|| std::fs::metadata(self.folder.join(id)).ok())?.map(|file| file.len())
    }

    pub async fn open(&self, id: &str) -> anyhow::Result<(tokio::fs::File, u64)> {
        if !is_id(id) {
            bail!("{id} isn't the name of a file your server keeps.");
        }
        let file = tokio::fs::File::open(self.folder.join(id)).await.context("Your server no longer has that file.")?;
        let size = file.metadata().await?.len();
        Ok((file, size))
    }

    /// Takes in a file another server has, piece by piece.
    pub async fn receive(&self, id: &str) -> anyhow::Result<Incoming> {
        if !is_id(id) {
            bail!("{id} isn't the name of a file a server keeps.");
        }
        tokio::fs::create_dir_all(&self.folder).await?;
        let path = self.folder.join(format!("{}.part", uuid::Uuid::new_v4().simple()));
        let file = tokio::fs::File::create(&path).await?;
        Ok(Incoming { id: id.to_string(), named: self.folder.join(id), path, file, namer: Namer::default() })
    }

    pub fn remove(&self, id: &str) {
        if is_id(id) && std::fs::remove_file(self.folder.join(id)).is_ok() {
            self.removed().insert(id.to_string());
        }
    }

    /// Removes the files no thread shows and the unfinished copies, once they are older than `age`:
    /// a file is copied a moment before the thread that shows it is saved.
    pub fn sweep(&self, shown: &HashSet<String>, age: Duration) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else { return };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let old = entry
                .metadata()
                .and_then(|details| details.modified())
                .is_ok_and(|modified| modified.elapsed().is_ok_and(|elapsed| elapsed > age));
            if !old {
                continue;
            }
            if name.ends_with(".part") {
                let _ = std::fs::remove_file(entry.path());
            } else if !shown.contains(&name) {
                self.remove(&name);
            }
        }
    }

    /// The files removed since this was last asked.
    pub fn take_removed(&self) -> HashSet<String> {
        std::mem::take(&mut *self.removed())
    }

    /// Has the backup delete these from the bucket at its next pass.
    pub fn keep_removed(&self, ids: impl IntoIterator<Item = String>) {
        self.removed().extend(ids);
    }

    fn removed(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.removed.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A file on its way into the store, gone unless it is kept.
pub struct Incoming {
    id: String,
    named: PathBuf,
    path: PathBuf,
    file: tokio::fs::File,
    namer: Namer,
}

impl Incoming {
    /// Where what has come so far can be read.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.namer.update(bytes);
        self.file.write_all(bytes).await?;
        self.file.flush().await
    }

    /// Keeps the file now that all of it has come. `false` when it isn't what its name says.
    pub fn keep(mut self) -> std::io::Result<bool> {
        let extension = self.id.split_once('.').map_or("", |(_, extension)| extension);
        if std::mem::take(&mut self.namer).id(extension) != self.id {
            return Ok(false);
        }
        keep_as(&self.path, &self.named).map(|()| true)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Where the images of a reply point, as the clients' Markdown parser reads them, with their titles.
fn images(text: &str) -> Vec<(String, String)> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let text = bracket_spaced_images(text);
    let events = Parser::new_ext(&text, options).into_offset_iter();
    let images = events.filter_map(|(event, range)| match file_links::as_written(event, &text[range]) {
        Event::Start(Tag::Image { dest_url, title, .. }) => Some((dest_url.to_string(), title.to_string())),
        _ => None,
    });
    images.collect()
}

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = (bytes[index] == b'%').then(|| text.get(index + 1..index + 3)).flatten();
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Names a finished copy by its contents. One already there has the same contents, and Windows
/// refuses to replace it while a client reads it.
fn keep_as(unfinished: &Path, named: &Path) -> std::io::Result<()> {
    if named.exists() {
        return std::fs::remove_file(unfinished);
    }
    std::fs::rename(unfinished, named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba_png(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        let noise = |x: u32, y: u32| (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).rotate_left(x % 13) as u8;
        let pixels =
            image::RgbaImage::from_fn(width, height, |x, y| image::Rgba([noise(x, y), noise(y, x), 90, alpha]));
        let mut bytes = Vec::new();
        pixels.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    fn screenshot_png(width: u32, height: u32) -> Vec<u8> {
        let pixels = image::RgbImage::from_fn(width, height, |x, y| match (x / 320 + y / 180) % 3 {
            0 => image::Rgb([20, 20, 24]),
            1 => image::Rgb([230, 230, 230]),
            _ => image::Rgb([90, 120, 250]),
        });
        let mut bytes = Vec::new();
        pixels.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    fn kept_as(bytes: &[u8]) -> (imagesize::ImageType, u32, u32) {
        let size = imagesize::blob_size(bytes).unwrap();
        (imagesize::image_type(bytes).unwrap(), size.width as u32, size.height as u32)
    }

    #[test]
    fn a_tools_screenshot_is_kept_as_a_png_1920_wide() {
        let kept = compact_shown(screenshot_png(3840, 2160));
        assert_eq!(kept_as(&kept), (imagesize::ImageType::Png, 1920, 1080));
    }

    #[test]
    fn a_tools_photo_is_kept_as_a_jpeg_1920_wide() {
        let photo = rgba_png(2560, 1440, u8::MAX);
        let kept = compact_shown(photo.clone());
        assert_eq!(kept_as(&kept), (imagesize::ImageType::Jpeg, 1920, 1080));
        assert!(kept.len() * 2 < photo.len(), "{} of {}", kept.len(), photo.len());
    }

    #[test]
    fn a_tools_image_that_can_be_seen_through_stays_a_png() {
        let kept = compact_shown(rgba_png(2400, 600, 128));
        assert_eq!(kept_as(&kept), (imagesize::ImageType::Png, 1920, 480));
    }

    #[test]
    fn a_tools_image_that_fits_is_kept_as_it_was() {
        let screenshot = screenshot_png(1400, 925);
        assert_eq!(compact_shown(screenshot.clone()), screenshot);
        let mut jpeg = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100);
        image::load_from_memory(&rgba_png(1600, 900, u8::MAX)).unwrap().to_rgb8().write_with_encoder(encoder).unwrap();
        assert_eq!(compact_shown(jpeg.clone()), jpeg);
    }

    #[test]
    fn what_isnt_made_smaller_is_kept_as_it_was() {
        let tiny = rgba_png(4, 4, u8::MAX);
        assert_eq!(compact_shown(tiny.clone()), tiny);
        assert_eq!(compact_shown(b"not an image".to_vec()), b"not an image");
        let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec();
        assert_eq!(compact_shown(gif.clone()), gif);
    }

    /// The first bytes of a PNG that is `width` by `height`; enough to read its size from.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    fn store(dir: &tempfile::TempDir) -> (MediaStore, String) {
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let home = dir.path().to_string_lossy().into_owned();
        (MediaStore::new(dir.path().join("media"), &home), project.to_string_lossy().into_owned())
    }

    #[test]
    fn images_are_found_by_relative_absolute_and_home_paths() {
        let dir = tempfile::tempdir().unwrap();
        let (store, cwd) = store(&dir);
        std::fs::write(dir.path().join("project/shot one.png"), png(640, 400)).unwrap();
        std::fs::write(dir.path().join("wide.png"), png(1200, 300)).unwrap();
        let absolute = dir.path().join("wide.png");
        let text = format!(
            "Before\n\n![One](shot%20one.png)\n\n![Two]({})\n\n![Three](~/wide.png)\n\n`![not](this.png)`",
            absolute.display()
        );

        let captured = store.capture_new(&text, &cwd, &[]);

        let shown: Vec<(&str, Option<u32>, Option<u32>)> =
            captured.iter().map(|media| (media.src.as_str(), media.width, media.height)).collect();
        assert_eq!(
            shown,
            vec![
                ("shot%20one.png", Some(640), Some(400)),
                (absolute.to_str().unwrap(), Some(1200), Some(300)),
                ("~/wide.png", Some(1200), Some(300)),
            ]
        );
        assert_eq!(captured[1].id, captured[2].id, "the same contents are kept once");
        assert!(store.capture_new(&text, &cwd, &captured).is_empty(), "what is held isn't copied again");
    }

    #[test]
    fn the_copy_outlives_the_file_and_any_other_file_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let (store, cwd) = store(&dir);
        let shot = dir.path().join("project/shot.png");
        std::fs::write(&shot, png(10, 20)).unwrap();
        std::fs::write(dir.path().join("project/demo.mp4"), b"not really a video").unwrap();
        std::fs::write(dir.path().join("project/notes.png"), b"not an image").unwrap();
        std::fs::write(dir.path().join("project/report.pdf"), b"a report").unwrap();
        std::fs::write(dir.path().join("project/my notes (1).txt"), b"notes").unwrap();
        std::fs::create_dir_all(dir.path().join("project/folder")).unwrap();
        let text = "![a](shot.png) ![b](demo.mp4) ![c](notes.png) ![d](report.pdf) ![e](folder) ![f](https://example.com/a.png) ![g](my notes (1).txt)";

        let captured = store.capture_new(text, &cwd, &[]);
        std::fs::remove_file(&shot).unwrap();

        let kept: Vec<(&str, bool, bool)> =
            captured.iter().map(|media| (media.src.as_str(), media.video, media.file)).collect();
        assert_eq!(
            kept,
            vec![
                ("shot.png", false, false),
                ("demo.mp4", true, false),
                ("notes.png", false, true),
                ("report.pdf", false, true),
                ("my notes (1).txt", false, true)
            ]
        );
        assert!(captured[3].id.ends_with(".pdf"));
        assert_eq!(std::fs::read(dir.path().join("media").join(&captured[0].id)).unwrap(), png(10, 20));
        assert_eq!(std::fs::read(dir.path().join("media").join(&captured[3].id)).unwrap(), b"a report");
        assert_eq!(std::fs::read_dir(dir.path().join("media")).unwrap().count(), 5);
    }

    #[test]
    fn an_svg_is_shown_at_the_size_it_asks_for_and_a_broken_one_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let (store, cwd) = store(&dir);
        let logo =
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12"><rect width="24" height="12"/></svg>"#;
        let sized = r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150" viewBox="0 0 2 1"/>"#;
        std::fs::write(dir.path().join("project/logo.svg"), logo).unwrap();
        std::fs::write(dir.path().join("project/sized.svg"), sized).unwrap();
        std::fs::write(dir.path().join("project/broken.svg"), "not an svg").unwrap();

        let captured = store.capture_new("![a](logo.svg) ![b](sized.svg) ![c](broken.svg)", &cwd, &[]);

        let shown: Vec<(bool, Option<u32>, Option<u32>)> =
            captured.iter().map(|media| (media.file, media.width, media.height)).collect();
        assert_eq!(shown, vec![(false, Some(24), Some(12)), (false, Some(300), Some(150)), (true, None, None)]);
        assert!(captured[0].id.ends_with(".svg"));
    }

    #[test]
    fn a_video_has_the_image_its_title_names_as_its_poster() {
        let dir = tempfile::tempdir().unwrap();
        let (store, cwd) = store(&dir);
        std::fs::write(dir.path().join("project/demo.mp4"), b"a video").unwrap();
        std::fs::write(dir.path().join("project/demo.png"), png(1280, 720)).unwrap();
        let text = "![Demo](demo.mp4 \"demo.png\") ![Again](demo.mp4) ![Shot](demo.png \"demo.mp4\")";

        let captured = store.capture_new(text, &cwd, &[]);

        let [video, shot] = &captured[..] else { panic!("a video and an image: {captured:?}") };
        assert_eq!((video.width, video.height), (Some(1280), Some(720)));
        assert_eq!(video.poster.as_ref(), Some(&shot.id), "the poster is the image's own copy");
        assert_eq!(shot.poster, None);
    }

    #[test]
    fn an_image_a_tool_showed_is_kept_by_its_number_and_anything_else_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (store, cwd) = store(&dir);
        std::fs::write(dir.path().join("project/notes.txt"), "notes").unwrap();
        std::fs::write(dir.path().join("project/shot.png"), png(640, 400)).unwrap();

        let kept = store.keep_shown(&png(320, 200), 2).unwrap().unwrap();
        assert_eq!((kept.src.as_str(), kept.width, kept.height), ("image-2.png", Some(320), Some(200)));
        assert!(store.has(&kept.id));
        assert_eq!(store.keep_shown(b"not an image", 1).unwrap(), None);

        assert_eq!(store.capture_image("shot.png", &cwd).map(|media| media.width), Some(Some(640)));
        assert_eq!(store.capture_image("notes.txt", &cwd), None);
    }

    #[test]
    fn a_sweep_removes_old_files_no_thread_shows_and_tells_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = store(&dir);
        let folder = dir.path().join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let [shown, unshown, young] = ["a", "b", "c"].map(|digit| format!("{}.png", digit.repeat(64)));
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        for name in [&shown, &unshown, &young, &"unfinished.part".to_string()] {
            std::fs::write(folder.join(name), b"file").unwrap();
            if name != &young {
                std::fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(hour_ago).unwrap();
            }
        }

        store.sweep(&HashSet::from([shown.clone()]), Duration::from_secs(60));

        let mut left: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, [shown, young], "a file just copied waits for its thread");
        assert_eq!(store.take_removed(), HashSet::from([unshown]));
        assert!(store.take_removed().is_empty());
    }

    #[test]
    fn every_file_a_message_attaches_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = store(&dir);
        let shot = dir.path().join("project/shot.png");
        let notes = dir.path().join("project/notes.txt");
        std::fs::write(&shot, png(10, 20)).unwrap();
        std::fs::write(&notes, b"notes").unwrap();
        let attached = [shot, notes].map(|path| path.to_string_lossy().into_owned());

        let captured = store.capture_attached(&attached);

        let kept = captured.iter().map(|media| (media.src.as_str(), media.file)).collect::<Vec<_>>();
        assert_eq!(kept, [(attached[0].as_str(), false), (attached[1].as_str(), true)]);
        assert_eq!(std::fs::read(dir.path().join("media").join(&captured[1].id)).unwrap(), b"notes");
    }
}
