//! The files a reply points at, by a link or as a path in code: which file of the thread's folder
//! each is, at which lines, and what its chip says.

use std::collections::HashMap;

use super::rows::ChipFile;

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

/// The file a link's address points at inside `folder`: a path relative to it or absolute, or a
/// `file:` address, with its lines after `:` or as `#L12`.
pub fn from_link(address: &str, folder: &str) -> Option<ChipFile> {
    let (path, lines) = split_lines(address.trim());
    if has_scheme(path) && !path.starts_with("file:") {
        return None;
    }
    let path = path.split(['#', '?']).next().unwrap_or_default();
    resolve(path, lines, folder, address)
}

/// The file a span of code names inside `folder`, when the whole span is a path: one with a folder
/// in it or a line after it, ending in a file's name.
pub fn from_code(code: &str, folder: &str) -> Option<ChipFile> {
    let code = code.trim();
    let (path, lines) = split_lines(code);
    let plain = |c: char| c.is_alphanumeric() || "._-/@+()[]".contains(c);
    if path.is_empty() || !path.chars().all(plain) || (!path.contains('/') && lines.is_none()) {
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
    resolve(path, lines, folder, code)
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
type Lines = (u32, Option<u32>);

/// Takes the lines off the end of a path: `:12`, `:12:4`, `:12-20`, `#L12`, `#L12C4` or `#L12-L20`.
fn split_lines(text: &str) -> (&str, Option<Lines>) {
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

fn resolve(path: &str, lines: Option<Lines>, folder: &str, written: &str) -> Option<ChipFile> {
    let path = path.strip_prefix("file://").map_or(path, |rest| rest.strip_prefix("localhost").unwrap_or(rest));
    if path.is_empty() || path.ends_with('/') || path.starts_with('~') || !folder.starts_with('/') {
        return None;
    }
    let path = decoded(path)?;
    let whole = if path.starts_with('/') { path } else { format!("{folder}/{path}") };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let folder: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    let inside = parts.strip_prefix(folder.as_slice()).filter(|inside| !inside.is_empty())?;
    if inside.contains(&".git") {
        return None;
    }
    let (line, end_line) = match lines {
        Some((first, last)) if first > 0 => (Some(first), last.filter(|last| *last > first)),
        _ => (None, None),
    };
    Some(ChipFile { path: inside.join("/"), line, end_line, written: written.to_string() })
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

/// What tells files of the same name apart: for each path, as much of its folder as no other
/// path of that name ends with.
pub fn parents(paths: &[String]) -> HashMap<String, String> {
    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for path in paths {
        let named = by_name.entry(file_name(path)).or_default();
        if !named.contains(&path.as_str()) {
            named.push(path);
        }
    }
    let mut parents = HashMap::new();
    for named in by_name.values().filter(|named| named.len() > 1) {
        for path in named {
            let folders: Vec<&str> = path.split('/').rev().skip(1).collect();
            let shown = (1..=folders.len())
                .map(|count| folders[..count].iter().rev().copied().collect::<Vec<_>>().join("/"))
                .find(|shown| named.iter().filter(|other| other != &path).all(|other| !in_folder(other, shown)))
                .unwrap_or_default();
            parents.insert(path.to_string(), shown);
        }
    }
    parents
}

fn in_folder(path: &str, folder: &str) -> bool {
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    parent == folder || parent.ends_with(&format!("/{folder}"))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// What a file's chip says: its name, the folder that tells it apart from another of the same
/// name, and its lines.
pub fn label(file: &ChipFile, parents: &HashMap<String, String>) -> String {
    let mut parts = vec![file_name(&file.path).to_string()];
    if let Some(parent) = parents.get(&file.path).filter(|parent| !parent.is_empty()) {
        parts.push(parent.clone());
    }
    match (file.line, file.end_line) {
        (Some(line), Some(end)) => parts.push(format!("L{line}–{end}")),
        (Some(line), None) => parts.push(format!("L{line}")),
        _ => {}
    }
    parts.join(" · ")
}

/// Whether a link's text only names the file it points at, so that its chip says it all.
pub fn names(text: &str, file: &ChipFile) -> bool {
    let (named, _) = split_lines(text.trim());
    let named = named.trim_start_matches("./");
    named.is_empty() || file.path == named || file.path.ends_with(&format!("/{named}")) || named.ends_with(&file.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: Option<u32>, end_line: Option<u32>) -> (String, Option<u32>, Option<u32>) {
        (path.to_string(), line, end_line)
    }

    fn link(address: &str) -> Option<(String, Option<u32>, Option<u32>)> {
        from_link(address, "/srv/api").map(|file| (file.path, file.line, file.end_line))
    }

    fn code(text: &str) -> Option<(String, Option<u32>, Option<u32>)> {
        from_code(text, "/srv/api").map(|file| (file.path, file.line, file.end_line))
    }

    #[test]
    fn links_to_files_in_the_folder_name_them_from_it_with_their_lines() {
        assert_eq!(link("src/hub.rs"), Some(file("src/hub.rs", None, None)));
        assert_eq!(link("./src/hub.rs:42"), Some(file("src/hub.rs", Some(42), None)));
        assert_eq!(link("/srv/api/src/hub.rs#L42-L50"), Some(file("src/hub.rs", Some(42), Some(50))));
        assert_eq!(link("file:///srv/api/src/serve.rs#L88C3"), Some(file("src/serve.rs", Some(88), None)));
        assert_eq!(link("hub.rs:12:4"), Some(file("hub.rs", Some(12), None)));
        assert_eq!(link("src/hub.rs:12-20"), Some(file("src/hub.rs", Some(12), Some(20))));
        assert_eq!(link("docs/My%20Notes.md"), Some(file("docs/My Notes.md", None, None)));
    }

    #[test]
    fn links_elsewhere_are_not_files() {
        for address in
            ["https://motile.app/a.rs", "mailto:a@b.c", "/etc/hosts", "../other/a.rs", "#usage", "src/", "~/a.rs"]
        {
            assert_eq!(link(address), None, "{address}");
        }
        assert_eq!(from_link("src/hub.rs", ""), None);
    }

    #[test]
    fn code_that_is_only_a_path_names_a_file() {
        assert_eq!(code("apps/server/src/hub.rs"), Some(file("apps/server/src/hub.rs", None, None)));
        assert_eq!(code("hub.rs:42"), Some(file("hub.rs", Some(42), None)));
        assert_eq!(code(".github/workflows/ci.yml"), Some(file(".github/workflows/ci.yml", None, None)));
        assert_eq!(code("apps/gateway/Dockerfile"), Some(file("apps/gateway/Dockerfile", None, None)));
        assert_eq!(code("/srv/api/Cargo.toml"), Some(file("Cargo.toml", None, None)));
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
        ] {
            assert_eq!(code(text), None, "{text}");
        }
    }

    #[test]
    fn labels_tell_files_of_the_same_name_apart_by_their_folders() {
        let paths: Vec<String> =
            ["crates/core/src/render/mod.rs", "apps/gpui/src/render/mod.rs", "src/hub/mod.rs", "src/hub.rs"]
                .map(String::from)
                .into();
        let parents = parents(&paths);
        let chip = |path: &str, line: Option<u32>, end_line: Option<u32>| ChipFile {
            path: path.into(),
            line,
            end_line,
            written: String::new(),
        };
        assert_eq!(label(&chip("crates/core/src/render/mod.rs", None, None), &parents), "mod.rs · core/src/render");
        assert_eq!(label(&chip("src/hub/mod.rs", Some(4), None), &parents), "mod.rs · hub · L4");
        assert_eq!(label(&chip("src/hub.rs", Some(4), Some(9)), &parents), "hub.rs · L4–9");
    }

    #[test]
    fn a_links_text_that_names_its_file_is_left_to_the_chip() {
        let file =
            ChipFile { path: "apps/server/src/hub.rs".into(), line: Some(3), end_line: None, written: String::new() };
        for text in ["apps/server/src/hub.rs", "hub.rs", "src/hub.rs:3", "/srv/api/apps/server/src/hub.rs", ""] {
            assert!(names(text, &file), "{text}");
        }
        assert!(!names("restart_when_idle", &file));
        assert!(!names("b.rs", &file));
    }
}
