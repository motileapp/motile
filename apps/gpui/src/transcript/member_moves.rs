//! A group chat member's line gives its place to the member's bubbles: its face and its name move
//! from where the line drew them to theirs on the bubbles, while the bubbles' outline and text
//! fade in. Only what is seen both where it starts and where it ends moves; the rest is simply
//! there.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use motile_core::bots::FaceDrawing;

/// How long the face and the name take to move, and the bubble to fade in.
pub const MOVE: Duration = Duration::from_millis(300);

/// Where the move is at `progress` of `MOVE`: quick to leave and soft to land, on the curve
/// cubic-bezier(0.2, 0, 0, 1).
pub fn eased(progress: f32) -> f32 {
    cubic_bezier(0.2, 0., 0., 1., progress.clamp(0., 1.))
}

/// The y of the curve from (0, 0) to (1, 1) through the control points, at `x`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let at = |a: f32, b: f32, t: f32| 3. * a * t * (1. - t) * (1. - t) + 3. * b * t * t * (1. - t) + t * t * t;
    // The t whose x is `x`, by halving: x grows with t on such a curve.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..24 {
        let middle = (low + high) / 2.;
        if at(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(y1, y2, (low + high) / 2.)
}

/// What the transcript knows of the moves: where the member lines were drawn in the last frame,
/// and the bubbles on their way.
#[derive(Default)]
pub struct MemberMoves {
    /// Counts the frames, so that only where a line was drawn in the last one counts.
    frame: u64,
    /// What the viewport showed in the last frame, between the top and what covers the rows below.
    shown: Option<Bounds<Pixels>>,
    /// Where each member line drew its face and its name, by row, and in which frame.
    lines: HashMap<String, Drawn>,
    /// The bubbles whose face or name moves, by row.
    arrivals: HashMap<String, Rc<Arrival>>,
}

#[derive(Clone, Copy, Default)]
struct Drawn {
    frame: u64,
    face: Option<Bounds<Pixels>>,
    name: Option<Bounds<Pixels>>,
}

/// A bubble on its way from its member's line: where the face and the name start, in the window,
/// since when, and whether each moves, which is settled once where it ends is known.
pub struct Arrival {
    pub at: Instant,
    face: Option<Bounds<Pixels>>,
    name: Option<Bounds<Pixels>>,
    face_moves: Cell<Option<bool>>,
    name_moves: Cell<Option<bool>>,
}

impl Arrival {
    /// How far along it is, eased.
    pub fn progress(&self) -> f32 {
        eased(self.at.elapsed().as_secs_f32() / MOVE.as_secs_f32())
    }

    pub fn done(&self) -> bool {
        self.at.elapsed() >= MOVE
    }
}

pub type Moves = Rc<RefCell<MemberMoves>>;

impl MemberMoves {
    /// A frame starts, showing `shown` of the rows.
    pub fn next_frame(&mut self, shown: Bounds<Pixels>) {
        self.frame += 1;
        self.shown = Some(shown);
        let frame = self.frame;
        self.lines.retain(|_, drawn| drawn.frame + 1 >= frame);
        self.arrivals.retain(|_, arrival| !arrival.done());
    }

    fn drew(&mut self, row_id: &str, face: Option<Bounds<Pixels>>, name: Option<Bounds<Pixels>>) {
        let frame = self.frame;
        let drawn = self.lines.entry(row_id.to_string()).or_default();
        if drawn.frame != frame {
            *drawn = Drawn { frame, ..Drawn::default() };
        }
        drawn.face = face.or(drawn.face);
        drawn.name = name.or(drawn.name);
    }

    /// The member line `row_id` of the member `bot_id` goes, and `bubbles` come, each with its
    /// member and whether it shows the name and the face: the first that shows the name takes the
    /// line's name, the one that shows the face its face. Only what was seen in the last frame
    /// leaves from the line.
    pub fn replace(&mut self, row_id: &str, bot_id: &str, bubbles: &[(String, String, bool, bool)]) {
        let Some(drawn) = self.lines.remove(row_id) else { return };
        if drawn.frame != self.frame || crate::media::native::reduces_motion() {
            return;
        }
        let mut face = drawn.face.filter(|bounds| self.in_sight(*bounds));
        let mut name = drawn.name.filter(|bounds| self.in_sight(*bounds));
        let now = Instant::now();
        for (bubble, member, shows_name, shows_face) in bubbles {
            if member != bot_id {
                continue;
            }
            let arrival = Arrival {
                at: now,
                face: if *shows_face { face.take() } else { None },
                name: if *shows_name { name.take() } else { None },
                face_moves: Cell::new(None),
                name_moves: Cell::new(None),
            };
            if arrival.face.is_some() || arrival.name.is_some() {
                self.arrivals.insert(bubble.clone(), Rc::new(arrival));
            }
        }
    }

    pub fn arrival(&self, row_id: &str) -> Option<Rc<Arrival>> {
        self.arrivals.get(row_id).filter(|arrival| !arrival.done()).cloned()
    }

    fn in_sight(&self, bounds: Bounds<Pixels>) -> bool {
        self.shown.is_some_and(|shown| shown.intersects(&bounds))
    }

    /// Whether what goes from `from` to `to` moves, settled the first time it is asked: only when
    /// both are in sight.
    fn moves(&self, settled: &Cell<Option<bool>>, from: Option<Bounds<Pixels>>, to: Bounds<Pixels>) -> bool {
        let moves = settled.get().unwrap_or_else(|| from.is_some_and(|from| self.in_sight(from) && self.in_sight(to)));
        settled.set(Some(moves));
        moves
    }
}

/// Notes where the member line `row_id` draws what this fills: its face, or its name's line.
pub fn note(moves: &Moves, row_id: &str, face: bool) -> impl IntoElement {
    let (moves, row_id) = (moves.clone(), row_id.to_string());
    canvas(
        move |bounds, _, _| {
            let (face_at, name_at) = if face { (Some(bounds), None) } else { (None, Some(bounds)) };
            moves.borrow_mut().drew(&row_id, face_at, name_at);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The face of a bubble `side` points square, on its way from its member's line while it arrives.
pub fn arriving_face(
    drawing: &FaceDrawing,
    color: Hsla,
    side: f32,
    arrival: Option<Rc<Arrival>>,
    moves: &Moves,
) -> Div {
    let Some(arrival) = arrival else { return crate::ui::bot_face::bot_face(drawing, color, side) };
    let (drawing, moves) = (drawing.clone(), moves.clone());
    div().flex_none().size(px(side)).child(
        canvas(
            move |to, window, _| {
                if !moves.borrow().moves(&arrival.face_moves, arrival.face, to) || arrival.done() {
                    return to;
                }
                window.request_animation_frame();
                let (from, progress) = (arrival.face.unwrap_or(to), arrival.progress());
                let lerp = |a: Pixels, b: Pixels| a + (b - a) * progress;
                Bounds::new(
                    point(lerp(from.origin.x, to.origin.x), lerp(from.origin.y, to.origin.y)),
                    size(lerp(from.size.width, to.size.width), lerp(from.size.height, to.size.height)),
                )
            },
            move |_, at, window, _| crate::ui::bot_face::paint_face_in(&drawing, color, at, window),
        )
        .size_full(),
    )
}

/// The name atop a bubble, whose line is `line` points tall, on its way from its member's line while
/// it arrives: its left and the middle of its line go from the line's to its own.
pub fn arriving_name(element: impl IntoElement, line: f32, arrival: Option<Rc<Arrival>>, moves: &Moves) -> AnyElement {
    let Some(arrival) = arrival else { return element.into_any_element() };
    Shifted { child: element.into_any_element(), line, arrival, moves: moves.clone() }.into_any_element()
}

/// A name drawn shifted by what is left of its move.
struct Shifted {
    child: AnyElement,
    line: f32,
    arrival: Rc<Arrival>,
    moves: Moves,
}

impl IntoElement for Shifted {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Shifted {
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
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let arrival = &self.arrival;
        // Where its line's middle is, which goes from the member line's.
        let to = Bounds::new(bounds.origin, size(bounds.size.width, px(self.line)));
        let moves = self.moves.borrow().moves(&arrival.name_moves, arrival.name, to);
        let shift = match arrival.name.filter(|_| moves && !arrival.done()) {
            Some(from) => {
                window.request_animation_frame();
                let left = 1. - arrival.progress();
                point((from.origin.x - to.origin.x) * left, (from.center().y - to.center().y) * left)
            }
            None => Point::default(),
        };
        window.with_element_offset(shift, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
