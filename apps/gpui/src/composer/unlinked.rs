//! In place of the composer's box for a thread whose server was unlinked, that went on on another
//! server, or a group chat with fewer than two bots left: the box, saying why the thread can only be read, with the ways on from it under
//! that.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Moved;
use motile_protocol::auth_api::DEFAULT_SERVER_ICON;

use super::{RADIUS, margin};
use crate::models::Server;
use crate::store::Store;
use crate::store::settings::SettingsSection;
use crate::theme::{self, IconSize, Opacity, Radius, Surface, TextSize, colors};
use crate::ui::{ActionButton, icons, skill_chip};

/// How far the words stand from the box's side, as the composer's text does, its border within.
const TEXT_INSET: f32 = 14.;
const TEXT_SIZE: TextSize = TextSize::Sm;

pub fn unlinked_box(store: &Entity<Store>, server: &Server, cx: &App) -> impl IntoElement {
    let c = colors(cx);
    let can_continue = store.read(cx).has_live_servers();
    let (settings, elsewhere) = (store.clone(), store.clone());
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(c.warning)
        .child(icons::symbol("unlink", IconSize::Sm))
        .child(div().flex_none().text_size(TEXT_SIZE).font_weight(FontWeight::MEDIUM).child("Read-only:"))
        .child(server_name_chip(server.short_name.clone(), server.icon, c.warning, cx))
        .child(div().min_w_0().text_size(TEXT_SIZE).font_weight(FontWeight::MEDIUM).truncate().child("is unlinked"));
    let buttons = div()
        .flex()
        .justify_end()
        .child(
            ActionButton::new("unlinked-settings", "Settings")
                .help(format!("Delete “{}” and its threads in Settings", server.short_name))
                .round(true)
                .surface(Surface::Composer)
                .margin(margin(1., 4.))
                .on_click(move |_, _, cx| {
                    settings.update(cx, |store, cx| {
                        store.open_settings(SettingsSection::Servers, None);
                        cx.notify();
                    })
                }),
        )
        .child(
            ActionButton::new("unlinked-continue", "Continue")
                .help("Start a thread on another server with everything that happened here")
                .primary()
                .round(true)
                .surface(Surface::Composer)
                .margin(margin(4., 8.))
                .disabled(!can_continue)
                .on_click(move |_, _, cx| {
                    elsewhere.update(cx, |store, cx| {
                        store.continue_on_another_server(cx);
                        cx.notify();
                    })
                }),
        );
    div()
        .id("unlinked-box")
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(TEXT_INSET - 1.))
        .bg(c.composer)
        .rounded(px(RADIUS))
        .border_1()
        .border_color(c.border_composer)
        .shadow(c.shadow(theme::ShadowSize::Md, theme::Opacity::Shadow))
        .child(title.px(px(TEXT_INSET - 1.)))
        .child(div().px(px(TEXT_INSET - 1.)).text_size(TEXT_SIZE).text_color(c.muted_foreground).child(
            "This thread is read-only. You can continue it on another server, or delete the server in settings.",
        ))
        .child(buttons)
}

/// A thread that moved on to another server: where it went on, and the way there.
pub fn moved_box(store: &Entity<Store>, moved: &Moved, cx: &App) -> impl IntoElement {
    let c = colors(cx);
    let icon = store.read(cx).server(Some(&moved.server_id)).map_or(DEFAULT_SERVER_ICON, |server| server.icon);
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(c.process)
        .child(icons::symbol("arrow-right-left", IconSize::Sm))
        .child(div().flex_none().text_size(TEXT_SIZE).font_weight(FontWeight::MEDIUM).child("Moved to"))
        .child(server_name_chip(moved.server.clone(), icon, c.process, cx));
    let (store, server_id, thread_id) = (store.clone(), moved.server_id.clone(), moved.thread_id.clone());
    let open = ActionButton::new("moved-open", format!("Open on {}", moved.server))
        .help("Open the thread where it went on")
        .primary()
        .round(true)
        .surface(Surface::Composer)
        .margin(margin(4., 8.))
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_thread_on(&server_id, &thread_id, cx);
                cx.notify();
            })
        });
    div()
        .id("moved-box")
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(TEXT_INSET - 1.))
        .bg(c.composer)
        .rounded(px(RADIUS))
        .border_1()
        .border_color(c.border_composer)
        .shadow(c.shadow(theme::ShadowSize::Md, theme::Opacity::Shadow))
        .child(title.px(px(TEXT_INSET - 1.)))
        .child(
            div()
                .px(px(TEXT_INSET - 1.))
                .text_size(TEXT_SIZE)
                .text_color(c.muted_foreground)
                .child(format!("Open it on {} to keep going.", moved.server)),
        )
        .child(div().flex().justify_end().child(open))
}

/// A server's icon and name, set apart as a skill is in a message: on a wash of the title's colour,
/// inside an edge.
fn server_name_chip(name: String, icon: &'static str, color: Hsla, cx: &App) -> Div {
    const BORDER: f32 = 1.;
    let c = colors(cx);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(skill_chip::GAP))
        .pl(px(skill_chip::ICON_INSET - BORDER))
        .pr(px(skill_chip::PADDING))
        .rounded(px(Radius::XS))
        .border(px(BORDER))
        .border_color(c.at(color, Opacity::ColorTintChart))
        .bg(c.wash(color, false))
        .text_size(TEXT_SIZE)
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .text_color(color)
        .child(icons::symbol(icon, IconSize::Xs))
        .child(name)
}

/// A group chat with fewer than two bots left: its chat stays to read, and adding a bot goes on.
pub fn closed_group_box(
    store: &Entity<Store>,
    group: &motile_core::bots::groups::GroupView,
    cx: &App,
) -> impl IntoElement {
    let c = colors(cx);
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(c.foreground)
        .child(icons::symbol("users", IconSize::Sm))
        .child(
            div()
                .min_w_0()
                .text_size(TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child("This group chat has fewer than two bots left."),
        );
    let (store, group_id) = (store.clone(), group.group.id.clone());
    let add = ActionButton::new("closed-group-add", "Add Bot")
        .help("Change the group chat's members")
        .primary()
        .round(true)
        .surface(Surface::Composer)
        .margin(margin(4., 8.))
        .on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.open_group_settings(&group_id);
                cx.notify();
            })
        });
    div()
        .id("closed-group-box")
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(TEXT_INSET - 1.))
        .bg(c.composer)
        .rounded(px(RADIUS))
        .border_1()
        .border_color(c.border_composer)
        .shadow(c.shadow(theme::ShadowSize::Md, theme::Opacity::Shadow))
        .child(title.px(px(TEXT_INSET - 1.)))
        .child(
            div()
                .px(px(TEXT_INSET - 1.))
                .text_size(TEXT_SIZE)
                .text_color(c.muted_foreground)
                .child("Add a bot to it to go on, or read what was said."),
        )
        .child(div().flex().justify_end().child(add))
}
