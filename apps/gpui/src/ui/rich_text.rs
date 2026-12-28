//! Text with styled stretches that the user can select and copy, and links that open with a
//! click. It takes part in the window's one selection, like GPUI Kit's `SelectableText`. Text of a
//! transcript's row is selected only with the rest of its row, as the Mac's text view of a row
//! is: once a press falls in a row, the text of the others stands apart. A right click on a
//! selection offers to copy it, and to quote it or start a side chat that quotes it where those are
//! offered.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;

use gpui_kit::base::{
    TextSelection, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::store::highlights::HighlightChange;
use crate::transcript::rows::{MARKER_INDENT, marker_overrun};
use crate::ui::skill_chip::{self, Kind};

/// Opens a link of the text.
pub type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App)>;
/// Does something with the words selected.
pub type OnQuote = Rc<dyn Fn(String, &mut App)>;

/// Highlighted words of a text, with the highlight's id.
pub type Highlighted = (Range<usize>, SharedString);

/// Quotes the words selected, starts a side chat that quotes them where one can start, or highlights
/// them, which the menu of a selection offers.
#[derive(Clone)]
pub struct Quoting {
    pub quote: OnQuote,
    pub side_chat: Option<OnQuote>,
    pub highlight: OnHighlight,
}

pub type OnHighlight = Rc<dyn Fn(HighlightChange, &mut App)>;

type LinkPress = Rc<std::cell::Cell<Option<Point<Pixels>>>>;

/// Where each byte of a text is in the text its transcript row was searched in, in UTF-16 units.
pub type Sent = Rc<dyn Fn(usize) -> u32>;

/// How far inline code's box reaches past its glyphs, and the room the text beside it keeps.
pub const TINT_PAD: Pixels = px(4.);
/// How thick the line under a highlight is.
const HIGHLIGHT_LINE: Pixels = px(1.5);

pub struct RichText {
    id: ElementId,
    text: SharedString,
    styled: StyledText,
    links: Rc<Vec<(Range<usize>, String)>>,
    on_link: Option<OnLink>,
    /// Stretches drawn on a rounded tint as tall as their glyphs, as the Mac draws inline code.
    tinted: Vec<Range<usize>>,
    tint: Hsla,
    /// The height of the tint's glyphs, when they are smaller than the text's.
    tint_glyphs: Option<Pixels>,
    /// The names on chips, a skill's or a thread's, drawn on a chip's box with room left for it
    /// around them.
    skills: Vec<(Range<usize>, Kind)>,
    /// What leads the @mentions' chips among `skills`: their bots' faces.
    faces: Vec<(Range<usize>, skill_chip::Lead)>,
    /// The runs it was given, which the current match of finding recolours.
    runs: Option<Vec<TextRun>>,
    /// Highlighted words, on boxes behind them.
    highlights: Rc<Vec<Highlighted>>,
    /// What finding in the thread found, on boxes behind it, and whether each is the current match.
    found: Vec<(Range<usize>, bool)>,
    /// The transcript row it is in.
    row: Option<u64>,
    /// Where its bytes are in the text its row was searched in, which finding starts from.
    sent: Option<Sent>,
    /// It lies in a control, whose cursor it keeps in place of the I-beam.
    in_control: bool,
    on_quote: Option<Quoting>,
    /// As wide as its widest line rather than as the room it wraps in, as a bubble's text is.
    fitted: bool,
    /// The room its last line keeps for what is drawn at its end.
    trailing: Option<TrailingRoom>,
    /// Where it comes in the window's text, which a copied selection keeps to.
    order: u64,
}

/// The transcript row the last press fell in, if it fell in one, and what its text keeps, held
/// here too so that a selection in it lives on while the row is scrolled out of the list or laid
/// out again under another element.
#[derive(Default)]
struct PressedRow {
    row: Option<u64>,
    held: bool,
    kept: HashMap<ElementId, Kept>,
}

impl Global for PressedRow {}

/// Says where a press fell: in a transcript's row, or elsewhere. The window's root says it of
/// every press before the row does.
pub fn press_row(row: Option<u64>, cx: &mut App) {
    let pressed = cx.default_global::<PressedRow>();
    if pressed.row != row {
        pressed.kept.clear();
    }
    pressed.row = row;
    pressed.held = row.is_some();
}

/// What highlighting `words`, selected in the row pressed last, does.
pub fn highlight_change(words: &str, cx: &App) -> Option<HighlightChange> {
    let mut ids: Vec<String> = Vec::new();
    let mut all = true;
    let mut start = None;
    for kept in cx.try_global::<PressedRow>()?.kept.values() {
        let text = kept.copied.borrow();
        let Some(selected) = text.selected.clone().filter(|selected| !selected.is_empty()) else { continue };
        if let Some(sent) = &text.sent {
            let from = sent(selected.start);
            start = Some(start.map_or(from, |start: u32| start.min(from)));
        }
        let mut at = selected.start;
        let within = |range: &Range<usize>| range.start < selected.end && range.end > selected.start;
        for (range, id) in text.highlights.iter().filter(|(range, _)| within(range)) {
            all &= text.text[at..range.start.max(at)].trim().is_empty();
            at = range.end.min(selected.end);
            if !ids.iter().any(|held| held == id.as_ref()) {
                ids.push(id.to_string());
            }
        }
        all &= text.text[at..selected.end].trim().is_empty();
    }
    let start = start?;
    if all && !ids.is_empty() {
        return Some(HighlightChange::Remove(ids));
    }
    Some(HighlightChange::Add { words: words.to_string(), start })
}

/// The transcript row a press fell in while the button is still down after it.
pub fn held_row(cx: &App) -> Option<u64> {
    cx.try_global::<PressedRow>().filter(|pressed| pressed.held).and_then(|pressed| pressed.row)
}

/// The transcript row the last press fell in, if it fell in one.
pub fn pressed_row(cx: &App) -> Option<u64> {
    cx.try_global::<PressedRow>().and_then(|pressed| pressed.row)
}

fn kept_in_pressed_row(row: Option<u64>, id: &ElementId, cx: &App) -> Option<Kept> {
    let pressed = cx.try_global::<PressedRow>()?;
    (row.is_some() && pressed.row == row).then(|| pressed.kept.get(id).cloned()).flatten()
}

fn keep_in_pressed_row(row: Option<u64>, id: &ElementId, kept: &Kept, cx: &mut App) {
    let Some(pressed) = cx.try_global::<PressedRow>().map(|pressed| pressed.row) else { return };
    if row.is_none() || pressed != row {
        return;
    }
    cx.global_mut::<PressedRow>().kept.insert(id.clone(), kept.clone());
}

/// Ends the selection a press started when the button comes up, wherever it does. A control that
/// takes the click keeps the release from the selection, which would follow the pointer on without it.
pub fn watch_releases(window: &mut Window) {
    window.on_mouse_event(|event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
            cx.default_global::<PressedRow>().held = false;
            TextSelection::end(window, cx);
        }
    });
}

/// What text takes the keys with once a drag starts in it, inside the window's root, whose copy
/// shortcut then copies the selection.
struct SelectionFocus(FocusHandle);

impl Global for SelectionFocus {}

pub fn selection_focus(cx: &mut App) -> FocusHandle {
    if let Some(focus) = cx.try_global::<SelectionFocus>() {
        return focus.0.clone();
    }
    let focus = cx.focus_handle();
    cx.set_global(SelectionFocus(focus.clone()));
    focus
}

thread_local! {
    static PAINTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The next place in the window's text: text is laid out in the order it reads.
fn next_order() -> u64 {
    PAINTED.with(|painted| {
        painted.set(painted.get() + 1);
        painted.get()
    })
}

/// The scope text takes part in a selection with: the window's, unless it is in a transcript row
/// other than the one pressed last, whose text keeps apart in a scope never active.
fn scope_of(row: Option<u64>, cx: &App) -> TextSelectionScopeId {
    static APART: OnceLock<TextSelectionScopeId> = OnceLock::new();
    match (row, pressed_row(cx)) {
        (Some(row), Some(pressed)) if row != pressed => *APART.get_or_init(TextSelectionScopeId::new),
        _ => TextSelectionScopeId::default(),
    }
}

/// What a `RichText` keeps between frames: its part in the selection, the text it said it has,
/// what a copy of it takes, where a press on a link fell and where the link it underlines starts.
#[derive(Clone)]
pub struct Kept {
    handle: TextSelectionHandle,
    text: SharedString,
    copied: Rc<std::cell::RefCell<Copied>>,
    _redraws: Rc<Subscription>,
    link_press: LinkPress,
    underlined: Rc<std::cell::Cell<Option<usize>>>,
}

/// The text a copy takes from, with its links, and the part of it selected when it last painted.
#[derive(Default)]
struct Copied {
    text: SharedString,
    links: Rc<Vec<(Range<usize>, String)>>,
    highlights: Rc<Vec<Highlighted>>,
    sent: Option<Sent>,
    selected: Option<Range<usize>>,
}

impl Copied {
    fn markdown(&self) -> String {
        let range = self.selected.clone().unwrap_or(0..self.text.len());
        with_links(&self.text, range, &self.links)
    }
}

/// The text of `range`, with the links in it written as Markdown's.
fn with_links(text: &str, range: Range<usize>, links: &[(Range<usize>, String)]) -> String {
    let mut copied = String::new();
    let mut at = range.start;
    let mut links: Vec<_> = links.iter().collect();
    links.sort_by_key(|(link, _)| link.start);
    for (link, url) in links {
        let (start, end) = (link.start.max(at), link.end.min(range.end));
        if start >= end {
            continue;
        }
        copied.push_str(&text[at..start]);
        let words = &text[start..end];
        let bare = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
        if let Some(file) = crate::transcript::file_links::parse(url) {
            copied.push_str(&file.written);
        } else if let Some(quote) = crate::transcript::quotes::parse(url) {
            copied.push_str(&quote.written);
        } else if let Some(attachment) = crate::transcript::attachment_links::parse(url) {
            copied.push_str(attachment.written);
        } else if let Some((bot_id, server)) = crate::transcript::mention_cards::member_of(url) {
            let name = text[link.clone()].trim_matches(['\u{a0}', '\u{202f}', ' ']);
            match server {
                Some(server) => copied.push_str(&motile_protocol::bot_mentions::written(server, bot_id, name)),
                None => copied.push_str(&format!("@{name}")),
            }
        } else if words == url || words == bare {
            copied.push_str(words);
        } else {
            copied.push_str(&format!("[{words}]({url})"));
        }
        at = end;
    }
    copied.push_str(&text[at..range.end]);
    copied
}

impl RichText {
    /// What leads the @mention's chip over `name`: its bot's face, or the bot symbol.
    fn face(&self, name: &Range<usize>) -> skill_chip::Lead {
        let face = self.faces.iter().find(|(range, _)| range == name).map(|(_, lead)| lead.clone());
        face.unwrap_or(skill_chip::Lead::Symbol(Kind::Member.symbol()))
    }

    /// Text in the window's text style.
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        Self::styled(id, text.clone(), StyledText::new(text))
    }

    /// Text in runs of fonts and colours that cover all of it.
    pub fn with_runs(id: impl Into<ElementId>, text: impl Into<SharedString>, runs: Vec<TextRun>) -> Self {
        let text = text.into();
        let mut rich = Self::styled(id, text.clone(), StyledText::new(text).with_runs(runs.clone()));
        rich.runs = Some(runs);
        rich
    }

    /// Text in the window's text style, with stretches of it set off.
    pub fn with_highlights(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        highlights: Vec<(Range<usize>, HighlightStyle)>,
    ) -> Self {
        let text = text.into();
        Self::styled(id, text.clone(), StyledText::new(text).with_highlights(highlights))
    }

    fn styled(id: impl Into<ElementId>, text: SharedString, styled: StyledText) -> Self {
        Self {
            id: id.into(),
            styled,
            text,
            links: Rc::new(Vec::new()),
            on_link: None,
            tinted: Vec::new(),
            highlights: Rc::default(),
            tint: Hsla::transparent_black(),
            tint_glyphs: None,
            skills: Vec::new(),
            faces: Vec::new(),
            fitted: false,
            trailing: None,
            runs: None,
            found: Vec::new(),
            row: None,
            sent: None,
            in_control: false,
            on_quote: None,
            order: 0,
        }
    }

    /// The transcript row it is in, which a selection keeps to.
    pub fn row(mut self, row: u64) -> Self {
        self.row = Some(row);
        self
    }

    /// Says where its bytes are in the text its row was searched in, so that finding can start
    /// at one of its lines.
    pub fn sent(mut self, sent: Sent) -> Self {
        self.sent = Some(sent);
        self
    }

    /// Keeps the cursor of the control it lies in, which would show the I-beam over it.
    pub fn in_control(mut self, inside: bool) -> Self {
        self.in_control = inside;
        self
    }

    /// Takes the width of its widest line, without the space a line ends in, rather than the room
    /// it wraps in.
    pub fn fitted(mut self) -> Self {
        self.fitted = true;
        self
    }

    /// How wide it is when it is `fitted`, its letters `size` big and its lines wrapping at `width`.
    pub fn fitted_width(&self, size: Pixels, width: Pixels, window: &Window) -> Pixels {
        let system = window.text_system();
        let (runs, spacing, kept) = (self.runs.as_deref().unwrap_or_default(), self.tint_room(), self.kept_chips());
        let lines = system.shape_text_spaced(self.text.clone(), size, runs, &spacing, &kept, Some(width), None);
        lines.unwrap_or_default().iter().map(|line| line.fitted_width(system).0.ceil()).fold(px(0.), Pixels::max)
    }

    /// Keeps room after its last line for what is drawn at its end, as a chat's time.
    pub fn trailing(mut self, trailing: Option<TrailingRoom>) -> Self {
        self.trailing = trailing;
        self
    }

    /// Offers to quote a selection, at the top of its menu.
    pub fn quote(mut self, on_quote: Option<Quoting>) -> Self {
        self.on_quote = on_quote;
        self
    }

    pub fn tinted(mut self, ranges: Vec<Range<usize>>, tint: Hsla) -> Self {
        self.tinted = ranges;
        self.tint = tint;
        self
    }

    /// Sizes the tint for glyphs `size` big rather than the text's.
    pub fn tint_size(mut self, size: Pixels) -> Self {
        self.tint_glyphs = Some(size * 1.22);
        self
    }

    /// Where its glyphs are, once it has been laid out this frame.
    pub fn text_layout(&self) -> TextLayout {
        self.styled.layout().clone()
    }

    pub fn skills(mut self, names: Vec<(Range<usize>, Kind)>) -> Self {
        self.skills = names;
        self
    }

    pub fn faces(mut self, faces: Vec<(Range<usize>, skill_chip::Lead)>) -> Self {
        self.faces = faces;
        self
    }

    /// Sets off the highlighted words. Nothing that changes the layout.
    pub fn highlights(mut self, highlights: Vec<Highlighted>) -> Self {
        self.highlights = Rc::new(highlights);
        self
    }

    /// Sets off what finding in the thread found, by bytes of the text, the current match in its
    /// own colours. Nothing that changes the layout.
    pub fn found(mut self, found: Vec<(Range<usize>, bool)>, cx: &App) -> Self {
        if found.is_empty() {
            return self;
        }
        let current = found.iter().find(|(_, current)| *current).map(|(range, _)| range.clone());
        if let (Some(current), Some(runs)) = (current, self.runs.as_ref()) {
            let color = crate::theme::colors(cx).find_current_foreground;
            let runs = recoloured(runs, current, color);
            self.styled = StyledText::new(self.text.clone()).with_runs(runs);
        }
        self.found = found;
        self
    }

    /// Each chip with the room around its name, which a line breaks only when it is wider than the
    /// line.
    fn kept_chips(&self) -> Vec<Range<usize>> {
        const ROOM: [char; 2] = ['\u{a0}', '\u{202f}'];
        let text = self.text.as_ref();
        self.skills
            .iter()
            .map(|(name, _)| {
                let start = text[..name.start].trim_end_matches(ROOM).len();
                let after = &text[name.end..];
                start..name.end + after.len() - after.trim_start_matches(ROOM).len()
            })
            .collect()
    }

    /// The room the text beside each tinted stretch keeps from it, but at the ends of its lines.
    fn tint_room(&self) -> Vec<(usize, Pixels)> {
        tint_room(&self.text, &self.tinted)
    }

    /// The tint behind a stretch, a rounded box on each line it reaches, `pad` longer than its
    /// glyphs at each end. The room after its end, kept past its glyphs, isn't tinted.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_tint(
        text: &str,
        layout: &TextLayout,
        range: Range<usize>,
        height: Pixels,
        pad: Pixels,
        room: Pixels,
        color: Hsla,
        window: &mut Window,
    ) {
        let inset = (layout.line_height() - height) / 2.;
        for (from_x, to_x, top) in line_spans(text, layout, range, room) {
            let tint = Bounds::from_corners(point(from_x - pad, top + inset), point(to_x + pad, top + inset + height));
            window.paint_quad(fill(tint, color).corner_radii(px(4.)));
        }
    }

    /// The box behind a match, rounded only where it starts and ends, not where a line wraps, or the
    /// line under a highlight, clear of its letters and rounded on every line of the text, which goes
    /// under all of the inline code its lines start or end with.
    fn paint_marked(
        &self,
        layout: &TextLayout,
        range: Range<usize>,
        height: Pixels,
        highlight: bool,
        color: Hsla,
        window: &mut Window,
    ) {
        let pad = if highlight { px(0.) } else { px(2.) };
        let reach = |on_code: &dyn Fn(&Range<usize>) -> bool| match highlight && self.tinted.iter().any(on_code) {
            true => TINT_PAD,
            false => pad,
        };
        let trail = reach(&|code| code.end == range.end);
        let room = self.tint_room().into_iter().find(|(at, _)| highlight && *at == range.end);
        let room = room.filter(|_| trail != pad).map_or(px(0.), |(_, room)| room);
        let inset = (layout.line_height() - height) / 2.;
        for line in hard_lines(&self.text, range.clone()) {
            let after = if line.end == range.end { room } else { px(0.) };
            let pieces = line_spans(&self.text, layout, line.clone(), after);
            let right_to_left = layout
                .line_layout_for_index(line.start)
                .and_then(|line| line.reading_order.as_ref()?.first().map(|order| order.right_to_left()));
            let in_order = right_to_left.is_none();
            let wraps = wraps_in(&self.text, layout, &line);
            let tops: Vec<Pixels> = pieces.iter().map(|(_, _, top)| *top).collect();
            for (index, (from_x, to_x, top)) in pieces.into_iter().enumerate() {
                let wrapped = |at: Option<&usize>| at.filter(|_| in_order).copied();
                let before = match wrapped(index.checked_sub(1).and_then(|before| wraps.get(before))) {
                    Some(at) => reach(&|code| code.start <= at && at < code.end),
                    None if in_order => reach(&|code| code.start == line.start),
                    None => pad,
                };
                let past = match wrapped(wraps.get(index)) {
                    Some(at) => reach(&|code| code.start < at && at < code.end),
                    None if in_order && line.end == range.end => trail,
                    None => pad,
                };
                let (left, right, top, bottom) = (from_x - before, to_x + past, top + inset, top + inset + height);
                if highlight {
                    let under = (bottom + px(1.)).round();
                    let line = Bounds::from_corners(point(left, under), point(right, under + HIGHLIGHT_LINE));
                    window.paint_quad(fill(line, color).corner_radii(HIGHLIGHT_LINE / 2.));
                    continue;
                }
                let cuts = wrap_cuts(&tops, index, right_to_left.unwrap_or(false));
                let mark = Bounds::from_corners(point(left, top), point(right, bottom));
                let (left, right) = (if cuts.0 { px(0.) } else { px(4.) }, if cuts.1 { px(0.) } else { px(4.) });
                let corners = Corners { top_left: left, bottom_left: left, top_right: right, bottom_right: right };
                window.paint_quad(fill(mark, color).corner_radii(corners));
            }
        }
    }

    /// The line under a link on each line it reaches, where the text's own underline would be.
    fn paint_underline(text: &str, layout: &TextLayout, range: Range<usize>, color: Hsla, window: &mut Window) {
        let Some(line) = layout.line_layout_for_index(range.start) else { return };
        let below =
            underline_y_offset(layout.line_height(), line.unwrapped_layout.ascent, line.unwrapped_layout.descent);
        let style = UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false };
        for (from_x, to_x, top) in line_spans(text, layout, range, px(0.)) {
            window.paint_underline(point(from_x, top + below), to_x - from_x, &style);
        }
    }

    pub fn links(
        mut self,
        links: Vec<(Range<usize>, String)>,
        on_link: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.links = Rc::new(links);
        self.on_link = Some(Rc::new(on_link));
        self
    }

    /// Underlines the link the pointer rests on, unless it is a chip, and draws again when the
    /// pointer goes onto another or off it.
    fn underline_hovered_link(
        &self,
        layout: &TextLayout,
        hitbox: &Hitbox,
        underlined: &Rc<std::cell::Cell<Option<usize>>>,
        window: &mut Window,
        cx: &App,
    ) {
        let plain: Vec<Range<usize>> =
            self.links.iter().filter(|(_, url)| !is_chip(url)).map(|(range, _)| range.clone()).collect();
        if plain.is_empty() {
            return;
        }
        let under = {
            let (layout, hitbox) = (layout.clone(), hitbox.clone());
            move |position: Point<Pixels>, window: &Window| -> Option<Range<usize>> {
                if !hitbox.is_hovered(window) {
                    return None;
                }
                let index = layout.index_for_position(position).ok()?;
                plain.iter().find(|range| range.contains(&index)).cloned()
            }
        };
        let now = under(window.mouse_position(), window);
        if let Some(range) = now.clone() {
            let color = self
                .runs
                .as_ref()
                .and_then(|runs| run_at(runs, range.start))
                .map_or(crate::theme::colors(cx).primary, |run| run.color);
            Self::paint_underline(&self.text, layout, range, color, window);
        }
        underlined.set(now.map(|range| range.start));
        let underlined = underlined.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
            if phase.bubble() && under(event.position, window).map(|range| range.start) != underlined.get() {
                window.refresh();
            }
        });
    }

    /// Says which chip of a thread, a reply or a file the pointer rests on, to light it and show a
    /// thread's card.
    fn follow_thread_hovers(&self, layout: &TextLayout, hitbox: &Hitbox, window: &mut Window) {
        let threads: Vec<(Range<usize>, String)> = self.links.iter().filter(|(_, url)| is_chip(url)).cloned().collect();
        if threads.is_empty() {
            return;
        }
        let (text, layout, hitbox, owner) = (self.text.clone(), layout.clone(), hitbox.clone(), self.id.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let under =
                hitbox.is_hovered(window).then(|| thread_under(&text, &layout, &threads, event.position)).flatten();
            crate::transcript::thread_links::hover(&owner, under, cx);
        });
        window.on_mouse_event(|_: &ScrollWheelEvent, phase, _, cx| {
            if phase.bubble() {
                crate::transcript::thread_links::leave(cx);
            }
        });
        window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
            if phase.bubble() {
                crate::transcript::thread_links::leave(cx);
            }
        });
    }

    /// Once a press said which row it fell in, the text of a row says again, before the press
    /// can start a selection, whether it takes part in it. A right click on text with the
    /// selection in it offers to copy the selection, and to quote it where that is offered.
    fn listen_for_presses(
        &self,
        handle: &TextSelectionHandle,
        hitbox: &Hitbox,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        if let Some(row) = self.row {
            let (handle, registered, order) = (handle.clone(), hitbox.clone(), self.order);
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                let registration = TextSelectionRegistration::new(registered.clone(), bounds)
                    .with_scope(scope_of(Some(row), cx))
                    .with_document_order(order)
                    .with_text_bounds(vec![bounds]);
                handle.register(registration, window, cx);
            });
        }
        let (handle, hitbox, on_quote) = (handle.clone(), hitbox.clone(), self.on_quote.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || event.button != MouseButton::Right || !hitbox.is_hovered(window) {
                return;
            }
            if handle.snapshot(cx).is_none() {
                return;
            }
            let selected = TextSelection::selected_text(window, cx);
            if selected.trim().is_empty() {
                return;
            }
            cx.stop_propagation();
            let change = highlight_change(&selected, cx);
            text_menu(selected, on_quote.clone(), change).show(event.position, window, cx);
        });
    }

    /// A range of the text as it shows, `shown` bytes long, in the whole text: the "…" it is cut
    /// with stands for all that it leaves out.
    fn in_whole_text(&self, range: Range<usize>, shown: usize) -> Range<usize> {
        if shown == self.text.len() {
            return range;
        }
        let cut = shown.saturating_sub('…'.len_utf8());
        let end = if range.end > cut { self.text.len() } else { range.end };
        range.start.min(cut)..end
    }

    fn paint_selection(layout: &TextLayout, range: Range<usize>, color: Hsla, window: &mut Window) {
        if layout.line_layouts().iter().any(|line| line.reading_order.is_some()) {
            for quad in right_to_left_selection(layout, range) {
                window.paint_quad(fill(quad, color));
            }
            return;
        }
        let (Some(start), Some(end)) = (layout.position_for_index(range.start), layout.position_for_index(range.end))
        else {
            return;
        };
        let bounds = layout.bounds();
        let line_height = layout.line_height();
        let mut quads = Vec::new();
        if start.y == end.y {
            quads.push(Bounds::from_corners(start, point(end.x, end.y + line_height)));
        } else {
            quads.push(Bounds::from_corners(start, point(bounds.right(), start.y + line_height)));
            if end.y > start.y + line_height {
                quads.push(Bounds::from_corners(
                    point(bounds.left(), start.y + line_height),
                    point(bounds.right(), end.y),
                ));
            }
            quads.push(Bounds::from_corners(point(bounds.left(), end.y), point(end.x, end.y + line_height)));
        }
        for quad in quads {
            window.paint_quad(fill(quad, color));
        }
    }
}

/// The room beside tinted stretches for the ends of their tints.
pub fn tint_room(text: &str, tinted: &[Range<usize>]) -> Vec<(usize, Pixels)> {
    let bytes = text.as_bytes();
    let beside = |at: usize| bytes.get(at).is_some_and(|byte| *byte != b'\n');
    let room = tinted.iter().flat_map(|range| {
        let before = (range.start > 0 && beside(range.start - 1)).then_some((range.start, TINT_PAD));
        let after = beside(range.end).then_some((range.end, TINT_PAD));
        before.into_iter().chain(after)
    });
    room.collect()
}

impl IntoElement for RichText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RichText {
    type RequestLayoutState = Kept;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let (kept, changed) =
            window.with_element_state(global_id.expect("RichText has an id"), |kept: Option<Kept>, window| {
                let kept = kept.or_else(|| kept_in_pressed_row(self.row, &self.id, cx)).unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new(self.text.clone(), cx);
                    // Selecting takes the keys from a field, as a text view of the Mac's becomes the
                    // first responder, so that ⌘C copies the selection.
                    handle.focus_with(|window, cx| window.focus(&selection_focus(cx), cx), cx);
                    let copied = Rc::new(std::cell::RefCell::new(Copied::default()));
                    let source = copied.clone();
                    handle.copy_with(move |_| source.borrow().markdown(), cx);
                    let redraws = Rc::new(handle.refresh_window_on_change(window, cx));
                    Kept {
                        handle,
                        text: self.text.clone(),
                        copied,
                        _redraws: redraws,
                        link_press: Rc::default(),
                        underlined: Rc::default(),
                    }
                });
                let changed = kept.text != self.text;
                let kept = Kept { text: self.text.clone(), ..kept };
                ((kept.clone(), changed), kept)
            });
        if changed {
            kept.handle.set_fallback_copy_text(self.text.to_string(), cx);
        }
        keep_in_pressed_row(self.row, &self.id, &kept, cx);
        {
            let mut copied = kept.copied.borrow_mut();
            copied.text = self.text.clone();
            copied.links = self.links.clone();
            copied.highlights = self.highlights.clone();
            copied.sent = self.sent.clone();
        }
        let styled = std::mem::replace(&mut self.styled, StyledText::new(""));
        let styled = styled.with_spacing(self.tint_room()).with_kept(self.kept_chips()).with_trailing(self.trailing);
        self.styled = if self.fitted { styled.with_fitted_width() } else { styled };
        let (layout_id, ()) = self.styled.request_layout(global_id, inspector_id, window, cx);
        (layout_id, kept)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        kept: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled.prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.order = next_order();
        let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
            .with_scope(scope_of(self.row, cx))
            .with_document_order(self.order)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&kept.handle, window, cx);
        kept.handle.register(registration, window, cx);
        if self.on_quote.is_some() {
            let laid_out = Selectable {
                handle: kept.handle.clone(),
                text: self.text.clone(),
                layout: self.styled.layout().clone(),
                bounds,
                highlights: self.highlights.clone(),
            };
            SELECTABLE.with_borrow_mut(|collected| collected.as_mut().map(|collected| collected.push(laid_out)));
        }
        hitbox
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        kept: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.styled.layout().clone();
        if let (Some(row), Some(sent)) = (self.row, self.sent.clone()) {
            PAINTED_TEXT.with_borrow_mut(|painted| {
                painted.push(PaintedText {
                    row,
                    text: self.text.clone(),
                    layout: layout.clone(),
                    links: self.links.clone(),
                    highlights: self.highlights.clone(),
                    sent,
                })
            });
        }
        let shown = if layout.len() == self.text.len() { self.text.clone() } else { layout.text().into() };
        let projection = kept.handle.update_runs(&[TextSelectionRun::new(shown, layout.clone(), bounds)], cx);
        if !self.in_control {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }
        self.listen_for_presses(&kept.handle, hitbox, bounds, window);
        let glyphs =
            self.tint_glyphs.unwrap_or_else(|| window.text_style().font_size.to_pixels(window.rem_size()) * 1.22);
        let room = self.tint_room();
        let behind = window.text_style().font_size.to_pixels(window.rem_size()) * 1.22 + px(2.);
        for range in self.tinted.clone() {
            let after = room.iter().find(|(at, _)| *at == range.end).map_or(px(0.), |(_, room)| *room);
            Self::paint_tint(&self.text, &layout, range, glyphs, TINT_PAD, after, self.tint, window);
        }
        for (range, _) in self.highlights.iter() {
            let color = crate::theme::colors(cx).highlight;
            self.paint_marked(&layout, range.clone(), behind, true, color, window);
        }
        if !self.found.is_empty() {
            let c = crate::theme::colors(cx);
            for (range, current) in self.found.clone() {
                let color = if current { c.find_current } else { c.find_match };
                if current {
                    note_current_match(&layout, range.clone());
                }
                self.paint_marked(&layout, range, behind, false, color, window);
            }
        }
        for (name, kind) in self.skills.clone() {
            let pieces = line_spans(&self.text, &layout, name.clone(), px(0.));
            if pieces.is_empty() {
                continue;
            }
            let opened = matches!(
                kind,
                Kind::Thread | Kind::Quote | Kind::Reply | Kind::File | Kind::Model(_) | Kind::Server(_) | Kind::Member
            )
            .then(|| self.links.iter().find(|(range, _)| range.contains(&name.start)).map(|(_, url)| url.clone()))
            .flatten();
            let (lead, lit) = match &opened {
                Some(url) => {
                    let lit = crate::transcript::thread_links::lit(&self.id, url, cx)
                        || crate::transcript::mention_cards::holds(&self.id, url, cx);
                    match kind {
                        Kind::Thread => (crate::transcript::thread_links::lead(url, window, cx), lit),
                        Kind::Model(agent) => (crate::ui::logos::agent_lead(agent, window, cx), lit),
                        Kind::Member => (self.face(&name), lit),
                        _ => (skill_chip::Lead::Symbol(kind.symbol()), lit),
                    }
                }
                None if kind == Kind::Member => (self.face(&name), false),
                None => (skill_chip::Lead::Symbol(kind.symbol()), false),
            };
            let last = pieces.len() - 1;
            let tight = skill_chip::punctuated(&self.text[name.end..]);
            for (index, piece) in pieces.into_iter().enumerate() {
                let ends = skill_chip::Ends { start: index == 0, end: index == last, tight };
                skill_chip::paint_box(piece, layout.line_height(), ends, kind, &lead, lit, window, cx);
            }
        }
        let selected = projection.ranges().iter().flatten().next().cloned();
        kept.copied.borrow_mut().selected = selected.map(|range| self.in_whole_text(range, layout.len()));
        let color = gpui_kit::base::Theme::global(cx).tokens.colors.selection;
        for range in projection.ranges().iter().flatten().cloned() {
            Self::paint_selection(&layout, range, color, window);
        }
        self.styled.paint(global_id, inspector_id, bounds, &mut (), &mut (), window, cx);

        if self.links.is_empty() {
            return;
        }
        let link_at = {
            let links = self.links.clone();
            let layout = layout.clone();
            move |position: Point<Pixels>| -> Option<String> {
                let index = layout.index_for_position(position).ok()?;
                links.iter().find(|(range, _)| range.contains(&index)).map(|(_, url)| url.clone())
            }
        };
        if !self.in_control && hitbox.is_hovered(window) && link_at(window.mouse_position()).is_some() {
            window.set_cursor_style(CursorStyle::Arrow, hitbox);
        }
        self.underline_hovered_link(&layout, hitbox, &kept.underlined, window, cx);
        self.follow_thread_hovers(&layout, hitbox, window);
        let Some(on_link) = self.on_link.clone() else { return };
        let hitbox = hitbox.clone();
        let pressed = kept.link_press.clone();
        let down = pressed.clone();
        let down_link = link_at.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            if phase.bubble()
                && event.button == MouseButton::Left
                && hitbox.is_hovered(window)
                && down_link(event.position).is_some()
            {
                down.set(Some(event.position));
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || event.button != MouseButton::Left {
                return;
            }
            let Some(start) = pressed.take() else { return };
            // A drag selects; only a click opens the link.
            let moved = (event.position.x - start.x).abs() + (event.position.y - start.y).abs();
            if moved > px(4.) {
                return;
            }
            if let Some(url) = link_at(event.position) {
                on_link(&url, window, cx);
            }
        });
    }
}

/// The parts of a stretch of the text between its line breaks.
fn hard_lines(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let Some(words) = text.get(range.clone()) else { return vec![range] };
    let mut start = range.start;
    let lines = words.split('\n').map(|line| {
        let part = start..start + line.len();
        start = part.end + 1;
        part
    });
    lines.filter(|part| !part.is_empty()).collect()
}

/// Whether the left and the right of a piece are cut where its line wraps, among the pieces of one
/// paragraph with their lines at `tops`, from the left on each line.
fn wrap_cuts(tops: &[Pixels], index: usize, right_to_left: bool) -> (bool, bool) {
    let top = tops[index];
    let leftmost = index == 0 || tops[index - 1] != top;
    let rightmost = tops.get(index + 1).is_none_or(|next| *next != top);
    let (goes_before, goes_on) = (tops[0] != top, tops[tops.len() - 1] != top);
    let (left, right) = if right_to_left { (goes_on, goes_before) } else { (goes_before, goes_on) };
    (left && leftmost, right && rightmost)
}

/// Where the lines wrap within a stretch of one paragraph.
fn wraps_in(text: &str, layout: &TextLayout, range: &Range<usize>) -> Vec<usize> {
    let Some(line) = layout.line_layout_for_index(range.start) else { return Vec::new() };
    let line_start = text[..range.start.min(text.len())].rfind('\n').map_or(0, |at| at + 1);
    line.wrap_indices().map(|at| line_start + at).filter(|at| *at > range.start && *at < range.end).collect()
}

/// Where a stretch of the text is on each line it reaches: from, to and the line's top. The room
/// after its end, kept past its glyphs, is left out, and so are the spaces a line ends with.
fn line_spans(text: &str, layout: &TextLayout, range: Range<usize>, room: Pixels) -> Vec<(Pixels, Pixels, Pixels)> {
    let Some(line) = layout.line_layout_for_index(range.start) else { return Vec::new() };
    let line_start = text[..range.start.min(text.len())].rfind('\n').map_or(0, |at| at + 1);
    let left = layout.bounds().left();
    if let Some(rows) = &line.reading_order {
        let Some(first) = layout.position_for_index(line_start) else { return Vec::new() };
        let within = range.start - line_start..range.end - line_start;
        let spans = rows.iter().enumerate().flat_map(|(row, order)| {
            let top = first.y + layout.line_height() * row as f32;
            order.spans(within.clone()).into_iter().map(move |span| (left + span.start, left + span.end, top))
        });
        return spans.collect();
    }
    let breaks = wraps_in(text, layout, &range);
    let starts = std::iter::once(range.start).chain(breaks.iter().copied());
    let ends = breaks.iter().copied().chain(std::iter::once(range.end));
    starts
        .zip(ends)
        .enumerate()
        .filter_map(|(index, (from, to))| {
            let to = if to == range.end { to } else { from + text[from..to].trim_end_matches(' ').len() };
            // An index where a line wraps is placed at the end of the line before it.
            let mut end = layout.position_for_index(to)?;
            if to == range.end {
                end.x -= room;
            }
            let from_x = match layout.position_for_index(from) {
                Some(start) if index == 0 && start.y == end.y => start.x,
                _ => left,
            };
            (end.x > from_x).then_some((from_x, end.x, end.y))
        })
        .collect()
}

/// What a selection lights in text with letters that read from right to left: they can stand apart
/// on a line, and a line the selection goes on past is lit to the edge it goes on at.
fn right_to_left_selection(layout: &TextLayout, range: Range<usize>) -> Vec<Bounds<Pixels>> {
    let bounds = layout.bounds();
    let line_height = layout.line_height();
    let (mut lit, mut top, mut line_start) = (Vec::new(), bounds.top(), 0);
    for line in layout.line_layouts() {
        let starts: Vec<usize> = std::iter::once(0).chain(line.wrap_indices()).collect();
        let ends = starts.iter().skip(1).copied().chain(std::iter::once(line.len()));
        for (row, (start, end)) in starts.iter().copied().zip(ends).enumerate() {
            let row_top = top;
            top += line_height;
            let (start, end) = (line_start + start, line_start + end);
            if range.end <= start || range.start > end {
                continue;
            }
            let selected = range.start.max(start) - line_start..range.end.min(end) - line_start;
            let order = line.reading_order.as_ref().and_then(|rows| rows.get(row));
            let shaped = &line.unwrapped_layout;
            let mut spans = match order {
                Some(order) => order.spans(selected),
                None => {
                    let left = shaped.x_for_index(starts[row]);
                    vec![shaped.x_for_index(selected.start) - left..shaped.x_for_index(selected.end) - left]
                }
            };
            let (before, after) = (range.start < start, range.end > end);
            let turned = order.is_some_and(|order| order.right_to_left());
            let (left, right) = if turned { (after, before) } else { (before, after) };
            if let Some(first) = spans.first_mut().filter(|_| left) {
                first.start = px(0.);
            }
            if let Some(last) = spans.last_mut().filter(|_| right) {
                last.end = bounds.size.width;
            }
            lit.extend(spans.into_iter().map(|span| {
                let left = bounds.left();
                Bounds::from_corners(point(left + span.start, row_top), point(left + span.end, row_top + line_height))
            }));
        }
        line_start += line.len() + 1;
    }
    lit
}

/// Where what is drawn over a range of the text starts: at its left, whichever way it reads.
pub fn left_of(layout: &TextLayout, range: Range<usize>) -> Option<Point<Pixels>> {
    let start = layout.position_for_index(range.start)?;
    let Some(_) = layout.line_layout_for_index(range.start)?.reading_order.as_ref() else { return Some(start) };
    let spans = line_spans(&layout.text(), layout, range, px(0.));
    spans.first().map(|(left, _, top)| point(*left, *top))
}

/// Whether the address is a chip's: a thread's, a reply's, a file's, an attachment's, a model's, a
/// server's or a group chat member's, which opens in the app.
fn is_chip(url: &str) -> bool {
    url.starts_with(motile_protocol::thread_links::SCHEME)
        || crate::transcript::mention_cards::opens(url)
        || crate::transcript::file_links::parse(url).is_some()
        || crate::transcript::quotes::parse(url).is_some()
        || crate::transcript::attachment_links::parse(url).is_some()
}

/// The thread whose chip is at `position`, and where the box of the piece under it is.
fn thread_under(
    text: &str,
    layout: &TextLayout,
    threads: &[(Range<usize>, String)],
    position: Point<Pixels>,
) -> Option<(String, Bounds<Pixels>)> {
    let index = layout.index_for_position(position).ok()?;
    let (range, url) = threads.iter().find(|(range, _)| range.contains(&index))?;
    let line_height = layout.line_height();
    let pieces = line_spans(text, layout, range.clone(), px(0.));
    let under = pieces.iter().find(|(_, _, top)| position.y >= *top && position.y < *top + line_height);
    let (from, to, top) = under.or(pieces.first()).copied()?;
    let (top, bottom) = skill_chip::box_span(top, line_height);
    Some((url.clone(), Bounds::from_corners(point(from, top), point(to, bottom))))
}

/// What a right click on selected text offers, as the Mac's text views offer it: Copy first, then
/// Quote, Side Chat and Highlight where the words can be quoted.
fn text_menu(selected: String, on_quote: Option<Quoting>, change: Option<HighlightChange>) -> crate::ui::menu::Menu {
    let query = search_url(&selected);
    let copied = selected.clone();
    let menu = crate::ui::menu::Menu::new()
        .symbol_item("Copy", "copy", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())));
    let menu = match on_quote {
        Some(Quoting { quote, side_chat, highlight }) => {
            let words = selected.clone();
            let menu = menu.symbol_item("Quote", "quote", move |_, cx| quote(words.clone(), cx));
            let menu = match side_chat {
                Some(side_chat) => {
                    let words = selected.clone();
                    menu.symbol_item("Side Chat", "messages-square", move |_, cx| side_chat(words.clone(), cx))
                }
                None => menu,
            };
            match change {
                Some(change) => {
                    menu.symbol_item(change.title(), change.symbol(), move |_, cx| highlight(change.clone(), cx))
                }
                None => menu,
            }
        }
        None => menu,
    };
    menu.separator().symbol_item("Search with Google", "search", move |_, cx| cx.open_url(&query))
}

/// Google's results for the words.
fn search_url(words: &str) -> String {
    let query: String = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("https://www.google.com/search?q={query}")
}

// Markdown a panel shows, a pull request's description or an issue's, drawn as the transcript
// draws a reply but at the panel's size.

use crate::theme::{self, TextSize, colors};
use crate::transcript::columns::{CellText, markdown_widths};
use crate::transcript::prose::{self, ParaStyle, PreparedProse, ProseBlock, TextPara};

fn panel_font(family: &str, weight: FontWeight, italic: bool) -> Font {
    Font {
        family: SharedString::from(family.to_string()),
        features: FontFeatures::default(),
        fallbacks: None,
        weight,
        style: if italic { FontStyle::Italic } else { FontStyle::Normal },
    }
}

fn plain_run(len: usize, font: Font, color: Hsla) -> TextRun {
    TextRun { len, font, color, background_color: None, underline: None, strikethrough: None }
}

pub fn prose_runs(para: &TextPara, color: Hsla, weight: FontWeight, cx: &App) -> Vec<TextRun> {
    let c = colors(cx);
    let text = para.text.as_ref();
    let mut cuts: Vec<usize> = vec![0, text.len()];
    cuts.extend(para.runs.iter().flat_map(|(range, _)| [range.start, range.end]));
    cuts.extend(para.links.iter().flat_map(|(range, _)| [range.start, range.end]));
    cuts.retain(|cut| *cut <= text.len() && text.is_char_boundary(*cut));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter(|pair| pair[1] > pair[0])
        .map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let covers = |range: &Range<usize>| range.start <= start && range.end >= end;
            let bits = para.runs.iter().filter(|(range, _)| covers(range)).fold(0, |bits, (_, run)| bits | run);
            let link = para.links.iter().any(|(range, _)| covers(range));
            let (code, bold) = (prose::is_code(bits), prose::is_bold(bits));
            let font = if code {
                panel_font(theme::mono_font(), if bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, false)
            } else {
                panel_font(theme::UI_FONT, if bold { FontWeight::SEMIBOLD } else { weight }, prose::is_italic(bits))
            };
            let run_color = if link {
                c.primary
            } else if code || bold {
                c.foreground
            } else {
                color
            };
            let mut run = plain_run(end - start, font, run_color);
            run.strikethrough =
                prose::is_strike(bits).then(|| StrikethroughStyle { thickness: px(1.), color: Some(run_color) });
            run
        })
        .collect()
}

fn prose_paragraph(
    id: ElementId,
    para: &TextPara,
    color: Hsla,
    weight: FontWeight,
    on_link: &OnLink,
    cx: &App,
) -> AnyElement {
    if para.text.is_empty() {
        return div().into_any_element();
    }
    let tint = colors(cx).background_accent;
    let code: Vec<Range<usize>> =
        para.runs.iter().filter(|(_, bits)| prose::is_code(*bits)).map(|(range, _)| range.clone()).collect();
    RichText::with_runs(id, para.text.clone(), prose_runs(para, color, weight, cx))
        .links(para.links.clone(), {
            let on_link = on_link.clone();
            move |url, window, cx| on_link(url, window, cx)
        })
        .tinted(code, tint)
        .into_any_element()
}

/// Code with its colours in a box on the `surface` it lies on, its long lines wrapped.
pub fn code_block(
    id: &str,
    code: &SharedString,
    spans: &[(Range<usize>, u32)],
    surface: theme::Surface,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let base = panel_font(theme::mono_font(), FontWeight::NORMAL, false);
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, colour) in spans {
        if range.start < at || range.end > code.len() {
            continue;
        }
        if range.start > at {
            runs.push(plain_run(range.start - at, base.clone(), c.foreground));
        }
        let color = c.syntax.get(*colour as usize).copied().unwrap_or(c.foreground);
        runs.push(plain_run(range.end - range.start, base.clone(), color));
        at = range.end;
    }
    if at < code.len() {
        runs.push(plain_run(code.len() - at, base, c.foreground));
    }
    div()
        .w_full()
        .p(px(10.))
        .bg(surface.layer(theme::Layer::Box, c))
        .rounded(px(theme::Radius::LG))
        .font_family(theme::mono_font())
        .text_size(TextSize::Xs)
        .line_height(px(17.))
        .text_color(c.foreground)
        .when(!code.is_empty(), |block| {
            block.child(RichText::with_runs(SharedString::from(format!("{id}-code")), code.clone(), runs))
        })
}

/// Prose at `size`: its paragraphs, lists, quotes, code, rules and tables, whose links `on_link`
/// opens.
pub fn prose_blocks(
    id: &str,
    prepared: &PreparedProse,
    size: TextSize,
    surface: theme::Surface,
    on_link: OnLink,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let line = (size.points() * 1.5).round();
    let count = prepared.blocks.len();
    let mut column = div().w_full().flex().flex_col();
    for (index, block) in prepared.blocks.iter().enumerate() {
        let last = index + 1 == count;
        let block_id = SharedString::from(format!("{id}-{index}"));
        let element = match block {
            ProseBlock::Para(para) => {
                let (text_size, text_line, weight, color, after) = match &para.style {
                    ParaStyle::Heading(level) => {
                        let scale = size.points() / theme::PROSE_SIZE.points();
                        let heading = TextSize::nearest(theme::heading_size(*level).points() * scale);
                        (heading, (heading.points() * 1.25).round(), FontWeight::SEMIBOLD, c.foreground, 6.)
                    }
                    ParaStyle::Body => (size, line, FontWeight::NORMAL, c.prose_foreground, 8.),
                    ParaStyle::ListItem { .. } => (size, line, FontWeight::NORMAL, c.prose_foreground, 3.),
                    ParaStyle::Quote(_) => (size, line, FontWeight::NORMAL, c.muted_foreground, 6.),
                };
                let body = div()
                    .text_size(text_size)
                    .line_height(px(text_line))
                    .text_color(color)
                    .child(prose_paragraph(block_id.into(), para, color, weight, &on_link, cx));
                let quote_bars = |depth: u8| {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(1.))
                        .flex()
                        .gap(px(12.))
                        .children((0..depth).map(|_| div().w(px(2.)).h_full().bg(c.border)))
                };
                let element = match &para.style {
                    ParaStyle::ListItem { depth, marker, quote } => {
                        let quote_indent = *quote as f32 * 14.;
                        let overrun = marker.as_ref().map_or(0., |marker| marker_overrun(marker, text_size, 20., cx));
                        div()
                            .relative()
                            .pl(px(quote_indent + *depth as f32 * 20. + overrun))
                            .when(*quote > 0, |item| item.child(quote_bars(*quote)))
                            .when_some(marker.clone(), |item, marker| {
                                item.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left(px(quote_indent + (*depth as f32 - 1.) * 20. + MARKER_INDENT))
                                        .text_size(text_size)
                                        .line_height(px(text_line))
                                        .text_color(color)
                                        .child(marker),
                                )
                            })
                            .child(body)
                    }
                    ParaStyle::Quote(depth) => {
                        div().relative().pl(px(*depth as f32 * 14.)).child(quote_bars(*depth)).child(body)
                    }
                    _ => body,
                };
                div()
                    .pt(px(para.extra_above))
                    .when(!last, |block| block.pb(px(after)))
                    .child(element)
                    .into_any_element()
            }
            ProseBlock::Code(code) => div()
                .ml(px(code.indent))
                .when(!last, |block| block.pb(px(8.)))
                .child(code_block(&block_id, &code.code, code.spans.as_deref().unwrap_or(&[]), surface, cx))
                .into_any_element(),
            ProseBlock::Rule => div().py(px(6.)).child(div().w_full().h(px(1.)).bg(c.border)).into_any_element(),
            ProseBlock::Table { columns, rows, extra_above } => div()
                .pt(px(*extra_above))
                .when(!last, |block| block.pb(px(8.)))
                .child(ProseTable {
                    id: block_id,
                    columns: *columns,
                    rows: rows.clone(),
                    size,
                    line,
                    ground: surface.color(c),
                    on_link: on_link.clone(),
                })
                .into_any_element(),
        };
        column = column.child(element);
    }
    column
}

/// A table of prose, its columns as wide as their widest cell up to a scrolling table's, and never
/// narrower than their widest word, scrolling sideways past the panel's width.
#[derive(IntoElement)]
struct ProseTable {
    id: SharedString,
    columns: usize,
    rows: Vec<Vec<prose::TableCell>>,
    size: TextSize,
    line: f32,
    ground: Hsla,
    on_link: OnLink,
}

impl RenderOnce for ProseTable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const SIDE: f32 = 8.;
        let c = colors(cx);
        let weight = |header: bool| if header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
        let set = |cell: &prose::TableCell| CellText {
            text: cell.para.text.clone(),
            runs: prose_runs(&cell.para, c.foreground, weight(cell.header), cx),
            code: cell
                .para
                .runs
                .iter()
                .filter(|(_, bits)| prose::is_code(*bits))
                .map(|(range, _)| range.clone())
                .collect(),
        };
        let widths = markdown_widths(&self.rows, self.columns, SIDE * 2., self.size.into(), 0., set, window);
        let total: f32 = widths.iter().sum();
        let body = self.rows.iter().enumerate().map(|(row_index, cells)| {
            div().flex().border_b_1().border_color(c.border).children(widths.iter().enumerate().map(
                |(column, width)| {
                    let slot = div().w(px(*width)).flex_none().px(px(SIDE)).py(px(5.));
                    let Some(cell) = cells.get(column) else { return slot };
                    let id = SharedString::from(format!("{}-{row_index}-{column}", self.id));
                    let color = if cell.header { c.foreground } else { c.prose_foreground };
                    let paragraph =
                        prose_paragraph(id.into(), &cell.para, color, weight(cell.header), &self.on_link, cx);
                    slot.text_size(self.size)
                        .line_height(px(self.line))
                        .text_color(color)
                        .when(cell.align == 1, |slot| slot.text_center())
                        .when(cell.align == 2, |slot| slot.text_right())
                        .child(paragraph)
                },
            ))
        });
        let table = div().w(px(total)).flex().flex_col().children(body);
        crate::transcript::kit::Sideways::new(self.id.clone(), table).fades(self.ground)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use core::prelude::v1::test;
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn a_search_takes_the_words_as_they_are_typed() {
        assert_eq!(super::search_url("café  au\nlait?"), "https://www.google.com/search?q=caf%C3%A9+au+lait%3F");
    }

    #[test]
    fn a_mark_is_cut_only_where_its_line_wraps() {
        let cuts = |tops: &[f32], right_to_left| {
            let tops: Vec<Pixels> = tops.iter().map(|top| px(*top)).collect();
            (0..tops.len()).map(|index| wrap_cuts(&tops, index, right_to_left)).collect::<Vec<_>>()
        };
        assert_eq!(cuts(&[0.], false), [(false, false)]);
        assert_eq!(cuts(&[0., 20., 40.], false), [(false, true), (true, true), (true, false)]);
        assert_eq!(cuts(&[0., 20.], true), [(true, false), (false, true)]);
        assert_eq!(cuts(&[0., 0., 20.], false), [(false, false), (false, true), (true, false)]);
        assert_eq!(hard_lines("one\n\ntwo three", 1..9), [1..3, 5..9]);
    }

    pub(crate) fn headless_window<V: Render>(
        build: impl FnOnce(&mut Context<V>) -> V,
    ) -> Option<(HeadlessAppContext, WindowHandle<V>)> {
        let Some(text) = crate::transcript::canvas::tests::platform_text() else {
            eprintln!("skipped: GPUI has no text system here");
            return None;
        };
        let mut cx = HeadlessAppContext::new(text);
        let fonts = crate::assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.text_system().add_fonts(fonts)
        })
        .expect("the fonts");
        crate::fonts::load();
        let window = cx
            .open_window(size(px(400.), px(100.)), |window, cx| {
                crate::theme::apply(true, window, cx);
                cx.new(build)
            })
            .expect("a window");
        Some((cx, window))
    }

    pub(crate) fn draw<V: 'static>(cx: &mut HeadlessAppContext, window: WindowHandle<V>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("a frame");
    }

    fn send<V: 'static>(cx: &mut HeadlessAppContext, window: WindowHandle<V>, events: Vec<PlatformInput>) {
        cx.update_window(window.into(), |_, window, cx| {
            for event in events {
                window.dispatch_event(event, cx);
            }
        })
        .expect("the events");
    }

    fn click_at(position: Point<Pixels>) -> Vec<PlatformInput> {
        vec![
            PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }),
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
        ]
    }

    /// Text cut at `clamp` lines in a box that looks as `look` has it.
    struct Clamped {
        text: &'static str,
        clamp: usize,
        look: fn(Div) -> Div,
        layout: Rc<RefCell<Option<TextLayout>>>,
    }

    impl Render for Clamped {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let words = StyledText::new(self.text);
            *self.layout.borrow_mut() = Some(words.layout().clone());
            (self.look)(div().font_family(crate::theme::UI_FONT)).line_clamp(self.clamp).child(words)
        }
    }

    /// The lines it shows, none of them wider than its box.
    fn clamped_lines(text: &'static str, clamp: usize, look: fn(Div) -> Div) -> Option<Vec<String>> {
        let layout = Rc::new(RefCell::new(None));
        let shown = layout.clone();
        let (mut cx, window) = headless_window(|_| Clamped { text, clamp, look, layout: shown })?;
        draw(&mut cx, window);
        let layout = layout.borrow();
        let layout = layout.as_ref().expect("the text");
        let end = layout.position_for_index(layout.len()).expect("the text's end");
        assert!(end.x <= layout.bounds().right(), "{:?} is cut through", layout.wrapped_text());
        Some(layout.wrapped_text().lines().map(|line| line.trim_end().to_string()).collect())
    }

    /// Balanced text in a card's width.
    fn balanced_lines(text: &'static str, clamp: usize) -> Option<Vec<String>> {
        clamped_lines(text, clamp, |card| card.w(px(296.)).text_size(TextSize::Sm).text_balance())
    }

    /// A file's name in its tile in the composer.
    fn name_lines(name: &'static str) -> Option<Vec<String>> {
        clamped_lines(name, 3, |tile| tile.w(px(74.)).text_size(TextSize::Xxs).font_weight(FontWeight::MEDIUM))
    }

    #[test]
    fn a_name_too_long_for_its_lines_ends_in_an_ellipsis() {
        let names = [
            ("Quarterly report of the design team.pdf", ["Quarterly", "report of the", "design team.p…"]),
            (
                "quarterly-report-of-the-whole-design-team-final.pdf",
                ["quarterly-repo", "rt-of-the-whol", "e-design-tea…"],
            ),
            (
                "Internationalizationofrighttolefttextinmessages.pdf",
                ["Internationaliza", "tionofrighttolef", "ttextinmessag…"],
            ),
            ("notes\nof\nthe\nteam", ["notes", "of", "the…"]),
        ];
        for (name, expected) in names {
            let Some(lines) = name_lines(name) else { return };
            assert_eq!(lines, expected);
        }
    }

    #[test]
    fn a_name_that_fits_its_lines_shows_whole() {
        for name in ["notes.pdf", "Design team notes.pdf", "Quarterly report of the design.pdf"] {
            let Some(lines) = name_lines(name) else { return };
            assert_eq!(lines.join(" "), name);
        }
    }

    #[test]
    fn balanced_lines_come_out_alike_in_length() {
        let Some(lines) = balanced_lines("Bug 5: Keep right-to-left messages inside their bubble", 2) else { return };
        assert_eq!(lines, ["Bug 5: Keep right-to-left", "messages inside their bubble"]);
    }

    #[test]
    fn a_long_word_stays_whole_in_balanced_text() {
        let Some(lines) = balanced_lines("Rename fixInternationalizationOfRightToLeftText now", 2) else { return };
        assert!(lines.iter().any(|line| line.contains("fixInternationalizationOfRightToLeftText")), "{lines:?}");
    }

    #[test]
    fn balanced_text_that_is_cut_fills_its_lines() {
        let text = "Looks after the deploys and says what went out, what failed and what is still waiting for someone to look at it";
        let (Some(cut), Some(whole)) = (balanced_lines(text, 2), balanced_lines(text, 3)) else { return };
        assert!(cut[0].len() > whole[0].len(), "{cut:?} {whole:?}");
    }

    /// Text above a button that keeps its click to itself, as the app's buttons do, under the
    /// window's selection as GPUI Kit's root lays it.
    struct Buttoned;

    impl Render for Buttoned {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .font_family(crate::theme::UI_FONT)
                .child(gpui_kit::base::TextSelectionLayer)
                .child(RichText::new("words", "some words to select"))
                .child(div().id("button").mt(px(40.)).size(px(40.)).on_click(|_, _, cx| cx.stop_propagation()))
                .child(canvas(|_, _, _| {}, |_, _, window, _| watch_releases(window)).absolute().size_0())
        }
    }

    #[test]
    fn a_click_on_a_button_selects_nothing_as_the_pointer_moves_on() {
        let Some((mut cx, window)) = headless_window(|_| Buttoned) else { return };
        draw(&mut cx, window);
        send(&mut cx, window, click_at(point(px(20.), px(70.))));
        draw(&mut cx, window);
        let over_words = point(px(80.), px(8.));
        send(
            &mut cx,
            window,
            vec![PlatformInput::MouseMove(MouseMoveEvent { position: over_words, ..Default::default() })],
        );
        draw(&mut cx, window);
        let selected = cx
            .update_window(window.into(), |_, window, cx| TextSelection::has_selection(window, cx))
            .expect("the selection");
        assert!(!selected);
    }

    struct Linked {
        opened: Rc<RefCell<Vec<String>>>,
    }

    impl Render for Linked {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opened = self.opened.clone();
            div().font_family(crate::theme::UI_FONT).child(gpui_kit::base::TextSelectionLayer).child(
                RichText::new("linked", "open the site")
                    .links(vec![(5..13, "https://motile.app".into())], move |url, _, _| {
                        opened.borrow_mut().push(url.into())
                    }),
            )
        }
    }

    #[test]
    fn a_copy_writes_the_links_it_takes_as_markdown() {
        let links = [(4..8, "https://motile.app/docs".to_string()), (13..23, "https://motile.app".to_string())];
        let text = "see docs and motile.app now";
        assert_eq!(with_links(text, 0..text.len(), &links), "see [docs](https://motile.app/docs) and motile.app now");
        assert_eq!(with_links(text, 6..12, &links), "[cs](https://motile.app/docs) and");
        assert_eq!(with_links(text, 9..12, &links), "and");
    }

    #[test]
    fn a_copy_writes_a_files_chip_as_the_reply_wrote_its_path() {
        let file = motile_core::render::rows::ChipFile {
            path: "src/hub.rs".into(),
            line: Some(4),
            end_line: None,
            written: "src/hub.rs:4".into(),
        };
        let text = "see \u{a0}hub.rs · L4 now";
        let chip = 4..text.len() - 4;
        let links = [(chip, crate::transcript::file_links::address(&file))];
        assert_eq!(with_links(text, 0..text.len(), &links), "see src/hub.rs:4 now");
    }

    #[test]
    fn a_copy_writes_a_mentions_chip_with_its_at() {
        let text = "ask \u{a0}Ledger now";
        let links = [(4..text.len() - 4, crate::transcript::mention_cards::member_url("b1"))];
        assert_eq!(with_links(text, 0..text.len(), &links), "ask @Ledger now");
    }

    #[test]
    fn a_copy_writes_a_bot_s_chip_with_its_link() {
        let text = "ask \u{a0}Scout now";
        let links = [(4..text.len() - 4, "motile-member:b1/s1".to_string())];
        assert_eq!(with_links(text, 0..text.len(), &links), "ask [Scout](motile://bot/s1/b1) now");
    }

    #[test]
    fn a_selection_dragged_over_a_link_copies_it_as_markdown() {
        let opened = Rc::new(RefCell::new(Vec::new()));
        let Some((mut cx, window)) = headless_window(|_| Linked { opened }) else { return };
        draw(&mut cx, window);
        let copied = copied_by_dragging(&mut cx, window, point(px(1.), px(8.)), point(px(200.), px(8.)));
        assert_eq!(copied, "open [the site](https://motile.app)");
    }

    fn copied_by_dragging<V: 'static>(
        cx: &mut HeadlessAppContext,
        window: WindowHandle<V>,
        from: Point<Pixels>,
        to: Point<Pixels>,
    ) -> String {
        send(
            cx,
            window,
            vec![
                PlatformInput::MouseMove(MouseMoveEvent { position: from, ..Default::default() }),
                PlatformInput::MouseDown(MouseDownEvent {
                    position: from,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: to,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
            ],
        );
        draw(cx, window);
        cx.update_window(window.into(), |_, window, cx| TextSelection::selected_text(window, cx))
            .expect("the selection")
    }

    const CUT: &str = "猫が好きです。犬も好きです。鳥も魚も好きです。";

    struct Cut;

    impl Render for Cut {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(100.))
                .font_family(crate::theme::UI_FONT)
                .text_size(px(14.))
                .line_height(px(20.))
                .line_clamp(2)
                .child(gpui_kit::base::TextSelectionLayer)
                .child(RichText::new("cut", CUT))
        }
    }

    #[test]
    fn a_selection_over_the_ellipsis_copies_what_it_leaves_out() {
        let Some((mut cx, window)) = headless_window(|_| Cut) else { return };
        draw(&mut cx, window);
        let start = point(px(1.), px(10.));
        assert_eq!(copied_by_dragging(&mut cx, window, start, point(px(99.), px(30.))), CUT);
        let part = copied_by_dragging(&mut cx, window, start, point(px(40.), px(30.)));
        assert!(part.len() < CUT.len() && CUT.starts_with(&part) && !part.is_empty(), "{part}");
    }

    #[test]
    fn a_link_opens_when_the_window_redraws_while_it_is_pressed() {
        let opened = Rc::new(RefCell::new(Vec::new()));
        let Some((mut cx, window)) = headless_window(|_| Linked { opened: opened.clone() }) else { return };
        draw(&mut cx, window);
        let [moved, pressed, released] = click_at(point(px(60.), px(8.))).try_into().expect("a click");
        send(&mut cx, window, vec![moved, pressed]);
        draw(&mut cx, window);
        send(&mut cx, window, vec![released]);
        assert_eq!(*opened.borrow(), ["https://motile.app"]);
    }

    /// A row's text that starts 10 units into the row's, 10 points down, in lines 20 points tall.
    struct Lined(&'static str, f32);

    impl Render for Lined {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let text = RichText::new("lined", self.0).row(7).sent(crate::transcript::find::stretch(self.0.into(), 10));
            div()
                .font_family(crate::theme::UI_FONT)
                .text_size(TextSize::Md)
                .line_height(px(20.))
                .pt(px(10.))
                .w(px(self.1))
                .child(text)
        }
    }

    #[test]
    fn finding_starts_at_the_first_whole_line_below() {
        let Some((mut cx, window)) = headless_window(|_| Lined("first\nsecond\nthird", 400.)) else { return };
        forget_painted_text();
        draw(&mut cx, window);
        assert_eq!(first_line_below(7, px(0.)), Some(10), "above the text");
        assert_eq!(first_line_below(7, px(10.)), Some(10), "at its first line's top");
        assert_eq!(first_line_below(7, px(15.)), Some(16), "into its first line");
        assert_eq!(first_line_below(7, px(45.)), Some(23));
        assert_eq!(first_line_below(7, px(55.)), None, "past its last line");
        assert_eq!(first_line_below(8, px(0.)), None, "another row");
    }

    /// The text with its chip at widths from 40 to 158, each a row of its own from 100, over each
    /// other.
    struct Chipped(&'static str, Range<usize>);

    impl Render for Chipped {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let texts = (0..60u64).map(|row| {
                let text = RichText::new(("chipped", row as usize), self.0)
                    .row(100 + row)
                    .skills(vec![(self.1.clone(), Kind::Quote)])
                    .sent(crate::transcript::find::stretch(self.0.into(), 0));
                div().absolute().top(px(10.)).left_0().w(px(40. + row as f32 * 2.)).child(text)
            });
            div()
                .relative()
                .size_full()
                .font_family(crate::theme::UI_FONT)
                .text_size(TextSize::Md)
                .line_height(px(20.))
                .children(texts)
        }
    }

    #[test]
    fn a_chip_that_fits_on_a_line_moves_to_the_next_whole() {
        let text = "a (bbbbbbbb c)";
        let chip = 2..text.len();
        let Some((mut cx, window)) = headless_window(|_| Chipped(text, chip.clone())) else { return };
        forget_painted_text();
        draw(&mut cx, window);
        let breaks: Vec<usize> =
            (100..160).filter_map(|row| first_line_below(row, px(25.))).map(|unit| unit as usize).collect();
        let widest = &breaks[breaks.len().saturating_sub(5)..];
        assert!(widest.len() == 5 && widest.iter().all(|at| *at == chip.start), "the chip breaks: {breaks:?}");
    }

    /// Fitted text in a column 300 wide, keeping `room` after its last line.
    struct Trailed {
        words: &'static str,
        room: Option<TrailingRoom>,
        layout: Rc<RefCell<Option<TextLayout>>>,
    }

    impl Render for Trailed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let text = RichText::new("trailed", self.words).fitted().trailing(self.room);
            self.layout.replace(Some(text.text_layout()));
            div()
                .font_family(crate::theme::UI_FONT)
                .text_size(TextSize::Md)
                .line_height(px(20.))
                .w(px(300.))
                .flex()
                .flex_col()
                .items_start()
                .child(text)
        }
    }

    fn trailed_size(words: &'static str, room: Option<TrailingRoom>) -> Option<Size<Pixels>> {
        let layout = Rc::new(RefCell::new(None));
        let shared = layout.clone();
        let (mut cx, window) = headless_window(move |_| Trailed { words, room, layout: shared })?;
        draw(&mut cx, window);
        let bounds = layout.borrow().as_ref().map(TextLayout::bounds);
        bounds.map(|bounds| bounds.size)
    }

    #[test]
    fn a_time_sits_on_the_last_line_where_it_has_room_and_else_under_it() {
        let room = |width: f32| Some(TrailingRoom { width: px(width), gap: px(10.), below: px(15.) });
        let Some(plain) = trailed_size("aaaa bbbb", None) else { return };
        let beside = trailed_size("aaaa bbbb", room(40.)).expect("a layout");
        assert_eq!(beside.height, plain.height, "on its last line");
        let widened = beside.width - plain.width;
        assert!(widened >= px(45.) && widened <= px(55.), "widened by {widened:?}");
        let under = trailed_size("aaaa bbbb", room(260.)).expect("a layout");
        assert_eq!(under.height, plain.height + px(15.), "on a line of its own");
        assert_eq!(under.width, px(260.));
    }

    #[test]
    fn right_to_left_lines_lie_in_the_width_they_are_fitted_to() {
        let long = "שלום עולם זה טקסט ארוך server יותר שלום עולם זה טקסט ארוך יותר שלום עולם";
        let several = "שלום\nשלום עולם זה טקסט ארוך\nthe server restarts";
        for (words, least) in [("שלום עולם", 40.), (long, 230.), (several, 130.)] {
            let layout = Rc::new(RefCell::new(None));
            let shared = layout.clone();
            let Some((mut cx, window)) = headless_window(move |_| Trailed { words, room: None, layout: shared }) else {
                return;
            };
            draw(&mut cx, window);
            let layout: TextLayout = layout.borrow().clone().expect("a layout");
            let width = layout.bounds().size.width;
            assert!(width >= px(least) && width <= px(300.), "{words}: {width:?}");
            for line in layout.line_layouts() {
                let shaped = &line.unwrapped_layout;
                let wraps =
                    line.wrap_boundaries.iter().map(|wrap| shaped.runs[wrap.run_ix].glyphs[wrap.glyph_ix].position.x);
                let sides: Vec<_> = std::iter::once(px(0.)).chain(wraps).chain(std::iter::once(shaped.width)).collect();
                let space = px(5.);
                assert!(
                    sides.windows(2).all(|line| line[1] - line[0] <= width + space),
                    "{words}: {sides:?} in {width:?}"
                );
            }
            let room = TrailingRoom { width: px(40.), gap: px(10.), below: px(15.) };
            let timed = trailed_size(words, Some(room)).expect("a layout");
            assert!(timed.width >= width.min(px(250.)), "{words}: {timed:?} with a time");
        }
    }

    /// Text in a column of a width, with a link in it.
    struct Column {
        text: &'static str,
        width: f32,
        link: Range<usize>,
        opened: Rc<RefCell<usize>>,
        layout: Rc<RefCell<Option<TextLayout>>>,
    }

    impl Render for Column {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opened = self.opened.clone();
            let links = vec![(self.link.clone(), "https://motile.app".to_string())];
            let text = RichText::new("column", self.text).links(links, move |_, _, _| *opened.borrow_mut() += 1);
            self.layout.replace(Some(text.text_layout()));
            div()
                .font_family(crate::theme::UI_FONT)
                .text_size(TextSize::Md)
                .line_height(px(20.))
                .w(px(self.width))
                .child(gpui_kit::base::TextSelectionLayer)
                .child(text)
        }
    }

    struct Shown {
        cx: HeadlessAppContext,
        window: WindowHandle<Column>,
        layout: TextLayout,
        opened: Rc<RefCell<usize>>,
    }

    fn column(text: &'static str, width: f32, link: Range<usize>) -> Option<Shown> {
        let (layout, opened) = (Rc::new(RefCell::new(None)), Rc::new(RefCell::new(0)));
        let (shared, counted) = (layout.clone(), opened.clone());
        let (mut cx, window) = headless_window(move |_| Column { text, width, link, opened: counted, layout: shared })?;
        draw(&mut cx, window);
        let layout = layout.borrow().clone().expect("a layout");
        Some(Shown { cx, window, layout, opened })
    }

    /// Where the words are drawn, one stretch for each line they are on.
    fn drawn(text: &str, layout: &TextLayout, words: &str) -> Vec<Bounds<Pixels>> {
        let start = text.find(words).expect("the words");
        let spans = line_spans(text, layout, start..start + words.len(), px(0.));
        spans
            .into_iter()
            .map(|(left, right, top)| Bounds::from_corners(point(left, top), point(right, top + px(20.))))
            .collect()
    }

    const TURNED: &str = "שלום עולם זה טקסט server ארוך יותר";

    #[test]
    fn words_stay_whole_in_every_script_that_has_spaces() {
        let texts = [
            TURNED,
            "مرحبا بالعالم هذا نص أطول من سطر واحد",
            "كِتَابٌ جَدِيدٌ عَلَى الطَّاوِلَةِ",
            "می‌خواهم کتاب‌ها را بخوانم",
            "ο διακομιστής ξεκινά πάλι",
            "սերվերը նորից սկսվում է",
            "სერვერი თავიდან იწყება",
            "सर्वर फिर से शुरू होता है",
            "서버가 다시 시작됩니다 그리고",
            "ශ්‍රී ලංකාව ශ්‍රී ලංකාව",
            "cafe\u{301} nai\u{308}ve re\u{301}sume\u{301} deja\u{300}",
        ];
        for text in texts {
            let mut wraps = 0;
            for width in [90., 110., 130., 150., 180.] {
                let Some(Shown { layout, .. }) = column(text, width, 0..0) else { return };
                let wrapped = layout.wrapped_text();
                wraps += wrapped.matches('\n').count();
                let widest = text.split(' ').map(|word| drawn(text, &layout, word)[0].size.width).max();
                if widest > Some(px(width)) {
                    continue;
                }
                assert_eq!(wrapped.replace(" \n", " "), text, "at {width}");
            }
            assert!(wraps > 0, "{text}");
        }
    }

    #[test]
    fn chinese_japanese_and_thai_wrap_between_letters() {
        for text in
            ["这是一个很长的句子没有空格也会换行", "これは長い文章で空白がありません", "ภาษาไทยไม่มีช่องว่างระหว่างคำ"]
        {
            let Some(Shown { layout, .. }) = column(text, 90., 0..0) else { return };
            assert!(layout.wrapped_text().contains('\n'), "{text}");
        }
    }

    #[test]
    fn a_right_to_left_line_holds_the_next_words_from_its_right() {
        let Some(Shown { layout, .. }) = column(TURNED, 130., 0..0) else { return };
        let places: Vec<_> = TURNED.split(' ').map(|word| drawn(TURNED, &layout, word)).collect();
        assert!(places.iter().all(|place| place.len() == 1), "a word is on two lines: {places:?}");
        let words: Vec<_> = places.iter().map(|place| place[0]).collect();
        assert!(words.last().is_some_and(|last| last.top() > words[0].top()));
        for pair in words.windows(2) {
            let next_line = pair[1].top() == pair[0].top() + px(20.);
            assert!(next_line || (pair[1].top() == pair[0].top() && pair[1].right() < pair[0].left()), "{words:?}");
        }
    }

    #[test]
    fn a_wrapped_right_to_left_link_opens_where_its_words_are_drawn() {
        let link = "server ארוך";
        let start = TURNED.find(link).expect("the link");
        let Some(mut shown) = column(TURNED, 130., start..start + link.len()) else { return };
        for (words, opens) in [("server", 1), ("ארוך", 1), ("שלום", 0), ("יותר", 0)] {
            *shown.opened.borrow_mut() = 0;
            let place = drawn(TURNED, &shown.layout, words)[0];
            send(&mut shown.cx, shown.window, click_at(place.center()));
            draw(&mut shown.cx, shown.window);
            assert_eq!(*shown.opened.borrow(), opens, "{words}");
        }
    }

    #[test]
    fn a_selection_copies_the_right_to_left_words_it_is_dragged_over() {
        let Some(mut shown) = column(TURNED, 130., 0..0) else { return };
        for words in ["עולם זה", "עולם זה טקסט server", "server ארוך", "server"] {
            let (first, last) =
                (words.split(' ').next().expect("a word"), words.split(' ').next_back().expect("a word"));
            let (from, to) = (drawn(TURNED, &shown.layout, first)[0], drawn(TURNED, &shown.layout, last)[0]);
            let side = |word: &str, place: Bounds<Pixels>, starts: bool| {
                let left = word.is_ascii() == starts;
                point(if left { place.left() + px(1.) } else { place.right() - px(1.) }, place.center().y)
            };
            let (from, to) = (side(first, from, true), side(last, to, false));
            let press =
                MouseDownEvent { position: from, button: MouseButton::Left, click_count: 1, ..Default::default() };
            let drag = MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), ..Default::default() };
            let events = vec![
                PlatformInput::MouseMove(MouseMoveEvent { position: from, ..Default::default() }),
                PlatformInput::MouseDown(press),
                PlatformInput::MouseMove(drag),
            ];
            send(&mut shown.cx, shown.window, events);
            draw(&mut shown.cx, shown.window);
            let release = MouseUpEvent { position: to, button: MouseButton::Left, ..Default::default() };
            let copied = shown
                .cx
                .update_window(shown.window.into(), |_, window, cx| TextSelection::selected_text(window, cx))
                .expect("the selection");
            assert_eq!(copied, words);
            send(&mut shown.cx, shown.window, vec![PlatformInput::MouseUp(release)]);
        }
    }

    const LETTERS: &str = "אב גד xyz הו";

    /// The letters of each line of `LETTERS` from its left, wrapped at 60, where a letter is 10
    /// wide and the unwrapped line has them in the order a platform gave them.
    fn rows(order: &[usize]) -> Vec<Vec<usize>> {
        let starts: Vec<usize> = LETTERS.char_indices().map(|(index, _)| index).collect();
        let glyphs = order.iter().enumerate().map(|(at, letter)| ShapedGlyph {
            id: GlyphId(*letter as u32),
            position: point(px(at as f32 * 10.), px(0.)),
            index: starts[*letter],
            is_emoji: false,
        });
        let line = LineLayout {
            font_size: px(14.),
            width: px(order.len() as f32 * 10.),
            ascent: px(10.),
            descent: px(4.),
            runs: vec![ShapedRun { font_id: FontId(0), glyphs: glyphs.collect() }],
            len: LETTERS.len(),
        };
        let wrapped = line.wrap_in_reading_order(LETTERS, &[], &[], Some(px(60.)), None);
        let mut rows = vec![Vec::new()];
        for (run_ix, run) in wrapped.unwrapped_layout.runs.iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                if wrapped.wrap_boundaries.contains(&WrapBoundary { run_ix, glyph_ix }) {
                    rows.push(Vec::new());
                }
                rows.last_mut().expect("a row").push(glyph.id.0 as usize);
            }
        }
        rows
    }

    #[test]
    fn wrapped_lines_keep_the_order_the_platform_gave_their_letters() {
        let read_from_the_right = [11, 10, 9, 6, 7, 8, 5, 4, 3, 2, 1, 0];
        assert_eq!(rows(&read_from_the_right), [vec![5, 4, 3, 2, 1, 0], vec![11, 10, 9, 6, 7, 8]]);
        let direct_write_reads_from_the_left = [4, 3, 2, 1, 0, 5, 6, 7, 8, 9, 11, 10];
        assert_eq!(rows(&direct_write_reads_from_the_left), [vec![4, 3, 2, 1, 0, 5], vec![6, 7, 8, 9, 11, 10]]);
        let as_written = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
        assert_eq!(rows(&as_written), [vec![0, 1, 2, 3, 4, 5], vec![6, 7, 8, 9, 10, 11]]);
    }

    #[test]
    fn a_composers_row_reads_the_way_its_paragraph_does() {
        let Some((mut cx, window)) = headless_window(|_| Lined(TURNED, 300.)) else { return };
        cx.update_window(window.into(), |_, window, _| {
            let shape = |text: &'static str| {
                let run = TextRun { len: text.len(), ..window.text_style().to_run(0) };
                window.text_system().shape_line(text.into(), px(14.), &[run], None)
            };
            let start = TURNED.find("server").expect("the word");
            let mut rows = [shape(&TURNED[..start]), shape(&TURNED[start..])];
            shape(TURNED).order_rows(&[0..start, start..TURNED.len()], &mut rows);
            let [_, row] = rows;
            let server = row.spans(0.."server".len());
            assert!(server.len() == 1 && server[0].end == row.width, "{server:?} of {:?}", row.width);
            assert_eq!(row.x_for_index(row.len()), px(0.));
            assert_eq!(row.closest_index_for_x(px(0.)), row.len());
        })
        .expect("a window");
    }

    #[test]
    fn a_wrapped_line_starts_at_a_word() {
        let text = "aaaa bbbb cccc dddd";
        let Some((mut cx, window)) = headless_window(|_| Lined(text, 50.)) else { return };
        forget_painted_text();
        draw(&mut cx, window);
        let starts = [15, 20, 25];
        assert!(first_line_below(7, px(11.)).is_some_and(|offset| starts.contains(&offset)));
    }

    /// Rows of a line each in a list as tall as the window, as a transcript lays its rows out, which
    /// keeps a held row in sight as the transcript does, or doesn't.
    struct Listed {
        list: ListState,
        keeps_held_row: bool,
    }

    impl Render for Listed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let held = self.keeps_held_row.then(|| {
                crate::transcript::view::keep_held_row_in_sight(self.list.clone(), 0., 0., |row| Some(row as usize))
            });
            let rows = list(self.list.clone(), |index, _, _| {
                div()
                    .id(("row", index))
                    .capture_any_mouse_down(move |_, _, cx| press_row(Some(index as u64), cx))
                    .child(RichText::new(("words", index), format!("row {index} has some words")).row(index as u64))
                    .into_any_element()
            });
            div()
                .size_full()
                .font_family(crate::theme::UI_FONT)
                .child(gpui_kit::base::TextSelectionLayer)
                .children(held)
                .child(rows.size_full())
                .child(canvas(|_, _, _| {}, |_, _, window, _| watch_releases(window)).absolute().size_0())
        }
    }

    fn listed(keeps_held_row: bool) -> Option<(HeadlessAppContext, WindowHandle<Listed>, ListState)> {
        let list = ListState::new(40, ListAlignment::Top, px(100.));
        let state = list.clone();
        let (mut cx, window) = headless_window(move |_| Listed { list: state, keeps_held_row })?;
        draw(&mut cx, window);
        let (from, to) = (point(px(1.), px(8.)), point(px(300.), px(60.)));
        let drag = vec![
            PlatformInput::MouseMove(MouseMoveEvent { position: from, ..Default::default() }),
            PlatformInput::MouseDown(MouseDownEvent {
                position: from,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
        ];
        send(&mut cx, window, drag);
        draw(&mut cx, window);
        Some((cx, window, list))
    }

    fn wheel(cx: &mut HeadlessAppContext, window: WindowHandle<Listed>, times: usize, moved: f32) {
        for _ in 0..times {
            let delta = ScrollDelta::Pixels(point(px(0.), px(moved)));
            let event = ScrollWheelEvent { position: point(px(300.), px(60.)), delta, ..Default::default() };
            send(cx, window, vec![PlatformInput::ScrollWheel(event)]);
            draw(cx, window);
        }
    }

    fn selected(cx: &mut HeadlessAppContext, window: WindowHandle<Listed>) -> String {
        cx.update_window(window.into(), |_, window, cx| TextSelection::selected_text(window, cx))
            .expect("the selection")
    }

    #[test]
    fn a_selection_lives_on_while_its_row_is_scrolled_away_and_back() {
        let Some((mut cx, window, list)) = listed(false) else { return };
        assert_eq!(selected(&mut cx, window), "row 0 has some words");
        wheel(&mut cx, window, 6, -20.);
        assert!(list.logical_scroll_top().item_ix > 1);
        wheel(&mut cx, window, 7, 20.);
        assert_eq!(selected(&mut cx, window), "row 0 has some words");
    }

    #[test]
    fn a_dragged_selection_keeps_its_row_in_sight_until_the_button_comes_up() {
        let Some((mut cx, window, list)) = listed(true) else { return };
        wheel(&mut cx, window, 6, -20.);
        assert_eq!(list.logical_scroll_top().item_ix, 0);
        assert_eq!(selected(&mut cx, window), "row 0 has some words");
        let up = MouseUpEvent { position: point(px(300.), px(60.)), button: MouseButton::Left, ..Default::default() };
        send(&mut cx, window, vec![PlatformInput::MouseUp(up)]);
        wheel(&mut cx, window, 6, -20.);
        assert!(list.logical_scroll_top().item_ix > 1);
    }
}

/// The run the byte at `index` is drawn in.
fn run_at(runs: &[TextRun], index: usize) -> Option<&TextRun> {
    let mut end = 0;
    runs.iter().find(|run| {
        end += run.len;
        index < end
    })
}

/// The runs with the text in `range` in `color`, split where it starts and ends.
fn recoloured(runs: &[TextRun], range: Range<usize>, color: Hsla) -> Vec<TextRun> {
    let mut split = Vec::with_capacity(runs.len() + 2);
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let cuts = [at, range.start.clamp(at, end), range.end.clamp(at, end), end];
        for pair in cuts.windows(2).filter(|pair| pair[1] > pair[0]) {
            let mut piece = run.clone();
            piece.len = pair[1] - pair[0];
            if pair[0] >= range.start && pair[1] <= range.end {
                piece.color = color;
            }
            split.push(piece);
        }
        at = end;
    }
    split
}

thread_local! {
    static CURRENT_MATCH: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

fn note_current_match(layout: &TextLayout, range: Range<usize>) {
    let (Some(start), Some(end)) = (layout.position_for_index(range.start), layout.position_for_index(range.end))
    else {
        return;
    };
    let bounds = Bounds::from_corners(
        point(start.x.min(end.x), start.y),
        point(start.x.max(end.x), end.y + layout.line_height()),
    );
    CURRENT_MATCH.set(Some(bounds));
}

/// Where the current match of finding in the thread was last painted, in the window.
pub fn painted_current_match() -> Option<Bounds<Pixels>> {
    CURRENT_MATCH.get()
}

/// Forgets where the current match was painted, to learn where it is painted next.
pub fn forget_current_match() {
    CURRENT_MATCH.set(None);
}

/// Quotable text laid out while a selection's lines are looked for.
struct Selectable {
    handle: TextSelectionHandle,
    text: SharedString,
    layout: TextLayout,
    bounds: Bounds<Pixels>,
    highlights: Rc<Vec<Highlighted>>,
}

thread_local! {
    static SELECTABLE: std::cell::RefCell<Option<Vec<Selectable>>> = const { std::cell::RefCell::new(None) };
}

/// Starts noting the quotable text laid out from now on, until `selected_lines`.
pub fn note_selectable() {
    SELECTABLE.set(Some(Vec::new()));
}

/// Where each line of the selection is in the quotable text laid out since `note_selectable`, in
/// the window and in the order they read, each only as far as the selection goes on it. With a
/// `clicked` highlight, where its lines are.
pub fn selected_lines(clicked: Option<&str>, cx: &mut App) -> Vec<Bounds<Pixels>> {
    let laid_out = SELECTABLE.take().unwrap_or_default();
    let mut lines = Vec::new();
    for text in laid_out {
        let run = TextSelectionRun::new(text.text.clone(), text.layout.clone(), text.bounds);
        let projection = text.handle.update_runs(&[run], cx);
        let range = match clicked {
            Some(id) => text.highlights.iter().find(|(_, held)| held == id).map(|(range, _)| range.clone()),
            None => projection.ranges().iter().flatten().next().cloned(),
        };
        let Some(range) = range.filter(|range| !range.is_empty()) else { continue };
        let line_height = text.layout.line_height();
        let mut start = range.start;
        for piece in text.text[range].split('\n') {
            let end = start + piece.len();
            let spans = line_spans(&text.text, &text.layout, start..end, px(0.));
            lines.extend(
                spans
                    .into_iter()
                    .map(|(from, to, top)| Bounds::from_corners(point(from, top), point(to, top + line_height))),
            );
            start = end + 1;
        }
    }
    lines
}

/// Text of a transcript's row painted since the transcript last drew.
struct PaintedText {
    row: u64,
    text: SharedString,
    layout: TextLayout,
    links: Rc<Vec<(Range<usize>, String)>>,
    highlights: Rc<Vec<Highlighted>>,
    sent: Sent,
}

thread_local! {
    static PAINTED_TEXT: std::cell::RefCell<Vec<PaintedText>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Forgets the text of the rows painted before, as the transcript draws them again.
pub fn forget_painted_text() {
    PAINTED_TEXT.with_borrow_mut(Vec::clear);
}

/// The highlight a click at `at` in the row falls on, off its links, and its words in the row.
pub fn highlight_at(row: u64, at: Point<Pixels>) -> Option<(SharedString, String)> {
    PAINTED_TEXT.with_borrow(|painted| {
        let mut of_row: Vec<&PaintedText> = painted.iter().filter(|text| text.row == row).collect();
        let id = of_row.iter().find_map(|text| {
            let index = text.layout.index_for_position(at).ok()?;
            let on_link = text.links.iter().any(|(range, _)| range.contains(&index));
            let (_, id) = text.highlights.iter().find(|(range, _)| range.contains(&index) && !on_link)?;
            Some(id.clone())
        })?;
        of_row.sort_by_key(|text| (text.sent)(0));
        let words = of_row.iter().flat_map(|text| {
            text.highlights.iter().filter(|(_, held)| *held == id).map(|(range, _)| &text.text[range.clone()])
        });
        let words = words.collect::<Vec<_>>().join("\n");
        Some((id, words))
    })
}

/// Where the first whole line of the row's text at or below `y` in the window starts, in the
/// text the row was searched in. None when no line of it does.
pub fn first_line_below(row: u64, y: Pixels) -> Option<u32> {
    PAINTED_TEXT.with_borrow(|painted| {
        painted
            .iter()
            .filter(|text| text.row == row)
            .filter_map(|text| line_below(&text.layout, y).map(|byte| (text.sent)(byte)))
            .min()
    })
}

/// The first byte of the first line of the text whose top is at or below `y`.
fn line_below(layout: &TextLayout, y: Pixels) -> Option<usize> {
    let line_height = layout.line_height();
    let mut top = layout.bounds().top();
    let mut start = 0;
    for line in layout.line_layouts() {
        for at in std::iter::once(0).chain(line.wrap_indices()) {
            if top >= y {
                return Some(start + at);
            }
            top += line_height;
        }
        start += line.unwrapped_layout.len + 1;
    }
    None
}
