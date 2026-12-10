//! The canvas's shapes in world points: cards as rounded rectangles, links as paths of straight
//! runs with rounded bends, their heads, and the distances and crossings hit testing needs.

use kurbo::{Point, Rect, RoundedRect, Shape, Vec2};

use crate::render::openui::canvas::PathBuilder;

/// A card's sizes are whole cells of the canvas's grid, so that a card on it fills its cells. Every
/// card is as tall, whatever it knows of its machine and its links.
pub const CARD_WIDTH: f64 = 220.0;
pub const CARD_HEIGHT: f64 = 120.0;
pub const CARD_RADIUS: f64 = 12.0;

/// A card `height` tall centred on `center`, grown by `grow` (1 is its own size) and by `outset`
/// points around.
pub fn card(center: Point, height: f64, grow: f64, outset: f64) -> RoundedRect {
    let size = (CARD_WIDTH * grow + outset * 2.0, height * grow + outset * 2.0);
    Rect::from_center_size(center, size).to_rounded_rect(CARD_RADIUS * grow + outset)
}

fn radius(shape: &RoundedRect) -> f64 {
    shape.radii().top_left
}

/// The point of the card's border nearest to `p`, from inside or out.
pub fn border_point(shape: &RoundedRect, p: Point) -> Point {
    let rect = shape.rect();
    let r = radius(shape);
    let inner = rect.inset(-r);
    let clamped = Point::new(p.x.clamp(inner.x0, inner.x1), p.y.clamp(inner.y0, inner.y1));
    let away = p - clamped;
    if away.hypot() > 1e-9 {
        return clamped + away.normalize() * r;
    }
    let sides = [(p.x - rect.x0, 0), (rect.x1 - p.x, 1), (p.y - rect.y0, 2), (rect.y1 - p.y, 3)];
    let nearest = sides.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0, |side| side.1);
    match nearest {
        0 => Point::new(rect.x0, p.y),
        1 => Point::new(rect.x1, p.y),
        2 => Point::new(p.x, rect.y0),
        _ => Point::new(p.x, rect.y1),
    }
}

/// How far `p` is from the card: 0 inside it.
pub fn distance_to_card(shape: &RoundedRect, p: Point) -> f64 {
    if shape.contains(p) {
        return 0.0;
    }
    (border_point(shape, p) - p).hypot()
}

/// A side of a card.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    /// The way out of the card through it.
    pub fn out(self) -> Vec2 {
        match self {
            Side::Left => Vec2::new(-1.0, 0.0),
            Side::Right => Vec2::new(1.0, 0.0),
            Side::Top => Vec2::new(0.0, -1.0),
            Side::Bottom => Vec2::new(0.0, 1.0),
        }
    }

    /// Whether it runs across, so that what leaves it goes up or down.
    pub fn across(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }
}

/// How round a link's bends are.
pub const CORNER: f64 = 8.0;

/// A link's path: straight runs across and up and down, from its first point to its last, drawn
/// with its bends rounded.
#[derive(Clone, PartialEq, Debug)]
pub struct Route {
    pub points: Vec<Point>,
    /// Each bend's radius, at most half the runs either side of it.
    pub radii: Vec<f64>,
}

impl Route {
    /// Through `points`, without repeated points or bends that go straight on.
    pub fn new(points: Vec<Point>) -> Route {
        let mut kept: Vec<Point> = Vec::with_capacity(points.len());
        for point in points {
            if kept.last().is_some_and(|last| (*last - point).hypot() < 1e-6) {
                continue;
            }
            if let [.., a, b] = kept.as_slice()
                && (*b - *a).cross(point - *b).abs() < 1e-6
                && (*b - *a).dot(point - *b) >= 0.0
            {
                kept.pop();
            }
            kept.push(point);
        }
        if kept.len() == 1 {
            kept.push(kept[0]);
        }
        let radii = vec![CORNER; kept.len() - 2];
        Route { points: kept, radii }
    }

    /// The left of the way it goes, on screen.
    fn left(a: Point, b: Point) -> Vec2 {
        let way = way(a, b);
        Vec2::new(way.y, -way.x)
    }

    /// Beside it, `by` to its left (to its right when negative), its bends about the same middles so
    /// that it stays parallel: tighter inside a turn, wider outside.
    pub fn offset(&self, by: f64) -> Route {
        if by == 0.0 {
            return self.clone();
        }
        let lefts: Vec<Vec2> = self.segments().map(|(a, b)| Route::left(a, b)).collect();
        let mut points = vec![self.start() + lefts[0] * by];
        let mut radii = Vec::new();
        for (i, window) in self.points.windows(3).enumerate() {
            let (a, v, b) = (window[0], window[1], window[2]);
            points.push(v + lefts[i] * by + lefts[i + 1] * by);
            let bend = self.radii[i].min((v - a).hypot() / 2.0).min((b - v).hypot() / 2.0);
            let turn = way(v, b).dot(lefts[i]);
            radii.push((bend - by * turn).max(0.5));
        }
        points.push(self.end() + lefts[lefts.len() - 1] * by);
        Route { points, radii }
    }

    fn segments(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.points.windows(2).map(|pair| (pair[0], pair[1]))
    }

    pub fn length(&self) -> f64 {
        self.segments().map(|(a, b)| (b - a).hypot()).sum()
    }

    pub fn start(&self) -> Point {
        self.points[0]
    }

    pub fn end(&self) -> Point {
        self.points[self.points.len() - 1]
    }

    /// The point `t` of the way along.
    pub fn point(&self, t: f64) -> Point {
        let mut left = self.length() * t.clamp(0.0, 1.0);
        for (a, b) in self.segments() {
            let length = (b - a).hypot();
            if left <= length && length > 0.0 {
                return a.lerp(b, left / length);
            }
            left -= length;
        }
        self.end()
    }

    /// From `t0` to `t1` of the way along, its bends as they were; backwards when `t1` comes first.
    pub fn trimmed(&self, t0: f64, t1: f64) -> Route {
        if t1 < t0 {
            return self.trimmed(t1, t0).reversed();
        }
        let total = self.length().max(1e-9);
        let (from, to) = (t0.clamp(0.0, 1.0) * total, t1.clamp(0.0, 1.0) * total);
        let mut points = vec![self.point(t0)];
        let mut radii = Vec::new();
        let mut walked = 0.0;
        for (i, (a, b)) in self.segments().enumerate() {
            walked += (b - a).hypot();
            if walked > from + 1e-9 && walked < to - 1e-9 {
                points.push(b);
                radii.push(self.radii.get(i).copied().unwrap_or(CORNER));
            }
        }
        points.push(self.point(t1));
        Route { points, radii }
    }

    /// Through `map` of each point, its bends scaled by `scale`. Points that land on one another are
    /// one, as a run of no length has no way to bend from.
    pub fn mapped(&self, map: impl Fn(Point) -> Point, scale: f64) -> Route {
        let mut kept: Vec<(Point, f64)> = Vec::with_capacity(self.points.len());
        for (i, point) in self.points.iter().enumerate() {
            let at = map(*point);
            if kept.last().is_some_and(|(last, _)| *last == at) {
                continue;
            }
            let radius = i.checked_sub(1).and_then(|bend| self.radii.get(bend)).copied().unwrap_or(CORNER);
            kept.push((at, radius * scale));
        }
        if kept.len() == 1 {
            kept.push(kept[0]);
        }
        let radii = kept[1..kept.len() - 1].iter().map(|(_, radius)| *radius).collect();
        Route { points: kept.into_iter().map(|(point, _)| point).collect(), radii }
    }

    pub fn reversed(&self) -> Route {
        Route { points: self.points.iter().rev().copied().collect(), radii: self.radii.iter().rev().copied().collect() }
    }

    pub fn distance(&self, p: Point) -> f64 {
        self.segments().map(|(a, b)| segment_distance(p, a, b)).fold(f64::MAX, f64::min)
    }

    /// Whether the segment from `p` to `q` crosses it.
    pub fn crosses(&self, p: Point, q: Point) -> bool {
        self.segments().any(|(a, b)| segments_cross(p, q, a, b))
    }

    /// Whether any of it, short of its ends, passes through `rect`.
    pub fn passes_through(&self, rect: &RoundedRect) -> bool {
        let length = self.length();
        let samples = (length / 4.0).ceil().max(2.0) as usize;
        (1..samples).any(|i| rect.contains(self.point(i as f64 / samples as f64)))
    }

    pub fn bounds(&self) -> Rect {
        self.points.iter().fold(Rect::from_points(self.start(), self.start()), |bounds, p| bounds.union_pt(*p))
    }

    /// Its middle, and the way it goes there.
    pub fn middle(&self) -> (Point, Vec2) {
        let middle = self.point(0.5);
        let half = self.length() / 2.0;
        let mut walked = 0.0;
        for (a, b) in self.segments() {
            walked += (b - a).hypot();
            if walked >= half && (b - a).hypot() > 0.0 {
                return (middle, (b - a).normalize());
            }
        }
        (middle, Vec2::new(1.0, 0.0))
    }

    /// The radius its bend at `points[i + 1]` is drawn with: its own, no more than half the runs
    /// either side.
    fn bend(&self, i: usize) -> f64 {
        let (a, v, b) = (self.points[i], self.points[i + 1], self.points[i + 2]);
        self.radii.get(i).copied().unwrap_or(CORNER).min((v - a).hypot() / 2.0).min((b - v).hypot() / 2.0)
    }

    /// Its straight runs and the quarter circles of its rounded bends, in order, as drawn.
    pub fn pieces(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut from = self.start();
        for (i, window) in self.points.windows(3).enumerate() {
            let (a, v, b) = (window[0], window[1], window[2]);
            let (into, out) = (way(a, v), way(v, b));
            let r = if into.cross(out).abs() > 1e-9 { self.bend(i) } else { 0.0 };
            let (enter, leave) = (v - into * r, v + out * r);
            pieces.push(Piece::Run(from, enter));
            if r > 1e-9 {
                let center = enter + out * r;
                let start = (enter - center).atan2();
                let sweep = std::f64::consts::FRAC_PI_2 * into.cross(out).signum();
                pieces.push(Piece::Bend { center, radius: r, start, sweep });
            }
            from = leave;
        }
        pieces.push(Piece::Run(from, self.end()));
        pieces
    }

    /// Its length as drawn, bends rounded.
    pub fn drawn_length(&self) -> f64 {
        self.pieces().iter().map(Piece::length).sum()
    }

    /// The point `along` its drawn length, and the way it goes there.
    pub fn drawn_at(&self, along: f64) -> (Point, Vec2) {
        let mut left = along.max(0.0);
        let pieces = self.pieces();
        for piece in &pieces {
            let length = piece.length();
            if left <= length && length > 1e-9 {
                return piece.at(left / length);
            }
            left -= length;
        }
        pieces.last().map_or((self.end(), Vec2::new(1.0, 0.0)), |piece| piece.at(1.0))
    }

    /// Appends it to `path`, its bends rounded by `CORNER`, less where a run is short.
    pub fn append(&self, path: &mut PathBuilder) {
        const KAPPA: f64 = 0.552_284_749_830_793_6;
        let start = self.start();
        path.move_to(start.x, start.y);
        for (i, window) in self.points.windows(3).enumerate() {
            let (a, v, b) = (window[0], window[1], window[2]);
            let r = self.bend(i);
            let (into, out) = (way(a, v), way(v, b));
            let (enter, leave) = (v - into * r, v + out * r);
            path.line_to(enter.x, enter.y);
            let (c1, c2) = (enter + into * r * KAPPA, leave - out * r * KAPPA);
            path.cubic_to(c1.x, c1.y, c2.x, c2.y, leave.x, leave.y);
        }
        let end = self.end();
        path.line_to(end.x, end.y);
    }
}

/// A part of a route as drawn: a straight run, or a bend's arc about `center`, from the angle
/// `start` turning by `sweep`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Piece {
    Run(Point, Point),
    Bend { center: Point, radius: f64, start: f64, sweep: f64 },
}

impl Piece {
    pub fn length(&self) -> f64 {
        match *self {
            Piece::Run(a, b) => (b - a).hypot(),
            Piece::Bend { radius, sweep, .. } => radius * sweep.abs(),
        }
    }

    /// The point `t` of the way along it, and the way it goes there.
    pub fn at(&self, t: f64) -> (Point, Vec2) {
        match *self {
            Piece::Run(a, b) => (a.lerp(b, t), way(a, b)),
            Piece::Bend { center, radius, start, sweep } => {
                let angle = start + sweep * t;
                let (sin, cos) = angle.sin_cos();
                (center + Vec2::new(cos, sin) * radius, Vec2::new(-sin, cos) * sweep.signum())
            }
        }
    }
}

/// The way from `a` to `b`, a unit long; none between points that are one, which have no way.
fn way(a: Point, b: Point) -> Vec2 {
    let run = b - a;
    let length = run.hypot();
    if length < 1e-9 {
        return Vec2::ZERO;
    }
    run / length
}

pub fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let t = if ab.hypot2() < 1e-12 { 0.0 } else { ((p - a).dot(ab) / ab.hypot2()).clamp(0.0, 1.0) };
    (p - a.lerp(b, t)).hypot()
}

pub fn segments_cross(p: Point, q: Point, a: Point, b: Point) -> bool {
    let side = |o: Point, x: Point, y: Point| (x - o).cross(y - o);
    let (d1, d2) = (side(a, b, p), side(a, b, q));
    let (d3, d4) = (side(p, q, a), side(p, q, b));
    d1 * d2 <= 0.0 && d3 * d4 <= 0.0 && !(d1 == 0.0 && d2 == 0.0)
}

/// A cubic ease out, from 0 to 1.
pub fn ease_out(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}
