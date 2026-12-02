//! The keys of this keyboard by the names the server's screen takes them by: the `code` of a web
//! `KeyboardEvent`, which names the key's place, not what it types.

use gpui_kit::Modifiers;

const LETTERS: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN",
    "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
];
const DIGITS: [&str; 10] =
    ["Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9"];
const FUNCTIONS: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];

/// The keys GPUI names by a word, and the signs, typed with and without Shift on a US keyboard.
const NAMED: &[(&str, &str)] = &[
    ("enter", "Enter"),
    ("escape", "Escape"),
    ("backspace", "Backspace"),
    ("tab", "Tab"),
    ("space", "Space"),
    (" ", "Space"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
    ("capslock", "CapsLock"),
    ("-", "Minus"),
    ("_", "Minus"),
    ("=", "Equal"),
    ("+", "Equal"),
    ("[", "BracketLeft"),
    ("{", "BracketLeft"),
    ("]", "BracketRight"),
    ("}", "BracketRight"),
    ("\\", "Backslash"),
    ("|", "Backslash"),
    (";", "Semicolon"),
    (":", "Semicolon"),
    ("'", "Quote"),
    ("\"", "Quote"),
    ("`", "Backquote"),
    ("~", "Backquote"),
    (",", "Comma"),
    ("<", "Comma"),
    (".", "Period"),
    (">", "Period"),
    ("/", "Slash"),
    ("?", "Slash"),
    ("§", "IntlBackslash"),
    ("±", "IntlBackslash"),
];

/// The digits' signs with Shift, from 0 to 9.
const SHIFTED_DIGITS: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];

/// A key as GPUI names it, by where it is on a US keyboard: what GPUI says off the Mac, where the
/// system's own key codes aren't at hand.
pub fn code_of_key(key: &str) -> Option<&'static str> {
    if let Some((_, code)) = NAMED.iter().find(|(name, _)| *name == key) {
        return Some(code);
    }
    if let Some(number) = key.strip_prefix('f').and_then(|number| number.parse::<usize>().ok()) {
        return FUNCTIONS.get(number.checked_sub(1)?).copied();
    }
    let mut chars = key.chars();
    let (Some(typed), None) = (chars.next(), chars.next()) else { return None };
    if typed.is_ascii_alphabetic() {
        return Some(LETTERS[(typed.to_ascii_lowercase() as u8 - b'a') as usize]);
    }
    if let Some(digit) = typed.to_digit(10) {
        return Some(DIGITS[digit as usize]);
    }
    SHIFTED_DIGITS.iter().position(|sign| *sign == typed).map(|digit| DIGITS[digit])
}

/// A Mac key, by its virtual key code (`kVK_…`).
pub fn code_of_mac_key(key_code: u16) -> Option<&'static str> {
    MAC_KEYS.iter().find(|(code, _)| *code == key_code).map(|(_, name)| *name)
}

/// Whether the Mac's modifier key is down, by the bit of its device flags that says so, or when
/// the event has neither side's bit, as one another program posted, by whether its family is held.
pub fn mac_modifier_down(key_code: u16, device_flags: u64, modifiers: Modifiers) -> Option<bool> {
    let bit = |key: u16| MAC_MODIFIERS.iter().find(|(code, _)| *code == key).map(|(_, bit)| *bit);
    let (left, right, held) = match code_of_mac_key(key_code)? {
        "ShiftLeft" | "ShiftRight" => (0x38, 0x3C, modifiers.shift),
        "ControlLeft" | "ControlRight" => (0x3B, 0x3E, modifiers.control),
        "AltLeft" | "AltRight" => (0x3A, 0x3D, modifiers.alt),
        "MetaLeft" | "MetaRight" => (0x37, 0x36, modifiers.platform),
        _ => return None,
    };
    let sides = bit(left)? | bit(right)?;
    if device_flags & sides == 0 {
        return Some(held);
    }
    Some(device_flags & bit(key_code)? != 0)
}

/// The modifier keys that went down or up between the two, as their left keys: what GPUI says
/// off the Mac, which can't tell the sides apart.
pub fn modifier_changes(before: Modifiers, after: Modifiers) -> Vec<(&'static str, bool)> {
    [
        (before.shift, after.shift, "ShiftLeft"),
        (before.control, after.control, "ControlLeft"),
        (before.alt, after.alt, "AltLeft"),
        (before.platform, after.platform, "MetaLeft"),
    ]
    .into_iter()
    .filter(|(was, is, _)| was != is)
    .map(|(_, is, code)| (code, is))
    .collect()
}

const MAC_KEYS: &[(u16, &str)] = &[
    (0x00, "KeyA"),
    (0x01, "KeyS"),
    (0x02, "KeyD"),
    (0x03, "KeyF"),
    (0x04, "KeyH"),
    (0x05, "KeyG"),
    (0x06, "KeyZ"),
    (0x07, "KeyX"),
    (0x08, "KeyC"),
    (0x09, "KeyV"),
    (0x0A, "IntlBackslash"),
    (0x0B, "KeyB"),
    (0x0C, "KeyQ"),
    (0x0D, "KeyW"),
    (0x0E, "KeyE"),
    (0x0F, "KeyR"),
    (0x10, "KeyY"),
    (0x11, "KeyT"),
    (0x12, "Digit1"),
    (0x13, "Digit2"),
    (0x14, "Digit3"),
    (0x15, "Digit4"),
    (0x16, "Digit6"),
    (0x17, "Digit5"),
    (0x18, "Equal"),
    (0x19, "Digit9"),
    (0x1A, "Digit7"),
    (0x1B, "Minus"),
    (0x1C, "Digit8"),
    (0x1D, "Digit0"),
    (0x1E, "BracketRight"),
    (0x1F, "KeyO"),
    (0x20, "KeyU"),
    (0x21, "BracketLeft"),
    (0x22, "KeyI"),
    (0x23, "KeyP"),
    (0x24, "Enter"),
    (0x25, "KeyL"),
    (0x26, "KeyJ"),
    (0x27, "Quote"),
    (0x28, "KeyK"),
    (0x29, "Semicolon"),
    (0x2A, "Backslash"),
    (0x2B, "Comma"),
    (0x2C, "Slash"),
    (0x2D, "KeyN"),
    (0x2E, "KeyM"),
    (0x2F, "Period"),
    (0x30, "Tab"),
    (0x31, "Space"),
    (0x32, "Backquote"),
    (0x33, "Backspace"),
    (0x35, "Escape"),
    (0x36, "MetaRight"),
    (0x37, "MetaLeft"),
    (0x38, "ShiftLeft"),
    (0x39, "CapsLock"),
    (0x3A, "AltLeft"),
    (0x3B, "ControlLeft"),
    (0x3C, "ShiftRight"),
    (0x3D, "AltRight"),
    (0x3E, "ControlRight"),
    (0x41, "NumpadDecimal"),
    (0x43, "NumpadMultiply"),
    (0x45, "NumpadAdd"),
    (0x4B, "NumpadDivide"),
    (0x4C, "NumpadEnter"),
    (0x4E, "NumpadSubtract"),
    (0x52, "Numpad0"),
    (0x53, "Numpad1"),
    (0x54, "Numpad2"),
    (0x55, "Numpad3"),
    (0x56, "Numpad4"),
    (0x57, "Numpad5"),
    (0x58, "Numpad6"),
    (0x59, "Numpad7"),
    (0x5B, "Numpad8"),
    (0x5C, "Numpad9"),
    (0x60, "F5"),
    (0x61, "F6"),
    (0x62, "F7"),
    (0x63, "F3"),
    (0x64, "F8"),
    (0x65, "F9"),
    (0x67, "F11"),
    (0x6D, "F10"),
    (0x6F, "F12"),
    (0x72, "Insert"),
    (0x73, "Home"),
    (0x74, "PageUp"),
    (0x75, "Delete"),
    (0x76, "F4"),
    (0x77, "End"),
    (0x78, "F2"),
    (0x79, "PageDown"),
    (0x7A, "F1"),
    (0x7B, "ArrowLeft"),
    (0x7C, "ArrowRight"),
    (0x7D, "ArrowDown"),
    (0x7E, "ArrowUp"),
];

/// The modifier keys, each with the bit of the Mac's device flags (`NX_DEVICE…KEYMASK`) that says
/// it is down.
const MAC_MODIFIERS: &[(u16, u64)] =
    &[(0x38, 0x02), (0x3C, 0x04), (0x3B, 0x01), (0x3E, 0x2000), (0x3A, 0x20), (0x3D, 0x40), (0x37, 0x08), (0x36, 0x10)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_gpui_names_them_are_named_by_their_place() {
        let named = |keys: &[&str]| keys.iter().map(|key| code_of_key(key)).collect::<Vec<_>>();
        assert_eq!(
            named(&["a", "Z", "7", "&", "-", "_", "?", "enter", "space", "left", "f1", "f12", "f13", "é"]),
            [
                Some("KeyA"),
                Some("KeyZ"),
                Some("Digit7"),
                Some("Digit7"),
                Some("Minus"),
                Some("Minus"),
                Some("Slash"),
                Some("Enter"),
                Some("Space"),
                Some("ArrowLeft"),
                Some("F1"),
                Some("F12"),
                None,
                None
            ]
        );
    }

    #[test]
    fn mac_keys_are_named_by_their_code() {
        assert_eq!(code_of_mac_key(0x00), Some("KeyA"));
        assert_eq!(code_of_mac_key(0x24), Some("Enter"));
        assert_eq!(code_of_mac_key(0x36), Some("MetaRight"));
        assert_eq!(code_of_mac_key(0x0A), Some("IntlBackslash"));
        assert_eq!(code_of_mac_key(0x7E), Some("ArrowUp"));
        assert_eq!(code_of_mac_key(0x3F), None);
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(mac_modifier_down(0x3C, 0x04, shift), Some(true));
        assert_eq!(mac_modifier_down(0x3C, 0x02, shift), Some(false));
        assert_eq!(mac_modifier_down(0x38, 0, shift), Some(true));
        assert_eq!(mac_modifier_down(0x38, 0, Modifiers::default()), Some(false));
        assert_eq!(mac_modifier_down(0x00, 0, shift), None);
    }

    #[test]
    fn modifiers_that_change_go_down_or_up_as_their_left_keys() {
        let before = Modifiers { shift: true, platform: true, ..Default::default() };
        let after = Modifiers { control: true, platform: true, ..Default::default() };
        assert_eq!(modifier_changes(before, after), [("ShiftLeft", false), ("ControlLeft", true)]);
        assert!(modifier_changes(after, after).is_empty());
    }
}
