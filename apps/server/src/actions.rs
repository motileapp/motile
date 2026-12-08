//! The repository's GitHub Actions, read and acted on with GitHub's `gh` in a folder of the
//! repository: its workflows, their runs, a run's jobs and what a job printed.

use std::time::Duration;

use anyhow::Context;
use motile_protocol::wire::{
    ActionsWorkflow, Artifact, RunFilter, RunState, WorkflowJob, WorkflowRun, WorkflowRunAction, WorkflowRunDetail,
    WorkflowStep,
};
use serde_json::Value;

use crate::agents::environment::Environment;
use crate::git::{command, run};
use crate::pull_requests::time;

const READ_TIMEOUT: Duration = Duration::from_secs(30);
const ACTION_TIMEOUT: Duration = Duration::from_secs(60);
/// The most of a job's log that is sent, its end kept: that is where it failed.
const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;
const RUNS: &str = "50";

/// The latest runs, the newest first, and how many GitHub has of them.
pub async fn runs(
    folder: &str,
    environment: &Environment,
    workflow: Option<u64>,
    branch: Option<&str>,
    state: Option<RunFilter>,
) -> anyhow::Result<(u64, Vec<WorkflowRun>)> {
    let path = match workflow {
        Some(id) => format!("repos/{{owner}}/{{repo}}/actions/workflows/{id}/runs"),
        None => "repos/{owner}/{repo}/actions/runs".to_string(),
    };
    let mut fields = vec![format!("per_page={RUNS}")];
    if let Some(branch) = branch {
        fields.push(format!("branch={branch}"));
    }
    if let Some(state) = state {
        fields.push(format!("status={}", filter_name(state)));
    }
    let listed = get(folder, environment, &path, &fields).await?;
    let runs = listed["workflow_runs"].as_array().into_iter().flatten().filter_map(read_run).collect();
    Ok((listed["total_count"].as_u64().unwrap_or(0), runs))
}

fn filter_name(state: RunFilter) -> &'static str {
    match state {
        RunFilter::InProgress => "in_progress",
        RunFilter::Queued => "queued",
        RunFilter::Success => "success",
        RunFilter::Failure => "failure",
        RunFilter::Cancelled => "cancelled",
    }
}

/// The branch the folder has checked out.
pub async fn checked_out(folder: &str, environment: &Environment) -> anyhow::Result<String> {
    let arguments = ["symbolic-ref", "--quiet", "--short", "HEAD"];
    let branch = run(command("git", folder, environment, &arguments), None, READ_TIMEOUT).await;
    Ok(branch.context("This folder has no branch checked out.")?.trim().to_string())
}

/// The repository's workflows, by name.
pub async fn workflows(folder: &str, environment: &Environment) -> anyhow::Result<Vec<ActionsWorkflow>> {
    let listed = get(folder, environment, "repos/{owner}/{repo}/actions/workflows", &["per_page=100".into()]).await?;
    let mut workflows: Vec<ActionsWorkflow> = listed["workflows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|workflow| {
            Some(ActionsWorkflow {
                id: workflow["id"].as_u64()?,
                name: text(&workflow["name"]),
                path: text(&workflow["path"]),
            })
        })
        .collect();
    workflows.sort_by_key(|workflow| workflow.name.to_lowercase());
    Ok(workflows)
}

/// The run with its jobs, their steps and what it kept.
pub async fn detail(folder: &str, environment: &Environment, id: u64) -> anyhow::Result<WorkflowRunDetail> {
    let run_path = format!("repos/{{owner}}/{{repo}}/actions/runs/{id}");
    let jobs_path = format!("{run_path}/jobs");
    let artifacts_path = format!("{run_path}/artifacts");
    let page = ["per_page=100".to_string()];
    let (found, jobs, artifacts) = tokio::join!(
        get(folder, environment, &run_path, &[]),
        get(folder, environment, &jobs_path, &page),
        get(folder, environment, &artifacts_path, &page),
    );
    let run = read_run(&found?).with_context(|| format!("GitHub has no run {id} in this repository."))?;
    Ok(WorkflowRunDetail {
        run,
        jobs: jobs?["jobs"].as_array().into_iter().flatten().filter_map(read_job).collect(),
        artifacts: artifacts.map(|listed| read_artifacts(&listed)).unwrap_or_default(),
    })
}

/// The job's steps and what it printed, cut to its end when it is too long.
pub async fn log(
    folder: &str,
    environment: &Environment,
    job_id: u64,
) -> anyhow::Result<(Vec<WorkflowStep>, String, bool)> {
    let job_path = format!("repos/{{owner}}/{{repo}}/actions/jobs/{job_id}");
    let log_path = format!("{job_path}/logs");
    let arguments = ["api", "--allow-escape-sequences", &log_path];
    let (job, log) = tokio::join!(
        get(folder, environment, &job_path, &[]),
        run(command("gh", folder, environment, &arguments), None, READ_TIMEOUT)
    );
    let job = read_job(&job?).context("GitHub has no such job in this repository.")?;
    let log = log.map_err(|_| match job.state.finished() {
        true => anyhow::anyhow!("GitHub has no log of this job."),
        false => anyhow::anyhow!("Its log shows once the job finishes."),
    })?;
    let (log, truncated) = tail(log);
    Ok((job.steps, log, truncated))
}

/// The end of the log, from a line on, when it is too long, and whether it was cut.
fn tail(log: String) -> (String, bool) {
    if log.len() <= MAX_LOG_BYTES {
        return (log, false);
    }
    let from = log.len() - MAX_LOG_BYTES;
    let start = log.as_bytes()[from..].iter().position(|byte| *byte == b'\n').map_or(log.len(), |at| from + at + 1);
    (log[start..].to_string(), true)
}

/// Does the action to the run.
pub async fn act(folder: &str, environment: &Environment, id: u64, action: WorkflowRunAction) -> anyhow::Result<()> {
    let id = id.to_string();
    let job;
    let arguments: Vec<&str> = match action {
        WorkflowRunAction::Cancel => vec!["run", "cancel", &id],
        WorkflowRunAction::Rerun => vec!["run", "rerun", &id],
        WorkflowRunAction::RerunFailed => vec!["run", "rerun", &id, "--failed"],
        WorkflowRunAction::RerunJob { job_id } => {
            job = job_id.to_string();
            vec!["run", "rerun", "--job", &job]
        }
    };
    run(command("gh", folder, environment, &arguments), None, ACTION_TIMEOUT).await?;
    Ok(())
}

/// What GitHub's REST API answers at the path, `fields` its query.
async fn get(folder: &str, environment: &Environment, path: &str, fields: &[String]) -> anyhow::Result<Value> {
    let mut arguments = vec!["api", "--method", "GET", path];
    for field in fields {
        arguments.extend(["-f", field.as_str()]);
    }
    let answer = run(command("gh", folder, environment, &arguments), None, READ_TIMEOUT).await?;
    serde_json::from_str(&answer).context("GitHub's answer couldn't be read.")
}

fn read_run(found: &Value) -> Option<WorkflowRun> {
    let actor = found["triggering_actor"]["login"].as_str().or(found["actor"]["login"].as_str()).unwrap_or("ghost");
    Some(WorkflowRun {
        id: found["id"].as_u64()?,
        number: found["run_number"].as_u64().unwrap_or(0),
        attempt: found["run_attempt"].as_u64().unwrap_or(1) as u32,
        title: title(found),
        workflow: text(&found["name"]),
        path: text(&found["path"]),
        branch: text(&found["head_branch"]),
        sha: text(&found["head_sha"]),
        event: text(&found["event"]),
        actor: actor.to_string(),
        pull_requests: found["pull_requests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pull_request| pull_request["number"].as_u64())
            .collect(),
        state: state(&found["status"], &found["conclusion"]),
        created_at: time(&found["created_at"]).unwrap_or(0.0),
        started_at: time(&found["run_started_at"]),
        updated_at: time(&found["updated_at"]).unwrap_or(0.0),
        url: text(&found["html_url"]),
    })
}

/// The run's title, whole: GitHub cuts a long one short with "…", but not the commit it names.
fn title(found: &Value) -> String {
    let shown = text(&found["display_title"]);
    let Some(cut) = shown.strip_suffix('…') else { return shown };
    let message = found["head_commit"]["message"].as_str().unwrap_or_default();
    let first = message.lines().next().unwrap_or_default().trim();
    match first.starts_with(cut) {
        true => first.to_string(),
        false => shown,
    }
}

fn read_job(found: &Value) -> Option<WorkflowJob> {
    Some(WorkflowJob {
        id: found["id"].as_u64()?,
        name: text(&found["name"]),
        state: state(&found["status"], &found["conclusion"]),
        started_at: time(&found["started_at"]),
        completed_at: time(&found["completed_at"]),
        url: text(&found["html_url"]),
        steps: found["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|step| WorkflowStep {
                number: step["number"].as_u64().unwrap_or(0) as u32,
                name: text(&step["name"]),
                state: state(&step["status"], &step["conclusion"]),
                started_at: time(&step["started_at"]),
                completed_at: time(&step["completed_at"]),
            })
            .collect(),
    })
}

fn read_artifacts(listed: &Value) -> Vec<Artifact> {
    let artifacts = listed["artifacts"].as_array().into_iter().flatten();
    artifacts
        .map(|artifact| Artifact {
            name: text(&artifact["name"]),
            size: artifact["size_in_bytes"].as_u64().unwrap_or(0),
            expired: artifact["expired"].as_bool().unwrap_or(false),
        })
        .collect()
}

/// Where GitHub's status and conclusion say a run, a job or a step is.
fn state(status: &Value, conclusion: &Value) -> RunState {
    match (status.as_str().unwrap_or_default(), conclusion.as_str().unwrap_or_default()) {
        ("completed", "success") => RunState::Success,
        ("completed", "failure" | "startup_failure") => RunState::Failure,
        ("completed", "cancelled") => RunState::Cancelled,
        ("completed", "skipped") => RunState::Skipped,
        ("completed", "timed_out") => RunState::TimedOut,
        ("completed", "action_required") => RunState::ActionRequired,
        ("completed", _) => RunState::Neutral,
        ("in_progress", _) => RunState::Running,
        ("waiting" | "requested" | "pending", _) => RunState::Waiting,
        _ => RunState::Queued,
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_run_is_read_as_github_lists_it() {
        let found = json!({
            "id": 951, "run_number": 12, "run_attempt": 2, "display_title": "Ship it", "name": "Release",
            "path": ".github/workflows/release.yml", "head_branch": "main", "head_sha": "c935c61", "event": "push",
            "status": "in_progress", "conclusion": null, "actor": {"login": "ana"}, "triggering_actor": {"login": "bo"},
            "pull_requests": [{"number": 7}], "created_at": "2026-12-01T18:00:00Z", "run_started_at": "2026-12-01T18:00:05Z",
            "updated_at": "2026-12-01T18:01:00Z", "html_url": "https://github.com/acme/app/actions/runs/951"
        });
        let run = read_run(&found).unwrap();
        assert_eq!((run.id, run.number, run.attempt), (951, 12, 2));
        assert_eq!((run.actor.as_str(), run.state), ("bo", RunState::Running));
        assert_eq!(run.pull_requests, vec![7]);
        assert_eq!(run.started_at.unwrap() - run.created_at, 5.0);
    }

    #[test]
    fn a_title_github_cut_short_is_read_whole_from_its_commit() {
        let whole = "server: Update the server in place, without stopping its agents (#992)";
        let cut = json!({"display_title": "server: Update the server in place, without stoppin…", "head_commit": {"message": format!("{whole}\n\nMore.")}});
        assert_eq!(title(&cut), whole);
        let other = json!({"display_title": "Ship it…", "head_commit": {"message": "Something else"}});
        assert_eq!(title(&other), "Ship it…");
    }

    #[test]
    fn states_are_read_from_status_and_conclusion() {
        let cases = [
            ("completed", Some("success"), RunState::Success),
            ("completed", Some("startup_failure"), RunState::Failure),
            ("completed", Some("stale"), RunState::Neutral),
            ("waiting", None, RunState::Waiting),
            ("queued", None, RunState::Queued),
        ];
        for (status, conclusion, expected) in cases {
            assert_eq!(state(&json!(status), &json!(conclusion)), expected);
        }
    }

    #[test]
    fn a_long_log_keeps_its_end_from_a_line_on() {
        let line = "x".repeat(99) + "\n";
        let log = line.repeat(MAX_LOG_BYTES / 100 + 10) + "the end\n";
        let (kept, truncated) = tail(log);
        assert!(truncated && kept.len() <= MAX_LOG_BYTES);
        assert!(kept.starts_with('x') && kept.ends_with("the end\n"));
    }
}
