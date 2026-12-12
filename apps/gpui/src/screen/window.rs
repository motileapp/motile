//! A server's screen popped out of the app's window, in a window of its own that floats above
//! the other apps and keeps the screen's shape. Wayland lets no window do that, so there it only
//! floats over the thread.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::geometry::MINIMUM;
use super::picture::ScreenPicture;
use crate::store::Store;
use crate::store::screen::ScreenPlace;
use crate::theme::colors;

const START: (f32, f32) = (640., 400.);

pub struct ScreenWindow {
    store: Entity<Store>,
    server_id: String,
    picture: Entity<ScreenPicture>,
    /// The screen's size the window was last shaped for.
    shaped_for: Option<(u32, u32)>,
}

impl ScreenWindow {
    fn new(store: Entity<Store>, server_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picture =
            cx.new(|cx| ScreenPicture::new(store.clone(), server_id.clone(), ScreenPlace::Window, window, cx));
        let gone = server_id.clone();
        cx.on_release(move |this, cx| {
            this.store.update(cx, |store, _| store.screens.windows.remove(&gone));
        })
        .detach();
        Self { store, server_id, picture, shaped_for: None }
    }

    /// Gives the window the screen's shape, at its width, once the screen says its size.
    fn shape(&mut self, window: &mut Window, cx: &App) {
        let shown = self.store.read(cx).screens.shown.get(&self.server_id);
        let Some(size) =
            shown.map(|shown| (shown.width, shown.height)).filter(|(width, height)| *width > 0 && *height > 0)
        else {
            return;
        };
        if self.shaped_for == Some(size) {
            return;
        }
        self.shaped_for = Some(size);
        let width = window.viewport_size().width;
        window.resize(gpui_kit::size(width, width * (size.1 as f32 / size.0 as f32)));
        keep_aspect(window, size);
    }
}

impl Render for ScreenWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shape(window, cx);
        div().size_full().bg(colors(cx).background).child(self.picture.clone())
    }
}

/// Whether a screen can be popped out of this window: not under Wayland.
pub fn can_pop_out(window: &Window) -> bool {
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw());
        !matches!(handle, Ok(RawWindowHandle::Wayland(_)))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        true
    }
}

/// Opens the server's screen in a window of its own, or brings the one it has forward.
pub fn open(store: Entity<Store>, server_id: String, cx: &mut App) {
    if let Some(window) = store.read(cx).screens.windows.get(&server_id).copied() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let title = screen_title(store.read(cx), &server_id);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(START.0), px(START.1)), cx))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        kind: if cfg!(target_os = "macos") || cfg!(target_os = "linux") {
            WindowKind::Floating
        } else {
            WindowKind::Normal
        },
        focus: false,
        window_min_size: Some(size(px(MINIMUM.0), px(MINIMUM.1))),
        app_id: Some("app.motile.motile".into()),
        window_decorations: Some(WindowDecorations::Server),
        ..Default::default()
    };
    let opening = store.clone();
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let background = colors(cx).background;
        crate::app_window::set_background(window, background);
        float_above_apps(window);
        cx.new(|cx| ScreenWindow::new(opening, server_id.clone(), window, cx))
    });
    match opened {
        Ok((window, _)) => store.update(cx, |store, _| {
            store.screens.windows.insert(server_id, window);
        }),
        Err(error) => tracing::error!("the screen's window couldn't open: {error:#}"),
    }
}

/// Keeps the window above every app, on every space and beside full screen apps.
#[cfg(target_os = "macos")]
fn float_above_apps(window: &Window) {
    use objc2_app_kit::NSWindowCollectionBehavior;
    let Some(native) = crate::app_window::native(window) else { return };
    native.setHidesOnDeactivate(false);
    native.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
}

#[cfg(windows)]
fn float_above_apps(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    // SAFETY: the handle is the window's, alive while it is borrowed.
    unsafe {
        SetWindowPos(handle.hwnd.get() as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// X11's window managers keep it above the app's window.
#[cfg(not(any(target_os = "macos", windows)))]
fn float_above_apps(_: &Window) {}

/// Has the system keep the screen's shape as the window is resized.
#[cfg(target_os = "macos")]
fn keep_aspect(window: &Window, (width, height): (u32, u32)) {
    let Some(native) = crate::app_window::native(window) else { return };
    native.setContentAspectRatio(objc2_foundation::NSSize::new(f64::from(width), f64::from(height)));
}

#[cfg(not(target_os = "macos"))]
fn keep_aspect(_: &Window, _: (u32, u32)) {}

/// What a screen's window is titled: its server's name, or its bot's screen.
fn screen_title(store: &Store, screen_id: &str) -> String {
    let (server_id, bot_id) = crate::store::screen::screen_parts(screen_id);
    if let Some(bot) = bot_id.and_then(|bot_id| store.bot(bot_id)) {
        return format!("{}'s screen", bot.bot.name);
    }
    store.server(Some(server_id)).map_or("Screen".to_string(), |server| server.short_name.clone())
}
