//! Off the Mac, where no system hands an address to the app that already runs: the system is told
//! to open `motile://` addresses with this program, and one copy of the client runs at a time. A
//! second one, as the browser starts at the end of a sign-in, hands what it was opened with to the
//! first, which comes to the front, and quits.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

use futures::channel::mpsc::UnboundedSender;
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use crate::windows::Launch;

const SCHEME: &str = "motile";

/// Has each link of the launch open in a window of its own: `motile-gpui --new-window motile://…`.
pub const NEW_WINDOW: &str = "--new-window";

/// What this launch was opened with.
pub fn launched() -> Launch {
    launch_of(std::env::args().skip(1))
}

/// The `motile://` addresses and the flags among a launch's arguments, or the lines it handed over.
fn launch_of(words: impl IntoIterator<Item = String>) -> Launch {
    let prefix = format!("{SCHEME}://");
    let mut launch = Launch::default();
    for word in words {
        if word == NEW_WINDOW {
            launch.new_window = true;
        } else if word.starts_with(&prefix) {
            launch.urls.push(word);
        }
    }
    launch
}

/// What the copy that starts opens of its own launch: its first link goes to the window it opens
/// anyway, the others to new windows when the launch asks for them.
pub fn opened_by_first_copy(mut launch: Launch) -> Vec<Launch> {
    if launch.urls.is_empty() {
        return Vec::new();
    }
    if !launch.new_window {
        return vec![launch];
    }
    let first = Launch { urls: vec![launch.urls.remove(0)], new_window: false };
    [first, launch].into_iter().filter(|launch| !launch.urls.is_empty()).collect()
}

/// A launch as it is handed over: its flags, then its addresses, a line each.
fn handed_over(launch: &Launch) -> String {
    let flags = launch.new_window.then_some(NEW_WINDOW);
    flags.into_iter().chain(launch.urls.iter().map(String::as_str)).map(|line| format!("{line}\n")).collect()
}

/// Hands the launch to the copy that runs, if one does. Whether it took it.
pub fn hand_over(launch: &Launch) -> bool {
    let Ok(mut stream) = UnixStream::connect(socket()) else { return false };
    stream.write_all(handed_over(launch).as_bytes()).is_ok()
}

/// Passes on what every later launch hands over: its addresses, none when it was only started.
pub fn listen(opened: UnboundedSender<Launch>) {
    let socket = socket();
    if let Some(folder) = socket.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    // What is left of a copy that didn't quit cleanly: no copy answered on it.
    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!("later launches can't reach this one: {error}");
            return;
        }
    };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let launch = launch_of(BufReader::new(stream).lines().map_while(Result::ok));
            if opened.unbounded_send(launch).is_err() {
                break;
            }
        }
    });
}

fn socket() -> PathBuf {
    crate::store::data_dir().join("instance.sock")
}

/// Registers the program and quits, for the installer (`apps/marketing/public/linux`).
#[cfg(target_os = "linux")]
pub const REGISTER: &str = "--register";

/// Has the desktop open `motile://` addresses with this program, and list it with its icon.
#[cfg(target_os = "linux")]
pub fn register_scheme() {
    const ICON: &[u8] = include_bytes!("../assets/icon.png");
    const NAME: &str = "app.motile.motile";
    const FORMER: &str = "app.motile.gpui";

    let Ok(program) = std::env::current_exe() else { return };
    let Some(share) = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    else {
        return;
    };
    let icon = share.join(format!("icons/hicolor/512x512/apps/{NAME}.png"));
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Motile\nComment=The command center for coding agents\n\
         Exec={} %u\nIcon={NAME}\nTerminal=false\nCategories=Development;\nMimeType=x-scheme-handler/{SCHEME};\n\
         StartupWMClass={NAME}\n",
        desktop_quoted(&program.to_string_lossy())
    );
    let applications = share.join("applications");
    let _ = std::fs::remove_file(applications.join(format!("{FORMER}.desktop")));
    let _ = std::fs::remove_file(share.join(format!("icons/hicolor/512x512/apps/{FORMER}.png")));
    let file = applications.join(format!("{NAME}.desktop"));
    let written = |path: &std::path::Path, bytes: &[u8]| -> bool {
        if std::fs::read(path).is_ok_and(|kept| kept == bytes) {
            return false;
        }
        path.parent().is_some_and(|folder| std::fs::create_dir_all(folder).is_ok())
            && std::fs::write(path, bytes).is_ok()
    };
    written(&icon, ICON);
    if !written(&file, entry.as_bytes()) {
        return;
    }
    let _ = std::process::Command::new("update-desktop-database").arg(&applications).status();
    let _ = std::process::Command::new("xdg-mime")
        .args(["default", &format!("{NAME}.desktop"), &format!("x-scheme-handler/{SCHEME}")])
        .status();
}

/// A path as a desktop entry's `Exec` takes it: quoted only if it has to be, as `xdg-open` finds no
/// quoted program on a desktop it doesn't know, with what is special in quotes escaped.
#[cfg(target_os = "linux")]
fn desktop_quoted(path: &str) -> String {
    if path.chars().all(|character| character.is_alphanumeric() || "/._-+".contains(character)) {
        return path.to_string();
    }
    let mut quoted = String::from("\"");
    for character in path.chars() {
        match character {
            '"' | '`' | '$' | '\\' => {
                quoted.push_str("\\\\");
                quoted.push(character);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// Has Windows open `motile://` addresses with this program, for this user.
#[cfg(windows)]
pub fn register_scheme() {
    use windows_registry::CURRENT_USER;

    let Ok(program) = std::env::current_exe() else { return };
    let program = program.to_string_lossy();
    let key = format!(r"Software\Classes\{SCHEME}");
    let registered = (|| -> windows_registry::Result<()> {
        let scheme = CURRENT_USER.create(&key)?;
        scheme.set_string("", "URL:Motile")?;
        scheme.set_string("URL Protocol", "")?;
        CURRENT_USER.create(format!(r"{key}\DefaultIcon"))?.set_string("", format!("\"{program}\",0"))?;
        CURRENT_USER.create(format!(r"{key}\shell\open\command"))?.set_string("", format!("\"{program}\" \"%1\""))?;
        Ok(())
    })();
    if let Err(error) = registered {
        tracing::warn!("motile:// addresses won't open the client: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn a_launch_keeps_its_addresses_and_the_new_window_flag() {
        let launch = launch_of(words(&["--new-window", "motile://bot/studio/b1", "stray", "motile://thread/t1"]));
        assert_eq!(launch, Launch { urls: words(&["motile://bot/studio/b1", "motile://thread/t1"]), new_window: true });
        assert!(!launch_of(words(&["motile://thread/t1"])).new_window);
        assert_eq!(launch_of(Vec::new()), Launch::default());
    }

    #[test]
    fn the_first_copy_opens_its_first_link_in_its_own_window() {
        let links = words(&["motile://bot/s/b1", "motile://thread/t1", "motile://thread/t2"]);
        let opened = opened_by_first_copy(Launch { urls: links.clone(), new_window: true });
        assert_eq!(
            opened,
            [
                Launch { urls: links[..1].to_vec(), new_window: false },
                Launch { urls: links[1..].to_vec(), new_window: true },
            ]
        );
        let one = Launch { urls: links[..1].to_vec(), new_window: true };
        assert_eq!(opened_by_first_copy(one), [Launch { urls: links[..1].to_vec(), new_window: false }]);
        let in_front = Launch { urls: links.clone(), new_window: false };
        assert_eq!(opened_by_first_copy(in_front.clone()), [in_front]);
        assert!(opened_by_first_copy(Launch { urls: Vec::new(), new_window: true }).is_empty());
    }

    #[test]
    fn a_launch_comes_through_the_hand_over_as_it_was() {
        let launches = [
            Launch::default(),
            Launch { urls: Vec::new(), new_window: true },
            Launch { urls: words(&["motile://thread/s/t1", "motile://bot/s/b1"]), new_window: false },
            Launch { urls: words(&["motile://group/s/g1", "motile://thread/t2"]), new_window: true },
        ];
        for launch in launches {
            assert_eq!(launch_of(handed_over(&launch).lines().map(String::from)), launch);
        }
    }

    #[test]
    fn an_older_launch_hands_over_its_addresses_alone() {
        let lines = words(&["motile://thread/t1", "", "motile://auth?code=c"]);
        assert_eq!(
            launch_of(lines),
            Launch { urls: words(&["motile://thread/t1", "motile://auth?code=c"]), new_window: false }
        );
        assert_eq!(
            handed_over(&Launch { urls: words(&["motile://thread/t1"]), new_window: false }),
            "motile://thread/t1\n"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_is_quoted_for_a_desktop_entry_only_if_it_has_to_be() {
        assert_eq!(desktop_quoted("/home/ada/.local/bin/motile-gpui"), "/home/ada/.local/bin/motile-gpui");
        assert_eq!(desktop_quoted("/opt/Motile GPUI/motile-gpui"), "\"/opt/Motile GPUI/motile-gpui\"");
        assert_eq!(desktop_quoted("/home/a$b/100%"), "\"/home/a\\\\$b/100%%\"");
    }
}
