import XCTest

@testable import MotileKit

final class PullRequestTextTests: XCTestCase {
    /// All of the text is smaller than a reply's by as much, beside a table and a chip too.
    func testEveryFontIsMadeSmallerOnce() throws {
        let parts: [(String, JSON)] = [
            ("Words\n", ["kind": "body"]),
            ("cell\n", ["kind": "cell", "table": 0, "row": 0, "column": 0, "header": true]),
            ("•\tItem bold code more\n", ["kind": "list_item", "depth": 1, "marker": true]),
            ("10.\tItem\n", ["kind": "list_item", "depth": 1, "marker": true]),
            ("cell\n", ["kind": "cell", "table": 1, "row": 0, "column": 0]),
            ("The \u{A0}thread there\n", ["kind": "list_item", "depth": 1]),
            ("•\tItem\n", ["kind": "list_item", "depth": 1, "marker": true]),
            ("Quoted\n", ["kind": "quote", "depth": 1]),
            ("Title\n", ["kind": "heading", "level": 2]),
            ("Words", ["kind": "body"]),
        ]
        var text = "", paras: [JSON] = []
        for (words, para) in parts {
            paras.append(para.merging(["start": text.utf16.count, "len": words.utf16.count]) { $1 })
            text += words
        }
        let runs = [("bold", 1), ("code", 4)].map { word, style -> [NSNumber] in
            let range = (text as NSString).range(of: word)
            return [NSNumber(value: range.location), NSNumber(value: range.length), NSNumber(value: style)]
        }
        let chip = (text as NSString).range(of: "\u{A0}thread")
        let json: JSON = [
            "text": text, "paras": paras, "runs": runs,
            "chips": [["start": chip.location, "len": chip.length, "label": "thread", "name": "t", "thread": ["url": "motile://thread/s/t", "written": "t"]]],
        ]
        guard case .prose(let small)? = PullRequestText.blocks([json]).first else { return XCTFail("no prose") }
        let reply = Typesetter.prose(json)
        XCTAssertEqual(small.string, reply.string)
        for index in 0..<reply.length {
            let sizes = [small, reply].compactMap { ($0.attribute(.font, at: index, effectiveRange: nil) as? PlatformFont)?.pointSize }
            XCTAssertEqual(sizes[0], sizes[1] * PullRequestText.size / Theme.proseSize, accuracy: 0.01, "\(index) of \(small.string)")
        }
    }
}
