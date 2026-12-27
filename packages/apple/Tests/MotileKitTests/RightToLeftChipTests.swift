import XCTest

@testable import MotileKit

/// A chip among letters that read from right to left is laid out as one in a line that reads from left to right.
final class RightToLeftChipTests: XCTestCase {
    private let titles = ["Right to left", "שלום עולם", "Fix שלום now", "שלום Rust", "مرحبا بالعالم", "ניסוי (server)", "2026"]
    private let lines = [
        ("", ""), ("", " שלום"), ("שלום ", ""), ("שלום ", " עולם"), ("שלום ", ", עולם"), ("Docker ", " שלום"), ("שלום Docker ", " עולם"),
        ("the ", " server"), ("the ", " עולם"), ("مرحبا ", " بالعالم"), ("שורה\u{2028}", " עולם"),
    ]

    func testAChipHasTheRoomItHasInALeftToRightLine() throws {
        for title in titles {
            for (before, after) in lines {
                let name = "\(before)[\(title)]\(after)"
                let (system, chips) = typeset([before, after], titles: [title], width: 2000)
                let chip = try XCTUnwrap(chips.first)
                let layout = try XCTUnwrap(system.layout as? DecoratingLayoutManager)
                XCTAssertEqual(layout.chipPieces(of: chip).count, 1, name)
                let box = try XCTUnwrap(system.chipBox(of: chip, at: chip.location))
                let ink = try XCTUnwrap(titleSpan(of: chip, in: system))
                XCTAssertEqual(ink.lowerBound - box.minX, SkillChip.lead(in: SkillChip.height(beside: Typesetter.messageFont)), accuracy: 0.6, name)
                XCTAssertEqual(box.maxX - ink.upperBound, SkillChip.padding, accuracy: 0.6, name)
            }
        }
    }

    func testChipsBesideEachOtherStayApart() throws {
        for first in titles {
            for second in titles {
                for (before, after) in lines {
                    let name = "\(before)[\(first)] [\(second)]\(after)"
                    let (system, chips) = typeset([before, " ", after], titles: [first, second], width: 2000)
                    let boxes = try chips.map { try XCTUnwrap(system.chipBox(of: $0, at: $0.location), name) }
                    XCTAssertFalse(boxes[0].intersects(boxes[1]), name)
                    for (chip, box) in zip(chips, boxes) {
                        let ink = try XCTUnwrap(titleSpan(of: chip, in: system))
                        XCTAssertGreaterThan(ink.lowerBound, box.minX + SkillChip.iconInset + SkillChip.iconSide(in: box.height), name)
                        XCTAssertLessThan(ink.upperBound, box.maxX, name)
                    }
                }
            }
        }
    }

    /// A Hebrew line reads on from an English word to a chip with a Hebrew title at the word's left.
    func testAChipStaysOnItsSideOfTheWordBeforeIt() throws {
        let (system, chips) = typeset(["שלום Docker ", " עולם"], titles: ["כותרת"], width: 2000)
        let box = try XCTUnwrap(system.chipBox(of: chips[0], at: chips[0].location))
        let word = try XCTUnwrap(titleSpan(of: (system.storage.string as NSString).range(of: "Docker"), in: system))
        XCTAssertLessThan(box.maxX, word.lowerBound)
    }

    func testAChipCutOverTwoLinesKeepsItsTitleInItsBoxes() throws {
        for title in ["a long title that a narrow message breaks", "כותרת ארוכה מאוד שהודעה צרה שוברת לשתי שורות"] {
            for before in ["", "שלום ", "the "] {
                let (system, chips) = typeset([before, " עולם"], titles: [title], width: 170)
                let pieces = try XCTUnwrap(system.layout as? DecoratingLayoutManager).chipPieces(of: chips[0])
                XCTAssertGreaterThan(pieces.count, 1)
                XCTAssertEqual(Set(pieces.map(\.box.minY)).count, pieces.count)
                for piece in pieces {
                    let ink = try XCTUnwrap(titleSpan(of: piece.characters, in: system))
                    XCTAssertGreaterThanOrEqual(ink.lowerBound - piece.box.minX, SkillChip.padding - SkillChip.margin - 0.6, before + title)
                    XCTAssertGreaterThanOrEqual(piece.box.maxX - ink.upperBound, SkillChip.padding - SkillChip.margin - 0.6, before + title)
                }
            }
        }
    }

    #if os(macOS)
    func testAClickAnywhereOnAChipOpensIt() throws {
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 400, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let page = try XCTUnwrap(window.contentView)
        page.isHidden = true
        for title in titles {
            let view = RowTextView.make()
            view.content = Typesetter.message([
                "text": "שלום $x עולם", "skills": [["start": 5, "len": 2, "label": title, "thread": ["url": "motile://thread/server/thread", "written": "$x"]]],
            ])
            view.place(CGRect(x: 0, y: 0, width: 400, height: view.height(forWidth: 400)))
            page.addSubview(view)
            var opened = 0
            view.onThreadLink = { _ in opened += 1 }
            let box = try XCTUnwrap(view.chipBox(of: NSRange(location: 5, length: title.utf16.count + 1), at: 5))
            for x in stride(from: box.minX + 1, to: box.maxX, by: 3) {
                opened = 0
                try click(CGPoint(x: x, y: box.midY), in: view)
                XCTAssertEqual(opened, 1, "\(title), \(x - box.minX) in")
            }
            for x in [box.minX - 8, box.maxX + 8] {
                opened = 0
                try click(CGPoint(x: x, y: box.midY), in: view)
                XCTAssertEqual(opened, 0, "beside \(title)")
            }
            view.removeFromSuperview()
        }
    }

    private func click(_ point: CGPoint, in view: NSView) throws {
        let window = try XCTUnwrap(view.window)
        func event(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            ))
        }
        NSApplication.shared.postEvent(try event(.leftMouseUp), atStart: true)
        view.mouseDown(with: try event(.leftMouseDown))
    }
    #endif

    // MARK: Laying out

    /// `words` with a chip between each two.
    private func typeset(_ words: [String], titles: [String], width: CGFloat) -> (system: TextSystem, chips: [NSRange]) {
        let text = NSMutableAttributedString(attributedString: Typesetter.chat(words[0], color: Theme.foreground))
        var spans: [SkillSpan] = []
        for (index, title) in titles.enumerated() {
            let name = "chip\(index)"
            spans.append(SkillSpan(json: ["start": text.length, "len": name.utf16.count + 1, "label": title, "name": name]))
            text.append(Typesetter.chat("$" + name + words[index + 1], color: Theme.foreground))
        }
        SkillChip.set(spans, in: text)
        let system = TextSystem()
        system.update(to: text)
        _ = system.height(forWidth: width)
        var chips: [NSRange] = []
        text.enumerateAttribute(.motileSkill, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if value != nil { chips.append(range) }
        }
        return (system, chips)
    }

    /// Where the letters among those characters start and end, without the room a chip starts with.
    private func titleSpan(of characters: NSRange, in system: TextSystem) -> ClosedRange<CGFloat>? {
        let string = system.storage.string as NSString
        var ends: [CGFloat] = []
        for index in characters.location..<NSMaxRange(characters) where ![0x20, 0xA0].contains(string.character(at: index)) {
            let glyph = system.layout.glyphIndexForCharacter(at: index)
            guard !system.layout.propertyForGlyph(at: glyph).contains(.null),
                let font = system.storage.attribute(.font, at: index, effectiveRange: nil) as? PlatformFont
            else { continue }
            var shape = system.layout.cgGlyph(at: glyph)
            var advance = CGSize.zero
            CTFontGetAdvancesForGlyphs(font as CTFont, .horizontal, &shape, &advance, 1)
            let x = system.layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minX + system.layout.location(forGlyphAt: glyph).x
            ends += [x, x + advance.width]
        }
        guard let start = ends.min(), let end = ends.max() else { return nil }
        return start...end
    }
}
