//! The rows only bots' chats have: a routine's run, a page a bot saved, who of a group chat
//! answers and when the messages go on.

use chrono::TimeZone;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::RowKind;
use motile_protocol::wire::RunOutcome;

use super::kit::RowButton;
use super::model::RowModel;
use super::rows::{CHAT_FACE, CHAT_FACE_GAP, NAME_LINE, NAME_SIZE, RowContext, first_name_top, note_line};
use crate::theme::{ControlSize, Radius, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::icons;

const CARD_GAP: f32 = 6.;
const CARD_HEIGHT: f32 = 56.;
const CARD_WIDEST: f32 = 420.;
const TILE_SIDE: f32 = 36.;
const TILE_INSET: f32 = (CARD_HEIGHT - TILE_SIDE) / 2.;
const BUTTON_MARGIN: f32 = (CARD_HEIGHT - ControlSize::Regular.height()) / 2.;
const CARD_LINE: f32 = 16.;
/// The room under the middle of a member's name.
const MEMBER_BELOW: f32 = 13.;
/// A member's face beside its name alone, smaller than a bubble's; it grows to that as the bubble comes.
const MEMBER_FACE: f32 = 20.;
/// The time belongs to the message under it: it stands further from what is above it.
const TIME_ABOVE: f32 = 20.;
const TIME_BELOW: f32 = 8.;

/// "Check the deploys · 9:00 · 1m 40s": its name, when it started, and how it went.
pub fn routine_label(name: &str, at: f64, outcome: Option<RunOutcome>, detail: &str) -> String {
    let how = if outcome.is_none() { "running" } else { detail };
    let time = chrono::Local.timestamp_opt(at as i64, 0).single();
    let time = time.map(|time| motile_core::render::clock::time_of_day(&time)).unwrap_or_default();
    [name, &time, how].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// A run of a bot's routine, as a line across. A quiet run opens onto what the bot did.
pub fn routine_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let RowKind::Routine { name, at, outcome, detail, folds, open } = &model.row.kind else {
        return div().into_any_element();
    };
    let c = colors(cx);
    let label = routine_label(name, *at, *outcome, detail);
    let color = if *outcome == Some(RunOutcome::Failed) { c.warning } else { c.muted_foreground };
    let chevron = folds.then_some(if *open { "chevron-down" } else { "chevron-right" });
    let (view, row_id) = (ctx.view.clone(), model.row.id.clone());
    note_line(model, ctx, &label, ("repeat", chevron), color, false, cx, move |cx| {
        let _ = view.update(cx, |view, cx| view.toggle_in_core(&row_id, cx));
    })
}

/// A page the bot saved, as a card with its title and what it is for, which opens the page.
pub fn page_card_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let RowKind::Page { slug, title, text, bot_id } = &model.row.kind else { return div().into_any_element() };
    let c = colors(cx);
    let group = SharedString::from(format!("page-card-{}", model.row.id));
    let open = {
        let (store, chat_id, bot_id, slug) = (ctx.store.clone(), ctx.thread_id.clone(), bot_id.clone(), slug.clone());
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let Some(chat_id) = chat_id.as_deref() else { return };
            store.update(cx, |store, cx| store.open_page_of_chat(chat_id, bot_id.as_deref(), &slug, cx));
        }
    };
    let tile = div()
        .flex_none()
        .size(px(TILE_SIDE))
        .rounded(px(Radius::MD))
        .bg(c.background_secondary_accent)
        .group_hover(group.clone(), |tile| tile.bg(c.background_secondary_accent_stronger))
        .flex()
        .items_center()
        .justify_center()
        .child(icons::symbol("layout-dashboard", ControlSize::Large.symbol()).text_color(c.muted_foreground));
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .h(px(CARD_LINE))
                .truncate()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .child(title.clone()),
        )
        .child(
            div()
                .h(px(CARD_LINE))
                .truncate()
                .text_size(TextSize::Xs)
                .text_color(c.muted_foreground)
                .child(text.clone()),
        );
    let button = RowButton::new(SharedString::from(format!("{}-open", model.row.id)), "Open", "Open the page")
        .bordered()
        .hover(c.background_secondary_accent)
        .rest(c.background)
        .on_click({
            let open = open.clone();
            move |event, window, cx| {
                cx.stop_propagation();
                open(event, window, cx)
            }
        });
    let card = div()
        .id(SharedString::from(format!("{}-card", model.row.id)))
        .group(group)
        .w_full()
        .max_w(px(CARD_WIDEST))
        .h(px(CARD_HEIGHT))
        .pl(px(TILE_INSET - 1.))
        .pr(px(BUTTON_MARGIN - 1.))
        .flex()
        .items_center()
        .gap(px(TILE_INSET - 4.))
        .rounded(px(Radius::LG))
        .border_1()
        .border_color(c.border)
        .bg(c.background_secondary)
        .hover(|card| card.bg(c.background_secondary_accent))
        .cursor_pointer()
        .child(tile)
        .child(words)
        .child(div().ml(px(TILE_INSET - 4.)).child(button))
        .on_click(open);
    let (above, below) = super::rows::box_margins(CARD_GAP, CARD_GAP, ctx, cx);
    let above = if model.row.under_line { 0. } else { above };
    div().pt(px(above)).pb(px(below)).child(card).into_any_element()
}

/// Who of a group chat answers from here: its face, a little smaller, in the column of the faces,
/// centred on its name, and its name in its colour as high as its first bubble's will be.
/// That bubble takes its place, and the face and the name move to theirs on it, the name only across.
pub fn member_row(model: &RowModel, ctx: &RowContext, cx: &App) -> AnyElement {
    let RowKind::Member { name, drawing, color, .. } = &model.row.kind else { return div().into_any_element() };
    let color = face_color(color, cx);
    let note = |face| super::member_moves::note(&ctx.moves, &model.row.id, face);
    let top = first_name_top(cx);
    div()
        .pt(px(top))
        .pb(px(MEMBER_BELOW - NAME_LINE / 2.))
        .h(px(top + NAME_LINE / 2. + MEMBER_BELOW))
        .flex()
        .items_center()
        .gap(px(CHAT_FACE_GAP))
        .child(
            div()
                .flex_none()
                .w(px(CHAT_FACE))
                .flex()
                .justify_center()
                .child(bot_face(drawing, color, MEMBER_FACE).relative().child(note(true))),
        )
        .child(
            div()
                .relative()
                .min_w_0()
                .truncate()
                .text_size(NAME_SIZE)
                .line_height(px(NAME_LINE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(name.clone())
                .child(note(false)),
        )
        .into_any_element()
}

/// When a chat's messages go on after a while or on another day, as a messenger's small line
/// between them: "Today 9:41".
pub fn time_row(label: &str, cx: &App) -> AnyElement {
    div()
        .pt(px(TIME_ABOVE))
        .pb(px(TIME_BELOW))
        .flex()
        .justify_center()
        .text_size(TextSize::Xs)
        .text_color(colors(cx).muted_foreground)
        .child(label.to_string())
        .into_any_element()
}
