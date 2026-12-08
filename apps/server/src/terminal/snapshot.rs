//! A terminal as the next program takes it over after an update in place: its shell and
//! pseudo-terminal, which it keeps, and its screen, which has a version of its own. A release that
//! changes how the screen is written, or takes a newer emulator, reads the versions before it here.

use std::collections::HashMap;
use std::os::fd::RawFd;

use alacritty_terminal::term::{Term, TermSnapshot};
use alacritty_terminal::vte::ansi::{Processor, ProcessorSnapshot};
use serde::{Deserialize, Serialize};

use super::grid::History;
use super::{Requests, Screen, Size, config};

/// How `SessionSnapshot::screen` is written now.
pub const SNAPSHOT_VERSION: u32 = 1;

/// A terminal to be taken over. Its fields are only ever added to, with defaults, so that every
/// release reads every other's; what changes goes into `screen` under a new version.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    /// How `screen` is written.
    pub version: u32,
    /// The pseudo-terminal's controlling side, which crosses into the next program.
    pub controller: RawFd,
    /// The shell's process, which leads a session of its own.
    pub shell: i32,
    pub session_id: i32,
    pub cols: u16,
    pub rows: u16,
    /// How the shell ended, when it had and the terminal hadn't yet.
    #[serde(default)]
    pub exited: Option<Option<i32>>,
    /// What was still to be written to the shell, typed or answered.
    #[serde(default, with = "base64_bytes")]
    pub input: Vec<u8>,
    /// The last input taken of each view's numbered stream.
    #[serde(default)]
    pub streams: HashMap<String, u64>,
    /// The emulator, its parser, its history and the title, written as `version` says.
    #[serde(with = "base64_bytes")]
    pub screen: Vec<u8>,
}

/// The screen as version 1 writes it: postcard, then zstd.
#[derive(Serialize, Deserialize)]
struct ScreenV1 {
    term: TermSnapshot,
    parser: ProcessorSnapshot,
    history: History,
    title: String,
    cols: u16,
    rows: u16,
}

pub(super) fn write_screen(screen: &Screen) -> Vec<u8> {
    let written = ScreenV1 {
        term: screen.term.snapshot(),
        parser: screen.parser.snapshot(),
        history: screen.history.clone(),
        title: screen.title.clone(),
        cols: screen.size.cols,
        rows: screen.size.rows,
    };
    let encoded = postcard::to_stdvec(&written).unwrap_or_default();
    zstd::encode_all(encoded.as_slice(), 1).unwrap_or_default()
}

/// The screen of a snapshot written as `version`, or `None` when this release can't read it.
pub(super) fn read_screen(version: u32, bytes: &[u8], requests: Requests) -> Option<Screen> {
    match version {
        1 => read_v1(bytes, requests),
        _ => None,
    }
}

fn read_v1(bytes: &[u8], requests: Requests) -> Option<Screen> {
    let decoded = zstd::decode_all(bytes).ok()?;
    let ScreenV1 { term, parser, history, title, cols, rows } = postcard::from_bytes(&decoded).ok()?;
    Some(Screen {
        term: Term::from_snapshot(term, config(), requests),
        parser: Processor::from_snapshot(parser),
        history,
        title,
        size: Size { cols, rows },
    })
}

mod base64_bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Programs' output alacritty recorded for its own tests: htop in tmux, vim, zsh's completion,
    /// the alternate screen, hyperlinks and styles.
    const RECORDINGS: [&str; 6] =
        ["tmux_htop", "vim_simple_edit", "saved_cursor_alt", "hyperlinks", "sgr", "zsh_tab_completion"];
    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/terminal/fixtures/snapshot-v1.json");

    fn recording(name: &str) -> (Vec<u8>, Size) {
        let folder = format!("{}/../../crates/vendor/alacritty_terminal/tests/ref/{name}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(format!("{folder}/alacritty.recording")).unwrap();
        let size = std::fs::read_to_string(format!("{folder}/size.json")).unwrap();
        let size: serde_json::Value = serde_json::from_str(&size).unwrap();
        let dimension = |name: &str| size[name].as_u64().unwrap() as u16;
        (bytes, Size { cols: dimension("columns"), rows: dimension("screen_lines") })
    }

    fn feed(screen: &mut Screen, bytes: &[u8]) {
        screen.parser.advance(&mut screen.term, bytes);
        screen.history.observe(&mut screen.term);
    }

    /// Whether two screens hold the same. A hyperlink without an id of its own is given one from a
    /// count the whole process shares, so ids are compared by their order.
    fn same(one: &Screen, other: &Screen) -> bool {
        let parts = |screen: &Screen| {
            let parts = (
                screen.term.snapshot(),
                screen.parser.snapshot(),
                screen.history.clone(),
                screen.title.clone(),
                screen.size.cols,
                screen.size.rows,
            );
            (postcard::to_stdvec(&parts).unwrap(), parts)
        };
        let ((one_bytes, one), (other_bytes, other)) = (parts(one), parts(other));
        if one_bytes == other_bytes {
            return true;
        }
        let renumbered = |parts| {
            let mut value = serde_json::to_value(&parts).unwrap();
            renumber_links(&mut value, &mut Vec::new());
            value
        };
        renumbered(one) == renumbered(other)
    }

    fn renumber_links(value: &mut serde_json::Value, seen: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(fields) if fields.contains_key("uri") => {
                let Some(serde_json::Value::String(id)) = fields.get_mut("id") else { return };
                let index = seen.iter().position(|known| known == id).unwrap_or_else(|| {
                    seen.push(id.clone());
                    seen.len() - 1
                });
                *id = index.to_string();
            }
            serde_json::Value::Object(fields) => fields.values_mut().for_each(|value| renumber_links(value, seen)),
            serde_json::Value::Array(values) => values.iter_mut().for_each(|value| renumber_links(value, seen)),
            _ => {}
        }
    }

    /// The bytes fed in two parts, with the screen carried across between them or not.
    fn run(bytes: &[u8], size: Size, split: usize, carried: bool) -> Screen {
        let mut screen = Screen::new(size, Requests::default());
        feed(&mut screen, &bytes[..split]);
        if carried {
            screen = read_screen(SNAPSHOT_VERSION, &write_screen(&screen), Requests::default()).unwrap();
        }
        feed(&mut screen, &bytes[split..]);
        screen
    }

    #[test]
    fn a_screen_carried_across_anywhere_in_a_programs_output_ends_as_if_it_never_was() {
        for name in RECORDINGS {
            let (bytes, size) = recording(name);
            // Every offset of the short ones, and spread over the long ones, escapes included.
            let step = (bytes.len() / 120).max(1);
            for split in (0..=bytes.len()).step_by(step).chain([bytes.len()]) {
                let carried = run(&bytes, size, split, true);
                let kept = run(&bytes, size, split, false);
                assert!(same(&carried, &kept), "{name} differs when carried at byte {split}");
            }
        }
    }

    #[test]
    fn a_snapshot_of_the_release_before_is_read() {
        let (bytes, size) = recording("vim_simple_edit");
        let split = bytes.len() / 2;
        if std::env::var_os("TERMINAL_BLESS").is_some() {
            let mut screen = Screen::new(size, Requests::default());
            feed(&mut screen, &bytes[..split]);
            let snapshot = SessionSnapshot {
                version: SNAPSHOT_VERSION,
                controller: -1,
                shell: 0,
                session_id: 0,
                cols: size.cols,
                rows: size.rows,
                exited: None,
                input: b"typed".to_vec(),
                streams: HashMap::from([("view".to_string(), 3)]),
                screen: write_screen(&screen),
            };
            std::fs::write(FIXTURE, serde_json::to_string_pretty(&snapshot).unwrap() + "\n").unwrap();
        }

        let snapshot: SessionSnapshot = serde_json::from_str(&std::fs::read_to_string(FIXTURE).unwrap()).unwrap();
        let mut screen = read_screen(snapshot.version, &snapshot.screen, Requests::default()).unwrap();
        feed(&mut screen, &bytes[split..]);

        assert!(same(&screen, &run(&bytes, size, split, false)));
        assert_eq!((snapshot.input.as_slice(), snapshot.streams["view"]), (b"typed".as_slice(), 3));
    }

    #[test]
    fn a_screen_of_an_unknown_version_isnt_read() {
        let screen = write_screen(&Screen::new(Size { cols: 10, rows: 2 }, Requests::default()));

        assert!(read_screen(SNAPSHOT_VERSION + 1, &screen, Requests::default()).is_none());
        assert!(read_screen(SNAPSHOT_VERSION, b"not a screen", Requests::default()).is_none());
    }
}
