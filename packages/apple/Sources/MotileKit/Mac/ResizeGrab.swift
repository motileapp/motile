#if os(macOS)
import AppKit
import SwiftUI

/// Where a line that resizes is grabbed, under the resize cursor.
struct ResizeGrab: NSViewRepresentable {
    let axis: Axis
    /// Called with how far the drag has gone, right or down, and with nothing when it ends.
    let dragged: (CGFloat?) -> Void

    func makeNSView(context: Context) -> ResizeGrabView {
        ResizeGrabView()
    }

    func updateNSView(_ view: ResizeGrabView, context: Context) {
        view.axis = axis
        view.dragged = dragged
    }
}

final class ResizeGrabView: NSView, CursorOwner {
    var axis = Axis.horizontal
    var dragged: (CGFloat?) -> Void = { _ in }
    private var start: CGPoint?

    func cursor(at point: CGPoint) -> NSCursor {
        axis == .horizontal ? .resizeLeftRight : .resizeUpDown
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        start = event.locationInWindow
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start else { return }
        let location = event.locationInWindow
        dragged(axis == .horizontal ? location.x - start.x : start.y - location.y)
    }

    override func mouseUp(with event: NSEvent) {
        guard start != nil else { return }
        start = nil
        dragged(nil)
    }
}

/// Where a box is grabbed to resize it from an edge or a corner, under the resize cursor of it.
struct EdgeGrab: NSViewRepresentable {
    let edges: ScreenFloatGeometry.Edges
    /// Called with how far the drag has gone, right and down, and with nothing when it ends.
    let dragged: (CGSize?) -> Void

    func makeNSView(context: Context) -> EdgeGrabView {
        EdgeGrabView()
    }

    func updateNSView(_ view: EdgeGrabView, context: Context) {
        view.edges = edges
        view.dragged = dragged
    }
}

final class EdgeGrabView: NSView, CursorOwner {
    var edges = ScreenFloatGeometry.Edges.right
    var dragged: (CGSize?) -> Void = { _ in }
    private var start: CGPoint?

    func cursor(at point: CGPoint) -> NSCursor {
        if edges == .left || edges == .right { return .resizeLeftRight }
        if edges == .top || edges == .bottom { return .resizeUpDown }
        guard #available(macOS 15, *) else { return .crosshair }
        let position: NSCursor.FrameResizePosition =
            edges == [.top, .left] ? .topLeft : edges == [.top, .right] ? .topRight : edges == [.bottom, .left] ? .bottomLeft : .bottomRight
        return .frameResize(position: position, directions: .all)
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        start = event.locationInWindow
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start else { return }
        let location = event.locationInWindow
        dragged(CGSize(width: location.x - start.x, height: start.y - location.y))
    }

    override func mouseUp(with event: NSEvent) {
        guard start != nil else { return }
        start = nil
        dragged(nil)
    }
}
#endif
