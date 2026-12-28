import XCTest

@testable import MotileKit

/// A quote's bar is as long as its text, whatever comes after it.
final class QuoteBarTests: XCTestCase {
    func testTheBarEndsWithTheTextAndNotInTheGapUnderIt() {
        let (system, bars) = laid([("Said before.", 0), ("The quote.", 1), ("Said after.", 0)])
        XCTAssertEqual(bars.count, 1)
        XCTAssertEqual(bars[0].minY, system.line(1).minY, accuracy: 0.01)
        // As much of it is under the letters as over them.
        let font = Theme.proseFont
        let baseline = system.baseline(1)
        XCTAssertEqual(bars[0].maxY - (baseline - font.descender), baseline - font.ascender - bars[0].minY, accuracy: 0.01)
        XCTAssertLessThan(bars[0].maxY, system.line(1).maxY - 8)
    }

    func testTheBarGoesOnBetweenTheParagraphsOfAQuote() {
        let (system, bars) = laid([("The first.", 1), ("The second.", 1), ("Said after.", 0)])
        XCTAssertEqual(bars.count, 2)
        XCTAssertEqual(bars[0].maxY, bars[1].minY, accuracy: 0.01)
        XCTAssertLessThan(bars[1].maxY, system.line(1).maxY - 8)
    }

    func testAQuoteInAQuoteEndsItsOwnBarAlone() {
        let (system, bars) = laid([("The inner.", 2), ("The outer.", 1)])
        XCTAssertEqual(bars.count, 3)
        XCTAssertEqual(bars[0].maxY, system.line(1).minY, accuracy: 0.01)
        XCTAssertLessThan(bars[1].maxY, system.line(0).maxY - 8)
    }

    func testAQuoteInAListHasItsBarBesideItsOwnText() {
        let (system, bars) = laid([item("1.\tOne.", marker: true), item("The quote.", quotes: [1]), item("2.\tTwo.", marker: true)])
        XCTAssertEqual(bars.map(\.minX), [system.left + 23])
        XCTAssertEqual(system.text(1), system.left + 36, accuracy: 0.01)
        XCTAssertLessThan(bars[0].maxY, system.line(1).maxY - 6)
    }

    func testAListInAQuoteHasTheBarBeforeItsMarkers() {
        let (system, bars) = laid([item("1.\tOne.", marker: true, quotes: [0]), item("The inner.", quotes: [0, 1])])
        XCTAssertEqual(bars.map(\.minX), [1, 1, 37].map { system.left + $0 })
        XCTAssertEqual(bars[0].maxY, bars[1].minY, accuracy: 0.01)
    }

    func testTheQuotesTwoItemsStartWithAreApart() {
        let (system, bars) = laid([item("1.\tOne.", marker: true, quotes: [1]), item("2.\tTwo.", marker: true, quotes: [1])])
        XCTAssertEqual(bars.map(\.minX), [23, 23].map { system.left + $0 })
        XCTAssertEqual(system.text(0), system.left + 4, accuracy: 0.01)
        XCTAssertLessThan(bars[0].maxY, bars[1].minY - 4)
    }

    private typealias Paragraph = (text: String, kind: JSON)

    private func item(_ text: String, marker: Bool = false, quotes: [Int] = []) -> Paragraph {
        (text, ["kind": "list_item", "depth": 1, "marker": marker, "quotes": quotes])
    }

    /// The paragraphs, each a line and as deep in quotes as it says.
    private func laid(_ paras: [(text: String, depth: Int)]) -> (lines: Lines, bars: [CGRect]) {
        laid(paras.map { ($0.text, ["kind": $0.depth > 0 ? "quote" : "body", "depth": $0.depth]) })
    }

    private func laid(_ paras: [Paragraph]) -> (lines: Lines, bars: [CGRect]) {
        let text = paras.map(\.text).joined(separator: "\n")
        var start = 0
        let json: [JSON] = paras.enumerated().map { index, para in
            let len = para.text.utf16.count + (index < paras.count - 1 ? 1 : 0)
            defer { start += len }
            return para.kind.merging(["start": start, "len": len]) { $1 }
        }
        let system = TextSystem()
        system.update(to: Typesetter.prose(["text": text, "paras": json]))
        _ = system.height(forWidth: 600)
        let whole = NSRange(location: 0, length: system.storage.length)
        let bars = (system.layout as? DecoratingLayoutManager)?.quoteBars(in: whole, storage: system.storage)
        return (Lines(system: system, starts: json.map { $0.int("start") }), bars ?? [])
    }

    private struct Lines {
        let system: TextSystem
        let starts: [Int]

        /// Where the paragraphs' lines start, and where one's first letter is.
        var left: CGFloat { system.container.lineFragmentPadding }

        func text(_ index: Int) -> CGFloat {
            system.layout.location(forGlyphAt: system.layout.glyphIndexForCharacter(at: starts[index])).x
        }

        func line(_ index: Int) -> CGRect {
            system.layout.lineFragmentRect(forGlyphAt: system.layout.glyphIndexForCharacter(at: starts[index]), effectiveRange: nil)
        }

        func baseline(_ index: Int) -> CGFloat {
            line(index).minY + system.layout.location(forGlyphAt: system.layout.glyphIndexForCharacter(at: starts[index])).y
        }
    }
}
