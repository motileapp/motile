//! A reply's prose as blocks ready to draw: paragraphs with their styled stretches and links,
//! code boxes, rules and tables. The core counts in UTF-16 units; here every range is in bytes of
//! the paragraph's own text, and the core's line separators are line breaks, which GPUI breaks
//! lines at and which other apps take for them.

use std::ops::Range;

use gpui_kit::SharedString;
use motile_core::render::markdown::{BOLD, CODE, ITALIC, Para, ParaKind, Prose, STRIKE};
use motile_core::render::rows::{ChipMember, SkillChip};
use motile_protocol::quotes;

use crate::ui::rich_text::Highlighted;
use crate::ui::skill_chip::Kind;

#[derive(Clone, Debug, PartialEq)]
pub enum ParaStyle {
    Body,
    Heading(u8),
    /// A list item, its marker apart from its text. Without a marker it is a further paragraph
    /// of the item. `quotes` has, for each quote it is in, how many lists that quote is in.
    ListItem {
        depth: u8,
        marker: Option<SharedString>,
        quotes: Vec<u8>,
    },
    Quote(u8),
}

const QUOTE_INDENT: f32 = 14.;
/// How far in a list item's marker is from where its list starts.
pub const MARKER_INDENT: f32 = 4.;

/// How far in a paragraph's text and marker are, and the bars of the quotes it is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Indents {
    pub text: f32,
    pub marker: f32,
    pub bars: Vec<f32>,
}

impl ParaStyle {
    /// Its indents in lists `list_indent` apart, its text `overrun` further in for a wide marker.
    pub fn indents(&self, list_indent: f32, overrun: f32) -> Indents {
        let bar = |level: usize, lists: u8| level as f32 * QUOTE_INDENT + f32::from(lists) * list_indent + 1.;
        match self {
            Self::ListItem { depth, quotes, .. } => {
                let around = quotes.iter().filter(|lists| *lists < depth).count();
                let bars = quotes.iter().enumerate();
                Indents {
                    text: quotes.len() as f32 * QUOTE_INDENT + f32::from(*depth) * list_indent + overrun,
                    marker: around as f32 * QUOTE_INDENT + f32::from(*depth - 1) * list_indent + MARKER_INDENT,
                    bars: bars
                        .map(|(level, lists)| bar(level, *lists) + if level < around { 0. } else { overrun })
                        .collect(),
                }
            }
            Self::Quote(depth) => Indents {
                text: f32::from(*depth) * QUOTE_INDENT,
                marker: 0.,
                bars: (0..usize::from(*depth)).map(|level| bar(level, 0)).collect(),
            },
            Self::Body | Self::Heading(_) => Indents::default(),
        }
    }

    pub fn is_quoted(&self) -> bool {
        match self {
            Self::ListItem { quotes, .. } => !quotes.is_empty(),
            Self::Quote(_) => true,
            Self::Body | Self::Heading(_) => false,
        }
    }
}

/// A chip of a text, by bytes of it: what it says, what it stands for, and the thread, the reply,
/// the file, the attachment or the model's, the server's or the server group's card it opens.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub range: Range<usize>,
    pub label: String,
    pub kind: Kind,
    pub url: Option<String>,
    /// The bot an @mention names, with its face.
    pub member: Option<ChipMember>,
    /// The link, the path or the model's id the text writes for it.
    pub written: Option<String>,
}

impl Chip {
    fn of(range: Range<usize>, chip: &SkillChip) -> Self {
        let kind = match (&chip.quote, &chip.thread, &chip.file, chip.command) {
            _ if let Some(model) = &chip.model => Kind::Model(model.agent),
            _ if let Some(server) = &chip.server => {
                Kind::Server(crate::models::mention_icon(&server.icon, server.group))
            }
            _ if chip.member.is_some() => Kind::Member,
            _ if let Some(attachment) = &chip.attachment => Kind::Attachment(attachment.kind),
            (Some(quote), _, _, _) if quote.kind == quotes::Kind::Reply => Kind::Reply,
            (Some(_), _, _, _) => Kind::Quote,
            (None, Some(_), _, _) => Kind::Thread,
            (None, None, Some(_), _) => Kind::File,
            (None, None, None, true) => Kind::command(&chip.name),
            (None, None, None, false) => Kind::Skill,
        };
        let url = chip
            .model
            .as_ref()
            .map(|model| model.url.clone())
            .or_else(|| chip.server.as_ref().map(crate::transcript::mention_cards::server_chip_url))
            .or_else(|| chip.quote.as_ref().map(crate::transcript::quotes::address))
            .or_else(|| chip.thread.as_ref().map(|thread| thread.url.clone()))
            .or_else(|| chip.file.as_ref().map(crate::transcript::file_links::address))
            .or_else(|| chip.member.as_ref().map(crate::transcript::mention_cards::chip_url))
            .or_else(|| chip.attachment.as_ref().map(crate::transcript::attachment_links::address));
        let written = (chip.quote.as_ref().map(|quote| &quote.written))
            .or_else(|| chip.thread.as_ref().map(|thread| &thread.written))
            .or_else(|| chip.file.as_ref().map(|file| &file.written))
            .or_else(|| chip.model.as_ref().map(|model| &model.written))
            .cloned();
        Self { range, label: chip.label.clone(), kind, url, member: chip.member.clone(), written }
    }
}

/// A paragraph: its text, the stretches of it that aren't plain, its links and the chips of the
/// threads it links to.
#[derive(Clone, Debug)]
pub struct TextPara {
    pub style: ParaStyle,
    pub text: SharedString,
    /// The style bits of the core (`BOLD`, `ITALIC`, `CODE`, `STRIKE`, `LINK`) by byte range.
    pub runs: Vec<(Range<usize>, u32)>,
    pub links: Vec<(Range<usize>, String)>,
    pub chips: Vec<Chip>,
    /// The highlighted words of it, with the highlight's id.
    pub highlights: Vec<Highlighted>,
    /// More room above it than its style keeps, where a list, a quote or a table ended.
    pub extra_above: f32,
    /// Where its text starts in the row's, in UTF-16 units.
    pub source: u32,
}

#[derive(Clone, Debug)]
pub struct CodeBox {
    pub language: String,
    pub code: SharedString,
    /// The colours of the code by byte range, as the core's palette indices; `None` until it
    /// has been highlighted.
    pub spans: Option<Vec<(Range<usize>, u32)>>,
    pub indent: f32,
    /// Where the code starts in the row's text, in UTF-16 units.
    pub source: u32,
}

#[derive(Clone, Debug)]
pub struct TableCell {
    pub para: TextPara,
    pub header: bool,
    /// 0 left, 1 centre, 2 right.
    pub align: u8,
}

#[derive(Clone, Debug)]
pub enum ProseBlock {
    Para(TextPara),
    Code(CodeBox),
    Rule,
    Table { columns: usize, rows: Vec<Vec<TableCell>>, extra_above: f32 },
}

#[derive(Clone, Debug)]
pub struct PreparedProse {
    pub blocks: Vec<ProseBlock>,
    /// The text as plain text, for copying a whole reply.
    pub plain: String,
}

/// What a paragraph keeps from the one after it.
pub fn spacing_after(style: &ParaStyle) -> f32 {
    match style {
        ParaStyle::Body => BLOCK_GAP,
        ParaStyle::Heading(_) => 8.,
        ParaStyle::ListItem { .. } => 6.,
        ParaStyle::Quote(_) => 8.,
    }
}

/// What a paragraph, a list, a quote and a table keep from what follows them.
pub const BLOCK_GAP: f32 = 12.;
pub const HEADING_GAP: f32 = 14.;
/// The room between a paragraph's lines, which the Mac keeps under its last line too.
pub const LINE_SPACING: f32 = 7.;

/// Turns a stretch of the core's text, in UTF-16 units, into a string of its own, and says
/// where each of its units is in that string.
struct Piece {
    text: String,
    /// The byte offset in `text` of each UTF-16 unit of the stretch, and of its end.
    bytes: Vec<usize>,
}

impl Piece {
    fn new(units: &[u16]) -> Self {
        let mut text = String::new();
        let mut bytes = Vec::with_capacity(units.len() + 1);
        for result in char::decode_utf16(units.iter().copied()) {
            let character = result.unwrap_or('\u{fffd}');
            let character = if character == '\u{2028}' { '\n' } else { character };
            bytes.push(text.len());
            if character.len_utf16() == 2 {
                bytes.push(text.len());
            }
            text.push(character);
        }
        bytes.push(text.len());
        Self { text, bytes }
    }

    /// The bytes of a range of units of the stretch, clamped to it.
    fn range(&self, start: u32, len: u32) -> Option<Range<usize>> {
        let count = self.bytes.len() - 1;
        let start = (start as usize).min(count);
        let end = (start + len as usize).min(count);
        (end > start).then(|| self.bytes[start]..self.bytes[end])
    }
}

fn trimmed_end(piece: &mut Piece) {
    while piece.text.ends_with('\n') {
        piece.text.pop();
    }
    let len = piece.text.len();
    for byte in piece.bytes.iter_mut() {
        *byte = (*byte).min(len);
    }
}

fn block_of(kind: &ParaKind) -> String {
    match kind {
        ParaKind::ListItem { quotes, .. } if !quotes.is_empty() => "quote".into(),
        ParaKind::ListItem { .. } => "list".into(),
        ParaKind::Quote { .. } => "quote".into(),
        ParaKind::Cell { table, .. } => format!("table {table}"),
        _ => String::new(),
    }
}

/// `text` as it is copied: each chip as the reply writes it.
fn copied(text: &str, chips: &[Chip]) -> String {
    let mut copied = String::with_capacity(text.len());
    let mut at = 0;
    for chip in chips {
        let Some(written) = &chip.written else { continue };
        copied.push_str(&text[at..chip.range.start]);
        copied.push_str(written);
        at = chip.range.end;
    }
    copied.push_str(&text[at..]);
    copied
}

/// Reads the core's prose into blocks.
pub fn prepare(prose: &Prose) -> PreparedProse {
    let units: Vec<u16> = prose.text.encode_utf16().collect();
    let mut blocks: Vec<ProseBlock> = Vec::new();
    let mut plain = String::new();
    let mut previous: Option<&Para> = None;
    for para in &prose.paras {
        let start = para.start.min(units.len() as u32);
        let end = (para.start + para.len).min(units.len() as u32);
        let code = matches!(para.kind, ParaKind::Pre { .. });
        let mut piece = Piece::new(&units[start as usize..end as usize]);
        trimmed_end(&mut piece);
        // What follows a list, a quote or a table brings the rest of the gap.
        let ended = previous.map(|previous| block_of(&previous.kind)).unwrap_or_default();
        let extra_above = if !code && !ended.is_empty() && ended != block_of(&para.kind) {
            let above = previous
                .map(|previous| style_of(&previous.kind))
                .map(|style| spacing_after(&style))
                .unwrap_or(BLOCK_GAP);
            BLOCK_GAP - above
        } else {
            0.
        };
        let beside = matches!(para.kind, ParaKind::Cell { column, .. } if column > 0)
            && matches!(previous.map(|previous| &previous.kind), Some(ParaKind::Cell { .. }));
        if beside {
            plain.push('\t');
        } else if !plain.is_empty() {
            plain.push('\n');
        }
        previous = Some(para);
        let runs: Vec<(Range<usize>, u32)> = prose
            .runs
            .iter()
            .filter(|run| run[0] < end && run[0] + run[1] > start)
            .filter_map(|run| {
                let from = run[0].max(start) - start;
                let to = (run[0] + run[1]).min(end) - start;
                piece.range(from, to - from).map(|range| (range, run[2]))
            })
            .collect();
        let links: Vec<(Range<usize>, String)> = prose
            .links
            .iter()
            .filter(|link| link.start < end && link.start + link.len > start)
            .filter_map(|link| {
                let from = link.start.max(start) - start;
                let to = (link.start + link.len).min(end) - start;
                piece.range(from, to - from).map(|range| (range, link.url.clone()))
            })
            .collect();
        let chips: Vec<Chip> = prose
            .chips
            .iter()
            .filter(|chip| chip.start >= start && chip.start + chip.len <= end)
            .filter_map(|chip| Some(Chip::of(piece.range(chip.start - start, chip.len)?, chip)))
            .collect();
        plain.push_str(&copied(&piece.text, &chips));

        let highlights: Vec<Highlighted> = prose
            .highlights
            .iter()
            .filter(|mark| mark.start < end && mark.start + mark.len > start)
            .filter_map(|mark| {
                let (from, to) = (mark.start.max(start) - start, (mark.start + mark.len).min(end) - start);
                Some((piece.range(from, to - from)?, mark.id.clone().into()))
            })
            .collect();

        match &para.kind {
            ParaKind::Pre { depth, language, spans, .. } => {
                let spans = spans.as_ref().map(|spans| {
                    spans
                        .chunks(3)
                        .filter(|span| span.len() == 3 && span[2] > 0)
                        .filter_map(|span| piece.range(span[0], span[1]).map(|range| (range, span[2])))
                        .collect()
                });
                blocks.push(ProseBlock::Code(CodeBox {
                    language: language.clone(),
                    code: piece.text.into(),
                    spans,
                    indent: *depth as f32 * 22.,
                    source: start,
                }));
            }
            ParaKind::Rule => blocks.push(ProseBlock::Rule),
            ParaKind::Cell { row, column, columns, header, align, .. } => {
                let cell = TableCell {
                    para: TextPara {
                        style: ParaStyle::Body,
                        text: piece.text.into(),
                        runs,
                        links,
                        chips,
                        highlights,
                        extra_above: 0.,
                        source: start,
                    },
                    header: *header,
                    align: *align,
                };
                let starts_table =
                    !matches!(blocks.last(), Some(ProseBlock::Table { .. })) || (*row == 0 && *column == 0);
                if starts_table {
                    blocks.push(ProseBlock::Table {
                        columns: (*columns).max(1) as usize,
                        rows: Vec::new(),
                        extra_above,
                    });
                }
                let Some(ProseBlock::Table { rows, .. }) = blocks.last_mut() else { continue };
                let row = *row as usize;
                while rows.len() <= row {
                    rows.push(Vec::new());
                }
                rows[row].push(cell);
            }
            kind => {
                let mut style = style_of(kind);
                let mut text = piece.text;
                let mut runs = runs;
                let mut links = links;
                let mut chips = chips;
                let mut highlights = highlights;
                let mut source = start;
                if let ParaStyle::ListItem { marker: Some(_), depth, quotes } = &style {
                    // The text starts with the marker and a tab.
                    if let Some(tab) = text.find('\t') {
                        let marker: String = text[..tab].to_string();
                        let cut = tab + 1;
                        source += text[..cut].encode_utf16().count() as u32;
                        text = text[cut..].to_string();
                        let shift =
                            |range: &Range<usize>| range.start.saturating_sub(cut)..range.end.saturating_sub(cut);
                        runs = runs
                            .iter()
                            .map(|(range, bits)| (shift(range), *bits))
                            .filter(|(range, _)| !range.is_empty())
                            .collect();
                        links = links
                            .iter()
                            .map(|(range, url)| (shift(range), url.clone()))
                            .filter(|(range, _)| !range.is_empty())
                            .collect();
                        chips = chips
                            .into_iter()
                            .map(|chip| Chip { range: shift(&chip.range), ..chip })
                            .filter(|chip| !chip.range.is_empty())
                            .collect();
                        highlights = highlights
                            .iter()
                            .map(|(range, id)| (shift(range), id.clone()))
                            .filter(|(range, _)| !range.is_empty())
                            .collect();
                        style =
                            ParaStyle::ListItem { depth: *depth, marker: Some(marker.into()), quotes: quotes.clone() };
                    }
                }
                blocks.push(ProseBlock::Para(TextPara {
                    style,
                    text: text.into(),
                    runs,
                    links,
                    chips,
                    highlights,
                    extra_above,
                    source,
                }));
            }
        }
    }
    PreparedProse { blocks, plain }
}

fn style_of(kind: &ParaKind) -> ParaStyle {
    match kind {
        ParaKind::Heading { level } => ParaStyle::Heading(*level),
        ParaKind::ListItem { depth, marker, quotes } => ParaStyle::ListItem {
            depth: (*depth).max(1),
            marker: marker.then(|| SharedString::from("")),
            quotes: quotes.clone(),
        },
        ParaKind::Quote { depth } => ParaStyle::Quote(*depth),
        _ => ParaStyle::Body,
    }
}

pub fn is_bold(bits: u32) -> bool {
    bits & BOLD != 0
}

pub fn is_italic(bits: u32) -> bool {
    bits & ITALIC != 0
}

pub fn is_code(bits: u32) -> bool {
    bits & CODE != 0
}

pub fn is_strike(bits: u32) -> bool {
    bits & STRIKE != 0
}

/// The links of a message, from the core's UTF-16 units to bytes of its text.
pub fn link_ranges(text: &str, links: &[motile_core::render::markdown::Link]) -> Vec<(Range<usize>, String)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let piece = Piece::new(&units);
    links.iter().filter_map(|link| piece.range(link.start, link.len).map(|range| (range, link.url.clone()))).collect()
}

/// The chips of a message, its skills and the threads it links to, from the core's UTF-16 units to
/// bytes of its text.
pub fn skill_ranges(text: &str, skills: &[SkillChip]) -> Vec<Chip> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let piece = Piece::new(&units);
    skills.iter().filter_map(|skill| Some(Chip::of(piece.range(skill.start, skill.len)?, skill))).collect()
}

/// Text with the core's `[start, length, style bits]` runs and its links, all in UTF-16 units, as
/// the string GPUI sets and its runs and links by bytes of it.
#[allow(clippy::type_complexity)]
pub fn rich(
    text: &str,
    runs: &[[u32; 3]],
    links: &[motile_core::render::markdown::Link],
) -> (String, Vec<(Range<usize>, u32)>, Vec<(Range<usize>, String)>) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let piece = Piece::new(&units);
    let runs = runs.iter().filter_map(|run| piece.range(run[0], run[1]).map(|range| (range, run[2]))).collect();
    let links = links
        .iter()
        .filter_map(|link| piece.range(link.start, link.len).map(|range| (range, link.url.clone())))
        .collect();
    (piece.text, runs, links)
}

/// Spans of the core, `[start, length, colour]` in UTF-16 units of `code`, as byte ranges.
pub fn code_spans(code: &str, spans: &[u32]) -> Vec<(Range<usize>, u32)> {
    let units: Vec<u16> = code.encode_utf16().collect();
    let piece = Piece::new(&units);
    spans
        .chunks(3)
        .filter(|span| span.len() == 3 && span[2] > 0)
        .filter_map(|span| piece.range(span[0], span[1]).map(|range| (range, span[2])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_core::render::markdown::{Block, parse, parse_in};
    use motile_protocol::wire::PointedFile;

    fn prose(markdown: &str) -> PreparedProse {
        let Some(Block::Prose(prose)) = parse(markdown).into_iter().next() else { panic!("no prose") };
        prepare(&prose)
    }

    #[test]
    fn runs_and_links_are_bytes_of_their_paragraph() {
        let prepared = prose("Café **bold** and [a link](https://x.y)\n\nSecond `code`");
        let ProseBlock::Para(first) = &prepared.blocks[0] else { panic!("not a paragraph") };
        let (range, bits) = &first.runs[0];
        assert_eq!(&first.text[range.clone()], "bold");
        assert!(is_bold(*bits));
        assert_eq!(&first.text[first.links[0].0.clone()], "a link");
        let ProseBlock::Para(second) = &prepared.blocks[1] else { panic!("not a paragraph") };
        assert_eq!(&second.text[second.runs[0].0.clone()], "code");
    }

    #[test]
    fn a_thread_s_link_is_a_chip_of_its_paragraph_that_opens_it() {
        let prepared = prose("Intro\n\n- see [Fix the clamp](motile://thread/s1/t1) first");
        let ProseBlock::Para(item) = &prepared.blocks[1] else { panic!("not a paragraph") };
        let chip = &item.chips[0];
        assert_eq!(&item.text[chip.range.clone()], "\u{a0}Fix the clamp");
        assert_eq!((chip.kind, chip.url.as_deref()), (Kind::Thread, Some("motile://thread/s1/t1")));
        assert!(item.links.is_empty());
    }

    #[test]
    fn a_path_to_a_file_of_the_folder_is_a_chip_that_opens_it_at_its_lines() {
        let Some(Block::Prose(prose)) = parse_in(
            "See [`src/hub.rs`](src/hub.rs#L4) now",
            &[],
            &[PointedFile { named: "src/hub.rs".into(), path: "src/hub.rs".into() }],
        )
        .into_iter()
        .next() else {
            panic!("no prose")
        };
        let prepared = prepare(&prose);
        let ProseBlock::Para(para) = &prepared.blocks[0] else { panic!("not a paragraph") };
        let chip = &para.chips[0];
        assert_eq!(&para.text[chip.range.clone()], "\u{a0}hub.rs · L4");
        assert_eq!(chip.kind, Kind::File);
        let file = chip.url.as_deref().and_then(crate::transcript::file_links::parse).expect("a file's address");
        assert_eq!((file.path.as_str(), file.line, file.written.as_str()), ("src/hub.rs", Some(4), "src/hub.rs#L4"));
        assert!(para.links.is_empty());
    }

    #[test]
    fn a_quote_and_an_answer_are_chips_that_bring_their_reply_into_sight() {
        let (quote, reply) = ("[the clamp keeps](motile://quote/s1/t1/i1)", "[Fixed it](motile://reply/s1/t1/i2)");
        let text = format!("See {quote} and {reply}");
        let chips = skill_ranges(&text, &motile_core::render::rows::skill_chips(&text, &[]));
        let kinds: Vec<Kind> = chips.iter().map(|chip| chip.kind).collect();
        assert_eq!(kinds, vec![Kind::Quote, Kind::Reply]);
        let written: Vec<String> = chips
            .iter()
            .map(|chip| crate::transcript::quotes::parse(chip.url.as_deref().unwrap_or_default()).unwrap().written)
            .collect();
        assert_eq!(written, vec![quote, reply]);
        assert_eq!(&text[chips[1].range.clone()], reply);
    }

    #[test]
    fn a_model_s_mention_is_a_chip_of_its_agent_that_opens_its_card() {
        let text = "Have model:codex/gpt-6.2-sol look";
        let chips = skill_ranges(text, &motile_core::render::rows::skill_chips(text, &[]));
        assert_eq!(chips.len(), 1);
        assert_eq!(&text[chips[0].range.clone()], "model:codex/gpt-6.2-sol");
        let url = Some("motile://model/codex/gpt-6.2-sol");
        assert_eq!((chips[0].kind, chips[0].url.as_deref()), (Kind::Model(motile_protocol::wire::Agent::Codex), url));
    }

    #[test]
    fn a_server_s_mention_is_a_chip_of_its_icon_that_opens_its_card() {
        let text = "Run it on [studio](motile://server/ab12) now";
        let chips = skill_ranges(text, &motile_core::render::rows::skill_chips(text, &[]));
        assert_eq!(chips.len(), 1);
        assert_eq!(
            (&text[chips[0].range.clone()], chips[0].label.as_str()),
            ("[studio](motile://server/ab12)", "studio")
        );
        let url = Some("motile://server/ab12");
        assert_eq!((chips[0].kind, chips[0].url.as_deref()), (Kind::Server("server"), url));
    }

    #[test]
    fn a_server_group_s_mention_is_a_chip_of_the_group_symbol_that_opens_its_card() {
        let text = "Run it on [Minis](motile://server-group/5f1c-77ab) now";
        let chips = skill_ranges(text, &motile_core::render::rows::skill_chips(text, &[]));
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].label, "Minis");
        let url = Some("motile://server-group/5f1c-77ab");
        assert_eq!((chips[0].kind, chips[0].url.as_deref()), (Kind::Server("group"), url));
    }

    #[test]
    fn line_breaks_inside_a_paragraph_break_its_lines() {
        let prepared = prose("first line\nsecond line\n\n- one\n  two");
        let ProseBlock::Para(first) = &prepared.blocks[0] else { panic!("not a paragraph") };
        assert_eq!(first.text.as_ref(), "first line\nsecond line");
        let ProseBlock::Para(item) = &prepared.blocks[1] else { panic!("not a paragraph") };
        assert_eq!(item.text.as_ref(), "one\ntwo");
        assert_eq!(prepared.plain, "first line\nsecond line\n•\tone\ntwo");
    }

    #[test]
    fn list_items_keep_their_marker_apart() {
        let prepared = prose("- one\n- two");
        let ProseBlock::Para(item) = &prepared.blocks[0] else { panic!("not a paragraph") };
        assert_eq!(item.text.as_ref(), "one");
        assert!(
            matches!(&item.style, ParaStyle::ListItem { marker: Some(marker), depth: 1, .. } if marker.as_ref() == "•")
        );
    }

    #[test]
    fn a_quote_s_bar_is_beside_what_it_quotes() {
        let indents = |text: &str| -> Vec<(f32, Vec<f32>)> {
            let blocks = prose(text).blocks;
            let paras = blocks.iter().filter_map(|block| match block {
                ProseBlock::Para(para) => Some(para.style.indents(22., 0.)),
                _ => None,
            });
            paras.map(|indents| (indents.text, indents.bars)).collect()
        };
        assert_eq!(indents("1. one\n\n   > quoted"), [(22., vec![]), (36., vec![23.])]);
        assert_eq!(indents("> 1. one"), [(36., vec![1.])]);
        assert_eq!(indents("> - one\n>\n>   > inner"), [(36., vec![1.]), (50., vec![1., 37.])]);
        assert_eq!(indents("> one\n>\n> > two"), [(14., vec![1.]), (28., vec![1., 15.])]);
    }

    #[test]
    fn a_marker_is_outside_the_quote_its_item_starts_with() {
        let ProseBlock::Para(item) = &prose("- > quoted").blocks[0] else { panic!("not a paragraph") };
        assert_eq!(item.style.indents(22., 0.), Indents { text: 36., marker: 4., bars: vec![23.] });
        assert_eq!(item.style.indents(22., 22.), Indents { text: 58., marker: 4., bars: vec![45.] });
    }

    #[test]
    fn a_reply_is_copied_with_its_quotes_as_it_writes_them() {
        let link = "[Drag to rotate, pinch or scroll to zoom](motile://quote/s1/t1/i1)";
        let prepared = prose(&format!("- See {link}, then\n- {link}"));
        assert_eq!(prepared.plain, format!("•\tSee {link}, then\n•\t{link}"));
    }

    #[test]
    fn a_table_is_one_block_of_rows() {
        let prepared = prose("| a | b |\n|---|---|\n| 1 | 2 |");
        let ProseBlock::Table { columns, rows, .. } = &prepared.blocks[0] else { panic!("not a table") };
        assert_eq!(*columns, 2);
        assert_eq!(rows.len(), 2);
        assert!(rows[0][0].header);
        assert_eq!(rows[1][1].para.text.as_ref(), "2");
        assert_eq!(prepared.plain, "a\tb\n1\t2");
    }
}
