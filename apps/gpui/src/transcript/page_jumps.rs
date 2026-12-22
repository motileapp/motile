//! Which way out of a bot's page shows over it: only far down the page, the one the user scrolls
//! toward, until they rest. The Mac app's `PageJumps.swift`.

use std::time::Duration;

/// How many screens down the page the ways out start to show.
const FAR: f32 = 5.;
/// How far a scroll goes the other way before it counts as turned around.
const TURN: f32 = 24.;
/// How long after the last scroll they stay.
pub const REST: Duration = Duration::from_secs(3);
/// How long they take to come and to go.
pub const FADE: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Top,
    Bottom,
}

#[derive(Default)]
pub struct PageJumps {
    shown: Option<Way>,
    heading: Option<Way>,
    above: f32,
    /// The furthest the viewport came the way it is heading, or where it rested.
    furthest: f32,
}

impl PageJumps {
    pub fn shown(&self) -> Option<Way> {
        self.shown
    }

    /// Follows the viewport to `offset`, and says whether it moved. A bounce past an edge is no move.
    pub fn follow(&mut self, offset: f32, content: f32, screen: f32) -> bool {
        if screen <= 0. {
            return false;
        }
        let most = (content - screen).max(0.);
        let now = offset.clamp(0., most);
        let moved = now != self.above;
        self.above = now;
        self.head();
        let far = now >= screen * FAR;
        self.shown = self.heading.filter(|way| far && (*way == Way::Top || most - now >= screen));
        moved
    }

    /// The user stopped scrolling a while ago.
    pub fn rested(&mut self) {
        self.shown = None;
        self.heading = None;
        self.furthest = self.above;
    }

    fn head(&mut self) {
        let way = if self.above > self.furthest { Way::Bottom } else { Way::Top };
        let gone = (self.above - self.furthest).abs();
        if gone == 0. || (self.heading != Some(way) && gone < TURN) {
            return;
        }
        self.heading = Some(way);
        self.furthest = self.above;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a page of twenty screens of a hundred points.
    fn shown(offsets: &[f32]) -> Option<Way> {
        shown_on(2000., offsets)
    }

    fn shown_on(content: f32, offsets: &[f32]) -> Option<Way> {
        let mut jumps = PageJumps::default();
        for offset in offsets {
            jumps.follow(*offset, content, 100.);
        }
        jumps.shown()
    }

    #[test]
    fn the_way_down_shows_five_screens_down_until_the_last_screen() {
        assert_eq!(shown(&[300., 499.]), None);
        assert_eq!(shown(&[300., 500.]), Some(Way::Bottom));
        assert_eq!(shown(&[300., 1800.]), Some(Way::Bottom));
        assert_eq!(shown(&[300., 1801.]), None);
    }

    #[test]
    fn the_way_up_shows_scrolling_up_until_five_screens_from_the_top() {
        assert_eq!(shown(&[1900., 1800.]), Some(Way::Top));
        assert_eq!(shown(&[1900., 500.]), Some(Way::Top));
        assert_eq!(shown(&[1900., 499.]), None);
    }

    #[test]
    fn a_wobble_doesnt_turn_it_around() {
        assert_eq!(shown(&[1000., 980., 1000., 980.]), Some(Way::Bottom));
        assert_eq!(shown(&[1000., 990., 980., 970.]), Some(Way::Top));
        assert_eq!(shown(&[1000., 900., 920.]), Some(Way::Top));
        assert_eq!(shown(&[1000., 900., 930.]), Some(Way::Bottom));
    }

    #[test]
    fn the_bounce_at_the_end_is_no_way_up() {
        assert_eq!(shown(&[1000., 1900., 2000., 1950., 1900.]), None);
    }

    #[test]
    fn a_short_page_shows_neither() {
        assert_eq!(shown_on(500., &[200., 400.]), None);
        assert_eq!(shown_on(500., &[400., 200.]), None);
    }

    #[test]
    fn resting_lets_it_go_until_the_next_scroll() {
        let mut jumps = PageJumps::default();
        jumps.follow(1000., 2000., 100.);
        jumps.rested();
        assert_eq!(jumps.shown(), None);
        assert!(!jumps.follow(1000., 2000., 100.));
        assert!(jumps.follow(1010., 2000., 100.));
        assert_eq!(jumps.shown(), None);
        jumps.follow(1030., 2000., 100.);
        assert_eq!(jumps.shown(), Some(Way::Bottom));
    }
}
