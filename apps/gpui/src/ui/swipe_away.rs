//! Throwing a toast away past an edge by a drag or a trackpad swipe, as the Mac app's `swipeAway`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::ui::motion::{Tween, cubic_bezier};

/// How long a toast takes to come in and to settle back.
pub const ARRIVAL: Duration = Duration::from_millis(500);
/// How long a toast takes to leave.
pub const EXIT: Duration = Duration::from_millis(220);
/// How far a toast comes in from and leaves by, faded out.
pub const TRAVEL: f32 = 28.;
/// How long a swiped toast takes to fly out.
const THROWN: Duration = Duration::from_millis(350);
/// How long a swiped toast takes to fade out as it flies, evenly, so that it is seen going.
const FADE: Duration = Duration::from_millis(300);
/// How far a toast goes before letting go throws it out.
const DISTANCE: f32 = 40.;
/// How fast a shorter flick has to go to throw it, in pixels a second.
const FLICK: f32 = 500.;
/// How far a press moves before it drags.
const SLOP: f32 = 6.;
/// The quiet that ends a trackpad's swipe on a platform that doesn't say when it ends.
const WHEEL_PAUSE: Duration = Duration::from_millis(150);
/// How long a swipe's speed holds after its last move.
const STALE: Duration = Duration::from_millis(100);

/// How a toast comes in: quick at first, settling slowly.
pub fn toast_curve(t: f32) -> f32 {
    cubic_bezier((0.22, 1.), (0.36, 1.), t)
}

/// How a toast leaves: slow at first, then quick.
fn exit_curve(t: f32) -> f32 {
    cubic_bezier((0.4, 0.), (1., 1.), t)
}

/// How far a toast has come in, 0 to 1: in over `ARRIVAL`, out over `EXIT`.
pub fn shown(id: impl Into<ElementId>, showing: bool, window: &mut Window, cx: &mut App) -> f32 {
    let target = if showing { 1. } else { 0. };
    let state = window.use_keyed_state(id, cx, |_, _| Tween::new(0., target, ARRIVAL).curve(toast_curve));
    if state.read(cx).target() != target {
        let (duration, curve): (_, fn(f32) -> f32) = if showing { (ARRIVAL, toast_curve) } else { (EXIT, exit_curve) };
        state.update(cx, |tween, _| *tween = Tween::new(tween.value(), target, duration).curve(curve));
    }
    let tween = *state.read(cx);
    if tween.moving() {
        window.request_animation_frame();
    }
    tween.value()
}

/// Told when a toast is held or let go, with which toast it is.
pub type OnHold = Rc<dyn Fn(bool, u64, &mut App)>;
/// Told once a toast is thrown out, with which toast it was.
pub type OnDismiss = Rc<dyn Fn(u64, &mut App)>;

/// A toast's swipe: the edges it leaves by, those of them it goes `under`, a bar that hides it as
/// it goes, so that it doesn't fade, which toast it is, and what is told when it is held and once
/// it is thrown out, with which toast it was.
pub struct SwipeAway {
    pub edges: Edges<bool>,
    pub under: Edges<bool>,
    pub key: u64,
    pub on_hold: OnHold,
    pub on_dismiss: OnDismiss,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Wheel {
    #[default]
    Idle,
    Deciding,
    Passing,
    Swiping,
    /// The momentum after a swipe, or the rest of a gesture the card was replaced in, which is
    /// taken until it ends or goes quiet.
    Momentum,
}

#[derive(Default)]
struct Swipe {
    key: u64,
    press: Option<Point<Pixels>>,
    axis: Option<Axis>,
    moved: f32,
    speed: f32,
    last: Option<Instant>,
    wheel: Wheel,
    wheel_at: Option<Instant>,
    /// Where it goes once let go, back or out, along `settle_axis`.
    settle: Option<Tween>,
    settle_axis: Option<Axis>,
    fade: Option<Tween>,
    hovering: bool,
    held: bool,
    /// Where the card is in the window, as it is dragged too.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Swipe {
    fn holding(&self) -> bool {
        self.hovering || self.axis.is_some()
    }

    fn thrown(&self) -> bool {
        self.fade.is_some()
    }

    fn leaves(edges: Edges<bool>, axis: Axis, ahead: bool) -> bool {
        match (axis, ahead) {
            (Axis::Horizontal, true) => edges.right,
            (Axis::Horizontal, false) => edges.left,
            (Axis::Vertical, true) => edges.bottom,
            (Axis::Vertical, false) => edges.top,
        }
    }

    /// How far it follows: all the way toward an edge it leaves by, a little the other way.
    fn follow(&self, edges: Edges<bool>, axis: Axis) -> f32 {
        if Self::leaves(edges, axis, self.moved > 0.) {
            return self.moved;
        }
        self.moved.signum() * 2.5 * self.moved.abs().sqrt()
    }

    fn offset(&self, edges: Edges<bool>) -> (Axis, f32) {
        if let Some(axis) = self.axis {
            return (axis, self.follow(edges, axis));
        }
        match (self.settle_axis, &self.settle) {
            (Some(axis), Some(settle)) => (axis, settle.value()),
            _ => (Axis::Horizontal, 0.),
        }
    }

    fn start(&mut self, axis: Axis) {
        self.axis = Some(axis);
        self.moved = 0.;
        self.speed = 0.;
        self.last = None;
        self.settle = None;
    }

    /// The first move after `start` only places it: what it covered took no measured time.
    fn drag_to(&mut self, moved: f32) {
        self.drag_to_at(moved, Instant::now());
    }

    fn drag_to_at(&mut self, moved: f32, now: Instant) {
        let elapsed = self.last.map_or(0., |last| now.duration_since(last).as_secs_f32());
        if elapsed > 0. {
            self.speed = 0.6 * (moved - self.moved) / elapsed + 0.4 * self.speed;
        }
        self.moved = moved;
        self.last = Some(now);
    }

    /// Sends it back without throwing it, as a gesture the system took away does.
    fn cancel(&mut self, edges: Edges<bool>) {
        let Some(axis) = self.axis.take() else { return };
        self.settle_axis = Some(axis);
        self.settle = Some(Tween::new(self.follow(edges, axis), 0., ARRIVAL).curve(toast_curve));
    }

    /// Lets go `waited` after the last move was expected: throws it out past the edge it was
    /// swiped toward if it went far or fast enough, else sends it back. Says whether it threw it.
    fn release(&mut self, edges: Edges<bool>, under: Edges<bool>, waited: Duration) -> bool {
        let Some(axis) = self.axis else { return false };
        let at = self.follow(edges, axis);
        self.axis = None;
        self.settle_axis = Some(axis);
        let stale = self.last.is_some_and(|last| last.elapsed() > waited + STALE);
        let speed = if stale { 0. } else { self.speed };
        let moved = self.moved;
        let far = moved.abs() >= DISTANCE || (moved.abs() >= 8. && speed * moved > 0. && speed.abs() >= FLICK);
        if !far || !Self::leaves(edges, axis, moved > 0.) {
            self.settle = Some(Tween::new(at, 0., ARRIVAL).curve(toast_curve));
            return false;
        }
        let bounds = self.bounds.get();
        let span = f32::from(if axis == Axis::Horizontal { bounds.size.width } else { bounds.size.height });
        let goes_under = Self::leaves(under, axis, moved > 0.);
        // Up under the top bar it goes out of the window, else far enough to fade out.
        let out = if goes_under && axis == Axis::Vertical && moved < 0. {
            at - f32::from(bounds.bottom()) - 20.
        } else {
            moved.signum() * (span + 60.)
        };
        self.settle = Some(Tween::new(at, out, THROWN).curve(toast_curve));
        if !goes_under {
            self.fade = Some(Tween::new(1., 0., FADE).curve(|t| t));
        }
        true
    }

    /// A trackpad's swipe across it, sideways only. Says whether the event was its own.
    fn wheel(&mut self, event: &ScrollWheelEvent, edges: Edges<bool>) -> bool {
        let ScrollDelta::Pixels(delta) = event.delta else { return false };
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let now = Instant::now();
        let quiet = self.wheel_at.is_none_or(|at| now.duration_since(at) >= WHEEL_PAUSE);
        self.wheel_at = Some(now);
        let ended = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if event.touch_phase == TouchPhase::Cancelled && self.wheel == Wheel::Swiping {
            self.wheel = Wheel::Idle;
            self.cancel(edges);
            return true;
        }
        if event.touch_phase == TouchPhase::Started || (quiet && self.wheel != Wheel::Swiping) {
            self.wheel = Wheel::Deciding;
        }
        match self.wheel {
            Wheel::Momentum => true,
            Wheel::Idle | Wheel::Passing => false,
            Wheel::Deciding => {
                if ended {
                    self.wheel = Wheel::Idle;
                    return false;
                }
                if dx == 0. && dy == 0. {
                    return false;
                }
                if dx.abs() <= dy.abs() || self.press.is_some() || self.thrown() {
                    self.wheel = Wheel::Passing;
                    return false;
                }
                self.wheel = Wheel::Swiping;
                self.start(Axis::Horizontal);
                self.drag_to(dx);
                true
            }
            Wheel::Swiping => {
                if ended {
                    self.wheel = Wheel::Momentum;
                    return true;
                }
                self.drag_to(self.moved + dx);
                true
            }
        }
    }
}

impl SwipeAway {
    /// `card` that follows the swipe, with how opaque the swipe leaves it, for its shadow.
    pub fn render(
        self,
        id: impl Into<ElementId>,
        card: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> (Stateful<Div>, f32) {
        let id: ElementId = id.into();
        let created = Cell::new(false);
        let state = window.use_keyed_state(id.clone(), cx, |_, _| {
            created.set(true);
            Swipe::default()
        });
        let this = Rc::new(self);
        // A card that stops being drawn lets go of what it held.
        if created.get() {
            let hold = this.on_hold.clone();
            window
                .observe_release(&state, cx, move |swipe, _, cx| {
                    if swipe.held {
                        hold(false, swipe.key, cx);
                    }
                })
                .detach();
        }
        if state.read(cx).key != this.key {
            let hovering = state.update(cx, |swipe, _| {
                // The rest of a gesture begun on the card before it goes on with nothing.
                let wheel = match swipe.wheel {
                    Wheel::Idle => Wheel::Idle,
                    Wheel::Passing => Wheel::Passing,
                    Wheel::Deciding | Wheel::Swiping | Wheel::Momentum => Wheel::Momentum,
                };
                *swipe = Swipe {
                    key: this.key,
                    hovering: swipe.hovering,
                    bounds: swipe.bounds.clone(),
                    wheel,
                    wheel_at: swipe.wheel_at,
                    ..Swipe::default()
                };
                swipe.held = swipe.hovering;
                swipe.hovering
            });
            if hovering {
                let (hold, key) = (this.on_hold.clone(), this.key);
                cx.defer(move |cx| hold(true, key, cx));
            }
        }
        let swipe = state.read(cx);
        let (axis, offset) = swipe.offset(this.edges);
        let opacity = swipe.fade.as_ref().map_or(1., Tween::value);
        if swipe.settle.as_ref().is_some_and(Tween::moving) {
            window.request_animation_frame();
        }
        let (dx, dy) = if axis == Axis::Horizontal { (offset, 0.) } else { (0., offset) };
        let placed = swipe.bounds.clone();
        let following = swipe.press.is_some().then(|| follow_pointer(state.downgrade(), this.clone()));
        let element = div()
            .id(id)
            .relative()
            .left(px(dx))
            .top(px(dy))
            .opacity(opacity)
            .on_hover({
                let (state, this) = (state.clone(), this.clone());
                move |hovering, _, cx| update(&state, &this, cx, |swipe| swipe.hovering = *hovering)
            })
            .on_mouse_down(MouseButton::Left, {
                let (state, this) = (state.clone(), this.clone());
                move |event, _, cx| {
                    update(&state, &this, cx, |swipe| {
                        if !swipe.thrown() {
                            swipe.press = Some(event.position);
                        }
                    })
                }
            })
            .on_scroll_wheel({
                let (state, this) = (state.clone(), this.clone());
                move |event, _, cx| scrolled(&state, &this, event, cx)
            })
            .child(card)
            .child(canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| {}).absolute().inset_0())
            .children(following);
        (element, opacity)
    }
}

/// Changes the swipe, and tells whoever listens once it is held or let go, or thrown out.
fn update(state: &Entity<Swipe>, this: &Rc<SwipeAway>, cx: &mut App, change: impl FnOnce(&mut Swipe)) {
    let (held, changed) = state.update(cx, |swipe, cx| {
        change(swipe);
        cx.notify();
        let held = swipe.holding();
        let changed = held != swipe.held;
        swipe.held = held;
        (held, changed)
    });
    if changed {
        (this.on_hold)(held, this.key, cx);
    }
}

/// Lets go, `waited` after the last move was expected, and dismisses the toast it threw once it
/// is out, unless another took its place.
fn release(state: &Entity<Swipe>, this: &Rc<SwipeAway>, waited: Duration, cx: &mut App) {
    let mut thrown = false;
    update(state, this, cx, |swipe| thrown = swipe.release(this.edges, this.under, waited));
    if !thrown {
        return;
    }
    let (dismiss, key) = (this.on_dismiss.clone(), this.key);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(THROWN).await;
        cx.update(|cx| dismiss(key, cx));
    })
    .detach();
}

fn scrolled(state: &Entity<Swipe>, this: &Rc<SwipeAway>, event: &ScrollWheelEvent, cx: &mut App) {
    let mut taken = false;
    update(state, this, cx, |swipe| taken = swipe.wheel(event, this.edges));
    if !taken {
        return;
    }
    cx.stop_propagation();
    let swipe = state.read(cx);
    let (wheel, dragging) = (swipe.wheel, swipe.axis.is_some());
    if wheel == Wheel::Momentum && dragging {
        return release(state, this, Duration::ZERO, cx);
    }
    if wheel != Wheel::Swiping {
        return;
    }
    let (weak, this) = (state.downgrade(), this.clone());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(WHEEL_PAUSE).await;
        cx.update(|cx| {
            let Some(state) = weak.upgrade() else { return };
            let swipe = state.read(cx);
            let quiet = swipe.wheel_at.is_some_and(|at| at.elapsed() >= WHEEL_PAUSE);
            if swipe.key != this.key || swipe.wheel != Wheel::Swiping || !quiet {
                return;
            }
            state.update(cx, |swipe, _| swipe.wheel = Wheel::Momentum);
            release(&state, &this, WHEEL_PAUSE, cx);
        });
    })
    .detach();
}

/// While it is pressed, the window's every move and release goes to it, wherever the pointer is.
/// A release after a drag goes no further, so that the button it began on isn't clicked.
fn follow_pointer(state: WeakEntity<Swipe>, this: Rc<SwipeAway>) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let (moved, this_moved) = (state.clone(), this.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let Some(state) = moved.upgrade() else { return };
                // The release went elsewhere: it goes back, as a cancelled drag.
                if event.pressed_button != Some(MouseButton::Left) {
                    return update(&state, &this_moved, cx, |swipe| {
                        swipe.press = None;
                        swipe.cancel(this_moved.edges);
                    });
                }
                update(&state, &this_moved, cx, |swipe| {
                    let Some(press) = swipe.press else { return };
                    let (dx, dy) = (f32::from(event.position.x - press.x), f32::from(event.position.y - press.y));
                    if swipe.axis.is_none() {
                        if dx.abs().max(dy.abs()) < SLOP {
                            return;
                        }
                        swipe.start(if dx.abs() >= dy.abs() { Axis::Horizontal } else { Axis::Vertical });
                    }
                    swipe.drag_to(if swipe.axis == Some(Axis::Horizontal) { dx } else { dy });
                });
            });
            let (released, this_released) = (state.clone(), this.clone());
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                let Some(state) = released.upgrade() else { return };
                let dragged = state.read(cx).axis.is_some();
                update(&state, &this_released, cx, |swipe| swipe.press = None);
                if dragged {
                    cx.stop_propagation();
                    release(&state, &this_released, Duration::ZERO, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::{Axis, Edges};

    use super::Swipe;

    #[test]
    fn the_first_move_measures_no_speed() {
        let mut swipe = Swipe::default();
        swipe.start(Axis::Horizontal);
        let now = Instant::now();
        swipe.drag_to_at(30., now);
        assert_eq!(swipe.speed, 0.);
        swipe.drag_to_at(40., now + Duration::from_millis(10));
        assert!((swipe.speed - 600.).abs() < 1.);
    }

    #[test]
    fn a_cancelled_drag_goes_back() {
        let edges = Edges { top: true, right: true, bottom: false, left: false };
        let mut swipe = Swipe::default();
        swipe.start(Axis::Horizontal);
        swipe.drag_to(200.);
        swipe.cancel(edges);
        assert!(swipe.axis.is_none() && !swipe.thrown());
        assert_eq!(swipe.settle.map(|settle| settle.target()), Some(0.));
    }
}
