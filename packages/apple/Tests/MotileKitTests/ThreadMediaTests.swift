import XCTest

@testable import MotileKit

/// A thread's images and videos as the core sends them, a few places at a time, and the viewer
/// going through all of them.
final class ThreadMediaTests: XCTestCase {
    private func shown(_ media: String, row: String = "r", at place: Int) -> GalleryMedia {
        GalleryMedia(json: ["media": media, "item": "i", "row": row, "name": media], place: place)
    }

    private func viewed(_ media: String, row: String = "r") -> ViewedMedia {
        ViewedMedia(name: media, video: false, source: .media(media), shownIn: ShownIn(item: "i", row: row))
    }

    func testPlacesSentLaterAddToThoseKnownUntilAReset() {
        var media = ThreadMedia()
        media.take(total: 100, videos: 2, reset: true, media: [shown("a", at: 40), shown("b", at: 41)])
        media.take(total: 100, videos: 2, reset: false, media: [shown("c", at: 42)])
        XCTAssertEqual(media.known.keys.sorted(), [40, 41, 42])
        XCTAssertEqual(media.place(ofCell: 0), 99, "the first cell shows the newest")

        media.take(total: 3, videos: 0, reset: true, media: [shown("d", at: 2), shown("e", at: 3)])
        XCTAssertEqual(media.known.keys.sorted(), [2], "a reset forgets the rest, and none past the last is kept")
        XCTAssertEqual(media.known[2]?.media, "d")
    }

    func testTheViewerKeepsWhatItShowsAndItsOwnFieldsAsPlacesArrive() {
        var pressed = viewed("b")
        pressed.drawnSize = CGSize(width: 40, height: 40)
        var viewing = Viewing(threadID: "t", count: 10, index: 5, known: [5: pressed])

        viewing.take([4: viewed("a"), 5: viewed("b"), 6: viewed("c")], count: 10, reset: false)

        XCTAssertEqual(viewing.item, pressed)
        XCTAssertEqual(viewing.known.keys.sorted(), [4, 5, 6])
        XCTAssertNil(viewing.known[7])
    }

    func testAResetFollowsWhatIsShownToItsNewPlaceOrClampsToTheLast() {
        var viewing = Viewing(threadID: "t", count: 10, index: 5, known: [4: viewed("a"), 5: viewed("b")])
        viewing.take([3: viewed("b"), 4: viewed("c")], count: 9, reset: true)
        XCTAssertEqual(viewing.index, 3)
        XCTAssertEqual(viewing.known.keys.sorted(), [3, 4])
        XCTAssertEqual(viewing.item, viewed("b"))

        viewing.take([0: viewed("z")], count: 2, reset: true)
        XCTAssertEqual(viewing.index, 1)
        XCTAssertNil(viewing.item, "what was shown is gone, and the last isn't known yet")
        XCTAssertEqual(viewing.count, 2)
    }
}
