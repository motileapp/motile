use std::collections::HashMap;

use motile_protocol::wire::{Item, Media};
use serde::{Deserialize, Serialize};

use crate::render::rows::{file_name, rendered};

/// An image or a video of a thread, as its Media tab shows it: one the user attached, one a reply
/// showed or one the agent sent along the way. What tool calls showed their agent is left out.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Shown {
    /// Its own in the thread, whatever is shown before it: its item's id, its file's and, when the
    /// item shows the file more than once, which of them it is.
    pub id: String,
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

/// The item's `shown_media`, which the server counts too, each with the row that shows it.
pub fn of_item(item: &Item, cwd: &str) -> Vec<Shown> {
    if !has_media(item) {
        return Vec::new();
    }
    let rows = rendered(item, cwd);
    let row_of = |media: &Media| {
        let row = rows.iter().find(|row| row.shows_picture(&media.id)).or(rows.first());
        row.map_or_else(|| item.id.clone(), |row| row.id.clone())
    };
    let mut times: HashMap<&str, usize> = HashMap::new();
    item.shown_media()
        .map(|media| {
            let before = times.entry(&media.id).or_default();
            *before += 1;
            let id = match before {
                1 => format!("{}/{}", item.id, media.id),
                time => format!("{}/{}/{time}", item.id, media.id),
            };
            shown(item, id, row_of(media), media)
        })
        .collect()
}

/// Whether the item shows an image or a video the gallery has.
pub fn has_media(item: &Item) -> bool {
    item.shown_media().next().is_some()
}

fn shown(item: &Item, id: String, row: String, media: &Media) -> Shown {
    Shown {
        id,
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
    use motile_protocol::wire::SEND_TO_USER_TOOL;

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
    fn the_same_file_shown_twice_has_two_ids() {
        let twice = item(
            "r",
            1,
            json!({
                "type": "assistant", "text": "![one](/a.png)\n\n![other](/a.png)",
                "media": [media("a.png", "/a.png"), media("a.png", "/a.png")],
            }),
        );

        let ids: Vec<String> = gallery(&[twice], "/tmp").into_iter().map(|shown| shown.id).collect();

        assert_eq!(ids, ["r/a.png", "r/a.png/2"]);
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
    fn has_what_the_agent_sent_the_user_along_the_way_unless_it_failed() {
        let sent = |status: &str| {
            let input = json!({ "message": "The page:\n\n![one](/out/one.png)\n\n![two](/out/two.png)" }).to_string();
            item(
                "t",
                1,
                json!({
                    "type": "tool", "media": [media("1.png", "/out/one.png"), media("2.png", "/out/two.png")],
                    "call": { "id": "t", "name": SEND_TO_USER_TOOL, "input": input, "output": null, "status": status },
                }),
            )
        };

        assert_eq!(ids(&gallery(&[sent("succeeded")], "/tmp")), [("1.png", "t/1"), ("2.png", "t/2")]);
        assert!(gallery(&[sent("failed")], "/tmp").is_empty());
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
