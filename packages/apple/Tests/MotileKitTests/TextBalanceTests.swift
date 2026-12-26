import SwiftUI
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

    func testALongWordStaysWhole() {
        let word = "fixInternationalizationOfRightToLeftText"
        let label = text("\(word) is ok now")
        let room = ceil(label.bounds(width: .greatestFiniteMagnitude).width * 0.95)
        XCTAssertGreaterThanOrEqual(label.balancedWidth(within: room), text(word).size().width)
    }

    func testAPathBreaksBetweenItsFolders() {
        let path = "Update apps/android/InfoCard.kt"
        XCTAssertEqual(path.unbreakableRanges.map { String(path[$0]) }, ["Update", "apps/", "android/", "InfoCard.kt"])
    }

    @MainActor
    func testACardFitsItsBalancedTitle() {
        func size(_ title: String) -> CGSize {
            let card = InfoCard(title: title) { InfoSection { Text("api") } }
            #if os(macOS)
            return NSHostingController(rootView: card).view.fittingSize
            #else
            return UIHostingController(rootView: card).sizeThatFits(in: UIView.layoutFittingExpandedSize)
            #endif
        }
        let (one, two) = (size("Add API Rate Limiting"), size("Bug 5: Keep right-to-left messages inside their bubble"))
        XCTAssertLessThan(two.width, 230)
        XCTAssertEqual(two.height, one.height + InfoCardSize.lineHeight, accuracy: 1)
    }
}
