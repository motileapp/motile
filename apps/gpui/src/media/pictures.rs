//! Images decoded off the main thread at the size they are shown, and the latest ones kept, as the
//! Mac's `Pictures` does. Each is kept under a key: the image's own name for a row, `tile:` and
//! the name for a tile, `view:` and the file for the viewer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::*;

use super::MediaFiles;
use crate::store::Store;
use crate::theme::{Colors, colors, is_dark};

/// What the decoded images may take before the least recently shown ones go.
const KEPT_BYTES: usize = 256 * 1024 * 1024;

/// Why an image isn't shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Failure {
    /// Its file couldn't be had, for the reason the core gave.
    Fetch(SharedString),
    /// Its file isn't an image this app can read.
    Decode,
}

impl Failure {
    /// What the user is told.
    pub fn words(&self) -> SharedString {
        match self {
            Self::Fetch(reason) => super::file::first_sentence(reason).into(),
            Self::Decode => "This image couldn't be shown.".into(),
        }
    }
}

#[derive(Clone)]
pub enum Picture {
    Loading,
    Ready(Shown),
    Failed(Failure),
}

/// A decoded image and its size in pixels.
#[derive(Clone)]
pub struct Shown {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
    /// How light what it draws is on average, weighed by how opaque it is: `None` when it is opaque
    /// enough to show without a checkerboard.
    pub ink: Option<f32>,
    /// An SVG's size in points as it asks to be drawn, which is its actual size in the viewer.
    pub svg_size: Option<Size<f32>>,
}

impl Shown {
    /// The checkerboard that lies behind it: the dark one under what draws in light colours, the
    /// light one under anything else.
    pub fn checker(&self, c: &Colors) -> Checker {
        let Some(ink) = self.ink else { return Checker::Light };
        let (dark, light) = (Checker::Dark.luminance(c), Checker::Light.luminance(c));
        if contrast(ink, dark) > contrast(ink, light) { Checker::Dark } else { Checker::Light }
    }
}

/// What a picture's see-through parts show, as image editors do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Checker {
    Light,
    Dark,
}

impl Checker {
    /// How large a square is on screen.
    const SQUARE: f32 = 8.;
    /// How tall the strips a square is cut into where a rounded corner clips it are.
    const STRIP: f32 = 0.5;

    pub fn colors(self, c: &Colors) -> (Hsla, Hsla) {
        match self {
            Checker::Light => (c.checker_light, c.checker_light_alternate),
            Checker::Dark => (c.checker_dark, c.checker_dark_alternate),
        }
    }

    /// The line around a picture that lies on it.
    pub fn frame(self, c: &Colors) -> Hsla {
        match self {
            Checker::Light => c.checker_light_frame,
            Checker::Dark => c.checker_dark_frame,
        }
    }

    /// How light it is on average.
    fn luminance(self, c: &Colors) -> f32 {
        let (one, other) = self.colors(c);
        (luminance(one) + luminance(other)) / 2.
    }

    /// The checkerboard over `bounds`, rounded by `radius`, as an element that fills its parent.
    pub fn board(self, radius: f32, c: &Colors) -> impl IntoElement {
        let colors = self.colors(c);
        canvas(|_, _, _| {}, move |bounds, _, window, _| paint_board(bounds, radius, colors, window))
            .absolute()
            .inset_0()
    }
}

impl Checker {
    /// The checkerboard over all of its parent, from its top left corner, drawn as one image.
    pub fn viewer_board(self, c: &Colors) -> impl IntoElement {
        let colors = self.colors(c);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let scale = window.scale_factor();
                let Some(image) = board_image(self, colors, bounds.size, scale, window, cx) else { return };
                let drawn = image.size(0);
                let drawn = size(px(i32::from(drawn.width) as f32 / scale), px(i32::from(drawn.height) as f32 / scale));
                let _ =
                    window.paint_image(bounds, Bounds::new(bounds.origin, drawn), Corners::default(), image, 0, false);
            },
        )
        .absolute()
        .inset_0()
    }
}

/// The viewer's checkerboard as an image, drawn again only when the board changes or the viewer
/// outgrows it.
#[derive(Default)]
struct ViewerBoard(Option<(Checker, u32, Arc<RenderImage>)>);

impl Global for ViewerBoard {}

/// What the board image's sides are rounded up to, in pixels, so that a window resized a little
/// doesn't draw it again.
const BOARD_STEP: u32 = 512;

fn board_image(
    checker: Checker,
    (one, other): (Hsla, Hsla),
    room: Size<Pixels>,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let side = (Checker::SQUARE * scale).round().max(1.) as u32;
    let needed = |length: Pixels| ((f32::from(length) * scale).ceil().max(1.) as u32).div_ceil(BOARD_STEP) * BOARD_STEP;
    let (width, height) = (needed(room.width), needed(room.height));
    if let Some((kept, kept_side, image)) = &cx.default_global::<ViewerBoard>().0 {
        let drawn = image.size(0);
        let covers = i32::from(drawn.width) as u32 >= width && i32::from(drawn.height) as u32 >= height;
        if *kept == checker && *kept_side == side && covers {
            return Some(image.clone());
        }
    }
    let bgra = |color: Hsla| {
        let color = Rgba::from(color);
        let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
        [byte(color.b), byte(color.g), byte(color.r), byte(color.a)]
    };
    let (one, other) = (bgra(one), bgra(other));
    let row = |first: u32| -> Vec<u8> {
        (0..width).flat_map(|x| if (x / side + first).is_multiple_of(2) { one } else { other }).collect()
    };
    let rows = [row(0), row(1)];
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        pixels.extend_from_slice(&rows[(y / side % 2) as usize]);
    }
    let pixels = image::RgbaImage::from_raw(width, height, pixels)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    let old = cx.default_global::<ViewerBoard>().0.replace((checker, side, image.clone()));
    if let Some((_, _, old)) = old {
        cx.drop_image(old, Some(window));
    }
    Some(image)
}

/// Calls `paint` with each square of the board over `bounds` that can be seen, from its top left
/// corner, and whether it is of the second colour.
fn for_visible_squares(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    mut paint: impl FnMut(Bounds<Pixels>, bool, &mut Window),
) {
    let visible = bounds.intersect(&window.content_mask().bounds);
    if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
        return;
    }
    let side = Checker::SQUARE;
    let (left, top) = (f32::from(bounds.left()), f32::from(bounds.top()));
    let squares = |from: Pixels, to: Pixels, start: f32| {
        ((f32::from(from) - start) / side).floor() as i64..((f32::from(to) - start) / side).ceil() as i64
    };
    for row in squares(visible.top(), visible.bottom(), top) {
        for column in squares(visible.left(), visible.right(), left) {
            let square = Bounds::new(
                point(px(left + column as f32 * side), px(top + row as f32 * side)),
                size(px(side), px(side)),
            )
            .intersect(&bounds);
            paint(square, (row + column).rem_euclid(2) == 1, window);
        }
    }
}

/// Fills the bounds with the first colour and lays squares of the second over it, from the top
/// left corner, only where they can be seen and inside the rounded corners.
fn paint_board(bounds: Bounds<Pixels>, radius: f32, (one, other): (Hsla, Hsla), window: &mut Window) {
    window.paint_quad(fill(bounds, one).corner_radii(px(radius)));
    for_visible_squares(bounds, window, |square, alternate, window| {
        if alternate {
            paint_rounded_square(square, bounds, radius, other, window);
        }
    });
}

/// Paints the square, cut into strips where one of the bounds' rounded corners clips it.
fn paint_rounded_square(square: Bounds<Pixels>, bounds: Bounds<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
    let (top, bottom) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
    let (square_left, square_right) = (f32::from(square.left()), f32::from(square.right()));
    let (square_top, square_bottom) = (f32::from(square.top()), f32::from(square.bottom()));
    let beside_corner = square_left < left + radius || square_right > right - radius;
    let at_corner = beside_corner && (square_top < top + radius || square_bottom > bottom - radius);
    if !at_corner {
        return window.paint_quad(fill(square, color));
    }
    let mut y = square_top;
    while y < square_bottom {
        let height = Checker::STRIP.min(square_bottom - y);
        let middle = y + height / 2.;
        let into = (top + radius - middle).max(middle - (bottom - radius)).max(0.);
        let inset = radius - (radius * radius - into * into).max(0.).sqrt();
        let (from, to) = (square_left.max(left + inset), square_right.min(right - inset));
        if from < to {
            window.paint_quad(fill(Bounds::new(point(px(from), px(y)), size(px(to - from), px(height))), color));
        }
        y += height;
    }
}

/// An SVG is kept for the appearance it was drawn in, since its `currentColor` is the text's.
fn keyed(key: &str, cx: &App) -> String {
    if !key.to_ascii_lowercase().ends_with(".svg") {
        return key.to_string();
    }
    format!("{key}#{}", if is_dark(cx) { "dark" } else { "light" })
}

/// The text's colour as `#rrggbb`, which an SVG's `currentColor` is drawn in.
fn ink_color(cx: &App) -> String {
    let color = Rgba::from(colors(cx).foreground);
    let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b))
}

struct Kept {
    shown: Shown,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
pub struct Pictures {
    kept: HashMap<String, Kept>,
    loading: HashMap<String, u64>,
    failed: HashMap<String, Failure>,
    bytes: usize,
    clock: u64,
}

impl Global for Pictures {}

impl Pictures {
    /// The image of the file named `media`, kept under `key` and no larger than `max_pixels` on a
    /// side. It is fetched and decoded the first time it is asked for, and the windows are drawn
    /// again once it is there.
    pub fn load(store: &Entity<Store>, key: &str, media: &str, max_pixels: u32, cx: &mut App) -> Picture {
        if let Some(known) = Self::known(key, cx) {
            return known;
        }
        let key = keyed(key, cx);
        let generation = Self::start(&key, cx);
        MediaFiles::fetch(store, media, cx, move |result, cx| match result {
            Ok(file) => Self::decode(key, generation, file, max_pixels, cx),
            Err(error) => Self::finish(&key, generation, Err(Failure::Fetch(error.into())), cx),
        });
        Picture::Loading
    }

    /// The image of a file on this device, kept under `key`.
    pub fn load_file(key: &str, file: &Path, max_pixels: u32, cx: &mut App) -> Picture {
        if let Some(known) = Self::known(key, cx) {
            return known;
        }
        let key = keyed(key, cx);
        let generation = Self::start(&key, cx);
        Self::decode(key, generation, file.to_path_buf(), max_pixels, cx);
        Picture::Loading
    }

    /// The image at a web address, kept under `key`: fetched once into `file`, then read as a file
    /// on this device is.
    pub fn load_web(key: &str, url: &str, file: &Path, max_pixels: u32, cx: &mut App) -> Picture {
        if let Some(known) = Self::known(key, cx) {
            return known;
        }
        let key = keyed(key, cx);
        let generation = Self::start(&key, cx);
        let (url, file, color) = (url.to_string(), file.to_path_buf(), ink_color(cx));
        let svg = cx.svg_renderer();
        let reading = cx.background_executor().spawn(async move {
            let fetched = file.exists() || download(&url, &file);
            fetched.then(|| read(&file, max_pixels, &svg, &color)).flatten()
        });
        cx.spawn(async move |cx| {
            let read = reading.await;
            cx.update(|cx| Self::finish(&key, generation, read.ok_or(Failure::Decode), cx));
        })
        .detach();
        Picture::Loading
    }

    /// The first frame of a video on this device, kept under `key`.
    pub fn load_video_file(key: &str, file: &Path, max_pixels: u32, cx: &mut App) -> Picture {
        if let Some(known) = Self::known(key, cx) {
            return known;
        }
        let generation = Self::start(key, cx);
        let (key, file) = (key.to_string(), file.to_path_buf());
        let reading = cx.background_executor().spawn(async move {
            let frame = super::poster::first_frame(&file, max_pixels).await?;
            Some(shown(frame))
        });
        cx.spawn(async move |cx| {
            let read = reading.await;
            cx.update(|cx| Self::finish(&key, generation, read.ok_or(Failure::Decode), cx));
        })
        .detach();
        Picture::Loading
    }

    /// Forgets that the image failed, so that the next `load` tries again.
    pub fn retry(key: &str, cx: &mut App) {
        let key = keyed(key, cx);
        cx.default_global::<Pictures>().failed.remove(&key);
    }

    /// Forgets the images whose files couldn't be had, as a server that connected may have them.
    pub fn retry_unfetched(cx: &mut App) {
        cx.default_global::<Pictures>().failed.retain(|_, failure| !matches!(failure, Failure::Fetch(_)));
    }

    /// The image kept under `key`, or its failure or its load under way, without starting one.
    pub fn known(key: &str, cx: &mut App) -> Option<Picture> {
        let key = keyed(key, cx);
        let key = key.as_str();
        let pictures = cx.default_global::<Pictures>();
        pictures.clock += 1;
        let clock = pictures.clock;
        if let Some(kept) = pictures.kept.get_mut(key) {
            kept.used = clock;
            return Some(Picture::Ready(kept.shown.clone()));
        }
        if let Some(failure) = pictures.failed.get(key) {
            return Some(Picture::Failed(failure.clone()));
        }
        pictures.loading.contains_key(key).then_some(Picture::Loading)
    }

    /// The largest picture of the file named `media` kept for a row, a tile or a square of the Media
    /// tab.
    pub fn largest_known(media: &str, cx: &mut App) -> Option<Shown> {
        let media = keyed(media, cx);
        let of_media = |key: &str| key == media || (key.ends_with(&format!(":{media}")) && !key.starts_with("view:"));
        let pictures = cx.default_global::<Pictures>();
        pictures
            .kept
            .iter()
            .filter(|(key, _)| of_media(key))
            .map(|(_, kept)| &kept.shown)
            .max_by_key(|shown| shown.width)
            .cloned()
    }

    fn start(key: &str, cx: &mut App) -> u64 {
        let pictures = cx.default_global::<Pictures>();
        pictures.clock += 1;
        pictures.loading.insert(key.to_string(), pictures.clock);
        pictures.clock
    }

    fn decode(key: String, generation: u64, file: PathBuf, max_pixels: u32, cx: &mut App) {
        let (svg, color) = (cx.svg_renderer(), ink_color(cx));
        let decoding = cx.background_executor().spawn(async move { read(&file, max_pixels, &svg, &color) });
        cx.spawn(async move |cx| {
            let decoded = decoding.await;
            cx.update(|cx| Self::finish(&key, generation, decoded.ok_or(Failure::Decode), cx));
        })
        .detach();
    }

    fn finish(key: &str, generation: u64, result: Result<Shown, Failure>, cx: &mut App) {
        let pictures = cx.default_global::<Pictures>();
        if pictures.loading.get(key) != Some(&generation) {
            return;
        }
        pictures.loading.remove(key);
        let dropped = match result {
            Ok(shown) => pictures.keep(key, shown),
            Err(failure) => {
                pictures.failed.insert(key.to_string(), failure);
                Vec::new()
            }
        };
        for image in dropped {
            cx.drop_image(image, None);
        }
        cx.refresh_windows();
    }

    /// Keeps the image, and hands back the ones let go to make room for it.
    fn keep(&mut self, key: &str, shown: Shown) -> Vec<Arc<RenderImage>> {
        let bytes = shown.width as usize * shown.height as usize * 4;
        self.clock += 1;
        self.bytes += bytes;
        if let Some(old) = self.kept.insert(key.to_string(), Kept { shown, bytes, used: self.clock }) {
            self.bytes -= old.bytes;
        }
        let mut dropped = Vec::new();
        while self.bytes > KEPT_BYTES && self.kept.len() > 1 {
            let Some(oldest) = self.kept.iter().min_by_key(|(_, kept)| kept.used).map(|(key, _)| key.clone()) else {
                break;
            };
            let Some(kept) = self.kept.remove(&oldest) else { break };
            self.bytes -= kept.bytes;
            dropped.push(kept.shown.image);
        }
        dropped
    }
}

/// How large an SVG is drawn at most, on its longer side.
const SVG_MAX_PIXELS: u32 = 4096;

/// The image of the file, no larger than `max_pixels` on a side; an SVG drawn that large, with its
/// `currentColor` in `color`.
fn read(file: &Path, max_pixels: u32, svg: &SvgRenderer, color: &str) -> Option<Shown> {
    let mut shown = read_image(file, max_pixels, svg, color)?;
    shown.ink = ink(&shown.image);
    Some(shown)
}

fn read_image(file: &Path, max_pixels: u32, svg: &SvgRenderer, color: &str) -> Option<Shown> {
    let is_svg = file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    if !is_svg {
        return decode(file, max_pixels);
    }
    let bytes = inked(&std::fs::read(file).ok()?, color);
    let parsed = svg.parse_svg(&bytes).ok()?;
    let svg_size = usvg::Tree::from_data(&bytes, &usvg::Options::default())
        .ok()
        .map(|tree| size(tree.size().width(), tree.size().height()));
    let side = max_pixels.min(SVG_MAX_PIXELS) as i32;
    let draw = |width: i32| {
        let image =
            svg.render_parsed(&parsed, SvgSize::Size(size(DevicePixels(width.max(1)), DevicePixels(0)))).ok()?;
        let drawn = image.size(0);
        Some((image, i32::from(drawn.width), i32::from(drawn.height)))
    };
    let (mut image, mut width, mut height) = draw(side)?;
    if height > side {
        (image, width, height) = draw(side * width / height)?;
    }
    Some(Shown { image, width: width as u32, height: height as u32, ink: None, svg_size })
}

/// The SVG with its `currentColor` in `color`, as a web page gives it the text's colour, unless its
/// root says a colour of its own.
pub fn inked(svg: &[u8], color: &str) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(svg) else { return svg.to_vec() };
    let Some(root) = text.find("<svg").map(|start| start + 4) else { return svg.to_vec() };
    let tag = &text[root..text[root..].find('>').map_or(text.len(), |end| root + end)];
    let has_color = tag
        .match_indices("color")
        .any(|(at, _)| tag[..at].ends_with(char::is_whitespace) && tag[at + 5..].trim_start().starts_with('='));
    if has_color {
        return svg.to_vec();
    }
    format!("{} color=\"{color}\"{}", &text[..root], &text[root..]).into_bytes()
}

/// How opaque a picture is on average, at least, for it to lie on the viewer's usual backdrop
/// instead of a checkerboard: one seen through only at its rounded corners or a thin edge still
/// shows where it ends.
const OPAQUE_ENOUGH: f32 = 0.9;

/// How light what the picture draws is on average, weighed by how opaque it is, from a grid of
/// its pixels: `None` when it is `OPAQUE_ENOUGH` to show without a checkerboard.
fn ink(image: &RenderImage) -> Option<f32> {
    const GRID: usize = 64;
    let bytes = image.as_bytes(0)?;
    let drawn = image.size(0);
    let (width, height) = (i32::from(drawn.width) as usize, i32::from(drawn.height) as usize);
    if width == 0 || height == 0 || bytes.len() < width * height * 4 {
        return None;
    }
    let (mut sum, mut weight, mut opacity) = (0f32, 0f32, 0f32);
    for row in 0..GRID.min(height) {
        for column in 0..GRID.min(width) {
            let (x, y) = (column * width / GRID.min(width), row * height / GRID.min(height));
            let pixel = &bytes[(y * width + x) * 4..][..4];
            let alpha = f32::from(pixel[3]) / 255.;
            opacity += alpha;
            if alpha <= 0.02 {
                continue;
            }
            let channel = |index: usize| f32::from(pixel[index]) / 255.;
            sum += relative_luminance(channel(2), channel(1), channel(0)) * alpha;
            weight += alpha;
        }
    }
    let samples = (GRID.min(width) * GRID.min(height)) as f32;
    (opacity / samples < OPAQUE_ENOUGH && weight > 0.).then_some(sum / weight)
}

fn relative_luminance(red: f32, green: f32, blue: f32) -> f32 {
    let linear = |value: f32| if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
}

fn luminance(color: Hsla) -> f32 {
    let color = Rgba::from(color);
    relative_luminance(color.r, color.g, color.b)
}

/// WCAG's contrast ratio between two relative luminances.
fn contrast(one: f32, other: f32) -> f32 {
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// Reads the image, no larger than `max_pixels` on a side, the right way round, in the BGRA GPUI
/// draws. The system's ImageIO reads it, as it does for the Mac app: every format it knows, HEIC
/// and AVIF among them, with the colours of the profile it carries.
#[cfg(target_os = "macos")]
fn decode(file: &Path, max_pixels: u32) -> Option<Shown> {
    let mut pixels = image_io::thumbnail(file, max_pixels)?;
    // GPUI takes colours whose alpha isn't multiplied in.
    for pixel in pixels.pixels_mut().filter(|pixel| pixel.0[3] > 0 && pixel.0[3] < 255) {
        let alpha = u32::from(pixel.0[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    Some(shown(pixels))
}

/// The image re-encoded as a PNG, as the Mac app turns a pasted TIFF into one: by ImageIO, with
/// its colour profile and resolution.
#[cfg(target_os = "macos")]
pub fn png(data: &[u8]) -> Option<Vec<u8>> {
    image_io::png(data)
}

#[cfg(not(target_os = "macos"))]
pub fn png(data: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(data).ok()?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

#[cfg(target_os = "macos")]
mod image_io {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::NonNull;

    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::{CFURL, CFURLRef};
    use objc2_core_foundation::CFRetained;
    use objc2_core_graphics::CGImage;

    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageSourceCreateWithURL(url: CFURLRef, options: CFDictionaryRef) -> *const c_void;
        fn CGImageSourceCreateThumbnailAtIndex(
            source: *const c_void,
            index: usize,
            options: CFDictionaryRef,
        ) -> *mut CGImage;
        static kCGImageSourceCreateThumbnailFromImageAlways: CFStringRef;
        static kCGImageSourceCreateThumbnailWithTransform: CFStringRef;
        static kCGImageSourceShouldCacheImmediately: CFStringRef;
        static kCGImageSourceThumbnailMaxPixelSize: CFStringRef;
        fn CGImageSourceCreateWithData(data: CFDataRef, options: CFDictionaryRef) -> *const c_void;
        fn CGImageDestinationCreateWithData(
            data: *const c_void,
            kind: CFStringRef,
            count: usize,
            options: CFDictionaryRef,
        ) -> *const c_void;
        fn CGImageDestinationAddImageFromSource(
            destination: *const c_void,
            source: *const c_void,
            index: usize,
            properties: CFDictionaryRef,
        );
        fn CGImageDestinationFinalize(destination: *const c_void) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
        fn CFDataCreateMutable(allocator: *const c_void, capacity: isize) -> *const c_void;
        fn CFDataGetLength(data: *const c_void) -> isize;
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    }

    /// The first image of `data`, written as a PNG.
    pub fn png(data: &[u8]) -> Option<Vec<u8>> {
        let data = CFData::from_buffer(data);
        let source = unsafe { CGImageSourceCreateWithData(data.as_concrete_TypeRef(), std::ptr::null()) };
        if source.is_null() {
            return None;
        }
        let png = unsafe { CFDataCreateMutable(std::ptr::null(), 0) };
        let kind = CFString::from_static_string("public.png");
        let destination =
            unsafe { CGImageDestinationCreateWithData(png, kind.as_concrete_TypeRef(), 1, std::ptr::null()) };
        let written = !destination.is_null()
            && unsafe {
                CGImageDestinationAddImageFromSource(destination, source, 0, std::ptr::null());
                CGImageDestinationFinalize(destination)
            };
        let bytes = written.then(|| unsafe {
            std::slice::from_raw_parts(CFDataGetBytePtr(png), CFDataGetLength(png) as usize).to_vec()
        });
        unsafe {
            if !destination.is_null() {
                CFRelease(destination);
            }
            CFRelease(png);
            CFRelease(source);
        }
        bytes
    }

    /// The image of the file, no larger than `max_pixels` on a side and turned the way it says.
    pub fn thumbnail(file: &Path, max_pixels: u32) -> Option<image::RgbaImage> {
        let url = CFURL::from_path(file, false)?;
        let key = |key: CFStringRef| unsafe { CFString::wrap_under_get_rule(key) };
        let yes = CFBoolean::true_value().as_CFType();
        let options: CFDictionary<CFString, CFType> = unsafe {
            CFDictionary::from_CFType_pairs(&[
                (key(kCGImageSourceCreateThumbnailFromImageAlways), yes.clone()),
                (key(kCGImageSourceCreateThumbnailWithTransform), yes.clone()),
                (key(kCGImageSourceShouldCacheImmediately), yes),
                (key(kCGImageSourceThumbnailMaxPixelSize), CFNumber::from(i64::from(max_pixels)).as_CFType()),
            ])
        };
        let source = unsafe { CGImageSourceCreateWithURL(url.as_concrete_TypeRef(), std::ptr::null()) };
        if source.is_null() {
            return None;
        }
        let image = unsafe { CGImageSourceCreateThumbnailAtIndex(source, 0, options.as_concrete_TypeRef()) };
        unsafe { CFRelease(source) };
        let image = unsafe { CFRetained::from_raw(NonNull::new(image)?) };
        super::super::poster::pixels(&image)
    }
}

#[cfg(not(target_os = "macos"))]
fn decode(file: &Path, max_pixels: u32) -> Option<Shown> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(file).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let image = if image.width().max(image.height()) > max_pixels {
        image.resize(max_pixels, max_pixels, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    Some(shown(image.into_rgba8()))
}

/// The pixels in the BGRA GPUI draws.
fn shown(mut pixels: image::RgbaImage) -> Shown {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let (width, height) = pixels.dimensions();
    let frame = image::Frame::new(pixels);
    Shown { image: Arc::new(RenderImage::new(vec![frame])), width, height, ink: None, svg_size: None }
}

/// Fetches the file at `url` into `file`. Whether it did.
pub fn download(url: &str, file: &std::path::Path) -> bool {
    motile_protocol::tls::install();
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return false };
    let bytes = runtime.block_on(async {
        let client =
            reqwest::Client::builder().user_agent("Motile").timeout(std::time::Duration::from_secs(20)).build().ok()?;
        let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
        response.bytes().await.ok()
    });
    let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) else { return false };
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    std::fs::write(file, bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::SvgRenderer;

    use super::{Checker, Failure, SVG_MAX_PIXELS, Shown, inked, read};
    use crate::theme::{DARK, LIGHT};

    fn read_svg(svg: &str, color: &str) -> Shown {
        let file = std::env::temp_dir().join(format!("motile-picture-{}.svg", uuid::Uuid::new_v4()));
        std::fs::write(&file, svg).unwrap();
        let shown = read(&file, 64, &SvgRenderer::new(Arc::new(())), color);
        let _ = std::fs::remove_file(&file);
        shown.expect("the SVG is drawn")
    }

    #[test]
    fn a_picture_that_cannot_be_had_says_why_in_one_sentence() {
        let away = "This is still on studio, which can't be reached. Try again when studio is online.";
        assert_eq!(Failure::Fetch(away.into()).words(), "This is still on studio, which can't be reached.");
        assert_eq!(Failure::Fetch("Only “studio” had this.".into()).words(), "Only “studio” had this.");
        assert_eq!(Failure::Decode.words(), "This image couldn't be shown.");
    }

    #[test]
    fn an_svg_keeps_the_size_it_asks_for_however_large_it_is_drawn() {
        let icon =
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="12"/></svg>"#;
        let sized = r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="150" viewBox="0 0 2 1"/>"#;
        let size = |svg: &str| read_svg(svg, "#000000").svg_size.map(|size| (size.width, size.height));
        assert_eq!(size(icon), Some((24., 24.)));
        assert_eq!(size(sized), Some((300., 150.)));
    }

    #[test]
    fn current_color_is_the_text_colour_unless_the_svg_sets_one() {
        let plain = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="1" fill="currentColor"/></svg>"#;
        let red = plain.replace("<svg ", r#"<svg color="red" "#);
        assert!(
            String::from_utf8(inked(plain.as_bytes(), "#d0d2d9"))
                .unwrap()
                .starts_with(r##"<svg color="#d0d2d9" xmlns"##)
        );
        assert_eq!(inked(red.as_bytes(), "#d0d2d9"), red.as_bytes());
        let top_left = |shown: &Shown| shown.image.as_bytes(0).unwrap()[..4].to_vec();
        assert_eq!(top_left(&read_svg(plain, "#ffffff")), [255, 255, 255, 255]);
        assert_eq!(top_left(&read_svg(&red, "#ffffff")), [0, 0, 255, 255]);
    }

    #[test]
    fn light_ink_seen_through_lies_on_the_dark_checkerboard_and_anything_else_on_the_light_one() {
        let half = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="1" fill="currentColor"/></svg>"#;
        let opaque = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2" fill="white"/></svg>"#;
        for colors in [&*DARK, &*LIGHT] {
            assert_eq!(read_svg(half, "#ffffff").checker(colors), Checker::Dark);
            assert_eq!(read_svg(half, "#d0d2d9").checker(colors), Checker::Dark);
            assert_eq!(read_svg(half, "#000000").checker(colors), Checker::Light);
            assert_eq!(read_svg(half, "#22242b").checker(colors), Checker::Light);
            assert_eq!(read_svg(opaque, "#000000").checker(colors), Checker::Light);
        }
    }

    #[test]
    fn a_picture_seen_through_only_at_its_edges_lies_on_no_checkerboard() {
        let rounded = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect width="100" height="100" rx="8" fill="black"/></svg>"#;
        let tenth = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect y="12" width="100" height="88" fill="black"/></svg>"#;
        assert_eq!(read_svg(rounded, "#ffffff").ink, None);
        assert!(read_svg(tenth, "#ffffff").ink.is_some());
    }

    fn drawn(svg: &str, max_pixels: u32) -> (u32, u32) {
        let file = std::env::temp_dir().join(format!("motile-picture-{}.svg", uuid::Uuid::new_v4()));
        std::fs::write(&file, svg).unwrap();
        let shown = read(&file, max_pixels, &SvgRenderer::new(Arc::new(())), "#000000");
        let _ = std::fs::remove_file(&file);
        let shown = shown.expect("the SVG is drawn");
        (shown.width, shown.height)
    }

    #[test]
    fn an_svg_is_drawn_as_large_as_asked_in_its_own_shape() {
        let wide =
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32"/></svg>"#;
        let tall =
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 400"><rect width="200" height="400"/></svg>"#;
        assert_eq!(drawn(wide, 192), (192, 96));
        assert_eq!(drawn(tall, 192), (96, 192));
        assert_eq!(drawn(tall, 100_000), (SVG_MAX_PIXELS / 2, SVG_MAX_PIXELS));
    }
}
