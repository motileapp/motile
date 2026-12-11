//! The settings' sections under a search for one of them. While something is typed, the groups
//! found take the sections' place, steered through with the arrow keys as the threads' search is.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::sidebar::{ROW_INSET, ROW_PADDING, SidebarFooter};
use crate::store::Store;
use crate::store::settings::{SettingsEntry, SettingsSection};
use crate::theme::{self, ControlSize, IconSize, Radius, TextSize, colors};
use crate::ui::{Highlight, InputField, InputVariant, edges, hover_state, icons, track_hover};

const ROW_HEIGHT: f32 = ControlSize::Regular.height();
/// The room between a row's symbol and its words, as in the threads' sidebar.
const ROW_GAP: f32 = 7.;
/// Where the sidebar's text starts: past the rows' inset and their padding.
const SIDEBAR_EDGE: f32 = ROW_INSET + ROW_PADDING;

pub struct SettingsSidebar {
    store: Entity<Store>,
    search: Entity<InputState>,
    footer: Entity<SidebarFooter>,
    scroll: ScrollHandle,
    /// The result the arrow keys are on, back on the first whenever the query changes.
    highlighted: usize,
    _subscriptions: Vec<Subscription>,
}

impl SettingsSidebar {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let keys = {
            let this = cx.entity().downgrade();
            let field = search.clone();
            cx.intercept_keystrokes(move |event, window, cx| {
                let keystroke = &event.keystroke;
                let step = match keystroke.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                if keystroke.modifiers.modified() || !field.read(cx).focus_handle(cx).is_focused(window) {
                    return;
                }
                let steered = this.update(cx, |this, cx| this.steer(step, cx)).unwrap_or(false);
                if steered {
                    cx.stop_propagation();
                }
            })
        };
        let subscriptions = vec![
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Change => this.highlighted = 0,
                    InputEvent::PressEnter { .. } => this.open_highlighted(cx),
                    _ => {}
                }
                cx.notify();
            }),
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.follow_focus_ask(window, cx);
                cx.notify();
            }),
            keys,
        ];
        let footer = cx.new(|cx| SidebarFooter::new(store.clone(), cx));
        let sidebar =
            Self { store, search, footer, scroll: ScrollHandle::new(), highlighted: 0, _subscriptions: subscriptions };
        sidebar.follow_focus_ask(window, cx);
        sidebar
    }

    /// Gives the search field the keys, with its text selected, once `settings.open` asks.
    fn follow_focus_ask(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.read(cx).settings.search_focus_asked {
            return;
        }
        // A frame later, once the settings that open have taken the keys they take.
        cx.on_next_frame(window, |this, window, cx| {
            let asked = this.store.update(cx, |store, _| std::mem::take(&mut store.settings.search_focus_asked));
            if !asked {
                return;
            }
            this.search.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
    }

    fn choose(&self, section: SettingsSection, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            let target = store.settings.target.clone();
            store.open_settings(section, target);
            cx.notify();
        });
    }

    /// What the search finds for what is typed now.
    fn found(&self, cx: &App) -> Vec<SettingsEntry> {
        let query = self.search.read(cx).value().to_string();
        SettingsEntry::matching(&query, &self.store.read(cx).shortcuts)
    }

    /// The arrow keys move the highlight through what the search found, round from either end.
    fn steer(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let count = self.found(cx).len();
        if count == 0 {
            return false;
        }
        self.highlighted = (self.highlighted as isize + step).rem_euclid(count as isize) as usize;
        self.scroll.scroll_to_item(self.highlighted);
        cx.notify();
        true
    }

    /// Return opens the highlighted result.
    fn open_highlighted(&self, cx: &mut App) {
        let Some(entry) = self.found(cx).into_iter().nth(self.highlighted) else { return };
        self.open_found(&entry, cx);
    }

    fn open_found(&self, entry: &SettingsEntry, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.open_settings_found(entry, cx);
            cx.notify();
        });
    }

    /// A row of the list: its light, and what it shows faded until it lights up.
    fn row(&self, id: ElementId, light: Highlight, content: Div, cx: &App) -> Stateful<Div> {
        let group = SharedString::from(format!("settings-row-{id:?}"));
        let light = light.radius(Radius::MD).inset(edges(1., ROW_INSET, 1., ROW_INSET));
        div()
            .id(id)
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .px(px(ROW_INSET))
            .py(px(1.))
            .child(light.render(group, cx))
            .child(light.faded(content.relative(), cx))
    }

    fn sections(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let selected = self.store.read(cx).settings.section;
        SettingsSection::ALL
            .into_iter()
            .enumerate()
            .map(|(index, section)| {
                let content = div()
                    .h(px(ROW_HEIGHT))
                    .px(px(ROW_PADDING))
                    .flex()
                    .items_center()
                    .gap(px(ROW_GAP))
                    .child(icons::symbol(section.symbol(), IconSize::Md))
                    .child(div().text_size(TextSize::Sm).child(section.title()));
                let id = ElementId::NamedInteger("settings-section".into(), index as u64);
                let hovered = hover_state(&id, window, cx);
                let light = Highlight::new().selected(selected == Some(section)).lit(*hovered.read(cx));
                self.row(id, light, content, cx)
                    .on_hover(track_hover(&hovered))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(section, cx)))
                    .into_any_element()
            })
            .collect()
    }

    fn results(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = colors(cx);
        let found = self.found(cx);
        if self.highlighted >= found.len() {
            self.highlighted = 0;
        }
        if found.is_empty() {
            return vec![
                div()
                    .px(px(SIDEBAR_EDGE))
                    .py(px(10.))
                    .text_size(TextSize::Sm)
                    .text_color(c.muted_stronger_foreground)
                    .child("No settings found")
                    .into_any_element(),
            ];
        }
        found
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let content = div()
                    .min_h(px(ROW_HEIGHT))
                    .px(px(ROW_PADDING))
                    .py(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(ROW_GAP))
                    .child(icons::symbol(entry.section.symbol(), IconSize::Md))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(TextSize::Sm)
                                    .font_weight(FontWeight::MEDIUM)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(entry.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(TextSize::Xs)
                                    .text_color(c.muted_stronger_foreground)
                                    .whitespace_nowrap()
                                    .child(entry.section.title()),
                            ),
                    );
                let id = ElementId::NamedInteger("settings-entry".into(), index as u64);
                let light = Highlight::new().hovered(index == self.highlighted);
                self.row(id, light, content, cx)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.highlighted != index {
                            this.highlighted = index;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_found(&entry, cx)))
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for SettingsSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.search.read(cx).value().is_empty();
        let rows = if searching { self.results(cx) } else { self.sections(window, cx) };
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(theme::TOP_BAR))
            .child(
                div()
                    .px(px(ROW_INSET))
                    .pt(px(2.))
                    .pb(px(6.))
                    .child(InputField::new(&self.search).icon("search").variant(InputVariant::Filled).clearable(true)),
            )
            .child(
                div()
                    .id("settings-sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(rows)
                    .child(div().flex_shrink_0().h(px(12.))),
            )
            .child(crate::ui::divider(cx))
            .child(self.footer.clone())
    }
}
