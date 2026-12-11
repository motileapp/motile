//! A cloud provider's key for dictation, set on one server or on every server that offers it.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::page::SettingsPage;
use crate::store::Store;
use crate::store::voice::{provider_name, provider_symbol};
use crate::theme::{IconSize, TextSize, colors};
use crate::ui::modal::modal;
use crate::ui::{ActionButton, Chip, InputField, beside, icons};

pub struct VoiceKeySheet {
    store: Entity<Store>,
    page: WeakEntity<SettingsPage>,
    provider: String,
    servers: Vec<String>,
    key: Entity<InputState>,
    /// It has closed and fades out.
    pub leaving: bool,
    _subscription: Subscription,
}

impl VoiceKeySheet {
    pub fn new(
        store: Entity<Store>,
        page: WeakEntity<SettingsPage>,
        provider: String,
        servers: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("API key"));
        let subscription = cx.subscribe(&key, |_, _, _: &InputEvent, cx| cx.notify());
        key.update(cx, |key, cx| key.focus(window, cx));
        Self { store, page, provider, servers, key, leaving: false, _subscription: subscription }
    }

    fn typed(&self, cx: &App) -> String {
        self.key.read(cx).value().trim().to_string()
    }

    /// The one server it is for, when that server has a key to remove.
    fn removable(&self, cx: &App) -> Option<String> {
        let [server] = self.servers.as_slice() else { return None };
        let providers = self.store.read(cx).voice.providers.get(server)?;
        providers.iter().any(|known| known.id == self.provider && known.configured).then(|| server.clone())
    }

    fn close(&self, cx: &mut App) {
        let _ = self.page.update(cx, |page, cx| page.close_voice_key_sheet(cx));
    }

    fn set(&self, key: String, cx: &mut App) {
        let (servers, provider) = (self.servers.clone(), self.provider.clone());
        self.store.update(cx, |store, _| {
            for server in &servers {
                store.set_voice_provider(server, &provider, Some(key.clone()), None);
            }
        });
        self.close(cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let key = self.typed(cx);
        if key.is_empty() {
            return;
        }
        self.set(key, cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if self.removable(cx).is_none() {
            return;
        }
        self.set(String::new(), cx);
    }
}

impl Render for VoiceKeySheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let chips: Vec<Chip> = self
            .servers
            .iter()
            .map(|server| Chip::new(store.server_name(server)).icon(store.server_symbol(server)))
            .collect();
        let kept = match self.servers.len() {
            1 => "Kept on this server, which sends your recordings with it.",
            _ => "Kept on these servers, which send your recordings with it.",
        };
        let remove = self.removable(cx).map(|_| {
            ActionButton::new("voice-key-remove", "Remove Key")
                .danger()
                .on_click(cx.listener(|this, _, _, cx| this.remove(cx)))
        });
        let cancel = ActionButton::new("voice-key-cancel", "Cancel")
            .ghost()
            .margin(beside(0., 4.))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let can_save = !self.typed(cx).is_empty();
        let save = ActionButton::new("voice-key-save", "Save")
            .primary()
            .disabled(!can_save)
            .margin(beside(4., 0.))
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_color(c.foreground)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icons::symbol(provider_symbol(&self.provider), IconSize::Lg))
                            .child(
                                div()
                                    .text_size(TextSize::Lg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} Key", provider_name(&self.provider))),
                            ),
                    )
                    .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(kept)),
            )
            .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
            .child(InputField::new(&self.key).secure(true))
            .child(div().flex().items_center().children(remove).child(div().flex_1()).child(cancel).child(save));
        let (close, save) = (cx.weak_entity(), cx.weak_entity());
        modal("voice-key", content, move |_, cx| {
            close.update(cx, |this, cx| this.close(cx)).ok();
        })
        .on_return(move |_, cx| {
            save.update(cx, |this, cx| this.save(cx)).ok();
        })
        .can_return(can_save)
        .width(380.)
        .leaving(self.leaving)
    }
}
