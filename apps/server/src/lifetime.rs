//! What keeps one server on a folder, and what ends it: the lock only the running server holds, the
//! stop a `motile stop` asks for, the machine's shutdown and the user's logoff.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::access::Access;
use crate::hub::Hub;

/// How often a server looks for the stop `motile stop` asks for.
#[cfg(windows)]
const STOP_POLL: Duration = Duration::from_millis(250);
/// The log grows to this, then starts over beside the one before.
const LOG_LIMIT: u64 = 10 * 1024 * 1024;

/// The server's hold on its folder. Dropping it, or the process ending, lets another start.
pub struct Instance {
    _lock: File,
}

impl Instance {
    /// Takes the folder for this process, or `None` when another server runs on it.
    pub fn take(data: &Path) -> anyhow::Result<Option<Self>> {
        let lock = File::options().create(true).truncate(false).write(true).open(lock_file(data))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        std::fs::write(pid_file(data), std::process::id().to_string())?;
        #[cfg(windows)]
        {
            let _ = std::fs::remove_file(stop_file(data));
            let _ = std::fs::remove_file(ready_file(data));
        }
        Ok(Some(Self { _lock: lock }))
    }
}

fn lock_file(data: &Path) -> PathBuf {
    data.join("server.lock")
}

fn pid_file(data: &Path) -> PathBuf {
    data.join("server.pid")
}

/// Whether a server runs on the folder.
pub fn is_running(data: &Path) -> bool {
    let Ok(lock) = File::options().create(true).truncate(false).write(true).open(lock_file(data)) else {
        return false;
    };
    matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

/// The process of the server that runs on the folder.
pub fn running_process(data: &Path) -> Option<u32> {
    if !is_running(data) {
        return None;
    }
    std::fs::read_to_string(pid_file(data)).ok()?.trim().parse().ok()
}

/// What `motile stop` creates for the server to stop by, as SIGTERM does elsewhere.
pub fn stop_file(data: &Path) -> PathBuf {
    data.join("stop")
}

/// Written once the server takes clients, with its version, so an update knows the new one works.
pub fn ready_file(data: &Path) -> PathBuf {
    data.join("ready")
}

pub fn mark_ready(data: &Path) {
    if let Err(error) = std::fs::write(ready_file(data), env!("CARGO_PKG_VERSION")) {
        tracing::warn!("couldn't say the server is ready: {error}");
    }
}

pub fn ready_version(data: &Path) -> Option<String> {
    std::fs::read_to_string(ready_file(data)).ok().map(|version| version.trim().to_string())
}

pub fn log_file(data: &Path) -> PathBuf {
    data.join("logs").join("server.log")
}

/// The server's log to write to, the one before kept beside it once it grows too long.
pub fn open_log(data: &Path) -> std::io::Result<File> {
    let file = log_file(data);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if std::fs::metadata(&file).is_ok_and(|metadata| metadata.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&file, file.with_extension("log.1"));
    }
    File::options().create(true).append(true).open(file)
}

/// Prints the end of the log, then what is written to it, until stopped.
pub fn follow_log(file: &Path) -> anyhow::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut log = File::open(file).map_err(|error| anyhow::anyhow!("{} can't be read: {error}", file.display()))?;
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let mut stdout = std::io::stdout();
    for line in &lines[lines.len().saturating_sub(100)..] {
        writeln!(stdout, "{line}")?;
    }
    let mut position = log.seek(SeekFrom::End(0))?;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let length = std::fs::metadata(file).map(|metadata| metadata.len()).unwrap_or(0);
        if length < position {
            log = File::open(file)?;
            position = 0;
        }
        log.seek(SeekFrom::Start(position))?;
        let mut added = Vec::new();
        position += log.read_to_end(&mut added)? as u64;
        stdout.write_all(&added)?;
        stdout.flush()?;
    }
}

/// Waits until the server is asked to stop: SIGTERM elsewhere; on Windows `motile stop`, the
/// console closing, the user logging off or the machine shutting down.
#[cfg(unix)]
pub async fn ended(_data: &Path) {
    let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) else {
        return std::future::pending().await;
    };
    signal.recv().await;
}

#[cfg(windows)]
pub async fn ended(data: &Path) {
    let stop = stop_file(data);
    let asked = async move {
        while !stop.exists() {
            tokio::time::sleep(STOP_POLL).await;
        }
        let _ = std::fs::remove_file(&stop);
    };
    let console = async {
        let (Ok(mut close), Ok(mut shutdown), Ok(mut logoff)) = (
            tokio::signal::windows::ctrl_close(),
            tokio::signal::windows::ctrl_shutdown(),
            tokio::signal::windows::ctrl_logoff(),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
            _ = logoff.recv() => {}
        }
    };
    tokio::select! {
        _ = asked => {}
        _ = console => {}
        _ = window::ENDING.notified() => {}
    }
}

/// How often the server looks whether the machine is to stay awake.
const AWAKE_CHECK: Duration = Duration::from_secs(15);

/// Keeps the machine from sleeping: one that is always on for as long as this isn't dropped, one that
/// is sometimes on while any agent works.
pub async fn keep_awake(hub: Arc<Hub>, access: Arc<Access>) {
    #[cfg(target_os = "macos")]
    crate::platform::release_left_awake();
    let mut awake = None;
    loop {
        match access.is_always_on().await || hub.any_running().await {
            true if awake.is_none() => awake = crate::platform::keep_awake(),
            false => awake = None,
            true => {}
        }
        tokio::time::sleep(AWAKE_CHECK).await;
    }
}

/// Says the server has closed what it had to, so the session may end.
pub fn closed() {
    #[cfg(windows)]
    window::closed();
}

/// Starts the hidden window Windows tells of the session's end and of changes to `PATH` and the
/// clipboard. Nothing elsewhere.
pub fn watch_session() {
    #[cfg(windows)]
    window::start();
}

/// Has Windows stop slowing the server down to save the battery, which it does to a process with no
/// window it can see.
pub fn opt_out_of_throttling() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
        };
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

#[cfg(windows)]
pub mod window {
    //! A window nobody sees: Windows only tells a top-level window that the session ends, that
    //! `PATH` changed and that the clipboard did.

    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::AddClipboardFormatListener;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW, TranslateMessage,
        WM_CLIPBOARDUPDATE, WM_ENDSESSION, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WNDCLASSW, WS_OVERLAPPED,
    };

    /// Notified when the session ends.
    pub static ENDING: tokio::sync::Notify = tokio::sync::Notify::const_new();
    /// Notified when the clipboard changes.
    pub static CLIPBOARD_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
    /// How long the session's end waits for the server to close.
    const CLOSE_WITHIN: Duration = Duration::from_secs(15);

    static CLOSED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

    pub(super) fn closed() {
        let (done, changed) = &CLOSED;
        *done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
        changed.notify_all();
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub(super) fn start() {
        std::thread::spawn(|| unsafe {
            let class_name = wide("MotileServer");
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: instance,
                lpszClassName: class_name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if window.is_null() {
                tracing::warn!("couldn't make the window Windows tells of the session's end");
                return;
            }
            AddClipboardFormatListener(window);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        });
    }

    unsafe extern "system" fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION if wparam != 0 => {
                ENDING.notify_one();
                // The process ends once this returns, so the server closes first.
                let (done, changed) = &CLOSED;
                let guard = done.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let _ = changed.wait_timeout_while(guard, CLOSE_WITHIN, |done| !*done);
                0
            }
            WM_SETTINGCHANGE => {
                if lparam != 0 && unsafe { setting_is(lparam as *const u16, "Environment") } {
                    std::thread::spawn(crate::agents::environment::refresh_path);
                }
                0
            }
            WM_CLIPBOARDUPDATE => {
                CLIPBOARD_CHANGED.notify_waiters();
                0
            }
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }

    unsafe fn setting_is(text: *const u16, name: &str) -> bool {
        let mut length = 0;
        while unsafe { *text.add(length) } != 0 && length < 256 {
            length += 1;
        }
        let setting = unsafe { std::slice::from_raw_parts(text, length) };
        String::from_utf16_lossy(setting) == name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_server_holds_a_folder_at_a_time() {
        let data = tempfile::tempdir().unwrap();
        let first = Instance::take(data.path()).unwrap().expect("the folder is free");
        assert!(Instance::take(data.path()).unwrap().is_none());
        assert!(is_running(data.path()));
        assert_eq!(running_process(data.path()), Some(std::process::id()));
        drop(first);
        assert!(!is_running(data.path()));
        assert!(Instance::take(data.path()).unwrap().is_some());
    }
}
