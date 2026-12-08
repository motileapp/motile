//! The ends of the processes the previous program started, which are this one's children now but
//! not tokio's: each is waited for by its pid alone, never with `waitpid(-1)`, so that no exit of a
//! process tokio started is taken from it.

use std::collections::{HashMap, HashSet};
use std::io;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// How often the processes are looked at, besides when one ends.
const LOOK_EVERY: Duration = Duration::from_millis(500);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

impl Exit {
    pub fn of(status: ExitStatus) -> Self {
        use std::os::unix::process::ExitStatusExt;
        match status.code() {
            Some(code) => Self::Code(code),
            None => Self::Signal(status.signal().unwrap_or(0)),
        }
    }

    fn of_wait(status: libc::c_int) -> Self {
        if libc::WIFEXITED(status) {
            Self::Code(libc::WEXITSTATUS(status))
        } else {
            Self::Signal(libc::WTERMSIG(status))
        }
    }

    pub fn code(self) -> Option<i32> {
        match self {
            Self::Code(code) => Some(code),
            Self::Signal(_) => None,
        }
    }
}

#[derive(Default)]
struct Watched {
    exits: HashMap<i32, watch::Sender<Option<Exit>>>,
    /// Children no one waits for, found once after `exec`, whose ends are only collected.
    strays: HashSet<i32>,
}

static WATCHED: Mutex<Option<Watched>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);

fn watched() -> MutexGuard<'static, Option<Watched>> {
    WATCHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How the process `pid` ends.
pub fn exit_of(pid: i32) -> impl Future<Output = Exit> + Send + 'static {
    let mut ended = {
        let mut watched = watched();
        let watched = watched.get_or_insert_with(Watched::default);
        watched.exits.entry(pid).or_insert_with(|| watch::Sender::new(None)).subscribe()
    };
    async move {
        match ended.wait_for(Option::is_some).await {
            Ok(exit) => exit.unwrap_or(Exit::Signal(0)),
            Err(_) => Exit::Signal(0),
        }
    }
}

/// Collects the ends of `pids` too, which nothing waits for.
pub fn collect(pids: impl IntoIterator<Item = i32>) {
    let mut watched = watched();
    watched.get_or_insert_with(Watched::default).strays.extend(pids);
}

/// Starts waiting for the processes. Called once the new program has released them.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async {
        let mut ended = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::child()).ok();
        loop {
            look();
            match &mut ended {
                Some(ended) => {
                    let _ = tokio::time::timeout(LOOK_EVERY, ended.recv()).await;
                }
                None => tokio::time::sleep(LOOK_EVERY).await,
            }
        }
    });
}

fn look() {
    let mut watched = watched();
    let Some(watched) = watched.as_mut() else { return };
    watched.exits.retain(|pid, exit| {
        if exit.borrow().is_some() {
            return exit.receiver_count() > 0;
        }
        match wait(*pid) {
            Some(ended) => {
                exit.send_replace(Some(ended));
                exit.receiver_count() > 0
            }
            None => true,
        }
    });
    watched.strays.retain(|pid| wait(*pid).is_none());
}

/// The end of `pid` once it has ended.
fn wait(pid: i32) -> Option<Exit> {
    let mut status = 0;
    match unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } {
        0 => None,
        -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => None,
        -1 => Some(Exit::Signal(0)),
        _ => Some(Exit::of_wait(status)),
    }
}
