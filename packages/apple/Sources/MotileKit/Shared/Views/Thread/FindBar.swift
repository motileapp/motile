import SwiftUI

/// Finding in the open thread, as a browser finds in a page: a card in the thread's top corner,
/// over the toast.
struct FindBar: View {
    @Environment(AppStore.self) private var store

    /// How far it stands from the top of the thread.
    static let gap: CGFloat = 6
    static let height = FindCard.height
    /// What it covers of the top of the transcript, with a little room under it.
    static let cover = gap + height + 8

    var body: some View {
        let find = store.find
        FindCard(
            placeholder: "Search in thread", query: Binding(get: { find.query }, set: { store.setFindQuery($0) }),
            label: find.label, count: find.count, focusRequests: find.focusRequests,
            step: { store.stepFind(back: $0) }, close: { store.closeFind() })
    }
}

/// The card finding shows, as a browser's: the field, how many matches there are and which one is
/// current, and the buttons that go to the one before and the next and close it. Its last button's
/// corner runs along the card's. Return goes to the next match, with Shift the one before.
struct FindCard: View {
    @Environment(AppStore.self) private var store
    @FocusState private var focused: Bool
    let placeholder: String
    @Binding var query: String
    let label: String
    let count: Int
    /// Asks the field to take the keys and select what it has, each time it goes up.
    let focusRequests: Int
    let step: (_ back: Bool) -> Void
    let close: () -> Void
    /// Esc in the field closes the card.
    var escapes = false
    var onFocus: (Bool) -> Void = { _ in }

    private static let radius = Radius.lg
    private static let margin = radius - ControlSize.regular.radius
    static let height = ControlSize.regular.height + 2 * margin

    var body: some View {
        HStack(spacing: 0) {
            InputField(placeholder, text: $query, icon: .search, variant: .bare, focus: $focused)
                .onReturn { step(Self.shiftHeld) }
                .onLineKey(.escape) {
                    guard escapes else { return .ignored }
                    close()
                    return .handled
                }
            if !label.isEmpty {
                Text(label)
                    .font(.ui(ControlSize.regular.textSize))
                    .monospacedDigit()
                    .foregroundStyle(count == 0 ? Color.themeMutedStrongerForeground : Color.themeMutedForeground)
                    .padding(.horizontal, ControlSize.regular.gap)
                    .fixedSize()
            }
            Rectangle()
                .fill(Color.themeBorderPopover)
                .frame(width: 1, height: ControlSize.regular.height - 2 * Self.margin)
                .padding(.horizontal, ControlSize.regular.gap)
            ActionButton(icon: .chevronUp, help: store.shortcuts.help("Previous match", "find.previous", in: ["findOpen"])) {
                step(true)
            }
            .disabled(count == 0)
            ActionButton(icon: .chevronDown, help: store.shortcuts.help("Next match", "find.next", in: ["findOpen"])) {
                step(false)
            }
            .disabled(count == 0)
            ActionButton(icon: .x, help: "Close") { close() }
        }
        .frame(height: ControlSize.regular.height)
        .padding(Self.margin)
        .frame(maxWidth: Platform.scale > 1 ? .infinity : 380)
        .background {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).fill(Color.themePopover)
        }
        .overlay {
            RoundedRectangle(cornerRadius: Self.radius, style: .continuous).strokeBorder(Color.themeBorderPopover, lineWidth: 1)
        }
        .environment(\.surface, .popover)
        .onChange(of: focusRequests, initial: true) {
            FieldFocus.take { focused = true }
        }
        .onChange(of: focused) { onFocus(focused) }
    }

    private static var shiftHeld: Bool {
        #if os(macOS)
        NSApp.currentEvent?.modifierFlags.contains(.shift) == true
        #else
        false
        #endif
    }
}

/// Gives a field the keys with what it has selected, so that what is typed replaces it, as a
/// browser's find does. A field that has just come in takes the keys only once it is in the
/// window, so it is asked a moment later, and what it selects waits for that.
enum FieldFocus {
    static func take(_ focus: @escaping () -> Void) {
        DispatchQueue.main.async {
            focus()
            #if os(macOS)
            DispatchQueue.main.async { NSApp.sendAction(#selector(NSText.selectAll(_:)), to: nil, from: nil) }
            #endif
        }
    }
}

/// The find bar and the toast in the thread's top corner, the bar first, on one layer that casts
/// one shadow behind both, so that neither shades the other.
struct ThreadCorner: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        VStack(alignment: .trailing, spacing: FindBar.gap) {
            if store.find.shown, store.selectedThread != nil {
                FindBar()
                    .appearing(.opacity.combined(with: .offset(y: -6)))
            }
            if let toast = store.openToast {
                ToastView(toast: toast)
                    .appearing(.opacity.combined(with: .offset(y: -6)))
            }
        }
        .compositingGroup()
        .shadow(.lg, .shadowStronger)
        .padding(.top, FindBar.gap)
        .padding(.horizontal, 14)
        .animation(.easeOut(duration: 0.15), value: store.toast)
        .animation(.easeOut(duration: 0.15), value: store.find.shown)
    }
}

extension AppStore {
    /// The text selected in the transcript, on one line, to find.
    var selectedTranscriptText: String? {
        #if os(macOS)
        let responder = NSApp.keyWindow?.firstResponder
        let selected: String? = (responder as? ProgramRowView)?.selectedText ?? (responder as? RowTextView).flatMap { view in
            let range = view.selectedRange()
            return range.length > 0 ? (view.string as NSString).substring(with: range) : nil
        }
        return FindQuery.from(selected)
        #else
        return nil
        #endif
    }
}
