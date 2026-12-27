//! How a message points at the files attached to it: `[Image #1]`, `[Video #1]` or `[File #1]`,
//! counting each kind in the order the files are attached. The clients draw one as a chip that opens
//! its file, and the server tells the agent which path it is. A mark in code, or of a file the
//! message doesn't have, is left as written.

use std::ops::Range;
use std::path::Path;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
use serde::{Deserialize, Serialize};

/// Images the clients attach that the servers don't keep as ones.
const OTHER_IMAGES: [&str; 6] = ["heic", "heif", "bmp", "tiff", "tif", "ico"];
const OTHER_VIDEOS: [&str; 5] = ["avi", "mkv", "mpg", "mpeg", "3gp"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    Video,
    File,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Image, Kind::Video, Kind::File];

    /// What a file is by its name, so that every program counts it alike.
    pub fn of(name: &str) -> Self {
        let extension = Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        let extension = extension.to_lowercase();
        let extension = extension.as_str();
        if crate::media::VIDEOS.contains(&extension) || OTHER_VIDEOS.contains(&extension) {
            return Self::Video;
        }
        if crate::media::IMAGES.contains(&extension) || OTHER_IMAGES.contains(&extension) {
            return Self::Image;
        }
        Self::File
    }

    fn word(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Video => "Video",
            Self::File => "File",
        }
    }
}

/// A mark of a message, where it is in bytes, and which of the message's files it points at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mark {
    pub range: Range<usize>,
    pub file: usize,
}

/// What each file is called: `Image #1`, `File #1`, `Image #2`.
pub fn labels<Name: AsRef<str>>(files: &[Name]) -> Vec<String> {
    let kinds: Vec<Kind> = files.iter().map(|file| Kind::of(file.as_ref())).collect();
    let number = |index: usize| kinds[..=index].iter().filter(|kind| **kind == kinds[index]).count();
    kinds.iter().enumerate().map(|(index, kind)| format!("{} #{}", kind.word(), number(index))).collect()
}

/// A label as it is written in a message.
pub fn written(label: &str) -> String {
    format!("[{label}]")
}

/// Whether `text` may have marks.
pub fn may_be_in(text: &str) -> bool {
    Kind::ALL.iter().any(|kind| text.contains(&format!("[{} #", kind.word())))
}

/// The kind of file the mark `written` points at. None for any other text.
pub fn kind_of(written: &str) -> Option<Kind> {
    let label = written.strip_prefix('[')?.strip_suffix(']')?;
    let (word, number) = label.split_once(" #")?;
    let counts = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    Kind::ALL.into_iter().find(|kind| counts && kind.word() == word)
}

/// The marks of `text` that point at one of `files`, in order.
pub fn marks<Name: AsRef<str>>(text: &str, files: &[Name]) -> Vec<Mark> {
    if files.is_empty() || !may_be_in(text) {
        return Vec::new();
    }
    let code = code(text);
    let mut found: Vec<Mark> = Vec::new();
    for (file, label) in labels(files).iter().enumerate() {
        let mark = written(label);
        let ranges = text.match_indices(&mark).map(|(at, _)| at..at + mark.len());
        let pointing = ranges.filter(|range| {
            !text[range.end..].starts_with('(') && !code.iter().any(|code| code.contains(&range.start))
        });
        found.extend(pointing.map(|range| Mark { range, file }));
    }
    found.sort_by_key(|mark| mark.range.start);
    found
}

/// `text` once the file at `removed` is no longer among `files`: without its marks, and with the
/// marks of the others as they count now.
pub fn without<Name: AsRef<str>>(text: &str, files: &[Name], removed: usize) -> String {
    let left: Vec<&str> =
        files.iter().enumerate().filter(|(index, _)| *index != removed).map(|(_, file)| file.as_ref()).collect();
    let labels = labels(&left);
    rewritten(text, files, |file| match file {
        file if file == removed => None,
        file => labels.get(file - usize::from(file > removed)).cloned(),
    })
}

/// `text`, a message with `files`, for when they come after the files `before` it.
pub fn after<Name: AsRef<str>>(text: &str, files: &[Name], before: &[Name]) -> String {
    let all: Vec<&str> = before.iter().chain(files).map(AsRef::as_ref).collect();
    let labels = labels(&all);
    rewritten(text, files, |file| labels.get(before.len() + file).cloned())
}

/// The message without its marks, for a title or a preview, which shows no files.
pub fn plain<Name: AsRef<str>>(text: &str, files: &[Name]) -> String {
    rewritten(text, files, |_| None).trim().to_string()
}

/// `text` with each mark as `label` says its file is called, or left out with the space beside it.
fn rewritten<Name: AsRef<str>>(text: &str, files: &[Name], label: impl Fn(usize) -> Option<String>) -> String {
    let mut read = String::with_capacity(text.len());
    let mut at = 0;
    for mark in marks(text, files) {
        read.push_str(&text[at..mark.range.start]);
        at = mark.range.end;
        if let Some(label) = label(mark.file) {
            read.push_str(&written(&label));
            continue;
        }
        let starts = read.is_empty() || read.ends_with(char::is_whitespace);
        if starts && text[at..].starts_with(' ') {
            at += 1;
        } else if read.ends_with(' ') && !text[at..].starts_with(char::is_alphanumeric) {
            read.pop();
        }
    }
    read.push_str(&text[at..]);
    read
}

/// Where `text` has code between backticks or in fences.
fn code(text: &str) -> Vec<Range<usize>> {
    if !text.contains('`') && !text.contains("~~~") {
        return Vec::new();
    }
    let events = Parser::new(text).into_offset_iter();
    let code = events
        .filter(|(event, _)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))));
    code.map(|(_, range)| range).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: [&str; 4] = ["/up/a.png", "/up/notes.pdf", "/up/b.HEIC", "/up/demo.mov"];

    fn pointed(text: &str) -> Vec<(&str, usize)> {
        marks(text, &FILES).into_iter().map(|mark| (&text[mark.range], mark.file)).collect()
    }

    #[test]
    fn each_kind_of_file_counts_on_its_own() {
        assert_eq!(labels(&FILES), ["Image #1", "File #1", "Image #2", "Video #1"]);
    }

    #[test]
    fn a_mark_points_at_the_file_it_counts_to() {
        assert_eq!(
            pointed("make [Image #2] like [Image #1], see [File #1] and [Video #1]"),
            [("[Image #2]", 2), ("[Image #1]", 0), ("[File #1]", 1), ("[Video #1]", 3)]
        );
        assert_eq!(pointed("[Image #3] [Image #0] [Image #1](https://a.b) Image #1"), []);
        assert_eq!(marks("[Image #1]", &[] as &[&str]), []);
    }

    #[test]
    fn a_mark_says_its_kind_and_a_link_that_reads_like_one_says_none() {
        assert_eq!(kind_of("[Video #12]"), Some(Kind::Video));
        assert_eq!(kind_of("[Image #1](motile://thread/s/t)"), None);
        assert_eq!(kind_of("[Image #]"), None);
    }

    #[test]
    fn a_mark_in_code_is_left_as_written() {
        assert_eq!(pointed("`[Image #1]` is [Image #1]"), [("[Image #1]", 0)]);
        assert_eq!(pointed("```\n[Image #1]\n```\n[Image #2]"), [("[Image #2]", 2)]);
        assert_eq!(pointed("a ` b\n\n    [Image #1]"), [("[Image #1]", 0)], "an indented line isn't code");
    }

    #[test]
    fn a_removed_file_takes_its_marks_with_it_and_the_others_count_anew() {
        let text = "make [Image #1] like [Image #2], see [File #1]";
        assert_eq!(without(text, &FILES, 0), "make like [Image #1], see [File #1]");
        assert_eq!(without(text, &FILES, 2), "make [Image #1] like, see [File #1]");
        assert_eq!(without(text, &FILES, 1), "make [Image #1] like [Image #2], see");
        assert_eq!(without("[Image #1] fix it", &FILES, 0), "fix it");
        assert_eq!(without("nothing here", &FILES, 0), "nothing here");
    }

    #[test]
    fn a_message_put_after_another_counts_from_its_files() {
        assert_eq!(
            after("[Image #1] and [File #1]", &["c.png", "d.txt"], &["a.png", "b.png"]),
            "[Image #3] and [File #1]"
        );
        assert_eq!(after("[Image #1] and [Image #2]", &["c.png", "d.png"], &["a.png"]), "[Image #2] and [Image #3]");
    }

    #[test]
    fn a_title_has_no_marks() {
        assert_eq!(plain("Fix [Image #1] so it looks right", &FILES), "Fix so it looks right");
        assert_eq!(plain(" [Image #1] [Image #2] ", &FILES), "");
    }
}
