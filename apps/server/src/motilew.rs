//! The server with no console, for the scheduled task that starts it at logon on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    motile_server::cli::main(true)
}

#[cfg(not(windows))]
fn main() {}
