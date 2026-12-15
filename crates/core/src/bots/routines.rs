//! A bot's routines as the clients show them: when each runs, how its last run went and when the
//! next one is, in words. Their times read in the device's time zone, or in the routine's own, named,
//! when its clocks read otherwise.

use chrono::{DateTime, Datelike, FixedOffset, Offset, TimeZone};
use motile_protocol::wire::{Day, Routine, RoutineRun, RunOutcome, Trigger, WatchCheck};
use serde::Serialize;

/// How many failed runs in a row pause a routine.
pub const PAUSES_AFTER: u32 = 3;
const CHECK_CHARS: usize = 40;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RoutineView {
    #[serde(flatten)]
    pub routine: Routine,
    /// "Every day at 2:00", "Mondays at 9:00", "Every 15 min", "When curl … changes · every 15 min".
    pub trigger_text: String,
    /// "Running now", "Paused after 3 failures", "Last: Monday · 1m 40s", "Last: 2h ago · No change",
    /// "Checked 2m ago", "Check failed just now".
    pub status_text: String,
    /// "Next: today at 9:00", while it is on and not running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_text: Option<String>,
    pub running: bool,
    /// Its runs failed until it was switched off.
    pub paused: bool,
}

/// The routine's view, its times on a 12-hour clock when `hour12`.
pub fn view<Tz: TimeZone>(routine: &Routine, running: bool, now: f64, device: &Tz, hour12: bool) -> RoutineView {
    let zone = &Zone::of(routine, now, device, hour12);
    let paused = !routine.enabled && routine.failures >= PAUSES_AFTER;
    let checked = routine.checked.filter(|checked| {
        routine.enabled && routine.last_run.as_ref().is_none_or(|run| checked_since(run, checked.at))
    });
    let status_text = match (&routine.last_run, checked) {
        _ if running => "Running now".to_string(),
        _ if paused => format!("Paused after {} failures", routine.failures),
        (_, Some(checked)) if checked.failed => format!("Check failed {}", when_past(checked.at, now, zone)),
        (_, Some(checked)) => format!("Checked {}", when_past(checked.at, now, zone)),
        (Some(run), _) => format!("Last: {} · {}", when_past(run.at, now, zone), how(run)),
        (None, _) if !routine.enabled => "Off".to_string(),
        (None, _) => "Never run".to_string(),
    };
    let next_text = match routine.next_run_at {
        Some(at) if routine.enabled && !running => Some(format!("Next: {}", when_next(at, now, zone))),
        _ => None,
    };
    let trigger_text = match routine.trigger {
        Trigger::Daily { .. } | Trigger::Weekly { .. } => trigger_text(&routine.trigger, hour12) + &zone.suffix(),
        _ => trigger_text(&routine.trigger, hour12),
    };
    RoutineView { routine: routine.clone(), trigger_text, status_text, next_text, running, paused }
}

/// A watch checked since its last run ended, which still shows when it failed.
fn checked_since(run: &RoutineRun, at: f64) -> bool {
    run.outcome != RunOutcome::Failed && at > run.at + run.took
}

pub fn trigger_text(trigger: &Trigger, hour12: bool) -> String {
    match trigger {
        Trigger::Daily { at } => format!("Every day at {}", clock(at, hour12)),
        Trigger::Weekly { days, at } => format!("{} at {}", days_text(days), clock(at, hour12)),
        Trigger::Every { minutes } => format!("Every {}", interval(*minutes)),
        Trigger::Watch { check, every_minutes } => {
            format!("When {} changes · every {}", check_text(check), interval(*every_minutes))
        }
        Trigger::Unknown => "On a schedule of a newer server".to_string(),
    }
}

/// "1m 40s", "40s", "1h 5m".
pub fn took(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 if seconds.is_multiple_of(60) => format!("{}m", seconds / 60),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// How a run went, after its time: "1m 40s", "No change".
pub fn outcome_text(outcome: RunOutcome, took_secs: f64) -> String {
    match outcome {
        RunOutcome::Done => took(took_secs),
        RunOutcome::NothingNew => "No change".to_string(),
        RunOutcome::Failed => "Failed".to_string(),
        RunOutcome::Skipped => "Skipped".to_string(),
    }
}

fn how(run: &RoutineRun) -> String {
    outcome_text(run.outcome, run.took)
}

/// "2:00" for "02:00", "2:00 AM" on a 12-hour clock.
fn clock(at: &str, hour12: bool) -> String {
    let Ok(time) = chrono::NaiveTime::parse_from_str(at, "%H:%M") else { return at.to_string() };
    time.format(crate::render::clock::time_format(hour12)).to_string()
}

fn days_text(days: &[Day]) -> String {
    let mut days: Vec<Day> = days.to_vec();
    days.sort_by_key(|day| day.index());
    days.dedup();
    let weekend = [Day::Sat, Day::Sun];
    match days.as_slice() {
        all if all.len() == 7 => "Every day".to_string(),
        [Day::Mon, Day::Tue, Day::Wed, Day::Thu, Day::Fri] => "Weekdays".to_string(),
        ends if ends == weekend => "Weekends".to_string(),
        [one] => format!("{}s", day_name(*one)),
        [one, other] => format!("{}s and {}s", day_name(*one), day_name(*other)),
        [] => "Never".to_string(),
        many => {
            let (last, rest) = many.split_last().unwrap_or((&Day::Mon, &[]));
            let rest: Vec<&str> = rest.iter().map(|day| short_day(*day)).collect();
            format!("{} and {}", rest.join(", "), short_day(*last))
        }
    }
}

fn day_name(day: Day) -> &'static str {
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][day.index()]
}

fn short_day(day: Day) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][day.index()]
}

/// "15 min", "hour", "2 hours".
fn interval(minutes: u32) -> String {
    match minutes {
        60 => "hour".to_string(),
        minutes if minutes > 60 && minutes.is_multiple_of(60) => format!("{} hours", minutes / 60),
        minutes => format!("{minutes} min"),
    }
}

/// The command, or the page without its scheme, cut short.
fn check_text(check: &WatchCheck) -> String {
    let text = match check {
        WatchCheck::Command(command) => command.trim(),
        WatchCheck::Url(url) => url.split_once("://").map_or(url.as_str(), |(_, rest)| rest).trim_end_matches('/'),
    };
    match text.char_indices().nth(CHECK_CHARS) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

/// The time zone a routine's times are shown in, and the clock they are written on.
struct Zone<'a, Tz: TimeZone> {
    place: Place<'a, Tz>,
    hour12: bool,
}

enum Place<'a, Tz: TimeZone> {
    Device(&'a Tz),
    /// The routine's, whose clocks read otherwise than the device's now, with its name.
    Own(jiff::tz::TimeZone, String),
}

impl<'a, Tz: TimeZone> Zone<'a, Tz> {
    fn of(routine: &Routine, now: f64, device: &'a Tz, hour12: bool) -> Self {
        Zone { place: Place::of(routine, now, device), hour12 }
    }

    fn local(&self, at: f64) -> Option<DateTime<FixedOffset>> {
        self.place.local(at)
    }

    fn suffix(&self) -> String {
        self.place.suffix()
    }

    /// "9:00", or "9:00 AM" on a 12-hour clock, in the zone, named when it is the routine's own.
    fn time(&self, then: &DateTime<FixedOffset>) -> String {
        format!("{}{}", then.format(crate::render::clock::time_format(self.hour12)), self.suffix())
    }
}

impl<'a, Tz: TimeZone> Place<'a, Tz> {
    fn of(routine: &Routine, now: f64, device: &'a Tz) -> Self {
        let Ok(own) = jiff::tz::TimeZone::get(&routine.time_zone) else { return Place::Device(device) };
        let own_offset = jiff::Timestamp::from_second(now as i64).map(|now| own.to_offset(now).seconds());
        let device_offset = DateTime::from_timestamp(now as i64, 0)
            .map(|now| device.offset_from_utc_datetime(&now.naive_utc()).fix().local_minus_utc());
        match (own_offset, device_offset) {
            (Ok(own_offset), Some(device_offset)) if own_offset != device_offset => {
                Place::Own(own, zone_name(&routine.time_zone))
            }
            _ => Place::Device(device),
        }
    }

    fn local(&self, at: f64) -> Option<DateTime<FixedOffset>> {
        let utc = DateTime::from_timestamp(at as i64, 0)?;
        match self {
            Place::Device(zone) => Some(utc.with_timezone(*zone).fixed_offset()),
            Place::Own(zone, _) => {
                let offset = zone.to_offset(jiff::Timestamp::from_second(at as i64).ok()?).seconds();
                Some(utc.with_timezone(&FixedOffset::east_opt(offset)?))
            }
        }
    }

    /// " (London)" after a time in the routine's own zone.
    fn suffix(&self) -> String {
        match self {
            Place::Device(_) => String::new(),
            Place::Own(_, name) => format!(" ({name})"),
        }
    }
}

/// "London" for Europe/London, "New York" for America/New_York, "UTC" for Etc/UTC.
fn zone_name(time_zone: &str) -> String {
    let city = time_zone.rsplit('/').next().unwrap_or(time_zone).replace('_', " ");
    match city.as_str() {
        "UTC" | "UCT" | "Universal" | "Zulu" | "GMT" => "UTC".to_string(),
        _ => city,
    }
}

/// "just now", "5m ago", "2h ago", "Monday", "Mar 3".
fn when_past<Tz: TimeZone>(at: f64, now: f64, zone: &Zone<Tz>) -> String {
    let ago = (now - at).max(0.0);
    match ago {
        ago if ago < 60.0 => "just now".to_string(),
        ago if ago < 3600.0 => format!("{}m ago", (ago / 60.0) as u64),
        ago if ago < 86_400.0 => format!("{}h ago", (ago / 3600.0) as u64),
        _ => {
            let (Some(then), Some(today)) = (zone.local(at), zone.local(now)) else { return String::new() };
            let days = (today.date_naive() - then.date_naive()).num_days();
            match days {
                0..7 => weekday(&then).to_string(),
                _ => then.format("%b %-d").to_string(),
            }
        }
    }
}

/// "in 12 min", "today at 9:00", "tomorrow at 9:00", "Monday at 9:00", "Mar 3 at 9:00".
fn when_next<Tz: TimeZone>(at: f64, now: f64, zone: &Zone<Tz>) -> String {
    let ahead = at - now;
    if ahead < 3600.0 {
        return format!("in {} min", ((ahead / 60.0).ceil() as u64).max(1));
    }
    let (Some(then), Some(today)) = (zone.local(at), zone.local(now)) else { return String::new() };
    let time = zone.time(&then);
    match (then.date_naive() - today.date_naive()).num_days() {
        0 => format!("today at {time}"),
        1 => format!("tomorrow at {time}"),
        2..7 => format!("{} at {time}", weekday(&then)),
        _ => format!("{} at {time}", then.format("%b %-d")),
    }
}

fn weekday(at: &DateTime<FixedOffset>) -> &'static str {
    day_name(Day::ALL[at.weekday().num_days_from_monday() as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use motile_protocol::wire::{MissedRuns, WatchChecked};

    /// Monday 7 December 2026, 10:00 UTC.
    const MONDAY_TEN: f64 = 1_796_637_600.0;

    fn routine(trigger: Trigger) -> Routine {
        Routine {
            id: "r".into(),
            name: "Check the deploys".into(),
            prompt: "Check the deploys.".into(),
            trigger,
            enabled: true,
            time_zone: "Europe/London".into(),
            missed: MissedRuns::RunOnce,
            failures: 0,
            next_run_at: None,
            last_run: None,
            checked: None,
            built_in: false,
            created_at: 0.0,
        }
    }

    #[test]
    fn a_trigger_says_when_it_runs() {
        let daily = Trigger::Daily { at: "02:00".into() };
        assert_eq!(trigger_text(&daily, false), "Every day at 2:00");
        let weekly = |days: &[Day]| trigger_text(&Trigger::Weekly { days: days.to_vec(), at: "09:00".into() }, false);
        assert_eq!(weekly(&[Day::Mon]), "Mondays at 9:00");
        assert_eq!(weekly(&[Day::Thu, Day::Mon]), "Mondays and Thursdays at 9:00");
        assert_eq!(weekly(&[Day::Mon, Day::Wed, Day::Fri]), "Mon, Wed and Fri at 9:00");
        assert_eq!(weekly(&[Day::Mon, Day::Tue, Day::Wed, Day::Thu, Day::Fri]), "Weekdays at 9:00");
        assert_eq!(weekly(&[Day::Sun, Day::Sat]), "Weekends at 9:00");
        assert_eq!(weekly(&Day::ALL), "Every day at 9:00");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 15 }, false), "Every 15 min");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 60 }, false), "Every hour");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 120 }, false), "Every 2 hours");
        let watch = |check| trigger_text(&Trigger::Watch { check, every_minutes: 15 }, false);
        assert_eq!(watch(WatchCheck::Command("git log -1".into())), "When git log -1 changes · every 15 min");
        assert_eq!(
            watch(WatchCheck::Url("https://example.com/status/".into())),
            "When example.com/status changes · every 15 min"
        );
        let long = watch(WatchCheck::Command("curl -s https://example.com/a/very/long/path/to/check".into()));
        assert_eq!(long, "When curl -s https://example.com/a/very/long/… changes · every 15 min");
    }

    #[test]
    fn a_routine_s_times_follow_the_device_s_clock() {
        let daily =
            Routine { next_run_at: Some(MONDAY_TEN + 17.0 * 3600.0), ..routine(Trigger::Daily { at: "03:00".into() }) };
        let shown = |hour12| {
            let view = view(&daily, false, MONDAY_TEN, &Utc, hour12);
            (view.trigger_text, view.next_text.unwrap())
        };
        assert_eq!(shown(false), ("Every day at 3:00".to_string(), "Next: tomorrow at 3:00".to_string()));
        assert_eq!(shown(true), ("Every day at 3:00 AM".to_string(), "Next: tomorrow at 3:00 AM".to_string()));
        let weekly = Trigger::Weekly { days: vec![Day::Mon], at: "15:30".into() };
        assert_eq!(trigger_text(&weekly, false), "Mondays at 15:30");
        assert_eq!(trigger_text(&weekly, true), "Mondays at 3:30 PM");
    }

    #[test]
    fn a_routine_says_how_its_last_run_went_and_when_the_next_is() {
        let at = |trigger| routine(trigger);
        let daily = Trigger::Daily { at: "09:00".into() };
        let last = |at: f64, took: f64, outcome| Some(RoutineRun { at, took, outcome });

        let done =
            Routine { last_run: last(MONDAY_TEN - 3.0 * 86_400.0, 100.0, RunOutcome::Done), ..at(daily.clone()) };
        assert_eq!(view(&done, false, MONDAY_TEN, &Utc, false).status_text, "Last: Friday · 1m 40s");
        let quiet =
            Routine { last_run: last(MONDAY_TEN - 2.0 * 3600.0, 4.0, RunOutcome::NothingNew), ..at(daily.clone()) };
        assert_eq!(view(&quiet, false, MONDAY_TEN, &Utc, false).status_text, "Last: 2h ago · No change");
        let old =
            Routine { last_run: last(MONDAY_TEN - 30.0 * 86_400.0, 4.0, RunOutcome::Failed), ..at(daily.clone()) };
        assert_eq!(view(&old, false, MONDAY_TEN, &Utc, false).status_text, "Last: Nov 7 · Failed");

        let running = view(&quiet, true, MONDAY_TEN, &Utc, false);
        assert_eq!((running.status_text.as_str(), running.next_text), ("Running now", None));
        let paused = Routine { enabled: false, failures: 3, ..quiet.clone() };
        let shown = view(&paused, false, MONDAY_TEN, &Utc, false);
        assert_eq!(
            (shown.status_text.as_str(), shown.paused, shown.next_text),
            ("Paused after 3 failures", true, None)
        );
        assert_eq!(view(&at(daily.clone()), false, MONDAY_TEN, &Utc, false).status_text, "Never run");

        let watch = at(Trigger::Watch { check: WatchCheck::Command("git log -1".into()), every_minutes: 2 });
        let checked = |failed| Some(WatchChecked { at: MONDAY_TEN - 120.0, failed });
        let status = |routine: &Routine| view(routine, false, MONDAY_TEN, &Utc, false).status_text;
        assert_eq!(status(&Routine { checked: checked(false), ..watch.clone() }), "Checked 2m ago");
        let woke = Routine { checked: checked(false), last_run: done.last_run, ..watch.clone() };
        assert_eq!(status(&woke), "Checked 2m ago", "a check since its last run ended shows");
        let ran_on = Routine { last_run: last(MONDAY_TEN - 300.0, 240.0, RunOutcome::Done), ..woke.clone() };
        assert_eq!(status(&ran_on), "Last: 5m ago · 4m", "a check while it ran doesn't hide how it went");
        let failed = Routine { last_run: last(MONDAY_TEN - 3600.0, 4.0, RunOutcome::Failed), ..woke.clone() };
        assert_eq!(status(&failed), "Last: 1h ago · Failed");
        assert_eq!(status(&Routine { checked: checked(true), ..woke }), "Check failed 2m ago");
        assert_eq!(status(&Routine { checked: checked(true), ..ran_on }), "Last: 5m ago · 4m");

        let next = |at: f64| {
            let routine = Routine { next_run_at: Some(at), ..routine(Trigger::Daily { at: "09:00".into() }) };
            view(&routine, false, MONDAY_TEN, &Utc, false).next_text.unwrap()
        };
        assert_eq!(next(MONDAY_TEN + 12.0 * 60.0), "Next: in 12 min");
        assert_eq!(next(MONDAY_TEN + 5.0 * 3600.0), "Next: today at 15:00");
        assert_eq!(next(MONDAY_TEN + 23.0 * 3600.0), "Next: tomorrow at 9:00");
        assert_eq!(next(MONDAY_TEN + 3.0 * 86_400.0), "Next: Thursday at 10:00");
        assert_eq!(next(MONDAY_TEN + 10.0 * 86_400.0), "Next: Dec 17 at 10:00");
    }

    #[test]
    fn a_routine_shows_its_times_in_the_device_zone_or_names_its_own_when_that_reads_otherwise() {
        let istanbul = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let shown = |time_zone: &str, next_run_at: f64, last_at: f64| {
            let routine = Routine {
                time_zone: time_zone.into(),
                next_run_at: Some(next_run_at),
                last_run: Some(RoutineRun { at: last_at, took: 100.0, outcome: RunOutcome::Done }),
                ..routine(Trigger::Daily { at: "09:00".into() })
            };
            let view = view(&routine, false, MONDAY_TEN, &istanbul, false);
            (view.trigger_text, view.next_text.unwrap(), view.status_text)
        };
        let tuesday_nine_utc = MONDAY_TEN + 23.0 * 3600.0;
        let saturday_nine_utc = MONDAY_TEN - 2.0 * 86_400.0 - 3600.0;

        assert_eq!(
            shown("Europe/Istanbul", tuesday_nine_utc - 3.0 * 3600.0, saturday_nine_utc - 3.0 * 3600.0),
            ("Every day at 9:00".into(), "Next: tomorrow at 9:00".into(), "Last: Saturday · 1m 40s".into())
        );
        assert_eq!(
            shown("Europe/London", tuesday_nine_utc, saturday_nine_utc),
            (
                "Every day at 9:00 (London)".into(),
                "Next: tomorrow at 9:00 (London)".into(),
                "Last: Saturday · 1m 40s".into()
            )
        );
        assert_eq!(shown("Etc/UTC", tuesday_nine_utc, saturday_nine_utc).1, "Next: tomorrow at 9:00 (UTC)");
        assert_eq!(
            shown("America/New_York", tuesday_nine_utc + 5.0 * 3600.0, saturday_nine_utc).0,
            "Every day at 9:00 (New York)"
        );
        let in_minutes = shown("Europe/London", MONDAY_TEN + 12.0 * 60.0, saturday_nine_utc).1;
        assert_eq!(in_minutes, "Next: in 12 min");
    }

    #[test]
    fn a_run_says_how_long_it_took() {
        assert_eq!(took(40.0), "40s");
        assert_eq!(took(100.0), "1m 40s");
        assert_eq!(took(120.0), "2m");
        assert_eq!(took(3900.0), "1h 5m");
    }
}
