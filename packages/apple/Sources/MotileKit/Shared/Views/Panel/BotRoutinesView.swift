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
                ActionButton("New", icon: .plus, help: "New routine", variant: .ghost) { store.openRoutineForm(of: bot) }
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
                    .padding(6)
                    .padding(.bottom, panelEndRoom - 6)
                }
            }
        }
    }
}

/// A routine: its symbol, its name, when it runs, how it last went and when it runs next, and its
/// switch. It opens the routine's form.
private struct RoutineRow: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    let routine: RoutineInfo

    var body: some View {
        Button { store.openRoutineForm(routine, of: bot) } label: { row }
            .buttonStyle(.highlight(inset: panelRowMargin))
            .accessibilityLabel("\(routine.name), \(routine.triggerText)")
            .contextMenu {
                Button("Edit") { store.openRoutineForm(routine, of: bot) }
                Button("Run Now") { store.runRoutine(routine, of: bot) }
                    .disabled(routine.running)
                if !routine.builtIn {
                    Button("Delete", role: .destructive) { store.deleteRoutine(routine, of: bot) }
                }
            }
    }

    private var row: some View {
        PanelItemRow(
            icon: routine.symbol, iconColor: routine.enabled ? .themeForeground : .themeMutedStrongerForeground,
            title: routine.name, titleColor: routine.enabled ? .themeForeground : .themeMutedForeground,
            lines: [
                PanelItemLine(text: routine.triggerText),
                PanelItemLine(
                    text: [routine.statusText, routine.nextText].compactMap { $0 }.joined(separator: " · "),
                    color: routine.paused ? .themeWarning : routine.running ? .themeProcess : .themeMutedStrongerForeground
                ),
            ],
            lineLimit: 2
        ) {
            Switch(isOn: Binding(get: { routine.enabled }, set: { store.setRoutine(routine, of: bot, enabled: $0) }))
                .accessibilityLabel(routine.enabled ? "Switch \(routine.name) off" : "Switch \(routine.name) on")
        }
    }
}

/// When a new routine runs.
private enum RoutineWhen: String, CaseIterable {
    case daily, weekly, every, watch

    init(kind: String) {
        self = Self(rawValue: kind) ?? .daily
    }

    var title: String {
        switch self {
        case .daily: "Every Day"
        case .weekly: "Weekly"
        case .every: "Repeating"
        case .watch: "Watch"
        }
    }
}

/// A routine made or changed by hand: its name, what the bot is told, and when it runs. Asking the
/// bot in its chat does the same.
struct RoutineForm: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    /// The routine it changes; none when it makes a new one.
    let routine: RoutineInfo?
    @State private var name: String
    @State private var prompt: String
    @State private var when: RoutineWhen
    @State private var time: String
    @State private var days: Set<String>
    @State private var minutes: Int
    @State private var check: String
    @State private var creating = false

    init(bot: BotInfo, routine: RoutineInfo?) {
        self.bot = bot
        self.routine = routine
        let schedule = routine?.schedule
        _name = State(initialValue: routine?.name ?? "")
        _prompt = State(initialValue: routine?.prompt ?? "")
        _when = State(initialValue: routine.map { RoutineWhen(kind: $0.kind) } ?? .daily)
        _time = State(initialValue: schedule.flatMap { $0.at.isEmpty ? nil : $0.at } ?? "09:00")
        _days = State(initialValue: Set(schedule?.days ?? []).isEmpty ? ["mon"] : Set(schedule?.days ?? []))
        _minutes = State(initialValue: schedule.flatMap { $0.minutes > 0 ? $0.minutes : nil } ?? 60)
        _check = State(initialValue: schedule?.check ?? "")
    }

    /// The intervals offered, with the routine's own when it is none of them.
    private var intervals: [(Int, String)] {
        Self.offered.contains { $0.0 == minutes } ? Self.offered : Self.offered + [(minutes, Self.label(minutes))]
    }

    /// "15 minutes", "1 hour", "3 days", "1 week".
    private static func label(_ minutes: Int) -> String {
        let (size, unit) = [(10_080, "week"), (1440, "day"), (60, "hour")].first { minutes % $0.0 == 0 } ?? (1, "minute")
        let count = minutes / size
        return "\(count) \(unit)\(count == 1 ? "" : "s")"
    }

    /// Whether it repeats every so many whole days, which then run at a time of day.
    private var repeatsByDay: Bool { minutes % 1440 == 0 }

    private var title: String { routine == nil ? "New Routine" : "Edit Routine" }

    private static let days = [("mon", "Mon"), ("tue", "Tue"), ("wed", "Wed"), ("thu", "Thu"), ("fri", "Fri"), ("sat", "Sat"), ("sun", "Sun")]
    private static let offered = [15, 30, 60, 120, 360, 720, 1440, 2880, 4320, 7200, 10_080].map { ($0, label($0)) }

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .font(.ui(.lg, weight: .semibold))
            FadingScroll(maxHeight: .infinity) {
                VStack(alignment: .leading, spacing: 16) { fields }
            }
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .sharing(8, at: 0, of: 2)) { store.closeRoutineForm() }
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
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(routine == nil ? "Create" : "Save", help: routine == nil ? "Create routine" : "Save routine", pending: creating) { submit() }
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
            Section {
                intervalPicker
                if repeatsByDay { TimeField("At", time: $time) }
            }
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
        Picker("Every", selection: $minutes) {
            ForEach(intervals, id: \.0) { Text($0.1).tag($0.0) }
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
        ActionButton(routine == nil ? "Create Routine" : "Save", variant: .primary, pending: creating, margin: .sharing(8, at: 1, of: 2)) { submit() }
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
            FormField("Every") { intervalSelect }
            if repeatsByDay { atField }
        case .watch:
            FormField("Check", caption: "A command run in its home folder, or a web address. It runs when what this returns changes.") {
                InputField("git log -1 --format=%h", text: $check, monospaced: true)
            }
            FormField("Every") { intervalSelect }
        }
    }

    private var intervalSelect: some View {
        Select(intervals.map(\.1), selected: intervals.firstIndex { $0.0 == minutes }) { minutes = intervals[$0].0 }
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
            guard repeatsByDay else { return ["kind": "every", "minutes": minutes] }
            guard let clock else { return nil }
            return ["kind": "every", "minutes": minutes, "at": clock]
        case .watch:
            let check = check.trimmingCharacters(in: .whitespaces)
            guard !check.isEmpty else { return nil }
            let watched: JSON = check.hasPrefix("http://") || check.hasPrefix("https://") ? ["url": check] : ["command": check]
            return ["kind": "watch", "check": watched, "every_minutes": minutes]
        }
    }

    private func submit() {
        guard let trigger else { return }
        let name = name.trimmingCharacters(in: .whitespaces)
        let prompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let routine else {
            creating = true
            store.createRoutine(["name": name, "prompt": prompt, "trigger": trigger], for: bot, done: finished)
            return
        }
        var change: JSON = [:]
        if name != routine.name { change["name"] = name }
        if prompt != routine.prompt { change["prompt"] = prompt }
        if scheduleChanged(from: routine) {
            change["trigger"] = trigger
            change["time_zone"] = TimeZone.current.identifier
        }
        guard !change.isEmpty else { return store.closeRoutineForm() }
        creating = true
        store.updateRoutine(routine, of: bot, change: change, done: finished)
    }

    private func scheduleChanged(from routine: RoutineInfo) -> Bool {
        let was = routine.schedule
        guard when == RoutineWhen(kind: routine.kind) else { return true }
        switch when {
        case .daily: return clock != was.at
        case .weekly: return clock != was.at || days != Set(was.days)
        case .every: return minutes != was.minutes || repeatsByDay && clock != was.at
        case .watch: return minutes != was.minutes || check.trimmingCharacters(in: .whitespaces) != was.check
        }
    }

    private func finished(_ done: Bool) {
        creating = false
        guard done else { return }
        store.closeRoutineForm()
    }
}
