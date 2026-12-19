//! The account's server groups as the links canvas changes them; `motile_protocol::server_groups`
//! is what they are.

use std::collections::BTreeSet;

pub use motile_protocol::server_groups::{
    GROUP_ICON, SERVER_GROUPS, ServerGroup, icon, joined, kept, label, of_account, pick, together, with_members_linked,
};
use serde_json::Value;

pub fn value(groups: &[ServerGroup]) -> Value {
    serde_json::to_value(groups).unwrap_or(Value::Array(Vec::new()))
}

pub fn group_of<'a>(groups: &'a [ServerGroup], id: &str) -> Option<&'a ServerGroup> {
    groups.iter().find(|group| group.members.iter().any(|member| member == id))
}

/// The links once `next` replaces `before`, with what changed done for every member of the groups
/// at its ends: a link made or cut from a member is made or cut from the others too. A group is one
/// server to the others, so no link joins two members of one group: they command each other as
/// members.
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
/// with the servers outside it, and those between them go, as members command each other.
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
