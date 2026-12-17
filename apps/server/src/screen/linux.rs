//! An X11 screen: the desktop's, or the one computer use runs the agents' apps on. It is captured
//! through MIT-SHM, or GetImage where the X server can't share memory, with the pointer drawn in,
//! and controlled through XTEST. The agents' own screen also says whether any app is open on it.
//! What is copied on it is shared with the client.

mod clipboard;

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, ensure};
use motile_protocol::screen::ScreenInput;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::{ReplyError, ReplyOrIdError};
use x11rb::protocol::xfixes::{self, GetCursorImageReply};
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, Keycode, Keysym, Window,
};
use x11rb::protocol::{shm, xtest};
use x11rb::reexports::x11rb_protocol::parse_display::parse_display;
use x11rb::reexports::x11rb_protocol::xauth::Family;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use super::{Backend, Feed, Raw, keys};
use crate::computer_use::OWN_SCREEN;

pub const NO_SCREEN: &str = "This server has no desktop to show. Turn on computer use to give it a screen of its own.";
const EVERY: Duration = Duration::from_millis(33);
/// An unchanged screen is sent again this often, so a client that asked for a keyframe or a new
/// size gets one.
const SHOWN_AGAIN: Duration = Duration::from_secs(1);
/// How often the agents' own screen is checked for an open app.
const CHECKED_EVERY: Duration = Duration::from_millis(500);
/// The points of a scroll that make one turn of a wheel's notch.
const SCROLL_STEP: f64 = 40.0;
const MAX_NOTCHES: f64 = 50.0;
const SHIFT_L: Keysym = 0xffe1;
const EVDEV_SHIFT_L: Keycode = 42 + 8;

struct X11 {
    conn: Arc<RustConnection>,
    root: Window,
    size: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    buttons: u8,
    scrolled: (f64, f64),
    held: Vec<Keycode>,
    /// Spare key codes given the keysyms of typed characters the keyboard has no key for, oldest
    /// first.
    bound: Vec<Keycode>,
    keysyms_per_keycode: u8,
    clipboard: Option<clipboard::Clipboard>,
}

pub fn start(variables: Vec<(String, String)>, feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
    let value = |name: &str| variables.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let display = value("DISPLAY").context(NO_SCREEN)?;
    let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".Xauthority"));
    let authority = value("XAUTHORITY").map(PathBuf::from).or(home);
    let (conn, screen) = connect(display, authority.as_deref())?;
    let conn = Arc::new(conn);
    ensure!(
        conn.extension_information(xtest::X11_EXTENSION_NAME)?.is_some(),
        "The server's screen can't be controlled: its X server has no XTEST."
    );
    xtest::get_version(&*conn, 2, 2)?.reply()?;
    let root_screen = &conn.setup().roots[screen];
    let root = root_screen.root;
    let size = Arc::new(AtomicU32::new(pack(root_screen.width_in_pixels, root_screen.height_in_pixels)));
    let capture = Capture::new(conn.clone(), screen, value(OWN_SCREEN).is_some())?;
    let stop = Arc::new(AtomicBool::new(false));
    let clipboard = connect(display, authority.as_deref())
        .and_then(|(conn, screen)| clipboard::Clipboard::start(conn, screen, feed.clone(), stop.clone()))
        .inspect_err(|error| tracing::debug!("The screen's clipboard can't be shared: {error:#}"))
        .ok();
    let captured = (size.clone(), stop.clone());
    std::thread::Builder::new()
        .name("screen-capture".into())
        .spawn(move || capture.run(&feed, &captured.0, &captured.1))?;
    Ok(Box::new(X11 {
        conn,
        root,
        size,
        stop,
        buttons: 0,
        scrolled: (0.0, 0.0),
        held: Vec::new(),
        bound: Vec::new(),
        keysyms_per_keycode: 0,
        clipboard,
    }))
}

/// Connects to `display` with the cookie `authority` holds for it, without reading the
/// environment, which belongs to the server rather than the screen.
fn connect(display: &str, authority: Option<&Path>) -> anyhow::Result<(RustConnection, usize)> {
    let parsed = parse_display(Some(display)).with_context(|| format!("{display} isn't an X11 display."))?;
    let file = authority.and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
    let screen = usize::from(parsed.screen);
    let mut failure = None;
    for address in parsed.connect_instruction() {
        let (stream, peer) = match DefaultStream::connect(&address) {
            Ok(connected) => connected,
            Err(error) => {
                failure = Some(error);
                continue;
            }
        };
        let (name, data) = cookie(&file, &peer, parsed.display).unwrap_or_default();
        let conn = RustConnection::connect_to_stream_with_auth_info(stream, screen, name, data)
            .with_context(|| format!("The server's screen {display} refused the connection."))?;
        return Ok((conn, screen));
    }
    let failure = failure.map_or_else(|| anyhow!("no address to try"), anyhow::Error::from);
    Err(failure.context(format!("The server's screen {display} couldn't be reached.")))
}

/// The MIT-MAGIC-COOKIE-1 an Xauthority file holds for display `number` reached at `peer`, as
/// libXau finds it.
fn cookie(file: &[u8], peer: &(Family, Vec<u8>), number: u16) -> Option<(Vec<u8>, Vec<u8>)> {
    fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (length, tail) = rest.split_first_chunk::<2>()?;
        let (value, tail) = tail.split_at_checked(usize::from(u16::from_be_bytes(*length)))?;
        *rest = tail;
        Some(value)
    }
    let number = number.to_string();
    let mut rest = file;
    while let Some((family, tail)) = rest.split_first_chunk::<2>() {
        rest = tail;
        let family = Family::from(u16::from_be_bytes(*family));
        let (address, display, name, data) =
            (field(&mut rest)?, field(&mut rest)?, field(&mut rest)?, field(&mut rest)?);
        let reaches = family == Family::WILD || (family == peer.0 && address == peer.1);
        let shown = display.is_empty() || display == number.as_bytes();
        if reaches && shown && name == b"MIT-MAGIC-COOKIE-1" {
            return Some((name.to_vec(), data.to_vec()));
        }
    }
    None
}

fn pack(width: u16, height: u16) -> u32 {
    u32::from(width) << 16 | u32::from(height)
}

fn unpack(size: u32) -> (u16, u16) {
    ((size >> 16) as u16, size as u16)
}

/// How the X server lays out a pixel of the screen.
struct Format {
    lsb_first: bool,
    red: u32,
    green: u32,
    blue: u32,
}

impl Format {
    fn of(conn: &RustConnection, screen: usize) -> anyhow::Result<Self> {
        let setup = conn.setup();
        let root = &setup.roots[screen];
        let depth = root.root_depth;
        let bits = setup.pixmap_formats.iter().find(|format| format.depth == depth).map(|format| format.bits_per_pixel);
        ensure!(bits == Some(32), "The server's screen has {depth}-bit colour, which can't be shown.");
        let mut visuals = root.allowed_depths.iter().flat_map(|allowed| &allowed.visuals);
        let visual = visuals.find(|visual| visual.visual_id == root.root_visual);
        let visual = visual.context("The server's screen has no visual for its root window.")?;
        let shift = |mask: u32| Some(mask.trailing_zeros()).filter(|shift| mask >> shift == 0xff);
        let (Some(red), Some(green), Some(blue)) =
            (shift(visual.red_mask), shift(visual.green_mask), shift(visual.blue_mask))
        else {
            anyhow::bail!("The server's screen has colours that can't be shown.");
        };
        Ok(Self { lsb_first: setup.image_byte_order == ImageOrder::LSB_FIRST, red, green, blue })
    }

    /// Appends the X server's pixels to `into` as BGRA.
    fn convert(&self, source: &[u8], into: &mut Vec<u8>) {
        if self.lsb_first && (self.red, self.green, self.blue) == (16, 8, 0) {
            into.extend_from_slice(source);
            return;
        }
        let (pixels, _) = source.as_chunks::<4>();
        into.extend(pixels.iter().flat_map(|bytes| {
            let value = if self.lsb_first { u32::from_le_bytes(*bytes) } else { u32::from_be_bytes(*bytes) };
            [(value >> self.blue) as u8, (value >> self.green) as u8, (value >> self.red) as u8, 255]
        }));
    }
}

/// Memory the X server writes the screen into, handed to it over the socket.
struct Segment {
    seg: shm::Seg,
    address: *mut u8,
    size: usize,
}

// The X server and this thread never use the memory at once: it writes before it replies.
unsafe impl Send for Segment {}

impl Segment {
    /// None when the X server can't take memory from this process: it is reached over the network.
    fn attach(conn: &RustConnection, size: usize) -> Option<Self> {
        let fd = unsafe { libc::memfd_create(c"motile-screen".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), size as libc::off_t) } != 0 {
            return None;
        }
        let protection = libc::PROT_READ | libc::PROT_WRITE;
        let address =
            unsafe { libc::mmap(std::ptr::null_mut(), size, protection, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if address == libc::MAP_FAILED {
            return None;
        }
        let mut segment = Segment { seg: 0, address: address.cast(), size };
        segment.seg = conn.generate_id().ok()?;
        shm::attach_fd(conn, segment.seg, fd, false).ok()?.check().ok()?;
        Some(segment)
    }

    fn bytes(&self, length: usize) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.address, length.min(self.size)) }
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.address.cast(), self.size) };
    }
}

struct Capture {
    conn: Arc<RustConnection>,
    root: Window,
    format: Format,
    shares_memory: bool,
    segment: Option<Segment>,
    draws_pointer: bool,
    /// The window manager's list of the apps' windows, on the agents' own screen.
    client_list: Option<Atom>,
}

impl Capture {
    fn new(conn: Arc<RustConnection>, screen: usize, own_screen: bool) -> anyhow::Result<Self> {
        let format = Format::of(&conn, screen)?;
        let shares_memory = conn.extension_information(shm::X11_EXTENSION_NAME)?.is_some()
            && shm::query_version(&*conn)?
                .reply()
                .is_ok_and(|version| (version.major_version, version.minor_version) >= (1, 2));
        let draws_pointer = conn.extension_information(xfixes::X11_EXTENSION_NAME)?.is_some()
            && xfixes::query_version(&*conn, 4, 0)?.reply().is_ok();
        let root = conn.setup().roots[screen].root;
        let client_list =
            if own_screen { Some(conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom) } else { None };
        Ok(Self { conn, root, format, shares_memory, segment: None, draws_pointer, client_list })
    }

    /// Captures the screen about 30 times a second, and hands on what changed, until the session
    /// or the backend ends.
    fn run(mut self, feed: &Feed, size: &AtomicU32, stop: &AtomicBool) {
        let (mut fresh, mut last) = (Vec::new(), Vec::new());
        let mut shown = None;
        let mut pushed: Option<Instant> = None;
        let mut checked: Option<Instant> = None;
        let mut next = Instant::now();
        while !stop.load(Ordering::Relaxed) && !feed.is_closed() {
            next += EVERY;
            match self.grab(&mut fresh) {
                Ok(Some((width, height))) => {
                    size.store(pack(width, height), Ordering::Relaxed);
                    let pointer = self.pointer();
                    if let Some(pointer) = &pointer {
                        let across = |at: i16, side: u16| f64::from(at) / f64::from(side.saturating_sub(1).max(1));
                        feed.set_pointer(across(pointer.x, width), across(pointer.y, height));
                    }
                    let seen = (width, height, pointer.as_ref().map(|it| (it.x, it.y, it.cursor_serial)));
                    let due = pushed.is_none_or(|at| at.elapsed() >= SHOWN_AGAIN);
                    if checked.is_none_or(|at| at.elapsed() >= CHECKED_EVERY) {
                        checked = Some(Instant::now());
                        if let Some(empty) = self.nothing_open() {
                            feed.set_empty(empty);
                        }
                    }
                    if fresh != last || shown != Some(seen) || due {
                        std::mem::swap(&mut fresh, &mut last);
                        let mut data = last.clone();
                        if let Some(pointer) = &pointer {
                            draw_pointer(&mut data, width, height, pointer);
                        }
                        let (width, height) = (u32::from(width), u32::from(height));
                        feed.push(Raw::Pixels { width, height, stride: width as usize * 4, data });
                        shown = Some(seen);
                        pushed = Some(Instant::now());
                    }
                }
                Ok(None) => {}
                Err(ReplyOrIdError::X11Error(error)) => tracing::debug!("The screen wasn't captured: {error:?}"),
                Err(error) => {
                    feed.fail(format!("The server's screen closed: {error}."));
                    return;
                }
            }
            let now = Instant::now();
            match next.checked_duration_since(now) {
                Some(wait) => std::thread::sleep(wait),
                None => next = now,
            }
        }
    }

    /// Captures the screen into `into` as BGRA, and says its size. None when the picture came back
    /// short, as it may while the screen changes size.
    fn grab(&mut self, into: &mut Vec<u8>) -> Result<Option<(u16, u16)>, ReplyOrIdError> {
        let geometry = self.conn.get_geometry(self.root)?.reply()?;
        let (width, height) = (geometry.width, geometry.height);
        let length = usize::from(width) * usize::from(height) * 4;
        into.clear();
        self.share_memory(length)?;
        if let Some(segment) = &self.segment {
            let format = ImageFormat::Z_PIXMAP.into();
            let cookie = shm::get_image(&*self.conn, self.root, 0, 0, width, height, !0, format, segment.seg, 0)?;
            let reply = cookie.reply()?;
            if (reply.size as usize) < length {
                return Ok(None);
            }
            self.format.convert(segment.bytes(length), into);
            return Ok(Some((width, height)));
        }
        let image = self.conn.get_image(ImageFormat::Z_PIXMAP, self.root, 0, 0, width, height, !0)?.reply()?;
        let Some(pixels) = image.data.get(..length) else { return Ok(None) };
        self.format.convert(pixels, into);
        Ok(Some((width, height)))
    }

    /// Makes sure a segment holds `length` bytes, unless the X server can't share one.
    fn share_memory(&mut self, length: usize) -> Result<(), ReplyOrIdError> {
        if !self.shares_memory || self.segment.as_ref().is_some_and(|segment| segment.size >= length) {
            return Ok(());
        }
        if let Some(old) = self.segment.take() {
            shm::detach(&*self.conn, old.seg)?;
        }
        self.segment = Segment::attach(&self.conn, length);
        if self.segment.is_none() {
            tracing::info!("The X server can't share memory with the server: the screen is read through its socket.");
            self.shares_memory = false;
        }
        Ok(())
    }

    /// Whether the window manager lists no app's window, on the agents' own screen.
    fn nothing_open(&self) -> Option<bool> {
        let atom = self.client_list?;
        let reply = self.conn.get_property(false, self.root, atom, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok()?;
        Some(reply.value_len == 0)
    }

    fn pointer(&self) -> Option<GetCursorImageReply> {
        if !self.draws_pointer {
            return None;
        }
        xfixes::get_cursor_image(&*self.conn).ok()?.reply().ok()
    }
}

/// Draws the pointer's premultiplied ARGB picture over the screen's BGRA.
fn draw_pointer(data: &mut [u8], width: u16, height: u16, pointer: &GetCursorImageReply) {
    let left = i32::from(pointer.x) - i32::from(pointer.xhot);
    let top = i32::from(pointer.y) - i32::from(pointer.yhot);
    let (cursor_width, cursor_height) = (usize::from(pointer.width), usize::from(pointer.height));
    for row in 0..cursor_height {
        let y = top + row as i32;
        if y < 0 || y >= i32::from(height) {
            continue;
        }
        for column in 0..cursor_width {
            let x = left + column as i32;
            if x < 0 || x >= i32::from(width) {
                continue;
            }
            let Some(&argb) = pointer.cursor_image.get(row * cursor_width + column) else { return };
            let alpha = argb >> 24;
            if alpha == 0 {
                continue;
            }
            let at = (y as usize * usize::from(width) + x as usize) * 4;
            for (channel, shift) in [(0, 0), (1, 8), (2, 16)] {
                let under = u32::from(data[at + channel]) * (255 - alpha) / 255;
                data[at + channel] = (((argb >> shift) & 0xff) + under).min(255) as u8;
            }
        }
    }
}

impl Backend for X11 {
    fn input(&mut self, input: ScreenInput) {
        if let Err(error) = self.act(input) {
            tracing::debug!("The screen's input failed: {error}");
        }
    }
}

impl X11 {
    fn act(&mut self, input: ScreenInput) -> Result<(), ReplyOrIdError> {
        match input {
            ScreenInput::Pointer { x, y, buttons } => {
                self.move_to(x, y)?;
                for (bit, button) in [(1, 1), (2, 2), (4, 3)] {
                    let down = buttons & bit != 0;
                    if down != (self.buttons & bit != 0) {
                        let kind = if down { xproto::BUTTON_PRESS_EVENT } else { xproto::BUTTON_RELEASE_EVENT };
                        self.fake(kind, button)?;
                    }
                }
                self.buttons = buttons & 7;
            }
            ScreenInput::Scroll { x, y, dx, dy } => {
                self.move_to(x, y)?;
                self.scrolled.0 += dx;
                self.scrolled.1 += dy;
                let turns = [(notches(&mut self.scrolled.1), 4, 5), (notches(&mut self.scrolled.0), 6, 7)];
                for (count, back, forward) in turns {
                    let button = if count < 0 { back } else { forward };
                    for _ in 0..count.unsigned_abs() {
                        self.fake(xproto::BUTTON_PRESS_EVENT, button)?;
                        self.fake(xproto::BUTTON_RELEASE_EVENT, button)?;
                    }
                }
            }
            ScreenInput::Key { code, down } => {
                let Some(evdev) = keys::evdev(&code) else { return Ok(()) };
                self.key((evdev + 8) as Keycode, down)?;
            }
            ScreenInput::Text { text } => self.type_text(&text)?,
            ScreenInput::Clipboard { text } => {
                if let Some(clipboard) = &self.clipboard {
                    clipboard.copy(text)?;
                }
            }
            _ => return Ok(()),
        }
        self.conn.flush()?;
        Ok(())
    }

    fn fake(&self, kind: u8, detail: u8) -> Result<(), ReplyOrIdError> {
        xtest::fake_input(&*self.conn, kind, detail, x11rb::CURRENT_TIME, self.root, 0, 0, 0)?;
        Ok(())
    }

    fn move_to(&self, x: f64, y: f64) -> Result<(), ReplyOrIdError> {
        let (width, height) = unpack(self.size.load(Ordering::Relaxed));
        let at = |fraction: f64, side: u16| (fraction * f64::from(side)).clamp(0.0, f64::from(side.max(1) - 1)) as i16;
        let kind = xproto::MOTION_NOTIFY_EVENT;
        xtest::fake_input(&*self.conn, kind, 0, x11rb::CURRENT_TIME, self.root, at(x, width), at(y, height), 0)?;
        Ok(())
    }

    fn key(&mut self, keycode: Keycode, down: bool) -> Result<(), ReplyOrIdError> {
        self.held.retain(|held| *held != keycode);
        if down {
            self.held.push(keycode);
        }
        self.fake(if down { xproto::KEY_PRESS_EVENT } else { xproto::KEY_RELEASE_EVENT }, keycode)
    }

    fn tap(&self, keycode: Keycode) -> Result<(), ReplyOrIdError> {
        self.fake(xproto::KEY_PRESS_EVENT, keycode)?;
        self.fake(xproto::KEY_RELEASE_EVENT, keycode)
    }

    /// Types each character with the key that has it, with Shift when it is on the key's second
    /// level, or with a spare key given its keysym, as xdotool does.
    fn type_text(&mut self, text: &str) -> Result<(), ReplyOrIdError> {
        let mut keymap = Keymap::read(&self.conn)?;
        self.keysyms_per_keycode = keymap.per_keycode;
        let shift = keymap.find(SHIFT_L).map_or(EVDEV_SHIFT_L, |(keycode, _)| keycode);
        for character in text.chars() {
            let keysym = keys::char_keysym(character);
            let (keycode, shifted) = match keymap.find(keysym) {
                Some(found) => found,
                None => {
                    let Some(keycode) = self.bind(&mut keymap, keysym)? else { continue };
                    (keycode, false)
                }
            };
            if shifted {
                self.fake(xproto::KEY_PRESS_EVENT, shift)?;
            }
            self.tap(keycode)?;
            if shifted {
                self.fake(xproto::KEY_RELEASE_EVENT, shift)?;
            }
        }
        Ok(())
    }

    /// Gives `keysym` to a key code no key uses, or to the one bound longest ago when none is left.
    /// The bindings stay until the session ends, so that an app reads a key after its binding.
    fn bind(&mut self, keymap: &mut Keymap, keysym: Keysym) -> Result<Option<Keycode>, ReplyOrIdError> {
        let keycode = match keymap.spare() {
            Some(spare) => spare,
            None if !self.bound.is_empty() => self.bound.remove(0),
            None => return Ok(None),
        };
        let keysyms = vec![keysym; usize::from(keymap.per_keycode)];
        self.conn.change_keyboard_mapping(1, keycode, keymap.per_keycode, &keysyms)?;
        keymap.set(keycode, keysym);
        self.bound.push(keycode);
        Ok(Some(keycode))
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for keycode in std::mem::take(&mut self.held) {
            let _ = self.fake(xproto::KEY_RELEASE_EVENT, keycode);
        }
        for (bit, button) in [(1, 1), (2, 2), (4, 3)] {
            if self.buttons & bit != 0 {
                let _ = self.fake(xproto::BUTTON_RELEASE_EVENT, button);
            }
        }
        let nothing = vec![x11rb::NO_SYMBOL; usize::from(self.keysyms_per_keycode)];
        for keycode in std::mem::take(&mut self.bound) {
            let _ = self.conn.change_keyboard_mapping(1, keycode, self.keysyms_per_keycode, &nothing);
        }
        let _ = self.conn.flush();
    }
}

/// Whole turns of a wheel's notch in what was scrolled, taken from it.
fn notches(scrolled: &mut f64) -> i32 {
    if !scrolled.is_finite() {
        *scrolled = 0.0;
        return 0;
    }
    let notches = (*scrolled / SCROLL_STEP).trunc();
    *scrolled -= notches * SCROLL_STEP;
    notches.clamp(-MAX_NOTCHES, MAX_NOTCHES) as i32
}

/// The keysyms on each key code of the X server's keyboard.
struct Keymap {
    first: Keycode,
    per_keycode: u8,
    keysyms: Vec<Keysym>,
}

impl Keymap {
    fn read(conn: &RustConnection) -> Result<Self, ReplyError> {
        let (first, last) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let mapping = conn.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        Ok(Self { first, per_keycode: mapping.keysyms_per_keycode, keysyms: mapping.keysyms })
    }

    fn keycodes(&self) -> impl Iterator<Item = (Keycode, &[Keysym])> {
        let per_keycode = usize::from(self.per_keycode.max(1));
        self.keysyms.chunks(per_keycode).enumerate().map(|(index, keysyms)| (self.first + index as u8, keysyms))
    }

    /// The key code with `keysym` on its first or second level, and whether that is the second.
    fn find(&self, keysym: Keysym) -> Option<(Keycode, bool)> {
        self.keycodes().find_map(|(keycode, keysyms)| {
            let level = keysyms.iter().take(2).position(|found| *found == keysym)?;
            Some((keycode, level == 1))
        })
    }

    fn spare(&self) -> Option<Keycode> {
        self.keycodes()
            .find(|(_, keysyms)| keysyms.iter().all(|keysym| *keysym == x11rb::NO_SYMBOL))
            .map(|(keycode, _)| keycode)
    }

    fn set(&mut self, keycode: Keycode, keysym: Keysym) {
        let per_keycode = usize::from(self.per_keycode);
        let start = usize::from(keycode - self.first) * per_keycode;
        if let Some(keysyms) = self.keysyms.get_mut(start..start + per_keycode) {
            keysyms.fill(keysym);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use motile_protocol::screen::ScreenUpdate;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{CreateWindowAux, EventMask, InputFocus, KeyButMask, WindowClass};

    use super::super::Next;
    use super::*;

    #[test]
    fn the_cookie_is_the_one_for_the_display_and_this_machine() {
        let entry = |family: u16, address: &[u8], number: &[u8], name: &[u8], data: &[u8]| {
            let mut entry = family.to_be_bytes().to_vec();
            for field in [address, number, name, data] {
                entry.extend((field.len() as u16).to_be_bytes());
                entry.extend(field);
            }
            entry
        };
        let file = [
            entry(256, b"other", b"0", b"MIT-MAGIC-COOKIE-1", b"wrong host"),
            entry(256, b"here", b"1", b"MIT-MAGIC-COOKIE-1", b"wrong display"),
            entry(256, b"here", b"0", b"XDM-AUTHORIZATION-1", b"wrong kind"),
            entry(256, b"here", b"0", b"MIT-MAGIC-COOKIE-1", b"right"),
        ]
        .concat();
        let peer = (Family::LOCAL, b"here".to_vec());
        assert_eq!(cookie(&file, &peer, 0), Some((b"MIT-MAGIC-COOKIE-1".to_vec(), b"right".to_vec())));
        assert_eq!(cookie(&file, &peer, 2), None);
        assert_eq!(cookie(&file[..file.len() - 3], &peer, 0), None);
    }

    #[test]
    fn pixels_of_any_byte_order_become_bgra() {
        let pixel = [0x11, 0x22, 0x33, 0x00];
        let convert = |format: Format| {
            let mut into = Vec::new();
            format.convert(&pixel, &mut into);
            into
        };
        let native = Format { lsb_first: true, red: 16, green: 8, blue: 0 };
        let msb_first = Format { lsb_first: false, red: 16, green: 8, blue: 0 };
        let rgb = Format { lsb_first: true, red: 0, green: 8, blue: 16 };
        assert_eq!(convert(native), pixel);
        assert_eq!(convert(msb_first), [0x00, 0x33, 0x22, 255]);
        assert_eq!(convert(rgb), [0x33, 0x22, 0x11, 255]);
    }

    const DISPLAY: &str = ":55";

    /// What the session took from the feed, and when.
    #[derive(Default)]
    struct Taken {
        pictures: Vec<(Instant, (u32, u32))>,
        error: Option<String>,
    }

    /// A program the test started, stopped when it is dropped.
    struct Running(std::process::Child);

    impl Running {
        fn start(program: &str, arguments: &[&str], display: &str) -> Self {
            Self(std::process::Command::new(program).args(arguments).env("DISPLAY", display).spawn().unwrap())
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = std::process::Command::new("kill").arg(self.0.id().to_string()).status();
            let _ = self.0.wait();
        }
    }

    fn take_all(feed: Arc<Feed>) -> std::thread::JoinHandle<Taken> {
        std::thread::spawn(move || {
            let mut taken = Taken::default();
            loop {
                match feed.next() {
                    Next::Closed => return taken,
                    Next::Update(ScreenUpdate::Error { message }) => taken.error = Some(message),
                    Next::Update(_) => {}
                    Next::Picture { raw: Raw::Pixels { width, height, .. }, .. } => {
                        taken.pictures.push((Instant::now(), (width, height)));
                    }
                }
            }
        })
    }

    fn events(conn: &RustConnection, until: impl Fn(&Event) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            let Some(event) = conn.poll_for_event().unwrap() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let done = until(&event);
            events.push(event);
            if done {
                break;
            }
        }
        events
    }

    fn typed_character(keymap: &Keymap, keycode: Keycode, shifted: bool) -> Option<char> {
        let (_, keysyms) = keymap.keycodes().find(|(found, _)| *found == keycode)?;
        let keysym = keysyms[usize::from(shifted)];
        match keysym {
            0xffe1 => None,
            0xff0d => Some('\n'),
            0..=0xff => Some(char::from(keysym as u8)),
            unicode => char::from_u32(unicode.checked_sub(0x0100_0000)?),
        }
    }

    /// Run on Linux with Xvfb: `cargo test -p motile-server --lib screen::linux -- --ignored`.
    #[test]
    #[ignore = "needs Xvfb"]
    fn an_x11_screen_is_watched_and_controlled() {
        let socket = PathBuf::from(format!("/tmp/.X11-unix/X{}", &DISPLAY[1..]));
        let mut xvfb = (!socket.exists()).then(|| {
            let arguments = [DISPLAY, "-screen", "0", "1280x720x24", "-nolisten", "tcp"];
            Running(std::process::Command::new("Xvfb").args(arguments).spawn().unwrap())
        });
        while !socket.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let (recorder, screen) = x11rb::connect(Some(DISPLAY)).unwrap();
        let root = recorder.setup().roots[screen].root;
        let window = recorder.generate_id().unwrap();
        let mask = EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::EXPOSURE;
        let aux = CreateWindowAux::new().event_mask(mask).background_pixel(0x3060c0);
        recorder.create_window(0, window, root, 0, 0, 400, 200, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
        recorder.map_window(window).unwrap();
        recorder.flush().unwrap();
        events(&recorder, |event| matches!(event, Event::Expose(_)));
        recorder.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME).unwrap().check().unwrap();

        let feed = Feed::new(1280, 720);
        let taking = take_all(feed.clone());
        let started = Instant::now();
        let mut backend = start(vec![("DISPLAY".into(), DISPLAY.into())], feed.clone()).unwrap();

        backend.input(ScreenInput::Pointer { x: 0.25, y: 0.5, buttons: 1 });
        std::thread::sleep(Duration::from_millis(50));
        let pointer = recorder.query_pointer(root).unwrap().reply().unwrap();
        assert_eq!((pointer.root_x, pointer.root_y), (320, 360));
        assert!(pointer.mask.contains(KeyButMask::BUTTON1));
        backend.input(ScreenInput::Pointer { x: 0.25, y: 0.5, buttons: 0 });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!recorder.query_pointer(root).unwrap().reply().unwrap().mask.contains(KeyButMask::BUTTON1));

        backend.input(ScreenInput::Scroll { x: 0.1, y: 0.1, dx: 0.0, dy: 100.0 });
        backend.input(ScreenInput::Scroll { x: 0.1, y: 0.1, dx: -40.0, dy: 20.0 });
        let pressed: Vec<u8> =
            events(&recorder, |event| matches!(event, Event::ButtonPress(press) if press.detail == 6))
                .iter()
                .filter_map(|event| if let Event::ButtonPress(press) = event { Some(press.detail) } else { None })
                .collect();
        assert_eq!(pressed, [5, 5, 5, 6]);

        let text = "Hi there! é€";
        backend.input(ScreenInput::Text { text: text.into() });
        backend.input(ScreenInput::Key { code: "Enter".into(), down: true });
        backend.input(ScreenInput::Key { code: "Enter".into(), down: false });
        let pressed = events(&recorder, |event| matches!(event, Event::KeyPress(press) if press.detail == 28 + 8));
        let keymap = Keymap::read(&recorder).unwrap();
        let typed: String = pressed
            .iter()
            .filter_map(|event| {
                let Event::KeyPress(press) = event else { return None };
                typed_character(&keymap, press.detail, press.state.contains(KeyButMask::SHIFT))
            })
            .collect();
        assert_eq!(typed, format!("{text}\n"));

        let moving = Instant::now();
        while moving.elapsed() < Duration::from_secs(2) {
            let phase = moving.elapsed().as_secs_f64() * 3.0;
            backend.input(ScreenInput::Pointer { x: 0.5 + 0.3 * phase.sin(), y: 0.5 + 0.3 * phase.cos(), buttons: 0 });
            std::thread::sleep(Duration::from_millis(5));
        }
        let idle = Instant::now();
        std::thread::sleep(Duration::from_secs(3));
        let idled = Instant::now();

        let ours = xvfb.take().is_some();
        std::thread::sleep(Duration::from_millis(300));
        feed.close();
        drop(backend);
        let taken = taking.join().unwrap();

        let first = taken.pictures.first().expect("a picture");
        assert_eq!(first.1, (1280, 720));
        let between =
            |from: Instant, to: Instant| taken.pictures.iter().filter(|(at, _)| *at >= from && *at < to).count();
        let moving_rate = between(moving, idle) as f64 / 2.0;
        let idle_rate = between(idle + Duration::from_millis(100), idled) as f64 / 2.9;
        eprintln!(
            "first picture after {:?}, {moving_rate} a second while the pointer moves, {idle_rate} idle",
            first.0 - started
        );
        assert!(moving_rate >= 20.0, "{moving_rate} pictures a second");
        assert!(idle_rate <= 1.5, "{idle_rate} pictures a second");
        if ours {
            assert!(taken.error.expect("an error once the display went away").contains("closed"));
        }
    }

    /// Run on Linux with Xvfb, Openbox and xmessage:
    /// `cargo test -p motile-server --lib screen::linux -- --ignored`.
    #[test]
    #[ignore = "needs Xvfb, Openbox and xmessage"]
    fn the_agents_own_screen_has_the_wallpaper_and_says_whether_an_app_is_open() {
        let display = ":56";
        let socket = PathBuf::from("/tmp/.X11-unix/X56");
        let _xvfb = Running::start("Xvfb", &[display, "-screen", "0", "1280x720x24", "-nolisten", "tcp"], display);
        while !socket.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _openbox = Running::start("openbox", &[], display);
        super::super::wallpaper::paint(display).unwrap();

        let feed = Feed::new(1280, 720);
        let variables = vec![("DISPLAY".into(), display.into()), (OWN_SCREEN.into(), "1".into())];
        let backend = start(variables, feed.clone()).unwrap();
        let mut corner = None;
        let mut said = |wanted: bool| loop {
            match feed.next() {
                Next::Update(ScreenUpdate::Empty { empty }) if empty == wanted => return,
                Next::Picture { raw: Raw::Pixels { data, width, .. }, .. } => {
                    corner = Some(data[(width as usize - 1) * 4..width as usize * 4].to_vec());
                }
                Next::Closed => panic!("the screen closed"),
                _ => {}
            }
        };
        said(true);
        let app = Running::start("xmessage", &["An app"], display);
        said(false);
        drop(app);
        said(true);
        feed.close();
        drop(backend);
        let corner = corner.expect("a picture");
        assert!(corner[0] > corner[2] && corner[0] > 20, "the wallpaper's top right corner is blue: {corner:?}");
    }

    /// `cargo test -p motile-server --lib screen::linux -- --ignored`.
    #[test]
    #[ignore = "needs Xvfb and xclip"]
    fn what_is_copied_on_the_screen_and_on_the_client_is_shared() {
        let display = ":57";
        let socket = PathBuf::from("/tmp/.X11-unix/X57");
        let _xvfb = Running::start("Xvfb", &[display, "-screen", "0", "640x480x24", "-nolisten", "tcp"], display);
        while !socket.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let feed = Feed::new(640, 480);
        let mut backend = start(vec![("DISPLAY".into(), display.into())], feed.clone()).unwrap();

        backend.input(ScreenInput::Clipboard { text: "copied on the client".into() });
        let pasted = std::process::Command::new("xclip")
            .args(["-selection", "clipboard", "-o"])
            .env("DISPLAY", display)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&pasted.stdout), "copied on the client");

        let mut copying = std::process::Command::new("xclip")
            .args(["-selection", "clipboard", "-loops", "1", "-i"])
            .env("DISPLAY", display)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        copying.stdin.take().unwrap().write_all("copied on the screen".as_bytes()).unwrap();
        let _copying = Running(copying);
        let told = loop {
            match feed.next() {
                Next::Update(ScreenUpdate::Clipboard { text }) => break text,
                Next::Closed => panic!("the screen closed"),
                _ => {}
            }
        };
        assert_eq!(told, "copied on the screen", "the client's own copy isn't told back");
        feed.close();
        drop(backend);
    }

    fn display_answers(display: &str) -> bool {
        let answered = std::process::Command::new("xdpyinfo").args(["-display", display]).output();
        answered.is_ok_and(|output| output.status.success())
    }

    fn pointer_on(display: &str) -> (i16, i16) {
        let (conn, screen) = x11rb::connect(Some(display)).unwrap();
        let pointer = conn.query_pointer(conn.setup().roots[screen].root).unwrap().reply().unwrap();
        (pointer.root_x, pointer.root_y)
    }

    fn display_of(variables: &[(String, String)]) -> String {
        variables.iter().find(|(name, _)| name == "DISPLAY").map(|(_, display)| display.clone()).unwrap()
    }

    async fn called(screens: &crate::computer_use::BotScreens, bot_id: &str, tool: &'static str) -> String {
        let call = rmcp::model::CallToolRequestParams::new(tool);
        let Ok(answered) = screens.call(bot_id, call).await else { panic!("{bot_id}'s driver didn't answer {tool}") };
        format!("{answered:?}")
    }

    /// Run on Linux without a desktop, with Xvfb, Openbox, D-Bus, AT-SPI and x11-utils; downloads Cua
    /// Driver: `cargo test -p motile-server --lib screen::linux -- --ignored`.
    #[tokio::test]
    #[ignore = "needs Xvfb, Openbox, D-Bus, AT-SPI and x11-utils, and downloads Cua Driver"]
    async fn each_bot_has_a_display_and_a_driver_of_its_own_until_nothing_uses_them() {
        use crate::computer_use::{BotScreens, ComputerUse};
        use motile_protocol::wire::ComputerUseState;
        let folder = tempfile::tempdir().unwrap();
        let login = std::env::vars().collect();
        let computer_use = ComputerUse::new(folder.path().to_path_buf(), &login, true, false);
        let mut state = computer_use.changes();
        computer_use.keep_running();
        let ready =
            state.wait_for(|state| matches!(state, ComputerUseState::Ready { .. } | ComputerUseState::Failed { .. }));
        let ready = tokio::time::timeout(Duration::from_secs(300), ready).await.unwrap().unwrap().clone();
        assert_eq!(ready, ComputerUseState::Ready { virtual_screen: true });

        let screens = BotScreens::new(computer_use.clone());
        assert!(screens.own());
        let atlas = screens.watch("atlas").await.unwrap();
        let scout = screens.watch("scout").await.unwrap();
        let (atlas_display, scout_display) = (display_of(&atlas.variables), display_of(&scout.variables));
        assert_eq!((atlas_display.as_str(), scout_display.as_str()), (":100", ":101"));
        assert!(display_answers(":100") && display_answers(":101"));

        let atlas_size = called(&screens, "atlas", "get_screen_size").await;
        assert!(atlas_size.contains("1920"), "{atlas_size}");
        let _app = Running::start("xmessage", &["Scout's app"], &scout_display);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (atlas_windows, scout_windows) =
            (called(&screens, "atlas", "list_windows").await, called(&screens, "scout", "list_windows").await);
        assert!(scout_windows.contains("xmessage"), "{scout_windows}");
        assert!(!atlas_windows.contains("xmessage"), "{atlas_windows}");

        let feed = Feed::new(640, 360);
        let mut backend = start(atlas.variables.clone(), feed.clone()).unwrap();
        let raw = loop {
            if let Next::Picture { raw, .. } = feed.next() {
                break raw;
            }
        };
        assert_eq!(raw.size(), (1920, 1080));
        let raw = super::super::encode::fit_raw(raw, feed.target());
        let mut encoder = super::super::encode::new(raw.size().0, raw.size().1).unwrap();
        assert!(super::super::encode::has_idr(&encoder.encode(&raw, true).unwrap()), "a frame of Atlas's screen");

        backend.input(ScreenInput::Pointer { x: 0.25, y: 0.75, buttons: 0 });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(pointer_on(&atlas_display), (480, 810), "the pointer moves on Atlas's screen");
        assert_ne!(pointer_on(&scout_display), (480, 810), "and not on Scout's");
        feed.close();
        drop(backend);
        drop((atlas, scout));

        screens.keep_tidy();
        tokio::task::yield_now().await;
        tokio::time::pause();
        tokio::time::sleep(Duration::from_secs(11 * 60)).await;
        tokio::time::resume();
        let stopped = std::time::Instant::now();
        while (display_answers(":100") || display_answers(":101")) && stopped.elapsed() < Duration::from_secs(10) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!display_answers(":100") && !display_answers(":101"), "the screens nothing used stopped");

        let again = screens.watch("atlas").await.unwrap();
        assert_eq!(display_of(&again.variables), ":100", "Atlas has its display again");
        let wm = ["-display", ":100", "-root", "_NET_SUPPORTING_WM_CHECK"];
        let wm = std::process::Command::new("xprop").args(wm).output().unwrap();
        assert!(String::from_utf8_lossy(&wm.stdout).contains("window id"), "its window manager runs again");
        let size = called(&screens, "atlas", "get_screen_size").await;
        assert!(size.contains("1920"), "{size}");
    }
}
