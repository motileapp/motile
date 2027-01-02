//! The controls every view is made of, as the Mac app's `Views/UI` draws them: the button and the
//! menu that looks like it, the spinner, the chip, the switch, the segmented choice, the field
//! and the card. Their sizes are a `ControlSize` and their corners a `Radius`; nothing here is
//! styled by hand.

#![allow(dead_code, reason = "a component offers what the Mac app's does, whether a view uses it yet or not")]

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{Colors, ControlSize, IconSize, Layer, Opacity, Radius, ShadowSize, Surface, TextSize, colors};
use crate::ui::menu::{Anchor, Menu, Opened};
use crate::ui::{OnClick, TakesPress, tooltip};
use crate::ui::{icons, motion};

/// What a button is for, which is how it looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Variant {
    /// The one thing the view calls for.
    Primary,
    /// The others beside it.
    #[default]
    Secondary,
    /// The page's colour inside its border: the buttons of settings rows.
    Outline,
    /// What can't be taken back.
    Danger,
    /// What went well, or is done.
    Success,
    /// What the user is asked to let happen.
    Warning,
    /// What waits for something else, as the composer's buttons while their server connects.
    Waiting,
    /// Nothing until the pointer is over it: the buttons of bars and rows.
    Ghost,
    /// In the colour of a link.
    Link,
    /// A link's colour on a wash of it: a choice that is on.
    Accent,
    /// A secondary button as it is in the dark, over a picture or a video.
    Overlay,
    /// Nothing until the pointer is over it, then lit as an overlay button is: the buttons inside
    /// a `button_pill`.
    OverlayGhost,
    /// The surface's colour, a little see-through, edged and lifted by a shadow: a control that
    /// floats over a map or a picture in either appearance.
    Glass,
    /// What stops a dictation, a step above the composer and lit a step further.
    Stop,
    /// One of a set of choices drawn alike, as a bot's faces: lit as a ghost button under the
    /// pointer, and ringed in the words' colour when chosen.
    Choice,
}

/// What a button shows before its words: a symbol, a picture of its own like a logo, or
/// pictures side by side, as wide as they are (the width they take).
pub enum ControlIcon {
    Symbol(SharedString),
    Picture(AnyElement),
    Pictures(AnyElement, f32),
}

/// The colours and the shape of a button or a menu. Pressed looks as under the pointer does.
#[derive(Clone, Copy)]
pub struct Look {
    pub variant: Variant,
    pub size: ControlSize,
    pub selected: bool,
    /// The layer it lies on.
    pub surface: Surface,
    /// The row it lies on, as it is lit when the pointer is over the button.
    pub row: Option<Layer>,
    /// Round ends, for the composer's buttons.
    pub round: bool,
    /// The sides another control touches, which stay square: (leading, trailing).
    pub joined: (bool, bool),
    /// A colour that says something, like a pull request's state, in place of the quiet ones.
    pub tint: Option<Hsla>,
    /// A ghost button that, until it is lit, is as muted as the time beside it.
    pub quiet: bool,
}

impl Look {
    pub fn new(variant: Variant, size: ControlSize) -> Self {
        Self {
            variant,
            size,
            selected: false,
            surface: Surface::Background,
            row: None,
            round: false,
            joined: (false, false),
            tint: None,
            quiet: false,
        }
    }

    /// Its chevron's colour: its words' on a fill of a colour of its own or when it stands alone,
    /// a step quieter otherwise, and quieter still on a menu.
    pub fn chevron_color(&self, menu: bool, alone: bool, c: &Colors) -> Hsla {
        let words = self.foreground(false, c);
        match self.variant {
            _ if alone => words,
            Variant::Primary | Variant::Danger | Variant::Success | Variant::Warning | Variant::Waiting => words,
            _ if !menu && words == c.foreground => c.muted_foreground,
            _ => c.muted_stronger_foreground,
        }
    }

    pub fn foreground(&self, lit: bool, c: &Colors) -> Hsla {
        if let Some(tint) = self.tint
            && matches!(self.variant, Variant::Ghost | Variant::Secondary | Variant::Outline | Variant::Stop)
        {
            return tint;
        }
        match self.variant {
            Variant::Secondary | Variant::Outline | Variant::Stop => c.foreground,
            Variant::Primary => c.primary_foreground,
            Variant::Danger => c.destructive_foreground,
            Variant::Success => c.success_foreground,
            Variant::Warning => c.warning_foreground,
            Variant::Waiting => c.pending_foreground,
            Variant::Ghost | Variant::Choice => {
                if self.selected || lit {
                    c.foreground
                } else if self.quiet {
                    c.muted_stronger_foreground
                } else {
                    c.muted_foreground
                }
            }
            Variant::Link | Variant::Accent => c.primary,
            Variant::Overlay | Variant::OverlayGhost => c.foreground,
            Variant::Glass => c.foreground,
        }
    }

    /// A button filled with a colour of its own lights by that colour at opacity lit.
    pub fn fill(&self, lit: bool, c: &Colors) -> Hsla {
        let filled = |color: Hsla| if lit { c.at(color, Opacity::Lit) } else { color };
        let on = self.selected || lit;
        match self.variant {
            Variant::Primary => filled(c.primary),
            Variant::Secondary => self.surface.layer(if on { Layer::ControlLit } else { Layer::Control }, c),
            Variant::Stop => {
                if on {
                    c.border_composer_strongest
                } else {
                    c.border_composer_stronger
                }
            }
            Variant::Outline => {
                if on {
                    self.surface.layer(Layer::Control, c)
                } else {
                    c.background
                }
            }
            Variant::Danger => filled(c.destructive),
            Variant::Success => filled(c.success),
            Variant::Warning => filled(c.warning),
            Variant::Waiting => filled(c.pending),
            Variant::Ghost => {
                if self.selected || lit {
                    self.ghost_lit(c)
                } else {
                    transparent_black()
                }
            }
            Variant::Choice => {
                if lit {
                    self.ghost_lit(c)
                } else {
                    transparent_black()
                }
            }
            Variant::Link => {
                if lit {
                    c.wash(c.primary, false)
                } else {
                    transparent_black()
                }
            }
            Variant::Accent => c.wash(c.primary, lit),
            Variant::Overlay => {
                if lit {
                    c.overlay_button_accent
                } else {
                    c.overlay_button
                }
            }
            Variant::OverlayGhost => {
                if lit {
                    c.overlay_button_accent
                } else {
                    transparent_black()
                }
            }
            Variant::Glass => {
                if on {
                    self.surface.color(c)
                } else {
                    c.at(self.surface.color(c), Opacity::Lit)
                }
            }
        }
    }

    /// A ghost button lights a step above the row it lies on.
    fn ghost_lit(&self, c: &Colors) -> Hsla {
        let layer = match self.row {
            Some(Layer::RowSelected | Layer::ControlLit) => Layer::ControlLitOnSelected,
            Some(Layer::Row | Layer::Control) => Layer::ControlLit,
            Some(Layer::Chip) => return c.border_accent,
            _ => Layer::Control,
        };
        self.surface.layer(layer, c)
    }

    /// The line around an outline button, a secondary one on a surface that edges its controls, a
    /// button over a picture, or a chosen choice.
    pub fn border(&self, c: &Colors) -> Option<Hsla> {
        match self.variant {
            Variant::Outline => Some(self.surface.border(c)),
            Variant::Secondary if self.surface.edges_controls() => Some(self.surface.layer(Layer::ControlLit, c)),
            Variant::Overlay => Some(c.border_overlay_button),
            Variant::Choice if self.selected => Some(c.foreground),
            _ => None,
        }
    }

    /// The shadow a glass control floats on, with its edge as a hairline that takes no room.
    pub fn shadow(&self, c: &Colors) -> Option<Vec<BoxShadow>> {
        if self.variant != Variant::Glass {
            return None;
        }
        let edge = BoxShadow {
            color: self.surface.border(c),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        };
        Some([vec![edge], c.shadow(ShadowSize::Sm, Opacity::ShadowStronger)].concat())
    }

    pub fn radius(&self) -> f32 {
        if self.round { self.size.height() / 2. - self.light_inset() } else { self.size.radius() }
    }

    /// How far inside its label its light stands: a pill's buttons light a little smaller than they are.
    pub fn light_inset(&self) -> f32 {
        if self.variant == Variant::OverlayGhost { crate::ui::parts::PILL_LIGHT_INSET } else { 0. }
    }

    /// The corners: the joined sides stay square.
    pub fn corners(&self) -> Corners<Pixels> {
        let radius = px(self.radius());
        let leading = if self.joined.0 { px(0.) } else { radius };
        let trailing = if self.joined.1 { px(0.) } else { radius };
        Corners { top_left: leading, bottom_left: leading, top_right: trailing, bottom_right: trailing }
    }
}

/// The text with the dots between its parts muted, as "Opus 5.5 · Work".
pub fn dotted(text: impl Into<SharedString>, c: &Colors) -> StyledText {
    dotted_in(text, c.muted_strongest_foreground)
}

/// The text with the dots between its parts in `dot`.
pub fn dotted_in(text: impl Into<SharedString>, dot: Hsla) -> StyledText {
    let text: SharedString = text.into();
    let muted = HighlightStyle { color: Some(dot), ..Default::default() };
    let dots: Vec<_> = text.match_indices(" · ").map(|(start, dot)| (start..start + dot.len(), muted)).collect();
    StyledText::new(text).with_highlights(dots)
}

/// The title in the foreground, with its dots muted, and `tinted` after it in `tint`.
fn tinted_dotted(title: &str, tinted: &str, tint: Hsla, c: &Colors) -> StyledText {
    let muted = HighlightStyle { color: Some(c.muted_strongest_foreground), ..Default::default() };
    let mut highlights: Vec<_> =
        title.match_indices(" · ").map(|(start, dot)| (start..start + dot.len(), muted)).collect();
    highlights.push((
        title.len() + 1..title.len() + 1 + tinted.len(),
        HighlightStyle { color: Some(tint), ..Default::default() },
    ));
    StyledText::new(format!("{title} {tinted}")).with_highlights(highlights)
}

/// Where the words of a label that fills sit.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Alignment {
    Leading,
    #[default]
    Center,
}

/// What a button or a menu says: a symbol, words, or both. While `pending` the spinner stands
/// where the symbol is, or over the words when there is none, and the width stays. A symbol that
/// turns turns itself instead. With a `pending_title` it says that beside the spinner instead.
pub struct ControlLabel {
    pub title: Option<SharedString>,
    pub icon: Option<ControlIcon>,
    pub size: ControlSize,
    pub chevron: bool,
    pub pending: bool,
    /// How often it was pressed, which turns a symbol that turns once each time.
    pub presses: usize,
    pub pending_title: Option<SharedString>,
    pub fills: bool,
    /// Where its words sit when it fills.
    pub alignment: Alignment,
    /// The side of the symbol's or the picture's square where it isn't the one that goes with `size`.
    pub symbol_size: Option<IconSize>,
    /// The room between its symbol and its words where it isn't the one that goes with `size`.
    pub gap: Option<f32>,
    /// The room between its words and its sides where it isn't the one that goes with `size`.
    pub padding: Option<f32>,
    /// How tall it is where it isn't as tall as `size`.
    pub height: Option<f32>,
    /// Words cut short lose their middle, as a branch's name does, rather than their end.
    pub middle: bool,
    /// Its digits are all one width, as a count that changes.
    pub tabular: bool,
    /// Words after the title in `tint`, as "working" after "2 agents", which leave the title in
    /// the foreground.
    pub tinted: Option<SharedString>,
    /// After its words, as the key that presses it, and how wide that is.
    pub mark: Option<(AnyElement, f32)>,
    pub tint: Option<Hsla>,
    /// Its words stand for what isn't chosen yet, in the placeholder colour.
    pub placeholder: bool,
    /// When it fills, its words are at the start and its chevron at the end.
    pub spread: bool,
    /// Its symbol stands after its words, as an Expand button's.
    pub symbol_after: bool,
    /// It is a pill, whose round ends want its symbol as far from its side as its words, and its
    /// words further from its sides.
    pub round: bool,
    /// Its words are the prose's, as the text it stands under. Its sides are tight, so its
    /// chevron stands as far from its side as its words.
    pub prose: bool,
    /// Its chevron points up, at what it hides again.
    pub chevron_up: bool,
    /// How far its chevron has turned over, from 0 to 1, as what it opens opens.
    pub chevron_turn: f32,
    /// A dot on its symbol's corner, for something that needs the user. The symbol is then the one
    /// named `-dotted`, which has the dot cut out of it.
    pub dot: Option<Hsla>,
    /// The chevron's colour where it isn't a step quieter than the words.
    pub chevron_color: Option<Hsla>,
}

/// Where the baseline of prose words on a control `size` tall stands from its top: the middle of
/// their capitals and of their small letters is the control's.
pub fn prose_baseline(size: ControlSize, cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&crate::transcript::rows::font(crate::theme::UI_FONT, FontWeight::NORMAL, false));
    let text = Pixels::from(crate::theme::PROSE_SIZE);
    let (cap, x) = (f32::from(system.cap_height(id, text)), f32::from(system.x_height(id, text)));
    (size.height() / 2. + (cap + x) / 4.).round()
}

impl ControlLabel {
    pub fn new(size: ControlSize) -> Self {
        Self {
            title: None,
            icon: None,
            size,
            chevron: false,
            pending: false,
            presses: 0,
            pending_title: None,
            fills: false,
            alignment: Alignment::Center,
            symbol_size: None,
            gap: None,
            padding: None,
            height: None,
            middle: false,
            tabular: false,
            tinted: None,
            tint: None,
            mark: None,
            placeholder: false,
            spread: false,
            symbol_after: false,
            round: false,
            prose: false,
            chevron_up: false,
            chevron_turn: 0.,
            dot: None,
            chevron_color: None,
        }
    }

    fn text_size(&self) -> TextSize {
        if self.prose { crate::theme::PROSE_SIZE } else { self.size.text_size() }
    }

    fn weight(&self) -> FontWeight {
        if self.prose { FontWeight::NORMAL } else { FontWeight::MEDIUM }
    }

    /// How far prose words set on a line as tall as the control, and the chevron after them, move
    /// from where they would be centred. The words are mostly small letters, so the middle of their
    /// capitals and of their small letters is the control's, and the chevron is on the small
    /// letters' middle.
    fn prose_shifts(&self, cx: &App) -> (f32, f32) {
        let height = self.size.height();
        let system = cx.text_system();
        let id = system.resolve_font(&crate::transcript::rows::font(crate::theme::UI_FONT, self.weight(), false));
        let size = Pixels::from(self.text_size());
        let x = f32::from(system.x_height(id, size));
        let baseline = prose_baseline(self.size, cx);
        // A line centres its ascent and descent, which the font gives below its baseline as negative.
        let (ascent, descent) = (f32::from(system.ascent(id, size)), f32::from(system.descent(id, size)).abs());
        let drawn = (height - ascent - descent) / 2. + ascent;
        // GPUI rounds a symbol's half-pixel top toward zero, up the screen, so the chevron starts half lower.
        (baseline - drawn, baseline - x / 2. - height / 2. + 0.5)
    }

    fn wordless(&self) -> bool {
        self.title.is_none() && !self.chevron
    }

    fn mark_size(&self) -> IconSize {
        let wordless_symbol = self.wordless() && matches!(self.icon, Some(ControlIcon::Symbol(_)));
        let fitting = if wordless_symbol { self.size.wordless_symbol() } else { self.size.symbol() };
        self.symbol_size.unwrap_or(fitting)
    }

    /// The room between its words and its sides.
    fn side_padding(&self) -> f32 {
        self.padding.unwrap_or(self.size.padding() + if self.round { ROUND_END_ROOM } else { 0. })
    }

    /// How wide it is drawn when nothing cuts its words short, as `render` lays it out.
    pub fn natural_width(&self, window: &mut Window) -> f32 {
        let size = self.size;
        let wordless = self.wordless();
        let padding = self.side_padding();
        let (leading, trailing) = self.outsets();
        let (leading, trailing) = if wordless { (0., 0.) } else { (padding - leading, padding - trailing) };
        let mark = self.icon.as_ref().map(|icon| match icon {
            ControlIcon::Picture(_) | ControlIcon::Symbol(_) => self.mark_size().side(),
            ControlIcon::Pictures(_, width) => *width,
        });
        let words = self.title.as_ref().map(|title| {
            let text = match &self.tinted {
                Some(tinted) => format!("{title} {tinted}"),
                None => title.to_string(),
            };
            crate::ui::text_width(&text, self.text_size(), self.weight(), window)
        });
        let stack = match (mark, words) {
            (Some(mark), Some(words)) => mark + self.gap.unwrap_or(size.gap()) + words,
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => 0.,
        };
        let has_stack = mark.is_some() || words.is_some();
        let chevron = match self.chevron {
            true => size.chevron().side() * 14. / 24. + if has_stack { size.gap() } else { 0. },
            false => 0.,
        };
        let after = self.mark.as_ref().map_or(0., |(_, width)| size.gap() + width);
        (leading + self.picture_inset() + stack + after + chevron + trailing).max(size.height())
    }

    /// How much nearer its sides its symbol and its chevron stand than its words would.
    fn outsets(&self) -> (f32, f32) {
        let symbol = match &self.icon {
            _ if self.round => 0.,
            None => 0.,
            Some(ControlIcon::Symbol(_)) => self.size.symbol_outset_drawn(self.symbol_size),
            Some(_) => self.size.symbol_outset(),
        };
        let chevron = if self.chevron && !self.prose { self.size.chevron_outset() } else { 0. };
        if self.symbol_after { (0., symbol.max(chevron)) } else { (symbol, chevron) }
    }

    /// A picture smaller than the square stays centred where the square would be.
    fn picture_inset(&self) -> f32 {
        match (&self.icon, self.symbol_size) {
            (Some(ControlIcon::Picture(_)), Some(size)) => (self.size.symbol().side() - size.side()) / 2.,
            _ => 0.,
        }
    }

    pub fn render(self, cx: &App) -> Div {
        let c = colors(cx);
        let size = self.size;
        let wordless = self.wordless();
        let has_icon = self.icon.is_some();
        let mark_size = self.mark_size();
        let side_padding = self.side_padding();
        let picture_inset = self.picture_inset();
        let gap = self.gap.unwrap_or(size.gap());
        let waiting_title = if self.pending { self.pending_title.clone() } else { None };
        let spins = self.pending && has_icon;
        let presses = self.presses;
        let middle = self.middle;
        let tabular = self.tabular;
        let tinted = self.tinted.clone().zip(self.tint);
        let placeholder = self.placeholder;
        let spread = self.fills && self.spread;
        let symbol_after = self.symbol_after;
        let (text_size, weight) = (self.text_size(), self.weight());
        let prose = self.prose;
        let dot = self.dot;
        let (words_shift, chevron_shift) = if prose { self.prose_shifts(cx) } else { (0., 0.) };
        let line = size.height();
        let words = |title: Option<SharedString>,
                     tinted: Option<(SharedString, Hsla)>,
                     spins: bool,
                     icon: Option<ControlIcon>,
                     hidden: bool| {
            let turning = matches!(&icon, Some(ControlIcon::Symbol(symbol)) if icons::turns(symbol));
            div()
                .flex()
                .items_center()
                .gap(px(gap))
                .when(symbol_after, |row| row.flex_row_reverse())
                .when(spins && !turning, |row| row.child(Spinner::new(mark_size).render(cx)))
                .when(!spins || turning, |row| {
                    row.when_some(icon, |row, icon| match icon {
                        ControlIcon::Symbol(name) if turning => {
                            row.child(turning_symbol(name, mark_size, spins).presses(presses))
                        }
                        ControlIcon::Symbol(name) => match dot {
                            Some(dot) => row.child(dotted_symbol(&name, mark_size, dot)),
                            None => row.child(icons::symbol(name, mark_size)),
                        },
                        ControlIcon::Picture(picture) => row.child(
                            div()
                                .size(px(mark_size.side()))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .child(picture),
                        ),
                        ControlIcon::Pictures(pictures, _) => row.child(div().flex_shrink_0().child(pictures)),
                    })
                })
                .when_some(title, |row, title| {
                    row.child(
                        div()
                            .min_w_0()
                            .text_size(text_size)
                            .font_weight(weight)
                            .when(prose, |text| text.line_height(px(line)).relative().top(px(words_shift)))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .map(|text| if middle { text.text_ellipsis_middle() } else { text.text_ellipsis() })
                            .when(tabular, |text| text.font_features(crate::ui::tabular_numbers()))
                            .when(hidden, |text| text.opacity(0.))
                            .when(placeholder, |text| text.text_color(c.muted_stronger_foreground))
                            .map(|text| match tinted {
                                Some((tinted, tint)) => {
                                    text.text_color(c.foreground).child(tinted_dotted(&title, &tinted, tint, c))
                                }
                                None => text.child(dotted(title, c)),
                            }),
                    )
                })
        };
        let overlay_spinner = self.pending && !has_icon && waiting_title.is_none();
        let text_hidden = self.pending && !spins;
        let (leading, trailing) = self.outsets();
        let (leading, trailing) = if wordless { (0., 0.) } else { (side_padding - leading, side_padding - trailing) };
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(size.gap()))
            .when(self.fills, |label| {
                label.w_full().when(self.alignment == Alignment::Center, |label| label.justify_center())
            })
            .min_w(px(size.height()))
            .h(px(self.height.unwrap_or(size.height())))
            .pl(px(leading + picture_inset))
            .pr(px(trailing))
            .when(wordless, |label| label.justify_center())
            .when(has_icon || self.title.is_some(), |label| {
                let stack = div()
                    .relative()
                    .min_w_0()
                    .when(spread, |stack| stack.flex_1())
                    .child(
                        words(self.title.clone(), tinted, spins, self.icon, text_hidden)
                            .when(waiting_title.is_some(), |w| w.opacity(0.)),
                    )
                    .when_some(waiting_title, |stack, waiting| {
                        stack.child(div().absolute().inset_0().flex().items_center().child(words(
                            Some(waiting),
                            None,
                            true,
                            None,
                            false,
                        )))
                    });
                label.child(stack)
            })
            .when_some(self.mark, |label, (mark, _)| label.child(div().flex_shrink_0().child(mark)))
            .when(self.chevron, |label| {
                let color = self.chevron_color.unwrap_or(c.muted_stronger_foreground);
                let chevron = icons::trimmed_chevron(size.chevron()).text_color(color);
                let turn = if self.chevron_up { 1. } else { self.chevron_turn };
                let chevron = chevron.rotate(180. * turn);
                label.child(div().flex().relative().top(px(chevron_shift)).child(chevron))
            })
            .when(overlay_spinner, |label| {
                label.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Spinner::new(mark_size).render(cx)),
                )
            })
    }
}

const DOT: f32 = 6.;

/// The symbol with a dot on its corner, where the Mac app has it.
fn dotted_symbol(name: &str, size: IconSize, dot: Hsla) -> Div {
    let at = |part: f32| px(size.side() * part / 24. - DOT / 2.);
    div()
        .relative()
        .flex_shrink_0()
        .child(icons::symbol(format!("icons/{name}-dotted.svg"), size))
        .child(div().absolute().left(at(20.)).top(at(5.)).size(px(DOT)).rounded_full().bg(dot))
}

/// A symbol that turns while `turning`, as an arrow that goes round does in place of the spinner,
/// and finishes the turn it is on once that ends. Each of its presses and each start turns it at
/// least once, so that a press is seen even when nothing waits.
pub fn turning_symbol(name: SharedString, size: IconSize, turning: bool) -> TurningSymbol {
    TurningSymbol { name, size, turning, presses: 0 }
}

#[derive(IntoElement)]
pub struct TurningSymbol {
    name: SharedString,
    size: IconSize,
    turning: bool,
    presses: usize,
}

impl TurningSymbol {
    pub fn presses(mut self, presses: usize) -> Self {
        self.presses = presses;
        self
    }
}

/// Where a turning symbol's angle comes from: the angle it was at when `turning` or its presses
/// last changed, since when, and the angle it turns to at least.
struct Turn {
    turning: bool,
    presses: usize,
    from: f32,
    since: std::time::Instant,
    until: f32,
}

impl Turn {
    fn turned(&self) -> f32 {
        self.from + 360. * self.since.elapsed().as_secs_f32() / Spinner::TURN
    }

    /// Where it stops once it doesn't turn: the next whole turn, and no sooner than `until`.
    fn stop(&self) -> f32 {
        ((self.from / 360.).ceil() * 360.).max(self.until)
    }

    /// Its angle now, in degrees: going on while it turns, and stopped once it doesn't.
    fn angle(&self) -> f32 {
        if self.turning { self.turned() } else { self.turned().min(self.stop()) }
    }
}

impl RenderOnce for TurningSymbol {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("turning-{}", self.name));
        let (turning, presses) = (self.turning, self.presses);
        let state = window.use_keyed_state(key, cx, |_, _| Turn {
            turning,
            presses,
            from: 0.,
            since: std::time::Instant::now(),
            until: if turning { 360. } else { 0. },
        });
        let (was_turning, pressed_before) = (state.read(cx).turning, state.read(cx).presses);
        if was_turning != turning || pressed_before != presses {
            state.update(cx, |turn, _| {
                let now = turn.angle();
                let from = now % 360.;
                let starts = turning || presses != pressed_before;
                let until = if starts { 360. } else { (turn.until - (now - from)).max(0.) };
                *turn = Turn { turning, presses, from, since: std::time::Instant::now(), until };
            });
        }
        let turn = state.read(cx);
        let stopped = !turn.turning && turn.turned() >= turn.stop();
        let angle = turn.angle();
        if !stopped {
            window.request_animation_frame();
        }
        icons::symbol(self.name, self.size).rotate(if stopped { 0. } else { angle % 360. })
    }
}

/// How long a button's new colour takes to grow from its centre over the old one when what it is
/// for changes, as from waiting to sending.
const RECOLOR: std::time::Duration = std::time::Duration::from_millis(200);

/// What a button keeps between frames for its colour and its signal rings: the variant it shows,
/// its fill and opacity then, the fill and opacity a new one grows over and since when, and the
/// rings' colour with when they stopped starting, so that the last ones still go out.
#[derive(Clone, Copy)]
struct ButtonMotion {
    variant: Variant,
    fill: Hsla,
    opacity: f32,
    grown_over: Option<(Hsla, f32, std::time::Instant)>,
    rings: Option<(Hsla, Option<std::time::Instant>)>,
}

impl ButtonMotion {
    /// How far the new colour has grown, when one grows.
    fn revealed(&self) -> Option<f32> {
        let (_, _, since) = self.grown_over?;
        let progress = since.elapsed().as_secs_f32() / RECOLOR.as_secs_f32();
        (progress < 1.).then(|| motion::cubic_bezier((0.25, 1.), (0.5, 1.), progress))
    }
}

/// How long a chevron takes to turn over as what it opens opens.
const CHEVRON_TURN: std::time::Duration = std::time::Duration::from_millis(200);

/// How far an inline button's light reaches above and below its words.
const INLINE_LIGHT_ROOM: f32 = 3.;
/// How much further a pill's words stand from its round ends than a control's from its sides.
const ROUND_END_ROOM: f32 = 2.;

/// The button. It says what it does with words, a symbol or both, in one of three sizes. While
/// `pending` it shows the spinner and takes no presses. `margin` is room around it that is its
/// own, so that neighbours leave no gap to miss.
#[derive(IntoElement)]
pub struct ActionButton {
    id: ElementId,
    help: Option<SharedString>,
    look: Look,
    label: ControlLabel,
    margin: Edges<f32>,
    disabled: bool,
    /// It gives up room when there is too little, cutting its words short.
    truncates: bool,
    /// It stands in a line of text: its symbol or words start where the line does, and it is no
    /// taller than its words, so that nothing moves for it. Its light and its press reach around.
    inline: bool,
    /// Its press reaches across the room it stands in, while its light keeps its own width.
    stretches: bool,
    /// What it opens is open, which turns its chevron over.
    open: bool,
    /// It is a menu's, whose chevron is quieter still.
    menu: bool,
    /// Rings move out from it, while what it does waits for something else.
    signals: bool,
    on_click: Option<OnClick>,
    on_open: Option<OnOpen>,
    /// What a right click offers besides what it does.
    context_menu: Option<MakeMenu>,
}

type OnOpen = Rc<dyn Fn(Opened, &mut Window, &mut App)>;
type MakeMenu = Rc<dyn Fn(&mut App) -> Menu>;

impl ActionButton {
    /// A button with words, and a symbol before them when it has one.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        let title: SharedString = title.into();
        let mut label = ControlLabel::new(ControlSize::Regular);
        label.title = (!title.is_empty()).then_some(title);
        Self {
            id: id.into(),
            help: None,
            look: Look::new(Variant::Secondary, ControlSize::Regular),
            label,
            margin: Edges::default(),
            disabled: false,
            truncates: false,
            inline: false,
            stretches: false,
            open: false,
            menu: false,
            signals: false,
            on_click: None,
            on_open: None,
            context_menu: None,
        }
    }

    /// A button that is only a symbol says what it does in `help`.
    pub fn icon(id: impl Into<ElementId>, symbol: impl Into<SharedString>, help: impl Into<SharedString>) -> Self {
        let mut button = Self::new(id, "");
        button.label.icon = Some(ControlIcon::Symbol(symbol.into()));
        button.help = Some(help.into());
        button.look.variant = Variant::Ghost;
        button
    }

    /// The half of a split button that opens what the other half doesn't do: only a chevron.
    pub fn chevron(id: impl Into<ElementId>, help: impl Into<SharedString>) -> Self {
        let mut button = Self::new(id, "");
        button.help = Some(help.into());
        button.label.chevron = true;
        button.look.variant = Variant::Ghost;
        button
    }

    pub fn symbol(mut self, symbol: impl Into<SharedString>) -> Self {
        self.label.icon = Some(ControlIcon::Symbol(symbol.into()));
        self
    }

    pub fn picture(mut self, picture: impl IntoElement) -> Self {
        self.label.icon = Some(ControlIcon::Picture(picture.into_any_element()));
        self
    }

    /// Pictures side by side before its words, `width` wide.
    pub fn pictures(mut self, pictures: impl IntoElement, width: f32) -> Self {
        self.label.icon = Some(ControlIcon::Pictures(pictures.into_any_element(), width));
        self
    }

    /// Its symbol after its words.
    pub fn symbol_after(mut self) -> Self {
        self.label.symbol_after = true;
        self
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// A dot in `color` on its symbol's corner, for something that needs the user.
    pub fn dot(mut self, color: Hsla) -> Self {
        self.label.dot = Some(color);
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.look.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.look.size = size;
        self.label.size = size;
        self
    }

    pub fn small(self) -> Self {
        self.size(ControlSize::Small)
    }

    pub fn large(self) -> Self {
        self.size(ControlSize::Large)
    }

    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }

    pub fn ghost(self) -> Self {
        self.variant(Variant::Ghost)
    }

    pub fn outline(self) -> Self {
        self.variant(Variant::Outline)
    }

    pub fn overlay(self) -> Self {
        self.variant(Variant::Overlay)
    }

    pub fn danger(self) -> Self {
        self.variant(Variant::Danger)
    }

    pub fn success(self) -> Self {
        self.variant(Variant::Success)
    }

    pub fn link(self) -> Self {
        self.variant(Variant::Link)
    }

    /// The symbol in another size in a button of the same size.
    pub fn symbol_size(mut self, size: IconSize) -> Self {
        self.label.symbol_size = Some(size);
        self
    }

    /// The room between its symbol and its words where it isn't the one that goes with its size.
    pub fn gap(mut self, gap: f32) -> Self {
        self.label.gap = Some(gap);
        self
    }

    /// The room between its words and its sides where it isn't the one that goes with its size.
    pub fn padding(mut self, padding: f32) -> Self {
        self.label.padding = Some(padding);
        self
    }

    /// How tall it is where it isn't as tall as its size.
    pub fn height(mut self, height: f32) -> Self {
        self.label.height = Some(height);
        self
    }

    pub fn pending(mut self, pending: bool) -> Self {
        self.label.pending = pending;
        self
    }

    pub fn pending_title(mut self, title: impl Into<SharedString>) -> Self {
        self.label.pending_title = Some(title.into());
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.look.selected = selected;
        self
    }

    pub fn round(mut self, round: bool) -> Self {
        self.look.round = round;
        self.label.round = round;
        self
    }

    /// It stretches to the width it is given.
    pub fn fills(mut self, fills: bool) -> Self {
        self.label.fills = fills;
        self
    }

    /// Where its words sit when it fills.
    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.label.alignment = alignment;
        self
    }

    /// It opens something to choose from, and shows a chevron for it.
    pub fn opens(mut self, opens: bool) -> Self {
        self.label.chevron = opens;
        self
    }

    /// What it opens is `open`, which turns its chevron over.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// It shows more of what it stands under, with a chevron that points up while that is `open`.
    pub fn expands(mut self, open: bool) -> Self {
        self.label.chevron = true;
        self.label.chevron_up = open;
        self
    }

    /// Its words are the prose's, as the text it stands under.
    pub fn prose(mut self) -> Self {
        self.label.prose = true;
        self
    }

    /// Its words stand for what isn't chosen yet, in the placeholder colour.
    pub fn placeholder(mut self, placeholder: bool) -> Self {
        self.label.placeholder = placeholder;
        self
    }

    /// When it fills, its words are at the start and its chevron at the end.
    pub fn spread(mut self, spread: bool) -> Self {
        self.label.spread = spread;
        self
    }

    pub fn joined(mut self, leading: bool, trailing: bool) -> Self {
        self.look.joined = (leading, trailing);
        self
    }

    pub fn tint(mut self, tint: Option<Hsla>) -> Self {
        self.look.tint = tint;
        self.label.tint = tint;
        self
    }

    /// Words after its title in its tint, which leave the title in the foreground.
    pub fn tinted(mut self, words: impl Into<SharedString>) -> Self {
        self.label.tinted = Some(words.into());
        self
    }

    /// Something `width` wide after its words, as the key that presses it.
    pub fn mark(mut self, mark: impl IntoElement, width: f32) -> Self {
        self.label.mark = Some((mark.into_any_element(), width));
        self
    }

    /// The layer the button lies on.
    pub fn surface(mut self, surface: Surface) -> Self {
        self.look.surface = surface;
        self
    }

    /// Until it is lit, as muted as the time beside it.
    pub fn quiet(mut self) -> Self {
        self.look.quiet = true;
        self
    }

    /// The row it lies on, as it is lit, so that it lights a step above it.
    pub fn row(mut self, row: Option<Layer>) -> Self {
        self.look.row = row;
        self
    }

    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.margin = margin;
        self
    }

    /// The room around its light that takes its presses.
    pub fn margin_edges(&self) -> Edges<f32> {
        self.margin
    }

    /// It gives up room when there is too little, cutting its words short.
    pub fn truncates(mut self, truncates: bool) -> Self {
        self.truncates = truncates;
        self
    }

    /// It stands in a line of text, taking no more room than its symbol and words.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// Its press reaches across the room it stands in, while its light keeps its own width.
    pub fn stretches(mut self) -> Self {
        self.stretches = true;
        self
    }

    /// The room its light takes around its symbol and words when inline, which the line doesn't
    /// give it: before them, and above and below.
    fn inline_bleed(&self, window: &Window) -> (f32, f32) {
        let size = self.label.size;
        let line = window.text_style().line_height.to_pixels(size.text_size().into(), window.rem_size());
        let vertical = (size.height() - f32::from(line)) / 2.;
        let leading = match self.label.wordless() {
            true => (size.height() - self.label.symbol_size.unwrap_or(size.wordless_symbol()).side()) / 2.,
            false => {
                self.label.side_padding()
                    - if self.label.icon.is_some() && !self.label.round { size.symbol_outset() } else { 0. }
            }
        };
        (leading, vertical.max(0.))
    }

    /// How wide it is with its margin when nothing cuts its words short.
    pub fn natural_width(&self, window: &mut Window, _: &App) -> f32 {
        self.margin.left + self.margin.right + self.label.natural_width(window)
    }

    /// Its digits are all one width, as a count that changes.
    pub fn monospaced_digits(mut self) -> Self {
        self.label.tabular = true;
        self
    }

    /// It gives up room when there is too little, cutting the middle of its words, as a branch's
    /// name is.
    pub fn truncates_middle(mut self) -> Self {
        self.truncates = true;
        self.label.middle = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn signals(mut self, signals: bool) -> Self {
        self.signals = signals;
        self
    }

    /// Opens a menu as a menu's button does: on the pointer's press, which may go on to be let go
    /// on a row, or with the keys.
    pub fn on_open(mut self, handler: impl Fn(Opened, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Acts on the pointer's press rather than its release, as a button held down does; the keys
    /// still click it.
    pub fn on_press(self, handler: impl Fn(Opened, &mut Window, &mut App) + 'static) -> Self {
        self.on_open(handler)
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Opens the menu `menu` makes where it is right clicked. An empty one opens nothing.
    pub fn context_menu(mut self, menu: impl Fn(&mut App) -> Menu + 'static) -> Self {
        self.context_menu = Some(Rc::new(menu));
        self
    }

    /// How often it was pressed, for a symbol that turns once each time.
    fn presses(&self, window: &mut Window, cx: &mut App) -> Option<Entity<usize>> {
        let turns = matches!(&self.label.icon, Some(ControlIcon::Symbol(symbol)) if icons::turns(symbol));
        if !turns {
            return None;
        }
        let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "presses".into());
        Some(window.use_keyed_state(id, cx, |_, _| 0))
    }

    /// Its colour and rings this frame: a new variant starts its colour growing over the old one,
    /// and rings that stop go on until the last ones are out.
    fn motion(&self, fill: Hsla, opacity: f32, signals: bool, window: &mut Window, cx: &mut App) -> ButtonMotion {
        let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "motion".into());
        let variant = self.look.variant;
        let state = window.use_keyed_state(id, cx, |_, _| ButtonMotion {
            variant,
            fill,
            opacity,
            grown_over: None,
            rings: None,
        });
        state.update(cx, |motion, _| {
            let now = std::time::Instant::now();
            if motion.variant != variant {
                motion.grown_over = Some((motion.fill, motion.opacity, now));
                motion.variant = variant;
            } else if motion.revealed().is_none() {
                motion.grown_over = None;
            }
            motion.fill = fill;
            motion.opacity = opacity;
            motion.rings = match motion.rings {
                _ if signals => Some((fill, None)),
                Some((color, None)) => Some((color, Some(now))),
                Some((_, Some(stopped))) if now.duration_since(stopped).as_secs_f32() >= SIGNAL_TRAVEL => None,
                rings => rings,
            };
            *motion
        })
    }
}

impl RenderOnce for ActionButton {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.disabled |= crate::ui::inert(cx);
        let look = self.look;
        let pending = self.label.pending;
        let fills = self.label.fills;
        let active = !self.disabled && !pending;
        let hovered = crate::ui::hover_state(&self.id, window, cx);
        let c = colors(cx);
        let group: SharedString = format!("control-{:?}", self.id).into();
        let fill = look.fill(false, c);
        let lit = look.fill(true, c);
        let foreground = look.foreground(active && *hovered.read(cx), c);
        let opacity = if self.disabled && !pending { c.opacity(Opacity::Disabled) } else { 1. };
        let signals = self.signals && !crate::media::native::reduces_motion();
        let presses = self.presses(window, cx);
        if let Some(presses) = &presses {
            self.label.presses = *presses.read(cx);
        }
        let motion = self.motion(fill, opacity, signals, window, cx);
        let revealed = motion.revealed();
        let opacity = match (motion.grown_over, revealed) {
            (Some((_, from, _)), Some(revealed)) => from + (opacity - from) * revealed,
            _ => opacity,
        };
        // Only a round face clips the growing circle to itself; another changes colour at once. A
        // face with no colour at rest fades the old one out.
        let reveal = revealed
            .filter(|_| look.round)
            .zip(motion.grown_over.map(|(old, _, _)| old))
            .map(|(revealed, old)| (revealed, if fill.a == 0. { old.opacity(1. - revealed) } else { old }));
        if revealed.is_some() || motion.rings.is_some() {
            window.request_animation_frame();
        }
        let corners = look.corners();
        let truncates = self.truncates;
        let bleed = self.inline.then(|| self.inline_bleed(window));
        // An inline button's light hugs its words, while its press keeps the control's height.
        let light_inset = bleed.map_or(0., |(_, vertical)| (vertical - INLINE_LIGHT_ROOM).max(0.));
        let border = look.border(c);
        // An outline button's line lies inside its size, as the other buttons' fill does.
        let inset = if border.is_some() { 1. } else { 0. };
        if self.label.chevron {
            let alone = self.label.title.is_none() && self.label.icon.is_none();
            self.label.chevron_color = Some(look.chevron_color(self.menu, alone, c));
        }
        if self.label.chevron && !self.menu {
            let turn = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "chevron".into());
            self.label.chevron_turn = motion::eased(turn, if self.open { 1. } else { 0. }, CHEVRON_TURN, window, cx);
        }
        let pill = look.light_inset();
        let label = self
            .label
            .render(cx)
            .when(truncates, |label| label.min_w_0())
            .mx(px(-inset - pill))
            .my(px(-light_inset - inset - pill));
        let face = div()
            .id("face")
            .mx(px(pill))
            .my(px(light_inset + pill))
            // A block would collapse the label's margins into its own.
            .when(pill > 0., |face| face.flex())
            .when(fills, |inner| inner.w_full())
            .when(truncates, |inner| inner.min_w_0())
            .rounded_tl(corners.top_left)
            .rounded_tr(corners.top_right)
            .rounded_bl(corners.bottom_left)
            .rounded_br(corners.bottom_right)
            .bg(reveal.map_or(fill, |(_, old)| old))
            .when_some(reveal, |inner, (revealed, _)| {
                let side = look.size.height() * revealed;
                inner.relative().child(
                    div()
                        .absolute()
                        .top(px((look.size.height() - side) / 2.))
                        .left(relative(0.5))
                        .ml(px(-side / 2.))
                        .size(px(side))
                        .rounded_full()
                        .bg(fill),
                )
            })
            .when_some(border, |inner, border| inner.border_1().border_color(border))
            .when_some(look.shadow(c), |inner, shadow| inner.shadow(shadow))
            .text_color(foreground)
            .when(active, |inner| {
                inner
                    .group_hover(group.clone(), move |inner| inner.bg(lit))
                    .group_active(group.clone(), move |inner| inner.bg(lit))
            })
            .child(label);
        let face = match motion.rings {
            Some((color, stopped)) => {
                div().relative().children(signal_rings(&look, color, stopped)).child(face).into_any_element()
            }
            None => face.into_any_element(),
        };
        div()
            .id(self.id.clone())
            .group(group)
            .when(truncates, |button| button.min_w_0().flex())
            .when(!truncates, |button| button.flex_shrink_0())
            .when(fills || self.stretches, |button| button.w_full())
            .when(self.stretches, |button| button.flex())
            .pt(px(self.margin.top))
            .pl(px(self.margin.left))
            .pb(px(self.margin.bottom))
            .pr(px(self.margin.right))
            .when_some(bleed, |button, (leading, vertical)| button.ml(px(-leading)).my(px(-vertical)))
            .when(opacity < 1., |button| button.opacity(opacity))
            .cursor_default()
            .child(face)
            .on_hover(crate::ui::track_hover(&hovered))
            .when_some(self.help, |button, help| button.tooltip(tooltip(help)))
            .when_some(self.on_click.filter(|_| active), |button, on_click| {
                button.takes_press().on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    if let Some(presses) = &presses {
                        presses.update(cx, |presses, _| *presses += 1);
                    }
                    on_click(event, window, cx)
                })
            })
            .when_some(self.on_open.filter(|_| active), |button, on_open| {
                let keys = on_open.clone();
                button
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_open(Opened::Press, window, cx)
                    })
                    .on_click(move |event, window, cx| {
                        if !event.is_keyboard() {
                            return;
                        }
                        cx.stop_propagation();
                        keys(Opened::Keys, window, cx)
                    })
            })
            .when_some(self.context_menu.filter(|_| active), |button, menu| {
                button.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    let menu = menu(cx);
                    if menu.is_empty() {
                        return;
                    }
                    cx.stop_propagation();
                    menu.show(event.position, window, cx)
                })
            })
    }
}

/// How long a signal ring takes to move out from a button, how often a new one starts, and how far
/// it goes, of the button's height.
const SIGNAL_TRAVEL: f32 = 1.5;
const SIGNAL_EVERY: f32 = 1.;
const SIGNAL_SPREAD: f32 = 0.22;
const SIGNAL_LINE: f32 = 3.;
const SIGNAL_OPACITY: f32 = 0.6;

/// The clock every button's signal rings keep, so that they start alike.
static SIGNAL_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The seconds since the rings' clock started, at `at`.
fn signal_clock(at: std::time::Instant) -> f32 {
    at.saturating_duration_since(*SIGNAL_START.get_or_init(std::time::Instant::now)).as_secs_f32()
}

/// Rings in the button's colour that move out from behind it, a new one each `SIGNAL_EVERY` while
/// the last is still on its way, seen only outside it: a ring's line is what has come out past the
/// edge, up to its full width. Once they `stopped`, the ones on their way still go out and no more
/// start.
fn signal_rings(look: &Look, color: Hsla, stopped: Option<std::time::Instant>) -> Vec<Div> {
    let now = signal_clock(std::time::Instant::now());
    let newest = (stopped.map_or(now, signal_clock) / SIGNAL_EVERY).floor() * SIGNAL_EVERY;
    let side = look.size.height();
    let radius = look.radius();
    (0..=(SIGNAL_TRAVEL / SIGNAL_EVERY) as usize)
        .map(|older| (now - newest + older as f32 * SIGNAL_EVERY) / SIGNAL_TRAVEL)
        .filter(|progress| *progress < 1.)
        .map(|progress| {
            let out = 1. - (1. - progress).powi(3);
            let grown = side * SIGNAL_SPREAD * out;
            div()
                .absolute()
                .top(px(-grown))
                .left(px(-grown))
                .right(px(-grown))
                .bottom(px(-grown))
                .rounded(px(radius + grown))
                .border(px(SIGNAL_LINE.min(grown)))
                .border_color(color.opacity(SIGNAL_OPACITY * (1. - out)))
        })
        .collect()
}

type BuildMenu = Rc<dyn Fn(&mut Window, &mut App) -> Menu>;
type OnChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type OnSelect = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A menu that looks and is sized as the button is. With words it shows what is chosen, and a
/// chevron after it. The menu is built when it opens, under the button.
#[derive(IntoElement)]
pub struct ActionMenu {
    button: ActionButton,
    anchor: Anchor,
    build: BuildMenu,
    shortcut: Option<&'static str>,
    margin: Edges<f32>,
    /// It opens over its button, its right edge on the button's, as the composer's do.
    up: bool,
    /// It opens under its button, its right edge on the button's.
    end: bool,
}

impl ActionMenu {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        build: impl Fn(&mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        let mut button = ActionButton::new(id, title).variant(Variant::Ghost).opens(true);
        button.menu = true;
        Self {
            button,
            anchor: Anchor::default(),
            build: Rc::new(build),
            shortcut: None,
            margin: Edges::default(),
            up: false,
            end: false,
        }
    }

    pub fn icon(
        id: impl Into<ElementId>,
        symbol: impl Into<SharedString>,
        help: impl Into<SharedString>,
        build: impl Fn(&mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        Self {
            button: ActionButton::icon(id, symbol, help),
            anchor: Anchor::default(),
            build: Rc::new(build),
            shortcut: None,
            margin: Edges::default(),
            up: false,
            end: false,
        }
    }

    /// Room around its button that takes its presses, while the menu opens under its light.
    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.button = self.button.margin(margin);
        self.margin = margin;
        self
    }

    /// Changes the button the menu opens from.
    pub fn button(mut self, change: impl FnOnce(ActionButton) -> ActionButton) -> Self {
        self.button = change(self.button);
        self
    }

    /// Opens the menu over the button, as what the composer's buttons open does.
    pub fn up(mut self) -> Self {
        self.up = true;
        self
    }

    /// Opens the menu under the button with its right edge on the button's, for a button at the
    /// right of what it lies in.
    pub fn end(mut self) -> Self {
        self.end = true;
        self
    }

    /// Makes the button the one the command's keys press.
    pub fn shortcut(mut self, command: &'static str) -> Self {
        self.shortcut = Some(command);
        self
    }

    /// How wide its button is when nothing cuts its words short.
    pub fn natural_width(&self, window: &mut Window, cx: &App) -> f32 {
        self.button.natural_width(window, cx)
    }
}

impl RenderOnce for ActionMenu {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let anchor = self.anchor.clone();
        let opens = self.anchor.clone();
        let build = self.build;
        let fills = self.button.label.fills;
        let (margin, up, end) = (self.margin, self.up, self.end);
        let _ = window;
        div()
            .relative()
            .flex_shrink_0()
            .when(fills, |menu| menu.w_full())
            .child(
                div()
                    .absolute()
                    .top(px(margin.top))
                    .left(px(margin.left))
                    .bottom(px(margin.bottom))
                    .right(px(margin.right))
                    .child(anchor.track()),
            )
            .children(self.shortcut.map(crate::keyboard::target))
            .child(self.button.on_open(move |opened, window, cx| {
                let menu = build(window, cx);
                if menu.is_empty() {
                    return;
                }
                match (up, end) {
                    (true, _) => menu.show_over_right(&opens, 4., opened, window, cx),
                    (false, true) => menu.show_under_right(&opens, 4., opened, window, cx),
                    (false, false) => menu.show_under(&opens, 4., opened, window, cx),
                }
            }))
    }
}

/// One of a few options, as a secondary button that fills its width: the chosen one's title, or
/// the placeholder in its colour, at the start and the chevron at the end. A press opens the
/// options under it, with a check by the chosen one.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    options: Vec<SharedString>,
    selected: Option<usize>,
    placeholder: SharedString,
    size: ControlSize,
    surface: Surface,
    disabled: bool,
    on_select: Option<OnSelect>,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, options: Vec<SharedString>, selected: Option<usize>) -> Self {
        Self {
            id: id.into(),
            options,
            selected,
            placeholder: "Choose".into(),
            size: ControlSize::Regular,
            surface: Surface::Background,
            disabled: false,
            on_select: None,
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let chosen = self.selected.and_then(|index| self.options.get(index)).cloned();
        let title = chosen.clone().unwrap_or_else(|| self.placeholder.clone());
        let (options, selected, on_select) = (self.options, self.selected, self.on_select);
        let menu = ActionMenu::new(self.id.clone(), title.clone(), move |_, _| {
            options.iter().enumerate().fold(Menu::new(), |menu, (index, option)| {
                let on_select = on_select.clone();
                menu.checked(selected == Some(index), option.clone(), move |window, cx| {
                    let Some(on_select) = &on_select else { return };
                    on_select(index, window, cx)
                })
            })
        })
        .button(|button| {
            button
                .variant(Variant::Secondary)
                .size(self.size)
                .surface(self.surface)
                .fills(true)
                .alignment(Alignment::Leading)
                .spread(true)
                .truncates(true)
                .placeholder(chosen.is_none())
                .disabled(self.disabled)
        });
        div()
            .id(ElementId::NamedChild(std::sync::Arc::new(self.id), "select".into()))
            .w_full()
            .min_w_0()
            .role(Role::ComboBox)
            .aria_label(title)
            .child(menu)
    }
}

/// What is under way: Lucide's loader, turning, in the colour of the text around it.
pub struct Spinner {
    size: IconSize,
    slow: bool,
}

impl Spinner {
    /// The loader reaches every side of its square, so it is drawn smaller in it to look as
    /// large as the symbols it stands in for.
    const FILL: f32 = 0.85;
    /// How long a turn takes, in seconds.
    pub const TURN: f32 = 1.2;
    /// The same for a `slow` one, for something that works for minutes, as a run of GitHub Actions.
    const SLOW_TURN: f32 = 2.4;

    pub fn new(size: IconSize) -> Self {
        Self { size, slow: false }
    }

    pub fn regular() -> Self {
        Self::new(ControlSize::Regular.symbol())
    }

    pub fn slow(mut self) -> Self {
        self.slow = true;
        self
    }

    pub fn render(self, _: &App) -> impl IntoElement {
        let side = self.size.side();
        let turn = if self.slow { Self::SLOW_TURN } else { Self::TURN };
        div().size(px(side)).flex_shrink_0().flex().items_center().justify_center().child(
            icons::symbol_side("loader", side * Self::FILL).with_animation(
                "spinner",
                Animation::new(std::time::Duration::from_secs_f32(turn)).repeat(),
                |icon, delta| icon.rotate(delta * 360.),
            ),
        )
    }
}

/// A word or two that says what something is: a state, a label, a name. With a `tone` it is in
/// that colour on a wash of it; without, it is bordered. With a `dot` the colour is the dot's and
/// the words stay plain.
#[derive(IntoElement)]
pub struct Chip {
    title: SharedString,
    icon: Option<SharedString>,
    dot: Option<Hsla>,
    tone: Option<Hsla>,
    monospaced: bool,
    surface: Surface,
    /// The row it lies on, as it is lit, which it stands a step above.
    row: Option<Layer>,
    /// Its words lose their middle when there is too little room, as a branch's name does.
    middle: bool,
    /// Its words can be selected and copied, as part of the window's selection.
    selectable: Option<ElementId>,
    /// It marks quietly, as a default does: its words muted on the accent's tint, with no line.
    muted: bool,
    /// Less tall, to sit on a line of text without making it taller.
    compact: bool,
    /// As tall as a compact one, with smaller words, for a label in a tight corner.
    small: bool,
    /// Its words further from its ends, for a chip that ends a tall row.
    wide: bool,
    /// The widest it gets, its words cut short past it.
    max_width: Option<f32>,
    /// The spinner in place of its symbol, while what it labels goes on.
    spinning: bool,
    /// It lies over a picture, which its wash would let through: it stands on the background's colour.
    over_picture: bool,
}

impl Chip {
    pub const HEIGHT: f32 = 20.;
    pub const COMPACT_HEIGHT: f32 = 18.;
    pub const SYMBOL: IconSize = IconSize::Xs;
    pub const TEXT_SIZE: TextSize = TextSize::Xs;
    /// The room Lucide leaves before what a symbol draws, taken back so it lines up with the padding.
    const SYMBOL_ROOM: f32 = 2.;

    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            dot: None,
            tone: None,
            monospaced: false,
            surface: Surface::Background,
            row: None,
            middle: false,
            selectable: None,
            muted: false,
            compact: false,
            small: false,
            wide: false,
            max_width: None,
            spinning: false,
            over_picture: false,
        }
    }

    /// A branch's name: in the code font, cut in its middle, and selectable.
    pub fn branch(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        let mut chip = Self::new(name).monospaced(true);
        chip.middle = true;
        chip.selectable = Some(id.into());
        chip
    }

    pub fn icon(mut self, symbol: impl Into<SharedString>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    pub fn spinning(mut self, spinning: bool) -> Self {
        self.spinning = spinning;
        self
    }

    pub fn dot(mut self, color: Hsla) -> Self {
        self.dot = Some(color);
        self
    }

    pub fn tone(mut self, color: Hsla) -> Self {
        self.tone = Some(color);
        self
    }

    pub fn monospaced(mut self, monospaced: bool) -> Self {
        self.monospaced = monospaced;
        self
    }

    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    pub fn wide(mut self, wide: bool) -> Self {
        self.wide = wide;
        self
    }

    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }

    pub fn over_picture(mut self, over_picture: bool) -> Self {
        self.over_picture = over_picture;
        self
    }

    /// The layer the chip lies on.
    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn row(mut self, row: Option<Layer>) -> Self {
        self.row = row;
        self
    }

    fn layer(&self) -> Layer {
        match self.row {
            Some(Layer::RowSelected | Layer::ControlLit | Layer::ControlLitOnSelected) => Layer::ControlLitOnSelected,
            Some(Layer::Row | Layer::Control | Layer::Chip) => Layer::ControlLit,
            Some(Layer::Box) | None => Layer::Control,
        }
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let foreground = match (self.muted, self.dot, self.tone) {
            (true, _, _) => c.muted_foreground,
            (false, Some(_), _) | (false, None, None) => c.foreground,
            (false, None, Some(tone)) => tone,
        };
        let background = match self.tone {
            Some(tone) => c.wash(tone, false),
            None if self.muted => c.accent_tint,
            None => self.surface.layer(self.layer(), c),
        };
        let background = if self.over_picture { c.background.blend(background) } else { background };
        let words: AnyElement = match self.selectable {
            Some(id) => crate::ui::rich_text::RichText::new(id, self.title).into_any_element(),
            None => self.title.into_any_element(),
        };
        div()
            .when(!self.middle, |chip| chip.flex_shrink_0())
            .when(self.middle, |chip| chip.min_w_0())
            .when_some(self.max_width, |chip, width| chip.max_w(px(width)))
            .h(px(if self.compact || self.small { Self::COMPACT_HEIGHT } else { Self::HEIGHT }))
            .px(px((if self.small { 6. } else { 7. }) + if self.wide { 2. } else { 0. }))
            .rounded_full()
            .bg(background)
            .when(self.tone.is_none() && !self.muted, |chip| chip.border_1().border_color(self.surface.border(c)))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(foreground)
            .when_some(self.dot, |chip, dot| chip.child(div().size(px(7.)).rounded_full().bg(dot).flex_shrink_0()))
            .when(self.spinning, |chip| chip.child(Spinner::new(Self::SYMBOL).render(cx)))
            .when_some(self.icon.filter(|_| !self.spinning), |chip, icon| {
                chip.child(div().ml(px(-Self::SYMBOL_ROOM)).child(icons::symbol(icon, Self::SYMBOL)))
            })
            .child(
                div()
                    .text_size(if self.small { TextSize::Xxs } else { Self::TEXT_SIZE })
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .when(self.max_width.is_some(), |text| text.min_w_0().truncate())
                    .when(self.middle, |text| text.min_w_0().overflow_hidden().text_ellipsis_middle())
                    .when(self.monospaced, |text| text.font_family(crate::theme::mono_font()))
                    .child(words),
            )
    }
}

/// On or off: the Mac's small switch, in the primary colour while it is on. Off, its track is
/// the emphasized foreground's wash, so it shows on every surface as the system's does.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    disabled: bool,
    on_change: Option<OnChange>,
    margin: Edges<f32>,
}

impl Switch {
    pub const HEIGHT: f32 = 18.;
    const WIDTH: f32 = 44.;
    const KNOB_WIDTH: f32 = 26.;
    const INSET: f32 = 2.;
    /// How long the knob takes to slide across, as the system's does.
    const SLIDE: std::time::Duration = std::time::Duration::from_millis(200);

    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self { id: id.into(), on, disabled: false, on_change: None, margin: Edges::default() }
    }

    /// Room around its track that takes its clicks, as `ActionButton::margin`.
    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.margin = margin;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let on = self.on;
        let disabled = self.disabled || crate::ui::inert(cx);
        let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "knob".into());
        let shown = motion::eased(id, if on { 1. } else { 0. }, Self::SLIDE, window, cx);
        let track = motion::mix(c.wash(c.emphasized_foreground, false), c.primary, shown);
        // The system's knob is a little grey while off in the dark.
        let off_knob = if c.dark { c.at(c.primary_foreground, Opacity::Lit) } else { c.primary_foreground };
        let knob = motion::mix(off_knob, c.primary_foreground, shown);
        let travel = Self::WIDTH - Self::KNOB_WIDTH - 2. * Self::INSET;
        let margin = self.margin;
        div()
            .id(self.id)
            .flex_shrink_0()
            .flex()
            .cursor_default()
            .pt(px(margin.top))
            .pl(px(margin.left))
            .pb(px(margin.bottom))
            .pr(px(margin.right))
            .when(disabled, |switch| switch.opacity(c.opacity(Opacity::Disabled)))
            .child(
                div().w(px(Self::WIDTH)).h(px(Self::HEIGHT)).rounded_full().bg(track).relative().child(
                    div()
                        .absolute()
                        .top(px(Self::INSET))
                        .left(px(Self::INSET + travel * shown))
                        .w(px(Self::KNOB_WIDTH))
                        .h(px(Self::HEIGHT - 2. * Self::INSET))
                        .rounded_full()
                        .bg(knob)
                        .shadow(c.shadow(crate::theme::ShadowSize::Sm, Opacity::Shadow)),
                ),
            )
            .when_some(self.on_change.filter(|_| !disabled), |switch, on_change| {
                switch.takes_press().on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_change(!on, window, cx)
                })
            })
    }
}

type OnHover = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

/// A short row of choices of which one is on, or several, in a track with the border around it. The choices
/// touch each other and the track's edge, so no click falls between them; their light is drawn
/// inset from their edges. The chosen one stands on the track in its own colour with a small
/// shadow; another lies on the track's accent while the pointer is over it, a press holds it or
/// the arrow keys are on it (`lit`).
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    /// Each choice's title, and the symbol it shows in place of it when it has one.
    options: Vec<(SharedString, Option<SharedString>)>,
    selected: Vec<usize>,
    size: ControlSize,
    fills: bool,
    /// It lies in a dropdown, as round as the dropdown's corners.
    compact: bool,
    lit: Option<usize>,
    disabled: bool,
    on_select: Option<OnSelect>,
    on_hover: Option<OnHover>,
}

impl Segmented {
    /// How far a choice's light stands from the track's border, and from the next one's.
    pub const INSET: f32 = 2.;
    pub const BORDER: f32 = 1.;
    /// How tall its track is around choices of this size.
    pub const fn height(size: ControlSize) -> f32 {
        size.height() + 2. * (Self::INSET + Self::BORDER)
    }
    /// The track of a compact one, whose choices' lights round to follow it.
    const COMPACT_RADIUS: f32 = Radius::MD;

    pub fn new(id: impl Into<ElementId>, options: Vec<SharedString>, selected: usize) -> Self {
        Self {
            id: id.into(),
            options: options.into_iter().map(|title| (title, None)).collect(),
            selected: vec![selected],
            size: ControlSize::Regular,
            fills: false,
            compact: false,
            lit: None,
            disabled: false,
            on_select: None,
            on_hover: None,
        }
    }

    /// Choices of which several can be on, `selected`; a click on one is for the caller to turn
    /// on or off.
    pub fn many(id: impl Into<ElementId>, options: Vec<SharedString>, selected: Vec<usize>) -> Self {
        Self { selected, ..Self::new(id, options, 0) }
    }

    /// Choices that are only their symbols, each named when the pointer rests on it.
    pub fn symbols(id: impl Into<ElementId>, options: Vec<(SharedString, SharedString)>, selected: usize) -> Self {
        let mut segmented = Self::new(id, Vec::new(), selected);
        segmented.options = options.into_iter().map(|(title, symbol)| (title, Some(symbol))).collect();
        segmented
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// The choices share the whole width they are given.
    pub fn fills(mut self, fills: bool) -> Self {
        self.fills = fills;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The choice the arrow keys are on.
    pub fn lit(mut self, lit: Option<usize>) -> Self {
        self.lit = lit;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Told when the pointer comes onto a choice and leaves it.
    pub fn on_hover(mut self, handler: impl Fn(usize, bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.disabled || crate::ui::inert(cx);
        let hovers: Vec<Entity<bool>> = (0..self.options.len())
            .map(|index| crate::ui::hover_state(&(self.id.clone(), format!("segment-{index}")).into(), window, cx))
            .collect();
        let lights: Vec<f32> = (0..self.options.len())
            .map(|index| {
                let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), format!("light-{index}").into());
                motion::eased(id, if self.selected.contains(&index) { 1. } else { 0. }, motion::QUICK, window, cx)
            })
            .collect();
        let c = colors(cx);
        let size = self.size;
        let count = self.options.len();
        let on_select = self.on_select.filter(|_| !disabled);
        let on_hover = self.on_hover;
        let half = Self::INSET / 2.;
        let (track_radius, radius) = match self.compact {
            true => (Self::COMPACT_RADIUS, Self::COMPACT_RADIUS - Self::INSET - Self::BORDER),
            false => (size.radius() + Self::INSET + Self::BORDER, size.radius()),
        };
        let group_of = |index: usize| SharedString::from(format!("segment-{:?}-{index}", self.id));
        div()
            .id(self.id.clone())
            .flex_shrink_0()
            .when(self.fills, |track| track.w_full())
            .flex()
            .items_center()
            .bg(c.segment)
            .border_1()
            .border_color(c.border)
            .rounded(px(track_radius))
            .cursor_default()
            .when(disabled, |track| track.opacity(c.opacity(Opacity::Disabled)))
            .children(self.options.into_iter().enumerate().map(|(index, (title, symbol))| {
                let selected = self.selected.contains(&index);
                let on_select = on_select.clone();
                let margin = crate::ui::edges(
                    Self::INSET,
                    if index == 0 { Self::INSET } else { half },
                    Self::INSET,
                    if index == count - 1 { Self::INSET } else { half },
                );
                let group = group_of(index);
                let up = !disabled && (*hovers[index].read(cx) || self.lit == Some(index));
                let light = lights[index];
                let place = |light: Div| {
                    light
                        .absolute()
                        .top(px(margin.top))
                        .left(px(margin.left))
                        .right(px(margin.right))
                        .bottom(px(margin.bottom))
                        .rounded(px(radius))
                };
                let accent = c.segment_accent;
                let lit = place(div()).id("light").when(!selected && !disabled, |lit| {
                    lit.when(self.lit == Some(index), |lit| lit.bg(accent))
                        .group_hover(group.clone(), move |lit| lit.bg(accent))
                        .group_active(group.clone(), move |lit| lit.bg(accent))
                });
                // The light of the one chosen fades from the last one chosen to it.
                let chosen = place(div())
                    .bg(c.segment_selected)
                    .shadow(c.shadow(crate::theme::ShadowSize::Sm, Opacity::Shadow))
                    .opacity(light);
                let text = match (disabled, up) {
                    (true, _) => c.muted_stronger_foreground,
                    (false, true) => c.foreground,
                    (false, false) => motion::mix(c.muted_foreground, c.foreground, light),
                };
                let hovered = hovers[index].clone();
                let on_hover = on_hover.clone();
                let named = symbol.is_some();
                let words = match symbol {
                    Some(symbol) => icons::symbol(symbol, size.symbol()).into_any_element(),
                    None => title.clone().into_any_element(),
                };
                div()
                    .id(("segment", index))
                    .group(group.clone())
                    .relative()
                    .when(self.fills, |segment| segment.flex_1())
                    .pt(px(margin.top))
                    .pb(px(margin.bottom))
                    .pl(px(margin.left))
                    .pr(px(margin.right))
                    .child(lit)
                    .when(light > 0., |segment| segment.child(chosen))
                    .on_hover(move |inside, window, cx| {
                        crate::ui::track_hover(&hovered)(inside, window, cx);
                        if let Some(on_hover) = &on_hover {
                            on_hover(index, *inside, window, cx);
                        }
                    })
                    .when(named, |segment| segment.tooltip(tooltip(title.clone())))
                    .child(
                        div()
                            .relative()
                            .h(px(size.height()))
                            .px(px(size.padding()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(size.text_size())
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .text_color(text)
                            .child(words),
                    )
                    .when_some(on_select, |segment, on_select| {
                        segment.takes_press().on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_select(index, window, cx)
                        })
                    })
            }))
    }
}

/// A card: a box of its own with its edge around it, like a group of settings, a table or a
/// note. What is inside lies on `Surface::Card`.
pub fn card(element: Div, radius: f32, cx: &App) -> Div {
    let c = colors(cx);
    element.bg(c.card).border_1().border_color(c.border_card).rounded(px(radius))
}

pub fn card_default(element: Div, cx: &App) -> Div {
    card(element, Radius::LG, cx)
}

/// The room between the cards of a stack.
pub const CARD_STACK_GAP: f32 = 3.;

/// One of a stack of cards: only the stack's outer corners are rounded.
pub fn stacked_card(element: Div, first: bool, last: bool, cx: &App) -> Div {
    card(element, 0., cx)
        .when(first, |card| card.rounded_t(px(Radius::LG)))
        .when(last, |card| card.rounded_b(px(Radius::LG)))
}

/// One row of a card that a list lays out a row at a time: the card's top edge on its first row,
/// its bottom edge on its last, and its sides on every one.
pub fn card_slice(element: Div, top: bool, bottom: bool, cx: &App) -> Div {
    let c = colors(cx);
    element
        .bg(c.card)
        .border_color(c.border_card)
        .border_l_1()
        .border_r_1()
        .when(top, |slice| slice.border_t_1().rounded_t(px(Radius::LG)))
        .when(bottom, |slice| slice.border_b_1().rounded_b(px(Radius::LG)))
}

/// How a field is set off from what it lies on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum InputVariant {
    /// A fill alone.
    #[default]
    Filled,
    /// No background or height of its own, for a field that lies on glass, with its symbol in the
    /// foreground.
    Bare,
}

/// The fill of a field: the input colour, or on a card, which is as dark as input, the card's
/// accent.
pub fn field_fill(surface: Surface, c: &Colors) -> Hsla {
    if surface == Surface::Card { surface.layer(Layer::Box, c) } else { c.input }
}

/// A line to type in, as tall as a button of its size, with a symbol before it when it has one
/// and a button that empties it when it is `clearable`, as Esc does while it has text. A
/// `secure` one shows dots for what is typed.
#[derive(IntoElement)]
pub struct InputField {
    state: Entity<component::input::InputState>,
    icon: Option<SharedString>,
    variant: InputVariant,
    size: ControlSize,
    clearable: bool,
    monospaced: bool,
    secure: bool,
    surface: Surface,
    /// What is typed is this large instead of the size's text, like a search that is what a
    /// panel is about.
    text_size: Option<TextSize>,
    stepper: Option<OnStep>,
    disabled: bool,
}

/// What a field's stepper does: a step up is 1, a step down -1.
type OnStep = Rc<dyn Fn(i32, &mut Window, &mut App)>;

impl InputField {
    pub fn new(state: &Entity<component::input::InputState>) -> Self {
        Self {
            state: state.clone(),
            icon: None,
            variant: InputVariant::Filled,
            size: ControlSize::Regular,
            clearable: false,
            monospaced: false,
            secure: false,
            surface: Surface::Background,
            text_size: None,
            stepper: None,
            disabled: false,
        }
    }

    /// Arrows at its end that step its value up and down, as the Up and Down keys do.
    pub fn stepper(mut self, on_step: impl Fn(i32, &mut Window, &mut App) + 'static) -> Self {
        self.stepper = Some(Rc::new(on_step));
        self
    }

    /// Shown faded, and nothing can be typed in it.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn text_size(mut self, text_size: TextSize) -> Self {
        self.text_size = Some(text_size);
        self
    }

    pub fn icon(mut self, symbol: impl Into<SharedString>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    pub fn variant(mut self, variant: InputVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    pub fn monospaced(mut self, monospaced: bool) -> Self {
        self.monospaced = monospaced;
        self
    }

    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }
}

impl RenderOnce for InputField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let size = self.size;
        let bare = self.variant == InputVariant::Bare;
        let fill = if bare { transparent_black() } else { field_fill(self.surface, c) };
        if self.state.read(cx).presentation().is_masked() != self.secure {
            let secure = self.secure;
            self.state.update(cx, |state, cx| state.set_masked(secure, window, cx));
        }
        let empty = self.state.read(cx).value().is_empty();
        let clears = self.clearable && !empty;
        let clear = self.state.clone();
        let escape = self.state.clone();
        let focus = self.state.read(cx).focus_handle(cx);
        let clear_size = if size == ControlSize::Regular { ControlSize::Inset } else { ControlSize::Small };
        let clear_inset = (size.height() - clear_size.height()) / 2.;
        div()
            .w_full()
            .when(!bare, |field| field.h(px(size.height())))
            .when(bare, |field| field.h_full())
            .px(px(size.padding() - 2.))
            .rounded(px(size.radius()))
            .bg(fill)
            .flex()
            .items_center()
            .gap(px(size.gap()))
            .when(self.disabled, |field| field.opacity(c.opacity(Opacity::Disabled)))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
            .when(clears, |field| {
                field.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    cx.stop_propagation();
                    escape.update(cx, |state, cx| clear_field(state, window, cx));
                })
            })
            .when_some(self.icon, |field, icon| {
                let tint = if bare { c.foreground } else { c.muted_stronger_foreground };
                field.child(div().text_color(tint).flex_shrink_0().child(icons::symbol(icon, size.small_symbol())))
            })
            .child(
                div().flex_1().min_w_0().child(
                    component::input::Input::new(&self.state)
                        .disabled(self.disabled)
                        .appearance(false)
                        .px_0()
                        .py_0()
                        .h(px(size.height() - 2.))
                        .text_size(self.text_size.unwrap_or(size.text_size()))
                        .when(self.monospaced, |input| input.font_family(crate::theme::mono_font())),
                ),
            )
            .when_some(self.stepper.clone(), |field, step| {
                let keys = step.clone();
                field
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        let by = match event.keystroke.key.as_str() {
                            "up" => 1,
                            "down" => -1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        keys(by, window, cx);
                    })
                    .child(stepper(self.state.entity_id(), size, self.surface, step, c))
            })
            .when(clears, |field| {
                field.child(
                    // It lies on the field's fill, so it lights a step above it.
                    ActionButton::icon("clear", "x", "Clear")
                        .size(clear_size)
                        .surface(self.surface)
                        .row((!bare).then_some(Layer::Control))
                        .margin(Edges {
                            top: 0.,
                            left: 0.,
                            bottom: 0.,
                            right: (clear_inset - size.padding() + 2.).max(0.),
                        })
                        .on_click(move |_, window, cx| {
                            clear.update(cx, |state, cx| clear_field(state, window, cx));
                        }),
                )
            })
    }
}

/// A field's two arrows, one over the other, in a control of their own at its end. Each half
/// takes the presses up to the other's, and lights a step above the control.
fn stepper(field: EntityId, size: ControlSize, surface: Surface, step: OnStep, c: &Colors) -> Div {
    let height = size.height() - 2. * STEPPER_INSET;
    let symbol = size.small_symbol();
    let inner = height - 2.;
    let half = |name: &'static str, symbol_name: &'static str, by: i32| {
        let step = step.clone();
        div()
            .id(ElementId::NamedInteger(name.into(), field.as_u64()))
            .h(px(inner / 2.))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(c.muted_stronger_foreground)
            .hover(|half| half.bg(surface.layer(Layer::ControlLitOnSelected, c)).text_color(c.foreground))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                step(by, window, cx);
            })
            .child(icons::symbol(symbol_name, symbol))
    };
    div()
        .flex_shrink_0()
        .w(px(symbol.side() + 2. * STEPPER_INSET))
        .h(px(height))
        .mr(px(STEPPER_INSET - size.padding() + 2.))
        .rounded(px(size.radius() - STEPPER_INSET))
        .overflow_hidden()
        .border_1()
        .border_color(c.border_overlay_button)
        // It lies on the field's fill, so it stands a step above a control.
        .bg(surface.layer(Layer::ControlLit, c))
        .flex()
        .flex_col()
        .child(half("stepper-up", "chevron-up", 1))
        .child(half("stepper-down", "chevron-down", -1))
}

/// How far a field's stepper stands from its top, bottom and end.
const STEPPER_INSET: f32 = 3.;

/// Empties the field, and says so as typing would.
fn clear_field(
    state: &mut component::input::InputState,
    window: &mut Window,
    cx: &mut Context<component::input::InputState>,
) {
    state.set_value("", window, cx);
    cx.emit(component::input::InputEvent::Change);
}

/// The state of a `TextArea`: `lines` tall while empty, growing with what is written up to
/// `max_lines`, past which it scrolls.
pub fn text_area_state(
    placeholder: impl Into<SharedString>,
    lines: usize,
    max_lines: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<component::input::TextareaState> {
    let placeholder = placeholder.into();
    cx.new(|cx| {
        component::input::TextareaState::new(window, cx).placeholder(placeholder).auto_grow(lines, max_lines.max(lines))
    })
}

/// A box to write more than a line in, in a field's frame. One that `fills` is as tall as there
/// is room instead. Return is a line break.
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<component::input::TextareaState>,
    size: ControlSize,
    monospaced: bool,
    fills: bool,
    surface: Surface,
    read_only: bool,
}

impl TextArea {
    pub fn new(state: &Entity<component::input::TextareaState>) -> Self {
        Self {
            state: state.clone(),
            size: ControlSize::Regular,
            monospaced: false,
            fills: false,
            surface: Surface::Background,
            read_only: false,
        }
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// It keeps its look and can be selected and copied, but takes no changes.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn monospaced(mut self, monospaced: bool) -> Self {
        self.monospaced = monospaced;
        self
    }

    pub fn fills(mut self, fills: bool) -> Self {
        self.fills = fills;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let size = self.size;
        div()
            .w_full()
            .when(self.fills, |area| area.h_full())
            .px(px(size.padding() - 2.))
            .py(px((size.padding() - 4.).max(0.)))
            .rounded(px(size.radius()))
            .bg(field_fill(self.surface, c))
            .cursor_text()
            .child(
                component::input::Textarea::new(&self.state)
                    .appearance(false)
                    .readonly(self.read_only)
                    .when(self.fills, |area| area.h(relative(1.)))
                    .text_size(size.text_size())
                    .when(self.monospaced, |area| area.font_family(crate::theme::mono_font())),
            )
    }
}
