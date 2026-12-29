#if os(macOS)
import AppKit
import SwiftUI

/// A view that lies under an open dropdown or menu to close it with a press.
protocol PressCover: NSView {}

/// AppKit sends the second press of a double click to the view that had the first, though a dropdown
/// has opened over it or closed since. So the clicks are counted anew when they move onto a cover or
/// off it, and each press goes to what is under the pointer.
struct CoverPresses {
    /// The cover the last press was on.
    private var cover: ObjectIdentifier?
    /// How many clicks of the running count came before it was counted anew.
    private var before = 0

    mutating func counted(_ event: NSEvent) -> NSEvent {
        switch event.type {
        case .leftMouseDown: follow(event)
        case .leftMouseUp: break
        default: return event
        }
        guard before > 0, event.clickCount > before else { return event }
        return NSEvent.mouseEvent(
            with: event.type, location: event.locationInWindow, modifierFlags: event.modifierFlags, timestamp: event.timestamp,
            windowNumber: event.windowNumber, context: nil, eventNumber: event.eventNumber, clickCount: event.clickCount - before,
            pressure: event.pressure
        ) ?? event
    }

    private mutating func follow(_ press: NSEvent) {
        let hit = press.window?.contentView?.hitTest(press.locationInWindow) as? PressCover
        let last = cover
        cover = hit.map { ObjectIdentifier($0) }
        guard press.clickCount > 1 else { return before = 0 }
        guard cover != last else { return }
        before = press.clickCount - 1
    }
}

/// What an open dropdown lies on: the whole window around it, as a menu owns the pointer. A press
/// on it only closes the dropdown, and what lies under it is not lit or scrolled.
/// When the dropdown goes, what had the keys before it opened gets them back.
final class DropdownBackdrop: NSView, PressCover {
    private static weak var shown: DropdownBackdrop?

    var close: () -> Void = {}
    private weak var returns: NSResponder?
    private var handedBack = false

    /// Whether something else lies over the view where the pointer is: what SwiftUI draws over it, as
    /// a dropdown, a modal or the composer, or what floats over the AppKit views it lies among.
    static func covers(_ view: NSView, at event: NSEvent) -> Bool {
        guard let hit = view.window?.contentView?.hitTest(event.locationInWindow) else { return false }
        guard !hit.isDescendant(of: view) else { return false }
        return !hit.isDescendant(of: view.outermost) || FloatingViews.holds(hit) || ViewerCover.isShown(in: view.window)
    }

    /// Whether a dropdown is open over the window.
    static func isShown(in window: NSWindow?) -> Bool {
        guard let shown, !shown.isHiddenOrHasHiddenAncestor else { return false }
        return shown.window === window
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        arrive()
    }

    func arrive() {
        guard let window, !handedBack, Self.shown !== self else { return }
        Self.shown = self
        returns = Self.owner(of: window.firstResponder)
        PointerCursor.refresh()
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        guard newWindow == nil else { return }
        leave()
    }

    /// Nothing outside the dropdown can take the keys while it is open, so whatever has them now,
    /// like its search field, gives them back: a field that went away with the keys would keep
    /// the next click on the window from typing. SwiftUI may keep the view in the window a while
    /// after the dropdown has gone, and says so here.
    func leave() {
        guard let window, Self.shown === self else { return }
        Self.shown = nil
        PointerCursor.refresh()
        guard Self.owner(of: window.firstResponder) !== returns else { return }
        let back = (returns as? NSView).flatMap { $0.window === window ? $0 : nil }
        window.makeFirstResponder(back)
    }

    /// Gives the keys back as soon as something is chosen, before it runs, so that a field it
    /// opens keeps them.
    static func handBackKeys() {
        guard let shown else { return }
        shown.leave()
        shown.handedBack = true
    }

    /// The view that has the keys: a field rather than the editor it types with.
    private static func owner(of responder: NSResponder?) -> NSResponder? {
        guard let editor = responder as? NSTextView, editor.isFieldEditor else { return responder }
        return editor.delegate as? NSResponder ?? editor
    }

    override func mouseDown(with event: NSEvent) {
        close()
    }

    override func rightMouseDown(with event: NSEvent) {
        close()
    }

    override func otherMouseDown(with event: NSEvent) {
        close()
    }

    override func mouseDragged(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {}
    override func rightMouseUp(with event: NSEvent) {}
    override func otherMouseUp(with event: NSEvent) {}
    override func scrollWheel(with event: NSEvent) {}
}

/// What the media viewer lies on: the window under it, which lights nothing for the pointer and
/// leaves the viewer's buttons their tooltips. AppKit shows one tooltip at a time, so the views
/// under it give theirs up until it goes.
final class ViewerCover: NSView {
    private static weak var shown: ViewerCover?
    private var tips: [(view: WeakView, tip: String)] = []

    static func isShown(in window: NSWindow?) -> Bool {
        guard let shown, window != nil else { return false }
        return shown.window === window
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let content = window?.contentView else { return }
        Self.shown = self
        let views = content.withTips
        tips = views.map { (WeakView(view: $0), $0.toolTip ?? "") }
        for view in views { view.toolTip = nil }
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        guard newWindow == nil else { return }
        if Self.shown === self { Self.shown = nil }
        for (view, tip) in tips where view.view?.toolTip == nil { view.view?.toolTip = tip }
        tips = []
    }
}

struct WeakView {
    weak var view: NSView?
}

private extension NSView {
    /// This view and the ones inside it that have a tooltip.
    var withTips: [NSView] {
        (toolTip == nil ? [] : [self]) + subviews.flatMap(\.withTips)
    }
}

/// `ViewerCover` in SwiftUI.
struct ViewerCoverView: NSViewRepresentable {
    func makeNSView(context: Context) -> ViewerCover { ViewerCover() }
    func updateNSView(_ cover: ViewerCover, context: Context) {}
}

/// The AppKit views that float over the ones they lie among, as the transcript's selection bar and
/// its ways to the top and the bottom: what lies under one is not lit while the pointer is on it.
enum FloatingViews {
    private static let views = NSHashTable<NSView>.weakObjects()

    static func add(_ view: NSView) {
        views.add(view)
    }

    static func holds(_ hit: NSView) -> Bool {
        views.allObjects.contains { hit.isDescendant(of: $0) }
    }
}

/// The tooltip of a view that something lies over, which AppKit would show through it: the view has
/// it back once the pointer is on the view itself.
struct CoveredTip {
    private var tip: String?

    mutating func follow(_ view: NSView, covered: Bool) {
        if covered {
            guard let shown = view.toolTip else { return }
            tip = shown
            view.toolTip = nil
        } else {
            guard let held = tip else { return }
            tip = nil
            if view.toolTip == nil { view.toolTip = held }
        }
    }
}

private extension NSView {
    /// The outermost of our AppKit views the view lies in, as the transcript or a list, or itself.
    /// Views inside it may lie over one another and still light together, as a row with its buttons.
    var outermost: NSView {
        sequence(first: self, next: \.superview).reduce(self) { $1 is FlippedView || $1 is NSTableView ? $1 : $0 }
    }
}

/// What a menu open inside a dropdown lies on, over the rest of the dropdown: a press on it only
/// closes that menu.
final class PressCatcher: NSView, PressCover {
    var close: () -> Void = {}

    override func mouseDown(with event: NSEvent) {
        close()
    }

    override func rightMouseDown(with event: NSEvent) {
        close()
    }

    override func otherMouseDown(with event: NSEvent) {
        close()
    }

    override func mouseDragged(with event: NSEvent) {}
    override func mouseUp(with event: NSEvent) {}
    override func rightMouseUp(with event: NSEvent) {}
    override func otherMouseUp(with event: NSEvent) {}
    override func scrollWheel(with event: NSEvent) {}
}

/// `PressCatcher` in SwiftUI.
struct PressCatcherView: NSViewRepresentable {
    let close: () -> Void

    func makeNSView(context: Context) -> PressCatcher {
        PressCatcher()
    }

    func updateNSView(_ catcher: PressCatcher, context: Context) {
        catcher.close = close
    }
}

/// SwiftUI that AppKit hosts on its own, as a list's row: where something lies over it the pointer
/// leaves it, so that nothing in it is lit, and comes back with its first move once off that.
/// AppKit says nothing then, as to it the pointer never left.
final class UncoveredHostingView<Content: View>: NSHostingView<Content> {
    /// Whether SwiftUI thinks the pointer is outside while it is over the view, under something.
    private var covered = false

    override func mouseEntered(with event: NSEvent) {
        covered = DropdownBackdrop.covers(self, at: event)
        guard !covered else { return }
        super.mouseEntered(with: event)
    }

    override func mouseMoved(with event: NSEvent) {
        guard !DropdownBackdrop.covers(self, at: event) else {
            guard !covered else { return }
            covered = true
            return super.mouseExited(with: event)
        }
        if covered {
            covered = false
            super.mouseEntered(with: event)
        }
        super.mouseMoved(with: event)
    }

    override func mouseExited(with event: NSEvent) {
        covered = false
        super.mouseExited(with: event)
    }

    /// It is laid out by its frame, so a change inside it, as a spinner's turn, only updates it
    /// in its own layout. Asking AppKit for its constraints would go up to the window's SwiftUI,
    /// which then lays out the whole window on every change of a row, as on every frame of a scroll.
    private var changed = false

    override var needsUpdateConstraints: Bool {
        get { changed }
        set {
            changed = newValue
            guard newValue else { return }
            needsLayout = true
        }
    }

    override func layout() {
        if changed {
            updateConstraintsForSubtreeIfNeeded()
            changed = false
        }
        super.layout()
    }
}

/// `DropdownBackdrop` in SwiftUI.
struct DropdownBackdropView: NSViewRepresentable {
    let close: () -> Void

    func makeNSView(context: Context) -> DropdownBackdrop {
        DropdownBackdrop()
    }

    func updateNSView(_ backdrop: DropdownBackdrop, context: Context) {
        backdrop.close = close
        backdrop.arrive()
    }

    static func dismantleNSView(_ backdrop: DropdownBackdrop, coordinator: ()) {
        backdrop.leave()
    }
}
#endif
