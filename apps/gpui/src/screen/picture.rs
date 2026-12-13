//! The server's screen where it is shown: the latest picture fitted to the view, which takes the
//! pointer and, once clicked, every key, with what the server says over it, or why it can't be
//! shown.

use std::cell::RefCell;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::screen::{ScreenStatus, ScreenView};
use motile_protocol::screen::ScreenInput;

use super::keys;
use crate::panel::pull_request::{panel_loading, panel_message};
use crate::store::Store;
use crate::store::screen::ScreenPlace;
use crate::theme::{ControlSize, IconSize, Opacity, Radius, Surface, TextSize, colors};
use crate::ui::{ActionButton, Chip, CommandBox, InputField, Spinner, Variant, icons, popover_card};
use motile_core::computer_use::ScreenSetupView;

thread_local! {
    /// The picture that has the keyboard, which the window's keys go to before anything else.
    static FOCUSED: RefCell<Option<WeakEntity<ScreenPicture>>> = const { RefCell::new(None) };
}

/// How far a wheel's line scrolls, in points of this screen.
const LINE_HEIGHT: f32 = 12.;
const UNLOCK_WIDTH: f32 = 260.;
const EMPTY_NOTE_WIDTH: f32 = 320.;

pub struct ScreenPicture {
    store: Entity<Store>,
    server_id: String,
    place: ScreenPlace,
    focus: FocusHandle,
    /// The pointer's buttons held down on the picture: 1 the left, 2 the middle, 4 the right.
    buttons: u8,
    /// Where the pointer last was on the screen, as parts of it.
    pointer: (f64, f64),
    /// The keys sent down and not yet up, and the modifiers the server was told are held.
    held: Vec<&'static str>,
    modifiers: Modifiers,
    unlock: Option<Entity<UnlockForm>>,
    _subscriptions: Vec<Subscription>,
}

impl ScreenPicture {
    pub fn new(
        store: Entity<Store>,
        server_id: String,
        place: ScreenPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let pictures = store.read(cx).screens.pictures.clone();
        let viewer = cx.entity_id();
        let subscriptions = vec![
            cx.observe(&pictures, |_, _, cx| cx.notify()),
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.on_focus(&focus, window, |_, _, cx| {
                FOCUSED.set(Some(cx.entity().downgrade()));
                cx.notify();
            }),
            cx.on_blur(&focus, window, |this, _, cx| {
                this.let_go(cx);
                cx.notify();
            }),
        ];
        cx.on_release(move |this, cx| {
            this.let_go(cx);
            this.store.update(cx, |store, cx| store.unwatch_screen(viewer, cx));
        })
        .detach();
        Self {
            store,
            server_id,
            place,
            focus,
            buttons: 0,
            pointer: (0.5, 0.5),
            held: Vec::new(),
            modifiers: Modifiers::default(),
            unlock: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn server_id(&self) -> &str {
        &self.server_id
    }

    fn send(&self, input: ScreenInput, cx: &mut App) {
        let server_id = self.server_id.clone();
        self.store.update(cx, |store, _| store.screen_input(&server_id, input));
    }

    /// Lets go of the keys and the buttons held on the server, as the picture loses the keyboard.
    fn let_go(&mut self, cx: &mut App) {
        for code in std::mem::take(&mut self.held) {
            self.send(ScreenInput::Key { code: code.to_string(), down: false }, cx);
        }
        self.modifiers = Modifiers::default();
        if self.buttons != 0 {
            self.buttons = 0;
            let (x, y) = self.pointer;
            self.send(ScreenInput::Pointer { x, y, buttons: 0 }, cx);
        }
    }

    // The pointer

    /// The point as parts of the screen, from its top left corner: while a button is held it may
    /// be off the picture.
    fn place_of(&self, position: Point<Pixels>, picture: Bounds<Pixels>) -> Option<(f64, f64)> {
        if picture.size.width <= px(0.) || picture.size.height <= px(0.) {
            return None;
        }
        let x = f64::from((position.x - picture.origin.x) / picture.size.width);
        let y = f64::from((position.y - picture.origin.y) / picture.size.height);
        if self.buttons == 0 && !((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)) {
            return None;
        }
        Some((x.clamp(0., 1.), y.clamp(0., 1.)))
    }

    fn point(&mut self, position: Point<Pixels>, picture: Bounds<Pixels>, cx: &mut App) {
        let Some((x, y)) = self.place_of(position, picture) else { return };
        self.pointer = (x, y);
        self.send(ScreenInput::Pointer { x, y, buttons: self.buttons }, cx);
    }

    /// Copies on the server what was copied here, if it changed, before what may paste it there.
    fn share_clipboard(&self, cx: &mut App) {
        let server_id = self.server_id.clone();
        self.store.update(cx, |store, cx| store.share_clipboard(&server_id, cx));
    }

    fn press(&mut self, button: u8, down: bool, position: Point<Pixels>, picture: Bounds<Pixels>, cx: &mut App) {
        if down {
            self.share_clipboard(cx);
            self.buttons |= button;
        } else {
            self.buttons &= !button;
        }
        self.point(position, picture, cx);
    }

    fn scroll(&mut self, event: &ScrollWheelEvent, picture: Bounds<Pixels>, screen_width: u32, cx: &mut App) {
        let Some((x, y)) = self.place_of(event.position, picture) else { return };
        let (dx, dy) = match event.delta {
            ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
            ScrollDelta::Lines(delta) => (delta.x * LINE_HEIGHT, delta.y * LINE_HEIGHT),
        };
        let scale = screen_width as f32 / f32::from(picture.size.width);
        let (dx, dy) = (f64::from(-dx * scale), f64::from(-dy * scale));
        if dx == 0. && dy == 0. {
            return;
        }
        self.send(ScreenInput::Scroll { x, y, dx, dy }, cx);
    }

    // The keys

    fn send_key(&mut self, code: &'static str, down: bool, cx: &mut App) {
        if down && !self.held.contains(&code) {
            self.held.push(code);
        } else if !down {
            self.held.retain(|held| *held != code);
        }
        self.send(ScreenInput::Key { code: code.to_string(), down }, cx);
    }

    /// The modifiers held with a key go down before it, when no key of their own said so.
    fn hold_modifiers(&mut self, modifiers: Modifiers, cx: &mut App) {
        for (code, down) in keys::modifier_changes(self.modifiers, modifiers) {
            self.send_key(code, down, cx);
        }
        self.modifiers = modifiers;
    }

    fn key_down(&mut self, keystroke: &Keystroke, cx: &mut App) {
        self.hold_modifiers(keystroke.modifiers, cx);
        let code = crate::keyboard::system_key().and_then(|(code, _)| keys::code_of_mac_key(code));
        let Some(code) = code.or_else(|| keys::code_of_key(&keystroke.key)) else { return };
        // A key the system repeats while it is held goes down once: the server repeats it. Only
        // the Mac says which presses are repeats; elsewhere a key down again is one.
        let repeat = if cfg!(target_os = "macos") { crate::keyboard::is_repeat() } else { self.held.contains(&code) };
        if repeat {
            return;
        }
        if keystroke.modifiers.platform || keystroke.modifiers.control {
            self.share_clipboard(cx);
        }
        self.send_key(code, true, cx);
        // AppKit never says that a key pressed with Command went up.
        if cfg!(target_os = "macos") && keystroke.modifiers.platform {
            self.send_key(code, false, cx);
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, cx: &mut App) {
        let code = crate::keyboard::system_key().and_then(|(code, _)| keys::code_of_mac_key(code));
        let Some(code) = code.or_else(|| keys::code_of_key(&event.keystroke.key)) else { return };
        if self.held.contains(&code) {
            self.send_key(code, false, cx);
        }
    }

    /// A modifier went down or up: the Mac says which of its keys, by its side, unless another
    /// program posted the change.
    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, cx: &mut App) {
        let system = crate::keyboard::system_key();
        if let Some((key, flags)) = system
            && let Some(code) = keys::code_of_mac_key(key)
        {
            if code == "CapsLock" {
                self.send_key(code, true, cx);
                self.send_key(code, false, cx);
                self.modifiers = event.modifiers;
                return;
            }
            if let Some(down) = keys::mac_modifier_down(key, flags, event.modifiers) {
                if down != self.held.contains(&code) {
                    self.send_key(code, down, cx);
                }
                self.modifiers = event.modifiers;
                return;
            }
        }
        self.hold_modifiers(event.modifiers, cx);
    }

    // Drawing

    /// The corners of the box it floats in, which it is drawn inside.
    fn radius(&self) -> f32 {
        if self.place == ScreenPlace::Float { super::float::RADIUS } else { 0. }
    }

    /// The picture, fitted into `bounds` with the screen's shape.
    fn fitted(bounds: Bounds<Pixels>, screen: Option<&ScreenView>) -> Bounds<Pixels> {
        let Some(screen) = screen.filter(|screen| screen.width > 0 && screen.height > 0) else { return bounds };
        let aspect = screen.width as f32 / screen.height as f32;
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let size = if width / height > aspect { size(height * aspect, height) } else { size(width, width / aspect) };
        let origin = point(
            f32::from(bounds.origin.x) + (width - size.width) / 2.,
            f32::from(bounds.origin.y) + (height - size.height) / 2.,
        );
        Bounds::new(point(px(origin.x), px(origin.y)), gpui_kit::size(px(size.width), px(size.height)))
    }

    /// Draws the picture and takes the pointer over it, and asks the server for as many pixels as
    /// the view has.
    fn stage(&self, screen: Option<ScreenView>, interactive: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.store.read(cx).screens.pictures.read(cx).of(&self.server_id);
        let this = cx.entity().downgrade();
        let watcher = (cx.entity().downgrade(), self.store.downgrade(), self.server_id.clone());
        let radius = self.radius();
        let focus = self.focus.clone();
        canvas(
            move |bounds, window, cx| {
                let (picture, store, server_id) = watcher;
                let pixels =
                    super::pixels(f32::from(bounds.size.width), f32::from(bounds.size.height), window.scale_factor());
                if let (Some(picture), Some(store)) = (picture.upgrade(), store.upgrade()) {
                    let viewer = picture.entity_id();
                    cx.defer(move |cx| {
                        store.update(cx, |store, cx| store.watch_screen(viewer, &server_id, pixels, cx))
                    });
                }
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, _| {
                let fitted = Self::fitted(bounds, screen.as_ref());
                if let Some(image) = image {
                    let _ = window.paint_image(fitted, fitted, Corners::all(px(radius)), image, 0, false);
                }
                if !interactive {
                    return;
                }
                let screen_width = screen.as_ref().map_or(0, |screen| screen.width);
                let hovered = hitbox.clone();
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let over = hovered.is_hovered(window);
                    let _ = on.update(cx, |this, cx| {
                        if over || this.buttons != 0 {
                            this.point(event.position, fitted, cx);
                        }
                    });
                });
                let (hovered, on, focus) = (hitbox.clone(), this.clone(), focus.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    let over = hovered.is_hovered(window);
                    // A press anywhere else gives the keyboard back.
                    if phase == DispatchPhase::Capture && !over && focus.is_focused(window) {
                        return window.blur(cx);
                    }
                    if phase != DispatchPhase::Bubble || !over {
                        return;
                    }
                    let Some(button) = button_bit(event.button) else { return };
                    window.focus(&focus, cx);
                    let _ = on.update(cx, |this, cx| this.press(button, true, event.position, fitted, cx));
                    cx.stop_propagation();
                });
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    let Some(button) = button_bit(event.button).filter(|_| phase == DispatchPhase::Bubble) else {
                        return;
                    };
                    let _ = on.update(cx, |this, cx| {
                        if this.buttons & button != 0 {
                            this.press(button, false, event.position, fitted, cx);
                        }
                    });
                });
                let (hovered, on) = (hitbox, this.clone());
                window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hovered.should_handle_scroll(window) {
                        return;
                    }
                    let _ = on.update(cx, |this, cx| this.scroll(event, fitted, screen_width, cx));
                    cx.stop_propagation();
                });
            },
        )
        .size_full()
    }

    /// What the server says over the picture: that it comes, that it asks for the lock screen's
    /// user and password, or that it failed.
    fn over(
        &mut self,
        screen: Option<&ScreenView>,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = colors(cx);
        let radius = px(self.radius());
        if !asks {
            self.unlock = None;
        }
        if asks {
            let form = self
                .unlock
                .get_or_insert_with(|| {
                    let (store, server_id) = (self.store.clone(), self.server_id.clone());
                    cx.new(|cx| UnlockForm::new(store, server_id, window, cx))
                })
                .clone();
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(c.background.opacity(c.opacity(Opacity::Overlay)))
                    .child(form)
                    .into_any_element(),
            );
        }
        match screen.map(|screen| screen.status) {
            None | Some(ScreenStatus::Connecting | ScreenStatus::NeedsUnlock) => {
                Some(div().absolute().inset_0().child(panel_loading(cx)).into_any_element())
            }
            Some(ScreenStatus::Showing) => None,
            Some(ScreenStatus::Failed) => {
                let message =
                    screen.and_then(|screen| screen.message.clone()).unwrap_or("The screen can't be shown.".into());
                let (store, server_id) = (self.store.clone(), self.server_id.clone());
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(radius)
                        .p(px(24.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .bg(c.background)
                        .child(
                            div().text_size(TextSize::Xs).text_color(c.muted_foreground).text_center().child(message),
                        )
                        .child(ActionButton::new("screen-retry", "Try Again").symbol("rotate-cw").on_click(
                            move |_, _, cx| {
                                store.update(cx, |store, cx| {
                                    store.retry_screen(&server_id, cx);
                                    cx.notify();
                                })
                            },
                        ))
                        .into_any_element(),
                )
            }
        }
    }
}

impl ScreenPicture {
    /// What a server's screen needs before it shows: the macOS permissions to allow, with the
    /// button that opens their page there, or, without a desktop, turning computer use on or
    /// installing what its screen needs, with the command to copy.
    fn setup_message(&self, setup: ScreenSetupView, server: crate::models::Server, cx: &mut Context<Self>) -> Div {
        let c = colors(cx);
        let store = self.store.clone();
        let opener = (self.store.clone(), server.clone());
        div()
            .size_full()
            .p(px(crate::panel::EMPTY_PADDING))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(
                div().text_size(TextSize::Xs).text_color(c.muted_foreground).text_center().child(setup.message.clone()),
            )
            .when_some(setup.command.clone(), |message, command| {
                message
                    .child(div().w_full().max_w(px(520.)).child(CommandBox::new("screen-setup-command", Some(command))))
            })
            .when(setup.turns_on, |message| {
                message.child(
                    ActionButton::new("screen-turn-on", "Turn On Computer Use")
                        .symbol("monitor")
                        .variant(Variant::Primary)
                        .on_click(move |_, _, cx| {
                            store.update(cx, |store, cx| {
                                store.set_computer_use(true, &server);
                                cx.notify();
                            })
                        }),
                )
            })
            .when_some(setup.opens.clone().filter(|_| !setup.turns_on), |message, opens| {
                let (store, server) = opener;
                message.child(
                    ActionButton::new("screen-open-settings", opens.label.clone())
                        .symbol("settings")
                        .variant(Variant::Primary)
                        .on_click(move |_, _, cx| {
                            store.update(cx, |store, _| store.open_privacy_settings(opens.pane, &server))
                        }),
                )
            })
            .when(!setup.turns_on && setup.starting, |message| {
                message.child(
                    div()
                        .text_color(c.muted_stronger_foreground)
                        .child(Spinner::new(ControlSize::Large.symbol()).render(cx)),
                )
            })
    }
}

impl Render for ScreenPicture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let (server_id, bot_id) = crate::store::screen::screen_parts(&self.server_id);
        let setup = store
            .server(Some(server_id))
            .filter(|server| server.connected() && bot_id.is_none())
            .and_then(|server| server.screen_setup.clone().map(|setup| (setup, server.clone())));
        if let Some((setup, server)) = setup {
            self.unlock = None;
            return div()
                .id("screen-picture")
                .size_full()
                .bg(c.background)
                .child(self.setup_message(setup, server, cx));
        }
        if let Some(reason) = store.screen_unavailable(&self.server_id) {
            self.unlock = None;
            return div().id("screen-picture").size_full().bg(c.background).child(panel_message(reason, false, cx));
        }
        let screen = store.screens.shown.get(&self.server_id).cloned();
        let failed = screen.as_ref().is_some_and(|screen| screen.status == ScreenStatus::Failed);
        let asks = store.screen_asks_to_unlock(&self.server_id) && !failed;
        let showing = screen.as_ref().is_some_and(|screen| screen.status == ScreenStatus::Showing);
        let locked = showing && screen.as_ref().is_some_and(|screen| screen.locked);
        // A float is only watched.
        let interactive = showing && !asks && self.place != ScreenPlace::Float;
        let empty = interactive && screen.as_ref().is_some_and(|screen| screen.empty);
        let radius = self.radius();
        let over = self.over(screen.as_ref(), asks, window, cx);
        div()
            .id("screen-picture")
            .key_context("ScreenPicture")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .rounded(px(radius))
            .bg(c.background)
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| this.key_up(event, cx)))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, _, cx| this.modifiers_changed(event, cx)),
            )
            .child(self.stage(screen, interactive, cx))
            .children(over)
            .when(locked && self.place != ScreenPlace::Tab, |picture| {
                picture.child(div().absolute().left(px(8.)).bottom(px(8.)).child(locked_chip(c.warning)))
            })
            .when(empty, |picture| {
                picture.child(
                    div().absolute().inset_0().p(px(16.)).flex().items_center().justify_center().child(empty_note(cx)),
                )
            })
    }
}

/// Says over the wallpaper that no app is open on the screen computer use gives the agents.
fn empty_note(cx: &App) -> Div {
    let c = colors(cx);
    let text = div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.foreground)
                .child("Nothing is open yet"),
        )
        .child(
            div()
                .text_size(TextSize::Xs)
                .text_color(c.muted_foreground)
                .child("This is the screen computer use gives agents. The apps they open show up here."),
        );
    let note = div()
        .max_w(px(EMPTY_NOTE_WIDTH))
        .p(px(12.))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().pt(px(1.)).text_color(c.muted_foreground).child(icons::symbol("app-window", IconSize::Md)))
        .child(text);
    popover_card(note, Radius::LG, cx)
}

/// The chip that says the picture is of the lock screen.
pub fn locked_chip(tone: Hsla) -> Chip {
    Chip::new("Locked").icon("lock").tone(tone).compact(true)
}

fn button_bit(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(1),
        MouseButton::Middle => Some(2),
        MouseButton::Right => Some(4),
        _ => None,
    }
}

/// Hands the key to the picture that has the keyboard, before the app's shortcuts and menus see
/// it: `None` when no picture has it, `Some(false)` for a modifier pressed alone, which the
/// picture hears of as a change of the modifiers.
pub fn take_key(keystroke: &Keystroke, window: &Window, cx: &mut App) -> Option<bool> {
    let picture = focused(window, cx)?;
    if matches!(keystroke.key.as_str(), "shift" | "control" | "alt" | "platform" | "function") {
        return Some(false);
    }
    picture.update(cx, |picture, cx| picture.key_down(keystroke, cx));
    Some(true)
}

/// The picture that has the keyboard, while one does.
fn focused(window: &Window, cx: &App) -> Option<Entity<ScreenPicture>> {
    let picture = FOCUSED.with_borrow(|focused| focused.as_ref().and_then(WeakEntity::upgrade))?;
    picture.read(cx).focus.is_focused(window).then_some(picture)
}

pub fn has_keyboard(window: &Window, cx: &App) -> bool {
    focused(window, cx).is_some()
}

/// Asks for the Mac's user and password to unlock its lock screen.
pub struct UnlockForm {
    store: Entity<Store>,
    server_id: String,
    user: Entity<InputState>,
    password: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl UnlockForm {
    fn new(store: Entity<Store>, server_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept = store.read(cx).screen_user(&server_id);
        let known = !kept.is_empty();
        let user = cx.new(|cx| InputState::new(window, cx).placeholder("User").default_value(kept));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Password"));
        if known {
            password.update(cx, |password, cx| password.focus(window, cx));
        }
        let to_password = password.clone();
        let subscriptions = vec![
            cx.subscribe_in(&user, window, move |_, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    to_password.update(cx, |password, cx| password.focus(window, cx));
                }
            }),
            cx.subscribe_in(&password, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.unlock(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe(&user, |_, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    cx.notify();
                }
            }),
        ];
        Self { store, server_id, user, password, _subscriptions: subscriptions }
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let user = self.user.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        if user.is_empty() || password.is_empty() {
            return;
        }
        let server_id = self.server_id.clone();
        self.store.update(cx, |store, cx| {
            store.unlock_screen(&server_id, user, password);
            cx.notify();
        });
        self.password.update(cx, |password, cx| password.set_value("", window, cx));
    }
}

impl Render for UnlockForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let name = store
            .server(Some(crate::store::screen::screen_parts(&self.server_id).0))
            .map_or("The server".to_string(), |server| server.short_name.clone());
        let refused = store.screen_unlock_refused(&self.server_id);
        let filled = !self.user.read(cx).value().is_empty() && !self.password.read(cx).value().is_empty();
        let card = div()
            .w(px(UNLOCK_WIDTH))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(c.foreground)
                    .child(icons::symbol("lock", IconSize::Sm))
                    .child(
                        div()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{name} is locked")),
                    ),
            )
            .child(InputField::new(&self.user).surface(Surface::Popover))
            .child(InputField::new(&self.password).secure(true).surface(Surface::Popover))
            .when(refused, |card| {
                card.child(div().text_size(TextSize::Xs).text_color(c.destructive).child("Wrong user or password"))
            })
            .child(
                ActionButton::new("screen-unlock", "Unlock")
                    .symbol("lock-open")
                    .primary()
                    .fills(true)
                    .surface(Surface::Popover)
                    .disabled(!filled)
                    .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
            );
        popover_card(card, Radius::LG, cx)
    }
}
