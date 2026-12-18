//! The account's server groups as a new thread starts from one: on the member that has its project
//! and runs the fewest threads. The group picked last for a project is the next draft's.

use gpui_kit::*;
use motile_core::server_groups::{self, SERVER_GROUPS, ServerGroup};

use super::{Store, preferences};
use crate::models::{Project, Server, ThreadInfo};

impl Store {
    pub fn server_groups(&self) -> &[ServerGroup] {
        &self.server_links.groups
    }

    /// Its own name, or its members', "ymini & ymini2".
    pub fn group_label(&self, group: &ServerGroup) -> String {
        server_groups::label(group, |id| {
            self.server(Some(id)).map(|server| server.short_name.clone()).unwrap_or_default()
        })
    }

    /// Keeps the account's server groups, on every device.
    pub fn set_server_groups(&mut self, groups: &[ServerGroup]) {
        self.set_preference(SERVER_GROUPS, server_groups::value(groups));
    }

    /// The group's copies of the project `key`.
    fn group_copies(&self, key: &str, group: &ServerGroup) -> Vec<&Project> {
        self.copies(key).into_iter().filter(|copy| group.members.contains(&copy.server_id)).collect()
    }

    /// What a thread's server is called, "Minis → studio" when it was started from a group that is
    /// still there.
    pub fn server_label(&self, thread: &ThreadInfo, server: &str) -> String {
        let group =
            thread.server_group.as_ref().and_then(|id| self.server_groups().iter().find(|group| &group.id == id));
        match group {
            Some(group) => format!("{} → {server}", self.group_label(group)),
            None => server.to_string(),
        }
    }

    /// The groups two or more of whose members have the open draft's project.
    pub fn draft_server_groups(&self) -> Vec<&ServerGroup> {
        let Some(project) = self.draft_project() else { return Vec::new() };
        self.server_groups().iter().filter(|group| self.group_copies(&project.key, group).len() >= 2).collect()
    }

    /// The group new threads in the project `key` start from, while two of its members have it.
    pub fn picked_group(&self, key: &str) -> Option<&ServerGroup> {
        let id = self.preferences.string(&preferences::new_server_group(key))?;
        self.server_groups().iter().find(|group| group.id == id && self.group_copies(key, group).len() >= 2)
    }

    /// The group the open draft starts from.
    pub fn draft_server_group(&self) -> Option<&ServerGroup> {
        let project = self.draft_project()?;
        self.picked_group(&project.key).filter(|group| group.members.contains(&project.server_id))
    }

    /// The open draft's project, while it is a new thread's and not a bot's.
    fn draft_project(&self) -> Option<&Project> {
        if self.selected_thread().is_some() || self.selected_bot().is_some() {
            return None;
        }
        self.project(self.selected_draft()?.project_id.as_deref())
    }

    /// The threads working or monitoring on the server, and the new ones on their way to it.
    fn running_threads(&self, server_id: &str) -> usize {
        let running = self.threads.values().filter(|thread| thread.server_id == server_id && thread.busy()).count();
        running + self.sending_drafts.values().filter(|sending| sending.server_id == server_id).count()
    }

    /// The group's copy of the project a new thread starts in: on the connected member that runs the
    /// fewest threads.
    pub fn group_copy(&self, group: &ServerGroup, key: &str, staying: Option<&str>) -> Option<&Project> {
        let copies = self.group_copies(key, group);
        let candidates: Vec<Candidate> = copies
            .iter()
            .map(|copy| Candidate {
                server_id: &copy.server_id,
                running: self.running_threads(&copy.server_id),
                connected: self.server(Some(&copy.server_id)).is_some_and(Server::connected),
            })
            .collect();
        let last = self.preferences.string(&preferences::new_server(key));
        let server_id = quietest(&candidates, staying, last.as_deref())?;
        copies.into_iter().find(|copy| copy.server_id == server_id)
    }

    /// Where a draft in the project `project_id` starts when its project's group was picked last.
    pub(super) fn group_placement(&self, project_id: Option<&str>, staying: bool) -> Option<String> {
        let project = self.project(project_id)?;
        let group = self.picked_group(&project.key)?;
        let staying = staying.then_some(project.server_id.as_str());
        Some(self.group_copy(group, &project.key, staying)?.id.clone())
    }

    /// Starts the open draft from the group, and the project's next drafts too.
    pub fn set_new_thread_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.draft_project() else { return };
        let Some(group) = self.server_groups().iter().find(|group| group.id == group_id) else { return };
        let Some(copy) = self.group_copy(group, &project.key, Some(&project.server_id)) else { return };
        let (key, copy) = (project.key.clone(), copy.id.clone());
        self.set_preference(&preferences::new_server_group(&key), group_id);
        self.set_new_thread_project(Some(copy), cx);
    }

    /// Starts the open draft in the copy `copy_id`, and the project's next drafts too, rather than
    /// from a group.
    pub fn set_new_thread_server(&mut self, copy_id: String, cx: &mut Context<Self>) {
        if let Some(key) = self.project(Some(&copy_id)).map(|copy| copy.key.clone()) {
            self.set_preference(&preferences::new_server_group(&key), None::<String>);
        }
        self.set_new_thread_project(Some(copy_id), cx);
    }

    /// Starts the open draft from what ⇧⌘R picks after its server or group, or says there is none.
    pub fn cycle_server(&mut self, cx: &mut Context<Self>) -> bool {
        let copies: Vec<String> = self.draft_project_copies().iter().map(|copy| copy.id.clone()).collect();
        let groups: Vec<String> = self.draft_server_groups().iter().map(|group| group.id.clone()).collect();
        let picked = self.draft_server_group().map(|group| group.id.clone());
        let current = self.selected_draft().and_then(|draft| draft.project_id.clone());
        let Some(next) = next_choice(&copies, &groups, current.as_deref(), picked.as_deref()) else { return false };
        match next {
            Choice::Server(copy_id) => self.set_new_thread_server(copy_id, cx),
            Choice::Group(group_id) => self.set_new_thread_group(&group_id, cx),
        }
        true
    }
}

/// What a draft starts on: one server's copy of its project, or a group.
#[derive(Debug, PartialEq)]
enum Choice {
    Server(String),
    Group(String),
}

/// The choice after the draft's: its project's servers in order, then its groups, then the first
/// server again. `current` is the copy it is on, `picked` the group it starts from.
fn next_choice(copies: &[String], groups: &[String], current: Option<&str>, picked: Option<&str>) -> Option<Choice> {
    let at = match picked {
        Some(picked) => copies.len() + groups.iter().position(|group| group == picked)?,
        None => copies.iter().position(|copy| Some(copy.as_str()) == current)?,
    };
    let next = (at + 1) % (copies.len() + groups.len());
    match copies.get(next) {
        Some(copy) => Some(Choice::Server(copy.clone())),
        None => Some(Choice::Group(groups[next - copies.len()].clone())),
    }
}

/// A member's copy of a project, as a group ranks it.
struct Candidate<'a> {
    server_id: &'a str,
    running: usize,
    connected: bool,
}

/// The server a group's new thread starts on: of the connected members, else of all, the one running
/// the fewest threads; of alike ones, the draft's own server `staying`, then not `last`, the one the
/// project started on before, so that they take turns.
fn quietest<'a>(candidates: &[Candidate<'a>], staying: Option<&str>, last: Option<&str>) -> Option<&'a str> {
    let any_connected = candidates.iter().any(|candidate| candidate.connected);
    candidates
        .iter()
        .filter(|candidate| candidate.connected || !any_connected)
        .min_by_key(|candidate| {
            (candidate.running, Some(candidate.server_id) != staying, Some(candidate.server_id) == last)
        })
        .map(|candidate| candidate.server_id)
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Choice, next_choice, quietest};

    fn member(server_id: &str, running: usize, connected: bool) -> Candidate<'_> {
        Candidate { server_id, running, connected }
    }

    #[test]
    fn a_group_starts_on_its_quietest_connected_member() {
        let members = [member("a", 3, true), member("b", 1, true), member("c", 0, false)];
        assert_eq!(quietest(&members, None, None), Some("b"));
        let offline = [member("a", 3, false), member("b", 1, false)];
        assert_eq!(quietest(&offline, None, None), Some("b"), "with none connected, of all of them");
        assert_eq!(quietest(&[], None, None), None);
    }

    #[test]
    fn cycling_goes_through_the_servers_then_the_groups_then_back() {
        let copies = ["studio".to_string(), "workshop".to_string()];
        let groups = ["minis".to_string()];
        let next = |current, picked| next_choice(&copies, &groups, Some(current), picked);
        assert_eq!(next("studio", None), Some(Choice::Server("workshop".into())));
        assert_eq!(next("workshop", None), Some(Choice::Group("minis".into())));
        assert_eq!(next("workshop", Some("minis")), Some(Choice::Server("studio".into())));
        assert_eq!(next_choice(&copies, &[], Some("workshop"), None), Some(Choice::Server("studio".into())));
        assert_eq!(next_choice(&copies, &groups, Some("garage"), None), None);
    }

    #[test]
    fn alike_members_keep_the_draft_where_it_is_then_take_turns() {
        let alike = [member("a", 1, true), member("b", 1, true)];
        assert_eq!(quietest(&alike, Some("a"), Some("a")), Some("a"));
        assert_eq!(quietest(&alike, None, Some("a")), Some("b"));
        assert_eq!(quietest(&alike, None, Some("b")), Some("a"));
        let busier = [member("a", 2, true), member("b", 1, true)];
        assert_eq!(quietest(&busier, Some("a"), None), Some("b"), "staying never outranks running fewer");
    }
}
