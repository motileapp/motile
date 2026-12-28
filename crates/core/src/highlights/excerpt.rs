//! What a highlight covers of its message, as its Highlights tab shows it: the paragraphs, the lists
//! and the styles the chat has, without what only the chat can open or draw.

use crate::render::markdown::{self, BOLD, CODE, LINK, Para, ParaKind, Prose};
use crate::render::rows::{Row, RowKind, SkillChip};
use motile_protocol::wire::Highlight;

use super::Message;

/// How much of a highlight is styled, in UTF-16 units: more than the lines a client shows hold.
const SHOWN: u32 = 1200;

const BETWEEN_CELLS: &str = " · ";

/// The highlighted words of the rows, and the code between them.
pub fn of(rows: &[Row], message: &Message, highlight: &Highlight) -> Option<Prose> {
    let marks = super::marks(message, std::slice::from_ref(highlight));
    let marked = |marks: &Vec<super::Mark>| !marks.is_empty();
    let (first, last) = (marks.iter().position(marked)?, marks.iter().rposition(marked)?);
    let mut excerpt = Excerpt::default();
    for (row, marks) in rows.iter().zip(&marks).take(last + 1).skip(first) {
        for mark in marks {
            excerpt.add(row, mark.start, mark.start + mark.len);
        }
        if let RowKind::Code { code, .. } = &row.kind {
            excerpt.paragraph(ParaKind::Body, &code.trim_end().replace('\n', "\u{2028}"), CODE);
        }
    }
    excerpt.settle();
    Some(excerpt.prose).filter(|prose| !prose.paras.is_empty())
}

/// Plain text as an excerpt, a paragraph for each line.
pub fn plain(text: &str) -> Prose {
    let mut excerpt = Excerpt::default();
    text.lines().for_each(|line| excerpt.paragraph(ParaKind::Body, line, 0));
    excerpt.prose
}

/// The excerpt as text to copy.
pub fn text(prose: &Prose) -> String {
    prose.text.trim_end().replace('\u{2028}', "\n").replace('\t', " ")
}

/// The start of the excerpt, as much of it as is shown.
pub fn start(mut prose: Prose) -> Prose {
    let mut end = 0;
    let kept = prose.text.char_indices().find(|(_, character)| {
        end += character.len_utf16() as u32;
        end > SHOWN
    });
    let Some((cut, _)) = kept else { return prose };
    prose.text.truncate(cut);
    let end = markdown::utf16_len(&prose.text);
    prose.paras.retain(|para| para.start < end);
    prose.runs.retain(|run| run[0] < end);
    prose.paras.iter_mut().for_each(|para| para.len = para.len.min(end - para.start));
    prose.runs.iter_mut().for_each(|run| run[1] = run[1].min(end - run[0]));
    prose
}

#[derive(Default)]
struct Excerpt {
    prose: Prose,
    len: u32,
    /// The table row the last paragraph is of.
    cells: Option<(u16, u16)>,
}

impl Excerpt {
    fn add(&mut self, row: &Row, from: u32, to: u32) {
        match &row.kind {
            RowKind::Prose { prose } => {
                let units: Vec<u16> = prose.text.encode_utf16().collect();
                for para in &prose.paras {
                    self.part(&units, &prose.runs, &prose.chips, para, from, to);
                }
            }
            RowKind::User { text, skills, .. } => {
                let units: Vec<u16> = text.encode_utf16().collect();
                let mut start = 0;
                for line in units.split_inclusive(|unit| *unit == u16::from(b'\n')) {
                    let para = Para { start, len: line.len() as u32, kind: ParaKind::Body };
                    self.part(&units, &[], skills, &para, from, to);
                    start += para.len;
                }
            }
            _ => {}
        }
    }

    /// Adds what of the paragraph is between `from` and `to`.
    fn part(&mut self, units: &[u16], runs: &[[u32; 3]], chips: &[SkillChip], para: &Para, from: u32, to: u32) {
        let (mut start, mut end) = (from.max(para.start), to.min(para.start + para.len));
        while end > start && matches!(units[end as usize - 1], 0x0a | 0x20) {
            end -= 1;
        }
        if start >= end {
            return;
        }
        let (kind, whole) = match &para.kind {
            ParaKind::Rule => return,
            ParaKind::Heading { .. } => (ParaKind::Body, BOLD),
            ParaKind::Pre { .. } => (ParaKind::Body, CODE),
            ParaKind::Cell { table, row, header, .. } => {
                let (cell, whole) = ((*table, *row), if *header { BOLD } else { 0 });
                if self.cells.replace(cell) == Some(cell) {
                    return self.beside(units, runs, chips, start, end, whole);
                }
                self.open(ParaKind::Body);
                return self.write(units, runs, chips, start, end, whole);
            }
            ParaKind::ListItem { depth, marker, quotes } => {
                let words = units[para.start as usize..end as usize].iter().position(|unit| *unit == u16::from(b'\t'));
                let words = words.filter(|_| *marker).map(|tab| para.start + tab as u32 + 1);
                let marker = words.is_some_and(|words| start <= words);
                start = if marker { para.start } else { start };
                (ParaKind::ListItem { depth: *depth, marker, quotes: quotes.clone() }, 0)
            }
            kind => (kind.clone(), 0),
        };
        self.cells = None;
        self.open(kind);
        self.write(units, runs, chips, start, end, whole);
    }

    fn paragraph(&mut self, kind: ParaKind, text: &str, style: u32) {
        self.cells = None;
        self.open(kind);
        let start = self.len;
        self.push(text);
        self.style(start, style);
    }

    fn beside(&mut self, units: &[u16], runs: &[[u32; 3]], chips: &[SkillChip], start: u32, end: u32, whole: u32) {
        self.push(BETWEEN_CELLS);
        self.write(units, runs, chips, start, end, whole);
    }

    fn open(&mut self, kind: ParaKind) {
        if !self.prose.paras.is_empty() {
            self.push("\n");
        }
        self.prose.paras.push(Para { start: self.len, len: 0, kind });
    }

    /// Writes the units with their styles, each chip as its label.
    fn write(&mut self, units: &[u16], runs: &[[u32; 3]], chips: &[SkillChip], start: u32, end: u32, whole: u32) {
        let mut cuts: Vec<u32> = runs.iter().flat_map(|run| [run[0], run[0] + run[1]]).collect();
        cuts.extend(chips.iter().flat_map(|chip| [chip.start, chip.start + chip.len]));
        cuts.retain(|cut| (start..end).contains(cut));
        cuts.extend([start, end]);
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let at = self.len;
            if let Some(chip) = chips.iter().find(|chip| (chip.start..chip.start + chip.len).contains(&from)) {
                if from == chip.start.max(start) {
                    self.push(&chip.label);
                    self.style(at, whole);
                }
                continue;
            }
            self.push(&String::from_utf16_lossy(&units[from as usize..to as usize]));
            let covering = runs.iter().filter(|run| run[0] <= from && from < run[0] + run[1]);
            self.style(at, covering.fold(whole, |style, run| style | run[2]) & !LINK);
        }
    }

    fn push(&mut self, text: &str) {
        self.prose.text.push_str(text);
        let len = markdown::utf16_len(text);
        self.len += len;
        if let Some(para) = self.prose.paras.last_mut() {
            para.len += len;
        }
    }

    fn style(&mut self, start: u32, style: u32) {
        if style != 0 && start < self.len {
            self.prose.runs.push([start, self.len - start, style]);
        }
    }

    /// Lists start at the edge, however deep they were, and one item alone is no list.
    fn settle(&mut self) {
        let depths = self.prose.paras.iter().filter_map(|para| match para.kind {
            ParaKind::ListItem { depth, .. } => Some(depth),
            _ => None,
        });
        let shallowest = depths.min().unwrap_or(1).max(1);
        for para in &mut self.prose.paras {
            if let ParaKind::ListItem { depth, quotes, .. } = &mut para.kind {
                *depth = (*depth).max(1) - (shallowest - 1);
                quotes.iter_mut().for_each(|lists| *lists = lists.saturating_sub(shallowest - 1));
            }
        }
        let [para] = &mut self.prose.paras[..] else { return };
        let ParaKind::ListItem { marker, .. } = std::mem::replace(&mut para.kind, ParaKind::Body) else { return };
        let Some((mark, words)) = self.prose.text.split_once('\t').filter(|_| marker) else { return };
        let cut = markdown::utf16_len(mark) + 1;
        self.prose.text = words.to_string();
        para.len -= cut;
        self.prose.runs.iter_mut().for_each(|run| run[0] = run[0].saturating_sub(cut));
    }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Item;

    use super::*;
    use crate::render::rows;

    /// The excerpt's paragraphs, as `kind: text`, and its styled words.
    fn read(message: &str, words: &str) -> (Vec<String>, Vec<(String, u32)>) {
        let item: Item = serde_json::from_value(serde_json::json!({
            "id": "a", "seq": 1, "rev": 1, "created_at": 0.0, "type": "assistant", "text": message
        }))
        .unwrap();
        let rows = rows::rendered(&item, "/");
        let highlight = crate::highlights::highlight_of(message, "h", words, 0.0);
        let prose = of(&rows, &rows::message(&item, &rows), &highlight).unwrap();
        let units: Vec<u16> = prose.text.encode_utf16().collect();
        let slice = |start: u32, len: u32| String::from_utf16_lossy(&units[start as usize..(start + len) as usize]);
        let paras = prose.paras.iter().map(|para| {
            let kind = match para.kind {
                ParaKind::Body => "body".to_string(),
                ParaKind::ListItem { depth, .. } => format!("list {depth}"),
                ParaKind::Quote { .. } => "quote".to_string(),
                _ => panic!("an excerpt has no {:?}", para.kind),
            };
            format!("{kind}: {}", slice(para.start, para.len).trim_end())
        });
        (paras.collect(), prose.runs.iter().map(|run| (slice(run[0], run[1]), run[2])).collect())
    }

    #[test]
    fn an_excerpt_keeps_the_paragraphs_lists_and_styles_of_the_whole_message() {
        let message = "## Out now\n\nAll **three** run [1.4](https://a.b).\n\n- `web` took two\n  - once\n\n> Wait\n\n---\n\n\
                       ```sh\na\nb\n```\n\n| Who | Took |\n| - | - |\n| web | 2 |";
        let (paras, runs) = read(message, message);
        assert_eq!(
            paras,
            [
                "body: Out now",
                "body: All three run 1.4.",
                "list 1: •\tweb took two",
                "list 2: •\tonce",
                "quote: Wait",
                "body: a\u{2028}b",
                "body: Who · Took",
                "body: web · 2"
            ]
        );
        let styled = |words: &str| runs.iter().find(|(text, _)| text == words).map(|(_, style)| *style);
        assert_eq!((styled("Out now"), styled("three"), styled("web")), (Some(BOLD), Some(BOLD), Some(CODE)));
        assert_eq!((styled("a\u{2028}b"), styled("Who"), styled("1.4")), (Some(CODE), Some(BOLD), None));
    }

    #[test]
    fn an_excerpt_starts_and_ends_where_the_highlight_does() {
        let message = "One **two three** four.\n\n- first `item`\n- second item";
        assert_eq!(read(message, "three** four"), (vec!["body: three four".into()], vec![("three".into(), BOLD)]));
        let (paras, runs) = read(message, "item");
        assert_eq!((paras, runs), (vec!["body: item".into()], vec![("item".into(), CODE)]), "one item is no list");
        let (paras, _) = read(message, "four.\n\n- first `item`\n- second");
        assert_eq!(paras, ["body: four.", "list 1: •\tfirst item", "list 1: •\tsecond"]);
        let (paras, _) = read(message, "item`\n- second");
        assert_eq!(paras, ["list 1: item", "list 1: •\tsecond"]);
    }

    #[test]
    fn only_the_start_of_a_long_excerpt_is_shown() {
        let long = plain(&format!("{}\n{}\nend", "a".repeat(SHOWN as usize - 2), "\u{1f600}".repeat(9)));
        assert!(text(&long).ends_with("end"));
        let start = start(long);
        let last = start.paras.last().unwrap();
        assert_eq!((start.paras.len(), last.start + last.len), (1, markdown::utf16_len(&start.text)));
        assert!(start.text.len() <= SHOWN as usize);
    }
}
