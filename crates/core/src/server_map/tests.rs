use std::collections::BTreeSet;

use kurbo::{Point, Vec2};
use serde_json::{Value, json};

use super::canvas::{Canvas, Gesture, on_grid};
use kurbo::Rect;

use super::canvas::Canvas as Engine;
use super::geometry::{self, Route, Side};
use super::route;
use super::{server_map_json, sessions};
use crate::render::openui::canvas::PathBuilder;

const NOW: f64 = 1_000_000.0;

/// A canvas driven through its JSON, its clock moved by hand.
struct Board {
    id: u64,
    time: f64,
}

fn servers() -> Value {
    json!([
        { "id": "s", "name": "studio", "platform": "macos", "online": true },
        { "id": "w", "name": "workshop", "platform": "linux", "online": true },
        { "id": "l", "name": "lab", "platform": "linux", "online": true },
    ])
}

/// studio left, workshop right, lab below between them.
fn map() -> Value {
    json!({ "positions": { "s": [-200.0, 0.0], "w": [200.0, 0.0], "l": [0.0, 200.0] }, "changed_at": 5.0 })
}

fn links(frame: &Value) -> BTreeSet<(String, String)> {
    frame["changes"]["links"]
        .as_array()
        .expect("the frame changes the links")
        .iter()
        .map(|link| (link["from"].as_str().unwrap().to_owned(), link["to"].as_str().unwrap().to_owned()))
        .collect()
}

fn both(a: &str, b: &str) -> BTreeSet<(String, String)> {
    BTreeSet::from([(a.to_owned(), b.to_owned()), (b.to_owned(), a.to_owned())])
}

impl Board {
    fn open(servers: Value, links: Value, extra: Value) -> (Board, Value) {
        let mut open = json!({
            "op": "open", "width": 800, "height": 600, "appearance": "dark", "servers": servers, "links": links,
            "map": map(), "time": 0.0, "now": NOW,
        });
        open.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        let frame: Value = serde_json::from_str(&server_map_json(&open.to_string())).unwrap();
        let mut board = Board { id: frame["id"].as_u64().unwrap(), time: 0.0 };
        let frame = board.settle();
        (board, frame)
    }

    fn standard() -> Board {
        Board::open(servers(), json!([]), json!({})).0
    }

    fn ask(&mut self, mut op: Value) -> Value {
        self.time += 1.0 / 60.0;
        let fields = op.as_object_mut().unwrap();
        fields.insert("id".into(), json!(self.id));
        fields.insert("time".into(), json!(self.time));
        fields.insert("now".into(), json!(NOW));
        serde_json::from_str(&server_map_json(&op.to_string())).unwrap()
    }

    fn settle(&mut self) -> Value {
        let mut frame = Value::Null;
        for _ in 0..240 {
            frame = self.ask(json!({ "op": "tick" }));
        }
        frame
    }

    fn with<R>(&self, read: impl FnOnce(&Canvas) -> R) -> R {
        read(&sessions().lock().unwrap_or_else(std::sync::PoisonError::into_inner)[&self.id])
    }

    fn view(&self, world: Point) -> Point {
        self.with(|canvas| canvas.view_of(world))
    }

    fn pointer(&mut self, phase: &str, world: Point, extra: Value) -> Value {
        let at = self.view(world);
        let mut op = json!({ "op": "pointer", "phase": phase, "x": at.x, "y": at.y });
        op.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        self.ask(op)
    }

    /// Down at `from`, through `through`, up at the last; every frame on the way.
    fn drag(&mut self, from: Point, through: &[Point], extra: Value) -> Vec<Value> {
        let mut frames = vec![self.pointer("down", from, extra.clone())];
        for point in through {
            frames.push(self.pointer("move", *point, extra.clone()));
        }
        frames.push(self.pointer("up", *through.last().unwrap_or(&from), extra));
        frames
    }

    fn click(&mut self, at: Point, extra: Value) -> Value {
        self.drag(at, &[], extra).pop().unwrap()
    }

    fn command(&mut self, command: Value) -> Value {
        self.ask(json!({ "op": "command", "command": command }))
    }

    fn key(&mut self, key: &str, modifiers: Value) -> Value {
        self.ask(json!({ "op": "key", "key": key, "modifiers": modifiers }))
    }

    /// studio and workshop linked both ways by a drag from studio's handle onto workshop's "Both
    /// ways" pill.
    fn linked() -> Board {
        let mut board = Board::standard();
        board.pointer("down", Point::new(-INNER, 0.0), json!({}));
        board.pointer("move", Point::new(200.0, 10.0), json!({}));
        let pill = board
            .with(|canvas| canvas.drop_pills(canvas.card("s").unwrap(), canvas.card("w").unwrap(), None).both_ways);
        board.pointer("move", pill.center(), json!({}));
        board.pointer("up", pill.center(), json!({}));
        board.settle();
        board
    }

    fn line(&self, from: &str, to: &str) -> Route {
        self.with(|canvas| {
            canvas.lines().into_iter().find(|line| line.from == from && line.to == to).expect("the line").route
        })
    }

    fn link_set(&self) -> BTreeSet<(String, String)> {
        self.with(|canvas| canvas.links.clone())
    }
}

fn square(route: &Route) -> bool {
    route.points.windows(2).all(|pair| pair[0].x == pair[1].x || pair[0].y == pair[1].y)
}

fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

/// Half a card's width, and where studio's right edge and workshop's left edge lie in `map`.
const HALF: f64 = geometry::CARD_WIDTH / 2.0;
const INNER: f64 = 200.0 - HALF;

fn rect_at(x: f64, y: f64) -> Rect {
    Rect::from_center_size(p(x, y), (geometry::CARD_WIDTH, geometry::CARD_HEIGHT))
}

#[test]
fn a_pair_leaves_and_enters_the_sides_that_face_each_other_in_straight_runs() {
    let a = rect_at(0.0, 0.0);
    let level = rect_at(400.0, 0.0);
    assert_eq!(route::facing(a, level), (Side::Right, Side::Left));
    let [start, end] = route::level(a, Side::Right, level, Side::Left);
    assert_eq!(route::step(start, Side::Right, end, 0.5).points, vec![p(HALF, 0.0), p(400.0 - HALF, 0.0)]);

    let nudged = rect_at(400.0, 20.0);
    let [start, end] = route::level(a, Side::Right, nudged, Side::Left);
    let straight = route::step(start, Side::Right, end, 0.5);
    assert_eq!(straight.points, vec![p(HALF, 10.0), p(400.0 - HALF, 10.0)], "level enough runs straight");

    let below = rect_at(250.0, 300.0);
    assert_eq!(route::facing(a, below), (Side::Bottom, Side::Top));
    let [start, end] = route::level(a, Side::Bottom, below, Side::Top);
    let s = route::step(start, Side::Bottom, end, 0.5);
    assert_eq!(
        s.points,
        vec![p(0.0, 60.0), p(0.0, 150.0), p(250.0, 150.0), p(250.0, 240.0)],
        "an S, its middle halfway"
    );

    let left = rect_at(-500.0, -120.0);
    assert_eq!(route::facing(a, left), (Side::Left, Side::Right));
    let [start, end] = route::level(a, Side::Left, left, Side::Right);
    let s = route::step(start, Side::Left, end, 0.5);
    assert!(s.points.len() == 4 && square(&s) && s.points[1].x == (start.x + end.x) / 2.0);

    let above = rect_at(0.0, -200.0);
    assert_eq!(route::facing(a, above), (Side::Top, Side::Bottom));
    let [start, end] = route::level(a, Side::Top, above, Side::Bottom);
    assert_eq!(route::step(start, Side::Top, end, 0.5).points, vec![p(0.0, -60.0), p(0.0, -140.0)]);
}

#[test]
fn a_two_way_pair_is_two_lanes_fourteen_points_apart_whose_bends_stay_parallel() {
    let middle = Route::new(vec![p(0.0, 0.0), p(100.0, 0.0), p(100.0, 200.0), p(200.0, 200.0)]);
    let right = middle.offset(-3.0);
    assert_eq!(
        right.points,
        vec![p(0.0, 3.0), p(97.0, 3.0), p(97.0, 203.0), p(200.0, 203.0)],
        "on the right of its way"
    );
    assert_eq!(right.radii, vec![5.0, 11.0], "tighter inside a turn, wider outside");
    let back = middle.reversed().offset(-3.0);
    assert_eq!(back.points, vec![p(200.0, 197.0), p(103.0, 197.0), p(103.0, -3.0), p(0.0, -3.0)]);
    assert_eq!(back.radii, vec![5.0, 11.0]);

    let positions =
        json!({ "positions": { "s": [-300.0, -150.0], "w": [300.0, 150.0], "l": [0.0, 600.0] }, "changed_at": 5.0 });
    let pair = json!([{ "from": "s", "to": "w" }, { "from": "w", "to": "s" }]);
    let (board, _) = Board::open(servers(), pair, json!({ "map": positions }));
    let (there, back) = (board.line("s", "w"), board.line("w", "s"));
    let middle = board.with(|canvas| canvas.wires()[0].route.clone());
    assert!(middle.points.len() > 2, "it bends: {:?}", middle.points);
    assert_eq!(there.points.len(), back.points.len());
    for (a, b) in there.points.windows(2).zip(back.points.windows(2).rev()) {
        let way = (a[1] - a[0]).normalize();
        let apart = (b[0] - a[0]).cross(way).abs();
        assert!((apart - 9.0).abs() < 1e-6, "the lanes' runs 9 apart: {a:?} {b:?}");
    }
    for (radius, middle) in there.radii.iter().zip(&middle.radii) {
        assert!(
            (radius - (middle.max(10.0) - 4.5)).abs() < 1e-6 || (radius - (middle.max(10.0) + 4.5)).abs() < 1e-6,
            "concentric bends"
        );
    }

    let one = json!([{ "from": "s", "to": "w" }]);
    let (board, _) = Board::open(servers(), one, json!({ "map": positions }));
    let middle = board.with(|canvas| canvas.wires()[0].route.clone());
    assert_eq!(board.line("s", "w").points, middle.points, "a one-way pair runs on its middle");
}

#[test]
fn a_route_measures_along_its_runs_and_rounds_its_bends() {
    let route = Route::new(vec![p(0.0, 0.0), p(50.0, 0.0), p(50.0, 100.0), p(100.0, 100.0)]);
    assert_eq!(route.length(), 200.0);
    assert_eq!(route.point(0.5), p(50.0, 50.0));
    assert_eq!(route.middle().1, kurbo::Vec2::new(0.0, 1.0));
    assert_eq!(route.trimmed(0.0, 0.25).end(), p(50.0, 0.0));
    assert_eq!(route.trimmed(0.75, 0.5).points, vec![p(50.0, 100.0), p(50.0, 50.0)], "backwards");
    assert!(route.distance(p(53.0, 2.0)) < 6.0);
    assert!(route.crosses(p(25.0, -10.0), p(25.0, 10.0)));
    assert!(!route.crosses(p(70.0, -10.0), p(70.0, 10.0)));

    let mut path = PathBuilder::new(kurbo::Affine::IDENTITY);
    route.append(&mut path);
    let path = path.finish().unwrap();
    assert_eq!(path.verbs, "MLCLCL");
    assert_eq!(&path.points[2..4], &[42.0, 0.0], "the bend starts a corner's radius early");
    let mut short = PathBuilder::new(kurbo::Affine::IDENTITY);
    Route::new(vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 100.0)]).append(&mut short);
    assert_eq!(&short.finish().unwrap().points[2..4], &[5.0, 0.0], "a short run takes a smaller radius");
}

/// The travelling dots in `color`: radius 2 at the frame's zoom.
fn dots(frame: &Value, color: &str) -> Vec<Point> {
    let r = 2.0 * frame["zoom"].as_f64().unwrap();
    frame["scene"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| {
            item["kind"] == "circle" && item["fill"] == color && (item["r"].as_f64().unwrap() - r).abs() < 0.01
        })
        .map(|item| p(item["cx"].as_f64().unwrap(), item["cy"].as_f64().unwrap()))
        .collect()
}

/// The dots of `color` on the lane from (`x0`, `y`) to (`x1`, `y`) (on the pixel grid, within half a
/// point), by where they are along it.
fn dots_on(frame: &Value, color: &str, y: f64, x0: f64, x1: f64) -> Vec<f64> {
    let mut xs: Vec<f64> = dots(frame, color)
        .into_iter()
        .filter(|at| (at.y - y).abs() <= 0.5 && (x0..=x1).contains(&at.x))
        .map(|at| at.x)
        .collect();
    xs.sort_by(f64::total_cmp);
    xs
}

#[test]
fn dots_travel_from_output_to_input_faster_and_denser_in_use_and_stand_still_with_reduced_motion() {
    let (mut board, frame) = Board::open(servers(), json!([{ "from": "s", "to": "w" }]), json!({}));
    let (start, end) = (board.view(p(-INNER, 0.0)), board.view(p(INNER, 0.0)));
    let before = dots_on(&frame, "muted-foreground", start.y, start.x, end.x);
    assert!((4..=6).contains(&before.len()), "about every 28 points: {before:?}");
    assert!(before.iter().all(|x| x - start.x >= 9.0 - 0.01 && end.x - x >= 9.0 - 0.01), "none against the ends");
    assert_eq!(frame["animating"], true);
    let later = board.ask(json!({ "op": "tick" }));
    let after = dots_on(&later, "muted-foreground", start.y, start.x, end.x);
    let shift = (after[after.len() / 2] - before[before.len() / 2]).rem_euclid(28.0);
    assert!((shift - 24.0 / 60.0).abs() < 0.02, "towards the input at 24 points a second: {shift}");

    let busy = json!([{ "from": "s", "to": "w", "agents": 2 }]);
    let used = board.ask(json!({ "op": "update", "activity": busy }));
    let dense = dots_on(&used, "primary", start.y, start.x, end.x);
    assert!(dense.len() > before.len(), "denser in use");
    assert!(
        !used["scene"]["items"].as_array().unwrap().iter().any(|item| item["kind"] == "text" && item["text"] == "2"),
        "no badge counts the agents"
    );
    let next = board.ask(json!({ "op": "tick" }));
    let moved = dots_on(&next, "primary", start.y, start.x, end.x);
    let shift = (moved[moved.len() / 2] - dense[dense.len() / 2]).rem_euclid(18.0);
    assert!((shift - 70.0 / 60.0).abs() < 0.02, "faster in use: {shift}");

    board.ask(json!({ "op": "update", "reduce_motion": true, "activity": [] }));
    let still = board.settle();
    let still_later = board.ask(json!({ "op": "tick" }));
    assert_eq!(
        dots_on(&still, "muted-foreground", start.y, start.x, end.x),
        dots_on(&still_later, "muted-foreground", start.y, start.x, end.x)
    );
    assert_eq!(still_later["animating"], false, "nothing moves");
}

#[test]
fn the_dots_of_a_pair_go_opposite_ways() {
    let (mut board, frame) =
        Board::open(servers(), json!([{ "from": "s", "to": "w" }, { "from": "w", "to": "s" }]), json!({}));
    let (start, end) = (board.view(p(-INNER, 0.0)), board.view(p(INNER, 0.0)));
    let later = board.ask(json!({ "op": "tick" }));
    let shift = |y: f64| {
        let (before, after) = (
            dots_on(&frame, "muted-foreground", y, start.x, end.x),
            dots_on(&later, "muted-foreground", y, start.x, end.x),
        );
        (after[after.len() / 2] - before[before.len() / 2] + 14.0).rem_euclid(28.0) - 14.0
    };
    assert!(
        shift(start.y + 4.5) > 0.0 && shift(start.y - 4.5) < 0.0,
        "studio → workshop below, workshop → studio above"
    );
}

/// The drawn path of a scene's item, flattened to segments.
fn flattened(item: &Value) -> Vec<(Point, Point)> {
    let points: Vec<f64> = item["points"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let mut path = kurbo::BezPath::new();
    let mut at = points.chunks(2).map(|pair| p(pair[0], pair[1]));
    for verb in item["verbs"].as_str().unwrap().chars() {
        match verb {
            'M' => path.move_to(at.next().unwrap()),
            'L' => path.line_to(at.next().unwrap()),
            'C' => path.curve_to(at.next().unwrap(), at.next().unwrap(), at.next().unwrap()),
            _ => {}
        }
    }
    let mut segments = Vec::new();
    let mut last = Point::ORIGIN;
    kurbo::flatten(path.iter(), 0.01, |element| match element {
        kurbo::PathEl::MoveTo(point) => last = point,
        kurbo::PathEl::LineTo(point) => {
            segments.push((last, point));
            last = point;
        }
        _ => {}
    });
    segments
}

#[test]
fn every_dot_sits_on_its_drawn_lane_round_the_bends_too() {
    let apart =
        json!({ "positions": { "s": [-300.0, -150.0], "w": [300.0, 150.0], "l": [0.0, 600.0] }, "changed_at": 5.0 });
    let pair = json!([{ "from": "s", "to": "w" }, { "from": "w", "to": "s" }]);
    let (mut board, _) = Board::open(servers(), pair, json!({ "map": apart }));
    let mut on_bends = 0;
    for _ in 0..90 {
        let frame = board.ask(json!({ "op": "tick" }));
        let items = frame["scene"]["items"].as_array().unwrap();
        let lanes: Vec<Vec<(Point, Point)>> = items
            .iter()
            .filter(|item| item["kind"] == "path" && item["stroke"]["color"] == "muted-strongest-foreground")
            .map(flattened)
            .collect();
        assert_eq!(lanes.len(), 2);
        for at in dots(&frame, "muted-foreground") {
            let (distance, along) = lanes
                .iter()
                .flatten()
                .map(|(a, b)| (geometry::segment_distance(at, *a, *b), (*b - *a).normalize()))
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .unwrap();
            assert!(distance <= 0.5, "{at:?} is {distance} off its lane");
            on_bends += usize::from(along.x.abs() > 0.05 && along.y.abs() > 0.05);
        }
    }
    assert!(on_bends > 0, "some went round a bend");
}

#[test]
fn pairs_on_one_side_spread_along_it_in_the_order_of_the_cards_at_their_other_ends() {
    let spread =
        json!({ "positions": { "s": [0.0, 0.0], "w": [-300.0, 250.0], "l": [300.0, 250.0] }, "changed_at": 5.0 });
    let links = json!([{ "from": "s", "to": "w" }, { "from": "s", "to": "l" }]);
    let (board, _) = Board::open(servers(), links, json!({ "map": spread }));
    let (to_workshop, to_lab) = (board.line("s", "w").start(), board.line("s", "l").start());
    assert!(to_workshop != to_lab, "never from the same point");
    if to_workshop.y == to_lab.y {
        assert!(to_workshop.x < to_lab.x, "on one side, the one to the left card leaves further left");
    }
    assert!(board.with(|canvas| canvas.lines().iter().all(|line| square(&line.route))));
    let (beside, crossings) = clashes(&routed(&board));
    assert!(beside.is_empty() && crossings == 0);
}

#[test]
fn a_route_steps_around_a_card_in_its_way() {
    let in_a_row =
        json!({ "positions": { "s": [-300.0, 0.0], "w": [300.0, 0.0], "l": [0.0, 0.0] }, "changed_at": 5.0 });
    let (board, _) = Board::open(servers(), json!([{ "from": "s", "to": "w" }]), json!({ "map": in_a_row }));
    let route = board.line("s", "w");
    assert!(!route.passes_through(&geometry::card(p(0.0, 0.0), geometry::CARD_HEIGHT, 1.0, 0.0)), "{:?}", route.points);
    assert!(square(&route));
}

#[test]
fn a_click_on_a_bend_selects_that_lane_and_a_cut_through_one_lane_removes_it_alone() {
    let apart =
        json!({ "positions": { "s": [-300.0, -150.0], "w": [300.0, 150.0], "l": [0.0, 600.0] }, "changed_at": 5.0 });
    let (mut board, _) = Board::open(
        servers(),
        json!([{ "from": "s", "to": "w" }, { "from": "w", "to": "s" }]),
        json!({ "map": apart }),
    );
    let on_bend = |route: &Route| {
        let mut along = 0.0;
        for piece in route.pieces() {
            if let geometry::Piece::Bend { .. } = piece {
                return route.drawn_at(along + piece.length() / 2.0).0;
            }
            along += piece.length();
        }
        panic!("a bend: {:?}", route.points)
    };
    let selected = board.click(on_bend(&board.line("s", "w")), json!({}));
    assert_eq!(selected["selection"]["link"], json!(["s", "w"]));
    assert_eq!(board.with(|canvas| canvas.selected_link.clone()), Some(("s".to_owned(), "w".to_owned())));
    let other = board.click(on_bend(&board.line("w", "s")), json!({}));
    assert_eq!(other["selection"]["link"], json!(["s", "w"]), "the pair's bar");
    assert_eq!(
        board.with(|canvas| canvas.selected_link.clone()),
        Some(("w".to_owned(), "s".to_owned())),
        "the other lane"
    );

    let lane = board.line("s", "w");
    let (a, b) = (lane.points[0], lane.points[1]);
    let middle = a.midpoint(b);
    let across = kurbo::Vec2::new(-(b - a).normalize().y, (b - a).normalize().x);
    let modifiers = json!({ "modifiers": { "ctrl": true } });
    let frames = board.drag(middle - across * 4.0, &[middle, middle + across * 4.0], modifiers);
    assert_eq!(links(frames.last().unwrap()), BTreeSet::from([("w".to_owned(), "s".to_owned())]), "only the lane cut");
}

#[test]
fn opening_fits_the_cards_and_says_how_to_start_while_nothing_is_linked() {
    let (_, frame) = Board::open(servers(), json!([]), json!({}));
    assert_eq!(frame["zoom"], 1.0);
    assert_eq!(frame["hint"]["empty"], false);
    assert_eq!(frame["hint"]["text"], "Drag between servers to connect them");
    assert_eq!(frame["animating"], true, "the ghost arc goes on");
    assert!(frame["scene"]["items"].as_array().unwrap().iter().any(|item| item["kind"] == "icon"));
    let names: Vec<&str> =
        frame["scene"]["items"].as_array().unwrap().iter().filter_map(|item| item["text"].as_str()).collect();
    assert!(names.contains(&"studio") && names.contains(&"Idle"));
    assert_eq!(frame["pairs"].as_array().unwrap().len(), 3);
    assert_eq!(frame["pairs"][0]["direction"], "off");

    let (_, alone) = Board::open(json!([{ "id": "s", "name": "studio" }]), json!([]), json!({}));
    assert_eq!(alone["hint"], json!({ "text": "Add another server to connect them", "empty": true }));
    assert!(alone["scene"]["items"].as_array().unwrap().is_empty());
}

#[test]
fn a_line_from_an_output_snaps_within_32_points_of_a_card_and_links_that_way_on_release() {
    let mut board = Board::standard();
    let down = board.pointer("down", Point::new(-INNER, 0.0), json!({}));
    assert_eq!(down["cursor"], "crosshair");
    let far = board.pointer("move", Point::new(200.0 - HALF - 40.0, 0.0), json!({}));
    assert_eq!(far["haptic"], Value::Null, "40 points off doesn't snap");
    let near = board.pointer("move", Point::new(200.0 - HALF - 30.0, 0.0), json!({}));
    assert_eq!(near["haptic"], "snap");
    let still = board.pointer("move", Point::new(200.0 - HALF - 28.0, 2.0), json!({}));
    assert_eq!(still["haptic"], Value::Null, "the snap is felt once");
    let up = board.pointer("up", Point::new(200.0 - HALF - 28.0, 2.0), json!({}));
    assert_eq!(links(&up), BTreeSet::from([("s".to_owned(), "w".to_owned())]));
    assert_eq!(up["haptic"], "link");
    assert_eq!(up["toast"]["text"], "studio now controls workshop");
    assert_eq!(up["toast"]["undo"], true);
    assert_eq!(up["animating"], true, "it draws itself in");
    assert_eq!(up["pairs"][0]["direction"], "a_to_b");

    let undone = board.command(json!({ "name": "undo" }));
    assert!(links(&undone).is_empty());
    let redone = board.key("z", json!({ "cmd": true, "shift": true }));
    assert_eq!(links(&redone), BTreeSet::from([("s".to_owned(), "w".to_owned())]));
    assert_eq!(redone["handled"], true);
}

#[test]
fn a_line_let_go_away_from_a_card_springs_back_and_changes_nothing() {
    let mut board = Board::standard();
    let frames = board.drag(Point::new(-INNER, 0.0), &[Point::new(0.0, -150.0)], json!({}));
    let up = frames.last().unwrap();
    assert_eq!(up["changes"], Value::Null);
    assert_eq!(up["animating"], true);
    board.settle();
    assert!(board.with(|canvas| canvas.retract.is_none()));
}

#[test]
fn option_dragging_a_card_draws_a_line_and_a_selection_draws_one_from_each_card() {
    let mut board = Board::standard();
    let frames =
        board.drag(Point::new(-200.0, 0.0), &[Point::new(0.0, 190.0)], json!({ "modifiers": { "alt": true } }));
    assert_eq!(links(frames.last().unwrap()), BTreeSet::from([("s".to_owned(), "l".to_owned())]));

    let mut board = Board::standard();
    board.click(Point::new(-200.0, 10.0), json!({}));
    board.click(Point::new(0.0, 200.0), json!({ "modifiers": { "shift": true } }));
    let selected = board.ask(json!({ "op": "tick" }));
    assert_eq!(selected["selection"]["cards"], json!(["s", "l"]));
    assert_eq!(selected["toolbar"]["items"][0]["command"]["name"], "link_selected");
    let frames = board.drag(Point::new(-INNER, 0.0), &[Point::new(150.0, 0.0)], json!({}));
    let up = frames.last().unwrap();
    let expected = BTreeSet::from([("s".to_owned(), "w".to_owned()), ("l".to_owned(), "w".to_owned())]);
    assert_eq!(links(up), expected);
    assert_eq!(up["toast"]["text"], "Connected 2 servers to workshop");
}

#[test]
fn a_selected_line_deletes_alone_and_its_end_drags_to_another_card() {
    let mut board = Board::linked();
    let middle = board.line("s", "w").point(0.5);
    board.click(middle, json!({}));
    let deleted = board.key("delete", json!({}));
    assert_eq!(links(&deleted), BTreeSet::from([("w".to_owned(), "s".to_owned())]));
    assert_eq!(deleted["toast"]["text"], "studio no longer controls workshop");
    board.command(json!({ "name": "undo" }));
    board.settle();

    let handle = Engine::end_handle(&board.line("s", "w"), true);
    let frames = board.drag(handle, &[p(100.0, 100.0), p(10.0, 210.0)], json!({}));
    let mut expected = BTreeSet::from([("w".to_owned(), "s".to_owned()), ("s".to_owned(), "l".to_owned())]);
    assert_eq!(links(frames.last().unwrap()), expected);
    assert!(frames.iter().any(|frame| frame["haptic"] == "snap"));
    board.settle();

    let handle = Engine::end_handle(&board.line("w", "s"), false);
    let frames = board.drag(handle, &[p(300.0, -200.0)], json!({}));
    expected.remove(&("w".to_owned(), "s".to_owned()));
    assert_eq!(links(frames.last().unwrap()), expected, "dropped on the background, it goes");
}

#[test]
fn a_line_dropped_on_a_body_links_that_way_and_on_the_both_ways_pill_both_ways() {
    let mut board = Board::standard();
    board.pointer("down", p(-INNER, 0.0), json!({}));
    let body = board.pointer("move", p(200.0, 10.0), json!({}));
    let texts = |frame: &Value| -> Vec<String> {
        frame["scene"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["text"].as_str().map(str::to_owned))
            .collect()
    };
    assert!(texts(&body).contains(&"Both ways".to_owned()), "the pill offers both ways");
    let glyph = |name: &str| crate::render::openui::tree::icons::glyph(name).unwrap().glyph;
    let icons: Vec<&str> =
        body["scene"]["items"].as_array().unwrap().iter().filter_map(|item| item["glyph"].as_str()).collect();
    assert!(icons.contains(&glyph("arrow-right-left").as_str()), "with a Lucide arrow");
    assert!(
        body["scene"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["text"].as_str())
            .all(|text| !text.contains(['→', '⇄', '←'])),
        "no arrow characters in drawn text"
    );
    let (pills, workshop) = board.with(|canvas| {
        let workshop = canvas.card("w").unwrap();
        (canvas.drop_pills(canvas.card("s").unwrap(), workshop, None), workshop.shape(0.0).rect())
    });
    let pill = pills.both_ways;
    assert!(pill.y1 <= workshop.y0, "above workshop: {pill:?}");
    let middle = (pills.one_way.x0 + pills.both_ways.x1) / 2.0;
    assert!((middle - workshop.center().x).abs() < 0.5, "centred on workshop: {middle} {workshop:?}");
    let ring = |frame: &Value| {
        let items = frame["scene"]["items"].as_array().unwrap();
        items.iter().any(|item| item["stroke"]["color"] == "primary" && item["stroke"]["width"] == 2.5)
    };
    board.settle();
    assert!(ring(&board.ask(json!({ "op": "tick" }))), "on the card's body, the card lights up");
    let on_pill = board.pointer("move", pill.center(), json!({}));
    board.settle();
    let on_pill_settled = board.ask(json!({ "op": "tick" }));
    assert!(ring(&on_pill_settled), "on the pill, the card stays lit");
    assert_eq!(on_pill["haptic"], "snap", "from the body to the pill snaps again");
    let up = board.pointer("up", pill.center(), json!({}));
    assert_eq!(links(&up), both("s", "w"));
    assert_eq!(up["toast"]["text"], "Connected studio and workshop");

    let frames = board.drag(p(0.0, 144.0), &[p(0.0, 100.0), p(-200.0, 10.0)], json!({}));
    assert_eq!(
        links(frames.last().unwrap()),
        both("s", "w").into_iter().chain([("l".to_owned(), "s".to_owned())]).collect()
    );
}

#[test]
fn a_cut_lights_the_links_it_crosses_and_removes_them_on_release() {
    let mut board = Board::linked();
    board.command(json!({ "name": "link_to", "from": "l", "to": "w" }));
    board.settle();
    let modifiers = json!({ "modifiers": { "ctrl": true } });
    let frames = board.drag(Point::new(0.0, -80.0), &[Point::new(0.0, -30.0), Point::new(0.0, 60.0)], modifiers);
    let moving = &frames[frames.len() - 2];
    assert!(moving["scene"]["items"].as_array().unwrap().iter().any(|item| item["stroke"]["color"] == "destructive"));
    let up = frames.last().unwrap();
    assert_eq!(links(up), both("l", "w"));
    assert_eq!((up["haptic"].as_str(), up["toast"]["text"].as_str()), (Some("cut"), Some("Cut 2 connections")));

    board.settle();
    let scissors = board.command(json!({ "name": "tool", "tool": "cut" }));
    assert_eq!(scissors["tool"], "cut");
    let middle = board.with(|canvas| canvas.wires()[0].route.clone());
    let run = middle.points.windows(2).max_by(|x, y| (x[1] - x[0]).hypot().total_cmp(&(y[1] - y[0]).hypot())).unwrap();
    let (at, way) = (run[0].midpoint(run[1]), (run[1] - run[0]).normalize());
    let across = kurbo::Vec2::new(-way.y, way.x) * 20.0;
    let frames = board.drag(at - across, &[at, at + across], json!({ "touch": true }));
    assert!(links(frames.last().unwrap()).is_empty(), "both of lab and workshop's lanes cut");
}

#[test]
fn moving_a_card_back_and_forth_keeps_its_links() {
    let mut board = Board::linked();
    let mut x = -200.0;
    let mut path = Vec::new();
    for turn in 0..6 {
        let way = if turn % 2 == 0 { 1.0 } else { -1.0 };
        for _ in 0..3 {
            x += way * 20.0;
            path.push(Point::new(x, 5.0));
        }
    }
    path.push(Point::new(x, 65.0));
    let frames = board.drag(Point::new(-200.0, 5.0), &path, json!({}));
    assert!(frames.iter().all(|frame| frame["changes"]["links"].is_null()));
    assert_eq!(board.link_set(), both("s", "w"));
}

#[test]
fn a_slow_drag_moves_the_card_without_unlinking_and_sends_the_places_once_it_ends() {
    let mut board = Board::linked();
    let path: Vec<Point> = (1..=20).map(|i| Point::new(-200.0, i as f64 * 5.0)).collect();
    let frames = board.drag(Point::new(-200.0, 0.0), &path, json!({}));
    assert!(frames[..frames.len() - 1].iter().all(|frame| frame["changes"].is_null()));
    let up = frames.last().unwrap();
    assert_eq!(up["changes"]["links"], Value::Null);
    assert_eq!(up["changes"]["map"]["positions"]["s"], json!([-200.0, 100.0]), "its middle on the grid");
    assert!(up["changes"]["map"]["changed_at"].as_f64().unwrap() >= NOW);
    assert_eq!(board.link_set(), both("s", "w"));
}

#[test]
fn selecting_a_link_shows_its_bar_whose_choices_and_delete_change_it() {
    let mut board = Board::linked();
    let middle = board.line("s", "w").point(0.5);
    let frame = board.click(middle, json!({}));
    let bar = &frame["toolbar"]["link"];
    assert_eq!((bar["a"].as_str(), bar["b"].as_str(), bar["direction"].as_str()), (Some("s"), Some("w"), Some("both")));
    assert_eq!(bar["choices"][0]["title"], "Only studio controls workshop");
    assert_eq!((bar["a_name"].as_str(), bar["b_name"].as_str()), (Some("studio"), Some("workshop")));

    let one_way = board.command(bar["choices"][0]["command"].clone());
    assert_eq!(links(&one_way), BTreeSet::from([("s".to_owned(), "w".to_owned())]));
    assert_eq!(one_way["toolbar"]["link"]["direction"], "a_to_b");
    let deleted = board.key("backspace", json!({}));
    assert!(links(&deleted).is_empty());
    assert_eq!(deleted["toolbar"]["link"], Value::Null);
    assert_eq!(deleted["toast"]["text"], "studio no longer controls workshop");
}

#[test]
fn keys_select_delete_clear_and_link_from_a_focused_card() {
    let mut board = Board::linked();
    let all = board.key("a", json!({ "cmd": true }));
    assert_eq!(all["selection"]["cards"], json!(["s", "w", "l"]));
    let removed = board.key("delete", json!({}));
    assert!(links(&removed).is_empty());
    assert_eq!(removed["toast"]["text"], "Removed 2 connections");
    let cleared = board.key("escape", json!({}));
    assert_eq!(cleared["selection"]["cards"], json!([]));
    assert_eq!(board.key("escape", json!({}))["handled"], false, "Esc with nothing to clear goes on");

    board.key("tab", json!({}));
    let focused = board.key("return", json!({}));
    assert!(board.with(|canvas| canvas.keyboard.as_ref().map(|key| key.from.clone())) == Some("s".to_owned()));
    assert_eq!(focused["changes"], Value::Null);
    board.key("right", json!({}));
    let made = board.key("return", json!({}));
    assert_eq!(links(&made), both("s", "w"));
}

#[test]
fn toolbar_commands_link_everything_unlink_everything_and_arrange() {
    let mut board = Board::standard();
    let toolbar = board.ask(json!({ "op": "tick" }))["toolbar"]["items"].clone();
    assert_eq!(toolbar[1]["enabled"], false);

    let all = board.command(json!({ "name": "link_all" }));
    assert_eq!(links(&all).len(), 6);
    assert_eq!(board.with(|canvas| canvas.draws.len()), 6, "each line draws in");
    let starts: BTreeSet<u64> =
        board.with(|canvas| canvas.draws.iter().map(|draw| (draw.start * 1000.0) as u64).collect());
    assert_eq!(starts.len(), 6, "one after another");
    assert_eq!(all["toolbar"]["items"][0]["enabled"], false);

    let none = board.command(json!({ "name": "unlink_all" }));
    assert!(links(&none).is_empty());
    assert_eq!(none["toast"]["text"], "Disconnected every server");

    let arranged = board.command(json!({ "name": "arrange" }));
    let positions = arranged["changes"]["map"]["positions"].as_object().unwrap();
    assert_eq!(positions.len(), 3);
    let at = |id: &str| [positions[id][0].as_f64().unwrap(), positions[id][1].as_f64().unwrap()];
    assert_eq!(at("s")[1], at("w")[1], "two on a row");
    assert!(
        at("l")[0].abs() <= 10.0 && at("l")[1] > at("s")[1],
        "and the third under them, as centred as the grid lets it"
    );
    for id in ["s", "w", "l"] {
        assert!(at(id).iter().all(|v| (v / 20.0).fract().abs() < 1e-9), "{id}'s middle on the grid: {:?}", at(id));
    }
}

#[test]
fn zoom_stays_between_half_and_double() {
    let mut board = Board::standard();
    for _ in 0..40 {
        board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 0, "dy": 50, "modifiers": { "cmd": true } }));
    }
    assert_eq!(board.ask(json!({ "op": "tick" }))["zoom"], 2.0);
    let before = board.view(Point::new(0.0, 0.0));
    board.ask(json!({ "op": "pinch", "x": 400, "y": 300, "scale": 0.1 }));
    let frame = board.ask(json!({ "op": "tick" }));
    assert_eq!(frame["zoom"], 0.5);
    assert!(board.view(Point::new(0.0, 0.0)) != before);
    board.ask(json!({ "op": "scroll", "x": 0, "y": 0, "dx": 30, "dy": -10 }));
    board.key("0", json!({ "cmd": true }));
    assert_eq!(board.settle()["zoom"], 1.0);
}

#[test]
fn menus_offer_what_fits_where_the_click_was() {
    let mut board = Board::linked();
    let card = board.pointer("down", Point::new(-200.0, 0.0), json!({ "button": "secondary" }));
    let titles: Vec<&str> =
        card["menu"]["items"].as_array().unwrap().iter().filter_map(|item| item["title"].as_str()).collect();
    assert_eq!(titles, ["Connect to All", "Connect To", "Disconnect All", "Server Settings"]);
    let to = &card["menu"]["items"][1]["children"];
    assert_eq!((to[0]["title"].as_str(), to[0]["checked"].as_bool()), (Some("workshop"), Some(true)));
    assert_eq!(to[1]["title"], "lab");
    board.pointer("up", Point::new(-200.0, 0.0), json!({}));
    assert_eq!(board.ask(json!({ "op": "tick" }))["menu"], Value::Null, "a menu comes once");

    let settings = board.command(card["menu"]["items"][4]["command"].clone());
    assert_eq!(settings["open_server"], "s");

    let middle = board.with(|canvas| canvas.lines()[0].route.middle().0);
    let link = board.pointer("down", middle, json!({ "button": "secondary" }));
    assert_eq!(
        (link["menu"]["items"][1]["title"].as_str(), link["menu"]["items"][1]["symbol"].as_str()),
        (Some("Both ways"), Some("arrow-right-left"))
    );
    assert_eq!(link["menu"]["items"][0]["title"], "Only studio controls workshop");
    let titles = link["menu"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["title"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!titles.contains(['→', '⇄', '←']), "{titles}");
    assert_eq!(link["menu"]["items"][1]["checked"], true);
    assert_eq!(link["menu"]["items"][4]["title"], "Disconnect");

    let background = board.pointer("down", Point::new(0.0, -250.0), json!({ "button": "secondary" }));
    assert_eq!(background["menu"]["items"][0]["title"], "Connect All");
}

#[test]
fn a_long_press_on_touch_opens_the_menu_and_the_touch_does_nothing_more() {
    let mut board = Board::linked();
    let down = board.pointer("down", Point::new(0.0, 200.0), json!({ "touch": true }));
    assert_eq!((down["menu"].clone(), down["animating"].as_bool()), (Value::Null, Some(true)));
    let mut menu = Value::Null;
    for _ in 0..40 {
        let frame = board.ask(json!({ "op": "tick" }));
        if !frame["menu"].is_null() {
            menu = frame["menu"].clone();
        }
    }
    assert_eq!(menu["items"][0]["title"], "Connect to All");
    let up = board.pointer("up", Point::new(0.0, 200.0), json!({ "touch": true }));
    assert_eq!(up["selection"]["cards"], json!([]));
}

#[test]
fn a_line_in_use_says_so_on_hover_and_its_pair_row_too() {
    let activity = json!([{ "from": "s", "to": "w", "agents": 2, "calls": 1, "last_used_at": NOW - 240.0 }]);
    let (mut board, _) = Board::open(servers(), json!([{ "from": "s", "to": "w" }]), json!({ "activity": activity }));
    let middle = board.line("s", "w").point(0.5);
    let frame = board.pointer("hover", middle, json!({}));
    assert_eq!(frame["tip"]["text"], "studio controls workshop · 2 agents now · last used 4 min ago");
    assert_eq!(frame["pairs"][0]["in_use"], true);
}

#[test]
fn hovering_a_card_shows_a_socket_on_its_side_nearest_the_pointer_over_its_edge_taken_well_beyond_it() {
    let mut board = Board::standard();
    let socket = |frame: &Value, fill: &str| {
        let items = frame["scene"]["items"].as_array().unwrap();
        let found = items.iter().find(|item| {
            let ring = item["stroke"]["color"] == "primary" || item["stroke"].is_null();
            item["kind"] == "circle" && item["fill"] == fill && ring
        })?;
        Some((p(found["cx"].as_f64().unwrap(), found["cy"].as_f64().unwrap()), found["r"].as_f64().unwrap()))
    };
    let inside = board.pointer("hover", p(-INNER - 20.0, 0.0), json!({}));
    let (at, ring) = socket(&inside, "card").expect("a ring on the card's edge");
    assert_eq!(at, board.view(p(-INNER, 0.0)));
    assert_eq!(inside["cursor"], "grab");

    let on = board.pointer("hover", p(-INNER, 0.0), json!({}));
    assert_eq!(on["tip"]["text"], "Drag to another server to connect them");
    assert_eq!(on["cursor"], "crosshair");
    let (_, dot) = socket(&board.settle(), "primary").expect("filled under the pointer");
    assert!(dot > ring, "and grown");
    for (at, what) in [(p(-INNER + 6.0, 6.0), "outside"), (p(-INNER - 7.0, -6.0), "a little over the card")] {
        assert_eq!(board.pointer("hover", at, json!({}))["cursor"], "crosshair", "taken {what}, well beyond the dot");
    }

    for _ in 0..40 {
        board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 0, "dy": 50, "modifiers": { "cmd": true } }));
    }
    board.pointer("hover", p(-INNER - 20.0, 0.0), json!({}));
    let (_, zoomed) = socket(&board.settle(), "card").unwrap();
    assert!((zoomed - 2.0 * ring).abs() < 0.1, "twice as large at 200%: {zoomed}");
    let reach = board.pointer("hover", p(-INNER + 16.0, 0.0), json!({}));
    assert_eq!(reach["cursor"], "crosshair", "and taken as far");
}

#[test]
fn updates_take_the_links_and_newer_places_without_sending_them_back() {
    let mut board = Board::standard();
    let echo =
        board.ask(json!({ "op": "update", "links": [{ "from": "s", "to": "w" }, { "from": "s", "to": "gone" }] }));
    assert_eq!(echo["changes"], Value::Null);
    assert_eq!(board.link_set(), BTreeSet::from([("s".to_owned(), "w".to_owned())]));

    let older = json!({ "positions": { "s": [0.0, -400.0] }, "changed_at": 1.0 });
    board.ask(json!({ "op": "update", "map": older }));
    board.settle();
    assert_eq!(board.with(|canvas| canvas.card("s").unwrap().at.value()), Point::new(-200.0, 0.0));
    let newer = json!({ "positions": { "s": [0.0, -400.0] }, "changed_at": 9.0 });
    board.ask(json!({ "op": "update", "map": newer }));
    board.settle();
    assert_eq!(board.with(|canvas| canvas.card("s").unwrap().at.value()), Point::new(0.0, -400.0));

    let more = json!([
        { "id": "s", "name": "studio", "online": true },
        { "id": "w", "name": "workshop", "online": false, "offline_since": NOW - 7200.0 },
        { "id": "l", "name": "lab", "online": true, "capable": false },
        { "id": "n", "name": "new", "online": true },
    ]);
    let frame = board.ask(json!({ "op": "update", "servers": more }));
    let texts: Vec<&str> =
        frame["scene"]["items"].as_array().unwrap().iter().filter_map(|item| item["text"].as_str()).collect();
    assert!(texts.contains(&"Offline for 2 h") && texts.contains(&"Update to connect"));
    assert_eq!(frame["pairs"].as_array().unwrap().len(), 3, "lab can't link");
    let placed = board.with(|canvas| canvas.card("n").unwrap().at.value());
    board.with(|canvas| {
        for card in canvas.cards.iter().filter(|card| card.server.id != "n") {
            assert!(!super::arrange::overlap(card.at.target(), placed, 0.0, geometry::CARD_HEIGHT));
        }
    });
}

#[test]
fn a_server_that_cant_link_is_never_a_target() {
    let servers = json!([
        { "id": "s", "name": "studio", "online": true },
        { "id": "w", "name": "workshop", "online": true, "capable": false },
        { "id": "l", "name": "lab", "online": true },
    ]);
    let (mut board, _) = Board::open(servers, json!([]), json!({}));
    let frames = board.drag(Point::new(-INNER, 0.0), &[Point::new(150.0, 0.0)], json!({}));
    assert!(frames.iter().all(|frame| frame["haptic"].is_null() && frame["changes"].is_null()));
    let linked = board.command(json!({ "name": "link_to", "from": "s", "to": "w" }));
    assert_eq!(linked["changes"], Value::Null);
}

#[test]
fn every_card_and_link_is_an_element_with_actions() {
    let mut board = Board::linked();
    let frame = board.ask(json!({ "op": "tick" }));
    let elements = frame["accessibility"].as_array().unwrap();
    let studio = elements.iter().find(|element| element["id"] == "server:s").unwrap();
    assert_eq!(studio["label"], "studio");
    assert_eq!(studio["actions"][0]["title"], "Connect to lab");
    assert!(elements.iter().any(|element| element["id"] == "link:w:s"), "an element a way");
    let link = elements.iter().find(|element| element["id"] == "link:s:w").unwrap();
    assert_eq!(link["label"], "studio controls workshop");
    assert_eq!(link["actions"][0]["title"], "Make One Way");
    let one_way = board.command(link["actions"][0]["command"].clone());
    assert_eq!(links(&one_way), BTreeSet::from([("s".to_owned(), "w".to_owned())]));
    let removed = board.command(json!({ "name": "remove_link", "a": "w", "b": "s" }));
    assert!(links(&removed).is_empty());
}

#[test]
fn touch_draws_a_line_from_anywhere_on_a_selected_card_and_moves_it_once_deselected() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "touch": true }));
    let touch = json!({ "touch": true });
    board.click(p(-200.0, 10.0), touch.clone());
    let frames = board.drag(p(-200.0, 10.0), &[p(-100.0, 100.0), p(0.0, 210.0)], touch.clone());
    assert_eq!(links(frames.last().unwrap()), BTreeSet::from([("s".to_owned(), "l".to_owned())]));
    assert_eq!(board.with(|canvas| canvas.card("s").unwrap().at.target()), p(-200.0, 0.0), "the card stays");

    board.click(p(0.0, -200.0), touch.clone());
    board.drag(p(-200.0, 10.0), &[p(-200.0, -40.0), p(-200.0, -90.0)], touch);
    assert_eq!(board.with(|canvas| canvas.card("s").unwrap().at.target()), p(-200.0, -100.0), "moved");
}

#[test]
fn touch_shows_a_handle_on_the_selected_card_facing_the_nearest_server_and_the_phone_list_sets_directions() {
    let (mut board, frame) = Board::open(servers(), json!([]), json!({ "touch": true }));
    let handles = |frame: &Value| -> Vec<Point> {
        frame["scene"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "circle" && item["stroke"]["color"] == "primary")
            .map(|item| p(item["cx"].as_f64().unwrap(), item["cy"].as_f64().unwrap()))
            .collect()
    };
    assert!(handles(&frame).is_empty(), "nothing selected, no sockets");
    let items = frame["toolbar"]["items"].as_array().unwrap();
    assert!(items.iter().all(|item| item["symbol"] != "scissors"), "no cut tool: a link's bar removes it");
    let tapped = board.click(p(-200.0, 10.0), json!({ "touch": true }));
    let bottom = board.with(|canvas| super::canvas::handle(canvas.card("s").unwrap().shape(0.0).rect(), Side::Bottom));
    assert_eq!(handles(&tapped), vec![board.view(bottom)], "one, on the side facing lab, the nearest");

    let frames = board.drag(bottom + Vec2::new(5.0, 12.0), &[p(0.0, 100.0), p(0.0, 210.0)], json!({ "touch": true }));
    assert_eq!(links(frames.last().unwrap()), BTreeSet::from([("s".to_owned(), "l".to_owned())]), "a 44 point target");
    let row = board.command(json!({ "name": "set_direction", "a": "w", "b": "l", "direction": "b_to_a" }));
    assert!(links(&row).contains(&("l".to_owned(), "w".to_owned())));
    let pair = row["pairs"].as_array().unwrap().iter().find(|row| row["a"] == "w" && row["b"] == "l").unwrap();
    assert_eq!(pair["direction"], "b_to_a");
    let off = board.command(json!({ "name": "set_direction", "a": "w", "b": "l", "direction": "off" }));
    assert_eq!(links(&off), BTreeSet::from([("s".to_owned(), "l".to_owned())]));
}

#[test]
fn closing_forgets_the_canvas() {
    let board = Board::standard();
    assert_eq!(server_map_json(&json!({ "op": "close", "id": board.id }).to_string()), "{}");
    let gone: Value =
        serde_json::from_str(&server_map_json(&json!({ "op": "tick", "id": board.id }).to_string())).unwrap();
    assert_eq!(gone["error"], "The canvas is closed.");
    let wrong: Value = serde_json::from_str(&server_map_json("{\"op\": \"nope\"}")).unwrap();
    assert!(wrong["error"].is_string());
}

fn bar_rect(frame: &Value) -> kurbo::Rect {
    let bar = &frame["toolbar"]["link"];
    let center = Point::new(bar["x"].as_f64().unwrap(), bar["y"].as_f64().unwrap());
    kurbo::Rect::from_center_size(center, (330.0, 36.0))
}

fn card_rects(board: &Board) -> Vec<kurbo::Rect> {
    board.with(|canvas| {
        canvas
            .cards
            .iter()
            .map(|card| {
                let rect = card.shape(0.0).rect();
                kurbo::Rect::from_points(canvas.view_of(rect.origin()), canvas.view_of(Point::new(rect.x1, rect.y1)))
            })
            .collect()
    })
}

fn places(board: &Board) -> Vec<Point> {
    board.with(|canvas| canvas.cards.iter().map(|card| card.at.value()).collect())
}

#[test]
fn places_changed_on_another_canvas_show_when_they_come_with_the_servers() {
    let mut full = Board::standard();
    let mut preview = Board::standard();
    let s = Point::new(-200.0, 0.0);
    let dragged = full.drag(s, &[Point::new(-200.0, 200.0)], json!({})).pop().unwrap();
    full.settle();
    let map = &dragged["changes"]["map"];

    preview.ask(json!({ "op": "update", "servers": servers(), "links": [], "groups": [], "map": map }));
    preview.ask(json!({ "op": "shown" }));
    assert_eq!(places(&preview), places(&full), "at once, not on their way");
    assert_ne!(places(&preview)[0], s);
}

#[test]
fn a_group_made_on_another_canvas_lies_alike_though_its_places_come_before_it() {
    let mut full = Board::standard();
    let mut preview = Board::standard();
    full.click(Point::new(-200.0, 0.0), json!({}));
    full.click(Point::new(200.0, 0.0), json!({ "modifiers": { "shift": true } }));
    let changes = full.command(json!({ "name": "group_selected" }))["changes"].clone();
    full.settle();

    for groups in [json!([]), changes["groups"].clone()] {
        preview.ask(json!({
            "op": "update", "servers": servers(), "links": changes["links"], "groups": groups, "map": changes["map"],
        }));
    }
    preview.settle();
    assert_eq!(places(&preview), places(&full));
}

fn select_first_link(board: &mut Board) -> Value {
    let (a, b) = board.with(|canvas| {
        let line = canvas.lines().into_iter().next().unwrap();
        (line.from, line.to)
    });
    board.command(json!({ "name": "select_link", "a": a, "b": b }))
}

#[test]
fn the_link_bar_sits_clear_of_every_card_and_inside_the_view() {
    let close =
        json!({ "positions": { "s": [-170.0, 0.0], "w": [170.0, 0.0], "l": [0.0, 260.0] }, "changed_at": 50.0 });
    let mut board = Board::linked();
    board.ask(json!({ "op": "update", "map": close }));
    board.settle();
    let frame = select_first_link(&mut board);
    let bar = bar_rect(&frame);
    assert!(card_rects(&board).iter().all(|card| card.intersect(bar).area() <= 0.0), "{bar:?}");
    assert!(bar.y0 >= 0.0 && bar.y1 <= 600.0 && bar.x0 >= 0.0 && bar.x1 <= 800.0);
    let middle = board.with(|canvas| canvas.view_of(canvas.lines()[0].route.middle().0));
    assert!(bar.y1 < middle.y || bar.y0 > middle.y, "beside the link, not over it");

    board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 0, "dy": -280 }));
    let frame = board.ask(json!({ "op": "tick" }));
    let bar = bar_rect(&frame);
    let middle = board.with(|canvas| canvas.view_of(canvas.lines()[0].route.middle().0));
    assert!(middle.y < 40.0, "the link is at the view's top: {middle:?}");
    assert!(bar.y0 > middle.y && bar.y0 >= 0.0, "below it when above would leave the view: {bar:?}");
    assert!(card_rects(&board).iter().all(|card| card.intersect(bar).area() <= 0.0));
}

#[test]
fn no_tip_shows_while_a_link_is_selected_or_a_line_is_drawn() {
    let mut board = Board::linked();
    let middle = board.with(|canvas| canvas.lines()[0].route.middle().0);
    assert!(board.pointer("hover", middle, json!({}))["tip"].is_object());
    board.click(middle, json!({}));
    let hovered = board.pointer("hover", middle, json!({}));
    assert!(hovered["toolbar"]["link"].is_object());
    assert_eq!(hovered["tip"], Value::Null);

    board.key("escape", json!({}));
    board.pointer("down", Point::new(-INNER, 0.0), json!({}));
    let drawing = board.pointer("move", middle, json!({}));
    assert_eq!(drawing["tip"], Value::Null);
}

#[test]
fn the_empty_hint_hides_while_a_line_is_drawn_or_a_cut_made() {
    let mut board = Board::standard();
    assert!(board.ask(json!({ "op": "tick" }))["hint"].is_object());
    board.pointer("down", Point::new(-INNER, 0.0), json!({}));
    assert_eq!(board.pointer("move", Point::new(0.0, -100.0), json!({}))["hint"], Value::Null);
    assert!(board.pointer("up", Point::new(0.0, -100.0), json!({}))["hint"].is_object());

    board.pointer("down", Point::new(0.0, -150.0), json!({ "modifiers": { "ctrl": true } }));
    assert_eq!(
        board.pointer("move", Point::new(0.0, 150.0), json!({ "modifiers": { "ctrl": true } }))["hint"],
        Value::Null
    );
}

#[test]
fn two_servers_without_places_sit_well_apart_and_fill_the_view() {
    let two =
        json!([{ "id": "s", "name": "studio", "online": true }, { "id": "w", "name": "workshop", "online": true }]);
    let open = json!({
        "op": "open", "width": 770, "height": 420, "servers": two, "links": [], "time": 0.0, "now": NOW,
    });
    let frame: Value = serde_json::from_str(&server_map_json(&open.to_string())).unwrap();
    let mut board = Board { id: frame["id"].as_u64().unwrap(), time: 0.0 };
    let frame = board.settle();
    let zoom = frame["zoom"].as_f64().unwrap();
    assert!(zoom <= 1.0);
    let rects = card_rects(&board);
    let between = rects[1].x0 - rects[0].x1;
    assert!(between >= geometry::CARD_WIDTH * zoom - 0.5, "{between} apart at {zoom}");
    let span = rects[1].x1 - rects[0].x0;
    assert!(span >= 770.0 * 0.8, "the cards span {span} of 770");
    assert!(rects.iter().all(|rect| rect.x0 >= 0.0 && rect.x1 <= 770.0));

    let (kept, _) = Board::open(servers(), json!([]), json!({}));
    assert_eq!(
        kept.with(|canvas| canvas.card("s").unwrap().at.value()),
        Point::new(-200.0, 0.0),
        "places from the map stay"
    );
}

fn open_unplaced(count: usize, width: f64, height: f64) -> (Board, Value) {
    let names = ["studio", "workshop", "lab", "pi", "attic", "office"];
    let servers: Vec<Value> = names[..count]
        .iter()
        .map(|name| json!({ "id": name, "name": name, "online": *name != "pi", "offline_since": NOW - 7200.0 }))
        .collect();
    let open = json!({ "op": "open", "width": width, "height": height, "servers": servers, "time": 0.0, "now": NOW });
    let frame: Value = serde_json::from_str(&server_map_json(&open.to_string())).unwrap();
    let mut board = Board { id: frame["id"].as_u64().unwrap(), time: 0.0 };
    let frame = board.settle();
    (board, frame)
}

fn all_shown_apart(board: &Board, width: f64, height: f64) {
    let rects = card_rects(board);
    for (i, rect) in rects.iter().enumerate() {
        assert!(rect.x0 >= 0.0 && rect.y0 >= 0.0 && rect.x1 <= width && rect.y1 <= height, "{rect:?} leaves the view");
        assert!(rects[i + 1..].iter().all(|other| other.intersect(*rect).area() <= 0.0));
    }
}

#[test]
fn a_first_layout_of_three_to_six_keeps_cards_readable_on_a_mac_and_shown_on_a_phone() {
    for count in [3, 4, 6] {
        let (board, frame) = open_unplaced(count, 770.0, 440.0);
        let zoom = frame["zoom"].as_f64().unwrap();
        assert!(zoom >= 0.65, "{count} servers open at {zoom}");
        if count <= 4 {
            assert!(zoom >= 0.9, "{count} servers open nearly at full size, at {zoom}");
        }
        all_shown_apart(&board, 770.0, 440.0);
        let hint = kurbo::Rect::new(385.0 - 140.0, 0.0, 385.0 + 140.0, 40.0);
        assert!(card_rects(&board).iter().all(|card| card.intersect(hint).area() <= 0.0), "a card lies under the hint");

        let (board, frame) = open_unplaced(count, 360.0, 400.0);
        assert!(frame["zoom"].as_f64().unwrap() >= 0.5);
        all_shown_apart(&board, 360.0, 400.0);
    }

    let (mut board, _) = open_unplaced(4, 770.0, 440.0);
    board.ask(json!({ "op": "update", "map": { "positions": { "pi": [900.0, 900.0] }, "changed_at": NOW + 10.0 } }));
    board.settle();
    let arranged = board.command(json!({ "name": "arrange" }));
    board.settle();
    assert!(arranged["changes"]["map"].is_object());
    let zoom = board.ask(json!({ "op": "tick" }))["zoom"].as_f64().unwrap();
    assert!(zoom >= 0.95, "Arrange lays out to the view as the first layout does, but on the grid: {zoom}");
    all_shown_apart(&board, 770.0, 440.0);
}

fn open_many(count: usize, width: f64, height: f64, map: Value) -> (Board, Value) {
    let servers: Vec<Value> =
        (0..count).map(|k| json!({ "id": format!("s{k}"), "name": format!("server {k}"), "online": true })).collect();
    let links: Vec<Value> =
        (1..count).map(|k| json!({ "from": format!("s{}", k - 1), "to": format!("s{k}") })).collect();
    let open = json!({
        "op": "open", "width": width, "height": height, "servers": servers, "links": links, "map": map,
        "time": 0.0, "now": NOW,
    });
    let frame: Value = serde_json::from_str(&server_map_json(&open.to_string())).unwrap();
    let mut board = Board { id: frame["id"].as_u64().unwrap(), time: 0.0 };
    let frame = board.settle();
    (board, frame)
}

#[test]
fn any_number_of_servers_opens_and_arranges_with_every_card_in_view() {
    for count in [5, 8, 12, 20] {
        for (width, height) in [(770.0, 440.0), (402.0, 760.0), (360.0, 400.0)] {
            let (mut board, frame) = open_many(count, width, height, Value::Null);
            let zoom = frame["zoom"].as_f64().unwrap();
            all_shown_apart(&board, width, height);
            let readable = match (count, width > 700.0 || height > 700.0) {
                (..=8, true) => 0.5,
                (..=12, true) => 0.45,
                (..=8, false) => 0.4,
                _ => 0.2,
            };
            assert!(zoom >= readable, "{count} servers in {width} × {height} open at {zoom}");
            board.command(json!({ "name": "arrange" }));
            board.settle();
            all_shown_apart(&board, width, height);
        }
    }
}

#[test]
fn a_map_spread_too_far_still_fits_every_card_and_zooms_by_hand_as_far() {
    let positions: serde_json::Map<String, Value> =
        (0..8).map(|k| (format!("s{k}"), json!([k as f64 * 700.0, (k % 3) as f64 * 900.0]))).collect();
    let (mut board, frame) = open_many(8, 402.0, 760.0, json!({ "positions": positions, "changed_at": NOW }));
    let fitted = frame["zoom"].as_f64().unwrap();
    assert!(fitted < 0.5, "{fitted}");
    all_shown_apart(&board, 402.0, 760.0);
    board.ask(json!({ "op": "pinch", "x": 200, "y": 300, "scale": 0.1 }));
    assert!((board.settle()["zoom"].as_f64().unwrap() - fitted).abs() < 1e-6, "no further than fitting");
    board.ask(json!({ "op": "pinch", "x": 200, "y": 300, "scale": 1.1 }));
    assert!(board.settle()["zoom"].as_f64().unwrap() > fitted, "and back in without a jump");
}

#[test]
fn a_new_server_joins_the_others_beside_them() {
    let positions: serde_json::Map<String, Value> =
        (0..7).map(|k| (format!("s{k}"), json!([(k % 2) as f64 * 480.0 - 240.0, (k / 2) as f64 * 220.0]))).collect();
    let (board, _) = open_many(9, 402.0, 760.0, json!({ "positions": positions, "changed_at": NOW }));
    all_shown_apart(&board, 402.0, 760.0);
    let at = |id: &str| board.with(|canvas| canvas.card(id).unwrap().at.target());
    for id in ["s7", "s8"] {
        let nearest = (0..9)
            .map(|k| format!("s{k}"))
            .filter(|other| other != id)
            .map(|other| (at(&other) - at(id)).hypot())
            .fold(f64::MAX, f64::min);
        assert!(nearest < 500.0, "{id} lies {nearest} from the nearest");
    }
}

#[test]
fn fitting_shows_the_links_that_go_round_the_cards_with_room_around_them() {
    let servers = json!([
        { "id": "a", "name": "a", "online": true }, { "id": "b", "name": "b", "online": true },
        { "id": "c", "name": "c", "online": true }, { "id": "d", "name": "d", "online": true },
    ]);
    let links = json!([
        { "from": "a", "to": "d" }, { "from": "d", "to": "a" }, { "from": "a", "to": "c" }, { "from": "b", "to": "d" },
    ]);
    let map = json!({
        "positions": { "a": [0.0, -360.0], "b": [0.0, -120.0], "c": [0.0, 120.0], "d": [0.0, 360.0] },
        "changed_at": NOW,
    });
    let (width, height) = (402.0, 1000.0);
    let (mut board, _) = Board::open(servers, links, json!({ "width": width, "height": height, "map": map }));
    let outside = |board: &Board| {
        board.with(|canvas| {
            let cards = canvas.cards.iter().map(|card| card.shape(0.0).rect()).reduce(|a, b| a.union(b)).unwrap();
            canvas.lines().iter().flat_map(|line| line.route.points.clone()).any(|p| !cards.contains(p))
        })
    };
    assert!(outside(&board), "some link goes round outside the cards");
    let in_view = |board: &Board| {
        board.with(|canvas| {
            let padding = super::arrange::padding(width, height) - 1.0;
            canvas.lines().iter().flat_map(|line| line.route.points.clone()).all(|p| {
                let at = canvas.view_of(p);
                at.x >= padding && at.x <= width - padding && at.y >= padding && at.y <= height - padding
            })
        })
    };
    assert!(in_view(&board), "opening shows every link with room around it");
    board.ask(json!({ "op": "pinch", "x": 200, "y": 500, "scale": 3.0 }));
    board.settle();
    board.command(json!({ "name": "fit" }));
    board.settle();
    assert!(in_view(&board), "and so does Fit");
    board.ask(json!({ "op": "scroll", "x": 200, "y": 500, "dx": 300, "dy": 0 }));
    board.settle();
    board.ask(json!({ "op": "shown" }));
    board.settle();
    assert!(in_view(&board), "and closing the full screen, back to the preview");
    board.command(json!({ "name": "arrange" }));
    board.settle();
    assert!(in_view(&board), "and Arrange, once the cards come to rest");
}

fn grid_board() -> Board {
    let servers = json!([
        { "id": "s", "name": "studio", "online": true },
        { "id": "w", "name": "workshop", "online": true },
        { "id": "l", "name": "lab", "online": true },
        { "id": "p", "name": "pi", "online": true },
    ]);
    let grid = json!({
        "positions": { "s": [-230.0, -100.0], "w": [230.0, -100.0], "l": [-230.0, 100.0], "p": [230.0, 100.0] },
        "changed_at": 5.0,
    });
    Board::open(servers, json!([]), json!({ "width": 770, "height": 440, "map": grid })).0
}

fn bar_for(board: &mut Board, a: &str, b: &str) -> kurbo::Rect {
    board.command(json!({ "name": "link_to", "from": a, "to": b }));
    board.settle();
    let frame = board.command(json!({ "name": "select_link", "a": a, "b": b }));
    let bar = bar_rect(&frame);
    assert!(card_rects(board).iter().all(|card| card.intersect(bar).area() <= 0.0), "{a}–{b}: {bar:?}");
    assert!(bar.x0 >= 0.0 && bar.y0 >= 0.0 && bar.x1 <= 770.0 && bar.y1 <= 440.0, "{a}–{b}: {bar:?}");
    bar
}

#[test]
fn the_bar_of_a_vertical_link_sits_beside_it_and_of_a_diagonal_one_clear_of_the_grid() {
    let mut board = grid_board();
    bar_for(&mut board, "w", "p");
    bar_for(&mut board, "p", "w");

    let mut board = grid_board();
    bar_for(&mut board, "s", "p");
    bar_for(&mut board, "l", "w");
}

fn four(positions: Value, links: Value) -> Board {
    let servers = json!([
        { "id": "s", "name": "studio", "online": true },
        { "id": "w", "name": "workshop", "online": true },
        { "id": "l", "name": "lab", "online": true },
        { "id": "p", "name": "pi", "online": true },
    ]);
    Board::open(servers, links, json!({ "map": { "positions": positions, "changed_at": 5.0 } })).0
}

fn both_ways(pairs: &[(&str, &str)]) -> Value {
    let links: Vec<Value> =
        pairs.iter().flat_map(|(a, b)| [json!({ "from": a, "to": b }), json!({ "from": b, "to": a })]).collect();
    json!(links)
}

#[test]
fn a_sides_connections_are_centred_on_it_and_a_level_pair_runs_straight_at_its_slot() {
    let positions = json!({ "s": [-340.0, 0.0], "w": [100.0, 0.0], "l": [-240.0, 140.0], "p": [100.0, 600.0] });
    let board = four(positions, both_ways(&[("s", "w"), ("l", "w")]));
    let middles =
        board.with(|canvas| canvas.wires().into_iter().map(|wire| (wire.a, wire.b, wire.route)).collect::<Vec<_>>());
    let level = &middles.iter().find(|(a, b, _)| a == "s" && b == "w").unwrap().2;
    assert_eq!(level.points.len(), 2, "straight: {:?}", level.points);
    assert_eq!(
        (level.start().x, level.end().x),
        (-340.0 + HALF, 100.0 - HALF),
        "from studio's right side to workshop's left"
    );
    assert_eq!(board.line("s", "w").points.len(), 2, "and so are its lanes");
    let bending = &middles.iter().find(|(a, b, _)| a == "l" && b == "w").unwrap().2;
    match bending.end().x == 100.0 - HALF {
        true => {
            assert_eq!(level.start().y, -13.5, "two on workshop's left side, centred on it, 18 apart between lanes");
            assert_eq!(bending.end().y, 13.5);
        }
        false => assert_eq!(level.start().y, 0.0, "alone on its side, in its middle"),
    }
    for (_, _, route) in &middles {
        let runs: Vec<f64> = route.points.windows(2).map(|pair| (pair[1] - pair[0]).hypot()).collect();
        assert!(
            runs.iter().all(|run| *run >= 16.0 - 1e-6 || route.points.len() == 2),
            "no tiny jogs: {:?}",
            route.points
        );
    }
}

#[test]
fn a_small_offset_is_levelled_where_a_side_has_room() {
    let positions = json!({ "s": [-350.0, 30.0], "w": [100.0, 0.0], "l": [-250.0, 250.0], "p": [-350.0, -200.0] });
    let board = four(positions, both_ways(&[("s", "w"), ("l", "w"), ("p", "w")]));
    let level =
        board.with(|canvas| canvas.wires().into_iter().find(|wire| wire.a == "s" && wire.b == "w").unwrap().route);
    assert_eq!(level.points.len(), 2, "{:?}", level.points);
}

#[test]
fn ports_on_a_shared_side_spread_over_its_middle_a_gap_apart_upper_connections_on_top() {
    let positions = json!({ "s": [-400.0, -150.0], "l": [-400.0, 0.0], "p": [-400.0, 150.0], "w": [0.0, 0.0] });
    let board = four(positions, both_ways(&[("s", "w"), ("l", "w"), ("p", "w")]));
    let ends: Vec<(String, f64)> = board.with(|canvas| {
        canvas
            .wires()
            .into_iter()
            .map(|wire| {
                (
                    if wire.a == "w" { wire.b.clone() } else { wire.a.clone() },
                    if wire.a == "w" { wire.route.start().y } else { wire.route.end().y },
                )
            })
            .collect()
    });
    let at = |id: &str| ends.iter().find(|(other, _)| other == id).unwrap().1;
    assert!(at("s") < at("l") && at("l") < at("p"), "the upper connection on top: {ends:?}");
    let level = board.with(|canvas| canvas.wires().into_iter().find(|wire| wire.a == "l").unwrap().route);
    assert_eq!(level.points.len(), 2, "the level one straight: {:?}", level.points);
    let sides: Vec<(String, kurbo::Point)> = board.with(|canvas| {
        canvas
            .wires()
            .into_iter()
            .map(|wire| {
                let other = if wire.a == "w" { wire.b.clone() } else { wire.a.clone() };
                (other, if wire.a == "w" { wire.route.start() } else { wire.route.end() })
            })
            .collect()
    });
    let on_left: Vec<f64> = sides.iter().filter(|(_, at)| at.x == -HALF).map(|(_, at)| at.y).collect();
    for (i, a) in on_left.iter().enumerate() {
        for b in &on_left[i + 1..] {
            assert!(
                (a - b).abs() >= 18.0 + 9.0,
                "outer lanes 18 points apart on a shared side, twice a pair's own: {sides:?}"
            );
        }
    }
    assert!(on_left.iter().all(|y| y.abs() <= 56.0 * 0.35 + 1e-6), "over the middle 70 %: {sides:?}");

    let crowd = json!({ "s": [-400.0, -150.0], "l": [-400.0, -50.0], "p": [-400.0, 50.0], "w": [0.0, 0.0] });
    let board = four(crowd, both_ways(&[("s", "w"), ("l", "w"), ("p", "w")]));
    assert!(board.with(|canvas| canvas.wires().iter().all(|wire| square(&wire.route))));
    let mut ys: Vec<f64> = board.with(|canvas| {
        canvas
            .wires()
            .into_iter()
            .map(|wire| if wire.a == "w" { wire.route.start().y } else { wire.route.end().y })
            .collect()
    });
    ys.sort_by(f64::total_cmp);
    assert!(ys.windows(2).all(|pair| pair[1] - pair[0] > 0.0), "in order, none on another: {ys:?}");
}

#[test]
fn a_tall_phone_view_shows_four_linked_servers_readably_with_no_link_crossing_a_card() {
    let servers = json!([
        { "id": "s", "name": "studio", "online": true },
        { "id": "w", "name": "workshop", "online": true },
        { "id": "l", "name": "lab", "online": true },
        { "id": "p", "name": "pi", "online": true },
    ]);
    let links = json!([
        { "from": "s", "to": "w" }, { "from": "w", "to": "s" }, { "from": "s", "to": "l" }, { "from": "l", "to": "s" },
        { "from": "w", "to": "l" }, { "from": "l", "to": "w" }, { "from": "w", "to": "p" },
    ]);
    let open = json!({ "op": "open", "width": 393, "height": 760, "touch": true, "servers": servers, "links": links, "time": 0.0, "now": NOW });
    let frame: Value = serde_json::from_str(&server_map_json(&open.to_string())).unwrap();
    let mut board = Board { id: frame["id"].as_u64().unwrap(), time: 0.0 };
    let frame = board.settle();
    assert!(frame["zoom"].as_f64().unwrap() >= 0.8, "{}", frame["zoom"]);
    board.with(|canvas| {
        for wire in canvas.wires() {
            for card in canvas.cards.iter().filter(|card| card.server.id != wire.a && card.server.id != wire.b) {
                assert!(
                    !wire.route.passes_through(&card.shape(0.0)),
                    "{}–{} crosses {}",
                    wire.a,
                    wire.b,
                    card.server.id
                );
            }
        }
    });
}

#[test]
fn links_skipping_cards_in_a_column_go_around_them_apart() {
    let column = json!({ "s": [0.0, -225.0], "w": [0.0, -75.0], "l": [0.0, 75.0], "p": [0.0, 225.0] });
    let links = json!([
        { "from": "s", "to": "l" }, { "from": "l", "to": "s" }, { "from": "w", "to": "p" }, { "from": "p", "to": "w" },
        { "from": "s", "to": "p" },
    ]);
    let board = four(column, links);
    clear_of_cards(&board);
    let (beside, crossings) = clashes(&routed(&board));
    assert!(beside.is_empty(), "connections share a run: {beside:?}");
    assert_eq!(crossings, 0);
}

const DESK: kurbo::Vec2 = kurbo::Vec2::new(770.0 - 64.0, 420.0 - 64.0);
const PHONE: kurbo::Vec2 = kurbo::Vec2::new(393.0 - 62.88, 760.0 - 62.88);

/// The links of `links` between cards at `points` that aren't neighbours.
fn diagonals(points: &[Point], links: &[(usize, usize)]) -> usize {
    let mut pairs: Vec<(usize, usize)> = links.iter().map(|(a, b)| ((*a).min(*b), (*a).max(*b))).collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs.iter().filter(|(a, b)| !super::arrange::neighbours(points, points[*a], points[*b])).count()
}

#[test]
fn four_servers_in_a_grid_take_the_slots_with_one_diagonal_at_most() {
    let links = [(0, 1), (1, 0), (0, 2), (2, 0), (1, 2), (2, 1), (1, 3)];
    let points = super::arrange::arrange(4, &links, DESK, &[false; 4], geometry::CARD_HEIGHT);
    let columns: BTreeSet<i64> = points.iter().map(|p| p.x.round() as i64).collect();
    assert_eq!(columns.len(), 2, "a 2 × 2 grid: {points:?}");
    assert!(diagonals(&points, &links) <= 1, "{points:?}");
    let phone = super::arrange::arrange(4, &links, PHONE, &[false; 4], geometry::CARD_HEIGHT);
    assert!(super::arrange::skips(&phone, &links) <= 2, "a phone's column skips as little as it can: {phone:?}");
}

#[test]
fn a_chain_of_three_skips_no_card() {
    let links = [(0, 2), (2, 0), (2, 1), (1, 2)];
    for room in [DESK, PHONE] {
        let points = super::arrange::arrange(3, &links, room, &[false; 3], geometry::CARD_HEIGHT);
        assert_eq!(super::arrange::skips(&points, &links), 0, "{points:?}");
    }
    let column = super::arrange::arrange(3, &links, PHONE, &[false; 3], geometry::CARD_HEIGHT);
    assert!(
        column[2].y > column[0].y.min(column[1].y) && column[2].y < column[0].y.max(column[1].y),
        "the middle of the chain in the middle: {column:?}"
    );
}

#[test]
fn a_hub_linked_to_all_takes_the_slot_with_the_most_neighbours() {
    for count in [4, 5, 6] {
        let hub = 2;
        let links: Vec<(usize, usize)> =
            (0..count).filter(|card| *card != hub).flat_map(|card| [(hub, card), (card, hub)]).collect();
        let points = super::arrange::arrange(count, &links, DESK, &vec![false; count], geometry::CARD_HEIGHT);
        let near = |at: Point| {
            points.iter().filter(|other| **other != at && super::arrange::neighbours(&points, at, **other)).count()
        };
        let most = points.iter().map(|at| near(*at)).max().unwrap();
        assert_eq!(near(points[hub]), most, "{count}: {points:?}");
    }
}

#[test]
fn an_offline_server_takes_a_last_slot() {
    let links = [(0, 1), (1, 0), (1, 2), (2, 1)];
    let points = super::arrange::arrange(4, &links, DESK, &[false, false, false, true], geometry::CARD_HEIGHT);
    let last = points.iter().copied().max_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap()).unwrap();
    assert_eq!(points[3], last, "{points:?}");
}

#[test]
fn in_a_two_by_two_the_pairs_that_line_up_run_straight_and_the_diagonal_one_bends_round_them() {
    let grid = json!({ "s": [-230.0, -110.8], "w": [230.0, -110.8], "l": [-230.0, 110.8], "p": [230.0, 110.8] });
    let links = json!([
        { "from": "s", "to": "w" }, { "from": "w", "to": "s" }, { "from": "s", "to": "l" }, { "from": "l", "to": "s" },
        { "from": "l", "to": "w" }, { "from": "w", "to": "l" }, { "from": "w", "to": "p" },
    ]);
    let board = four(grid, links);
    let wires: Vec<(String, String, Route)> =
        board.with(|canvas| canvas.wires().into_iter().map(|wire| (wire.a, wire.b, wire.route)).collect());
    let route = |a: &str, b: &str| wires.iter().find(|(x, y, _)| x == a && y == b).unwrap().2.clone();
    for (a, b) in [("s", "w"), ("l", "s"), ("p", "w")] {
        assert_eq!(route(a, b).points.len(), 2, "{a}–{b} runs straight: {:?}", route(a, b).points);
    }
    for (from, to) in [("s", "w"), ("w", "s"), ("s", "l"), ("l", "s"), ("w", "p")] {
        assert_eq!(board.line(from, to).points.len(), 2, "and so do its lanes");
    }
    let bending = route("l", "w");
    assert!((3..=4).contains(&bending.points.len()) && square(&bending), "one S or L: {:?}", bending.points);
    board.with(|canvas| {
        for line in canvas.lines() {
            for card in canvas.cards.iter().filter(|card| card.server.id != line.from && card.server.id != line.to) {
                assert!(
                    !line.route.passes_through(&card.shape(0.0)),
                    "{}→{} crosses {}",
                    line.from,
                    line.to,
                    card.server.id
                );
            }
        }
    });
}

#[test]
fn a_lane_starts_at_a_ring_centred_on_its_card_and_ends_in_an_arrowhead_whose_tip_is_on_the_other() {
    let apart =
        json!({ "positions": { "s": [-300.0, -150.0], "w": [300.0, 150.0], "l": [0.0, 300.0] }, "changed_at": 5.0 });
    let links = json!([{ "from": "s", "to": "w" }, { "from": "w", "to": "s" }, { "from": "l", "to": "w" }]);
    let (_, frame) = Board::open(servers(), links, json!({ "map": apart, "scale": 2 }));
    let items = frame["scene"]["items"].as_array().unwrap();
    let zoom = frame["zoom"].as_f64().unwrap();
    let r = 3.0 * zoom;
    let cards: Vec<kurbo::Rect> = items
        .iter()
        .filter(|item| item["kind"] == "rect" && item["fill"] == "card" && item["shadow"].is_object())
        .map(|item| {
            kurbo::Rect::from_origin_size(
                (item["x"].as_f64().unwrap(), item["y"].as_f64().unwrap()),
                (item["width"].as_f64().unwrap(), item["height"].as_f64().unwrap()),
            )
        })
        .collect();
    let apart_from_cards = |at: Point| {
        cards
            .iter()
            .map(|card| {
                let dx = (card.x0 - at.x).max(at.x - card.x1).max(0.0);
                let dy = (card.y0 - at.y).max(at.y - card.y1).max(0.0);
                dx.hypot(dy)
            })
            .fold(f64::MAX, f64::min)
    };
    let points = |item: &Value| -> Vec<Point> {
        item["points"]
            .as_array()
            .unwrap()
            .chunks(2)
            .map(|pair| p(pair[0].as_f64().unwrap(), pair[1].as_f64().unwrap()))
            .collect()
    };
    let lanes: Vec<Vec<Point>> = items
        .iter()
        .filter(|item| item["kind"] == "path" && item["stroke"]["color"] == "muted-strongest-foreground")
        .map(points)
        .collect();
    let rings: Vec<Point> = items
        .iter()
        .filter(|item| {
            item["kind"] == "circle" && item["fill"] == "card" && (item["r"].as_f64().unwrap() - r).abs() < 0.01
        })
        .map(|item| p(item["cx"].as_f64().unwrap(), item["cy"].as_f64().unwrap()))
        .collect();
    let heads: Vec<Vec<Point>> =
        items.iter().filter(|item| item["verbs"] == "MLLZ" && item["fill"].is_string()).map(points).collect();
    assert_eq!((lanes.len(), rings.len(), heads.len()), (3, 3, 3));
    for lane in &lanes {
        let (start, next) = (lane[0], lane[1]);
        let out = (next - start).normalize();
        let ring = rings.iter().find(|ring| (**ring + out * r - start).hypot() < 0.01);
        let ring = ring.unwrap_or_else(|| panic!("a ring the lane starts at the edge of: {start:?}"));
        assert!(apart_from_cards(*ring) < 0.01, "the ring centred on its card's border");

        let (end, before) = (lane[lane.len() - 1], lane[lane.len() - 2]);
        let way = (end - before).normalize();
        let head = heads.iter().find(|head| ((head[1].midpoint(head[2]) - end).hypot()) < 0.01);
        let head = head.unwrap_or_else(|| panic!("an arrowhead the lane stops at the base of: {end:?}"));
        let (tip, base) = (head[0], head[1].midpoint(head[2]));
        assert!(((tip - base).normalize() - way).hypot() < 1e-6, "pointing in along the lane");
        assert!(
            ((tip - base).hypot() - 6.0 * zoom).abs() < 0.02 && ((head[1] - head[2]).hypot() - 7.0 * zoom).abs() < 0.02
        );
        assert!(apart_from_cards(tip) < 0.01, "its tip on the card's border");
    }
}

#[test]
fn touch_with_a_card_selected_draws_from_its_socket_even_beside_the_end_of_a_line() {
    let (mut board, _) = Board::open(servers(), json!([{ "from": "s", "to": "l" }]), json!({ "touch": true }));
    board.click(p(-200.0, 10.0), json!({ "touch": true }));
    assert!(board.with(|canvas| canvas.selected.contains("s")), "a tap near where its line leaves selects the card");
    let socket = board.with(|canvas| super::canvas::handle(canvas.card("s").unwrap().shape(0.0).rect(), Side::Bottom));
    let frames = board.drag(socket + Vec2::new(0.0, 10.0), &[p(0.0, 0.0), p(200.0, 0.0)], json!({ "touch": true }));
    assert_eq!(
        links(frames.last().unwrap()),
        BTreeSet::from([("s".to_owned(), "l".to_owned()), ("s".to_owned(), "w".to_owned())]),
        "a new line, the one to lab kept"
    );
}

#[test]
fn each_system_has_its_mark_and_others_none() {
    let systems = [
        ("macos", None, "apple"),
        ("darwin", None, "apple"),
        ("linux", None, "linux"),
        ("linux", Some("Gentoo 2.17"), "linux"),
        ("windows", None, "windows"),
        ("linux", Some("Ubuntu 26.04"), "ubuntu"),
        ("linux", Some("Debian 13"), "debian"),
        ("linux", Some("Fedora 43"), "fedora"),
        ("linux", Some("NixOS 25.11"), "nixos"),
    ];
    for (platform, os, mark) in systems {
        let data = super::logos::of(platform, os).unwrap_or_else(|| panic!("{platform} has a mark"));
        let path = kurbo::BezPath::from_svg(data).unwrap();
        let bounds = kurbo::Shape::bounding_box(&path);
        assert!(
            bounds.x0 >= -0.01 && bounds.y0 >= -0.01 && bounds.x1 <= 24.01 && bounds.y1 <= 24.01,
            "{mark} in its 24 × 24 box"
        );
    }
    assert_ne!(super::logos::of("linux", Some("Ubuntu 26.04")), super::logos::of("linux", None), "Ubuntu's own mark");
    assert_eq!(super::logos::of("freebsd", None), None);
}

#[test]
fn the_two_pills_clear_the_line_the_cards_and_each_other_from_every_side_and_on_a_phone() {
    let wide = [("left", [-420.0, 0.0]), ("right", [420.0, 0.0]), ("above", [0.0, -260.0]), ("below", [0.0, 260.0])];
    let cases = wide.map(|(way, at)| (way, at, 900.0, 700.0)).into_iter().chain([(
        "above on a phone",
        [0.0, -260.0],
        402.0,
        760.0,
    )]);
    for (way, source, width, height) in cases {
        let positions =
            json!({ "positions": { "s": source, "w": [0.0, 0.0], "l": [900.0, 900.0] }, "changed_at": 5.0 });
        let options = json!({ "map": positions, "width": width, "height": height });
        let (board, _) = Board::open(servers(), json!([]), options);
        board.with(|canvas| {
            let (source, target) = (canvas.card("s").unwrap(), canvas.card("w").unwrap());
            let pills = canvas.drop_pills(source, target, None);
            assert!(pills.one_way.intersect(pills.both_ways).area() <= 0.0, "{way}: the pills apart");
            let line = canvas.route_between(source, target);
            for (name, pill) in [("one way", pills.one_way), ("both ways", pills.both_ways)] {
                assert!(!line.passes_through(&pill.to_rounded_rect(0.0)), "{way}: {name} off the line");
                for card in &canvas.cards {
                    let apart = card.shape(0.0).rect().intersect(pill).area() <= 0.0;
                    assert!(apart, "{way}: {name} off {}", card.server.id);
                }
                let (a, b) = (canvas.view_of(pill.origin()), canvas.view_of(Point::new(pill.x1, pill.y1)));
                assert!(a.x >= 0.0 && a.y >= 0.0 && b.x <= width && b.y <= height, "{way}: {name} in the view");
            }
        });
    }
}

#[test]
fn a_line_drawn_up_into_a_card_by_touch_shows_its_pills_above_the_finger_and_they_stay_while_it_slides_to_them() {
    let positions =
        json!({ "positions": { "s": [0.0, 260.0], "w": [0.0, 0.0], "l": [0.0, 520.0] }, "changed_at": 5.0 });
    let touch = json!({ "touch": true });
    let options = json!({ "map": positions, "width": 402, "height": 760, "touch": true });
    let (mut board, _) = Board::open(servers(), json!([]), options);
    board.click(p(0.0, 260.0), touch.clone());
    let handle = board.with(|canvas| super::canvas::handle(canvas.card("s").unwrap().shape(0.0).rect(), Side::Top));
    let workshop = board.with(|canvas| canvas.card("w").unwrap().shape(0.0).rect());
    let finger = p(20.0, workshop.y1 - 4.0);
    board.pointer("down", handle, touch.clone());
    board.pointer("move", finger, touch.clone());
    let target = |board: &Board| {
        board.with(|canvas| match &canvas.gesture {
            Some(Gesture::Connect { target: Some(target), .. }) => target.clone(),
            _ => panic!("the line snaps to workshop"),
        })
    };
    let placed = target(&board).pills;
    let zoom = board.with(|canvas| canvas.zoom.value);
    for pill in [placed.one_way, placed.both_ways] {
        assert!(pill.y1 <= finger.y - 48.0 / zoom, "above the finger: {pill:?}");
        assert!(pill.intersect(workshop).area() <= 0.0, "off the card: {pill:?}");
    }
    let middle = (placed.one_way.x0 + placed.both_ways.x1) / 2.0;
    assert!((middle - workshop.center().x).abs() < 0.5, "centred on the card: {placed:?} {workshop:?}");
    board.pointer("move", workshop.center(), touch.clone());
    assert!(!target(&board).both, "on the card's body, one way");
    let short = p(placed.both_ways.center().x, placed.both_ways.y1 + 24.0 / zoom);
    board.pointer("move", short, touch.clone());
    assert!(target(&board).both, "a fingertip short of the pill takes it");
    assert_eq!(target(&board).pills, placed, "where they were placed, as the finger slides to them");
    let up = board.pointer("up", short, touch);
    assert_eq!(links(&up), both("s", "w"));
}

#[test]
fn a_line_from_lab_up_into_studio_shows_the_both_ways_pill_outside_studio() {
    let mut board = Board::standard();
    board.pointer("down", p(0.0, 144.0), json!({}));
    let frame = board.pointer("move", p(-200.0, 10.0), json!({}));
    let items = frame["scene"]["items"].as_array().unwrap();
    let pill = items
        .iter()
        .find(|item| item["kind"] == "rect" && item["rx"].as_f64() == Some(14.0 * frame["zoom"].as_f64().unwrap()))
        .expect("the pill");
    let pill = kurbo::Rect::from_origin_size(
        (pill["x"].as_f64().unwrap(), pill["y"].as_f64().unwrap()),
        (pill["width"].as_f64().unwrap(), pill["height"].as_f64().unwrap()),
    );
    let studio = card_rects(&board)[0];
    assert!(studio.intersect(pill).area() <= 0.0, "the pill {pill:?} outside studio {studio:?}");
}

#[test]
fn a_tip_near_a_card_never_covers_one() {
    let mut board = Board::open(servers(), json!([{ "from": "s", "to": "w" }]), json!({})).0;
    let cards = card_rects(&board);
    for (hover, what) in
        [(p(-82.0, 0.0), "studio's handle"), (p(70.0, 0.0), "the lane near workshop"), (p(82.0, 0.0), "workshop's end")]
    {
        let frame = board.pointer("hover", hover, json!({}));
        let tip = &frame["tip"];
        assert!(tip.is_object(), "{what} has a tip");
        let width = tip["text"].as_str().unwrap().chars().count() as f64 * 12.0 * 0.6 + 16.0;
        let rect =
            kurbo::Rect::from_origin_size((tip["x"].as_f64().unwrap(), tip["y"].as_f64().unwrap()), (width, 26.0));
        assert!(cards.iter().all(|card| card.intersect(rect).area() <= 0.0), "{what}: {rect:?} covers a card");
        assert!(rect.x0 >= 0.0 && rect.y0 >= 0.0 && rect.x1 <= 800.0 && rect.y1 <= 600.0, "{what}: inside the view");
    }
}

/// Two connections' runs lying side by side closer than 18 points between their lanes, and the
/// times their routes cross.
fn clashes(wires: &[(Route, f64)]) -> (Vec<String>, usize) {
    let mut beside = Vec::new();
    let mut crossings = 0;
    for (i, (one, one_width)) in wires.iter().enumerate() {
        for (other, other_width) in &wires[i + 1..] {
            for p in one.points.windows(2) {
                for q in other.points.windows(2) {
                    let (across, other_across) = (p[0].y == p[1].y, q[0].y == q[1].y);
                    if across == other_across {
                        let (a0, a1, b0, b1, apart) = match across {
                            true => (
                                p[0].x.min(p[1].x),
                                p[0].x.max(p[1].x),
                                q[0].x.min(q[1].x),
                                q[0].x.max(q[1].x),
                                (p[0].y - q[0].y).abs(),
                            ),
                            false => (
                                p[0].y.min(p[1].y),
                                p[0].y.max(p[1].y),
                                q[0].y.min(q[1].y),
                                q[0].y.max(q[1].y),
                                (p[0].x - q[0].x).abs(),
                            ),
                        };
                        if a1.min(b1) - a0.max(b0) > 1.0 && apart < 18.0 + one_width + other_width - 1e-6 {
                            beside.push(format!("{p:?} beside {q:?}"));
                        }
                    } else {
                        let (h, v) = if across { (p, q) } else { (q, p) };
                        let inside = |x: f64, a: f64, b: f64| x > a.min(b) + 1e-6 && x < a.max(b) - 1e-6;
                        crossings += usize::from(inside(v[0].x, h[0].x, h[1].x) && inside(h[0].y, v[0].y, v[1].y));
                    }
                }
            }
        }
    }
    (beside, crossings)
}

fn routed(board: &Board) -> Vec<(Route, f64)> {
    board.with(|canvas| {
        canvas
            .wires()
            .into_iter()
            .map(|wire| {
                let width = if canvas.has(&wire.a, &wire.b) && canvas.has(&wire.b, &wire.a) { 4.5 } else { 0.0 };
                (wire.route, width)
            })
            .collect()
    })
}

fn clear_of_cards(board: &Board) {
    board.with(|canvas| {
        for wire in canvas.wires() {
            for card in canvas.cards.iter().filter(|card| card.server.id != wire.a && card.server.id != wire.b) {
                assert!(
                    !wire.route.passes_through(&card.shape(0.0)),
                    "{}–{} crosses {}",
                    wire.a,
                    wire.b,
                    card.server.id
                );
            }
        }
    });
}

#[test]
fn a_two_by_two_with_every_pair_linked_keeps_its_connections_apart_and_crosses_least() {
    let grid = json!({ "s": [-230.0, -110.8], "w": [230.0, -110.8], "l": [-230.0, 110.8], "p": [230.0, 110.8] });
    let board = four(grid, both_ways(&[("s", "w"), ("s", "l"), ("w", "p"), ("l", "p"), ("s", "p"), ("l", "w")]));
    let wires = routed(&board);
    let (beside, crossings) = clashes(&wires);
    assert!(beside.is_empty(), "connections share a run: {beside:?}");
    assert!(crossings <= 2, "{crossings} crossings: {wires:?}");
    clear_of_cards(&board);
    board.with(|canvas| {
        let straight = |a: &str, b: &str| {
            canvas
                .wires()
                .into_iter()
                .find(|wire| wire.a == a && wire.b == b)
                .is_some_and(|wire| wire.route.points.len() == 2)
        };
        assert!(
            straight("s", "w") && straight("l", "p") && straight("l", "s") && straight("p", "w"),
            "the aligned pairs straight"
        );
    });
}

#[test]
fn three_and_six_servers_with_every_pair_linked_route_apart_and_clear_of_cards() {
    let names = ["a", "b", "c", "d", "e", "f"];
    for count in [3, 6] {
        let servers: Vec<Value> =
            names[..count].iter().map(|name| json!({ "id": name, "name": name, "online": true })).collect();
        let links: Vec<Value> = (0..count)
            .flat_map(|i| (0..count).filter(move |j| *j != i).map(move |j| json!({ "from": names[i], "to": names[j] })))
            .collect();
        let (board, _) = Board::open(json!(servers), json!(links), json!({}));
        let wires = routed(&board);
        assert_eq!(wires.len(), count * (count - 1) / 2);
        let (beside, crossings) = clashes(&wires);
        assert!(beside.is_empty(), "{count}: connections share a run: {beside:?}");
        assert!(crossings <= if count == 3 { 0 } else { 7 }, "{count}: {crossings} crossings");
        clear_of_cards(&board);
    }
}

#[test]
fn the_wheel_pressed_pans_from_over_a_card_and_moves_no_card() {
    let mut board = Board::standard();
    let card = |board: &Board| board.with(|canvas| canvas.card("s").unwrap().shape(0.0).rect());
    let before = card(&board);
    let start = board.view(before.center());
    for (phase, x) in [("down", 0.0), ("move", 40.0), ("move", 100.0), ("up", 100.0)] {
        board.ask(json!({ "op": "pointer", "phase": phase, "x": start.x + x, "y": start.y, "button": "middle" }));
    }
    board.settle();

    assert_eq!(card(&board), before);
    let moved = board.view(before.center()) - start;
    assert!((moved.x - 100.0).abs() < 0.5 && moved.y.abs() < 0.5, "{moved:?}");
}

#[test]
fn a_scroll_that_zooms_zooms_without_keys_and_one_that_doesnt_pans() {
    let mut board = Board::standard();
    board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 0, "dy": 30, "zoom": true }));
    assert!(board.settle()["zoom"].as_f64().unwrap() > 1.0);

    let before = board.view(Point::new(0.0, 0.0));
    let zoom = board.settle()["zoom"].clone();
    board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 30, "dy": 0 }));
    assert_eq!(board.settle()["zoom"], zoom);
    assert!(board.view(Point::new(0.0, 0.0)) != before, "it panned");
}

#[test]
fn a_diagonal_link_crosses_another_rather_than_going_round_the_outside() {
    let grid = json!({ "s": [-150.0, -90.0], "w": [150.0, -90.0], "l": [-150.0, 90.0], "p": [150.0, 90.0] });
    let links = json!([
        { "from": "s", "to": "w" }, { "from": "l", "to": "s" }, { "from": "l", "to": "w" }, { "from": "l", "to": "p" },
        { "from": "w", "to": "p" }, { "from": "p", "to": "w" }, { "from": "s", "to": "p" },
    ]);
    let board = four(grid, links);
    board.with(|canvas| {
        let frame = canvas.cards.iter().map(|card| card.shape(0.0).rect()).reduce(|a, b| a.union(b)).unwrap();
        for wire in canvas.wires() {
            let bounds = wire.route.bounds();
            assert!(
                frame.inflate(1.0, 1.0).contains_rect(bounds),
                "{}–{} leaves {frame:?}: {:?}",
                wire.a,
                wire.b,
                wire.route.points
            );
        }
    });
    clear_of_cards(&board);
    let (beside, _) = clashes(&routed(&board));
    assert!(beside.is_empty(), "connections share a run: {beside:?}");
}

#[test]
fn a_dragged_card_stays_under_the_pointer_and_lands_on_the_grid() {
    let mut board = Board::standard();
    let at = |board: &Board| board.with(|canvas| canvas.card("s").unwrap().at.value());
    let start = at(&board);
    board.pointer("down", start, json!({}));
    board.pointer("move", start + Vec2::new(30.0, 7.0), json!({}));
    assert_eq!(at(&board), start + Vec2::new(30.0, 7.0), "under the pointer at once, off the grid");

    board.pointer("up", start + Vec2::new(30.0, 7.0), json!({}));
    let landed = at(&board);
    assert_eq!(landed, on_grid(landed));
}

fn in_view(board: &Board, id: &str) -> bool {
    let (rect, size) = board.with(|canvas| (canvas.card(id).unwrap().shape(0.0).rect(), canvas.size));
    let (a, b) = (board.view(Point::new(rect.x0, rect.y0)), board.view(Point::new(rect.x1, rect.y1)));
    a.x >= 0.0 && a.y >= 0.0 && b.x <= size.x && b.y <= size.y
}

#[test]
fn a_new_server_brings_the_canvas_back_to_every_card_after_it_was_zoomed() {
    let mut board = Board::standard();
    for _ in 0..6 {
        board.command(json!({ "name": "zoom_in" }));
    }
    board.settle();
    let mut four = servers();
    four.as_array_mut().unwrap().push(json!({ "id": "n", "name": "new", "platform": "macos", "online": true }));
    board.ask(json!({ "op": "update", "servers": four }));
    board.settle();

    assert!(["s", "w", "l", "n"].iter().all(|id| in_view(&board, id)));
}

#[test]
fn shown_again_the_canvas_fits_its_cards() {
    let mut board = Board::standard();
    board.ask(json!({ "op": "scroll", "x": 400, "y": 300, "dx": 2000, "dy": 0 }));
    board.settle();
    assert!(!in_view(&board, "w"));

    board.ask(json!({ "op": "shown" }));
    board.settle();
    assert!(["s", "w", "l"].iter().all(|id| in_view(&board, id)));
}

fn groups(frame: &Value) -> Vec<Vec<String>> {
    frame["changes"]["groups"]
        .as_array()
        .expect("the frame changes the groups")
        .iter()
        .map(|group| group["members"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect())
        .collect()
}

#[test]
fn grouped_servers_share_their_links_and_keep_sharing_them() {
    let (mut board, _) = Board::open(servers(), json!([{ "from": "l", "to": "s" }]), json!({}));
    board.click(Point::new(-200.0, 0.0), json!({}));
    board.click(Point::new(200.0, 0.0), json!({ "modifiers": { "shift": true } }));
    let toolbar = board.ask(json!({ "op": "tick" }))["toolbar"]["items"].clone();
    assert!(toolbar.as_array().unwrap().iter().any(|item| item["title"] == "Group selected"));
    let grouped = board.command(json!({ "name": "group_selected" }));
    assert_eq!(groups(&grouped), [["s", "w"]]);
    let shared = BTreeSet::from([("l".to_owned(), "s".to_owned()), ("l".to_owned(), "w".to_owned())]);
    assert_eq!(links(&grouped), shared, "lab controls workshop too, as it did studio");
    assert_eq!(grouped["toast"]["text"], "Grouped studio & workshop");

    let cut = board.command(json!({ "name": "remove_link", "a": "l", "b": "w" }));
    assert_eq!(links(&cut), BTreeSet::new(), "cutting one member's link cuts the group's");
    let made = board.command(json!({ "name": "link_to", "from": "s", "to": "l" }));
    let mut every = both("s", "l");
    every.extend(both("w", "l"));
    assert_eq!(links(&made), every);
    assert_eq!(made["toast"]["text"], "Connected studio & workshop and lab");
}

#[test]
fn arranging_keeps_a_group_together_and_the_others_out_of_its_frame() {
    let links = json!([{ "from": "l", "to": "s" }, { "from": "l", "to": "w" }]);
    let servers = json!([
        { "id": "s", "name": "studio", "platform": "macos", "online": true },
        { "id": "w", "name": "workshop", "platform": "macos", "online": true },
        { "id": "l", "name": "lab", "platform": "linux", "online": false },
    ]);
    for (width, height) in [(760, 436), (560, 436), (420, 600), (360, 400)] {
        let groups =
            json!({ "map": null, "width": width, "height": height, "groups": [{ "id": "g", "members": ["s", "w"] }] });
        let (board, _) = Board::open(servers.clone(), links.clone(), groups);
        let (frame, lab) = board.with(|canvas| {
            (canvas.group_rect(&canvas.groups[0]).unwrap(), canvas.card("l").unwrap().shape(0.0).rect())
        });
        assert!(
            frame.intersect(lab).area() <= 0.0,
            "at {width}×{height}, lab at {lab:?} lies in the group's frame {frame:?}"
        );
    }
}

#[test]
fn grouping_servers_with_another_between_them_moves_it_out_of_the_group() {
    let column = json!({ "positions": { "s": [0.0, 0.0], "l": [0.0, 200.0], "w": [0.0, 400.0] }, "changed_at": 5.0 });
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "map": column, "width": 390, "height": 700 }));
    board.click(Point::new(0.0, 0.0), json!({}));
    board.click(Point::new(0.0, 400.0), json!({ "modifiers": { "shift": true } }));
    let grouped = board.command(json!({ "name": "group_selected" }));
    assert!(grouped["changes"]["map"].is_object(), "the cards moved: {}", grouped["changes"]);
    board.settle();
    let (frame, lab) = board
        .with(|canvas| (canvas.group_rect(&canvas.groups[0]).unwrap(), canvas.card("l").unwrap().shape(0.0).rect()));
    assert!(frame.intersect(lab).area() <= 0.0, "lab at {lab:?} lies in the group's frame {frame:?}");
    board.command(json!({ "name": "undo" }));
    board.settle();
    assert_eq!(board.with(|canvas| canvas.card("l").unwrap().at.target()), Point::new(0.0, 200.0), "undo puts it back");
}

#[test]
fn fitting_leaves_room_for_a_group_s_name() {
    let (mut board, _) =
        Board::open(servers(), json!([]), json!({ "height": 320, "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    board.command(json!({ "name": "fit" }));
    board.settle();
    let (frame, area) = board.with(|canvas| (canvas.group_rect(&canvas.groups[0]).unwrap(), canvas.area()));
    let top = board.with(|canvas| canvas.view_of(frame.origin()).y);
    assert!(top >= area.y0, "the group's frame starts at {top}, above the canvas at {}", area.y0);
}

#[test]
fn a_group_moves_as_one_and_ungrouping_keeps_the_links() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    let frame = board.with(|canvas| canvas.group_rect(&canvas.groups[0]).unwrap());
    let ys = |board: &Board| {
        board.with(|canvas| [canvas.card("s").unwrap().at.target().y, canvas.card("w").unwrap().at.target().y])
    };
    let before = ys(&board);
    let edge = Point::new(frame.x0 + 30.0, frame.y0 + 4.0);
    board.drag(edge, &[edge + Vec2::new(0.0, 40.0)], json!({}));
    board.settle();
    assert_eq!(ys(&board), before.map(|y| y + 40.0), "dragging the frame moves both of its servers");
    assert_eq!(board.with(|canvas| canvas.selected.len()), 0);

    board.click(edge + Vec2::new(0.0, 40.0), json!({}));
    assert_eq!(board.with(|canvas| canvas.selected.clone()), BTreeSet::from(["s".to_owned(), "w".to_owned()]));
    let ungrouped = board.command(json!({ "name": "ungroup", "group": "g" }));
    assert_eq!(groups(&ungrouped), Vec::<Vec<String>>::new());
    assert!(ungrouped["changes"]["links"].is_null());
    let undone = board.command(json!({ "name": "undo" }));
    assert_eq!(groups(&undone), [["s", "w"]]);
}

#[test]
fn on_touch_the_select_tool_picks_several_cards_to_group() {
    let (mut board, frame) = Board::open(servers(), json!([]), json!({ "touch": true }));
    let select = frame["toolbar"]["items"].as_array().unwrap().iter().find(|item| item["title"] == "Select").cloned();
    let select = select.expect("touch has the Select tool");
    assert_eq!(select["selected"], false);
    board.command(select["command"].clone());
    board.click(Point::new(-200.0, 0.0), json!({ "touch": true }));
    let frame = board.click(Point::new(200.0, 0.0), json!({ "touch": true }));
    assert_eq!(frame["selection"]["cards"], json!(["s", "w"]));
    assert!(frame["toolbar"]["items"].as_array().unwrap().iter().any(|item| item["title"] == "Group selected"));
    let grouped = board.command(json!({ "name": "group_selected" }));
    assert_eq!(groups(&grouped), [["s", "w"]]);
    assert_eq!(grouped["tool"], "pointer", "grouping puts the Select tool down");
}

#[test]
fn grouping_stacks_the_servers_as_far_apart_as_the_frame_reaches_past_them_and_drops_the_links_between_them() {
    let (mut board, _) = Board::open(servers(), json!([{ "from": "s", "to": "w" }]), json!({}));
    board.click(Point::new(-200.0, 0.0), json!({}));
    board.click(Point::new(200.0, 0.0), json!({ "modifiers": { "shift": true } }));
    let grouped = board.command(json!({ "name": "group_selected" }));
    assert_eq!(links(&grouped), BTreeSet::new(), "a group's servers don't control each other");
    board.settle();
    let (studio, workshop) =
        board.with(|canvas| (canvas.card("s").unwrap().shape(0.0).rect(), canvas.card("w").unwrap().shape(0.0).rect()));
    assert_eq!(studio.x0, workshop.x0, "one under the other");
    assert_eq!(workshop.y0 - studio.y1, super::canvas::GROUP_PAD);
    assert_eq!(studio.height(), super::canvas::MEMBER_HEIGHT, "the group shows the links, not its cards");
    let frame = board.with(|canvas| canvas.group_rect(&canvas.groups[0]).unwrap());
    assert_eq!(studio.x0 - frame.x0, workshop.y0 - studio.y1, "its padding is the gap between its servers");
    let origin = super::canvas::GRID_ORIGIN;
    let on_dots = |v: f64, origin: f64| ((v - origin) / super::canvas::GRID).fract().abs() < 1e-9;
    assert!(
        on_dots(frame.x0, origin.x)
            && on_dots(frame.x1, origin.x)
            && on_dots(frame.y0, origin.y)
            && on_dots(frame.y1, origin.y),
        "the frame's edges lie on the grid's dots: {frame:?}"
    );

    let made = board.command(json!({ "name": "link_to", "from": "s", "to": "w" }));
    assert!(made["changes"]["links"].is_null(), "no link is made inside a group: {}", made["changes"]);
}

#[test]
fn the_settings_button_in_a_groups_header_edits_the_group_and_a_drag_from_it_moves_the_group() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    let button = board.with(|canvas| canvas.group_settings(&canvas.groups[0]).unwrap());
    let edited = board.click(button.center(), json!({}));
    assert_eq!(edited["edit_group"]["group"], "g");
    assert_eq!(edited["edit_group"]["title"], "Edit Group");

    let before = board.with(|canvas| canvas.card("s").unwrap().at.target());
    let frames = board.drag(button.center(), &[button.center() + Vec2::new(80.0, 40.0)], json!({}));
    assert!(frames.iter().all(|frame| frame["edit_group"].is_null()), "a drag doesn't open it");
    let after = board.with(|canvas| canvas.card("s").unwrap().at.target());
    assert_ne!(before, after, "the group moved");
}

#[test]
fn a_link_the_group_shares_is_one_line_to_its_frame_counted_once() {
    let links = json!([{ "from": "l", "to": "s" }, { "from": "l", "to": "w" }]);
    let (board, _) = Board::open(servers(), links, json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    let (lines, frame, counts) = board.with(|canvas| {
        let group = &canvas.groups[0];
        let counts = (canvas.link_counts("l"), canvas.link_counts(&Engine::group_node(group)));
        (canvas.lines(), canvas.group_rect(group).unwrap(), counts)
    });
    assert_eq!(lines.len(), 1, "one line from lab to the group");
    let end = lines[0].route.end();
    let on_edge = (end.x - frame.x0).abs() < 0.5
        || (end.x - frame.x1).abs() < 0.5
        || (end.y - frame.y0).abs() < 0.5
        || (end.y - frame.y1).abs() < 0.5;
    assert!(on_edge, "the line ends at {end:?}, not on the frame {frame:?}");
    assert_eq!(counts, ((1, 0), (0, 1)), "lab controls one group, which one server controls");
}

#[test]
fn dragging_or_picking_a_grouped_server_takes_its_whole_group() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    let ys = |board: &Board| {
        board.with(|canvas| [canvas.card("s").unwrap().at.target().y, canvas.card("w").unwrap().at.target().y])
    };
    let before = ys(&board);
    let press = board.with(|canvas| canvas.card("s").unwrap().at.target());
    board.drag(press, &[press + Vec2::new(0.0, 40.0)], json!({}));
    board.settle();
    assert_eq!(ys(&board), before.map(|y| y + 40.0));
    board.click(press + Vec2::new(0.0, 40.0), json!({}));
    let picked = board.with(|canvas| canvas.selected.clone());
    assert_eq!(picked, BTreeSet::from(["s".to_owned(), "w".to_owned()]), "a grouped server is picked with its group");
}

#[test]
fn a_group_s_frame_lies_on_the_grid_after_opening_grouping_and_dragging() {
    use super::canvas::GRID_ORIGIN;
    let on_dots = |board: &Board| {
        let frame = board.with(|canvas| canvas.group_rect(&canvas.groups[0]).unwrap());
        let corner = frame.origin() - GRID_ORIGIN;
        let size = frame.size();
        [corner.x, corner.y, size.width, size.height].iter().all(|v| (v / 20.0 - (v / 20.0).round()).abs() < 1e-9)
    };
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    board.settle();
    assert!(on_dots(&board), "on opening");
    let press = board.with(|canvas| canvas.card("s").unwrap().at.target());
    board.drag(press, &[press + Vec2::new(13.0, 27.0)], json!({}));
    board.settle();
    assert!(on_dots(&board), "after a drag");

    let synced = json!({ "positions": { "s": [-200.0, 0.0], "w": [-200.0, 120.0] }, "changed_at": 50.0 });
    board.ask(json!({ "op": "update", "map": synced }));
    board.settle();
    assert!(on_dots(&board), "after places from another device");
}

#[test]
fn a_new_group_asks_for_its_name_and_icon_which_its_menu_changes_again() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({}));
    board.click(Point::new(-200.0, 0.0), json!({}));
    board.click(Point::new(200.0, 0.0), json!({ "modifiers": { "shift": true } }));
    let grouped = board.command(json!({ "name": "group_selected" }));
    let asked = &grouped["edit_group"];
    assert_eq!(asked["title"], "New Group");
    assert_eq!(
        (&asked["name"], &asked["placeholder"], &asked["icon"]),
        (&json!(""), &json!("studio & workshop"), &json!("group"))
    );
    let group = asked["group"].as_str().unwrap().to_owned();

    let named = board.command(json!({ "name": "save_group", "group": group, "title": "  minis ", "icon": "mac-mini" }));
    assert_eq!(named["changes"]["groups"][0]["name"], "minis");
    assert_eq!(named["changes"]["groups"][0]["icon"], "mac-mini");
    assert!(named["edit_group"].is_null(), "it asks once");

    let again = board.command(json!({ "name": "edit_group", "group": group }));
    assert_eq!(again["edit_group"]["title"], "Edit Group");
    assert_eq!((&again["edit_group"]["name"], &again["edit_group"]["icon"]), (&json!("minis"), &json!("mac-mini")));

    let unknown = board.command(json!({ "name": "save_group", "group": group, "title": "", "icon": "rocket" }));
    assert!(unknown["changes"]["groups"][0].get("name").is_none(), "a blank name goes back to its members'");
    assert_eq!(unknown["changes"]["groups"][0]["icon"], "mac-mini", "an icon it doesn't know changes nothing");

    let undone = board.command(json!({ "name": "undo" }));
    assert_eq!(undone["changes"]["groups"][0]["name"], "minis");
    let plain =
        board.command(json!({ "name": "save_group", "group": group, "title": "studio & workshop", "icon": "group" }));
    assert_eq!(plain["changes"]["groups"][0], json!({ "id": group, "members": ["s", "w"] }));
}

#[test]
fn a_straight_line_to_a_box_beside_a_taller_one_meets_it_at_its_middle() {
    let tall = Rect::new(0.0, 0.0, 260.0, 500.0);
    let short = Rect::new(400.0, 300.0, 640.0, 420.0);
    let level = route::straight(tall, Side::Right, short, Side::Left, 0.0);
    assert_eq!(level, Some(360.0), "not pinned to the short box's top");
}

#[test]
fn a_group_of_three_keeps_its_frame_on_the_grid_too() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({}));
    board.command(json!({ "name": "select_all" }));
    board.command(json!({ "name": "group_selected" }));
    board.settle();
    let (members, frame) =
        board.with(|canvas| (canvas.groups[0].members.len(), canvas.group_rect(&canvas.groups[0]).unwrap()));
    assert_eq!(members, 3);
    let origin = super::canvas::GRID_ORIGIN;
    let on_dots = |v: f64, origin: f64| ((v - origin) / super::canvas::GRID).fract().abs() < 1e-9;
    assert!(
        on_dots(frame.x0, origin.x)
            && on_dots(frame.x1, origin.x)
            && on_dots(frame.y0, origin.y)
            && on_dots(frame.y1, origin.y),
        "the frame's edges lie on the grid's dots: {frame:?}"
    );
}

#[test]
fn arranging_stacks_a_groups_servers_a_gap_apart() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    board.command(json!({ "name": "arrange" }));
    board.settle();
    let (studio, workshop) =
        board.with(|canvas| (canvas.card("s").unwrap().shape(0.0).rect(), canvas.card("w").unwrap().shape(0.0).rect()));
    let (top, bottom) = if studio.y0 < workshop.y0 { (studio, workshop) } else { (workshop, studio) };
    assert_eq!(bottom.y0 - top.y1, super::canvas::GROUP_PAD);
}

#[test]
fn a_group_s_links_route_apart_once_its_crowded_sides_spread_their_ends() {
    let servers = json!([
        { "id": "v", "name": "vibe", "platform": "linux", "online": true },
        { "id": "v2", "name": "vibe2", "platform": "linux", "online": true },
        { "id": "sp", "name": "spark", "platform": "linux", "online": true },
        { "id": "m1", "name": "ymini", "platform": "macos", "online": true },
        { "id": "m2", "name": "ymini2", "platform": "macos", "online": true },
        { "id": "mb", "name": "ymacb", "platform": "macos", "online": true },
    ]);
    let mut links = vec![json!({ "from": "v", "to": "v2" }), json!({ "from": "v2", "to": "v" })];
    for to in ["v", "v2", "sp"] {
        links.extend(["m1", "m2", "mb"].map(|from| json!({ "from": from, "to": to })));
    }
    links.extend(["m1", "m2"].map(|to| json!({ "from": "mb", "to": to })));
    let map = json!({ "positions": {
        "v": [163.0, 561.0], "v2": [163.0, 721.0], "sp": [163.0, 881.0],
        "m1": [493.0, 611.0], "m2": [493.0, 721.0], "mb": [462.0, 901.0],
    }, "changed_at": 5.0 });
    let groups = json!([{ "id": "g", "name": "minis", "members": ["m1", "m2"] }]);
    let (board, _) = Board::open(servers, json!(links), json!({ "map": map, "groups": groups }));
    let (beside, _) = clashes(&routed(&board));
    assert!(beside.is_empty(), "connections share a run: {beside:?}");
}

#[test]
fn a_group_lifts_and_grows_in_place_of_its_servers() {
    let (mut board, _) = Board::open(servers(), json!([]), json!({ "groups": [{ "id": "g", "members": ["s", "w"] }] }));
    let (rest, studio, lab) = board.with(|canvas| {
        let card = |id| canvas.card(id).unwrap().shape(0.0).rect();
        (canvas.group_rect(&canvas.groups[0]).unwrap(), card("s"), card("l"))
    });
    board.pointer("hover", studio.center(), json!({}));
    let hovered = board.settle();
    let blurs = |fill: &str| -> Vec<f64> {
        let items = hovered["scene"]["items"].as_array().unwrap().iter();
        let shadowed =
            items.filter(|item| item["kind"] == "rect" && item["fill"] == fill && item["shadow"].is_object());
        shadowed.map(|item| item["shadow"]["blur"].as_f64().unwrap()).collect()
    };
    let (group, cards) = (blurs("background-secondary"), blurs("card"));
    assert_eq!(group.len(), 1);
    assert!(cards.iter().all(|blur| *blur < group[0]), "the group lifts, not its servers: {group:?} {cards:?}");
    assert!(cards.windows(2).all(|pair| pair[0] == pair[1]), "no server lifts on its own: {cards:?}");

    let side = super::canvas::nearest_side(lab, rest.center());
    board.pointer("hover", super::canvas::handle(lab, side), json!({}));
    board.pointer("down", super::canvas::handle(lab, side), json!({}));
    board.pointer("move", Point::new(rest.center().x, rest.y1 + 8.0), json!({}));
    board.settle();
    let (grown, member) = board
        .with(|canvas| (canvas.group_rect(&canvas.groups[0]).unwrap(), canvas.card("s").unwrap().shape(0.0).rect()));
    assert!(grown.width() > rest.width() && grown.contains(rest.center()), "the group grows: {rest:?} → {grown:?}");
    assert_eq!(member.size(), studio.size(), "its servers keep their size");
}

#[test]
fn a_grouped_server_is_its_group_to_the_pointer() {
    let groups = json!({ "groups": [{ "id": "g", "name": "minis", "members": ["s", "w"] }] });
    let (mut board, _) = Board::open(servers(), json!([]), groups);
    let (frame, settings, studio, lab) = board.with(|canvas| {
        let group = &canvas.groups[0];
        let card = |id| canvas.card(id).unwrap().shape(0.0).rect();
        (canvas.group_rect(group).unwrap(), canvas.group_settings(group).unwrap(), card("s"), card("l"))
    });
    let header = Point::new(frame.x0 + 40.0, frame.y0 + 10.0);
    assert!(!settings.contains(header));
    let sockets = |frame: &Value| -> Vec<Point> {
        let items = frame["scene"]["items"].as_array().unwrap().iter();
        let rings = items.filter(|item| item["kind"] == "circle" && item["stroke"]["color"] == "primary");
        rings.map(|item| p(item["cx"].as_f64().unwrap(), item["cy"].as_f64().unwrap())).collect()
    };
    for at in [studio.center(), header] {
        let hovered = board.pointer("hover", at, json!({}));
        assert_eq!(hovered["cursor"], "grab");
        let socket = board.view(super::canvas::handle(frame, super::canvas::nearest_side(frame, at)));
        assert_eq!(
            sockets(&hovered),
            [p(socket.x.round(), socket.y.round())],
            "one socket on the frame, hovered at {at:?}"
        );
    }

    let member = board.pointer("down", studio.center(), json!({ "button": "secondary" }));
    let titles: Vec<&str> =
        member["menu"]["items"].as_array().unwrap().iter().filter_map(|item| item["title"].as_str()).collect();
    assert_eq!(titles, ["Edit Group", "Ungroup"], "a member's menu is its group's");
    board.pointer("up", studio.center(), json!({}));
    let other = board.pointer("down", lab.center(), json!({ "button": "secondary" }));
    board.pointer("up", lab.center(), json!({}));
    let to: Vec<&str> = other["menu"]["items"][1]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["title"].as_str())
        .collect();
    assert_eq!(to, ["minis"], "the group is one server to connect to");

    board.pointer("down", header, json!({ "modifiers": { "alt": true } }));
    let connecting = board.with(|canvas| matches!(canvas.gesture, Some(super::canvas::Gesture::Connect { .. })));
    assert!(connecting, "⌥ draws a line from anywhere on the group");
}

#[test]
fn the_group_s_sheet_lists_its_servers_and_saving_takes_out_those_removed_as_long_as_two_stay() {
    let minis = json!({ "groups": [{ "id": "g", "name": "minis", "members": ["s", "w", "l"] }] });
    let (mut board, _) = Board::open(servers(), json!([]), minis);
    let asked = board.command(json!({ "name": "edit_group", "group": "g" }));
    let members: Vec<&str> =
        asked["edit_group"]["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(members, ["studio", "workshop", "lab"]);

    let all = json!({ "name": "save_group", "group": "g", "title": "minis", "icon": "group", "removed": ["w", "l"] });
    assert!(board.command(all)["changes"]["groups"].is_null(), "a group keeps two servers");

    let one = json!({ "name": "save_group", "group": "g", "title": "minis", "icon": "group", "removed": ["w"] });
    let saved = board.command(one);
    assert_eq!(groups(&saved), [["s", "l"]]);
    assert_eq!(saved["toast"]["text"], "Removed workshop from minis");
    board.settle();
    let (frame, workshop) = board
        .with(|canvas| (canvas.group_rect(&canvas.groups[0]).unwrap(), canvas.card("w").unwrap().shape(0.0).rect()));
    assert!(frame.intersect(workshop).area() <= 0.0, "workshop leaves the frame: {workshop:?} {frame:?}");
    assert_eq!(groups(&board.key("z", json!({ "cmd": true }))), [["s", "w", "l"]], "one undo puts it back");
}
