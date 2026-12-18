//! Which of the account's servers command which, as the links canvas shows them: the links from the
//! auth server, where the servers sit, and what their agents do over each link now.

use std::collections::{BTreeMap, HashSet};

use motile_protocol::LINKS_PROTOCOL;
use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::{Machine, Request, ServerInfo, ServerMap};
use serde::Serialize;

use crate::api::{AccessServer, ServerAccess};
use crate::server_groups::ServerGroup;

#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct LinksView {
    pub links: Vec<ServerLink>,
    /// Where the servers sit: the copy changed last, of any server.
    pub map: ServerMap,
    pub activity: Vec<LinkUse>,
    /// The servers that can link, by id: all but the ones known to be older than links.
    pub capable: Vec<String>,
    /// What each server's machine has, by id, as the server last said.
    pub machines: BTreeMap<String, Machine>,
    /// The account's groups of these servers.
    pub groups: Vec<ServerGroup>,
}

/// What the agents of `from` do on `to` now.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct LinkUse {
    pub from: String,
    pub to: String,
    pub agents: u32,
    pub calls: u32,
    pub last_used_at: Option<f64>,
}

/// A server of the account, by its id, and what it said of itself last.
pub type Known<'a> = (&'a str, Option<&'a ServerInfo>);

pub fn can_link(info: &ServerInfo) -> bool {
    info.protocol >= LINKS_PROTOCOL
}

pub fn view<'a>(
    links: &[ServerLink],
    groups: Vec<ServerGroup>,
    servers: impl Iterator<Item = Known<'a>> + Clone,
) -> LinksView {
    let ids: HashSet<&str> = servers.clone().map(|(id, _)| id).collect();
    let infos = servers.clone().filter_map(|(id, info)| Some((id, info?)));
    let activity = infos.clone().flat_map(|(from, info)| {
        info.link_activity.iter().filter(|done| ids.contains(done.server.as_str())).map(move |done| LinkUse {
            from: from.to_string(),
            to: done.server.clone(),
            agents: done.agents,
            calls: done.calls,
            last_used_at: done.last_used_at,
        })
    });
    LinksView {
        links: links
            .iter()
            .filter(|link| ids.contains(link.from.as_str()) && ids.contains(link.to.as_str()))
            .cloned()
            .collect(),
        map: newest_map(infos.clone().map(|(_, info)| info)).unwrap_or_default(),
        activity: activity.collect(),
        capable: servers.filter(|(_, info)| info.is_none_or(can_link)).map(|(id, _)| id.to_string()).collect(),
        machines: infos.clone().filter_map(|(id, info)| Some((id.to_string(), info.machine.clone()?))).collect(),
        groups,
    }
}

/// The account's map: the copy changed last.
pub fn newest_map<'a>(infos: impl Iterator<Item = &'a ServerInfo>) -> Option<ServerMap> {
    infos.filter_map(|info| info.server_map.as_ref()).max_by(|a, b| a.changed_at.total_cmp(&b.changed_at)).cloned()
}

/// Gives a server that keeps an older map the account's, as the request that does it will.
pub fn catch_up(info: &mut ServerInfo, map: &ServerMap) -> Option<Request> {
    let kept = info.server_map.as_mut().filter(|kept| kept.changed_at < map.changed_at)?;
    *kept = map.clone();
    Some(Request::SetServerMap { map: map.clone() })
}

pub fn linked(links: &[ServerLink], from: &str, to: &str) -> bool {
    links.iter().any(|link| link.from == from && link.to == to)
}

/// What `server_id` controls among the `servers`, by key and name: it first, then those it links
/// to by name, and the servers that link to it.
pub fn access(servers: &[(&str, &str, &str)], links: &[ServerLink], server_id: &str) -> ServerAccess {
    let server = |(id, name, icon): &(&str, &str, &str)| AccessServer {
        id: id.to_string(),
        name: name.to_string(),
        icon: icon.to_string(),
        own: *id == server_id,
    };
    let others = |linked: &dyn Fn(&str) -> bool| {
        let mut others: Vec<AccessServer> =
            servers.iter().filter(|(id, ..)| *id != server_id && linked(id)).map(server).collect();
        others.sort_by(|a, b| a.name.cmp(&b.name));
        others
    };
    let own = servers.iter().find(|(id, ..)| *id == server_id).map(server);
    let controls: Vec<AccessServer> = own.into_iter().chain(others(&|id| linked(links, server_id, id))).collect();
    let controlled_by = others(&|id| linked(links, id, server_id));
    let names = |servers: &[AccessServer]| {
        let named = servers.iter().map(|server| match server.own {
            true => format!("{} (its server)", server.name),
            false => server.name.clone(),
        });
        named.collect::<Vec<_>>().join(", ")
    };
    ServerAccess {
        controls_title: "Servers It Controls".to_string(),
        controls_text: names(&controls),
        controlled_by_title: "Servers It's Controlled By".to_string(),
        controlled_by_text: names(&controlled_by),
        controls,
        controlled_by,
    }
}

/// The links with `from` linked to `to`, and back too when `both`.
pub fn with_link(links: &[ServerLink], from: &str, to: &str, both: bool) -> Vec<ServerLink> {
    let mut links = links.to_vec();
    let mut add = |from: &str, to: &str| {
        if !linked(&links, from, to) {
            links.push(ServerLink { from: from.to_string(), to: to.to_string() });
        }
    };
    add(from, to);
    if both {
        add(to, from);
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::LinkActivity;

    #[test]
    fn a_server_controls_itself_then_those_it_links_to_and_is_controlled_by_those_that_link_to_it() {
        let servers = [
            ("s", "studio", "mac-studio"),
            ("w", "workshop", "server"),
            ("l", "lab", "server"),
            ("o", "office", "monitor"),
            ("p", "laptop", "laptop"),
        ];
        let link = |from: &str, to: &str| ServerLink { from: from.into(), to: to.into() };
        let links = [link("s", "w"), link("s", "l"), link("o", "s"), link("p", "s"), link("w", "l")];
        let studio = access(&servers, &links, "s");
        assert_eq!(studio.controls_text, "studio (its server), lab, workshop");
        assert_eq!(studio.controlled_by_title, "Servers It's Controlled By");
        assert_eq!(studio.controlled_by_text, "laptop, office");
        assert_eq!(studio.controls.iter().map(|server| server.own).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(
            studio.controlled_by.iter().map(|server| server.icon.as_str()).collect::<Vec<_>>(),
            ["laptop", "monitor"]
        );
        let lab = access(&servers, &links, "l");
        assert_eq!(
            (lab.controls_text.as_str(), lab.controlled_by_text.as_str()),
            ("lab (its server)", "studio, workshop")
        );
    }

    fn info(protocol: u32, map: Option<ServerMap>, activity: Vec<LinkActivity>) -> ServerInfo {
        let mut info: ServerInfo = serde_json::from_value(serde_json::json!({
            "version": "0.1.0",
            "protocol": protocol,
            "hostname": "vibe",
            "home": "/home/vibe",
            "agents": [],
            "models": [],
        }))
        .unwrap();
        info.server_map = map;
        info.link_activity = activity;
        info
    }

    fn machine() -> Machine {
        Machine { os: "Ubuntu 24.04".into(), cores: 8, memory_total: 16_000_000_000, icon: None }
    }

    fn map(changed_at: f64) -> ServerMap {
        ServerMap { positions: [("a".to_string(), [1.0, 2.0])].into(), changed_at }
    }

    fn link(from: &str, to: &str) -> ServerLink {
        ServerLink { from: from.into(), to: to.into() }
    }

    #[test]
    fn the_view_has_the_newest_map_what_each_server_does_on_the_others_and_who_can_link() {
        let busy = LinkActivity { server: "b".into(), agents: 2, calls: 1, last_used_at: Some(9.0) };
        let on_gone = LinkActivity { server: "gone".into(), agents: 1, calls: 0, last_used_at: None };
        let a = ServerInfo { machine: Some(machine()), ..info(LINKS_PROTOCOL, Some(map(5.0)), vec![busy, on_gone]) };
        let b = info(LINKS_PROTOCOL, Some(map(7.0)), Vec::new());
        let old = info(LINKS_PROTOCOL - 1, None, Vec::new());
        let servers = [("a", Some(&a)), ("b", Some(&b)), ("c", Some(&old)), ("d", None)];
        let links = [link("a", "b"), link("b", "a"), link("a", "gone")];

        let view = view(&links, Vec::new(), servers.into_iter());
        assert_eq!(view.machines, [("a".to_string(), machine())].into(), "from what each server said of its machine");
        assert_eq!(view.links, [link("a", "b"), link("b", "a")]);
        assert_eq!(view.map.changed_at, 7.0);
        assert_eq!(
            view.activity,
            [LinkUse { from: "a".into(), to: "b".into(), agents: 2, calls: 1, last_used_at: Some(9.0) }]
        );
        assert_eq!(view.capable, ["a", "b", "d"], "a server never reached may be linked; one known too old not");
    }

    #[test]
    fn a_server_with_an_older_map_is_given_the_newer_one() {
        let mut lagging = info(LINKS_PROTOCOL, Some(map(5.0)), Vec::new());
        assert!(
            matches!(catch_up(&mut lagging, &map(7.0)), Some(Request::SetServerMap { map }) if map.changed_at == 7.0)
        );
        assert_eq!(lagging.server_map.as_ref().unwrap().changed_at, 7.0);
        assert!(catch_up(&mut lagging, &map(7.0)).is_none());
        assert!(catch_up(&mut info(LINKS_PROTOCOL - 1, None, Vec::new()), &map(7.0)).is_none());
    }

    #[test]
    fn linking_adds_only_the_directions_missing() {
        let one_way = [link("a", "b")];
        assert_eq!(with_link(&one_way, "a", "b", false), one_way);
        assert_eq!(with_link(&one_way, "a", "b", true), [link("a", "b"), link("b", "a")]);
        assert_eq!(with_link(&[], "b", "a", false), [link("b", "a")]);
    }
}
