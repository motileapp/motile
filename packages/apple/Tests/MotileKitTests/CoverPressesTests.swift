#if os(macOS)
import AppKit
import XCTest

@testable import MotileKit

/// Fast presses reach a dropdown's cover as it opens and closes.
@MainActor
final class CoverPressesTests: XCTestCase {
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [], backing: .buffered, defer: true)

    private func click(_ count: Int, _ type: NSEvent.EventType = .leftMouseDown) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(
            with: type, location: NSPoint(x: 50, y: 50), modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: count, pressure: 1
        ))
    }

    private func cover() throws -> PressCatcher {
        let content = try XCTUnwrap(window.contentView)
        let cover = PressCatcher(frame: content.bounds)
        content.addSubview(cover)
        return cover
    }

    func testFastPressesStartOverAsADropdownOpensAndCloses() throws {
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        var presses = CoverPresses()
        XCTAssertEqual(try presses.counted(click(1)).clickCount, 1)
        let first = try cover()
        XCTAssertEqual(try presses.counted(click(2)).clickCount, 1)
        XCTAssertEqual(try presses.counted(click(2, .leftMouseUp)).clickCount, 1)
        first.removeFromSuperview()
        XCTAssertEqual(try presses.counted(click(3)).clickCount, 1)
        _ = try cover()
        XCTAssertEqual(try presses.counted(click(4)).clickCount, 1)
    }

    func testADoubleClickAwayFromDropdownsStaysOne() throws {
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        var presses = CoverPresses()
        _ = try presses.counted(click(1))
        XCTAssertEqual(try presses.counted(click(2)).clickCount, 2)
        XCTAssertEqual(try presses.counted(click(3)).clickCount, 3)
    }

    func testADoubleClickRightAfterADropdownClosesIsOne() throws {
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        var presses = CoverPresses()
        let cover = try cover()
        _ = try presses.counted(click(1))
        cover.removeFromSuperview()
        XCTAssertEqual(try presses.counted(click(2)).clickCount, 1)
        XCTAssertEqual(try presses.counted(click(3)).clickCount, 2)
    }
}
#endif
