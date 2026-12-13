//! A bot's face as the core draws it: an outline and two eyes stroked in the bot's colour, with
//! round caps and joins, the stroke growing with the face. A group chat's avatar is its members'
//! faces overlapped, the first on top. Where a face says how its bot is, its eyes move: they glance
//! from side to side while it works, look up while it waits for the user and blink now and then
//! while it rests. Only the face is painted again as they move, and not at all while they hold
//! still or the system asks for less motion.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use lyon::tessellation::{LineCap, LineJoin, StrokeOptions};
use motile_core::bots::face::Segment;
use motile_core::bots::{BotSection, BotView, FaceDrawing};

use crate::theme::colors;

/// The colour of a face's token, as `bot-blue`.
pub fn face_color(token: &str, cx: &App) -> Hsla {
    let c = colors(cx);
    c.named(token).unwrap_or(c.foreground)
}

/// The face, `side` points square.
pub fn bot_face(drawing: &FaceDrawing, color: Hsla, side: f32) -> Div {
    let drawing = drawing.clone();
    div().flex_none().size(px(side)).child(
        canvas(|_, _, _| {}, move |bounds, _, window, _| paint_face(&drawing, color, None, Pose::REST, bounds, window))
            .size_full(),
    )
}

/// The face, `side` points square, hiding what lies behind it along its outline with `backdrop`,
/// the colour of what it lies on.
pub fn backed_face(drawing: &FaceDrawing, color: Hsla, side: f32, backdrop: Hsla) -> Div {
    let drawing = drawing.clone();
    div().flex_none().size(px(side)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_face(&drawing, color, Some(backdrop), Pose::REST, bounds, window),
        )
        .size_full(),
    )
}

/// How far the face's lowest ink stays above its bottom, `side` points square.
pub fn ink_below(drawing: &FaceDrawing, side: f32) -> f32 {
    let lowest = |from: f64, ys: &[f64]| -> f64 {
        (0..=32).map(|step| bezier(from, ys, step as f64 / 32.)).fold(f64::MIN, f64::max)
    };
    let mut at = 0.;
    let mut low = drawing.eyes.iter().map(|eye| eye.bottom).fold(f64::MIN, f64::max);
    for segment in &drawing.body {
        let (end, curve) = match *segment {
            Segment::Move { y, .. } | Segment::Line { y, .. } => (y, lowest(at, &[y])),
            Segment::Quad { y1, y, .. } => (y, lowest(at, &[y1, y])),
            Segment::Cubic { y1, y2, y, .. } => (y, lowest(at, &[y1, y2, y])),
            Segment::Close => (at, at),
        };
        (at, low) = (end, low.max(curve));
    }
    let scale = side as f64 / drawing.size;
    (side as f64 - (low + drawing.stroke / 2.) * scale).max(0.) as f32
}

/// A Bézier curve's coordinate `t` along it, from `from` through `rest`.
fn bezier(from: f64, rest: &[f64], t: f64) -> f64 {
    let mut points: Vec<f64> = std::iter::once(from).chain(rest.iter().copied()).collect();
    while points.len() > 1 {
        points = points.windows(2).map(|pair| pair[0] + (pair[1] - pair[0]) * t).collect();
    }
    points[0]
}

/// How a bot is, as its eyes show it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    Still,
    Idle,
    Working,
    NeedsYou,
}

impl Mood {
    pub fn of(bot: &BotView) -> Self {
        match bot.section {
            BotSection::Asleep => Self::Still,
            _ if bot.needs_you => Self::NeedsYou,
            BotSection::Working => Self::Working,
            BotSection::Active => Self::Idle,
        }
    }

    /// Its eyes' moves, each to a value over a time, eased or not, round and round.
    fn moves(self) -> &'static [(f32, f32, bool)] {
        match self {
            Self::Still => &[],
            Self::Idle => &[(1., 5.5, false), (0.1, 0.08, false), (1., 0.12, false)],
            Self::Working => &[
                (-1., 0.35, true),
                (-1., 0.8, false),
                (1., 0.5, true),
                (1., 0.8, false),
                (0., 0.35, true),
                (0., 0.6, false),
            ],
            Self::NeedsYou => &[(1., 0.3, true), (1., 1.6, false), (0., 0.3, true), (0., 1.0, false)],
        }
    }

    /// Where the eyes are `elapsed` seconds in, and how long they hold there: none while they move.
    fn pose(self, elapsed: f32) -> (Pose, Option<f32>) {
        let moves = self.moves();
        let Some(&(last, ..)) = moves.last() else { return (Pose::REST, Some(f32::INFINITY)) };
        let cycle: f32 = moves.iter().map(|(_, duration, _)| duration).sum();
        let (mut from, mut at) = (last, elapsed % cycle);
        for &(to, duration, eased) in moves {
            if at >= duration {
                (from, at) = (to, at - duration);
                continue;
            }
            let share = at / duration;
            let share = if eased { share * share * (3. - 2. * share) } else { share };
            let value = from + (to - from) * share;
            let holds = (from == to).then_some(duration - at);
            let pose = match self {
                Self::Idle => Pose { open: value, ..Pose::REST },
                Self::Working => Pose { dx: value * 1.5, ..Pose::REST },
                _ => Pose { dx: value * 0.8, dy: -value * 1.6, open: 1. },
            };
            return (pose, holds);
        }
        (Pose::REST, None)
    }
}

/// Where the eyes are from where the drawing puts them, in the drawing's units, and how open.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Pose {
    dx: f32,
    dy: f32,
    open: f32,
}

impl Pose {
    const REST: Self = Self { dx: 0., dy: 0., open: 1. };
}

/// The face, `side` points square, its eyes showing `mood`.
pub fn moving_face(drawing: &FaceDrawing, color: Hsla, side: f32, mood: Mood) -> Div {
    let drawing = drawing.clone();
    let mood = if crate::media::native::reduces_motion() { Mood::Still } else { mood };
    div().flex_none().size(px(side)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let (pose, holds) = mood.pose(started().elapsed().as_secs_f32());
                paint_face(&drawing, color, None, pose, bounds, window);
                match holds {
                    None => wake_in(MOVING_FRAME, window, cx),
                    Some(seconds) if seconds.is_finite() => wake_in(Duration::from_secs_f32(seconds), window, cx),
                    Some(_) => {}
                }
            },
        )
        .size_full(),
    )
}

/// How often moving eyes are painted again: a point or two of a move needs no more, and the
/// window is spared the display's rate.
const MOVING_FRAME: Duration = Duration::from_millis(50);

/// When the faces' moves started, which every face keeps to.
fn started() -> Instant {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    *STARTED.get_or_init(Instant::now)
}

thread_local! {
    static WAKE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Paints the window again once `after` has gone, unless it is already to be painted by then.
fn wake_in(after: Duration, window: &mut Window, cx: &mut App) {
    let now = Instant::now();
    let at = now + after;
    if WAKE.get().is_some_and(|wake| wake > now && wake <= at) {
        return;
    }
    WAKE.set(Some(at));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(after).await;
        let _ = handle.update(cx, |_, window, _| window.refresh());
    })
    .detach();
}

/// The first faces of a group chat's members in a square `side` points wide, each over the next,
/// which it hides where they overlap with `backdrop`, the colour of what they lie on.
pub fn group_faces(faces: &[(FaceDrawing, Hsla)], side: f32, backdrop: Hsla) -> Div {
    let shown: Vec<(FaceDrawing, Hsla)> = faces.iter().take(3).cloned().collect();
    div().flex_none().size(px(side)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let places = places(shown.len(), side);
                for ((drawing, color), (x, y, face)) in shown.iter().zip(places).rev() {
                    let at = Bounds::new(bounds.origin + point(px(x), px(y)), size(px(face), px(face)));
                    paint_face(drawing, *color, Some(backdrop), Pose::REST, at, window);
                }
            },
        )
        .size_full(),
    )
}

/// How wide the ring a face in front clears round it is, in its strokes.
const KNOCKOUT: f32 = 3.;

/// Where each of `count` faces lies in a square `side` wide, and how wide it is.
fn places(count: usize, side: f32) -> Vec<(f32, f32, f32)> {
    match count {
        0 => Vec::new(),
        1 => vec![(0., 0., side)],
        2 => {
            let face = side * 0.72;
            vec![(0., 0., face), (side - face, side - face, face)]
        }
        _ => {
            let face = side * 0.62;
            vec![(0., 0., face), (side - face, 0., face), ((side - face) / 2., side - face, face)]
        }
    }
}

/// The face in `bounds`, as a chip's lead.
pub fn paint_face_in(drawing: &FaceDrawing, color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    paint_face(drawing, color, None, Pose::REST, bounds, window);
}

fn paint_face(
    drawing: &FaceDrawing,
    color: Hsla,
    backdrop: Option<Hsla>,
    pose: Pose,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let scale = f32::from(bounds.size.width) / drawing.size as f32;
    let at = |x: f64, y: f64| bounds.origin + point(px(x as f32 * scale), px(y as f32 * scale));
    let body = |builder: &mut PathBuilder| {
        for segment in &drawing.body {
            match *segment {
                Segment::Move { x, y } => builder.move_to(at(x, y)),
                Segment::Line { x, y } => builder.line_to(at(x, y)),
                Segment::Quad { x1, y1, x, y } => builder.curve_to(at(x, y), at(x1, y1)),
                Segment::Cubic { x1, y1, x2, y2, x, y } => builder.cubic_bezier_to(at(x, y), at(x1, y1), at(x2, y2)),
                Segment::Close => builder.close(),
            }
        }
    };
    let width = drawing.stroke as f32 * scale;
    let round = |width: f32| {
        StrokeOptions::default().with_line_width(width).with_line_cap(LineCap::Round).with_line_join(LineJoin::Round)
    };
    // A face in front knocks out what lies behind it, and a ring round it, so the face behind
    // passes under it.
    if let Some(backdrop) = backdrop {
        let mut fill = PathBuilder::fill();
        body(&mut fill);
        if let Ok(path) = fill.build() {
            window.paint_path(path, backdrop);
        }
        let ring = width * KNOCKOUT;
        let mut edge = PathBuilder::stroke(px(ring)).with_style(PathStyle::Stroke(round(ring)));
        body(&mut edge);
        if let Ok(path) = edge.build() {
            window.paint_path(path, backdrop);
        }
    }
    let round = round(width);
    let mut stroke = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(round));
    body(&mut stroke);
    for eye in &drawing.eyes {
        let (middle, half) = ((eye.top + eye.bottom) / 2., (eye.bottom - eye.top) / 2. * f64::from(pose.open));
        let (x, y) = (eye.x + f64::from(pose.dx), middle + f64::from(pose.dy));
        stroke.move_to(at(x, y - half));
        stroke.line_to(at(x, y + half));
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use super::{Mood, Pose};

    #[test]
    fn the_eyes_hold_still_between_moves_and_say_for_how_long() {
        let (pose, holds) = Mood::Idle.pose(1.);
        assert_eq!(pose, Pose::REST);
        assert!((holds.unwrap() - 4.5).abs() < 1e-4);

        let (pose, holds) = Mood::Idle.pose(5.58);
        assert!((pose.open - 0.1).abs() < 1e-3);
        assert_eq!(holds, None);

        let (pose, holds) = Mood::Working.pose(0.75);
        assert_eq!(pose, Pose { dx: -1.5, ..Pose::REST });
        assert!(holds.is_some());

        let (pose, _) = Mood::NeedsYou.pose(1.);
        assert_eq!((pose.dx, pose.dy), (0.8, -1.6));
        assert_eq!(Mood::Still.pose(3.), (Pose::REST, Some(f32::INFINITY)));
    }
}
