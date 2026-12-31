import XCTest

@testable import MotileKit

/// The way to the top of a thread whose first turns aren't loaded, from the core's events to the viewport.
final class ScrollToStartTests: XCTestCase {
    private let hub = CoreHub()
    private let transcript = TranscriptModel()
    private let view = TranscriptView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
    private var port = 0
    private var asked: UInt64?
    private var decoding: TimeInterval = 0

    override func setUp() {
        view.layoutNow()
        let view = view
        transcript.attach(
            TranscriptModel.Hooks(
                reset: { view.reset(rows: $0, at: $1, sameThread: $2) }, pendingIsOpen: { false }, place: { view.place },
                isFarFromEnd: { view.isFarFromEnd }, keep: { view.keepRows() }, splice: { view.splice(start: $0, remove: $1, rows: $2) },
                pending: { view.setPending($0) }, activity: { view.setActivity($0) }, recolor: { _, _ in }, earlier: { view.setEarlier($0) },
                live: { view.live = $0 }, findFrom: { _ in nil }, found: { _ in }, reveal: { view.reveal(rowID: $0, range: $1, lit: $2) }
            ), owner: view)
        port = hub.addPort()
        hub.setDecoder({ [unowned self] in decode($0) }, of: port)
        view.onNeedStart = { [unowned self] done in
            asked = hub.send("load_start", ["thread_id": "thread"], from: port) { _ in done() }
        }
        transcript.begin(threadID: "thread")
        transcript.apply(reset: true, start: 0, remove: 0, rows: rows("late"), earlier: true)
    }

    func testTheFirstTurnsShow() throws {
        view.scrollToStart()
        try answer(with: ["early"])
        XCTAssertEqual(view.place?.rowID, "early 0")
        XCTAssertEqual(offset, 0)
    }

    func testTheFirstTurnsShowHoweverLongTheirRowsTakeToDecode() throws {
        decoding = Arrivals.patience * 4
        view.scrollToStart()
        try answer(with: ["early"])
        XCTAssertEqual(view.place?.rowID, "early 0")
        XCTAssertEqual(offset, 0)
    }

    func testARevealTheCoreSentBeforeItAnsweredDoesNotTakeTheTopAwayWhenTheTurnsAreLoaded() throws {
        transcript.apply(reset: true, start: 0, remove: 0, rows: rows("early") + rows("late"), earlier: false)
        settle()
        view.scrollToStart()
        transcript.reveal(rowID: "late 30", range: nil)
        settle()
        XCTAssertGreaterThan(try XCTUnwrap(offset), 0)
        try answer(with: [])
        XCTAssertEqual(view.place?.rowID, "early 0")
        XCTAssertEqual(offset, 0)
    }

    func testAnAnswerForTheThreadBeforeDoesNotMoveThisOne() throws {
        view.scrollToStart()
        let before = try XCTUnwrap(asked)
        transcript.apply(reset: true, start: 0, remove: 0, rows: rows("other"), earlier: true)
        settle()
        view.scrollToStart()
        let place = view.place?.rowID
        try send(["type": "reply", "id": before, "ok": true, "value": [:] as JSON], threadID: "thread", answers: before)
        settle()
        XCTAssertEqual(view.place?.rowID, place)
    }

    func testTheTopStaysOnceTheTurnsBetweenCome() throws {
        view.scrollToStart()
        try answer(with: ["middle", "early"])
        XCTAssertEqual(view.place?.rowID, "early 0")
        XCTAssertEqual(offset, 0)
        transcript.apply(reset: false, start: Self.count, remove: 0, rows: rows("between"), earlier: false)
        settle()
        XCTAssertEqual(offset, 0)
    }

    func testARevealThatStillWaitedForItsRowDoesNotTakeTheTopAway() throws {
        transcript.reveal(rowID: "between 30", range: nil)
        view.scrollToStart()
        try answer(with: ["early"])
        transcript.apply(reset: false, start: Self.count, remove: 0, rows: rows("between"), earlier: false)
        settle()
        XCTAssertEqual(offset, 0)
    }

    // MARK: The core's part

    private static let count = 40

    /// Sends the rows in front, each lot in an event, and then the answer, as the core does.
    private func answer(with lots: [String]) throws {
        let command = try XCTUnwrap(asked)
        for lot in lots { try send(["type": "rows", "thread_id": "thread", "lot": lot, "earlier": lot != lots.last], threadID: "thread") }
        try send(["type": "reply", "id": command, "ok": true, "value": [:] as JSON], threadID: "thread", answers: command)
        settle(for: decoding * Double(lots.count) + 0.2)
    }

    private func send(_ event: JSON, threadID: String? = nil, answers command: UInt64 = 0) throws {
        hub.received(try JSONSerialization.data(withJSONObject: event), threadID: threadID, answers: command)
    }

    private func decode(_ event: JSON) -> (() -> Void)? {
        Thread.sleep(forTimeInterval: decoding)
        let (rows, earlier) = (rows(event.string("lot")), event.bool("earlier"))
        return { [unowned self] in transcript.apply(reset: false, start: 0, remove: 0, rows: rows, earlier: earlier) }
    }

    private func rows(_ lot: String) -> [RowModel] {
        (0..<Self.count).map { RowModel(id: "\(lot) \($0)", itemID: "\(lot) \($0)", kind: .time("Today 21:53")) }
    }

    private var offset: CGFloat? { view.subviews.lazy.compactMap { $0 as? TranscriptScroller }.first?.offsetY }

    private func settle(for time: TimeInterval = 0.05) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: time))
    }
}
