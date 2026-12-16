//! Stat and Progress, which Motile's library adds: each is written out as the components it is
//! made of, so that every client draws it without a view of its own.

use motile_openui::{Element, Map, Value, js};

fn element(component: &str, props: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let props: Map = props.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
    Value::from(Element::new(component, props))
}

fn col(children: Vec<Value>, gap: f64) -> Element {
    let props = [("children".to_owned(), Value::Array(children)), ("gap".to_owned(), Value::from(gap))];
    Element::new("Col", Map::from_iter(props))
}

fn text(value: &str) -> Value {
    Value::from(value)
}

fn string(element: &Element, name: &str) -> Option<String> {
    element.prop(name).filter(|value| !matches!(value, Value::Null)).map(js::to_string).filter(|text| !text.is_empty())
}

/// Which way a change went: up, down or nowhere.
fn direction(delta: &Value) -> f64 {
    match delta {
        Value::Number(number) if js::round(number.abs() * 10.0) == 0.0 => 0.0,
        Value::Number(number) => number.signum(),
        value => match js::to_string(value).trim_start().chars().next() {
            Some('+') => 1.0,
            Some('-' | '−') => -1.0,
            _ => 0.0,
        },
    }
}

fn written_delta(delta: &Value) -> String {
    let Value::Number(number) = delta else { return js::to_string(delta) };
    let rounded = js::round(number.abs() * 10.0) / 10.0;
    let sign = match direction(delta) {
        way if way > 0.0 => "+",
        way if way < 0.0 => "−",
        _ => "",
    };
    format!("{sign}{}%", js::number_to_string(rounded))
}

/// `Stat(label, value, delta?, note?, trend?, better?)`: a label, a big value, the change in
/// green or red with an arrow, and a sparkline of the trend.
pub fn stat(stat: &Element) -> Element {
    let label = string(stat, "label").unwrap_or_default();
    let value = string(stat, "value").unwrap_or_else(|| "–".to_owned());
    let mut head = vec![
        element("Caption", [("text", text(&label))]),
        element("Title", [("text", text(&value)), ("size", text("2xl"))]),
    ];
    let delta = stat.prop("delta").filter(|delta| !matches!(delta, Value::Null) && !js::to_string(delta).is_empty());
    let note = string(stat, "note");
    if delta.is_some() || note.is_some() {
        let mut line = Vec::new();
        if let Some(delta) = delta {
            let way = direction(delta);
            let better = if string(stat, "better").as_deref() == Some("down") { -1.0 } else { 1.0 };
            let color = match way * better {
                w if w > 0.0 => "success",
                w if w < 0.0 => "danger",
                _ => "muted",
            };
            let arrow = match way {
                w if w > 0.0 => "arrow-up-right",
                w if w < 0.0 => "arrow-down-right",
                _ => "arrow-right",
            };
            let words = Value::Array(vec![
                element("Icon", [("name", text(arrow)), ("size", text("sm")), ("color", text(color))]),
                text(&format!(" {}", written_delta(delta))),
            ]);
            line.push(element(
                "Text",
                [
                    ("text", words),
                    ("size", text("sm")),
                    ("color", text(color)),
                    ("weight", text("medium")),
                    ("tabularNums", Value::Bool(true)),
                ],
            ));
        }
        if let Some(note) = note {
            line.push(element("Caption", [("text", text(&note))]));
        }
        head.push(element(
            "Row",
            [
                ("children", Value::Array(line)),
                ("gap", Value::from(2.0)),
                ("align", text("center")),
                ("wrap", Value::Bool(true)),
            ],
        ));
    }
    let head = element("Col", [("children", Value::Array(head)), ("gap", Value::from(1.0))]);
    let trend = stat.prop("trend").and_then(Value::as_array).filter(|points| points.len() > 1);
    let Some(points) = trend else {
        return col(vec![head], 0.0);
    };
    let key = if label.is_empty() { "value" } else { label.as_str() };
    let data = points
        .iter()
        .enumerate()
        .map(|(i, point)| {
            Value::Object(Map::from_iter([("i".to_owned(), Value::from(i as f64)), (key.to_owned(), point.clone())]))
        })
        .collect();
    let spark = element(
        "Chart",
        [
            ("type", text("sparkline")),
            ("data", Value::Array(data)),
            ("x", text("i")),
            ("series", Value::Array(vec![text(key)])),
            ("quiet", Value::Bool(true)),
        ],
    );
    col(vec![head, spark], 3.0)
}

/// `Progress(value, max?, label?, detail?, color?)`: a thin bar filled to value of max, under its
/// label and how far it is.
pub fn progress(progress: &Element) -> Element {
    let value = progress.prop("value").map_or(0.0, js::to_number);
    let max = progress.prop("max").map(js::to_number).filter(|max| *max > 0.0).unwrap_or(100.0);
    let mut meter = Map::from_iter([
        ("type".to_owned(), text("meter")),
        ("value".to_owned(), Value::from(value)),
        ("max".to_owned(), Value::from(max)),
    ]);
    if let Some(color) = progress.prop("color").filter(|color| !matches!(color, Value::Null)) {
        meter.insert("color".to_owned(), color.clone());
    }
    let label = string(progress, "label");
    if let Some(label) = &label {
        meter.insert("label".to_owned(), text(label));
    }
    let bar = Value::from(Element::new("Chart", meter));
    let detail = string(progress, "detail").or_else(|| {
        let share = if value.is_finite() { (value / max * 100.0).clamp(0.0, 100.0) } else { 0.0 };
        label.as_ref().map(|_| format!("{}%", js::number_to_string(js::round(share))))
    });
    let Some(label) = label.or_else(|| detail.clone().map(|_| String::new())) else {
        return col(vec![bar], 0.0);
    };
    let mut line = vec![element("Text", [("text", text(&label)), ("size", text("sm"))]), element("Spacer", [])];
    if let Some(detail) = detail {
        line.push(element(
            "Text",
            [
                ("text", text(&detail)),
                ("size", text("sm")),
                ("color", text("muted")),
                ("tabularNums", Value::Bool(true)),
            ],
        ));
    }
    let line = element("Row", [("children", Value::Array(line)), ("gap", Value::from(2.0))]);
    col(vec![line, bar], 2.0)
}
