//! What the settings say of a server's computer use and of the macOS permissions its program
//! lacks, and what the Screen tab of a server says it takes to show its screen.

use motile_protocol::screen::{ScreenInfo, ScreenState};
use motile_protocol::wire::{ComputerUse, ComputerUseState, FullDiskAccess, PrivacyPane};
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ComputerUseView {
    pub enabled: bool,
    /// What it needs before the agents can use it, to show under the server's name.
    pub problem: Option<String>,
    /// The button that opens the page the problem names, on the server.
    pub opens: Option<OpenSettings>,
}

/// A button that has a Mac server open a page of System Settings, for whoever is at it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct OpenSettings {
    pub pane: PrivacyPane,
    pub label: String,
}

impl OpenSettings {
    fn new(pane: PrivacyPane, server_name: &str) -> Self {
        Self { pane, label: format!("Open on {server_name}") }
    }
}

/// None for a server that can't give its agents its screen.
pub fn view(computer_use: Option<&ComputerUse>, server_name: &str) -> Option<ComputerUseView> {
    let computer_use = computer_use?;
    let mut opens = None;
    let problem = match &computer_use.state {
        &ComputerUseState::NeedsPermissions { accessibility, screen_recording, macos } => {
            opens = first_pane(accessibility, screen_recording, macos).map(|pane| OpenSettings::new(pane, server_name));
            let needed = needed(accessibility, screen_recording, macos);
            Some(format!("Allow motile in {needed}"))
        }
        ComputerUseState::NeedsPackages { packages, command } => Some(match command {
            Some(command) => format!("{server_name} needs {} for a screen of its own: {command}", listed(packages)),
            None => format!("{server_name} needs {} for a screen of its own", listed(packages)),
        }),
        ComputerUseState::Failed { message } => Some(message.clone()),
        _ => None,
    };
    Some(ComputerUseView { enabled: computer_use.enabled, problem, opens })
}

/// What a Mac server says while its program lacks Full Disk Access, which macOS can't prompt for.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FullDiskAccessView {
    pub message: String,
    pub opens: OpenSettings,
}

/// None unless the server is a Mac whose program lacks it.
pub fn full_disk_access(access: Option<&FullDiskAccess>, server_name: &str) -> Option<FullDiskAccessView> {
    let access = access.filter(|access| !access.granted)?;
    let program = &access.program;
    Some(FullDiskAccessView {
        message: format!("For Mail and other apps' data. Click +, press ⌘⇧G and add {program}."),
        opens: OpenSettings::new(PrivacyPane::FullDiskAccess, server_name),
    })
}

/// The pages a Mac lacks, as its macOS names them: Accessibility became Device Control and Data
/// Access in macOS 27.
fn needed(accessibility: bool, screen_recording: bool, macos: u32) -> String {
    let control = if macos >= 27 { "Device Control and Data Access" } else { "Accessibility" };
    match (accessibility, screen_recording) {
        (true, true) => format!("{control} and Screen Recording"),
        (true, false) => control.to_string(),
        _ => "Screen Recording".to_string(),
    }
}

/// The page to open first, on a server that can open it.
fn first_pane(accessibility: bool, screen_recording: bool, macos: u32) -> Option<PrivacyPane> {
    if macos == 0 {
        return None;
    }
    match (accessibility, screen_recording) {
        (true, _) => Some(PrivacyPane::Accessibility),
        (false, true) => Some(PrivacyPane::ScreenRecording),
        (false, false) => None,
    }
}

/// What the Screen tab shows in place of the picture.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ScreenSetupView {
    pub message: String,
    /// What to run on the server, in a box to copy.
    pub command: Option<String>,
    /// The button that turns computer use on shows.
    pub turns_on: bool,
    /// Its screen is on its way: a spinner shows.
    pub starting: bool,
    /// The button that opens the page the message names, on the server.
    pub opens: Option<OpenSettings>,
}

/// None unless the server lacks the macOS permissions its screen needs, or has no desktop, so its
/// screen is the one computer use gives its agents.
pub fn screen_setup(
    screen: Option<&ScreenInfo>,
    computer_use: Option<&ComputerUse>,
    name: &str,
) -> Option<ScreenSetupView> {
    let shown =
        |message: String| ScreenSetupView { message, command: None, turns_on: false, starting: false, opens: None };
    let message = match screen.map(|screen| &screen.state) {
        Some(&ScreenState::NeedsPermissions { accessibility, screen_recording, macos }) => {
            return Some(ScreenSetupView {
                opens: first_pane(accessibility, screen_recording, macos).map(|pane| OpenSettings::new(pane, name)),
                ..shown(format!(
                    "Allow motile in {} to see {name}'s screen.",
                    needed(accessibility, screen_recording, macos)
                ))
            });
        }
        Some(ScreenState::Unavailable { message, no_desktop: true }) => message,
        _ => return None,
    };
    let Some(computer_use) = computer_use.filter(|computer_use| computer_use.enabled) else {
        return Some(ScreenSetupView {
            turns_on: true,
            ..shown(format!(
                "{name} has no desktop. Turn on computer use to give its agents a screen of their own, and watch it here."
            ))
        });
    };
    Some(match &computer_use.state {
        ComputerUseState::Off | ComputerUseState::Starting | ComputerUseState::Ready { .. } => {
            ScreenSetupView { starting: true, ..shown(format!("Starting {name}'s screen")) }
        }
        ComputerUseState::NeedsPackages { packages, command: Some(command) } => ScreenSetupView {
            command: Some(command.clone()),
            ..shown(format!(
                "{name} has no desktop, so it needs {} for a screen of its own. Run this on {name}, and the screen starts by itself.",
                listed(packages)
            ))
        },
        ComputerUseState::NeedsPackages { packages, command: None } => shown(format!(
            "{name} has no desktop, so it needs {} for a screen of its own. Install them on {name}, and the screen starts by itself.",
            listed(packages)
        )),
        ComputerUseState::Failed { message } => shown(message.clone()),
        ComputerUseState::NeedsPermissions { .. } | ComputerUseState::Other => shown(message.clone()),
    })
}

/// "A", "A and B", "A, B and C".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(state: ComputerUseState) -> Option<String> {
        view(Some(&ComputerUse { enabled: true, state }), "ymini").unwrap().problem
    }

    fn lacking(accessibility: bool, screen_recording: bool, macos: u32) -> ComputerUseView {
        let state = ComputerUseState::NeedsPermissions { accessibility, screen_recording, macos };
        view(Some(&ComputerUse { enabled: true, state }), "ymini").unwrap()
    }

    #[test]
    fn a_server_that_lacks_permissions_says_which_to_grant_where_its_macos_puts_them() {
        let both = lacking(true, true, 27);
        assert_eq!(both.problem.unwrap(), "Allow motile in Device Control and Data Access and Screen Recording");
        assert_eq!(both.opens, Some(OpenSettings { pane: PrivacyPane::Accessibility, label: "Open on ymini".into() }));
        let before = lacking(true, false, 26);
        assert_eq!(before.problem.unwrap(), "Allow motile in Accessibility");
        let one = lacking(false, true, 27);
        assert_eq!(one.problem.unwrap(), "Allow motile in Screen Recording");
        assert_eq!(one.opens.unwrap().pane, PrivacyPane::ScreenRecording);
        let old_server = lacking(true, true, 0);
        assert_eq!(old_server.problem.unwrap(), "Allow motile in Accessibility and Screen Recording");
        assert_eq!(old_server.opens, None, "it can't open the page");
    }

    #[test]
    fn a_server_without_full_disk_access_says_what_to_add() {
        let lacking = FullDiskAccess { granted: false, program: "~/.local/bin/motile".into() };
        let view = full_disk_access(Some(&lacking), "ymini").unwrap();
        assert_eq!(view.message, "For Mail and other apps' data. Click +, press ⌘⇧G and add ~/.local/bin/motile.");
        assert_eq!(view.opens.pane, PrivacyPane::FullDiskAccess);
        let granted = FullDiskAccess { granted: true, ..lacking };
        assert_eq!(full_disk_access(Some(&granted), "ymini"), None);
        assert_eq!(full_disk_access(None, "vibe"), None);
    }

    #[test]
    fn a_screen_that_lacks_permissions_says_which_and_opens_the_page() {
        let screen = ScreenInfo {
            state: ScreenState::NeedsPermissions { accessibility: false, screen_recording: true, macos: 27 },
        };
        let setup = screen_setup(Some(&screen), None, "ymini").unwrap();
        assert_eq!(setup.message, "Allow motile in Screen Recording to see ymini's screen.");
        assert_eq!(setup.opens.unwrap().pane, PrivacyPane::ScreenRecording);
        assert!(!setup.turns_on && !setup.starting);
    }

    fn no_desktop() -> ScreenInfo {
        ScreenInfo { state: ScreenState::Unavailable { message: "No desktop.".into(), no_desktop: true } }
    }

    fn setup(enabled: bool, state: ComputerUseState) -> ScreenSetupView {
        screen_setup(Some(&no_desktop()), Some(&ComputerUse { enabled, state }), "vibe").unwrap()
    }

    #[test]
    fn a_server_without_a_desktop_says_what_its_screen_takes() {
        let off = setup(false, ComputerUseState::Off);
        assert!(off.turns_on && off.message.contains("Turn on computer use"));
        assert!(setup(true, ComputerUseState::Starting).starting);
        let packages = vec!["Openbox".to_string(), "AT-SPI".to_string()];
        let command = Some("sudo apt install openbox at-spi2-core".to_string());
        let needs =
            setup(true, ComputerUseState::NeedsPackages { packages: packages.clone(), command: command.clone() });
        assert_eq!(needs.command, command);
        assert!(needs.message.starts_with("vibe has no desktop, so it needs Openbox and AT-SPI"));
        assert!(!needs.turns_on && !needs.starting);
        let failed = setup(true, ComputerUseState::Failed { message: "No display is free.".into() });
        assert_eq!(failed.message, "No display is free.");
        let ready = ScreenInfo { state: ScreenState::Ready { lock_screen: false } };
        assert_eq!(screen_setup(Some(&ready), None, "vibe"), None);
    }

    #[test]
    fn only_what_needs_fixing_is_said() {
        let failed = ComputerUseState::Failed { message: "No display is free.".into() };
        assert_eq!(problem(failed).as_deref(), Some("No display is free."));
        for state in
            [ComputerUseState::Off, ComputerUseState::Starting, ComputerUseState::Ready { virtual_screen: true }]
        {
            assert_eq!(problem(state), None);
        }
        assert_eq!(view(None, "old"), None);
    }
}
