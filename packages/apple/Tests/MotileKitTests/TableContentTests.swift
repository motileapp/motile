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

    /// Two tables with the same words are two, with words between them or none: what is found, drawn
    /// and copied is each one's.
    func testTablesWithTheSameWordsStayTwo() throws {
        for between in ["", "The server\n"] {
            let rows = "Name\nserver\n"
            let text = rows + between + rows + "The server"
            var paras: [JSON] = []
            for (table, start) in [0, rows.count + between.count].enumerated() {
                if table == 1, !between.isEmpty { paras.append(["start": rows.count, "len": between.count, "kind": "body"]) }
                paras.append(["start": start, "len": 5, "kind": "cell", "table": table, "row": 0, "column": 0, "header": true])
                paras.append(["start": start + 5, "len": 7, "kind": "cell", "table": table, "row": 1, "column": 0])
            }
            paras.append(["start": text.count - 10, "len": 10, "kind": "body"])
            let prose = Typesetter.prose(["text": text, "paras": paras])
            XCTAssertEqual(Typesetter.words(of: prose), text)
            let system = TextSystem()
            system.update(to: prose)
            _ = system.height(forWidth: 300)
            XCTAssertEqual(system.tableBoxes(origin: .zero).count, 2)

            let last = NSRange(location: text.count - 6, length: 6)
            let shown = try XCTUnwrap(Typesetter.shownRange(last, in: prose))
            XCTAssertEqual((prose.string as NSString).substring(with: shown), "server")
            XCTAssertEqual(Typesetter.sentLocation(shown.location, in: prose), last.location)

            let inSecond = NSRange(location: rows.count + between.count + 5, length: 6)
            let found = Typesetter.found(prose, FoundMarks(ranges: [inSecond], current: 0))
            var marked: [Bool] = []
            for index in 0..<found.length where (found.string as NSString).character(at: index) == 0x200B {
                marked.append((found.attribute(.motileTable, at: index, effectiveRange: nil) as? TableContent)?.currentCell != nil)
            }
            XCTAssertEqual(marked, [false, true])
        }
    }
}
