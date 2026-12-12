//! What an empty chat shows in its middle until its first message: who is in it and how to start.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::store::Store;
use crate::theme::{IconSize, TextSize, colors};
use crate::ui::bot_face::{Mood, backed_face, face_color, moving_face};

const GAP: f32 = 12.;

/// The open bot's or group chat's welcome.
pub fn chat_welcome(store: &Store, cx: &App) -> Option<Div> {
    let c = colors(cx);
    let side = IconSize::Hero.side();
    if let Some(group) = store.selected_group() {
        // Each face hides the one before it along its own outline.
        let faces = div().flex().children(group.faces.iter().enumerate().map(|(index, face)| {
            div().when(index > 0, |face| face.ml(px(-side * 0.14))).child(backed_face(
                &face.drawing,
                face_color(face.color, cx),
                side,
                c.background,
            ))
        }));
        return Some(welcome(faces, &group.group.title, "", "Message everyone, or @mention one of them", cx));
    }
    let bot = store.selected_bot()?;
    let name = &bot.bot.name;
    let hint =
        if bot.bot.running { format!("{name} says hello in a moment") } else { format!("Message {name} to start") };
    let face = moving_face(&bot.drawing, face_color(bot.color, cx), side, Mood::of(bot));
    Some(welcome(face, name, &bot.bot.description, &hint, cx))
}

fn welcome(faces: impl IntoElement, title: &str, detail: &str, hint: &str, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .size_full()
        .px(px(32.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(GAP))
        .text_center()
        .child(div().pb(px(4.)).child(faces))
        .child(
            div()
                .text_size(TextSize::Lg)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.foreground)
                .child(title.to_string()),
        )
        .when(!detail.is_empty(), |column| {
            column.child(div().text_size(TextSize::Sm).text_color(c.muted_foreground).child(detail.to_string()))
        })
        .child(div().text_size(TextSize::Sm).text_color(c.muted_stronger_foreground).child(hint.to_string()))
}
