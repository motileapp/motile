//! Windows' screen: the primary display through DXGI Desktop Duplication, controlled with
//! `SendInput`. One duplication serves every client watching, as Windows allows a process only
//! one of each display. While the secure desktop shows (the lock screen, a UAC prompt) nothing can
//! be captured or controlled: the clients are shown it is locked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use motile_protocol::screen::{ScreenInput, ScreenState};
use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR,
    DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, IDXGIAdapter1,
    IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput,
};

use super::{Backend, Feed, Raw, keys};

mod clipboard;

const NO_SCREEN: &str = "This server has no desktop to show: it runs outside a signed-in user's session.";
/// How long a capture waits for the screen to change.
const WAIT_MS: u32 = 33;
/// An unchanged screen is sent again this often, so a client that asked for a keyframe or a new
/// size gets one.
const SHOWN_AGAIN: Duration = Duration::from_secs(1);
/// How often a capture that can't start, as on the secure desktop, tries again.
const RETRIED_EVERY: Duration = Duration::from_millis(500);
/// What the clients are shown while the secure desktop is up.
const LOCKED_SIZE: (u32, u32) = (1280, 720);
/// The points of a scroll that make one notch of a wheel, which Windows counts as 120.
const SCROLL_STEP: f64 = 40.0;
const WHEEL_DELTA: f64 = 120.0;

/// The duplication every client watching shares.
static SHARED: Mutex<Weak<Shared>> = Mutex::new(Weak::new());

struct Shared {
    feeds: Mutex<Vec<Weak<Feed>>>,
    /// The last picture, for a client that starts watching between changes.
    last: Mutex<Option<Picture>>,
    locked: AtomicBool,
}

#[derive(Clone)]
struct Picture {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Shared {
    fn feeds(&self) -> Vec<Arc<Feed>> {
        let mut feeds = lock(&self.feeds);
        feeds.retain(|feed| feed.upgrade().is_some_and(|feed| !feed.is_closed()));
        feeds.iter().filter_map(Weak::upgrade).collect()
    }

    fn push(&self, picture: Picture) {
        for feed in self.feeds() {
            feed.push(Raw::Pixels {
                width: picture.width,
                height: picture.height,
                stride: picture.width as usize * 4,
                data: picture.data.clone(),
            });
        }
        *lock(&self.last) = Some(picture);
    }

    fn set_locked(&self, locked: bool) {
        self.locked.store(locked, Ordering::Relaxed);
        for feed in self.feeds() {
            feed.set_locked(locked);
        }
    }

    fn set_pointer(&self, x: f64, y: f64) {
        for feed in self.feeds() {
            feed.set_pointer(x, y);
        }
    }

    fn set_clipboard(&self, text: &str) {
        for feed in self.feeds() {
            feed.set_clipboard(text.to_string());
        }
    }
}

/// Whether the screen can be shown: a duplication runs or can be made. The secure desktop refuses
/// one, but still is a screen, shown locked.
pub async fn state() -> ScreenState {
    if lock(&SHARED).upgrade().is_some() {
        return ScreenState::Ready { lock_screen: false };
    }
    let made = tokio::task::spawn_blocking(|| Duplication::new().map(drop)).await;
    match made {
        Ok(Ok(())) => ScreenState::Ready { lock_screen: false },
        Ok(Err(error)) if error.code() == E_ACCESSDENIED => ScreenState::Ready { lock_screen: false },
        Ok(Err(error)) => ScreenState::Unavailable { message: format!("{NO_SCREEN} ({error})"), no_desktop: true },
        Err(_) => ScreenState::Unavailable { message: NO_SCREEN.to_string(), no_desktop: true },
    }
}

pub fn start(feed: Arc<Feed>) -> anyhow::Result<Box<dyn Backend>> {
    let shared = {
        let mut kept = lock(&SHARED);
        match kept.upgrade() {
            Some(shared) => shared,
            None => {
                let shared = Arc::new(Shared {
                    feeds: Mutex::default(),
                    last: Mutex::default(),
                    locked: AtomicBool::new(false),
                });
                *kept = Arc::downgrade(&shared);
                let captured = Arc::downgrade(&shared);
                std::thread::Builder::new().name("screen-capture".into()).spawn(move || capture(&captured))?;
                shared
            }
        }
    };
    if shared.locked.load(Ordering::Relaxed) {
        feed.set_locked(true);
    }
    if let Some(picture) = lock(&shared.last).clone() {
        let stride = picture.width as usize * 4;
        feed.push(Raw::Pixels { width: picture.width, height: picture.height, stride, data: picture.data });
    }
    lock(&shared.feeds).push(Arc::downgrade(&feed));
    Ok(Box::new(Windows { _shared: shared, buttons: 0, scrolled: (0.0, 0.0), held: Vec::new() }))
}

/// Captures the screen into every feed until no client watches.
fn capture(shared: &Weak<Shared>) {
    let mut clipboard = clipboard::Watch::new();
    let mut duplication: Option<Duplication> = None;
    let mut pointer = Pointer::default();
    let mut frame: Option<Picture> = None;
    let mut pushed: Option<Instant> = None;
    loop {
        let Some(shared) = shared.upgrade() else { return };
        if shared.feeds().is_empty() {
            return;
        }
        if let Some(text) = clipboard.changed() {
            shared.set_clipboard(&text);
        }
        let Some(current) = duplication.as_mut() else {
            match Duplication::new() {
                Ok(made) => {
                    duplication = Some(made);
                    shared.set_locked(false);
                }
                Err(error) if error.code() == E_ACCESSDENIED => {
                    shared.set_locked(true);
                    if pushed.is_none_or(|at| at.elapsed() >= SHOWN_AGAIN) {
                        let (width, height) = frame.as_ref().map_or(LOCKED_SIZE, |frame| (frame.width, frame.height));
                        shared.push(Picture { width, height, data: vec![0; (width * height * 4) as usize] });
                        pushed = Some(Instant::now());
                    }
                    drop(shared);
                    std::thread::sleep(RETRIED_EVERY);
                }
                Err(error) => {
                    tracing::debug!("The screen couldn't be captured: {error}");
                    drop(shared);
                    std::thread::sleep(RETRIED_EVERY);
                }
            }
            continue;
        };
        match current.next(&mut pointer) {
            Ok(Some(picture)) => frame = Some(picture),
            Ok(None) => {}
            Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST || error.code() == E_ACCESSDENIED => {
                duplication = None;
                continue;
            }
            Err(error) => {
                tracing::debug!("The screen's capture stopped: {error}");
                duplication = None;
                std::thread::sleep(RETRIED_EVERY);
                continue;
            }
        }
        let changed = current.changed || pointer.changed;
        let due = pushed.is_none_or(|at| at.elapsed() >= SHOWN_AGAIN);
        let Some(picture) = frame.as_ref().filter(|_| changed || due) else { continue };
        let mut shown = picture.clone();
        if pointer.visible {
            pointer.draw(&mut shown);
            let across = |at: i32, side: u32| f64::from(at) / f64::from(side.saturating_sub(1).max(1));
            shared.set_pointer(across(pointer.x, shown.width), across(pointer.y, shown.height));
        }
        shared.push(shown);
        current.changed = false;
        pointer.changed = false;
        pushed = Some(Instant::now());
    }
}

/// A duplication of the primary display: the output at the desktop's origin.
struct Duplication {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: Option<(u32, u32, ID3D11Texture2D)>,
    /// Whether the screen changed since it was last pushed.
    changed: bool,
}

impl Duplication {
    fn new() -> windows::core::Result<Self> {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
        let (adapter, output) = primary_output(&factory)?;
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (Some(device), Some(context)) = (device, context) else {
            return Err(windows::core::Error::from_hresult(E_ACCESSDENIED));
        };
        let duplication = unsafe { output.DuplicateOutput(&device)? };
        Ok(Self { device, context, duplication, staging: None, changed: true })
    }

    /// The next picture, when the screen changed within a frame's time.
    fn next(&mut self, pointer: &mut Pointer) -> windows::core::Result<Option<Picture>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe { self.duplication.AcquireNextFrame(WAIT_MS, &mut info, &mut resource) } {
            Ok(()) => {}
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(error) => return Err(error),
        }
        let read = self.read(&info, resource, pointer);
        let released = unsafe { self.duplication.ReleaseFrame() };
        let picture = read?;
        released?;
        Ok(picture)
    }

    fn read(
        &mut self,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        resource: Option<IDXGIResource>,
        pointer: &mut Pointer,
    ) -> windows::core::Result<Option<Picture>> {
        if info.LastMouseUpdateTime != 0 {
            pointer.moved(
                info.PointerPosition.Position.x,
                info.PointerPosition.Position.y,
                info.PointerPosition.Visible.as_bool(),
            );
        }
        if info.PointerShapeBufferSize > 0 {
            pointer.reshape(&self.duplication, info.PointerShapeBufferSize);
        }
        if info.LastPresentTime == 0 {
            return Ok(None);
        }
        let Some(resource) = resource else { return Ok(None) };
        let texture: ID3D11Texture2D = resource.cast()?;
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut description) };
        let staging = self.staging(&description)?;
        unsafe { self.context.CopyResource(&staging, &texture) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
        let (width, height) = (description.Width, description.Height);
        let row = width as usize * 4;
        let mut data = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            let start = unsafe { mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize) };
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(start, row) });
        }
        unsafe { self.context.Unmap(&staging, 0) };
        for alpha in data.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        self.changed = true;
        Ok(Some(Picture { width, height, data }))
    }

    /// A texture the CPU can read, of the screen's size.
    fn staging(&mut self, screen: &D3D11_TEXTURE2D_DESC) -> windows::core::Result<ID3D11Texture2D> {
        if let Some((width, height, texture)) = &self.staging
            && (*width, *height) == (screen.Width, screen.Height)
        {
            return Ok(texture.clone());
        }
        let description = D3D11_TEXTURE2D_DESC {
            Width: screen.Width,
            Height: screen.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: screen.Format,
            SampleDesc: screen.SampleDesc,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut texture))? };
        let texture = texture.ok_or_else(|| windows::core::Error::from_hresult(E_ACCESSDENIED))?;
        self.staging = Some((screen.Width, screen.Height, texture.clone()));
        Ok(texture)
    }
}

/// The adapter and output the primary display is on: the one whose desktop starts at 0, 0.
fn primary_output(factory: &IDXGIFactory1) -> windows::core::Result<(IDXGIAdapter1, IDXGIOutput1)> {
    let mut first = None;
    let mut index = 0;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(index) } {
        index += 1;
        let mut number = 0;
        while let Ok(output) = unsafe { adapter.EnumOutputs(number) } {
            number += 1;
            let Ok(description) = (unsafe { output.GetDesc() }) else { continue };
            if !description.AttachedToDesktop.as_bool() {
                continue;
            }
            let output: IDXGIOutput1 = output.cast()?;
            let origin = description.DesktopCoordinates;
            if (origin.left, origin.top) == (0, 0) {
                return Ok((adapter, output));
            }
            if first.is_none() {
                first = Some((adapter.clone(), output));
            }
        }
    }
    first.ok_or_else(|| windows::core::Error::new(E_ACCESSDENIED, NO_SCREEN))
}

/// The pointer as the duplication last said it was, drawn into the pictures: Windows leaves it out.
#[derive(Default)]
struct Pointer {
    x: i32,
    y: i32,
    visible: bool,
    changed: bool,
    shape: Option<Shape>,
}

/// The pointer's picture as premultiplied BGRA, or as a monochrome AND and XOR mask.
struct Shape {
    width: u32,
    height: u32,
    hot_x: i32,
    hot_y: i32,
    kind: i32,
    pitch: u32,
    data: Vec<u8>,
}

impl Pointer {
    fn moved(&mut self, x: i32, y: i32, visible: bool) {
        if (self.x, self.y, self.visible) != (x, y, visible) {
            (self.x, self.y, self.visible) = (x, y, visible);
            self.changed = true;
        }
    }

    fn reshape(&mut self, duplication: &IDXGIOutputDuplication, size: u32) {
        let mut data = vec![0u8; size as usize];
        let mut required = 0;
        let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        let read =
            unsafe { duplication.GetFramePointerShape(size, data.as_mut_ptr().cast(), &mut required, &mut info) };
        if read.is_err() {
            return;
        }
        self.shape = Some(Shape {
            width: info.Width,
            height: info.Height,
            hot_x: info.HotSpot.x,
            hot_y: info.HotSpot.y,
            kind: info.Type as i32,
            pitch: info.Pitch,
            data,
        });
        self.changed = true;
    }

    fn draw(&self, picture: &mut Picture) {
        let Some(shape) = &self.shape else { return };
        let monochrome = shape.kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0;
        let height = if monochrome { shape.height / 2 } else { shape.height };
        let left = self.x - shape.hot_x;
        let top = self.y - shape.hot_y;
        for row in 0..height {
            let y = top + row as i32;
            if y < 0 || y >= picture.height as i32 {
                continue;
            }
            for column in 0..shape.width {
                let x = left + column as i32;
                if x < 0 || x >= picture.width as i32 {
                    continue;
                }
                let at = (y as usize * picture.width as usize + x as usize) * 4;
                let Some(under) = picture.data.get_mut(at..at + 3) else { continue };
                shape.blend(row, column, height, under);
            }
        }
    }
}

impl Shape {
    fn blend(&self, row: u32, column: u32, height: u32, under: &mut [u8]) {
        if self.kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 {
            let bit = |mask_row: u32| {
                let byte = self.data.get((mask_row * self.pitch + column / 8) as usize).copied().unwrap_or(0);
                byte & (0x80 >> (column % 8)) != 0
            };
            let (and, xor) = (bit(row), bit(row + height));
            for channel in under.iter_mut() {
                let kept = if and { *channel } else { 0 };
                *channel = if xor { kept ^ 0xff } else { kept };
            }
            return;
        }
        let at = (row * self.pitch + column * 4) as usize;
        let Some(pixel) = self.data.get(at..at + 4) else { return };
        if self.kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 {
            for (channel, value) in under.iter_mut().zip(pixel) {
                *channel = if pixel[3] == 0 { *value } else { *channel ^ value };
            }
            return;
        }
        if self.kind != DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 {
            return;
        }
        let alpha = u32::from(pixel[3]);
        for (channel, value) in under.iter_mut().zip(pixel) {
            let blended = u32::from(*value) * alpha / 255 + u32::from(*channel) * (255 - alpha) / 255;
            *channel = blended.min(255) as u8;
        }
    }
}

/// What a client does to the screen, as `SendInput` events.
struct Windows {
    _shared: Arc<Shared>,
    buttons: u8,
    scrolled: (f64, f64),
    held: Vec<(u16, bool)>,
}

impl Backend for Windows {
    fn input(&mut self, input: ScreenInput) {
        match input {
            ScreenInput::Pointer { x, y, buttons } => self.pointer(x, y, buttons),
            ScreenInput::Scroll { x, y, dx, dy } => {
                send(&[mouse(x, y, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0)]);
                self.scrolled.0 += dx;
                self.scrolled.1 += dy;
                let vertical = wheel(&mut self.scrolled.1);
                let horizontal = wheel(&mut self.scrolled.0);
                if vertical != 0 {
                    send(&[mouse(x, y, MOUSEEVENTF_WHEEL, -vertical)]);
                }
                if horizontal != 0 {
                    send(&[mouse(x, y, MOUSEEVENTF_HWHEEL, horizontal)]);
                }
            }
            ScreenInput::Key { code, down } => {
                let Some(key) = keys::windows_key(&code) else { return };
                self.held.retain(|held| *held != key);
                if down {
                    self.held.push(key);
                }
                send(&[virtual_key(key, down)]);
            }
            ScreenInput::Text { text } => type_text(&text),
            ScreenInput::Clipboard { text } => clipboard::copy(&text),
            _ => {}
        }
    }
}

impl Windows {
    fn pointer(&mut self, x: f64, y: f64, buttons: u8) {
        let mut events = vec![mouse(x, y, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0)];
        let changes = [
            (1, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            (2, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            (4, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        ];
        for (bit, down, up) in changes {
            let now = buttons & bit != 0;
            if now != (self.buttons & bit != 0) {
                events.push(mouse(x, y, (if now { down } else { up }) | MOUSEEVENTF_ABSOLUTE, 0));
            }
        }
        self.buttons = buttons & 7;
        send(&events);
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        let keys: Vec<INPUT> = self.held.drain(..).map(|key| virtual_key(key, false)).collect();
        send(&keys);
        if self.buttons != 0 {
            self.pointer(f64::NAN, f64::NAN, 0);
        }
    }
}

/// Whole notches' worth of what was scrolled, in Windows' wheel units, taken from it.
fn wheel(scrolled: &mut f64) -> i32 {
    if !scrolled.is_finite() {
        *scrolled = 0.0;
        return 0;
    }
    let units = (*scrolled / SCROLL_STEP * WHEEL_DELTA).trunc();
    *scrolled -= units / WHEEL_DELTA * SCROLL_STEP;
    units.clamp(-50.0 * WHEEL_DELTA, 50.0 * WHEEL_DELTA) as i32
}

/// A mouse event at `x`, `y` as parts of the primary display. A position that isn't a number
/// leaves the pointer where it is.
fn mouse(x: f64, y: f64, flags: u32, data: i32) -> INPUT {
    let at = |fraction: f64| if fraction.is_finite() { (fraction.clamp(0.0, 1.0) * 65535.0).round() as i32 } else { 0 };
    let flags = if x.is_finite() && y.is_finite() { flags } else { flags & !(MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE) };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: at(x), dy: at(y), mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

fn virtual_key((key, extended): (u16, bool), down: bool) -> INPUT {
    let mut flags = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard(key, 0, flags)
}

fn keyboard(key: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// Types the text as itself, whatever the keyboard's layout: Enter for a new line, Tab for a tab.
fn type_text(text: &str) {
    let mut events = Vec::new();
    for character in text.chars() {
        let key = match character {
            '\n' | '\r' => Some(0x0d),
            '\t' => Some(0x09),
            '\u{8}' => Some(0x08),
            _ => None,
        };
        if let Some(key) = key {
            events.extend([keyboard(key, 0, 0), keyboard(key, 0, KEYEVENTF_KEYUP)]);
            continue;
        }
        let mut units = [0u16; 2];
        for unit in character.encode_utf16(&mut units) {
            events.extend([
                keyboard(0, *unit, KEYEVENTF_UNICODE),
                keyboard(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ]);
        }
    }
    send(&events);
}

fn send(events: &[INPUT]) {
    if events.is_empty() {
        return;
    }
    let sent = unsafe { SendInput(events.len() as u32, events.as_ptr(), size_of::<INPUT>() as i32) };
    if sent as usize != events.len() {
        tracing::debug!("The screen's input was refused: {}", std::io::Error::last_os_error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_becomes_wheel_units_keeping_the_rest() {
        let mut scrolled = 50.0;
        assert_eq!(wheel(&mut scrolled), 150);
        assert!(scrolled.abs() < 1e-9);
        let mut scrolled = -10.0;
        assert_eq!(wheel(&mut scrolled), -30);
        let mut scrolled = f64::NAN;
        assert_eq!(wheel(&mut scrolled), 0);
    }

    #[test]
    fn a_colour_pointer_is_blended_over_the_screen() {
        let shape = Shape {
            width: 1,
            height: 1,
            hot_x: 0,
            hot_y: 0,
            kind: DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0,
            pitch: 4,
            data: vec![255, 255, 255, 255],
        };
        let pointer = Pointer { x: 1, y: 0, visible: true, changed: true, shape: Some(shape) };
        let mut picture = Picture { width: 2, height: 1, data: vec![0, 0, 0, 255, 0, 0, 0, 255] };
        pointer.draw(&mut picture);
        assert_eq!(picture.data, [0, 0, 0, 255, 255, 255, 255, 255]);
    }
}
