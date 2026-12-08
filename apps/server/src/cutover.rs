//! Updating the server in place: the new program takes over this process, with its agents, their
//! pipes, the terminals, the loopback listeners and their connections, and carries on where this
//! one stopped. Nothing waits for the agents to finish, and nothing they do is cut.
//!
//! The update first waits for a moment when no work that can't be carried runs (a git run, a
//! worktree being made, a sign-in), then closes the loopback listeners, then freezes: the agents'
//! drivers stop between two lines, what the threads hold is saved, and everything is written to a
//! handoff the new program reads as it starts in this process's place. Up to the moment it closes
//! the server's endpoint, the update can be given up and everything goes on as before.

pub mod fds;
pub mod reaper;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use tokio::sync::watch;

/// Where an update in place is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Open,
    /// New work that can't be carried waits at its start, for at most a few minutes.
    Holding,
    /// The loopback listeners are closed: the agents' calls that come wait for the new program.
    ClosingOut,
    /// Nothing changes hands: what the clients ask waits, the drivers are parked, the loops paused.
    Frozen,
}

static PHASE: LazyLock<watch::Sender<Phase>> = LazyLock::new(|| watch::Sender::new(Phase::Open));

pub fn phase() -> Phase {
    *PHASE.borrow()
}

pub(crate) fn set_phase(phase: Phase) {
    PHASE.send_replace(phase);
}

pub fn frozen() -> bool {
    phase() == Phase::Frozen
}

/// Waits while the server is frozen, as the loops that start work do.
pub async fn unfrozen() {
    let mut phase = PHASE.subscribe();
    let _ = phase.wait_for(|phase| *phase != Phase::Frozen).await;
}

/// Waits while the loopback listeners close out, as an agent's call that waits for something does:
/// it is answered early with what is known, so that it doesn't hold up the update.
pub async fn closing_out() {
    let mut phase = PHASE.subscribe();
    let _ = phase.wait_for(|phase| matches!(phase, Phase::ClosingOut | Phase::Frozen)).await;
}

#[derive(Default)]
struct Busy {
    next: u64,
    kinds: HashMap<u64, &'static str>,
}

static BUSY: Mutex<Option<Busy>> = Mutex::new(None);
static ADMITTED: AtomicUsize = AtomicUsize::new(0);
static ADMISSIONS: AtomicU64 = AtomicU64::new(0);

fn busy() -> MutexGuard<'static, Option<Busy>> {
    BUSY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Work that can't be carried into the new program, which an update waits for.
pub struct Work(u64);

impl Drop for Work {
    fn drop(&mut self) {
        if let Some(busy) = busy().as_mut() {
            busy.kinds.remove(&self.0);
        }
    }
}

/// Starts work of `kind` that can't be carried, once an update that holds new work lets it.
pub async fn work(kind: &'static str) -> Work {
    let mut phase = PHASE.subscribe();
    let _ = phase.wait_for(|phase| *phase == Phase::Open).await;
    work_now(kind)
}

/// Starts work of `kind` that can't be carried, whatever the update does: work that finishes what
/// was started, such as a sign-in's last step.
pub fn work_now(kind: &'static str) -> Work {
    let mut busy = busy();
    let busy = busy.get_or_insert_with(Busy::default);
    busy.next += 1;
    busy.kinds.insert(busy.next, kind);
    Work(busy.next)
}

/// The kinds of work that run, which the update shows it waits for.
pub fn working() -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = busy().as_ref().map(|busy| busy.kinds.values().copied().collect()).unwrap_or_default();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

/// What a client or a linked server asks that changes something, while it is being done.
pub struct Admitted;

impl Drop for Admitted {
    fn drop(&mut self) {
        ADMITTED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Lets a request that changes something in, once the server isn't frozen. One that comes while
/// it is waits: should the server go to its new program meanwhile, the connection ends and the
/// client sends it again there.
pub async fn admit() -> Admitted {
    loop {
        unfrozen().await;
        ADMITTED.fetch_add(1, Ordering::SeqCst);
        if !frozen() {
            ADMISSIONS.fetch_add(1, Ordering::SeqCst);
            return Admitted;
        }
        ADMITTED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How many requests that change something are being done.
pub fn admitted() -> usize {
    ADMITTED.load(Ordering::SeqCst)
}
