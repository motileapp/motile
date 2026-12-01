//! The GitHub Actions tabs' state: the repository's runs, the run a tab shows with what its jobs
//! printed, the action that runs on it and what the last one said. The answers are read off the
//! main thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_protocol::wire::{RunFilter, RunState, WorkflowRunAction};
use serde::Deserialize;
use serde_json::Value;

use super::pull_requests::{Notice, Tone};
use crate::panel::state::{Loaded, PanelTarget};
use crate::store::Store;

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
}

/// The repository's runs as the list tab shows them.
#[derive(Deserialize, Clone, Debug)]
pub struct List {
    /// "5,101 workflow runs".
    pub total: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub workflows: Vec<Workflow>,
    #[serde(default)]
    pub rows: Vec<RunRow>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct RunRow {
    pub id: u64,
    pub number: u64,
    pub title: String,
    pub workflow: String,
    pub state: RunState,
    pub label: String,
    pub tone: Tone,
    pub branch: String,
    pub byline: String,
    pub at: f64,
    pub duration: String,
    pub url: String,
    pub can_cancel: bool,
    pub can_rerun: bool,
}

/// A run as its tab shows it.
#[derive(Deserialize, Clone, Debug)]
pub struct Page {
    pub id: u64,
    pub number: u64,
    pub title: String,
    pub file: String,
    pub event: String,
    pub url: String,
    pub state: RunState,
    pub label: String,
    pub tone: Tone,
    pub trigger: String,
    pub at: f64,
    pub actor: String,
    pub sha: String,
    pub branch: String,
    #[serde(default)]
    pub attempt: Option<String>,
    #[serde(default)]
    pub duration: Option<String>,
    #[serde(default)]
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    pub can_cancel: bool,
    pub can_rerun: bool,
    pub can_rerun_failed: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub name: String,
    pub state: RunState,
    pub label: String,
    pub tone: Tone,
    #[serde(default)]
    pub duration: Option<String>,
    pub url: String,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The prompt that has the agent fix it.
    #[serde(default)]
    pub fix: Option<String>,
    pub can_rerun: bool,
    pub has_log: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Step {
    pub number: u32,
    pub name: String,
    pub state: RunState,
    pub tone: Tone,
    #[serde(default)]
    pub duration: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Artifact {
    pub name: String,
    pub size: String,
    pub expired: bool,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Group,
    Error,
    Warning,
    Notice,
    Command,
    Debug,
    #[serde(other)]
    Plain,
}

#[derive(Deserialize, Clone, Debug)]
pub struct LogLine {
    pub text: SharedString,
    pub kind: LineKind,
}

/// What a finished job printed, by the step that printed it.
#[derive(Debug, Default)]
pub struct JobLog {
    pub steps: HashMap<u32, Vec<LogLine>>,
    /// Only the end of it was read.
    pub truncated: bool,
}

#[derive(Deserialize)]
struct RawStepLog {
    number: u32,
    #[serde(default)]
    lines: Vec<LogLine>,
}

fn read_log(answer: Value) -> Result<Arc<JobLog>, String> {
    let steps: Vec<RawStepLog> = serde_json::from_value(answer["steps"].clone())
        .map_err(|error| format!("The log couldn't be read: {error}"))?;
    Ok(Arc::new(JobLog {
        steps: steps.into_iter().map(|step| (step.number, step.lines)).collect(),
        truncated: answer["truncated"].as_bool().unwrap_or(false),
    }))
}

fn read_list(answer: Value) -> Result<Arc<List>, String> {
    serde_json::from_value(answer).map(Arc::new).map_err(|error| format!("The runs couldn't be read: {error}"))
}

fn read_page(value: Value) -> Result<Arc<Page>, String> {
    serde_json::from_value(value).map(Arc::new).map_err(|error| format!("The run couldn't be read: {error}"))
}

/// The states the list can be narrowed to, by the key they are kept under.
pub const FILTERS: [(&str, &str, Option<RunFilter>); 6] = [
    ("", "All", None),
    ("in_progress", "In Progress", Some(RunFilter::InProgress)),
    ("queued", "Queued", Some(RunFilter::Queued)),
    ("success", "Success", Some(RunFilter::Success)),
    ("failure", "Failure", Some(RunFilter::Failure)),
    ("cancelled", "Cancelled", Some(RunFilter::Cancelled)),
];

/// What the list shows: of one workflow or all, of the folder's branch or all, in a state or any.
#[derive(Clone, PartialEq, Debug)]
pub struct ListFilter {
    pub workflow: Option<u64>,
    pub this_branch: bool,
    /// A key of `FILTERS`.
    pub state: &'static str,
}

impl ListFilter {
    fn run_filter(&self) -> Option<RunFilter> {
        FILTERS.iter().find(|(key, _, _)| *key == self.state).and_then(|found| found.2)
    }
}

pub struct Actions {
    pub list: Loaded<Arc<List>>,
    pub run: Loaded<Arc<Page>>,
    /// What each job of the run shown printed, by the job.
    pub logs: HashMap<u64, Loaded<Arc<JobLog>>>,
    pub notice: Option<Notice>,
    /// The list or the run is being read, whose button to read it again turns meanwhile.
    pub reading_list: bool,
    pub reading_run: bool,
    /// The key of the button whose action runs.
    pub working: Option<String>,
    /// Counts up with every answer that set the list or the run.
    pub reads: u64,
    /// Counts up with every action that worked, so the list is read again.
    pub acted: u64,
    /// The workflow whose runs the list shows, by project, while the app runs.
    workflows: HashMap<String, u64>,
    list_key: Option<String>,
    run_key: Option<String>,
    next_id: u64,
    notice_task: Option<Task<()>>,
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            list: Loaded::Loading,
            run: Loaded::Loading,
            logs: HashMap::new(),
            notice: None,
            reading_list: false,
            reading_run: false,
            working: None,
            reads: 0,
            acted: 0,
            workflows: HashMap::new(),
            list_key: None,
            run_key: None,
            next_id: 0,
            notice_task: None,
        }
    }
}

impl Actions {
    /// The run, when it is the one with that id.
    pub fn run_of(&self, id: u64) -> Option<&Arc<Page>> {
        self.run.value().filter(|page| page.id == id)
    }

    pub fn workflow(&self, project_id: &str) -> Option<u64> {
        self.workflows.get(project_id).copied()
    }

    pub fn choose_workflow(&mut self, workflow: Option<u64>, project_id: &str) {
        match workflow {
            Some(workflow) => self.workflows.insert(project_id.to_string(), workflow),
            None => self.workflows.remove(project_id),
        };
    }

    /// A run of the list still goes, so the list is read again sooner.
    pub fn list_runs(&self) -> bool {
        self.list.value().is_some_and(|list| list.rows.iter().any(|row| !row.state.finished()))
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// A job that runs again has no log yet, and one whose log couldn't be read while it ran can
    /// be read once it finished.
    fn show(&mut self, page: Arc<Page>) {
        for job in &page.jobs {
            if !job.has_log || matches!(self.logs.get(&job.id), Some(Loaded::Failed(_))) {
                self.logs.remove(&job.id);
            }
        }
        self.run = Loaded::Ready(page);
        self.reads += 1;
    }
}

fn base(target: &PanelTarget) -> (String, String, Option<String>) {
    (target.server_id.clone(), target.project_id.clone(), target.thread_id.clone())
}

impl Store {
    /// Why the Actions tabs have nothing to show here, when they haven't.
    pub fn actions_unavailable(&self) -> Option<String> {
        if let Some(reason) = self.pull_requests_unavailable() {
            return Some(reason);
        }
        let target = self.panel_target()?;
        let server = self.server(Some(&target.server_id))?;
        (server.protocol_version < 45).then(|| format!("Update {} to see its GitHub Actions here.", server.short_name))
    }

    /// Asks the server for the latest runs the filter lets through.
    pub fn load_workflow_runs(&mut self, target: &PanelTarget, filter: &ListFilter) {
        let key = format!("{}/{}/{}/{}", target.key, filter.workflow.unwrap_or(0), filter.this_branch, filter.state);
        if self.actions.list_key.as_ref() != Some(&key) {
            self.actions.list_key = Some(key.clone());
            self.actions.list = Loaded::Loading;
        }
        let (server_id, project_id, thread_id) = base(target);
        let command = Command::WorkflowRuns {
            server_id,
            project_id,
            thread_id,
            workflow: filter.workflow,
            this_branch: filter.this_branch,
            state: filter.run_filter(),
        };
        self.actions.reading_list = true;
        self.ask_read(command, read_list, move |store, result, cx| {
            if store.actions.list_key.as_ref() != Some(&key) {
                return;
            }
            store.actions.reading_list = false;
            match result.map_err(String::from).and_then(|read| read) {
                Ok(list) => {
                    store.actions.list = Loaded::Ready(list);
                    store.actions.reads += 1;
                }
                Err(error) if store.actions.list.value().is_none() => store.actions.list = Loaded::Failed(error),
                Err(error) => store.say_actions(error, true, cx),
            }
        });
    }

    /// Asks the server for the run. What is shown of it stays until the answer is there, unless
    /// it is another one.
    pub fn load_workflow_run(&mut self, target: &PanelTarget, id: u64) {
        let key = format!("{}/{id}", target.key);
        if self.actions.run_key.as_ref() != Some(&key) {
            self.actions.run_key = Some(key.clone());
            self.actions.run = Loaded::Loading;
            self.actions.logs.clear();
            self.actions.notice = None;
        }
        let (server_id, project_id, thread_id) = base(target);
        let command = Command::WorkflowRun { server_id, project_id, thread_id, run_id: id };
        self.actions.reading_run = true;
        let read = |answer: Value| read_page(answer["page"].clone());
        self.ask_read(command, read, move |store, result, cx| {
            if store.actions.run_key.as_ref() != Some(&key) {
                return;
            }
            store.actions.reading_run = false;
            match result.map_err(String::from).and_then(|read| read) {
                Ok(page) => store.actions.show(page),
                Err(error) if store.actions.run.value().is_none() => store.actions.run = Loaded::Failed(error),
                Err(error) => store.say_actions(error, true, cx),
            }
        });
    }

    /// Asks the server for what the job printed, once.
    pub fn load_job_log(&mut self, target: &PanelTarget, job_id: u64) {
        if self.actions.logs.contains_key(&job_id) {
            return;
        }
        let Some(key) = self.actions.run_key.clone() else { return };
        self.actions.logs.insert(job_id, Loaded::Loading);
        let (server_id, project_id, thread_id) = base(target);
        let command = Command::JobLog { server_id, project_id, thread_id, job_id };
        self.ask_read(command, read_log, move |store, result, _| {
            if store.actions.run_key.as_ref() != Some(&key) {
                return;
            }
            let loaded = match result.map_err(String::from).and_then(|read| read) {
                Ok(log) => Loaded::Ready(log),
                Err(error) => Loaded::Failed(error),
            };
            store.actions.logs.insert(job_id, loaded);
            store.actions.reads += 1;
        });
    }

    /// Cancels or runs again the run. `key` names the button it came from, which waits meanwhile.
    pub fn workflow_run_act(&mut self, action: WorkflowRunAction, key: String, target: &PanelTarget, id: u64) {
        if self.actions.working.is_some() {
            return;
        }
        self.actions.working = Some(key);
        self.actions.notice = None;
        let (server_id, project_id, thread_id) = base(target);
        let command = Command::WorkflowRunAction { server_id, project_id, thread_id, run_id: id, action };
        let shown = self.actions.run_key.clone();
        let read = |answer: Value| {
            let title = answer["title"].as_str().unwrap_or_default().to_string();
            read_page(answer["page"].clone()).map(|page| (title, page))
        };
        self.ask_read(command, read, move |store, result, cx| {
            store.actions.working = None;
            match result.map_err(String::from).and_then(|read| read) {
                Ok((title, page)) => {
                    let same = store.actions.run_key == shown && store.actions.run_of(page.id).is_some();
                    if same {
                        store.actions.show(page);
                    }
                    store.actions.acted += 1;
                    store.say_actions(title, false, cx);
                }
                Err(error) => store.say_actions(error, true, cx),
            }
        });
    }

    /// What worked goes away by itself; what failed stays until it is closed.
    fn say_actions(&mut self, text: String, failed: bool, cx: &mut Context<Self>) {
        let id = self.actions.next_id();
        self.actions.notice = Some(Notice { id, text, failed, url: None });
        if failed {
            return;
        }
        self.actions.notice_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |store, cx| {
                if store.actions.notice.as_ref().is_some_and(|notice| notice.id == id) {
                    store.actions.notice = None;
                    cx.notify();
                }
            });
        }));
    }

    pub fn dismiss_actions_notice(&mut self) {
        self.actions.notice = None;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{LineKind, read_list, read_log, read_page};

    #[test]
    fn a_list_reads_its_rows_and_workflows() {
        let list = read_list(json!({
            "total": "2 workflow runs",
            "branch": "greet",
            "workflows": [{ "id": 101, "name": "CI" }],
            "rows": [{
                "id": 7, "number": 951, "title": "Ship it", "workflow": "CI", "state": "in_progress",
                "label": "In progress", "tone": "process", "branch": "greet",
                "byline": "CI #951: Commit c935c61 pushed by yekta", "at": 1.0, "duration": "In progress",
                "url": "https://github.com/a/b/actions/runs/7", "can_cancel": true, "can_rerun": false
            }]
        }))
        .unwrap();
        assert_eq!(list.branch.as_deref(), Some("greet"));
        assert_eq!(list.workflows[0].name, "CI");
        assert_eq!((list.rows[0].number, list.rows[0].can_cancel), (951, true));
    }

    #[test]
    fn a_page_reads_its_jobs_steps_and_artifacts() {
        let page = read_page(json!({
            "id": 7, "number": 951, "title": "Ship it", "workflow": "CI", "file": "ci.yml", "event": "push",
            "url": "", "state": "failure", "label": "Failure", "tone": "danger", "trigger": "Triggered via push",
            "at": 1.0, "actor": "yekta", "sha": "c935c61", "branch": "main", "attempt": null, "duration": "2m",
            "jobs": [{
                "id": 1, "name": "test", "state": "failure", "label": "Failure", "tone": "danger",
                "duration": "1m", "url": "", "fix": "Fix it", "can_rerun": true, "has_log": true,
                "steps": [{ "number": 1, "name": "Run", "state": "timed_out", "tone": "danger", "duration": null }]
            }],
            "artifacts": [{ "name": "build", "size": "28.4 MB", "expired": false }],
            "can_cancel": false, "can_rerun": true, "can_rerun_failed": true
        }))
        .unwrap();
        assert_eq!(page.jobs[0].steps[0].state, motile_protocol::wire::RunState::TimedOut);
        assert_eq!(page.jobs[0].fix.as_deref(), Some("Fix it"));
        assert_eq!(page.artifacts[0].size, "28.4 MB");
    }

    #[test]
    fn a_log_reads_its_lines_by_step() {
        let log = read_log(json!({
            "steps": [{ "number": 2, "lines": [
                { "text": "Run tests", "kind": "group" },
                { "text": "boom", "kind": "error" },
                { "text": "odd", "kind": "something_new" }
            ] }],
            "truncated": true
        }))
        .unwrap();
        let kinds: Vec<LineKind> = log.steps[&2].iter().map(|line| line.kind).collect();
        assert_eq!(kinds, vec![LineKind::Group, LineKind::Error, LineKind::Plain]);
        assert!(log.truncated);
    }
}
