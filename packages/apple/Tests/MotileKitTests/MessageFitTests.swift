import CoreText
import XCTest

@testable import MotileKit

/// A message the user sent, laid out by how measuring its row said it fits its bubble, and cut
/// without laying out what it hides: everything is where laying out all of it puts it.
final class MessageFitTests: XCTestCase {
    private var column: CGFloat = 0

    override func setUp() { column = TranscriptColumn.width }
    override func tearDown() { TranscriptColumn.width = column }

    func testAKeptFitPlacesAMessageAsLayingAllOfItOutDoes() throws {
        var random = Seeded(state: 7)
        for (name, text) in Self.texts(&random) {
            for chat in [false, true] {
                let width = CGFloat(Int.random(in: 300...760, using: &random))
                let extra = Self.extras.randomElement(using: &random) ?? [:]
                let kept = try shown(text, width: width, chat: chat, extra: extra)
                XCTAssertNotNil(kept.row.message, name)
                let whole = try shown(text, width: width, chat: chat, extra: extra, keeps: false)
                XCTAssertEqual(kept.height, whole.height, "\(name) \(width) chat \(chat)")
                XCTAssertEqual(Self.frames(kept.view), Self.frames(whole.view), "\(name) \(width) chat \(chat)")
                // UIKit makes the empty line a text ends in shorter than its measuring does.
                if !chat, !text.hasSuffix("\n") { XCTAssertEqual(kept.row.measured?.height, kept.height, "\(name) \(width)") }
                try assertLinesStandAsInAll(of: kept.view, "\(name) \(width) chat \(chat)")
            }
        }
    }

    #if os(macOS)
    func testACutMessageLaysOutOnlyWhatShows() throws {
        let text = String(repeating: "A line of a log.\nIt goes on and on. ", count: 2000)
        let view = try shown(text, width: 600, chat: false).view
        XCTAssertLessThan(try XCTUnwrap(Self.text(in: view).layoutManager).firstUnlaidCharacterIndex(), 2000)
    }
    #endif

    /// Short lines in a chat, where the bubble is no wider than its button and its time need.
    func testACutMessagesTimeStandsClearOfItsButton() throws {
        for open in [false, true] {
            let parts = try cutMessage("No", width: 400, open: open)
            XCTAssertGreaterThanOrEqual(parts.time - parts.button.maxX, BubbleStamp.gap, "open \(open)")
            XCTAssertLessThan(parts.stamp.minY, parts.button.maxY, "open \(open)")
        }
    }

    func testACutMessagesTimeStandsUnderItsButtonWhereTheWidestBubbleHasNoRoomBesideIt() throws {
        for open in [false, true] {
            let parts = try cutMessage("No", width: Platform.scale * 170, open: open)
            XCTAssertGreaterThanOrEqual(parts.stamp.minY, parts.button.maxY, "open \(open)")
            XCTAssertLessThanOrEqual(parts.stamp.maxY, parts.bubble.maxY, "open \(open)")
        }
    }

    /// A bubble only widens for its time where they would overlap: not for the usual gap between them.
    func testACutMessageWhoseTimeIsClearOfItsButtonKeepsItsWidth() throws {
        for open in [false, true] {
            let widened = try cutMessage("No", width: 400, open: open).bubble.width
            var tight = 0
            for letters in 10...50 {
                let line = String(repeating: "i", count: letters)
                let alone = try cutMessage(line, width: 400, open: open, chat: false)
                let timed = try cutMessage(line, width: 400, open: open)
                let clear = alone.time - alone.button.maxX >= 0
                XCTAssertEqual(timed.bubble.width, clear ? alone.bubble.width : widened, "\(letters) letters, open \(open)")
                if clear, alone.bubble.width < widened { tight += 1 }
            }
            XCTAssertGreaterThan(tight, 0, "none with less than the usual gap, open \(open)")
        }
    }

    /// The last line of a cut message is hidden, or stands over the button's line once it is open, so the time
    /// needs no room beside it.
    func testACutMessagesLongLastLineDoesNotWidenItsBubble() throws {
        let last = "This is the longest of its lines."
        for open in [false, true] {
            let alone = try cutMessage("A line", last: last, width: 600, open: open, chat: false)
            let timed = try cutMessage("A line", last: last, width: 600, open: open)
            XCTAssertGreaterThanOrEqual(alone.time, alone.button.maxX, "open \(open)")
            XCTAssertEqual(timed.bubble.width, alone.bubble.width, "open \(open)")
            XCTAssertLessThan(timed.stamp.minY, timed.button.maxY, "open \(open)")
        }
    }

    /// Where the parts of a message of `line`s and a `last` one are in its row: its bubble, what its button shows,
    /// the time, and where the time's ink starts, or would.
    private func cutMessage(_ line: String, last: String = "No", width: CGFloat, open: Bool, chat: Bool = true) throws -> (bubble: CGRect, button: CGRect, stamp: CGRect, time: CGFloat) {
        let (view, _, transcript, _) = try shown(String(repeating: line + "\n", count: 12) + last, width: width, chat: chat)
        if open { transcript.rowToggledExpansion(id: "a") }
        _ = view.place(width: width)
        let bubble = try XCTUnwrap(view.subviews.first { $0 is SurfaceView })
        let button = try XCTUnwrap(bubble.subviews.lazy.compactMap { $0 as? ExpandButton }.first)
        button.layoutNow()
        let light = try XCTUnwrap(button.subviews.first)
        let chevron = try XCTUnwrap(light.subviews.first { $0 is SymbolView })
        let (lit, arrow) = (view.convert(light.bounds, from: light), view.convert(chevron.bounds, from: chevron))
        let shows = CGRect(x: lit.minX, y: lit.minY, width: arrow.maxX - lit.minX, height: lit.height)
        let stamp = Self.stamp(in: view).map { view.convert($0.bounds, from: $0) } ?? .null
        let time = try bubble.frame.maxX - BubbleFit.padding - XCTUnwrap(BubbleStamp(1_760_000_000)).width
        return (bubble.frame, shows, stamp, time)
    }

    /// A view goes from one row to another, and its row to another width.
    func testAFitIsOnlyUsedForItsOwnTextAndWidth() throws {
        var random = Seeded(state: 11)
        let texts = Self.texts(&random)
        let reused = UserRowView()
        for (name, text) in texts {
            let edited = String(text.dropLast(text.count / 3)) + " edited"
            for words in [text, edited] {
                let row = try made(words, width: 700, chat: false, extra: [:])
                reused.configure(row)
                for width: CGFloat in [700, 431, 700] {
                    let height = reused.place(width: width)
                    let fresh = try shown(words, width: width, chat: false, keeps: false)
                    XCTAssertEqual(height, fresh.height, "\(name) \(width)")
                    XCTAssertEqual(Self.frames(reused), Self.frames(fresh.view), "\(name) \(width)")
                }
            }
        }
    }

    func testAMessageOpensAndClosesAsLayingAllOfItOutDoes() throws {
        let text = String(repeating: "Opened and closed again, with all of its lines. ", count: 60)
        let (view, _, transcript, closed) = try shown(text, width: 600, chat: false)
        let frames = Self.frames(view)
        transcript.rowToggledExpansion(id: "a")
        let whole = try shown(text, width: 600, chat: false, keeps: false)
        whole.transcript.rowToggledExpansion(id: "a")
        XCTAssertEqual(view.place(width: 600), whole.view.place(width: 600))
        XCTAssertEqual(Self.frames(view), Self.frames(whole.view))
        XCTAssertGreaterThan(view.place(width: 600), closed)
        transcript.rowToggledExpansion(id: "a")
        XCTAssertEqual(view.place(width: 600), closed)
        XCTAssertEqual(Self.frames(view), frames)
    }

    func testAMatchIsHiddenOnlyPastTheCut() throws {
        let text = (0..<60).map { "line \($0)" }.joined(separator: "\n")
        let view = try shown(text, width: 600, chat: false).view
        for (line, hidden) in [(0, false), (8, false), (9, true), (59, true)] {
            let range = (text as NSString).range(of: "line \(line)")
            view.mark(FoundMarks(ranges: [range], current: 0))
            XCTAssertEqual(view.hides(range), hidden, "line \(line)")
        }
    }

    /// Letters that read from right to left stand on a line in another order than they are written in.
    func testRightToLeftLinesLieInTheirBubble() throws {
        var random = Seeded(state: 5)
        let (hebrew, english) = (["שלום", "עולם", "זה", "ארוך"], ["the", "server", "restarts", "when", "2026"])
        let pools = [hebrew, ["مرحبا", "بالعالم", "كتاب", "هذا"], hebrew + english, ["שלום", "שורה\n", "server", "مرحبا\n"], hebrew + ["🙂"], english + ["the server restarts שלום"]]
        for (index, pool) in pools.enumerated() {
            for count in [2, 9, 60] {
                let words = (0..<count).map { _ in pool.randomElement(using: &random) ?? "" }
                let text = words.joined(separator: " ").trimmingCharacters(in: .newlines)
                for width: CGFloat in [300, 361, 640] {
                    let name = "pool \(index), \(count) words, \(width) wide"
                    let sent = try shown(text, width: width, chat: true).view
                    let bubble = try XCTUnwrap(sent.subviews.first { $0 is SurfaceView }).frame
                    try assertInk(of: sent, liesIn: bubble.insetBy(dx: BubbleFit.padding, dy: 0), widest: BubbleFit.widest(width) - 2 * BubbleFit.padding, least: text.contains("\n") ? UserRowView.moreWidth : 0, "sent, \(name)")
                    for kind in ["text", "list_item"] {
                        let part = try reply(text, kind: kind, width: width)
                        let chrome = try XCTUnwrap(part.subviews.lazy.compactMap { $0 as? BubbleChrome }.first)
                        let inside = part.convert(chrome.outline.bounds, from: chrome.outline).insetBy(dx: ChatBubble.padding, dy: 0)
                        try assertInk(of: part, liesIn: inside, widest: ChatBubble.widest(width), "\(kind), \(name)")
                    }
                }
            }
        }
    }

    // MARK: Laying out

    private func reply(_ text: String, kind: String, width: CGFloat) throws -> ProseRowView {
        TranscriptColumn.width = width
        let paras: [JSON] = [["start": 0, "len": text.utf16.count, "kind": kind, "depth": 1]]
        let json: JSON = ["id": "a", "item": "a", "kind": "prose", "text": text, "paras": paras, "bubble": ["first": true, "last": true, "at": 1_760_000_000.0] as JSON]
        let row = try XCTUnwrap(RowModel(json: json, chat: true))
        let view = ProseRowView()
        view.configure(row)
        XCTAssertEqual(view.place(width: width), row.measured?.height)
        return view
    }

    /// No line's ink leaves the bubble or runs under its time, the bubble is no wider than they
    /// need, and the text wraps in it as it does in the widest one.
    private func assertInk(of view: RowView, liesIn inside: CGRect, widest: CGFloat, least: CGFloat = 0, _ name: String) throws {
        let text = try Self.text(in: view)
        let lines = text.lineInks()
        let start = view.convert(CGPoint(x: RowTextView.overhang, y: 0), from: text).x
        let left = try XCTUnwrap(lines.map(\.lowerBound).min()), right = try XCTUnwrap(lines.map(\.upperBound).max()), last = try XCTUnwrap(lines.last)
        XCTAssertLessThanOrEqual(start + right, inside.maxX + 1, name)
        XCTAssertGreaterThanOrEqual(start + left, inside.minX - 1, name)

        let stamp = try XCTUnwrap(Self.stamp(in: view))
        let time = view.convert(stamp.bounds, from: stamp)
        let cut = (text.superview?.frame.height ?? 0) < text.frame.height && view is UserRowView
        let beside = !cut && time.minY < view.convert(text.bounds, from: text).maxY - ChatText.lineHeight / 2
        if beside { XCTAssertLessThan(start + last.upperBound, time.minX, name) }

        let needs = max(right + max(0, left), time.width, beside ? last.upperBound + BubbleStamp.gap + time.width : 0, least) + 6
        XCTAssertLessThanOrEqual(inside.width, needs, name)

        let whole = RowTextView.make()
        whole.content = NSAttributedString(attributedString: text.content)
        XCTAssertEqual(text.frame.height, whole.height(forWidth: widest), name)
    }

    private static func stamp(in view: PlatformView) -> TextLabel? {
        view.subviews.lazy.compactMap { child in
            guard !child.isHidden else { return nil }
            guard let label = child as? TextLabel else { return stamp(in: child) }
            return label.string == BubbleStamp(1_760_000_000)?.words ? label : nil
        }.first
    }

    private func made(_ text: String, width: CGFloat, chat: Bool, extra: JSON) throws -> RowModel {
        TranscriptColumn.width = width
        let json: JSON = ["id": "a", "item": "a", "kind": "user", "text": text, "at": 1_760_000_000.0, "collapsible": text.count > 600 || text.contains("\n")]
        return try XCTUnwrap(RowModel(json: json.merging(extra) { $1 }, chat: chat))
    }

    private func shown(
        _ text: String, width: CGFloat, chat: Bool, extra: JSON = [:], keeps: Bool = true
    ) throws -> (view: UserRowView, row: RowModel, transcript: TranscriptView, height: CGFloat) {
        let row = try made(text, width: width, chat: chat, extra: extra)
        if !keeps { row.message = nil }
        let transcript = TranscriptView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        transcript.chat = chat
        let view = UserRowView()
        view.owner = transcript
        view.configure(row)
        let height = view.place(width: width)
        return (view, row, transcript, height)
    }

    /// The text is as tall as all of it, cut where its tenth line starts, and any part of it asked
    /// for, shown or hidden, is where a view that laid all of it out has it.
    private func assertLinesStandAsInAll(of view: UserRowView, _ name: String) throws {
        let text = try Self.text(in: view)
        let whole = RowTextView.make()
        whole.content = NSAttributedString(attributedString: text.content)
        let height = whole.height(forWidth: text.frame.width - 2 * RowTextView.overhang)
        XCTAssertEqual(text.frame.height, height, name)
        let clip = try XCTUnwrap(text.superview)
        if clip.frame.height < height {
            let tenth = try XCTUnwrap(whole.lineTops(11).dropFirst(9).first)
            XCTAssertEqual(clip.frame.height, tenth, name)
        }
        let length = text.content.length
        for location in stride(from: length - 1, through: 0, by: -max(1, length / 7)) {
            let range = NSRange(location: location, length: 1)
            XCTAssertEqual(text.rect(of: range), whole.rect(of: range), "\(name) at \(location) of \(length)")
        }
        XCTAssertEqual(text.firstCharacter(below: height / 2), whole.firstCharacter(below: height / 2), name)
    }

    private static func text(in view: PlatformView) throws -> RowTextView {
        try XCTUnwrap(firstText(in: view))
    }

    private static func firstText(in view: PlatformView) -> RowTextView? {
        view.subviews.lazy.compactMap { $0 as? RowTextView ?? firstText(in: $0) }.first
    }

    private static func frames(_ view: PlatformView) -> [String] {
        view.subviews.flatMap { child in
            let frame = child.isHidden ? "hidden" : "\(child.frame)"
            return ["\(type(of: child)) \(frame)"] + (child is RowTextView ? [] : frames(child))
        }
    }

    // MARK: Texts

    private static let extras: [JSON] = [
        [:],
        ["attachments": [["name": "shot.png", "media": "a.png"], ["name": "log.txt", "media": "b", "file": true, "size": 2048]]],
        ["links": [["start": 0, "len": 5, "url": "https://motile.app"]]],
        ["work_below": true],
    ]

    private static func texts(_ random: inout Seeded) -> [(name: String, text: String)] {
        let pools: [(String, [String])] = [
            ("words", ["the", "server", "restarts", "when", "a", "connection", "fails,", "WAVE", "and", "then"]),
            ("lines", ["one", "two\n", "three\n\n", "four", "a longer line of words\n"]),
            ("right to left", ["שלום", "עולם", "مرحبا", "بالعالم", "server", "שורה\n"]),
            ("emoji", ["👩‍👩‍👧‍👦", "🙂", "🇹🇷", "text", "日本語のテキスト", "é"]),
            ("code", ["let", "x", "=", "{", "}\n", "\treturn", "/usr/local/bin/motile", "--flag=value"]),
        ]
        var texts: [(String, String)] = [("empty", ""), ("one word", "Hi"), ("endless word", String(repeating: "abcdefghij", count: 130))]
        for (name, pool) in pools {
            for count in [4, 60, 125, 260, 900] {
                let words = (0..<count).map { _ in pool.randomElement(using: &random) ?? "" }
                texts.append(("\(name) \(count)", words.joined(separator: " ")))
            }
        }
        for count in 9...12 { texts.append(("\(count) lines", (1...count).map { "line \($0)" }.joined(separator: "\n"))) }
        return texts
    }
}

/// The same numbers at every run.
private struct Seeded: RandomNumberGenerator {
    var state: UInt64

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var mixed = state
        mixed = (mixed ^ (mixed >> 30)) &* 0xBF58_476D_1CE4_E5B9
        mixed = (mixed ^ (mixed >> 27)) &* 0x94D0_49BB_1331_11EB
        return mixed ^ (mixed >> 31)
    }
}

extension RowTextView {
    /// Where each line's ink starts and ends, from the text's left.
    fileprivate func lineInks() -> [ClosedRange<CGFloat>] {
        guard let manager = layoutManager as NSLayoutManager?, let container = textContainer as NSTextContainer? else { return [] }
        var lines: [ClosedRange<CGFloat>] = []
        manager.enumerateLineFragments(forGlyphRange: manager.glyphRange(for: container)) { rect, _, _, glyphs, _ in
            let inks = (glyphs.location..<NSMaxRange(glyphs)).compactMap { glyph -> ClosedRange<CGFloat>? in
                let font = self.content.attribute(.font, at: manager.characterIndexForGlyph(at: glyph), effectiveRange: nil) as? PlatformFont
                guard let font, !manager.propertyForGlyph(at: glyph).contains(.null) else { return nil }
                var shape = manager.cgGlyph(at: glyph)
                let ink = CTFontGetBoundingRectsForGlyphs(font as CTFont, .horizontal, &shape, nil, 1)
                guard ink.width > 0 else { return nil }
                let origin = rect.minX + manager.location(forGlyphAt: glyph).x - container.lineFragmentPadding
                return (origin + ink.minX)...(origin + ink.maxX)
            }
            guard let start = inks.map(\.lowerBound).min(), let end = inks.map(\.upperBound).max() else { return }
            lines.append(start...end)
        }
        return lines
    }

    fileprivate func lineTops(_ count: Int) -> [CGFloat] {
        var tops: [CGFloat] = []
        guard let manager = layoutManager as NSLayoutManager? else { return tops }
        manager.enumerateLineFragments(forGlyphRange: NSRange(location: 0, length: manager.numberOfGlyphs)) { rect, _, _, _, stop in
            tops.append(rect.minY)
            stop.pointee = ObjCBool(tops.count == count)
        }
        return tops
    }
}
