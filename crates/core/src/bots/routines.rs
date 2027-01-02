//! A bot's routines as the clients show them: when each runs, how its last run went and when the
//! next one is, in words. Their times read on the device's clock, whatever zone the routine keeps.

use chrono::{DateTime, Datelike, FixedOffset, Offset, TimeZone};
use motile_protocol::wire::{Day, Routine, RoutineRun, RunOutcome, Trigger, WatchCheck, whole_days};
use serde::Serialize;

/// How many failed runs in a row pause a routine.
pub const PAUSES_AFTER: u32 = 3;
const CHECK_CHARS: usize = 40;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RoutineView {
    #[serde(flatten)]
    pub routine: Routine,
    /// Its trigger with its times on the device's clock, as the form to change it shows them.
    pub shown_trigger: Trigger,
    /// "Every day at 2:00", "Mondays at 9:00", "Every 15 minutes", "Every 3 days at 9:00", "When curl … changes · Every 15 minutes".
    pub trigger_text: String,
    /// "Running now", "Paused after 3 failures", "Last: Monday · 1m 40s", "Last: 2h ago · No change",
    /// "Checked 2m ago", "Check failed just now".
    pub status_text: String,
    /// "Next: Today at 9:00", while it is on and not running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_text: Option<String>,
    pub running: bool,
    /// Its runs failed until it was switched off.
    pub paused: bool,
}

/// The routine's view, its times on a 12-hour clock when `hour12`.
pub fn view<Tz: TimeZone>(routine: &Routine, running: bool, now: f64, device: &Tz, hour12: bool) -> RoutineView {
    let zone = &Zone { device, hour12 };
    let paused = !routine.enabled && routine.failures >= PAUSES_AFTER;
    let checked = routine.checked.filter(|checked| {
        routine.enabled && routine.last_run.as_ref().is_none_or(|run| checked_since(run, checked.at))
    });
    let status_text = match (&routine.last_run, checked) {
        _ if running => "Running now".to_string(),
        _ if paused => format!("Paused after {} failures", routine.failures),
        (_, Some(checked)) if checked.failed => format!("Check failed {}", when_past(checked.at, now, zone)),
        (_, Some(checked)) => format!("Checked {}", when_past(checked.at, now, zone)),
        (Some(run), _) => format!("Last: {} · {}", capitalized(&when_past(run.at, now, zone)), how(run)),
        (None, _) if !routine.enabled => "Off".to_string(),
        (None, _) => "Never run".to_string(),
    };
    let next_text = match routine.next_run_at {
        Some(at) if routine.enabled && !running => Some(format!("Next: {}", capitalized(&when_next(at, now, zone)))),
        _ => None,
    };
    let shown_trigger = on_device_clock(routine, now, device);
    let trigger_text = trigger_text(&shown_trigger, hour12);
    let shown_trigger = at_its_next_run(shown_trigger, routine.next_run_at, zone);
    RoutineView { routine: routine.clone(), shown_trigger, trigger_text, status_text, next_text, running, paused }
}

/// A watch checked since its last run ended, which still shows when it failed.
fn checked_since(run: &RoutineRun, at: f64) -> bool {
    run.outcome != RunOutcome::Failed && at > run.at + run.took
}

pub fn trigger_text(trigger: &Trigger, hour12: bool) -> String {
    match trigger {
        Trigger::Daily { at } => format!("Every day at {}", clock(at, hour12)),
        Trigger::Weekly { days, at } => format!("{} at {}", days_text(days), clock(at, hour12)),
        Trigger::Every { minutes, at: Some(at) } => format!("Every {} at {}", interval(*minutes), clock(at, hour12)),
        Trigger::Every { minutes, at: None } => format!("Every {}", interval(*minutes)),
        Trigger::Watch { check, every_minutes } => {
            format!("When {} changes · Every {}", check_text(check), interval(*every_minutes))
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

/// "15 minutes", "hour", "2 hours", "3 days", "week".
fn interval(minutes: u32) -> String {
    const UNITS: [(u32, &str); 4] = [(10_080, "week"), (1440, "day"), (60, "hour"), (1, "minute")];
    let (size, unit) = UNITS.into_iter().find(|(size, _)| minutes.is_multiple_of(*size)).unwrap_or((1, "minute"));
    match minutes / size {
        1 => unit.to_string(),
        count => format!("{count} {unit}s"),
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

/// One that runs every few days at no time of its own, at the time its next run is, for its form.
fn at_its_next_run<Tz: TimeZone>(trigger: Trigger, next_run_at: Option<f64>, zone: &Zone<Tz>) -> Trigger {
    match trigger {
        Trigger::Every { minutes, at: None } if whole_days(minutes).is_some() => {
            let next = next_run_at.and_then(|at| zone.local(at));
            Trigger::Every { minutes, at: next.map(|next| next.format("%H:%M").to_string()) }
        }
        other => other,
    }
}

/// The routine's trigger with its times moved to the device's clock, as they read at its next run.
fn on_device_clock<Tz: TimeZone>(routine: &Routine, now: f64, device: &Tz) -> Trigger {
    let Some(ahead) = device_minutes_ahead(&routine.time_zone, routine.next_run_at.unwrap_or(now), device) else {
        return routine.trigger.clone();
    };
    let on_device = |at: &String| shifted(at, ahead).map_or_else(|| at.clone(), |(at, _)| at);
    match &routine.trigger {
        Trigger::Daily { at } => Trigger::Daily { at: on_device(at) },
        Trigger::Every { minutes, at: Some(at) } => Trigger::Every { minutes: *minutes, at: Some(on_device(at)) },
        Trigger::Weekly { days, at } => {
            let Some((at, days_on)) = shifted(at, ahead) else { return routine.trigger.clone() };
            let days = days.iter().map(|day| Day::ALL[(day.index() as i64 + days_on).rem_euclid(7) as usize]).collect();
            Trigger::Weekly { days, at }
        }
        other => other.clone(),
    }
}

/// How many minutes the device's clock reads ahead of the routine's zone at `at`.
fn device_minutes_ahead<Tz: TimeZone>(time_zone: &str, at: f64, device: &Tz) -> Option<i64> {
    let own = jiff::tz::TimeZone::get(time_zone).ok()?.to_offset(jiff::Timestamp::from_second(at as i64).ok()?);
    let utc = DateTime::from_timestamp(at as i64, 0)?.naive_utc();
    let device = device.offset_from_utc_datetime(&utc).fix().local_minus_utc();
    Some(i64::from(device - own.seconds()) / 60)
}

/// "HH:MM" moved by `minutes`, with the days it moved over.
fn shifted(at: &str, minutes: i64) -> Option<(String, i64)> {
    let (hours, mins) = at.split_once(':')?;
    let total = hours.trim().parse::<i64>().ok()? * 60 + mins.trim().parse::<i64>().ok()? + minutes;
    let day = total.rem_euclid(24 * 60);
    Some((format!("{:02}:{:02}", day / 60, day % 60), total.div_euclid(24 * 60)))
}

/// The device's time zone, and the clock its times are written on.
struct Zone<'a, Tz: TimeZone> {
    device: &'a Tz,
    hour12: bool,
}

impl<Tz: TimeZone> Zone<'_, Tz> {
    fn local(&self, at: f64) -> Option<DateTime<FixedOffset>> {
        Some(DateTime::from_timestamp(at as i64, 0)?.with_timezone(self.device).fixed_offset())
    }

    /// "9:00", or "9:00 AM" on a 12-hour clock.
    fn time(&self, then: &DateTime<FixedOffset>) -> String {
        then.format(crate::render::clock::time_format(self.hour12)).to_string()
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

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return String::new() };
    first.to_uppercase().chain(chars).collect()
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
        assert_eq!(trigger_text(&Trigger::Every { minutes: 15, at: None }, false), "Every 15 minutes");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 60, at: None }, false), "Every hour");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 120, at: None }, false), "Every 2 hours");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 4320, at: None }, false), "Every 3 days");
        assert_eq!(trigger_text(&Trigger::Every { minutes: 10_080, at: None }, false), "Every week");
        let at_nine = |minutes| trigger_text(&Trigger::Every { minutes, at: Some("09:00".into()) }, false);
        assert_eq!((at_nine(1440), at_nine(4320)), ("Every day at 9:00".into(), "Every 3 days at 9:00".into()));
        let watch = |check| trigger_text(&Trigger::Watch { check, every_minutes: 15 }, false);
        assert_eq!(watch(WatchCheck::Command("git log -1".into())), "When git log -1 changes · Every 15 minutes");
        assert_eq!(
            watch(WatchCheck::Url("https://example.com/status/".into())),
            "When example.com/status changes · Every 15 minutes"
        );
        let long = watch(WatchCheck::Command("curl -s https://example.com/a/very/long/path/to/check".into()));
        assert_eq!(long, "When curl -s https://example.com/a/very/long/… changes · Every 15 minutes");
    }

    #[test]
    fn a_routine_s_times_follow_the_device_s_clock() {
        let daily =
            Routine { next_run_at: Some(MONDAY_TEN + 17.0 * 3600.0), ..routine(Trigger::Daily { at: "03:00".into() }) };
        let shown = |hour12| {
            let view = view(&daily, false, MONDAY_TEN, &Utc, hour12);
            (view.trigger_text, view.next_text.unwrap())
        };
        assert_eq!(shown(false), ("Every day at 3:00".to_string(), "Next: Tomorrow at 3:00".to_string()));
        assert_eq!(shown(true), ("Every day at 3:00 AM".to_string(), "Next: Tomorrow at 3:00 AM".to_string()));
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
        assert_eq!(next(MONDAY_TEN + 12.0 * 60.0), "Next: In 12 min");
        assert_eq!(next(MONDAY_TEN + 5.0 * 3600.0), "Next: Today at 15:00");
        assert_eq!(next(MONDAY_TEN + 23.0 * 3600.0), "Next: Tomorrow at 9:00");
        assert_eq!(next(MONDAY_TEN + 3.0 * 86_400.0), "Next: Thursday at 10:00");
        assert_eq!(next(MONDAY_TEN + 10.0 * 86_400.0), "Next: Dec 17 at 10:00");
    }

    #[test]
    fn a_routine_shows_its_times_on_the_device_s_clock_whatever_zone_it_keeps() {
        let istanbul = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let shown = |time_zone: &str, trigger: Trigger, next_run_at: f64| {
            let routine = Routine { time_zone: time_zone.into(), next_run_at: Some(next_run_at), ..routine(trigger) };
            let view = view(&routine, false, MONDAY_TEN, &istanbul, false);
            (view.trigger_text, view.next_text.unwrap())
        };
        let daily = || Trigger::Daily { at: "09:00".into() };
        let tuesday_nine_utc = MONDAY_TEN + 23.0 * 3600.0;

        assert_eq!(
            shown("Europe/Istanbul", daily(), tuesday_nine_utc - 3.0 * 3600.0),
            ("Every day at 9:00".into(), "Next: Tomorrow at 9:00".into())
        );
        assert_eq!(
            shown("Europe/London", daily(), tuesday_nine_utc),
            ("Every day at 12:00".into(), "Next: Tomorrow at 12:00".into())
        );
        assert_eq!(shown("UTC", daily(), tuesday_nine_utc).0, "Every day at 12:00");
        let every_three_days = Trigger::Every { minutes: 4320, at: Some("09:00".into()) };
        assert_eq!(shown("UTC", every_three_days, tuesday_nine_utc).0, "Every 3 days at 12:00");
        assert_eq!(shown("America/New_York", daily(), tuesday_nine_utc + 5.0 * 3600.0).0, "Every day at 17:00");

        let friday_late = Trigger::Weekly { days: vec![Day::Fri], at: "23:30".into() };
        let friday_late_utc = MONDAY_TEN + 4.0 * 86_400.0 + 13.5 * 3600.0;
        assert_eq!(
            shown("UTC", friday_late, friday_late_utc),
            ("Saturdays at 2:30".into(), "Next: Saturday at 2:30".into()),
            "a time that crosses midnight moves its days along"
        );
        assert_eq!(shown("Europe/London", daily(), MONDAY_TEN + 12.0 * 60.0).1, "Next: In 12 min");
    }

    #[test]
    fn the_form_shows_one_every_few_days_at_the_time_of_its_next_run_until_it_has_its_own() {
        let shown = |minutes, next_run_at| {
            let routine = Routine { next_run_at, ..routine(Trigger::Every { minutes, at: None }) };
            let view = view(&routine, false, MONDAY_TEN, &Utc, false);
            (view.trigger_text, view.shown_trigger)
        };
        let next = Some(MONDAY_TEN + 86_400.0 + 1800.0);
        let at = |at: &str| Trigger::Every { minutes: 4320, at: Some(at.into()) };
        assert_eq!(shown(4320, next), ("Every 3 days".into(), at("10:30")));
        assert_eq!(shown(4320, None).1, Trigger::Every { minutes: 4320, at: None }, "one that is off");
        assert_eq!(shown(60, next).1, Trigger::Every { minutes: 60, at: None });
    }

    #[test]
    fn a_run_says_how_long_it_took() {
        assert_eq!(took(40.0), "40s");
        assert_eq!(took(100.0), "1m 40s");
        assert_eq!(took(120.0), "2m");
        assert_eq!(took(3900.0), "1h 5m");
    }
}
