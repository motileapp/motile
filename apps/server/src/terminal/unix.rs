//! The pseudo-terminal on macOS and Linux.

use std::collections::HashMap;
use std::fs::File;
use std::future::Future;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::Path;
use std::pin::Pin;
use std::process::Stdio;

use rustix_openpty::rustix::termios::Winsize;
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::{GRACE, Size};

pub(super) struct Spawned {
    pub pty: Pty,
    pub reader: Reader,
    pub writer: Writer,
    pub exit: Pin<Box<dyn Future<Output = Option<i32>> + Send>>,
}

pub(super) struct Pty {
    controller: OwnedFd,
    shell: i32,
}

pub(super) struct Reader(AsyncFd<File>);

pub(super) struct Writer(AsyncFd<File>);

/// Starts the login shell in the folder behind a new pseudo-terminal.
pub(super) fn spawn(folder: &Path, mut variables: HashMap<String, String>, size: Size) -> io::Result<Spawned> {
    let winsize = Winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: 0, ws_ypixel: 0 };
    let pty = rustix_openpty::openpty(None, Some(&winsize))?;
    let controller = pty.controller;
    let user = pty.user;
    speak_utf8(&controller);

    if !["LANG", "LC_ALL", "LC_CTYPE"].iter().any(|name| variables.contains_key(*name)) {
        let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
        variables.insert("LANG".into(), utf8.into());
    }
    let shell =
        variables.get("SHELL").filter(|shell| !shell.is_empty()).cloned().unwrap_or_else(crate::platform::login_shell);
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
    let mut child = command.spawn()?;
    let shell = child.id().unwrap_or_default() as i32;

    set_nonblocking(&controller)?;
    let reader = Reader(AsyncFd::new(File::from(controller.try_clone()?))?);
    let writer = Writer(AsyncFd::new(File::from(controller.try_clone()?))?);
    let exit = Box::pin(async move { child.wait().await.ok().and_then(|status| status.code()) });
    Ok(Spawned { pty: Pty { controller, shell }, reader, writer, exit })
}

impl Reader {
    /// The next bytes the shell wrote, `None` once it can't write any more.
    pub async fn next(&mut self, buffer: &mut [u8]) -> Option<usize> {
        loop {
            let Ok(mut ready) = self.0.readable().await else { return None };
            match ready.try_io(|file| file.get_ref().read(buffer)) {
                Ok(Ok(0)) => return None,
                Ok(Ok(read)) => return Some(read),
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(Err(_)) => return None,
                Err(_would_block) => continue,
            }
        }
    }
}

/// Writes what the clients send to the shell, in order, until the shell ends.
pub(super) fn start_writing(writer: Writer, inputs: mpsc::UnboundedReceiver<Vec<u8>>) -> Option<JoinHandle<()>> {
    Some(tokio::spawn(write_all(writer.0, inputs)))
}

impl Pty {
    pub fn resize(&self, size: Size) {
        let winsize = libc::winsize { ws_row: size.rows, ws_col: size.cols, ws_xpixel: 0, ws_ypixel: 0 };
        unsafe { libc::ioctl(self.controller.as_raw_fd(), libc::TIOCSWINSZ as _, &winsize) };
    }

    /// Nothing to let go of: the pseudo-terminal ends with the shell.
    pub fn shell_ended(&self) {}

    /// The program in the foreground, when it isn't the shell.
    pub fn busy(&self) -> Option<String> {
        let group = unsafe { libc::tcgetpgrp(self.controller.as_raw_fd()) };
        if group <= 0 || group == self.shell {
            return None;
        }
        Some(process_name(group).unwrap_or_else(|| "A program".to_string()))
    }

    /// Hangs up on the shell and what runs in it, and kills them if they don't end.
    pub fn close(&self, mut ended: watch::Receiver<Option<Option<i32>>>) {
        let group = unsafe { libc::tcgetpgrp(self.controller.as_raw_fd()) };
        let groups = [self.shell, group];
        let signal = move |number| {
            for group in groups.into_iter().filter(|group| *group > 0) {
                unsafe { libc::kill(-group, number) };
            }
        };
        signal(libc::SIGHUP);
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
