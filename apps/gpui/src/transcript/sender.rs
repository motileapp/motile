//! The avatar beside a message the user didn't write: a button that drops a card of who sent it
//! and what it did, with the lines of the sidebar's thread card, as the Mac's `MessageAvatarView`
//! and `SenderCard.swift` have it. A bot that asked with ask_bot shows its face, which drops its
//! card.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::{ChipMember, MessageAvatar, MessageSender};
use motile_protocol::wire::Agent;

use crate::models::agent_name;
use crate::sidebar::{Work, work_lines};
use crate::store::Store;
use crate::theme::{IconSize, Layer, Surface, colors};
use crate::transcript::mention_cards;
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::dropdown::{backdrop, drop_from, over_content};
use crate::ui::menu::Anchor;
use crate::ui::{
    ActionButton, INFO_CARD_MAX_WIDTH, icons, info_card, info_line, info_section, logos, overlay_opened, tooltip,
};

/// The logo or the face in the avatar's circle.
pub const AVATAR_FACE: IconSize = IconSize::Lg;
const ICON: IconSize = IconSize::Sm;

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
                .child(drop_from(anchor.bounds(), false, window).in_transcript().child(card));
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
        MessageAvatar::OpenCode => Some(Agent::OpenCode),
        MessageAvatar::None => None,
    }
}

/// Who sent it, the lines of its thread, what it did and the way to its thread, each apart from the
/// next.
fn sender_card(agent: Agent, sender: &MessageSender, thread_id: Option<&str>, store: &Entity<Store>, cx: &App) -> Div {
    let entity = store;
    let store = store.read(cx);
    let sending = store.threads.get(&sender.thread_id);
    let open = (sending.is_some() || !sender.server_id.is_empty()).then(|| open_thread(sender, entity));
    let server_id = match sender.server_id.as_str() {
        "" => {
            thread_id.and_then(|id| store.threads.get(id)).map(|thread| thread.server_id.as_str()).unwrap_or_default()
        }
        other => other,
    };
    // Another server's thread may only be out of reach.
    let deleted = (sending.is_none() && sender.server_id.is_empty())
        .then(|| info_line("Its thread was deleted", icons::symbol("trash-2", ICON), true, cx));
    let work = Work {
        thread: sending,
        agent,
        account: &sender.account,
        model: Some(sender.model.as_str()).filter(|model| !model.is_empty()),
        effort: sender.effort.as_deref(),
        server_id,
        server_name: Some(sender.server.as_str()).filter(|name| !name.is_empty()),
    };
    let note = (!sender.note.is_empty())
        .then(|| info_line(sender.note.clone(), icons::symbol("message-square-text", ICON), true, cx));
    let title = sending.map(|thread| thread.title.clone()).unwrap_or_else(|| agent_name(agent).to_string());
    let lines = deleted.into_iter().chain([work_lines(store, work, cx)]);
    info_card(title, None, None, cx)
        .max_w(px(INFO_CARD_MAX_WIDTH))
        .child(info_section(lines, cx))
        .children(note.map(|note| info_section([note], cx)))
        .children(open.map(|open| info_section([open], cx)))
}

/// Opens the sending agent's thread, below what the card says of it.
fn open_thread(sender: &MessageSender, store: &Entity<Store>) -> ActionButton {
    let (store, server_id, thread_id) = (store.clone(), sender.server_id.clone(), sender.thread_id.clone());
    ActionButton::new("sender-open-thread", "Open Thread").symbol("square-arrow-out-up-right").fills(true).on_click(
        move |_, _, cx| {
            store.update(cx, |store, cx| {
                match server_id.is_empty() {
                    true => store.open_started_thread(&thread_id, cx),
                    false => store.open_thread_on(&server_id, &thread_id, cx),
                }
                cx.notify();
            })
        },
    )
}
