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
use motile_server::cutover::{self, fds, handoff};
use motile_server::hub::{Folders, Hub, LIMITS_CHECK, PULL_REQUEST_FRESH, PULL_REQUEST_WATCH, SNOOZE_CHECK};
use motile_server::links::Links;
use motile_server::serve::{BindOptions, Server, bind};
use motile_server::store::Store;
use motile_server::update::Restart;
use motile_server::{pricing, service, setup, update};

/// How long hanging up may take before the server goes to its new program anyway.
const ENDPOINT_CLOSES_WITHIN: std::time::Duration = std::time::Duration::from_millis(500);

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
    /// Prints the macOS permissions computer use needs, which are the server's when it runs this.
    #[command(hide = true)]
    ComputerUsePermissions,
    /// Says whether this program can take over from a running server with the handoff it writes,
    /// read from the input when there is one, and prints its version.
    #[command(hide = true)]
    HandoffCheck {
        /// The version of the handoff the running server writes.
        #[arg(long)]
        reads: u32,
    },
}

fn main() -> anyhow::Result<()> {
    // Before any thread starts, so that nothing this process starts is told of the handoff.
    let told = handoff::told();
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(start(told))
}

async fn start(told: handoff::Told) -> anyhow::Result<()> {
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
            run(&DataDir::new(cli.data_dir)?, allow_keys, BindOptions { local_only: local, port }, told).await
        }
        CliCommand::HandoffCheck { reads } => handoff_check(&DataDir::new(cli.data_dir)?, reads),
        CliCommand::Status => status(&DataDir::new(cli.data_dir)?).await,
        CliCommand::Logs => service::logs(),
        CliCommand::Uninstall => service::uninstall(),
        CliCommand::ComputerUsePermissions => {
            #[cfg(target_os = "macos")]
            motile_server::computer_use::macos::print();
            Ok(())
        }
    }
}

async fn run(
    data_dir: &DataDir,
    allow_keys: Vec<String>,
    options: BindOptions,
    told: handoff::Told,
) -> anyhow::Result<()> {
    if let Some(key) = allow_keys.iter().find(|key| !is_public_key(key)) {
        bail!("{key} isn't a device key.");
    }
    let taken = told.fd.map(handoff::take).transpose()?;
    let rolled_back = told.rolled_back_from.is_some();
    // What the program before this one in the process started, as an update starts this one.
    let strays = match &taken {
        Some((_, handoff)) => strays(handoff),
        None => fds::children(),
    };
    if taken.is_none() && service::move_to_user_unit(data_dir.path()) {
        // Stopping this unit ends the process; if it is still here, the handover failed.
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        tracing::warn!("the machine's motile.service wasn't stopped, so this server stays on it");
    }
    let lock = fds::lock_data_dir(data_dir.path(), taken.as_ref().map(|(_, handoff)| handoff.lock))?;
    cutover::keep_lock(lock);
    cutover::set_data(data_dir.path());
    // Reachable only where it is bound, on a port of the system's choosing, it would move.
    cutover::set_found_again(!options.local_only || options.port.is_some());
    fds::raise_open_files();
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

    let environment = Environment::resolve().await;
    for agent in environment.agents() {
        match agent.version {
            Some(version) => tracing::info!("{:?}: {version}", agent.agent),
            None => tracing::warn!("{:?} isn't installed", agent.agent),
        }
    }
    let folders = Folders {
        media_folder: data_dir.media(),
        attachments_folder: data_dir.attachments(),
        worktrees_folder: data_dir.worktrees(),
        no_project_folder: data_dir.no_project(),
        computer_use_folder: data_dir.computer_use(),
    };
    cutover::set_program(match &taken {
        Some((_, handoff)) => handoff.program.clone(),
        None => std::env::current_exe()?,
    });
    // Before the takeover commits, so that a server that can't listen goes back to the previous program.
    let bound = bind(&key, &options).await;
    let (hub, handed) = match taken {
        Some((file, handoff)) => {
            let hub = take_over(data_dir, folders, environment, &file, handoff, rolled_back, &bound).await;
            (hub.0, Some(hub.1))
        }
        None => {
            let store = Store::open(&data_dir.database()).context("The thread database can't be opened.")?;
            if let Err(error) = cutover::stop_orphans(&store).await {
                tracing::error!("couldn't stop the agents the server before this one left: {error:#}");
            }
            if let Err(error) = store.label_actors() {
                tracing::error!("couldn't label who took the actions from before: {error:#}");
            }
            let hub = Hub::new(
                store,
                folders.media_folder,
                folders.attachments_folder,
                folders.worktrees_folder,
                folders.no_project_folder,
                folders.computer_use_folder,
                environment,
            )?;
            (hub, None)
        }
    };
    let endpoint = bound?;
    cutover::reaper::collect(strays);
    cutover::reaper::start();
    if let Some(version) = &told.rolled_back_from
        && let Err(error) = hub.store().set_setting(cutover::FAILED_TO_TAKE_OVER, Some(version))
    {
        tracing::error!("couldn't note that the update failed to take over: {error:#}");
    }
    if told.rolled_back_from.is_some()
        && let Err(error) = cutover::restore_program().await
    {
        tracing::warn!("couldn't put this program back where it is installed: {error:#}");
    }
    // A request a server that stopped was running is done, and how it ended isn't known. One the
    // previous program in this process ran has ended.
    if let Err(error) = hub.store().prune_requests(motile_protocol::now(), handed.is_none()) {
        tracing::error!("couldn't forget the requests of long ago: {error:#}");
    }
    let (mcp, gateway, terminals, kept_alerts) = match handed {
        Some(Handed { mcp, gateway, terminals, alerts }) => (mcp, gateway, Some(terminals), alerts),
        None => (None, None, None, Vec::new()),
    };
    // Before the listeners reopen, so that an approval a request held over the update asks for alerts.
    let alerts = Alerts::start(hub.clone(), access.clone(), key.public(), kept_alerts).await;
    if terminals.is_none() && hub.models().is_empty() {
        hub.refresh_models().await;
    }
    if !options.local_only {
        motile_protocol::relay::keep_following(endpoint.clone(), access.watch_relay());
    }
    hub.serve_links(Links::new(key.public(), endpoint.clone(), access.clone()));
    if let Err(error) =
        hub.serve_gateway(endpoint.clone(), access.watch_gateway(), data_dir.gateway_accounts(), gateway).await
    {
        tracing::warn!("the agents can't reach your gateway: {error:#}");
    }
    // Once the gateway is there, so that an agent started through the tools runs on its accounts.
    if let Err(error) = hub.serve_mcp(mcp).await {
        tracing::warn!("the agents can't read threads: {error:#}");
    }
    // The agents the previous program handed over go on as soon as they can be served.
    if let Some(terminals) = terminals {
        hub.adopt_terminals(terminals).await;
        hub.release().await;
    }
    hub.keep_computer_use_running();
    hub.keep_screen_checked();
    hub.keep_dialogs_watched(motile_server::screen::stand_in());
    hub.keep_agents_found();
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
    hub.keep_auto_updated();
    hub.keep_limits_current();
    hub.keep_prices_current(std::env::var("MOTILE_PRICES_URL").unwrap_or_else(|_| pricing::LIST_URL.to_string()));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), key = key.public(), "serving");
    if options.local_only {
        tracing::info!("local only, at {:?}", endpoint.bound_sockets());
    }

    let backup = Backup::new(hub.clone(), access.clone(), key.public(), data_dir.media());
    backup.start();
    let voice = motile_server::voice::Voice::new(data_dir.voice());
    let taken_over = told.fd.is_some();
    let server = Server { hub: hub.clone(), access, alerts, attachments: data_dir.attachments(), backup, voice };
    // Once the clients can connect, so the agents a restart cut off don't hold up the server.
    if !taken_over {
        hub.continue_interrupted();
    }
    tokio::select! {
        _ = server.run(endpoint.clone()) => {}
        _ = tokio::signal::ctrl_c() => stop(&hub).await,
        _ = terminated() => stop(&hub).await,
        restart = update::restart_requested() => {
            // Hanging up first tells the clients to dial again, which the new server answers.
            let _ = tokio::time::timeout(ENDPOINT_CLOSES_WITHIN, endpoint.close()).await;
            match restart {
                Restart::Program(program) => update::restart(&program),
                Restart::HandOver(prepared) => cutover::hand_over(prepared),
            }
        }
    }
    endpoint.close().await;
    Ok(())
}

/// What the previous program handed over besides the hub, which is taken up once this one serves.
struct Handed {
    mcp: Option<motile_server::http::Handed>,
    gateway: Option<motile_server::gateway::HandedWay>,
    terminals: Vec<(String, String, motile_server::terminal::SessionSnapshot)>,
    alerts: Vec<motile_server::alerts::Numbered>,
}

/// Takes over from the previous program in this process: its database, its threads and its
/// agents. Until the migrations are committed nothing is read from what it handed over, so a
/// failure goes back to it, and it takes everything up as it was.
async fn take_over(
    data_dir: &DataDir,
    folders: Folders,
    environment: Environment,
    file: &std::fs::File,
    handoff: handoff::Handoff,
    rolled_back: bool,
    bound: &anyhow::Result<iroh::Endpoint>,
) -> (std::sync::Arc<Hub>, Handed) {
    let agents = Hub::carried_pids(&handoff.hub).len();
    tracing::info!(from = handoff.from, agents, "taking over from the previous program");
    let back = handoff::Back::to(&handoff, file, rolled_back);
    if let Err(error) = bound {
        back.go(error);
    }
    let handoff::Handoff {
        version: _,
        from: _,
        previous: _,
        program: _,
        lock: _,
        hub: carried,
        terminals,
        mcp,
        gateway,
        alerts,
    } = handoff;
    let store = match Store::open_taking_over(&data_dir.database()) {
        Ok(store) => store,
        Err(error) => back.go(&error),
    };
    let hub = match Hub::taking_over(store, folders, environment, &carried) {
        Ok(hub) => hub,
        Err(error) => back.go(&error),
    };
    let adopted = hub.adopt(carried).await.and_then(|_| fails_for_tests(rolled_back));
    if let Err(error) = adopted.and_then(|_| hub.store().commit_migrations()) {
        hub.store().roll_back_migrations();
        back.go(&error);
    }
    (hub, Handed { mcp, gateway, terminals, alerts })
}

/// `MOTILE_TAKE_OVER_FAILS` has a takeover fail as late as it can, for the tests of going back.
fn fails_for_tests(rolled_back: bool) -> anyhow::Result<()> {
    if !rolled_back && std::env::var_os("MOTILE_TAKE_OVER_FAILS").is_some() {
        bail!("MOTILE_TAKE_OVER_FAILS is set.");
    }
    Ok(())
}

/// The children of this process that nothing the previous program handed over waits for, whose
/// ends are only collected.
fn strays(handoff: &handoff::Handoff) -> Vec<i32> {
    let mut carried = Hub::carried_pids(&handoff.hub);
    carried.extend(handoff.terminals.iter().map(|(_, _, snapshot)| snapshot.shell));
    fds::children().into_iter().filter(|pid| !carried.contains(pid)).collect()
}

/// Answers the running server, which asks before it hands itself over to this program.
fn handoff_check(data_dir: &DataDir, reads: u32) -> anyhow::Result<()> {
    use std::io::Read;
    if !handoff::READS.contains(&reads) {
        bail!("This program reads versions {:?} of the handoff, not {reads}.", handoff::READS);
    }
    if Store::offline_pending(&data_dir.database())? {
        bail!("This program's database changes have to be made while the server is stopped.");
    }
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    if !bytes.is_empty() {
        handoff::read(&bytes)?;
    }
    println!("{}", env!("CARGO_PKG_VERSION"));
    Ok(())
}

/// Stops the agents and ends. Frozen for an update, the threads are held for the new program, and
/// the server ends at once: the next start goes on with them, as after a crash.
async fn stop(hub: &std::sync::Arc<Hub>) {
    if cutover::frozen() {
        std::process::exit(0);
    }
    hub.close(false).await;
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
