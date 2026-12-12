//! The times the core writes for the clients, on the device's 12- or 24-hour clock.

use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Datelike, TimeZone};

static HOUR12: AtomicBool = AtomicBool::new(false);

/// The device shows times on a 12-hour clock, as `SetClock` says.
pub fn set_hour12(hour12: bool) -> bool {
    HOUR12.swap(hour12, Ordering::Relaxed) != hour12
}

pub fn hour12() -> bool {
    HOUR12.load(Ordering::Relaxed)
}

/// How a time of day is written: "9:41", or "9:41 AM" on a 12-hour clock.
pub fn time_format(hour12: bool) -> &'static str {
    if hour12 { "%-I:%M %p" } else { "%-H:%M" }
}

/// "9:41", or "9:41 AM" on a 12-hour clock.
pub fn time_of_day<Tz: TimeZone>(time: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    time.format(time_format(hour12())).to_string()
}

/// When a chat's messages go on: "Today 9:41", "Yesterday 18:02", "Monday 9:41" this week,
/// "Nov 7, 9:41" this year, "Nov 7, 2025, 9:41" before.
pub fn chat_time<Tz: TimeZone>(at: f64, now: f64, zone: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local = |at: f64| DateTime::from_timestamp(at as i64, 0).map(|time| time.with_timezone(zone));
    let (Some(then), Some(today)) = (local(at), local(now)) else { return String::new() };
    let clock = time_of_day(&then);
    let days = (today.date_naive() - then.date_naive()).num_days();
    match days {
        ..=0 => format!("Today {clock}"),
        1 => format!("Yesterday {clock}"),
        2..7 => format!("{} {clock}", then.format("%A")),
        _ if then.year() == today.year() => format!("{}, {clock}", then.format("%b %-d")),
        _ => format!("{}, {clock}", then.format("%b %-d, %Y")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_s_times_say_the_day_and_follow_the_device_s_clock() {
        let zone = chrono::Utc;
        let now = 1_765_500_000.0; // Fri Dec 12 2025, 00:40 UTC
        let hour = 3600.0;
        assert_eq!(chat_time(now - 0.5 * hour, now, &zone), "Today 0:10");
        assert_eq!(chat_time(now - 6.0 * hour, now, &zone), "Yesterday 18:40");
        assert_eq!(chat_time(now - 3.0 * 24.0 * hour, now, &zone), "Tuesday 0:40");
        assert_eq!(chat_time(now - 30.0 * 24.0 * hour, now, &zone), "Nov 12, 0:40");
        assert_eq!(chat_time(now - 400.0 * 24.0 * hour, now, &zone), "Nov 7, 2024, 0:40");
        set_hour12(true);
        assert_eq!(chat_time(now - 6.0 * hour, now, &zone), "Yesterday 6:40 PM");
        set_hour12(false);
    }
}
