//! A project's repository, read and changed with the `git` program: its branches, what isn't
//! committed or pushed, the commits, pushes and pull requests a client asks for, and the worktrees
//! of the threads that work in one of their own. Pull requests are GitHub's, through its `gh`
//! program.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::wire::{Branch, Change, ChangedFile, GitStatus, PullRequest};
use tokio::io::AsyncReadExt;
use tokio::process::{ChildStdout, Command};
use tokio::sync::{Mutex, Semaphore, watch};

use crate::agents::environment::Environment;
use crate::platform::{StopOnDrop, output_given};

const QUICK: Duration = Duration::from_secs(30);
/// Caps concurrent status/branch pipelines so a reconnect storm doesn't thrash disk and memory.
const MAX_CONCURRENT_READS: usize = 4;

type StatusResult = Option<(GitStatus, Vec<ChangedFile>, String)>;
type BranchesResult = Result<Vec<Branch>, String>;

static READ_LIMIT: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(MAX_CONCURRENT_READS));
static STATUS_IN_FLIGHT: LazyLock<InFlight<StatusResult>> = LazyLock::new(InFlight::default);
static BRANCHES_IN_FLIGHT: LazyLock<InFlight<BranchesResult>> = LazyLock::new(InFlight::default);

struct InFlight<V> {
    runs: std::sync::Mutex<HashMap<String, Run<V>>>,
    serial: std::sync::atomic::AtomicU64,
}

/// The newest run for a key. Until it starts, callers join it.
struct Run<V> {
    serial: u64,
    started: bool,
    value: watch::Receiver<Option<V>>,
}

impl<V> InFlight<V> {
    fn runs(&self) -> std::sync::MutexGuard<'_, HashMap<String, Run<V>>> {
        self.runs.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<V> Default for InFlight<V> {
    fn default() -> Self {
        Self { runs: std::sync::Mutex::default(), serial: std::sync::atomic::AtomicU64::new(0) }
    }
}

struct RemoveOnDrop<V: 'static> {
    map: &'static InFlight<V>,
    key: String,
    serial: u64,
}

impl<V: 'static> Drop for RemoveOnDrop<V> {
    fn drop(&mut self) {
        let mut runs = self.map.runs();
        if runs.get(&self.key).is_some_and(|run| run.serial == self.serial) {
            runs.remove(&self.key);
        }
    }
}

impl<V: Clone + Send + Sync + 'static> InFlight<V> {
    /// Shares a run among the callers for `key` that asked before it started, so that each gets
    /// what was there when it asked. Callers that come while a run works share the one after it.
    async fn run(&'static self, key: String, work: impl Future<Output = V> + Send + 'static) -> Option<V> {
        let mut value = {
            let mut runs = self.runs();
            match runs.get(&key) {
                Some(run) if !run.started => run.value.clone(),
                working => {
                    let before = working.map(|run| run.value.clone());
                    let serial = self.serial.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let (tx, value) = watch::channel(None);
                    runs.insert(key.clone(), Run { serial, started: false, value: value.clone() });
                    tokio::spawn(async move {
                        let guard = RemoveOnDrop { map: self, key, serial };
                        if let Some(mut before) = before {
                            let _ = before.wait_for(Option::is_some).await;
                        }
                        let _permit = READ_LIMIT.acquire().await;
                        if let Some(run) = self.runs().get_mut(&guard.key).filter(|run| run.serial == serial) {
                            run.started = true;
                        }
                        let done = work.await;
                        drop(guard);
                        let _ = tx.send(Some(done));
                    });
                    value
                }
            }
        };
        value.wait_for(Option::is_some).await.ok().and_then(|done| done.clone())
    }
}
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a repository's fetch stands for the ones the clients ask for as they open a thread.
const FETCH_FRESH: Duration = Duration::from_secs(15);
const FETCH_FRESH_VARIABLE: &str = "MOTILE_FETCH_FRESH_SECONDS";
const NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
/// A commit runs the repository's hooks, which may run its tests.
const COMMIT_TIMEOUT: Duration = Duration::from_secs(600);
/// A worktree of a large repository takes a while to check out.
const WORKTREE_TIMEOUT: Duration = Duration::from_secs(300);
/// Staging a folder reads every file in it that git hasn't seen.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(120);
const REFUSAL_CHARS: usize = 2000;
/// The refs that keep the snapshots of the threads, each named after its thread.
const SNAPSHOTS: &str = "refs/motile/threads";
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// A patch beyond this is cut; nobody reads more of it in a client.
pub(crate) const MAX_PATCH_BYTES: usize = 4 * 1024 * 1024;

/// Whether the folder is inside a git repository, read from the folders themselves.
pub fn in_repository(folder: &str) -> bool {
    Path::new(folder).ancestors().any(|folder| folder.join(".git").exists())
}

/// The branch checked out in the folder, read from git's own files, or the start of the commit
/// on a detached HEAD.
pub fn current_branch(path: &str) -> Option<String> {
    let head = head_file(path)?;
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_string()),
        None => Some(head.chars().take(7).collect()),
    }
}

/// The branch checked out in the folder, read from git's own files. `None` on a detached HEAD.
pub fn checked_out_branch(path: &str) -> Option<String> {
    head_file(path)?.strip_prefix("ref: refs/heads/").map(str::to_string)
}

fn head_file(path: &str) -> Option<String> {
    let dot_git = Path::new(path).join(".git");
    // In a worktree `.git` is a file that points at the real folder.
    let git_dir = match std::fs::read_to_string(&dot_git) {
        Ok(pointer) => Path::new(path).join(pointer.trim().strip_prefix("gitdir:")?.trim()),
        Err(_) => dot_git,
    };
    Some(std::fs::read_to_string(git_dir.join("HEAD")).ok()?.trim().to_string())
}

/// Where the folder's repository was cloned from, as `github.com/owner/name`, read from git's own
/// files: its `origin`, or its first remote.
pub fn origin_of(path: &str) -> Option<String> {
    let dot_git = Path::new(path).join(".git");
    let git_dir = match std::fs::read_to_string(&dot_git) {
        Ok(pointer) => Path::new(path).join(pointer.trim().strip_prefix("gitdir:")?.trim()),
        Err(_) => dot_git,
    };
    // A worktree's own folder points at the repository's, which holds the config.
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim()),
        Err(_) => git_dir,
    };
    let config = std::fs::read_to_string(common.join("config")).ok()?;
    let urls = remote_urls(&config);
    let (_, url) = urls.iter().find(|(name, _)| name == "origin").or(urls.first())?;
    repository_key(url)
}

/// Each remote of a git config with its URL, in the order they are written.
fn remote_urls(config: &str) -> Vec<(String, String)> {
    let mut urls = Vec::new();
    let mut remote: Option<String> = None;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            remote = line.strip_prefix("[remote \"").and_then(|rest| rest.strip_suffix("\"]")).map(str::to_string);
            continue;
        }
        let Some(name) = &remote else { continue };
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.trim() == "url" && !urls.iter().any(|(known, _)| known == name) {
            urls.push((name.clone(), config_value(value)));
        }
    }
    urls
}

/// A git config value as git reads it: without its quotes, and with `\\`, `\"`, `\t` and `\n`
/// undone, as in a Windows path git writes `C:\\Users`.
fn config_value(raw: &str) -> String {
    let mut value = String::new();
    let mut characters = raw.trim().chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {}
            '\\' => match characters.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some(escaped) => value.push(escaped),
                None => {}
            },
            character => value.push(character),
        }
    }
    value
}

/// The same repository's URLs alike: `git@github.com:owner/name.git` and
/// `https://github.com/owner/name` are both `github.com/owner/name`.
fn repository_key(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let local = url.starts_with('/') || motile_protocol::paths::is_drive_path(url);
    if let Some(path) = url.strip_prefix("file://").or(local.then_some(url)) {
        let path = path.strip_prefix('/').filter(|drive| motile_protocol::paths::is_drive_path(drive)).unwrap_or(path);
        return Some(path.to_string());
    }
    let (address, has_scheme) = url.split_once("://").map_or((url, false), |(_, rest)| (rest, true));
    let address = address.split_once('@').map_or(address, |(_, rest)| rest);
    let split = address.find(['/', ':'])?;
    let (host, path) = (&address[..split], &address[split + 1..]);
    // `ssh://host:22/owner/name` has a port where `host:owner/name` has the path.
    let path = match has_scheme && address[split..].starts_with(':') {
        true => path.trim_start_matches(|c: char| c.is_ascii_digit()),
        false => path,
    };
    let path = path.trim_matches('/');
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{}/{path}", host.to_lowercase()))
}

/// Local branches first, then the ones only on a remote, each with the latest commit first. The
/// branch that is checked out leads, and the default one follows it.
pub async fn branches(folder: &str, environment: &Environment) -> anyhow::Result<Vec<Branch>> {
    let (folder, environment) = (folder.to_string(), environment.clone());
    let key = folder.clone();
    let result = BRANCHES_IN_FLIGHT
        .run(key, async move { branches_uncached(&folder, &environment).await.map_err(|error| format!("{error:#}")) })
        .await;
    match result {
        Some(Ok(branches)) => Ok(branches),
        Some(Err(message)) => bail!("{message}"),
        None => bail!("Git stopped before listing branches."),
    }
}

async fn branches_uncached(folder: &str, environment: &Environment) -> anyhow::Result<Vec<Branch>> {
    let format = "--format=%(refname)%09%(HEAD)%09%(symref)";
    let refs =
        git(folder, environment, &["for-each-ref", "--sort=-committerdate", format, "refs/heads", "refs/remotes"])
            .await?;
    let mut branches = listed(&refs);
    if !branches.iter().any(|branch| branch.current) {
        // A repository without a commit has a branch that no ref names yet.
        let unborn = git(folder, environment, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
        if let Ok(name) = unborn {
            branches.push(Branch { name: name.trim().to_string(), current: true, default: false, remote: false });
        }
    }
    branches.sort_by_key(|branch| (branch.remote, !branch.current, !branch.default));
    Ok(branches)
}

fn listed(refs: &str) -> Vec<Branch> {
    let lines = || refs.lines().map(|line| line.split('\t').collect::<Vec<_>>()).filter(|fields| fields.len() == 3);
    let local = || lines().filter_map(|fields| Some((fields[0].strip_prefix("refs/heads/")?, fields[1] == "*")));
    // `refs/remotes/origin/feature/login` is `feature/login` on `origin`.
    let on_remote = |name: &str| Some(name.strip_prefix("refs/remotes/")?.split_once('/')?.1.to_string());
    let remote_default =
        lines().find(|fields| fields[2].starts_with("refs/remotes/")).and_then(|fields| on_remote(fields[2]));
    let default = remote_default.or_else(|| {
        let usual = ["main", "master"].into_iter().find(|usual| local().any(|(name, _)| name == *usual));
        usual.map(str::to_string)
    });

    let mut known = HashSet::new();
    let mut branches = Vec::new();
    for (name, current) in local() {
        known.insert(name.to_string());
        branches.push(Branch { name: name.to_string(), current, default: false, remote: false });
    }
    for fields in lines().filter(|fields| fields[2].is_empty()) {
        let Some(name) = on_remote(fields[0]) else { continue };
        if known.insert(name.clone()) {
            branches.push(Branch { name, current: false, default: false, remote: true });
        }
    }
    for branch in &mut branches {
        branch.default = default.as_deref() == Some(branch.name.as_str());
    }
    branches
}

/// The other worktree of the repository that has `branch` checked out, which keeps the repository
/// from checking it out too.
pub async fn worktree_holding(repository: &str, environment: &Environment, branch: &str) -> Option<String> {
    let listing = git(repository, environment, &["worktree", "list", "--porcelain"]).await.ok()?;
    let wanted = format!("branch refs/heads/{branch}");
    // The repository's own folder is listed first.
    listing.split("\n\n").skip(1).find_map(|entry| {
        let mut lines = entry.lines();
        let path = lines.next()?.strip_prefix("worktree ")?;
        lines.any(|line| line == wanted).then(|| path.to_string())
    })
}

/// Puts the worktree back on `own`, its thread's branch, or leaves it on no branch, so that the
/// branch it held can be checked out elsewhere.
pub async fn release_branch(worktree: &str, environment: &Environment, own: Option<&str>) -> anyhow::Result<()> {
    if let Some(own) = own
        && git(worktree, environment, &["switch", "--quiet", own]).await.is_ok()
    {
        return Ok(());
    }
    git(worktree, environment, &["switch", "--quiet", "--detach"]).await.map(|_| ())
}

/// Checks the branch out. With `create` it is made first, from what is checked out, and changes
/// that aren't committed come along.
pub async fn switch(folder: &str, environment: &Environment, branch: &str, create: bool) -> anyhow::Result<()> {
    if branch.is_empty() || branch.starts_with('-') {
        bail!("{branch} isn't a valid branch name.");
    }
    let arguments: &[&str] = if create { &["switch", "-c", branch] } else { &["switch", branch] };
    git(folder, environment, arguments).await?;
    Ok(())
}

/// What git says about the folder, the files with changes that aren't committed, and the commit
/// that is checked out. `None` when the folder is no repository.
pub async fn status(folder: &str, environment: &Environment) -> Option<(GitStatus, Vec<ChangedFile>, String)> {
    let (folder, environment) = (folder.to_string(), environment.clone());
    let key = folder.clone();
    STATUS_IN_FLIGHT.run(key, async move { status_uncached(&folder, &environment).await }).await.flatten()
}

async fn status_uncached(folder: &str, environment: &Environment) -> Option<(GitStatus, Vec<ChangedFile>, String)> {
    let listing = git(folder, environment, &["status", "--porcelain=2", "--branch", "-z"]).await.ok()?;
    tokio::spawn(save_index_refresh(folder.to_string(), environment.clone()));
    let mut read = read_status(&listing);
    if read.files.iter().any(|file| file.path.ends_with('/')) {
        let untracked = git(folder, environment, &at(UNTRACKED, &[])).await.ok()?;
        leave_out_repositories(&mut read.files, &untracked);
    }
    // A repository without a commit has nothing to compare with.
    let counts = git(folder, environment, &["diff", "HEAD", "--numstat", "--no-renames", "-z"]).await;
    count_lines(&mut read.files, &counts.unwrap_or_default());

    let remote = remote(folder, environment).await;
    let default = match &remote {
        Some(remote) => default_branch(folder, environment, remote).await,
        None => None,
    };
    let mut status = GitStatus {
        default: match &default {
            Some(default) => read.branch.as_deref() == Some(default.as_str()),
            None => matches!(read.branch.as_deref(), Some("main" | "master")),
        },
        remote: remote.is_some(),
        upstream: read.upstream,
        ahead: read.ahead,
        behind: read.behind,
        changed: read.files.len() as u32,
        added: read.files.iter().map(|file| file.added).sum(),
        removed: read.files.iter().map(|file| file.removed).sum(),
        pull_requests: remote.is_some() && on_path("gh", environment),
        branch: read.branch,
        default_branch: match &default {
            Some(default) => Some(default.clone()),
            None => usual_branch(folder, environment).await,
        },
        ..GitStatus::default()
    };
    let committed = !read.head.is_empty();
    status.no_commit = !committed;
    if committed && remote.is_some() && !status.upstream {
        status.ahead = count(folder, environment, &["HEAD", "--not", "--remotes"]).await;
    }
    if let (true, false, Some(remote)) = (committed, status.default, &remote) {
        let told = match &status.branch {
            Some(branch) => told_base(folder, environment, branch).await,
            None => None,
        };
        if let Some(base) = told.or(default) {
            status.ahead_of_default = count(folder, environment, &[&format!("{remote}/{base}..HEAD")]).await;
        }
    }
    Some((status, read.files, read.head))
}

#[derive(Default)]
struct ReadStatus {
    /// Empty before the first commit.
    head: String,
    branch: Option<String>,
    upstream: bool,
    ahead: u32,
    behind: u32,
    files: Vec<ChangedFile>,
}

/// Reads `git status --porcelain=2 --branch -z`.
fn read_status(listing: &str) -> ReadStatus {
    let mut read = ReadStatus::default();
    let mut entries = listing.split('\0');
    while let Some(entry) = entries.next() {
        let (kind, rest) = entry.split_once(' ').unwrap_or((entry, ""));
        let file = |fields: usize, change: fn(&str) -> Change| {
            let mut parts = rest.splitn(fields, ' ');
            let state = parts.next().unwrap_or_default();
            let path = parts.last().unwrap_or_default().to_string();
            ChangedFile { path, from: None, change: change(state), added: 0, removed: 0 }
        };
        match kind {
            "#" => match rest.split_once(' ') {
                Some(("branch.oid", oid)) if oid != "(initial)" => read.head = oid.to_string(),
                Some(("branch.head", name)) if name != "(detached)" => read.branch = Some(name.to_string()),
                Some(("branch.upstream", _)) => read.upstream = true,
                Some(("branch.ab", counts)) => {
                    let mut counts =
                        counts.split(' ').map(|count| count.get(1..).and_then(|count| count.parse().ok()).unwrap_or(0));
                    read.ahead = counts.next().unwrap_or(0);
                    read.behind = counts.next().unwrap_or(0);
                }
                _ => {}
            },
            "1" => read.files.push(file(8, change_of)),
            "2" => {
                let from = entries.next().map(str::to_string);
                read.files.push(ChangedFile { from, ..file(9, |_| Change::Renamed) });
            }
            "u" => read.files.push(file(10, |_| Change::Modified)),
            "?" => read.files.push(ChangedFile { path: rest.to_string(), ..file(1, |_| Change::Added) }),
            _ => {}
        }
    }
    read
}

/// Leaves out the folders whose only new content is a repository of their own, which `untracked`
/// lists with a slash at its end.
fn leave_out_repositories(files: &mut Vec<ChangedFile>, untracked: &str) {
    let holds_files = |folder: &str| untracked.split('\0').any(|path| path.starts_with(folder) && !path.ends_with('/'));
    files.retain(|file| !file.path.ends_with('/') || holds_files(&file.path));
}

/// The change two letters of `git status` stand for: the index's and the folder's.
fn change_of(state: &str) -> Change {
    if state.contains('D') {
        return Change::Deleted;
    }
    if state.starts_with('A') { Change::Added } else { Change::Modified }
}

/// Fills in the lines added and removed, from `git diff --numstat -z`.
fn count_lines(files: &mut [ChangedFile], counts: &str) {
    let mut entries = counts.split('\0');
    while let Some(entry) = entries.next() {
        let mut fields = entry.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
        // A renamed file has no path there: where it was and where it is follow.
        let path = if path.is_empty() { entries.nth(1).unwrap_or_default() } else { path };
        let Some(file) = files.iter_mut().find(|file| file.path == path) else { continue };
        file.added = added.parse().unwrap_or(0);
        file.removed = removed.parse().unwrap_or(0);
    }
}

async fn count(folder: &str, environment: &Environment, range: &[&str]) -> u32 {
    let arguments: Vec<&str> = ["rev-list", "--count"].into_iter().chain(range.iter().copied()).collect();
    git(folder, environment, &arguments).await.ok().and_then(|count| count.trim().parse().ok()).unwrap_or(0)
}

/// The remote the repository works with: `origin`, or the first one.
pub(crate) async fn remote(folder: &str, environment: &Environment) -> Option<String> {
    let remotes = git(folder, environment, &["remote"]).await.ok()?;
    let first = remotes.lines().next()?;
    Some(remotes.lines().find(|remote| *remote == "origin").unwrap_or(first).to_string())
}

/// The branch the remote starts new work from.
async fn default_branch(folder: &str, environment: &Environment, remote: &str) -> Option<String> {
    let head = format!("refs/remotes/{remote}/HEAD");
    if let Ok(default) = git(folder, environment, &["symbolic-ref", "--quiet", "--short", &head]).await {
        return default.trim().strip_prefix(&format!("{remote}/")).map(str::to_string);
    }
    for usual in ["main", "master"] {
        let name = format!("refs/remotes/{remote}/{usual}");
        if git(folder, environment, &["rev-parse", "--verify", "--quiet", &name]).await.is_ok() {
            return Some(usual.to_string());
        }
    }
    None
}

/// The branch GitHub's `gh` opens `branch`'s pull request into, when it was told one.
async fn told_base(folder: &str, environment: &Environment, branch: &str) -> Option<String> {
    let told = git(folder, environment, &["config", "--get", &format!("branch.{branch}.gh-merge-base")]).await;
    told.ok().map(|base| base.trim().to_string()).filter(|base| !base.is_empty() && base != branch)
}

/// The branch the checked-out one's pull request goes into: the one `gh` was told for it, the
/// base its worktree was made from, or the remote's default branch.
pub async fn pull_request_base(folder: &str, environment: &Environment, worktree_base: Option<&str>) -> Option<String> {
    let branch = git(folder, environment, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await.ok();
    let branch = branch.as_deref().map(str::trim);
    if let Some(branch) = branch
        && let Some(told) = told_base(folder, environment, branch).await
    {
        return Some(told);
    }
    if let Some(base) = worktree_base.filter(|base| Some(*base) != branch) {
        return Some(base.to_string());
    }
    default_branch(folder, environment, &remote(folder, environment).await?).await
}

/// `main` or `master`, when the repository has one.
async fn usual_branch(folder: &str, environment: &Environment) -> Option<String> {
    for usual in ["main", "master"] {
        let name = format!("refs/heads/{usual}");
        if git(folder, environment, &["rev-parse", "--verify", "--quiet", &name]).await.is_ok() {
            return Some(usual.to_string());
        }
    }
    None
}

pub(crate) fn on_path(program: &str, environment: &Environment) -> bool {
    let program = environment.program(program);
    if program.is_absolute() {
        return program.is_file();
    }
    let path = environment.variables.get("PATH").map(String::as_str).unwrap_or_default();
    crate::platform::find_executable(&program.to_string_lossy(), std::env::split_paths(path)).is_some()
}

/// The fetches of each repository, which all its worktrees share, so that one runs at a time:
/// two at once fail to update the same remote branch.
static FETCHES: LazyLock<std::sync::Mutex<HashMap<PathBuf, Fetches>>> = LazyLock::new(Default::default);

type Fetches = Arc<Mutex<Option<Fetched>>>;

struct Fetched {
    started: Instant,
    ended: Instant,
    problem: Option<String>,
}

async fn fetches_of(folder: &str, environment: &Environment) -> Fetches {
    let common = git(folder, environment, &["rev-parse", "--git-common-dir"]).await;
    let repository = common
        .ok()
        .and_then(|common| crate::platform::canonicalize(Path::new(folder).join(common.trim())).ok())
        .unwrap_or_else(|| PathBuf::from(folder));
    FETCHES.lock().unwrap().entry(repository).or_default().clone()
}

fn fetch_fresh(environment: &Environment) -> Duration {
    let seconds = environment.variables.get(FETCH_FRESH_VARIABLE).and_then(|seconds| seconds.parse().ok());
    seconds.map_or(FETCH_FRESH, Duration::from_secs)
}

/// Fetches the repository unless a fetch ended less than `FETCH_FRESH` ago, waiting for one that
/// runs. Says what the last fetch said, and whether this one fetched.
pub async fn fetch_unless_fresh(folder: &str, environment: &Environment) -> (Option<String>, bool) {
    let fresh = fetch_fresh(environment);
    let fetches = fetches_of(folder, environment).await;
    let mut last = fetches.lock().await;
    if let Some(fetched) = last.as_ref().filter(|fetched| fetched.ended.elapsed() < fresh) {
        return (fetched.problem.clone(), false);
    }
    let started = Instant::now();
    let problem = fetch_retrying(folder, environment, &[]).await.err().map(|error| format!("{error:#}"));
    *last = Some(Fetched { started, ended: Instant::now(), problem: problem.clone() });
    (problem, true)
}

/// What the repository's last fetch said when it ended less than `FETCH_FRESH` ago, without
/// waiting for one that runs.
pub async fn fresh_fetch_problem(folder: &str, environment: &Environment) -> Option<String> {
    let fetches = fetches_of(folder, environment).await;
    let last = fetches.try_lock().ok()?;
    let fetched = last.as_ref().filter(|fetched| fetched.ended.elapsed() < fetch_fresh(environment))?;
    fetched.problem.clone()
}

/// Asks the remote for what is new. A remote that can't be reached leaves what was known, and
/// what git said is returned. A fetch of the repository that started after this was asked for
/// answers it too.
pub async fn fetch(folder: &str, environment: &Environment) -> Option<String> {
    let asked = Instant::now();
    let fetches = fetches_of(folder, environment).await;
    let mut last = fetches.lock().await;
    if let Some(fetched) = last.as_ref().filter(|fetched| fetched.started >= asked) {
        return fetched.problem.clone();
    }
    let started = Instant::now();
    let problem = fetch_retrying(folder, environment, &[]).await.err().map(|error| format!("{error:#}"));
    *last = Some(Fetched { started, ended: Instant::now(), problem: problem.clone() });
    problem
}

/// Fetches once more when a remote branch moved under the fetch, as one an agent or a terminal
/// fetched at the same time makes it.
async fn fetch_retrying(folder: &str, environment: &Environment, what: &[&str]) -> anyhow::Result<String> {
    let arguments = [&["fetch", "--quiet", "--no-tags"], what].concat();
    let attempt = || run(command("git", folder, environment, &arguments), None, FETCH_TIMEOUT);
    match attempt().await {
        Err(error) if error.to_string().to_lowercase().contains("cannot lock ref") => attempt().await,
        outcome => outcome,
    }
}

/// What GitHub's `gh` says of a pull request, and the commit at its head: the one `wanted` names
/// by number or branch, or the one of the branch that is checked out.
async fn viewed_pull_request(
    folder: &str,
    environment: &Environment,
    wanted: Option<&str>,
) -> Option<(PullRequest, String)> {
    let mut arguments = vec!["pr", "view"];
    arguments.extend(wanted);
    arguments.extend(["--json", "number,title,url,state,isDraft,headRefOid"]);
    let view = command("gh", folder, environment, &arguments);
    let answer: serde_json::Value = serde_json::from_str(&run(view, None, QUICK).await.ok()?).ok()?;
    let state = answer["state"].as_str()?;
    let (merged, closed) = (state == "MERGED", state == "CLOSED");
    if !merged && !closed && state != "OPEN" {
        return None;
    }
    let found = PullRequest {
        number: answer["number"].as_u64()?,
        title: answer["title"].as_str()?.to_string(),
        url: answer["url"].as_str()?.to_string(),
        draft: answer["isDraft"].as_bool().unwrap_or(false),
        merged,
        closed,
    };
    Some((found, answer["headRefOid"].as_str().unwrap_or_default().to_string()))
}

/// The pull request of the branch that is checked out, or of `branch` when given: the open one,
/// or the merged or closed one while the branch has no commit since. A branch that is gone made
/// none since.
pub async fn pull_request(folder: &str, environment: &Environment, branch: Option<&str>) -> Option<PullRequest> {
    let Some(branch) = branch else {
        let (found, head) = viewed_pull_request(folder, environment, None).await?;
        if !found.is_open() {
            git(folder, environment, &["merge-base", "--is-ancestor", "HEAD", &head]).await.ok()?;
        }
        return Some(found);
    };
    let local = format!("refs/heads/{branch}");
    let pushed_as = git(folder, environment, &["for-each-ref", "--format=%(upstream:lstrip=3)", &local]).await;
    let pushed_as = pushed_as.ok().map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
    let (found, head) = viewed_pull_request(folder, environment, Some(pushed_as.as_deref().unwrap_or(branch))).await?;
    if found.is_open() || git(folder, environment, &["rev-parse", "--verify", "--quiet", &local]).await.is_err() {
        return Some(found);
    }
    git(folder, environment, &["merge-base", "--is-ancestor", &local, &head]).await.ok()?;
    Some(found)
}

/// The pull request with that number, whatever became of it.
pub async fn pull_request_numbered(folder: &str, environment: &Environment, number: u64) -> Option<PullRequest> {
    Some(viewed_pull_request(folder, environment, Some(&number.to_string())).await?.0)
}

/// The names and the patch of the changes at `paths` that aren't committed, all of them when it
/// is empty. They are staged in a copy of the index, so the repository's own is left alone.
pub async fn pending_changes(
    folder: &str,
    environment: &Environment,
    paths: &[String],
) -> anyhow::Result<(String, String)> {
    let index = IndexCopy::of(folder, environment).await?;
    let on_copy = |arguments: &[&str]| run(index.git(folder, environment, arguments), None, QUICK);
    stage(folder, environment, Some(&index), paths).await?;
    let names = on_copy(&["diff", "--cached", "--name-status"]).await?;
    let patch = on_copy(&["diff", "--cached", "--no-ext-diff", "--patch", "--minimal"]).await?;
    Ok((names, patch))
}

/// When each index's refresh was last saved, by its path.
static REFRESHED: LazyLock<std::sync::Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Default::default);
const REFRESH_EVERY: Duration = Duration::from_secs(60);

/// Saves the refresh of the index that git works out as it reads the status but, without its
/// optional locks, never writes. Files touched without changing would otherwise be hashed again on
/// every read. The copy refreshed replaces the index only if nothing changed it meanwhile, and the
/// index's lock is held for no more than that.
async fn save_index_refresh(folder: String, environment: Environment) {
    let Ok(index) = git(&folder, &environment, &["rev-parse", "--git-path", "index"]).await else { return };
    let index = Path::new(&folder).join(index.trim());
    {
        let mut refreshed = REFRESHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if refreshed.get(&index).is_some_and(|at| at.elapsed() < REFRESH_EVERY) {
            return;
        }
        refreshed.insert(index.clone(), Instant::now());
    }
    let Ok(before) = std::fs::metadata(&index) else { return };
    // Beside the index, for a split index's shared file and for the rename.
    let copy = IndexCopy(index.with_file_name(format!("motile-index-{}", uuid::Uuid::new_v4().simple())));
    if std::fs::copy(&index, &copy.0).is_err() {
        return;
    }
    let arguments = [
        "-c",
        "core.untrackedCache=keep",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "splitIndex.sharedIndexExpire=never",
        "update-index",
        "-q",
        "--ignore-submodules",
        "--refresh",
    ];
    if run(copy.git(&folder, &environment, &arguments), None, QUICK).await.is_err() {
        return;
    }
    // A refresh only changes what git knows of the files, never the index's size.
    let Ok(refreshed) = std::fs::metadata(&copy.0) else { return };
    if refreshed.len() != before.len() {
        return;
    }
    let lock = index.with_extension("lock");
    if std::fs::OpenOptions::new().write(true).create_new(true).open(&lock).is_err() {
        return;
    }
    let same = |now: std::fs::Metadata| same_file_version(&now, &before);
    let unchanged = std::fs::metadata(&index).is_ok_and(same);
    if unchanged {
        let _ = std::fs::rename(&copy.0, &index);
    }
    let _ = std::fs::remove_file(&lock);
}

/// Whether two looks at a file found it unchanged: the same inode, size and time where there are
/// inodes, the same size and time on Windows.
fn same_file_version(now: &std::fs::Metadata, before: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (now.ino(), now.len(), now.mtime(), now.mtime_nsec())
            == (before.ino(), before.len(), before.mtime(), before.mtime_nsec())
    }
    #[cfg(windows)]
    {
        (now.len(), now.modified().ok()) == (before.len(), before.modified().ok())
    }
}

/// A copy of the repository's index to stage changes in, so the repository's own is left alone.
/// The file goes when this does.
struct IndexCopy(PathBuf);

impl IndexCopy {
    async fn of(folder: &str, environment: &Environment) -> anyhow::Result<Self> {
        let index = git(folder, environment, &["rev-parse", "--git-path", "index"]).await?;
        let copy = Self(std::env::temp_dir().join(format!("motile-index-{}", uuid::Uuid::new_v4().simple())));
        let _ = std::fs::copy(Path::new(folder).join(index.trim()), &copy.0);
        Ok(copy)
    }

    fn git(&self, folder: &str, environment: &Environment, arguments: &[&str]) -> Command {
        let mut git = command("git", folder, environment, arguments);
        git.env("GIT_INDEX_FILE", &self.0);
        git
    }
}

impl Drop for IndexCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

/// The folder as it is now, with the files git doesn't track yet, as a tree in the repository.
async fn tree_of_folder(folder: &str, environment: &Environment) -> anyhow::Result<String> {
    let index = IndexCopy::of(folder, environment).await?;
    stage(folder, environment, Some(&index), &[]).await?;
    let tree = run(index.git(folder, environment, &["write-tree"]), None, QUICK).await?;
    Ok(tree.trim().to_string())
}

async fn commit_named(folder: &str, environment: &Environment, name: &str) -> Option<String> {
    let commit = format!("{name}^{{commit}}");
    let found = git(folder, environment, &["rev-parse", "--verify", "--quiet", &commit]).await.ok()?;
    Some(found.trim().to_string())
}

/// Keeps the folder as it is now as the next of the snapshots named `name`, each a commit on
/// the one before it, under a ref of their own. Answers with the snapshot and the one before
/// it, which are the same when nothing changed in between.
pub async fn snapshot(folder: &str, environment: &Environment, name: &str) -> anyhow::Result<(String, Option<String>)> {
    let tree = tree_of_folder(folder, environment).await?;
    let reference = format!("{SNAPSHOTS}/{name}");
    let before = commit_named(folder, environment, &reference).await;
    if let Some(before) = &before {
        let kept = git(folder, environment, &["rev-parse", &format!("{before}^{{tree}}")]).await?;
        if kept.trim() == tree {
            return Ok((before.clone(), Some(before.clone())));
        }
    }
    let mut arguments = vec!["-c", "commit.gpgsign=false", "commit-tree", &tree, "-m", "Motile snapshot"];
    if let Some(before) = &before {
        arguments.extend(["-p", before]);
    }
    let mut commit = command("git", folder, environment, &arguments);
    for who in ["AUTHOR", "COMMITTER"] {
        commit.env(format!("GIT_{who}_NAME"), "Motile").env(format!("GIT_{who}_EMAIL"), "snapshots@motile.app");
    }
    let commit = run(commit, None, QUICK).await?.trim().to_string();
    git(folder, environment, &["update-ref", &reference, &commit]).await?;
    Ok((commit, before))
}

/// Has the snapshots of `to` go on from those of `from`, which stay for as long as either does.
pub async fn share_snapshots(folder: &str, environment: &Environment, from: &str, to: &str) {
    let Some(latest) = commit_named(folder, environment, &format!("{SNAPSHOTS}/{from}")).await else { return };
    let _ = git(folder, environment, &["update-ref", &format!("{SNAPSHOTS}/{to}"), &latest]).await;
}

/// Lets go of the snapshots named `name`.
pub async fn forget_snapshots(folder: &str, environment: &Environment, name: &str) {
    let _ = git(folder, environment, &["update-ref", "-d", &format!("{SNAPSHOTS}/{name}")]).await;
}

/// The commit a snapshot was taken on, to compare the snapshot with.
pub fn before_snapshot(snapshot: &str) -> String {
    format!("{snapshot}^")
}

pub struct Commit {
    pub hash: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// When it was written, in ISO 8601.
    pub date: String,
}

/// The last `limit` commits of what is checked out, the newest first. None before the first commit.
pub async fn log(folder: &str, environment: &Environment, limit: u32) -> anyhow::Result<Vec<Commit>> {
    if !has_commit(folder, environment).await {
        return Ok(Vec::new());
    }
    let count = format!("--max-count={limit}");
    let listed = git(folder, environment, &["log", &count, "--format=%H%x1f%h%x1f%s%x1f%an%x1f%aI%x1e"]).await?;
    let commits = listed.split('\x1e').filter_map(|entry| {
        let mut fields = entry.trim_start_matches('\n').split('\x1f').map(str::to_string);
        Some(Commit {
            hash: fields.next().filter(|hash| !hash.is_empty())?,
            short: fields.next()?,
            subject: fields.next()?,
            author: fields.next()?,
            date: fields.next()?,
        })
    });
    Ok(commits.collect())
}

/// What isn't committed: from the commit that is checked out to the folder as it is.
pub async fn uncommitted(folder: &str, environment: &Environment) -> anyhow::Result<(String, String)> {
    let head = commit_named(folder, environment, "HEAD").await.unwrap_or_else(|| EMPTY_TREE.to_string());
    Ok((head, tree_of_folder(folder, environment).await?))
}

/// Everything since the branch left the one it started from, committed or not: `base` for a
/// worktree's branch, and the remote's default branch otherwise.
pub async fn since_branching(
    folder: &str,
    environment: &Environment,
    base: Option<&str>,
) -> anyhow::Result<(String, String)> {
    let remote = remote(folder, environment).await;
    let branch = match (base, &remote) {
        (Some(base), _) => Some(base.to_string()),
        (None, Some(remote)) => default_branch(folder, environment, remote).await,
        (None, None) => None,
    };
    let on_remote = remote.zip(branch.clone()).map(|(remote, branch)| format!("refs/remotes/{remote}/{branch}"));
    let local = match &branch {
        Some(branch) => vec![format!("refs/heads/{branch}")],
        None => vec!["refs/heads/main".to_string(), "refs/heads/master".to_string()],
    };
    let mut start = None;
    for candidate in on_remote.into_iter().chain(local) {
        if commit_named(folder, environment, &candidate).await.is_some() {
            start = Some(candidate);
            break;
        }
    }
    let start = start.context("Git doesn't know which branch this one started from.")?;
    let fork = git(folder, environment, &["merge-base", &start, "HEAD"]).await?;
    Ok((fork.trim().to_string(), tree_of_folder(folder, environment).await?))
}

/// The files that differ between two commits or trees, with the lines added and removed.
pub async fn changed_between(
    folder: &str,
    environment: &Environment,
    from: &str,
    to: &str,
) -> anyhow::Result<Vec<ChangedFile>> {
    let names = git(folder, environment, &["diff", "--name-status", "-M", "-z", from, to]).await?;
    let counts = git(folder, environment, &["diff", "--numstat", "-M", "-z", from, to]).await?;
    let mut files = read_names(&names);
    count_lines(&mut files, &counts);
    Ok(files)
}

/// Reads `git diff --name-status -z`.
fn read_names(names: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut entries = names.split('\0');
    while let Some(status) = entries.next() {
        let renamed = status.starts_with('R') || status.starts_with('C');
        let from = if renamed { entries.next().map(str::to_string) } else { None };
        let Some(path) = entries.next() else { break };
        let change = match status.chars().next() {
            Some('A') => Change::Added,
            Some('D') => Change::Deleted,
            Some('R') => Change::Renamed,
            _ => Change::Modified,
        };
        files.push(ChangedFile { path: path.to_string(), from, change, added: 0, removed: 0 });
    }
    files
}

/// The patch between two commits or trees, and whether it was cut for being too long.
pub async fn patch_between(
    folder: &str,
    environment: &Environment,
    from: &str,
    to: &str,
) -> anyhow::Result<(String, bool)> {
    patch_of(folder, environment, from, to, &[]).await
}

/// The same, of only the files at `paths` and inside them; of every file without any.
pub async fn patch_of(
    folder: &str,
    environment: &Environment,
    from: &str,
    to: &str,
    paths: &[&str],
) -> anyhow::Result<(String, bool)> {
    let options = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--full-index",
        "-M",
        "--patch",
        from,
        to,
        "--",
    ];
    let arguments: Vec<&str> = options.into_iter().chain(paths.iter().copied()).collect();
    let mut diff = command("git", folder, environment, &arguments);
    diff.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = diff.spawn().context("Git isn't installed on your server.")?;
    let mut stdout = child.stdout.take().context("Git's answer can't be read.")?;
    let mut patch = Vec::new();
    let mut start = (&mut stdout).take(MAX_PATCH_BYTES as u64 + 1);
    let Ok(read) = tokio::time::timeout(QUICK, start.read_to_end(&mut patch)).await else {
        bail!("git took too long and was stopped.");
    };
    read?;
    if patch.len() > MAX_PATCH_BYTES {
        let _ = child.start_kill();
        let whole_lines = patch[..MAX_PATCH_BYTES].iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        patch.truncate(whole_lines);
        return Ok((String::from_utf8_lossy(&patch).into_owned(), true));
    }
    drop(stdout);
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        bail!("{}", refusal(&String::from_utf8_lossy(&output.stderr)));
    }
    Ok((String::from_utf8_lossy(&patch).into_owned(), false))
}

/// The size of the file git keeps under the name, and its bytes as git reads them out.
pub async fn read_blob(folder: &str, environment: &Environment, blob: &str) -> anyhow::Result<(u64, ChildStdout)> {
    if !(4..=64).contains(&blob.len()) || !blob.chars().all(|letter| letter.is_ascii_hexdigit()) {
        bail!("{blob} isn't the name of a file in git.");
    }
    let size = git(folder, environment, &["cat-file", "-s", &format!("{blob}^{{blob}}")]).await.ok();
    let size = size.and_then(|size| size.trim().parse().ok()).context("Git on your server doesn't have that file.")?;
    let mut read = command("git", folder, environment, &["cat-file", "blob", blob]);
    read.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = read.spawn().context("Git isn't installed on your server.")?;
    let bytes = child.stdout.take().context("Git's answer can't be read.")?;
    Ok((size, bytes))
}

/// Which of the paths git ignores.
pub async fn ignored(folder: &str, environment: &Environment, paths: &[String]) -> HashSet<String> {
    if paths.is_empty() {
        return HashSet::new();
    }
    let check = command("git", folder, environment, &["check-ignore", "-z", "--stdin"]);
    // Git fails when it ignores none of them, and when the folder is no repository.
    let found = run(check, Some(&paths.join("\0")), QUICK).await.unwrap_or_default();
    found.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect()
}

/// Lists what git neither tracks nor ignores, from the top of the repository. A repository inside
/// this one is a single entry with a slash at its end.
const UNTRACKED: &[&str] = &["ls-files", "--others", "--exclude-standard", "--full-name", "-z"];

/// The command limited to `paths`, or run on the whole repository when it is empty.
fn at<'a>(arguments: &[&'a str], paths: &'a [String]) -> Vec<&'a str> {
    if paths.is_empty() {
        return arguments.iter().copied().chain(["--", ":/"]).collect();
    }
    let paths = paths.iter().map(String::as_str);
    ["--literal-pathspecs"].into_iter().chain(arguments.iter().copied()).chain(["--"]).chain(paths).collect()
}

/// Stages the changes at `paths`, or all of them when it is empty, in the copy of the index or
/// in the repository's own. A repository inside this one is left out: git would stage it as a
/// submodule, and fails when it has no commit.
async fn stage(
    folder: &str,
    environment: &Environment,
    index: Option<&IndexCopy>,
    paths: &[String],
) -> anyhow::Result<()> {
    let git = |arguments: &[&str]| match index {
        Some(index) => index.git(folder, environment, arguments),
        None => command("git", folder, environment, arguments),
    };
    let changed = run(git(&at(&["diff", "--name-only", "-z"], paths)), None, SNAPSHOT_TIMEOUT).await?;
    let untracked = run(git(&at(UNTRACKED, paths)), None, SNAPSHOT_TIMEOUT).await?;
    let files: String = changed
        .split('\0')
        .chain(untracked.split('\0'))
        .filter(|path| !path.is_empty() && !path.ends_with('/'))
        .map(|path| format!(":(top,literal){path}\0"))
        .collect();
    if files.is_empty() {
        return Ok(());
    }
    let add = git(&["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"]);
    run(add, Some(&files), SNAPSHOT_TIMEOUT).await?;
    Ok(())
}

/// The subjects of the latest commits, which show how the repository words them.
pub async fn recent_subjects(folder: &str, environment: &Environment) -> String {
    git(folder, environment, &["log", "-n", "20", "--no-merges", "--pretty=format:%s"]).await.unwrap_or_default()
}

/// What the branch adds to the remote's `base`: its commits, the files they touch and their patch.
pub async fn branch_changes(
    folder: &str,
    environment: &Environment,
    base: &str,
) -> anyhow::Result<(String, String, String)> {
    let remote = remote(folder, environment).await.context("This repository has no remote.")?;
    if commit_named(folder, environment, &format!("refs/remotes/{remote}/{base}")).await.is_none() {
        bail!("{remote} has no branch {base} for the pull request to go into.");
    }
    let commits = format!("{remote}/{base}..HEAD");
    let changes = format!("{remote}/{base}...HEAD");
    let log = git(folder, environment, &["log", "--no-merges", "--pretty=format:%s%n%b", &commits]).await?;
    let files = git(folder, environment, &["diff", "--stat", &changes]).await?;
    let patch = git(folder, environment, &["diff", "--no-ext-diff", "--patch", "--minimal", &changes]).await?;
    Ok((log, files, patch))
}

/// Commits the changes at `paths`, or all of them when it is empty. What else is staged stays so.
pub async fn commit(folder: &str, environment: &Environment, message: &str, paths: &[String]) -> anyhow::Result<()> {
    if message.trim().is_empty() {
        bail!("A commit needs a message.");
    }
    if paths.is_empty() {
        stage(folder, environment, None, &[]).await?;
        let commit = command("git", folder, environment, &["commit", "--quiet", "-F", "-"]);
        run(commit, Some(message), COMMIT_TIMEOUT).await?;
        return Ok(());
    }
    // A renamed file is committed with the place it left.
    let listing = git(folder, environment, &["status", "--porcelain=2", "-z"]).await?;
    let left =
        read_status(&listing).files.into_iter().filter(|file| paths.contains(&file.path)).filter_map(|file| file.from);
    let paths: Vec<String> = paths.iter().cloned().chain(left).collect();
    stage(folder, environment, None, &paths).await?;
    let arguments = ["--literal-pathspecs", "commit", "--quiet", "-F", "-", "--"];
    let arguments: Vec<&str> = arguments.into_iter().chain(paths.iter().map(String::as_str)).collect();
    run(command("git", folder, environment, &arguments), Some(message), COMMIT_TIMEOUT).await?;
    Ok(())
}

/// Puts the branch's own commits on top of the remote's. A rebase that stops is undone. The
/// fetch is the repository's own, so a fetch that runs beside it can't confuse the rebase.
pub async fn pull(folder: &str, environment: &Environment) -> anyhow::Result<()> {
    if rebasing(folder, environment).await {
        bail!("A rebase is under way in this folder. Finish or abort it before pulling.");
    }
    if let Some(problem) = fetch(folder, environment).await {
        bail!(problem);
    }
    let rebase = command("git", folder, environment, &["rebase", "--quiet", "@{upstream}"]);
    let pulled = run(rebase, None, COMMIT_TIMEOUT).await;
    if !rebasing(folder, environment).await {
        return pulled.map(|_| ());
    }
    git(folder, environment, &["rebase", "--abort"]).await?;
    bail!("Your commits and the remote's change the same lines. Ask the agent to rebase the branch.");
}

/// Moves the branch up to its upstream, as last fetched, when it has no commits of its own.
pub async fn fast_forward(folder: &str, environment: &Environment) -> anyhow::Result<()> {
    git(folder, environment, &["merge", "--ff-only", "--quiet", "@{upstream}"]).await.map(|_| ())
}

async fn rebasing(folder: &str, environment: &Environment) -> bool {
    for state in ["rebase-merge", "rebase-apply"] {
        let Ok(path) = git(folder, environment, &["rev-parse", "--git-path", state]).await else {
            continue;
        };
        if Path::new(folder).join(path.trim()).exists() {
            return true;
        }
    }
    false
}

/// Pushes the branch to the branch it follows. One that follows none, or one of another name,
/// is pushed under its own name and follows that from then on.
pub async fn push(folder: &str, environment: &Environment) -> anyhow::Result<()> {
    let branch = git(folder, environment, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
    let branch = branch.ok().context("Check out a branch before pushing.")?;
    let branch = branch.trim();
    let setting = async |name: &str| {
        let value = git(folder, environment, &["config", "--get", name]).await.ok()?;
        Some(value.trim().to_string()).filter(|value| !value.is_empty())
    };
    let target = format!("HEAD:refs/heads/{branch}");
    let followed = setting(&format!("branch.{branch}.remote")).await.filter(|remote| remote != ".");
    let follows_itself = setting(&format!("branch.{branch}.merge")).await == Some(format!("refs/heads/{branch}"));
    let arguments = match followed {
        Some(remote) if follows_itself => vec!["push".to_string(), remote, target],
        _ => {
            let chosen = match setting(&format!("branch.{branch}.pushRemote")).await {
                Some(remote) => Some(remote),
                None => setting("remote.pushDefault").await,
            };
            let remote = match chosen {
                Some(remote) => remote,
                None => remote(folder, environment).await.context("Add a remote before pushing.")?,
            };
            vec!["push".to_string(), "-u".to_string(), remote, target]
        }
    };
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    run(command("git", folder, environment, &arguments), None, NETWORK_TIMEOUT).await?;
    Ok(())
}

/// Opens a pull request for the branch into `base` with GitHub's `gh`, and answers with its
/// address.
pub async fn open_pull_request(
    folder: &str,
    environment: &Environment,
    base: &str,
    title: &str,
    body: &str,
) -> anyhow::Result<String> {
    let arguments = ["pr", "create", "--base", base, "--title", title, "--body-file", "-"];
    let said = run(command("gh", folder, environment, &arguments), Some(body), NETWORK_TIMEOUT).await?;
    let url = said
        .lines()
        .rev()
        .find(|line| line.starts_with("http"))
        .context("GitHub didn't say where the pull request is.")?;
    Ok(url.trim().to_string())
}

/// The commit that is checked out, as its short name and its subject.
pub async fn head(folder: &str, environment: &Environment) -> anyhow::Result<(String, String)> {
    let line = git(folder, environment, &["log", "-1", "--format=%h%x09%s"]).await?;
    let (name, subject) = line.trim().split_once('\t').unwrap_or((line.trim(), ""));
    Ok((name.to_string(), subject.to_string()))
}

/// The branch the checked-out one follows, like `origin/main`.
pub async fn upstream(folder: &str, environment: &Environment) -> Option<String> {
    let name = git(folder, environment, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).await;
    name.ok().map(|name| name.trim().to_string())
}

/// `name`, or `name-2`, `name-3` and so on when a branch of that name is there already.
pub async fn free_branch_name(folder: &str, environment: &Environment, name: &str) -> String {
    let mut candidate = name.to_string();
    for count in 2.. {
        let taken =
            git(folder, environment, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{candidate}")]).await;
        if taken.is_err() {
            break;
        }
        candidate = format!("{name}-{count}");
    }
    candidate
}

/// Makes the worktree at `path` on `branch`. A branch that isn't there yet is made from `start`.
/// `true` when the branch was made.
pub async fn add_worktree(
    repository: &str,
    environment: &Environment,
    path: &str,
    branch: &str,
    base: &str,
    start: &Start,
) -> anyhow::Result<bool> {
    prune_worktrees(repository, environment).await;
    let exists = async |name: &str| {
        git(repository, environment, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")]).await.is_ok()
    };
    if exists(&format!("refs/heads/{branch}")).await {
        let add = command("git", repository, environment, &["worktree", "add", "--quiet", path, branch]);
        run(add, None, WORKTREE_TIMEOUT).await?;
        return Ok(false);
    }
    if !exists(&start.reference).await {
        bail!("{base} isn't a branch with a commit to start from.");
    }
    let arguments = ["worktree", "add", "--quiet", "--no-track", "-b", branch, path, &start.reference];
    run(command("git", repository, environment, &arguments), None, WORKTREE_TIMEOUT).await?;
    // Where GitHub's gh opens the branch's pull request into.
    let _ = git(repository, environment, &["config", &format!("branch.{branch}.gh-merge-base"), base]).await;
    Ok(true)
}

/// What a branch made from a base starts at.
pub struct Start {
    /// The local base, or the remote's when it has commits the local one lacks.
    pub reference: String,
    /// What git said when the remote couldn't be asked for a base it has.
    pub problem: Option<String>,
}

impl Start {
    /// `main` or `origin/main`.
    pub fn name(&self) -> &str {
        self.reference.strip_prefix("refs/remotes/").unwrap_or(&self.reference)
    }
}

/// Where a branch made from `base` starts: the remote's `base`, unless the local one has
/// everything the remote has. With `fetch` the remote is asked for `base` first.
pub async fn start(repository: &str, environment: &Environment, base: &str, fetch: bool) -> Start {
    let local = Start { reference: base.to_string(), problem: None };
    let Some(remote) = remote(repository, environment).await else { return local };
    let on_remote = format!("refs/remotes/{remote}/{base}");
    let known = async || git(repository, environment, &["rev-parse", "--verify", "--quiet", &on_remote]).await.is_ok();
    let mut problem = None;
    if fetch {
        let refspec = format!("+refs/heads/{base}:{on_remote}");
        let fetches = fetches_of(repository, environment).await;
        let _fetching = fetches.lock().await;
        if let Err(error) = fetch_retrying(repository, environment, &[&remote, &refspec]).await {
            // A branch the remote never had can't be fetched, and needn't be.
            problem = known().await.then(|| format!("{error:#}"));
        }
    }
    if !known().await {
        return local;
    }
    let local_ref = format!("refs/heads/{base}");
    let ahead = git(repository, environment, &["merge-base", "--is-ancestor", &on_remote, &local_ref]).await.is_ok();
    let reference = if ahead { base.to_string() } else { on_remote };
    Start { reference, problem }
}

/// Fast-forwards the local `base` to the remote's, as `start` fetched it: in `repository` when it
/// is checked out there, or else without checking it out.
pub async fn update_base(repository: &str, environment: &Environment, base: &str) -> anyhow::Result<()> {
    let remote = remote(repository, environment).await.context("Add a remote to pull from.")?;
    let theirs = format!("refs/remotes/{remote}/{base}");
    let ours = format!("refs/heads/{base}");
    let local = git(repository, environment, &["rev-parse", "--verify", "--quiet", &ours]).await.is_ok();
    if local && git(repository, environment, &["merge-base", "--is-ancestor", &ours, &theirs]).await.is_err() {
        bail!("{base} has commits {remote}/{base} doesn't. Push them or rebase {base} first.");
    }
    let refspec = format!("{theirs}:{ours}");
    let arguments = match current_branch(repository).as_deref() == Some(base) {
        true => ["merge", "--ff-only", "--quiet", theirs.as_str()].to_vec(),
        false => ["fetch", "--quiet", ".", refspec.as_str()].to_vec(),
    };
    git(repository, environment, &arguments).await.map(|_| ())
}

/// Moves the worktree at `from` to `to`, which git refuses while it is locked or holds submodules.
pub async fn move_worktree(repository: &str, environment: &Environment, from: &str, to: &str) -> anyhow::Result<()> {
    git(repository, environment, &["worktree", "move", from, to]).await.map(|_| ())
}

/// Whether git never moves or removes the worktree at `path`: one locked or with submodules.
pub fn stays_put(path: &Path) -> bool {
    path.join(".gitmodules").exists() || worktree_record(path).is_some_and(|record| record.join("locked").exists())
}

/// Whether git may still keep the worktree whose record is there: only the record being gone says
/// it doesn't.
pub fn keeps(record: &Path) -> bool {
    std::fs::metadata(record).map_or_else(|error| error.kind() != std::io::ErrorKind::NotFound, |_| true)
}

/// Where the repository keeps what it knows of the worktree at `path`, as its `.git` file says,
/// resolved while the worktree is there.
pub fn worktree_record(path: &Path) -> Option<PathBuf> {
    let linked = std::fs::read_to_string(path.join(".git")).ok()?;
    std::fs::canonicalize(path.join(linked.trim().strip_prefix("gitdir:")?.trim())).ok()
}

/// Removes the worktree at `path`, which git refuses while it has changes. Its branch stays.
pub async fn remove_worktree(repository: &str, environment: &Environment, path: &str) -> anyhow::Result<()> {
    git(repository, environment, &["worktree", "remove", path]).await.map(|_| ())
}

/// The folders build tools and package managers fill, which a setup script or a build makes again.
const BUILD_FOLDERS: &[&str] = &[
    "target",
    "node_modules",
    "dist",
    "build",
    ".build",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".gradle",
    ".dart_tool",
    "DerivedData",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    "coverage",
    ".cache",
];

/// Deletes the build folders git ignores in `folder`, and nothing else: ignored files such as
/// `.env` and other ignored folders stay. How many were deleted.
pub async fn clear_build_files(folder: &str, environment: &Environment) -> anyhow::Result<usize> {
    let arguments = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
    let ignored = git(folder, environment, &arguments).await?;
    let build_folders = ignored
        .split('\0')
        .filter_map(|path| path.strip_suffix('/'))
        .filter(|path| path.rsplit('/').next().is_some_and(|name| BUILD_FOLDERS.contains(&name)));
    let mut cleared = 0;
    for path in build_folders {
        match crate::platform::remove_tree(&Path::new(folder).join(path)).await {
            Ok(()) => cleared += 1,
            Err(error) => tracing::warn!(folder, path, "couldn't delete a build folder: {error}"),
        }
    }
    Ok(cleared)
}

/// Forgets the worktrees whose folders have gone.
pub async fn prune_worktrees(repository: &str, environment: &Environment) {
    let _ = git(repository, environment, &["worktree", "prune"]).await;
}

/// Links the worktree at `path` and the repository to each other again.
pub async fn repair_worktree(repository: &str, environment: &Environment, path: &str) {
    if let Err(error) = git(repository, environment, &["worktree", "repair", path]).await {
        tracing::warn!(path, "couldn't link the worktree to its repository again: {error:#}");
    }
}

pub async fn rename_branch(repository: &str, environment: &Environment, from: &str, to: &str) -> anyhow::Result<()> {
    git(repository, environment, &["branch", "-m", "--", from, to]).await.map(|_| ())
}

/// Starts a repository in the folder.
pub async fn init(folder: &str, environment: &Environment) -> anyhow::Result<()> {
    git(folder, environment, &["init", "--quiet"]).await.map(|_| ())
}

/// Whether a commit is checked out in the folder, for a worktree to start from. A new
/// repository has none until its first.
pub async fn has_commit(folder: &str, environment: &Environment) -> bool {
    git(folder, environment, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).await.is_ok()
}

/// Where the folder's repository was cloned from.
pub async fn origin(folder: &str, environment: &Environment) -> Option<String> {
    git(folder, environment, &["remote", "get-url", "origin"]).await.ok().map(|url| url.trim().to_string())
}

/// The commit checked out in the folder, in full.
pub async fn head_commit(folder: &str, environment: &Environment) -> Option<String> {
    commit_named(folder, environment, "HEAD").await
}

/// The branch checked out in the folder, or `None` when it is at a commit of none.
pub async fn branch_of(folder: &str, environment: &Environment) -> Option<String> {
    let name = git(folder, environment, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await.ok()?;
    Some(name.trim().to_string()).filter(|name| !name.is_empty())
}

/// What the folder has that its remote doesn't, written into `into`: `commits.bundle`, the commits
/// of `HEAD` no remote branch has, when it has any; `changes.patch`, what isn't committed, binary
/// files too; and the files git neither knows nor ignores, as `moved_work.rs` gathers them.
pub async fn pack_work(folder: &str, environment: &Environment, into: &Path) -> anyhow::Result<()> {
    if has_commit(folder, environment).await {
        let ahead = git(folder, environment, &["rev-list", "--count", "HEAD", "--not", "--remotes"]).await?;
        if ahead.trim() != "0" {
            let bundle = into.join("commits.bundle").to_string_lossy().into_owned();
            let arguments = ["bundle", "create", "--quiet", &bundle, "HEAD", "--not", "--remotes"];
            run(command("git", folder, environment, &arguments), None, NETWORK_TIMEOUT).await?;
        }
        let patch = format!("--output={}", into.join("changes.patch").display());
        let arguments =
            ["-c", "core.quotePath=false", "diff", "--binary", "--no-color", "--no-ext-diff", &patch, "HEAD"];
        run(command("git", folder, environment, &arguments), None, SNAPSHOT_TIMEOUT).await?;
    }
    let listed = git(folder, environment, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
    let (folder, into) = (PathBuf::from(folder), into.to_path_buf());
    tokio::task::spawn_blocking(move || {
        let paths: Vec<&str> = listed.split('\0').filter(|path| !path.is_empty()).collect();
        crate::hub::moved_work::gather(&folder, &paths, &into)
    })
    .await?
}

/// Takes in the commits of a bundle, which changes no branch.
pub async fn unbundle(repository: &str, environment: &Environment, bundle: &Path) -> anyhow::Result<()> {
    let bundle = bundle.to_string_lossy();
    run(command("git", repository, environment, &["bundle", "unbundle", &bundle]), None, NETWORK_TIMEOUT).await?;
    Ok(())
}

pub async fn has_commit_named(repository: &str, environment: &Environment, name: &str) -> bool {
    commit_named(repository, environment, name).await.is_some()
}

/// Whether `ancestor` is `commit` or comes before it.
pub async fn is_ancestor(repository: &str, environment: &Environment, ancestor: &str, commit: &str) -> bool {
    git(repository, environment, &["merge-base", "--is-ancestor", ancestor, commit]).await.is_ok()
}

/// Where `branch` is checked out: the repository's own folder, or one of its worktrees.
pub async fn checked_out_at(repository: &str, environment: &Environment, branch: &str) -> Option<String> {
    if current_branch(repository).as_deref() == Some(branch) {
        return Some(repository.to_string());
    }
    worktree_holding(repository, environment, branch).await
}

/// Makes the worktree at `path` at `commit`: on `branch`, which is made there or moved there, or at
/// the commit alone without one.
pub async fn add_worktree_at(
    repository: &str,
    environment: &Environment,
    path: &str,
    branch: Option<&str>,
    commit: &str,
) -> anyhow::Result<()> {
    prune_worktrees(repository, environment).await;
    let arguments = match branch {
        Some(branch) => vec!["worktree", "add", "--quiet", "--no-track", "-B", branch, path, commit],
        None => vec!["worktree", "add", "--quiet", "--detach", path, commit],
    };
    run(command("git", repository, environment, &arguments), None, WORKTREE_TIMEOUT).await?;
    Ok(())
}

/// Applies a patch `git diff --binary` wrote to the files of the folder.
pub async fn apply_patch(folder: &str, environment: &Environment, patch: &Path) -> anyhow::Result<()> {
    let patch = patch.to_string_lossy();
    git(folder, environment, &["apply", "--binary", "--whitespace=nowarn", &patch]).await.map(|_| ())
}

/// Clones the repository at `url` into `into`.
pub async fn clone(url: &str, into: &str, environment: &Environment) -> anyhow::Result<()> {
    let home = environment.variables.get("HOME").map(String::as_str).unwrap_or("/");
    run(command("git", home, environment, &["clone", "--quiet", url, into]), None, NETWORK_TIMEOUT).await?;
    Ok(())
}

async fn git(folder: &str, environment: &Environment, arguments: &[&str]) -> anyhow::Result<String> {
    run(command("git", folder, environment, arguments), None, QUICK).await
}

pub(crate) fn command(program: &str, folder: &str, environment: &Environment, arguments: &[&str]) -> Command {
    let mut command = crate::platform::command(environment.program(program));
    if cfg!(windows) && program == "git" {
        // Worktrees nest a project's paths a few folders deeper than Windows' 260 characters allow.
        command.args(["-c", "core.longpaths=true"]);
    }
    command
        .args(arguments)
        .current_dir(folder)
        .env_clear()
        .envs(&environment.variables)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Looking doesn't lock the index, which would fail the agent's own git meanwhile.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    crate::platform::lower_child_priority(&mut command);
    command
}

/// What the program printed. `input` is what it reads.
pub(crate) async fn run(mut command: Command, input: Option<&str>, timeout: Duration) -> anyhow::Result<String> {
    let program = command.as_std().get_program().to_string_lossy().into_owned();
    command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // In a group, so that what it started, as a commit's hook, is stopped with it.
    let (child, group) = crate::platform::spawn_group(&mut command).with_context(|| match program.as_str() {
        "gh" => "GitHub's gh isn't installed on your server.".to_string(),
        _ => "Git isn't installed on your server.".to_string(),
    })?;
    let running = StopOnDrop::new(group);
    let Ok(output) = tokio::time::timeout(timeout, output_given(child, input)).await else {
        bail!("{program} took too long and was stopped.");
    };
    let output = output?;
    running.ended();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        bail!("{}", refusal(if stderr.trim().is_empty() { &stdout } else { &stderr }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The end of what the program said, without the word git starts every complaint with.
fn refusal(said: &str) -> String {
    let said = said.trim();
    let start = said.char_indices().rev().nth(REFUSAL_CHARS - 1).map_or(0, |(start, _)| start);
    let said = &said[start..];
    let said = said.strip_prefix("fatal: ").or_else(|| said.strip_prefix("error: ")).unwrap_or(said);
    let mut letters = said.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Git failed without saying why.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_has_one_key_however_its_remote_is_written() {
        let urls = [
            "git@github.com:Owner/name.git",
            "https://github.com/Owner/name",
            "https://user:token@GitHub.com/Owner/name.git/",
            "ssh://git@github.com:22/Owner/name.git",
            "git+ssh://git@github.com/Owner/name",
        ];

        for url in urls {
            assert_eq!(repository_key(url).as_deref(), Some("github.com/Owner/name"), "{url}");
        }
        assert_eq!(repository_key("/srv/git/name.git").as_deref(), Some("/srv/git/name"));
        assert_eq!(repository_key("file:///srv/git/name").as_deref(), Some("/srv/git/name"));
        assert_eq!(repository_key(""), None);
    }

    #[test]
    fn the_origin_is_the_remote_named_origin_or_else_the_first() {
        let config = "[core]\n\tbare = false\n[remote \"fork\"]\n\turl = git@github.com:me/name.git\n\
                      [remote \"origin\"]\n\turl = https://github.com/owner/name\n\tfetch = +refs/heads/*\n";

        let urls = remote_urls(config);

        assert_eq!(urls[0], ("fork".to_string(), "git@github.com:me/name.git".to_string()));
        assert_eq!(urls[1], ("origin".to_string(), "https://github.com/owner/name".to_string()));

        let windows = remote_urls("[remote \"origin\"]\n\turl = C:\\\\Users\\\\me\\\\origin\n");
        assert_eq!(windows[0].1, r"C:\Users\me\origin");
        assert_eq!(remote_urls("[remote \"origin\"]\n\turl = \"/srv/my repo\"\n")[0].1, "/srv/my repo");
    }

    fn names(branches: &[Branch]) -> Vec<&str> {
        branches.iter().map(|branch| branch.name.as_str()).collect()
    }

    #[test]
    fn a_branch_on_the_remote_is_listed_once_and_only_when_it_is_not_local() {
        let refs = "refs/heads/feature/login\t*\t\n\
                    refs/heads/main\t \t\n\
                    refs/remotes/origin/HEAD\t \trefs/remotes/origin/main\n\
                    refs/remotes/origin/main\t \t\n\
                    refs/remotes/origin/fix/typo\t \t\n\
                    refs/remotes/fork/fix/typo\t \t\n";

        let branches = listed(refs);

        assert_eq!(names(&branches), ["feature/login", "main", "fix/typo"]);
        assert_eq!(branches.iter().map(|branch| branch.remote).collect::<Vec<_>>(), [false, false, true]);
        assert_eq!(branches.iter().map(|branch| branch.current).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(branches.iter().map(|branch| branch.default).collect::<Vec<_>>(), [false, true, false]);
    }

    #[test]
    fn without_a_remote_the_default_is_the_usual_name() {
        let branches = listed("refs/heads/topic\t*\t\nrefs/heads/master\t \t\n");

        assert_eq!(branches.iter().find(|branch| branch.default).map(|branch| branch.name.as_str()), Some("master"));
    }

    #[test]
    fn status_is_read_with_its_branch_and_files() {
        let listing = "# branch.oid 1234abcd\0# branch.head feature/login\0# branch.upstream origin/feature/login\0\
                       # branch.ab +2 -1\0\
                       1 .M N... 100644 100644 100644 aaa bbb src/main with space.rs\0\
                       1 D. N... 100644 000000 000000 aaa bbb gone.rs\0\
                       2 R. N... 100644 100644 100644 aaa bbb R100 new name.rs\0old name.rs\0\
                       ? notes/\0";

        let mut read = read_status(listing);
        count_lines(&mut read.files, "3\t1\tsrc/main with space.rs\0-\t-\timage.png\0");

        assert_eq!((read.head.as_str(), read.branch.as_deref()), ("1234abcd", Some("feature/login")));
        assert_eq!((read.upstream, read.ahead, read.behind), (true, 2, 1));
        let files: Vec<_> = read.files.iter().map(|file| (file.path.as_str(), file.change, file.added)).collect();
        assert_eq!(
            files,
            [
                ("src/main with space.rs", Change::Modified, 3),
                ("gone.rs", Change::Deleted, 0),
                ("new name.rs", Change::Renamed, 0),
                ("notes/", Change::Added, 0)
            ]
        );
        assert_eq!(read.files[2].from.as_deref(), Some("old name.rs"));
    }

    #[test]
    fn the_files_between_two_commits_are_read_with_their_counts_and_renames() {
        let mut files = read_names("M\0src/main.rs\0A\0notes with space.md\0D\0gone.rs\0R087\0old.rs\0new.rs\0");
        count_lines(
            &mut files,
            "3\t1\tsrc/main.rs\x002\t0\tnotes with space.md\x000\t9\tgone.rs\x004\t2\t\0old.rs\0new.rs\0",
        );

        let read: Vec<_> =
            files.iter().map(|file| (file.path.as_str(), file.change, file.added, file.removed)).collect();
        assert_eq!(
            read,
            [
                ("src/main.rs", Change::Modified, 3, 1),
                ("notes with space.md", Change::Added, 2, 0),
                ("gone.rs", Change::Deleted, 0, 9),
                ("new.rs", Change::Renamed, 4, 2)
            ]
        );
        assert_eq!(files[3].from.as_deref(), Some("old.rs"));
    }

    #[test]
    fn a_new_repository_has_a_branch_and_no_commit() {
        let read = read_status("# branch.oid (initial)\0# branch.head main\0? README\0");

        assert_eq!((read.head.as_str(), read.branch.as_deref(), read.upstream), ("", Some("main"), false));
    }

    fn test_environment() -> Environment {
        let mut variables: std::collections::HashMap<String, String> =
            std::env::vars().filter(|(name, _)| name == "PATH").collect();
        for (name, value) in [("NAME", "Test"), ("EMAIL", "test@motile.app")] {
            variables.insert(format!("GIT_AUTHOR_{name}"), value.to_string());
            variables.insert(format!("GIT_COMMITTER_{name}"), value.to_string());
        }
        variables.insert("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string());
        Environment::fixed(variables, Default::default())
    }

    /// A repository with a commit, a changed file, a new folder, and two repositories inside it:
    /// one with a commit beside the new folder's file, one without in a folder of its own.
    async fn repository_with_repositories_inside() -> (tempfile::TempDir, Environment) {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let path = |inside: &str| folder.path().join(inside).to_str().unwrap().to_string();

        for repository in ["", "notes/clone", "tools/scratch"] {
            std::fs::create_dir_all(path(repository)).unwrap();
            init(&path(repository), &environment).await.unwrap();
        }
        std::fs::write(path("tracked.txt"), "one\n").unwrap();
        commit(&path(""), &environment, "Start", &[]).await.unwrap();
        git(&path("notes/clone"), &environment, &["commit", "--quiet", "--allow-empty", "-m", "Start"]).await.unwrap();
        std::fs::write(path("tracked.txt"), "two\n").unwrap();
        std::fs::write(path("notes/new.txt"), "new\n").unwrap();
        std::fs::write(path("tools/scratch/private.txt"), "private\n").unwrap();
        (folder, environment)
    }

    async fn files_of(folder: &str, environment: &Environment, tree: &str) -> String {
        git(folder, environment, &["ls-tree", "-r", "--name-only", tree]).await.unwrap()
    }

    #[tokio::test]
    async fn a_repository_inside_is_no_change_and_is_never_committed() {
        let (folder, environment) = repository_with_repositories_inside().await;
        let folder = folder.path().to_str().unwrap();

        let (_, files, _) = status(folder, &environment).await.unwrap();
        let mut changed: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        changed.sort_unstable();
        assert_eq!(changed, ["notes/", "tracked.txt"]);

        let (_, tree) = uncommitted(folder, &environment).await.unwrap();
        assert_eq!(files_of(folder, &environment, &tree).await, "notes/new.txt\ntracked.txt\n");

        commit(folder, &environment, "Everything", &[]).await.unwrap();
        assert_eq!(files_of(folder, &environment, "HEAD").await, "notes/new.txt\ntracked.txt\n");
        assert_eq!(status(folder, &environment).await.unwrap().1, []);
    }

    #[tokio::test]
    async fn the_refresh_of_an_index_whose_files_were_touched_is_saved() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        init(folder, &environment).await.unwrap();
        let file = Path::new(folder).join("tracked.txt");
        std::fs::write(&file, "one\n").unwrap();
        commit(folder, &environment, "Start", &[]).await.unwrap();
        let touched = std::time::SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(touched).unwrap();
        assert!(git(folder, &environment, &["diff-files", "--quiet"]).await.is_err(), "git doesn't know yet");

        save_index_refresh(folder.to_string(), environment.clone()).await;

        git(folder, &environment, &["diff-files", "--quiet"]).await.unwrap();
        assert_eq!(status(folder, &environment).await.unwrap().1, []);
        let left: Vec<_> = std::fs::read_dir(Path::new(folder).join(".git")).unwrap().flatten().collect();
        assert!(left.iter().all(|entry| !entry.file_name().to_string_lossy().contains("motile")), "{left:?}");
    }

    #[tokio::test]
    async fn a_new_repository_has_no_commit_until_its_first() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        init(folder, &environment).await.unwrap();

        assert!(status(folder, &environment).await.unwrap().0.no_commit);
        assert!(!has_commit(folder, &environment).await);

        git(folder, &environment, &["commit", "--quiet", "--allow-empty", "-m", "Start"]).await.unwrap();
        assert!(!status(folder, &environment).await.unwrap().0.no_commit);
        assert!(has_commit(folder, &environment).await);
    }

    #[tokio::test]
    async fn a_chosen_folder_is_committed_without_the_repository_inside_it() {
        let (folder, environment) = repository_with_repositories_inside().await;
        let folder = folder.path().to_str().unwrap();

        commit(folder, &environment, "Notes", &["notes/".to_string()]).await.unwrap();

        assert_eq!(files_of(folder, &environment, "HEAD").await, "notes/new.txt\ntracked.txt\n");
        assert_eq!(git(folder, &environment, &["show", "HEAD:tracked.txt"]).await.unwrap(), "one\n");
    }

    #[tokio::test]
    async fn a_pull_rebases_the_branch_onto_the_remote_and_undoes_a_rebase_that_conflicts() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let path = |inside: &str| folder.path().join(inside).to_str().unwrap().to_string();
        let (origin, ours, theirs) = (path("origin"), path("ours"), path("theirs"));
        let write = |clone: &str, file: &str, text: &str| std::fs::write(format!("{clone}/{file}"), text).unwrap();
        let subjects = async |clone: &str| git(clone, &environment, &["log", "--format=%s"]).await.unwrap();
        let root = path("");

        git(&root, &environment, &["init", "--quiet", "--bare", &origin]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &ours]).await.unwrap();
        write(&ours, "shared.txt", "start\n");
        commit(&ours, &environment, "Start", &[]).await.unwrap();
        git(&ours, &environment, &["push", "--quiet", "-u", "origin", "HEAD"]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &theirs]).await.unwrap();

        write(&theirs, "theirs.txt", "theirs\n");
        commit(&theirs, &environment, "Theirs", &[]).await.unwrap();
        git(&theirs, &environment, &["push", "--quiet"]).await.unwrap();
        write(&ours, "ours.txt", "ours\n");
        commit(&ours, &environment, "Ours", &[]).await.unwrap();

        pull(&ours, &environment).await.unwrap();
        assert_eq!(subjects(&ours).await, "Ours\nTheirs\nStart\n");

        write(&theirs, "shared.txt", "theirs\n");
        commit(&theirs, &environment, "Theirs again", &[]).await.unwrap();
        git(&theirs, &environment, &["push", "--quiet"]).await.unwrap();
        write(&ours, "shared.txt", "ours\n");
        commit(&ours, &environment, "Ours again", &[]).await.unwrap();

        let refused = pull(&ours, &environment).await.unwrap_err().to_string();
        assert_eq!(refused, "Your commits and the remote's change the same lines. Ask the agent to rebase the branch.");
        assert_eq!(subjects(&ours).await, "Ours again\nOurs\nTheirs\nStart\n");
        assert!(!rebasing(&ours, &environment).await);
        assert_eq!(status(&ours, &environment).await.unwrap().1, []);
    }

    #[tokio::test]
    async fn a_base_is_fast_forwarded_checked_out_or_not_and_never_loses_its_own_commits() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let path = |inside: &str| folder.path().join(inside).to_str().unwrap().to_string();
        let (origin, ours, theirs) = (path("origin"), path("ours"), path("theirs"));
        let root = path("");
        let subject =
            async |reference: &str| git(&ours, &environment, &["log", "-1", "--format=%s", reference]).await.unwrap();
        let push_theirs = async |message: &str| {
            git(&theirs, &environment, &["commit", "--quiet", "--allow-empty", "-m", message]).await.unwrap();
            git(&theirs, &environment, &["push", "--quiet", "origin", "HEAD:main", "HEAD:release"]).await.unwrap();
            start(&ours, &environment, "main", true).await;
            start(&ours, &environment, "release", true).await;
        };

        git(&root, &environment, &["init", "--quiet", "--bare", "--initial-branch=main", &origin]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &ours]).await.unwrap();
        git(&ours, &environment, &["checkout", "--quiet", "-B", "main"]).await.unwrap();
        git(&ours, &environment, &["commit", "--quiet", "--allow-empty", "-m", "Start"]).await.unwrap();
        git(&ours, &environment, &["push", "--quiet", "-u", "origin", "main", "main:release"]).await.unwrap();
        git(&ours, &environment, &["branch", "--quiet", "release", "origin/release"]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &theirs]).await.unwrap();

        push_theirs("Theirs").await;
        update_base(&ours, &environment, "main").await.unwrap();
        update_base(&ours, &environment, "release").await.unwrap();
        assert_eq!((subject("main").await, subject("release").await), ("Theirs\n".into(), "Theirs\n".into()));
        assert_eq!(status(&ours, &environment).await.unwrap().0.behind, 0);

        git(&ours, &environment, &["commit", "--quiet", "--allow-empty", "-m", "Ours"]).await.unwrap();
        push_theirs("Theirs again").await;
        let refused = update_base(&ours, &environment, "main").await.unwrap_err().to_string();
        assert_eq!(refused, "main has commits origin/main doesn't. Push them or rebase main first.");
        assert_eq!(subject("main").await, "Ours\n");
    }

    #[tokio::test]
    async fn a_pull_request_goes_into_the_base_its_worktree_was_made_from_and_holds_only_its_commits() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let path = |inside: &str| folder.path().join(inside).to_str().unwrap().to_string();
        let (origin, ours, worktree, other) = (path("origin"), path("ours"), path("worktree"), path("other"));
        let root = path("");
        let empty_commit = async |folder: &str, message: &str| {
            git(folder, &environment, &["commit", "--quiet", "--allow-empty", "-m", message]).await.unwrap();
        };

        git(&root, &environment, &["init", "--quiet", "--bare", "--initial-branch=main", &origin]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &ours]).await.unwrap();
        git(&ours, &environment, &["checkout", "--quiet", "-B", "main"]).await.unwrap();
        empty_commit(&ours, "Start").await;
        git(&ours, &environment, &["switch", "--quiet", "-c", "gb10"]).await.unwrap();
        empty_commit(&ours, "Build for the GB10").await;
        git(&ours, &environment, &["push", "--quiet", "-u", "origin", "main", "gb10"]).await.unwrap();
        git(&ours, &environment, &["switch", "--quiet", "main"]).await.unwrap();

        let start = start(&ours, &environment, "gb10", false).await;
        add_worktree(&ours, &environment, &worktree, "favicon", "gb10", &start).await.unwrap();
        empty_commit(&worktree, "Add the favicon").await;

        assert_eq!(pull_request_base(&worktree, &environment, None).await.as_deref(), Some("gb10"));
        let (commits, _, _) = branch_changes(&worktree, &environment, "gb10").await.unwrap();
        assert_eq!(commits.trim(), "Add the favicon");
        assert_eq!(status(&worktree, &environment).await.unwrap().0.ahead_of_default, 1);

        // A branch gh wasn't told a base for goes into its worktree's base, or the default branch.
        git(&ours, &environment, &["worktree", "add", "--quiet", "-b", "other", &other, "gb10"]).await.unwrap();
        assert_eq!(pull_request_base(&other, &environment, Some("gb10")).await.as_deref(), Some("gb10"));
        assert_eq!(pull_request_base(&other, &environment, None).await.as_deref(), Some("main"));
        let refused = branch_changes(&other, &environment, "release").await.unwrap_err().to_string();
        assert_eq!(refused, "origin has no branch release for the pull request to go into.");
    }

    #[tokio::test]
    async fn the_worktrees_of_a_repository_fetch_at_once_without_failing() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let path = |inside: &str| folder.path().join(inside).to_str().unwrap().to_string();
        let (origin, ours, theirs) = (path("origin"), path("ours"), path("theirs"));
        let root = path("");

        git(&root, &environment, &["init", "--quiet", "--bare", "--initial-branch=main", &origin]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &ours]).await.unwrap();
        git(&ours, &environment, &["checkout", "--quiet", "-B", "main"]).await.unwrap();
        git(&ours, &environment, &["commit", "--quiet", "--allow-empty", "-m", "Start"]).await.unwrap();
        git(&ours, &environment, &["push", "--quiet", "-u", "origin", "main"]).await.unwrap();
        git(&root, &environment, &["clone", "--quiet", &origin, &theirs]).await.unwrap();
        let worktrees: Vec<String> = (0..4).map(|index| path(&format!("worktree-{index}"))).collect();
        for (index, worktree) in worktrees.iter().enumerate() {
            let branch = format!("thread-{index}");
            git(&ours, &environment, &["worktree", "add", "--quiet", "-b", &branch, worktree]).await.unwrap();
        }
        git(&theirs, &environment, &["commit", "--quiet", "--allow-empty", "-m", "Theirs"]).await.unwrap();
        git(&theirs, &environment, &["push", "--quiet"]).await.unwrap();

        let (first, second, third, fourth, started) = tokio::join!(
            fetch(&worktrees[0], &environment),
            fetch(&worktrees[1], &environment),
            fetch(&worktrees[2], &environment),
            fetch(&ours, &environment),
            start(&worktrees[3], &environment, "main", true),
        );

        assert_eq!([first, second, third, fourth, started.problem], [None, None, None, None, None]);
        assert_eq!(started.reference, "refs/remotes/origin/main");
        let fetched = git(&ours, &environment, &["log", "-1", "--format=%s", "origin/main"]).await.unwrap();
        assert_eq!(fetched, "Theirs\n");
    }

    #[tokio::test]
    async fn reads_asked_while_one_works_share_the_next_and_none_gets_one_from_before_it_asked() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static IN_FLIGHT: LazyLock<InFlight<usize>> = LazyLock::new(InFlight::default);
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let work = |runs: Arc<AtomicUsize>, release: Arc<tokio::sync::Semaphore>| async move {
            let number = runs.fetch_add(1, Ordering::SeqCst) + 1;
            release.acquire().await.unwrap().forget();
            number
        };
        let ran = |count: usize| {
            let runs = runs.clone();
            async move {
                while runs.load(Ordering::SeqCst) < count {
                    tokio::task::yield_now().await;
                }
            }
        };

        let first = tokio::spawn(IN_FLIGHT.run("repo".to_string(), work(runs.clone(), release.clone())));
        ran(1).await;
        let second = tokio::spawn(IN_FLIGHT.run("repo".to_string(), work(runs.clone(), release.clone())));
        let third = tokio::spawn(IN_FLIGHT.run("repo".to_string(), work(runs.clone(), release.clone())));
        release.add_permits(1);
        assert_eq!(first.await.unwrap(), Some(1));
        ran(2).await;
        release.add_permits(1);

        assert_eq!((second.await.unwrap(), third.await.unwrap()), (Some(2), Some(2)));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn every_ignored_name_is_found_however_many_there_are_and_however_git_quotes_them() {
        let environment = test_environment();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let odd = ["deps/with space", "deps/new\nline", "deps/größe-日本", "deps/\"quoted\""].map(String::from);
        assert_eq!(ignored(folder, &environment, &odd).await, HashSet::new(), "outside a repository");
        init(folder, &environment).await.unwrap();
        std::fs::write(Path::new(folder).join(".gitignore"), "deps/\n").unwrap();
        let kept = "src/main.rs".to_string();

        for count in [0, 1, 5_000, 50_000] {
            let names = (0..count).map(|index| format!("deps/libsomething_long-{index:032x}.rmeta"));
            let names: Vec<String> = names.chain(odd.clone()).collect();
            let asked: Vec<String> = names.iter().cloned().chain([kept.clone()]).collect();

            assert!(ignored(folder, &environment, &asked).await == names.into_iter().collect(), "{count} names");
        }
        assert_eq!(ignored(folder, &environment, &[kept]).await, HashSet::new());
    }

    /// More than any pipe holds, and than tokio hands over at once on Windows.
    fn long_input() -> String {
        "a line of the input\n".repeat(200_000)
    }

    #[tokio::test]
    async fn a_program_that_ends_without_reading_its_input_is_told_by_its_own_words() {
        let refusing = crate::platform::shell_script("echo 'fatal: not today' >&2; exit 1").unwrap();
        let refused = run(refusing, Some(&long_input()), QUICK).await.unwrap_err();
        assert_eq!(refused.to_string(), "Not today");

        let folder = tempfile::tempdir().unwrap();
        let commit = command("git", folder.path().to_str().unwrap(), &test_environment(), &["commit", "-F", "-"]);
        let refused = run(commit, Some(&long_input()), QUICK).await.unwrap_err();
        assert!(refused.to_string().starts_with("Not a git repository"), "{refused}");

        let deaf = crate::platform::shell_script("exit 0").unwrap();
        assert!(run(deaf, Some(&long_input()), QUICK).await.is_err(), "its input was lost");
    }

    /// A program that starts another, says so in `started` and never reads its input, as a hook that
    /// hangs. The other would write `outlived` once `go` is there.
    fn hanging(folder: &Path) -> Command {
        let script = "(touch started; while [ ! -e go ]; do sleep 0.1; done; touch outlived) & wait";
        let mut command = crate::platform::shell_script(script).unwrap();
        command.current_dir(folder);
        command
    }

    async fn assert_nothing_outlived(folder: &Path) {
        std::fs::write(folder.join("go"), "").unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(!folder.join("outlived").exists(), "what it started still runs");
    }

    #[tokio::test]
    async fn a_program_that_hangs_is_stopped_at_the_timeout_with_what_it_started() {
        let folder = tempfile::tempdir().unwrap();

        let stopped = run(hanging(folder.path()), Some(&long_input()), Duration::from_secs(5)).await.unwrap_err();

        assert!(stopped.to_string().ends_with("took too long and was stopped."), "{stopped}");
        assert_nothing_outlived(folder.path()).await;
    }

    #[tokio::test]
    async fn a_program_is_stopped_with_what_it_started_once_nobody_waits_for_it() {
        let folder = tempfile::tempdir().unwrap();
        let started = async {
            while !folder.path().join("started").exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };

        let input = long_input();
        tokio::select! {
            ran = run(hanging(folder.path()), Some(&input), COMMIT_TIMEOUT) => panic!("it ended: {ran:?}"),
            _ = started => {}
        }

        assert_nothing_outlived(folder.path()).await;
    }

    #[tokio::test]
    async fn what_a_program_leaves_running_goes_on_once_it_ended() {
        let folder = tempfile::tempdir().unwrap();
        let script = "(while [ ! -e go ]; do sleep 0.1; done; touch outlived) </dev/null >/dev/null 2>&1 & echo done";
        let mut command = crate::platform::shell_script(script).unwrap();
        command.current_dir(folder.path());

        assert_eq!(run(command, None, QUICK).await.unwrap(), "done\n");

        std::fs::write(folder.path().join("go"), "").unwrap();
        let outlived = async {
            while !folder.path().join("outlived").exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), outlived).await.expect("git's own daemons go on");
    }
}
