import Foundation

/// Moving a thread between its server's projects and No project, and making the folder of a thread
/// without a project a project of its own.
extension AppStore {
    /// Whether the thread can move to another project of its server: one of its server's own that
    /// doesn't work in a worktree, on a server new enough.
    func movesBetweenProjects(_ thread: ThreadInfo) -> Bool {
        guard !onRemovedServer(thread), !thread.deleting, !thread.readOnly, !thread.isSideChat else { return false }
        guard (server(thread.serverID)?.protocolVersion ?? 0) >= 54, let project = project(thread.projectID) else { return false }
        return !project.worktrees.contains { $0.path == thread.cwd }
    }

    /// The projects the thread can move to: its server's others, without No project.
    func projectTargets(for thread: ThreadInfo) -> [Project] {
        projects.filter { $0.serverID == thread.serverID && $0.id != thread.projectID }
    }

    /// Whether the thread works without a project, in a folder of its own that can become a project.
    func turnsIntoProject(_ thread: ThreadInfo) -> Bool {
        guard let project = project(thread.projectID), project.noProject else { return false }
        return URL(fileURLWithPath: thread.cwd).deletingLastPathComponent().path == project.path
    }

    /// What a thread's menu offers to move it between projects: for a thread without a project,
    /// making its folder a project or moving it to one; for a project's, going on without one.
    func projectActions(for thread: ThreadInfo) -> [RowAction] {
        guard movesBetweenProjects(thread), let project = project(thread.projectID) else { return [] }
        let busy = thread.unfinished
        guard project.noProject else {
            return [RowAction(title: "Continue Without Project", disabled: busy) { self.continueWithoutProject(thread) }]
        }
        let turn = turnsIntoProject(thread) ? [RowAction(title: "Turn into Project", disabled: busy) { self.turnIntoProject(thread) }] : []
        let targets = projectTargets(for: thread).map { target in
            RowAction(title: target.name, disabled: busy) { self.moveToProject(thread, project: target) }
        }
        return turn + (targets.isEmpty ? [] : [RowAction(title: "Move to Project", children: [targets])])
    }

    /// Moves the idle thread into the project's folder, where its next message runs. Its files stay.
    func moveToProject(_ thread: ThreadInfo, project: Project) {
        request(thread.serverID, ["type": "move_to_project", "thread_id": thread.id, "project_id": project.id])
    }

    /// Moves the idle thread out of its project, into a new empty folder of its own.
    func continueWithoutProject(_ thread: ThreadInfo) {
        guard let none = noProjects.first(where: { $0.serverID == thread.serverID }) else { return }
        moveToProject(thread, project: none)
    }

    /// Adds the folder of the idle thread without a project as a project, with the thread in it.
    func turnIntoProject(_ thread: ThreadInfo) {
        request(thread.serverID, ["type": "turn_into_project", "thread_id": thread.id])
    }
}
