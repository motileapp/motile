//! Markdown to blocks a client can draw without parsing anything: stretches of styled text, and
//! code blocks. Offsets are in UTF-16 units, which is what the clients' text systems count in.

use std::collections::HashMap;
use std::ops::Range;

use linkify::{LinkFinder, LinkKind};
use pulldown_cmark::{
    Alignment, CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeWithOffset,
};
use serde::{Deserialize, Serialize};

use motile_protocol::media::Bracketed;
use motile_protocol::model_mentions::Mention;
use motile_protocol::wire::PointedFile;
use motile_protocol::{quotes, thread_links};

use super::file_links;
use super::highlight::Spans;
use super::memory_links;
use super::rows::{ChipFile, ChipQuote, ChipThread, SkillChip, mention_chips};
use crate::bots::groups::MemberView;
use crate::highlights::Mark;

/// A prose block is closed at the next top-level boundary once it is this long, so that no
/// single row of the transcript is expensive to lay out.
const SPLIT_AFTER: u32 = 4000;

pub const BOLD: u32 = 1;
pub const ITALIC: u32 = 2;
pub const CODE: u32 = 4;
pub const STRIKE: u32 = 8;
pub const LINK: u32 = 16;
/// What a chip starts with: the room for its symbol, so that a client draws the chip on
/// its text as it is.
pub const CHIP_ROOM: char = '\u{a0}';

#[derive(Clone, PartialEq, Debug)]
pub enum Block {
    Prose(Prose),
    Code {
        language: String,
        code: String,
    },
    /// A program in a top-level `openui-lang` fence. `closed` once its closing fence has come.
    Ui {
        code: String,
        closed: bool,
    },
    /// An image the client has a file for. It stands on its own, after the text it was written in.
    Image {
        src: String,
        alt: String,
    },
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Prose {
    pub text: String,
    /// `[start, length, style bits]` for every stretch that isn't plain.
    pub runs: Vec<[u32; 3]>,
    pub links: Vec<Link>,
    pub paras: Vec<Para>,
    /// The threads it links to, each drawn as a chip in place of its link's text, and the files it
    /// points at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chips: Vec<SkillChip>,
    /// The words of it that are highlighted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<Mark>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Link {
    pub start: u32,
    pub len: u32,
    pub url: String,
}

/// A paragraph of the text and how it is set. The range includes the paragraph's line break.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Para {
    pub start: u32,
    pub len: u32,
    #[serde(flatten)]
    pub kind: ParaKind,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParaKind {
    Body,
    Heading {
        level: u8,
    },
    /// The text starts with the item's marker and a tab; `marker` is false for the further
    /// paragraphs of an item. `quotes` has, for each quote it is in, how many lists that quote is in.
    ListItem {
        depth: u8,
        marker: bool,
        quotes: Vec<u8>,
    },
    Quote {
        depth: u8,
    },
    /// A code block inside a list, a quote or a thought. Its lines are joined by line separators.
    Pre {
        depth: u8,
        language: String,
        #[serde(skip)]
        code: String,
        /// `None` until the code has been highlighted, like a code row's.
        spans: Option<Spans>,
    },
    Rule,
    Cell {
        table: u16,
        row: u16,
        column: u16,
        columns: u16,
        header: bool,
        align: u8,
    },
}

/// Where a stretch of a block's text was written.
#[derive(Clone, PartialEq, Debug)]
pub struct Source {
    /// Where it is in the block's text, in UTF-16 units.
    pub start: u32,
    pub len: u32,
    /// Where it is in the Markdown, in bytes.
    pub from: u32,
    pub to: u32,
    /// It reads as it was written, character by character.
    pub exact: bool,
}

/// Where the text of the event being read was written: from which byte of the text on, and the bytes
/// of the Markdown.
#[derive(Default)]
struct Written {
    parts: Vec<(usize, Range<usize>)>,
    len: usize,
}

impl Written {
    fn add(&mut self, len: usize, range: Range<usize>) {
        self.parts.push((self.len, range));
        self.len += len;
    }

    /// The sources of `text`, which is what is at `at` of the event's text and at `start` of the block's.
    fn sources(&self, at: usize, text: &str, start: u32) -> Vec<Source> {
        let mut sources = Vec::with_capacity(1);
        for (index, (first, range)) in self.parts.iter().enumerate() {
            let last = self.parts.get(index + 1).map_or(self.len, |(next, _)| *next);
            let (from, to) = (at.max(*first), (at + text.len()).min(last));
            if from >= to {
                continue;
            }
            let exact = last - first == range.len();
            let written = if exact { range.start + from - first..range.start + to - first } else { range.clone() };
            sources.push(Source {
                start: start + utf16_len(&text[..from - at]),
                len: utf16_len(&text[from - at..to - at]),
                from: written.start as u32,
                to: written.end as u32,
                exact,
            });
        }
        sources
    }
}

struct List {
    next_number: Option<u64>,
}

struct Table {
    index: u16,
    alignments: Vec<Alignment>,
    row: u16,
    column: u16,
    header: bool,
}

struct CodeBlock {
    language: String,
    code: String,
    sources: Vec<Source>,
    top_level: bool,
    closed: bool,
}

/// Where a link goes, which decides how it is drawn.
enum Target {
    Web,
    Thread,
    /// A message, or words of one.
    Quote,
    File(ChipFile),
    /// Nowhere a client can open: its text is drawn as text.
    Nowhere,
}

struct OpenLink {
    /// Where it starts, in UTF-16 units and in bytes.
    start: u32,
    from: usize,
    url: String,
    target: Target,
}

#[derive(Default)]
struct Builder<'a> {
    /// The images that become blocks, by where they point. Any other image is a link.
    shown: &'a [&'a str],
    /// The files the server found the text points at, which show as chips.
    files: &'a [PointedFile],
    /// What tells the files of the same name apart in their chips.
    parents: HashMap<String, String>,
    /// The shown image being read: where it points, and its description so far.
    image: Option<(String, String)>,
    /// Shown images waiting for the text around them to end.
    images: Vec<(String, String)>,
    blocks: Vec<Block>,
    /// Where the text of each block was written.
    block_sources: Vec<Vec<Source>>,
    prose: Prose,
    sources: Vec<Source>,
    written: Written,
    /// The length of `prose.text` in UTF-16 units.
    length: u32,
    open_para: Option<(u32, ParaKind)>,
    lists: Vec<List>,
    /// How many lists each open quote is in.
    quotes: Vec<u8>,
    table: Option<Table>,
    tables: u16,
    code: Option<CodeBlock>,
    /// The fence that starts next has its closing fence.
    fence_closed: bool,
    /// The marker waiting for the current list item's first paragraph.
    pending_marker: Option<String>,
    bold: u32,
    italic: u32,
    strike: u32,
    /// The links open around the text.
    links: Vec<OpenLink>,
    /// It is a bot's memory, whose links to its other files open them.
    memory: bool,
    /// It all goes in one box, so it is one prose block with its code inside.
    whole: bool,
}

pub(super) const OPTIONS: Options =
    Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS);

pub fn parse(markdown: &str) -> Vec<Block> {
    parse_in(markdown, &[], &[])
}

/// Like `parse`, for a bot's memory: the memory files it names are links that open them.
pub fn parse_memory(markdown: &str) -> Vec<Block> {
    let markdown = memory_links::linked(markdown);
    let mut builder = Builder { memory: true, ..Builder::default() };
    for (event, range) in TextMergeWithOffset::new(Parser::new_ext(&markdown, OPTIONS).into_offset_iter()) {
        if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) = &event {
            builder.fence_closed = has_closing_fence(&markdown[range]);
        }
        builder.event(event);
    }
    builder.finish().0
}

/// Like `parse`, for a thread's reply: the images that point at one of `shown` are blocks of their
/// own, and the links and code that point at one of the `files` the server found are chips.
pub fn parse_in(markdown: &str, shown: &[&str], files: &[PointedFile]) -> Vec<Block> {
    read(markdown, Builder { shown, files, ..Builder::default() }).0
}

/// Where the text of each block `parse_in` gives was written.
pub fn sources_in(markdown: &str, shown: &[&str], files: &[PointedFile]) -> Vec<Vec<Source>> {
    read(markdown, Builder { shown, files, ..Builder::default() }).1
}

/// Like `parse_in`, for a thought, which shows in one box: all of it is one prose, its code too.
pub fn parse_whole(markdown: &str, files: &[PointedFile]) -> Prose {
    match read(markdown, Builder { files, whole: true, ..Builder::default() }).0.pop() {
        Some(Block::Prose(prose)) => prose,
        _ => Prose::default(),
    }
}

fn read(markdown: &str, mut builder: Builder) -> (Vec<Block>, Vec<Vec<Source>>) {
    let paths: Vec<String> = builder.files.iter().map(|file| file.path.clone()).collect();
    builder.parents = file_links::parents(&paths);
    let bracketed = Bracketed::new(markdown);
    let markdown = bracketed.text.as_ref();
    let mut texts = Texts::default();
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        let written = bracketed.written(range.clone());
        let event = match event {
            Event::Text(text) => {
                builder.written.add(text.len(), written);
                texts.add(text);
                continue;
            }
            event => event,
        };
        if let Some(text) = texts.take() {
            builder.event(Event::Text(text));
        }
        builder.written = Written::default();
        let written = match &event {
            Event::Code(code) => motile_protocol::highlights::inside(code, &markdown[range.clone()], written),
            _ => written,
        };
        let len = match &event {
            Event::Code(text) | Event::InlineMath(text) | Event::DisplayMath(text) => text.len(),
            Event::InlineHtml(text) | Event::Html(text) => text.len(),
            _ => 0,
        };
        builder.written.add(len, written);
        if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) = &event {
            builder.fence_closed = has_closing_fence(&markdown[range.clone()]);
        }
        builder.event(motile_protocol::file_links::as_written(event, &markdown[range]));
        builder.written = Written::default();
    }
    if let Some(text) = texts.take() {
        builder.event(Event::Text(text));
    }
    builder.finish()
}

/// Text events that follow each other, as one.
#[derive(Default)]
struct Texts<'a> {
    only: Option<CowStr<'a>>,
    joined: String,
}

impl<'a> Texts<'a> {
    fn add(&mut self, text: CowStr<'a>) {
        if self.only.is_none() && self.joined.is_empty() {
            self.only = Some(text);
            return;
        }
        if let Some(first) = self.only.take() {
            self.joined.push_str(&first);
        }
        self.joined.push_str(&text);
    }

    fn take(&mut self) -> Option<CowStr<'a>> {
        let joined = || Some(CowStr::from(std::mem::take(&mut self.joined))).filter(|joined| !joined.is_empty());
        self.only.take().or_else(joined)
    }
}

/// Whether a fenced code block, as written, ends with the fence that closes it.
fn has_closing_fence(block: &str) -> bool {
    let mut lines = block.trim_end().lines();
    let Some(fence) = lines.next().and_then(|opener| opener.trim_start().chars().next()) else { return false };
    let Some(last) = lines.next_back().map(str::trim) else { return false };
    last.len() >= 3 && last.chars().all(|c| c == fence)
}

/// Where the web addresses written out in `text` are, in bytes.
pub(super) fn urls(text: &str) -> Vec<Range<usize>> {
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
        .links(text)
        .filter(|link| link.as_str().starts_with("https://") || link.as_str().starts_with("http://"))
        .map(|link| link.start()..link.end())
        .collect()
}

/// The web addresses written out in plain text, as links.
pub fn links_in(text: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let (mut seen, mut start) = (0, 0);
    for url in urls(text) {
        start += utf16_len(&text[seen..url.start]);
        let len = utf16_len(&text[url.clone()]);
        links.push(Link { start, len, url: text[url.clone()].to_string() });
        start += len;
        seen = url.end;
    }
    links
}

pub fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// Makes the @mentions of `members` in the prose chips, the `@` the room for the face, but those in
/// code, a link or another chip.
pub fn mark_mentions(prose: &mut Prose, members: &[MemberView]) {
    let within = |at: u32, start: u32, len: u32| (start..start + len).contains(&at);
    let taken = |at: u32| {
        prose.chips.iter().any(|chip| within(at, chip.start, chip.len))
            || prose.links.iter().any(|link| within(at, link.start, link.len))
            || prose.runs.iter().any(|&[start, len, style]| style & CODE != 0 && within(at, start, len))
    };
    let mentions: Vec<SkillChip> =
        mention_chips(&prose.text, members).into_iter().filter(|chip| !taken(chip.start)).collect();
    if mentions.is_empty() {
        return;
    }
    let mut at = 0;
    let mut text = String::with_capacity(prose.text.len() + mentions.len());
    for c in prose.text.chars() {
        let mentioned = c == '@' && mentions.iter().any(|chip| chip.start == at);
        text.push(if mentioned { CHIP_ROOM } else { c });
        at += c.len_utf16() as u32;
    }
    prose.text = text;
    prose.chips.extend(mentions);
    prose.chips.sort_by_key(|chip| chip.start);
}

impl Builder<'_> {
    fn top_level(&self) -> bool {
        !self.whole && self.lists.is_empty() && self.quotes.is_empty() && self.table.is_none()
    }

    fn push_text(&mut self, text: &str, extra_style: u32) {
        if text.is_empty() {
            return;
        }
        let start = self.length;
        let len = utf16_len(text);
        self.prose.text.push_str(text);
        self.length += len;

        let mut style = extra_style;
        if self.bold > 0 {
            style |= BOLD;
        }
        if self.italic > 0 {
            style |= ITALIC;
        }
        if self.strike > 0 {
            style |= STRIKE;
        }
        if self.links.last().is_some_and(|link| matches!(link.target, Target::Web | Target::Thread | Target::Quote)) {
            style |= LINK;
        }
        if style == 0 {
            return;
        }
        match self.prose.runs.last_mut() {
            Some(run) if run[0] + run[1] == start && run[2] == style => run[1] += len,
            _ => self.prose.runs.push([start, len, style]),
        }
    }

    /// Pushes the event's text.
    fn push_written(&mut self, text: &str, style: u32) {
        self.sources.extend(self.written.sources(0, text, self.length));
        self.push_text(text, style);
    }

    /// Pushes the event's text with the models it names, `model:<agent>/<model>`, as chips.
    fn push_naming_models(&mut self, text: &str) {
        if !self.links.is_empty() {
            return self.push_linked(text, 0);
        }
        let mut seen = 0;
        for mention in motile_protocol::model_mentions::mentions(text) {
            self.push_linked_at(seen, &text[seen..mention.range.start], 0);
            seen = mention.range.end;
            self.push_model(text, &mention);
        }
        self.push_linked_at(seen, &text[seen..], 0);
    }

    /// Pushes the event's text with the web addresses written out in it as links.
    fn push_linked(&mut self, text: &str, style: u32) {
        self.push_linked_at(0, text, style);
    }

    /// `push_linked` for the part of the event's text that starts `at` it.
    fn push_linked_at(&mut self, at: usize, text: &str, style: u32) {
        self.sources.extend(self.written.sources(at, text, self.length));
        if !self.links.is_empty() {
            self.push_text(text, style);
            return;
        }
        let mut seen = 0;
        for url in urls(text) {
            self.push_text(&text[seen..url.start], style);
            let start = self.length;
            self.push_text(&text[url.clone()], style | LINK);
            self.prose.links.push(Link { start, len: self.length - start, url: text[url.clone()].to_string() });
            seen = url.end;
        }
        self.push_text(&text[seen..], style);
    }

    /// What the event wrote shows as the text from `start` on, whatever it says.
    fn stands_for(&mut self, start: u32) {
        let (Some((_, first)), len) = (self.written.parts.first(), self.length - start) else { return };
        self.sources.push(Source { start, len, from: first.start as u32, to: first.end as u32, exact: false });
    }

    fn push_block(&mut self, block: Block, sources: Vec<Source>) {
        self.blocks.push(block);
        self.block_sources.push(sources);
    }

    /// Takes the styles and the sources off what is past the end of the text.
    fn trim_marks(&mut self) {
        let length = self.length;
        self.prose.runs.retain_mut(|run| {
            run[1] = run[1].min(length.saturating_sub(run[0]));
            run[1] > 0
        });
        self.sources.retain_mut(|source| {
            source.len = source.len.min(length.saturating_sub(source.start));
            source.len > 0
        });
    }

    fn para_kind(&mut self) -> ParaKind {
        if let Some(table) = &self.table {
            let align = match table.alignments.get(table.column as usize) {
                Some(Alignment::Center) => 1,
                Some(Alignment::Right) => 2,
                _ => 0,
            };
            return ParaKind::Cell {
                table: table.index,
                row: table.row,
                column: table.column,
                columns: table.alignments.len() as u16,
                header: table.header,
                align,
            };
        }
        if !self.lists.is_empty() {
            let depth = self.lists.len() as u8;
            return ParaKind::ListItem { depth, marker: self.pending_marker.is_some(), quotes: self.quotes.clone() };
        }
        if !self.quotes.is_empty() {
            return ParaKind::Quote { depth: self.quotes.len() as u8 };
        }
        ParaKind::Body
    }

    fn open(&mut self, kind: ParaKind) {
        self.close();
        self.open_para = Some((self.length, kind));
        if let Some(marker) = self.pending_marker.take() {
            self.push_plain(&format!("{marker}\t"));
        }
    }

    /// Puts a task's checkbox in the marker's place. In a list with blank lines between its items,
    /// and in a heading, the paragraph has opened with the item's own marker before it comes.
    fn mark_task(&mut self, checked: bool) {
        self.pending_marker = Some(if checked { "☑" } else { "☐" }.to_string());
        let Some((start, kind)) = self.open_para.take() else { return };
        self.prose.text.truncate(self.prose.text.rfind('\n').map_or(0, |at| at + 1));
        self.length = start;
        self.open(kind);
    }

    fn push_plain(&mut self, text: &str) {
        self.prose.text.push_str(text);
        self.length += utf16_len(text);
    }

    /// Opens a paragraph for inline content that arrived without one, as in a tight list.
    fn ensure_open(&mut self) {
        if self.open_para.is_some() {
            return;
        }
        let kind = self.para_kind();
        self.open(kind);
    }

    fn close(&mut self) {
        let Some((start, kind)) = self.open_para.take() else { return };
        if !self.images.is_empty() {
            self.trim_breaks(start);
        }
        // A paragraph that only held shown images leaves no empty line behind.
        let only_images = self.length == start && !self.images.is_empty() && self.table.is_none();
        if !only_images {
            self.push_plain("\n");
            self.prose.paras.push(Para { start, len: self.length - start, kind });
        }
        self.place_images();
    }

    /// Takes off the line breaks and spaces the paragraph ends with, which only stood between
    /// images that are taken out of it.
    fn trim_breaks(&mut self, start: u32) {
        while self.length > start {
            let Some(last) = self.prose.text.chars().next_back() else { return };
            if !matches!(last, ' ' | '\u{2028}') {
                return;
            }
            self.prose.text.pop();
            self.length -= last.len_utf16() as u32;
        }
        self.trim_marks();
    }

    /// Ends the prose here and puts the shown images after it. A table is finished first.
    fn place_images(&mut self) {
        if self.images.is_empty() || self.table.is_some() {
            return;
        }
        self.flush_prose();
        let images = std::mem::take(&mut self.images);
        images.into_iter().for_each(|(src, alt)| self.push_block(Block::Image { src, alt }, Vec::new()));
    }

    /// Ends the prose block here if it has grown long and nothing is open around it.
    fn maybe_split(&mut self) {
        if self.length >= SPLIT_AFTER && self.top_level() {
            self.flush_prose();
        }
    }

    fn flush_prose(&mut self) {
        self.close();
        if self.prose.text.is_empty() {
            return;
        }
        let (mut prose, sources) = (std::mem::take(&mut self.prose), std::mem::take(&mut self.sources));
        self.length = 0;
        // The last paragraph needs no line break after it.
        if prose.text.ends_with('\n') {
            prose.text.pop();
            if let Some(last) = prose.paras.last_mut() {
                last.len -= 1;
            }
        }
        self.push_block(Block::Prose(prose), sources);
    }

    fn event(&mut self, event: Event) {
        if let Some(code) = &mut self.code {
            match event {
                Event::Text(text) => {
                    code.sources.extend(self.written.sources(0, &text, utf16_len(&code.code)));
                    code.code.push_str(&text);
                }
                Event::End(TagEnd::CodeBlock) => self.end_code_block(),
                _ => {}
            }
            return;
        }
        if let Some((_, alt)) = &mut self.image {
            match event {
                Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                Event::End(TagEnd::Image) => self.images.extend(self.image.take()),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                self.ensure_open();
                self.push_naming_models(&text);
            }
            Event::Code(text) => {
                self.ensure_open();
                let file = if self.links.is_empty() { file_links::from_code(&text, self.files) } else { None };
                if let Some(file) = file {
                    self.push_file(file);
                } else if urls(&text).first().is_some_and(|url| url.len() == text.len()) {
                    self.push_linked(&text, CODE);
                } else {
                    self.push_written(&text, CODE);
                }
            }
            Event::InlineMath(text) | Event::DisplayMath(text) | Event::InlineHtml(text) | Event::Html(text) => {
                self.ensure_open();
                self.push_written(&text, 0);
            }
            // A single line break in a chat message is meant as one.
            Event::SoftBreak | Event::HardBreak => {
                self.ensure_open();
                // A line that only held a shown image doesn't stay behind empty.
                let at_line_start = self.open_para.as_ref().is_some_and(|(start, _)| *start == self.length)
                    || self.prose.text.ends_with('\u{2028}');
                if at_line_start && !self.images.is_empty() {
                    return;
                }
                self.push_plain("\u{2028}");
            }
            Event::Rule => {
                self.open(ParaKind::Rule);
                self.push_plain("\u{a0}");
                self.close();
            }
            Event::TaskListMarker(checked) => self.mark_task(checked),
            Event::FootnoteReference(_) => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {
                let kind = self.para_kind();
                self.open(kind);
            }
            Tag::Heading { level, .. } => {
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                self.open(ParaKind::Heading { level });
            }
            Tag::BlockQuote(_) => {
                self.close();
                self.quotes.push(self.lists.len() as u8);
            }
            Tag::CodeBlock(kind) => {
                self.close();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or_default().to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                let top_level = self.top_level();
                if top_level {
                    self.flush_prose();
                }
                let closed = std::mem::take(&mut self.fence_closed);
                self.code = Some(CodeBlock { language, code: String::new(), sources: Vec::new(), top_level, closed });
            }
            Tag::List(first) => {
                self.close();
                self.lists.push(List { next_number: first });
            }
            Tag::Item => {
                self.close();
                let Some(list) = self.lists.last_mut() else { return };
                let marker = match &mut list.next_number {
                    Some(number) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    None => "•".to_string(),
                };
                self.pending_marker = Some(marker);
            }
            Tag::Table(alignments) => {
                self.close();
                self.table = Some(Table { index: self.tables, alignments, row: 0, column: 0, header: false });
                self.tables += 1;
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.header = true;
                }
            }
            Tag::TableRow => {}
            Tag::TableCell => {
                let kind = self.para_kind();
                self.open(kind);
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Image { dest_url, .. } if self.shown.contains(&&*dest_url) => {
                self.image = Some((dest_url.to_string(), String::new()));
            }
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.ensure_open();
                let start = self.length;
                let dest_url = match self.memory {
                    true => memory_links::destination(&dest_url).map_or(dest_url, Into::into),
                    false => dest_url,
                };
                let target = self.target(&dest_url);
                if matches!(target, Target::Thread | Target::Quote) {
                    self.prose.text.push(CHIP_ROOM);
                    self.length += 1;
                }
                self.links.push(OpenLink { start, from: self.prose.text.len(), url: dest_url.to_string(), target });
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.close();
                self.maybe_split();
            }
            // A heading stays in the block of what it heads.
            TagEnd::Heading(_) => self.close(),
            TagEnd::BlockQuote(_) => {
                self.close();
                self.quotes.pop();
                self.maybe_split();
            }
            TagEnd::List(_) => {
                self.close();
                self.lists.pop();
                self.maybe_split();
            }
            TagEnd::Item => {
                // An item with nothing in it still shows its marker.
                if self.pending_marker.is_some() {
                    self.ensure_open();
                }
                self.close();
            }
            TagEnd::TableCell => {
                self.ensure_open();
                self.close();
                if let Some(table) = &mut self.table {
                    table.column += 1;
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    table.row += 1;
                    table.column = 0;
                    table.header = false;
                }
            }
            TagEnd::Table => {
                self.table = None;
                self.place_images();
                self.maybe_split();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                let Some(OpenLink { start, from, url, target }) = self.links.pop() else { return };
                let len = self.length - start;
                match target {
                    Target::Thread | Target::Quote if from == self.prose.text.len() => {
                        self.prose.text.pop();
                        self.length -= 1;
                    }
                    Target::Thread => {
                        let Some((server, thread_id)) = thread_links::parse(&url) else { return };
                        let title = thread_links::label(&self.prose.text[from..]);
                        let label = quotes::chip_label(&title);
                        if label != self.prose.text[from..] {
                            self.cut(start + 1, from);
                            self.push_plain(&label);
                            self.stands_for(start);
                        }
                        let len = self.length - start;
                        let written = thread_links::link(server, thread_id, &title);
                        let thread = Some(ChipThread { url: url.clone(), written });
                        let name = thread_id.to_string();
                        self.prose.chips.push(SkillChip {
                            start,
                            len,
                            name,
                            label,
                            command: false,
                            thread,
                            file: None,
                            quote: None,
                            member: None,
                            model: None,
                            server: None,
                            attachment: None,
                        });
                    }
                    Target::Quote => self.end_quote(start, from, &url),
                    Target::File(file) => {
                        if file_links::names(&self.prose.text[from..], &file) {
                            self.cut(start, from);
                        } else {
                            self.push_text(" ", 0);
                        }
                        self.push_file(file);
                    }
                    Target::Web if len > 0 => self.prose.links.push(Link { start, len, url }),
                    Target::Web | Target::Nowhere => {}
                }
            }
            _ => {}
        }
    }

    fn target(&self, url: &str) -> Target {
        if thread_links::parse(url).is_some() {
            return Target::Thread;
        }
        if quotes::parse(url).is_some() {
            return Target::Quote;
        }
        if let Some(file) = file_links::from_link(url, self.files) {
            return Target::File(file);
        }
        let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
        let opens = scheme.is_some_and(|scheme| {
            scheme != "file"
                && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        });
        if opens { Target::Web } else { Target::Nowhere }
    }

    /// Makes the link that ends, whose text starts at `from`, the chip of the message it points at.
    fn end_quote(&mut self, start: u32, from: usize, url: &str) {
        let Some((kind, server_id, thread_id, item_id)) = quotes::parse(url) else { return };
        let text = self.prose.text[from..].to_string();
        let Some(written) = quotes::link(kind, &server_id, &thread_id, &item_id, &text) else { return };
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let label = quotes::chip_label(&words);
        self.cut(start + 1, from);
        self.push_plain(&label);
        self.stands_for(start);
        self.prose.chips.push(SkillChip {
            start,
            len: self.length - start,
            name: item_id.clone(),
            label,
            command: false,
            thread: None,
            file: None,
            quote: Some(ChipQuote { kind, server_id, thread_id, item_id, written }),
            member: None,
            model: None,
            server: None,
            attachment: None,
        });
    }

    /// A chip for a model: its symbol's room, then its name as its id says it.
    fn push_model(&mut self, text: &str, mention: &Mention<'_>) {
        let (start, label) = (self.length, motile_protocol::models::name(mention.model));
        self.push_plain(&CHIP_ROOM.to_string());
        self.push_text(&label, 0);
        let len = self.length - start;
        let written = self.written.sources(mention.range.start, &text[mention.range.clone()], start);
        if let (Some(first), Some(last)) = (written.first(), written.last()) {
            self.sources.push(Source { start, len, from: first.from, to: last.to, exact: false });
        }
        self.prose.chips.push(SkillChip { start, len, label, ..crate::model_mentions::chip(text, mention) });
    }

    /// A chip for a file: its symbol's room, then its label.
    fn push_file(&mut self, file: ChipFile) {
        let start = self.length;
        let label = file_links::label(&file, &self.parents);
        self.push_plain(&CHIP_ROOM.to_string());
        self.push_text(&label, 0);
        self.stands_for(start);
        let len = self.length - start;
        let name = file.path.clone();
        self.prose.chips.push(SkillChip {
            start,
            len,
            name,
            label,
            command: false,
            thread: None,
            file: Some(file),
            quote: None,
            member: None,
            model: None,
            server: None,
            attachment: None,
        });
    }

    /// Takes the text back to where it was at `start`, `from` bytes long.
    fn cut(&mut self, start: u32, from: usize) {
        self.prose.text.truncate(from);
        self.length = start;
        self.trim_marks();
    }

    fn end_code_block(&mut self) {
        let Some(mut block) = self.code.take() else { return };
        if block.code.ends_with('\n') {
            block.code.pop();
        }
        if block.top_level && motile_openui::fences::holds_program(&block.language) {
            self.push_block(Block::Ui { code: block.code, closed: block.closed }, Vec::new());
            return;
        }
        if block.top_level {
            self.push_block(Block::Code { language: block.language, code: block.code }, block.sources);
            return;
        }
        // An item that starts with code still shows its marker, on a line of its own.
        if self.pending_marker.is_some() {
            self.ensure_open();
            self.close();
        }
        let depth = (self.lists.len() + self.quotes.len()) as u8;
        let code = block.code.clone();
        self.open(ParaKind::Pre { depth, language: block.language, code, spans: None });
        let start = self.length;
        self.push_plain(&block.code.replace('\n', "\u{2028}"));
        self.sources.extend(block.sources.into_iter().map(|source| Source { start: start + source.start, ..source }));
        self.trim_marks();
        self.close();
    }

    fn finish(mut self) -> (Vec<Block>, Vec<Vec<Source>>) {
        // A code block still being streamed has no closing fence yet.
        self.end_code_block();
        self.flush_prose();
        self.place_images();
        (self.blocks, self.block_sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(blocks: &[Block], index: usize) -> &Prose {
        match &blocks[index] {
            Block::Prose(prose) => prose,
            other => panic!("expected prose, got {other:?}"),
        }
    }

    fn utf16_slice(text: &str, start: u32, len: u32) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[start as usize..(start + len) as usize]).unwrap()
    }

    #[test]
    fn inline_styles_become_runs_over_plain_text() {
        let blocks = parse("Plain **bold** and *it* `code` ~~gone~~ [site](https://motile.app).");
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "Plain bold and it code gone site.");
        let styled: Vec<(String, u32)> =
            prose.runs.iter().map(|run| (utf16_slice(&prose.text, run[0], run[1]), run[2])).collect();
        assert_eq!(
            styled,
            vec![
                ("bold".into(), BOLD),
                ("it".into(), ITALIC),
                ("code".into(), CODE),
                ("gone".into(), STRIKE),
                ("site".into(), LINK)
            ]
        );
        assert_eq!(prose.links, vec![Link { start: 28, len: 4, url: "https://motile.app".into() }]);
        assert_eq!(prose.paras, vec![Para { start: 0, len: 33, kind: ParaKind::Body }]);
    }

    #[test]
    fn a_thread_chip_shows_the_start_of_a_long_title_on_one_line() {
        let title = "Rate limit the public API and every one of its routes";
        let blocks = parse(&format!("See [{title}](motile://thread/s1/t1) now."));
        let prose = prose(&blocks, 0);
        let chip = &prose.chips[0];
        assert_eq!(chip.label, "Rate limit the public…");
        assert_eq!(utf16_slice(&prose.text, chip.start, chip.len), "\u{a0}Rate limit the public…");
        assert_eq!(prose.text, "See \u{a0}Rate limit the public… now.");
        assert_eq!(chip.thread.as_ref().unwrap().written, format!("[{title}](motile://thread/s1/t1)"));
    }

    #[test]
    fn a_link_to_a_thread_is_a_chip_not_a_link() {
        let blocks = parse("Started **[Fix the clamp](motile://thread/s1/t1)** and [site](https://motile.app).");
        let prose = prose(&blocks, 0);
        assert_eq!(prose.links.len(), 1);
        let chip = &prose.chips[0];
        assert_eq!(utf16_slice(&prose.text, chip.start, chip.len), "\u{a0}Fix the clamp");
        assert_eq!((chip.name.as_str(), chip.label.as_str()), ("t1", "Fix the clamp"));
        let thread = chip.thread.as_ref().unwrap();
        assert_eq!(thread.url, "motile://thread/s1/t1");
        assert_eq!(thread.written, "[Fix the clamp](motile://thread/s1/t1)");
    }

    /// Each chip's text, and the reply it points at as `reveal_quote` takes it.
    fn quoted(markdown: &str) -> (String, Vec<(String, String)>) {
        let blocks = parse(markdown);
        let prose = prose(&blocks, 0);
        assert!(prose.links.is_empty());
        let chips = prose
            .chips
            .iter()
            .map(|chip| {
                assert_eq!(utf16_slice(&prose.text, chip.start, chip.len), format!("{CHIP_ROOM}{}", chip.label));
                (chip.label.clone(), chip.quote.as_ref().expect("a quote's chip").written.clone())
            })
            .collect();
        (prose.text.clone(), chips)
    }

    #[test]
    fn links_to_messages_and_their_words_are_chips_wherever_they_are() {
        let (text, chips) = quoted("You asked [create a scene](motile://reply/s1/t1/msg_01#1), then more.");
        assert_eq!(text, "You asked \u{a0}create a scene, then more.");
        assert_eq!(chips, [("create a scene".into(), "[create a scene](motile://reply/s1/t1/msg_01%231)".into())]);

        let link = |words: &str| format!("[{words}](motile://quote/s1/t1/i1)");
        for around in ["**{}**", "- one\n- {}", "> {}", "| a | b |\n|---|---|\n| {} | c |"] {
            let (_, chips) = quoted(&around.replace("{}", &link("keep it")));
            assert_eq!(chips, [("keep it".into(), link("keep it"))], "{around}");
        }
        let (_, two) = quoted(&format!("{} and {}", link("keep it"), link("drop it")));
        assert_eq!(two, [("keep it".into(), link("keep it")), ("drop it".into(), link("drop it"))]);
    }

    #[test]
    fn a_quote_s_chip_keeps_all_its_words_behind_a_short_label() {
        let words = "Drag to rotate, pinch or scroll to zoom, and tap a Superbox to unplug it";
        let (text, chips) = quoted(&format!("See [{words}](motile://quote/s1/t1/i1)."));
        assert_eq!(text, "See \u{a0}Drag to rotate, pinch….");
        assert_eq!(chips[0].1, format!("[{words}](motile://quote/s1/t1/i1)"));

        let (_, styled) = quoted(r"[**call** items\[0\] first](motile://quote/s1/t1/i1)");
        assert_eq!(
            styled,
            [("call items[0] first".into(), r"[call items\[0\] first](motile://quote/s1/t1/i1)".into())]
        );
    }

    #[test]
    fn a_link_to_a_message_that_is_not_whole_yet_or_has_no_words_is_no_chip() {
        for markdown in
            ["See [it](motile://reply/s1/t1/i", "See [it](motile://reply/s1/t1)", "See [](motile://quote/s1/t1/i1)."]
        {
            assert!(prose(&parse(markdown), 0).chips.is_empty(), "{markdown}");
        }
    }

    /// The files the server found, in its thread's folder `/srv/api` and in a clone the agent worked in.
    fn found() -> Vec<PointedFile> {
        [
            ("src/hub.rs", "src/hub.rs"),
            ("/srv/api/src/serve.rs", "src/serve.rs"),
            ("src/a/mod.rs", "src/a/mod.rs"),
            ("src/b/mod.rs", "src/b/mod.rs"),
            ("src/a.rs", "src/a.rs"),
            ("packages/keys.ts", "/tmp/t3code/packages/keys.ts"),
        ]
        .map(|(named, path)| PointedFile { named: named.into(), path: path.into() })
        .into()
    }

    /// Each chip's text and the file it opens.
    fn files(markdown: &str) -> (String, Vec<(String, String)>) {
        let blocks = parse_in(markdown, &[], &found());
        let prose = prose(&blocks, 0);
        let chips = prose
            .chips
            .iter()
            .map(|chip| {
                let file = chip.file.as_ref().expect("a file's chip");
                assert_eq!(utf16_slice(&prose.text, chip.start, chip.len), format!("{CHIP_ROOM}{}", chip.label));
                (chip.label.clone(), file.path.clone())
            })
            .collect();
        (prose.text.clone(), chips)
    }

    #[test]
    fn a_model_a_reply_names_is_a_chip_with_its_name_and_in_code_or_a_link_it_is_text() {
        let markdown = "Ask **model:codex/gpt-6.3-astra**, or see https://a.co. `model:codex/gpt-6` and \
                        [model:codex/gpt-6](https://b.co) stay.";
        let blocks = parse(markdown);
        let prose = prose(&blocks, 0);
        assert_eq!(
            prose.text.trim_end(),
            "Ask \u{a0}GPT-6.3-Astra, or see https://a.co. model:codex/gpt-6 and model:codex/gpt-6 stay."
        );
        let [chip] = &prose.chips[..] else { panic!("one chip") };
        assert_eq!(utf16_slice(&prose.text, chip.start, chip.len), format!("{CHIP_ROOM}{}", chip.label));
        assert_eq!(chip.model.as_ref().unwrap().written, "model:codex/gpt-6.3-astra");
        let link = &prose.links[0];
        assert_eq!(
            utf16_slice(&prose.text, link.start, link.len),
            "https://a.co",
            "what follows a chip stays in place"
        );

        let sources = sources_in(markdown, &[], &[]);
        let source = sources[0].iter().find(|source| source.start == chip.start && source.len == chip.len).unwrap();
        assert_eq!(&markdown[source.from as usize..source.to as usize], "model:codex/gpt-6.3-astra");
    }

    #[test]
    fn links_and_paths_in_code_to_files_the_server_found_are_file_chips() {
        let (text, chips) = files(
            "In [`src/hub.rs`](src/hub.rs), [restart_when_idle](/srv/api/src/serve.rs#L88) and `src/a/mod.rs:3`, \
             with `src/b/mod.rs`, `cargo test`, `packages/keys.ts:99-100` and `src/c/mod.rs`.",
        );
        assert_eq!(
            text,
            "In \u{a0}hub.rs, restart_when_idle \u{a0}serve.rs · L88 and \u{a0}mod.rs · a · L3, with \u{a0}mod.rs · b, \
             cargo test, \u{a0}keys.ts · L99–100 and src/c/mod.rs."
        );
        assert_eq!(
            chips,
            [
                ("hub.rs".into(), "src/hub.rs".into()),
                ("serve.rs · L88".into(), "src/serve.rs".into()),
                ("mod.rs · a · L3".into(), "src/a/mod.rs".into()),
                ("mod.rs · b".into(), "src/b/mod.rs".into()),
                ("keys.ts · L99–100".into(), "/tmp/t3code/packages/keys.ts".into()),
            ]
        );
        let blocks = parse_in("[`src/hub.rs`](src/hub.rs)", &[], &found());
        assert_eq!(prose(&blocks, 0).runs, Vec::<[u32; 3]>::new());
    }

    #[test]
    fn links_that_open_nothing_are_their_text() {
        let markdown =
            "[a](/etc/hosts), [b](#usage), [c](../x.rs), [d](src/a.rs), [f](src/gone.rs) and [e](vscode://x)";
        let blocks = parse_in(markdown, &[], &found());
        let linked = prose(&blocks, 0);
        assert_eq!(linked.text, "a, b, c, d \u{a0}a.rs, f and e");
        let urls: Vec<&str> = linked.links.iter().map(|link| link.url.as_str()).collect();
        assert_eq!(urls, ["vscode://x"]);
        assert_eq!(linked.runs, vec![[24, 1, LINK]]);

        let blocks = parse("[d](src/a.rs) and `src/a.rs`");
        assert_eq!(prose(&blocks, 0).text, "d and src/a.rs");
        assert!(prose(&blocks, 0).chips.is_empty());
    }

    fn linked(markdown: &str) -> Vec<String> {
        let blocks = parse(markdown);
        let prose = prose(&blocks, 0);
        for link in &prose.links {
            assert_eq!(utf16_slice(&prose.text, link.start, link.len), link.url);
        }
        prose.links.iter().map(|link| link.url.clone()).collect()
    }

    #[test]
    fn web_addresses_written_out_become_links() {
        assert_eq!(linked("See https://google.com."), ["https://google.com"]);
        assert_eq!(linked("😀 (http://localhost:3000/a) ok"), ["http://localhost:3000/a"]);
        assert_eq!(
            linked("At https://x.com/a_b_c?d=1&e=2 and **https://motile.app**"),
            ["https://x.com/a_b_c?d=1&e=2", "https://motile.app"]
        );
        assert_eq!(linked("Run `https://motile.app/install.sh`"), ["https://motile.app/install.sh"]);

        let blocks = parse("See https://google.com.");
        assert_eq!(prose(&blocks, 0).runs, vec![[4, 18, LINK]]);
    }

    #[test]
    fn only_whole_web_addresses_outside_links_and_code_become_links() {
        assert_eq!(linked("google.com, www.google.com, main.rs:12, localhost:3000 and ssh://host"), [""; 0]);
        assert_eq!(linked("Run `curl https://motile.app/install.sh`"), [""; 0]);
        assert_eq!(linked("Intro\n\n    https://google.com"), [""; 0]);

        let blocks = parse("[https://google.com](https://motile.app) <https://google.com>");
        let urls: Vec<&str> = prose(&blocks, 0).links.iter().map(|link| link.url.as_str()).collect();
        assert_eq!(urls, ["https://motile.app", "https://google.com"]);
    }

    #[test]
    fn links_in_plain_text_count_utf16_units() {
        assert_eq!(
            links_in("😀 https://google.com, then\nhttp://localhost:3000/c"),
            vec![
                Link { start: 3, len: 18, url: "https://google.com".into() },
                Link { start: 28, len: 23, url: "http://localhost:3000/c".into() },
            ]
        );
    }

    #[test]
    fn offsets_count_utf16_units() {
        let blocks = parse("😀 **b**");
        let prose = prose(&blocks, 0);
        assert_eq!(prose.runs, vec![[3, 1, BOLD]]);
    }

    #[test]
    fn code_blocks_split_the_prose_around_them() {
        let blocks = parse("Before\n\n```rust\nfn main() {}\n```\n\nAfter");

        assert_eq!(blocks.len(), 3);
        assert_eq!(prose(&blocks, 0).text, "Before");
        assert_eq!(blocks[1], Block::Code { language: "rust".into(), code: "fn main() {}".into() });
        assert_eq!(prose(&blocks, 2).text, "After");
    }

    #[test]
    fn a_code_block_still_streaming_is_shown_as_far_as_it_got() {
        let blocks = parse("Here:\n\n```python\ndef greet(name):\n    print(na");
        assert_eq!(blocks[1], Block::Code { language: "python".into(), code: "def greet(name):\n    print(na".into() });
    }

    #[test]
    fn lists_carry_their_markers_and_depth() {
        let blocks = parse("1. one\n2. two\n   - nested\n   - [x] done\n\ntail");
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "1.\tone\n2.\ttwo\n•\tnested\n☑\tdone\ntail");
        let kinds: Vec<&ParaKind> = prose.paras.iter().map(|para| &para.kind).collect();
        assert_eq!(
            kinds,
            vec![
                &ParaKind::ListItem { depth: 1, marker: true, quotes: vec![] },
                &ParaKind::ListItem { depth: 1, marker: true, quotes: vec![] },
                &ParaKind::ListItem { depth: 2, marker: true, quotes: vec![] },
                &ParaKind::ListItem { depth: 2, marker: true, quotes: vec![] },
                &ParaKind::Body,
            ]
        );
    }

    #[test]
    fn tasks_with_blank_lines_between_them_show_as_without_while_they_stream_in() {
        let loose = "- [ ] one **bold** 😀\n\n- [x] `two`\n\n- [ ] שלום";
        for (end, _) in loose.char_indices().chain([(loose.len(), ' ')]) {
            let tight = loose[..end].replace("\n\n", "\n");
            assert_eq!(parse(&loose[..end]), parse(&tight), "{tight:?}");
            assert_eq!(parse_whole(&loose[..end], &[]), parse_whole(&tight, &[]), "{tight:?}");
        }
        assert_eq!(prose(&parse(loose), 0).text, "☐\tone bold 😀\n☑\ttwo\n☐\tשלום");
        assert_eq!(prose(&parse("> 1. [ ] one\n>\n>    - [x] nested"), 0).text, "☐\tone\n☑\tnested");
        assert_eq!(prose(&parse("- [x] a heading\n  ---"), 0).text, "☑\ta heading");
    }

    #[test]
    fn a_task_of_several_paragraphs_has_its_checkbox_before_the_first() {
        let blocks = parse("- [ ] one\n\n  more\n\n  ```sh\n  ls\n  ```\n\n- plain\n\n- [x] ![shown](a.png)");
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "☐\tone\nmore\nls\n•\tplain\n☑\tshown");
        let markers: Vec<bool> =
            prose.paras.iter().map(|para| matches!(para.kind, ParaKind::ListItem { marker: true, .. })).collect();
        assert_eq!(markers, [true, false, false, true, true]);
    }

    #[test]
    fn headings_quotes_rules_and_nested_code_are_paragraph_kinds() {
        let blocks = parse("## Title\n\n> quoted\n\n---\n\n- item\n\n  ```sh\n  ls -la\n  ```\n");
        let prose = prose(&blocks, 0);

        let kinds: Vec<&ParaKind> = prose.paras.iter().map(|para| &para.kind).collect();
        assert_eq!(
            kinds,
            vec![
                &ParaKind::Heading { level: 2 },
                &ParaKind::Quote { depth: 1 },
                &ParaKind::Rule,
                &ParaKind::ListItem { depth: 1, marker: true, quotes: vec![] },
                &ParaKind::Pre { depth: 1, language: "sh".into(), code: "ls -la".into(), spans: None },
            ]
        );
        assert!(prose.text.ends_with("ls -la"));
        assert_eq!(blocks.len(), 1, "code inside a list stays in the prose");
    }

    #[test]
    fn a_quote_says_how_many_lists_it_is_in() {
        let kinds = |text: &str| -> Vec<ParaKind> {
            prose(&parse(text), 0).paras.iter().map(|para| para.kind.clone()).collect()
        };
        let item = |depth, marker, quotes: &[u8]| ParaKind::ListItem { depth, marker, quotes: quotes.to_vec() };

        assert_eq!(
            kinds("1. one\n\n   > quoted\n\n2. two"),
            [item(1, true, &[]), item(1, false, &[1]), item(1, true, &[])]
        );
        assert_eq!(kinds("> 1. one\n>\n>    more"), [item(1, true, &[0]), item(1, false, &[0])]);
        assert_eq!(kinds("- > quoted\n  > - nested"), [item(1, true, &[1]), item(2, true, &[1])]);
        assert_eq!(kinds("> - one\n>\n>   > inner"), [item(1, true, &[0]), item(1, false, &[0, 1])]);
    }

    #[test]
    fn a_thought_is_one_prose_without_the_blank_lines_it_ends_in() {
        let thought = parse_whole("Read `greet.py` first.\nThen the tests.\n\n", &[]);
        assert_eq!(thought.text, "Read greet.py first.\u{2028}Then the tests.");
        assert_eq!(thought.runs, vec![[5, 8, CODE]]);

        let long = "A long paragraph. ".repeat(400);
        let thought = parse_whole(&format!("{long}\n\n```sh\nls\npwd\n```\n\n- One\n"), &[]);
        let kinds: Vec<&ParaKind> = thought.paras.iter().map(|para| &para.kind).collect();
        assert!(matches!(
            kinds[..],
            [ParaKind::Body, ParaKind::Pre { depth: 0, language, .. }, ParaKind::ListItem { .. }] if language == "sh"
        ));
        assert!(thought.text.ends_with("ls\u{2028}pwd\n•\tOne"));

        assert_eq!(parse_whole("\n\n", &[]), Prose::default());
    }

    #[test]
    fn code_inside_a_list_keeps_its_lines_and_the_numbering_goes_on() {
        let blocks = parse(
            "1. Delete it:

   ```sh
   sudo rm a
   rm -rf b
   ```

   Then check.
2. Done",
        );
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "1.\tDelete it:\nsudo rm a\u{2028}rm -rf b\nThen check.\n2.\tDone");
        let code = &prose.paras[1];
        assert_eq!(utf16_slice(&prose.text, code.start, code.len), "sudo rm a\u{2028}rm -rf b\n");
        assert!(matches!(&code.kind, ParaKind::Pre { code, .. } if code == "sudo rm a\nrm -rf b"));
        assert_eq!(prose.paras[2].kind, ParaKind::ListItem { depth: 1, marker: false, quotes: vec![] });
    }

    #[test]
    fn an_item_that_starts_with_code_keeps_its_marker_outside_the_code() {
        let blocks = parse(
            "1. ```sh
   ls
   ```
2. next",
        );
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "1.\t\nls\n2.\tnext");
        assert_eq!(prose.paras[0].kind, ParaKind::ListItem { depth: 1, marker: true, quotes: vec![] });
        assert!(matches!(&prose.paras[1].kind, ParaKind::Pre { language, .. } if language == "sh"));
    }

    #[test]
    fn tables_are_cells_with_their_place_in_the_grid() {
        let blocks = parse("| A | B |\n|---|--:|\n| 1 | `2` |\n");
        let prose = prose(&blocks, 0);

        assert_eq!(prose.text, "A\nB\n1\n2");
        let cells: Vec<(u16, u16, bool, u8)> = prose
            .paras
            .iter()
            .map(|para| match para.kind {
                ParaKind::Cell { row, column, header, align, columns: 2, table: 0 } => (row, column, header, align),
                ref other => panic!("expected a cell, got {other:?}"),
            })
            .collect();
        assert_eq!(cells, vec![(0, 0, true, 0), (0, 1, true, 2), (1, 0, false, 0), (1, 1, false, 2)]);
    }

    #[test]
    fn long_prose_is_split_between_paragraphs() {
        let paragraph = "word ".repeat(300);
        let markdown = [paragraph.as_str(); 8].join("\n\n");
        let blocks = parse(&markdown);

        assert!(blocks.len() > 1);
        for block in &blocks {
            let Block::Prose(prose) = block else { panic!("only prose") };
            assert!(utf16_len(&prose.text) < 2 * SPLIT_AFTER);
            assert_eq!(prose.paras.last().map(|para| para.start + para.len), Some(utf16_len(&prose.text)));
        }
    }

    #[test]
    fn shown_images_stand_on_their_own_after_the_text_they_were_in() {
        let image = |src: &str, alt: &str| Block::Image { src: src.into(), alt: alt.into() };
        let markdown = "Here it is:\n\n![The page](/tmp/a.png)\n\nSee ![inline](b.png) and ![a link](c.png).\n\n\
                        - ![in a list](/tmp/a.png)\n- next\n\n| A |\n|---|\n| ![cell](b.png) |\n\nEnd";
        let blocks = parse_in(markdown, &["/tmp/a.png", "b.png"], &[]);

        assert_eq!(prose(&blocks, 0).text, "Here it is:");
        assert_eq!(blocks[1], image("/tmp/a.png", "The page"));
        assert_eq!(prose(&blocks, 2).text, "See  and a link.");
        assert_eq!(prose(&blocks, 2).links, []);
        assert_eq!(blocks[3], image("b.png", "inline"));
        assert_eq!(prose(&blocks, 4).text, "•\t");
        assert_eq!(blocks[5], image("/tmp/a.png", "in a list"));
        assert_eq!(prose(&blocks, 6).text, "•\tnext\nA\n");
        assert_eq!(blocks[7], image("b.png", "cell"));
        assert_eq!(prose(&blocks, 8).text, "End");
        assert_eq!(blocks.len(), 9);
    }

    #[test]
    fn images_on_lines_of_their_own_leave_no_empty_lines() {
        let image = |src: &str| Block::Image { src: src.into(), alt: String::new() };
        let markdown = "Here they are:\n\n![](a.svg)\n![](b.svg) ![](c.svg)\n\nLook:\n![](a.svg)\nDone";
        let blocks = parse_in(markdown, &["a.svg", "b.svg", "c.svg"], &[]);

        assert_eq!(prose(&blocks, 0).text, "Here they are:");
        assert_eq!(blocks[1..4], [image("a.svg"), image("b.svg"), image("c.svg")]);
        assert_eq!(prose(&blocks, 4).text, "Look:\u{2028}Done");
        assert_eq!(blocks[5], image("a.svg"));
        assert_eq!(blocks.len(), 6);
    }

    #[test]
    fn an_image_path_with_spaces_is_shown() {
        let blocks = parse_in("Here:\n\n![Book](/out/A b (Dort).epub)", &["/out/A b (Dort).epub"], &[]);

        assert_eq!(prose(&blocks, 0).text, "Here:");
        assert_eq!(blocks[1], Block::Image { src: "/out/A b (Dort).epub".into(), alt: "Book".into() });
    }

    #[test]
    fn single_line_breaks_are_kept() {
        let blocks = parse("first line\nsecond line");
        assert_eq!(prose(&blocks, 0).text, "first line\u{2028}second line");
    }

    #[test]
    fn finds_the_programs_the_server_finds() {
        let text = "```openui\na = 1\n```\n\n- ```openui-lang\n  b = 2\n  ```\n\n> ```openui\n> q = 1\n> ```\n\n| a |\n| - |\n| x |\n\n```rust\nc\n```\n\nText\n\n```openui-lang extra\nd = 3\n```\n\n```openui-lang\ne = 4";
        let found: Vec<(String, bool)> = parse(text)
            .into_iter()
            .filter_map(|block| match block {
                Block::Ui { code, closed } => Some((code, closed)),
                _ => None,
            })
            .collect();
        let server: Vec<String> =
            motile_openui::fences::fences(text).iter().map(|fence| fence.trim_end().to_string()).collect();
        assert_eq!(found.iter().map(|(code, _)| code.clone()).collect::<Vec<_>>(), server);
        assert_eq!(found.iter().map(|(_, closed)| *closed).collect::<Vec<_>>(), [true, true, false]);
    }
}
