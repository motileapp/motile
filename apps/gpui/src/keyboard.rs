//! The keyboard shortcuts, as the Mac app's `ShortcutMonitor` runs them: every key press meets
//! the user's rules before the menus and the focused view see it, the threads' keys show in the
//! sidebar while the modifiers that open them are held, and Esc does what nothing focused claimed.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::models::ComposerPickerPart;
use crate::panel::state::PanelTab;
use crate::store::shortcuts::KeyPress;
use crate::store::skills::SkillKey;
use crate::store::{ComposerScope, Store};
use crate::thread::find_bar::FindHelp;

/// The commands that open the command panel on a page, which also go from one page to another
/// or close it while it is open.
const PANEL_TOGGLES: [&str; 5] =
    ["commandPalette.toggle", "threadPicker.toggle", "filePicker.toggle", "projectSearch.toggle", "appearance.choose"];

/// The commands that run again while their keys are held.
const REPEATING: [&str; 4] = ["thread.previous", "thread.next", "rightPanel.nextTab", "rightPanel.previousTab"];

thread_local! {
    /// The key being handled was sent by the dev driver, not the system.
    static SYNTHETIC: Cell<bool> = const { Cell::new(false) };
}

/// The store of the window the keys were pressed in.
fn store_of(window: &Window, cx: &App) -> Option<Entity<Store>> {
    crate::windows::store_of(window.window_handle(), cx).or_else(|| crate::windows::active_store(cx))
}

pub fn install(cx: &mut App) {
    cx.intercept_keystrokes(move |event, window, cx| {
        crate::store::engaged::touched();
        let Some(store) = store_of(window, cx) else { return };
        if handle(&store, event, window, cx) {
            cx.stop_propagation();
        }
    })
    .detach();
    cx.observe_keystrokes(move |event, window, cx| {
        let keystroke = &event.keystroke;
        if event.action.is_some() || keystroke.key != "escape" || keystroke.modifiers.modified() {
            return;
        }
        // The server's screen takes Esc while it has the keyboard, and the links canvas when it used it.
        if crate::screen::picture::has_keyboard(window, cx) || crate::settings::links::took_escape() {
            return;
        }
        let Some(store) = store_of(window, cx) else { return };
        store.update(cx, |store, cx| {
            if store.escape(cx) {
                cx.notify();
            }
        });
    })
    .detach();
    #[cfg(target_os = "macos")]
    watch_modifiers(cx);
}

/// Runs the command the press has, when one does. Whether it was taken.
fn handle(store: &Entity<Store>, event: &KeystrokeEvent, window: &mut Window, cx: &mut App) -> bool {
    if store.read(cx).recording_shortcut.is_some() {
        record(store, &event.keystroke, cx);
        return true;
    }
    // The server's screen takes every key while it has the keyboard.
    if let Some(taken) = crate::screen::picture::take_key(&event.keystroke, window, cx) {
        return taken;
    }
    // A terminal takes the keys the shell answers while it has the keyboard.
    if let Some(taken) = crate::panel::terminal::take_key(&event.keystroke, window, cx) {
        return taken;
    }
    if crate::ui::modal::is_open(cx) || crate::ui::menu::is_open(cx) {
        return false;
    }
    // The links canvas takes the keys it knows while it has the keyboard.
    if let Some(taken) = crate::settings::links::take_key(&event.keystroke, window, cx) {
        return taken;
    }
    let state = store.read(cx);
    if matches!(event.keystroke.key.as_str(), "escape" | "backspace" | "delete") && state.dictation.shortcut_held() {
        store.update(cx, |store, cx| {
            store.cancel_held_dictation();
            cx.notify();
        });
        return true;
    }
    if state.viewing.is_some() {
        return false;
    }
    let Some(press) = press_of(&event.keystroke) else { return false };
    let editing = event.context_stack.iter().any(|context| context.contains("Input"));
    let composing = editing && event.context_stack.iter().any(|context| context.contains("Composer"));
    if let Some(key) = SkillKey::of(&event.keystroke).filter(|_| composing && state.skill_menu_takes_keys()) {
        store.update(cx, |store, cx| store.skill_key(key, cx));
        return true;
    }
    let mut context = state.shortcut_context(composing, editing);
    if state.right_panel.is_open && matches!(state.panel_tabs().active, Some(PanelTab::File(_))) {
        context.push("imageShown");
    }
    if crate::panel::code_view::with_keys(window, cx).is_some_and(|view| view.read(cx).finds()) {
        context.push("findOpen");
    }
    if crate::panel::terminal::has_keyboard(window, cx) {
        context.push("terminalFocus");
    }
    let Some(command) = state.shortcuts.command_for(&press, &context).map(String::from) else { return false };
    // The command panel takes its own keys, the digits of its rows among them.
    if state.panel.is_some() && !PANEL_TOGGLES.contains(&command.as_str()) {
        return false;
    }
    if is_repeat() && !REPEATING.contains(&command.as_str()) {
        return true;
    }
    perform(store, &command, window, cx)
}

/// The key a shortcut field records: the press with its modifiers. Esc alone stops it.
fn record(store: &Entity<Store>, keystroke: &Keystroke, cx: &mut App) {
    let key = press_of(keystroke).filter(|press| !press.is_escape()).map(|press| press.rule());
    store.update(cx, |store, cx| {
        if let Some(field) = store.recording_shortcut.take() {
            store.recorded_shortcut = Some((field, key));
        }
        cx.notify();
    });
}

/// Runs the command: what the window does itself here, the rest in the store. Whether there was
/// anything to do.
pub fn perform(store: &Entity<Store>, command: &str, window: &mut Window, cx: &mut App) -> bool {
    if matches!(command, "find.open" | "find.next" | "find.previous")
        && let Some(view) = crate::panel::code_view::with_keys(window, cx)
    {
        let help = FindHelp::new(&store.read(cx).shortcuts);
        view.update(cx, |view, cx| view.find_command(command, help, window, cx));
        return true;
    }
    match command {
        "rightPanel.close" => {
            close(store, window.window_handle(), cx);
            true
        }
        "composer.effort" | "composer.access" => {
            if store.read(cx).composer_away() || shown("modelPicker.toggle", cx).is_none() {
                return false;
            }
            let part =
                if command == "composer.effort" { ComposerPickerPart::Effort } else { ComposerPickerPart::Access };
            store.update(cx, |store, cx| {
                store.composer_picker = (store.composer_picker != Some(part)).then_some(part);
                store.composer_picker_scope = ComposerScope::Main;
                store.composer_access_open = store.composer_picker == Some(ComposerPickerPart::Access);
                cx.notify();
            });
            true
        }
        "find.open" => {
            if !store.read(cx).finds() {
                return false;
            }
            let selected = gpui_kit::base::TextSelection::selected_text(window, cx);
            let line = selected.lines().next().unwrap_or_default().trim().to_string();
            let query = (!line.is_empty() && line.len() <= 200).then_some(line);
            store.update(cx, |store, cx| {
                store.open_find(query, None, cx);
                cx.notify();
            });
            true
        }
        "image.zoomIn" | "image.zoomOut" | "image.actualSize" | "image.zoomToFit" => {
            crate::media::zoom::ZoomableImage::command(command, cx)
        }
        "modelPicker.toggle" | "composer.workspace" => !store.read(cx).composer_away() && press(command, window, cx),
        "composer.server" if !store.read(cx).composer_away() && press(command, window, cx) => true,
        _ => store.update(cx, |store, cx| {
            let done = store.perform(command, cx);
            if done {
                cx.notify();
            }
            done
        }),
    }
}

/// Leaves a route, else closes the right panel's tab, else the window, which ends the app as
/// on the Mac. The window is busy with the key until it has been handled.
fn close(store: &Entity<Store>, window: AnyWindowHandle, cx: &mut App) {
    let store = store.clone();
    cx.defer(move |cx| {
        if !crate::settings::is_main_window(window, cx) {
            let _ = window.update(cx, |_, window, _| window.remove_window());
            return;
        }
        let closed = store.update(cx, |store, cx| {
            cx.notify();
            if store.route_shown() {
                store.close_route();
                return true;
            }
            if store.shown_page().is_some() {
                store.close_page();
                return true;
            }
            store.close_active_tab()
        });
        if !closed {
            cx.quit();
        }
    });
}

/// Runs `dispatch` as keys the dev driver sends, which never repeat.
pub fn synthetic<R>(dispatch: impl FnOnce() -> R) -> R {
    SYNTHETIC.set(true);
    let result = dispatch();
    SYNTHETIC.set(false);
    result
}

/// The key the system is handing over, unless the dev driver sent it.
#[cfg(target_os = "macos")]
fn key_down() -> Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> {
    use objc2_app_kit::{NSApplication, NSEventType};
    if SYNTHETIC.get() {
        return None;
    }
    let main = objc2::MainThreadMarker::new()?;
    let event = NSApplication::sharedApplication(main).currentEvent()?;
    (event.r#type() == NSEventType::KeyDown).then_some(event)
}

/// The key of the system's event being handled, with its device's modifier flags, unless the dev
/// driver sent it: only the Mac's events say which key it is by its place.
#[cfg(target_os = "macos")]
pub fn system_key() -> Option<(u16, u64)> {
    use objc2_app_kit::{NSApplication, NSEventType};
    if SYNTHETIC.get() {
        return None;
    }
    let main = objc2::MainThreadMarker::new()?;
    let event = NSApplication::sharedApplication(main).currentEvent()?;
    let kind = event.r#type();
    let key = kind == NSEventType::KeyDown || kind == NSEventType::KeyUp || kind == NSEventType::FlagsChanged;
    key.then(|| (event.keyCode(), event.modifierFlags().0 as u64))
}

#[cfg(not(target_os = "macos"))]
pub fn system_key() -> Option<(u16, u64)> {
    None
}

/// The press as the rules name it: by the key's place and the layout's letters, as the Mac app's
/// `KeyNames` does, when the system's event is at hand; else as GPUI names it.
pub fn press_of(keystroke: &Keystroke) -> Option<KeyPress> {
    #[cfg(target_os = "macos")]
    if let Some(event) = key_down() {
        use objc2_app_kit::NSEventModifierFlags;
        let typed = event.charactersIgnoringModifiers().map(|typed| typed.to_string());
        let flags = event.modifierFlags();
        let key = crate::store::shortcuts::TypedKey { code: event.keyCode(), typed: typed.as_deref() };
        return KeyPress::of_key(
            key,
            flags.contains(NSEventModifierFlags::Command),
            flags.contains(NSEventModifierFlags::Control),
            flags.contains(NSEventModifierFlags::Option),
            flags.contains(NSEventModifierFlags::Shift),
        );
    }
    KeyPress::of(keystroke)
}

/// Whether the key being handled is the system repeating a held key.
pub fn is_repeat() -> bool {
    #[cfg(target_os = "macos")]
    return key_down().is_some_and(|event| event.isARepeat());
    #[cfg(not(target_os = "macos"))]
    false
}

/// Tells the store which modifiers are held, for the threads' keys in the sidebar: GPUI says so
/// off the Mac, as the window draws.
#[cfg(not(target_os = "macos"))]
pub fn watch_modifiers_in(store: &Entity<Store>, window: &mut Window) {
    let store = store.clone();
    window.on_modifiers_changed(move |event, _, cx| {
        let held = Modifiers {
            platform: event.modifiers.platform,
            control: event.modifiers.control,
            alt: event.modifiers.alt,
            shift: event.modifiers.shift,
            function: false,
        };
        store.update(cx, |store, cx| {
            store.hold_modifiers(held, cx);
            cx.notify();
        });
    });
}

/// The Mac's own monitor of the modifiers says which are held.
#[cfg(target_os = "macos")]
pub fn watch_modifiers_in(_: &Entity<Store>, _: &mut Window) {}

/// Tells the store which modifiers are held, for the threads' keys in the sidebar.
#[cfg(target_os = "macos")]
fn watch_modifiers(cx: &mut App) {
    use std::ptr::NonNull;

    use futures::StreamExt;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};

    let (sender, mut held) = futures::channel::mpsc::unbounded::<Modifiers>();
    let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor an event that lives while it runs.
        let flags = unsafe { event.as_ref() }.modifierFlags();
        let _ = sender.unbounded_send(Modifiers {
            platform: flags.contains(NSEventModifierFlags::Command),
            control: flags.contains(NSEventModifierFlags::Control),
            alt: flags.contains(NSEventModifierFlags::Option),
            shift: flags.contains(NSEventModifierFlags::Shift),
            function: false,
        });
        event.as_ptr()
    });
    // SAFETY: the block hands back the event it was given.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::FlagsChanged, &block) };
    // The monitor watches for as long as the app runs.
    std::mem::forget(monitor);
    cx.spawn(async move |cx| {
        while let Some(held) = held.next().await {
            cx.update(|cx| {
                let Some(store) = crate::windows::active_store(cx) else { return };
                store.update(cx, |store, cx| {
                    store.hold_modifiers(held, cx);
                    cx.notify();
                });
            });
        }
    })
    .detach();
}

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// The controls a shortcut presses, where they were drawn in the last frame: the composer's
/// menus. One that says what a press does is pressed by doing it; another by a click.
#[derive(Default)]
struct Targets {
    drawing: HashMap<&'static str, (Bounds<Pixels>, Option<Press>)>,
    drawn: HashMap<&'static str, (Bounds<Pixels>, Option<Press>)>,
}

impl Global for Targets {}

/// Fills its parent, which makes the parent the control the command's shortcut presses.
pub fn target(command: &'static str) -> impl IntoElement {
    target_doing(command, None)
}

/// The same for a control whose press the shortcut does itself, so that the pointer, which
/// may rest on another control, isn't moved.
pub fn target_pressing(command: &'static str, press: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    target_doing(command, Some(Rc::new(press)))
}

fn target_doing(command: &'static str, press: Option<Press>) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            cx.default_global::<Targets>().drawing.insert(command, (bounds, press));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// Forgets the controls that weren't drawn this frame. The window's root runs it last.
pub fn end_frame(cx: &mut App) {
    let targets = cx.default_global::<Targets>();
    targets.drawn = std::mem::take(&mut targets.drawing);
}

/// Where the control of the command was drawn in the last frame, if it is on screen.
fn shown(command: &str, cx: &App) -> Option<Bounds<Pixels>> {
    let bounds = cx.try_global::<Targets>().and_then(|targets| targets.drawn.get(command).map(|(bounds, _)| *bounds));
    bounds.filter(|bounds| bounds.size.width > px(0.))
}

/// Presses the control of the command, if it is on screen: does what it does, or clicks it and
/// puts the pointer back.
fn press(command: &str, window: &mut Window, cx: &mut App) -> bool {
    let Some(bounds) = shown(command, cx) else { return false };
    let does =
        cx.try_global::<Targets>().and_then(|targets| targets.drawn.get(command).and_then(|(_, press)| press.clone()));
    if let Some(does) = does {
        window.defer(cx, move |window, cx| does(window, cx));
        return true;
    }
    let center = bounds.center();
    window.defer(cx, move |window, cx| {
        let back = window.mouse_position();
        let modifiers = Modifiers::default();
        for event in [
            PlatformInput::MouseMove(MouseMoveEvent { position: center, pressed_button: None, modifiers }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: center,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: center,
                modifiers,
                click_count: 1,
            }),
            PlatformInput::MouseMove(MouseMoveEvent { position: back, pressed_button: None, modifiers }),
        ] {
            window.dispatch_event(event, cx);
        }
    });
    true
}
