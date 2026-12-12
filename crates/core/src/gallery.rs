use motile_protocol::wire::{Item, ItemKind, Media};
use serde::{Deserialize, Serialize};

use crate::render::rows::{Row, RowKind, file_name, rendered};

/// An image or a video of a thread, as its Media tab shows it: one the user attached or one a
/// reply showed. What tool calls showed their agent is left out.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Shown {
    pub media: String,
    /// The row it is shown in, which Show in Chat brings into sight, and that row's item.
    pub row: String,
    pub item: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// The image that stands for a video until it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// In pixels, for an image, and for a video that has a poster.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size: u64,
    pub at: f64,
}

/// The items' images and videos, the oldest first.
pub fn gallery(items: &[Item], cwd: &str) -> Vec<Shown> {
    items.iter().flat_map(|item| of_item(item, cwd)).collect()
}

/// The item's images and videos that aren't plain files, in its own order, as many as the server
/// counts it to have, each with the row that shows it. An agent's items have none.
pub fn of_item(item: &Item, cwd: &str) -> Vec<Shown> {
    if !has_media(item) {
        return Vec::new();
    }
    let rows = rendered(item, cwd);
    let row_of = |media: &Media| {
        let row = rows.iter().find(|row| shows(row, &media.id)).or(rows.first());
        row.map_or_else(|| item.id.clone(), |row| row.id.clone())
    };
    item.media.iter().filter(|media| !media.file).map(|media| shown(item, row_of(media), media)).collect()
}

/// Whether the item shows an image or a video the gallery has.
pub fn has_media(item: &Item) -> bool {
    item.parent.is_none()
        && matches!(item.kind, ItemKind::User { .. } | ItemKind::Assistant { .. })
        && item.media.iter().any(|media| !media.file)
}

fn shows(row: &Row, id: &str) -> bool {
    match &row.kind {
        RowKind::Media { media, .. } => media == id,
        RowKind::User { attachments, .. } => attachments.iter().any(|attached| attached.media.as_deref() == Some(id)),
        _ => false,
    }
}

fn shown(item: &Item, row: String, media: &Media) -> Shown {
    Shown {
        media: media.id.clone(),
        row,
        item: item.id.clone(),
        name: file_name(&media.src).to_string(),
        video: media.video,
        poster: media.poster.clone(),
        width: media.width,
        height: media.height,
        size: media.size,
        at: item.created_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, seq: u64, mut payload: serde_json::Value) -> Item {
        payload["id"] = id.into();
        payload["seq"] = seq.into();
        payload["rev"] = seq.into();
        payload["created_at"] = (seq as f64).into();
        serde_json::from_value(payload).unwrap()
    }

    fn media(id: &str, src: &str) -> serde_json::Value {
        json!({ "id": id, "src": src, "video": id.ends_with(".mp4"), "size": 10, "width": 4, "height": 3 })
    }

    fn ids(shown: &[Shown]) -> Vec<(&str, &str)> {
        shown.iter().map(|shown| (shown.media.as_str(), shown.row.as_str())).collect()
    }

    #[test]
    fn has_what_was_attached_and_shown_oldest_first_but_not_files() {
        let items = [
            item(
                "u",
                1,
                json!({
                    "type": "user", "text": "Look", "attachments": ["/tmp/a.png", "/tmp/notes.txt"],
                    "media": [media("a.png", "/tmp/a.png"), { "id": "n.txt", "src": "/tmp/notes.txt", "video": false, "file": true, "size": 3 }],
                }),
            ),
            item(
                "r",
                2,
                json!({
                    "type": "assistant",
                    "text": "Here:\n\n![shot](/out/shot.png)\n\nand\n\n![clip](/out/clip.mp4)",
                    "media": [media("s.png", "/out/shot.png"), media("c.mp4", "/out/clip.mp4")],
                }),
            ),
        ];

        let shown = gallery(&items, "/tmp");

        assert_eq!(ids(&shown), [("a.png", "u/0"), ("s.png", "r/1"), ("c.mp4", "r/3")]);
        assert!(shown[2].video);
        assert_eq!((shown[0].name.as_str(), shown[0].at), ("a.png", 1.0));
    }

    #[test]
    fn leaves_out_what_tool_calls_showed_their_agent() {
        let screenshot = item(
            "t",
            1,
            json!({
                "type": "tool", "media": [media("s.png", "/out/shot.png")],
                "call": { "id": "t", "name": "screenshot", "input": "{}", "output": null, "status": "succeeded" },
            }),
        );

        assert!(gallery(&[screenshot], "/tmp").is_empty());
    }

    #[test]
    fn leaves_out_what_agents_it_started_showed() {
        let mut child = item(
            "c",
            1,
            json!({
                "type": "assistant", "text": "![shot](/out/shot.png)", "media": [media("s.png", "/out/shot.png")],
            }),
        );
        child.parent = Some("t".into());

        assert!(gallery(&[child], "/tmp").is_empty());
    }
}
