//! The model picker: the agents down its side, the models of each account of the one picked
//! under the account's name and the limits it has used, or under each provider's name for an agent
//! with several, the chosen model's efforts and context windows beside them, and under all of them
//! the access, which opens a menu of its own. A search goes through every agent's models, and finds
//! each of its words in a model's name, its provider's or its account's, in any order. It chooses
//! for a `PickerTarget`: the composer's thread, or a bot's settings.

use gpui_kit::component::input::{
    Enter, Escape, InputEvent, InputState, MoveDown, MoveEnd, MoveHome, MoveLeft, MoveRight, MoveUp,
};
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::limits::{self, ContextFill};
use motile_core::model_search;
use motile_protocol::wire::{Access, Agent, AgentAccount, ModelContext, ModelInfo};

use super::{access_symbol, effort_label, effort_symbol, settings_divider, settings_part_sized};
use crate::models::{
    ACCESSES, AGENTS, ComposerPickerPart, ModelInfoExt, Server, access_detail, access_label, agent_name,
};
use crate::store::shortcuts::ShortcutContext;
use crate::store::{ComposerScope, ModelChoices, Store};
use crate::theme::{ControlSize, IconSize, Layer, Surface, TextSize, colors};
use crate::ui::control::Look;
use crate::ui::dropdown::{GAP, backdrop, drop_from, over_content, room};
use crate::ui::dropdown_list::{self as list, PADDING};
use crate::ui::menu::Anchor;
use crate::ui::navigator::{NavKey, NavMode, NavOutcome, Navigator, nav_items};
use crate::ui::parts::{hidden_edges, hidden_list_edges, with_edge_fades};
use crate::ui::{
    ActionButton, Chip, GatewayMark, Highlight, KeyCaps, Segmented, Variant, divider_on, edges, icons, limit_pill,
    logos, tooltip,
};

const RAIL_WIDTH: f32 = 44.;
/// Between the lights of two agents, whose presses meet.
const RAIL_GAP: f32 = 4.;
const LIST_WIDTH: f32 = 300.;
const SETTINGS_WIDTH: f32 = 200.;
const CHECK_GAP: f32 = 12.;
const HEIGHT: f32 = 348.;
const SHORTEST: f32 = 180.;
const HEADER_GAP: f32 = 6.;
/// The picker and the lines between its columns, as wide as its columns make it. The card's own
/// line lies inside the rail and the settings.
pub const WIDTH: f32 = RAIL_WIDTH + LIST_WIDTH + SETTINGS_WIDTH + 2.;
/// The settings column's sides that lie on the card's line.
const SETTINGS_SIDES: Edges<bool> = list::on_line(true, false, false, true);
const ACCESS_HEIGHT: f32 = ControlSize::Regular.height() + 2.;
/// `PADDING` is also around the access button, alike above, below and beside it, its corner
/// concentric with the card's. The card's line takes part of the room under it.
const FOOTER_HEIGHT: f32 = ACCESS_HEIGHT + 2. * PADDING - list::LINE;
/// The search's symbol stands in the middle of the agents' column, over their logos.
const SEARCH_LEADING: f32 = (RAIL_WIDTH - list::SYMBOL.side()) / 2.;
const ACCESS_MENU_WIDTH: f32 = 288.;
/// The access menu's room above and below its parts, and at their sides.
const ACCESS_MENU_PADDING: (f32, f32) = (12., 14.);
/// How far the tabs reach past the words' edges, into the menu's padding.
const ACCESS_TABS_OUTSET: f32 = 4.;
/// Over the columns, just above the footer's button, as a menu opens above what opened it.
const ACCESS_MENU_LIFT: f32 = PADDING + ACCESS_HEIGHT + GAP;

/// What a model picker chooses for, and how it reads and changes it: the composer's thread or
/// draft, or a bot's settings.
pub trait PickerTarget {
    /// The server whose models it offers.
    fn server<'a>(&self, cx: &'a App) -> Option<&'a Server>;
    fn choices(&self, cx: &App) -> Vec<ModelChoices>;
    fn model(&self, cx: &App) -> Option<ModelInfo>;
    fn account(&self, cx: &App) -> Option<AgentAccount>;
    /// The effort it runs at, when its model offers a choice of them.
    fn effort(&self, cx: &App) -> Option<String>;
    fn access(&self, cx: &App) -> Access;
    fn set_model(&self, model: &ModelInfo, account: &AgentAccount, cx: &mut App);
    fn set_effort(&self, effort: &str, cx: &mut App);
    fn set_access(&self, access: Access, cx: &mut App);
    /// Closes the picker, and its access menu with it.
    fn close(&self, cx: &mut App);
    /// Whether it runs with a context window it chooses, where its model offers more than one.
    fn chooses_context(&self) -> bool {
        false
    }
    fn context(&self, _: &App) -> Option<ModelContext> {
        None
    }
    fn set_context(&self, _: &ModelContext, _: &mut App) {}
    /// How full its agent's context is, where it has one.
    fn context_fill(&self, _: &App) -> Option<ContextFill> {
        None
    }
    /// The composer it chooses for, whose picker the store opens, keys and closes.
    fn scope(&self) -> Option<&ComposerScope> {
        None
    }
}

/// The thread or draft of a composer, which the store changes.
pub struct ComposerTarget {
    pub store: Entity<Store>,
    pub scope: ComposerScope,
}

impl PickerTarget for ComposerTarget {
    fn server<'a>(&self, cx: &'a App) -> Option<&'a Server> {
        self.store.read(cx).composer_server(&self.scope)
    }

    fn choices(&self, cx: &App) -> Vec<ModelChoices> {
        self.store.read(cx).composer_choices(&self.scope)
    }

    fn model(&self, cx: &App) -> Option<ModelInfo> {
        self.store.read(cx).composer_model(&self.scope)
    }

    fn account(&self, cx: &App) -> Option<AgentAccount> {
        self.store.read(cx).composer_account(&self.scope)
    }

    fn effort(&self, cx: &App) -> Option<String> {
        self.store.read(cx).composer_effort(&self.scope)
    }

    fn access(&self, cx: &App) -> Access {
        self.store.read(cx).composer_access(&self.scope)
    }

    fn set_model(&self, model: &ModelInfo, account: &AgentAccount, cx: &mut App) {
        self.store.update(cx, |store, _| store.set_model(&self.scope, model, account));
    }

    fn set_effort(&self, effort: &str, cx: &mut App) {
        self.store.update(cx, |store, _| store.set_effort(&self.scope, effort));
    }

    fn set_access(&self, access: Access, cx: &mut App) {
        self.store.update(cx, |store, _| store.set_access(&self.scope, access));
    }

    fn close(&self, cx: &mut App) {
        self.store.update(cx, |store, cx| {
            store.composer_picker = None;
            store.composer_access_open = false;
            store.focus_composer(&self.scope);
            cx.notify();
        });
    }

    fn chooses_context(&self) -> bool {
        true
    }

    fn context(&self, cx: &App) -> Option<ModelContext> {
        self.store.read(cx).composer_context(&self.scope)
    }

    fn set_context(&self, context: &ModelContext, cx: &mut App) {
        self.store.update(cx, |store, _| store.set_context(&self.scope, context));
    }

    fn context_fill(&self, cx: &App) -> Option<ContextFill> {
        Some(self.store.read(cx).composer_context_fill(&self.scope))
    }

    fn scope(&self) -> Option<&ComposerScope> {
        Some(&self.scope)
    }
}

/// Where the picker opens against the button it opens from.
#[derive(Clone, Copy, PartialEq)]
pub enum Opens {
    /// Over it, its trailing edge on the button's, as from the composer.
    Above,
    /// Under it, or over it where there is more room, as a dropdown from a field, over the modals too.
    Dropdown,
}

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

/// A part of the list of models, which it lays out only while it is on screen.
enum Entry {
    Divider,
    Header(Group),
    Row(ModelRow),
    Empty,
}

impl Entry {
    /// What the part is and how it looks, which the list keeps its place by.
    fn key(&self) -> String {
        match self {
            Entry::Divider => "divider".into(),
            Entry::Header(group) => {
                format!("{}\n{}\n{}", group.account.id, group.title, group.windows.is_empty())
            }
            Entry::Row(row) => format!("{}\n{}", row.account.id, row.model.id),
            Entry::Empty => "empty".into(),
        }
    }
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

/// What opened or closed the access menu: its button keeps the light only where the keys did both.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Keys,
    Press,
}

pub struct ModelPicker {
    store: Entity<Store>,
    /// What it chooses for.
    target: Rc<dyn PickerTarget>,
    opens: Opens,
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
    access_opened: By,
    list: ListState,
    /// The agents with models here, Claude Code's first.
    agents: Vec<Agent>,
    /// The parts of the list for what is searched and picked, made again only when that or the store
    /// changes and not as the light moves, and their keys, which the list was told of.
    entries: Vec<Entry>,
    listed: Vec<String>,
    /// The ids of the model and the account chosen, as last drawn.
    chosen: Option<(String, String)>,
    /// The row to bring into sight when the list is next drawn.
    revealing: Option<usize>,
    settings_scroll: ScrollHandle,
    /// The button it opens from, whose presses are the button's to close it.
    button: Anchor,
    _subscriptions: Vec<Subscription>,
}

impl ModelPicker {
    pub fn new(
        store: Entity<Store>,
        button: Anchor,
        target: Rc<dyn PickerTarget>,
        opens: Opens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        query.update(cx, |query, cx| query.focus(window, cx));
        let mut subscriptions = vec![
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                this.column = ComposerPickerPart::Model;
                this.follow_entries(cx);
                let labels = this.labels(ComposerPickerPart::Model, cx);
                this.nav.highlight_first(&nav_items(&labels));
                this.list.scroll_to(ListOffset::default());
                cx.notify();
            }),
            cx.observe_in(&store, window, |this, _, window, cx| this.follow_store(window, cx)),
        ];
        if target.scope().is_none() {
            subscriptions.push(Self::take_keys(store.clone(), window, cx));
        }
        let part = match target.scope() {
            Some(_) => store.read(cx).composer_picker.unwrap_or(ComposerPickerPart::Model),
            None => ComposerPickerPart::Model,
        };
        let agent = target.model(cx).map(|model| model.agent);
        let mut picker = Self {
            store,
            target,
            opens,
            query,
            agent,
            part,
            column: part,
            nav: Navigator::default(),
            shown_access: None,
            access_open: false,
            access_opened: By::Press,
            list: ListState::new(0, ListAlignment::Top, px(list::ROW_HEIGHT * 4.)),
            agents: Vec::new(),
            entries: Vec::new(),
            listed: Vec::new(),
            chosen: None,
            revealing: None,
            settings_scroll: ScrollHandle::new(),
            button,
            _subscriptions: subscriptions,
        };
        picker.follow_store(window, cx);
        picker.nav.set(picker.chosen_index(part, cx));
        picker.scroll_to_lit();
        picker
    }

    /// Follows the keys that open the composer's picker on another part, or its access menu, and
    /// takes the row ⌘1 to ⌘9 asked for.
    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_entries(cx);
        if self.target.scope().is_none() {
            return cx.notify();
        }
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
            self.access_opened = By::Press;
            self.shown_access = None;
            if access_open {
                self.column = ComposerPickerPart::Access;
                self.nav.set(self.chosen_index(ComposerPickerPart::Access, cx));
            }
        }
        if let Some(jump) = jump {
            self.store.update(cx, |store, _| store.composer_picker_jump = None);
            self.jump(jump, cx);
        }
        if let Some(step) = step {
            self.store.update(cx, |store, _| store.composer_picker_provider_step = None);
            self.step_agent(step, window, cx);
        }
        cx.notify();
    }

    /// Chooses the row ⌘1 to ⌘9 asked for.
    fn jump(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows().nth(index).cloned() {
            self.choose(&row, cx);
        }
    }

    /// Lists the next agent's models, or the previous one's.
    fn step_agent(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.agents.clone();
        if agents.is_empty() {
            return;
        }
        let index = self.agent.and_then(|agent| agents.iter().position(|item| *item == agent));
        let next = index.map_or_else(
            || if step > 0 { 0 } else { agents.len() - 1 },
            |index| (index as isize + step).rem_euclid(agents.len() as isize) as usize,
        );
        self.open_access(false, cx);
        self.pick_agent(agents[next], window, cx);
    }

    /// The context its keys are looked up in: an open model picker's, with the keys in its search.
    fn shortcut_context(store: &Store) -> ShortcutContext {
        let mut context = store.shortcut_context(false, true);
        if !context.contains(&"modelPickerOpen") {
            context.push("modelPickerOpen");
        }
        context
    }

    /// Takes the model picker's keys in its window, for a picker the store doesn't open: one
    /// over a modal, whose keys the window's shortcuts leave alone.
    fn take_keys(store: Entity<Store>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        let (picker, home) = (cx.weak_entity(), window.window_handle());
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != home {
                return;
            }
            let Some(press) = crate::keyboard::press_of(&event.keystroke) else { return };
            let state = store.read(cx);
            let context = Self::shortcut_context(state);
            let Some(command) = state.shortcuts.command_for(&press, &context).map(String::from) else { return };
            let jump = command.strip_prefix("modelPicker.jump.").and_then(|place| place.parse::<usize>().ok());
            let step = match command.as_str() {
                "modelPicker.previousProvider" => Some(-1),
                "modelPicker.nextProvider" => Some(1),
                _ => None,
            };
            if jump.is_none_or(|place| !(1..=9).contains(&place)) && step.is_none() {
                return;
            }
            cx.stop_propagation();
            let _ = picker.update(cx, |picker, cx| match (jump, step) {
                (Some(place), _) => picker.jump(place - 1, cx),
                (_, Some(step)) => picker.step_agent(step, window, cx),
                _ => {}
            });
        })
    }

    fn words(&self, cx: &App) -> Vec<String> {
        model_search::words(&self.query.read(cx).value())
    }

    fn groups(&self, choices: Vec<ModelChoices>, cx: &App) -> Vec<Group> {
        let words = self.words(cx);
        let server = self.target.server(cx);
        let limits = server.map(|server| server.account_limits.clone()).unwrap_or_default();
        let next = server.map(|server| server.next_accounts.clone()).unwrap_or_default();
        let mut index = 0;
        choices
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
                            model.provider.as_deref().unwrap_or_default(),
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
                // An OpenCode account's are of OpenCode's own plan, not of its other providers.
                let provider = rows[0].model.provider.as_deref();
                let limited = provider.is_none_or(|provider| provider.starts_with(agent_name(account.agent)));
                let windows = limits.get(&account.id).filter(|_| limited).cloned().unwrap_or_default();
                let next = next.get(&account.id).cloned();
                Some(Group { title, name, account, windows, next, rows })
            })
            .collect()
    }

    /// The models listed, in order.
    fn rows(&self) -> impl Iterator<Item = &ModelRow> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Row(row) => Some(row),
            _ => None,
        })
    }

    fn settings(&self, cx: &App) -> Vec<Setting> {
        let Some(model) = self.target.model(cx) else { return Vec::new() };
        let efforts = model.effort_choices().into_iter().map(Setting::Effort);
        let chooses = self.target.chooses_context() && model.contexts.len() > 1;
        let contexts = model.contexts.iter().filter(|_| chooses).cloned().map(Setting::Context);
        efforts.chain(contexts).collect()
    }

    fn short_name(&self, model: &ModelInfo, cx: &App) -> String {
        self.target.server(cx).map_or(model.name.clone(), |server| server.short_name(model).to_string())
    }

    fn count(&self, column: ComposerPickerPart, cx: &App) -> usize {
        match column {
            ComposerPickerPart::Model => self.rows().count(),
            ComposerPickerPart::Effort => self.settings(cx).len(),
            ComposerPickerPart::Access if self.access_open => ACCESSES.len(),
            ComposerPickerPart::Access => 1,
        }
    }

    fn chosen_index(&self, column: ComposerPickerPart, cx: &App) -> Option<usize> {
        match column {
            ComposerPickerPart::Model => {
                let (model, account) = (self.target.model(cx), self.target.account(cx));
                self.rows().position(|row| {
                    Some(&row.model.id) == model.as_ref().map(|model| &model.id)
                        && Some(&row.account.id) == account.as_ref().map(|account| &account.id)
                })
            }
            ComposerPickerPart::Effort => {
                let settings = self.settings(cx);
                let effort = Setting::Effort(self.target.effort(cx).unwrap_or_default());
                settings.iter().position(|setting| *setting == effort).or((!settings.is_empty()).then_some(0))
            }
            ComposerPickerPart::Access if self.access_open => {
                ACCESSES.iter().position(|access| *access == self.target.access(cx))
            }
            ComposerPickerPart::Access => Some(0),
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.target.close(cx);
    }

    fn choose(&self, row: &ModelRow, cx: &mut Context<Self>) {
        self.target.set_model(&row.model, &row.account, cx);
        cx.notify();
    }

    fn pick(&self, setting: &Setting, cx: &mut Context<Self>) {
        match setting {
            Setting::Effort(effort) => self.target.set_effort(effort, cx),
            Setting::Context(context) => self.target.set_context(context, cx),
        }
        cx.notify();
    }

    /// Closed by a press, the menu leaves its button unlit, for the pointer to light.
    fn close_access(&mut self, by: By, cx: &mut Context<Self>) {
        self.open_access(false, cx);
        if by == By::Press || self.access_opened == By::Press {
            self.nav.set(None);
        }
    }

    fn open_access(&mut self, open: bool, cx: &mut Context<Self>) {
        self.access_open = open;
        if self.target.scope().is_some() {
            self.store.update(cx, |store, cx| {
                store.composer_access_open = open;
                cx.notify();
            });
        }
        self.column = ComposerPickerPart::Access;
        self.nav.set(if open { self.chosen_index(ComposerPickerPart::Access, cx) } else { Some(0) });
        self.shown_access = None;
        cx.notify();
    }

    fn press_access(&mut self, cx: &mut Context<Self>) {
        if self.access_open {
            return self.close_access(By::Press, cx);
        }
        self.access_opened = By::Press;
        self.open_access(true, cx);
    }

    fn set_access(&mut self, access: Access, by: By, cx: &mut Context<Self>) {
        self.target.set_access(access, cx);
        self.close_access(by, cx);
    }

    fn pick_agent(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.agent = Some(agent);
        self.query.update(cx, |query, cx| {
            query.set_value("", window, cx);
            query.focus(window, cx);
        });
        self.column = ComposerPickerPart::Model;
        self.follow_entries(cx);
        let labels = self.labels(ComposerPickerPart::Model, cx);
        self.nav.highlight_first(&nav_items(&labels));
        self.scroll_to_lit();
        cx.notify();
    }

    /// Keeps the model the arrow keys are on in sight.
    fn scroll_to_lit(&mut self) {
        self.revealing = self.nav.highlighted().filter(|_| self.column == ComposerPickerPart::Model);
    }

    /// Scrolls the list, `height` tall, no further than it takes to show the whole row.
    fn reveal(&self, row: usize, height: f32) {
        let at = self.entries.iter().position(|entry| matches!(entry, Entry::Row(listed) if listed.index == row));
        let Some(at) = at else { return };
        let top = self.list.logical_scroll_top();
        if at < top.item_ix || (at == top.item_ix && top.offset_in_item > px(0.)) {
            return self.list.scroll_to_item_at(at, px(list::EDGES.top));
        }
        let lowest = px(height - list::EDGES.bottom - list::ROW_HEIGHT);
        let top = self.list.viewport_bounds().top() - px(list::EDGES.top);
        let shown = self.list.bounds_for_item(at).map(|bounds| bounds.top() - top);
        if shown.is_none_or(|shown| shown > lowest) {
            self.list.scroll_to_item_at(at, lowest);
        }
    }

    /// The rows of a column as the keys see them.
    fn labels(&self, column: ComposerPickerPart, cx: &App) -> Vec<String> {
        match column {
            ComposerPickerPart::Model => self.rows().map(|row| self.short_name(&row.model, cx)).collect(),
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
        self.scroll_to_lit();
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
            self.scroll_to_lit();
            cx.notify();
        }
        true
    }

    fn pick_lit(&mut self, cx: &mut Context<Self>) {
        let Some(lit) = self.nav.highlighted() else { return };
        match self.column {
            ComposerPickerPart::Model => {
                let Some(row) = self.rows().nth(lit).cloned() else { return };
                self.choose(&row, cx);
            }
            ComposerPickerPart::Effort => {
                let Some(setting) = self.settings(cx).get(lit).cloned() else { return };
                self.pick(&setting, cx);
            }
            ComposerPickerPart::Access if !self.access_open => {
                self.access_opened = By::Keys;
                self.open_access(true, cx);
            }
            ComposerPickerPart::Access => self.set_access(ACCESSES[lit.min(ACCESSES.len() - 1)], By::Keys, cx),
        }
    }

    /// A press around the picker closes it, and the access menu with it.
    fn press_around(&mut self, cx: &mut Context<Self>) {
        if self.access_open {
            self.close_access(By::Press, cx);
        }
        self.close(cx);
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.access_open {
            return self.close_access(By::Keys, cx);
        }
        self.close(cx);
    }

    /// How tall the columns are: as tall as they go, in the room over the button, or on the side
    /// of it a dropdown takes.
    fn columns_height(&self, window: &Window) -> f32 {
        let room = match self.opens {
            Opens::Above => {
                let content = crate::window_frame::content_bounds(window);
                f32::from(self.button.bounds().top() - content.top()) - 3. * GAP
            }
            Opens::Dropdown => f32::from(room(self.button.bounds(), window)),
        };
        (room - FOOTER_HEIGHT - 2.).clamp(SHORTEST, HEIGHT)
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.query.read(cx).value().is_empty();
        let side = RAIL_WIDTH - 2. * PADDING;
        let first = self.agents.first().copied();
        div().w(px(RAIL_WIDTH - list::LINE)).flex_shrink_0().flex().flex_col().children(
            self.agents.iter().copied().map(|agent| {
                let top = if first == Some(agent) { PADDING } else { RAIL_GAP / 2. };
                let inset = edges(top, PADDING - list::LINE, RAIL_GAP / 2., PADDING);
                let group = SharedString::from(format!("picker-agent-{agent:?}"));
                let selected = !searching && self.agent == Some(agent);
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .relative()
                    .h(px(side + inset.top + inset.bottom))
                    .pt(px(inset.top))
                    .pb(px(inset.bottom))
                    .pl(px(inset.left))
                    .pr(px(inset.right))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Highlight::new()
                            .radius(list::LIGHT_RADIUS)
                            .inset(inset)
                            .surface(Surface::Popover)
                            .selected(selected)
                            .render(group, cx),
                    )
                    .child(div().relative().flex().child(logos::agent_icon(agent, IconSize::Lg, cx)))
                    .tooltip(tooltip(agent_name(agent)))
                    .on_click(cx.listener(move |this, _, window, cx| this.pick_agent(agent, window, cx)))
            }),
        )
    }

    fn search(&self, cx: &mut Context<Self>) -> impl IntoElement {
        list::search("picker-search", &self.query, list::on_line(true, true, false, false), cx)
            .pl(px(SEARCH_LEADING - list::LINE))
    }

    /// Takes in what the list shows now, and what of it is new.
    fn follow_entries(&mut self, cx: &App) {
        let choices = self.target.choices(cx);
        self.agents = AGENTS
            .into_iter()
            .filter(|agent| choices.iter().any(|(_, _, account, _)| account.agent == *agent))
            .collect();
        self.entries = entries(self.groups(choices, cx));
        let keys = self.entries.iter().map(Entry::key).collect();
        crate::ui::relist(&self.list, &mut self.listed, keys);
    }

    /// Takes in which model is chosen, and brings the row the keys are on into sight.
    fn follow_chosen(&mut self, height: f32, cx: &App) {
        self.chosen = self.target.model(cx).zip(self.target.account(cx)).map(|(model, account)| (model.id, account.id));
        if let Some(row) = self.revealing.take() {
            self.reveal(row, height);
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = list(self.list.clone(), cx.processor(|this, index, _, cx| this.entry(index, cx)))
            .flex_1()
            .min_h_0()
            .pt(px(list::EDGES.top))
            .pb(px(list::EDGES.bottom));
        let column = div().relative().flex_1().min_w_0().min_h_0().flex().flex_col().child(entries);
        with_edge_fades(column, hidden_list_edges(&self.list), colors(cx).popover)
    }

    fn entry(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let part = div().w_full().flex().flex_col();
        let part = match self.entries.get(index) {
            None => part,
            Some(Entry::Divider) => part.child(section_divider(Edges::default(), cx)),
            Some(Entry::Header(group)) => part.child(header(group, cx)),
            Some(Entry::Row(row)) => part.child(self.model_row(row, cx)),
            Some(Entry::Empty) => part.child(
                div()
                    .h(px(list::ROW_HEIGHT))
                    .px(px(list::ROW_PADDING))
                    .flex()
                    .items_center()
                    .text_size(list::TEXT_SIZE)
                    .text_color(colors(cx).muted_foreground)
                    .child("No model matches"),
            ),
        };
        part.into_any_element()
    }

    fn model_row(&self, row: &ModelRow, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let chosen =
            self.chosen.as_ref().is_some_and(|(model, account)| *model == row.model.id && *account == row.account.id);
        let context = Self::shortcut_context(store);
        let key = (row.index < 9)
            .then(|| store.shortcuts.label_in(&format!("modelPicker.jump.{}", row.index + 1), &context))
            .flatten();
        let lit = self.column == ComposerPickerPart::Model && self.nav.is_highlighted(row.index);
        let group = SharedString::from(format!("picker-model-{}", row.index));
        let index = row.index;
        let chosen_row = row.clone();
        list::row(group.clone(), group.clone(), Edges::default(), cx)
            .child(list::light(group, lit, Edges::default(), cx))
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
                } else if this.column == ComposerPickerPart::Model {
                    this.nav.leave(index);
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&chosen_row, cx)))
    }

    fn settings_column(&self, settings: &[Setting], cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let model = self.target.model(cx);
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
                    children.push(section_divider(SETTINGS_SIDES, cx).into_any_element());
                }
                children.push(section_title("Context Window", None, cx).into_any_element());
            }
            children.push(self.setting_row(setting, index, model.as_ref(), cx).into_any_element());
        }
        if settings.is_empty() {
            let name = model.as_ref().map_or("This model".to_string(), |model| model.name.clone());
            children.push(
                list::row_padded(div(), SETTINGS_SIDES)
                    .py(px(8.))
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .child(format!("{name} has no settings to choose"))
                    .into_any_element(),
            );
        }
        let scroll = list::padded(div(), list::EDGES, SETTINGS_SIDES)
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
        let (title, symbol, default, chosen) = match setting {
            Setting::Effort(effort) => (
                effort_label(effort),
                Some(effort_symbol(effort)),
                model.and_then(|model| model.default_effort.as_ref()) == Some(effort),
                self.target.effort(cx).as_ref() == Some(effort),
            ),
            Setting::Context(context) => {
                (context.label.clone(), None, context.default, self.target.context(cx).as_ref() == Some(context))
            }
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
        list::row(group.clone(), group.clone(), SETTINGS_SIDES, cx)
            .gap(px(CHECK_GAP))
            .child(list::light(group, lit, SETTINGS_SIDES, cx))
            .child(label)
            .child(list::check(chosen))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.column = ComposerPickerPart::Effort;
                    this.nav.set(Some(index));
                } else if this.column == ComposerPickerPart::Effort {
                    this.nav.leave(index);
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(&picked, cx)))
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let current = self.target.access(cx);
        let open = self.access_open;
        let lit = self.column == ComposerPickerPart::Access && self.nav.is_highlighted(0);
        let fill = self.target.context_fill(cx);
        div()
            .flex_shrink_0()
            .h(px(FOOTER_HEIGHT))
            .flex()
            .items_center()
            .when_some(fill, |footer, fill| {
                footer.child(context_fill(&fill, cx).pl(px(list::ROW_PADDING - list::LINE)))
            })
            .child(div().flex_1())
            .child(
                div()
                    .id("picker-access-hover")
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered && !this.access_open && this.column == ComposerPickerPart::Access {
                            this.nav.leave(0);
                            cx.notify();
                        }
                    }))
                    .child(
                        ActionButton::new("picker-access", access_label(current))
                            .symbol(access_symbol(current))
                            .help(access_detail(current))
                            .ghost()
                            .height(ACCESS_HEIGHT)
                            .selected(open || lit)
                            .opens(true)
                            .open(open)
                            .tint(Some(c.foreground))
                            .surface(Surface::Popover)
                            // Its presses reach the card's edges and the line over it.
                            .margin(edges(PADDING, PADDING, PADDING - list::LINE, PADDING - list::LINE))
                            .on_click(cx.listener(move |this, _, _, cx| this.press_access(cx))),
                    ),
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
                    this.close_access(By::Press, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_access(By::Press, cx);
                }),
            )
    }

    /// The access modes as one row of their symbols, the one under the pointer or the arrow keys
    /// named and told about under it.
    fn access_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let current = self.target.access(cx);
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
                    let _ = this.update(cx, |this, cx| this.set_access(ACCESSES[index], By::Press, cx));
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

/// The parts of the list of models: each section under its header, with a line between two.
fn entries(groups: Vec<Group>) -> Vec<Entry> {
    if groups.is_empty() {
        return vec![Entry::Empty];
    }
    let mut entries = Vec::new();
    for mut group in groups {
        if !entries.is_empty() {
            entries.push(Entry::Divider);
        }
        let rows = std::mem::take(&mut group.rows);
        entries.push(Entry::Header(group));
        entries.extend(rows.into_iter().map(Entry::Row));
    }
    entries
}

/// The line height of the access menu's description.
const DETAIL_LINE: f32 = 15.;

/// Between two sections, as far from the last row's words as from the next title's, which has
/// room of its own above it.
fn section_divider(on_line: Edges<bool>, cx: &App) -> Div {
    list::row_padded(div(), on_line).flex_shrink_0().pt(px(6.)).pb(px(2.)).child(divider_on(Surface::Popover, cx))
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
    list::title(title, about, SETTINGS_SIDES, cx)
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

impl Render for ModelPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A modal under a dropdown takes the keys back until it finds the search in its tree.
        if self.opens == Opens::Dropdown && !self.query.read(cx).focus_handle(cx).is_focused(window) {
            self.query.update(cx, |query, cx| query.focus(window, cx));
        }
        let c = colors(cx);
        let settings = self.settings(cx);
        let height = self.columns_height(window);
        // The columns less the search and the line under it.
        self.follow_chosen(height - list::SEARCH_HEIGHT - list::LINE, cx);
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
                    // The search goes through every agent's models, so it stands over the agents too.
                    .child(
                        div()
                            .w(px(RAIL_WIDTH - list::LINE + 1. + LIST_WIDTH))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .child(self.search(cx))
                            .child(divider_on(Surface::Popover, cx))
                            .child(
                                div().flex_1().min_h_0().flex().child(self.rail(cx)).child(line()).child(self.list(cx)),
                            ),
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
pub fn placed(picker: Entity<ModelPicker>, button: &Anchor, window: &Window) -> impl IntoElement {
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

/// Lays the picker out as a dropdown from the field it opens from, over the modals too, on a
/// backdrop that takes the presses around it. A `trailing` one lines up with the field's trailing
/// edge, as where the field stands at the end of a settings row.
pub fn dropped(picker: Entity<ModelPicker>, field: &Anchor, trailing: bool, window: &Window) -> impl IntoElement {
    let around = picker.clone();
    let layer =
        backdrop("model-picker-layer", move |_, cx| around.update(cx, |picker, cx| picker.press_around(cx)), window)
            .child(drop_from(field.bounds(), trailing, window).child(picker));
    deferred(anchored().position(crate::window_frame::content_origin(window)).child(layer))
        .with_priority(crate::ui::menu::PRIORITY)
}

/// The field a model picker opens from in a form, showing what the composer's settings button
/// does: the agent's logo with the model's name, the effort, and the access.
pub fn field(
    id: impl Into<SharedString>,
    target: &dyn PickerTarget,
    size: ControlSize,
    open: bool,
    anchor: &Anchor,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    field_on(id, target, size, Surface::Background, Variant::Secondary, open, anchor, on_click, cx)
}

/// A `field` on the given surface, like a settings card, filled as a form's other fields are or
/// `Outline` in a settings row.
#[allow(clippy::too_many_arguments)]
pub fn field_on(
    id: impl Into<SharedString>,
    target: &dyn PickerTarget,
    size: ControlSize,
    surface: Surface,
    variant: Variant,
    open: bool,
    anchor: &Anchor,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let c = colors(cx);
    let mut look = Look::new(variant, size);
    look.selected = open;
    look.surface = surface;
    let symbol = size.symbol();
    let (model, server) = (target.model(cx), target.server(cx));
    let account = target.account(cx).map(|account| account.id);
    let account = account.as_deref();
    let title = match (&model, server) {
        (Some(model), Some(server)) => server.label(model, account),
        (Some(model), None) => model.name.clone(),
        (None, _) => "No agent".to_string(),
    };
    let gateway = match (&model, server) {
        (Some(model), Some(server)) => {
            GatewayMark::of(server.runs_through_gateway(account, model.agent), server.runs_pinned(account, model.agent))
        }
        _ => GatewayMark::Hidden,
    };
    let logo = model.as_ref().map(|model| logos::agent_icon(model.agent, symbol, cx));
    let mark = |name: &'static str| Some(icons::symbol(name, symbol).into_any_element());
    let divider = || settings_divider(surface.layer(Layer::ControlLitOnSelected, c));
    let (effort, access) = (target.effort(cx), target.access(cx));
    let lit = look.fill(true, c);
    let id = id.into();
    div()
        .id(id)
        .relative()
        .w_full()
        .min_w_0()
        .h(px(size.height()))
        .px(px(size.padding()))
        .flex()
        .items_center()
        .overflow_hidden()
        .rounded(px(look.radius()))
        .bg(look.fill(false, c))
        .when_some(look.border(c), |field, border| field.border_1().border_color(border))
        .hover(move |field| field.bg(lit))
        .active(move |field| field.bg(lit))
        .text_color(look.foreground(false, c))
        .cursor_default()
        .child(anchor.track())
        .child(settings_part_sized(size, logo, Some(title), gateway, c))
        .when_some(effort, |field, effort| {
            field.child(divider()).child(settings_part_sized(
                size,
                mark(effort_symbol(&effort)),
                Some(effort_label(&effort)),
                GatewayMark::Hidden,
                c,
            ))
        })
        .child(divider())
        .child(settings_part_sized(
            size,
            mark(access_symbol(access)),
            Some(access_label(access).to_string()),
            GatewayMark::Hidden,
            c,
        ))
        .child(div().flex_1().min_w(px(size.gap())))
        .child(div().flex().flex_shrink_0().mr(px(-size.chevron_outset())).child(
            icons::trimmed_chevron(size.chevron()).text_color(look.chevron_color(false, false, c)).rotate(if open {
                180.
            } else {
                0.
            }),
        ))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx)
        })
}
