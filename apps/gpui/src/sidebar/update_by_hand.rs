//! The command that updates a server that can't install an update itself, to run on its machine:
//! the Mac app's `UpdateByHandSheet`.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::models::UpdateByHand;
use crate::store::Store;
use crate::theme::{TextSize, colors};
use crate::ui::{ActionButton, CommandBox};

#[derive(IntoElement)]
pub struct UpdateByHandSheet {
    store: Entity<Store>,
    request: UpdateByHand,
}

impl UpdateByHandSheet {
    pub fn new(store: Entity<Store>, request: UpdateByHand) -> Self {
        Self { store, request }
    }

    pub fn close(store: &Entity<Store>, cx: &mut App) {
        store.update(cx, |store, cx| {
            store.updating_by_hand = None;
            cx.notify();
        });
    }
}

impl RenderOnce for UpdateByHandSheet {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let name = self.store.read(cx).server(Some(&self.request.server_id)).map(|server| server.short_name.clone());
        let title = format!("Update {}", name.as_deref().unwrap_or("Your Server"));
        let install = self.request.install;
        let store = self.store.clone();
        let done = ActionButton::new("update-by-hand-done", "Done")
            .primary()
            .on_click(move |_, _, cx| Self::close(&store, cx));
        div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_color(c.foreground)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_size(TextSize::Sm).text_color(c.muted_foreground).child(self.request.message)),
            )
            .child(CommandBox::new("update-by-hand-command", Some(install.command)).spans(install.spans))
            .child(div().flex().justify_end().child(done))
    }
}
