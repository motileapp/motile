//! Where a passage is in a message: what an agent quotes the start and the end of, found through the
//! Markdown, as the bytes of the message it was written in.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::media::Bracketed;
use crate::wire::{Highlight, Item, ItemKind};

/// The bytes of a message a passage is written in.
pub type Place = Range<u32>;

/// How much of the message is shown on either side of a passage, in letters.
const AROUND: usize = 40;

/// A character of a message that shows, and the bytes it was written in.
#[derive(Clone, Copy)]
struct Letter {
    character: char,
    from: u32,
    to: u32,
    /// There is space between it and the one before.
    spaced: bool,
    /// It is in a code block, which highlights go over but don't mark.
    code: bool,
}

/// What a message says, without its Markdown and its spaces.
pub struct Said(Vec<Letter>);

impl Said {
    /// What the item's message says. The user's reads as it was written.
    pub fn of(item: &Item) -> Option<Self> {
        let message = item.message()?;
        Some(match item.kind {
            ItemKind::User { .. } => Self::plain(&message),
            _ => Self::markdown(&message),
        })
    }

    fn plain(text: &str) -> Self {
        let mut reader = Reader::default();
        reader.text(text, 0..text.len());
        Self(reader.letters)
    }

    fn markdown(markdown: &str) -> Self {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let bracketed = Bracketed::new(markdown);
        let mut reader = Reader::default();
        for (event, range) in Parser::new_ext(&bracketed.text, options).into_offset_iter() {
            let written = bracketed.written(range.clone());
            match event {
                Event::Text(text) => reader.text(&text, written),
                Event::Code(text) => reader.text(&text, inside(&text, &bracketed.text[range], written)),
                Event::InlineMath(text) | Event::DisplayMath(text) | Event::InlineHtml(text) | Event::Html(text) => {
                    reader.text(&text, written);
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    reader.block = Some(matches!(&kind, CodeBlockKind::Fenced(info) if info.starts_with("openui")));
                    reader.spaced = true;
                }
                Event::End(TagEnd::CodeBlock) => (reader.block, reader.spaced) = (None, true),
                Event::Start(Tag::Image { .. }) => reader.images += 1,
                Event::End(TagEnd::Image) => reader.images -= 1,
                Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
                | Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link) => {}
                _ => reader.spaced = true,
            }
        }
        Self(reader.letters)
    }

    /// Every place that reads from `start` on, through `end` when it is given, in order. Those in
    /// code blocks alone are left out.
    pub fn places(&self, start: &str, end: Option<&str>) -> Vec<Place> {
        let starts = self.runs(start);
        let runs: Vec<Range<usize>> = match end {
            None => starts,
            Some(end) => {
                let ends = self.runs(end);
                let through = |start: &Range<usize>| {
                    let start = start.clone();
                    let after = ends.iter().filter(move |end| end.start >= start.start && end.end >= start.end);
                    after.map(|end| end.end).collect::<Vec<_>>()
                };
                starts.iter().flat_map(|start| through(start).into_iter().map(|end| start.start..end)).collect()
            }
        };
        let shows = |run: &Range<usize>| self.0[run.clone()].iter().any(|letter| !letter.code);
        runs.into_iter().filter(shows).map(|run| self.0[run.start].from..self.0[run.end - 1].to).collect()
    }

    /// Where the letters are that read as `words`, as they are written or else as Markdown.
    fn runs(&self, words: &str) -> Vec<Range<usize>> {
        let found = self.runs_of(&Self::plain(words));
        if found.is_empty() { self.runs_of(&Self::markdown(words)) } else { found }
    }

    fn runs_of(&self, words: &Self) -> Vec<Range<usize>> {
        let (letters, words) = (&self.0, &words.0);
        let (Some(first), Some(last)) = (words.first(), words.last()) else { return Vec::new() };
        let reads = |at: usize| {
            let run = letters.get(at..at + words.len())?;
            let same = run.iter().zip(words).enumerate().all(|(index, (said, word))| {
                said.character == word.character && (index == 0 || said.spaced == word.spaced)
            });
            let whole = !goes_on(at.checked_sub(1).map(|before| letters[before].character), first, run[0].spaced)
                && !letters
                    .get(at + words.len())
                    .is_some_and(|after| goes_on(Some(last.character), after, after.spaced));
            (same && whole).then_some(at..at + words.len())
        };
        (0..letters.len()).filter(|at| letters[*at].character == first.character).filter_map(reads).collect()
    }

    /// Whether any of the message that shows is in the place.
    pub fn shows_in(&self, place: &Place) -> bool {
        self.within(place).iter().any(|letter| !letter.code)
    }

    /// The place as it reads, on one line.
    pub fn read(&self, place: &Place) -> String {
        line(self.within(place))
    }

    /// The place with some of what is around it, on one line.
    pub fn around(&self, place: &Place) -> String {
        let run = self.run(place);
        let (from, to) = (run.start.saturating_sub(AROUND), (run.end + AROUND).min(self.0.len()));
        let (before, after) = (if from > 0 { "…" } else { "" }, if to < self.0.len() { "…" } else { "" });
        format!("{before}{}{after}", line(&self.0[from..to]))
    }

    fn within(&self, place: &Place) -> &[Letter] {
        &self.0[self.run(place)]
    }

    fn run(&self, place: &Place) -> Range<usize> {
        let from = self.0.partition_point(|letter| letter.to <= place.start);
        let to = self.0.partition_point(|letter| letter.from < place.end);
        from..to.max(from)
    }
}

/// Whether `after` goes on with the word of `before`, in a script that puts spaces between words.
fn goes_on(before: Option<char>, after: &Letter, spaced: bool) -> bool {
    let in_word = |character: char| character.is_alphanumeric() && character < '\u{e00}';
    !spaced && before.is_some_and(in_word) && in_word(after.character)
}

fn line(letters: &[Letter]) -> String {
    let mut line = String::with_capacity(letters.len() * 2);
    for (index, letter) in letters.iter().enumerate() {
        if letter.spaced && index > 0 {
            line.push(' ');
        }
        line.push(letter.character);
    }
    line
}

/// Where the text of a span of code is between its backticks, which `source` has and `written` counts.
pub fn inside(code: &str, source: &str, written: Range<usize>) -> Range<usize> {
    let fence = source.len() - source.trim_start_matches('`').len();
    match source[fence..].find(code) {
        Some(at) => written.start + fence + at..written.start + fence + at + code.len(),
        None => written,
    }
}

#[derive(Default)]
struct Reader {
    letters: Vec<Letter>,
    spaced: bool,
    images: usize,
    /// Whether the code block being read is a program, which shows as what it draws.
    block: Option<bool>,
}

impl Reader {
    fn text(&mut self, text: &str, written: Range<usize>) {
        if self.images > 0 || self.block == Some(true) {
            return;
        }
        let as_written = text.len() == written.len();
        for (at, character) in text.char_indices() {
            if character.is_whitespace() {
                self.spaced = true;
                continue;
            }
            let (from, to) = match as_written {
                true => (written.start + at, written.start + at + character.len_utf8()),
                false => (written.start, written.end),
            };
            let spaced = std::mem::take(&mut self.spaced);
            let code = self.block.is_some();
            self.letters.push(Letter { character, from: from as u32, to: to as u32, spaced, code });
        }
    }
}

/// The item's highlights, each with its passage as it reads, on one line, or as it was written when
/// nothing in it reads, as an image.
pub fn passages(item: &Item) -> Vec<(&Highlight, String)> {
    if item.highlights.is_empty() {
        return Vec::new();
    }
    let (Some(said), Some(message)) = (Said::of(item), item.message()) else { return Vec::new() };
    let passage = |highlight: &Highlight| {
        let place = highlight.start..highlight.end;
        let read = said.read(&place);
        if read.is_empty() { written(&message, &place).unwrap_or_default().to_string() } else { read }
    };
    item.highlights.iter().map(|highlight| (highlight, passage(highlight))).collect()
}

/// What of `message` is in the place, when it is one of its.
pub fn written<'a>(message: &'a str, place: &Place) -> Option<&'a str> {
    message.get(place.start as usize..place.end as usize).filter(|written| !written.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(message: &'a str, start: &str, end: Option<&str>) -> Vec<&'a str> {
        let places = Said::markdown(message).places(start, end);
        places.into_iter().map(|place| &message[place.start as usize..place.end as usize]).collect()
    }

    #[test]
    fn a_passage_is_found_through_markdown() {
        let message =
            "All three run **1.4.2**, see [the log](https://a.b/c).\n\n- `web` took *two* tries\n- ro**ll**back";
        assert_eq!(found(message, "run 1.4.2, see the log.", None), ["run **1.4.2**, see [the log](https://a.b/c)."]);
        assert_eq!(found(message, "run **1.4.2**", None), ["run **1.4.2"]);
        assert_eq!(found(message, "- `web` took", Some("rollback")), ["web` took *two* tries\n- ro**ll**back"]);
        assert_eq!(found(message, "All three", Some("two\ntries")).len(), 1);
        assert!(found(message, "web took three", None).is_empty());
        assert!(found(message, "all three", None).is_empty(), "in another case");
        assert!(found(message, " ", None).is_empty() && found(message, "All", Some("")).is_empty());
    }

    #[test]
    fn only_whole_words_as_they_are_spaced_count() {
        assert_eq!(found("A rerun, a run and running", "run", None).len(), 1);
        assert!(found("It took 14.2 s", "1 4.2", None).is_empty() && found("It took 14.2 s", "4.2", None).is_empty());
        assert_eq!(found("移行は金曜日に始まる", "金曜日", None), ["金曜日"]);
        assert_eq!(found("1. Stop it\n2. Wait 5 min", "1. Stop it", Some("Wait 5")), ["Stop it\n2. Wait 5"]);
        assert_eq!(found("We need 3. Then go", "3. Then", None), ["3. Then"]);
    }

    #[test]
    fn every_place_that_reads_so_is_found() {
        let message = "It is up. It is up, and done. So done.";
        assert_eq!(found(message, "It is up", None).len(), 2);
        let through = ["It is up. It is up, and done", "It is up. It is up, and done. So done", "It is up, and done"];
        assert_eq!(found(message, "It is up", Some("done"))[..3], through);
        assert_eq!(found(message, "It is up", Some("done")).len(), 4);
    }

    #[test]
    fn what_was_written_otherwise_is_taken_whole() {
        assert_eq!(found("Tom &amp; Ann \\*left\\*", "Tom & Ann *left*", None), ["Tom &amp; Ann \\*left\\*"]);
        let image = "![a](/a b.png) ü🚀 *is* out";
        assert_eq!(found(image, "ü🚀 is", None), ["ü🚀 *is"]);
        assert_eq!(found("``a ` b`` c", "a ` b c", None), ["a ` b`` c"]);
    }

    #[test]
    fn a_passage_goes_over_code_blocks_but_is_never_in_them_alone() {
        let message = "Run it:\n\n```sh\nnpm test\n```\n\nThen rest.\n\n```openui-lang\nroot = Card()\n```";
        assert_eq!(found(message, "Run it:", Some("Then")).len(), 1);
        assert!(found(message, "npm test", None).is_empty() && found(message, "root", None).is_empty());
        assert_eq!(Said::markdown(message).read(&(0..46)), "Run it: npm test Then rest.");
    }

    #[test]
    fn a_place_reads_with_what_is_around_it() {
        let message = format!("{} **here** {}", "a".repeat(50), "b ".repeat(50));
        let said = Said::markdown(&message);
        let [place] = &said.places("here", None)[..] else { panic!("one place") };
        assert_eq!(said.around(place), format!("…{} here{}…", "a".repeat(40), " b".repeat(40)));
    }
}
