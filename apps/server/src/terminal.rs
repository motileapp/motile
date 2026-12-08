//! The threads' terminals: the user's login shell in a thread's folder, behind a pseudo-terminal the
//! server keeps until the terminal is closed, its thread is archived or deleted, or the shell ends.
//! The server runs the terminal itself, so a client is only sent what changed of its screen, and one
//! that comes back is sent the screen as it is now.

mod grid;
mod keys;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::Path;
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
use tokio::sync::{mpsc, watch};

use crate::spawn::AsyncStart;
use grid::{HISTORY_SLACK, History, Viewer};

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

struct Screen {
    term: Term<Requests>,
    history: History,
    title: String,
    size: Size,
}

/// One terminal: its shell, and the screen the shell's output made.
pub struct Session {
    screen: Mutex<Screen>,
    /// Goes up whenever the screen changed.
    version: watch::Sender<u64>,
    /// Set once the shell ended, to its exit code when it had one.
    ended: watch::Sender<Option<Option<i32>>>,
    /// What to write to the shell.
    input: mpsc::UnboundedSender<Vec<u8>>,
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

        set_nonblocking(&controller)?;
        let reader = AsyncFd::new(File::from(controller.try_clone()?))?;
        let writer = AsyncFd::new(File::from(controller.try_clone()?))?;
        let requests = Requests::default();
        let config = Config { scrolling_history: HISTORY_LINES + HISTORY_SLACK, ..Config::default() };
        let term = Term::new(config, &size, requests.clone());
        let (input, inputs) = mpsc::unbounded_channel();
        let session = Arc::new(Self {
            screen: Mutex::new(Screen { term, history: History::default(), title: String::new(), size }),
            version: watch::Sender::new(0),
            ended: watch::Sender::new(None),
            input,
            controller,
            shell: shell_id,
        });

        let writing = tokio::spawn(write_all(writer, inputs));
        let reading = tokio::spawn(session.clone().read(reader, requests));
        let watched = session.clone();
        tokio::spawn(async move {
            let code = child.wait().await.ok().and_then(|status| status.code());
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
        let mut parser = Processor::<StdSyncHandler>::new();
        let mut buffer = vec![0u8; CHUNK];
        loop {
            // A synchronized update that doesn't end in time is shown as far as it got.
            let readable = match parser.sync_timeout().sync_timeout() {
                Some(deadline) => match tokio::time::timeout_at(deadline.into(), reader.readable()).await {
                    Ok(readable) => readable,
                    Err(_) => {
                        parser.stop_sync(&mut self.lock().term);
                        self.changed();
                        continue;
                    }
                },
                None => reader.readable().await,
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
                parser.advance(&mut screen.term, &buffer[..read]);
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
        let _ = self.input.send(reply.into_bytes());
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
            let winsize = libc::winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: 0, ws_ypixel: 0 };
            unsafe { libc::ioctl(self.controller.as_raw_fd(), libc::TIOCSWINSZ as _, &winsize) };
        }
        self.changed();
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
        let _ = self.input.send(bytes);
    }

    /// Shows the terminal to a client, `cols` by `rows`, and does what it does to it, until it
    /// stops watching or the shell ends.
    pub async fn serve<W, R>(self: Arc<Self>, cols: u16, rows: u16, mut send: W, mut recv: R) -> anyhow::Result<()>
    where
        W: AsyncWrite + Unpin,
        R: AsyncRead + Unpin,
    {
        let mut size = Size::clamped(cols, rows);
        self.resize(size);
        let reading = async {
            while let Some(input) = read_frame::<_, TerminalInput>(&mut recv).await? {
                self.take(input, &mut size);
            }
            anyhow::Ok(())
        };
        let showing = async {
            let mut viewer = Viewer::default();
            let mut version = self.version.subscribe();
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
                version.changed().await?;
                tokio::time::sleep(FRAME).await;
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
        tokio::spawn(async move {
            if tokio::time::timeout(GRACE, ended.wait_for(Option::is_some)).await.is_err() {
                signal(libc::SIGKILL);
            }
        });
    }
}

/// Writes what the clients send to the shell, in order.
async fn write_all(writer: AsyncFd<File>, mut inputs: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(bytes) = inputs.recv().await {
        let mut written = 0;
        while written < bytes.len() {
            let Ok(mut ready) = writer.writable().await else { return };
            match ready.try_io(|file| file.get_ref().write(&bytes[written..])) {
                Ok(Ok(count)) => written += count,
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(Err(_)) => return,
                Err(_would_block) => {}
            }
        }
    }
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
