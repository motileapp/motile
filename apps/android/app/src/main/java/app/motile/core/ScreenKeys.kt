package app.motile.core

import android.view.KeyEvent

/**
 * The physical keys of this device's keyboard by the names the server's screen takes them by: the
 * `code` of a web `KeyboardEvent`. A keyboard with keys says where a key is by its Linux scan code;
 * a key with none, as a screen's keyboard sends, goes by its Android key code.
 */
object ScreenKeys {
    fun code(scanCode: Int, keyCode: Int): String? = scanCodes[scanCode] ?: keyCodes[keyCode]

    private val scanCodes: Map<Int, String> = buildMap {
        "QWERTYUIOP".forEachIndexed { index, letter -> put(16 + index, "Key$letter") }
        "ASDFGHJKL".forEachIndexed { index, letter -> put(30 + index, "Key$letter") }
        "ZXCVBNM".forEachIndexed { index, letter -> put(44 + index, "Key$letter") }
        for (digit in 1..9) put(1 + digit, "Digit$digit")
        put(11, "Digit0")
        for (number in 1..10) put(58 + number, "F$number")
        put(87, "F11")
        put(88, "F12")
        listOf(79 to 1, 80 to 2, 81 to 3, 75 to 4, 76 to 5, 77 to 6, 71 to 7, 72 to 8, 73 to 9, 82 to 0).forEach { (scan, digit) -> put(scan, "Numpad$digit") }
        putAll(
            mapOf(
                1 to "Escape", 12 to "Minus", 13 to "Equal", 14 to "Backspace", 15 to "Tab", 26 to "BracketLeft", 27 to "BracketRight",
                28 to "Enter", 29 to "ControlLeft", 39 to "Semicolon", 40 to "Quote", 41 to "Backquote", 42 to "ShiftLeft", 43 to "Backslash",
                51 to "Comma", 52 to "Period", 53 to "Slash", 54 to "ShiftRight", 55 to "NumpadMultiply", 56 to "AltLeft", 57 to "Space",
                58 to "CapsLock", 74 to "NumpadSubtract", 78 to "NumpadAdd", 83 to "NumpadDecimal", 86 to "IntlBackslash", 96 to "NumpadEnter",
                97 to "ControlRight", 98 to "NumpadDivide", 100 to "AltRight", 102 to "Home", 103 to "ArrowUp", 104 to "PageUp", 105 to "ArrowLeft",
                106 to "ArrowRight", 107 to "End", 108 to "ArrowDown", 109 to "PageDown", 110 to "Insert", 111 to "Delete", 125 to "MetaLeft",
                126 to "MetaRight",
            ),
        )
    }

    private val keyCodes: Map<Int, String> = buildMap {
        for (letter in 'A'..'Z') put(KeyEvent.KEYCODE_A + (letter - 'A'), "Key$letter")
        for (digit in 0..9) put(KeyEvent.KEYCODE_0 + digit, "Digit$digit")
        for (number in 1..12) put(KeyEvent.KEYCODE_F1 + number - 1, "F$number")
        for (digit in 0..9) put(KeyEvent.KEYCODE_NUMPAD_0 + digit, "Numpad$digit")
        putAll(
            mapOf(
                KeyEvent.KEYCODE_ENTER to "Enter", KeyEvent.KEYCODE_ESCAPE to "Escape", KeyEvent.KEYCODE_DEL to "Backspace",
                KeyEvent.KEYCODE_FORWARD_DEL to "Delete", KeyEvent.KEYCODE_TAB to "Tab", KeyEvent.KEYCODE_SPACE to "Space",
                KeyEvent.KEYCODE_MINUS to "Minus", KeyEvent.KEYCODE_EQUALS to "Equal", KeyEvent.KEYCODE_LEFT_BRACKET to "BracketLeft",
                KeyEvent.KEYCODE_RIGHT_BRACKET to "BracketRight", KeyEvent.KEYCODE_BACKSLASH to "Backslash", KeyEvent.KEYCODE_SEMICOLON to "Semicolon",
                KeyEvent.KEYCODE_APOSTROPHE to "Quote", KeyEvent.KEYCODE_GRAVE to "Backquote", KeyEvent.KEYCODE_COMMA to "Comma",
                KeyEvent.KEYCODE_PERIOD to "Period", KeyEvent.KEYCODE_SLASH to "Slash", KeyEvent.KEYCODE_CAPS_LOCK to "CapsLock",
                KeyEvent.KEYCODE_INSERT to "Insert", KeyEvent.KEYCODE_MOVE_HOME to "Home", KeyEvent.KEYCODE_MOVE_END to "End",
                KeyEvent.KEYCODE_PAGE_UP to "PageUp", KeyEvent.KEYCODE_PAGE_DOWN to "PageDown", KeyEvent.KEYCODE_DPAD_LEFT to "ArrowLeft",
                KeyEvent.KEYCODE_DPAD_RIGHT to "ArrowRight", KeyEvent.KEYCODE_DPAD_UP to "ArrowUp", KeyEvent.KEYCODE_DPAD_DOWN to "ArrowDown",
                KeyEvent.KEYCODE_SHIFT_LEFT to "ShiftLeft", KeyEvent.KEYCODE_SHIFT_RIGHT to "ShiftRight", KeyEvent.KEYCODE_CTRL_LEFT to "ControlLeft",
                KeyEvent.KEYCODE_CTRL_RIGHT to "ControlRight", KeyEvent.KEYCODE_ALT_LEFT to "AltLeft", KeyEvent.KEYCODE_ALT_RIGHT to "AltRight",
                KeyEvent.KEYCODE_META_LEFT to "MetaLeft", KeyEvent.KEYCODE_META_RIGHT to "MetaRight", KeyEvent.KEYCODE_NUMPAD_DOT to "NumpadDecimal",
                KeyEvent.KEYCODE_NUMPAD_ADD to "NumpadAdd", KeyEvent.KEYCODE_NUMPAD_SUBTRACT to "NumpadSubtract",
                KeyEvent.KEYCODE_NUMPAD_MULTIPLY to "NumpadMultiply", KeyEvent.KEYCODE_NUMPAD_DIVIDE to "NumpadDivide",
                KeyEvent.KEYCODE_NUMPAD_ENTER to "NumpadEnter",
            ),
        )
    }
}
