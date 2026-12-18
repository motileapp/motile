//! Routing every link at once: each connection's candidate routes are scored on bends, length,
//! crossings, running beside others and growing the frame around them all, and the cheapest set is
//! kept.

use std::collections::BTreeMap;

use kurbo::{Point, Rect};

use super::geometry::{Route, Side};
use super::route;

/// How far a route runs out of a side before it turns.
const LEAD: f64 = 20.0;
/// How far from a card a route keeps.
const CLEAR: f64 = 8.0;
/// How far outside the cards the channels around them run, and how far apart their tracks are.
const OUTSIDE: f64 = 36.0;
const TRACK: f64 = 30.0;
const OUTSIDE_TRACKS: usize = 4;
/// The least room between two connections' lanes running side by side: twice a pair's own gap, so
/// that a pair reads as one.
const NEAR: f64 = 2.0 * 2.0 * super::canvas::LANE;
/// How far an end may move along its side once the ends sharing it are spread apart.
const SPREAD: f64 = route::PORT_GAP / 2.0;
/// What makes a route dear: running beside another connection's run, crossing it, each bend, each
/// point of length, sharing a side, a side holding more than it can.
const BESIDE: f64 = 1000.0;
const CROSSING: f64 = 150.0;
const BEND: f64 = 6.0;
const LENGTH: f64 = 0.02;
const CROWD: f64 = 10.0;
/// What a straight run between aligned cards saves, so that it stays the first choice.
const STRAIGHT: f64 = 30.0;
const FULL: f64 = 300.0;
/// What each point a route grows the frame around the cards and the other routes by costs, so that
/// crossing another beats a wide way round the outside.
const FRAME: f64 = 4.0;
/// The most candidates a connection keeps, the cheapest by themselves.
const KEEP: usize = 48;
const PASSES: usize = 6;

/// How a route runs between its two sides.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// Straight across, its ends level.
    Level,
    /// One bend.
    Ell,
    /// Its middle run up or down at this x.
    Across(f64),
    /// Its middle run across at this y.
    Down(f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Choice {
    pub from: Side,
    pub to: Side,
    pub shape: Shape,
}

/// A pair of cards (by index) to join, its lanes reaching `width` either side of its route; one
/// that may not run `level` takes a route with bends.
pub struct Connection {
    pub a: usize,
    pub b: usize,
    pub width: f64,
    pub level: bool,
}

/// The route from `start` out of `from` to `end` into `to` as `shape` says; none when it would
/// double back or leave or enter the wrong way.
pub fn build(start: Point, from: Side, end: Point, to: Side, shape: Shape) -> Option<Route> {
    let (out, back) = (start + from.out() * LEAD, end + to.out() * LEAD);
    let points = match shape {
        Shape::Level => vec![start, end],
        Shape::Ell => return route::ell(start, from, end, to),
        Shape::Across(x) => vec![start, out, Point::new(x, out.y), Point::new(x, back.y), back, end],
        Shape::Down(y) => vec![start, out, Point::new(out.x, y), Point::new(back.x, y), back, end],
    };
    let route = Route::new(points);
    let points = &route.points;
    if points.len() < 2 {
        return None;
    }
    let turns_back = points.windows(3).any(|w| (w[1] - w[0]).dot(w[2] - w[1]) < -1e-9);
    let leaves = (points[1] - points[0]).dot(from.out()) > 0.0;
    let enters = (points[points.len() - 1] - points[points.len() - 2]).dot(to.out()) < 0.0;
    (!turns_back && leaves && enters).then_some(route)
}

/// Whether the run from `p` to `q`, across or up and down, passes through `rect`.
fn hits(p: Point, q: Point, rect: Rect) -> bool {
    p.x.max(q.x) > rect.x0 && p.x.min(q.x) < rect.x1 && p.y.max(q.y) > rect.y0 && p.y.min(q.y) < rect.y1
}

fn runs(route: &Route) -> impl Iterator<Item = (Point, Point)> + '_ {
    route.points.windows(2).map(|w| (w[0], w[1]))
}

/// Where the channels between and around `cards` run: x's for runs up and down when `across`, else
/// y's for runs across. The middle of every gap between two cards, a track either side of it where
/// the gap has room, and `OUTSIDE_TRACKS` tracks outside the cards on each side.
fn channels(cards: &[Rect], across: bool) -> Vec<f64> {
    let span = |rect: &Rect| if across { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
    let mut lines = Vec::new();
    for a in cards {
        for b in cards {
            let ((_, a1), (b0, _)) = (span(a), span(b));
            if b0 - a1 < 2.0 * CLEAR {
                continue;
            }
            let middle = (a1 + b0) / 2.0;
            lines.push(middle);
            for offset in [-TRACK, TRACK] {
                let line = middle + offset * 0.75;
                if line - a1 >= CLEAR && b0 - line >= CLEAR {
                    lines.push(line);
                }
            }
        }
    }
    let low = cards.iter().map(|card| span(card).0).fold(f64::MAX, f64::min);
    let high = cards.iter().map(|card| span(card).1).fold(f64::MIN, f64::max);
    for track in 0..OUTSIDE_TRACKS {
        let out = OUTSIDE + track as f64 * TRACK;
        lines.extend([low - out, high + out]);
    }
    lines.sort_by(f64::total_cmp);
    lines.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    lines
}

/// A candidate route and what it costs by itself.
struct Candidate {
    choice: Choice,
    route: Route,
    bounds: Rect,
    cost: f64,
}

fn candidates(cards: &[Rect], connection: &Connection) -> Vec<Candidate> {
    let (a, b) = (cards[connection.a], cards[connection.b]);
    let (xs, ys) = (channels(cards, true), channels(cards, false));
    let own = |index: usize| index == connection.a || index == connection.b;
    let around_an_end = |card: &Rect| [a, b].iter().any(|end| card.union(*end) == *card);
    let blocked = |route: &Route| {
        runs(route).any(|(p, q)| {
            cards.iter().enumerate().any(|(index, card)| match own(index) {
                true => hits(p, q, card.inset(-0.5)),
                false => !around_an_end(card) && hits(p, q, card.inflate(CLEAR, CLEAR)),
            })
        })
    };
    let mut found = Vec::new();
    for from in Side::ALL {
        for to in Side::ALL {
            let (start, end) = (route::middle(a, from), route::middle(b, to));
            let mut shapes = vec![(Shape::Ell, start, end)];
            if connection.level
                && from.out() + to.out() == kurbo::Vec2::ZERO
                && let Some(level) = route::straight(a, from, b, to, connection.width)
            {
                shapes.push((Shape::Level, route::anchor(a, from, level), route::anchor(b, to, level)));
            }
            shapes.extend(xs.iter().map(|x| (Shape::Across(*x), start, end)));
            shapes.extend(ys.iter().map(|y| (Shape::Down(*y), start, end)));
            for (shape, start, end) in shapes {
                let Some(route) = build(start, from, end, to, shape) else { continue };
                if blocked(&route) {
                    continue;
                }
                let plain = (route.points.len() - 2) as f64 * BEND + route.length() * LENGTH;
                let cost = if shape == Shape::Level { plain - STRAIGHT } else { plain };
                let bounds = route.bounds();
                found.push(Candidate { choice: Choice { from, to, shape }, route, bounds, cost });
            }
        }
    }
    found.sort_by(|x, y| x.cost.total_cmp(&y.cost));
    found.truncate(KEEP);
    found
}

/// The card side a route's `run` is fixed to: its first to its start's, its last to its end's.
fn fixed(route: &Route, run: usize, ends: [(usize, Side); 2]) -> [Option<(usize, Side)>; 2] {
    let last = route.points.len() - 2;
    [(run == 0).then_some(ends[0]), (run == last).then_some(ends[1])]
}

/// What two connections' routes cost together: running beside each other within `NEAR` of their
/// lanes, and crossing. Runs fixed to the same side of a card are spread apart along it later and
/// don't count; a run fixed to a side may move `SPREAD` along it.
fn together(one: (&Route, f64, [(usize, Side); 2]), other: (&Route, f64, [(usize, Side); 2])) -> f64 {
    let mut cost = 0.0;
    for (i, (p, q)) in runs(one.0).enumerate() {
        let here = fixed(one.0, i, one.2);
        for (j, (r, s)) in runs(other.0).enumerate() {
            let there = fixed(other.0, j, other.2);
            if here.iter().flatten().any(|side| there.iter().flatten().any(|other| other == side)) {
                continue;
            }
            let (across, other_across) = (p.y == q.y, r.y == s.y);
            if across == other_across {
                let (a0, a1, b0, b1, apart) = match across {
                    true => (p.x.min(q.x), p.x.max(q.x), r.x.min(s.x), r.x.max(s.x), (p.y - r.y).abs()),
                    false => (p.y.min(q.y), p.y.max(q.y), r.y.min(s.y), r.y.max(s.y), (p.x - r.x).abs()),
                };
                let shared = a1.min(b1) - a0.max(b0);
                let slack =
                    SPREAD * [&here, &there].iter().filter(|ends| ends.iter().any(Option::is_some)).count() as f64;
                if shared > 1.0 && apart < NEAR + one.1 + other.1 + slack {
                    cost += BESIDE + shared;
                }
                continue;
            }
            let (h, v) = if across { ((p, q), (r, s)) } else { ((r, s), (p, q)) };
            let (x, y) = (v.0.x, h.0.y);
            let inside = |value: f64, a: f64, b: f64| value > a.min(b) + 1e-6 && value < a.max(b) - 1e-6;
            if inside(x, h.0.x, h.1.x) && inside(y, v.0.y, v.1.y) {
                cost += CROSSING;
            }
        }
    }
    cost
}

/// Whether two boxes come within `reach` of each other.
fn near(a: Rect, b: Rect, reach: f64) -> bool {
    a.x0 - reach <= b.x1 && b.x0 <= a.x1 + reach && a.y0 - reach <= b.y1 && b.y0 <= a.y1 + reach
}

/// Half the way around `rect`.
fn girth(rect: Rect) -> f64 {
    rect.width() + rect.height()
}

/// How many connections a side of `card` holds at most: two-way ones `PORT_GAP` apart.
fn holds(card: Rect, side: Side) -> usize {
    let (low, high) = route::span(card, side);
    let pair = 2.0 * super::canvas::LANE;
    1 + ((high - low - pair).max(0.0) / (route::PORT_GAP + pair)).floor() as usize
}

/// The route of each connection: the one that, with the others', costs least. `cards` are the
/// cards and the groups' frames; a frame around either end of a connection isn't in its way.
pub fn route_all(cards: &[Rect], connections: &[Connection]) -> Vec<Choice> {
    let bounds = cards.iter().copied().reduce(|a, b| a.union(b)).unwrap_or_default();
    let options: Vec<Vec<Candidate>> = connections.iter().map(|connection| candidates(cards, connection)).collect();
    let ends = |index: usize, choice: &Choice| [(connections[index].a, choice.from), (connections[index].b, choice.to)];
    let costs = |index: usize, picked: &[Option<usize>]| -> Vec<f64> {
        let others: Vec<(&Candidate, usize)> = picked
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .filter_map(|(other, pick)| Some((&options[other][(*pick)?], other)))
            .collect();
        let frame = others.iter().map(|(chosen, _)| chosen.bounds).fold(bounds, |frame, other| frame.union(other));
        let mut held: BTreeMap<(usize, Side), usize> = BTreeMap::new();
        for (chosen, other) in &others {
            for side in ends(*other, &chosen.choice) {
                *held.entry(side).or_default() += 1;
            }
        }
        options[index]
            .iter()
            .map(|option| {
                let here = ends(index, &option.choice);
                let mut cost = option.cost + FRAME * (girth(frame.union(option.bounds)) - girth(frame));
                for (chosen, other) in &others {
                    let reach = NEAR + connections[index].width + connections[*other].width;
                    if near(option.bounds, chosen.bounds, reach) {
                        cost += together(
                            (&option.route, connections[index].width, here),
                            (&chosen.route, connections[*other].width, ends(*other, &chosen.choice)),
                        );
                    }
                }
                for (card, side) in here {
                    let count = held.get(&(card, side)).copied().unwrap_or(0);
                    cost += CROWD * count as f64;
                    if count + 1 > holds(cards[card], side) {
                        cost += FULL;
                    }
                }
                cost
            })
            .collect()
    };
    let best = |index: usize, picked: &[Option<usize>]| {
        let costs = costs(index, picked);
        let best = costs.iter().copied().enumerate().min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
        let now = picked[index].map(|current| costs[current]);
        (best, now)
    };
    let settle = |order: &[usize]| {
        let mut picked: Vec<Option<usize>> = vec![None; connections.len()];
        for &index in order {
            picked[index] = best(index, &picked).0.map(|(k, _)| k);
        }
        let mut total = f64::MAX;
        for _ in 0..PASSES {
            let mut better = false;
            total = 0.0;
            for &index in order {
                let (best, now) = best(index, &picked);
                match (best, now) {
                    (Some((k, cost)), Some(now)) if cost < now - 1e-6 => {
                        picked[index] = Some(k);
                        better = true;
                        total += cost;
                    }
                    (_, Some(now)) => total += now,
                    _ => {}
                }
            }
            if !better {
                break;
            }
        }
        (total, picked)
    };
    let reach = |index: usize| {
        let connection = &connections[index];
        (cards[connection.a].center() - cards[connection.b].center()).hypot()
    };
    let mut constrained: Vec<usize> = (0..connections.len()).collect();
    constrained.sort_by_key(|index| (options[*index].len(), *index));
    let mut shortest: Vec<usize> = (0..connections.len()).collect();
    shortest.sort_by(|x, y| reach(*x).total_cmp(&reach(*y)).then(x.cmp(y)));
    let (first, second) = (settle(&constrained), settle(&shortest));
    let picked = if second.0 < first.0 - 1e-6 { second.1 } else { first.1 };
    picked
        .iter()
        .enumerate()
        .map(|(index, pick)| match pick {
            Some(k) => options[index][*k].choice,
            None => {
                let (from, to) = route::facing(cards[connections[index].a], cards[connections[index].b]);
                Choice { from, to, shape: Shape::Ell }
            }
        })
        .collect()
}
