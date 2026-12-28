//! The awake bots and group chats at the top, then the drafts and every active thread on every
//! server, each under its line while both are there, with the working, the snoozed and the
//! archived ones in the same list under their lines, held at its bottom while everything fits; the
//! servers on a shelf under it, and the way to the settings and the usage under them: the Mac app's
//! `SidebarView.swift`. While it searches, it is one flat list of what was found.

mod bots;
mod card;
mod dictation;
mod drag;
pub mod footer;
mod list;
mod rows;
mod search;
mod shelves;
mod stats;
mod update_by_hand;
mod updates;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Section;

pub use self::footer::SidebarFooter;
use self::list::{Layout, RecycledList, place};
use self::rows::{EMPTY_LINE_HEIGHT, LIST_DIVIDER, THREAD_ROW_HEIGHT};
use self::search::RESULT_ROW_HEIGHT;
/// An awake bot's or group chat's row: as tall as what the search finds.
const CHAT_ROW_HEIGHT: f32 = RESULT_ROW_HEIGHT;
pub use self::bots::chat_menu;
pub use self::card::{Work, bot_lines, bot_routine, routine_line, work_lines};
pub use self::stats::{CHIP_WIDTH as STATS_CHIP_WIDTH, mark_symbol, show_stats, stats_card};
pub use self::update_by_hand::UpdateByHandSheet;
pub use self::updates::{AppUpdateRow, ServerUpdateStatus};
use crate::models::{Server, ThreadInfo};
use crate::store::settings::SettingsSection;
use crate::store::{
    ComposerScope, CustomSnooze, ListedDraft, PanelPage, SearchResult, Selection, SidebarList, Store, UndoNotice,
};
use crate::theme::{self, ControlSize, Layer, colors};
use crate::thread::prompts::ThreadPrompts;
use crate::ui::menu::Menu;
use crate::ui::{ActionButton, InputField, InputVariant, Reorder, divider, edges};

/// The space between the rows' highlights, and around each one: it looks empty but is the row's.
const ROW_GAP: f32 = 2.;
/// How far the rows' highlights stay from the sidebar's edges: every row of the list, the search
/// over it and the lines under it take it.
pub const ROW_INSET: f32 = 8.;
/// How far a row's content stays from its highlight's sides.
pub const ROW_PADDING: f32 = 8.;
/// How far everything the sidebar shows stays from its sides, a row's content as well as a line's.
const SIDEBAR_EDGE: f32 = ROW_INSET + ROW_PADDING;
/// How far a line's button reaches past the rows' edge, to look in line with it.
const BUTTON_OUTSET: f32 = 4.;
/// The height of a row of one line.
pub const DONE_ROW_HEIGHT: f32 = ControlSize::Regular.height();
/// The least the gap over the sections takes, when the list is fuller than its room.
const GAP_LEAST: f32 = LIST_DIVIDER;
/// How far a row's lines stand from its highlight's top and bottom.
const TOP_PADDING: f32 = 5.;
const BOTTOM_PADDING: f32 = 7.;
const FIRST_LINE_HEIGHT: f32 = 22.;
const TITLE_HEIGHT: f32 = 16.;
/// The search field's line above the list.
const HEADER_HEIGHT: f32 = 2. + ControlSize::Regular.height() + 6.;

fn row_margin() -> Edges<f32> {
    edges(ROW_GAP / 2., ROW_INSET, ROW_GAP / 2., ROW_INSET)
}

/// A button on a row's first line is as far from the row's top as from its side, its corners
/// concentric with the row's.
const BUTTON_INSET: f32 = theme::Radius::MD - ControlSize::Small.radius();
/// How far a small button in the middle of a row's first line would stand from the row's top. Key
/// caps end as far from the side.
const LINE_INSET: f32 = TOP_PADDING + (FIRST_LINE_HEIGHT - ControlSize::Small.height()) / 2.;

/// Stands a button at the end of a row's first line, `BUTTON_INSET` from the row's top and side, on
/// a line `lowered` below where a thread's row has it.
fn first_line_button(button: impl IntoElement, lowered: f32) -> Div {
    div().relative().top(px(BUTTON_INSET - LINE_INSET - lowered)).mr(px(BUTTON_INSET - ROW_PADDING)).child(button)
}

/// The times to snooze a thread until, as the core offers them when the menu opens, then the ways to
/// pick another and to change their times.
fn snooze_menu(store: &Entity<Store>, thread_id: &str, cx: &App) -> Menu {
    let menu = store.read(cx).snooze_menu().into_iter().fold(Menu::new(), |menu, section| {
        let menu = section.into_iter().fold(menu, |menu, (choice, title)| {
            let (store, id) = (store.clone(), thread_id.to_string());
            menu.item(title, move |_, cx| {
                store.update(cx, |store, cx| {
                    store.snooze_until_choice(std::slice::from_ref(&id), &choice, true, cx);
                    cx.notify();
                })
            })
        });
        menu.separator()
    });
    let (custom, edit, id) = (store.clone(), store.clone(), thread_id.to_string());
    menu.item("Custom", move |_, cx| {
        custom.update(cx, |store, cx| {
            store.open_panel(PanelPage::Snooze(CustomSnooze { thread_ids: vec![id.clone()], from_sidebar: true }));
            cx.notify();
        })
    })
    .item("Edit", move |_, cx| {
        edit.update(cx, |store, cx| {
            store.open_settings_lit(SettingsSection::General, "snooze", cx);
            cx.notify();
        })
    })
}

/// What a thread's menu offers: archiving it or bringing it back, snoozing or waking it and
/// renaming it, then deleting it. A removed server's thread can only be deleted, and one being
/// deleted has none.
pub fn thread_menu(store: &Entity<Store>, prompts: &Entity<ThreadPrompts>, thread_id: &str, cx: &App) -> Option<Menu> {
    let state = store.read(cx);
    let thread = state.threads.get(thread_id).filter(|thread| !thread.deleting)?;
    if thread.is_chat() {
        return chat_menu(store, thread_id, cx);
    }
    if state.on_removed_server(thread) {
        let (delete, id) = (prompts.downgrade(), thread_id.to_string());
        return Some(Menu::new().item("Delete", move |_, cx| {
            let _ = delete.update(cx, |prompts, cx| prompts.delete(id.clone(), cx));
        }));
    }
    let (archived, unfinished, snoozed) =
        (thread.is_archived(), thread.unfinished(), thread.section == Section::Snoozed);
    let snoozes = state.snoozes(thread);
    let (handle, id) = (store.clone(), thread_id.to_string());
    let menu = if archived {
        Menu::new().item("Unarchive", move |_, cx| {
            handle.update(cx, |store, cx| {
                store.set_archived(std::slice::from_ref(&id), false, false, cx);
                cx.notify();
            })
        })
    } else {
        Menu::new().item_if(!unfinished, "Archive", move |_, cx| {
            handle.update(cx, |store, cx| {
                store.set_archived(std::slice::from_ref(&id), true, true, cx);
                cx.notify();
            })
        })
    };
    let menu = if snoozed {
        let (store, id) = (store.clone(), thread_id.to_string());
        menu.item("Wake", move |_, cx| {
            store.update(cx, |store, cx| {
                store.wake(std::slice::from_ref(&id));
                cx.notify();
            })
        })
    } else if snoozes {
        menu.submenu("Snooze", snooze_menu(store, thread_id, cx))
    } else {
        menu
    };
    let (fork, merge) = (store.clone(), store.clone());
    let (fork_id, merge_id) = (thread_id.to_string(), thread_id.to_string());
    let menu = menu
        .when(thread.can_fork(), |menu| {
            menu.item("Fork", move |_, cx| fork.update(cx, |store, _| store.fork(&fork_id, None)))
        })
        .when(thread.merges_into.is_some(), |menu| {
            menu.item("Merge Back", move |_, cx| merge.update(cx, |store, _| store.merge_back(&merge_id)))
        });
    let (rename, delete) = (prompts.downgrade(), prompts.downgrade());
    let (rename_id, delete_id) = (thread_id.to_string(), thread_id.to_string());
    let targets = state.move_targets(thread);
    let idle = !unfinished;
    let menu = menu
        .item("Rename", move |window, cx| {
            let _ = rename.update(cx, |prompts, cx| prompts.rename(rename_id.clone(), window, cx));
        })
        .when(!targets.is_empty(), |menu| menu.submenu("Move to Server", move_menu(store, thread_id, &targets, idle)));
    let menu = project_moves(menu, store, state, thread).separator().item("Delete", move |_, cx| {
        let _ = delete.update(cx, |prompts, cx| prompts.delete(delete_id.clone(), cx));
    });
    Some(menu)
}

/// Moving a thread between its server's projects: for one without a project, making its folder a
/// project or moving it to one; for a project's, going on without one. Only while its agents rest.
fn project_moves(menu: Menu, store: &Entity<Store>, state: &Store, thread: &ThreadInfo) -> Menu {
    if !state.moves_between_projects(thread) {
        return menu;
    }
    let Some(project) = state.project(Some(&thread.project_id)) else { return menu };
    let idle = !thread.unfinished();
    let act = |action: fn(&mut Store, &str)| {
        let (store, id) = (store.clone(), thread.id.clone());
        move |_: &mut Window, cx: &mut App| {
            store.update(cx, |store, cx| {
                action(store, &id);
                cx.notify();
            })
        }
    };
    if !project.no_project {
        return menu.item_if(idle, "Continue Without Project", act(Store::continue_without_project));
    }
    let menu = menu.when(state.turns_into_project(thread), |menu| {
        menu.item_if(idle, "Turn into Project", act(Store::turn_into_project))
    });
    let targets = state.project_targets(thread);
    if targets.is_empty() {
        return menu;
    }
    let projects = targets.into_iter().fold(Menu::new(), |projects, target| {
        let (store, id) = (store.clone(), thread.id.clone());
        projects.item_if(idle, target.name, move |_, cx| {
            store.update(cx, |store, cx| {
                store.move_to_project(&id, &target.id);
                cx.notify();
            })
        })
    });
    menu.submenu("Move to Project", projects)
}

/// The servers a thread can move to, each asking first. A thread moves only while its agents rest,
/// and only to a server that is online; an offline one is listed, and can't be picked.
fn move_menu(store: &Entity<Store>, thread_id: &str, targets: &[Server], idle: bool) -> Menu {
    let mut menu = Menu::new();
    for server in targets {
        let (store, thread_id, to) = (store.clone(), thread_id.to_string(), server.id.clone());
        let ask = move |_: &mut Window, cx: &mut App| {
            store.update(cx, |store, cx| {
                store.ask_to_move(&thread_id, &to);
                cx.notify();
            })
        };
        menu = match server.connected() {
            true => menu.item_if(idle, server.short_name.clone(), ask),
            false => menu.detailed_item(false, server.short_name.clone(), server.offline_word(), ask),
        };
    }
    menu
}

/// The light a row's buttons lie on while the pointer is over them: the row's.
fn row_layer(selected: bool) -> Option<Layer> {
    Some(if selected { Layer::RowSelected } else { Layer::Row })
}

/// Keeps a press on a control in a row from picking the row up.
fn stop_press(control: impl IntoElement) -> AnyElement {
    div()
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(control)
        .into_any_element()
}

/// The awake bots and the active threads at the top, the parts of the list under them, and the
/// shelf of the servers under the list.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Shelf {
    Bots,
    Threads,
    Working,
    Sleeping,
    Snoozed,
    Archived,
    Servers,
}

/// A row of the list: an awake bot or group chat on the shelf at the top, the drafts as one, an
/// active thread, what the search found, the line that says there is nothing, the offer to start a
/// thread, the room that holds the working, the snoozed and the archived threads at the bottom, a
/// line over them, one of them, and a draft being sent on the working one's. Threads,
/// drafts being sent and results are by their place in the store's lists and in the search's.
#[derive(Clone, Copy)]
enum Item {
    Bot(usize),
    Drafts,
    Active(usize),
    Result(usize),
    Empty,
    NewThread,
    Gap,
    Section(Shelf),
    Shelved(Shelf, usize),
    Starting(usize),
}

/// What the lists are made of, worked out again only once the store changed, so that a frame that
/// only redraws, as the times in the rows go on or the pointer moves, builds just the rows on
/// screen.
struct Plan {
    searching: bool,
    results: Vec<SearchResult>,
    drafts: Vec<ListedDraft>,
    /// The drafts being sent, which the working shelf lists above its threads.
    starting: Vec<ListedDraft>,
    items: Vec<Item>,
    /// Where the rows of the list are, with the gap at its least, the list each moves in, and the
    /// thread of each, for a row being moved.
    layout: Layout,
    /// The gap's row, while the list has sections under the active threads.
    gap: Option<usize>,
    movable: Vec<Option<SidebarList>>,
    row_threads: Vec<Option<(SidebarList, String)>>,
    /// The keys that open each of the first rows, while they are held.
    jumps: HashMap<Selection, String>,
    /// Some thread works, so the times in the rows go on every second.
    running: bool,
}

pub struct Sidebar {
    store: Entity<Store>,
    search: Entity<InputState>,
    footer: Entity<SidebarFooter>,
    prompts: Entity<ThreadPrompts>,
    /// The row under the pointer, which shows its buttons in place of its status.
    hovered: Option<String>,
    /// Where each row was drawn last, by its key, for the card beside it.
    row_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The search's result the arrow keys are on, and the results it was on.
    highlighted: usize,
    result_ids: Vec<String>,
    list: RecycledList,
    /// The list's height its gap was last fitted to, measured as it is laid out.
    fitted_to: Rc<Cell<f32>>,
    /// The servers' list.
    shelf_lists: HashMap<Shelf, RecycledList>,
    /// What the lists are made of, until the store changes.
    plan: Option<Rc<Plan>>,
    stale: bool,
    /// The active thread being moved.
    reorder: Reorder<drag::Moving>,
    /// The server being moved in the servers' shelf, by its id.
    server_order: Reorder<String>,
    /// The shelf whose line is being pulled, from where to where.
    pulling: Option<(Shelf, f32, f32)>,
    /// How many rows each shelf has and the most room it may take, as last drawn.
    shelf_room: HashMap<Shelf, (usize, f32)>,
    peek: card::Peek,
    /// The offer to undo as last seen, and the one going away.
    undo_seen: Option<UndoNotice>,
    undo_leaving: Option<UndoNotice>,
    undo_serial: usize,
    revealed_seen: Option<String>,
    /// The store's last ask for the search field to take the keys that was done.
    search_focused_for: u64,
    /// The server whose dropdown has the keys, and what had them before it opened.
    stats_shown: Option<String>,
    stats_focus: FocusHandle,
    stats_returns: Option<FocusHandle>,
    _ticks: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Sidebar {
    pub fn new(
        store: Entity<Store>,
        prompts: Entity<ThreadPrompts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let footer = cx.new(|cx| SidebarFooter::new(store.clone(), cx));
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
            cx.observe_in(&store, window, |this, store, window, cx| {
                this.stale = true;
                this.follow_store(store, window, cx);
                this.follow_stats(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&search, window, |this, search, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = search.read(cx).value().to_string();
                    this.store.update(cx, |store, cx| {
                        store.set_thread_search(value);
                        cx.notify();
                    });
                }
                InputEvent::PressEnter { .. } => this.open_highlighted(window, cx),
                _ => {}
            }),
            keys,
        ];
        // The times in the rows go on: every second while a thread works, else every half minute.
        let ticks = cx.spawn(async move |this, cx| {
            let mut waited = 0;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                waited += 1;
                let Ok(running) = this.read_with(cx, |this, _| this.plan.as_ref().is_some_and(|plan| plan.running))
                else {
                    break;
                };
                if running || waited >= 30 {
                    waited = 0;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }
        });
        Self {
            store,
            search,
            footer,
            prompts,
            hovered: None,
            row_bounds: Rc::default(),
            highlighted: 0,
            result_ids: Vec::new(),
            list: RecycledList::new(),
            fitted_to: Rc::default(),
            shelf_lists: HashMap::from([(Shelf::Servers, RecycledList::new())]),
            plan: None,
            stale: true,
            reorder: Reorder::new(Axis::Vertical).free(),
            server_order: Reorder::new(Axis::Vertical),
            pulling: None,
            shelf_room: HashMap::new(),
            peek: card::Peek::default(),
            undo_seen: None,
            undo_leaving: None,
            undo_serial: 0,
            revealed_seen: None,
            search_focused_for: 0,
            stats_shown: None,
            stats_focus: cx.focus_handle(),
            stats_returns: None,
            _ticks: ticks,
            _subscriptions: subscriptions,
        }
    }

    /// What follows the store: the search the store ended, a shelf opening on the thread it
    /// reveals, the card going when the window does, and a server's dropdown when its line does.
    fn follow_store(&mut self, store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) {
        let (search, revealed, active, hidden, focus) = {
            let store = store.read(cx);
            (
                store.sidebar.search.clone(),
                store.sidebar.revealed_thread_id.clone(),
                store.app_active,
                store.prefs.bool("sidebar.hidden"),
                store.search_focus_requests,
            )
        };
        if focus != self.search_focused_for {
            self.search_focused_for = focus;
            // A tick later, once a sidebar that was hidden is in the window again.
            cx.on_next_frame(window, |this, window, cx| {
                this.search.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            });
        }
        if search.is_empty() && !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if revealed != self.revealed_seen {
            self.revealed_seen = revealed.clone();
            let shelf = revealed.as_ref().and_then(|id| match store.read(cx).threads.get(id) {
                Some(thread) => Shelf::of_thread(thread),
                None => Some(store.read(cx).shelf_of(id).and_then(Shelf::of).unwrap_or(Shelf::Threads)),
            });
            if let Some(shelf) = shelf {
                store.update(cx, |store, _| shelf.open(&mut store.prefs, true));
            }
        }
        if !active || hidden {
            self.peek.hide();
        }
        let stats_line_gone = {
            let store = store.read(cx);
            store
                .server_stats
                .line_server()
                .is_some_and(|id| hidden || !store.live_servers().any(|server| server.id == id))
        };
        if stats_line_gone {
            store.update(cx, |store, cx| {
                store.close_stats();
                cx.notify();
            });
        }
    }

    /// Keeps where a row is drawn, for the card that comes up beside it.
    fn track_bounds(&self, key: &str) -> AnyElement {
        let (bounds, key) = (self.row_bounds.clone(), key.to_string());
        canvas(
            move |drawn, _, _| {
                bounds.borrow_mut().insert(key.clone(), drawn);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// Follows the pointer onto a row and off it: the row shows its buttons, and a thread's, a
    /// bot's or a group chat's row brings up its card.
    fn row_hover(
        &self,
        key: String,
        thread_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.hovered = Some(key.clone());
            } else if this.hovered.as_ref() == Some(&key) {
                this.hovered = None;
            }
            match (&thread_id, *hovered) {
                (Some(thread_id), true) => {
                    let bounds = this.row_bounds.borrow().get(&key).copied();
                    this.point(bounds.map(|bounds| (thread_id.clone(), bounds)), cx);
                }
                (Some(thread_id), false) if this.peek.points_at(thread_id) => this.point(None, cx),
                (None, true) => this.point(None, cx),
                _ => {}
            }
            cx.notify();
        })
    }

    fn list(&self, shelf: Shelf) -> &RecycledList {
        &self.shelf_lists[&shelf]
    }

    fn list_mut(&mut self, shelf: Shelf) -> &mut RecycledList {
        self.shelf_lists.entry(shelf).or_insert_with(RecycledList::new)
    }

    fn hovering(&self, key: &str) -> bool {
        self.hovered.as_deref() == Some(key)
    }

    /// Forgets where the pointer was, for rows that are no longer where they were.
    fn forget_pointer(&mut self, cx: &mut Context<Self>) {
        self.hovered = None;
        self.peek.hide();
        cx.notify();
    }

    /// A thread's menu, with the card beside its row put away.
    fn thread_menu(&mut self, thread_id: String, cx: &mut Context<Self>) -> Option<Menu> {
        self.peek.hide();
        thread_menu(&self.store, &self.prompts, &thread_id, cx)
    }

    /// The search, with the menu that makes a bot or adds a project and the button that starts a
    /// thread beside it.
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let shortcuts = &self.store.read(cx).shortcuts;
        let help = format!(
            "{}. {} starts one in this project",
            shortcuts.help("New thread", "chat.new"),
            shortcuts.shift_click()
        );
        let new_thread = self.store.clone();
        div()
            .px(px(ROW_INSET))
            .pt(px(2.))
            .pb(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(InputField::new(&self.search).icon("search").variant(InputVariant::Filled).clearable(true)),
            )
            .child(div().flex().child(bots::new_dropdown(&self.store, cx)).child(
                ActionButton::icon("new-thread", "square-pen", help).on_click(move |event, _, cx| {
                    let shift = event.modifiers().shift;
                    new_thread.update(cx, |store, cx| {
                        if shift {
                            let project = store.composer_project(&ComposerScope::Main).map(|project| project.id);
                            store.start_new_thread(project, cx);
                        } else {
                            store.new_thread(cx);
                        }
                        cx.notify();
                    })
                }),
            ))
    }

    fn item_height(item: Item, drafts: usize) -> f32 {
        match item {
            Item::Bot(_) => CHAT_ROW_HEIGHT + ROW_GAP,
            Item::Drafts => drafts as f32 * (THREAD_ROW_HEIGHT + ROW_GAP) + LIST_DIVIDER,
            Item::Active(_) => THREAD_ROW_HEIGHT + ROW_GAP,
            Item::Result(_) => RESULT_ROW_HEIGHT + ROW_GAP,
            Item::Empty => EMPTY_LINE_HEIGHT + 2. * (6. + ROW_GAP / 2.),
            Item::NewThread | Item::Section(_) | Item::Shelved(..) | Item::Starting(_) => DONE_ROW_HEIGHT + ROW_GAP,
            Item::Gap => GAP_LEAST,
        }
    }

    /// What the lists are made of now: as last worked out, unless the store changed since.
    fn plan(&mut self, cx: &mut Context<Self>) -> Rc<Plan> {
        if let Some(plan) = self.plan.clone().filter(|_| !self.stale) {
            return plan;
        }
        self.stale = false;
        let plan = Rc::new(self.make_plan(cx));
        let ids = plan.items.iter().map(|item| self.item_id(*item, &plan, cx)).collect();
        if plan.searching {
            self.keep_highlight(plan.results.iter().map(SearchResult::id).collect());
        } else {
            self.result_ids.clear();
            self.highlighted = 0;
        }
        if self.list.set_ids(ids) {
            self.reorder.cancel();
            self.forget_pointer(cx);
        }
        self.plan = Some(plan.clone());
        plan
    }

    fn make_plan(&self, cx: &App) -> Plan {
        let store = self.store.read(cx);
        let searching = store.is_searching_threads();
        let results = if searching { store.search_results() } else { Vec::new() };
        let drafts = if searching { Vec::new() } else { store.listed_drafts() };
        let starting = if searching { Vec::new() } else { store.starting_drafts() };
        let bots = if searching { &[] } else { store.bot_chats() };
        let active = store.active_threads();
        let mut items: Vec<Item> = Vec::new();
        if searching {
            items.extend((0..results.len()).map(Item::Result));
            if results.is_empty() || store.sidebar.message_search.searching {
                items.push(Item::Empty);
            }
        } else {
            let shelves = store.shows_top_shelves(&drafts);
            if shelves {
                items.push(Item::Section(Shelf::Bots));
            }
            if !shelves || Shelf::Bots.expanded(&store.prefs) {
                items.extend((0..bots.len()).map(Item::Bot));
            }
            if shelves {
                items.push(Item::Section(Shelf::Threads));
            }
            if !shelves || Shelf::Threads.expanded(&store.prefs) {
                if !drafts.is_empty() {
                    items.push(Item::Drafts);
                }
                items.extend((0..active.len()).map(Item::Active));
                if bots.is_empty() && active.is_empty() {
                    items.push(Item::Empty);
                }
                if store.offers_new_thread(&drafts) {
                    items.push(Item::NewThread);
                }
            }
        }
        let mut sections = Vec::new();
        let shown: Vec<(Shelf, usize)> = if searching {
            Vec::new()
        } else {
            Shelf::THREADS
                .iter()
                .map(|shelf| (*shelf, shelf.threads(store).len()))
                .filter(|(shelf, count)| *count > 0 || (*shelf == Shelf::Working && !starting.is_empty()))
                .collect()
        };
        for (shelf, count) in shown.iter() {
            sections.push(Item::Section(*shelf));
            if !shelf.expanded(&store.prefs) {
                continue;
            }
            if *shelf == Shelf::Working {
                sections.extend((0..starting.len()).map(Item::Starting));
            }
            sections.extend((0..*count).map(|at| Item::Shelved(*shelf, at)));
        }
        let gap = (!sections.is_empty()).then(|| {
            items.push(Item::Gap);
            items.len() - 1
        });
        items.extend(sections);
        let heights = items.iter().map(|item| Self::item_height(*item, drafts.len())).collect();
        let row_thread = |item: &Item| match *item {
            Item::Bot(index) => bots.get(index),
            Item::Active(index) => active.get(index),
            Item::Shelved(shelf, index) => shelf.threads(store).get(index),
            _ => None,
        };
        let movable = items
            .iter()
            .map(|item| row_thread(item).filter(|thread| store.moves(thread)).map(SidebarList::of))
            .collect();
        let row_threads = items
            .iter()
            .map(|item| row_thread(item).map(|thread| (SidebarList::of(thread), thread.id.clone())))
            .collect();
        // The sections at the bottom stand a little apart from the line under them.
        let bottom = 4. - ROW_GAP / 2. + if gap.is_some() { 2. } else { 0. };
        Plan {
            searching,
            layout: Layout::new(heights, 0., bottom),
            gap,
            running: store.listed_threads().any(ThreadInfo::busy),
            results,
            drafts,
            starting,
            items,
            movable,
            row_threads,
            jumps: store.jump_hints(),
        }
    }

    /// The shelf the thread the sidebar reveals is on.
    fn revealed_shelf(&self, plan: &Plan, cx: &App) -> Option<Shelf> {
        let store = self.store.read(cx);
        let revealed = store.sidebar.revealed_thread_id.as_deref()?;
        plan.items.iter().find_map(|item| match *item {
            Item::Bot(at) => store.bot_chats().get(at).filter(|thread| thread.id == revealed).map(|_| Shelf::Bots),
            Item::Shelved(shelf, at) => {
                shelf.threads(store).get(at).filter(|thread| thread.id == revealed).map(|_| shelf)
            }
            Item::Starting(at) => (plan.starting[at].draft.id == revealed).then_some(Shelf::Working),
            _ => None,
        })
    }

    /// The list's row that has what the keys last opened. The drafts are one row together.
    fn stepped_item(&self, plan: &Plan, cx: &App) -> Option<String> {
        match self.store.read(cx).sidebar.stepped_to.clone().filter(|_| !plan.searching)? {
            Selection::Thread(id) => Some(id),
            Selection::Draft(id) if plan.starting.iter().any(|listed| listed.draft.id == id) => Some(id),
            Selection::Draft(_) => Some(self.item_id(Item::Drafts, plan, cx)),
        }
    }

    fn item_id(&self, item: Item, plan: &Plan, cx: &App) -> String {
        match item {
            Item::Bot(index) => {
                self.store.read(cx).bot_chats().get(index).map(|thread| thread.id.clone()).unwrap_or_default()
            }
            Item::Drafts => "drafts".into(),
            Item::Active(index) => {
                self.store.read(cx).active_threads().get(index).map(|thread| thread.id.clone()).unwrap_or_default()
            }
            Item::Result(index) => result_item_id(&plan.results[index]),
            Item::Empty => "empty".into(),
            Item::NewThread => "new-thread".into(),
            Item::Gap => "gap".into(),
            Item::Section(shelf) => shelf.group().into(),
            Item::Shelved(shelf, at) => {
                shelf.threads(self.store.read(cx)).get(at).map(|thread| thread.id.clone()).unwrap_or_default()
            }
            // The thread a draft starts takes its row, by the draft's id.
            Item::Starting(at) => plan.starting[at].draft.id.clone(),
        }
    }

    /// The list's rows with the gap taking the room the others leave, never less than its least,
    /// so that the sections lie at its bottom while everything fits.
    fn fitted_layout(&self, plan: &Plan) -> Layout {
        let Some(gap) = plan.gap else { return plan.layout.clone() };
        let room = self.fitted_to.get() - plan.layout.content() + plan.layout.heights[gap];
        plan.layout.with_height(gap, room.max(GAP_LEAST))
    }

    /// Lays the gap out again when the list's height turns out to be another than it was fitted
    /// to, as the window or what is under the list changes.
    fn refit(&self) -> AnyElement {
        let fitted_to = self.fitted_to.clone();
        canvas(
            move |bounds, window, _| {
                let height = f32::from(bounds.size.height);
                if (height - fitted_to.get()).abs() > 0.5 {
                    fitted_to.set(height);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// The list: the drafts, the active threads and the sections under them, or what the search
    /// found.
    fn threads(&mut self, plan: &Plan, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.keep_frame();
        let fitted = self.fitted_layout(plan);
        let layout = &fitted;
        let target = if plan.searching {
            plan.results.get(self.highlighted).map(result_item_id)
        } else {
            self.store.read(cx).sidebar.revealed_thread_id.clone()
        };
        let to_top = !plan.searching && target.is_some();
        let target = target.or_else(|| self.stepped_item(plan, cx));
        let shelf = self.revealed_shelf(plan, cx);
        self.list.follow(target.as_deref(), to_top, shelf.map(Shelf::group), layout, window);
        let jump_hint = |id: &str| plan.jumps.get(&Selection::Thread(id.to_string())).cloned();
        let mut rows = Vec::new();
        for index in self.list.visible(layout, window) {
            let Some(shift) = self.reorder.shift(index) else { continue };
            let element = match plan.items[index] {
                Item::Bot(at) => {
                    let Some(thread) = self.store.read(cx).bot_chats().get(at).cloned() else { continue };
                    let jump = jump_hint(&thread.id);
                    self.thread_row(&thread, index, plan.movable[index].is_some(), jump, cx)
                }
                Item::Drafts => self.draft_rows(&plan.drafts, &plan.jumps, cx),
                Item::Active(at) => {
                    let Some(thread) = self.store.read(cx).active_threads().get(at).cloned() else { continue };
                    let jump = jump_hint(&thread.id);
                    self.thread_row(&thread, index, plan.movable[index].is_some(), jump, cx)
                }
                Item::Result(at) => {
                    let result = &plan.results[at];
                    let jump = plan.jumps.get(&result.selection()).cloned();
                    self.result_row(result, at, at == self.highlighted, jump, cx)
                }
                Item::Empty => self.empty_line(cx),
                Item::NewThread => self.new_thread_row(cx),
                Item::Gap => div().into_any_element(),
                Item::Section(shelf) => self.section_row(shelf, cx),
                Item::Shelved(shelf, at) => {
                    let Some(thread) = shelf.threads(self.store.read(cx)).get(at).cloned() else { continue };
                    self.slim_row(&thread, index, plan.movable[index].is_some(), jump_hint(&thread.id), cx)
                }
                Item::Starting(at) => {
                    let listed = &plan.starting[at];
                    let jump = plan.jumps.get(&Selection::Draft(listed.draft.id.clone())).cloned();
                    self.starting_row(listed, jump, cx)
                }
            };
            rows.push(place(layout, index, shift, element));
        }
        let element = self.list.element("threads", layout, rows, colors(cx).background);
        let jumps = self.list.jumps(layout, cx);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.refit())
            .on_scroll_wheel(cx.listener(|this, _, _, cx| this.forget_pointer(cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.peek.hide();
                    cx.notify();
                }),
            )
            .child(element)
            .children(jumps)
            .into_any_element()
    }

    /// The offer to undo, as it comes and goes.
    fn undo(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let current = self.store.read(cx).undo.clone();
        if current != self.undo_seen {
            self.undo_serial += 1;
            if self.hovering("undo-row") {
                self.hovered = None;
            }
            if current.is_none() {
                self.undo_leaving = self.undo_seen.take();
                let serial = self.undo_serial;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(shelves::UNDO_FADE).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.undo_serial == serial {
                            this.undo_leaving = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            } else {
                self.undo_leaving = None;
            }
            self.undo_seen = current.clone();
        }
        let serial = self.undo_serial;
        if let Some(notice) = current {
            return Some(self.undo_row(&notice, true, serial, cx));
        }
        let leaving = self.undo_leaving.clone()?;
        Some(self.undo_row(&leaving, false, serial, cx))
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = f32::from(crate::window_frame::content_size(window).height) - theme::TOP_BAR - HEADER_HEIGHT;
        let plan = self.plan(cx);
        let has_servers = self.store.read(cx).has_live_servers();
        let header = self.header(cx);
        let threads = self.threads(&plan, window, cx);
        let undo = self.undo(cx);
        let dictation = self.store.read(cx).voice.shows_row().then(|| {
            div().flex_shrink_0().child(dictation::DictationRow::new(&self.store)).with_animation(
                "dictation-row",
                Animation::new(shelves::UNDO_FADE).with_easing(crate::ui::ease_out),
                |row, delta| row.opacity(delta),
            )
        });
        let servers = has_servers.then(|| self.servers_shelf(room * 0.25, window, cx));
        let pulling = self.pulling.is_some();
        div()
            .id("sidebar")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .pt(px(theme::TOP_BAR))
            .when(pulling, |sidebar| sidebar.cursor(CursorStyle::ResizeUpDown))
            .child(header)
            .child(threads)
            .children(undo)
            .children(dictation)
            .children(servers)
            .when(has_servers, |sidebar| sidebar.child(divider(cx)))
            .child(self.footer.clone())
            .children(self.follow_pulling(cx))
            .children(self.reorder.follow_pointer(cx.entity().downgrade(), drag::THREAD_ORDER))
            .children(self.server_order.follow_pointer(cx.entity().downgrade(), drag::SERVER_ORDER))
            .children(self.card_layer(cx))
            .children(self.stats_dropdown(window, cx))
            .children(self.lift_layer(window, cx))
            .children(self.server_lift_layer(window, cx))
    }
}

/// A search result's row id, apart from the thread's own row, so that the list doesn't take the
/// thread for one it already scrolled to once the search ends.
fn result_item_id(result: &SearchResult) -> String {
    format!("result:{}", result.id())
}
