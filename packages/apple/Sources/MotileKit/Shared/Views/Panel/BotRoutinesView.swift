import SwiftUI

/// A bot's routines: what each does by itself and when, switched on or off, and the way to a new one.
struct BotRoutinesSurface: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo

    var body: some View {
        VStack(spacing: 0) {
            PanelBar {
                Text(bot.routines.count == 1 ? "1 routine" : "\(bot.routines.count) routines")
                    .font(.ui(.xs, weight: .medium))
                    .foregroundStyle(Color.themeMutedForeground)
                Spacer(minLength: 4)
                ActionButton("New", icon: .plus, help: "New routine", variant: .ghost) { store.newRoutineBotID = bot.id }
                    .disabled(bot.deleting || bot.outOfReach)
            }
            if bot.routines.isEmpty {
                PanelMessage(text: "No routines yet. Ask \(bot.name) to do something on a schedule, or make one here.")
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(bot.routines) { routine in
                            RoutineRow(bot: bot, routine: routine)
                        }
                    }
                    .padding(.vertical, 6)
                }
            }
        }
    }
}

/// A routine: its symbol, its name, when it runs, how it last went and when it runs next, and its switch.
private struct RoutineRow: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    let routine: RoutineInfo

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(routine.symbol, size: .md)
                .foregroundStyle(routine.enabled ? Color.themeForeground : Color.themeMutedStrongerForeground)
                .frame(height: scaled(20))
            VStack(alignment: .leading, spacing: 2) {
                Text(routine.name)
                    .font(.ui(.sm, weight: .medium))
                    .foregroundStyle(routine.enabled ? Color.themeForeground : Color.themeMutedForeground)
                    .frame(minHeight: scaled(20))
                    .lineLimit(1)
                Text(routine.triggerText)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
                Text([routine.statusText, routine.nextText].compactMap { $0 }.joined(separator: " · "))
                    .font(.ui(.xs))
                    .foregroundStyle(routine.paused ? Color.themeWarning : routine.running ? Color.themeProcess : Color.themeMutedStrongerForeground)
            }
            .lineLimit(2)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            Switch(isOn: Binding(get: { routine.enabled }, set: { store.setRoutine(routine, of: bot, enabled: $0) }))
                .frame(height: scaled(20))
                .accessibilityLabel(routine.enabled ? "Switch \(routine.name) off" : "Switch \(routine.name) on")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .contentShape(Rectangle())
        .contextMenu {
            Button("Run Now") { store.runRoutine(routine, of: bot) }
                .disabled(routine.running)
            if !routine.builtIn {
                Button("Delete", role: .destructive) { store.deleteRoutine(routine, of: bot) }
            }
        }
    }
}

/// When a new routine runs.
private enum RoutineWhen: String, CaseIterable {
    case daily, weekly, every, watch

    var title: String {
        switch self {
        case .daily: "Every Day"
        case .weekly: "Weekly"
        case .every: "Repeating"
        case .watch: "Watch"
        }
    }
}

/// A routine made by hand: its name, what the bot is told, and when it runs. Asking the bot in its
/// chat makes the same.
struct NewRoutineForm: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var name = ""
    @State private var prompt = ""
    @State private var when = RoutineWhen.daily
    @State private var time = "09:00"
    @State private var days: Set<String> = ["mon"]
    @State private var minutes = 60
    @State private var check = ""
    @State private var creating = false

    private static let days = [("mon", "Mon"), ("tue", "Tue"), ("wed", "Wed"), ("thu", "Thu"), ("fri", "Fri"), ("sat", "Sat"), ("sun", "Sun")]
    private static let intervals = [(15, "Every 15 Min"), (30, "Every 30 Min"), (60, "Every Hour"), (120, "Every 2 Hours"), (360, "Every 6 Hours"), (720, "Every 12 Hours")]

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 16) {
            Text("New Routine")
                .font(.ui(.lg, weight: .semibold))
            fields
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .sharing(8, at: 0, of: 2)) { store.newRoutineBotID = nil }
                    .keyboardShortcut(.cancelAction)
                create
                    .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 4)
        }
        .padding(20)
        .frame(width: 440)
        .disabled(creating)
        #else
        NavigationStack {
            SettingsList {
                Section {
                    TextField("Check the deploys", text: $name)
                } header: {
                    Text("Name")
                }
                Section {
                    TextField("Check last night's deploys and tell me how they went.", text: $prompt, axis: .vertical)
                        .lineLimit(3...8)
                } header: {
                    Text("What \(bot.name) does")
                } footer: {
                    Text("What it is told each time the routine runs.")
                }
                segmentsSection("When") { whenSegments }
                schedule
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("New Routine")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(help: "Create routine", pending: creating) { submit() }
                        .disabled(!complete)
                }
            }
        }
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        #endif
    }

    #if os(iOS)
    /// When it runs, under the segments, each part a section of its own.
    @ViewBuilder private var schedule: some View {
        switch when {
        case .daily:
            Section { TimeField("At", time: $time) }
        case .weekly:
            segmentsSection("On") { daySegments }
            Section { TimeField("At", time: $time) }
        case .every:
            Section { intervalPicker }
        case .watch:
            Section {
                TextField("git log -1 --format=%h", text: $check)
                    .font(.body.monospaced())
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            } header: {
                Text("Check")
            } footer: {
                Text("A command run in its home folder, or a web address. It runs when what this returns changes.")
            }
            Section { intervalPicker }
        }
    }

    /// Segments as wide as the rows, under their title. They lie in the section's header, as a
    /// list's row would cut their track's ends to its own corners.
    private func segmentsSection(_ title: String, @ViewBuilder segments: () -> some View) -> some View {
        Section {
        } header: {
            VStack(alignment: .leading, spacing: 8) {
                Text(title)
                    .padding(.leading, 20)
                segments()
                    .textCase(nil)
            }
            .padding(.top, 8)
            .listRowInsets(EdgeInsets())
        }
    }

    private var intervalPicker: some View {
        Picker("How often", selection: $minutes) {
            ForEach(Self.intervals, id: \.0) { Text($0.1).tag($0.0) }
        }
    }
    #endif

    private var complete: Bool {
        trigger != nil && !name.trimmingCharacters(in: .whitespaces).isEmpty && !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var whenSegments: some View {
        Segmented(RoutineWhen.allCases.map { ($0.title, $0) }, selection: $when, fills: true)
    }

    private var daySegments: some View {
        Segmented(Self.days.map { ($0.1, $0.0) }, selected: days, fills: true) { day in
            if days.contains(day), days.count > 1 { days.remove(day) } else { days.insert(day) }
        }
    }

    #if os(macOS)
    private var create: some View {
        ActionButton("Create Routine", variant: .primary, pending: creating, margin: .sharing(8, at: 1, of: 2)) { submit() }
            .disabled(!complete)
    }

    @ViewBuilder private var fields: some View {
        FormField("Name") { InputField("Check the deploys", text: $name) }
        FormField("What \(bot.name) does", caption: "What it is told each time the routine runs.") {
            TextArea("Check last night's deploys and tell me how they went.", text: $prompt, lines: 3, maxLines: 8)
        }
        FormField("When") { whenSegments }
        switch when {
        case .daily:
            atField
        case .weekly:
            FormField("On") { daySegments }
            atField
        case .every:
            FormField("How often") { intervalSelect }
        case .watch:
            FormField("Check", caption: "A command run in its home folder, or a web address. It runs when what this returns changes.") {
                InputField("git log -1 --format=%h", text: $check, monospaced: true)
            }
            FormField("How often") { intervalSelect }
        }
    }

    private var intervalSelect: some View {
        Select(Self.intervals.map(\.1), selected: Self.intervals.firstIndex { $0.0 == minutes }) { minutes = Self.intervals[$0].0 }
    }

    private var atField: some View {
        FormField("At") { TimeField(time: $time) }
    }
    #endif

    /// "9:00" as the server takes it, "09:00". Nil for what isn't a time of day.
    private var clock: String? {
        let parts = time.trimmingCharacters(in: .whitespaces).split(separator: ":")
        guard parts.count == 2, let hour = Int(parts[0]), let minute = Int(parts[1]), (0..<24).contains(hour), (0..<60).contains(minute) else { return nil }
        return String(format: "%02d:%02d", hour, minute)
    }

    private var trigger: JSON? {
        switch when {
        case .daily:
            guard let clock else { return nil }
            return ["kind": "daily", "at": clock]
        case .weekly:
            guard let clock else { return nil }
            return ["kind": "weekly", "days": Self.days.map(\.0).filter(days.contains), "at": clock]
        case .every:
            return ["kind": "every", "minutes": minutes]
        case .watch:
            let check = check.trimmingCharacters(in: .whitespaces)
            guard !check.isEmpty else { return nil }
            let watched: JSON = check.hasPrefix("http://") || check.hasPrefix("https://") ? ["url": check] : ["command": check]
            return ["kind": "watch", "check": watched, "every_minutes": minutes]
        }
    }

    private func submit() {
        guard let trigger else { return }
        creating = true
        let routine: JSON = ["name": name.trimmingCharacters(in: .whitespaces), "prompt": prompt.trimmingCharacters(in: .whitespacesAndNewlines), "trigger": trigger]
        store.createRoutine(routine, for: bot) { made in
            creating = false
            guard made else { return }
            store.newRoutineBotID = nil
        }
    }
}
