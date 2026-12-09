//! Getting the server ready to hand over: a quiet moment, the loopback listeners closed out, then
//! everything frozen and written to the handoff. Given up at any step, everything goes on.

use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use motile_protocol::wire::ServerUpdate;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use super::handoff::{self, Handoff};
use super::{Phase, admitted, fds, set_phase};
use crate::hub::{Held, Hub};
use crate::spawn::AsyncStart;

/// From then on, new work that can't be carried waits for the update.
const HOLD_AFTER: Duration = Duration::from_secs(5 * 60);
/// The update gives up waiting for a moment when nothing that can't be carried runs.
const GIVE_UP_AFTER: Duration = Duration::from_secs(10 * 60);
/// What started as the listeners closed out, such as the alert for a turn that just ended.
const SETTLES_WITHIN: Duration = Duration::from_secs(10);
/// The agents' requests to the gateway that were read before it closed and can't be carried: to a
/// gateway that doesn't resume, or not yet sent whole.
const GATEWAY_DRAINS_WITHIN: Duration = Duration::from_secs(120);
/// How long the agents' answers from the gateway may stand still before the gateway keeps them going.
const CARRIED_WITHIN: Duration = Duration::from_secs(10);
const TOOLS_DRAIN_WITHIN: Duration = Duration::from_secs(10);
/// How long the agents, the clients and the terminals stand still before the new program starts.
const FREEZES_WITHIN: Duration = Duration::from_secs(2);
const CHECKED_WITHIN: Duration = Duration::from_secs(10);
const SPAWNS_END_WITHIN: Duration = Duration::from_secs(1);
/// The files the new program may still open beyond those it takes over, before it serves.
const FILES_HEADROOM: u64 = 256;
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// The handoff written, and the files to keep open for the new program.
pub struct Prepared {
    pub file: File,
    /// Nothing changes the threads from the moment they were carried.
    pub held: Held,
    pub keep: Vec<RawFd>,
    pub program: PathBuf,
    /// The new program's version, as it said when it read the handoff.
    pub version: String,
}

/// The user asked to restart at once while the update waited for a moment to hand over in.
#[derive(Debug)]
pub struct RestartNow;

impl std::fmt::Display for RestartNow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("The server was asked to restart now.")
    }
}

impl std::error::Error for RestartNow {}

/// Waits for a moment the server can be handed over in, and freezes it there. Asked to restart
/// `now` meanwhile, it gives up with `RestartNow`.
pub async fn prepare(hub: &Arc<Hub>, program: &Path, data: &Path, now: &Notify) -> anyhow::Result<Prepared> {
    quiet(hub, now).await?;
    let prepared = freeze(hub, program, data).await;
    if prepared.is_err() {
        give_up(hub).await;
    }
    prepared
}

/// Waits until no work that can't be carried runs, holding new work after a while.
async fn quiet(hub: &Hub, now: &Notify) -> anyhow::Result<()> {
    let started = Instant::now();
    loop {
        let Some(busy) = hub.busy_with().await else { return Ok(()) };
        if started.elapsed() >= GIVE_UP_AFTER {
            set_phase(Phase::Open);
            bail!("The server was busy with {busy} for too long.");
        }
        // Only work that holding back ends is held back.
        let holds = started.elapsed() >= HOLD_AFTER && hub.blocked_besides_work().await.is_none();
        set_phase(if holds { Phase::Holding } else { Phase::Open });
        tokio::select! {
            () = tokio::time::sleep(LOOK_EVERY * 2) => {}
            () = now.notified() => {
                set_phase(Phase::Open);
                return Err(RestartNow.into());
            }
        }
    }
}

async fn freeze(hub: &Arc<Hub>, program: &Path, data: &Path) -> anyhow::Result<Prepared> {
    set_phase(Phase::ClosingOut);
    let (tools, gateway) = hub.listeners();
    if let Some(gateway) = &gateway {
        gateway.fence();
        let fenced = Instant::now();
        while gateway.uncarriable() > 0 {
            if fenced.elapsed() >= GATEWAY_DRAINS_WITHIN {
                bail!("The agents' requests to the gateway that can't be carried didn't end in time.");
            }
            // One still starting holds the others back, so it is given less time.
            if gateway.uncarriable() > gateway.lasting() && fenced.elapsed() >= SETTLES_WITHIN {
                bail!("An agent's request to the gateway didn't start in time.");
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }
    if let Some(tools) = &tools {
        tools.fence();
        until(Instant::now() + TOOLS_DRAIN_WITHIN, || tools.in_flight() == 0)
            .await
            .context("The agents' calls of the motile tools didn't end in time.")?;
    }
    let settled = Instant::now() + SETTLES_WITHIN;
    while let Some(busy) = hub.busy_with().await {
        if Instant::now() >= settled {
            bail!("The server became busy with {busy}.");
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    // The answers under way stop here, until the new program takes them up.
    if let Some(gateway) = &gateway
        && !gateway.carry(tokio::time::Instant::now() + CARRIED_WITHIN).await
    {
        bail!("The gateway didn't keep the agents' answers going in time.");
    }

    set_phase(Phase::Frozen);
    hub.set_update(Some(ServerUpdate::Restarting));
    let deadline = Instant::now() + FREEZES_WITHIN;
    until(deadline, || admitted() == 0).await.context("A client's request didn't end in time.")?;
    if !hub.park(left(deadline)).await {
        bail!("The agents didn't stop between two lines in time.");
    }
    hub.settle(left(deadline)).await?;
    tokio::time::timeout(left(deadline), hub.park_terminals()).await.context("The terminals didn't stop in time.")?;
    // The alerts read the threads, which are held still from here.
    tokio::time::timeout(left(deadline), crate::alerts::catch_up())
        .await
        .context("The alerts didn't catch up in time.")?;
    until(deadline, || super::working().is_empty())
        .await
        .with_context(|| format!("The server became busy with {}.", super::working().join(", ")))?;
    let (carried, held) =
        tokio::time::timeout(left(deadline), hub.carry()).await.context("The threads weren't free in time.")??;
    let working = super::working();
    if !working.is_empty() {
        bail!("The server became busy with {}.", working.join(", "));
    }
    let terminals = hub.terminal_snapshots();
    let mcp = match &tools {
        Some(tools) => Some(seal(|| tools.seal(), deadline).await?),
        None => None,
    };
    let gateway = match &gateway {
        Some(gateway) => Some(seal(|| gateway.seal(), deadline).await?),
        None => None,
    };
    let handoff = Handoff {
        version: handoff::VERSION,
        from: env!("CARGO_PKG_VERSION").to_string(),
        previous: handoff::previous_program(data),
        program: program.to_path_buf(),
        lock: super::lock().context("The data folder isn't locked.")?,
        hub: carried,
        terminals,
        mcp,
        gateway,
        alerts: crate::alerts::kept(),
    };
    if !handoff.previous.is_file() {
        bail!("There is no copy of this program to go back to.");
    }
    let bytes = serde_json::to_vec(&handoff)?;
    let version = check(program, data, &bytes).await?;
    let file = fds::write_handoff(data, &bytes)?;
    let mut keep = handoff.fds();
    keep.push(file.as_raw_fd());
    if fds::open_files_left() < FILES_HEADROOM {
        bail!("The server has too many files open to hand them over.");
    }
    if !crate::spawn::close(SPAWNS_END_WITHIN).await {
        bail!("A process was still being started.");
    }
    Ok(Prepared { file, held, keep, program: program.to_path_buf(), version })
}

/// Lets everything go on as before.
pub async fn give_up(hub: &Arc<Hub>) {
    crate::spawn::reopen();
    let (tools, gateway) = hub.listeners();
    if let Some(tools) = tools {
        tools.reopen();
    }
    if let Some(gateway) = gateway {
        gateway.reopen();
    }
    hub.unpark_terminals();
    hub.resume_drivers();
    set_phase(Phase::Open);
    hub.after_freeze().await;
}

fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

async fn until(deadline: Instant, done: impl Fn() -> bool) -> anyhow::Result<()> {
    while !done() {
        if Instant::now() >= deadline {
            bail!("Timed out.");
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    Ok(())
}

/// The listener's socket and connections, once every connection has detached.
async fn seal<T>(seal: impl Fn() -> Option<T>, deadline: Instant) -> anyhow::Result<T> {
    loop {
        if let Some(handed) = seal() {
            return Ok(handed);
        }
        if Instant::now() >= deadline {
            bail!("The agents' connections didn't detach in time.");
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Whether `program` takes over from this one: it reads the handoff this one writes and needs no
/// migration that has to be run offline. Answers with its version.
pub async fn takes_over(program: &Path, data: &Path) -> anyhow::Result<String> {
    check(program, data, &[]).await
}

/// Has `program` read the handoff, as it will when it starts in this process's place.
async fn check(program: &Path, data: &Path, handoff: &[u8]) -> anyhow::Result<String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--data-dir")
        .arg(data)
        .args(["handoff-check", "--reads", &handoff::VERSION.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.start().context("The new program couldn't be started.")?;
    let mut stdin = child.stdin.take().context("The new program has no input.")?;
    let bytes = handoff.to_vec();
    let writing = tokio::spawn(async move {
        let _ = stdin.write_all(&bytes).await;
    });
    let output = tokio::time::timeout(CHECKED_WITHIN, child.wait_with_output())
        .await
        .context("The new program took too long to read the handoff.")??;
    let _ = writing.await;
    if !output.status.success() {
        bail!("The new program can't take over: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let said = String::from_utf8_lossy(&output.stdout);
    Ok(said.lines().last().unwrap_or_default().trim().to_string())
}
