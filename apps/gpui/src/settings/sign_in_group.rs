//! The sign-ins that stopped working, at the top of the settings. Each row opens what it signs in to.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::sign_ins::SignIn;

use super::layout::{INSET, ROW_GAP, ROW_HEIGHT};
use crate::models::SignInExt;
use crate::store::Store;
use crate::theme::{IconSize, Layer, Radius, Surface, TextSize, colors};
use crate::ui::control::dotted;
use crate::ui::{card_default, icons};

/// None when they all work.
pub fn sign_in_group(store: &Entity<Store>, cx: &App) -> Option<AnyElement> {
    let sign_ins = &store.read(cx).sign_ins;
    if sign_ins.is_empty() {
        return None;
    }
    let last = sign_ins.len() - 1;
    let rows = sign_ins.iter().enumerate().map(|(index, sign_in)| {
        // Inside the card's border, whose corners the light of the first and the last row follows.
        let corner = px(Radius::LG - 1.);
        row(store, sign_in, cx)
            .when(index == 0, |row| row.rounded_t(corner))
            .when(index == last, |row| row.rounded_b(corner))
            .when(index > 0, |row| row.border_t_1().border_color(Surface::Card.border(colors(cx))))
    });
    Some(card_default(div().flex().flex_col(), cx).children(rows.collect::<Vec<_>>()).into_any_element())
}

fn row(store: &Entity<Store>, sign_in: &SignIn, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(sign_in.title.clone()))
        .child(
            div()
                .text_size(TextSize::Xs)
                .text_color(c.muted_foreground)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis_middle()
                .child(dotted(sign_in.detail.clone(), c)),
        );
    let (store, opened) = (store.clone(), sign_in.clone());
    div()
        .id(ElementId::Name(format!("sign-in/{}", sign_in.id).into()))
        .min_h(px(ROW_HEIGHT))
        .px(px(INSET))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(ROW_GAP))
        .cursor_default()
        .hover(|row| row.bg(Surface::Card.layer(Layer::Row, c)))
        .child(icons::symbol("triangle-alert", IconSize::Md).text_color(c.warning))
        .child(words)
        .child(icons::symbol("chevron-right", IconSize::Md).text_color(c.muted_foreground))
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_settings_lit(opened.section(), &opened.id, cx);
                cx.notify();
            })
        })
}
