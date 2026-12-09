//! The dictation model's download in the sidebar, above the servers: how far it is and where, the
//! way to stop it, and that it is ready. `DictationRow` in `DictationViews.swift`.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::updates::{UpdateLabel, line};
use super::{BUTTON_OUTSET, SIDEBAR_EDGE};
use crate::store::Store;
use crate::store::voice::ModelStatus;
use crate::theme::{Surface, TextSize, colors};
use crate::ui::parts::progress_bar;
use crate::ui::{ActionButton, divider, tabular_numbers};

#[derive(IntoElement)]
pub struct DictationRow {
    store: Entity<Store>,
}

impl DictationRow {
    pub fn new(store: &Entity<Store>) -> Self {
        Self { store: store.clone() }
    }
}

/// Where the download is, after what is said of it: nothing on this device.
fn on(store: &Store, machine: &Option<String>) -> String {
    machine.as_ref().map(|server| format!(" on {}", store.server_name(server))).unwrap_or_default()
}

impl RenderOnce for DictationRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let state = self.store.read(cx);
        let content = match state.voice.download() {
            Some((machine, model)) if model.status == ModelStatus::Downloading => {
                let store = self.store.clone();
                let cancel = ActionButton::icon("dictation-cancel-download", "x", "Cancel the download")
                    .small()
                    .surface(Surface::Background)
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.cancel_voice_download();
                            cx.notify();
                        })
                    });
                let percent = div()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground)
                    .font_features(tabular_numbers())
                    .child(format!("{}%", (model.fraction() * 100.) as u32));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(line(
                        UpdateLabel::new(format!("Downloading dictation{}", on(state, &machine)), "mic")
                            .tint(c.foreground),
                        vec![percent.into_any_element(), cancel.into_any_element()],
                    ))
                    .child(progress_bar(model.fraction(), Surface::Background, cx))
            }
            Some((machine, model)) => {
                let store = self.store.clone();
                let retry = ActionButton::new("dictation-retry", "Try Again")
                    .small()
                    .surface(Surface::Background)
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.retry_voice_download();
                            cx.notify();
                        })
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(line(
                        UpdateLabel::new(format!("Dictation didn’t download{}", on(state, &machine)), "triangle-alert"),
                        vec![retry.into_any_element()],
                    ))
                    .children(
                        model
                            .error
                            .clone()
                            .map(|error| div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(error)),
                    )
            }
            None => {
                let machine = state.voice.just_ready.clone().flatten();
                let said = format!("Dictation is ready{}", on(state, &machine));
                line(UpdateLabel::new(said, "circle-check").tint(c.success), vec![])
            }
        };
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(divider(cx))
            .child(div().pl(px(SIDEBAR_EDGE)).pr(px(SIDEBAR_EDGE - BUTTON_OUTSET)).py(px(6.)).child(content))
    }
}
