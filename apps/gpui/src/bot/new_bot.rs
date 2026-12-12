//! The New Bot page, in place of the thread: the face large, its pickers, its name, its server and
//! its model in the middle, and the way back in the top bar.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::face::drawing;
use motile_protocol::wire::{Access, AgentAccount, ModelInfo};

use crate::composer::picker::{self, ModelPicker, Opens, PickerTarget};
use crate::models::Server;
use crate::store::bots::{NewBotForm, NewBotRuns};
use crate::store::{ModelChoices, Store, model_choices};
use crate::theme::{self, ControlSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::menu::Anchor;
use crate::ui::{ActionButton, InputField, Select};

const FORM_WIDTH: f32 = 400.;
const FACE: f32 = 96.;

/// The New Bot page's model, effort and access, as the model picker reads and changes them.
struct NewBotTarget {
    store: Entity<Store>,
}

impl NewBotTarget {
    fn runs(&self, cx: &App) -> Option<NewBotRuns> {
        let store = self.store.read(cx);
        let form = store.bots.new_bot.as_ref()?;
        store.new_bot_runs(form, store.new_bot_server(form)?)
    }

    fn change(&self, cx: &mut App, change: impl FnOnce(&mut NewBotForm)) {
        self.store.update(cx, |store, cx| {
            let Some(form) = store.bots.new_bot.as_mut() else { return };
            change(form);
            cx.notify();
        });
    }
}

impl PickerTarget for NewBotTarget {
    fn server<'a>(&self, cx: &'a App) -> Option<&'a Server> {
        let store = self.store.read(cx);
        store.new_bot_server(store.bots.new_bot.as_ref()?)
    }

    fn choices(&self, cx: &App) -> Vec<ModelChoices> {
        self.server(cx).map(|server| model_choices(server, &server.models)).unwrap_or_default()
    }

    fn model(&self, cx: &App) -> Option<ModelInfo> {
        self.runs(cx).map(|runs| runs.model)
    }

    fn account(&self, cx: &App) -> Option<AgentAccount> {
        self.runs(cx).map(|runs| runs.account)
    }

    fn effort(&self, cx: &App) -> Option<String> {
        self.runs(cx)?.effort
    }

    fn access(&self, cx: &App) -> Access {
        self.store.read(cx).bots.new_bot.as_ref().map_or(Access::Auto, |form| form.access)
    }

    /// Keeps the effort where the model offers it, else takes the model's default.
    fn set_model(&self, model: &ModelInfo, account: &AgentAccount, cx: &mut App) {
        let effort = self.effort(cx);
        let (model, account) = (model.clone(), account.id.clone());
        self.change(cx, move |form| {
            form.effort = (!model.efforts.is_empty()).then(|| match effort {
                Some(effort) if model.efforts.contains(&effort) => effort,
                _ => model.default_effort.clone().unwrap_or_default(),
            });
            form.model = Some(model.id);
            form.agent_account = Some(account);
        });
    }

    fn set_effort(&self, effort: &str, cx: &mut App) {
        let effort = effort.to_string();
        self.change(cx, move |form| form.effort = Some(effort));
    }

    fn set_access(&self, access: Access, cx: &mut App) {
        self.change(cx, move |form| form.access = access);
    }

    fn close(&self, cx: &mut App) {
        self.change(cx, |form| form.picking = false);
    }
}

pub struct NewBotRoute {
    store: Entity<Store>,
    name: Entity<InputState>,
    /// The model picker, while it is open.
    picker: Option<Entity<ModelPicker>>,
    model_anchor: Anchor,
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
            cx.observe_in(&store, window, |this, _, window, cx| this.follow_store(window, cx)),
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
            picker: None,
            model_anchor: Anchor::default(),
            title_inset: 20.,
            moving: Default::default(),
            focused: false,
            _subscriptions: subscriptions,
        }
    }

    /// Opens the model picker while the page asks for it.
    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picking = self.store.read(cx).bots.new_bot.as_ref().is_some_and(|form| form.picking);
        if picking && self.picker.is_none() {
            let (store, anchor) = (self.store.clone(), self.model_anchor.clone());
            let target = Rc::new(NewBotTarget { store: store.clone() });
            self.picker = Some(cx.new(|cx| ModelPicker::new(store, anchor, target, Opens::Dropdown, window, cx)));
        } else if !picking {
            self.picker = None;
        }
        cx.notify();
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
                    form.move_to(ids.get(index).cloned());
                    cx.notify();
                })
            })
        });
        let target = NewBotTarget { store: self.store.clone() };
        let runs = target.model(cx).is_some();
        let handle = self.store.clone();
        let model = picker::field(
            "new-bot-model",
            &target,
            ControlSize::Large,
            form.picking,
            &self.model_anchor,
            move |_, cx| {
                handle.update(cx, |store, cx| {
                    let Some(form) = store.bots.new_bot.as_mut().filter(|form| !form.creating) else { return };
                    form.picking = !form.picking;
                    cx.notify();
                })
            },
            cx,
        );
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
                        .children(server)
                        .child(model),
                )
                .child(
                    div().w_full().child(
                        ActionButton::new("create-bot", "Create Bot")
                            .primary()
                            .large()
                            .fills(true)
                            .pending(form.creating)
                            .disabled(form.trimmed_name().is_empty() || servers.is_empty() || !runs)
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
            .children(self.picker.clone().map(|picker| picker::dropped(picker, &self.model_anchor, window)))
    }
}
