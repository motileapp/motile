//! What the canvas says: a card's second line and its links, a link's tip, toasts.

use crate::render::openui::tree::icons;

/// "1 agent", "3 agents".
pub fn agents(count: u32) -> String {
    match count {
        1 => "1 agent".to_owned(),
        n => format!("{n} agents"),
    }
}

/// "5 min", "2 h", "3 d": at least a minute.
pub fn span(seconds: f64) -> String {
    let minutes = (seconds / 60.0).floor().max(1.0) as u64;
    match minutes {
        m if m < 60 => format!("{m} min"),
        m if m < 60 * 24 => format!("{} h", m / 60),
        m => format!("{} d", m / (60 * 24)),
    }
}

/// "just now", "4 min ago".
pub fn ago(seconds: f64) -> String {
    if seconds < 60.0 {
        return "just now".to_owned();
    }
    format!("{} ago", span(seconds))
}

/// A card's second line. Offline comes first: a server never reached has no known protocol. A
/// server that is sometimes on is "Off" rather than "Offline" while it is away.
pub fn status(capable: bool, online: bool, off: bool, agents_working: u32, offline_for: Option<f64>) -> String {
    if !online {
        let word = if off { "Off" } else { "Offline" };
        return match offline_for {
            Some(seconds) => format!("{word} for {}", span(seconds)),
            None => word.to_owned(),
        };
    }
    if !capable {
        return "Update to connect".to_owned();
    }
    match agents_working {
        0 => "Idle".to_owned(),
        n => format!("{} working", agents(n)),
    }
}

/// "studio controls workshop", "studio and workshop control each other".
pub fn controls(a: &str, b: &str, a_to_b: bool, b_to_a: bool) -> String {
    match (a_to_b, b_to_a) {
        (true, true) => format!("{a} and {b} control each other"),
        (true, false) => format!("{a} controls {b}"),
        (false, true) => format!("{b} controls {a}"),
        (false, false) => format!("{a} and {b} aren't connected"),
    }
}

/// A card's links: the Lucide icon before them, and "Controls 2 · Controlled by 1" with the
/// sides that have any, the icon of the second in the text.
pub fn links(controls: usize, controlled_by: usize) -> (&'static str, String) {
    let (out, into) = ("arrow-up-from-dot", "arrow-down-to-dot");
    match (controls, controlled_by) {
        (0, 0) => ("unlink-2", "No links yet".to_owned()),
        (n, 0) => (out, format!("Controls {n}")),
        (0, n) => (into, format!("Controlled by {n}")),
        (a, b) => {
            let icon = icons::glyph(into).map(|glyph| glyph.glyph).unwrap_or_default();
            (out, format!("Controls {a} · {icon} Controlled by {b}"))
        }
    }
}

/// "macOS 27.2 · 12 cores · 16 GB", the parts that are known; memory in whole gigabytes.
pub fn specs(os: Option<&str>, cores: Option<u32>, memory: Option<u64>) -> String {
    let cores = cores.map(|cores| match cores {
        1 => "1 core".to_owned(),
        n => format!("{n} cores"),
    });
    let memory = memory.map(|bytes| format!("{} GB", (bytes as f64 / (1u64 << 30) as f64).round().max(1.0)));
    [os.map(str::to_owned), cores, memory]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// How wide `words` set `size` points tall come out, by a generous estimate of the UI typeface:
/// 0.6 of the size a character, 0.64 in semibold.
pub fn width(words: &str, size: f64, semibold: bool) -> f64 {
    words.chars().count() as f64 * size * if semibold { 0.64 } else { 0.6 }
}

/// "Connected studio and workshop", or one way "studio now controls workshop".
pub fn linked(from: &str, to: &str, both: bool) -> String {
    match both {
        true => format!("Connected {from} and {to}"),
        false => format!("{from} now controls {to}"),
    }
}

/// "Cut 1 connection", "Removed 3 connections".
pub fn count_links(verb: &str, count: usize) -> String {
    match count {
        1 => format!("{verb} 1 connection"),
        n => format!("{verb} {n} connections"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_and_what_a_server_does() {
        assert_eq!(span(30.0), "1 min");
        assert_eq!(span(7300.0), "2 h");
        assert_eq!(span(3.0 * 86400.0 + 5.0), "3 d");
        assert_eq!(ago(10.0), "just now");
        assert_eq!(ago(240.0), "4 min ago");
        assert_eq!(status(true, true, false, 3, None), "3 agents working");
        assert_eq!(status(true, true, false, 1, None), "1 agent working");
        assert_eq!(status(true, true, false, 0, None), "Idle");
        assert_eq!(status(true, false, false, 0, Some(7200.0)), "Offline for 2 h");
        assert_eq!(status(false, true, false, 2, None), "Update to connect");
        assert_eq!(status(false, false, false, 0, None), "Offline");
        assert_eq!(status(false, false, false, 0, Some(120.0)), "Offline for 2 min");
        assert_eq!(status(true, false, true, 0, Some(360.0)), "Off for 6 min");
        assert_eq!(status(true, false, true, 0, None), "Off");
        assert_eq!(controls("studio", "workshop", false, true), "workshop controls studio");
        assert_eq!(specs(Some("macOS 27.2"), Some(12), Some(16 << 30)), "macOS 27.2 · 12 cores · 16 GB");
        assert_eq!(specs(None, Some(1), Some(17_000_000_000)), "1 core · 16 GB");
        assert_eq!(specs(Some("Ubuntu 24.04"), None, None), "Ubuntu 24.04");
        assert_eq!(specs(None, None, None), "");
    }

    #[test]
    fn says_what_a_server_controls_and_what_controls_it() {
        assert_eq!(links(0, 0), ("unlink-2", "No links yet".to_owned()));
        assert_eq!(links(3, 0), ("arrow-up-from-dot", "Controls 3".to_owned()));
        assert_eq!(links(0, 2), ("arrow-down-to-dot", "Controlled by 2".to_owned()));
        assert_eq!(links(1, 3), ("arrow-up-from-dot", "Controls 1 · \u{e44d} Controlled by 3".to_owned()));
    }
}
