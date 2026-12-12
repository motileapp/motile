//! The New Bot page, in place of the thread: the face large, its pickers, its name and its server
//! in the middle, and the way back in the top bar.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::face::drawing;

use crate::store::Store;
use crate::theme::{self, ControlSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::{ActionButton, InputField, Select};

const FORM_WIDTH: f32 = 400.;
const FACE: f32 = 96.;

pub struct NewBotRoute {
    store: Entity<Store>,
    name: Entity<InputState>,
    /// How far the title starts from the pane's left edge: past the window's buttons when the
    /// sidebar is hidden.
    pub title_inset: f32,
    moving: std::rc::Rc<std::cell::Cell<bool>>,
    focused: bool,
    _subscriptions: Vec<Subscription>,
}

impl NewBotRoute {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let written = store.read(cx).bots.new_bot.as_ref().map(|form| form.name.clone()).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name").default_value(written));
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name, window, |this, name, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    let written = name.read(cx).value().to_string();
                    this.store.update(cx, |store, cx| {
                        let Some(form) = store.bots.new_bot.as_mut() else { return };
                        form.name = written;
                        cx.notify();
                    });
                }
                InputEvent::PressEnter { .. } => this.create(cx),
                _ => {}
            }),
        ];
        Self {
            store,
            name,
            title_inset: 20.,
            moving: Default::default(),
            focused: false,
            _subscriptions: subscriptions,
        }
    }

    fn create(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.create_bot(None);
            cx.notify();
        });
    }

    fn form(&self, cx: &mut Context<Self>) -> Option<Div> {
        let store = self.store.read(cx);
        let form = store.bots.new_bot.as_ref()?;
        let tint = face_color(form.color.token(), cx);
        let servers = store.bot_servers();
        let (on_shape, on_color) = (self.store.clone(), self.store.clone());
        let picker = super::face_picker(
            "new-bot",
            form.shape,
            form.color,
            move |shape, _, cx| {
                on_shape.update(cx, |store, cx| {
                    let Some(form) = store.bots.new_bot.as_mut() else { return };
                    form.shape = shape;
                    cx.notify();
                })
            },
            move |color, _, cx| {
                on_color.update(cx, |store, cx| {
                    let Some(form) = store.bots.new_bot.as_mut() else { return };
                    form.color = color;
                    cx.notify();
                })
            },
            cx,
        );
        let server = (servers.len() > 1).then(|| {
            let ids: Vec<String> = servers.iter().map(|server| server.id.clone()).collect();
            let selected = ids.iter().position(|id| Some(id) == form.server_id.as_ref());
            let handle = self.store.clone();
            Select::new(
                "new-bot-server",
                servers.iter().map(|server| SharedString::from(server.name.clone())).collect(),
                selected,
            )
            .size(ControlSize::Large)
            .disabled(form.creating)
            .on_select(move |index, _, cx| {
                handle.update(cx, |store, cx| {
                    let Some(form) = store.bots.new_bot.as_mut() else { return };
                    form.server_id = ids.get(index).cloned();
                    cx.notify();
                })
            })
        });
        let create = cx.entity().downgrade();
        Some(
            div()
                .w(px(FORM_WIDTH))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(24.))
                .child(bot_face(&drawing(form.shape), tint, FACE))
                .child(picker)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(InputField::new(&self.name).size(ControlSize::Large))
                        .children(server),
                )
                .child(
                    div().w_full().child(
                        ActionButton::new("create-bot", "Create Bot")
                            .primary()
                            .large()
                            .fills(true)
                            .pending(form.creating)
                            .disabled(form.trimmed_name().is_empty() || servers.is_empty())
                            .on_click(move |_, _, cx| {
                                let _ = create.update(cx, |this, cx| this.create(cx));
                            }),
                    ),
                ),
        )
    }
}

impl Render for NewBotRoute {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            self.name.update(cx, |name, cx| name.focus(window, cx));
        }
        let c = colors(cx);
        let size = ControlSize::Regular;
        let store = self.store.clone();
        let back = ActionButton::new("new-bot-back", "Back")
            .symbol("arrow-left")
            .ghost()
            .help("Back to the threads (Esc)")
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.close_route();
                    cx.notify();
                })
            });
        let top_bar = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(theme::TOP_BAR))
            .pl(px(self.title_inset))
            .flex()
            .items_center()
            .gap(px(size.padding()))
            .child(div().ml(px(size.symbol_outset() - size.padding())).mr(px(-size.padding())).child(back))
            .child(div().w(px(1.)).h(px(14.)).bg(c.border))
            .child(div().text_size(size.text_size()).font_weight(FontWeight::MEDIUM).child("New Bot"));
        let form = self.form(cx);
        div()
            .id("new-bot-route")
            .occlude()
            .size_full()
            .relative()
            .bg(c.background)
            .text_color(c.foreground)
            .child(div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(
                div().id("new-bot-scroll").size_full().overflow_y_scroll().child(
                    div().w_full().min_h_full().py(px(48.)).flex().items_center().justify_center().children(form),
                ),
            ))
            .child(crate::ui::window_drag_strip("new-bot-top-bar", theme::TOP_BAR, &self.moving))
            .child(top_bar)
    }
}
