import SwiftUI

/// A field that shows a time of day, written "9:30" in `time`. On iOS it opens the system's wheels
/// in a popover to pick another and looks as `DateField` does, with a clock at its end; on the Mac it
/// is the system's own time field, whose hours and minutes are typed or stepped. With a `label` on
/// iOS it is the system's row of a list instead: the label at its start and the time's pill at its end.
struct TimeField: View {
    @Binding private var time: String
    private let size: ControlSize
    private let label: String?
    @State private var picking = false
    @Environment(\.isEnabled) private var enabled

    init(_ label: String? = nil, time: Binding<String>, size: ControlSize = .regular) {
        _time = time
        self.size = size
        self.label = label
    }

    var body: some View {
        #if os(macOS)
        DatePicker("", selection: selection, displayedComponents: .hourAndMinute)
            .datePickerStyle(.stepperField)
            .labelsHidden()
            .fixedSize()
            .accessibilityLabel("Time")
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
