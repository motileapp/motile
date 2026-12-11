//! What a model's chip opens under it, as the Mac's `ModelCard.swift`: the model with its agent's
//! logo, what the open thread's server runs it with, and the mention that names it. The chip stays
//! lit while it is open.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::model_mentions::written;
use motile_protocol::wire::{Agent, ModelInfo};

use crate::models::{ModelInfoExt, agent_name};
use crate::store::Store;
use crate::theme::{IconSize, Radius, TextSize, colors};
use crate::ui::dropdown::{backdrop, drop_from, over_content};
use crate::ui::{dropdown_card, icons, logos};

pub const SCHEME: &str = "motile://model/";

const WIDTH: f32 = 300.;
const LOGO_BOX: f32 = 32.;
/// Every line's icon, beside its 12-point text.
const ICON: IconSize = IconSize::Sm;

#[derive(Default)]
struct ModelCards {
    open: Option<Open>,
}

impl Global for ModelCards {}

struct Open {
    /// The text the chip is in, and where the piece of it that was clicked is.
    owner: ElementId,
    chip: Bounds<Pixels>,
    url: String,
    focus: FocusHandle,
}

/// Opens the card of the model whose chip the pointer is on, or closes it when it is open.
pub fn toggle(url: &str, window: &mut Window, cx: &mut App) {
    let Some((owner, chip)) = super::thread_links::pointed(url, cx) else { return };
    let focus = cx.focus_handle();
    let cards = cx.default_global::<ModelCards>();
    if cards.open.take().is_some_and(|open| open.owner == owner && open.url == url) {
        return cx.refresh_windows();
    }
    cards.open = Some(Open { owner, chip, url: url.to_string(), focus: focus.clone() });
    crate::ui::overlay_opened(cx);
    // After the press that opened it, which focuses what it fell on.
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
    cx.refresh_windows();
}

fn close(cx: &mut App) {
    if cx.default_global::<ModelCards>().open.take().is_some() {
        cx.refresh_windows();
    }
}

/// Whether the card of `url`'s chip in the text `owner` is open.
pub fn holds(owner: &ElementId, url: &str, cx: &App) -> bool {
    let open = cx.try_global::<ModelCards>().and_then(|cards| cards.open.as_ref());
    open.is_some_and(|open| &open.owner == owner && open.url == url)
}

/// The agent and the model an address names.
fn parse(url: &str) -> Option<(Agent, &str)> {
    let (agent, model) = url.strip_prefix(SCHEME)?.split_once('/')?;
    let agent = serde_json::from_value(serde_json::Value::String(agent.to_string())).ok()?;
    Some((agent, model))
}

/// The open card under its chip, over the window's content, which a press outside it or Escape
/// closes.
pub fn card(store: &Store, window: &Window, cx: &App) -> Option<AnyElement> {
    let open = cx.try_global::<ModelCards>()?.open.as_ref()?;
    let (agent, model) = parse(&open.url)?;
    let server_id = store.selected_thread().map(|thread| thread.server_id.clone());
    let card = details(store, server_id.as_deref(), agent, model, cx)
        .id("model-card")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let layer = backdrop("model-card-layer", |_, cx| close(cx), window)
        .track_focus(&open.focus)
        .on_key_down(|event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                close(cx);
            }
        })
        .child(drop_from(open.chip, false, window).child(card));
    Some(over_content(layer, window).into_any_element())
}

fn details(store: &Store, server_id: Option<&str>, agent: Agent, model: &str, cx: &App) -> Div {
    let c = colors(cx);
    let server = store.server(server_id);
    let offers: Vec<&ModelInfo> = server
        .map(|server| server.models.iter().filter(|offer| offer.agent == agent && offer.named(Some(model))).collect())
        .unwrap_or_default();
    let line = |text: String, symbol: &'static str, wraps: bool| {
        div()
            .min_w_0()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .child(div().h(px(16.)).flex().items_center().child(icons::symbol(symbol, ICON)))
            .child(div().min_w_0().line_height(px(16.)).when(!wraps, |text| text.truncate()).child(text))
    };
    let mut lines: Vec<Div> = Vec::new();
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
    let header = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .size(px(LOGO_BOX))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Radius::MD))
                .bg(c.background_secondary)
                .child(logos::agent_icon(agent, IconSize::Lg, cx)),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(TextSize::Sm)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(name),
                )
                .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(agent_name(agent))),
        );
    dropdown_card(div(), cx)
        .w(px(WIDTH))
        .p(px(12.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(header)
        .child(div().flex().flex_col().gap(px(8.)).children(lines))
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Agent;

    use super::parse;

    #[test]
    fn a_chip_s_address_names_the_agent_and_the_model() {
        assert_eq!(parse("motile://model/claude/claude-opus-5-5[1m]"), Some((Agent::Claude, "claude-opus-5-5[1m]")));
        assert_eq!(parse("motile://model/antigravity/gemini-4-neon"), Some((Agent::Antigravity, "gemini-4-neon")));
        assert_eq!(parse("motile://model/nobody/x"), None);
        assert_eq!(parse("motile://thread/s1/t1"), None);
    }
}
