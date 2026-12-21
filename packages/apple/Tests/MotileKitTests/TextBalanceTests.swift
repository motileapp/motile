import XCTest

@testable import MotileKit

/// Balanced text wraps in as many lines as at its widest, made as alike in length as they can be.
final class TextBalanceTests: XCTestCase {
    private func text(_ string: String) -> NSAttributedString {
        NSAttributedString(string: string, attributes: [.font: Theme.smallFont])
    }

    func testTwoLinesComeOutAlikeInLength() {
        let label = text("Check reported MakerWorld profiles · 12:00 · No change")
        let room = ceil(label.bounds(width: .greatestFiniteMagnitude).width * 0.8)
        let width = label.balancedWidth(within: room)
        XCTAssertLessThan(width, room * 0.75)
        XCTAssertEqual(label.bounds(width: width).height, label.bounds(width: room).height)
        XCTAssertGreaterThan(label.bounds(width: width - 1).height, label.bounds(width: room).height)
    }

    func testOneLineKeepsItsRoom() {
        let label = text("No change")
        XCTAssertEqual(label.balancedWidth(within: 400), 400)
    }
}
