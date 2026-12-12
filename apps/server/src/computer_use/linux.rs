//! The screen the driver uses on Linux: the X11 desktop of the server's user when one is signed in,
//! or else one of the server's own, with Motile's wallpaper. A Wayland desktop gets one of the server's own too: its
//! screenshot prompt asks a service like the server on every capture, at a screen nobody watches.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use tokio::process::{Child, Command};

/// Set on whatever runs on the server's own screen, so it is never taken for a desktop.
pub const OWN_SCREEN: &str = "MOTILE_VIRTUAL_SCREEN";
/// What a desktop's processes say that the driver and the agents' apps need.
const DESKTOP_VARIABLES: [&str; 8] = [
    "DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "DESKTOP_SESSION",
];
/// The server's own screen's; the bots' own screens take `super::bots::DISPLAYS`.
const DISPLAYS: std::ops::RangeInclusive<u32> = 90..=99;
const SIZE: &str = "1920x1080x24";
const STARTS_WITHIN: Duration = Duration::from_secs(10);
/// Where at-spi2-core lets the session bus start the accessibility bus.
const ACCESSIBILITY_BUS: &str = "/usr/share/dbus-1/services/org.a11y.Bus.service";
/// What a screen of the server's own needs: each package's name, the program or file that says it
/// is there, and its name in apt.
const NEEDED: [(&str, &str, &str); 4] = [
    ("Xvfb", "Xvfb", "xvfb"),
    ("Openbox", "openbox", "openbox"),
    ("D-Bus", "dbus-daemon", "dbus"),
    ("AT-SPI", ACCESSIBILITY_BUS, "at-spi2-core"),
];

pub struct Screen {
    /// What the driver and the agents' processes are given to reach it.
    pub variables: Vec<(String, String)>,
    /// `:N` when it is the server's own.
    pub own_display: Option<String>,
    /// The display server, its session bus and its window manager, which stop with it.
    processes: Vec<Child>,
    /// The number of its own display, whose socket and lock a killed X server leaves behind.
    number: Option<u32>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        for process in &mut self.processes {
            let _ = process.start_kill();
        }
        let Some(number) = self.number else { return };
        let _ = std::fs::remove_file(socket_of(number));
        let _ = std::fs::remove_file(lock_of(number));
    }
}

pub async fn screen(runtime: &Path, path: &str) -> anyhow::Result<Screen> {
    if let Some(variables) = desktop() {
        return Ok(Screen { variables, own_display: None, processes: Vec::new(), number: None });
    }
    if let Some(missing) = MissingPackages::find(path) {
        return Err(missing.into());
    }
    let number = DISPLAYS.into_iter().find(|number| display_is_free(*number)).context("No display is free.")?;
    own_screen(number, runtime, path).await
}

/// The variables of a signed-in X11 desktop of this user: the server's own, when it was started
/// from one, or those of a process of the desktop's. A process with only a `DISPLAY`, like a browser
/// another program runs on an Xvfb of its own, is not a desktop's.
pub fn desktop() -> Option<Vec<(String, String)>> {
    let own: HashMap<String, String> = std::env::vars().collect();
    std::iter::once(own).chain(processes_of_this_user()).find_map(|variables| desktop_of(&variables, x11_display_runs))
}

fn desktop_of(variables: &HashMap<String, String>, runs: impl Fn(&str) -> bool) -> Option<Vec<(String, String)>> {
    if variables.contains_key(OWN_SCREEN) || variables.contains_key("WAYLAND_DISPLAY") {
        return None;
    }
    if variables.get("XDG_SESSION_TYPE").is_some_and(|kind| kind == "wayland") {
        return None;
    }
    let session = variables.get("XDG_SESSION_TYPE").is_some_and(|kind| kind == "x11")
        || ["XDG_CURRENT_DESKTOP", "DESKTOP_SESSION"].iter().any(|name| variables.contains_key(*name));
    let display = variables.get("DISPLAY")?;
    if !session || !runs(display) {
        return None;
    }
    let taken = DESKTOP_VARIABLES.iter().filter_map(|name| Some((name.to_string(), variables.get(*name)?.clone())));
    Some(taken.collect())
}

/// Whether `display` is a local X server that is up: `:0` has its socket at `/tmp/.X11-unix/X0`.
fn x11_display_runs(display: &str) -> bool {
    let Some(number) = display.strip_prefix(':').and_then(|rest| rest.split('.').next()) else { return false };
    Path::new(&format!("/tmp/.X11-unix/X{number}")).exists()
}

fn processes_of_this_user() -> impl Iterator<Item = HashMap<String, String>> {
    let uid = unsafe { libc::getuid() };
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    entries.filter(move |entry| entry.metadata().is_ok_and(|metadata| metadata.uid() == uid)).filter_map(|entry| {
        let environ = std::fs::read(entry.path().join("environ")).ok()?;
        Some(parse_environ(&environ))
    })
}

fn parse_environ(bytes: &[u8]) -> HashMap<String, String> {
    let pairs = bytes.split(|byte| *byte == 0).filter_map(|pair| {
        let (name, value) = std::str::from_utf8(pair).ok()?.split_once('=')?;
        Some((name.to_string(), value.to_string()))
    });
    pairs.collect()
}

/// What reaches a screen of the server's own on display `number`, whose session bus is in `runtime`.
pub fn own_variables(number: u32, runtime: &Path) -> Vec<(String, String)> {
    let address = format!("unix:path={}", runtime.join("bus").display());
    vec![
        ("DISPLAY".to_string(), format!(":{number}")),
        ("DBUS_SESSION_BUS_ADDRESS".to_string(), address),
        ("XDG_SESSION_TYPE".to_string(), "x11".to_string()),
        // Qt apps only say what they show to an accessibility bus they were told about.
        ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON".to_string(), "1".to_string()),
        (OWN_SCREEN.to_string(), "1".to_string()),
    ]
}

/// An X server of the server's own on display `number`, with a session bus for the accessibility
/// bus to start on and a window manager to raise and focus windows.
pub async fn own_screen(number: u32, runtime: &Path, path: &str) -> anyhow::Result<Screen> {
    if let Some(missing) = MissingPackages::find(path) {
        return Err(missing.into());
    }
    let display = format!(":{number}");
    let bus = runtime.join("bus");
    let _ = std::fs::remove_file(&bus);
    let address = format!("unix:path={}", bus.display());
    let variables = own_variables(number, runtime);
    // Made first, so that a screen that fails as it starts stops and leaves its display free.
    let mut screen =
        Screen { variables, own_display: Some(display.clone()), processes: Vec::new(), number: Some(number) };
    let processes = &mut screen.processes;
    let server = ["-screen", "0", SIZE, "-nolisten", "tcp"];
    processes.push(start("Xvfb", std::iter::once(display.as_str()).chain(server), path, &[])?);
    wait_for(&socket_of(number), &mut processes[0]).await?;
    let session = ["--session", "--nofork", "--nopidfile"];
    let bus_argument = format!("--address={address}");
    processes.push(start("dbus-daemon", session.into_iter().chain([bus_argument.as_str()]), path, &[])?);
    wait_for(&bus, &mut processes[1]).await?;
    processes.push(start("openbox", std::iter::empty(), path, &screen.variables)?);
    let painted = display.clone();
    if let Ok(Err(error)) = tokio::task::spawn_blocking(move || crate::screen::wallpaper::paint(&painted)).await {
        tracing::warn!("The screen's wallpaper wasn't set: {error:#}");
    }
    let accessible = ["set", "org.gnome.desktop.interface", "toolkit-accessibility", "true"];
    let set =
        Command::new("gsettings").args(accessible).envs(screen.variables.clone()).env("PATH", path).status().await;
    if !set.is_ok_and(|status| status.success()) {
        // GTK apps then need to be told by their environment.
        screen.variables.push(("GTK_MODULES".to_string(), "gail:atk-bridge".to_string()));
    }
    Ok(screen)
}

pub fn display_is_free(number: u32) -> bool {
    !socket_of(number).exists() && !lock_of(number).exists()
}

fn socket_of(number: u32) -> PathBuf {
    PathBuf::from(format!("/tmp/.X11-unix/X{number}"))
}

fn lock_of(number: u32) -> PathBuf {
    PathBuf::from(format!("/tmp/.X{number}-lock"))
}

/// The packages a screen of the server's own lacks.
#[derive(Debug, Clone, PartialEq)]
pub struct MissingPackages {
    pub names: Vec<String>,
    apt: Vec<&'static str>,
    path: String,
}

impl std::fmt::Display for MissingPackages {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "This server has no desktop, so it needs {} for a screen of its own.", listed(&self.names))
    }
}

impl std::error::Error for MissingPackages {}

impl MissingPackages {
    pub fn find(path: &str) -> Option<Self> {
        let missing: Vec<_> =
            NEEDED
                .into_iter()
                .filter(|(_, found_by, _)| {
                    if found_by.starts_with('/') { !Path::new(found_by).exists() } else { !on_path(found_by, path) }
                })
                .collect();
        if missing.is_empty() {
            return None;
        }
        Some(Self {
            names: missing.iter().map(|(name, _, _)| name.to_string()).collect(),
            apt: missing.iter().map(|(_, _, package)| *package).collect(),
            path: path.to_string(),
        })
    }

    fn has_apt(&self) -> bool {
        on_path("apt-get", &self.path)
    }

    /// The command that installs them by hand, where apt does.
    pub fn command(&self) -> Option<String> {
        self.has_apt().then(|| format!("sudo apt install {}", self.apt.join(" ")))
    }
}

/// "A", "A and B", "A, B and C".
pub fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn on_path(program: &str, path: &str) -> bool {
    std::env::split_paths(path).any(|folder| folder.join(program).is_file())
}

/// Starts `program`, which stops when the server does, however it stops.
fn start<'a>(
    program: &str,
    arguments: impl IntoIterator<Item = &'a str>,
    path: &str,
    variables: &[(String, String)],
) -> anyhow::Result<Child> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env("PATH", path)
        .envs(variables.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    command.spawn().with_context(|| format!("{program} couldn't be started."))
}

async fn wait_for(socket: &Path, process: &mut Child) -> anyhow::Result<()> {
    let started = tokio::time::Instant::now();
    while !socket.exists() {
        if let Ok(Some(status)) = process.try_wait() {
            bail!("The server's screen stopped as it started ({status}).");
        }
        if started.elapsed() > STARTS_WITHIN {
            bail!("The server's screen didn't start.");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    #[test]
    fn an_x11_desktop_that_runs_is_used_with_what_its_apps_need() {
        let session = variables(&[
            ("DISPLAY", ":0"),
            ("XAUTHORITY", "/run/user/1000/gdm/Xauthority"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_SESSION_TYPE", "x11"),
            ("HOME", "/home/ann"),
        ]);
        let found = desktop_of(&session, |display| display == ":0").unwrap();
        assert!(found.contains(&("DISPLAY".to_string(), ":0".to_string())));
        assert!(found.contains(&("DBUS_SESSION_BUS_ADDRESS".to_string(), "unix:path=/run/user/1000/bus".to_string())));
        assert!(!found.iter().any(|(name, _)| name == "HOME"));
        assert_eq!(desktop_of(&session, |_| false), None);
    }

    #[test]
    fn wayland_desktops_and_the_servers_own_screen_are_not_used_as_desktops() {
        let wayland = variables(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")]);
        let said_wayland = variables(&[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "wayland")]);
        let own = variables(&[("DISPLAY", ":90"), (OWN_SCREEN, "1")]);
        for variables in [wayland, said_wayland, own] {
            assert_eq!(desktop_of(&variables, |_| true), None);
        }
        assert_eq!(desktop_of(&variables(&[("HOME", "/home/ann")]), |_| true), None);
    }

    #[test]
    fn missing_packages_are_named_and_installed_with_apt() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().display().to_string();
        let missing = MissingPackages::find(&path).unwrap();
        assert!(missing.names.starts_with(&["Xvfb".to_string(), "Openbox".to_string(), "D-Bus".to_string()]));
        assert_eq!(missing.command(), None, "without apt it can't say how");
        for program in ["apt-get", "Xvfb", "dbus-daemon"] {
            std::fs::write(folder.path().join(program), "").unwrap();
        }
        let missing = MissingPackages::find(&path).unwrap();
        assert_eq!(missing.names[0], "Openbox");
        assert!(missing.command().unwrap().starts_with("sudo apt install openbox"));
        assert_eq!(listed(&["A".into(), "B".into(), "C".into()]), "A, B and C");
    }

    #[test]
    fn a_display_without_a_signed_in_session_is_not_a_desktop() {
        assert_eq!(desktop_of(&variables(&[("DISPLAY", ":121")]), |_| true), None);
        let desktop = variables(&[("DISPLAY", ":1"), ("XDG_CURRENT_DESKTOP", "XFCE")]);
        assert!(desktop_of(&desktop, |_| true).is_some());
    }

    #[test]
    fn a_processs_environment_is_read_as_its_variables() {
        let read = parse_environ(b"DISPLAY=:1\0EMPTY=\0A=b=c\0broken\0");
        assert_eq!(read.get("DISPLAY").map(String::as_str), Some(":1"));
        assert_eq!(read.get("EMPTY").map(String::as_str), Some(""));
        assert_eq!(read.get("A").map(String::as_str), Some("b=c"));
        assert_eq!(read.len(), 3);
    }
}
