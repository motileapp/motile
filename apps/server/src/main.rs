use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use motile_protocol::DEFAULT_AUTH_URL;
use motile_protocol::auth_client::AuthClient;
use motile_protocol::identity::is_public_key;
use motile_server::access::{Access, AccountSource};
use motile_server::agents::environment::Environment;
use motile_server::alerts::Alerts;
use motile_server::backup::Backup;
use motile_server::config::DataDir;
use motile_server::hub::{Hub, LIMITS_CHECK, PULL_REQUEST_FRESH, PULL_REQUEST_WATCH, SNOOZE_CHECK};
use motile_server::links::Links;
use motile_server::serve::{BindOptions, Clients, Server, bind, close_endpoint};
use motile_server::store::Store;
use motile_server::{pricing, service, setup, update};

/// How long a server that stops waits for the alerts it held back to be pushed.
const FLUSH_ALERTS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs coding agents on this machine for the Motile clients.
#[derive(Parser)]
#[command(name = "motile", version)]
struct Cli {
    /// Where the device key, the account and the threads are kept.
    #[arg(long, global = true, env = "MOTILE_DATA_DIR")]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Subcommand)]
enum CliCommand {
    /// Checks for agents, links this machine to your account and starts the service.
    Setup {
        /// The code from the install command the client shows. Not needed once linked.
        token: Option<String>,
        #[arg(long, env = "MOTILE_AUTH_URL", default_value = DEFAULT_AUTH_URL)]
        auth_url: String,
        /// How the server appears in the clients. Without it, the server is named as its machine is,
        /// and renamed with it.
        #[arg(long)]
        name: Option<String>,
        /// Ask nothing.
        #[arg(long, short = 'y')]
        yes: bool,
        /// Link the machine but don't install the service.
        #[arg(long)]
        no_service: bool,
    },
    /// Serves the account's clients until stopped. The service runs this.
    Run {
        /// Also accept this device key, account or not.
        #[arg(long = "allow-key")]
        allow_keys: Vec<String>,
        /// Skip relays and address lookup; clients must be given this machine's address.
        #[arg(long)]
        local: bool,
        #[arg(long)]
        port: Option<u16>,
    },
    /// Shows this server's key, account, agents and service.
    Status,
    /// Follows the service's log.
    Logs,
    /// Stops and removes the service.
    Uninstall,
    /// Prints the macOS permissions the server's program has, which are the server's when it runs
    /// this.
    #[command(hide = true)]
    ComputerUsePermissions {
        /// Has macOS prompt for this permission first, when it lacks it.
        #[arg(long)]
        ask: Option<String>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_ansi(std::io::stdout().is_terminal())
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,iroh=warn".into()),
        )
        .init();

    let cli = Cli::parse();
    if !matches!(cli.command, CliCommand::Run { .. }) {
        // Piped into `head`, a command should end quietly rather than panic on the closed pipe.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    match cli.command {
        CliCommand::Setup { token, auth_url, name, yes, no_service } => {
            let options = setup::Options { token, auth_url, name, assume_defaults: yes, skip_service: no_service };
            setup::setup(&DataDir::new(cli.data_dir)?, options).await
        }
        CliCommand::Run { allow_keys, local, port } => {
            let options = BindOptions { local_only: local, port, ..BindOptions::default() };
            run(&DataDir::for_server(cli.data_dir)?, allow_keys, options).await
        }
        CliCommand::Status => status(&DataDir::new(cli.data_dir)?).await,
        CliCommand::Logs => service::logs(),
        CliCommand::Uninstall => service::uninstall(),
        CliCommand::ComputerUsePermissions { ask } => {
            #[cfg(target_os = "macos")]
            motile_server::computer_use::macos::print(
                ask.as_deref().and_then(motile_protocol::wire::PrivacyPane::named),
            );
            let _ = ask;
            Ok(())
        }
    }
}

async fn run(data_dir: &DataDir, allow_keys: Vec<String>, options: BindOptions) -> anyhow::Result<()> {
    if let Some(key) = allow_keys.iter().find(|key| !is_public_key(key)) {
        bail!("{key} isn't a device key.");
    }
    if service::move_to_user_unit(data_dir.path()) {
        // Stopping this unit ends the process; if it is still here, the handover failed.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        tracing::warn!("the machine's motile.service wasn't stopped, so this server stays on it");
    }
    if service::refresh_agent_plist(data_dir.path()) {
        // Reloading the agent ends this process; if it is still here, the handover failed.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        tracing::warn!("the launch agent wasn't reloaded, so this server stays on it");
    }
    let key = data_dir.device_key()?;
    let account = match data_dir.account() {
        Some(account) => Some(AccountSource {
            auth_url: account.auth_url,
            key: data_dir.device_key()?,
            cache: data_dir.account_keys(),
            name: account.name,
        }),
        None => None,
    };
    if account.is_none() && allow_keys.is_empty() {
        tracing::warn!("this server isn't linked to an account, so no client may connect; run `motile setup <code>`");
    }
    let access = Access::new(allow_keys, account);
    access.keep_fresh();
    let initial_relay = access.relay();
    let preferred_port = (options.port.is_none() && !options.local_only).then(|| data_dir.port()).flatten();
    let bind_options = BindOptions {
        preferred_port,
        relay: (!options.local_only).then(|| initial_relay.clone()).flatten(),
        ..options
    };
    let database = data_dir.database();
    let (endpoint, environment, store) = tokio::join!(
        bind(&key, &bind_options),
        Environment::resolve(),
        tokio::task::spawn_blocking(move || -> anyhow::Result<Store> {
            let store = Store::open(&database).context("The thread database can't be opened.")?;
            if let Err(error) = store.label_actors() {
                tracing::error!("couldn't label who took the actions from before: {error:#}");
            }
            Ok(store)
        }),
    );
    let endpoint = endpoint?;
    let store = store??;
    if bind_options.port.is_none()
        && !bind_options.local_only
        && let Some(port) = endpoint.bound_sockets().iter().find(|addr| addr.is_ipv4()).map(|addr| addr.port())
    {
        data_dir.save_port(port);
    }
    if !bind_options.local_only {
        motile_protocol::relay::keep_following_from(endpoint.clone(), access.watch_relay(), initial_relay);
    }
    for agent in environment.agents() {
        match agent.version {
            Some(version) => tracing::info!("{:?}: {version}", agent.agent),
            None => tracing::warn!("{:?} isn't installed", agent.agent),
        }
    }
    let hub = Hub::new(
        store,
        data_dir.media(),
        data_dir.attachments(),
        data_dir.worktrees(),
        data_dir.no_project(),
        data_dir.computer_use(),
        environment,
    )?;
    if let Err(error) = hub.serve_mcp().await {
        tracing::warn!("the agents can't read threads: {error:#}");
    }
    hub.keep_computer_use_running();
    hub.keep_screen_checked();
    hub.keep_dialogs_watched(motile_server::screen::stand_in());
    hub.keep_agents_found();
    hub.keep_agents_current();
    hub.keep_skills_watched();
    hub.keep_memory_watched();
    hub.refresh_models_soon();
    hub.keep_files_swept();
    hub.keep_earlier_attachments();
    motile_server::activity::backfill_soon(&hub);
    hub.keep_parents_told();
    hub.keep_pull_requests_current(PULL_REQUEST_FRESH);
    hub.clean_up_merged_worktrees();
    hub.watch_pull_requests(PULL_REQUEST_WATCH);
    hub.pull_default_branches();
    hub.keep_limits_continued(LIMITS_CHECK);
    hub.keep_snoozes_woken(SNOOZE_CHECK);
    hub.keep_routines_running();
    hub.keep_auto_updated();
    hub.keep_limits_current();
    hub.keep_prices_current(std::env::var("MOTILE_PRICES_URL").unwrap_or_else(|_| pricing::LIST_URL.to_string()));
    if let Err(error) = hub.serve_gateway(endpoint.clone(), access.watch_gateway(), data_dir.gateway_accounts()).await {
        tracing::warn!("the agents can't reach your gateway: {error:#}");
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), key = key.public(), "serving");
    if bind_options.local_only {
        tracing::info!("local only, at {:?}", endpoint.bound_sockets());
    }

    let backup = Backup::new(hub.clone(), access.clone(), key.public(), data_dir.media());
    backup.start();
    let alerts = Alerts::start(hub.clone(), access.clone(), key.public()).await;
    let voice = motile_server::voice::Voice::new(data_dir.voice());
    let clients = Clients::default();
    let server = Server {
        hub: hub.clone(),
        access: access.clone(),
        alerts: alerts.clone(),
        attachments: data_dir.attachments(),
        backup,
        voice,
        clients: clients.clone(),
    };
    // Once the clients can connect, so the agents a restart cut off and other servers' dial_now
    // don't race ahead of the accept loop.
    hub.serve_links(Links::new(key.public(), endpoint.clone(), access));
    hub.continue_interrupted();
    tokio::select! {
        _ = server.run(endpoint.clone()) => {}
        _ = tokio::signal::ctrl_c() => {
            hub.close(false).await;
            clients.close_all(false);
            flush_alerts(&alerts).await;
        }
        _ = terminated() => {
            hub.close(false).await;
            clients.close_all(false);
            flush_alerts(&alerts).await;
        }
        program = update::restart_requested() => {
            // Hanging up with RESTARTING_CLOSE tells live clients to dial again at once while the
            // new server starts.
            clients.close_all(true);
            flush_alerts(&alerts).await;
            close_endpoint(&endpoint).await;
            update::restart(&program)
        }
    }
    close_endpoint(&endpoint).await;
    Ok(())
}

/// Pushes the alerts held back to see whether the user is active, which a restart would lose.
async fn flush_alerts(alerts: &Alerts) {
    if tokio::time::timeout(FLUSH_ALERTS_WITHIN, alerts.flush()).await.is_err() {
        tracing::warn!("the alerts held back weren't all pushed before stopping");
    }
}

async fn terminated() {
    let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) else {
        return std::future::pending().await;
    };
    signal.recv().await;
}

async fn status(data_dir: &DataDir) -> anyhow::Result<()> {
    let device_key = data_dir.device_key()?;
    println!("Key:       {}", device_key.public());
    match data_dir.account() {
        Some(account) => {
            println!("Account:   {} at {}", account.email, account.auth_url);
            // The client can remove this server; only the auth server knows.
            match AuthClient::new(&account.auth_url).me(&device_key).await {
                Ok(me) if me.user.is_some() => {}
                Ok(_) => println!("           It no longer lists this server. Link it again from a client."),
                Err(error) => println!("           Couldn't check with it: {error:#}"),
            }
        }
        None => println!("Account:   not linked"),
    }
    for agent in Environment::resolve().await.agents() {
        let version = agent.version.unwrap_or_else(|| "not installed".to_string());
        println!("{:<10} {version}", format!("{:?}:", agent.agent));
    }
    println!("Service:   {}", service::state());
    println!("Data:      {}", data_dir.path().display());
    Ok(())
}
