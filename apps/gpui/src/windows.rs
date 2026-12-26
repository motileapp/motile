//! The app's windows, each with a store of its own on the one core. The first store keeps the
//! account's duties for as long as the app runs, its window closed or not.

use std::collections::HashSet;

use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::root::Root;
use crate::store::Store;

/// How far a new window sits from the one in front of it.
const CASCADE: f32 = 28.;
const SAVED_KEY: &str = "windows";

/// A window as the app last left it: what it showed and where. The first store takes the `main`
/// one at the next launch, and the others open beside it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Saved {
    selection: String,
    /// What the draft it showed said when it was opened.
    #[serde(default)]
    preview: Option<String>,
    frame: [f32; 4],
    main: bool,
}

#[derive(Default)]
struct Windows {
    primary: Option<WeakEntity<Store>>,
    shown: Vec<(AnyWindowHandle, WeakEntity<Store>)>,
    /// The windows back to front, with where each is.
    stacked: Vec<(AnyWindowHandle, Bounds<Pixels>)>,
    saved: Vec<Saved>,
    /// The messages the core gave back that a window has written back.
    put_back: HashSet<String>,
    /// Nothing is kept while the last launch's windows open again, or once the app quits.
    held: bool,
}

impl Global for Windows {}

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

fn window_of_port(port: u64, cx: &App) -> Option<AnyWindowHandle> {
    shown(cx).into_iter().find(|(_, store)| store.read(cx).port() == Some(port)).map(|(window, _)| window)
}

/// Brings the window whose store has the port to the front.
pub fn bring_forward_port(port: u64, cx: &mut App) {
    let Some(window) = window_of_port(port, cx) else { return };
    let _ = window.update(cx, |_, window, _| window.activate_window());
}

/// The window that already has open the thread a link names.
fn window_showing(url: &str, cx: &App) -> Option<AnyWindowHandle> {
    let primary = primary(cx)?;
    let store = primary.read(cx);
    let thread_id = crate::transcript::thread_links::thread_id_of(url, store)?;
    window_of_port(store.owner_of(&thread_id)?, cx)
}

/// The store of the window in front, opening the first store's window again when none is open.
pub fn front_store(cx: &mut App) -> Option<Entity<Store>> {
    if let Some(store) = shown(cx).is_empty().then(|| primary(cx)).flatten() {
        open(store, None, cx);
    }
    active_store(cx)
}

/// Opens a window, the first store's again on a new draft when it has none, else one with a store
/// of its own, and gives its store.
pub fn open_new(cx: &mut App) -> Option<Entity<Store>> {
    let primary = primary(cx)?;
    let bounds = beside_active(cx);
    if !has_window(&primary, cx) {
        primary.update(cx, |store, cx| store.open_empty_draft(cx));
        open(primary.clone(), bounds, cx);
        return Some(primary);
    }
    let (bridge, events, prefs) = primary.read(cx).open_port()?;
    let store = cx.new(|cx| Store::beside(bridge, events, prefs, None, cx));
    crate::app_menu::follow_store(&store, cx);
    open(store.clone(), bounds, cx);
    Some(store)
}

/// What a launch of the app was opened with: its `motile://` addresses, and whether each of its
/// links opens in a window of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub urls: Vec<String>,
    pub new_window: bool,
}

/// Opens a launch's link in a new window, or else in the window in front. A link to a thread
/// a window already has open brings that window forward instead.
pub fn open_link(url: &str, new_window: bool, cx: &mut App) {
    if new_window && let Some(window) = window_showing(url, cx) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let store = if new_window { open_new(cx) } else { front_store(cx) };
    let Some(store) = store else { return };
    store.update(cx, |store, cx| {
        store.open_link_when_known(url, cx);
        cx.notify();
    });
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
    let frame = bounds.get_bounds();
    if primary(cx).is_some_and(|primary| primary == store) {
        store.update(cx, |store, cx| store.window_reopened(cx));
    }
    let rooted = store.clone();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Root::new(rooted, window, cx)));
    match opened {
        Ok((window, _)) => {
            let open = cx.windows();
            let windows = cx.default_global::<Windows>();
            windows.shown.retain(|(kept, _)| open.contains(kept));
            windows.shown.push((window, store.downgrade()));
            windows.stacked.retain(|(kept, _)| open.contains(kept) && *kept != window);
            windows.stacked.push((window, frame));
            save(cx);
        }
        Err(error) => {
            tracing::error!("the window couldn't open: {error:#}");
            if shown(cx).is_empty() {
                cx.quit();
            }
        }
    }
}

/// The windows the app last had, to open again.
fn last_windows(prefs: &Prefs) -> Vec<Saved> {
    let demo = std::env::var("MOTILE_DEMO").is_ok_and(|demo| demo == "1");
    if demo { Vec::new() } else { prefs.get(SAVED_KEY).unwrap_or_default() }
}

/// What the windows that open again beside the first one showed.
pub fn reopening_beside(prefs: &Prefs) -> Vec<String> {
    last_windows(prefs).into_iter().filter(|window| !window.main).map(|window| window.selection).collect()
}

/// Whether no window has put the message the core gave back in its composer yet.
pub fn first_to_put_back(message_id: &str, cx: &mut App) -> bool {
    cx.default_global::<Windows>().put_back.insert(message_id.to_string())
}

/// Opens the first store's window, and the windows the app last had beside it, in their order,
/// the one that was in front last.
pub fn reopen(primary: Entity<Store>, cx: &mut App) {
    let saved = last_windows(&primary.read(cx).prefs);
    if saved.len() < 2 {
        return open(primary, None, cx);
    }
    cx.default_global::<Windows>().held = true;
    let main = saved.iter().position(|window| window.main).unwrap_or(0);
    for (index, window) in saved.into_iter().enumerate() {
        let [x, y, width, height] = window.frame;
        let frame = Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) };
        let bounds = Some(crate::app_window::on_display(Some(frame), cx));
        if index == main {
            open(primary.clone(), bounds, cx);
            continue;
        }
        let Some((bridge, events, prefs)) = primary.read(cx).open_port() else { continue };
        let store = cx.new(|cx| Store::beside(bridge, events, prefs, Some(window.selection), cx));
        store.update(cx, |store, _| store.opened_draft_preview = window.preview);
        crate::app_menu::follow_store(&store, cx);
        open(store, bounds, cx);
    }
    cx.default_global::<Windows>().held = false;
    save(cx);
}

/// The window moved or changed its size.
pub fn moved(window: AnyWindowHandle, frame: Bounds<Pixels>, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    let Some(kept) = windows.stacked.iter_mut().find(|(kept, _)| *kept == window) else { return };
    kept.1 = frame;
    save(cx);
}

/// The window came to the front.
pub fn activated(window: AnyWindowHandle, cx: &mut App) {
    let stacked = &mut cx.default_global::<Windows>().stacked;
    let Some(index) = stacked.iter().position(|(kept, _)| *kept == window) else { return };
    let kept = stacked.remove(index);
    stacked.push(kept);
    save(cx);
}

/// The window closed. The app quits with its last window, which is kept as it was. Another's store
/// is done, and the first one has the drafts written in it.
pub fn closed(window: AnyWindowHandle, store: &Entity<Store>, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.stacked.retain(|(kept, _)| *kept != window);
    if windows.stacked.is_empty() || windows.held {
        return;
    }
    if let Some(primary) = primary(cx).filter(|primary| primary != store) {
        let drafts = store.update(cx, |store, _| store.give_drafts());
        primary.update(cx, |primary, cx| {
            primary.take_drafts(drafts);
            cx.notify();
        });
    }
    save(cx);
}

/// The app quits: what the windows show is kept as it is now, before they close.
pub fn quit(cx: &mut App) {
    save(cx);
    cx.default_global::<Windows>().held = true;
}

/// Keeps the open windows, back to front, for the next launch: what each shows and where. The
/// first store takes the `main` one, which is another's while its window is closed.
pub fn save(cx: &mut App) {
    let Some(primary) = primary(cx) else { return };
    let Some(windows) = cx.try_global::<Windows>() else { return };
    if windows.held {
        return;
    }
    let shown = shown(cx);
    let mut saved: Vec<Saved> = windows
        .stacked
        .iter()
        .filter_map(|(window, frame)| {
            let store = &shown.iter().find(|(shown, _)| shown == window)?.1;
            let frame = [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height].map(f32::from);
            let (main, store) = (*store == primary, store.read(cx));
            let preview = store.opened_draft_preview.clone();
            Some(Saved { selection: store.kept_selection(), preview, frame, main })
        })
        .collect();
    if saved.is_empty() {
        return;
    }
    if !saved.iter().any(|window| window.main) {
        saved[0].main = true;
    }
    if windows.saved == saved {
        return;
    }
    let store = primary.read(cx);
    let mut prefs = store.prefs.clone();
    if let Some(main) = saved.iter().find(|window| window.main)
        && main.selection != store.kept_selection()
    {
        prefs.set("selection", main.selection.clone());
        prefs.set("openedDraftPreview", &main.preview);
    }
    prefs.set(SAVED_KEY, &saved);
    cx.default_global::<Windows>().saved = saved;
}
