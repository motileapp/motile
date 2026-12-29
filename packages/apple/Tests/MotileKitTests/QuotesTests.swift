import XCTest

@testable import MotileKit

/// The chips of the messages a reply points at.
final class QuotesTests: XCTestCase {
    private let first = "[keep the clamp](motile://quote/s1/t1/msg_1%231)"
    private let second = #"[drop \[it\]](motile://quote/s1/t1/msg_1%231)"#

    private func chip(_ written: String, label: String, at start: Int) -> JSON {
        let quote: JSON = ["kind": "quote", "server_id": "s1", "thread_id": "t1", "item_id": "msg_1#1", "written": written]
        return ["start": start, "len": label.count + 1, "name": "msg_1#1", "label": label, "quote": quote]
    }

    func testTwoQuotesOfOneMessageOpenTheirOwnWords() throws {
        for written in [first, second] {
            let quote = try XCTUnwrap(QuoteLink(written: written))
            let opened = try XCTUnwrap(quote.url.flatMap(QuoteLink.init(url:)))
            XCTAssertEqual(opened, quote)
            XCTAssertEqual(opened.itemID, "msg_1#1")
        }
        XCTAssertNil(URL(string: "motile://thread/s1/t1").flatMap(QuoteLink.init(url:)))
    }

    func testAReplyIsCopiedWithItsQuotesAsItWritesThem() {
        let text = "See \u{00A0}keep\nName\n\u{00A0}drop"
        let paras: [JSON] = [
            ["start": 0, "len": 10, "kind": "body"],
            ["start": 10, "len": 5, "kind": "cell", "table": 0, "row": 0, "column": 0, "header": true],
            ["start": 15, "len": 5, "kind": "cell", "table": 0, "row": 1, "column": 0],
        ]
        let prose = Typesetter.prose(["text": text, "paras": paras, "chips": [chip(first, label: "keep", at: 4), chip(second, label: "drop", at: 15)]])
        XCTAssertEqual(Typesetter.words(of: prose.skillsWritten), "See \(first)\nName\n\(second)")
    }
}
