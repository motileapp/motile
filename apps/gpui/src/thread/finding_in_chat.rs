//! Under the top bar while Show in Chat looks for its row, once that takes a moment, as long
//! threads do. As tall as the transcript's round buttons, where the way to the top is.
//! `FindingInChat.swift`.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{self, ControlSize, TextSize, colors};
use crate::transcript::view::{JUMP_BUTTON_GAP, JUMP_BUTTON_SIDE};
use crate::ui::Spinner;

const HEIGHT: f32 = JUMP_BUTTON_SIDE;
/// How far it slides down as it comes in.
const SLIDE: f32 = 6.;

/// The pill, `shown` of the way in.
pub fn finding_in_chat(shown: f32, cx: &App) -> impl IntoElement {
    let c = colors(cx);
    let spinner = ControlSize::Regular.symbol();
    div().absolute().left_0().right_0().top(px(theme::TOP_BAR + JUMP_BUTTON_GAP)).flex().justify_center().child(
        div()
            .relative()
            .top(px(-SLIDE * (1. - shown)))
            .opacity(shown)
            .h(px(HEIGHT))
            .pl(px((HEIGHT - spinner.side()) / 2. - 1.))
            .pr(px(HEIGHT / 2. - 1.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded_full()
            .bg(c.popover)
            .border_1()
            .border_color(c.border_popover)
            .shadow(c.shadow(theme::ShadowSize::Lg, theme::Opacity::ShadowStronger))
            .block_mouse_except_scroll()
            .text_size(TextSize::Sm)
            .text_color(c.foreground)
            .whitespace_nowrap()
            .child(Spinner::new(spinner).render(cx))
            .child("Finding in chat"),
    )
}
