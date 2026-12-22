//! Where cards go: in rows shaped to the view, linked ones side by side, and new ones beside the
//! others, never on top of one another.

use kurbo::{Point, Rect, Vec2};

#[cfg(test)]
use super::geometry::CARD_HEIGHT;
use super::geometry::{CARD_WIDTH, segments_cross};

/// The most cards whose slots are chosen from every way to place them; beyond, by swapping pairs.
pub const EVERY_WAY: usize = 6;
/// The room arranging leaves between neighbours in a row when the view has it.
pub const GAP: f64 = 330.0;
/// The least it tightens to before the cards have to be shown smaller.
pub const LEAST_GAP: f64 = 220.0;
/// How far it tightens further when the cards would otherwise be shown smaller than `READABLE`.
const TIGHTEST_GAP: f64 = 100.0;
/// The zoom a crowded layout tightens to keep, as far as `TIGHTEST_GAP` lets it.
pub const READABLE: f64 = 0.5;
/// Rows are closer together than cards in a row: what links them is shorter and steeper.
pub const ROW_SHARE: f64 = 0.45;

/// How far apart two cards `height` tall centred on `a` and `b` are along the way they are furthest
/// apart.
pub fn gap(a: Point, b: Point, height: f64) -> f64 {
    ((a.x - b.x).abs() - CARD_WIDTH).max((a.y - b.y).abs() - height)
}

/// Whether two cards `height` tall centred on `a` and `b` come closer than `margin`.
#[cfg(test)]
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

/// `count` cards about the middle, for a view whose free part is `room` (in points at zoom 1), in
/// rows, each in the slot that keeps its links shortest and plainest, those `last` (offline or
/// unlinked) towards the end.
pub fn arrange(count: usize, links: &[(usize, usize)], room: Vec2, last: &[bool], height: f64) -> Vec<Point> {
    if count < 2 {
        return vec![Point::ORIGIN; count];
    }
    let links: Vec<(usize, usize)> =
        links.iter().filter(|(a, b)| *a < count && *b < count && a != b).copied().collect();
    let (slots, slot_of) = rows(count, room, &links, last, height);
    (0..count).map(|card| slots[slot_of[card]]).collect()
}

/// The cards in an order where linked ones follow each other: `first`, or else the most linked, then
/// again and again the one most linked to the last, those `last` at the end in their own order.
fn chain(count: usize, links: &[(usize, usize)], last: &[bool], first: Option<usize>) -> Vec<usize> {
    let weight =
        |a: usize, b: usize| links.iter().filter(|(x, y)| (*x == a && *y == b) || (*x == b && *y == a)).count();
    let degree = |a: usize| links.iter().filter(|(x, y)| *x == a || *y == a).count();
    let late = |a: usize| last.get(a).copied().unwrap_or(false) || degree(a) == 0;
    let mut left: Vec<usize> = (0..count).filter(|a| !late(*a)).collect();
    let mut order = Vec::with_capacity(count);
    while !left.is_empty() {
        let next = match order.last() {
            None => first.filter(|first| left.contains(first)).unwrap_or_else(|| {
                *left.iter().max_by_key(|a| (degree(**a), std::cmp::Reverse(**a))).unwrap_or(&left[0])
            }),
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
    if !(3..=EVERY_WAY).contains(&count) || skips(&at, links) == 0 {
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

/// The slot each card takes, and what its links cost: of every way to put up to `EVERY_WAY` cards in
/// the slots, the one that costs least; more cards follow `chain` along the rows, from each linked
/// card in turn, and swap pairs while that costs less. A link costs its length in cards' widths,
/// more when its cards aren't neighbours, and more again when its way crosses another's or shares
/// its part; an offline or unlinked card costs more the earlier its slot. Ties go to the cards in
/// their order.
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
    if count > EVERY_WAY {
        let firsts: Vec<Option<usize>> =
            std::iter::once(None).chain((0..count).filter(|card| !late[*card]).map(Some)).collect();
        let most = (SWAP_WORK / (pairs.len().pow(2) + count) / firsts.len()).max(1);
        let mut best = ((0..count).collect(), f64::MAX);
        for first in firsts {
            let found = swapped(along_rows(slots, &chain(count, links, last, first)), most, cost);
            if found.1 < best.1 - 1e-9 {
                best = found;
            }
        }
        return best;
    }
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

/// The slot of each card when the cards of `order` take `slots` one after another, along the first
/// row and back along the next, so that those next in `order` are neighbours.
fn along_rows(slots: &[Point], order: &[usize]) -> Vec<usize> {
    let mut tops: Vec<f64> = slots.iter().map(|slot| slot.y).collect();
    tops.sort_by(f64::total_cmp);
    tops.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    let row = |slot: &Point| tops.iter().position(|top| (slot.y - top).abs() < 1.0).unwrap_or(0);
    let mut path: Vec<usize> = (0..slots.len()).collect();
    path.sort_by(|a, b| {
        let (a, b) = (slots[*a], slots[*b]);
        let way = |p: Point| if row(&p) % 2 == 0 { p.x } else { -p.x };
        row(&a).cmp(&row(&b)).then(way(a).total_cmp(&way(b)))
    });
    let mut slot_of = vec![0; slots.len()];
    for (card, slot) in order.iter().zip(path) {
        slot_of[*card] = slot;
    }
    slot_of
}

/// How many pairs of links' costs swapping may weigh, so that many cards with many links still
/// arrange at once.
const SWAP_WORK: usize = 4_000_000;

/// Swaps the slots of two cards again and again while that costs less, trying at most `most` swaps,
/// and what that costs.
fn swapped(mut slot_of: Vec<usize>, most: usize, cost: impl Fn(&[usize]) -> f64) -> (Vec<usize>, f64) {
    let mut least = cost(&slot_of);
    let mut tried = 0;
    loop {
        let mut better = false;
        for a in 0..slot_of.len() {
            for b in a + 1..slot_of.len() {
                tried += 1;
                if tried > most {
                    return (slot_of, least);
                }
                slot_of.swap(a, b);
                let here = cost(&slot_of);
                match here < least - 1e-9 {
                    true => (least, better) = (here, true),
                    false => slot_of.swap(a, b),
                }
            }
        }
        if !better {
            break;
        }
    }
    (slot_of, least)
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
/// `LEAST_GAP`, and on towards `TIGHTEST_GAP` while it is shown smaller than `READABLE`.
fn widest_rows(count: usize, room: Vec2, height: f64) -> Vec<Point> {
    let wide = (0..=5).map(|step| GAP - (GAP - LEAST_GAP) * step as f64 / 5.0);
    let tight = (1..=4).map(|step| LEAST_GAP - (LEAST_GAP - TIGHTEST_GAP) * step as f64 / 4.0);
    let gaps: Vec<f64> = wide.chain(tight).collect();
    let mut best: Option<(f64, Vec<Point>)> = None;
    for shape in &row_shapes(count) {
        let mut widest: Option<(f64, Vec<Point>)> = None;
        for between in &gaps {
            if *between < LEAST_GAP && widest.as_ref().is_some_and(|(zoom, _)| *zoom >= READABLE) {
                break;
            }
            let points = place(shape, *between, height);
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

/// Every way to split `count` into rows, fewest rows first: up to `EVERY_WAY` cards as even as can
/// be, the longer rows first or last; beyond, in a grid whose rows are full but the last.
fn row_shapes(count: usize) -> Vec<Vec<usize>> {
    let mut shapes: Vec<Vec<usize>> = Vec::new();
    for rows in 1..=count {
        let candidates = match count > EVERY_WAY {
            true => {
                let across = count.div_ceil(rows);
                if across * (rows - 1) >= count {
                    continue;
                }
                vec![(0..rows).map(|row| if row + 1 < rows { across } else { count - across * row }).collect()]
            }
            false => {
                let (base, extra) = (count / rows, count % rows);
                let longer_first: Vec<usize> = (0..rows).map(|row| base + usize::from(row < extra)).collect();
                let longer_last: Vec<usize> = longer_first.iter().rev().copied().collect();
                vec![longer_first, longer_last]
            }
        };
        for shape in candidates {
            if !shapes.contains(&shape) {
                shapes.push(shape);
            }
        }
    }
    shapes
}

/// Cards `height` tall in rows of `shape`, `between` apart in a row and `ROW_SHARE` of it between
/// rows: each row centred up to `EVERY_WAY` cards, in the columns of a grid beyond.
fn place(shape: &[usize], between: f64, height: f64) -> Vec<Point> {
    match shape.iter().sum::<usize>() > EVERY_WAY {
        true => place_grid(shape, between, between * ROW_SHARE, height),
        false => place_apart(shape, between, between * ROW_SHARE, height),
    }
}

/// Cards `height` tall in the columns of a grid as wide as `shape`'s first row, `across` apart in a
/// row and `down` between rows. A shorter last row ends under the end of the row before, where
/// `along_rows` comes into it.
fn place_grid(shape: &[usize], across: f64, down: f64, height: f64) -> Vec<Point> {
    let columns = shape.first().copied().unwrap_or(0);
    let (across, down) = (CARD_WIDTH + across, height + down);
    let (middle_column, middle_row) = ((columns as f64 - 1.0) / 2.0, (shape.len() as f64 - 1.0) / 2.0);
    shape
        .iter()
        .enumerate()
        .flat_map(|(row, &cards)| {
            let first = if row % 2 == 1 { columns - cards } else { 0 };
            (first..first + cards).map(move |column| {
                Point::new((column as f64 - middle_column) * across, (row as f64 - middle_row) * down)
            })
        })
        .collect()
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

/// A place for one more card beside `placed`, cards `height` tall: next to one of them in its row or
/// its column, as far as arranging tightens rows, where all of them are shown largest in `room`, the
/// one nearest their middle of those alike.
pub fn beside(placed: &[Point], room: Vec2, height: f64) -> Point {
    let Some(bounds) = bounds(placed, height) else { return Point::ORIGIN };
    let (across, down) = (CARD_WIDTH + LEAST_GAP, height + LEAST_GAP * ROW_SHARE);
    let steps = [Vec2::new(across, 0.0), Vec2::new(-across, 0.0), Vec2::new(0.0, down), Vec2::new(0.0, -down)];
    let free = |at: &Point| placed.iter().all(|p| gap(*p, *at, height) >= LEAST_GAP * ROW_SHARE - 1e-6);
    let shown = |at: Point| {
        let mut all = placed.to_vec();
        all.push(at);
        zoom_to_fit(&all, room, height)
    };
    let away = |at: Point| (at - bounds.center()).hypot();
    placed
        .iter()
        .flat_map(|p| steps.map(|step| *p + step))
        .filter(free)
        .map(|at| ((shown(at) * 1000.0).round(), at))
        .max_by(|(a, at), (b, bt)| a.total_cmp(b).then_with(|| away(*bt).total_cmp(&away(*at))))
        .map_or(Point::new(bounds.x1 + LEAST_GAP + CARD_WIDTH / 2.0, bounds.center().y), |(_, at)| at)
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

    /// The least room arranging ever leaves between cards.
    const MARGIN: f64 = 40.0;

    const DESK: Vec2 = Vec2::new(770.0 - 64.0, 440.0 - 64.0);
    const PHONE: Vec2 = Vec2::new(360.0 - 57.6, 400.0 - 57.6);
    const TALL_PHONE: Vec2 = Vec2::new(402.0 - 64.0, 700.0 - 64.0);
    const ROOMS: [Vec2; 3] = [DESK, PHONE, TALL_PHONE];

    /// No links, a chain through all, a hub linked to all, and every card linked to three others.
    fn link_sets(count: usize) -> Vec<Vec<(usize, usize)>> {
        let chain = (1..count).flat_map(|b| [(b - 1, b), (b, b - 1)]).collect();
        let hub = (1..count).map(|b| (0, b)).collect();
        let mesh = (0..count).flat_map(|a| (1..=3).map(move |k| (a, (a * 7 + k * 5) % count))).collect();
        vec![Vec::new(), chain, hub, mesh]
    }

    /// The zoom that shows the most cards a crowded layout keeps at `READABLE`: rows `TIGHTEST_GAP`
    /// apart, in the shape that suits `room` best.
    fn best_possible(count: usize, room: Vec2) -> f64 {
        row_shapes(count)
            .iter()
            .map(|shape| zoom_to_fit(&place(shape, TIGHTEST_GAP, CARD_HEIGHT), room, CARD_HEIGHT))
            .fold(0.0, f64::max)
    }

    #[test]
    fn any_number_of_cards_lands_in_a_compact_grid_that_never_overlaps() {
        for count in (1..=12).chain([16, 21, 30]) {
            for room in ROOMS {
                for links in link_sets(count) {
                    let points = arrange(count, &links, room, &[], CARD_HEIGHT);
                    assert_eq!(points.len(), count);
                    assert!(!crowded(&points, MARGIN - 1e-6), "{count} cards overlap: {points:?}");
                    let bounds = bounds(&points, CARD_HEIGHT).unwrap();
                    assert!(bounds.center().to_vec2().hypot() < 1e-6, "{count} about the middle: {bounds:?}");
                    let zoom = zoom_to_fit(&points, room, CARD_HEIGHT);
                    let best = best_possible(count, room);
                    assert!(
                        zoom >= best.min(READABLE) - 1e-6,
                        "{count} in {room:?} shown at {zoom}, though {best} was possible"
                    );
                    let cell = (CARD_WIDTH + GAP) * (CARD_HEIGHT + GAP * ROW_SHARE);
                    assert!(bounds.area() <= count as f64 * cell * 1.6, "{count} in {room:?} spread over {bounds:?}");
                }
            }
        }
    }

    #[test]
    fn up_to_a_dozen_cards_are_readable_on_a_desk_and_a_tall_phone_and_more_only_shrink_slowly() {
        for count in 1..=12 {
            for room in [DESK, TALL_PHONE] {
                for links in link_sets(count) {
                    let zoom = zoom_to_fit(&arrange(count, &links, room, &[], CARD_HEIGHT), room, CARD_HEIGHT);
                    assert!(zoom >= READABLE, "{count} in {room:?} at {zoom}");
                }
            }
        }
        for count in [8, 10] {
            let zoom = zoom_to_fit(&arrange(count, &[], PHONE, &[], CARD_HEIGHT), PHONE, CARD_HEIGHT);
            assert!(zoom >= 0.4, "{count} on a short phone at {zoom}");
        }
        let twenty = zoom_to_fit(&arrange(20, &[], DESK, &[], CARD_HEIGHT), DESK, CARD_HEIGHT);
        assert!(twenty >= 0.35, "twenty on a desk at {twenty}");
    }

    #[test]
    fn linked_cards_end_up_side_by_side_whatever_their_number() {
        for count in [7, 10, 15, 20, 30] {
            let chain: Vec<(usize, usize)> = (1..count).map(|b| (b - 1, b)).collect();
            let shuffled: Vec<usize> = (0..count).map(|k| (k * 7 + 3) % count).collect();
            let links: Vec<(usize, usize)> = chain.iter().map(|(a, b)| (shuffled[*a], shuffled[*b])).collect();
            for room in ROOMS {
                let points = arrange(count, &links, room, &[], CARD_HEIGHT);
                let apart = links.iter().filter(|(a, b)| !neighbours(&points, points[*a], points[*b])).count();
                assert_eq!(apart, 0, "{count} in {room:?}: {apart} links between cards that aren't neighbours");
            }
        }
    }

    #[test]
    fn a_card_with_three_links_takes_a_slot_with_three_neighbours() {
        let links = [(0, 1), (1, 0), (1, 2), (2, 1), (0, 3), (3, 0), (4, 0), (5, 6), (6, 5)];
        for room in ROOMS {
            let points = arrange(8, &links, room, &[], CARD_HEIGHT);
            let apart: Vec<_> = links.iter().filter(|(a, b)| !neighbours(&points, points[*a], points[*b])).collect();
            assert!(apart.is_empty(), "{room:?}: {apart:?} apart in {points:?}");
            let bottom = points.iter().map(|p| p.y).fold(f64::MIN, f64::max);
            assert_eq!(points[7].y, bottom, "the unlinked card in the last row: {points:?}");
        }
    }

    #[test]
    fn many_heavily_linked_cards_arrange_at_once() {
        let started = std::time::Instant::now();
        let links: Vec<(usize, usize)> = (0..30).flat_map(|a| (0..30).map(move |b| (a, b))).collect();
        arrange(30, &links, PHONE, &[], CARD_HEIGHT);
        assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}", started.elapsed());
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
        assert!(zoom_to_fit(&six, PHONE, CARD_HEIGHT) >= READABLE);
    }

    #[test]
    fn a_new_card_goes_next_to_the_others_where_they_are_all_shown_largest() {
        assert_eq!(beside(&[], DESK, CARD_HEIGHT), Point::ORIGIN);
        for count in [1, 5, 9, 15, 20] {
            for room in ROOMS {
                let mut placed = arrange(count, &[], room, &[], CARD_HEIGHT);
                for _ in 0..3 {
                    let before = zoom_to_fit(&placed, room, CARD_HEIGHT);
                    let new = beside(&placed, room, CARD_HEIGHT);
                    assert!(placed.iter().all(|p| !overlap(*p, new, MARGIN, CARD_HEIGHT)), "{count}: {new:?}");
                    let row = CARD_WIDTH + LEAST_GAP;
                    let column = CARD_HEIGHT + LEAST_GAP * ROW_SHARE;
                    assert!(
                        placed.iter().any(|p| {
                            let d = new - *p;
                            ((d.x.abs() - row).abs() < 1e-6 && d.y.abs() < 1e-6)
                                || ((d.y.abs() - column).abs() < 1e-6 && d.x.abs() < 1e-6)
                        }),
                        "{count}: {new:?} next to one of {placed:?}"
                    );
                    placed.push(new);
                    let after = zoom_to_fit(&placed, room, CARD_HEIGHT);
                    assert!(after >= before * 0.6, "{count} in {room:?}: {before} to {after}");
                }
            }
        }
    }
}
