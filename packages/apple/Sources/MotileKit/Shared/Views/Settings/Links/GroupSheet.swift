import SwiftUI

/// What a server group can be shown with: its own icon, or one of a server's.
struct GroupIcon: Identifiable {
    let name: String
    let label: String
    let symbol: Symbol

    var id: String { name }

    static let all = [GroupIcon(name: "group", label: "Group", symbol: .group)]
        + ServerIcon.allCases.map { GroupIcon(name: $0.rawValue, label: $0.label, symbol: $0.symbol) }
}

/// Names a server group, picks its icon and takes servers out of it: as soon as it is made, and from
/// its menu. A blank name calls it by its members' names. Two servers always stay.
struct GroupSheet: View {
    let edit: LinksFrame.EditGroup
    let save: (_ name: String, _ icon: String, _ removed: [String]) -> Void
    @State private var name: String
    @State private var icon: String
    @State private var removed: [String] = []
    @FocusState private var naming: Bool
    #if os(macOS)
    @Environment(\.closeModal) private var close
    #else
    @Environment(\.dismiss) private var close
    #endif

    private static let caption = "Shown on every device of your account."
    private static let membersCaption = "A group has two servers or more. One you remove keeps its connections."

    init(edit: LinksFrame.EditGroup, save: @escaping (_ name: String, _ icon: String, _ removed: [String]) -> Void) {
        self.edit = edit
        self.save = save
        _name = State(initialValue: edit.name)
        _icon = State(initialValue: edit.icon)
    }

    private var members: [LinksFrame.EditGroup.Member] { edit.members.filter { !removed.contains($0.id) } }
    private var canRemove: Bool { members.count > 2 }

    /// What the name shows while blank: the names of the servers that stay, as the core joins them.
    private var placeholder: String {
        guard !removed.isEmpty, let last = members.last?.name else { return edit.placeholder }
        let rest = members.dropLast().map(\.name)
        return rest.isEmpty ? last : "\(rest.joined(separator: ", ")) & \(last)"
    }

    private func done() {
        save(name, icon, removed)
        close()
    }

    #if os(macOS)
    private static let gap: CGFloat = 8

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(edit.title)
                .font(.ui(.lg, weight: .semibold))
                .foregroundStyle(Color.themeForeground)
            Text(Self.caption)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeMutedForeground)
                .padding(.top, 4)
            FormField("Name") {
                InputField(placeholder, text: $name, focus: $naming)
                    .onReturn(submitting: true, done)
            }
            .padding(.top, 16)
            FormField("Servers", caption: Self.membersCaption) {
                VStack(spacing: 0) {
                    ForEach(members) { member in
                        memberRow(member)
                        if member.id != members.last?.id { ThemeDivider() }
                    }
                }
                .card()
            }
            .padding(.top, 16)
            FormField("Icon") {
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: Self.gap), count: 4), spacing: Self.gap) {
                    ForEach(GroupIcon.all) { option in
                        IconOption(title: option.label, symbol: option.symbol, selected: option.name == icon) { icon = option.name }
                    }
                }
            }
            .padding(.top, 16)
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4), action: done)
                    .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 20)
        }
        .padding(20)
        .frame(width: 540)
        .onAppear { naming = true }
    }

    private static let rowEdge: CGFloat = 6

    private func memberRow(_ member: LinksFrame.EditGroup.Member) -> some View {
        HStack(spacing: 10) {
            Image(ServerIcon(name: member.icon).symbol, size: .lg)
                .foregroundStyle(Color.themeForeground)
            Text(member.name)
                .font(.ui(.sm))
                .foregroundStyle(Color.themeForeground)
                .lineLimit(1)
            Spacer(minLength: 8)
            if canRemove {
                ActionButton(icon: .x, help: "Remove from group", size: .small) { removed.append(member.id) }
            }
        }
        .frame(minHeight: ControlSize.small.height)
        .padding(.leading, 12)
        .padding(.trailing, Self.rowEdge)
        .padding(.vertical, Self.rowEdge)
    }
    #else
    var body: some View {
        NavigationStack {
            SettingsList(endsOnFooter: true) {
                Section {
                    TextField(placeholder, text: $name)
                        .focused($naming)
                        .submitLabel(.done)
                        .onSubmit(done)
                } header: {
                    Text("Name")
                }
                Section {
                    ForEach(members) { member in
                        HStack(spacing: 12) {
                            SettingsTile(symbol: ServerIcon(name: member.icon).symbol)
                            Text(member.name)
                                .foregroundStyle(Color.themeForeground)
                        }
                        .swipeActions {
                            if canRemove {
                                Button("Remove", role: .destructive) { removed.append(member.id) }
                                    .tint(Color.themeDestructive)
                            }
                        }
                    }
                } header: {
                    Text("Servers")
                } footer: {
                    Text(canRemove ? "Swipe a server to remove it. \(Self.membersCaption)" : Self.membersCaption)
                }
                Section {
                    ForEach(GroupIcon.all) { option in
                        Button {
                            icon = option.name
                        } label: {
                            HStack(spacing: 12) {
                                SettingsTile(symbol: option.symbol)
                                Text(option.label)
                                    .foregroundStyle(Color.themeForeground)
                                Spacer()
                                if option.name == icon {
                                    Image(.check, size: .md)
                                        .foregroundStyle(Color.themeForeground)
                                }
                            }
                        }
                        .accessibilityAddTraits(option.name == icon ? .isSelected : [])
                    }
                } header: {
                    Text("Icon")
                } footer: {
                    Text(Self.caption)
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(edit.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton("Save", help: "Save group", action: done)
                }
            }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .onAppear { naming = true }
    }
    #endif
}
