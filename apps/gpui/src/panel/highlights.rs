//! The Highlights tab: the thread's highlights, the latest first. A click shows one in the chat.
//! `HighlightsView.swift`.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::highlights::HighlightView;

use super::bot::{bar_title, counted};
use super::view::RightPanelView;
use super::{END_ROOM, ROW_MARGIN};
use crate::sidebar::footer::account_picture;
use crate::store::Store;
use crate::store::highlights::{ThreadHighlight, ThreadHighlights};
use crate::theme::{IconSize, Radius, TextSize, colors};
use crate::transcript::rows::stamp;
use crate::transcript::sender::agent_of;
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::excerpt::Excerpt;
use crate::ui::logos::agent_icon;
use crate::ui::menu::Menu;
use crate::ui::{edges, highlight as hover_light, relist, tooltip};

pub const EMPTY: &str = "Select words in the chat to highlight them, or ask the agent to highlight what matters.";

/// How many lines of a highlight the list shows.
const LINES: usize = 5;
/// The room around the rows.
const INSET: f32 = 6.;
/// How far past what is in sight rows are laid out.
const AHEAD: f32 = 400.;
/// The key of the row at the end that shows more are loading.
const LOADING: &str = "loading";

pub struct HighlightsView {
    store: Entity<Store>,
    thread_id: String,
    list: ListState,
    /// The rows as last listed, by their highlights' ids.
    rows: Vec<String>,
    /// How many the core was asked for, none until it was. It sends what changes of them until the
    /// thread is left.
    asked: usize,
    listed: bool,
}

impl HighlightsView {
    pub fn new(store: Entity<Store>, thread_id: String, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let list = ListState::new(0, ListAlignment::Top, px(AHEAD));
        Self { store, thread_id, list, rows: Vec::new(), asked: 0, listed: false }
    }

    /// Has enough of them loaded for the list with that one in sight.
    fn load(&mut self, index: usize, cx: &mut Context<Self>) {
        let count = ThreadHighlights::wanted(index);
        if count <= self.asked {
            return;
        }
        self.asked = count;
        self.store.update(cx, |store, _| store.list_highlights(&self.thread_id, count));
    }

    fn item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        self.load(index, cx);
        let kept = self.store.read(cx).thread_highlights.get(&self.thread_id);
        let Some(highlight) = kept.and_then(|kept| kept.highlights.get(index)).cloned() else {
            return div().h(px(END_ROOM)).child(RightPanelView::loading(cx)).into_any_element();
        };
        let top = if index == 0 { INSET } else { 0. };
        div().px(px(INSET)).pt(px(top)).child(self.row(&highlight, cx)).into_any_element()
    }

    /// Runs something on the store with the highlight, from a click.
    fn act(
        &self,
        highlight: &HighlightView,
        act: impl Fn(&mut Store, &HighlightView, &str) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let (store, thread_id, highlight) = (self.store.clone(), self.thread_id.clone(), highlight.clone());
        move |_, cx| {
            store.update(cx, |store, cx| {
                act(store, &highlight, &thread_id);
                cx.notify();
            })
        }
    }

    fn row(&self, kept: &ThreadHighlight, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let highlight = &kept.view;
        let show = self.act(highlight, Store::show_highlight_in_chat);
        let (this, held) = (cx.entity().downgrade(), highlight.clone());
        let id = SharedString::from(format!("highlight-{}", highlight.id));
        div()
            .id(id.clone())
            .group(id.clone())
            .relative()
            .px(px(10.))
            .py(px(8. + ROW_MARGIN))
            .flex()
            .gap(px(10.))
            .child(hover_light(id, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
            .child(div().relative().flex_none().w(px(2.)).rounded_full().bg(c.muted_strongest_foreground))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pb(px(2.))
                    .child(Excerpt::new(kept.excerpt.clone(), TextSize::Sm, LINES))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_stronger_foreground)
                            .child(self.author(highlight, cx))
                            .child(stamp(highlight.at)),
                    ),
            )
            .on_click(move |_, window, cx| show(window, cx))
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let Ok(menu) = this.read_with(cx, |view, _| view.menu(&held)) else { return };
                menu.show(event.position, window, cx);
            })
            .into_any_element()
    }

    /// Who highlighted it: the agent's logo, the bot's face or the account's picture.
    fn author(&self, highlight: &HighlightView, cx: &App) -> impl IntoElement + use<> {
        const SIZE: IconSize = IconSize::Sm;
        let icon = match (&highlight.bot, agent_of(highlight.avatar)) {
            (Some(bot), _) => bot_face(&bot.drawing, face_color(&bot.color, cx), SIZE.side()).into_any_element(),
            (None, Some(agent)) => agent_icon(agent, SIZE, cx),
            (None, None) => account_picture(self.store.read(cx), SIZE.side(), cx),
        };
        let id = SharedString::from(format!("highlight-author-{}", highlight.id));
        div().id(id).flex_none().child(icon).tooltip(tooltip(highlight.author.clone()))
    }

    fn menu(&self, highlight: &HighlightView) -> Menu {
        let text = highlight.text.clone();
        let remove = |store: &mut Store, highlight: &HighlightView, thread_id: &str| {
            store.remove_highlight(&highlight.id, &highlight.item_id, thread_id)
        };
        Menu::new()
            .symbol_item("Show in Chat", "message-square-text", self.act(highlight, Store::show_highlight_in_chat))
            .symbol_item("Reply", "reply", self.act(highlight, Store::reply_to_highlight))
            .symbol_item("Copy", "copy", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
            .separator()
            .symbol_item("Remove Highlight", "trash-2", self.act(highlight, remove))
    }
}

impl Render for HighlightsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kept = self.store.read(cx).thread_highlights.get(&self.thread_id);
        let keys = |kept: &ThreadHighlights| {
            let mut keys: Vec<String> = kept.highlights.iter().map(|highlight| highlight.view.id.clone()).collect();
            if keys.len() < kept.total {
                keys.push(LOADING.to_string());
            }
            keys
        };
        let kept = kept.map(|kept| (keys(kept), kept.total, kept.loaded, kept.error.clone()));
        // The thread was left since, and what the core sent of it went with it.
        if kept.is_none() && std::mem::take(&mut self.listed) {
            self.asked = 0;
        }
        self.listed |= kept.is_some();
        self.load(0, cx);
        let title = match &kept {
            Some((_, total, loaded, _)) if *loaded || *total > 0 => counted(*total, "highlight"),
            _ => "Highlights".to_string(),
        };
        let bar = RightPanelView::bar(bar_title(title, cx), cx);
        let Some((keys, total, loaded, error)) = kept else {
            return RightPanelView::surface(bar, RightPanelView::loading(cx));
        };
        if total == 0 || keys == [LOADING] {
            let said = match error {
                Some(error) => RightPanelView::message(error, true, cx),
                None if loaded && total == 0 => RightPanelView::message(EMPTY, false, cx),
                None => RightPanelView::loading(cx),
            };
            return RightPanelView::surface(bar, said);
        }
        relist(&self.list, &mut self.rows, keys);
        let rows = list(self.list.clone(), cx.processor(|this, index, _, cx| this.item(index, cx)));
        RightPanelView::surface(bar, rows.size_full().pb(px(END_ROOM)).into_any_element())
    }
}
