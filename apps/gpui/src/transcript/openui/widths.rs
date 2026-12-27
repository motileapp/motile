//! The widths of a row's children, worked out before they are built: a table, a chart or a carousel
//! is drawn from the width it is told, which in a row is what the row leaves it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;
use motile_core::render::openui::tree::{
    Basis, Direction, LengthUnit, RadioVariant, Sizing, TableCell, TableColumn, UiKind, UiNode,
};

use super::{UiCx, drawing, layout, media, node, text};
use crate::theme::UI_FONT;

/// The table whose columns were measured: where its columns and its rows are.
type TableKey = (*const TableColumn, *const Vec<TableCell>);

/// What was measured while a program is built, so that nothing is measured twice: the widest width
/// of the nodes in a row, and the least and the widest width of each table's columns.
#[derive(Default)]
pub struct Measured {
    widest: RefCell<HashMap<(*const UiNode, u32), f32>>,
    pub(super) tables: RefCell<HashMap<TableKey, Rc<media::Columns>>>,
}

/// How a row's child takes part in it.
#[derive(Clone, Copy)]
pub struct Share {
    pub base: f32,
    pub grow: f32,
    pub shrink: bool,
}

/// How wide a row `room` wide leaves each child: what is left over goes to those that grow, by
/// weight, and what is missing is taken from those that shrink, in proportion to their bases. Each
/// line of a row that wraps is shared out on its own.
pub fn shared(children: &[Share], room: f32, gap: f32, wrap: bool) -> Vec<f32> {
    let mut widths = Vec::with_capacity(children.len());
    while widths.len() < children.len() {
        let rest = &children[widths.len()..];
        let line = &rest[..if wrap { fitting(rest, room, gap) } else { rest.len() }];
        let free = room - line.iter().map(|child| child.base).sum::<f32>() - gap * (line.len() - 1) as f32;
        let grow: f32 = line.iter().map(|child| child.grow).sum();
        let shrinking: f32 = line.iter().filter(|child| child.shrink).map(|child| child.base).sum();
        widths.extend(line.iter().map(|child| match free >= 0. {
            true if grow > 0. => child.base + free * child.grow / grow,
            false if child.shrink && shrinking > 0. => (child.base + free * child.base / shrinking).max(0.),
            _ => child.base,
        }));
    }
    widths
}

/// How many of the children fit on one line, at least one.
fn fitting(children: &[Share], room: f32, gap: f32) -> usize {
    let mut used = -gap;
    let count = children.iter().take_while(|child| {
        used += gap + child.base;
        used <= room
    });
    count.count().max(1)
}

/// The base and the width of each of a row's children; none when the row finds them by itself.
pub fn of_row(
    children: &[Arc<UiNode>],
    sizing: &[Sizing],
    line: layout::Line,
    cx: &UiCx,
    window: &mut Window,
    app: &mut App,
) -> Option<Vec<(f32, f32)>> {
    if !children.iter().enumerate().any(|(index, child)| {
        told(child) || shares_out(child) || holds_its_base(child, &layout::sizing_at(sizing, index))
    }) {
        return None;
    }
    let shares: Vec<Share> = children
        .iter()
        .enumerate()
        .map(|(index, child)| {
            let sizing = layout::sizing_at(sizing, index);
            let base = match sizing.basis {
                Basis::Zero => 0.,
                Basis::Row => cx.width,
                Basis::Length | Basis::Media => layout::basis_width(&sizing, cx).unwrap_or(0.),
                Basis::Content => {
                    Some(widest(child, cx, window, app)).filter(|own| own.is_finite()).unwrap_or(cx.width)
                }
            };
            Share { base, grow: sizing.grow, shrink: sizing.shrink }
        })
        .collect();
    let widths = shared(&shares, cx.width, line.gap, line.wrap);
    Some(shares.iter().map(|share| share.base).zip(widths).collect())
}

/// Whether a row's child asks for the same base however often the row is laid out. Text answers the
/// width it was last wrapped at, so that beside such a child it would shrink again each time.
fn holds_its_base(child: &UiNode, sizing: &Sizing) -> bool {
    let steady = matches!(
        child.kind,
        UiKind::Map { .. } | UiKind::HtmlView { .. } | UiKind::Divider {} | UiKind::SegmentedControl { .. }
    );
    steady || sizing.basis == Basis::Row || (sizing.basis == Basis::Length && sizing.shrink)
}

/// Whether the node is as wide as a row of Boxes with `flex`, which start at nothing in it, so that
/// the row seems to need no width of its own.
pub fn shares_out(node: &UiNode) -> bool {
    let flexes =
        |children: &[Arc<UiNode>]| children.iter().any(|child| matches!(child.kind, UiKind::Box { flex: Some(_), .. }));
    match &node.kind {
        UiKind::Row { children, .. } => flexes(children) || children.iter().any(|child| shares_out(child)),
        UiKind::Box { width: None, children, direction, .. } => {
            (*direction == Direction::Row && flexes(children)) || children.iter().any(|child| shares_out(child))
        }
        UiKind::Col { children, .. }
        | UiKind::Form { children, .. }
        | UiKind::ListItem { children, .. }
        | UiKind::List { items: children, .. }
        | UiKind::Pressable { card: None, children, .. } => children.iter().any(|child| shares_out(child)),
        _ => false,
    }
}

/// Whether the node is drawn from the width it is told, or never wraps, as code, or holds what is.
pub fn told(node: &UiNode) -> bool {
    match &node.kind {
        UiKind::Table { .. }
        | UiKind::Chart { .. }
        | UiKind::Diagram { .. }
        | UiKind::Heatmap { .. }
        | UiKind::Svg { .. }
        | UiKind::Flashcard { .. }
        | UiKind::Grid { .. }
        | UiKind::Carousel { .. }
        | UiKind::Markdown { .. }
        | UiKind::Code { .. }
        | UiKind::Image { .. }
        | UiKind::SearchImage { .. }
        | UiKind::YouTube { .. }
        | UiKind::Timer { .. } => true,
        UiKind::Math { canvas } => !drawing::inline(canvas),
        UiKind::RadioGroup { variant, .. } => *variant == RadioVariant::Cards,
        UiKind::Col { children, .. }
        | UiKind::Row { children, .. }
        | UiKind::Box { children, .. }
        | UiKind::Card { children, .. }
        | UiKind::Form { children, .. }
        | UiKind::Pressable { children, .. }
        | UiKind::ListItem { children, .. }
        | UiKind::List { items: children, .. } => children.iter().any(|child| told(child)),
        _ => false,
    }
}

/// How wide the node is in a row as wide as `cx`, with nothing in it wrapped; infinite for what has
/// no width of its own.
pub fn widest(node: &UiNode, cx: &UiCx, window: &mut Window, app: &mut App) -> f32 {
    let key = (std::ptr::from_ref(node), cx.width.to_bits());
    if let Some(width) = cx.measured.widest.borrow().get(&key) {
        return *width;
    }
    let width = measured(node, cx, window, app);
    cx.measured.widest.borrow_mut().insert(key, width);
    width
}

fn measured(item: &UiNode, cx: &UiCx, window: &mut Window, app: &mut App) -> f32 {
    match &item.kind {
        UiKind::Col { children, .. } | UiKind::Form { children, .. } => stacked(children, cx, window, app),
        UiKind::Pressable { children, padding, .. } => stacked(children, cx, window, app) + 2. * padding,
        UiKind::Card { children, padding, .. } => {
            stacked(children, cx, window, app) + 2. * padding.unwrap_or(layout::CARD_PADDING)
        }
        UiKind::Box { width: Some(width), .. } if width.unit != LengthUnit::Fraction => layout::points(*width, cx),
        UiKind::Box { children, direction, sizing, gap, padding, border, .. } => {
            let content = match direction {
                Direction::Col => stacked(children, cx, window, app),
                Direction::Row => in_line(children, sizing, *gap, cx, window, app),
            };
            content + 2. * padding.max(if *border { 1. } else { 0. })
        }
        UiKind::Row { children, sizing, gap, .. } => in_line(children, sizing, *gap, cx, window, app),
        UiKind::List { .. } | UiKind::ListItem { .. } => text::list_widest(item, cx, window, app),
        UiKind::Table { columns, rows, .. } => media::columns_of(columns, rows, cx, window).most.iter().sum(),
        UiKind::Carousel { children, item_width, gap, .. } => {
            let count = children.len() as f32;
            count * layout::carousel_item(*item_width, cx.width) + (count - 1.).max(0.) * gap
        }
        UiKind::Flashcard { front, back, hint, .. } => {
            drawing::flashcard_widest(&item.id, front, back, hint, cx, window, app)
        }
        UiKind::Math { canvas } | UiKind::Svg { canvas } if told(item) => {
            // A name for each width, as the rows around it ask at theirs: one name would be laid out without end.
            let id = format!("{}~widest-{}", item.id, cx.width);
            drawing::scene(&id, canvas, cx.width, cx.text_size, cx, window, app).map_or(0., |laid| laid.scene.width)
        }
        UiKind::Markdown { .. } => on_one_line(node(item, &cx.within(UNBOUNDED), window, app), window, app),
        UiKind::Timer { .. } | UiKind::Code { .. } => on_one_line(node(item, cx, window, app), window, app),
        UiKind::Map { .. } | UiKind::HtmlView { .. } | UiKind::Divider {} => f32::INFINITY,
        _ if told(item) => f32::INFINITY,
        _ => on_one_line(node(item, cx, window, app), window, app),
    }
}

/// Wider than any line, for prose whose tables are as wide as their cells.
const UNBOUNDED: f32 = 100_000.;

fn stacked(children: &[Arc<UiNode>], cx: &UiCx, window: &mut Window, app: &mut App) -> f32 {
    children
        .iter()
        // A divider is as wide as the rest of its column.
        .filter(|child| !matches!(child.kind, UiKind::Divider {}))
        .map(|child| widest(child, cx, window, app))
        .fold(0., f32::max)
}

fn in_line(
    children: &[Arc<UiNode>],
    sizing: &[Sizing],
    gap: f32,
    cx: &UiCx,
    window: &mut Window,
    app: &mut App,
) -> f32 {
    let widths: f32 = children
        .iter()
        .enumerate()
        .map(|(index, child)| {
            let base = layout::basis_width(&layout::sizing_at(sizing, index), cx);
            base.unwrap_or_else(|| widest(child, cx, window, app))
        })
        .sum();
    widths + gap * children.len().saturating_sub(1) as f32
}

/// How wide an element is with its text on one line, set as the program's is.
pub fn on_one_line(element: impl IntoElement, window: &mut Window, app: &mut App) -> f32 {
    let font = TextStyleRefinement { font_family: Some(UI_FONT.into()), ..Default::default() };
    window.with_text_style(Some(font), |window| {
        let room = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        f32::from(element.into_any_element().layout_as_root(room, window, app).width)
    })
}

#[cfg(test)]
mod tests {
    use super::{Share, shared};

    const TEXT: Share = Share { base: 60., grow: 0., shrink: true };
    const TABLE: Share = Share { base: 240., grow: 0., shrink: true };
    const BADGE: Share = Share { base: 50., grow: 0., shrink: false };
    const HALF: Share = Share { base: 0., grow: 1., shrink: false };

    #[test]
    fn children_keep_their_bases_while_they_fit() {
        assert_eq!(shared(&[TEXT, TABLE], 400., 12., false), [60., 240.]);
    }

    #[test]
    fn what_is_left_goes_to_those_that_grow_by_weight() {
        assert_eq!(shared(&[HALF, HALF], 390., 0., false), [195., 195.]);
        assert_eq!(shared(&[TEXT, HALF, Share { grow: 2., ..HALF }], 390., 15., false), [60., 100., 200.]);
    }

    #[test]
    fn what_is_missing_is_taken_in_proportion_to_the_bases() {
        assert_eq!(shared(&[TEXT, TABLE], 150., 0., false), [30., 120.]);
        assert_eq!(shared(&[BADGE, TEXT, TABLE], 200., 0., false), [50., 30., 120.]);
        assert_eq!(shared(&[BADGE, TABLE], 40., 0., false), [50., 0.]);
    }

    #[test]
    fn each_line_of_a_row_that_wraps_is_shared_out_on_its_own() {
        assert_eq!(shared(&[TEXT, TABLE, HALF], 250., 10., true), [60., 240., 0.]);
        assert_eq!(shared(&[TABLE, HALF, TEXT, HALF], 290., 0., true), [240., 50., 60., 230.]);
        assert_eq!(shared(&[TABLE, TEXT], 120., 0., true), [120., 60.]);
    }
}
