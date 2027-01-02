import XCTest

@testable import MotileKit

/// What the line at the end of a running thread counts from.
final class WorkingLineTests: XCTestCase {
    private func since(_ more: JSON) -> Double? {
        let json: JSON = ["running": true, "started_at": 10.0]
        return Activity(json: json.merging(more) { $1 }, waiting: [], context: nil, outOfReach: false).workingSince
    }

    func testAChatsRunningTurnSaysHowLongAndAtWhichCall() {
        let label = { (more: JSON) in LiveTurn(json: (["words": "Working"] as JSON).merging(more) { $1 }).label }
        let since = Date().timeIntervalSince1970 - 12.5
        XCTAssertEqual(label(["since": since, "now": "Running make"]), "Working for 12s · Running make")
        XCTAssertEqual(label(["since": since]), "Working for 12s")
        XCTAssertEqual(label([:]), "Working…")
        XCTAssertEqual(label(["words": "Waiting for your approval", "waits": true]), "Waiting for your approval")
    }

    func testItCountsFromTheCompactionWhileOneRuns() {
        XCTAssertEqual(since([:]), 10)
        XCTAssertEqual(since(["compacting": true, "compacting_since": 50.0]), 50)
        XCTAssertNil(since(["compacting": true]), "the turn's time isn't the compaction's on a server too old to say")
    }
}
