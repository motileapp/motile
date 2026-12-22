//! The links canvas's state and every gesture on it: the cards and links, the camera, what the
//! pointer does, the animations under way and the history to undo.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use kurbo::{Affine, Point, Rect, RoundedRect, Shape, Vec2};
use motile_protocol::auth_api::{self, ServerLink};
use motile_protocol::wire::ServerMap;
use serde::Deserialize;

use super::arrange;
use super::frame::{
    Action, Changes, Choice, Command, Cursor, Direction, EditGroup, Element, Frame, GroupMember, Haptic, Hint, LinkBar,
    Menu, MenuItem, PairRow, Selection, TipView, Toast, Tool, Toolbar, ToolbarItem,
};
use super::geometry::{self, Route, Side};
use super::route;
use super::router;
use super::spring::{self, Spring, Spring2};
use super::text;
use crate::server_groups::{self, GROUP_ICON, ServerGroup};

/// A link one way, from a server to another, by their ids (keys).
pub type Dir = (String, String);

#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct Server {
    pub id: String,
    pub name: String,
    /// `macos`, `linux`, `windows`.
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub online: bool,
    /// It is sometimes on, so it is off rather than offline while it is away.
    #[serde(default)]
    pub off: bool,
    /// Its protocol links servers.
    #[serde(default = "yes")]
    pub capable: bool,
    /// Its agents working now.
    #[serde(default)]
    pub agents: u32,
    /// Since when it has been offline, in seconds since 1970.
    #[serde(default)]
    pub offline_since: Option<f64>,
    /// Its system and version, "macOS 27.2".
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub cores: Option<u32>,
    /// Its memory, in bytes.
    #[serde(default)]
    pub memory: Option<u64>,
    /// The icon it is shown with, one of `SERVER_ICONS`.
    #[serde(default = "server_icon")]
    pub icon: String,
}

fn server_icon() -> String {
    motile_protocol::auth_api::DEFAULT_SERVER_ICON.to_string()
}

fn yes() -> bool {
    true
}

/// What the agents of `from` do on `to` now.
#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct Activity {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub agents: u32,
    #[serde(default)]
    pub calls: u32,
    #[serde(default)]
    pub last_used_at: Option<f64>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct Modifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub ctrl: bool,
    /// The system's command key: ⌘ on the Mac, Ctrl elsewhere.
    #[serde(default)]
    pub cmd: bool,
}

/// The view's edges the client's own controls cover, which fitting keeps the cards clear of.
#[derive(Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct Insets {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub left: f64,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
    Hover,
    Exit,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Primary,
    Secondary,
    /// The wheel pressed, which pans from anywhere.
    Middle,
}

const HISTORY: usize = 100;
pub const ZOOM_MIN: f64 = arrange::READABLE;
pub const ZOOM_MAX: f64 = 2.0;
const ZOOM_STEP: f64 = 1.25;
/// Fitting never zooms in further, and zooms out past `ZOOM_MIN` as far as this when every card
/// needs it; zooming by hand then goes as far.
const FIT_MAX: f64 = 1.0;
const FIT_MIN: f64 = 0.02;
/// The size of the bar over a selected link, which the client centres on its point.
const LINK_BAR: Vec2 = Vec2::new(330.0, 36.0);
/// Between the bar and the link, the cards and the view's free edges.
const LINK_BAR_CLEARANCE: f64 = 10.0;
/// How close, in view points, a line comes to a card to snap to it.
pub const SNAP: f64 = 32.0;
/// Half a link's hit area, in view points.
const LINK_REACH: f64 = 6.0;
/// How near a line's end handle the pointer takes it, in view points.
const END_REACH: f64 = 8.0;
const END_REACH_TOUCH: f64 = 16.0;
/// How far along a line from its socket its end handle sits, in world points.
pub const END_HANDLE: f64 = 18.0;
/// A lane's socket's radius in world points: a dot where it leaves a card, a ring where it arrives.
pub const SOCKET_RADIUS: f64 = 3.0;
/// How far either lane of a two-way pair runs from the pair's middle, in world points.
pub const LANE: f64 = 4.5;
/// How far a line's sockets and heads reach beside its route, in world points.
const LINE_REACH: f64 = 4.0;
/// How many times the links are routed again with bends where a straight run planned for them
/// couldn't stay straight once the ends were spread along their sides.
const LEVEL_RETRIES: usize = 3;
/// The bends of a two-way pair's middle, so that its inner lane still bends round.
const PAIR_BEND: f64 = 10.0;
/// The radius of the socket a line is drawn from, in view points at 100%, and how much it grows filled.
pub const HANDLE_RADIUS: f64 = 6.0;
pub const HANDLE_GROW: f64 = 0.2;
/// How near a handle or a socket the pointer takes it, in view points: a 44 point target on touch.
const HANDLE_REACH: f64 = 18.0;
const HANDLE_REACH_TOUCH: f64 = 22.0;
/// How far over its card a socket reaches, so that the card's middle stays the card's.
const HANDLE_REACH_OVER: f64 = 8.0;
/// The two ways a snapped line offers beside the card: their words and Lucide icons, the pills'
/// size, padding, height and gap, and how far they keep from the card and the line, in world points.
pub const ONE_WAY: &str = "One way";
pub const ONE_WAY_ICON: &str = "arrow-right";
pub const BOTH_WAYS: &str = "Both ways";
pub const BOTH_WAYS_ICON: &str = "arrow-right-left";
const PILL_GAP: f64 = 6.0;
pub const LABEL_ICON_GAP: f64 = 6.0;
pub const PILL_SIZE: f64 = 12.0;
pub const PILL_HEIGHT: f64 = 28.0;
const PILL_PADDING: f64 = 12.0;
const ZONE_AWAY: f64 = 14.0;
/// How far above a fingertip the pills stay while a line is drawn by touch, and how far below each
/// it still takes the finger, in view points.
const FINGER: f64 = 48.0;
const PILL_REACH: f64 = 32.0;

/// A tip's text size, padding and height as the clients draw it, and how far from the pointer it
/// starts, in view points.
const TIP_SIZE: f64 = 12.0;
const TIP_PADDING: f64 = 8.0;
pub const TIP_HEIGHT: f64 = 26.0;
const TIP_AWAY: Vec2 = Vec2::new(12.0, 16.0);

const SLOP: f64 = 3.0;
const SLOP_TOUCH: f64 = 8.0;
const LONG_PRESS: f64 = 0.5;
/// A card grows this much while a line snaps to it.
pub const SNAP_GROW: f64 = 0.03;
pub const DRAW_IN: f64 = 0.35;
pub const FADE: f64 = 0.2;
pub const RETRACT: f64 = 0.25;
/// How far inside its card a line let go starts, past its rounded end.
const RETRACT_INSIDE: f64 = 4.0;
const STAGGER: f64 = 0.08;
pub const TRAIL_FADE: f64 = 0.25;
const TOAST_SECONDS: f64 = 5.0;
/// A group's frame: how far it reaches past its cards' sides, as far as its cards are apart, half a
/// square of the grid; its header with its name, its links and its settings button above them;
/// and its corners, concentric with its cards'. With a member's height, they keep
/// the frame's edges on the grid's dots.
pub const GROUP_PAD: f64 = GRID / 2.0;
const MEMBER_GAP: f64 = GROUP_PAD;
pub const GROUP_HEAD: f64 = 3.0 * GRID;
pub const GROUP_FOOT: f64 = GROUP_PAD;
pub const GROUP_RADIUS: f64 = geometry::CARD_RADIUS + GROUP_PAD;
pub const GROUP_BUTTON: f64 = 32.0;
/// How far the header's settings button is from the frame's top and right edges, close in its
/// corner.
pub const GROUP_INSET: f64 = 6.0;
/// The hint over the cards: how far down the view it reaches with the gap under it, its text's
/// size, the padding either side of the text and the gap kept beside it.
const HINT_ROOM: f64 = 44.0;
const HINT_SIZE: f64 = 12.0;
const HINT_PADDING: f64 = 10.0;
const HINT_GAP: f64 = 12.0;
/// A grouped card's height: its group shows its links, so it has no row of them.
pub const MEMBER_HEIGHT: f64 = geometry::CARD_HEIGHT - GRID;
/// What a group's frame goes by where lines are drawn to it, before the group's id.
const GROUP_NODE: &str = "group:";

/// How far above its cards, `cards_height` tall, a group's frame starts: half a square more when
/// that keeps the frame's bottom on the grid's dots.
pub fn group_head(cards_height: f64) -> f64 {
    let over = (GROUP_HEAD + cards_height + GROUP_FOOT).rem_euclid(GRID);
    GROUP_HEAD + if (over - GRID / 2.0).abs() < 0.5 { GRID / 2.0 } else { 0.0 }
}

/// A group's frame around its members' `cards`, its header above them.
fn framed(cards: Rect) -> Rect {
    Rect::new(cards.x0 - GROUP_PAD, cards.y0 - group_head(cards.height()), cards.x1 + GROUP_PAD, cards.y1 + GROUP_FOOT)
}
/// The ghost arc's loop: drawing in, holding, fading.
pub const GHOST_LOOP: f64 = 2.6;
pub const PULSE: f64 = 1.6;

pub struct Card {
    pub server: Server,
    /// Its centre in the world.
    pub at: Spring2,
    /// Lifted under the pointer, 0 to 1.
    pub lift: Spring,
    /// Ringed as a line snaps to it, 0 to 1.
    pub ring: Spring,
    /// Its socket filled under the pointer, 0 to 1.
    pub socket: Spring,
    pub grouped: bool,
}

impl Card {
    pub fn height(&self) -> f64 {
        if self.grouped { MEMBER_HEIGHT } else { geometry::CARD_HEIGHT }
    }

    /// A grouped card keeps its size: its group grows in its place.
    pub fn grow(&self) -> f64 {
        if self.grouped { 1.0 } else { 1.0 + SNAP_GROW * self.ring.value }
    }

    pub fn shape(&self, outset: f64) -> RoundedRect {
        geometry::card(self.at.value(), self.height(), self.grow(), outset)
    }

    pub fn linkable(&self) -> bool {
        self.server.capable
    }
}

/// The middle of `rect`'s `side`, where the socket to draw a line from sits.
pub fn handle(rect: Rect, side: Side) -> Point {
    route::middle(rect, side)
}

/// The side of `rect` nearest `p`.
pub fn nearest_side(rect: Rect, p: Point) -> Side {
    let distance = |side: Side| match side {
        Side::Left => (p.x - rect.x0).abs(),
        Side::Right => (p.x - rect.x1).abs(),
        Side::Top => (p.y - rect.y0).abs(),
        Side::Bottom => (p.y - rect.y1).abs(),
    };
    Side::ALL.into_iter().min_by(|a, b| distance(*a).total_cmp(&distance(*b))).unwrap_or(Side::Right)
}

/// A linked pair's middle route, from `a`'s side to `b`'s, `a` before `b` by id. Either may be a
/// group's frame (`GROUP_NODE`).
#[derive(Clone)]
pub struct Wire {
    pub a: String,
    pub b: String,
    pub route: Route,
}

/// The spacing of the canvas's dots, in world points.
pub const GRID: f64 = 20.0;
/// Where the dots start, so that a card whose middle is on the grid has its edges on dots.
pub const GRID_ORIGIN: Vec2 = Vec2::new((geometry::CARD_WIDTH / 2.0) % GRID, (geometry::CARD_HEIGHT / 2.0) % GRID);

/// Where a card whose middle is near `at` lies on the grid: its middle on a multiple of `GRID`, and so
/// its edges on the dots.
pub fn on_grid(at: Point) -> Point {
    let snap = |v: f64| (v / GRID).round() * GRID;
    Point::new(snap(at.x), snap(at.y))
}

/// Where arranging puts the canvas's cards: each group as one block, its members in a column one
/// square of the grid apart, linked ones side by side, the offline and unlinked last.
fn canvas_layout(canvas: &Canvas) -> Vec<Point> {
    let mut blocks: Vec<Vec<usize>> =
        canvas.groups.iter().map(|group| group.members.iter().map(|id| canvas.index(id)).collect()).collect();
    blocks.extend((0..canvas.cards.len()).filter(|k| !canvas.cards[*k].grouped).map(|k| vec![k]));
    let block_of: BTreeMap<usize, usize> =
        blocks.iter().enumerate().flat_map(|(block, cards)| cards.iter().map(move |card| (*card, block))).collect();
    let links: BTreeSet<(usize, usize)> = canvas
        .links
        .iter()
        .filter_map(|(from, to)| Some((*block_of.get(&canvas.index(from))?, *block_of.get(&canvas.index(to))?)))
        .filter(|(a, b)| a != b)
        .collect();
    let links: Vec<(usize, usize)> = links.into_iter().collect();
    let last: Vec<bool> = blocks
        .iter()
        .map(|cards| cards.iter().all(|k| !canvas.cards[*k].server.online || !canvas.cards[*k].linkable()))
        .collect();
    let height = |cards: &[usize]| match cards {
        [_] => geometry::CARD_HEIGHT,
        _ => {
            let stack = cards.len() as f64 * (MEMBER_HEIGHT + MEMBER_GAP) - MEMBER_GAP;
            stack + group_head(stack) + GROUP_FOOT
        }
    };
    let tallest = blocks.iter().map(|cards| height(cards)).fold(canvas.tallest(), f64::max);
    let points = arrange::arrange(blocks.len(), &links, canvas.room(), &last, tallest);
    let mut placed = vec![Point::ORIGIN; canvas.cards.len()];
    for (cards, at) in blocks.iter().zip(points) {
        let stack = cards.len() as f64 * (MEMBER_HEIGHT + MEMBER_GAP) - MEMBER_GAP;
        let top = at.y - height(cards) / 2.0 + if cards.len() > 1 { group_head(stack) } else { 0.0 };
        for (k, card) in cards.iter().enumerate() {
            let middle = top + k as f64 * (MEMBER_HEIGHT + MEMBER_GAP) + canvas.cards[*card].height() / 2.0;
            placed[*card] = Point::new(at.x, middle);
        }
    }
    placed
}

/// One end of a pair on a card's side: where its other card lies along the side, the pair and which
/// of its ends.
type Port = (f64, usize, usize);

/// Where the ends in `list`, in order, go along `side` of `card`, each reaching `widths` (by pair)
/// either side with its lanes: a group centred on the side's middle, their outer lanes `PORT_GAP`
/// apart, closer when the side is too short; and whether it was long enough.
fn group(card: Rect, side: Side, list: &[Port], widths: &[f64]) -> (Vec<f64>, bool) {
    let count = list.len();
    let width = |k: usize| widths[list[k].1];
    let (low, high) = route::span(card, side);
    let (first, last) = (low + width(0), high - width(count - 1));
    let room = (last - first).max(0.0);
    let mut gaps: Vec<f64> = (1..count).map(|k| route::PORT_GAP + width(k - 1) + width(k)).collect();
    let needed: f64 = gaps.iter().sum();
    if needed > room {
        gaps.iter_mut().for_each(|gap| *gap *= room / needed);
    }
    let spread: f64 = gaps.iter().sum();
    let middle = (low + high) / 2.0 + (width(0) - width(count - 1)) / 2.0;
    let mut at = vec![middle - spread / 2.0; count];
    for k in 1..count {
        at[k] = at[k - 1] + gaps[k - 1];
    }
    (at, needed <= room + 1e-6)
}

/// One way of a link as drawn: a lane of its pair's route, from `from` to `to`, on the right of the
/// way it goes when the pair links both ways. A link every member of a group shares is one line to
/// the group's frame, which goes by the link of its first member.
pub struct Line {
    pub from: String,
    pub to: String,
    pub route: Route,
}

impl Line {
    pub fn dir(&self) -> Dir {
        (self.from.clone(), self.to.clone())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    /// A card's handle to draw a line from, or a socket of its lanes.
    Handle {
        card: String,
    },
    /// The handle near the input (or output) end of the line `dir`.
    End {
        dir: Dir,
        input: bool,
    },
    Card(String),
    /// A line, one way.
    Link(Dir),
    /// A group's frame, by the group's id.
    Group(String),
    /// The settings button in a group's header.
    GroupSettings(String),
    Background,
}

/// Where a snapped line's two pills go, in world points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DropPills {
    pub one_way: Rect,
    pub both_ways: Rect,
}

/// Where a line being drawn snaps: a card's body or its "One way" pill, which link the sources to
/// it alone, or its "Both ways" pill. The pills stay where they were placed as the line snapped.
#[derive(Clone, PartialEq, Debug)]
pub struct Target {
    pub card: String,
    pub both: bool,
    pub pills: DropPills,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Pressed {
    Card(String),
    Link(Dir),
    Group(String),
    GroupSettings(String),
    Background,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Snapshot {
    links: BTreeSet<Dir>,
    groups: Vec<ServerGroup>,
    positions: BTreeMap<String, Point>,
}

pub enum Gesture {
    /// Down, not yet moved past the slop.
    Press {
        pressed: Pressed,
        start: Point,
        at: f64,
        touch: bool,
        shift: bool,
    },
    Pan {
        last: Point,
    },
    Drag {
        ids: Vec<String>,
        grabs: Vec<Vec2>,
        before: Snapshot,
        moved: bool,
    },
    Marquee {
        start: Point,
        current: Point,
        base: BTreeSet<String>,
    },
    /// Lines from every source follow `end` to the pointer, or to `target` once they snap.
    Connect {
        sources: Vec<String>,
        pointer: Point,
        end: Spring2,
        target: Option<Target>,
        touch: bool,
    },
    /// The `input` end (or output end) of the line `dir` follows the pointer.
    Reconnect {
        dir: Dir,
        input: bool,
        start: Point,
        moved: bool,
        pointer: Point,
        end: Spring2,
        target: Option<String>,
    },
    Cut {
        trail: Vec<Point>,
        lit: BTreeSet<Dir>,
        start: Point,
        moved: bool,
        menu: bool,
    },
    /// A long press opened a menu: the rest of the touch does nothing.
    Spent,
}

/// A new line drawing itself in from its output.
pub struct DrawIn {
    pub dir: Dir,
    pub start: f64,
}

pub struct Fade {
    pub route: Route,
    pub start: f64,
}

/// The lines let go away from a card, which draw back into it along their routes.
pub struct Retract {
    pub routes: Vec<Route>,
    pub start: f64,
}

pub struct KeyLink {
    pub from: String,
    pub to: Option<String>,
}

/// What one answer carries once.
#[derive(Default)]
struct Out {
    haptic: Option<Haptic>,
    menu: Option<Menu>,
    open_server: Option<String>,
    edit_group: Option<EditGroup>,
    links: bool,
    map: bool,
    groups: bool,
    handled: bool,
}

pub struct Open {
    pub size: Vec2,
    pub scale: f64,
    pub dark: bool,
    pub touch: bool,
    pub insets: Insets,
    pub servers: Vec<Server>,
    pub links: Vec<ServerLink>,
    pub groups: Vec<ServerGroup>,
    pub map: Option<ServerMap>,
    pub activity: Vec<Activity>,
    pub reduce_motion: bool,
    pub time: f64,
    pub now: f64,
}

pub struct Canvas {
    pub size: Vec2,
    pub scale: f64,
    pub dark: bool,
    pub touch: bool,
    pub insets: Insets,
    pub cards: Vec<Card>,
    pub links: BTreeSet<Dir>,
    /// The groups of the servers on the canvas, each of two of them or more.
    pub groups: Vec<ServerGroup>,
    pub activity: Vec<Activity>,
    map_changed_at: f64,
    /// Where the world's origin is in the view.
    pub pan: Spring2,
    pub zoom: Spring,
    /// Fits again when the view changes size, until the user moves the camera.
    fitted: bool,
    pub selected: BTreeSet<String>,
    /// The selected line, one way.
    pub selected_link: Option<Dir>,
    pub focus: Option<String>,
    pub keyboard: Option<KeyLink>,
    pub hover: Option<Hit>,
    pub pointer: Option<Point>,
    pub gesture: Option<Gesture>,
    pub tool: Tool,
    space: bool,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pub draws: Vec<DrawIn>,
    pub fades: Vec<Fade>,
    /// The dots along the lines stand still.
    pub reduce_motion: bool,
    /// The last routes, kept while the cards and the links stay as they were.
    routed: RefCell<Option<(String, Vec<Wire>)>>,
    pub retract: Option<Retract>,
    pub trail: Option<(Vec<Point>, f64)>,
    toast: Option<(Toast, f64)>,
    toasts: u64,
    out: Out,
    pub time: f64,
    pub now: f64,
}

/// The pair's key: its two ends in order.
pub fn pair(a: &str, b: &str) -> Dir {
    if a <= b { (a.to_owned(), b.to_owned()) } else { (b.to_owned(), a.to_owned()) }
}

impl Canvas {
    pub fn new(open: Open) -> Canvas {
        let mut canvas = Canvas {
            size: open.size,
            scale: open.scale,
            dark: open.dark,
            touch: open.touch,
            insets: open.insets,
            cards: Vec::new(),
            links: BTreeSet::new(),
            groups: Vec::new(),
            activity: open.activity,
            map_changed_at: open.map.as_ref().map_or(0.0, |map| map.changed_at),
            pan: Spring2::new(Point::new(open.size.x / 2.0, open.size.y / 2.0), spring::PLACE),
            zoom: Spring::new(1.0, spring::ZOOM),
            fitted: true,
            selected: BTreeSet::new(),
            selected_link: None,
            focus: None,
            keyboard: None,
            hover: None,
            pointer: None,
            gesture: None,
            tool: Tool::Pointer,
            space: false,
            undo: Vec::new(),
            redo: Vec::new(),
            draws: Vec::new(),
            reduce_motion: open.reduce_motion,
            routed: RefCell::new(None),
            fades: Vec::new(),
            retract: None,
            trail: None,
            toast: None,
            toasts: 0,
            out: Out::default(),
            time: open.time,
            now: open.now,
        };
        let placed = open
            .map
            .as_ref()
            .is_some_and(|map| open.servers.iter().any(|server| map.positions.contains_key(&server.id)));
        canvas.set_servers(open.servers, open.map.as_ref());
        canvas.links = canvas.known(open.links);
        canvas.set_groups(open.groups);
        if !placed {
            let points = canvas_layout(&canvas);
            for (card, point) in canvas.cards.iter_mut().zip(points) {
                card.at.set(point);
            }
        }
        canvas.align(&canvas.ids(), true);
        canvas.open_camera();
        canvas
    }

    /// The camera starts a little further out and springs to fit the cards.
    fn open_camera(&mut self) {
        let (pan, zoom) = self.fitting();
        let area = self.area();
        let start = zoom * 0.9;
        let world_middle = (area.center().to_vec2() - pan) / zoom;
        self.zoom.set(start);
        self.pan.set(area.center() - world_middle * start);
        self.zoom.to(zoom);
        self.pan.to(pan.to_point());
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|card| card.server.id == id)
    }

    fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|card| card.server.id == id)
    }

    fn index(&self, id: &str) -> usize {
        self.cards.iter().position(|card| card.server.id == id).unwrap_or(usize::MAX)
    }

    pub fn name(&self, id: &str) -> String {
        self.card(id).map_or_else(|| id.to_owned(), |card| card.server.name.clone())
    }

    /// What a toast calls `id` on a link with `other`: its group, which shares the link, unless
    /// both are in it.
    fn side(&self, id: &str, other: &str) -> String {
        match self.group_of(id) {
            Some(group) if !group.members.iter().any(|member| member == other) => self.group_label(group),
            _ => self.name(id),
        }
    }

    fn linkable(&self, id: &str) -> bool {
        self.card(id).is_some_and(Card::linkable)
    }

    /// The links between servers on the canvas, the others dropped.
    fn known(&self, links: Vec<ServerLink>) -> BTreeSet<Dir> {
        links
            .into_iter()
            .filter(|link| link.from != link.to && self.card(&link.from).is_some() && self.card(&link.to).is_some())
            .map(|link| (link.from, link.to))
            .collect()
    }

    fn known_groups(&self, groups: Vec<ServerGroup>) -> Vec<ServerGroup> {
        server_groups::kept(groups, |id| self.card(id).is_some())
    }

    fn set_groups(&mut self, groups: Vec<ServerGroup>) {
        self.groups = self.known_groups(groups);
        let grouped: BTreeSet<String> = self.groups.iter().flat_map(|group| group.members.clone()).collect();
        for card in &mut self.cards {
            card.grouped = grouped.contains(&card.server.id);
        }
    }

    pub fn group_of(&self, id: &str) -> Option<&ServerGroup> {
        server_groups::group_of(&self.groups, id)
    }

    fn group(&self, id: &str) -> Option<&ServerGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn group_label(&self, group: &ServerGroup) -> String {
        server_groups::label(group, |id| self.name(id))
    }

    /// The frame drawn around a group's cards, grown as a line snaps to it.
    pub fn group_rect(&self, group: &ServerGroup) -> Option<Rect> {
        let frame = framed(self.group_cards(group)?);
        let grow = 1.0 + SNAP_GROW * self.group_ring(group);
        Some(Rect::from_center_size(frame.center(), frame.size() * grow))
    }

    /// How far `group` is ringed as a line snaps to it, 0 to 1.
    pub fn group_ring(&self, group: &ServerGroup) -> f64 {
        self.members_most(group, |card| card.ring.value)
    }

    /// How far `group` is lifted under the pointer, 0 to 1.
    pub fn group_lift(&self, group: &ServerGroup) -> f64 {
        self.members_most(group, |card| card.lift.value)
    }

    fn members_most(&self, group: &ServerGroup, value: impl Fn(&Card) -> f64) -> f64 {
        group.members.iter().filter_map(|id| self.card(id)).map(value).fold(0.0, f64::max)
    }

    /// Where `group`'s cards lie together, at their resting size.
    pub fn group_cards(&self, group: &ServerGroup) -> Option<Rect> {
        group
            .members
            .iter()
            .filter_map(|id| self.card(id))
            .map(|card| Rect::from_center_size(card.at.value(), (geometry::CARD_WIDTH, card.height())))
            .reduce(|a, b| a.union(b))
    }

    /// Where a line to or from `card` ends: its group's frame when it is in one.
    pub fn end_rect(&self, card: &Card) -> Rect {
        let frame = self.group_of(&card.server.id).and_then(|group| self.group_rect(group));
        frame.unwrap_or_else(|| card.shape(0.0).rect())
    }

    /// The member a group's socket and the lines drawn from it go by: its first that can link.
    pub fn group_end(&self, group: &str) -> Option<&Card> {
        self.group(group)?.members.iter().filter_map(|id| self.card(id)).find(|card| card.linkable())
    }

    /// Whether `card` is a server of its own on the canvas or the member its group goes by.
    pub fn is_node(&self, card: &Card) -> bool {
        let id = &card.server.id;
        self.group_of(id).is_none_or(|group| self.group_end(&group.id).is_some_and(|end| end.server.id == *id))
    }

    /// Whether `id` is `other` or in its group.
    fn alongside(&self, id: &str, other: &str) -> bool {
        id == other || self.group_of(other).is_some_and(|group| group.members.iter().any(|member| member == id))
    }

    /// A card's shape, or a group's frame for a `GROUP_NODE`.
    fn node_rect(&self, node: &str) -> Option<Rect> {
        match node.strip_prefix(GROUP_NODE) {
            Some(id) => self.group_rect(self.group(id)?),
            None => self.card(node).map(|card| card.shape(0.0).rect()),
        }
    }

    /// Where `node` is among the router's boxes: the cards, then the groups' frames.
    fn node_index(&self, node: &str) -> usize {
        match node.strip_prefix(GROUP_NODE) {
            Some(id) => {
                self.groups.iter().position(|group| group.id == id).map_or(usize::MAX, |k| self.cards.len() + k)
            }
            None => self.index(node),
        }
    }

    fn node_members(&self, node: &str) -> Vec<String> {
        match node.strip_prefix(GROUP_NODE).and_then(|id| self.group(id)) {
            Some(group) => group.members.clone(),
            None => vec![node.to_owned()],
        }
    }

    fn node_name(&self, node: &str) -> String {
        match node.strip_prefix(GROUP_NODE).and_then(|id| self.group(id)) {
            Some(group) => self.group_label(group),
            None => self.name(node),
        }
    }

    /// What the link `dir` is drawn between: an end's group's frame in place of its card, when
    /// every member of the group has the link and the other end is outside the group.
    fn ends(&self, (from, to): &Dir) -> Dir {
        let outside =
            |id: &str, other: &str| self.group_of(id).filter(|group| !group.members.iter().any(|m| m == other));
        let to_group = outside(to, from).filter(|group| group.members.iter().all(|member| self.has(from, member)));
        let tos = to_group.map_or_else(|| vec![to.clone()], |group| group.members.clone());
        let from_group = outside(from, to)
            .filter(|group| group.members.iter().all(|member| tos.iter().all(|to| self.has(member, to))));
        let node = |group: Option<&ServerGroup>, id: &String| group.map_or_else(|| id.clone(), Self::group_node);
        (node(from_group, from), node(to_group, to))
    }

    /// The links as drawn, by `ends`; none inside a group.
    fn drawn(&self) -> BTreeSet<Dir> {
        let outside = self.links.iter().filter(|dir| !server_groups::within(&self.groups, dir));
        outside.map(|dir| self.ends(dir)).collect()
    }

    /// How many lines leave `node` and how many arrive at it: what it controls and what controls it.
    pub fn link_counts(&self, node: &str) -> (usize, usize) {
        let drawn = self.drawn();
        (drawn.iter().filter(|(from, _)| from == node).count(), drawn.iter().filter(|(_, to)| to == node).count())
    }

    pub fn group_node(group: &ServerGroup) -> String {
        format!("{GROUP_NODE}{}", group.id)
    }

    /// The link whose line stands for `dir`: the first member's of a group it is drawn to.
    pub fn line_of(&self, dir: &Dir) -> Dir {
        let (from, to) = self.ends(dir);
        (self.stand_in(&from), self.stand_in(&to))
    }

    fn stand_in(&self, node: &str) -> String {
        self.node_members(node).swap_remove(0)
    }

    /// The links the line of `dir` stands for.
    fn ways(&self, dir: &Dir) -> Vec<Dir> {
        let (from, to) = self.ends(dir);
        let tos = self.node_members(&to);
        let ways =
            self.node_members(&from).into_iter().flat_map(|from| tos.iter().map(move |to| (from.clone(), to.clone())));
        ways.filter(|(from, to)| self.has(from, to)).collect()
    }

    /// The names of what the line of `dir` joins.
    fn line_names(&self, dir: &Dir) -> (String, String) {
        let (from, to) = self.ends(dir);
        (self.node_name(&from), self.node_name(&to))
    }

    /// The group whose frame, outside its cards, is at `world`: the smallest of those there.
    /// The settings button at the right of `group`'s header, in world points.
    pub fn group_settings(&self, group: &ServerGroup) -> Option<Rect> {
        let frame = self.group_rect(group)?;
        let (right, top) = (frame.x1 - GROUP_INSET, frame.y0 + GROUP_INSET);
        Some(Rect::new(right - GROUP_BUTTON, top, right, top + GROUP_BUTTON))
    }

    fn group_at(&self, world: Point) -> Option<String> {
        self.groups
            .iter()
            .filter_map(|group| Some((self.group_rect(group)?, group)))
            .filter(|(rect, _)| rect.contains(world))
            .min_by(|(a, _), (b, _)| a.area().total_cmp(&b.area()))
            .map(|(_, group)| group.id.clone())
    }

    /// The servers in their order, kept where they were, placed from `map`, or beside the others.
    pub fn set_servers(&mut self, servers: Vec<Server>, map: Option<&ServerMap>) {
        let mut old: BTreeMap<String, Card> =
            std::mem::take(&mut self.cards).into_iter().map(|card| (card.server.id.clone(), card)).collect();
        let fresh = old.is_empty();
        let positions = map.map(|map| &map.positions);
        let mut unplaced = Vec::new();
        for server in servers {
            let id = server.id.clone();
            let card = match old.remove(&id) {
                Some(mut card) => {
                    card.server = server;
                    card
                }
                None => {
                    let at = positions.and_then(|positions| positions.get(&id)).map(|[x, y]| Point::new(*x, *y));
                    if at.is_none() {
                        unplaced.push(id.clone());
                    }
                    Card {
                        server,
                        at: Spring2::new(at.unwrap_or_default(), spring::PLACE),
                        lift: Spring::new(0.0, spring::LIGHT),
                        ring: Spring::new(0.0, spring::LIGHT),
                        socket: Spring::new(0.0, spring::LIGHT),
                        grouped: false,
                    }
                }
            };
            self.cards.push(card);
        }
        if fresh && unplaced.len() == self.cards.len() {
            let points = canvas_layout(self);
            for (card, point) in self.cards.iter_mut().zip(points) {
                card.at.set(on_grid(point));
            }
            return;
        }
        for (k, id) in unplaced.iter().enumerate() {
            let placed: Vec<Point> = self
                .cards
                .iter()
                .filter(|card| !unplaced[k..].contains(&card.server.id))
                .map(|card| card.at.target())
                .collect();
            let at = arrange::beside(&placed, self.room(), self.tallest());
            if let Some(card) = self.card_mut(id) {
                card.at.set(on_grid(at));
            }
        }
        self.selected.retain(|id| self.cards.iter().any(|card| card.server.id == *id));
        if self.focus.as_ref().is_some_and(|id| self.card(id).is_none()) {
            self.focus = None;
        }
    }

    /// What the client says changed outside the canvas.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        size: Option<Vec2>,
        scale: Option<f64>,
        dark: Option<bool>,
        touch: Option<bool>,
        insets: Option<Insets>,
        servers: Option<Vec<Server>>,
        links: Option<Vec<ServerLink>>,
        groups: Option<Vec<ServerGroup>>,
        map: Option<ServerMap>,
        activity: Option<Vec<Activity>>,
        reduce_motion: Option<bool>,
    ) {
        self.reduce_motion = reduce_motion.unwrap_or(self.reduce_motion);
        if let Some(size) = size.filter(|size| *size != self.size) {
            let shift = (size - self.size) / 2.0;
            self.size = size;
            let (value, target) = (self.pan.value() + shift, self.pan.target() + shift);
            self.pan.set(value);
            self.pan.to(target);
        }
        self.scale = scale.unwrap_or(self.scale);
        self.dark = dark.unwrap_or(self.dark);
        self.touch = touch.unwrap_or(self.touch);
        self.insets = insets.unwrap_or(self.insets);
        if let Some(servers) = servers {
            if servers.iter().any(|server| self.card(&server.id).is_none()) {
                self.fitted = true;
            }
            self.set_servers(servers, map.as_ref());
            let ids: BTreeSet<String> = self.cards.iter().map(|card| card.server.id.clone()).collect();
            self.links.retain(|(a, b)| ids.contains(a) && ids.contains(b));
            let groups = std::mem::take(&mut self.groups);
            self.set_groups(groups);
        }
        let regrouped = groups.is_some();
        if let Some(groups) = groups {
            self.set_groups(groups);
        }
        let dragging: Vec<String> = match &self.gesture {
            Some(Gesture::Drag { ids, .. }) => ids.clone(),
            _ => Vec::new(),
        };
        let resting: Vec<String> = self.ids().into_iter().filter(|id| !dragging.contains(id)).collect();
        // The map it has already is placed again: its groups may come only after it.
        if let Some(map) = map.filter(|map| map.changed_at >= self.map_changed_at) {
            self.map_changed_at = map.changed_at;
            for card in self.cards.iter_mut().filter(|card| !dragging.contains(&card.server.id)) {
                if let Some([x, y]) = map.positions.get(&card.server.id) {
                    card.at.to(Point::new(*x, *y));
                }
            }
            self.align(&resting, false);
        } else if regrouped {
            self.align(&resting, false);
        }
        if let Some(links) = links {
            let next = self.known(links);
            self.set_links(next, false);
        }
        if let Some(activity) = activity {
            self.activity = activity;
        }
        if self.fitted && self.gesture.is_none() {
            self.fit(true);
        }
    }

    // The camera.

    pub fn view_of(&self, world: Point) -> Point {
        (world.to_vec2() * self.zoom.value + self.pan.value().to_vec2()).to_point()
    }

    pub fn world_of(&self, view: Point) -> Point {
        ((view - self.pan.value()) / self.zoom.value).to_point()
    }

    /// The part of the view the client's controls leave free.
    pub(super) fn area(&self) -> Rect {
        let Insets { top, right, bottom, left } = self.insets;
        Rect::new(left, top, (self.size.x - right).max(left + 1.0), (self.size.y - bottom).max(top + 1.0))
    }

    /// The free part of the view less fitting's padding, in points at zoom 1.
    fn room(&self) -> Vec2 {
        let area = self.area();
        let padding = arrange::padding(area.width(), area.height());
        Vec2::new((area.width() - padding * 2.0).max(1.0), (area.height() - padding * 2.0).max(1.0))
    }

    /// The tallest card's height, which the layout leaves room for.
    pub fn tallest(&self) -> f64 {
        self.cards.iter().map(Card::height).fold(geometry::CARD_HEIGHT, f64::max)
    }

    /// The pan and zoom that show every card, and every group's frame, clear of the hint over them.
    fn fitting(&self) -> (Vec2, f64) {
        let area = self.area();
        let (pan, zoom) = self.fitting_in(area);
        let Some(hint) = self.hint_rect() else { return (pan, zoom) };
        if !self.blocks().iter().any(|block| {
            (Affine::translate(pan) * Affine::scale(zoom)).transform_rect_bbox(*block).intersect(hint).area() > 0.0
        }) {
            return (pan, zoom);
        }
        let padding = arrange::padding(area.width(), area.height());
        self.fitting_in(Rect { y0: (hint.y1 - padding).clamp(area.y0, area.y1 - 1.0), ..area })
    }

    /// Where the hint over the cards lies in the view, with a gap around it.
    fn hint_rect(&self) -> Option<Rect> {
        let hint = self.hint().filter(|hint| !hint.empty)?;
        let half = text::width(&hint.text, HINT_SIZE, false) / 2.0 + HINT_PADDING + HINT_GAP;
        Some(Rect::new(self.size.x / 2.0 - half, 0.0, self.size.x / 2.0 + half, HINT_ROOM))
    }

    /// What fitting shows: every card and group frame where it is going and, once the cards rest,
    /// every link's lanes with their ends and heads.
    fn shown_bounds(&self) -> Option<Rect> {
        let blocks = self.blocks().into_iter().reduce(|bounds, rect| bounds.union(rect))?;
        if self.cards.iter().any(|card| card.at.moving()) {
            return Some(blocks);
        }
        let points = self.lines().into_iter().flat_map(|line| line.route.points);
        let Some(lines) = points.map(|p| Rect::from_points(p, p)).reduce(|bounds, rect| bounds.union(rect)) else {
            return Some(blocks);
        };
        Some(blocks.union(lines.inflate(LINE_REACH, LINE_REACH)))
    }

    /// Fitting the cards and their links in `area` with its padding: the pan and the zoom.
    fn fitting_in(&self, area: Rect) -> (Vec2, f64) {
        let Some(bounds) = self.shown_bounds() else {
            return (area.center().to_vec2(), 1.0);
        };
        let padding = arrange::padding(area.width(), area.height());
        let room = Vec2::new((area.width() - padding * 2.0).max(1.0), (area.height() - padding * 2.0).max(1.0));
        let zoom = (room.x / bounds.width()).min(room.y / bounds.height()).clamp(FIT_MIN, FIT_MAX);
        (area.center().to_vec2() - bounds.center().to_vec2() * zoom, zoom)
    }

    /// The canvas came on screen again: its cards are where they were going, and it fits them as
    /// when it opened.
    pub fn shown(&mut self) {
        if self.gesture.is_some() {
            return;
        }
        for card in &mut self.cards {
            card.at.set(card.at.target());
        }
        self.fitted = true;
        self.open_camera();
    }

    pub fn fit(&mut self, animated: bool) {
        let (pan, zoom) = self.fitting();
        self.fitted = true;
        match animated {
            true => {
                self.pan.to(pan.to_point());
                self.zoom.to(zoom);
            }
            false => {
                self.pan.set(pan.to_point());
                self.zoom.set(zoom);
            }
        }
    }

    /// The least zoom: `ZOOM_MIN`, or less when fitting every card takes less.
    fn zoom_floor(&self) -> f64 {
        self.fitting().1.min(ZOOM_MIN)
    }

    /// Zooms by `factor` keeping the world under `at` (in the view) there.
    pub fn zoom_at(&mut self, at: Point, factor: f64) {
        let zoom = (self.zoom.value * factor).clamp(self.zoom_floor(), ZOOM_MAX);
        let world = self.world_of(at);
        self.zoom.set(zoom);
        self.pan.set(at - world.to_vec2() * zoom);
        self.fitted = false;
    }

    /// Springs to `zoom` about the middle of the view.
    fn zoom_to(&mut self, zoom: f64) {
        let zoom = zoom.clamp(self.zoom_floor(), ZOOM_MAX);
        let middle = self.area().center();
        let world = (middle - self.pan.target()) / self.zoom.target;
        self.zoom.to(zoom);
        self.pan.to(middle - world * zoom);
        self.fitted = false;
    }

    fn pan_by(&mut self, by: Vec2) {
        let at = self.pan.value() + by;
        self.pan.set(at);
        self.fitted = false;
    }

    // Links.

    pub fn has(&self, from: &str, to: &str) -> bool {
        self.links.contains(&(from.to_owned(), to.to_owned()))
    }

    fn linked(links: &BTreeSet<Dir>, a: &str, b: &str) -> bool {
        links.contains(&(a.to_owned(), b.to_owned())) || links.contains(&(b.to_owned(), a.to_owned()))
    }

    /// The cards other than `a` and `b`, with room around them, which a route keeps out of.
    fn obstacles(&self, a: &str, b: &str) -> Vec<RoundedRect> {
        self.cards
            .iter()
            .filter(|card| !self.alongside(&card.server.id, a) && !self.alongside(&card.server.id, b))
            .map(|card| card.shape(8.0))
            .collect()
    }

    /// The route from `start` on `a`'s side `from` to `end` on `b`'s side `to`: a smooth step with
    /// its middle run halfway, or when that crosses another card, the middle run moved, the other
    /// pair of sides, an L, or a step around the card in the way.
    fn route(&self, a: &Card, b: &Card, [start, end]: [Point; 2], from: Side, to: Side) -> Route {
        let first = route::step(start, from, end, 0.5);
        let others = self.obstacles(&a.server.id, &b.server.id);
        let clear = |route: &Route| !others.iter().any(|rect| route.passes_through(rect));
        if clear(&first) {
            return first;
        }
        let (rect_a, rect_b) = (self.end_rect(a), self.end_rect(b));
        let (turned_from, turned_to) = match from.across() {
            true => route::across_facing(rect_a, rect_b),
            false => route::down_facing(rect_a, rect_b),
        };
        let [turned_start, turned_end] = route::level(rect_a, turned_from, rect_b, turned_to);
        let mut others_ways = vec![route::step(start, from, end, 0.25), route::step(start, from, end, 0.75)];
        if route::ahead(turned_start, turned_from, turned_end) {
            others_ways.push(route::step(turned_start, turned_from, turned_end, 0.5));
        }
        let ells = [
            route::ell(start, from, route::middle(rect_b, turned_to), turned_to),
            route::ell(route::middle(rect_a, turned_from), turned_from, end, to),
        ];
        others_ways.extend(ells.into_iter().flatten());
        let blocking =
            others.iter().map(|other| other.rect()).filter(|rect| first.passes_through(&rect.to_rounded_rect(0.0)));
        for rect in blocking {
            let lines = if from.across() { [rect.x0 - 8.0, rect.x1 + 8.0] } else { [rect.y0 - 8.0, rect.y1 + 8.0] };
            others_ways.extend(lines.map(|line| route::around(start, from, end, to, line)));
        }
        others_ways.into_iter().find(|route| clear(route)).unwrap_or(first)
    }

    /// The route between two cards on their own, as a line being drawn snaps to it.
    pub fn route_between(&self, a: &Card, b: &Card) -> Route {
        let (rect_a, rect_b) = (self.end_rect(a), self.end_rect(b));
        let (from, to) = route::facing(rect_a, rect_b);
        self.route(a, b, route::level(rect_a, from, rect_b, to), from, to)
    }

    /// A line from `from`'s side facing `point` to it, while it is drawn; none from inside the card.
    pub fn route_to_point(&self, from: &Card, point: Point) -> Option<Route> {
        let rect = self.end_rect(from);
        if rect.contains(point) {
            return None;
        }
        let (side, _) = route::facing(rect, Rect::from_points(point, point));
        Some(route::step(route::middle(rect, side), side, point, 0.5))
    }

    /// Every linked pair's middle route. A side's ends are a group centred on its middle, in the order
    /// of the cards at their other ends so that they don't cross near it, their outer lanes
    /// `PORT_GAP` apart (`ports`); a pair whose facing sides overlap runs straight at its slot; a pair
    /// that can't takes the sides that keep the others straight, uncrowded and clear of cards; and
    /// one left a little out of level is levelled where it is alone on a side.
    pub fn wires(&self) -> Vec<Wire> {
        let key = self.routing_key();
        if let Some((cached, wires)) = self.routed.borrow().as_ref()
            && *cached == key
        {
            return wires.clone();
        }
        let wires = self.route_wires();
        *self.routed.borrow_mut() = Some((key, wires.clone()));
        wires
    }

    /// What the routes depend on: where each card is and how large, and the links.
    fn routing_key(&self) -> String {
        let mut key = String::new();
        for card in &self.cards {
            let at = card.at.value();
            key.push_str(&format!("{}:{:.2},{:.2},{},{:.4};", card.server.id, at.x, at.y, card.height(), card.grow()));
        }
        for (from, to) in &self.links {
            key.push_str(&format!("{from}>{to};"));
        }
        for group in &self.groups {
            key.push_str(&format!("{}={}:{:.4};", group.id, group.members.join(","), self.group_ring(group)));
        }
        key
    }

    fn route_wires(&self) -> Vec<Wire> {
        let drawn = self.drawn();
        let pairs: Vec<Dir> = drawn
            .iter()
            .map(|(from, to)| pair(from, to))
            .collect::<BTreeSet<Dir>>()
            .into_iter()
            .filter(|(a, b)| self.node_rect(a).is_some() && self.node_rect(b).is_some())
            .collect();
        let rect = |id: &str| self.node_rect(id).unwrap_or_default();
        let both =
            |a: &String, b: &String| drawn.contains(&(a.clone(), b.clone())) && drawn.contains(&(b.clone(), a.clone()));
        let widths: Vec<f64> = pairs.iter().map(|(a, b)| if both(a, b) { LANE } else { 0.0 }).collect();
        let frames = self.groups.iter().map(|group| self.group_rect(group).unwrap_or_default());
        let cards: Vec<Rect> = self.cards.iter().map(|card| card.shape(0.0).rect()).chain(frames).collect();
        let mut connections: Vec<router::Connection> = pairs
            .iter()
            .zip(&widths)
            .map(|((a, b), width)| router::Connection {
                a: self.node_index(a),
                b: self.node_index(b),
                width: *width,
                level: true,
            })
            .collect();
        let mut tries = 0;
        let (choices, sides, ways, mut along, straight) = loop {
            let choices = router::route_all(&cards, &connections);
            let sides: Vec<(Side, Side)> = choices.iter().map(|choice| (choice.from, choice.to)).collect();
            let ways = self.planned_ways(&pairs, &choices, &widths);
            let (along, straight, _) = self.ports(&pairs, &sides, &ways, &widths);
            let bent: Vec<usize> =
                (0..pairs.len()).filter(|&i| choices[i].shape == router::Shape::Level && !straight[i]).collect();
            tries += 1;
            if bent.is_empty() || tries > LEVEL_RETRIES {
                break (choices, sides, ways, along, straight);
            }
            bent.into_iter().for_each(|index| connections[index].level = false);
        };
        let ends = self.side_ends(&pairs, &sides, &ways);
        for index in 0..pairs.len() {
            let [at_a, at_b] = along[index];
            let offset = (at_a - at_b).abs();
            let (from, to) = sides[index];
            if straight[index] || from.across() != to.across() || offset <= 0.5 || offset >= 2.0 * geometry::CORNER {
                continue;
            }
            let (a, b) = &pairs[index];
            let alone = |id: &str, side: Side, at: f64| {
                let (low, high) = route::span(rect(id), side);
                ends[&(id.to_owned(), side)].len() == 1 && (low + widths[index]..=high - widths[index]).contains(&at)
            };
            if alone(a, from, at_b) {
                along[index][0] = at_b;
            } else if alone(b, to, at_a) {
                along[index][1] = at_a;
            }
        }
        pairs
            .into_iter()
            .zip(choices)
            .zip(along.into_iter().zip(straight))
            .map(|(((a, b), choice), ([at_a, at_b], straight))| {
                let (from, to) = (choice.from, choice.to);
                let [start, end] = [route::anchor(rect(&a), from, at_a), route::anchor(rect(&b), to, at_b)];
                let shape = match (straight, choice.shape) {
                    (true, _) => router::Shape::Level,
                    (false, router::Shape::Level) if from.across() => router::Shape::Down((start.y + end.y) / 2.0),
                    (false, router::Shape::Level) => router::Shape::Across((start.x + end.x) / 2.0),
                    (false, shape) => shape,
                };
                let route =
                    router::build(start, from, end, to, shape).unwrap_or_else(|| route::step(start, from, end, 0.5));
                Wire { a, b, route }
            })
            .collect()
    }

    /// Each pair's route as the router chose it, from the middles of its sides or level where it runs
    /// straight.
    fn planned_ways(&self, pairs: &[Dir], choices: &[router::Choice], widths: &[f64]) -> Vec<Route> {
        let rect = |id: &str| self.node_rect(id).unwrap_or_default();
        pairs
            .iter()
            .zip(choices)
            .zip(widths)
            .map(|(((a, b), choice), width)| {
                let (from, to) = (choice.from, choice.to);
                let (ra, rb) = (rect(a), rect(b));
                let level = route::straight(ra, from, rb, to, *width).filter(|_| choice.shape == router::Shape::Level);
                let (start, end) = match level {
                    Some(level) => (route::anchor(ra, from, level), route::anchor(rb, to, level)),
                    None => (route::middle(ra, from), route::middle(rb, to)),
                };
                router::build(start, from, end, to, choice.shape).unwrap_or_else(|| Route::new(vec![start, end]))
            })
            .collect()
    }

    /// Each card side's ends, in the order of the cards at their other ends.
    /// Routes leaving a side are ordered so that they don't cross near it: those turning one way
    /// before those turning the other, and of two turning the same way the one turning further out
    /// first, on the side it turns away from (`ways` are the pairs' routes as planned).
    fn side_ends(&self, pairs: &[Dir], sides: &[(Side, Side)], ways: &[Route]) -> BTreeMap<(String, Side), Vec<Port>> {
        let rect = |id: &str| self.node_rect(id).unwrap_or_default();
        let mut ends: BTreeMap<(String, Side), Vec<Port>> = BTreeMap::new();
        for (index, ((a, b), (from, to))) in pairs.iter().zip(sides).enumerate() {
            let way = &ways[index];
            for (end, id, side, other, leaving) in [(0, a, *from, b, way.clone()), (1, b, *to, a, way.reversed())] {
                let along = |p: Point| if side.across() { p.x } else { p.y };
                let (turn, reach) = match leaving.points.as_slice() {
                    [start, bend, next, ..] => ((along(*next) - along(*bend)).signum(), (*bend - *start).hypot()),
                    _ => (0.0, 0.0),
                };
                let order = turn * 1e9 - turn * reach * 1e4 + along(rect(other).center()).clamp(-5e3, 5e3);
                ends.entry((id.clone(), side)).or_default().push((order, index, end));
            }
        }
        for list in ends.values_mut() {
            list.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        }
        ends
    }

    /// Where along their facing sides a pair can run straight, its lanes `width` either side: from
    /// and to; none when the sides don't overlap that far.
    fn level_range(&self, (a, b): &Dir, (from, to): (Side, Side), width: f64) -> Option<(f64, f64)> {
        if from.across() != to.across() {
            return None;
        }
        let rect = |id: &str| self.node_rect(id).unwrap_or_default();
        route::overlap(rect(a), from, rect(b), to, width)
    }

    /// Where each pair's ends sit along their sides: each side's ends as a group centred on its
    /// middle, in order, their outer lanes `PORT_GAP` apart (closer when the side is too short); a
    /// pair that can run straight keeps both ends at its slot on the side that holds more, the
    /// other side's lone end moving level with it. And which pairs run straight, and whether a side
    /// was too short.
    fn ports(
        &self,
        pairs: &[Dir],
        sides: &[(Side, Side)],
        ways: &[Route],
        widths: &[f64],
    ) -> (Vec<[f64; 2]>, Vec<bool>, bool) {
        let rect = |id: &str| self.node_rect(id).unwrap_or_default();
        let ends = self.side_ends(pairs, sides, ways);
        let mut along = vec![[0.0; 2]; pairs.len()];
        let mut crowded = false;
        for ((id, side), list) in &ends {
            let (slots, fits) = group(rect(id), *side, list, widths);
            crowded |= !fits;
            for ((_, index, end), at) in list.iter().zip(slots) {
                along[*index][*end] = at;
            }
        }
        let held = |id: &str, side: Side| ends.get(&(id.to_owned(), side)).map_or(0, Vec::len);
        let mut straight = vec![false; pairs.len()];
        for index in 0..pairs.len() {
            let ((a, b), (from, to)) = (&pairs[index], sides[index]);
            let Some((low, high)) = self.level_range(&pairs[index], sides[index], widths[index]) else { continue };
            let [at_a, at_b] = along[index];
            let level = match (held(a, from) > 1, held(b, to) > 1) {
                (true, true) => ((at_a - at_b).abs() < 0.5).then_some(at_a),
                (true, false) => Some(at_a),
                (false, true) => Some(at_b),
                (false, false) => route::straight(rect(a), from, rect(b), to, widths[index]),
            };
            if let Some(level) = level.filter(|level| (low - 1e-6..=high + 1e-6).contains(level)) {
                along[index] = [level, level];
                straight[index] = true;
            }
        }
        (along, straight, crowded)
    }

    /// Every link, one lane a way: on its pair's route when it is the pair's only way, else `LANE`
    /// to the right of the way it goes, so that the pair's two lanes run side by side.
    pub fn lines(&self) -> Vec<Line> {
        let drawn = self.drawn();
        let has = |from: &String, to: &String| drawn.contains(&(from.clone(), to.clone()));
        let mut lines = Vec::new();
        for wire in self.wires() {
            let two = has(&wire.a, &wire.b) && has(&wire.b, &wire.a);
            let lane = if two { -LANE } else { 0.0 };
            let mut middle = wire.route.clone();
            if two {
                middle.radii.iter_mut().for_each(|radius| *radius = radius.max(PAIR_BEND));
            }
            let ways = [(&wire.a, &wire.b, middle.clone()), (&wire.b, &wire.a, middle.reversed())];
            for (from, to, route) in ways {
                if has(from, to) {
                    lines.push(Line { from: self.stand_in(from), to: self.stand_in(to), route: route.offset(lane) });
                }
            }
        }
        lines
    }

    /// Takes `next` for the links: new lines draw in (one after another when `stagger`) and lines
    /// that go fade out. A selected line that goes passes the selection to its pair's other way.
    fn set_links(&mut self, next: BTreeSet<Dir>, stagger: bool) -> bool {
        if next == self.links {
            return false;
        }
        for line in self.lines() {
            if !next.contains(&line.dir()) {
                self.fades.push(Fade { route: line.route, start: self.time });
            }
        }
        let before = std::mem::replace(&mut self.links, next);
        let mut delay = 0.0;
        for dir in self.links.difference(&before).cloned().collect::<Vec<_>>() {
            self.draws.push(DrawIn { dir, start: self.time + delay });
            if stagger {
                delay += STAGGER;
            }
        }
        if let Some((from, to)) = self.selected_link.clone()
            && !self.has(&from, &to)
        {
            self.selected_link = self.has(&to, &from).then_some((to, from));
        }
        true
    }

    /// Puts the first of `ids`' box, its group's frame or its card, with its corner on the grid, and
    /// the others as far with it.
    fn snap_to_grid(&mut self, ids: &[String]) {
        let Some(first) = ids.first() else { return };
        let shift = self.off_grid(first);
        for id in ids {
            if let Some(card) = self.card_mut(id) {
                card.at.set(card.at.target() + shift);
            }
        }
    }

    /// Moves each of `ids` with the rest of its group so that its box, its group's frame or its card,
    /// has its corner on the grid; a member's card itself may lie between the dots.
    fn align(&mut self, ids: &[String], at_once: bool) {
        let mut done = BTreeSet::new();
        for id in ids {
            let block = self.group_of(id).map_or_else(|| vec![id.clone()], |group| group.members.clone());
            if !done.insert(block[0].clone()) {
                continue;
            }
            let shift = self.off_grid(id);
            for member in &block {
                let Some(card) = self.card_mut(member) else { continue };
                let at = card.at.target() + shift;
                if at_once { card.at.set(at) } else { card.at.to(at) }
            }
        }
    }

    fn ids(&self) -> Vec<String> {
        self.cards.iter().map(|card| card.server.id.clone()).collect()
    }

    /// How far `id`'s box, where the cards are going, is from having its corner on a dot.
    fn off_grid(&self, id: &str) -> Vec2 {
        let target = |card: &Card| Rect::from_center_size(card.at.target(), (geometry::CARD_WIDTH, card.height()));
        let rect = match self.group_of(id) {
            Some(group) => {
                group.members.iter().filter_map(|id| self.card(id)).map(target).reduce(|a, b| a.union(b)).map(framed)
            }
            None => self.card(id).map(target),
        };
        let Some(rect) = rect else { return Vec2::ZERO };
        let corner = rect.origin() - GRID_ORIGIN;
        on_grid(corner) - corner
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            links: self.links.clone(),
            groups: self.groups.clone(),
            positions: self.cards.iter().map(|card| (card.server.id.clone(), card.at.target())).collect(),
        }
    }

    fn record(&mut self, before: Snapshot) {
        self.undo.push(before);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Commits `next` as the links, with a toast that offers Undo.
    fn commit_links(
        &mut self,
        next: BTreeSet<Dir>,
        toast: Option<String>,
        haptic: Option<Haptic>,
        stagger: bool,
    ) -> bool {
        let before = self.snapshot();
        let next = server_groups::spread(&self.links, &next, &self.groups)
            .into_iter()
            .filter(|dir| self.links.contains(dir) || (self.linkable(&dir.0) && self.linkable(&dir.1)))
            .collect();
        if !self.set_links(next, stagger) {
            return false;
        }
        self.record(before);
        self.out.links = true;
        self.out.haptic = haptic.or(self.out.haptic);
        if let Some(text) = toast {
            self.show_toast(text);
        }
        true
    }

    fn show_toast(&mut self, text: String) {
        self.toasts += 1;
        let toast = Toast { id: self.toasts, text, undo: true, seconds: TOAST_SECONDS };
        self.toast = Some((toast, self.time + TOAST_SECONDS));
    }

    fn restore(&mut self, snapshot: Snapshot) {
        if self.set_links(snapshot.links, false) {
            self.out.links = true;
        }
        if snapshot.groups != self.groups {
            self.set_groups(snapshot.groups);
            self.out.groups = true;
        }
        let mut moved = false;
        for card in &mut self.cards {
            let Some(at) = snapshot.positions.get(&card.server.id) else { continue };
            if card.at.target() != *at {
                card.at.to(*at);
                moved = true;
            }
        }
        self.out.map |= moved;
        self.toast = None;
        (self.gesture, self.keyboard) = (None, None);
    }

    pub fn undo(&mut self) {
        let Some(before) = self.undo.pop() else { return };
        self.redo.push(self.snapshot());
        self.restore(before);
    }

    pub fn redo(&mut self) {
        let Some(after) = self.redo.pop() else { return };
        self.undo.push(self.snapshot());
        self.restore(after);
    }

    /// Links `sources` and `to` both ways.
    fn link(&mut self, sources: &[String], to: &str) -> bool {
        let mut next = self.links.clone();
        let mut fresh = 0;
        for source in sources.iter().filter(|source| *source != to && self.linkable(source)) {
            fresh += usize::from(next.insert((source.clone(), to.to_owned())));
            fresh += usize::from(next.insert((to.to_owned(), source.clone())));
        }
        if fresh == 0 || !self.linkable(to) {
            return false;
        }
        let toast = match sources {
            [source] => text::linked(&self.side(source, to), &self.side(to, source), true),
            _ => format!("Connected {} servers to {}", sources.len(), self.name(to)),
        };
        self.commit_links(next, Some(toast), Some(Haptic::Link), sources.len() > 1)
    }

    /// Links `sources` to `to`, that way only.
    fn link_one_way(&mut self, sources: &[String], to: &str) -> bool {
        let mut next = self.links.clone();
        let ways: Vec<Dir> = sources
            .iter()
            .filter(|source| *source != to && self.linkable(source))
            .map(|source| (source.clone(), to.to_owned()))
            .collect();
        let fresh = ways.iter().filter(|way| next.insert((*way).clone())).count();
        if fresh == 0 || !self.linkable(to) {
            return false;
        }
        let toast = match ways.as_slice() {
            [(from, to)] => text::linked(&self.side(from, to), &self.side(to, from), false),
            _ => format!("Connected {} servers to {}", ways.len(), self.name(to)),
        };
        self.commit_links(next, Some(toast), Some(Haptic::Link), sources.len() > 1)
    }

    /// Every pair of `ids` both ways.
    fn link_among(&mut self, ids: &[String], toast: String) {
        let linkable: Vec<&String> = ids.iter().filter(|id| self.linkable(id)).collect();
        let mut next = self.links.clone();
        for a in &linkable {
            for b in linkable.iter().filter(|b| a != *b) {
                next.insert(((*a).clone(), (*b).clone()));
            }
        }
        self.commit_links(next, Some(toast), Some(Haptic::Link), true);
    }

    fn remove_where(
        &mut self,
        remove: impl Fn(&Dir) -> bool,
        toast: impl FnOnce(usize) -> String,
        haptic: Option<Haptic>,
    ) -> bool {
        let next: BTreeSet<Dir> = self.links.iter().filter(|dir| !remove(dir)).cloned().collect();
        let count = self.links.len() - next.len();
        self.commit_links(next, Some(toast(count)), haptic, false)
    }

    fn unlink_server(&mut self, id: &str, haptic: Option<Haptic>) -> bool {
        let name = self.name(id);
        self.remove_where(|(from, to)| from == id || to == id, |_| format!("Disconnected {name}"), haptic)
    }

    fn remove_pair(&mut self, a: &str, b: &str) {
        let toast = format!("Disconnected {} and {}", self.side(a, b), self.side(b, a));
        let key = pair(a, b);
        self.remove_where(|(from, to)| pair(from, to) == key, |_| toast, None);
    }

    pub fn direction(&self, a: &str, b: &str) -> Direction {
        match (self.has(a, b), self.has(b, a)) {
            (true, true) => Direction::Both,
            (true, false) => Direction::AToB,
            (false, true) => Direction::BToA,
            (false, false) => Direction::Off,
        }
    }

    fn set_direction(&mut self, a: &str, b: &str, direction: Direction) {
        if !self.linkable(a) || !self.linkable(b) || a == b {
            return;
        }
        if direction == Direction::Off {
            return self.remove_pair(a, b);
        }
        let mut next = self.links.clone();
        let (ab, ba) = ((a.to_owned(), b.to_owned()), (b.to_owned(), a.to_owned()));
        next.remove(&ab);
        next.remove(&ba);
        if matches!(direction, Direction::AToB | Direction::Both) {
            next.insert(ab);
        }
        if matches!(direction, Direction::BToA | Direction::Both) {
            next.insert(ba);
        }
        let made = !Self::linked(&self.links, a, b);
        let haptic = made.then_some(Haptic::Link);
        let toast = made.then(|| text::linked(&self.side(a, b), &self.side(b, a), direction == Direction::Both));
        self.commit_links(next, toast, haptic, false);
    }

    // Time.

    /// Moves everything on to `time`, in seconds.
    pub fn advance(&mut self, time: f64) {
        let seconds = (time - self.time).clamp(0.0, 0.1);
        self.time = self.time.max(time);
        let settling = self.cards.iter().any(|card| card.at.moving());
        if seconds > 0.0 {
            self.pan.step(seconds);
            self.zoom.step(seconds);
            for card in &mut self.cards {
                card.at.step(seconds);
                card.lift.step(seconds);
                card.ring.step(seconds);
                card.socket.step(seconds);
            }
            if let Some(Gesture::Connect { end, .. } | Gesture::Reconnect { end, .. }) = &mut self.gesture {
                end.step(seconds);
            }
        }
        if settling && self.fitted && self.gesture.is_none() && !self.cards.iter().any(|card| card.at.moving()) {
            self.fit(true);
        }
        let now = self.time;
        if self.retract.as_ref().is_some_and(|retract| now >= retract.start + RETRACT) {
            self.retract = None;
        }
        self.draws.retain(|draw| now < draw.start + DRAW_IN);
        self.fades.retain(|fade| now < fade.start + FADE);
        if self.trail.as_ref().is_some_and(|(_, start)| now >= start + TRAIL_FADE) {
            self.trail = None;
        }
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
        }
        self.long_press();
    }

    fn long_press(&mut self) {
        let Some(Gesture::Press { pressed, start, at, touch: true, .. }) = &self.gesture else { return };
        if self.time - at < LONG_PRESS {
            return;
        }
        let hit = match pressed.clone() {
            Pressed::Card(id) => Hit::Card(id),
            Pressed::Link(dir) => Hit::Link(dir),
            Pressed::Group(group) => Hit::Group(group),
            Pressed::GroupSettings(group) => Hit::GroupSettings(group),
            Pressed::Background => Hit::Background,
        };
        self.out.menu = Some(self.menu(&hit, *start));
        self.gesture = Some(Gesture::Spent);
    }

    // Hit testing.

    /// The handle or socket under `world` of a linkable card: on a pointer, the handle on the side
    /// of a card near it nearest it; on touch, the four of each selected card; and the sockets of
    /// its lanes.
    /// The side of a selected card that touch draws a line from: the one facing the nearest other
    /// server it can link to.
    pub fn touch_side(&self, card: &Card) -> Side {
        let rect = self.end_rect(card);
        let nearest = self
            .cards
            .iter()
            .filter(|other| other.linkable() && !self.alongside(&other.server.id, &card.server.id))
            .map(|other| self.end_rect(other))
            .min_by(|a, b| (a.center() - rect.center()).hypot().total_cmp(&(b.center() - rect.center()).hypot()));
        nearest.map_or(Side::Bottom, |other| route::facing(rect, other).0)
    }

    /// On touch, a selected card or group draws a line from anywhere on it; it moves once it isn't
    /// selected. The server the line goes from.
    fn drawing_from(&self, pressed: &Pressed, touch: bool) -> Option<String> {
        let id = match pressed {
            Pressed::Card(id) => id.clone(),
            Pressed::Group(group) => self.group_end(group)?.server.id.clone(),
            _ => return None,
        };
        let drawing = touch && self.tool != Tool::Select && self.selected.contains(&id) && self.linkable(&id);
        drawing.then_some(id)
    }

    /// How much larger than at 100% a socket and its reach are: they grow as the view zooms in.
    pub fn socket_scale(&self) -> f64 {
        self.zoom.value.max(1.0)
    }

    fn drawing_from_selected(&self, touch: bool) -> bool {
        touch && self.tool != Tool::Select && self.selected.iter().any(|id| self.linkable(id))
    }

    fn handle_near(&self, world: Point, touch: bool, lines: &[Line]) -> Option<String> {
        let zoom = self.zoom.value / self.socket_scale();
        let reach = if touch { HANDLE_REACH_TOUCH } else { HANDLE_REACH } / zoom;
        let mut spots: Vec<(Point, &str)> = Vec::new();
        for card in self.cards.iter().filter(|card| card.linkable() && self.is_node(card)) {
            let id = card.server.id.as_str();
            let rect = self.end_rect(card);
            let depth = (world.x - rect.x0).min(rect.x1 - world.x).min(world.y - rect.y0).min(rect.y1 - world.y);
            if depth > HANDLE_REACH_OVER / zoom {
                continue;
            }
            match touch {
                true if self.selected.contains(id) => spots.push((handle(rect, self.touch_side(card)), id)),
                false if geometry::distance_to_card(&rect.to_rounded_rect(geometry::CARD_RADIUS), world) <= reach => {
                    spots.push((handle(rect, nearest_side(rect, world)), id));
                }
                _ => {}
            }
        }
        // On touch only the selected card's socket draws, so that a tap near a line's end selects its card.
        for line in lines.iter().filter(|line| !touch && self.linkable(&line.from) && self.linkable(&line.to)) {
            spots.push((line.route.start(), line.from.as_str()));
            spots.push((line.route.end(), line.to.as_str()));
        }
        spots
            .into_iter()
            .map(|(at, card)| ((at - world).hypot(), card))
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, card)| card.to_owned())
    }

    /// Where a line's end handle sits: `END_HANDLE` along it from its input (or its output).
    pub fn end_handle(route: &Route, input: bool) -> Point {
        let along = (END_HANDLE / route.length().max(1e-9)).min(0.5);
        route.point(if input { 1.0 - along } else { along })
    }

    /// What is under `view`. On touch with a card selected, only its socket draws a line, so that a
    /// finger going for it never takes a line's end beside it instead. A grouped server is its group.
    pub fn hit(&self, view: Point, touch: bool) -> Hit {
        let world = self.world_of(view);
        let zoom = self.zoom.value;
        let lines = if self.drawing_from_selected(touch) { Vec::new() } else { self.lines() };
        let reach = if touch { END_REACH_TOUCH } else { END_REACH } / zoom;
        let end = lines
            .iter()
            .flat_map(|line| [(line, true), (line, false)])
            .map(|(line, input)| ((Self::end_handle(&line.route, input) - world).hypot(), line.dir(), input))
            .filter(|(distance, _, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, dir, input)) = end {
            return Hit::End { dir, input };
        }
        if let Some(card) = self.handle_near(world, touch, &lines) {
            return Hit::Handle { card };
        }
        let card = self.cards.iter().rev().find(|card| card.shape(0.0).contains(world) && !card.grouped);
        if let Some(card) = card {
            return Hit::Card(card.server.id.clone());
        }
        let settings =
            self.groups.iter().find(|group| self.group_settings(group).is_some_and(|rect| rect.contains(world)));
        if let Some(group) = settings {
            return Hit::GroupSettings(group.id.clone());
        }
        if let Some(group) = self.group_at(world) {
            return Hit::Group(group);
        }
        let lines = if lines.is_empty() { self.lines() } else { lines };
        let line = lines
            .iter()
            .map(|line| (line.route.distance(world), line.dir()))
            .filter(|(distance, _)| *distance <= LINK_REACH / zoom)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        line.map_or(Hit::Background, |(_, dir)| Hit::Link(dir))
    }

    /// The linkable card, other than `except` and their groups, a line's end at `world` snaps to; a
    /// group's first member for its frame.
    fn snap_target(&self, world: Point, except: &[String]) -> Option<String> {
        self.cards
            .iter()
            .filter(|card| card.linkable() && !except.iter().any(|id| self.alongside(&card.server.id, id)))
            .map(|card| {
                (geometry::distance_to_card(&self.end_rect(card).to_rounded_rect(geometry::CARD_RADIUS), world), card)
            })
            .filter(|(distance, _)| *distance <= SNAP / self.zoom.value)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, card)| card.server.id.clone())
    }

    /// Where the "One way" and "Both ways" pills go while a line from `source` snaps to `target`:
    /// side by side above the card, centred on it, further aside as needed; else one over the other
    /// beside its top; else beside the line's end. Drawn by touch, they stay above the `finger` too,
    /// so the hand doesn't hide them. The first place that overlaps neither the line, a card nor the
    /// view's edge; else the first.
    pub fn drop_pills(&self, source: &Card, target: &Card, finger: Option<Point>) -> DropPills {
        let width = |words: &str| PILL_SIZE + LABEL_ICON_GAP + text::width(words, PILL_SIZE, true) + 2.0 * PILL_PADDING;
        let (one, both) = (width(ONE_WAY), width(BOTH_WAYS));
        let line = self.route_between(source, target);
        let rect = self.end_rect(target);
        let lift = finger.map_or(f64::INFINITY, |finger| finger.y - FINGER / self.zoom.value);
        let bottom = (rect.y0 - ZONE_AWAY).min(lift);
        let pair = one + PILL_GAP + both;
        let row = |shift: f64| {
            let left = rect.center().x + shift - pair / 2.0;
            DropPills {
                one_way: Rect::new(left, bottom - PILL_HEIGHT, left + one, bottom),
                both_ways: Rect::new(left + pair - both, bottom - PILL_HEIGHT, left + pair, bottom),
            }
        };
        let top = rect.y0.min(lift - 2.0 * PILL_HEIGHT - PILL_GAP);
        let stack = |sign: f64| {
            let edge = if sign < 0.0 { rect.x0 - ZONE_AWAY } else { rect.x1 + ZONE_AWAY };
            let pill = |width: f64, y: f64| match sign < 0.0 {
                true => Rect::new(edge - width, y, edge, y + PILL_HEIGHT),
                false => Rect::new(edge, y, edge + width, y + PILL_HEIGHT),
            };
            DropPills { one_way: pill(one, top), both_ways: pill(both, top + PILL_HEIGHT + PILL_GAP) }
        };
        let nearer = if finger.unwrap_or(line.end()).x < rect.center().x { -1.0 } else { 1.0 };
        let shifts =
            std::iter::once(0.0).chain((1..9).flat_map(|step| [1.0, -1.0].map(|sign| sign * step as f64 * 24.0)));
        let above = shifts.map(row).chain([stack(nearer), stack(-nearer)]);
        let candidates: Vec<DropPills> = above.chain(self.beside_line(&line, source, target, one, both)).collect();
        let area = self.area();
        let clear = |zone: &Rect| {
            let (a, b) = (self.view_of(zone.origin()), self.view_of(Point::new(zone.x1, zone.y1)));
            let inside = a.x >= area.x0 && a.y >= area.y0 && b.x <= area.x1 && b.y <= area.y1;
            let off_cards = self.cards.iter().all(|card| card.shape(2.0).rect().intersect(*zone).area() <= 0.0);
            inside && off_cards && !line.passes_through(&zone.inflate(4.0, 4.0).to_rounded_rect(0.0))
        };
        let fits = |pills: &&DropPills| clear(&pills.one_way) && clear(&pills.both_ways);
        let above_finger = |pills: &&DropPills| pills.one_way.y1.max(pills.both_ways.y1) <= lift;
        candidates
            .iter()
            .find(|pills| fits(pills) && above_finger(pills))
            .or_else(|| candidates.iter().find(fits))
            .copied()
            .unwrap_or(row(0.0))
    }

    /// The pills `one` and `both` wide beside the end of `line` on the side it comes into `target`
    /// by, along that side either way, further out each time, then one on either side of it.
    fn beside_line(&self, line: &Route, source: &Card, target: &Card, one: f64, both: f64) -> Vec<DropPills> {
        let (_, side) = route::facing(source.shape(0.0).rect(), target.shape(0.0).rect());
        let (end, out) = (line.end(), side.out());
        let beside = |width: f64, step: i32, sign: f64| {
            let along = sign * (LANE + ZONE_AWAY + step as f64 * 24.0);
            let size = Vec2::new(width, PILL_HEIGHT);
            let center = match side.across() {
                true => Point::new(end.x + along + sign * size.x / 2.0, end.y + out.y * (ZONE_AWAY + size.y / 2.0)),
                false => Point::new(end.x + out.x * (ZONE_AWAY + size.x / 2.0), end.y + along + sign * size.y / 2.0),
            };
            Rect::from_center_size(center, size.to_size())
        };
        let along = (0..4).flat_map(|step| [1.0, -1.0].map(move |sign| (step, sign))).map(|(step, sign)| {
            let pair = beside(one + PILL_GAP + both, step, sign);
            match side.across() {
                true => DropPills {
                    one_way: Rect::new(pair.x0, pair.y0, pair.x0 + one, pair.y1),
                    both_ways: Rect::new(pair.x1 - both, pair.y0, pair.x1, pair.y1),
                },
                false => DropPills {
                    one_way: beside(one, step, sign),
                    both_ways: beside(both, step, sign) + Vec2::new(0.0, sign * (PILL_HEIGHT + PILL_GAP)),
                },
            }
        });
        along.chain([DropPills { one_way: beside(one, 0, -1.0), both_ways: beside(both, 0, 1.0) }]).collect()
    }

    /// Which of `pills` the pointer at `world` is on: "Both ways" or not. By touch each also reaches
    /// a fingertip below it, so it lights up before the finger covers it.
    fn pill_at(&self, pills: &DropPills, world: Point, touch: bool) -> Option<bool> {
        let below = if touch { PILL_REACH / self.zoom.value } else { 0.0 };
        let ways = [(pills.one_way, false), (pills.both_ways, true)];
        let on =
            |pill: Rect, below: f64| Rect::new(pill.x0, pill.y0, pill.x1, pill.y1 + below).inflate(PILL_GAP / 2.0, 4.0);
        let exact = ways.iter().find(|(pill, _)| on(*pill, 0.0).contains(world));
        exact.or_else(|| ways.iter().find(|(pill, _)| on(*pill, below).contains(world))).map(|(_, both)| *both)
    }

    /// Where a line drawn from `sources` snaps at `world`: the current target's pill while it is on
    /// one, else a card's body, one way. The current target holds on the way from its card to its
    /// pills.
    fn connect_target(
        &self,
        world: Point,
        sources: &[String],
        current: Option<&Target>,
        touch: bool,
    ) -> Option<Target> {
        let snapped = self.snap_target(world, sources);
        if let Some(current) = current
            && let Some(card) = self.card(&current.card)
        {
            let pills = current.pills;
            if let Some(both) = self.pill_at(&pills, world, touch) {
                return Some(Target { both, ..current.clone() });
            }
            let reach = card.shape(0.0).rect().union(pills.one_way).union(pills.both_ways);
            let holds = match &snapped {
                Some(id) => *id == current.card,
                None => reach.contains(world),
            };
            if holds {
                return Some(Target { both: false, ..current.clone() });
            }
        }
        let (Some(source), Some(id)) = (sources.first().and_then(|id| self.card(id)), snapped) else {
            return None;
        };
        let pills = self.drop_pills(source, self.card(&id)?, touch.then_some(world));
        Some(Target { card: id, both: false, pills })
    }

    // Pointer.

    fn slop(touch: bool) -> f64 {
        if touch { SLOP_TOUCH } else { SLOP }
    }

    pub fn pointer(&mut self, phase: Phase, view: Point, button: Button, modifiers: Modifiers, touch: bool) {
        match phase {
            Phase::Hover => {
                self.pointer = Some(view);
                if self.gesture.is_none() {
                    self.hover = Some(self.hit(view, false));
                }
            }
            Phase::Exit => (self.pointer, self.hover) = (None, None),
            Phase::Down => {
                self.pointer = (!touch).then_some(view);
                self.down(view, button, modifiers, touch);
            }
            Phase::Move => {
                self.pointer = (!touch).then_some(view);
                self.drag(view);
            }
            Phase::Up => {
                self.up(view);
                self.pointer = (!touch).then_some(view);
                self.hover = (!touch).then(|| self.hit(view, false));
            }
            Phase::Cancel => self.cancel(),
        }
        self.settle_lights();
    }

    fn down(&mut self, view: Point, button: Button, modifiers: Modifiers, touch: bool) {
        self.keyboard = None;
        self.hover = None;
        let world = self.world_of(view);
        if button == Button::Secondary {
            let hit = self.hit(view, touch);
            self.out.menu = Some(self.menu(&hit, view));
            return;
        }
        if button == Button::Middle || (self.space && !touch) {
            self.gesture = Some(Gesture::Pan { last: view });
            return;
        }
        let pointer_cut = !touch && (modifiers.ctrl || modifiers.cmd);
        if self.tool == Tool::Cut || pointer_cut {
            let menu = pointer_cut && modifiers.ctrl && self.tool != Tool::Cut;
            self.gesture =
                Some(Gesture::Cut { trail: vec![world], lit: BTreeSet::new(), start: view, moved: false, menu });
            return;
        }
        let hit = match self.hit(view, touch) {
            Hit::Group(group) if modifiers.alt && !touch => {
                self.group_end(&group).map_or(Hit::Group(group.clone()), |end| Hit::Card(end.server.id.clone()))
            }
            hit => hit,
        };
        self.gesture = Some(match hit {
            Hit::End { dir, input } => {
                let end = Spring2::new(world, spring::FOLLOW);
                Gesture::Reconnect { dir, input, start: view, moved: false, pointer: world, end, target: None }
            }
            Hit::Handle { card } => self.connect_from(&card, world, touch),
            Hit::Card(id) if modifiers.alt && !touch && self.linkable(&id) => self.connect_from(&id, world, false),
            Hit::Card(id) => {
                Gesture::Press { pressed: Pressed::Card(id), start: view, at: self.time, touch, shift: modifiers.shift }
            }
            Hit::GroupSettings(group) => Gesture::Press {
                pressed: Pressed::GroupSettings(group),
                start: view,
                at: self.time,
                touch,
                shift: modifiers.shift,
            },
            Hit::Group(group) => Gesture::Press {
                pressed: Pressed::Group(group),
                start: view,
                at: self.time,
                touch,
                shift: modifiers.shift,
            },
            Hit::Link(pair) => Gesture::Press {
                pressed: Pressed::Link(pair),
                start: view,
                at: self.time,
                touch,
                shift: modifiers.shift,
            },
            Hit::Background if (modifiers.shift && !touch) || self.tool == Tool::Select => {
                self.selected_link = None;
                let keep = modifiers.shift || self.tool == Tool::Select;
                let base = if keep { self.selected.clone() } else { BTreeSet::new() };
                Gesture::Marquee { start: world, current: world, base }
            }
            Hit::Background => Gesture::Press {
                pressed: Pressed::Background,
                start: view,
                at: self.time,
                touch,
                shift: modifiers.shift,
            },
        });
    }

    fn connect_from(&mut self, id: &str, world: Point, touch: bool) -> Gesture {
        self.selected_link = None;
        let mut sources = vec![id.to_owned()];
        if self.selected.contains(id) && self.selected.len() > 1 {
            sources.extend(self.selected.iter().filter(|other| *other != id && self.linkable(other)).cloned());
        }
        Gesture::Connect { sources, pointer: world, end: Spring2::new(world, spring::FOLLOW), target: None, touch }
    }

    fn drag(&mut self, view: Point) {
        let world = self.world_of(view);
        let zoom = self.zoom.value;
        let Some(gesture) = self.gesture.take() else { return };
        let gesture = match gesture {
            Gesture::Press { pressed, start, at, touch, shift } => {
                if (view - start).hypot() <= Self::slop(touch) {
                    self.gesture = Some(Gesture::Press { pressed, start, at, touch, shift });
                    return;
                }
                let begun = match pressed {
                    _ if let Some(id) = self.drawing_from(&pressed, touch) => {
                        self.connect_from(&id, self.world_of(start), true)
                    }
                    Pressed::Card(id) => {
                        let picked: Vec<String> = match self.selected.contains(&id) {
                            true => std::iter::once(id.clone())
                                .chain(self.selected.iter().filter(|other| **other != id).cloned())
                                .collect(),
                            false => vec![id],
                        };
                        let mut ids: Vec<String> = Vec::new();
                        for id in picked {
                            let together =
                                self.group_of(&id).map_or_else(|| vec![id.clone()], |group| group.members.clone());
                            for id in std::iter::once(id).chain(together) {
                                if !ids.contains(&id) {
                                    ids.push(id);
                                }
                            }
                        }
                        let from = self.world_of(start);
                        let grabs =
                            ids.iter().filter_map(|id| self.card(id)).map(|card| card.at.value() - from).collect();
                        Gesture::Drag { ids, grabs, before: self.snapshot(), moved: false }
                    }
                    Pressed::Group(group) | Pressed::GroupSettings(group) => {
                        let ids = self.group(&group).map(|group| group.members.clone()).unwrap_or_default();
                        let from = self.world_of(start);
                        let grabs =
                            ids.iter().filter_map(|id| self.card(id)).map(|card| card.at.value() - from).collect();
                        Gesture::Drag { ids, grabs, before: self.snapshot(), moved: false }
                    }
                    Pressed::Link(_) | Pressed::Background => Gesture::Pan { last: start },
                };
                self.gesture = Some(begun);
                return self.drag(view);
            }
            Gesture::Pan { last } => {
                self.pan_by(view - last);
                Gesture::Pan { last: view }
            }
            Gesture::Drag { ids, grabs, before, .. } => {
                for (id, grab) in ids.iter().zip(&grabs) {
                    if let Some(card) = self.card_mut(id) {
                        card.at.set(world + *grab);
                    }
                }
                Gesture::Drag { ids, grabs, before, moved: true }
            }
            Gesture::Marquee { start, base, .. } => {
                let rect = Rect::from_points(start, world);
                let touched = self.cards.iter().filter(|card| {
                    card.shape(0.0).rect().intersect(rect).area() > 0.0 || card.shape(0.0).rect().contains(world)
                });
                let touched = self.with_groups(touched.map(|card| card.server.id.clone()));
                self.selected = base.union(&touched).cloned().collect();
                Gesture::Marquee { start, current: world, base }
            }
            Gesture::Connect { sources, mut end, target, touch, .. } => {
                let next = self.connect_target(world, &sources, target.as_ref(), touch);
                if next.is_some() && next != target {
                    self.out.haptic = Some(Haptic::Snap);
                }
                end.to(world);
                Gesture::Connect { sources, pointer: world, end, target: next, touch }
            }
            Gesture::Reconnect { dir, input, start, moved, mut end, target, .. } => {
                let moved = moved || (view - start).hypot() > SLOP;
                let anchor = if input { dir.0.clone() } else { dir.1.clone() };
                let next = if moved { self.snap_target(world, std::slice::from_ref(&anchor)) } else { None };
                if next.is_some() && next != target {
                    self.out.haptic = Some(Haptic::Snap);
                }
                end.to(world);
                Gesture::Reconnect { dir, input, start, moved, pointer: world, end, target: next }
            }
            Gesture::Cut { mut trail, mut lit, start, moved, menu } => {
                let last = trail.last().copied().unwrap_or(world);
                if (world - last).hypot() * zoom >= 2.0 {
                    for line in self.lines() {
                        if line.route.crosses(last, world) {
                            lit.insert(line.dir());
                        }
                    }
                    trail.push(world);
                }
                let moved = moved || (view - start).hypot() > SLOP;
                Gesture::Cut { trail, lit, start, moved, menu }
            }
            Gesture::Spent => Gesture::Spent,
        };
        self.gesture = Some(gesture);
    }

    fn up(&mut self, view: Point) {
        self.drag(view);
        let Some(gesture) = self.gesture.take() else { return };
        match gesture {
            Gesture::Press { pressed: Pressed::Card(id), shift, .. } => {
                self.selected_link = None;
                let picked = self.with_groups([id]);
                match shift || self.tool == Tool::Select {
                    true if picked.is_subset(&self.selected) => self.selected.retain(|id| !picked.contains(id)),
                    true => self.selected.extend(picked),
                    false => self.selected = picked,
                }
            }
            Gesture::Press { pressed: Pressed::Link(dir), .. } => {
                self.selected.clear();
                self.selected_link = Some(dir);
            }
            Gesture::Press { pressed: Pressed::Group(group), shift, .. } => {
                self.selected_link = None;
                let members: BTreeSet<String> =
                    self.group(&group).map(|group| group.members.iter().cloned().collect()).unwrap_or_default();
                match shift || self.tool == Tool::Select {
                    true => self.selected.extend(members),
                    false => self.selected = members,
                }
            }
            Gesture::Press { pressed: Pressed::GroupSettings(group), .. } => {
                self.out.edit_group = self.editing(&group, "Edit Group");
            }
            Gesture::Press { pressed: Pressed::Background, .. } if self.tool == Tool::Select => {}
            Gesture::Press { pressed: Pressed::Background, .. } => {
                self.selected.clear();
                self.selected_link = None;
            }
            Gesture::Drag { ids, before, moved: true, .. } => {
                self.snap_to_grid(&ids);
                let after = self.snapshot();
                if after != before {
                    self.fitted = false;
                    self.out.map |= after.positions != before.positions;
                    self.record(before);
                }
            }
            Gesture::Connect { sources, target: Some(Target { card, both: false, .. }), .. } => {
                self.link_one_way(&sources, &card);
            }
            Gesture::Connect { sources, target: Some(Target { card, both: true, .. }), .. } => {
                self.link(&sources, &card);
            }
            Gesture::Connect { sources, end, .. } => self.retract_to(&sources, end.value()),
            Gesture::Reconnect { dir, moved: false, .. } => {
                self.selected.clear();
                self.selected_link = Some(dir);
            }
            Gesture::Reconnect { dir, input, target, .. } => self.move_end(&dir, input, target),
            Gesture::Cut { lit, trail, moved, menu, start } => {
                self.trail = Some((trail, self.time));
                if !moved && menu {
                    let hit = self.hit(start, false);
                    self.out.menu = Some(self.menu(&hit, start));
                } else if !lit.is_empty() {
                    let count = lit.len();
                    self.remove_where(|dir| lit.contains(dir), |_| text::count_links("Cut", count), Some(Haptic::Cut));
                }
            }
            Gesture::Pan { .. } | Gesture::Marquee { .. } | Gesture::Drag { .. } | Gesture::Spent => {}
        }
    }

    /// Each line starts a little inside its card, so that its rounded end goes behind the card too.
    fn retract_to(&mut self, sources: &[String], end: Point) {
        let routes: Vec<Route> = sources
            .iter()
            .filter_map(|id| self.card(id))
            .filter_map(|card| self.route_to_point(card, end))
            .map(|mut route| {
                let way = (route.points[1] - route.points[0]).normalize();
                route.points[0] -= way * RETRACT_INSIDE;
                route
            })
            .collect();
        if routes.is_empty() {
            return;
        }
        self.retract = Some(Retract { routes, start: self.time });
    }

    /// The `input` end (or output end) of `dir` dropped on `target`, or on the background.
    fn move_end(&mut self, dir: &Dir, input: bool, target: Option<String>) {
        let mut next = self.links.clone();
        if !next.remove(dir) {
            return;
        }
        let Some(target) = target else {
            let toast = format!("{} no longer controls {}", self.side(&dir.0, &dir.1), self.side(&dir.1, &dir.0));
            self.commit_links(next, Some(toast), None, false);
            return;
        };
        let moved = if input { (dir.0.clone(), target) } else { (target, dir.1.clone()) };
        if moved == *dir || moved.0 == moved.1 {
            return;
        }
        let toast = text::linked(&self.side(&moved.0, &moved.1), &self.side(&moved.1, &moved.0), false);
        next.insert(moved.clone());
        if self.commit_links(next, Some(toast), Some(Haptic::Link), false) {
            self.selected_link = Some(moved);
        }
    }

    fn cancel(&mut self) {
        match self.gesture.take() {
            Some(Gesture::Drag { before, .. }) => {
                for card in &mut self.cards {
                    if let Some(at) = before.positions.get(&card.server.id) {
                        card.at.to(*at);
                    }
                }
                if before.links != self.links {
                    self.record(before);
                }
            }
            Some(Gesture::Connect { sources, end, .. }) => self.retract_to(&sources, end.value()),
            _ => {}
        }
        self.settle_lights();
    }

    /// Lifts the card or the group under the pointer, fills the socket under it and rings the card a line snaps to.
    fn settle_lights(&mut self) {
        let socket = match (&self.gesture, &self.hover) {
            (None, Some(Hit::Handle { card })) => Some(card.clone()),
            (Some(Gesture::Press { pressed, touch, .. }), _) => self.drawing_from(pressed, *touch),
            _ => None,
        };
        let lifted = match (&self.gesture, &self.hover) {
            (Some(Gesture::Drag { ids, .. }), _) => ids.clone(),
            (None, Some(Hit::Card(id) | Hit::Handle { card: id })) => {
                self.group_of(id).map_or_else(|| vec![id.clone()], |group| group.members.clone())
            }
            (None, Some(Hit::Group(id) | Hit::GroupSettings(id))) => {
                self.group(id).map_or_else(Vec::new, |group| group.members.clone())
            }
            _ => Vec::new(),
        };
        let ringed = match (&self.gesture, &self.keyboard) {
            (Some(Gesture::Connect { target, .. }), _) => target.as_ref().map(|target| target.card.clone()),
            (Some(Gesture::Reconnect { target, .. }), _) => target.clone(),
            (_, Some(KeyLink { to, .. })) => to.clone(),
            _ => None,
        };
        for card in &mut self.cards {
            let id = &card.server.id;
            card.lift.to(if lifted.contains(id) { 1.0 } else { 0.0 });
            card.ring.to(if ringed.as_ref() == Some(id) { 1.0 } else { 0.0 });
            card.socket.to(if socket.as_ref() == Some(id) { 1.0 } else { 0.0 });
        }
    }

    // Scrolling, pinching, keys.

    /// Scrolled by (`dx`, `dy`), how far the content moves; with ⌘ (or Ctrl), zooms about the pointer.
    pub fn scroll(&mut self, at: Point, delta: Vec2, modifiers: Modifiers, zoom: bool) {
        if zoom || modifiers.cmd || modifiers.ctrl {
            return self.zoom_at(at, (delta.y * 0.01).exp());
        }
        self.pan_by(delta);
    }

    pub fn pinch(&mut self, at: Point, scale: f64, delta: Vec2) {
        if scale > 0.0 {
            self.zoom_at(at, scale);
        }
        self.pan_by(delta);
    }

    pub fn key(&mut self, key: &str, modifiers: Modifiers, down: bool) {
        self.out.handled = true;
        if key == "space" {
            self.space = down;
            return;
        }
        if !down {
            self.out.handled = false;
            return;
        }
        match (key, modifiers.cmd, modifiers.shift) {
            ("z", true, false) => self.undo(),
            ("z", true, true) => self.redo(),
            ("a", true, _) => self.select_all(),
            ("0", true, _) => self.zoom_to(1.0),
            ("=" | "+", true, _) => self.zoom_to(self.zoom.target * ZOOM_STEP),
            ("-", true, _) => self.zoom_to(self.zoom.target / ZOOM_STEP),
            ("f", false, _) => self.fit(true),
            ("delete" | "backspace", false, _) => self.delete(),
            ("escape", _, _) => self.escape(),
            ("tab", false, shift) => self.focus_step(if shift { -1 } else { 1 }),
            ("left", false, _) => self.arrow(Vec2::new(-1.0, 0.0)),
            ("right", false, _) => self.arrow(Vec2::new(1.0, 0.0)),
            ("up", false, _) => self.arrow(Vec2::new(0.0, -1.0)),
            ("down", false, _) => self.arrow(Vec2::new(0.0, 1.0)),
            ("return" | "enter", false, _) => self.enter(),
            _ => self.out.handled = false,
        }
        self.settle_lights();
    }

    fn select_all(&mut self) {
        self.selected = self.cards.iter().map(|card| card.server.id.clone()).collect();
        self.selected_link = None;
    }

    fn delete(&mut self) {
        if let Some(dir) = self.selected_link.clone() {
            let toast = format!("{} no longer controls {}", self.side(&dir.0, &dir.1), self.side(&dir.1, &dir.0));
            self.remove_where(|way| *way == dir, |_| toast, None);
            return;
        }
        if self.selected.is_empty() {
            self.out.handled = false;
            return;
        }
        let selected = self.selected.clone();
        let remove = |(from, to): &Dir| selected.contains(from) || selected.contains(to);
        self.remove_where(remove, |count| text::count_links("Removed", count), None);
    }

    fn escape(&mut self) {
        if self.keyboard.take().is_some() {
            return;
        }
        if self.gesture.is_some() {
            return self.cancel();
        }
        if self.tool != Tool::Pointer {
            self.tool = Tool::Pointer;
            return;
        }
        if self.selected.is_empty() && self.selected_link.is_none() && self.focus.is_none() {
            self.out.handled = false;
        }
        self.selected.clear();
        (self.selected_link, self.focus) = (None, None);
    }

    fn focus_step(&mut self, by: isize) {
        let count = self.cards.len() as isize;
        if count == 0 {
            return;
        }
        let next = match self.focus.as_deref().map(|id| self.index(id)) {
            Some(index) if index != usize::MAX => (index as isize + by).rem_euclid(count),
            _ if by < 0 => count - 1,
            _ => 0,
        };
        self.focus = Some(self.cards[next as usize].server.id.clone());
        self.keyboard = None;
    }

    /// The nearest card from `from` the way `way` points, not `except`.
    fn toward(&self, from: &str, way: Vec2, except: &[&str], linkable: bool) -> Option<String> {
        let origin = self.card(from)?.at.target();
        self.cards
            .iter()
            .filter(|card| card.server.id != from && !except.contains(&card.server.id.as_str()))
            .filter(|card| !linkable || card.linkable())
            .filter_map(|card| {
                let to = card.at.target() - origin;
                let along = to.dot(way);
                (along > 1e-6).then(|| (along + 2.0 * to.cross(way).abs(), card.server.id.clone()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    fn arrow(&mut self, way: Vec2) {
        if let Some(KeyLink { from, to }) = &self.keyboard {
            let at = to.clone().unwrap_or_else(|| from.clone());
            let next = self.toward(&at, way, &[from.as_str()], true);
            if let (Some(next), Some(keyboard)) = (next, self.keyboard.as_mut()) {
                keyboard.to = Some(next);
            }
            return;
        }
        let Some(focus) = self.focus.clone() else { return self.focus_step(1) };
        if let Some(next) = self.toward(&focus, way, &[], false) {
            self.focus = Some(next);
        }
    }

    fn enter(&mut self) {
        if let Some(KeyLink { from, to }) = self.keyboard.take() {
            if let Some(to) = to {
                self.link(&[from], &to);
            }
            return;
        }
        let Some(from) = self.focus.clone().filter(|id| self.linkable(id)) else {
            self.out.handled = false;
            return;
        };
        let origin = self.card(&from).map(|card| card.at.target()).unwrap_or_default();
        let to = self
            .cards
            .iter()
            .filter(|card| card.server.id != from && card.linkable())
            .min_by(|a, b| (a.at.target() - origin).hypot2().total_cmp(&(b.at.target() - origin).hypot2()))
            .map(|card| card.server.id.clone());
        self.keyboard = Some(KeyLink { from, to });
    }

    // Commands.

    pub fn command(&mut self, command: Command) {
        match command {
            Command::LinkAll => {
                let ids: Vec<String> = self.cards.iter().map(|card| card.server.id.clone()).collect();
                self.link_among(&ids, "Connected every server".to_owned());
            }
            Command::UnlinkAll => {
                self.remove_where(|_| true, |_| "Disconnected every server".to_owned(), None);
            }
            Command::LinkSelected => {
                let ids: Vec<String> = self.selected.iter().cloned().collect();
                let toast = format!("Connected {} servers", ids.iter().filter(|id| self.linkable(id)).count());
                self.link_among(&ids, toast);
            }
            Command::Arrange => self.arrange(),
            Command::ZoomIn => self.zoom_to(self.zoom.target * ZOOM_STEP),
            Command::ZoomOut => self.zoom_to(self.zoom.target / ZOOM_STEP),
            Command::ZoomReset => self.zoom_to(1.0),
            Command::Fit => self.fit(true),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::SelectAll => self.select_all(),
            Command::Clear => {
                self.selected.clear();
                (self.selected_link, self.keyboard) = (None, None);
            }
            Command::DismissToast => self.toast = None,
            Command::Tool { tool } => self.tool = if self.tool == tool { Tool::Pointer } else { tool },
            Command::SetDirection { a, b, direction } => self.set_direction(&a, &b, direction),
            Command::RemoveLink { a, b } => self.remove_pair(&a, &b),
            Command::SelectLink { a, b } => {
                let way = [(a.clone(), b.clone()), (b, a)].into_iter().find(|way| self.links.contains(way));
                if let Some(way) = way {
                    self.selected.clear();
                    self.selected_link = Some(way);
                }
            }
            Command::LinkTo { from, to } => {
                self.link(&[from], &to);
            }
            Command::LinkToAll { server } => {
                let others: Vec<String> = self
                    .cards
                    .iter()
                    .filter(|card| card.server.id != server)
                    .map(|card| card.server.id.clone())
                    .collect();
                let mut next = self.links.clone();
                if self.linkable(&server) {
                    for other in others.iter().filter(|other| self.linkable(other)) {
                        next.insert((server.clone(), other.clone()));
                        next.insert((other.clone(), server.clone()));
                    }
                }
                let toast = format!("Connected {} to every server", self.name(&server));
                self.commit_links(next, Some(toast), Some(Haptic::Link), true);
            }
            Command::UnlinkServer { server } => {
                self.unlink_server(&server, None);
            }
            Command::GroupSelected => self.group_selected(),
            Command::Ungroup { group } => self.ungroup(&group),
            Command::EditGroup { group } => self.out.edit_group = self.editing(&group, "Edit Group"),
            Command::SaveGroup { group, title, icon, removed } => self.save_group(&group, &title, &icon, &removed),
            Command::ServerSettings { server } => self.out.open_server = Some(server),
            Command::Focus { server } => {
                if self.card(&server).is_some() {
                    self.focus = Some(server);
                }
            }
        }
        self.settle_lights();
    }

    /// Makes the selected servers one group, out of any they were in, sharing the links any of them
    /// had with the servers outside it.
    fn group_selected(&mut self) {
        if !self.groups_selected() {
            return;
        }
        let mut members: Vec<String> = self.selected.iter().cloned().collect();
        members.sort_by_key(|id| self.index(id));
        let mut groups: Vec<ServerGroup> = self
            .groups
            .iter()
            .map(|group| ServerGroup {
                members: group.members.iter().filter(|id| !members.contains(id)).cloned().collect(),
                ..group.clone()
            })
            .collect();
        let id = uuid::Uuid::new_v4().to_string();
        groups.push(ServerGroup { id: id.clone(), name: String::new(), icon: String::new(), members: members.clone() });
        let before = self.snapshot();
        self.set_groups(groups);
        let shared: BTreeSet<Dir> = server_groups::shared(&self.links, &members)
            .into_iter()
            .filter(|dir| self.links.contains(dir) || (self.linkable(&dir.0) && self.linkable(&dir.1)))
            .collect();
        self.out.links |= self.set_links(shared, true);
        self.stack(&members, MEMBER_HEIGHT + MEMBER_GAP);
        self.make_room();
        self.record(before);
        self.out.groups = true;
        self.tool = Tool::Pointer;
        let names: Vec<String> = members.iter().map(|id| self.name(id)).collect();
        self.show_toast(format!("Grouped {}", server_groups::joined(&names)));
        self.out.edit_group = self.editing(&id, "New Group");
    }

    fn editing(&self, id: &str, title: &str) -> Option<EditGroup> {
        let group = self.group(id)?;
        Some(EditGroup {
            group: group.id.clone(),
            title: title.to_owned(),
            name: group.name.clone(),
            placeholder: self.members_label(group),
            icon: server_groups::icon(group).to_owned(),
            members: group
                .members
                .iter()
                .filter_map(|id| self.card(id))
                .map(|card| GroupMember {
                    id: card.server.id.clone(),
                    name: card.server.name.clone(),
                    icon: card.server.icon.clone(),
                })
                .collect(),
        })
    }

    fn members_label(&self, group: &ServerGroup) -> String {
        let names: Vec<String> = group.members.iter().map(|id| self.name(id)).collect();
        server_groups::joined(&names)
    }

    fn save_group(&mut self, id: &str, name: &str, icon: &str, removed: &[String]) {
        let Some(group) = self.group(id).cloned() else { return };
        let name = name.trim();
        let name = if name == self.members_label(&group) { "" } else { name };
        let icon = match auth_api::server_icon(icon) {
            Some(icon) => icon.to_owned(),
            None if icon == GROUP_ICON => String::new(),
            None => group.icon.clone(),
        };
        let kept: Vec<String> = group.members.iter().filter(|member| !removed.contains(member)).cloned().collect();
        let members = if kept.len() >= 2 { kept } else { group.members.clone() };
        let saved = ServerGroup { name: name.to_owned(), icon, members, ..group.clone() };
        if saved == group {
            return;
        }
        let before = self.snapshot();
        let groups = self.groups.iter().map(|kept| if kept.id == id { saved.clone() } else { kept.clone() }).collect();
        self.set_groups(groups);
        let left: Vec<String> =
            group.members.iter().filter(|member| !saved.members.contains(member)).cloned().collect();
        for server in &left {
            self.step_out(server, &saved);
        }
        self.record(before);
        self.out.groups = true;
        match left.as_slice() {
            [] => {}
            [server] => self.show_toast(format!("Removed {} from {}", self.name(server), self.group_label(&saved))),
            servers => self.show_toast(format!("Removed {} servers from {}", servers.len(), self.group_label(&saved))),
        }
    }

    fn ungroup(&mut self, id: &str) {
        let Some(group) = self.group(id).cloned() else { return };
        let before = self.snapshot();
        let groups = self.groups.iter().filter(|kept| kept.id != id).cloned().collect();
        self.set_groups(groups);
        self.stack(&group.members, geometry::CARD_HEIGHT + 2.0 * GRID);
        self.make_room();
        self.record(before);
        self.out.groups = true;
        self.show_toast(format!("Ungrouped {}", self.group_label(&group)));
    }

    fn arrange(&mut self) {
        let before = self.snapshot();
        self.lay_out();
        if self.snapshot().positions != before.positions {
            self.record(before);
        }
    }

    /// Moves the cards to where arranging puts them, and fits them.
    fn lay_out(&mut self) {
        let points = canvas_layout(self);
        for (card, point) in self.cards.iter_mut().zip(points) {
            card.at.to(point);
        }
        self.align(&self.ids(), false);
        self.out.map = true;
        self.fit(true);
    }

    /// Puts `ids` one under another, `pitch` apart, in a column from the highest of them.
    fn stack(&mut self, ids: &[String], pitch: f64) {
        let tops = ids.iter().filter_map(|id| self.card(id)).map(|card| card.at.target());
        let Some(top) = tops.min_by(|a, b| a.y.total_cmp(&b.y)) else { return };
        for (k, id) in ids.iter().enumerate() {
            if let Some(card) = self.card_mut(id) {
                card.at.to(Point::new(top.x, top.y + k as f64 * pitch));
            }
        }
        self.align(ids, false);
        self.out.map = true;
    }

    /// Takes `server`, which left `group`, out beside the group's frame, and closes the gap it left.
    fn step_out(&mut self, server: &str, group: &ServerGroup) {
        let Some(at) = self.card(server).map(|card| card.at.target()) else { return };
        self.stack(&group.members, if group.members.len() > 1 { MEMBER_HEIGHT + MEMBER_GAP } else { 0.0 });
        let beside = at.x + geometry::CARD_WIDTH + 2.0 * GROUP_PAD + 2.0 * GRID;
        if let Some(card) = self.card_mut(server) {
            card.at.to(on_grid(Point::new(beside, at.y)));
        }
        self.make_room();
    }

    /// Arranges the cards again when, where they are going, a card or a group's frame overlaps another.
    fn make_room(&mut self) {
        if self.crowded() {
            self.lay_out();
        }
    }

    /// The boxes arranging keeps apart, where the cards are going: each group's frame and each card
    /// outside a group.
    fn blocks(&self) -> Vec<Rect> {
        let rect = |card: &Card| Rect::from_center_size(card.at.target(), (geometry::CARD_WIDTH, card.height()));
        let frames = self.groups.iter().filter_map(|group| {
            group.members.iter().filter_map(|id| self.card(id)).map(rect).reduce(|a, b| a.union(b)).map(framed)
        });
        let loose = self.cards.iter().filter(|card| !card.grouped).map(rect);
        frames.chain(loose).collect()
    }

    fn crowded(&self) -> bool {
        let blocks = self.blocks();
        blocks.iter().enumerate().any(|(k, a)| blocks[k + 1..].iter().any(|b| a.intersect(*b).area() > 0.0))
    }

    // What the frame shows beside the scene.

    pub fn menu(&self, hit: &Hit, at: Point) -> Menu {
        let items = match hit {
            Hit::Card(id) | Hit::Handle { card: id } => match self.group_of(id) {
                Some(group) => self.group_menu(group),
                None => self.card_menu(id),
            },
            Hit::Link((a, b)) | Hit::End { dir: (a, b), .. } => self.link_menu(a, b),
            Hit::Group(group) | Hit::GroupSettings(group) => {
                self.group(group).map_or_else(Vec::new, |group| self.group_menu(group))
            }
            Hit::Background => vec![
                MenuItem::new("Connect All", Command::LinkAll).with("link"),
                MenuItem::new("Arrange", Command::Arrange).with("layout-grid"),
                MenuItem::new("Fit", Command::Fit).with("maximize"),
            ],
        };
        Menu { x: at.x, y: at.y, items }
    }

    fn card_menu(&self, id: &str) -> Vec<MenuItem> {
        let linkable = self.linkable(id);
        let others: Vec<MenuItem> = self
            .cards
            .iter()
            .filter(|card| card.server.id != id && card.linkable() && self.is_node(card))
            .map(|card| {
                let other = &card.server.id;
                let both = self.has(id, other) && self.has(other, id);
                MenuItem {
                    checked: both,
                    disabled: both || !linkable,
                    ..MenuItem::new(self.side(other, id), Command::LinkTo { from: id.to_owned(), to: other.clone() })
                }
            })
            .collect();
        let linked = self.links.iter().any(|(from, to)| from == id || to == id);
        let mut items = vec![
            MenuItem {
                disabled: !linkable || others.is_empty(),
                ..MenuItem::new("Connect to All", Command::LinkToAll { server: id.to_owned() }).with("link")
            },
            MenuItem {
                title: "Connect To".to_owned(),
                symbol: Some("link-2"),
                disabled: !linkable || others.is_empty(),
                children: others,
                ..MenuItem::default()
            },
            MenuItem {
                disabled: !linked,
                destructive: true,
                ..MenuItem::new("Disconnect All", Command::UnlinkServer { server: id.to_owned() }).with("unlink")
            },
            MenuItem::separator(),
        ];
        if self.selected.contains(id) && self.groups_selected() {
            items
                .extend([MenuItem::new("Group Selected", Command::GroupSelected).with("group"), MenuItem::separator()]);
        }
        items
            .push(MenuItem::new("Server Settings", Command::ServerSettings { server: id.to_owned() }).with("settings"));
        items
    }

    /// Whether the selected servers can become a group: two or more, not one group already.
    /// `ids` and the other members of their groups: a group is picked as one.
    fn with_groups(&self, ids: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        let together = |id: String| self.group_of(&id).map_or_else(|| vec![id.clone()], |group| group.members.clone());
        ids.into_iter().flat_map(together).collect()
    }

    fn groups_selected(&self) -> bool {
        let first = self.selected.iter().next().and_then(|id| self.group_of(id));
        let one_group = first.is_some_and(|group| {
            group.members.len() == self.selected.len() && self.selected.iter().all(|id| group.members.contains(id))
        });
        self.selected.len() >= 2 && !one_group
    }

    fn group_menu(&self, group: &ServerGroup) -> Vec<MenuItem> {
        let mut items = Vec::new();
        let picked = group.members.iter().all(|id| self.selected.contains(id));
        if picked && self.groups_selected() {
            items
                .extend([MenuItem::new("Group Selected", Command::GroupSelected).with("group"), MenuItem::separator()]);
        }
        let ungroup = MenuItem::new("Ungroup", Command::Ungroup { group: group.id.clone() }).with("ungroup");
        items.extend([
            MenuItem::new("Edit Group", Command::EditGroup { group: group.id.clone() }).with("pencil"),
            MenuItem { destructive: true, ..ungroup },
        ]);
        items
    }

    /// What assistive tech offers on a server, or on the group `id` is the end of: connecting it to
    /// each other server or group, and cutting its links.
    fn connect_actions(&self, id: &str) -> Vec<Action> {
        let mut actions: Vec<Action> = self
            .cards
            .iter()
            .filter(|other| self.linkable(id) && other.linkable() && self.is_node(other))
            .map(|other| &other.server.id)
            .filter(|other| !self.alongside(other, id) && !(self.has(id, other) && self.has(other, id)))
            .map(|other| Action {
                title: format!("Connect to {}", self.side(other, id)),
                command: Command::LinkTo { from: id.to_owned(), to: other.clone() },
            })
            .collect();
        if self.links.iter().any(|(from, to)| from == id || to == id) {
            actions.push(Action {
                title: "Disconnect All".to_owned(),
                command: Command::UnlinkServer { server: id.to_owned() },
            });
        }
        actions
    }

    /// The pair's ends in the order the servers came in.
    fn ordered(&self, a: &str, b: &str) -> (String, String) {
        if self.index(a) <= self.index(b) { (a.to_owned(), b.to_owned()) } else { (b.to_owned(), a.to_owned()) }
    }

    fn choices(&self, a: &str, b: &str) -> Vec<Choice> {
        let (name_a, name_b) = (self.name(a), self.name(b));
        [
            (Direction::AToB, format!("Only {name_a} controls {name_b}")),
            (Direction::Both, "Both ways".to_owned()),
            (Direction::BToA, format!("Only {name_b} controls {name_a}")),
        ]
        .into_iter()
        .map(|(direction, title)| Choice {
            direction,
            title,
            command: Command::SetDirection { a: a.to_owned(), b: b.to_owned(), direction },
        })
        .collect()
    }

    fn link_menu(&self, a: &str, b: &str) -> Vec<MenuItem> {
        let (a, b) = self.ordered(a, b);
        let current = self.direction(&a, &b);
        let mut items: Vec<MenuItem> = self
            .choices(&a, &b)
            .into_iter()
            .map(|choice| {
                let symbol = match choice.direction {
                    Direction::AToB => "arrow-right",
                    Direction::Both => "arrow-right-left",
                    _ => "arrow-left",
                };
                MenuItem {
                    checked: choice.direction == current,
                    ..MenuItem::new(choice.title, choice.command).with(symbol)
                }
            })
            .collect();
        items.push(MenuItem::separator());
        let remove = MenuItem::new("Disconnect", Command::RemoveLink { a, b }).with("unlink");
        items.push(MenuItem { destructive: true, ..remove });
        items
    }

    /// What the agents of `from` do on `to` now: agents, calls, last used.
    fn activity_of(&self, from: &str, to: &str) -> (u32, u32, Option<f64>) {
        let ways = self.ways(&(from.to_owned(), to.to_owned()));
        let on_a_way =
            |activity: &&Activity| ways.iter().any(|(from, to)| activity.from == *from && activity.to == *to);
        self.activity.iter().filter(on_a_way).fold((0, 0, None), |(agents, calls, last), activity| {
            let last = match (last, activity.last_used_at) {
                (Some(x), Some(y)) => Some(f64::max(x, y)),
                (x, y) => x.or(y),
            };
            (agents + activity.agents, calls + activity.calls, last)
        })
    }

    /// Whether the line from `from` to `to` is in use now, and how many agents (or else calls) use it.
    pub fn in_use(&self, from: &str, to: &str) -> bool {
        let (agents, calls, _) = self.activity_of(from, to);
        (agents > 0 || calls > 0) && self.has(from, to)
    }

    fn link_tip(&self, from: &str, to: &str) -> String {
        let (agents, _, last) = self.activity_of(from, to);
        let (from_name, to_name) = self.line_names(&(from.to_owned(), to.to_owned()));
        let mut parts = vec![text::controls(&from_name, &to_name, true, false)];
        if agents > 0 {
            parts.push(format!("{} now", text::agents(agents)));
        }
        if let Some(last) = last {
            parts.push(format!("last used {}", text::ago(self.now - last)));
        }
        parts.join(" · ")
    }

    fn tip(&self) -> Option<TipView> {
        if self.gesture.is_some() {
            return None;
        }
        let pointer = self.pointer?;
        let text = match self.hover.as_ref()? {
            Hit::Handle { .. } => "Drag to another server to connect them".to_owned(),
            _ if self.selected_link.is_some() => return None,
            Hit::Link((from, to)) => self.link_tip(from, to),
            Hit::End { dir: (from, to), input: true } => {
                format!("Drag to let {} command another server instead of {}", self.name(from), self.name(to))
            }
            Hit::End { dir: (from, to), input: false } => {
                format!("Drag to let another server command {} instead of {}", self.name(to), self.name(from))
            }
            _ => return None,
        };
        let at = self.tip_place(pointer, &text);
        Some(TipView { x: at.x, y: at.y, text })
    }

    /// Where a tip with `text` goes beside `pointer`, its top left corner: below and right of it,
    /// else below and left, above and right, above and left, further below or above step by step
    /// and slid sideways into the view, the first spot clear of every card and inside the view's
    /// free part; else below and right, kept inside.
    fn tip_place(&self, pointer: Point, text: &str) -> Point {
        let size = Vec2::new(text::width(text, TIP_SIZE, false) + 2.0 * TIP_PADDING, TIP_HEIGHT);
        let area = self.area();
        let cards: Vec<Rect> = self
            .cards
            .iter()
            .map(|card| {
                let rect = card.shape(0.0).rect();
                Rect::from_points(self.view_of(rect.origin()), self.view_of(Point::new(rect.x1, rect.y1)))
                    .inflate(4.0, 4.0)
            })
            .collect();
        let clear = |tip: Rect| {
            tip.x0 >= area.x0
                && tip.y0 >= area.y0
                && tip.x1 <= area.x1
                && tip.y1 <= area.y1
                && cards.iter().all(|card| card.intersect(tip).area() <= 0.0)
        };
        let inside = |x: f64| x.min(area.x1 - size.x).max(area.x0);
        for step in 0..8 {
            let out = step as f64 * 16.0;
            let (right, left) = (inside(pointer.x + TIP_AWAY.x), inside(pointer.x - TIP_AWAY.x - size.x));
            let (below, above) = (pointer.y + TIP_AWAY.y + out, pointer.y - TIP_AWAY.y - out - size.y);
            for corner in
                [Point::new(right, below), Point::new(left, below), Point::new(right, above), Point::new(left, above)]
            {
                if clear(Rect::from_origin_size(corner, size.to_size())) {
                    return corner;
                }
            }
        }
        let x = (pointer.x + TIP_AWAY.x).min(area.x1 - size.x).max(area.x0);
        let y = (pointer.y + TIP_AWAY.y).min(area.y1 - size.y).max(area.y0);
        Point::new(x, y)
    }

    fn cursor(&self) -> Cursor {
        match &self.gesture {
            Some(Gesture::Pan { .. } | Gesture::Drag { .. }) => return Cursor::Grabbing,
            Some(
                Gesture::Connect { .. }
                | Gesture::Reconnect { moved: true, .. }
                | Gesture::Cut { .. }
                | Gesture::Marquee { .. },
            ) => {
                return Cursor::Crosshair;
            }
            Some(Gesture::Press { pressed: Pressed::Card(_) | Pressed::Group(_) | Pressed::Background, .. }) => {
                return Cursor::Grabbing;
            }
            _ => {}
        }
        if self.space {
            return Cursor::Grab;
        }
        if self.tool == Tool::Cut {
            return Cursor::Crosshair;
        }
        match &self.hover {
            Some(Hit::Handle { .. }) => Cursor::Crosshair,
            Some(Hit::End { .. } | Hit::Link(_) | Hit::GroupSettings(_)) => Cursor::Pointer,
            Some(Hit::Card(id)) if !self.linkable(id) => Cursor::Default,
            Some(Hit::Card(_) | Hit::Group(_) | Hit::Background) => Cursor::Grab,
            None => Cursor::Default,
        }
    }

    fn toolbar(&self, lines: &[Line]) -> Toolbar {
        let item = |command: Command, title: &str, symbol: &'static str, enabled: bool, group: u8| ToolbarItem {
            command,
            title: title.to_owned(),
            symbol,
            enabled,
            selected: None,
            group,
        };
        let linkable: Vec<&Card> = self.cards.iter().filter(|card| card.linkable()).collect();
        let pairs = linkable.len() * linkable.len().saturating_sub(1);
        let mut items = Vec::new();
        let selected = self.selected.iter().filter(|id| self.linkable(id)).count();
        if selected >= 2 {
            items.push(item(Command::LinkSelected, "Connect selected", "link-2", true, 0));
        }
        if self.groups_selected() {
            items.push(item(Command::GroupSelected, "Group selected", "group", true, 0));
        }
        let selected_group = self.selected.iter().next().and_then(|id| self.group_of(id)).filter(|group| {
            group.members.len() == self.selected.len() && self.selected.iter().all(|id| group.members.contains(id))
        });
        if let Some(group) = selected_group {
            items.push(item(Command::EditGroup { group: group.id.clone() }, "Edit group", "pencil", true, 0));
            items.push(item(Command::Ungroup { group: group.id.clone() }, "Ungroup", "ungroup", true, 0));
        }
        items.push(item(Command::LinkAll, "Connect all", "link", self.links.len() < pairs, 0));
        items.push(item(Command::UnlinkAll, "Disconnect all", "unlink", !self.links.is_empty(), 0));
        items.push(item(Command::Arrange, "Arrange", "layout-grid", self.cards.len() >= 2, 0));
        if !self.touch {
            items.push(item(Command::ZoomOut, "Zoom out", "zoom-out", self.zoom.target > self.zoom_floor() + 1e-6, 1));
            items.push(item(Command::ZoomIn, "Zoom in", "zoom-in", self.zoom.target < ZOOM_MAX - 1e-6, 1));
        }
        items.push(item(Command::Fit, "Fit", "maximize", !self.cards.is_empty(), 1));
        if self.touch {
            let select = item(Command::Tool { tool: Tool::Select }, "Select", "square-dashed-mouse-pointer", true, 2);
            items.push(ToolbarItem { selected: Some(self.tool == Tool::Select), ..select });
        }
        items.push(item(Command::Undo, "Undo", "undo-2", !self.undo.is_empty(), 3));
        items.push(item(Command::Redo, "Redo", "redo-2", !self.redo.is_empty(), 3));
        let link = self.selected_link.as_ref().filter(|_| self.gesture.is_none()).and_then(|(a, b)| {
            let (a, b) = self.line_of(&(a.clone(), b.clone()));
            let line = lines.iter().find(|line| line.from == a && line.to == b)?;
            let at = self.link_bar_point(&line.route);
            let (a, b) = self.ordered(&a, &b);
            let (a_name, b_name) = self.line_names(&(a.clone(), b.clone()));
            Some(LinkBar {
                a_name,
                b_name,
                direction: self.direction(&a, &b),
                choices: self.choices(&a, &b),
                remove: Command::RemoveLink { a: a.clone(), b: b.clone() },
                a,
                b,
                x: at.x,
                y: at.y,
            })
        });
        Toolbar { items, link }
    }

    /// Where the selected link's bar is centred: beside the link's middle, clear of it: above or
    /// below a link that runs across, right or left of one that runs up and down, then the other
    /// two, further out while every spot covers a card or leaves the view; else the spot that
    /// covers least, kept inside the view.
    fn link_bar_point(&self, route: &Route) -> Point {
        let area = self.area();
        let half = LINK_BAR / 2.0;
        let (middle, way) = route.middle();
        let middle = self.view_of(middle);
        let centred = |value: f64, low: f64, high: f64| match high - low > 0.0 {
            true => value.clamp(low, high),
            false => (low + high) / 2.0,
        };
        let x = centred(middle.x, area.x0 + half.x, area.x1 - half.x);
        let y = centred(middle.y, area.y0 + half.y, area.y1 - half.y);
        let samples: Vec<Point> =
            (0..=32).map(|i| self.view_of(route.point(i as f64 / 32.0))).chain([middle]).collect();
        let across: Vec<f64> = samples.iter().filter(|p| (p.x - x).abs() <= half.x).map(|p| p.y).collect();
        let down: Vec<f64> = samples.iter().filter(|p| (p.y - y).abs() <= half.y).map(|p| p.x).collect();
        let least = |values: &[f64]| values.iter().copied().fold(f64::MAX, f64::min);
        let most = |values: &[f64]| values.iter().copied().fold(f64::MIN, f64::max);
        let (top, bottom, left, right) = (least(&across), most(&across), least(&down), most(&down));
        let reach = LINK_BAR_CLEARANCE;
        let spot = |side: usize, out: f64| match side {
            0 => Point::new(x, top - reach - half.y - out),
            1 => Point::new(x, bottom + reach + half.y + out),
            2 => Point::new(right + reach + half.x + out, y),
            _ => Point::new(left - reach - half.x - out, y),
        };
        let sides = if way.y.abs() > way.x.abs() { [2, 3, 0, 1] } else { [0, 1, 2, 3] };
        let cards: Vec<Rect> = self
            .cards
            .iter()
            .map(|card| {
                let rect = card.shape(0.0).rect();
                Rect::from_points(self.view_of(rect.origin()), self.view_of(Point::new(rect.x1, rect.y1)))
                    .inflate(reach, reach)
            })
            .collect();
        let inside = area.inset(-reach);
        let covered = |at: Point| {
            let bar = Rect::from_center_size(at, LINK_BAR.to_size());
            let outside = bar.area() - bar.intersect(inside).area();
            outside + cards.iter().map(|card| card.intersect(bar).area()).sum::<f64>()
        };
        let mut best = (f64::MAX, Point::new(x, y));
        for step in 0..12 {
            for side in sides {
                let at = spot(side, step as f64 * 24.0);
                let cover = covered(at);
                if cover <= 0.0 {
                    return at;
                }
                if cover < best.0 {
                    best = (cover, at);
                }
            }
        }
        let at = best.1;
        Point::new(centred(at.x, area.x0 + half.x, area.x1 - half.x), centred(at.y, area.y0 + half.y, area.y1 - half.y))
    }

    fn accessibility(&self, lines: &[Line]) -> Vec<Element> {
        let zoom = self.zoom.value;
        let frame = |rect: Rect| {
            let origin = self.view_of(rect.origin());
            [origin.x, origin.y, rect.width() * zoom, rect.height() * zoom]
        };
        let mut elements: Vec<Element> = self
            .cards
            .iter()
            .map(|card| {
                let id = &card.server.id;
                let actions = if card.grouped { Vec::new() } else { self.connect_actions(id) };
                Element {
                    id: format!("server:{id}"),
                    label: card.server.name.clone(),
                    value: self.status(card),
                    frame: frame(card.shape(0.0).rect()),
                    actions,
                }
            })
            .collect();
        for group in &self.groups {
            let Some(rect) = self.group_rect(group) else { continue };
            let mut actions =
                self.group_end(&group.id).map_or_else(Vec::new, |end| self.connect_actions(&end.server.id));
            actions.extend([
                Action { title: "Edit Group".to_owned(), command: Command::EditGroup { group: group.id.clone() } },
                Action { title: "Ungroup".to_owned(), command: Command::Ungroup { group: group.id.clone() } },
            ]);
            elements.push(Element {
                id: format!("group:{}", group.id),
                label: self.group_label(group),
                value: "Server group".to_owned(),
                frame: frame(rect),
                actions,
            });
            let Some(settings) = self.group_settings(group) else { continue };
            elements.push(Element {
                id: format!("group-settings:{}", group.id),
                label: "Group settings".to_owned(),
                value: String::new(),
                frame: frame(settings),
                actions: vec![Action {
                    title: "Edit Group".to_owned(),
                    command: Command::EditGroup { group: group.id.clone() },
                }],
            });
        }
        for line in lines {
            let (from, to) = line.dir();
            let (a, b) = self.ordered(&from, &to);
            let other_way = match self.has(&to, &from) {
                true => Action {
                    title: "Make One Way".to_owned(),
                    command: Command::SetDirection {
                        a: a.clone(),
                        b: b.clone(),
                        direction: if a == from { Direction::AToB } else { Direction::BToA },
                    },
                },
                false => Action {
                    title: "Make Two Ways".to_owned(),
                    command: Command::SetDirection { a: a.clone(), b: b.clone(), direction: Direction::Both },
                },
            };
            let remove = match self.has(&to, &from) {
                true => Command::SetDirection {
                    a: a.clone(),
                    b: b.clone(),
                    direction: if a == to { Direction::AToB } else { Direction::BToA },
                },
                false => Command::RemoveLink { a: a.clone(), b: b.clone() },
            };
            elements.push(Element {
                id: format!("link:{from}:{to}"),
                label: {
                    let (from_name, to_name) = self.line_names(&(from.clone(), to.clone()));
                    text::controls(&from_name, &to_name, true, false)
                },
                value: self.link_tip(&from, &to),
                frame: frame(line.route.bounds()),
                actions: vec![other_way, Action { title: "Disconnect".to_owned(), command: remove }],
            });
        }
        if let Some(Gesture::Connect { target: Some(Target { pills, .. }), .. }) = &self.gesture {
            for (id, label, pill) in [("one_way", ONE_WAY, pills.one_way), ("both_ways", BOTH_WAYS, pills.both_ways)] {
                let (id, label, value) = (id.to_owned(), label.to_owned(), String::new());
                elements.push(Element { id, label, value, frame: frame(pill), actions: Vec::new() });
            }
        }
        elements
    }

    pub fn status(&self, card: &Card) -> String {
        let server = &card.server;
        let offline_for = server.offline_since.map(|since| (self.now - since).max(0.0));
        text::status(server.capable, server.online, server.off, server.agents, offline_for)
    }

    pub fn pairs(&self) -> Vec<PairRow> {
        let linkable: Vec<&Card> = self.cards.iter().filter(|card| card.linkable()).collect();
        let mut rows = Vec::new();
        for (i, a) in linkable.iter().enumerate() {
            for b in &linkable[i + 1..] {
                let (a_id, b_id) = (&a.server.id, &b.server.id);
                let (a_to_b, b_to_a) = (self.in_use(a_id, b_id), self.in_use(b_id, a_id));
                rows.push(PairRow {
                    a: a_id.clone(),
                    b: b_id.clone(),
                    a_name: a.server.name.clone(),
                    b_name: b.server.name.clone(),
                    direction: self.direction(a_id, b_id),
                    in_use: a_to_b || b_to_a,
                });
            }
        }
        rows
    }

    pub fn hint(&self) -> Option<Hint> {
        if self.cards.len() < 2 {
            return Some(Hint { text: "Add another server to connect them".to_owned(), empty: true });
        }
        if self.cards.iter().filter(|card| card.linkable()).count() < 2 {
            return Some(Hint { text: "Update your servers to connect them".to_owned(), empty: false });
        }
        if self.ghost_ends().is_none() {
            return Some(Hint { text: "Add another server to connect the group to".to_owned(), empty: false });
        }
        let busy = !matches!(self.gesture, None | Some(Gesture::Press { .. }));
        (self.links.is_empty() && !busy)
            .then(|| Hint { text: "Drag between servers to connect them".to_owned(), empty: false })
    }

    /// The two cards the ghost arc runs between while nothing is linked.
    pub fn ghost(&self) -> Option<(&Card, &Card)> {
        if !self.links.is_empty() || self.gesture.is_some() || self.keyboard.is_some() {
            return None;
        }
        self.ghost_ends()
    }

    /// Two linkable cards that could be linked: not in one group.
    fn ghost_ends(&self) -> Option<(&Card, &Card)> {
        let mut linkable = self.cards.iter().filter(|card| card.linkable());
        let first = linkable.next()?;
        Some((first, linkable.find(|card| !self.alongside(&card.server.id, &first.server.id))?))
    }

    fn animating(&self) -> bool {
        let springs = self.pan.moving()
            || self.zoom.moving()
            || self
                .cards
                .iter()
                .any(|card| card.at.moving() || card.lift.moving() || card.ring.moving() || card.socket.moving());
        let gesture = match &self.gesture {
            Some(Gesture::Connect { end, .. } | Gesture::Reconnect { end, .. }) => end.moving(),
            Some(Gesture::Press { touch: true, .. }) => true,
            _ => false,
        };
        let pulsing = self.cards.iter().any(|card| card.server.online && card.server.agents > 0);
        let dots =
            !self.reduce_motion && (!self.links.is_empty() || matches!(self.gesture, Some(Gesture::Connect { .. })));
        springs
            || gesture
            || pulsing
            || dots
            || self.ghost().is_some()
            || !self.draws.is_empty()
            || !self.fades.is_empty()
            || self.retract.is_some()
            || self.trail.is_some()
    }

    fn changes(&mut self) -> Option<Changes> {
        let out = &mut self.out;
        if !out.links && !out.map && !out.groups {
            return None;
        }
        let links = std::mem::take(&mut out.links)
            .then(|| self.links.iter().map(|(from, to)| ServerLink { from: from.clone(), to: to.clone() }).collect());
        let map = std::mem::take(&mut out.map).then(|| {
            self.map_changed_at = self.now.max(self.map_changed_at + 1e-3);
            let positions = self
                .cards
                .iter()
                .map(|card| {
                    let at = card.at.target();
                    (card.server.id.clone(), [(at.x * 100.0).round() / 100.0, (at.y * 100.0).round() / 100.0])
                })
                .collect();
            ServerMap { positions, changed_at: self.map_changed_at }
        });
        let groups = std::mem::take(&mut out.groups).then(|| self.groups.clone());
        Some(Changes { links, map, groups })
    }

    /// The answer to the client: everything it shows now, and what happened once.
    pub fn frame(&mut self, id: u64) -> Frame {
        let changes = self.changes();
        let out = std::mem::take(&mut self.out);
        let mut cards: Vec<String> = self.selected.iter().cloned().collect();
        cards.sort_by_key(|id| self.index(id));
        let lines = self.lines();
        Frame {
            id,
            scene: super::draw::scene(self, &lines),
            animating: self.animating(),
            cursor: self.cursor(),
            haptic: out.haptic,
            toolbar: self.toolbar(&lines),
            menu: out.menu,
            tip: self.tip(),
            toast: self.toast.as_ref().map(|(toast, _)| toast.clone()),
            changes,
            accessibility: self.accessibility(&lines),
            pairs: self.pairs(),
            hint: self.hint(),
            open_server: out.open_server,
            edit_group: out.edit_group,
            handled: out.handled,
            zoom: self.zoom.value,
            tool: self.tool,
            selection: Selection {
                cards,
                link: self.selected_link.as_ref().map(|(a, b)| {
                    let (a, b) = self.ordered(a, b);
                    [a, b]
                }),
            },
        }
    }
}
