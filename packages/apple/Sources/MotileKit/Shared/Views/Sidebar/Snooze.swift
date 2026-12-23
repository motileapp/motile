import CMotileCore
import SwiftUI

/// When a snooze ends, whenever it is picked, as the core reads and keeps it.
struct SnoozeChoice: Codable, Hashable {
    enum Kind: String, Codable {
        case hours, tomorrow
        case nextWeek = "next_week"
    }

    var kind: Kind
    var hours: Int?
    /// A time of day, "18:00".
    var at: String?
}

/// A choice as a snooze menu offers it now.
struct SnoozePreset: Decodable, Hashable {
    enum Shows: String, Decodable { case nothing, time, weekday }

    let label: String
    let until: Double
    let shows: Shows
    let choice: SnoozeChoice

    /// "12:00 PM", "Mon 9:00 AM", or nothing for an hour from now.
    var time: String? {
        let date = Date(timeIntervalSince1970: until)
        let time = date.formatted(date: .omitted, time: .shortened)
        switch shows {
        case .nothing: return nil
        case .time: return time
        case .weekday: return "\(date.formatted(.dateTime.weekday(.abbreviated))) \(time)"
        }
    }
}

/// The times of day the menus' days wake at, "09:00", which the settings change.
struct SnoozeTimes: Codable, Equatable {
    enum CodingKeys: String, CodingKey {
        case tomorrow
        case nextWeek = "next_week"
    }

    var tomorrow = ""
    var nextWeek = ""

    static let key = "threads.snoozeTimes"
    static let caption = "The time of day a snoozed thread wakes, on every device."
}

/// A time to snooze until, as the picker lists it for what is written.
struct SnoozeSuggestion: Decodable {
    let title: String
    let until: Double

    /// "Wed, Dec 30 at 9:00 AM", with its year when that isn't this one.
    var when: String {
        let date = Date(timeIntervalSince1970: until)
        let format = Date.FormatStyle.dateTime.weekday(.abbreviated).month(.abbreviated).day().hour().minute()
        let thisYear = Calendar.current.isDate(date, equalTo: Date(), toGranularity: .year)
        return date.formatted(thisYear ? format : format.year())
    }
}

enum Snooze {
    /// When a choice ends if it is picked now: the menu may have been built long before, and
    /// "In 1 Hour" means an hour from the click.
    static func until(_ choice: SnoozeChoice) -> Double? {
        struct Answer: Decodable { let until: Double? }
        return ask(["type": "until", "choice": json(choice)], Answer.self)?.until
    }

    /// When a snooze written as a day and a time ends, or why it can't.
    static func custom(day: Day, time: String) -> Result<Double, SnoozeError> {
        struct Answer: Decodable {
            let until: Double?
            let error: String?
        }
        let answer = ask(["type": "custom", "day": day.iso, "time": time], Answer.self)
        guard let answer, let until = answer.until else { return .failure(SnoozeError(message: answer?.error ?? "Pick a time.")) }
        return .success(until)
    }

    /// The times the user keeps, or Motile's own for those they don't.
    fileprivate static func times(kept: Any) -> SnoozeTimes {
        ask(["type": "times", "times": kept], SnoozeTimes.self) ?? SnoozeTimes()
    }

    fileprivate static func json(_ choice: SnoozeChoice) -> Any {
        guard let data = try? JSONEncoder().encode(choice), let json = try? JSONSerialization.jsonObject(with: data) else { return NSNull() }
        return json
    }

    fileprivate static func ask<Answer: Decodable>(_ question: JSON, _: Answer.Type) -> Answer? {
        guard let data = try? JSONSerialization.data(withJSONObject: question), let json = String(data: data, encoding: .utf8),
              let answer = json.withCString({ motile_snooze($0) }) else { return nil }
        defer { motile_free_string(answer) }
        return try? JSONDecoder().decode(Answer.self, from: Data(String(cString: answer).utf8))
    }
}

extension AppStore {
    private var keptSnoozeTimes: Any { preferences.values[SnoozeTimes.key] ?? NSNull() }

    /// What a snooze menu offers now, in the sections it draws.
    var snoozeMenu: [[SnoozePreset]] {
        struct Answer: Decodable { let sections: [[SnoozePreset]] }
        return Snooze.ask(["type": "menu", "times": keptSnoozeTimes], Answer.self)?.sections ?? []
    }

    /// What the picker lists for what is written: nothing when it can't be read.
    func snoozeSuggestions(_ text: String) -> [SnoozeSuggestion] {
        struct Answer: Decodable { let suggestions: [SnoozeSuggestion] }
        return Snooze.ask(["type": "suggestions", "text": text, "times": keptSnoozeTimes], Answer.self)?.suggestions ?? []
    }

    var snoozeTimes: SnoozeTimes {
        get { Snooze.times(kept: keptSnoozeTimes) }
        set { preferences.set(SnoozeTimes.key, encoding: newValue) }
    }

    /// Whether the times are other than Motile's own.
    var snoozeTimesChanged: Bool { snoozeTimes != Snooze.times(kept: NSNull()) }

    func resetSnoozeTimes() {
        preferences.set(SnoozeTimes.key, nil)
    }

    func editSnoozeTimes() {
        openSettingsLit(.general, target: "snooze")
    }
}

struct SnoozeError: Error {
    let message: String
}

/// The threads a custom snooze is being set for.
struct CustomSnooze: Identifiable, Hashable {
    let threadIDs: [String]
    let fromSidebar: Bool

    var id: String { threadIDs.joined(separator: ",") }
}

/// The times to snooze threads until, read when the menu opens, and the ways to pick another and to
/// change their times.
struct SnoozeItems: View {
    /// Given, not taken from the environment, since the app's menus have none.
    let store: AppStore
    let threadIDs: [String]
    var fromSidebar = false

    var body: some View {
        ForEach(store.snoozeMenu, id: \.self) { presets in
            Section {
                ForEach(presets, id: \.self) { preset in
                    DetailedMenuItem(title: preset.label, detail: preset.time) {
                        store.snooze(threadIDs, choice: preset.choice, fromSidebar: fromSidebar)
                    }
                }
            }
        }
        Section {
            Button("Custom") { store.openPanel(.snooze(CustomSnooze(threadIDs: threadIDs, fromSidebar: fromSidebar))) }
            Button("Edit") { store.editSnoozeTimes() }
        }
    }
}

/// A menu item with a detail: under its title on iOS, whose menus are too narrow for both on a line.
struct DetailedMenuItem: View {
    let title: String
    let detail: String?
    let perform: () -> Void

    var body: some View {
        #if os(iOS)
        if let detail {
            Button(action: perform) {
                Text(title)
                Text(detail)
            }
        } else {
            Button(title, action: perform)
        }
        #else
        Button(detail.map { "\(title) (\($0))" } ?? title, action: perform)
        #endif
    }
}

/// Snoozes threads until a day and a time picked from a calendar: a sheet on the Mac, a page of the
/// command panel on iOS.
struct SnoozeDateView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var closeModal
    let snooze: CustomSnooze
    @State private var day = Day(Date().addingTimeInterval(86400))
    @State private var time = "9:00"
    @State private var error: String?

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Snooze Until")
                .font(.ui(.lg, weight: .semibold))
            HStack(spacing: 8) {
                DateField(day.date.formatted(date: .abbreviated, time: .omitted), day: day, earliest: .today) { day = $0 }
                InputField("Time", text: $time)
                    .onReturn(submitting: true, submit)
                    .frame(width: 130)
            }
            if let error {
                Text(error)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeDestructive)
            }
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                ActionButton("Snooze", variant: .primary, margin: .beside(leading: 4)) { submit() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(maxWidth: 400)
        .onChange(of: day) { error = nil }
        .onChange(of: time) { error = nil }
    }
    #else
    var body: some View {
        SettingsList {
            Section {
                SnoozeCalendar(day: $day).equatable()
            }
            Section {
                TimeField("Time", time: $time)
            } footer: {
                if let error {
                    Text(error)
                        .foregroundStyle(Color.themeDestructive)
                }
            }
        }
        .contentMargins(.vertical, 20, for: .scrollContent)
        .listSectionSpacing(20)
        .navigationTitle("Pick a Date")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { SheetConfirmButton(help: "Snooze") { submit() } }
        }
        .onChange(of: day) { error = nil }
        .onChange(of: time) { error = nil }
    }
    #endif

    private func close() {
        #if os(macOS)
        closeModal()
        #else
        store.closePanel()
        #endif
    }

    private func submit() {
        switch Snooze.custom(day: day, time: time) {
        case .success(let until):
            store.snooze(snooze.threadIDs, until: until, fromSidebar: snooze.fromSidebar)
            close()
        case .failure(let failure):
            error = failure.message
        }
    }
}

#if os(iOS)
/// The system's calendar from today on. It turns back to the picked day's month whenever it is updated,
/// so the sheet around it never redraws it.
private struct SnoozeCalendar: View, Equatable {
    @Binding var day: Day
    @State private var date: Date

    init(day: Binding<Day>) {
        _day = day
        _date = State(initialValue: day.wrappedValue.date)
    }

    nonisolated static func == (_: Self, _: Self) -> Bool { true }

    var body: some View {
        DatePicker("Date", selection: $date, in: Day.today.date..., displayedComponents: .date)
            .datePickerStyle(.graphical)
            .onChange(of: date) { day = Day(date) }
    }
}
#endif
