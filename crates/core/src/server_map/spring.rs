//! Springs that carry the canvas's values to their targets, stepped at a fixed rate so that every
//! client moves alike whatever its frame rate.

use kurbo::Point;

const STEP: f64 = 1.0 / 240.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Feel {
    stiffness: f64,
    damping: f64,
    /// Closer than this, and as slow, it is there.
    rest: f64,
}

/// Cards and the camera's pan, in points.
pub const PLACE: Feel = Feel { stiffness: 170.0, damping: 26.0, rest: 0.05 };
/// The camera's zoom.
pub const ZOOM: Feel = Feel { stiffness: 170.0, damping: 26.0, rest: 0.0005 };
/// The end of a line being drawn, close behind the pointer.
pub const FOLLOW: Feel = Feel { stiffness: 900.0, damping: 60.0, rest: 0.05 };
/// A card lifting under the pointer and its ring when a line snaps to it, from 0 to 1.
pub const LIGHT: Feel = Feel { stiffness: 380.0, damping: 30.0, rest: 0.002 };

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spring {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
    feel: Feel,
}

impl Spring {
    pub fn new(value: f64, feel: Feel) -> Spring {
        Spring { value, velocity: 0.0, target: value, feel }
    }

    /// There at once.
    pub fn set(&mut self, value: f64) {
        (self.value, self.target, self.velocity) = (value, value, 0.0);
    }

    pub fn to(&mut self, target: f64) {
        self.target = target;
    }

    pub fn moving(&self) -> bool {
        self.value != self.target || self.velocity != 0.0
    }

    pub fn step(&mut self, seconds: f64) {
        if !self.moving() {
            return;
        }
        let steps = (seconds / STEP).ceil().max(1.0) as usize;
        let h = seconds / steps as f64;
        for _ in 0..steps {
            let force = -self.feel.stiffness * (self.value - self.target) - self.feel.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
        if (self.value - self.target).abs() < self.feel.rest && self.velocity.abs() < self.feel.rest * 10.0 {
            self.set(self.target);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spring2 {
    pub x: Spring,
    pub y: Spring,
}

impl Spring2 {
    pub fn new(at: Point, feel: Feel) -> Spring2 {
        Spring2 { x: Spring::new(at.x, feel), y: Spring::new(at.y, feel) }
    }

    pub fn value(&self) -> Point {
        Point::new(self.x.value, self.y.value)
    }

    pub fn target(&self) -> Point {
        Point::new(self.x.target, self.y.target)
    }

    pub fn set(&mut self, at: Point) {
        self.x.set(at.x);
        self.y.set(at.y);
    }

    pub fn to(&mut self, at: Point) {
        self.x.to(at.x);
        self.y.to(at.y);
    }

    pub fn moving(&self) -> bool {
        self.x.moving() || self.y.moving()
    }

    pub fn step(&mut self, seconds: f64) {
        self.x.step(seconds);
        self.y.step(seconds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_comes_to_rest_on_its_target() {
        let mut spring = Spring::new(0.0, PLACE);
        spring.to(100.0);
        spring.step(0.1);
        assert!(spring.value > 10.0 && spring.value < 100.0);
        for _ in 0..120 {
            spring.step(1.0 / 60.0);
        }
        assert_eq!((spring.value, spring.moving()), (100.0, false));
    }

    #[test]
    fn steps_alike_at_any_frame_rate() {
        let (mut fast, mut slow) = (Spring::new(0.0, PLACE), Spring::new(0.0, PLACE));
        fast.to(50.0);
        slow.to(50.0);
        for _ in 0..12 {
            fast.step(1.0 / 120.0);
        }
        for _ in 0..3 {
            slow.step(1.0 / 30.0);
        }
        assert!((fast.value - slow.value).abs() < 0.5, "{} {}", fast.value, slow.value);
    }
}
