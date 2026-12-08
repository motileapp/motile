//! Where cards go: in rows shaped to the view up to six, by a force layout beyond, and new ones
//! beside the others, never on top of one another.

use std::f64::consts::{PI, TAU};

use kurbo::{Point, Rect, Vec2};

#[cfg(test)]
use super::geometry::CARD_HEIGHT;
use super::geometry::{CARD_WIDTH, segments_cross};

/// The most cards set in rows.
pub const ROWS: usize = 6;
/// The least room kept between cards a force layout pushed together.
const MARGIN: f64 = 40.0;
/// The room arranging leaves between neighbours in a row when the view has it.
pub const GAP: f64 = CARD_WIDTH * 1.5;
/// The least it tightens to before the cards have to be shown smaller.
pub const LEAST_GAP: f64 = CARD_WIDTH;
/// Rows are closer together than cards in a row: what links them is shorter and steeper.
pub const ROW_SHARE: f64 = 0.45;

/// How far apart two cards `height` tall centred on `a` and `b` are along the way they are furthest
/// apart.
pub fn gap(a: Point, b: Point, height: f64) -> f64 {
    ((a.x - b.x).abs() - CARD_WIDTH).max((a.y - b.y).abs() - height)
}

/// Whether two cards `height` tall centred on `a` and `b` come closer than `margin`.
pub fn overlap(a: Point, b: Point, margin: f64, height: f64) -> bool {
    (a.x - b.x).abs() < CARD_WIDTH + margin && (a.y - b.y).abs() < height + margin
}

/// What fitting keeps between the cards and a view `width` × `height`, in view points.
pub fn padding(width: f64, height: f64) -> f64 {
    (width.min(height) * 0.08).clamp(16.0, 32.0)
}

/// How far cards `height` tall centred on `points` have to be zoomed out to fit `room`, at most 1.
pub fn zoom_to_fit(points: &[Point], room: Vec2, height: f64) -> f64 {
    let Some(bounds) = bounds(points, height) else { return 1.0 };
    (room.x / bounds.width()).min(room.y / bounds.height()).min(1.0)
}

/// Between the two columns of a compact grid on a tall view.
const COMPACT_GAP: f64 = 40.0;
/// The least zoom a compact grid may need to be chosen over a column.
const COMPACT_ZOOM: f64 = 0.8;

/// `count` cards about the middle, for a view whose free part is `room` (in points at zoom 1):
/// up to six in rows, each in the slot that keeps its links shortest and plainest, those `last`
/// (offline or unlinked) towards the end; beyond, in a force layout that draws those of `links`
/// (indices) together, starting from a ring in `chain`'s order.
pub fn arrange(count: usize, links: &[(usize, usize)], room: Vec2, last: &[bool], height: f64) -> Vec<Point> {
    match count {
        0 => Vec::new(),
        1 => vec![Point::ORIGIN],
        n if n <= ROWS => {
            let links: Vec<(usize, usize)> =
                links.iter().filter(|(a, b)| *a < n && *b < n && a != b).copied().collect();
            let (slots, slot_of) = rows(n, room, &links, last, height);
            (0..n).map(|card| slots[slot_of[card]]).collect()
        }
        n => force(n, links, &chain(n, links, last), height),
    }
}

/// The cards in an order where linked ones follow each other: the most linked first, then again
/// and again the one most linked to the last, those `last` at the end in their own order.
pub fn chain(count: usize, links: &[(usize, usize)], last: &[bool]) -> Vec<usize> {
    let weight =
        |a: usize, b: usize| links.iter().filter(|(x, y)| (*x == a && *y == b) || (*x == b && *y == a)).count();
    let degree = |a: usize| links.iter().filter(|(x, y)| *x == a || *y == a).count();
    let late = |a: usize| last.get(a).copied().unwrap_or(false) || degree(a) == 0;
    let mut left: Vec<usize> = (0..count).filter(|a| !late(*a)).collect();
    let mut order = Vec::with_capacity(count);
    while !left.is_empty() {
        let next = match order.last() {
            None => *left.iter().max_by_key(|a| (degree(**a), std::cmp::Reverse(**a))).unwrap_or(&left[0]),
            Some(&previous) => *left
                .iter()
                .max_by_key(|a| {
                    let to_placed: usize = order.iter().map(|placed| weight(**a, *placed)).sum();
                    (weight(**a, previous), to_placed, degree(**a), std::cmp::Reverse(**a))
                })
                .unwrap_or(&left[0]),
        };
        order.push(next);
        left.retain(|a| *a != next);
    }
    order.extend((0..count).filter(|a| late(*a)));
    order
}

/// How many of `links` join cards with another card between them in a column or a row.
pub fn skips(points: &[Point], links: &[(usize, usize)]) -> usize {
    let between = |a: Point, b: Point, c: Point| {
        let column = (a.x - b.x).abs() < 1.0 && (c.x - a.x).abs() < 1.0 && c.y > a.y.min(b.y) && c.y < a.y.max(b.y);
        let row = (a.y - b.y).abs() < 1.0 && (c.y - a.y).abs() < 1.0 && c.x > a.x.min(b.x) && c.x < a.x.max(b.x);
        column || row
    };
    let mut pairs: Vec<(usize, usize)> = links.iter().map(|(a, b)| ((*a).min(*b), (*a).max(*b))).collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
        .into_iter()
        .filter(|(a, b)| {
            let (pa, pb) = (points[*a], points[*b]);
            points.iter().enumerate().any(|(c, pc)| c != *a && c != *b && between(pa, pb, *pc))
        })
        .count()
}

/// What a link between cards that aren't neighbours costs above its length: it goes diagonally
/// or around the cards between.
const DETOUR: f64 = 10.0;
/// What two links whose ways cross cost, and two that go diagonally or around through the same part.
const CROSSING: f64 = 6.0;
const SHARING: f64 = 3.0;
/// What an offline or unlinked card costs a slot for each slot it could have taken after it.
const LATE: f64 = 0.5;

/// The slots of rows of cards, and the slot each card takes. The rows are the ones shown largest in
/// `room` (`widest_rows`); a tall view's column gives way to a compact grid of two columns when
/// that still shows the cards at `COMPACT_ZOOM` and its links cost less. Cards take slots as
/// `assign` places them.
fn rows(count: usize, room: Vec2, links: &[(usize, usize)], last: &[bool], height: f64) -> (Vec<Point>, Vec<usize>) {
    let slots = widest_rows(count, room, height);
    let (slot_of, cost) = assign(&slots, links, last);
    let at: Vec<Point> = (0..count).map(|card| slots[slot_of[card]]).collect();
    if count < 3 || skips(&at, links) == 0 {
        return (slots, slot_of);
    }
    let shape: Vec<usize> = (0..count.div_ceil(2)).map(|row| if row * 2 + 1 < count { 2 } else { 1 }).collect();
    let compact = place_apart(&shape, COMPACT_GAP, LEAST_GAP * ROW_SHARE, height);
    if zoom_to_fit(&compact, room, height) < COMPACT_ZOOM {
        return (slots, slot_of);
    }
    let (compact_of, compact_cost) = assign(&compact, links, last);
    match compact_cost < cost {
        true => (compact, compact_of),
        false => (slots, slot_of),
    }
}

/// Whether the slots at `a` and `b` are neighbours: in one row or one column with no slot between.
pub fn neighbours(slots: &[Point], a: Point, b: Point) -> bool {
    let row = (a.y - b.y).abs() < 1.0;
    let column = (a.x - b.x).abs() < 1.0;
    if !row && !column {
        return false;
    }
    !slots.iter().any(|c| match row {
        true => (c.y - a.y).abs() < 1.0 && c.x > a.x.min(b.x) + 1.0 && c.x < a.x.max(b.x) - 1.0,
        false => (c.x - a.x).abs() < 1.0 && c.y > a.y.min(b.y) + 1.0 && c.y < a.y.max(b.y) - 1.0,
    })
}

/// The slot each card takes: of every way to put the cards in the slots, the one whose links cost
/// least, and that cost. A link costs its length in cards' widths, more when its cards aren't
/// neighbours, and more again when its way crosses another's or shares its part; an offline or
/// unlinked card costs more the earlier its slot. Ties go to the cards in their order.
fn assign(slots: &[Point], links: &[(usize, usize)], last: &[bool]) -> (Vec<usize>, f64) {
    let count = slots.len();
    let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
    for (a, b) in links {
        let key = ((*a).min(*b), (*a).max(*b));
        match pairs.iter_mut().find(|(x, y, _)| (*x, *y) == key) {
            Some(pair) => pair.2 += 1.0,
            None => pairs.push((key.0, key.1, 1.0)),
        }
    }
    let late: Vec<bool> = (0..count)
        .map(|card| last.get(card).copied().unwrap_or(false) || !pairs.iter().any(|(a, b, _)| *a == card || *b == card))
        .collect();
    let cost = |slot_of: &[usize]| -> f64 {
        let at = |card: usize| slots[slot_of[card]];
        let apart = |(a, b): (usize, usize)| !neighbours(slots, at(a), at(b));
        let mut cost = 0.0;
        for (a, b, weight) in &pairs {
            let length = ((at(*a).x - at(*b).x).abs() + (at(*a).y - at(*b).y).abs()) / CARD_WIDTH;
            cost += weight * (length + if apart((*a, *b)) { DETOUR } else { 0.0 });
        }
        for (i, (a, b, _)) in pairs.iter().enumerate() {
            for (c, d, _) in &pairs[i + 1..] {
                if [a, b].contains(&c) || [a, b].contains(&d) {
                    continue;
                }
                if segments_cross(at(*a), at(*b), at(*c), at(*d)) {
                    cost += CROSSING;
                } else if apart((*a, *b)) && apart((*c, *d)) {
                    let (one, other) = (Rect::from_points(at(*a), at(*b)), Rect::from_points(at(*c), at(*d)));
                    if one.x0 <= other.x1 && other.x0 <= one.x1 && one.y0 <= other.y1 && other.y0 <= one.y1 {
                        cost += SHARING;
                    }
                }
            }
        }
        cost + (0..count).filter(|card| late[*card]).map(|card| (count - 1 - slot_of[card]) as f64 * LATE).sum::<f64>()
    };
    let mut slot_of: Vec<usize> = (0..count).collect();
    let mut best = (slot_of.clone(), cost(&slot_of));
    while next_permutation(&mut slot_of) {
        let here = cost(&slot_of);
        if here < best.1 - 1e-9 {
            best = (slot_of.clone(), here);
        }
    }
    best
}

/// Steps `items` to the next of their orders, in lexicographic order; false after the last.
fn next_permutation(items: &mut [usize]) -> bool {
    let Some(pivot) = (1..items.len()).rev().find(|i| items[i - 1] < items[*i]).map(|i| i - 1) else { return false };
    let Some(swap) = (pivot + 1..items.len()).rev().find(|i| items[*i] > items[pivot]) else { return false };
    items.swap(pivot, swap);
    items[pivot + 1..].reverse();
    true
}

/// Of the ways to split `count` cards into rows, the one shown largest in `room`, fewer rows when
/// two are alike; each with the widest gap that shows it at its largest, from `GAP` towards
/// `LEAST_GAP`.
fn widest_rows(count: usize, room: Vec2, height: f64) -> Vec<Point> {
    let mut best: Option<(f64, Vec<Point>)> = None;
    for shape in &row_shapes(count) {
        let mut widest: Option<(f64, Vec<Point>)> = None;
        for step in 0..=5 {
            let between = GAP - (GAP - LEAST_GAP) * step as f64 / 5.0;
            let points = place(shape, between, height);
            let zoom = zoom_to_fit(&points, room, height);
            if widest.as_ref().is_none_or(|(most, _)| zoom > most + 1e-3) {
                widest = Some((zoom, points));
            }
            if zoom >= 1.0 - 1e-9 {
                break;
            }
        }
        let Some((zoom, points)) = widest else { continue };
        if best.as_ref().is_none_or(|(most, _)| zoom > most + 1e-3) {
            best = Some((zoom, points));
        }
    }
    best.map(|(_, points)| points).unwrap_or_default()
}

/// Every way to split `count` into rows as even as can be, fewest rows first, the longer rows
/// first or last.
fn row_shapes(count: usize) -> Vec<Vec<usize>> {
    let mut shapes: Vec<Vec<usize>> = Vec::new();
    for rows in 1..=count {
        let (base, extra) = (count / rows, count % rows);
        let longer_first: Vec<usize> = (0..rows).map(|row| base + usize::from(row < extra)).collect();
        let longer_last: Vec<usize> = longer_first.iter().rev().copied().collect();
        for shape in [longer_first, longer_last] {
            if !shapes.contains(&shape) {
                shapes.push(shape);
            }
        }
    }
    shapes
}

/// Cards `height` tall in rows of `shape`, `between` apart in a row and `ROW_SHARE` of it between rows.
fn place(shape: &[usize], between: f64, height: f64) -> Vec<Point> {
    place_apart(shape, between, between * ROW_SHARE, height)
}

/// Cards `height` tall in rows of `shape`, `across` apart in a row and `down` between rows.
fn place_apart(shape: &[usize], across: f64, down: f64, height: f64) -> Vec<Point> {
    let across = CARD_WIDTH + across;
    let down = height + down;
    let middle_row = (shape.len() as f64 - 1.0) / 2.0;
    shape
        .iter()
        .enumerate()
        .flat_map(|(row, &cards)| {
            let middle = (cards as f64 - 1.0) / 2.0;
            (0..cards).map(move |i| Point::new((i as f64 - middle) * across, (row as f64 - middle_row) * down))
        })
        .collect()
}

#[cfg(test)]
fn spaced(points: &[Point], least: f64) -> bool {
    points.iter().enumerate().all(|(i, a)| points[i + 1..].iter().all(|b| gap(*a, *b, CARD_HEIGHT) >= least))
}

#[cfg(test)]
fn crowded(points: &[Point], margin: f64) -> bool {
    points.iter().enumerate().any(|(i, a)| points[i + 1..].iter().any(|b| overlap(*a, *b, margin, CARD_HEIGHT)))
}

/// Cards push each other apart, links pull theirs together and all are drawn to the middle; then
/// any still too close are moved apart.
fn force(count: usize, links: &[(usize, usize)], order: &[usize], height: f64) -> Vec<Point> {
    let spread = 60.0 * count as f64;
    let mut points = vec![Point::ORIGIN; count];
    for (i, card) in order.iter().enumerate() {
        let angle = -PI / 2.0 + TAU * i as f64 / count as f64;
        points[*card] = Point::new(spread * 1.6 * angle.cos(), spread * angle.sin());
    }
    let ideal = CARD_WIDTH + GAP;
    let mut heat = 40.0;
    for _ in 0..400 {
        let mut push = vec![Vec2::ZERO; count];
        for i in 0..count {
            for j in i + 1..count {
                let between = Vec2::new((points[i].x - points[j].x) / 1.6, points[i].y - points[j].y);
                let d = between.hypot().max(1.0);
                let force = between / d * (ideal * ideal / d);
                push[i] += force;
                push[j] -= force;
            }
        }
        for &(a, b) in links.iter().filter(|(a, b)| a != b && *a < count && *b < count) {
            let between = points[b] - points[a];
            let d = between.hypot().max(1.0);
            let force = between / d * ((d - ideal) * 0.5);
            push[a] += force;
            push[b] -= force;
        }
        for (point, push) in points.iter_mut().zip(&push) {
            let toward = *push - point.to_vec2() * 0.15;
            let length = toward.hypot();
            if length > 1e-9 {
                *point += toward / length * length.min(heat);
            }
        }
        heat = (heat * 0.99).max(1.0);
    }
    separate(&mut points, height);
    let middle = points.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2()) / count as f64;
    points.iter().map(|p| *p - middle).collect()
}

fn separate(points: &mut [Point], height: f64) {
    for _ in 0..200 {
        let mut moved = false;
        for i in 0..points.len() {
            for j in i + 1..points.len() {
                let (a, b) = (points[i], points[j]);
                if !overlap(a, b, MARGIN, height) {
                    continue;
                }
                moved = true;
                let over_x = CARD_WIDTH + MARGIN - (a.x - b.x).abs();
                let over_y = height + MARGIN - (a.y - b.y).abs();
                let nudge = match over_x < over_y {
                    true => Vec2::new(over_x / 2.0 * if a.x < b.x { -1.0 } else { 1.0 }, 0.0),
                    false => Vec2::new(0.0, over_y / 2.0 * if a.y < b.y { -1.0 } else { 1.0 }),
                };
                let nudge = if nudge.hypot() < 1e-9 { Vec2::new(1.0, 0.0) } else { nudge };
                points[i] += nudge;
                points[j] -= nudge;
            }
        }
        if !moved {
            return;
        }
    }
}

/// A place for one more card beside `placed`, cards `height` tall: on rings about their middle, the
/// first `GAP` from them all.
pub fn beside(placed: &[Point], height: f64) -> Point {
    if placed.is_empty() {
        return Point::ORIGIN;
    }
    let middle = (placed.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2()) / placed.len() as f64).to_point();
    for ring in 1..40 {
        let radius = 140.0 * ring as f64;
        for step in 0..12 {
            let angle = TAU * step as f64 / 12.0;
            let candidate = middle + Vec2::new(radius * 1.6 * angle.cos(), radius * angle.sin());
            if placed.iter().all(|p| gap(*p, candidate, height) >= GAP) {
                return candidate;
            }
        }
    }
    let right = placed.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    Point::new(right + CARD_WIDTH + GAP, middle.y)
}

/// The box around cards `height` tall centred on `points`.
pub fn bounds(points: &[Point], height: f64) -> Option<Rect> {
    let first = points.first()?;
    let card = |p: &Point| Rect::from_center_size(*p, (CARD_WIDTH, height));
    Some(points.iter().fold(card(first), |bounds, p| bounds.union(card(p))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: Vec2 = Vec2::new(770.0 - 64.0, 440.0 - 64.0);
    const PHONE: Vec2 = Vec2::new(360.0 - 57.6, 400.0 - 57.6);

    #[test]
    fn cards_never_overlap_and_a_force_layout_is_centred() {
        for count in 1..=12 {
            for room in [DESK, PHONE] {
                let points = arrange(count, &[(0, 1), (1, 2), (2, 3)], room, &[], CARD_HEIGHT);
                assert_eq!(points.len(), count);
                assert!(!crowded(&points, MARGIN - 1.0), "{count} cards overlap: {points:?}");
            }
        }
        let mut middle = Vec2::ZERO;
        arrange(9, &[], DESK, &[], CARD_HEIGHT).iter().for_each(|p| middle += p.to_vec2());
        assert!(middle.hypot() < 1e-6);
    }

    #[test]
    fn a_few_cards_are_laid_out_to_the_view_wide_apart_when_it_has_room() {
        let two = arrange(2, &[], DESK, &[], CARD_HEIGHT);
        assert_eq!(two[0].y, two[1].y, "two sit side by side");
        assert!((LEAST_GAP..=GAP).contains(&gap(two[0], two[1], CARD_HEIGHT)), "as wide apart as shows them whole");
        for count in [3, 4] {
            let points = arrange(count, &[], DESK, &[], CARD_HEIGHT);
            assert_eq!(zoom_to_fit(&points, DESK, CARD_HEIGHT), 1.0, "{count} fit at full size");
            assert!(spaced(&points, LEAST_GAP * ROW_SHARE - 1e-6), "{count}: {points:?}");
        }
        let six = arrange(6, &[], DESK, &[], CARD_HEIGHT);
        assert!(
            zoom_to_fit(&six, DESK, CARD_HEIGHT) >= 0.65,
            "six stay readable: {}",
            zoom_to_fit(&six, DESK, CARD_HEIGHT)
        );
        assert!(spaced(&six, LEAST_GAP * ROW_SHARE - 1e-6));

        let column = arrange(2, &[], PHONE, &[], CARD_HEIGHT);
        assert_eq!(column[0].x, column[1].x, "a phone stacks two");
        assert_eq!(zoom_to_fit(&column, PHONE, CARD_HEIGHT), 1.0);
        let three = arrange(3, &[], PHONE, &[], CARD_HEIGHT);
        assert!(zoom_to_fit(&three, PHONE, CARD_HEIGHT) >= 0.6, "{}", zoom_to_fit(&three, PHONE, CARD_HEIGHT));
        let six = arrange(6, &[], PHONE, &[], CARD_HEIGHT);
        assert!(zoom_to_fit(&six, PHONE, CARD_HEIGHT) >= 0.4);
    }

    #[test]
    fn a_new_card_goes_where_there_is_room() {
        let placed = arrange(5, &[], DESK, &[], CARD_HEIGHT);
        let new = beside(&placed, CARD_HEIGHT);
        assert!(placed.iter().all(|p| gap(*p, new, CARD_HEIGHT) >= GAP));
        assert_eq!(beside(&[], CARD_HEIGHT), Point::ORIGIN);
    }
}
