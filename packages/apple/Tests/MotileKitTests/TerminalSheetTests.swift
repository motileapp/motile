import CoreGraphics
import XCTest

@testable import MotileKit

/// Where a terminal's lines are scrolled to.
final class TerminalSheetTests: XCTestCase {
    func testTheHistoryStaysAboveTheViewScrolledToTheBottom() {
        let sheet = TerminalSheet(fontSize: 12)
        let viewport = 2 * TerminalSheet.inset + 10.6 * sheet.cell.height
        let rows = sheet.grid(for: CGSize(width: 400, height: viewport)).rows
        let line: JSON = ["runs": [["col": 0, "text": "% clear"]]]
        sheet.screen.apply(TerminalChange(json: ["size": [40, rows], "history": [line]]))

        let bottom = sheet.height(in: viewport) - viewport
        XCTAssertEqual(bottom, sheet.top(ofLine: 1) - TerminalSheet.inset, accuracy: 0.001)
        XCTAssertLessThanOrEqual(sheet.top(ofLine: 1) + CGFloat(rows) * sheet.cell.height, bottom + viewport)
    }

    func testAnEmptyHistoryFitsTheView() {
        let sheet = TerminalSheet(fontSize: 12)
        let viewport = 2 * TerminalSheet.inset + 10.6 * sheet.cell.height
        let rows = sheet.grid(for: CGSize(width: 400, height: viewport)).rows
        sheet.screen.apply(TerminalChange(json: ["size": [40, rows]]))
        XCTAssertEqual(sheet.height(in: viewport), viewport)
    }
}
