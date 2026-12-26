import CoreGraphics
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

    // MARK: Laying out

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
        try XCTUnwrap(view.subviews.lazy.compactMap { $0 as? RowTextView ?? (try? text(in: $0)) }.first)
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
