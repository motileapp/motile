//! A shell on the server, in a terminal of a thread. After `Request::OpenTerminal` the server sends
//! `TerminalUpdate`s as frames, and the client sends `TerminalInput`s, until either end stops. The
//! server keeps the terminal's screen and history; a client is only sent what changed of them.

use serde::{Deserialize, Serialize};

/// How many lines of history the server keeps of a terminal, and a client with it.
pub const HISTORY_LINES: usize = 5000;
/// The largest grid a client may ask for.
pub const MAX_COLUMNS: u16 = 1000;
pub const MAX_ROWS: u16 = 500;

/// Colours above this are `0xRRGGBB` plus it; below, one of the 256 of the palette, where the
/// first 16 are the theme's.
pub const RGB: u32 = 1 << 24;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 1 << 1;
pub const UNDERLINE: u8 = 1 << 2;
/// The foreground and background change places.
pub const INVERSE: u8 = 1 << 3;
pub const DIM: u8 = 1 << 4;
pub const STRIKETHROUGH: u8 = 1 << 5;

fn is_zero(value: &u8) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Text of one style, from the column `col`. A character two columns wide is a run of its own.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Run {
    pub col: u16,
    pub text: String,
    /// `None` is the theme's foreground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg: Option<u32>,
    /// `None` is the theme's background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<u32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub style: u8,
    /// Its one character is two columns wide.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wide: bool,
}

impl Run {
    /// How many columns it takes.
    pub fn width(&self) -> usize {
        if self.wide { 2 } else { self.text.chars().count() }
    }
}

/// A row of the terminal, without the blanks at its end.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Line {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
    /// It goes on in the next row, which a copy joins to it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub wrapped: bool,
}

impl Line {
    /// Its text, with blanks where no run is.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut col = 0usize;
        for run in &self.runs {
            while col < run.col as usize {
                text.push(' ');
                col += 1;
            }
            text.push_str(&run.text);
            col += run.width();
        }
        text
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    #[default]
    Block,
    Beam,
    Underline,
    Hidden,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub shape: CursorShape,
}

/// What the program in the terminal does with the screen, which decides what a scroll does.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modes {
    /// A full screen program like vim or less has the screen: a scroll goes to it, not through the
    /// history.
    #[serde(default)]
    pub alternate_screen: bool,
    /// The program takes the pointer: a scroll goes to it.
    #[serde(default)]
    pub mouse: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct RowChange {
    pub row: u16,
    pub line: Line,
}

/// What changed of the terminal since the last update. The first has everything.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct ScreenChange {
    /// The grid is this many columns by rows from now on: every row is in this update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u16, u16)>,
    /// The history is these lines from now on, oldest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<Line>>,
    /// Lines that went from the top of the screen into the history, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scrolled: Vec<Line>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
    /// What the shell or its program calls the terminal; empty when it no longer does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Modes>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalUpdate {
    Screen(ScreenChange),
    /// The shell ended, and the terminal with it.
    Exited {
        code: Option<i32>,
    },
    /// The terminal can't be shown, and why.
    Error {
        message: String,
    },
    /// Every input numbered up to `seq` on the view's stream is taken. Sent when it opens and as
    /// input is taken.
    Taken {
        seq: u64,
    },
    /// One a newer server sends.
    #[serde(other)]
    Other,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    #[serde(default, skip_serializing_if = "is_false")]
    pub shift: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub control: bool,
    /// Option on a Mac.
    #[serde(default, skip_serializing_if = "is_false")]
    pub alt: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub meta: bool,
}

impl Modifiers {
    pub fn any(&self) -> bool {
        self.shift || self.control || self.alt || self.meta
    }
}

/// What the client does to the terminal.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalInput {
    /// Text typed as it is, as the keyboard made it.
    Text { text: String },
    /// Text pasted, which a program that asks gets marked as a paste.
    Paste { text: String },
    /// A key, named as the `code` of a web `KeyboardEvent` ("Enter", "ArrowUp", "KeyC"), with the
    /// modifiers held. The server turns it into what the program expects.
    Key {
        code: String,
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// The client shows this many columns and rows. The terminal takes the size of the client that
    /// asked or typed last.
    Resize { cols: u16, rows: u16 },
    /// Scrolls `lines` at a cell, down when positive, for a program that has the screen or the
    /// pointer. History is scrolled on the client.
    Scroll { row: u16, col: u16, lines: i32 },
    /// `input`, the `seq`th of the view's stream counting from 1, which the server takes once.
    Numbered { seq: u64, input: Box<TerminalInput> },
    /// One a newer client sends.
    #[serde(other)]
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_as_its_text() {
        let line = Line {
            runs: vec![
                Run { col: 0, text: "ls".into(), ..Run::default() },
                Run { col: 3, text: "-la".into(), fg: Some(2), ..Run::default() },
                Run { col: 7, text: "漢".into(), wide: true, ..Run::default() },
                Run { col: 9, text: "x".into(), ..Run::default() },
            ],
            wrapped: false,
        };
        assert_eq!(line.text(), "ls -la 漢x");
    }

    #[test]
    fn input_from_a_newer_client_is_other() {
        let input: TerminalInput = serde_json::from_str(r#"{"type":"gesture","scale":2}"#).unwrap();
        assert_eq!(input, TerminalInput::Other);
        let key: TerminalInput =
            serde_json::from_str(r#"{"type":"key","code":"KeyC","modifiers":{"control":true}}"#).unwrap();
        let control = Modifiers { control: true, ..Modifiers::default() };
        assert_eq!(key, TerminalInput::Key { code: "KeyC".into(), modifiers: control });
    }
}
