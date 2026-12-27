//! What a client asks of a message's marks of the files attached to it, as `[Image #1]`, while the
//! message is written (`motile_protocol::attachment_marks`).

use motile_protocol::attachment_marks::{after, labels, plain, without};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::render::rows::with_attachment_chips;

/// `files` are the names of the files attached to the message, in their order.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Ask {
    /// What each file is called.
    Labels { files: Vec<String> },
    /// The `text` once the file at `removed` is gone from `files`.
    Without { text: String, files: Vec<String>, removed: usize },
    /// The `text` once its `files` come after those `before` them.
    After { text: String, files: Vec<String>, before: Vec<String> },
    /// The `text` without its marks.
    Plain { text: String, files: Vec<String> },
    /// The chips of the `text`'s marks.
    Chips { text: String, files: Vec<String> },
}

/// Answers with `labels`, `chips` or the `text`: JSON in, JSON out, on any thread.
pub fn marks_json(input: &str) -> String {
    let ask: Ask = match serde_json::from_str(input) {
        Ok(ask) => ask,
        Err(error) => return json!({ "error": error.to_string() }).to_string(),
    };
    answer(ask).to_string()
}

fn answer(ask: Ask) -> Value {
    match ask {
        Ask::Labels { files } => json!({ "labels": labels(&files) }),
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
    fn a_client_asks_what_files_are_called_and_how_the_text_reads_without_one() {
        let files = json!(["a.png", "b.png"]);
        assert_eq!(asked(json!({ "op": "labels", "files": files })), json!({ "labels": ["Image #1", "Image #2"] }));
        let removed = json!({ "op": "without", "text": "as [Image #2]", "files": files, "removed": 0 });
        assert_eq!(asked(removed), json!({ "text": "as [Image #1]" }));
        let chips = asked(json!({ "op": "chips", "text": "as [Image #2]", "files": files }));
        assert_eq!(chips["chips"][0]["label"], "Image #2");
        assert_eq!(chips["chips"][0]["attachment"], json!({ "index": 1, "kind": "image", "written": "[Image #2]" }));
    }
}
