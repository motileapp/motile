@testable import MotileKit
import XCTest

final class ArrivalsTests: XCTestCase {
    private var arrivals = Arrivals()
    private var done: [String] = []

    private func take(at now: TimeInterval, atOnce: Bool = false) -> [String] {
        done = []
        while let work = arrivals.next(at: now, atOnce: atOnce) { work.forEach { $0() } }
        return done
    }

    private func decoded(_ id: UInt64, _ name: String) {
        arrivals.decoded(id, [{ [unowned self] in done.append(name) }])
    }

    func testWorkIsDoneInTheOrderItsEventsCame() {
        let (list, rows) = (arrivals.arrived(at: 0), arrivals.arrived(at: 0))
        decoded(rows, "rows")
        XCTAssertEqual(take(at: 0.01), [])
        decoded(list, "list")
        XCTAssertEqual(take(at: 0.02), ["list", "rows"])
    }

    func testWhatTakesLongToDecodeHoldsUpTheRestOnlyBriefly() {
        let (list, rows, activity) = (arrivals.arrived(at: 0), arrivals.arrived(at: 1), arrivals.arrived(at: 1))
        decoded(rows, "rows")
        decoded(activity, "activity")
        XCTAssertEqual(arrivals.wait(at: 1), 0)
        XCTAssertEqual(take(at: 1), ["rows", "activity"])
        XCTAssertNil(arrivals.wait(at: 1))
        decoded(list, "list")
        XCTAssertEqual(take(at: 60), ["list"])
    }

    func testWorkSaysWhenItMayGoAheadOfWhatIsStillDecoded() throws {
        _ = arrivals.arrived(at: 0)
        decoded(arrivals.arrived(at: 0.01), "rows")
        XCTAssertEqual(try XCTUnwrap(arrivals.wait(at: 0.02)), Arrivals.patience - 0.02, accuracy: 1e-9)
        XCTAssertEqual(take(at: Arrivals.patience), ["rows"])
    }

    func testAnOpeningThreadWaitsForNothingBeforeIt() {
        _ = arrivals.arrived(at: 0)
        decoded(arrivals.arrived(at: 0), "rows")
        XCTAssertEqual(take(at: 0, atOnce: true), ["rows"])
    }

    func testAnEventWithNothingToDoHoldsUpNothing() {
        let (dropped, rows) = (arrivals.arrived(at: 0), arrivals.arrived(at: 0))
        decoded(rows, "rows")
        arrivals.decoded(dropped, [])
        XCTAssertEqual(take(at: 0), ["rows"])
        XCTAssertEqual(arrivals.count, 0)
    }
}
