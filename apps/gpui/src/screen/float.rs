//! The thread's server's screen in a box over the thread, only to watch: dragged anywhere to move it
//! and from its edges to resize it, with the screen's shape kept. Its buttons show while the
//! pointer is over it. It stays inside its room: the pane less its top bar and the composer,
//! `geometry::MARGIN` from each.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::geometry::{self, DEFAULT_ASPECT, Edges, MARGIN, Rect};
use super::picture::ScreenPicture;
use crate::store::Store;
use crate::store::screen::ScreenPlace;
use crate::theme::{self, ControlSize, Opacity, ShadowSize, colors};
use crate::ui::{ActionButton, PILL_BUTTON, Variant, button_pill, pill_button_margin};

/// How far into and out of the box an edge takes a drag that resizes it.
const EDGE_REACH: f32 = 5.;
const CORNER_REACH: f32 = 14.;
/// How far its buttons are from the box's corners.
const BUTTONS_INSET: f32 = 5.;
/// Its corners, around its round buttons'.
pub const RADIUS: f32 = ControlSize::Large.height() / 2. + BUTTONS_INSET;

#[derive(Clone, Copy)]
enum Dragging {
    Move,
    Resize(Edges),
}

struct Drag {
    dragging: Dragging,
    from: Rect,
    start: Point<Pixels>,
}

pub struct ScreenFloat {
    store: Entity<Store>,
    key: String,
    picture: Entity<ScreenPicture>,
    /// The pane's size as last drawn, and how much of its bottom the composer takes.
    size: Option<Size<Pixels>>,
    pub bottom_inset: f32,
    /// The box while it is moved or resized.
    moving: Option<Rect>,
    drag: Option<Drag>,
    hovered: bool,
}

impl ScreenFloat {
    pub fn new(
        store: Entity<Store>,
        key: String,
        server_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picture = cx.new(|cx| ScreenPicture::new(store.clone(), server_id, ScreenPlace::Float, window, cx));
        Self { store, key, picture, size: None, bottom_inset: 0., moving: None, drag: None, hovered: false }
    }

    pub fn shows(&self, key: &str, server_id: &str, cx: &App) -> bool {
        self.key == key && self.picture.read(cx).server_id() == server_id
    }

    fn room(&self) -> Option<Rect> {
        let size = self.size?;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let top = theme::TOP_BAR + MARGIN;
        let bottom = (height - self.bottom_inset - MARGIN).max(top);
        Some(Rect::new(MARGIN, top, (width - 2. * MARGIN).max(0.), bottom - top))
    }

    fn aspect(&self, cx: &App) -> f32 {
        let server_id = self.picture.read(cx).server_id();
        let shown = self.store.read(cx).screens.shown.get(server_id);
        shown
            .filter(|shown| shown.width > 0 && shown.height > 0)
            .map_or(DEFAULT_ASPECT, |shown| shown.width as f32 / shown.height as f32)
    }

    fn begin(&mut self, dragging: Dragging, from: Rect, start: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag = Some(Drag { dragging, from, start });
        cx.notify();
    }

    fn dragged(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(drag), Some(room)) = (self.drag.as_ref(), self.room()) else { return };
        let (dx, dy) = (f32::from(position.x - drag.start.x), f32::from(position.y - drag.start.y));
        self.moving = Some(match drag.dragging {
            Dragging::Move => geometry::kept(drag.from.offset(dx, dy), room),
            Dragging::Resize(edges) => geometry::resized(drag.from, edges, (dx, dy), self.aspect(cx), room),
        });
        cx.notify();
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        if let (Some(moving), Some(room)) = (self.moving.take(), self.room()) {
            self.store.update(cx, |store, cx| {
                store.place_screen_float(moving, room);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The buttons that take the screen elsewhere and over the whole window, at the box's top left,
    /// and the one that closes it, at its top right.
    fn buttons(&self, window: &Window, cx: &mut Context<Self>) -> [Div; 2] {
        let button = |id: &'static str, symbol: &'static str, help: &'static str, first: bool, last: bool| {
            ActionButton::icon(id, symbol, help)
                .variant(Variant::OverlayGhost)
                .size(PILL_BUTTON)
                .round(true)
                .symbol_size(ControlSize::Large.small_symbol())
                .margin(pill_button_margin(first, last))
        };
        let pops_out = super::window::can_pop_out(window);
        let elsewhere = button_pill(cx)
            .child(button("screen-full-screen", "expand", "Full screen", true, false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.open_full_screen();
                        cx.notify();
                    })
                },
            )))
            .when(pops_out, |pill| {
                pill.child(button("screen-pop-out", "square-arrow-out-up-right", "Pop out", false, false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |store, cx| {
                            store.pop_out_screen(ScreenPlace::Float, cx);
                            cx.notify();
                        })
                    }),
                ))
            })
            .child(button("screen-back", "panel-right", "Back to panel", false, true).on_click(cx.listener(
                |this, _, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.open_tab(crate::panel::state::PanelTab::Screen);
                        cx.notify();
                    })
                },
            )));
        let key = self.key.clone();
        let close = div().child(
            ActionButton::icon("screen-close", "x", "Close")
                .overlay()
                .large()
                .round(true)
                .symbol_size(ControlSize::Large.small_symbol())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.close_screen_float(&key);
                        cx.notify();
                    })
                })),
        );
        let place = |pill: Div| pill.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        [
            div().absolute().top(px(BUTTONS_INSET)).left(px(BUTTONS_INSET)).child(place(elsewhere)),
            div().absolute().top(px(BUTTONS_INSET)).right(px(BUTTONS_INSET)).child(place(close)),
        ]
    }

    /// The strips along the box's edges and the squares at its corners that resize it.
    fn edges(&self, frame: Rect, cx: &mut Context<Self>) -> Vec<AnyElement> {
        Edges::ALL
            .into_iter()
            .enumerate()
            .map(|(index, edges)| {
                let reach = if edges.is_corner() { CORNER_REACH } else { 2. * EDGE_REACH };
                let cursor = match edges {
                    Edges { top: true, left: true, .. } | Edges { bottom: true, right: true, .. } => {
                        CursorStyle::ResizeUpLeftDownRight
                    }
                    Edges { top: true, right: true, .. } | Edges { bottom: true, left: true, .. } => {
                        CursorStyle::ResizeUpRightDownLeft
                    }
                    Edges { left: true, .. } | Edges { right: true, .. } => CursorStyle::ResizeLeftRight,
                    _ => CursorStyle::ResizeUpDown,
                };
                let strip = div().id(("screen-float-edge", index)).absolute().cursor(cursor);
                let strip = match (edges.left, edges.right) {
                    (true, _) => strip.left(px(-EDGE_REACH)).w(px(reach)),
                    (_, true) => strip.right(px(-EDGE_REACH)).w(px(reach)),
                    _ => strip.left(px(CORNER_REACH - EDGE_REACH)).right(px(CORNER_REACH - EDGE_REACH)),
                };
                let strip = match (edges.top, edges.bottom) {
                    (true, _) => strip.top(px(-EDGE_REACH)).h(px(reach)),
                    (_, true) => strip.bottom(px(-EDGE_REACH)).h(px(reach)),
                    _ => strip.top(px(CORNER_REACH - EDGE_REACH)).bottom(px(CORNER_REACH - EDGE_REACH)),
                };
                strip
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.begin(Dragging::Resize(edges), frame, event.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for ScreenFloat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let this = cx.entity().downgrade();
        let dragging = self.drag.is_some();
        let measure = canvas(
            move |bounds, _, cx| {
                let size = bounds.size;
                let _ = this.update(cx, |float, cx| {
                    if float.size != Some(size) {
                        float.size = Some(size);
                        cx.notify();
                    }
                });
                this
            },
            move |_, this, window, _| {
                if !dragging {
                    return;
                }
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = on.update(cx, |float, cx| float.dragged(event.position, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = this.update(cx, |float, cx| float.settle(cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        let container = div().absolute().inset_0().child(measure);
        let Some(room) = self.room() else { return container };
        let saved = self.store.read(cx).screen_float_spot();
        let frame = self.moving.unwrap_or_else(|| geometry::placed(saved, room, self.aspect(cx)));
        let edges = self.edges(frame, cx);
        container.child(
            div()
                .id("screen-float")
                .absolute()
                .left(px(frame.x))
                .top(px(frame.y))
                .w(px(frame.width))
                .h(px(frame.height))
                .rounded(px(RADIUS))
                .bg(c.background)
                .shadow(c.shadow(ShadowSize::Lg, Opacity::ShadowStronger))
                .occlude()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.hovered = *hovered;
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.begin(Dragging::Move, frame, event.position, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(self.picture.clone())
                .child(div().absolute().inset_0().rounded(px(RADIUS)).border_1().border_color(c.border_popover))
                .children(edges)
                .when(self.hovered || dragging, |float| float.children(self.buttons(window, cx))),
        )
    }
}
