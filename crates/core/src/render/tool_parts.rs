//! What an opened tool call shows, as parts a client only draws: a command, what it printed, a file,
//! arguments.

use motile_protocol::terminal::DIM;
use motile_protocol::wire::{ToolCall, ToolStatus};
use serde::Serialize;
use serde_json::Value;

use super::ansi;
use super::highlight::{self, Colour, Spans};
use super::markdown::utf16_len;
use super::rows::language_of;

const MAX_CHARS: usize = 20_000;
/// JSON shorter than this stands on one line.
const MAX_INLINE_JSON: usize = 80;
const EARLIER: &str = "Earlier output not shown";

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// On a strip of its own, after a `$`. A long one is clamped until the user opens it.
    Command,
    /// Its lines don't wrap. It scrolls in a box of its own when it is long, as an output does.
    Code,
    /// What the call gave back. While the call runs the box stays at its end.
    Output,
    Diff,
    Text,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ToolPart {
    pub kind: PartKind,
    pub text: String,
    /// What the text is highlighted as. Empty for text the client needn't ask the colours of.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// `None` until the text has been highlighted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spans: Option<Spans>,
    /// The colours an output was printed in, as `ansi::Printed` has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<u32>,
    /// The number of each line of a file, all as wide, a line each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gutter: Option<String>,
    /// What a command that failed ended with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Whether an output says what went wrong.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

impl ToolPart {
    fn new(kind: PartKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            language: String::new(),
            spans: None,
            styles: Vec::new(),
            gutter: None,
            exit_code: None,
            failed: false,
        }
    }

    fn highlighted(kind: PartKind, language: &str, text: String) -> Self {
        let spans = highlight::cached(language, &text);
        Self { language: language.to_string(), spans, ..Self::new(kind, text) }
    }

    /// Whether its colours are still to be worked out.
    pub fn is_uncoloured(&self) -> bool {
        self.spans.is_none() && !self.language.is_empty()
    }

    pub fn command(language: &str, command: &str) -> Option<Self> {
        let command = command.trim_matches('\n').trim_end();
        (!command.is_empty()).then(|| Self::highlighted(PartKind::Command, language, start_of(command)))
    }

    pub fn code(language: &str, code: &str) -> Option<Self> {
        (!code.trim().is_empty()).then(|| Self::highlighted(PartKind::Code, language, start_of(code.trim_end())))
    }

    pub fn text(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| Self::new(PartKind::Text, start_of(text)))
    }

    pub fn diff(diff: &str) -> Option<Self> {
        (!diff.is_empty()).then(|| Self::new(PartKind::Diff, start_of(diff)))
    }

    /// The arguments a line each, their names muted, or the JSON of anything else.
    pub fn arguments(input: &Value) -> Option<Self> {
        let mut text = String::new();
        let mut spans = Vec::new();
        match input {
            Value::Null => return None,
            Value::Object(arguments) => {
                for (name, value) in arguments {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    spans.extend([utf16_len(&text), utf16_len(name), Colour::Comment as u32]);
                    text.push_str(name);
                    text.push(' ');
                    let json = match value {
                        Value::String(value) => {
                            text.push_str(value);
                            continue;
                        }
                        value => json(value),
                    };
                    spans.extend(json_spans(&json, utf16_len(&text)));
                    text.push_str(&json);
                }
            }
            value => {
                text = json(value);
                spans = json_spans(&text, 0);
            }
        }
        if text.is_empty() {
            return None;
        }
        let shown = start_of(&text);
        if shown.len() != text.len() {
            let length = utf16_len(&shown);
            spans = spans.chunks(3).filter(|span| span[0] + span[1] <= length).flatten().copied().collect();
        }
        Some(Self { spans: Some(Spans::new(spans)), ..Self::new(PartKind::Text, shown) })
    }

    fn output(text: &str, failed: bool) -> Option<Self> {
        let text = text.trim_matches(['\n', '\r']);
        if text.trim().is_empty() {
            return None;
        }
        Some(Self { failed, ..Self::new(PartKind::Output, start_of(&ansi::read(text).text)) })
    }

    /// What a command printed: its end, which says how it went.
    fn printed(text: &str, failed: bool) -> Option<Self> {
        let text = text.trim_matches(['\n', '\r']);
        if text.trim().is_empty() {
            return None;
        }
        let end = end_of(text);
        let printed = ansi::read(end);
        let (mut text_shown, mut styles) = (printed.text, printed.styles);
        if end.len() < text.len() {
            let before = utf16_len(EARLIER);
            styles.chunks_mut(5).for_each(|run| run[0] += before + 1);
            styles.splice(0..0, [0, before, 0, 0, u32::from(DIM)]);
            text_shown = format!("{EARLIER}\n{text_shown}");
        }
        Some(Self { styles, failed, ..Self::new(PartKind::Output, text_shown) })
    }

    /// A file an agent read, whose lines came numbered.
    fn file(path: &str, output: &str) -> Option<Self> {
        let numbered = Numbered::read(output)?;
        let code = start_of(&numbered.code);
        let kept = code.lines().count().min(numbered.lines);
        let width = (numbered.first + kept).saturating_sub(1).to_string().len();
        let mut gutter: Vec<String> =
            (numbered.first..numbered.first + kept).map(|line| format!("{line:>width$}")).collect();
        // The line that says the rest was cut has no number.
        gutter.resize(code.split('\n').count(), String::new());
        if code.len() != numbered.code.len() {
            gutter.last_mut().into_iter().for_each(String::clear);
        }
        let part = Self::highlighted(PartKind::Code, &language_of(path), code);
        Some(Self { gutter: Some(gutter.join("\n")), ..part })
    }
}

/// What came back of a call that isn't a command: a file with its lines numbered, JSON, or text.
pub fn result(call: &ToolCall, path: &str) -> Option<ToolPart> {
    let output = call.output.as_deref()?;
    if call.status == ToolStatus::Failed {
        return ToolPart::output(output, true);
    }
    let file = (call.name == "Read").then(|| ToolPart::file(path, output)).flatten();
    file.or_else(|| ToolPart::code("json", &whole_json(output)?)).or_else(|| ToolPart::output(output, false))
}

/// A command with what it ended with, and what it printed.
pub fn command(call: &ToolCall, language: &str, command: &str) -> Vec<ToolPart> {
    let failed = call.status == ToolStatus::Failed;
    let output = call.output.as_deref().unwrap_or_default();
    let said = exit_code_said(output).filter(|_| failed);
    let exit_code = call.exit_code.or(said.map(|(code, _)| code)).filter(|&code| code != 0);
    let output = said.map_or(output, |(_, rest)| rest);
    let ran = ToolPart::command(language, command).map(|part| ToolPart { exit_code, ..part });
    let ended = call.status != ToolStatus::Running && !call.cut;
    let nothing = || (ended && ran.is_some()).then(|| ToolPart::new(PartKind::Output, "No output"));
    let printed = ToolPart::printed(output, failed && exit_code.is_none()).or_else(nothing);
    ran.into_iter().chain(printed).collect()
}

/// The exit code Claude Code puts before what a command that failed printed.
fn exit_code_said(output: &str) -> Option<(i32, &str)> {
    let said = output.strip_prefix("Exit code ")?;
    let (code, rest) = said.split_once('\n').unwrap_or((said, ""));
    Some((code.trim().parse().ok()?, rest))
}

fn start_of(text: &str) -> String {
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}\n… the rest was cut", &text[..end]),
        None => text.to_string(),
    }
}

/// The last lines of the text, or the end of its last one when that is longer still.
fn end_of(text: &str) -> &str {
    let Some((start, _)) = text.char_indices().rev().nth(MAX_CHARS - 1).filter(|(start, _)| *start > 0) else {
        return text;
    };
    let end = &text[start..];
    end.split_once('\n').map_or(end, |(_, lines)| lines)
}

struct Numbered {
    first: usize,
    lines: usize,
    code: String,
}

impl Numbered {
    /// Reads `12⇥code`, `12→code`, `12| code` and `12: code` lines, which count up. What agents put
    /// around them in tags isn't the file's.
    fn read(output: &str) -> Option<Self> {
        let mut lines = output.lines().skip_while(|line| line.starts_with('<') || line.trim().is_empty());
        let (first, code) = numbered_line(lines.next()?)?;
        let mut found = Self { first, lines: 1, code: code.to_string() };
        for line in lines {
            match numbered_line(line) {
                Some((number, code)) if number == first + found.lines => {
                    found.lines += 1;
                    found.code.push('\n');
                    found.code.push_str(code);
                }
                _ if line.trim().is_empty() || line.starts_with(['<', '(']) => break,
                _ => return None,
            }
        }
        Some(found)
    }
}

fn numbered_line(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_start_matches(' ');
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = line.split_at(digits);
    let code = rest.strip_prefix(['\t', '→']).or_else(|| {
        let rest = rest.strip_prefix(['|', ':'])?;
        Some(rest.strip_prefix(' ').unwrap_or(rest))
    })?;
    Some((number.parse().ok()?, code))
}

/// The text laid out, when all of it is a JSON object or list.
fn whole_json(text: &str) -> Option<String> {
    let text = text.trim();
    if !text.starts_with(['{', '[']) {
        return None;
    }
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    Some(laid_out(text))
}

/// Valid JSON over lines of its own, its names in the order they came in.
fn laid_out(json: &str) -> String {
    let mut text = String::with_capacity(json.len() * 2);
    let mut depth = 0;
    let mut rest = json;
    while let Some(first) = rest.chars().next() {
        let length = if first == '"' { string_length(rest) } else { first.len_utf8() };
        let (token, after) = rest.split_at(length);
        rest = after;
        match first {
            '{' | '[' => {
                text.push(first);
                if !rest.trim_start().starts_with(['}', ']']) {
                    depth += 1;
                    start_line(&mut text, depth);
                }
            }
            '}' | ']' => {
                if !text.ends_with(['{', '[']) {
                    depth -= 1;
                    start_line(&mut text, depth);
                }
                text.push(first);
            }
            ',' => {
                text.push(first);
                start_line(&mut text, depth);
            }
            ':' => text.push_str(": "),
            first if first.is_whitespace() => {}
            _ => text.push_str(token),
        }
    }
    text
}

fn start_line(text: &mut String, depth: usize) {
    text.push('\n');
    text.extend(std::iter::repeat_n("  ", depth));
}

fn json(value: &Value) -> String {
    let inline = value.to_string();
    if inline.chars().count() <= MAX_INLINE_JSON {
        return inline;
    }
    serde_json::to_string_pretty(value).unwrap_or(inline)
}

/// The colours of JSON that serde wrote, `start` units into the text it stands in.
fn json_spans(json: &str, start: u32) -> Vec<u32> {
    let mut spans = Vec::new();
    let mut at = start;
    let mut rest = json;
    while let Some(first) = rest.chars().next() {
        let (length, colour) = match first {
            '"' => {
                let length = string_length(rest);
                let names = rest[length..].starts_with(':');
                (length, Some(if names { Colour::Property } else { Colour::String }))
            }
            '-' | '0'..='9' | 'a'..='z' => {
                let ends = |letter: char| !letter.is_ascii_alphanumeric() && !matches!(letter, '-' | '+' | '.');
                (rest.find(ends).unwrap_or(rest.len()), Some(Colour::Constant))
            }
            _ => (first.len_utf8(), None),
        };
        let units = utf16_len(&rest[..length]);
        if let Some(colour) = colour {
            spans.extend([at, units, colour as u32]);
        }
        at += units;
        rest = &rest[length..];
    }
    spans
}

/// How long the string the text starts with is, with its quotes.
fn string_length(text: &str) -> usize {
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate().skip(1) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return index + 1,
            _ => {}
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::Actor;

    fn call(name: &str, output: Option<&str>, status: ToolStatus) -> ToolCall {
        ToolCall {
            id: "t".into(),
            name: name.into(),
            input: String::new(),
            output: output.map(str::to_string),
            status,
            agent: None,
            decided_by: Actor::Unknown,
            cut: false,
            exit_code: None,
        }
    }

    fn texts(parts: &[ToolPart]) -> Vec<(PartKind, &str)> {
        parts.iter().map(|part| (part.kind, part.text.as_str())).collect()
    }

    #[test]
    fn a_command_shows_its_exit_code_apart_from_what_it_printed() {
        let failed = command(&call("Bash", Some("Exit code 2\nno such file"), ToolStatus::Failed), "command", "ls x");
        assert_eq!(texts(&failed), [(PartKind::Command, "ls x"), (PartKind::Output, "no such file")]);
        assert_eq!((failed[0].exit_code, failed[1].failed), (Some(2), false));

        let told =
            ToolCall { exit_code: Some(0), ..call("Bash", Some("\u{1b}[32mok\u{1b}[0m\n"), ToolStatus::Succeeded) };
        let succeeded = command(&told, "command", "make");
        assert_eq!(texts(&succeeded), [(PartKind::Command, "make"), (PartKind::Output, "ok")]);
        assert_eq!((succeeded[0].exit_code, succeeded[1].styles.as_slice()), (None, [0, 2, 3, 0, 0].as_slice()));

        let refused = command(&call("Bash", Some("It was refused."), ToolStatus::Failed), "command", "rm x");
        assert!(refused[0].exit_code.is_none() && refused[1].failed);
    }

    #[test]
    fn a_command_without_output_says_so_once_it_ends() {
        let running = command(&call("Bash", None, ToolStatus::Running), "command", "true");
        assert_eq!(texts(&running), [(PartKind::Command, "true")]);
        let ended = command(&call("Bash", Some("\n"), ToolStatus::Succeeded), "command", "true");
        assert_eq!(texts(&ended)[1], (PartKind::Output, "No output"));
    }

    #[test]
    fn long_output_keeps_its_end() {
        let output: String = (0..5000).map(|line| format!("line {line}\n")).collect();
        let parts = command(&call("Bash", Some(&output), ToolStatus::Succeeded), "command", "seq");
        assert!(parts[1].text.starts_with("Earlier output not shown\nline "));
        assert!(parts[1].text.ends_with("\nline 4999"));
        assert_eq!(parts[1].styles, [0, utf16_len(EARLIER), 0, 0, u32::from(DIM)]);
    }

    #[test]
    fn a_file_that_was_read_has_its_line_numbers_apart() {
        let read = |output: &str| result(&call("Read", Some(output), ToolStatus::Succeeded), "/a/b.rs").unwrap();
        let expected = (PartKind::Code, "fn a() {\n\n}", Some(" 9\n10\n11"));
        for output in [
            "9\tfn a() {\n10\t\n11\t}",
            "     9→fn a() {\n    10→\n    11→}\n\n<system-reminder>\nBe careful.\n</system-reminder>",
            "<path>/a/b.rs</path>\n<content>\n9: fn a() {\n10: \n11: }\n\n(End of file - total 11 lines)\n</content>",
        ] {
            let part = read(output);
            assert_eq!((part.kind, part.text.as_str(), part.gutter.as_deref()), expected, "{output}");
            assert_eq!(part.language, "rs");
        }
        assert_eq!(read("This file is empty.").kind, PartKind::Output);
        assert_eq!(read("1\ta\nand more").kind, PartKind::Output);
    }

    #[test]
    fn arguments_are_a_line_each_with_their_json_coloured() {
        let input = serde_json::json!({"id": "UNB-1", "limit": 5, "query": {"é": ["a\"b", null]}});
        let part = ToolPart::arguments(&input).unwrap();
        assert_eq!(part.text, "id UNB-1\nlimit 5\nquery {\"é\":[\"a\\\"b\",null]}");
        let units: Vec<u16> = part.text.encode_utf16().collect();
        let coloured: Vec<(String, u32)> = part
            .spans
            .unwrap()
            .chunks(3)
            .map(|span| (String::from_utf16(&units[span[0] as usize..(span[0] + span[1]) as usize]).unwrap(), span[2]))
            .collect();
        let expected = [
            ("id", Colour::Comment),
            ("limit", Colour::Comment),
            ("5", Colour::Constant),
            ("query", Colour::Comment),
            ("\"é\"", Colour::Property),
            ("\"a\\\"b\"", Colour::String),
            ("null", Colour::Constant),
        ];
        assert_eq!(coloured, expected.map(|(text, colour)| (text.to_string(), colour as u32)));
        assert!(ToolPart::arguments(&serde_json::json!({})).is_none());
    }

    #[test]
    fn json_that_comes_back_is_laid_out() {
        let part = |output| result(&call("mcp__a__b", Some(output), ToolStatus::Succeeded), "").unwrap();
        assert_eq!((part("{\"a\":1}").kind, part("{\"a\":1}").text.as_str()), (PartKind::Code, "{\n  \"a\": 1\n}"));
        let text = part(r#"{"b": [1, -2.50, "{,\\\""], "a": {}, "c": [ ]}"#).text;
        assert_eq!(text, "{\n  \"b\": [\n    1,\n    -2.50,\n    \"{,\\\\\\\"\"\n  ],\n  \"a\": {},\n  \"c\": []\n}");
        assert_eq!(part("[ok] all good").kind, PartKind::Output);
    }
}
