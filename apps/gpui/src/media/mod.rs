//! Images, videos and files: the files of the ones the threads show, as the core fetches them, the
//! rows and tiles that show them, posters for the videos that are attached, and playing them.

pub mod file;
pub mod markup;
pub mod native;
pub mod pictures;
pub mod poster;
#[cfg(target_os = "macos")]
pub mod video;
pub mod viewer;
pub mod zoom;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::RowKind;
use pictures::{Picture, Pictures};

use crate::models::{AttachedFile, MediaSource, ShownIn, ViewedMedia};
use crate::store::Store;
use crate::theme::{ControlSize, Opacity, Radius, Surface, TextSize, colors};
use crate::transcript::kit::RowButton;
use crate::transcript::model::RowModel;
use crate::transcript::rows::RowContext;
use crate::transcript::view::{LIGHT_FADE, LIGHT_HOLD, RING_GROW};
use crate::ui::menu::Menu;
use crate::ui::motion::ease_in_out;
use crate::ui::{ActionButton, Spinner};

/// How wide the ring Show in Chat lights around a picture grows.
const RING_WIDTH: f32 = 2.;
/// The tallest an image or a video of a reply is shown.
const MAX_HEIGHT: f32 = 480.;
const GAP: f32 = 6.;
/// The room between the spinner and its percentage, and the message and its button.
const STACK_GAP: f32 = 10.;
/// The room around the message in its box.
const MESSAGE_INSET: f32 = 12.;
const LINE_HEIGHT: f32 = 16.;
const TILE: f32 = 96.;
/// The smallest box a picture is shown in, so that a small one can be made out and pressed.
const SMALLEST_BOX: f32 = 96.;
const TILE_GAP: f32 = 6.;
const ATTACHED_TILE: &str = "attached-tile";
const PLAYED_HERE: [&str; 3] = ["mp4", "mov", "m4v"];
pub const SAVE_TITLE: &str = "Save As";

type Waiter = Box<dyn FnOnce(Result<PathBuf, String>, &mut App)>;

/// The files of the images, videos and files asked for, by the name the core has them under,
/// and what waits for the ones on their way.
#[derive(Default)]
pub struct MediaFiles {
    paths: HashMap<String, PathBuf>,
    waiting: HashMap<String, (u64, Vec<Waiter>)>,
    asks: u64,
}

impl Global for MediaFiles {}

impl MediaFiles {
    pub fn path(id: &str, cx: &App) -> Option<PathBuf> {
        cx.try_global::<MediaFiles>()?.paths.get(id).cloned()
    }

    /// Hands over the file, or why it can't be had, once the core has it on this device. It is
    /// fetched from the server the first time it is asked for.
    pub fn fetch(
        store: &Entity<Store>,
        id: &str,
        cx: &mut App,
        done: impl FnOnce(Result<PathBuf, String>, &mut App) + 'static,
    ) {
        if let Some(path) = Self::path(id, cx) {
            return cx.defer(move |cx| done(Ok(path), cx));
        }
        let files = cx.default_global::<MediaFiles>();
        if let Some((_, waiters)) = files.waiting.get_mut(id) {
            return waiters.push(Box::new(done));
        }
        files.asks += 1;
        let ask = files.asks;
        files.waiting.insert(id.to_string(), (ask, vec![Box::new(done)]));
        let (store, id) = (store.clone(), id.to_string());
        cx.defer(move |cx| {
            store.update(cx, |store, cx| {
                store.media_progress.remove(&id);
                store.media(
                    &id.clone(),
                    move |_, result, cx| {
                        let files = cx.default_global::<MediaFiles>();
                        if files.waiting.get(&id).is_none_or(|(asked, _)| *asked != ask) {
                            return;
                        }
                        let (_, waiters) = files.waiting.remove(&id).unwrap_or_default();
                        if let Ok(path) = &result {
                            files.paths.insert(id, path.clone());
                        }
                        for waiter in waiters {
                            waiter(result.clone(), cx);
                        }
                        cx.refresh_windows();
                    },
                    cx,
                );
            });
        });
    }

    /// Stops fetching the file. What waits for it is told that it stopped.
    pub fn cancel(store: &Entity<Store>, id: &str, cx: &mut App) {
        let Some((_, waiters)) = cx.default_global::<MediaFiles>().waiting.remove(id) else { return };
        store.update(cx, |store, _| store.cancel_media(id));
        for waiter in waiters {
            waiter(Err("The download was stopped.".into()), cx);
        }
    }

    /// Forgets the files, which the core has removed.
    pub fn clear(cx: &mut App) {
        cx.set_global(MediaFiles::default());
    }
}

/// An image the core has or fetches, fitted in a frame.
#[derive(IntoElement)]
pub struct MediaImage {
    store: Entity<Store>,
    id: String,
    width: f32,
    height: f32,
    radius: f32,
    surface: Surface,
}

impl MediaImage {
    pub fn new(store: Entity<Store>, id: String) -> Self {
        Self { store, id, width: 64., height: 64., radius: 0., surface: Surface::Secondary }
    }

    /// What shows until the picture is here: the colour of the surface it lies on.
    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn size(mut self, side: f32) -> Self {
        self.width = side;
        self.height = side;
        self
    }

    /// Its corners, which a box around it doesn't round.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for MediaImage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let max_pixels = (self.width.max(self.height) * 2. * window.scale_factor()).ceil() as u32;
        let picture = Pictures::load(&self.store, &format!("tile:{}", self.id), &self.id, max_pixels, cx);
        let c = colors(cx);
        let Picture::Ready(shown) = picture else {
            return div().w(px(self.width)).h(px(self.height)).bg(self.surface.color(c)).into_any_element();
        };
        // A picture with see-through parts lies on its checkerboard, as an agent's does.
        let checker = shown.ink.is_some().then(|| shown.checker(c));
        // The box's own shape, which GPUI would otherwise take from the image.
        let image = img(ImageSource::Render(shown.image))
            .w(px(self.width))
            .h(px(self.height))
            .aspect_ratio(self.width / self.height)
            .rounded(px(self.radius))
            .object_fit(ObjectFit::Contain);
        match checker {
            Some(checker) => div()
                .relative()
                .w(px(self.width))
                .h(px(self.height))
                .child(checker.board(self.radius, c))
                .child(image)
                .into_any_element(),
            None => image.into_any_element(),
        }
    }
}

/// What a right click on an image or a video offers: copying it and saving it.
pub fn media_menu(store: &Entity<Store>, id: &str, video: bool, name: &str) -> Menu {
    let (copy_store, save_store) = (store.clone(), store.clone());
    let (copy_id, save_id) = (id.to_string(), id.to_string());
    let (copy_name, save_name) = (name.to_string(), name.to_string());
    Menu::new()
        .symbol_item(if video { "Copy Video" } else { "Copy Image" }, "copy", move |_, cx| {
            let name = copy_name.clone();
            MediaFiles::fetch(&copy_store, &copy_id, cx, move |file, cx| {
                if let Ok(file) = file {
                    copy(file, video, name, cx);
                }
            });
        })
        .symbol_item(SAVE_TITLE, "download", move |_, cx| {
            let name = save_name.clone();
            MediaFiles::fetch(&save_store, &save_id, cx, move |file, cx| {
                if let Ok(file) = file {
                    native::save(file, &name, cx);
                }
            });
        })
}

/// Copies an image's picture, or a video's file under its name.
pub fn copy(file: PathBuf, video: bool, name: String, cx: &mut App) {
    if video {
        let copying = cx.background_executor().spawn(async move { named_copy(&file, &name) });
        return cx
            .spawn(async move |cx| {
                let file = copying.await;
                cx.update(|cx| native::copy_file(&file, cx))
            })
            .detach();
    }
    if is_svg(&file, &name) {
        return copy_svg(file, name, cx);
    }
    let reading = cx.background_executor().spawn(async move { copied_image(&file) });
    cx.spawn(async move |cx| {
        let Some(image) = reading.await else { return };
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
    })
    .detach();
}

/// An image as it is copied: on Linux always a PNG, the only picture Chromium's apps paste there.
fn copied_image(file: &Path) -> Option<Image> {
    let bytes = std::fs::read(file).ok()?;
    if !cfg!(target_os = "linux") {
        return Some(Image::from_bytes(image_format(file), bytes));
    }
    if image::guess_format(&bytes).ok() == Some(image::ImageFormat::Png) {
        return Some(Image::from_bytes(ImageFormat::Png, bytes));
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::load_from_memory(&bytes).ok()?.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(Image::from_bytes(ImageFormat::Png, png.into_inner()))
}

fn is_svg(file: &Path, name: &str) -> bool {
    image_format(file) == ImageFormat::Svg || name.to_ascii_lowercase().ends_with(".svg")
}

/// How large the picture an SVG is copied with is drawn, for what only takes pictures.
const COPIED_SVG_PIXELS: i32 = 1024;

/// Copies an SVG as its file under its name, its text, and a picture of it: the file for where
/// files go, the SVG for what reads it, the picture for the rest.
fn copy_svg(file: PathBuf, name: String, cx: &mut App) {
    let renderer = cx.svg_renderer();
    let copying = cx.background_executor().spawn(async move {
        let svg = std::fs::read(&file).ok()?;
        let png = renderer
            .parse_svg(&svg)
            .ok()
            .and_then(|parsed| {
                let side = DevicePixels(COPIED_SVG_PIXELS);
                renderer.render_parsed(&parsed, SvgSize::Size(size(side, DevicePixels(0)))).ok()
            })
            .and_then(|image| png_of(&image));
        Some((named_copy(&file, &name), svg, png))
    });
    cx.spawn(async move |cx| {
        let Some((named, svg, png)) = copying.await else { return };
        cx.update(|cx| native::copy_svg(&named, &svg, png, cx))
    })
    .detach();
}

/// The picture GPUI draws, in BGRA, as a PNG.
fn png_of(image: &RenderImage) -> Option<Vec<u8>> {
    let drawn = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let pixels = image::RgbaImage::from_raw(i32::from(drawn.width) as u32, i32::from(drawn.height) as u32, pixels)?;
    let mut png = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// A copy of the file under its name, in a temporary folder, for what takes it to know it by it.
pub fn named_copy(file: &Path, name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join("motile-shared");
    let named = if name.is_empty() { file.file_name().map(PathBuf::from).unwrap_or_default() } else { name.into() };
    let copy = folder.join(named);
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::remove_file(&copy);
    if std::fs::copy(file, &copy).is_ok() { copy } else { file.to_path_buf() }
}

/// The images and the videos among a message's files, as the viewer shows them.
fn viewed_attached(files: &[AttachedFile], shown_in: &Option<ShownIn>) -> Vec<ViewedMedia> {
    let viewed = files.iter().filter(|file| file.pictured()).filter_map(|file| {
        file.media.as_ref().map(|media| ViewedMedia {
            name: file.name.clone(),
            video: file.video,
            source: MediaSource::Media(media.clone()),
            attachment: None,
            opens_at: None,
            pixels: None,
            shown_in: shown_in.clone(),
        })
    });
    viewed.collect()
}

/// Opens the file at `index` of a message's: an image or a video in the viewer, and any other as
/// its card does.
pub fn open_attached(
    store: &Entity<Store>,
    thread_id: Option<&str>,
    files: &[AttachedFile],
    index: usize,
    shown_in: Option<ShownIn>,
    removed: bool,
    cx: &mut App,
) {
    let Some(file) = files.get(index) else { return };
    if !file.pictured() {
        return file::open_attached(store, file, removed, cx);
    }
    let before = files[..index].iter().filter(|file| file.pictured()).count();
    view_from_row(store, thread_id, viewed_attached(files, &shown_in), before, cx);
}

/// The images, videos and files attached to a message `width` wide at most: tiles of one size with
/// the whole picture fitted in each, which open in the viewer, and the others under them as cards,
/// side by side where they fit, in the colours of the `surface` they lie on.
#[allow(clippy::too_many_arguments)]
pub fn attached_files(
    row_id: &str,
    shown_in: Option<ShownIn>,
    ctx: &RowContext,
    files: &[AttachedFile],
    width: f32,
    surface: Surface,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let store = &ctx.store;
    let c = colors(cx);
    let pictured: Vec<&AttachedFile> = files.iter().filter(|file| file.pictured()).collect();
    let viewed = viewed_attached(files, &shown_in);
    let named: Vec<(usize, &AttachedFile)> = files.iter().enumerate().filter(|(_, file)| !file.pictured()).collect();
    let (columns, card_width) = file::card_grid(named.len(), width);
    let card_lines: Vec<AnyElement> = named
        .chunks(columns)
        .map(|line| {
            div()
                .flex()
                .gap(px(TILE_GAP))
                .children(line.iter().map(|(index, file)| {
                    let key = format!("attached-file-{row_id}-{index}");
                    file::attached_card(key, store, file, card_width, ctx.removed, surface, window, cx)
                }))
                .into_any_element()
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(TILE_GAP))
        .when(!pictured.is_empty(), |files| {
            files.child(div().flex().flex_wrap().gap(px(TILE_GAP)).children(pictured.iter().enumerate().map(
                |(index, file)| {
                    let media = file.media.clone().unwrap_or_default();
                    let (store, viewed) = (store.clone(), viewed.clone());
                    let (open_store, open_viewed, thread_id) = (store.clone(), viewed.clone(), ctx.thread_id.clone());
                    let (menu_store, menu_media, menu_name, video) =
                        (store.clone(), media.clone(), file.name.clone(), file.video);
                    let open = move |cx: &mut App| {
                        view_from_row(&open_store, thread_id.as_deref(), open_viewed.clone(), index, cx)
                    };
                    let play = open.clone();
                    let lit = c.opacity(Opacity::LitPicture);
                    let tile_key = file.picture().map(|id| format!("tile:{id}"));
                    let picture = tile_key.as_ref().map(|key| Pictures::known(key, cx).unwrap_or(Picture::Loading));
                    let loading = matches!(picture, Some(Picture::Loading));
                    let failure = match picture {
                        Some(Picture::Failed(failure)) if !video => Some(failure.words()),
                        _ => None,
                    };
                    let retry = tile_key.filter(|_| failure.is_some() && !ctx.removed);
                    let lit_at = ctx.media_lit_at(row_id, &media, !loading, cx);
                    let tile = div()
                        .id(SharedString::from(format!("attached-{media}-{index}")))
                        .relative()
                        .size(px(TILE))
                        .rounded(px(Radius::LG))
                        .overflow_hidden()
                        .bg(surface.color(c))
                        .border_1()
                        .border_color(surface.border(c))
                        .group(ATTACHED_TILE)
                        .when_some(file.picture().cloned(), |tile, picture| {
                            tile.child(
                                div()
                                    .id(SharedString::from(format!("attached-picture-{media}-{index}")))
                                    .group_hover(ATTACHED_TILE, move |picture| picture.opacity(lit))
                                    .group_active(ATTACHED_TILE, move |picture| picture.opacity(lit))
                                    .child(
                                        MediaImage::new(store.clone(), picture)
                                            .size(TILE - 2.)
                                            .radius(Radius::LG - 1.)
                                            .surface(surface),
                                    ),
                            )
                        })
                        .when(loading && !video, |tile| tile.child(centred(picture_spinner(cx))))
                        .when_some(retry, |tile, key| {
                            tile.child(centred(
                                ActionButton::icon(
                                    SharedString::from(format!("retry-{media}-{index}")),
                                    "rotate-cw",
                                    "Try Again",
                                )
                                .overlay()
                                .round(true)
                                .on_click(move |_, _, cx| {
                                    Pictures::retry(&key, cx);
                                    cx.refresh_windows();
                                }),
                            ))
                        })
                        .when(file.video, |tile| {
                            let id = SharedString::from(format!("play-{media}-{index}"));
                            tile.child(centred(
                                ActionButton::icon(id, "play", "Play")
                                    .overlay()
                                    .round(true)
                                    .on_click(move |_, _, cx| play(cx)),
                            ))
                        })
                        .tooltip(crate::ui::tooltip(failure.unwrap_or_else(|| file.name.clone().into())))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            open(cx)
                        })
                        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                            cx.stop_propagation();
                            media_menu(&menu_store, &menu_media, video, &menu_name).show(event.position, window, cx);
                        });
                    ringed(tile, format!("attached-ring-{media}-{index}"), lit_at, Radius::LG, cx)
                },
            )))
        })
        .when(!card_lines.is_empty(), |files| {
            files.child(div().flex().flex_col().items_start().gap(px(TILE_GAP)).children(card_lines))
        })
        .into_any_element()
}

/// How wide `attached_files` are with `width` to lie in.
pub fn attached_files_width(files: &[AttachedFile], width: f32) -> f32 {
    let across = |count: usize, side: f32| (count as f32 * (side + TILE_GAP) - TILE_GAP).clamp(0., width);
    let pictured = files.iter().filter(|file| file.pictured()).count();
    let named = files.len() - pictured;
    let (columns, card_width) = file::card_grid(named, width);
    across(pictured, TILE).max(across(columns.min(named), card_width))
}

/// What lies in the middle of a tile, over its picture.
fn centred(shown: impl IntoElement) -> Div {
    div().absolute().inset_0().flex().items_center().justify_center().child(shown)
}

/// What turns while a picture is on its way.
fn picture_spinner(cx: &App) -> Div {
    div()
        .size(px(ControlSize::Large.symbol().side()))
        .flex()
        .items_center()
        .justify_center()
        .text_color(colors(cx).muted_foreground)
        .child(Spinner::new(ControlSize::Large.symbol()).render(cx))
}

/// The size an SVG opens at in the viewer: its row's, which the core enlarged if it was small.
fn opens_at(media: &str, width: Option<u32>, height: Option<u32>) -> Option<(f32, f32)> {
    if !media.to_ascii_lowercase().ends_with(".svg") {
        return None;
    }
    Some((width.filter(|width| *width > 0)? as f32, height.filter(|height| *height > 0)? as f32))
}

/// How large a picture is drawn in a column: its own size, or smaller to fit, at most `MAX_HEIGHT`
/// tall. A video's size isn't known, so it is 16 by 9.
fn drawn(width: Option<u32>, height: Option<u32>) -> (f32, f32) {
    match (width, height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            let (width, height) = (width as f32, height as f32);
            let scale = (MAX_HEIGHT / height).min(crate::theme::CONTENT_WIDTH / width).min(1.);
            ((width * scale).round().max(1.), (height * scale).round().max(1.))
        }
        _ => (640., 360.),
    }
}

pub fn file_size(bytes: u64) -> String {
    crate::composer::attachments::file_size(bytes)
}

/// An image or a video a reply shows. The core says how large it is, so the row has its place
/// before the file is on this device. A video shows its poster, or the box with its name, and
/// either opens in the viewer.
pub fn media_row(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let RowKind::Media { media, video, width, height, size, alt, name, poster } = &model.row.kind else {
        return div().into_any_element();
    };
    let shown = Shown {
        key: &model.row.id,
        media,
        video: *video,
        width: *width,
        height: *height,
        size: *size,
        alt,
        name,
        poster: poster.as_deref(),
        radius: Radius::LG,
        shown_in: Some(ShownIn { item: model.row.item.clone(), row: model.row.id.clone() }),
    };
    let (above, below) = crate::transcript::rows::box_margins(GAP, GAP, ctx, cx);
    div().pt(px(above)).pb(px(below)).child(picture_box(shown, ctx, window, cx)).into_any_element()
}

/// What a picture box shows: a reply's image or video, or an image a tool call showed its agent.
pub struct Shown<'a> {
    /// Sets its parts' ids apart from every other box's.
    pub key: &'a str,
    pub media: &'a str,
    pub video: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: u64,
    pub alt: &'a str,
    pub name: &'a str,
    pub poster: Option<&'a str>,
    /// Its corners: a reply's are `Radius::LG`, one inside a tool call's box less.
    pub radius: f32,
    /// The row it is in, by which the viewer finds it among the thread's images and videos.
    pub shown_in: Option<ShownIn>,
}

/// Opens a row's images and videos in the viewer, among all of the thread's when they are its.
fn view_from_row(store: &Entity<Store>, thread_id: Option<&str>, media: Vec<ViewedMedia>, index: usize, cx: &mut App) {
    store.update(cx, |store, cx| {
        match thread_id {
            Some(thread_id) => store.view_in_thread(media, index, thread_id),
            None => store.view(media, index),
        }
        cx.notify();
    });
}

/// The box an image or a video is drawn in, as wide as its column allows up to its own size, and
/// as tall as that makes it before the picture is there.
pub fn picture_box(shown: Shown, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let Shown { key, media, video, width, height, size, alt, name, poster, radius, shown_in } = shown;
    let (media, alt, name) = (media.to_string(), alt.to_string(), name.to_string());
    let poster = poster.map(str::to_string);
    let (drawn_width, drawn_height) = drawn(width, height);
    let box_width = drawn_width.clamp(SMALLEST_BOX, crate::theme::CONTENT_WIDTH);
    let box_height = drawn_height.max(SMALLEST_BOX);
    let fills = drawn_width >= box_width && drawn_height >= box_height;
    let picture_id = if video { poster.clone() } else { Some(media.clone()) };
    let max_pixels = (box_width.max(box_height) * window.scale_factor()).ceil() as u32;
    let picture = picture_id.as_ref().map(|id| Pictures::load(&ctx.store, id, id, max_pixels, cx));
    let fraction = (!video).then(|| ctx.store.read(cx).media_progress.get(&media).copied()).flatten();
    let c = colors(cx);
    let row_id = key.to_string();
    // Until its own picture is there, the one the Media tab or another row decoded stands in for it.
    let preview = match (&picture, &picture_id) {
        (Some(Picture::Loading), Some(id)) => Pictures::largest_known(id, cx),
        _ => None,
    };
    let (shown, checker) = match (&picture, &preview) {
        (Some(Picture::Ready(shown)), _) | (_, Some(shown)) => {
            (Some(shown.image.clone()), shown.ink.is_some().then(|| shown.checker(c)))
        }
        _ => (None, None),
    };
    let failure = match &picture {
        Some(Picture::Failed(failure)) if !video => Some(failure.clone()),
        _ => None,
    };
    let loading = matches!(picture, Some(Picture::Loading)) && preview.is_none();
    let caption = (video && poster.is_none()).then(|| format!("{name} · {}", file_size(size)));
    let lit_at = shown_in.as_ref().and_then(|shown_in| ctx.media_lit_at(&shown_in.row, &media, !loading, cx));
    let viewed = vec![ViewedMedia {
        name: name.clone(),
        video,
        source: MediaSource::Media(media.clone()),
        attachment: None,
        opens_at: opens_at(&media, width, height),
        pixels: width.zip(height),
        shown_in,
    }];
    let open = {
        let (store, thread_id) = (ctx.store.clone(), ctx.thread_id.clone());
        let ready = shown.is_some();
        move |cx: &mut App| {
            if !video && !ready {
                return;
            }
            view_from_row(&store, thread_id.as_deref(), viewed.clone(), 0, cx);
        }
    };
    let play = open.clone();
    let retry_key = picture_id.clone().unwrap_or_default();
    let (menu_store, menu_media, menu_name) = (ctx.store.clone(), media.clone(), name.clone());
    let retries = !ctx.removed;
    let under_words = if retries { STACK_GAP + RowButton::METRICS.height() } else { 0. };
    let message_lines = ((box_height - MESSAGE_INSET * 2. - under_words) / LINE_HEIGHT).max(1.) as usize;

    let states = div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        // A video's play button lies where they would.
        .when(loading && !video, |states| {
            states.child(picture_spinner(cx)).when_some(fraction, |states, fraction| {
                states.child(
                    div()
                        .mt(px(STACK_GAP))
                        .h(px(LINE_HEIGHT))
                        .text_size(TextSize::Xs)
                        .font_features(crate::ui::tabular_numbers())
                        .text_color(c.muted_foreground)
                        .child(format!("{}%", (fraction * 100.) as u32)),
                )
            })
        })
        .when_some(failure, |states, failure| {
            states
                .child(
                    div()
                        .max_w_full()
                        .px(px(MESSAGE_INSET))
                        .line_height(px(LINE_HEIGHT))
                        .text_center()
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_foreground)
                        .line_clamp(message_lines)
                        .child(failure.words()),
                )
                .when(retries, |states| {
                    states.child(
                        div().mt(px(STACK_GAP)).child(
                            RowButton::new(
                                SharedString::from(format!("retry-{row_id}")),
                                "Try Again",
                                "Load the image again",
                            )
                            .bordered()
                            .hover(c.background_secondary_accent)
                            .on_click(move |_, _, cx| {
                                Pictures::retry(&retry_key, cx);
                                cx.refresh_windows();
                            }),
                        ),
                    )
                })
        });

    let frame = div()
        .id(SharedString::from(format!("media-{row_id}")))
        .relative()
        .w_full()
        .max_w(px(box_width))
        .aspect_ratio(box_width / box_height)
        .rounded(px(radius))
        .overflow_hidden()
        .bg(c.background_secondary)
        .border_1()
        .border_color(c.border)
        .when_some(checker, |frame, checker| frame.child(checker.board(radius - 1., c)))
        .when_some(shown, |frame, image| {
            frame.child(
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    img(ImageSource::Render(image))
                        .w(relative(drawn_width / box_width))
                        .h(relative(drawn_height / box_height))
                        .when(fills, |image| image.rounded(px(radius - 1.)))
                        .object_fit(ObjectFit::Contain),
                ),
            )
        })
        .child(states)
        .when(video, |frame| {
            frame.child(
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    ActionButton::icon(SharedString::from(format!("play-{row_id}")), "play", "Play")
                        .overlay()
                        .large()
                        .round(true)
                        .on_click(move |_, _, cx| play(cx)),
                ),
            )
        })
        .when_some(caption, |frame, caption| {
            frame.child(
                div()
                    .absolute()
                    .left(px(11.))
                    .right(px(11.))
                    .bottom(px(9.))
                    .h(px(LINE_HEIGHT))
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .child(crate::ui::middle_truncated(caption)),
            )
        })
        .when(!alt.is_empty(), |frame| frame.tooltip(crate::ui::tooltip(alt.clone())))
        .on_click(move |_, _, cx| open(cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            media_menu(&menu_store, &menu_media, video, &menu_name).show(event.position, window, cx);
        });
    let Some(at) = lit_at else { return frame.into_any_element() };
    div()
        .relative()
        .w_full()
        .max_w(px(box_width))
        .child(frame)
        .child(lit_ring(format!("media-ring-{row_id}"), at, radius, cx))
        .into_any_element()
}

/// A tile with the ring Show in Chat lit around it `at`, when it did.
fn ringed(tile: impl IntoElement, id: String, at: Option<Instant>, radius: f32, cx: &App) -> AnyElement {
    let Some(at) = at else { return tile.into_any_element() };
    div().relative().child(tile).child(lit_ring(id, at, radius, cx)).into_any_element()
}

/// The ring around a picture's box `radius` round that Show in Chat lit `at`, find-current, from
/// the box's edge outward: it grows, holds, then shrinks away.
fn lit_ring(id: String, at: Instant, radius: f32, cx: &App) -> AnyElement {
    let whole = RING_GROW + LIGHT_HOLD + LIGHT_FADE;
    let (since, left) = (at.elapsed().min(whole), whole.saturating_sub(at.elapsed()));
    div()
        .absolute()
        .border_color(colors(cx).find_current)
        .with_animation(
            SharedString::from(format!("{id}-{at:?}")),
            Animation::new(left.max(Duration::from_millis(1))),
            move |ring, delta| {
                let width = px(ring_width(since + left.mul_f32(delta)));
                ring.top(-width)
                    .left(-width)
                    .right(-width)
                    .bottom(-width)
                    .border_t(width)
                    .border_b(width)
                    .border_l(width)
                    .border_r(width)
                    .rounded(px(radius) + width)
            },
        )
        .into_any_element()
}

/// How wide the ring Show in Chat lit is `since` it lit.
fn ring_width(since: Duration) -> f32 {
    let held = RING_GROW + LIGHT_HOLD;
    let eased = if since < RING_GROW {
        ease_in_out(since.as_secs_f32() / RING_GROW.as_secs_f32())
    } else if since < held {
        1.
    } else {
        1. - ease_in_out(((since - held).as_secs_f32() / LIGHT_FADE.as_secs_f32()).min(1.))
    };
    RING_WIDTH * eased
}

pub fn image_format(path: &Path) -> ImageFormat {
    match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase().as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => ImageFormat::Png,
    }
}

/// Whether the system's player is used for a video here, or the app the system has for it.
pub fn plays_here(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    PLAYED_HERE.contains(&extension.as_str())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{LIGHT_FADE, LIGHT_HOLD, RING_GROW, RING_WIDTH, ring_width};

    #[test]
    fn the_ring_grows_holds_then_shrinks_away() {
        assert_eq!(ring_width(Duration::ZERO), 0.);
        assert!(ring_width(RING_GROW / 4) < RING_WIDTH / 2.);
        assert_eq!(ring_width(RING_GROW), RING_WIDTH);
        assert_eq!(ring_width(RING_GROW + LIGHT_HOLD - Duration::from_millis(1)), RING_WIDTH);
        assert!(ring_width(RING_GROW + LIGHT_HOLD + LIGHT_FADE / 2) > 0.);
        assert_eq!(ring_width(RING_GROW + LIGHT_HOLD + LIGHT_FADE), 0.);
    }
}
