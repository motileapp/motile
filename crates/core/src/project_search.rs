//! Going to a file of the folder a thread works in, and searching its files' contents: what the
//! server found, as the panel shows it.

use motile_protocol::wire::{ContentFile, PathMatch};
use serde::Serialize;

use crate::render::highlight::{self, Spans};
use crate::render::rows::language_of;
use crate::search::Part;

/// How many files a path search shows, at most.
pub const PATH_LIMIT: u32 = 200;
/// How many lines a search through the contents shows, at most.
pub const CONTENT_LIMIT: u32 = 500;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FoundPaths {
    pub files: Vec<FoundPath>,
    pub truncated: bool,
}

/// A file whose path fits: its name and the folder it is in inside the thread's, empty at its
/// top, with what matched set off.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FoundPath {
    pub path: String,
    pub name: Vec<Part>,
    pub folder: Vec<Part>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FoundContents {
    pub files: Vec<FoundFile>,
    /// Every match counted, also those of the lines not sent.
    pub matches: u32,
    pub truncated: bool,
    pub invalid_regex: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FoundFile {
    pub path: String,
    pub name: String,
    /// The folder it is in, inside the thread's.
    pub folder: String,
    pub count: u32,
    pub lines: Vec<FoundLine>,
}

/// A line that fits, coloured as its file's language, with where its matches are, in UTF-16
/// units as the spans are.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FoundLine {
    pub line: u32,
    pub text: String,
    pub spans: Spans,
    pub matches: Vec<[u32; 2]>,
}

pub fn paths(found: Vec<PathMatch>, truncated: bool) -> FoundPaths {
    FoundPaths { files: found.into_iter().map(found_path).collect(), truncated }
}

fn found_path(found: PathMatch) -> FoundPath {
    let chars: Vec<char> = found.path.chars().collect();
    let name_start = chars.iter().rposition(|&character| character == '/').map_or(0, |slash| slash + 1);
    let matched = |index: usize| found.matched.binary_search(&(index as u32)).is_ok();
    FoundPath {
        name: marked(&chars[name_start..], |index| matched(name_start + index)),
        folder: marked(&chars[..name_start.saturating_sub(1)], matched),
        path: found.path,
    }
}

/// The characters in runs, those `matched` says set off.
fn marked(chars: &[char], matched: impl Fn(usize) -> bool) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for (index, &character) in chars.iter().enumerate() {
        let on = matched(index);
        match parts.last_mut() {
            Some(part) if part.matched == on => part.text.push(character),
            _ => parts.push(Part { text: character.to_string(), matched: on }),
        }
    }
    parts
}

/// The files with their lines coloured. Slow for many lines: call it off the core's loop.
pub fn contents(found: Vec<ContentFile>, truncated: bool, invalid_regex: bool) -> FoundContents {
    let matches = found.iter().map(|file| file.count).sum();
    let files = found
        .into_iter()
        .map(|file| {
            let language = language_of(&file.path);
            let (folder, name) = match file.path.rsplit_once('/') {
                Some((folder, name)) => (folder.to_string(), name.to_string()),
                None => (String::new(), file.path.clone()),
            };
            let lines = file
                .lines
                .into_iter()
                .map(|line| {
                    let spans = highlight::highlight(&language, &line.text);
                    let matches = line.ranges.iter().filter_map(|range| utf16_range(&line.text, *range)).collect();
                    led_to_match(FoundLine { spans, matches, line: line.line, text: line.text })
                })
                .collect();
            FoundFile { path: file.path, name, folder, count: file.count, lines }
        })
        .collect();
    FoundContents { files, matches, truncated, invalid_regex }
}

/// How much of a line shows before its first match, at most, in UTF-16 units.
const LEAD: u32 = 24;

/// The line from a little before its first match, after "…", so that a match far along a long line
/// still shows on a narrow screen.
fn led_to_match(line: FoundLine) -> FoundLine {
    let Some(first) = line.matches.first().map(|range| range[0]) else { return line };
    if first <= LEAD + 1 {
        return line;
    }
    let mut cut = 0u32;
    let mut cut_byte = 0;
    for (byte, character) in line.text.char_indices() {
        if cut + LEAD >= first {
            cut_byte = byte;
            break;
        }
        cut += character.len_utf16() as u32;
    }
    let spaces = line.text[cut_byte..].len() - line.text[cut_byte..].trim_start().len();
    let (cut, cut_byte) =
        (cut + spaces.min((first - cut) as usize) as u32, cut_byte + spaces.min((first - cut) as usize));
    let text = format!("…{}", &line.text[cut_byte..]);
    let shift = |at: u32| at.saturating_sub(cut) + 1;
    let spans = line
        .spans
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|span| span[0] + span[1] > cut)
        .flat_map(|span| {
            let start = span[0].max(cut);
            [shift(start), span[0] + span[1] - start, span[2]]
        })
        .collect::<Vec<u32>>();
    let matches =
        line.matches.iter().filter(|range| range[1] > cut).map(|range| [shift(range[0]), shift(range[1])]).collect();
    FoundLine { line: line.line, text, spans: std::sync::Arc::new(spans), matches }
}

fn utf16_range(text: &str, [start, end]: [u32; 2]) -> Option<[u32; 2]> {
    let (start, end) = (start as usize, end as usize);
    let units = |bytes: &str| bytes.encode_utf16().count() as u32;
    let before = text.get(..start)?;
    let inside = text.get(start..end)?;
    Some([units(before), units(before) + units(inside)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::ContentLine;

    fn part(text: &str, matched: bool) -> Part {
        Part { text: text.into(), matched }
    }

    #[test]
    fn a_path_sets_off_what_matched_in_its_name_and_its_folder() {
        let found = found_path(PathMatch { path: "src/main.rs".into(), matched: vec![0, 4, 5] });
        assert_eq!(found.name, [part("ma", true), part("in.rs", false)]);
        assert_eq!(found.folder, [part("s", true), part("rc", false)]);
        let top = found_path(PathMatch { path: "main.rs".into(), matched: vec![0] });
        assert!(top.folder.is_empty());
    }

    #[test]
    fn a_match_far_along_a_line_shows_after_a_little_of_what_comes_before() {
        let text = format!("{}needle end", "x".repeat(40));
        let line = FoundLine { line: 1, text, spans: std::sync::Arc::new(vec![0, 50, 3]), matches: vec![[40, 46]] };
        let led = led_to_match(line);
        assert_eq!(led.text, format!("…{}needle end", "x".repeat(24)));
        assert_eq!(led.matches, [[25, 31]]);
        assert_eq!(*led.spans, [1, 34, 3]);
        let text = format!("{} {}needle", "x".repeat(8), "y".repeat(23));
        let spaced = FoundLine { line: 1, text, spans: Default::default(), matches: vec![[32, 38]] };
        assert_eq!(led_to_match(spaced).text, format!("…{}needle", "y".repeat(23)));
        let near = FoundLine { line: 1, text: "let needle".into(), spans: Default::default(), matches: vec![[4, 10]] };
        assert_eq!(led_to_match(near.clone()), near);
    }

    #[test]
    fn content_matches_are_counted_and_placed_in_utf16() {
        let line = ContentLine { line: 3, text: "let café = 1; café".into(), ranges: vec![[4, 9], [15, 20]] };
        let found = contents(vec![ContentFile { path: "a/b.rs".into(), count: 2, lines: vec![line] }], false, false);
        assert_eq!(found.matches, 2);
        let file = &found.files[0];
        assert_eq!((file.name.as_str(), file.folder.as_str()), ("b.rs", "a"));
        assert_eq!(file.lines[0].matches, [[4, 8], [14, 18]]);
        assert!(!file.lines[0].spans.is_empty());
    }
}
