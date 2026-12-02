//! The maths of the box the screen floats in over the thread: kept inside its room, resized from
//! its edges with the screen's shape kept, and kept per thread as a part of its room.

use serde::{Deserialize, Serialize};

pub const MINIMUM: (f32, f32) = (240., 150.);
/// How far it keeps from the window's edges and the composer.
pub const MARGIN: f32 = 12.;
/// How wide it starts, as a part of the room's width.
const START_SHARE: f32 = 0.4;
/// The shape of a screen that hasn't said its size yet.
pub const DEFAULT_ASPECT: f32 = 16. / 10.;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..*self }
    }

    /// The rect as parts of the room, and back.
    pub fn relative_to(&self, room: Rect) -> Rect {
        Rect::new(
            (self.x - room.x) / room.width,
            (self.y - room.y) / room.height,
            self.width / room.width,
            self.height / room.height,
        )
    }

    pub fn absolute_in(&self, room: Rect) -> Rect {
        Rect::new(
            room.x + self.x * room.width,
            room.y + self.y * room.height,
            self.width * room.width,
            self.height * room.height,
        )
    }
}

/// The edges a drag resizes the box from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Edges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Edges {
    pub const ALL: [Edges; 8] = [
        Edges { top: true, left: false, right: false, bottom: false },
        Edges { bottom: true, left: false, right: false, top: false },
        Edges { left: true, right: false, top: false, bottom: false },
        Edges { right: true, left: false, top: false, bottom: false },
        Edges { top: true, left: true, right: false, bottom: false },
        Edges { top: true, right: true, left: false, bottom: false },
        Edges { bottom: true, left: true, right: false, top: false },
        Edges { bottom: true, right: true, left: false, top: false },
    ];

    pub fn is_corner(&self) -> bool {
        (self.left || self.right) && (self.top || self.bottom)
    }
}

/// The smallest width a box of the shape may have, at least `MINIMUM` both ways.
pub fn minimum_width(aspect: f32) -> f32 {
    MINIMUM.0.max(MINIMUM.1 * aspect)
}

/// The size of the shape, at least the minimum and at most the room, as far as the room allows.
fn fitted(width: f32, room: Rect, aspect: f32) -> (f32, f32) {
    let widest = room.width.min(room.height * aspect).max(1.);
    let width = width.max(minimum_width(aspect)).min(widest);
    (width, width / aspect)
}

/// Where a box starts: in the room's bottom right corner.
pub fn start(room: Rect, aspect: f32) -> Rect {
    let (width, height) = fitted(minimum_width(aspect).max(room.width * START_SHARE), room, aspect);
    Rect::new(room.right() - width, room.bottom() - height, width, height)
}

/// The box moved as little as it takes to be inside the room, and made smaller when it is larger
/// than the room.
pub fn kept(frame: Rect, room: Rect) -> Rect {
    let aspect = if frame.height > 0. { frame.width / frame.height } else { DEFAULT_ASPECT };
    let (width, height) = fitted(frame.width, room, aspect);
    let x = frame.x.max(room.x).min(room.right() - width);
    let y = frame.y.max(room.y).min(room.bottom() - height);
    Rect::new(x, y, width, height)
}

/// The box `start` resized by dragging its `edges` by `(dx, dy)`, with its shape kept and the
/// edges across from them in place, then moved inside the room.
pub fn resized(start: Rect, edges: Edges, (dx, dy): (f32, f32), aspect: f32, room: Rect) -> Rect {
    let grows = [
        edges.right.then_some(dx),
        edges.left.then_some(-dx),
        edges.bottom.then_some(dy * aspect),
        edges.top.then_some(-dy * aspect),
    ];
    let grow = grows.into_iter().flatten().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.);
    let (width, height) = fitted(start.width + grow, room, aspect);
    let x = if edges.left {
        start.right() - width
    } else if edges.right {
        start.x
    } else {
        start.x + (start.width - width) / 2.
    };
    let y = if edges.top {
        start.bottom() - height
    } else if edges.bottom {
        start.y
    } else {
        start.y + (start.height - height) / 2.
    };
    kept(Rect::new(x, y, width, height), room)
}

/// Where a box was left, in the screen's shape, inside the room as it is now.
pub fn placed(saved: Option<Rect>, room: Rect, aspect: f32) -> Rect {
    let Some(saved) = saved else { return start(room, aspect) };
    let frame = saved.absolute_in(room);
    kept(Rect::new(frame.x, frame.y, frame.width, frame.width / aspect), room)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect { x: 12., y: 52., width: 800., height: 500. };

    fn close(a: Rect, b: Rect) -> bool {
        [(a.x, b.x), (a.y, b.y), (a.width, b.width), (a.height, b.height)].iter().all(|(a, b)| (a - b).abs() < 0.01)
    }

    #[test]
    fn a_box_starts_in_the_room_s_bottom_right_corner_in_the_screen_s_shape() {
        let frame = start(ROOM, 16. / 9.);
        assert!(close(frame, Rect::new(492., 372., 320., 180.)), "{frame:?}");
    }

    #[test]
    fn dragging_a_corner_keeps_the_shape_and_the_corner_across() {
        let from = Rect::new(400., 300., 320., 200.);
        let edges = Edges { top: true, left: true, ..Default::default() };
        let frame = resized(from, edges, (-80., -10.), 1.6, ROOM);
        assert!(close(frame, Rect::new(320., 250., 400., 250.)), "{frame:?}");
        assert_eq!((frame.right(), frame.bottom()), (from.right(), from.bottom()));
    }

    #[test]
    fn a_box_is_no_smaller_than_the_minimum_and_no_larger_than_its_room() {
        let from = Rect::new(400., 300., 320., 200.);
        let right = Edges { right: true, ..Default::default() };
        let small = resized(from, right, (-500., 0.), 1.6, ROOM);
        assert!(close(small, Rect::new(400., 325., 240., 150.)), "{small:?}");
        let large = resized(from, right, (2000., 0.), 1.6, ROOM);
        assert!(close(large, Rect::new(12., 52., 800., 500.)), "{large:?}");
    }

    #[test]
    fn a_box_moved_out_of_its_room_stays_inside() {
        let frame = kept(Rect::new(700., -40., 320., 200.), ROOM);
        assert!(close(frame, Rect::new(492., 52., 320., 200.)), "{frame:?}");
    }

    #[test]
    fn a_kept_place_follows_its_room_when_the_window_changes() {
        let frame = Rect::new(412., 252., 320., 200.);
        let saved = frame.relative_to(ROOM);
        let wider = Rect::new(12., 52., 1600., 500.);
        let placed = placed(Some(saved), wider, 1.6);
        assert!(close(placed, Rect::new(812., 152., 640., 400.)), "{placed:?}");
    }
}
