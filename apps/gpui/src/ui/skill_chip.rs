//! A skill a message names, drawn as a chip in the composer and in the transcript: the skill's
//! symbol and its name in the skill colour, on its wash, as the Mac app's `SkillChip` draws it.
//! The command of Motile's own a message starts with is one in the working colour with the side chat's
//! or the fork's symbol, and so is a thread it links to, with its project's icon, a reply it quotes or answers,
//! with the quote's or the reply's symbol, and a file of the thread's folder a reply points at, with
//! the file's icon. A model a message names is one in the text's colour, with its agent's logo, and
//! so is a server it names, with the server's icon. A group chat's member an @mention names is one
//! in its bot's colour, with the member's face. An attached file a message points at is one in the
//! working colour, with the symbol of its kind.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::attachment_marks;
use motile_protocol::wire::Agent;

use motile_core::bots::FaceDrawing;

use crate::theme::{Colors, IconSize, Opacity, Radius, TextSize, colors};
use crate::ui::icons;

pub const SYMBOL: &str = "box";

/// What a chip stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Skill,
    Command,
    Fork,
    Thread,
    Quote,
    Reply,
    File,
    /// A file attached to the message.
    Attachment(attachment_marks::Kind),
    Model(Agent),
    /// A server, by its icon.
    Server(&'static str),
    /// A group chat's member, in its bot's colour.
    Member,
}

impl Kind {
    /// The kind of the chip of one of Motile's own commands.
    pub fn command(name: &str) -> Self {
        if name == "fork" { Self::Fork } else { Self::Command }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Skill => SYMBOL,
            Self::Command => "messages-square",
            Self::Fork => "git-fork",
            Self::Thread => "message-square",
            Self::Quote => "quote",
            Self::Reply => "reply",
            Self::File | Self::Attachment(attachment_marks::Kind::File) => "file-text",
            Self::Attachment(attachment_marks::Kind::Image) => "image",
            Self::Attachment(attachment_marks::Kind::Video) => "video",
            Self::Model(_) => SYMBOL,
            Self::Server(icon) => icon,
            Self::Member => "bot-face",
        }
    }

    pub fn color(self, c: &Colors) -> Hsla {
        match self {
            Self::Skill => c.skill,
            Self::Command
            | Self::Fork
            | Self::Thread
            | Self::Quote
            | Self::Reply
            | Self::File
            | Self::Attachment(_) => c.process,
            Self::Model(_) | Self::Server(_) | Self::Member => c.foreground,
        }
    }

    /// A model's, a server's or a member's, in the text's colour unless a member's bot's is given.
    fn is_mention(self) -> bool {
        matches!(self, Self::Model(_) | Self::Server(_) | Self::Member)
    }

    /// Its wash, `lit` at `lit_tint` for the coloured kinds. A model's and a server's are in the
    /// text's colour, which the coloured kinds' opacities leave too strong.
    fn wash(self, c: &Colors, lit: bool, lit_tint: Opacity) -> Hsla {
        let opacity = match (self.is_mention(), lit) {
            (true, false) => Opacity::ChipTint,
            (true, true) => Opacity::ChipTintLit,
            (false, false) => Opacity::ColorTint,
            (false, true) => lit_tint,
        };
        c.at(self.color(c), opacity)
    }

    fn edge(self, c: &Colors) -> Hsla {
        let opacity = if self.is_mention() { Opacity::ChipEdge } else { Opacity::ColorTintChart };
        c.at(self.color(c), opacity)
    }
}

/// What a chip draws before its name: a symbol in its colour, an agent's logo in the agent's, a
/// project's icon or a logo in its own, or a member's face in its bot's.
#[derive(Clone)]
pub enum Lead {
    Symbol(&'static str),
    Logo(Vec<(&'static str, Hsla)>),
    Image(std::sync::Arc<RenderImage>),
    Face(FaceDrawing, Hsla),
}

pub const SYMBOL_SIZE: IconSize = IconSize::Sm;
pub const PADDING: f32 = 5.;
pub const GAP: f32 = 4.;
/// The room between the chip and the text on either side.
pub const MARGIN: f32 = 1.;
pub const TEXT_SIZE: TextSize = TextSize::Sm;
/// As tall as a line of the composer's text.
const HEIGHT: f32 = 20.;
/// How far the icon's square stands from the box's left, top and bottom alike.
pub const ICON_INSET: f32 = (HEIGHT - SYMBOL_SIZE.side()) / 2.;

/// The room before the name: the icon, the room before it and the gap after it.
fn lead() -> f32 {
    ICON_INSET + SYMBOL_SIZE.side() + GAP
}

/// The room a message leaves before and after a chip's name.
pub fn room() -> (f32, f32) {
    (MARGIN + lead(), PADDING + MARGIN)
}

/// The room after a chip's name that punctuation follows.
pub fn tight_room() -> f32 {
    ICON_INSET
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

/// A member's chip's edge and wash, in its bot's colour as the coloured kinds' are in theirs, `lit`
/// at `lit_tint`.
fn toned(c: &Colors, tone: Hsla, lit: bool, lit_tint: Opacity) -> (Hsla, Hsla) {
    (c.at(tone, Opacity::ColorTintChart), c.at(tone, if lit { lit_tint } else { Opacity::ColorTint }))
}

/// The chip in the composer's text of `text`, `height` tall, its name on the text's baseline. A
/// thread's shows `lead`, its project's icon, and a member's its face, on a wash of `tone`. A
/// `tight` one is followed by punctuation, which stands against it.
#[allow(clippy::too_many_arguments)]
pub fn chip(
    label: SharedString,
    kind: Kind,
    lead: Option<AnyElement>,
    tone: Option<Hsla>,
    selected: bool,
    tight: bool,
    height: Pixels,
    text: TextSize,
    cx: &App,
) -> Div {
    let c = colors(cx);
    let color = tone.unwrap_or_else(|| kind.color(c));
    let (edge, wash) = match tone {
        Some(tone) => toned(c, tone, selected, Opacity::ColorTintStronger),
        None => (kind.edge(c), kind.wash(c, selected, Opacity::ColorTintStronger)),
    };
    let lead = lead.unwrap_or_else(|| icons::symbol(kind.symbol(), SYMBOL_SIZE).text_color(color).into_any_element());
    div()
        .ml(px(MARGIN))
        .when(!tight, |chip| chip.mr(px(MARGIN)))
        .h(height)
        .flex()
        .items_center()
        .gap(px(GAP))
        // The border is inside the box, so the padding is the inset less the border.
        .pl(px(ICON_INSET - 1.))
        .pr(px(if tight { ICON_INSET - 1. } else { PADDING }))
        .rounded(px(Radius::XS))
        .border_1()
        .border_color(edge)
        .bg(wash)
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

/// Which ends of a chip a piece of it on one line holds, when the chip is wider than its line. The
/// side a line break cuts is open: no edge and no rounding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ends {
    pub start: bool,
    pub end: bool,
    /// Punctuation follows it, which stands as close to its name as its icon to its start.
    pub tight: bool,
}

/// Where a chip's box starts and ends down a line `line_height` tall whose top is `top`.
pub fn box_span(top: Pixels, line_height: Pixels) -> (Pixels, Pixels) {
    let top = top + (line_height - px(HEIGHT)) / 2.;
    (top, top + px(HEIGHT))
}

/// The box a piece of a chip's name from `from` to `to` is drawn on, on a line `line_height` tall
/// whose top is `top`.
fn box_bounds(from: Pixels, to: Pixels, top: Pixels, line_height: Pixels, ends: Ends) -> Bounds<Pixels> {
    let (top, bottom) = box_span(top, line_height);
    let left = from - px(if ends.start { lead() } else { PADDING });
    let right = to + px(if ends.end && ends.tight { ICON_INSET } else { PADDING });
    Bounds::from_corners(point(left, top), point(right, bottom))
}

/// A piece of a chip's box behind a message's name of a skill or a thread, from `from` to `to` on a
/// line `line_height` tall whose top is `top`, and what leads it on the piece with its start. A
/// `lit` one is under the pointer, or its card is open.
#[allow(clippy::too_many_arguments)]
pub fn paint_box(
    (from, to, top): (Pixels, Pixels, Pixels),
    line_height: Pixels,
    ends: Ends,
    kind: Kind,
    lead: &Lead,
    lit: bool,
    window: &mut Window,
    cx: &App,
) {
    let c = colors(cx);
    let color = kind.color(c);
    let bounds = box_bounds(from, to, top, line_height, ends);
    let (edge, wash) = match lead {
        Lead::Face(_, tone) if kind == Kind::Member => toned(c, *tone, lit, Opacity::ColorTintChart),
        _ => (kind.edge(c), kind.wash(c, lit, Opacity::ColorTintChart)),
    };
    let (start, end) = (round(ends.start), round(ends.end));
    let corners = Corners { top_left: start, bottom_left: start, top_right: end, bottom_right: end };
    let line = |real: bool| if real { px(1.) } else { px(0.) };
    let edges = Edges { top: px(1.), bottom: px(1.), left: line(ends.start), right: line(ends.end) };
    window.paint_quad(quad(bounds, corners, wash, edges, edge, BorderStyle::Solid));
    if !ends.start {
        return;
    }
    let side = px(SYMBOL_SIZE.side());
    let place = Bounds::new(point(bounds.left() + px(ICON_INSET), bounds.top() + px(ICON_INSET)), size(side, side));
    match lead {
        Lead::Symbol(symbol) => {
            let _ = window.paint_svg(place, icons::path(symbol), None, TransformationMatrix::unit(), color, cx);
        }
        Lead::Logo(layers) => {
            for (path, color) in layers {
                let _ = window.paint_svg(place, (*path).into(), None, TransformationMatrix::unit(), *color, cx);
            }
        }
        Lead::Image(image) => {
            let _ = window.paint_image(place, place, Corners::default(), image.clone(), 0, false);
        }
        Lead::Face(drawing, tint) => crate::ui::bot_face::paint_face_in(drawing, *tint, place, window),
    }
}

/// Whether what follows a chip, past the room after it, starts with punctuation, which stands
/// against its box as against a word.
pub fn punctuated(after: &str) -> bool {
    let after = after.trim_start_matches(['\u{a0}', '\u{202f}']);
    after.chars().next().is_some_and(|next| {
        next.is_ascii_punctuation() && !matches!(next, '(' | '[' | '{' | '"' | '\'' | '@' | '$' | '#')
    })
}

fn round(real: bool) -> Pixels {
    if real { px(Radius::XS) } else { px(0.) }
}
