#if os(macOS)
import SwiftUI

/// The keyboard shortcuts' page of the settings: every command under its group with its keys, to
/// record new ones, put a condition on, add more of, or give back their defaults.
struct ShortcutSettings: View {
    @Environment(AppStore.self) private var store
    @State private var query = ""
    /// The shortcut being added, with the command it is for once one is chosen.
    @State private var adding: String??
    /// The row the settings' search picked, which the list scrolls to.
    @State private var target: String?

    var body: some View {
        let shortcuts = store.shortcuts
        let items = Self.items(of: found(in: shortcuts.groups))
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: SettingsGroupTitle.groupGap) {
                header
                if !shortcuts.issues.isEmpty {
                    issues(shortcuts.issues)
                }
                if let adding {
                    SettingsGroup("new-shortcut", "New shortcut") {
                        NewShortcutRow(command: adding) { self.adding = nil }
                            .id(adding ?? "")
                    }
                }
                if items.isEmpty {
                    SettingsNote("No shortcuts found")
                }
            }
            .settingsColumn()
            .padding(.top, settingsPageTop)
            if items.isEmpty {
                Spacer(minLength: 0)
            } else {
                RecycledList(
                    items: items, height: \.height, topInset: SettingsGroupTitle.groupGap, bottomInset: settingsPageBottom,
                    scrollTarget: target, scrollsTargetToTop: true
                ) { item in
                    row(item)
                        .settingsColumn()
                        .id(item.id)
                }
            }
        }
        .onChange(of: store.settingsTarget, initial: true) {
            guard let picked = store.settingsTarget else { return }
            target = picked
            store.settingsTarget = nil
        }
    }

    private var header: some View {
        SettingsGroup(
            "shortcuts", "Keybindings",
            caption: "Click a shortcut to record new keys. Where two take the same keys, the one added last wins.", carded: false
        ) {
            HStack(spacing: 8) {
                SearchField(text: $query, prompt: "Search shortcuts")
                HStack(spacing: 0) {
                    ActionButton("Add Shortcut", icon: .plus, variant: .outline, margin: .beside(trailing: 4)) { adding = .some(nil) }
                        .disabled(adding != nil)
                    ActionButton(icon: .fileBraces, help: "Open keybindings.json", variant: .outline, margin: .beside(leading: 4)) {
                        store.openShortcutsFile()
                    }
                }
            }
        }
    }

    @ViewBuilder private func row(_ item: ShortcutItem) -> some View {
        switch item.kind {
        case .title(let title, _):
            SettingsGroupTitle(title)
                .padding(.bottom, SettingsGroupTitle.gap)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
        case .row(let row, let first, let last):
            VStack(spacing: 0) {
                ShortcutRowView(row: row) { adding = .some($0) }
                    .frame(maxHeight: .infinity)
                    .settingsLight(item.id, item: true)
                if !last { ThemeDivider() }
            }
            .cardSlice(top: first, bottom: last)
        }
    }

    /// The rows every word of the search is found in: by name, command, keys or condition.
    private func found(in groups: [ShortcutGroup]) -> [ShortcutGroup] {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return groups }
        return groups.compactMap { group in
            let rows = group.rows.filter { row in
                let text = "\(row.label) \(row.command) \(row.caps.joined()) \(row.key) \(row.when) \(group.title)"
                return words.allSatisfy { text.localizedCaseInsensitiveContains($0) }
            }
            return rows.isEmpty ? nil : ShortcutGroup(title: group.title, rows: rows)
        }
    }

    /// The groups as one list, each title followed by its rows. A command's first row goes by the
    /// command, which the settings' search scrolls to.
    private static func items(of groups: [ShortcutGroup]) -> [ShortcutItem] {
        groups.enumerated().flatMap { index, group in
            var seen: Set<String> = []
            let rows = group.rows.enumerated().map { place, row in
                ShortcutItem(
                    id: seen.insert(row.command).inserted ? "shortcut-\(row.command)" : row.id,
                    kind: .row(row, first: place == 0, last: place == group.rows.count - 1))
            }
            return [ShortcutItem(id: "shortcuts-\(group.title)", kind: .title(group.title, first: index == 0))] + rows
        }
    }

    /// How far the warning's button stands from the card's top and right.
    private static let edge = scaled(12)

    private func issues(_ issues: [String]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(.triangleAlert, size: .md)
                    .foregroundStyle(Color.themeWarning)
                Text("Some of keybindings.json is skipped")
                    .font(.ui(.sm, weight: .medium))
                Spacer(minLength: 12)
                ActionButton("Open", variant: .outline, size: .large) { store.openShortcutsFile() }
                    .padding(.trailing, Self.edge - settingsInset)
            }
            ForEach(issues, id: \.self) { issue in
                Text(issue)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, settingsInset)
        .padding(.vertical, Self.edge)
        .card()
    }
}

/// A group's title or one of its rows, in the list of every shortcut.
private struct ShortcutItem: Identifiable {
    enum Kind {
        case title(String, first: Bool)
        case row(ShortcutRow, first: Bool, last: Bool)
    }

    let id: String
    let kind: Kind

    /// As tall as it is laid out, which the list needs before it builds the row.
    var height: CGFloat {
        switch kind {
        case .title(_, let first):
            (first ? 0 : SettingsGroupTitle.groupGap) + PlatformFont.ui(.sm).textLineHeight + SettingsGroupTitle.gap
        case .row(let row, _, let last):
            ShortcutRowView.height(of: row) + (last ? 0 : 1)
        }
    }
}

/// A command and one of its keys, or a command that has none yet.
private struct ShortcutRowView: View {
    @Environment(AppStore.self) private var store
    let row: ShortcutRow
    /// Starts another shortcut for the command.
    let addAnother: (String) -> Void
    @State private var editingCondition = false

    /// Its name's line, and the condition's button under it when it has one.
    static func height(of row: ShortcutRow) -> CGFloat {
        let name = row.custom ? max(settingsTitleLine, Chip.height) : settingsTitleLine
        let condition = row.when.isEmpty ? 0 : labelGap + ControlSize.small.height
        return max(settingsRowHeight, 2 * settingsLabelPadding + name + condition)
    }

    private static let labelGap: CGFloat = 2

    var body: some View {
        SettingsRow {
            VStack(alignment: .leading, spacing: Self.labelGap) {
                HStack(spacing: 6) {
                    SettingsItemTitle(row.label)
                        .font(.ui(.sm, weight: .medium))
                        .tooltip(row.command)
                    if row.custom {
                        Chip("Custom")
                    }
                }
                if !row.when.isEmpty {
                    ConditionButton(when: row.when) { editingCondition = true }
                        .padding(.leading, -ControlSize.small.padding)
                }
            }
            .popover(isPresented: $editingCondition, arrowEdge: .bottom) {
                ConditionEditor(key: row.key, row: row, when: row.when) { when in
                    store.setShortcut(row.command, key: row.key, when: when, replacing: row)
                    editingCondition = false
                } cancel: {
                    editingCondition = false
                }
            }
        } controls: { half in
            ConflictMark(conflicts: row.conflicts)
            HStack(spacing: 0) {
                ShortcutField(row.caps, margin: .beside(trailing: half)) { key in
                    store.setShortcut(row.command, key: key, when: row.when, replacing: row)
                }
                menu(margin: .beside(leading: half))
            }
        }
    }

    private func menu(margin: EdgeInsets) -> some View {
        ActionMenu(icon: .ellipsis, help: "What to do with the shortcut", size: .large, margin: margin) {
            if !row.key.isEmpty {
                MenuItem(row.when.isEmpty ? "Add a Condition" : "Edit the Condition", symbol: .pencil) { editingCondition = true }
                MenuItem("Add Another Shortcut", symbol: .plus) { addAnother(row.command) }
            }
            if row.resettable {
                MenuItem("Reset to Default", symbol: .undo2) { store.resetShortcut(row.command) }
            }
            if !row.key.isEmpty {
                Divider()
                MenuItem("Remove", symbol: .trash2, role: .destructive) { store.removeShortcut(row) }
            }
        }
        .disabled(row.key.isEmpty && !row.resettable)
    }
}

/// A shortcut being added: its command, its keys and its condition, kept once all are right.
private struct NewShortcutRow: View {
    @Environment(AppStore.self) private var store
    @State var command: String?
    let done: () -> Void
    @State private var key = ""
    @State private var when = ""
    @State private var check = ShortcutCheck()
    @State private var editingCondition = false

    private var label: String? {
        store.shortcuts.commands.first { $0.id == command }?.label
    }

    var body: some View {
        SettingsRow {
            VStack(alignment: .leading, spacing: 2) {
                ActionMenu(
                    label ?? "Choose a Command", variant: .ghost, size: .large, padding: commandPadding,
                    tint: label == nil ? nil : .themeForeground
                ) {
                    ForEach(store.shortcuts.groups) { group in
                        Section(group.title) {
                            ForEach(commands(of: group), id: \.id) { choice in
                                Button(choice.label) { command = choice.id }
                            }
                        }
                    }
                }
                ConditionButton(when: when, padding: commandPadding) { editingCondition = true }
            }
            .padding(.leading, scaled(8) - settingsInset)
            .popover(isPresented: $editingCondition, arrowEdge: .bottom) {
                ConditionEditor(key: key, row: nil, when: when) { changed in
                    when = changed
                    editingCondition = false
                } cancel: {
                    editingCondition = false
                }
            }
        } controls: { half in
            ConflictMark(conflicts: check.conflicts)
            HStack(spacing: 0) {
                ShortcutField(check.caps, placeholder: "Record Keys", margin: .beside(trailing: half)) { key = $0 }
                ActionButton("Add", variant: .primary, size: .large, margin: .beside(leading: half, trailing: half)) {
                    guard let command else { return }
                    store.setShortcut(command, key: key, when: when)
                    done()
                }
                .disabled(command == nil || key.isEmpty || check.whenError != nil)
                ActionButton(icon: .x, help: "Cancel", size: .large, margin: .beside(leading: half), action: done)
            }
        }
        .task(id: "\(key)\u{0}\(when)") {
            guard !key.isEmpty else { return }
            store.checkShortcut(key: key, when: when, row: nil) { check = $0 }
        }
    }

    private let commandPadding: CGFloat = 10

    private func commands(of group: ShortcutGroup) -> [(id: String, label: String)] {
        var seen: Set<String> = []
        return group.rows.compactMap { row in
            seen.insert(row.command).inserted ? (row.command, row.label) : nil
        }
    }
}

/// The condition under a shortcut's name, which opens it to edit.
private struct ConditionButton: View {
    let when: String
    var padding: CGFloat?
    let edit: () -> Void

    var body: some View {
        ActionButton(when.isEmpty ? "Always" : "When \(when)", variant: .ghost, size: .small, padding: padding, opens: true, action: edit)
            .truncationMode(.tail)
            .tooltip(when.isEmpty ? "Runs wherever the keys are pressed. Click to add a condition." : "Runs only while this holds. Click to edit it.")
    }
}

/// Says which other commands take the same keys.
private struct ConflictMark: View {
    let conflicts: [String]

    var body: some View {
        if !conflicts.isEmpty {
            Image(.triangleAlert, size: .md)
                .foregroundStyle(Color.themeWarning)
                .tooltip("Also on \(conflicts.joined(separator: ", ")). Where both can run, the one added last wins.")
        }
    }
}

/// Where a shortcut runs: names joined by ! for not, && for and, || for or, and parentheses.
private struct ConditionEditor: View {
    @Environment(AppStore.self) private var store
    /// The keys it is checked with, for the commands they would clash with there.
    let key: String
    let row: ShortcutRow?
    @State var when: String
    let save: (String) -> Void
    let cancel: () -> Void
    @State private var check = ShortcutCheck()
    @FocusState private var typing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text("When")
                    .font(.ui(.sm, weight: .semibold))
                Text("The shortcut runs only while this holds. Join names with ! for not, && for and, || for or.")
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
            InputField("Always", text: $when, size: .large, monospaced: true, focus: $typing)
                .onReturn(submitting: check.whenError == nil) { save(when.trimmingCharacters(in: .whitespaces)) }
            if let error = check.whenError {
                note(error, symbol: .circleX, color: .themeDestructive)
            } else if !check.unknown.isEmpty {
                note("Motile doesn't know \(check.unknown.joined(separator: ", ")), which never holds.", symbol: .triangleAlert, color: .themeWarning)
            }
            HStack(spacing: 0) {
                ActionMenu("Add", icon: .plus, variant: .outline, margin: .beside(trailing: 8)) {
                    Section("While") {
                        ForEach(store.shortcuts.conditions, id: \.self) { name in
                            Button(name) { add(name) }
                        }
                    }
                    Section("Unless") {
                        ForEach(store.shortcuts.conditions, id: \.self) { name in
                            Button("!\(name)") { add("!\(name)") }
                        }
                    }
                }
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(leading: 8, trailing: 4), action: cancel)
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4)) { save(when.trimmingCharacters(in: .whitespaces)) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(check.whenError != nil)
            }
        }
        .padding(16)
        .frame(width: 420)
        .onAppear { typing = true }
        .task(id: when) {
            store.checkShortcut(key: key, when: when, row: row) { check = $0 }
        }
    }

    private func add(_ name: String) {
        let written = when.trimmingCharacters(in: .whitespaces)
        when = written.isEmpty ? name : "\(written) && \(name)"
    }

    private func note(_ text: String, symbol: Symbol, color: Color) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(symbol, size: .sm)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.ui(.xs))
        .foregroundStyle(color)
    }
}
#endif
