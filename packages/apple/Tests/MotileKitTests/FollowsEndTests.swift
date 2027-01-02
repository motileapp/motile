#if os(macOS)
import XCTest

@testable import MotileKit

/// A transcript that rests on its end goes on following it until the user scrolls up.
final class FollowsEndTests: XCTestCase {
    private let view = TranscriptView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
    private lazy var window = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: true)

    override func setUp() {
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.layoutIfNeeded()
    }

    /// AppKit says where the viewport is when it makes the scroll view's layer, though nobody scrolled.
    func testItFollowsTheEndOnceItsRowsGotShorterAndTheViewportIsReportedAgain() throws {
        view.reset(rows: rows(80), at: nil, sameThread: false)
        view.splice(start: 40, remove: 40, rows: [])
        settle()
        view.bottomInset = 60
        NotificationCenter.default.post(name: NSView.boundsDidChangeNotification, object: try clip())
        XCTAssertNil(view.place)
    }

    func testItStopsFollowingTheEndWhenTheUserScrollsUp() throws {
        view.reset(rows: rows(80), at: nil, sameThread: false)
        settle()
        let clip = try clip()
        clip.scroll(to: NSPoint(x: 0, y: clip.bounds.minY - 40))
        XCTAssertNotNil(view.place)
    }

    private func clip() throws -> NSClipView {
        let scroller = try XCTUnwrap(view.subviews.lazy.compactMap { $0 as? TranscriptScroller }.first)
        return try XCTUnwrap(scroller.subviews.lazy.compactMap { $0 as? NSScrollView }.first).contentView
    }

    private func rows(_ count: Int) -> [RowModel] {
        (0..<count).map { RowModel(id: "\($0)", itemID: "\($0)", kind: .time("Today 21:53")) }
    }

    private func settle() {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    }
}
#endif
