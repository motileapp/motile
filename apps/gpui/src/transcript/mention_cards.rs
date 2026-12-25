//! What a model's, a server's, a server group's or a group chat member's chip opens under it. A
//! model's, as the Mac's `ModelCard.swift`: the model with its agent's logo, what the open thread's
//! server runs it with, and the mention that names it. A server's is the card its line in the
//! sidebar opens, of what its machine does. A server group's, as the Mac's `ServerGroupCard`, is its
//! servers and how they are. A member's, as the Mac's `BotChipCard`, is its bot's. The chip stays lit
//! while it is open.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::{ChipMember, ChipServer};
use motile_core::server_groups::{self, ServerGroup};
use motile_protocol::bot_mentions;
use motile_protocol::model_mentions::written;
use motile_protocol::server_mentions::{GROUP_SCHEME, SCHEME as SERVER_SCHEME};
use motile_protocol::thread_links::bot_url;
use motile_protocol::wire::{Agent, ModelInfo};

use crate::models::{ModelInfoExt, agent_name};
use crate::store::Store;
use crate::theme::{IconSize, Surface, colors};
use crate::ui::bot_face::{Mood, face_color, moving_face};

use crate::ui::dropdown::{backdrop, drop_from, over_content, room};
use crate::ui::{INFO_CARD_MAX_WIDTH, icons, info_card, info_line, info_section, logos, scrolling_info_section};

pub const MODEL_SCHEME: &str = "motile://model/";
/// What a group chat member's @mention chip stands for, by its bot.
pub const MEMBER_SCHEME: &str = "motile-member:";

const WIDTH: f32 = 300.;
/// The agent's logo or the bot's face beside a card's name.
const HEADER_ICON: IconSize = IconSize::Xxl;
/// Every line's icon, beside its 12-point text.
const ICON: IconSize = IconSize::Sm;

#[derive(Default)]
struct MentionCards {
    open: Option<Open>,
}

impl Global for MentionCards {}

struct Open {
    /// The text the chip is in, and where the piece of it that was clicked is.
    owner: ElementId,
    chip: Bounds<Pixels>,
    url: String,
    focus: FocusHandle,
}

/// Whether the address is a model's, a server's, a server group's or a member's chip's, which opens
/// its card.
pub fn opens(url: &str) -> bool {
    url.starts_with(MODEL_SCHEME) || url.starts_with(SERVER_SCHEME) || url.starts_with(GROUP_SCHEME) || is_member(url)
}

/// The address a member's chip opens its bot's card by.
pub fn member_url(bot_id: &str) -> String {
    format!("{MEMBER_SCHEME}{bot_id}")
}

/// The address a message's chip of `member` opens its bot's card by. A bot named by its link keeps
/// its server, which a copy of the text writes the link with.
pub fn chip_url(member: &ChipMember) -> String {
    let link = member.written.as_deref().and_then(|written| bot_mentions::mentions(written).into_iter().next());
    match link {
        Some(link) => format!("{MEMBER_SCHEME}{}/{}", member.bot_id, link.server),
        None => member_url(&member.bot_id),
    }
}

/// The bot a member's chip's address names, and its server when its link named it.
pub fn member_of(url: &str) -> Option<(&str, Option<&str>)> {
    let rest = url.strip_prefix(MEMBER_SCHEME)?;
    Some(rest.split_once('/').map_or((rest, None), |(bot_id, server)| (bot_id, Some(server))))
}

pub fn is_member(url: &str) -> bool {
    url.starts_with(MEMBER_SCHEME)
}

/// The address a server's chip opens its card by.
pub fn server_url(server_id: &str) -> String {
    format!("{SERVER_SCHEME}{server_id}")
}

/// The address a server's or a server group's chip opens its card by.
pub fn server_chip_url(server: &ChipServer) -> String {
    match server.group {
        true => format!("{GROUP_SCHEME}{}", server.id),
        false => server_url(&server.id),
    }
}

/// The server a server's chip's address names.
fn server_of(url: &str) -> Option<&str> {
    url.strip_prefix(SERVER_SCHEME).filter(|id| !id.is_empty())
}

/// The server group a group's chip's address names.
fn group_of(url: &str) -> Option<&str> {
    url.strip_prefix(GROUP_SCHEME).filter(|id| !id.is_empty())
}

fn known_group<'a>(store: &'a Store, group_id: &str) -> Option<&'a ServerGroup> {
    store.server_groups().iter().find(|group| group.id == group_id)
}

/// Opens the card of the model, the server or the server group whose chip the pointer is on, or
/// closes it when it is open. A server's follows what its machine does while it is open; a server or
/// a group the client doesn't know opens nothing.
pub fn toggle(url: &str, window: &mut Window, cx: &mut App) {
    let Some((owner, chip)) = super::thread_links::pointed(url, cx) else { return };
    toggle_at(owner, chip, url, window, cx);
}

/// Opens the card of `url` under `chip` of `owner`, or closes it when it is open.
pub fn toggle_at(owner: ElementId, chip: Bounds<Pixels>, url: &str, window: &mut Window, cx: &mut App) {
    let was_open = holds(&owner, url, cx);
    close(cx);
    if was_open {
        return;
    }
    if let Some(group_id) = group_of(url) {
        let Some(store) = super::thread_links::store(cx) else { return };
        if known_group(store.read(cx), group_id).is_none() {
            return;
        }
    }
    if let Some(server_id) = server_of(url) {
        let Some(store) = super::thread_links::store(cx) else { return };
        if store.read(cx).server(Some(server_id)).is_none() {
            return;
        }
        store.update(cx, |store, cx| {
            store.open_stats(server_id, true);
            cx.notify();
        });
    }
    let focus = cx.focus_handle();
    cx.default_global::<MentionCards>().open = Some(Open { owner, chip, url: url.to_string(), focus: focus.clone() });
    crate::ui::overlay_opened(cx);
    // After the press that opened it, which focuses what it fell on.
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
    cx.refresh_windows();
}

fn close(cx: &mut App) {
    let Some(open) = cx.default_global::<MentionCards>().open.take() else { return };
    let store = super::thread_links::store(cx);
    if let Some(store) = store.filter(|store| server_of(&open.url).is_some_and(|id| shows_stats(store.read(cx), id))) {
        store.update(cx, |store, cx| {
            store.close_stats();
            cx.notify();
        });
    }
    cx.refresh_windows();
}

/// Whether the server's chip's card is the stats the store follows, which the sidebar may have
/// taken for its own since.
fn shows_stats(store: &Store, server_id: &str) -> bool {
    store.server_stats.chip_server() == Some(server_id)
}

/// Whether the card of `url`'s chip in the text `owner` is open.
pub fn holds(owner: &ElementId, url: &str, cx: &App) -> bool {
    let open = cx.try_global::<MentionCards>().and_then(|cards| cards.open.as_ref());
    if !open.is_some_and(|open| &open.owner == owner && open.url == url) {
        return false;
    }
    let Some(server_id) = server_of(url) else { return true };
    super::thread_links::store(cx).is_some_and(|store| shows_stats(store.read(cx), server_id))
}

/// The agent and the model an address names.
fn parse(url: &str) -> Option<(Agent, &str)> {
    let (agent, model) = url.strip_prefix(MODEL_SCHEME)?.split_once('/')?;
    let agent = serde_json::from_value(serde_json::Value::String(agent.to_string())).ok()?;
    Some((agent, model))
}

/// The open card under its chip, over the window's content, which a press outside it or Escape
/// closes.
pub fn card(store: &Entity<Store>, window: &Window, cx: &App) -> Option<AnyElement> {
    let open = cx.try_global::<MentionCards>()?.open.as_ref()?;
    let state = store.read(cx);
    let card = match (member_of(&open.url), server_of(&open.url), group_of(&open.url)) {
        (Some((bot_id, _)), _, _) => member_details(state, state.bot(bot_id)?, cx),
        (None, Some(server_id), _) => {
            let server = state.server(Some(server_id)).filter(|_| shows_stats(state, server_id))?;
            crate::sidebar::stats_card(store, server, crate::sidebar::STATS_CHIP_WIDTH, room(open.chip, window), cx)
        }
        (None, None, Some(group_id)) => {
            group_details(state, known_group(state, group_id)?, room(open.chip, window), cx)
        }
        (None, None, None) => {
            let (agent, model) = parse(&open.url)?;
            let server_id = state.selected_thread().map(|thread| thread.server_id.clone());
            details(state, server_id.as_deref(), agent, model, cx)
        }
    };
    let card = card.id("mention-card").occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let layer = backdrop("mention-card-layer", |_, cx| close(cx), window)
        .track_focus(&open.focus)
        .on_key_down(|event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                close(cx);
            }
        })
        .child(drop_from(open.chip, false, window).in_transcript().child(card));
    Some(over_content(layer, window).into_any_element())
}

fn details(store: &Store, server_id: Option<&str>, agent: Agent, model: &str, cx: &App) -> Div {
    let server = store.server(server_id);
    let offers: Vec<&ModelInfo> = server
        .map(|server| server.models.iter().filter(|offer| offer.agent == agent && offer.named(Some(model))).collect())
        .unwrap_or_default();
    let line = |text: String, symbol: &'static str, wraps: bool| line(text, symbol, wraps, cx);
    let mut lines = Vec::new();
    match offers.first() {
        Some(offer) => {
            if !offer.efforts.is_empty() {
                let efforts = offer.efforts.iter().map(|effort| crate::composer::effort_label(effort));
                lines.push(line(efforts.collect::<Vec<_>>().join(", "), "gauge", true));
            }
            if offer.contexts.len() > 1 {
                let contexts = offer.contexts.iter().map(|context| context.label.as_str()).collect::<Vec<_>>();
                lines.push(line(format!("{} context", contexts.join(" or ")), "layers", true));
            }
            let accounts = server.map(|server| server.accounts(agent)).unwrap_or_default();
            let running: Vec<String> = accounts
                .iter()
                .filter(|account| offers.iter().any(|offer| offer.runs_under(account)))
                .map(|account| account.name.clone())
                .collect();
            if accounts.len() > 1 && !running.is_empty() {
                lines.push(line(running.join(", "), "user-round", true));
            }
        }
        None => {
            let name = server.map_or("This server", |server| server.short_name.as_str());
            lines.push(line(format!("{name} doesn't run it"), "circle-alert", true));
        }
    }
    lines.push(line(written(agent, model), "code", false));
    let name = offers.first().map_or_else(|| model.to_string(), |offer| offer.name.clone());
    let logo = logos::agent_icon(agent, HEADER_ICON, cx).into_any_element();
    let provider = offers.first().and_then(|offer| offer.provider.as_deref());
    let source = match provider {
        Some(provider) => format!("{} · {provider}", agent_name(agent)),
        None => agent_name(agent).to_string(),
    };
    info_card(name, Some(source), Some(logo), cx).w(px(WIDTH)).child(info_section(lines, cx))
}

/// A server group's card, as the Mac's `ServerGroupCard`: the group with its icon, each of its
/// servers with its icon and how it is, scrolling in a card at most `room` tall.
fn group_details(store: &Store, group: &ServerGroup, room: Pixels, cx: &App) -> Div {
    let c = colors(cx);
    let members = group.members.iter().filter_map(|id| store.server(Some(id))).map(|server| {
        let symbol =
            icons::symbol(server.icon, ICON).when_some(server.down_tint(c), |symbol, tint| symbol.text_color(tint));
        info_line(format!("{} · {}", server.short_name, server.group_line()), symbol, false, cx)
    });
    let label = store.group_label(group);
    let icon = icons::symbol(crate::models::mention_icon(server_groups::icon(group), true), HEADER_ICON)
        .text_color(c.foreground)
        .into_any_element();
    info_card(label, Some("Server Group".to_string()), Some(icon), cx)
        .max_w(px(INFO_CARD_MAX_WIDTH))
        .max_h(room)
        .child(scrolling_info_section("server-group-members", members, room, cx))
}

/// A line of a card: its symbol, and its words, cut at their end unless it `wraps`.
fn line(text: String, symbol: &'static str, wraps: bool, cx: &App) -> Div {
    info_line(text, icons::symbol(symbol, ICON), wraps, cx)
}

/// A bot's card, as the Mac's `BotChipCard`: its face, name and what it is for, how it is, the
/// lines of its sidebar card, its routine, and the way to its chat.
fn member_details(store: &Store, bot: &motile_core::bots::BotView, cx: &App) -> Div {
    let face = moving_face(&bot.drawing, face_color(bot.color, cx), HEADER_ICON.side(), Mood::of(bot));
    let description = if bot.bot.description.is_empty() { "Bot".to_string() } else { bot.bot.description.clone() };
    let state = member_state(bot, cx);
    let url = bot_url(&bot.server_id, &bot.bot.id);
    let open = crate::ui::ActionButton::new("member-card-open", "Open Chat")
        .symbol("message-square")
        .fills(true)
        .surface(Surface::Popover)
        .on_click(card_action(move |store, cx| store.open_link(&url, cx)));
    let routine =
        crate::sidebar::bot_routine(bot).map(|routine| info_section([crate::sidebar::routine_line(routine, cx)], cx));
    let lines = state
        .map(IntoElement::into_any_element)
        .into_iter()
        .chain([crate::sidebar::bot_lines(bot, store, cx).into_any_element()]);
    info_card(bot.bot.name.clone(), Some(description), Some(face.into_any_element()), cx)
        .w(px(WIDTH))
        .child(info_section(lines, cx))
        .children(routine)
        .child(info_section([open], cx))
}

/// A button of the card: it closes the card and does `action` to the store.
fn card_action(
    action: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        close(cx);
        let Some(entity) = super::thread_links::store(cx) else { return };
        entity.update(cx, |store, cx| {
            action(store, cx);
            cx.notify();
        });
    }
}

/// The routine the bot runs soonest, and when: "Daily digest · tomorrow at 9:00".
pub fn next_routine(bot: &motile_core::bots::BotView) -> Option<String> {
    bot.routines
        .iter()
        .filter(|routine| routine.next_text.is_some() && routine.routine.next_run_at.is_some())
        .min_by(|a, b| a.routine.next_run_at.unwrap_or(f64::MAX).total_cmp(&b.routine.next_run_at.unwrap_or(f64::MAX)))
        .map(|routine| {
            let when = routine.next_text.as_deref().unwrap_or_default();
            format!("{} · {}", routine.routine.name, when.strip_prefix("Next: ").unwrap_or(when))
        })
}

/// How the bot is, where it isn't simply idle: its routine's line says what it runs.
fn member_state(bot: &motile_core::bots::BotView, cx: &App) -> Option<Div> {
    if bot.bot.asleep_at.is_some() {
        return Some(line("Resting".to_string(), "moon", false, cx));
    }
    bot.needs_you.then(|| line("Needs you".to_string(), "hand", false, cx).text_color(colors(cx).warning))
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Agent;

    use motile_core::render::rows::ChipMember;

    use super::{chip_url, group_of, member_of, member_url, parse, server_chip_url, server_of};

    #[test]
    fn a_chip_s_address_names_the_agent_and_the_model() {
        assert_eq!(parse("motile://model/claude/claude-opus-5-5[1m]"), Some((Agent::Claude, "claude-opus-5-5[1m]")));
        assert_eq!(parse("motile://model/antigravity/gemini-4-neon"), Some((Agent::Antigravity, "gemini-4-neon")));
        assert_eq!(parse("motile://model/nobody/x"), None);
        assert_eq!(parse("motile://thread/s1/t1"), None);
    }

    #[test]
    fn a_bot_s_chip_s_address_keeps_the_server_its_link_names() {
        let member = |written: Option<&str>| ChipMember {
            bot_id: "b1".into(),
            name: "Scout".into(),
            drawing: Box::new(motile_core::bots::drawing(motile_protocol::wire::BotFace::default().shape)),
            color: "bot-blue".into(),
            written: written.map(str::to_string),
        };
        assert_eq!(member_of(&chip_url(&member(Some("[Scout](motile://bot/s1/b1)")))), Some(("b1", Some("s1"))));
        assert_eq!(member_of(&chip_url(&member(None))), Some(("b1", None)));
        assert_eq!(member_of(&member_url("b1")), Some(("b1", None)));
        assert_eq!(member_of("motile://bot/s1/b1"), None);
    }

    #[test]
    fn a_server_s_chip_s_address_names_the_server() {
        assert_eq!(server_of("motile://server/ab12"), Some("ab12"));
        assert_eq!(server_of("motile://server/"), None);
        assert_eq!(server_of("motile://model/claude/claude-opus-5-5"), None);
    }

    #[test]
    fn a_server_group_s_chip_s_address_names_the_group_not_a_server() {
        let chip = |group: bool| motile_core::render::rows::ChipServer {
            id: "5f1c-77ab".into(),
            icon: "group".into(),
            written: "[Minis](motile://server-group/5f1c-77ab)".into(),
            group,
        };
        let url = server_chip_url(&chip(true));
        assert_eq!((group_of(&url), server_of(&url)), (Some("5f1c-77ab"), None));
        let url = server_chip_url(&chip(false));
        assert_eq!((group_of(&url), server_of(&url)), (None, Some("5f1c-77ab")));
        assert_eq!(group_of("motile://server-group/"), None);
    }
}
