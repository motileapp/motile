import XCTest

@testable import MotileKit

/// Inline code's box stands clear of the words beside it on both sides, whichever way they read.
final class InlineCodeTests: XCTestCase {
    /// What lies between a box and the letter nearest to it on one side.
    private enum Between { case space, nothing, edge }

    func testTheBoxStandsAsFarFromTheWordsOnBothSides() throws {
        let texts: [(text: String, sides: [(left: Between, right: Between)])] = [
            ("The `code` here.", [(.space, .space)]), ("The (`code`), here", [(.nothing, .nothing)]),
            ("שלום `cargo test` עולם", [(.space, .space)]),
            ("שלום `קוד` עולם", [(.space, .space)]), ("שלום ב-`git`, עולם", [(.nothing, .nothing)]), ("שלום (`rm`) עולם", [(.nothing, .nothing)]),
            ("שלום `one` two עולם", [(.space, .space)]), ("שלום two `one` עולם", [(.space, .space)]), ("שלום two `one`, עולם", [(.space, .space)]),
            ("שלום `12` עולם", [(.space, .space)]), ("`12` שלום", [(.space, .edge)]), ("`קוד` שלום", [(.space, .edge)]), ("שלום `one`", [(.edge, .space)]),
            ("שלום `one` `two` עולם", [(.space, .space), (.space, .space)]), ("The שלום `code` עולם here", [(.space, .space)]),
            ("The server.\u{2028}שלום `code` עולם", [(.space, .space)]), ("שלום עולם\u{2028}`one` two שלום `three` here", [(.edge, .space), (.space, .space)]),
            ("The `קוד` here", [(.space, .space)]), ("The שלום `קוד` עולם here", [(.space, .space)]),
        ]
        for (text, sides) in texts {
            for prefix in ["", "•\t"] {
                let (system, codes) = laid(text, prefix: prefix, width: 600)
                for (code, expected) in zip(codes, sides) {
                    let boxes = system.layout.inlineCodeBoxes(code)
                    XCTAssertEqual(boxes.count, 1, text)
                    try check(boxes[0], code, in: system, left: expected.left, right: expected.right, prefix + text)
                }
            }
        }
    }

    /// Code that breaks keeps the room at the end that has a word beside it.
    func testCodeThatBreaksStandsClearOfTheWordsBesideIt() throws {
        let (system, codes) = laid("שלום `cargo test every one of them` עולם", prefix: "", width: 160 * Platform.scale)
        let boxes = system.layout.inlineCodeBoxes(codes[0])
        XCTAssertGreaterThan(boxes.count, 1)
        try check(boxes[0], codes[0], in: system, left: .edge, right: .space, "its first line")
        try check(boxes[boxes.count - 1], codes[0], in: system, left: .space, right: .edge, "its last line")
    }

    /// A link stands apart from the number after it, which is then at the code's left.
    func testLinkedCodeStandsClearOfTheWordsBesideIt() throws {
        let (system, codes) = laid("שלום `one` 2026", prefix: "", width: 600, linked: true)
        try check(system.layout.inlineCodeBoxes(codes[0])[0], codes[0], in: system, left: .space, right: .space, "linked")
    }

    /// Code at a line's end has nothing beside it, so the line is as wide as when no other follows.
    func testCodeAtTheEndOfALineKeepsNoRoom() {
        for text in ["The `one`", "The שלום `one`", "שלום `one`", "The שלום `קוד`"] {
            for prefix in ["", "•\t"] {
                let widths = ["", "\n"].map { laid(text + $0, prefix: prefix, width: 600).system.layout.lineFragmentUsedRect(forGlyphAt: 0, effectiveRange: nil).width }
                XCTAssertEqual(widths[0], widths[1], accuracy: 0.01, prefix + text)
            }
        }
    }

    private func check(_ box: CGRect, _ code: NSRange, in system: TextSystem, left: Between, right: Between, _ name: String) throws {
        let string = system.storage.string as NSString
        let space = (" " as NSString).size(withAttributes: [.font: Theme.proseFont]).width
        var gaps: (left: CGFloat?, right: CGFloat?)
        for index in 0..<string.length where !NSLocationInRange(index, code) && string.character(at: index) > 0x20 {
            let attributes = system.storage.attributes(at: index, effectiveRange: nil)
            let glyph = system.layout.glyphIndexForCharacter(at: index)
            let line = system.layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            guard line.minY <= box.midY, box.midY < line.maxY, attributes[.motileMarker] == nil else { continue }
            let font = try XCTUnwrap(attributes[.font])
            let start = line.minX + system.layout.location(forGlyphAt: glyph).x
            let end = start + (string.substring(with: NSRange(location: index, length: 1)) as NSString).size(withAttributes: [.font: font]).width
            // Code beside it has a box of its own.
            let reach = attributes[.backgroundColor] == nil ? 0 : RowTextView.overhang
            if start < box.midX { gaps.left = min(gaps.left ?? .infinity, box.minX - end - reach) } else { gaps.right = min(gaps.right ?? .infinity, start - reach - box.maxX) }
        }
        for (side, gap, between) in [("left", gaps.left, left), ("right", gaps.right, right)] where between != .edge {
            XCTAssertEqual(try XCTUnwrap(gap, name), between == .space ? space : 0, accuracy: 0.6, "at the \(side) in \(name)")
        }
    }

    /// The text laid out, the code in backticks.
    private func laid(_ marked: String, prefix: String, width: CGFloat, linked: Bool = false) -> (system: TextSystem, codes: [NSRange]) {
        var text = prefix, codes: [NSRange] = []
        for (index, part) in marked.components(separatedBy: "`").enumerated() {
            if index % 2 == 1 { codes.append(NSRange(location: text.utf16.count, length: part.utf16.count)) }
            text += part
        }
        let json: JSON = [
            "text": text, "runs": codes.map { [NSNumber(value: $0.location), NSNumber(value: $0.length), 4] },
            "paras": [["start": 0, "len": text.utf16.count, "kind": prefix.isEmpty ? "body" : "list_item", "depth": 1, "marker": !prefix.isEmpty]],
            "links": linked ? codes.map { ["start": $0.location, "len": $0.length, "url": "https://motile.app"] } : [],
        ]
        let system = TextSystem()
        system.update(to: Typesetter.prose(json))
        _ = system.height(forWidth: width)
        return (system, codes)
    }
}
