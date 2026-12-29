//! The threads of each part of the sidebar, each in the order it lists them. They leave out the
//! threads agents started, on this server or another, which their parents show. The bots' and the
//! group chats' chats are among them, the awake ones and the sleeping ones on lists of their own.

use motile_core::api::Section;

use crate::models::ThreadInfo;

/// The ids of the threads listed after the one with `id`.
pub(super) fn following(id: &str, listed: &[ThreadInfo]) -> Vec<String> {
    listed.iter().skip_while(|thread| thread.id != id).skip(1).map(|thread| thread.id.clone()).collect()
}

#[derive(Default)]
pub(super) struct ThreadLists {
    pub bots: Vec<ThreadInfo>,
    pub active: Vec<ThreadInfo>,
    pub working: Vec<ThreadInfo>,
    pub snoozed: Vec<ThreadInfo>,
    pub archived: Vec<ThreadInfo>,
    pub sleeping: Vec<ThreadInfo>,
}

impl ThreadLists {
    pub fn of<'a>(threads: impl Iterator<Item = &'a ThreadInfo>) -> Self {
        let mut listed: Vec<ThreadInfo> = threads.filter(|thread| thread.in_sidebar()).cloned().collect();
        listed.sort_by(ThreadInfo::listed_order);
        let of = |section: Section| {
            listed
                .iter()
                .filter(|thread| !on_bots_shelf(thread) && thread.asleep.is_none() && thread.section == section)
                .cloned()
                .collect()
        };
        Self {
            bots: listed.iter().filter(|thread| on_bots_shelf(thread)).cloned().collect(),
            active: of(Section::Active),
            working: of(Section::Working),
            snoozed: of(Section::Snoozed),
            archived: of(Section::Archived),
            sleeping: listed.iter().filter(|thread| thread.asleep.is_some()).cloned().collect(),
        }
    }

    /// Moves a thread in its list only when its place there changed. A thread that gains a parent
    /// leaves the lists.
    pub fn change(&mut self, before: Option<&ThreadInfo>, thread: Option<&ThreadInfo>) {
        let before = before.filter(|before| before.in_sidebar());
        let thread = thread.filter(|thread| thread.in_sidebar());
        if let (Some(before), Some(thread)) = (before, thread)
            && before.section == thread.section
            && before.asleep.is_some() == thread.asleep.is_some()
            && before.listed_at() == thread.listed_at()
        {
            let list = self.list_mut(thread);
            if let Some(index) = index_of(list, before) {
                list[index] = thread.clone();
            }
            return;
        }
        if let Some(before) = before {
            let list = self.list_mut(before);
            if let Some(index) = index_of(list, before) {
                list.remove(index);
            }
        }
        if let Some(thread) = thread {
            let list = self.list_mut(thread);
            let place = place_of(list, thread);
            list.insert(place, thread.clone());
        }
    }

    fn list_mut(&mut self, thread: &ThreadInfo) -> &mut Vec<ThreadInfo> {
        if thread.asleep.is_some() {
            return &mut self.sleeping;
        }
        if on_bots_shelf(thread) {
            return &mut self.bots;
        }
        match thread.section {
            Section::Active => &mut self.active,
            Section::Working => &mut self.working,
            Section::Snoozed => &mut self.snoozed,
            Section::Archived => &mut self.archived,
        }
    }
}

/// An awake bot's or group chat's chat, which the Bots shelf above the threads lists.
pub(super) fn on_bots_shelf(thread: &ThreadInfo) -> bool {
    thread.asleep.is_none() && thread.section == Section::Active && thread.is_chat()
}

/// Where the thread is, or would go, in a list in the sidebar's order.
fn place_of(list: &[ThreadInfo], thread: &ThreadInfo) -> usize {
    list.partition_point(|listed| ThreadInfo::listed_order(listed, thread).is_lt())
}

fn index_of(list: &[ThreadInfo], thread: &ThreadInfo) -> Option<usize> {
    let place = place_of(list, thread);
    (list.get(place)?.id == thread.id).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::ThreadParent;

    fn thread(id: &str, position: f64) -> ThreadInfo {
        let value = serde_json::json!({
            "id": id, "title": "", "project_id": "", "cwd": "", "agent": "claude", "model": null,
            "effort": null, "access": "full", "created_at": 1.0, "updated_at": 1.0, "done_at": null,
            "position": position, "running": false, "needs_approval": false, "turn_ended_at": null, "rev": 0,
        });
        ThreadInfo {
            thread: serde_json::from_value(value).unwrap(),
            pick: None,
            server_id: "ymini".into(),
            unread: false,
            woke: false,
            section: Section::Active,
            deleting: false,
            children: None,
            moved: None,
            moving_to: None,
            read_only: false,
            out_of_reach: false,
            forks: false,
            merges_into: None,
            goal_shown: None,
            asleep: None,
        }
    }

    fn started_by(mut thread: ThreadInfo, server: Option<&str>) -> ThreadInfo {
        let parent =
            ThreadParent { thread_id: "parent".into(), server: server.map(str::to_string), tool_id: None, side: false };
        thread.thread.parent = Some(parent);
        thread
    }

    fn ids(list: &[ThreadInfo]) -> Vec<&str> {
        list.iter().map(|thread| thread.id.as_str()).collect()
    }

    #[test]
    fn the_threads_after_one_never_go_back_to_the_top() {
        let listed = [thread("first", 3.), thread("second", 2.), thread("third", 1.)];
        assert_eq!(following("first", &listed), ["second", "third"]);
        assert!(following("third", &listed).is_empty());
        assert!(following("archived", &listed).is_empty());
    }

    #[test]
    fn threads_agents_started_are_left_out_wherever_their_parent_is() {
        let threads =
            [thread("mine", 3.), started_by(thread("here", 2.), None), started_by(thread("there", 1.), Some("ymini2"))];
        let lists = ThreadLists::of(threads.iter());
        assert_eq!(ids(&lists.active), ["mine"]);
    }

    #[test]
    fn a_listed_thread_that_gains_a_parent_leaves_the_list() {
        let (first, second) = (thread("first", 2.), thread("second", 1.));
        let mut lists = ThreadLists::of([&first, &second].into_iter());
        let started = started_by(second.clone(), Some("ymini2"));
        lists.change(Some(&second), Some(&started));
        assert_eq!(ids(&lists.active), ["first"]);

        let moved = ThreadInfo { thread: started.thread.clone(), section: Section::Archived, ..started.clone() };
        lists.change(Some(&started), Some(&moved));
        assert_eq!(ids(&lists.active), ["first"]);
        assert!(lists.archived.is_empty());
    }

    #[test]
    fn a_thread_that_arrives_with_a_parent_on_another_server_is_never_listed() {
        let mut lists = ThreadLists::default();
        let started = started_by(thread("there", 1.), Some("ymini2"));
        lists.change(None, Some(&started));
        assert!(lists.active.is_empty());
        lists.change(Some(&started), None);
        assert!(lists.active.is_empty());
    }

    #[test]
    fn awake_bots_and_group_chats_have_a_list_of_their_own_until_they_work() {
        let chat = |id: &str, project: &str, position| {
            let mut chat = thread(id, position);
            chat.thread.project_id = project.into();
            chat
        };
        let (bot, listed, group) = (chat("bot", "bot:b", 3.), thread("thread", 2.), chat("group", "group:g", 1.));
        let mut lists = ThreadLists::of([&bot, &listed, &group].into_iter());
        assert_eq!(ids(&lists.bots), ["bot", "group"]);
        assert_eq!(ids(&lists.active), ["thread"]);

        let working = ThreadInfo { section: Section::Working, ..bot.clone() };
        lists.change(Some(&bot), Some(&working));
        assert_eq!(ids(&lists.bots), ["group"]);
        assert_eq!(ids(&lists.working), ["bot"]);
        lists.change(Some(&working), Some(&bot));
        assert_eq!(ids(&lists.bots), ["bot", "group"]);
        assert!(lists.working.is_empty());
    }

    #[test]
    fn a_chat_that_falls_asleep_moves_to_the_sleeping_list_by_when_it_slept() {
        let (listed, chat) = (thread("thread", 2.), thread("chat", 3.));
        let mut lists = ThreadLists::of([&listed, &chat].into_iter());
        assert_eq!(ids(&lists.active), ["chat", "thread"]);
        let asleep = ThreadInfo { asleep: Some(5.), ..chat.clone() };
        lists.change(Some(&chat), Some(&asleep));
        assert_eq!(ids(&lists.active), ["thread"]);
        assert_eq!(ids(&lists.sleeping), ["chat"]);

        let earlier = ThreadInfo { asleep: Some(1.), ..thread("earlier", 1.) };
        lists.change(None, Some(&earlier));
        assert_eq!(ids(&lists.sleeping), ["chat", "earlier"]);
        lists.change(Some(&asleep), Some(&chat));
        assert_eq!(ids(&lists.active), ["chat", "thread"]);
        assert_eq!(ids(&lists.sleeping), ["earlier"]);
    }
}
