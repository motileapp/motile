//! A reply on one line, for where it can't be drawn, as a bot's row or a notification: its words
//! and its programs' in the order they are read, each label with its value.

use std::collections::HashMap;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::ast::{Expr, Kind};
use crate::element::Element;
use crate::eval::{Evaluator, Inputs, idle_mutation};
use crate::fences::{holds_program, is_patch};
use crate::js;
use crate::library::{Env, Library};
use crate::node::{Dep, ElementNode, Node};
use crate::parser::parse;
use crate::program::Program;
use crate::value::Value;

const NAMES: usize = 4;
const LABEL_CHARS: usize = 40;

/// The reply's words, or what it shows when it has none. Empty for an empty reply.
pub fn summary(library: &Library, env: &dyn Env, reply: &str) -> String {
    let mut reader = Reader { library, env, said: Vec::new(), shown: Vec::new(), kind: None };
    reader.markdown(reply, true);
    reader.line()
}

/// What a reply without words is said to be.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sent {
    Code,
    Image,
    Card,
    Chart,
}

struct Reader<'a> {
    library: &'a Library,
    env: &'a dyn Env,
    said: Vec<String>,
    /// The names of what has no words of its own, as pictures and buttons, read when nothing else is.
    shown: Vec<String>,
    kind: Option<Sent>,
}

impl Reader<'_> {
    fn line(mut self) -> String {
        let introduces = self.said.last().is_none_or(|last| last.ends_with(':'));
        if introduces {
            self.said.extend(names(std::mem::take(&mut self.shown)));
        }
        if !self.said.is_empty() {
            return joined(&self.said);
        }
        match self.kind {
            Some(Sent::Code) => "Sent code".to_owned(),
            Some(Sent::Image) => "Sent an image".to_owned(),
            Some(Sent::Card) => "Sent a card".to_owned(),
            Some(Sent::Chart) => "Sent a chart".to_owned(),
            None => String::new(),
        }
    }

    fn say(&mut self, text: &str) {
        let text = one_line(text);
        if !text.is_empty() {
            self.said.push(text);
        }
    }

    fn show(&mut self, name: &str) {
        let name = one_line(name);
        if !name.is_empty() && !self.shown.contains(&name) {
            self.shown.push(name);
        }
    }

    fn sent(&mut self, kind: Sent) {
        self.kind = self.kind.max(Some(kind));
    }

    /// `programs` when its fences may hold some: a reply's, not a component's Markdown.
    fn markdown(&mut self, text: &str, programs: bool) {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut line = String::new();
        let mut alt: Option<String> = None;
        let mut code: Option<(bool, String)> = None;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut depth = 0usize;
        for event in Parser::new_ext(text, options) {
            match &event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    let program = matches!(&kind, CodeBlockKind::Fenced(info) if holds_program(info));
                    code = Some((programs && program && depth == 1, String::new()));
                }
                Event::End(TagEnd::CodeBlock) => match code.take() {
                    Some((true, program)) => self.program(&program),
                    _ => self.sent(Sent::Code),
                },
                Event::Start(Tag::Image { .. }) => alt = Some(String::new()),
                Event::End(TagEnd::Image) => {
                    self.sent(Sent::Image);
                    self.show(&alt.take().unwrap_or_default());
                }
                Event::Start(Tag::Table(_)) => rows.clear(),
                Event::Start(Tag::TableRow) => rows.push(Vec::new()),
                Event::End(TagEnd::TableCell) => {
                    let cell = std::mem::take(&mut line);
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Event::End(TagEnd::Table) => self.table(&rows),
                Event::Text(text) | Event::Code(text) => match (&mut code, &mut alt) {
                    (Some((_, code)), _) => code.push_str(&text),
                    (_, Some(alt)) => alt.push_str(&text),
                    _ => line.push_str(&text),
                },
                Event::SoftBreak => line.push(' '),
                Event::InlineHtml(tag) if tag.starts_with("<br") => line.push(' '),
                Event::HardBreak
                | Event::Start(Tag::List(_))
                | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => {
                    self.say(&std::mem::take(&mut line));
                }
                _ => {}
            }
        }
    }

    /// Two columns are read as labels and their values, more as the names of the rows.
    fn table(&mut self, rows: &[Vec<String>]) {
        if rows.iter().all(|row| row.len() == 2) {
            for row in rows {
                self.say(&labelled(&row[0], &row[1]));
            }
            return;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
        let cell = |row: &Vec<String>, column: usize| row.get(column).cloned().unwrap_or_default();
        let named = |column: &usize| rows.iter().any(|row| cell(row, *column).chars().any(char::is_alphabetic));
        let column = (0..columns).find(named).unwrap_or_default();
        self.said.extend(names(rows.iter().map(|row| one_line(&cell(row, column))).collect()));
    }

    fn program(&mut self, text: &str) {
        self.sent(Sent::Card);
        let text = if is_patch(text) { patch_alone(text) } else { text.to_owned() };
        let program = Program::parse(self.library, &text);
        let Some(root) = &program.root else { return };
        let mut inputs = Declared::default();
        for (name, node) in &program.state {
            let value = Evaluator::new(self.library, self.env, &inputs).eval(node, None);
            inputs.state.insert(name.clone(), value);
        }
        let root = Evaluator::new(self.library, self.env, &inputs).eval(&known(root), None);
        self.value(&root);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Element(element) => self.element(element),
            Value::Array(items) => self.group(items, false),
            Value::String(_) | Value::Number(_) => self.say(&js::to_string(value)),
            _ => {}
        }
    }

    fn element(&mut self, element: &Element) {
        let text = |name: &str| words(element.prop(name));
        match element.component.as_str() {
            "Title" | "Caption" | "Label" | "Badge" | "Link" | "Text" => {
                let said = leaf(element).filter(|said| said.chars().any(char::is_alphanumeric));
                self.say(&said.unwrap_or_default());
            }
            "Quote" | "Markdown" => self.markdown(&text("text"), false),
            "Checkbox" => self.say(&text("label")),
            "YouTube" => self.say(&text("title")),
            "HtmlView" => self.show(&text("title")),
            "Stat" => self.say(&labelled(&text("label"), &text("value"))),
            "Progress" => self.say(&labelled(&text("label"), &progress(element))),
            "ListItem" => {
                let marker = text("marker");
                let marker = if marker.chars().any(char::is_alphanumeric) { marker + " " } else { String::new() };
                self.say(&labelled(&(marker + &text("title")), &text("description")));
                self.children(element, "children");
            }
            "Row" => self.group(items(element, "children"), true),
            "List" => self.children(element, "items"),
            "Popover" => self.children(element, "trigger"),
            "Flashcard" => self.children(element, "front"),
            "Table" => {
                let rows = items(element, "rows").iter().filter_map(Value::as_array);
                let rows: Vec<Vec<String>> =
                    rows.map(|row| row.iter().map(|cell| words(Some(cell))).collect()).collect();
                self.table(&rows);
            }
            "Map" => self.said.extend(names(texts(items(element, "markers"), "label"))),
            "Diagram" => self.said.extend(names(texts(items(element, "nodes"), "label"))),
            "Chart" => self.sent(Sent::Chart),
            "Image" => self.show(&text("alt")),
            "SearchImage" => self.show(&text("query")),
            "Button" | "IconButton" | "Input" | "TextArea" | "Select" | "RadioGroup" | "Slider" | "DatePicker"
            | "Timer" => self.show(&text("label")),
            "Code" | "Math" | "Svg" => {}
            _ => self.children(element, "children"),
        }
    }

    fn children(&mut self, element: &Element, prop: &str) {
        match element.prop(prop) {
            Some(Value::Array(items)) => self.group(items, false),
            Some(value) => self.value(value),
            None => {}
        }
    }

    /// Children side by side or one over the other, a label read with the value it is set against.
    fn group(&mut self, children: &[Value], row: bool) {
        let mut flat = Vec::new();
        flatten(children, &mut flat);
        flat.retain(|child| !matches!(component(child), "Icon" | "Divider"));
        let mut at = 0;
        while at < flat.len() {
            let apart = row && flat.get(at + 1).is_some_and(|next| component(next) == "Spacer");
            let next = flat.get(at + 1 + usize::from(apart)).copied();
            let after_title = at > 0 && component(flat[at - 1]) == "Title";
            let pair = next.and_then(|next| pair(flat[at], next, apart, row, after_title));
            match pair {
                Some(pair) => {
                    self.say(&pair);
                    at += 2 + usize::from(apart);
                }
                None => {
                    self.value(flat[at]);
                    at += 1;
                }
            }
        }
    }
}

/// A label and its value as one, when that is what the two are: apart in a row, or a caption over a
/// title that isn't the caption of the title before it.
fn pair(first: &Value, second: &Value, apart: bool, row: bool, after_title: bool) -> Option<String> {
    let label = leaf(first.as_element()?)?;
    let value = leaf(second.as_element()?)?;
    let captions = matches!(component(first), "Caption" | "Label") && !after_title;
    let values = component(second) == "Title" || (row && component(second) == "Text");
    let pairs = apart || (captions && values);
    (pairs && !value.is_empty() && label.chars().count() <= LABEL_CHARS).then(|| labelled(&label, &value))
}

/// What a component that is only text says.
fn leaf(element: &Element) -> Option<String> {
    match element.component.as_str() {
        "Title" | "Caption" | "Label" | "Badge" | "Link" => Some(one_line(&words(element.prop("text")))),
        "Text" => Some(one_line(&plain(&words(element.prop("text"))))),
        _ => None,
    }
}

/// A value's text run together, as a table's cell and a Text's list of inline components are drawn.
fn words(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(items)) => items.iter().map(|item| words(Some(item))).collect(),
        Some(Value::Element(element)) => match element.component.as_str() {
            "Row" | "Col" | "Box" => {
                let parts = items(element, "children").iter().map(|child| words(Some(child)));
                parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
            }
            "Popover" => words(element.prop("trigger")),
            _ => leaf(element).unwrap_or_default(),
        },
        Some(value @ (Value::String(_) | Value::Number(_))) => js::to_string(value),
        _ => String::new(),
    }
}

/// Inline Markdown without its marks.
fn plain(text: &str) -> String {
    let parts = Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).filter_map(|event| match event {
        Event::Text(text) | Event::Code(text) => Some(text.to_string()),
        Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph) => Some(" ".to_owned()),
        _ => None,
    });
    let found: String = parts.collect();
    let kept = if text.starts_with(char::is_whitespace) { " " } else { "" };
    format!("{kept}{found}")
}

fn progress(element: &Element) -> String {
    let detail = words(element.prop("detail"));
    if !detail.is_empty() {
        return detail;
    }
    let Some(value) = element.prop("value").and_then(Value::as_number) else { return String::new() };
    let max = element.prop("max").and_then(Value::as_number).filter(|max| *max > 0.0).unwrap_or(100.0);
    format!("{}%", (value / max * 100.0).clamp(0.0, 100.0).round())
}

fn labelled(label: &str, value: &str) -> String {
    let (label, value) = (label.trim(), value.trim());
    match () {
        _ if value.is_empty() => label.to_owned(),
        _ if label.is_empty() => value.to_owned(),
        _ if ends(label) => format!("{label} {value}"),
        _ => format!("{label}: {value}"),
    }
}

fn names(names: Vec<String>) -> Option<String> {
    let names: Vec<String> = names.into_iter().filter(|name| !name.is_empty()).collect();
    match names.len() {
        0 => None,
        count if count > NAMES + 1 => Some(format!("{} and {} more", names[..NAMES].join(", "), count - NAMES)),
        _ => Some(names.join(", ")),
    }
}

fn joined(parts: &[String]) -> String {
    let mut line = String::new();
    for part in parts {
        if !line.is_empty() {
            line.push_str(if ends(&line) { " " } else { " · " });
        }
        line.push_str(part);
    }
    line
}

/// Whether what follows needs no mark before it.
fn ends(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', ')'])
        .ends_with(['.', '!', '?', ':', ';', ',', '…', '。', '！', '？', '：'])
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn component(value: &Value) -> &str {
    value.as_element().map(|element| element.component.as_str()).unwrap_or_default()
}

fn items<'e>(element: &'e Element, prop: &str) -> &'e [Value] {
    element.prop(prop).and_then(Value::as_array).unwrap_or_default()
}

/// The text each of these has under `name`, components and plain objects alike.
fn texts(values: &[Value], name: &str) -> Vec<String> {
    let mut flat = Vec::new();
    flatten(values, &mut flat);
    let text = |value: &&Value| match value {
        Value::Element(element) => words(element.prop(name)),
        Value::Object(object) => words(object.get(name)),
        _ => String::new(),
    };
    flat.iter().map(text).collect()
}

fn flatten<'v>(values: &'v [Value], flat: &mut Vec<&'v Value>) {
    for value in values {
        match value {
            Value::Array(items) => flatten(items, flat),
            Value::Null => {}
            value => flat.push(value),
        }
    }
}

/// A patch as a program of its own, which shows only what it changes.
fn patch_alone(text: &str) -> String {
    let parsed = parse(text);
    let used: Vec<String> = parsed.statements.values().flat_map(|statement| statement.expr.refs()).collect();
    let tops = parsed.statements.values().filter(|statement| {
        let builds = matches!(&statement.expr, Expr::Call { at: false, .. });
        statement.kind == Kind::Value && builds && !used.contains(&statement.name)
    });
    let tops: Vec<&str> = tops.map(|statement| statement.name.as_str()).collect();
    format!("{text}\nroot = Col([{}])", tops.join(", "))
}

/// The variables as the program declares them, before anything is pressed or fetched.
#[derive(Default)]
struct Declared {
    state: HashMap<String, Value>,
}

impl Inputs for Declared {
    fn state(&self, name: &str) -> Value {
        self.state.get(name).cloned().unwrap_or_default()
    }

    fn query(&self, _statement: &str) -> Value {
        Value::Null
    }

    fn mutation(&self, _statement: &str) -> Value {
        idle_mutation()
    }

    fn version(&self, _dep: &Dep) -> u64 {
        0
    }
}

/// The program without what waits for a query, which would read as a total of nothing.
fn known(node: &Node) -> Node {
    if !fetches(node) {
        return node.clone();
    }
    match node {
        Node::Element(element) => {
            let props = element.props.iter().map(|(name, prop)| (name.clone(), known(prop))).collect();
            Node::Element(ElementNode::new(element.component.clone(), props, element.partial).into())
        }
        Node::Array(items) => Node::Array(items.iter().map(known).collect()),
        Node::Each(array, variable, template) if !fetches(array) => {
            Node::Each(array.clone(), variable.clone(), known(template).into())
        }
        Node::Ternary(condition, then, otherwise) if !fetches(condition) => {
            Node::Ternary(condition.clone(), known(then).into(), known(otherwise).into())
        }
        _ => Node::null(),
    }
}

fn fetches(node: &Node) -> bool {
    let mut deps = Vec::new();
    node.collect_deps(&mut deps);
    deps.iter().any(|dep| matches!(dep, Dep::Query(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::FixedEnv;
    use crate::motile;

    fn of(reply: &str) -> String {
        summary(&motile::library(), &FixedEnv::default(), reply)
    }

    fn card(program: &str) -> String {
        of(&format!("```openui-lang\n{program}\n```"))
    }

    #[test]
    fn a_card_reads_from_the_top_with_its_labels_on_their_values() {
        let redeemed = r#"root = Col([card])
card = Card([Row([Icon("circle-check", "md", "success"), Title("Redeemed", "md", "success")], 2), Row([Col([Caption("Exclusive points"), Title("1,000", "xl")], 1), Icon("arrow-right", "md", "muted"), Col([Caption("Cash"), Title("$66.00", "xl", "success")], 1)], 4), Caption("$0.066 / point")])"#;
        assert_eq!(card(redeemed), "Redeemed · Exclusive points: 1,000 · Cash: $66.00 · $0.066 / point");
        let rows = r#"root = Card([Row([Title("Suitcase"), Spacer(), Text("3/6 packed")]), Row([Caption("Bed"), Text("65 °C")])])"#;
        assert_eq!(card(rows), "Suitcase: 3/6 packed · Bed: 65 °C");
        let captioned = r#"root = Col([Title("Sales"), Caption("Last week"), Title("By day"), Stat("Orders", 12), Progress(3, 4, "Goal")])"#;
        assert_eq!(card(captioned), "Sales · Last week · By day · Orders: 12 · Goal: 75%");
    }

    #[test]
    fn prose_and_its_card_read_as_one() {
        let reply = "Here **it** is:\n\n```openui-lang\nroot = Card([Title(\"Tea\"), Text(\"Steep *3 minutes*.\")])\n```\n\nEnjoy it";
        assert_eq!(of(reply), "Here it is: Tea · Steep 3 minutes. Enjoy it");
    }

    #[test]
    fn markdown_reads_without_its_marks_and_code() {
        let reply =
            "## Done\n\nI [merged](https://a.b) `main`:\n\n- One\n  - Two\n- [x] Three\n\n```sh\nls\n```\n> Quoted";
        assert_eq!(of(reply), "Done · I merged main: One · Two · Three · Quoted");
        assert_eq!(of("👍"), "👍");
        assert_eq!(of(" \n"), "");
    }

    #[test]
    fn a_table_reads_as_pairs_or_as_its_rows_names() {
        assert_eq!(of("| Printer | Is |\n|-|-|\n| H2D | Printing |\n| A1 | Idle |"), "H2D: Printing · A1: Idle");
        let ranked = "|#|Bank|Rate|\n|-|-|-|\n|1|A|4|\n|2|B|3|\n|3|C|3|\n|4|D|2|\n|5|E|2|\n|6|F|1|";
        assert_eq!(of(&format!("The best:\n\n{ranked}")), "The best: A, B, C, D and 2 more");
        assert_eq!(card(r#"root = Table(["Bank", "Rate", "Fee"], [["A", 4, Badge("No")], ["B", 3, 1]])"#), "A, B");
    }

    #[test]
    fn what_has_no_words_reads_as_its_names_or_its_kind() {
        assert_eq!(of("![The front](/a.png)"), "The front");
        assert_eq!(of("The render:\n\n![The front](/a.png)"), "The render: The front");
        assert_eq!(of("![](/a.png)"), "Sent an image");
        assert_eq!(of("```rust\nfn main() {}\n```"), "Sent code");
        assert_eq!(card(r#"root = Col([SearchImage("Belém Tower"), Button("Go")])"#), "Belém Tower, Go");
        assert_eq!(card(r#"root = Chart("bar", [{day: "Mon", sold: 3}])"#), "Sent a chart");
        assert_eq!(card(r#"root = Card([Icon("star")])"#), "Sent a card");
        assert_eq!(card("root = Nope("), "Sent a card");
    }

    #[test]
    fn a_program_reads_as_it_first_shows() {
        let picks = r#"$tip = 20
root = Card([Title("Bill"), Caption("Total"), Title(@Format(100 + $tip, "currency")), $tip > 50 ? Text("Generous") : null, Row(@Each(["You", "Alex"], "p", Badge(p)))])"#;
        assert_eq!(card(picks), "Bill · Total · $120.00 · You · Alex");
    }

    #[test]
    fn what_waits_for_a_query_is_left_out() {
        let spent = r#"root = Card([Title("This week"), Title(@Format(@Sum(usage.cost), "currency")), @Count(usage) == 0 ? Text("Nothing spent") : null, Row(@Each(usage, "u", Badge(u.day)))])
usage = Query("usage", {days: 7}, [])"#;
        assert_eq!(card(spent), "This week");
    }

    #[test]
    fn a_patch_reads_as_what_it_changes() {
        assert_eq!(card("total = Row([Caption(\"Cash\"), label])\nlabel = Title(\"$200\")"), "Cash: $200");
    }
}
