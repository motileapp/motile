//! Keeping the agents' CLIs current: the newest release of each, what updates the one installed
//! here given how it was installed, and running that, or the installer of one that isn't here.

use std::collections::HashMap;
use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

use motile_protocol::wire::{Agent, AgentUpdate};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// How often the newest releases are looked for.
pub const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const ASK_TIMEOUT: Duration = Duration::from_secs(10);
/// An installer that waits for an answer no one gives is stopped after this long.
const RUN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How much of what a failed command printed its error keeps.
const OUTPUT_KEPT: usize = 600;

/// What is known of each agent's releases and the update running for it.
#[derive(Default)]
pub struct Updates {
    agents: RwLock<HashMap<Agent, Known>>,
}

#[derive(Default, Clone, PartialEq)]
struct Known {
    latest: Option<String>,
    update: Option<AgentUpdate>,
    /// The version an update that failed left, which its failure stands for.
    failed_on: Option<String>,
}

impl Updates {
    pub fn latest(&self, agent: Agent) -> Option<String> {
        self.read().get(&agent).and_then(|known| known.latest.clone())
    }

    /// The update running, or the one that failed while the agent is still at the version it left:
    /// once it is installed again or updated another way, the failure no longer stands.
    pub fn update(&self, agent: Agent, version: Option<&str>) -> Option<AgentUpdate> {
        let agents = self.read();
        let known = agents.get(&agent)?;
        match &known.update {
            Some(AgentUpdate::Failed { .. }) if known.failed_on.as_deref() != version => None,
            update => update.clone(),
        }
    }

    /// Keeps the newest release found; true when it changed.
    pub fn set_latest(&self, agent: Agent, latest: Option<String>) -> bool {
        let mut agents = self.agents.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let known = agents.entry(agent).or_default();
        let changed = known.latest != latest;
        known.latest = latest;
        changed
    }

    /// Marks the agent's update as running, unless one already is: false then.
    pub fn start(&self, agent: Agent) -> bool {
        let mut agents = self.agents.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let known = agents.entry(agent).or_default();
        if known.update == Some(AgentUpdate::Running) {
            return false;
        }
        known.update = Some(AgentUpdate::Running);
        true
    }

    /// Whether an agent's update runs, which a restart of the server waits for.
    pub fn any_running(&self) -> bool {
        self.read().values().any(|known| known.update == Some(AgentUpdate::Running))
    }

    /// Ends the update, which left the agent at `version`.
    pub fn finish(&self, agent: Agent, version: Option<String>, failed: Option<String>) {
        let mut agents = self.agents.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let known = agents.entry(agent).or_default();
        known.update = failed.map(|message| AgentUpdate::Failed { message });
        known.failed_on = version;
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, HashMap<Agent, Known>> {
        self.agents.read().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The installer each agent's makers publish, which `motile setup` runs too.
#[cfg(windows)]
pub fn install_command(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "irm https://claude.ai/install.ps1 | iex",
        Agent::Codex => "irm https://chatgpt.com/codex/install.ps1 | iex",
        Agent::Antigravity => "irm https://antigravity.google/cli/install.ps1 | iex",
        // For Git Bash: its makers publish none for PowerShell.
        Agent::OpenCode => "curl -fsSL https://opencode.ai/v2/install | bash",
    }
}

/// The installer each agent's makers publish, which `motile setup` runs too.
#[cfg(unix)]
pub fn install_command(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "curl -fsSL https://claude.ai/install.sh | bash",
        Agent::Codex => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        Agent::Antigravity => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        Agent::OpenCode => "curl -fsSL https://opencode.ai/v2/install | bash",
    }
}

/// How an agent's CLI was installed, which says what updates it and where its newest version is.
#[derive(Debug, PartialEq)]
enum Origin {
    /// Its makers' installer, whose CLI updates itself with `update`.
    Own,
    Npm {
        prefix: String,
    },
    Bun,
    Homebrew {
        name: String,
        cask: bool,
    },
}

/// The npm package of the agent; Antigravity has none.
fn package(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::Claude => Some("@anthropic-ai/claude-code"),
        Agent::Codex => Some("@openai/codex"),
        Agent::Antigravity => None,
        Agent::OpenCode => Some("@opencode/cli"),
    }
}

/// Tells the origin by where the CLI really is, past its links. None when nothing says.
fn origin(agent: Agent, real: &str) -> Option<Origin> {
    let real = &real.replace('\\', "/");
    if let Some(package) = package(agent) {
        if let Some((prefix, _)) = real.split_once(&format!("/lib/node_modules/{package}/")) {
            return Some(Origin::Npm { prefix: prefix.to_string() });
        }
        if real.contains(&format!("/.bun/install/global/node_modules/{package}/")) {
            return Some(Origin::Bun);
        }
    }
    for (folder, cask) in [("/Cellar/", false), ("/Caskroom/", true)] {
        if let Some((_, rest)) = real.split_once(folder) {
            let name = rest.split('/').next().unwrap_or_default().to_string();
            return Some(Origin::Homebrew { name, cask });
        }
    }
    let own = match agent {
        Agent::Claude => real.contains("/.local/share/claude/versions/"),
        Agent::Codex => real.contains("/.codex/packages/standalone/"),
        // Its makers only publish their installer, which puts the program itself in place.
        Agent::Antigravity => true,
        Agent::OpenCode => real.contains("/.opencode/bin/"),
    };
    own.then_some(Origin::Own)
}

/// What updates the CLI at `path`, or installs it when there is none; None when nothing says how
/// it was installed. `MOTILE_AGENT_LATEST` stands in for the releases, and its CLIs update
/// themselves.
pub fn update_command(agent: Agent, path: Option<&Path>, home: &str) -> Option<String> {
    let Some(path) = path else { return Some(install_command(agent).to_string()) };
    let real = crate::platform::canonicalize(path).ok()?.to_string_lossy().into_owned();
    let origin = match std::env::var_os("MOTILE_AGENT_LATEST") {
        Some(_) => Origin::Own,
        None => npm_shim(agent, path).or_else(|| origin(agent, &real))?,
    };
    if cfg!(windows) {
        return windows_update_command(agent, path, origin);
    }
    Some(match origin {
        Origin::Own => format!("{} {}", shell_word(&path.to_string_lossy(), home), updates_itself(agent)),
        Origin::Npm { prefix } => {
            format!("npm install -g --prefix {} {}@latest", shell_word(&prefix, home), package(agent)?)
        }
        Origin::Bun => format!("bun add -g {}@latest", package(agent)?),
        // `brew update` first: with HOMEBREW_NO_AUTO_UPDATE set, `upgrade` reads Homebrew's index
        // as it last fetched it, which can be older than the release `latest` found.
        Origin::Homebrew { name, cask: true } => format!("brew update --quiet && brew upgrade --cask {name}"),
        Origin::Homebrew { name, cask: false } => format!("brew update --quiet && brew upgrade {name}"),
    })
}

/// What has a CLI of its makers' installer update itself.
fn updates_itself(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude | Agent::Codex | Agent::Antigravity => "update",
        Agent::OpenCode => "upgrade",
    }
}

/// An npm install on Windows, told by the package beside the `.cmd` npm puts on `PATH`, which
/// doesn't lead to it as a link does elsewhere.
fn npm_shim(agent: Agent, path: &Path) -> Option<Origin> {
    let folder = path.parent()?;
    let installed = folder.join("node_modules").join(package(agent)?);
    let shim = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("cmd"));
    (shim && installed.is_dir()).then(|| Origin::Npm { prefix: folder.to_string_lossy().into_owned() })
}

/// What updates the CLI on Windows, as PowerShell reads it.
fn windows_update_command(agent: Agent, path: &Path, origin: Origin) -> Option<String> {
    Some(match origin {
        Origin::Own => format!("& {} {}", powershell_word(&path.to_string_lossy()), updates_itself(agent)),
        Origin::Npm { prefix } => {
            format!("npm install -g --prefix {} {}@latest", powershell_word(&prefix), package(agent)?)
        }
        Origin::Bun => format!("bun add -g {}@latest", package(agent)?),
        Origin::Homebrew { .. } => return None,
    })
}

/// A word as PowerShell reads it.
fn powershell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', "''"))
}

/// A path as a shell reads it: `~` for the home folder, quoted when it has to be.
fn shell_word(path: &str, home: &str) -> String {
    let short = match path.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    };
    let plain = short.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~+@".contains(c));
    if plain {
        return short;
    }
    match short.strip_prefix("~/") {
        Some(rest) => format!("~/'{}'", rest.replace('\'', r"'\''")),
        None => format!("'{}'", short.replace('\'', r"'\''")),
    }
}

/// The agent's newest release, from where its installer looks: Homebrew's for one installed with
/// Homebrew, which lags behind the makers'.
pub async fn latest(agent: Agent, path: Option<&Path>) -> anyhow::Result<String> {
    if let Some(file) = std::env::var_os("MOTILE_AGENT_LATEST") {
        let versions: HashMap<String, String> = serde_json::from_slice(&tokio::fs::read(file).await?)?;
        return versions.get(&agent_key(agent)).cloned().ok_or_else(|| anyhow::anyhow!("no stand-in version"));
    }
    motile_protocol::tls::install();
    let client = reqwest::Client::builder().timeout(ASK_TIMEOUT).user_agent("Motile").build()?;
    let real =
        path.and_then(|path| crate::platform::canonicalize(path).ok()).map(|real| real.to_string_lossy().into_owned());
    let homebrew = real.and_then(|real| origin(agent, &real)).and_then(|origin| match origin {
        Origin::Homebrew { name, cask } => Some((name, cask)),
        _ => None,
    });
    if let Some((name, cask)) = homebrew {
        let kind = if cask { "cask" } else { "formula" };
        let json: serde_json::Value =
            client.get(format!("https://formulae.brew.sh/api/{kind}/{name}.json")).send().await?.json().await?;
        let version = if cask { &json["version"] } else { &json["versions"]["stable"] };
        return version.as_str().map(version_number).ok_or_else(|| anyhow::anyhow!("Homebrew didn't say"));
    }
    let version = match agent {
        Agent::Claude => {
            client
                .get("https://downloads.claude.ai/claude-code-releases/latest")
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?
        }
        Agent::Codex | Agent::OpenCode => {
            let package = package(agent).unwrap_or_default();
            let url = format!("https://registry.npmjs.org/{package}/latest");
            let json: serde_json::Value = client.get(url).send().await?.json().await?;
            json["version"].as_str().unwrap_or_default().to_string()
        }
        Agent::Antigravity => {
            let url = format!(
                "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{}.json",
                antigravity_platform()
            );
            let json: serde_json::Value = client.get(url).send().await?.json().await?;
            json["version"].as_str().unwrap_or_default().to_string()
        }
    };
    let version = version_number(version.trim());
    anyhow::ensure!(version.starts_with(|c: char| c.is_ascii_digit()), "no version in the answer");
    Ok(version)
}

fn agent_key(agent: Agent) -> String {
    serde_json::to_value(agent).ok().and_then(|value| value.as_str().map(str::to_string)).unwrap_or_default()
}

/// What Antigravity's installer calls this kind of machine.
fn antigravity_platform() -> String {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
    format!("{os}_{arch}")
}

/// "2.1.346" of "2.1.346" and of "2.1.346_1", as Homebrew writes a revision.
fn version_number(text: &str) -> String {
    text.split(['_', ',', ' ']).next().unwrap_or(text).to_string()
}

/// Whether `version` comes before `latest`, by its numbers: "0.177.3" before "0.178.0".
pub fn is_older(version: &str, latest: &str) -> bool {
    let numbers =
        |text: &str| -> Vec<u64> { text.split(['.', '-', '+']).map_while(|part| part.parse().ok()).collect() };
    numbers(version) < numbers(latest)
}

#[cfg(unix)]
fn installer_shell(command: &str) -> Command {
    let mut shell = crate::platform::command("/bin/sh");
    shell.args(["-c", &format!("{command} 2>&1")]);
    shell
}

/// PowerShell, which the other agents' Windows installers are written for, with what it prints in UTF-8.
#[cfg(windows)]
fn installer_shell(command: &str) -> Command {
    if command == install_command(Agent::OpenCode) {
        return bash_installer(&format!("({command}) 2>&1"));
    }
    crate::platform::powershell_script(&format!("& {{ {command} }} *>&1"))
}

/// An installer for Git Bash, which every Windows server has Git for Windows for.
#[cfg(windows)]
pub fn bash_installer(script: &str) -> Command {
    let mut bash = crate::platform::command(crate::platform::git_bash().unwrap_or_else(|| "bash".into()));
    bash.args(["-lc", script]);
    bash
}

/// Runs `command` with the login shell's variables. The error says why, with the end of what it
/// printed.
pub async fn run(command: &str, variables: &HashMap<String, String>) -> Result<(), String> {
    let mut child = installer_shell(command)
        .env_clear()
        .envs(variables)
        .env("CODEX_NON_INTERACTIVE", "1")
        .env("CI", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("It couldn't start: {error}."))?;
    let mut stdout = child.stdout.take().expect("piped");
    let ran = tokio::time::timeout(RUN_TIMEOUT, async {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output).await;
        (child.wait().await, output)
    })
    .await;
    let Ok((status, output)) = ran else {
        return Err("It took longer than 15 minutes, so it was stopped.".to_string());
    };
    match status {
        Ok(status) if status.success() => return Ok(()),
        Ok(_) => {}
        Err(error) => return Err(format!("It couldn't finish: {error}.")),
    }
    let output = String::from_utf8_lossy(&output);
    let output = output.trim();
    let start = output.char_indices().rev().nth(OUTPUT_KEPT).map_or(0, |(index, _)| index);
    match output.is_empty() {
        true => Err("It failed without saying why.".to_string()),
        false => Err(output[start..].to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_of_installing_has_its_update() {
        let cases = [
            (Agent::Claude, "/Users/ada/.local/share/claude/versions/2.1.346", Some(Origin::Own)),
            (Agent::Codex, "/Users/ada/.codex/packages/standalone/releases/0.177.3/bin/codex", Some(Origin::Own)),
            (
                Agent::Codex,
                "/opt/homebrew/lib/node_modules/@openai/codex/bin/codex.js",
                Some(Origin::Npm { prefix: "/opt/homebrew".to_string() }),
            ),
            (
                Agent::Claude,
                "/Users/ada/.bun/install/global/node_modules/@anthropic-ai/claude-code/cli.js",
                Some(Origin::Bun),
            ),
            (
                Agent::Codex,
                "/opt/homebrew/Cellar/codex/0.177.3/bin/codex",
                Some(Origin::Homebrew { name: "codex".to_string(), cask: false }),
            ),
            (
                Agent::Claude,
                "/opt/homebrew/Caskroom/claude-code/2.1.346/claude",
                Some(Origin::Homebrew { name: "claude-code".to_string(), cask: true }),
            ),
            (Agent::Antigravity, "/Users/ada/.local/bin/agy", Some(Origin::Own)),
            (Agent::Claude, "/usr/local/bin/claude", None),
            (Agent::OpenCode, "/Users/ada/.opencode/bin/opencode", Some(Origin::Own)),
            (
                Agent::OpenCode,
                "/opt/homebrew/Cellar/opencode/2.6.6/bin/opencode",
                Some(Origin::Homebrew { name: "opencode".to_string(), cask: false }),
            ),
        ];
        for (agent, real, expected) in cases {
            assert_eq!(origin(agent, real), expected, "{real}");
        }
    }

    #[test]
    fn a_path_is_written_as_a_shell_reads_it() {
        assert_eq!(shell_word("/Users/ada/.local/bin/claude", "/Users/ada"), "~/.local/bin/claude");
        assert_eq!(shell_word("/opt/homebrew", "/Users/ada"), "/opt/homebrew");
        assert_eq!(shell_word("/Users/ada/My Tools/codex", "/Users/ada"), "~/'My Tools/codex'");
        assert_eq!(shell_word("/Users/adam/bin/codex", "/Users/ada"), "/Users/adam/bin/codex");
    }

    #[test]
    fn an_agent_that_isnt_installed_is_installed_with_its_makers_installer() {
        assert_eq!(update_command(Agent::Codex, None, "/Users/ada").as_deref(), Some(install_command(Agent::Codex)));
    }

    #[test]
    fn a_failed_update_stands_until_the_agent_changes() {
        let updates = Updates::default();
        assert!(updates.start(Agent::Codex));
        assert!(!updates.start(Agent::Codex));
        assert_eq!(updates.update(Agent::Codex, Some("0.176.0")), Some(AgentUpdate::Running));
        updates.finish(Agent::Codex, Some("0.176.0".into()), Some("It failed: EACCES".into()));
        let failed = Some(AgentUpdate::Failed { message: "It failed: EACCES".into() });
        assert_eq!(updates.update(Agent::Codex, Some("0.176.0")), failed);
        assert_eq!(updates.update(Agent::Codex, Some("0.177.3")), None);
        assert_eq!(updates.update(Agent::Codex, None), None);
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_older("0.176.0", "0.177.3"));
        assert!(is_older("2.1.99", "2.1.346"));
        assert!(!is_older("2.1.346", "2.1.346"));
        assert!(!is_older("1.5.30", "1.5.29"));
        assert_eq!(version_number("0.177.3_1"), "0.177.3");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_command_says_the_end_of_what_it_printed() {
        let variables = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
        assert_eq!(run("true", &variables).await, Ok(()));
        let failed = run("echo 'npm ERR! EACCES' && exit 1", &variables).await.unwrap_err();
        assert_eq!(failed, "npm ERR! EACCES");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_failed_command_says_the_end_of_what_it_printed() {
        let variables: HashMap<String, String> = std::env::vars().collect();
        assert_eq!(run("exit 0", &variables).await, Ok(()));
        let failed = run("Write-Output 'npm ERR! EACCES'; exit 1", &variables).await.unwrap_err();
        assert_eq!(failed, "npm ERR! EACCES");
    }
}
