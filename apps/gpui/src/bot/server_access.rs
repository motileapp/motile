//! A bot's Server Access, in its settings and on the New Bot page: the servers its server controls,
//! it first, and those that control its server, each a title over its servers, each with its icon,
//! wrapped. Only Edit Links acts.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::{AccessServer, ServerAccess};

use crate::models::server_icon_named;
use crate::settings::layout;
use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::{ActionButton, divider_on, icons};

pub const TITLE: &str = "Server Access";
pub const CAPTION: &str = "This bot can start agents and threads on the servers it controls.";

pub type EditLinks = Rc<dyn Fn(&mut Window, &mut App)>;

/// The group, Edit Links by its title opening Settings > Servers; disabled while leaving would lose
/// unsaved changes.
pub fn group(id: &'static str, access: &ServerAccess, edit_links: Option<EditLinks>, cx: &App) -> AnyElement {
    let block = |title: &str, servers: &[AccessServer]| {
        div().px(px(layout::INSET)).py(px(10.)).child(block(title, servers, TextSize::Sm, cx)).into_any_element()
    };
    let mut rows = vec![block(&access.controls_title, &access.controls)];
    if !access.controlled_by.is_empty() {
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        rows.push(block(&access.controlled_by_title, &access.controlled_by));
    }
    let disabled = edit_links.is_none();
    let edit = ActionButton::new("server-access-edit-links", "Edit Links")
        .link()
        .small()
        .disabled(disabled)
        .when(disabled, |button| button.help("Save or discard the changes first"))
        .on_click(move |_, window, cx| {
            if let Some(edit) = &edit_links {
                edit(window, cx)
            }
        });
    layout::accessory_group(id, TITLE, Some(CAPTION), edit.into_any_element(), rows, cx)
}

/// Server Access under the New Bot page's Model: the same titles over servers, unboxed.
pub fn fields(access: &ServerAccess, cx: &App) -> AnyElement {
    let inset = ControlSize::Large.padding();
    div()
        .px(px(inset))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(block(&access.controls_title, &access.controls, TextSize::Xs, cx))
        .when(!access.controlled_by.is_empty(), |blocks| {
            blocks.child(block(&access.controlled_by_title, &access.controlled_by, TextSize::Xs, cx))
        })
        .into_any_element()
}

/// A title over its servers, each its icon and name, as many to a line as fit.
fn block(title: &str, servers: &[AccessServer], size: TextSize, cx: &App) -> Div {
    let c = colors(cx);
    let server = |server: &AccessServer| {
        let name = match server.own {
            true => format!("{} (its server)", server.name),
            false => server.name.clone(),
        };
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(icons::symbol(server_icon_named(&server.icon), IconSize::text(size)).text_color(c.muted_foreground))
            .child(name)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().text_size(size).font_weight(FontWeight::MEDIUM).text_color(c.foreground).child(title.to_string()))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(14.))
                .gap_y(px(4.))
                .text_size(size)
                .text_color(c.muted_foreground)
                .children(servers.iter().map(server)),
        )
}
