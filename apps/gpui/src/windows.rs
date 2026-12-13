//! The app's windows, each with a store of its own on the one core. The first store keeps the
//! account's duties for as long as the app runs, its window closed or not.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::prefs::Prefs;
use crate::root::Root;
use crate::store::Store;

/// Whether the app opens more than one window, a setting of this device.
pub const MULTIPLE: &str = "windows.multiple";
/// How far a new window sits from the one in front of it.
const CASCADE: f32 = 28.;

#[derive(Default)]
struct Windows {
    primary: Option<WeakEntity<Store>>,
    shown: Vec<(AnyWindowHandle, WeakEntity<Store>)>,
}

impl Global for Windows {}

pub fn multiple(prefs: &Prefs) -> bool {
    prefs.bool(MULTIPLE)
}

pub fn set_primary(store: &Entity<Store>, cx: &mut App) {
    cx.default_global::<Windows>().primary = Some(store.downgrade());
}

pub fn primary(cx: &App) -> Option<Entity<Store>> {
    cx.try_global::<Windows>()?.primary.as_ref()?.upgrade()
}

/// The open windows with their stores, the first opened first.
fn shown(cx: &App) -> Vec<(AnyWindowHandle, Entity<Store>)> {
    let Some(windows) = cx.try_global::<Windows>() else { return Vec::new() };
    let open = cx.windows();
    windows
        .shown
        .iter()
        .filter(|(window, _)| open.contains(window))
        .filter_map(|(window, store)| Some((*window, store.upgrade()?)))
        .collect()
}

pub fn store_of(window: AnyWindowHandle, cx: &App) -> Option<Entity<Store>> {
    shown(cx).into_iter().find(|(shown, _)| *shown == window).map(|(_, store)| store)
}

/// The store of the window in front, or else of the first window, or else the first store.
pub fn active_store(cx: &App) -> Option<Entity<Store>> {
    let shown = shown(cx);
    let active = cx.active_window().and_then(|active| shown.iter().find(|(window, _)| *window == active));
    active.or(shown.first()).map(|(_, store)| store.clone()).or_else(|| primary(cx))
}

/// Every window's store, and the first store while its window is closed.
pub fn stores(cx: &App) -> Vec<Entity<Store>> {
    let mut stores: Vec<Entity<Store>> = shown(cx).into_iter().map(|(_, store)| store).collect();
    if let Some(primary) = primary(cx).filter(|primary| !stores.contains(primary)) {
        stores.push(primary);
    }
    stores
}

fn has_window(store: &Entity<Store>, cx: &App) -> bool {
    shown(cx).iter().any(|(_, shown)| shown == store)
}

/// Brings the window whose store has the port to the front.
pub fn bring_forward_port(port: u64, cx: &mut App) {
    let window = shown(cx).into_iter().find(|(_, store)| store.read(cx).port() == Some(port));
    let Some((window, _)) = window else { return };
    let _ = window.update(cx, |_, window, _| window.activate_window());
}

/// The store of the window in front, opening the first store's window again when none is open.
pub fn front_store(cx: &mut App) -> Option<Entity<Store>> {
    if let Some(store) = shown(cx).is_empty().then(|| primary(cx)).flatten() {
        open(store, None, cx);
    }
    active_store(cx)
}

/// What a later launch of the app does: a new window where the setting allows it, else the
/// window in front comes forward.
pub fn launched_again(cx: &mut App) {
    let allowed = primary(cx).is_some_and(|primary| multiple(&primary.read(cx).prefs));
    if allowed {
        return open_new(cx);
    }
    crate::app_window::bring_forward(cx);
}

/// Opens a window: the first store's again when it has none, else one with a store of its own.
pub fn open_new(cx: &mut App) {
    let Some(primary) = primary(cx) else { return };
    let bounds = beside_active(cx);
    if !has_window(&primary, cx) {
        return open(primary, bounds, cx);
    }
    let Some((bridge, events, prefs)) = primary.read(cx).open_port() else { return };
    let store = cx.new(|cx| Store::beside(bridge, events, prefs, cx));
    crate::app_menu::follow_store(&store, cx);
    open(store, bounds, cx);
}

/// Where a new window goes: a little below and to the right of the window in front.
fn beside_active(cx: &mut App) -> Option<WindowBounds> {
    let active = cx.active_window()?;
    let frame = active.update(cx, |_, window, _| window.bounds()).ok()?;
    let origin = point(frame.origin.x + px(CASCADE), frame.origin.y + px(CASCADE));
    Some(WindowBounds::Windowed(Bounds { origin, size: frame.size }))
}

/// Opens the store's window, where it was last without `bounds`.
pub fn open(store: Entity<Store>, bounds: Option<WindowBounds>, cx: &mut App) {
    let bounds = bounds.unwrap_or_else(|| crate::app_window::bounds(&store.read(cx).prefs, cx));
    let options = WindowOptions {
        window_bounds: Some(bounds),
        // Shown by the root once it is invisible, which it stays until it has something to show.
        show: false,
        titlebar: Some(TitlebarOptions {
            title: Some("Motile".into()),
            // Elsewhere the system's title bar has the window's buttons, which the app doesn't draw.
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(19.), px(19.))),
        }),
        window_min_size: Some(size(px(780.), px(500.))),
        // The top bar is drawn here and moves the window itself; AppKit would otherwise hold
        // clicks in it back while it waits to see whether they are double clicks.
        app_owns_titlebar_drag: true,
        app_id: Some("app.motile.motile".into()),
        // Where the desktop draws no frame, as GNOME under Wayland, the app draws its own.
        window_decorations: Some(WindowDecorations::Server),
        ..Default::default()
    };
    let rooted = store.clone();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Root::new(rooted, window, cx)));
    match opened {
        Ok((window, _)) => {
            let open = cx.windows();
            let shown = &mut cx.default_global::<Windows>().shown;
            shown.retain(|(kept, _)| open.contains(kept));
            shown.push((window, store.downgrade()));
        }
        Err(error) => {
            tracing::error!("the window couldn't open: {error:#}");
            if shown(cx).is_empty() {
                cx.quit();
            }
        }
    }
}
