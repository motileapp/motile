import SwiftUI

/// The bots of a server to pick a group chat's members from. The picked ones answer in the order
/// they stand in the list, the picked first when it opens, which a drag changes. A tap only picks:
/// no row moves under the pointer.
struct GroupMemberPicker: View {
    let bots: [BotInfo]
    @Binding var picked: [String]
    @State private var order: [String] = []
    #if os(macOS)
    @State private var reorder = Reorder(.vertical)
    #endif

    /// The rows' order: the one dragged into, or the picked first as it opened.
    private var ids: [String] {
        let start = order.isEmpty ? picked + bots.map(\.id).filter { !picked.contains($0) } : order
        return start.filter { id in bots.contains { $0.id == id } } + bots.map(\.id).filter { !start.contains($0) }
    }

    private var rows: [BotInfo] { ids.compactMap { id in bots.first { $0.id == id } } }

    #if os(iOS)
    /// What the list says under the picker on a phone, where the order shows only as the list's.
    static let caption = "They answer in this order. Drag to reorder, or @mention who should answer."
    #endif

    var body: some View {
        #if os(macOS)
        VStack(spacing: 0) {
            ForEach(reorder.arranged(rows, by: \.id)) { bot in
                row(bot)
                    .reorderable(bot.id, in: reorder)
            }
        }
        .reorderSpace(reorder, ids: ids) { id, index in
            var moved = ids
            guard let from = moved.firstIndex(of: id) else { return }
            moved.remove(at: from)
            moved.insert(id, at: min(max(index, 0), moved.count))
            arrange(moved)
        } copy: { id in
            if let bot = bots.first(where: { $0.id == id }) { row(bot) }
        }
        #else
        ForEach(rows) { bot in
            row(bot)
                .moveDisabled(!picked.contains(bot.id))
        }
            .onMove { from, to in
                var moved = ids
                moved.move(fromOffsets: from, toOffset: to)
                arrange(moved)
            }
        #endif
    }

    /// Puts the rows in `moved`, the picked ones answering in it.
    private func arrange(_ moved: [String]) {
        order = moved
        picked = moved.filter(picked.contains)
    }

    @ViewBuilder private func row(_ bot: BotInfo) -> some View {
        let order = picked.firstIndex(of: bot.id)
        #if os(macOS)
        Button {
            guard !reorder.isMoving else { return }
            toggle(bot)
        } label: {
            HStack(spacing: 10) {
                PickMark(picked: order != nil, multiple: true)
                BotFace(bot: bot, size: .xl)
                label(bot)
                Spacer(minLength: 8)
                if let order, picked.count > 1 {
                    Text("Answers \(Self.ordinal(order))")
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedStrongerForeground)
                        .fixedSize()
                }
                Image(.gripVertical, size: .sm)
                    .foregroundStyle(Color.themeMutedForeground)
                    .opacity(order != nil ? 1 : 0)
                    .help("Drag to reorder")
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(.highlight(selected: false))
        .accessibilityLabel(bot.name)
        .accessibilityAddTraits(order != nil ? .isSelected : [])
        #else
        Button { toggle(bot) } label: {
            HStack(spacing: 12) {
                BotFace(bot: bot, size: .xl)
                label(bot)
                Spacer(minLength: 8)
                Image(.check, size: .md)
                    .foregroundStyle(Color.themePrimary)
                    .opacity(order != nil ? 1 : 0)
            }
            .contentShape(Rectangle())
        }
        .accessibilityLabel(bot.name)
        .accessibilityAddTraits(order != nil ? .isSelected : [])
        #endif
    }

    private func label(_ bot: BotInfo) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(bot.name)
                .font(.ui(.sm, weight: .medium))
                .foregroundStyle(Color.themeForeground)
            if !bot.description.isEmpty {
                Text(bot.description)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .lineLimit(1)
    }

    private func toggle(_ bot: BotInfo) {
        if order.isEmpty { order = ids }
        guard let index = picked.firstIndex(of: bot.id) else {
            return picked = ids.filter { picked.contains($0) || $0 == bot.id }
        }
        picked.remove(at: index)
    }

    #if os(macOS)
    private static let ordinals = ["first", "second", "third", "fourth", "fifth", "sixth"]

    private static func ordinal(_ index: Int) -> String {
        ordinals.indices.contains(index) ? ordinals[index] : "#\(index + 1)"
    }
    #endif
}

/// The New Group Chat picker: the server, where there is a choice, and two bots of it or more.
struct NewGroupView: View {
    @Environment(AppStore.self) private var store

    private var new: NewGroup { store.newGroup ?? NewGroup() }
    private var bots: [BotInfo] { store.groupableBots(on: new.serverID) }
    private var servers: [Server] { store.groupServers }

    private var picked: Binding<[String]> {
        Binding { new.members } set: { store.newGroup?.members = $0 }
    }

    private var title: Binding<String> {
        Binding { new.title } set: { store.newGroup?.title = $0 }
    }

    /// What the name shows while empty: the picked members' names.
    private var namesTitle: String {
        let names = store.namesTitle(of: new.members)
        return names.isEmpty ? "Optional" : names
    }

    private func pick(server: String) {
        guard server != new.serverID else { return }
        store.newGroup?.serverID = server
        store.newGroup?.members = []
    }

    #if os(macOS)
    private static let caption = "Drag to reorder, or @mention who should answer."
    #endif

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("New Group Chat")
                .font(.ui(.lg, weight: .semibold))
                .padding(.bottom, 16)
            FormField("Name") {
                InputField(namesTitle, text: title)
                    .onReturn(submitting: new.members.count >= 2) { store.createGroup() }
            }
            .padding(.bottom, 16)
            if servers.count > 1 {
                FormField("Server") {
                    ServerField(servers: servers, selected: new.serverID) { pick(server: $0) }
                }
                .padding(.bottom, 16)
            }
            FormField("Members", caption: Self.caption) {
                if bots.count < 2 {
                    Text("A group chat needs two bots of one server. Make another bot first.")
                        .font(.ui(.sm))
                        .foregroundStyle(Color.themeMutedForeground)
                        .padding(.vertical, 8)
                } else {
                    ScrollView {
                        VStack(spacing: 0) { GroupMemberPicker(bots: bots, picked: picked) }
                    }
                    .frame(maxHeight: 360)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .sharing(8, at: 0, of: 2)) { store.newGroup = nil }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Create", variant: .primary, pending: new.creating, margin: .sharing(8, at: 1, of: 2)) { store.createGroup() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(new.members.count < 2)
            }
            .padding(.top, 20)
        }
        .frame(width: 440, alignment: .leading)
        .padding(20)
    }
    #else
    var body: some View {
        NavigationStack {
            SettingsList(endsOnFooter: true) {
                Section {
                    TextField(namesTitle, text: title)
                } header: {
                    Text("Name")
                }
                if servers.count > 1 {
                    Section {
                        Picker("Server", selection: Binding { new.serverID ?? "" } set: { pick(server: $0) }) {
                            ForEach(servers) { Text($0.shortName).tag($0.id) }
                        }
                    }
                }
                Section {
                    if bots.count < 2 {
                        Text("A group chat needs two bots of one server. Make another bot first.")
                            .foregroundStyle(Color.themeMutedForeground)
                    } else {
                        GroupMemberPicker(bots: bots, picked: picked)
                    }
                } header: {
                    Text("Members")
                } footer: {
                    Text(GroupMemberPicker.caption)
                }
            }
            .environment(\.editMode, .constant(.active))
            .navigationTitle("New Group Chat")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(help: "Create group chat", pending: new.creating) { store.createGroup() }
                        .disabled(new.members.count < 2)
                }
            }
        }
        .presentationDragIndicator(.visible)
    }
    #endif
}

/// What the settings change of a group chat, kept until they are saved.
struct GroupSettingsDraft: Equatable {
    var title: String
    var members: [String]
    var muted: Bool

    static let titleCaption = "Left empty, it is the members' names."

    init(group: GroupInfo) {
        title = group.titled ? group.title : ""
        members = group.members
        muted = group.muted
    }

    /// What `update_group` is sent: only what changed since the settings opened.
    func change(from old: GroupSettingsDraft) -> JSON {
        var change: JSON = [:]
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if title != old.title { change["title"] = title }
        if members != old.members, members.count >= 2 { change["members"] = members }
        if muted != old.muted { change["muted"] = muted }
        return change
    }
}

/// A group chat's settings: its name, its members and whether it alerts. A sheet on iOS; on the
/// Mac, a page in place of the chat.
struct GroupSettingsView: View {
    @Environment(AppStore.self) private var store
    let group: GroupInfo
    /// How far the page's title starts from its left edge: past the window's buttons when the
    /// sidebar is hidden. Only the Mac's page has one.
    var titleInset: CGFloat = 20
    @State private var draft: GroupSettingsDraft?
    @State private var opened: GroupSettingsDraft?

    private var bots: [BotInfo] { store.groupableBots(on: group.serverID) }
    private var changed: Bool {
        guard let draft, let opened else { return false }
        return !draft.change(from: opened).isEmpty
    }
    private var enough: Bool { (draft?.members.count ?? 0) >= 2 }
    private var namesTitle: String { store.namesTitle(of: draft?.members ?? group.members) }

    private func bind<Value>(_ path: WritableKeyPath<GroupSettingsDraft, Value>) -> Binding<Value> {
        Binding { (draft ?? GroupSettingsDraft(group: group))[keyPath: path] } set: { draft?[keyPath: path] = $0 }
    }

    private func save() {
        guard let draft, let opened, enough else { return }
        let change = draft.change(from: opened)
        if !change.isEmpty { store.updateGroup(group, change) }
        store.editingGroupID = nil
    }

    var body: some View {
        content
            .onAppear {
                guard draft == nil else { return }
                let settings = GroupSettingsDraft(group: group)
                (draft, opened) = (settings, settings)
            }
    }

    #if os(macOS)
    private static let membersCaption = "Two bots or more of its server. Drag to reorder, or @mention who should answer."
    #endif
    private static let muteCaption = "No alerts or notifications from it. Its bots still answer in it."

    #if os(macOS)
    private var content: some View {
        RoutePage(titleInset: titleInset, back: { store.editingGroupID = nil }) {
            Text("Group Chat Settings")
                .font(ControlSize.regular.font)
        } actions: {
            ActionButton("Save", variant: .primary) { save() }
                .keyboardShortcut("s", modifiers: .command)
                .disabled(!changed || !enough)
        } content: {
            ScrollView {
                VStack(alignment: .leading, spacing: SettingsGroupTitle.groupGap) {
                    SettingsGroup("group.profile", "Profile") {
                        SettingsRow {
                            SettingsLabel("Name", description: GroupSettingsDraft.titleCaption)
                        } trailing: {
                            InputField(namesTitle, text: bind(\.title), size: .large)
                                .frame(width: 300)
                        }
                    }
                    SettingsGroup("group.members", "Members", caption: Self.membersCaption) {
                        GroupMemberPicker(bots: bots, picked: bind(\.members))
                            .padding(Radius.lg - Radius.md)
                    }
                    SettingsGroup("group.notifications", "Notifications") {
                        SettingsRow(control: Switch.height) {
                            SettingsLabel("Mute", description: Self.muteCaption)
                        } trailing: {
                            Switch(isOn: bind(\.muted))
                        }
                    }
                    SettingsGroup("group.delete", "Delete") {
                        SettingsRow {
                            SettingsLabel("Delete \(group.title)", description: "Its chat is deleted. Its bots stay. This can’t be undone.")
                        } trailing: {
                            ActionButton("Delete Group Chat", variant: .danger, size: .large) {
                                store.editingGroupID = nil
                                store.deletingGroup = group
                            }
                        }
                    }
                }
                .settingsColumn()
                .padding(.top, settingsPageTop)
                .padding(.bottom, settingsPageBottom)
            }
        }
    }
    #else
    @State private var deleting: GroupInfo?

    private var content: some View {
        NavigationStack {
            SettingsList {
                Section {
                    TextField(namesTitle, text: bind(\.title))
                } header: {
                    Text("Name")
                } footer: {
                    Text(GroupSettingsDraft.titleCaption)
                }
                Section {
                    GroupMemberPicker(bots: bots, picked: bind(\.members))
                } header: {
                    Text("Members")
                } footer: {
                    Text(GroupMemberPicker.caption)
                }
                Section {
                    Toggle("Mute", isOn: bind(\.muted))
                        .tint(Color.themePrimary)
                } footer: {
                    Text(Self.muteCaption)
                }
                Section {
                    Button("Delete Group Chat", role: .destructive) { deleting = group }
                        .foregroundStyle(Color.themeDestructive)
                        .frame(maxWidth: .infinity)
                }
            }
            .environment(\.editMode, .constant(.active))
            .navigationTitle("Group Chat Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(help: "Save") { save() }
                        .disabled(!changed || !enough)
                }
            }
        }
        .presentationDragIndicator(.visible)
        .asking($deleting) { $0.deletion(store) }
    }
    #endif
}
