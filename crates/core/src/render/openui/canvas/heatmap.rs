//! Heatmap: values as cells on one colour's scale, with a legend. Days make a calendar of weeks, a
//! column a week from Monday, like a contribution graph; rows of numbers make a matrix.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use motile_openui::format::NumberFormat;
use motile_openui::{Map, Value, js};

use super::scene::{Anchor, Color, Font, Hit, Item, Layer, Paint, Region, Scene, Stroke, Text, Tip, TipRow, round};
use super::svg::{css_color, openui_color};

/// A calendar's cells: square up to the tallest, then only wider; never narrower than the least,
/// past which it scrolls. The widest its lengths are chosen to fill a column with, and the gap.
const DAY_MIN: f64 = 10.0;
const DAY_MAX_WIDTH: f64 = 40.0;
const DAY_MAX_HEIGHT: f64 = 32.0;
const DAY_GAP: f64 = 3.0;
/// A calendar's weeks to a row past a year of them, the most rows, and the gap between them.
const YEAR_WEEKS: i64 = 53;
const MAX_ROWS: i64 = 5;
const ROW_GAP: f64 = 12.0;
/// Days before the data are the empty cell at this strength.
const BEFORE_DATA: f64 = 0.5;
/// The day names' lane, and the month names' above the grid.
const DAY_LANE: f64 = 30.0;
const MONTH_LANE: f64 = 18.0;
/// A matrix's cells, which fill the column but never narrower than the least, past which it
/// scrolls. Square from the least height to the most, then that tall until a cell is wider than
/// the flattest, then a share of its width up to the tallest. And the gap between them.
const CELL_MIN_WIDTH: f64 = 12.0;
const CELL_MIN_HEIGHT: f64 = 14.0;
const CELL_MAX_HEIGHT: f64 = 32.0;
const CELL_FLATTEST: f64 = 2.5;
const CELL_TALLEST: f64 = 56.0;
const CELL_GAP: f64 = 2.0;
const MAX_CELLS: usize = 60;
/// The row names' lane, at most this wide and this share of the column.
const ROW_LANE_MAX: f64 = 120.0;
const ROW_LANE_SHARE: f64 = 0.35;
const COLUMN_LANE: f64 = 18.0;
/// The most room a column's name takes, and the narrowest a column whose name is cut short with
/// "…" may be; narrower columns are named every second, third… instead.
const COLUMN_NAME_MAX: f64 = 120.0;
const COLUMN_SHORTENED_MIN: f64 = 48.0;
/// The least room between two names side by side.
const LABEL_GAP: f64 = 6.0;
/// The legend's gap under the grid, and its swatches.
const LEGEND_GAP: f64 = 10.0;
const SWATCH_MAX: f64 = 10.0;
const SWATCH_GAP: f64 = 3.0;
const LEGEND_HEIGHT: f64 = 14.0;
/// A calendar's four steps above an empty day.
const STEPS: [f64; 4] = [0.3, 0.5, 0.75, 1.0];
/// A matrix's lowest value is this strong, its highest whole.
const FAINTEST: f64 = 0.12;
const TICK: f64 = 11.0;
const TIP_GAP: f64 = 8.0;

pub fn layout(props: &Map, width: f64) -> Scene {
    if width <= 0.0 {
        return Scene::empty(0.0, 0.0);
    }
    let color = props
        .get("color")
        .and_then(|value| value.as_str().and_then(openui_color).or_else(|| css_color(value, None)))
        .unwrap_or(Color::token("success"));
    let unit = props.get("unit").map(js::to_string).map(|unit| unit.trim().to_owned()).unwrap_or_default();
    let data = props.get("data").and_then(Value::as_array).unwrap_or_default();
    let matrix = data.iter().any(|row| row.as_array().is_some());
    let scale = Scale { color, unit };
    match matrix {
        true => self::matrix(data, props, width, &scale),
        false => calendar(data, width, &scale),
    }
}

struct Scale {
    color: Color,
    unit: String,
}

impl Scale {
    /// A cell at `strength` (0 to 1) of the colour, or the empty cell's for none.
    fn cell(&self, x: f64, y: f64, side: (f64, f64), strength: Option<f64>) -> Item {
        let paint = match strength {
            Some(strength) => Paint { fill_opacity: round(strength), ..Paint::fill(self.color.clone()) },
            None => Paint::fill(Color::Surface(Layer::Control)),
        };
        let radius = round((side.0.min(side.1) * 0.2).min(4.0));
        let (x, width) = snapped(x, side.0);
        let (y, height) = snapped(y, side.1);
        Item::Rect { x, y, width, height, rx: radius, ry: radius, paint }
    }

    /// A day before the data: the empty cell, fainter.
    fn before_data(&self, x: f64, y: f64, side: (f64, f64)) -> Item {
        match self.cell(x, y, side, None) {
            Item::Rect { x, y, width, height, rx, ry, paint } => {
                Item::Rect { x, y, width, height, rx, ry, paint: Paint { fill_opacity: round(BEFORE_DATA), ..paint } }
            }
            item => item,
        }
    }

    fn value(&self, value: f64) -> String {
        let number = NumberFormat::decimal(0, 2).format(value);
        match self.unit.is_empty() {
            true => number,
            false if value == 0.0 => format!("No {}", self.unit),
            false => format!("{number} {}", self.unit),
        }
    }

    /// The legend under the grid: what the ends mean and five swatches, its right edge at the
    /// grid's `right`, or from the left edge under a grid narrower than it.
    fn legend(&self, right: f64, y: f64, side: f64, ends: [&str; 2], strengths: [Option<f64>; 5]) -> Vec<Item> {
        let swatch = side.min(SWATCH_MAX);
        let swatches = 5.0 * swatch + 4.0 * SWATCH_GAP;
        let [less, more] = ends.map(tick_width);
        let baseline = y + LEGEND_HEIGHT / 2.0 + TICK * 0.35;
        let fits = right >= legend_width(side, ends);
        let (start, mut items) = match fits {
            true => {
                let start = right - more - 6.0 - swatches;
                (start, vec![tick(ends[0], start - 6.0, baseline, Anchor::End)])
            }
            false => (less + 6.0, vec![tick(ends[0], 0.0, baseline, Anchor::Start)]),
        };
        for (index, strength) in strengths.into_iter().enumerate() {
            let x = start + index as f64 * (swatch + SWATCH_GAP);
            items.push(self.cell(x, y + (LEGEND_HEIGHT - swatch) / 2.0, (swatch, swatch), strength));
        }
        items.push(match fits {
            true => tick(ends[1], right, baseline, Anchor::End),
            false => tick(ends[1], start + swatches + 6.0, baseline, Anchor::Start),
        });
        items
    }
}

/// A cell's start and length with both its edges on the half point, so that cells a fraction of a
/// point wide still land on whole pixels at 2×.
fn snapped(start: f64, length: f64) -> (f32, f32) {
    let half = |value: f64| (value * 2.0).round() / 2.0;
    (half(start) as f32, (half(start + length) - half(start)) as f32)
}

/// How wide a legend with swatches as large as cells `side` tall is.
fn legend_width(side: f64, [less, more]: [&str; 2]) -> f64 {
    tick_width(less) + tick_width(more) + 5.0 * side.min(SWATCH_MAX) + 4.0 * SWATCH_GAP + 12.0
}

/// How wide a tick label may be, generously, in any client's font: wide letters, capitals and
/// narrow ones apart, so that a name given room is never cut short.
fn tick_width(text: &str) -> f64 {
    let ems: f64 = text
        .chars()
        .map(|character| match character {
            'M' | 'W' | 'm' | 'w' | '@' | '%' => 1.0,
            'i' | 'j' | 'l' | 'I' | 'f' | 't' | 'r' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' | ' ' => 0.4,
            character if character.is_ascii_uppercase() => 0.74,
            character if character.is_ascii() => 0.62,
            _ => 1.0,
        })
        .sum();
    ems * TICK
}

fn tick(text: &str, x: f64, y: f64, anchor: Anchor) -> Item {
    Item::Text(Text {
        text: text.to_owned(),
        x: round(x),
        y: round(y),
        anchor,
        font: Font::Tick,
        color: Color::token("muted-stronger-foreground"),
        opacity: 1.0,
        max_width: None,
        dots: None,
    })
}

/// The cell under the pointer, reaching halfway across the gaps around it: outlined, with what it
/// holds in a tooltip beside it.
fn hit(x: f64, y: f64, side: (f64, f64), gap: (f64, f64), width: f64, title: String, value: String) -> Hit {
    let left = x + side.0 / 2.0 > width / 2.0;
    let edge = if left { x - TIP_GAP } else { x + side.0 + TIP_GAP };
    let radius = round((side.0.min(side.1) * 0.2).min(4.0));
    let outline = Paint::stroke(Stroke::new(Color::token("foreground"), 1.5));
    Hit {
        region: Region::Rect {
            x: round(x - gap.0 / 2.0),
            y: round(y - gap.1 / 2.0),
            width: round(side.0 + gap.0),
            height: round(side.1 + gap.1),
        },
        at: 0,
        lit: vec![{
            let ((x, width), (y, height)) = (snapped(x, side.0), snapped(y, side.1));
            Item::Rect { x, y, width, height, rx: radius, ry: radius, paint: outline }
        }],
        tip: Tip {
            x: round(edge),
            y: round(y),
            left,
            title,
            rows: vec![TipRow { color: None, name: String::new(), value }],
        },
    }
}

fn finish(width: f64, height: f64, label: String, items: Vec<Item>, mut hits: Vec<Hit>) -> Scene {
    let at = items.len() as u32;
    for hit in &mut hits {
        hit.at = at;
    }
    Scene { width: round(width), height: round(height), label: Some(label), items, hits, ..Scene::default() }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(*number).filter(|number| number.is_finite()),
        Value::String(text) => Some(js::string_to_number(text)).filter(|number| number.is_finite()),
        _ => None,
    }
}

fn date(value: &Value) -> Option<NaiveDate> {
    let text = js::to_string(value);
    NaiveDate::parse_from_str(text.trim().get(..10)?, "%Y-%m-%d").ok()
}

fn calendar(data: &[Value], width: f64, scale: &Scale) -> Scene {
    let mut days: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for entry in data.iter().filter_map(Value::as_object) {
        let Some(day) = entry.get("date").and_then(date) else { continue };
        *days.entry(day).or_default() += entry.get("value").and_then(number).unwrap_or(0.0).max(0.0);
    }
    let (Some(first), Some(last)) = (days.keys().next().copied(), days.keys().next_back().copied()) else {
        return Scene::empty(width, 0.0);
    };
    let (start, weeks, rows) = calendar_weeks(first, last, width);
    let cell_width = ((width - DAY_LANE + DAY_GAP) / weeks as f64 - DAY_GAP).max(DAY_MIN);
    let side = (cell_width, cell_width.min(DAY_MAX_HEIGHT));
    let (pitch, row_pitch) = (side.0 + DAY_GAP, side.1 + DAY_GAP);
    let right = DAY_LANE + weeks as f64 * pitch - DAY_GAP;
    let widest = right.max(legend_width(side.1, ["Less", "More"]));
    let scene_width = if widest > width + 0.5 { widest } else { width };
    let scrolls = right > width + 0.5;
    let band = MONTH_LANE + 7.0 * row_pitch - DAY_GAP;
    let most = days.range(start..).map(|(_, value)| *value).fold(0.0, f64::max);
    let step = |value: f64| match value > 0.0 && most > 0.0 {
        true => Some(STEPS[((value / most * 4.0).ceil() as usize).clamp(1, 4) - 1]),
        false => None,
    };
    let mut items = Vec::new();
    let mut hits = Vec::new();
    for row in 0..rows {
        let top = row as f64 * (band + ROW_GAP);
        for (day, name) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
            let y = top + MONTH_LANE + f64::from(day) * row_pitch + side.1 / 2.0 + TICK * 0.35;
            items.push(tick(name, 0.0, y, Anchor::Start));
        }
        let from = start + Duration::weeks(row * weeks);
        let to = last.min(from + Duration::weeks(weeks) - Duration::days(1));
        for (x, name) in month_names(from, to, weeks, pitch, right) {
            items.push(tick(&name, x, top + MONTH_LANE - 6.0, Anchor::Start));
        }
    }
    let mut day = start;
    while day <= last {
        let week = (day - start).num_days() / 7;
        let top = (week / weeks) as f64 * (band + ROW_GAP) + MONTH_LANE;
        let row = day.weekday().num_days_from_monday();
        let (x, y) = (DAY_LANE + (week % weeks) as f64 * pitch, top + f64::from(row) * row_pitch);
        let title = day.format("%a, %b %-d, %Y").to_string();
        let gaps = (DAY_GAP, DAY_GAP);
        if day < first {
            items.push(scale.before_data(x, y, side));
            hits.push(hit(x, y, side, gaps, scene_width, title, "No data".to_owned()));
        } else {
            let value = days.get(&day).copied().unwrap_or(0.0);
            items.push(scale.cell(x, y, side, step(value)));
            hits.push(hit(x, y, side, gaps, scene_width, title, scale.value(value)));
        }
        day += Duration::days(1);
    }
    let bottom = rows as f64 * (band + ROW_GAP) - ROW_GAP;
    let strengths = [None, Some(STEPS[0]), Some(STEPS[1]), Some(STEPS[2]), Some(STEPS[3])];
    items.extend(scale.legend(right, bottom + LEGEND_GAP, side.1, ["Less", "More"], strengths));
    let from = first.max(start);
    let count = (last - from).num_days() + 1;
    let label = format!("Heatmap of {count} days, {} to {}", from.format("%b %-d, %Y"), last.format("%b %-d, %Y"));
    let scene = finish(scene_width, bottom + LEGEND_GAP + LEGEND_HEIGHT, label, items, hits);
    Scene { scrolls_from_end: scrolls, ..scene }
}

/// The weeks a calendar shows, ending with its last day's: all the days' weeks, and as many before
/// them as the column needs to be filled by cells of at most the widest. More weeks than a row
/// holds (a year's, or as many as fit at the narrowest cells) are shared out evenly between rows,
/// the latest at the bottom, up to the most rows. Its first Monday, its weeks to a row and its rows.
fn calendar_weeks(first: NaiveDate, last: NaiveDate, width: f64) -> (NaiveDate, i64, i64) {
    let monday = |day: NaiveDate| day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
    let room = width - DAY_LANE + DAY_GAP;
    let filling = ((room / (DAY_MAX_WIDTH + DAY_GAP)).ceil() as i64).max(1);
    let row = ((room / (DAY_MIN + DAY_GAP)).floor() as i64).max(YEAR_WEEKS);
    let held = ((monday(last) - monday(first)).num_days() / 7 + 1).min(MAX_ROWS * row);
    let rows = (held + row - 1) / row;
    let weeks = ((held + rows - 1) / rows).max(filling);
    (monday(last) - Duration::weeks(rows * weeks - 1), weeks, rows)
}

/// Whether a month starts in a calendar's first three weeks, which then go unnamed until it does.
fn month_starts_soon(start: NaiveDate, last: NaiveDate) -> bool {
    (1..21).map(|day| start + Duration::days(day)).any(|day| day.day() == 1 && day <= last)
}

/// The month names over a calendar's weeks, each over the week its first day falls in, or against
/// the scene's right edge; the first week is named by its month too unless one starts soon after.
/// January is named by its year; where two would come closer than 6, a January outranks a month
/// and a month's real start the first week's. Then the first name and each January, and without
/// them the first month with room, carry their month and year ("Oct 2026", "Jan 2027"); where none
/// has room, the first does and the names it covers are left out.
fn month_names(start: NaiveDate, last: NaiveDate, weeks: i64, pitch: f64, width: f64) -> Vec<(f64, String)> {
    let end = |(x, _, name): &(f64, NaiveDate, String)| x + tick_width(name) + LABEL_GAP;
    let rank = |day: NaiveDate, stand_in: bool| {
        if stand_in {
            0
        } else if day.month() == 1 {
            2
        } else {
            1
        }
    };
    let mut names: Vec<(f64, NaiveDate, String)> = Vec::new();
    let mut ranks: Vec<u8> = Vec::new();
    for week in 0..weeks {
        let monday = start + Duration::weeks(week);
        let first_of_month =
            (0..7).map(|day| monday + Duration::days(day)).find(|day| day.day() == 1 && (start..=last).contains(day));
        let (day, stand_in) = match first_of_month {
            Some(day) => (day, false),
            None if week == 0 && !month_starts_soon(start, last) => (start, true),
            None => continue,
        };
        let name = if day.month() == 1 { day.year().to_string() } else { day.format("%b").to_string() };
        let x = (DAY_LANE + week as f64 * pitch).min(width - tick_width(&name));
        if x < 0.0 {
            continue;
        }
        let kept = names.iter().rposition(|before| end(before) <= x).map_or(0, |index| index + 1);
        let outranks = ranks[kept..].iter().all(|&before| before < rank(day, stand_in));
        if outranks {
            names.truncate(kept);
            ranks.truncate(kept);
            names.push((x, day, name));
            ranks.push(rank(day, stand_in));
        }
    }
    let dated = |index: usize, names: &[(f64, NaiveDate, String)]| {
        let (x, day, _) = &names[index];
        let name = day.format("%b %Y").to_string();
        let limit = names.get(index + 1).map_or(width, |(next, _, _)| next - LABEL_GAP);
        (x + tick_width(&name) <= limit).then_some(name)
    };
    let mut dated_any = names.iter().any(|(_, day, _)| day.month() == 1);
    for index in 0..names.len() {
        let wants_year = index == 0 || names[index].1.month() == 1 || !dated_any;
        if let Some(name) = dated(index, &names).filter(|_| wants_year) {
            names[index].2 = name;
            dated_any = true;
        }
    }
    if !dated_any && let Some((x, day, _)) = names.first().cloned() {
        let name = day.format("%b %Y").to_string();
        let x = x.min(width - tick_width(&name));
        if x >= 0.0 {
            let end = x + tick_width(&name) + LABEL_GAP;
            names.retain(|(other, _, _)| *other >= end);
            names.insert(0, (x, day, name));
        }
    }
    names.into_iter().map(|(x, _, name)| (x, name)).collect()
}

fn matrix(data: &[Value], props: &Map, width: f64, scale: &Scale) -> Scene {
    let values: Vec<Vec<Option<f64>>> = data
        .iter()
        .take(MAX_CELLS)
        .map(|row| row.as_array().unwrap_or_default().iter().take(MAX_CELLS).map(number).collect())
        .collect();
    let columns = values.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return Scene::empty(width, 0.0);
    }
    let names = |key: &str, count: usize| -> Vec<String> {
        let names = props.get(key).and_then(Value::as_array).unwrap_or_default();
        names.iter().take(count).map(js::to_string).collect()
    };
    let (row_names, column_names) = (names("rows", values.len()), names("columns", columns));
    let longest = row_names.iter().map(|name| tick_width(name)).fold(0.0, f64::max);
    let lane = match row_names.iter().all(|name| name.trim().is_empty()) {
        true => 0.0,
        false => (longest + 8.0).min(ROW_LANE_MAX).min(width * ROW_LANE_SHARE),
    };
    let head = if column_names.is_empty() { 0.0 } else { COLUMN_LANE };
    let widest = column_names.iter().map(|name| tick_width(name)).fold(0.0, f64::max).min(COLUMN_NAME_MAX);
    let gap = CELL_GAP;
    let cell_width = ((width - lane + gap) / columns as f64 - gap).max(CELL_MIN_WIDTH);
    let pitch = cell_width + gap;
    let cell_height =
        cell_width.min(CELL_MAX_HEIGHT).max(cell_width / CELL_FLATTEST).clamp(CELL_MIN_HEIGHT, CELL_TALLEST);
    let side = (cell_width, cell_height);
    let known = values.iter().flatten().flatten().copied();
    let (low, high) = known.fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)));
    let format = |value: f64| NumberFormat::decimal(0, 2).format(value);
    let (low_text, high_text) = if high >= low { (format(low), format(high)) } else { (String::new(), String::new()) };
    let right = lane + columns as f64 * pitch - gap;
    let widest_part = right.max(legend_width(cell_height, [&low_text, &high_text]));
    let scene_width = if widest_part > width + 0.5 { widest_part } else { width };
    let strength = |value: Option<f64>| {
        let value = value?;
        let share = if high > low { (value - low) / (high - low) } else { 1.0 };
        Some(FAINTEST + (1.0 - FAINTEST) * share)
    };
    let mut items = Vec::new();
    let mut hits = Vec::new();
    items.extend(column_labels(&column_names, widest, (lane, pitch, cell_width), head, scene_width));
    for (row, cells) in values.iter().enumerate() {
        let y = head + row as f64 * (cell_height + CELL_GAP);
        let row_name = row_names
            .get(row)
            .filter(|name| !name.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Row {}", row + 1));
        let shown_name = row_names.get(row).filter(|name| !name.trim().is_empty());
        if let Some(Item::Text(text)) =
            shown_name.map(|name| tick(name, 0.0, y + cell_height / 2.0 + TICK * 0.35, Anchor::Start))
        {
            items.push(Item::Text(Text { max_width: Some(round((lane - 4.0).max(0.0))), ..text }));
        }
        for column in 0..columns {
            let x = lane + column as f64 * pitch;
            let value = cells.get(column).copied().flatten();
            items.push(scale.cell(x, y, side, strength(value)));
            let column_name = column_names
                .get(column)
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Column {}", column + 1));
            let shown = value.map_or_else(|| "No value".to_owned(), |value| scale.value(value));
            hits.push(hit(x, y, side, (gap, CELL_GAP), scene_width, format!("{row_name} · {column_name}"), shown));
        }
    }
    let bottom = head + values.len() as f64 * (cell_height + CELL_GAP) - CELL_GAP;
    let strengths = [0.0, 0.25, 0.5, 0.75, 1.0].map(|share| Some(FAINTEST + (1.0 - FAINTEST) * share));
    let legend_right = right.min(width);
    items.extend(scale.legend(legend_right, bottom + LEGEND_GAP, cell_height, [&low_text, &high_text], strengths));
    let label = format!("Heatmap of {} rows and {columns} columns", values.len());
    finish(scene_width, bottom + LEGEND_GAP + LEGEND_HEIGHT, label, items, hits)
}

/// The column names over a matrix, each centred over its column, or against the scene's edge where
/// it would cross it. In columns wide enough to keep a few letters every one shows, cut short with
/// "…"; in narrower ones numbers and dates show every second, third… and other names wherever
/// each fits, none closer than 6 to the one before.
fn column_labels(
    names: &[String],
    widest: f64,
    (lane, pitch, cell_width): (f64, f64, f64),
    head: f64,
    width: f64,
) -> Vec<Item> {
    let shown_names = names.iter().filter(|name| !name.trim().is_empty());
    let numbered = shown_names.clone().all(|name| name.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    let mut widths: Vec<f64> = shown_names.map(|name| tick_width(name)).collect();
    widths.sort_by(f64::total_cmp);
    let typical = widths.get(widths.len() / 2).copied().unwrap_or(0.0).min(COLUMN_NAME_MAX);
    let spaced = names.iter().any(|name| name.trim().is_empty());
    let every = match widest + LABEL_GAP <= pitch || pitch >= COLUMN_SHORTENED_MIN || !numbered || spaced {
        true => 1,
        false => ((typical + LABEL_GAP) / pitch).ceil().max(1.0) as usize,
    };
    let room = match pitch >= COLUMN_SHORTENED_MIN {
        true => pitch - LABEL_GAP,
        false => (every as f64 * pitch - LABEL_GAP).max(COLUMN_NAME_MAX),
    }
    .min(width);
    let mut items = Vec::new();
    let mut taken = f64::NEG_INFINITY;
    for (index, name) in names.iter().enumerate().step_by(every) {
        if name.trim().is_empty() {
            continue;
        }
        let shown = tick_width(name).min(room);
        let centre = lane + index as f64 * pitch + cell_width / 2.0;
        let left = (centre - shown / 2.0).clamp(0.0, (width - shown).max(0.0));
        if left + 0.01 < taken + LABEL_GAP {
            continue;
        }
        taken = left + shown;
        let (x, anchor) = match left {
            left if left <= 0.0 => (0.0, Anchor::Start),
            left if left + shown >= width => (width, Anchor::End),
            _ => (centre, Anchor::Middle),
        };
        if let Item::Text(text) = tick(name, x, head - 6.0, anchor) {
            items.push(Item::Text(Text { max_width: Some(round(room)), ..text }));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(json: &str) -> Map {
        Value::from_json_str(json).unwrap().as_object().unwrap().clone()
    }

    fn cells(scene: &Scene) -> Vec<(f32, f32, Option<f32>)> {
        let cells = scene.items.iter().filter_map(|item| match item {
            Item::Rect { x, y, paint, .. } => {
                let strength = match paint.fill {
                    Some(Color::Surface(Layer::Control)) => None,
                    _ => Some(paint.fill_opacity),
                };
                Some((*x, *y, strength))
            }
            _ => None,
        });
        cells.collect()
    }

    fn year() -> String {
        let start = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
        let days: Vec<String> = (0..365)
            .map(|day| {
                let date = start + Duration::days(day);
                format!(r#"{{"date": "{date}", "value": {}}}"#, (day * 7) % 11)
            })
            .collect();
        format!(r#"{{"data": [{}], "unit": "commits"}}"#, days.join(", "))
    }

    #[test]
    fn days_make_weeks_from_monday_on_four_steps_with_a_legend() {
        let scene = layout(
            &props(
                r#"{"data": [{"date": "2026-03-02", "value": 4}, {"date": "2026-03-03", "value": 1},
                {"date": "2026-03-03", "value": 1}, {"date": "2026-03-08", "value": 0}, {"date": "2026-03-09", "value": 8}]}"#,
            ),
            600.0,
        );
        let march = scene.hits.iter().position(|hit| hit.tip.title == "Mon, Mar 2, 2026").unwrap();
        let days = &cells(&scene)[march..march + 8];
        assert_eq!(days[0].0, days[6].0, "a week is a column");
        assert!(days[7].0 > days[0].0 && days[7].1 == days[0].1, "the next Monday starts the next");
        assert_eq!(
            days.iter().map(|cell| cell.2).collect::<Vec<_>>(),
            [Some(0.5), Some(0.3), None, None, None, None, None, Some(1.0)]
        );
        assert_eq!(scene.hits[march + 1].tip.title, "Tue, Mar 3, 2026");
        assert_eq!(scene.hits[march + 1].tip.rows[0].value, "2");
        assert_eq!(
            scene.hits[0].tip.title, "Mon, Dec 8, 2025",
            "the weeks that fill the column, ending with the last day's"
        );
        assert_eq!(scene.hits[0].tip.rows[0].value, "No data");
        assert!(!scene.scrolls_from_end);
        let texts: Vec<&str> = scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text(text) => Some(text.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts[..4], ["Mon", "Wed", "Fri", "Dec 2025"]);
        assert_eq!(texts[texts.len() - 2..], ["Less", "More"]);
    }

    #[test]
    fn a_year_fits_a_wide_column_and_scrolls_from_its_end_in_a_narrow_one() {
        let wide = layout(&props(&year()), 720.0);
        assert_eq!(wide.hits.len(), 365, "53 weeks from Monday 1 December, every day of them");
        assert_eq!(wide.hits[0].tip.rows[0].value, "No commits");
        assert_eq!(wide.hits[1].tip.rows[0].value, "7 commits");
        assert!(wide.width == 720.0 && !wide.scrolls_from_end);
        let narrow = layout(&props(&year()), 390.0);
        assert_eq!(narrow.hits.len(), 365);
        assert!(narrow.width > 390.0 && narrow.scrolls_from_end, "{}", narrow.width);
        for scene in [&wide, &narrow] {
            for (x, _, _) in cells(scene) {
                assert!(x >= 0.0 && x < scene.width, "{x}");
            }
        }
    }

    fn texts(scene: &Scene) -> Vec<&Text> {
        scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    /// Where a label's text starts and ends by the generous estimate the layout makes room with.
    fn span(text: &Text) -> (f32, f32) {
        let shown = (tick_width(&text.text) as f32).min(text.max_width.unwrap_or(f32::MAX));
        match text.anchor {
            Anchor::Start => (text.x, text.x + shown),
            Anchor::Middle => (text.x - shown / 2.0, text.x + shown / 2.0),
            Anchor::End => (text.x - shown, text.x),
        }
    }

    #[test]
    fn a_short_calendar_fills_the_column_with_its_whole_legend() {
        let days = r#"{"data": [{"date": "2026-12-10", "value": 3}, {"date": "2026-12-14", "value": 5}]}"#;
        let scene = layout(&props(days), 720.0);
        let days = &cells(&scene)[..scene.hits.len()];
        let right = scene.items.iter().fold(0.0_f32, |right, item| match item {
            Item::Rect { x, width, .. } => right.max(x + width),
            _ => right,
        });
        assert_eq!(days[0].0, DAY_LANE as f32, "the first week right after the day names");
        assert!(right > 719.0 && right <= 720.0, "the weeks reach the right edge: {right}");
        for text in texts(&scene) {
            let (left, right) = span(text);
            assert!(left >= 0.0 && right <= scene.width, "{:?} spans {left}…{right}", text.text);
        }
    }

    #[test]
    fn a_calendar_ends_with_its_last_day_and_its_month_names_carry_the_year() {
        let days = |from: &str, count: i64| {
            let from = NaiveDate::parse_from_str(from, "%Y-%m-%d").unwrap();
            let days: Vec<String> =
                (0..count).map(|day| format!(r#"{{"date": "{}", "value": 1}}"#, from + Duration::days(day))).collect();
            props(&format!(r#"{{"data": [{}]}}"#, days.join(", ")))
        };
        let months = |scene: &Scene| -> Vec<String> {
            texts(scene).iter().filter(|text| text.y < MONTH_LANE as f32).map(|text| text.text.clone()).collect()
        };
        let autumn = layout(&days("2026-10-02", 76), 767.0);
        assert_eq!(months(&autumn), ["Sep 2026", "Oct", "Nov", "Dec"], "18 weeks fill a wide column");
        assert!(autumn.width == 767.0 && !autumn.scrolls_from_end);
        let across = months(&layout(&days("2026-11-20", 80), 767.0));
        assert!(across.contains(&"Jan 2027".to_owned()), "{across:?}");
        let narrow = months(&layout(&days("2026-10-24", 51), 390.0));
        assert_eq!(narrow, ["Nov 2026", "Dec"], "9 weeks fill a narrow one");
        let tight_year = months(&layout(&days("2025-12-17", 365), 390.0));
        assert!(tight_year.iter().any(|name| name.ends_with("2026")) && tight_year.len() > 4, "{tight_year:?}");
        let years = layout(&days("2024-03-01", 1000), 767.0);
        let names: Vec<&str> = texts(&years).iter().map(|text| text.text.as_str()).collect();
        assert!(
            !years.scrolls_from_end && years.hits.len() == 3 * 48 * 7 - 4,
            "three rows of 48 weeks, to Wednesday 25 November"
        );
        let dated: Vec<&&str> = names.iter().filter(|name| name.contains("20")).collect();
        assert_eq!(dated, [&"Mar 2024", &"Jan 2025", &"Feb 2025", &"Jan 2026"], "each row starts with its year");
        assert!(layout(&days("2024-03-01", 1000), 390.0).scrolls_from_end);
        assert!(layout(&days("2020-01-01", 6 * 365), 1500.0).hits.len() >= 6 * 365, "six years fit three wide rows");
    }

    #[test]
    fn a_crowded_matrix_scrolls_from_its_start_and_its_names_never_meet() {
        let row: Vec<String> = (0..60).map(|value| value.to_string()).collect();
        let json = format!(
            r#"{{"data": [[{}], [{}]], "rows": ["Production cluster east", "Dev"], "columns": [{}]}}"#,
            row.join(", "),
            row.join(", "),
            row.join(", ")
        );
        let scene = layout(&props(&json), 260.0);
        assert!(scene.width > 260.0 && !scene.scrolls_from_end, "{}", scene.width);
        for item in &scene.items {
            let Item::Rect { x, width, .. } = item else { continue };
            assert!(x + width <= scene.width, "{x} + {width}");
        }
        let row = &cells(&scene)[..60];
        assert!(row.windows(2).all(|pair| pair[1].0 - pair[0].0 >= (CELL_MIN_WIDTH + CELL_GAP) as f32 - 0.01));
        let names: Vec<(f32, f32)> =
            texts(&scene).into_iter().filter(|text| text.y < COLUMN_LANE as f32).map(span).collect();
        assert!(names.len() > 3, "{names:?}");
        assert!(names.first().unwrap().0 >= 0.0 && names.last().unwrap().1 <= scene.width, "{names:?}");
        for pair in names.windows(2) {
            assert!(pair[0].1 + LABEL_GAP as f32 <= pair[1].0 + 0.5, "{pair:?}");
        }
    }

    #[test]
    fn rows_of_numbers_make_a_matrix_scaled_from_the_least_to_the_most() {
        let scene = layout(
            &props(
                r#"{"data": [[0, 5], [10, null]], "rows": ["North", "South"], "columns": ["Q1", "Q2"], "color": "chart2"}"#,
            ),
            400.0,
        );
        let grid: Vec<Option<f32>> = cells(&scene)[..4].iter().map(|cell| cell.2).collect();
        assert_eq!(grid, [Some(0.12), Some(0.56), Some(1.0), None]);
        assert_eq!(scene.hits[1].tip.title, "North · Q2");
        assert_eq!(scene.hits[3].tip.rows[0].value, "No value");
        assert!(matches!(&scene.items.iter().find(|item| matches!(item, Item::Rect { .. })),
            Some(Item::Rect { paint, .. }) if paint.fill == Some(Color::token("chart-2"))));
        assert_eq!(layout(&props(r#"{"data": []}"#), 400.0).height, 0.0);
    }
}
