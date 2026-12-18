//! The account's server groups: servers alike enough that a new thread may start on any of them.
//! They are kept as a preference, so that every device has them. A group grants nothing: the links
//! of its members are their own, which the links canvas keeps alike.

use std::collections::{BTreeSet, HashSet};

use motile_protocol::wire::Preferences;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SERVER_GROUPS: &str = "servers.groups";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct ServerGroup {
    pub id: String,
    /// Its own name, or empty to be called by its members'.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its icon, one of `SERVER_ICONS`, or empty for `GROUP_ICON`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    pub members: Vec<String>,
}

/// The icon of a group that wasn't given one.
pub const GROUP_ICON: &str = "group";

/// The icon a group is shown with.
pub fn icon(group: &ServerGroup) -> &str {
    if group.icon.is_empty() { GROUP_ICON } else { &group.icon }
}

/// The account's groups of the servers `known` says are its own.
pub fn of_account(account: &Preferences, known: impl Fn(&str) -> bool) -> Vec<ServerGroup> {
    let Some(value) = account.get(SERVER_GROUPS).map(|preference| &preference.value) else { return Vec::new() };
    let groups: Vec<ServerGroup> = serde_json::from_value(value.clone()).unwrap_or_default();
    kept(groups, known)
}

/// The groups with only the servers `known` says are there, each in the first group that names it,
/// and only the groups left with two of them.
pub fn kept(groups: Vec<ServerGroup>, known: impl Fn(&str) -> bool) -> Vec<ServerGroup> {
    let mut placed: HashSet<String> = HashSet::new();
    groups
        .into_iter()
        .filter_map(|group| {
            let mut members: Vec<String> =
                group.members.into_iter().filter(|id| known(id) && !placed.contains(id)).collect();
            members.dedup();
            if members.len() < 2 {
                return None;
            }
            placed.extend(members.iter().cloned());
            Some(ServerGroup { members, ..group })
        })
        .collect()
}

pub fn value(groups: &[ServerGroup]) -> Value {
    serde_json::to_value(groups).unwrap_or(Value::Array(Vec::new()))
}

/// What a group is called: its own name, or its members', "ymini & ymini2".
pub fn label(group: &ServerGroup, name_of: impl Fn(&str) -> String) -> String {
    if !group.name.is_empty() {
        return group.name.clone();
    }
    let names: Vec<String> = group.members.iter().map(|id| name_of(id)).collect();
    joined(&names)
}

/// "a & b", "a, b & c".
pub fn joined(names: &[String]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} & {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

pub fn group_of<'a>(groups: &'a [ServerGroup], id: &str) -> Option<&'a ServerGroup> {
    groups.iter().find(|group| group.members.iter().any(|member| member == id))
}

/// The links once `next` replaces `before`, with what changed done for every member of the groups
/// at its ends: a link made or cut from a member is made or cut from the others too. A group is one
/// server to the others, so no link joins two members of one group.
pub fn spread(
    before: &BTreeSet<(String, String)>,
    next: &BTreeSet<(String, String)>,
    groups: &[ServerGroup],
) -> BTreeSet<(String, String)> {
    let ways = |dir: &(String, String)| -> Vec<(String, String)> {
        let (from, to) = (group_of(groups, &dir.0), group_of(groups, &dir.1));
        let ends =
            |group: Option<&ServerGroup>, id: &String| group.map_or_else(|| vec![id.clone()], |g| g.members.clone());
        let tos = ends(to, &dir.1);
        let mut ways = Vec::new();
        for from in ends(from, &dir.0) {
            ways.extend(tos.iter().filter(|to| **to != from).map(|to| (from.clone(), to.clone())));
        }
        ways
    };
    let removed: BTreeSet<_> = before.difference(next).flat_map(ways).collect();
    let added: BTreeSet<_> = next.difference(before).flat_map(ways).collect();
    before.difference(&removed).cloned().chain(added).filter(|dir| !within(groups, dir)).collect()
}

/// Whether `dir` joins two members of one group.
pub fn within(groups: &[ServerGroup], (from, to): &(String, String)) -> bool {
    group_of(groups, from).is_some_and(|group| group.members.contains(to))
}

/// The links once the servers of `members` become one group: each gets the links any of them has
/// with the servers outside it, and those between them go.
pub fn shared(links: &BTreeSet<(String, String)>, members: &[String]) -> BTreeSet<(String, String)> {
    let inside = |id: &String| members.contains(id);
    let mut next = links.clone();
    for (from, to) in links {
        match (inside(from), inside(to)) {
            (true, false) => next.extend(members.iter().map(|member| (member.clone(), to.clone()))),
            (false, true) => next.extend(members.iter().map(|member| (from.clone(), member.clone()))),
            (true, true) => _ = next.remove(&(from.clone(), to.clone())),
            (false, false) => {}
        }
    }
    next
}

/// The server of `candidates` a new thread starts on: the one with the fewest threads running, and
/// of two alike, not `last`, the one the group started on before, so that they take turns.
pub fn pick<'a>(candidates: &[(&'a str, usize)], last: Option<&str>) -> Option<&'a str> {
    candidates.iter().min_by_key(|(id, running)| (*running, Some(*id) == last)).map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::Preference;
    use serde_json::json;

    fn group(id: &str, members: &[&str]) -> ServerGroup {
        ServerGroup {
            id: id.into(),
            name: String::new(),
            icon: String::new(),
            members: members.iter().map(|id| id.to_string()).collect(),
        }
    }

    fn links(pairs: &[(&str, &str)]) -> BTreeSet<(String, String)> {
        pairs.iter().map(|(from, to)| (from.to_string(), to.to_string())).collect()
    }

    #[test]
    fn a_group_keeps_only_known_servers_each_once_and_needs_two() {
        let account: Preferences = [(
            SERVER_GROUPS.to_string(),
            Preference {
                value: json!([
                    {"id": "minis", "members": ["a", "b", "gone"]},
                    {"id": "taken", "members": ["b", "c"]},
                    {"id": "lone", "members": ["gone", "d"]},
                    {"id": "named", "name": "Cloud", "members": ["c", "d"]},
                ]),
                changed_at: 1.0,
            },
        )]
        .into();
        let groups = of_account(&account, |id| id != "gone");
        assert_eq!(
            groups,
            [group("minis", &["a", "b"]), ServerGroup { name: "Cloud".into(), ..group("named", &["c", "d"]) }]
        );
        assert!(of_account(&Preferences::new(), |_| true).is_empty());
    }

    #[test]
    fn a_group_is_called_by_its_name_or_its_members() {
        let name = |id: &str| format!("mini-{id}");
        assert_eq!(label(&group("g", &["a", "b"]), name), "mini-a & mini-b");
        assert_eq!(label(&group("g", &["a", "b", "c"]), name), "mini-a, mini-b & mini-c");
        assert_eq!(label(&ServerGroup { name: "minis".into(), ..group("g", &["a", "b"]) }, name), "minis");
    }

    #[test]
    fn a_link_made_or_cut_from_a_member_is_made_or_cut_from_every_member() {
        let groups = [group("minis", &["a", "b"])];
        let before = links(&[("s", "a"), ("s", "b")]);
        let made = spread(&before, &links(&[("s", "a"), ("s", "b"), ("a", "x")]), &groups);
        assert_eq!(made, links(&[("s", "a"), ("s", "b"), ("a", "x"), ("b", "x")]));
        let cut = spread(&made, &links(&[("s", "b"), ("a", "x"), ("b", "x")]), &groups);
        assert_eq!(cut, links(&[("a", "x"), ("b", "x")]));
        let between = spread(&before, &links(&[("s", "a"), ("s", "b"), ("a", "b")]), &groups);
        assert_eq!(between, before, "no link joins two members of one group");
    }

    #[test]
    fn a_link_between_two_groups_joins_every_member_of_each() {
        let groups = [group("minis", &["a", "b"]), group("cloud", &["c", "d"])];
        let made = spread(&BTreeSet::new(), &links(&[("a", "c")]), &groups);
        assert_eq!(made, links(&[("a", "c"), ("a", "d"), ("b", "c"), ("b", "d")]));
    }

    #[test]
    fn grouped_servers_share_the_links_any_of_them_had_outside() {
        let before = links(&[("s", "a"), ("b", "x"), ("a", "b")]);
        let members = ["a".to_string(), "b".to_string()];
        assert_eq!(shared(&before, &members), links(&[("s", "a"), ("s", "b"), ("a", "x"), ("b", "x")]));
    }

    #[test]
    fn the_quietest_member_is_picked_and_alike_ones_take_turns() {
        assert_eq!(pick(&[("a", 3), ("b", 1)], None), Some("b"));
        assert_eq!(pick(&[("a", 1), ("b", 1)], Some("a")), Some("b"));
        assert_eq!(pick(&[("a", 1), ("b", 1)], Some("b")), Some("a"));
        assert_eq!(pick(&[], None), None);
    }
}
