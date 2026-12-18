//! Going to a file of the folder the open thread works in, and searching its files' contents, for
//! the command panel: the folder, and what its server found, as the core sends it.

use gpui_kit::Context;
use motile_core::api::Command;
use motile_core::search::Part;
use motile_protocol::wire::ContentOptions;
use serde::Deserialize;

use super::{CoreError, Store};
use crate::panel::state::PanelTarget;

#[derive(Deserialize, Default, Clone, PartialEq, Debug)]
pub struct FoundPaths {
    pub files: Vec<FoundPath>,
    #[serde(default)]
    pub truncated: bool,
}

/// A file whose path fits: its name and the folder it is in, empty at the top of the thread's, with
/// what matched set off.
#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct FoundPath {
    pub path: String,
    #[serde(deserialize_with = "parts")]
    pub name: Vec<Part>,
    #[serde(deserialize_with = "parts")]
    pub folder: Vec<Part>,
}

#[derive(Deserialize, Default, Clone, PartialEq, Debug)]
pub struct FoundContents {
    pub files: Vec<FoundFile>,
    /// Every match, also those of the lines that weren't sent.
    #[serde(default)]
    pub matches: u32,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub invalid_regex: bool,
}

#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct FoundFile {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub folder: String,
    pub count: u32,
    pub lines: Vec<FoundLine>,
}

/// A line that fits: its colours, as a code block's spans, and where its matches are, both in
/// UTF-16 units.
#[derive(Deserialize, Clone, PartialEq, Debug)]
pub struct FoundLine {
    pub line: u32,
    pub text: String,
    #[serde(default)]
    pub spans: Vec<u32>,
    #[serde(default)]
    pub matches: Vec<[u32; 2]>,
}

impl FoundContents {
    /// "12 results in 3 files", with a "+" when there are more than were counted.
    pub fn summary(&self) -> String {
        let plural = |count: u32, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
        let more = if self.truncated { "+" } else { "" };
        let results = plural(self.matches, "result").replacen(' ', &format!("{more} "), 1);
        format!("{results} in {}", plural(self.files.len() as u32, "file"))
    }
}

#[derive(Deserialize)]
struct MarkedPart {
    text: String,
    #[serde(default)]
    matched: bool,
}

fn parts<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Part>, D::Error> {
    let marked = Vec::<MarkedPart>::deserialize(deserializer)?;
    Ok(marked.into_iter().map(|part| Part { text: part.text, matched: part.matched }).collect())
}

type Found<T> = Box<dyn FnOnce(&mut Store, Result<T, String>, &mut Context<Store>)>;

impl Store {
    /// The folder the panel's file searches look into: the open thread's, the open draft's
    /// project's or the open bot's home, on a connected server.
    pub fn search_folder(&self) -> Option<PanelTarget> {
        let target = self.panel_target().filter(|target| target.has_folder)?;
        let server = self.server(Some(&target.server_id))?;
        (server.connected() && !server.removed).then_some(target)
    }

    /// The files of the folder whose paths fit `query`, the most recently changed first when it is
    /// empty. A search asked for since answers with an error.
    pub fn search_paths(&mut self, folder: &PanelTarget, query: String, found: Found<FoundPaths>) {
        let command = Command::SearchPaths {
            server_id: folder.server_id.clone(),
            project_id: folder.project_id.clone(),
            thread_id: folder.thread_id.clone(),
            query,
        };
        self.ask_found(command, found);
    }

    /// The lines of the folder's files that fit `query`.
    pub fn search_contents(
        &mut self,
        folder: &PanelTarget,
        query: String,
        options: ContentOptions,
        found: Found<FoundContents>,
    ) {
        let command = Command::SearchContents {
            server_id: folder.server_id.clone(),
            project_id: folder.project_id.clone(),
            thread_id: folder.thread_id.clone(),
            query,
            options,
        };
        self.ask_found(command, found);
    }

    fn ask_found<T: for<'de> Deserialize<'de> + Default + Send + 'static>(
        &mut self,
        command: Command,
        found: Found<T>,
    ) {
        self.ask_read(
            command,
            |value| serde_json::from_value::<T>(value).unwrap_or_default(),
            move |store, result: Result<T, CoreError>, cx| found(store, result.map_err(String::from), cx),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_counts_results_and_files() {
        let file =
            |count| FoundFile { path: "a".into(), name: "a".into(), folder: String::new(), count, lines: vec![] };
        let mut found = FoundContents { files: vec![file(1)], matches: 1, ..FoundContents::default() };
        assert_eq!(found.summary(), "1 result in 1 file");
        found.files.push(file(499));
        found.matches = 500;
        found.truncated = true;
        assert_eq!(found.summary(), "500+ results in 2 files");
    }

    #[test]
    fn found_paths_read_their_parts() {
        let value = serde_json::json!({
            "files": [{"path": "src/main.rs", "name": [{"text": "ma", "matched": true}, {"text": "in.rs"}],
                       "folder": [{"text": "src"}]}],
            "truncated": false
        });
        let found: FoundPaths = serde_json::from_value(value).unwrap();
        assert_eq!(found.files[0].name[0], Part { text: "ma".into(), matched: true });
        assert!(!found.files[0].folder[0].matched);
    }
}
