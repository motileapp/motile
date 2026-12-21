//! Finding in the open thread, as a browser finds in a page: a card in the thread's top corner,
//! over the toast. The card itself is the one finding in a code view shows too. `FindBar.swift`.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::store::Store;
use crate::store::shortcuts::Shortcuts;
use crate::theme::{ControlSize, Radius, Surface, colors};
use crate::ui::{ActionButton, InputField, InputVariant};

const RADIUS: f32 = Radius::LG;
/// The buttons' corners run along the card's.
const MARGIN: f32 = RADIUS - ControlSize::Regular.radius();
pub const WIDTH: f32 = 380.;
const HEIGHT: f32 = ControlSize::Regular.height() + 2. * MARGIN;

/// The room above the bar, and between it and the toast under it.
pub const GAP: f32 = 6.;

/// How much lower the cards rest than right under the top bar, clear of the rows' fade under it,
/// so that it does nothing to them until they go under it.
pub const CLEAR_OF_TOP_BAR: f32 = crate::transcript::view::TOP_PADDING - GAP;

/// What the bar covers of the transcript's top, which a match is scrolled clear of: the gap above
/// it, itself, and room under it.
pub const COVER: f32 = GAP + CLEAR_OF_TOP_BAR + HEIGHT + 8.;

pub struct FindBar {
    store: Entity<Store>,
    card: Entity<FindCard>,
}

impl FindBar {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (queried, stepped, closed) = (store.clone(), store.clone(), store.clone());
        let card = cx.new(|cx| {
            FindCard::new(
                "find-bar",
                "Search in thread",
                FindHelp::new(&store.read(cx).shortcuts),
                FindCallbacks {
                    query: Rc::new(move |query, _, cx| {
                        queried.update(cx, |store, cx| {
                            store.set_find_query(query, cx);
                            cx.notify();
                        })
                    }),
                    step: Rc::new(move |back, _, cx| {
                        stepped.update(cx, |store, cx| {
                            store.step_find(back, cx);
                            cx.notify();
                        })
                    }),
                    close: Rc::new(move |_, cx| {
                        closed.update(cx, |store, cx| {
                            store.close_find(cx);
                            cx.notify();
                        })
                    }),
                },
                window,
                cx,
            )
        });
        Self { store, card }
    }
}

impl Render for FindBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let find = &store.find;
        let shown = FindShown {
            query: find.query.clone(),
            label: find.label(),
            count: find.count,
            searching: find.searching,
            focus_requests: find.focus_requests,
        };
        let help = FindHelp::new(&store.shortcuts);
        self.card.update(cx, |card, cx| {
            card.help = help;
            card.show(shown, window, cx);
        });
        div().w(px(WIDTH)).child(self.card.clone())
    }
}

/// What a find card shows: the query, how many matches there are and which one is current, and
/// the owner's last ask for the field to take the keys and select what it has.
pub struct FindShown {
    pub query: String,
    pub label: String,
    pub count: usize,
    /// Whether the search goes on through what isn't on this device, as a long thread's older turns.
    pub searching: bool,
    pub focus_requests: u64,
}

/// The tooltips of the buttons that step through the matches, with their keys.
#[derive(Clone, Default)]
pub struct FindHelp {
    previous: String,
    next: String,
}

impl FindHelp {
    pub fn new(shortcuts: &Shortcuts) -> Self {
        Self {
            previous: shortcuts.help_in("Previous match", "find.previous", &["findOpen"]),
            next: shortcuts.help_in("Next match", "find.next", &["findOpen"]),
        }
    }
}

/// What a find card's field and buttons do: the query typed, a step to the next match or with
/// `back` the one before, and closing.
pub struct FindCallbacks {
    pub query: OnQuery,
    pub step: OnStep,
    pub close: OnClose,
}

type OnQuery = Rc<dyn Fn(String, &mut Window, &mut App)>;
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type OnClose = Rc<dyn Fn(&mut Window, &mut App)>;

/// The card finding shows, as a browser's: the field, how many matches there are and which one is
/// current, and the buttons that go to the one before and the next and close it. Its last button's
/// corner runs along the card's. Return goes to the next match, with Shift the one before, and Esc
/// closes it.
pub struct FindCard {
    id: &'static str,
    input: Entity<InputState>,
    placeholder: &'static str,
    pub help: FindHelp,
    shown: FindShown,
    /// The owner's last ask for the field to take the keys that was done.
    focused_for: u64,
    callbacks: FindCallbacks,
    _subscription: Subscription,
}

impl FindCard {
    pub fn new(
        id: &'static str,
        placeholder: &'static str,
        help: FindHelp,
        callbacks: FindCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let query = input.read(cx).value().to_string();
                (this.callbacks.query.clone())(query, window, cx);
            }
            InputEvent::PressEnter { shift, .. } => (this.callbacks.step.clone())(*shift, window, cx),
            _ => {}
        });
        let shown =
            FindShown { query: String::new(), label: String::new(), count: 0, searching: false, focus_requests: 0 };
        Self { id, input, placeholder, help, shown, focused_for: 0, callbacks, _subscription: subscription }
    }

    /// Takes what to show. A new ask for the keys puts the query in the field and selects it.
    pub fn show(&mut self, shown: FindShown, window: &mut Window, cx: &mut Context<Self>) {
        if shown.focus_requests != self.focused_for {
            self.focused_for = shown.focus_requests;
            let query = shown.query.clone();
            self.input.update(cx, |input, cx| {
                if input.value() != query.as_str() {
                    input.set_value(query, window, cx);
                }
            });
            // A tick later, once the card is in the window and whatever had the keys let them go,
            // so that what is typed replaces what the field has.
            cx.on_next_frame(window, |this, window, cx| {
                this.input.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            });
        }
        self.shown = shown;
    }

    pub fn set_placeholder(&mut self, placeholder: &'static str, window: &mut Window, cx: &mut App) {
        if placeholder == self.placeholder {
            return;
        }
        self.placeholder = placeholder;
        self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
    }

    /// Whether the field has the keys.
    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }
}

impl Render for FindCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let (label, none) = (self.shown.label.clone(), self.shown.count == 0);
        let size = ControlSize::Regular;
        let step = |id: &'static str, symbol: &'static str, title: String, back: bool| {
            let step = self.callbacks.step.clone();
            ActionButton::icon(id, symbol, title)
                .surface(Surface::Popover)
                .disabled(none)
                .on_click(move |_, window, cx| step(back, window, cx))
        };
        let close = self.callbacks.close.clone();
        let escape = self.callbacks.close.clone();
        div()
            .id(self.id)
            .w_full()
            .max_w(px(WIDTH))
            .h(px(HEIGHT))
            .p(px(MARGIN - 1.))
            .bg(c.popover)
            .rounded(px(RADIUS))
            .border_1()
            .border_color(c.border_popover)
            .block_mouse_except_scroll()
            .flex()
            .items_center()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    escape(window, cx);
                }
            })
            .child(div().flex_1().min_w_0().h(px(size.height())).child(
                InputField::new(&self.input).icon("search").variant(InputVariant::Bare).surface(Surface::Popover),
            ))
            .when(self.shown.searching && !label.is_empty(), |bar| {
                bar.child(div().flex_none().pl(px(size.gap())).child(crate::ui::spinner(size.symbol(), cx)))
            })
            .when(!label.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex_none()
                        .px(px(size.gap()))
                        .text_size(size.text_size())
                        .text_color(if none { c.muted_stronger_foreground } else { c.muted_foreground })
                        .child(label),
                )
            })
            .child(
                div().flex_none().mx(px(size.gap())).w(px(1.)).h(px(size.height() - 2. * MARGIN)).bg(c.border_popover),
            )
            .child(step("find-previous", "chevron-up", self.help.previous.clone(), true))
            .child(step("find-next", "chevron-down", self.help.next.clone(), false))
            .child(
                ActionButton::icon("find-close", "x", "Close")
                    .surface(Surface::Popover)
                    .on_click(move |_, window, cx| close(window, cx)),
            )
    }
}
