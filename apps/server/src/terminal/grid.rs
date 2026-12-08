//! What a client is sent of a terminal: its rows as runs of styled text, and what changed of them
//! since the client was last sent them.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::{Column, Line as GridLine};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as Shape, NamedColor};
use motile_protocol::terminal::{
    BOLD, Cursor, CursorShape, DIM, HISTORY_LINES, INVERSE, ITALIC, Line, Modes, RGB, RowChange, Run, STRIKETHROUGH,
    ScreenChange, UNDERLINE,
};

/// The history may grow past `HISTORY_LINES` by this much before it is cut back, so that the lines
/// that scrolled in between are still there to count.
pub const HISTORY_SLACK: usize = 8192;

/// How much went into the terminal's history, which tells a client what to add to its own.
#[derive(Default, Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct History {
    /// How many lines ever went into it.
    pub scrolled: u64,
    /// Goes up when the history changed other than by lines added: cleared, reflowed, or more
    /// than could be counted.
    pub epoch: u64,
    /// Its length when it was last looked at.
    seen: usize,
}

impl History {
    /// Counts what scrolled into the history since it was last looked at, and cuts it back to
    /// `HISTORY_LINES`. A full screen program's screen has no history, and leaves it as it is.
    pub fn observe<T>(&mut self, term: &mut Term<T>) {
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let grid = term.grid_mut();
        let now = grid.history_size();
        if now < self.seen || now >= HISTORY_LINES + HISTORY_SLACK {
            self.epoch += 1;
        }
        self.scrolled += now.saturating_sub(self.seen) as u64;
        if now > HISTORY_LINES {
            grid.update_history(HISTORY_LINES);
            grid.update_history(HISTORY_LINES + HISTORY_SLACK);
        }
        self.seen = grid.history_size();
    }

    /// The history no longer follows from what was counted.
    pub fn restart<T>(&mut self, term: &Term<T>) {
        self.epoch += 1;
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            self.seen = term.grid().history_size();
        }
    }
}

/// What one client was last sent of the terminal.
#[derive(Default)]
pub struct Viewer {
    size: Option<(u16, u16)>,
    epoch: Option<u64>,
    scrolled: u64,
    rows: Vec<Option<Line>>,
    cursor: Option<Cursor>,
    title: Option<String>,
    modes: Option<Modes>,
}

impl Viewer {
    /// What changed since the last call, or `None` when nothing did.
    pub fn update<T: EventListener>(&mut self, term: &Term<T>, history: &History, title: &str) -> Option<ScreenChange> {
        let grid = term.grid();
        let size = (grid.columns() as u16, grid.screen_lines() as u16);
        let mut change = ScreenChange::default();
        if self.size != Some(size) {
            self.size = Some(size);
            self.rows = vec![None; size.1 as usize];
            change.size = Some(size);
        }
        // The history of the screen a full screen program left is sent once it comes back.
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            let length = grid.history_size();
            if self.epoch != Some(history.epoch) {
                change.history = Some(lines(grid, length));
                self.epoch = Some(history.epoch);
            } else if history.scrolled > self.scrolled {
                let count = (history.scrolled - self.scrolled).min(length as u64) as usize;
                change.scrolled = lines(grid, count);
            }
            self.scrolled = history.scrolled;
        }
        for (index, kept) in self.rows.iter_mut().enumerate() {
            let line = line(&grid[GridLine(index as i32)]);
            if kept.as_ref() != Some(&line) {
                change.rows.push(RowChange { row: index as u16, line: line.clone() });
                *kept = Some(line);
            }
        }
        let cursor = cursor(term);
        if self.cursor != Some(cursor) {
            self.cursor = Some(cursor);
            change.cursor = Some(cursor);
        }
        if self.title.as_deref() != Some(title) {
            self.title = Some(title.to_string());
            change.title = Some(title.to_string());
        }
        let mode = term.mode();
        let modes = Modes {
            alternate_screen: mode.contains(TermMode::ALT_SCREEN),
            mouse: mode.intersects(TermMode::MOUSE_MODE),
        };
        if self.modes != Some(modes) {
            self.modes = Some(modes);
            change.modes = Some(modes);
        }
        (change != ScreenChange::default()).then_some(change)
    }
}

/// The last `count` lines of the history, oldest first.
fn lines(grid: &alacritty_terminal::Grid<Cell>, count: usize) -> Vec<Line> {
    (1..=count as i32).rev().map(|back| line(&grid[GridLine(-back)])).collect()
}

fn cursor<T: EventListener>(term: &Term<T>) -> Cursor {
    let content = term.renderable_content();
    let point = content.cursor.point;
    let shape = match content.cursor.shape {
        Shape::Block | Shape::HollowBlock => CursorShape::Block,
        Shape::Beam => CursorShape::Beam,
        Shape::Underline => CursorShape::Underline,
        Shape::Hidden => CursorShape::Hidden,
    };
    Cursor { row: point.line.0.max(0) as u16, col: point.column.0 as u16, shape }
}

/// A row as runs of one style each. Blanks with nothing to draw are left out, so a run says where
/// it starts.
pub fn line(row: &Row<Cell>) -> Line {
    let mut runs: Vec<Run> = Vec::new();
    let columns = row.len();
    for index in 0..columns {
        let cell = &row[Column(index)];
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let (fg, bg, style) = look(cell);
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let blank = cell.c == ' ' || cell.flags.contains(Flags::HIDDEN);
        if blank && bg.is_none() && style & (INVERSE | UNDERLINE | STRIKETHROUGH) == 0 {
            continue;
        }
        let character = if cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c };
        let joins = runs.last().is_some_and(|last| {
            !last.wide
                && !wide
                && last.fg == fg
                && last.bg == bg
                && last.style == style
                && last.col as usize + last.text.chars().count() == index
        });
        let mut text = String::from(character);
        if let Some(marks) = cell.zerowidth() {
            text.extend(marks);
        }
        match runs.last_mut() {
            Some(last) if joins && cell.zerowidth().is_none() => last.text.push(character),
            _ => runs.push(Run { col: index as u16, text, fg, bg, style, wide }),
        }
    }
    let wrapped = columns > 0 && row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
    Line { runs, wrapped }
}

fn look(cell: &Cell) -> (Option<u32>, Option<u32>, u8) {
    let flags = cell.flags;
    let mut style = 0;
    for (flag, bit) in [
        (Flags::BOLD, BOLD),
        (Flags::ITALIC, ITALIC),
        (Flags::ALL_UNDERLINES, UNDERLINE),
        (Flags::INVERSE, INVERSE),
        (Flags::DIM, DIM),
        (Flags::STRIKEOUT, STRIKETHROUGH),
    ] {
        if flags.intersects(flag) {
            style |= bit;
        }
    }
    let (fg, dim) = color(cell.fg);
    let (bg, _) = color(cell.bg);
    (fg, bg, if dim { style | DIM } else { style })
}

/// A colour as the protocol has it, and whether it is a dim one.
fn color(color: Color) -> (Option<u32>, bool) {
    match color {
        Color::Spec(rgb) => (Some(RGB | (u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b)), false),
        Color::Indexed(index) => (Some(u32::from(index)), false),
        Color::Named(named) => {
            let index = named as u32;
            match named {
                _ if index < 16 => (Some(index), false),
                NamedColor::DimBlack
                | NamedColor::DimRed
                | NamedColor::DimGreen
                | NamedColor::DimYellow
                | NamedColor::DimBlue
                | NamedColor::DimMagenta
                | NamedColor::DimCyan
                | NamedColor::DimWhite => (Some(index - NamedColor::DimBlack as u32), true),
                NamedColor::DimForeground => (None, true),
                _ => (None, false),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;

    struct Size(usize, usize);

    impl Dimensions for Size {
        fn total_lines(&self) -> usize {
            self.1
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn columns(&self) -> usize {
            self.0
        }
    }

    fn term(cols: usize, rows: usize) -> Term<VoidListener> {
        let config = Config { scrolling_history: HISTORY_LINES + HISTORY_SLACK, ..Config::default() };
        Term::new(config, &Size(cols, rows), VoidListener)
    }

    fn write(term: &mut Term<VoidListener>, history: &mut History, bytes: &str) {
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(term, bytes.as_bytes());
        history.observe(term);
    }

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(Line::text).collect()
    }

    #[test]
    fn rows_are_runs_of_one_style() {
        let mut term = term(20, 2);
        write(&mut term, &mut History::default(), "a \x1b[1;31mred\x1b[0m  \x1b[44m \x1b[0m漢x");
        let line = line(&term.grid()[GridLine(0)]);
        assert_eq!(line.text(), "a red   漢x");
        let runs: Vec<_> =
            line.runs.iter().map(|run| (run.col, run.text.as_str(), run.fg, run.bg, run.style, run.wide)).collect();
        assert_eq!(
            runs,
            vec![
                (0, "a", None, None, 0, false),
                (2, "red", Some(1), None, BOLD, false),
                (7, " ", None, Some(4), 0, false),
                (8, "漢", None, None, 0, true),
                (10, "x", None, None, 0, false),
            ]
        );
    }

    #[test]
    fn a_viewer_is_sent_what_changed_and_what_scrolled() {
        let (mut term, mut history) = (term(10, 3), History::default());
        let mut viewer = Viewer::default();
        write(&mut term, &mut history, "one\r\ntwo");
        let first = viewer.update(&term, &history, "").unwrap();
        assert_eq!(first.size, Some((10, 3)));
        assert_eq!(first.history, Some(vec![]));
        assert_eq!(first.rows.len(), 3);
        assert_eq!(viewer.update(&term, &history, ""), None);

        write(&mut term, &mut history, "!");
        let typed = viewer.update(&term, &history, "").unwrap();
        assert_eq!(texts(&typed.rows.iter().map(|change| change.line.clone()).collect::<Vec<_>>()), vec!["two!"]);
        assert_eq!(typed.cursor.map(|cursor| (cursor.row, cursor.col)), Some((1, 4)));

        write(&mut term, &mut history, "\r\nthree\r\nfour\r\nfive");
        let scrolled = viewer.update(&term, &history, "zsh").unwrap();
        assert_eq!(texts(&scrolled.scrolled), vec!["one", "two!"]);
        assert_eq!(scrolled.title.as_deref(), Some("zsh"));
    }

    #[test]
    fn a_cleared_history_is_sent_again() {
        let (mut term, mut history) = (term(10, 2), History::default());
        let mut viewer = Viewer::default();
        write(&mut term, &mut history, "a\r\nb\r\nc\r\nd");
        assert_eq!(texts(&viewer.update(&term, &history, "").unwrap().history.unwrap()), vec!["a", "b"]);
        write(&mut term, &mut history, "\x1b[3J");
        assert_eq!(viewer.update(&term, &history, "").unwrap().history, Some(vec![]));
    }

    #[test]
    fn the_history_is_cut_back_and_still_counted() {
        let (mut term, mut history) = (term(10, 2), History::default());
        let mut viewer = Viewer::default();
        viewer.update(&term, &history, "");
        let mut total = 0;
        for chunk in 0..3 {
            let lines: String = (0..HISTORY_LINES).map(|line| format!("{chunk}-{line}\r\n")).collect();
            write(&mut term, &mut history, &lines);
            total += viewer.update(&term, &history, "").unwrap().scrolled.len();
        }
        assert_eq!(term.grid().history_size(), HISTORY_LINES);
        assert_eq!(total, 3 * HISTORY_LINES - 1);
    }
}
