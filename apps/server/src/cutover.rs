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
pub mod freeze;
pub mod handoff;
pub mod reaper;

use std::collections::{HashMap, HashSet};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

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

fn lock_busy() -> MutexGuard<'static, Option<Busy>> {
    BUSY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Work that can't be carried into the new program, which an update waits for.
pub struct Work(u64);

impl Drop for Work {
    fn drop(&mut self) {
        if let Some(busy) = lock_busy().as_mut() {
            busy.kinds.remove(&self.0);
        }
    }
}

/// Starts work of `kind` that can't be carried, once an update that holds new work lets it.
pub async fn work(kind: &'static str) -> Work {
    let mut phase = PHASE.subscribe();
    loop {
        let _ = phase.wait_for(|phase| *phase == Phase::Open).await;
        let work = work_now(kind);
        // The update may have stopped waiting for work meanwhile, without seeing this one.
        if self::phase() == Phase::Open {
            return work;
        }
    }
}

/// Starts work of `kind` that the user waits for in a client: at once, unless the server is frozen
/// for its update, when it waits until the new program serves.
pub async fn work_unless_frozen(kind: &'static str) -> Work {
    let work = work_now(kind);
    // A freeze that began meanwhile may not have seen this one.
    if phase() != Phase::Frozen {
        return work;
    }
    drop(work);
    self::work(kind).await
}

/// Starts work of `kind` that can't be carried at once, which an update waits for while it can:
/// what a client streams, or what is on its way to the user.
pub fn work_now(kind: &'static str) -> Work {
    let mut busy = lock_busy();
    let busy = busy.get_or_insert_with(Busy::default);
    busy.next += 1;
    busy.kinds.insert(busy.next, kind);
    Work(busy.next)
}

/// The kinds of work that run, which the update shows it waits for.
pub fn working() -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> =
        lock_busy().as_ref().map(|busy| busy.kinds.values().copied().collect()).unwrap_or_default();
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
            return Admitted;
        }
        ADMITTED.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How many requests that change something are being done.
pub fn admitted() -> usize {
    ADMITTED.load(Ordering::SeqCst)
}

static LOCK: OnceLock<OwnedFd> = OnceLock::new();

/// Keeps the lock on the data folder for as long as the process runs, and hands it over with it.
pub fn keep_lock(lock: OwnedFd) {
    let _ = LOCK.set(lock);
}

fn lock() -> Option<RawFd> {
    LOCK.get().map(AsRawFd::as_raw_fd)
}

/// The setting that names the version that failed to take over, which isn't handed over to again.
pub const FAILED_TO_TAKE_OVER: &str = "failed_to_take_over";

static DATA: OnceLock<PathBuf> = OnceLock::new();
static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Where the program the server runs as is installed, which an update replaces: the one the
/// program before this one in the process ran as, after an update in place or one that went back.
pub fn set_program(program: PathBuf) {
    let _ = PROGRAM.set(program);
}

pub fn program() -> std::io::Result<PathBuf> {
    match PROGRAM.get() {
        Some(program) => Ok(program.clone()),
        None => std::env::current_exe(),
    }
}

/// Puts this program back where it is installed, once the update failed to take over from it, so
/// that the service starts this one again and the update is installed anew.
pub async fn restore_program() -> anyhow::Result<()> {
    let Some(data) = data() else { return Ok(()) };
    crate::update::replace(&program()?, &handoff::previous_program(data)).await
}

/// Whether the clients find the server again after an update, at whatever address it listens.
static FOUND_AGAIN: AtomicBool = AtomicBool::new(true);

pub fn set_found_again(found: bool) {
    FOUND_AGAIN.store(found, Ordering::SeqCst);
}

pub fn found_again() -> bool {
    FOUND_AGAIN.load(Ordering::SeqCst)
}

/// Where the server keeps its data, which the handoff and the copy of the program go in.
pub fn set_data(folder: &Path) {
    let _ = DATA.set(folder.to_path_buf());
}

pub fn data() -> Option<&'static Path> {
    DATA.get().map(PathBuf::as_path)
}

/// Copies the program that runs before an update replaces it, for a takeover that fails to go
/// back to.
pub fn keep_previous_program() {
    let Some(data) = data() else { return };
    let previous = handoff::previous_program(data);
    let staged = previous.with_extension("new");
    // The program as it runs, even once its file was replaced.
    let running = if cfg!(target_os = "linux") { Ok(PathBuf::from("/proc/self/exe")) } else { std::env::current_exe() };
    let copied =
        running.and_then(|running| std::fs::copy(running, &staged)).and_then(|_| std::fs::rename(&staged, &previous));
    if let Err(error) = copied {
        let _ = std::fs::remove_file(&staged);
        tracing::warn!("couldn't keep a copy of the program, so the update won't take over in place: {error}");
        let _ = std::fs::remove_file(&previous);
    }
}

/// Starts the new program in this process's place with what the handoff keeps open. Should that
/// fail, starts this program again from its copy, which takes everything up as it was.
pub fn hand_over(prepared: freeze::Prepared) -> ! {
    let freeze::Prepared { file, held: _held, keep, program, version } = prepared;
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let told = (handoff::FD_VARIABLE.to_string(), file.as_raw_fd().to_string());
    let error = fds::exec(&program, &arguments, std::slice::from_ref(&told), &keep);
    tracing::error!("couldn't start the new program in place: {error}");
    if let Some(data) = data() {
        let variables = [told, (handoff::ROLLBACK_VARIABLE.to_string(), version.to_string())];
        let error = fds::exec(&handoff::previous_program(data), &arguments, &variables, &keep);
        tracing::error!("couldn't start this program again either: {error}");
    }
    std::process::exit(1)
}

/// What every agent is started with in its environment: a marker of its own, recorded with its
/// process group, by which a server that starts after this one crashed finds it.
pub const RUN_VARIABLE: &str = "MOTILE_RUN";
/// How long the agents a crashed server left get to stop before they are killed.
const ORPHANS_STOP_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Stops the agents a server before this one left running when it ended without handing them
/// over, and what they started, so that none works beside the turn that continues it. Only a
/// process that has a recorded marker in its environment is touched.
pub async fn stop_orphans(store: &crate::store::Store) -> anyhow::Result<()> {
    let runs = store.runs()?;
    let markers: HashSet<String> = runs.iter().map(|run| run.id.clone()).collect();
    if !markers.is_empty() {
        let left = fds::started_with(RUN_VARIABLE, &markers);
        for (pid, _) in &left {
            tracing::info!(pid, "stopping an agent's process the server before this one left running");
            unsafe { libc::kill(*pid, libc::SIGTERM) };
        }
        if !left.is_empty() {
            tokio::time::sleep(ORPHANS_STOP_WITHIN).await;
            for (pid, _) in fds::started_with(RUN_VARIABLE, &markers) {
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
    for run in runs {
        store.forget_run(&run.id)?;
    }
    Ok(())
}
