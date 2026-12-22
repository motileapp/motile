//! Computer use: Cua Driver (github.com/trycua/cua, MIT) lets the agents see and use the apps on the
//! server's screen. While it is on, the server runs one driver under its own program, so that macOS
//! asks for the server's permissions, and every agent started gets an MCP server that talks to it.

pub mod bots;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
mod release;

pub use bots::BotScreens;
#[cfg(target_os = "linux")]
pub use linux::OWN_SCREEN;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::wire::{ComputerUse as ComputerUseInfo, ComputerUseState, FullDiskAccess, PrivacyPane};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::watch;

/// The variables of the user's login the driver runs with.
#[cfg(unix)]
const KEPT_VARIABLES: [&str; 8] = ["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "SHELL"];
/// Those, and those every Windows program expects to find.
#[cfg(windows)]
const KEPT_VARIABLES: [&str; 14] = [
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SystemDrive",
    "WINDIR",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "COMSPEC",
    "ProgramData",
    "USERNAME",
    "HOME",
];

/// Windows names its variables in any case.
fn same_variable(name: &str, other: &str) -> bool {
    if cfg!(windows) { name.eq_ignore_ascii_case(other) } else { name == other }
}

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
/// How soon taking Full Disk Access away is noticed.
#[cfg(target_os = "macos")]
const FULL_DISK_ACCESS_RECHECKED_EVERY: Duration = Duration::from_secs(60);
/// What the driver last wrote to its error output, to say why it stopped.
const STDERR_KEPT: usize = 2000;
/// Numbers each run of the driver for the agents' MCP servers, which stop with the run they reach:
/// a new run changes what they are given, so they are started again.
const RUN_VARIABLE: &str = "MOTILE_DRIVER_RUN";
/// The driver last started and its program. The driver doesn't stop when its input ends, so the
/// server that takes this one's place on an update, or starts after it crashed, stops it.
const DRIVER_FILE: &str = "driver.pid";

/// What an agent's process is given to reach the driver.
#[derive(Clone, Debug, PartialEq)]
pub struct DriverAccess {
    /// The MCP server's command, arguments and environment.
    pub command: PathBuf,
    pub arguments: Vec<String>,
    pub variables: Vec<(String, String)>,
    /// What the agent's own process is given besides: the screen the apps it starts show on.
    pub screen: Vec<(String, String)>,
    /// The server's own screen, as `:N`, when it has no desktop the agents use.
    pub own_display: Option<String>,
    /// The server's address that passes a bot's calls on to the driver, in place of the command.
    pub through: Option<String>,
    /// The screen is the server's one, which a bot shares with the others one at a time.
    pub lent: bool,
    /// The driver lets the agents answer the system's dialogs.
    pub answers_dialogs: bool,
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
    answers_dialogs: watch::Sender<bool>,
    state: watch::Sender<ComputerUseState>,
    /// Kept here too, as the other macOS permission the server's program needs, for its agents.
    full_disk_access: watch::Sender<Option<FullDiskAccess>>,
    access: Mutex<Option<DriverAccess>>,
    runs: AtomicU64,
}

impl ComputerUse {
    pub fn new(folder: PathBuf, login: &HashMap<String, String>, enabled: bool, answers_dialogs: bool) -> Arc<Self> {
        let login = KEPT_VARIABLES
            .iter()
            .filter_map(|name| {
                let (_, value) = login.iter().find(|(kept, _)| same_variable(kept, name))?;
                Some((name.to_string(), value.clone()))
            })
            .collect();
        Arc::new(Self {
            folder,
            login,
            enabled: watch::Sender::new(enabled),
            answers_dialogs: watch::Sender::new(answers_dialogs),
            state: watch::Sender::new(ComputerUseState::Off),
            full_disk_access: watch::Sender::new(None),
            access: Mutex::new(None),
            runs: AtomicU64::new(0),
        })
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

    pub fn answers_dialogs(&self) -> bool {
        *self.answers_dialogs.borrow()
    }

    /// Starts the driver again, if it runs, to let the agents answer the system's dialogs or not.
    pub fn set_answers_dialogs(&self, answers: bool) {
        self.answers_dialogs.send_if_modified(|on| std::mem::replace(on, answers) != answers);
    }

    /// Changes whenever `info` would say something else.
    pub fn changes(&self) -> watch::Receiver<ComputerUseState> {
        self.state.subscribe()
    }

    /// None off a Mac, and until it was checked.
    pub fn full_disk_access(&self) -> Option<FullDiskAccess> {
        self.full_disk_access.borrow().clone()
    }

    pub fn full_disk_access_changes(&self) -> watch::Receiver<Option<FullDiskAccess>> {
        self.full_disk_access.subscribe()
    }

    /// What the agents started now are given, while the driver runs.
    pub fn access(&self) -> Option<DriverAccess> {
        self.access.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// The `PATH` of the user's login shell, where the screen's programs are found.
    #[cfg(target_os = "linux")]
    fn path(&self) -> &str {
        self.login.iter().find(|(name, _)| name == "PATH").map_or("/usr/bin:/bin", |(_, path)| path)
    }

    /// Runs the driver while computer use is on, and starts it again when it stops.
    pub fn keep_running(self: &Arc<Self>) {
        stop_leftover_driver(&self.folder);
        #[cfg(target_os = "macos")]
        if checks_permissions(stand_in()) {
            self.keep_full_disk_access_checked();
        }
        let this = self.clone();
        tokio::spawn(async move {
            let mut enabled = this.enabled.subscribe();
            let mut answers_dialogs = this.answers_dialogs.subscribe();
            loop {
                if !*enabled.borrow_and_update() {
                    this.state.send_replace(ComputerUseState::Off);
                    if enabled.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                this.state.send_replace(ComputerUseState::Starting);
                let answers = *answers_dialogs.borrow_and_update();
                // Turned off, or off and on again before this saw it: the driver starts over or stops.
                let ran = tokio::select! {
                    ran = this.run(answers) => ran,
                    _ = enabled.changed() => Ok(()),
                    _ = answers_dialogs.changed() => Ok(()),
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
            while linux::MissingPackages::find(self.path()).is_some() {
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
    async fn run(&self, answers_dialogs: bool) -> anyhow::Result<()> {
        let stand_in = std::env::var_os(STAND_IN).filter(|path| !path.is_empty()).map(PathBuf::from);
        let program = match &stand_in {
            Some(program) => program.clone(),
            None => release::install(&self.folder).await?,
        };
        #[cfg(target_os = "macos")]
        if checks_permissions(stand_in.is_some()) {
            self.wait_for_permissions().await?;
        }
        let kept = Runtime(runtime_folder(&self.folder)?);
        let runtime = &kept.0;
        let screen = self.screen(runtime, stand_in.is_some()).await?;
        let (screen_variables, own_display) = (screen.variables.clone(), screen.own_display.clone());

        let socket = endpoint(runtime);
        let _ = std::fs::remove_file(&socket);
        let driver_variables = self.driver_variables();
        let (command, before) = invocation(&program);
        let mut driver = crate::platform::command(&command);
        driver
            .args(&before)
            .args(serve_arguments(&socket, answers_dialogs))
            .env_clear()
            .envs(self.login.iter().cloned())
            .envs(screen_variables.iter().cloned())
            .envs(driver_variables.iter().cloned())
            // It stops when its input ends: when the server does, however it stops.
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let (mut driver, _group) = spawn(&mut driver).context("The computer use driver couldn't be started.")?;
        if let Some(pid) = driver.id() {
            remember_driver(&self.folder, pid, &command);
        }
        // Held apart, since waiting for the driver would close it.
        let _input = driver.stdin.take();
        let stderr = keep_stderr(&mut driver);
        if let Err(error) = wait_for_endpoint(&socket, &mut driver).await {
            let said = stderr.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            return Err(error.context(said.trim().to_string()));
        }
        let mut variables = self.login.clone();
        variables.extend(screen_variables.iter().cloned());
        variables.extend(driver_variables);
        let run = self.runs.fetch_add(1, Ordering::Relaxed) + 1;
        variables.push((RUN_VARIABLE.to_string(), run.to_string()));
        self.set_access(Some(DriverAccess {
            command,
            arguments: [before, mcp_arguments(&socket)].concat(),
            variables,
            screen: screen_variables,
            own_display: own_display.clone(),
            through: None,
            lent: false,
            answers_dialogs,
        }));
        self.state.send_replace(ComputerUseState::Ready { virtual_screen: own_display.is_some() });

        #[cfg(target_os = "macos")]
        let taken_away = async {
            if !checks_permissions(stand_in.is_some()) {
                return std::future::pending().await;
            }
            loop {
                tokio::time::sleep(PERMISSIONS_RECHECKED_EVERY).await;
                if macos::check().await.is_ok_and(|permissions| !permissions.granted()) {
                    return;
                }
            }
        };
        #[cfg(not(target_os = "macos"))]
        let taken_away = std::future::pending::<()>();
        tokio::select! {
            exited = driver.wait() => {
                let said = stderr.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                let status = exited.map_or_else(|error| error.to_string(), |status| status.to_string());
                bail!("The computer use driver stopped ({status}). {}", said.trim())
            }
            _ = taken_away => Ok(()),
        }
    }

    /// The screen the driver uses on Linux. On macOS the driver sees the apps as they are.
    #[cfg(target_os = "linux")]
    async fn screen(&self, runtime: &Path, stand_in: bool) -> anyhow::Result<Screen> {
        if stand_in {
            return Ok(Screen::default());
        }
        let screen = linux::screen(runtime, self.path()).await?;
        Ok(Screen { variables: screen.variables.clone(), own_display: screen.own_display.clone(), _kept: Some(screen) })
    }

    #[cfg(not(target_os = "linux"))]
    async fn screen(&self, _runtime: &Path, _stand_in: bool) -> anyhow::Result<Screen> {
        Ok(Screen::default())
    }

    /// Waits until the server has the macOS permissions, saying which it lacks meanwhile. macOS
    /// prompts for each once, the next once the first is granted.
    #[cfg(target_os = "macos")]
    async fn wait_for_permissions(&self) -> anyhow::Result<()> {
        let macos = macos::version();
        let mut asked = Vec::new();
        loop {
            let permissions = macos::check().await?;
            if permissions.granted() {
                return Ok(());
            }
            self.state.send_replace(ComputerUseState::NeedsPermissions {
                accessibility: !permissions.accessibility,
                screen_recording: !permissions.screen_recording,
                macos,
            });
            let lacking =
                if permissions.accessibility { PrivacyPane::ScreenRecording } else { PrivacyPane::Accessibility };
            if !asked.contains(&lacking) {
                asked.push(lacking);
                if let Err(error) = macos::ask(lacking).await {
                    tracing::warn!("couldn't ask for {}: {error:#}", lacking.name());
                }
            }
            tokio::time::sleep(PERMISSIONS_CHECKED_EVERY).await;
        }
    }

    /// Keeps whether the server's program has Full Disk Access current, while the server runs.
    #[cfg(target_os = "macos")]
    fn keep_full_disk_access_checked(self: &Arc<Self>) {
        let this = Arc::downgrade(self);
        let program = macos::program();
        tokio::spawn(async move {
            loop {
                let Some(kept) = this.upgrade() else { return };
                if let Ok(permissions) = macos::check().await {
                    let access = FullDiskAccess { granted: permissions.full_disk_access, program: program.clone() };
                    kept.full_disk_access.send_if_modified(|was| {
                        let changed = was.as_ref() != Some(&access);
                        *was = Some(access);
                        changed
                    });
                }
                let granted = kept.full_disk_access().is_some_and(|access| access.granted);
                drop(kept);
                let every = if granted { FULL_DISK_ACCESS_RECHECKED_EVERY } else { PERMISSIONS_CHECKED_EVERY };
                tokio::time::sleep(every).await;
            }
        });
    }

    /// Keeps the driver's state in the server's folder and its telemetry and update checks off:
    /// the server pins its version.
    fn driver_variables(&self) -> Vec<(String, String)> {
        self.driver_variables_in(&self.folder.join(STATE_FOLDER))
    }

    /// Those of a driver that keeps its state in `state`.
    fn driver_variables_in(&self, state: &Path) -> Vec<(String, String)> {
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

/// Opens `pane` of System Settings → Privacy & Security, on a Mac.
pub async fn open_privacy_settings(pane: PrivacyPane) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    return macos::open(pane).await;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pane;
        bail!("Only a Mac has these settings.")
    }
}

#[cfg(unix)]
fn stand_in() -> bool {
    std::env::var_os(STAND_IN).is_some_and(|path| !path.is_empty())
}

/// A stand-in driver has no permissions to check, unless they stand in too.
#[cfg(target_os = "macos")]
fn checks_permissions(stand_in: bool) -> bool {
    !stand_in || macos::stands_in()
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

/// Those that start the driver. One that lets the agents answer the system's dialogs runs
/// unrestricted, which lifts its refusal to reach them.
fn serve_arguments(socket: &Path, answers_dialogs: bool) -> Vec<String> {
    let socket = socket.display().to_string();
    let arguments = ["serve", "--embedded", "--parent-liveness-stdio", "--no-permissions-gate", "--socket", &socket];
    let mode: &[&str] = match answers_dialogs {
        true => &["--permission-mode", "unrestricted", "--dangerously-bypass-approvals"],
        false => &["--permission-mode", "standard"],
    };
    arguments.into_iter().chain(["--host-bundle-id", HOST_ID]).chain(mode.iter().copied()).map(String::from).collect()
}

fn mcp_arguments(socket: &Path) -> Vec<String> {
    let socket = socket.display().to_string();
    ["mcp", "--embedded", "--socket", &socket, "--host-bundle-id", HOST_ID].map(String::from).into()
}

fn remember_driver(folder: &Path, pid: u32, program: &Path) {
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::write(folder.join(DRIVER_FILE), format!("{pid}\n{}", program.display()));
}

/// Stops the driver a server before this one left running, if that process is still the driver.
fn stop_leftover_driver(folder: &Path) {
    let file = folder.join(DRIVER_FILE);
    let Ok(kept) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    let Some((pid, program)) = kept.split_once('\n') else { return };
    let Ok(pid) = pid.parse::<u32>() else { return };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let Ok(program) = crate::platform::canonicalize(program) else { return };
    kill_if_running(pid, &program);
}

#[cfg(unix)]
fn kill_if_running(pid: u32, program: &Path) {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return };
    let Some(running) = executable(pid).and_then(|path| crate::platform::canonicalize(path).ok()) else { return };
    if running != program {
        return;
    }
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

/// Ends the process with `TerminateProcess` when it still runs `program`.
#[cfg(windows)]
fn kill_if_running(pid: u32, program: &Path) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let pid = Pid::from_u32(pid);
    let Ok(mut system) = System::new() else { return };
    let refresh = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, refresh);
    let Some(process) = system.process(pid) else { return };
    let running = process.exe().and_then(|path| crate::platform::canonicalize(path).ok());
    let same = running.is_some_and(|running| running == program);
    if same {
        process.kill();
    }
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

#[cfg(target_os = "linux")]
fn executable(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The program to start for the driver, and the arguments before its own. A stand-in that is a
/// script runs under Python on Windows, which can't start a script by itself, as `python.exe`
/// directly, so that the process is the driver's.
fn invocation(program: &Path) -> (PathBuf, Vec<String>) {
    let runnable = program.extension().is_some_and(|extension| {
        ["exe", "cmd", "bat", "com"].iter().any(|runnable| extension.eq_ignore_ascii_case(runnable))
    });
    match cfg!(windows) && !runnable {
        true => {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let python = crate::platform::find_executable("python", std::env::split_paths(&path));
            (python.unwrap_or_else(|| PathBuf::from("python")), vec![program.display().to_string()])
        }
        false => (program.to_path_buf(), Vec::new()),
    }
}

/// Starts the driver. On Windows in a job of its own, which ends with it, so that the helpers it
/// starts end too.
#[cfg(unix)]
fn spawn(command: &mut Command) -> std::io::Result<(Child, ())> {
    Ok((command.spawn()?, ()))
}

#[cfg(windows)]
fn spawn(command: &mut Command) -> std::io::Result<(Child, crate::platform::Group)> {
    crate::platform::spawn_group(command)
}

/// Where the driver listens: a socket in `runtime` on Unix, and on Windows a named pipe that is
/// new for every start, named after `runtime`, so that a driver left running never answers for
/// the new one.
#[cfg(unix)]
fn endpoint(runtime: &Path) -> PathBuf {
    runtime.join("driver.sock")
}

#[cfg(windows)]
fn endpoint(runtime: &Path) -> PathBuf {
    static STARTS: AtomicU64 = AtomicU64::new(0);
    let start = STARTS.fetch_add(1, Ordering::Relaxed) + 1;
    let named = runtime.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    PathBuf::from(format!(r"\\.\pipe\{named}-{}-{start}", std::process::id()))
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
    let named = hex::encode(&sha2::Sha256::digest(folder.as_os_str().as_encoded_bytes())[..6]);
    let runtime = std::env::temp_dir().join(format!("motile-cua-{named}"));
    create_private(&runtime)?;
    Ok(runtime)
}

#[cfg(unix)]
fn create_private(runtime: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let _ = std::fs::DirBuilder::new().mode(0o700).create(runtime);
    let metadata = std::fs::metadata(runtime).context("The computer use driver has no folder for its socket.")?;
    if metadata.uid() != unsafe { libc::getuid() } || metadata.mode() & 0o077 != 0 {
        bail!("{} belongs to someone else.", runtime.display());
    }
    Ok(())
}

/// The user's own temporary folder, under their profile, keeps others out already.
#[cfg(windows)]
fn create_private(runtime: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(runtime).context("The computer use driver has no folder of its own.")
}

fn keep_stderr(driver: &mut Child) -> Arc<Mutex<String>> {
    let kept = Arc::new(Mutex::new(String::new()));
    let Some(mut stderr) = driver.stderr.take() else { return kept };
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

async fn wait_for_endpoint(endpoint: &Path, driver: &mut Child) -> anyhow::Result<()> {
    let started = tokio::time::Instant::now();
    while !listens(endpoint).await {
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

#[cfg(unix)]
async fn listens(socket: &Path) -> bool {
    socket.exists()
}

/// Whether the pipe is there, without taking one of its connections: waiting for it fails at once
/// with "not found" until the driver made it, and times out when every instance is busy.
#[cfg(windows)]
async fn listens(pipe: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_SEM_TIMEOUT, GetLastError};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    let name: Vec<u16> = pipe.as_os_str().encode_wide().chain([0]).collect();
    let waited = tokio::task::spawn_blocking(move || {
        let ready = unsafe { WaitNamedPipeW(name.as_ptr(), 1) } != 0;
        ready || unsafe { GetLastError() } == ERROR_SEM_TIMEOUT
    });
    waited.await.unwrap_or(false)
}

/// What an agent is told first that gets the driver's tools once it asks for them.
const ON_REQUEST: &str = "If the cua-driver tools aren't loaded yet, call the motile tool use_screen before your first \
     of them: they are yours from your next step on, for the rest of this thread. ";

/// What the agents are told while they have the driver, or get it `on_request`.
pub fn instructions(access: &DriverAccess, on_request: bool) -> String {
    let mut text = format!("\n\n{}", if on_request { ON_REQUEST } else { "" });
    text += "The cua-driver tools see and use the apps on the server's screen: their windows, buttons, menus and \
         text, read from each app's accessibility tree. Use them whenever a task needs an app's interface, instead of \
         scripting clicks and keys yourself (osascript, cliclick, xdotool) or any other computer use tool you have. \
         Shell commands and your other tools stay better for whatever doesn't need the interface. Their input goes to \
         the target window in the background, without raising it or taking focus: keep it that way, and pass \
         delivery_mode \"foreground\" only after a background action didn't land. Target windows by pid and window id, \
         never by what is frontmost. Other threads may use the same screen, and someone may be at it: leave it as you \
         found it, closing the windows you opened and no others.";
    match (&access.own_display, access.through.is_some()) {
        (Some(display), true) => {
            text += &format!(
                " You have a screen of your own, display {display}, which no other bot uses: apps you start from a \
                 shell show there, where the cua-driver tools see them."
            )
        }
        (Some(display), false) => {
            text += &format!(
                " This server has no desktop to use, so it has a screen of its own, display {display}: apps you start \
                 from a shell show there, where the cua-driver tools see them."
            )
        }
        (None, _) => {}
    }
    if access.answers_dialogs {
        text += &format!(" {}", answering_dialogs());
    }
    if access.lent {
        text += " The server lends its screen to one bot at a time, from your first cua-driver call to the end of your \
                 turn: a call waits while another bot has it, and says so when it waited too long. Then go on without \
                 the screen, or try again later.";
    }
    text
}

/// What the agents are told while they may answer the system's dialogs.
fn answering_dialogs() -> String {
    format!(
        "The owner of this server lets you answer the system's dialogs with the cua-driver tools: permission and \
         consent prompts, security and download warnings, firewall and password prompts and the like. Run a command \
         that may set one off in the background, so that you can answer the dialog while the command waits. When one \
         of yours holds up your work, answer it yourself instead of waiting for the user, but never guess a password \
         you weren't given: cancel that prompt and find another way, such as a token. Where you can, keep a dialog \
         from coming back: {KEEPING_DIALOGS_AWAY} Leave the dialogs of other work alone.{ALERTED_AFTER}"
    )
}

#[cfg(target_os = "macos")]
const KEEPING_DIALOGS_AWAY: &str = "allow a program through the firewall with \
     `/usr/libexec/ApplicationFirewall/socketfilterfw --add`, or remove a download's quarantine with \
     `xattr -dr com.apple.quarantine`.";
#[cfg(windows)]
const KEEPING_DIALOGS_AWAY: &str = "allow a program through the firewall with `netsh advfirewall`, or unblock a \
     download with `Unblock-File`. A UAC prompt shows on the secure desktop, out of your reach: leave it to the user.";
#[cfg(not(any(target_os = "macos", windows)))]
const KEEPING_DIALOGS_AWAY: &str =
    "allow the action with a polkit rule, or run it with `sudo` where that needs no password.";

/// Where the server watches for dialogs, and alerts the user of one left open.
#[cfg(any(target_os = "macos", windows))]
const ALERTED_AFTER: &str = " The user is alerted of a dialog only once it has been open a minute.";
#[cfg(not(any(target_os = "macos", windows)))]
const ALERTED_AFTER: &str = "";

/// What a process that was started before it got the driver is told with its next prompt: what
/// it would have been told as it started, and the screen its shell doesn't know of.
pub fn note(access: &DriverAccess) -> String {
    let mut text = format!("Computer use is on now. {}", instructions(access, false).trim_start());
    if !access.screen.is_empty() {
        let screen: Vec<String> = access.screen.iter().map(|(name, value)| format!("{name}={value}")).collect();
        text += &format!(" Your shell started without that screen: start apps with {}.", screen.join(" "));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_driver_runs_under_the_server_and_each_agent_reaches_it_through_its_socket() {
        let socket = Path::new("/tmp/motile-cua-1/driver.sock");
        let socket_of = |arguments: &[String]| {
            let at = arguments.iter().position(|argument| argument == "--socket");
            at.and_then(|at| arguments.get(at + 1)).cloned()
        };
        let serve = serve_arguments(socket, false);
        assert!(serve.iter().any(|argument| argument == "--parent-liveness-stdio"), "{serve:?}");
        assert_eq!(socket_of(&serve).as_deref(), Some("/tmp/motile-cua-1/driver.sock"));
        assert_eq!(socket_of(&mcp_arguments(socket)), socket_of(&serve));
    }

    #[test]
    fn a_driver_that_lets_the_agents_answer_dialogs_runs_unrestricted_and_says_it_was_allowed() {
        let mode_of = |arguments: &[String]| {
            let at = arguments.iter().position(|argument| argument == "--permission-mode");
            at.and_then(|at| arguments.get(at + 1)).cloned()
        };
        let standard = serve_arguments(Path::new("/tmp/driver.sock"), false);
        assert_eq!(mode_of(&standard).as_deref(), Some("standard"));
        assert!(!standard.iter().any(|argument| argument == "--dangerously-bypass-approvals"));
        let unrestricted = serve_arguments(Path::new("/tmp/driver.sock"), true);
        assert_eq!(mode_of(&unrestricted).as_deref(), Some("unrestricted"));
        assert!(unrestricted.iter().any(|argument| argument == "--dangerously-bypass-approvals"), "{unrestricted:?}");
    }

    #[test]
    fn the_driver_keeps_its_state_apart_and_reports_nothing() {
        let computer_use = ComputerUse::new(PathBuf::from("/data/computer-use"), &HashMap::new(), true, false);
        let variables: HashMap<String, String> = computer_use.driver_variables().into_iter().collect();
        assert_eq!(Path::new(&variables["CUA_DRIVER_RS_HOME"]), Path::new("/data/computer-use").join("state"));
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

    #[cfg(unix)]
    #[test]
    fn a_driver_left_by_the_server_before_is_stopped_and_a_process_that_took_its_pid_is_not() {
        use std::os::unix::process::ExitStatusExt;
        let folder = tempfile::tempdir().unwrap();
        let sleep = Path::new("/bin/sleep");

        let mut left = std::process::Command::new(sleep).arg("30").spawn().unwrap();
        remember_driver(folder.path(), left.id(), sleep);
        stop_leftover_driver(folder.path());
        assert_eq!(left.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert!(!folder.path().join(DRIVER_FILE).exists());

        let mut other = std::process::Command::new(sleep).arg("30").spawn().unwrap();
        remember_driver(folder.path(), other.id(), Path::new("/bin/cat"));
        stop_leftover_driver(folder.path());
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_driver_left_by_the_server_before_is_stopped_and_a_process_that_took_its_pid_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let waits =
            || std::process::Command::new(system.join("ping.exe")).args(["-n", "30", "127.0.0.1"]).spawn().unwrap();

        let mut left = waits();
        remember_driver(folder.path(), left.id(), &system.join("ping.exe"));
        stop_leftover_driver(folder.path());
        assert!(!left.wait().unwrap().success());
        assert!(!folder.path().join(DRIVER_FILE).exists());

        let mut other = waits();
        remember_driver(folder.path(), other.id(), &system.join("cmd.exe"));
        stop_leftover_driver(folder.path());
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn each_start_of_the_driver_listens_on_a_pipe_of_its_own() {
        let runtime = Path::new(r"C:\Users\me\AppData\Local\Temp\motile-cua-0123456789ab");
        let (first, second) = (endpoint(runtime), endpoint(runtime));
        assert!(first.to_string_lossy().starts_with(r"\\.\pipe\motile-cua-0123456789ab-"), "{}", first.display());
        assert_ne!(first, second);
        let (python, before) = invocation(Path::new(r"C:\repo\scripts\fake-cua-driver"));
        assert_eq!(python.file_stem().map(|stem| stem.to_ascii_lowercase()), Some("python".into()));
        assert_eq!(before, [r"C:\repo\scripts\fake-cua-driver"]);
        assert_eq!(invocation(Path::new(r"C:\cua\cua-driver.exe")).1, Vec::<String>::new());
    }

    #[test]
    fn agents_on_a_server_without_a_desktop_are_told_where_their_apps_show() {
        let access = DriverAccess {
            command: PathBuf::from("/data/cua-driver"),
            arguments: Vec::new(),
            variables: Vec::new(),
            screen: Vec::new(),
            own_display: None,
            through: None,
            lent: false,
            answers_dialogs: false,
        };
        assert!(instructions(&access, false).contains("instead of scripting clicks and keys yourself"));
        assert!(!instructions(&access, false).contains("display"));
        assert!(!instructions(&access, false).contains("answer the system's dialogs"));
        let own = DriverAccess { own_display: Some(":90".to_string()), ..access.clone() };
        assert!(instructions(&own, false).contains("display :90"));
        let answering = DriverAccess { answers_dialogs: true, ..access };
        assert!(instructions(&answering, false).contains("answer the system's dialogs"));
    }

    #[cfg(unix)]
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
        let computer_use = ComputerUse::new(folder.path().join("computer-use"), &HashMap::new(), false, false);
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
        assert!(!again.answers_dialogs);

        computer_use.set_answers_dialogs(true);
        let answering = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(access) = computer_use.access().filter(|access| access.answers_dialogs) {
                    return access;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        let answering = answering.await.expect("the driver started again to let the agents answer dialogs");
        assert_ne!(answering.variables, again.variables);
    }
}
