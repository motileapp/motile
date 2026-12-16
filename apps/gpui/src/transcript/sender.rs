//! The avatar beside a message the user didn't write: a button that drops a card of who sent it
//! and what it did, in the look and the order of the sidebar's thread card, as the Mac's `MessageAvatarView`
//! and `SenderCard.swift` have it. A bot that asked with ask_bot shows its face, which drops its
//! card.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::{ChipMember, MessageAvatar, MessageSender};
use motile_protocol::wire::Agent;

use crate::composer::{effort_label, effort_symbol};
use crate::models::{agent_name, last_component};
use crate::store::Store;
use crate::theme::{ControlSize, IconSize, Layer, Surface, TextSize, colors};
use crate::transcript::mention_cards;
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::dropdown::{backdrop, drop_from, over_content};
use crate::ui::menu::Anchor;
use crate::ui::{ActionButton, GatewayMark, dropdown_card, icons, logos, overlay_opened, proxied_dotted, tooltip};

const MAX_WIDTH: f32 = 320.;
/// The logo or the face in the avatar's circle.
pub const AVATAR_FACE: IconSize = IconSize::Lg;
const ICON: IconSize = IconSize::Sm;
/// Each line's height, which its icon stands level with when its words go on to more lines.
const LINE: f32 = 16.;

#[derive(IntoElement)]
pub struct SenderAvatar {
    id: ElementId,
    agent: Agent,
    sender: MessageSender,
    side: f32,
    store: Entity<Store>,
    /// The thread the message is in.
    thread_id: Option<String>,
}

struct Dropped {
    open: bool,
    anchor: Anchor,
    focus: FocusHandle,
}

impl SenderAvatar {
    pub fn new(
        id: impl Into<ElementId>,
        agent: Agent,
        sender: MessageSender,
        side: f32,
        store: Entity<Store>,
        thread_id: Option<String>,
    ) -> Self {
        Self { id: id.into(), agent, sender, side, store, thread_id }
    }
}

impl RenderOnce for SenderAvatar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "sender".into());
        let state = window.use_keyed_state(key, cx, |_, cx| Dropped {
            open: false,
            anchor: Anchor::default(),
            focus: cx.focus_handle(),
        });
        let (open, anchor, focus) = {
            let dropped = state.read(cx);
            (dropped.open, dropped.anchor.clone(), dropped.focus.clone())
        };
        let show = Rc::new(move |shown: bool, window: &mut Window, cx: &mut App| {
            let focus = state.update(cx, |dropped, _| {
                dropped.open = shown;
                dropped.focus.clone()
            });
            if shown {
                overlay_opened(cx);
                window.focus(&focus, cx);
            }
            window.refresh();
        });
        let icon = logos::agent_icon(self.agent, AVATAR_FACE, cx);
        let tip = format!("Sent by {}", agent_name(self.agent));
        let dropdown = open.then(|| {
            let close = show.clone();
            let escape = show.clone();
            let card = sender_card(self.agent, &self.sender, self.thread_id.as_deref(), &self.store, cx)
                .id("sender-card")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            let layer = backdrop("sender-card-layer", move |window, cx| close(false, window, cx), window)
                .track_focus(&focus)
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key != "escape" {
                        return;
                    }
                    cx.stop_propagation();
                    escape(false, window, cx)
                })
                .child(drop_from(anchor.bounds(), false, window).child(card));
            over_content(layer, window)
        });
        let lit = Surface::Bubble.layer(Layer::Control, c);
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .size(px(self.side))
            .rounded_full()
            .bg(if open { lit } else { Surface::Bubble.color(c) })
            .hover(move |style| style.bg(lit))
            .flex()
            .items_center()
            .justify_center()
            .when(!open, |avatar| avatar.tooltip(tooltip(tip)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                show(!open, window, cx)
            })
            .child(anchor.track())
            .child(icon)
            .children(dropdown)
    }
}

/// The face of the bot that asked a message, in its colour, which drops the bot's card.
#[derive(IntoElement)]
pub struct BotAvatar {
    id: ElementId,
    bot: ChipMember,
    side: f32,
}

impl BotAvatar {
    pub fn new(id: impl Into<ElementId>, bot: ChipMember, side: f32) -> Self {
        Self { id: id.into(), bot, side }
    }
}

impl RenderOnce for BotAvatar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "bot".into());
        let anchor = window.use_keyed_state(key, cx, |_, _| Anchor::default()).read(cx).clone();
        let url = mention_cards::member_url(&self.bot.bot_id);
        let open = mention_cards::holds(&self.id, &url, cx);
        let lit = Surface::Bubble.layer(Layer::Control, c);
        let face = bot_face(&self.bot.drawing, face_color(&self.bot.color, cx), AVATAR_FACE.side());
        let tip = format!("Asked by {}", self.bot.name);
        let (owner, placed) = (self.id.clone(), anchor.clone());
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .size(px(self.side))
            .rounded_full()
            .bg(if open { lit } else { Surface::Bubble.color(c) })
            .hover(move |style| style.bg(lit))
            .flex()
            .items_center()
            .justify_center()
            .when(!open, |avatar| avatar.tooltip(tooltip(tip)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                mention_cards::toggle_at(owner.clone(), placed.bounds(), &url, window, cx);
            })
            .child(anchor.track())
            .child(face)
    }
}

pub fn agent_of(avatar: MessageAvatar) -> Option<Agent> {
    match avatar {
        MessageAvatar::Claude => Some(Agent::Claude),
        MessageAvatar::Codex => Some(Agent::Codex),
        MessageAvatar::Antigravity => Some(Agent::Antigravity),
        MessageAvatar::None => None,
    }
}

fn sender_card(agent: Agent, sender: &MessageSender, thread_id: Option<&str>, store: &Entity<Store>, cx: &App) -> Div {
    let card = dropdown_card(div(), cx).max_w(px(MAX_WIDTH)).p(px(12.)).flex().flex_col();
    agent_lines(card, agent, sender, thread_id, store, cx)
}

fn agent_lines(
    card: Div,
    agent: Agent,
    sender: &MessageSender,
    thread_id: Option<&str>,
    store: &Entity<Store>,
    cx: &App,
) -> Div {
    let store_handle = store;
    let store = store.read(cx);
    let sending = store.threads.get(&sender.thread_id);
    let server_id = match sender.server_id.as_str() {
        "" => {
            thread_id.and_then(|id| store.threads.get(id)).map(|thread| thread.server_id.as_str()).unwrap_or_default()
        }
        other => other,
    };
    let model = Some(sender.model.as_str()).filter(|model| !model.is_empty());
    let label = store.label_of_model(model, &sender.account, agent, server_id);
    let mark = store.gateway_mark_of(&sender.account, agent, server_id);
    let effort = sender
        .effort
        .as_deref()
        .and_then(|effort| store.effort_of(Some(effort), model, &sender.account, agent, server_id));
    // Another server's thread may only be out of reach.
    let where_line = match sending {
        Some(sending) => {
            let project = store.project(Some(&sending.project_id)).map(|project| project.seen(sending));
            let name =
                project.as_ref().map(|project| project.name.clone()).unwrap_or_else(|| last_component(&sending.cwd));
            Some(line(name, logos::project_icon(project.as_ref(), ICON, cx), cx))
        }
        None if sender.server_id.is_empty() => {
            Some(line("Its thread was deleted".into(), icons::symbol("trash-2", ICON).into_any_element(), cx))
        }
        None => None,
    };
    let server_line = match store.server(Some(server_id)) {
        Some(server) => Some(line(server.short_name.clone(), icons::symbol(server.icon, ICON).into_any_element(), cx)),
        None if !sender.server.is_empty() => {
            Some(line(sender.server.clone(), icons::symbol("server", ICON).into_any_element(), cx))
        }
        None => None,
    };
    let title = sending.map(|thread| thread.title.clone()).unwrap_or_else(|| agent_name(agent).to_string());
    card.child(title_text(title, cx)).child(
        div()
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(where_line)
            .child(model_line(label, mark, logos::agent_icon(agent, ICON, cx), cx))
            .when_some(effort, |lines, effort| {
                lines.child(line(
                    effort_label(&effort),
                    icons::symbol(effort_symbol(&effort), ICON).into_any_element(),
                    cx,
                ))
            })
            .children(server_line)
            .when(!sender.note.is_empty(), |lines| {
                lines.child(line(
                    sender.note.clone(),
                    icons::symbol("message-square-text", ICON).into_any_element(),
                    cx,
                ))
            })
            .children(open_thread(sender, store_handle)),
    )
}

/// Opens the sending agent's thread on its server, below what the card says of it.
fn open_thread(sender: &MessageSender, store: &Entity<Store>) -> Option<ActionButton> {
    if sender.server_id.is_empty() {
        return None;
    }
    let (store, server_id, thread_id) = (store.clone(), sender.server_id.clone(), sender.thread_id.clone());
    Some(
        ActionButton::new("sender-open-thread", "Open Thread")
            .symbol("square-arrow-out-up-right")
            .size(ControlSize::Small)
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.open_thread_on(&server_id, &thread_id, cx);
                    cx.notify();
                })
            }),
    )
}

fn title_text(text: String, cx: &App) -> Div {
    div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).text_color(colors(cx).foreground).child(text)
}

/// A line of the card: its icon, level with its first line, and its words, which wrap.
fn line(text: String, icon: AnyElement, cx: &App) -> Div {
    line_of(div().min_w_0().child(text), icon, cx)
}

fn model_line(text: String, mark: GatewayMark, icon: AnyElement, cx: &App) -> Div {
    let c = colors(cx);
    let words = match mark {
        GatewayMark::Hidden => div().min_w_0().child(crate::ui::control::dotted(text, c)),
        mark => proxied_dotted(text, mark, TextSize::Xs, ICON, c),
    };
    line_of(words, icon, cx)
}

fn line_of(words: Div, icon: AnyElement, cx: &App) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(8.))
        .text_size(TextSize::Xs)
        .line_height(px(LINE))
        .text_color(colors(cx).muted_foreground)
        .child(div().flex_none().h(px(LINE)).flex().items_center().child(icon))
        .child(words)
}
