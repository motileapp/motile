//! The selection bar over the words selected in a reply, by where the pointer let go: above the
//! first line when the selection was drawn up or is one line, under the last one when it was drawn
//! down, on the other side when there is no room, inside the reply's column. It goes while the
//! selection is out of sight. `placeSelectionBar` in the Mac's `TranscriptView.swift`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::ui::selection_bar::SelectionBar;

/// How far the bar keeps from the line it is over or under.
const GAP: f32 = 6.;
/// How far it keeps inside the shown part of the transcript.
const MARGIN: f32 = 8.;

/// Where the pointer let go of the selection: in the window as it was let go, then in its row
/// once the row is laid out, so that it scrolls with the row.
#[derive(Clone, Copy)]
pub enum Release {
    InWindow(Point<Pixels>),
    InRow(Point<Pixels>),
}

/// Where the bar goes, `size` large, by the selection's first and last lines and `focus`, where
/// the pointer let go, in the window. `area` is the part of the transcript in sight; when neither
/// side has room the bar keeps beside the line the pointer let go on, inside it. It stays inside
/// the reply's `column`. None while the selection is out of sight.
pub fn place(
    size: Size<Pixels>,
    first: Bounds<Pixels>,
    last: Bounds<Pixels>,
    focus: Point<Pixels>,
    area: Bounds<Pixels>,
    column: Bounds<Pixels>,
) -> Option<Point<Pixels>> {
    if last.bottom() <= area.top() || first.top() >= area.bottom() {
        return None;
    }
    let (gap, margin) = (px(GAP), px(MARGIN));
    let drawn_down = last.top() > first.top() && focus.y >= last.top();
    let line = if drawn_down { last } else { first };
    let above = first.top() - gap - size.height;
    let below = last.bottom() + gap;
    let on_line = if drawn_down { last.top() - gap - size.height } else { first.bottom() + gap };
    let (highest_y, lowest_y) = (area.top() + margin, area.bottom() - margin - size.height);
    let sides = if drawn_down { [below, above] } else { [above, below] };
    let y = sides
        .into_iter()
        .find(|y| *y >= highest_y && *y <= lowest_y)
        .unwrap_or_else(|| on_line.min(lowest_y).max(highest_y));
    let anchor = focus.x.max(line.left()).min(line.right());
    let lowest = (area.left() + margin).max(column.left());
    let highest = (area.right() - margin).min(column.right()) - size.width;
    let x = (anchor - size.width / 2.).min(highest).max(lowest);
    Some(point(x.round(), y.round()))
}

/// A reply's row with the selection bar over the words selected in it, drawn above the rows
/// around it. `area` says where the transcript is in sight, `release` where the pointer let go,
/// and `placed` where the bar went.
pub struct WithSelectionBar {
    row: AnyElement,
    bar: SelectionBar,
    release: Rc<Cell<Release>>,
    area: Rc<dyn Fn(Bounds<Pixels>) -> Bounds<Pixels>>,
    placed: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl WithSelectionBar {
    pub fn new(
        row: AnyElement,
        bar: SelectionBar,
        release: Rc<Cell<Release>>,
        area: Rc<dyn Fn(Bounds<Pixels>) -> Bounds<Pixels>>,
        placed: Rc<Cell<Option<Bounds<Pixels>>>>,
    ) -> Self {
        Self { row, bar, release, area, placed }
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
        let focus = match self.release.get() {
            Release::InWindow(at) => {
                self.release.set(Release::InRow(at - bounds.origin));
                at
            }
            Release::InRow(at) => bounds.origin + at,
        };
        let size = self.bar.size(window);
        // The list holds its state while it prepaints rows, so its viewport comes from the mask it sets.
        let area = (self.area)(window.content_mask().bounds);
        let Some(origin) = place(size, *first, *last, focus, area, bounds) else { return };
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

    fn placed(first: Bounds<Pixels>, last: Bounds<Pixels>, focus: (f32, f32)) -> Option<(f32, f32)> {
        let (area, column) = (rect(0., 100., 800., 600.), rect(100., 0., 600., 4000.));
        let focus = point(px(focus.0), px(focus.1));
        place(BAR, first, last, focus, area, column).map(|at| (f32::from(at.x), f32::from(at.y)))
    }

    #[test]
    fn drawn_up_it_stands_above_the_first_line_by_the_pointer() {
        assert_eq!(placed(rect(300., 400., 400., 20.), rect(100., 440., 50., 20.), (300., 410.)), Some((220., 354.)));
    }

    #[test]
    fn drawn_down_it_stands_under_the_last_line_by_the_pointer() {
        assert_eq!(placed(rect(300., 400., 400., 20.), rect(100., 440., 300., 20.), (420., 450.)), Some((320., 466.)));
    }

    #[test]
    fn on_one_line_it_stands_above_it_by_the_pointer() {
        assert_eq!(placed(rect(300., 400., 200., 20.), rect(300., 400., 200., 20.), (380., 410.)), Some((300., 354.)));
    }

    #[test]
    fn without_room_on_its_side_it_stands_on_the_other() {
        assert_eq!(placed(rect(300., 400., 400., 20.), rect(100., 660., 300., 20.), (400., 670.)), Some((320., 354.)));
        assert_eq!(placed(rect(300., 120., 400., 20.), rect(100., 160., 300., 20.), (300., 130.)), Some((220., 186.)));
    }

    #[test]
    fn without_room_on_either_side_it_keeps_beside_the_line_let_go_on() {
        assert_eq!(placed(rect(300., 120., 400., 20.), rect(100., 660., 300., 20.), (400., 670.)), Some((320., 614.)));
        assert_eq!(placed(rect(300., 120., 400., 20.), rect(100., 660., 300., 20.), (300., 130.)), Some((220., 146.)));
    }

    #[test]
    fn it_keeps_inside_the_column() {
        assert_eq!(placed(rect(300., 400., 400., 20.), rect(100., 440., 50., 20.), (690., 410.)), Some((540., 354.)));
        assert_eq!(placed(rect(100., 400., 400., 20.), rect(100., 440., 50., 20.), (90., 410.)), Some((100., 354.)));
    }

    #[test]
    fn it_goes_while_the_selection_is_out_of_sight() {
        assert_eq!(placed(rect(300., 20., 200., 20.), rect(300., 60., 200., 20.), (300., 70.)), None);
        assert_eq!(placed(rect(300., 720., 200., 20.), rect(300., 760., 200., 20.), (300., 770.)), None);
    }
}
