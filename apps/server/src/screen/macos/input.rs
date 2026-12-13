//! What the client does to the unlocked screen, posted as the Mac's own pointer and key events.

use std::time::{Duration, Instant};

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMainDisplayID,
    CGMouseButton, CGScrollEventUnit,
};

use super::super::keys;

/// Two presses closer than this, and this many points apart, are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const DOUBLE_CLICK_DISTANCE: f64 = 5.0;
/// The most UTF-16 units one key event types.
const TEXT_CHUNK: usize = 20;

/// The buttons as the client names them, with the Mac's events for each.
const BUTTONS: [(u8, CGMouseButton, CGEventType, CGEventType, CGEventType); 3] = [
    (1, CGMouseButton::Left, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGEventType::LeftMouseDragged),
    (4, CGMouseButton::Right, CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGEventType::RightMouseDragged),
    (2, CGMouseButton::Center, CGEventType::OtherMouseDown, CGEventType::OtherMouseUp, CGEventType::OtherMouseDragged),
];

#[derive(Default)]
pub struct Input {
    buttons: u8,
    at: Option<CGPoint>,
    click: Option<Click>,
    modifiers: Vec<String>,
    caps_lock: bool,
    scrolled: (f64, f64),
}

struct Click {
    button: u8,
    at: CGPoint,
    when: Instant,
    count: i64,
}

impl Input {
    pub fn pointer(&mut self, x: f64, y: f64, buttons: u8) {
        let at = on_screen(x, y);
        if self.at != Some(at) {
            self.move_to(at, self.buttons & buttons);
        }
        for (bit, button, _, up, _) in BUTTONS {
            if self.buttons & bit != 0 && buttons & bit == 0 {
                let count = self.click.as_ref().filter(|click| click.button == bit).map_or(1, |click| click.count);
                self.post_mouse(up, at, button, count);
            }
        }
        for (bit, button, down, _, _) in BUTTONS {
            if self.buttons & bit == 0 && buttons & bit != 0 {
                let count = self.click_count(bit, at);
                self.post_mouse(down, at, button, count);
            }
        }
        self.buttons = buttons;
    }

    /// Scrolls by `dx`, `dy` points at the pointer; a positive `dy` scrolls down.
    pub fn scroll(&mut self, x: f64, y: f64, dx: f64, dy: f64) {
        let at = on_screen(x, y);
        if self.at != Some(at) {
            self.move_to(at, self.buttons);
        }
        let (rest_x, rest_y) = (self.scrolled.0 - dx, self.scrolled.1 - dy);
        let (pixels_x, pixels_y) = (rest_x.trunc(), rest_y.trunc());
        self.scrolled = (rest_x - pixels_x, rest_y - pixels_y);
        if pixels_x == 0.0 && pixels_y == 0.0 {
            return;
        }
        let event =
            CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, pixels_y as i32, pixels_x as i32, 0);
        self.post(event);
    }

    pub fn key(&mut self, code: &str, down: bool) {
        let Some(keycode) = keys::mac_keycode(code) else { return };
        let modifier = modifier_flag(code);
        if let Some(flag) = modifier {
            self.modifiers.retain(|held| held != code);
            match (flag, down) {
                (CGEventFlags::MaskAlphaShift, true) => self.caps_lock = !self.caps_lock,
                (_, true) => self.modifiers.push(code.to_string()),
                (_, false) => {}
            }
        }
        let event = CGEvent::new_keyboard_event(None, keycode, down);
        if modifier.is_some() {
            CGEvent::set_type(event.as_deref(), CGEventType::FlagsChanged);
        }
        self.post(event);
    }

    /// Types `text` as it is, whatever the keyboard's layout.
    pub fn text(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        for chunk in units.chunks(TEXT_CHUNK) {
            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(None, 0, down);
                unsafe { CGEvent::keyboard_set_unicode_string(event.as_deref(), chunk.len() as _, chunk.as_ptr()) };
                let Some(event) = event else { continue };
                CGEvent::set_flags(Some(&event), CGEventFlags::empty());
                CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
            }
        }
    }

    /// Lets go of the buttons and keys the client still holds, so that none stays down after it.
    pub fn release(&mut self) {
        if self.buttons != 0 {
            let at = self.at.unwrap_or_else(|| on_screen(0.5, 0.5));
            let (x, y) = from_screen(at);
            self.pointer(x, y, 0);
        }
        for code in std::mem::take(&mut self.modifiers) {
            self.key(&code, false);
        }
    }

    fn move_to(&mut self, at: CGPoint, held: u8) {
        self.at = Some(at);
        let dragged = BUTTONS.iter().find(|(bit, ..)| held & bit != 0);
        let (kind, button) = match dragged {
            Some((_, button, _, _, dragged)) => (*dragged, *button),
            None => (CGEventType::MouseMoved, CGMouseButton::Left),
        };
        self.post_mouse(kind, at, button, 0);
    }

    fn click_count(&mut self, bit: u8, at: CGPoint) -> i64 {
        let now = Instant::now();
        let count = match &self.click {
            Some(click)
                if click.button == bit
                    && now.duration_since(click.when) < DOUBLE_CLICK
                    && (click.at.x - at.x).hypot(click.at.y - at.y) < DOUBLE_CLICK_DISTANCE =>
            {
                click.count + 1
            }
            _ => 1,
        };
        self.click = Some(Click { button: bit, at, when: now, count });
        count
    }

    fn post_mouse(&self, kind: CGEventType, at: CGPoint, button: CGMouseButton, clicks: i64) {
        let event = CGEvent::new_mouse_event(None, kind, at, button);
        if clicks > 0 {
            CGEvent::set_integer_value_field(event.as_deref(), CGEventField::MouseEventClickState, clicks);
        }
        self.post(event);
    }

    fn post(&self, event: Option<CFRetained<CGEvent>>) {
        let Some(event) = event else { return };
        CGEvent::set_flags(Some(&event), self.flags());
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    }

    fn flags(&self) -> CGEventFlags {
        let held = self.modifiers.iter().filter_map(|code| modifier_flag(code));
        let flags = held.fold(CGEventFlags::empty(), |flags, flag| flags | flag);
        match self.caps_lock {
            true => flags | CGEventFlags::MaskAlphaShift,
            false => flags,
        }
    }
}

fn modifier_flag(code: &str) -> Option<CGEventFlags> {
    match code {
        "ShiftLeft" | "ShiftRight" => Some(CGEventFlags::MaskShift),
        "ControlLeft" | "ControlRight" => Some(CGEventFlags::MaskControl),
        "AltLeft" | "AltRight" => Some(CGEventFlags::MaskAlternate),
        "MetaLeft" | "MetaRight" => Some(CGEventFlags::MaskCommand),
        "CapsLock" => Some(CGEventFlags::MaskAlphaShift),
        _ => None,
    }
}

/// A point of the picture, from 0 to 1 across it, on the main display in global points.
fn on_screen(x: f64, y: f64) -> CGPoint {
    let bounds = CGDisplayBounds(CGMainDisplayID());
    CGPoint {
        x: bounds.origin.x + x.clamp(0.0, 1.0) * (bounds.size.width - 1.0).max(0.0),
        y: bounds.origin.y + y.clamp(0.0, 1.0) * (bounds.size.height - 1.0).max(0.0),
    }
}

fn from_screen(at: CGPoint) -> (f64, f64) {
    let bounds = CGDisplayBounds(CGMainDisplayID());
    let (width, height) = ((bounds.size.width - 1.0).max(1.0), (bounds.size.height - 1.0).max(1.0));
    ((at.x - bounds.origin.x) / width, (at.y - bounds.origin.y) / height)
}

/// Where the Mac's pointer is now, in global points.
pub fn pointer_location() -> CGPoint {
    let event = CGEvent::new(None);
    CGEvent::location(event.as_deref())
}

/// Where the Mac's pointer is now, as parts of the picture.
pub fn pointer_place() -> (f64, f64) {
    from_screen(pointer_location())
}
