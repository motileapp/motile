//! Which of the account's servers command which, as the links canvas shows and changes them, the
//! asks of agents to link their server or move their thread, moving a thread to another server, and
//! opening a thread or a link once the client has it.

use std::time::Duration;

use gpui_kit::*;
use motile_core::api::Command;
use motile_core::server_groups::together;
use motile_core::server_links::{LinksView, linked};
use motile_protocol::auth_api::ServerLink;
use motile_protocol::wire::ServerMap;
use serde_json::Value;

use super::{Selection, Store};
use crate::models::{Server, ThreadInfo};
use crate::transcript::thread_links::{is_well_formed, thread_id_of};

/// How long a launch's link waits for the client to have what it names, as a new window's store
/// takes a moment to.
const LINK_WAIT: Duration = Duration::from_secs(10);

/// A thread the user picked a server to move to, until they say to or not.
#[derive(Clone, PartialEq, Debug)]
pub struct MoveQuestion {
    pub server_id: String,
    pub thread_id: String,
    pub title: String,
    pub from_name: String,
    pub to: String,
    pub to_name: String,
    /// The thread's server already commands `to`, so nothing is linked first.
    pub linked: bool,
    /// The thread has no project, so only its folder's files go with it.
    pub no_project: bool,
}

impl MoveQuestion {
    pub fn question(&self) -> String {
        format!("Move “{}” to {}?", self.title, self.to_name)
    }

    pub fn message(&self) -> String {
        let (from, to) = (&self.from_name, &self.to_name);
        let linking =
            if self.linked { String::new() } else { format!("\n\n{from} and {to} will be connected both ways first.") };
        let moves = if self.no_project {
            "The files in its folder move with it."
        } else {
            "Your commits and uncommitted changes move with it. Ignored files, like .env, stay here."
        };
        format!("{moves}\n\nThe thread stays here too, read-only.{linking}")
    }

    pub fn answer(&self) -> &'static str {
        if self.linked { "Move" } else { "Connect Both Ways and Move" }
    }
}

impl Store {
    pub fn links(&self) -> &LinksView {
        &self.server_links
    }

    pub fn can_link(&self, server_id: &str) -> bool {
        self.server_links.capable.iter().any(|id| id == server_id)
    }

    /// Replaces the account's links with `links`; the old ones come back if the auth server says no.
    pub fn set_server_links(&mut self, links: Vec<ServerLink>) {
        self.ask(Command::SetServerLinks { links }, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Where the servers sit on the canvas. With no server to keep it the canvas keeps it alone,
    /// until one connects.
    pub fn set_server_map(&mut self, map: ServerMap) {
        self.send(Command::SetServerMap { map });
    }

    /// The thread an ask is in, and its server: the side chat's when it is the side chat's.
    pub(super) fn asked_in(&self, approval_id: &str) -> Option<(String, String)> {
        let of_side_chat = self
            .side_chat
            .as_ref()
            .filter(|side_chat| side_chat.activity.approvals.iter().any(|approval| approval.id == approval_id))
            .and_then(|side_chat| self.threads.get(&side_chat.thread_id))
            .filter(|thread| !self.on_removed_server(thread));
        let thread = of_side_chat.or(self.changeable_thread())?;
        Some((thread.server_id.clone(), thread.id.clone()))
    }

    /// Links the agent's server to the one it asks for, `"both"` ways or `"one_way"`, then lets it
    /// go on; without a direction refuses.
    pub fn answer_link(&mut self, approval_id: &str, direction: Option<&str>) {
        let Some((server_id, thread_id)) = self.asked_in(approval_id) else { return };
        let approval_id = approval_id.to_string();
        let direction = direction.map(str::to_string);
        self.ask(Command::AnswerLink { server_id, thread_id, approval_id, direction }, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// Lets the agent move its thread, linking the servers both ways first when they aren't.
    pub fn answer_move(&mut self, approval_id: &str, allow: bool) {
        let Some((server_id, thread_id)) = self.asked_in(approval_id) else { return };
        let approval_id = approval_id.to_string();
        self.ask(Command::AnswerMove { server_id, thread_id, approval_id, allow }, |store, result, _| {
            if let Err(error) = result {
                store.fail(error);
            }
        });
    }

    /// The servers a thread can move to: the account's others that can link, its own too.
    pub fn move_targets(&self, thread: &ThreadInfo) -> Vec<Server> {
        if !self.can_move(thread) {
            return Vec::new();
        }
        let others = self.live_servers().filter(|server| server.id != thread.server_id);
        others.filter(|server| self.can_link(&server.id)).cloned().collect()
    }

    /// A thread of a server that links, which isn't kept here to read only.
    pub fn can_move(&self, thread: &ThreadInfo) -> bool {
        !thread.read_only
            && !thread.deleting
            && !self.on_removed_server(thread)
            && thread.parent_id().is_none()
            && self.can_link(&thread.server_id)
    }

    /// Asks the user whether to move the thread to the server `to`, which must be online.
    pub fn ask_to_move(&mut self, thread_id: &str, to: &str) {
        if !self.server(Some(to)).is_some_and(Server::connected) {
            return;
        }
        let Some(thread) = self.threads.get(thread_id) else { return };
        let name =
            |id: &str| self.server(Some(id)).map_or_else(|| "another server".to_string(), |s| s.short_name.clone());
        self.moving = Some(MoveQuestion {
            server_id: thread.server_id.clone(),
            thread_id: thread.id.clone(),
            title: thread.title.clone(),
            from_name: name(&thread.server_id),
            to: to.to_string(),
            to_name: name(to),
            linked: linked(&self.server_links.links, &thread.server_id, to)
                || together(&self.server_links.groups, &thread.server_id, to),
            no_project: self.project(Some(&thread.project_id)).is_some_and(|project| project.no_project),
        });
    }

    /// Moves the thread the user said to, then opens it where it goes on.
    pub fn move_to_server(&mut self, question: MoveQuestion) {
        let MoveQuestion { server_id, thread_id, to, to_name, .. } = question;
        if !self.server(Some(&to)).is_some_and(Server::connected) {
            return self.fail(format!("{to_name} is offline. A thread moves only to a server that is online."));
        }
        let command = Command::MoveThread { server_id, thread_id, to: to.clone() };
        self.ask(command, move |store, result, cx| match result {
            Ok(value) => {
                let Some(moved) = value.get("thread_id").and_then(Value::as_str) else { return };
                store.open_thread_on(&to, moved, cx);
            }
            Err(error) => store.fail(error),
        });
    }

    /// Opens a thread of another server, now or once the client has it.
    pub fn open_thread_on(&mut self, server_id: &str, thread_id: &str, cx: &mut Context<Self>) {
        if self.threads.get(thread_id).is_some_and(|thread| thread.server_id == server_id) {
            self.opening = None;
            self.select(Selection::Thread(thread_id.to_string()), cx);
            return;
        }
        self.opening = Some((server_id.to_string(), thread_id.to_string()));
    }

    /// Opens the thread that was waited for, once it is here.
    pub(super) fn open_awaited(&mut self, cx: &mut Context<Self>) {
        let Some((server_id, thread_id)) = self.opening.clone() else { return };
        if self.threads.get(&thread_id).is_some_and(|thread| thread.server_id == server_id) {
            self.open_thread_on(&server_id, &thread_id, cx);
        }
    }

    /// Opens a launch's link now, or once the client has what it names. After `LINK_WAIT` it says
    /// it isn't on any of the account's servers.
    pub fn open_link_when_known(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.knows_link(url) || !is_well_formed(url) {
            self.pending_link = None;
            return self.open_link(url, cx);
        }
        let gives_up = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINK_WAIT).await;
            let _ = this.update(cx, |store, cx| {
                let Some((url, _)) = store.pending_link.take() else { return };
                store.open_link(&url, cx);
                cx.notify();
            });
        });
        self.pending_link = Some((url.to_string(), gives_up));
    }

    /// Opens the launch's link that waited, once the client has what it names.
    pub(super) fn open_pending_link(&mut self, cx: &mut Context<Self>) {
        let Some((url, _)) = &self.pending_link else { return };
        if !self.knows_link(url) {
            return;
        }
        let Some((url, _)) = self.pending_link.take() else { return };
        self.open_link(&url, cx);
    }

    fn knows_link(&self, url: &str) -> bool {
        thread_id_of(url, self).is_some_and(|thread_id| self.threads.contains_key(&thread_id))
    }
}
