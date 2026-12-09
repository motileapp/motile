//! The handoff: everything the new program takes over from the previous one in its process, written
//! to a file only this process can reach, whose descriptor the new program is told in its
//! environment.

use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use super::fds;
use crate::gateway::HandedWay;
use crate::http::{Handed, keep_open};
use crate::hub::CarriedHub;
use crate::terminal::SessionSnapshot;

pub const FD_VARIABLE: &str = "MOTILE_HANDOFF_FD";
/// Set when the program that took over failed before it was released, and went back to the
/// previous one: to the version that failed.
pub const ROLLBACK_VARIABLE: &str = "MOTILE_HANDOFF_ROLLBACK";
/// The handoff this program writes.
pub const VERSION: u32 = 2;
/// The handoffs this program reads: version 1 handed over only the gateway's connections that were
/// between two requests.
pub const READS: std::ops::RangeInclusive<u32> = 1..=VERSION;

#[derive(Serialize, Deserialize)]
pub struct Handoff {
    pub version: u32,
    /// The version of the program that wrote it.
    pub from: String,
    /// A copy of the program that wrote it, which a takeover that fails goes back to.
    pub previous: PathBuf,
    /// Where the program the server runs as is installed, which the next update replaces.
    pub program: PathBuf,
    /// The lock on the data folder.
    pub lock: RawFd,
    pub hub: CarriedHub,
    pub terminals: Vec<(String, String, SessionSnapshot)>,
    pub mcp: Option<Handed>,
    pub gateway: Option<HandedWay>,
    /// The last alerts sent, for the clients that missed them.
    #[serde(default)]
    pub alerts: Vec<crate::alerts::Numbered>,
}

impl Handoff {
    /// The files that go to the new program.
    pub fn fds(&self) -> Vec<RawFd> {
        let mut fds = vec![self.lock];
        fds.extend(self.hub.fds());
        fds.extend(self.terminals.iter().map(|(_, _, snapshot)| snapshot.controller));
        fds.extend(self.mcp.iter().flat_map(keep_open));
        fds.extend(self.gateway.iter().flat_map(HandedWay::fds));
        fds
    }
}

/// Reads a handoff this program can take over from.
pub fn read(bytes: &[u8]) -> anyhow::Result<Handoff> {
    #[derive(Deserialize)]
    struct Versioned {
        version: u32,
    }
    let versioned: Versioned = serde_json::from_slice(bytes).context("The handoff can't be read.")?;
    if !READS.contains(&versioned.version) {
        bail!("The handoff is version {}; this program reads versions {READS:?}.", versioned.version);
    }
    serde_json::from_slice(bytes).context("The handoff can't be read.")
}

/// What the environment said of a handoff as the process started, taken out of it so that no
/// process this one starts sees it.
pub struct Told {
    pub fd: Option<RawFd>,
    /// The version that failed to take over, when this program came back from it.
    pub rolled_back_from: Option<String>,
}

/// Takes the handoff's variables out of the environment. Called before any thread starts.
pub fn told() -> Told {
    let fd = std::env::var(FD_VARIABLE).ok().and_then(|fd| fd.parse().ok());
    let rolled_back_from = std::env::var(ROLLBACK_VARIABLE).ok().filter(|version| !version.is_empty());
    unsafe {
        std::env::remove_var(FD_VARIABLE);
        std::env::remove_var(ROLLBACK_VARIABLE);
    }
    Told { fd, rolled_back_from }
}

/// Reads the handoff at `fd`, keeping its file for a rollback.
pub fn take(fd: RawFd) -> anyhow::Result<(File, Handoff)> {
    let (file, bytes) = fds::read_handoff(fd).context("The handoff can't be read.")?;
    let handoff = read(&bytes)?;
    // Until they are taken up, no process this one starts may have them.
    for fd in handoff.fds() {
        fds::set_cloexec(fd, true)?;
    }
    Ok((file, handoff))
}

/// The way back to the program that wrote the handoff.
pub struct Back {
    previous: PathBuf,
    handoff: RawFd,
    keep: Vec<RawFd>,
    /// This program is the previous one, come back already.
    rolled_back_already: bool,
}

impl Back {
    pub fn to(handoff: &Handoff, file: &File, rolled_back_already: bool) -> Self {
        let mut keep = handoff.fds();
        keep.push(file.as_raw_fd());
        Self { previous: handoff.previous.clone(), handoff: file.as_raw_fd(), keep, rolled_back_already }
    }

    /// Goes back to the program that wrote the handoff, which takes everything up again as it
    /// was: this one failed before it was released, so it changed nothing.
    pub fn go(&self, why: &anyhow::Error) -> ! {
        tracing::error!("couldn't take over from the previous program, going back to it: {why:#}");
        if self.rolled_back_already {
            tracing::error!("the previous program couldn't take over either");
            std::process::exit(1);
        }
        let variables = [
            (FD_VARIABLE.to_string(), self.handoff.to_string()),
            (ROLLBACK_VARIABLE.to_string(), env!("CARGO_PKG_VERSION").to_string()),
        ];
        let arguments: Vec<_> = std::env::args_os().skip(1).collect();
        let error = fds::exec(&self.previous, &arguments, &variables, &self.keep);
        tracing::error!("couldn't go back to the previous program: {error}");
        std::process::exit(1)
    }
}

/// Where the copy of the running program is kept, which a takeover that fails goes back to.
pub fn previous_program(data: &Path) -> PathBuf {
    data.join("motile.previous")
}
