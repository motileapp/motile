import SwiftUI
import XCTest

@testable import MotileKit

/// What Search Project Contents shows of a line: its colours and its matches, placed by the
/// UTF-16 offsets the core sends, past characters that take two units.
final class PanelSearchTests: XCTestCase {
    private func line(_ json: JSON) -> FoundContents.Line {
        FoundContents(json: ["files": [["path": "src/a.rs", "name": "a.rs", "folder": "src", "count": 1, "lines": [json]]]]).files[0].lines[0]
    }

    private func runs(_ text: AttributedString) -> [(String, Bool)] {
        text.runs.map { run in (String(text[run.range].characters), run.backgroundColor != nil) }
    }

    func testTheMatchesAreLitWhereTheCoreSaysPastAnEmoji() {
        let found = line(["line": 3, "text": "let 🦀 = crab;", "spans": [0, 3, 2], "matches": [[9, 13]]])
        XCTAssertEqual(found.line, 3)
        XCTAssertEqual(found.matches, [9..<13])
        let lit = runs(found.shown).filter(\.1).map(\.0)
        XCTAssertEqual(lit, ["crab"])
        XCTAssertEqual(String(found.shown.characters), "let 🦀 = crab;")
    }

    func testAMatchOutsideTheLineIsLeftOut() {
        let found = line(["line": 1, "text": "abc", "spans": [], "matches": [[2, 9], [1, 2]]])
        XCTAssertEqual(runs(found.shown).filter(\.1).map(\.0), ["b"])
    }

    func testTheColoursSplitTheLineIntoRuns() {
        let found = line(["line": 1, "text": "fn main", "spans": [0, 2, 1, 3, 4, 3], "matches": []])
        XCTAssertEqual(runs(found.shown).map(\.0), ["fn", " ", "main"])
    }
}
