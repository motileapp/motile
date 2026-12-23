import XCTest

@testable import MotileKit

/// Which way out of a bot's page shows, on a page of twenty screens of a hundred points.
final class PageJumpsTests: XCTestCase {
    private func jumps(_ offsets: CGFloat..., content: CGFloat = 2000) -> PageJumps {
        var jumps = PageJumps()
        for offset in offsets { jumps.follow(offset: offset, content: content, screen: 100) }
        return jumps
    }

    func testTheWayDownShowsThreeScreensDownUntilTheLastScreen() {
        XCTAssertNil(jumps(100, 299).shown)
        XCTAssertEqual(jumps(100, 300).shown, .bottom)
        XCTAssertEqual(jumps(300, 1800).shown, .bottom)
        XCTAssertNil(jumps(300, 1801).shown)
    }

    func testTheWayUpShowsScrollingUpUntilThreeScreensFromTheTop() {
        XCTAssertEqual(jumps(1900, 1800).shown, .top)
        XCTAssertEqual(jumps(1900, 300).shown, .top)
        XCTAssertNil(jumps(1900, 299).shown)
    }

    func testAWobbleDoesntTurnItAround() {
        XCTAssertEqual(jumps(1000, 980, 1000, 980).shown, .bottom)
        XCTAssertEqual(jumps(1000, 990, 980, 970).shown, .top)
        XCTAssertEqual(jumps(1000, 900, 920).shown, .top)
        XCTAssertEqual(jumps(1000, 900, 930).shown, .bottom)
    }

    func testTheBounceAtTheEndIsNoWayUp() {
        XCTAssertNil(jumps(1000, 1900, 2000, 1950, 1900).shown)
    }

    func testAShortPageShowsNeither() {
        XCTAssertNil(jumps(200, 400, content: 500).shown)
        XCTAssertNil(jumps(400, 200, content: 500).shown)
    }

    func testRestingLetsItGoUntilTheNextScroll() {
        var jumps = jumps(1000)
        jumps.rested()
        XCTAssertNil(jumps.shown)
        XCTAssertFalse(jumps.follow(offset: 1000, content: 2000, screen: 100))
        XCTAssertNil(jumps.shown)
        XCTAssertTrue(jumps.follow(offset: 1010, content: 2000, screen: 100))
        XCTAssertNil(jumps.shown)
        jumps.follow(offset: 1030, content: 2000, screen: 100)
        XCTAssertEqual(jumps.shown, .bottom)
    }
}
