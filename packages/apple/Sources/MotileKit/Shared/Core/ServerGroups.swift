import Foundation

/// The account's server groups as a new thread starts from one: on the member that has its project
/// and runs the fewest threads. The group picked last for a project is the next draft's.
extension AppStore {
    var serverGroups: [ServerLinks.Group] { serverLinks.groups }

    /// Its own name, or its members', "ymini & ymini2".
    func label(of group: ServerLinks.Group) -> String {
        guard group.name.isEmpty else { return group.name }
        let names = group.members.compactMap { server($0)?.shortName }
        guard let last = names.last, names.count > 1 else { return names.joined() }
        return "\(names.dropLast().joined(separator: ", ")) & \(last)"
    }

    /// The group's copies of the project `key`.
    func copies(of key: String, in group: ServerLinks.Group) -> [Project] {
        copies(of: key).filter { group.members.contains($0.serverID) }
    }

    /// The groups two or more of whose members have the open draft's project. A bot's has none.
    var draftServerGroups: [ServerLinks.Group] {
        guard selectedThread == nil, selectedBot == nil, let project = project(selectedDraft?.projectID) else { return [] }
        return serverGroups.filter { copies(of: project.key, in: $0).count >= 2 }
    }

    /// The group new threads in the project `key` start from, while two of its members have it.
    func pickedGroup(for key: String) -> ServerLinks.Group? {
        guard let id = preferences.string(Self.groupKey(key)) else { return nil }
        return serverGroups.first { $0.id == id && copies(of: key, in: $0).count >= 2 }
    }

    /// The group the open draft starts from. A bot's starts from none.
    var draftServerGroup: ServerLinks.Group? {
        guard selectedThread == nil, selectedBot == nil, let project = project(selectedDraft?.projectID), let group = pickedGroup(for: project.key) else { return nil }
        return group.members.contains(project.serverID) ? group : nil
    }

    /// Where the composer says its thread goes: the group the open draft starts from until it is sent,
    /// then the server.
    func composerPlace(_ scope: ComposerScope) -> String? {
        if scope == .main, let group = draftServerGroup { return label(of: group) }
        return composerServer(scope)?.shortName
    }

    /// The threads working or monitoring on the server, and the new ones on their way to it.
    func runningThreads(on serverID: String) -> Int {
        threads.values.filter { $0.serverID == serverID && $0.busy }.count
            + sendingDrafts.values.filter { $0.serverID == serverID }.count
    }

    /// The group's copy of the project a new thread starts in: on the connected member that runs the
    /// fewest threads. Of alike ones, the draft's own server `staying`, then not the server the last
    /// one started on, so that they take turns.
    func groupCopy(_ group: ServerLinks.Group, key: String, staying: String? = nil) -> Project? {
        let copies = copies(of: key, in: group)
        let connected = copies.filter { server($0.serverID)?.state == .connected }
        let last = preferences.string("new.server-\(key)")
        let rank = { (copy: Project) in
            (self.runningThreads(on: copy.serverID), copy.serverID == staying ? 0 : 1, copy.serverID == last ? 1 : 0)
        }
        return (connected.isEmpty ? copies : connected).min { rank($0) < rank($1) }
    }

    /// Where a draft in the project `projectID` starts when its project's group was picked last.
    func groupPlacement(of projectID: String?, staying: Bool) -> String? {
        guard let project = project(projectID), let group = pickedGroup(for: project.key) else { return nil }
        return groupCopy(group, key: project.key, staying: staying ? project.serverID : nil)?.id
    }

    /// Starts the open draft from the group, and the project's next drafts too.
    func setNewThreadGroup(_ group: ServerLinks.Group) {
        guard let project = project(selectedDraft?.projectID),
              let copy = groupCopy(group, key: project.key, staying: project.serverID) else { return }
        preferences.set(Self.groupKey(project.key), group.id)
        setNewThreadProject(copy.id)
    }

    /// Starts the open draft on the server of `copy`, and the project's next drafts too, rather than
    /// from a group.
    func setNewThreadServer(_ copy: Project) {
        if preferences.string(Self.groupKey(copy.key)) != nil { preferences.set(Self.groupKey(copy.key), nil) }
        setNewThreadProject(copy.id)
    }

    static func groupKey(_ projectKey: String) -> String { "new.serverGroup-\(projectKey)" }

    /// Where a new thread can start: on one of the servers its project is on, or from a group of them.
    enum DraftPlace {
        case server(Project)
        case group(ServerLinks.Group)
    }

    /// Where the open draft starts after where it starts now: the project's servers, then the
    /// draft's groups, then the first server again.
    var nextDraftPlace: DraftPlace? {
        let places = draftProjectCopies.map(DraftPlace.server) + draftServerGroups.map(DraftPlace.group)
        let current = places.firstIndex { place in
            switch place {
            case .server(let copy): draftServerGroup == nil && copy.id == selectedDraft?.projectID
            case .group(let group): group.id == draftServerGroup?.id
            }
        }
        guard let current, places.count > 1 else { return nil }
        return places[(current + 1) % places.count]
    }

    /// The server a thread runs on, after the group it was started from while that group is there:
    /// "Minis → studio".
    func serverLabel(of thread: ThreadInfo, server: Server) -> String {
        guard let group = serverGroups.first(where: { $0.id == thread.serverGroup }) else { return server.shortName }
        return "\(label(of: group)) → \(server.shortName)"
    }
}
