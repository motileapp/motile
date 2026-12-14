import XCTest

@testable import MotileKit

/// How the Memory tab names a bot's memory files and says what each holds.
final class MemoryFileTests: XCTestCase {
    private func file(_ path: String, kind: String, bytes: Int = 10, lines: Int, by: String? = nil) -> MemoryFile {
        var json: JSON = ["path": path, "kind": kind, "bytes": bytes, "lines": lines, "preview": "", "changed_at": Date().timeIntervalSince1970]
        json["by"] = by
        return MemoryFile(json)
    }

    func testAFileIsNamedByItsFileAndAJournalByItsMonth() {
        XCTAssertEqual(file("MEMORY.md", kind: "index", lines: 1).name, "MEMORY.md")
        XCTAssertEqual(file("memory/stablecog-stack.md", kind: "topic", lines: 1).name, "stablecog-stack.md")
        XCTAssertEqual(file("memory/journal/2026-12.md", kind: "journal", lines: 1).name, "December 2026")
        XCTAssertEqual(file("memory/journal/2026-13.md", kind: "journal", lines: 1).name, "2026-13.md")
    }

    func testItsDetailCountsLinesOrEntriesAndSaysWhoChangedIt() {
        XCTAssertEqual(file("MEMORY.md", kind: "index", lines: 14, by: "You").detail, "14 lines · just now · You")
        XCTAssertEqual(file("memory/trips.md", kind: "topic", lines: 1).detail, "1 line · just now")
        XCTAssertEqual(file("memory/journal/2026-12.md", kind: "journal", lines: 3).detail, "3 entries · just now")
        XCTAssertEqual(file("MEMORY.md", kind: "index", bytes: 0, lines: 0).detail, "Empty")
    }

    func testALinkOpensTheFileItNamesOfTheKindItsPathSays() {
        let link = { (url: String) in MemoryFile.path(of: URL(string: url)!) }
        XCTAssertEqual(link("motile-memory:memory/deploys.md"), "memory/deploys.md")
        XCTAssertEqual(link("motile-memory:memory/my%20notes.md"), "memory/my notes.md")
        XCTAssertNil(link("https://example.com/memory/deploys.md"))
        XCTAssertEqual(MemoryFile(path: "memory/journal/2026-12.md").kind, .journal)
        XCTAssertEqual(MemoryFile(path: "memory/deploys.md").kind, .topic)
        XCTAssertEqual(MemoryFile(path: "MEMORY.md").kind, .index)
        XCTAssertEqual(MemoryFile(path: "memory/journal/2026-12.md").name, "December 2026")
    }

    func testEarlierEntriesAreShownAPageAtATime() {
        XCTAssertEqual(MemoryFile.showEarlier(1), "Show 1 earlier entry")
        XCTAssertEqual(MemoryFile.showEarlier(42), "Show 42 earlier entries")
        XCTAssertEqual(MemoryFile.showEarlier(420), "Show 100 earlier entries")
    }
}
