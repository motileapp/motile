//! What the composer shows of the agents the thread's agent started: the strip over it while
//! some wait for the user, and the bar in its place while one of them is shown. And the strip
//! over it while a side chat of the thread waits, works or monitors out of sight.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::WaitingChild;
use motile_core::render::agents::AgentView;
use motile_protocol::wire::ToolStatus;

use super::strips::{HEIGHT, margin, strip};
use crate::models::{ThreadInfo, ask_label, ask_phrase};
use crate::panel::view::agent_time;
use crate::store::Store;
use crate::theme::{self, ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::{ActionButton, AgentAvatar, icons, text_width};

const TEXT_SIZE: TextSize = TextSize::Xs;

/// Above the composer of a thread whose agent started agents that wait for the user: which, and
/// the way to the first of them, where it is answered.
pub fn children_strip(store: &Entity<Store>, text: String, first: &WaitingChild, count: usize, cx: &App) -> Div {
    let c = colors(cx);
    let (word, symbol) = ask_label(first.ask);
    // A narrow composer says what is asked without naming the agent.
    let short = if count == 1 { format!("Agent {}", ask_phrase(first.ask)) } else { text.clone() };
    let (store, thread_id) = (store.clone(), first.thread_id.clone());
    strip(true, Some(HEIGHT), cx)
        .child(
            div()
                .ml(px(14.))
                .mr(px(7.))
                .flex_shrink_0()
                .child(icons::symbol(symbol, IconSize::text(TEXT_SIZE)).text_color(c.warning)),
        )
        .child(
            div()
                .id("children-waiting")
                .min_w_0()
                .text_size(TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.warning)
                .tooltip(crate::ui::tooltip(text.clone()))
                .child(ShortWhenNarrow { full: text.into(), short: short.into() }),
        )
        .child(div().flex_1().min_w(px(8.)))
        .child(
            ActionButton::new("open-waiting-child", format!("Open {word}"))
                .help(format!("Open {}", first.title))
                .ghost()
                .surface(Surface::Composer)
                .margin(margin())
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.open_child(&thread_id, cx);
                        cx.notify();
                    })
                }),
        )
}

/// Above the composer of a thread whose side chat waits for the user, works or monitors while the
/// panel doesn't show it: which, and the way to it.
pub fn side_chat_strip(store: &Entity<Store>, side_chat: &ThreadInfo, cx: &App) -> Div {
    let c = colors(cx);
    let (color, symbol, said) = match side_chat.asking() {
        Some(ask) => (c.warning, ask_label(ask).1, format!("Side chat {}", ask_phrase(ask))),
        None if side_chat.running => (c.process, "messages-square", "Side chat is working".to_string()),
        None => (c.foreground, "messages-square", "Side chat is monitoring".to_string()),
    };
    let title = side_chat.title.clone();
    let (store, thread_id) = (store.clone(), side_chat.id.clone());
    strip(true, Some(HEIGHT), cx)
        .child(
            div()
                .ml(px(14.))
                .mr(px(7.))
                .flex_shrink_0()
                .child(icons::symbol(symbol, IconSize::text(TEXT_SIZE)).text_color(color)),
        )
        .child(
            div()
                .min_w_0()
                .text_size(TEXT_SIZE)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .truncate()
                .child(format!("{said} · {title}")),
        )
        .child(div().flex_1().min_w(px(8.)))
        .child(
            ActionButton::new("open-side-chat", "Open")
                .help(format!("Open {title}"))
                .ghost()
                .surface(Surface::Composer)
                .margin(margin())
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.open_child(&thread_id, cx);
                        cx.notify();
                    })
                }),
        )
}

/// The whole text where it fits, else the short one, cut at its end.
#[derive(IntoElement)]
struct ShortWhenNarrow {
    full: SharedString,
    short: SharedString,
}

impl RenderOnce for ShortWhenNarrow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let width = window.use_state(cx, |_, _| std::rc::Rc::new(std::cell::Cell::new(f32::MAX)));
        let room = width.read(cx).clone();
        let fits = text_width(&self.full, TEXT_SIZE, FontWeight::MEDIUM, window) <= room.get();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(
                canvas(
                    move |bounds, window, _| {
                        let width = f32::from(bounds.size.width);
                        if (room.get() - width).abs() > 0.5 {
                            room.set(width);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(if fits { self.full } else { self.short })
    }
}

/// The way back's arrow stands close to its words.
const BACK_GAP: f32 = 4.;
/// What the bar says stands twice its gap from the way back.
const BACK_APART: f32 = 8.;

/// In place of the composer of an agent the thread's agent started, which runs on its own and
/// can't be written to: how it is doing, and the way back to the thread.
pub fn agent_bar(store: &Entity<Store>, agent: &AgentView, cx: &App) -> impl IntoElement {
    let c = colors(cx);
    let height = ControlSize::Large.height() + 8.;
    let store = store.clone();
    let stopping = store.clone();
    div()
        .w_full()
        .max_w(px(theme::COMPOSER_WIDTH))
        .h(px(height))
        .pl(px((height - crate::ui::agent_avatar::SIDE) / 2.))
        .pr(px((height - ControlSize::Regular.height()) / 2.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(c.composer)
        .rounded(px(height / 2.))
        .border_1()
        .border_color(c.border_composer)
        .shadow(c.shadow(theme::ShadowSize::Lg, theme::Opacity::Shadow))
        .block_mouse_except_scroll()
        .child(AgentAvatar::new(agent.agent).state(agent.state).bot(agent.bot.clone()))
        .child(
            div()
                .min_w_0()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.foreground)
                .truncate()
                .child(agent.title.clone()),
        )
        .child(agent_time(agent, cx))
        .child(div().flex_1().min_w(px(8.)))
        .child(
            div()
                .min_w_0()
                .mr(px(BACK_APART))
                .text_size(TEXT_SIZE)
                .text_color(c.muted_foreground)
                .truncate()
                .child("Runs on its own"),
        )
        .when(agent.status == ToolStatus::Running, |bar| {
            bar.child(
                ActionButton::new("stop-agent-thread", "Stop All")
                    .help("Stop the thread and its agents")
                    .ghost()
                    .round(true)
                    .surface(Surface::Composer)
                    .on_click(move |_, _, cx| stopping.update(cx, |store, cx| store.stop_thread(cx))),
            )
        })
        .child(
            ActionButton::new("go-back", "Go Back")
                .symbol("corner-left-up")
                .gap(BACK_GAP)
                .help("Back to the thread")
                .primary()
                .round(true)
                .surface(Surface::Composer)
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.show_agents(cx);
                        cx.notify();
                    })
                }),
        )
}
