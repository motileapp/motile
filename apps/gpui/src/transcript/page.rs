//! A bot's page over the main area, beside its chat: the way back to the chat alone and the
//! page's title in the top bar, and its program under it, drawn as a program in the chat is.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::render::openui::host::UiEvent;

use super::openui::{Sink, UiCx, root};
use super::page_jumps::{self, PageJumps, Way};
use super::rows::{error_box, row_key};
use crate::store::Store;
use crate::theme::{self, ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::jump_button::{PAGE_JUMP_BUTTON_GAP, jump_button};
use crate::ui::motion::{eased_from, lingering};
use crate::ui::{ActionButton, Spinner, icons};

pub struct PageRoute {
    store: Entity<Store>,
    /// How far the top bar's content starts from the pane's left edge.
    pub title_inset: f32,
    /// How wide the pane is.
    pub width: f32,
    moving: Rc<std::cell::Cell<bool>>,
    /// The page's scroll, by the page, as another one opens at its top.
    scroll: ScrollHandle,
    scroll_of: SharedString,
    jumps: PageJumps,
    /// Whether the pointer is on a jump button, which keeps it.
    jump_hovered: bool,
    resting: Option<Task<()>>,
    _subscription: Subscription,
}

impl PageRoute {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            title_inset: crate::thread::BESIDE_SIDEBAR_INSET,
            width: 0.,
            moving: Default::default(),
            scroll: ScrollHandle::new(),
            scroll_of: SharedString::default(),
            jumps: PageJumps::default(),
            jump_hovered: false,
            resting: None,
            _subscription: subscription,
        }
    }

    fn top_bar(&self, cx: &App) -> Div {
        let c = colors(cx);
        let store = self.store.read(cx);
        let page = store.shown_page().and_then(|open| open.page.as_ref());
        let title = page.map(|page| page.page.title.clone()).unwrap_or_default();
        let updated = page.map(|page| page.updated_text.clone()).filter(|text| !text.is_empty());
        let handle = self.store.clone();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(theme::TOP_BAR))
            .pl(px(self.title_inset))
            .pr(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_none().ml(px(crate::thread::BAR_BUTTON_LEAD)).child(
                ActionButton::icon("close-page", "x", "Close the page").large().on_click(move |_, _, cx| {
                    handle.update(cx, |store, cx| {
                        store.close_page();
                        cx.notify();
                    })
                }),
            ))
            .child(icons::symbol("layout-dashboard", IconSize::Md).text_color(c.muted_foreground))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .truncate()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .child(title),
                    )
                    .children(updated.map(|updated| {
                        div().truncate().text_size(TextSize::Xs).text_color(c.muted_foreground).child(updated)
                    })),
            )
    }

    /// Keeps the scroll and the jump buttons to the page that shows.
    fn follow_scroll(&mut self, cx: &mut Context<Self>) {
        let page = self.store.read(cx).shown_page().map(|open| format!("page-{}-{}", open.chat_id, open.row_id));
        let page = SharedString::from(page.unwrap_or_default());
        if page != self.scroll_of {
            self.scroll_of = page;
            self.scroll = ScrollHandle::new();
            self.jumps = PageJumps::default();
            self.jump_hovered = false;
        }
        let screen = f32::from(self.scroll.bounds().size.height);
        let content = screen + f32::from(self.scroll.max_offset().y);
        let before = self.jumps.shown();
        let moved = self.jumps.follow(-f32::from(self.scroll.offset().y), content, screen);
        // A button that goes doesn't say the pointer left it.
        self.jump_hovered &= self.jumps.shown() == before;
        if self.jumps.shown().is_none() {
            self.resting = None;
        } else if moved || self.resting.is_none() {
            self.rest(cx);
        }
    }

    /// Lets the jump button go once the page has rested, and the pointer isn't on it.
    fn rest(&mut self, cx: &mut Context<Self>) {
        self.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(page_jumps::REST).await;
            let _ = this.update(cx, |this, cx| {
                if this.jump_hovered {
                    return this.rest(cx);
                }
                this.jumps.rested();
                cx.notify();
            });
        }));
    }

    fn jump(&self, way: Way, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.store.read(cx).open_toast().is_some();
        let shown = self.jumps.shown().filter(|shown| *shown == way && !(way == Way::Top && toast));
        let (id, symbol, tip) = match way {
            Way::Top => ("page-to-top", "arrow-up", "Scroll to top"),
            Way::Bottom => ("page-to-end", "arrow-down", "Scroll to end"),
        };
        let (_, leaving) = lingering((id, 0usize), shown, page_jumps::FADE, window, cx)?;
        let opacity = eased_from((id, 1usize), 0., if leaving { 0. } else { 1. }, page_jumps::FADE, window, cx);
        let button = jump_button(id, symbol, tip, false, cx)
            .on_hover(cx.listener(|this, hovered, _, _| this.jump_hovered = *hovered))
            .on_click(cx.listener(move |this, _, _, cx| {
                let end = match way {
                    Way::Top => px(0.),
                    Way::Bottom => -this.scroll.max_offset().y,
                };
                this.scroll.set_offset(point(px(0.), end));
                this.jump_hovered = false;
                cx.notify();
            }));
        let place = div().absolute().left_0().right_0().flex().justify_center().opacity(opacity).child(button);
        let place = match way {
            Way::Top => place.top(px(theme::TOP_BAR + PAGE_JUMP_BUTTON_GAP)),
            Way::Bottom => place.bottom(px(PAGE_JUMP_BUTTON_GAP)),
        };
        Some(place.into_any_element())
    }

    fn program(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let store = self.store.read(cx);
        let Some(open) = store.shown_page() else { return div().into_any_element() };
        let Some(ui) = open.ui.clone() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(colors(cx).muted_foreground)
                .child(Spinner::new(ControlSize::Large.symbol()).render(cx))
                .into_any_element();
        };
        let (chat_id, row_id) = (open.chat_id.clone(), open.row_id.clone());
        let handle = self.store.clone();
        let sink: Sink = {
            let (chat_id, row_id) = (chat_id.clone(), row_id.clone());
            Rc::new(move |node: &str, event: UiEvent, cx: &mut App| {
                let command =
                    Command::Ui { thread_id: chat_id.clone(), row_id: row_id.clone(), node: node.into(), event };
                handle.update(cx, |store, _| store.send(command));
            })
        };
        let width = (self.width - 2. * theme::CONTENT_PADDING).clamp(0., theme::CONTENT_WIDTH);
        let key = row_key(&row_id);
        let ui_cx = UiCx {
            row: row_id.clone().into(),
            key,
            column: width,
            width,
            window_height: f32::from(window.viewport_size().height),
            text_size: theme::PROSE_SIZE,
            surface: Surface::Background,
            streaming: !ui.complete,
            ground: None,
            in_control: false,
            sink,
            store: Some(self.store.clone()),
            transcript: None,
        };
        let errors = (!ui.errors.is_empty())
            .then(|| error_box(&format!("{row_id}-errors"), &ui.errors.join("\n"), &[], None, None, key, cx));
        div()
            .id(self.scroll_of.clone())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .px(px(theme::CONTENT_PADDING))
                    .pt(px(super::view::TOP_PADDING))
                    .pb(px(80.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w(px(width))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when_some(ui.tree.as_deref(), |column, tree| column.child(root(tree, &ui_cx, window, cx)))
                            .children(errors),
                    ),
            )
            .into_any_element()
    }
}

impl Render for PageRoute {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        self.follow_scroll(cx);
        let program = self.program(window, cx);
        let jumps = [Way::Top, Way::Bottom].map(|way| self.jump(way, window, cx));
        div()
            .id("page-route")
            .size_full()
            .relative()
            .bg(c.background)
            .text_color(c.foreground)
            .child(div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().bottom_0().child(program))
            .child(crate::settings::top_fade(c.background))
            .children(jumps.into_iter().flatten())
            .child(crate::ui::window_drag_strip("page-top-bar", theme::TOP_BAR, &self.moving))
            .child(self.top_bar(cx))
    }
}
