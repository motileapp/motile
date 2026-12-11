//! The composer's picker: the agents down its side, the models of each account of the one picked
//! under the account's name and the limits it has used, the chosen model's efforts and context
//! windows beside them, and under all of them the access, which opens a menu of its own. A search
//! goes through every agent's models, and finds each of its words in a model's name or its
//! account's, in any order.

use gpui_kit::component::input::{
    Enter, Escape, InputEvent, InputState, MoveDown, MoveEnd, MoveHome, MoveLeft, MoveRight, MoveUp,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::limits::{self, ContextFill};
use motile_core::model_search;
use motile_protocol::wire::{Access, Agent, AgentAccount, ModelContext, ModelInfo};

use super::{access_symbol, effort_label, effort_symbol};
use crate::models::{ACCESSES, AGENTS, ComposerPickerPart, ModelInfoExt, access_detail, access_label, agent_name};
use crate::store::{ComposerScope, Store};
use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::dropdown::{GAP, backdrop, over_content};
use crate::ui::dropdown_list::{self as list, PADDING};
use crate::ui::menu::Anchor;
use crate::ui::navigator::{NavKey, NavMode, NavOutcome, Navigator, nav_items};
use crate::ui::parts::{hidden_edges, with_edge_fades};
use crate::ui::{
    ActionButton, Chip, Highlight, KeyCaps, Segmented, divider_on, edges, even, icons, limit_pill, logos, tooltip,
};

const RAIL_WIDTH: f32 = 44.;
const LIST_WIDTH: f32 = 272.;
const SETTINGS_WIDTH: f32 = 200.;
const CHECK_GAP: f32 = 12.;
const HEIGHT: f32 = 348.;
const SHORTEST: f32 = 180.;
const HEADER_GAP: f32 = 6.;
/// The picker and the lines between its columns, as wide as its columns make it. The card's own
/// line lies inside the rail and the settings.
pub const WIDTH: f32 = RAIL_WIDTH + LIST_WIDTH + SETTINGS_WIDTH + 2.;
/// `PADDING` is also around the access button, alike above, below and beside it, its corner
/// concentric with the card's. The card's line takes part of the room under it.
const FOOTER_HEIGHT: f32 = ControlSize::Regular.height() + 2. * PADDING - list::LINE;
/// The search's symbol stands this much closer to the edge than the rows' symbols, which it looks aligned with.
const SEARCH_NUDGE: f32 = 2.;
const ACCESS_MENU_WIDTH: f32 = 288.;
/// The access menu's room above and below its parts, and at their sides.
const ACCESS_MENU_PADDING: (f32, f32) = (12., 14.);
/// How far the tabs reach past the words' edges, into the menu's padding.
const ACCESS_TABS_OUTSET: f32 = 4.;
/// Over the columns, just above the footer's button, as a menu opens above what opened it.
const ACCESS_MENU_LIFT: f32 = PADDING + ControlSize::Regular.height() + GAP;

struct Group {
    title: String,
    /// The account's name, where its agent has more than one.
    name: Option<String>,
    account: AgentAccount,
    windows: Vec<limits::Row>,
    /// The gateway's account whose limits `windows` are, for the Gateway account.
    next: Option<String>,
    rows: Vec<ModelRow>,
}

#[derive(Clone)]
struct ModelRow {
    account: AgentAccount,
    model: ModelInfo,
    index: usize,
}

/// The effort and context window rows of the column beside the models, in order.
#[derive(Clone, PartialEq)]
enum Setting {
    Effort(String),
    Context(ModelContext),
}

pub struct ComposerPicker {
    store: Entity<Store>,
    query: Entity<InputState>,
    /// The agent whose models are listed while nothing is searched.
    agent: Option<Agent>,
    part: ComposerPickerPart,
    column: ComposerPickerPart,
    /// The keys of the column that has them.
    nav: Navigator,
    /// The access the pointer is on in the access menu, which it names.
    shown_access: Option<Access>,
    access_open: bool,
    list: ScrollHandle,
    settings_scroll: ScrollHandle,
    /// The button it opens from, whose presses are the button's to close it.
    button: Anchor,
    /// The composer it opened from, whose thread it changes.
    scope: ComposerScope,
    _subscriptions: Vec<Subscription>,
}

impl ComposerPicker {
    pub fn new(
        store: Entity<Store>,
        button: Anchor,
        scope: ComposerScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                this.column = ComposerPickerPart::Model;
                let labels = this.labels(ComposerPickerPart::Model, cx);
                this.nav.highlight_first(&nav_items(&labels));
                cx.notify();
            }),
            cx.observe_in(&store, window, |this, _, window, cx| this.follow_store(window, cx)),
        ];
        let state = store.read(cx);
        let part = state.composer_picker.unwrap_or(ComposerPickerPart::Model);
        let agent = state.composer_model(&scope).map(|model| model.agent);
        let mut picker = Self {
            store,
            query,
            agent,
            part,
            column: part,
            nav: Navigator::default(),
            shown_access: None,
            access_open: false,
            list: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            button,
            scope,
            _subscriptions: subscriptions,
        };
        picker.follow_store(window, cx);
        picker.nav.set(picker.chosen_index(part, cx));
        picker.scroll_to_lit(cx);
        picker
    }

    /// Follows the keys that open it on another part, or its access menu, and takes the row ⌘1
    /// to ⌘9 asked for.
    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let (part, access_open, jump) = (store.composer_picker, store.composer_access_open, store.composer_picker_jump);
        let step = store.composer_picker_provider_step;
        if let Some(part) = part.filter(|part| *part != self.part) {
            self.part = part;
            self.column = part;
            self.nav.set(self.chosen_index(part, cx));
        }
        if access_open != self.access_open {
            self.access_open = access_open;
            self.shown_access = None;
            if access_open {
                self.column = ComposerPickerPart::Access;
                self.nav.set(self.chosen_index(ComposerPickerPart::Access, cx));
            }
        }
        if let Some(jump) = jump {
            self.store.update(cx, |store, _| store.composer_picker_jump = None);
            if let Some(row) = self.rows(cx).get(jump).cloned() {
                self.choose(&row, cx);
            }
        }
        if let Some(step) = step {
            self.store.update(cx, |store, _| store.composer_picker_provider_step = None);
            let agents = self.agents(cx);
            if !agents.is_empty() {
                let index = self.agent.and_then(|agent| agents.iter().position(|item| *item == agent));
                let next = index.map_or_else(
                    || if step > 0 { 0 } else { agents.len() - 1 },
                    |index| (index as isize + step).rem_euclid(agents.len() as isize) as usize,
                );
                self.open_access(false, cx);
                self.pick_agent(agents[next], window, cx);
            }
        }
        cx.notify();
    }

    fn words(&self, cx: &App) -> Vec<String> {
        model_search::words(&self.query.read(cx).value())
    }

    fn groups(&self, cx: &App) -> Vec<Group> {
        let store = self.store.read(cx);
        let words = self.words(cx);
        let limits = store.composer_server(&self.scope).map(|server| server.account_limits.clone()).unwrap_or_default();
        let next = store.composer_server(&self.scope).map(|server| server.next_accounts.clone()).unwrap_or_default();
        let mut index = 0;
        store
            .composer_choices(&self.scope)
            .into_iter()
            .filter(|(_, _, account, _)| !words.is_empty() || self.agent.is_none_or(|agent| account.agent == agent))
            .filter_map(|(title, name, account, models)| {
                let rows: Vec<ModelRow> = models
                    .into_iter()
                    .filter(|model| {
                        let texts = [
                            model.name.as_str(),
                            &self.short_name(model, cx),
                            &account.name,
                            agent_name(account.agent),
                        ];
                        model_search::matches(&words, &texts)
                    })
                    .map(|model| {
                        index += 1;
                        ModelRow { account: account.clone(), model, index: index - 1 }
                    })
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let windows = limits.get(&account.id).cloned().unwrap_or_default();
                let next = next.get(&account.id).cloned();
                Some(Group { title, name, account, windows, next, rows })
            })
            .collect()
    }

    fn rows(&self, cx: &App) -> Vec<ModelRow> {
        self.groups(cx).into_iter().flat_map(|group| group.rows).collect()
    }

    /// The agents with models here, Claude Code's first.
    fn agents(&self, cx: &App) -> Vec<Agent> {
        let choices = self.store.read(cx).composer_choices(&self.scope);
        AGENTS.into_iter().filter(|agent| choices.iter().any(|(_, _, account, _)| account.agent == *agent)).collect()
    }

    fn settings(&self, cx: &App) -> Vec<Setting> {
        let Some(model) = self.store.read(cx).composer_model(&self.scope) else { return Vec::new() };
        let efforts = model.effort_choices().into_iter().map(Setting::Effort);
        let contexts = model.contexts.iter().filter(|_| model.contexts.len() > 1).cloned().map(Setting::Context);
        efforts.chain(contexts).collect()
    }

    fn short_name(&self, model: &ModelInfo, cx: &App) -> String {
        let store = self.store.read(cx);
        store.composer_server(&self.scope).map_or(model.name.clone(), |server| server.short_name(model).to_string())
    }

    fn count(&self, column: ComposerPickerPart, cx: &App) -> usize {
        match column {
            ComposerPickerPart::Model => self.rows(cx).len(),
            ComposerPickerPart::Effort => self.settings(cx).len(),
            ComposerPickerPart::Access if self.access_open => ACCESSES.len(),
            ComposerPickerPart::Access => 1,
        }
    }

    fn chosen_index(&self, column: ComposerPickerPart, cx: &App) -> Option<usize> {
        let store = self.store.read(cx);
        match column {
            ComposerPickerPart::Model => {
                let (model, account) = (store.composer_model(&self.scope), store.composer_account(&self.scope));
                self.rows(cx).iter().position(|row| {
                    Some(&row.model.id) == model.as_ref().map(|model| &model.id)
                        && Some(&row.account.id) == account.as_ref().map(|account| &account.id)
                })
            }
            ComposerPickerPart::Effort => {
                let settings = self.settings(cx);
                let effort = Setting::Effort(store.composer_effort(&self.scope).unwrap_or_default());
                settings.iter().position(|setting| *setting == effort).or((!settings.is_empty()).then_some(0))
            }
            ComposerPickerPart::Access if self.access_open => {
                ACCESSES.iter().position(|access| *access == store.composer_access(&self.scope))
            }
            ComposerPickerPart::Access => Some(0),
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.composer_picker = None;
            store.composer_access_open = false;
            store.focus_composer(&self.scope);
            cx.notify();
        });
    }

    fn choose(&self, row: &ModelRow, cx: &mut Context<Self>) {
        self.store.update(cx, |store, _| store.set_model(&self.scope, &row.model, &row.account));
    }

    fn pick(&self, setting: &Setting, cx: &mut Context<Self>) {
        self.store.update(cx, |store, _| match setting {
            Setting::Effort(effort) => store.set_effort(&self.scope, effort),
            Setting::Context(context) => store.set_context(&self.scope, context),
        });
    }

    fn open_access(&mut self, open: bool, cx: &mut Context<Self>) {
        self.access_open = open;
        self.store.update(cx, |store, cx| {
            store.composer_access_open = open;
            cx.notify();
        });
        self.column = ComposerPickerPart::Access;
        self.nav.set(if open { self.chosen_index(ComposerPickerPart::Access, cx) } else { Some(0) });
        self.shown_access = None;
        cx.notify();
    }

    fn set_access(&mut self, access: Access, cx: &mut Context<Self>) {
        self.store.update(cx, |store, _| store.set_access(&self.scope, access));
        self.open_access(false, cx);
    }

    fn pick_agent(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.agent = Some(agent);
        self.query.update(cx, |query, cx| {
            query.set_value("", window, cx);
            query.focus(window, cx);
        });
        self.column = ComposerPickerPart::Model;
        let labels = self.labels(ComposerPickerPart::Model, cx);
        self.nav.highlight_first(&nav_items(&labels));
        self.scroll_to_lit(cx);
        cx.notify();
    }

    /// Keeps the model the arrow keys are on in sight.
    fn scroll_to_lit(&self, cx: &App) {
        let Some(lit) = self.nav.highlighted().filter(|_| self.column == ComposerPickerPart::Model) else { return };
        let mut child = 0;
        for (number, group) in self.groups(cx).iter().enumerate() {
            child += if number == 0 { 1 } else { 2 };
            if let Some(at) = group.rows.iter().position(|row| row.index == lit) {
                return self.list.scroll_to_item(child + at);
            }
            child += group.rows.len();
        }
    }

    /// The rows of a column as the keys see them.
    fn labels(&self, column: ComposerPickerPart, cx: &App) -> Vec<String> {
        match column {
            ComposerPickerPart::Model => self.rows(cx).iter().map(|row| self.short_name(&row.model, cx)).collect(),
            _ => (0..self.count(column, cx)).map(|_| String::new()).collect(),
        }
    }

    /// The arrows, Home and End move in the column that has the keys; the access menu is a row.
    fn step(&mut self, key: NavKey, cx: &mut Context<Self>) {
        if self.access_open {
            return;
        }
        let labels = self.labels(self.column, cx);
        if self.nav.key(&key, &nav_items(&labels), NavMode::Menu) != NavOutcome::Moved {
            return;
        }
        self.scroll_to_lit(cx);
        cx.notify();
    }

    /// Left and right go between the columns, while there is no search whose text they move in.
    /// Whether they did.
    fn move_column(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.access_open {
            let at = self.nav.highlighted().unwrap_or(0) as isize + by;
            let lit = at.clamp(0, ACCESSES.len() as isize - 1) as usize;
            self.nav.set(Some(lit));
            self.shown_access = Some(ACCESSES[lit]);
            cx.notify();
            return true;
        }
        if !self.query.read(cx).value().is_empty() {
            return false;
        }
        let columns: Vec<ComposerPickerPart> =
            [ComposerPickerPart::Model, ComposerPickerPart::Effort, ComposerPickerPart::Access]
                .into_iter()
                .filter(|column| self.count(*column, cx) > 0)
                .collect();
        let Some(at) = columns.iter().position(|column| *column == self.column) else { return true };
        let next = columns[(at as isize + by).clamp(0, columns.len() as isize - 1) as usize];
        if next != self.column {
            self.column = next;
            self.nav.set(self.chosen_index(next, cx).or(Some(0)));
            self.scroll_to_lit(cx);
            cx.notify();
        }
        true
    }

    fn pick_lit(&mut self, cx: &mut Context<Self>) {
        let Some(lit) = self.nav.highlighted() else { return };
        match self.column {
            ComposerPickerPart::Model => {
                let Some(row) = self.rows(cx).get(lit).cloned() else { return };
                self.choose(&row, cx);
            }
            ComposerPickerPart::Effort => {
                let Some(setting) = self.settings(cx).get(lit).cloned() else { return };
                self.pick(&setting, cx);
            }
            ComposerPickerPart::Access if !self.access_open => self.open_access(true, cx),
            ComposerPickerPart::Access => self.set_access(ACCESSES[lit.min(ACCESSES.len() - 1)], cx),
        }
    }

    /// A press around the picker closes its access menu when it is open, or else the picker.
    /// A press around the picker closes it, and the access menu with it.
    fn press_around(&mut self, cx: &mut Context<Self>) {
        if self.access_open {
            self.open_access(false, cx);
        }
        self.close(cx);
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.access_open {
            return self.open_access(false, cx);
        }
        self.close(cx);
    }

    /// How tall the columns are: as tall as they go, in the room over the button.
    fn columns_height(&self, window: &Window) -> f32 {
        let content = crate::window_frame::content_bounds(window);
        let room = f32::from(self.button.bounds().top() - content.top()) - 3. * GAP;
        (room - FOOTER_HEIGHT - 2.).clamp(SHORTEST, HEIGHT)
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.query.read(cx).value().is_empty();
        let side = RAIL_WIDTH - 2. * PADDING;
        let rail = list::padded(
            div(),
            edges(PADDING - 2., PADDING, PADDING - 2., PADDING),
            list::on_line(true, true, false, false),
        );
        rail.w(px(RAIL_WIDTH - list::LINE)).flex_shrink_0().flex().flex_col().children(self.agents(cx).into_iter().map(
            |agent| {
                let group = SharedString::from(format!("picker-agent-{agent:?}"));
                let selected = !searching && self.agent == Some(agent);
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .relative()
                    .w(px(side))
                    .h(px(side + 4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Highlight::new()
                            .radius(list::LIGHT_RADIUS)
                            .inset(edges(2., 0., 2., 0.))
                            .surface(Surface::Popover)
                            .selected(selected)
                            .render(group, cx),
                    )
                    .child(div().relative().flex().child(logos::agent_icon(agent, IconSize::Lg, cx)))
                    .tooltip(tooltip(agent_name(agent)))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick_agent(agent, window, cx)))
            },
        ))
    }

    fn search(&self, cx: &mut Context<Self>) -> impl IntoElement {
        list::search("picker-search", &self.query, list::on_line(true, false, false, false), cx)
            .pl(px(list::SEARCH_PADDING - SEARCH_NUDGE))
    }

    fn list(&self, groups: &[Group], cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let mut children: Vec<AnyElement> = Vec::new();
        for (number, group) in groups.iter().enumerate() {
            if number > 0 {
                children.push(section_divider(cx).into_any_element());
            }
            children.push(header(group, cx).into_any_element());
            for row in &group.rows {
                children.push(self.model_row(row, cx).into_any_element());
            }
        }
        if groups.is_empty() {
            children.push(
                div()
                    .h(px(list::ROW_HEIGHT))
                    .px(px(list::ROW_PADDING))
                    .flex()
                    .items_center()
                    .text_size(list::TEXT_SIZE)
                    .text_color(c.muted_foreground)
                    .child("No model matches")
                    .into_any_element(),
            );
        }
        let scroll = list::padded(div(), list::EDGES, list::on_line(false, false, false, false))
            .id("picker-models")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.list)
            .flex()
            .flex_col()
            .children(children);
        let column = div().relative().flex_1().min_h_0().flex().flex_col().child(scroll);
        with_edge_fades(column, hidden_edges(&self.list), c.popover)
    }

    fn model_row(&self, row: &ModelRow, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let chosen = store.composer_model(&self.scope).is_some_and(|model| model.id == row.model.id)
            && store.composer_account(&self.scope).is_some_and(|account| account.id == row.account.id);
        let context = store.shortcut_context(false, true);
        let key = (row.index < 9)
            .then(|| store.shortcuts.label_in(&format!("modelPicker.jump.{}", row.index + 1), &context))
            .flatten();
        let lit = self.column == ComposerPickerPart::Model && self.nav.is_highlighted(row.index);
        let group = SharedString::from(format!("picker-model-{}", row.index));
        let index = row.index;
        let chosen_row = row.clone();
        list::row(group.clone(), group.clone(), cx)
            .child(list::light(group, lit, cx))
            .child(div().relative().flex().child(logos::agent_icon(row.model.agent, list::SYMBOL, cx)))
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(self.short_name(&row.model, cx)),
            )
            .child(div().flex_1().min_w(px(8.)))
            .when_some(key, |row, key| {
                row.child(div().relative().text_color(c.muted_foreground).child(KeyCaps::new([key])))
            })
            .child(list::check(chosen))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.column = ComposerPickerPart::Model;
                    this.nav.set(Some(index));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&chosen_row, cx)))
    }

    fn settings_column(&self, settings: &[Setting], cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let model = self.store.read(cx).composer_model(&self.scope);
        let mut children: Vec<AnyElement> = Vec::new();
        for (index, setting) in settings.iter().enumerate() {
            if index == 0 && matches!(setting, Setting::Effort(_)) {
                let short = model.as_ref().map(|model| self.short_name(model, cx));
                children.push(section_title("Reasoning", short, cx).into_any_element());
            }
            let first_context = matches!(setting, Setting::Context(_))
                && (index == 0 || !matches!(settings[index - 1], Setting::Context(_)));
            if first_context {
                if index > 0 {
                    children.push(section_divider(cx).into_any_element());
                }
                children.push(section_title("Context window", None, cx).into_any_element());
            }
            children.push(self.setting_row(setting, index, model.as_ref(), cx).into_any_element());
        }
        if settings.is_empty() {
            let name = model.as_ref().map_or("This model".to_string(), |model| model.name.clone());
            children.push(
                div()
                    .p(px(8.))
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .child(format!("{name} has no settings to choose"))
                    .into_any_element(),
            );
        }
        let scroll = list::padded(div(), list::EDGES, list::on_line(true, false, false, true))
            .id("picker-settings")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.settings_scroll)
            .flex()
            .flex_col()
            .children(children);
        let column =
            div().relative().w(px(SETTINGS_WIDTH - list::LINE)).flex_shrink_0().flex().flex_col().child(scroll);
        with_edge_fades(column, hidden_edges(&self.settings_scroll), c.popover)
    }

    fn setting_row(
        &self,
        setting: &Setting,
        index: usize,
        model: Option<&ModelInfo>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let (title, symbol, default, chosen) = match setting {
            Setting::Effort(effort) => (
                effort_label(effort),
                Some(effort_symbol(effort)),
                model.and_then(|model| model.default_effort.as_ref()) == Some(effort),
                store.composer_effort(&self.scope).as_ref() == Some(effort),
            ),
            Setting::Context(context) => (
                context.label.clone(),
                None,
                context.default,
                store.composer_context(&self.scope).as_ref() == Some(context),
            ),
        };
        let lit = self.column == ComposerPickerPart::Effort && self.nav.is_highlighted(index);
        let group = SharedString::from(format!("picker-setting-{index}"));
        let picked = setting.clone();
        let label = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(list::GAP))
            .when_some(symbol, |label, symbol| {
                label.child(div().flex().child(icons::symbol(symbol, list::SYMBOL).text_color(c.muted_foreground)))
            })
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(title))
            .when(default, |label| label.child(div().flex_shrink_0().child(Chip::new("Default").muted(true))));
        list::row(group.clone(), group.clone(), cx)
            .gap(px(CHECK_GAP))
            .child(list::light(group, lit, cx))
            .child(label)
            .child(list::check(chosen))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.column = ComposerPickerPart::Effort;
                    this.nav.set(Some(index));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(&picked, cx)))
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let current = self.store.read(cx).composer_access(&self.scope);
        let open = self.access_open;
        let fill = self.store.read(cx).composer_context_fill(&self.scope);
        list::padded(div(), even(PADDING), list::on_line(false, true, true, true))
            .flex_shrink_0()
            .h(px(FOOTER_HEIGHT))
            .flex()
            .items_center()
            .child(context_fill(&fill, cx).pl(px(list::ROW_PADDING)))
            .child(div().flex_1())
            .child(
                ActionButton::new("picker-access", access_label(current))
                    .symbol(access_symbol(current))
                    .help(access_detail(current))
                    .ghost()
                    .selected(open || self.column == ComposerPickerPart::Access)
                    .opens(true)
                    .open(open)
                    .tint(Some(c.foreground))
                    .surface(Surface::Popover)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_access(!open, cx))),
            )
    }

    /// Over the rest of the picker while the access menu is open: a press on it closes the access
    /// menu only, as a menu open inside a menu does, and nothing under it is lit.
    fn access_catcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("picker-access-catcher")
            .absolute()
            .inset_0()
            .occlude()
            .cursor_default()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_access(false, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_access(false, cx);
                }),
            )
    }

    /// The access modes as one row of their symbols, the one under the pointer or the arrow keys
    /// named and told about under it.
    fn access_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let current = self.store.read(cx).composer_access(&self.scope);
        let shown = self.shown_access.unwrap_or(current);
        let selected = ACCESSES.iter().position(|access| *access == current).unwrap_or(0);
        let this = cx.entity().downgrade();
        let options =
            ACCESSES.iter().map(|access| (access_label(*access).into(), access_symbol(*access).into())).collect();
        let switcher = Segmented::symbols("picker-access-modes", options, selected)
            .fills(true)
            .compact(true)
            .lit(self.nav.highlighted().filter(|_| self.column == ComposerPickerPart::Access))
            .on_select({
                let this = this.clone();
                move |index, _, cx| {
                    let _ = this.update(cx, |this, cx| this.set_access(ACCESSES[index], cx));
                }
            })
            .on_hover(move |index, inside, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    let access = ACCESSES[index];
                    if inside {
                        this.shown_access = Some(access);
                    } else if this.shown_access == Some(access) {
                        this.shown_access = None;
                    }
                    cx.notify();
                });
            });
        crate::ui::dropdown_card(div(), cx)
            .id("picker-access-menu")
            .absolute()
            // Placed from inside the card's line, and padded inside its own.
            .right(px(PADDING - list::LINE))
            .bottom(px(ACCESS_MENU_LIFT - list::LINE))
            .w(px(ACCESS_MENU_WIDTH))
            .py(px(ACCESS_MENU_PADDING.0 - list::LINE))
            .px(px(ACCESS_MENU_PADDING.1 - list::LINE))
            .flex()
            .flex_col()
            .gap(px(8.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(ControlSize::Regular.text_size())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.muted_foreground)
                    .child("Access"),
            )
            .child(div().mx(px(-ACCESS_TABS_OUTSET)).child(switcher))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(TextSize::Sm).text_color(c.foreground).child(access_label(shown)))
                    .child(
                        div()
                            .text_size(TextSize::Xs)
                            .line_height(px(DETAIL_LINE))
                            .truncate()
                            .text_color(c.muted_foreground)
                            .child(access_detail(shown)),
                    ),
            )
    }
}

/// The line height of the access menu's description.
const DETAIL_LINE: f32 = 15.;

/// Between two sections, as far from the last row's words as from the next title's, which has
/// room of its own above it.
fn section_divider(cx: &App) -> Div {
    div().flex_shrink_0().px(px(list::ROW_PADDING)).pt(px(6.)).pb(px(2.)).child(divider_on(Surface::Popover, cx))
}

/// A section's title, and at its end the model it is about.
fn section_title(title: &'static str, model: Option<String>, cx: &App) -> Div {
    let c = colors(cx);
    let about = model.map(|model| {
        div()
            .min_w_0()
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .text_color(c.muted_stronger_foreground)
            .child(model)
            .into_any_element()
    });
    list::title(title, about, cx)
}

fn header(group: &Group, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .flex_shrink_0()
        .px(px(list::ROW_PADDING))
        .pt(px(8.))
        // The bars stand as far from a lit row as from the words above them.
        .pb(px(if group.windows.is_empty() { 4. } else { HEADER_GAP + title_descent(cx) - list::LIGHT_INSET }))
        .flex()
        .flex_col()
        .gap(px(HEADER_GAP))
        // "Claude Code", the gateway's symbol, then the account its bars are from, a step quieter.
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .text_size(ControlSize::Regular.text_size())
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .child(
                    crate::ui::proxied_as(
                        group.title.clone(),
                        crate::ui::GatewayMark::of(group.account.gateway, false),
                        ControlSize::Regular.text_size(),
                        ControlSize::Regular.symbol(),
                    )
                    .flex_none(),
                )
                .when_some(group.name.clone(), |title, name| {
                    title
                        .child(
                            div().flex_none().whitespace_nowrap().text_color(c.muted_stronger_foreground).child(" · "),
                        )
                        .child(crate::ui::middle_truncated(name))
                })
                .when_some(group.next.clone(), |title, next| {
                    title
                        .child(
                            div().flex_none().whitespace_nowrap().text_color(c.muted_strongest_foreground).child(" · "),
                        )
                        .child(crate::ui::middle_truncated(next).text_color(c.muted_stronger_foreground))
                }),
        )
        .when(!group.windows.is_empty(), |header| header.child(limit_pills(&group.account.id, &group.windows, cx)))
}

/// The room on the header's title line below its baseline, which makes the bars look further from
/// the title than `HEADER_GAP`.
fn title_descent(cx: &App) -> f32 {
    let system = cx.text_system();
    let font = crate::transcript::rows::font(crate::theme::UI_FONT, FontWeight::MEDIUM, false);
    let (id, size) = (system.resolve_font(&font), Pixels::from(ControlSize::Regular.text_size()));
    let (ascent, descent) = (f32::from(system.ascent(id, size)), f32::from(system.descent(id, size)).abs());
    let line = ControlSize::Regular.text_size().points() * crate::theme::LINE_HEIGHT;
    (line - ascent - descent) / 2. + descent
}

/// An account's windows as thin pills side by side, each filled as far as it was used.
fn limit_pills(account: &str, windows: &[limits::Row], cx: &App) -> Div {
    div().flex().gap(px(12.)).children(windows.iter().enumerate().map(|(index, window)| {
        let said = [
            Some(window.label.clone()),
            Some(format!("{} used", window.used)),
            window.resets_in.as_ref().map(|resets| format!("resets in {resets}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        limit_pill(window.used_percent, window.tone, cx)
            .id(SharedString::from(format!("pill-{account}-{index}")))
            .flex_1()
            .tooltip(tooltip(said))
    }))
}

/// How full the open thread's context is: its tokens, and under them how much of the window they
/// take as a bar, when the window is known.
/// "Context: 22.7K / 200K · 11%" over its bar, as an account's name over its limits.
fn context_fill(fill: &ContextFill, cx: &App) -> Div {
    let c = colors(cx);
    div()
        .flex_none()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(HEADER_GAP))
        .child(
            div()
                .flex()
                .whitespace_nowrap()
                .text_size(ControlSize::Regular.text_size())
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_foreground)
                .child("Context: ")
                .child(div().text_color(c.foreground).child(fill.tokens.clone()))
                .when_some(fill.window.clone(), |line, window| line.child(format!(" / {window}")))
                .when_some(fill.used.clone(), |line, used| {
                    line.child(div().text_color(c.muted_stronger_foreground).child(" · "))
                        .child(div().text_color(c.foreground).child(used))
                }),
        )
        .when_some(fill.used_percent, |lines, percent| {
            lines.child(limit_pill(percent, fill.tone, cx).w_full().mb(px(4.)))
        })
}

impl Render for ComposerPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let groups = self.groups(cx);
        let settings = self.settings(cx);
        let height = self.columns_height(window);
        let line = || div().w(px(1.)).flex_shrink_0().bg(c.border_popover);
        crate::ui::dropdown_card(div(), cx)
            .id("composer-picker")
            .relative()
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .occlude()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.step(NavKey::Up, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.step(NavKey::Down, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveHome, _, cx| {
                if this.query.read(cx).value().is_empty() {
                    cx.stop_propagation();
                    this.step(NavKey::Home, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveEnd, _, cx| {
                if this.query.read(cx).value().is_empty() {
                    cx.stop_propagation();
                    this.step(NavKey::End, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                if this.move_column(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                if this.move_column(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                cx.stop_propagation();
                this.pick_lit(cx);
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.escape(cx);
            }))
            .child(
                div()
                    // The card's top line takes the first of it.
                    .h(px(height - list::LINE))
                    .flex()
                    .child(self.rail(cx))
                    .child(line())
                    .child(
                        div()
                            .w(px(LIST_WIDTH))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .child(self.search(cx))
                            .child(divider_on(Surface::Popover, cx))
                            .child(self.list(&groups, cx)),
                    )
                    .child(line())
                    .child(self.settings_column(&settings, cx)),
            )
            .child(divider_on(Surface::Popover, cx))
            .child(self.footer(cx))
            .when(self.access_open, |picker| picker.child(self.access_catcher(cx)).child(self.access_menu(cx)))
    }
}

/// Lays the picker out over the button it opens from, its trailing edge on the button's, on a
/// backdrop that takes the presses around it.
pub fn placed(picker: Entity<ComposerPicker>, button: &Anchor, window: &Window) -> impl IntoElement {
    let bounds = button.bounds();
    let around = picker.clone();
    let layer =
        backdrop("composer-picker-layer", move |_, cx| around.update(cx, |picker, cx| picker.press_around(cx)), window)
            .child(
                anchored()
                    .anchor(gpui_kit::Anchor::BottomRight)
                    .position(point(bounds.right(), bounds.top() - px(GAP)))
                    .snap_to_window_with_margin(px(8.))
                    .child(picker),
            );
    over_content(layer, window)
}
