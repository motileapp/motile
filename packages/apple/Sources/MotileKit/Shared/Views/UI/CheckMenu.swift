import SwiftUI

/// One of the things a `CheckMenu` turns on and off.
struct Check: Identifiable {
    let id: String
    let title: String
    let checked: Bool
    let toggle: () -> Void
}

/// A menu of things to turn on and off. It stays open while they are picked, which no system
/// menu does on the Mac, so it is drawn by the view with `dropdowns()` around it.
struct CheckMenu: View {
    private let title: String
    private let icon: Symbol?
    private let help: String
    private let variant: ButtonVariant
    private let size: ControlSize
    private let tint: Color?
    private let checks: [Check]
    /// Room around it that takes its presses, as a button's `margin`.
    private let margin: EdgeInsets
    @State private var open = false

    init(
        _ title: String, icon: Symbol? = nil, help: String, variant: ButtonVariant = .ghost, size: ControlSize = .regular,
        tint: Color? = nil, margin: EdgeInsets = EdgeInsets(), checks: [Check]
    ) {
        self.title = title
        self.icon = icon
        self.help = help
        self.variant = variant
        self.size = size
        self.tint = tint
        self.margin = margin
        self.checks = checks
    }

    var body: some View {
        ActionButton(title, icon: icon, help: help, variant: variant, size: size, selected: open, opens: true, tint: tint, margin: margin) {
            show(true)
        }
        .background {
            Color.clear
                .padding(margin)
                .anchorPreference(key: OpenDropdown.self, value: .bounds) { anchor in
                    guard open else { return nil }
                    return OpenDropdown.Shown(anchor: anchor, content: AnyView(card)) { show(false) }
                }
        }
    }

    private func show(_ shown: Bool) {
        withAnimation(.easeOut(duration: 0.12)) { open = shown }
    }

    private var card: some View {
        CheckList(checks: checks)
    }
}

/// The checks a `CheckMenu` drops, which the keys go through as the pointer does.
private struct CheckList: View {
    let checks: [Check]
    @State private var navigator = Navigator()
    @State private var scrollTarget: Int?

    var body: some View {
        let items = checks.map { NavItem($0.title) }
        ScrollViewReader { proxy in
            ViewThatFits(in: .vertical) {
                list(items)
                ScrollView { list(items) }
            }
            .onChange(of: scrollTarget) { _, target in
                guard let target, checks.indices.contains(target) else { return }
                scrollTarget = nil
                proxy.scrollTo(checks[target].id)
            }
        }
        .frame(minWidth: 160)
        .fixedSize(horizontal: true, vertical: false)
        .dropdownCard()
        .dropdownKeys { key in
            let outcome = navigator.key(key, items: items, mode: .menu)
            switch outcome {
            case .moved: scrollTarget = navigator.highlighted
            case .activate(let index): checks[index].toggle()
            default: break
            }
            return outcome
        }
    }

    private func list(_ items: [NavItem]) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(checks.enumerated()), id: \.element.id) { index, check in
                row(check)
                    .dropdownItem(index, navigator: $navigator, items: items) { check.toggle() }
                    .id(check.id)
            }
        }
        .padding(DropdownList.edges)
    }

    private func row(_ check: Check) -> some View {
        HStack(spacing: DropdownList.gap) {
            Text(check.title)
                .lineLimit(1)
            Spacer(minLength: 12)
            Image(.check, size: DropdownList.check)
                .opacity(check.checked ? 1 : 0)
        }
        .dropdownRow()
    }
}

/// The dropdown that is open: what it shows, the button it hangs from or stands on, and how to
/// close it.
struct OpenDropdown: PreferenceKey {
    /// The room between a dropdown and its button's light.
    static let gap: CGFloat = 6
    /// The least room a dropdown leaves between itself and the window's edges.
    static let margin: CGFloat = 8

    struct Shown {
        let anchor: Anchor<CGRect>
        let content: AnyView
        /// It opens above the button where it fits, as what the composer's buttons open does.
        var up = false
        /// It lines up with the button's trailing edge rather than its leading one.
        var trailing = false
        /// What Esc does: one level, as a menu open inside the dropdown.
        let close: () -> Void
        /// What a press around the dropdown does, when it closes more than Esc does.
        var closeAll: (() -> Void)?
    }

    static var defaultValue: Shown? { nil }

    static func reduce(value: inout Shown?, nextValue: () -> Shown?) {
        value = nextValue() ?? value
    }
}

/// What the open dropdown's list does with a key while the list has the keys, as its navigator
/// says. A dropdown without one, or whose search field has the keys, leaves them to Esc.
struct DropdownKeys: PreferenceKey {
    static var defaultValue: ((NavKey) -> NavOutcome)? { nil }

    static func reduce(value: inout ((NavKey) -> NavOutcome)?, nextValue: () -> ((NavKey) -> NavOutcome)?) {
        value = nextValue() ?? value
    }

    /// Whether the open dropdown took the key: every key is its list's, and without a list Esc
    /// closes it.
    static func take(_ key: NavKey, by list: ((NavKey) -> NavOutcome)?, close: () -> Void) -> Bool {
        guard let list else {
            guard key == .escape else { return false }
            close()
            return true
        }
        if list(key) == .close { close() }
        return true
    }
}

private extension AnyTransition {
    /// Fades, and lets presses through to its button as soon as it closes.
    static let dropdown = opacity.combined(with: .modifier(active: PressesThrough(on: true), identity: PressesThrough(on: false)))
}

private struct PressesThrough: ViewModifier {
    let on: Bool

    func body(content: Content) -> some View {
        content.allowsHitTesting(!on)
    }
}

extension View {
    /// Draws the dropdown open inside it under its button, over everything else. A click or a tap
    /// anywhere else only closes it, and so does Esc. Only one of the layers that draw them draws
    /// the `HungDropdown`, the one `hung` is true of.
    func dropdowns(hung drawsHung: Bool = true) -> some View {
        overlayPreferenceValue(OpenDropdown.self) { open in
            if let open {
                DropdownLayer(open: open)
                    .appearing(.dropdown)
            } else if drawsHung, let hung = HungDropdown.shared.shown {
                DropdownLayer(hung: hung)
                    .appearing(.dropdown)
            }
        }
    }

    /// Drops `content` from it while `shown`, the button's light standing `inset` inside its
    /// frame, lined up with its `trailing` edge or its leading one, and calls `close` when a click
    /// lands elsewhere or Esc is pressed.
    func dropdown(
        _ shown: Bool, inset: EdgeInsets = EdgeInsets(), trailing: Bool = false, close: @escaping () -> Void,
        @ViewBuilder content: @escaping () -> some View
    ) -> some View {
        background {
            Color.clear
                .anchorPreference(key: OpenDropdown.self, value: .bounds) { anchor in
                    shown ? OpenDropdown.Shown(anchor: anchor, content: AnyView(content()), trailing: trailing, close: close) : nil
                }
                .padding(inset)
        }
    }

    /// Gives the dropdown it lies in the keys, while it is open, for `handle` to say what they do.
    func dropdownKeys(_ handle: @escaping (NavKey) -> NavOutcome) -> some View {
        preference(key: DropdownKeys.self, value: handle)
    }

    /// The look of what drops from a button or lies over the window: the popover's colour, a line
    /// around it and a faint shadow under it. Its corners are concentric with the lights of a
    /// dropdown's rows, `DropdownList.padding` in from them.
    func dropdownCard(radius: CGFloat = DropdownList.radius) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return clipShape(shape)
            .background {
                shape
                    .fill(Color.themePopover)
                    .shadow(.md)
            }
            .overlay { shape.strokeBorder(Color.themeBorderPopover, lineWidth: 1) }
            .environment(\.surface, .popover)
    }
}

/// A dropdown that hangs from a view outside SwiftUI, as a transcript row's button, at that
/// view's frame in its window, which follows the view while the dropdown is open.
@Observable
final class HungDropdown {
    static let shared = HungDropdown()

    struct Shown {
        /// The view's frame in its window, from the window's top left corner.
        var frame: CGRect
        /// The transcript's column the view lies in, across the window.
        var column: ClosedRange<CGFloat>?
        let content: AnyView
    }

    private(set) var shown: Shown?
    @ObservationIgnored private weak var source: PlatformView?
    /// The part of the view it hangs from, or all of it.
    @ObservationIgnored private var part: CGRect?
    @ObservationIgnored private var closed: (() -> Void)?

    private init() {}

    func isOpen(from view: PlatformView, part: CGRect? = nil) -> Bool {
        shown != nil && source === view && (part == nil || self.part == part)
    }

    /// Opens `content` under `view`, or under `part` of it, or closes it when it is open from
    /// there already. `closed` is told when it closes.
    func toggle(from view: PlatformView, part: CGRect? = nil, content: AnyView, closed: @escaping () -> Void) {
        guard !isOpen(from: view, part: part) else { return close() }
        close()
        guard let frame = Self.frame(of: view, part: part) else { return closed() }
        source = view
        self.part = part
        self.closed = closed
        shown = Shown(frame: frame, column: view.transcriptColumn(in: nil), content: content)
    }

    /// Moves the dropdown with the view it hangs from, which scrolled or was laid out again.
    func follow(_ view: PlatformView) {
        guard isOpen(from: view) else { return }
        guard let frame = Self.frame(of: view, part: part) else { return close() }
        shown?.frame = frame
        shown?.column = view.transcriptColumn(in: nil)
    }

    /// Moves the dropdown with whatever it hangs from.
    func followSource() {
        guard let source else { return }
        follow(source)
    }

    func close() {
        guard shown != nil else { return }
        shown = nil
        source = nil
        part = nil
        let closed = closed
        self.closed = nil
        closed?()
    }

    private static func frame(of view: PlatformView, part: CGRect?) -> CGRect? {
        guard let window = view.window else { return nil }
        let inWindow = view.convert(part ?? view.bounds, to: nil)
        #if os(macOS)
        let height = window.contentView?.bounds.height ?? window.frame.height
        return CGRect(x: inWindow.minX, y: height - inWindow.maxY, width: inWindow.width, height: inWindow.height)
        #else
        _ = window
        return inWindow
        #endif
    }
}

private struct DropdownLayer: View {
    private let content: AnyView
    private let up: Bool
    private let trailing: Bool
    private let close: () -> Void
    private let closeAll: (() -> Void)?
    private let place: (GeometryProxy) -> CGRect
    private let column: (GeometryProxy) -> ClosedRange<CGFloat>?

    init(open: OpenDropdown.Shown) {
        content = open.content
        up = open.up
        trailing = open.trailing
        close = open.close
        closeAll = open.closeAll
        place = { $0[open.anchor] }
        column = { _ in nil }
    }

    init(hung: HungDropdown.Shown) {
        content = hung.content
        up = false
        trailing = false
        close = { HungDropdown.shared.close() }
        closeAll = nil
        place = { proxy in
            let origin = proxy.frame(in: .global).origin
            return hung.frame.offsetBy(dx: -origin.x, dy: -origin.y)
        }
        column = { proxy in
            let left = proxy.frame(in: .global).minX
            return hung.column.map { $0.lowerBound - left ... $0.upperBound - left }
        }
    }

    /// Takes every press around the dropdown, which only closes it, as a menu does.
    @ViewBuilder private var backdrop: some View {
        #if os(macOS)
        DropdownBackdropView(close: closeAll ?? close)
        #else
        Color.clear
            .contentShape(Rectangle())
            .onTapGesture(perform: closeAll ?? close)
        #endif
    }

    var body: some View {
        GeometryReader { proxy in
            ZStack {
                backdrop
                DropdownPlacement(button: place(proxy), column: column(proxy), up: up, trailing: trailing) { content }
            }
        }
        .backgroundPreferenceValue(DropdownKeys.self) { list in
            DropdownKeyCatcher(list: list, close: close)
        }
    }
}

#if os(macOS)
/// Takes the keys before the shortcuts and the view with the keys see them, so that the dropdown's
/// list gets them and Esc closes the dropdown and not what it lies on. Keys held with ⌘, ⌃ or ⌥
/// go on.
struct DropdownKeyCatcher: NSViewRepresentable {
    let list: ((NavKey) -> NavOutcome)?
    let close: () -> Void

    final class Catcher: NSView {
        /// How many dropdowns are open, so that what they lie on, as a modal, leaves Esc to them.
        static var open = 0
        var take: (NavKey) -> Bool = { _ in false }
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        func start() {
            guard monitor == nil else { return }
            Self.open += 1
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, let key = NavKey(event), self.take(key) else { return event }
                return nil
            }
        }

        func stop() {
            guard let monitor else { return }
            Self.open -= 1
            NSEvent.removeMonitor(monitor)
            self.monitor = nil
        }
    }

    func makeNSView(context: Context) -> Catcher {
        let catcher = Catcher()
        catcher.start()
        return catcher
    }

    func updateNSView(_ catcher: Catcher, context: Context) {
        let (list, close) = (list, close)
        catcher.take = { DropdownKeys.take($0, by: list, close: close) }
    }

    static func dismantleNSView(_ catcher: Catcher, coordinator: ()) {
        catcher.stop()
    }
}
#else
/// Takes a hardware keyboard's keys for the dropdown's list while it is open. A dropdown without a
/// list leaves the keyboard where it is.
private struct DropdownKeyCatcher: View {
    let list: ((NavKey) -> NavOutcome)?
    let close: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        if let list {
            Color.clear
                .focusable()
                .focusEffectDisabled()
                .focused($focused)
                .onKeyPress(phases: [.down, .repeat]) { press in
                    guard let key = NavKey(press), DropdownKeys.take(key, by: list, close: close) else { return .ignored }
                    return .handled
                }
                .onAppear {
                    DispatchQueue.main.async { focused = true }
                }
        }
    }
}
#endif

/// Where what opens from a button in the transcript stands across it.
enum DropdownAcross {
    /// The left edge of a card `width` wide: at the button's leading edge, or as far in as lines the
    /// card up with its trailing one where that keeps more of the card inside `column`, and slid into
    /// the column where it still leaves it but fits.
    static func left(width: CGFloat, button: CGRect, column: ClosedRange<CGFloat>) -> CGFloat {
        let (leading, trailing) = (button.minX, button.maxX - width)
        let inside = { (left: CGFloat) in min(left + width, column.upperBound) - max(left, column.lowerBound) }
        let left = inside(trailing) > inside(leading) + 0.5 ? trailing : leading
        guard width <= column.upperBound - column.lowerBound else { return left }
        return max(column.lowerBound, min(left, column.upperBound - width))
    }
}

/// Places a dropdown against its button: on the side it prefers, `up` or under it, unless it only
/// fits on the other, which has more room; lined up with the button's leading or `trailing` edge,
/// or in the transcript's `column` with the one that keeps more of it inside the column; and slid back inside the window where it would leave it. One too tall for its side is cut to
/// it, to scroll.
private struct DropdownPlacement: Layout {
    private static let gap = OpenDropdown.gap
    private static let margin = OpenDropdown.margin

    let button: CGRect
    let column: ClosedRange<CGFloat>?
    let up: Bool
    let trailing: Bool

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let card = subviews.first else { return }
        let width = max(0, bounds.width - 2 * Self.margin)
        let below = bounds.height - button.maxY - Self.gap - Self.margin
        let above = button.minY - Self.gap - Self.margin
        let natural = card.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        let opensUp = up ? natural <= above || above >= below : natural > below && above > below
        let room = max(0, opensUp ? above : below)
        let size = card.sizeThatFits(ProposedViewSize(width: width, height: min(natural, room)))
        let aligned = column.map { DropdownAcross.left(width: size.width, button: button, column: $0) }
            ?? (trailing ? button.maxX - size.width : button.minX)
        let x = max(Self.margin, min(aligned, bounds.width - Self.margin - size.width))
        let y = opensUp ? button.minY - Self.gap - size.height : button.maxY + Self.gap
        card.place(at: CGPoint(x: bounds.minX + x, y: bounds.minY + y), proposal: ProposedViewSize(size))
    }
}
