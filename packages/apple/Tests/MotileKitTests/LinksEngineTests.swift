import XCTest

@testable import MotileKit

/// The links canvas's frames as the core answers them, read by the client: its scene with the
/// new parts the painter draws, the phone's pairs, and the links a command commits.
final class LinksEngineTests: XCTestCase {
    private static let open: JSON = [
        "width": 800, "height": 600, "appearance": "dark",
        "servers": [
            ["id": "s", "name": "studio", "platform": "macos", "online": true, "agents": 2],
            ["id": "w", "name": "workshop", "platform": "linux", "online": true],
        ],
        "links": [],
        "map": ["positions": ["s": [-200, 0], "w": [200, 0]], "changed_at": 5],
    ]

    func testAFrameIsReadWithItsSceneAndWhatShowsBesideIt() throws {
        let engine = LinksEngine()
        let frame = try XCTUnwrap(engine.open(Self.open))
        let scene = frame.scene.scene
        XCTAssertNotNil(scene.grid)
        XCTAssertTrue(scene.items.contains { if case .icon = $0 { true } else { false } })
        XCTAssertEqual(frame.pairs.map(\.id), ["s:w"])
        XCTAssertEqual(frame.pairs.first?.direction, "off")
        XCTAssertEqual(Set(frame.accessibility.map(\.id)), ["server:s", "server:w"])
        XCTAssertFalse(frame.toolbar.items.isEmpty)
        engine.close()
    }

    func testACommandCommitsTheLinksItMakes() throws {
        let engine = LinksEngine()
        _ = try XCTUnwrap(engine.open(Self.open))
        let command = CanvasJSON.command("set_direction", ["a": "s", "b": "w", "direction": "a_to_b"])
        let frame = try XCTUnwrap(engine.send("command", ["command": command.value]))
        let links = try XCTUnwrap(frame.changes?.links)
        XCTAssertEqual(links.map { "\($0.from)>\($0.to)" }, ["s>w"])
        XCTAssertEqual(frame.pairs.first?.direction, "a_to_b")
        let back = try XCTUnwrap(frame.toolbar.items.first { $0.symbol == "undo-2" })
        let undone = try XCTUnwrap(engine.send("command", ["command": back.command.value]))
        XCTAssertEqual(undone.changes?.links?.count, 0)
        engine.close()
    }

    /// The link bar takes the pointer where the frame puts it now, after its link changed way and
    /// it moved, and nowhere else.
    @MainActor
    func testTheLinkBarTakesThePointerWhereItIsNow() throws {
        let model = LinksCanvasModel(touch: false)
        var input = LinksInput()
        input.cards = [
            LinksInput.Card(id: "s", name: "studio", platform: "macos", online: true, capable: true, agents: 0, offlineSince: nil, machine: nil),
            LinksInput.Card(id: "w", name: "workshop", platform: "linux", online: true, capable: true, agents: 0, offlineSince: nil, machine: nil),
        ]
        input.links.links = [ServerLinks.Link(from: "s", to: "w"), ServerLinks.Link(from: "w", to: "s")]
        model.set(input: input)
        model.set(size: CGSize(width: 800, height: 600), scale: 2, dark: true)
        model.command("select_link", ["a": "s", "b": "w"])
        model.barSize = CGSize(width: 200, height: 36)
        for direction in ["a_to_b", "both"] {
            model.command("set_direction", ["a": "s", "b": "w", "direction": direction])
            let bar = try XCTUnwrap(model.linkBar, direction)
            XCTAssertTrue(model.control(at: CGPoint(x: bar.x + 90, y: bar.y)), direction)
            XCTAssertFalse(model.control(at: CGPoint(x: bar.x, y: bar.y + 40)), direction)
        }
        model.close()
    }

    /// A model shown by one view and then another, as the Mac's settings and its full screen
    /// take turns, paints in the one on screen: the new one at once, and every frame after.
    @MainActor
    func testFramesGoToTheViewOnScreen() throws {
        let model = LinksCanvasModel(touch: false)
        model.set(input: Self.input)
        model.set(size: CGSize(width: 800, height: 600), scale: 2, dark: true)
        let settings = LinksCanvasView(frame: .zero)
        let fullScreen = LinksCanvasView(frame: .zero)
        model.attach(settings)
        model.command("fit")
        XCTAssertNotNil(settings.shownScene)

        model.attach(fullScreen)
        model.detach(settings)
        XCTAssertNotNil(fullScreen.shownScene, "the view that came is painted with the last frame at once")
        model.attach(settings)
        model.detach(fullScreen)
        let before = settings.shownScene?.items.count
        model.command("link_all")
        XCTAssertTrue(model.view === settings)
        XCTAssertNotNil(before)
        XCTAssertNotEqual(settings.shownScene?.items.count, before, "the view back on screen gets the frames after")
        model.close()
    }

    private static var input: LinksInput {
        var input = LinksInput()
        input.cards = [
            LinksInput.Card(id: "s", name: "studio", platform: "macos", online: true, capable: true, agents: 0, offlineSince: nil, machine: nil),
            LinksInput.Card(id: "w", name: "workshop", platform: "linux", online: true, capable: true, agents: 0, offlineSince: nil, machine: nil),
        ]
        return input
    }
}
