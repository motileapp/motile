import SwiftUI
#if os(macOS)
import AppKit
#endif

extension Animation {
    /// How a toast comes in: quick at first, settling slowly.
    static let toast = Animation.timingCurve(0.22, 1, 0.36, 1, duration: 0.5)
    /// How a toast leaves: slow at first, then quickly.
    static let toastOut = Animation.timingCurve(0.4, 0, 1, 1, duration: 0.22)
    /// How a swiped toast flies out, or goes back, going on as fast as the finger let it go:
    /// `speed` is in points a second, over the `distance` it has to go.
    static func toastThrown(speed: CGFloat, distance: CGFloat, bounce: CGFloat = 0) -> Animation {
        let relative = distance == 0 ? 0 : min(max(speed / distance, 0), 30)
        return .interpolatingSpring(duration: 0.45, bounce: bounce, initialVelocity: relative)
    }
}

extension AnyTransition {
    /// A toast fading in as it comes down a little, and out as it goes back up; `rising` comes up.
    static func toast(rising: Bool = false) -> AnyTransition {
        let moved = AnyTransition.offset(y: rising ? 28 : -28).combined(with: .opacity)
        return .asymmetric(insertion: moved.animation(.toast), removal: moved.animation(.toastOut))
    }
}

extension View {
    /// Lets a drag, or on a Mac a two-finger swipe, throw a toast out past one of `edges`, and
    /// tells `holding` while it is hovered or dragged. A new `key` is a new toast. Past the edges
    /// it goes `under`, a bar that hides it as it goes, it goes off the screen without fading.
    func swipeAway(
        toward edges: Edge.Set, under: Edge.Set = [], key: some Equatable, holding: @escaping (Bool) -> Void,
        dismiss: @escaping () -> Void
    ) -> some View {
        modifier(SwipeAway(edges: edges, under: under, key: key, holding: holding, dismiss: dismiss))
    }
}

private struct SwipeAway<Key: Equatable>: ViewModifier {
    let edges: Edge.Set
    let under: Edge.Set
    let key: Key
    let holding: (Bool) -> Void
    let dismiss: () -> Void

    @State private var offset = CGSize.zero
    @State private var axis: Axis?
    /// Where the toast is on the screen, as it is dragged too.
    @State private var frame = CGRect.zero
    @State private var thrown = false
    @State private var hovering = false
    /// The drag or swipe the toast was replaced under, which moves nothing more.
    @State private var stale = false
    @State private var generation = 0
    @GestureState private var pressed = false

    /// How far a toast goes before letting go throws it out.
    private static var distance: CGFloat { 40 }
    /// How fast a shorter flick has to go to throw it, in points a second.
    private static var flick: CGFloat { 500 }

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
            #if os(macOS)
            .background {
                TrackpadSwipe(generation: generation) { moved(CGSize(width: $0, height: 0)) } ended: { moved, speed in
                    released(CGSize(width: moved, height: 0), velocity: CGSize(width: speed, height: 0))
                }
            }
            #endif
            .blur(radius: blurUnder)
            .offset(offset)
            .opacity(thrown ? 0 : 1)
            .gesture(
                DragGesture(minimumDistance: 6, coordinateSpace: .global)
                    .updating($pressed) { _, pressed, _ in pressed = true }
                    .onChanged { moved($0.translation) }
                    .onEnded { released($0.translation, velocity: $0.velocity) }
            )
            .onChange(of: pressed) { _, pressed in
                guard !pressed else { return }
                stale = false
                // A cancelled drag ends nowhere, so it goes back.
                guard axis != nil else { return }
                released(.zero, velocity: .zero)
            }
            .onHover { hovering = $0 }
            .onChange(of: hovering || axis != nil) { _, held in holding(held) }
            .onChange(of: key) {
                stale = pressed
                generation += 1
                offset = .zero
                axis = nil
                thrown = false
            }
            .onDisappear { holding(false) }
    }

    private func moved(_ translation: CGSize) {
        guard !thrown, !stale else { return }
        if axis == nil {
            axis = abs(translation.width) >= abs(translation.height) ? .horizontal : .vertical
        }
        offset = axis == .horizontal
            ? CGSize(width: Self.follow(translation.width, ahead: edges.contains(.trailing), back: edges.contains(.leading)), height: 0)
            : CGSize(width: 0, height: Self.follow(translation.height, ahead: edges.contains(.bottom), back: edges.contains(.top)))
    }

    private func released(_ translation: CGSize, velocity: CGSize) {
        guard let axis, !thrown else { return }
        self.axis = nil
        let moved = axis == .horizontal ? translation.width : translation.height
        let speed = axis == .horizontal ? velocity.width : velocity.height
        let edge: Edge = axis == .horizontal ? (moved > 0 ? .trailing : .leading) : (moved > 0 ? .bottom : .top)
        let far = abs(moved) >= Self.distance || (abs(moved) >= 8 && speed * moved > 0 && abs(speed) >= Self.flick)
        let current = axis == .horizontal ? offset.width : offset.height
        guard edges.contains(Edge.Set(edge)), far else {
            withAnimation(.toastThrown(speed: -speed, distance: current, bounce: 0.15)) { offset = .zero }
            return
        }
        let out = target(past: edge)
        let goes = (axis == .horizontal ? out.width : out.height) - current
        if !under.contains(Edge.Set(edge)) {
            withAnimation(.linear(duration: 0.3)) { thrown = true }
        }
        withAnimation(.toastThrown(speed: speed, distance: goes)) {
            offset = out
        } completion: {
            dismiss()
        }
    }

    /// Where the toast is thrown to past `edge`: off the screen past a bar it goes under, far
    /// enough to fade out past any other.
    private func target(past edge: Edge) -> CGSize {
        if under.contains(Edge.Set(edge)), edge == .top {
            return CGSize(width: 0, height: offset.height - frame.maxY - 20)
        }
        return switch edge {
        case .trailing: CGSize(width: frame.width + 60, height: 0)
        case .leading: CGSize(width: -frame.width - 60, height: 0)
        case .top: CGSize(width: 0, height: -frame.height - 60)
        case .bottom: CGSize(width: 0, height: frame.height + 60)
        }
    }

    /// How much it blurs as it goes up under a bar that blurs what is under it, as iOS 26's does:
    /// fully once it has gone as far up as it rested from the top of the screen.
    private var blurUnder: CGFloat {
        guard Self.barsBlur, under.contains(.top), offset.height < 0 else { return 0 }
        let rest = frame.minY - offset.height
        guard rest > 0 else { return 0 }
        return 12 * min(1, -offset.height / rest)
    }

    private static var barsBlur: Bool {
        #if os(iOS)
        if #available(iOS 26, *) { return true }
        #endif
        return false
    }

    /// How far the toast follows: all the way toward an edge it leaves by, a little the other way.
    private static func follow(_ moved: CGFloat, ahead: Bool, back: Bool) -> CGFloat {
        if moved > 0 ? ahead : back { return moved }
        return (moved < 0 ? -1 : 1) * 2.5 * abs(moved).squareRoot()
    }
}

#if os(macOS)
/// A sideways two-finger swipe across the view, kept from what is under it; up and down scroll on.
private struct TrackpadSwipe: NSViewRepresentable {
    /// Changes when the toast is replaced, which drops the swipe going on.
    let generation: Int
    let changed: (CGFloat) -> Void
    let ended: (CGFloat, CGFloat) -> Void

    func makeNSView(context: Context) -> TrackpadSwipeView { TrackpadSwipeView() }

    func updateNSView(_ view: TrackpadSwipeView, context: Context) {
        if view.generation != generation {
            view.generation = generation
            view.drop()
        }
        view.changed = changed
        view.ended = ended
    }
}

final class TrackpadSwipeView: NSView {
    var changed: (CGFloat) -> Void = { _ in }
    var ended: (CGFloat, CGFloat) -> Void = { _, _ in }
    var generation = 0

    private enum Swipe {
        case deciding
        case passing
        case swiping(CGFloat)
        case dropped
    }

    private var monitor: Any?
    private var swipe: Swipe?
    /// The momentum after a swipe, which is the swipe's too.
    private var momentum = false
    private var speed: CGFloat = 0
    private var lastTime: TimeInterval = 0

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Swallows the rest of the swipe going on without moving anything.
    func drop() {
        guard case .swiping = swipe else { return }
        swipe = .dropped
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        guard window != nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
            guard let self, self.takes(event) else { return event }
            return nil
        }
    }

    private func takes(_ event: NSEvent) -> Bool {
        guard let window, event.window === window || event.window == nil else { return false }
        if !event.momentumPhase.isEmpty {
            defer { if event.momentumPhase.contains(.ended) || event.momentumPhase.contains(.cancelled) { momentum = false } }
            return momentum
        }
        if event.phase.contains(.mayBegin) || event.phase.contains(.began) {
            momentum = false
            let inWindow = event.window == nil ? window.convertPoint(fromScreen: event.locationInWindow) : event.locationInWindow
            swipe = bounds.contains(convert(inWindow, from: nil)) ? .deciding : nil
        }
        guard let swipe else { return false }
        let finished = event.phase.contains(.ended) || event.phase.contains(.cancelled)
        let dx = (event.isDirectionInvertedFromDevice ? 1 : -1) * event.scrollingDeltaX
        switch swipe {
        case .deciding:
            if finished { self.swipe = nil }
            guard event.scrollingDeltaX != 0 || event.scrollingDeltaY != 0 else { return false }
            guard abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY) else {
                self.swipe = .passing
                return false
            }
            self.swipe = .swiping(dx)
            speed = 0
            lastTime = event.timestamp
            changed(dx)
            return true
        case .passing:
            if finished { self.swipe = nil }
            return false
        case .dropped:
            if finished {
                self.swipe = nil
                momentum = true
            }
            return true
        case .swiping(let moved):
            guard !finished else {
                self.swipe = nil
                momentum = true
                // A cancelled swipe goes back.
                event.phase.contains(.cancelled) ? ended(0, 0) : ended(moved, speed)
                return true
            }
            let elapsed = event.timestamp - lastTime
            if elapsed > 0 { speed = 0.6 * dx / elapsed + 0.4 * speed }
            lastTime = event.timestamp
            self.swipe = .swiping(moved + dx)
            changed(moved + dx)
            return true
        }
    }
}
#endif
