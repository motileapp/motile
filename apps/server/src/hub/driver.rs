//! An agent's process as its thread drives it: its output read a line at a time into events, the
//! lines the thread writes to it, and its end. A driver stops between two lines when the server
//! updates in place, and tells what it holds, which the new program goes on from: the process stays,
//! and so do its pipes.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use motile_protocol::wire::Agent;
use serde::{Deserialize, Serialize};
use tokio::net::unix::pipe;
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot};

use super::{Hub, MCP_ASK_EVERY, MCP_WAIT, compact_images};
use crate::agents::{Parser, claude};
use crate::cutover::reaper::{self, Exit};

/// How much of the agent's output is read at a time.
const CHUNK: usize = 64 * 1024;
/// How much of the end of what the agent writes to its error output is kept.
const STDERR_KEPT: usize = 64 * 1024;

pub(super) type Exiting = Pin<Box<dyn Future<Output = Exit> + Send>>;

/// The agent's process: its pipes, and its end.
pub(super) struct Process {
    pub pid: u32,
    /// What the process was started with in its environment, under which it is recorded.
    marker: String,
    stdin: Option<pipe::Sender>,
    stdout: Option<pipe::Receiver>,
    stderr: Option<pipe::Receiver>,
    exit: Exiting,
}

impl Process {
    pub fn started(mut child: Child, marker: String) -> io::Result<Self> {
        let pid = child.id().unwrap_or_default();
        let stdin = child.stdin.take().map(|stdin| sender(stdin.into_owned_fd()?)).transpose()?;
        let stdout = child.stdout.take().map(|stdout| receiver(stdout.into_owned_fd()?)).transpose()?;
        let stderr = child.stderr.take().map(|stderr| receiver(stderr.into_owned_fd()?)).transpose()?;
        let exit = Box::pin(async move {
            match child.wait().await {
                Ok(status) => Exit::of(status),
                Err(_) => Exit::Signal(0),
            }
        });
        Ok(Self { pid, marker, stdin, stdout, stderr, exit })
    }

    /// The process the previous program started, with the pipes it handed over. Should taking them
    /// up fail, they are left open as they were, for the program a failed takeover goes back to.
    pub fn adopted(carried: &Carried) -> io::Result<Self> {
        let spares = Spares::of(carried.fds())?;
        let adopted = Self::take_up(carried);
        if adopted.is_err() {
            spares.put_back();
        }
        adopted
    }

    fn take_up(carried: &Carried) -> io::Result<Self> {
        let owned = |fd: Option<RawFd>| fd.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        let stdin = owned(carried.stdin).map(sender).transpose()?;
        let stdout = owned(carried.stdout).map(receiver).transpose()?;
        let stderr = owned(carried.stderr).map(receiver).transpose()?;
        let exit: Exiting = match carried.state.exited {
            Some(exit) => Box::pin(std::future::ready(exit)),
            None => Box::pin(reaper::exit_of(carried.pid as i32)),
        };
        Ok(Self { pid: carried.pid, marker: carried.marker.clone(), stdin, stdout, stderr, exit })
    }
}

/// Copies of the files handed over, which put them back at their numbers if taking them up fails.
struct Spares(Vec<(RawFd, OwnedFd)>);

impl Spares {
    fn of(fds: impl Iterator<Item = RawFd>) -> io::Result<Self> {
        let mut spares = Vec::new();
        for fd in fds {
            let spare = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
            if spare < 0 {
                return Err(io::Error::last_os_error());
            }
            spares.push((fd, unsafe { OwnedFd::from_raw_fd(spare) }));
        }
        Ok(Self(spares))
    }

    fn put_back(self) {
        for (fd, spare) in &self.0 {
            unsafe { libc::dup2(spare.as_raw_fd(), *fd) };
            let _ = crate::cutover::fds::set_cloexec(*fd, true);
        }
    }
}

fn sender(fd: OwnedFd) -> io::Result<pipe::Sender> {
    crate::cutover::fds::set_nonblocking(fd.as_raw_fd())?;
    pipe::Sender::from_owned_fd_unchecked(fd)
}

fn receiver(fd: OwnedFd) -> io::Result<pipe::Receiver> {
    crate::cutover::fds::set_nonblocking(fd.as_raw_fd())?;
    pipe::Receiver::from_owned_fd_unchecked(fd)
}

/// Whether the lines to the process wait for its MCP servers to connect, as a new Claude Code's
/// first prompt does.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub(super) enum McpWait {
    Ready,
    /// Asking every `MCP_ASK_EVERY` for at most `left_ms` more.
    Waiting {
        left_ms: u64,
    },
}

/// What a driver holds besides its process.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub(super) struct State {
    /// The lines to write, the first `written` bytes into the first.
    pending: VecDeque<Vec<u8>>,
    written: usize,
    /// What is left to write of the line that asks for the MCP servers' status.
    asking: Vec<u8>,
    /// The thread lets go of the process: its stdin closes once what waits is written.
    lines_closed: bool,
    /// The line the process is writing.
    partial: Vec<u8>,
    stderr: Vec<u8>,
    mcp: Option<McpWait>,
    /// How long ago the process started, for how long its MCP servers are waited for.
    started_ago_ms: u64,
    stdout_eof: bool,
    stderr_eof: bool,
    exited: Option<Exit>,
}

/// A process as it goes to the new program.
#[derive(Serialize, Deserialize)]
pub(super) struct Carried {
    pub thread_id: String,
    pub agent: Agent,
    pub pid: u32,
    pub marker: String,
    pub stdin: Option<RawFd>,
    pub stdout: Option<RawFd>,
    pub stderr: Option<RawFd>,
    pub state: State,
    pub parser: Parser,
    pub interrupted: bool,
}

impl Carried {
    pub fn fds(&self) -> impl Iterator<Item = RawFd> + '_ {
        [self.stdin, self.stdout, self.stderr].into_iter().flatten()
    }
}

/// What the update asks of a driver.
pub(super) enum Order {
    /// Stop between two lines, and say so.
    Park(oneshot::Sender<()>),
    /// Tell everything it holds; it is parked.
    Carry(oneshot::Sender<Carried>),
    /// Go on: the update was given up.
    Resume,
}

pub(super) struct Driver {
    pub thread_id: String,
    pub agent: Agent,
    pub process: Process,
    pub state: State,
    pub lines: mpsc::UnboundedReceiver<String>,
    pub parser: Parser,
    pub interrupted: Arc<AtomicBool>,
    /// Waits for the new program to release it before it reads or writes anything.
    pub parked: bool,
}

impl Driver {
    pub fn new(
        thread_id: String,
        agent: Agent,
        process: Process,
        lines: mpsc::UnboundedReceiver<String>,
        parser: Parser,
        interrupted: Arc<AtomicBool>,
    ) -> Self {
        let mcp = (agent == Agent::Claude).then_some(McpWait::Waiting { left_ms: MCP_WAIT.as_millis() as u64 });
        let state = State { mcp, ..State::default() };
        Self { thread_id, agent, process, state, lines, parser, interrupted, parked: false }
    }

    pub fn adopted(
        thread_id: String,
        agent: Agent,
        carried: Carried,
        lines: mpsc::UnboundedReceiver<String>,
        interrupted: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        let process = Process::adopted(&carried)?;
        let Carried {
            state,
            parser,
            thread_id: _,
            agent: _,
            pid: _,
            marker: _,
            stdin: _,
            stdout: _,
            stderr: _,
            interrupted: _,
        } = carried;
        Ok(Self { thread_id, agent, process, state, lines, parser, interrupted, parked: true })
    }
}

impl Hub {
    /// Reads what the agent says and writes what the thread tells it until the process ends, then
    /// ends its turn.
    /// Starts driving the process, told the update's orders from now on.
    pub(super) fn start_driving(self: &Arc<Self>, driver: Driver) {
        let (orders, ordered) = mpsc::unbounded_channel();
        self.drivers().insert(driver.process.pid, orders);
        tokio::spawn(self.clone().drive(driver, ordered));
    }

    async fn drive(self: Arc<Self>, driver: Driver, mut ordered: mpsc::UnboundedReceiver<Order>) {
        let Driver { thread_id, agent, process, mut state, mut lines, mut parser, interrupted, mut parked } = driver;
        let Process { pid, marker, mut stdin, mut stdout, mut stderr, mut exit } = process;
        let started =
            Instant::now().checked_sub(Duration::from_millis(state.started_ago_ms)).unwrap_or_else(Instant::now);
        let mut mcp_deadline = match state.mcp {
            Some(McpWait::Waiting { left_ms }) => Some(Instant::now() + Duration::from_millis(left_ms)),
            _ => None,
        };
        let mut next_ask = Instant::now();
        let mut asking = std::mem::take(&mut state.asking);
        let mut buffer = vec![0u8; CHUNK];
        loop {
            if !parked && state.stdout_eof && state.stderr_eof && state.exited.is_some() {
                break;
            }
            // A parked driver's pipes are the new program's, which closes them in its turn.
            if !parked && state.lines_closed && state.pending.is_empty() && asking.is_empty() {
                stdin = None;
            }
            if mcp_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                mcp_deadline = None;
            }
            let waits_for_mcp = mcp_deadline.is_some();
            let writes =
                !parked && stdin.is_some() && (!asking.is_empty() || (!waits_for_mcp && !state.pending.is_empty()));
            let asks = !parked && stdin.is_some() && waits_for_mcp && asking.is_empty();
            tokio::select! {
                biased;
                order = ordered.recv() => match order {
                    Some(Order::Park(parked_now)) => {
                        parked = true;
                        let _ = parked_now.send(());
                    }
                    Some(Order::Carry(reply)) => {
                        loop {
                            match lines.try_recv() {
                                Ok(line) => state.pending.push_back(line.into_bytes()),
                                Err(mpsc::error::TryRecvError::Empty) => break,
                                Err(mpsc::error::TryRecvError::Disconnected) => {
                                    state.lines_closed = true;
                                    break;
                                }
                            }
                        }
                        state.asking = asking.clone();
                        state.mcp = Some(match mcp_deadline {
                            Some(deadline) => McpWait::Waiting {
                                left_ms: deadline.saturating_duration_since(Instant::now()).as_millis() as u64,
                            },
                            None => McpWait::Ready,
                        });
                        state.started_ago_ms = started.elapsed().as_millis() as u64;
                        let carried = Carried {
                            thread_id: thread_id.clone(),
                            agent,
                            pid,
                            marker: marker.clone(),
                            stdin: stdin.as_ref().map(AsRawFd::as_raw_fd),
                            stdout: stdout.as_ref().map(AsRawFd::as_raw_fd),
                            stderr: stderr.as_ref().map(AsRawFd::as_raw_fd),
                            state: state.clone(),
                            parser: parser.clone(),
                            interrupted: interrupted.load(Ordering::Relaxed),
                        };
                        let _ = reply.send(carried);
                    }
                    Some(Order::Resume) => parked = false,
                    None => {}
                },
                line = lines.recv(), if !parked && !state.lines_closed => match line {
                    Some(line) => state.pending.push_back(line.into_bytes()),
                    None => state.lines_closed = true,
                },
                _ = tokio::time::sleep_until(next_ask.into()), if asks => {
                    asking = claude::mcp_status_line().into_bytes();
                    next_ask = Instant::now() + MCP_ASK_EVERY;
                }
                ready = async { stdin.as_ref()?.writable().await.ok() }, if writes => {
                    let Some(()) = ready else { continue };
                    let Some(writer) = &stdin else { continue };
                    let (line, at) = match asking.is_empty() {
                        true => (&state.pending[0], state.written),
                        false => (&asking, 0),
                    };
                    match writer.try_write(&line[at..]) {
                        Ok(count) if !asking.is_empty() => {
                            asking.drain(..count);
                        }
                        Ok(count) => {
                            state.written += count;
                            if state.written == state.pending[0].len() {
                                state.pending.pop_front();
                                state.written = 0;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => {
                            stdin = None;
                            state.pending.clear();
                            asking.clear();
                        }
                    }
                }
                ready = async { stdout.as_ref()?.readable().await.ok() }, if !parked && stdout.is_some() => {
                    let Some(()) = ready else { continue };
                    let Some(reader) = &stdout else { continue };
                    match reader.try_read(&mut buffer) {
                        Ok(0) => {
                            stdout = None;
                            state.stdout_eof = true;
                            if !state.partial.is_empty() {
                                let line = String::from_utf8_lossy(&std::mem::take(&mut state.partial)).into_owned();
                                self.take_line(&thread_id, &mut parser, &line, started, &mut mcp_deadline).await;
                            }
                        }
                        Ok(count) => {
                            state.partial.extend_from_slice(&buffer[..count]);
                            while let Some(end) = state.partial.iter().position(|byte| *byte == b'\n') {
                                let mut line: Vec<u8> = state.partial.drain(..=end).collect();
                                line.pop();
                                if line.last() == Some(&b'\r') {
                                    line.pop();
                                }
                                let line = String::from_utf8_lossy(&line).into_owned();
                                self.take_line(&thread_id, &mut parser, &line, started, &mut mcp_deadline).await;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => {
                            stdout = None;
                            state.stdout_eof = true;
                        }
                    }
                }
                ready = async { stderr.as_ref()?.readable().await.ok() }, if !parked && stderr.is_some() => {
                    let Some(()) = ready else { continue };
                    let Some(reader) = &stderr else { continue };
                    match reader.try_read(&mut buffer) {
                        Ok(0) => {
                            stderr = None;
                            state.stderr_eof = true;
                        }
                        Ok(count) => {
                            state.stderr.extend_from_slice(&buffer[..count]);
                            let over = state.stderr.len().saturating_sub(STDERR_KEPT);
                            state.stderr.drain(..over);
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => {
                            stderr = None;
                            state.stderr_eof = true;
                        }
                    }
                }
                exited = &mut exit, if !parked && state.stdout_eof && state.exited.is_none() => {
                    state.exited = Some(exited);
                }
            }
            if stderr.is_none() {
                state.stderr_eof = true;
            }
        }
        let finishing = self.finishing();
        self.drivers().remove(&pid);
        drop(ordered);
        if let Err(error) = self.store.forget_run(&marker) {
            tracing::warn!(thread_id, "couldn't forget an agent's process: {error:#}");
        }
        let stderr = String::from_utf8_lossy(&state.stderr).into_owned();
        let code = state.exited.and_then(Exit::code);
        self.finish_turn(&thread_id, pid, code, &stderr, interrupted.load(Ordering::Relaxed)).await;
        drop(finishing);
    }

    /// One line the agent wrote: whether its MCP servers are ready, or what it did.
    async fn take_line(
        self: &Arc<Self>,
        thread_id: &str,
        parser: &mut Parser,
        line: &str,
        started: Instant,
        mcp_deadline: &mut Option<Instant>,
    ) {
        if let Some(ready) = claude::mcp_ready(line, started.elapsed()) {
            if ready {
                *mcp_deadline = None;
            }
            return;
        }
        let events = compact_images(parser.parse(line)).await;
        if !events.is_empty() {
            self.apply(thread_id, events).await;
        }
    }
}
