//! The threads' terminals: the user's login shell in a thread's folder, behind a pseudo-terminal the
//! server keeps until the terminal is closed, its thread is archived or deleted, or the shell ends.
//! The server runs the terminal itself, so a client is only sent what changed of its screen, and one
//! that comes back is sent the screen as it is now. An update in place carries each terminal to the
//! new program: its shell and pseudo-terminal as they are, and its screen as a snapshot.

mod grid;
mod keys;
mod snapshot;

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::future::Future;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Processor, Rgb, StdSyncHandler};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::terminal::{HISTORY_LINES, MAX_COLUMNS, MAX_ROWS, TerminalInput, TerminalUpdate};
use rustix_openpty::rustix::termios::Winsize;
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, watch};

use crate::spawn::AsyncStart;
use grid::{HISTORY_SLACK, History, Viewer};
pub use snapshot::{SNAPSHOT_VERSION, SessionSnapshot};

/// How often a client is sent the screen at most.
const FRAME: Duration = Duration::from_millis(16);
/// How long a shell that was asked to end has before it is killed.
const GRACE: Duration = Duration::from_secs(1);
/// How long what the shell wrote as it ended has to arrive.
const LAST_WORDS: Duration = Duration::from_millis(300);
/// Read at a time, which bounds how many lines go into the history between two looks at it.
const CHUNK: usize = 4096;
/// The variables of the server's own terminal or multiplexer, which a shell must not think it is in.
const NOT_PASSED: [&str; 9] = [
    "TMUX",
    "TMUX_PANE",
    "STY",
    "WINDOW",
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "TERM_SESSION_ID",
    "TERM_PROGRAM_VERSION",
    "ITERM_SESSION_ID",
];

/// When an adopted shell ends, with its exit code when it had one.
pub type Exited = Pin<Box<dyn Future<Output = Option<i32>> + Send>>;

/// The terminals of every thread, by thread and terminal.
#[derive(Default)]
pub struct Terminals {
    sessions: Mutex<Vec<(String, String, Arc<Session>)>>,
}

impl Terminals {
    fn lock(&self) -> MutexGuard<'_, Vec<(String, String, Arc<Session>)>> {
        self.sessions.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self, thread_id: &str, terminal_id: &str) -> Option<Arc<Session>> {
        let sessions = self.lock();
        sessions
            .iter()
            .find(|(thread, id, _)| thread == thread_id && id == terminal_id)
            .map(|(_, _, session)| session.clone())
    }

    /// The thread's terminals, in the order they were opened.
    pub fn of(&self, thread_id: &str) -> Vec<String> {
        self.lock().iter().filter(|(thread, _, _)| thread == thread_id).map(|(_, id, _)| id.clone()).collect()
    }

    /// The terminal, started when the thread doesn't have it yet. `true` when it was started.
    pub fn get_or_start(
        &self,
        thread_id: &str,
        terminal_id: &str,
        start: impl FnOnce() -> io::Result<Arc<Session>>,
    ) -> io::Result<(Arc<Session>, bool)> {
        let mut sessions = self.lock();
        if let Some((_, _, session)) = sessions.iter().find(|(thread, id, _)| thread == thread_id && id == terminal_id)
        {
            return Ok((session.clone(), false));
        }
        let session = start()?;
        sessions.push((thread_id.to_string(), terminal_id.to_string(), session.clone()));
        Ok((session, true))
    }

    /// Forgets the terminal, which is closed or ended. `None` when it was gone already.
    pub fn remove(&self, thread_id: &str, terminal_id: &str) -> Option<Arc<Session>> {
        let mut sessions = self.lock();
        let index = sessions.iter().position(|(thread, id, _)| thread == thread_id && id == terminal_id)?;
        Some(sessions.remove(index).2)
    }

    /// Ends and forgets every terminal of the thread. `true` when it had any.
    pub fn close_all(&self, thread_id: &str) -> bool {
        let mut sessions = self.lock();
        let before = sessions.len();
        sessions.retain(|(thread, _, session)| {
            let kept = thread != thread_id;
            if !kept {
                session.close();
            }
            kept
        });
        sessions.len() != before
    }

    fn all(&self) -> Vec<Arc<Session>> {
        self.lock().iter().map(|(_, _, session)| session.clone()).collect()
    }

    /// Has every terminal stop reading its shell and writing to it, where it is.
    pub async fn park_all(&self) {
        for session in self.all() {
            session.park().await;
        }
    }

    /// Has every terminal go on reading and writing, as the update didn't happen.
    pub fn unpark_all(&self) {
        for session in self.all() {
            session.unpark();
        }
    }

    /// The terminals whose shells still run, by thread and terminal, once they are parked.
    pub fn snapshot_all(&self) -> Vec<(String, String, SessionSnapshot)> {
        self.lock()
            .iter()
            .filter(|(_, _, session)| session.ended.borrow().is_none())
            .map(|(thread, id, session)| (thread.clone(), id.clone(), session.snapshot()))
            .collect()
    }

    /// Takes the terminals of the program before, whose shells end as `exited` says of each shell's
    /// process id. A terminal that can't be taken is left alone: its shell isn't stopped.
    pub fn adopt_all(
        &self,
        snapshots: Vec<(String, String, SessionSnapshot)>,
        mut exited: impl FnMut(i32) -> Exited,
    ) -> Vec<(String, String, Arc<Session>)> {
        let mut adopted = Vec::new();
        for (thread_id, terminal_id, snapshot) in snapshots {
            let shell = snapshot.shell;
            match Session::adopt(snapshot, exited(shell)) {
                Ok(session) => {
                    self.lock().push((thread_id.clone(), terminal_id.clone(), session.clone()));
                    adopted.push((thread_id, terminal_id, session));
                }
                Err(error) => tracing::error!(thread_id, terminal_id, "couldn't take a terminal over: {error:#}"),
            }
        }
        adopted
    }
}

/// A client's view of a terminal: its size, and the id of its numbered input, which it keeps when
/// it opens the terminal again.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub cols: u16,
    pub rows: u16,
    pub stream: Option<String>,
}

impl View {
    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    fn clamped(cols: u16, rows: u16) -> Self {
        Self { cols: cols.clamp(2, MAX_COLUMNS), rows: rows.clamp(1, MAX_ROWS) }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }

    fn screen_lines(&self) -> usize {
        self.rows as usize
    }

    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// What the terminal asks of the server as it reads the program's output, done once it has read it.
#[derive(Clone, Default)]
struct Requests(Arc<Mutex<Vec<Event>>>);

impl Requests {
    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
}

impl EventListener for Requests {
    fn send_event(&self, event: Event) {
        let wanted = matches!(
            event,
            Event::PtyWrite(_)
                | Event::Title(_)
                | Event::ResetTitle
                | Event::ColorRequest(..)
                | Event::TextAreaSizeRequest(_)
        );
        if wanted {
            self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(event);
        }
    }
}

fn config() -> Config {
    Config { scrolling_history: HISTORY_LINES + HISTORY_SLACK, ..Config::default() }
}

struct Screen {
    term: Term<Requests>,
    parser: Processor<StdSyncHandler>,
    history: History,
    title: String,
    size: Size,
}

impl Screen {
    fn new(size: Size, requests: Requests) -> Self {
        let term = Term::new(config(), &size, requests);
        Self { term, parser: Processor::new(), history: History::default(), title: String::new(), size }
    }
}

/// What is still to be written to the shell.
#[derive(Default)]
struct Outbox {
    pending: Mutex<VecDeque<u8>>,
    added: Notify,
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, VecDeque<u8>> {
        self.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn push(&self, bytes: &[u8]) {
        self.lock().extend(bytes);
        self.added.notify_one();
    }
}

/// Where the reader and the writer of a terminal are.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Running,
    Parked,
    Done,
}

/// Whether the terminal is asked to stop reading and writing, and whether it has.
struct Parking {
    asked: watch::Sender<bool>,
    reader: watch::Sender<Side>,
    writer: watch::Sender<Side>,
    /// Held while a view's input is taken, and while the terminal is snapshotted.
    taking: Mutex<()>,
}

impl Parking {
    fn new() -> Self {
        Self {
            asked: watch::Sender::new(false),
            reader: watch::Sender::new(Side::Running),
            writer: watch::Sender::new(Side::Running),
            taking: Mutex::new(()),
        }
    }

    fn taking(&self) -> MutexGuard<'_, ()> {
        self.taking.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// One terminal: its shell, and the screen the shell's output made.
pub struct Session {
    screen: Mutex<Screen>,
    /// Goes up whenever the screen changed.
    version: watch::Sender<u64>,
    /// Set once the shell ended, to its exit code when it had one.
    ended: watch::Sender<Option<Option<i32>>>,
    /// Set once the shell's process ended, before what it wrote last is read.
    exited: Mutex<Option<Option<i32>>>,
    outbox: Arc<Outbox>,
    parking: Arc<Parking>,
    /// The last input taken of each view's numbered stream.
    streams: Mutex<HashMap<String, u64>>,
    controller: OwnedFd,
    shell: i32,
}

impl Session {
    /// Starts the login shell in the folder, `cols` by `rows`, with the user's environment.
    pub fn start(folder: &Path, variables: &HashMap<String, String>, cols: u16, rows: u16) -> io::Result<Arc<Self>> {
        let size = Size::clamped(cols, rows);
        let winsize = Winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: 0, ws_ypixel: 0 };
        let pty = rustix_openpty::openpty(None, Some(&winsize))?;
        let controller = pty.controller;
        let user = pty.user;
        speak_utf8(&controller);

        let mut variables = variables.clone();
        variables.retain(|name, _| !NOT_PASSED.contains(&name.as_str()) && !name.starts_with("MOTILE_"));
        variables.insert("TERM".into(), "xterm-256color".into());
        variables.insert("COLORTERM".into(), "truecolor".into());
        variables.insert("TERM_PROGRAM".into(), "Motile".into());
        if !["LANG", "LC_ALL", "LC_CTYPE"].iter().any(|name| variables.contains_key(*name)) {
            let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
            variables.insert("LANG".into(), utf8.into());
        }
        let shell = variables
            .get("SHELL")
            .filter(|shell| !shell.is_empty())
            .cloned()
            .unwrap_or_else(crate::agents::environment::login_shell);
        let mut command = tokio::process::Command::new(&shell);
        command.arg("-l").current_dir(folder).env_clear().envs(&variables);
        command.stdin(Stdio::from(user.try_clone()?)).stdout(Stdio::from(user.try_clone()?)).stderr(Stdio::from(user));
        // The shell leads a session of its own, whose terminal is this one.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.start()?;
        let shell_id = child.id().unwrap_or_default() as i32;
        let exited: Exited = Box::pin(async move { child.wait().await.ok().and_then(|status| status.code()) });
        let requests = Requests::default();
        let screen = Screen::new(size, requests.clone());
        Self::run(controller, shell_id, screen, requests, Default::default(), Default::default(), exited)
    }

    /// Takes over a terminal of the program before from its snapshot: its shell and pseudo-terminal
    /// as they are, and its screen as it was. A screen this program can't read is started afresh,
    /// and the shell asked to draw again.
    pub fn adopt(
        snapshot: SessionSnapshot,
        exited: impl Future<Output = Option<i32>> + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let SessionSnapshot {
            version,
            controller,
            shell,
            session_id: _,
            cols,
            rows,
            exited: ended,
            input,
            streams,
            screen,
        } = snapshot;
        if controller < 0 {
            return Err(io::Error::other("The terminal's pseudo-terminal wasn't carried."));
        }
        // Checked before it is owned, so that one that isn't there isn't closed.
        let borrowed = unsafe { std::os::fd::BorrowedFd::borrow_raw(controller) };
        set_cloexec(&borrowed)?;
        set_nonblocking(&borrowed)?;
        let controller = unsafe { OwnedFd::from_raw_fd(controller) };
        let exited: Exited = match ended {
            Some(code) => Box::pin(std::future::ready(code)),
            None => Box::pin(exited),
        };
        let size = Size::clamped(cols, rows);
        let requests = Requests::default();
        let restored = snapshot::read_screen(version, &screen, requests.clone());
        let redraw = restored.is_none();
        let screen = restored.unwrap_or_else(|| Screen::new(size, requests.clone()));
        let session = Self::run(controller, shell, screen, requests, input.into(), streams, exited)?;
        if redraw {
            tracing::warn!(version, "a terminal's screen couldn't be read, so its program is asked to draw it again");
            session.nudge();
        }
        Ok(session)
    }

    /// Reads and writes the shell's pseudo-terminal from `screen` on, until the shell ends.
    fn run(
        controller: OwnedFd,
        shell: i32,
        screen: Screen,
        requests: Requests,
        pending: VecDeque<u8>,
        streams: HashMap<String, u64>,
        exited: Exited,
    ) -> io::Result<Arc<Self>> {
        set_nonblocking(&controller)?;
        let reader = AsyncFd::new(File::from(controller.try_clone()?))?;
        let writer = AsyncFd::new(File::from(controller.try_clone()?))?;
        let outbox = Arc::new(Outbox { pending: Mutex::new(pending), added: Notify::new() });
        outbox.added.notify_one();
        let parking = Arc::new(Parking::new());
        let session = Arc::new(Self {
            screen: Mutex::new(screen),
            version: watch::Sender::new(0),
            ended: watch::Sender::new(None),
            exited: Mutex::new(None),
            outbox: outbox.clone(),
            parking: parking.clone(),
            streams: Mutex::new(streams),
            controller,
            shell,
        });

        let writing = tokio::spawn(write_all(writer, outbox, parking));
        let reading = tokio::spawn(session.clone().read(reader, requests));
        let watched = session.clone();
        tokio::spawn(async move {
            let code = exited.await;
            *watched.exited.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(code);
            // What it wrote last is read once the terminal isn't parked for an update.
            let _ = watched.parking.asked.subscribe().wait_for(|asked| !asked).await;
            let mut reading = reading;
            if tokio::time::timeout(LAST_WORDS, &mut reading).await.is_err() {
                reading.abort();
            }
            writing.abort();
            watched.ended.send_replace(Some(code));
            watched.changed();
        });
        Ok(session)
    }

    fn lock(&self) -> MutexGuard<'_, Screen> {
        self.screen.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn changed(&self) {
        self.version.send_modify(|version| *version += 1);
    }

    /// Reads what the shell writes into the screen until it stops writing.
    async fn read(self: Arc<Self>, reader: AsyncFd<File>, requests: Requests) {
        self.read_until_done(reader, requests).await;
        self.parking.reader.send_replace(Side::Done);
    }

    async fn read_until_done(&self, reader: AsyncFd<File>, requests: Requests) {
        let mut buffer = vec![0u8; CHUNK];
        let mut asked = self.parking.asked.subscribe();
        loop {
            if *asked.borrow_and_update() {
                self.parking.reader.send_replace(Side::Parked);
                if asked.wait_for(|asked| !asked).await.is_err() {
                    return;
                }
                self.parking.reader.send_replace(Side::Running);
                continue;
            }
            let deadline = self.lock().parser.sync_timeout().sync_timeout();
            // A synchronized update that doesn't end in time is shown as far as it got.
            let readable = tokio::select! {
                biased;
                _ = asked.changed() => continue,
                readable = async {
                    match deadline {
                        Some(deadline) => tokio::time::timeout_at(deadline.into(), reader.readable()).await.ok(),
                        None => Some(reader.readable().await),
                    }
                } => readable,
            };
            let Some(readable) = readable else {
                {
                    let mut screen = self.lock();
                    let screen = &mut *screen;
                    screen.parser.stop_sync(&mut screen.term);
                }
                self.changed();
                continue;
            };
            let Ok(mut ready) = readable else { return };
            let read = match ready.try_io(|file| file.get_ref().read(&mut buffer)) {
                Ok(Ok(0)) => return,
                Ok(Ok(read)) => read,
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(Err(_)) => return,
                Err(_would_block) => continue,
            };
            {
                let mut screen = self.lock();
                let screen = &mut *screen;
                screen.parser.advance(&mut screen.term, &buffer[..read]);
                screen.history.observe(&mut screen.term);
                for request in requests.take() {
                    self.answer(screen, request);
                }
            }
            self.changed();
        }
    }

    /// Does what the terminal asked as it read: answers the program, or takes its title.
    fn answer(&self, screen: &mut Screen, request: Event) {
        let reply = match request {
            Event::PtyWrite(text) => text,
            Event::Title(title) => {
                screen.title = title;
                return;
            }
            Event::ResetTitle => {
                screen.title.clear();
                return;
            }
            Event::ColorRequest(index, format) => format(palette(index)),
            Event::TextAreaSizeRequest(format) => {
                let size = screen.size;
                format(WindowSize { num_lines: size.rows, num_cols: size.cols, cell_width: 8, cell_height: 16 })
            }
            _ => return,
        };
        self.outbox.push(reply.as_bytes());
    }

    /// Gives the terminal the size of the client that asked or typed last.
    fn resize(&self, size: Size) {
        {
            let mut screen = self.lock();
            if screen.size == size {
                return;
            }
            let screen = &mut *screen;
            screen.size = size;
            screen.term.resize(size);
            screen.history.restart(&screen.term);
            set_window_size(&self.controller, size);
        }
        self.changed();
    }

    /// Has the program in the terminal draw its screen again, by changing the size and back.
    fn nudge(&self) {
        let size = self.lock().size;
        let other = Size { cols: if size.cols > 2 { size.cols - 1 } else { size.cols + 1 }, ..size };
        set_window_size(&self.controller, other);
        set_window_size(&self.controller, size);
    }

    /// Does what the client did.
    fn take(&self, input: TerminalInput, size: &mut Size) {
        let mode = *self.lock().term.mode();
        let bytes = match input {
            TerminalInput::Resize { cols, rows } => {
                *size = Size::clamped(cols, rows);
                self.resize(*size);
                return;
            }
            TerminalInput::Text { text } => keys::text(&text),
            TerminalInput::Paste { text } => keys::paste(&text, mode),
            TerminalInput::Key { code, modifiers } => match keys::key(&code, modifiers, mode) {
                Some(bytes) => bytes,
                None => return,
            },
            TerminalInput::Scroll { row, col, lines } => keys::scroll(row, col, lines, mode),
            TerminalInput::Numbered { input, .. } => return self.take(*input, size),
            TerminalInput::Other => return,
        };
        if bytes.is_empty() {
            return;
        }
        self.resize(*size);
        self.outbox.push(&bytes);
    }

    fn streams(&self) -> MutexGuard<'_, HashMap<String, u64>> {
        self.streams.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The last input taken of the view's stream.
    fn taken(&self, stream: &str) -> u64 {
        self.streams().get(stream).copied().unwrap_or(0)
    }

    /// Notes the `seq`th input of the stream as taken. `false` when it was taken before.
    fn take_numbered(&self, stream: &str, seq: u64) -> bool {
        let mut streams = self.streams();
        let last = streams.entry(stream.to_string()).or_insert(0);
        if seq <= *last {
            return false;
        }
        *last = seq;
        true
    }

    /// Shows the terminal to a client's view and does what it does to it, until it stops watching
    /// or the shell ends. The view's numbered input is taken once, and the client told what was.
    pub async fn serve<W, R>(self: Arc<Self>, view: View, mut send: W, mut recv: R) -> anyhow::Result<()>
    where
        W: AsyncWrite + Unpin,
        R: AsyncRead + Unpin,
    {
        let View { cols, rows, stream } = view;
        let mut size = Size::clamped(cols, rows);
        // A terminal being carried keeps the size it is snapshotted with; the view sizes it again there.
        {
            let _taking = self.parking.taking();
            if !*self.parking.asked.borrow() {
                self.resize(size);
            }
        }
        let taken = watch::Sender::new(stream.as_deref().map(|stream| self.taken(stream)).unwrap_or(0));
        let reading = async {
            let mut parked = self.parking.asked.subscribe();
            while let Some(input) = read_frame::<_, TerminalInput>(&mut recv).await? {
                // While the terminal is carried to the new program, what comes isn't taken: the
                // client sends it again there.
                let _taking = loop {
                    if parked.wait_for(|asked| !asked).await.is_err() {
                        return anyhow::Ok(());
                    }
                    let taking = self.parking.taking();
                    if !*self.parking.asked.borrow() {
                        break taking;
                    }
                };
                let (TerminalInput::Numbered { seq, input }, Some(stream)) = (&input, &stream) else {
                    self.take(input, &mut size);
                    continue;
                };
                match self.take_numbered(stream, *seq) {
                    true => {
                        self.take((**input).clone(), &mut size);
                        taken.send_replace(*seq);
                    }
                    false => {
                        taken.send_replace(self.taken(stream));
                    }
                }
            }
            anyhow::Ok(())
        };
        let showing = async {
            let mut viewer = Viewer::default();
            let mut version = self.version.subscribe();
            let mut acked = taken.subscribe();
            if stream.is_some() {
                let seq = *acked.borrow_and_update();
                write_frame(&mut send, &TerminalUpdate::Taken { seq }).await?;
            }
            loop {
                version.mark_unchanged();
                let change = {
                    let screen = self.lock();
                    viewer.update(&screen.term, &screen.history, &screen.title)
                };
                if let Some(change) = change {
                    write_frame(&mut send, &TerminalUpdate::Screen(change)).await?;
                }
                let ended = *self.ended.borrow();
                if let Some(code) = ended {
                    write_frame(&mut send, &TerminalUpdate::Exited { code }).await?;
                    return anyhow::Ok(());
                }
                tokio::select! {
                    changed = version.changed() => {
                        changed?;
                        tokio::time::sleep(FRAME).await;
                    }
                    changed = acked.changed() => {
                        changed?;
                        let seq = *acked.borrow_and_update();
                        write_frame(&mut send, &TerminalUpdate::Taken { seq }).await?;
                    }
                }
            }
        };
        tokio::select! {
            read = reading => read,
            shown = showing => shown,
        }
    }

    /// Waits until the shell ended.
    pub async fn ended(&self) {
        let mut ended = self.ended.subscribe();
        let _ = ended.wait_for(Option::is_some).await;
    }

    /// The program that runs in the terminal, when the shell isn't waiting for a command.
    pub fn busy(&self) -> Option<String> {
        let group = unsafe { libc::tcgetpgrp(self.controller.as_raw_fd()) };
        if group <= 0 || group == self.shell || self.ended.borrow().is_some() {
            return None;
        }
        Some(process_name(group).unwrap_or_else(|| "A program".to_string()))
    }

    /// Hangs up on the shell and what runs in it, and kills them if they don't end.
    pub fn close(&self) {
        let group = unsafe { libc::tcgetpgrp(self.controller.as_raw_fd()) };
        let groups = [self.shell, group];
        let signal = move |number| {
            for group in groups.into_iter().filter(|group| *group > 0) {
                unsafe { libc::kill(-group, number) };
            }
        };
        signal(libc::SIGHUP);
        let mut ended = self.ended.subscribe();
        // An update waits for it to end, as it no longer carries the terminal.
        let closing = crate::cutover::work_now("closing a terminal");
        tokio::spawn(async move {
            let _closing = closing;
            if tokio::time::timeout(GRACE, ended.wait_for(Option::is_some)).await.is_err() {
                signal(libc::SIGKILL);
            }
        });
    }

    /// Stops reading the shell at the end of a read, leaving what it writes next in the
    /// pseudo-terminal, and writing to it between two writes. Returns once both have stopped, or
    /// the terminal ended.
    pub async fn park(&self) {
        self.parking.asked.send_replace(true);
        let stopped = |side: &Side| *side != Side::Running;
        let (mut reader, mut writer) = (self.parking.reader.subscribe(), self.parking.writer.subscribe());
        let both = async {
            let _ = reader.wait_for(stopped).await;
            let _ = writer.wait_for(stopped).await;
        };
        let mut ended = self.ended.subscribe();
        tokio::select! {
            _ = both => {}
            _ = ended.wait_for(Option::is_some) => {}
        }
    }

    /// Goes on reading and writing where it stopped.
    pub fn unpark(&self) {
        self.parking.asked.send_replace(false);
    }

    /// The terminal as it is, to be taken over by the next program. Taken once it is parked.
    pub fn snapshot(&self) -> SessionSnapshot {
        let _taking = self.parking.taking();
        let screen = self.lock();
        let size = screen.size;
        SessionSnapshot {
            version: SNAPSHOT_VERSION,
            controller: self.controller.as_raw_fd(),
            shell: self.shell,
            session_id: unsafe { libc::getsid(self.shell) },
            cols: size.cols,
            rows: size.rows,
            exited: *self.exited.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
            input: self.outbox.lock().iter().copied().collect(),
            streams: self.streams().clone(),
            screen: snapshot::write_screen(&screen),
        }
    }

    /// The descriptors the next program takes the terminal over with.
    pub fn carried_fds(&self) -> Vec<RawFd> {
        vec![self.controller.as_raw_fd()]
    }
}

/// Writes what the clients send to the shell, in order, until the terminal is gone or parked.
async fn write_all(writer: AsyncFd<File>, outbox: Arc<Outbox>, parking: Arc<Parking>) {
    write_until_done(&writer, &outbox, &parking).await;
    parking.writer.send_replace(Side::Done);
}

async fn write_until_done(writer: &AsyncFd<File>, outbox: &Outbox, parking: &Parking) {
    let mut asked = parking.asked.subscribe();
    loop {
        if *asked.borrow_and_update() {
            parking.writer.send_replace(Side::Parked);
            if asked.wait_for(|asked| !asked).await.is_err() {
                return;
            }
            parking.writer.send_replace(Side::Running);
            continue;
        }
        if outbox.lock().is_empty() {
            tokio::select! {
                _ = asked.changed() => {}
                _ = outbox.added.notified() => {}
            }
            continue;
        }
        let writable = tokio::select! {
            biased;
            _ = asked.changed() => continue,
            writable = writer.writable() => writable,
        };
        let Ok(mut ready) = writable else { return };
        let written = ready.try_io(|file| {
            let pending = outbox.lock();
            file.get_ref().write(pending.as_slices().0)
        });
        match written {
            Ok(Ok(count)) => {
                outbox.lock().drain(..count);
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {}
            Ok(Err(_)) => return,
            Err(_would_block) => {}
        }
    }
}

fn set_window_size(controller: &OwnedFd, size: Size) {
    let winsize = libc::winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe { libc::ioctl(controller.as_raw_fd(), libc::TIOCSWINSZ as _, &winsize) };
}

fn set_cloexec(fd: &impl AsFd) -> io::Result<()> {
    let raw = fd.as_fd().as_raw_fd();
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFD) };
    if flags == -1 || unsafe { libc::fcntl(raw, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The terminal reads what is typed as UTF-8, so that erasing a character erases all of it.
fn speak_utf8(fd: &impl AsFd) {
    let raw = fd.as_fd().as_raw_fd();
    let mut termios = std::mem::MaybeUninit::<libc::termios>::uninit();
    unsafe {
        if libc::tcgetattr(raw, termios.as_mut_ptr()) != 0 {
            return;
        }
        let mut termios = termios.assume_init();
        termios.c_iflag |= libc::IUTF8;
        libc::tcsetattr(raw, libc::TCSANOW, &termios);
    }
}

fn set_nonblocking(fd: &impl AsFd) -> io::Result<()> {
    let raw = fd.as_fd().as_raw_fd();
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn process_name(pid: i32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim().to_string()).filter(|name| !name.is_empty())
}

#[cfg(target_os = "macos")]
fn process_name(pid: i32) -> Option<String> {
    let mut buffer = [0u8; 256];
    let length = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let name = String::from_utf8_lossy(buffer.get(..usize::try_from(length).ok()?)?).into_owned();
    Some(name).filter(|name| !name.is_empty())
}

/// A colour of xterm's palette, for a program that asks what one is.
fn palette(index: usize) -> Rgb {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 49, 49),
        (13, 188, 121),
        (229, 229, 16),
        (36, 114, 200),
        (188, 63, 188),
        (17, 168, 205),
        (229, 229, 229),
        (102, 102, 102),
        (241, 76, 76),
        (35, 209, 139),
        (245, 245, 67),
        (59, 142, 234),
        (214, 112, 214),
        (41, 184, 219),
        (255, 255, 255),
    ];
    let (r, g, b) = match index {
        0..=15 => BASE[index],
        16..=231 => {
            let level = |value: usize| if value == 0 { 0 } else { (55 + value * 40) as u8 };
            let cube = index - 16;
            (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        232..=255 => {
            let gray = (8 + (index - 232) * 10) as u8;
            (gray, gray, gray)
        }
        // The background, then the foreground and the cursor.
        257 => (0, 0, 0),
        _ => (229, 229, 229),
    };
    Rgb { r, g, b }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::index::Line as GridLine;

    use super::*;

    fn start() -> (tempfile::TempDir, Arc<Session>) {
        let folder = tempfile::tempdir().unwrap();
        let variables = HashMap::from([
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("HOME".to_string(), folder.path().display().to_string()),
            ("SHELL".to_string(), "/bin/sh".to_string()),
        ]);
        let session = Session::start(folder.path(), &variables, 40, 10).unwrap();
        (folder, session)
    }

    fn lines(session: &Session) -> Vec<String> {
        let screen = session.lock();
        let grid = screen.term.grid();
        (0..grid.screen_lines())
            .map(|row| grid::line(&grid[GridLine(row as i32)]).text().trim_end().to_string())
            .collect()
    }

    /// How often `line` is on a line of its own, or after a prompt the shell printed only once it was typed.
    fn count(session: &Session, line: &str) -> usize {
        let after_prompt = format!("$ {line}");
        lines(session).iter().filter(|shown| *shown == line || shown.ends_with(&after_prompt)).count()
    }

    async fn shows(session: &Session, line: &str) {
        let shown = async {
            while count(session, line) == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        if tokio::time::timeout(Duration::from_secs(10), shown).await.is_err() {
            panic!("{line:?} wasn't shown, but {:?}", lines(session));
        }
    }

    /// The terminal as the next program gets it, its descriptor carried as `exec` would, and its
    /// shell's end heard from the program before.
    fn carry(session: &Arc<Session>, version: u32) -> Arc<Session> {
        let snapshot = serde_json::to_string(&session.snapshot()).unwrap();
        let mut snapshot: SessionSnapshot = serde_json::from_str(&snapshot).unwrap();
        snapshot.controller = unsafe { libc::dup(snapshot.controller) };
        snapshot.version = version;
        let before = session.clone();
        let exited = async move {
            loop {
                if let Some(code) = *before.exited.lock().unwrap() {
                    return code;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        Session::adopt(snapshot, exited).unwrap()
    }

    #[tokio::test]
    async fn a_terminal_taken_over_keeps_its_shell_its_screen_and_what_was_typed() {
        let (_folder, session) = start();
        session.outbox.push(b"echo be$((1+1))fore\n");
        shows(&session, "be2fore").await;

        session.park().await;
        session.outbox.push(b"echo af$((1+1))ter\n");
        let adopted = carry(&session, SNAPSHOT_VERSION);

        shows(&adopted, "af2ter").await;
        assert_eq!(count(&adopted, "be2fore"), 1);
        adopted.outbox.push(b"exit 3\n");
        tokio::time::timeout(Duration::from_secs(10), adopted.ended()).await.unwrap();
        assert_eq!(*adopted.ended.borrow(), Some(Some(3)));
    }

    #[tokio::test]
    async fn a_screen_that_cant_be_read_starts_afresh_and_keeps_the_shell() {
        let (_folder, session) = start();
        session.outbox.push(b"echo be$((1+1))fore\n");
        shows(&session, "be2fore").await;

        session.park().await;
        session.outbox.push(b"echo af$((1+1))ter\n");
        let adopted = carry(&session, SNAPSHOT_VERSION + 1);

        shows(&adopted, "af2ter").await;
        assert_eq!(count(&adopted, "be2fore"), 0);
        assert_eq!(unsafe { libc::kill(adopted.shell, 0) }, 0, "the shell runs");
        adopted.close();
    }

    #[tokio::test]
    async fn a_views_numbered_input_is_taken_once_across_streams() {
        let (_folder, session) = start();
        let view = || View { cols: 40, rows: 10, stream: Some("view".to_string()) };
        let numbered = |seq, text: &str| TerminalInput::Numbered {
            seq,
            input: Box::new(TerminalInput::Text { text: text.to_string() }),
        };
        let (client, server) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server);
        let (mut client_read, mut client_write) = tokio::io::split(client);
        let serving = tokio::spawn(session.clone().serve(view(), server_write, server_read));

        for input in [numbered(1, "echo o$((1))ne\r"), numbered(1, "echo o$((1))ne\r"), numbered(2, "echo t$((2))wo\r")]
        {
            write_frame(&mut client_write, &input).await.unwrap();
        }
        let mut taken = Vec::new();
        while taken.last() != Some(&2) {
            match read_frame::<_, TerminalUpdate>(&mut client_read).await.unwrap().unwrap() {
                TerminalUpdate::Taken { seq } => taken.push(seq),
                _ => continue,
            }
        }
        shows(&session, "t2wo").await;

        assert!(taken.is_sorted());
        assert_eq!(count(&session, "o1ne"), 1);
        drop((client_read, client_write));
        serving.await.unwrap().unwrap();
        let (client, server) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server);
        let (mut client_read, _client_write) = tokio::io::split(client);
        tokio::spawn(session.clone().serve(view(), server_write, server_read));
        let first = read_frame::<_, TerminalUpdate>(&mut client_read).await.unwrap().unwrap();
        assert_eq!(first, TerminalUpdate::Taken { seq: 2 });
        session.close();
    }
}
