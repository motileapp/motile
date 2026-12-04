//! Routing links as React Flow's smooth steps: out of the side of a card that faces the other one,
//! into the other's facing side, square to both, in straight runs across and up and down.

use kurbo::{Point, Rect};

use super::geometry::{Route, Side};

/// How far from a top or bottom side's corners its ports keep.
const INSET_ACROSS: f64 = 12.0;
/// How far from a left or right side's corners.
const INSET_DOWN: f64 = 6.0;
/// How far apart the outer lanes of neighbouring connections on a side keep, where it has room.
pub const PORT_GAP: f64 = 18.0;

/// The sides two boxes face each other by: top and bottom when they are further apart up and down
/// than across.
pub fn facing(a: Rect, b: Rect) -> (Side, Side) {
    let across = (b.x0 - a.x1).max(a.x0 - b.x1);
    let down = (b.y0 - a.y1).max(a.y0 - b.y1);
    match down > across {
        true if b.center().y >= a.center().y => (Side::Bottom, Side::Top),
        true => (Side::Top, Side::Bottom),
        false => across_facing(a, b),
    }
}

/// The left and right sides two boxes face each other by.
pub fn across_facing(a: Rect, b: Rect) -> (Side, Side) {
    if b.center().x >= a.center().x { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) }
}

/// The top and bottom sides two boxes face each other by.
pub fn down_facing(a: Rect, b: Rect) -> (Side, Side) {
    if b.center().y >= a.center().y { (Side::Bottom, Side::Top) } else { (Side::Top, Side::Bottom) }
}

/// Where ports can sit along `side` of `rect`: from and to, in x for a top or bottom side, in y
/// for a left or right one.
pub fn span(rect: Rect, side: Side) -> (f64, f64) {
    match side.across() {
        true => (rect.x0 + INSET_ACROSS, rect.x1 - INSET_ACROSS),
        false => (rect.y0 + INSET_DOWN, rect.y1 - INSET_DOWN),
    }
}

/// The point of `side` of `rect` at `along`.
pub fn anchor(rect: Rect, side: Side, along: f64) -> Point {
    match side {
        Side::Left => Point::new(rect.x0, along),
        Side::Right => Point::new(rect.x1, along),
        Side::Top => Point::new(along, rect.y0),
        Side::Bottom => Point::new(along, rect.y1),
    }
}

/// The middle of `side`.
pub fn middle(rect: Rect, side: Side) -> Point {
    let (from, to) = span(rect, side);
    anchor(rect, side, (from + to) / 2.0)
}

/// Where along their facing sides two boxes' ends can be level, `inset` in from where both sides'
/// ports may go: from and to; none when the sides don't overlap that far.
pub fn overlap(a: Rect, from: Side, b: Rect, to: Side, inset: f64) -> Option<(f64, f64)> {
    let (span_a, span_b) = (span(a, from), span(b, to));
    let (low, high) = (span_a.0.max(span_b.0) + inset, span_a.1.min(span_b.1) - inset);
    (low <= high).then_some((low, high))
}

/// Where along their facing sides two boxes' ends would be level, so that what joins them runs
/// straight: between their middles, where the sides overlap by `inset` more than its lanes reach;
/// none when they don't.
pub fn straight(a: Rect, from: Side, b: Rect, to: Side, inset: f64) -> Option<f64> {
    let (low, high) = overlap(a, from, b, to, inset)?;
    let middles = if from.across() { (a.center().x + b.center().x) / 2.0 } else { (a.center().y + b.center().y) / 2.0 };
    Some(middles.clamp(low, high))
}

/// The ends of a link alone on both its sides: level with each other where the sides overlap, so
/// that it runs straight, else their middles.
pub fn level(a: Rect, from: Side, b: Rect, to: Side) -> [Point; 2] {
    match straight(a, from, b, to, 0.0) {
        Some(along) => [anchor(a, from, along), anchor(b, to, along)],
        None => [middle(a, from), middle(b, to)],
    }
}

/// From `start`, leaving through `from`, to `end`: one straight run when they are level, else an S
/// whose middle run lies `share` of the way across the gap.
pub fn step(start: Point, from: Side, end: Point, share: f64) -> Route {
    if from.across() {
        if (start.x - end.x).abs() < 0.5 {
            return Route::new(vec![start, Point::new(start.x, end.y)]);
        }
        let y = start.y + (end.y - start.y) * share;
        return Route::new(vec![start, Point::new(start.x, y), Point::new(end.x, y), end]);
    }
    if (start.y - end.y).abs() < 0.5 {
        return Route::new(vec![start, Point::new(end.x, start.y)]);
    }
    let x = start.x + (end.x - start.x) * share;
    Route::new(vec![start, Point::new(x, start.y), Point::new(x, end.y), end])
}

/// An L out of `from` and into `to`, a side the other way, when its bend lies outside both.
pub fn ell(start: Point, from: Side, end: Point, to: Side) -> Option<Route> {
    if from.across() == to.across() {
        return None;
    }
    let corner = if from.across() { Point::new(start.x, end.y) } else { Point::new(end.x, start.y) };
    let outward = (corner - start).dot(from.out()) > 1.0 && (corner - end).dot(to.out()) > 1.0;
    outward.then(|| Route::new(vec![start, corner, end]))
}

/// Whether going out of `from` at `start` heads towards `end`.
pub fn ahead(start: Point, from: Side, end: Point) -> bool {
    (end - start).dot(from.out()) > 1.0
}

/// Out of `from` a little, along `line` (a y for a link that leaves across, an x for one that
/// leaves up or down) around what lies between, and into `to`.
pub fn around(start: Point, from: Side, end: Point, to: Side, line: f64) -> Route {
    const LEAD: f64 = 16.0;
    let (out, into) = (start + from.out() * LEAD, end + to.out() * LEAD);
    let (turn, back) = match from.across() {
        true => (Point::new(line, out.y), Point::new(line, into.y)),
        false => (Point::new(out.x, line), Point::new(into.x, line)),
    };
    Route::new(vec![start, out, turn, back, into, end])
}
