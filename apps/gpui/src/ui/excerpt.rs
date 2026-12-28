//! The first lines of prose, as the transcript draws it but at the panel's size. The last line ends
//! in "…" where there is more, which a height alone would cut without a word.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::rich_text::{RichText, TINT_PAD, prose_runs, tint_room};
use crate::fonts;
use crate::theme::{TextSize, colors};
use crate::transcript::prose::{self, ParaStyle, PreparedProse, ProseBlock, TextPara};
use crate::transcript::rows::{MARKER_INDENT, marker_overrun};

const LIST_INDENT: f32 = 20.;
const QUOTE_INDENT: f32 = 14.;
const ELLIPSIS: &str = "…";

pub struct Excerpt {
    prose: Arc<PreparedProse>,
    size: TextSize,
    lines: usize,
}

impl Excerpt {
    pub fn new(prose: Arc<PreparedProse>, size: TextSize, lines: usize) -> Self {
        Self { prose, size, lines }
    }

    fn line_height(&self) -> f32 {
        (self.size.points() * 1.5).round()
    }

    fn pieces(&self, cx: &App) -> Vec<Piece> {
        let paras = self.prose.blocks.iter().filter_map(|block| match block {
            ProseBlock::Para(para) if !para.text.is_empty() => Some(para),
            _ => None,
        });
        let mut after = 0.;
        let pieces = paras.map(|para| {
            let above = after + para.extra_above;
            let mut piece = Piece { above, ..Piece::of(para, self.size, cx) };
            after = piece.after;
            piece.set_code(para, self.size);
            piece
        });
        pieces.collect()
    }
}

pub struct Piece {
    text: SharedString,
    runs: Vec<TextRun>,
    code: Vec<Range<usize>>,
    marker: Option<(SharedString, f32)>,
    indent: f32,
    quote: u8,
    above: f32,
    after: f32,
}

impl Piece {
    fn of(para: &TextPara, size: TextSize, cx: &App) -> Self {
        let c = colors(cx);
        let (mut marker, mut indent, mut quote, mut after, mut color) = (None, 0., 0, 8., c.prose_foreground);
        match &para.style {
            ParaStyle::ListItem { depth, marker: mark, quote: quotes } => {
                let edge = *quotes as f32 * QUOTE_INDENT;
                let overrun = mark.as_ref().map_or(0., |mark| marker_overrun(mark, size, LIST_INDENT, cx));
                marker = mark.clone().map(|mark| (mark, edge + (*depth as f32 - 1.) * LIST_INDENT + MARKER_INDENT));
                (indent, quote, after) = (edge + *depth as f32 * LIST_INDENT + overrun, *quotes, 3.);
            }
            ParaStyle::Quote(depth) => {
                (indent, quote, after, color) = (*depth as f32 * QUOTE_INDENT, *depth, 6., c.muted_foreground);
            }
            ParaStyle::Body | ParaStyle::Heading(_) => {}
        }
        let runs = prose_runs(para, color, FontWeight::NORMAL, cx);
        Self { text: para.text.clone(), runs, code: Vec::new(), marker, indent, quote, above: 0., after }
    }

    fn set_code(&mut self, para: &TextPara, size: TextSize) {
        let code = para.runs.iter().filter(|(_, bits)| prose::is_code(*bits));
        self.code = code.map(|(range, _)| range.clone()).collect();
        let mut start = 0;
        for run in &mut self.runs {
            if self.code.iter().any(|code| code.contains(&start)) {
                run.font = fonts::inline_code(size, run.font.weight > FontWeight::NORMAL);
            }
            start += run.len;
        }
    }

    fn lines(&self, size: Pixels, width: Pixels, window: &Window) -> usize {
        let width = (width - px(self.indent)).max(px(1.));
        let room = tint_room(&self.text, &self.code);
        let system = window.text_system();
        let shaped = system.shape_text_spaced(self.text.clone(), size, &self.runs, &room, &[], Some(width), None);
        shaped.map_or(1, |lines| lines.iter().map(|line| 1 + line.wrap_boundaries().len()).sum())
    }

    /// Its text, ending in "…" where paragraphs after it are left out.
    fn text(&self, more: bool) -> StyledText {
        let (mut text, mut runs) = (self.text.to_string(), self.runs.clone());
        if let Some(last) = self.runs.last().filter(|_| more) {
            let ends_in_code = self.code.iter().any(|code| code.end == text.len());
            let end = if ends_in_code { format!(" {ELLIPSIS}") } else { ELLIPSIS.to_string() };
            runs.push(TextRun { len: end.len(), ..last.clone() });
            text.push_str(&end);
        }
        let room = tint_room(&text, &self.code);
        StyledText::new(text).with_runs(runs).with_spacing(room)
    }

    /// The boxes behind its code, of which a line that is cut shows the start.
    fn paint_code(&self, layout: &TextLayout, size: Pixels, tint: Hsla, window: &mut Window) {
        let shown = layout.text();
        let whole = shown.starts_with(self.text.as_ref());
        let end = if whole { self.text.len() } else { shown.len().saturating_sub(ELLIPSIS.len()) };
        for code in self.code.iter().filter(|code| code.start < end) {
            let range = code.start..code.end.min(end);
            let room = if range.end < shown.len() && range.end == code.end { TINT_PAD } else { px(0.) };
            RichText::paint_tint(&shown, layout, range, size * 1.22, TINT_PAD, room, tint, window);
        }
    }
}

/// How many lines each of the pieces that are shown has.
fn fitted(pieces: &[Piece], limit: usize, size: Pixels, width: Pixels, window: &Window) -> Vec<usize> {
    let mut left = limit;
    let shown = pieces.iter().map_while(|piece| {
        let lines = (left > 0).then(|| piece.lines(size, width, window).min(left))?;
        left -= lines;
        Some(lines)
    });
    shown.collect()
}

impl IntoElement for Excerpt {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Excerpt {
    type RequestLayoutState = Rc<Vec<Piece>>;
    type PrepaintState = (AnyElement, Vec<TextLayout>);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let pieces = Rc::new(self.pieces(cx));
        let (measured, limit, size, line) = (pieces.clone(), self.lines, self.size, self.line_height());
        let style = Style { size: gpui_kit::size(relative(1.).into(), Length::Auto), ..Style::default() };
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let width = width.unwrap_or(px(f32::MAX / 4.));
            let shown = fitted(&measured, limit, size.into(), width, window);
            let height: f32 =
                measured.iter().zip(&shown).map(|(piece, lines)| piece.above + *lines as f32 * line).sum();
            gpui_kit::size(known.width.unwrap_or_default(), px(height))
        });
        (layout, pieces)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        pieces: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let border = colors(cx).border;
        let line = px(self.line_height());
        let shown = fitted(pieces, self.lines, self.size.into(), bounds.size.width, window);
        let more = shown.len() < pieces.len();
        let texts = pieces.iter().take(shown.len()).enumerate();
        let texts: Vec<StyledText> = texts.map(|(index, piece)| piece.text(more && index + 1 == shown.len())).collect();
        let layouts = texts.iter().map(|text| text.layout().clone()).collect();
        let rows = pieces.iter().zip(&shown).zip(texts).map(|((piece, lines), text)| {
            let bars = (0..piece.quote).map(|_| div().w(px(2.)).h_full().bg(border));
            div()
                .relative()
                .mt(px(piece.above))
                .pl(px(piece.indent))
                .when(piece.quote > 0, |row| {
                    row.child(div().absolute().top_0().bottom_0().left(px(1.)).flex().gap(px(12.)).children(bars))
                })
                .when_some(piece.marker.clone(), |row, (marker, left)| {
                    row.child(div().absolute().top_0().left(px(left)).child(marker))
                })
                .child(div().line_clamp(*lines).child(text))
        });
        let mut body = div()
            .w(bounds.size.width)
            .flex()
            .flex_col()
            .text_size(self.size)
            .line_height(line)
            .text_color(colors(cx).prose_foreground)
            .children(rows)
            .into_any_element();
        let room = gpui_kit::size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::MinContent);
        body.layout_as_root(room, window, cx);
        body.prepaint_at(bounds.origin, window, cx);
        (body, layouts)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        pieces: &mut Self::RequestLayoutState,
        (body, layouts): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let tint = colors(cx).background_accent;
        for (piece, layout) in pieces.iter().zip(layouts.iter()) {
            piece.paint_code(layout, self.size.into(), tint, window);
        }
        body.paint(window, cx);
    }
}
