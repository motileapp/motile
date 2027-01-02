//! How each kind of row is drawn, as the Mac's `RowViews.swift` draws them. A row is as wide as
//! the transcript's column.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::goals::GoalView;
use motile_core::render::agents::AgentState;
use motile_core::render::rows::{
    AgentRow, Bubble, CardPlace, ChangeEntry, HandoffLabel, Live, MessageAvatar, MessageSender, Moved, NoteTone, Row,
    RowKind, StateCount, Tool,
};
use motile_protocol::wire::{Ask, GoalState, ToolStatus};

use super::columns::{self, CellText};
use super::find::{self, Marks};
use super::kit::{GrowthFade, RowButton, Shimmer, Sideways, TailLine, dashed_divider, dashed_outline};
use super::model::{AboveGoal, RowModel};
use super::prose::{self, CodeBox, ParaStyle, ProseBlock, TableCell, TextPara};
use super::sender::{BotAvatar, SenderAvatar, agent_of};
use super::tool_parts::{PartContext, tool_part};
use super::view::{LitMedia, TranscriptView, bubble_outline};
use crate::models::{AttachedFile, ShownIn, duration, elapsed};
use crate::panel::state::PanelTab;
use crate::store::highlights::HighlightChange;
use crate::store::{ComposerScope, Store};
use crate::theme::{self, Colors, ControlSize, IconSize, Opacity, Radius, Surface, TextSize, colors};
use crate::ui::rich_text::{Highlighted, OnHighlight, OnQuote, Quoting, Sent};
use crate::ui::skill_chip::{Kind, Lead};
use crate::ui::{ActionButton, GatewayMark, Highlight, edges, icons};

/// The room a prose row has around its text, which is what keeps two rows apart.
pub const PROSE_GAP: f32 = 9.;
/// What a prose row keeps above its text besides the room from the row before.
const PROSE_ABOVE: f32 = 3.;
pub const TOOL_ROW_HEIGHT: f32 = 28.;
/// Between a tool row's icon and its title.
const TOOL_ICON_GAP: f32 = 8.;
const TOOL_TEXT: TextSize = TextSize::Md;
const TOOL_TARGET_TEXT: f32 = TOOL_TEXT.points() - 1.;
pub(super) const WORKING_TEXT: TextSize = TextSize::Md;
/// What a tool row keeps from a paragraph above it, so that the two are a paragraph apart.
pub const AFTER_PROSE: f32 = 8.;
/// The room between a fold's words or its work and the rule under them, and between the rule and the row after.
const FOLD_RULE_GAP: f32 = 4.;
/// The line under a message or a reply with its time and the button that copies it: as tall as
/// the button.
const META_HEIGHT: f32 = 28.;
/// Between the buttons under a message, side by side, and its time.
const META_GAP: f32 = 4.;
const TURN_END_ROOM: f32 = 10.;
pub const TURN_END_HEIGHT: f32 = META_HEIGHT + TURN_END_ROOM;
/// From a bubble's sides to what it shows.
pub(crate) const BUBBLE_PADDING: f32 = 16.;
/// From a bubble's top and bottom to a box it shows.
const BUBBLE_PADDING_Y: f32 = 14.;
/// Half as tall as a bubble of one line, which is then a pill.
const BUBBLE_RADIUS: f32 = AVATAR_SIDE / 2.;
/// The avatar beside a message the user didn't write is a circle as tall as a message of one line.
const AVATAR_SIDE: f32 = 36.;
const AVATAR_GAP: f32 = 8.;
const QUEUED_RADIUS: f32 = Radius::XL;
/// A dash's length and the gap's, of the line around a queued message.
const QUEUED_DASH: [f32; 2] = [2., 3.];
/// A group chat member's face beside the last bubble of its run, in an outlined circle as large as
/// the avatar and as far from the bubble.
pub(super) const CHAT_FACE: f32 = AVATAR_SIDE;
pub(super) const CHAT_FACE_GAP: f32 = AVATAR_GAP;
/// The room between what one speaker of a chat says in a run, its bubbles, code, cards, pictures
/// and programs alike, and above where another speaker starts.
const CHAT_RUN_GAP: f32 = 6.;
pub(super) const CHAT_SPEAKER_GAP: f32 = 18.;
/// How much closer a chat's fold stands to its answer's bubble right above it. A closed fold keeps
/// it under its words instead, so that what comes after it stays where it was.
const CHAT_FOLD_CLOSER: f32 = 4.;
/// What a bot's bubble, and a box of code or a program in a chat, leave of the column beside them,
/// so that a long reply still reads as one side's.
const CHAT_BESIDE: f32 = 48.;
const CODE_HEADER: f32 = META_HEIGHT + 8.;
const CODE_BOTTOM: f32 = 12.;
/// The room under a box of code in a reply's prose.
const CODE_BELOW: f32 = 12.;
/// The room a code row of its own keeps above and below its box.
const CODE_ROW_ABOVE: f32 = 4.;
const CODE_ROW_BELOW: f32 = 10.;

/// What drawing a row needs from the transcript around it.
#[derive(Clone)]
pub struct RowContext {
    pub view: WeakEntity<TranscriptView>,
    pub store: Entity<Store>,
    /// The tool calls opened here, to show their input and output.
    pub expanded: Rc<HashSet<String>>,
    /// The row whose copy button has just copied.
    pub copied: Option<String>,
    /// The row whose time and copy button the pointer reveals.
    pub meta_row: Option<String>,
    /// The rows whose time and copy button are fading in or out: whether they show, and since when.
    pub meta_fades: Rc<HashMap<String, (bool, Instant)>>,
    /// Prose rows that grew while a reply streamed, and when.
    pub grown: Rc<HashMap<String, Instant>>,
    /// The rows of the transcript, for copying a reply.
    pub rows: Rc<Vec<Arc<RowModel>>>,
    /// How wide the column of rows is.
    pub width: f32,
    /// It is the transcript of an agent the thread started, whose turns' changes don't open.
    pub agent: bool,
    /// The thread's server was removed from the account, so what only it had can't be fetched.
    pub removed: bool,
    /// The thread whose rows these are, which a program's events go to.
    pub thread_id: Option<String>,
    /// The side chat these rows are of, which opens in the thread's place to show what only the
    /// thread's place shows: an agent's work, a turn's changes.
    pub side_chat: Option<String>,
    /// What finding in the thread found, by row.
    pub found: Rc<HashMap<String, Marks>>,
    /// The row is drawn inside a chat message's bubble, as wide as its inside, which keeps the
    /// room around it.
    pub in_bubble: bool,
    /// The image or the video Show in Chat lit, whose ring grows, holds, then shrinks away.
    pub lit_media: Option<LitMedia>,
    /// The message whose bubble a reply's chip outlined, by its item, and since when.
    pub lit_bubble: Option<(String, Instant)>,
}

/// What a part of an open tool row is known by among the opened rows.
pub fn part_id(row_id: &str, index: usize) -> String {
    format!("{row_id}/part/{index}")
}

/// What the text of a row is known by, so that a selection keeps to the row.
pub fn row_key(row_id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    row_id.hash(&mut hasher);
    hasher.finish()
}

impl RowContext {
    fn copied(&self, row_id: &str) -> bool {
        self.copied.as_deref() == Some(row_id)
    }

    fn meta_shown(&self, row_id: &str) -> bool {
        self.meta_row.as_deref() == Some(row_id)
    }

    /// The composer whose draft the replies can be quoted and answered in: none in an agent's.
    fn quotes_in(&self) -> Option<ComposerScope> {
        (!self.agent).then(|| self.side_chat.clone().map_or(ComposerScope::Main, ComposerScope::SideChat))
    }

    /// The thread, where its replies offer to fork it after them.
    fn forked_thread(&self, cx: &App) -> Option<String> {
        let thread_id = self.thread_id.clone().filter(|_| !self.agent)?;
        self.store.read(cx).forks_replies(&thread_id).then_some(thread_id)
    }

    /// Since when Show in Chat lit the image or the video `media` of the row. While it waits for the
    /// picture, it lights once the picture is `shown`.
    pub fn media_lit_at(&self, row_id: &str, media: &str, shown: bool, cx: &mut App) -> Option<Instant> {
        let lit = self.lit_media.as_ref().filter(|lit| lit.row_id == row_id && lit.media == media)?;
        if lit.at.is_none() && shown {
            let (view, row_id, media) = (self.view.clone(), row_id.to_string(), media.to_string());
            cx.defer(move |cx| {
                let _ = view.update(cx, |view, cx| view.picture_landed(&row_id, &media, cx));
            });
        }
        lit.at
    }
}

/// How far GPUI sets a line's glyphs below the top of a line `line` tall, more than the Mac
/// does: the Mac puts a paragraph's line spacing under its lines, GPUI around them. A text is
/// pulled up and in by this much at its top and bottom so its lines fall where the Mac's do.
pub fn trim(size: TextSize, line: f32) -> f32 {
    ((line - size.points() * 1.2) / 2.).max(0.)
}

/// A box of text `size` big on lines `line` tall, as tall as the Mac's text of that kind.
pub fn text_box(size: TextSize, line: f32) -> Div {
    let trim = trim(size, line);
    div().text_size(size).line_height(px(line)).mt(px(-trim)).mb(px(-trim))
}

pub fn font(family: &str, weight: FontWeight, italic: bool) -> Font {
    Font {
        family: SharedString::from(family.to_string()),
        features: FontFeatures::default(),
        fallbacks: None,
        weight,
        style: if italic { FontStyle::Italic } else { FontStyle::Normal },
    }
}

/// The app's typeface with digits of one width, so a line doesn't change size with every second.
pub fn digits_font(weight: FontWeight) -> Font {
    Font { features: FontFeatures(Arc::new(vec![("tnum".into(), 1)])), ..font(theme::UI_FONT, weight, false) }
}

fn run(len: usize, font: Font, color: Hsla) -> TextRun {
    TextRun { len, font, color, background_color: None, underline: None, strikethrough: None }
}

/// A label in one font and colour, with what finding found in it set off once it found something.
fn marked(id: String, text: &str, font: Font, color: Hsla, found: Vec<(Range<usize>, bool)>, cx: &App) -> AnyElement {
    let text = SharedString::from(text.to_owned());
    if found.is_empty() {
        return text.into_any_element();
    }
    let runs = vec![run(text.len(), font, color)];
    crate::ui::rich_text::RichText::with_runs(id, text, runs).in_control(true).found(found, cx).into_any_element()
}

/// The time of day, with the date before it when that isn't today, as the user's region writes
/// them: "2:03 PM", "Oct 14, 2026 at 2:03 PM".
pub fn stamp(at: f64) -> String {
    crate::format::stamp(at)
}

/// How a paragraph's plain text is set: its font, size, colour and weight, and whether it is a
/// heading.
pub struct Plain<'a> {
    pub family: &'a str,
    pub size: TextSize,
    pub color: Hsla,
    /// Its bold text's and its inline code's.
    pub strong: Hsla,
    pub weight: FontWeight,
    pub heading: bool,
}

/// The runs of a paragraph: its plain text in `color`, and each styled stretch as the Mac draws
/// it, bold in the text's colour, code in the code font on a tint, links in the link colour.
pub fn text_runs(
    text: &str,
    runs: &[(Range<usize>, u32)],
    links: &[(Range<usize>, String)],
    plain: Plain,
    cx: &App,
) -> Vec<TextRun> {
    let Plain { family, size, color, strong, weight, heading } = plain;
    let c = colors(cx);
    let mut cuts: Vec<usize> = vec![0, text.len()];
    for (range, _) in runs {
        cuts.extend([range.start, range.end]);
    }
    for (range, _) in links {
        cuts.extend([range.start, range.end]);
    }
    cuts.retain(|cut| *cut <= text.len() && text.is_char_boundary(*cut));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let bits = runs
                .iter()
                .filter(|(range, _)| range.start <= start && range.end >= end)
                .fold(0, |bits, (_, run)| bits | run);
            let link = links.iter().any(|(range, _)| range.start <= start && range.end >= end);
            let code = prose::is_code(bits);
            let bold = prose::is_bold(bits);
            let run_font = if code {
                crate::fonts::inline_code(size, bold || heading)
            } else {
                font(family, if bold { FontWeight::SEMIBOLD } else { weight }, prose::is_italic(bits))
            };
            let run_color = if link {
                c.primary
            } else if code || bold {
                strong
            } else {
                color
            };
            TextRun {
                len: end - start,
                font: run_font,
                color: run_color,
                background_color: None,
                underline: None,
                strikethrough: prose::is_strike(bits)
                    .then(|| StrikethroughStyle { thickness: px(1.), color: Some(run_color) }),
            }
        })
        .filter(|run| run.len > 0)
        .collect()
}

pub fn open_link(url: &str, window: &mut Window, cx: &mut App) {
    open_link_of(url, None, window, cx)
}

/// Opens the link of a reply that the group chat's member `bot_id` wrote, whose files are in its
/// home folder.
fn open_link_of(url: &str, bot_id: Option<&str>, window: &mut Window, cx: &mut App) {
    if super::thread_links::is_link(url) {
        return super::thread_links::open(url, window, cx);
    }
    if super::mention_cards::opens(url) {
        return super::mention_cards::toggle(url, window, cx);
    }
    if let Some(file) = super::file_links::parse(url) {
        return super::file_links::open(&file, bot_id, cx);
    }
    if let Some(quote) = super::quotes::parse(url) {
        return super::quotes::open(&quote, cx);
    }
    cx.open_url(url);
}

/// How a paragraph of prose is drawn: its size, weight and colour, the row it is in, and what
/// quotes its words where they can be quoted.
struct ParaLook {
    size: TextSize,
    weight: FontWeight,
    color: Hsla,
    strong: Hsla,
    heading: bool,
    key: u64,
    quote: Option<Quoting>,
    /// As wide as its widest line, as a bubble's text is.
    fitted: bool,
    /// The room its last line keeps for its message's time.
    trailing: Option<TrailingRoom>,
    /// The group chat's member that wrote it.
    member: Option<SharedString>,
}

/// A paragraph of prose, selectable, its links opening in the browser.
fn paragraph(id: ElementId, para: &TextPara, look: ParaLook, marks: Option<&Marks>, cx: &App) -> AnyElement {
    let c = colors(cx);
    let ParaLook { size, weight, color, strong, heading, key, quote, fitted, trailing, member } = look;
    if para.text.is_empty() {
        let runs = vec![run(1, font(theme::UI_FONT, weight, false), color)];
        return crate::ui::rich_text::RichText::with_runs(id, " ", runs).row(key).trailing(trailing).into_any_element();
    }
    let plain = Plain { family: theme::UI_FONT, size, color, strong, weight, heading };
    let found = marks.map(|marks| marks.in_text(&para.text, para.source)).unwrap_or_default();
    let (shown, styled, runs) = shown_para(para, plain, cx);
    let found: Vec<(Range<usize>, bool)> =
        found.iter().filter_map(|(range, current)| Some((para_moved(para, &shown, range)?, *current))).collect();
    let highlights =
        para.highlights.iter().filter_map(|(range, id)| Some((para_moved(para, &shown, range)?, id.clone()))).collect();
    let text = SharedString::from(shown.text);
    let code: Vec<Range<usize>> =
        styled.iter().filter(|(_, bits)| prose::is_code(*bits)).map(|(range, _)| range.clone()).collect();
    crate::ui::rich_text::RichText::with_runs(id, text.clone(), runs)
        .row(key)
        .quote(quote)
        .links(shown.links, move |url, window, cx| open_link_of(url, member.as_deref(), window, cx))
        .skills(shown.labels)
        .faces(shown.faces)
        .tinted(code, c.inline_code)
        .tint_size(crate::fonts::inline_code_size(size).into())
        .highlights(highlights)
        .found(found, cx)
        .sent(find::stretch(text, para.source))
        .when(fitted, |text| text.fitted())
        .trailing(trailing)
        .into_any_element()
}

/// The style bits of a text's ranges.
type Styles = Vec<(Range<usize>, u32)>;

/// A paragraph's text as it is shown, its skills on chips, the styles of its ranges and its runs.
fn shown_para(para: &TextPara, plain: Plain, cx: &App) -> (Shown, Styles, Vec<TextRun>) {
    let message = Message { text: &para.text, links: para.links.clone(), skills: para.chips.clone() };
    let shown = with_skill_chips(message, cx);
    let styled: Styles =
        para.runs.iter().filter_map(|(range, bits)| Some((para_moved(para, &shown, range)?, *bits))).collect();
    let runs =
        with_skill_names(text_runs(&shown.text, &styled, &shown.links, plain, cx), &shown.labels, &shown.faces, cx);
    (shown, styled, runs)
}

/// Bytes of a paragraph's text as bytes of the text it shows.
fn para_moved(para: &TextPara, shown: &Shown, range: &Range<usize>) -> Option<Range<usize>> {
    if para.chips.is_empty() { Some(range.clone()) } else { shown.moved(range) }
}

/// The room the Mac keeps after each line of an error or a thought.
const PLAIN_PARAGRAPH_GAP: f32 = 6.;

/// How the lines of plain text stand apart.
#[derive(Clone, Copy)]
enum Breaks {
    /// The room under each line, as the Mac keeps after a paragraph, and blank lines as lines.
    Lines(f32),
    /// A bubble's, set as a reply's paragraphs are: a newline only breaks the line, and blank
    /// lines end a paragraph, which keeps a reply's paragraph's room under it. The last line keeps
    /// the room its message's time takes.
    Bubble(Option<TrailingRoom>),
}

/// Opens the file at a place among a message's attached files.
type OpensAttachment = Rc<dyn Fn(usize, &mut App)>;

/// Plain text, selectable, with its web addresses clickable and the names of its skills on chips,
/// its lines apart as `breaks` says. Each line is text of its own, and the blank lines after it go
/// with it, so that a copied selection has them. `sent` says where its bytes are in the text its
/// row was searched in. A bubble's paragraphs are each a box of text as a reply's are.
#[allow(clippy::too_many_arguments)]
fn plain(
    id: &str,
    text: &str,
    links: &[(Range<usize>, String)],
    skills: &[(Range<usize>, Kind)],
    faces: &[(Range<usize>, Lead)],
    highlights: &[Highlighted],
    found: &[(Range<usize>, bool)],
    sent: Option<&Sent>,
    color: Hsla,
    breaks: Breaks,
    key: u64,
    quote: Option<Quoting>,
    opens_attachment: Option<OpensAttachment>,
    cx: &App,
) -> Div {
    let column = div().flex().flex_col();
    if text.is_empty() {
        return column;
    }
    let parts = plain_parts(text);
    let count = parts.len();
    let lines = parts.into_iter().enumerate().map(|(index, part)| {
        let shift = |range: &Range<usize>| {
            let start = range.start.max(part.start) - part.start;
            let end = range.end.min(part.end) - part.start;
            start..end
        };
        let inside = |range: &Range<usize>| range.start < part.end && range.end > part.start;
        let links: Vec<(Range<usize>, String)> =
            links.iter().filter(|(range, _)| inside(range)).map(|(range, url)| (shift(range), url.clone())).collect();
        let skills: Vec<(Range<usize>, Kind)> =
            skills.iter().filter(|(range, _)| inside(range)).map(|(range, kind)| (shift(range), *kind)).collect();
        let faces: Vec<(Range<usize>, Lead)> =
            faces.iter().filter(|(range, _)| inside(range)).map(|(range, lead)| (shift(range), lead.clone())).collect();
        let found: Vec<(Range<usize>, bool)> =
            found.iter().filter(|(range, _)| inside(range)).map(|(range, current)| (shift(range), *current)).collect();
        let highlights: Vec<Highlighted> = highlights
            .iter()
            .filter(|(range, _)| inside(range))
            .map(|(range, id)| (shift(range), id.clone()))
            .collect();
        let words: SharedString = text[part.clone()].to_string().into();
        let newlines = 1 + words.len() - words.trim_end_matches('\n').len();
        let last = index + 1 == count;
        let in_bubble = match breaks {
            Breaks::Bubble(trailing) => Some(trailing.filter(|_| last)),
            Breaks::Lines(_) => None,
        };
        let plain = Plain {
            family: theme::UI_FONT,
            size: theme::PROSE_SIZE,
            color,
            strong: colors(cx).foreground,
            weight: FontWeight::NORMAL,
            heading: false,
        };
        let runs = with_skill_names(text_runs(&words, &[], &links, plain, cx), &skills, &faces, cx);
        let text = crate::ui::rich_text::RichText::with_runs(SharedString::from(format!("{id}-{index}")), words, runs)
            .row(key)
            .quote(quote.clone())
            .links(links, {
                let opens_attachment = opens_attachment.clone();
                move |url, window, cx| match (super::attachment_links::parse(url), &opens_attachment) {
                    (Some(link), Some(open)) => open(link.index, cx),
                    (Some(_), None) => {}
                    (None, _) => open_link(url, window, cx),
                }
            })
            .skills(skills)
            .faces(faces)
            .highlights(highlights)
            .found(found, cx)
            .when_some(in_bubble, |text, trailing| text.fitted().trailing(trailing));
        let text = match sent.cloned() {
            Some(sent) => {
                let start = part.start;
                text.sent(Rc::new(move |byte| sent(start + byte)))
            }
            None => text,
        };
        let under = match breaks {
            Breaks::Lines(_) if last => 0.,
            Breaks::Lines(gap) => gap * newlines as f32,
            Breaks::Bubble(_) => -((newlines - 1) as f32) * ProseSet::REPLY.line,
        };
        (div().mb(px(under)).child(text), newlines > 1 || last, last)
    });
    if let Breaks::Lines(_) = breaks {
        return column.children(lines.map(|(line, _, _)| line));
    }
    let set = ProseSet::REPLY;
    let mut paragraph = Vec::new();
    let mut column = column;
    for (line, ends, last) in lines {
        paragraph.push(line);
        if ends {
            let text = text_box(theme::PROSE_SIZE, set.line).flex().flex_col().children(std::mem::take(&mut paragraph));
            column = column.child(div().when(!last, |paragraph| paragraph.pb(px(set.paragraph))).child(text));
        }
    }
    column
}

/// The runs with the names on chips in their chips' colours, a member's in its bot's.
fn with_skill_names(
    runs: Vec<TextRun>,
    names: &[(Range<usize>, Kind)],
    faces: &[(Range<usize>, Lead)],
    cx: &App,
) -> Vec<TextRun> {
    if names.is_empty() {
        return runs;
    }
    let c = colors(cx);
    let color_of = |name: &Range<usize>, kind: Kind| match faces.iter().find(|(range, _)| range == name) {
        Some((_, Lead::Face(_, tone))) => *tone,
        _ => kind.color(c),
    };
    let mut split = Vec::new();
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let mut cuts = vec![at, end];
        cuts.extend(names.iter().flat_map(|(name, _)| [name.start, name.end]).filter(|cut| *cut > at && *cut < end));
        cuts.sort_unstable();
        for pair in cuts.windows(2) {
            let mut piece = run.clone();
            piece.len = pair[1] - pair[0];
            if let Some((name, kind)) = names.iter().find(|(name, _)| name.start <= pair[0] && name.end >= pair[1]) {
                piece.font.weight = FontWeight::MEDIUM;
                piece.color = color_of(name, *kind);
            }
            split.push(piece);
        }
        at = end;
    }
    split
}

/// A message's text as it is drawn, with its links and the labels of its skills as bytes of it.
struct Shown {
    text: String,
    links: Vec<(Range<usize>, String)>,
    labels: Vec<(Range<usize>, Kind)>,
    /// The faces that lead the @mentions' chips, by their labels.
    faces: Vec<(Range<usize>, Lead)>,
    /// Where each skill's `$name` ended in the message, and where its chip ends in `text`.
    shifts: Vec<(usize, usize)>,
    /// The skills' `$name`s, by bytes of the message.
    names: Vec<Range<usize>>,
}

impl Shown {
    /// Bytes of the message as bytes of `text`. What falls on a skill's chip isn't in it.
    fn moved(&self, range: &Range<usize>) -> Option<Range<usize>> {
        if self.names.iter().any(|name| name.start < range.end && range.start < name.end) {
            return None;
        }
        let moved = |offset: usize| {
            self.shifts.iter().rev().find(|(end, _)| *end <= offset).map_or(offset, |(end, shown)| shown + offset - end)
        };
        Some(moved(range.start)..moved(range.end))
    }

    /// Where bytes of `text` are in `message`, in UTF-16 units. What falls on a skill's chip is
    /// where its `$name` starts.
    fn sent(&self, message: &str) -> Sent {
        let (message, shifts) = (message.to_string(), self.shifts.clone());
        let starts: Vec<usize> = self.names.iter().map(|name| name.start).collect();
        Rc::new(move |offset| {
            let (end, shown) = shifts.iter().rev().find(|(_, shown)| *shown <= offset).copied().unwrap_or_default();
            let next = starts.iter().copied().find(|start| *start >= end).unwrap_or(message.len());
            find::units_before(&message, (end + offset - shown).min(next))
        })
    }
}

/// Each chip's `$name` or link is its label, between the room its chip takes. The links move with
/// the text, and a thread's chip opens it.
fn with_skill_chips(message: Message, cx: &App) -> Shown {
    let Message { text, links, skills } = message;
    if skills.is_empty() {
        return Shown {
            text: text.to_string(),
            links,
            labels: Vec::new(),
            faces: Vec::new(),
            shifts: Vec::new(),
            names: Vec::new(),
        };
    }
    let (before, after) = crate::ui::skill_chip::room();
    let (lead, trail) = (spacer(before, cx), spacer(after, cx));
    let tight_trail = spacer(crate::ui::skill_chip::tight_room(), cx);
    let mut shown = String::new();
    let mut labels = Vec::new();
    let mut faces = Vec::new();
    let mut opened = Vec::new();
    let mut shifts: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    for chip in &skills {
        let range = &chip.range;
        if range.start < at || range.end > text.len() {
            continue;
        }
        shown.push_str(&text[at..range.start]);
        let room = shown.len();
        shown.push_str(&lead);
        let start = shown.len();
        shown.push_str(&chip.label);
        labels.push((start..shown.len(), chip.kind));
        if let Some(member) = &chip.member {
            faces.push((start..shown.len(), super::thread_links::member_face(member, cx)));
        }
        let tight = crate::ui::skill_chip::punctuated(&text[range.end..]);
        shown.push_str(if tight { &tight_trail } else { &trail });
        if let Some(url) = &chip.url {
            opened.push((room..shown.len(), url.clone()));
        }
        at = range.end;
        shifts.push((at, shown.len()));
    }
    shown.push_str(&text[at..]);
    let moved = |offset: usize| {
        shifts.iter().rev().find(|(end, _)| *end <= offset).map_or(offset, |(end, shown)| shown + offset - end)
    };
    let overlaps =
        |link: &Range<usize>| skills.iter().any(|chip| chip.range.start < link.end && link.start < chip.range.end);
    let links = links
        .into_iter()
        .filter(|(link, _)| !overlaps(link))
        .map(|(link, url)| (moved(link.start)..moved(link.end), url))
        .chain(opened)
        .collect();
    let names = skills.iter().map(|chip| chip.range.clone()).collect();
    Shown { text: shown, links, labels, faces, shifts, names }
}

thread_local! {
    static SPACERS: std::cell::RefCell<HashMap<u32, String>> = std::cell::RefCell::default();
}

/// Spaces that no line breaks, as near `width` wide in a message's text as they come, short of
/// it by no more than the room a chip keeps from the text.
fn spacer(width: f32, cx: &App) -> String {
    if let Some(kept) = SPACERS.with_borrow(|kept| kept.get(&width.to_bits()).cloned()) {
        return kept;
    }
    let (wide, narrow) = ('\u{a0}', '\u{202f}');
    let text_system = cx.text_system();
    let font_id = text_system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
    let measure = |space: char| {
        text_system.advance(font_id, theme::PROSE_SIZE.into(), space).map_or(0., |size| f32::from(size.width))
    };
    let (wide_width, narrow_width) = (measure(wide), measure(narrow));
    let fits = (0..=8usize)
        .flat_map(|wides| (0..=16usize).map(move |narrows| (wides, narrows)))
        .map(|(wides, narrows)| (wides as f32 * wide_width + narrows as f32 * narrow_width, wides, narrows))
        .filter(|(room, ..)| *room >= width - crate::ui::skill_chip::MARGIN)
        .min_by(|a, b| (a.0 - width).abs().total_cmp(&(b.0 - width).abs()).then((a.1 + a.2).cmp(&(b.1 + b.2))));
    let spaces = fits.map_or(String::new(), |(_, wides, narrows)| {
        std::iter::repeat_n(wide, wides).chain(std::iter::repeat_n(narrow, narrows)).collect()
    });
    SPACERS.with_borrow_mut(|kept| kept.insert(width.to_bits(), spaces.clone()));
    spaces
}

/// The lines of plain text, each with the blank lines after it but the last.
fn plain_parts(text: &str) -> Vec<Range<usize>> {
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        let blank = at == start;
        match parts.last_mut() {
            Some(last) if blank && last.end + 1 == at => last.end = at,
            _ if blank => {}
            _ => parts.push(start..at),
        }
        start = at + 1;
    }
    if start < text.len() || parts.is_empty() {
        parts.push(start..text.len());
    }
    parts
}

/// Code with its colours, selectable.
pub fn code_text(
    id: ElementId,
    code: &SharedString,
    spans: Option<&Vec<(Range<usize>, u32)>>,
    found: Vec<(Range<usize>, bool)>,
    source: u32,
    key: u64,
    cx: &App,
) -> AnyElement {
    let c = colors(cx);
    if code.is_empty() {
        return div().h(px(theme::CODE_LINE_HEIGHT)).into_any_element();
    }
    let base = font(theme::mono_font(), FontWeight::NORMAL, false);
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, colour) in spans.into_iter().flatten() {
        if range.start < at || range.end > code.len() {
            continue;
        }
        if range.start > at {
            runs.push(run(range.start - at, base.clone(), c.foreground));
        }
        let color = c.syntax.get(*colour as usize).copied().unwrap_or(c.foreground);
        runs.push(run(range.end - range.start, base.clone(), color));
        at = range.end;
    }
    if at < code.len() {
        runs.push(run(code.len() - at, base, c.foreground));
    }
    crate::ui::rich_text::RichText::with_runs(id, code.clone(), runs)
        .row(key)
        .found(found, cx)
        .sent(find::stretch(code.clone(), source))
        .into_any_element()
}

/// The button that copies something, which shows a check mark for a moment once it has.
fn copy_button(
    id: String,
    help: &'static str,
    copied: bool,
    surface: Surface,
    ctx: &RowContext,
    copy: impl Fn(&mut App) + 'static,
) -> ActionButton {
    let view = ctx.view.clone();
    let key = id.clone();
    ActionButton::icon(SharedString::from(format!("copy-{id}")), if copied { "check" } else { "copy" }, help)
        .surface(surface)
        .on_click(move |_, _, cx| {
            copy(cx);
            let _ = view.update(cx, |view, cx| view.show_copied(key.clone(), cx));
        })
}

/// The top of a code box: the language, and the button that copies the code.
fn code_header(language: &str, copy: AnyElement, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .h(px(CODE_HEADER))
        .pl(px(14.))
        .pr(px(4.))
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme::mono_font())
                .text_size(TextSize::Xs)
                .text_color(c.muted_foreground)
                .truncate()
                .child(if language.is_empty() { "text".to_string() } else { language.to_string() }),
        )
        .child(copy)
}

/// The button of a code box of the row that copies its code.
fn copy_code(id: &str, code: &SharedString, ctx: &RowContext) -> AnyElement {
    let code = code.to_string();
    copy_button(id.to_string(), "Copy code", ctx.copied(id), Surface::Secondary, ctx, move |cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()))
    })
    .into_any_element()
}

/// A box of code with its language and a copy button above it, on `surface`. Code in a reply's
/// prose wraps its long lines as the Mac's text does; a code row of its own keeps them and moves
/// sideways from anywhere in the box, under a header that stays put.
#[allow(clippy::too_many_arguments)]
pub fn code_box(
    id: &str,
    code: &CodeBox,
    wraps: bool,
    key: u64,
    copy: AnyElement,
    surface: Surface,
    marks: Option<&Marks>,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let found = marks.map(|marks| marks.in_text(&code.code, code.source)).unwrap_or_default();
    let code_id = SharedString::from(format!("{id}-code")).into();
    let text = code_text(code_id, &code.code, code.spans.as_ref(), found, code.source, key, cx);
    let body =
        div().px(px(14.)).pb(px(CODE_BOTTOM)).text_size(theme::CODE_SIZE).line_height(px(theme::CODE_LINE_HEIGHT));
    div()
        .ml(px(code.indent))
        .mb(px(CODE_BELOW))
        .bg(surface.layer(theme::Layer::Box, c))
        .border_1()
        .border_color(surface.border(c))
        .rounded(px(Radius::LG))
        .overflow_hidden()
        .map(|block| match wraps {
            true => block.child(code_header(&code.language, copy, cx)).child(body.child(text)),
            false => block
                .relative()
                .child(Sideways::new(
                    SharedString::from(format!("{id}-scroll")),
                    body.pt(px(CODE_HEADER)).whitespace_nowrap().child(text),
                ))
                .child(code_header(&code.language, copy, cx).absolute().top_0().left_0().right_0()),
        })
}

/// Quoting the words selected of the message or the reply the row shows, starting a side chat with
/// them and highlighting them, where the transcript quotes.
fn quoting(model: &RowModel, ctx: &RowContext, cx: &App) -> Option<Quoting> {
    ctx.quotes_in().map(|scope| {
        let (store, item_id) = (ctx.store.clone(), model.row.item.clone());
        let main = scope == ComposerScope::Main;
        let side_chat = (main && ctx.store.read(cx).starts_side_chats()).then(|| {
            let (store, item_id) = (store.clone(), item_id.clone());
            Rc::new(move |words: String, cx: &mut App| {
                store.update(cx, |store, cx| store.side_chat_quoting(words, &item_id, cx))
            }) as OnQuote
        });
        let highlight = main.then(|| {
            let (store, item_id, row_id) = (store.clone(), item_id.clone(), model.row.id.clone());
            Rc::new(move |change: HighlightChange, cx: &mut App| {
                store.update(cx, |store, cx| store.highlight(change, &row_id, &item_id, cx))
            }) as OnHighlight
        });
        let quote = Rc::new(move |words: String, cx: &mut App| {
            store.update(cx, |store, cx| store.quote(words, &item_id, scope.clone(), cx))
        });
        Quoting { quote, side_chat, highlight }
    })
}

/// A reply's prose: its paragraphs as the Mac sets them.
fn prose_row(model: &RowModel, ctx: &RowContext, window: &Window, cx: &App) -> AnyElement {
    let Some(prepared) = &model.prose else { return div().into_any_element() };
    let above = model.above();
    let row_id = model.row.id.clone();
    let key = row_key(&row_id);
    let copy = |id: &str, code: &SharedString| copy_code(id, code, ctx);
    let quote = quoting(model, ctx, cx);
    let chat = ctx.in_bubble;
    let trailing = bubble_of(model).and_then(|bubble| BubbleStamp::of(bubble, cx)).map(|stamp| stamp.room());
    let member = bubble_of(model).and_then(|bubble| bubble.member.as_ref()).map(|member| member.bot_id.as_str());
    let column = prose_blocks(
        &row_id,
        prepared,
        if chat { ProseLook::Bubble } else { ProseLook::Reply },
        member,
        trailing,
        key,
        &copy,
        quote,
        Surface::Background,
        colors(cx).background,
        ctx.width,
        ctx.found.get(&row_id),
        window,
        cx,
    );
    let grown = ctx.grown.get(&row_id).copied();
    let column = GrowthFade::new(SharedString::from(format!("growth-{row_id}")), grown, colors(cx).background, column);
    if chat {
        return column.into_any_element();
    }
    let below =
        if model.row.gap_below && is_chat(ctx, cx) { CHAT_SPEAKER_GAP - under_prose_baseline(cx) } else { PROSE_GAP };
    div().pt(px(PROSE_ABOVE + above)).pb(px(below)).child(column).into_any_element()
}

/// How far the last line of prose reaches under its baseline, its box pulled in as the Mac's.
fn under_prose_baseline(cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
    let size = px(theme::PROSE_SIZE.points());
    let ascent = f32::from(system.ascent(id, size));
    let descent = f32::from(system.descent(id, size)).abs();
    let line = theme::PROSE_LINE_HEIGHT;
    line - (line - ascent - descent) / 2. - ascent - trim(theme::PROSE_SIZE, line).round()
}

/// The part of a chat message's bubble a row is.
fn bubble_of(model: &RowModel) -> Option<&Bubble> {
    model.row.bubble.as_ref()
}

/// Whether the row is a message's bubble, or a part of one.
pub(super) fn is_bubble(model: &RowModel) -> bool {
    matches!(model.row.kind, RowKind::User { .. }) || bubble_of(model).is_some()
}

/// The outline on the edge of the row's bubble while a reply's chip has it lit.
fn bubble_light(model: &RowModel, ctx: &RowContext, cx: &App) -> Option<AnyElement> {
    let (_, at) = ctx.lit_bubble.as_ref().filter(|(item, _)| *item == model.row.item)?;
    let (above, below) = bubble_of(model).map_or((false, false), |bubble| (bubble.joins_above, bubble.joins_below));
    Some(bubble_outline(px(BUBBLE_RADIUS), !above, !below, &model.row.id, *at, cx))
}

/// The room a part of a chat's message keeps above its bubble: a little within a run of one
/// speaker's or under its work, more where another speaker's run starts, and none inside the bubble
/// or under a line, which keeps its own room.
pub(super) fn bubble_above(bubble: &Bubble, under_line: bool) -> f32 {
    if under_line || bubble.joins_above {
        0.
    } else if bubble.first && !bubble.after_work {
        CHAT_SPEAKER_GAP
    } else {
        CHAT_RUN_GAP
    }
}

/// Where the circle of a group chat member's face beside the last bubble of its run stands, as
/// Telegram's avatars do: its bottom on the `line` over the composer, held between its run's `top`
/// and `bottom`.
pub(super) fn chat_face_top(top: f32, bottom: f32, line: f32) -> f32 {
    face_top(CHAT_FACE, top, bottom, line)
}

fn face_top(rise: f32, top: f32, bottom: f32, line: f32) -> f32 {
    (bottom - rise).min(top.max(bottom.min(line) - rise))
}

/// Where a group chat's first bubble of a speaker puts its name's line, from the row's top.
pub(super) fn first_name_top(under_line: bool, cx: &App) -> f32 {
    (if under_line { 0. } else { CHAT_SPEAKER_GAP }) + ChatText::of(false, cx).name_top
}

/// Whether the rows are a bot's or a group chat's, which read as a messenger's.
pub(super) fn is_chat(ctx: &RowContext, cx: &App) -> bool {
    let Some(chat_id) = ctx.thread_id.as_deref() else { return false };
    ctx.store.read(cx).threads.get(chat_id).is_some_and(|thread| thread.is_chat())
}

/// The room a card, a box of code, a picture or a program keeps above and below it: its own in a
/// thread, a bubble's in a chat, and none inside a bubble, whose part keeps it.
pub fn box_margins(above: f32, below: f32, ctx: &RowContext, cx: &App) -> (f32, f32) {
    if ctx.in_bubble {
        return (0., 0.);
    }
    if is_chat(ctx, cx) { (CHAT_RUN_GAP, 0.) } else { (above, below) }
}

/// How wide a box that would take the column is: in a chat as wide as the widest bubble, and
/// inside a bubble as wide as its inside.
pub fn box_width(ctx: &RowContext, cx: &App) -> f32 {
    if is_chat(ctx, cx) && !ctx.in_bubble { (ctx.width - CHAT_BESIDE).max(0.) } else { ctx.width }
}

/// The room a group chat's rows keep at their left for the members' faces beside their bubbles.
pub(super) fn chat_face_room(ctx: &RowContext, cx: &App) -> f32 {
    let Some(chat_id) = ctx.thread_id.as_deref() else { return 0. };
    if ctx.store.read(cx).group_of_chat(chat_id).is_none() {
        return 0.;
    }
    CHAT_FACE + CHAT_FACE_GAP
}

/// The room above a box inside a bubble; text stands a paragraph from what is above it.
const BUBBLE_BETWEEN: f32 = BUBBLE_PADDING_Y;
/// From a member's name's line to a box under it.
const NAME_TO_BOX: f32 = 8.;

/// A part of a chat's message: what a row shows inside its part of an outlined bubble on the left,
/// open where the bubble goes on in the rows above or below it. A bubble of text alone is as wide
/// as its text up to nearly the column; one that holds more takes that whole width. In a group
/// chat the member's name in its colour tops the first bubble of a run, and the transcript stands
/// its face beside the last.
fn chat_bubble(model: &RowModel, bubble: &Bubble, content: AnyElement, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let text = matches!(model.row.kind, RowKind::Prose { .. });
    let room = chat_face_room(ctx, cx);
    let named = bubble.member.is_some() && bubble.first;
    let stamp = BubbleStamp::of(bubble, cx);
    let one_line = text
        && !named
        && !bubble.joins_above
        && !bubble.joins_below
        && prose_is_one_line(model, stamp.as_ref(), ctx, cx);
    let set = ChatText::of(one_line, cx);
    let name = bubble.member.as_ref().filter(|_| bubble.first).map(|member| {
        let gap = if text { set.name_gap } else { NAME_TO_BOX };
        div()
            .pb(px(gap))
            .truncate()
            .text_size(NAME_SIZE)
            .line_height(px(NAME_LINE))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(crate::ui::bot_face::face_color(&member.color, cx))
            .child(member.name.clone())
    });
    let top = match (bubble.joins_above, text) {
        (true, true) => ProseSet::REPLY.paragraph,
        (true, false) => BUBBLE_BETWEEN,
        (false, true) if named => set.name_top,
        (false, true) => set.top,
        (false, false) if named => set.name_top,
        (false, false) => BUBBLE_PADDING_Y,
    };
    let bottom = match (bubble.joins_below, text) {
        (true, _) => 0.,
        (false, true) => set.bottom,
        (false, false) if stamp.is_some() => BUBBLE_PADDING_Y + BubbleStamp::below_box(cx),
        (false, false) => BUBBLE_PADDING_Y,
    };
    let widest = (ctx.width - room - CHAT_BESIDE).max(0.);
    let least = stamp.as_ref().map_or(0., |stamp| stamp.width.min(widest - BUBBLE_PADDING * 2.)).max(12.);
    let radius = px(BUBBLE_RADIUS);
    let outline = div()
        .absolute()
        .inset_0()
        .border_l_1()
        .border_r_1()
        .border_color(c.border)
        .when(!bubble.joins_above, |outline| outline.border_t_1().rounded_tl(radius).rounded_tr(radius))
        .when(!bubble.joins_below, |outline| outline.border_b_1().rounded_bl(radius).rounded_br(radius));
    div()
        .pt(px(bubble_above(bubble, model.row.under_line)))
        .pl(px(room))
        .flex()
        .child(
            div()
                .map(|part| if bubble.wide { part.w(px(widest)) } else { part.max_w(px(widest)) })
                .min_w(px(least + BUBBLE_PADDING * 2.))
                // The outline is drawn over the padding, inside the bubble's bounds.
                .px(px(BUBBLE_PADDING))
                .pt(px(top))
                .pb(px(bottom))
                .relative()
                .child(outline)
                .flex()
                .flex_col()
                .children(name)
                .child(content)
                .children(stamp.map(|stamp| stamp.element(chat_ink_padding(one_line), cx)))
                .children(bubble_light(model, ctx, cx)),
        )
        .into_any_element()
}

/// Whether a bubble's prose is one paragraph of one line, its time beside it.
fn prose_is_one_line(model: &RowModel, stamp: Option<&BubbleStamp>, ctx: &RowContext, cx: &App) -> bool {
    let Some(prepared) = &model.prose else { return false };
    let [ProseBlock::Para(para)] = prepared.blocks.as_slice() else { return false };
    matches!(para.style, ParaStyle::Body)
        && is_one_line(&para.text, bubble_inside(ctx, cx), stamp.map(BubbleStamp::room), cx)
}

/// Whether `text` fits one line of a bubble's inside `width` wide, with its time beside it.
fn is_one_line(text: &str, width: f32, trailing: Option<TrailingRoom>, cx: &App) -> bool {
    if text.is_empty() || text.contains('\n') {
        return false;
    }
    let room = width - trailing.map_or(0., |trailing| f32::from(trailing.gap + trailing.width));
    let mut wrapper =
        cx.text_system().line_wrapper(font(theme::UI_FONT, FontWeight::NORMAL, false), theme::PROSE_SIZE.into());
    wrapper.wrap_line(&[LineFragment::text(text)], px(room.max(0.)), IndentAdjustment::NoIndent).next().is_none()
}

/// The widest a chat bubble's inside may be in the column the rows are in.
fn bubble_inside(ctx: &RowContext, cx: &App) -> f32 {
    (ctx.width - chat_face_room(ctx, cx) - CHAT_BESIDE - BUBBLE_PADDING * 2.).max(0.)
}

/// The size and the lines of prose, and the room under a paragraph, a list's item and a quote.
struct ProseSet {
    size: TextSize,
    line: f32,
    /// What a paragraph, a list, a quote and a table keep from what follows them.
    block: f32,
    paragraph: f32,
    item: f32,
    quote: f32,
}

/// How prose is set: a reply's, a chat bubble's in the text's colour, or a thought's, small and
/// muted, its headings too.
#[derive(Clone, Copy, PartialEq)]
pub enum ProseLook {
    Reply,
    Bubble,
    Thought,
}

impl ProseSet {
    const REPLY: Self = Self {
        size: theme::PROSE_SIZE,
        line: theme::PROSE_LINE_HEIGHT,
        block: prose::BLOCK_GAP,
        paragraph: prose::BLOCK_GAP + prose::LINE_SPACING,
        item: 6. + prose::LINE_SPACING,
        quote: 8. + prose::LINE_SPACING,
    };
    const THOUGHT: Self =
        Self { size: TextSize::Sm, line: 20.5, block: 8., paragraph: 8. + 5., item: 6. + 5., quote: 8. + 5. };

    /// The room above what follows a list, a quote or a table, which `prepare` works out for a reply.
    fn extra_above(&self, reply: f32) -> f32 {
        (reply - (prose::BLOCK_GAP - self.block)).max(0.)
    }

    /// How far a paragraph's box is pulled in at its top and at its bottom, as layout rounds it
    /// to whole pixels.
    fn trim(&self) -> f32 {
        trim(theme::PROSE_SIZE, self.line).round()
    }
}

/// How much further in a list item's text starts for its `marker`: not at all where it fits the
/// list's `indent`, or else as many indents as clear it, as the Mac's tab stops have it. Every digit
/// counts as a zero, so that the texts of "10." and "11." start under each other.
pub fn marker_overrun(marker: &str, size: TextSize, indent: f32, cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
    let width: f32 = marker
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .map(|c| system.advance(id, size.into(), c).map_or(0., |advance| f32::from(advance.width)))
        .sum();
    ((prose::MARKER_INDENT + width) / indent).floor() * indent
}

/// Prose's blocks as a column, its code boxes with the copy buttons `copy` makes, its words quoted
/// with `quote` where they can be, on `surface`, its tables scrolling past `width` into `ground`. A
/// bubble's is as wide as its widest line, and keeps the `trailing` room its message's time takes.
/// Its file chips open in the home folder of the group chat's `member` that wrote it.
#[allow(clippy::too_many_arguments)]
pub fn prose_blocks(
    row_id: &str,
    prepared: &prose::PreparedProse,
    look: ProseLook,
    member: Option<&str>,
    trailing: Option<TrailingRoom>,
    key: u64,
    copy: &dyn Fn(&str, &SharedString) -> AnyElement,
    quote: Option<Quoting>,
    surface: Surface,
    ground: Hsla,
    width: f32,
    marks: Option<&Marks>,
    window: &Window,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let chat = look == ProseLook::Bubble;
    let thought = look == ProseLook::Thought;
    let set = if thought { ProseSet::THOUGHT } else { ProseSet::REPLY };
    let strong = if thought { c.muted_foreground } else { c.foreground };
    let body = match look {
        ProseLook::Reply => c.prose_foreground,
        ProseLook::Bubble => c.foreground,
        ProseLook::Thought => c.muted_foreground,
    };
    let count = prepared.blocks.len();
    let mut column = div().flex().flex_col();
    let mut code_index = 0;
    for (index, block) in prepared.blocks.iter().enumerate() {
        let last = index + 1 == count;
        let id: ElementId = SharedString::from(format!("{row_id}-{index}")).into();
        let element = match block {
            ProseBlock::Para(para) => {
                // The Mac keeps a paragraph's line spacing under its last line too, unless it
                // is the last of the row.
                let (size, line, weight, color, before, after) = match &para.style {
                    ParaStyle::Heading(level) => {
                        let size = if thought { set.size } else { theme::heading_size(*level) };
                        let before = if index == 0 { 0. } else { prose::HEADING_GAP };
                        (size, size.points() * 1.2 + 3., FontWeight::SEMIBOLD, strong, before, 8. + 3.)
                    }
                    ParaStyle::Body => (set.size, set.line, FontWeight::NORMAL, body, 0., set.paragraph),
                    ParaStyle::ListItem { .. } => {
                        let color = if para.style.is_quoted() { c.muted_foreground } else { body };
                        (set.size, set.line, FontWeight::NORMAL, color, 0., set.item)
                    }
                    ParaStyle::Quote(_) => (set.size, set.line, FontWeight::NORMAL, c.muted_foreground, 0., set.quote),
                };
                let heading = matches!(para.style, ParaStyle::Heading(_));
                let trailing = trailing.filter(|_| last);
                let look = ParaLook {
                    size,
                    weight,
                    color,
                    strong,
                    heading,
                    key,
                    quote: quote.clone(),
                    fitted: chat,
                    trailing,
                    member: member.map(SharedString::new),
                };
                let text = paragraph(id, para, look, marks, cx);
                let body = text_box(size, line).text_color(color).child(text);
                let element = match &para.style {
                    ParaStyle::ListItem { marker, .. } => {
                        let overrun = marker.as_ref().map_or(0., |marker| marker_overrun(marker, size, 22., cx));
                        let indents = para.style.indents(22., overrun);
                        div()
                            .relative()
                            .pl(px(indents.text))
                            .children(quote_bars(&indents.bars, c.border))
                            .when_some(marker.clone(), |item, marker| {
                                item.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left(px(indents.marker))
                                        .text_size(size)
                                        .line_height(px(line))
                                        .text_color(color)
                                        .child(marker),
                                )
                            })
                            .child(body)
                            .into_any_element()
                    }
                    ParaStyle::Quote(_) => {
                        let indents = para.style.indents(22., 0.);
                        div()
                            .relative()
                            .pl(px(indents.text))
                            .children(quote_bars(&indents.bars, c.border))
                            .child(body)
                            .into_any_element()
                    }
                    _ => body.into_any_element(),
                };
                div()
                    .pt(px(before + set.extra_above(para.extra_above)))
                    .when(!last, |paragraph| paragraph.pb(px(after)))
                    .child(element)
                    .into_any_element()
            }
            ProseBlock::Code(code) => {
                let code_id = format!("{row_id}-code-{code_index}");
                code_index += 1;
                code_box(&code_id, code, true, key, copy(&code_id, &code.code), surface, marks, cx).into_any_element()
            }
            ProseBlock::Rule => div()
                .pt(px(4.))
                .pb(px(if last { 0. } else { 10. }))
                .h(px(1. + 4. + 10.))
                .flex()
                .items_center()
                .child(div().w_full().h(px(1.)).bg(c.border))
                .into_any_element(),
            ProseBlock::Table { columns, rows, extra_above } => {
                let place =
                    TablePlace { row_id, index, key, quote: quote.clone(), member: member.map(SharedString::new) };
                table(
                    place,
                    *columns,
                    rows,
                    body,
                    strong,
                    set.extra_above(*extra_above),
                    last,
                    width,
                    ground,
                    marks,
                    window,
                    cx,
                )
                .into_any_element()
            }
        };
        column = column.child(element);
    }
    let ends_in_text = matches!(prepared.blocks.last(), Some(ProseBlock::Para(_)));
    let below = trailing.filter(|_| !ends_in_text).map_or(0., |trailing| f32::from(trailing.below));
    column.when(below > 0., |column| column.pb(px(below)))
}

/// The bars beside quoted text, each as far in as it says.
pub fn quote_bars(bars: &[f32], color: Hsla) -> impl Iterator<Item = Div> {
    bars.iter().map(move |left| div().absolute().top_0().bottom_0().left(px(*left)).w(px(2.)).bg(color))
}

/// Where a table is: its row, its place among the row's blocks, and what quotes its words.
struct TablePlace<'a> {
    row_id: &'a str,
    index: usize,
    key: u64,
    quote: Option<Quoting>,
    member: Option<SharedString>,
}

/// A table whose columns are each as wide as their widest cell while they fit, and never narrower
/// than their widest word, so that its words only wrap between them. One that doesn't fit `width`
/// scrolls sideways, fading into its `ground`.
#[allow(clippy::too_many_arguments)]
fn table(
    place: TablePlace,
    columns: usize,
    rows: &[Vec<TableCell>],
    body: Hsla,
    strong: Hsla,
    extra_above: f32,
    last: bool,
    width: f32,
    ground: Hsla,
    marks: Option<&Marks>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    const SIDE: f32 = 10.;
    let c = colors(cx);
    let TablePlace { row_id, index, key, quote, member } = place;
    let weight = |header: bool| if header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
    let set = |cell: &TableCell| {
        let plain = Plain {
            family: theme::UI_FONT,
            size: TextSize::Sm,
            color: strong,
            strong,
            weight: weight(cell.header),
            heading: cell.header,
        };
        let (shown, styled, runs) = shown_para(&cell.para, plain, cx);
        let code = styled.into_iter().filter(|(_, bits)| prose::is_code(*bits)).map(|(range, _)| range).collect();
        CellText { text: shown.text.into(), runs, code }
    };
    let widths = columns::markdown_widths(rows, columns, SIDE * 2., TextSize::Sm.into(), width, set, window);
    let total: f32 = widths.iter().sum();
    let lines = rows.iter().enumerate().map(|(row_index, cells)| {
        div().flex().border_b_1().border_color(c.border).children(widths.iter().enumerate().map(|(column, width)| {
            let slot = div().w(px(*width)).flex_none().px(px(SIDE)).pt(px(6.)).pb(px(6. + 3.));
            let Some(cell) = cells.get(column) else { return slot };
            let color = if cell.header { strong } else { body };
            let id = SharedString::from(format!("{row_id}-cell-{index}-{row_index}-{column}"));
            let look = ParaLook {
                size: TextSize::Sm,
                weight: weight(cell.header),
                color,
                strong,
                heading: cell.header,
                key,
                quote: quote.clone(),
                fitted: false,
                trailing: None,
                member: member.clone(),
            };
            slot.child(
                text_box(TextSize::Sm, 18.6)
                    .text_color(color)
                    .when(cell.align == 1, |text| text.text_center())
                    .when(cell.align == 2, |text| text.text_right())
                    .child(paragraph(id.into(), &cell.para, look, marks, cx)),
            )
        }))
    });
    let grid = div().w(px(total)).flex().flex_col().children(lines);
    let found = marks.and_then(|marks| {
        let holds =
            |cell: &TableCell| marks.in_text(&cell.para.text, cell.para.source).iter().any(|(_, current)| *current);
        rows.iter().enumerate().find_map(|(row, cells)| cells.iter().position(holds).map(|column| (row, column)))
    });
    let span = found
        .filter(|(_, column)| *column < widths.len())
        .map(|(row, column)| (row, widths[..column].iter().sum(), widths[column]));
    let scroll = Sideways::new(SharedString::from(format!("{row_id}-table-{index}")), grid).fades(ground).reveals(span);
    div().pt(px(extra_above)).when(!last, |table| table.pb(px(prose::BLOCK_GAP))).child(scroll)
}

/// Under a message or a reply: a button that copies it, one that answers it where it can be
/// answered, and when it was sent, in that order at the side the message is on. It is only seen while the pointer is over
/// its message, fading in and out, and the check mark that says it was copied stays to be seen when
/// the pointer has left.
fn message_meta(
    row_id: &str,
    stamp: String,
    trailing: bool,
    buttons: Vec<ActionButton>,
    ctx: &RowContext,
    cx: &App,
) -> AnyElement {
    let c = colors(cx);
    let copied = ctx.copied(row_id);
    let shown = ctx.meta_shown(row_id) || copied;
    let time = div().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).whitespace_nowrap().child(stamp);
    let buttons = buttons.into_iter().map(ActionButton::quiet);
    let meta = div().h(px(META_HEIGHT)).w_full().flex().items_center().gap(px(META_GAP));
    // A message's is a reply's mirrored, its copy button at the side the message is on.
    let meta = if trailing {
        meta.justify_end().child(time).child(div().flex().items_center().children(buttons.rev()))
    } else {
        meta.child(div().flex().items_center().children(buttons)).child(time)
    };
    fade_meta(row_id, shown, copied, meta, ctx)
}

/// The button under a message or a reply that copies it.
fn meta_copy_button(
    row_id: &str,
    help: &'static str,
    ctx: &RowContext,
    copy: impl Fn(&mut App) + 'static,
) -> ActionButton {
    copy_button(row_id.to_string(), help, ctx.copied(row_id), Surface::Background, ctx, copy)
}

/// What the pointer reveals of a row, shown or not, fading in and out unless it is `held`.
fn fade_meta(row_id: &str, shown: bool, held: bool, meta: Div, ctx: &RowContext) -> AnyElement {
    let fade = ctx.meta_fades.get(row_id).copied().filter(|_| !held);
    let Some((showing, at)) = fade else { return meta.opacity(if shown { 1. } else { 0. }).into_any_element() };
    let left = META_FADE.saturating_sub(at.elapsed());
    let start = 1. - left.as_secs_f32() / META_FADE.as_secs_f32();
    meta.with_animation(
        SharedString::from(format!("meta-{row_id}-{showing}-{at:?}")),
        Animation::new(left.max(Duration::from_millis(1))),
        move |meta, delta| {
            let progress = start + (1. - start) * delta;
            meta.opacity(if showing { progress } else { 1. - progress })
        },
    )
    .into_any_element()
}

/// How long the time and copy button of a message take to show and to go.
pub const META_FADE: Duration = Duration::from_millis(120);

/// What a bubble shows of a message: its text, its links and its skills.
struct Message<'a> {
    text: &'a str,
    links: Vec<(Range<usize>, String)>,
    skills: Vec<prose::Chip>,
}

/// A cut message shows nine lines, cut where the next one starts, and is only cut when that hides
/// more than one.
const CUT_LINES: f32 = 9.;
const CUT_PAST_LINES: f32 = 10.;
/// The cut text fades out over its last two and a half lines, so that it plainly goes on.
const CUT_FADE_LINES: f32 = 2.5;
/// How far a bubble's ink is from its top and bottom: its tallest letters' tops and its last
/// baseline. A bubble of one line keeps a little less, so that it is a pill as tall as the faces.
fn chat_ink_padding(one_line: bool) -> f32 {
    if one_line { 13. } else { 14. }
}
pub(super) const NAME_SIZE: TextSize = TextSize::Sm;
pub(super) const NAME_LINE: f32 = 16.;
/// How much taller than its capitals the UI font's tallest letters (l, h, d) stand: 720 and 700
/// of DM Sans's 1000 units. Not every system reads a glyph's bounds.
const TALLEST_OVER_CAPS: f32 = 720. / 700.;

/// Where a bubble's text sits, as the Mac's `ChatText` has it: its tallest letters at most
/// `chat_ink_padding` under the bubble's top or a bot's name's, its last baseline that far above its
/// bottom, and the name's baseline one of the text's lines above the text's first. Layout rounds
/// every length to whole pixels and glyphs land on whole pixels, so each is reckoned in them.
struct ChatText {
    top: f32,
    bottom: f32,
    name_top: f32,
    name_gap: f32,
}

impl ChatText {
    fn of(one_line: bool, cx: &App) -> Self {
        let text_system = cx.text_system();
        // How far a line's glyphs sit down it, centred in it, and how tall its tallest letters stand.
        let metrics = |size: TextSize, weight: FontWeight, line: f32| {
            let id = text_system.resolve_font(&font(theme::UI_FONT, weight, false));
            let size = px(size.points());
            let ascent = f32::from(text_system.ascent(id, size));
            let descent = f32::from(text_system.descent(id, size)).abs();
            ((line - ascent - descent) / 2. + ascent, f32::from(text_system.cap_height(id, size)) * TALLEST_OVER_CAPS)
        };
        // The text's boxes are trimmed at their tops and bottoms, so its first and last lines stand
        // only as tall as the trim leaves them.
        let line = ProseSet::REPLY.line;
        let edge = line - 2. * ProseSet::REPLY.trim();
        let (baseline, tallest) = metrics(theme::PROSE_SIZE, FontWeight::NORMAL, edge);
        let (name_baseline, name_tallest) = metrics(NAME_SIZE, FontWeight::SEMIBOLD, NAME_LINE);
        // The baseline goes on the last whole pixel that keeps the tallest letters within the
        // padding of the top, so that a line that can't sit right in the middle sits a little
        // high, which the eye takes for the middle, and not low.
        let ink = chat_ink_padding(one_line);
        let top = ((ink + tallest).floor() - baseline).round();
        let bottom = ink - (edge - ((top + baseline).round() - top));
        // The name's goes on the first whole pixel that keeps the padding over its tallest letters.
        let name_top = ((chat_ink_padding(false) + name_tallest).ceil() - name_baseline).round();
        let text_top = ((name_top + name_baseline).round() + line - baseline).round();
        Self { top, bottom, name_top, name_gap: text_top - name_top - NAME_LINE }
    }
}

/// When a chat's message was sent, at the bottom end of its bubble as a messenger shows it: on the
/// text's last line where that has room, or else on a line of its own under it.
struct BubbleStamp {
    words: String,
    /// To its last letter's ink, which lines up with the text's above it.
    width: f32,
    /// The room its last letter's advance leaves after its ink.
    after: f32,
}

impl BubbleStamp {
    const SIZE: TextSize = TextSize::Xs;
    const LINE: f32 = 16.;
    /// Between the text's last word and the time.
    const GAP: f32 = 10.;

    fn new(at: f64, cx: &App) -> Self {
        let words = crate::format::clock(at);
        let text_system = cx.text_system();
        let id = text_system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
        let size = px(Self::SIZE.points());
        let advance = |ch: char| text_system.advance(id, size, ch).map_or(0., |advance| f32::from(advance.width));
        let advances = words.chars().map(advance).sum::<f32>();
        let after = words
            .chars()
            .last()
            .and_then(|last| text_system.char_ink(id, size, last).ok())
            .map_or(0., |(ink, advance)| f32::from(advance - ink.right()).max(0.));
        Self { width: (advances - after).ceil(), after, words }
    }

    /// The time a bubble's last part shows.
    fn of(bubble: &Bubble, cx: &App) -> Option<Self> {
        let at = bubble.at.filter(|_| !bubble.joins_below)?;
        Some(Self::new(at, cx))
    }

    /// How far the UI font `size` big stands over its baseline and hangs under it.
    fn metrics(size: TextSize, cx: &App) -> (f32, f32) {
        let text_system = cx.text_system();
        let id = text_system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
        let size = px(size.points());
        (f32::from(text_system.ascent(id, size)), f32::from(text_system.descent(id, size)).abs())
    }

    /// The room it adds under a box, so that it stands clear of it.
    fn below_box(cx: &App) -> f32 {
        (chat_ink_padding(false) + Self::metrics(Self::SIZE, cx).0 + 6. - BUBBLE_PADDING_Y).ceil().max(0.)
    }

    /// The room it keeps after the text's last line, or on a line of its own: a line of the text,
    /// so that it stands where the next one would.
    fn room(&self) -> TrailingRoom {
        TrailingRoom { width: px(self.width), gap: px(Self::GAP), below: px(ProseSet::REPLY.line) }
    }

    /// The time at the end of a bubble's inside, its baseline `baseline_above` over the bubble's bottom.
    fn element(&self, baseline_above: f32, cx: &App) -> Div {
        let (ascent, descent) = Self::metrics(Self::SIZE, cx);
        let baseline = (Self::LINE - ascent - descent) / 2. + ascent;
        div()
            .absolute()
            .right(px(BUBBLE_PADDING - self.after))
            .bottom(px((baseline_above - (Self::LINE - baseline)).round()))
            .h(px(Self::LINE))
            .line_height(px(Self::LINE))
            .text_size(Self::SIZE)
            .text_color(colors(cx).muted_stronger_foreground)
            .whitespace_nowrap()
            .child(self.words.clone())
    }
}

/// How a chat's cut message keeps its time clear of its button: how wide the bubble's inside is at
/// least, and the room under the button where the widest bubble can't hold both side by side.
#[derive(Default)]
struct BesideButton {
    least: f32,
    below: f32,
}

impl BesideButton {
    /// `end` is where the button's chevron ends in the bubble's inside, `widest` wide at most. A bubble
    /// that `holds` as much as the button and the time take without a gap stays as wide as it is.
    fn new(end: f32, time: &BubbleStamp, widest: f32, holds: impl FnOnce(f32) -> bool) -> Self {
        let needs = end + time.width;
        if needs > widest {
            return Self { least: 0., below: ProseSet::REPLY.line };
        }
        if holds(needs) {
            return Self::default();
        }
        Self { least: (end.ceil() + BubbleStamp::GAP + time.width).min(widest), below: 0. }
    }
}

/// The room between a long message's text and the button under it.
const MORE_GAP: f32 = 8.;
/// The button's light is this far from the bubble's sides, so that its words start where the
/// text's do.
const MORE_INSET: f32 = 6.;
/// The room between the button's light and the bubble's bottom.
const MORE_BELOW: f32 = 10.;

/// The message and the files of a bubble, as wide as they are up to the widest a bubble may be.
/// A `collapsible` message too long for it is cut, and wants a button under it that shows the
/// rest; says whether it does, and whether the bubble is one line of text, which a `footed` one,
/// with more under its text, never is, and the text as it is drawn. Unless it is cut, its last line
/// keeps the `trailing` room its time takes.
#[allow(clippy::too_many_arguments)]
fn bubble_content(
    model: &RowModel,
    message: Message,
    collapsible: bool,
    footed: bool,
    attachments: &[AttachedFile],
    color: Hsla,
    trailing: Option<TrailingRoom>,
    surface: Surface,
    quote: Option<Quoting>,
    ctx: &RowContext,
    window: &mut Window,
    cx: &mut App,
) -> (Div, bool, bool, Shown) {
    let text = message.text;
    let found = ctx.found.get(&model.row.id).map(|marks| marks.in_text(text, 0)).unwrap_or_default();
    let shown = with_skill_chips(message, cx);
    let sent = shown.sent(text);
    let found: Vec<(Range<usize>, bool)> =
        found.iter().filter_map(|(range, current)| Some((shown.moved(range)?, *current))).collect();
    let highlights: Vec<Highlighted> = match &model.row.kind {
        RowKind::User { highlights, .. } => highlights
            .iter()
            .filter_map(|mark| {
                let marks = Marks { ranges: vec![[mark.start, mark.len]], current: None };
                let (range, _) = marks.in_text(text, 0).into_iter().next()?;
                Some((shown.moved(&range)?, mark.id.clone().into()))
            })
            .collect(),
        _ => Vec::new(),
    };
    let has_files = !attachments.is_empty();
    let widest = bubble_widest(ctx.width - chat_face_room(ctx, cx)) - BUBBLE_PADDING * 2.;
    let cut = if collapsible { cut_height(&shown.text, widest, window) } else { None };
    let more = cut.is_some();
    let one_line = !footed && !has_files && !more && is_one_line(&shown.text, widest, trailing, cx);
    let shown_in = (matches!(model.row.kind, RowKind::User { .. }) && !model.is_pending())
        .then(|| ShownIn { item: model.row.item.clone(), row: model.row.id.clone() });
    let opens_attachment = has_files.then(|| {
        let (store, thread_id, files) = (ctx.store.clone(), ctx.thread_id.clone(), attachments.to_vec());
        let (shown_in, removed) = (shown_in.clone(), ctx.removed);
        Rc::new(move |index: usize, cx: &mut App| {
            crate::media::open_attached(&store, thread_id.as_deref(), &files, index, shown_in.clone(), removed, cx)
        }) as OpensAttachment
    });
    let bubble = div()
        .px(px(BUBBLE_PADDING))
        .pt(px(if has_files { BUBBLE_PADDING_Y } else { ChatText::of(one_line, cx).top }))
        .flex()
        .flex_col()
        .gap(px(if has_files && !text.is_empty() { 8. } else { 0. }))
        .when(has_files, |bubble| {
            let shown_in = shown_in.clone();
            bubble.child(crate::media::attached_files(
                &model.row.id,
                shown_in,
                ctx,
                attachments,
                widest,
                surface.in_box(),
                window,
                cx,
            ))
        })
        .when(!text.is_empty(), |bubble| {
            let id = format!("{}-text", model.row.id);
            let body = div().text_color(color).child(plain(
                &id,
                &shown.text,
                &shown.links,
                &shown.labels,
                &shown.faces,
                &highlights,
                &found,
                Some(&sent),
                color,
                Breaks::Bubble(trailing.filter(|_| !more)),
                row_key(&model.row.id),
                quote,
                opens_attachment,
                cx,
            ));
            let fade = || cut_fade(surface.color(colors(cx)));
            let body = match cut.filter(|_| !ctx.expanded.contains(&model.row.id)) {
                Some(height) => {
                    let over = if shown.labels.is_empty() { 0. } else { chip_over_text() };
                    body.relative().mt(px(-over)).pt(px(over)).max_h(px(over + height)).overflow_hidden().child(fade())
                }
                None => body,
            };
            bubble.child(body)
        });
    (bubble, more, one_line, shown)
}

/// How far a chip on a message's first line reaches over the text's top, in whole pixels, as layout
/// rounds to them.
fn chip_over_text() -> f32 {
    let line = ProseSet::REPLY.line;
    let (top, _) = crate::ui::skill_chip::box_span(px(-trim(theme::PROSE_SIZE, line)), px(line));
    f32::from(-top).max(0.).ceil()
}

/// Whether a line of a message's text is `width` wide or wider in a bubble's inside `widest` wide.
fn reaches(shown: &Shown, width: f32, widest: f32, window: &Window, cx: &App) -> bool {
    plain_parts(&shown.text).into_iter().any(|part| {
        let labels = shown.labels.iter().filter(|(label, _)| label.start >= part.start && label.end <= part.end);
        let labels: Vec<_> =
            labels.map(|(label, kind)| (label.start - part.start..label.end - part.start, *kind)).collect();
        let words = shown.text[part].to_string();
        let run = TextRun {
            len: words.len(),
            font: font(theme::UI_FONT, FontWeight::NORMAL, false),
            color: colors(cx).foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = with_skill_names(vec![run], &labels, &[], cx);
        let text = crate::ui::rich_text::RichText::with_runs("line", words, runs).skills(labels);
        text.fitted_width(theme::PROSE_SIZE.into(), px(widest), window) >= px(width)
    })
}

/// The widest a message's bubble may be in a column `width` wide: all of it but an avatar's room
/// at its left, up to most of the widest column. A group chat's are as wide as in a column
/// without its faces' room, as the Mac's are.
fn bubble_widest(width: f32) -> f32 {
    (width - AVATAR_SIDE - AVATAR_GAP).clamp(0., theme::CONTENT_WIDTH * 0.8)
}

/// The circle beside a message the user didn't write, in the bubble's colour, with the logo of
/// the agent that sent it in the agent's colour, or the face of the bot that asked it.
fn message_avatar(
    model: &RowModel,
    avatar: MessageAvatar,
    sender: &MessageSender,
    ctx: &RowContext,
) -> Option<AnyElement> {
    let id = format!("{}-avatar", model.row.id);
    if let RowKind::User { sender_bot: Some(bot), .. } = &model.row.kind {
        return Some(BotAvatar::new(id, bot.clone(), AVATAR_SIDE).into_any_element());
    }
    let agent = agent_of(avatar)?;
    let avatar = SenderAvatar::new(id, agent, sender.clone(), AVATAR_SIDE, ctx.store.clone(), ctx.thread_id.clone());
    Some(avatar.into_any_element())
}

/// What covers the end of a cut message: the bubble's colour, coming in to its bottom.
fn cut_fade(under: Hsla) -> Div {
    div().absolute().left_0().right_0().bottom_0().h(px(CUT_FADE_LINES * ProseSet::REPLY.line)).bg(linear_gradient(
        180.,
        linear_color_stop(under.opacity(0.), 0.),
        linear_color_stop(under, 1.),
    ))
}

/// Where a message's text, in a bubble `width` wide as `plain` lays it out, is cut: where the
/// line after its first `CUT_LINES` starts, when it has more than `CUT_PAST_LINES`.
fn cut_height(text: &str, width: f32, window: &Window) -> Option<f32> {
    let mut wrapper =
        window.text_system().line_wrapper(font(theme::UI_FONT, FontWeight::NORMAL, false), theme::PROSE_SIZE.into());
    let set = ProseSet::REPLY;
    let (mut lines, mut top, mut cut) = (0., -set.trim(), None);
    for part in plain_parts(text) {
        let words = &text[part];
        let line = words.trim_end_matches('\n');
        let step = if words.len() > line.len() { set.paragraph - 2. * set.trim() } else { 0. };
        let fragments = [LineFragment::text(line)];
        let count = (1 + wrapper.wrap_line(&fragments, px(width), IndentAdjustment::NoIndent).count()) as f32;
        if cut.is_none() && lines + count >= CUT_LINES {
            cut = Some(top + (CUT_LINES - lines) * set.line);
        }
        lines += count;
        if lines > CUT_PAST_LINES {
            return cut;
        }
        top += count * set.line + step;
    }
    None
}

/// The button under a long message that shows the rest of it, or cuts it again. Its press takes
/// the strip from the text down to the bubble's edge.
fn more_button(model: &RowModel, ctx: &RowContext) -> ActionButton {
    let open = ctx.expanded.contains(&model.row.id);
    let view = ctx.view.clone();
    let row_id = model.row.id.clone();
    let title = if open { "Show Less" } else { "Show More" };
    ActionButton::new(ElementId::Name(format!("{row_id}-more").into()), title)
        .ghost()
        .prose()
        .expands(open)
        .padding(BUBBLE_PADDING - MORE_INSET)
        .surface(Surface::Bubble)
        .stretches()
        .margin(Edges { top: MORE_GAP, left: MORE_INSET, bottom: MORE_BELOW, right: MORE_INSET })
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |view, cx| view.toggle_expanded(&row_id, cx));
        })
}

/// How long a message is on its way before it shows as not yet taken: a send that goes through in
/// that time lands as it is, without a flash.
const SLOW_SEND: f64 = 1.;

/// Whether a message sent at `at` has been on its way long enough to dim. Until then the window
/// draws again, to dim it on time.
fn slow_send(at: f64, window: &mut Window) -> bool {
    let slow = crate::models::now() - at >= SLOW_SEND;
    if !slow {
        window.request_animation_frame();
    }
    slow
}

/// A message of the user: a bubble against the column's right edge, as wide as its text, with
/// the images and files it came with above the text, and when it was sent under it.
#[allow(clippy::too_many_arguments)]
fn user_row(
    model: &RowModel,
    message: Message,
    attachments: &[AttachedFile],
    at: f64,
    collapsible: bool,
    avatar: MessageAvatar,
    sender: &MessageSender,
    ctx: &RowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let c = colors(cx);
    let text = message.text;
    let copied_text = text.to_string();
    let chat = is_chat(ctx, cx);
    let sent = chat.then(|| BubbleStamp::new(at, cx));
    let dimmed = model.is_pending() && slow_send(at, window);
    let trailing = sent.as_ref().map(|sent| sent.room());
    let (bubble, more, one_line, shown) = bubble_content(
        model,
        message,
        collapsible,
        false,
        attachments,
        c.foreground,
        trailing,
        Surface::Bubble,
        quoting(model, ctx, cx).filter(|_| !model.is_pending()),
        ctx,
        window,
        cx,
    );
    let widest = bubble_widest(ctx.width - chat_face_room(ctx, cx));
    let button = more.then(|| more_button(model, ctx));
    let beside = button.as_ref().zip(sent.as_ref()).map_or_else(BesideButton::default, |(button, sent)| {
        let end = button.natural_width(window, cx) - BUBBLE_PADDING * 2.;
        let inside = widest - BUBBLE_PADDING * 2.;
        BesideButton::new(end, sent, inside, |width| {
            crate::media::attached_files_width(attachments, inside) >= width
                || reaches(&shown, width, inside, window, cx)
        })
    });
    let bottom = if text.is_empty() {
        BUBBLE_PADDING_Y + sent.as_ref().map_or(0., |_| BubbleStamp::below_box(cx))
    } else if more {
        beside.below
    } else {
        ChatText::of(one_line, cx).bottom
    };
    // A cut message's time stands on its button's line, where that has room for it.
    let stamp_baseline = if more && beside.below == 0. {
        let button = ControlSize::Regular;
        MORE_BELOW + button.height() - crate::ui::control::prose_baseline(button, cx)
    } else {
        chat_ink_padding(one_line)
    };
    let least =
        sent.as_ref().map_or(0., |sent| sent.width.min(widest - BUBBLE_PADDING * 2.)).max(12.).max(beside.least);
    // In a chat a reply that starts with work keeps no room above it, so the message keeps it.
    let work_below = matches!(model.row.kind, RowKind::User { work_below: true, .. });
    let after_own = matches!(model.row.kind, RowKind::User { after_own: true, .. });
    div()
        .pt(px(match (chat, model.row.under_line, after_own) {
            (true, true, _) => 0.,
            (true, false, true) => CHAT_RUN_GAP,
            (true, false, false) => CHAT_SPEAKER_GAP,
            (false, ..) => 14.,
        }))
        .pb(px(if !chat {
            25.
        } else if work_below {
            CHAT_SPEAKER_GAP
        } else {
            0.
        }))
        .flex()
        .flex_col()
        .items_end()
        .child(
            div()
                .w_full()
                .flex()
                .justify_end()
                .items_start()
                .gap(px(AVATAR_GAP))
                .children(message_avatar(model, avatar, sender, ctx))
                .child(
                    bubble
                        .relative()
                        .children(button.map(|button| div().flex().mx(px(-BUBBLE_PADDING)).child(button)))
                        .children(sent.map(|sent| sent.element(stamp_baseline, cx)))
                        .max_w(px(widest))
                        .min_w(px(least + BUBBLE_PADDING * 2.))
                        .pb(px(bottom))
                        .bg(c.bubble)
                        .rounded(px(BUBBLE_RADIUS))
                        .children(bubble_light(model, ctx, cx))
                        .when(dimmed, |bubble| bubble.opacity(0.6)),
                ),
        )
        .when(!chat, |row| {
            let copy = meta_copy_button(&model.row.id, "Copy message", ctx, move |cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied_text.clone()))
            });
            let reply = reply_button(model, ctx).filter(|_| !model.is_pending());
            let buttons = std::iter::once(copy).chain(reply).collect();
            row.child(div().w_full().mt(px(4.)).child(message_meta(&model.row.id, stamp(at), true, buttons, ctx, cx)))
        })
        .into_any_element()
}

/// The room above and below a waiting message; under a row that keeps the gap above it, none above.
const QUEUED_ROOM: f32 = 14.;

/// The room above a waiting message: in a chat a user's message's, none under a row that keeps it.
fn queued_above(row: &Row, chat: bool) -> f32 {
    match (row.under_line, chat, &row.kind) {
        (true, ..) => 0.,
        (false, false, _) => QUEUED_ROOM,
        (false, true, RowKind::Queued { after_own: true, .. }) => CHAT_RUN_GAP,
        (false, true, _) => CHAT_SPEAKER_GAP,
    }
}

/// How a message waits for the agent.
struct Waits<'a> {
    status: &'a str,
    /// The model it switches the thread to.
    switches_to: Option<&'a HandoffLabel>,
    /// What the button that gives it to the agent now says, unless the turn has to end first.
    sends: Option<&'static str>,
}

/// The model a queued message switches the thread to, over the message: an arrow, the agent's logo
/// and the model's name, as the line across the transcript will name it.
fn switch_label(to: &HandoffLabel, cx: &App) -> Div {
    let c = colors(cx);
    let size = ControlSize::Small;
    let logo = size.symbol();
    let mark = GatewayMark::of(to.gateway, to.pinned);
    let line = (f32::from(Pixels::from(TextSize::Xs)) * theme::LINE_HEIGHT).round();
    let beside_first_line =
        |icon: AnyElement| div().flex_none().h(px(line)).flex().items_center().child(icon).into_any_element();
    let words = |words: &str| div().min_w_0().text_balance().child(SharedString::from(words.to_string()));
    let account = to.account.as_ref().map(|account| {
        let dot = div().flex_none().text_color(c.muted_stronger_foreground).child(" · ");
        [dot, words(account)]
    });
    div()
        .px(px(BUBBLE_PADDING))
        .py(px(12.))
        .relative()
        .child(dashed_divider(QUEUED_DASH, c.border_accent))
        .flex()
        .items_start()
        .gap(px(size.gap()))
        .text_size(TextSize::Xs)
        .line_height(px(line))
        .text_color(c.foreground)
        .child(beside_first_line(
            icons::symbol("arrow-right", size.small_symbol()).text_color(c.muted_foreground).into_any_element(),
        ))
        .child(beside_first_line(crate::ui::logos::agent_icon(to.agent, logo, cx).into_any_element()))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .child(words(&to.label))
                .when(mark.shown(), |line| line.child(crate::ui::gateway_mark_after(mark, TextSize::Xs, logo)))
                .children(account.into_iter().flatten()),
        )
}

/// A message that waits for the agent: what it says, how it waits, and the buttons that steer
/// the turn with it or take it back into the composer. It stands where the user's messages do,
/// dotted around instead of filled, and as close to the others in a chat.
fn queued_row(
    model: &RowModel,
    shown: Message,
    attachments: &[AttachedFile],
    Waits { status, switches_to, sends }: Waits,
    ctx: &RowContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let c = colors(cx);
    let chat = is_chat(ctx, cx);
    // The buttons are this far from the bubble's right and bottom, this far from the message,
    // and a click this far above them still presses them.
    let (margin, gap, reach) = (10., 18., 4.);
    let button_height = RowButton::METRICS.height();
    let status_line = (f32::from(Pixels::from(TextSize::Xs)) * theme::LINE_HEIGHT).round();
    let pending = model.is_pending();
    let message = model.row.item.clone();
    let (steer, edit) = (ctx.store.clone(), ctx.store.clone());
    let (steer_id, edit_id) = (message.clone(), message.clone());
    let thread_id = ctx.thread_id.clone().unwrap_or_default();
    let (steer_thread, edit_thread) = (thread_id.clone(), thread_id);
    let foot = div()
        .pt(px(gap - reach))
        .pl(px(BUBBLE_PADDING))
        .flex()
        .items_end()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .mt(px(reach))
                .mb(px(margin))
                .min_h(px(button_height))
                .pr(px(17.))
                .flex()
                .items_center()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .child(
                            div()
                                .w(px(IconSize::Sm.side()))
                                .h(px(status_line))
                                .flex_none()
                                .flex()
                                .items_center()
                                .child(icons::symbol("clock", IconSize::Sm).text_color(c.muted_foreground)),
                        )
                        .child(
                            div()
                                .ml(px(6.))
                                .min_w_0()
                                .text_size(TextSize::Xs)
                                .line_height(px(status_line))
                                .text_color(c.muted_foreground)
                                .text_balance()
                                .child(status.to_string()),
                        ),
                ),
        )
        .children(sends.map(|sends| {
            let tip = if sends == "Steer" { "Send as a steer instead" } else { "Send it now" };
            RowButton::new(SharedString::from(format!("steer-{message}")), sends, tip)
                .bordered()
                .radius(QUEUED_RADIUS - margin)
                .height(button_height + reach + margin)
                .insets(edges(reach, 3., margin, 3.))
                .on_click(move |_, _, cx| {
                    if pending {
                        return;
                    }
                    steer.update(cx, |store, cx| {
                        store.send_now(&steer_thread, &steer_id);
                        cx.notify();
                    })
                })
        }))
        .child(
            RowButton::new(SharedString::from(format!("edit-{message}")), "Edit", "Edit in the composer")
                .bordered()
                .radius(QUEUED_RADIUS - margin)
                .height(button_height + reach + margin)
                .insets(edges(reach, 3., margin, margin))
                .on_click(move |_, _, cx| {
                    if pending {
                        return;
                    }
                    edit.update(cx, |store, cx| {
                        store.take_back(&edit_thread, &edit_id);
                        cx.notify();
                    })
                }),
        );
    div()
        .pt(px(queued_above(&model.row, chat)))
        .pb(px(if chat { 0. } else { QUEUED_ROOM }))
        .flex()
        .justify_end()
        .child(
            div()
                .relative()
                .max_w(px(bubble_widest(ctx.width)))
                .rounded(px(QUEUED_RADIUS))
                .flex()
                .flex_col()
                .child(dashed_outline(QUEUED_RADIUS, QUEUED_DASH, c.border_accent))
                .children(switches_to.map(|to| switch_label(to, cx)))
                .child(
                    bubble_content(
                        model,
                        shown,
                        false,
                        true,
                        attachments,
                        c.muted_foreground,
                        None,
                        Surface::Secondary,
                        None,
                        ctx,
                        window,
                        cx,
                    )
                    .0,
                )
                .child(foot),
        )
        .into_any_element()
}

/// A code block of a reply.
/// The room a row keeps above and below what it shows, apart from other rows: a prose row's around
/// its text, a code row's around its box.
pub fn content_insets(model: &RowModel, ctx: &RowContext, cx: &App) -> (f32, f32) {
    match &model.row.kind {
        RowKind::Prose { .. } => {
            let ends_in_code =
                model.prose.as_ref().is_some_and(|prose| matches!(prose.blocks.last(), Some(ProseBlock::Code(_))));
            (PROSE_ABOVE + model.above(), PROSE_GAP + if ends_in_code { CODE_BELOW } else { 0. })
        }
        RowKind::Code { .. } => box_margins(CODE_ROW_ABOVE, CODE_ROW_BELOW, ctx, cx),
        _ => (0., 0.),
    }
}

fn code_row(model: &RowModel, language: &str, code: &str, ctx: &RowContext, cx: &App) -> AnyElement {
    let code = CodeBox {
        language: language.to_string(),
        code: code.to_string().into(),
        spans: model.code_spans.clone(),
        indent: 0.,
        source: 0,
    };
    let key = row_key(&model.row.id);
    let (above, below) = box_margins(CODE_ROW_ABOVE, CODE_ROW_BELOW, ctx, cx);
    div()
        .pt(px(above))
        .pb(px(below))
        .max_w(px(box_width(ctx, cx)))
        .child(
            code_box(
                &model.row.id,
                &code,
                false,
                key,
                copy_code(&model.row.id, &code.code, ctx),
                Surface::Background,
                ctx.found.get(&model.row.id),
                cx,
            )
            .mb(px(0.)),
        )
        .into_any_element()
}

/// What a row of a tool call, a group of them, thinking, or a turn's fold shows on its line.
struct ToolLine {
    /// None for a fold, which heads its turn, so its words start where the icons of the turn's work do.
    symbol: Option<&'static str>,
    verb: String,
    target: String,
    /// The verb is questions the agent asked the user and the target their answers, which stand out.
    asks: bool,
    failed: bool,
    running: bool,
    started_at: Option<f64>,
    /// It opens: a detail here, or the rows of a group or a fold.
    opens: bool,
    open: bool,
}

/// What opening a question shows: each question over its answer, which stands in under it.
fn answers(tool: &Tool, c: &Colors) -> Div {
    let skipped = tool.status == ToolStatus::Failed;
    div().flex().flex_col().gap(px(10.)).text_size(TextSize::Sm).line_height(px(19.)).children(tool.asked.iter().map(
        |asked| {
            let answer = asked.answer.clone().or_else(|| skipped.then(|| "Skipped".to_string()));
            let color = if asked.answer.is_some() { c.foreground } else { c.muted_stronger_foreground };
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(c.muted_foreground).child(asked.question.clone()))
                .when_some(answer, |pair, answer| pair.child(div().ml(px(12.)).text_color(color).child(answer)))
        },
    ))
}

/// The box under an open tool row, with its detail. It starts where the row's title does.
fn detail_box(inset: f32, detail: impl IntoElement, cx: &App) -> Div {
    bare_detail_box(inset, cx).px(px(12.)).py(px(8.)).child(detail)
}

/// The box without room around what it holds, as the parts of a tool call have their own.
fn bare_detail_box(inset: f32, cx: &App) -> Div {
    div()
        .ml(px(inset + IconSize::Md.side() + TOOL_ICON_GAP))
        .mt(px(3.))
        .mb(px(6.))
        .bg(colors(cx).background_secondary)
        .rounded(px(Radius::MD))
}

/// What opening a tool call shows: its parts, one under the other.
fn detail_parts(
    row_id: &str,
    tool: &Tool,
    width: f32,
    ctx: &RowContext,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let last = tool.parts.len().saturating_sub(1);
    let mut parts = Vec::new();
    for (index, part) in tool.parts.iter().enumerate() {
        let id = part_id(row_id, index);
        let (view, toggled, row) = (ctx.view.clone(), id.clone(), row_id.to_string());
        let part_ctx = PartContext {
            key: row_key(row_id),
            width,
            open: ctx.expanded.contains(&id),
            running: tool.status == ToolStatus::Running,
            first: index == 0,
            last: index == last && tool.images.is_empty(),
            toggle: Rc::new(move |cx| {
                let _ = view.update(cx, |view, cx| view.toggle_part(&toggled, &row, cx));
            }),
            id,
        };
        parts.push(tool_part(part, &part_ctx, window, cx));
    }
    parts
}

/// How far the light of a tool's row reaches past its sides.
const TOOL_BLEED: f32 = (TOOL_ROW_HEIGHT - 2. - 16.) / 2.;

/// The line of a turn's fold beside the name of the member whose turn it is, whose words start
/// `TOOL_BLEED` in.
pub fn fold_beside_name(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
    (tool_row(model, ctx, window, cx), TOOL_BLEED)
}

/// A tool call or the agent's thinking: one line, which opens to show the detail. A running
/// call's title is all muted, so the band of light shows on every part of it.
fn tool_row(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let c = colors(cx);
    let row_id = model.row.id.clone();
    let expanded_here = ctx.expanded.contains(&row_id);
    // A chat's fold is one small line, its words close under its answer and starting where its
    // bubble's text does.
    let chat_fold = matches!(model.row.kind, RowKind::Fold { .. }) && is_chat(ctx, cx);
    let closer = if chat_fold && model.row.under_bubble { CHAT_FOLD_CLOSER } else { 0. };
    let closed_closer = if matches!(model.row.kind, RowKind::Fold { open: false, .. }) { closer } else { 0. };
    let beside_name = chat_fold && model.row.at_name.is_some();
    let inset = if model.row.nested {
        24.
    } else if beside_name {
        0.
    } else if chat_fold {
        BUBBLE_PADDING
    } else {
        0.
    };
    let mut detail: Option<Div> = None;
    let line = match &model.row.kind {
        RowKind::Tool { tool } => {
            let asks = !tool.asked.is_empty();
            if expanded_here && asks {
                detail = Some(detail_box(inset, answers(tool, c), cx));
            } else if expanded_here {
                let width = ctx.width - inset - IconSize::Md.side() - TOOL_ICON_GAP;
                let parts = detail_parts(&row_id, tool, width, ctx, window, cx);
                let images: Vec<AnyElement> = tool
                    .images
                    .iter()
                    .enumerate()
                    .map(|(index, image)| {
                        let shown = crate::media::Shown {
                            key: &format!("{row_id}-{index}"),
                            media: &image.media,
                            video: false,
                            width: image.width,
                            height: image.height,
                            size: image.size,
                            alt: "",
                            name: &image.name,
                            poster: None,
                            radius: Radius::SM,
                            shown_in: None,
                        };
                        crate::media::picture_box(shown, ctx, window, cx)
                    })
                    .collect();
                let pictures = (!images.is_empty())
                    .then(|| div().flex().flex_col().gap(px(10.)).px(px(12.)).py(px(8.)).children(images));
                detail = Some(bare_detail_box(inset, cx).children(parts).children(pictures));
            }
            ToolLine {
                symbol: Some(icons::tool_symbol(tool.icon)),
                verb: tool.verb.clone(),
                target: tool.target.clone(),
                asks,
                failed: tool.status == ToolStatus::Failed,
                // A call whose server is out of reach has no start: it may not run anymore.
                running: tool.status == ToolStatus::Running && tool.started_at.is_some(),
                started_at: tool.started_at,
                opens: asks || !tool.parts.is_empty() || !tool.images.is_empty(),
                open: false,
            }
        }
        RowKind::Thinking { prose } => {
            if let Some(prepared) = model.prose.as_ref().filter(|_| expanded_here) {
                let copy = |id: &str, code: &SharedString| copy_code(id, code, ctx);
                let thought = prose_blocks(
                    &format!("{row_id}-detail"),
                    prepared,
                    ProseLook::Thought,
                    None,
                    None,
                    row_key(&row_id),
                    &copy,
                    None,
                    Surface::Secondary,
                    c.background_secondary,
                    ctx.width - inset - IconSize::Md.side() - TOOL_ICON_GAP - 24.,
                    None,
                    window,
                    cx,
                );
                detail = Some(detail_box(inset, thought, cx));
            }
            ToolLine {
                symbol: Some("brain"),
                verb: "Thought".into(),
                target: String::new(),
                asks: false,
                failed: false,
                running: false,
                started_at: None,
                opens: !prose.text.is_empty(),
                open: false,
            }
        }
        RowKind::Group { title, target, icon, running, failed, open, started_at } => ToolLine {
            symbol: Some(icons::tool_symbol(icon)),
            verb: title.clone(),
            target: target.clone(),
            asks: false,
            failed: *failed,
            running: *running,
            started_at: *started_at,
            opens: true,
            open: *open,
        },
        RowKind::Fold { duration_ms, stopped, open, live, .. } => ToolLine {
            symbol: None,
            verb: live.as_ref().map_or_else(|| fold_label(*stopped, *duration_ms), live_label),
            target: String::new(),
            asks: false,
            failed: false,
            running: live.as_ref().is_some_and(|live| !live.waits),
            started_at: None,
            opens: true,
            open: *open,
        },
        _ => return div().into_any_element(),
    };
    let toggles_in_core = matches!(model.row.kind, RowKind::Group { .. } | RowKind::Fold { .. });
    let started = match model.row.kind {
        RowKind::Fold { at, .. } if !chat_fold => Some(at),
        _ => None,
    };
    let chevron_open = if toggles_in_core { line.open } else { expanded_here };
    let above = model.above();
    let gap_below = model.row.gap_below && is_chat(ctx, cx);

    let gap = if line.asks { "  " } else { " " };
    let mut text = if line.target.is_empty() { line.verb.clone() } else { format!("{}{gap}", line.verb) };
    // Digits of one width, so that the words after a running turn's time stay where they are.
    let verb_font = match model.row.kind {
        RowKind::Fold { live: Some(_), .. } => digits_font(FontWeight::NORMAL),
        _ => font(theme::UI_FONT, FontWeight::NORMAL, false),
    };
    let mut runs = vec![run(text.len(), verb_font, c.muted_stronger_foreground)];
    if line.asks && !line.target.is_empty() {
        let answer_color = if line.failed { c.muted_foreground } else { c.foreground };
        runs.push(run(line.target.len(), font(theme::UI_FONT, FontWeight::NORMAL, false), answer_color));
        text.push_str(&line.target);
    }
    let mut words = TailLine::new(text, runs);
    if !line.asks && !line.target.is_empty() {
        let target_color = if line.failed {
            c.destructive
        } else if line.running {
            c.muted_stronger_foreground
        } else {
            c.muted_foreground
        };
        let target_run = run(line.target.len(), font(theme::mono_font(), FontWeight::NORMAL, false), target_color);
        words = words.ending(line.target.clone(), target_run, px(TOOL_TARGET_TEXT));
    }
    let title = div().min_w_0().pr(px(4.)).text_size(TOOL_TEXT).overflow_hidden();
    let title: AnyElement = if line.running {
        title
            .child(Shimmer::over(SharedString::from(format!("{row_id}-shine")), words, c.foreground))
            .into_any_element()
    } else {
        title.child(words).into_any_element()
    };

    let view = ctx.view.clone();
    let click_id = row_id.clone();
    // The header reaches past the row's sides by as much room as its icon has above it, so that
    // what it lights up stands out while the icon lines up with the text. It ends as far past the
    // last thing on it as it starts before the icon, and a point further past the chevron.
    let bleed = TOOL_BLEED;
    let elapsed_shown = line.started_at.is_some();
    let end = if elapsed_shown {
        bleed
    } else if line.opens {
        5.5 + bleed - 7.
    } else {
        bleed
    };
    let header = div()
        .id(SharedString::from(format!("{row_id}-header")))
        .flex_none()
        .max_w_full()
        .ml(px(if beside_name { 0. } else { inset - bleed }))
        .mt(px(if beside_name {
            0.
        } else if chat_fold {
            chat_fold_top(model.row.under_line, cx) - closer
        } else {
            1. + above
        }))
        // The end of a turn's work in a chat keeps the gap under its words, as far as the next
        // speaker's bubble stands from one above it.
        .mb(px(closed_closer
            + if beside_name {
                0.
            } else if gap_below && detail.is_none() {
                tool_baseline(cx) + CHAT_SPEAKER_GAP - (TOOL_ROW_HEIGHT - 2.)
            } else {
                1.
            }))
        .h(px(TOOL_ROW_HEIGHT - 2.))
        .pl(px(bleed))
        .pr(px(end))
        .rounded(px(Radius::SM))
        .when(line.opens, |header| header.hover(|header| header.bg(c.background_accent_larger)))
        .flex()
        .items_center()
        .when_some(line.symbol, |header, symbol| {
            header.child(
                div()
                    .size(px(IconSize::Md.side()))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::symbol(symbol, IconSize::Md).text_color(c.muted_stronger_foreground)),
            )
        })
        .child(
            div()
                .when(line.symbol.is_some(), |title| title.ml(px(TOOL_ICON_GAP)))
                .flex()
                .items_center()
                .min_w_0()
                .child(title),
        )
        .when(line.opens, |header| {
            header.child(
                div().ml(px(2.)).w(px(IconSize::Xs.side())).flex_none().flex().justify_center().child(
                    icons::symbol(if chevron_open { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                        .text_color(c.muted_stronger_foreground),
                ),
            )
        })
        .when_some(line.started_at, |header, started| {
            header.child(
                div()
                    .ml(px(if line.opens { 6. } else { 2. }))
                    .flex_none()
                    .text_size(TOOL_TEXT)
                    .text_color(c.muted_stronger_foreground)
                    .whitespace_nowrap()
                    .child(StyledText::new(elapsed(started)).with_runs(vec![run(
                        elapsed(started).len(),
                        digits_font(FontWeight::NORMAL),
                        c.muted_stronger_foreground,
                    )])),
            )
        })
        .when(line.opens, |header| {
            header.on_click(move |_, _, cx| {
                if toggles_in_core {
                    let _ = view.update(cx, |view, cx| view.toggle_in_core(&click_id, cx));
                    return;
                }
                let _ = view.update(cx, |view, cx| view.toggle_expanded(&click_id, cx));
            })
        });

    let Some(started) = started else {
        let detail = detail.map(|detail| if gap_below { detail.mb(px(CHAT_SPEAKER_GAP)) } else { detail });
        return div().flex().flex_col().child(header.self_start()).children(detail).into_any_element();
    };
    // A fold heads its turn: when the turn started is at its right while the pointer is over it,
    // and a rule under it sets it off what it stands for.
    let time = div()
        .mt(px(1. + above))
        .h(px(TOOL_ROW_HEIGHT - 2.))
        .flex()
        .items_center()
        .text_size(TextSize::Xs)
        .text_color(c.muted_stronger_foreground)
        .whitespace_nowrap()
        .child(stamp(started));
    let shown = ctx.meta_shown(&row_id);
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                .child(header)
                .child(div().flex_1())
                .child(fade_meta(&row_id, shown, false, time, ctx)),
        )
        .child(fold_rule(cx))
        .into_any_element()
}

/// What a finished turn's fold says. A turn cut off before its end was known may have failed, so
/// its fold doesn't say that it is done.
fn fold_label(stopped: bool, duration_ms: Option<u64>) -> String {
    if !stopped && duration_ms.is_none() { "Worked".into() } else { turn_label(stopped, duration_ms) }
}

/// What the fold of a chat's running turn says: "Working for 12s · Running report.py".
fn live_label(live: &Live) -> String {
    if live.waits {
        return live.words.clone();
    }
    let time = match live.since {
        Some(since) => format!("{} for {}", live.words, elapsed(since)),
        None => format!("{}…", live.words),
    };
    if live.now.is_empty() { time } else { format!("{time} · {}", live.now) }
}

/// The line under a fold, and under what an open one shows.
fn fold_rule(cx: &App) -> impl IntoElement {
    div().my(px(FOLD_RULE_GAP)).h(px(1.)).bg(colors(cx).border)
}

const AGENT_ROW_HEIGHT: f32 = 50.;
/// How far a row in a group's card stands in from the card's sides.
const CARD_PADDING: f32 = 8.;
/// How far the light of an agent's row reaches past its sides, so that the avatar lines up with
/// the text.
const AGENT_BLEED: f32 = 6.;
/// How far the light of an agent's row stands in from its top and bottom, half the room between
/// two lights.
const LIGHT_GAP: f32 = 2.;
/// How far in from the card's border a row in it lights, on every side.
const CARD_LIGHT: f32 = 4.;
/// The room above a group's card and under it, which its border stands in from by what the light
/// leaves at the card's ends.
const CARD_ABOVE: f32 = 4. + CARD_LIGHT - LIGHT_GAP;
const CARD_BELOW: f32 = 10. + CARD_LIGHT - LIGHT_GAP;

/// The second line of an agent's row: what it runs on, with the gateway's symbol after the model
/// where it runs through the gateway, then what it does or said.
fn agent_line(agent: &AgentRow) -> Div {
    let runs_on = crate::models::on_server(&agent.runs_on, agent.server.as_deref());
    let said = if agent.detail.is_empty() && runs_on.is_empty() { &agent.label } else { &agent.detail };
    crate::ui::proxied_line(&runs_on, GatewayMark::of(agent.gateway, agent.pinned), said, TextSize::Xs)
}

/// When the thread's agent was told, for what it was told; else how long the agent has worked
/// while it works, or worked in all.
fn agent_time(agent: &AgentRow) -> String {
    if let Some(at) = agent.at {
        return stamp(at);
    }
    if matches!(agent.state, AgentState::Working | AgentState::Waiting) {
        return elapsed(agent.started_at);
    }
    agent.duration_ms.map(duration).unwrap_or_default()
}

/// An agent's row and a group's: the avatar, two lines of text, then the time and the chevron.
/// `chevron` is the way it points, or none for a row that doesn't open, which keeps its room so that
/// the times of a card's rows line up.
fn agent_line_box(
    avatar: impl IntoElement,
    title: Div,
    line: Div,
    time: String,
    chevron: Option<bool>,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let time = (!time.is_empty()).then(|| {
        let runs = vec![run(time.len(), digits_font(FontWeight::NORMAL), c.muted_stronger_foreground)];
        div().pr(px(4.)).text_size(TextSize::Xs).whitespace_nowrap().child(StyledText::new(time).with_runs(runs))
    });
    div()
        .relative()
        .h(px(AGENT_ROW_HEIGHT))
        .flex()
        .items_center()
        .child(avatar)
        .child(
            div()
                .ml(px(10.))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(title.h(px(18.)).line_height(px(18.)).flex().items_center().overflow_hidden())
                .child(line.h(px(16.)).line_height(px(16.)).text_size(TextSize::Xs).truncate()),
        )
        .child(div().ml(px(12.)).flex_none().children(time))
        .child(
            div().ml(px(6.)).size(px(IconSize::Xs.side())).flex_none().flex().items_center().justify_center().children(
                chevron.map(|open| {
                    icons::symbol(if open { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                        .text_color(c.muted_stronger_foreground)
                }),
            ),
        )
}

/// An agent the thread's agent started, or what it was told of one: its avatar, its title and
/// word, then what it runs on and does or said, and how long it worked. A click opens it: its
/// thread, or what it did. In the card of an open group it lies on the card, of which each row
/// draws its own part.
fn agent_row(model: &RowModel, agent: &AgentRow, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let group: SharedString = format!("{}-agent", model.row.id).into();
    let place = agent.card;
    let lines_up = lines_up_with_bubbles(model, ctx, cx);
    let inset = match (place, lines_up) {
        (Some(_), _) => CARD_PADDING,
        (None, true) => BUBBLE_PADDING,
        (None, false) => 0.,
    };
    let above = if place == Some(CardPlace::First) { CARD_ABOVE } else { 0. };
    let below = if place == Some(CardPlace::Last) { CARD_BELOW } else { 0. };
    let overhang = Radius::LG + 1.;
    let ends = CARD_LIGHT - LIGHT_GAP;
    let card = place.map(|place| {
        let (top, bottom) = match place {
            CardPlace::First => (CARD_ABOVE - ends, -overhang),
            CardPlace::Middle => (-overhang, -overhang),
            CardPlace::Last => (-overhang, CARD_BELOW - ends),
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(top))
            .bottom(px(bottom))
            .bg(c.card)
            .border_1()
            .border_color(c.border_card)
            .rounded(px(Radius::LG))
    });
    // In a card the light keeps as far from the card's border as from the next row's light, in the
    // card's accent.
    let side = match (place, lines_up) {
        (Some(_), _) => CARD_LIGHT,
        (None, true) => 0.,
        (None, false) => -AGENT_BLEED,
    };
    let light = Highlight::new().radius(Radius::MD).inset(edges(above + LIGHT_GAP, side, below + LIGHT_GAP, side));
    let light = if place.is_some() { light.fill(c.card_accent) } else { light };
    let avatar = crate::ui::AgentAvatar::new(agent.agent).state(agent.state).bot(agent.bot.clone());
    let label_color =
        if agent.state.flagged() { crate::ui::agent_avatar::state_color(agent.state, c) } else { c.muted_foreground };
    let title = div()
        .gap(px(6.))
        .child(
            div()
                .flex_shrink_0()
                .max_w_full()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child(agent.title.clone()),
        )
        .when_some(agent.role.clone(), |title, role| {
            title.child(
                div().min_w_0().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).truncate().child(role),
            )
        })
        .when(agent.flagged, |title| {
            title.child(
                div()
                    .min_w_0()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(label_color)
                    .truncate()
                    .child(agent.label.clone()),
            )
        });
    let failed = agent.state == AgentState::Failed;
    let line = agent_line(agent).text_color(if failed { c.destructive } else { c.muted_foreground });
    let (store, item, thread) = (ctx.store.clone(), model.row.item.clone(), agent.thread.clone());
    let (side_chat, server_id) = (ctx.side_chat.clone(), agent.server_id.clone());
    let bot = agent.bot.as_ref().map(|bot| bot.bot_id.clone());
    let row = div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .pt(px(above))
        .pb(px(below))
        .px(px(inset))
        .when(place.is_some(), |row| row.overflow_hidden())
        .children(card)
        .when(agent.opens, |row| row.child(light.render(group, cx)))
        .child(agent_line_box(avatar, title, line, agent_time(agent), agent.opens.then_some(false), cx))
        .when(agent.opens, |row| {
            row.on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    match (&thread, &side_chat) {
                        _ if let Some(bot_id) = &bot => store.open_bot_of_agent(server_id.as_deref(), bot_id, cx),
                        (Some(thread), _) => match &server_id {
                            Some(server_id) => store.open_thread_on(server_id, thread, cx),
                            None => store.open_started_thread(thread, cx),
                        },
                        (None, Some(side_chat)) => {
                            store.open_side_chat_as_thread(side_chat, cx);
                            store.show_agent(item.clone(), cx);
                        }
                        (None, None) => store.show_agent(item.clone(), cx),
                    }
                    cx.notify();
                })
            })
        });
    agent_room(row, model, lines_up, ctx, cx)
}

/// In a chat, outside a fold, an agent's row lines up with the bubbles: it is as wide as theirs,
/// its light is their box, and what it shows stands in as far as their text.
fn lines_up_with_bubbles(model: &RowModel, ctx: &RowContext, cx: &App) -> bool {
    is_chat(ctx, cx) && !model.row.in_fold
}

/// An agent's row in the room it keeps: a run's gap above it right under a bubble, and as wide as
/// the bubbles where it lines up with them.
fn agent_room(row: impl IntoElement, model: &RowModel, lines_up: bool, ctx: &RowContext, cx: &App) -> AnyElement {
    div()
        .pt(px(if model.row.under_bubble { CHAT_RUN_GAP } else { 0. }))
        .when(lines_up, |room| room.max_w(px(box_width(ctx, cx))))
        .child(row)
        .into_any_element()
}

/// Agents started one after the other: their avatars side by side, how many and how they are
/// doing, and how long they have worked. A click opens it into a card of their rows.
fn agents_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let RowKind::Agents { title, summary, avatars, more, started_at, duration_ms, open } = &model.row.kind else {
        return div().into_any_element();
    };
    let c = colors(cx);
    let group: SharedString = format!("{}-agents", model.row.id).into();
    let avatars = crate::ui::AgentAvatars::new(avatars.iter().map(|avatar| avatar.agent).collect(), *more);
    let title = div()
        .text_size(TextSize::Sm)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c.foreground)
        .child(div().min_w_0().truncate().child(title.clone()));
    let line = div().child(summary_text(summary, c));
    let time = match started_at {
        Some(started) => elapsed(*started),
        None => duration_ms.map(duration).unwrap_or_default(),
    };
    let (view, row_id) = (ctx.view.clone(), model.row.id.clone());
    let lines_up = lines_up_with_bubbles(model, ctx, cx);
    let (inset, side) = if lines_up { (BUBBLE_PADDING, 0.) } else { (0., -AGENT_BLEED) };
    let row = div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(inset))
        .child(crate::ui::highlight(group, Radius::MD, edges(2., side, 2., side), false, cx))
        .child(agent_line_box(avatars, title, line, time, Some(*open), cx))
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |view, cx| view.toggle_in_core(&row_id, cx));
        });
    agent_room(row, model, lines_up, ctx, cx)
}

/// Each count in its state's colour, between muted dots.
fn summary_text(counts: &[StateCount], c: &Colors) -> StyledText {
    let normal = font(theme::UI_FONT, FontWeight::NORMAL, false);
    let (mut text, mut runs) = (String::new(), Vec::new());
    for (index, count) in counts.iter().enumerate() {
        if index > 0 {
            text.push_str(" · ");
            runs.push(run(" · ".len(), normal.clone(), c.muted_stronger_foreground));
        }
        text.push_str(&count.text);
        runs.push(run(count.text.len(), normal.clone(), crate::ui::agent_avatar::state_color(count.state, c)));
    }
    StyledText::new(text).with_runs(runs)
}

pub fn turn_label(stopped: bool, duration_ms: Option<u64>) -> String {
    match (stopped, duration_ms.map(duration)) {
        (true, Some(duration)) => format!("You stopped after {duration}"),
        (true, None) => "You stopped this response".into(),
        (false, Some(duration)) => format!("Worked for {duration}"),
        (false, None) => "Done".into(),
    }
}

/// An error, with the way to sign the agent's account in again when its sign-in stopped working.
fn error_row(model: &RowModel, message: &str, sign_in: Option<&str>, ctx: &RowContext, cx: &App) -> AnyElement {
    let id = format!("{}-error", model.row.id);
    let found = ctx.found.get(&model.row.id).map(|marks| marks.in_text(message, 0)).unwrap_or_default();
    let sent = find::stretch(message.to_string().into(), 0);
    let button = sign_in.zip(ctx.thread_id.clone()).map(|(account_id, thread_id)| {
        let (store, account_id) = (ctx.store.clone(), account_id.to_string());
        RowButton::new(
            SharedString::from(format!("sign-in-{}", model.row.id)),
            "Sign In Again",
            "Sign the agent's account in again",
        )
        .solid()
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.sign_in_again(&account_id, &thread_id);
                cx.notify();
            })
        })
        .into_any_element()
    });
    let error = error_box(&id, message, &found, Some(&sent), button, row_key(&model.row.id), cx);
    div().pt(px(4.)).pb(px(10.)).child(error).into_any_element()
}

/// An error on its tint, with its sign before it, what finding found in it set off, and `under`
/// under its text.
pub fn error_box(
    id: &str,
    message: &str,
    found: &[(Range<usize>, bool)],
    sent: Option<&Sent>,
    under: Option<AnyElement>,
    key: u64,
    cx: &App,
) -> Div {
    let c = colors(cx);
    div()
        .bg(c.destructive_tint)
        .rounded(px(Radius::LG))
        .py(px(10.))
        .pl(px(12.))
        .pr(px(14.))
        .flex()
        .gap(px(8.))
        .child(
            div()
                .w(px(IconSize::Md.side()))
                .h(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .child(icons::symbol("circle-alert", IconSize::Md).text_color(c.destructive)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .child(text_box(TextSize::Sm, 20.5).w_full().text_color(c.destructive).child(plain(
                    id,
                    message,
                    &[],
                    &[],
                    &[],
                    &[],
                    found,
                    sent,
                    c.destructive,
                    Breaks::Lines(PLAIN_PARAGRAPH_GAP),
                    key,
                    None,
                    None,
                    cx,
                )))
                .children(under.map(|under| div().mt(px(10.)).child(under))),
        )
}

/// "+12 −3" in green and red.
pub fn line_counts(added: u32, removed: u32, cx: &App) -> impl IntoElement {
    let (text, runs) = crate::panel::code_view::counts_text(added, removed, colors(cx));
    div().text_size(TextSize::Xs).whitespace_nowrap().child(StyledText::new(text).with_runs(runs))
}

/// What a turn changed: how many files and lines, and the files under their folders. A click on
/// a file opens what the turn changed in it in the right panel; the button opens the whole diff.
fn changes_row(
    model: &RowModel,
    files: usize,
    added: u32,
    removed: u32,
    entries: &[ChangeEntry],
    ctx: &RowContext,
    cx: &App,
) -> AnyElement {
    let c = colors(cx);
    let item = model.row.item.clone();
    let row_id = model.row.id.clone();
    let open_diff = ctx.store.clone();
    let open_item = item.clone();
    let agent = ctx.agent;
    let side_chat = ctx.side_chat.clone();
    // The button's light is this far from the top and the right, so that its words end as far
    // from the edge as the title starts.
    let button_margin = 14. - RowButton::PADDING;
    div()
        .pt(px(12.))
        .pb(px(14.))
        .child(
            div()
                .bg(c.background_secondary)
                .border_1()
                .border_color(c.border)
                .rounded(px(Radius::LG))
                .pb(px(CHANGES_BOTTOM - 1.))
                .child(
                    div()
                        .h(px(CHANGES_HEAD - 1.))
                        .pl(px(13.))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .text_size(TextSize::Sm)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.foreground)
                                .child(if files == 1 {
                                    "1 changed file".to_string()
                                } else {
                                    format!("{files} changed files")
                                }),
                        )
                        .when(added + removed > 0, |title| {
                            title.child(div().ml(px(10.)).child(line_counts(added, removed, cx)))
                        })
                        .child(div().flex_1())
                        .child(
                            RowButton::new(
                                SharedString::from(format!("open-diff-{row_id}")),
                                "Open Diff",
                                "Show what this turn changed",
                            )
                            .radius(Radius::LG - button_margin)
                            .hover(c.background_secondary_accent)
                            .height(CHANGES_HEAD - 1.)
                            .insets(edges(button_margin - 1., 2., button_margin, button_margin - 1.))
                            .on_click(move |_, _, cx| {
                                if agent {
                                    return;
                                }
                                let item = open_item.clone();
                                open_diff.update(cx, |store, cx| {
                                    if let Some(side_chat) = &side_chat {
                                        store.open_side_chat_as_thread(side_chat, cx);
                                    }
                                    store.show_diff(
                                        Some(motile_protocol::wire::DiffScope::Turn { item_id: item }),
                                        None,
                                    );
                                    cx.notify();
                                })
                            }),
                        ),
                )
                .children({
                    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
                    let found = find::in_lines(ctx.found.get(&row_id), &names);
                    entries.iter().zip(found).map(|(entry, found)| change_entry(entry, &item, found, ctx, cx))
                }),
        )
        .into_any_element()
}

const CHANGES_HEAD: f32 = 40.;
const CHANGES_ENTRY: f32 = ControlSize::Small.height() + 2.;
const CHANGES_BOTTOM: f32 = 6.;

/// One file a turn changed, or a folder of them, lit under the pointer from where it stands in.
fn change_entry(
    entry: &ChangeEntry,
    item: &str,
    found: Vec<(Range<usize>, bool)>,
    ctx: &RowContext,
    cx: &App,
) -> impl IntoElement {
    let c = colors(cx);
    let group: SharedString = format!("entry-{item}-{}", entry.id).into();
    let (store, view) = (ctx.store.clone(), ctx.view.clone());
    let (entry_id, path, folder, turn) = (entry.id.clone(), entry.path.clone(), entry.folder, item.to_string());
    let (agent, side_chat) = (ctx.agent, ctx.side_chat.clone());
    let symbol = if entry.folder { "folder" } else { crate::panel::state::file_symbol(&entry.path) };
    // In the card's border.
    let indent = 12. + entry.depth as f32 * 16. - 1.;
    let light_start = if entry.folder { indent } else { indent + 16. } - 6.;
    let light_inset = (CHANGES_ENTRY - ControlSize::Small.height()) / 2.;
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .h(px(CHANGES_ENTRY))
        .flex()
        .items_center()
        .child(
            Highlight::new()
                .radius(Radius::SM)
                .inset(edges(light_inset, light_start, light_inset, 6. - 1.))
                .surface(Surface::Secondary)
                .render(group, cx),
        )
        .child(
            div()
                .relative()
                .w_full()
                .pl(px(indent))
                .pr(px(14. - 1.))
                .flex()
                .items_center()
                .child(div().w(px(16.)).flex_none().child(if entry.folder {
                    div()
                        .w(px(IconSize::Xs.side()))
                        .flex()
                        .justify_center()
                        .child(
                            icons::symbol(if entry.open { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                                .text_color(c.muted_stronger_foreground),
                        )
                        .into_any_element()
                } else {
                    div().into_any_element()
                }))
                .child(
                    div().w(px(24.)).flex_none().child(
                        div()
                            .w(px(16.))
                            .flex()
                            .justify_center()
                            .child(icons::symbol(symbol, IconSize::Sm).text_color(c.muted_foreground)),
                    ),
                )
                .child({
                    let color = if entry.folder { c.muted_foreground } else { c.foreground };
                    let mono = font(theme::mono_font(), FontWeight::NORMAL, false);
                    let name = marked(format!("{item}-{}-name", entry.id), &entry.name, mono, color, found, cx);
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis_middle()
                        .child(name)
                        .flex_1()
                        .font_family(theme::mono_font())
                        .text_size(TextSize::Xs)
                        .text_color(color)
                })
                .child(div().ml(px(12.)).flex_none().map(|end| match (entry.added + entry.removed, entry.change) {
                    (0, Some(change)) => end.child(crate::git::change_label(change, cx)),
                    (0, None) => end,
                    _ => end.child(line_counts(entry.added, entry.removed, cx)),
                })),
        )
        .on_click(move |_, _, cx| {
            if folder {
                let _ = view.update(cx, |view, cx| view.toggle_folder(&entry_id, cx));
                return;
            }
            if agent {
                return;
            }
            let (turn, path) = (turn.clone(), path.clone());
            store.update(cx, |store, cx| {
                if let Some(side_chat) = &side_chat {
                    store.open_side_chat_as_thread(side_chat, cx);
                }
                store.show_change(turn, path);
                cx.notify();
            })
        })
}

/// Closes a turn: a way to copy the reply and, in the thread's own transcript, one to answer it, one to
/// fork the thread after it, when it ended and, unless its fold says so, how long it took.
fn turn_end_row(
    model: &RowModel,
    stopped: bool,
    duration_ms: Option<u64>,
    folded: bool,
    at: f64,
    ctx: &RowContext,
    cx: &App,
) -> AnyElement {
    let (rows, row_id) = (ctx.rows.clone(), model.row.id.clone());
    let stamp = if !folded && (stopped || duration_ms.is_some()) {
        format!("{} · {}", stamp(at), turn_label(stopped, duration_ms))
    } else {
        stamp(at)
    };
    let copy = meta_copy_button(&model.row.id, "Copy reply", ctx, move |cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(reply_text(&rows, &row_id)));
    });
    let buttons = std::iter::once(copy).chain(reply_button(model, ctx)).chain(fork_button(model, ctx, cx)).collect();
    div().h(px(TURN_END_HEIGHT)).child(message_meta(&model.row.id, stamp, false, buttons, ctx, cx)).into_any_element()
}

/// The button that answers the message the row shows, or the reply of the turn it ends.
fn reply_button(model: &RowModel, ctx: &RowContext) -> Option<ActionButton> {
    ctx.quotes_in().map(|scope| {
        let (store, row_id) = (ctx.store.clone(), model.row.id.clone());
        ActionButton::icon(SharedString::from(format!("reply-{row_id}")), "reply", "Reply")
            .surface(Surface::Background)
            .on_click(move |_, _, cx| store.update(cx, |store, cx| store.reply_to(&row_id, scope.clone(), cx)))
    })
}

/// The button that forks the thread after the turn the row ends.
fn fork_button(model: &RowModel, ctx: &RowContext, cx: &App) -> Option<ActionButton> {
    let thread_id = ctx.forked_thread(cx)?;
    let (store, turn) = (ctx.store.clone(), model.row.item.clone());
    let button = ActionButton::icon(SharedString::from(format!("fork-{}", model.row.id)), "git-fork", "Fork from here")
        .surface(Surface::Background)
        .on_click(move |_, _, cx| store.update(cx, |store, _| store.fork(&thread_id, Some(turn.clone()))));
    Some(button)
}

/// The reply that ends at the row: every stretch of prose and code back to the user's message.
fn reply_text(rows: &[Arc<RowModel>], end_id: &str) -> String {
    let Some(end) = rows.iter().position(|row| row.row.id == end_id) else { return String::new() };
    let mut parts: Vec<String> = Vec::new();
    for row in rows[..end].iter().rev() {
        if row.is_user() {
            break;
        }
        if let Some(text) = row.plain_text() {
            parts.push(text);
        }
    }
    parts.reverse();
    parts.join("\n\n")
}

/// The way back to the thread whose agent started this one: a line across, broken by a round
/// button. The transcript shows it above its first row and under its last.
pub fn started_by(end: bool, parent: &str, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let id = parent.to_string();
    let size = ControlSize::Regular;
    let line = || div().flex_1().h(px(1.)).bg(c.border);
    let store = ctx.store.clone();
    let pill = div()
        .id(("started-by", usize::from(end)))
        .min_w_0()
        .h(px(size.height()))
        // Lucide leaves an eighth of the arrow's square empty on each side; its ink starts at the padding.
        .pl(px(size.padding() - size.symbol().side() / 8.))
        .pr(px(size.padding()))
        .flex()
        .items_center()
        .rounded_full()
        .bg(c.background_accent)
        .border_1()
        .border_color(c.border_accent)
        .hover(|pill| pill.bg(c.border_accent))
        .active(|pill| pill.bg(c.border_accent))
        .cursor_default()
        // The arrow's square leaves room around its ink, so it needs little more from the words.
        .child(div().mr(px(4.)).child(icons::symbol("corner-left-up", size.symbol()).text_color(c.foreground)))
        .child(
            div()
                .min_w_0()
                .text_size(size.text_size())
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child("Go Back to Parent Thread"),
        )
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| store.open_started_thread(&id, cx));
        });
    div()
        .h(px(ControlSize::Large.height()))
        .flex()
        .items_center()
        .gap(px(ControlSize::Regular.padding()))
        .child(line())
        .child(pill)
        .child(line())
        .into_any_element()
}

/// Where a tool call's words have their baseline, from the top of its light, in whose middle they stand.
fn tool_baseline(cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
    let size = px(TOOL_TEXT.points());
    let ascent = f32::from(system.ascent(id, size));
    let descent = f32::from(system.descent(id, size)).abs();
    (TOOL_ROW_HEIGHT - 2. - ascent - descent) / 2. + ascent
}

/// How far below a chat's answer its fold's light starts, which puts its words as far below the
/// bubble as the working line's are, and right under a line where a bubble would stand.
fn chat_fold_top(under_line: bool, cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&font(theme::UI_FONT, FontWeight::NORMAL, false));
    let cap = f32::from(system.cap_height(id, px(TOOL_TEXT.points())));
    let gap = if under_line { 0. } else { CHAT_SPEAKER_GAP };
    (gap - tool_baseline(cx) + cap).ceil().max(0.)
}

/// The speaker's gap a chat's row keeps under its words, which the room under the last row takes in.
pub(super) fn gap_below(row: Option<&Row>) -> f32 {
    if row.is_some_and(|row| row.gap_below) { CHAT_SPEAKER_GAP } else { 0. }
}

/// In a chat, whether what comes under the row keeps no gap of its own: the time, a line across,
/// or the end of a turn's work.
pub(super) fn keeps_room_below(row: &Row) -> bool {
    row.gap_below
        || matches!(
            row.kind,
            RowKind::Time { .. } | RowKind::Compaction { .. } | RowKind::ServerNote { .. } | RowKind::Routine { .. }
        )
}

const WORKING_PAD: f32 = 5.;
const WORKING_LINE: f32 = 18.;

/// How far below a chat's last bubble the working line stands, which puts its words as far below
/// it as the next speaker's bubble would be, or right under a row that keeps its own room.
pub(super) fn chat_working_top(under: Option<&Row>, cx: &App) -> f32 {
    let (baseline, cap) = working_words(cx);
    let gap = if under.is_some_and(keeps_room_below) { 0. } else { CHAT_SPEAKER_GAP };
    (gap - (baseline - cap)).ceil()
}

/// How much closer a chat's working line stands to an answer's bubble right above it, as a fold
/// does, keeping what comes under it where it was.
pub(super) fn chat_working_closer(under: Option<&Row>) -> f32 {
    if under.is_some_and(|row| row.bubble.is_some()) { CHAT_FOLD_CLOSER } else { 0. }
}

/// How tall the working line stands over a waiting message in a chat, which puts the message a
/// speaker's gap under its words, as under a fold.
pub(super) fn chat_working_over_queued(under: Option<&Row>, queued: &Row, cx: &App) -> f32 {
    chat_working_top(under, cx) + working_words(cx).0 + CHAT_SPEAKER_GAP - queued_above(queued, true)
}

/// How tall the room is over a waiting message in a chat while the working line stands beside the
/// name of the member at work, which puts the message a speaker's gap under the name's words.
pub(super) fn chat_working_beside_name_over_queued(under: Option<&Row>, queued: &Row, cx: &App) -> f32 {
    let Some(member) = under else { return 0. };
    let room = queued_above(queued, true);
    let baseline = super::bot_rows::member_name_baseline(member.under_line, true, cx);
    (baseline + CHAT_SPEAKER_GAP - room - super::bot_rows::member_height(member.under_line, true, cx)).max(0.)
}

/// The working line's baseline from its top, and its words' cap height.
fn working_words(cx: &App) -> (f32, f32) {
    let system = cx.text_system();
    let id = system.resolve_font(&digits_font(FontWeight::NORMAL));
    let size = px(WORKING_TEXT.points());
    let ascent = f32::from(system.ascent(id, size));
    let descent = f32::from(system.descent(id, size)).abs();
    let cap = f32::from(system.cap_height(id, size));
    (WORKING_PAD + (WORKING_LINE - ascent - descent) / 2. + ascent, cap)
}

/// Shown under the transcript while the agent is at work or waits for an approval.
pub fn working_line(activity: &crate::models::Activity, cx: &App) -> AnyElement {
    let line = div().h(px(TURN_END_HEIGHT)).pt(px(WORKING_PAD)).line_height(px(WORKING_LINE));
    working_words_in(line, activity, cx)
}

/// The working line beside the name of the member at work, on the name's line.
pub fn working_beside_name(activity: &crate::models::Activity, cx: &App) -> (AnyElement, f32) {
    (working_words_in(div().flex_none().line_height(px(NAME_LINE)), activity, cx), 0.)
}

fn working_words_in(line: Div, activity: &crate::models::Activity, cx: &App) -> AnyElement {
    let c = colors(cx);
    let asking = activity.approvals.first().map(|waiting| waiting.ask);
    let waiting = asking.is_some();
    let words = if let Some(asking) = asking {
        match asking {
            Ask::Approval => "Waiting for your approval",
            Ask::Question => "Waiting for your answer",
            Ask::Plan => "Waiting for you to review the plan",
        }
        .to_string()
    } else {
        let verb = if activity.compacting {
            "Compacting"
        } else if activity.thinking {
            "Thinking"
        } else {
            "Working"
        };
        match activity.working_since() {
            Some(started) => format!("{verb} for {}", elapsed(started)),
            None => format!("{verb}…"),
        }
    };
    let digits = digits_font(FontWeight::NORMAL);
    line.text_size(WORKING_TEXT)
        .text_color(c.muted_stronger_foreground)
        .font(digits.clone())
        .child(if waiting {
            div().child(words).into_any_element()
        } else {
            let runs = vec![run(words.len(), digits.clone(), c.muted_stronger_foreground)];
            Shimmer::new("working", words, runs, c.emphasized_foreground).into_any_element()
        })
        .into_any_element()
}

/// What the thread's agent works towards, at the end of its transcript: a line like a tool call's,
/// which opens onto the whole goal, with the button that clears it after it.
pub fn goal_line(goal: &GoalView, open: bool, above: AboveGoal, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let (symbol, tint) = match goal.state {
        GoalState::Active => ("target", c.foreground),
        GoalState::Met => ("circle-check", c.success),
        GoalState::Failed => ("triangle-alert", c.warning),
    };
    let chat = is_chat(ctx, cx);
    let inset = if chat { BUBBLE_PADDING } else { 0. };
    let line = TOOL_ROW_HEIGHT - 2.;
    let bleed = (line - 16.) / 2.;
    let words = font(theme::UI_FONT, FontWeight::NORMAL, false);
    let title = format!("{}  ", goal.title);
    let runs = vec![run(title.len(), words.clone(), tint), run(goal.text.len(), words, c.muted_foreground)];
    let view = ctx.view.clone();
    let header = div()
        .id("goal-header")
        .min_w_0()
        .h(px(line))
        .pl(px(bleed))
        .pr(px(5.5 + bleed - 7.))
        .rounded(px(Radius::SM))
        .hover(|header| header.bg(c.background_accent_larger))
        .flex()
        .items_center()
        .child(icons::symbol(symbol, IconSize::Md).text_color(tint))
        .child(
            div()
                .ml(px(TOOL_ICON_GAP))
                .min_w_0()
                .pr(px(4.))
                .text_size(TOOL_TEXT)
                .overflow_hidden()
                .child(TailLine::new(format!("{title}{}", goal.text), runs)),
        )
        .child(
            div().ml(px(2.)).w(px(IconSize::Xs.side())).flex_none().flex().justify_center().child(
                icons::symbol(if open { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                    .text_color(c.muted_stronger_foreground),
            ),
        )
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |view, cx| view.toggle_goal(cx));
        });
    let (store, thread_id) = (ctx.store.clone(), ctx.thread_id.clone().unwrap_or_default());
    let clear = RowButton::new("goal-clear", goal.action, goal.action_help)
        .danger(goal.state == GoalState::Active)
        .hover(c.background_accent_larger)
        .height(line)
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.clear_goal(&thread_id);
                cx.notify();
            })
        });
    let detail = open.then(|| {
        let whole = div()
            .text_size(TextSize::Sm)
            .line_height(px(19.))
            .text_color(c.muted_foreground)
            .child(goal.detail.clone());
        detail_box(inset, whole, cx)
    });
    div()
        .when(chat && above == AboveGoal::Bare, |goal| goal.pt(px(CHAT_SPEAKER_GAP)))
        .when(above == AboveGoal::TurnLine, |goal| goal.mt(px(-TURN_END_ROOM)))
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(TOOL_ROW_HEIGHT))
                .ml(px(inset - bleed))
                .flex()
                .items_center()
                .gap(px(2.))
                .child(header)
                .child(clear),
        )
        .children(detail)
        .into_any_element()
}

/// Where the thread went on with another agent or account: a line across, broken by the model it
/// left and the one it went on with.
fn handoff_row(
    model: &RowModel,
    from: &HandoffLabel,
    to: &HandoffLabel,
    ctx: &RowContext,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let c = colors(cx);
    let account = |end: &HandoffLabel| end.account.clone().unwrap_or_default();
    let (from_account, to_account) = (account(from), account(to));
    let mut found =
        find::in_lines(ctx.found.get(&model.row.id), &[&from.label, &from_account, &to.label, &to_account]).into_iter();
    let mut next_found = || found.next().unwrap_or_default();
    let found = [(next_found(), next_found()), (next_found(), next_found())];
    let logo = ControlSize::Regular.symbol();
    let arrow = ControlSize::Regular.small_symbol();
    let (label_gap, arrow_gap, line_gap) =
        (ControlSize::Regular.gap(), ControlSize::Small.padding(), ControlSize::Regular.padding());
    let text = |end: &HandoffLabel| -> (SharedString, Vec<TextRun>) {
        let plain = font(theme::UI_FONT, FontWeight::NORMAL, false);
        let mut text = end.label.clone();
        let mut runs = vec![run(text.len(), plain.clone(), c.foreground)];
        if let Some(account) = &end.account {
            runs.push(run(" · ".len(), plain.clone(), c.muted_stronger_foreground));
            runs.push(run(account.len(), plain, c.foreground));
            text = format!("{text} · {account}");
        }
        (text.into(), runs)
    };
    let width = |end: &HandoffLabel, (text, runs): &(SharedString, Vec<TextRun>), window: &mut Window| {
        let mark = crate::ui::gateway_mark_width_as(TextSize::Xs, logo, GatewayMark::of(end.gateway, end.pinned));
        f32::from(window.text_system().shape_line(text.clone(), TextSize::Xs.into(), runs, None).width).ceil() + mark
    };
    let (from_text, to_text) = (text(from), text(to));
    let (from_width, to_width) = (width(from, &from_text, window), width(to, &to_text, window));
    let fixed = (logo.side() + label_gap) * 2. + arrow_gap * 2. + arrow.side();
    let room = (ctx.width - line_gap * 4. - fixed).max(0.);
    let (from_width, to_width) = fitted(from_width, to_width, room);
    let end = |end: &HandoffLabel, side: &str, (label_found, account_found): (Vec<_>, Vec<_>), width: f32| {
        let plain = font(theme::UI_FONT, FontWeight::NORMAL, false);
        let id = format!("{}-{side}", model.row.id);
        let account = end.account.as_ref().map(|account| {
            let dot = div().flex_none().text_color(c.muted_stronger_foreground).child(" · ");
            let name = marked(format!("{id}-account"), account, plain.clone(), c.foreground, account_found, cx);
            div().min_w_0().flex().child(dot).child(div().min_w_0().truncate().child(name))
        });
        let words = marked(format!("{id}-label"), &end.label, plain.clone(), c.foreground, label_found, cx);
        let label = crate::ui::proxied_as(words, GatewayMark::of(end.gateway, end.pinned), TextSize::Xs, logo)
            .children(account);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(label_gap))
            .child(crate::ui::logos::agent_icon(end.agent, logo, cx))
            .child(label.w(px(width)).text_size(TextSize::Xs).text_color(c.foreground))
    };
    let rule = || div().flex_1().h(px(1.)).bg(c.border);
    div()
        .h(px(LINE_ROW_HEIGHT))
        .flex()
        .items_center()
        .child(rule())
        .child(
            div()
                .mx(px(line_gap))
                .flex()
                .flex_none()
                .items_center()
                .child(end(from, "from", found[0].clone(), from_width))
                .child(
                    div()
                        .mx(px(arrow_gap))
                        .child(icons::symbol("arrow-right", arrow).text_color(c.muted_stronger_foreground)),
                )
                .child(end(to, "to", found[1].clone(), to_width)),
        )
        .child(rule())
        .into_any_element()
}

/// Turns the client doesn't have yet, which it fetches as the row shows.
fn gap_row(model: &RowModel, ctx: &RowContext, cx: &mut App) -> AnyElement {
    let (view, row_id) = (ctx.view.clone(), model.row.id.clone());
    cx.defer(move |cx| {
        let _ = view.update(cx, |view, cx| view.load_gap(row_id, cx));
    });
    div()
        .h(px(ControlSize::Large.height()))
        .flex()
        .items_center()
        .justify_center()
        .child(crate::ui::Spinner::regular().render(cx))
        .into_any_element()
}

/// The height of every line across the transcript, with room above and below to set it apart.
const LINE_ROW_HEIGHT: f32 = ControlSize::Large.height() + 8.;
/// The height of a line across a chat, 4pt further apart from the rows above and below it.
pub(super) const CHAT_LINE_HEIGHT: f32 = LINE_ROW_HEIGHT + 4. * 2.;

/// The height of the row's line across: more where it stands apart in a chat.
fn line_row_height(row: &Row) -> f32 {
    if row.apart { CHAT_LINE_HEIGHT } else { LINE_ROW_HEIGHT }
}

/// Where the agent summarized its conversation: a line across, broken by a symbol and what it came to.
fn compaction_row(model: &RowModel, label: &str, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let found = find::in_lines(ctx.found.get(&model.row.id), &[label]).pop().unwrap_or_default();
    let plain = font(theme::UI_FONT, FontWeight::NORMAL, false);
    let text = marked(format!("{}-label", model.row.id), label, plain, c.muted_stronger_foreground, found, cx);
    let rule = || div().flex_1().h(px(1.)).bg(c.border);
    div()
        .h(px(line_row_height(&model.row)))
        .flex()
        .items_center()
        .gap(px(ControlSize::Regular.padding()))
        .child(rule())
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(ControlSize::Regular.gap()))
                .child(
                    icons::symbol("scroll-text", ControlSize::Regular.symbol()).text_color(c.muted_stronger_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_stronger_foreground)
                        .child(text),
                ),
        )
        .child(rule())
        .into_any_element()
}

/// A message the server sent the agent by itself, which opens onto what the agent read.
fn server_note_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let RowKind::ServerNote { label, icon, tone, open, .. } = &model.row.kind else {
        return div().into_any_element();
    };
    let c = colors(cx);
    let color = match tone {
        NoteTone::Success => c.success,
        NoteTone::Warning => c.warning,
        NoteTone::Muted => c.foreground,
    };
    let symbol = match *icon {
        "restart" => "refresh-cw",
        "limit" => "gauge",
        "pull_request" => "git-pull-request",
        "dialog" => "app-window",
        "continue" => "play",
        _ => "server",
    };
    let chevron = if *open { "chevron-down" } else { "chevron-right" };
    let (view, row_id) = (ctx.view.clone(), model.row.id.clone());
    note_line(model, ctx, label, (symbol, Some(chevron)), color, false, cx, move |cx| {
        let _ = view.update(cx, |view, cx| view.toggle_in_core(&row_id, cx));
    })
}

/// A line across, broken by a symbol, a label and a chevron, which light together as a tool call's
/// line does and take the pointer. A link's stand in a box of its colour, as a thread's chip does,
/// with an arrow for the chevron, and the line keeps as far from that box as from the words of the
/// others. Its label wraps rather than push the line off either side.
/// Without a chevron it is only a line, which nothing presses.
#[allow(clippy::too_many_arguments)]
pub(super) fn note_line(
    model: &RowModel,
    ctx: &RowContext,
    label: &str,
    (symbol, chevron): (&'static str, Option<&'static str>),
    color: Hsla,
    link: bool,
    cx: &App,
    on_click: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let c = colors(cx);
    let found = find::in_lines(ctx.found.get(&model.row.id), &[label]).pop().unwrap_or_default();
    let plain = font(theme::UI_FONT, FontWeight::NORMAL, false);
    let text = marked(format!("{}-label", model.row.id), label, plain.clone(), color, found, cx);
    let size = ControlSize::Regular.symbol();
    let light = TOOL_ROW_HEIGHT - 2.;
    let bleed = ((light - size.side()) / 2.).round();
    let rule = || div().flex_1().min_w(px(SHORTEST_NOTE_LINE)).h(px(1.)).bg(c.border);
    let symbols = if chevron.is_some() { 2. } else { 1. };
    let border = if link { 2. } else { 0. };
    let reach = ControlSize::Regular.padding() + if link { bleed } else { 0. };
    let room =
        ctx.width - (SHORTEST_NOTE_LINE + reach) * 2. - (size.side() + ControlSize::Regular.gap()) * symbols - border;
    let lit = if link { c.at(color, Opacity::ColorTintChart) } else { c.background_accent_larger };
    let wraps = {
        let mut wrapper = cx.text_system().line_wrapper(plain.clone(), TextSize::Xs.into());
        wrapper.wrap_line(&[LineFragment::text(label)], px(room.max(0.)), IndentAdjustment::NoIndent).next().is_some()
    };
    // A label that wraps starts its lines at its start, with the symbols beside its first line.
    let first_line_height = NOTE_LIGHT_MARGIN * 2. + f32::from(Pixels::from(TextSize::Xs)) * theme::LINE_HEIGHT;
    let beside_label = move |symbol: AnyElement| match wraps {
        true => div().flex_none().h(px(first_line_height)).flex().items_center().child(symbol).into_any_element(),
        false => symbol,
    };
    let header = div().id(SharedString::from(format!("{}-note", model.row.id)));
    let header = match link {
        true => {
            header.bg(c.at(color, Opacity::ColorTint)).border_1().border_color(c.at(color, Opacity::ColorTintChart))
        }
        false => header,
    };
    div()
        .min_h(px(line_row_height(&model.row)))
        .flex()
        .items_center()
        .gap(px(reach - bleed))
        .text_color(color)
        .child(rule())
        .child(
            header
                .min_w_0()
                .min_h(px(light))
                .px(px(bleed))
                .flex()
                .map(|header| if wraps { header.items_start() } else { header.items_center() })
                .gap(px(ControlSize::Regular.gap()))
                .rounded(px(Radius::SM))
                .child(beside_label(icons::symbol(symbol, size).into_any_element()))
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(room.max(0.)))
                        .py(px(NOTE_LIGHT_MARGIN))
                        .when(!wraps, |label| label.text_center())
                        .text_balance()
                        .text_size(TextSize::Xs)
                        .child(text),
                )
                .when_some(chevron, |header, chevron| {
                    header
                        .hover(move |header| header.bg(lit))
                        .child(beside_label(icons::symbol(chevron, size).into_any_element()))
                        .on_click(move |_, _, cx| on_click(cx))
                }),
        )
        .child(rule())
        .into_any_element()
}

/// The button at the top of an open note of the server's screen, which shows the screen.
fn show_screen_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let c = colors(cx);
    let store = ctx.store.clone();
    let show =
        RowButton::new(SharedString::from(format!("{}-show", model.row.id)), "Show", "Show it on the server's screen")
            .solid()
            .fill(c.warning, c.warning_foreground)
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.open_tab(PanelTab::Screen);
                    cx.notify();
                })
            });
    div().h(px(RowButton::METRICS.height() + 8.)).flex().items_center().child(show).into_any_element()
}

/// The shortest the line gets on each side of a server's note before its label wraps.
const SHORTEST_NOTE_LINE: f32 = 24.;
/// The room above and under a server's note's label inside its light: as a tool call's for one line.
const NOTE_LIGHT_MARGIN: f32 = 5.;

/// Where the thread went on on another server, or came from, which opens the thread there.
fn moved_row(model: &RowModel, moved: &Moved, ctx: &RowContext, cx: &App) -> AnyElement {
    let (store, server_id, thread_id) = (ctx.store.clone(), moved.server_id.clone(), moved.thread_id.clone());
    let process = colors(cx).process;
    note_line(model, ctx, &moved.label, ("arrow-right-left", Some("arrow-up-right")), process, true, cx, move |cx| {
        store.update(cx, |store, cx| {
            store.open_thread_on(&server_id, &thread_id, cx);
            cx.notify();
        })
    })
}

/// Which thread this one was forked from, or which fork of it was merged back. It opens that thread.
fn fork_row(model: &RowModel, label: &str, url: &str, merged: bool, ctx: &RowContext, cx: &App) -> AnyElement {
    let (store, url) = (ctx.store.clone(), url.to_string());
    let symbols = (if merged { "git-merge" } else { "git-fork" }, Some("arrow-up-right"));
    note_line(model, ctx, label, symbols, colors(cx).process, true, cx, move |cx| {
        store.update(cx, |store, cx| {
            store.open_thread_link(&url, cx);
            cx.notify();
        })
    })
}

/// The widths of the two labels: as wide as they are where they fit, else the shorter one whole
/// and the other what is left, or each half.
fn fitted(from: f32, to: f32, room: f32) -> (f32, f32) {
    if from + to <= room {
        return (from, to);
    }
    let half = (room / 2.).floor();
    if from <= half {
        return (from, room - from);
    }
    if to <= half {
        return (room - to, to);
    }
    (half, half)
}

pub fn render_row(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    if let Some(bubble) = bubble_of(model) {
        let inside = RowContext { width: bubble_inside(ctx, cx), in_bubble: true, ..ctx.clone() };
        let content = row_of_kind(model, &inside, window, cx);
        return chat_bubble(model, bubble, content, ctx, cx);
    }
    let at_name = model.row.at_name.is_some();
    if at_name && matches!(model.row.kind, RowKind::Fold { .. }) {
        // The line of the member whose turn it is draws it.
        return div().into_any_element();
    }
    let faces = if beside_bubbles(model) { chat_face_room(ctx, cx) } else { 0. };
    // The work of a chat's open fold starts where the fold's words do, as far in as a bubble's text,
    // or under the member's name the fold stands beside.
    let fold_inset = match (model.row.in_fold, at_name) {
        (true, true) => super::bot_rows::WORKING_NAME_GAP,
        (true, false) => BUBBLE_PADDING,
        (false, _) => 0.,
    };
    let room = faces + fold_inset;
    if room == 0. {
        return row_of_kind(model, ctx, window, cx);
    }
    let ctx = RowContext { width: ctx.width - room, ..ctx.clone() };
    div().pl(px(room)).child(row_of_kind(model, &ctx, window, cx)).into_any_element()
}

/// Whether a group chat's row lines up with the bubbles, beside the members' faces: what a turn
/// shows outside its bubbles.
fn beside_bubbles(model: &RowModel) -> bool {
    !matches!(
        &model.row.kind,
        RowKind::User { .. }
            | RowKind::Queued { .. }
            | RowKind::Member { .. }
            | RowKind::ServerNote { .. }
            | RowKind::ShowScreen
            | RowKind::Gap
            | RowKind::Time { .. }
            | RowKind::Moved { .. }
            | RowKind::Fork { .. }
    )
}

fn row_of_kind(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    match &model.row.kind {
        RowKind::User { text, links, skills, attachments, at, collapsible, avatar, sender, .. } => {
            let files: Vec<AttachedFile> = attachments.iter().map(AttachedFile::from).collect();
            let message =
                Message { text, links: prose::link_ranges(text, links), skills: prose::skill_ranges(text, skills) };
            user_row(model, message, &files, *at, *collapsible, *avatar, sender, ctx, window, cx)
        }
        RowKind::Prose { .. } => prose_row(model, ctx, window, cx),
        RowKind::Code { language, code, .. } => code_row(model, language, code, ctx, cx),
        RowKind::Ui { .. } => super::openui::ui_row(model, ctx, window, cx),
        RowKind::Tool { .. } | RowKind::Thinking { .. } | RowKind::Group { .. } | RowKind::Fold { .. } => {
            tool_row(model, ctx, window, cx)
        }
        RowKind::FoldEnd => div().pt(px(model.above())).child(fold_rule(cx)).into_any_element(),
        RowKind::Agent { agent } => agent_row(model, agent, ctx, cx),
        RowKind::Agents { .. } => agents_row(model, ctx, cx),
        RowKind::Media { .. } => crate::media::media_row(model, ctx, window, cx),
        RowKind::File { .. } => crate::media::file::file_row(model, ctx, window, cx),
        RowKind::Error { message, sign_in } => error_row(model, message, sign_in.as_deref(), ctx, cx),
        RowKind::Changes { files, added, removed, entries, .. } => {
            changes_row(model, *files, *added, *removed, entries, ctx, cx)
        }
        RowKind::TurnEnd { duration_ms, stopped, folded, at, .. } => {
            turn_end_row(model, *stopped, *duration_ms, *folded, *at, ctx, cx)
        }
        RowKind::Handoff { from, to } => handoff_row(model, from, to, ctx, window, cx),
        RowKind::Compaction { label } => compaction_row(model, label, ctx, cx),
        RowKind::Routine { .. } => super::bot_rows::routine_row(model, ctx, cx),
        RowKind::Page { .. } => super::bot_rows::page_card_row(model, ctx, window, cx),
        RowKind::Member { .. } => super::bot_rows::member_row(model, None, false, cx),
        RowKind::Time { label, .. } => super::bot_rows::time_row(label, cx),
        RowKind::ServerNote { .. } => server_note_row(model, ctx, cx),
        RowKind::ShowScreen => show_screen_row(model, ctx, cx),
        RowKind::Gap => gap_row(model, ctx, cx),
        RowKind::Moved { moved } => moved_row(model, moved, ctx, cx),
        RowKind::Fork { label, url, merged } => fork_row(model, label, url, *merged, ctx, cx),
        RowKind::Queued { text, skills, attachments, status, switches_to, sends, .. } => {
            let files: Vec<AttachedFile> = attachments.iter().map(AttachedFile::from).collect();
            let message = Message { text, links: Vec::new(), skills: prose::skill_ranges(text, skills) };
            let waits = Waits { status, switches_to: switches_to.as_ref(), sends: *sends };
            queued_row(model, message, &files, waits, ctx, window, cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use image::RgbaImage;
    use serde_json::json;

    use super::*;
    use crate::prefs::Prefs;

    const CHAT: &str = "chat";

    /// One row of a chat in a column `width` wide.
    struct Column {
        row: RowModel,
        width: f32,
        open: bool,
        thread: Option<String>,
        store: Entity<Store>,
    }

    impl Render for Column {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ctx = RowContext {
                view: WeakEntity::new_invalid(),
                store: self.store.clone(),
                expanded: Rc::new(self.open.then(|| self.row.row.id.clone()).into_iter().collect()),
                copied: None,
                meta_row: None,
                meta_fades: Rc::default(),
                grown: Rc::default(),
                rows: Rc::default(),
                width: self.width,
                agent: false,
                removed: false,
                thread_id: self.thread.clone(),
                side_chat: None,
                found: Rc::default(),
                in_bubble: false,
                lit_media: None,
                lit_bubble: None,
            };
            let row = render_row(&self.row, &ctx, window, cx);
            let c = colors(cx);
            div()
                .size_full()
                .bg(c.background)
                .text_color(c.foreground)
                .font_family(theme::UI_FONT)
                .child(div().w(px(self.width)).child(row))
        }
    }

    struct Drawing {
        cx: HeadlessAppContext,
        store: Entity<Store>,
        folder: std::path::PathBuf,
    }

    impl Drop for Drawing {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    impl Drawing {
        /// None where GPUI has no headless renderer.
        fn new() -> Option<Self> {
            let text = crate::transcript::canvas::tests::platform_text()?;
            if !matches!(gpui_kit::platform::current_headless_renderer(), Ok(Some(_))) {
                eprintln!("skipped: GPUI has no headless renderer here");
                return None;
            }
            let assets = std::sync::Arc::new(crate::assets::Assets);
            let mut cx = HeadlessAppContext::with_platform(text, assets, gpui_kit::platform::current_headless_renderer);
            let fonts = crate::assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect();
            cx.update(|cx| {
                gpui_kit::init(cx);
                cx.text_system().add_fonts(fonts)
            })
            .expect("the fonts");
            crate::fonts::load();
            let folder = std::env::temp_dir().join(format!("motile-rows-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&folder).unwrap();
            let prefs = Prefs::load(folder.join("preferences.json"));
            let thread = serde_json::from_value(json!({
                "id": CHAT, "title": CHAT, "project_id": "bot:scout", "cwd": "", "agent": "claude", "model": null,
                "effort": null, "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null,
                "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 0,
            }))
            .unwrap();
            let thread = motile_core::api::ThreadView {
                thread,
                server_id: "studio".into(),
                unread: false,
                woke: false,
                section: motile_core::api::Section::Active,
                deleting: false,
                children: None,
                moved: None,
                moving_to: None,
                read_only: false,
                out_of_reach: false,
                long: false,
                pick: None,
                forks: false,
                merges_into: None,
                goal_shown: None,
            };
            let store = cx.update(|cx| {
                cx.new(|cx| {
                    let mut store = Store::with_prefs(prefs, true, None, cx);
                    store.threads.insert(CHAT.into(), thread.into());
                    store
                })
            });
            Some(Self { cx, store, folder })
        }

        fn picture(&mut self, row: RowModel, width: f32, height: f32, open: bool, chat: bool) -> RgbaImage {
            self.pictures(row, width, height, open, chat, None).0
        }

        /// The row's picture, and another once the pointer is at `pointer`.
        fn pictures(
            &mut self,
            row: RowModel,
            width: f32,
            height: f32,
            open: bool,
            chat: bool,
            pointer: Option<Point<Pixels>>,
        ) -> (RgbaImage, Option<RgbaImage>) {
            let (store, thread) = (self.store.clone(), chat.then(|| CHAT.to_string()));
            let window = self
                .cx
                .open_window(size(px(width), px(height)), |window, cx| {
                    theme::apply(true, window, cx);
                    cx.new(|_| Column { row, width, open, thread, store })
                })
                .expect("a window");
            self.cx
                .update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame");
            let shot = self.cx.capture_screenshot(window.into()).expect("a picture");
            let pointed = pointer.map(|position| {
                self.cx
                    .update_window(window.into(), |_, window, cx| {
                        let event = MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() };
                        window.dispatch_event(PlatformInput::MouseMove(event), cx);
                        window.refresh();
                        window.draw(cx).clear(cx);
                    })
                    .expect("a frame");
                self.cx.capture_screenshot(window.into()).expect("a picture")
            });
            self.cx.update_window(window.into(), |_, window, _| window.remove_window()).expect("a window");
            self.cx.run_until_parked();
            (shot, pointed)
        }
    }

    /// Sent at a fixed time: how wide a chat's bubble is depends on the digits it shows.
    fn sent(text: &str) -> RowModel {
        let mut row = RowModel::pending(text.into(), Vec::new(), None, Vec::new()).row;
        let RowKind::User { at, .. } = &mut row.kind else { unreachable!("a message that isn't queued") };
        *at = 0.;
        (row.id, row.item) = ("a".into(), "a".into());
        RowModel::new(row)
    }

    /// The picture of a bubble against its right edge.
    struct Bubbled {
        picture: RgbaImage,
        scale: f32,
        left: u32,
        bottom: u32,
    }

    impl Bubbled {
        fn new(picture: RgbaImage, width: f32) -> Self {
            let (across, down) = picture.dimensions();
            let ground = *picture.get_pixel(0, down - 1);
            let middle = across - (across as f32 * 24. / width) as u32;
            let bottom = (0..down).rev().find(|y| *picture.get_pixel(middle, *y) != ground).expect("a bubble");
            let halfway = bottom - (across as f32 * 60. / width) as u32;
            let left = (0..across).find(|x| *picture.get_pixel(*x, halfway) != ground).expect("a bubble");
            Self { scale: across as f32 / width, picture, left, bottom }
        }

        fn width(&self) -> f32 {
            (self.picture.width() - self.left) as f32 / self.scale
        }

        /// How many things lie side by side with the usual gap or more between them, `from` to `to`
        /// above its bottom.
        fn side_by_side(&self, from: f32, to: f32) -> usize {
            let rows = self.bottom - (to * self.scale) as u32..self.bottom - (from * self.scale) as u32;
            let inside = self.left + (BUBBLE_PADDING * self.scale) as u32 / 2..self.picture.width() - 8;
            let fill = *self.picture.get_pixel(inside.start, rows.start);
            let inked = inside.filter(|x| rows.clone().any(|y| *self.picture.get_pixel(*x, y) != fill));
            let inked: Vec<u32> = inked.collect();
            let gap = BubbleStamp::GAP * self.scale;
            inked.len().min(1) + inked.windows(2).filter(|pair| (pair[1] - pair[0]) as f32 >= gap).count()
        }
    }

    impl Drawing {
        fn cut_message(&mut self, line: &str, width: f32, open: bool, chat: bool) -> Bubbled {
            let row = sent(&[line; 13].join("\n"));
            Bubbled::new(self.picture(row, width, 480., open, chat), width)
        }
    }

    const BUTTON: (f32, f32) = (MORE_BELOW, MORE_BELOW + 28.);

    #[test]
    fn only_a_number_too_wide_for_its_room_moves_its_text() {
        let Some((mut cx, _)) = crate::ui::rich_text::tests::headless_window(|_| gpui_kit::Empty) else { return };
        cx.update(|cx| {
            for (size, indent) in [(theme::PROSE_SIZE, 22.), (TextSize::Sm, 20.)] {
                let moved = ["•", "☐", "1.", "9.", "10.", "11.", "100.", "1000000."]
                    .map(|marker| marker_overrun(marker, size, indent, cx) / indent);
                assert_eq!(moved, [0., 0., 0., 0., 1., 1., 1., 3.], "{size:?}");
            }
        });
    }

    #[test]
    fn a_cut_messages_time_stands_beside_its_button() {
        let Some(mut drawing) = Drawing::new() else { return };
        for open in [false, true] {
            let bubble = drawing.cut_message("No", 400., open, true);
            assert_eq!(bubble.side_by_side(BUTTON.0, BUTTON.1), 2, "open {open}");
        }
    }

    #[test]
    fn a_cut_messages_time_stands_under_its_button_where_the_widest_bubble_has_no_room_beside_it() {
        let Some(mut drawing) = Drawing::new() else { return };
        for open in [false, true] {
            let [thread, chat] = [false, true].map(|chat| drawing.cut_message("No", 176., open, chat));
            assert_eq!(chat.width(), thread.width(), "open {open}");
            let line = ProseSet::REPLY.line;
            assert_eq!(chat.side_by_side(BUTTON.0 + line, BUTTON.1 + line), 1, "the button, open {open}");
            assert_eq!(chat.side_by_side(MORE_BELOW, line), 1, "the time, open {open}");
            assert_eq!(chat.side_by_side(line + 2., MORE_BELOW + line + 4.), 0, "between them, open {open}");
        }
    }

    /// A bubble only widens for its time where they would overlap: not for the usual gap between them.
    #[test]
    fn a_cut_message_whose_time_is_clear_of_its_button_keeps_its_width() {
        let Some(mut drawing) = Drawing::new() else { return };
        let widened = drawing.cut_message("No", 400., false, true).width();
        let mut tight = 0;
        for letters in (24..44).step_by(2) {
            let line = "i".repeat(letters);
            let [thread, chat] = [false, true].map(|chat| drawing.cut_message(&line, 400., false, chat).width());
            if thread >= widened - BubbleStamp::GAP {
                assert_eq!(chat, thread, "{letters} letters");
                tight += usize::from(thread < widened);
            } else {
                assert_eq!(chat, widened, "{letters} letters");
            }
        }
        assert!(tight > 0, "none with less than the usual gap");
    }

    /// In a thread, and in a chat where the time goes under the button.
    #[test]
    fn a_cut_messages_button_lights_as_far_from_its_bubbles_right_as_from_its_left() {
        let Some(mut drawing) = Drawing::new() else { return };
        for (width, chat) in [(400., false), (176., true)] {
            for open in [false, true] {
                let row = || sent(&["No"; 13].join("\n"));
                let bubble = Bubbled::new(drawing.picture(row(), width, 480., open, chat), width);
                let below =
                    MORE_BELOW + ControlSize::Regular.height() / 2. + if chat { ProseSet::REPLY.line } else { 0. };
                let pointer = point(px(width - 40.), px(bubble.bottom as f32 / bubble.scale - below));
                let lit = drawing.pictures(row(), width, 480., open, chat, Some(pointer)).1.expect("a picture");
                let y = (f32::from(pointer.y) * bubble.scale) as u32;
                let changed = |x: &u32| lit.get_pixel(*x, y) != bubble.picture.get_pixel(*x, y);
                let first = (0..lit.width()).find(changed).expect("a light");
                let last = (0..lit.width()).rev().find(changed).expect("a light");
                let sides = [first - bubble.left, lit.width() - 1 - last].map(|side| side as f32 / bubble.scale);
                assert_eq!(sides, [MORE_INSET; 2], "chat {chat}, open {open}");
            }
        }
    }

    /// Open and cut, a message is drawn alike down to where the cut one fades.
    #[test]
    fn a_file_chip_on_a_cut_messages_first_line_shows_whole() {
        let Some(mut drawing) = Drawing::new() else { return };
        for chat in [false, true] {
            let [cut, open] = [false, true].map(|open| {
                let file: AttachedFile = serde_json::from_value(
                    json!({"name": "notes.txt", "media": "b", "video": false, "poster": null, "file": true}),
                )
                .unwrap();
                let text = format!("[File #1] {}", ["says what to do about it, line by line"; 13].join("\n"));
                let mut row = RowModel::pending(text, vec![file], None, Vec::new()).row;
                (row.id, row.item) = ("a".into(), "a".into());
                Bubbled::new(drawing.picture(RowModel::new(row), 400., 640., open, chat), 400.)
            });
            let (across, down) = cut.picture.dimensions();
            let alike = |y: &u32| (0..across).all(|x| cut.picture.get_pixel(x, *y) == open.picture.get_pixel(x, *y));
            let differs = (0..down).find(|y| !alike(y)).expect("a cut message");
            let under = MORE_BELOW + ControlSize::Regular.height() + MORE_GAP;
            let fades = cut.bottom as f32 / cut.scale - under - (CUT_FADE_LINES + 0.5) * ProseSet::REPLY.line;
            assert!(differs as f32 / cut.scale >= fades, "chat {chat}: differs at {differs}, fades at {fades}");
        }
    }

    #[test]
    fn a_face_rides_the_line_and_stays_beside_its_bubble() {
        let (rise, top, bottom) = (24., 100., 400.);
        assert_eq!(face_top(rise, top, bottom, 300.), 276.);
        assert_eq!(face_top(rise, top, bottom, 600.), 376.);
        assert_eq!(face_top(rise, top, bottom, 110.), 100.);
        assert_eq!(face_top(rise, f32::NEG_INFINITY, f32::INFINITY, 50.), 26.);
        assert_eq!(face_top(rise, 100., 110., 300.), 86.);
    }

    #[test]
    fn each_line_of_a_message_keeps_the_blank_lines_after_it() {
        let text = "one\ntwo\n\nthree\n\n\nfour";
        let parts: Vec<&str> = plain_parts(text).into_iter().map(|part| &text[part]).collect();
        assert_eq!(parts, ["one", "two\n", "three\n\n", "four"]);
        assert_eq!(plain_parts("one line"), vec![0..8]);
    }
}
