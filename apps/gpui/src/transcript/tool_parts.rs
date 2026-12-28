//! What an opened tool call shows, as the Mac's `ToolParts.swift` draws it: a command on its strip, and
//! under it what it printed, or a file, which scroll in a box of their own.

use std::rc::Rc;

use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::tool_parts::{PartKind, ToolPart};
use motile_protocol::terminal::{BOLD, DIM, INVERSE, ITALIC, STRIKETHROUGH, UNDERLINE};

use super::kit::Sideways;
use super::prose::code_spans;
use super::rows::{font, text_box};
use crate::theme::{self, Colors, Opacity, Radius, Surface, TextSize, colors};
use crate::ui::parts::hidden_edges;
use crate::ui::rich_text::RichText;
use crate::ui::{ActionButton, edges};

const TALLEST_BOX: f32 = 320.;
/// How many lines of a command show until the user opens it.
const COMMAND_LINES: usize = 8;
const SIDE: f32 = 12.;
const PADDING: f32 = 8.;
const BUTTON_ROOM: f32 = 4.;
const LINE: f32 = theme::CODE_LINE_HEIGHT;

/// What drawing a part needs from its row.
pub struct PartContext {
    pub id: String,
    /// What a selection in its text is known by.
    pub key: u64,
    pub width: f32,
    /// The user opened a long command.
    pub open: bool,
    /// The call still runs, so its output stays at its end.
    pub running: bool,
    /// It is the first of the box, whose round corners a strip follows.
    pub first: bool,
    pub last: bool,
    pub toggle: Rc<dyn Fn(&mut App)>,
}

pub fn tool_part(part: &ToolPart, ctx: &PartContext, window: &mut Window, cx: &mut App) -> AnyElement {
    match part.kind {
        PartKind::Command => command(part, ctx, window, cx),
        PartKind::Code | PartKind::Output => scroll_box(part, ctx, window, cx),
        PartKind::Diff | PartKind::Text => div()
            .px(px(SIDE))
            .py(px(PADDING))
            .child(text_box(TextSize::Xs, LINE).child(text(part, ctx, cx)))
            .into_any_element(),
    }
}

fn mono(weight: FontWeight, italic: bool) -> Font {
    font(theme::mono_font(), weight, italic)
}

fn plain(len: usize, color: Hsla) -> TextRun {
    let font = mono(FontWeight::NORMAL, false);
    TextRun { len, font, color, background_color: None, underline: None, strikethrough: None }
}

fn text(part: &ToolPart, ctx: &PartContext, cx: &App) -> RichText {
    RichText::with_runs(SharedString::from(format!("{}-text", ctx.id)), part.text.clone(), runs(part, colors(cx)))
        .row(ctx.key)
}

/// The colours of the part's text, for all of it.
fn runs(part: &ToolPart, c: &Colors) -> Vec<TextRun> {
    match part.kind {
        PartKind::Diff => diff_runs(&part.text, c),
        PartKind::Output => {
            let color = if part.failed { c.destructive } else { c.muted_foreground };
            printed_runs(&part.text, &part.styles, color, c)
        }
        _ => {
            let spans = part.spans.as_ref().map(|spans| code_spans(&part.text, spans)).unwrap_or_default();
            let styled = spans.into_iter().filter_map(|(range, colour)| {
                let color = c.syntax.get(colour as usize).copied()?;
                Some((range.clone(), plain(range.len(), color)))
            });
            cover(part.text.len(), styled, c.foreground)
        }
    }
}

/// The runs with plain ones in `color` between them.
fn cover(length: usize, styled: impl Iterator<Item = (std::ops::Range<usize>, TextRun)>, color: Hsla) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, run) in styled {
        if range.start < at || range.end > length || range.is_empty() {
            continue;
        }
        if range.start > at {
            runs.push(plain(range.start - at, color));
        }
        at = range.end;
        runs.push(run);
    }
    if at < length {
        runs.push(plain(length - at, color));
    }
    runs
}

fn diff_runs(diff: &str, c: &Colors) -> Vec<TextRun> {
    let color = |line: &str| match line.as_bytes().first() {
        Some(b'+') => c.syntax[10],
        Some(b'-') => c.syntax[11],
        _ => c.foreground,
    };
    diff.split_inclusive('\n').map(|line| plain(line.len(), color(line))).collect()
}

/// What a command printed, in the terminal's colours.
fn printed_runs(text: &str, styles: &[u32], color: Hsla, c: &Colors) -> Vec<TextRun> {
    let mut bytes: Vec<usize> = Vec::with_capacity(text.len() + 1);
    if !styles.is_empty() {
        for (index, character) in text.char_indices() {
            bytes.extend(std::iter::repeat_n(index, character.len_utf16()));
        }
        bytes.push(text.len());
    }
    let styled = styles.as_chunks::<5>().0.iter().filter_map(|&[start, length, fg, bg, style]| {
        let range = *bytes.get(start as usize)?..*bytes.get((start + length) as usize)?;
        let style = style as u8;
        let has = |bit: u8| style & bit != 0;
        let named = |value: u32| value.checked_sub(1).map(|value| crate::panel::terminal::color(Some(value), color, c));
        let (mut fore, mut back) = (named(fg).unwrap_or(color), named(bg));
        if has(INVERSE) {
            (fore, back) = (back.unwrap_or(c.background_secondary), Some(fore));
        }
        if has(DIM) {
            fore = fore.opacity(c.opacity(Opacity::Disabled));
        }
        let weight = if has(BOLD) { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
        let line = px(1.);
        let run = TextRun {
            len: range.len(),
            font: mono(weight, has(ITALIC)),
            color: fore,
            background_color: back,
            underline: has(UNDERLINE).then_some(UnderlineStyle { thickness: line, color: Some(fore), wavy: false }),
            strikethrough: has(STRIKETHROUGH).then_some(StrikethroughStyle { thickness: line, color: Some(fore) }),
        };
        Some((range, run))
    });
    cover(text.len(), styled, color)
}

/// Whether the command takes more lines than are shown of it, `width` wide.
fn is_long(command: &str, width: f32, window: &Window) -> bool {
    let mut wrapper = window.text_system().line_wrapper(mono(FontWeight::NORMAL, false), TextSize::Xs.into());
    let mut lines = 0;
    for line in command.split('\n') {
        lines += 1 + wrapper.wrap_line(&[LineFragment::text(line)], px(width), IndentAdjustment::NoIndent).count();
        if lines > COMMAND_LINES {
            return true;
        }
    }
    false
}

fn command(part: &ToolPart, ctx: &PartContext, window: &Window, cx: &App) -> AnyElement {
    let c = colors(cx);
    let strip = c.background_secondary_accent;
    let letter = window
        .text_system()
        .advance(window.text_system().resolve_font(&mono(FontWeight::NORMAL, false)), TextSize::Xs.into(), '$')
        .map_or(8., |advance| f32::from(advance.width));
    let exit = part.exit_code.map(|code| format!("exit {code}"));
    let exit_width = exit.as_ref().map_or(0., |exit| exit.len() as f32 * letter + SIDE);
    let long = is_long(&part.text, ctx.width - 2. * SIDE - 2. * letter - exit_width, window);
    let cut = long && !ctx.open;
    let label = |text: String, color: Hsla| {
        text_box(TextSize::Xs, LINE)
            .flex_none()
            .font_family(theme::mono_font())
            .whitespace_nowrap()
            .text_color(color)
            .child(text)
    };
    let shown =
        div().relative().flex_1().min_w_0().child(text_box(TextSize::Xs, LINE).child(text(part, ctx, cx))).when(
            cut,
            |shown| {
                let fade = div().absolute().left_0().right_0().bottom_0().h(px(1.5 * LINE)).bg(linear_gradient(
                    180.,
                    linear_color_stop(strip.opacity(0.), 0.),
                    linear_color_stop(strip, 1.),
                ));
                shown.h(px(COMMAND_LINES as f32 * LINE)).overflow_hidden().child(fade)
            },
        );
    let title = if ctx.open { "Show Less" } else { "Show More" };
    let toggle = ctx.toggle.clone();
    div()
        .bg(strip)
        .when(ctx.first, |strip| strip.rounded_t(px(Radius::MD)))
        .when(ctx.last, |strip| strip.rounded_b(px(Radius::MD)))
        .child(
            div()
                .flex()
                .items_start()
                .px(px(SIDE))
                .pt(px(PADDING))
                .when(!long, |line| line.pb(px(PADDING)))
                .child(label("$".into(), c.muted_stronger_foreground).w(px(2. * letter)))
                .child(shown)
                .when_some(exit, |line, exit| line.child(label(exit, c.destructive).ml(px(SIDE)))),
        )
        .when(long, |strip| {
            strip.child(
                div().flex().child(
                    ActionButton::new(ElementId::Name(format!("{}-more", ctx.id).into()), title)
                        .ghost()
                        .small()
                        .surface(Surface::Secondary)
                        .margin(edges(BUTTON_ROOM, BUTTON_ROOM, BUTTON_ROOM, BUTTON_ROOM))
                        .on_click(move |_, _, cx| toggle(cx)),
                ),
            )
        })
        .into_any_element()
}

/// Where a box was scrolled to, how much it held as it was last drawn, and whether it grew then.
#[derive(Clone, Default)]
struct BoxScroll {
    handle: ScrollHandle,
    length: usize,
    running: bool,
}

/// Code, whose lines run on sideways beside their numbers, or an output, whose lines wrap.
fn scroll_box(part: &ToolPart, ctx: &PartContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = SharedString::from(format!("{}-box", ctx.id));
    let state = window.use_keyed_state(ElementId::from(id.clone()), cx, |_, _| BoxScroll::default());
    let BoxScroll { handle, length, running } = state.read(cx).clone();
    if (ctx.running || running) && part.kind == PartKind::Output && length != part.text.len() {
        // It follows its end unless the user scrolled away from it.
        if length == 0 || hidden_edges(&handle).1 <= px(2.) {
            handle.scroll_to_bottom();
        }
        state.update(cx, |state, _| {
            state.length = part.text.len();
            state.running = ctx.running;
        });
    }
    let c = colors(cx);
    let shown = text_box(TextSize::Xs, LINE).font_family(theme::mono_font());
    let content =
        if part.kind == PartKind::Output {
            div().px(px(SIDE)).py(px(PADDING)).child(shown.child(text(part, ctx, cx)))
        } else {
            let gutter = part.gutter.clone().map(|gutter| {
                text_box(TextSize::Xs, LINE)
                    .font_family(theme::mono_font())
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(c.muted_stronger_foreground)
                    .child(gutter)
            });
            let code = div().pr(px(SIDE)).whitespace_nowrap().child(shown.child(text(part, ctx, cx)));
            div().flex().gap(px(SIDE)).pl(px(SIDE)).py(px(PADDING)).children(gutter).child(
                div().flex_1().min_w_0().child(Sideways::new(SharedString::from(format!("{id}-sideways")), code)),
            )
        };
    let scrolled = handle.clone();
    div()
        .relative()
        .w_full()
        .max_h(px(TALLEST_BOX))
        .flex()
        .flex_col()
        .on_scroll_wheel(move |event, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            let (above, below) = hidden_edges(&scrolled);
            let more = if delta > px(0.) { above } else { below };
            if delta != px(0.) && more > px(0.) {
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .id(id.clone())
                .w_full()
                .max_h(px(TALLEST_BOX))
                .overflow_y_scroll()
                .track_scroll(&handle)
                .child(content),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .child(Scrollbar::vertical(&handle).id((ElementId::from(id), "scroller")).viewport_from_layout()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn printed_text_is_covered_by_its_styles_and_what_is_between_them() {
        let c = *theme::DARK;
        let runs = printed_runs("é ok go", &[2, 2, 3, 0, u32::from(BOLD)], c.muted_foreground, &c);
        let seen: Vec<(usize, Hsla)> = runs.iter().map(|run| (run.len, run.color)).collect();
        assert_eq!(seen, [(3, c.muted_foreground), (2, c.terminal_green), (3, c.muted_foreground)]);
        assert_eq!(runs[1].font.weight, FontWeight::SEMIBOLD);
    }
}
