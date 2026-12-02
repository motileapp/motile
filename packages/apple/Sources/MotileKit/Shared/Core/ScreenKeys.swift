import Foundation

/// The physical keys of this device's keyboard by the names the server's screen takes them by: the
/// `code` of a web `KeyboardEvent`.
enum ScreenKeys {
    /// A Mac key, by its virtual key code (`kVK_…`).
    static func code(macKey keyCode: UInt16) -> String? {
        macKeys[keyCode]
    }

    /// A key of a hardware keyboard on iOS, by its HID usage (`UIKeyboardHIDUsage`).
    static func code(hidUsage usage: Int) -> String? {
        switch usage {
        case 0x04...0x1D: "Key" + String(UnicodeScalar(UInt8(usage - 0x04) + 65))
        case 0x1E...0x26: "Digit\(usage - 0x1D)"
        case 0x27: "Digit0"
        case 0x3A...0x45: "F\(usage - 0x39)"
        case 0x59...0x61: "Numpad\(usage - 0x58)"
        case 0x62: "Numpad0"
        default: hidKeys[usage]
        }
    }

    private static let hidKeys: [Int: String] = [
        0x28: "Enter", 0x29: "Escape", 0x2A: "Backspace", 0x2B: "Tab", 0x2C: "Space", 0x2D: "Minus", 0x2E: "Equal",
        0x2F: "BracketLeft", 0x30: "BracketRight", 0x31: "Backslash", 0x32: "Backslash", 0x33: "Semicolon", 0x34: "Quote",
        0x35: "Backquote", 0x36: "Comma", 0x37: "Period", 0x38: "Slash", 0x39: "CapsLock", 0x49: "Insert", 0x4A: "Home",
        0x4B: "PageUp", 0x4C: "Delete", 0x4D: "End", 0x4E: "PageDown", 0x4F: "ArrowRight", 0x50: "ArrowLeft", 0x51: "ArrowDown",
        0x52: "ArrowUp", 0x54: "NumpadDivide", 0x55: "NumpadMultiply", 0x56: "NumpadSubtract", 0x57: "NumpadAdd",
        0x58: "NumpadEnter", 0x63: "NumpadDecimal", 0x64: "IntlBackslash", 0xE0: "ControlLeft", 0xE1: "ShiftLeft",
        0xE2: "AltLeft", 0xE3: "MetaLeft", 0xE4: "ControlRight", 0xE5: "ShiftRight", 0xE6: "AltRight", 0xE7: "MetaRight",
    ]

    private static let macKeys: [UInt16: String] = [
        0x00: "KeyA", 0x01: "KeyS", 0x02: "KeyD", 0x03: "KeyF", 0x04: "KeyH", 0x05: "KeyG", 0x06: "KeyZ", 0x07: "KeyX",
        0x08: "KeyC", 0x09: "KeyV", 0x0A: "IntlBackslash", 0x0B: "KeyB", 0x0C: "KeyQ", 0x0D: "KeyW", 0x0E: "KeyE", 0x0F: "KeyR",
        0x10: "KeyY", 0x11: "KeyT", 0x12: "Digit1", 0x13: "Digit2", 0x14: "Digit3", 0x15: "Digit4", 0x16: "Digit6",
        0x17: "Digit5", 0x18: "Equal", 0x19: "Digit9", 0x1A: "Digit7", 0x1B: "Minus", 0x1C: "Digit8", 0x1D: "Digit0",
        0x1E: "BracketRight", 0x1F: "KeyO", 0x20: "KeyU", 0x21: "BracketLeft", 0x22: "KeyI", 0x23: "KeyP", 0x24: "Enter",
        0x25: "KeyL", 0x26: "KeyJ", 0x27: "Quote", 0x28: "KeyK", 0x29: "Semicolon", 0x2A: "Backslash", 0x2B: "Comma",
        0x2C: "Slash", 0x2D: "KeyN", 0x2E: "KeyM", 0x2F: "Period", 0x30: "Tab", 0x31: "Space", 0x32: "Backquote",
        0x33: "Backspace", 0x35: "Escape", 0x36: "MetaRight", 0x37: "MetaLeft", 0x38: "ShiftLeft", 0x39: "CapsLock",
        0x3A: "AltLeft", 0x3B: "ControlLeft", 0x3C: "ShiftRight", 0x3D: "AltRight", 0x3E: "ControlRight",
        0x41: "NumpadDecimal", 0x43: "NumpadMultiply", 0x45: "NumpadAdd", 0x4B: "NumpadDivide", 0x4C: "NumpadEnter",
        0x4E: "NumpadSubtract", 0x52: "Numpad0", 0x53: "Numpad1", 0x54: "Numpad2", 0x55: "Numpad3", 0x56: "Numpad4",
        0x57: "Numpad5", 0x58: "Numpad6", 0x59: "Numpad7", 0x5B: "Numpad8", 0x5C: "Numpad9", 0x60: "F5", 0x61: "F6",
        0x62: "F7", 0x63: "F3", 0x64: "F8", 0x65: "F9", 0x67: "F11", 0x6D: "F10", 0x6F: "F12", 0x72: "Insert",
        0x73: "Home", 0x74: "PageUp", 0x75: "Delete", 0x76: "F4", 0x77: "End", 0x78: "F2", 0x79: "PageDown", 0x7A: "F1",
        0x7B: "ArrowLeft", 0x7C: "ArrowRight", 0x7D: "ArrowDown", 0x7E: "ArrowUp",
    ]

    /// The modifier keys, each with the bit of the Mac's device flags that says it is down.
    static let macModifiers: [UInt16: UInt] = [
        0x38: 0x02, 0x3C: 0x04, 0x3B: 0x01, 0x3E: 0x2000, 0x3A: 0x20, 0x3D: 0x40, 0x37: 0x08, 0x36: 0x10,
    ]
}
