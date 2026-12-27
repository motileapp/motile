//! The C functions the clients call. Everything crossing the boundary is JSON text: commands go in
//! through `motile_send`, events come out through the callback given to `motile_start`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::{Arc, OnceLock};

use tokio::runtime::Runtime;

use crate::api::{Config, Envelope, Event};
use crate::core::{self, Handle};
use crate::render::openui::{canvas, map, web};

/// Called on a background thread with one event as NUL-terminated JSON, the thread it belongs to,
/// null for none, and the command it answers, 0 for none, so that a client can choose where to decode
/// it without reading it. The texts are only valid during the call.
pub type EventCallback =
    extern "C" fn(event_json: *const c_char, thread_id: *const c_char, answers: u64, context: *mut c_void);

struct Running {
    _runtime: Runtime,
    handle: Handle,
}

static RUNNING: OnceLock<Running> = OnceLock::new();

/// The client's context pointer, which it promises is safe to hand to any thread.
struct Context(*mut c_void);
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

fn text(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(pointer) }.to_str().ok().map(String::from)
}

/// Starts the core. `config_json` is an `api::Config`. Returns false if it couldn't start;
/// calling it again once started does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn motile_start(config_json: *const c_char, callback: EventCallback, context: *mut c_void) -> bool {
    if RUNNING.get().is_some() {
        return true;
    }
    let Some(config) = text(config_json).and_then(|json| serde_json::from_str::<Config>(&json).ok()) else {
        return false;
    };
    crate::log::init(&config.data_dir);
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build() else {
        return false;
    };

    let context = Context(context);
    let sink = Arc::new(move |event: Event| {
        let context = &context;
        let Ok(json) = serde_json::to_string(&event) else { return };
        let Ok(json) = CString::new(json) else { return };
        let thread_id = event.thread_id().and_then(|thread_id| CString::new(thread_id).ok());
        let thread_id = thread_id.as_ref().map_or(std::ptr::null(), |thread_id| thread_id.as_ptr());
        callback(json.as_ptr(), thread_id, event.answers().unwrap_or(0), context.0);
    });
    let started = {
        let _guard = runtime.enter();
        core::start(config, sink)
    };
    match started {
        Ok(handle) => RUNNING.set(Running { _runtime: runtime, handle }).is_ok(),
        Err(error) => {
            tracing::error!("the core couldn't start: {error:#}");
            false
        }
    }
}

/// Called on a background thread with each frame of a watched screen: its `screen_id` as
/// NUL-terminated text, an H.264 access unit in Annex B form, its time in microseconds and whether
/// it is a keyframe. The pointers are only valid during the call.
pub type ScreenFrameCallback = extern "C" fn(
    screen_id: *const c_char,
    data: *const u8,
    length: usize,
    timestamp_us: u64,
    keyframe: bool,
    context: *mut c_void,
);

/// Where the frames of watched screens go, from now on.
#[unsafe(no_mangle)]
pub extern "C" fn motile_screen_frames(callback: ScreenFrameCallback, context: *mut c_void) {
    let context = Context(context);
    crate::screen::set_frame_sink(Arc::new(move |screen_id, frame| {
        let context = &context;
        let Ok(screen_id) = CString::new(screen_id) else { return };
        let data = &frame.data;
        callback(screen_id.as_ptr(), data.as_ptr(), data.len(), frame.timestamp_us, frame.keyframe, context.0);
    }));
}

/// Sends one command: an `api::Envelope` as JSON. The answer arrives as a `reply` event.
#[unsafe(no_mangle)]
pub extern "C" fn motile_send(command_json: *const c_char) {
    let Some(running) = RUNNING.get() else { return };
    let Some(json) = text(command_json) else { return };
    match serde_json::from_str::<Envelope>(&json) {
        Ok(envelope) => running.handle.send(envelope.id, envelope.command),
        Err(error) => tracing::warn!("ignored a malformed command: {error}"),
    }
}

/// Writes a line to the client's log, for what the client itself notices.
#[unsafe(no_mangle)]
pub extern "C" fn motile_log(line_utf8: *const c_char) {
    let Some(line) = text(line_utf8) else { return };
    tracing::warn!("{line}");
}

/// Lays out a canvas component (Chart, Svg, Math, Celebration, Flashcard) at a width: a
/// `canvas::Canvas` as JSON in, its `canvas::Scene` as JSON out. Synchronous and safe on any thread,
/// for a client measuring rows. The answer is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_ui_layout(input_json: *const c_char) -> *mut c_char {
    let scene = canvas::layout_json(&text(input_json).unwrap_or_default());
    CString::new(scene).unwrap_or_default().into_raw()
}

/// Answers the map's camera maths (`map::map_json`) for the clients whose engines are MapLibre's:
/// JSON in, JSON out, on any thread. The answer is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_ui_map(input_json: *const c_char) -> *mut c_char {
    let answer = map::map_json(&text(input_json).unwrap_or_default());
    CString::new(answer).unwrap_or_default().into_raw()
}

/// Builds the page an HtmlView or a YouTube shows in a web view: a `web::PageRequest` as JSON in,
/// its `web::Page` as JSON out. Synchronous and safe on any thread. The answer is the caller's to
/// free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_ui_page(input_json: *const c_char) -> *mut c_char {
    let page = web::page_json(&text(input_json).unwrap_or_default());
    CString::new(page).unwrap_or_default().into_raw()
}

/// Which rows of the composer's model picker a search finds (`model_search::matching_json`): JSON
/// in, JSON out, on any thread. The answer is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_model_search(input_json: *const c_char) -> *mut c_char {
    let found = crate::model_search::matching_json(&text(input_json).unwrap_or_default());
    CString::new(found).unwrap_or_default().into_raw()
}

/// Whether a message of `text` is shown cut, for the copy shown while it travels. On any thread.
#[unsafe(no_mangle)]
pub extern "C" fn motile_collapses(text_utf8: *const c_char) -> bool {
    crate::render::rows::collapses(&text(text_utf8).unwrap_or_default(), &[])
}

/// Whether the composer has a menu for the word that ends `before_cursor`. On any thread.
#[unsafe(no_mangle)]
pub extern "C" fn motile_opens_menu(before_cursor_utf8: *const c_char) -> bool {
    crate::skills::opens_menu(&text(before_cursor_utf8).unwrap_or_default())
}

/// The last part of a server's path, `x` of `/a/x` and of `C:\\a\\x`, on any thread. The answer
/// is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_path_name(path_utf8: *const c_char) -> *mut c_char {
    let path = text(path_utf8).unwrap_or_default();
    CString::new(motile_protocol::paths::file_name(&path)).unwrap_or_default().into_raw()
}

/// The folder a server's path is in, empty at a root, on any thread. The answer is the caller's to
/// free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_path_parent(path_utf8: *const c_char) -> *mut c_char {
    let path = text(path_utf8).unwrap_or_default();
    CString::new(motile_protocol::paths::parent(&path).unwrap_or_default()).unwrap_or_default().into_raw()
}

/// What a snooze menu offers, what a written time may mean and when a snooze ends
/// (`snooze::snooze_json`): JSON in, JSON out, on any thread. The answer is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_snooze(input_json: *const c_char) -> *mut c_char {
    let answer = crate::snooze::snooze_json(&text(input_json).unwrap_or_default());
    CString::new(answer).unwrap_or_default().into_raw()
}

/// Marks up an image (`markup::markup_json`): JSON in, JSON out, on any thread; `flatten` reads
/// and writes the image, so it is asked off the main thread. The answer is the caller's to free with
/// `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_markup(input_json: *const c_char) -> *mut c_char {
    let answer = crate::markup::markup_json(&text(input_json).unwrap_or_default());
    CString::new(answer).unwrap_or_default().into_raw()
}

/// Reads or rewrites a message's marks of its attached files (`attachment_marks::marks_json`): JSON
/// in, JSON out, on any thread. The answer is the caller's to free with `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_attachment_marks(input_json: *const c_char) -> *mut c_char {
    let answer = crate::attachment_marks::marks_json(&text(input_json).unwrap_or_default());
    CString::new(answer).unwrap_or_default().into_raw()
}

/// Drives the links canvas (`server_map::server_map_json`): JSON in, a frame as JSON out, on any
/// thread, without waiting for the core. The answer is the caller's to free with
/// `motile_free_string`.
#[unsafe(no_mangle)]
pub extern "C" fn motile_server_map(input_json: *const c_char) -> *mut c_char {
    let answer = crate::server_map::server_map_json(&text(input_json).unwrap_or_default());
    CString::new(answer).unwrap_or_default().into_raw()
}

/// Draws an SVG `side` pixels on its longer side (`svg::draw`), on any thread, as premultiplied
/// RGBA with its size in `width` and `height`; null when it can't be drawn. The pixels are the
/// caller's to free with `motile_free_pixels`.
///
/// # Safety
///
/// `data` points to `length` bytes; `width` and `height` point to writable integers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn motile_svg_draw(
    data: *const u8,
    length: usize,
    side: f32,
    width: *mut u32,
    height: *mut u32,
) -> *mut u8 {
    if data.is_null() || width.is_null() || height.is_null() {
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, length) };
    let Some((drawn_width, drawn_height, pixels)) = crate::svg::draw(bytes, side) else { return std::ptr::null_mut() };
    unsafe {
        *width = drawn_width;
        *height = drawn_height;
    }
    Box::into_raw(pixels.into_boxed_slice()).cast()
}

/// Frees pixels `motile_svg_draw` answered with.
///
/// # Safety
///
/// `pixels` is null or what `motile_svg_draw` answered, `length` bytes long, freed only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn motile_free_pixels(pixels: *mut u8, length: usize) {
    if pixels.is_null() {
        return;
    }
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pixels, length)) });
}

/// Frees a string the core gave the client.
///
/// # Safety
///
/// `string` is null or a string the core answered with, freed only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn motile_free_string(string: *mut c_char) {
    if string.is_null() {
        return;
    }
    drop(unsafe { CString::from_raw(string) });
}
