import XCTest

@testable import MotileKit

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A reply's table never breaks a word: a column is never narrower than its widest word, and a
/// table that fits keeps its own width.
final class TableContentTests: XCTestCase {
    private func cell(_ text: String) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [.font: PlatformFont.ui(.sm)])
    }

    private func table(_ rows: [[String]]) -> TableContent {
        TableContent(cells: rows.map { $0.map(cell) }, headers: 1, sources: rows.map { $0.map { _ in NSRange(location: 0, length: 0) } })
    }

    func testATableThatFitsKeepsItsWidth() {
        let table = table([["Client", "Result"], ["20 a second", "All pass"]])
        let layout = table.layout(width: 700)
        XCTAssertLessThan(layout.size.width, 700)
        XCTAssertEqual(layout.size, table.layout(width: 2000).size, "it isn't stretched to the width it has")
    }

    func testAColumnIsNeverNarrowerThanItsWidestWord() {
        let rows = [["Delegate"] + (1...20).map { "R\($0)" }, ["Claude Opus 5.5"] + Array(repeating: "9.5", count: 19) + ["no score"]]
        let layout = table(rows).layout(width: 390)
        XCTAssertGreaterThan(layout.size.width, 390, "it scrolls rather than squeezing its columns")
        for (column, width) in layout.columnWidths.enumerated() {
            let widest = rows.map { $0[column] }.flatMap { $0.split(separator: " ") }
                .map { cell(String($0)).bounds(width: .greatestFiniteMagnitude).width }.max() ?? 0
            XCTAssertGreaterThanOrEqual(width - 2 * TableContent.sidePadding, widest, "column \(column)")
        }
    }

    func testColumnsShareWhatIsLeftOverTheirWidestWords() {
        let widths = TableContent.columnWidths(least: [50, 50], most: [150, 350], width: 300)
        XCTAssertEqual(widths, [100, 200])
        XCTAssertEqual(TableContent.columnWidths(least: [50, 50], most: [100, 120], width: 300), [100, 120])
    }

    func testTheTablesLineIsAsTallAsTheTableAtItsWidth() {
        let table = table([["Finding", "Why"], ["Opus", "A log a running process keeps appending to no longer puts its home off on every pass"]])
        let system = TextSystem()
        system.update(to: NSAttributedString(string: "\u{200B}", attributes: [.font: Theme.smallFont, .motileTable: table]))
        XCTAssertEqual(system.height(forWidth: 300), table.layout(width: 300).size.height)
        XCTAssertEqual(system.height(forWidth: 700), table.layout(width: 700).size.height)
    }
}
