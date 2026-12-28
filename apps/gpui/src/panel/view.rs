//! The panel beside the thread: its tabs in the window's top bar, and under them what the open
//! tab shows of the folder the thread works in.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::render::agents::{AgentState, AgentView};
use motile_protocol::wire::{DiffScope, Side, ToolStatus};

use super::actions::{ActionRunView, ActionsListView};
use super::code_view::{CodeActions, CodeSnapshot, CodeView, counts_text};
use super::state::{
    CodeDocument, CodeMarks, CodeMedia, FileContent, FileNode, Loaded, PanelDetail, PanelTab, PanelTarget, REMOVED,
    file_symbol,
};
use crate::media::zoom::ZoomableImage;
use crate::models::{AgentViewExt, duration, elapsed};
use crate::panel::highlights::{self, HighlightsView};
use crate::panel::line_comment::{self, LineCommentSheet};
use crate::panel::linear::LinearView;
use crate::panel::media::{self, MediaView};
use crate::panel::pull_request::PullRequestView;
use crate::panel::pull_request_list::PullRequestListView;
use crate::panel::ricrac::RicracView;
use crate::panel::side_chat::SideChatView;
use crate::panel::terminal::TerminalView;
use crate::screen::picture::ScreenPicture;
use crate::store::screen::ScreenPlace;
use crate::store::{ComposerScope, Store};
use crate::theme::{self, Colors, ControlSize, IconSize, Layer, Radius, Surface, TextSize, colors};
use crate::thread::find_bar::FindHelp;
use crate::transcript::kit::dashed_outline;
use crate::ui::agent_avatar::{AgentAvatar, state_color};
use crate::ui::menu::Menu;
use crate::ui::reorder::Handlers;
use crate::ui::{
    ActionButton, ActionMenu, Chip, GatewayMark, Highlight, KeyCaps, Reorder, Spinner, TOOLBAR_WIDTH, TakesPress,
    Variant, beside, edges, icons,
};

/// How far the tabs keep from the strip's ends, as far as from the top bar's top and bottom.
const TAB_EDGE: f32 = (theme::TOP_BAR - ControlSize::Regular.height()) / 2.;
/// The room on each side of a tab that looks empty but is the tab's, so no click falls between
/// tabs.
const TAB_MARGIN: f32 = 1.;
/// About as wide as a chat's tab with its title, below which its tabs show only their symbols.
const CHAT_TAB_WIDTH: f32 = 100.;
/// The line under a chat's tab that is open.
const CHAT_UNDERLINE: f32 = 2.;
pub(super) const BAR_HEIGHT: f32 = 40.;
/// How far a button at either end of a bar is from the side: as far as from the top and bottom.
pub(super) const BAR_BUTTON_INSET: f32 = (BAR_HEIGHT - ControlSize::Regular.height()) / 2.;
/// How far a bar's words are from its side.
pub(super) const BAR_TEXT_INSET: f32 = 14.;
/// What the panel's elements are within, so that the window knows the keyboard is in the panel.
const KEY_CONTEXT: &str = "RightPanel";
const LAUNCHER_TOP: f32 = 20.;
/// The space between two launcher rows' lights, which is the rows' own, so that it takes a click.
const LAUNCHER_GAP: f32 = 2.;
/// The room between what a bar holds. Buttons side by side share it, so that it only looks empty.
pub(super) const BAR_GAP: f32 = 2.;

/// What makes a tab ask its server again: another folder or scope, a turn that ended there, or
/// the button that asks.
#[derive(Clone, PartialEq, Debug)]
struct Trigger {
    target: PanelTarget,
    scope: Option<DiffScope>,
    path: Option<String>,
    version: u64,
    asked: u64,
}

/// A tab of a thread or a draft, by what its tabs are kept under.
type TabOf = (String, PanelTab);

/// The button that leaves a chat's file or change for the tab it is shown in, and the group
/// chat's member whose home folder it is in.
struct PanelBack {
    help: String,
    owner: Option<String>,
}

impl PanelBack {
    fn new(home: &PanelTab, owner: Option<String>) -> Self {
        Self { help: format!("Back to the {}", home.title().to_lowercase()), owner }
    }

    fn button(&self, store: &Entity<Store>) -> ActionButton {
        ActionButton::icon("panel-back", "arrow-left", self.help.clone())
            .on_click(act(store, |store, _| store.show_files()))
    }
}

pub struct RightPanelView {
    store: Entity<Store>,
    /// The view of the open pull request, Linear or Ricrac tab, which starts afresh when another
    /// tab or another thread's is shown, as the Mac's does.
    pull_request: Option<(TabOf, Entity<PullRequestView>)>,
    pull_request_list: Option<Entity<PullRequestListView>>,
    actions_list: Option<Entity<ActionsListView>>,
    action_run: Option<(TabOf, Entity<ActionRunView>)>,
    linear: Option<(TabOf, Entity<LinearView>)>,
    ricrac: Option<(TabOf, Entity<RicracView>)>,
    /// The media tab's grid, by the thread it shows.
    media: Option<(String, Entity<MediaView>)>,
    highlights: Option<(String, Entity<HighlightsView>)>,
    /// The side chat tab that shows.
    side_chat: Option<Entity<SideChatView>>,
    /// The screen tab's picture, while it shows.
    screen: Option<Entity<ScreenPicture>>,
    /// Each bot's memory tab as it was left, by the bot.
    memories: HashMap<String, Entity<super::bot::MemoryView>>,
    /// The bot whose memory tab showed when last looked.
    memory_shown: Option<String>,
    /// The terminal tab that shows.
    terminal: Option<Entity<TerminalView>>,
    line_comment: Option<Entity<LineCommentSheet>>,
    /// Where the tabs start from the panel's left edge in place of the strip's own margin: past
    /// the window's buttons when the panel reaches them.
    pub tab_inset: Option<f32>,
    /// What the window's buttons take of the top bar's end, where the app draws them.
    pub trailing_room: f32,
    /// How wide the panel is.
    pub width: f32,
    /// A chat's tabs show only their symbols, as their titles wouldn't fit.
    symbols_only: bool,
    diff: Entity<CodeView>,
    /// The views of the tabs that show one file, by tab.
    files: HashMap<PanelTab, Entity<CodeView>>,
    /// The images and the videos of the tabs that show such a file, by tab, with the file.
    zooms: HashMap<PanelTab, (std::path::PathBuf, Entity<ZoomableImage>)>,
    #[cfg(target_os = "macos")]
    players: HashMap<PanelTab, (std::path::PathBuf, Entity<crate::media::video::VideoPlayer>)>,
    /// The videos the tabs handed to the system's player, by tab.
    #[cfg(not(target_os = "macos"))]
    played_elsewhere: HashMap<PanelTab, std::path::PathBuf>,
    asked: u64,
    /// What each tab last asked its server with, by tab.
    triggers: HashMap<String, Trigger>,
    strip: ScrollHandle,
    /// The tab the strip was last scrolled to.
    scrolled_to: Option<String>,
    hovered_tab: Option<String>,
    /// The tabs and a blank tab's rows, which move when held or pulled.
    tab_order: Reorder<PanelTab>,
    launcher_order: Reorder<(PanelTab, bool)>,
    /// The launcher's keyboard, which a row's letter opens the row with, and the store's count it
    /// was last given at.
    launcher_focus: FocusHandle,
    launcher_focused: u64,
    /// The file tab whose path was just copied.
    copied: Option<PanelTab>,
    /// The change tab whose one file is closed, until another tab is shown.
    change_closed: Option<PanelTab>,
    /// The marks of the pull request's diff, and what they were worked out from.
    marks: Option<(MarksMadeOf, CodeMarks)>,
    agents: ListState,
    listed_agents: Vec<String>,
    /// The rows the agents list has, by `AgentEntry::id`.
    agent_rows: Vec<String>,
    /// The thread whose agents the list has, by the key of its tabs, and whether its scroll was restored.
    agents_of: Option<String>,
    agents_restored: bool,
    /// The row each thread's agents tab was scrolled to, and how far into it, by the key of its tabs.
    agents_top: HashMap<String, (String, Pixels)>,
    /// Whether the agents that ended are shown, once the user has said. Until then they are
    /// while none works.
    shows_ended: Option<bool>,
    /// The agent row under the pointer, which offers to stop its agent.
    hovered_agent: Option<String>,
    _ticks: Task<()>,
}

/// What a pull request diff's marks are worked out from: the document, the read of the page, and
/// the comments waiting for a review.
#[derive(PartialEq)]
struct MarksMadeOf {
    document: usize,
    reads: u64,
    pending: Vec<u64>,
}

/// The tabs move to where they are held or pulled, a bot's for every bot; one let go where it was
/// pressed is shown.
const TAB_ORDER: Handlers<RightPanelView, PanelTab> = Handlers {
    reorder: |this| &mut this.tab_order,
    moved: |this, tab, index, cx| {
        this.store.update(cx, |store, cx| {
            if store.chat_open() {
                store.move_bot_tab(&tab, index);
            } else {
                store.move_tab(&tab, index);
            }
            cx.notify();
        })
    },
    clicked: Some(|this, tab, cx| {
        this.store.update(cx, |store, cx| {
            store.activate_tab(tab);
            cx.notify();
        })
    }),
};

/// A blank tab's rows, and whether each can be opened, move to where they are held or pulled; one
/// let go where it was pressed is opened.
const LAUNCHER_ORDER: Handlers<RightPanelView, (PanelTab, bool)> = Handlers {
    reorder: |this| &mut this.launcher_order,
    moved: |this, (tab, _), index, cx| {
        this.store.update(cx, |store, cx| {
            store.move_launcher_row(&tab, index);
            cx.notify();
        })
    },
    clicked: Some(|this, (tab, enabled), cx| {
        if !enabled {
            return;
        }
        this.store.update(cx, |store, cx| {
            launch(store, tab, cx);
            cx.notify();
        })
    }),
};

/// Opens the launcher's row, as a click or its letter does.
fn launch(store: &mut Store, tab: PanelTab, cx: &mut Context<Store>) {
    match tab {
        PanelTab::Diff => store.show_diff(None, None),
        PanelTab::SideChat(_) => store.start_side_chat(cx),
        PanelTab::Terminal(_) => store.open_terminal_tab(),
        tab => store.open_tab(tab),
    }
}

/// A row of a blank tab's launcher: what it opens, how it is shown, and why it can't be opened
/// when it can't.
struct LaunchRow {
    tab: PanelTab,
    symbol: &'static str,
    title: &'static str,
    count: usize,
    reason: Option<String>,
}

impl LaunchRow {
    /// The row's size and the room around what it shows, faded when it can't be opened.
    fn frame<E: Styled + ParentElement>(&self, row: E, cx: &App) -> E {
        let c = colors(cx);
        let row = row.relative().h(px(ControlSize::Regular.height() + LAUNCHER_GAP)).px(px(10.)).flex().items_center();
        if self.reason.is_some() { row.opacity(c.opacity(theme::Opacity::Disabled)) } else { row }
    }

    /// Its symbol, its title with how many of its things work, and the letter that opens it,
    /// dimmed while the launcher doesn't have the keyboard to press it.
    fn face(&self, keys_live: bool, cx: &App) -> Div {
        let c = colors(cx);
        let (title, count) = (self.title, self.count);
        div()
            .relative()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .w(px(IconSize::Md.side()))
                    .flex()
                    .justify_center()
                    .child(icons::symbol(self.symbol, IconSize::Md).text_color(c.foreground)),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .text_size(TextSize::Sm)
                    .text_color(c.foreground)
                    .when(count == 0, |text| text.child(title))
                    // How many of its things work, in the working colour.
                    .when(count > 0, |text| {
                        text.child(format!("{title}\u{a0}"))
                            .child(div().text_color(c.muted_foreground).child("·"))
                            .child(div().text_color(c.process).child(format!("\u{a0}{count}")))
                    }),
            )
            .when_some(self.tab.launcher_key(), |row, key| {
                let caps = div().text_color(c.muted_foreground).child(KeyCaps::new([key.to_uppercase().to_string()]));
                row.child(if keys_live { caps } else { caps.opacity(c.opacity(theme::Opacity::Disabled)) })
            })
    }
}

/// The rows a blank tab's launcher shows for the folder, in the order the user put them.
fn launch_rows(store: &Store, target: &PanelTarget) -> Vec<LaunchRow> {
    let pull_requests_unavailable = store.pull_requests_unavailable();
    let actions_unavailable = store.actions_unavailable();
    let linear_unavailable = store.linear_unavailable();
    let linear_title = if store.linear_connected() { "Linear" } else { "Connect Linear" };
    let ricrac_unavailable = store.ricrac_unavailable();
    let ricrac_title = if store.ricrac_connected() { "Ricrac" } else { "Connect Ricrac" };
    let working = store.agents.iter().filter(|agent| agent.working()).count();
    let side_chats_working = target
        .thread_id
        .as_ref()
        .map_or(0, |thread_id| store.side_chats_of(thread_id).iter().filter(|side_chat| side_chat.busy()).count());
    let side_chat_unavailable = store.side_chat_unavailable();
    let folder_unavailable = store.folder_unavailable();
    store
        .launcher_rows()
        .into_iter()
        .filter_map(|tab| {
            let (symbol, title, count, reason) = match &tab {
                PanelTab::Agents => ("bot", "Agents", working, None),
                PanelTab::SideChat(_) => {
                    ("messages-square", "Side Chat", side_chats_working, side_chat_unavailable.clone())
                }
                PanelTab::Files => ("folder", "Files", 0, folder_unavailable.clone()),
                PanelTab::Diff => {
                    let reason = folder_unavailable
                        .clone()
                        .or_else(|| (!target.repository).then(|| "Available in git repositories.".to_string()));
                    ("diff", "Diff", 0, reason)
                }
                PanelTab::PullRequest => ("git-pull-request", "Pull Request", 0, pull_requests_unavailable.clone()),
                PanelTab::PullRequests => ("list", "All Pull Requests", 0, pull_requests_unavailable.clone()),
                PanelTab::Actions => ("circle-play", "Actions", 0, actions_unavailable.clone()),
                PanelTab::Linear => ("linear", linear_title, 0, linear_unavailable.clone()),
                PanelTab::Ricrac => ("ricrac", ricrac_title, 0, ricrac_unavailable.clone()),
                PanelTab::Media => ("images", "Media", 0, None),
                PanelTab::Highlights => ("highlighter", "Highlights", 0, None),
                PanelTab::Screen => {
                    let connected = store.server(Some(&target.server_id)).is_some_and(|server| server.connected());
                    ("monitor", "Screen", 0, (!connected).then(|| "Your server isn't connected.".to_string()))
                }
                PanelTab::Terminal(_) => ("square-terminal", "Terminal", 0, store.terminal_unavailable()),
                _ => return None,
            };
            Some(LaunchRow { tab, symbol, title, count, reason })
        })
        .collect()
}

/// Runs something on the store from a click.
fn act(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| {
        store.update(cx, |store, cx| {
            run(store, cx);
            cx.notify();
        })
    }
}

/// Runs something on the store from a menu item.
fn choose(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, cx| {
        store.update(cx, |store, cx| {
            run(store, cx);
            cx.notify();
        })
    }
}

/// The light of a row under the pointer, behind what the element `group` names shows.
fn light(group: impl Into<SharedString>, radius: f32, inset: Edges<f32>, selected: bool, cx: &App) -> Div {
    Highlight::new().radius(radius).inset(inset).selected(selected).render(group, cx)
}

impl RightPanelView {
    pub fn new(store: Entity<Store>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this, _, cx| {
            this.pause_hidden_videos(cx);
            this.follow_screen(cx);
            this.follow_terminal(cx);
            this.follow_memory(cx);
            cx.notify()
        })
        .detach();
        // The times of the agents that work go on.
        let ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(working) =
                    this.read_with(cx, |this, cx| this.store.read(cx).agents.iter().any(|agent| agent.working()))
                else {
                    break;
                };
                if working && this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            store,
            pull_request: None,
            pull_request_list: None,
            actions_list: None,
            action_run: None,
            linear: None,
            ricrac: None,
            media: None,
            highlights: None,
            side_chat: None,
            screen: None,
            memories: HashMap::new(),
            memory_shown: None,
            terminal: None,
            line_comment: None,
            tab_inset: None,
            trailing_room: 0.,
            width: f32::INFINITY,
            symbols_only: false,
            diff: cx.new(CodeView::new),
            files: HashMap::new(),
            zooms: HashMap::new(),
            #[cfg(target_os = "macos")]
            players: HashMap::new(),
            #[cfg(not(target_os = "macos"))]
            played_elsewhere: HashMap::new(),
            asked: 0,
            triggers: HashMap::new(),
            strip: ScrollHandle::new(),
            scrolled_to: None,
            hovered_tab: None,
            tab_order: Reorder::new(Axis::Horizontal),
            launcher_order: Reorder::new(Axis::Vertical),
            launcher_focus: cx.focus_handle(),
            launcher_focused: 0,
            copied: None,
            change_closed: None,
            marks: None,
            agents: ListState::new(0, ListAlignment::Top, px(400.)),
            listed_agents: Vec::new(),
            agent_rows: Vec::new(),
            agents_of: None,
            agents_restored: false,
            agents_top: HashMap::new(),
            shows_ended: None,
            hovered_agent: None,
            _ticks: ticks,
        }
    }

    /// Asks the server for what the tab shows when what it shows may have changed.
    fn follow(&mut self, key: &str, trigger: Trigger, load: impl FnOnce(&mut Store) + 'static, cx: &mut Context<Self>) {
        if self.triggers.get(key) == Some(&trigger) {
            return;
        }
        self.triggers.insert(key.to_string(), trigger);
        let store = self.store.clone();
        cx.defer(move |cx| {
            store.update(cx, |store, cx| {
                load(store);
                cx.notify();
            });
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        cx.notify();
    }

    fn tab_strip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let tabs = store.panel_tabs();
        let closes = !store.chat_open();
        let available = store.panel_unavailable().is_none() && closes;
        let blank = tabs.is_blank();
        if let Some(active) = tabs.active.as_ref().map(PanelTab::id)
            && self.scrolled_to.as_ref() != Some(&active)
            && let Some(index) = tabs.tabs.iter().position(|tab| tab.id() == active)
        {
            self.scrolled_to = Some(active);
            self.strip.scroll_to_item(index);
        }
        let count = tabs.tabs.len();
        let strip_room = self.width - 2. * TOOLBAR_WIDTH - 14. - self.trailing_room - TAB_EDGE * 2.;
        self.symbols_only = !closes && count as f32 * CHAT_TAB_WIDTH > strip_room;
        let chips: Vec<AnyElement> = tabs
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let chip = self.tab_chip(tab, index, count, tabs.active.as_ref() == Some(tab), cx);
                self.tab_order.place(index, chip)
            })
            .collect();
        let lifted = self.tab_order.lifted().and_then(|index| tabs.tabs.get(index)).map(|tab| {
            let close = div().size_full().flex().items_center().justify_center().when(closes, |close| {
                close.child(
                    icons::symbol("x", ControlSize::Inset.small_symbol()).text_color(colors(cx).muted_foreground),
                )
            });
            div()
                .size_full()
                .pl(px(9. + TAB_MARGIN))
                .pr(px(if closes { ControlSize::INSET_MARGIN } else { 9. } + TAB_MARGIN))
                .when(self.symbols_only, |copy| copy.px(px(TAB_MARGIN)).justify_center())
                .flex()
                .items_center()
                .gap(px(6.))
                .children(self.tab_face(tab, true, close.into_any_element(), closes, cx))
        });
        let layer =
            lifted.and_then(|copy| self.tab_order.layer(copy, edges(0., TAB_MARGIN, 0., TAB_MARGIN), window, cx));
        let follow = self.tab_order.follow_pointer(cx.entity().downgrade(), TAB_ORDER);
        let leading = self.tab_inset.unwrap_or(TAB_EDGE);
        // A chat's strip reaches a point onto the line under it, where its open tab's line lies.
        let below = if closes { 0. } else { 1. };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right(px(2. * TOOLBAR_WIDTH + 14. + self.trailing_room))
            .h(px(theme::TOP_BAR + below))
            .children(follow)
            .children(layer)
            .child(
                div()
                    .id("panel-tabs")
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.strip)
                    .pb(px(below))
                    .pl(px(leading - TAB_MARGIN))
                    .pr(px(TAB_EDGE - TAB_MARGIN))
                    .flex()
                    .items_center()
                    .when(!blank, |strip| strip.children(chips))
                    .when(available && !blank, |strip| {
                        strip.child(
                            ActionButton::icon("add-tab", "plus", "New tab")
                                .margin(beside(TAB_MARGIN, 0.))
                                .on_click(act(&self.store, |store, _| store.open_blank_tab())),
                        )
                    }),
            )
            .into_any_element()
    }

    /// A tab's title: a side chat's once its server named it.
    fn tab_title(&self, tab: &PanelTab, cx: &App) -> String {
        if let Some(terminal_id) = tab.terminal() {
            return self.store.read(cx).terminal_title(terminal_id);
        }
        let thread = tab.side_chat().and_then(|thread_id| self.store.read(cx).threads.get(thread_id));
        thread.map_or_else(|| tab.title(), |thread| thread.title.clone())
    }

    /// What a tab shows on its light: its symbol, its title and its close button.
    fn tab_face(&self, tab: &PanelTab, lit: bool, close: AnyElement, closes: bool, cx: &App) -> Vec<AnyElement> {
        let c = colors(cx);
        let tint = if lit { c.foreground } else { c.muted_foreground };
        let store = self.store.read(cx);
        let side_chat = tab.side_chat().and_then(|thread_id| store.threads.get(thread_id));
        let title = self.tab_title(tab, cx);
        // A side chat whose turn ended out of sight says so until it is shown.
        let shown = store.side_chat.as_ref().map(|shown| shown.thread_id.as_str());
        let unread = side_chat.is_some_and(|thread| thread.unread && Some(thread.id.as_str()) != shown);
        // A symbol beside its title is the size that sits with text; alone, it is as large as the
        // toolbar buttons' symbols beside it.
        let size = if self.symbols_only { ControlSize::Regular.wordless_symbol() } else { IconSize::Sm };
        vec![
            div()
                .relative()
                .w(px(size.side()))
                .flex()
                .justify_center()
                .child(icons::symbol(tab.symbol(), size).text_color(tint))
                .when(unread, |symbol| {
                    symbol.child(div().absolute().top(px(-1.)).right(px(-2.)).size(px(7.)).rounded_full().bg(c.success))
                })
                .into_any_element(),
            crate::ui::middle_truncated(title)
                .relative()
                .text_size(TextSize::Xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(tint)
                .when(self.symbols_only, |title| title.hidden())
                .into_any_element(),
            // A press on the close button is its own, never the tab's.
            div()
                .when(closes, |room| room.size(px(ControlSize::Inset.height())))
                .when(self.symbols_only, |room| room.hidden())
                .relative()
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(close)
                .into_any_element(),
        ]
    }

    fn tab_chip(
        &self,
        tab: &PanelTab,
        index: usize,
        count: usize,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = tab.id();
        // While a tab is lifted, the others don't light up under the pointer.
        let dragging = self.tab_order.is_lifted();
        let hovering = !dragging && self.hovered_tab.as_ref() == Some(&key);
        let lit = hovering || active;
        let group: SharedString = format!("tab-{key}").into();
        let path = tab.path().map(str::to_string);
        let (hover_key, menu_tab, close_tab, pressed_tab) = (key.clone(), tab.clone(), tab.clone(), tab.clone());
        let menu_store = self.store.clone();
        let close_help = self.store.read(cx).shortcuts.help("Close", "rightPanel.close");
        let closes = !self.store.read(cx).chat_open();
        // A group chat's tabs stay in their order.
        let landings = if self.store.read(cx).selected_group().is_some() { 0..0 } else { 0..count };
        // A chat's tabs can't be closed, so they don't look like the tabs that can: the open one
        // is underlined, not lit, and only the pointer lights one.
        let underlined = active && !closes;
        let light =
            Highlight::new().selected(active && closes).small(true).inset(edges(0., TAB_MARGIN, 0., TAB_MARGIN));
        let light = if dragging { light.hovered(false) } else { light.lit(hovering) };
        let close = if lit && closes {
            ActionButton::icon(SharedString::from(format!("close-{key}")), "x", close_help)
                .size(ControlSize::Inset)
                .symbol_size(ControlSize::Inset.small_symbol())
                .row(Some(if active { Layer::ControlLit } else { Layer::Control }))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if this.tab_order.is_lifted() {
                        return;
                    }
                    this.store.update(cx, |store, cx| {
                        store.close_tab_asking(&close_tab);
                        cx.notify();
                    });
                }))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .id(SharedString::from(key.clone()))
            .group(group.clone())
            .relative()
            .flex_shrink_0()
            .max_w(px(180. + 2. * TAB_MARGIN))
            .h(px(ControlSize::Regular.height()))
            .pl(px(9. + TAB_MARGIN))
            .pr(px(if closes { ControlSize::INSET_MARGIN } else { 9. } + TAB_MARGIN))
            // A tab of its symbol alone is a square, as an icon button is.
            .when(self.symbols_only, |chip| {
                chip.w(px(ControlSize::Regular.height() + 2. * TAB_MARGIN)).px(px(TAB_MARGIN)).justify_center()
            })
            .flex()
            .items_center()
            .gap(px(6.))
            .child(light.render(group, cx))
            .children(self.tab_face(tab, lit, close, closes, cx))
            // The line lies on the line under the strip, as underlined tabs have it.
            .when(underlined, |chip| {
                chip.child(
                    div()
                        .absolute()
                        .left(px(TAB_MARGIN))
                        .right(px(TAB_MARGIN))
                        .bottom(px(-TAB_EDGE - 1.))
                        .h(px(CHAT_UNDERLINE))
                        .rounded_full()
                        .bg(colors(cx).foreground),
                )
            })
            .tooltip(crate::ui::tooltip(path.clone().unwrap_or_else(|| self.tab_title(tab, cx))))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered_tab = Some(hover_key.clone());
                } else if this.hovered_tab.as_ref() == Some(&hover_key) {
                    this.hovered_tab = None;
                }
                cx.notify();
            }))
            .takes_press()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.tab_order.measure_scrolled(&this.strip);
                    this.tab_order.press(pressed_tab.clone(), index, landings.clone(), event.position, TAB_ORDER, cx);
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| Reorder::release(this, TAB_ORDER, cx)))
            .when(closes, |chip| {
                chip.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    let (close_tab, other_tab) = (menu_tab.clone(), menu_tab.clone());
                    let copy = path.clone();
                    Menu::new()
                        .item("Close", choose(&menu_store, move |store, _| store.close_tab_asking(&close_tab)))
                        .item("Close Others", choose(&menu_store, move |store, _| store.close_other_tabs(&other_tab)))
                        .item("Close All", choose(&menu_store, |store, _| store.close_all_tabs()))
                        .when_some(copy, |menu, path| {
                            menu.separator().item("Copy Path", move |_, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                            })
                        })
                        .show(event.position, window, cx);
                })
            })
    }

    /// What a tab says in the middle of the panel when it has nothing to show.
    pub(super) fn message(text: impl Into<SharedString>, failed: bool, cx: &App) -> AnyElement {
        super::pull_request::panel_message(text, failed, cx)
    }

    /// What the changes tab says of a folder that is no git repository, with the button that
    /// makes it one.
    fn no_repository(&self, project_id: &str, cx: &App) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let project = store.project(Some(project_id)).filter(|project| store.can_initialize_git(project)).cloned();
        let pending = project.as_ref().is_some_and(|project| store.initializing_git.contains(&project.id));
        div()
            .size_full()
            .p(px(super::EMPTY_PADDING))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(
                div()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_foreground)
                    .text_center()
                    .child("This folder isn't a git repository."),
            )
            .when_some(project, |message, project| {
                message.child(
                    ActionButton::new("initialize-git-panel", "Initialize Git")
                        .symbol("git-branch")
                        .pending(pending)
                        .on_click(act(&self.store, move |store, _| store.initialize_git(&project))),
                )
            })
            .into_any_element()
    }

    pub(super) fn loading(cx: &App) -> AnyElement {
        let c = colors(cx);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(c.muted_stronger_foreground)
            .child(Spinner::new(ControlSize::Large.symbol()).render(cx))
            .into_any_element()
    }

    /// The strip under the tabs with what the open tab is about and its buttons.
    pub(super) fn bar(content: impl IntoElement, cx: &App) -> Div {
        Self::bar_from(content, BAR_TEXT_INSET, cx)
    }

    /// A bar whose first control is a button, kept as far from the side as from the top and bottom.
    pub(super) fn bar_leading_button(content: impl IntoElement, cx: &App) -> Div {
        Self::bar_from(content, BAR_BUTTON_INSET, cx)
    }

    fn bar_from(content: impl IntoElement, leading: f32, cx: &App) -> Div {
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(BAR_HEIGHT))
                    .pl(px(leading))
                    .pr(px(BAR_BUTTON_INSET))
                    .flex()
                    .items_center()
                    .gap(px(BAR_GAP))
                    .child(content),
            )
            .child(crate::ui::divider(cx))
    }

    /// Said over what a tab shows when that is only a part of it.
    fn note(text: &'static str, cx: &App) -> Div {
        let c = colors(cx);
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.))
                    .py(px(7.))
                    .bg(c.warning_tint)
                    .text_size(TextSize::Xs)
                    .text_color(c.warning)
                    .child(text),
            )
            .child(crate::ui::divider(cx))
    }

    /// The button that reads the tab again, which turns while `reading` is read.
    fn refresh_button(
        &self,
        id: &'static str,
        help: &'static str,
        reading: &PanelTab,
        cx: &mut Context<Self>,
    ) -> ActionButton {
        let this = cx.entity().downgrade();
        let pending = self.store.read(cx).right_panel.reading.contains(reading);
        ActionButton::icon(id, "rotate-cw", help).pending(pending).on_click(move |_, _, cx| {
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        })
    }

    /// The button in a bar that opens finding in the code under it.
    fn search_button(&self, id: &'static str, help: &str, view: &Entity<CodeView>, cx: &App) -> ActionButton {
        let (store, view) = (self.store.clone(), view.clone());
        ActionButton::icon(id, "search", self.store.read(cx).shortcuts.help(help, "find.open"))
            .margin(beside(0., BAR_GAP))
            .on_click(move |_, window, cx| {
                let help = FindHelp::new(&store.read(cx).shortcuts);
                view.update(cx, |view, cx| view.open_find(help, window, cx));
            })
    }

    pub(super) fn surface(bar: Div, body: AnyElement) -> AnyElement {
        div().size_full().flex().flex_col().child(bar).child(div().flex_1().min_h_0().child(body)).into_any_element()
    }

    /// Something in the panel had the keyboard when the window was last drawn.
    pub fn had_keyboard(window: &Window) -> bool {
        window.context_stack().iter().any(|context| context.contains(KEY_CONTEXT))
    }

    /// What a blank tab shows: the tabs there are to open.
    fn launcher(&mut self, target: &PanelTarget, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let trigger = Trigger { target: target.clone(), scope: None, path: None, version: 0, asked: 0 };
        let server_id = target.server_id.clone();
        self.follow("linear", trigger.clone(), move |store| store.linear_read(&server_id), cx);
        let server_id = target.server_id.clone();
        self.follow("ricrac", trigger, move |store| store.ricrac_read(&server_id), cx);
        let store = self.store.read(cx);
        let asked = store.right_panel.launcher_focus;
        let specs = launch_rows(store, target);
        if asked != self.launcher_focused {
            self.launcher_focused = asked;
            window.focus(&self.launcher_focus, cx);
        }
        let inset = edges(LAUNCHER_GAP / 2., 0., LAUNCHER_GAP / 2., 0.);
        // While a row is lifted, the others don't light up under the pointer.
        let dragging = self.launcher_order.is_lifted();
        let keys_live = self.launcher_focus.is_focused(window);
        let count = specs.len();
        let rows: Vec<AnyElement> = specs
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let enabled = spec.reason.is_none();
                let group: SharedString = format!("launch-{}", spec.tab.id()).into();
                let pressed = (spec.tab.clone(), enabled);
                let row = spec
                    .frame(div().id(group.clone()).group(group.clone()).w_full(), cx)
                    .when(enabled && !dragging, |row| row.child(light(group, Radius::MD, inset, false, cx)))
                    .child(spec.face(keys_live, cx))
                    .when_some(spec.reason.clone(), |row, reason| row.tooltip(crate::ui::tooltip(reason)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.launcher_order.press(
                                pressed.clone(),
                                index,
                                0..count,
                                event.position,
                                LAUNCHER_ORDER,
                                cx,
                            );
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| Reorder::release(this, LAUNCHER_ORDER, cx)),
                    );
                self.launcher_order.place(index, row)
            })
            .collect();
        let copy = self
            .launcher_order
            .lifted()
            .and_then(|index| specs.get(index))
            .map(|spec| spec.frame(div().size_full(), cx).child(spec.face(keys_live, cx)));
        let layer = copy.and_then(|copy| self.launcher_order.layer(copy, inset, window, cx));
        let follow = self.launcher_order.follow_pointer(cx.entity().downgrade(), LAUNCHER_ORDER);
        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(
                div().text_size(TextSize::Sm).font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child("Open"),
            )
            .child(
                div()
                    .w(px(250.))
                    .flex()
                    .flex_col()
                    .on_children_prepainted(self.launcher_order.measure())
                    .children(rows),
            );
        div()
            .id("launcher")
            .size_full()
            .overflow_y_scroll()
            .track_focus(&self.launcher_focus)
            .on_key_down(cx.listener(Self::launcher_key))
            .children(follow)
            .children(layer)
            .child(
                div()
                    .min_h_full()
                    .pt(px(LAUNCHER_TOP))
                    .pb(px(super::END_ROOM))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(content),
            )
            .into_any_element()
    }

    /// While the launcher has the keyboard, a row's letter opens the row and Esc opens nothing;
    /// either gives the composer the keyboard back, but a side chat takes it for its own.
    fn launcher_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        let tab = if keystroke.key == "escape" {
            None
        } else {
            let store = self.store.read(cx);
            let Some(target) = store.panel_target() else { return };
            let opens = |row: &LaunchRow| {
                row.reason.is_none() && row.tab.launcher_key().is_some_and(|key| keystroke.key == key.to_string())
            };
            let Some(row) = launch_rows(store, &target).into_iter().find(opens) else { return };
            Some(row.tab)
        };
        cx.stop_propagation();
        self.store.update(cx, |store, cx| {
            match tab {
                // A side chat and a terminal take the keyboard themselves.
                Some(tab @ (PanelTab::SideChat(_) | PanelTab::Terminal(_))) => launch(store, tab, cx),
                Some(tab) => {
                    launch(store, tab, cx);
                    store.focus_composer(&ComposerScope::Main);
                }
                None => store.focus_composer(&ComposerScope::Main),
            }
            cx.notify();
        });
    }

    /// What the diff shows of the pull request besides its lines: which files were viewed and
    /// where its conversations and the comments waiting for a review are.
    fn marks(&mut self, document: &Arc<CodeDocument>, scope: &DiffScope, target: &PanelTarget, cx: &App) -> CodeMarks {
        let store = self.store.read(cx);
        let DiffScope::PullRequest { number } = scope else { return CodeMarks::default() };
        let Some(page) = store.pull_requests.shown_page(target).filter(|page| page.number == *number) else {
            return CodeMarks::default();
        };
        if !store.pull_requests_extended() {
            return CodeMarks::default();
        }
        let made_of = MarksMadeOf {
            document: Arc::as_ptr(document) as usize,
            reads: store.pull_requests.reads,
            pending: store.pull_requests.pending.get(number).into_iter().flatten().map(|comment| comment.id).collect(),
        };
        if let Some((made, marks)) = &self.marks
            && *made == made_of
        {
            return marks.clone();
        }
        let mut marks = CodeMarks {
            viewable: true,
            viewed: page.viewed.iter().filter(|file| file.viewed).map(|file| file.path.clone()).collect(),
            commentable: page.can_review_lines,
            marked: HashMap::new(),
        };
        let pending = store.pull_requests.pending.get(number).cloned().unwrap_or_default();
        let places = page
            .threads
            .iter()
            .filter_map(|thread| thread.line.map(|line| (thread.path.clone(), line, thread.side)))
            .chain(pending.into_iter().map(|comment| (comment.path, comment.line, comment.side)));
        for (path, line, side) in places {
            let Some(file) = document.files.iter().find(|file| file.path == path) else { continue };
            let index = (0..file.lines.len()).find(|&index| {
                let removed = file.kind(index) == REMOVED;
                match side {
                    Side::Left => removed && file.old.get(index).copied() == Some(line),
                    Side::Right => !removed && file.new.get(index).copied() == Some(line),
                }
            });
            if let Some(index) = index {
                marks.marked.entry(path).or_default().insert(index);
            }
        }
        self.marks = Some((made_of, marks.clone()));
        marks
    }

    /// The changes in the thread's folder: what isn't committed, what the branch adds, or what
    /// one turn did.
    fn diff_surface(&mut self, target: &PanelTarget, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let scope = store.diff_scope(target);
        let trigger = Trigger {
            target: target.clone(),
            scope: Some(scope.clone()),
            path: None,
            version: store.workspace_version,
            asked: self.asked,
        };
        if target.repository && !target.awaits_worktree {
            let (load_target, load_scope) = (target.clone(), scope.clone());
            self.follow(
                "diff",
                trigger,
                move |store| {
                    if let DiffScope::PullRequest { number } = load_scope
                        && store.pull_requests_extended()
                        && store.pull_requests.shown_page(&load_target).map(|page| page.number) != Some(number)
                    {
                        store.load_pull_request(&load_target, number);
                    }
                    store.load_diff(&load_target, load_scope)
                },
                cx,
            );
        }
        let store = self.store.read(cx);
        let document = store.right_panel.diff.value().cloned();
        let all_closed =
            document.as_ref().is_some_and(|document| store.right_panel.collapsed.len() >= document.files.len());
        let counts = document.as_ref().filter(|document| document.added() + document.removed() > 0).map(|document| {
            let (text, runs) = counts_text(document.added(), document.removed(), colors(cx));
            div().pl(px(4.)).text_size(TextSize::Xs).child(StyledText::new(text).with_runs(runs))
        });
        let viewed = match (&scope, store.pull_requests.shown_page(target)) {
            (DiffScope::PullRequest { number }, Some(page))
                if page.number == *number && store.pull_requests_extended() && !page.viewed.is_empty() =>
            {
                let done = page.viewed.iter().filter(|file| file.viewed).count();
                Some((format!("{done} of {} viewed", page.viewed.len()), page.can_review_lines))
            }
            _ => None,
        };
        let several = document.as_ref().is_some_and(|document| document.files.len() > 1);
        let searchable = document.as_ref().is_some_and(|document| !document.files.is_empty());
        let search = searchable.then(|| self.search_button("find-diff", "Search in changes", &self.diff, cx));
        let bar = Self::bar_leading_button(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(4.))
                .child(self.scope_menu(target, &scope, cx))
                .children(counts)
                .when_some(viewed, |bar, (viewed, comments)| {
                    bar.child(
                        div()
                            .id("viewed-count")
                            .pl(px(6.))
                            .text_size(TextSize::Xs)
                            .text_color(colors(cx).muted_stronger_foreground)
                            .whitespace_nowrap()
                            .child(viewed)
                            .when(comments, |viewed| {
                                viewed.tooltip(crate::ui::tooltip("Click a line's number to comment on it"))
                            }),
                    )
                })
                .child(div().flex_1().min_w(px(4.)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .children(search)
                        .when(several, |tools| {
                            tools.child(
                                ActionButton::icon(
                                    "collapse-all",
                                    if all_closed { "unfold-vertical" } else { "fold-vertical" },
                                    if all_closed { "Open every file" } else { "Close every file" },
                                )
                                .margin(beside(0., BAR_GAP))
                                .on_click(act(&self.store, move |store, _| store.set_all_collapsed(!all_closed))),
                            )
                        })
                        .child(self.refresh_button("refresh-diff", "Read the changes again", &PanelTab::Diff, cx)),
                ),
            cx,
        );
        let body: AnyElement = if !target.repository {
            self.no_repository(&target.project_id, cx)
        } else if target.awaits_worktree {
            Self::message("Nothing has changed.", false, cx)
        } else {
            match &self.store.read(cx).right_panel.diff {
                Loaded::Loading => Self::loading(cx),
                Loaded::Failed(message) => Self::message(message.clone(), true, cx),
                Loaded::Ready(document) if document.files.is_empty() => Self::message(
                    if scope == DiffScope::Uncommitted { "Everything is committed." } else { "Nothing has changed." },
                    false,
                    cx,
                ),
                Loaded::Ready(document) => {
                    let truncated = document.truncated;
                    let store = self.store.clone();
                    let document = document.clone();
                    let marks = self.marks(&document, &scope, target, cx);
                    let (viewed_target, viewed_marks) = (target.clone(), marks.clone());
                    let viewed_scope = scope.clone();
                    let actions = CodeActions::default()
                        .toggle(act_path(&self.store, |store, path| store.toggle_collapsed(path)))
                        .open(act_path(&self.store, |store, path| store.open_tab(PanelTab::File(path.to_string()))))
                        .viewed(act_path(&self.store, move |store, path| {
                            let DiffScope::PullRequest { number } = viewed_scope else { return };
                            let viewed = !viewed_marks.viewed.contains(path);
                            store.set_viewed(path, viewed, &viewed_target, number);
                        }))
                        .comment(act_line(&self.store, |store, line| store.comment_on_line(Some(line.into()))))
                        .media(load_media(&self.store, target), open_media(&self.store));
                    let code = self.diff.update(cx, |view, cx| {
                        let panel = &store.read(cx).right_panel;
                        let (collapsed, reveal, media) =
                            (panel.collapsed.clone(), panel.reveal.clone(), panel.media_files.clone());
                        view.element(
                            CodeSnapshot {
                                document: &document,
                                collapsed: &collapsed,
                                reveal: reveal.as_ref(),
                                lines: None,
                                marks: &marks,
                                media: &media,
                            },
                            actions,
                            window,
                            cx,
                        )
                    });
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .when(truncated, |body| {
                            body.child(Self::note(
                                "These changes are too long to show in full. This is their start.",
                                cx,
                            ))
                        })
                        .child(div().flex_1().min_h_0().child(code))
                        .into_any_element()
                }
            }
        };
        Self::surface(bar, body)
    }

    /// The menu that picks which changes the diff shows.
    fn scope_menu(&self, target: &PanelTarget, scope: &DiffScope, cx: &mut Context<Self>) -> ActionMenu {
        let store = self.store.read(cx);
        let title = match scope {
            DiffScope::Uncommitted => "Uncommitted".to_string(),
            DiffScope::Branch => "Branch".to_string(),
            DiffScope::PullRequest { number } => format!("PR #{number}"),
            DiffScope::Commit { sha } => format!("Commit {}", sha.chars().take(7).collect::<String>()),
            DiffScope::Turn { item_id } => store.turn_name(item_id),
        };
        // The pull request the menu offers: the one the scope shows, the thread's, or the one the
        // panel shows.
        let page = store.pull_requests.shown_page(target);
        let pull_request = match scope {
            DiffScope::PullRequest { number } => Some(*number),
            _ => target.pull_request.or(page.map(|page| page.number)),
        }
        .filter(|_| store.pull_requests_unavailable().is_none());
        let commits: Vec<(String, String)> = match (pull_request, page) {
            (Some(number), Some(page)) if page.number == number => page
                .activity
                .iter()
                .flat_map(|entry| entry.commits.iter())
                .filter(|commit| !commit.sha.is_empty())
                .map(|commit| (commit.sha.clone(), format!("{}  {}", commit.oid, commit.headline)))
                .collect(),
            _ => Vec::new(),
        };
        let first_commit = commits.first().map(|(sha, _)| DiffScope::Commit { sha: sha.clone() });
        let lists_commits = commits.len() > 1 || first_commit.as_ref() == Some(scope);
        let turns: Vec<(DiffScope, String)> = store
            .right_panel
            .turns
            .iter()
            .rev()
            .map(|turn| {
                let files = if turn.files == 1 { "1 file".to_string() } else { format!("{} files", turn.files) };
                (DiffScope::Turn { item_id: turn.id.clone() }, format!("{} · {files}", store.turn_name(&turn.id)))
            })
            .collect();
        let chosen = scope.clone();
        let handle = self.store.clone();
        ActionMenu::new("scope", title, move |_, _| {
            let pick = |scope: DiffScope| choose(&handle, move |store, _| store.choose_diff_scope(scope.clone()));
            let mut menu = Menu::new()
                .checked(chosen == DiffScope::Uncommitted, "Uncommitted Changes", pick(DiffScope::Uncommitted))
                .checked(chosen == DiffScope::Branch, "Branch Changes", pick(DiffScope::Branch));
            if let Some(number) = pull_request {
                let scope = DiffScope::PullRequest { number };
                menu = menu.checked(chosen == scope, format!("Pull Request #{number}"), pick(scope));
                if lists_commits {
                    let mut its = Menu::new();
                    for (sha, label) in &commits {
                        let scope = DiffScope::Commit { sha: sha.clone() };
                        its = its.checked(chosen == scope, label.clone(), pick(scope));
                    }
                    menu = menu.submenu("Its Commits", its);
                }
            }
            if !turns.is_empty() {
                menu = menu.separator();
                for (scope, label) in &turns {
                    menu = menu.checked(&chosen == scope, label.clone(), pick(scope.clone()));
                }
            }
            menu
        })
    }

    /// The folder the thread works in: its files under their folders, to open one in a tab.
    fn files_surface(&mut self, target: &PanelTarget, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let trigger = Trigger {
            target: target.clone(),
            scope: None,
            path: None,
            version: store.workspace_version,
            asked: self.asked,
        };
        let load_target = target.clone();
        self.follow("files", trigger, move |store| store.load_files(&load_target), cx);
        let bar = Self::bar(
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(4.))
                .child(icons::symbol("folder", IconSize::Sm).text_color(c.muted_foreground))
                .child(
                    div()
                        .pl(px(3.))
                        .text_size(TextSize::Xs)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.foreground)
                        .truncate()
                        .child(target.name.clone()),
                )
                .child(div().flex_1().min_w(px(4.)))
                .child(self.refresh_button("refresh-files", "Read the folder again", &PanelTab::Files, cx)),
            cx,
        );
        let store = self.store.read(cx);
        let body: AnyElement = if let Some(error) = &store.right_panel.files_error {
            Self::message(error.clone(), true, cx)
        } else if let Some(top) = store.right_panel.listings.get("") {
            if top.is_empty() {
                Self::message("This folder is empty.", false, cx)
            } else {
                let nodes = std::rc::Rc::new(store.right_panel.nodes());
                let store = self.store.clone();
                uniform_list("file-tree", nodes.len(), move |range, _, cx| {
                    range.map(|index| file_row(&nodes[index], &store, cx)).collect::<Vec<_>>()
                })
                .size_full()
                .pt(px(6.))
                .pb(px(super::END_ROOM))
                .into_any_element()
            }
        } else {
            Self::loading(cx)
        };
        Self::surface(bar, body)
    }

    /// The image of a tab that shows an image file, kept for as long as the tab shows it.
    fn zoomable(&mut self, tab: &PanelTab, file: &std::path::Path, cx: &mut Context<Self>) -> Entity<ZoomableImage> {
        if let Some((shown, image)) = self.zooms.get(tab)
            && shown == file
        {
            return image.clone();
        }
        let image = cx.new(|_| ZoomableImage::new(Some(file), size(16., 16.), 0.));
        self.zooms.insert(tab.clone(), (file.to_path_buf(), image.clone()));
        image
    }

    /// A video file of the folder, which plays where it is.
    #[cfg(target_os = "macos")]
    fn video(&mut self, tab: &PanelTab, file: &std::path::Path, cx: &mut Context<Self>) -> AnyElement {
        let player = match self.players.get(tab) {
            Some((shown, player)) if shown == file => player.clone(),
            _ => {
                let player = cx.new(|cx| crate::media::video::VideoPlayer::new(file, cx));
                self.players.insert(tab.clone(), (file.to_path_buf(), player.clone()));
                player
            }
        };
        div().size_full().p(px(16.)).child(player).into_any_element()
    }

    #[cfg(not(target_os = "macos"))]
    fn video(&mut self, tab: &PanelTab, file: &std::path::Path, cx: &mut Context<Self>) -> AnyElement {
        if self.played_elsewhere.get(tab).is_none_or(|played| played != file) {
            self.played_elsewhere.insert(tab.clone(), file.to_path_buf());
            cx.open_with_system(file);
        }
        Self::message("This video opened in the app your system has for it.", false, cx)
    }

    /// The videos of tabs out of sight stop, as the Mac's do when they disappear.
    #[cfg(target_os = "macos")]
    fn pause_hidden_videos(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let shown = store.right_panel.is_open.then(|| store.shown_panel_tab()).flatten();
        let tabs = store.panel_tabs().kept();
        self.players.retain(|tab, _| tabs.contains(tab));
        self.zooms.retain(|tab, _| tabs.contains(tab));
        for (tab, (_, player)) in &self.players {
            if Some(tab) != shown.as_ref() {
                player.update(cx, |player, _| player.pause());
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn pause_hidden_videos(&mut self, cx: &mut Context<Self>) {
        let tabs = self.store.read(cx).panel_tabs().kept();
        self.played_elsewhere.retain(|tab, _| tabs.contains(tab));
        self.zooms.retain(|tab, _| tabs.contains(tab));
    }

    /// The code view of a tab that shows one file, kept for as long as the tab is.
    fn file_view(&mut self, tab: &PanelTab, cx: &mut Context<Self>) -> Entity<CodeView> {
        let open: Vec<PanelTab> = self.store.read(cx).panel_tabs().kept();
        self.files.retain(|kept, _| open.contains(kept));
        self.files.entry(tab.clone()).or_insert_with(|| cx.new(CodeView::new)).clone()
    }

    /// One file of the folder the thread works in. In a chat it has a `back` button.
    fn file_surface(
        &mut self,
        target: &PanelTarget,
        path: &str,
        back: Option<PanelBack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let trigger = Trigger {
            target: target.clone(),
            scope: None,
            path: Some(path.to_string()),
            version: store.workspace_version,
            asked: self.asked,
        };
        let (load_target, load_path) = (target.clone(), path.to_string());
        self.follow(&format!("file:{path}"), trigger, move |store| store.load_file(&load_path, &load_target), cx);
        let folder = crate::models::path_folder(path);
        let name = crate::models::last_component(path);
        let tab = PanelTab::File(path.to_string());
        let copied = self.copied.as_ref() == Some(&tab);
        let searchable = matches!(
            self.store.read(cx).right_panel.contents.get(&tab),
            Some(Loaded::Ready(FileContent::Text(document, _))) if document.files.first().is_some_and(|file| !file.lines.is_empty())
        );
        let search = searchable.then(|| {
            let view = self.file_view(&tab, cx);
            self.search_button("find-file", "Search in file", &view, cx)
        });
        let (copy_path, copied_tab, this) = (path.to_string(), tab.clone(), cx.entity().downgrade());
        let owner = back.as_ref().and_then(|back| back.owner.as_ref()).map(|owner| format!("{owner} / "));
        let back_button = back.as_ref().map(|back| back.button(&self.store));
        let content = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(4.))
            .children(back_button)
            .child({
                let folder = owner.unwrap_or_default() + &folder;
                let muted = HighlightStyle { color: Some(c.muted_foreground), ..Default::default() };
                let title = StyledText::new(format!("{folder}{name}")).with_highlights([(0..folder.len(), muted)]);
                div()
                    .min_w_0()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis_start()
                    .child(title)
            })
            .child(div().flex_1().min_w(px(4.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .children(search)
                    .child(
                        ActionButton::icon("copy-path", if copied { "check" } else { "copy" }, "Copy the path")
                            .margin(beside(0., BAR_GAP))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                                let copied_tab = copied_tab.clone();
                                let _ = this.update(cx, |this, cx| {
                                    this.copied = Some(copied_tab.clone());
                                    cx.notify();
                                    cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(Duration::from_millis(1200)).await;
                                        let _ = this.update(cx, |this, cx| {
                                            if this.copied.as_ref() == Some(&copied_tab) {
                                                this.copied = None;
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .detach();
                                });
                            }),
                    )
                    .child(self.refresh_button("refresh-file", "Read the file again", &tab, cx)),
            );
        let bar = if back.is_some() { Self::bar_leading_button(content, cx) } else { Self::bar(content, cx) };
        let content = self.store.read(cx).right_panel.contents.get(&tab).cloned();
        let body: AnyElement = match content {
            None | Some(Loaded::Loading) => Self::loading(cx),
            Some(Loaded::Failed(message)) => Self::message(message, true, cx),
            Some(Loaded::Ready(FileContent::Text(document, truncated))) => {
                if document.files.first().is_some_and(|file| file.lines.is_empty()) {
                    Self::message("This file is empty.", false, cx)
                } else {
                    let view = self.file_view(&tab, cx);
                    let (collapsed, marks, media) = (Default::default(), CodeMarks::default(), HashMap::new());
                    let lines = self.store.read(cx).right_panel.file_lines.clone().filter(|lines| lines.path == path);
                    let code = view.update(cx, |view, cx| {
                        view.element(
                            CodeSnapshot {
                                document: &document,
                                collapsed: &collapsed,
                                reveal: None,
                                lines: lines.as_ref(),
                                marks: &marks,
                                media: &media,
                            },
                            CodeActions::default(),
                            window,
                            cx,
                        )
                    });
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .when(truncated, |body| {
                            body.child(Self::note("This file is too long to show in full. This is its start.", cx))
                        })
                        .child(div().flex_1().min_h_0().child(code))
                        .into_any_element()
                }
            }
            Some(Loaded::Ready(FileContent::Image(file))) => {
                let image = self.zoomable(&tab, &file, cx);
                if self.store.read(cx).viewing.is_none() {
                    ZoomableImage::take_keys(Some(&image), cx);
                }
                div().size_full().child(image).into_any_element()
            }
            Some(Loaded::Ready(FileContent::Video(file))) => self.video(&tab, &file, cx),
            Some(Loaded::Ready(FileContent::Binary(size))) => Self::message(
                format!("This file can't be shown here. It is {}.", crate::composer::attachments::file_size(size)),
                false,
                cx,
            ),
        };
        Self::surface(bar, body)
    }

    /// What one turn changed in one file. In a chat it has a `back` button, and no diff to show the
    /// whole turn in.
    fn change_surface(
        &mut self,
        target: &PanelTarget,
        turn: &str,
        path: &str,
        back: Option<PanelBack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = colors(cx);
        let tab = PanelTab::Change { turn: turn.to_string(), path: path.to_string() };
        let trigger = Trigger { target: target.clone(), scope: None, path: Some(tab.id()), version: 0, asked: 0 };
        let (load_target, load_turn, load_path) = (target.clone(), turn.to_string(), path.to_string());
        self.follow(&tab.id(), trigger, move |store| store.load_change(&load_turn, &load_path, &load_target), cx);
        let searchable = matches!(
            self.store.read(cx).right_panel.contents.get(&tab),
            Some(Loaded::Ready(FileContent::Text(document, _))) if !document.files.is_empty()
        );
        let search = searchable.then(|| {
            let view = self.file_view(&tab, cx);
            self.search_button("find-change", "Search in changes", &view, cx)
        });
        let store = self.store.read(cx);
        let (turn_scope, reveal) = (DiffScope::Turn { item_id: turn.to_string() }, path.to_string());
        let whole_turn = back.is_none().then(|| {
            ActionButton::icon("turn-diff", "diff", "Show everything this turn changed")
                .on_click(act(&self.store, move |store, _| {
                    store.show_diff(Some(turn_scope.clone()), Some(reveal.clone()))
                }))
        });
        let content = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(4.))
            .children(back.as_ref().map(|back| back.button(&self.store)))
            .child(
                div()
                    .min_w_0()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .truncate()
                    .child(store.turn_name(turn)),
            )
            .child(div().flex_1().min_w(px(4.)))
            .child(div().flex().items_center().children(search).children(whole_turn));
        let bar = if back.is_some() { Self::bar_leading_button(content, cx) } else { Self::bar(content, cx) };
        let content = store.right_panel.contents.get(&tab).cloned();
        let body: AnyElement = match content {
            None | Some(Loaded::Loading) => Self::loading(cx),
            Some(Loaded::Failed(message)) => Self::message(message, true, cx),
            Some(Loaded::Ready(FileContent::Text(document, truncated))) if !document.files.is_empty() => {
                let view = self.file_view(&tab, cx);
                let closed = self.change_closed.as_ref() == Some(&tab);
                let collapsed = Rc::new(if closed { [path.to_string()].into() } else { HashSet::new() });
                let marks = CodeMarks::default();
                let (this, toggled) = (cx.entity().downgrade(), tab.clone());
                let actions = CodeActions::default()
                    .toggle(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.change_closed = if closed { None } else { Some(toggled.clone()) };
                            cx.notify();
                        });
                    })
                    .open(act_path(&self.store, |store, path| store.open_tab(PanelTab::File(path.to_string()))))
                    .media(load_media(&self.store, target), open_media(&self.store));
                let media = self.store.read(cx).right_panel.media_files.clone();
                let code = view.update(cx, |view, cx| {
                    view.element(
                        CodeSnapshot {
                            document: &document,
                            collapsed: &collapsed,
                            reveal: None,
                            lines: None,
                            marks: &marks,
                            media: &media,
                        },
                        actions,
                        window,
                        cx,
                    )
                });
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .when(truncated, |body| {
                        body.child(Self::note(
                            "The turn's changes are too long to show in full, so this file's may be cut short.",
                            cx,
                        ))
                    })
                    .child(div().flex_1().min_h_0().child(code))
                    .into_any_element()
            }
            Some(Loaded::Ready(_)) => Self::message("The turn's changes to this file can't be shown.", false, cx),
        };
        Self::surface(bar, body)
    }

    /// The agents the thread's agent has started, the ones at work first and the ones that ended
    /// folded under them, and the thread whose agent started this one.
    fn agents_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let agents = store.agents.clone();
        let parent = store.parent_thread().map(|thread| thread.id.clone());
        let shown_agent = store.right_panel.shown_agent.clone();
        let visited_agent = store.panel_tabs().visited_agent;
        let key = store.panel_target().map(|target| target.key);
        if self.agents_of != key {
            self.keep_agents_top();
            self.agents.reset(0);
            self.listed_agents.clear();
            self.agents_of = key;
            self.agents_restored = false;
        }
        let ready = !agents.is_empty();
        if agents.is_empty() && parent.is_none() {
            let text = match store.selected_bot() {
                Some(_) => "The agents this bot starts show up here.",
                None => "The agents this thread starts show up here.",
            };
            return Self::message(text, false, cx);
        }
        let said = if agents.is_empty() { StyledText::new("No agents") } else { summary(&agents, c) };
        let bar = Self::bar(
            div().flex().w_full().child(
                div()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.muted_foreground)
                    .child(said),
            ),
            cx,
        );
        let (working, ended): (Vec<AgentView>, Vec<AgentView>) = agents.into_iter().partition(|agent| !agent.previous);
        let shown = self.shows_ended.unwrap_or(working.is_empty());
        let mut entries: Vec<AgentEntry> = parent.into_iter().map(AgentEntry::Parent).collect();
        entries.extend(working.into_iter().map(|agent| AgentEntry::Agent(Box::new(agent))));
        if !ended.is_empty() {
            let failed = ended.iter().filter(|agent| agent.status == ToolStatus::Failed).count();
            entries.push(AgentEntry::Ended { count: ended.len(), failed, shown });
            if shown {
                entries.extend(ended.into_iter().map(|agent| AgentEntry::Agent(Box::new(agent))));
            }
        }
        crate::ui::relist(&self.agents, &mut self.listed_agents, entries.iter().map(AgentEntry::key).collect());
        self.agent_rows = entries.iter().map(|entry| entry.id().to_string()).collect();
        if ready && !self.agents_restored {
            self.restore_agents_top();
        }
        let (entries, store, view) = (Rc::new(entries), self.store.clone(), cx.entity().downgrade());
        let hovered = self.hovered_agent.clone();
        let list = list(self.agents.clone(), move |index, _, cx| {
            let Some(entry) = entries.get(index) else { return div().into_any_element() };
            match entry {
                AgentEntry::Parent(id) => parent_row(id, &store, cx).into_any_element(),
                AgentEntry::Ended { count, failed, shown } => {
                    let (view, shown) = (view.clone(), *shown);
                    ended_header(*count, *failed, shown, cx)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.shows_ended = Some(!shown);
                                cx.notify();
                            });
                        })
                        .into_any_element()
                }
                AgentEntry::Agent(agent) => {
                    let selected = shown_agent.as_ref() == Some(&agent.id);
                    let hovered = hovered.as_ref() == Some(&agent.id);
                    let visited = visited_agent.as_ref() == Some(&agent.id);
                    agent_row(agent, selected, hovered, &store, &view, cx)
                        .when(visited, |row| row.child(visited_outline(cx)))
                        .into_any_element()
                }
            }
        })
        .size_full()
        .px(px(8.))
        .pt(px(8. - super::ROW_MARGIN))
        .pb(px(super::END_ROOM - super::ROW_MARGIN));
        Self::surface(bar, list.into_any_element())
    }

    /// Keeps where the agents list of the thread it was last drawn for is scrolled to, once that
    /// was restored.
    fn keep_agents_top(&mut self) {
        let Some(key) = self.agents_of.clone() else { return };
        if !self.agents_restored {
            return;
        }
        let top = self.agents.logical_scroll_top();
        let Some(row) = self.agent_rows.get(top.item_ix) else { return };
        self.agents_top.insert(key, (row.clone(), top.offset_in_item));
    }

    /// Scrolls the agents list to where it was when the thread last showed it.
    fn restore_agents_top(&mut self) {
        self.agents_restored = true;
        let Some((row, offset)) = self.agents_of.as_ref().and_then(|key| self.agents_top.get(key)) else { return };
        let Some(item_ix) = self.agent_rows.iter().position(|id| id == row) else { return };
        self.agents.scroll_to(ListOffset { item_ix, offset_in_item: *offset });
    }

    /// The issues of a Linear workspace the server is connected to, or one issue of it.
    fn linear_tab(
        &mut self,
        tab: PanelTab,
        workspace: String,
        issue: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(target) = self.store.read(cx).panel_target() else {
            return div().into_any_element();
        };
        let wanted = (target.key, tab);
        let view = match &self.linear {
            Some((shown, view)) if *shown == wanted => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| LinearView::new(store, workspace, issue, target.project_id, window, cx));
                self.linear = Some((wanted, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// The issues of a Ricrac workspace the server is connected to, or one issue of it.
    fn ricrac_tab(
        &mut self,
        tab: PanelTab,
        workspace: String,
        issue: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(target) = self.store.read(cx).panel_target() else {
            return div().into_any_element();
        };
        let wanted = (target.key, tab);
        let view = match &self.ricrac {
            Some((shown, view)) if *shown == wanted => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| RicracView::new(store, workspace, issue, target.project_id, window, cx));
                self.ricrac = Some((wanted, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    fn pull_request_tab(
        &mut self,
        tab: PanelTab,
        number: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(key) = self.store.read(cx).panel_target().map(|target| target.key) else {
            return div().into_any_element();
        };
        let wanted = (key, tab);
        let view = match &self.pull_request {
            Some((shown, view)) if *shown == wanted => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| PullRequestView::new(store, number, window, cx));
                self.pull_request = Some((wanted, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// The thread's images and videos, or what a draft says it will have.
    fn media_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(thread_id) = self.store.read(cx).panel_target().and_then(|target| target.thread_id) else {
            return Self::message(media::EMPTY, false, cx);
        };
        let view = match &self.media {
            Some((shown, view)) if *shown == thread_id => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| MediaView::new(store, thread_id.clone(), cx));
                self.media = Some((thread_id, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// The thread's highlights, or what a draft says of them.
    fn highlights_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(thread_id) = self.store.read(cx).panel_target().and_then(|target| target.thread_id) else {
            return Self::message(highlights::EMPTY, false, cx);
        };
        let view = match &self.highlights {
            Some((shown, view)) if *shown == thread_id => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| HighlightsView::new(store, thread_id.clone(), cx));
                self.highlights = Some((thread_id, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// The thread's server's screen, under a bar with its name and the buttons that take it
    /// elsewhere.
    fn screen_tab(&mut self, target: &PanelTarget, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let server_id = self.store.read(cx).panel_screen_id().unwrap_or_else(|| target.server_id.clone());
        let picture = match &self.screen {
            Some(picture) if picture.read(cx).server_id() == server_id => picture.clone(),
            _ => {
                let store = self.store.clone();
                let picture = cx.new(|cx| ScreenPicture::new(store, server_id.clone(), ScreenPlace::Tab, window, cx));
                self.screen = Some(picture.clone());
                picture
            }
        };
        let store = self.store.read(cx);
        let bot = store.selected_bot();
        let own = bot.is_some_and(|bot| bot.bot.own_screen);
        let screen_text = bot.and_then(|bot| bot.screen_text.clone());
        let name = match bot.filter(|_| own) {
            Some(bot) => format!("{}'s screen", bot.bot.name),
            None => {
                store.server(Some(&target.server_id)).map_or("Server".to_string(), |server| server.short_name.clone())
            }
        };
        let locked = store.screens.shown.get(&server_id).is_some_and(|shown| shown.locked);
        let available = store.screen_unavailable(&server_id).is_none();
        let act = |run: fn(&mut Store, &mut Context<Store>)| {
            let store = self.store.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                store.update(cx, |store, cx| {
                    run(store, cx);
                    cx.notify();
                })
            }
        };
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(BAR_GAP))
            .child(icons::symbol("monitor", IconSize::Sm).text_color(c.muted_foreground))
            .child(
                div()
                    .min_w_0()
                    .pl(px(3.))
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground)
                    .truncate()
                    .child(name),
            )
            .when(locked, |content| {
                content.child(div().pl(px(6.)).child(crate::screen::picture::locked_chip(c.warning)))
            })
            .child(div().flex_1())
            .when(available, |content| {
                content
                    .when(crate::screen::window::can_pop_out(window), |content| {
                        content.child(
                            ActionButton::icon("screen-pop-out", "square-arrow-out-up-right", "Pop out")
                                .on_click(act(|store, cx| store.pop_out_screen(ScreenPlace::Tab, cx))),
                        )
                    })
                    .when(!own, |content| {
                        content.child(
                            ActionButton::icon("screen-float", "picture-in-picture-2", "Float")
                                .on_click(act(|store, _| store.float_screen())),
                        )
                    })
                    .child(
                        ActionButton::icon("screen-full-screen", "expand", "Full screen")
                            .on_click(act(|store, _| store.open_full_screen())),
                    )
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(Self::bar(content, cx))
            .child(div().relative().flex_1().min_h_0().child(picture).when_some(screen_text, |area, text| {
                area.child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(8.))
                        .child(Chip::new(text).icon("mouse-pointer-2").tone(c.primary).compact(true)),
                )
            }))
            .into_any_element()
    }

    /// A file or a change a chat shows in place of its Files tab, or a group chat's Members tab.
    fn chat_detail_surface(&mut self, detail: &PanelDetail, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        if let Some(reason) = store.panel_unavailable() {
            return Self::message(reason, false, cx);
        }
        let Some(target) = store.detail_target(detail) else {
            return Self::message("This bot is no longer on your server.", false, cx);
        };
        let owner = store.selected_group().map(|_| target.name.clone());
        let back = Some(PanelBack::new(&store.detail_home(), owner));
        match &detail.tab {
            PanelTab::File(path) => self.file_surface(&target, path, back, window, cx),
            PanelTab::Change { turn, path } => self.change_surface(&target, turn, path, back, window, cx),
            _ => Self::message("This can't be shown here.", false, cx),
        }
    }

    /// What a bot's or a group chat's own tabs show, when one of them is open.
    fn chat_surface(&mut self, active: Option<&PanelTab>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        match (active?, store.selected_bot(), store.selected_group()) {
            (PanelTab::Pages, Some(bot), _) => Some(super::bot::pages_surface(bot, &self.store, cx)),
            (PanelTab::Routines, Some(bot), _) => Some(super::bot::routines_surface(bot, &self.store, cx)),
            (PanelTab::Members, _, Some(group)) => Some(super::bot::members_surface(group, &self.store, cx)),
            (PanelTab::Memory, Some(bot), _) => {
                let bot_id = bot.bot.id.clone();
                let store = self.store.clone();
                let view = self
                    .memories
                    .entry(bot_id.clone())
                    .or_insert_with(|| cx.new(|cx| super::bot::MemoryView::new(store, bot_id, cx)))
                    .clone();
                Some(div().size_full().child(view).into_any_element())
            }
            _ => None,
        }
    }

    /// Lets go of the screen tab's picture once the tab doesn't show, which stops the screen
    /// unless another place shows it.
    fn follow_screen(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let shows = store.right_panel.is_open && store.panel_tabs().active == Some(PanelTab::Screen);
        let server_id = store.panel_screen_id().filter(|_| shows);
        if self.screen.as_ref().is_some_and(|picture| Some(picture.read(cx).server_id()) != server_id.as_deref()) {
            self.screen = None;
        }
    }

    /// Has the memory tab read the bot's memory again when it changes while it shows, and as it
    /// shows again.
    fn follow_memory(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let shown = store
            .selected_bot()
            .map(|bot| bot.bot.id.clone())
            .filter(|_| store.right_panel.is_open && store.panel_tabs().active == Some(PanelTab::Memory))
            .filter(|_| store.shown_detail().is_none());
        let again = shown != self.memory_shown;
        self.memory_shown = shown.clone();
        let Some(memory) = shown.and_then(|bot_id| self.memories.get(&bot_id).cloned()) else { return };
        memory.update(cx, |view, cx| if again { view.revalidate(cx) } else { view.follow_changes(cx) });
    }

    /// Lets go of the terminal once its tab doesn't show in an open panel, which stops it being sent.
    fn follow_terminal(&mut self, cx: &App) {
        let store = self.store.read(cx);
        let active = store.panel_tabs().active.filter(|_| store.right_panel.is_open);
        let terminal = active.as_ref().and_then(PanelTab::terminal);
        if self.terminal.as_ref().is_some_and(|view| Some(view.read(cx).terminal_id()) != terminal) {
            self.terminal = None;
        }
    }

    /// The terminal the tab shows, which takes the keys once clicked.
    fn terminal_tab(&mut self, terminal_id: String, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let view = match &self.terminal {
            Some(view) if view.read(cx).terminal_id() == terminal_id => view.clone(),
            _ => {
                let store = self.store.clone();
                let takes_keyboard = store.update(cx, |store, _| store.takes_keyboard(&terminal_id));
                let view = cx.new(|cx| TerminalView::new(store, terminal_id, window, cx));
                if takes_keyboard {
                    view.update(cx, |view, cx| view.focus(window, cx));
                }
                self.terminal = Some(view.clone());
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// The side chat the tab shows, with its transcript and its composer.
    fn side_chat_tab(&mut self, thread_id: String, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let view = match &self.side_chat {
            Some(view) if view.read(cx).thread_id() == thread_id => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| SideChatView::new(store, thread_id, window, cx));
                self.side_chat = Some(view.clone());
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    fn pull_request_list_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.clone();
        let view = self
            .pull_request_list
            .get_or_insert_with(|| cx.new(|cx| PullRequestListView::new(store, window, cx)))
            .clone();
        div().size_full().child(view).into_any_element()
    }

    fn actions_list_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.clone();
        let view =
            self.actions_list.get_or_insert_with(|| cx.new(|cx| ActionsListView::new(store, window, cx))).clone();
        div().size_full().child(view).into_any_element()
    }

    fn action_run_tab(&mut self, tab: PanelTab, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.store.read(cx).panel_target().map(|target| target.key) else {
            return div().into_any_element();
        };
        let wanted = (key, tab);
        let view = match &self.action_run {
            Some((shown, view)) if *shown == wanted => view.clone(),
            _ => {
                let store = self.store.clone();
                let view = cx.new(|cx| ActionRunView::new(store, id, cx));
                self.action_run = Some((wanted, view.clone()));
                view
            }
        };
        div().size_full().child(view).into_any_element()
    }

    /// Lets go of what the tabs that aren't shown kept, as the Mac's views go once another tab
    /// is shown: their drafts, their editors and what was closed in them.
    fn prune_tabs(&mut self, cx: &App) {
        let store = self.store.read(cx);
        let active = store.panel_target().map(|target| target.key).zip(store.panel_tabs().active);
        let shown = |tab: &TabOf| Some(tab) == active.as_ref();
        if !self.pull_request.as_ref().is_some_and(|(tab, _)| shown(tab)) {
            self.pull_request = None;
        }
        if !self.linear.as_ref().is_some_and(|(tab, _)| shown(tab)) {
            self.linear = None;
        }
        if !self.ricrac.as_ref().is_some_and(|(tab, _)| shown(tab)) {
            self.ricrac = None;
        }
        if !self.action_run.as_ref().is_some_and(|(tab, _)| shown(tab)) {
            self.action_run = None;
        }
        let active = active.map(|(_, tab)| tab);
        self.follow_terminal(cx);
        if active != Some(PanelTab::PullRequests) {
            self.pull_request_list = None;
        }
        if active != Some(PanelTab::Actions) {
            self.actions_list = None;
        }
        if active != Some(PanelTab::Media) {
            self.media = None;
        }
        if active != Some(PanelTab::Highlights) {
            self.highlights = None;
        }
        self.memories.retain(|bot_id, _| store.bot(bot_id).is_some());
        let side_chat = active.as_ref().and_then(PanelTab::side_chat);
        if self.side_chat.as_ref().is_some_and(|view| Some(view.read(cx).thread_id()) != side_chat) {
            self.side_chat = None;
        }
        if self.change_closed.is_some() && self.change_closed != store.shown_panel_tab() {
            self.change_closed = None;
        }
    }

    fn linear_surface(&mut self, target: &PanelTarget, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        if let Some(reason) = store.linear_unavailable() {
            return Self::message(reason, false, cx);
        }
        if !store.linear.connected(&target.server_id).is_empty() {
            return self.linear_tab(PanelTab::Linear, String::new(), None, window, cx);
        }
        let trigger = Trigger { target: target.clone(), scope: None, path: None, version: 0, asked: 0 };
        let read_id = target.server_id.clone();
        self.follow("linear", trigger, move |store| store.linear_read(&read_id), cx);
        let store = self.store.read(cx);
        let server_id = target.server_id.clone();
        let connecting = store.linear.connecting.as_deref() == Some(&target.server_id);
        let error = store.linear.error.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(super::EMPTY_PADDING))
            .child(
                div()
                    .max_w(px(320.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(16.))
                    .child(icons::symbol("linear", IconSize::Display).text_color(c.foreground))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(TextSize::Lg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.foreground)
                                    .child("Connect Linear"),
                            )
                            .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).text_center().child(
                                "See your issues and hand them to your agents. The connection is kept on your server.",
                            )),
                    )
                    .child(
                        ActionButton::new("connect-linear", "Connect Linear")
                            .variant(Variant::Primary)
                            .pending(connecting)
                            .on_click(act(&self.store, move |store, _| store.linear_connect(&server_id))),
                    )
                    .when_some(error, |prompt, error| {
                        prompt.child(
                            div().w_full().text_size(TextSize::Xs).text_color(c.destructive).text_center().child(error),
                        )
                    }),
            )
            .into_any_element()
    }

    fn ricrac_surface(&mut self, target: &PanelTarget, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        if let Some(reason) = store.ricrac_unavailable() {
            return Self::message(reason, false, cx);
        }
        if !store.ricrac.connected(&target.server_id).is_empty() {
            return self.ricrac_tab(PanelTab::Ricrac, String::new(), None, window, cx);
        }
        let trigger = Trigger { target: target.clone(), scope: None, path: None, version: 0, asked: 0 };
        let read_id = target.server_id.clone();
        self.follow("ricrac", trigger, move |store| store.ricrac_read(&read_id), cx);
        let store = self.store.read(cx);
        let server_id = target.server_id.clone();
        let connecting = store.ricrac.connecting.as_deref() == Some(&target.server_id);
        let error = store.ricrac.error.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(super::EMPTY_PADDING))
            .child(
                div()
                    .max_w(px(320.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(16.))
                    .child(icons::symbol("ricrac", IconSize::Display).text_color(c.foreground))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(TextSize::Lg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.foreground)
                                    .child("Connect Ricrac"),
                            )
                            .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).text_center().child(
                                "See your issues and hand them to your agents. The connection is kept on your server.",
                            )),
                    )
                    .child(
                        ActionButton::new("connect-ricrac", "Connect Ricrac")
                            .variant(Variant::Primary)
                            .pending(connecting)
                            .on_click(act(&self.store, move |store, _| store.ricrac_connect(&server_id))),
                    )
                    .when_some(error, |prompt, error| {
                        prompt.child(
                            div().w_full().text_size(TextSize::Xs).text_color(c.destructive).text_center().child(error),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// A file or a folder of the files tab: a folder opens and closes, a file opens in a tab.
fn file_row(node: &FileNode, store: &Entity<Store>, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("node-{}", node.path).into();
    let (path, folder, copy) = (node.path.clone(), node.folder, node.path.clone());
    div()
        .id(SharedString::from(format!("file-{}", node.path)))
        .group(group.clone())
        .relative()
        .w_full()
        .h(px(26.))
        .pl(px(12. + node.depth as f32 * 14.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(light(group, Radius::SM, edges(0., 6., 0., 6.), false, cx))
        .child(div().relative().w(px(IconSize::Xs.side())).flex().justify_center().when(node.folder, |chevron| {
            chevron.child(
                icons::symbol(if node.open { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                    .text_color(c.muted_stronger_foreground),
            )
        }))
        .child(
            div().relative().w(px(IconSize::Sm.side())).flex().justify_center().child(
                icons::symbol(if node.folder { "folder" } else { file_symbol(&node.path) }, IconSize::Sm)
                    .text_color(if node.ignored { c.muted_strongest_foreground } else { c.muted_foreground }),
            ),
        )
        .child(
            crate::ui::middle_truncated(node.name.clone())
                .relative()
                .text_size(TextSize::Xs)
                .text_color(if node.ignored { c.muted_strongest_foreground } else { c.foreground }),
        )
        .on_click(act(store, move |store, _| {
            if folder {
                store.toggle_folder(&path);
            } else {
                store.open_tab(PanelTab::File(path.clone()));
            }
        }))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let path = copy.clone();
            Menu::new()
                .item("Copy Path", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.clone())))
                .show(event.position, window, cx);
        })
}

/// Fetches the file of an image or a video a code view is to draw.
fn load_media(
    store: &Entity<Store>,
    target: &PanelTarget,
) -> impl Fn(&str, &CodeMedia, &mut Window, &mut App) + 'static {
    let (store, target) = (store.clone(), target.clone());
    move |path, media, _, cx| {
        store.update(cx, |store, cx| {
            store.load_media(path, media, &target);
            cx.notify();
        })
    }
}

/// Opens an image or a video a code view shows in the viewer.
fn open_media(store: &Entity<Store>) -> impl Fn(&str, &CodeMedia, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |path, media, _, cx| {
        store.update(cx, |store, cx| {
            store.view_diff_media(path, media);
            cx.notify();
        })
    }
}

/// Runs something on the store with the line a code view's click was on.
fn act_line(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, crate::panel::code_view::CommentedLine) + 'static,
) -> impl Fn(crate::panel::code_view::CommentedLine, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |line, _, cx| {
        store.update(cx, |store, cx| {
            run(store, line);
            cx.notify();
        })
    }
}

/// Runs something on the store with the path a code view's click was on.
fn act_path(
    store: &Entity<Store>,
    run: impl Fn(&mut Store, &str) + 'static,
) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |path, _, cx| {
        store.update(cx, |store, cx| {
            run(store, path);
            cx.notify();
        })
    }
}

/// A row of the agents tab.
enum AgentEntry {
    /// The thread whose agent started this one.
    Parent(String),
    Agent(Box<AgentView>),
    /// Over the agents that ended, which it folds.
    Ended {
        count: usize,
        failed: usize,
        shown: bool,
    },
}

impl AgentEntry {
    /// The row, whatever it shows.
    fn id(&self) -> &str {
        match self {
            Self::Parent(_) => "parent",
            Self::Ended { .. } => "ended",
            Self::Agent(agent) => &agent.id,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Parent(id) => format!("parent:{id}"),
            Self::Ended { count, failed, shown } => format!("ended:{count}:{failed}:{shown}"),
            Self::Agent(agent) => format!(
                "agent:{}:{}:{:?}:{:?}:{:?}:{}:{:?}:{}:{}:{}:{}:{}",
                agent.id,
                agent.title,
                agent.status,
                agent.state,
                agent.agent,
                agent.label,
                agent.kind,
                agent.detail,
                agent.facts().unwrap_or_default(),
                agent.gateway,
                agent.pinned,
                agent.parent.is_some()
            ),
        }
    }
}

/// The thread whose agent started this one, which a click opens.
fn parent_row(id: &str, store: &Entity<Store>, cx: &App) -> Div {
    let c = colors(cx);
    let group: SharedString = format!("agents-parent-{id}").into();
    let id = id.to_string();
    div().pb(px(4.)).child(
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .px(px(10.))
            .py(px(super::ROW_MARGIN))
            .h(px(ControlSize::Regular.height() + 2. * super::ROW_MARGIN))
            .child(light(group, Radius::MD, edges(super::ROW_MARGIN, 0., super::ROW_MARGIN, 0.), false, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(IconSize::Md.side()))
                            .flex()
                            .justify_center()
                            .child(icons::symbol("corner-left-up", IconSize::Md).text_color(c.foreground)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(TextSize::Sm)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .truncate()
                            .child("Go Back to Parent Thread"),
                    ),
            )
            .on_click(act(store, move |store, cx| store.open_started_thread(&id, cx))),
    )
}

/// Over the agents that ended: how many, and how many of them failed. A click folds them.
fn ended_header(count: usize, failed: usize, shown: bool, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = "agents-ended".into();
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .mt(px(6.))
        .px(px(10.))
        .py(px(super::ROW_MARGIN))
        .child(light(group, Radius::MD, edges(super::ROW_MARGIN, 0., super::ROW_MARGIN, 0.), false, cx))
        .child(
            div()
                .relative()
                .h(px(ControlSize::Regular.height()))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(TextSize::Xs)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c.foreground).child("Previous Agents"))
                .child(div().text_color(c.muted_stronger_foreground).child(count.to_string()))
                .when(failed > 0, |line| line.child(div().text_color(c.destructive).child(format!("{failed} failed"))))
                .child(div().flex_1().min_w(px(6.)))
                .child(
                    icons::symbol(if shown { "chevron-down" } else { "chevron-right" }, IconSize::Xs)
                        .text_color(c.muted_stronger_foreground),
                ),
        )
}

/// Around the agent opened last, inset as the row's light is.
fn visited_outline(cx: &App) -> Div {
    let color = Surface::Background.layer(Layer::ControlLit, colors(cx));
    div().absolute().top(px(super::ROW_MARGIN)).bottom(px(super::ROW_MARGIN)).left_0().right_0().child(dashed_outline(
        Radius::MD,
        [4., 3.],
        color,
    ))
}

/// An agent the thread's agent started: how it is doing, what it is doing or said last, and what
/// it runs on and has spent. A click opens its thread, or what it did in the thread's place. One
/// that works in a thread of its own can be stopped from here.
fn agent_row(
    agent: &AgentView,
    selected: bool,
    hovered: bool,
    store: &Entity<Store>,
    view: &WeakEntity<RightPanelView>,
    cx: &App,
) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("agent-{}", agent.id).into();
    let stoppable = agent.working() && agent.thread_id.is_some();
    let open = {
        let (id, thread, server_id) = (agent.id.clone(), agent.thread_id.clone(), agent.server_id.clone());
        let bot = agent.bot.as_ref().map(|bot| bot.bot_id.clone());
        move |store: &mut Store, cx: &mut Context<Store>| {
            store.visit_agent(id.clone());
            if let Some(bot_id) = &bot {
                return store.open_bot_of_agent(server_id.as_deref(), bot_id, cx);
            }
            match (&thread, &server_id) {
                (Some(thread), Some(server_id)) => store.open_thread_on(server_id, thread, cx),
                (Some(thread), None) => store.open_started_thread(thread, cx),
                (None, _) => store.show_agent(id.clone(), cx),
            }
        }
    };
    let stop = {
        let thread = agent.thread_id.clone();
        move |store: &mut Store, cx: &mut Context<Store>| {
            if let Some(thread) = &thread {
                store.stop_thread_id(thread, cx);
            }
        }
    };
    let (hover_view, hover_id) = (view.clone(), agent.id.clone());
    let menu_store = store.clone();
    let (menu_open, menu_stop) = (open.clone(), stop.clone());
    let menu_title = match (&agent.bot, &agent.thread_id) {
        (Some(_), _) => "Open Chat",
        (None, None) => "Show What It Did",
        (None, Some(_)) => "Open Thread",
    };
    // The stop button is as far from the row's top as the title's line is.
    let stop_top = 8. - (ControlSize::Small.height() - 18.) / 2. + super::ROW_MARGIN;
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .px(px(10.))
        .py(px(8. + super::ROW_MARGIN))
        // An agent that another agent started stands in from it.
        .when(agent.parent.is_some(), |row| row.pl(px(28.)))
        .child(light(group, Radius::MD, edges(super::ROW_MARGIN, 0., super::ROW_MARGIN, 0.), selected, cx))
        .child(
            div()
                .relative()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(AgentAvatar::new(agent.agent).state(agent.state).bot(agent.bot.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(TextSize::Sm)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(c.foreground)
                                        .truncate()
                                        .child(agent.title.clone()),
                                )
                                .when_some(agent.kind.clone(), |line, kind| {
                                    line.child(
                                        div()
                                            .min_w_0()
                                            .text_size(TextSize::Xs)
                                            .text_color(c.muted_foreground)
                                            .truncate()
                                            .child(kind),
                                    )
                                })
                                .when(agent.state.flagged(), |line| {
                                    line.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(TextSize::Xs)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(state_color(agent.state, c))
                                            .child(agent.label.clone()),
                                    )
                                })
                                .child(div().flex_1().min_w(px(6.)))
                                .child(
                                    div()
                                        .when(hovered && stoppable, |time| time.opacity(0.))
                                        .child(agent_time(agent, cx)),
                                ),
                        )
                        // Always one line, so that a row keeps its height as what its agent does changes.
                        .child(
                            div()
                                .h(px(16.))
                                .text_size(TextSize::Xs)
                                .line_height(px(16.))
                                .text_color(if agent.status == ToolStatus::Failed {
                                    c.destructive
                                } else {
                                    c.muted_foreground
                                })
                                .truncate()
                                .child(agent.detail.clone()),
                        )
                        .when(agent.facts().is_some(), |text| {
                            let runs_on = agent.runs_on();
                            let usage = agent.usage().unwrap_or_default();
                            let mark = GatewayMark::of(agent.gateway && runs_on.is_some(), agent.pinned);
                            text.child(
                                crate::ui::proxied_line(&runs_on.unwrap_or_default(), mark, &usage, TextSize::Xs)
                                    .text_color(c.muted_stronger_foreground),
                            )
                        }),
                ),
        )
        .when(hovered && stoppable, |row| {
            row.child(
                div().absolute().top(px(stop_top)).right(px(6.)).child(
                    ActionButton::icon(
                        SharedString::from(format!("stop-agent-{}", agent.id)),
                        "circle-stop",
                        format!("Stop {}", agent.title),
                    )
                    .small()
                    .row(Some(if selected { Layer::RowSelected } else { Layer::Row }))
                    .on_click(act(store, stop.clone())),
                ),
            )
        })
        .on_hover(move |hovering, _, cx| {
            let id = hover_id.clone();
            let _ = hover_view.update(cx, |view, cx| {
                let hovered =
                    if *hovering { Some(id) } else { view.hovered_agent.clone().filter(|other| *other != id) };
                if view.hovered_agent != hovered {
                    view.hovered_agent = hovered;
                    cx.notify();
                }
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let mut menu = Menu::new().item(menu_title, choose(&menu_store, menu_open.clone()));
            if stoppable {
                menu = menu.item("Stop Agent", choose(&menu_store, menu_stop.clone()));
            }
            menu.show(event.position, window, cx);
        })
        .on_click(act(store, open))
}

/// How long the agent has worked so far, or worked in all.
pub fn agent_time(agent: &AgentView, cx: &App) -> AnyElement {
    let c = colors(cx);
    let time = |text: String, color: Hsla| {
        div()
            .flex_shrink_0()
            .text_size(TextSize::Xs)
            .font_weight(FontWeight::MEDIUM)
            .font_features(crate::ui::tabular_numbers())
            .text_color(color)
            .child(text)
            .into_any_element()
    };
    if agent.working() && agent.state != AgentState::Limited {
        return time(elapsed(agent.started_at), c.process);
    }
    match agent.duration_ms {
        Some(milliseconds) => time(duration(milliseconds), c.muted_stronger_foreground),
        None => div().into_any_element(),
    }
}

/// "1 waiting · 2 working · 1 done · $4.20", leaving out what there is none of, each count
/// in its state's colour.
fn summary(agents: &[AgentView], c: &Colors) -> StyledText {
    let count = |state: AgentState| agents.iter().filter(|agent| agent.state == state).count();
    let spent: Vec<f64> = agents.iter().filter_map(|agent| agent.cost_usd).collect();
    let total = (!spent.is_empty()).then(|| (crate::format::usd(spent.iter().sum()), None));
    let parts = [
        (AgentState::Waiting, "waiting"),
        (AgentState::Working, "working"),
        (AgentState::Limited, "limited"),
        (AgentState::Done, "done"),
        (AgentState::Failed, "failed"),
        (AgentState::Stopped, "stopped"),
    ]
    .into_iter()
    .filter(|(state, _)| count(*state) > 0)
    .map(|(state, word)| (format!("{} {word}", count(state)), Some(state)))
    .chain(total);
    let (mut text, mut highlights) = (String::new(), Vec::new());
    let tint = |color| HighlightStyle { color: Some(color), ..Default::default() };
    for (index, (part, state)) in parts.enumerate() {
        if index > 0 {
            highlights.push((text.len()..text.len() + " · ".len(), tint(c.muted_stronger_foreground)));
            text.push_str(" · ");
        }
        if let Some(state) = state {
            highlights
                .push((text.len()..text.len() + part.len(), tint(crate::ui::agent_avatar::state_color(state, c))));
        }
        text.push_str(&part);
    }
    StyledText::new(text).with_highlights(highlights)
}

impl Render for RightPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        self.prune_tabs(cx);
        ZoomableImage::take_keys(None, cx);
        let line_comment = line_comment::follow(&mut self.line_comment, &self.store, window, cx);
        let store = self.store.read(cx);
        let target = store.panel_target();
        let active = store.panel_tabs().active;
        let unavailable = if active.as_ref().is_some_and(PanelTab::looks_in_folder) {
            store.folder_unavailable()
        } else {
            store.panel_unavailable()
        };
        // The agents, the side chats and the media are the thread's own, kept with it, so they show
        // while the server is away too.
        let side_chat = active.as_ref().and_then(PanelTab::side_chat).map(str::to_string);
        let detail = store.shown_detail();
        // The bot's chat itself shows through, laid out where the panel is.
        let chat = active == Some(PanelTab::Chat);
        let content: AnyElement = if chat {
            div().into_any_element()
        } else if active == Some(PanelTab::Agents) && target.is_some() {
            self.agents_surface(cx)
        } else if active == Some(PanelTab::Media) && target.is_some() {
            self.media_tab(cx)
        } else if active == Some(PanelTab::Highlights) && target.is_some() {
            self.highlights_tab(cx)
        } else if let Some(target) = target.as_ref().filter(|_| active == Some(PanelTab::Screen)) {
            self.screen_tab(target, window, cx)
        } else if let Some(thread_id) = side_chat.filter(|_| target.is_some()) {
            self.side_chat_tab(thread_id, window, cx)
        } else if let Some(detail) = detail {
            self.chat_detail_surface(&detail, window, cx)
        } else if let Some(content) = self.chat_surface(active.as_ref(), cx) {
            content
        } else if let Some(reason) = unavailable {
            Self::message(reason, false, cx)
        } else if let Some(target) = target {
            match active {
                Some(PanelTab::Diff) => self.diff_surface(&target, window, cx),
                Some(PanelTab::Files) => self.files_surface(&target, cx),
                Some(PanelTab::File(path)) => self.file_surface(&target, &path, None, window, cx),
                Some(PanelTab::Change { turn, path }) => self.change_surface(&target, &turn, &path, None, window, cx),
                Some(PanelTab::Agents) => self.agents_surface(cx),
                Some(PanelTab::Media) => self.media_tab(cx),
                Some(PanelTab::Highlights) => self.highlights_tab(cx),
                Some(PanelTab::Screen) => self.screen_tab(&target, window, cx),
                Some(PanelTab::Memory | PanelTab::Routines | PanelTab::Pages | PanelTab::Chat) => {
                    Self::message("Only a bot has these.", false, cx)
                }
                Some(PanelTab::Members) => Self::message("Only a group chat has members.", false, cx),
                Some(tab @ PanelTab::PullRequest) => self.pull_request_tab(tab, None, window, cx),
                Some(tab @ PanelTab::PullRequestNumber(number)) => self.pull_request_tab(tab, Some(number), window, cx),
                Some(PanelTab::PullRequests) => self.pull_request_list_tab(window, cx),
                Some(PanelTab::Actions) => self.actions_list_tab(window, cx),
                Some(tab @ PanelTab::ActionRun { id, .. }) => self.action_run_tab(tab, id, cx),
                Some(PanelTab::Linear) => self.linear_surface(&target, window, cx),
                Some(tab @ PanelTab::LinearIssue { .. }) => {
                    let PanelTab::LinearIssue { workspace, id, .. } = tab.clone() else { unreachable!() };
                    self.linear_tab(tab, workspace, Some(id), window, cx)
                }
                Some(PanelTab::Ricrac) => self.ricrac_surface(&target, window, cx),
                Some(tab @ PanelTab::RicracIssue { .. }) => {
                    let PanelTab::RicracIssue { workspace, id, .. } = tab.clone() else { unreachable!() };
                    self.ricrac_tab(tab, workspace, Some(id), window, cx)
                }
                Some(PanelTab::Terminal(terminal_id)) if !terminal_id.is_empty() => {
                    self.terminal_tab(terminal_id, window, cx)
                }
                Some(PanelTab::Blank(_) | PanelTab::SideChat(_) | PanelTab::Terminal(_)) | None => {
                    self.launcher(&target, window, cx)
                }
            }
        } else {
            div().into_any_element()
        };
        div()
            .key_context(KEY_CONTEXT)
            .size_full()
            .relative()
            .when(!chat, |panel| panel.bg(c.background))
            .children(line_comment)
            .child(
                div()
                    .size_full()
                    .pt(px(theme::TOP_BAR))
                    .flex()
                    .flex_col()
                    .child(crate::ui::divider(cx))
                    .child(div().flex_1().min_h_0().child(content)),
            )
            .child(self.tab_strip(window, cx))
    }
}
