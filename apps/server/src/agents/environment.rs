//! Where the agent CLIs are and the environment to run them in. A service starts with a bare
//! `PATH`, so the user's login shell is asked for its environment.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use motile_protocol::wire::{Agent, AgentInfo};
use tokio::process::Command;

use super::executable_name;

/// Clones share what is installed, so a CLI installed while the server runs reaches them all.
#[derive(Clone)]
pub struct Environment {
    pub variables: HashMap<String, String>,
    installed: Arc<RwLock<HashMap<Agent, Installed>>>,
    /// A stand-in for GitHub's `gh` from `MOTILE_GH_PATH`, for the dev apps.
    gh: Option<PathBuf>,
}

#[derive(Clone, PartialEq)]
struct Installed {
    path: PathBuf,
    version: String,
    stamp: Stamp,
}

/// What changes when a CLI is installed again: where its link leads, and that file's inode, times
/// and size. A file put in its place has another inode, even when its time and size are the same,
/// and its change time is set by the kernel on every create, rename and write, so an installer that
/// pins the modified time (npm does) can't keep it.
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
        let target = path.canonicalize().ok()?;
        let metadata = target.metadata().ok()?;
        Some(Self {
            inode: metadata.ino(),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            modified: metadata.modified().ok(),
            size: metadata.len(),
            target,
        })
    }
}

impl Environment {
    pub async fn resolve() -> Self {
        let gh = std::env::var_os("MOTILE_GH_PATH").map(PathBuf::from);
        let environment = Self { variables: shell_environment().await, installed: Arc::default(), gh };
        environment.refresh().await;
        environment
    }

    /// Skips the lookup, for tests that stand in for the agents.
    pub fn fixed(variables: HashMap<String, String>, executables: HashMap<Agent, PathBuf>) -> Self {
        let installed = executables.into_iter().map(|(agent, path)| {
            let stamp = Stamp { target: path.clone(), inode: 0, changed: (0, 0), modified: None, size: 0 };
            (agent, Installed { path, version: "test".to_string(), stamp })
        });
        Self { variables, installed: Arc::new(RwLock::new(installed.collect())), gh: None }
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

    /// The program to run for `name`: the stand-in for `gh` when there is one.
    pub fn program(&self, name: &str) -> PathBuf {
        match &self.gh {
            Some(gh) if name == "gh" => gh.clone(),
            _ => PathBuf::from(name),
        }
    }

    pub fn executable(&self, agent: Agent) -> Option<PathBuf> {
        self.read_installed().get(&agent).map(|installed| installed.path.clone())
    }

    /// The machine's hostname, without the `.local` a Mac adds when no hostname is set.
    pub fn hostname() -> String {
        let mut buffer = [0u8; 256];
        let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
        if result != 0 {
            return "server".to_string();
        }
        let length = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
        let hostname = String::from_utf8_lossy(&buffer[..length]).into_owned();
        if let Some(name) = hostname.strip_suffix(".local") {
            return name.to_string();
        }
        hostname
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
    }
}

fn locate(agent: Agent, variables: &HashMap<String, String>) -> Option<PathBuf> {
    if let Ok(path) = std::env::var(override_variable(agent)) {
        return is_executable(Path::new(&path)).then(|| PathBuf::from(path));
    }
    let name = executable_name(agent);
    search_folders(agent, variables).into_iter().map(|folder| folder.join(name)).find(|path| is_executable(path))
}

fn search_folders(agent: Agent, variables: &HashMap<String, String>) -> Vec<PathBuf> {
    if let Ok(path) = std::env::var(override_variable(agent)) {
        return Path::new(&path).parent().map(Path::to_path_buf).into_iter().collect();
    }
    let home = variables.get("HOME").cloned().unwrap_or_default();
    let on_path = variables.get("PATH").map(String::as_str).unwrap_or_default().split(':');
    let usual = [format!("{home}/.local/bin"), "/usr/local/bin".to_string(), format!("{home}/.bun/bin")];
    on_path
        .filter(|folder| folder.starts_with('/'))
        .map(PathBuf::from)
        .chain(usual.into_iter().map(PathBuf::from))
        .collect()
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

async fn version(executable: &Path, variables: &HashMap<String, String>) -> Option<String> {
    let mut command = Command::new(executable);
    command.arg("--version").env_clear().envs(variables);
    let output = run(command, Duration::from_secs(10)).await?;
    output.lines().next().map(version_number)
}

/// The number in what a CLI says its version is: `2.1.317` of `2.1.317 (Claude Code)` and of
/// `codex-cli 2.1.317`.
fn version_number(line: &str) -> String {
    let number = line.split_whitespace().find(|word| word.starts_with(|first: char| first.is_ascii_digit()));
    number.unwrap_or(line.trim()).to_string()
}

async fn shell_environment() -> HashMap<String, String> {
    const START: &str = "__MOTILE_ENV_START__";
    const END: &str = "__MOTILE_ENV_END__";

    let mut variables: HashMap<String, String> = std::env::vars().collect();
    let shell = variables.get("SHELL").filter(|shell| !shell.is_empty()).cloned().unwrap_or_else(login_shell);
    let mut command = Command::new(shell);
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

pub fn login_shell() -> String {
    passwd_field(|entry| entry.pw_shell).filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/sh".to_string())
}

pub fn is_root() -> bool {
    unsafe { libc::getuid() == 0 }
}

/// The name of the user running this, from the user database rather than the environment, which
/// isn't always set.
pub fn user_name() -> String {
    passwd_field(|entry| entry.pw_name).unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "root".to_string()))
}

pub fn home_dir() -> anyhow::Result<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    passwd_field(|entry| entry.pw_dir).map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("HOME isn't set."))
}

/// A field of this user's entry in the user database, which on a Mac isn't `/etc/passwd`.
fn passwd_field(field: impl FnOnce(&libc::passwd) -> *const libc::c_char) -> Option<String> {
    let entry = unsafe { libc::getpwuid(libc::getuid()) };
    if entry.is_null() {
        return None;
    }
    let value = field(unsafe { &*entry });
    if value.is_null() {
        return None;
    }
    Some(unsafe { std::ffi::CStr::from_ptr(value) }.to_string_lossy().into_owned())
}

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
        assert_eq!(version_number(" nightly "), "nightly");
    }
}
