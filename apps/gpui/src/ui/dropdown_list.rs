//! How every list a dropdown draws is set, as the Apple kit's `DropdownList`: rows as tall as a
//! regular control, the same room around them, and a search over them whose symbol and words line
//! up with the rows'.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::navigator::Navigator;
use crate::ui::{Highlight, edges, icons};

/// The room between the card's edge and its rows' lights.
pub const PADDING: f32 = 4.;
pub const ROW_HEIGHT: f32 = ControlSize::Regular.height();
/// The room between a row's side, which is the card's, and what it shows.
pub const ROW_PADDING: f32 = PADDING + 8.;
/// The room between a row's symbol and its words.
pub const GAP: f32 = 8.;
pub const TEXT_SIZE: TextSize = TextSize::Sm;
pub const SYMBOL: IconSize = IconSize::Md;
pub const CHECK: IconSize = IconSize::Sm;
/// The room above and below a row with a line under its title.
pub const DETAIL_PADDING: f32 = 8.;
/// How tall a row's title line is, which its icon stands beside.
pub const TITLE_LINE: f32 = TEXT_SIZE.points() * crate::theme::LINE_HEIGHT;
/// The search over the list stands where a row would, its symbol over the rows' symbols.
pub const SEARCH_HEIGHT: f32 = ROW_HEIGHT + 2. * PADDING;
pub const SEARCH_PADDING: f32 = ROW_PADDING;
/// The room between two rows' lights: only drawn, so that the rows' presses meet.
pub const LIGHT_INSET: f32 = 1.;
pub const LIGHT_RADIUS: f32 = ControlSize::Regular.radius();
/// The card's corners, concentric with its rows' lights.
pub const RADIUS: f32 = LIGHT_RADIUS + PADDING;
/// Around a list of rows, so that its first and last rows' lights stand `PADDING` from the card's
/// edges, as they do at its sides, which the rows reach.
pub const EDGES: Edges<f32> = Edges { top: PADDING - LIGHT_INSET, right: 0., bottom: PADDING - LIGHT_INSET, left: 0. };
/// The card's line, which takes its room from inside the card, as the Mac's doesn't.
pub const LINE: f32 = 1.;
/// What fills a card, every side of it on the card's line.
pub const CARD: Edges<bool> = on_line(true, true, true, true);

/// Which sides of what lies in a card lie on the card's line.
pub const fn on_line(top: bool, left: bool, bottom: bool, right: bool) -> Edges<bool> {
    Edges { top, right, bottom, left }
}

/// Pads `element` by `padding` from the card's outer edges on its sides `on_line`, the line taking
/// part of that room, and from its own edges on the others.
pub fn padded<E: Styled>(element: E, padding: Edges<f32>, on_line: Edges<bool>) -> E {
    let room = less_line(padding, on_line);
    element.pt(px(room.top)).pr(px(room.right)).pb(px(room.bottom)).pl(px(room.left))
}

/// `room` without the part of it the card's line takes on the sides `on_line`.
fn less_line(room: Edges<f32>, on_line: Edges<bool>) -> Edges<f32> {
    let left = |room: f32, on: bool| if on { (room - LINE).max(0.) } else { room };
    Edges {
        top: left(room.top, on_line.top),
        right: left(room.right, on_line.right),
        bottom: left(room.bottom, on_line.bottom),
        left: left(room.left, on_line.left),
    }
}

/// Pads the sides of what stands in a list by a row's room, as `on_line` says they lie.
pub fn row_padded<E: Styled>(element: E, on_line: Edges<bool>) -> E {
    let room = less_line(edges(0., ROW_PADDING, 0., ROW_PADDING), on_line);
    element.pr(px(room.right)).pl(px(room.left))
}

/// A row of a dropdown's list, which `light` lights. It reaches the card's sides, which lie on the
/// card's line as `on_line` says.
pub fn row(id: impl Into<ElementId>, group: impl Into<SharedString>, on_line: Edges<bool>, cx: &App) -> Stateful<Div> {
    row_padded(div(), on_line)
        .id(id)
        .group(group)
        .relative()
        .flex_shrink_0()
        .min_h(px(ROW_HEIGHT))
        .flex()
        .items_center()
        .gap(px(GAP))
        .text_size(TEXT_SIZE)
        .font_weight(FontWeight::NORMAL)
        .text_color(colors(cx).foreground)
}

/// The light of a row, on while the list's navigator has it, which the pointer and the keys move
/// alike (`follow_pointer`).
pub fn light(group: impl Into<SharedString>, lit: bool, on_line: Edges<bool>, cx: &App) -> Div {
    light_on(Surface::Popover, group, lit, on_line, cx)
}

/// The light of a row of a list that lies on `surface` instead of in a dropdown's card.
pub fn light_on(surface: Surface, group: impl Into<SharedString>, lit: bool, on_line: Edges<bool>, cx: &App) -> Div {
    let sides = Edges { top: false, bottom: false, ..on_line };
    Highlight::new()
        .radius(LIGHT_RADIUS)
        .inset(less_line(edges(LIGHT_INSET, PADDING, LIGHT_INSET, PADDING), sides))
        .surface(surface)
        .hovered(lit)
        .render(group, cx)
}

/// Lights the row in the list's navigator as the pointer goes over it, and lets go of it as the
/// pointer leaves, so that the keys go on from where the pointer was.
pub fn follow_pointer(row: Stateful<Div>, nav: &Entity<Navigator>, index: usize) -> Stateful<Div> {
    let nav = nav.clone();
    row.on_hover(move |inside, window, cx| {
        let inside = *inside;
        nav.update(cx, |nav, _| {
            if inside {
                nav.set(Some(index));
            } else {
                nav.leave(index);
            }
        });
        window.refresh();
    })
}

/// The check at a row's end, there only while the row is the one chosen.
pub fn check(chosen: bool) -> Div {
    div().relative().flex_shrink_0().flex().when(!chosen, |mark| mark.opacity(0.)).child(icons::symbol("check", CHECK))
}

/// What a group of rows is, and what it is about at its end.
pub fn title(title: impl Into<SharedString>, about: Option<AnyElement>, on_line: Edges<bool>, cx: &App) -> Div {
    let c = colors(cx);
    row_padded(div(), on_line)
        .flex_shrink_0()
        .pt(px(8.))
        .pb(px(4.))
        .flex()
        .items_center()
        .gap(px(GAP))
        .text_size(ControlSize::Regular.text_size())
        .font_weight(FontWeight::MEDIUM)
        .child(div().text_color(c.muted_foreground).child(title.into()))
        .when_some(about, |row, about| row.child(div().flex_1()).child(about))
}

/// The search over a list, which takes the keys when pressed anywhere. It stands on the card's top
/// line, as the Mac's does, and `on_line` says which of its sides lie on the card's line too.
pub fn search(id: impl Into<ElementId>, query: &Entity<InputState>, on_line: Edges<bool>, cx: &App) -> Stateful<Div> {
    let focus = query.clone();
    let less = |on: bool| if on { LINE } else { 0. };
    div()
        .id(id)
        .h(px(SEARCH_HEIGHT))
        .mt(px(-LINE))
        .flex_shrink_0()
        .pl(px(SEARCH_PADDING - less(on_line.left)))
        .pr(px(SEARCH_PADDING - less(on_line.right)))
        .flex()
        .items_center()
        .gap(px(GAP))
        .cursor_text()
        .on_click(move |_, window, cx| focus.update(cx, |query, cx| query.focus(window, cx)))
        .child(icons::symbol("search", SYMBOL).text_color(colors(cx).muted_stronger_foreground))
        .child(div().flex_1().child(Input::new(query).appearance(false).px_0().py_0().text_size(TEXT_SIZE)))
}
