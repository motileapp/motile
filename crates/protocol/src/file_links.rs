//! The files a reply points at, by a link or as a path in code, and at which lines. The server
//! finds where each one is when the reply is written and keeps those that are there; the clients
//! show those as chips that open them.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// Files that are named without an extension.
const BARE_NAMES: [&str; 12] = [
    "Makefile",
    "Dockerfile",
    "Containerfile",
    "Justfile",
    "Gemfile",
    "Procfile",
    "Brewfile",
    "Podfile",
    "LICENSE",
    "README",
    "CHANGELOG",
    "CODEOWNERS",
];

/// A path a reply names, as it wrote it without its lines, and the lines it points at.
#[derive(Clone, PartialEq, Debug)]
pub struct Named {
    pub path: String,
    pub line: Option<u32>,
    pub end_line: Option<u32>,
}

/// The paths of the files the Markdown names, each once, in the order it names them.
pub fn names_in(markdown: &str) -> Vec<String> {
    let markdown = crate::media::bracket_spaced_images(markdown);
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut paths: Vec<String> = Vec::new();
    let mut links = 0;
    for event in Parser::new_ext(&markdown, options) {
        let named = match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                links += 1;
                in_link(&dest_url)
            }
            Event::End(TagEnd::Link) => {
                links -= 1;
                None
            }
            Event::Code(code) if links == 0 => in_code(&code),
            _ => None,
        };
        let Some(named) = named else { continue };
        if !paths.contains(&named.path) {
            paths.push(named.path);
        }
    }
    paths
}

/// The file a link's address names: a path, absolute, relative or from `~/`, or a `file:`
/// address, with its lines after `:` or as `#L12`.
pub fn in_link(address: &str) -> Option<Named> {
    let (path, lines) = split_lines(address.trim());
    if has_scheme(path) && !path.starts_with("file:") {
        return None;
    }
    let path = path.split(['#', '?']).next().unwrap_or_default();
    let path = path.strip_prefix("file://").map_or(path, |rest| rest.strip_prefix("localhost").unwrap_or(rest));
    named(&decoded(path)?, lines)
}

/// The file a span of code names, when the whole span is a path: one with a folder in it or a
/// line after it, ending in a file's name.
pub fn in_code(code: &str) -> Option<Named> {
    let (path, lines) = split_lines(code.trim());
    let plain = |c: char| c.is_alphanumeric() || "._-/@+()[]".contains(c);
    let unhomed = path.strip_prefix('~').filter(|rest| rest.starts_with('/')).unwrap_or(path);
    if unhomed.is_empty() || !unhomed.chars().all(plain) || (!path.contains('/') && lines.is_none()) {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let first = path.split('/').next().unwrap_or(path);
    let elided = path.split('/').any(|part| part.chars().all(|c| c == '.') && part.len() > 2);
    // `github.com/a/b.rs` is an address.
    let host = path.contains('/') && !first.is_empty() && !first.starts_with('.') && first.contains('.');
    if !named_like_a_file(name) || elided || host {
        return None;
    }
    named(path, lines)
}

fn named(path: &str, lines: Option<Lines>) -> Option<Named> {
    let home = path.starts_with('~') && !path.starts_with("~/");
    if path.is_empty() || path.ends_with('/') || home || path.split('/').any(|part| part == ".git") {
        return None;
    }
    let (line, end_line) = match lines {
        Some((first, last)) if first > 0 => (Some(first), last.filter(|last| *last > first)),
        _ => (None, None),
    };
    Some(Named { path: path.to_string(), line, end_line })
}

/// `path` without its `.` and `..` folders, unless a `..` would leave the root.
pub fn normal(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Where the absolute `path` is inside `folder`, when it is in it.
pub fn within(path: &str, folder: &str) -> Option<String> {
    let inside = path.strip_prefix(folder.trim_end_matches('/'))?.strip_prefix('/')?;
    (!inside.is_empty()).then(|| inside.to_string())
}

fn named_like_a_file(name: &str) -> bool {
    if BARE_NAMES.contains(&name) {
        return true;
    }
    let Some((stem, extension)) = name.rsplit_once('.') else { return false };
    let extension_ok = extension.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && extension.chars().any(|c| c.is_ascii_alphabetic());
    extension_ok && (!stem.is_empty() || name.len() > 1)
}

fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else { return false };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
}

/// The lines a path points at, first and last.
pub type Lines = (u32, Option<u32>);

/// Takes the lines off the end of a path: `:12`, `:12:4`, `:12-20`, `#L12`, `#L12C4` or `#L12-L20`.
pub fn split_lines(text: &str) -> (&str, Option<Lines>) {
    if let Some((path, fragment)) = text.rsplit_once("#L")
        && let Some(lines) = hash_lines(fragment)
    {
        return (path, Some(lines));
    }
    colon_lines(text).unwrap_or((text, None))
}

fn hash_lines(fragment: &str) -> Option<Lines> {
    let (first, rest) = fragment.split_once('-').map_or((fragment, None), |(first, rest)| (first, Some(rest)));
    let first = first.split(['C', 'c']).next()?.parse().ok()?;
    let last = match rest {
        Some(rest) => Some(rest.trim_start_matches(['L', 'l']).split(['C', 'c']).next()?.parse().ok()?),
        None => None,
    };
    Some((first, last))
}

fn colon_lines(text: &str) -> Option<(&str, Option<Lines>)> {
    let (rest, last) = text.rsplit_once(':')?;
    let number = |part: &str| part.parse::<u32>().ok().filter(|_| part.chars().all(|c| c.is_ascii_digit()));
    if let Some((first, end)) = last.split_once('-') {
        return Some((rest, Some((number(first)?, Some(number(end)?)))));
    }
    let last = number(last)?;
    // `:12:4` is a line and a column.
    if let Some((path, line)) = rest.rsplit_once(':')
        && let Some(line) = number(line)
    {
        return Some((path, Some((line, None))));
    }
    Some((rest, Some((last, None))))
}

/// The path with its `%20`s and the like as the characters they stand for.
fn decoded(path: &str) -> Option<String> {
    if !path.contains('%') {
        return Some(path.to_string());
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' && after.len() >= 2 {
            let hex = std::str::from_utf8(&after[..2]).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: Option<u32>, end_line: Option<u32>) -> Option<Named> {
        Some(Named { path: path.to_string(), line, end_line })
    }

    #[test]
    fn links_name_files_with_their_lines() {
        assert_eq!(in_link("src/hub.rs"), file("src/hub.rs", None, None));
        assert_eq!(in_link("./src/hub.rs:42"), file("./src/hub.rs", Some(42), None));
        assert_eq!(in_link("/srv/api/src/hub.rs#L42-L50"), file("/srv/api/src/hub.rs", Some(42), Some(50)));
        assert_eq!(in_link("file:///srv/api/src/serve.rs#L88C3"), file("/srv/api/src/serve.rs", Some(88), None));
        assert_eq!(in_link("hub.rs:12:4"), file("hub.rs", Some(12), None));
        assert_eq!(in_link("src/hub.rs:12-20"), file("src/hub.rs", Some(12), Some(20)));
        assert_eq!(in_link("docs/My%20Notes.md"), file("docs/My Notes.md", None, None));
        assert_eq!(in_link("~/notes/a.md"), file("~/notes/a.md", None, None));
    }

    #[test]
    fn links_to_no_file_name_none() {
        for address in ["https://motile.app/a.rs", "mailto:a@b.c", "#usage", "src/", "~bob/a.rs", ".git/config"] {
            assert_eq!(in_link(address), None, "{address}");
        }
    }

    #[test]
    fn code_that_is_only_a_path_names_a_file() {
        assert_eq!(in_code("apps/server/src/hub.rs"), file("apps/server/src/hub.rs", None, None));
        assert_eq!(in_code("hub.rs:42"), file("hub.rs", Some(42), None));
        assert_eq!(in_code(".github/workflows/ci.yml"), file(".github/workflows/ci.yml", None, None));
        assert_eq!(in_code("apps/gateway/Dockerfile"), file("apps/gateway/Dockerfile", None, None));
        assert_eq!(in_code("/srv/api/Cargo.toml"), file("/srv/api/Cargo.toml", None, None));
        assert_eq!(in_code("~/projects/t3/a.ts:3"), file("~/projects/t3/a.ts", Some(3), None));
    }

    #[test]
    fn code_that_is_not_only_a_path_stays_code() {
        for text in [
            "Cargo.toml",
            "self.prose",
            "Hub::close",
            "scripts/check.sh --all",
            "github.com/a/b.rs",
            "https://motile.app/a.rs",
            "1012/4",
            "and/or",
            "src/.../hub.rs",
            "v1.2/3.4",
            "src/",
            "a~/b.rs",
        ] {
            assert_eq!(in_code(text), None, "{text}");
        }
    }

    #[test]
    fn a_reply_names_each_file_once_by_links_and_code_outside_links() {
        let reply = "See [hub](src/hub.rs#L4), `src/hub.rs:9`, [`src/a.rs`](https://x.com) and `lib/b.py`.\n\n\
                     | File |\n| --- |\n| `/tmp/c.rs` |";
        assert_eq!(names_in(reply), ["src/hub.rs", "lib/b.py", "/tmp/c.rs"]);
    }

    #[test]
    fn paths_are_taken_without_their_dots_and_found_inside_folders() {
        assert_eq!(normal("/srv/api/./src/../lib/a.rs").as_deref(), Some("/srv/api/lib/a.rs"));
        assert_eq!(normal("/../a.rs"), None);
        assert_eq!(within("/srv/api/lib/a.rs", "/srv/api").as_deref(), Some("lib/a.rs"));
        assert_eq!(within("/srv/apis/a.rs", "/srv/api"), None);
        assert_eq!(within("/srv/api", "/srv/api"), None);
    }
}
