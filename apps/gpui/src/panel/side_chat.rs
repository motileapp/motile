//! A side chat in the right panel: its title with what can be done with it, its transcript, and
//! its composer over the transcript's end, which writes to it while its parent keeps working.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::view::RightPanelView;
use crate::composer::Composer;
use crate::store::{ComposerScope, Store};
use crate::theme::{self, TextSize, colors};
use crate::transcript::view::TranscriptView;
use crate::ui::ActionButton;

/// The room around the composer, from the panel's sides and bottom.
const COMPOSER_INSET: f32 = 12.;
/// The room above the composer the transcript fades out in.
const COMPOSER_GAP: f32 = 24.;

pub struct SideChatView {
    store: Entity<Store>,
    thread_id: String,
    transcript: Entity<TranscriptView>,
    composer: Entity<Composer>,
    /// How wide and how tall the room of the composer was last drawn: the composer fits its width
    /// and the transcript leaves room for its height.
    composer_room: Rc<Cell<(f32, f32)>>,
}

impl SideChatView {
    pub fn new(store: Entity<Store>, thread_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let model = store.read(cx).side_transcript.clone();
        let transcript = cx.new(|cx| TranscriptView::new(store.clone(), model, false, cx).of_side_chat());
        let scope = ComposerScope::SideChat(thread_id.clone());
        let composer = cx.new(|cx| Composer::new(store.clone(), scope, window, cx));
        Self {
            store,
            thread_id,
            transcript,
            composer,
            composer_room: Rc::new(Cell::new((theme::COMPOSER_WIDTH, 120.))),
        }
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// The side chat's title, and the buttons that point the parent at it, open it in the thread's
    /// place and delete it. A draft has only the last.
    fn bar(&self, cx: &App) -> Div {
        let c = colors(cx);
        let store = self.store.read(cx);
        let thread = store.threads.get(&self.thread_id);
        let title = thread.map_or_else(|| "Side chat".to_string(), |thread| thread.title.clone());
        let started = thread.is_some();
        let act = |run: fn(&mut Store, &str, &mut Context<Store>)| {
            let (store, thread_id) = (self.store.clone(), self.thread_id.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                store.update(cx, |store, cx| {
                    run(store, &thread_id, cx);
                    cx.notify();
                })
            }
        };
        let buttons = div()
            .flex()
            .items_center()
            .gap(px(super::view::BAR_GAP))
            .when(started, |buttons| {
                buttons
                    .child(
                        ActionButton::new("add-to-chat", "Add to chat")
                            .symbol("square-plus")
                            .ghost()
                            .help("Point the thread's next message at this side chat")
                            .on_click(act(|store, thread_id, _| store.add_to_chat(thread_id))),
                    )
                    .child(
                        ActionButton::icon("open-as-thread", "square-arrow-out-up-right", "Open as a thread")
                            .on_click(act(|store, thread_id, cx| store.open_side_chat_as_thread(thread_id, cx))),
                    )
            })
            .child(
                ActionButton::icon("delete-side-chat", "trash-2", "Delete the side chat")
                    .on_click(act(|store, thread_id, cx| store.delete_side_chat(thread_id, cx))),
            );
        RightPanelView::bar(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(TextSize::Xs)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(title),
                )
                .child(buttons),
            cx,
        )
    }
}

impl Render for SideChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, inset) = self.composer_room.get();
        self.transcript.update(cx, |transcript, cx| transcript.set_bottom_inset(inset, cx));
        let width = (width - 2. * COMPOSER_INSET).min(theme::COMPOSER_WIDTH);
        self.composer.update(cx, |composer, cx| {
            if (composer.width - width).abs() > 0.5 {
                composer.width = width;
                cx.notify();
            }
        });
        let measured = self.composer_room.clone();
        div().size_full().flex().flex_col().child(self.bar(cx)).child(
            div().flex_1().min_h_0().relative().child(div().absolute().inset_0().child(self.transcript.clone())).child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .px(px(COMPOSER_INSET))
                    .pt(px(COMPOSER_GAP))
                    .pb(px(COMPOSER_INSET))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let room = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                                if measured.replace(room) != room {
                                    window.refresh();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(self.composer.clone()),
            ),
        )
    }
}
