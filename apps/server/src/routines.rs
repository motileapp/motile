//! A bot's routines: when each runs next in its time zone, the checks a watch runs, what the bot
//! is told when one runs, and where they are kept.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use motile_protocol::wire::{
    Day, MissedRuns, NewRoutine, Routine, RoutineChange, RoutineRun, Trigger, WatchCheck, WatchChecked, whole_days,
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::agents::environment::Environment;
use crate::store::{Store, as_text, from_text};

pub const TIDY_MEMORY: &str = "Tidy memory";
pub const TIDY_MEMORY_AT: &str = "03:00";
pub const TIDY_MEMORY_PROMPT: &str = "Tidy your memory: merge the lines of MEMORY.md that say the same thing, keeping \
     the earliest date, drop the ones that are stale or no longer true, move long ones into memory/<topic>.md, and \
     keep it short and the newest first. Don't make up dates for lines that have none, and leave memory/journal/ \
     as it is. If it needs no change, call nothing_new.";
/// A run due longer ago than this was missed: the server was off or asleep at the time.
pub const MISSED_AFTER: f64 = 5.0 * 60.0;
/// How many failed runs in a row pause a routine.
pub const PAUSES_AFTER: u32 = 3;
/// How long a run may wait for the user's approval before it is skipped.
pub const APPROVAL_WAITS: f64 = 3600.0;
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of what a check returned the bot is told.
const CHECK_CHARS: usize = 4000;
const NAME_CHARS: usize = 80;
const PROMPT_CHARS: usize = 20_000;

/// The time routines are run by: the server's clock, unless a test set it.
#[derive(Default)]
pub struct Clock {
    set: std::sync::Mutex<Option<f64>>,
    changed: tokio::sync::Notify,
}

impl Clock {
    pub fn now(&self) -> f64 {
        self.lock().unwrap_or_else(motile_protocol::now)
    }

    /// Stops the clock at `at`, and has the routines looked at again.
    pub fn set(&self, at: f64) {
        *self.lock() = Some(at);
        self.changed.notify_one();
    }

    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<f64>> {
        self.set.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A routine as the server keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineRecord {
    pub bot_id: String,
    pub routine: Routine,
    /// A digest of what the watch's check last returned.
    pub watched: Option<String>,
    /// When it fell due and waits behind the turn that runs.
    pub due_at: Option<f64>,
}

/// The routine every bot is made with.
pub fn tidy_memory(bot_id: &str, time_zone: &str, now: f64) -> RoutineRecord {
    let trigger = Trigger::Daily { at: TIDY_MEMORY_AT.to_string() };
    let routine = Routine {
        id: uuid::Uuid::new_v4().to_string(),
        name: TIDY_MEMORY.to_string(),
        prompt: TIDY_MEMORY_PROMPT.to_string(),
        next_run_at: next_run(&trigger, time_zone, now),
        trigger,
        enabled: true,
        time_zone: time_zone.to_string(),
        missed: MissedRuns::Skip,
        failures: 0,
        last_run: None,
        checked: None,
        built_in: true,
        created_at: now,
    };
    RoutineRecord { bot_id: bot_id.to_string(), routine, watched: None, due_at: None }
}

/// A new routine of the bot, its times in `bot_zone` unless it names another.
pub fn new_routine(bot_id: &str, bot_zone: &str, new: NewRoutine, now: f64) -> anyhow::Result<RoutineRecord> {
    let id = match new.id {
        Some(id) if uuid::Uuid::parse_str(&id).is_err() => bail!("{id} isn't a routine's id."),
        Some(id) => id,
        None => uuid::Uuid::new_v4().to_string(),
    };
    let time_zone = new.time_zone.filter(|zone| !zone.trim().is_empty()).unwrap_or_else(|| bot_zone.to_string());
    let routine = Routine {
        id,
        name: String::new(),
        prompt: String::new(),
        trigger: new.trigger,
        enabled: true,
        time_zone,
        missed: new.missed,
        failures: 0,
        next_run_at: None,
        last_run: None,
        checked: None,
        built_in: false,
        created_at: now,
    };
    let mut record = RoutineRecord { bot_id: bot_id.to_string(), routine, watched: None, due_at: None };
    let change = RoutineChange { name: Some(new.name), prompt: Some(new.prompt), ..RoutineChange::default() };
    change_routine(&mut record, change, now)?;
    Ok(record)
}

/// Changes the routine, checked, and works out when it runs next.
pub fn change_routine(record: &mut RoutineRecord, change: RoutineChange, now: f64) -> anyhow::Result<()> {
    let mut routine = record.routine.clone();
    if let Some(name) = change.name {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || name.chars().count() > NAME_CHARS {
            bail!("A routine needs a name of up to {NAME_CHARS} characters.");
        }
        routine.name = name;
    }
    if let Some(prompt) = change.prompt {
        if prompt.trim().is_empty() || prompt.chars().count() > PROMPT_CHARS {
            bail!("A routine needs a prompt of up to {PROMPT_CHARS} characters: what you are told when it runs.");
        }
        routine.prompt = prompt.trim().to_string();
    }
    let retimed = change.trigger.is_some() || change.time_zone.is_some() || change.enabled == Some(true);
    if let Some(trigger) = change.trigger {
        routine.trigger = trigger;
    }
    if let Some(time_zone) = change.time_zone {
        routine.time_zone = time_zone;
    }
    if let Some(missed) = change.missed {
        routine.missed = missed;
    }
    if let Some(enabled) = change.enabled {
        if enabled && !routine.enabled {
            routine.failures = 0;
        }
        routine.enabled = enabled;
    }
    checked(&routine.trigger, &routine.time_zone)?;
    if retimed || routine.next_run_at.is_none() {
        routine.next_run_at = first_run(&routine, now);
    }
    if !routine.enabled {
        routine.next_run_at = None;
        record.due_at = None;
    }
    if !matches!(routine.trigger, Trigger::Watch { .. }) {
        record.watched = None;
        routine.checked = None;
    }
    record.routine = routine;
    Ok(())
}

fn checked(trigger: &Trigger, time_zone: &str) -> anyhow::Result<()> {
    TimeZone::get(time_zone).with_context(|| format!("{time_zone} isn't a time zone, such as Europe/London."))?;
    match trigger {
        Trigger::Daily { at } => {
            clock(at)?;
        }
        Trigger::Weekly { days, at } => {
            clock(at)?;
            if days.is_empty() {
                bail!("A weekly routine runs on at least one day.");
            }
        }
        Trigger::Every { minutes, .. } | Trigger::Watch { every_minutes: minutes, .. } if *minutes == 0 => {
            bail!("A routine runs at most every minute.");
        }
        Trigger::Every { minutes, at: Some(at) } => {
            clock(at)?;
            if whole_days(*minutes).is_none() {
                bail!(
                    "Only a routine that runs every so many whole days, of 1440 minutes each, runs at a time of day."
                );
            }
        }
        Trigger::Every { at: None, .. } => {}
        Trigger::Watch { check: WatchCheck::Command(command), .. } if command.trim().is_empty() => {
            bail!("A watch needs a command to run.");
        }
        Trigger::Watch { check: WatchCheck::Url(url), .. }
            if !(url.starts_with("http://") || url.starts_with("https://")) =>
        {
            bail!("A watch fetches an http:// or https:// address.");
        }
        Trigger::Watch { .. } => {}
        Trigger::Unknown => bail!("That isn't a trigger this server knows."),
    }
    Ok(())
}

/// "09:00" as hours and minutes.
fn clock(at: &str) -> anyhow::Result<(i8, i8)> {
    let parsed = at.split_once(':').and_then(|(hours, minutes)| Some((hours.parse().ok()?, minutes.parse().ok()?)));
    match parsed {
        Some((hours, minutes)) if (0..24).contains(&hours) && (0..60).contains(&minutes) => Ok((hours, minutes)),
        _ => bail!("{at} isn't a time of day as HH:MM, such as 09:00."),
    }
}

/// When the routine runs next after `after`, its times read in `time_zone`. A time a change of the
/// clocks skips runs as the clocks go on; one they repeat runs the first time.
pub fn next_run(trigger: &Trigger, time_zone: &str, after: f64) -> Option<f64> {
    let on_days = |days: &[Day], at: &str| {
        let zone = TimeZone::get(time_zone).ok()?;
        let mut date = date_in(&zone, after)?;
        for _ in 0..8 {
            let day = Day::ALL[date.weekday().to_monday_zero_offset() as usize];
            if days.contains(&day) {
                let at = time_on(date, at, &zone)?;
                if at > after {
                    return Some(at);
                }
            }
            date = date.tomorrow().ok()?;
        }
        None
    };
    match trigger {
        Trigger::Daily { at } => on_days(&Day::ALL, at),
        Trigger::Weekly { days, at } => on_days(days, at),
        Trigger::Every { minutes, at: Some(at) } => {
            let zone = TimeZone::get(time_zone).ok()?;
            let days = i64::from(whole_days(*minutes)?);
            time_on(date_in(&zone, after)?.checked_add(days.days()).ok()?, at, &zone)
        }
        Trigger::Every { minutes, .. } | Trigger::Watch { every_minutes: minutes, .. } => {
            Some(after + f64::from(*minutes) * 60.0)
        }
        Trigger::Unknown => None,
    }
}

/// When a routine made, changed or switched on at `now` runs first. One that runs every few days at a
/// time of day counts them from its last run, or from when it was made, and from `now` once they have
/// passed.
pub fn first_run(routine: &Routine, now: f64) -> Option<f64> {
    let next = |after| next_run(&routine.trigger, &routine.time_zone, after);
    if !matches!(routine.trigger, Trigger::Every { at: Some(_), .. }) {
        return next(now);
    }
    let since = routine.last_run.as_ref().map_or(routine.created_at, |run| run.at);
    next(since).filter(|at| *at > now).or_else(|| next(now))
}

/// When the routine that was due at `due` runs next after `now`. One that runs every few days at a
/// time of day keeps to its days, however late it ran.
pub fn run_after(trigger: &Trigger, time_zone: &str, due: f64, now: f64) -> Option<f64> {
    let Trigger::Every { minutes, at: Some(at) } = trigger else { return next_run(trigger, time_zone, now) };
    let days = i64::from(whole_days(*minutes)?);
    let zone = TimeZone::get(time_zone).ok()?;
    let first = date_in(&zone, due)?;
    let passed = i64::from((date_in(&zone, now)? - first).get_days());
    let rounds = (passed / days).max(1);
    (rounds..=rounds + 1)
        .filter_map(|round| time_on(first.checked_add((round * days).days()).ok()?, at, &zone))
        .find(|at| *at > now)
}

fn date_in(zone: &TimeZone, at: f64) -> Option<Date> {
    Some(jiff::Timestamp::from_second(at as i64).ok()?.to_zoned_datetime(zone.clone()).date())
}

/// "09:00" on `date` in `zone`.
fn time_on(date: Date, at: &str, zone: &TimeZone) -> Option<f64> {
    let (hours, minutes) = clock(at).ok()?;
    let at = date.at(hours, minutes, 0, 0).to_zoned_datetime(zone.clone()).ok()?;
    Some(at.timestamp().as_second() as f64)
}

/// What the bot is told when the routine runs, with what its check returned when it is a watch.
pub fn run_prompt(routine: &Routine, returned: Option<&str>) -> String {
    let mut prompt = format!("The routine \"{}\" runs now. {}", routine.name, routine.prompt);
    if let (Trigger::Watch { check, .. }, Some(returned)) = (&routine.trigger, returned) {
        let returned = cut_short(returned);
        prompt += &format!("\n\nIts check, `{}`, returns something new:\n\n```\n{returned}\n```", check.text());
    }
    prompt
}

fn cut_short(returned: &str) -> String {
    match returned.char_indices().nth(CHECK_CHARS) {
        Some((at, _)) => format!("{}\n[cut short]", &returned[..at]),
        None => returned.to_string(),
    }
}

/// A watch's check that ran: what it returned, or why it couldn't run.
pub struct Check {
    pub at: f64,
    pub returned: anyhow::Result<String>,
}

impl Check {
    /// Notes the check on the watch, and whether what it returned changed since the one before.
    pub fn note(&self, record: &mut RoutineRecord) -> bool {
        record.routine.checked = Some(WatchChecked { at: self.at, failed: self.returned.is_err() });
        let Ok(returned) = &self.returned else { return false };
        let before = record.watched.replace(digest(returned));
        before.is_some() && before != record.watched
    }

    /// What the bot that made or changed the watch is told its check returns now.
    pub fn told(&self) -> Option<String> {
        self.returned.as_deref().ok().map(cut_short)
    }
}

/// The check of a watch.
pub fn watched(trigger: &Trigger) -> Option<&WatchCheck> {
    match trigger {
        Trigger::Watch { check, .. } => Some(check),
        _ => None,
    }
}

/// What the bot says in its chat once the routine pauses.
pub fn paused_message(name: &str) -> String {
    format!(
        "I paused the routine \"{name}\": its last {PAUSES_AFTER} runs failed. Switch it back on in Routines once it can work."
    )
}

/// Runs the watch's check: the command in the bot's home folder, or the page fetched. What it
/// returned, or why it couldn't run.
pub async fn run_check(check: &WatchCheck, home: &Path, environment: &Environment) -> anyhow::Result<String> {
    match check {
        WatchCheck::Command(command) => {
            let mut process = crate::platform::shell_script(command)?;
            process
                .current_dir(home)
                .env_clear()
                .envs(&environment.variables)
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true);
            let output = tokio::time::timeout(CHECK_TIMEOUT, process.output())
                .await
                .context("The check took over a minute.")??;
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text += &String::from_utf8_lossy(&output.stderr);
            if !output.status.success() {
                text = format!("{}\n{text}", output.status);
            }
            Ok(text)
        }
        WatchCheck::Url(url) => {
            let client = reqwest::Client::builder().timeout(CHECK_TIMEOUT).build()?;
            let response = client.get(url).send().await?;
            let status = response.status();
            let body = response.text().await?;
            Ok(match status.is_success() {
                true => body,
                false => format!("HTTP {status}\n{body}"),
            })
        }
    }
}

pub fn digest(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The routines `filter` picks, the oldest first.
pub(crate) fn routines_where<P: rusqlite::Params>(
    connection: &Connection,
    filter: &str,
    parameters: P,
) -> rusqlite::Result<Vec<RoutineRecord>> {
    let filter = if filter.is_empty() { String::new() } else { format!("WHERE {filter}") };
    let mut statement = connection.prepare(&format!(
        "SELECT id, bot_id, name, prompt, trigger, enabled, time_zone, missed, failures, next_run_at, last_run,
                built_in, created_at, watched, due_at, checked
         FROM routines {filter} ORDER BY created_at"
    ))?;
    let routines = statement.query_map(parameters, |row| {
        let built_in: bool = row.get(11)?;
        let prompt: String = row.get(3)?;
        let routine = Routine {
            id: row.get(0)?,
            name: row.get(2)?,
            prompt: if prompt.is_empty() && built_in { TIDY_MEMORY_PROMPT.to_string() } else { prompt },
            trigger: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or(Trigger::Unknown),
            enabled: row.get(5)?,
            time_zone: row.get(6)?,
            missed: from_text(&row.get::<_, String>(7)?).unwrap_or_default(),
            failures: row.get(8)?,
            next_run_at: row.get(9)?,
            last_run: row.get::<_, Option<String>>(10)?.and_then(|run| serde_json::from_str::<RoutineRun>(&run).ok()),
            checked: row
                .get::<_, Option<String>>(15)?
                .and_then(|checked| serde_json::from_str::<WatchChecked>(&checked).ok()),
            built_in,
            created_at: row.get(12)?,
        };
        Ok(RoutineRecord { bot_id: row.get(1)?, routine, watched: row.get(13)?, due_at: row.get(14)? })
    })?;
    routines.collect()
}

impl Store {
    pub fn load_routines(&self) -> rusqlite::Result<Vec<RoutineRecord>> {
        routines_where(&self.connection(), "", [])
    }

    pub fn save_routine(&self, record: &RoutineRecord) -> rusqlite::Result<()> {
        Self::write_routine(&self.connection(), record)
    }

    pub(crate) fn write_routine(connection: &Connection, record: &RoutineRecord) -> rusqlite::Result<()> {
        let routine = &record.routine;
        connection.execute(
            "INSERT INTO routines (id, bot_id, name, prompt, trigger, enabled, time_zone, missed, failures, next_run_at,
                                   last_run, built_in, created_at, watched, due_at, checked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT (id) DO UPDATE SET bot_id = ?2, name = ?3, prompt = ?4, trigger = ?5, enabled = ?6,
                 time_zone = ?7, missed = ?8, failures = ?9, next_run_at = ?10, last_run = ?11, built_in = ?12,
                 created_at = ?13, watched = ?14, due_at = ?15, checked = ?16",
            params![
                routine.id,
                record.bot_id,
                routine.name,
                // A built-in routine that keeps the server's prompt follows it as it changes.
                if routine.built_in && routine.prompt == TIDY_MEMORY_PROMPT { "" } else { routine.prompt.as_str() },
                serde_json::to_string(&routine.trigger).unwrap_or_default(),
                routine.enabled,
                routine.time_zone,
                as_text(&routine.missed),
                routine.failures,
                routine.next_run_at,
                routine.last_run.as_ref().and_then(|run| serde_json::to_string(run).ok()),
                routine.built_in,
                routine.created_at,
                record.watched,
                record.due_at,
                routine.checked.as_ref().and_then(|checked| serde_json::to_string(checked).ok()),
            ],
        )?;
        Ok(())
    }

    pub fn delete_routine(&self, routine_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM routines WHERE id = ?1", [routine_id])?;
        Ok(())
    }

    pub fn delete_routines_of(&self, bot_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM routines WHERE bot_id = ?1", [bot_id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::RunOutcome;

    fn at(text: &str) -> f64 {
        text.parse::<jiff::Timestamp>().unwrap().as_second() as f64
    }

    #[test]
    fn a_daily_routine_runs_at_its_time_in_its_zone_across_a_change_of_the_clocks() {
        let daily = |at: &str| Trigger::Daily { at: at.to_string() };
        let next = |trigger: &Trigger, after: &str| next_run(trigger, "Europe/London", at(after)).unwrap();
        assert_eq!(next(&daily("09:00"), "2026-12-07T08:00:00Z"), at("2026-12-07T09:00:00Z"));
        assert_eq!(next(&daily("09:00"), "2026-12-07T09:00:00Z"), at("2026-12-08T09:00:00Z"));
        // The clocks go forward on 29 March 2026 and back on 25 October.
        assert_eq!(next(&daily("09:00"), "2026-03-28T12:00:00Z"), at("2026-03-29T08:00:00Z"));
        assert_eq!(
            next(&daily("01:30"), "2026-03-28T12:00:00Z"),
            at("2026-03-29T01:30:00Z"),
            "a skipped time runs as the clocks go on"
        );
        assert_eq!(
            next(&daily("01:30"), "2026-10-24T12:00:00Z"),
            at("2026-10-25T00:30:00Z"),
            "a repeated time runs the first time"
        );
        let tokyo = next_run(&daily("09:00"), "Asia/Tokyo", at("2026-12-07T08:00:00Z")).unwrap();
        assert_eq!(tokyo, at("2026-12-08T00:00:00Z"));
    }

    #[test]
    fn a_routine_runs_at_its_time_in_the_bots_zone_when_it_names_none() {
        let monday_noon = at("2026-12-07T12:00:00Z");
        let tidy = tidy_memory("b", "Europe/Istanbul", monday_noon).routine;
        assert_eq!(tidy.next_run_at, Some(at("2026-12-08T00:00:00Z")), "3:00 in Istanbul is midnight UTC");
        let new = NewRoutine {
            id: None,
            name: "Check the deploys".into(),
            prompt: "Check the deploys.".into(),
            trigger: Trigger::Weekly { days: vec![Day::Mon, Day::Thu], at: "09:00".into() },
            time_zone: None,
            missed: MissedRuns::RunOnce,
        };
        let weekly = new_routine("b", "Europe/Istanbul", new, monday_noon).unwrap().routine;
        assert_eq!(weekly.next_run_at, Some(at("2026-12-10T06:00:00Z")));
    }

    #[test]
    fn a_weekly_routine_runs_on_its_days_and_the_others_every_so_often() {
        let weekly = Trigger::Weekly { days: vec![Day::Mon, Day::Thu], at: "09:00".into() };
        // Monday 7 December 2026.
        assert_eq!(next_run(&weekly, "UTC", at("2026-12-07T10:00:00Z")), Some(at("2026-12-10T09:00:00Z")));
        assert_eq!(next_run(&weekly, "UTC", at("2026-12-10T10:00:00Z")), Some(at("2026-12-14T09:00:00Z")));
        assert_eq!(next_run(&Trigger::Every { minutes: 15, at: None }, "UTC", 100.0), Some(1000.0));
    }

    #[test]
    fn a_routine_every_few_days_keeps_its_days_and_its_time_however_late_it_runs() {
        let every = Trigger::Every { minutes: 3 * 1440, at: Some("09:00".into()) };
        let after = |due: &str, now: &str| run_after(&every, "Europe/London", at(due), at(now)).unwrap();
        assert_eq!(after("2026-12-08T09:00:00Z", "2026-12-08T09:00:20Z"), at("2026-12-11T09:00:00Z"));
        assert_eq!(
            after("2026-12-08T09:00:00Z", "2026-12-14T08:00:00Z"),
            at("2026-12-14T09:00:00Z"),
            "the server was off for days"
        );
        assert_eq!(after("2026-12-08T09:00:00Z", "2026-12-14T09:30:00Z"), at("2026-12-17T09:00:00Z"));
        // The clocks go forward on 29 March 2026.
        assert_eq!(after("2026-03-27T09:00:00Z", "2026-03-27T09:00:20Z"), at("2026-03-30T08:00:00Z"));
        let hourly = Trigger::Every { minutes: 60, at: None };
        assert_eq!(run_after(&hourly, "UTC", 0.0, 20.0), Some(3620.0));
    }

    #[test]
    fn a_routine_every_few_days_first_runs_that_many_days_after_its_last_run_or_after_it_was_made() {
        let every = |days: u32, at: &str| Trigger::Every { minutes: days * 1440, at: Some(at.into()) };
        let new = NewRoutine {
            id: None,
            name: "Report the ratings".into(),
            prompt: "Report the ratings.".into(),
            trigger: every(3, "08:00"),
            time_zone: None,
            missed: MissedRuns::RunOnce,
        };
        let now = at("2027-01-02T10:00:00Z");
        let mut record = new_routine("b", "UTC", new, now).unwrap();
        assert_eq!(record.routine.next_run_at, Some(at("2027-01-05T08:00:00Z")));

        let mut changed = |last_run: Option<&str>, change: RoutineChange, now: &str| {
            let run = |started| RoutineRun { at: at(started), took: 60.0, outcome: RunOutcome::Done };
            record.routine.last_run = last_run.map(run);
            change_routine(&mut record, change, at(now)).unwrap();
            record.routine.next_run_at
        };
        let to = |trigger| RoutineChange { trigger: Some(trigger), ..RoutineChange::default() };
        let switch = |on| RoutineChange { enabled: Some(on), ..RoutineChange::default() };
        let (today, tomorrow) = ("2027-01-02T10:10:00Z", "2027-01-03T10:10:00Z");
        assert_eq!(changed(None, to(every(3, "11:00")), today), Some(at("2027-01-05T11:00:00Z")), "not today at 11:00");
        assert_eq!(changed(None, to(every(3, "08:00")), tomorrow), Some(at("2027-01-05T08:00:00Z")), "on the same day");
        let ran = Some("2027-01-01T11:00:00Z");
        assert_eq!(changed(ran, to(every(3, "08:30")), today), Some(at("2027-01-04T08:30:00Z")));
        assert_eq!(changed(ran, to(every(7, "08:30")), today), Some(at("2027-01-08T08:30:00Z")));
        assert_eq!(changed(ran, switch(false), today), None);
        assert_eq!(changed(ran, switch(true), today), Some(at("2027-01-08T08:30:00Z")));
        let long_ago = Some("2026-12-01T08:30:00Z");
        assert_eq!(changed(long_ago, switch(true), today), Some(at("2027-01-09T08:30:00Z")));
    }

    #[test]
    fn a_routine_is_checked_before_it_is_kept() {
        let new = |trigger, time_zone: Option<&str>| NewRoutine {
            id: None,
            name: "Check the deploys".into(),
            prompt: "Check the deploys.".into(),
            trigger,
            time_zone: time_zone.map(String::from),
            missed: MissedRuns::RunOnce,
        };
        let made = |trigger, zone| new_routine("b", "Europe/London", new(trigger, zone), 0.0);
        assert_eq!(made(Trigger::Daily { at: "9:00".into() }, None).unwrap().routine.time_zone, "Europe/London");
        assert!(made(Trigger::Daily { at: "25:00".into() }, None).is_err());
        assert!(made(Trigger::Daily { at: "09:00".into() }, Some("Mars/Olympus")).is_err());
        assert!(made(Trigger::Weekly { days: vec![], at: "09:00".into() }, None).is_err());
        assert!(made(Trigger::Every { minutes: 0, at: None }, None).is_err());
        let at_nine = |minutes| Trigger::Every { minutes, at: Some("09:00".into()) };
        assert!(made(at_nine(2 * 1440), None).is_ok());
        assert!(made(at_nine(0), None).is_err());
        assert!(made(at_nine(720), None).is_err());
        assert!(made(Trigger::Every { minutes: 1440, at: Some("soon".into()) }, None).is_err());
        let watch = |check| Trigger::Watch { check, every_minutes: 15 };
        assert!(made(watch(WatchCheck::Url("ftp://example.com".into())), None).is_err());
        let watched = made(watch(WatchCheck::Command("git log -1".into())), Some("Asia/Tokyo")).unwrap();
        assert_eq!((watched.routine.time_zone.as_str(), watched.routine.next_run_at), ("Asia/Tokyo", Some(900.0)));
    }

    #[test]
    fn a_watch_tells_the_bot_what_its_check_returned_cut_short() {
        let mut routine = tidy_memory("b", "UTC", 0.0).routine;
        assert!(run_prompt(&routine, None).starts_with("The routine \"Tidy memory\" runs now. Tidy your memory"));
        routine.trigger = Trigger::Watch { check: WatchCheck::Command("git log -1".into()), every_minutes: 5 };
        let prompt = run_prompt(&routine, Some(&"x".repeat(5000)));
        assert!(prompt.contains("Its check, `git log -1`, returns something new"));
        assert!(prompt.contains("[cut short]") && prompt.len() < routine.prompt.len() + 4200);
    }
}
