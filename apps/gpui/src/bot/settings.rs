//! A bot's settings, a page in place of its chat: its face, name and description, its
//! instructions, how its agent runs, and whether it alerts. The Mac app's `BotSettingsView`.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::BotView;
use motile_core::bots::face::drawing;
use motile_protocol::wire::{
    Access, Agent, AgentAccount, Bot, BotChange, BotColor, BotFace, BotFile, BotShape, ModelInfo,
};

use super::PageFrame;
use crate::composer::picker::{self, ModelPicker, Opens, PickerTarget};
use crate::models::{Server, access_detail};
use crate::panel::state::Loaded;
use crate::settings::layout::{self, Cut};
use crate::store::settings::SettingsSection;
use crate::store::{ModelChoices, Store, model_choices};
use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::menu::Anchor;
use crate::ui::{ActionButton, InputField, Spinner, Switch, TextArea, Variant, divider_on, icons, text_area_state};

const FACE: f32 = 80.;
/// How wide a row's field is, beside what the row is about.
pub const FIELD_WIDTH: f32 = 300.;

/// What the settings change of the bot's face and alerts, kept until they are saved.
#[derive(Clone, PartialEq)]
struct Draft {
    shape: BotShape,
    color: BotColor,
    muted: bool,
}

/// The model the settings give the bot, under an account of its agent, with its effort and
/// access, kept until they are saved.
#[derive(Clone, PartialEq)]
struct ModelDraft {
    agent: Agent,
    account: String,
    model: Option<String>,
    effort: String,
    access: Access,
}

/// The model draft, and whether its picker is open.
struct ModelField {
    draft: ModelDraft,
    open: bool,
}

/// The settings' model draft, as the model picker reads and changes it.
struct BotTarget {
    store: Entity<Store>,
    server_id: String,
    field: Entity<ModelField>,
}

impl BotTarget {
    fn draft<'a>(&self, cx: &'a App) -> &'a ModelDraft {
        &self.field.read(cx).draft
    }

    /// The models the bot can run: every agent's, where its server moves bots between agents.
    fn models(&self, cx: &App) -> Vec<ModelInfo> {
        let Some(server) = self.server(cx) else { return Vec::new() };
        let agent = self.draft(cx).agent;
        let switches = server.switches_accounts();
        server.models.iter().filter(|model| switches || model.agent == agent).cloned().collect()
    }

    fn change(&self, cx: &mut App, change: impl FnOnce(&mut ModelDraft)) {
        self.field.update(cx, |field, cx| {
            change(&mut field.draft);
            cx.notify();
        });
    }
}

impl PickerTarget for BotTarget {
    fn server<'a>(&self, cx: &'a App) -> Option<&'a Server> {
        self.store.read(cx).server(Some(&self.server_id))
    }

    fn choices(&self, cx: &App) -> Vec<ModelChoices> {
        let Some(server) = self.server(cx) else { return Vec::new() };
        model_choices(server, &self.models(cx))
    }

    fn model(&self, cx: &App) -> Option<ModelInfo> {
        let draft = self.draft(cx);
        let offered: Vec<ModelInfo> = self.models(cx).into_iter().filter(|model| model.agent == draft.agent).collect();
        Server::model(draft.model.as_deref(), Some(&draft.account), &offered).cloned()
    }

    fn account(&self, cx: &App) -> Option<AgentAccount> {
        let model = self.model(cx)?;
        self.server(cx)?.account(Some(&self.draft(cx).account), model.agent).cloned()
    }

    fn effort(&self, cx: &App) -> Option<String> {
        let model = self.model(cx)?;
        if model.efforts.is_empty() {
            return None;
        }
        let effort = &self.draft(cx).effort;
        if model.efforts.contains(effort) {
            return Some(effort.clone());
        }
        Some(model.default_effort.clone().unwrap_or_default())
    }

    fn access(&self, cx: &App) -> Access {
        self.draft(cx).access
    }

    /// Keeps the effort where the model offers it, else takes the model's default.
    fn set_model(&self, model: &ModelInfo, account: &AgentAccount, cx: &mut App) {
        let (model, account) = (model.clone(), account.id.clone());
        self.change(cx, move |draft| {
            if !model.efforts.is_empty() && !model.efforts.contains(&draft.effort) {
                draft.effort = model.default_effort.clone().unwrap_or_default();
            }
            draft.agent = model.agent;
            draft.account = account;
            draft.model = Some(model.id);
        });
    }

    fn set_effort(&self, effort: &str, cx: &mut App) {
        let effort = effort.to_string();
        self.change(cx, move |draft| draft.effort = effort);
    }

    fn set_access(&self, access: Access, cx: &mut App) {
        self.change(cx, move |draft| draft.access = access);
    }

    fn close(&self, cx: &mut App) {
        self.field.update(cx, |field, cx| {
            field.open = false;
            cx.notify();
        });
    }
}

pub struct BotSettingsRoute {
    store: Entity<Store>,
    pub bot_id: String,
    bot: Bot,
    name: Entity<InputState>,
    description: Entity<InputState>,
    instructions: Loaded<String>,
    edited: Option<Entity<TextareaState>>,
    draft: Draft,
    opened: Draft,
    model: Entity<ModelField>,
    opened_model: ModelDraft,
    /// The model picker, while it is open.
    picker: Option<Entity<ModelPicker>>,
    model_anchor: Anchor,
    server_id: String,
    saving: bool,
    pub frame: PageFrame,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl BotSettingsRoute {
    pub fn new(store: Entity<Store>, view: &BotView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bot = view.bot.clone();
        let bot_id = bot.id.clone();
        let draft = Draft { shape: bot.face.shape, color: bot.face.color, muted: bot.muted };
        let model_draft = ModelDraft {
            agent: bot.agent,
            account: bot.agent_account.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone().unwrap_or_default(),
            access: bot.access,
        };
        let model = cx.new(|_| ModelField { draft: model_draft.clone(), open: false });
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name").default_value(bot.name.clone()));
        let description = cx
            .new(|cx| InputState::new(window, cx).placeholder("What it is for").default_value(bot.description.clone()));
        // The page has the keys, for ⌘S, until a field is clicked.
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut subscriptions: Vec<Subscription> = [&name, &description]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.save(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                })
            })
            .collect();
        subscriptions.push(cx.observe_in(&model, window, |this, _, window, cx| this.follow_model(window, cx)));
        let page = cx.weak_entity();
        store.update(cx, |store, _| {
            store.read_bot_file(&bot_id, BotFile::Instructions, move |_, read, cx| {
                let _ = page.update(cx, |page, cx| {
                    match read {
                        Ok(text) => {
                            // What was typed meanwhile stays; otherwise the field starts again from what was read.
                            if page.instructions.value() != Some(&text) && page.edited_instructions(cx).is_none() {
                                page.edited = None;
                            }
                            page.instructions = Loaded::Ready(text);
                        }
                        Err(message) if page.instructions.value().is_none() => {
                            page.instructions = Loaded::Failed(message)
                        }
                        Err(_) => {}
                    }
                    cx.notify();
                });
            })
        });
        Self {
            store,
            bot_id,
            bot,
            name,
            description,
            // The instructions as last read, if they were, while they are read again.
            instructions: view.instructions.clone().map_or(Loaded::Loading, Loaded::Ready),
            edited: None,
            opened: draft.clone(),
            draft,
            model,
            opened_model: model_draft,
            picker: None,
            model_anchor: Anchor::default(),
            server_id: view.server_id.clone(),
            saving: false,
            frame: PageFrame::new(),
            focus,
            _subscriptions: subscriptions,
        }
    }

    fn target(&self) -> BotTarget {
        BotTarget { store: self.store.clone(), server_id: self.server_id.clone(), field: self.model.clone() }
    }

    /// Opens the model picker while the field asks for it.
    fn follow_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.model.read(cx).open;
        if open && self.picker.is_none() {
            let (store, anchor, target) = (self.store.clone(), self.model_anchor.clone(), Rc::new(self.target()));
            self.picker = Some(cx.new(|cx| ModelPicker::new(store, anchor, target, Opens::Dropdown, window, cx)));
        } else if !open {
            self.picker = None;
        }
        cx.notify();
    }

    /// What `update_bot` is sent: only what changed since the settings opened.
    fn change(&self, cx: &App) -> BotChange {
        let mut change = BotChange::default();
        let name = self.name.read(cx).value().trim().to_string();
        if !name.is_empty() && name != self.bot.name {
            change.name = Some(name);
        }
        let description = self.description.read(cx).value().trim().to_string();
        if description != self.bot.description {
            change.description = Some(description);
        }
        let (draft, opened) = (&self.draft, &self.opened);
        if (draft.shape, draft.color) != (opened.shape, opened.color) {
            change.face = Some(BotFace { shape: draft.shape, color: draft.color });
        }
        if draft.muted != opened.muted {
            change.muted = Some(draft.muted);
        }
        let (draft, opened) = (&self.model.read(cx).draft, &self.opened_model);
        if (&draft.model, &draft.account) != (&opened.model, &opened.account) {
            change.model = draft.model.clone();
            change.agent_account = Some(draft.account.clone());
        }
        if draft.effort != opened.effort {
            change.effort = Some(draft.effort.clone());
        }
        if draft.access != opened.access {
            change.access = Some(draft.access);
        }
        change
    }

    /// The instructions as edited, when they differ from what was read.
    fn edited_instructions(&self, cx: &App) -> Option<String> {
        let read = self.instructions.value()?;
        let edited = self.edited.as_ref()?.read(cx).value().to_string();
        (edited != *read).then_some(edited)
    }

    fn changed(&self, cx: &App) -> bool {
        self.change(cx) != BotChange::default() || self.edited_instructions(cx).is_some()
    }

    /// Saves what changed and leaves the page, once the instructions are written when they changed.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.name.read(cx).value().trim().is_empty() || !self.changed(cx) {
            return;
        }
        let change = self.change(cx);
        let instructions = self.edited_instructions(cx);
        let (bot_id, page) = (self.bot_id.clone(), cx.weak_entity());
        self.saving = instructions.is_some();
        self.store.update(cx, |store, cx| {
            if change != BotChange::default() {
                store.update_bot(&bot_id, change);
            }
            let Some(text) = instructions else {
                store.bots.editing = None;
                return cx.notify();
            };
            store.write_bot_file(&bot_id, BotFile::Instructions, text, move |store, written, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.saving = false;
                    cx.notify();
                });
                if written {
                    store.bots.editing = None;
                }
            });
        });
        cx.notify();
    }

    fn instructions_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        match &self.instructions {
            Loaded::Loading => div()
                .w_full()
                .min_h(px(80.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.muted_foreground)
                .child(Spinner::regular().render(cx))
                .into_any_element(),
            Loaded::Failed(message) => {
                div().text_size(TextSize::Xs).text_color(c.destructive).child(message.clone()).into_any_element()
            }
            Loaded::Ready(text) => {
                let text = text.clone();
                let placeholder = format!("Who {} is and how it works", self.bot.name);
                if self.edited.is_none() {
                    let state = text_area_state(placeholder, 8, 24, window, cx);
                    state.update(cx, |state, cx| state.set_value(text, window, cx));
                    let changes = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    });
                    self._subscriptions.push(changes);
                    self.edited = Some(state);
                }
                let Some(edited) = &self.edited else { return div().into_any_element() };
                TextArea::new(edited).size(ControlSize::Large).monospaced(true).into_any_element()
            }
        }
    }

    fn pick<T>(
        cx: &Context<Self>,
        update: impl Fn(&mut Draft, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let page = cx.weak_entity();
        move |value, _, cx| {
            let _ = page.update(cx, |page, cx| {
                update(&mut page.draft, value);
                cx.notify();
            });
        }
    }

    /// The face large in the middle, with its pickers under it.
    fn face(&self, cx: &Context<Self>) -> AnyElement {
        let draft = &self.draft;
        let picker = super::face_picker(
            "bot-settings",
            draft.shape,
            draft.color,
            Self::pick(cx, |draft, shape| draft.shape = shape),
            Self::pick(cx, |draft, color| draft.color = color),
            cx,
        );
        div()
            .py(px(8.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .child(bot_face(&drawing(draft.shape), face_color(draft.color.token(), cx), FACE))
            .child(picker)
            .into_any_element()
    }

    fn profile(&self, cx: &Context<Self>) -> AnyElement {
        let field = |input: &Entity<InputState>| {
            div()
                .w(px(FIELD_WIDTH))
                .child(InputField::new(input).size(ControlSize::Large).surface(Surface::Card))
                .into_any_element()
        };
        let rows = vec![
            layout::row(vec![layout::label("Name", None, None, Cut::Wraps, cx)], vec![field(&self.name)])
                .into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            layout::row(
                vec![layout::label(
                    "Description",
                    Some("What it is for, in a line. It shows under its name.".into()),
                    None,
                    Cut::Wraps,
                    cx,
                )],
                vec![field(&self.description)],
            )
            .into_any_element(),
        ];
        layout::group("bot.profile", "Profile", None, true, rows, cx)
    }

    fn agent(&self, cx: &Context<Self>) -> AnyElement {
        let field = self.model.clone();
        let model = picker::field_on(
            "bot-model",
            &self.target(),
            ControlSize::Large,
            Surface::Card,
            Variant::Outline,
            self.picker.is_some(),
            &self.model_anchor,
            move |_, cx| {
                field.update(cx, |field, cx| {
                    field.open = !field.open;
                    cx.notify();
                })
            },
            cx,
        )
        // As wide as what it shows.
        .w_auto();
        let access = self.model.read(cx).draft.access;
        let label = layout::label("Model", Some(access_detail(access).into()), None, Cut::Wraps, cx);
        let mut rows = vec![layout::row(vec![label], vec![model.into_any_element()]).into_any_element()];
        let store = self.store.read(cx);
        let server_id = store.bots.bots.get(&self.bot_id).map(|view| view.server_id.clone());
        if let Some(server) = store.server(server_id.as_deref()) {
            let c = colors(cx);
            let value = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(TextSize::Sm)
                .text_color(c.muted_foreground)
                .child(icons::symbol(server.icon, IconSize::text(TextSize::Sm)).text_color(c.muted_foreground))
                .child(server.short_name.clone());
            rows.push(divider_on(Surface::Card, cx).into_any_element());
            let label = layout::label("Server", None, None, Cut::Wraps, cx);
            rows.push(layout::row_with(vec![label], vec![value.into_any_element()], 0.).into_any_element());
        }
        layout::group("bot.agent", "Agent", None, true, rows, cx)
    }

    /// The servers it controls, its own first, and those that control its server. Edit Links,
    /// which leaves the settings, waits until nothing is left unsaved.
    fn server_access(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let server_id = store.bots.bots.get(&self.bot_id).map(|view| view.server_id.clone());
        let access = store.server(server_id.as_deref())?.access.clone();
        let handle = self.store.clone();
        let edit: super::server_access::EditLinks = std::rc::Rc::new(move |_, cx| {
            handle.update(cx, |store, cx| {
                store.bots.editing = None;
                store.open_settings_lit(SettingsSection::Servers, "links", cx);
                cx.notify();
            })
        });
        let edit = (!self.changed(cx)).then_some(edit);
        Some(super::server_access::group("bot.access", &access, edit, cx))
    }

    fn notifications(&self, cx: &Context<Self>) -> AnyElement {
        let caption = "No alerts or notifications from it. It still works and shows what it says.";
        let switch =
            Switch::new("bot-muted", self.draft.muted).on_change(Self::pick(cx, |draft, muted| draft.muted = muted));
        let rows = vec![
            layout::switch_row(vec![layout::label("Mute", Some(caption.into()), None, Cut::Wraps, cx)], switch)
                .into_any_element(),
        ];
        layout::group("bot.notifications", "Notifications", None, true, rows, cx)
    }

    /// Deleting the bot, which leaves the page for the question whether to.
    fn delete(&self, cx: &Context<Self>) -> AnyElement {
        let (store, bot_id) = (self.store.clone(), self.bot_id.clone());
        let button = ActionButton::new("bot-delete", "Delete Bot").danger().large().on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.bots.editing = None;
                store.bots.deleting = Some(bot_id.clone());
                cx.notify();
            })
        });
        let caption = "Its chat, its memory, its home folder and the agents it started on its server are deleted.";
        let label = layout::label(format!("Delete {}", self.bot.name), Some(caption.into()), None, Cut::Wraps, cx);
        let rows = vec![layout::row(vec![label], vec![button.into_any_element()]).into_any_element()];
        layout::group("bot.delete", "Delete", None, true, rows, cx)
    }
}

impl Render for BotSettingsRoute {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let instructions = self.instructions_field(window, cx);
        let caption = "AGENTS.md in its home folder, which it reads before every turn.";
        let mut groups = vec![
            self.face(cx),
            self.profile(cx),
            layout::group("bot.instructions", "Instructions", Some(caption), false, vec![instructions], cx),
            self.agent(cx),
        ];
        groups.extend(self.server_access(cx));
        groups.extend([self.notifications(cx), self.delete(cx)]);
        let page = cx.weak_entity();
        let blank = self.name.read(cx).value().trim().is_empty();
        let save = ActionButton::new("bot-settings-save", "Save")
            .primary()
            .pending(self.saving)
            .disabled(blank || !self.changed(cx))
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| page.save(cx));
            });
        self.frame
            .render("bot-settings", format!("{} Settings", self.bot.name), save, groups, &self.store, cx)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if super::is_save(event) {
                    this.save(cx);
                    cx.stop_propagation();
                }
            }))
            .children(self.picker.clone().map(|picker| picker::dropped(picker, &self.model_anchor, true, window)))
    }
}
