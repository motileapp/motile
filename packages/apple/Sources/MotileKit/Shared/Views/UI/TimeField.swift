import SwiftUI

/// A field that shows a time of day, written "9:30" in `time`. On iOS it opens the system's wheels
/// in a popover to pick another and looks as `DateField` does, with a clock at its end; on the Mac it
/// looks as `Select` does and drops the day's quarter hours, the one it shows in the middle. With a
/// `label` on iOS it is the system's row of a list instead: the label at its start and the time's
/// pill at its end.
struct TimeField: View {
    @Binding private var time: String
    private let size: ControlSize
    private let label: String?
    @State private var picking = false
    @State private var hovering = false
    @Environment(\.isEnabled) private var enabled
    @Environment(\.surface) private var surface

    init(_ label: String? = nil, time: Binding<String>, size: ControlSize = .regular) {
        _time = time
        self.size = size
        self.label = label
    }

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
        if let label {
            DatePicker(label, selection: selection, displayedComponents: .hourAndMinute)
                .datePickerStyle(.compact)
                .tint(Color.themePrimary)
        } else {
            picker
        }
        #endif
    }

    #if os(iOS)
    private var picker: some View {
        Button { picking = true } label: {
            HStack(spacing: size.gap) {
                Text(clock.formatted(date: .omitted, time: .shortened))
                    .font(.ui(size.textSize))
                    .foregroundStyle(Color.themeForeground)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Image(.clock, size: size.smallSymbol)
                    .foregroundStyle(Color.themeMutedStrongerForeground)
            }
            .padding(.horizontal, size.padding - 2)
            .frame(height: size.height)
            .contentShape(Rectangle())
            .fieldFrame(size)
        }
        .buttonStyle(DimButtonStyle())
        .opacity(.disabled, when: !enabled)
        .accessibilityLabel("Time")
        .accessibilityValue(clock.formatted(date: .omitted, time: .shortened))
        .popover(isPresented: $picking) {
            DatePicker("", selection: selection, displayedComponents: .hourAndMinute)
                .datePickerStyle(.wheel)
                .labelsHidden()
                .frame(width: SystemPickerSize.wheels.width, height: SystemPickerSize.wheels.height)
                .padding(12)
                .presentationCompactAdaptation(.popover)
        }
    }
    #endif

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
