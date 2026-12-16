//! Keys as the clients name them, the `code` of a web `KeyboardEvent`, in what each screen takes:
//! a Mac's virtual key codes, Linux's evdev codes (an X server's key code is 8 more), the X11
//! keysyms that VNC sends, as on a US keyboard, and Windows' virtual keys.

/// (code, Mac virtual key code, evdev code, X11 keysym unshifted)
const KEYS: &[(&str, u16, u16, u32)] = &[
    ("KeyA", 0x00, 30, 0x61),
    ("KeyB", 0x0b, 48, 0x62),
    ("KeyC", 0x08, 46, 0x63),
    ("KeyD", 0x02, 32, 0x64),
    ("KeyE", 0x0e, 18, 0x65),
    ("KeyF", 0x03, 33, 0x66),
    ("KeyG", 0x05, 34, 0x67),
    ("KeyH", 0x04, 35, 0x68),
    ("KeyI", 0x22, 23, 0x69),
    ("KeyJ", 0x26, 36, 0x6a),
    ("KeyK", 0x28, 37, 0x6b),
    ("KeyL", 0x25, 38, 0x6c),
    ("KeyM", 0x2e, 50, 0x6d),
    ("KeyN", 0x2d, 49, 0x6e),
    ("KeyO", 0x1f, 24, 0x6f),
    ("KeyP", 0x23, 25, 0x70),
    ("KeyQ", 0x0c, 16, 0x71),
    ("KeyR", 0x0f, 19, 0x72),
    ("KeyS", 0x01, 31, 0x73),
    ("KeyT", 0x11, 20, 0x74),
    ("KeyU", 0x20, 22, 0x75),
    ("KeyV", 0x09, 47, 0x76),
    ("KeyW", 0x0d, 17, 0x77),
    ("KeyX", 0x07, 45, 0x78),
    ("KeyY", 0x10, 21, 0x79),
    ("KeyZ", 0x06, 44, 0x7a),
    ("Digit1", 0x12, 2, 0x31),
    ("Digit2", 0x13, 3, 0x32),
    ("Digit3", 0x14, 4, 0x33),
    ("Digit4", 0x15, 5, 0x34),
    ("Digit5", 0x17, 6, 0x35),
    ("Digit6", 0x16, 7, 0x36),
    ("Digit7", 0x1a, 8, 0x37),
    ("Digit8", 0x1c, 9, 0x38),
    ("Digit9", 0x19, 10, 0x39),
    ("Digit0", 0x1d, 11, 0x30),
    ("Enter", 0x24, 28, 0xff0d),
    ("Escape", 0x35, 1, 0xff1b),
    ("Backspace", 0x33, 14, 0xff08),
    ("Tab", 0x30, 15, 0xff09),
    ("Space", 0x31, 57, 0x20),
    ("Minus", 0x1b, 12, 0x2d),
    ("Equal", 0x18, 13, 0x3d),
    ("BracketLeft", 0x21, 26, 0x5b),
    ("BracketRight", 0x1e, 27, 0x5d),
    ("Backslash", 0x2a, 43, 0x5c),
    ("Semicolon", 0x29, 39, 0x3b),
    ("Quote", 0x27, 40, 0x27),
    ("Backquote", 0x32, 41, 0x60),
    ("Comma", 0x2b, 51, 0x2c),
    ("Period", 0x2f, 52, 0x2e),
    ("Slash", 0x2c, 53, 0x2f),
    ("IntlBackslash", 0x0a, 86, 0x3c),
    ("CapsLock", 0x39, 58, 0xffe5),
    ("F1", 0x7a, 59, 0xffbe),
    ("F2", 0x78, 60, 0xffbf),
    ("F3", 0x63, 61, 0xffc0),
    ("F4", 0x76, 62, 0xffc1),
    ("F5", 0x60, 63, 0xffc2),
    ("F6", 0x61, 64, 0xffc3),
    ("F7", 0x62, 65, 0xffc4),
    ("F8", 0x64, 66, 0xffc5),
    ("F9", 0x65, 67, 0xffc6),
    ("F10", 0x6d, 68, 0xffc7),
    ("F11", 0x67, 87, 0xffc8),
    ("F12", 0x6f, 88, 0xffc9),
    ("Insert", 0x72, 110, 0xff63),
    ("Delete", 0x75, 111, 0xffff),
    ("Home", 0x73, 102, 0xff50),
    ("End", 0x77, 107, 0xff57),
    ("PageUp", 0x74, 104, 0xff55),
    ("PageDown", 0x79, 109, 0xff56),
    ("ArrowLeft", 0x7b, 105, 0xff51),
    ("ArrowRight", 0x7c, 106, 0xff53),
    ("ArrowUp", 0x7e, 103, 0xff52),
    ("ArrowDown", 0x7d, 108, 0xff54),
    ("ShiftLeft", 0x38, 42, 0xffe1),
    ("ShiftRight", 0x3c, 54, 0xffe2),
    ("ControlLeft", 0x3b, 29, 0xffe3),
    ("ControlRight", 0x3e, 97, 0xffe4),
    ("AltLeft", 0x3a, 56, 0xffe9),
    ("AltRight", 0x3d, 100, 0xffea),
    ("MetaLeft", 0x37, 125, 0xffe7),
    ("MetaRight", 0x36, 126, 0xffe8),
    ("Numpad0", 0x52, 82, 0xffb0),
    ("Numpad1", 0x53, 79, 0xffb1),
    ("Numpad2", 0x54, 80, 0xffb2),
    ("Numpad3", 0x55, 81, 0xffb3),
    ("Numpad4", 0x56, 75, 0xffb4),
    ("Numpad5", 0x57, 76, 0xffb5),
    ("Numpad6", 0x58, 77, 0xffb6),
    ("Numpad7", 0x59, 71, 0xffb7),
    ("Numpad8", 0x5b, 72, 0xffb8),
    ("Numpad9", 0x5c, 73, 0xffb9),
    ("NumpadDecimal", 0x41, 83, 0xffae),
    ("NumpadAdd", 0x45, 78, 0xffab),
    ("NumpadSubtract", 0x4e, 74, 0xffad),
    ("NumpadMultiply", 0x43, 55, 0xffaa),
    ("NumpadDivide", 0x4b, 98, 0xffaf),
    ("NumpadEnter", 0x4c, 96, 0xff8d),
];

fn find(code: &str) -> Option<&'static (&'static str, u16, u16, u32)> {
    KEYS.iter().find(|(name, ..)| *name == code)
}

/// The Mac's virtual key code of a key.
pub fn mac_keycode(code: &str) -> Option<u16> {
    find(code).map(|key| key.1)
}

/// Linux's evdev code of a key: an X server's key code for it is 8 more.
pub fn evdev(code: &str) -> Option<u16> {
    find(code).map(|key| key.2)
}

/// Windows' virtual key of a key, and whether it is one of the extended keys, which `SendInput` is
/// told of so that an arrow isn't taken for the number pad's.
pub fn windows_key(code: &str) -> Option<(u16, bool)> {
    if let Some(letter) = code.strip_prefix("Key").filter(|letter| letter.len() == 1) {
        return letter.bytes().next().filter(u8::is_ascii_uppercase).map(|letter| (u16::from(letter), false));
    }
    if let Some(digit) = code.strip_prefix("Digit").filter(|digit| digit.len() == 1) {
        return digit.bytes().next().filter(u8::is_ascii_digit).map(|digit| (u16::from(digit), false));
    }
    if let Some(digit) =
        code.strip_prefix("Numpad").and_then(|digit| digit.parse::<u16>().ok()).filter(|digit| *digit <= 9)
    {
        return Some((0x60 + digit, false));
    }
    if let Some(number) =
        code.strip_prefix('F').and_then(|number| number.parse::<u16>().ok()).filter(|number| (1..=12).contains(number))
    {
        return Some((0x6f + number, false));
    }
    let key = match code {
        "Enter" => (0x0d, false),
        "Escape" => (0x1b, false),
        "Backspace" => (0x08, false),
        "Tab" => (0x09, false),
        "Space" => (0x20, false),
        "Minus" => (0xbd, false),
        "Equal" => (0xbb, false),
        "BracketLeft" => (0xdb, false),
        "BracketRight" => (0xdd, false),
        "Backslash" => (0xdc, false),
        "Semicolon" => (0xba, false),
        "Quote" => (0xde, false),
        "Backquote" => (0xc0, false),
        "Comma" => (0xbc, false),
        "Period" => (0xbe, false),
        "Slash" => (0xbf, false),
        "IntlBackslash" => (0xe2, false),
        "CapsLock" => (0x14, false),
        "Insert" => (0x2d, true),
        "Delete" => (0x2e, true),
        "Home" => (0x24, true),
        "End" => (0x23, true),
        "PageUp" => (0x21, true),
        "PageDown" => (0x22, true),
        "ArrowLeft" => (0x25, true),
        "ArrowUp" => (0x26, true),
        "ArrowRight" => (0x27, true),
        "ArrowDown" => (0x28, true),
        "ShiftLeft" => (0xa0, false),
        "ShiftRight" => (0xa1, false),
        "ControlLeft" => (0xa2, false),
        "ControlRight" => (0xa3, true),
        "AltLeft" => (0xa4, false),
        "AltRight" => (0xa5, true),
        "MetaLeft" => (0x5b, true),
        "MetaRight" => (0x5c, true),
        "NumpadDecimal" => (0x6e, false),
        "NumpadAdd" => (0x6b, false),
        "NumpadSubtract" => (0x6d, false),
        "NumpadMultiply" => (0x6a, false),
        "NumpadDivide" => (0x6f, true),
        "NumpadEnter" => (0x0d, true),
        _ => return None,
    };
    Some(key)
}

/// The X11 keysym a key gives without Shift, which VNC sends.
pub fn keysym(code: &str) -> Option<u32> {
    find(code).map(|key| key.3)
}

/// The keysym of a typed character: Latin-1 as itself, the rest as Unicode keysyms.
pub fn char_keysym(character: char) -> u32 {
    match character {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        '\u{8}' => 0xff08,
        ' '..='~' | '\u{a0}'..='\u{ff}' => character as u32,
        other => 0x0100_0000 + other as u32,
    }
}

/// The key that types `character` on a US keyboard, and whether Shift is held for it.
pub fn us_key(character: char) -> Option<(&'static str, bool)> {
    const SHIFTED: &[(char, char)] = &[
        ('!', '1'),
        ('@', '2'),
        ('#', '3'),
        ('$', '4'),
        ('%', '5'),
        ('^', '6'),
        ('&', '7'),
        ('*', '8'),
        ('(', '9'),
        (')', '0'),
        ('_', '-'),
        ('+', '='),
        ('{', '['),
        ('}', ']'),
        ('|', '\\'),
        (':', ';'),
        ('"', '\''),
        ('~', '`'),
        ('<', ','),
        ('>', '.'),
        ('?', '/'),
    ];
    let (base, shift) = match character {
        'A'..='Z' => (character.to_ascii_lowercase(), true),
        _ => match SHIFTED.iter().find(|(shifted, _)| *shifted == character) {
            Some((_, base)) => (*base, true),
            None => (character, false),
        },
    };
    let keysym = char_keysym(base);
    KEYS.iter().find(|key| key.3 == keysym).map(|key| (key.0, shift))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_characters_find_their_keys() {
        assert_eq!(us_key('a'), Some(("KeyA", false)));
        assert_eq!(us_key('A'), Some(("KeyA", true)));
        assert_eq!(us_key('?'), Some(("Slash", true)));
        assert_eq!(us_key(' '), Some(("Space", false)));
        assert_eq!(us_key('é'), None);
        assert_eq!(char_keysym('é'), 0xe9);
        assert_eq!(char_keysym('€'), 0x0100_20ac);
    }

    #[test]
    fn every_key_has_a_windows_virtual_key() {
        for (code, ..) in KEYS {
            assert!(windows_key(code).is_some(), "{code}");
        }
        assert_eq!(windows_key("KeyA"), Some((0x41, false)));
        assert_eq!(windows_key("Digit0"), Some((0x30, false)));
        assert_eq!(windows_key("F12"), Some((0x7b, false)));
        assert_eq!(windows_key("Numpad7"), Some((0x67, false)));
        assert_eq!(windows_key("ArrowUp"), Some((0x26, true)));
        assert_eq!(windows_key("Keya"), None);
    }
}
