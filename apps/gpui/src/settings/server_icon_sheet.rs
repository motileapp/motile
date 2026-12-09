//! The icon a server is shown with on every device of the account, chosen from a grid of tiles
//! and saved. The one its machine says it is is marked.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::auth_api::SERVER_ICONS;

use super::page::SettingsPage;
use crate::store::Store;
use crate::theme::{Surface, TextSize, colors};
use crate::ui::modal::modal;
use crate::ui::{ActionButton, OptionCard, beside};

const CAPTION: &str = "Shown on every device of your account.";
const COLUMNS: usize = 5;
const GAP: f32 = 8.;

pub struct ServerIconSheet {
    store: Entity<Store>,
    page: WeakEntity<SettingsPage>,
    server_id: String,
    picked: Option<&'static str>,
    /// It has closed and fades out.
    pub leaving: bool,
}

impl ServerIconSheet {
    pub fn new(store: Entity<Store>, page: WeakEntity<SettingsPage>, server_id: String) -> Self {
        Self { store, page, server_id, picked: None, leaving: false }
    }

    fn close(&self, cx: &mut App) {
        let _ = self.page.update(cx, |page, cx| page.close_server_icon_sheet(cx));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let server = self.store.read(cx).servers.iter().find(|server| server.id == self.server_id).cloned();
        if let (Some(server), Some(picked)) = (server, self.picked) {
            self.store.update(cx, |store, _| store.set_server_icon(picked, &server));
        }
        self.close(cx);
    }
}

impl Render for ServerIconSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let server = self.store.read(cx).servers.iter().find(|server| server.id == self.server_id).cloned();
        let (name, current, detected) = server
            .map_or((String::new(), "server", "server"), |server| (server.name, server.icon, server.detected_icon));
        let shown = self.picked.unwrap_or(current);
        let tiles = SERVER_ICONS.iter().enumerate().map(|(index, (icon, label))| {
            let tile = OptionCard::new(("server-icon", index), *label, *icon == shown)
                .symbol(icon)
                .surface(Surface::Popover)
                .when(*icon == detected, |tile| tile.mark("search-check", c.success, "Detected"));
            let sheet = cx.weak_entity();
            let icon = *icon;
            tile.on_press(move |_, cx| {
                let _ = sheet.update(cx, |sheet, cx| {
                    sheet.picked = Some(icon);
                    cx.notify();
                });
            })
        });
        let grid = div().grid().grid_cols(COLUMNS as u16).gap(px(GAP)).children(tiles);
        let cancel = ActionButton::new("server-icon-cancel", "Cancel")
            .ghost()
            .margin(beside(0., 4.))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let save = ActionButton::new("server-icon-save", "Save")
            .primary()
            .margin(beside(4., 0.))
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .text_color(c.foreground)
            .child(
                div()
                    .text_size(TextSize::Lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(format!("Icon for {name}")),
            )
            .child(div().mt(px(4.)).text_size(TextSize::Sm).text_color(c.muted_foreground).child(CAPTION))
            .child(div().mt(px(16.)).child(grid))
            .child(div().mt(px(20.)).flex().justify_end().child(cancel).child(save));
        let (close, save) = (cx.weak_entity(), cx.weak_entity());
        modal("server-icon", content, move |_, cx| {
            close.update(cx, |this, cx| this.close(cx)).ok();
        })
        .on_return(move |_, cx| {
            save.update(cx, |this, cx| this.save(cx)).ok();
        })
        .width(540.)
        .leaving(self.leaving)
    }
}
