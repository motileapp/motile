import CoreGraphics
import XCTest

@testable import MotileKit

/// Every program of the corpus laid out as the transcript lays it out: each node has a frame, the
/// program fills the column, and nothing is drawn at a size that isn't one. The frames are written to
/// build/frames/<mac|ios>/<program>-<width>.json for `scripts/compare-frames.sh`.
final class ProgramFramesTests: XCTestCase {
    #if os(macOS)
    private static let output = Fixtures.repository.appending(path: "build/frames/mac")
    #else
    private static let output = Fixtures.repository.appending(path: "build/frames/ios")
    #endif

    func testEveryNodeOfTheCorpusHasAFrameAtBothWidths() throws {
        try FileManager.default.createDirectory(at: Self.output, withIntermediateDirectories: true)
        for (name, tree) in try Fixtures.programs() {
            for width: CGFloat in [390, 720] {
                let frames = ProgramFrames.frames(tree: tree, width: width)
                let dump = Self.output.appending(path: "\(name.dropLast(5))-\(Int(width)).json")
                try ProgramFrames.json(tree: tree, width: width).write(to: dump, atomically: true, encoding: .utf8)
                XCTAssertEqual(frames[""]?[2], Double(width), "\(name) at \(width) fills the column")
                for id in Self.shownIDs(tree) {
                    let frame = try XCTUnwrap(frames[id], "\(name) at \(width) has no frame for \(id)")
                    XCTAssertTrue(frame.allSatisfy { $0.isFinite }, "\(name) \(id)")
                    XCTAssertGreaterThanOrEqual(frame[2], 0, "\(name) \(id)")
                    XCTAssertGreaterThanOrEqual(frame[3], 0, "\(name) \(id)")
                }
            }
        }
    }

    func testAGridFitsAsManyColumnsAsTheirLeastWidthAllows() {
        let grid = { (min: Double) in
            UiKind.Grid(json: ["children": [], "columns": 4, "min_child_width": min, "gap": 12])
        }
        XCTAssertEqual(ProgramLayout.columns(grid(200), width: 720), 3)
        XCTAssertEqual(ProgramLayout.columns(grid(200), width: 390), 1)
        XCTAssertEqual(ProgramLayout.columns(grid(100), width: 720), 4)
        let justFits = UiKind.Grid(json: ["children": [], "columns": 3, "min_child_width": 100, "gap": 8])
        XCTAssertEqual(ProgramLayout.columns(justFits, width: 390), 3)
    }

    /// The page's height, with the Full screen chip under it.
    func testAPageIsAsTallAsItsOwnHeightThenTheOneItReportedThenTheStart() {
        let video: JSON = ["id": "", "component": "YouTube", "url": "https://www.youtube-nocookie.com/embed/abc", "title": "A video"]
        XCTAssertEqual(ProgramFrames.frames(tree: video, width: 720)[""]?[3], 405)
        let chip = Double(ProgramWeb.chipGap + ProgramWeb.chipSize.height)
        let page: JSON = ["id": "", "component": "HtmlView", "html": "<p>Hi</p>", "title": "", "streaming": false]
        XCTAssertEqual(ProgramFrames.frames(tree: page, width: 720)[""]?[3], 360 + chip)
        WebHeights.set(212, row: "", node: "")
        defer { WebHeights.set(360, row: "", node: "") }
        XCTAssertEqual(ProgramFrames.frames(tree: page, width: 720)[""]?[3], 212 + chip)
        let sized = page.merging(["height": 150]) { $1 }
        XCTAssertEqual(ProgramFrames.frames(tree: sized, width: 720)[""]?[3], 150 + chip)
    }

    /// A program's row is measured before its view lays it out, when it comes and after every
    /// patch, as tall as the view then makes it: in a thread, in a chat and in a chat's bubble.
    /// Otherwise the transcript jumps at every patch of a program that refreshes.
    func testAProgramIsMeasuredAsTallAsItsViewLaysItOut() throws {
        let (_, tree) = try XCTUnwrap(Fixtures.programs().first)
        let width = TranscriptColumn.width
        defer { TranscriptColumn.width = width }
        let bubble: JSON = ["first": true, "last": true, "at": 1.0]
        for (chat, extra) in [(false, [:]), (true, [:]), (true, ["bubble": bubble])] as [(Bool, JSON)] {
            let transcript = TranscriptView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
            transcript.chat = chat
            TranscriptColumn.width = 720
            let json = extra.merging(["id": "a/1", "item": "a", "kind": "ui", "tree": tree, "complete": true]) { $1 }
            let row = try XCTUnwrap(RowModel(json: json, chat: chat))
            let patched = RowModel(row, kind: row.kind, width: 720)
            let view = ProgramRowView()
            view.owner = transcript
            view.configure(row)
            let laidOut = view.place(width: 720)
            XCTAssertEqual(row.measured?.height, laidOut, "chat \(chat), \(extra.keys)")
            XCTAssertEqual(patched.measured?.height, laidOut, "chat \(chat), \(extra.keys)")
        }
    }

    /// The ids of the nodes a program shows in its row: not those of a popover's panel, which shows
    /// over it, nor an Svg's shapes, which have none.
    private static func shownIDs(_ value: Any, inPanel: Bool = false) -> [String] {
        switch value {
        case let node as JSON:
            var ids: [String] = []
            if !inPanel, let id = node["id"] as? String, node["component"] is String { ids.append(id) }
            for (key, child) in node {
                let panel = inPanel || node["component"] as? String == "Popover" && key == "content"
                ids += shownIDs(child, inPanel: panel)
            }
            return ids
        case let list as [Any]:
            return list.flatMap { shownIDs($0, inPanel: inPanel) }
        default:
            return []
        }
    }
}
