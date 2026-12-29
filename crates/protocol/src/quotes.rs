//! How a message quotes a reply or answers one, and how an agent points the user at one: a Markdown
//! link to `motile://quote/<server>/<thread>/<item>` whose text is the words it quotes, or to
//! `motile://reply/<server>/<thread>/<item>` whose text is how the reply starts. The clients draw it
//! as a chip that brings the reply into sight, and the server tells the agent what it points at.
//! The link's text keeps `\`, `[` and `]` behind a backslash, so a quote is never cut by them.

use std::ops::Range;

use serde::{Deserialize, Serialize};

pub const QUOTE: &str = "motile://quote/";
pub const REPLY: &str = "motile://reply/";

/// The most of a reply a quote keeps, in characters.
pub const MAX_QUOTE: usize = 2000;
/// How much of a reply's start an answer to it keeps, in characters.
const OPENING: usize = 80;
/// How much of what it points at a chip shows, in characters.
const CHIP: usize = 24;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Words of a reply.
    Quote,
    /// A whole reply.
    Reply,
}

impl Kind {
    fn scheme(self) -> &'static str {
        match self {
            Kind::Quote => QUOTE,
            Kind::Reply => REPLY,
        }
    }
}

/// A quote or an answer a message makes, where its link is in bytes.
#[derive(Clone, PartialEq, Debug)]
pub struct Pointer {
    pub range: Range<usize>,
    pub kind: Kind,
    /// The words it quotes, or how the reply starts, as they read.
    pub text: String,
    pub server: String,
    pub thread_id: String,
    pub item_id: String,
}

impl Pointer {
    /// What its chip shows: the start of its text.
    pub fn label(&self) -> String {
        chip_label(&self.text)
    }

    /// The address of the reply it points at.
    pub fn url(&self) -> String {
        url(self.kind, &self.server, &self.thread_id, &self.item_id)
    }
}

/// What a chip shows of `text`: its start, short enough that the chip fits on a line.
pub fn chip_label(text: &str) -> String {
    cut(text, CHIP)
}

pub fn url(kind: Kind, server: &str, thread_id: &str, item_id: &str) -> String {
    format!("{}{}/{}/{}", kind.scheme(), encode(server), encode(thread_id), encode(item_id))
}

/// The link a message writes: the words quoted, or the start of the reply answered, on one line.
/// None for a quote of no words.
pub fn link(kind: Kind, server: &str, thread_id: &str, item_id: &str, text: &str) -> Option<String> {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = match kind {
        Kind::Quote if flat.is_empty() => return None,
        Kind::Quote => cut(&flat, MAX_QUOTE),
        Kind::Reply if flat.is_empty() => "Reply".to_string(),
        Kind::Reply => cut(&flat, OPENING),
    };
    Some(format!("[{}]({})", escape(&label), url(kind, server, thread_id, item_id)))
}

/// The kind, server, thread and item an address names.
pub fn parse(url: &str) -> Option<(Kind, String, String, String)> {
    let (kind, rest) =
        [Kind::Quote, Kind::Reply].into_iter().find_map(|kind| Some((kind, url.strip_prefix(kind.scheme())?)))?;
    let parts: Vec<String> = rest.split('/').map(decode).collect::<Option<_>>()?;
    let [server, thread_id, item_id] = <[String; 3]>::try_from(parts).ok()?;
    [&server, &thread_id, &item_id].iter().all(|part| !part.is_empty()).then_some((kind, server, thread_id, item_id))
}

/// The quotes and answers written in `text`, in order.
pub fn pointers(text: &str) -> Vec<Pointer> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(close) =
        [QUOTE, REPLY].iter().filter_map(|scheme| text[from..].find(&format!("]({scheme}")).map(|at| from + at)).min()
    {
        from = close + 2;
        let Some(open) = opening(text, close) else { continue };
        let Some(end) = text[close + 2..].find([')', ' ', '\n']).map(|end| close + 2 + end) else { continue };
        if !text[end..].starts_with(')') {
            continue;
        }
        let Some((kind, server, thread_id, item_id)) = parse(&text[close + 2..end]) else { continue };
        let text = unescape(&text[open + 1..close]);
        found.push(Pointer { range: open..end + 1, kind, text, server, thread_id, item_id });
        from = end + 1;
    }
    found
}

/// The message with each quote and answer as its words, for where a link can't be followed.
pub fn plain(text: &str) -> String {
    let mut read = String::with_capacity(text.len());
    let mut at = 0;
    for pointer in pointers(text) {
        read.push_str(&text[at..pointer.range.start]);
        read.push_str(&pointer.text);
        at = pointer.range.end;
    }
    read.push_str(&text[at..]);
    read
}

/// The `[` that opens the link whose text ends at `close`, on its line. None when the `]` there
/// is written as itself.
fn opening(text: &str, close: usize) -> Option<usize> {
    let line = text[..close].rfind('\n').map_or(0, |at| at + 1);
    let (mut open, mut escaped) = (None, false);
    for (at, character) in text[line..close].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '[' => open = Some(line + at),
            ']' => open = None,
            _ => {}
        }
    }
    if escaped { None } else { open }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '[' | ']') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn unescape(text: &str) -> String {
    let mut read = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => read.extend(characters.next()),
            other => read.push(other),
        }
    }
    read
}

/// `text` cut to `max` characters, at a word when one ends near, with "…" where it was cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max - 1).collect();
    let at_word = kept.rfind(' ').filter(|&space| kept[space..].chars().count() < 16).unwrap_or(kept.len());
    format!("{}…", kept[..at_word].trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':')))
}

fn encode(part: &str) -> String {
    let mut encoded = String::with_capacity(part.len());
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn decode(part: &str) -> Option<String> {
    let bytes = part.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
                decoded.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            byte if byte.is_ascii_whitespace() || byte.is_ascii_control() => return None,
            // An agent writes an item's id as it reads it, as `msg_01#1`.
            byte => {
                decoded.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_keeps_its_words_whatever_they_hold() {
        let words = "Call `items[0]` with\n  a \\ path";
        let written = link(Kind::Quote, "s1", "t-1", "msg_01:a/b", words).unwrap();
        let text = format!("Why this? {written} and go on");
        let found = pointers(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, Kind::Quote);
        assert_eq!(found[0].text, "Call `items[0]` with a \\ path");
        assert_eq!((found[0].server.as_str(), found[0].thread_id.as_str()), ("s1", "t-1"));
        assert_eq!(found[0].item_id, "msg_01:a/b");
        assert_eq!(&text[found[0].range.clone()], written);
        assert_eq!(plain(&text), "Why this? Call `items[0]` with a \\ path and go on");
    }

    #[test]
    fn an_answer_keeps_the_start_of_the_reply() {
        let reply = "The clamp keeps the value in range. ".repeat(10);
        let written = link(Kind::Reply, "s1", "t1", "i1", &reply).unwrap();
        let found = &pointers(&written)[0];
        assert_eq!(found.kind, Kind::Reply);
        assert!(found.text.ends_with('…') && found.text.chars().count() <= OPENING, "{}", found.text);
        assert!(found.label().chars().count() <= CHIP);
        assert_eq!(found.url(), "motile://reply/s1/t1/i1");
        assert_eq!(link(Kind::Reply, "s1", "t1", "i1", " ").unwrap(), "[Reply](motile://reply/s1/t1/i1)");
        assert_eq!(link(Kind::Quote, "s1", "t1", "i1", " \n"), None);
    }

    #[test]
    fn an_id_an_agent_wrote_as_it_reads_is_the_one_it_names() {
        let found = &pointers("[Fixed](motile://reply/s1/t1/msg_01:a#1)")[0];
        assert_eq!(found.item_id, "msg_01:a#1");
        assert_eq!(found.url(), "motile://reply/s1/t1/msg_01%3Aa%231");
        assert_eq!(parse("motile://reply/s1/t1/a b"), None);
    }

    #[test]
    fn what_is_not_a_whole_quote_is_left_as_written() {
        assert!(pointers("[a](motile://quote/s/t) [b](motile://quote/s/t/i/j) [c](motile://reply/s/t/%ZZ)").is_empty());
        assert!(pointers("[a\\](motile://quote/s/t/i)").is_empty());
        assert!(pointers("[a](motile://quote/s/t/i").is_empty());
        assert_eq!(pointers("[x] [a](motile://reply/s/t/i)")[0].text, "a");
    }
}
