//! Heatmap: values as cells on one colour's scale, with a legend. Days make a calendar of weeks, a
//! column a week from Monday, like a contribution graph; rows of numbers make a matrix.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use motile_openui::format::NumberFormat;
use motile_openui::{Map, Value, js};

use super::scene::{Anchor, Color, Font, Hit, Item, Layer, Paint, Region, Scene, Stroke, Text, Tip, TipRow, round};
use super::svg::{css_color, openui_color};

/// A calendar's cells, at most and at least, and the gap between them.
const DAY_MAX: f64 = 14.0;
const DAY_MIN: f64 = 9.0;
const DAY_GAP: f64 = 3.0;
/// The most weeks a calendar shows: a year.
const MAX_WEEKS: i64 = 53;
/// The day names' lane, and the month names' above the grid.
const DAY_LANE: f64 = 30.0;
const MONTH_LANE: f64 = 18.0;
/// A matrix's cells, and the gap between them.
const CELL_MAX_WIDTH: f64 = 56.0;
const CELL_MIN_WIDTH: f64 = 6.0;
const CELL_MIN_HEIGHT: f64 = 14.0;
const CELL_MAX_HEIGHT: f64 = 32.0;
const CELL_GAP: f64 = 2.0;
const MAX_CELLS: usize = 60;
const ROW_LANE_MAX: f64 = 120.0;
const COLUMN_LANE: f64 = 18.0;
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
        Item::Rect {
            x: round(x),
            y: round(y),
            width: round(side.0),
            height: round(side.1),
            rx: radius,
            ry: radius,
            paint,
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

    /// The legend under the grid, its right edge at `right`: what the ends mean and five swatches.
    fn legend(&self, right: f64, y: f64, side: f64, ends: [&str; 2], strengths: [Option<f64>; 5]) -> Vec<Item> {
        let swatch = side.min(SWATCH_MAX);
        let swatches = 5.0 * swatch + 4.0 * SWATCH_GAP;
        let more_width = js::utf16_len(ends[1]) as f64 * TICK * 0.62;
        let start = right - more_width - 6.0 - swatches;
        let baseline = y + LEGEND_HEIGHT / 2.0 + TICK * 0.35;
        let mut items = vec![tick(ends[0], start - 6.0, baseline, Anchor::End)];
        for (index, strength) in strengths.into_iter().enumerate() {
            let x = start + index as f64 * (swatch + SWATCH_GAP);
            items.push(self.cell(x, y + (LEGEND_HEIGHT - swatch) / 2.0, (swatch, swatch), strength));
        }
        items.push(tick(ends[1], right, baseline, Anchor::End));
        items
    }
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

/// The cell under the pointer: outlined, with what it holds in a tooltip beside it.
fn hit(x: f64, y: f64, side: (f64, f64), width: f64, title: String, value: String) -> Hit {
    let left = x + side.0 / 2.0 > width / 2.0;
    let edge = if left { x - TIP_GAP } else { x + side.0 + TIP_GAP };
    let radius = round((side.0.min(side.1) * 0.2).min(4.0));
    let outline = Paint::stroke(Stroke::new(Color::token("foreground"), 1.5));
    Hit {
        region: Region::Rect { x: round(x), y: round(y), width: round(side.0), height: round(side.1) },
        at: 0,
        lit: vec![Item::Rect {
            x: round(x),
            y: round(y),
            width: round(side.0),
            height: round(side.1),
            rx: radius,
            ry: radius,
            paint: outline,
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

/// Where a grid `wide` starts, centred in the column.
fn centred(wide: f64, width: f64) -> f64 {
    ((width - wide) / 2.0).max(0.0).floor()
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
    let monday = |day: NaiveDate| day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
    let mut start = monday(first).max(monday(last) - Duration::weeks(MAX_WEEKS - 1));
    let room = width - DAY_LANE + DAY_GAP;
    let mut weeks = (last - start).num_days() / 7 + 1;
    let mut side = (room / weeks as f64 - DAY_GAP).floor().min(DAY_MAX);
    if side < DAY_MIN {
        side = DAY_MIN;
        weeks = ((room / (side + DAY_GAP)).floor() as i64).max(1);
        start = monday(last) - Duration::weeks(weeks - 1);
    }
    let shown_from = first.max(start);
    let most = days.range(shown_from..).map(|(_, value)| *value).fold(0.0, f64::max);
    let step = |value: f64| match value > 0.0 && most > 0.0 {
        true => Some(STEPS[((value / most * 4.0).ceil() as usize).clamp(1, 4) - 1]),
        false => None,
    };
    let pitch = side + DAY_GAP;
    let left = centred(DAY_LANE + weeks as f64 * pitch - DAY_GAP, width);
    let mut items = Vec::new();
    let mut hits = Vec::new();
    for (row, name) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
        let y = MONTH_LANE + f64::from(row) * pitch + side / 2.0 + TICK * 0.35;
        items.push(tick(name, left, y, Anchor::Start));
    }
    let mut labelled: Option<i64> = None;
    for week in 0..weeks {
        let monday = start + Duration::weeks(week);
        let first_of_month = (0..7).map(|day| monday + Duration::days(day)).find(|day| day.day() == 1);
        let named = match (first_of_month, labelled) {
            (Some(day), _) if monday <= last => Some(day),
            (None, None) if week == 0 => Some(monday),
            _ => None,
        };
        let x = left + DAY_LANE + week as f64 * pitch;
        let Some(name) = named.map(|day| day.format("%b").to_string()) else { continue };
        let fits = x + js::utf16_len(&name) as f64 * TICK * 0.62 <= width;
        if !fits || labelled.is_some_and(|before| week - before < 3) {
            continue;
        }
        items.push(tick(&name, x, MONTH_LANE - 6.0, Anchor::Start));
        labelled = Some(week);
    }
    let mut day = shown_from;
    while day <= last {
        let week = (day - start).num_days() / 7;
        let row = day.weekday().num_days_from_monday();
        let (x, y) = (left + DAY_LANE + week as f64 * pitch, MONTH_LANE + f64::from(row) * pitch);
        let value = days.get(&day).copied().unwrap_or(0.0);
        items.push(scale.cell(x, y, (side, side), step(value)));
        hits.push(hit(x, y, (side, side), width, day.format("%a, %b %-d, %Y").to_string(), scale.value(value)));
        day += Duration::days(1);
    }
    let bottom = MONTH_LANE + 7.0 * pitch - DAY_GAP;
    let right = left + DAY_LANE + weeks as f64 * pitch - DAY_GAP;
    let strengths = [None, Some(STEPS[0]), Some(STEPS[1]), Some(STEPS[2]), Some(STEPS[3])];
    items.extend(scale.legend(right, bottom + LEGEND_GAP, side, ["Less", "More"], strengths));
    let count = (last - shown_from).num_days() + 1;
    let label =
        format!("Heatmap of {count} days, {} to {}", shown_from.format("%b %-d, %Y"), last.format("%b %-d, %Y"));
    finish(width, bottom + LEGEND_GAP + LEGEND_HEIGHT, label, items, hits)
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
    let names = |key: &str| -> Vec<String> {
        props.get(key).and_then(Value::as_array).unwrap_or_default().iter().map(js::to_string).collect()
    };
    let (row_names, column_names) = (names("rows"), names("columns"));
    let longest = row_names.iter().map(|name| js::utf16_len(name) as f64 * TICK * 0.62).fold(0.0, f64::max);
    let lane = if row_names.is_empty() { 0.0 } else { (longest + 8.0).min(ROW_LANE_MAX) };
    let head = if column_names.is_empty() { 0.0 } else { COLUMN_LANE };
    let cell_width = ((width - lane + CELL_GAP) / columns as f64 - CELL_GAP).clamp(CELL_MIN_WIDTH, CELL_MAX_WIDTH);
    let cell_height = cell_width.clamp(CELL_MIN_HEIGHT, CELL_MAX_HEIGHT);
    let side = (cell_width, cell_height);
    let left = centred(lane + columns as f64 * (cell_width + CELL_GAP) - CELL_GAP, width);
    let known = values.iter().flatten().flatten().copied();
    let (low, high) = known.fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)));
    let strength = |value: Option<f64>| {
        let value = value?;
        let share = if high > low { (value - low) / (high - low) } else { 1.0 };
        Some(FAINTEST + (1.0 - FAINTEST) * share)
    };
    let mut items = Vec::new();
    let mut hits = Vec::new();
    for (index, name) in column_names.iter().take(columns).enumerate() {
        let x = left + lane + index as f64 * (cell_width + CELL_GAP) + cell_width / 2.0;
        let label = tick(name, x, head - 6.0, Anchor::Middle);
        items.push(match label {
            Item::Text(text) => Item::Text(Text { max_width: Some(round(cell_width + CELL_GAP)), ..text }),
            other => other,
        });
    }
    for (row, cells) in values.iter().enumerate() {
        let y = head + row as f64 * (cell_height + CELL_GAP);
        let row_name = row_names.get(row).cloned().unwrap_or_else(|| format!("Row {}", row + 1));
        if let Some(Item::Text(text)) =
            row_names.get(row).map(|name| tick(name, left, y + cell_height / 2.0 + TICK * 0.35, Anchor::Start))
        {
            items.push(Item::Text(Text { max_width: Some(round(lane - 8.0)), ..text }));
        }
        for column in 0..columns {
            let x = left + lane + column as f64 * (cell_width + CELL_GAP);
            let value = cells.get(column).copied().flatten();
            items.push(scale.cell(x, y, side, strength(value)));
            let column_name = column_names.get(column).cloned().unwrap_or_else(|| format!("Column {}", column + 1));
            let shown = value.map_or_else(|| "No value".to_owned(), |value| scale.value(value));
            hits.push(hit(x, y, side, width, format!("{row_name} · {column_name}"), shown));
        }
    }
    let bottom = head + values.len() as f64 * (cell_height + CELL_GAP) - CELL_GAP;
    let right = left + lane + columns as f64 * (cell_width + CELL_GAP) - CELL_GAP;
    let format = |value: f64| NumberFormat::decimal(0, 2).format(value);
    let (low_text, high_text) = if high >= low { (format(low), format(high)) } else { (String::new(), String::new()) };
    let strengths = [0.0, 0.25, 0.5, 0.75, 1.0].map(|share| Some(FAINTEST + (1.0 - FAINTEST) * share));
    items.extend(scale.legend(right, bottom + LEGEND_GAP, cell_height, [&low_text, &high_text], strengths));
    let label = format!("Heatmap of {} rows and {columns} columns", values.len());
    finish(width, bottom + LEGEND_GAP + LEGEND_HEIGHT, label, items, hits)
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
        let days = &cells(&scene)[..8];
        assert_eq!(days.len(), 8, "Monday 2 to Monday 9 March");
        assert_eq!(days[0].0, days[6].0, "a week is a column");
        assert!(days[7].0 > days[0].0 && days[7].1 == days[0].1, "the next Monday starts the next");
        assert_eq!(
            days.iter().map(|cell| cell.2).collect::<Vec<_>>(),
            [Some(0.5), Some(0.3), None, None, None, None, None, Some(1.0)]
        );
        assert_eq!(scene.hits[1].tip.title, "Tue, Mar 3, 2026");
        assert_eq!(scene.hits[1].tip.rows[0].value, "2");
        let texts: Vec<&str> = scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text(text) => Some(text.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Mon", "Wed", "Fri", "Mar", "Less", "More"]);
    }

    #[test]
    fn a_year_fits_a_wide_column_and_a_narrow_one_keeps_the_latest_weeks() {
        let wide = layout(&props(&year()), 720.0);
        assert_eq!(wide.hits.len(), 365);
        assert_eq!(wide.hits[0].tip.rows[0].value, "No commits");
        assert_eq!(wide.hits[1].tip.rows[0].value, "7 commits");
        let narrow = layout(&props(&year()), 390.0);
        assert!(narrow.hits.len() < 365 && narrow.hits.len() > 150, "{}", narrow.hits.len());
        assert!(narrow.hits.last().unwrap().tip.title.ends_with("2026"));
        for scene in [&wide, &narrow] {
            for (x, _, _) in cells(scene) {
                assert!(x >= 0.0 && x < scene.width, "{x}");
            }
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
