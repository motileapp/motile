import XCTest

@testable import MotileKit

final class CodeSheetTests: XCTestCase {
    private func sheet(_ lines: [String]) -> CodeSheet {
        let sheet = CodeSheet()
        sheet.set(CodeDocument(id: "a", files: [CodeFile(path: "a.py", lines: lines)], truncated: false, headed: false), collapsed: [], width: 400)
        return sheet
    }

    private func at(_ line: Int, _ offset: Int) -> CodeSheet.Place {
        CodeSheet.Place(file: 0, line: line, offset: offset)
    }

    func testFindingMatchesWhateverTheCaseAndAccents() throws {
        let document = try XCTUnwrap(sheet(["Café cafe", "CAFE", "nothing"]).document)
        let found = CodeSheet.find("cafe", in: document)
        XCTAssertEqual(found.map(\.line), [0, 0, 1])
        XCTAssertEqual(found.map(\.range), [NSRange(location: 0, length: 4), NSRange(location: 5, length: 4), NSRange(location: 0, length: 4)])
    }

    func testFindingDoesNotOverlapAndIgnoresABlankQuery() throws {
        let document = try XCTUnwrap(sheet(["aaaa"]).document)
        XCTAssertEqual(CodeSheet.find("aa", in: document).map(\.range.location), [0, 2])
        XCTAssertTrue(CodeSheet.find("  ", in: document).isEmpty)
    }

    func testTheCurrentMatchStartsUnderTheTopOfTheView() {
        let sheet = sheet((1...100).map { "line \($0)" })
        let document = sheet.document!
        sheet.setMatches(CodeSheet.find("line 5", in: document))
        XCTAssertEqual(sheet.matches.map(\.line), [4, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58])
        XCTAssertEqual(sheet.firstMatch(from: 0), 0)
        XCTAssertEqual(sheet.firstMatch(from: CodeSheet.lineHeight * 20), 1)
        XCTAssertEqual(sheet.firstMatch(from: CodeSheet.lineHeight * 99), 0)
    }

    func testAThirdClickSelectsItsLineWithTheBreak() {
        let sheet = sheet(["let a = 1", "let b = 2"])
        XCTAssertTrue(sheet.span(at: at(0, 4), by: .line) == (at(0, 0), at(1, 0)))
        XCTAssertTrue(sheet.span(at: at(1, 4), by: .line) == (at(1, 0), at(1, 9)))
    }

    func testADragFromADoubleClickSelectsWholeWords() throws {
        let sheet = sheet(["alpha beta gamma"])
        let anchor = sheet.span(at: at(0, 7), by: .word)
        XCTAssertTrue(anchor == (at(0, 6), at(0, 10)))
        let forward = try XCTUnwrap(sheet.selected(from: anchor, to: at(0, 12), by: .word))
        XCTAssertTrue(forward == (at(0, 6), at(0, 16)))
        let back = try XCTUnwrap(sheet.selected(from: anchor, to: at(0, 1), by: .word))
        XCTAssertTrue(back == (at(0, 0), at(0, 10)))
        XCTAssertNil(sheet.selected(from: (at(0, 2), at(0, 2)), to: at(0, 2), by: .letter))
    }

    func testAShiftClickExtendsFromTheFarEndOfTheSelection() throws {
        let sheet = sheet(["alpha beta gamma"])
        sheet.selection = (at(0, 6), at(0, 10))
        let after = try XCTUnwrap(sheet.extending(to: at(0, 14)))
        XCTAssertTrue(after == (at(0, 6), at(0, 6)))
        let before = try XCTUnwrap(sheet.extending(to: at(0, 2)))
        XCTAssertTrue(before == (at(0, 10), at(0, 10)))
    }

    func testAStepAskedWhileSearchingIsTakenOnceTheMatchesAreFound() {
        let sheet = sheet(["a", "a", "a"])
        let finder = CodeFinder(sheet: sheet)
        finder.update(CodeFindRequest(query: "a", steps: 1, back: false, closes: 0))
        finder.update(CodeFindRequest(query: "a", steps: 2, back: false, closes: 0))
        let found = expectation(description: "found")
        func check() {
            guard sheet.matches.isEmpty else { return found.fulfill() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.01, execute: check)
        }
        check()
        wait(for: [found], timeout: 2)
        XCTAssertEqual(sheet.currentMatch, 2)
    }
}
