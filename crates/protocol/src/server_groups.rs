//! The account's server groups: servers alike enough that a new thread may start on any of them.
//! They are kept as a preference, so that every device and server has them. The members of a group
//! command each other as if linked both ways; their links with the servers outside it are their
//! own, which the links canvas keeps alike.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::auth_api::ServerLink;
use crate::wire::Preferences;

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

/// Whether `from` and `to` are two servers of one group, which command each other.
pub fn together(groups: &[ServerGroup], from: &str, to: &str) -> bool {
    let has = |group: &ServerGroup, id: &str| group.members.iter().any(|member| member == id);
    from != to && groups.iter().any(|group| has(group, from) && has(group, to))
}

/// The links with every two servers of one group linked both ways.
pub fn with_members_linked(links: &[ServerLink], groups: &[ServerGroup]) -> Vec<ServerLink> {
    let mut linked = links.to_vec();
    for group in groups {
        for from in &group.members {
            for to in group.members.iter().filter(|to| *to != from) {
                if !linked.iter().any(|link| link.from == *from && link.to == *to) {
                    linked.push(ServerLink { from: from.clone(), to: to.clone() });
                }
            }
        }
    }
    linked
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

/// The group `named` names, by its id or its label, ignoring case.
pub fn named<'a>(groups: &'a [ServerGroup], named: &str, name_of: impl Fn(&str) -> String) -> Option<&'a ServerGroup> {
    let named = named.trim();
    groups
        .iter()
        .find(|group| group.id == named)
        .or_else(|| groups.iter().find(|group| label(group, &name_of).eq_ignore_ascii_case(named)))
}

/// The server of `candidates` a new thread starts on: the one with the fewest threads running, and
/// of two alike, not `last`, the one the group started on before, so that they take turns.
pub fn pick<'a>(candidates: &[(&'a str, usize)], last: Option<&str>) -> Option<&'a str> {
    candidates.iter().min_by_key(|(id, running)| (*running, Some(*id) == last)).map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Preference;
    use serde_json::json;

    fn group(id: &str, members: &[&str]) -> ServerGroup {
        ServerGroup {
            id: id.into(),
            name: String::new(),
            icon: String::new(),
            members: members.iter().map(|id| id.to_string()).collect(),
        }
    }

    #[test]
    fn the_members_of_a_group_command_each_other_both_ways_and_no_one_else() {
        let groups = [group("minis", &["a", "b", "c"])];
        assert!(together(&groups, "a", "b") && together(&groups, "b", "a"));
        assert!(!together(&groups, "a", "a") && !together(&groups, "a", "x"));
        let link = |from: &str, to: &str| ServerLink { from: from.into(), to: to.into() };
        let linked = with_members_linked(&[link("a", "b"), link("x", "a")], &groups);
        let mut pairs: Vec<(&str, &str)> = linked.iter().map(|link| (link.from.as_str(), link.to.as_str())).collect();
        pairs.sort();
        assert_eq!(pairs, [("a", "b"), ("a", "c"), ("b", "a"), ("b", "c"), ("c", "a"), ("c", "b"), ("x", "a")]);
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
    fn a_group_is_named_by_its_id_or_what_it_is_called() {
        let groups = [ServerGroup { name: "Minis".into(), ..group("g1", &["a", "b"]) }, group("g2", &["c", "d"])];
        let name = |id: &str| id.to_string();
        let found = |named_as: &str| named(&groups, named_as, name).map(|group| group.id.as_str());
        assert_eq!(found("g2"), Some("g2"));
        assert_eq!(found("minis"), Some("g1"));
        assert_eq!(found("c & d"), Some("g2"));
        assert_eq!(found("studio"), None);
    }

    #[test]
    fn the_quietest_member_is_picked_and_alike_ones_take_turns() {
        assert_eq!(pick(&[("a", 3), ("b", 1)], None), Some("b"));
        assert_eq!(pick(&[("a", 1), ("b", 1)], Some("a")), Some("b"));
        assert_eq!(pick(&[("a", 1), ("b", 1)], Some("b")), Some("a"));
        assert_eq!(pick(&[], None), None);
    }
}
