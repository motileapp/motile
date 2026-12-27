//! What a client asks of a message's marks of the files attached to it, as `[Image #1]`, while the
//! message is written (`motile_protocol::attachment_marks`).

use motile_protocol::attachment_marks::{after, labels, plain, without, written};
use motile_protocol::paths::file_name;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use crate::render::rows::with_attachment_chips;

/// The longest name a chip shows whole, and how much of either end it keeps of a longer one.
const LONGEST: usize = 24;
const KEPT: usize = 10;

/// A file's mark as a message writes it, `[Image #1]`, and the name its chip shows.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct FileMark {
    pub written: String,
    pub label: String,
}

/// The mark of each of the files.
pub fn file_marks<Name: AsRef<str>>(files: &[Name]) -> Vec<FileMark> {
    let marks = labels(files).into_iter().zip(files);
    marks.map(|(label, file)| FileMark { written: written(&label), label: chip_name(file.as_ref()) }).collect()
}

/// The name of the file at `path`, a long one without its middle, so that its extension still shows.
pub fn chip_name(path: &str) -> String {
    let name = file_name(path);
    let letters: Vec<&str> = name.graphemes(true).collect();
    if letters.len() <= LONGEST {
        return name.to_string();
    }
    let (start, end) = (letters[..KEPT].concat(), letters[letters.len() - KEPT..].concat());
    format!("{}…{}", start.trim_end(), end.trim_start())
}

/// `files` are the names of the files attached to the message, in their order.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Ask {
    /// Each file's mark.
    Marks { files: Vec<String> },
    /// The `text` once the file at `removed` is gone from `files`.
    Without { text: String, files: Vec<String>, removed: usize },
    /// The `text` once its `files` come after those `before` them.
    After { text: String, files: Vec<String>, before: Vec<String> },
    /// The `text` without its marks.
    Plain { text: String, files: Vec<String> },
    /// The chips of the `text`'s marks.
    Chips { text: String, files: Vec<String> },
}

/// Answers with `marks`, `chips` or the `text`: JSON in, JSON out, on any thread.
pub fn marks_json(input: &str) -> String {
    let ask: Ask = match serde_json::from_str(input) {
        Ok(ask) => ask,
        Err(error) => return json!({ "error": error.to_string() }).to_string(),
    };
    answer(ask).to_string()
}

fn answer(ask: Ask) -> Value {
    match ask {
        Ask::Marks { files } => json!({ "marks": file_marks(&files) }),
        Ask::Without { text, files, removed } => json!({ "text": without(&text, &files, removed) }),
        Ask::After { text, files, before } => json!({ "text": after(&text, &files, &before) }),
        Ask::Plain { text, files } => json!({ "text": plain(&text, &files) }),
        Ask::Chips { text, files } => json!({ "chips": with_attachment_chips(Vec::new(), &text, &files) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(ask: Value) -> Value {
        serde_json::from_str(&marks_json(&ask.to_string())).unwrap()
    }

    #[test]
    fn a_client_asks_for_the_marks_of_files_and_how_the_text_reads_without_one() {
        let files = json!(["a.png", "b.png"]);
        let marks =
            json!([{ "written": "[Image #1]", "label": "a.png" }, { "written": "[Image #2]", "label": "b.png" }]);
        assert_eq!(asked(json!({ "op": "marks", "files": files })), json!({ "marks": marks }));
        let removed = json!({ "op": "without", "text": "as [Image #2]", "files": files, "removed": 0 });
        assert_eq!(asked(removed), json!({ "text": "as [Image #1]" }));
        let chips = asked(json!({ "op": "chips", "text": "as [Image #2]", "files": files }));
        assert_eq!(chips["chips"][0]["label"], "b.png");
        assert_eq!(chips["chips"][0]["attachment"], json!({ "index": 1, "kind": "image", "written": "[Image #2]" }));
    }

    #[test]
    fn a_chip_shows_the_name_of_its_file_a_long_one_without_its_middle() {
        assert_eq!(chip_name("/up/spec.pdf"), "spec.pdf");
        assert_eq!(chip_name("/up/twenty-four-letters.jpeg"), "twenty-four-letters.jpeg");
        assert_eq!(chip_name("/up/Image 2026-12-27 at 15.27.48.203.png"), "Image 2026…48.203.png");
        assert_eq!(chip_name("Quarterly report of the team.pdf"), "Quarterly…e team.pdf");
        assert_eq!(
            chip_name(&format!("{}.png", "👩‍👩‍👧".repeat(30))),
            format!("{0}…{1}.png", "👩‍👩‍👧".repeat(10), "👩‍👩‍👧".repeat(6))
        );
    }
}
