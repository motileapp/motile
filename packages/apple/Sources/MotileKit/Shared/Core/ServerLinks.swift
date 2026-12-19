import Foundation

/// Which of the account's servers command which, where they sit on the links canvas, what their
/// agents do over each link and which servers can link, as the core's `server_links` event says.
struct ServerLinks: Equatable {
    struct Link: Hashable {
        let from: String
        let to: String
    }

    struct Use: Equatable {
        let from: String
        let to: String
        let agents: Int
        let calls: Int
        let lastUsedAt: Double?
    }

    /// Servers a new thread may start on any of, which share their links.
    struct Group: Equatable, Identifiable {
        let id: String
        /// Empty to be called by its members' names.
        let name: String
        /// One of `ServerIcon`'s, or empty for the group's own.
        let icon: String
        let members: [String]

        init(json: JSON) {
            id = json.string("id")
            name = json.string("name")
            icon = json.string("icon")
            members = json.strings("members")
        }

        var symbol: Symbol { ServerIcon(rawValue: icon)?.symbol ?? .group }

        var json: JSON {
            var json: JSON = ["id": id, "members": members]
            if !name.isEmpty { json["name"] = name }
            if !icon.isEmpty { json["icon"] = icon }
            return json
        }
    }

    var links: [Link] = []
    var groups: [Group] = []
    var positions: [String: [Double]] = [:]
    var changedAt: Double = 0
    var activity: [Use] = []
    var capable: Set<String> = []
    /// What the servers' machines have, by server id.
    var machines: [String: Machine] = [:]

    struct Machine: Equatable {
        /// "macOS 27.2", "Ubuntu 24.04"; empty from an older server.
        let os: String
        let cores: Int
        /// In bytes.
        let memoryTotal: Double

        init(json: JSON) {
            os = json.string("os")
            cores = json.int("cores")
            memoryTotal = json.double("memory_total")
        }
    }

    init() {}

    init(json: JSON) {
        links = json.objects("links").map { Link(from: $0.string("from"), to: $0.string("to")) }
        let map = json.object("map") ?? [:]
        positions = (map["positions"] as? [String: [NSNumber]] ?? [:]).mapValues { $0.map(\.doubleValue) }
        changedAt = map.double("changed_at")
        activity = json.objects("activity").map {
            Use(from: $0.string("from"), to: $0.string("to"), agents: $0.int("agents"), calls: $0.int("calls"), lastUsedAt: $0.optionalDouble("last_used_at"))
        }
        capable = Set(json.strings("capable"))
        groups = json.objects("groups").map(Group.init(json:))
        machines = (json["machines"] as? [String: JSON] ?? [:]).mapValues(Machine.init(json:))
    }

    /// Whether `from` commands `to`: a link says so, or they share a group.
    func links(_ from: String, to: String) -> Bool {
        links.contains(Link(from: from, to: to))
            || (from != to && groups.contains { $0.members.contains(from) && $0.members.contains(to) })
    }

    var linksJSON: [JSON] { links.map { ["from": $0.from, "to": $0.to] } }

    var groupsJSON: [JSON] { groups.map(\.json) }

    var mapJSON: JSON { ["positions": positions, "changed_at": changedAt] }

    var activityJSON: [JSON] {
        activity.map { use in
            var json: JSON = ["from": use.from, "to": use.to, "agents": use.agents, "calls": use.calls]
            if let lastUsedAt = use.lastUsedAt { json["last_used_at"] = lastUsedAt }
            return json
        }
    }
}

/// A thread the user is choosing a server to move to, from the thread's menu or the commands.
struct MoveThreadChoice: Identifiable, Equatable {
    let threadID: String
    /// The server the sheet opens on, when it was picked from a menu.
    var to: String?

    /// A choice of another server is another sheet, which replaces the one shown.
    var id: String { "\(threadID)/\(to ?? "")" }
}

extension AppStore {
    /// The servers the links canvas shows: the account's own, in the order the sidebar has them.
    var linkableServers: [Server] { servers.filter { !$0.removed } }

    /// Replaces which servers command which. The links show at once; the old ones come back if the
    /// auth server refuses.
    func setServerLinks(_ links: [JSON]) {
        core.send("set_server_links", ["links": links]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Keeps the account's server groups, on every device.
    func setServerGroups(_ groups: [JSON]) {
        preferences.set("servers.groups", groups)
    }

    /// Keeps where the servers sit on the links canvas, on every server.
    func setServerMap(_ map: JSON) {
        var map = map
        if map["changed_at"] == nil { map["changed_at"] = 0 }
        core.send("set_server_map", ["map": map])
    }

    /// The servers the open thread, or `thread`, could move to: the account's others that link.
    func moveTargets(for thread: ThreadInfo) -> [Server] {
        linkableServers.filter { $0.id != thread.serverID && serverLinks.capable.contains($0.id) }
    }

    /// Whether the thread can be moved now: it is idle, on a server that moves threads, with
    /// somewhere to go.
    func movable(_ thread: ThreadInfo) -> Bool {
        guard !onRemovedServer(thread), !thread.deleting, !thread.readOnly, !thread.unfinished, !thread.isSideChat else { return false }
        guard serverLinks.capable.contains(thread.serverID) else { return false }
        return !moveTargets(for: thread).isEmpty
    }

    /// Opens the sheet that moves the thread, on `server` when it is online.
    func chooseMove(_ thread: ThreadInfo, to server: String? = nil) {
        let online = server.flatMap { self.server($0) }.map { $0.state == .connected } ?? false
        movingThread = MoveThreadChoice(threadID: thread.id, to: online ? server : nil)
    }

    /// Moves the idle thread to `to`, linking the two servers both ways first where they aren't,
    /// then opens it there. `done` is told whether it moved.
    func moveThread(_ thread: ThreadInfo, to: String, done: @escaping (Bool) -> Void) {
        core.send("move_thread", ["server_id": thread.serverID, "thread_id": thread.id, "to": to]) { [weak self] result in
            switch result {
            case .success(let value):
                done(true)
                let moved = value.string("thread_id")
                guard let self, !moved.isEmpty else { return }
                self.openThread(serverId: to, threadId: moved)
            case .failure(let error):
                done(false)
                self?.alert(error)
            }
        }
    }

    /// Answers an agent's ask to link its server to another: `direction` is a choice's, or nil to refuse.
    func answerLink(_ approval: Approval, direction: String?, done: @escaping () -> Void = {}) {
        guard let thread = approvalThread(approval) else { return }
        var fields: JSON = ["server_id": thread.serverID, "thread_id": thread.id, "approval_id": approval.id]
        if let direction { fields["direction"] = direction }
        core.send("answer_link", fields) { [weak self] result in
            done()
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Answers an agent's ask to move its thread to another server.
    func answerMove(_ approval: Approval, allow: Bool, done: @escaping () -> Void = {}) {
        guard let thread = approvalThread(approval) else { return }
        let fields: JSON = ["server_id": thread.serverID, "thread_id": thread.id, "approval_id": approval.id, "allow": allow]
        core.send("answer_move", fields) { [weak self] result in
            done()
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Opens a thread on another server, from a row or a card that names it there.
    func openThread(_ threadID: String, on serverID: String?) {
        guard let serverID, !serverID.isEmpty else { return openStartedThread(threadID) }
        openThread(serverId: serverID, threadId: threadID)
    }
}
