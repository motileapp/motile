//! Finding in a code view, as in the thread: where a phrase is in a document's lines, and what the
//! card above the code shows and asks for. `CodeFind.swift`.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;
use motile_protocol::search::Folded;

use super::state::{CodeDocument, NOTE, letter_columns, tab_columns};
use crate::thread::find_bar::FindCard;

/// A match: a line of a file and where it is in the line's shown text, in bytes.
#[derive(Clone, PartialEq, Debug)]
pub struct CodeMatch {
    pub file: usize,
    pub line: usize,
    pub range: Range<usize>,
}

/// Where the phrase is in the lines of the document, as it is written but whatever its case and
/// accents, as finding in the thread matches. Every file is searched, the closed ones too; the
/// notes in place of lines are not.
pub fn find(document: &CodeDocument, query: &str) -> Vec<CodeMatch> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let phrase = Folded::new(query);
    let mut found = Vec::new();
    for (index, file) in document.files.iter().enumerate() {
        for (line, text) in file.lines.iter().enumerate() {
            if file.kind(line) == NOTE {
                continue;
            }
            let starts = Folded::new(text).find(&phrase);
            if starts.is_empty() {
                continue;
            }
            let offsets = shown_offsets(text);
            for start in starts {
                let end = (start + phrase.len()).min(offsets.len() - 1);
                found.push(CodeMatch { file: index, line, range: offsets[start]..offsets[end] });
            }
        }
    }
    found
}

/// Where each character of the line starts in its shown text, where a tab is the spaces up to the
/// next stop, and where the shown text ends.
fn shown_offsets(line: &str) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(line.len() + 1);
    let (mut at, mut column) = (0, 0);
    for character in line.chars() {
        offsets.push(at);
        if character == '\t' {
            let spaces = tab_columns(column);
            at += spaces;
            column += spaces;
        } else {
            at += character.len_utf8();
            column += letter_columns(character);
        }
    }
    offsets.push(at);
    offsets
}

/// What finding opens with from a selection: its first line, when it is short.
pub fn query_from(selected: Option<String>) -> Option<String> {
    let selected = selected.filter(|selected| selected.encode_utf16().count() <= 200)?;
    let line = selected.split(['\n', '\r']).find(|line| !line.is_empty()).unwrap_or_default().trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// The runs of a line with the range in `color`.
pub fn recolor(runs: Vec<TextRun>, range: &Range<usize>, color: Hsla) -> Vec<TextRun> {
    restyle(runs, range, |run| TextRun { color, ..run.clone() })
}

/// The runs of a line with the range on a fill of `color`.
pub fn backed(runs: Vec<TextRun>, range: &Range<usize>, color: Hsla) -> Vec<TextRun> {
    restyle(runs, range, |run| TextRun { background_color: Some(color), ..run.clone() })
}

fn restyle(runs: Vec<TextRun>, range: &Range<usize>, lit: impl Fn(&TextRun) -> TextRun) -> Vec<TextRun> {
    let mut restyled = Vec::with_capacity(runs.len() + 2);
    let mut at = 0;
    for run in runs {
        let (start, end) = (at, at + run.len);
        at = end;
        let lit_start = range.start.clamp(start, end);
        let lit_end = range.end.clamp(lit_start, end);
        for (len, style) in
            [(lit_start - start, run.clone()), (lit_end - lit_start, lit(&run)), (end - lit_end, run.clone())]
        {
            if len > 0 {
                restyled.push(TextRun { len, ..style });
            }
        }
    }
    restyled
}

/// The matches found, in the document's order, and which of them are on each line.
#[derive(Default)]
pub struct Found {
    pub matches: Vec<CodeMatch>,
    on_line: HashMap<(usize, usize), Vec<usize>>,
}

impl Found {
    fn new(matches: Vec<CodeMatch>) -> Self {
        let mut on_line: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (index, found) in matches.iter().enumerate() {
            on_line.entry((found.file, found.line)).or_default().push(index);
        }
        Self { matches, on_line }
    }

    pub fn on_line(&self, file: usize, line: usize) -> &[usize] {
        self.on_line.get(&(file, line)).map_or(&[], Vec::as_slice)
    }
}

/// Finding in a code view: whether its card shows, the query, what it found and which match is
/// current, and the search under way.
#[derive(Default)]
pub struct CodeFind {
    pub card: Option<Entity<FindCard>>,
    pub shown: bool,
    pub query: String,
    /// Asks the card's field to take the keys and select what it has.
    pub focus_requests: u64,
    pub found: Rc<Found>,
    pub current: Option<usize>,
    /// The current match is to be brought into view, once its file is laid out.
    pub reveal: bool,
    /// The current match's file was asked to open.
    pub opening: bool,
    /// The query and the document last searched, or being searched.
    pub asked: Option<(String, Arc<CodeDocument>)>,
    pub generation: u64,
    pub search: Option<Task<()>>,
    pub searching: bool,
    /// The steps asked for while the query's matches were still being searched, back ones
    /// negative, taken once they are.
    pub held_steps: i64,
}

impl CodeFind {
    /// "3/41", or "0/0" when nothing matches, and nothing while the query is blank.
    pub fn label(&self) -> String {
        if self.query.trim().is_empty() {
            return String::new();
        }
        match self.current {
            Some(current) if !self.found.matches.is_empty() => format!("{}/{}", current + 1, self.found.matches.len()),
            _ => "0/0".to_string(),
        }
    }

    pub fn set_matches(&mut self, matches: Vec<CodeMatch>) {
        self.found = Rc::new(Found::new(matches));
        self.current = None;
        self.reveal = false;
        self.opening = false;
    }

    pub fn current_match(&self) -> Option<&CodeMatch> {
        self.found.matches.get(self.current?)
    }

    /// Goes to the next match, or with `back` the one before, round from either end, once the
    /// query's matches are found.
    pub fn step(&mut self, back: bool) {
        let steps = if back { -1 } else { 1 };
        let asked = self.asked.as_ref().is_some_and(|(asked, _)| *asked == self.query);
        if self.searching || !asked {
            self.held_steps += steps;
            return;
        }
        self.move_by(steps);
    }

    fn move_by(&mut self, steps: i64) {
        let count = self.found.matches.len() as i64;
        if count == 0 {
            return;
        }
        let current = self.current.map_or(if steps < 0 { 0 } else { count - 1 }, |current| current as i64);
        self.current = Some((current + steps).rem_euclid(count) as usize);
        self.reveal = true;
        self.opening = false;
    }

    /// Forgets what was found and the search under way.
    pub fn forget(&mut self) {
        self.set_matches(Vec::new());
        self.asked = None;
        self.generation += 1;
        self.search = None;
        self.searching = false;
        self.held_steps = 0;
    }

    /// Takes the steps asked for while the matches were searched.
    pub fn take_held_steps(&mut self) {
        let held = std::mem::take(&mut self.held_steps);
        if held != 0 {
            self.move_by(held);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CodeFind, CodeMatch, find, query_from};
    use crate::panel::state::{CodeDocument, CodeFile, NOTE};

    fn document(lines: &[&str]) -> CodeDocument {
        let file = CodeFile::whole("a.rs".into(), lines.iter().map(|line| line.to_string()).collect());
        CodeDocument::new("a".into(), vec![file], false, false)
    }

    fn found(line: usize, range: std::ops::Range<usize>) -> CodeMatch {
        CodeMatch { file: 0, line, range }
    }

    #[test]
    fn a_phrase_is_found_whatever_its_case_and_accents() {
        let document = document(&["let Café = 1;", "cafe CAFE"]);
        assert_eq!(find(&document, "cafe"), vec![found(0, 4..9), found(1, 0..4), found(1, 5..9)]);
    }

    #[test]
    fn matches_do_not_overlap() {
        let document = document(&["aaaa"]);
        assert_eq!(find(&document, "aa"), vec![found(0, 0..2), found(0, 2..4)]);
    }

    #[test]
    fn a_match_after_a_tab_is_where_the_tab_is_drawn_as_spaces() {
        let document = document(&["\tfoo", "a\tb foo"]);
        assert_eq!(find(&document, "foo"), vec![found(0, 4..7), found(1, 6..9)]);
        assert_eq!(find(&document, "a\tb"), vec![found(1, 0..5)]);
    }

    #[test]
    fn notes_and_blank_queries_find_nothing() {
        let mut document = document(&["@@ -1,2 +1,2 @@ fn main", "fn main() {}"]);
        document.files[0].kinds[0] = NOTE;
        assert_eq!(find(&document, "main"), vec![found(1, 3..7)]);
        assert_eq!(find(&document, "  "), Vec::new());
    }

    #[test]
    fn a_selection_opens_finding_with_its_first_short_line() {
        assert_eq!(query_from(Some("  let a = 1;\nlet b = 2;".into())), Some("let a = 1;".into()));
        assert_eq!(query_from(Some("x".repeat(201))), None);
        assert_eq!(query_from(Some("   ".into())), None);
    }

    #[test]
    fn steps_asked_while_searching_are_taken_once_the_matches_are_found() {
        let mut code = CodeFind { query: "a".into(), searching: true, ..Default::default() };
        code.asked = Some(("a".into(), std::sync::Arc::new(document(&["a", "a", "a"]))));
        code.step(false);
        code.step(false);
        assert_eq!(code.current, None);
        code.set_matches(vec![found(0, 0..1), found(1, 0..1), found(2, 0..1)]);
        code.searching = false;
        code.current = Some(0);
        code.take_held_steps();
        assert_eq!(code.current, Some(2));
        code.step(true);
        code.step(true);
        code.step(true);
        assert_eq!(code.current, Some(2));
    }
}
