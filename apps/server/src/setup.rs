//! What the one-line installer runs after downloading the binary: installs what the server runs
//! that is missing (Git, the agents and GitHub's CLI), links the server to the account behind the
//! token, and installs it as a service.

use std::io::IsTerminal;
use std::process::Stdio;

use anyhow::{Context, bail};
use motile_protocol::auth_client::{AuthClient, DeviceDescription};
use motile_protocol::wire::Agent;

use crate::agents::environment::Environment;
use crate::agents::updates::install_command;
use crate::config::{Account, DataDir};
use crate::service;

pub struct Options {
    pub token: Option<String>,
    pub auth_url: String,
    pub name: Option<String>,
    /// Don't ask anything; install what is missing.
    pub assume_defaults: bool,
    /// Install nothing, as the dev apps and the demo, whose agents are stand-ins.
    pub install_nothing: bool,
    pub skip_service: bool,
}

pub async fn setup(data_dir: &DataDir, options: Options) -> anyhow::Result<()> {
    cliclack::intro(console::style(" Motile ").black().on_cyan())?;
    match set_up(data_dir, &options).await {
        Ok(outro) => cliclack::outro(outro)?,
        Err(error) => {
            cliclack::outro_cancel(format!("{error:#}"))?;
            std::process::exit(1);
        }
    }
    Ok(())
}

/// Sets up the server, returning what to say at the end.
async fn set_up(data_dir: &DataDir, options: &Options) -> anyhow::Result<&'static str> {
    ensure_tools(options).await?;
    #[cfg(windows)]
    if !options.assume_defaults && can_ask() {
        windows::set_up_codex_sandbox().await;
    }
    enroll(data_dir, options).await?;
    if options.skip_service {
        return Ok("Skipped the service. Start the server with: motile run");
    }
    if service::install(data_dir.path())? {
        return Ok("Motile is running on this machine. It shows up in your clients in a moment.");
    }
    Ok("Motile is set up.")
}

/// What a server runs besides itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Git,
    Agent(Agent),
    GitHub,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Git => "Git",
            Tool::Agent(agent) => crate::agent_accounts::agent_name(agent),
            Tool::GitHub => "GitHub CLI",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Tool::Git if cfg!(target_os = "macos") => "Apple's Command Line Tools",
            Tool::Git if cfg!(windows) => "Git for Windows",
            Tool::Git => "from the package manager",
            Tool::Agent(Agent::Claude) => "Anthropic",
            Tool::Agent(Agent::Codex) => "OpenAI",
            Tool::Agent(Agent::Antigravity) => "Google",
            Tool::Agent(Agent::OpenCode) => "any model, open source",
            Tool::GitHub => "for pull requests",
        }
    }

    fn sign_in(self) -> Option<&'static str> {
        match self {
            Tool::Git => None,
            Tool::Agent(Agent::Claude) => Some("claude"),
            Tool::Agent(Agent::Codex) => Some("codex login"),
            Tool::Agent(Agent::Antigravity) => Some("agy acp --login"),
            Tool::Agent(Agent::OpenCode) => Some("opencode auth login"),
            Tool::GitHub => Some("gh auth login"),
        }
    }
}

/// Finds what is missing of Git, the agents and GitHub's CLI, and installs it: all of it without
/// asking when no one can answer, and what the user keeps chosen otherwise.
async fn ensure_tools(options: &Options) -> anyhow::Result<()> {
    let environment = Environment::resolve().await;
    let agents = environment.agents();
    let found: Vec<String> = agents
        .iter()
        .filter_map(|info| info.version.as_ref().map(|version| format!("{} {version}", Tool::Agent(info.agent).name())))
        .collect();
    if !found.is_empty() {
        cliclack::log::success(format!("Found {}.", found.join(", ")))?;
    }
    let mut missing = Vec::new();
    if !has_git(&environment) {
        missing.push(Tool::Git);
    }
    missing.extend(agents.iter().filter(|info| info.version.is_none()).map(|info| Tool::Agent(info.agent)));
    if !crate::git::on_path("gh", &environment) {
        missing.push(Tool::GitHub);
    }
    if missing.is_empty() {
        return Ok(());
    }

    let chosen = if options.install_nothing {
        let names: Vec<&str> = missing.iter().map(|tool| tool.name()).collect();
        cliclack::log::remark(format!("Installed nothing. Missing: {}.", names.join(", ")))?;
        Vec::new()
    } else if options.assume_defaults || !can_ask() {
        missing
    } else {
        choose(&missing)?
    };

    let mut installed = Vec::new();
    for tool in chosen {
        if install(tool, &environment).await? {
            installed.push(tool);
        }
    }
    #[cfg(windows)]
    if !has_git(&environment.fresh()) {
        bail!("Motile needs Git for Windows. Install it with: {}, then run setup again.", by_hand(Tool::Git));
    }
    let sign_ins: Vec<&str> = installed.iter().filter_map(|tool| tool.sign_in()).collect();
    if !sign_ins.is_empty() {
        cliclack::note("Sign in to each once", sign_ins.join("\n"))?;
    }
    Ok(())
}

fn choose(missing: &[Tool]) -> anyhow::Result<Vec<Tool>> {
    let keys = console::style("space toggles, enter installs").dim();
    let mut prompt = cliclack::multiselect(format!("What should we install? {keys}"))
        .required(false)
        .initial_values(missing.to_vec());
    for tool in missing {
        prompt = prompt.item(*tool, tool.name(), tool.hint());
    }
    match prompt.interact() {
        Ok(chosen) => Ok(chosen),
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            cliclack::outro_cancel("Cancelled. Run the install command again to set up Motile.")?;
            std::process::exit(130);
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(target_os = "macos")]
fn has_git(environment: &Environment) -> bool {
    if command_line_tools() {
        return true;
    }
    let path = environment.variables.get("PATH").map(String::as_str).unwrap_or_default();
    let folders = std::env::split_paths(path).filter(|folder| folder != std::path::Path::new("/usr/bin"));
    crate::platform::find_executable("git", folders).is_some()
}

#[cfg(not(target_os = "macos"))]
fn has_git(environment: &Environment) -> bool {
    crate::git::on_path("git", environment)
}

/// Whether the Mac has Apple's Command Line Tools or Xcode, without which `/usr/bin/git` only
/// offers to install them.
#[cfg(target_os = "macos")]
fn command_line_tools() -> bool {
    std::process::Command::new("xcode-select").arg("-p").output().is_ok_and(|output| output.status.success())
}

/// GitHub's CLI from its latest release, into `~/.local/bin`, which needs no root.
#[cfg(unix)]
const INSTALL_GH: &str = r#"set -e
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) platform=macOS_arm64 archive=zip ;;
    Linux-x86_64) platform=linux_amd64 archive=tar.gz ;;
    Linux-aarch64 | Linux-arm64) platform=linux_arm64 archive=tar.gz ;;
    *) echo "GitHub publishes no CLI for $(uname -s) $(uname -m)." >&2; exit 1 ;;
esac
latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' https://github.com/cli/cli/releases/latest)
version=${latest##*/v}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "https://github.com/cli/cli/releases/download/v$version/gh_${version}_$platform.$archive" -o "$tmp/gh.$archive"
tar -xf "$tmp/gh.$archive" -C "$tmp"
mkdir -p "$HOME/.local/bin"
mv -f "$tmp/gh_${version}_$platform/bin/gh" "$HOME/.local/bin/gh""#;

/// GitHub's CLI from its latest release, into `~\.local\bin`, which goes on the user's `PATH`.
#[cfg(windows)]
const INSTALL_GH: &str = r#"$ErrorActionPreference = 'Stop'
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'amd64' }
$release = Invoke-RestMethod -UseBasicParsing https://api.github.com/repos/cli/cli/releases/latest
$asset = $release.assets | Where-Object { $_.name -like "*_windows_$arch.zip" } | Select-Object -First 1
$tmp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
    Invoke-WebRequest -UseBasicParsing $asset.browser_download_url -OutFile "$tmp\gh.zip"
    Expand-Archive "$tmp\gh.zip" "$tmp\gh"
    $bin = Join-Path $env:USERPROFILE '.local\bin'
    New-Item -ItemType Directory -Force $bin | Out-Null
    Copy-Item -Force "$tmp\gh\bin\gh.exe" $bin
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($path -split ';') -notcontains $bin) {
        [Environment]::SetEnvironmentVariable('Path', (($path, $bin) -ne '' -join ';'), 'User')
    }
} finally {
    Remove-Item -Recurse -Force $tmp
}"#;

/// Git from the machine's package manager, as root.
#[cfg(target_os = "linux")]
const INSTALL_GIT: &str = r#"if command -v apt-get >/dev/null; then apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq git
elif command -v dnf >/dev/null; then dnf install -y git
elif command -v yum >/dev/null; then yum install -y git
elif command -v pacman >/dev/null; then pacman -Sy --noconfirm git
elif command -v zypper >/dev/null; then zypper -n install git
elif command -v apk >/dev/null; then apk add git
else echo "There is no package manager to install Git with." >&2; exit 1
fi"#;

fn by_hand(tool: Tool) -> &'static str {
    match tool {
        Tool::Agent(agent) => install_command(agent),
        Tool::GitHub => "https://cli.github.com",
        Tool::Git if cfg!(target_os = "macos") => "xcode-select --install",
        Tool::Git if cfg!(windows) => "winget install --id Git.Git -e --source winget",
        Tool::Git => "your package manager",
    }
}

/// Installs the tool behind a spinner, showing the installer's output only when it fails. False
/// when it failed, so the others still install.
async fn install(tool: Tool, environment: &Environment) -> anyhow::Result<bool> {
    #[cfg(target_os = "macos")]
    if tool == Tool::Git {
        return install_command_line_tools().await;
    }
    #[cfg(target_os = "linux")]
    if tool == Tool::Git && !crate::platform::is_root() && !sudo_ready().await {
        cliclack::log::error(format!("Git couldn't be installed without sudo. Install it with {}.", by_hand(tool)))?;
        return Ok(false);
    }
    let mut command = installer(tool)?;
    let spinner = cliclack::spinner();
    spinner.start(format!("Installing {}…", tool.name()));
    let output = command
        .env("CODEX_NON_INTERACTIVE", "1")
        .stdin(Stdio::null())
        .output()
        .await
        .context("The installer couldn't be started.")?;
    if output.status.success() && is_there(tool, environment).await {
        spinner.stop(format!("Installed {}", tool.name()));
        return Ok(true);
    }
    spinner.error(format!("{} couldn't be installed", tool.name()));
    let log = [output.stdout, output.stderr].concat();
    let log = String::from_utf8_lossy(&log);
    let tail: Vec<&str> = log.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
    cliclack::log::error(format!("{}\nInstall it by hand with:\n{}", tail.join("\n"), by_hand(tool)))?;
    Ok(false)
}

/// Whether an agent's installer left its CLI where Motile looks for it. The shell an installer is
/// downloaded into succeeds when the download failed.
async fn is_there(tool: Tool, environment: &Environment) -> bool {
    let Tool::Agent(agent) = tool else { return true };
    let environment = environment.fresh();
    environment.refresh_agent(agent).await;
    environment.version(agent).is_some()
}

#[cfg(unix)]
fn installer(tool: Tool) -> anyhow::Result<tokio::process::Command> {
    let script = match tool {
        Tool::Agent(agent) => install_command(agent),
        Tool::GitHub => INSTALL_GH,
        #[cfg(target_os = "linux")]
        Tool::Git if !crate::platform::is_root() => {
            let mut command = crate::platform::command("sudo");
            command.args(["-n", "sh", "-c", INSTALL_GIT]);
            return Ok(command);
        }
        #[cfg(target_os = "linux")]
        Tool::Git => INSTALL_GIT,
        #[cfg(not(target_os = "linux"))]
        Tool::Git => unreachable!("the Mac's Git comes with its Command Line Tools"),
    };
    Ok(crate::platform::shell_script(script)?)
}

#[cfg(windows)]
fn installer(tool: Tool) -> anyhow::Result<tokio::process::Command> {
    Ok(match tool {
        Tool::Agent(Agent::OpenCode) => crate::agents::updates::bash_installer(install_command(Agent::OpenCode)),
        Tool::Agent(agent) => crate::platform::powershell_script(install_command(agent)),
        Tool::GitHub => crate::platform::powershell_script(INSTALL_GH),
        Tool::Git => {
            let mut command = crate::platform::command("winget");
            command.args(["install", "--id", "Git.Git", "-e", "--source", "winget"]);
            command.args(["--accept-package-agreements", "--accept-source-agreements", "--silent"]);
            command
        }
    })
}

/// Has sudo ask for the password once, before the spinner covers its prompt.
#[cfg(target_os = "linux")]
async fn sudo_ready() -> bool {
    if crate::platform::command("sudo").args(["-n", "true"]).status().await.is_ok_and(|status| status.success()) {
        return true;
    }
    if !can_ask() {
        return false;
    }
    let _ = cliclack::log::step("Installing Git needs sudo.");
    crate::platform::command("sudo").arg("-v").status().await.is_ok_and(|status| status.success())
}

/// How long the Command Line Tools may take to install once the user agrees to Apple's dialog.
#[cfg(target_os = "macos")]
const COMMAND_LINE_TOOLS_WITHIN: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Opens Apple's dialog that installs the Command Line Tools, Git among them, and waits until they
/// are installed.
#[cfg(target_os = "macos")]
async fn install_command_line_tools() -> anyhow::Result<bool> {
    let _ = crate::platform::command("xcode-select").arg("--install").output().await;
    let spinner = cliclack::spinner();
    spinner.start("Installing Git… Click Install in the dialog on this Mac's screen");
    let installed = tokio::time::timeout(COMMAND_LINE_TOOLS_WITHIN, async {
        while !command_line_tools() {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    })
    .await
    .is_ok();
    if installed {
        spinner.stop("Installed Git");
        return Ok(true);
    }
    spinner.error("Git isn't installed yet");
    cliclack::log::error(format!("Install it with {}, then run setup again.", by_hand(Tool::Git)))?;
    Ok(false)
}

/// Whether a person can answer, even when stdin is the piped installer script.
#[cfg(unix)]
fn can_ask() -> bool {
    std::io::stderr().is_terminal() && std::fs::File::open("/dev/tty").is_ok()
}

/// PowerShell's installer runs setup itself, in its console.
#[cfg(windows)]
fn can_ask() -> bool {
    std::io::stderr().is_terminal() && std::io::stdin().is_terminal()
}

async fn enroll(data_dir: &DataDir, options: &Options) -> anyhow::Result<()> {
    let Some(token) = &options.token else {
        return match data_dir.account() {
            Some(account) => {
                cliclack::log::success(format!("Already linked to {}.", account.email))?;
                Ok(())
            }
            None => bail!("This server isn't linked to an account yet. Copy the install command from a Motile client."),
        };
    };
    let key = data_dir.device_key()?;
    let auth = AuthClient::new(&options.auth_url);
    let name = options.name.clone().unwrap_or_else(Environment::hostname);
    let device = DeviceDescription { name: &name, platform: std::env::consts::OS };
    let enrolled = auth.enroll(&key, token, &device).await?;
    let account =
        Account { auth_url: auth.base_url().to_string(), email: enrolled.email.clone(), name: options.name.clone() };
    data_dir.save_account(&account)?;
    cliclack::log::success(format!("Linked this machine to {} as \"{name}\".", enrolled.email))?;
    Ok(())
}

#[cfg(windows)]
mod windows {
    //! Codex's sandbox, which a Windows server sets up once.

    use std::process::Stdio;
    use std::time::Duration;

    use anyhow::{Context, bail};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use crate::agents::environment::Environment;
    use motile_protocol::wire::Agent;

    /// How long Codex may take to set up its sandbox, which can wait on the user's answer to Windows.
    const SANDBOX_WITHIN: Duration = Duration::from_secs(300);

    /// Has Codex set up its sandbox for the usual account while the user is here to answer Windows:
    /// first without administrator rights, and with them only if the user agrees.
    pub async fn set_up_codex_sandbox() {
        let environment = Environment::resolve().await;
        let Some(codex) = environment.executable(Agent::Codex) else { return };
        match sandbox_setup(&codex, &environment, "unelevated").await {
            Ok(()) => {
                let _ = cliclack::log::success("Codex's sandbox is set up.");
                return;
            }
            Err(error) => tracing::info!("codex's sandbox without administrator rights: {error:#}"),
        }
        let mut ask = cliclack::confirm(
            "Codex's sandbox needs administrator rights to set up once. Set it up now? Windows will ask.",
        )
        .initial_value(true);
        if !ask.interact().unwrap_or(false) {
            let _ = cliclack::log::warning(
                "Codex runs only with full access until its sandbox is set up. Run motile setup again to set it up.",
            );
            return;
        }
        match sandbox_setup(&codex, &environment, "elevated").await {
            Ok(()) => {
                let _ = cliclack::log::success("Codex's sandbox is set up.");
            }
            Err(error) => {
                let _ = cliclack::log::warning(format!("Codex's sandbox couldn't be set up: {error:#}"));
            }
        }
    }

    /// Asks Codex's app server to set up its Windows sandbox in `mode`, and waits until it says how
    /// that went.
    async fn sandbox_setup(codex: &std::path::Path, environment: &Environment, mode: &str) -> anyhow::Result<()> {
        let mut child = crate::platform::command(codex)
            .arg("app-server")
            .env_clear()
            .envs(&environment.variables)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Codex couldn't be started.")?;
        let mut input = child.stdin.take().context("Codex took no input.")?;
        let mut lines = BufReader::new(child.stdout.take().context("Codex said nothing.")?).lines();
        let requests = [
            json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "motile", "version": env!("CARGO_PKG_VERSION")}}}),
            json!({"method": "initialized"}),
            json!({"id": 2, "method": "windowsSandbox/setupStart", "params": {"mode": mode}}),
        ];
        for request in requests {
            input.write_all(format!("{request}\n").as_bytes()).await?;
        }
        let answered = tokio::time::timeout(SANDBOX_WITHIN, async {
            while let Some(line) = lines.next_line().await? {
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                if message["id"] == 2 && message.get("error").is_some() {
                    bail!("{}", message["error"]["message"].as_str().unwrap_or("Codex refused."));
                }
                if message["method"] == "windowsSandbox/setupCompleted" {
                    let params = &message["params"];
                    return match params["success"].as_bool() {
                        Some(true) => Ok(()),
                        _ => bail!("{}", params["error"].as_str().unwrap_or("Codex couldn't set it up.")),
                    };
                }
            }
            bail!("Codex stopped before it said.")
        })
        .await;
        let _ = child.kill().await;
        answered.unwrap_or_else(|_| bail!("Codex took too long."))
    }
}
