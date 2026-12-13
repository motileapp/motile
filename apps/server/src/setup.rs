//! What the one-line installer runs after downloading the binary: makes sure there is an agent to
//! drive, links the server to the account behind the token, and installs it as a service.

use std::io::IsTerminal;
use std::process::{Command, Stdio};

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
    /// Don't ask anything; install nothing that wasn't asked for.
    pub assume_defaults: bool,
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
    ensure_agents(options.assume_defaults).await?;
    enroll(data_dir, options).await?;
    if options.skip_service {
        return Ok("Skipped the service. Start the server with: motile run");
    }
    if service::install(data_dir.path())? {
        return Ok("Motile is running on this machine. It shows up in your clients in a moment.");
    }
    Ok("Motile is set up.")
}

async fn ensure_agents(assume_defaults: bool) -> anyhow::Result<()> {
    let environment = Environment::resolve().await;
    let agents = environment.agents();
    let found: Vec<String> = agents
        .iter()
        .filter_map(|info| info.version.as_ref().map(|version| format!("{} {version}", agent_name(info.agent))))
        .collect();
    let missing: Vec<Agent> = agents.iter().filter(|info| info.version.is_none()).map(|info| info.agent).collect();
    if !found.is_empty() {
        cliclack::log::success(format!("Found {}.", found.join(", ")))?;
    }
    if missing.is_empty() {
        return Ok(());
    }
    if assume_defaults || !can_ask() {
        let commands: Vec<&str> = missing.iter().map(|agent| install_command(*agent)).collect();
        let message = format!("{}\n{}", "Install the agents you want, then sign in to them:", commands.join("\n"));
        if found.is_empty() {
            cliclack::log::warning(message)?;
        } else {
            cliclack::log::info(message)?;
        }
        return Ok(());
    }

    let keys = console::style("space toggles, enter installs").dim();
    let mut prompt = cliclack::multiselect(format!("What should we install? {keys}"))
        .required(false)
        .initial_values(missing.clone());
    for agent in &missing {
        prompt = prompt.item(*agent, agent_name(*agent), maker(*agent));
    }
    let chosen = match prompt.interact() {
        Ok(chosen) => chosen,
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            cliclack::outro_cancel("Cancelled. Run the install command again to set up Motile.")?;
            std::process::exit(130);
        }
        Err(error) => return Err(error.into()),
    };
    if chosen.is_empty() {
        let message = "No agent installed. Threads will fail until one is.";
        if found.is_empty() {
            cliclack::log::warning(message)?;
        } else {
            cliclack::log::remark("Kept the agents already here.")?;
        }
        return Ok(());
    }

    let mut installed = Vec::new();
    for agent in chosen {
        if install_agent(agent)? {
            installed.push(agent);
        }
    }
    if !installed.is_empty() {
        let commands: Vec<&str> = installed.iter().map(|agent| sign_in_command(*agent)).collect();
        cliclack::note("Sign in to each once", commands.join("\n"))?;
    }
    Ok(())
}

/// Installs the agent with its makers' installer behind a spinner, showing the installer's output
/// only when it fails. False when it failed, so the other agents still install.
fn install_agent(agent: Agent) -> anyhow::Result<bool> {
    let spinner = cliclack::spinner();
    spinner.start(format!("Installing {}…", agent_name(agent)));
    let output = Command::new("sh")
        .args(["-c", install_command(agent)])
        .env("CODEX_NON_INTERACTIVE", "1")
        .stdin(Stdio::null())
        .output()
        .context("sh isn't available.")?;
    if output.status.success() {
        spinner.stop(format!("Installed {}", agent_name(agent)));
        return Ok(true);
    }
    spinner.error(format!("{} couldn't be installed", agent_name(agent)));
    let log = [output.stdout, output.stderr].concat();
    let log = String::from_utf8_lossy(&log);
    let tail: Vec<&str> = log.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
    cliclack::log::error(format!("{}\nInstall it by hand with:\n{}", tail.join("\n"), install_command(agent)))?;
    Ok(false)
}

/// Whether a person can answer, even when stdin is the piped installer script.
fn can_ask() -> bool {
    std::io::stderr().is_terminal() && std::fs::File::open("/dev/tty").is_ok()
}

fn maker(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Anthropic",
        Agent::Codex => "OpenAI",
        Agent::Antigravity => "Google",
    }
}

fn sign_in_command(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex login",
        Agent::Antigravity => "agy acp --login",
    }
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

fn agent_name(agent: Agent) -> &'static str {
    crate::agent_accounts::agent_name(agent)
}
