//! A server's group chats as the sidebar shows them: the user and two or more bots in one chat.

use std::collections::HashMap;

use motile_protocol::wire::{Bot, GroupChat};
use serde::Serialize;

use super::{BotSection, FaceDrawing, drawing};

/// A member of a group chat, with its face, for the overlapped faces and @mention completion.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MemberView {
    pub bot_id: String,
    pub name: String,
    pub drawing: FaceDrawing,
    /// The colour token its face is drawn in, as `bot-blue`.
    pub color: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct GroupView {
    #[serde(flatten)]
    pub group: GroupChat,
    pub server_id: String,
    /// Its members that are still bots of the server, in the order they answer.
    pub faces: Vec<MemberView>,
    pub section: BotSection,
    /// It waits for the user: an approval, a question or a system dialog.
    pub needs_you: bool,
    /// A member's turn ended since the user last looked at the chat on this device.
    pub unread: bool,
    /// The second line of its card: who said what last, as "Scout: All green.", or "" before anyone has.
    pub preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_at: Option<f64>,
    /// What its header says under its title: who answers now, its members' names when the user
    /// named it, or else how many they are, "2 bots".
    pub subtitle: String,
    /// The member whose turn runs, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaking_name: Option<String>,
    /// Its server is out of reach: this is how the group chat was when the client last reached it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub out_of_reach: bool,
}

pub fn view(
    server_id: &str,
    group: &GroupChat,
    bots: &HashMap<String, Bot>,
    seen_at: Option<f64>,
    out_of_reach: bool,
) -> GroupView {
    let faces: Vec<MemberView> = group
        .members
        .iter()
        .filter_map(|bot_id| bots.get(bot_id))
        .map(|bot| MemberView {
            bot_id: bot.id.clone(),
            name: bot.name.clone(),
            drawing: drawing(bot.face.shape),
            color: bot.face.color.token(),
        })
        .collect();
    let needs_you = group.needs_approval || group.asking.is_some() || !group.dialogs.is_empty();
    let works = group.running && !needs_you && !out_of_reach;
    let section = match () {
        _ if group.asleep_at.is_some() => BotSection::Asleep,
        _ if works => BotSection::Working,
        _ => BotSection::Active,
    };
    let unread = !group.running && matches!((group.turn_ended_at, seen_at), (Some(at), Some(seen)) if at > seen);
    let preview = group.latest.as_ref().map(|latest| format!("{}: {}", latest.name, latest.text)).unwrap_or_default();
    let speaking = group.speaking.as_deref().filter(|_| group.running);
    let speaking_name = speaking.and_then(|bot_id| bots.get(bot_id)).map(|bot| bot.name.clone());
    let subtitle = match (&speaking_name, group.titled, faces.len()) {
        (Some(name), ..) => format!("{name} is answering"),
        (None, true, _) => names(&faces),
        (None, false, 1) => "1 bot".to_string(),
        (None, false, count) => format!("{count} bots"),
    };
    GroupView {
        group: group.clone(),
        server_id: server_id.to_string(),
        faces,
        section,
        needs_you,
        unread,
        preview,
        last_at: group.latest.as_ref().map(|latest| latest.at),
        subtitle,
        speaking_name,
        out_of_reach,
    }
}

/// "Scout", "Scout and Ledger", "Scout, Ledger and Nap".
fn names(faces: &[MemberView]) -> String {
    let names: Vec<&str> = faces.iter().map(|face| face.name.as_str()).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::{Access, Agent, BotColor, BotFace, BotShape, GroupMessage};

    fn bot(id: &str, name: &str, shape: BotShape, color: BotColor) -> Bot {
        Bot {
            id: id.into(),
            chat_id: format!("{id}-chat"),
            name: name.into(),
            description: String::new(),
            face: BotFace { shape, color },
            time_zone: "UTC".into(),
            home: String::new(),
            agent: Agent::Claude,
            agent_account: String::new(),
            model: None,
            effort: None,
            access: Access::Auto,
            created_at: 1.0,
            updated_at: 1.0,
            asleep_at: None,
            muted: false,
            position: 1.0,
            working_position: 1.0,
            running: false,
            monitoring: false,
            needs_approval: false,
            asking: None,
            turn_ended_at: None,
            last_run: None,
            interruption: None,
            dialogs: Vec::new(),
            goal: None,
            latest: None,
            rev: 1,
            routines: Vec::new(),
            running_routine: None,
            pages: Vec::new(),
            own_screen: false,
            holds_screen: false,
            agents: 0,
            memory_changed_at: 0.0,
        }
    }

    fn bots() -> HashMap<String, Bot> {
        [bot("s", "Scout", BotShape::Circle, BotColor::Blue), bot("l", "Ledger", BotShape::Square, BotColor::Amber)]
            .into_iter()
            .map(|bot| (bot.id.clone(), bot))
            .collect()
    }

    fn group() -> GroupChat {
        GroupChat {
            id: "g".into(),
            chat_id: "c".into(),
            title: "Scout & Ledger".into(),
            titled: false,
            members: vec!["s".into(), "l".into(), "gone".into()],
            created_at: 1.0,
            updated_at: 1.0,
            asleep_at: None,
            muted: false,
            position: 1.0,
            working_position: 1.0,
            running: false,
            speaking: None,
            needs_approval: false,
            asking: None,
            turn_ended_at: Some(10.0),
            interruption: None,
            dialogs: Vec::new(),
            latest: Some(GroupMessage {
                text: "Two are due.".into(),
                at: 9.0,
                bot_id: "l".into(),
                name: "Ledger".into(),
            }),
            rev: 1,
            closed: false,
        }
    }

    #[test]
    fn a_group_chat_shows_its_members_faces_in_order_and_who_said_what_last() {
        let shown = view("srv", &group(), &bots(), Some(5.0), false);
        let faces: Vec<(&str, &str)> = shown.faces.iter().map(|face| (face.name.as_str(), face.color)).collect();
        assert_eq!(faces, [("Scout", "bot-blue"), ("Ledger", "bot-amber")], "a deleted bot leaves no face");
        assert_eq!((shown.preview.as_str(), shown.last_at), ("Ledger: Two are due.", Some(9.0)));
        assert!(shown.unread);
        assert!(!view("srv", &group(), &bots(), Some(15.0), false).unread);
        let quiet = view("srv", &GroupChat { latest: None, ..group() }, &bots(), None, false);
        assert_eq!(quiet.preview, "");
        assert_eq!(shown.subtitle, "2 bots");
        let named = view("srv", &GroupChat { titled: true, ..group() }, &bots(), None, false);
        assert_eq!(named.subtitle, "Scout and Ledger");
    }

    #[test]
    fn a_group_chat_works_while_a_member_answers_and_names_it() {
        let answering = GroupChat { running: true, speaking: Some("s".into()), ..group() };
        let shown = view("srv", &answering, &bots(), None, false);
        assert_eq!(
            (shown.section, shown.speaking_name.as_deref(), shown.unread),
            (BotSection::Working, Some("Scout"), false)
        );
        assert_eq!(shown.subtitle, "Scout is answering");
        let asks = GroupChat { needs_approval: true, ..answering.clone() };
        assert_eq!(view("srv", &asks, &bots(), None, false).section, BotSection::Active);
        assert!(view("srv", &asks, &bots(), None, false).needs_you);
        let asleep = GroupChat { asleep_at: Some(2.0), ..group() };
        assert_eq!(view("srv", &asleep, &bots(), None, false).section, BotSection::Asleep);
        let json = serde_json::to_value(view("srv", &group(), &bots(), None, false)).unwrap();
        assert_eq!((json["id"].as_str(), json["faces"][1]["bot_id"].as_str()), (Some("g"), Some("l")));
    }
}
