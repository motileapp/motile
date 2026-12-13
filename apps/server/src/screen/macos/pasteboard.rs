//! The Mac's general pasteboard, shared with the client watching its screen as text.

use std::sync::Mutex;

use motile_protocol::screen::MAX_CLIPBOARD;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// Follows what is copied on the Mac, and copies there what the client sends.
pub struct Pasteboard {
    /// The change count last seen, or set by the client.
    seen: Mutex<isize>,
}

impl Pasteboard {
    pub fn new() -> Self {
        Self { seen: Mutex::new(NSPasteboard::generalPasteboard().changeCount()) }
    }

    /// The text copied on the Mac since it last looked, other than by `copy`.
    pub fn copied(&self) -> Option<String> {
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let pasteboard = NSPasteboard::generalPasteboard();
        let count = pasteboard.changeCount();
        if count == *seen {
            return None;
        }
        *seen = count;
        let text = pasteboard.stringForType(unsafe { NSPasteboardTypeString })?.to_string();
        (text.len() <= MAX_CLIPBOARD).then_some(text)
    }

    /// Makes `text` what the Mac has copied.
    pub fn copy(&self, text: &str) {
        if text.len() > MAX_CLIPBOARD {
            return;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        *seen = pasteboard.changeCount();
    }
}
