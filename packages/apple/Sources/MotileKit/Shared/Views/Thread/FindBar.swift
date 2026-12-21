import SwiftUI

/// Finding in the open thread, as a browser finds in a page: a card in the thread's top corner,
/// over the toast.
struct FindBar: View {
    @Environment(AppStore.self) private var store

    /// How far it stands from the top of the thread.
    static let gap: CGFloat = 6
    static let height = FindCard.height
    /// What it covers of the top of the transcript, with a little room under it.
    static var cover: CGFloat { gap + ThreadCorner.clearOfTopBar + height + 8 }

    var body: some View {
        let find = store.find
        FindCard(
            placeholder: "Search in thread", query: Binding(get: { find.query }, set: { store.setFindQuery($0) }),
            label: find.label, count: find.count, searching: !find.ready, focusRequests: find.focusRequests,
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
    /// Whether the search goes on through what isn't on this device, as a long thread's older turns.
    var searching = false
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
    /// The widest it is, wider than the toast and a notice.
    static let maxWidth: CGFloat = Platform.scale > 1 ? .infinity : 380

    var body: some View {
        HStack(spacing: 0) {
            InputField(placeholder, text: $query, icon: .search, variant: .bare, focus: $focused)
                .onReturn { step(Self.shiftHeld) }
                .onLineKey(.escape) {
                    guard escapes else { return .ignored }
                    close()
                    return .handled
                }
            if searching, !label.isEmpty {
                Spinner()
                    .padding(.leading, ControlSize.regular.gap)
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
        .frame(maxWidth: Self.maxWidth)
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

/// The find bar, the toast and a shortcut's notice in the thread's top corner, in that order, on
/// one layer that casts one shadow behind them all, so that none shades another. The toasts fade in
/// as they come down from the top bar, from behind the cards above them.
struct ThreadCorner: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        VStack(alignment: .trailing, spacing: FindBar.gap) {
            if store.find.shown, store.selectedThread != nil {
                FindBar()
                    .appearing(.opacity.combined(with: .offset(y: -6)))
            }
            if let toast = store.openToast {
                let serial = store.toastSerial
                ToastView(toast: toast)
                    .swipeAway(toward: [.trailing, .top], under: Self.underTopBar, key: serial, holding: { store.holdToasts($0, by: "toast") }) {
                        if store.toastSerial == serial { store.dismissToast() }
                    }
                    .appearing(.toast())
                    .zIndex(-1)
            }
            if let notice = store.notice {
                let serial = store.noticeSerial
                NoticeView(notice: notice)
                    .swipeAway(toward: [.trailing, .top], under: Self.underTopBar, key: serial, holding: { store.holdToasts($0, by: "notice") }) {
                        if store.noticeSerial == serial { store.dismissNotice() }
                    }
                    .appearing(.toast())
                    .zIndex(-2)
            }
        }
        .compositingGroup()
        .shadow(.lg, .shadowStronger)
        .padding(.top, FindBar.gap + Self.clearOfTopBar)
        .padding(.horizontal, Self.inset)
        .fadingUnderTopBar()
        // The cards under one that comes or goes move with it.
        .animation(store.openToast == nil ? .toastOut : .toast, value: store.openToast)
        .animation(store.notice == nil ? .toastOut : .toast, value: store.notice)
        .animation(.easeOut(duration: 0.15), value: store.find.shown)
        // A card that leaves stays where it was in the corner, not in the pane, so it goes out at
        // the pane's corner however wide the pane becomes meanwhile. The corner keeps its width as
        // the card leaves, so that it doesn't move from under it.
        .frame(maxWidth: FindCard.maxWidth + 2 * Self.inset, alignment: .topTrailing)
        .geometryGroup()
    }

    private static let inset: CGFloat = 14

    /// The top bar a card thrown up goes under, which fades it there.
    private static let underTopBar = Edge.Set.top

    /// How much lower the cards rest than right under the top bar, clear of what it does to the
    /// rows under it, so that it does nothing to them until they go under it.
    static var clearOfTopBar: CGFloat {
        FadingUnderTopBar.overBar ? 12 : TranscriptView.topFade - FindBar.gap
    }
}

/// Fades a card in the thread's corner out as it goes under the top bar: below the bar, as the
/// rows fade there, or on iOS 26 and later across the bar, under which the system blurs the rows.
private struct FadingUnderTopBar: ViewModifier {
    /// How far the top of the screen is above the cards.
    @State private var bar: CGFloat = 0

    static var overBar: Bool {
        #if os(iOS)
        if #available(iOS 26, *) { return true }
        #endif
        return false
    }

    func body(content: Content) -> some View {
        let fade = Self.overBar ? bar : TranscriptView.topFade
        // Reaches past the cards' sides and bottom, for one swiped out of them.
        content.mask {
            VStack(spacing: 0) {
                LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: fade)
                Color.black
            }
            .padding(EdgeInsets(top: Self.overBar ? -bar : 0, leading: -1000, bottom: -1000, trailing: -1000))
        }
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { bar = max(0, $0) }
    }
}

extension View {
    fileprivate func fadingUnderTopBar() -> some View { modifier(FadingUnderTopBar()) }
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
