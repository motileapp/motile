//! Starting processes. Every process the server starts goes through here, so that none starts while
//! an update in place hands the server's files to the new program: a process started then would
//! keep files that are only the new program's.
#![allow(clippy::disallowed_methods)]

use std::io;
use std::process::{ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static STARTING: AtomicUsize = AtomicUsize::new(0);
static CLOSED: AtomicBool = AtomicBool::new(false);

/// A process being started, until it has.
struct Starting;

impl Starting {
    fn new() -> io::Result<Self> {
        STARTING.fetch_add(1, Ordering::SeqCst);
        if CLOSED.load(Ordering::SeqCst) {
            STARTING.fetch_sub(1, Ordering::SeqCst);
            return Err(io::Error::other("Your server is restarting into its update. Try again in a moment."));
        }
        Ok(Self)
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Refuses every process from now on, and waits until none is being started. `false` when one
/// still is after `within`, and processes are let start again.
pub async fn close(within: Duration) -> bool {
    CLOSED.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + within;
    while STARTING.load(Ordering::SeqCst) > 0 {
        if Instant::now() >= deadline {
            reopen();
            return false;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    true
}

pub fn reopen() {
    CLOSED.store(false, Ordering::SeqCst);
}

pub trait Start {
    fn start(&mut self) -> io::Result<std::process::Child>;
    fn run(&mut self) -> io::Result<Output>;
    fn run_status(&mut self) -> io::Result<ExitStatus>;
}

impl Start for std::process::Command {
    fn start(&mut self) -> io::Result<std::process::Child> {
        let _starting = Starting::new()?;
        self.spawn()
    }

    fn run(&mut self) -> io::Result<Output> {
        self.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Start::start(self)?.wait_with_output()
    }

    fn run_status(&mut self) -> io::Result<ExitStatus> {
        Start::start(self)?.wait()
    }
}

pub trait AsyncStart {
    fn start(&mut self) -> io::Result<tokio::process::Child>;
    fn run(&mut self) -> impl Future<Output = io::Result<Output>> + Send;
    fn run_status(&mut self) -> impl Future<Output = io::Result<ExitStatus>> + Send;
}

impl AsyncStart for tokio::process::Command {
    fn start(&mut self) -> io::Result<tokio::process::Child> {
        let _starting = Starting::new()?;
        self.spawn()
    }

    async fn run(&mut self) -> io::Result<Output> {
        self.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        AsyncStart::start(self)?.wait_with_output().await
    }

    async fn run_status(&mut self) -> io::Result<ExitStatus> {
        let mut child = AsyncStart::start(self)?;
        drop(child.stdin.take());
        child.wait().await
    }
}
