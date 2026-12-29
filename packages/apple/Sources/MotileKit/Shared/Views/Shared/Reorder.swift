import SwiftUI

/// Where a dragged item lands among others along a line: in the slot whose middle is nearest its
/// own, so a neighbour makes way once the item is halfway across it, whatever their lengths.
/// `spans` are where the items lay when it lifted and `from` is its place among them; a slot is
/// counted among the others.
enum ReorderSlot {
    /// How much nearer another slot must be before the item leaves the one it would land in, so a
    /// pointer that trembles on the edge doesn't move the others to and fro.
    static let hysteresis: CGFloat = 4

    /// Where the item starts when it lies in `slot`.
    static func start(of slot: Int, from: Int, spans: [ClosedRange<CGFloat>]) -> CGFloat {
        slot <= from ? spans[slot].lowerBound : spans[slot].upperBound - length(spans[from])
    }

    /// The slot for an item whose middle is at `middle`, among `slots`, staying in `current` unless
    /// another is nearer by more than the hysteresis.
    static func nearest(to middle: CGFloat, from: Int, spans: [ClosedRange<CGFloat>], current: Int, among slots: ClosedRange<Int>) -> Int {
        let half = length(spans[from]) / 2
        let distance = { (slot: Int) in abs(start(of: slot, from: from, spans: spans) + half - middle) }
        guard let best = slots.min(by: { distance($0) < distance($1) }) else { return current }
        guard slots.contains(current), distance(current) - distance(best) <= hysteresis else { return best }
        return current
    }

    private static func length(_ span: ClosedRange<CGFloat>) -> CGFloat { span.upperBound - span.lowerBound }
}

/// A row or a column of views that can be dragged into other places among them, as the sidebar's
/// rows can. A lifted view is hidden where it lies and its copy is `Lifted` over the window, going
/// with the pointer along the stack only, while the others slide into the order it would leave. On
/// the Mac a hold or a pull lifts it; on iOS a hold does, and a hold that doesn't move brings up its
/// menu. Where the views lie is worked out from their frames when one lifted, so nothing that moves
/// is measured while it moves, and SwiftUI only hears of a lift, of the others making way and of
/// the drop, never of a move.
@Observable
final class Reorder {
    fileprivate let axis: Axis
    fileprivate let space = UUID()
    /// The order the views lie in while one is dragged.
    private(set) var order: [String]?
    /// The view that is hidden while its copy is carried.
    private(set) var dragged: String?
    /// The views of the stack, where one landed and how its copy is drawn.
    @ObservationIgnored fileprivate var stack = ReorderStack()
    /// Lies under the stack, in its coordinates, and finds it in its window.
    @ObservationIgnored fileprivate weak var anchor: PlatformView?
    @ObservationIgnored private var frames: [String: CGRect] = [:]
    /// Where each view lay along the axis when one lifted, in their order then.
    @ObservationIgnored private var spans: [ClosedRange<CGFloat>] = []
    @ObservationIgnored private var lift: (id: String, ids: [String], from: Int, frame: CGRect)?
    /// The slot the view would land in, among the others.
    @ObservationIgnored private var landing = 0
    @ObservationIgnored private var copy: Lifted?
    @ObservationIgnored private var settling = false

    init(_ axis: Axis) {
        self.axis = axis
    }

    /// The items in the order they lie in while one is dragged.
    func arranged<Item>(_ items: [Item], by id: (Item) -> String) -> [Item] {
        guard let order else { return items }
        let byID = Dictionary(items.map { (id($0), $0) }, uniquingKeysWith: { first, _ in first })
        guard byID.count == order.count, order.allSatisfy({ byID[$0] != nil }) else { return items }
        return order.compactMap { byID[$0] }
    }

    fileprivate func measured(_ id: String, _ frame: CGRect) {
        frames[id] = frame
    }

    /// Lifts the view: hides it, keeps where all of them lie and floats its copy where it lies.
    fileprivate func pickUp(_ id: String) {
        let ids = stack.ids
        guard dragged == nil, !settling, ids.contains(id), ids.allSatisfy({ frames[$0] != nil }), let frame = frames[id] else { return }
        guard let anchor, let window = anchor.window, let content = stack.copy(id) else { return }
        copy = Lifted(content, at: anchor.convert(frame, to: nil), in: window, light: stack.light, color: stack.color)
        guard copy != nil else { return }
        spans = ids.compactMap { frames[$0] }.map { start($0)...(start($0) + length($0)) }
        let from = ids.firstIndex(of: id) ?? 0
        lift = (id, ids, from, frame)
        landing = from
        order = ids
        dragged = id
    }

    /// Carries the copy `translation` from where the view lifted, and lets the others make way.
    fileprivate func carry(by translation: CGFloat) {
        guard let dragged, !settling, let lift else { return }
        place(at: start(lift.frame) + translation)
        let middle = start(lift.frame) + translation + length(lift.frame) / 2
        let landing = ReorderSlot.nearest(to: middle, from: lift.from, spans: spans, current: landing, among: 0...(spans.count - 1))
        guard landing != self.landing else { return }
        self.landing = landing
        var order = lift.ids
        order.remove(at: lift.from)
        order.insert(dragged, at: landing)
        withAnimation(.easeOut(duration: 0.2)) { self.order = order }
    }

    /// Lets the copy slide into the gap, then keeps the order.
    fileprivate func drop() {
        guard dragged != nil, !settling, let lift, let copy else { return }
        settling = true
        let move = stack.move
        copy.land(at: origin(at: ReorderSlot.start(of: landing, from: lift.from, spans: spans))) { [weak self] in
            self?.keep(move)
        }
    }

    /// Keeps the order the views lie in, without moving them, and lets go of the copy once the view
    /// shows again under it.
    private func keep(_ move: (String, Int) -> Void) {
        var still = Transaction()
        still.disablesAnimations = true
        withTransaction(still) {
            if let lift, order != nil, landing != lift.from {
                move(lift.id, landing)
            }
            dragged = nil
            order = nil
        }
        let copy = copy
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { copy?.remove() }
        self.copy = nil
        lift = nil
        settling = false
        #if os(macOS)
        pulled = false
        #endif
    }

    /// Floats the copy with its start along the axis at `start`, in the stack.
    private func place(at start: CGFloat) {
        copy?.move(to: origin(at: start))
    }

    /// Where the copy's origin is in the window when it starts at `start` along the axis.
    private func origin(at start: CGFloat) -> CGPoint {
        guard let lift, let anchor else { return .zero }
        let frame = lift.frame
        let moved = axis == .horizontal ? CGRect(x: start, y: frame.minY, width: frame.width, height: frame.height)
            : CGRect(x: frame.minX, y: start, width: frame.width, height: frame.height)
        return anchor.convert(moved, to: nil).origin
    }

    /// Where the view is laid out.
    fileprivate func frame(of id: String) -> CGRect? {
        frames[id]
    }

    private func start(_ frame: CGRect) -> CGFloat { axis == .horizontal ? frame.minX : frame.minY }
    private func length(_ frame: CGRect) -> CGFloat { axis == .horizontal ? frame.width : frame.height }

    #if os(macOS)
    /// How long a press is held before it lifts, and how far it is pulled.
    private static let hold: TimeInterval = 0.2
    private static let pull: CGFloat = 3
    @ObservationIgnored private var press: (id: String, start: CGPoint, hold: Timer)?
    @ObservationIgnored private var pulled = false
    @ObservationIgnored fileprivate var monitor: Any?
    /// The stack is put away, as the closed panel is: still laid out, under what the user sees.
    @ObservationIgnored fileprivate var putAway = false {
        didSet {
            guard putAway, !oldValue else { return }
            abandon()
        }
    }

    /// A view was carried, so the press that carried it is no click. A hold let go where it lifted
    /// still is one, as in the sidebar.
    var isMoving: Bool { dragged != nil && pulled }

    /// Follows the pointer itself, as the sidebar's table does: a hold or a pull on a view lifts it,
    /// and the copy goes with every move until the button is let go, wherever the pointer goes.
    fileprivate func handle(_ event: NSEvent) {
        guard let anchor, event.window === anchor.window else { return }
        let point = anchor.convert(event.locationInWindow, from: nil)
        switch event.type {
        case .leftMouseDown: pressed(at: point, event)
        case .leftMouseDragged: moved(to: point)
        case .leftMouseUp: released()
        default: break
        }
    }

    private func pressed(at point: CGPoint, _ event: NSEvent) {
        guard !putAway, dragged == nil, press == nil, !event.modifierFlags.contains(.control), let anchor else { return }
        // The anchor lies behind the stack, so what is under the pointer can't say whether the stack is.
        guard anchor.visibleRect.contains(point), !DropdownBackdrop.isShown(in: anchor.window), !ViewerCover.isShown(in: anchor.window) else { return }
        guard let id = stack.ids.first(where: { frames[$0]?.contains(point) == true }) else { return }
        let hold = Timer(timeInterval: Self.hold, repeats: false) { [weak self] _ in
            guard let self, let press else { return }
            pickUp(press.id)
        }
        RunLoop.main.add(hold, forMode: .common)
        pulled = false
        press = (id, point, hold)
    }

    private func moved(to point: CGPoint) {
        guard let press else { return }
        let along = axis == .horizontal ? point.x - press.start.x : point.y - press.start.y
        if !pulled {
            guard hypot(point.x - press.start.x, point.y - press.start.y) >= Self.pull else { return }
            pulled = true
            press.hold.invalidate()
            pickUp(press.id)
        }
        carry(by: along)
    }

    private func released() {
        guard let press else { return }
        press.hold.invalidate()
        self.press = nil
        drop()
    }

    /// Lets go of a press and of the copy at once, as the stack left its window or was put away.
    fileprivate func abandon() {
        press?.hold.invalidate()
        press = nil
        copy?.remove()
        copy = nil
        lift = nil
        dragged = nil
        order = nil
        settling = false
        pulled = false
    }

    deinit {
        guard let monitor else { return }
        NSEvent.removeMonitor(monitor)
    }
    #else
    /// A view is carried or slides into its place, so a press on it is no click.
    var isMoving: Bool { dragged != nil }
    #endif
}

/// The light a lifted view lies on: its shape, inset from its edges.
struct ReorderLight {
    var radius: CGFloat = Radius.md
    var inset = EdgeInsets()
}

/// An item of a reorderable view's menu: on the Mac its context menu, on iOS what a hold that
/// doesn't move brings up. A `separated` one starts a group of its own.
struct ReorderMenuItem {
    let title: String
    var separated = false
    let action: () -> Void

    init(_ title: String, separated: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.separated = separated
        self.action = action
    }
}

/// What the views of a stack share: the ids in their order, where one landed, and its copy, drawn
/// lit on its light in the stack's environment.
private struct ReorderStack {
    var ids: [String] = []
    var light = ReorderLight()
    var color = PlatformColor.clear
    var move: (String, Int) -> Void = { _, _ in }
    var copy: (String) -> PlatformView? = { _ in nil }
}

extension View {
    /// The views `ids` of `reorder` are laid out in this one, and can be dragged into other places
    /// among them. `move` is told where one landed, in the views without it. `copy` draws the one
    /// that is carried, which lies on `light`.
    func reorderSpace<Copy: View>(
        _ reorder: Reorder, ids: [String], light: ReorderLight = ReorderLight(),
        move: @escaping (String, Int) -> Void, @ViewBuilder copy: @escaping (String) -> Copy
    ) -> some View {
        coordinateSpace(.named(reorder.space))
            .background(ReorderAnchor(reorder: reorder, ids: ids, light: light, move: move, copy: copy))
    }

    /// The view `id` of the stack `reorder` lays out, which can be dragged, with its `menu`.
    func reorderable(_ id: String, in reorder: Reorder, menu: [ReorderMenuItem] = []) -> some View {
        modifier(Reorderable(id: id, reorder: reorder, menu: menu))
    }
}

/// Lies under the stack, in its coordinates: tells the stack's views to `reorder`, and on the Mac
/// follows the pointer for it.
private struct ReorderAnchor<Copy: View> {
    let reorder: Reorder
    let ids: [String]
    let light: ReorderLight
    let move: (String, Int) -> Void
    let copy: (String) -> Copy

    func makeView() -> AnchorView {
        let view = AnchorView()
        view.reorder = reorder
        reorder.anchor = view
        return view
    }

    func update(in environment: EnvironmentValues) {
        let copy = copy
        reorder.stack = ReorderStack(ids: ids, light: light, color: environment.surface.platform(.controlLit), move: move) { id in
            let lit = copy(id).environment(\.row, .controlLit).environment(\.self, environment)
            #if os(macOS)
            let host = NSHostingView(rootView: AnyView(lit))
            host.sizingOptions = []
            return host
            #else
            return HostedCopy(AnyView(lit))
            #endif
        }
        #if os(macOS)
        reorder.putAway = environment.putAway
        #endif
    }

    final class AnchorView: PlatformView {
        weak var reorder: Reorder?

        #if os(macOS)
        override var isFlipped: Bool { true }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let reorder, reorder.anchor === self else { return }
            if let monitor = reorder.monitor {
                NSEvent.removeMonitor(monitor)
                reorder.monitor = nil
            }
            guard window != nil else {
                reorder.abandon()
                return
            }
            reorder.monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseDragged, .leftMouseUp]) { [weak reorder] event in
                reorder?.handle(event)
                return event
            }
        }
        #else
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
        #endif
    }
}

#if os(iOS)
/// A copy's SwiftUI view, with the controller that hosts it.
private final class HostedCopy: UIView {
    private let host: UIHostingController<AnyView>

    init(_ view: AnyView) {
        host = UIHostingController(rootView: view)
        super.init(frame: .zero)
        host.safeAreaRegions = []
        host.view.backgroundColor = .clear
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(host.view)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layoutSubviews() {
        super.layoutSubviews()
        host.view.frame = bounds
    }
}
#endif

#if os(macOS)
extension ReorderAnchor: NSViewRepresentable {
    func makeNSView(context: Context) -> AnchorView { makeView() }
    func updateNSView(_ view: AnchorView, context: Context) { update(in: context.environment) }
}
#else
extension ReorderAnchor: UIViewRepresentable {
    func makeUIView(context: Context) -> AnchorView { makeView() }
    func updateUIView(_ view: AnchorView, context: Context) { update(in: context.environment) }
}
#endif

private struct Reorderable: ViewModifier {
    let id: String
    let reorder: Reorder
    let menu: [ReorderMenuItem]

    func body(content: Content) -> some View {
        content
            .opacity(reorder.dragged == id ? 0 : 1)
            #if os(macOS)
            // The others don't light up under the pointer while it carries one.
            .allowsHitTesting(reorder.dragged == nil || reorder.dragged == id)
            #endif
            .contentShape(Rectangle())
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(reorder.space)) } action: { reorder.measured(id, $0) }
            #if os(macOS)
            .modifier(ReorderContextMenu(menu: menu))
            #else
            .gesture(ReorderHold(id: id, reorder: reorder, menu: menu))
            .sensoryFeedback(.impact(weight: .medium), trigger: reorder.dragged == id) { _, lifted in lifted }
            .sensoryFeedback(.selection, trigger: reorder.order ?? []) { _, _ in reorder.dragged == id }
            #endif
    }
}

#if os(macOS)
/// The view's menu, when it has one, on a right click.
private struct ReorderContextMenu: ViewModifier {
    let menu: [ReorderMenuItem]

    @ViewBuilder
    func body(content: Content) -> some View {
        if menu.isEmpty {
            content
        } else {
            content.contextMenu {
                ForEach(menu.indices, id: \.self) { index in
                    if menu[index].separated { Divider() }
                    Button(menu[index].title, action: menu[index].action)
                }
            }
        }
    }
}

#else
/// A hold lifts the view and a move carries it along the stack, wherever the finger goes. A hold
/// that doesn't move brings up the view's menu, which a move puts away again.
private struct ReorderHold: UIGestureRecognizerRepresentable {
    /// How long a lifted view is held still before its menu comes up.
    private static let menuAfter: TimeInterval = 0.5
    /// How far the finger goes before the hold is a move.
    private static let slop: CGFloat = 10

    let id: String
    let reorder: Reorder
    let menu: [ReorderMenuItem]

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    /// UIKit's hold, which gives up as soon as the finger moves before it lifts, so a swipe that
    /// sets out on the view is still the drawer's.
    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        let hold = UILongPressGestureRecognizer()
        hold.minimumPressDuration = 0.3
        hold.delegate = context.coordinator
        return hold
    }

    func handleUIGestureRecognizerAction(_ hold: UILongPressGestureRecognizer, context: Context) {
        let point = context.converter.location(in: .named(reorder.space))
        let coordinator = context.coordinator
        switch hold.state {
        case .began:
            coordinator.start = point
            coordinator.moved = false
            reorder.pickUp(id)
            guard !menu.isEmpty, let view = hold.view, let frame = reorder.frame(of: id) else { return }
            let inView = hold.location(in: view)
            coordinator.offer(menu, at: frame.offsetBy(dx: inView.x - point.x, dy: inView.y - point.y), in: view, after: Self.menuAfter)
        case .changed:
            if !coordinator.moved, hypot(point.x - coordinator.start.x, point.y - coordinator.start.y) > Self.slop {
                coordinator.moved = true
                coordinator.withdraw()
            }
            reorder.carry(by: reorder.axis == .horizontal ? point.x - coordinator.start.x : point.y - coordinator.start.y)
        case .ended:
            if !coordinator.moved { coordinator.present() }
            reorder.drop()
        case .cancelled, .failed:
            coordinator.withdraw()
            reorder.drop()
        default:
            break
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate, UIEditMenuInteractionDelegate {
        var start: CGPoint = .zero
        var moved = false
        private var items: [ReorderMenuItem] = []
        private var target: CGRect = .zero
        private weak var view: UIView?
        private var pending: DispatchWorkItem?
        private var shown: UIEditMenuInteraction?

        /// The view's button keeps its press beside the hold; a swipe or a scroll is one or the other.
        func gestureRecognizer(_ hold: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            !(other is UIPanGestureRecognizer)
        }

        /// Brings up `items` under `target` in `view` once the hold stays still for `delay`.
        func offer(_ items: [ReorderMenuItem], at target: CGRect, in view: UIView, after delay: TimeInterval) {
            withdraw()
            self.items = items
            self.target = target
            self.view = view
            let pending = DispatchWorkItem { [weak self] in self?.present() }
            self.pending = pending
            DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: pending)
        }

        func present() {
            pending?.cancel()
            pending = nil
            guard shown == nil, !items.isEmpty, let view else { return }
            let menu = UIEditMenuInteraction(delegate: self)
            view.addInteraction(menu)
            shown = menu
            let configuration = UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: target.midX, y: target.maxY))
            configuration.preferredArrowDirection = .up
            menu.presentEditMenu(with: configuration)
        }

        func withdraw() {
            pending?.cancel()
            pending = nil
            shown?.dismissMenu()
        }

        func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]) -> UIMenu? {
            var groups: [[UIMenuElement]] = []
            for item in items {
                if item.separated || groups.isEmpty { groups.append([]) }
                groups[groups.count - 1].append(UIAction(title: item.title) { _ in item.action() })
            }
            return UIMenu(children: groups.map { UIMenu(options: .displayInline, children: $0) })
        }

        func editMenuInteraction(_ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration) -> CGRect {
            target
        }

        func editMenuInteraction(_ interaction: UIEditMenuInteraction, willDismissMenuFor configuration: UIEditMenuConfiguration, animator: any UIEditMenuInteractionAnimating) {
            animator.addCompletion { [weak self, weak interaction] in
                guard let interaction else { return }
                interaction.view?.removeInteraction(interaction)
                if self?.shown === interaction { self?.shown = nil }
            }
        }
    }
}
#endif
