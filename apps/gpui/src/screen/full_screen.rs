//! The server's screen over the whole window, to work in, under the window's top bar, which has
//! the pill that leaves it at its end; its middle moves the window, as the Mac's does.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use super::picture::ScreenPicture;
use crate::store::Store;
use crate::theme::{self, ControlSize};
use crate::ui::ActionButton;

const EXIT: ControlSize = ControlSize::Large;
/// As far from the window's edge as from the top bar's.
const EXIT_INSET: f32 = (theme::TOP_BAR - EXIT.height()) / 2.;

pub fn cover(
    picture: &Entity<ScreenPicture>,
    store: &Entity<Store>,
    moving: &Rc<Cell<bool>>,
    window: &mut Window,
    app: &mut App,
) -> AnyElement {
    let c = theme::colors(app);
    let area = crate::window_frame::content_bounds(window);
    let trailing = EXIT_INSET + crate::window_frame::trailing_room(window, app);
    let store = store.clone();
    let exit = ActionButton::new("exit-screen-full-screen", "Exit full screen")
        .symbol("shrink")
        .symbol_size(EXIT.small_symbol())
        .size(EXIT)
        .outline()
        .round(true)
        .help("Exit full screen (Esc)")
        .on_click(move |_, _, app| {
            store.update(app, |store, cx| {
                store.screens.full_screen = None;
                cx.notify();
            })
        });
    let cover = div()
        .id("screen-full-screen")
        .occlude()
        .relative()
        .w(area.size.width)
        .h(area.size.height)
        .bg(c.background)
        .child(crate::ui::window_drag_strip("screen-full-screen-top-bar", theme::TOP_BAR, moving))
        .child(div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(picture.clone()))
        .child(div().absolute().top_0().right(px(trailing)).h(px(theme::TOP_BAR)).flex().items_center().child(exit))
        .children(crate::window_frame::buttons(window, app));
    deferred(anchored().position(area.origin).child(cover)).with_priority(4).into_any_element()
}
