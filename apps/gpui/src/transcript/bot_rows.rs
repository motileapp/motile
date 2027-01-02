//! The rows only bots' chats have: a routine's run, a page a bot saved, who of a group chat
//! answers and when the messages go on.

use chrono::TimeZone;
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::rows::RowKind;
use motile_protocol::wire::RunOutcome;

use super::kit::RowButton;
use super::model::RowModel;
use super::rows::{
    CHAT_FACE, CHAT_FACE_GAP, CHAT_SPEAKER_GAP, NAME_LINE, NAME_SIZE, RowContext, WORKING_TEXT, first_name_top,
    note_line,
};
use super::sender::AVATAR_FACE;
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
/// A member's face beside its name alone, bare; its bubble's circle comes around it.
const MEMBER_FACE: f32 = AVATAR_FACE.side();

/// "Check the deploys · 9:00 · 1m 40s": its name, when it started, and how it went.
pub fn routine_label(name: &str, at: f64, outcome: Option<RunOutcome>, detail: &str) -> String {
    let how = if outcome.is_none() { "Running" } else { detail };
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
pub fn page_card_row(model: &RowModel, ctx: &RowContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let RowKind::Page { slug, title, text, bot_id } = &model.row.kind else { return div().into_any_element() };
    let c = colors(cx);
    let card_id = ElementId::Name(SharedString::from(format!("{}-card", model.row.id)));
    let button_id = ElementId::Name(SharedString::from(format!("{}-open-room", model.row.id)));
    let (card_hover, button_hover) =
        (crate::ui::hover_state(&card_id, window, cx), crate::ui::hover_state(&button_id, window, cx));
    // Over its button only the button lights, as a file card's does.
    let lit = *card_hover.read(cx) && !*button_hover.read(cx);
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
        .bg(if lit { c.background_secondary_accent_stronger } else { c.background_secondary_accent })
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
        .id(card_id)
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
        .bg(if lit { c.background_secondary_accent } else { c.background_secondary })
        .on_hover(crate::ui::track_hover(&card_hover))
        .child(tile)
        .child(words)
        .child(
            div().id(button_id).ml(px(TILE_INSET - 4.)).on_hover(crate::ui::track_hover(&button_hover)).child(button),
        )
        .on_click(open);
    let (above, below) = super::rows::box_margins(CARD_GAP, CARD_GAP, ctx, cx);
    let above = if model.row.under_line { 0. } else { above };
    div().pt(px(above)).pb(px(below)).child(card).into_any_element()
}

/// At work, its name stands a little further from its face's circle, which is bigger than the bare face.
pub(super) const WORKING_NAME_GAP: f32 = 2.;

/// The room above a member's line at work: none under a row that keeps its own, as its bubble's.
fn working_gap(under_line: bool) -> f32 {
    if under_line { 0. } else { CHAT_SPEAKER_GAP }
}

/// The top of a member's name's line: as high as its first bubble's name will be, or on a line
/// `alone`, at work or with nothing to add, centred on its face's circle.
fn name_line_top(under_line: bool, alone: bool, cx: &App) -> f32 {
    match alone {
        true => working_gap(under_line) + ((CHAT_FACE - NAME_LINE) / 2.).round(),
        false => first_name_top(under_line, cx),
    }
}

/// How tall a member's line is: `alone`, as tall as a bubble of one line.
pub(super) fn member_height(under_line: bool, alone: bool, cx: &App) -> f32 {
    match alone {
        true => working_gap(under_line) + CHAT_FACE,
        false => first_name_top(under_line, cx) + NAME_LINE / 2. + MEMBER_BELOW,
    }
}

/// How tall a member's line is beside its turn's open fold, whose calls are beside the face's circle,
/// as close to the fold's words as under any other fold.
fn open_fold_height(under_line: bool) -> f32 {
    working_gap(under_line) + (CHAT_FACE + super::rows::TOOL_ROW_HEIGHT) / 2.
}

/// Where a member's name's baseline is, from its line's top.
pub(super) fn member_name_baseline(under_line: bool, alone: bool, cx: &App) -> f32 {
    let system = cx.text_system();
    let id = system.resolve_font(&super::rows::font(crate::theme::UI_FONT, FontWeight::SEMIBOLD, false));
    let size = px(NAME_SIZE.points());
    let ascent = f32::from(system.ascent(id, size));
    let descent = f32::from(system.descent(id, size)).abs();
    name_line_top(under_line, alone, cx) + (NAME_LINE - ascent - descent) / 2. + ascent
}

/// Whether a member's line stands alone, with no bubble under it.
fn stands_alone(model: &RowModel) -> bool {
    let RowKind::Member { working, quiet, .. } = model.row.kind else { return false };
    working || quiet || model.row.at_name.is_some()
}

/// What a member's line says beside its name once it had nothing to add.
const QUIET_NOTE: &str = "Nothing to add";

/// Who of a group chat answers from here: its face, without its circle, in the column of the faces,
/// centred on its name, and its name in its colour as high as its first bubble's will be.
/// That bubble takes its place. While the member works before anything of its turn shows, or once
/// it had nothing to add, its face stands in its circle, as tall as a bubble of one line, and the
/// working line, or that it had nothing to add, follows its name after a dot. So does its turn's
/// fold, which has no row of its own then. What stands `beside` the name comes with how far its
/// words start in from its side.
pub fn member_row(model: &RowModel, beside: Option<(AnyElement, f32)>, fold_open: bool, cx: &App) -> AnyElement {
    let RowKind::Member { name, drawing, color, quiet, .. } = &model.row.kind else {
        return div().into_any_element();
    };
    let c = colors(cx);
    let color = face_color(color, cx);
    let under_line = model.row.under_line;
    let alone = stands_alone(model);
    let top = if alone { working_gap(under_line) } else { first_name_top(under_line, cx) };
    let face = div().flex_none().size(px(CHAT_FACE)).flex().items_center().justify_center();
    let face = match alone {
        true => face.rounded_full().border_1().border_color(c.border),
        false => face,
    };
    let dot = || {
        div()
            .flex_none()
            .ml(px(-CHAT_FACE_GAP))
            .text_size(WORKING_TEXT)
            .line_height(px(NAME_LINE))
            .text_color(c.muted_strongest_foreground)
            .whitespace_nowrap()
            .child("\u{a0}·\u{a0}")
    };
    let line = div()
        .pt(px(top))
        .when(!alone, |row| row.pb(px(MEMBER_BELOW - NAME_LINE / 2.)))
        .h(px(member_height(under_line, alone, cx)))
        .flex()
        .items_center()
        .gap(px(CHAT_FACE_GAP))
        .child(face.child(bot_face(drawing, color, MEMBER_FACE)))
        .child(
            div()
                .when(alone, |name| name.ml(px(WORKING_NAME_GAP)))
                .map(|name| match beside {
                    // What stands beside it is cut short before the name is.
                    Some(_) => name.flex_none().max_w(relative(0.6)),
                    None => name.min_w_0(),
                })
                .truncate()
                .text_size(NAME_SIZE)
                .line_height(px(NAME_LINE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(name.clone()),
        )
        .when_some(beside, |row, (beside, words_in)| {
            row.child(dot()).child(div().ml(px(-CHAT_FACE_GAP - words_in)).min_w_0().child(beside))
        })
        .when(*quiet, |row| {
            let note = div()
                .flex_none()
                .ml(px(-CHAT_FACE_GAP))
                .text_size(WORKING_TEXT)
                .line_height(px(NAME_LINE))
                .text_color(c.muted_stronger_foreground)
                .whitespace_nowrap()
                .child(QUIET_NOTE);
            row.child(dot()).child(note)
        });
    if fold_open {
        return div().h(px(open_fold_height(under_line))).child(line).into_any_element();
    }
    line.into_any_element()
}

/// When a chat's messages go on after a while or on another day, as a messenger's small line
/// between them: "Today 9:41". It is as tall as a line across the chat.
pub fn time_row(label: &str, cx: &App) -> AnyElement {
    div()
        .h(px(super::rows::CHAT_LINE_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .text_size(TextSize::Xs)
        .text_color(colors(cx).muted_foreground)
        .child(label.to_string())
        .into_any_element()
}
