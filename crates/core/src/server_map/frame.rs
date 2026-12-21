//! What every answer carries to the client: the scene to paint and what it shows natively beside it.

use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::ServerMap;
use serde::{Deserialize, Serialize};

use crate::render::openui::canvas::Scene;
use crate::server_groups::ServerGroup;

#[derive(Serialize, Clone, Debug)]
pub struct Frame {
    pub id: u64,
    pub scene: Scene,
    /// Send `tick` on the next display frame.
    pub animating: bool,
    pub cursor: Cursor,
    pub haptic: Option<Haptic>,
    pub toolbar: Toolbar,
    /// Show it now, at the pointer; it comes once.
    pub menu: Option<Menu>,
    pub tip: Option<TipView>,
    pub toast: Option<Toast>,
    /// What the user committed, for the core: `SetServerLinks`, `SetServerMap` and the groups'
    /// preference.
    pub changes: Option<Changes>,
    pub accessibility: Vec<Element>,
    pub pairs: Vec<PairRow>,
    pub hint: Option<Hint>,
    /// Open this server's settings.
    pub open_server: Option<String>,
    /// Ask for this group's name and icon, and send them back with `save_group`; it comes once.
    pub edit_group: Option<EditGroup>,
    /// A key the canvas used, which goes no further.
    pub handled: bool,
    pub zoom: f64,
    pub tool: Tool,
    pub selection: Selection,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Cursor {
    Default,
    Pointer,
    Grab,
    Grabbing,
    Crosshair,
    NotAllowed,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Haptic {
    /// A line snapped to a card.
    Snap,
    /// A link was made.
    Link,
    /// Links were cut.
    Cut,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    #[default]
    Pointer,
    /// Drags cut the links they cross (touch's scissors).
    Cut,
    /// Taps add cards to the selection or take them out of it, and drags on the background draw a
    /// marquee: touch's Shift.
    Select,
}

/// Which way a pair of servers is linked, `a` and `b` in the order the servers came in.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    AToB,
    Both,
    BToA,
    Off,
}

/// What the toolbar, the menus, the link bar and accessibility actions send back as `command`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Command {
    LinkAll,
    UnlinkAll,
    LinkSelected,
    Arrange,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fit,
    Undo,
    Redo,
    SelectAll,
    Clear,
    DismissToast,
    Tool {
        tool: Tool,
    },
    SetDirection {
        a: String,
        b: String,
        direction: Direction,
    },
    RemoveLink {
        a: String,
        b: String,
    },
    SelectLink {
        a: String,
        b: String,
    },
    LinkTo {
        from: String,
        to: String,
    },
    LinkToAll {
        server: String,
    },
    UnlinkServer {
        server: String,
    },
    /// The selected servers become one group, which share their links.
    GroupSelected,
    Ungroup {
        group: String,
    },
    /// Asks for the group's name, icon and members.
    EditGroup {
        group: String,
    },
    /// Names the group, or calls it by its members' names when `title` is blank, sets its icon and
    /// takes the `removed` servers out of it, as long as two stay.
    SaveGroup {
        group: String,
        title: String,
        icon: String,
        #[serde(default)]
        removed: Vec<String>,
    },
    ServerSettings {
        server: String,
    },
    Focus {
        server: String,
    },
}

/// The bar floating at the bottom of the canvas, and the one over a selected link.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Toolbar {
    pub items: Vec<ToolbarItem>,
    pub link: Option<LinkBar>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ToolbarItem {
    pub command: Command,
    pub title: String,
    /// A Lucide icon's name.
    pub symbol: &'static str,
    pub enabled: bool,
    /// A toggle's state; None for a button.
    pub selected: Option<bool>,
    /// Items of one group sit together, a divider between groups.
    pub group: u8,
}

/// The bar of the selected link, about 330 × 36 points at any zoom, centred on (`x`, `y`) in the
/// view, clear of the cards: a segmented control of `choices` and a remove button.
#[derive(Serialize, Clone, Debug)]
pub struct LinkBar {
    pub a: String,
    pub b: String,
    /// The two servers' names, either side of the segmented control.
    pub a_name: String,
    pub b_name: String,
    pub x: f64,
    pub y: f64,
    pub direction: Direction,
    pub choices: Vec<Choice>,
    pub remove: Command,
}

#[derive(Serialize, Clone, Debug)]
pub struct Choice {
    pub direction: Direction,
    /// For accessibility and the tooltip: "Only studio controls workshop", "Both ways".
    pub title: String,
    pub command: Command,
}

/// A context menu at (`x`, `y`) in the view.
#[derive(Serialize, Clone, Debug)]
pub struct Menu {
    pub x: f64,
    pub y: f64,
    pub items: Vec<MenuItem>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct MenuItem {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// A Lucide icon's name, shown beside the title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<Command>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub destructive: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub separator: bool,
    /// A submenu.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    pub fn new(title: impl Into<String>, command: Command) -> MenuItem {
        MenuItem { title: title.into(), command: Some(command), ..MenuItem::default() }
    }

    pub fn with(self, symbol: &'static str) -> MenuItem {
        MenuItem { symbol: Some(symbol), ..self }
    }

    pub fn separator() -> MenuItem {
        MenuItem { separator: true, ..MenuItem::default() }
    }
}

/// A tooltip whose top left corner is at (`x`, `y`) in the view.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct TipView {
    pub x: f64,
    pub y: f64,
    pub text: String,
}

/// A group to name, give an icon and take servers out of. `name` is its own, blank while it is
/// called by its members' names, `placeholder`.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct EditGroup {
    pub group: String,
    pub title: String,
    pub name: String,
    pub placeholder: String,
    pub icon: String,
    pub members: Vec<GroupMember>,
}

/// A server in a group, as its sheet lists it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub icon: String,
}

/// Shown for `seconds` from when its `id` first comes; `undo` offers Undo (`command` `undo`).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub undo: bool,
    pub seconds: f64,
}

#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<ServerLink>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map: Option<ServerMap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<ServerGroup>>,
}

/// A card or a link as assistive technologies see it, its frame in the view.
#[derive(Serialize, Clone, Debug)]
pub struct Element {
    pub id: String,
    pub label: String,
    pub value: String,
    pub frame: [f64; 4],
    pub actions: Vec<Action>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Action {
    pub title: String,
    pub command: Command,
}

/// A row of the phone's list: a pair of servers that can link, and which way they are.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct PairRow {
    pub a: String,
    pub b: String,
    pub a_name: String,
    pub b_name: String,
    pub direction: Direction,
    pub in_use: bool,
}

/// A line the client shows over the canvas; with `empty`, in place of it.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Hint {
    pub text: String,
    pub empty: bool,
}

#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct Selection {
    pub cards: Vec<String>,
    pub link: Option<[String; 2]>,
}
