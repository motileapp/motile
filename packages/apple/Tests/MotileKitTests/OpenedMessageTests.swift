import XCTest

@testable import MotileKit

/// A message or a tool call the user opened, while the rows of the thread they look at are replaced.
final class OpenedMessageTests: XCTestCase {
    private var asked: [String] = []
    private var column: CGFloat = 0

    override func setUp() { column = TranscriptColumn.width }
    override func tearDown() { TranscriptColumn.width = column }

    func testAMessageOpenedOnItsWayStaysOpenWhereItIsOnceTheServerHasIt() throws {
        let landings: [(String, (TranscriptModel) throws -> Void)] = [
            ("a new thread's rows come after it opens", { transcript in
                self.apply([], reset: true, to: transcript)
                self.apply([try self.message()], to: transcript)
            }),
            ("a new thread opens with its rows", { self.apply([try self.message()], reset: true, to: $0) }),
            ("the thread is open already", { self.apply([try self.message()], to: $0) }),
        ]
        for (name, land) in landings {
            for atEnd in [false, true] {
                let (view, transcript) = shown()
                transcript.setPending(Self.text)
                view.rowToggledExpansion(id: RowModel.pendingID)
                if atEnd { view.scrollToEnd() } else { try scroll(view, to: 700) }
                let place = view.place
                XCTAssertEqual(place == nil, atEnd, name)
                transcript.adopt(threadID: "new")
                try land(transcript)
                layOutSpliced()
                XCTAssertTrue(view.isExpanded(id: "sent/0"), name)
                XCTAssertEqual(view.place, place.map { TranscriptPlace(rowID: "sent/0", delta: $0.delta) }, name)
            }
        }
    }

    func testOnlyTheMessageTheUserOpenedIsOpen() throws {
        let (view, transcript) = shown()
        transcript.setPending(Self.text)
        view.rowToggledExpansion(id: RowModel.pendingID)
        apply([try message(id: "other", text: Self.text + " Not the same.")], to: transcript)
        XCTAssertFalse(view.isExpanded(id: "other/0"))
        transcript.setPending(Self.text)
        XCTAssertFalse(view.isExpanded(id: RowModel.pendingID))

        view.rowToggledExpansion(id: RowModel.pendingID)
        transcript.setPending(nil)
        transcript.setPending(Self.text)
        XCTAssertFalse(view.isExpanded(id: RowModel.pendingID))
    }

    func testWhatIsOpenStaysOpenWhenTheServerSendsTheThreadAnewAndClosesWithTheThread() throws {
        let rows = [try message(), try tool()]
        for keepingRows in [false, true] {
            let (view, transcript) = shown()
            transcript.begin(threadID: "thread")
            apply(rows, reset: true, to: transcript)
            for row in rows { view.rowToggledExpansion(id: row.id) }
            asked = []
            apply([], reset: true, to: transcript)
            apply(rows, to: transcript)
            XCTAssertEqual(rows.map { view.isExpanded(id: $0.id) }, [true, true])
            XCTAssertEqual(asked, ["call"], "the rest of what a cut tool call did")
            XCTAssertNil(view.place, "it shows its end")

            transcript.begin(threadID: "thread", keepingRows: keepingRows)
            apply(rows, reset: true, to: transcript)
            XCTAssertEqual(rows.map { view.isExpanded(id: $0.id) }, [false, false])
        }
    }

    // MARK: Showing

    private static let text = (0..<120).map { "Line \($0) of a long message." }.joined(separator: "\n")

    private func shown() -> (TranscriptView, TranscriptModel) {
        let view = TranscriptView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        view.layoutNow()
        view.onLoadToolCall = { [weak self] in self?.asked.append($0) }
        let transcript = TranscriptModel()
        transcript.attach(
            TranscriptModel.Hooks(
                reset: { view.reset(rows: $0, at: $1, sameThread: $2) }, pendingIsOpen: { view.isExpanded(id: RowModel.pendingID) },
                place: { view.place }, isFarFromEnd: { view.isFarFromEnd }, keep: { view.keepRows() },
                splice: { view.splice(start: $0, remove: $1, rows: $2) }, pending: { view.setPending($0) }, activity: { view.setActivity($0) },
                recolor: { _, _ in }, earlier: { view.setEarlier($0) }, live: { view.live = $0 }, findFrom: { _ in nil }, found: { _ in },
                reveal: { _, _, _ in }
            ), owner: view)
        return (view, transcript)
    }

    private func apply(_ rows: [RowModel], reset: Bool = false, to transcript: TranscriptModel) {
        transcript.apply(reset: reset, start: 0, remove: 0, rows: rows, earlier: false)
    }

    private func message(id: String = "sent", text: String = text) throws -> RowModel {
        try row(["id": "\(id)/0", "item": id, "kind": "user", "text": text, "at": 1_760_000_000.0, "collapsible": true])
    }

    private func tool() throws -> RowModel {
        try row(["id": "call/0", "item": "call", "kind": "tool", "verb": "Ran", "parts": [["kind": "command", "text": "make"], ["kind": "output", "text": "done"]], "status": "succeeded", "cut": true])
    }

    private func row(_ json: JSON) throws -> RowModel { try XCTUnwrap(RowModel(json: json, chat: false)) }

    private func scroll(_ view: TranscriptView, to y: CGFloat) throws {
        try XCTUnwrap(view.subviews.lazy.compactMap { $0 as? TranscriptScroller }.first).scroll(to: y)
    }

    /// The rows spliced in are laid out in the main queue's next turn.
    private func layOutSpliced() {
        let laidOut = expectation(description: "the rows are laid out")
        DispatchQueue.main.async { laidOut.fulfill() }
        wait(for: [laidOut])
    }
}
