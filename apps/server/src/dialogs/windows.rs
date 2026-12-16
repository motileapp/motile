//! Windows' dialogs that hold up a command: the credential prompts Windows Security shows, found
//! among the top-level windows by their class. A UAC prompt shows on the secure desktop instead,
//! which no process of the user's sees: the screen shows it locked.

use motile_protocol::wire::{Area, DialogKind};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, GetWindowRect, GetWindowTextW, IsWindowVisible, SM_CXSCREEN,
    SM_CYSCREEN,
};

use super::Window;

/// The classes of the windows that show the system's dialogs, and what each shows.
const CLASSES: [(&str, DialogKind); 1] = [("Credential Dialog Xaml Host", DialogKind::Password)];
/// Smaller than this, in pixels, a window of theirs is no dialog.
const SMALLEST: i32 = 80;

pub fn windows() -> Vec<Window> {
    let mut found: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect), (&raw mut found) as LPARAM) };
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    found.into_iter().filter_map(|window| dialog(window, width, height)).collect()
}

unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> windows_sys::core::BOOL {
    let found = unsafe { &mut *(found as *mut Vec<HWND>) };
    if unsafe { IsWindowVisible(window) } != 0 {
        found.push(window);
    }
    1
}

fn dialog(window: HWND, width: i32, height: i32) -> Option<Window> {
    let class = class(window)?;
    let kind = CLASSES.iter().find(|(name, _)| *name == class)?.1;
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return None;
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w < SMALLEST || h < SMALLEST {
        return None;
    }
    let area = Area {
        x: f64::from(rect.left) / f64::from(width),
        y: f64::from(rect.top) / f64::from(height),
        width: f64::from(w) / f64::from(width),
        height: f64::from(h) / f64::from(height),
    };
    Some(Window { id: window as usize as u32, kind, area })
}

fn class(window: HWND) -> Option<String> {
    let mut buffer = [0u16; 128];
    let length = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    (length > 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
}

/// What the dialog says: its title, as its text is drawn by XAML that no window holds.
pub fn text(id: u32) -> Option<Vec<String>> {
    let found = windows().into_iter().any(|window| window.id == id);
    if !found {
        return None;
    }
    let window = id as usize as HWND;
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    (length > 0).then(|| vec![String::from_utf16_lossy(&buffer[..length as usize])])
}
