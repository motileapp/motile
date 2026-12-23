//! When a thread's snooze ends: the choices the menus offer, a time the user writes ("7 days 16:00"),
//! or a day and a time picked from a calendar.

mod written;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The preference that keeps the user's times, unset while they are the ones Motile comes with.
pub const TIMES: &str = "threads.snoozeTimes";

/// When a day starts, for a snooze that says no time.
const DAY_STARTS: &str = "09:00";
const HOURS: [u32; 3] = [1, 3, 6];

/// The times of day the menus' days wake at, "09:00", which the user sets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Times {
    pub tomorrow: String,
    pub next_week: String,
}

impl Default for Times {
    fn default() -> Self {
        Self { tomorrow: DAY_STARTS.into(), next_week: DAY_STARTS.into() }
    }
}

/// When a snooze ends, whenever it is picked. An `at` is a time of day, "18:00".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Choice {
    Hours { hours: u32 },
    Tomorrow { at: String },
    NextWeek { at: String },
}

/// What a menu says after a choice's label: nothing, its time, or its weekday and time.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    Nothing,
    Time,
    Weekday,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Preset {
    pub label: String,
    /// When it wakes if it is picked now, in seconds since 1970.
    pub until: f64,
    pub shows: Shows,
    pub choice: Choice,
}

/// A time to snooze until, as the picker lists it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub until: f64,
}

impl Choice {
    pub fn label(&self) -> String {
        match self {
            Self::Hours { hours: 1 } => "In 1 Hour".into(),
            Self::Hours { hours } => format!("In {hours} Hours"),
            Self::Tomorrow { .. } => "Tomorrow".into(),
            Self::NextWeek { .. } => "Next Week".into(),
        }
    }

    /// When it ends if it is picked `now`.
    pub fn until(&self, now: DateTime<Local>) -> Option<f64> {
        let today = now.date_naive();
        let until = match self {
            Self::Hours { hours } => Some(now + Duration::hours(i64::from(*hours))),
            Self::Tomorrow { at } => on(today + Duration::days(1), at),
            Self::NextWeek { at } => on(next(Weekday::Mon, today), at),
        };
        until.map(|until| until.timestamp() as f64)
    }

    fn preset(self, now: DateTime<Local>) -> Option<Preset> {
        let shows = match self {
            Self::Hours { .. } => Shows::Nothing,
            Self::Tomorrow { .. } => Shows::Time,
            Self::NextWeek { .. } => Shows::Weekday,
        };
        Some(Preset { label: self.label(), until: self.until(now)?, shows, choice: self })
    }
}

/// The user's times as the preference `kept` has them, Motile's own in place of those that can't be read.
pub fn times(kept: Option<&Value>) -> Times {
    let own = Times::default();
    let read = |key: &str, own: String| {
        let at = kept.and_then(|kept| time_of_day(kept.get(key)?.as_str()?));
        at.map_or(own, |at| at.format("%H:%M").to_string())
    };
    Times { tomorrow: read("tomorrow", own.tomorrow), next_week: read("next_week", own.next_week) }
}

/// What a snooze menu offers, in the sections it draws: the hours, then the days.
pub fn menu(times: &Times, now: DateTime<Local>) -> Vec<Vec<Preset>> {
    let hours = HOURS.map(|hours| Choice::Hours { hours });
    let days = [Choice::Tomorrow { at: times.tomorrow.clone() }, Choice::NextWeek { at: times.next_week.clone() }];
    let presets = |choices: Vec<Choice>| choices.into_iter().filter_map(|choice| choice.preset(now)).collect();
    vec![presets(hours.into()), presets(days.into())]
}

/// What the picker lists for what is written: the menu's choices and a month from now before
/// anything is, and nothing when it can't be read.
pub fn suggestions(text: &str, times: &Times, now: DateTime<Local>) -> Vec<Suggestion> {
    if !text.trim().is_empty() {
        return written::read(text, times, now);
    }
    let presets = menu(times, now).into_iter().flatten();
    presets
        .map(|preset| Suggestion { title: preset.label, until: preset.until })
        .chain(written::read("1 month", times, now))
        .collect()
}

/// The first such weekday after `today`.
fn next(weekday: Weekday, today: NaiveDate) -> NaiveDate {
    let ahead = weekday.days_since(today.weekday());
    today + Duration::days(i64::from(if ahead == 0 { 7 } else { ahead }))
}

fn on(day: NaiveDate, at: &str) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&day.and_time(time_of_day(at)?)).earliest()
}

/// When a snooze the user set ends: a day ("2026-11-06") and a time of it ("9:30", "21:30",
/// "9pm", "9:30 am"), which must be to come.
pub fn custom(day: &str, time: &str, now: DateTime<Local>) -> Result<f64, String> {
    let day = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").map_err(|_| "Pick a day.".to_string())?;
    let time = time_of_day(time).ok_or_else(|| "Write a time like 9:30 or 6 pm.".to_string())?;
    let until = Local.from_local_datetime(&day.and_time(time)).earliest().ok_or("That time doesn't exist here.")?;
    if until <= now {
        return Err("Pick a time that is still to come.".to_string());
    }
    Ok(until.timestamp() as f64)
}

fn time_of_day(text: &str) -> Option<NaiveTime> {
    let text = text.trim().to_lowercase().replace('.', ":");
    let (clock, half) = match text.strip_suffix("am").or_else(|| text.strip_suffix('a')) {
        Some(clock) => (clock.trim(), Some(0)),
        None => match text.strip_suffix("pm").or_else(|| text.strip_suffix('p')) {
            Some(clock) => (clock.trim(), Some(12)),
            None => (text.as_str(), None),
        },
    };
    let (hour, minute) = clock.split_once(':').unwrap_or((clock, "0"));
    let (hour, minute): (u32, u32) = (hour.trim().parse().ok()?, minute.trim().parse().ok()?);
    let hour = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(offset) => hour % 12 + offset,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Ask {
    /// What a menu offers: the preference in, `menu`'s sections out.
    Menu {
        times: Option<Value>,
    },
    /// What the picker lists for what is written.
    Suggestions {
        text: String,
        times: Option<Value>,
    },
    /// When a choice ends if it is picked now.
    Until {
        choice: Choice,
    },
    Custom {
        day: String,
        time: String,
    },
    /// The times as the settings show them.
    Times {
        times: Option<Value>,
    },
}

/// Answers a client's question about a snooze: JSON in, JSON out.
pub fn snooze_json(input: &str) -> String {
    let now = Local::now();
    let answer: Value = match serde_json::from_str(input) {
        Ok(Ask::Menu { times: kept }) => json!({ "sections": menu(&times(kept.as_ref()), now) }),
        Ok(Ask::Suggestions { text, times: kept }) => {
            json!({ "suggestions": suggestions(&text, &times(kept.as_ref()), now) })
        }
        Ok(Ask::Until { choice }) => json!({ "until": choice.until(now) }),
        Ok(Ask::Custom { day, time }) => match custom(&day, &time, now) {
            Ok(until) => json!({ "until": until }),
            Err(error) => json!({ "error": error }),
        },
        Ok(Ask::Times { times: kept }) => json!(times(kept.as_ref())),
        Err(error) => json!({ "error": error.to_string() }),
    };
    answer.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(day: &str, time: &str) -> DateTime<Local> {
        let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
        Local.from_local_datetime(&day.and_time(time_of_day(time).unwrap())).earliest().unwrap()
    }

    fn seconds(day: &str, time: &str) -> f64 {
        local(day, time).timestamp() as f64
    }

    /// What a Wednesday at two in the afternoon suggests for `text`: "In 2 Days, 2026-11-06 09:00".
    fn suggested(text: &str) -> Vec<String> {
        let times = Times { tomorrow: "08:00".into(), next_week: "10:00".into() };
        let line = |suggestion: Suggestion| {
            let at = Local.timestamp_opt(suggestion.until as i64, 0).unwrap();
            format!("{}, {}", suggestion.title, at.format("%Y-%m-%d %H:%M"))
        };
        suggestions(text, &times, local("2026-11-04", "14:00")).into_iter().map(line).collect()
    }

    #[test]
    fn the_menu_offers_three_hours_and_two_days() {
        let times = Times { tomorrow: "08:00".into(), ..Times::default() };
        let sections = menu(&times, local("2026-11-04", "14:00"));

        let offered: Vec<Vec<(&str, f64, Shows)>> = sections
            .iter()
            .map(|section| section.iter().map(|preset| (preset.label.as_str(), preset.until, preset.shows)).collect())
            .collect();
        let hours = vec![
            ("In 1 Hour", seconds("2026-11-04", "15:00"), Shows::Nothing),
            ("In 3 Hours", seconds("2026-11-04", "17:00"), Shows::Nothing),
            ("In 6 Hours", seconds("2026-11-04", "20:00"), Shows::Nothing),
        ];
        let days = vec![
            ("Tomorrow", seconds("2026-11-05", "8:00"), Shows::Time),
            ("Next Week", seconds("2026-11-09", "9:00"), Shows::Weekday),
        ];
        assert_eq!(offered, [hours, days]);
    }

    #[test]
    fn a_choice_is_timed_from_when_it_is_picked() {
        let monday = local("2026-11-09", "8:00");
        assert_eq!(Choice::Hours { hours: 1 }.until(monday), Some(seconds("2026-11-09", "9:00")));
        assert_eq!(Choice::NextWeek { at: "09:00".into() }.until(monday), Some(seconds("2026-11-16", "9:00")));
    }

    #[test]
    fn the_kept_times_stand_for_motiles_own_where_they_can_be_read() {
        let kept = json!({ "tomorrow": "8:30", "next_week": "25:00" });
        assert_eq!(times(Some(&kept)), Times { tomorrow: "08:30".into(), next_week: "09:00".into() });
        assert_eq!(times(Some(&Value::Null)), Times::default());
        assert_eq!(times(None), Times::default());
    }

    #[test]
    fn nothing_written_suggests_the_menus_choices_and_a_month() {
        let expected = [
            "In 1 Hour, 2026-11-04 15:00",
            "In 3 Hours, 2026-11-04 17:00",
            "In 6 Hours, 2026-11-04 20:00",
            "Tomorrow, 2026-11-05 08:00",
            "Next Week, 2026-11-09 10:00",
            "In 1 Month, 2026-12-04 09:00",
        ];
        assert_eq!(suggested(" "), expected);
    }

    #[test]
    fn what_is_written_is_read_as_a_time_to_come() {
        let read = [
            ("7 days 16:00", "In 7 Days, 2026-11-11 16:00"),
            ("3 days later at 09:00", "In 3 Days, 2026-11-07 09:00"),
            ("in 3 hours", "In 3 Hours, 2026-11-04 17:00"),
            ("1h30m", "In 1 Hour 30 Minutes, 2026-11-04 15:30"),
            ("90 min", "In 90 Minutes, 2026-11-04 15:30"),
            ("for an hour", "In 1 Hour, 2026-11-04 15:00"),
            ("a month from now", "In 1 Month, 2026-12-04 09:00"),
            ("2w", "In 2 Weeks, 2026-11-18 09:00"),
            ("4pm", "Today, 2026-11-04 16:00"),
            ("9 am", "Tomorrow, 2026-11-05 09:00"),
            ("16:00", "Today, 2026-11-04 16:00"),
            ("09:00", "Tomorrow, 2026-11-05 09:00"),
            ("tonight", "Tonight, 2026-11-04 20:00"),
            ("this evening", "Today, 2026-11-04 18:00"),
            ("tomorrow", "Tomorrow, 2026-11-05 08:00"),
            ("tomorrow evening", "Tomorrow, 2026-11-05 18:00"),
            ("on Friday", "Friday, 2026-11-06 09:00"),
            ("fri 4pm", "Friday, 2026-11-06 16:00"),
            ("next friday", "November 13, 2026-11-13 09:00"),
            ("next tuesday", "Tuesday, 2026-11-10 09:00"),
            ("weekend", "Saturday, 2026-11-07 09:00"),
            ("next week", "Next Week, 2026-11-09 10:00"),
            ("next month", "Next Month, 2026-12-01 09:00"),
            ("Dec 3", "December 3, 2026-12-03 09:00"),
            ("Jan 3 10am", "January 3, 2027, 2027-01-03 10:00"),
            ("until 3rd of january, 22:15", "January 3, 2027, 2027-01-03 22:15"),
            ("feb 9 2028", "February 9, 2028, 2028-02-09 09:00"),
            ("2026-12-30 18:30", "December 30, 2026-12-30 18:30"),
            ("the 2nd", "December 2, 2026-12-02 09:00"),
        ];
        for (text, expected) in read {
            assert_eq!(suggested(text), [expected], "{text}");
        }
    }

    #[test]
    fn what_may_mean_several_times_suggests_each() {
        let two = [
            "In 2 Hours, 2026-11-04 16:00",
            "In 2 Days, 2026-11-06 09:00",
            "In 2 Weeks, 2026-11-18 09:00",
            "Tomorrow, 2026-11-05 02:00",
            "Tomorrow, 2026-11-05 14:00",
        ];
        assert_eq!(suggested("2"), two);
        assert_eq!(suggested("in 2"), two);
        assert_eq!(suggested("4:30"), ["Today, 2026-11-04 16:30", "Tomorrow, 2026-11-05 04:30"]);
        assert_eq!(suggested("fri 4"), ["Friday, 2026-11-06 04:00", "Friday, 2026-11-06 16:00"]);
        assert_eq!(suggested("2/9"), ["February 9, 2027, 2027-02-09 09:00", "September 2, 2027, 2027-09-02 09:00"]);
        assert_eq!(suggested("next"), ["Next Week, 2026-11-09 10:00", "Next Month, 2026-12-01 09:00"]);
    }

    #[test]
    fn a_word_is_known_from_its_start() {
        assert_eq!(suggested("tom"), ["Tomorrow, 2026-11-05 08:00"]);
        assert_eq!(
            suggested("s"),
            ["Saturday, 2026-11-07 09:00", "Sunday, 2026-11-08 09:00", "September 1, 2027, 2027-09-01 09:00"]
        );
        assert_eq!(suggested("2 mo"), ["In 2 Months, 2027-01-04 09:00"]);
        assert_eq!(suggested("2 mar"), ["March 2, 2027, 2027-03-02 09:00"]);
    }

    #[test]
    fn what_cannot_be_read_or_has_passed_suggests_nothing() {
        for text in [
            "someday",
            "25:00",
            "feb 30",
            "today 9am",
            "friday monday",
            "2 2 2",
            "99999999999 days",
            "9999 years",
            "/",
            "2 hours 9am",
        ] {
            assert_eq!(suggested(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn a_custom_time_reads_either_clock_and_must_be_to_come() {
        let now = local("2026-11-04", "14:00");

        assert_eq!(custom("2026-11-05", "9pm", now), Ok(seconds("2026-11-05", "21:00")));
        assert_eq!(custom("2026-11-05", "9:30 AM", now), Ok(seconds("2026-11-05", "9:30")));
        assert_eq!(custom("2026-11-05", "12 am", now), Ok(seconds("2026-11-05", "0:00")));
        assert_eq!(custom("2026-11-04", "13:00", now), Err("Pick a time that is still to come.".to_string()));
        assert_eq!(custom("2026-11-05", "25:00", now), Err("Write a time like 9:30 or 6 pm.".to_string()));
    }
}
