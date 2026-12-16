//! Chart: bars (up or across), lines and areas over nice ticks, sparklines, scatter plots, and pies
//! and donuts with their key.

use std::f64::consts::PI;

use kurbo::Affine;
use motile_openui::format::NumberFormat;
use motile_openui::{Map, Value, js};

use super::scene::{
    Anchor, Color, Font, Gradient, Hit, Item, Join, Layer, Legend, LegendEntry, Paint, PathBuilder, Region, Scene,
    Stop, Stroke, Text, Tip, TipRow, Weight, round,
};
use super::svg::{css_color, openui_color};

const COLORS: [&str; 6] = ["chart-1", "chart-2", "chart-3", "chart-4", "chart-5", "chart-6"];
const MAX_SERIES: usize = 8;
const DEFAULT_HEIGHT: f64 = 240.0;
const SPARK_HEIGHT: f64 = 40.0;
const EMPTY_HEIGHT: f64 = 96.0;
const TOP: f64 = 10.0;
const BOTTOM: f64 = 26.0;
/// The room above a plot whose bars carry their values.
const LABELLED_TOP: f64 = 24.0;
/// How far a tooltip keeps from what it tells of.
const TIP_GAP: f64 = 10.0;
/// How far above a point's centre a tooltip beside it starts, so that its title lines up with it.
const TIP_RISE: f64 = 19.0;
/// Up to this many rows a line shows a dot on each.
const DOTTED_ROWS: usize = 7;
/// Up to this many bars of one series carry their values.
const LABELLED_BARS: usize = 8;
const MAX_X_LABELS: usize = 8;
const BAR_RADIUS: f64 = 4.0;
/// The surface's colour between touching marks: a stack's segments, a group's bars.
const SEAM: f64 = 1.0;
/// A stack's segment shorter than this is left out, so that the one under it takes the stack's rounded end.
const MIN_SEGMENT: f64 = 1.0;
const GROUP_GAP: f64 = 3.0;
const GRID_OPACITY: f32 = 0.12;
const BASELINE_OPACITY: f32 = 0.3;
const HOVER_OPACITY: f32 = 0.05;
/// A bar across's row: its label, its bar and its value on one line.
const ROW: f64 = 30.0;
const ROW_BAR: f64 = 14.0;
const GROUPED_ROW_BAR: f64 = 9.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Bar,
    Across,
    Line,
    Area,
    Spark,
    Pie,
    Donut,
    Scatter,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Bar => "bar",
            Kind::Across => "horizontal bar",
            Kind::Line => "line",
            Kind::Area => "area",
            Kind::Spark => "sparkline",
            Kind::Pie => "pie",
            Kind::Donut => "donut",
            Kind::Scatter => "scatter",
        }
    }
}

/// How values are written: compact on the axis ("$2B"), in full in a tooltip ("$1.24B").
#[derive(Debug)]
enum Format {
    Number,
    Currency(String),
    Percent,
}

impl Format {
    fn new(kind: Option<&str>, currency: Option<&str>) -> Format {
        match kind {
            Some("percent") => Format::Percent,
            Some("currency") => {
                let code = currency
                    .filter(|code| code.len() == 3 && code.chars().all(|c| c.is_ascii_alphabetic()))
                    .map(str::to_ascii_uppercase);
                Format::Currency(code.unwrap_or_else(|| "USD".to_owned()))
            }
            _ => Format::Number,
        }
    }

    fn write(&self, value: f64, compact: bool) -> String {
        if let Format::Percent = self {
            let fixed = js::to_fixed(value, if compact { 1 } else { 2 });
            return format!("{}%", js::number_to_string(js::string_to_number(&fixed)));
        }
        let big = value.abs() >= if compact { 1000.0 } else { 1e6 };
        let max = if compact && big { 1 } else { 2 };
        let format = match self {
            Format::Currency(code) => NumberFormat::currency(code.as_str(), 0, max),
            _ => NumberFormat::decimal(0, max),
        };
        if big { format.compact() } else { format }.format(value)
    }
}

struct Spec<'a> {
    kind: Kind,
    rows: Vec<&'a Map>,
    x: String,
    series: Vec<String>,
    stacked: bool,
    quiet: bool,
    height: f64,
    format: Format,
}

impl<'a> Spec<'a> {
    fn new(props: &'a Map) -> Option<Spec<'a>> {
        let kind = match props.get("type").and_then(Value::as_str) {
            Some("line") => Kind::Line,
            Some("area") => Kind::Area,
            Some("hbar" | "barh" | "horizontal") => Kind::Across,
            Some("sparkline" | "spark") => Kind::Spark,
            Some("pie") => Kind::Pie,
            Some("donut") => Kind::Donut,
            Some("scatter") => Kind::Scatter,
            _ => Kind::Bar,
        };
        let rows: Vec<&Map> = props
            .get("data")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_object)
            .collect();
        let first = *rows.first()?;
        let wanted = |value: &Value| match kind {
            Kind::Scatter => matches!(value, Value::Number(_)),
            _ => matches!(value, Value::String(_)),
        };
        let x = props
            .get("x")
            .and_then(Value::as_str)
            .filter(|x| !x.is_empty() && first.contains_key(*x))
            .or_else(|| first.iter().find(|(_, value)| wanted(value)).map(|(key, _)| key.as_str()))
            .or_else(|| (kind != Kind::Spark).then(|| first.keys().next().map(String::as_str)).flatten())
            .unwrap_or("undefined")
            .to_owned();
        let named: Vec<String> = props
            .get("series")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|series| series.as_str().map(str::to_owned))
            .collect();
        let given = props.get("series").and_then(Value::as_array).is_some_and(|series| !series.is_empty());
        let series = if given {
            named
        } else {
            first
                .iter()
                .filter(|(key, value)| **key != x && matches!(value, Value::Number(_)))
                .map(|(key, _)| key.clone())
                .collect()
        };
        let height = props.get("height").and_then(Value::as_number);
        let height = match kind {
            Kind::Spark => height.unwrap_or(SPARK_HEIGHT).clamp(24.0, 160.0),
            _ => height.unwrap_or(DEFAULT_HEIGHT).clamp(140.0, 480.0),
        };
        Some(Spec {
            kind,
            rows,
            x,
            series: series.into_iter().take(MAX_SERIES).collect(),
            stacked: props.get("stacked").is_some_and(js::truthy),
            quiet: props.get("quiet").is_some_and(js::truthy),
            height,
            format: Format::new(
                props.get("format").and_then(Value::as_str),
                props.get("currency").and_then(Value::as_str),
            ),
        })
    }

    /// Whether it stacks: a stack with a value below zero is drawn grouped, as it has no one total.
    fn stacks(&self) -> bool {
        self.stacked
            && self.series.len() > 1
            && !self.rows.iter().any(|row| self.series.iter().any(|key| num(row.get(key)) < 0.0))
    }

    fn label(&self, row: &Map) -> String {
        match row.get(&self.x) {
            None | Some(Value::Null) => String::new(),
            Some(value) => js::to_string(value),
        }
    }

    /// A tooltip's rows: each series' value in `row`, named when there are several.
    fn tip_rows(&self, row: &Map) -> Vec<TipRow> {
        let named = self.series.len() > 1;
        self.series
            .iter()
            .enumerate()
            .map(|(si, key)| TipRow {
                color: Some(series_color(si)),
                name: if named { key.clone() } else { String::new() },
                value: self.format.write(num(row.get(key)), false),
            })
            .collect()
    }
}

/// `Number(value) || 0`.
fn num(value: Option<&Value>) -> f64 {
    let number = value.map_or(f64::NAN, js::to_number);
    if number.is_nan() { 0.0 } else { number }
}

fn series_color(index: usize) -> Color {
    Color::token(COLORS[index % COLORS.len()])
}

/// The scene of a Chart's props at a column `width` wide.
pub fn layout(props: &Map, width: f64) -> Scene {
    if props.get("type").and_then(Value::as_str) == Some("meter") {
        return meter(props, width.max(0.0));
    }
    let Some(spec) = Spec::new(props) else { return empty(width.max(0.0)) };
    if width <= 0.0 {
        return Scene::empty(width.max(0.0), spec.height);
    }
    match spec.kind {
        Kind::Pie | Kind::Donut => pie(&spec, width),
        Kind::Scatter => scatter(&spec, width),
        Kind::Across => across(&spec, width),
        Kind::Spark => spark(&spec, width),
        _ => cartesian(&spec, width),
    }
}

const METER_HEIGHT: f64 = 6.0;

/// A Progress bar: a rounded track filled to `value` of `max`.
fn meter(props: &Map, width: f64) -> Scene {
    if width <= 0.0 {
        return Scene::empty(0.0, METER_HEIGHT);
    }
    let value = num(props.get("value"));
    let max = Some(num(props.get("max"))).filter(|max| *max > 0.0).unwrap_or(100.0);
    let share = if value.is_finite() { (value / max).clamp(0.0, 1.0) } else { 0.0 };
    let color = props
        .get("color")
        .and_then(|value| value.as_str().and_then(openui_color).or_else(|| css_color(value, None)))
        .unwrap_or(Color::token("chart-1"));
    let bar = |w: f64, paint: Paint| {
        let r = (METER_HEIGHT / 2.0).min(w / 2.0);
        Item::Rect { x: 0.0, y: 0.0, width: round(w), height: round(METER_HEIGHT), rx: round(r), ry: round(r), paint }
    };
    let mut items =
        vec![bar(width, Paint { fill_opacity: GRID_OPACITY, ..Paint::fill(Color::token("muted-foreground")) })];
    if share > 0.0 {
        items.push(bar((width * share).clamp(1.0_f64.min(width), width), Paint::fill(color)));
    }
    Scene { items, ..Scene::empty(width, METER_HEIGHT) }
}

/// A chart with no rows yet: a short plot that says so.
fn empty(width: f64) -> Scene {
    let mut scene = Scene::empty(width, EMPTY_HEIGHT);
    scene.items = vec![
        grid_line(0.0, width, EMPTY_HEIGHT - 1.0, true),
        text(
            "No data".to_owned(),
            width / 2.0,
            EMPTY_HEIGHT / 2.0 + 4.0,
            Anchor::Middle,
            Font::Caption,
            Color::token("muted-stronger-foreground"),
        ),
    ];
    scene
}

/// A step of 1, 2, 2.5, 5 or 10 times a power of ten, at least `span`.
fn nice_step(span: f64) -> f64 {
    if span <= 0.0 || span.is_nan() {
        return 1.0;
    }
    let power = 10f64.powf(span.log10().floor());
    let n = span / power;
    let factor = match n {
        n if n <= 1.0 => 1.0,
        n if n <= 2.0 => 2.0,
        n if n <= 2.5 => 2.5,
        n if n <= 5.0 => 5.0,
        _ => 10.0,
    };
    factor * power
}

fn ticks(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let count = ((hi - lo) / step).round();
    if !count.is_finite() || count < 0.0 {
        return Vec::new();
    }
    (0..=count as usize).map(|k| lo + k as f64 * step).collect()
}

/// A label's width by a generous estimate: DM Sans's widest common characters, 0.7 em each.
fn label_width(label: &str, size: f64) -> f64 {
    js::utf16_len(label) as f64 * size * 0.7
}

/// The y axis's gutter: wide enough for its longest tick label.
fn gutter(ticks: &[f64], format: &Format) -> f64 {
    let longest = ticks.iter().map(|tick| label_width(&format.write(*tick, true), 11.0)).fold(0.0, f64::max);
    longest + 12.0
}

fn legend(spec: &Spec) -> Option<Legend> {
    if spec.series.len() < 2 {
        return None;
    }
    let entries = spec
        .series
        .iter()
        .enumerate()
        .map(|(index, series)| LegendEntry { color: series_color(index), label: series.clone(), share: None })
        .collect();
    Some(Legend { beside: false, entries })
}

/// A hairline across the plot, a step off the surface; the baseline a step stronger.
fn grid_line(x1: f64, x2: f64, y: f64, baseline: bool) -> Item {
    let mut path = PathBuilder::new(Affine::IDENTITY);
    path.move_to(x1, y);
    path.line_to(x2, y);
    let stroke = Stroke::new(Color::token("muted-foreground"), 1.0);
    Item::Path {
        path: path.finish().unwrap_or_default(),
        paint: Paint { opacity: if baseline { BASELINE_OPACITY } else { GRID_OPACITY }, ..Paint::stroke(stroke) },
    }
}

fn text(text: String, x: f64, y: f64, anchor: Anchor, font: Font, color: Color) -> Item {
    Item::Text(Text { text, x: round(x), y: round(y), anchor, font, color, opacity: 1.0, max_width: None, dots: None })
}

fn tick_label(text_: String, x: f64, y: f64, anchor: Anchor) -> Item {
    text(text_, x, y, anchor, Font::Tick, Color::token("muted-foreground"))
}

/// A value printed at the end of its bar.
fn value_label(text_: String, x: f64, y: f64, anchor: Anchor) -> Item {
    text(text_, x, y, anchor, Font::Ui { size: 11.0, weight: Weight::Medium }, Color::token("muted-foreground"))
}

/// Where a label centred on `x` goes: against the scene's edge instead where it would cross it.
fn centred(label: &str, x: f64, size: f64, width: f64) -> (f64, Anchor) {
    let half = label_width(label, size) / 2.0;
    if x - half < 0.0 {
        return (0.0, Anchor::Start);
    }
    if x + half > width {
        return (width, Anchor::End);
    }
    (x, Anchor::Middle)
}

fn dot(cx: f64, cy: f64, r: f64, color: Color) -> Item {
    Item::Circle {
        cx: round(cx),
        cy: round(cy),
        r: round(r),
        paint: Paint {
            fill: Some(color),
            stroke: Some(Stroke::new(Color::Surface(Layer::Base), 2.0)),
            ..Paint::default()
        },
    }
}

/// The band a hovered row or column lights, faintly.
fn hover_band(x: f64, y: f64, width: f64, height: f64) -> Item {
    Item::Rect {
        x: round(x),
        y: round(y),
        width: round(width),
        height: round(height),
        rx: 4.0,
        ry: 4.0,
        paint: Paint { fill_opacity: HOVER_OPACITY, ..Paint::fill(Color::token("foreground")) },
    }
}

/// A tooltip beside what spans `reach` either side of `x`, on the side of the scene with more room,
/// its top at `y`.
fn tip(x: f64, reach: f64, y: f64, width: f64, title: String, rows: Vec<TipRow>) -> Tip {
    let left = x > width / 2.0;
    let edge = if left { x - reach - TIP_GAP } else { x + reach + TIP_GAP };
    Tip { x: round(edge), y: round(y.max(0.0)), left, title, rows }
}

/// The end of a bar away from its baseline, the only one that is rounded.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Top,
    Bottom,
    Right,
    Left,
}

/// A bar whose two corners at `end` are rounded as far as they fit, the others square.
fn bar(x: f64, y: f64, width: f64, height: f64, radius: f64, end: Option<End>, color: Color) -> Option<Item> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let radius = match end {
        Some(End::Top | End::Bottom) => radius.min(width / 2.0).min(height),
        Some(End::Left | End::Right) => radius.min(height / 2.0).min(width),
        None => 0.0,
    };
    let Some(end) = end.filter(|_| radius > 0.0) else {
        let (x, y, width, height) = (round(x), round(y), round(width), round(height));
        return Some(Item::Rect { x, y, width, height, rx: 0.0, ry: 0.0, paint: Paint::fill(color) });
    };
    let corners = match end {
        End::Top => [radius, radius, 0.0, 0.0],
        End::Bottom => [0.0, 0.0, radius, radius],
        End::Right => [0.0, radius, radius, 0.0],
        End::Left => [radius, 0.0, 0.0, radius],
    };
    cornered(x, y, width, height, corners).map(|path| Item::Path { path, paint: Paint::fill(color) })
}

/// A rectangle whose corners (top left, top right, bottom right, bottom left) are quarter circles
/// of their radii.
fn cornered(x: f64, y: f64, width: f64, height: f64, [tl, tr, br, bl]: [f64; 4]) -> Option<super::scene::Path> {
    const KAPPA: f64 = 0.552_284_749_830_793_6;
    let (right, bottom) = (x + width, y + height);
    let mut path = PathBuilder::new(Affine::IDENTITY);
    path.move_to(x + tl, y);
    path.line_to(right - tr, y);
    if tr > 0.0 {
        path.cubic_to(right - tr + tr * KAPPA, y, right, y + tr - tr * KAPPA, right, y + tr);
    }
    path.line_to(right, bottom - br);
    if br > 0.0 {
        path.cubic_to(right, bottom - br + br * KAPPA, right - br + br * KAPPA, bottom, right - br, bottom);
    }
    path.line_to(x + bl, bottom);
    if bl > 0.0 {
        path.cubic_to(x + bl - bl * KAPPA, bottom, x, bottom - bl + bl * KAPPA, x, bottom - bl);
    }
    path.line_to(x, y + tl);
    if tl > 0.0 {
        path.cubic_to(x, y + tl - tl * KAPPA, x + tl - tl * KAPPA, y, x + tl, y);
    }
    path.close();
    path.finish()
}

/// A number as `toFixed(1)` writes it.
fn tenth(value: f64) -> f64 {
    js::string_to_number(&js::to_fixed(value, 1))
}

/// The tangent at each point of a monotone cubic through them (Fritsch and Carlson, as d3's
/// `curveMonotoneX`): it never overshoots, so a peak stays where the data has it.
fn tangents(points: &[(f64, f64)]) -> Vec<f64> {
    let n = points.len();
    let slope = |i: usize| {
        let (dx, dy) = (points[i + 1].0 - points[i].0, points[i + 1].1 - points[i].1);
        if dx == 0.0 { 0.0 } else { dy / dx }
    };
    if n < 2 {
        return vec![0.0; n];
    }
    let mut t = vec![0.0; n];
    for i in 1..n - 1 {
        let (s0, s1) = (slope(i - 1), slope(i));
        let (h0, h1) = (points[i].0 - points[i - 1].0, points[i + 1].0 - points[i].0);
        if s0 * s1 <= 0.0 || h0 + h1 == 0.0 {
            continue;
        }
        let p = (s0 * h1 + s1 * h0) / (h0 + h1);
        t[i] = s0.signum() * s0.abs().min(s1.abs()).min(0.5 * p.abs()) * 2.0;
    }
    t[0] = if n > 2 { (3.0 * slope(0) - t[1]) / 2.0 } else { slope(0) };
    t[n - 1] = if n > 2 { (3.0 * slope(n - 2) - t[n - 2]) / 2.0 } else { slope(n - 2) };
    if slope(0) * t[0] < 0.0 {
        t[0] = 0.0;
    }
    if slope(n - 2) * t[n - 1] < 0.0 {
        t[n - 1] = 0.0;
    }
    t
}

/// Runs a monotone curve through `points` from where the path is, or from the first point when
/// `start` says so.
fn curve(path: &mut PathBuilder, points: &[(f64, f64)], start: bool) {
    let Some(&(x0, y0)) = points.first() else { return };
    if start {
        path.move_to(x0, y0)
    } else {
        path.line_to(x0, y0)
    }
    let t = tangents(points);
    for i in 1..points.len() {
        let ((xa, ya), (xb, yb)) = (points[i - 1], points[i]);
        let h = (xb - xa) / 3.0;
        path.cubic_to(xa + h, ya + t[i - 1] * h, xb - h, yb - t[i] * h, xb, yb);
    }
}

/// Runs straight segments through `points`; stacked layers take these, as curves drawn apart
/// can cross between their points.
fn straight(path: &mut PathBuilder, points: &[(f64, f64)], start: bool) {
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 && start { path.move_to(x, y) } else { path.line_to(x, y) }
    }
}

/// A stacked segment from `a` to `b`, cut by half a seam at the ends that meet another, but never
/// below 1 long when it was at least 1.
fn seamed(a: f64, b: f64, cut_a: bool, cut_b: bool) -> (f64, f64) {
    let ends = f64::from(u8::from(cut_a) + u8::from(cut_b)).max(1.0);
    let cut = (SEAM / 2.0).min(((b - a - 1.0) / ends).max(0.0));
    (a + if cut_a { cut } else { 0.0 }, b - if cut_b { cut } else { 0.0 })
}

fn cartesian(spec: &Spec, width: f64) -> Scene {
    let Spec { rows, series, kind, height, format, .. } = spec;
    let height = *height;
    let bars = *kind == Kind::Bar;
    let stacked = spec.stacks() && *kind != Kind::Line;
    let tops: Vec<Vec<f64>> = rows
        .iter()
        .map(|row| {
            let mut total = 0.0;
            series
                .iter()
                .map(|key| {
                    total += num(row.get(key)).max(0.0);
                    total
                })
                .collect()
        })
        .collect();
    let values: Vec<f64> = if stacked {
        tops.iter().map(|top| top.last().copied().unwrap_or(0.0)).collect()
    } else {
        rows.iter().flat_map(|row| series.iter().map(|key| num(row.get(key)))).collect()
    };
    let labelled = bars && !stacked && series.len() == 1 && rows.len() <= LABELLED_BARS;
    let top = if labelled { LABELLED_TOP } else { TOP };
    let max = values.iter().copied().fold(0.0, f64::max);
    let min = values.iter().copied().fold(0.0, f64::min);
    let step = nice_step((max - min) / 5.0);
    let lo = (min / step).floor() * step;
    let hi = (lo + step).max((max / step).ceil() * step);
    let ticks = ticks(lo, hi, step);
    let left = gutter(&ticks, format);
    let right = if bars { 4.0 } else { 8.0 };
    let w = (width - left - right).max(10.0);
    let under = if labelled && min < 0.0 { 16.0 } else { 0.0 };
    let h = (height - top - BOTTOM - under).max(10.0);
    let n = rows.len().max(1);
    let band = w / n as f64;
    let x_at = |i: usize| match (bars, n) {
        (true, _) => left + band * i as f64 + band / 2.0,
        (false, 1) => left + w / 2.0,
        (false, _) => left + w * i as f64 / (n - 1) as f64,
    };
    let slot = if bars || n == 1 { band } else { w / (n - 1) as f64 };
    let y = |v: f64| top + h - (v - lo) / (hi - lo) * h;
    let longest = rows.iter().map(|row| js::utf16_len(&spec.label(row))).max().unwrap_or(0).max(1);
    let fits = ((longest as f64 * 6.6 + 16.0) / slot).ceil() as usize;
    let every = fits.max(n.div_ceil(MAX_X_LABELS)).max(1);

    let mut items = Vec::new();
    for tick in &ticks {
        items.push(grid_line(left, left + w, y(*tick), *tick == 0.0));
        items.push(tick_label(format.write(*tick, true), left - 10.0, y(*tick) + 4.0, Anchor::End));
    }
    for (i, row) in rows.iter().enumerate().step_by(every) {
        let label = spec.label(row);
        let (x, anchor) = centred(&label, x_at(i), 12.0, width);
        items.push(text(label, x, height - 6.0, anchor, Font::Caption, Color::token("muted-foreground")));
    }
    let under_marks = items.len() as u32;
    if bars {
        let histogram = band < 16.0;
        let grouped = !stacked && series.len() > 1;
        let (radius, single) = if histogram {
            (((band - 1.0) / 4.0).min(2.0), (band - 1.0).max(1.0))
        } else {
            (BAR_RADIUS, (band * 0.6).min(44.0))
        };
        for (i, row) in rows.iter().enumerate() {
            if stacked {
                let base_of = |si: usize| if si == 0 { 0.0 } else { tops[i][si - 1] };
                let shown: Vec<usize> =
                    (0..series.len()).filter(|&si| y(base_of(si)) - y(tops[i][si]) >= MIN_SEGMENT).collect();
                for (k, &si) in shown.iter().enumerate() {
                    let (top, base) = seamed(y(tops[i][si]), y(base_of(si)), k + 1 < shown.len(), k > 0);
                    let end = (k + 1 == shown.len()).then_some(End::Top);
                    items.extend(bar(x_at(i) - single / 2.0, top, single, base - top, radius, end, series_color(si)));
                }
                continue;
            }
            let k = series.len() as f64;
            let gap = if grouped { GROUP_GAP.min(band * 0.72 / k / 4.0) } else { 0.0 };
            let each = if grouped { ((band * 0.72 - gap * (k - 1.0)) / k).clamp(1.0, 24.0) } else { single };
            let group = each * k + gap * (k - 1.0);
            for (si, key) in series.iter().enumerate() {
                let v = num(row.get(key));
                let x = x_at(i) - group / 2.0 + (each + gap) * si as f64;
                let end = if v < 0.0 { End::Bottom } else { End::Top };
                items.extend(bar(
                    x,
                    y(v).min(y(0.0)),
                    each,
                    (y(0.0) - y(v)).abs(),
                    radius,
                    Some(end),
                    series_color(si),
                ));
            }
            if labelled {
                let v = num(row.get(&series[0]));
                let at = if v < 0.0 { y(v) + 14.0 } else { y(v) - 6.0 };
                items.push(value_label(format.write(v, true), x_at(i), at, Anchor::Middle));
            }
        }
    }
    let lines = matches!(kind, Kind::Line | Kind::Area);
    let value_at = |i: usize, si: usize| if stacked { tops[i][si] } else { num(rows[i].get(&series[si])) };
    if lines {
        for (si, _) in series.iter().enumerate() {
            let color = series_color(si);
            let base_at = |i: usize| if stacked && si > 0 { tops[i][si - 1] } else { lo.max(0.0).min(hi) };
            let points: Vec<(f64, f64)> =
                (0..rows.len()).map(|i| (tenth(x_at(i)), tenth(y(value_at(i, si))))).collect();
            if *kind == Kind::Area && rows.len() > 1 {
                let under: Vec<(f64, f64)> =
                    (0..rows.len()).rev().map(|i| (tenth(x_at(i)), tenth(y(base_at(i))))).collect();
                items.extend(area(&points, &under, color.clone(), stacked));
            }
            let mut path = PathBuilder::new(Affine::IDENTITY);
            if stacked {
                straight(&mut path, &points, true);
            } else {
                curve(&mut path, &points, true);
            }
            let stroke = Stroke::new(color.clone(), 2.0).round();
            items.extend(path.finish().map(|path| Item::Path { path, paint: Paint::stroke(stroke) }));
            if rows.len() <= DOTTED_ROWS {
                items.extend((0..rows.len()).map(|i| dot(x_at(i), y(value_at(i, si)), 3.0, color.clone())));
            }
        }
    }

    let at = if bars { under_marks } else { items.len() as u32 };
    let hits = (0..rows.len())
        .map(|i| {
            let (from, to) = if bars {
                (left + band * i as f64, left + band * (i + 1) as f64)
            } else {
                let from = if i == 0 { 0.0 } else { (x_at(i - 1) + x_at(i)) / 2.0 };
                let to = if i + 1 == rows.len() { width } else { (x_at(i) + x_at(i + 1)) / 2.0 };
                (from, to)
            };
            let mut lit = Vec::new();
            if bars {
                lit.push(hover_band(from, top, to - from, h));
            } else {
                let mut guide = PathBuilder::new(Affine::IDENTITY);
                guide.move_to(x_at(i), top);
                guide.line_to(x_at(i), top + h);
                let stroke = Stroke::new(Color::token("muted-foreground"), 1.0);
                lit.extend(
                    guide
                        .finish()
                        .map(|path| Item::Path { path, paint: Paint { opacity: 0.4, ..Paint::stroke(stroke) } }),
                );
                lit.extend((0..series.len()).map(|si| dot(x_at(i), y(value_at(i, si)), 4.5, series_color(si))));
            }
            Hit {
                region: Region::Rect { x: round(from), y: 0.0, width: round(to - from), height: round(height) },
                at,
                lit,
                tip: tip(
                    x_at(i),
                    if bars { band / 2.0 } else { 0.0 },
                    top,
                    width,
                    spec.label(rows[i]),
                    spec.tip_rows(rows[i]),
                ),
            }
        })
        .collect();

    Scene {
        width: round(width),
        height: round(height),
        label: Some(format!("{} chart of {} by {}", kind.name(), series.join(", "), spec.x)),
        items,
        hits,
        legend: legend(spec),
        ..Scene::default()
    }
}

/// The band between a series' line and what it stands on, washed in its colour and fading down.
fn area(points: &[(f64, f64)], under: &[(f64, f64)], color: Color, stacked: bool) -> Option<Item> {
    let mut path = PathBuilder::new(Affine::IDENTITY);
    if stacked {
        straight(&mut path, points, true);
    } else {
        curve(&mut path, points, true);
    }
    straight(&mut path, under, false);
    path.close();
    let all = || points.iter().chain(under);
    let top = all().map(|(_, y)| *y).fold(f64::INFINITY, f64::min);
    let bottom = all().map(|(_, y)| *y).fold(f64::NEG_INFINITY, f64::max);
    let left = all().map(|(x, _)| *x).fold(f64::INFINITY, f64::min);
    if bottom <= top {
        return None;
    }
    let (from, to) = if stacked { (0.35, 0.12) } else { (0.28, 0.0) };
    let gradient = Gradient {
        x1: round(left),
        y1: round(top),
        x2: round(left),
        y2: round(bottom),
        stops: vec![Stop { at: 0.0, color: color.clone(), opacity: from }, Stop { at: 1.0, color, opacity: to }],
    };
    Some(Item::Path { path: path.finish()?, paint: Paint { gradient: Some(gradient), ..Paint::default() } })
}

/// A sparkline: one series' shape the column wide, with no axes, its last value marked.
fn spark(spec: &Spec, width: f64) -> Scene {
    let Some(key) = spec.series.first() else { return Scene::empty(width, spec.height) };
    let height = spec.height;
    let values: Vec<f64> = spec.rows.iter().map(|row| num(row.get(key))).collect();
    let (lo, hi) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo - 1.0, hi + 1.0) };
    let inset = 4.0;
    let n = values.len();
    let x_at = |i: usize| if n < 2 { width / 2.0 } else { inset + (width - 2.0 * inset) * i as f64 / (n - 1) as f64 };
    let y = |v: f64| inset + (height - 2.0 * inset) * (1.0 - (v - lo) / (hi - lo));
    let points: Vec<(f64, f64)> = values.iter().enumerate().map(|(i, v)| (tenth(x_at(i)), tenth(y(*v)))).collect();
    let color = series_color(0);
    let mut items = Vec::new();
    if n > 1 {
        let under = [(points[n - 1].0, height), (points[0].0, height)];
        items.extend(area(&points, &under, color.clone(), false));
    }
    let mut path = PathBuilder::new(Affine::IDENTITY);
    curve(&mut path, &points, true);
    let stroke = Stroke::new(color.clone(), 1.75).round();
    items.extend(path.finish().map(|path| Item::Path { path, paint: Paint::stroke(stroke) }));
    if let Some(&(x, y)) = points.last() {
        items.push(dot(x, y, 2.5, color.clone()));
    }
    let at = items.len() as u32;
    let hits = (0..n)
        .filter(|_| !spec.quiet)
        .map(|i| {
            let from = if i == 0 { 0.0 } else { (x_at(i - 1) + x_at(i)) / 2.0 };
            let to = if i + 1 == n { width } else { (x_at(i) + x_at(i + 1)) / 2.0 };
            Hit {
                region: Region::Rect { x: round(from), y: 0.0, width: round(to - from), height: round(height) },
                at,
                lit: vec![dot(x_at(i), y(values[i]), 3.5, color.clone())],
                tip: tip(
                    x_at(i),
                    4.0,
                    0.0,
                    width,
                    spec.label(spec.rows[i]),
                    spec.tip_rows(spec.rows[i]).into_iter().take(1).collect(),
                ),
            }
        })
        .collect();
    Scene {
        width: round(width),
        height: round(height),
        label: Some(format!("sparkline of {key}")),
        items,
        hits,
        ..Scene::default()
    }
}

/// Bars across: a row for each, its label at the start, its bar and then its value, so that long
/// names and rankings read down the rows.
fn across(spec: &Spec, width: f64) -> Scene {
    let Spec { rows, series, format, .. } = spec;
    let stacked = spec.stacks();
    let grouped = !stacked && series.len() > 1;
    let totals: Vec<f64> = rows.iter().map(|row| series.iter().map(|key| num(row.get(key)).max(0.0)).sum()).collect();
    let values: Vec<f64> = if stacked {
        totals.clone()
    } else {
        rows.iter().flat_map(|row| series.iter().map(|key| num(row.get(key)))).collect()
    };
    let max = values.iter().copied().fold(0.0, f64::max);
    let min = values.iter().copied().fold(0.0, f64::min);
    let (lo, hi) = if max > min { (min, max) } else { (min, min + 1.0) };
    let thickness = if grouped { GROUPED_ROW_BAR } else { ROW_BAR };
    let row_height =
        if grouped { thickness * series.len() as f64 + 2.0 * (series.len() as f64 - 1.0) + 16.0 } else { ROW };
    let labels: Vec<String> = rows.iter().map(|row| spec.label(row)).collect();
    let longest = labels.iter().map(|label| label_width(label, 12.0) * 0.8).fold(0.0, f64::max) + 4.0;
    let label_lane = longest.clamp(32.0, (width * 0.38).max(32.0));
    let written = |v: f64| format.write(v, true);
    let value_lane = values.iter().map(|v| label_width(&written(*v), 11.0) * 0.85).fold(0.0, f64::max) + 8.0;
    let x0 = label_lane + 12.0;
    let span = (width - x0 - value_lane).max(10.0);
    let x = |v: f64| x0 + (v - lo) / (hi - lo) * span;
    let height = row_height * rows.len() as f64;

    let mut items = Vec::new();
    if lo < 0.0 {
        let mut path = PathBuilder::new(Affine::IDENTITY);
        path.move_to(x(0.0), 0.0);
        path.line_to(x(0.0), height);
        let stroke = Stroke::new(Color::token("muted-foreground"), 1.0);
        items.extend(
            path.finish()
                .map(|path| Item::Path { path, paint: Paint { opacity: BASELINE_OPACITY, ..Paint::stroke(stroke) } }),
        );
    }
    let under_marks = items.len() as u32;
    let mut hits = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let middle = row_height * i as f64 + row_height / 2.0;
        items.push(Item::Text(Text {
            text: labels[i].clone(),
            x: 0.0,
            y: round(middle + 4.0),
            anchor: Anchor::Start,
            font: Font::Caption,
            color: Color::token("foreground"),
            opacity: 1.0,
            max_width: Some(round(label_lane)),
            dots: None,
        }));
        let mut ends = Vec::new();
        if stacked {
            let value = |si: usize| num(row.get(&series[si])).max(0.0);
            let shown: Vec<usize> = (0..series.len()).filter(|&si| x(value(si)) - x(0.0) >= MIN_SEGMENT).collect();
            for (k, &si) in shown.iter().enumerate() {
                let (base, v) = ((0..si).map(value).sum::<f64>(), value(si));
                let (from, to) = seamed(x(base), x(base + v), k > 0, k + 1 < shown.len());
                let end = (k + 1 == shown.len()).then_some(End::Right);
                items.extend(bar(
                    from,
                    middle - thickness / 2.0,
                    to - from,
                    thickness,
                    BAR_RADIUS,
                    end,
                    series_color(si),
                ));
            }
            ends.push((x(totals[i]), middle, totals[i]));
        } else {
            let k = series.len() as f64;
            let block = thickness * k + 2.0 * (k - 1.0);
            for (si, key) in series.iter().enumerate() {
                let v = num(row.get(key));
                let y = middle - block / 2.0 + (thickness + 2.0) * si as f64;
                let (from, to) = (x(v.min(0.0)), x(v.max(0.0)));
                let end = if v < 0.0 { End::Left } else { End::Right };
                items.extend(bar(from, y, to - from, thickness, BAR_RADIUS, Some(end), series_color(si)));
                ends.push((x(v.max(0.0)), y + thickness / 2.0, v));
            }
        }
        for (end, y, v) in ends {
            items.push(value_label(written(v), end + 6.0, y + 4.0, Anchor::Start));
        }
        hits.push(Hit {
            region: Region::Rect {
                x: 0.0,
                y: round(row_height * i as f64),
                width: round(width),
                height: round(row_height),
            },
            at: under_marks,
            lit: vec![hover_band(x0 - 6.0, row_height * i as f64 + 2.0, width - x0 + 6.0, row_height - 4.0)],
            tip: tip(
                x(values_end(row, series, stacked)),
                0.0,
                middle - TIP_RISE,
                width,
                labels[i].clone(),
                spec.tip_rows(row),
            ),
        });
    }
    Scene {
        width: round(width),
        height: round(height),
        label: Some(format!("{} chart of {} by {}", Kind::Across.name(), series.join(", "), spec.x)),
        items,
        hits,
        legend: legend(spec),
        ..Scene::default()
    }
}

/// Where a row's bars end: its total in a stack, its largest value otherwise.
fn values_end(row: &Map, series: &[String], stacked: bool) -> f64 {
    let values = series.iter().map(|key| num(row.get(key)));
    if stacked { values.map(|v| v.max(0.0)).sum() } else { values.fold(0.0, f64::max) }
}

struct Axis {
    lo: f64,
    hi: f64,
    ticks: Vec<f64>,
}

fn axis(values: &[f64]) -> Axis {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = Some(max - min).filter(|span| *span != 0.0 && !span.is_nan());
    let step = nice_step(span.or(Some(max.abs()).filter(|max| *max != 0.0 && !max.is_nan())).unwrap_or(1.0) / 5.0);
    let lo = (min / step).floor() * step;
    let hi = (lo + step).max((max / step).ceil() * step);
    Axis { lo, hi, ticks: ticks(lo, hi, step) }
}

/// An x tick of a scatter plot, as `toLocaleString` writes it: compact from ten thousand.
fn scatter_tick(tick: f64) -> String {
    let value = js::string_to_number(&js::to_fixed(tick, 6));
    if value.abs() < 1e4 {
        return NumberFormat::decimal(0, 3).format(value);
    }
    let thousands = (value.abs().log10() / 3.0).floor().min(4.0);
    let scaled = value.abs() / 10f64.powf(thousands * 3.0);
    NumberFormat::decimal(0, if scaled < 10.0 { 1 } else { 0 }).compact().format(value)
}

fn scatter(spec: &Spec, width: f64) -> Scene {
    let Spec { rows, series, height, format, x, .. } = spec;
    let height = *height;
    let first = rows[0];
    let name = first.iter().find(|(key, value)| *key != x && matches!(value, Value::String(_))).map(|(key, _)| key);
    let ys: Vec<f64> = rows.iter().flat_map(|row| series.iter().map(|key| num(row.get(key)))).collect();
    let xs: Vec<f64> = rows.iter().map(|row| num(row.get(x))).collect();
    if ys.is_empty() {
        return Scene::empty(width, height);
    }
    let ya = axis(&ys);
    let xa = axis(&xs);
    let left = gutter(&ya.ticks, format);
    let w = (width - left - 8.0).max(10.0);
    let h = (height - TOP - BOTTOM).max(10.0);
    let px = |v: f64| left + (v - xa.lo) / (xa.hi - xa.lo) * w;
    let py = |v: f64| TOP + h - (v - ya.lo) / (ya.hi - ya.lo) * h;
    let every = ((xa.ticks.len() as f64 * 44.0 / w).ceil() as usize).max(1);

    let mut items = Vec::new();
    for tick in &ya.ticks {
        items.push(grid_line(left, left + w, py(*tick), *tick == 0.0));
        items.push(tick_label(format.write(*tick, true), left - 10.0, py(*tick) + 4.0, Anchor::End));
    }
    for tick in xa.ticks.iter().step_by(every) {
        let label = scatter_tick(*tick);
        let (x, anchor) = centred(&label, px(*tick), 11.0, width);
        items.push(tick_label(label, x, height - 6.0, anchor));
    }
    let point = |cx: f64, cy: f64, r: f64, si: usize| Item::Circle {
        cx: round(cx),
        cy: round(cy),
        r: round(r),
        paint: Paint {
            fill: Some(series_color(si)),
            fill_opacity: 0.78,
            stroke: Some(Stroke::new(Color::Surface(Layer::Base), 1.5)),
            ..Paint::default()
        },
    };
    let mut hits = Vec::new();
    for (si, key) in series.iter().enumerate() {
        for row in rows {
            let (cx, cy) = (px(num(row.get(x))), py(num(row.get(key))));
            items.push(point(cx, cy, 5.0, si));
            let title = match name {
                Some(name) => row.get(name).map_or_else(|| "undefined".to_owned(), js::to_string),
                None => key.clone(),
            };
            let x_value = NumberFormat::decimal(0, 2).format(num(row.get(x)));
            hits.push(Hit {
                region: Region::Circle { cx: round(cx), cy: round(cy), r: 5.0 },
                at: 0,
                lit: vec![point(cx, cy, 6.5, si)],
                tip: tip(
                    cx,
                    6.5,
                    cy - TIP_RISE,
                    width,
                    title,
                    vec![
                        TipRow { color: None, name: x.clone(), value: x_value },
                        TipRow {
                            color: Some(series_color(si)),
                            name: key.clone(),
                            value: format.write(num(row.get(key)), false),
                        },
                    ],
                ),
            });
        }
    }
    let count = items.len() as u32;
    for hit in &mut hits {
        hit.at = count;
    }

    Scene {
        width: round(width),
        height: round(height),
        label: Some(format!("scatter chart of {} by {}", series.join(", "), x)),
        items,
        hits,
        legend: legend(spec),
        ..Scene::default()
    }
}

/// The disc's side, and whether its key fits beside it, for a column `width` wide.
fn pie_size(width: f64) -> (f64, bool) {
    const KEY: f64 = 140.0;
    const GAP: f64 = 24.0;
    if width >= 120.0 + GAP + KEY {
        return ((width - GAP - KEY).clamp(120.0, 160.0), true);
    }
    ((width * 0.62).clamp(80.0, 180.0), false)
}

fn round_arc(from: kurbo::Point, to: kurbo::Point, radius: f64, large_arc: bool, sweep: bool) -> kurbo::SvgArc {
    kurbo::SvgArc { from, to, radii: kurbo::Vec2::new(radius, radius), x_rotation: 0.0, large_arc, sweep }
}

fn pie(spec: &Spec, width: f64) -> Scene {
    let key = spec.series.first();
    let items: Vec<(String, f64)> =
        spec.rows.iter().map(|row| (spec.label(row), key.map_or(0.0, |key| num(row.get(key))).max(0.0))).collect();
    let sum: f64 = items.iter().map(|(_, value)| value).sum();
    let total = if sum == 0.0 || sum.is_nan() { 1.0 } else { sum };
    let (size, beside) = pie_size(width);
    let r = size / 2.0;
    let inner = if spec.kind == Kind::Donut { r * 0.68 } else { 0.0 };
    let point = |radius: f64, a: f64| {
        let x = js::string_to_number(&js::to_fixed(r + radius * a.cos(), 2));
        let y = js::string_to_number(&js::to_fixed(r + radius * a.sin(), 2));
        kurbo::Point::new(x, y)
    };

    let mut shapes = Vec::new();
    let mut hits = Vec::new();
    let mut angle = -PI / 2.0;
    for (i, (label, value)) in items.iter().enumerate() {
        let sweep = value / total * PI * 2.0;
        let (a0, a1) = (angle, angle + sweep);
        angle = a1;
        let large = sweep > PI;
        let color = series_color(i);
        if sweep >= PI * 2.0 - 1e-6 {
            let mut path = PathBuilder::new(Affine::IDENTITY);
            if inner > 0.0 {
                path.ellipse(r, r, (r + inner) / 2.0, (r + inner) / 2.0);
                let stroke = Stroke::new(color, r - inner);
                shapes.extend(path.finish().map(|path| Item::Path { path, paint: Paint::stroke(stroke) }));
            } else {
                shapes.push(Item::Circle { cx: round(r), cy: round(r), r: round(r), paint: Paint::fill(color) });
            }
            continue;
        }
        let mut path = PathBuilder::new(Affine::IDENTITY);
        let (outer0, outer1) = (point(r, a0), point(r, a1));
        if inner > 0.0 {
            let (inner0, inner1) = (point(inner, a0), point(inner, a1));
            path.move_to(outer0.x, outer0.y);
            path.arc(round_arc(outer0, outer1, r, large, true));
            path.line_to(inner1.x, inner1.y);
            path.arc(round_arc(inner1, inner0, inner, large, false));
        } else {
            path.move_to(r, r);
            path.line_to(outer0.x, outer0.y);
            path.arc(round_arc(outer0, outer1, r, large, true));
        }
        path.close();
        let paint = Paint {
            fill: Some(color),
            stroke: Some(Stroke { join: Join::Round, ..Stroke::new(Color::Surface(Layer::Base), 2.0) }),
            ..Paint::default()
        };
        shapes.extend(path.finish().map(|path| Item::Path { path, paint }));
        let middle = (a0 + a1) / 2.0;
        let reach = (r + inner) / 2.0;
        hits.push(Hit {
            region: Region::Sector {
                cx: round(r),
                cy: round(r),
                inner: round(inner),
                outer: round(r),
                start: a0 as f32,
                end: a1 as f32,
            },
            at: 0,
            lit: Vec::new(),
            tip: tip(
                r + reach * middle.cos(),
                0.0,
                r + reach * middle.sin() - TIP_RISE,
                size,
                format!("{label}: {}", spec.format.write(*value, false)),
                Vec::new(),
            ),
        });
    }
    let count = shapes.len() as u32;
    for hit in &mut hits {
        hit.at = count;
    }
    if inner > 0.0 {
        let written = spec.format.write(sum, true);
        let big = label_width(&written, 18.0) * 0.8 <= inner * 1.6;
        let size = if big { 18.0 } else { 14.0 };
        shapes.push(text(
            written,
            r,
            r + 2.0,
            Anchor::Middle,
            Font::Ui { size, weight: Weight::Semibold },
            Color::token("foreground"),
        ));
        shapes.push(text(
            "Total".to_owned(),
            r,
            r + 18.0,
            Anchor::Middle,
            Font::Caption,
            Color::token("muted-foreground"),
        ));
    }
    let entries = items
        .iter()
        .enumerate()
        .map(|(i, (label, value))| LegendEntry {
            color: series_color(i),
            label: label.clone(),
            share: Some(format!("{}%", js::number_to_string(js::round(value / total * 1000.0) / 10.0))),
        })
        .collect();

    Scene {
        width: round(size),
        height: round(size),
        label: Some(format!("{} chart of {} by {}", spec.kind.name(), key.map_or("values", String::as_str), spec.x)),
        items: shapes,
        hits,
        legend: Some(Legend { beside, entries }),
        ..Scene::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_nice() {
        let steps: Vec<f64> =
            [0.0, 0.7, 1.0, 1.3, 2.2, 3.0, 7.0, 12.0, 240.0, 0.03].into_iter().map(nice_step).collect();
        assert_eq!(steps, [1.0, 1.0, 1.0, 2.0, 2.5, 5.0, 10.0, 20.0, 250.0, 0.05]);
    }

    #[test]
    fn writes_values_compact_on_the_axis_and_in_full_in_tooltips() {
        let number = Format::new(None, None);
        assert_eq!(number.write(1500.0, true), "1.5K");
        assert_eq!(number.write(1500.0, false), "1,500");
        assert_eq!(number.write(1_240_000.0, false), "1.24M");
        let euro = Format::new(Some("currency"), Some("eur"));
        assert_eq!(euro.write(2_000_000_000.0, true), "€2B");
        assert_eq!(euro.write(12.5, false), "€12.5");
        let bad = Format::new(Some("currency"), Some("euro"));
        assert_eq!(bad.write(3.0, false), "$3");
        let percent = Format::new(Some("percent"), None);
        assert_eq!(percent.write(45.678, true), "45.7%");
        assert_eq!(percent.write(45.0, false), "45%");
    }

    #[test]
    fn writes_scatter_ticks_as_to_locale_string_does() {
        assert_eq!(scatter_tick(2500.0), "2,500");
        assert_eq!(scatter_tick(0.1 + 0.2), "0.3");
        assert_eq!(scatter_tick(15000.0), "15K");
        assert_eq!(scatter_tick(1_500_000.0), "1.5M");
    }

    #[test]
    fn a_monotone_curve_keeps_peaks_where_the_data_has_them() {
        let points = [(0.0, 10.0), (10.0, 0.0), (20.0, 10.0), (30.0, 10.0)];
        let t = tangents(&points);
        assert_eq!(t[1], 0.0);
        assert_eq!(t[2], 0.0);
    }
}
