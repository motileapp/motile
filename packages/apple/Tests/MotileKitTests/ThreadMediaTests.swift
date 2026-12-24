import XCTest

@testable import MotileKit

/// The Media tab's grid and the viewer as a thread's images and videos load, come and go.
final class ThreadMediaTests: XCTestCase {
    private func change(_ placed: String, _ media: [String], older: Int = 0, newer: Int = 0) -> ThreadMedia.Change {
        let media = media.map { ["id": "i/\($0)", "media": $0, "item": "i", "row": "r", "name": $0] }
        return ThreadMedia.Change(json: ["placed": placed, "media": media, "older": older, "newer": newer, "videos": 0])
    }

    private func loaded(_ media: [String], older: Int = 0, newer: Int = 0) -> ThreadMedia {
        var loaded = ThreadMedia()
        loaded.take(change("all", media, older: older, newer: newer))
        return loaded
    }

    private func viewed(_ media: String, row: String = "r") -> ViewedMedia {
        ViewedMedia(name: media, video: false, source: .media(media), shownIn: ShownIn(item: "i", row: row))
    }

    func testPagesGoOnTheListAtTheirSide() {
        var media = ThreadMedia.taking(change("all", ["c", "d"], older: 2), to: nil)
        media = ThreadMedia.taking(change("older", ["a", "b"]), to: media)
        media = ThreadMedia.taking(change("newer", ["e"]), to: media)

        XCTAssertEqual(media?.items.map(\.media), ["a", "b", "c", "d", "e"])
        XCTAssertEqual(media?.count, 5)
        XCTAssertNil(ThreadMedia.taking(change("older", ["a"]), to: nil))
    }

    func testTheGridAsksForTwoMoreScreensBeforeFewerThanTwoAreLeft() {
        let grid = MediaGridLayout(size: CGSize(width: 400, height: 500))
        XCTAssertEqual(grid.columns, 3)
        XCTAssertEqual(grid.screen, 4)

        XCTAssertEqual(grid.wanted(from: 0), 36)
        XCTAssertEqual(grid.wanted(from: 1), 60)
        XCTAssertEqual(grid.wanted(from: 8), 60)
        XCTAssertEqual(grid.wanted(from: 9), 84)
        for row in 0..<100 { XCTAssertGreaterThanOrEqual(grid.wanted(from: row), (row + 3 * grid.screen) * grid.columns) }
    }

    func testTheGridDrawsOnlyWhatIsInSightAndCloseBy() {
        let grid = MediaGridLayout(size: CGSize(width: 400, height: 500))

        XCTAssertEqual(grid.drawn(from: 0, of: 10_000), 0..<39)
        XCTAssertEqual(grid.drawn(from: 1000, of: 10_000), 2988..<3039)
        XCTAssertEqual(grid.drawn(from: 3333, of: 10_000), 9987..<10_000)
        XCTAssertEqual(grid.drawn(from: 50, of: 4), 4..<4)
        XCTAssertEqual(grid.rows(10_000), 3334)
    }

    func testOneOpenedFromItsRowGoesOnAmongTheThreadsAndKeepsItsOwnFields() {
        var pressed = viewed("b")
        pressed.drawnSize = CGSize(width: 40, height: 40)
        var viewing = Viewing(items: [pressed], index: 0, threadID: "t")

        viewing.take(loaded(["x", "y"], older: 3), from: .viewer)
        XCTAssertNil(viewing.list)
        XCTAssertEqual(viewing.item, pressed)

        viewing.take(loaded(["a", "b", "c"], older: 173, newer: 14), from: .viewer)
        XCTAssertEqual(viewing.item, pressed)
        XCTAssertEqual(viewing.index, 174)
        XCTAssertEqual(viewing.count, 190)
    }

    func testTheViewerStaysOnWhatItShowsAsPagesLoadAndOthersComeAndGo() {
        var viewing = Viewing("i/c", in: loaded(["b", "c"], older: 1), of: "t")!
        XCTAssertEqual(viewing.index, 2)

        viewing.take(loaded(["a", "b", "c"]), from: .tab)
        XCTAssertEqual(viewing.index, 2)
        viewing.take(loaded(["a", "b", "c", "d"]), from: .tab)
        XCTAssertEqual(viewing.count, 4)
        viewing.take(loaded(["b", "c", "d"]), from: .tab)
        XCTAssertEqual(viewing.index, 1)
        XCTAssertEqual(viewing.item, viewed("c"))
    }

    func testTheViewerShowsWhatTookThePlaceOfOneThatIsGone() {
        var viewing = Viewing("i/c", in: loaded(["a", "b", "c"]), of: "t")!

        viewing.take(loaded(["a", "b"]), from: .tab)

        XCTAssertEqual(viewing.item, viewed("b"))
    }

    func testTheSameFileShownTwiceStaysTheOneShown() {
        var viewing = Viewing(items: [viewed("a"), viewed("a")], index: 1, threadID: "t")
        viewing.take(loaded(["a", "a"]), from: .viewer)
        XCTAssertTrue(viewing.go(1))

        viewing.take(loaded(["a", "a", "b"]), from: .viewer)

        XCTAssertEqual(viewing.index, 1)
    }

    func testGoesAroundTheEndsOnlyToWhatIsLoaded() {
        var viewing = Viewing("i/c", in: loaded(["b", "c"], older: 1), of: "t")!

        XCTAssertFalse(viewing.go(-1))
        XCTAssertTrue(viewing.go(1))
        XCTAssertFalse(viewing.go(1))
        XCTAssertEqual(viewing.item, viewed("b"))

        viewing.take(loaded(["a", "b", "c"]), from: .tab)
        XCTAssertTrue(viewing.go(2))
        XCTAssertEqual(viewing.item, viewed("c"))
    }

    func testTheViewerGoesThroughTheMediaTabsInItsOrderAndTheTranscriptsInItsOwn() {
        var tab = Viewing("i/c", in: loaded(["a", "b", "c"]), of: "t")!
        XCTAssertEqual(tab.position, 0, "the newest comes first")
        XCTAssertEqual(tab.index, 2, "and is the last of them")
        XCTAssertTrue(tab.go(1))
        XCTAssertEqual(tab.item, viewed("b"), "next is older")
        XCTAssertEqual(tab.position, 1)
        tab.take(loaded(["a", "b", "c", "d"]), from: .tab)
        XCTAssertEqual(tab.item, viewed("b"), "what is shown stays as a new one comes before it")
        XCTAssertEqual(tab.position, 2)
        XCTAssertEqual(tab.index, 1)

        var transcript = Viewing(items: [viewed("b")], index: 0, threadID: "t")
        transcript.take(loaded(["a", "b", "c"]), from: .viewer)
        XCTAssertEqual(transcript.position, 1)
        XCTAssertTrue(transcript.go(1))
        XCTAssertEqual(transcript.item, viewed("c"), "next is newer")
    }
}
