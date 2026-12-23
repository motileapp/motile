//! A snooze's end as the user writes it: "4pm", "7 days 16:00", "fri", "jan 3 10am", "next month".

use chrono::{
    DateTime, Datelike, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday,
};

use super::{DAY_STARTS, Suggestion, Times, next, time_of_day};

/// The most readings of a line that are looked at, and the most that are offered.
const MAX_READINGS: usize = 64;
const MAX_SUGGESTIONS: usize = 5;
const MAX_NUMBER: u32 = 9999;
const MAX_DAYS_AHEAD: i64 = 10 * 366;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    /// "in", "on", "at": says nothing by itself.
    Filler,
    Number(u32),
    /// "3rd"
    DayOfMonth(u32),
    /// A time of day, `open` when it may as well mean the afternoon, as "4:30" does.
    Clock {
        at: NaiveTime,
        open: bool,
    },
    Date {
        year: Option<i32>,
        month: u32,
        day: u32,
    },
    Unit(Unit),
    Weekday(Weekday),
    Month(u32),
    Today,
    Tomorrow,
    Tonight,
    Weekend,
    Next,
    PartOfDay(u32),
}

const WORDS: &[(&str, Word)] = &[
    ("in", Word::Filler),
    ("on", Word::Filler),
    ("at", Word::Filler),
    ("for", Word::Filler),
    ("from", Word::Filler),
    ("now", Word::Filler),
    ("until", Word::Filler),
    ("till", Word::Filler),
    ("til", Word::Filler),
    ("the", Word::Filler),
    ("this", Word::Filler),
    ("of", Word::Filler),
    ("and", Word::Filler),
    ("later", Word::Filler),
    ("today", Word::Today),
    ("tomorrow", Word::Tomorrow),
    ("tmrw", Word::Tomorrow),
    ("tonight", Word::Tonight),
    ("next", Word::Next),
    ("minutes", Word::Unit(Unit::Minute)),
    ("hours", Word::Unit(Unit::Hour)),
    ("days", Word::Unit(Unit::Day)),
    ("weeks", Word::Unit(Unit::Week)),
    ("months", Word::Unit(Unit::Month)),
    ("years", Word::Unit(Unit::Year)),
    ("weekend", Word::Weekend),
    ("monday", Word::Weekday(Weekday::Mon)),
    ("tuesday", Word::Weekday(Weekday::Tue)),
    ("wednesday", Word::Weekday(Weekday::Wed)),
    ("thursday", Word::Weekday(Weekday::Thu)),
    ("friday", Word::Weekday(Weekday::Fri)),
    ("saturday", Word::Weekday(Weekday::Sat)),
    ("sunday", Word::Weekday(Weekday::Sun)),
    ("january", Word::Month(1)),
    ("february", Word::Month(2)),
    ("march", Word::Month(3)),
    ("april", Word::Month(4)),
    ("may", Word::Month(5)),
    ("june", Word::Month(6)),
    ("july", Word::Month(7)),
    ("august", Word::Month(8)),
    ("september", Word::Month(9)),
    ("october", Word::Month(10)),
    ("november", Word::Month(11)),
    ("december", Word::Month(12)),
    ("morning", Word::PartOfDay(9)),
    ("noon", Word::PartOfDay(12)),
    ("afternoon", Word::PartOfDay(15)),
    ("evening", Word::PartOfDay(18)),
    ("night", Word::PartOfDay(21)),
];

/// What a short word means at once, though longer ones begin with it.
const SHORT: &[(&str, Word)] = &[
    ("a", Word::Number(1)),
    ("an", Word::Number(1)),
    ("one", Word::Number(1)),
    ("two", Word::Number(2)),
    ("three", Word::Number(3)),
    ("four", Word::Number(4)),
    ("five", Word::Number(5)),
    ("six", Word::Number(6)),
    ("m", Word::Unit(Unit::Minute)),
    ("mins", Word::Unit(Unit::Minute)),
    ("h", Word::Unit(Unit::Hour)),
    ("hr", Word::Unit(Unit::Hour)),
    ("hrs", Word::Unit(Unit::Hour)),
    ("d", Word::Unit(Unit::Day)),
    ("day", Word::Unit(Unit::Day)),
    ("w", Word::Unit(Unit::Week)),
    ("wk", Word::Unit(Unit::Week)),
    ("wks", Word::Unit(Unit::Week)),
    ("week", Word::Unit(Unit::Week)),
    ("mos", Word::Unit(Unit::Month)),
    ("y", Word::Unit(Unit::Year)),
    ("yr", Word::Unit(Unit::Year)),
    ("yrs", Word::Unit(Unit::Year)),
    ("tues", Word::Weekday(Weekday::Tue)),
    ("thurs", Word::Weekday(Weekday::Thu)),
    ("sept", Word::Month(9)),
];

/// When what is written may mean, the likeliest first. Nothing when it can't be read or has passed.
pub fn read(text: &str, times: &Times, now: DateTime<Local>) -> Vec<Suggestion> {
    let mut found: Vec<Suggestion> = Vec::new();
    for reading in readings(text) {
        for suggestion in meanings(&reading, times, now) {
            if found.iter().all(|other| other.until as i64 / 60 != suggestion.until as i64 / 60) {
                found.push(suggestion);
            }
        }
    }
    found.truncate(MAX_SUGGESTIONS);
    found
}

/// Every way to take the line's words, those still being written among them.
fn readings(text: &str) -> Vec<Vec<Word>> {
    let mut readings: Vec<Vec<Word>> = vec![Vec::new()];
    for piece in pieces(&text.to_lowercase()) {
        let words = words(&piece);
        readings = readings
            .iter()
            .flat_map(|reading| words.iter().map(|word| [reading.as_slice(), &[*word]].concat()))
            .take(MAX_READINGS)
            .collect();
    }
    let said = |reading: Vec<Word>| reading.into_iter().filter(|word| *word != Word::Filler).collect::<Vec<_>>();
    readings.into_iter().map(said).filter(|reading| !reading.is_empty()).flat_map(finished).collect()
}

/// A reading that stops short, with what may follow it: "2" is hours, days, weeks or a time.
fn finished(reading: Vec<Word>) -> Vec<Vec<Word>> {
    let with = |unit| [reading.as_slice(), &[Word::Unit(unit)]].concat();
    match reading.as_slice() {
        [Word::Number(_)] => vec![with(Unit::Hour), with(Unit::Day), with(Unit::Week), reading],
        [Word::Next] => vec![with(Unit::Week), with(Unit::Month)],
        _ => vec![reading],
    }
}

/// The line's words, a number apart from the letters written against it: "7d", "jan3".
fn pieces(text: &str) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    for word in text.split(|letter: char| letter.is_whitespace() || letter == ',') {
        let word = word.trim_end_matches('.');
        let mut start = 0;
        for (at, letter) in word.char_indices() {
            let before = word[start..at].chars().next_back();
            if before.is_some_and(|before| before.is_alphabetic() != letter.is_alphabetic()) {
                pieces.push(word[start..at].to_string());
                start = at;
            }
        }
        if start < word.len() {
            pieces.push(word[start..].to_string());
        }
    }
    joined(pieces)
}

/// A number's "am", "pm" or "rd" goes back to it, also when written apart: "4 pm".
fn joined(pieces: Vec<String>) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    for piece in pieces {
        let follows_number = joined.last().is_some_and(|last| last.ends_with(|letter: char| letter.is_ascii_digit()));
        let ending = matches!(piece.as_str(), "am" | "pm" | "p" | "st" | "nd" | "rd" | "th");
        match joined.last_mut() {
            Some(last) if follows_number && ending => last.push_str(&piece),
            _ => joined.push(piece),
        }
    }
    joined
}

fn words(piece: &str) -> Vec<Word> {
    if piece.starts_with(|letter: char| letter.is_ascii_digit()) {
        return numbers(piece);
    }
    if let Some((_, word)) = SHORT.iter().chain(WORDS).find(|(name, _)| *name == piece) {
        return vec![*word];
    }
    WORDS.iter().filter(|(name, _)| name.starts_with(piece)).map(|(_, word)| *word).collect()
}

fn numbers(piece: &str) -> Vec<Word> {
    if let Ok(number) = piece.parse::<u32>() {
        return if number <= MAX_NUMBER { vec![Word::Number(number)] } else { Vec::new() };
    }
    if let Some(day) = ["st", "nd", "rd", "th"].iter().find_map(|ending| piece.strip_suffix(ending)) {
        return day.parse().map(Word::DayOfMonth).into_iter().collect();
    }
    if let Ok(date) = NaiveDate::parse_from_str(piece, "%Y-%m-%d") {
        return vec![Word::Date { year: Some(date.year()), month: date.month(), day: date.day() }];
    }
    if piece.contains('/') {
        return slashed(piece);
    }
    let Some(at) = time_of_day(piece) else { return Vec::new() };
    let open = !piece.ends_with('m') && !piece.ends_with('p') && !piece.starts_with('0');
    vec![Word::Clock { at, open }]
}

/// "2/9", which is either the ninth of February or the second of September.
fn slashed(piece: &str) -> Vec<Word> {
    let Some(parts) = piece.split('/').map(|part| part.parse::<u32>().ok()).collect::<Option<Vec<u32>>>() else {
        return Vec::new();
    };
    let (one, other, year) = match parts.as_slice() {
        [one, other] => (*one, *other, None),
        [one, other, year] if *year <= MAX_NUMBER => (*one, *other, Some(full_year(*year))),
        _ => return Vec::new(),
    };
    vec![Word::Date { year, month: one, day: other }, Word::Date { year, month: other, day: one }]
}

fn full_year(year: u32) -> i32 {
    if year < 100 { 2000 + year as i32 } else { year as i32 }
}

/// What a reading says so far.
#[derive(Default)]
struct Said {
    day: Option<NaiveDate>,
    /// What to call the day, when it isn't by its date.
    name: Option<String>,
    time: Option<NaiveTime>,
    /// The time may as well mean the afternoon.
    open: bool,
    /// The day's own time, when none is written.
    starts: Option<NaiveTime>,
    spans: Vec<(u32, Unit)>,
}

fn meanings(reading: &[Word], times: &Times, now: DateTime<Local>) -> Vec<Suggestion> {
    said(reading, times, now.date_naive()).and_then(|said| said.suggestions(now)).unwrap_or_default()
}

fn said(reading: &[Word], times: &Times, today: NaiveDate) -> Option<Said> {
    let mut said = Said::default();
    let mut rest = reading;
    while !rest.is_empty() {
        let taken = match rest {
            [Word::Number(count), Word::Unit(unit), ..] => {
                said.spans.push((*count, *unit));
                2
            }
            [Word::Unit(unit), ..] if reading.len() == 1 => {
                said.spans.push((1, *unit));
                1
            }
            [Word::Next, Word::Unit(Unit::Week), ..] => {
                said.on(next(Weekday::Mon, today))?;
                said.name = Some("Next Week".into());
                said.starts = time_of_day(&times.next_week);
                2
            }
            [Word::Next, Word::Unit(Unit::Month), ..] => {
                said.on(today.with_day(1)?.checked_add_months(Months::new(1))?)?;
                said.name = Some("Next Month".into());
                2
            }
            [Word::Next, Word::Unit(Unit::Year), ..] => {
                said.on(NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?)?;
                said.name = Some("Next Year".into());
                2
            }
            [Word::Next, Word::Weekday(weekday), ..] => {
                said.on(of_next_week(*weekday, today))?;
                2
            }
            [Word::Next, Word::Weekend, ..] => {
                said.on(of_next_week(Weekday::Sat, today))?;
                2
            }
            [Word::Month(month), Word::Number(day), Word::Number(year), ..] if *year >= 1000 => {
                said.on(NaiveDate::from_ymd_opt(*year as i32, *month, *day)?)?;
                3
            }
            [Word::Number(day), Word::Month(month), Word::Number(year), ..] if *year >= 1000 => {
                said.on(NaiveDate::from_ymd_opt(*year as i32, *month, *day)?)?;
                3
            }
            [Word::Month(month), Word::Number(day) | Word::DayOfMonth(day), ..]
            | [Word::Number(day) | Word::DayOfMonth(day), Word::Month(month), ..] => {
                said.on(coming(*month, *day, today)?)?;
                2
            }
            [Word::Month(month), ..] => {
                said.on(coming(*month, 1, today)?)?;
                1
            }
            [Word::Date { year, month, day }, ..] => {
                said.on(match year {
                    Some(year) => NaiveDate::from_ymd_opt(*year, *month, *day)?,
                    None => coming(*month, *day, today)?,
                })?;
                1
            }
            [Word::DayOfMonth(day), ..] => {
                said.on(coming_day(*day, today)?)?;
                1
            }
            [Word::Today, ..] => {
                said.on(today)?;
                1
            }
            [Word::Tonight, ..] => {
                said.on(today)?;
                said.starts = NaiveTime::from_hms_opt(20, 0, 0);
                said.name = Some("Tonight".into());
                1
            }
            [Word::Tomorrow, ..] => {
                said.on(today + Duration::days(1))?;
                said.starts = time_of_day(&times.tomorrow);
                1
            }
            [Word::Weekend, ..] => {
                said.on(next(Weekday::Sat, today))?;
                1
            }
            [Word::Weekday(weekday), ..] => {
                said.on(next(*weekday, today))?;
                1
            }
            [Word::Clock { at, open }, ..] => {
                said.at(*at, *open)?;
                1
            }
            [Word::PartOfDay(hour), ..] => {
                said.at(NaiveTime::from_hms_opt(*hour, 0, 0)?, false)?;
                1
            }
            [Word::Number(hour), ..] if reading.len() == 1 || said.day.is_some() || !said.spans.is_empty() => {
                said.at(NaiveTime::from_hms_opt(*hour, 0, 0)?, true)?;
                1
            }
            _ => return None,
        };
        rest = &rest[taken..];
    }
    Some(said)
}

impl Said {
    /// None when it already has a day.
    fn on(&mut self, day: NaiveDate) -> Option<()> {
        self.day.replace(day).is_none().then_some(())
    }

    fn at(&mut self, time: NaiveTime, open: bool) -> Option<()> {
        self.open = open;
        self.time.replace(time).is_none().then_some(())
    }

    fn suggestions(self, now: DateTime<Local>) -> Option<Vec<Suggestion>> {
        let today = now.date_naive();
        if self.spans.iter().any(|(_, unit)| matches!(unit, Unit::Minute | Unit::Hour)) {
            let until = self.spans.iter().try_fold(now.naive_local(), |from, span| after(from, *span))?;
            let exact = self.day.is_none() && self.time.is_none();
            return exact.then(|| suggested(self.span_name(), until, now).into_iter().collect());
        }
        if !self.spans.is_empty() {
            let from = self.day.unwrap_or(today).and_time(NaiveTime::MIN);
            let day = self.spans.iter().try_fold(from, |from, span| after(from, *span))?.date();
            let name = self.day.is_none().then(|| self.span_name());
            return Some(self.on_day(day, name, now));
        }
        if let Some(day) = self.day {
            return Some(self.on_day(day, self.name.clone(), now));
        }
        let mut soonest: Vec<Suggestion> = self
            .times()
            .iter()
            .filter_map(|time| at_next(*time, now))
            .filter_map(|at| suggested(day_name(at.date(), today), at, now))
            .collect();
        soonest.sort_by(|one, other| one.until.total_cmp(&other.until));
        Some(soonest)
    }

    fn on_day(&self, day: NaiveDate, name: Option<String>, now: DateTime<Local>) -> Vec<Suggestion> {
        let name = name.unwrap_or_else(|| day_name(day, now.date_naive()));
        self.times().iter().filter_map(|time| suggested(name.clone(), day.and_time(*time), now)).collect()
    }

    /// The time written, and the same in the afternoon when it may mean that.
    fn times(&self) -> Vec<NaiveTime> {
        let Some(time) = self.time else {
            return self.starts.or_else(|| time_of_day(DAY_STARTS)).into_iter().collect();
        };
        let afternoon = (self.open && (1..12).contains(&time.hour())).then(|| time + Duration::hours(12));
        [Some(time), afternoon].into_iter().flatten().collect()
    }

    /// "In 1 Hour 30 Minutes"
    fn span_name(&self) -> String {
        let name = |(count, unit): &(u32, Unit)| format!("{count} {unit:?}{}", if *count == 1 { "" } else { "s" });
        format!("In {}", self.spans.iter().map(name).collect::<Vec<_>>().join(" "))
    }
}

fn after(from: NaiveDateTime, (count, unit): (u32, Unit)) -> Option<NaiveDateTime> {
    match unit {
        Unit::Minute => from.checked_add_signed(Duration::minutes(count.into())),
        Unit::Hour => from.checked_add_signed(Duration::hours(count.into())),
        Unit::Day => from.checked_add_signed(Duration::days(count.into())),
        Unit::Week => from.checked_add_signed(Duration::weeks(count.into())),
        Unit::Month => from.checked_add_months(Months::new(count)),
        Unit::Year => from.checked_add_months(Months::new(count * 12)),
    }
}

fn suggested(title: String, at: NaiveDateTime, now: DateTime<Local>) -> Option<Suggestion> {
    let until = Local.from_local_datetime(&at).earliest()?;
    let ahead = until - now;
    if ahead <= Duration::zero() || ahead > Duration::days(MAX_DAYS_AHEAD) {
        return None;
    }
    Some(Suggestion { title, until: until.timestamp() as f64 })
}

fn at_next(time: NaiveTime, now: DateTime<Local>) -> Option<NaiveDateTime> {
    let today = now.date_naive().and_time(time);
    if today > now.naive_local() { Some(today) } else { today.checked_add_signed(Duration::days(1)) }
}

/// "Tomorrow", "Friday", "January 3", "January 3, 2028".
fn day_name(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        2..7 => day.format("%A").to_string(),
        _ if day.year() == today.year() => day.format("%B %-d").to_string(),
        _ => day.format("%B %-d, %Y").to_string(),
    }
}

fn of_next_week(weekday: Weekday, today: NaiveDate) -> NaiveDate {
    next(Weekday::Mon, today) + Duration::days(weekday.num_days_from_monday().into())
}

/// The next time the year comes to the day, from today on.
fn coming(month: u32, day: u32, today: NaiveDate) -> Option<NaiveDate> {
    (today.year()..today.year() + 9)
        .filter_map(|year| NaiveDate::from_ymd_opt(year, month, day))
        .find(|day| *day >= today)
}

/// The next time a month comes to the day, from today on.
fn coming_day(day: u32, today: NaiveDate) -> Option<NaiveDate> {
    let first = today.with_day(1)?;
    (0..12).filter_map(|months| first.checked_add_months(Months::new(months))?.with_day(day)).find(|day| *day >= today)
}
