//! Computer use: Cua Driver (github.com/trycua/cua, MIT) lets the agents see and use the apps on the
//! server's screen. While it is on, the server runs one driver under its own program, so that macOS
//! asks for the server's permissions, and every agent started gets an MCP server that talks to it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
mod release;

#[cfg(target_os = "linux")]
pub use linux::OWN_SCREEN;

use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::spawn::AsyncStart;
use anyhow::{Context, bail};
use motile_protocol::wire::{ComputerUse as ComputerUseInfo, ComputerUseState};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::watch;

/// What the agents know the driver's MCP server by.
pub const SERVER_NAME: &str = "cua-driver";
/// Names a driver to use in place of the release, for the tests and the dev apps. With it there is
/// no download, no permission to check and no screen to find. Empty is the same as unset.
const STAND_IN: &str = "MOTILE_CUA_DRIVER";
/// The label the driver gives the program it runs under.
const HOST_ID: &str = "app.motile.server";
/// Tools the agents don't get: those that change the driver itself, and those going away.
pub const HIDDEN_TOOLS: [&str; 15] = [
    "set_config",
    "get_config",
    "install_extension",
    "install_ffmpeg",
    "check_for_update",
    "start_recording",
    "stop_recording",
    "get_recording_state",
    "replay_trajectory",
    "set_agent_cursor_theme",
    "set_agent_cursor_motion",
    "set_agent_cursor_enabled",
    "get_agent_cursor_state",
    "get_accessibility_tree",
    "parse_visual_regions",
];
/// Tools that only look, which every access lets the agents use without asking.
pub const LOOKING_TOOLS: [&str; 15] = [
    "get_window_state",
    "get_desktop_state",
    "zoom",
    "list_apps",
    "list_windows",
    "verify_state",
    "get_screen_size",
    "get_cursor_position",
    "get_browser_state",
    "check_permissions",
    "health_report",
    "get_session",
    "list_sessions",
    "get_guide",
    "start_session",
];
/// The driver's state, kept apart from anything the user's own driver keeps.
const STATE_FOLDER: &str = "state";
const STARTS_WITHIN: Duration = Duration::from_secs(30);
const TRIES_AGAIN_AFTER: Duration = Duration::from_secs(30);
/// How soon granting the permissions is noticed, and taking them away while the driver runs.
#[cfg(target_os = "macos")]
const PERMISSIONS_CHECKED_EVERY: Duration = Duration::from_secs(5);
/// How often a server without what its screen needs looks whether it was installed.
#[cfg(target_os = "linux")]
const PACKAGES_CHECKED_EVERY: Duration = Duration::from_secs(3);
#[cfg(target_os = "macos")]
const PERMISSIONS_RECHECKED_EVERY: Duration = Duration::from_secs(30);
/// What the driver last wrote to its error output, to say why it stopped.
const STDERR_KEPT: usize = 2000;
/// Numbers each run of the driver for the agents' MCP servers, which stop with the run they reach:
/// a new run changes what they are given, so they are started again.
const RUN_VARIABLE: &str = "MOTILE_DRIVER_RUN";
/// The driver last started and its program. The driver doesn't stop when its input ends, so the
/// server that takes this one's place on an update, or starts after it crashed, stops it.
const DRIVER_FILE: &str = "driver.pid";

/// What an agent's process is given to reach the driver.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DriverAccess {
    /// The MCP server's command, arguments and environment.
    pub command: PathBuf,
    pub arguments: Vec<String>,
    pub variables: Vec<(String, String)>,
    /// What the agent's own process is given besides: the screen the apps it starts show on.
    pub screen: Vec<(String, String)>,
    /// The server's own screen, as `:N`, when it has no desktop the agents use.
    pub own_display: Option<String>,
}

/// The driver as an update in place hands it to the new program, which goes on with it: the agents'
/// MCP servers stay connected to it through the update.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CarriedDriver {
    pub pid: i32,
    /// Its input and error output, which it would stop without.
    pub input: RawFd,
    pub errors: RawFd,
    pub access: DriverAccess,
}

impl CarriedDriver {
    pub fn fds(&self) -> [RawFd; 2] {
        [self.input, self.errors]
    }
}

/// What reaches the screen the driver uses, which stays up as long as this is kept.
#[derive(Default)]
struct Screen {
    variables: Vec<(String, String)>,
    own_display: Option<String>,
    #[cfg(target_os = "linux")]
    _kept: Option<linux::Screen>,
}

pub struct ComputerUse {
    folder: PathBuf,
    /// The variables of the user's login shell that the driver runs with.
    login: Vec<(String, String)>,
    enabled: watch::Sender<bool>,
    state: watch::Sender<ComputerUseState>,
    access: Mutex<Option<DriverAccess>>,
    runs: AtomicU64,
    /// The driver that runs, as an update in place would carry it, with its input and error output.
    running: Mutex<Option<(CarriedDriver, [OwnedFd; 2])>>,
    /// The driver the previous program carried, until it is taken up.
    adopted: Mutex<Option<CarriedDriver>>,
    /// What the last carry handed over, kept open until the program is replaced.
    handed: Mutex<Vec<OwnedFd>>,
}

impl ComputerUse {
    pub fn new(folder: PathBuf, login: &HashMap<String, String>, enabled: bool) -> Arc<Self> {
        let kept = ["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "SHELL"];
        let login = kept.iter().filter_map(|name| Some((name.to_string(), login.get(*name)?.clone()))).collect();
        Arc::new(Self {
            folder,
            login,
            enabled: watch::Sender::new(enabled),
            state: watch::Sender::new(ComputerUseState::Off),
            access: Mutex::new(None),
            // From the time, so that a driver started after an update in place is told apart.
            runs: AtomicU64::new((motile_protocol::now() * 1000.0) as u64),
            running: Mutex::new(None),
            adopted: Mutex::new(None),
            handed: Mutex::new(Vec::new()),
        })
    }

    /// The driver that runs, for the new program to go on with. Not the server's own screen, which
    /// stops with the threads that started it.
    pub fn carry(&self) -> Option<CarriedDriver> {
        // Copied while their owner holds them, so that the driver stopping meanwhile can't close
        // what the new program takes.
        let copied = {
            let running = lock(&self.running);
            match running.as_ref() {
                Some((driver, [input, errors])) => copy(driver, input.as_fd(), errors.as_fd()),
                None => {
                    let adopted = lock(&self.adopted);
                    let driver = adopted.as_ref()?;
                    let borrowed = |fd| unsafe { BorrowedFd::borrow_raw(fd) };
                    copy(driver, borrowed(driver.input), borrowed(driver.errors))
                }
            }
        };
        let (driver, fds) = copied?;
        *lock(&self.handed) = fds;
        Some(driver)
    }

    /// Goes on with the driver the previous program carried, once `keep_running` starts. The agents
    /// started meanwhile are given it already.
    pub fn adopt(&self, carried: Option<CarriedDriver>) {
        if let Some(carried) = &carried {
            self.set_access(Some(carried.access.clone()));
        }
        *lock(&self.adopted) = carried;
    }

    pub fn info(&self) -> ComputerUseInfo {
        ComputerUseInfo { enabled: *self.enabled.borrow(), state: self.state.borrow().clone() }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let changed = self.enabled.send_if_modified(|on| std::mem::replace(on, enabled) != enabled);
        if !changed {
            return;
        }
        if !enabled {
            self.set_access(None);
        }
        self.state.send_replace(if enabled { ComputerUseState::Starting } else { ComputerUseState::Off });
    }

    /// Changes whenever `info` would say something else.
    pub fn changes(&self) -> watch::Receiver<ComputerUseState> {
        self.state.subscribe()
    }

    /// What the agents started now are given, while the driver runs.
    pub fn access(&self) -> Option<DriverAccess> {
        self.access.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Runs the driver while computer use is on, and starts it again when it stops.
    pub fn keep_running(self: &Arc<Self>) {
        let adopted = lock(&self.adopted).as_ref().map(|driver| driver.pid);
        stop_leftover_driver(&self.folder, adopted);
        let this = self.clone();
        tokio::spawn(async move {
            let mut enabled = this.enabled.subscribe();
            loop {
                if !*enabled.borrow_and_update() {
                    if let Some(adopted) = lock(&this.adopted).take() {
                        drop(Adopted::take(&adopted));
                        this.set_access(None);
                    }
                    this.state.send_replace(ComputerUseState::Off);
                    if enabled.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                this.state.send_replace(ComputerUseState::Starting);
                // Turned off, or off and on again before this saw it: the driver starts over or stops.
                let ran = tokio::select! {
                    ran = this.run() => ran,
                    _ = enabled.changed() => Ok(()),
                };
                this.set_access(None);
                let Err(error) = ran else { continue };
                this.state.send_replace(stopped(&error));
                tokio::select! {
                    _ = this.tries_again(&error) => {}
                    _ = enabled.changed() => {}
                }
            }
        });
    }

    /// Waits to start again: until what the screen needed is installed, or a while.
    async fn tries_again(&self, error: &anyhow::Error) {
        #[cfg(target_os = "linux")]
        if error.downcast_ref::<linux::MissingPackages>().is_some() {
            let path = self.login.iter().find(|(name, _)| name == "PATH").map_or("/usr/bin:/bin", |(_, path)| path);
            while linux::MissingPackages::find(path).is_some() {
                tokio::time::sleep(PACKAGES_CHECKED_EVERY).await;
            }
            return;
        }
        let _ = error;
        tokio::time::sleep(TRIES_AGAIN_AFTER).await;
    }

    fn set_access(&self, access: Option<DriverAccess>) {
        *self.access.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = access;
    }

    /// Starts the driver and gives it to the agents until it stops. `Ok` when it should start again
    /// at once, as when the permissions it ran with were taken away.
    async fn run(&self) -> anyhow::Result<()> {
        let stand_in = std::env::var_os(STAND_IN).filter(|path| !path.is_empty()).map(PathBuf::from);
        let adopted = lock(&self.adopted).clone();
        if let Some(adopted) = adopted {
            return self.run_adopted(adopted, stand_in.is_some()).await;
        }
        let program = match &stand_in {
            Some(program) => program.clone(),
            None => release::install(&self.folder).await?,
        };
        #[cfg(target_os = "macos")]
        if stand_in.is_none() {
            self.wait_for_permissions().await?;
        }
        let kept = Runtime(runtime_folder(&self.folder)?);
        let runtime = &kept.0;
        let screen = self.screen(runtime, stand_in.is_some()).await?;
        let (screen_variables, own_display) = (screen.variables.clone(), screen.own_display.clone());

        let socket = runtime.join("driver.sock");
        let _ = std::fs::remove_file(&socket);
        let driver_variables = self.driver_variables();
        let mut driver = Command::new(&program);
        driver
            .args(serve_arguments(&socket))
            .env_clear()
            .envs(self.login.iter().cloned())
            .envs(screen_variables.iter().cloned())
            .envs(driver_variables.iter().cloned())
            // It stops when its input ends: when the server does, however it stops.
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut driver = driver.start().context("The computer use driver couldn't be started.")?;
        if let Some(pid) = driver.id() {
            remember_driver(&self.folder, pid, &program);
        }
        // Held apart, since waiting for the driver would close it.
        let input = driver.stdin.take();
        let errors = driver.stderr.as_ref().and_then(|errors| errors.as_fd().try_clone_to_owned().ok());
        let stderr = keep_stderr(&mut driver);
        if let Err(error) = wait_for_socket(&socket, &mut driver).await {
            let said = stderr.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            return Err(error.context(said.trim().to_string()));
        }
        let mut variables = self.login.clone();
        variables.extend(screen_variables.iter().cloned());
        variables.extend(driver_variables);
        let run = self.runs.fetch_add(1, Ordering::Relaxed) + 1;
        variables.push((RUN_VARIABLE.to_string(), run.to_string()));
        let access = DriverAccess {
            command: program,
            arguments: mcp_arguments(&socket),
            variables,
            screen: screen_variables,
            own_display: own_display.clone(),
        };
        let input_copy = input.as_ref().and_then(|input| input.as_fd().try_clone_to_owned().ok());
        let _running = match (driver.id(), input_copy, errors) {
            (Some(pid), Some(input), Some(errors)) => Some(Running::new(self, pid as i32, [input, errors], &access)),
            _ => None,
        };
        self.set_access(Some(access));
        self.state.send_replace(ComputerUseState::Ready { virtual_screen: own_display.is_some() });
        tokio::select! {
            exited = driver.wait() => {
                let said = stderr.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                let status = exited.map_or_else(|error| error.to_string(), |status| status.to_string());
                bail!("The computer use driver stopped ({status}). {}", said.trim())
            }
            _ = permissions_taken_away(stand_in.is_some()) => Ok(()),
        }
    }

    /// Goes on with the driver the previous program ran, as `run` does with one it starts.
    async fn run_adopted(&self, carried: CarriedDriver, stand_in: bool) -> anyhow::Result<()> {
        let _kept = Runtime(runtime_folder(&self.folder)?);
        let mut driver = Adopted::take(&carried);
        let stderr = match driver.errors.try_clone().map(tokio::net::unix::pipe::Receiver::from_owned_fd) {
            Ok(Ok(errors)) => keep_errors(errors),
            _ => Arc::default(),
        };
        let pid = carried.pid;
        let own_display = carried.access.own_display.is_some();
        self.set_access(Some(carried.access.clone()));
        let _running = match (driver.input.try_clone(), driver.errors.try_clone()) {
            (Ok(input), Ok(errors)) => Some(Running::new(self, pid, [input, errors], &carried.access)),
            _ => None,
        };
        // Only now, so that an update meanwhile finds it running or still adopted.
        *lock(&self.adopted) = None;
        self.state.send_replace(ComputerUseState::Ready { virtual_screen: own_display });
        tokio::select! {
            exited = crate::cutover::reaper::exit_of(pid) => {
                driver.exited = true;
                let said = stderr.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                bail!("The computer use driver stopped ({exited:?}). {}", said.trim())
            }
            _ = permissions_taken_away(stand_in) => Ok(()),
        }
    }

    /// The screen the driver uses on Linux. On macOS the driver sees the apps as they are.
    #[cfg(target_os = "linux")]
    async fn screen(&self, runtime: &Path, stand_in: bool) -> anyhow::Result<Screen> {
        if stand_in {
            return Ok(Screen::default());
        }
        let path = self.login.iter().find(|(name, _)| name == "PATH").map_or("/usr/bin:/bin", |(_, path)| path);
        let screen = linux::screen(runtime, path).await?;
        Ok(Screen { variables: screen.variables.clone(), own_display: screen.own_display.clone(), _kept: Some(screen) })
    }

    #[cfg(not(target_os = "linux"))]
    async fn screen(&self, _runtime: &Path, _stand_in: bool) -> anyhow::Result<Screen> {
        Ok(Screen::default())
    }

    /// Waits until the server has the macOS permissions, saying which it lacks meanwhile.
    #[cfg(target_os = "macos")]
    async fn wait_for_permissions(&self) -> anyhow::Result<()> {
        loop {
            let permissions = macos::check().await?;
            if permissions.granted() {
                return Ok(());
            }
            self.state.send_replace(ComputerUseState::NeedsPermissions {
                accessibility: !permissions.accessibility,
                screen_recording: !permissions.screen_recording,
            });
            tokio::time::sleep(PERMISSIONS_CHECKED_EVERY).await;
        }
    }

    /// Keeps the driver's state in the server's folder and its telemetry and update checks off:
    /// the server pins its version.
    fn driver_variables(&self) -> Vec<(String, String)> {
        let state = self.folder.join(STATE_FOLDER);
        [
            ("CUA_DRIVER_RS_HOME", state.display().to_string()),
            ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false".to_string()),
            ("DO_NOT_TRACK", "1".to_string()),
            ("CUA_DRIVER_RS_UPDATE_CHECK", "false".to_string()),
        ]
        .map(|(name, value)| (name.to_string(), value))
        .into()
    }
}

/// What it says once the driver stopped with `error`.
fn stopped(error: &anyhow::Error) -> ComputerUseState {
    #[cfg(target_os = "linux")]
    if let Some(missing) = error.downcast_ref::<linux::MissingPackages>() {
        return ComputerUseState::NeedsPackages { packages: missing.names.clone(), command: missing.command() };
    }
    tracing::warn!("computer use stopped: {error:#}");
    ComputerUseState::Failed { message: error.to_string() }
}

/// The variables of a signed-in X11 desktop of this user, when there is one.
#[cfg(target_os = "linux")]
pub fn linux_desktop() -> Option<Vec<(String, String)>> {
    linux::desktop()
}

fn serve_arguments(socket: &Path) -> Vec<String> {
    let socket = socket.display().to_string();
    let arguments = ["serve", "--embedded", "--parent-liveness-stdio", "--no-permissions-gate", "--socket", &socket];
    let rest = ["--host-bundle-id", HOST_ID, "--permission-mode", "standard"];
    arguments.into_iter().chain(rest).map(String::from).collect()
}

fn mcp_arguments(socket: &Path) -> Vec<String> {
    let socket = socket.display().to_string();
    ["mcp", "--embedded", "--socket", &socket, "--host-bundle-id", HOST_ID].map(String::from).into()
}

fn remember_driver(folder: &Path, pid: u32, program: &Path) {
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::write(folder.join(DRIVER_FILE), format!("{pid}\n{}", program.display()));
}

/// Stops the driver a server before this one left running, if that process is still the driver and
/// this one didn't take it over (`adopted`).
fn stop_leftover_driver(folder: &Path, adopted: Option<i32>) {
    let file = folder.join(DRIVER_FILE);
    let Ok(kept) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    let Some((pid, program)) = kept.split_once('\n') else { return };
    let Ok(pid) = pid.parse::<libc::pid_t>() else { return };
    if Some(pid) == adopted {
        let _ = std::fs::write(&file, &kept);
        return;
    }
    if pid <= 0 || pid == std::process::id() as libc::pid_t {
        return;
    }
    let Ok(program) = std::fs::canonicalize(program) else { return };
    let Some(running) = executable(pid).and_then(|path| std::fs::canonicalize(path).ok()) else { return };
    if running != program {
        return;
    }
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

#[cfg(target_os = "macos")]
fn executable(pid: libc::pid_t) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if length <= 0 {
        return None;
    }
    buffer.truncate(length as usize);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buffer)))
}

#[cfg(not(target_os = "macos"))]
fn executable(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The folder of the driver's socket and the screen's session bus, removed once they stop.
struct Runtime(PathBuf);

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder for the driver's socket and the screen's session bus, whose paths can't be long: the
/// server's own folder can be too deep.
fn runtime_folder(folder: &Path) -> anyhow::Result<PathBuf> {
    use sha2::Digest;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let named = hex::encode(&sha2::Sha256::digest(folder.as_os_str().as_encoded_bytes())[..6]);
    let runtime = std::env::temp_dir().join(format!("motile-cua-{named}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&runtime);
    let metadata = std::fs::metadata(&runtime).context("The computer use driver has no folder for its socket.")?;
    if metadata.uid() != unsafe { libc::getuid() } || metadata.mode() & 0o077 != 0 {
        bail!("{} belongs to someone else.", runtime.display());
    }
    Ok(runtime)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Resolves once macOS takes the server's permissions away, which the driver needs again.
async fn permissions_taken_away(stand_in: bool) {
    #[cfg(target_os = "macos")]
    {
        if stand_in {
            return std::future::pending().await;
        }
        loop {
            tokio::time::sleep(PERMISSIONS_RECHECKED_EVERY).await;
            if macos::check().await.is_ok_and(|permissions| !permissions.granted()) {
                return;
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = stand_in;
        std::future::pending().await
    }
}

/// The driver that runs, as `ComputerUse::carry` says, while this is kept.
struct Running<'a>(&'a ComputerUse);

impl<'a> Running<'a> {
    fn new(computer_use: &'a ComputerUse, pid: i32, fds: [OwnedFd; 2], access: &DriverAccess) -> Self {
        let [input, errors] = fds.each_ref().map(AsRawFd::as_raw_fd);
        let carried = CarriedDriver { pid, input, errors, access: access.clone() };
        *lock(&computer_use.running) = Some((carried, fds));
        Self(computer_use)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        *lock(&self.0.running) = None;
    }
}

/// A driver the previous program started: stopped when it is no longer wanted, as one this program
/// starts is.
struct Adopted {
    pid: i32,
    input: OwnedFd,
    errors: OwnedFd,
    /// It exited and was reaped: its pid may be another process's now.
    exited: bool,
}

impl Adopted {
    fn take(carried: &CarriedDriver) -> Self {
        let owned = |fd| unsafe { OwnedFd::from_raw_fd(fd) };
        Self { pid: carried.pid, input: owned(carried.input), errors: owned(carried.errors), exited: false }
    }
}

impl Drop for Adopted {
    fn drop(&mut self) {
        if !self.exited {
            unsafe { libc::kill(self.pid, libc::SIGKILL) };
        }
    }
}

/// `driver` with copies of its input and error output of its own, unless it runs on its own screen.
fn copy(driver: &CarriedDriver, input: BorrowedFd, errors: BorrowedFd) -> Option<(CarriedDriver, Vec<OwnedFd>)> {
    if driver.access.own_display.is_some() {
        return None;
    }
    let (input, errors) = (input.try_clone_to_owned().ok()?, errors.try_clone_to_owned().ok()?);
    let carried = CarriedDriver { input: input.as_raw_fd(), errors: errors.as_raw_fd(), ..driver.clone() };
    Some((carried, vec![input, errors]))
}

fn keep_stderr(driver: &mut Child) -> Arc<Mutex<String>> {
    match driver.stderr.take() {
        Some(stderr) => keep_errors(stderr),
        None => Arc::default(),
    }
}

/// The last of what the driver writes to `stderr`, to say why it stopped.
fn keep_errors(mut stderr: impl tokio::io::AsyncRead + Unpin + Send + 'static) -> Arc<Mutex<String>> {
    let kept = Arc::new(Mutex::new(String::new()));
    let writer = kept.clone();
    tokio::spawn(async move {
        let mut buffer = [0u8; 4096];
        while let Ok(read) = stderr.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            let mut kept = writer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            kept.push_str(&String::from_utf8_lossy(&buffer[..read]));
            if kept.len() > STDERR_KEPT {
                let cut = kept.len() - STDERR_KEPT;
                let cut = (cut..kept.len()).find(|index| kept.is_char_boundary(*index)).unwrap_or(kept.len());
                kept.replace_range(..cut, "");
            }
        }
    });
    kept
}

async fn wait_for_socket(socket: &Path, driver: &mut Child) -> anyhow::Result<()> {
    let started = tokio::time::Instant::now();
    while !socket.exists() {
        if let Ok(Some(status)) = driver.try_wait() {
            bail!("The computer use driver stopped as it started ({status}).");
        }
        if started.elapsed() > STARTS_WITHIN {
            bail!("The computer use driver didn't start.");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

/// What the agents are told while they have the driver.
pub fn instructions(access: &DriverAccess) -> String {
    let mut text = String::from(
        "\n\nThe cua-driver tools see and use the apps on the server's screen: their windows, buttons, menus and \
         text, read from each app's accessibility tree. Use them whenever a task needs an app's interface, instead of \
         scripting clicks and keys yourself (osascript, cliclick, xdotool) or any other computer use tool you have. \
         Shell commands and your other tools stay better for whatever doesn't need the interface. Their input goes to \
         the target window in the background, without raising it or taking focus: keep it that way, and pass \
         delivery_mode \"foreground\" only after a background action didn't land. Target windows by pid and window id, \
         never by what is frontmost. Other threads may use the same screen, and someone may be at it: leave it as you \
         found it, closing the windows you opened and no others.",
    );
    if let Some(display) = &access.own_display {
        text += &format!(
            " This server has no desktop to use, so it has a screen of its own, display {display}: apps you start \
             from a shell show there, where the cua-driver tools see them."
        );
    }
    text
}

/// What a process that was started before it got the driver is told with its next prompt: what
/// it would have been told as it started, and the screen its shell doesn't know of.
pub fn note(access: &DriverAccess) -> String {
    let mut text = format!("Computer use is on now. {}", instructions(access).trim_start());
    if !access.screen.is_empty() {
        let screen: Vec<String> = access.screen.iter().map(|(name, value)| format!("{name}={value}")).collect();
        text += &format!(" Your shell started without that screen: start apps with {}.", screen.join(" "));
    }
    text
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn the_driver_runs_under_the_server_and_each_agent_reaches_it_through_its_socket() {
        let socket = Path::new("/tmp/motile-cua-1/driver.sock");
        let socket_of = |arguments: &[String]| {
            let at = arguments.iter().position(|argument| argument == "--socket");
            at.and_then(|at| arguments.get(at + 1)).cloned()
        };
        let serve = serve_arguments(socket);
        assert!(serve.iter().any(|argument| argument == "--parent-liveness-stdio"), "{serve:?}");
        assert_eq!(socket_of(&serve).as_deref(), Some("/tmp/motile-cua-1/driver.sock"));
        assert_eq!(socket_of(&mcp_arguments(socket)), socket_of(&serve));
    }

    #[test]
    fn the_driver_keeps_its_state_apart_and_reports_nothing() {
        let computer_use = ComputerUse::new(PathBuf::from("/data/computer-use"), &HashMap::new(), true);
        let variables: HashMap<String, String> = computer_use.driver_variables().into_iter().collect();
        assert_eq!(variables["CUA_DRIVER_RS_HOME"], "/data/computer-use/state");
        assert_eq!(variables["CUA_DRIVER_RS_TELEMETRY_ENABLED"], "false");
        assert_eq!(variables["CUA_DRIVER_RS_UPDATE_CHECK"], "false");
    }

    #[test]
    fn the_socket_folder_is_short_and_the_same_for_the_same_server() {
        let deep =
            Path::new("/Users/someone/.local/share/motile/worktrees/motile/0123abcd/apps/macos/build/dev/server");
        let runtime = Runtime(runtime_folder(&deep.join("computer-use")).unwrap());
        assert_eq!(runtime.0, runtime_folder(&deep.join("computer-use")).unwrap());
        let elsewhere = Runtime(runtime_folder(Path::new("/elsewhere/computer-use")).unwrap());
        assert_ne!(runtime.0, elsewhere.0);
        assert!(runtime.0.join("driver.sock").as_os_str().len() < 104, "{}", runtime.0.display());
    }

    #[test]
    fn a_driver_left_by_the_server_before_is_stopped_and_a_process_that_took_its_pid_is_not() {
        use std::os::unix::process::ExitStatusExt;
        let folder = tempfile::tempdir().unwrap();
        let sleep = Path::new("/bin/sleep");

        let mut left = std::process::Command::new(sleep).arg("30").spawn().unwrap();
        remember_driver(folder.path(), left.id(), sleep);
        stop_leftover_driver(folder.path(), None);
        assert_eq!(left.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert!(!folder.path().join(DRIVER_FILE).exists());

        let mut other = std::process::Command::new(sleep).arg("30").spawn().unwrap();
        remember_driver(folder.path(), other.id(), Path::new("/bin/cat"));
        stop_leftover_driver(folder.path(), None);
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn agents_on_a_server_without_a_desktop_are_told_where_their_apps_show() {
        let access = DriverAccess {
            command: PathBuf::from("/data/cua-driver"),
            arguments: Vec::new(),
            variables: Vec::new(),
            screen: Vec::new(),
            own_display: None,
        };
        assert!(instructions(&access).contains("instead of scripting clicks and keys yourself"));
        assert!(!instructions(&access).contains("display"));
        let own = DriverAccess { own_display: Some(":90".to_string()), ..access };
        assert!(instructions(&own).contains("display :90"));
    }

    #[tokio::test]
    async fn a_driver_that_starts_is_given_to_the_agents_until_computer_use_is_turned_off() {
        let folder = tempfile::tempdir().unwrap();
        let driver = folder.path().join("driver");
        std::fs::write(
            &driver,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --socket ] && socket=$2; shift; done\ntouch \"$socket\"\ncat > /dev/null\n",
        )
        .unwrap();
        std::fs::set_permissions(&driver, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let computer_use = ComputerUse::new(folder.path().join("computer-use"), &HashMap::new(), false);
        let mut changes = computer_use.changes();
        // SAFETY: no other test reads the stand-in.
        unsafe { std::env::set_var(STAND_IN, &driver) };
        computer_use.keep_running();
        assert_eq!(computer_use.access(), None);

        computer_use.set_enabled(true);
        let ready = changes.wait_for(|state| matches!(state, ComputerUseState::Ready { .. })).await.unwrap().clone();
        assert_eq!(ready, ComputerUseState::Ready { virtual_screen: false });
        let access = computer_use.access().unwrap();
        assert_eq!(access.command, driver);
        assert_eq!(access.arguments[..3], ["mcp", "--embedded", "--socket"]);

        computer_use.set_enabled(false);
        changes.wait_for(|state| *state == ComputerUseState::Off).await.unwrap();
        assert_eq!(computer_use.access(), None);
        assert_eq!(computer_use.info(), ComputerUseInfo { enabled: false, state: ComputerUseState::Off });

        computer_use.set_enabled(true);
        changes.wait_for(|state| matches!(state, ComputerUseState::Ready { .. })).await.unwrap();
        let again = computer_use.access().unwrap();
        assert_eq!((&again.command, &again.arguments), (&access.command, &access.arguments));
        assert_ne!(again, access, "the agents' servers reached the run that stopped, so they start again");
    }
}
