//! Moving a thread between its server's projects and No project, and making the folder of a thread
//! without a project a project of its own.

use std::path::Path;

use motile_protocol::wire::Request;

use super::Store;
use crate::models::{Project, ThreadInfo};

/// The first protocol whose servers move threads between their projects.
const PROJECT_MOVES_PROTOCOL: u32 = 54;

impl Store {
    /// Whether the thread can move to another project of its server: one of its server's own that
    /// doesn't work in a worktree, on a server new enough.
    pub fn moves_between_projects(&self, thread: &ThreadInfo) -> bool {
        if thread.read_only || thread.deleting || thread.side_chat_of().is_some() || self.on_removed_server(thread) {
            return false;
        }
        let server = self.server(Some(&thread.server_id)).filter(|server| !server.removed);
        if server.is_none_or(|server| server.protocol_version < PROJECT_MOVES_PROTOCOL) {
            return false;
        }
        let Some(project) = self.project(Some(&thread.project_id)) else { return false };
        !project.worktrees.iter().any(|worktree| worktree.path == thread.cwd)
    }

    /// The projects the thread can move to: its server's others, without No project.
    pub fn project_targets(&self, thread: &ThreadInfo) -> Vec<Project> {
        let others = self.projects.iter().filter(|project| project.server_id == thread.server_id);
        others.filter(|project| project.id != thread.project_id).cloned().collect()
    }

    /// Whether the thread works without a project, in a folder of its own that can become a project.
    pub fn turns_into_project(&self, thread: &ThreadInfo) -> bool {
        let Some(project) = self.project(Some(&thread.project_id)).filter(|project| project.no_project) else {
            return false;
        };
        Path::new(&thread.cwd).parent() == Some(Path::new(&project.path))
    }

    /// Moves the idle thread into the project's folder, where its next message runs. Its files stay.
    pub fn move_to_project(&mut self, thread_id: &str, project_id: &str) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let request = Request::MoveToProject { thread_id: thread_id.to_string(), project_id: project_id.to_string() };
        self.request(&thread.server_id.clone(), request);
    }

    /// Moves the idle thread out of its project, into a new empty folder of its own.
    pub fn continue_without_project(&mut self, thread_id: &str) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let Some(none) = self.no_projects.iter().find(|project| project.server_id == thread.server_id) else { return };
        let project_id = none.id.clone();
        self.move_to_project(thread_id, &project_id);
    }

    /// Adds the folder of the idle thread without a project as a project, with the thread in it.
    pub fn turn_into_project(&mut self, thread_id: &str) {
        let Some(thread) = self.threads.get(thread_id) else { return };
        let request = Request::TurnIntoProject { thread_id: thread_id.to_string() };
        self.request(&thread.server_id.clone(), request);
    }
}
