//! The canvas as a scene in view points: the grid, a lane a way along each pair's route with
//! dots travelling from its output to its input, the lines being drawn, the cards with their lanes'
//! sockets and the socket to draw from, the two ways' pills, the marquee and the cut's trail.

use std::collections::HashMap;
use std::sync::OnceLock;

use kurbo::{Affine, Point, Rect, Vec2};
use serde_json::Value;

use super::canvas::{
    BOTH_WAYS, BOTH_WAYS_ICON, Canvas, Card, DRAW_IN, FADE, GHOST_LOOP, GRID, GRID_ORIGIN, GROUP_HEAD, GROUP_INSET,
    GROUP_RADIUS, Gesture, HANDLE_GROW, HANDLE_RADIUS, Hit, LABEL_ICON_GAP, Line, ONE_WAY, ONE_WAY_ICON, PILL_SIZE,
    PULSE, Pressed, RETRACT, SNAP_GROW, SOCKET_RADIUS, Server, TRAIL_FADE, Target,
};
use super::geometry::Side;
use super::geometry::{self, Route, ease_out};
use super::logos;
use crate::render::openui::canvas::{
    Anchor, Color, Font, Grid, Item, Paint, PathBuilder, Scene, Shadow, Stroke, Text, Weight, round,
};
use crate::render::openui::tree::icons;
use crate::server_groups::{self, ServerGroup};
use motile_protocol::auth_api::DEFAULT_SERVER_ICON;

const LINK_WIDTH: f64 = 1.5;
/// A card's layout, in points from its top left corner: the padding at its sides, the icon's tile
/// and the gap after it, the name's and status's baselines under the tile's top, how far in the
/// status dot sits and the room kept for it, the hairline above the specs, and the baselines of the
/// links between the tile and the hairline and of the specs under it.
const PAD: f64 = 14.0;
const TILE: f64 = 36.0;
const TILE_GAP: f64 = 10.0;
const NAME_BASELINE: f64 = 15.0;
const STATUS_BASELINE: f64 = NAME_BASELINE + 16.0;
const DOT_INSET: f64 = PAD;
const DOT_ROOM: f64 = 12.0;
const SPECS_ROW: f64 = 36.0;
const LINKS_BASELINE: f64 = ((PAD + TILE + geometry::CARD_HEIGHT - SPECS_ROW) / 2.0 + CAP_MIDDLE).round();
/// The system's mark before the specs: its size, the gap after it, and the middle of the specs' capitals
/// above their baseline, which it is centred on.
const MARK: f64 = 11.0;
/// A server's name and a group's, alike.
const NAME_SIZE: f64 = 13.0;
/// A card's footer while its server hasn't told its machine's specs.
const NO_SPECS: &str = "Details show once it connects";
/// A group's header: its words as far from the frame's side as from its top and from its cards,
/// the baselines of its name and its links, and its settings icon's size.
const GROUP_TEXT_INSET: f64 = 16.0;
const GROUP_NAME_BASELINE: f64 = 26.0;
const GROUP_LINKS_BASELINE: f64 = 41.0;
const GROUP_SETTINGS_ICON: f64 = 16.0;
const MARK_GAP: f64 = 5.0;
const CAP_MIDDLE: f64 = 11.0 * 0.36;
/// The marks' own box, 24 × 24.
const LOGO_BOX: f64 = 24.0;

/// A travelling dot: its radius, how far from a line's ends it keeps (past the ring and the pointer),
/// and over how much of the line it fades in and out.
const DOT_RADIUS: f64 = 2.0;
const DOT_CLEAR: f64 = 6.0 + SOCKET_RADIUS;
/// The line of the ring a line is drawn from, a little heavier than a lane's ring.
const SOCKET_STROKE: f64 = 1.75;
const DOT_FADE: f64 = 8.0;
/// The arrowhead where a lane arrives: its length along the lane and its width across.
const HEAD_LENGTH: f64 = 6.0;
const HEAD_WIDTH: f64 = 7.0;

/// How the dots go along a lane: apart and fast (in world points, a second), and how strong.
#[derive(Clone, Copy)]
pub struct Dots {
    pub spacing: f64,
    pub speed: f64,
    pub opacity: f64,
}

pub const IDLE: Dots = Dots { spacing: 28.0, speed: 24.0, opacity: 0.55 };
pub const BUSY: Dots = Dots { spacing: 18.0, speed: 70.0, opacity: 0.95 };

pub fn scene(canvas: &Canvas, lines: &[Line]) -> Scene {
    let mut scene = Scene { label: Some("Connected servers".to_owned()), ..Scene::empty(canvas.size.x, canvas.size.y) };
    if canvas.cards.len() < 2 {
        return scene;
    }
    let mut painter = Painter {
        canvas,
        camera: Affine::translate(canvas.pan.value().to_vec2()) * Affine::scale(canvas.zoom.value),
        zoom: canvas.zoom.value,
        time: canvas.time,
        items: Vec::new(),
        ends: Vec::new(),
    };
    painter.groups();
    painter.ghost();
    painter.fades();
    painter.links(lines);
    painter.lines();
    painter.cards();
    painter.lane_ends();
    painter.handles_to_draw_from();
    painter.drop_pills();
    painter.marquee();
    painter.trail();
    scene.items = painter.items;
    scene.grid = Some(grid(canvas));
    scene
}

/// A card's or a group's shadow, `lift` (0 to 1) off the canvas.
fn lifted_shadow(dark: bool, lift: f64, z: f64) -> Shadow {
    let lift = lift.clamp(0.0, 1.0);
    Shadow {
        color: Color::token("shadow"),
        opacity: round(lerp(opacity(dark, "shadow"), opacity(dark, "shadow-stronger"), lift)),
        y: round((1.5 + 4.5 * lift) * z),
        blur: round((6.0 + 12.0 * lift) * z),
    }
}

fn grid(canvas: &Canvas) -> Grid {
    let zoom = canvas.zoom.value;
    let spacing = GRID * zoom;
    let origin = canvas.pan.value() + GRID_ORIGIN * zoom;
    Grid {
        x: round(origin.x.rem_euclid(spacing)),
        y: round(origin.y.rem_euclid(spacing)),
        spacing: round(spacing),
        r: round(zoom.clamp(0.75, 1.25)),
        color: Color::token("canvas-dot"),
        opacity: 1.0,
    }
}

/// How a link is stroked.
#[derive(Clone)]
struct Look {
    color: Color,
    width: f64,
    opacity: f64,
    dash: Option<(Vec<f64>, f64)>,
}

impl Look {
    fn new(color: &'static str, width: f64) -> Look {
        Look { color: Color::token(color), width, opacity: 1.0, dash: None }
    }
}

struct Painter<'a> {
    canvas: &'a Canvas,
    camera: Affine,
    zoom: f64,
    time: f64,
    items: Vec<Item>,
    /// Where lanes leave cards (filled) and arrive (rings), in their colours, painted over the cards.
    ends: Vec<LaneEnd>,
}

/// What a lane has at its ends, in its colour: a ring where it leaves its card, an arrowhead where
/// it arrives.
enum LaneEnd {
    Ring { at: Point, color: &'static str },
    Head { tip: Point, way: Vec2, color: &'static str },
}

impl Painter<'_> {
    fn view(&self, world: Point) -> Point {
        self.camera * world
    }

    /// A length on the device's pixel grid, so that what meets lines up to the pixel.
    fn snap(&self, value: f64) -> f64 {
        let scale = self.canvas.scale.max(1.0);
        (value * scale).round() / scale
    }

    fn snapped(&self, rect: Rect) -> Rect {
        Rect::new(self.snap(rect.x0), self.snap(rect.y0), self.snap(rect.x1), self.snap(rect.y1))
    }

    fn stroke_of(&self, look: &Look) -> Stroke {
        let mut stroke = Stroke::new(look.color.clone(), look.width * self.zoom).round();
        if let Some((dash, offset)) = &look.dash {
            stroke = stroke.dashed(&dash.iter().map(|length| length * self.zoom).collect::<Vec<_>>());
            stroke.dash_offset = round(offset * self.zoom);
        }
        stroke
    }

    fn path(&mut self, build: impl FnOnce(&mut PathBuilder), paint: Paint) {
        let mut path = PathBuilder::new(self.camera);
        build(&mut path);
        self.items.extend(path.finish().map(|path| Item::Path { path, paint }));
    }

    /// `route` on the screen: its points through the camera onto the pixel grid, its bends scaled,
    /// so that a lane, its ends and its dots all sit on the same line.
    fn on_screen(&self, route: &Route) -> Route {
        let snap = |point: Point| {
            let at = self.view(point);
            Point::new(self.snap(at.x), self.snap(at.y))
        };
        route.mapped(snap, self.zoom)
    }

    fn route(&mut self, route: &Route, look: &Look) {
        let on_screen = self.on_screen(route);
        self.screen_route(&on_screen, look);
    }

    fn screen_route(&mut self, route: &Route, look: &Look) {
        let paint = Paint { opacity: look.opacity as f32, ..Paint::stroke(self.stroke_of(look)) };
        let mut path = PathBuilder::new(Affine::IDENTITY);
        route.append(&mut path);
        self.items.extend(path.finish().map(|path| Item::Path { path, paint }));
    }

    /// Dots travelling along `route` as it is drawn, bends rounded, from its start, on its first
    /// `until` share: none near its ends, fading in after the start and out before the end, standing
    /// still with reduced motion.
    fn dots(&mut self, route: &Route, color: &'static str, dots: Dots, until: f64) {
        let on_screen = self.on_screen(route);
        self.screen_dots(&on_screen, color, dots, until, DOT_CLEAR);
    }

    /// `dots` on a route already on the screen, keeping `clear` from its ends, where they have
    /// faded out.
    fn screen_dots(&mut self, route: &Route, color: &'static str, dots: Dots, until: f64, clear: f64) {
        let z = self.zoom;
        let (clear, fading, spacing) = (clear * z, DOT_FADE * z, dots.spacing * z);
        let length = route.drawn_length();
        if length < 2.0 * clear {
            return;
        }
        let travelled = if self.canvas.reduce_motion { 0.0 } else { self.time * dots.speed * z };
        let mut along = travelled.rem_euclid(spacing);
        let r = round(DOT_RADIUS * z);
        while along <= (length * until).min(length - clear) {
            if along >= clear {
                let fade = ((along - clear) / fading).min((length - clear - along) / fading).clamp(0.0, 1.0);
                let (at, _) = route.drawn_at(along);
                let paint = Paint { opacity: round(dots.opacity * fade), ..Paint::fill(Color::token(color)) };
                self.items.push(Item::Circle { cx: round(at.x), cy: round(at.y), r, paint });
            }
            along += spacing;
        }
    }

    fn ghost(&mut self) {
        let Some((a, b)) = self.canvas.ghost() else { return };
        let route = self.canvas.route_between(a, b);
        let phase = self.time.rem_euclid(GHOST_LOOP);
        let drawn = ease_out(phase / 1.2).max(0.001);
        let opacity = if phase < 2.0 { 1.0 } else { 1.0 - (phase - 2.0) / (GHOST_LOOP - 2.0) };
        let look =
            Look { opacity, dash: Some((vec![5.0, 6.0], 0.0)), ..Look::new("muted-strongest-foreground", LINK_WIDTH) };
        self.route(&route.trimmed(0.0, drawn), &look);
        self.dots(&route, "muted-stronger-foreground", Dots { opacity: IDLE.opacity * opacity, ..IDLE }, drawn);
    }

    fn fades(&mut self) {
        for fade in &self.canvas.fades {
            let opacity = 1.0 - (self.time - fade.start) / FADE;
            self.route(&fade.route, &Look { opacity, ..Look::new("muted-strongest-foreground", LINK_WIDTH) });
        }
    }

    fn links(&mut self, lines: &[Line]) {
        let canvas = self.canvas;
        let (lit, moving) = match &canvas.gesture {
            Some(Gesture::Cut { lit, .. }) => (lit.clone(), None),
            Some(Gesture::Reconnect { dir, moved: true, .. }) => (Default::default(), Some(dir.clone())),
            _ => (Default::default(), None),
        };
        let hovered = match &canvas.hover {
            Some(Hit::Link(dir) | Hit::End { dir, .. }) if canvas.gesture.is_none() => Some(dir.clone()),
            _ => None,
        };
        let chosen = canvas.selected_link.as_ref().map(|dir| canvas.line_of(dir));
        let mut lines: Vec<&Line> = lines.iter().filter(|line| Some(line.dir()) != moving).collect();
        lines.sort_by_key(|line| {
            let dir = line.dir();
            (Some(&dir) == chosen.as_ref(), Some(&dir) == hovered.as_ref())
        });
        for line in lines {
            let dir = line.dir();
            let used = canvas.in_use(&line.from, &line.to);
            let selected = chosen.as_ref() == Some(&dir);
            let hover = hovered.as_ref() == Some(&dir);
            let speed = if used { BUSY } else { IDLE };
            let (look, dot, end, pace) = match () {
                _ if lit.contains(&dir) => (Look::new("destructive", LINK_WIDTH), "destructive", "destructive", IDLE),
                _ if selected => (Look::new("primary", LINK_WIDTH), "primary", "primary", speed),
                _ if hover => (Look::new("muted-foreground", LINK_WIDTH), "foreground", "muted-foreground", speed),
                _ if used => (Look { opacity: 0.5, ..Look::new("primary", LINK_WIDTH) }, "primary", "primary", BUSY),
                _ => (
                    Look::new("muted-strongest-foreground", LINK_WIDTH),
                    "muted-foreground",
                    "muted-stronger-foreground",
                    IDLE,
                ),
            };
            let drawn = match canvas.draws.iter().find(|draw| canvas.line_of(&draw.dir) == dir) {
                Some(draw) if self.time < draw.start => continue,
                Some(draw) => ease_out((self.time - draw.start) / DRAW_IN).max(0.001),
                None => 1.0,
            };
            let lane = self.on_screen(&line.route);
            let (r, head) = (SOCKET_RADIUS * self.zoom, HEAD_LENGTH * self.zoom);
            let length = lane.length();
            if length <= r + head {
                continue;
            }
            let visible = lane.trimmed(r / length, 1.0 - head / length);
            self.screen_route(&visible.trimmed(0.0, drawn), &look);
            // The lane already stops short of its ring and its head: the dots fade out right at them.
            self.screen_dots(&visible, dot, pace, drawn, DOT_RADIUS);
            self.ends.push(LaneEnd::Ring { at: lane.start(), color: end });
            if drawn >= 1.0 {
                let way = (lane.end() - lane.points[lane.points.len() - 2]).normalize();
                self.ends.push(LaneEnd::Head { tip: lane.end(), way, color: end });
            }
            if selected || hover {
                self.handles(&line.route, &dir, &look);
            }
        }
    }

    /// Rings near a hovered or selected line's ends, which drag its ends to other cards.
    fn handles(&mut self, route: &Route, dir: &(String, String), look: &Look) {
        let under = match &self.canvas.hover {
            Some(Hit::End { dir: hovered, input }) if hovered == dir => Some(*input),
            _ => None,
        };
        for input in [false, true] {
            let at = self.view(Canvas::end_handle(route, input));
            let r = if under == Some(input) { 5.0 } else { 3.5 } * self.zoom.max(0.8);
            let paint =
                Paint { stroke: Some(Stroke::new(look.color.clone(), 1.5)), ..Paint::fill(Color::token("card")) };
            self.items.push(Item::Circle { cx: round(at.x), cy: round(at.y), r: round(r), paint });
        }
    }

    /// The lines being drawn, moved, made from the keyboard or springing back.
    fn lines(&mut self) {
        let canvas = self.canvas;
        let look = Look::new("primary", LINK_WIDTH);
        match &canvas.gesture {
            Some(Gesture::Connect { sources, end, target, .. }) => {
                let to = target.as_ref().and_then(|target| canvas.card(&target.card));
                for source in sources.iter().filter_map(|id| canvas.card(id)) {
                    let route = match to {
                        Some(to) => Some(canvas.route_between(source, to)),
                        None => canvas.route_to_point(source, end.value()),
                    };
                    let Some(route) = route else { continue };
                    self.route(&route, &look);
                    self.dots(&route, "primary", BUSY, 1.0);
                }
            }
            Some(Gesture::Reconnect { dir, input, moved: true, end, target, .. }) => {
                let fixed = if *input { &dir.0 } else { &dir.1 };
                let (Some(fixed), to) = (canvas.card(fixed), target.as_deref().and_then(|id| canvas.card(id))) else {
                    return;
                };
                let route = match (to, *input) {
                    (Some(to), true) => Some(canvas.route_between(fixed, to)),
                    (Some(to), false) => Some(canvas.route_between(to, fixed)),
                    (None, true) => canvas.route_to_point(fixed, end.value()),
                    (None, false) => canvas.route_to_point(fixed, end.value()).map(|route| route.reversed()),
                };
                let Some(route) = route else { return };
                let (look, mark) = match target {
                    Some(_) => (look.clone(), "primary"),
                    None => (Look { opacity: 0.6, ..Look::new("destructive", LINK_WIDTH) }, "destructive"),
                };
                self.route(&route, &look);
                self.dots(&route, mark, BUSY, 1.0);
            }
            _ => {}
        }
        if let Some(keyboard) = &canvas.keyboard
            && let (Some(from), Some(to)) =
                (canvas.card(&keyboard.from), keyboard.to.as_deref().and_then(|id| canvas.card(id)))
        {
            let route = canvas.route_between(from, to);
            self.route(&route, &look);
            self.dots(&route, "primary", BUSY, 1.0);
        }
        if let Some(retract) = &canvas.retract {
            let left = 1.0 - ease_out((self.time - retract.start) / RETRACT);
            if left <= 0.0 {
                return;
            }
            for route in &retract.routes {
                self.route(&route.trimmed(0.0, left), &Look { opacity: 0.7, ..look.clone() });
            }
        }
    }

    /// A frame behind each group's cards, concentric with them, its header above them: its icon
    /// and name, its links under them, and its settings button at the right. Its
    /// edge is in the primary colour while its servers are the ones selected, ringed while a line
    /// snaps to it.
    fn groups(&mut self) {
        let canvas = self.canvas;
        let z = self.zoom;
        for group in &canvas.groups {
            let Some(world) = canvas.group_rect(group) else { continue };
            let rect = self.snapped(view_rect(self, world));
            let selected = group.members.len() == canvas.selected.len()
                && group.members.iter().all(|id| canvas.selected.contains(id));
            let edge = if selected { "primary" } else { "border-card" };
            let paint = Paint {
                stroke: Some(Stroke::new(Color::token(edge), if selected { 1.5 } else { 1.0 })),
                shadow: Some(lifted_shadow(canvas.dark, canvas.group_lift(group), z)),
                ..Paint::fill(Color::token("background-secondary"))
            };
            let ring = canvas.group_ring(group);
            let radius = GROUP_RADIUS * (1.0 + SNAP_GROW * ring) * z;
            self.items.push(rounded(rect, radius, paint));
            if ring > 0.01 {
                let paint =
                    Paint { opacity: round(ring.min(1.0)), ..Paint::stroke(Stroke::new(Color::token("primary"), 2.5)) };
                self.items.push(rounded(rect.inflate(4.0, 4.0), radius + 4.0, paint));
            }
            self.group_header(group, rect);
        }
    }

    fn group_header(&mut self, group: &ServerGroup, rect: Rect) {
        let canvas = self.canvas;
        let z = self.zoom;
        let left = rect.x0 + GROUP_TEXT_INSET * z;
        let button = canvas.group_settings(group).map(|button| self.snapped(view_rect(self, button)));
        let right = button.map_or(rect.x1 - GROUP_TEXT_INSET * z, |button| button.x0 - TILE_GAP * z);
        let room = (right - left).max(0.0);
        let head = canvas.group_cards(group).map_or(GROUP_HEAD, |cards| super::canvas::group_head(cards.height()));
        let middled = rect.y0 + (head - GROUP_HEAD) / 2.0 * z;
        let name_baseline = middled + GROUP_NAME_BASELINE * z;
        let icon_center = Point::new(left + NAME_SIZE / 2.0 * z, name_baseline - NAME_SIZE * 0.36 * z);
        self.server_icon(server_groups::icon(group), icon_center, NAME_SIZE * z, 1.0);
        let indent = (NAME_SIZE + MARK_GAP) * z;
        self.items.push(text(
            canvas.group_label(group),
            left + indent,
            name_baseline,
            NAME_SIZE * z,
            Weight::Semibold,
            "foreground",
            Anchor::Start,
            Some((room - indent).max(0.0)),
        ));
        let counts = canvas.link_counts(&Canvas::group_node(group));
        self.links_row(counts, left, room, middled + GROUP_LINKS_BASELINE * z, z, 1.0);
        if let Some(button) = button {
            self.group_settings(group, button);
        }
    }

    /// The header's settings button, concentric with the frame's corner, lit under the pointer and
    /// the moment a finger lands on it.
    fn group_settings(&mut self, group: &ServerGroup, button: Rect) {
        let canvas = self.canvas;
        let z = self.zoom;
        let hovered = canvas.hover == Some(Hit::GroupSettings(group.id.clone()));
        let pressed = matches!(
            &canvas.gesture,
            Some(Gesture::Press { pressed: Pressed::GroupSettings(id), .. }) if *id == group.id
        );
        let fill = match (pressed, hovered) {
            (true, _) => Some("background-secondary-accent-stronger"),
            (false, true) => Some("background-secondary-accent"),
            _ => None,
        };
        if let Some(fill) = fill {
            self.items.push(rounded(button, (GROUP_RADIUS - GROUP_INSET) * z, Paint::fill(Color::token(fill))));
        }
        let Some(glyph) = icons::glyph("settings") else { return };
        let color = if fill.is_some() { "foreground" } else { "muted-foreground" };
        self.items.push(Item::Icon {
            glyph: glyph.glyph,
            x: round(button.center().x),
            y: round(button.center().y),
            size: round(GROUP_SETTINGS_ICON * z),
            color: Color::token(color),
            opacity: 1.0,
        });
    }

    fn cards(&mut self) {
        let canvas = self.canvas;
        let mut order: Vec<&Card> = canvas.cards.iter().collect();
        order.sort_by(|a, b| (a.lift.value + a.ring.value).total_cmp(&(b.lift.value + b.ring.value)));
        for card in order {
            self.card(card);
        }
    }

    fn card(&mut self, card: &Card) {
        let canvas = self.canvas;
        let z = self.zoom;
        let server = &card.server;
        let dim = if server.online && server.capable { 1.0 } else { opacity(canvas.dark, "disabled") };
        let rect = self.snapped(view_rect(self, card.shape(0.0).rect()));
        let grow = card.grow();
        let radius = geometry::CARD_RADIUS * grow * z;
        let lift = if card.grouped { 0.0 } else { card.lift.value };
        let shadow = lifted_shadow(canvas.dark, lift, z);
        let selected = !card.grouped && canvas.selected.contains(&server.id);
        let border = if selected { "primary" } else { "border-card" };
        self.items.push(rounded(
            rect,
            radius,
            Paint {
                stroke: Some(Stroke::new(Color::token(border), if selected { 1.5 } else { 1.0 })),
                shadow: Some(shadow),
                ..Paint::fill(Color::token("card"))
            },
        ));
        if card.ring.value > 0.01 && !card.grouped {
            let ring = Paint {
                opacity: round(card.ring.value.min(1.0)),
                ..Paint::stroke(Stroke::new(Color::token("primary"), 2.5))
            };
            self.items.push(rounded(rect.inflate(4.0, 4.0), radius + 4.0, ring));
        }
        if canvas.focus.as_deref() == Some(&server.id) {
            let ring = Paint::stroke(Stroke::new(Color::token("ring"), 2.0));
            self.items.push(rounded(rect.inflate(4.0, 4.0), radius + 4.0, ring));
        }
        let unit = z * grow;
        let (left, top, right) = (rect.x0, rect.y0, rect.x1);
        let pad = PAD * unit;
        let tile_top = PAD;
        let tile = Rect::from_origin_size((left + pad, top + tile_top * unit), (TILE * unit, TILE * unit));
        let paint = Paint { opacity: dim as f32, ..Paint::fill(Color::token("card-accent")) };
        self.items.push(rounded(tile, 8.0 * unit, paint));
        self.server_icon(&server.icon, tile.center(), 16.0 * unit, dim);
        let text_left = tile.x1 + TILE_GAP * unit;
        let status_color = if server.capable || !server.online { "muted-foreground" } else { "warning" };
        let lines = [
            (
                server.name.clone(),
                tile_top + NAME_BASELINE,
                NAME_SIZE,
                Weight::Semibold,
                "foreground",
                right - (pad + DOT_ROOM * unit),
            ),
            (canvas.status(card), tile_top + STATUS_BASELINE, 11.0, Weight::Regular, status_color, right - pad),
        ];
        for (words, baseline, size, weight, color, end) in lines {
            let room = Some((end - text_left).max(0.0));
            let mut line =
                text(words, text_left, top + baseline * unit, size * unit, weight, color, Anchor::Start, room);
            if let Item::Text(text) = &mut line {
                text.opacity = dim as f32;
            }
            self.items.push(line);
        }
        self.status_dot(server, right - DOT_INSET * unit, top + DOT_INSET * unit, unit);
        if !card.grouped {
            let counts = canvas.link_counts(&server.id);
            let pad = PAD * unit;
            self.links_row(counts, rect.x0 + pad, rect.width() - 2.0 * pad, rect.y0 + LINKS_BASELINE * unit, unit, dim);
        }
        self.machine(card, rect, unit, dim);
    }

    /// How many servers (or groups) it controls and how many control it, its icon and words in the
    /// columns of the specs': a card's between its top row and its hairline, a group's under its cards.
    fn links_row(
        &mut self,
        (controls, controlled_by): (usize, usize),
        left: f64,
        width: f64,
        baseline: f64,
        unit: f64,
        dim: f64,
    ) {
        let (icon, words) = super::text::links(controls, controlled_by);
        if let Some(glyph) = icons::glyph(icon) {
            self.items.push(Item::Icon {
                glyph: glyph.glyph,
                x: round(left + MARK / 2.0 * unit),
                y: round(baseline - CAP_MIDDLE * unit),
                size: round(MARK * unit),
                color: Color::token("muted-foreground"),
                opacity: dim as f32,
            });
        }
        let indent = (MARK + MARK_GAP) * unit;
        let room = Some((width - indent).max(0.0));
        let mut line =
            text(words, left + indent, baseline, 11.0 * unit, Weight::Regular, "muted-foreground", Anchor::Start, room);
        if let Item::Text(text) = &mut line {
            text.opacity = dim as f32;
            text.dots = Some(Color::token("muted-stronger-foreground"));
        }
        self.items.push(line);
    }

    /// The online dot near the card's top right corner, pulsing while agents work.
    fn status_dot(&mut self, server: &Server, cx: f64, cy: f64, unit: f64) {
        let dot = if server.online { "success" } else { "muted-strongest-foreground" };
        if server.online && server.agents > 0 {
            let phase = self.time.rem_euclid(PULSE) / PULSE;
            let paint = Paint { opacity: round(0.5 * (1.0 - phase)), ..Paint::fill(Color::token(dot)) };
            let r = round((3.5 + 6.0 * ease_out(phase)) * unit);
            self.items.push(Item::Circle { cx: round(cx), cy: round(cy), r, paint });
        }
        let paint = Paint::fill(Color::token(dot));
        self.items.push(Item::Circle { cx: round(cx), cy: round(cy), r: round(3.5 * unit), paint });
    }

    /// Under a card's top row: a hairline and its machine's specs.
    fn machine(&mut self, card: &Card, rect: Rect, unit: f64, dim: f64) {
        let server = &card.server;
        let (left, top, pad) = (rect.x0, rect.y0, PAD * unit);
        let specs_top = card.height() - SPECS_ROW;
        let hairline = 1.0;
        let line_y = self.snap(top + specs_top * unit);
        let line = Rect::new(left + pad, line_y, rect.x1 - pad, line_y + hairline);
        self.items.push(Item::Rect {
            x: round(line.x0),
            y: round(line.y0),
            width: round(line.width()),
            height: round(line.height()).max(0.01),
            rx: 0.0,
            ry: 0.0,
            paint: Paint::fill(Color::token("border-card")),
        });
        let specs = super::text::specs(server.os.as_deref(), server.cores, server.memory);
        let baseline = top + ((specs_top + card.height()) / 2.0 + CAP_MIDDLE).round() * unit;
        if specs.is_empty() {
            let room = Some(rect.width() - 2.0 * pad);
            let mut line = text(
                NO_SPECS.to_owned(),
                left + pad,
                baseline,
                11.0 * unit,
                Weight::Regular,
                "muted-foreground",
                Anchor::Start,
                room,
            );
            if let Item::Text(text) = &mut line {
                text.opacity = dim as f32;
            }
            self.items.push(line);
            return;
        }
        let mark = Rect::from_origin_size(
            (left + pad, baseline - (CAP_MIDDLE + MARK / 2.0) * unit),
            (MARK * unit, MARK * unit),
        );
        self.system_mark(&server.platform, server.os.as_deref(), mark, dim);
        let indent = (MARK + MARK_GAP) * unit;
        let room = Some(rect.width() - 2.0 * pad - indent);
        let mut line = text(
            specs,
            left + pad + indent,
            baseline,
            11.0 * unit,
            Weight::Regular,
            "muted-foreground",
            Anchor::Start,
            room,
        );
        if let Item::Text(text) = &mut line {
            text.opacity = dim as f32;
            text.dots = Some(Color::token("muted-stronger-foreground"));
        }
        self.items.push(line);
    }

    /// The server's icon, `size` points wide and centred on `center`: Lucide's, or one of the
    /// machines Lucide doesn't draw, stroked as Lucide's are.
    fn server_icon(&mut self, icon: &str, center: Point, size: f64, dim: f64) {
        if let Some(data) = logos::machine(icon) {
            let place = Rect::from_center_size(center, (size, size));
            let stroke = Stroke::new(Color::token("foreground"), 2.0 * size / LOGO_BOX).round();
            let paint = Paint { opacity: dim as f32, ..Paint::stroke(stroke) };
            self.items.extend(svg_path(data, place).map(|path| Item::Path { path, paint }));
            return;
        }
        let glyph = icons::glyph(icon).or_else(|| icons::glyph(DEFAULT_SERVER_ICON));
        let Some(glyph) = glyph else { return };
        self.items.push(Item::Icon {
            glyph: glyph.glyph,
            x: round(center.x),
            y: round(center.y),
            size: round(size),
            color: Color::token("foreground"),
            opacity: dim as f32,
        });
    }

    /// The mark of the server's system in `place`: its distribution's or its platform's from Simple
    /// Icons, else Lucide's server; filled in the specs' colour.
    fn system_mark(&mut self, platform: &str, os: Option<&str>, place: Rect, dim: f64) {
        let path = logos::of(platform, os).and_then(|data| svg_path(data, place));
        let Some(path) = path else {
            let Some(glyph) = icons::glyph(DEFAULT_SERVER_ICON) else { return };
            let center = place.center();
            self.items.push(Item::Icon {
                glyph: glyph.glyph,
                x: round(center.x),
                y: round(center.y),
                size: round(place.height()),
                color: Color::token("muted-foreground"),
                opacity: dim as f32,
            });
            return;
        };
        let paint = Paint { opacity: dim as f32, ..Paint::fill(Color::token("muted-foreground")) };
        self.items.push(Item::Path { path, paint });
    }

    /// Each lane's ends on its cards' borders: the ring it starts from, centred on the border of the
    /// card it leaves, and the arrowhead it ends in, its tip on the border of the card it arrives at.
    fn lane_ends(&mut self) {
        let (r, length, half) = (SOCKET_RADIUS * self.zoom, HEAD_LENGTH * self.zoom, HEAD_WIDTH / 2.0 * self.zoom);
        for end in std::mem::take(&mut self.ends) {
            match end {
                LaneEnd::Ring { at, color } => {
                    let paint = Paint {
                        stroke: Some(Stroke::new(Color::token(color), 1.25)),
                        ..Paint::fill(Color::token("card"))
                    };
                    self.items.push(Item::Circle { cx: round(at.x), cy: round(at.y), r: round(r), paint });
                }
                LaneEnd::Head { tip, way, color } => {
                    let (base, across) = (tip - way * length, Vec2::new(-way.y, way.x) * half);
                    let mut path = PathBuilder::new(Affine::IDENTITY);
                    path.move_to(tip.x, tip.y);
                    path.line_to((base + across).x, (base + across).y);
                    path.line_to((base - across).x, (base - across).y);
                    path.close();
                    let paint = Paint::fill(Color::token(color));
                    self.items.extend(path.finish().map(|path| Item::Path { path, paint }));
                }
            }
        }
    }

    /// The socket to draw a line from: on a pointer, on the side of the hovered card or group nearest
    /// it; on touch, on a side of each selected card or group.
    fn handles_to_draw_from(&mut self) {
        let canvas = self.canvas;
        let idle = matches!(canvas.gesture, None | Some(Gesture::Press { .. })) && canvas.keyboard.is_none();
        if !idle {
            return;
        }
        if canvas.touch {
            let selected = canvas
                .cards
                .iter()
                .filter(|card| card.linkable() && canvas.is_node(card) && canvas.selected.contains(&card.server.id));
            for card in selected {
                self.socket(card, canvas.touch_side(card));
            }
            return;
        }
        let Some(pointer) = canvas.pointer else { return };
        let card = match &canvas.hover {
            Some(Hit::Card(id) | Hit::Handle { card: id }) => canvas.card(id),
            Some(Hit::Group(group) | Hit::GroupSettings(group)) => canvas.group_end(group),
            _ => None,
        };
        let Some(card) = card.filter(|card| card.linkable()) else { return };
        self.socket(card, super::canvas::nearest_side(canvas.end_rect(card), canvas.world_of(pointer)));
    }

    /// A socket to draw a line from, as Blender's nodes have them: on the middle of the card's
    /// `side`, half over it, a ring a little heavier than a line's in the accent, whose hole closes
    /// as it grows while the pointer is on it.
    fn socket(&mut self, card: &Card, side: Side) {
        let at = self.view(super::canvas::handle(self.canvas.end_rect(card), side));
        let filled = card.socket.value.max(0.0);
        let scale = self.canvas.socket_scale();
        let outer = (HANDLE_RADIUS + SOCKET_STROKE / 2.0) * scale * (1.0 + HANDLE_GROW * filled);
        let hole = (outer - SOCKET_STROKE * scale) * (1.0 - filled).max(0.0);
        let (cx, cy) = (round(at.x), round(at.y));
        if hole < 0.1 {
            let r = round(outer);
            self.items.push(Item::Circle { cx, cy, r, paint: Paint::fill(Color::token("primary")) });
            return;
        }
        let stroke = Stroke::new(Color::token("primary"), outer - hole);
        let paint = Paint { stroke: Some(stroke), ..Paint::fill(Color::token("card")) };
        self.items.push(Item::Circle { cx, cy, r: round((outer + hole) / 2.0), paint });
    }

    /// While a line snaps to a card, its two ways beside the line's end, the one it links
    /// selected: "One way" on the card's body or its pill, "Both ways" on that pill.
    fn drop_pills(&mut self) {
        let canvas = self.canvas;
        let Some(Gesture::Connect { target: Some(Target { both, pills, .. }), .. }) = &canvas.gesture else {
            return;
        };
        let shadow = Shadow {
            color: Color::token("shadow"),
            opacity: round(opacity(canvas.dark, "shadow-stronger")),
            y: round(2.0 * self.zoom),
            blur: round(8.0 * self.zoom),
        };
        let ways = [(pills.one_way, ONE_WAY_ICON, ONE_WAY, !both), (pills.both_ways, BOTH_WAYS_ICON, BOTH_WAYS, *both)];
        for (pill, icon, words, selected) in ways {
            let pill = view_rect(self, pill);
            let (fill, stroke, color) = match selected {
                true => ("primary", "primary", "primary-foreground"),
                false => ("popover", "border-popover", "foreground"),
            };
            let paint = Paint {
                stroke: Some(Stroke::new(Color::token(stroke), 1.0)),
                shadow: Some(shadow.clone()),
                ..Paint::fill(Color::token(fill))
            };
            self.items.push(rounded(pill, pill.height() / 2.0, paint));
            self.label(icon, words, pill.center(), PILL_SIZE * self.zoom, color, Some(pill.width()));
        }
    }

    /// A Lucide icon and words after it, `size` tall, centred together on `center`.
    fn label(&mut self, icon: &str, words: &str, center: Point, size: f64, color: &'static str, room: Option<f64>) {
        let gap = LABEL_ICON_GAP * self.zoom;
        let width = size + gap + super::text::width(words, size, true);
        let left = center.x - width / 2.0;
        if let Some(glyph) = icons::glyph(icon) {
            self.items.push(Item::Icon {
                glyph: glyph.glyph,
                x: round(left + size / 2.0),
                y: round(center.y),
                size: round(size),
                color: Color::token(color),
                opacity: 1.0,
            });
        }
        let room = room.map(|room| room - size - gap);
        let baseline = center.y + size * 0.36;
        self.items.push(text(
            words.to_owned(),
            left + size + gap,
            baseline,
            size,
            Weight::Semibold,
            color,
            Anchor::Start,
            room,
        ));
    }

    fn marquee(&mut self) {
        let Some(Gesture::Marquee { start, current, .. }) = &self.canvas.gesture else { return };
        let rect = Rect::from_points(self.view(*start), self.view(*current));
        let paint = Paint {
            stroke: Some(Stroke::new(Color::token("primary"), 1.0)),
            ..Paint::fill(Color::Wash("primary".into()))
        };
        self.items.push(rounded(rect, 2.0, paint));
    }

    fn trail(&mut self) {
        let (points, opacity) = match (&self.canvas.gesture, &self.canvas.trail) {
            (Some(Gesture::Cut { trail, .. }), _) => (trail, 1.0),
            (_, Some((trail, start))) => (trail, 1.0 - (self.time - start) / TRAIL_FADE),
            _ => return,
        };
        let [first, rest @ ..] = points.as_slice() else { return };
        if rest.is_empty() {
            return;
        }
        let stroke = Stroke::new(Color::token("destructive"), 2.0).round();
        let paint = Paint { opacity: round(opacity.clamp(0.0, 1.0)), ..Paint::stroke(stroke) };
        self.path(
            |path| {
                path.move_to(first.x, first.y);
                rest.iter().for_each(|p| path.line_to(p.x, p.y));
            },
            paint,
        );
    }
}

fn view_rect(painter: &Painter, rect: Rect) -> Rect {
    Rect::from_points(painter.view(rect.origin()), painter.view(Point::new(rect.x1, rect.y1)))
}

fn rounded(rect: Rect, radius: f64, paint: Paint) -> Item {
    let r = round(radius.min(rect.width() / 2.0).min(rect.height() / 2.0));
    Item::Rect {
        x: round(rect.x0),
        y: round(rect.y0),
        width: round(rect.width()),
        height: round(rect.height()),
        rx: r,
        ry: r,
        paint,
    }
}

#[allow(clippy::too_many_arguments)]
fn text(
    text: String,
    x: f64,
    y: f64,
    size: f64,
    weight: Weight,
    color: &'static str,
    anchor: Anchor,
    max_width: Option<f64>,
) -> Item {
    Item::Text(Text {
        text,
        x: round(x),
        y: round(y),
        anchor,
        font: Font::Ui { size: round(size), weight },
        color: Color::token(color),
        opacity: 1.0,
        max_width: max_width.map(round),
        dots: None,
    })
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// SVG path data in a square of 24, drawn into `place`.
fn svg_path(data: &str, place: Rect) -> Option<crate::render::openui::canvas::Path> {
    let path = kurbo::BezPath::from_svg(data).ok()?;
    let mut builder =
        PathBuilder::new(Affine::translate(place.origin().to_vec2()) * Affine::scale(place.height() / LOGO_BOX));
    for element in path.elements() {
        match *element {
            kurbo::PathEl::MoveTo(p) => builder.move_to(p.x, p.y),
            kurbo::PathEl::LineTo(p) => builder.line_to(p.x, p.y),
            kurbo::PathEl::QuadTo(c, p) => builder.quad_to(c.x, c.y, p.x, p.y),
            kurbo::PathEl::CurveTo(c1, c2, p) => builder.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y),
            kurbo::PathEl::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

/// An opacity token of `packages/theme/tokens.json` in the appearance.
fn opacity(dark: bool, name: &str) -> f64 {
    static OPACITIES: OnceLock<[HashMap<String, f64>; 2]> = OnceLock::new();
    let tables = OPACITIES.get_or_init(|| {
        let tokens: Value =
            serde_json::from_str(include_str!("../../../../packages/theme/tokens.json")).unwrap_or_default();
        let table = |appearance: &str| -> HashMap<String, f64> {
            tokens["opacity"][appearance]
                .as_object()
                .map(|table| table.iter().filter_map(|(name, value)| Some((name.clone(), value.as_f64()?))).collect())
                .unwrap_or_default()
        };
        [table("light"), table("dark")]
    });
    tables[usize::from(dark)].get(name).copied().unwrap_or(1.0)
}
