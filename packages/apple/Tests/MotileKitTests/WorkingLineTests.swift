import XCTest

@testable import MotileKit

/// What the line at the end of a running thread counts from.
final class WorkingLineTests: XCTestCase {
    private func since(_ more: JSON) -> Double? {
        let json: JSON = ["running": true, "started_at": 10.0]
        return Activity(json: json.merging(more) { $1 }, waiting: [], context: nil, outOfReach: false).workingSince
    }

    func testItCountsFromTheCompactionWhileOneRuns() {
        XCTAssertEqual(since([:]), 10)
        XCTAssertEqual(since(["compacting": true, "compacting_since": 50.0]), 50)
        XCTAssertNil(since(["compacting": true]), "the turn's time isn't the compaction's on a server too old to say")
    }
}
