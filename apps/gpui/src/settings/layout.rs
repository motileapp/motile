//! What every settings page is made of: groups under a title, rows of a label and controls, notes,
//! the menu of a row's other actions, and the marks a search scrolls to and lights.

use std::collections::HashMap;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::store::settings::{LIGHT_FADE, SettingsLight};
use crate::theme::{ControlSize, IconSize, Radius, Surface, TextSize, colors};
use crate::ui::menu::Menu;
use crate::ui::motion::mix;
use crate::ui::{ActionMenu, Chip, Highlight, Switch, card_default, ease_out, edges, icons, tabular_numbers};

/// How far a group's rows stand from the card's sides.
pub const INSET: f32 = 14.;
/// How tall a row is at least.
pub const ROW_HEIGHT: f32 = 52.;
pub use crate::theme::CONTENT_WIDTH;
/// The room around the page's groups, and under the last one.
pub const PAGE_PADDING: f32 = 20.;
pub const END_ROOM: f32 = 80.;
/// The room between one group and the next.
pub const GROUP_GAP: f32 = 22.;
/// The room between a group's title and its rows.
pub const TITLE_GAP: f32 = 12.;
/// The room between a row's controls, which buttons side by side share as their margins so that a
/// click between them still lands on one.
pub const BUTTON_GAP: f32 = 8.;
pub const HALF_GAP: f32 = BUTTON_GAP / 2.;
/// The room between the parts of a row.
pub const ROW_GAP: f32 = 10.;

/// What stands a control this tall as far from its row's right as from its top and bottom.
pub fn row_outset(height: f32) -> f32 {
    INSET - (ROW_HEIGHT - height) / 2.
}

/// How far a large control is pulled past the row's inset.
pub fn large_outset() -> f32 {
    row_outset(ControlSize::Large.height())
}

/// Where the groups and rows a search can scroll to were drawn last, by their ids.
#[derive(Default)]
pub struct Targets(HashMap<String, Bounds<Pixels>>);

impl Global for Targets {}

impl Targets {
    /// Forgets what was drawn before, as a page that is drawn again marks its own.
    pub fn clear(cx: &mut App) {
        cx.default_global::<Targets>().0.clear();
    }

    pub fn bounds(id: &str, cx: &App) -> Option<Bounds<Pixels>> {
        cx.try_global::<Targets>()?.0.get(id).copied()
    }
}

/// What a search opened, lit as the store says, for the pages drawn now.
#[derive(Default)]
pub struct Lit(Option<SettingsLight>);

impl Global for Lit {}

impl Lit {
    pub fn show(light: Option<SettingsLight>, cx: &mut App) {
        cx.set_global(Lit(light));
    }

    fn of(id: &str, cx: &App) -> Option<SettingsLight> {
        cx.try_global::<Lit>()?.0.clone().filter(|light| light.id == id)
    }
}

/// The element in its light, `style`d `0` of the way out until the light fades, then out over the
/// fade.
fn in_light(element: Div, light: SettingsLight, style: impl Fn(Div, f32) -> Div + 'static) -> AnyElement {
    if !light.fading {
        return style(element, 0.).into_any_element();
    }
    let id = ElementId::NamedInteger("settings-light".into(), light.serial);
    element.with_animation(id, Animation::new(LIGHT_FADE).with_easing(ease_out), style).into_any_element()
}

/// How far the mark of a title a search opened reaches past its words, as a current find match's.
const MARK_PAD: f32 = 2.;

/// `words`, marked as the current find match while a search has `light` on them.
fn marked(words: Div, light: Option<SettingsLight>, cx: &App) -> AnyElement {
    let Some(light) = light else { return words.into_any_element() };
    let c = colors(cx);
    let (mark, ink, rest) = (c.find_current, c.find_current_foreground, c.foreground);
    let words = words.self_start().px(px(MARK_PAD)).mx(px(-MARK_PAD)).rounded(px(Radius::XS));
    in_light(words, light, move |words, out| words.bg(mark.opacity(1. - out)).text_color(mix(ink, rest, out)))
}

/// The title of the item a search for `id` opens, marked while the search has it lit.
pub fn found_title(id: &str, words: impl IntoElement, cx: &App) -> AnyElement {
    marked(div().child(words), Lit::of(id, cx), cx)
}

/// A label whose title is the item a search for `id` opens.
pub fn found_label(id: &str, title: impl Into<SharedString>, description: Option<String>, cx: &App) -> AnyElement {
    titled_label(found_title(id, title.into(), cx), description, None, Cut::Wraps, None, cx)
}

/// Fills its parent, which makes the parent the place a search for `id` scrolls to.
pub fn target(id: impl Into<String>) -> impl IntoElement {
    let id = id.into();
    canvas(
        move |bounds, _, cx| {
            cx.default_global::<Targets>().0.insert(id.clone(), bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// The page's column: as wide as the page at most `CONTENT_WIDTH`, in the middle.
pub fn column(content: impl IntoElement) -> Div {
    div()
        .w_full()
        .flex()
        .justify_center()
        .px(px(PAGE_PADDING))
        .child(div().w_full().max_w(px(CONTENT_WIDTH)).child(content))
}

/// A title, a caption under it when it has one, and its rows in one card, or each in its own
/// card when it isn't `carded`.
pub fn group(
    id: impl Into<String>,
    title: impl Into<SharedString>,
    caption: Option<&str>,
    carded: bool,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let id = id.into();
    let heading = lit_title(title, caption, Lit::of(&id, cx), cx);
    framed_group(id, heading, carded, rows, cx)
}

/// A carded group with something at the trailing edge of its title, as a button that acts on all of it.
pub fn accessory_group(
    id: impl Into<String>,
    title: impl Into<SharedString>,
    caption: Option<&str>,
    accessory: AnyElement,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let id = id.into();
    let title = lit_title(title, caption, Lit::of(&id, cx), cx).flex_1().min_w_0();
    let heading = div().flex().items_end().gap(px(ROW_GAP)).child(title).child(accessory);
    framed_group(id, heading, true, rows, cx)
}

/// A group a search finds by one of its rows, whose `found_label` lights in place of the group's title.
pub fn item_group(
    id: impl Into<String>,
    title: impl Into<SharedString>,
    caption: Option<&str>,
    carded: bool,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    framed_group(id.into(), lit_title(title, caption, None, cx), carded, rows, cx)
}

fn framed_group(id: String, heading: Div, carded: bool, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let rows = if carded {
        card_default(div().flex().flex_col(), cx).children(rows)
    } else {
        div().flex().flex_col().gap(px(12.)).children(rows)
    };
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(px(TITLE_GAP))
        .child(target(id))
        .child(heading)
        .child(rows)
        .into_any_element()
}

/// The title of a group, with its caption under it when it has one.
pub fn group_title(title: impl Into<SharedString>, caption: Option<&str>, cx: &App) -> Div {
    lit_title(title, caption, None, cx)
}

/// A group's title, marked as the current find match while a search lit it.
fn lit_title(title: impl Into<SharedString>, caption: Option<&str>, light: Option<SettingsLight>, cx: &App) -> Div {
    let c = colors(cx);
    let words = marked(div().text_size(TextSize::Sm).text_color(c.foreground).child(title.into()), light, cx);
    div().px(px(4.)).flex().flex_col().gap(px(2.)).child(words).when_some(caption, |heading, caption| {
        heading.child(div().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).child(caption.to_string()))
    })
}

/// What the row is about on the left, its controls on the right, a large one as far from the
/// row's right as from its top and bottom.
pub fn row(leading: Vec<AnyElement>, trailing: Vec<AnyElement>) -> Div {
    row_with(leading, trailing, large_outset())
}

/// A row whose switch is as far from its right as from its top and bottom.
pub fn switch_row(leading: Vec<AnyElement>, switch: Switch) -> Div {
    row_with(leading, vec![switch.into_any_element()], row_outset(Switch::HEIGHT))
}

/// A row whose last control, `outset` past the row's inset, stands as far from its right as in a row of
/// one line, however tall the row is, so that every row's controls line up.
pub fn row_with(leading: Vec<AnyElement>, trailing: Vec<AnyElement>, outset: f32) -> Div {
    div()
        .px(px(INSET))
        .min_h(px(ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(px(ROW_GAP))
        .child(div().flex_1().min_w_0().pr(px(22.)).flex().items_center().gap(px(ROW_GAP)).children({
            let last = leading.len().saturating_sub(1);
            leading.into_iter().enumerate().map(move |(index, part)| {
                div()
                    .py(px(10.))
                    .flex()
                    .map(|cell| if index == last { cell.flex_1().min_w_0() } else { cell.flex_shrink_0() })
                    .child(part)
            })
        }))
        .when(!trailing.is_empty(), |row| {
            row.child(
                div()
                    .self_stretch()
                    .flex_shrink_0()
                    .mr(px(-outset))
                    .flex()
                    .items_center()
                    .gap(px(BUTTON_GAP))
                    .children(trailing),
            )
        })
}

/// How far the rows a `fold_row` folds away stand in, under its title past its chevron.
pub const FOLD_INDENT: f32 = 24.;

/// A row that folds the rows under it away once clicked, with a control of its own, `outset` past the
/// row's inset, and `value` before it.
pub fn fold_row(
    name: impl Into<SharedString>,
    open: bool,
    leading: AnyElement,
    value: Option<String>,
    control: impl IntoElement,
    outset: f32,
    cx: &App,
) -> Stateful<Div> {
    let name = name.into();
    div()
        .id(ElementId::Name(name.clone()))
        .group(name.clone())
        .relative()
        .pl(px(INSET))
        .pr(px(INSET - outset))
        .min_h(px(ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_default()
        .child(Highlight::new().surface(Surface::Card).radius(Radius::MD).inset(edges(3., 4., 3., 4.)).render(name, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(px(10.))
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .flex_shrink_0()
                        .h(px(TITLE_LINE))
                        .relative()
                        .top(px(MARK_DROP))
                        .flex()
                        .items_center()
                        .text_color(colors(cx).muted_foreground)
                        .child(icons::symbol("chevron-right", IconSize::Md).rotate(if open { 90. } else { 0. })),
                )
                .child(leading),
        )
        .children(value.map(|value| {
            div()
                .flex_shrink_0()
                .pr(px(ROW_GAP - 8.))
                .text_size(TextSize::Sm)
                .font_features(tabular_numbers())
                .text_color(colors(cx).muted_foreground)
                .whitespace_nowrap()
                .child(value)
        }))
        .child(div().block_mouse_except_scroll().child(control))
}

/// How a description that doesn't fit its line is cut, where it isn't wrapped: a path at its
/// start, an address in its middle. The title above it always wraps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Wraps,
    Start,
    Middle,
}

/// How tall a label's title line is, which the marks before it stand on.
pub const TITLE_LINE: f32 = 13. * crate::theme::LINE_HEIGHT;
/// How far a mark on a title's line drops from the line's middle to the middle of its lowercase
/// letters, where a title mostly of them looks centred: half the gap between the capital and the
/// x-height, rounded to a whole point.
pub const MARK_DROP: f32 = 1.;

/// What a row is about: its name, and under it what it does.
pub fn label(
    title: impl Into<SharedString>,
    description: Option<String>,
    icon: Option<&'static str>,
    cut: Cut,
    cx: &App,
) -> AnyElement {
    footed_label(title, description, icon, cut, None, cx)
}

/// A label with chips beside its title, which never make its line taller: a quiet one with the `mark`
/// that sets it apart from the rows beside it, as "Default", and one with the `warning` that says what
/// keeps it from working.
pub fn chipped_label(
    title: impl IntoElement,
    description: Option<String>,
    mark: Option<&'static str>,
    warning: Option<&'static str>,
    footer: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let chips = [
        mark.map(|mark| Chip::new(mark).muted(true)),
        warning.map(|warning| Chip::new(warning).tone(colors(cx).warning)),
    ];
    let past_line = (Chip::COMPACT_HEIGHT - TITLE_LINE).max(0.) / 2.;
    let title = div().flex().items_center().gap(px(6.)).child(title).children(
        chips
            .into_iter()
            .flatten()
            .map(|chip| div().flex_shrink_0().my(px(-past_line)).child(chip.compact(true).surface(Surface::Card))),
    );
    titled_label(title.into_any_element(), description, None, Cut::Wraps, footer, cx)
}

/// A label with something under its description.
pub fn footed_label(
    title: impl Into<SharedString>,
    description: Option<String>,
    icon: Option<&'static str>,
    cut: Cut,
    footer: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    titled_label(title.into().into_any_element(), description, icon, cut, footer, cx)
}

fn titled_label(
    title: AnyElement,
    description: Option<String>,
    icon: Option<&'static str>,
    cut: Cut,
    footer: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let c = colors(cx);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(8.))
        .when_some(icon, |label, icon| {
            label.child(
                div()
                    .flex_shrink_0()
                    .h(px(TITLE_LINE))
                    .relative()
                    .top(px(MARK_DROP))
                    .flex()
                    .items_center()
                    .text_color(c.muted_foreground)
                    .child(icons::symbol(icon, IconSize::Md)),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(title))
                .when_some(description, |label, description| {
                    label.child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_foreground)
                            .when(cut != Cut::Wraps, |text| text.whitespace_nowrap().overflow_hidden())
                            .map(|text| match cut {
                                Cut::Wraps => text,
                                Cut::Start => text.text_ellipsis_start(),
                                Cut::Middle => text.text_ellipsis_middle(),
                            })
                            .child(description),
                    )
                })
                .when_some(footer, |label, footer| label.child(div().pt(px(2.)).child(footer))),
        )
        .into_any_element()
}

/// Said on a page with nothing to set yet.
pub fn note(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let c = colors(cx);
    card_default(
        div().w_full().p(px(INSET)).text_size(TextSize::Sm).text_color(c.muted_foreground).child(text.into()),
        cx,
    )
    .into_any_element()
}

/// The row's other actions, under its three dots.
pub fn more(
    id: impl Into<ElementId>,
    help: impl Into<SharedString>,
    build: impl Fn(&mut Window, &mut App) -> Menu + 'static,
) -> ActionMenu {
    ActionMenu::icon(id, "ellipsis", help, build)
        .button(|button| button.size(ControlSize::Large).surface(Surface::Card))
}
