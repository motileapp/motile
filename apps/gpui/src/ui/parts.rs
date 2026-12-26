//! The smaller components of the Mac app's `Views/UI`: key caps, the button that copies, a
//! command to run, the mark of a picked row, a scroll that fades its hidden edges, and a menu of
//! things to turn on and off that stays open while they are picked.

#![allow(dead_code, reason = "a component offers what the Mac app's does, whether a view uses it yet or not")]

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::limits::Tone;

use crate::theme::{Colors, ControlSize, IconSize, Layer, Opacity, Radius, ShadowSize, Surface, TextSize, colors};
use crate::ui::control::{ActionButton, Variant, dotted};
use crate::ui::dropdown::Floating;
use crate::ui::dropdown_list as list;
use crate::ui::menu::Anchor;
use crate::ui::navigator::{NavKey, NavMode, NavOutcome, Navigator, nav_items};
use crate::ui::{edges, icons, motion};

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the gateway's symbol after a name says: nothing, that it runs through the gateway, or
/// that it is pinned to one of the gateway's accounts too, which a pin after the symbol says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GatewayMark {
    #[default]
    Hidden,
    Gateway,
    Pinned,
}

impl GatewayMark {
    pub fn of(gateway: bool, pinned: bool) -> Self {
        match (gateway, pinned) {
            (false, _) => Self::Hidden,
            (true, false) => Self::Gateway,
            (true, true) => Self::Pinned,
        }
    }

    pub fn shown(self) -> bool {
        self != Self::Hidden
    }

    /// How wide its symbols of `size` are, without the gap before them.
    fn width(self, size: IconSize) -> f32 {
        match self {
            Self::Hidden => 0.,
            Self::Gateway => size.side(),
            Self::Pinned => size.side() * 2. + PIN_GAP,
        }
    }
}

/// The room between the gateway's symbol and the pin after it.
const PIN_GAP: f32 = 2.;

/// The gateway's symbol beside words of `font_size`, as the Mac app sizes it.
pub fn gateway_mark_size(font_size: TextSize) -> IconSize {
    match font_size.points() {
        size if size <= 12.5 => IconSize::Xxs,
        size if size <= 15. => IconSize::Xs,
        _ => IconSize::Sm,
    }
}

/// The gateway's symbol beside `icon`, an icon of the same line: a step smaller.
fn gateway_mark_beside(icon: IconSize) -> IconSize {
    match icon {
        IconSize::Xxs | IconSize::Xs => IconSize::Xxs,
        IconSize::Sm => IconSize::Xs,
        IconSize::Md => IconSize::Sm,
        IconSize::Lg => IconSize::Md,
        IconSize::Xl => IconSize::Lg,
        IconSize::Xxl => IconSize::Xl,
        IconSize::Display => IconSize::Xxl,
        IconSize::Hero => IconSize::Display,
    }
}

/// How much wider the gateway's mark makes words of `font_size`: its gap, and itself.
pub fn gateway_mark_width(font_size: TextSize, mark: GatewayMark) -> f32 {
    marked_width(font_size, gateway_mark_size(font_size), mark)
}

/// How much wider the gateway's mark beside an icon of `size` makes words of `font_size`.
pub fn gateway_mark_width_as(font_size: TextSize, size: IconSize, mark: GatewayMark) -> f32 {
    marked_width(font_size, gateway_mark_beside(size), mark)
}

fn marked_width(font_size: TextSize, size: IconSize, mark: GatewayMark) -> f32 {
    if !mark.shown() {
        return 0.;
    }
    gateway_gap(font_size) + mark.width(size)
}

/// A space of DM Sans, and a point more.
fn gateway_gap(font_size: TextSize) -> f32 {
    font_size.points() * 0.266 + 1.
}

/// The gateway's symbol after words of `font_size`, and the pin after it where `mark` is pinned,
/// centred on their capitals, which DM Sans centres in the line.
fn gateway_mark(font_size: TextSize, size: IconSize, mark: GatewayMark, spaced: bool) -> Div {
    div()
        .flex_none()
        .when(spaced, |shown| shown.ml(px(gateway_gap(font_size))))
        .flex()
        .items_center()
        .gap(px(PIN_GAP))
        .child(icons::symbol("waypoints", size))
        .when(mark == GatewayMark::Pinned, |shown| shown.child(icons::symbol("pin", size)))
}

/// The words with the gateway's mark after them where what they name runs through the gateway,
/// cut at their end before the mark is.
pub fn proxied(words: impl IntoElement, mark: GatewayMark, font_size: TextSize) -> Div {
    marked(words, mark, font_size, gateway_mark_size(font_size))
}

/// The gateway's mark after words that wrap, a step smaller than `size`, an icon beside them.
pub fn gateway_mark_after(mark: GatewayMark, font_size: TextSize, size: IconSize) -> Div {
    gateway_mark(font_size, gateway_mark_beside(size), mark, true)
}

/// `proxied`, with the mark a step smaller than `size`, an icon beside it.
pub fn proxied_as(words: impl IntoElement, mark: GatewayMark, font_size: TextSize, size: IconSize) -> Div {
    marked(words, mark, font_size, gateway_mark_beside(size))
}

fn marked(words: impl IntoElement, mark: GatewayMark, font_size: TextSize, size: IconSize) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(words))
        .when(mark.shown(), |line| line.child(gateway_mark(font_size, size, mark, true)))
}

/// "Opus 5.5 · Work" with its dots muted, and the gateway's mark after the name, ahead of the
/// account, where it runs through the gateway, a step smaller than `size`, an icon beside it: what
/// follows the name is cut at its end first.
pub fn proxied_dotted(text: String, mark: GatewayMark, font_size: TextSize, size: IconSize, c: &Colors) -> Div {
    let Some((name, rest)) = text.split_once(" · ").filter(|_| mark.shown()) else {
        return proxied_as(dotted(text, c), mark, font_size, size);
    };
    div()
        .min_w_0()
        .flex()
        .items_center()
        .child(div().flex_none().whitespace_nowrap().child(name.to_string()))
        .child(gateway_mark(font_size, gateway_mark_beside(size), mark, true))
        .child(
            div()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(dotted(format!(" · {rest}"), c)),
        )
}

/// What something runs on, "Opus 5.5 · Work", with the gateway's mark after the model where it
/// runs through the gateway, then `rest` after a dot: one line of `font_size`, cut at its end.
pub fn proxied_line(runs_on: &str, mark: GatewayMark, rest: &str, font_size: TextSize) -> Div {
    if !mark.shown() {
        let words = [runs_on, rest].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        return div().min_w_0().text_size(font_size).truncate().child(words);
    }
    let (name, account) = runs_on.split_once(" · ").unwrap_or((runs_on, ""));
    let rest = [account, rest].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    div()
        .min_w_0()
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(font_size)
        .when(!name.is_empty(), |line| line.child(div().flex_none().whitespace_nowrap().child(name.to_string())))
        .child(gateway_mark(font_size, gateway_mark_size(font_size), mark, !name.is_empty()))
        .when(!rest.is_empty(), |line| line.child(div().min_w_0().truncate().child(format!(" · {rest}"))))
}

/// Keys to press, each on a cap of its own, or all on one when `joined`.
#[derive(IntoElement)]
pub struct KeyCaps {
    caps: Vec<SharedString>,
    joined: bool,
}

impl KeyCaps {
    pub const HEIGHT: f32 = 20.;

    pub fn new(caps: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        Self { caps: caps.into_iter().map(Into::into).collect(), joined: false }
    }

    pub fn joined(mut self, joined: bool) -> Self {
        self.joined = joined;
        self
    }
}

impl RenderOnce for KeyCaps {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill = colors(cx).accent_tint;
        let shown = if self.joined {
            vec![SharedString::from(crate::store::shortcuts::join_caps(&self.caps, std::env::consts::OS))]
        } else {
            self.caps
        };
        div().flex_shrink_0().flex().items_center().gap(px(5.)).children(shown.into_iter().map(move |cap| {
            div()
                .h(px(Self::HEIGHT))
                .min_w(px(22.))
                .px(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Radius::XS))
                .bg(fill)
                .text_size(TextSize::Xs)
                .font_family(crate::theme::mono_font())
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .child(cap)
        }))
    }
}

/// How long the button that copies shows its check mark.
const COPIED_FOR: Duration = Duration::from_millis(1200);

/// When a button that copies last copied, and how many copies it had seen then.
struct Copied {
    at: Option<Instant>,
    copies: usize,
}

/// The button that copies. It shows a check mark for a moment once it has, also when `copies`
/// goes up because something else, like a shortcut, copied.
#[derive(IntoElement)]
pub struct CopyButton {
    id: ElementId,
    help: SharedString,
    variant: Variant,
    size: ControlSize,
    symbol_size: Option<IconSize>,
    round: bool,
    copies: usize,
    surface: Surface,
    row: Option<Layer>,
    disabled: bool,
    margin: Edges<f32>,
    copy: Run,
}

impl CopyButton {
    pub fn new(
        id: impl Into<ElementId>,
        help: impl Into<SharedString>,
        copy: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            help: help.into(),
            variant: Variant::Ghost,
            size: ControlSize::Regular,
            symbol_size: None,
            round: false,
            copies: 0,
            surface: Surface::Background,
            row: None,
            disabled: false,
            margin: Edges::default(),
            copy: Rc::new(copy),
        }
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn symbol_size(mut self, size: IconSize) -> Self {
        self.symbol_size = Some(size);
        self
    }

    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self
    }

    /// How many times something else has copied what the button copies.
    pub fn copies(mut self, copies: usize) -> Self {
        self.copies = copies;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn row(mut self, row: Option<Layer>) -> Self {
        self.row = row;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.margin = margin;
        self
    }
}

/// Draws the window again once a copy's check mark is to go.
fn refresh_after_copy(window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            cx.update(|window, _| window.refresh()).ok();
        })
        .detach();
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let copies = self.copies;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Copied { at: None, copies });
        if state.read(cx).copies != copies {
            state.update(cx, |copied, _| *copied = Copied { at: Some(Instant::now()), copies });
            refresh_after_copy(window, cx);
        }
        let copied = state.read(cx).at.is_some_and(|at| at.elapsed() < COPIED_FOR);
        let copy = self.copy;
        let mut button = ActionButton::icon(self.id, if copied { "check" } else { "copy" }, self.help)
            .variant(self.variant)
            .size(self.size)
            .round(self.round)
            .surface(self.surface)
            .row(self.row)
            .disabled(self.disabled)
            .margin(self.margin)
            .on_click(move |_, window, cx| {
                copy(window, cx);
                state.update(cx, |copied, _| copied.at = Some(Instant::now()));
                refresh_after_copy(window, cx);
            });
        if let Some(size) = self.symbol_size {
            button = button.symbol_size(size);
        }
        button
    }
}

/// A command to run in a terminal, in the theme's code colours, with the button that copies it.
/// Without a command yet it says what it waits for. A link is shown on one line, cut short, with
/// the button that opens it.
#[derive(IntoElement)]
pub struct CommandBox {
    id: ElementId,
    command: Option<SharedString>,
    /// What `Colors::syntax` colours each stretch: its start, its length and the colour, in
    /// threes, counted in UTF-16 as the core counts them.
    spans: Vec<u32>,
    placeholder: SharedString,
    surface: Surface,
    link: Option<SharedString>,
}

/// The room between a command box's buttons' lights, which their presses share.
const BUTTON_GAP: f32 = 4.;

impl CommandBox {
    const TEXT_SIZE: TextSize = TextSize::Xs;
    const LINE_HEIGHT: f32 = 18.;

    pub fn new(id: impl Into<ElementId>, command: Option<impl Into<SharedString>>) -> Self {
        Self {
            id: id.into(),
            command: command.map(Into::into),
            spans: Vec::new(),
            placeholder: "Preparing the command…".into(),
            surface: Surface::Background,
            link: None,
        }
    }

    pub fn link(mut self, link: impl Into<SharedString>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn spans(mut self, spans: Vec<u32>) -> Self {
        self.spans = spans;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    /// The command in its colours. It wraps between any two characters, as CSS's `break-all`
    /// does, so a zero-width space follows each one; the copy takes the command as it is.
    fn highlighted(command: &str, spans: &[u32], palette: &[Hsla; 16]) -> StyledText {
        let units = command.encode_utf16().count();
        let mut colours = vec![0u32; units];
        for span in spans.as_chunks::<3>().0 {
            let (start, end) = (span[0] as usize, (span[0] + span[1]) as usize);
            let Some(stretch) = colours.get_mut(start..end) else { continue };
            stretch.fill(span[2]);
        }
        let mut text = String::with_capacity(command.len() * 4);
        let mut runs = Vec::new();
        let mut offset = 0;
        for character in command.chars() {
            let start = text.len();
            text.push(character);
            text.push('\u{200B}');
            let colour = palette.get(colours[offset] as usize).copied().unwrap_or(palette[0]);
            runs.push((start..text.len(), HighlightStyle { color: Some(colour), ..Default::default() }));
            offset += character.len_utf16();
        }
        StyledText::new(text).with_highlights(runs)
    }
}

impl RenderOnce for CommandBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let inside = self.surface.in_box();
        let inset = ((ControlSize::Regular.height() - Self::LINE_HEIGHT) / 2.).round();
        let text = match (&self.command, &self.link) {
            (Some(command), Some(_)) => {
                div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(command.clone()).into_any_element()
            }
            (Some(command), None) => Self::highlighted(command, &self.spans, &c.syntax).into_any_element(),
            (None, _) => div().text_color(c.muted_stronger_foreground).child(self.placeholder).into_any_element(),
        };
        let noun = if self.link.is_some() { "link" } else { "command" };
        let open = self.link.clone().map(|link| {
            ActionButton::new(SharedString::from(format!("open-{:?}", self.id)), "Open")
                .symbol("square-arrow-out-up-right")
                .ghost()
                .surface(inside)
                .margin(edges(0., 0., 0., BUTTON_GAP / 2.))
                .on_click(move |_, _, cx| cx.open_url(&link))
        });
        let copied = self.command.clone();
        div()
            .id(self.id.clone())
            .w_full()
            .p(px(4.))
            .flex()
            .items_start()
            .gap(px(8.))
            .rounded(px(Radius::LG))
            .bg(self.surface.layer(Layer::Box, c))
            .border_1()
            .border_color(self.surface.border(c))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(inset))
                    .pl(px(inset + 2.))
                    .font_family(crate::theme::mono_font())
                    .text_size(Self::TEXT_SIZE)
                    .line_height(px(Self::LINE_HEIGHT))
                    .text_color(c.foreground)
                    .child(text),
            )
            .child(
                div().flex().children(open).child(
                    CopyButton::new(
                        SharedString::from(format!("copy-{:?}", self.id)),
                        format!("Copy the {noun}"),
                        move |_, cx| {
                            let Some(command) = &copied else { return };
                            cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
                        },
                    )
                    .surface(inside)
                    .margin(edges(0., if self.link.is_some() { BUTTON_GAP / 2. } else { 0. }, 0., 0.))
                    .disabled(self.command.is_none()),
                ),
            )
    }
}

/// Whether a row of a list is picked: a radio's ring where one of the list is picked, a box where
/// any are, filled in the primary colour once it is.
#[derive(IntoElement)]
pub struct PickMark {
    id: ElementId,
    picked: bool,
    multiple: bool,
}

impl PickMark {
    pub const SIZE: f32 = 16.;

    pub fn new(id: impl Into<ElementId>, picked: bool, multiple: bool) -> Self {
        Self { id: id.into(), picked, multiple }
    }
}

impl RenderOnce for PickMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let filled = motion::eased(self.id, if self.picked { 1. } else { 0. }, motion::QUICK, window, cx);
        let c = colors(cx);
        let stroke = motion::mix(c.muted_strongest_foreground, c.primary, filled);
        div()
            .size(px(Self::SIZE))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .border(px(1.5))
            .border_color(stroke)
            .bg(c.primary.opacity(filled))
            .when(self.multiple, |mark| mark.rounded(px(Radius::XS)))
            .when(!self.multiple, |mark| mark.rounded_full())
            .when(filled > 0. && self.multiple, |mark| {
                mark.child(
                    div().opacity(filled).child(icons::symbol("check", IconSize::Xs).text_color(c.primary_foreground)),
                )
            })
            .when(filled > 0. && !self.multiple, |mark| {
                mark.child(div().size(px(Self::SIZE * 0.375)).rounded_full().bg(c.primary_foreground).opacity(filled))
            })
    }
}

/// How far a scroll fades out at an edge with more behind it.
pub const EDGE_FADE: f32 = 24.;

/// The fade over a scroll's edge, `length` tall, by how much of its content is hidden past it, up
/// to `length`, into the colour of what it lies on.
pub fn edge_fade(top: bool, hidden: f32, length: f32, color: Hsla) -> Div {
    let shown = color.opacity((hidden / length).clamp(0., 1.));
    let (from, to) = if top { (shown, color.opacity(0.)) } else { (color.opacity(0.), shown) };
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(length))
        .when(top, |fade| fade.top_0())
        .when(!top, |fade| fade.bottom_0())
        .bg(linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.)))
}

/// `edge_fade` over a sideways scroll's leading or trailing side.
pub fn side_fade(leading: bool, hidden: f32, length: f32, color: Hsla) -> Div {
    let shown = color.opacity((hidden / length).clamp(0., 1.));
    let (from, to) = if leading { (shown, color.opacity(0.)) } else { (color.opacity(0.), shown) };
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(length))
        .when(leading, |fade| fade.left_0())
        .when(!leading, |fade| fade.right_0())
        .bg(linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)))
}

/// How much of a scroll's content its handle hides above it and below it.
pub fn hidden_edges(handle: &ScrollHandle) -> (Pixels, Pixels) {
    let above = (-handle.offset().y).max(px(0.));
    (above, (handle.max_offset().y - above).max(px(0.)))
}

/// How much of a list hides above what it shows and below it, as far as it has laid out: rows
/// above that it never did count as one fade.
pub fn hidden_list_edges(list: &ListState) -> (Pixels, Pixels) {
    let least = if list.logical_scroll_top().item_ix > 0 { px(EDGE_FADE) } else { px(0.) };
    let above = (-list.scroll_px_offset_for_scrollbar().y).max(least);
    (above, (list.max_offset_for_scrollbar().y - above).max(px(0.)))
}

/// How much of a sideways scroll's content its handle hides before it and after it.
pub fn hidden_sides(handle: &ScrollHandle) -> (Pixels, Pixels) {
    let before = (-handle.offset().x).max(px(0.));
    (before, (handle.max_offset().x - before).max(px(0.)))
}

/// Lays an `edge_fade` over each edge of `scroll` that hides some of its content, into `fill`,
/// and draws them again as it scrolls. `scroll` is what holds the scroll, positioned.
pub fn with_edge_fades(scroll: Div, hidden: (Pixels, Pixels), fill: Hsla) -> Div {
    with_edge_fades_of(scroll.on_scroll_wheel(|_, window, _| window.refresh()), hidden, EDGE_FADE, fill)
}

/// `with_edge_fades` for a scroll that goes sideways.
pub fn with_side_fades(scroll: Div, (before, after): (Pixels, Pixels), fill: Hsla) -> Div {
    scroll
        .on_scroll_wheel(|_, window, _| window.refresh())
        .when(before > px(0.), |scroll| scroll.child(side_fade(true, f32::from(before), EDGE_FADE, fill)))
        .when(after > px(0.), |scroll| scroll.child(side_fade(false, f32::from(after), EDGE_FADE, fill)))
}

fn with_edge_fades_of(scroll: Div, (above, below): (Pixels, Pixels), length: f32, fill: Hsla) -> Div {
    scroll
        .when(above > px(0.), |scroll| scroll.child(edge_fade(true, f32::from(above), length, fill)))
        .when(below > px(0.), |scroll| scroll.child(edge_fade(false, f32::from(below), length, fill)))
}

/// Content as tall as it is up to `max_height`, past which it scrolls, fading out at an edge
/// with more behind it. `padding` insets the content inside the scrolling edges, and the fade
/// stays within it. A mouse wheel over it scrolls it alone, never what it lies in; a trackpad's
/// goes on to that at an end.
#[derive(IntoElement)]
pub struct FadingScroll {
    id: ElementId,
    max_height: f32,
    padding: f32,
    starts_at_end: bool,
    end_on: Option<u64>,
    fill: Option<Hsla>,
    shrinks: bool,
    children: Vec<AnyElement>,
}

impl FadingScroll {
    pub fn new(id: impl Into<ElementId>, max_height: f32) -> Self {
        Self {
            id: id.into(),
            max_height,
            padding: 0.,
            starts_at_end: false,
            end_on: None,
            fill: None,
            shrinks: false,
            children: Vec::new(),
        }
    }

    /// In a column with less room than `max_height`, it takes only what is left and scrolls, as
    /// a dropdown cut to its side of the button does.
    pub fn shrinks(mut self) -> Self {
        self.shrinks = true;
        self
    }

    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// It starts scrolled to its end.
    pub fn starts_at_end(mut self, starts_at_end: bool) -> Self {
        self.starts_at_end = starts_at_end;
        self
    }

    /// It scrolls to its end whenever `key` changes, as the answer written into a question's last
    /// row does.
    pub fn end_on(mut self, key: impl std::hash::Hash) -> Self {
        let mut hasher = std::hash::DefaultHasher::new();
        key.hash(&mut hasher);
        self.end_on = Some(std::hash::Hasher::finish(&hasher));
        self
    }

    /// The colour of what it lies on, which its edges fade into: the background unless it is
    /// given one.
    pub fn fill(mut self, fill: Hsla) -> Self {
        self.fill = Some(fill);
        self
    }
}

impl ParentElement for FadingScroll {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FadingScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (starts_at_end, end_on) = (self.starts_at_end, self.end_on);
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| (ScrollHandle::new(), starts_at_end, end_on));
        let (handle, unscrolled, shown_end_on) = state.read(cx).clone();
        if unscrolled || end_on != shown_end_on {
            state.update(cx, |state, _| (state.1, state.2) = (false, end_on));
            handle.scroll_to_bottom();
        }
        let fill = self.fill.unwrap_or(colors(cx).background);
        let (above, below) = hidden_edges(&handle);
        let length = if self.padding > 0. { self.padding } else { EDGE_FADE };
        let faded = move |(above, below): (Pixels, Pixels)| (above.min(px(length)), below.min(px(length)));
        let scrolled = handle.clone();
        let scroll = div()
            .relative()
            .w_full()
            .max_h(px(self.max_height))
            .when(self.shrinks, |scroll| scroll.min_h_0())
            .flex()
            .flex_col()
            .on_scroll_wheel(move |event, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height()).y;
                let at_end = if delta > px(0.) { above <= px(0.) } else { below <= px(0.) };
                let scrolls = above + below > px(0.);
                if scrolls && delta != px(0.) && (!event.delta.precise() || !at_end) {
                    cx.stop_propagation();
                }
                if faded(hidden_edges(&scrolled)) != faded((above, below)) {
                    window.refresh();
                }
            })
            .child(
                div()
                    .id(self.id)
                    .w_full()
                    .max_h(px(self.max_height))
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .p(px(self.padding))
                    .children(self.children),
            );
        with_edge_fades_of(scroll, (above, below), length, fill)
    }
}

/// The colour of a tone of the limits, which a meter or a chart's bar is drawn in.
pub fn tone_color(tone: Tone, c: &Colors) -> Hsla {
    match tone {
        Tone::Success => c.success,
        Tone::Pending => c.pending,
        Tone::Warning => c.warning,
    }
}

/// A thin pill on a popover, filled as far as something was used, in its tone: the Mac's
/// `LimitPill`.
pub fn limit_pill(used_percent: f64, tone: Tone, cx: &App) -> Div {
    let c = colors(cx);
    div().h(px(3.)).rounded_full().overflow_hidden().bg(Surface::Popover.layer(Layer::Control, c)).child(
        div().h_full().w(relative((used_percent / 100.).clamp(0., 1.) as f32)).rounded_full().bg(tone_color(tone, c)),
    )
}

/// The size of a button inside a `button_pill`.
pub const PILL_BUTTON: ControlSize = ControlSize::Regular;
/// How far inside a pill's button its light stands, which with `pill_button_margin` leaves 3 points
/// around it.
pub const PILL_LIGHT_INSET: f32 = 1.;

/// The room of a button inside a `button_pill` around its light: out to the pill's edges. Toward a
/// neighbour it has none, so that the two touch.
pub fn pill_button_margin(first: bool, last: bool) -> Edges<f32> {
    let room = (ControlSize::Large.height() - PILL_BUTTON.height()) / 2.;
    crate::ui::edges(room, if first { room } else { 0. }, room, if last { room } else { 0. })
}

/// Buttons over a picture held in one overlay pill, as tall as a large overlay button: the Mac's
/// `ButtonPill`. Each is an `OverlayGhost` button of `PILL_BUTTON` with `pill_button_margin` as its
/// own room, so that it lights inside the pill and leaves no gap to miss.
pub fn button_pill(cx: &App) -> Div {
    let c = colors(cx);
    let edge = div().absolute().inset_0().rounded_full().border_1().border_color(c.border_overlay_button);
    div()
        .relative()
        .flex()
        .items_center()
        .h(px(ControlSize::Large.height()))
        .rounded_full()
        .bg(c.overlay_button)
        .child(edge)
}

/// How far a download has come, in a thin track.
pub fn progress_bar(fraction: f64, surface: Surface, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .w_full()
        .h(px(4.))
        .rounded(px(Radius::XS))
        .bg(surface.layer(crate::theme::Layer::Control, c))
        .child(div().h_full().w(relative(fraction.clamp(0., 1.) as f32)).rounded(px(Radius::XS)).bg(c.muted_foreground))
}

/// The look of what drops from a button or lies over the window: the popover's colour, a line
/// around it and a faint shadow under it. What is inside lies on `Surface::Popover`. Its corners are
/// concentric with the lights of a dropdown's rows, `list::PADDING` in from them.
pub fn dropdown_card(element: Div, cx: &App) -> Div {
    popover_card(element, list::RADIUS, cx)
}

/// A card of what something is, as `InfoCard.swift`: its icon beside its title and subtitle, then
/// the `info_section`s its caller adds, each under a full line.
pub fn info_card(title: impl Into<SharedString>, subtitle: Option<String>, icon: Option<AnyElement>, cx: &App) -> Div {
    let c = colors(cx);
    let names = div()
        .flex_1()
        .min_w_0()
        .min_h(px(INFO_LINE))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .text_balance()
                .child(title.into()),
        )
        .when_some(subtitle, |names, subtitle| {
            names.child(
                div()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .text_balance()
                    .line_clamp(2)
                    .child(subtitle),
            )
        });
    let header = div()
        .flex_none()
        .px(px(12.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .when_some(icon, |header, icon| header.child(div().flex_none().child(icon)))
        .child(names);
    dropdown_card(div(), cx).min_w(px(INFO_CARD_MIN_WIDTH)).flex().flex_col().child(header)
}

/// A part of an `info_card`, under a full line: its lines, 10 apart.
pub fn info_section(lines: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> Div {
    div()
        .child(crate::ui::divider_on(Surface::Popover, cx))
        .child(div().px(px(INFO_SIDE)).py(px(INFO_END)).child(info_lines(lines)))
}

/// An `info_section` whose lines scroll in a card at most `room` tall, fading at the hidden ends.
pub fn scrolling_info_section(
    id: impl Into<ElementId>,
    lines: impl IntoIterator<Item = impl IntoElement>,
    room: Pixels,
    cx: &App,
) -> Div {
    let scroll = FadingScroll::new(id, f32::from(room)).shrinks().padding(INFO_END).fill(colors(cx).popover);
    div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(crate::ui::divider_on(Surface::Popover, cx))
        .child(scroll.child(div().px(px(INFO_SIDE - INFO_END)).child(info_lines(lines))))
}

/// A section's room at its sides, and above and below its lines.
const INFO_SIDE: f32 = 12.;
const INFO_END: f32 = 10.;

fn info_lines(lines: impl IntoIterator<Item = impl IntoElement>) -> Div {
    div().min_h(px(INFO_LINE)).flex().flex_col().justify_center().gap(px(10.)).children(lines)
}

/// A line of an `info_card`: its icon, level with its first line, and its words, cut at their end
/// unless it `wraps`.
pub fn info_line(text: impl Into<SharedString>, icon: impl IntoElement, wraps: bool, cx: &App) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(8.))
        .text_size(TextSize::Xs)
        .line_height(px(INFO_LINE))
        .text_color(colors(cx).muted_foreground)
        .child(div().flex_none().h(px(INFO_LINE)).flex().items_center().child(icon))
        .child(div().min_w_0().when(!wraps, |text| text.truncate()).child(text.into()))
}

/// The height of an `info_line`'s first line, and of an `info_card`'s title and its sections of one
/// line at the least, so that they are alike.
const INFO_LINE: f32 = 16.;
/// The narrowest an `info_card` is; `INFO_CARD_MAX_WIDTH` the widest one without a width of its own.
const INFO_CARD_MIN_WIDTH: f32 = 160.;
pub const INFO_CARD_MAX_WIDTH: f32 = 320.;

/// `dropdown_card` with corners of `radius`, as a chart's tooltip has.
pub fn popover_card(element: Div, radius: f32, cx: &App) -> Div {
    let c = colors(cx);
    element
        .bg(c.popover)
        .rounded(px(radius))
        .border_1()
        .border_color(c.border_popover)
        .shadow(c.shadow(ShadowSize::Md, Opacity::Shadow))
}

/// Where the trigger of a popover was last painted, in the window.
pub type TriggerBounds = Entity<Option<Bounds<Pixels>>>;

/// Keeps `bounds` up to date with the frame of the element it is a child of.
pub fn tracks_bounds(bounds: TriggerBounds) -> impl IntoElement {
    canvas(move |frame, _, cx| bounds.update(cx, |bounds, _| *bounds = Some(frame)), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

/// Motile's popover panel, at most `width` wide, padded 12 and 14, its children 8 apart. A press
/// outside it, Esc while it has `focus`, or a scroll outside it calls `close`.
pub fn popover_panel(id: ElementId, width: f32, focus: &FocusHandle, close: Run, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let (escapes, scrolls) = (close.clone(), close.clone());
    let closes_on_scroll = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (scrolls, sent) = (scrolls.clone(), std::cell::Cell::new(false));
            window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || bounds.contains(&event.position) || sent.replace(true) {
                    return;
                }
                scrolls(window, cx);
            });
        },
    )
    .absolute()
    .inset_0();
    popover_card(
        div().py(px(12.)).px(px(14.)).max_w(px(width)).flex().flex_col().gap(px(8.)).text_color(c.foreground),
        Radius::LG,
        cx,
    )
    .id(id)
    .role(Role::Dialog)
    .occlude()
    .child(closes_on_scroll)
    .track_focus(focus)
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.key == "escape" {
            cx.stop_propagation();
            escapes(window, cx);
        }
    })
    .on_mouse_down_out(move |_, window, cx| close(window, cx))
}

/// A popover's panel by its trigger, a child of it: 8 under it with their leading edges together,
/// or 8 over it when fewer than 220 are left under it and more than 240 over it, kept 12 inside
/// the window. One `in_transcript` lines up with the trigger's edge that keeps more of it in the
/// column.
pub fn anchored_popover(trigger: TriggerBounds, in_transcript: bool, panel: impl IntoElement, window: &Window) -> Div {
    let placed = Floating::popover(trigger, window).when(in_transcript, Floating::in_transcript).child(panel);
    div().absolute().left_0().top_full().child(deferred(placed).with_priority(1))
}

/// One of the things a `CheckMenu` turns on and off.
pub struct Check {
    pub title: SharedString,
    pub checked: bool,
    pub toggle: Run,
}

impl Check {
    pub fn new(
        title: impl Into<SharedString>,
        checked: bool,
        toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { title: title.into(), checked, toggle: Rc::new(toggle) }
    }
}

/// A menu of things to turn on and off. It stays open while they are picked, and closes on Esc
/// or a click anywhere else.
#[derive(IntoElement)]
pub struct CheckMenu {
    id: ElementId,
    title: SharedString,
    icon: Option<SharedString>,
    help: SharedString,
    variant: Variant,
    size: ControlSize,
    tint: Option<Hsla>,
    checks: Vec<Check>,
}

impl CheckMenu {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        help: impl Into<SharedString>,
        checks: Vec<Check>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            help: help.into(),
            variant: Variant::Ghost,
            size: ControlSize::Regular,
            tint: None,
            checks,
        }
    }

    pub fn icon(mut self, symbol: impl Into<SharedString>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn tint(mut self, tint: Option<Hsla>) -> Self {
        self.tint = tint;
        self
    }
}

/// Whether a `CheckMenu` is open, where its button was drawn, what has the keys while it is, and
/// what had them before, which gets them back.
struct Dropdown {
    open: bool,
    anchor: Anchor,
    focus: FocusHandle,
    returns: Option<FocusHandle>,
    nav: Entity<Navigator>,
    scroll: ScrollHandle,
}

impl RenderOnce for CheckMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| Dropdown {
            open: false,
            anchor: Anchor::default(),
            focus: cx.focus_handle(),
            returns: None,
            nav: cx.new(|_| Navigator::default()),
            scroll: ScrollHandle::new(),
        });
        let (open, anchor, focus, nav, scroll) = {
            let dropdown = state.read(cx);
            (
                dropdown.open,
                dropdown.anchor.clone(),
                dropdown.focus.clone(),
                dropdown.nav.clone(),
                dropdown.scroll.clone(),
            )
        };
        let labels: Rc<Vec<SharedString>> = Rc::new(self.checks.iter().map(|check| check.title.clone()).collect());
        let show = {
            let state = state.clone();
            let (nav, labels) = (nav.clone(), labels.clone());
            move |shown: bool, window: &mut Window, cx: &mut App| {
                let had = window.focused(cx);
                let (focus, returns) = state.update(cx, |dropdown, _| {
                    dropdown.open = shown;
                    let returns = dropdown.returns.take();
                    if shown {
                        dropdown.returns = had;
                    }
                    (dropdown.focus.clone(), returns.filter(|_| !shown))
                });
                if shown {
                    crate::ui::overlay_opened(cx);
                    window.focus(&focus, cx);
                    nav.update(cx, |nav, _| nav.open(&nav_items(&labels), None, false));
                } else if let Some(returns) = returns {
                    window.focus(&returns, cx);
                }
                window.refresh();
            }
        };
        let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "dropdown".into());
        let shown = motion::eased_from(id, 0., if open { 1. } else { 0. }, motion::QUICK, window, cx);
        let show = Rc::new(show);
        let mut button = ActionButton::new(self.id.clone(), self.title)
            .help(self.help)
            .variant(self.variant)
            .size(self.size)
            .selected(open)
            .opens(true)
            .tint(self.tint)
            .on_click({
                let show = show.clone();
                move |_, window, cx| show(true, window, cx)
            });
        if let Some(icon) = self.icon {
            button = button.symbol(icon);
        }
        let dropdown = (shown > 0.).then(|| {
            let bounds = anchor.bounds();
            let viewport = crate::window_frame::content_bounds(window).size;
            let toggles: Vec<_> = self.checks.iter().map(|check| check.toggle.clone()).collect();
            let rows = self.checks.into_iter().enumerate().map(|(index, check)| {
                let group = SharedString::from(format!("check-{index}"));
                let toggle = check.toggle;
                let row = list::row(("check", index), group.clone(), list::CARD, cx);
                list::follow_pointer(row, &nav, index)
                    .child(list::light(group, nav.read(cx).is_highlighted(index), list::CARD, cx))
                    .child(div().relative().flex_1().whitespace_nowrap().pr(px(12.)).child(check.title))
                    .child(list::check(check.checked))
                    .when(open, |row| {
                        row.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            toggle(window, cx)
                        })
                    })
            });
            let card = list::padded(dropdown_card(div(), cx), list::EDGES, list::CARD)
                .id("check-menu")
                .min_w(px(160.))
                .max_h(crate::ui::dropdown::room(bounds, window))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .opacity(shown)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows);
            let (close, escape) = (show.clone(), show.clone());
            // While it fades out it takes no more clicks or keys.
            let layer = div()
                .id("check-menu-layer")
                .w(viewport.width)
                .h(viewport.height)
                .when(open, |layer| {
                    layer
                        .occlude()
                        .track_focus(&focus)
                        .on_key_down(move |event: &KeyDownEvent, window, cx| {
                            let Some(key) = NavKey::from_keystroke(&event.keystroke) else { return };
                            cx.stop_propagation();
                            match nav.update(cx, |nav, _| nav.key(&key, &nav_items(&labels), NavMode::Menu)) {
                                NavOutcome::Moved => {
                                    if let Some(index) = nav.read(cx).highlighted() {
                                        scroll.scroll_to_item(index);
                                    }
                                }
                                NavOutcome::Activate(index) => toggles[index](window, cx),
                                NavOutcome::Close => escape(false, window, cx),
                                _ => {}
                            }
                            window.refresh();
                        })
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| close(false, window, cx))
                })
                .child(crate::ui::dropdown::drop_from(bounds, false, window).child(card));
            deferred(anchored().position(crate::window_frame::content_origin(window)).child(layer))
                .with_priority(crate::ui::menu::PRIORITY)
        });
        div().relative().flex_shrink_0().child(anchor.track()).child(button).children(dropdown)
    }
}

/// A round symbol's button that floats on glass over what scrolls under it, as the map's controls
/// do: the surface's colour at `lit` in its edge, with a small shadow.
#[derive(IntoElement)]
pub struct GlassButton {
    id: ElementId,
    symbol: SharedString,
    help: SharedString,
    surface: Surface,
    on_click: Option<crate::ui::OnClick>,
}

impl GlassButton {
    pub const SIDE: f32 = 34.;
    const SYMBOL: IconSize = IconSize::Lg;

    pub fn new(id: impl Into<ElementId>, symbol: impl Into<SharedString>, help: impl Into<SharedString>) -> Self {
        Self { id: id.into(), symbol: symbol.into(), help: help.into(), surface: Surface::Background, on_click: None }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for GlassButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let base = self.surface.color(c);
        let on_click = self.on_click;
        div()
            .id(self.id)
            .size(px(Self::SIDE))
            .flex_none()
            .rounded_full()
            .bg(c.at(base, Opacity::Lit))
            .border_1()
            .border_color(self.surface.border(c))
            .shadow(c.shadow(ShadowSize::Sm, Opacity::ShadowStronger))
            .flex()
            .items_center()
            .justify_center()
            .text_color(c.foreground)
            .hover(move |button| button.bg(base))
            .role(Role::Button)
            .aria_label(self.help.clone())
            .tooltip(crate::ui::tooltip(self.help))
            .child(icons::symbol(self.symbol, Self::SYMBOL))
            .when_some(on_click, |button, on_click| {
                button.on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx)
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::cell::Cell;

    use super::*;
    use crate::ui::rich_text::tests::{draw, headless_window};

    /// A card hung over the window, as beside a sidebar's row.
    struct Hung {
        title: &'static str,
        width: Rc<Cell<f32>>,
    }

    impl Render for Hung {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let width = self.width.clone();
            let frame = canvas(move |frame, _, _| width.set(frame.size.width.into()), |_, _, _, _| {});
            let card = info_card(self.title, None, None, cx)
                .max_w(px(INFO_CARD_MAX_WIDTH))
                .child(info_section([div().child("api")], cx))
                .child(frame.absolute().inset_0());
            div().size_full().font_family(crate::theme::UI_FONT).child(deferred(anchored().child(card)))
        }
    }

    fn card_width(title: &'static str) -> Option<f32> {
        let width = Rc::new(Cell::new(0.));
        let shown = width.clone();
        let (mut cx, window) = headless_window(|_| Hung { title, width: shown })?;
        draw(&mut cx, window);
        Some(width.get())
    }

    #[test]
    fn a_card_fits_its_balanced_title() {
        let Some(width) = card_width("Bug 5: Keep right-to-left messages inside their bubble") else { return };
        assert!((190. ..230.).contains(&width), "{width}");
    }
}
