//! The system dialogs on the server's screen, such as the keychain asking for a password. A command
//! that set one off waits until someone answers it, which an agent can only try with the computer use
//! driver while the server lets it. The threads whose agents ran commands as one opened, and their
//! users, are told, until it closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use motile_protocol::now;
use motile_protocol::wire::{Area, Dialog, DialogKind};

use crate::hub::Hub;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

const EVERY: Duration = Duration::from_secs(2);
/// In the stand-in screen's folder, a dialog that says what the file holds while it exists.
pub const STAND_IN_DIALOG: &str = "dialog";
/// Where the stand-in's dialog is on its screen.
pub const STAND_IN_AREA: Area = Area { x: 0.36, y: 0.3, width: 0.28, height: 0.3 };

/// A dialog's window on the screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Window {
    pub id: u32,
    pub kind: DialogKind,
    pub area: Area,
}

/// Looks for dialogs every few seconds, and tells the hub of those that open and close.
pub fn keep_watching(hub: &Arc<Hub>, stand_in: Option<PathBuf>) {
    let hub = Arc::downgrade(hub);
    #[cfg(target_os = "macos")]
    if stand_in.is_none() {
        tokio::task::spawn_blocking(macos::warm_up);
    }
    tokio::spawn(async move {
        let mut open: HashMap<u32, String> = HashMap::new();
        loop {
            if !watch_once(&hub, stand_in.as_deref(), &mut open).await {
                return;
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// `false` once the hub is gone.
async fn watch_once(hub: &Weak<Hub>, stand_in: Option<&Path>, open: &mut HashMap<u32, String>) -> bool {
    let folder = stand_in.map(Path::to_path_buf);
    let windows = tokio::task::spawn_blocking(move || windows(folder.as_deref())).await.unwrap_or_default();
    let Some(hub) = hub.upgrade() else { return false };
    let closed: Vec<u32> = open.keys().filter(|id| !windows.iter().any(|window| window.id == **id)).copied().collect();
    for id in closed {
        if let Some(dialog_id) = open.remove(&id) {
            hub.dialog_closed(&dialog_id).await;
        }
    }
    let opened: Vec<Window> = windows.into_iter().filter(|window| !open.contains_key(&window.id)).collect();
    for window in opened {
        let folder = stand_in.map(Path::to_path_buf);
        let id = window.id;
        let text = tokio::task::spawn_blocking(move || text(folder.as_deref(), id)).await.ok().flatten();
        let dialog =
            Dialog { id: uuid::Uuid::new_v4().to_string(), kind: window.kind, text, area: window.area, at: now() };
        open.insert(window.id, dialog.id.clone());
        hub.dialog_opened(dialog).await;
    }
    true
}

fn windows(stand_in: Option<&Path>) -> Vec<Window> {
    if let Some(folder) = stand_in {
        let open = folder.join(STAND_IN_DIALOG).exists();
        return open.then_some(Window { id: 1, kind: DialogKind::Password, area: STAND_IN_AREA }).into_iter().collect();
    }
    #[cfg(target_os = "macos")]
    return macos::windows();
    #[cfg(windows)]
    return self::windows::windows();
    #[cfg(not(any(target_os = "macos", windows)))]
    Vec::new()
}

/// What the dialog says, read off the screen.
fn text(stand_in: Option<&Path>, window: u32) -> Option<String> {
    if let Some(folder) = stand_in {
        let text = std::fs::read_to_string(folder.join(STAND_IN_DIALOG)).ok()?;
        return Some(text.trim().to_string()).filter(|text| !text.is_empty());
    }
    #[cfg(target_os = "macos")]
    return macos::text(window).map(|lines| said(&lines)).filter(|text| !text.is_empty());
    #[cfg(windows)]
    return self::windows::text(window).map(|lines| said(&lines)).filter(|text| !text.is_empty());
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;
        None
    }
}

/// The dialog's sentences, without its buttons and fields: the lines up to the first of a few words
/// that doesn't end a sentence, once one has ended.
pub fn said(lines: &[String]) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for line in lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty()) {
        let ends = line.ends_with(['.', '?', '!', ':']);
        let short = line.split_whitespace().count() <= 3;
        if short && !ends && kept.iter().any(|kept| kept.ends_with(['.', '?', '!'])) {
            break;
        }
        if line.ends_with(':') && short {
            continue;
        }
        kept.push(line);
    }
    kept.join(" ")
}

/// The name of the program a dialog says asks, as in "swift-package wants to use your confidential
/// information" or "Allow administrator access for a script started by “Terminal”?".
pub fn asker(text: &str) -> Option<String> {
    if let Some((name, _)) = text.split_once(" wants to ") {
        return Some(name.trim().to_string()).filter(|name| !name.is_empty() && !name.contains(' '));
    }
    let quoted = text.split(['“', '"']).nth(1)?;
    let name = quoted.split(['”', '"']).next()?.trim();
    Some(name.to_string()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn keeps_what_a_dialog_says_without_its_buttons() {
        let keychain = lines(
            "security wants to use your confidential\ninformation stored in \"github.com\" in\nyour keychain.\nTo allow this, enter the \"login\" keychain password.\nPassword:\nAlways Allow\nDeny\nAllow",
        );
        assert_eq!(
            said(&keychain),
            "security wants to use your confidential information stored in \"github.com\" in your keychain. To allow this, enter the \"login\" keychain password."
        );
        let gatekeeper = lines(
            "\"GK\" Not Opened\nApple could not verify \"GK\" is free\nof malware that may harm your\nMac or compromise your privacy.\nMove to Trash\nDone",
        );
        assert_eq!(
            said(&gatekeeper),
            "\"GK\" Not Opened Apple could not verify \"GK\" is free of malware that may harm your Mac or compromise your privacy."
        );
    }

    #[test]
    fn finds_who_asks() {
        let keychain =
            "swift-package wants to use your confidential information stored in \"github.com\" in your keychain.";
        assert_eq!(asker(keychain).as_deref(), Some("swift-package"));
        let admin = "Allow administrator access for a script started by “Terminal”? This will allow the script to access your data.";
        assert_eq!(asker(admin).as_deref(), Some("Terminal"));
        assert_eq!(asker("A test alert"), None);
    }
}
