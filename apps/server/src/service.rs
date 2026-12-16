//! Keeps the server running across reboots and crashes: a systemd unit of the user's own on Linux
//! (the machine's for root), a launchd agent in the user's desktop session on a Mac, a scheduled
//! task in the user's desktop session on Windows.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Claude Code refuses full access as root unless it is told the machine is a sandbox.
pub const SANDBOX_VARIABLE: &str = "IS_SANDBOX";

/// Runs child work slightly below the server so builds and agents yield to keepalives under load.
pub fn lower_child_priority(command: &mut tokio::process::Command) {
    crate::platform::lower_child_priority(command);
}

pub fn is_mac() -> bool {
    cfg!(target_os = "macos")
}

/// What installing the service tells the person running setup, in its prompts' style.
mod say {
    pub fn info(message: impl std::fmt::Display) {
        let _ = cliclack::log::info(message);
    }

    pub fn success(message: impl std::fmt::Display) {
        let _ = cliclack::log::success(message);
    }

    pub fn warning(message: impl std::fmt::Display) {
        let _ = cliclack::log::warning(message);
    }
}
