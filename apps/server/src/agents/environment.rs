//! Where the agent CLIs are and the environment to run them in. A service starts with a bare
//! `PATH`, so the user's login shell is asked for its environment.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use motile_protocol::wire::{Agent, AgentInfo};
use tokio::process::Command;

use super::executable_name;
use super::opencode::server::Servers;

/// Clones share what is installed, so a CLI installed while the server runs reaches them all.
#[derive(Clone)]
pub struct Environment {
    pub variables: HashMap<String, String>,
    installed: Arc<RwLock<HashMap<Agent, Installed>>>,
    /// The accounts' OpenCode servers that run, which everything that asks one shares.
    pub opencode: Arc<Servers>,
    /// A stand-in for GitHub's `gh` from `MOTILE_GH_PATH`, for the dev apps.
    gh: Option<PathBuf>,
    /// `agy` was signed in outside Motile when last asked, which its usual account goes on with.
    pub antigravity_in_terminal: Arc<AtomicBool>,
}

#[derive(Clone, PartialEq)]
struct Installed {
    path: PathBuf,
    version: String,
    stamp: Stamp,
}

/// What changes when a CLI is installed again: where its link leads, and that file's identity,
/// times and size. A file put in its place has another inode, even when its time and size are the
/// same, and its change time is set by the kernel on every create, rename and write, so an
/// installer that pins the modified time (npm does) can't keep it. Windows has neither, so its
/// creation time stands in.
#[derive(Clone, PartialEq)]
struct Stamp {
    target: PathBuf,
    inode: u64,
    changed: (i64, i64),
    modified: Option<SystemTime>,
    size: u64,
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let target = crate::platform::canonicalize(path).ok()?;
        let metadata = target.metadata().ok()?;
        let (inode, changed) = identity(&metadata);
        Some(Self { inode, changed, modified: metadata.modified().ok(), size: metadata.len(), target })
    }
}

#[cfg(unix)]
fn identity(metadata: &std::fs::Metadata) -> (u64, (i64, i64)) {
    use std::os::unix::fs::MetadataExt;
    (metadata.ino(), (metadata.ctime(), metadata.ctime_nsec()))
}

#[cfg(windows)]
fn identity(metadata: &std::fs::Metadata) -> (u64, (i64, i64)) {
    use std::os::windows::fs::MetadataExt;
    (0, (metadata.creation_time() as i64, 0))
}

impl Environment {
    pub async fn resolve() -> Self {
        let gh = std::env::var_os("MOTILE_GH_PATH").map(PathBuf::from);
        let mut variables = shell_environment().await;
        with_local_bin(&mut variables);
        let environment = Self {
            variables,
            installed: Arc::default(),
            opencode: Arc::default(),
            gh,
            antigravity_in_terminal: Arc::default(),
        };
        environment.refresh().await;
        environment
    }

    /// Skips the lookup, for tests that stand in for the agents.
    pub fn fixed(variables: HashMap<String, String>, executables: HashMap<Agent, PathBuf>) -> Self {
        let installed = executables.into_iter().map(|(agent, path)| {
            let stamp = Stamp { target: path.clone(), inode: 0, changed: (0, 0), modified: None, size: 0 };
            (agent, Installed { path, version: "test".to_string(), stamp })
        });
        let installed = Arc::new(RwLock::new(installed.collect()));
        Self { variables, installed, opencode: Arc::default(), gh: None, antigravity_in_terminal: Arc::default() }
    }

    /// Looks for the agents' CLIs again, asking only a new or changed one its version. True when
    /// what is installed changed.
    pub async fn refresh(&self) -> bool {
        let known = self.read_installed().clone();
        let mut found = HashMap::new();
        let mut probes = tokio::task::JoinSet::new();
        for agent in crate::agent_accounts::AGENTS {
            let Some(path) = locate(agent, &self.variables) else { continue };
            let Some(stamp) = Stamp::of(&path) else { continue };
            if let Some(same) = known.get(&agent).filter(|known| known.path == path && known.stamp == stamp) {
                found.insert(agent, same.clone());
                continue;
            }
            let variables = self.variables.clone();
            probes.spawn(async move {
                let version = version(&path, &variables).await?;
                Some((agent, Installed { path, version, stamp }))
            });
        }
        while let Some(probed) = probes.join_next().await {
            if let Ok(Some((agent, installed))) = probed {
                found.insert(agent, installed);
            }
        }
        let changed = found != known;
        *self.installed.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = found;
        changed
    }

    /// Asks the agent's CLI its version again, as after an update that left its file in place.
    pub async fn refresh_agent(&self, agent: Agent) {
        self.installed.write().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&agent);
        self.refresh().await;
    }

    /// The same, with `PATH` as a new login would have it on Windows, where an installer that ran
    /// since the server started only changed the registry's.
    pub fn fresh(&self) -> Self {
        #[cfg(windows)]
        {
            let mut environment = self.clone();
            let path = environment.variables.get("PATH").cloned().unwrap_or_default();
            environment.variables.insert("PATH".to_string(), with_registry_path(&path));
            environment
        }
        #[cfg(unix)]
        self.clone()
    }

    /// The folders a CLI would be installed in.
    pub fn search_folders(&self) -> HashSet<PathBuf> {
        crate::agent_accounts::AGENTS.into_iter().flat_map(|agent| search_folders(agent, &self.variables)).collect()
    }

    fn read_installed(&self) -> std::sync::RwLockReadGuard<'_, HashMap<Agent, Installed>> {
        self.installed.read().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The same, with these variables set besides.
    pub fn with(&self, variables: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut environment = self.clone();
        environment.variables.extend(variables);
        environment
    }

    /// The program to run for `name`: the stand-in for `gh` when there is one, and on Windows the
    /// one found on this environment's `PATH`, which may be a `.cmd` that Windows only runs by its
    /// full name.
    pub fn program(&self, name: &str) -> PathBuf {
        if let Some(gh) = self.gh.as_ref().filter(|_| name == "gh") {
            return gh.clone();
        }
        if cfg!(windows) {
            let path = self.variables.get("PATH").map(String::as_str).unwrap_or_default();
            if let Some(found) = crate::platform::find_executable(name, std::env::split_paths(path)) {
                return found;
            }
        }
        PathBuf::from(name)
    }

    pub fn executable(&self, agent: Agent) -> Option<PathBuf> {
        self.read_installed().get(&agent).map(|installed| installed.path.clone())
    }

    pub fn hostname() -> String {
        crate::platform::hostname()
    }

    pub fn version(&self, agent: Agent) -> Option<String> {
        self.read_installed().get(&agent).map(|installed| installed.version.clone())
    }

    pub fn agents(&self) -> Vec<AgentInfo> {
        let installed = self.read_installed();
        crate::agent_accounts::AGENTS
            .into_iter()
            .map(|agent| AgentInfo {
                agent,
                version: installed.get(&agent).map(|installed| installed.version.clone()),
                latest: None,
                update_command: None,
                update: None,
            })
            .collect()
    }
}

fn override_variable(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "MOTILE_CLAUDE_PATH",
        Agent::Codex => "MOTILE_CODEX_PATH",
        Agent::Antigravity => "MOTILE_ANTIGRAVITY_PATH",
        Agent::OpenCode => "MOTILE_OPENCODE_PATH",
    }
}

fn locate(agent: Agent, variables: &HashMap<String, String>) -> Option<PathBuf> {
    if let Ok(path) = std::env::var(override_variable(agent)) {
        return is_executable(Path::new(&path)).then(|| PathBuf::from(path));
    }
    crate::platform::find_executable(executable_name(agent), search_folders(agent, variables))
}

fn search_folders(agent: Agent, variables: &HashMap<String, String>) -> Vec<PathBuf> {
    if let Ok(path) = std::env::var(override_variable(agent)) {
        return Path::new(&path).parent().map(Path::to_path_buf).into_iter().collect();
    }
    let on_path = std::env::split_paths(variables.get("PATH").map(String::as_str).unwrap_or_default());
    #[cfg(windows)]
    let on_path = on_path.chain(crate::platform::registry_path());
    on_path.filter(|folder| folder.is_absolute()).chain(usual_folders(agent, variables)).collect()
}

/// `PATH` with `~/.local/bin` at its end, where Claude Code and GitHub's CLI are installed, which
/// a login shell often lacks.
fn with_local_bin(variables: &mut HashMap<String, String>) {
    let Some(home) = variables.get("HOME") else { return };
    let folder = Path::new(home).join(".local").join("bin");
    let path = variables.get("PATH").cloned().unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if folders.contains(&folder) {
        return;
    }
    folders.push(folder);
    if let Ok(joined) = std::env::join_paths(folders) {
        variables.insert("PATH".to_string(), joined.to_string_lossy().into_owned());
    }
}

static PATH_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Says that `PATH` changed, as Windows tells every window when an installer changes it, so the
/// agents are looked for again.
pub fn refresh_path() {
    PATH_CHANGED.notify_one();
}

pub async fn path_changed() {
    PATH_CHANGED.notified().await;
}

/// Where the official installers put the CLIs when `PATH` doesn't say.
#[cfg(unix)]
fn usual_folders(_agent: Agent, variables: &HashMap<String, String>) -> Vec<PathBuf> {
    let home = variables.get("HOME").cloned().unwrap_or_default();
    let folders = [
        format!("{home}/.local/bin"),
        "/usr/local/bin".to_string(),
        format!("{home}/.bun/bin"),
        format!("{home}/.opencode/bin"),
    ];
    folders.map(PathBuf::from).into()
}

#[cfg(windows)]
fn usual_folders(agent: Agent, variables: &HashMap<String, String>) -> Vec<PathBuf> {
    let folder = |name: &str| variables.get(name).map(PathBuf::from);
    let (home, local, roaming) = (folder("USERPROFILE"), folder("LOCALAPPDATA"), folder("APPDATA"));
    let own = match agent {
        Agent::Claude => home.as_ref().map(|home| home.join(r".local\bin")),
        Agent::Codex => local.as_ref().map(|local| local.join(r"Programs\OpenAI\Codex\bin")),
        Agent::Antigravity => local.as_ref().map(|local| local.join(r"agy\bin")),
        Agent::OpenCode => home.as_ref().map(|home| home.join(r".opencode\bin")),
    };
    let shared = [
        roaming.as_ref().map(|roaming| roaming.join("npm")),
        local.as_ref().map(|local| local.join("pnpm")),
        local.as_ref().map(|local| local.join(r"Volta\bin")),
        home.as_ref().map(|home| home.join(r".bun\bin")),
        home.as_ref().map(|home| home.join(r"scoop\shims")),
    ];
    own.into_iter().chain(shared.into_iter().flatten()).collect()
}

fn is_executable(path: &Path) -> bool {
    crate::platform::is_executable(path)
}

async fn version(executable: &Path, variables: &HashMap<String, String>) -> Option<String> {
    let mut command = crate::platform::command(executable);
    command.arg("--version").env_clear().envs(variables);
    let output = run(command, Duration::from_secs(10)).await?;
    output.lines().next().map(version_number)
}

/// The number in what a CLI says its version is: `2.1.317` of `2.1.317 (Claude Code)`, of
/// `codex-cli 2.1.317` and of `opencode v2.1.317`.
fn version_number(line: &str) -> String {
    let numbers = line.split_whitespace().map(|word| word.strip_prefix('v').unwrap_or(word));
    let number = numbers.into_iter().find(|word| word.starts_with(|first: char| first.is_ascii_digit()));
    number.unwrap_or(line.trim()).to_string()
}

#[cfg(unix)]
async fn shell_environment() -> HashMap<String, String> {
    const START: &str = "__MOTILE_ENV_START__";
    const END: &str = "__MOTILE_ENV_END__";

    let mut variables: HashMap<String, String> = std::env::vars().collect();
    let shell = variables.get("SHELL").filter(|shell| !shell.is_empty()).cloned().unwrap_or_else(login_shell);
    let mut command = crate::platform::command(shell);
    command.args(["-ilc", &format!("printf '{START}'; env; printf '{END}'")]);
    let Some(output) = run(command, Duration::from_secs(5)).await else { return variables };
    let Some(listing) = output.split_once(START).and_then(|(_, rest)| rest.split_once(END)).map(|(listing, _)| listing)
    else {
        return variables;
    };
    for line in listing.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        variables.insert(name.to_string(), value.to_string());
    }
    variables
}

/// Windows has no login shell: the server's own variables, with the names in upper case as
/// Windows reads them alike, `HOME` for the programs that look for it, and `PATH` followed by
/// the folders a new login would have that it lacks, since an installer only changes the
/// registry's.
#[cfg(windows)]
async fn shell_environment() -> HashMap<String, String> {
    let mut variables: HashMap<String, String> =
        std::env::vars().map(|(name, value)| (name.to_ascii_uppercase(), value)).collect();
    if let Some(home) = variables.get("USERPROFILE").cloned() {
        variables.entry("HOME".to_string()).or_insert(home);
    }
    let path = with_registry_path(variables.get("PATH").map(String::as_str).unwrap_or_default());
    variables.insert("PATH".to_string(), path);
    variables
}

/// `path` followed by the registry's folders it doesn't have yet.
#[cfg(windows)]
fn with_registry_path(path: &str) -> String {
    let mut folders: Vec<PathBuf> = std::env::split_paths(path).collect();
    let known: HashSet<String> =
        folders.iter().map(|folder| folder.to_string_lossy().trim_end_matches('\\').to_lowercase()).collect();
    for folder in crate::platform::registry_path() {
        if !known.contains(&folder.to_string_lossy().trim_end_matches('\\').to_lowercase()) {
            folders.push(folder);
        }
    }
    std::env::join_paths(folders)
        .map(|joined| joined.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

#[cfg(unix)]
use crate::platform::login_shell;
pub use crate::platform::{home_dir, is_root, user_name};

/// Stdout of a short-lived process, or `None` if it failed or took too long.
async fn run(mut command: Command, timeout: Duration) -> Option<String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let child = command.spawn().ok()?;
    let output = tokio::time::timeout(timeout, child.wait_with_output()).await.ok()?.ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::version_number;

    #[test]
    fn keeps_only_the_version_number() {
        assert_eq!(version_number("2.1.317 (Claude Code)"), "2.1.317");
        assert_eq!(version_number("codex-cli 0.46.0\n"), "0.46.0");
        assert_eq!(version_number("opencode v2.6.6"), "2.6.6");
        assert_eq!(version_number(" nightly "), "nightly");
    }
}
