//! A bot's face: its shape's outline and two eyes looking to the side, on a 24-unit grid, which every
//! client strokes alike in the bot's colour.
//!
//! The cloud's outline is Lucide's, under the licence in `LICENSE-lucide`, with its right puff
//! larger than Lucide's, so that it stays clear of the eyes under it.

use std::f64::consts::{PI, TAU};

use kurbo::{Arc, BezPath, Ellipse, PathEl, Point, RoundedRect, Shape};
use motile_protocol::wire::BotShape;
use serde::{Deserialize, Serialize};

/// The side of the square a face is drawn in.
pub const GRID: f64 = 24.0;
/// The width of its lines, which grows with the face.
pub const STROKE: f64 = 2.0;
/// How far the right eye is from the left one.
const EYES_APART: f64 = 3.4;
const TOLERANCE: f64 = 0.01;

/// How to draw a face in a square of `size` × `size`: stroke `body` and `eyes` with `stroke`, round
/// caps and joins, in the bot's colour, and fill nothing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FaceDrawing {
    pub size: f64,
    pub stroke: f64,
    pub body: Vec<Segment>,
    pub eyes: [Eye; 2],
}

/// A piece of an outline, in the grid's units with y going down.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Segment {
    Move { x: f64, y: f64 },
    Line { x: f64, y: f64 },
    Quad { x1: f64, y1: f64, x: f64, y: f64 },
    Cubic { x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64 },
    Close,
}

/// A line from (`x`, `top`) down to (`x`, `bottom`), which round caps make a short pill.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub x: f64,
    pub top: f64,
    pub bottom: f64,
}

pub fn drawing(shape: BotShape) -> FaceDrawing {
    let (body, [x, top, height]) = outline(shape);
    let eye = |x: f64| Eye { x, top, bottom: round(top + height) };
    FaceDrawing { size: GRID, stroke: STROKE, body: segments(&body), eyes: [eye(x), eye(round(x + EYES_APART))] }
}

/// The drawing of the shape a face is named by, "cloud", as JSON, for what draws a bot's face
/// without the core running, as an Android phone's notification of a push does. A shape this core
/// doesn't know is a circle.
pub fn drawing_json(shape: &str) -> String {
    let shape = serde_json::from_value(serde_json::Value::String(shape.into())).unwrap_or_default();
    serde_json::to_string(&drawing(shape)).unwrap_or_default()
}

/// The shape's outline, and its eyes as `[x of the left eye, top, height]`.
fn outline(shape: BotShape) -> (BezPath, [f64; 3]) {
    match shape {
        BotShape::Circle => (kurbo::Circle::new((12.0, 12.0), 10.0).to_path(TOLERANCE), [14.0, 11.2, 3.4]),
        BotShape::Blob => {
            let ellipse = Ellipse::new((12.0, 12.5), (10.0, 8.3), (-10f64).to_radians());
            (ellipse.to_path(TOLERANCE), [13.8, 10.6, 3.2])
        }
        BotShape::Square => (RoundedRect::new(2.0, 2.0, 22.0, 22.0, 6.0).to_path(TOLERANCE), [14.0, 10.8, 3.6]),
        BotShape::Pill => (RoundedRect::new(2.0, 6.0, 22.0, 18.0, 6.0).to_path(TOLERANCE), [14.6, 10.3, 3.4]),
        // A cone whose sides swell out, so that its eyes stay clear of them.
        BotShape::Triangle => (
            svg("M12 2.5C14.6 2.5 19.8 10.5 21.1 17.8Q21.67 21 18.8 21H5.2Q2.33 21 2.9 17.8C4.2 10.5 9.4 2.5 12 2.5Z"),
            [12.6, 13.9, 3.0],
        ),
        // A house: upright walls under a pointed roof.
        BotShape::Home => {
            let corners =
                [((12.0, 2.5), 3.0), ((21.5, 10.5), 2.5), ((21.5, 21.5), 4.5), ((2.5, 21.5), 4.5), ((2.5, 10.5), 2.5)]
                    .map(|(corner, radius)| (Point::from(corner), radius));
            (rounded_corners(&corners), [14.0, 12.8, 3.4])
        }
        BotShape::Hexagon => {
            let corner = |index: usize| {
                let angle = std::f64::consts::FRAC_PI_3 * index as f64 - std::f64::consts::FRAC_PI_2;
                Point::new(12.0 + 10.5 * angle.cos(), 12.0 + 10.5 * angle.sin())
            };
            let corners: Vec<Point> = (0..6).map(corner).collect();
            (rounded_polygon(&corners, 3.0), [13.8, 10.8, 3.6])
        }
        BotShape::Cloud => (svg("M16 19H9a7 7 0 1 1 4.9-12H16a6 6 0 1 1 0 12Z"), [12.8, 12.6, 3.0]),
        BotShape::Drop => (drop(), [14.0, 12.9, 3.4]),
        // A domed head over a hem that waves.
        BotShape::Ghost => {
            (svg("M2.5 12.5A9.5 9.5 0 0 1 21.5 12.5V21Q18.333 19 15.167 21T8.833 21T2.5 21Z"), [14.0, 11.6, 3.4])
        }
        // A sheet leaning to the left, its top left and bottom right corners curled.
        BotShape::Scroll => {
            let corners = [(2.0, 2.0), (22.0, 2.0), (20.0, 17.2), (22.0, 22.0), (2.0, 22.0), (4.0, 6.8)];
            (arc_corners(&corners.map(Point::from), 4.0), [14.0, 10.8, 3.6])
        }
        // A square whose sides pinch in at the middle.
        BotShape::Spool => {
            let corners = [(0.5, 2.0), (23.5, 2.0), (19.9, 12.0), (23.5, 22.0), (0.5, 22.0), (4.1, 12.0)];
            (arc_corners(&corners.map(Point::from), 4.0), [12.6, 10.8, 3.6])
        }
    }
}

/// A circle 20 across whose top is drawn up to a point at (12, 2) and whose lower half is squashed
/// to 7.5 tall. Its curvature only grows from where the sides turn out under the tip to the widest
/// points, and only shrinks from there to the bottom, so that no bend or flat shows anywhere.
fn drop() -> BezPath {
    let (tip_across, tip_down): (f64, f64) = (1.25, 3.0);
    let above = 5.75;
    let bottom: f64 = 6.0;
    // A cubic's curvature where it meets a point is 2/3 · |a × b| / |a|³, `a` the handle from that
    // point and `b` the step on to the next control point. At the right side that is
    // 2/3 · (10 − tip_across) / above² above it and 2/3 · (10 − bottom) / below² under it, which
    // `below` makes the same.
    let below = above * ((10.0 - bottom) / (10.0 - tip_across)).sqrt();
    let mut path = BezPath::new();
    path.move_to((12.0, 2.0));
    path.curve_to((12.0 + tip_across, 2.0 + tip_down), (22.0, 14.5 - above), (22.0, 14.5));
    path.curve_to((22.0, 14.5 + below), (12.0 + bottom, 22.0), (12.0, 22.0));
    path.curve_to((12.0 - bottom, 22.0), (2.0, 14.5 + below), (2.0, 14.5));
    path.curve_to((2.0, 14.5 - above), (12.0 - tip_across, 2.0 + tip_down), (12.0, 2.0));
    path.close_path();
    path
}

fn svg(path: &str) -> BezPath {
    BezPath::from_svg(path).unwrap_or_default()
}

/// A polygon whose corners are rounded with a curve that starts and ends `radius` along its sides.
fn rounded_polygon(corners: &[Point], radius: f64) -> BezPath {
    let corners: Vec<(Point, f64)> = corners.iter().map(|&corner| (corner, radius)).collect();
    rounded_corners(&corners)
}

/// A polygon whose corners are each rounded with a curve that starts and ends its own radius
/// along its sides.
fn rounded_corners(corners: &[(Point, f64)]) -> BezPath {
    let toward = |from: Point, to: Point, radius: f64| from + (to - from).normalize() * radius;
    let count = corners.len();
    let around = |index: usize| {
        let (corner, radius) = corners[index % count];
        let before = toward(corner, corners[(index + count - 1) % count].0, radius);
        let after = toward(corner, corners[(index + 1) % count].0, radius);
        (corner, before, after)
    };
    let mut path = BezPath::new();
    path.move_to(around(0).2);
    for index in 1..=count {
        let (corner, before, after) = around(index);
        path.line_to(before);
        path.quad_to(corner, after);
    }
    path.close_path();
    path
}

/// A polygon whose corners are each rounded with an arc of `radius`, as a design tool rounds a
/// path's corners: an arc that would run past half of a side it touches is made smaller to fit.
fn arc_corners(corners: &[Point], radius: f64) -> BezPath {
    let count = corners.len();
    let mut path = BezPath::new();
    for index in 0..count {
        let corner = corners[index];
        let (before, after) = (corners[(index + count - 1) % count] - corner, corners[(index + 1) % count] - corner);
        let (toward_before, toward_after) = (before.normalize(), after.normalize());
        let half = toward_before.dot(toward_after).clamp(-1.0, 1.0).acos() / 2.0;
        let along = (radius / half.tan()).min(before.hypot().min(after.hypot()) / 2.0);
        let radius = along * half.tan();
        let (start, end) = (corner + toward_before * along, corner + toward_after * along);
        let center = corner + (toward_before + toward_after).normalize() * (radius / half.sin());
        let start_angle = (start - center).atan2();
        let sweep = ((end - center).atan2() - start_angle + PI).rem_euclid(TAU) - PI;
        if index == 0 {
            path.move_to(start);
        } else {
            path.line_to(start);
        }
        for element in Arc::new(center, (radius, radius), start_angle, sweep, 0.0).append_iter(TOLERANCE) {
            path.push(element);
        }
    }
    path.close_path();
    path
}

fn segments(path: &BezPath) -> Vec<Segment> {
    let point = |point: Point| (round(point.x), round(point.y));
    path.elements()
        .iter()
        .map(|element| match *element {
            PathEl::MoveTo(to) => {
                let (x, y) = point(to);
                Segment::Move { x, y }
            }
            PathEl::LineTo(to) => {
                let (x, y) = point(to);
                Segment::Line { x, y }
            }
            PathEl::QuadTo(control, to) => {
                let ((x1, y1), (x, y)) = (point(control), point(to));
                Segment::Quad { x1, y1, x, y }
            }
            PathEl::CurveTo(first, second, to) => {
                let ((x1, y1), (x2, y2), (x, y)) = (point(first), point(second), point(to));
                Segment::Cubic { x1, y1, x2, y2, x, y }
            }
            PathEl::ClosePath => Segment::Close,
        })
        .collect()
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The furthest the outline reaches each way: left, top, right, bottom.
    fn reach(drawing: &FaceDrawing) -> [f64; 4] {
        let mut path = BezPath::new();
        for segment in &drawing.body {
            match *segment {
                Segment::Move { x, y } => path.move_to((x, y)),
                Segment::Line { x, y } => path.line_to((x, y)),
                Segment::Quad { x1, y1, x, y } => path.quad_to((x1, y1), (x, y)),
                Segment::Cubic { x1, y1, x2, y2, x, y } => path.curve_to((x1, y1), (x2, y2), (x, y)),
                Segment::Close => path.close_path(),
            }
        }
        let bounds = path.bounding_box();
        [bounds.x0, bounds.y0, bounds.x1, bounds.y1].map(|edge| (edge * 10.0).round() / 10.0)
    }

    #[test]
    fn each_shape_is_one_closed_outline_inside_the_grid_with_its_eyes_inside_it() {
        for shape in BotShape::ALL {
            let face = drawing(shape);
            let [left, top, right, bottom] = reach(&face);
            assert!(left >= 1.0 && top >= 1.0 && right <= 23.0 && bottom <= 23.0, "{shape:?} {:?}", reach(&face));
            assert!(matches!(face.body.first(), Some(Segment::Move { .. })), "{shape:?}");
            assert_eq!(face.body.iter().filter(|segment| matches!(segment, Segment::Move { .. })).count(), 1);
            for eye in face.eyes {
                assert!(left < eye.x && eye.x < right && top < eye.top && eye.bottom < bottom, "{shape:?}");
            }
            assert_eq!(round(face.eyes[1].x - face.eyes[0].x), EYES_APART);
        }
    }

    #[test]
    fn the_reference_shapes_reach_where_they_are_drawn() {
        assert_eq!(reach(&drawing(BotShape::Circle)), [2.0, 2.0, 22.0, 22.0]);
        assert_eq!(reach(&drawing(BotShape::Square)), [2.0, 2.0, 22.0, 22.0]);
        assert_eq!(reach(&drawing(BotShape::Pill)), [2.0, 6.0, 22.0, 18.0]);
        assert_eq!(reach(&drawing(BotShape::Cloud)), [2.0, 5.0, 22.0, 19.0]);
        assert_eq!(reach(&drawing(BotShape::Drop)), [2.0, 2.0, 22.0, 22.0]);
        assert_eq!(reach(&drawing(BotShape::Scroll)), [2.6, 2.0, 21.4, 22.0]);
        assert_eq!(reach(&drawing(BotShape::Spool)), [2.1, 2.0, 21.9, 22.0]);
        assert_eq!(
            drawing(BotShape::Circle).eyes,
            [Eye { x: 14.0, top: 11.2, bottom: 14.6 }, Eye { x: 17.4, top: 11.2, bottom: 14.6 }]
        );
    }

    #[test]
    fn the_drop_bends_alike_either_side_of_its_widest_points() {
        let curves: Vec<[Point; 4]> = {
            let mut from = Point::ZERO;
            let mut curves = Vec::new();
            for segment in drawing(BotShape::Drop).body {
                match segment {
                    Segment::Move { x, y } => from = Point::new(x, y),
                    Segment::Cubic { x1, y1, x2, y2, x, y } => {
                        let to = Point::new(x, y);
                        curves.push([from, Point::new(x1, y1), Point::new(x2, y2), to]);
                        from = to;
                    }
                    _ => {}
                }
            }
            curves
        };
        // The curvature where a cubic meets its first point.
        let bend = |[start, first, second, _]: [Point; 4]| {
            let (handle, step) = (first - start, second - first);
            2.0 / 3.0 * handle.cross(step).abs() / handle.hypot().powi(3)
        };
        let reversed = |[a, b, c, d]: [Point; 4]| [d, c, b, a];
        for (into, out_of) in [(curves[0], curves[1]), (curves[2], curves[3])] {
            assert!((bend(reversed(into)) - bend(out_of)).abs() < 1e-3, "{into:?} {out_of:?}");
        }
    }

    #[test]
    fn a_face_is_drawn_by_its_shapes_name_and_an_unknown_one_as_a_circle() {
        let json = |shape| serde_json::from_str::<FaceDrawing>(&drawing_json(shape)).unwrap();
        assert_eq!(json("cloud"), drawing(BotShape::Cloud));
        assert_eq!(json("star"), drawing(BotShape::Circle));
    }

    #[test]
    fn a_rounded_corner_starts_and_ends_its_radius_along_the_sides() {
        let face = drawing(BotShape::Home);
        let Some(Segment::Move { x, y }) = face.body.first().copied() else { panic!("an outline starts with a move") };
        let toward = Point::new(21.5, 10.5) - Point::new(12.0, 2.5);
        let expected = Point::new(12.0, 2.5) + toward.normalize() * 3.0;
        assert_eq!((x, y), (round(expected.x), round(expected.y)));
        assert_eq!(face.body.iter().filter(|segment| matches!(segment, Segment::Quad { .. })).count(), 5);
    }
}
