//! A bot's memory names its other files, `memory/<topic>.md` and `memory/journal/YYYY-MM.md`, in
//! its text, in code and as links: each becomes a link a client opens the file by.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use super::markdown::{OPTIONS, urls};

/// What a link to one of the memory's files starts with, before its path, percent-encoded.
pub const SCHEME: &str = "motile-memory:";

/// The markdown with every memory file its text and its code name linked. Links already there are
/// left to `link`.
pub fn linked(markdown: &str) -> String {
    let mut changes: Vec<(Range<usize>, String)> = Vec::new();
    let mut in_link = 0;
    let mut in_code = false;
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => in_link += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => in_link -= 1,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_) | CodeBlockKind::Indented)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Code(code) if in_link == 0 && !in_code => {
                let Some(url) = link(code.trim()) else { continue };
                let written = &markdown[range.clone()];
                changes.push((range, format!("[{written}]({url})")));
            }
            Event::Text(_) if in_link == 0 && !in_code => {
                for (at, path) in mentions(&markdown[range.clone()]) {
                    let start = range.start + at;
                    changes.push((start..start + path.len(), format!("[{path}]({SCHEME}{})", encoded(path))));
                }
            }
            _ => {}
        }
    }
    let mut text = markdown.to_string();
    changes.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, with) in changes {
        text.replace_range(range, &with);
    }
    text
}

/// The link that opens the memory file a link's address names, percent-encoded as addresses are.
pub fn destination(address: &str) -> Option<String> {
    link(&decoded(address))
}

/// The link that opens the memory file a span of code names.
pub fn link(written: &str) -> Option<String> {
    let path = written.strip_prefix("./").unwrap_or(written);
    let name = path.strip_prefix("memory/")?;
    let topic = name.len() > 3 && name.ends_with(".md") && !name.starts_with('.') && !name.contains(['/', '\\']);
    (topic || name.strip_prefix("journal/").is_some_and(is_month)).then(|| format!("{SCHEME}{}", encoded(path)))
}

/// The memory files the text names as words, each with where it starts, outside its web addresses.
fn mentions(text: &str) -> Vec<(usize, &str)> {
    let path_char = |c: char| c.is_alphanumeric() || "-_./".contains(c);
    let urls = urls(text);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("memory/").map(|at| from + at) {
        from = at + "memory/".len();
        if text[..at].chars().next_back().is_some_and(|c| path_char(c) || c == '\\') {
            continue;
        }
        if urls.iter().any(|url| url.contains(&at)) {
            continue;
        }
        let end = text[at..].find(|c: char| !path_char(c)).map_or(text.len(), |end| at + end);
        let word = text[at..end].trim_end_matches('.');
        if link(word).is_some() {
            found.push((at, word));
            from = at + word.len();
        }
    }
    found
}

/// The path with what an address can't hold as it is percent-encoded.
fn encoded(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The address with its percent-encoded bytes decoded, or as it is when they aren't UTF-8.
fn decoded(address: &str) -> String {
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| address.to_string())
}

fn is_month(name: &str) -> bool {
    let Some((year, month)) = name.strip_suffix(".md").and_then(|stem| stem.split_once('-')) else { return false };
    let digits = |part: &str, count: usize| part.len() == count && part.bytes().all(|byte| byte.is_ascii_digit());
    digits(year, 4) && digits(month, 2) && (1..=12).contains(&month.parse::<u8>().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::markdown::{Block, parse_memory};

    fn urls_of(markdown: &str) -> Vec<String> {
        parse_memory(markdown)
            .into_iter()
            .flat_map(|block| match block {
                Block::Prose(prose) => prose.links.into_iter().map(|link| link.url).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn the_memory_files_it_names_in_text_code_and_links_are_linked() {
        assert_eq!(
            linked("See memory/deploys.md. And `memory/journal/2026-12.md`."),
            "See [memory/deploys.md](motile-memory:memory/deploys.md). And \
             [`memory/journal/2026-12.md`](motile-memory:memory/journal/2026-12.md)."
        );
        assert_eq!(
            urls_of(
                "[the cat](memory/cat.md), [dogs][d], [birds](<memory/birds.md>), `memory/my notes.md`, \
                 [mine](memory/my%20notes.md), memory/café.md\n\n\
                 [d]: memory/dogs.md"
            ),
            [
                "motile-memory:memory/cat.md",
                "motile-memory:memory/dogs.md",
                "motile-memory:memory/birds.md",
                "motile-memory:memory/my%20notes.md",
                "motile-memory:memory/my%20notes.md",
                "motile-memory:memory/caf%C3%A9.md",
            ]
        );
    }

    #[test]
    fn what_only_looks_like_a_memory_file_is_left_as_it_is() {
        for text in [
            "```\nmemory/deploys.md\n```",
            "[memory/deploys.md](https://example.com)",
            "old-memory/deploys.md and memory/notes.txt and memory/a/b.md and memory/journal/2026-13.md",
            "`see memory/deploys.md`",
            "https://example.com/memory/deploys.md",
            "https://example.com/?file=memory/deploys.md",
        ] {
            assert_eq!(linked(text), text);
        }
        assert_eq!(urls_of("[docs](https://example.com/memory/deploys.md)"), ["https://example.com/memory/deploys.md"]);
    }
}
