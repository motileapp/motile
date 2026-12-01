//! A skill a message names, drawn as a chip in the composer and in the transcript: the skill's
//! symbol and its name in the skill colour, on its wash, as the Mac app's `SkillChip` draws it.
//! The side chat command a message starts with is one in the primary colour, with the side chat's
//! symbol.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{IconSize, Opacity, Radius, TextSize, colors};
use crate::ui::icons;

pub const SYMBOL: &str = "box";
const COMMAND_SYMBOL: &str = "message-square-text";
const SYMBOL_SIZE: IconSize = IconSize::Sm;
pub const PADDING: f32 = 5.;
/// The room before the symbol, less than the padding: the symbol's drawing leaves room of its own.
const SYMBOL_INSET: f32 = 3.;
const GAP: f32 = 4.;
/// The room between the chip and the text on either side.
pub const MARGIN: f32 = 1.;
pub const TEXT_SIZE: TextSize = TextSize::Sm;
/// As tall as a line of the composer's text.
const HEIGHT: f32 = 20.;

/// The room before the name: the symbol, the room before it and the gap after it.
fn lead() -> f32 {
    SYMBOL_INSET + SYMBOL_SIZE.side() + GAP
}

/// The room a message leaves before and after a chip's name.
pub fn room() -> (f32, f32) {
    (MARGIN + lead(), PADDING + MARGIN)
}

/// The chip in the composer's text, `height` tall: a skill's, or with `command` the command's.
pub fn chip(label: SharedString, command: bool, selected: bool, height: Pixels, cx: &App) -> Div {
    let c = colors(cx);
    let (symbol, color) = if command { (COMMAND_SYMBOL, c.primary) } else { (SYMBOL, c.skill) };
    div()
        .mx(px(MARGIN))
        .h(height)
        .flex()
        .items_center()
        .gap(px(GAP))
        .pl(px(SYMBOL_INSET))
        .pr(px(PADDING))
        .rounded(px(Radius::XS))
        .border_1()
        .border_color(c.at(color, Opacity::ColorTintChart))
        .bg(c.wash(color, selected))
        .child(icons::symbol(symbol, SYMBOL_SIZE).text_color(color))
        .child(
            div()
                .text_size(TEXT_SIZE)
                .font_weight(FontWeight::NORMAL)
                .text_color(color)
                .whitespace_nowrap()
                .child(label),
        )
}

/// The chip's box and symbol behind a message's name of a skill, which runs from `start` to
/// `end` on a line `line_height` tall whose top is at `start.y`.
pub fn paint_box(start: Point<Pixels>, end: Point<Pixels>, line_height: Pixels, window: &mut Window, cx: &App) {
    let c = colors(cx);
    let height = px(HEIGHT);
    let top = start.y + (line_height - height) / 2.;
    let bounds = Bounds::from_corners(point(start.x - px(lead()), top), point(end.x + px(PADDING), top + height));
    let edge = c.at(c.skill, Opacity::ColorTintChart);
    window.paint_quad(quad(bounds, px(Radius::XS), c.wash(c.skill, false), px(1.), edge, BorderStyle::Solid));
    let side = px(SYMBOL_SIZE.side());
    let symbol = Bounds::new(point(bounds.left() + px(SYMBOL_INSET), top + (height - side) / 2.), size(side, side));
    let _ = window.paint_svg(symbol, icons::path(SYMBOL), None, TransformationMatrix::unit(), c.skill, cx);
}
