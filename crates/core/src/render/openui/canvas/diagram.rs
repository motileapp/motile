//! Diagram: boxes joined by arrows, laid out in layers as Sugiyama's method does. Cycles are
//! broken by turning their back edges round, each box goes one layer below the longest path to it,
//! an edge that spans layers passes through a point in each, the boxes of a layer are ordered by
//! the mean place of their neighbours, and each moves toward its neighbours as far as its layer
//! leaves room. The whole is scaled down to fit the column.

use std::collections::HashMap;

use kurbo::Affine;
use motile_openui::{Map, Value, js};

use super::scene::{
    Anchor, Color, Font, Hit, Item, Layer, Paint, PathBuilder, Region, Scene, Stroke, Text, Tip, TipRow, Weight, round,
};
use crate::render::openui::tree::glyph;

const MAX_NODES: usize = 60;
const MAX_EDGES: usize = 120;
const LABEL_SIZE: f64 = 13.0;
const DETAIL_SIZE: f64 = 12.0;
const ICON_SIZE: f64 = 14.0;
const ICON_GAP: f64 = 6.0;
const PADDING: f64 = 12.0;
const MIN_WIDTH: f64 = 80.0;
const MAX_WIDTH: f64 = 220.0;
const HEIGHT: f64 = 36.0;
const HEIGHT_WITH_DETAIL: f64 = 52.0;
const RADIUS: f64 = 8.0;
/// Between the boxes of a layer, and between layers.
const SIBLING_GAP: f64 = 24.0;
const LAYER_GAP: f64 = 48.0;
/// The layers' gap when edges have labels to hold.
const LABELLED_LAYER_GAP: f64 = 72.0;
const ARROW: f64 = 7.0;
const EDGE_LABEL_SIZE: f64 = 11.0;
/// How far beside the edge it goes back along an edge that closes a cycle runs.
const BACK_OFFSET: f64 = 14.0;
const EDGE_LABEL_WIDTH: f64 = 120.0;
/// Below this, a left-to-right diagram goes top to bottom instead.
const LR_MIN_SCALE: f64 = 0.8;
const MIN_SCALE: f64 = 0.5;
const SWEEPS: usize = 8;
/// Margin for strokes at the edges.
const EDGE: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Direction {
    Down,
    Right,
}

struct Node {
    id: String,
    label: String,
    detail: Option<String>,
    tone: Option<&'static str>,
    icon: Option<String>,
    /// Across and along the flow, before the diagram is turned for `Right`.
    breadth: f64,
    depth: f64,
}

struct Edge {
    from: usize,
    to: usize,
    label: Option<String>,
    /// It closes a cycle, so it is laid out the other way round and drawn back.
    reversed: bool,
}

/// A box, or a point an edge passes through, in its layer.
struct Slot {
    node: Option<usize>,
    layer: usize,
    /// Across the flow and along it.
    breadth: f64,
    depth: f64,
}

pub fn layout(props: &Map, width: f64) -> Scene {
    let (nodes, edges) = read(props);
    if nodes.is_empty() || width <= 0.0 {
        return Scene::empty(width.max(0.0), 0.0);
    }
    let wanted = match props.get("direction").and_then(Value::as_str) {
        Some("LR") => Direction::Right,
        _ => Direction::Down,
    };
    let labelled = edges.iter().any(|edge| edge.label.is_some());
    let laid = Laid::new(&nodes, &edges, wanted, labelled);
    let laid = match wanted {
        Direction::Right if laid.scale(width) < LR_MIN_SCALE => Laid::new(&nodes, &edges, Direction::Down, labelled),
        _ => laid,
    };
    laid.scene(&nodes, &edges, width)
}

fn read(props: &Map) -> (Vec<Node>, Vec<Edge>) {
    let mut nodes: Vec<Node> = Vec::new();
    for value in props.get("nodes").and_then(Value::as_array).unwrap_or_default() {
        let Some(object) = value.as_object() else { continue };
        let text = |key: &str| object.get(key).map(js::to_string).map(|text| text.trim().to_owned());
        let Some(id) = text("id").filter(|id| !id.is_empty()) else { continue };
        if nodes.len() == MAX_NODES || nodes.iter().any(|node| node.id == id) {
            continue;
        }
        let label = text("label").filter(|label| !label.is_empty()).unwrap_or_else(|| id.clone());
        let detail = text("detail").filter(|detail| !detail.is_empty());
        let tone = object.get("tone").and_then(Value::as_str).and_then(tone);
        let icon = object.get("icon").and_then(Value::as_str).and_then(glyph).map(|glyph| glyph.glyph);
        let breadth = box_width(&label, detail.as_deref(), icon.is_some());
        let depth = if detail.is_some() { HEIGHT_WITH_DETAIL } else { HEIGHT };
        nodes.push(Node { id, label, detail, tone, icon, breadth, depth });
    }
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(at, node)| (node.id.as_str(), at)).collect();
    let mut edges: Vec<Edge> = Vec::new();
    for value in props.get("edges").and_then(Value::as_array).unwrap_or_default() {
        let Some(object) = value.as_object() else { continue };
        let end = |key: &str| object.get(key).map(js::to_string).and_then(|id| index.get(id.trim()).copied());
        let (Some(from), Some(to)) = (end("from"), end("to")) else { continue };
        if from == to || edges.len() == MAX_EDGES || edges.iter().any(|edge| edge.from == from && edge.to == to) {
            continue;
        }
        let label = object.get("label").map(js::to_string).map(|label| label.trim().to_owned());
        edges.push(Edge { from, to, label: label.filter(|label| !label.is_empty()), reversed: false });
    }
    break_cycles(nodes.len(), &mut edges);
    (nodes, edges)
}

/// The token a tone is drawn in; none for neutral.
fn tone(name: &str) -> Option<&'static str> {
    Some(match name {
        "info" => "chart-1",
        "success" => "success",
        "warning" => "warning",
        "danger" => "destructive",
        "purple" => "merged",
        "pink" => "pink",
        _ => return None,
    })
}

/// A label's width by an estimate of DM Sans's mean advance.
fn text_width(text: &str, size: f64) -> f64 {
    js::utf16_len(text) as f64 * size * 0.58
}

fn box_width(label: &str, detail: Option<&str>, icon: bool) -> f64 {
    let icon = if icon { ICON_SIZE + ICON_GAP } else { 0.0 };
    let label = text_width(label, LABEL_SIZE) + icon;
    let detail = detail.map_or(0.0, |detail| text_width(detail, DETAIL_SIZE));
    (label.max(detail) + PADDING * 2.0).clamp(MIN_WIDTH, MAX_WIDTH).ceil()
}

/// Turns round each edge a depth-first walk finds going back to a box it is still in.
fn break_cycles(count: usize, edges: &mut [Edge]) {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (at, edge) in edges.iter().enumerate() {
        out[edge.from].push(at);
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        Open,
        Done,
    }
    let mut marks = vec![Mark::New; count];
    for start in 0..count {
        if marks[start] != Mark::New {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        marks[start] = Mark::Open;
        while let Some((node, next)) = stack.pop() {
            let Some(&edge) = out[node].get(next) else {
                marks[node] = Mark::Done;
                continue;
            };
            stack.push((node, next + 1));
            let to = edges[edge].to;
            match marks[to] {
                Mark::Open => edges[edge].reversed = true,
                Mark::New => {
                    marks[to] = Mark::Open;
                    stack.push((to, 0));
                }
                Mark::Done => {}
            }
        }
    }
}

/// Each box's layer: one below the longest path to it.
fn ranks(count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut incoming = vec![0usize; count];
    for (_, to) in edges {
        incoming[*to] += 1;
    }
    let mut ready: Vec<usize> = (0..count).filter(|node| incoming[*node] == 0).rev().collect();
    let mut rank = vec![0usize; count];
    while let Some(node) = ready.pop() {
        for (from, to) in edges.iter().filter(|(from, _)| *from == node) {
            rank[*to] = rank[*to].max(rank[*from] + 1);
            incoming[*to] -= 1;
            if incoming[*to] == 0 {
                ready.push(*to);
            }
        }
    }
    rank
}

/// The boxes and the edges' points placed: `at` across the flow, and each layer along it.
struct Laid {
    direction: Direction,
    slots: Vec<Slot>,
    above: Vec<Vec<usize>>,
    below: Vec<Vec<usize>>,
    /// Each layer's slots, in order.
    order: Vec<Vec<usize>>,
    /// Each edge's slots, from where it starts to where it ends as laid out.
    routes: Vec<Vec<usize>>,
    /// Each slot's centre across the flow.
    at: Vec<f64>,
    /// Each layer's start along the flow, and how deep it is.
    starts: Vec<f64>,
    depths: Vec<f64>,
    breadth: f64,
    length: f64,
}

impl Laid {
    fn new(nodes: &[Node], edges: &[Edge], direction: Direction, labelled: bool) -> Laid {
        let ends: Vec<(usize, usize)> =
            edges.iter().map(|edge| if edge.reversed { (edge.to, edge.from) } else { (edge.from, edge.to) }).collect();
        let rank = ranks(nodes.len(), &ends);
        let mut slots: Vec<Slot> = nodes
            .iter()
            .enumerate()
            .map(|(at, node)| {
                let (breadth, depth) = match direction {
                    Direction::Down => (node.breadth, node.depth),
                    Direction::Right => (node.depth, node.breadth),
                };
                Slot { node: Some(at), layer: rank[at], breadth, depth }
            })
            .collect();
        let mut routes = Vec::new();
        for (from, to) in &ends {
            let mut route = vec![*from];
            for layer in rank[*from] + 1..rank[*to] {
                slots.push(Slot { node: None, layer, breadth: 0.0, depth: 0.0 });
                route.push(slots.len() - 1);
            }
            route.push(*to);
            routes.push(route);
        }
        let mut above = vec![Vec::new(); slots.len()];
        let mut below = vec![Vec::new(); slots.len()];
        for route in &routes {
            for pair in route.windows(2) {
                below[pair[0]].push(pair[1]);
                above[pair[1]].push(pair[0]);
            }
        }
        let count = rank.iter().max().map_or(0, |max| max + 1);
        let mut order = vec![Vec::new(); count];
        for (at, slot) in slots.iter().enumerate() {
            order[slot.layer].push(at);
        }
        let gap = if labelled { LABELLED_LAYER_GAP } else { LAYER_GAP };
        let gap = match direction {
            Direction::Down => gap,
            Direction::Right => gap + SIBLING_GAP,
        };
        let mut starts = Vec::new();
        let mut depths = Vec::new();
        let mut start = 0.0;
        for layer in &order {
            let depth = layer.iter().map(|slot| slots[*slot].depth).fold(0.0, f64::max);
            starts.push(start);
            depths.push(depth);
            start += depth + gap;
        }
        let at = vec![0.0; slots.len()];
        let mut laid = Laid {
            direction,
            slots,
            above,
            below,
            order,
            routes,
            at,
            starts,
            depths,
            breadth: 0.0,
            length: (start - gap).max(0.0),
        };
        laid.arrange();
        laid.place();
        laid
    }

    /// Orders each layer by the mean index of its neighbours, down then up, keeping the order
    /// with the fewest crossings.
    fn arrange(&mut self) {
        let mut best = (self.crossings(), self.order.clone());
        for sweep in 0..SWEEPS {
            let down = sweep % 2 == 0;
            let layers: Vec<usize> = match down {
                true => (1..self.order.len()).collect(),
                false => (0..self.order.len().saturating_sub(1)).rev().collect(),
            };
            for layer in layers {
                let index = self.indexes();
                let mut keyed: Vec<(f64, usize, usize)> = self.order[layer]
                    .iter()
                    .enumerate()
                    .map(|(place, slot)| {
                        let others = if down { &self.above[*slot] } else { &self.below[*slot] };
                        let mean = match others.is_empty() {
                            true => place as f64,
                            false => others.iter().map(|other| index[*other] as f64).sum::<f64>() / others.len() as f64,
                        };
                        (mean, place, *slot)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                self.order[layer] = keyed.into_iter().map(|(_, _, slot)| slot).collect();
            }
            let crossings = self.crossings();
            if crossings < best.0 {
                best = (crossings, self.order.clone());
            }
        }
        self.order = best.1;
    }

    /// Each slot's index in its layer.
    fn indexes(&self) -> Vec<usize> {
        let mut index = vec![0; self.slots.len()];
        for layer in &self.order {
            for (place, slot) in layer.iter().enumerate() {
                index[*slot] = place;
            }
        }
        index
    }

    fn crossings(&self) -> usize {
        let index = self.indexes();
        let mut count = 0;
        for layer in &self.order {
            let pairs: Vec<(usize, usize)> = layer
                .iter()
                .flat_map(|slot| self.below[*slot].iter().map(|below| (index[*slot], index[*below])))
                .collect();
            for (at, a) in pairs.iter().enumerate() {
                count +=
                    pairs[at + 1..].iter().filter(|b| (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1)).count();
            }
        }
        count
    }

    /// Places the slots of each layer side by side, then moves each toward the mean of its
    /// neighbours as far as its layer leaves room, down and up a few times.
    fn place(&mut self) {
        for layer in &self.order {
            let mut at = 0.0;
            for slot in layer {
                self.at[*slot] = at + self.slots[*slot].breadth / 2.0;
                at += self.slots[*slot].breadth + SIBLING_GAP;
            }
        }
        for sweep in 0..SWEEPS {
            let down = sweep % 2 == 0;
            for step in 0..self.order.len() {
                let layer = if down { step } else { self.order.len() - 1 - step };
                let wanted: Vec<Option<f64>> = self.order[layer]
                    .iter()
                    .map(|slot| {
                        let others: Vec<usize> = self.above[*slot].iter().chain(&self.below[*slot]).copied().collect();
                        (!others.is_empty())
                            .then(|| others.iter().map(|other| self.at[*other]).sum::<f64>() / others.len() as f64)
                    })
                    .collect();
                self.spread(layer, &wanted);
            }
        }
        let edges = |slot: usize| {
            (self.at[slot] - self.slots[slot].breadth / 2.0, self.at[slot] + self.slots[slot].breadth / 2.0)
        };
        let low = (0..self.slots.len()).map(|slot| edges(slot).0).fold(f64::MAX, f64::min);
        let high = (0..self.slots.len()).map(|slot| edges(slot).1).fold(f64::MIN, f64::max);
        for at in &mut self.at {
            *at -= low;
        }
        self.breadth = (high - low).max(0.0);
    }

    /// Moves each slot of the layer to where it is `wanted`, then apart as its gaps need, and the
    /// layer back by half of how far that pushed it on the whole.
    fn spread(&mut self, layer: usize, wanted: &[Option<f64>]) {
        let slots = self.order[layer].clone();
        for (slot, wanted) in slots.iter().zip(wanted) {
            if let Some(wanted) = wanted {
                self.at[*slot] = *wanted;
            }
        }
        for pair in slots.windows(2) {
            let (a, b) = (&self.slots[pair[0]], &self.slots[pair[1]]);
            let gap = if a.node.is_some() && b.node.is_some() { SIBLING_GAP } else { SIBLING_GAP / 2.0 };
            let least = self.at[pair[0]] + (a.breadth + b.breadth) / 2.0 + gap;
            if self.at[pair[1]] < least {
                self.at[pair[1]] = least;
            }
        }
        let shifts: Vec<f64> = slots
            .iter()
            .zip(wanted)
            .filter_map(|(slot, wanted)| wanted.map(|wanted| self.at[*slot] - wanted))
            .collect();
        if shifts.is_empty() {
            return;
        }
        let mean = shifts.iter().sum::<f64>() / shifts.len() as f64;
        for slot in &slots {
            self.at[*slot] -= mean / 2.0;
        }
    }

    fn size(&self) -> (f64, f64) {
        match self.direction {
            Direction::Down => (self.breadth, self.length),
            Direction::Right => (self.length, self.breadth),
        }
    }

    fn scale(&self, width: f64) -> f64 {
        ((width - EDGE * 2.0) / self.size().0.max(1.0)).min(1.0)
    }

    /// A point `at` across the flow and `along` it, in the diagram's own units.
    fn point(&self, at: f64, along: f64) -> (f64, f64) {
        match self.direction {
            Direction::Down => (at, along),
            Direction::Right => (along, at),
        }
    }

    /// Where along the flow the slot's middle is.
    fn middle(&self, slot: usize) -> f64 {
        let layer = self.slots[slot].layer;
        self.starts[layer] + self.depths[layer] / 2.0
    }

    fn scene(&self, nodes: &[Node], edges: &[Edge], width: f64) -> Scene {
        let scale = self.scale(width).max(MIN_SCALE);
        let (natural_width, natural_height) = self.size();
        let left = ((width - natural_width * scale) / 2.0).max(EDGE);
        let transform = Affine::translate((left, EDGE)) * Affine::scale(scale);
        let mut items = Vec::new();
        let mut labels = Vec::new();
        for (edge, route) in edges.iter().zip(&self.routes) {
            self.edge(edge, route, transform, scale, &mut items, &mut labels);
        }
        items.extend(labels);
        let mut frames = Vec::new();
        for (at, node) in nodes.iter().enumerate() {
            let slot = &self.slots[at];
            let corner = self.point(self.at[at] - slot.breadth / 2.0, self.middle(at) - slot.depth / 2.0);
            let corner = transform * kurbo::Point::new(corner.0, corner.1);
            let (w, h) = self.point(slot.breadth, slot.depth);
            let frame = [corner.x, corner.y, w * scale, h * scale];
            boxed(node, frame, scale, &mut items);
            frames.push(frame);
        }
        let at = items.len() as u32;
        let hits = nodes.iter().zip(&frames).map(|(node, frame)| hit(node, *frame, width, at)).collect();
        Scene {
            width: round(width),
            height: round(natural_height * scale + EDGE * 2.0),
            label: Some(format!("Diagram of {} boxes", nodes.len())),
            items,
            hits,
            ..Scene::default()
        }
    }

    /// The edge as a curve through its route's points, its arrowhead, and its label on a backing
    /// halfway along its first stretch.
    fn edge(
        &self,
        edge: &Edge,
        route: &[usize],
        transform: Affine,
        scale: f64,
        items: &mut Vec<Item>,
        labels: &mut Vec<Item>,
    ) {
        let last = route.len() - 1;
        let mut points: Vec<(f64, f64)> = route
            .iter()
            .enumerate()
            .map(|(step, slot)| {
                let half = self.slots[*slot].depth / 2.0;
                let along = match step {
                    0 => self.middle(*slot) + half,
                    step if step == last => self.middle(*slot) - half,
                    _ => self.middle(*slot),
                };
                (self.at[*slot], along)
            })
            .collect();
        if edge.reversed {
            points.reverse();
            points[0].1 = self.middle(route[last]) - self.slots[route[last]].depth / 2.0;
            points[last].1 = self.middle(route[0]) + self.slots[route[0]].depth / 2.0;
            points[0].0 += BACK_OFFSET;
            points[last].0 += BACK_OFFSET;
        }
        let sign = if points[last].1 >= points[last - 1].1 { 1.0 } else { -1.0 };
        let mut path = PathBuilder::new(transform);
        let first = self.point(points[0].0, points[0].1);
        path.move_to(first.0, first.1);
        for (step, pair) in points.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let end = if step + 1 == last { b.1 - ARROW * sign } else { b.1 };
            let mid = (a.1 + end) / 2.0;
            let (c1, c2, to) = (self.point(a.0, mid), self.point(b.0, mid), self.point(b.0, end));
            path.cubic_to(c1.0, c1.1, c2.0, c2.1, to.0, to.1);
        }
        let stroke = Stroke::new(Color::token("muted-stronger-foreground"), 1.5 * scale).round();
        items.push(Item::Path { path: path.finish().unwrap_or_default(), paint: Paint::stroke(stroke) });
        let (tip_at, tip_along) = points[last];
        let mut head = PathBuilder::new(transform);
        for (step, (across, back)) in [(0.0, 0.0), (-0.6, 1.0), (0.6, 1.0)].into_iter().enumerate() {
            let (x, y) = self.point(tip_at + ARROW * across, tip_along - ARROW * back * sign);
            match step {
                0 => head.move_to(x, y),
                _ => head.line_to(x, y),
            }
        }
        head.close();
        let fill = Paint::fill(Color::token("muted-stronger-foreground"));
        items.push(Item::Path { path: head.finish().unwrap_or_default(), paint: fill });
        let Some(label) = &edge.label else { return };
        let (a, b) = (points[0], points[1]);
        let (x, y) = self.point((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let centre = transform * kurbo::Point::new(x, y);
        let size = EDGE_LABEL_SIZE * scale;
        let room = EDGE_LABEL_WIDTH * scale;
        let wide = (text_width(label, EDGE_LABEL_SIZE) * scale).min(room);
        let height = size * 1.8;
        let edged = Stroke::new(Color::Surface(Layer::Border), 1.0);
        labels.push(Item::Rect {
            x: round(centre.x - wide / 2.0 - 6.0 * scale),
            y: round(centre.y - height / 2.0),
            width: round(wide + 12.0 * scale),
            height: round(height),
            rx: round(height / 2.0),
            ry: round(height / 2.0),
            paint: Paint { fill: Some(Color::Surface(Layer::Base)), stroke: Some(edged), ..Paint::default() },
        });
        labels.push(Item::Text(Text {
            text: label.clone(),
            x: round(centre.x),
            y: round(centre.y + size * 0.35),
            anchor: Anchor::Middle,
            font: Font::Ui { size: round(size), weight: Weight::Regular },
            color: Color::token("muted-foreground"),
            opacity: 1.0,
            max_width: Some(round(room)),
            dots: None,
        }));
    }
}

/// A box: its fill and border in its tone, its icon, its label and its detail.
fn boxed(node: &Node, [x, y, w, h]: [f64; 4], scale: f64, items: &mut Vec<Item>) {
    let (fill, border) = match node.tone {
        Some(token) => (Color::Wash(token.into()), Color::token(token)),
        None => (Color::Surface(Layer::Box), Color::Surface(Layer::Border)),
    };
    items.push(Item::Rect {
        x: round(x),
        y: round(y),
        width: round(w),
        height: round(h),
        rx: round(RADIUS * scale),
        ry: round(RADIUS * scale),
        paint: Paint { fill: Some(fill), stroke: Some(Stroke::new(border, 1.0)), ..Paint::default() },
    });
    let room = w - PADDING * 2.0 * scale;
    let icon = node.icon.as_ref().map(|_| (ICON_SIZE + ICON_GAP) * scale).unwrap_or(0.0);
    let label_width = (text_width(&node.label, LABEL_SIZE) * scale).min(room - icon);
    let centre = x + w / 2.0;
    let start = centre - (label_width + icon) / 2.0;
    let label_y = match node.detail {
        Some(_) => y + 21.0 * scale,
        None => y + h / 2.0 + LABEL_SIZE * 0.35 * scale,
    };
    if let Some(glyph) = &node.icon {
        items.push(Item::Icon {
            glyph: glyph.clone(),
            x: round(start + ICON_SIZE * scale / 2.0),
            y: round(label_y - LABEL_SIZE * 0.35 * scale),
            size: round(ICON_SIZE * scale),
            color: node.tone.map_or(Color::token("muted-foreground"), Color::token),
            opacity: 1.0,
        });
    }
    items.push(Item::Text(Text {
        text: node.label.clone(),
        x: round(start + icon),
        y: round(label_y),
        anchor: Anchor::Start,
        font: Font::Ui { size: round(LABEL_SIZE * scale), weight: Weight::Medium },
        color: Color::token("foreground"),
        opacity: 1.0,
        max_width: Some(round((room - icon).max(0.0))),
        dots: None,
    }));
    let Some(detail) = &node.detail else { return };
    items.push(Item::Text(Text {
        text: detail.clone(),
        x: round(centre),
        y: round(y + 38.0 * scale),
        anchor: Anchor::Middle,
        font: Font::Ui { size: round(DETAIL_SIZE * scale), weight: Weight::Regular },
        color: Color::token("muted-foreground"),
        opacity: 1.0,
        max_width: Some(round(room.max(0.0))),
        dots: None,
    }));
}

/// The box under the pointer: outlined, with its whole label and detail in a tooltip.
fn hit(node: &Node, [x, y, w, h]: [f64; 4], width: f64, at: u32) -> Hit {
    let outline = node.tone.map_or(Color::token("foreground"), Color::token);
    let lit = Item::Rect {
        x: round(x),
        y: round(y),
        width: round(w),
        height: round(h),
        rx: round(RADIUS),
        ry: round(RADIUS),
        paint: Paint::stroke(Stroke::new(outline, 1.5)),
    };
    let left = x + w / 2.0 > width / 2.0;
    let edge = if left { x - 8.0 } else { x + w + 8.0 };
    let rows = node.detail.iter().map(|detail| TipRow { color: None, name: String::new(), value: detail.clone() });
    Hit {
        region: Region::Rect { x: round(x), y: round(y), width: round(w), height: round(h) },
        at,
        lit: vec![lit],
        tip: Tip { x: round(edge), y: round(y), left, title: node.label.clone(), rows: rows.collect() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(json: &str) -> Map {
        Value::from_json_str(json).unwrap().as_object().unwrap().clone()
    }

    fn boxes(scene: &Scene) -> Vec<[f32; 4]> {
        scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Rect { x, y, width, height, rx, paint, .. } if paint.stroke.is_some() && *rx * 2.0 < *height => {
                    Some([*x, *y, *width, *height])
                }
                _ => None,
            })
            .collect()
    }

    const PIPELINE: &str = r#"{"nodes": [{"id": "push", "label": "Push"}, {"id": "build", "label": "Build"},
        {"id": "test", "label": "Test", "tone": "success"}, {"id": "lint", "label": "Lint"},
        {"id": "deploy", "label": "Deploy", "detail": "Production", "icon": "rocket"}],
        "edges": [{"from": "push", "to": "build"}, {"from": "build", "to": "test"}, {"from": "build", "to": "lint"},
        {"from": "test", "to": "deploy", "label": "green"}, {"from": "lint", "to": "deploy"}, {"from": "push", "to": "deploy"}]}"#;

    #[test]
    fn boxes_go_in_layers_down_the_flow_without_overlapping() {
        let scene = layout(&props(PIPELINE), 600.0);
        let frames = boxes(&scene);
        assert_eq!(frames.len(), 5);
        let [push, build, test, lint, deploy] = [frames[0], frames[1], frames[2], frames[3], frames[4]];
        assert!(push[1] < build[1] && build[1] < test[1] && test[1] < deploy[1]);
        assert_eq!(test[1], lint[1], "test and lint share a layer");
        assert!(test[0] + test[2] <= lint[0] || lint[0] + lint[2] <= test[0], "side by side");
        assert!(scene.height > deploy[1] + deploy[3]);
        for frame in &frames {
            assert!(frame[0] >= 0.0 && frame[0] + frame[2] <= 600.0, "{frame:?}");
        }
        assert_eq!(scene.hits.len(), 5);
        assert!(scene.items.iter().any(|item| matches!(item, Item::Icon { .. })));
        assert!(scene.items.iter().any(|item| matches!(item, Item::Text(text) if text.text == "green")));
    }

    #[test]
    fn left_to_right_turns_the_layers_and_a_narrow_column_goes_top_to_bottom() {
        let wide = props(&PIPELINE.replacen('{', r#"{"direction": "LR", "#, 1));
        let frames = boxes(&layout(&wide, 900.0));
        assert!(frames[0][0] < frames[1][0] && frames[1][0] < frames[2][0], "{frames:?}");
        let narrow = boxes(&layout(&wide, 300.0));
        assert!(narrow[0][1] < narrow[1][1], "{narrow:?}");
    }

    #[test]
    fn a_cycle_is_drawn_and_unknown_ends_are_left_out() {
        let cycle = props(
            r#"{"nodes": [{"id": "a", "label": "Draft"}, {"id": "b", "label": "Review"}, {"id": "c", "label": "Done"}],
            "edges": [{"from": "a", "to": "b"}, {"from": "b", "to": "a", "label": "changes"}, {"from": "b", "to": "c"},
            {"from": "b", "to": "nowhere"}, {"from": "c", "to": "c"}]}"#,
        );
        let scene = layout(&cycle, 400.0);
        let frames = boxes(&scene);
        assert!(frames[0][1] < frames[1][1] && frames[1][1] < frames[2][1]);
        let curves =
            scene.items.iter().filter(|item| matches!(item, Item::Path { paint, .. } if paint.stroke.is_some()));
        assert_eq!(curves.count(), 3);
        assert_eq!(layout(&props(r#"{"nodes": [], "edges": []}"#), 400.0).height, 0.0);
    }
}
