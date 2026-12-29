#if os(macOS)
import AppKit
import SwiftUI
import XCTest

@testable import MotileKit

/// What lies over a view keeps it from lighting under the pointer.
@MainActor
final class CoveredViewsTests: XCTestCase {
    private struct Hosted: NSViewRepresentable {
        let view: NSView
        func makeNSView(context: Context) -> NSView { view }
        func updateNSView(_ view: NSView, context: Context) {}
    }

    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.borderless], backing: .buffered, defer: false)
    private let list = FlippedView()
    private let row = FlippedView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
    private var lit = false

    override func setUp() {
        list.addSubview(row)
        row.onHover = { [weak self] in self?.lit = $0 != nil }
    }

    override func tearDown() {
        window.orderOut(nil)
    }

    private func show(_ content: some View) {
        let host = NSHostingView(rootView: content.frame(width: 200, height: 200))
        window.contentView = host
        window.orderBack(nil)
        host.layoutSubtreeIfNeeded()
    }

    private func point() throws {
        row.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(
            with: .mouseMoved, location: NSPoint(x: 100, y: 100), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0
        )))
    }

    func testARowLightsWithNothingOverIt() throws {
        show(Hosted(view: list))
        try point()
        XCTAssertTrue(lit)
    }

    func testARowUnderASwiftUIViewIsNotLit() throws {
        show(Hosted(view: list).overlay { Color.red.frame(width: 50, height: 50).onTapGesture {} })
        try point()
        XCTAssertFalse(lit)
    }

    func testARowUnderWhatLetsThePointerThroughIsLit() throws {
        show(Hosted(view: list).overlay { Color.red.allowsHitTesting(false) })
        try point()
        XCTAssertTrue(lit)
    }

    func testARowIsLitUnderItsOwnButtonButNotUnderAFloatingView() throws {
        let button = FlippedView(frame: row.bounds)
        list.addSubview(button)
        show(Hosted(view: list))
        try point()
        XCTAssertTrue(lit)
        row.toolTip = "What the row does"
        FloatingViews.add(button)
        try point()
        XCTAssertFalse(lit)
        XCTAssertNil(row.toolTip)
        button.isHidden = true
        try point()
        XCTAssertTrue(lit)
        XCTAssertEqual(row.toolTip, "What the row does")
    }
}
#endif
