//! What a client's keys, pastes and scrolls are to the program in the terminal: the bytes an xterm
//! sends for them in the modes the program asked for.

use alacritty_terminal::term::TermMode;
use motile_protocol::terminal::Modifiers;

/// The most lines one scroll is sent as.
const MOST_SCROLLED: i32 = 50;

/// What typed text is: a return the keyboard made a newline is a carriage return.
pub fn text(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
}

/// Pasted text, marked as a paste for a program that asked, without what would end the mark.
pub fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !mode.contains(TermMode::BRACKETED_PASTE) {
        return text.into_bytes();
    }
    let text = text.replace('\x1b', "");
    format!("\x1b[200~{text}\x1b[201~").into_bytes()
}

/// A key by its web `KeyboardEvent` code. `None` for one the terminal has nothing for, like those
/// with the command key, which the client keeps.
pub fn key(code: &str, modifiers: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    if modifiers.meta {
        return None;
    }
    let parameter = 1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.control);
    let escaped = |bytes: &[u8]| {
        let mut sent = if modifiers.alt { vec![0x1b] } else { vec![] };
        sent.extend_from_slice(bytes);
        sent
    };
    let cursor = |end: char| {
        if parameter > 1 {
            format!("\x1b[1;{parameter}{end}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        }
        .into_bytes()
    };
    let tilde = |number: u8| {
        if parameter > 1 { format!("\x1b[{number};{parameter}~") } else { format!("\x1b[{number}~") }.into_bytes()
    };
    let function =
        |end: char| if parameter > 1 { format!("\x1b[1;{parameter}{end}") } else { format!("\x1bO{end}") }.into_bytes();
    let bytes = match code {
        "ArrowUp" => cursor('A'),
        "ArrowDown" => cursor('B'),
        "ArrowRight" => cursor('C'),
        "ArrowLeft" => cursor('D'),
        "Home" => cursor('H'),
        "End" => cursor('F'),
        "Insert" => tilde(2),
        "Delete" => tilde(3),
        "PageUp" => tilde(5),
        "PageDown" => tilde(6),
        "F1" => function('P'),
        "F2" => function('Q'),
        "F3" => function('R'),
        "F4" => function('S'),
        "F5" => tilde(15),
        "F6" => tilde(17),
        "F7" => tilde(18),
        "F8" => tilde(19),
        "F9" => tilde(20),
        "F10" => tilde(21),
        "F11" => tilde(23),
        "F12" => tilde(24),
        "Enter" | "NumpadEnter" => escaped(b"\r"),
        "Escape" => escaped(b"\x1b"),
        "Tab" if modifiers.shift => b"\x1b[Z".to_vec(),
        "Tab" => escaped(b"\t"),
        "Backspace" if modifiers.control => escaped(b"\x08"),
        "Backspace" => escaped(b"\x7f"),
        "Space" if modifiers.control => escaped(b"\0"),
        "Space" => escaped(b" "),
        _ => {
            let character = character(code, modifiers.shift)?;
            if modifiers.control { escaped(&[control(character)?]) } else { escaped(character.to_string().as_bytes()) }
        }
    };
    Some(bytes)
}

/// The character a key makes on a US keyboard.
fn character(code: &str, shift: bool) -> Option<char> {
    if let Some(letter) = code.strip_prefix("Key").filter(|letter| letter.len() == 1) {
        let letter = letter.chars().next()?.to_ascii_lowercase();
        return Some(if shift { letter.to_ascii_uppercase() } else { letter });
    }
    if let Some(digit) = code.strip_prefix("Digit").filter(|digit| digit.len() == 1) {
        let digit = digit.chars().next()?;
        let shifted = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
        return Some(if shift { shifted[digit.to_digit(10)? as usize] } else { digit });
    }
    let (plain, shifted) = match code {
        "Minus" => ('-', '_'),
        "Equal" => ('=', '+'),
        "BracketLeft" => ('[', '{'),
        "BracketRight" => (']', '}'),
        "Backslash" => ('\\', '|'),
        "Semicolon" => (';', ':'),
        "Quote" => ('\'', '"'),
        "Backquote" => ('`', '~'),
        "Comma" => (',', '<'),
        "Period" => ('.', '>'),
        "Slash" => ('/', '?'),
        _ => return None,
    };
    Some(if shift { shifted } else { plain })
}

/// What control and the character send.
fn control(character: char) -> Option<u8> {
    match character {
        'a'..='z' => Some(character as u8 - b'a' + 1),
        'A'..='Z' => Some(character as u8 - b'A' + 1),
        '@' | '2' | ' ' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '/' | '7' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

/// A scroll of `lines` at a cell: wheel presses for a program that takes the pointer, arrow keys
/// for one that has the screen.
pub fn scroll(row: u16, col: u16, lines: i32, mode: TermMode) -> Vec<u8> {
    let count = lines.unsigned_abs().min(MOST_SCROLLED as u32) as usize;
    let down = lines > 0;
    if mode.intersects(TermMode::MOUSE_MODE) {
        let button = if down { 65 } else { 64 };
        let press = if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{button};{};{}M", col + 1, row + 1).into_bytes()
        } else {
            let at = |cell: u16| (32 + 1 + cell).min(255) as u8;
            vec![0x1b, b'[', b'M', 32 + button, at(col), at(row)]
        };
        return press.repeat(count);
    }
    if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        let end = if down { 'B' } else { 'A' };
        let arrow = if mode.contains(TermMode::APP_CURSOR) { format!("\x1bO{end}") } else { format!("\x1b[{end}") };
        return arrow.repeat(count).into_bytes();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(shift: bool, control: bool, alt: bool) -> Modifiers {
        Modifiers { shift, control, alt, meta: false }
    }

    #[test]
    fn keys_are_what_an_xterm_sends() {
        let none = Modifiers::default();
        let plain = TermMode::empty();
        assert_eq!(key("ArrowUp", none, plain), Some(b"\x1b[A".to_vec()));
        assert_eq!(key("ArrowUp", none, TermMode::APP_CURSOR), Some(b"\x1bOA".to_vec()));
        assert_eq!(key("ArrowLeft", with(false, true, false), plain), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(key("KeyC", with(false, true, false), plain), Some(vec![3]));
        assert_eq!(key("KeyB", with(false, false, true), plain), Some(b"\x1bb".to_vec()));
        assert_eq!(key("Tab", with(true, false, false), plain), Some(b"\x1b[Z".to_vec()));
        assert_eq!(key("Backspace", none, plain), Some(vec![0x7f]));
        assert_eq!(key("Delete", none, plain), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key("F5", none, plain), Some(b"\x1b[15~".to_vec()));
        assert_eq!(key("BracketLeft", with(false, true, false), plain), Some(vec![0x1b]));
        assert_eq!(key("KeyV", Modifiers { meta: true, ..none }, plain), None);
    }

    #[test]
    fn a_paste_is_marked_when_the_program_asks() {
        assert_eq!(paste("a\nb", TermMode::empty()), b"a\rb".to_vec());
        assert_eq!(paste("a\x1b[201~b", TermMode::BRACKETED_PASTE), b"\x1b[200~a[201~b\x1b[201~".to_vec());
    }

    #[test]
    fn a_scroll_goes_to_the_program_that_has_the_screen() {
        assert_eq!(scroll(0, 0, 2, TermMode::empty()), Vec::<u8>::new());
        let full_screen = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(scroll(0, 0, -2, full_screen), b"\x1b[A\x1b[A".to_vec());
        let mouse = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(scroll(4, 9, 1, mouse), b"\x1b[<65;10;5M".to_vec());
    }
}
