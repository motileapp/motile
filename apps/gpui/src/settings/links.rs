//! The links between the account's servers, in Settings > Servers: a canvas of their cards and the
//! arcs between them. The core's engine (`server_map`) owns its geometry, gestures, springs and
//! history; this view hands it the pointer, the wheel, pinches and keys, ticks it while it moves,
//! paints its scene and draws what it asks for beside it from the UI kit: the toolbar, the bar of a
//! selected link, menus, tips and the toast. What the user commits goes to the core.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::openui::canvas::Scene;
use motile_core::server_groups::ServerGroup;
use motile_core::server_map::server_map_json;
use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::ServerMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::group_sheet::{EditGroup, GroupSheet};
use crate::countdown::Countdown;
use crate::store::Store;
use crate::store::settings::SettingsSection;
use crate::theme::{self, ControlSize, Radius, Surface, TextSize, colors};
use crate::transcript::canvas::{Palette, Prepared, learn_icons, paint_scene};
use crate::ui::control::Segmented;
use crate::ui::menu::{Menu, MenuIcon};
use crate::ui::modal::present_sheet;
use crate::ui::parts::{hidden_sides, with_side_fades};
use crate::ui::swipe_away::{self, EXIT, SwipeAway, TRAVEL};
use crate::ui::{ActionButton, popover_card};

/// How tall the canvas is, and the line that stands in for it with fewer than two servers.
const HEIGHT: f32 = 440.;
const EMPTY_HEIGHT: f32 = 96.;
/// The room around the controls of a floating bar, and between the bars and the canvas's edge.
const BAR_INSET: f32 = 4.;
const BAR_MARGIN: f32 = 12.;
const BAR_RADIUS: f32 = Radius::LG;
/// The preview's corners, which its expand button is concentric with.
const PREVIEW_RADIUS: f32 = Radius::XL;
/// The toolbar's height: a regular control, the room around it and its border.
const TOOLBAR_HEIGHT: f32 = ControlSize::Regular.height() + BAR_INSET * 2. + 2.;
/// As wide as the bar of a link may be, which is laid out centred in this room.
const LINK_BAR_ROOM: f32 = 520.;
/// How wide a server's name in the bar of a link may be before it is cut short.
const LINK_BAR_NAME: f32 = 140.;
/// A tip's height, which the engine places it by.
const TIP_HEIGHT: f32 = 26.;
/// Wheel lines in points.
const LINE: f32 = 20.;

thread_local! {
    /// The canvas on screen, which takes the keys while it has the keyboard.
    static SHOWN: RefCell<Option<WeakEntity<LinksCanvas>>> = const { RefCell::new(None) };
    /// The canvas took the last Esc, so it doesn't also close the settings.
    static TOOK_ESCAPE: Cell<bool> = const { Cell::new(false) };
}

/// What the engine answers, as far as this view uses it.
#[derive(Deserialize, Default)]
struct Frame {
    id: u64,
    #[serde(default)]
    scene: Scene,
    #[serde(default)]
    animating: bool,
    #[serde(default)]
    cursor: String,
    #[serde(default)]
    toolbar: Toolbar,
    #[serde(default)]
    menu: Option<FrameMenu>,
    #[serde(default)]
    tip: Option<Tip>,
    #[serde(default)]
    toast: Option<Toast>,
    #[serde(default)]
    changes: Option<Changes>,
    #[serde(default)]
    hint: Option<Hint>,
    #[serde(default)]
    open_server: Option<String>,
    #[serde(default)]
    edit_group: Option<EditGroup>,
    #[serde(default)]
    handled: bool,
    #[serde(default)]
    accessibility: Vec<Element>,
}

/// A card or a link as assistive technologies see it.
#[derive(Deserialize, Clone)]
struct Element {
    id: String,
    label: String,
    value: String,
    frame: [f32; 4],
    #[serde(default)]
    actions: Vec<ElementAction>,
}

#[derive(Deserialize, Clone)]
struct ElementAction {
    title: String,
}

#[derive(Deserialize, Clone, Default)]
struct Toolbar {
    #[serde(default)]
    items: Vec<ToolbarItem>,
    #[serde(default)]
    link: Option<LinkBar>,
}

#[derive(Deserialize, Clone)]
struct ToolbarItem {
    command: Value,
    title: String,
    symbol: String,
    enabled: bool,
    selected: Option<bool>,
    group: u8,
}

#[derive(Deserialize, Clone)]
struct LinkBar {
    x: f32,
    y: f32,
    #[serde(default)]
    a_name: String,
    #[serde(default)]
    b_name: String,
    direction: String,
    choices: Vec<Choice>,
    remove: Value,
}

#[derive(Deserialize, Clone)]
struct Choice {
    direction: String,
    title: String,
    command: Value,
}

#[derive(Deserialize)]
struct FrameMenu {
    x: f32,
    y: f32,
    items: Vec<MenuEntry>,
}

#[derive(Deserialize)]
struct MenuEntry {
    #[serde(default)]
    title: String,
    /// A Lucide icon's name, shown beside the title.
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    command: Option<Value>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    checked: bool,
    #[serde(default)]
    separator: bool,
    #[serde(default)]
    children: Vec<MenuEntry>,
}

#[derive(Deserialize, Clone)]
struct Tip {
    x: f32,
    y: f32,
    text: String,
}

#[derive(Deserialize, Clone)]
struct Toast {
    id: u64,
    text: String,
    undo: bool,
    seconds: f64,
}

#[derive(Deserialize)]
struct Changes {
    #[serde(default)]
    links: Option<Vec<ServerLink>>,
    #[serde(default)]
    map: Option<ServerMap>,
    #[serde(default)]
    groups: Option<Vec<ServerGroup>>,
}

#[derive(Deserialize, Clone)]
struct Hint {
    text: String,
    empty: bool,
}

/// What the last frame asked to be shown until the next one.
#[derive(Default)]
struct Shown {
    animating: bool,
    cursor: CursorStyle,
    toolbar: Toolbar,
    tip: Option<Tip>,
    hint: Option<Hint>,
    accessibility: Vec<Element>,
}

/// What the canvas was last given: the size of its view, the appearance, whether the system asks
/// for less motion, and the servers, links, groups, places and activity, each as the engine takes it.
#[derive(Default, PartialEq)]
struct Given {
    size: (f32, f32),
    full_screen: bool,
    scale: f32,
    dark: bool,
    still: bool,
    servers: Value,
    links: Value,
    groups: Value,
    map: Value,
    activity: Value,
}

impl Given {
    /// The op that gives the canvas what changed since `before`, always with the places, as a group
    /// or a server may come after its own.
    fn update_since(&self, before: &Given) -> Option<Value> {
        let mut update = json!({ "op": "update" });
        for (key, now, before) in [
            ("servers", &self.servers, &before.servers),
            ("links", &self.links, &before.links),
            ("groups", &self.groups, &before.groups),
            ("map", &self.map, &before.map),
            ("activity", &self.activity, &before.activity),
        ] {
            if now != before {
                update[key] = now.clone();
            }
        }
        if update.as_object()?.len() == 1 {
            return None;
        }
        update["map"] = self.map.clone();
        Some(update)
    }
}

pub struct LinksCanvas {
    store: Entity<Store>,
    /// The engine's canvas, once it is open.
    id: Option<u64>,
    clock: Instant,
    focus: FocusHandle,
    /// Where the canvas was painted last, in the window.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Some of it was on screen when it was painted last.
    visible: Rc<Cell<bool>>,
    given: Given,
    shown: Shown,
    prepared: Option<Arc<Prepared>>,
    /// The button a press on it began with, whose drag and release are its own wherever they go.
    pressed: Option<MouseButton>,
    hovering: bool,
    /// It lies over the whole window.
    full_screen: bool,
    /// A press in the full screen canvas's top bar that moves the window once it drags.
    moving: Rc<Cell<bool>>,
    toast: Option<Toast>,
    toast_id: u64,
    toast_countdown: Countdown<LinksCanvas>,
    /// The toolbar's tools, which scroll where they don't all fit.
    tools_scroll: ScrollHandle,
    /// A group's name and icon, which the engine asked for.
    group_sheet: Option<Entity<GroupSheet>>,
    _subscription: Subscription,
}

impl LinksCanvas {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.background_spawn(async { learn_icons() }).detach();
        let subscription = cx.observe(&store, |canvas, _, cx| canvas.follow(cx));
        let canvas = Self {
            store,
            id: None,
            clock: Instant::now(),
            focus: cx.focus_handle(),
            bounds: Rc::default(),
            visible: Rc::new(Cell::new(true)),
            given: Given::default(),
            shown: Shown::default(),
            prepared: None,
            pressed: None,
            hovering: false,
            full_screen: false,
            moving: Rc::default(),
            toast: None,
            toast_id: 0,
            toast_countdown: Countdown::default(),
            tools_scroll: ScrollHandle::new(),
            group_sheet: None,
            _subscription: subscription,
        };
        let weak = cx.weak_entity();
        SHOWN.with_borrow_mut(|shown| *shown = Some(weak));
        canvas
    }

    /// Asks the engine, the canvas's id and the clock added to `op`.
    fn ask(&self, mut op: Value) -> Option<Frame> {
        op["time"] = json!(self.clock.elapsed().as_secs_f64());
        if let Some(id) = self.id {
            op["id"] = json!(id);
        }
        let answer = server_map_json(&op.to_string());
        match serde_json::from_str::<Frame>(&answer) {
            Ok(frame) => Some(frame).filter(|frame| frame.id != 0),
            Err(error) => {
                let start: String = answer.chars().take(1000).collect();
                tracing::warn!("the links canvas's frame can't be read: {error}: {start}");
                None
            }
        }
    }

    /// Asks the engine and shows what it answers.
    fn run(&mut self, op: Value, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let Some(frame) = self.ask(op) else { return false };
        self.apply(frame, window, cx)
    }

    /// Sends the engine a command a bar, a menu or the toast carries.
    fn command(&mut self, command: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.run(json!({ "op": "command", "command": command }), Some(window), cx);
    }

    /// Takes in a frame: what it commits goes to the core, what it shows once is shown, and its
    /// scene is made ready to paint. Whether the canvas used what it answered, for a key.
    fn apply(&mut self, frame: Frame, mut window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        self.id = Some(frame.id);
        if let Some(changes) = frame.changes {
            self.store.update(cx, |store, _| {
                if let Some(links) = changes.links {
                    store.set_server_links(links);
                }
                if let Some(map) = changes.map {
                    store.set_server_map(map);
                }
                if let Some(groups) = changes.groups {
                    store.set_server_groups(&groups);
                }
            });
        }
        if let Some(server) = frame.open_server {
            self.store.update(cx, |store, cx| {
                store.open_settings(SettingsSection::Servers, Some(server_target(&server)));
                cx.notify();
            });
        }
        if let (Some(edit), Some(window)) = (frame.edit_group, window.as_deref_mut()) {
            let canvas = cx.weak_entity();
            self.group_sheet = Some(cx.new(|cx| GroupSheet::new(canvas, edit, window, cx)));
        }
        if let (Some(menu), Some(window)) = (frame.menu, window.as_deref_mut()) {
            let at = self.bounds.get().origin + point(px(menu.x), px(menu.y));
            menu_of(&menu.items, cx.weak_entity()).show(at, window, cx);
        }
        self.show_toast(frame.toast, cx);
        let was = chosen_tool(&self.shown.toolbar.items);
        let chosen = chosen_tool(&frame.toolbar.items).filter(|chosen| Some(*chosen) != was);
        if let (Some(chosen), Some(window)) = (chosen, window) {
            let tools = self.tools_scroll.clone();
            let child = tool_child(&frame.toolbar.items, chosen);
            cx.on_next_frame(window, move |_, _, cx| {
                centre_child(&tools, child);
                cx.notify();
            });
        }
        self.shown = Shown {
            animating: frame.animating,
            cursor: cursor(&frame.cursor),
            toolbar: frame.toolbar,
            tip: frame.tip,
            hint: frame.hint,
            accessibility: frame.accessibility,
        };
        self.prepared = Some(Arc::new(Prepared::new(frame.scene)));
        cx.notify();
        frame.handled
    }

    pub fn close_group_sheet(&mut self, cx: &mut Context<Self>) {
        self.group_sheet = None;
        cx.notify();
    }

    /// Saves what the group's sheet says, and closes it.
    pub fn save_group(&mut self, command: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.group_sheet = None;
        self.command(command, window, cx);
    }

    /// Shows a toast that is new for its time; it goes, and the engine is told, once it is up.
    fn show_toast(&mut self, toast: Option<Toast>, cx: &mut Context<Self>) {
        let Some(toast) = toast else {
            self.toast_countdown.cancel();
            self.toast = None;
            return;
        };
        if toast.id == self.toast_id {
            return;
        }
        let (id, seconds) = (toast.id, toast.seconds.max(1.));
        self.toast_id = id;
        self.toast = Some(toast);
        Countdown::hold(self, |canvas| &mut canvas.toast_countdown, false, cx);
        Countdown::start(
            self,
            |canvas| &mut canvas.toast_countdown,
            Duration::from_secs_f64(seconds),
            move |canvas, cx| {
                if canvas.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    canvas.dismiss_toast(cx);
                }
            },
            cx,
        );
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        self.toast_countdown.cancel();
        self.toast = None;
        self.run(json!({ "op": "command", "command": { "name": "dismiss_toast" } }), None, cx);
        cx.notify();
    }

    /// Stops the toast going away by itself while the pointer is over it or it is dragged. Letting
    /// go of one that has gone lets go too, unless another took its place.
    fn hold_toast(&mut self, held: bool, id: u64, cx: &mut Context<Self>) {
        let current = self.toast.as_ref().map(|toast| toast.id);
        if current.is_some_and(|current| current != id) || (held && current.is_none()) {
            return;
        }
        Countdown::hold(self, |canvas| &mut canvas.toast_countdown, held, cx);
    }

    /// Gives the open canvas what changed of the servers and their links.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.id.is_none() {
            return;
        }
        let (size, full_screen) = (self.given.size, self.given.full_screen);
        let (scale, dark, still) = (self.given.scale, self.given.dark, self.given.still);
        let given = Given { size, full_screen, scale, dark, still, ..given(&self.store, cx) };
        let update = given.update_since(&self.given);
        self.given = given;
        if let Some(update) = update {
            self.run(update, None, cx);
        }
    }

    /// Opens the canvas once its size is known, and tells it when its view changed.
    fn open_or_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.bounds.get().size;
        let size = (f32::from(size.width), f32::from(size.height));
        if size.0 < 1. || size.1 < 1. {
            return;
        }
        let (scale, dark, still) = (window.scale_factor(), theme::is_dark(cx), crate::media::native::reduces_motion());
        let bottom = if self.full_screen { TOOLBAR_HEIGHT + BAR_MARGIN * 2. } else { 0. };
        let insets = json!({ "top": 0, "right": 0, "bottom": bottom, "left": 0 });
        let appearance = if dark { "dark" } else { "light" };
        if self.id.is_none() {
            let given = Given { size, full_screen: self.full_screen, scale, dark, still, ..given(&self.store, cx) };
            let mut open = json!({
                "op": "open", "width": size.0, "height": size.1, "scale": scale, "appearance": appearance,
                "touch": false, "insets": insets, "servers": given.servers, "links": given.links,
                "groups": given.groups, "map": given.map, "activity": given.activity,
            });
            open["reduce_motion"] = json!(still);
            self.given = given;
            self.run(open, Some(window), cx);
            return;
        }
        let view = (size, self.full_screen, scale, dark, still);
        if view == (self.given.size, self.given.full_screen, self.given.scale, self.given.dark, self.given.still) {
            return;
        }
        (self.given.size, self.given.full_screen, self.given.scale, self.given.dark, self.given.still) = view;
        let update = json!({
            "op": "update", "width": size.0, "height": size.1, "scale": scale, "appearance": appearance,
            "insets": insets, "reduce_motion": still,
        });
        self.run(update, Some(window), cx);
    }

    fn pointer(
        &mut self,
        phase: &str,
        at: Point<Pixels>,
        button: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.bounds.get().origin;
        let op = json!({
            "op": "pointer", "phase": phase, "x": f32::from(at.x - origin.x), "y": f32::from(at.y - origin.y),
            "button": button, "modifiers": keys_held(modifiers), "touch": false,
        });
        self.run(op, Some(window), cx);
    }

    /// Hands a key to the canvas. Whether it used it.
    fn key(&mut self, keystroke: &Keystroke, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(key) = key_name(&keystroke.key) else { return false };
        let op = json!({ "op": "key", "key": key, "modifiers": keys_held(keystroke.modifiers), "down": down });
        let Some(frame) = self.ask(op) else { return false };
        let mut handled = self.apply(frame, Some(window), cx);
        if !handled && down && key == "escape" && self.full_screen {
            self.set_full_screen(false, window, cx);
            handled = true;
        }
        if handled && key == "escape" {
            TOOK_ESCAPE.set(true);
        }
        handled
    }

    /// Lays the canvas over the whole window, its keys its own, or back in its place as a preview
    /// that fits every card and link again.
    fn set_full_screen(&mut self, full_screen: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.full_screen = full_screen;
        self.pressed = None;
        self.hovering = false;
        match full_screen {
            true => window.focus(&self.focus, cx),
            false => {
                self.run(json!({ "op": "shown" }), Some(window), cx);
            }
        }
        cx.notify();
    }

    /// The button in the preview's corner that opens it over the whole window, as a click anywhere on it does.
    fn expand_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let inset = PREVIEW_RADIUS - ControlSize::Regular.radius();
        let expand = ActionButton::icon("links-expand", "expand", "Open full screen").on_click(cx.listener(
            |canvas, _, window, cx| {
                cx.stop_propagation();
                canvas.set_full_screen(true, window, cx);
            },
        ));
        div().absolute().top(px(inset)).right(px(inset)).child(expand).into_any_element()
    }

    /// The canvas over the whole window, under a top bar that moves the window and has the way back
    /// at its end, as the server's screen lies in full screen.
    fn cover(&self, canvas: Stateful<Div>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let area = crate::window_frame::content_bounds(window);
        let exit_size = ControlSize::Large;
        let inset = (theme::TOP_BAR - exit_size.height()) / 2.;
        let trailing = inset + crate::window_frame::trailing_room(window, cx);
        let exit = ActionButton::new("links-exit-full-screen", "Exit Full Screen")
            .symbol("shrink")
            .symbol_size(exit_size.small_symbol())
            .size(exit_size)
            .outline()
            .round(true)
            .help("Exit full screen (Esc)")
            .on_click(cx.listener(|canvas, _, window, cx| canvas.set_full_screen(false, window, cx)));
        let cover = div()
            .id("links-full-screen")
            .occlude()
            .relative()
            .w(area.size.width)
            .h(area.size.height)
            .bg(c.background)
            .child(crate::ui::window_drag_strip("links-full-screen-top-bar", theme::TOP_BAR, &self.moving))
            .child(div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(canvas))
            .child(div().absolute().top_0().right(px(trailing)).h(px(theme::TOP_BAR)).flex().items_center().child(exit))
            .children(crate::window_frame::buttons(window, cx));
        deferred(anchored().position(area.origin).child(cover)).with_priority(4).into_any_element()
    }

    /// Its groups of buttons and toggles, a line between them. Where they don't all fit, the tools
    /// scroll, faded at an end with more behind it, and Undo and Redo stay at its end.
    fn toolbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = &self.shown.toolbar.items;
        let last_group = items.last()?.group;
        let split = items.iter().rposition(|item| item.group != last_group).map_or(0, |index| index + 1);
        let c = colors(cx);
        let tools = div()
            .id("links-tools")
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tools_scroll)
            .flex()
            .items_center()
            .children(self.tools(&items[..split], cx).into_iter().map(|tool| div().flex_none().child(tool)));
        let tools = with_side_fades(
            div().relative().min_w_0().flex().child(tools),
            hidden_sides(&self.tools_scroll),
            c.popover,
        );
        let bar = div()
            .min_w_0()
            .flex()
            .items_center()
            .p(px(BAR_INSET))
            .when(split > 0, |bar| bar.child(tools).child(toolbar_divider(cx)))
            .child(div().flex().flex_none().items_center().children(self.tools(&items[split..], cx)));
        let bar = popover_card(bar, BAR_RADIUS, cx).id("links-toolbar").occlude();
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(BAR_MARGIN))
                .px(px(BAR_MARGIN))
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }

    /// A run of the toolbar's items, a line between two groups.
    fn tools(&self, items: &[ToolbarItem], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tools = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if index > 0 && items[index - 1].group != item.group {
                tools.push(toolbar_divider(cx).into_any_element());
            }
            let command = item.command.clone();
            let id = SharedString::from(format!("links-tool-{}", item.symbol));
            let button = ActionButton::icon(id, item.symbol.clone(), item.title.clone())
                .surface(Surface::Popover)
                .disabled(!item.enabled)
                .selected(item.selected.unwrap_or(false))
                .on_click(cx.listener(move |canvas, _, window, cx| canvas.command(command.clone(), window, cx)));
            tools.push(button.into_any_element());
        }
        tools
    }

    /// Centred where the engine placed it, clear of the cards: which way the link goes, and removing it.
    fn link_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let link = self.shown.toolbar.link.clone()?;
        let selected = link.choices.iter().position(|choice| choice.direction == link.direction).unwrap_or(1);
        let options = link
            .choices
            .iter()
            .map(|choice| {
                (SharedString::from(choice.title.clone()), SharedString::from(direction_symbol(&choice.direction)))
            })
            .collect();
        let commands: Vec<Value> = link.choices.iter().map(|choice| choice.command.clone()).collect();
        let segmented = Segmented::symbols("links-direction", options, selected).size(ControlSize::Small).on_select({
            let canvas = cx.weak_entity();
            move |index, window, cx| {
                let Some(command) = commands.get(index).cloned() else { return };
                let _ = canvas.update(cx, |canvas, cx| canvas.command(command, window, cx));
            }
        });
        let remove = link.remove.clone();
        let remove = ActionButton::icon("links-remove", "unlink", "Disconnect")
            .size(ControlSize::Small)
            .margin(crate::ui::beside(BAR_INSET, 0.))
            .surface(Surface::Popover)
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.command(remove.clone(), window, cx)));
        let c = colors(cx);
        let name = |name: String| {
            (!name.is_empty()).then(|| {
                let text = div().max_w(px(LINK_BAR_NAME)).truncate().text_size(TextSize::Xs).text_color(c.foreground);
                text.mx(px(8.)).child(name)
            })
        };
        let bar = div()
            .flex()
            .items_center()
            .p(px(BAR_INSET))
            .children(name(link.a_name))
            .child(segmented)
            .children(name(link.b_name))
            .child(remove);
        let bar = popover_card(bar, BAR_RADIUS, cx).id("links-link-bar").occlude();
        let height = Segmented::height(ControlSize::Small) + BAR_INSET * 2. + 2.;
        Some(
            div()
                .absolute()
                .left(px(link.x - LINK_BAR_ROOM / 2.))
                .top(px(link.y - height / 2.))
                .w(px(LINK_BAR_ROOM))
                .h(px(height))
                .flex()
                .items_center()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }

    /// Where the engine put it, clear of the cards: its top left corner at (`x`, `y`).
    fn tip(&self, cx: &App) -> Option<AnyElement> {
        let tip = self.shown.tip.clone()?;
        let c = colors(cx);
        let text =
            div().h(px(TIP_HEIGHT)).px(px(8.)).flex().items_center().text_size(TextSize::Xs).text_color(c.foreground);
        let text = text.whitespace_nowrap().child(tip.text);
        Some(
            div()
                .absolute()
                .left(px(tip.x))
                .top(px(tip.y))
                .child(popover_card(text, Radius::MD, cx))
                .into_any_element(),
        )
    }

    fn toast(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = crate::ui::motion::lingering("links-toast", self.toast.clone(), EXIT, window, cx);
        let shown = swipe_away::shown("links-toast-shown", toast.as_ref().is_some_and(|(_, going)| !going), window, cx);
        let (toast, _) = toast?;
        let c = colors(cx);
        let undo = toast.undo.then(|| {
            ActionButton::new("links-undo", "Undo")
                .size(ControlSize::Small)
                .surface(Surface::Popover)
                .on_click(cx.listener(|canvas, _, window, cx| canvas.command(json!({ "name": "undo" }), window, cx)))
        });
        let card = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(if undo.is_some() { BAR_INSET } else { 12. }))
            .py(px(BAR_INSET))
            .min_h(px(ControlSize::Small.height() + BAR_INSET * 2.))
            .child(div().text_size(TextSize::Sm).text_color(c.foreground).child(toast.text))
            .children(undo);
        let (canvas, gone) = (cx.weak_entity(), cx.weak_entity());
        let swipe = SwipeAway {
            edges: Edges { top: false, right: false, bottom: true, left: false },
            under: Edges::default(),
            key: toast.id,
            on_hold: Rc::new(move |held, id, cx| {
                let _ = canvas.update(cx, |canvas, cx| canvas.hold_toast(held, id, cx));
            }),
            on_dismiss: Rc::new(move |id, cx| {
                let _ = gone.update(cx, |canvas, cx| {
                    if canvas.toast.as_ref().is_some_and(|toast| toast.id == id) {
                        canvas.dismiss_toast(cx);
                    }
                });
            }),
        };
        let (swiped, _) = swipe.render("links-toast", popover_card(card, BAR_RADIUS, cx), window, cx);
        let bottom = BAR_MARGIN * 2. + TOOLBAR_HEIGHT;
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(bottom - (1. - shown) * TRAVEL))
                .opacity(shown)
                .flex()
                .justify_center()
                .child(swiped.occlude())
                .into_any_element(),
        )
    }

    /// Each card and link where it lies, named, for assistive technologies; what can be done
    /// with it is said, and done with the keys or the menu.
    fn accessible(&self) -> Vec<AnyElement> {
        let element = |element: &Element| {
            let [x, y, width, height] = element.frame;
            let actions: Vec<&str> = element.actions.iter().map(|action| action.title.as_str()).collect();
            div()
                .id(SharedString::from(format!("links-{}", element.id)))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .h(px(height))
                .role(Role::Button)
                .aria_label(element.label.clone())
                .aria_value(element.value.clone())
                .aria_description(actions.join(", "))
                .into_any_element()
        };
        self.shown.accessibility.iter().map(element).collect()
    }

    /// The caption over the canvas, or in its place with fewer than two servers.
    fn hint(&self, empty: bool, cx: &App) -> Option<AnyElement> {
        let hint = self.shown.hint.clone()?;
        let c = colors(cx);
        let text = div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(hint.text);
        let line = div().absolute().left_0().right_0().flex().justify_center().px(px(BAR_MARGIN));
        Some(match empty {
            true => line.top_0().bottom_0().items_center().child(text).into_any_element(),
            false => {
                let pill = popover_card(div().px(px(10.)).py(px(5.)).child(text), Radius::XXL, cx);
                line.top(px(BAR_MARGIN)).child(pill).into_any_element()
            }
        })
    }

    /// Where the canvas paints, and takes the pointer when it is over the whole window.
    fn surface(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let takes = self.full_screen;
        let radius = if self.full_screen { 0. } else { PREVIEW_RADIUS };
        let canvas = cx.weak_entity();
        let (bounds, visible) = (self.bounds.clone(), self.visible.clone());
        let prepared = self.prepared.clone().filter(|_| !self.empty());
        let palette = Palette::new(colors(cx), Surface::Background);
        let style = self.shown.cursor;
        let focus = self.focus.clone();
        gpui_kit::canvas(
            move |placed, window, _| {
                if bounds.get().size != placed.size {
                    window.refresh();
                }
                bounds.set(placed);
                window.insert_hitbox(placed, HitboxBehavior::Normal)
            },
            move |placed, hitbox, window, cx| {
                visible.set(placed.intersects(&window.content_mask().bounds));
                if let Some(prepared) = &prepared {
                    window.with_content_mask(Some(ContentMask { bounds: placed }), |window| {
                        paint_scene(prepared, placed.origin, &palette, None, radius, window, cx)
                    });
                }
                if takes {
                    window.set_cursor_style(style, &hitbox);
                    listen(&canvas, &hitbox, &focus, window);
                }
            },
        )
        .absolute()
        .size_full()
    }

    fn empty(&self) -> bool {
        self.shown.hint.as_ref().is_some_and(|hint| hint.empty)
    }
}

/// The core's name of a button a press holds.
fn name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Middle => "middle",
        _ => "primary",
    }
}

/// Hands the pointer, the zooming wheel and pinches over the canvas to it; a press on it goes on
/// to it wherever it is let go. Only the bars' cards take the pointer over it, never the room
/// around them.
fn listen(canvas: &WeakEntity<LinksCanvas>, hitbox: &Hitbox, focus: &FocusHandle, window: &mut Window) {
    let (down, moved, up, wheel, pinch) =
        (canvas.clone(), canvas.clone(), canvas.clone(), canvas.clone(), canvas.clone());
    let (over_down, over_move, over_wheel, over_pinch) =
        (hitbox.clone(), hitbox.clone(), hitbox.clone(), hitbox.clone());
    let focus = focus.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !over_down.is_hovered(window) {
            return;
        }
        let button = match event.button {
            MouseButton::Left => "primary",
            MouseButton::Right => "secondary",
            MouseButton::Middle => "middle",
            _ => return,
        };
        window.focus(&focus, cx);
        let _ = down.update(cx, |canvas, cx| {
            canvas.pressed = (button != "secondary").then_some(event.button);
            canvas.pointer("down", event.position, button, event.modifiers, window, cx);
            if button == "secondary" {
                canvas.pointer("up", event.position, button, event.modifiers, window, cx);
            }
        });
        cx.stop_propagation();
    });
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let inside = over_move.is_hovered(window);
        let _ = moved.update(cx, |canvas, cx| {
            if let Some(pressed) = canvas.pressed {
                canvas.pointer("move", event.position, name(pressed), event.modifiers, window, cx);
            } else if inside {
                canvas.hovering = true;
                canvas.pointer("hover", event.position, "primary", event.modifiers, window, cx);
            } else if canvas.hovering {
                canvas.hovering = false;
                canvas.pointer("exit", event.position, "primary", event.modifiers, window, cx);
            }
        });
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let _ = up.update(cx, |canvas, cx| {
            if canvas.pressed == Some(event.button) {
                canvas.pressed = None;
                canvas.pointer("up", event.position, name(event.button), event.modifiers, window, cx);
            }
        });
    });
    // A scroll over the canvas pans it, or zooms it with ⌘ or Ctrl.
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !over_wheel.is_hovered(window) {
            return;
        }
        let (delta, wheel_notches) = match event.delta {
            ScrollDelta::Pixels(delta) => ((f32::from(delta.x), f32::from(delta.y)), false),
            ScrollDelta::Lines(lines) => ((lines.x * LINE, lines.y * LINE), true),
        };
        let _ = wheel.update(cx, |canvas, cx| {
            let origin = canvas.bounds.get().origin;
            // A mouse's wheel zooms the canvas that fills the window, as with ⌘.
            let zoom = wheel_notches && canvas.full_screen;
            let op = json!({
                "op": "scroll", "x": f32::from(event.position.x - origin.x), "y": f32::from(event.position.y - origin.y),
                "dx": delta.0, "dy": delta.1, "modifiers": keys_held(event.modifiers), "zoom": zoom,
            });
            canvas.run(op, Some(window), cx);
        });
        cx.stop_propagation();
    });
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !over_pinch.is_hovered(window) {
            return;
        }
        let _ = pinch.update(cx, |canvas, cx| {
            let origin = canvas.bounds.get().origin;
            let op = json!({
                "op": "pinch", "x": f32::from(event.position.x - origin.x), "y": f32::from(event.position.y - origin.y),
                "scale": 1. + event.delta,
            });
            canvas.run(op, Some(window), cx);
        });
        cx.stop_propagation();
    });
}

impl Render for LinksCanvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.open_or_resize(window, cx);
        if self.shown.animating && self.visible.get() {
            self.run(json!({ "op": "tick" }), Some(window), cx);
            window.request_animation_frame();
        }
        let c = colors(cx);
        let empty = self.empty();
        let shows_bars = self.id.is_some() && !empty;
        let full_screen = self.full_screen && !empty;
        let height = if empty { EMPTY_HEIGHT } else { HEIGHT };
        let canvas = div()
            .id("links-canvas")
            .relative()
            .size_full()
            .bg(c.background)
            .overflow_hidden()
            .when(!full_screen, |canvas| canvas.rounded(px(PREVIEW_RADIUS)).border_1().border_color(c.border))
            .track_focus(&self.focus)
            .on_key_up(cx.listener(|canvas, event: &KeyUpEvent, window, cx| {
                if canvas.key(&event.keystroke, false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.surface(cx))
            .children(self.accessible())
            .children(self.hint(empty, cx).filter(|_| full_screen || empty))
            .when(shows_bars && full_screen, |canvas| {
                canvas
                    .children(self.link_bar(cx))
                    .children(self.toolbar(cx))
                    .children(self.toast(window, cx))
                    .children(self.tip(cx))
            })
            .when(shows_bars && !full_screen, |canvas| {
                canvas
                    .child(self.expand_button(cx))
                    .cursor_pointer()
                    .on_click(cx.listener(|canvas, _, window, cx| canvas.set_full_screen(true, window, cx)))
            });
        let shown = if full_screen { self.cover(canvas, window, cx) } else { canvas.into_any_element() };
        let group_sheet = present_sheet(
            "group-sheet",
            self.group_sheet.clone(),
            |sheet, leaving| sheet.leaving = leaving,
            window,
            cx,
        );
        div().w_full().h(px(height)).child(shown).children(group_sheet)
    }
}

/// The line between two groups of the toolbar.
/// The toolbar's tool in use, which its scrolling tools keep in view.
fn chosen_tool(items: &[ToolbarItem]) -> Option<usize> {
    items.iter().position(|item| item.selected == Some(true))
}

/// Where the toolbar's item at `index` is among the scrolling tools' children, a line between groups.
fn tool_child(items: &[ToolbarItem], index: usize) -> usize {
    index + (1..=index).filter(|k| items[k - 1].group != items[*k].group).count()
}

/// Scrolls `handle`'s child at `index` to the middle, clear of the fades at its ends.
fn centre_child(handle: &ScrollHandle, index: usize) {
    let Some(child) = handle.bounds_for_item(index) else { return };
    let x = (handle.bounds().center().x - child.center().x).clamp(-handle.max_offset().x, px(0.));
    handle.set_offset(point(x, handle.offset().y));
}

fn toolbar_divider(cx: &App) -> Div {
    div()
        .flex_none()
        .mx(px(4.))
        .w(px(1.))
        .h(px(ControlSize::Regular.height() - 8.))
        .bg(colors(cx).popover_accent_stronger)
}

impl Drop for LinksCanvas {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            server_map_json(&json!({ "op": "close", "id": id }).to_string());
        }
    }
}

/// Gives the canvas the keys while it has the keyboard, before the app's shortcuts see them:
/// `Some(true)` when it used the key, `None` when the app's shortcuts may have it.
pub fn take_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> Option<bool> {
    let canvas = SHOWN.with_borrow(|shown| shown.as_ref().and_then(WeakEntity::upgrade))?;
    if !canvas.read(cx).focus.is_focused(window) {
        return None;
    }
    key_name(&keystroke.key)?;
    canvas.update(cx, |canvas, cx| canvas.key(keystroke, true, window, cx)).then_some(true)
}

/// Has the canvas on screen run an engine command, for the dev driver: `{"name": "link_all"}`.
pub fn drive(command: Value, window: &mut Window, cx: &mut App) -> bool {
    let Some(canvas) = SHOWN.with_borrow(|shown| shown.as_ref().and_then(WeakEntity::upgrade)) else { return false };
    canvas.update(cx, |canvas, cx| canvas.command(command, window, cx));
    true
}

/// Whether the canvas just took Esc, which then does nothing else.
pub fn took_escape() -> bool {
    TOOK_ESCAPE.replace(false)
}

/// What the canvas is given of the account's servers, their links and groups, and what goes on over
/// them.
fn given(store: &Entity<Store>, cx: &App) -> Given {
    let store = store.read(cx);
    let links = store.links();
    let mut working: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
    for thread in store.threads.values().filter(|thread| thread.running) {
        *working.entry(thread.server_id.as_str()).or_default() += 1;
    }
    let servers: Vec<Value> = store
        .live_servers()
        .map(|server| {
            let mut card = json!({
                "id": server.id, "name": server.short_name, "platform": server.platform, "icon": server.icon,
                "online": server.connected(), "off": server.state == motile_core::link::State::Off, "capable": links.capable.contains(&server.id),
                "agents": working.get(server.id.as_str()).copied().unwrap_or(0),
                "offline_since": server.offline_since,
            });
            if let Some(machine) = links.machines.get(&server.id) {
                card["os"] = json!(machine.os);
                card["cores"] = json!(machine.cores);
                card["memory"] = json!(machine.memory_total);
            }
            card
        })
        .collect();
    Given {
        servers: Value::Array(servers),
        links: serde_json::to_value(&links.links).unwrap_or_default(),
        groups: serde_json::to_value(&links.groups).unwrap_or_default(),
        map: serde_json::to_value(&links.map).unwrap_or_default(),
        activity: serde_json::to_value(&links.activity).unwrap_or_default(),
        ..Given::default()
    }
}

/// The settings target of a server's row, which "Server settings" scrolls to.
pub fn server_target(server_id: &str) -> String {
    format!("server-{server_id}")
}

/// A menu of the engine's items, each sending its command back.
fn menu_of(items: &[MenuEntry], canvas: WeakEntity<LinksCanvas>) -> Menu {
    let mut menu = Menu::new();
    for item in items {
        if item.separator {
            menu = menu.separator();
            continue;
        }
        if !item.children.is_empty() {
            menu = menu.submenu(item.title.clone(), menu_of(&item.children, canvas.clone()));
            continue;
        }
        let (command, canvas) = (item.command.clone(), canvas.clone());
        let run = move |window: &mut Window, cx: &mut App| {
            let Some(command) = command.clone() else { return };
            let _ = canvas.update(cx, |canvas, cx| canvas.command(command, window, cx));
        };
        let icon = item.symbol.clone().map(|symbol| MenuIcon::Symbol(symbol.into()));
        let enabled = !item.disabled && item.command.is_some();
        menu = menu.described_item(item.title.clone(), icon, (enabled, item.checked), run);
    }
    menu
}

/// The Lucide arrow of a way a link goes: `a_to_b`, `both` or `b_to_a`.
fn direction_symbol(direction: &str) -> &'static str {
    match direction {
        "a_to_b" => "arrow-right",
        "b_to_a" => "arrow-left",
        _ => "arrow-right-left",
    }
}

fn cursor(name: &str) -> CursorStyle {
    match name {
        "pointer" => CursorStyle::PointingHand,
        "grab" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "crosshair" => CursorStyle::Crosshair,
        "not_allowed" => CursorStyle::OperationNotAllowed,
        _ => CursorStyle::Arrow,
    }
}

/// The modifiers as the engine takes them: `cmd` is ⌘ on the Mac and Ctrl elsewhere, where Ctrl is
/// both.
fn keys_held(modifiers: Modifiers) -> Value {
    let cmd = if cfg!(target_os = "macos") { modifiers.platform } else { modifiers.control };
    json!({ "shift": modifiers.shift, "alt": modifiers.alt, "ctrl": modifiers.control, "cmd": cmd })
}

/// The engine's name of a key GPUI names, for the keys it knows.
fn key_name(key: &str) -> Option<&str> {
    let known = matches!(
        key,
        "delete"
            | "backspace"
            | "escape"
            | "tab"
            | "left"
            | "right"
            | "up"
            | "down"
            | "enter"
            | "space"
            | "="
            | "+"
            | "-"
    ) || (key.len() == 1 && key.chars().all(|character| character.is_ascii_alphanumeric()));
    known.then_some(key)
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;
    use motile_core::server_map::server_map_json;
    use serde_json::{Value, json};

    use super::{Frame, Given, key_name, keys_held};

    fn open(servers: usize, linked: bool) -> Frame {
        let ids: Vec<String> = (0..servers).map(|index| format!("server-{index}")).collect();
        let servers: Vec<Value> = ids
            .iter()
            .map(|id| json!({ "id": id, "name": id, "platform": "linux", "online": true, "capable": true }))
            .collect();
        let links: Vec<Value> = match linked {
            true => ids.windows(2).flat_map(|pair| [json!({ "from": pair[0], "to": pair[1] })]).collect(),
            false => Vec::new(),
        };
        let mut op = json!({ "op": "open", "width": 800, "height": 440, "appearance": "dark", "time": 0.0 });
        op["servers"] = Value::Array(servers);
        op["links"] = Value::Array(links);
        serde_json::from_str(&server_map_json(&op.to_string())).expect("a frame")
    }

    #[test]
    fn reads_the_engine_s_frames() {
        let frame = open(3, true);
        assert!(frame.id > 0);
        assert!(!frame.scene.items.is_empty());
        assert!(frame.scene.grid.is_some());
        assert!(frame.toolbar.items.iter().any(|item| item.symbol == "link"));
        assert!(frame.hint.is_none());
        let empty = open(1, false);
        assert!(empty.hint.is_some_and(|hint| hint.empty));
        for id in [frame.id, empty.id] {
            server_map_json(&json!({ "op": "close", "id": id }).to_string());
        }
    }

    fn command(id: u64, command: Value) -> Frame {
        let op = json!({ "op": "command", "id": id, "time": 0.0, "command": command });
        serde_json::from_str(&server_map_json(&op.to_string())).expect("a frame")
    }

    #[test]
    fn a_group_that_comes_after_its_places_lies_as_where_it_was_made() {
        let full = open(3, false);
        command(full.id, json!({ "name": "select_all" }));
        let grouped = command(full.id, json!({ "name": "group_selected" }));
        let changes = grouped.changes.expect("the group and its places");
        let map = serde_json::to_value(changes.map.expect("the places")).unwrap();
        let groups = serde_json::to_value(changes.groups.expect("the group")).unwrap();

        let other = open(3, false);
        let before = Given::default();
        let placed = Given { map: map.clone(), ..Given::default() };
        let after = Given { map, groups, ..Given::default() };
        assert!(after.update_since(&after).is_none());
        for mut op in [placed.update_since(&before), after.update_since(&placed)].map(|op| op.expect("a change")) {
            op["id"] = json!(other.id);
            op["time"] = json!(0.0);
            let _: Frame = serde_json::from_str(&server_map_json(&op.to_string())).expect("a frame");
        }
        let places = |id: u64| {
            let op = json!({ "op": "shown", "id": id, "time": 0.0 });
            let frame: Value = serde_json::from_str(&server_map_json(&op.to_string())).unwrap();
            let server = |element: &&Value| element["id"].as_str().is_some_and(|id| id.starts_with("server:"));
            let elements = frame["accessibility"].as_array().unwrap().iter().filter(server);
            elements.map(|element| element["frame"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(places(other.id).len(), 3);
        assert_eq!(places(other.id), places(full.id));
        for id in [full.id, other.id] {
            server_map_json(&json!({ "op": "close", "id": id }).to_string());
        }
    }

    #[test]
    fn grouping_the_selected_servers_commits_the_groups_asks_for_a_name_and_offers_to_ungroup() {
        let frame = open(3, false);
        let selected = command(frame.id, json!({ "name": "select_all" }));
        assert!(selected.toolbar.items.iter().any(|item| item.symbol == "group"));
        let grouped = command(frame.id, json!({ "name": "group_selected" }));
        let groups = grouped.changes.and_then(|changes| changes.groups).expect("the groups committed");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].members, ["server-0", "server-1", "server-2"]);
        let symbols: Vec<&str> = grouped.toolbar.items.iter().map(|item| item.symbol.as_str()).collect();
        assert!(symbols.windows(2).any(|pair| pair == ["pencil", "ungroup"]), "Edit group, then Ungroup: {symbols:?}");
        let edit = grouped.edit_group.expect("a new group asks for its name");
        assert_eq!((edit.title.as_str(), edit.name.as_str(), edit.icon.as_str()), ("New Group", "", "group"));
        let members: Vec<&str> = edit.members.iter().map(|member| member.id.as_str()).collect();
        assert_eq!(members, ["server-0", "server-1", "server-2"], "the sheet lists the group's servers");
        let saved = command(
            frame.id,
            json!({ "name": "save_group", "group": edit.group, "title": "Rack", "icon": "mac-mini" }),
        );
        let groups = saved.changes.and_then(|changes| changes.groups).expect("the name committed");
        assert_eq!((groups[0].name.as_str(), groups[0].icon.as_str()), ("Rack", "mac-mini"));
        assert!(saved.edit_group.is_none());
        server_map_json(&json!({ "op": "close", "id": frame.id }).to_string());
    }

    #[test]
    fn the_engine_takes_command_as_the_mac_s_command_key_and_ctrl_as_both_elsewhere() {
        let held = keys_held(Modifiers { control: true, ..Modifiers::default() });
        assert_eq!(held["ctrl"], json!(true));
        let elsewhere = !cfg!(target_os = "macos");
        assert_eq!(held["cmd"], json!(elsewhere));
        assert_eq!(key_name("backspace"), Some("backspace"));
        assert_eq!(key_name("z"), Some("z"));
        assert_eq!(key_name("f12"), None);
    }
}
