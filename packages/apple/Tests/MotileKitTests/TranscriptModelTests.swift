@testable import MotileKit
import XCTest

/// What a transcript's view shows while another thread opens in it.
final class TranscriptModelTests: XCTestCase {
    private final class View {
        var shown: [String] = []
        var keeps = false
        var place: TranscriptPlace?
        var isFarFromEnd = true
    }

    private let view = View()

    private func transcript(showing rows: [String]) -> TranscriptModel {
        let transcript = TranscriptModel()
        let view = view
        transcript.attach(
            TranscriptModel.Hooks(
                reset: { rows, _, _ in (view.shown, view.keeps) = (rows.map(\.id), false) }, pendingIsOpen: { false },
                place: { view.place }, isFarFromEnd: { view.isFarFromEnd },
                keep: { view.keeps = true },
                splice: { start, remove, rows in view.shown.replaceSubrange(start..<(start + remove), with: rows.map(\.id)) },
                pending: { _ in }, activity: { _ in }, recolor: { _, _ in }, earlier: { _ in }, live: { _ in }, findFrom: { _ in nil },
                found: { _ in }, reveal: { _, _, _ in }
            ), owner: view)
        transcript.begin(threadID: "before")
        apply(rows, reset: true, to: transcript)
        return transcript
    }

    private func apply(_ ids: [String], reset: Bool, at: TranscriptPlace? = nil, loading: Bool = false, to transcript: TranscriptModel) {
        let rows = ids.map { RowModel(id: $0, itemID: $0, kind: .time("Today 21:53")) }
        transcript.apply(reset: reset, start: 0, remove: 0, rows: rows, earlier: false, at: at, loading: loading)
    }

    func testAThreadsRowsTakeThePlaceOfTheOnesBefore() {
        let transcript = transcript(showing: ["a"])
        transcript.begin(threadID: "next", keepingRows: true)
        XCTAssertEqual(view.shown, ["a"])
        XCTAssertTrue(view.keeps)
        apply(["b"], reset: true, to: transcript)
        XCTAssertEqual(view.shown, ["b"])
        XCTAssertFalse(transcript.awaitsRows)
    }

    func testAThreadWhoseRowsTakeLongDoesNotShowTheOnesBefore() {
        let transcript = transcript(showing: ["a"])
        transcript.begin(threadID: "next", keepingRows: true)
        transcript.dropKeptRows()
        XCTAssertEqual(view.shown, [])
        XCTAssertFalse(transcript.isEmpty, "it isn't known to be empty until its rows are in")
        var kept = false
        transcript.leave { _ in kept = true }
        XCTAssertFalse(kept, "its place stays where it was left")
        apply(["old"], reset: false, to: transcript)
        XCTAssertEqual(view.shown, [], "what it was sent while it was last open doesn't show")
        apply(["b"], reset: true, to: transcript)
        XCTAssertEqual(view.shown, ["b"])
    }

    func testAPlaceNearTheEndIsNotKeptAndLetsGoOfTheOneKept() {
        let transcript = transcript(showing: ["a", "b"])
        var kept: [TranscriptPlace?] = []
        view.place = TranscriptPlace(rowID: "a", delta: 12)
        transcript.settled { kept.append($1) }
        view.place = TranscriptPlace(rowID: "b", delta: 4)
        view.isFarFromEnd = false
        transcript.settled { kept.append($1) }
        transcript.leave { kept.append($0) }
        XCTAssertEqual(kept, [TranscriptPlace(rowID: "a", delta: 12), nil, nil])
    }

    func testAThreadLeftWhereItOpenedOpensThereAgain() {
        let transcript = transcript(showing: ["a"])
        let left = TranscriptPlace(rowID: "b", delta: 12)
        transcript.begin(threadID: "next")
        apply(["b"], reset: true, at: left, to: transcript)
        view.place = left
        view.isFarFromEnd = false
        var kept: TranscriptPlace?
        transcript.leave { kept = $0 }
        XCTAssertEqual(kept, left)
    }

    func testAThreadWhoseServerHasYetToSendItsRowsLoadsUntilTheyComeOrThereAreNone() {
        let transcript = transcript(showing: ["a"])
        for ends in [{ self.apply(["b"], reset: false, to: transcript) }, { transcript.setLive(true) }] {
            transcript.begin(threadID: "next", keepingRows: true)
            apply([], reset: true, loading: true, to: transcript)
            XCTAssertEqual(view.shown, [])
            XCTAssertTrue(transcript.isLoading)
            XCTAssertFalse(transcript.isEmpty)
            ends()
            XCTAssertFalse(transcript.isLoading)
        }
        XCTAssertTrue(transcript.isEmpty)
    }

    func testAThreadThatCannotBeOpenedIsEmpty() {
        let transcript = transcript(showing: ["a"])
        transcript.begin(threadID: "next", keepingRows: true)
        transcript.dropKeptRows(failed: true)
        XCTAssertEqual(view.shown, [])
        XCTAssertTrue(transcript.isEmpty)
    }
}
