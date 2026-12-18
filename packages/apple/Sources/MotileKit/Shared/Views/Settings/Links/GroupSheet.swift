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

/// Names a server group and picks its icon: as soon as it is made, and from its menu. A blank name
/// calls it by its members' names.
struct GroupSheet: View {
    let edit: LinksFrame.EditGroup
    let save: (_ name: String, _ icon: String) -> Void
    @State private var name: String
    @State private var icon: String
    @FocusState private var naming: Bool
    #if os(macOS)
    @Environment(\.closeModal) private var close
    #else
    @Environment(\.dismiss) private var close
    #endif

    private static let caption = "Shown on every device of your account."

    init(edit: LinksFrame.EditGroup, save: @escaping (_ name: String, _ icon: String) -> Void) {
        self.edit = edit
        self.save = save
        _name = State(initialValue: edit.name)
        _icon = State(initialValue: edit.icon)
    }

    private func done() {
        save(name, icon)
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
            InputField(edit.placeholder, text: $name, focus: $naming)
                .onReturn(submitting: true, done)
                .padding(.top, 16)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: Self.gap), count: 4), spacing: Self.gap) {
                ForEach(GroupIcon.all) { option in
                    IconOption(title: option.label, symbol: option.symbol, selected: option.name == icon) { icon = option.name }
                }
            }
            .padding(.top, 12)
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
    #else
    var body: some View {
        NavigationStack {
            SettingsList(endsOnFooter: true) {
                Section {
                    TextField(edit.placeholder, text: $name)
                        .focused($naming)
                        .submitLabel(.done)
                        .onSubmit(done)
                } header: {
                    Text("Name")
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
                    SheetConfirmButton(help: "Save group", action: done)
                }
            }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .onAppear { naming = true }
    }
    #endif
}
