import MotileShared
import SwiftUI

/// A member of a group chat as its avatar and its @mentions show it.
struct GroupFace: Equatable, Identifiable {
    let botID: String
    let name: String
    let drawing: FaceDrawing
    let color: BotColor

    var id: String { botID }

    init(json: JSON) {
        botID = json.string("bot_id")
        name = json.string("name")
        drawing = FaceDrawing(json: json.object("drawing") ?? [:])
        color = BotColor(rawValue: json.string("color").replacingOccurrences(of: "bot-", with: "")) ?? .blue
    }
}

/// The user and two or more bots of one server in one chat, as its server and the core describe it.
struct GroupInfo: Equatable, Identifiable {
    let id: String
    /// The thread its chat is kept in, which every request about the chat names.
    let chatID: String
    let serverID: String
    /// The user's title, or the members' names.
    let title: String
    /// The user named it; otherwise the title follows the members' names.
    let titled: Bool
    /// Its bots, in the order they answer.
    let members: [String]
    /// The members that are still bots of the server, in order: the first is drawn on top.
    let faces: [GroupFace]
    let createdAt: Double
    private(set) var asleepAt: Double?
    let muted: Bool
    private(set) var position: Double
    let workingPosition: Double
    /// Fewer than two bots are left: it can only be read.
    let closed: Bool
    private(set) var section: BotInfo.Section
    let needsYou: Bool
    let unread: Bool
    /// "Scout: All green.", or empty before any member has said anything.
    let preview: String
    let lastAt: Double?
    /// The member whose turn runs.
    let speakingName: String?
    /// The line under its title in its header: who answers now, or who is in it.
    let subtitle: String
    let outOfReach: Bool
    /// Its chat as a thread, which the transcript, the composer and the panel open as they open one.
    private(set) var chat: ThreadInfo

    init(json: JSON) {
        id = json.string("id")
        chatID = json.string("chat_id")
        serverID = json.string("server_id")
        title = json.string("title")
        titled = json.bool("titled")
        members = json.strings("members")
        faces = json.objects("faces").map(GroupFace.init(json:))
        createdAt = json.double("created_at")
        asleepAt = json.optionalDouble("asleep_at")
        muted = json.bool("muted")
        let position = json.double("position")
        self.position = position > 0 ? position : createdAt
        let workingPosition = json.double("working_position")
        self.workingPosition = workingPosition > 0 ? workingPosition : createdAt
        closed = json.bool("closed")
        section = BotInfo.Section(rawValue: json.string("section")) ?? .active
        needsYou = json.bool("needs_you")
        unread = json.bool("unread")
        preview = json.string("preview")
        lastAt = json.optionalDouble("last_at")
        speakingName = json.optionalString("speaking_name")
        subtitle = json.string("subtitle")
        outOfReach = json.bool("out_of_reach")
        var chat = json
        chat["id"] = chatID
        chat["project_id"] = ""
        chat["cwd"] = ""
        chat["needs_approval"] = json.bool("needs_approval") || json.optionalString("asking") != nil
        chat["section"] = BotInfo.threadSection(section).rawValue
        self.chat = ThreadInfo(json: chat)
    }

    var isAsleep: Bool { asleepAt != nil }

    /// The group chat put to rest at `at`, or woken with nil, as its server will say it is: here
    /// at once, before its server answers.
    func resting(at: Double?, keepPlace: Bool = false) -> GroupInfo {
        var group = self
        group.asleepAt = at
        group.section = at != nil ? .asleep : chat.running && !needsYou && !outOfReach ? .working : .active
        if at == nil, !keepPlace {
            group.position = max(position, Date().timeIntervalSince1970)
            group.chat.position = group.position
        }
        group.chat.section = BotInfo.threadSection(group.section)
        return group
    }

    func with(chat: ThreadInfo) -> GroupInfo {
        var group = self
        group.chat = chat
        return group
    }

    /// The group among the active threads, as a working one is while working threads have no shelf.
    var unshelved: GroupInfo {
        guard section == .working else { return self }
        var group = self
        group.section = .active
        group.chat.section = .active
        return group
    }

    var listedAt: Double {
        switch section {
        case .active: position
        case .working: workingPosition
        case .asleep: asleepAt ?? 0
        }
    }
}

/// The group chat the New Group Chat picker makes.
struct NewGroup: Equatable {
    var serverID: String?
    /// Left empty, it is the members' names.
    var title = ""
    var members: [String] = []
    var creating = false
}

extension AppStore {
    /// The open thread is a bot's chat or a group chat.
    var selectedChat: Bool { selectedBot != nil || selectedGroup != nil }

    /// Whether the thread is a bot's or a group's chat.
    func isChat(_ id: String) -> Bool { botIDsByChat[id] != nil || groupIDsByChat[id] != nil }

    func group(ofChat id: String?) -> GroupInfo? {
        id.flatMap { groupIDsByChat[$0] }.flatMap { groups[$0] }
    }

    func group(_ id: String?) -> GroupInfo? {
        id.flatMap { groups[$0] }
    }

    func apply(groups new: [GroupInfo], serverID: String) {
        var kept = groups.filter { $0.value.serverID != serverID }
        for group in new { kept[group.id] = group }
        for (id, server) in groupDeletions where server == serverID && !new.contains(where: { $0.id == id }) {
            groupDeletions[id] = nil
            deletedGroups[id] = nil
        }
        setGroups(kept)
        if case .thread(let id) = selection, anyThread(id) == nil { openEmptyDraft() }
        markOpenThreadSeen()
        restoreSelection()
    }

    func upsert(_ group: GroupInfo) {
        guard groups[group.id] != group else { return }
        setGroup(group)
        markOpenThreadSeen()
    }

    func setGroup(_ group: GroupInfo) {
        var all = groups
        all[group.id] = group
        setGroups(all)
    }

    func removeGroup(_ id: String) {
        groupDeletions[id] = nil
        deletedGroups[id] = nil
        hideGroup(id)
    }

    /// Takes the group chat out of every list and out of view.
    func hideGroup(_ id: String) {
        guard let group = groups[id] else { return }
        var all = groups
        all[id] = nil
        setGroups(all)
        rightPanel.forget(group.chatID)
        if editingGroupID == id { editingGroupID = nil }
        if selection == .thread(group.chatID) { openEmptyDraft() }
    }

    /// Puts every group chat where the sidebar lists it, beside the bots.
    func setGroups(_ new: [String: GroupInfo]) {
        var new = new
        for id in groupDeletions.keys {
            guard let deleted = new.removeValue(forKey: id) else { continue }
            deletedGroups[id] = deleted
        }
        groups = new
        groupIDsByChat = Dictionary(new.values.map { ($0.chatID, $0.id) }, uniquingKeysWith: { first, _ in first })
        let listed = new.values.map { workingShelf ? $0 : $0.unshelved }.sorted { ($0.listedAt, $0.id) > ($1.listedAt, $1.id) }
        let active = listed.filter { $0.section == .active }
        let working = listed.filter { $0.section == .working }
        let sleeping = listed.filter { $0.section == .asleep }
        if active != activeGroups { activeGroups = active }
        if working != workingGroups { workingGroups = working }
        if sleeping != sleepingGroups { sleepingGroups = sleeping }
        showSelectedThread()
    }

    /// The sleeping bots' and group chats' chats, the latest asleep first.
    var listedSleeping: [ThreadInfo] {
        let bots = sleepingBots.map { ($0.asleepAt ?? 0, $0.chat) }
        let groups = sleepingGroups.map { ($0.asleepAt ?? 0, $0.chat) }
        guard !groups.isEmpty else { return bots.map(\.1) }
        return (bots + groups).sorted { $0.0 > $1.0 }.map(\.1)
    }

    /// The bots a group chat can be made of: those of the server, awake or asleep.
    func groupableBots(on serverID: String?) -> [BotInfo] {
        bots.values.filter { $0.serverID == serverID && !$0.deleting }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    /// The title a group chat of `members` has untitled, as the server writes it: "Scout, Nap & Ledger".
    func namesTitle(of members: [String]) -> String {
        let names = members.compactMap { bots[$0]?.name }
        guard let last = names.last, names.count > 1 else { return names.first ?? "" }
        return names.dropLast().joined(separator: ", ") + " & " + last
    }

    /// The servers with two bots or more, the composer's first.
    var groupServers: [Server] {
        botServers.filter { groupableBots(on: $0.id).count >= 2 }
    }

    /// Opens the New Group Chat picker, with `bot` picked when it is given.
    func openNewGroup(with bot: BotInfo? = nil) {
        closeRoute()
        var new = NewGroup()
        new.serverID = bot?.serverID ?? groupServers.first?.id
        new.members = bot.map { [$0.id] } ?? []
        newGroup = new
    }

    /// Makes the group chat on its server and opens it once its server has it.
    func createGroup() {
        guard var new = newGroup, !new.creating, new.members.count >= 2, let serverID = new.serverID else { return }
        new.creating = true
        newGroup = new
        var group: JSON = ["id": UUID().uuidString.lowercased(), "members": new.members]
        let title = new.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if !title.isEmpty { group["title"] = title }
        core.send("request", ["server_id": serverID, "request": ["type": "create_group", "group": group]]) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer):
                let made = GroupInfo(json: (answer.object("group") ?? [:]).merging(["server_id": serverID]) { kept, _ in kept })
                if self.groups[made.id] == nil { self.setGroup(made) }
                self.newGroup = nil
                self.show(.thread(made.chatID))
                self.focusComposer()
            case .failure(let error):
                self.newGroup?.creating = false
                self.alert(error)
            }
        }
    }

    func updateGroup(_ group: GroupInfo, _ change: JSON) {
        request(group.serverID, ["type": "update_group", "group_id": group.id, "change": change])
    }

    func sleep(_ group: GroupInfo, fromSidebar: Bool = false) {
        guard !group.isAsleep else { return }
        if fromSidebar { leave([group.chat]) }
        setGroup((groups[group.id] ?? group).resting(at: Date().timeIntervalSince1970))
        request(group.serverID, ["type": "sleep_group", "group_id": group.id])
        showUndo(UndoNotice(kind: .rest, threadIDs: [group.chatID], text: "Rested"))
    }

    func wake(_ group: GroupInfo, keepPlace: Bool = false) {
        guard group.isAsleep else { return }
        endUndo()
        setGroup((groups[group.id] ?? group).resting(at: nil, keepPlace: keepPlace))
        request(group.serverID, ["type": "wake_group", "group_id": group.id, "keep_place": keepPlace])
    }

    func openGroupSettings(_ group: GroupInfo) {
        closePanel()
        closeRoute()
        editingGroupID = group.id
    }

    /// What a group chat's menu offers, in groups a line divides.
    func groupActions(for group: GroupInfo) -> [[RowAction]] {
        let sleep = group.isAsleep ? RowAction(title: "Wake") { self.wake(group) } : RowAction(title: "Rest") { self.sleep(group, fromSidebar: true) }
        let mute = RowAction(title: group.muted ? "Unmute" : "Mute") { self.updateGroup(group, ["muted": !group.muted]) }
        let settings = RowAction(title: "Settings") { self.openGroupSettings(group) }
        return [[sleep, mute, settings], [RowAction(title: "Delete", destructive: true) { self.deletingGroup = group }]]
    }

    /// The members whose names fit the `@word` that ends `beforeCursor`, as the composer's menu.
    func mentionMenu(beforeCursor: String, in group: GroupInfo) -> SkillMenu? {
        guard let at = beforeCursor.lastIndex(of: "@") else { return nil }
        let typed = String(beforeCursor[at...])
        let word = typed.dropFirst().lowercased()
        guard !typed.contains(where: \.isWhitespace), at == beforeCursor.startIndex || beforeCursor[beforeCursor.index(before: at)].isWhitespace else { return nil }
        let rows = group.faces.filter { word.isEmpty || $0.name.lowercased().hasPrefix(word) }.map { SkillRow(member: $0, about: bots[$0.botID]?.description ?? "") }
        guard !rows.isEmpty else { return nil }
        return SkillMenu(typed: typed, rows: rows)
    }
}

extension GroupInfo {
    /// What the user is asked before the group chat is deleted.
    func deletion(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: "Delete \(title)?", message: "Its chat is deleted. Its bots stay.",
            answers: [Answer(title: "Delete", variant: .danger) { store.deleteGroup(self) }],
            typed: "I want to delete \(title)"
        )
    }
}

/// A group chat's members' faces, overlapped, the first on top, as its avatar. Each face is cut
/// out of those behind it, with a gap around its outline, so that it shows on any background: a
/// row lit under the pointer or picked as well as the sidebar's own.
struct GroupFaces: View {
    let faces: [GroupFace]
    let size: IconSize
    /// The most faces drawn.
    var shown = 3

    var body: some View {
        let side = PlatformImage.symbolSide(size)
        let drawn = Array(faces.prefix(shown))
        let face = drawn.count > 1 ? side * 0.7 : side
        let step = drawn.count > 1 ? (side - face) / CGFloat(drawn.count - 1) : 0
        // Room past the frame for a face's stroke, which reaches a little past the side.
        let spill = face * 0.06
        Canvas { context, _ in
            let corner = { (index: Int) in CGFloat(index) * step + spill }
            for (index, member) in drawn.enumerated().reversed() {
                let line = CGFloat(member.drawing.stroke) * face / CGFloat(member.drawing.size)
                let style = StrokeStyle(lineWidth: line, lineCap: .round, lineJoin: .round)
                context.drawLayer { layer in
                    let at = corner(index)
                    let place = CGAffineTransform(translationX: at, y: at)
                    let color = GraphicsContext.Shading.color(member.color.color)
                    layer.stroke(member.drawing.outline(side: face).applying(place), with: color, style: style)
                    layer.stroke(member.drawing.eyesPath(side: face).applying(place), with: color, style: style)
                    layer.blendMode = .destinationOut
                    for above in drawn.indices.prefix(index) {
                        let at = corner(above)
                        let outline = drawn[above].drawing.outline(side: face).applying(CGAffineTransform(translationX: at, y: at))
                        layer.fill(outline, with: .color(.black))
                        layer.stroke(outline, with: .color(.black), style: StrokeStyle(lineWidth: 3 * line, lineJoin: .round))
                    }
                }
            }
        }
        .frame(width: side + 2 * spill, height: side + 2 * spill)
        .padding(-spill)
        .accessibilityHidden(true)
    }
}
