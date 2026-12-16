//! Windows' clipboard: what is copied on the server is told to the clients, and what a client
//! copies is put on it. Its text is read when its sequence number changes.

use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};

/// The clipboard's sequence number after the last copy of a client's, which isn't told back.
static OURS: AtomicU32 = AtomicU32::new(0);

pub struct Watch {
    seen: u32,
}

impl Watch {
    /// Starts from what is copied now, which the clients aren't told.
    pub fn new() -> Self {
        Self { seen: unsafe { GetClipboardSequenceNumber() } }
    }

    /// The text copied since it last looked, unless a client copied it.
    pub fn changed(&mut self) -> Option<String> {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == self.seen {
            return None;
        }
        self.seen = sequence;
        if sequence == OURS.load(Ordering::Relaxed) {
            return None;
        }
        read()
    }
}

fn read() -> Option<String> {
    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return None;
    }
    let text = (|| {
        let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
        if handle.is_null() {
            return None;
        }
        let locked = unsafe { GlobalLock(handle) }.cast::<u16>();
        if locked.is_null() {
            return None;
        }
        let length = (0..).take_while(|at| unsafe { *locked.add(*at) } != 0).count();
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(locked, length) });
        unsafe { GlobalUnlock(handle) };
        Some(text)
    })();
    unsafe { CloseClipboard() };
    text
}

/// Puts the text on the clipboard. The clipboard is owned by a window made for it and destroyed
/// at once, so no app that empties it later waits on this thread.
pub fn copy(text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let owner = unsafe {
        CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if owner.is_null() {
        return;
    }
    if !put(owner, &units) {
        tracing::debug!("The client's copy couldn't be put on the clipboard.");
    }
    unsafe { DestroyWindow(owner) };
}

fn put(owner: HWND, units: &[u16]) -> bool {
    if unsafe { OpenClipboard(owner) } == 0 {
        return false;
    }
    let put = (|| {
        unsafe { EmptyClipboard() };
        let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) };
        if memory.is_null() {
            return false;
        }
        let locked = unsafe { GlobalLock(memory) }.cast::<u16>();
        if locked.is_null() {
            unsafe { GlobalFree(memory) };
            return false;
        }
        unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), locked, units.len()) };
        unsafe { GlobalUnlock(memory) };
        if unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), memory as HANDLE) }.is_null() {
            unsafe { GlobalFree(memory) };
            return false;
        }
        true
    })();
    unsafe { CloseClipboard() };
    if put {
        OURS.store(unsafe { GetClipboardSequenceNumber() }, Ordering::Relaxed);
    }
    put
}
