//! The selection bar over the words selected in a reply: above the selection's first line, or
//! under its last one when the top of the transcript leaves no room above, inside the reply's
//! column. It goes while the selection is out of sight. `placeSelectionBar` in the Mac's
//! `TranscriptView.swift`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::ui::selection_bar::SelectionBar;

/// How far the bar keeps from the line it is over or under.
const GAP: f32 = 6.;
/// How far it keeps inside the shown part of the transcript.
const MARGIN: f32 = 8.;

/// Where the bar goes, `size` large, by the selection's first and last lines in the window: in
/// the middle above the first line, or under the last one when there is no room above it in
/// `area`, the part of the transcript in sight, or else at the top of `area`. It stays inside the
/// reply's `column`. None while the selection is out of sight.
pub fn place(
    size: Size<Pixels>,
    first: Bounds<Pixels>,
    last: Bounds<Pixels>,
    area: Bounds<Pixels>,
    column: Bounds<Pixels>,
) -> Option<Point<Pixels>> {
    if last.bottom() <= area.top() || first.top() >= area.bottom() {
        return None;
    }
    let (gap, margin) = (px(GAP), px(MARGIN));
    let above = first.top() - gap - size.height;
    let below = last.bottom() + gap;
    let (line, y) = if above >= area.top() + margin {
        (first, above)
    } else if below + size.height <= area.bottom() - margin {
        (last, below)
    } else {
        (first, area.top() + margin)
    };
    let lowest = (area.left() + margin).max(column.left());
    let highest = (area.right() - margin).min(column.right()) - size.width;
    let x = (line.center().x - size.width / 2.).min(highest).max(lowest);
    Some(point(x.round(), y.round()))
}

/// A reply's row with the selection bar over the words selected in it, drawn above the rows
/// around it. `area` says where the transcript is in sight, and `placed` where the bar went.
pub struct WithSelectionBar {
    row: AnyElement,
    bar: SelectionBar,
    area: Rc<dyn Fn() -> Bounds<Pixels>>,
    placed: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl WithSelectionBar {
    pub fn new(
        row: AnyElement,
        bar: SelectionBar,
        area: Rc<dyn Fn() -> Bounds<Pixels>>,
        placed: Rc<Cell<Option<Bounds<Pixels>>>>,
    ) -> Self {
        Self { row, bar, area, placed }
    }
}

impl IntoElement for WithSelectionBar {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for WithSelectionBar {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        (self.row.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        crate::ui::rich_text::note_selectable();
        self.row.prepaint(window, cx);
        let lines = crate::ui::rich_text::selected_lines(cx);
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else { return };
        let size = self.bar.size(window);
        let Some(origin) = place(size, *first, *last, (self.area)(), bounds) else { return };
        self.placed.set(Some(Bounds::new(origin, size)));
        window.defer_draw(self.bar.clone().into_any_element(), origin, 0, None);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.row.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::place;
    use gpui_kit::{Bounds, Pixels, Size, point, px, size};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    const BAR: Size<Pixels> = Size { width: px(160.), height: px(40.) };

    fn placed(first: Bounds<Pixels>, last: Bounds<Pixels>) -> Option<(f32, f32)> {
        let (area, column) = (rect(0., 100., 800., 600.), rect(100., 0., 600., 4000.));
        place(BAR, first, last, area, column).map(|at| (f32::from(at.x), f32::from(at.y)))
    }

    #[test]
    fn the_bar_stands_in_the_middle_above_the_first_line() {
        assert_eq!(placed(rect(300., 400., 200., 20.), rect(100., 440., 50., 20.)), Some((320., 354.)));
    }

    #[test]
    fn without_room_above_it_stands_under_the_last_line_in_its_middle() {
        assert_eq!(placed(rect(300., 120., 200., 20.), rect(100., 160., 100., 20.)), Some((100., 186.)));
    }

    #[test]
    fn without_room_above_or_below_it_keeps_to_the_top() {
        assert_eq!(placed(rect(300., 120., 200., 20.), rect(100., 680., 100., 20.)), Some((320., 108.)));
    }

    #[test]
    fn it_keeps_inside_the_column() {
        assert_eq!(placed(rect(640., 400., 60., 20.), rect(640., 400., 60., 20.)), Some((540., 354.)));
    }

    #[test]
    fn it_goes_while_the_selection_is_out_of_sight() {
        assert_eq!(placed(rect(300., 20., 200., 20.), rect(300., 60., 200., 20.)), None);
        assert_eq!(placed(rect(300., 720., 200., 20.), rect(300., 760., 200., 20.)), None);
    }
}
