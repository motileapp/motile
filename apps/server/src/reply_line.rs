//! A reply on one line, as the bots' rows, the notifications and the threads that asked show it.

use std::sync::LazyLock;

use chrono::{Local, Offset, TimeZone, Utc};
use motile_openui::{Env, Library, motile, summary};

static LIBRARY: LazyLock<Library> = LazyLock::new(motile::library);

/// The reply in at most `chars` characters, empty for one that says nothing.
pub fn reply_line(reply: &str, chars: usize) -> String {
    let line = summary(&LIBRARY, &Clock, &motile_protocol::quotes::plain(reply));
    if line.chars().count() <= chars {
        return line;
    }
    let kept: String = line.chars().take(chars - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The server's time, and no chance: a reply reads the same each time.
struct Clock;

impl Env for Clock {
    fn now(&self) -> f64 {
        Utc::now().timestamp_millis() as f64
    }

    fn random(&self) -> f64 {
        0.0
    }

    fn utc_offset_minutes(&self, at: f64) -> f64 {
        let Some(utc) = chrono::DateTime::from_timestamp_millis(at as i64) else { return 0.0 };
        f64::from(Local.offset_from_utc_datetime(&utc.naive_utc()).fix().local_minus_utc()) / 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_reply_is_cut_short() {
        assert_eq!(reply_line("Hello\n\nthere  you", 160), "Hello · there you");
        let long = reply_line(&"word ".repeat(200), 160);
        assert!(long.ends_with('…') && long.chars().count() <= 160);
    }
}
