//! The servers a message names: the `@` menu writes them, and the composer and the transcript show
//! them as chips with the server's icon, which open its card.

use motile_protocol::auth_api::DEFAULT_SERVER_ICON;
use motile_protocol::server_mentions::Mention;
use serde::{Deserialize, Serialize};

use crate::model_search;
use crate::render::markdown::utf16_len;
use crate::render::rows::{ChipServer, SkillChip};

/// The most servers the `@` menu lists.
const SERVERS_LISTED: usize = 4;

/// One of the account's servers, which names its mentions' chips.
#[derive(Clone, PartialEq, Debug)]
pub struct KnownServer {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// Its system, as "macOS 27.2", which the `@` menu says it runs; empty until it says.
    pub os: String,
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
            icon: DEFAULT_SERVER_ICON.to_string(),
            written: text[mention.range.clone()].to_string(),
        }),
    }
}

/// Labels the servers' chips with their names and icons now. Returns whether one changed.
pub fn name(chips: &mut [SkillChip], servers: &[KnownServer]) -> bool {
    let mut changed = false;
    for chip in chips {
        let Some(server) = &mut chip.server else { continue };
        let Some(known) = servers.iter().find(|known| known.id == server.id) else { continue };
        if chip.label != known.name || server.icon != known.icon {
            chip.label = known.name.clone();
            server.icon = known.icon.clone();
            changed = true;
        }
    }
    changed
}

/// A server the `@` menu offers, and what picking it writes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MenuServer {
    pub id: String,
    pub icon: String,
    pub written: String,
}

/// The servers whose names fit `query`, what follows the `@`, as many as the menu lists. Nothing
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
        KnownServer { id: id.into(), name: name.into(), icon: icon.into(), os: String::new() }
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
