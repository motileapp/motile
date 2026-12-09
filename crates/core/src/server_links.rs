//! Which of the account's servers command which, as the links canvas shows them: the links from the
//! auth server, where the servers sit, and what their agents do over each link now.

use std::collections::{BTreeMap, HashSet};

use motile_protocol::LINKS_PROTOCOL;
use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::{Machine, Request, ServerInfo, ServerMap};
use serde::Serialize;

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

pub fn view<'a>(links: &[ServerLink], servers: impl Iterator<Item = Known<'a>> + Clone) -> LinksView {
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

        let view = view(&links, servers.into_iter());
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
