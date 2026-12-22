use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::{self, ControlSize, colors};
use crate::ui::{Spinner, icons};

/// A jump button floats this far from the edge of the rows it goes to: above the composer, or above
/// the transcript's end without one, and as far under the top bar.
pub const JUMP_BUTTON_GAP: f32 = 10.;
/// A page has no composer, so its jump buttons sit closer to the bars.
pub const PAGE_JUMP_BUTTON_GAP: f32 = 4.;
pub const JUMP_BUTTON_SIDE: f32 = 32.;

/// A round button over rows with an arrow, which goes to their top or their end, and keeps the
/// pointer from the rows under it. It shows the spinner while it waits for the rows it goes to.
pub fn jump_button(
    id: &'static str,
    symbol: &'static str,
    tip: &'static str,
    pending: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = colors(cx);
    div()
        .id(id)
        .occlude()
        .size(px(JUMP_BUTTON_SIDE))
        .rounded_full()
        .bg(c.popover)
        .hover(|button| button.bg(c.border_popover))
        .cursor_default()
        .border_1()
        .border_color(c.border_popover)
        .shadow(c.shadow(theme::ShadowSize::Md, theme::Opacity::Shadow))
        .flex()
        .items_center()
        .justify_center()
        .text_color(c.foreground)
        .map(|button| match pending {
            true => button.child(Spinner::regular().render(cx)),
            false => button.child(icons::symbol(symbol, ControlSize::Regular.symbol())),
        })
        .tooltip(crate::ui::tooltip(tip))
}
