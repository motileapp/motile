//! A bot's settings: its face, name and description, its instructions, how its agent runs, and
//! whether it alerts. The Mac app's `BotSettingsView`.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::BotView;
use motile_core::bots::face::drawing;
use motile_protocol::wire::{Access, Bot, BotChange, BotColor, BotFace, BotFile, BotShape};

use super::{FIELD_GAP, form_field, switch_row};
use crate::composer::effort_label;
use crate::models::{ACCESSES, AGENTS, ModelInfoExt, access_detail, access_label, agent_name};
use crate::panel::state::Loaded;
use crate::store::Store;
use crate::theme::{TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::{ActionButton, InputField, Select, Spinner, TextArea, sharing, text_area_state};

pub const WIDTH: f32 = 560.;
const FACE: f32 = 64.;
const EFFORT_WIDTH: f32 = 140.;

/// A model the bot can run, under one of its server's accounts.
#[derive(Clone)]
struct Choice {
    id: String,
    model: String,
    account: String,
    label: String,
    efforts: Vec<String>,
    default_effort: Option<String>,
}

impl Choice {
    /// The effort it runs at: `effort` when it offers it, else its default.
    fn effort(&self, effort: &str) -> String {
        if self.efforts.is_empty() || self.efforts.iter().any(|offered| offered == effort) {
            return effort.to_string();
        }
        self.default_effort.clone().or_else(|| self.efforts.first().cloned()).unwrap_or_default()
    }
}

/// What the settings change, kept until they are saved.
#[derive(Clone, PartialEq)]
struct Draft {
    shape: BotShape,
    color: BotColor,
    choice: Option<String>,
    effort: String,
    access: Access,
    muted: bool,
}

pub struct BotSettingsSheet {
    store: Entity<Store>,
    pub bot_id: String,
    bot: Bot,
    name: Entity<InputState>,
    description: Entity<InputState>,
    instructions: Loaded<String>,
    edited: Option<Entity<TextareaState>>,
    choices: Vec<Choice>,
    draft: Draft,
    opened: Draft,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

/// The models the bot can run on its server, each with its account.
fn choices(store: &Store, bot: &Bot, server_id: &str) -> Vec<Choice> {
    let Some(server) = store.server(Some(server_id)) else { return Vec::new() };
    let agents: Vec<_> = if server.switches_accounts() { AGENTS.to_vec() } else { vec![bot.agent] };
    agents
        .into_iter()
        .flat_map(|agent| server.accounts(agent).into_iter().map(move |account| (agent, account)))
        .flat_map(|(agent, account)| {
            server.models.iter().filter(|model| model.runs_under(account)).map(move |model| Choice {
                id: format!("{}/{}", account.id, model.id),
                model: model.id.clone(),
                account: account.id.clone(),
                label: format!("{} · {}", agent_name(agent), server.label(model, Some(&account.id))),
                efforts: model.effort_choices(),
                default_effort: model.default_effort.clone(),
            })
        })
        .collect()
}

impl BotSettingsSheet {
    pub fn new(store: Entity<Store>, view: &BotView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bot = view.bot.clone();
        let bot_id = bot.id.clone();
        let choices = choices(store.read(cx), &bot, &view.server_id);
        let picked = choices
            .iter()
            .find(|choice| choice.account == bot.agent_account && Some(&choice.model) == bot.model.as_ref())
            .or_else(|| choices.iter().find(|choice| choice.account == bot.agent_account))
            .or_else(|| choices.first());
        let effort = bot.effort.clone().unwrap_or_default();
        let draft = Draft {
            shape: bot.face.shape,
            color: bot.face.color,
            choice: picked.map(|choice| choice.id.clone()),
            effort: picked.map_or(effort.clone(), |choice| choice.effort(&effort)),
            access: bot.access,
            muted: bot.muted,
        };
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name").default_value(bot.name.clone()));
        let description = cx
            .new(|cx| InputState::new(window, cx).placeholder("What it is for").default_value(bot.description.clone()));
        name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
        let subscriptions = [&name, &description]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.save(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                })
            })
            .collect();
        let sheet = cx.weak_entity();
        store.update(cx, |store, _| {
            store.read_bot_file(&bot_id, BotFile::Instructions, move |_, read, cx| {
                let _ = sheet.update(cx, |sheet, cx| {
                    sheet.instructions = match read {
                        Ok(text) => Loaded::Ready(text),
                        Err(message) => Loaded::Failed(message),
                    };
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
            instructions: Loaded::Loading,
            edited: None,
            choices,
            opened: draft.clone(),
            draft,
            saving: false,
            _subscriptions: subscriptions,
        }
    }

    fn picked(&self) -> Option<&Choice> {
        self.choices.iter().find(|choice| Some(&choice.id) == self.draft.choice.as_ref())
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
        if draft.choice != opened.choice
            && let Some(picked) = self.picked()
        {
            change.model = Some(picked.model.clone());
            change.agent_account = Some(picked.account.clone());
        }
        if draft.effort != opened.effort {
            change.effort = Some(draft.effort.clone());
        }
        if draft.access != opened.access {
            change.access = Some(draft.access);
        }
        if draft.muted != opened.muted {
            change.muted = Some(draft.muted);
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

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.name.read(cx).value().trim().is_empty() {
            return;
        }
        let change = self.change(cx);
        let instructions = self.edited_instructions(cx);
        let (bot_id, sheet) = (self.bot_id.clone(), cx.weak_entity());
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
                let _ = sheet.update(cx, |sheet, cx| {
                    sheet.saving = false;
                    cx.notify();
                });
                if written {
                    store.bots.editing = None;
                }
            });
        });
        cx.notify();
    }

    fn close(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.bots.editing = None;
            cx.notify();
        });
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
                    let state = text_area_state(placeholder, 4, 10, window, cx);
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
                TextArea::new(edited).monospaced(true).into_any_element()
            }
        }
    }

    fn pick<T>(
        cx: &Context<Self>,
        update: impl Fn(&mut Draft, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let sheet = cx.weak_entity();
        move |value, _, cx| {
            let _ = sheet.update(cx, |sheet, cx| {
                update(&mut sheet.draft, value);
                cx.notify();
            });
        }
    }
}

impl Render for BotSettingsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let instructions = self.instructions_field(window, cx);
        let draft = self.draft.clone();
        let tint = face_color(draft.color.token(), cx);
        let picker = super::face_picker(
            "bot-settings",
            draft.shape,
            draft.color,
            Self::pick(cx, |draft, shape| draft.shape = shape),
            Self::pick(cx, |draft, color| draft.color = color),
            cx,
        );
        let choices = self.choices.clone();
        let picked = self.picked().cloned();
        let model = Select::new(
            "bot-model",
            choices.iter().map(|choice| SharedString::from(choice.label.clone())).collect(),
            choices.iter().position(|choice| Some(&choice.id) == draft.choice.as_ref()),
        )
        .on_select(Self::pick(cx, move |draft, index: usize| {
            let Some(choice) = choices.get(index) else { return };
            draft.choice = Some(choice.id.clone());
            draft.effort = choice.effort(&draft.effort);
        }));
        let efforts = picked.map(|choice| choice.efforts).unwrap_or_default();
        let reasoning = (!efforts.is_empty()).then(|| {
            let selected = efforts.iter().position(|effort| *effort == draft.effort);
            let labels = efforts.iter().map(|effort| SharedString::from(effort_label(effort))).collect();
            let select =
                Select::new("bot-effort", labels, selected).on_select(Self::pick(cx, move |draft, index: usize| {
                    let Some(effort) = efforts.get(index) else { return };
                    draft.effort = effort.clone();
                }));
            div().w(px(EFFORT_WIDTH)).flex_none().child(form_field("Reasoning", None, select, cx))
        });
        let access = Select::new(
            "bot-access",
            ACCESSES.iter().map(|access| SharedString::from(access_label(*access))).collect(),
            ACCESSES.iter().position(|access| *access == draft.access),
        )
        .on_select(Self::pick(cx, |draft, index: usize| {
            let Some(access) = ACCESSES.get(index) else { return };
            draft.access = *access;
        }));
        let mute = switch_row(
            "bot-muted",
            "Mute",
            "No alerts or notifications from it. It still works and shows what it says.",
            draft.muted,
            Self::pick(cx, |draft, muted| draft.muted = muted),
            cx,
        );
        let fields = div()
            .id("bot-settings-fields")
            .max_h(px(640.))
            .overflow_y_scroll()
            .pb(px(4.))
            .flex()
            .flex_col()
            .gap(px(FIELD_GAP))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(16.))
                    .child(bot_face(&drawing(draft.shape), tint, FACE))
                    .child(picker),
            )
            .child(form_field("Name", None, InputField::new(&self.name), cx))
            .child(form_field(
                "Description",
                Some("What it is for, in a line. It shows under its name.".into()),
                InputField::new(&self.description),
                cx,
            ))
            .child(form_field(
                "Instructions",
                Some("AGENTS.md in its home folder, which it reads before every turn.".into()),
                instructions,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(form_field("Model", None, model, cx)))
                    .children(reasoning),
            )
            .child(form_field("Access", Some(access_detail(draft.access).into()), access, cx))
            .child(mute);
        let (store, bot_id) = (self.store.clone(), self.bot_id.clone());
        let (cancel, save) = (cx.weak_entity(), cx.weak_entity());
        let blank = self.name.read(cx).value().trim().is_empty();
        let buttons = div()
            .pt(px(20.))
            .flex()
            .items_center()
            .child(ActionButton::new("bot-delete", "Delete Bot").danger().on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.bots.editing = None;
                    store.bots.deleting = Some(bot_id.clone());
                    cx.notify();
                })
            }))
            .child(div().flex_1())
            .child(ActionButton::new("bot-settings-cancel", "Cancel").ghost().margin(sharing(8., 0, 2)).on_click(
                move |_, _, cx| {
                    let _ = cancel.update(cx, |sheet, cx| sheet.close(cx));
                },
            ))
            .child(
                ActionButton::new("bot-settings-save", "Save")
                    .primary()
                    .pending(self.saving)
                    .disabled(blank || !self.changed(cx))
                    .margin(sharing(8., 1, 2))
                    .on_click(move |_, _, cx| {
                        let _ = save.update(cx, |sheet, cx| sheet.save(cx));
                    }),
            );
        div()
            .p(px(20.))
            .flex()
            .flex_col()
            .child(
                div()
                    .pb(px(16.))
                    .text_size(TextSize::Lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{} Settings", self.bot.name)),
            )
            .child(fields)
            .child(buttons)
    }
}
