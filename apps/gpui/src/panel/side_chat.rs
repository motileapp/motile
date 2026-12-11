//! A side chat in the right panel: its title with what can be done with it, its transcript, and
//! its composer over the transcript's end, which writes to it while its parent keeps working.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::view::RightPanelView;
use crate::composer::Composer;
use crate::models::{ThreadInfo, ago};
use crate::store::{ComposerScope, Store};
use crate::theme::{self, ControlSize, IconSize, Radius, TextSize, colors};
use crate::transcript::view::TranscriptView;
use crate::ui::{ActionButton, Highlight, edges, icons};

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

    /// The side chat's title, the way back to the others, and the buttons that point the parent at
    /// it, open it in the thread's place and delete it. A draft has only the last.
    fn bar(&self, cx: &App) -> Div {
        let c = colors(cx);
        let store = self.store.read(cx);
        let thread = store.threads.get(&self.thread_id);
        let title = thread.map_or_else(|| "New side chat".to_string(), |thread| thread.title.clone());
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
        let buttons = div().flex().items_center().gap(px(super::view::BAR_GAP)).when(started, |buttons| {
            buttons
                .child(
                    ActionButton::new("add-to-chat", "Add to chat")
                        .symbol("square-plus")
                        .ghost()
                        .help("Point the thread's next message at this side chat")
                        .on_click(act(|store, thread_id, cx| store.add_to_chat(thread_id, cx))),
                )
                .child(
                    ActionButton::icon("open-as-thread", "square-arrow-out-up-right", "Open as a thread")
                        .on_click(act(|store, thread_id, cx| store.open_side_chat_as_thread(thread_id, cx))),
                )
                .child(
                    ActionButton::icon("delete-side-chat", "trash-2", "Delete the side chat")
                        .on_click(act(|store, thread_id, cx| store.delete_side_chat(thread_id, cx))),
                )
        });
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(super::view::BAR_GAP))
            .when(started, |content| {
                content.child(
                    ActionButton::icon("all-side-chats", "arrow-left", "All side chats")
                        .on_click(act(|store, thread_id, cx| store.show_side_chats(thread_id, cx))),
                )
            })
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
            .child(buttons);
        match started {
            true => RightPanelView::bar_leading_button(content, cx),
            false => RightPanelView::bar(content, cx),
        }
    }

    /// The thread's side chats while this one waits for its first message, which it shows over
    /// its composer instead of its transcript.
    fn previous(&self, cx: &App) -> Vec<ThreadInfo> {
        let store = self.store.read(cx);
        let Some(side_chat) = store.side_chat.as_ref().filter(|side_chat| side_chat.thread_id == self.thread_id) else {
            return Vec::new();
        };
        if store.threads.contains_key(&self.thread_id) || side_chat.activity.running {
            return Vec::new();
        }
        store.side_chats_of(&side_chat.parent_id).into_iter().cloned().collect()
    }

    /// The side chats above the composer, whose room `bottom` leaves.
    fn list(&self, side_chats: Vec<ThreadInfo>, bottom: f32, cx: &App) -> Stateful<Div> {
        let c = colors(cx);
        let header = div()
            .px(px(10.))
            .py(px(super::ROW_MARGIN))
            .h(px(ControlSize::Regular.height() + 2. * super::ROW_MARGIN))
            .flex()
            .items_center()
            .text_size(TextSize::Xs)
            .font_weight(FontWeight::MEDIUM)
            .text_color(c.muted_foreground)
            .child("Previous side chats");
        div()
            .id("previous-side-chats")
            .size_full()
            .overflow_y_scroll()
            .px(px(8.))
            .pt(px(8. - super::ROW_MARGIN))
            .pb(px(bottom - super::ROW_MARGIN))
            .child(header)
            .children(side_chats.iter().map(|side_chat| self.row(side_chat, cx)))
    }

    /// A side chat of the thread: whether it waits, works or finished unseen, or else when it last
    /// changed. A click shows it in this one's tab.
    fn row(&self, side_chat: &ThreadInfo, cx: &App) -> Stateful<Div> {
        let c = colors(cx);
        let group: SharedString = format!("previous-side-chat-{}", side_chat.id).into();
        let (status, color, weight) = if side_chat.needs_approval {
            ("Waiting".to_string(), c.warning, FontWeight::MEDIUM)
        } else if side_chat.busy() {
            ("Working".to_string(), c.process, FontWeight::MEDIUM)
        } else if side_chat.unread {
            ("Finished".to_string(), c.success, FontWeight::MEDIUM)
        } else {
            (ago(side_chat.updated_at), c.muted_stronger_foreground, FontWeight::NORMAL)
        };
        let (store, from, to) = (self.store.clone(), self.thread_id.clone(), side_chat.id.clone());
        let inset = edges(super::ROW_MARGIN, 0., super::ROW_MARGIN, 0.);
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .px(px(10.))
            .py(px(super::ROW_MARGIN))
            .h(px(ControlSize::Regular.height() + 2. * super::ROW_MARGIN))
            .child(Highlight::new().radius(Radius::MD).inset(inset).render(group, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icons::symbol("message-square-text", IconSize::Md).text_color(c.muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(TextSize::Sm)
                            .text_color(c.foreground)
                            .truncate()
                            .child(side_chat.title.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(TextSize::Xs)
                            .font_weight(weight)
                            .text_color(color)
                            .child(status),
                    ),
            )
            .on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.switch_side_chat(&from, to.clone(), cx);
                    cx.notify();
                })
            })
    }
}

impl Render for SideChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, inset) = self.composer_room.get();
        self.transcript.update(cx, |transcript, cx| transcript.set_bottom_inset(inset, cx));
        let width = (width - 2. * theme::PANEL_COMPOSER_PADDING).min(theme::COMPOSER_WIDTH);
        self.composer.update(cx, |composer, cx| {
            if (composer.width - width).abs() > 0.5 {
                composer.width = width;
                cx.notify();
            }
        });
        let measured = self.composer_room.clone();
        let previous = self.previous(cx);
        let behind = match previous.is_empty() {
            true => div().absolute().inset_0().child(self.transcript.clone()),
            false => div().absolute().inset_0().child(self.list(previous, inset, cx)),
        };
        div().size_full().flex().flex_col().child(self.bar(cx)).child(
            div().flex_1().min_h_0().relative().child(behind).child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .px(px(theme::PANEL_COMPOSER_PADDING))
                    .pt(px(COMPOSER_GAP))
                    .pb(px(theme::PANEL_COMPOSER_PADDING))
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
