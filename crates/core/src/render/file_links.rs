//! The files a reply points at, by a link or as a path in code, that the server found when it was
//! written: which file each is, at which lines, and what its chip says.

use std::collections::HashMap;

use motile_protocol::file_links::{self, Named, split_lines};
use motile_protocol::paths;
use motile_protocol::wire::PointedFile;

use super::rows::ChipFile;

/// The file a link's address points at, when the server found it.
pub fn from_link(address: &str, files: &[PointedFile]) -> Option<ChipFile> {
    chip(file_links::in_link(address)?, files, address)
}

/// The file a span of code names, when the whole span is its path and the server found it.
pub fn from_code(code: &str, files: &[PointedFile]) -> Option<ChipFile> {
    chip(file_links::in_code(code)?, files, code.trim())
}

fn chip(named: Named, files: &[PointedFile], written: &str) -> Option<ChipFile> {
    let found = files.iter().find(|file| file.named == named.path)?;
    let Named { line, end_line, .. } = named;
    Some(ChipFile { path: found.path.clone(), line, end_line, written: written.to_string() })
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
            let own = folders(path);
            let separator = if paths::is_windows(path) { "\\" } else { "/" };
            let shown = (1..=own.len())
                .map(|count| &own[own.len() - count..])
                .find(|shown| named.iter().filter(|other| other != &path).all(|other| !folders(other).ends_with(shown)))
                .map(|shown| shown.join(separator))
                .unwrap_or_default();
            parents.insert(path.to_string(), shown);
        }
    }
    parents
}

fn folders(path: &str) -> Vec<&str> {
    let mut parts = paths::components(path);
    parts.pop();
    parts
}

fn file_name(path: &str) -> &str {
    paths::file_name(path)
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
    if paths::is_windows(&file.path) {
        let (path, named) = (paths::normalized(&file.path), paths::normalized(named));
        return named.is_empty() || path == named || path.ends_with(&format!("/{named}")) || named.ends_with(&path);
    }
    named.is_empty() || file.path == named || file.path.ends_with(&format!("/{named}")) || named.ends_with(&file.path)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn windows_chips_are_told_apart_by_their_folders() {
        let paths: Vec<String> = [r"C:\a\core\mod.rs", r"C:\a\gpui\mod.rs"].map(String::from).into();
        let parents = parents(&paths);
        let chip = ChipFile { path: r"C:\a\core\mod.rs".into(), line: None, end_line: None, written: String::new() };
        assert_eq!(label(&chip, &parents), "mod.rs · core");
        assert!(names("core/mod.rs", &chip) && names(r"c:\A\core\mod.rs", &chip) && !names("b.rs", &chip));
    }
}
