import SwiftUI

/// A time of day to pick, written "9:30" in `time`. On the Mac it is a field that looks as `Select`
/// does and drops the day's quarter hours, the one it shows in the middle. On iOS it is the system's
/// row of a list, as tall as the others: the `label` at its start and at its end the time's pill, as
/// far from the row's end as from its top and bottom, which opens the wheels.
struct TimeField: View {
    @Binding private var time: String
    #if os(macOS)
    private let size: ControlSize
    @State private var picking = false
    @State private var hovering = false
    @Environment(\.isEnabled) private var enabled
    @Environment(\.surface) private var surface

    init(time: Binding<String>, size: ControlSize = .regular) {
        _time = time
        self.size = size
    }
    #else
    private static let pillMargin: CGFloat = if #available(iOS 26, *) { 8 } else { 5 }
    private let label: String

    init(_ label: String, time: Binding<String>) {
        _time = time
        self.label = label
    }
    #endif

    var body: some View {
        #if os(macOS)
        var look = ControlLook(variant: .secondary, size: size)
        look.surface = surface
        look.lit = enabled && (hovering || picking)
        return Button { picking = true } label: {
            HStack(spacing: size.gap) {
                Text(Self.title(minutes))
                    .font(size.font)
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Image(.chevronDown, size: size.chevron, trimmed: true)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
            .padding(.leading, size.padding)
            .padding(.trailing, size.padding - size.chevronOutset)
            .frame(height: size.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background { look.background }
        .onHover { hovering = $0 }
        .opacity(.disabled, when: !enabled)
        .accessibilityLabel("Time")
        .accessibilityValue(Self.title(minutes))
        .dropdown(picking, close: { picking = false }) {
            TimeList(times: times, chosen: minutes) { minutes in
                time = String(format: "%d:%02d", minutes / 60, minutes % 60)
                picking = false
            }
        }
        #else
        DatePicker(label, selection: selection, displayedComponents: .hourAndMinute)
            .datePickerStyle(.compact)
            .tint(Color.themePrimary)
            .listRowInsets(EdgeInsets(top: Self.pillMargin, leading: 20, bottom: Self.pillMargin, trailing: Self.pillMargin))
        #endif
    }

    #if os(macOS)
    /// The times a Mac's list offers, a quarter of an hour apart, and `time` where it falls between.
    private var times: [Int] {
        let quarters = stride(from: 0, to: 24 * 60, by: 15).map { $0 }
        return quarters.contains(minutes) ? quarters : (quarters + [minutes]).sorted()
    }

    /// The minutes of the day `time` is.
    private var minutes: Int {
        let parts = Calendar.current.dateComponents([.hour, .minute], from: clock)
        return (parts.hour ?? 0) * 60 + (parts.minute ?? 0)
    }

    /// The time `minutes` into the day, as the clock here writes it.
    fileprivate static func title(_ minutes: Int) -> String {
        let day = Calendar.current.startOfDay(for: Date())
        return day.addingTimeInterval(TimeInterval(minutes * 60)).formatted(date: .omitted, time: .shortened)
    }
    #endif

    /// Today at `time`, as the wheels show it.
    private var clock: Date {
        let parts = time.split(separator: ":").compactMap { Int($0) }
        let (hour, minute) = parts.count == 2 ? (parts[0], parts[1]) : (9, 0)
        return Calendar.current.date(bySettingHour: hour, minute: minute, second: 0, of: Date()) ?? Date()
    }

    private var selection: Binding<Date> {
        Binding {
            clock
        } set: { date in
            let parts = Calendar.current.dateComponents([.hour, .minute], from: date)
            time = String(format: "%d:%02d", parts.hour ?? 0, parts.minute ?? 0)
        }
    }
}

#if os(macOS)
/// The times a `TimeField` drops on the Mac, a few rows of them at once, opened on the chosen one,
/// which the keys go through as the pointer does.
private struct TimeList: View {
    private static let rows: CGFloat = 8
    let times: [Int]
    let chosen: Int
    let pick: (Int) -> Void
    @State private var navigator = Navigator()
    @State private var scrollTarget: Int?

    var body: some View {
        let items = times.map { NavItem(TimeField.title($0)) }
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(times.enumerated()), id: \.element) { index, minutes in
                        row(minutes)
                            .dropdownItem(index, navigator: $navigator, items: items) { pick(minutes) }
                            .id(minutes)
                    }
                }
                .padding(DropdownList.edges)
            }
            .scrollIndicators(.never)
            .frame(height: DropdownList.rowHeight * Self.rows + DropdownList.edges.top + DropdownList.edges.bottom)
            .onAppear {
                navigator.open(items: items, chosen: times.firstIndex(of: chosen), fromKeys: false)
                proxy.scrollTo(chosen, anchor: .center)
            }
            .onChange(of: scrollTarget) { _, target in
                guard let target, times.indices.contains(target) else { return }
                scrollTarget = nil
                proxy.scrollTo(times[target])
            }
        }
        .frame(width: 140)
        .dropdownCard()
        .dropdownKeys { key in
            let outcome = navigator.key(key, items: items, mode: .menu)
            switch outcome {
            case .moved: scrollTarget = navigator.highlighted
            case .activate(let index): pick(times[index])
            default: break
            }
            return outcome
        }
    }

    private func row(_ minutes: Int) -> some View {
        HStack(spacing: DropdownList.gap) {
            Text(TimeField.title(minutes))
                .lineLimit(1)
            Spacer(minLength: 12)
            Image(.check, size: DropdownList.check)
                .opacity(minutes == chosen ? 1 : 0)
        }
        .dropdownRow()
    }
}
#endif
