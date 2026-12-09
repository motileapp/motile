//! The macOS permissions the server's program needs: Accessibility and Screen Recording for the
//! driver, which runs under it, and Full Disk Access for the agents. They are the program's, which
//! survive its updates since they belong to its signature. macOS keeps a process's answer once it
//! has asked, so a new process of the program asks each time, and asks macOS to prompt for them.

use anyhow::Context;
use motile_protocol::wire::PrivacyPane;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use serde::{Deserialize, Serialize};

pub const SUBCOMMAND: &str = "computer-use-permissions";
/// Names a file of `Permissions` that stands in for what macOS answers, for the dev apps. Without
/// the file every one is granted. Empty is the same as unset.
const STAND_IN: &str = "MOTILE_PERMISSIONS_STAND_IN";
/// A file only Full Disk Access opens. The user's own TCC.db is gone in macOS 27.
const ONLY_WITH_FULL_DISK_ACCESS: &str = "/Library/Application Support/com.apple.TCC/TCC.db";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Permissions {
    pub accessibility: bool,
    pub screen_recording: bool,
    #[serde(default)]
    pub full_disk_access: bool,
}

impl Permissions {
    /// Those the driver needs.
    pub fn granted(&self) -> bool {
        self.accessibility && self.screen_recording
    }
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const std::ffi::c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: &'static CFString;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// What `SUBCOMMAND` does: has macOS prompt for `asked` when this process lacks it, and prints
/// this process's permissions, which are those of the program that started it when that is the
/// server's.
pub fn print(asked: Option<PrivacyPane>) {
    match asked {
        Some(PrivacyPane::Accessibility) => unsafe {
            let options = CFDictionary::<CFString, CFBoolean>::from_slices(
                &[kAXTrustedCheckOptionPrompt],
                &[CFBoolean::new(true)],
            );
            AXIsProcessTrustedWithOptions((&*options as *const CFDictionary<CFString, CFBoolean>).cast());
        },
        Some(PrivacyPane::ScreenRecording) if unsafe { !CGPreflightScreenCaptureAccess() } => unsafe {
            CGRequestScreenCaptureAccess();
        },
        _ => {}
    }
    let permissions = unsafe {
        Permissions {
            accessibility: AXIsProcessTrusted(),
            screen_recording: CGPreflightScreenCaptureAccess(),
            full_disk_access: std::fs::File::open(ONLY_WITH_FULL_DISK_ACCESS).is_ok(),
        }
    };
    println!("{}", serde_json::to_string(&permissions).unwrap_or_default());
}

/// The server's permissions now, asked by a process of its own program.
pub async fn check() -> anyhow::Result<Permissions> {
    run(None).await
}

/// Has macOS prompt the user for `pane`, which it does only for Accessibility and Screen
/// Recording, and only while the server lacks it. Returns the permissions after.
pub async fn ask(pane: PrivacyPane) -> anyhow::Result<Permissions> {
    run(Some(pane)).await
}

async fn run(asked: Option<PrivacyPane>) -> anyhow::Result<Permissions> {
    if let Some(file) = stand_in() {
        let granted = Permissions { accessibility: true, screen_recording: true, full_disk_access: true };
        return Ok(std::fs::read(file).ok().and_then(|kept| serde_json::from_slice(&kept).ok()).unwrap_or(granted));
    }
    let program = std::env::current_exe()?;
    let mut command = tokio::process::Command::new(program);
    command.arg(SUBCOMMAND).kill_on_drop(true);
    if let Some(pane) = asked {
        command.args(["--ask", pane.name()]);
    }
    let output = command.output().await?;
    serde_json::from_slice(&output.stdout).context("The server couldn't tell which permissions it has.")
}

/// Whether a file stands in for what macOS answers.
pub fn stands_in() -> bool {
    stand_in().is_some()
}

fn stand_in() -> Option<std::ffi::OsString> {
    std::env::var_os(STAND_IN).filter(|file| !file.is_empty())
}

/// Opens `pane` of System Settings → Privacy & Security, for whoever is at the server.
pub async fn open(pane: PrivacyPane) -> anyhow::Result<()> {
    let opened = tokio::process::Command::new("/usr/bin/open").arg(settings_url(pane)).status().await?;
    anyhow::ensure!(opened.success(), "System Settings couldn't be opened on this server.");
    Ok(())
}

fn settings_url(pane: PrivacyPane) -> String {
    let anchor = match pane {
        PrivacyPane::Accessibility => "Privacy_Accessibility",
        PrivacyPane::ScreenRecording => "Privacy_ScreenCapture",
        PrivacyPane::FullDiskAccess => "Privacy_AllFiles",
    };
    format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?{anchor}")
}

/// The major version of this Mac's macOS, as 27, which names the pages the permissions are on.
pub fn version() -> u32 {
    let version = sysinfo::System::os_version().unwrap_or_default();
    version.split('.').next().and_then(|major| major.parse().ok()).unwrap_or(0)
}

/// The server's program as the user finds it in a file dialog, with `~` for the home folder.
pub fn program() -> String {
    let Ok(program) = std::env::current_exe() else { return "motile".to_string() };
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|home| program.strip_prefix(home).ok()) {
        Some(inside) => format!("~/{}", inside.display()),
        None => program.display().to_string(),
    }
}
