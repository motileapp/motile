//! The GitHub Actions tabs: the repository's latest runs, the newest first, and one run with its
//! jobs, their steps and what each step printed.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::wire::{RunState, WorkflowRunAction};

use super::pull_request::{label, layered, notice_bar, panel_bar, panel_loading, panel_message};
use super::state::{Loaded, PanelTab, PanelTarget};
use super::view::BAR_GAP;
use super::{END_ROOM, ROW_MARGIN};
use crate::models::ago;
use crate::store::Store;
use crate::store::actions::{FILTERS, Job, JobLog, LineKind, List, ListFilter, Page, RunRow, Workflow};
use crate::store::pull_requests::Tone;
use crate::theme::{self, IconSize, Radius, TextSize, colors};
use crate::ui::menu::Menu;
use crate::ui::{
    ActionButton, ActionMenu, Chip, InputField, Variant, beside, edges, highlight, icons, middle_truncated,
};

/// How long the list waits before it reads the runs again, while one goes and once all finished.
const LIST_POLL: (u64, u64) = (10, 30);
/// The same for a run.
const RUN_POLL: (u64, u64) = (10, 60);

fn symbol(state: RunState) -> &'static str {
    match state {
        RunState::Success => "circle-check",
        RunState::Failure | RunState::TimedOut => "circle-x",
        RunState::Cancelled | RunState::Skipped => "ban",
        RunState::Running => "loader",
        RunState::Queued => "list-end",
        RunState::Waiting => "hourglass",
        RunState::ActionRequired => "circle-alert",
        RunState::Neutral => "circle",
    }
}

fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let c = colors(cx);
    if tone == Tone::Neutral { c.muted_stronger_foreground } else { tone.color(c) }
}

/// Where a run, a job or a step is, in its colour: a slow spinner while it runs.
pub fn state_icon(state: RunState, tone: Tone, size: IconSize, cx: &App) -> AnyElement {
    let color = tone_color(tone, cx);
    if state == RunState::Running {
        return div()
            .flex_shrink_0()
            .text_color(color)
            .child(crate::ui::Spinner::new(size).slow().render(cx))
            .into_any_element();
    }
    icons::symbol(symbol(state), size).text_color(color).into_any_element()
}

fn tabular(text: impl Into<SharedString>, color: Hsla) -> Div {
    label(text, TextSize::Xs, color).flex_shrink_0().font_features(crate::ui::tabular_numbers())
}

/// Cancels or runs again a run, from wherever its control is.
fn act(store: &Entity<Store>, action: WorkflowRunAction, key: &str, target: &PanelTarget, id: u64, cx: &mut App) {
    store.update(cx, |store, cx| {
        store.workflow_run_act(action, key.to_string(), target, id);
        cx.notify();
    });
}

// MARK: The list

#[derive(Clone, PartialEq, Debug)]
struct ListTrigger {
    target: PanelTarget,
    filter: ListFilter,
    acted: u64,
    asked: u64,
}

pub struct ActionsListView {
    store: Entity<Store>,
    this_branch: bool,
    /// A key of `FILTERS`.
    state: &'static str,
    search: Entity<InputState>,
    asked: u64,
    trigger: Option<ListTrigger>,
    poll: Option<Task<()>>,
    list: ListState,
    listed: Vec<String>,
}

impl ActionsListView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let (this_branch, saved) = {
            let prefs = &store.read(cx).prefs;
            (prefs.bool("actions.thisBranch"), prefs.string("actions.state").unwrap_or_default())
        };
        let state = FILTERS.iter().find(|(key, _, _)| *key == saved).map_or("", |(key, _, _)| key);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            store,
            this_branch,
            state,
            search,
            asked: 0,
            trigger: None,
            poll: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            listed: Vec::new(),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        cx.notify();
    }

    fn set_this_branch(&mut self, on: bool, cx: &mut Context<Self>) {
        self.this_branch = on;
        self.store.update(cx, |store, _| store.prefs.set("actions.thisBranch", on));
        cx.notify();
    }

    fn choose_state(&mut self, state: &'static str, cx: &mut Context<Self>) {
        self.state = state;
        self.store.update(cx, |store, _| store.prefs.set("actions.state", state));
        cx.notify();
    }

    /// Asks the server for the runs when what the list shows may have changed, and again in a while.
    fn follow(&mut self, trigger: ListTrigger, cx: &mut Context<Self>) {
        if self.trigger.as_ref() == Some(&trigger) {
            return;
        }
        self.trigger = Some(trigger.clone());
        let store = self.store.clone();
        cx.defer(move |cx| {
            store.update(cx, |store, cx| {
                store.load_workflow_runs(&trigger.target, &trigger.filter);
                cx.notify();
            });
        });
        let wait = if self.store.read(cx).actions.list_runs() { LIST_POLL.0 } else { LIST_POLL.1 };
        self.poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(wait)).await;
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        }));
    }

    fn bar(&self, workflows: Vec<Workflow>, target: &PanelTarget, cx: &mut Context<Self>) -> Div {
        let chosen = self.store.read(cx).actions.workflow(&target.project_id);
        let current = workflows
            .iter()
            .find(|workflow| Some(workflow.id) == chosen)
            .map_or_else(|| "All Workflows".to_string(), |workflow| workflow.name.clone());
        let (store, project_id) = (self.store.clone(), target.project_id.clone());
        let this = cx.entity().downgrade();
        let (this_branch, state) = (self.this_branch, self.state);
        let refresh = cx.entity().downgrade();
        let reading = self.store.read(cx).actions.reading_list;
        let choose = move |workflow: Option<u64>| {
            let (store, project_id) = (store.clone(), project_id.clone());
            move |_: &mut Window, cx: &mut App| {
                store.update(cx, |store, cx| {
                    store.actions.choose_workflow(workflow, &project_id);
                    cx.notify();
                })
            }
        };
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(4.))
            .child(
                ActionMenu::new("actions-workflow", current, move |_, _| {
                    let mut menu = Menu::new().checked(chosen.is_none(), "All Workflows", choose(None));
                    for workflow in &workflows {
                        menu =
                            menu.checked(Some(workflow.id) == chosen, workflow.name.clone(), choose(Some(workflow.id)));
                    }
                    menu
                })
                .button(|button| button.help("Which workflow's runs to show")),
            )
            .child(div().flex_1().min_w(px(4.)))
            .child(div().max_w(px(180.)).flex_1().child(InputField::new(&self.search).icon("search").clearable(true)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        ActionMenu::icon("actions-filter", "list-filter", "Which runs to show", move |_, _| {
                            let toggle = this.clone();
                            let mut menu = Menu::new()
                                .checked(this_branch, "This Branch", move |_, cx| {
                                    let _ = toggle.update(cx, |view, cx| view.set_this_branch(!this_branch, cx));
                                })
                                .separator();
                            for (key, title, _) in FILTERS {
                                let this = this.clone();
                                menu = menu.checked(key == state, title, move |_, cx| {
                                    let _ = this.update(cx, |view, cx| view.choose_state(key, cx));
                                });
                            }
                            menu
                        })
                        .margin(beside(0., BAR_GAP)),
                    )
                    .child(
                        ActionButton::icon("actions-refresh", "rotate-cw", "Read the runs again")
                            .pending(reading)
                            .on_click(move |_, _, cx| {
                                let _ = refresh.update(cx, |view, cx| view.refresh(cx));
                            }),
                    ),
            )
    }

    fn filtered(&self, rows: &[RunRow], cx: &App) -> Vec<RunRow> {
        let words = self.search.read(cx).value().trim().to_lowercase();
        rows.iter()
            .filter(|row| {
                words.is_empty()
                    || format!("{} {} {} {}", row.title, row.workflow, row.byline, row.branch)
                        .to_lowercase()
                        .contains(&words)
            })
            .cloned()
            .collect()
    }

    /// The total, then the runs that match the search, only those on screen built.
    fn rows(&mut self, runs: &List, target: &PanelTarget, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.filtered(&runs.rows, cx);
        let search = self.search.read(cx).value().trim().to_string();
        let empty = shown.is_empty().then(|| {
            if search.is_empty() { "No workflow runs.".to_string() } else { format!("None match “{search}”.") }
        });
        let total = match &runs.branch {
            Some(branch) => format!("{} on {branch}", runs.total),
            None => runs.total.clone(),
        };
        let header = format!("header:{total}:{empty:?}");
        let keys = std::iter::once(header)
            .chain(shown.iter().map(|row| format!("{}:{:?}:{}:{}", row.id, row.state, row.duration, row.title)))
            .collect();
        crate::ui::relist(&self.list, &mut self.listed, keys);
        let place = Rc::new(RowPlace { store: self.store.clone(), target: target.clone() });
        let shown = Rc::new(shown);
        list(self.list.clone(), move |index, _, cx| {
            let c = colors(cx);
            if index > 0 {
                let Some(row) = shown.get(index - 1) else { return div().into_any_element() };
                let last = index == shown.len();
                return div()
                    .w_full()
                    .px(px(8.))
                    .when(last, |row| row.pb(px(END_ROOM - ROW_MARGIN)))
                    .child(run_row(row, &place, cx))
                    .into_any_element();
            }
            div()
                .w_full()
                .pt(px(10. - ROW_MARGIN))
                .px(px(8.))
                .when(empty.is_some(), |header| header.pb(px(END_ROOM - ROW_MARGIN)))
                .child(label(total.clone(), TextSize::Xs, c.muted_stronger_foreground).px(px(10.)).pb(px(4.)))
                .when_some(empty.clone(), |header, empty| {
                    header.child(div().w_full().pt(px(40.)).flex().justify_center().child(label(
                        empty,
                        TextSize::Xs,
                        c.muted_foreground,
                    )))
                })
                .into_any_element()
        })
        .size_full()
        .into_any_element()
    }
}

/// What a row of the list needs to know of where it is.
struct RowPlace {
    store: Entity<Store>,
    target: PanelTarget,
}

/// A run of the list: where it stands, what started it, and how long it took. A click opens it
/// in a tab.
fn run_row(row: &RunRow, place: &RowPlace, cx: &App) -> Stateful<Div> {
    let c = colors(cx);
    let group: SharedString = format!("action-row-{}", row.id).into();
    let tab = PanelTab::ActionRun { id: row.id, title: format!("{} #{}", row.workflow, row.number) };
    let open = place.store.clone();
    let (menu_store, target, url, id) = (place.store.clone(), place.target.clone(), row.url.clone(), row.id);
    let (can_cancel, can_rerun) = (row.can_cancel, row.can_rerun);
    div()
        .id(group.clone())
        .group(group.clone())
        .relative()
        .w_full()
        .px(px(10.))
        .py(px(8. + ROW_MARGIN))
        .flex()
        .items_start()
        .gap(px(10.))
        .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
        .child(
            div()
                .id(("action-row-state", row.id as usize))
                .relative()
                .w(px(IconSize::Md.side()))
                .h(px(18.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(state_icon(row.state, row.tone, IconSize::Md, cx))
                .tooltip(crate::ui::tooltip(row.label.clone())),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(TextSize::Sm)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.foreground)
                                .line_clamp(2)
                                .child(row.title.clone()),
                        )
                        .child(div().flex_1().min_w(px(4.)))
                        .child(Chip::new(row.branch.clone()).monospaced(true).max_width(140.)),
                )
                .child(
                    div()
                        .line_clamp(2)
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_foreground)
                        .child(row.byline.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .mt(px(3.))
                        .flex()
                        .justify_between()
                        .gap(px(24.))
                        .text_size(TextSize::Xs)
                        .text_color(c.muted_foreground)
                        .child(run_fact("timer", row.duration.clone()))
                        .child(run_fact("calendar", ago_said(row.at))),
                ),
        )
        .on_click(move |_, _, cx| {
            open.update(cx, |store, cx| {
                store.open_tab(tab.clone());
                cx.notify();
            })
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let (cancel_store, rerun_store) = (menu_store.clone(), menu_store.clone());
            let (cancel_target, rerun_target) = (target.clone(), target.clone());
            let (open_url, copy_url) = (url.clone(), url.clone());
            Menu::new()
                .when(can_cancel, |menu| {
                    menu.item("Cancel Run", move |_, cx| {
                        act(&cancel_store, WorkflowRunAction::Cancel, "list", &cancel_target, id, cx)
                    })
                })
                .when(can_rerun, |menu| {
                    menu.item("Run Again", move |_, cx| {
                        act(&rerun_store, WorkflowRunAction::Rerun, "list", &rerun_target, id, cx)
                    })
                })
                .when(!url.is_empty(), |menu| {
                    menu.when(can_cancel || can_rerun, Menu::separator)
                        .item("Open on GitHub", move |_, cx| cx.open_url(&open_url))
                        .item("Copy Link", move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()))
                        })
                })
                .show(event.position, window, cx);
        })
}

impl Render for ActionsListView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (target, unavailable, notice, acted, list) = {
            let store = self.store.read(cx);
            (
                store.panel_target(),
                store.actions_unavailable(),
                store.actions.notice.clone(),
                store.actions.acted,
                store.actions.list.clone(),
            )
        };
        let Some(target) = target else { return div().size_full() };
        if unavailable.is_none() {
            let filter = ListFilter {
                workflow: self.store.read(cx).actions.workflow(&target.project_id),
                this_branch: self.this_branch,
                state: self.state,
            };
            self.follow(ListTrigger { target: target.clone(), filter, acted, asked: self.asked }, cx);
        }
        let workflows = list.value().map(|list| list.workflows.clone()).unwrap_or_default();
        let bar = panel_bar(self.bar(workflows, &target, cx), true, cx);
        let body = match (unavailable, list) {
            (Some(reason), _) => panel_message(reason, false, cx),
            (None, Loaded::Loading) => panel_loading(cx),
            (None, Loaded::Failed(message)) => panel_message(message, true, cx),
            (None, Loaded::Ready(list)) => self.rows(&list, &target, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .when_some(notice, |column, notice| {
                column.child(notice_bar(&notice, &self.store, Store::dismiss_actions_notice, cx))
            })
            .child(div().flex_1().min_h_0().child(body))
    }
}

// MARK: A run

#[derive(Clone, PartialEq, Debug)]
struct RunTrigger {
    target: PanelTarget,
    version: u64,
    asked: u64,
}

/// A line of the run's page.
#[derive(Clone)]
enum Part {
    Header,
    Facts,
    Title(&'static str),
    Job(usize),
    Step(usize, usize),
    /// What stands under "Jobs" while there are none.
    NoJobs(SharedString),
    Note(SharedString),
    Loading,
    /// A line a step printed: the job's index, the step's number and the line's index.
    Line(usize, u32, usize),
    Artifact(usize),
}

/// What the page's lines are worked out from: the read, the jobs and steps opened, and the page.
#[derive(PartialEq)]
struct MadeOf {
    reads: u64,
    toggles: u64,
    page: usize,
}

pub struct ActionRunView {
    store: Entity<Store>,
    id: u64,
    asked: u64,
    trigger: Option<RunTrigger>,
    poll: Option<Task<()>>,
    open_jobs: HashSet<u64>,
    open_steps: HashSet<(u64, u32)>,
    /// The jobs and steps that start open have been opened.
    opened: bool,
    /// Counts up with every job or step opened or closed.
    toggles: u64,
    made_of: Option<MadeOf>,
    parts: Rc<Vec<Part>>,
    list: ListState,
    listed: Vec<String>,
}

impl ActionRunView {
    pub fn new(store: Entity<Store>, id: u64, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            id,
            asked: 0,
            trigger: None,
            poll: None,
            open_jobs: HashSet::new(),
            open_steps: HashSet::new(),
            opened: false,
            toggles: 0,
            made_of: None,
            parts: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            listed: Vec::new(),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        cx.notify();
    }

    fn follow(&mut self, trigger: RunTrigger, finished: bool, cx: &mut Context<Self>) {
        if self.trigger.as_ref() == Some(&trigger) {
            return;
        }
        self.trigger = Some(trigger.clone());
        let (store, id) = (self.store.clone(), self.id);
        cx.defer(move |cx| {
            store.update(cx, |store, cx| {
                store.load_workflow_run(&trigger.target, id);
                cx.notify();
            });
        });
        let wait = if finished { RUN_POLL.1 } else { RUN_POLL.0 };
        self.poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(wait)).await;
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        }));
    }

    /// A failed job starts open on the step that failed, as GitHub shows it.
    fn open_failures(&mut self, page: &Page) {
        if self.opened {
            return;
        }
        self.opened = true;
        for job in page.jobs.iter().filter(|job| job.state.failed()) {
            self.open_jobs.insert(job.id);
            for step in job.steps.iter().filter(|step| step.state.failed()) {
                self.open_steps.insert((job.id, step.number));
            }
        }
        self.toggles += 1;
    }

    fn toggle_job(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.open_jobs.remove(&id) {
            self.open_jobs.insert(id);
        }
        self.toggles += 1;
        cx.notify();
    }

    fn toggle_step(&mut self, job: u64, step: u32, cx: &mut Context<Self>) {
        if !self.open_steps.remove(&(job, step)) {
            self.open_steps.insert((job, step));
        }
        self.toggles += 1;
        cx.notify();
    }

    /// Reads what the jobs of the steps that are open printed, once.
    fn load_logs(
        &self,
        page: &Page,
        logs: &HashMap<u64, Loaded<Arc<JobLog>>>,
        target: &PanelTarget,
        cx: &mut Context<Self>,
    ) {
        let wanted: Vec<u64> = page
            .jobs
            .iter()
            .filter(|job| job.has_log && self.open_jobs.contains(&job.id) && !logs.contains_key(&job.id))
            .filter(|job| job.steps.iter().any(|step| self.open_steps.contains(&(job.id, step.number))))
            .map(|job| job.id)
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (store, target) = (self.store.clone(), target.clone());
        cx.defer(move |cx| {
            store.update(cx, |store, cx| {
                for job in wanted {
                    store.load_job_log(&target, job);
                }
                cx.notify();
            });
        });
    }

    fn bar(&self, page: Option<&Arc<Page>>, target: &PanelTarget, cx: &mut Context<Self>) -> Div {
        let c = colors(cx);
        let actions = &self.store.read(cx).actions;
        let (working, reading) = (actions.working.clone(), actions.reading_run);
        let busy = working.is_some();
        let refresh = cx.entity().downgrade();
        let id = self.id;
        let url = page.map(|page| page.url.clone()).filter(|url| !url.is_empty());
        let (can_cancel, can_rerun, can_rerun_failed) =
            page.map_or((false, false, false), |page| (page.can_cancel, page.can_rerun, page.can_rerun_failed));
        let (cancel_store, cancel_target) = (self.store.clone(), target.clone());
        let (rerun_store, rerun_target) = (self.store.clone(), target.clone());
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(BAR_GAP))
            .when_some(page, |bar, page| {
                bar.child(state_icon(page.state, page.tone, IconSize::Sm, cx)).child(
                    tabular(format!("#{}", page.number), c.foreground).pl(px(2.)).font_weight(FontWeight::MEDIUM),
                )
            })
            .when(page.is_none(), |bar| {
                bar.child(label("Run", TextSize::Xs, c.foreground).font_weight(FontWeight::MEDIUM))
            })
            .child(div().flex_1().min_w(px(4.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(can_cancel, |tools| {
                        tools.child(
                            ActionButton::new("action-run-cancel", "Cancel")
                                .variant(Variant::Danger)
                                .pending(working.as_deref() == Some("cancel"))
                                .disabled(busy)
                                .margin(beside(0., 6.))
                                .on_click(move |_, _, cx| {
                                    act(&cancel_store, WorkflowRunAction::Cancel, "cancel", &cancel_target, id, cx)
                                }),
                        )
                    })
                    .when(can_rerun, |tools| {
                        let pending = working.as_deref() == Some("rerun");
                        tools.child(
                            ActionMenu::new("action-run-again", "Run Again", move |_, _| {
                                let (all_store, all_target) = (rerun_store.clone(), rerun_target.clone());
                                let (failed_store, failed_target) = (rerun_store.clone(), rerun_target.clone());
                                Menu::new()
                                    .item("All Jobs", move |_, cx| {
                                        act(&all_store, WorkflowRunAction::Rerun, "rerun", &all_target, id, cx)
                                    })
                                    .when(can_rerun_failed, |menu| {
                                        menu.item("Failed Jobs", move |_, cx| {
                                            act(
                                                &failed_store,
                                                WorkflowRunAction::RerunFailed,
                                                "rerun",
                                                &failed_target,
                                                id,
                                                cx,
                                            )
                                        })
                                    })
                            })
                            .button(move |button| button.pending(pending).disabled(busy))
                            .margin(beside(0., 6.)),
                        )
                    })
                    .when_some(url, |tools, url| {
                        tools.child(
                            ActionButton::icon("action-run-github", "square-arrow-out-up-right", "Open on GitHub")
                                .margin(beside(0., BAR_GAP))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    })
                    .child(
                        ActionButton::icon("action-run-refresh", "rotate-cw", "Read the run again")
                            .pending(reading)
                            .on_click(move |_, _, cx| {
                                let _ = refresh.update(cx, |view, cx| view.refresh(cx));
                            }),
                    ),
            )
    }

    /// The page's lines with the keys the list tells them apart by, worked out again only when
    /// what they are made of changed.
    fn lay_out(&mut self, page: &Arc<Page>, logs: &HashMap<u64, Loaded<Arc<JobLog>>>, reads: u64) {
        let made_of = MadeOf { reads, toggles: self.toggles, page: Arc::as_ptr(page) as usize };
        if self.made_of.as_ref() == Some(&made_of) {
            return;
        }
        self.made_of = Some(made_of);
        let (parts, keys) = parts(page, &self.open_jobs, &self.open_steps, logs);
        crate::ui::relist(&self.list, &mut self.listed, keys);
        self.parts = Rc::new(parts);
    }

    fn page_view(
        &mut self,
        page: &Arc<Page>,
        logs: HashMap<u64, Loaded<Arc<JobLog>>>,
        reads: u64,
        target: &PanelTarget,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.load_logs(page, &logs, target, cx);
        self.lay_out(page, &logs, reads);
        let place = Rc::new(RunPlace {
            page: page.clone(),
            logs,
            store: self.store.clone(),
            view: cx.entity().downgrade(),
            target: target.clone(),
            open_jobs: self.open_jobs.clone(),
            open_steps: self.open_steps.clone(),
        });
        let parts = self.parts.clone();
        list(self.list.clone(), move |index, _, cx| {
            let Some(part) = parts.get(index) else { return div().into_any_element() };
            div()
                .w_full()
                .px(px(14.))
                .when(index == 0, |row| row.pt(px(14.)))
                .when(index + 1 == parts.len(), |row| row.pb(px(END_ROOM)))
                .child(place.part(part, cx))
                .into_any_element()
        })
        .size_full()
        .into_any_element()
    }
}

/// The page's lines, and a key for each that changes when what it shows does.
fn parts(
    page: &Page,
    open_jobs: &HashSet<u64>,
    open_steps: &HashSet<(u64, u32)>,
    logs: &HashMap<u64, Loaded<Arc<JobLog>>>,
) -> (Vec<Part>, Vec<String>) {
    let mut parts = vec![Part::Header, Part::Facts, Part::Title("Jobs")];
    let mut keys = vec![
        format!("header:{}:{:?}:{}:{:?}", page.title, page.state, page.at, page.attempt),
        format!("facts:{:?}:{:?}:{}", page.state, page.duration, page.artifacts.len()),
        "title:jobs".to_string(),
    ];
    if let Some(no_jobs) = &page.no_jobs {
        parts.push(Part::NoJobs(no_jobs.clone().into()));
        keys.push(format!("no-jobs:{no_jobs}"));
    }
    for (index, job) in page.jobs.iter().enumerate() {
        let open = open_jobs.contains(&job.id);
        parts.push(Part::Job(index));
        keys.push(format!("job:{}:{:?}:{:?}:{open}:{}", job.id, job.state, job.duration, job.fix.is_some()));
        if !open {
            continue;
        }
        if let Some(no_steps) = &job.no_steps {
            parts.push(Part::Note(no_steps.clone().into()));
            keys.push(format!("no-steps:{}:{no_steps}", job.id));
        }
        for (step_index, step) in job.steps.iter().enumerate() {
            let open = job.has_log && open_steps.contains(&(job.id, step.number));
            parts.push(Part::Step(index, step_index));
            keys.push(format!(
                "step:{}:{}:{:?}:{:?}:{open}:{}",
                job.id, step.number, step.state, step.duration, job.has_log
            ));
            if !open {
                continue;
            }
            let at = format!("{}:{}", job.id, step.number);
            match logs.get(&job.id) {
                Some(Loaded::Ready(log)) => {
                    let lines = log.steps.get(&step.number).map_or(0, Vec::len);
                    if log.truncated && job.steps.first().is_some_and(|first| first.number == step.number) {
                        parts.push(Part::Note("Only the end of this log is shown.".into()));
                        keys.push(format!("truncated:{at}"));
                    }
                    if lines == 0 {
                        parts.push(Part::Note("This step printed nothing.".into()));
                        keys.push(format!("nothing:{at}"));
                    }
                    for line in 0..lines {
                        parts.push(Part::Line(index, step.number, line));
                        keys.push(format!("line:{at}:{line}"));
                    }
                }
                Some(Loaded::Failed(message)) => {
                    parts.push(Part::Note(message.clone().into()));
                    keys.push(format!("failed:{at}:{message}"));
                }
                Some(Loaded::Loading) | None => {
                    parts.push(Part::Loading);
                    keys.push(format!("loading:{at}"));
                }
            }
        }
    }
    if !page.artifacts.is_empty() {
        parts.push(Part::Title("Artifacts"));
        keys.push("title:artifacts".to_string());
        for (index, artifact) in page.artifacts.iter().enumerate() {
            parts.push(Part::Artifact(index));
            keys.push(format!("artifact:{index}:{}:{}", artifact.name, artifact.expired));
        }
    }
    (parts, keys)
}

/// What the page's lines are drawn from.
struct RunPlace {
    page: Arc<Page>,
    logs: HashMap<u64, Loaded<Arc<JobLog>>>,
    store: Entity<Store>,
    view: WeakEntity<ActionRunView>,
    target: PanelTarget,
    open_jobs: HashSet<u64>,
    open_steps: HashSet<(u64, u32)>,
}

impl RunPlace {
    fn part(&self, part: &Part, cx: &App) -> AnyElement {
        let c = colors(cx);
        match part {
            Part::Header => self.header(cx).pb(px(16.)).into_any_element(),
            Part::Facts => div().w_full().pb(px(20.)).child(self.facts(cx)).into_any_element(),
            Part::Title(title) => label(*title, TextSize::Sm, c.foreground)
                .font_weight(FontWeight::SEMIBOLD)
                .pb(px(6.))
                .when(*title != "Jobs", |title| title.pt(px(20.)))
                .into_any_element(),
            Part::Job(index) => self.job_row(*index, cx).into_any_element(),
            Part::Step(job, step) => self.step_row(*job, *step, cx),
            Part::NoJobs(text) => label(text.clone(), TextSize::Xs, c.muted_foreground).into_any_element(),
            Part::Note(text) => {
                label(text.clone(), TextSize::Xs, c.muted_foreground).pl(px(56.)).py(px(4.)).into_any_element()
            }
            Part::Loading => div()
                .pl(px(56.))
                .py(px(6.))
                .text_color(c.muted_stronger_foreground)
                .child(crate::ui::spinner(theme::ControlSize::Small.symbol(), cx))
                .into_any_element(),
            Part::Line(job, step, line) => self.log_line(*job, *step, *line, cx),
            Part::Artifact(index) => self.artifact_row(*index, cx).into_any_element(),
        }
    }

    fn header(&self, cx: &App) -> Div {
        let c = colors(cx);
        let page = &self.page;
        let detail: Vec<String> = [Some(page.file.clone()), Some(format!("on: {}", page.event)), page.attempt.clone()]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect();
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.))
            .child(
                div()
                    .w_full()
                    .text_size(TextSize::Lg)
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.foreground)
                    .child(crate::ui::rich_text::RichText::new("action-run-title", page.title.clone())),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        Chip::new(page.label.clone())
                            .icon(symbol(page.state))
                            .spinning(page.state == RunState::Running)
                            .tone(page.tone.color(c)),
                    )
                    .child(div().flex_1().min_w_0().pt(px(2.)).child(label(
                        format!("{} {} by {}", page.trigger, ago_said(page.at), page.actor),
                        TextSize::Xs,
                        c.muted_foreground,
                    ))),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Chip::branch("action-run-branch", page.branch.clone()))
                    .child(Chip::new(page.sha.clone()).icon("git-commit-horizontal").monospaced(true))
                    .child(
                        label(detail.join(" · "), TextSize::Xs, c.muted_stronger_foreground)
                            .min_w_0()
                            .whitespace_nowrap()
                            .truncate(),
                    ),
            )
    }

    fn facts(&self, cx: &App) -> Div {
        let c = colors(cx);
        let page = &self.page;
        let status = if page.tone == Tone::Neutral { c.foreground } else { page.tone.color(c) };
        let fact = |name: &'static str, value: String, color: Hsla| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(14.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(label(name, TextSize::Xs, c.muted_foreground))
                .child(
                    label(value, TextSize::Sm, color)
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(crate::ui::tabular_numbers())
                        .truncate(),
                )
        };
        layered(cx)
            .py(px(12.))
            .flex()
            .items_start()
            .child(fact("Status", page.label.clone(), status))
            .child(fact("Total duration", page.duration.clone().unwrap_or_else(|| "–".into()), c.foreground))
            .child(fact("Artifacts", page.artifacts.len().to_string(), c.foreground))
    }

    /// A row that lights up under the pointer, its content `inner`.
    fn pressable(&self, group: SharedString, inner: Div, cx: &App) -> Stateful<Div> {
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .w_full()
            .py(px(ROW_MARGIN))
            .child(highlight(group, Radius::MD, edges(ROW_MARGIN, 0., ROW_MARGIN, 0.), false, cx))
            .child(inner.relative())
    }

    fn chevron(open: bool, cx: &App) -> AnyElement {
        icons::symbol(if open { "chevron-down" } else { "chevron-right" }, IconSize::Sm)
            .text_color(colors(cx).muted_stronger_foreground)
            .into_any_element()
    }

    fn job_row(&self, index: usize, cx: &App) -> Stateful<Div> {
        let c = colors(cx);
        let job: &Job = &self.page.jobs[index];
        let open = self.open_jobs.contains(&job.id);
        let (view, id) = (self.view.clone(), job.id);
        let (store, target, run, url, can_rerun) =
            (self.store.clone(), self.target.clone(), self.page.id, job.url.clone(), job.can_rerun);
        let fix = job.fix.clone().map(|fix| {
            let store = self.store.clone();
            ActionButton::new(("action-job-fix", index), "Fix").link().small().help("Have the agent fix it").on_click(
                move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.hand_off(fix.clone());
                        cx.notify();
                    })
                },
            )
        });
        let inner = div()
            .w_full()
            .min_h(px(32.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(Self::chevron(open, cx))
            .child(
                div()
                    .id(("action-job-state", index))
                    .flex_shrink_0()
                    .child(state_icon(job.state, job.tone, IconSize::Md, cx))
                    .tooltip(crate::ui::tooltip(job.label.clone())),
            )
            .child(
                middle_truncated(job.name.clone())
                    .text_size(TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.foreground),
            )
            .child(div().flex_1().min_w(px(6.)))
            .children(fix)
            .when_some(job.duration.clone(), |row, duration| row.child(tabular(duration, c.muted_stronger_foreground)));
        self.pressable(format!("action-job-{}", job.id).into(), inner, cx)
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.toggle_job(id, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let (store, target, open_url) = (store.clone(), target.clone(), url.clone());
                Menu::new()
                    .when(can_rerun, |menu| {
                        menu.item("Run Job Again", move |_, cx| {
                            act(&store, WorkflowRunAction::RerunJob { job_id: id }, "rerun", &target, run, cx)
                        })
                    })
                    .when(!url.is_empty(), |menu| menu.item("Open on GitHub", move |_, cx| cx.open_url(&open_url)))
                    .show(event.position, window, cx);
            })
    }

    fn step_row(&self, job_index: usize, step_index: usize, cx: &App) -> AnyElement {
        let c = colors(cx);
        let job = &self.page.jobs[job_index];
        let step = &job.steps[step_index];
        let open = self.open_steps.contains(&(job.id, step.number));
        let inner = div()
            .w_full()
            .min_h(px(26.))
            .pl(px(30.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div().flex_shrink_0().when(!job.has_log, |chevron| chevron.invisible()).child(Self::chevron(open, cx)),
            )
            .child(state_icon(step.state, step.tone, IconSize::Sm, cx))
            .child(tabular(step.number.to_string(), c.muted_stronger_foreground))
            .child(middle_truncated(step.name.clone()).text_size(TextSize::Xs).text_color(c.foreground))
            .child(div().flex_1().min_w(px(6.)))
            .when_some(step.duration.clone(), |row, duration| {
                row.child(tabular(duration, c.muted_stronger_foreground))
            });
        if !job.has_log {
            return div().w_full().py(px(ROW_MARGIN)).child(inner).into_any_element();
        }
        let (view, job_id, number) = (self.view.clone(), job.id, step.number);
        self.pressable(format!("action-step-{}-{}", job.id, step.number).into(), inner, cx)
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.toggle_step(job_id, number, cx));
            })
            .into_any_element()
    }

    fn log_line(&self, job: usize, step: u32, index: usize, cx: &App) -> AnyElement {
        let c = colors(cx);
        let job = &self.page.jobs[job];
        let Some(Loaded::Ready(log)) = self.logs.get(&job.id) else { return div().into_any_element() };
        let Some(lines) = log.steps.get(&step) else { return div().into_any_element() };
        let Some(line) = lines.get(index) else { return div().into_any_element() };
        let (first, last) = (index == 0, index + 1 == lines.len());
        let color = match line.kind {
            LineKind::Error => c.destructive,
            LineKind::Warning => c.warning,
            LineKind::Notice => c.primary,
            LineKind::Command | LineKind::Debug => c.muted_foreground,
            LineKind::Plain | LineKind::Group => c.foreground,
        };
        div()
            .w_full()
            .pl(px(22.))
            .pr(px(8.))
            .pt(px(if first { 1. + LOG_EDGE } else { 1. }))
            .pb(px(if last { 1. + LOG_EDGE } else { 1. }))
            .when(first, |line| line.rounded_t(px(Radius::MD)))
            .when(last, |line| line.rounded_b(px(Radius::MD)))
            .bg(c.background_secondary)
            .flex()
            .items_start()
            .gap(px(10.))
            .text_size(TextSize::Xs)
            .font_family(theme::mono_font())
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(26.))
                    .flex()
                    .justify_end()
                    .text_color(c.muted_strongest_foreground)
                    .child((index + 1).to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color)
                    .when(line.kind == LineKind::Group, |text| text.font_weight(FontWeight::SEMIBOLD))
                    .child(crate::ui::rich_text::RichText::new(
                        SharedString::from(format!("action-log-{}-{step}-{index}", job.id)),
                        line.text.clone(),
                    )),
            )
            .into_any_element()
    }

    fn artifact_row(&self, index: usize, cx: &App) -> Div {
        let c = colors(cx);
        let artifact = &self.page.artifacts[index];
        div()
            .w_full()
            .min_h(px(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icons::symbol("file", IconSize::Sm).text_color(c.muted_foreground))
            .child(
                label(
                    artifact.name.clone(),
                    TextSize::Xs,
                    if artifact.expired { c.muted_foreground } else { c.foreground },
                )
                .min_w_0()
                .truncate(),
            )
            .child(div().flex_1().min_w(px(6.)))
            .child(label(
                if artifact.expired { "Expired".to_string() } else { artifact.size.clone() },
                TextSize::Xs,
                c.muted_stronger_foreground,
            ))
    }
}

impl Render for ActionRunView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (target, unavailable, notice, version, reads, page, failed, logs) = {
            let store = self.store.read(cx);
            let actions = &store.actions;
            let failed = match &actions.run {
                Loaded::Failed(message) => Some(message.clone()),
                _ => None,
            };
            (
                store.panel_target(),
                store.actions_unavailable(),
                actions.notice.clone(),
                store.workspace_version,
                actions.reads,
                actions.run_of(self.id).cloned(),
                failed,
                actions.logs.clone(),
            )
        };
        let Some(target) = target else { return div().size_full() };
        if unavailable.is_none() {
            let finished = page.as_ref().is_some_and(|page| page.state.finished());
            self.follow(RunTrigger { target: target.clone(), version, asked: self.asked }, finished, cx);
        }
        if let Some(page) = &page {
            self.open_failures(page);
        }
        let bar = panel_bar(self.bar(page.as_ref(), &target, cx), false, cx);
        let body = match (unavailable, &page, failed) {
            (Some(reason), _, _) => panel_message(reason, false, cx),
            (None, Some(page), _) => self.page_view(page, logs, reads, &target, cx),
            (None, None, Some(message)) => panel_message(message, true, cx),
            (None, None, None) => panel_loading(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .when_some(notice, |column, notice| {
                column.child(notice_bar(&notice, &self.store, Store::dismiss_actions_notice, cx))
            })
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// The room above a log's first line and under its last.
const LOG_EDGE: f32 = 8.;

/// When a run started or how long it took, after its symbol.
fn run_fact(symbol: &str, text: String) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.))
        .whitespace_nowrap()
        .child(icons::symbol(symbol, IconSize::Xs))
        .child(text)
}

/// "5m ago", or "just now".
pub(super) fn ago_said(at: f64) -> String {
    match ago(at) {
        now if now == "now" => "just now".to_string(),
        ago => format!("{ago} ago"),
    }
}
