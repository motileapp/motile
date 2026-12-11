//! A skill a message names, drawn as a chip in the composer and in the transcript: the skill's
//! symbol and its name in the skill colour, on its wash, as the Mac app's `SkillChip` draws it.
//! The side chat command a message starts with is one in the working colour with the side chat's
//! symbol, and so is a thread it links to, with its project's icon, a reply it quotes or answers,
//! with the quote's or the reply's symbol, and a file of the thread's folder a reply points at, with
//! the file's icon.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{Colors, IconSize, Opacity, Radius, TextSize, colors};
use crate::ui::icons;

pub const SYMBOL: &str = "box";

/// What a chip stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Skill,
    Command,
    Thread,
    Quote,
    Reply,
    File,
}

impl Kind {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Skill => SYMBOL,
            Self::Command => "message-square-text",
            Self::Thread => "message-square",
            Self::Quote => "quote",
            Self::Reply => "reply",
            Self::File => "file-text",
        }
    }

    pub fn color(self, c: &Colors) -> Hsla {
        match self {
            Self::Skill => c.skill,
            Self::Command | Self::Thread | Self::Quote | Self::Reply | Self::File => c.process,
        }
    }
}

/// What a chip draws before its name: a symbol in its colour, or a project's icon in its own.
#[derive(Clone)]
pub enum Lead {
    Symbol(&'static str),
    Image(std::sync::Arc<RenderImage>),
}

pub const SYMBOL_SIZE: IconSize = IconSize::Sm;
pub const PADDING: f32 = 5.;
const GAP: f32 = 4.;
/// The room between the chip and the text on either side.
pub const MARGIN: f32 = 1.;
pub const TEXT_SIZE: TextSize = TextSize::Sm;
/// As tall as a line of the composer's text.
const HEIGHT: f32 = 20.;
/// How far the icon's square stands from the box's left, top and bottom alike.
const ICON_INSET: f32 = (HEIGHT - SYMBOL_SIZE.side()) / 2.;

/// The room before the name: the icon, the room before it and the gap after it.
fn lead() -> f32 {
    ICON_INSET + SYMBOL_SIZE.side() + GAP
}

/// The room a message leaves before and after a chip's name.
pub fn room() -> (f32, f32) {
    (MARGIN + lead(), PADDING + MARGIN)
}

/// How far the name's baseline lies below that of a name centred on a line, to lie on the
/// baseline of text of `text` centred on the same line.
fn name_drop(text: TextSize, cx: &App) -> Pixels {
    let system = cx.text_system();
    let id = system.resolve_font(&crate::transcript::rows::font(crate::theme::UI_FONT, FontWeight::NORMAL, false));
    let middle = |size: TextSize| {
        let size = Pixels::from(size);
        (system.ascent(id, size) - system.descent(id, size).abs()) / 2.
    };
    middle(text) - middle(TEXT_SIZE)
}

/// The chip in the composer's text of `text`, `height` tall, its name on the text's baseline. A
/// thread's shows `lead`, its project's icon.
pub fn chip(
    label: SharedString,
    kind: Kind,
    lead: Option<AnyElement>,
    selected: bool,
    height: Pixels,
    text: TextSize,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let color = kind.color(c);
    let lead = lead.unwrap_or_else(|| icons::symbol(kind.symbol(), SYMBOL_SIZE).text_color(color).into_any_element());
    div()
        .mx(px(MARGIN))
        .h(height)
        .flex()
        .items_center()
        .gap(px(GAP))
        // The border is inside the box, so the padding is the inset less the border.
        .pl(px(ICON_INSET - 1.))
        .pr(px(PADDING))
        .rounded(px(Radius::XS))
        .border_1()
        .border_color(c.at(color, Opacity::ColorTintChart))
        .bg(c.wash(color, selected))
        .child(lead)
        .child(
            // As tall as the box inside the border, which leaves it unrounded, on a line that puts
            // its baseline on the text's.
            div()
                .h(height - px(2.))
                .line_height(height - px(2.) + name_drop(text, cx) * 2.)
                .text_size(TEXT_SIZE)
                .font_weight(FontWeight::NORMAL)
                .text_color(color)
                .whitespace_nowrap()
                .child(label),
        )
}

/// The box a chip's name from `start` to `end` is drawn on, on a line `line_height` tall whose
/// top is at `start.y`.
fn box_bounds(start: Point<Pixels>, end: Point<Pixels>, line_height: Pixels) -> Bounds<Pixels> {
    let height = px(HEIGHT);
    let top = start.y + (line_height - height) / 2.;
    Bounds::from_corners(point(start.x - px(lead()), top), point(end.x + px(PADDING), top + height))
}

/// The chip's box and what leads it behind a message's name of a skill or a thread, which runs from
/// `start` to `end` on a line `line_height` tall whose top is at `start.y`. A `lit` one is under the
/// pointer.
#[allow(clippy::too_many_arguments)]
pub fn paint_box(
    start: Point<Pixels>,
    end: Point<Pixels>,
    line_height: Pixels,
    kind: Kind,
    lead: Lead,
    lit: bool,
    window: &mut Window,
    cx: &App,
) {
    let c = colors(cx);
    let color = kind.color(c);
    let bounds = box_bounds(start, end, line_height);
    let edge = c.at(color, Opacity::ColorTintChart);
    let wash = c.at(color, if lit { Opacity::ColorTintChart } else { Opacity::ColorTint });
    window.paint_quad(quad(bounds, px(Radius::XS), wash, px(1.), edge, BorderStyle::Solid));
    let side = px(SYMBOL_SIZE.side());
    let place = Bounds::new(point(bounds.left() + px(ICON_INSET), bounds.top() + px(ICON_INSET)), size(side, side));
    match lead {
        Lead::Symbol(symbol) => {
            let _ = window.paint_svg(place, icons::path(symbol), None, TransformationMatrix::unit(), color, cx);
        }
        Lead::Image(image) => {
            let _ = window.paint_image(place, place, Corners::default(), image, 0, false);
        }
    }
}
