//! The servers and the server groups a message names: the `@` menu writes them, and the composer
//! and the transcript show them as chips with the server's or the group's icon, which open its card.

use motile_protocol::auth_api::DEFAULT_SERVER_ICON;
use motile_protocol::server_groups::GROUP_ICON;
use motile_protocol::server_mentions::{self as mentions, Mention};
use serde::{Deserialize, Serialize};

use crate::model_search;
use crate::render::markdown::utf16_len;
use crate::render::rows::{ChipServer, SkillChip};

/// The most servers the `@` menu lists.
const SERVERS_LISTED: usize = 4;

/// One of the account's servers or server groups, which names its mentions' chips.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct KnownServer {
    /// The server's key, or the group's id.
    pub id: String,
    pub name: String,
    pub icon: String,
    /// What the `@` menu says of it: a server's system, as "macOS 27.2", empty until it says, or a
    /// group's members.
    pub about: String,
    pub group: bool,
}

impl KnownServer {
    /// What a message writes to name it.
    pub fn written(&self) -> String {
        match self.group {
            true => mentions::written_group(&self.id, &self.name),
            false => mentions::written(&self.id, &self.name),
        }
    }
}

/// The server's chip at `range`, by the name the text writes until it is named.
pub fn chip(text: &str, mention: &Mention<'_>) -> SkillChip {
    SkillChip {
        start: utf16_len(&text[..mention.range.start]),
        len: utf16_len(&text[mention.range.clone()]),
        name: mention.key.to_string(),
        label: mention.name.to_string(),
        command: false,
        thread: None,
        file: None,
        quote: None,
        member: None,
        model: None,
        server: Some(ChipServer {
            id: mention.key.to_string(),
            icon: if mention.group { GROUP_ICON } else { DEFAULT_SERVER_ICON }.to_string(),
            written: text[mention.range.clone()].to_string(),
            group: mention.group,
        }),
        attachment: None,
    }
}

/// Labels the servers' chips with their names and icons now. Returns whether one changed.
pub fn name(chips: &mut [SkillChip], servers: &[KnownServer]) -> bool {
    let mut changed = false;
    for chip in chips {
        let Some(server) = &mut chip.server else { continue };
        let Some(known) = servers.iter().find(|known| known.id == server.id && known.group == server.group) else {
            continue;
        };
        if chip.label != known.name || server.icon != known.icon {
            chip.label = known.name.clone();
            server.icon = known.icon.clone();
            changed = true;
        }
    }
    changed
}

/// A server or a server group the `@` menu offers, and what picking it writes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MenuServer {
    pub id: String,
    pub icon: String,
    pub written: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
}

/// The servers and the groups whose names fit `query`, what follows the `@`, as many as the menu lists. Nothing
/// typed fits none, which leaves the menu to the threads.
pub fn fitting<'a>(query: &str, servers: &'a [KnownServer]) -> Vec<&'a KnownServer> {
    let words = model_search::words(query);
    if words.is_empty() {
        return Vec::new();
    }
    servers.iter().filter(|server| model_search::matches(&words, &[&server.name])).take(SERVERS_LISTED).collect()
}

#[cfg(test)]
mod tests {
    use motile_protocol::server_mentions::mentions;

    use super::*;

    fn known(id: &str, name: &str, icon: &str) -> KnownServer {
        KnownServer { id: id.into(), name: name.into(), icon: icon.into(), ..KnownServer::default() }
    }

    #[test]
    fn its_chip_takes_the_server_s_name_and_icon_or_keeps_what_the_text_writes() {
        let text = "run it on [studio](motile://server/ab12) and [old](motile://server/ff00)";
        let mut chips: Vec<SkillChip> = mentions(text).iter().map(|mention| chip(text, mention)).collect();
        assert_eq!((chips[0].start, chips[0].len), (10, 30));
        assert!(name(&mut chips, &[known("ab12", "Studio", "mac-studio")]));
        let shown: Vec<(&str, &str)> =
            chips.iter().map(|chip| (chip.label.as_str(), chip.server.as_ref().unwrap().icon.as_str())).collect();
        assert_eq!(shown, [("Studio", "mac-studio"), ("old", "server")]);
        assert!(!name(&mut chips, &[known("ab12", "Studio", "mac-studio")]));
    }

    #[test]
    fn a_group_s_chip_takes_the_group_s_name_and_icon_not_a_server_s() {
        let text = "run it on [Minis](motile://server-group/g-1)";
        let mut chips: Vec<SkillChip> = mentions(text).iter().map(|mention| chip(text, mention)).collect();
        let shown = |chips: &[SkillChip]| {
            let server = chips[0].server.as_ref().unwrap();
            (chips[0].label.clone(), server.icon.clone(), server.group)
        };
        assert_eq!(shown(&chips), ("Minis".to_string(), "group".to_string(), true));
        assert!(!name(&mut chips, &[known("g-1", "A server", "pc-case")]));
        let group = KnownServer { group: true, ..known("g-1", "Mac minis", "mac-mini") };
        assert!(name(&mut chips, &[group]));
        assert_eq!(shown(&chips), ("Mac minis".to_string(), "mac-mini".to_string(), true));
    }

    #[test]
    fn the_menu_offers_the_servers_whose_names_fit_once_something_is_typed() {
        let servers = [known("a", "studio", "mac-studio"), known("b", "Build box", "pc-case")];
        let ids =
            |query: &str| fitting(query, &servers).into_iter().map(|server| server.id.as_str()).collect::<Vec<_>>();
        assert!(ids("").is_empty());
        assert_eq!(ids("st"), ["a"]);
        assert_eq!(ids("box"), ["b"]);
        assert!(ids("laptop").is_empty());
    }
}
