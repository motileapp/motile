import XCTest

@testable import MotileKit

/// The text of a list's item stands clear of its marker, every line of it under the first, and a
/// quote's clear of its bars.
final class ListItemTests: XCTestCase {
    private let markers = ["•", "☐", "☑", "1.", "9.", "10.", "11.", "99.", "100.", "999.", "1000.", "10000.", "123456789."]
    private let looks: [(name: String, set: (JSON) -> NSAttributedString?)] = [
        ("reply", { Typesetter.prose($0) }),
        ("bubble", { Typesetter.prose($0, look: .bubble) }),
        ("thought", { Typesetter.prose($0, look: .thought) }),
        ("pull request", { json in
            guard case .prose(let text)? = PullRequestText.blocks([json]).first else { return nil }
            return text
        }),
    ]

    func testEveryLineOfAnItemStartsUnderTheFirst() throws {
        let words = Array(repeating: "words", count: 60).joined(separator: " ")
        var moved = 0
        for look in looks {
            for (depth, quote) in [(1, 0), (2, 0), (1, 1), (3, 2)] {
                for marker in markers {
                    let name = "\(marker) in a \(look.name), \(depth) deep, \(quote) quotes"
                    let lines = try lines(of: item(marker, words, depth: depth, quote: quote), look.set, width: 400)
                    let first = try XCTUnwrap(lines.first)
                    let text = first[marker.utf16.count + 1]
                    let indent = CGFloat(quote * 14 + depth * 22)
                    XCTAssertEqual(first[0], indent - 18, accuracy: 0.01, name)
                    XCTAssertGreaterThanOrEqual(text, first[marker.utf16.count], name)
                    // "4" is the widest digit, which every digit counts as.
                    let widest = item(String(marker.map { $0.isNumber ? "4" : $0 }), "words", depth: depth, quote: quote)
                    let end = try self.lines(of: widest, look.set, width: 400)[0][marker.utf16.count]
                    if end < indent { XCTAssertEqual(text, indent, accuracy: 0.01, name) } else { moved += 1 }
                    XCTAssertGreaterThan(lines.count, 1, name)
                    for line in lines.dropFirst() { XCTAssertEqual(line[0], text, accuracy: 0.01, name) }
                }
            }
        }
        XCTAssertGreaterThan(moved, 0)
    }

    /// The texts of "10." and "11." start under each other, though "11." is narrower.
    func testNumbersAsLongHaveTheirTextsInLine() throws {
        for look in looks {
            for (depth, quote) in [(1, 0), (2, 0), (1, 1), (3, 2)] {
                for numbers in [Array(10...99), Array(100...199), [1000, 1111, 4444], [10000, 11111, 44444], [100_000, 111_111, 444_444]] {
                    let starts = try numbers.map { number in
                        let marker = "\(number)."
                        return try lines(of: item(marker, "words", depth: depth, quote: quote), look.set, width: 400)[0][marker.utf16.count + 1]
                    }
                    XCTAssertEqual(Set(starts.map { ($0 * 100).rounded() }).count, 1, "\(numbers[0]) on in a \(look.name), \(depth) deep, \(quote) quotes")
                }
            }
        }
    }

    /// A quote's text stands past its bars whichever way it reads, laid out as without them.
    func testARightToLeftQuoteStandsClearOfItsBars() throws {
        let long = Array(repeating: "שלום עולם Docker, זה", count: 12).joined(separator: " ")
        for look in looks {
            for depth in 1...3 {
                for text in ["שלום", long, "مرحبا بالعالم (server) هذا كتاب", "שלום\u{2028}server, 2026.\u{2028}עולם", "The server.\u{2028}שלום עולם", "words"] {
                    let name = "\(text.prefix(20)) in a \(look.name), \(depth) deep"
                    let indent = CGFloat(depth * 14)
                    let laid = try lines(of: quote(text, depth: depth), look.set, width: 300)
                    let alone = try lines(of: paragraph(text), look.set, width: 300 - indent)
                    XCTAssertEqual(laid.map(\.count), alone.map(\.count), name)
                    for (line, plain) in zip(laid, alone) {
                        for (place, expected) in zip(line, plain) { XCTAssertEqual(place, indent + expected, accuracy: 0.01, name) }
                    }
                    XCTAssertEqual(try height(of: quote(text, depth: depth), look.set, width: 300), try height(of: paragraph(text), look.set, width: 300 - indent), name)
                }
            }
        }
    }

    /// The marker stands where any item's does, and the text after it as it does without one.
    func testARightToLeftItemReadsAsAParagraphAfterItsMarker() throws {
        let texts = [
            "שלום", "שלום Docker עולם, 2026.", "مرحبا بالعالم (server) هذا كتاب",
            Array(repeating: "שלום עולם Docker, זה", count: 12).joined(separator: " "),
            Array(repeating: "مرحبا بالعالم the server", count: 12).joined(separator: " "),
            "שלום\u{2028}server, 2026.\u{2028}עולם", "The server.\u{2028}שלום עולם",
            chip + "עולם", "שלום Docker " + chip + "עולם",
        ]
        for look in looks {
            for (depth, quote) in [(1, 0), (2, 1)] {
                for marker in ["•", "☐", "7.", "100.", nil] {
                    for text in texts {
                        let name = "\(marker ?? "no marker"), \(text.prefix(20)) in a \(look.name), \(depth) deep"
                        let lead = marker.map { $0.utf16.count + 1 } ?? 0
                        let latin = try lines(of: item(marker, "words", depth: depth, quote: quote), look.set, width: 300)[0]
                        let laid = try lines(of: item(marker, text, depth: depth, quote: quote), look.set, width: 300)
                        let alone = try lines(of: paragraph(text), look.set, width: 300 - latin[lead])
                        XCTAssertEqual(laid.count, alone.count, name)
                        if marker == nil { XCTAssertEqual(try height(of: item(marker, text, depth: depth, quote: quote), look.set, width: 300), try height(of: paragraph(text), look.set, width: 300 - latin[lead]), name) }
                        if lead > 0, !text.hasPrefix("The") {
                            let drawn = try XCTUnwrap(drawnMarker(of: item(marker, text, depth: depth, quote: quote), look.set, width: 300), name)
                            XCTAssertEqual(drawn.text, marker, name)
                            XCTAssertEqual(drawn.x, latin[0], accuracy: 0.01, name)
                        }
                        for (index, (line, plain)) in zip(laid, alone).enumerated() {
                            let places = line.dropFirst(index == 0 ? lead : 0)
                            XCTAssertEqual(places.count, plain.count, name)
                            for (place, expected) in zip(places, plain) { XCTAssertEqual(place, latin[lead] + expected, accuracy: 0.01, name) }
                        }
                    }
                }
            }
        }
    }

    /// Items stand as far apart whichever way they read.
    func testARightToLeftItemKeepsItsGaps() throws {
        for look in looks {
            for marker in ["•", "7.", "100."] {
                let heights = try [["words", "words", "words"], ["words", "שלום", "words"], ["שלום", "שלום", "שלום"]].map { texts in
                    try height(of: list(texts.map { marker + "\t" + $0 }), look.set, width: 300)
                }
                XCTAssertEqual(heights, Array(repeating: heights[0], count: 3), "\(marker) in a \(look.name)")
            }
        }
    }

    /// Another app gets the item as a paragraph that hangs on its marker, whichever way it reads.
    func testARightToLeftItemIsCopiedAsAnyOther() throws {
        let json = list(["•\tשלום\u{2028}server\u{2028}עולם", "•\tשלום", "•\twords\u{2028}more"])
        let copied = try XCTUnwrap(Typesetter.unturned(Typesetter.prose(json)))
        XCTAssertEqual(copied.string, json.string("text"))
        copied.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: copied.length)) { value, range, _ in
            let style = value as? NSParagraphStyle
            XCTAssertEqual([style?.firstLineHeadIndent, style?.headIndent, style?.tailIndent], [4, 22, 0], "\(range)")
        }
        XCTAssertNil(Typesetter.unturned(Typesetter.prose(list(["•\twords"]))))
    }

    func testARightToLeftQuoteIsCopiedAsAnyOther() throws {
        let text = "שלום\u{2028}server\u{2028}עולם"
        let copied = try XCTUnwrap(Typesetter.unturned(Typesetter.prose(quote(text, depth: 2))))
        XCTAssertEqual(copied.string, text)
        let style = copied.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
        XCTAssertEqual([style?.firstLineHeadIndent, style?.headIndent, style?.tailIndent], [28, 28, 0])
    }

    /// A chat's bubble is as wide as the item's lines, no wider.
    func testARightToLeftItemIsAsWideAsItsLines() throws {
        let text = Array(repeating: "שלום עולם זה ארוך", count: 9).joined(separator: " ")
        for marker in ["•", "100."] {
            let start = try lines(of: item(marker, "words"), looks[1].set, width: 300)[0][marker.utf16.count + 1]
            let widths = TextMeasure.widths(of: Typesetter.prose(item(marker, text), look: .bubble), wrappingAt: 300)
            let alone = TextMeasure.widths(of: Typesetter.prose(paragraph(text), look: .bubble), wrappingAt: 300 - start)
            XCTAssertEqual(widths.advance, alone.advance + start, accuracy: 1, marker)
        }
    }

    // MARK: Laying out

    /// The place of a thread's chip in a text, which `spans` makes one.
    private let chip = "\u{A0}כותרת "

    private func spans(_ text: String) -> [JSON] {
        let place = (text as NSString).range(of: chip)
        guard place.length > 0 else { return [] }
        return [["start": place.location, "len": place.length - 1, "label": "כותרת", "name": "t", "thread": ["url": "motile://thread/s/t", "written": "t"]]]
    }

    private func item(_ marker: String?, _ text: String, depth: Int = 1, quote: Int = 0) -> JSON {
        let whole = (marker.map { $0 + "\t" } ?? "") + text
        return ["text": whole, "chips": spans(whole), "paras": [["start": 0, "len": whole.utf16.count, "kind": "list_item", "depth": depth, "quotes": Array(repeating: 0, count: quote), "marker": marker != nil]]]
    }

    private func list(_ items: [String]) -> JSON {
        var start = 0
        let paras = items.map { item -> JSON in
            defer { start += item.utf16.count + 1 }
            return ["start": start, "len": item.utf16.count + 1, "kind": "list_item", "depth": 1, "marker": true]
        }
        return ["text": items.joined(separator: "\n") + "\n", "paras": paras]
    }

    private func quote(_ text: String, depth: Int) -> JSON {
        ["text": text, "paras": [["start": 0, "len": text.utf16.count, "kind": "quote", "depth": depth]]]
    }

    private func paragraph(_ text: String) -> JSON {
        ["text": text, "chips": spans(text), "paras": [["start": 0, "len": text.utf16.count, "kind": "body"]]]
    }

    private func height(of json: JSON, _ set: (JSON) -> NSAttributedString?, width: CGFloat) throws -> CGFloat {
        TextMeasure.height(of: try XCTUnwrap(set(json)), width: width)
    }

    private func drawnMarker(of json: JSON, _ set: (JSON) -> NSAttributedString?, width: CGFloat) throws -> (text: String, x: CGFloat)? {
        let system = TextSystem()
        system.update(to: try XCTUnwrap(set(json)))
        _ = system.height(forWidth: width)
        return (system.layout as? DecoratingLayoutManager)?.marker(at: 0).map { ($0.text.string, $0.start.x - system.container.lineFragmentPadding) }
    }

    /// Where each character of each line stands, from the text's left, in the order they are written,
    /// without the spaces and the break a line ends in.
    private func lines(of json: JSON, _ set: (JSON) -> NSAttributedString?, width: CGFloat) throws -> [[CGFloat]] {
        let system = TextSystem()
        system.update(to: try XCTUnwrap(set(json)))
        _ = system.height(forWidth: width)
        let layout = system.layout
        var lines: [[CGFloat]] = []
        layout.enumerateLineFragments(forGlyphRange: layout.glyphRange(for: system.container)) { rect, _, container, glyphs, _ in
            var range = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            let line = (system.storage.string as NSString).substring(with: range)
            let last = (line as NSString).rangeOfCharacter(from: CharacterSet.whitespacesAndNewlines.inverted, options: .backwards)
            range.length = last.length > 0 ? last.upperBound : 0
            lines.append((range.location..<NSMaxRange(range)).map { index in
                rect.minX + layout.location(forGlyphAt: layout.glyphIndexForCharacter(at: index)).x - container.lineFragmentPadding
            })
        }
        return lines
    }
}
