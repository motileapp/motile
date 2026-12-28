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

    /// The paragraphs, each a line and as deep in quotes as it says.
    private func laid(_ paras: [(text: String, depth: Int)]) -> (lines: Lines, bars: [CGRect]) {
        let text = paras.map(\.text).joined(separator: "\n")
        var start = 0
        let json: [JSON] = paras.enumerated().map { index, para in
            let len = para.text.utf16.count + (index < paras.count - 1 ? 1 : 0)
            defer { start += len }
            return ["kind": para.depth > 0 ? "quote" : "body", "depth": para.depth, "start": start, "len": len]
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

        func line(_ index: Int) -> CGRect {
            system.layout.lineFragmentRect(forGlyphAt: system.layout.glyphIndexForCharacter(at: starts[index]), effectiveRange: nil)
        }

        func baseline(_ index: Int) -> CGFloat {
            line(index).minY + system.layout.location(forGlyphAt: system.layout.glyphIndexForCharacter(at: starts[index])).y
        }
    }
}
