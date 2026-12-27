import CoreGraphics
import XCTest

@testable import MotileKit

/// The widths a row gives its children, as the Row section of `crates/openui/LAYOUT.md` has them.
final class ProgramRowsTests: XCTestCase {
    func testAWideComponentTakesItsWidestLineBesideAText() {
        for (name, held) in Self.held {
            let (text, own) = (Self.widest(Self.text("Hi")), Self.widest(held))
            XCTAssertEqual(Self.widths([Self.text("Hi"), held], in: 2000), [text, own], "\(name) with room")
            XCTAssertLessThan(own, 1000, "\(name) has a width of its own")
            let room = ((text + own) * 0.75).rounded()
            let shrunk = Self.widths([Self.text("Hi"), held], in: room)
            XCTAssertEqual(shrunk[0], text * 0.75, accuracy: 0.6, "the text beside \(name)")
            XCTAssertEqual(shrunk[1], own * 0.75, accuracy: 0.6, name)
        }
    }

    func testWhatHasNoWidthOfItsOwnStartsAtTheRows() {
        let text = Self.widest(Self.text("Hi"))
        let widths = Self.widths([Self.text("Hi"), Self.node("Grid", ["children": [], "columns": 2, "gap": 12])], in: 300)
        XCTAssertEqual(widths[0], text * 300 / (300 + text), accuracy: 0.6)
    }

    func testAColumnsDividerIsAsWideAsTheRestOfIt() {
        let column = Self.node("Col", ["children": [Self.text("A title"), Self.node("Divider")], "align": "stretch", "spacing": [0, 0]])
        XCTAssertEqual(Self.widths([column, Self.text("Hi")], in: 390)[0], Self.widest(Self.text("A title")))
    }

    /// Boxes with `flex` start at nothing in the row that holds them, but it is as wide as what they hold.
    func testARowOfFlexBoxesIsAsWideAsWhatTheyHoldTogether() {
        let (one, two) = (Self.text("Some words here"), Self.text("Two"))
        let own = Self.widest(one) + Self.widest(two) + 8
        let boxes = [Self.box(one, ["flex": 1]), Self.box(two, ["flex": 1])]
        let rows = [("a row", Self.row(boxes, gap: 8)), ("a box", Self.box(boxes, ["direction": "row", "gap": 8]))]
        for (name, held) in rows {
            XCTAssertEqual(Self.widths([held, Self.text("Hi")], in: 390)[0], own, "\(name) in a row")
        }
        let centered = Self.node("Col", ["children": [rows[0].1], "align": "center", "spacing": [0]])
        XCTAssertEqual(ProgramFrames.frames(tree: Self.numbered(centered), width: 390)["children/0"]?[2], own, "a row in a centred column")
    }

    /// The column's width is known however little what holds the box asks for.
    func testABoxWithAShareOfTheColumnsWidthKeepsItInWhatIsAsWideAsItsContent() {
        let half = Self.box(Self.text("Half"), ["width": ["unit": "column", "value": 0.5]])
        let column = Self.node("Col", ["children": [half], "align": "stretch", "spacing": [0]])
        let line = Self.row([half, Self.text("Hi")], gap: 8)
        XCTAssertEqual(Self.widths([column, Self.text("Hi")], in: 390)[0], 195, "a column in a row")
        XCTAssertEqual(Self.widths([line, Self.text("Hi")], in: 390)[0], 195 + 8 + Self.widest(Self.text("Hi")), "a row in a row")
        let centered = Self.node("Col", ["children": [line], "align": "center", "spacing": [0]])
        XCTAssertEqual(ProgramFrames.frames(tree: Self.numbered(centered), width: 390)["children/0/children/0"]?[2], 195, "a row in a centred column")
    }

    func testADrawingWithAShareOfTheRowsWidthTakesItOnce() {
        for width in ["50%", "50vw"] {
            let canvas: JSON = ["kind": "Svg", "props": ["children": [], "viewBox": "0 0 100 40", "width": width]]
            let frames = ProgramFrames.frames(tree: Self.numbered(Self.row([Self.node("Svg", ["canvas": canvas]), Self.text("Hi")])), width: 390)
            XCTAssertEqual(frames["children/0"].map { Array($0[2...]) }, [195, 78], width)
        }
    }

    /// A row asks for its table's width at every layout, which must not measure the table's cells again.
    func testATablesColumnsAreMeasuredOnceUntilItChanges() throws {
        let cache = ProgramCache()
        let row = Self.row([Self.text("Hi"), Self.table])
        let node = try XCTUnwrap(UiNode(json: Self.numbered(row)))
        let env = ProgramEnv(column: 390, window: CGSize(width: 1200, height: 800), cache: cache, generation: cache.current)
        _ = ProgramLayout.layout(node, width: 390, env: env)
        XCTAssertNotNil(cache.table("children/1", narrow: true, generation: cache.current))
        cache.forget("children/0")
        XCTAssertNotNil(cache.table("children/1", narrow: true, generation: cache.current))
        cache.forget("children/1")
        XCTAssertNil(cache.table("children/1", narrow: true, generation: cache.current))
    }

    // MARK: The programs

    private static let table = node(
        "Table",
        [
            "columns": [["title": "Plan", "numeric": false], ["title": "What it is for", "numeric": false]],
            "rows": [["Starter", "Trying it out"], ["Team", "Working together every day"]].map { row in
                row.map { ["kind": "text", "text": rich($0)] }
            },
        ])

    private static let held: [(String, JSON)] = [
        ("a table", table),
        ("a carousel", node("Carousel", ["children": [text("One"), text("Two"), text("Three")], "item_width": 200, "gap": 12, "fill": []])),
        ("a list", node("List", ["items": [item("First of the things"), item("Second")], "marker": "bullet", "timeline": false, "wide": false])),
        (
            "a flashcard",
            node("Flashcard", ["front": ["text": rich("The word on the front"), "children": [], "style": "body"], "back": ["children": []], "hint": "Flip"])
        ),
        ("a quote", node("Quote", ["text": rich("What somebody said once")])),
        ("code", node("Code", ["language": "swift", "code": "let answer = 42\nprint(answer)"])),
    ]

    private static func node(_ component: String, _ props: JSON = [:]) -> JSON {
        props.merging(["id": "", "component": component]) { $1 }
    }

    private static func rich(_ text: String) -> JSON { ["text": text, "runs": [], "links": []] }

    private static func text(_ text: String) -> JSON { node("Text", ["text": rich(text), "inlines": [], "style": "body", "color": "foreground"]) }

    private static func item(_ title: String) -> JSON {
        node("ListItem", ["title": rich(title), "style": "body", "medium": false, "marker": ["kind": "dot"], "children": []])
    }

    private static func row(_ children: [JSON], gap: Double = 0) -> JSON {
        node("Row", ["children": children, "gap": gap, "align": "start", "justify": "start", "wrap": false, "sizing": sizing(children)])
    }

    private static func box(_ child: JSON, _ props: JSON) -> JSON { box([child], props) }

    private static func box(_ children: [JSON], _ props: JSON) -> JSON {
        let own: JSON = [
            "children": children, "direction": "col", "gap": 0, "spacing": [0], "sizing": sizing(children), "padding": 0, "align": "stretch",
            "justify": "start", "wrap": false,
        ]
        return node("Box", own.merging(props) { $1 })
    }

    /// How the core sizes a row's children: a Box with `flex` starts at nothing and grows, one with a `width` at it.
    private static func sizing(_ children: [JSON]) -> [JSON] {
        children.map { child in
            if let flex = child["flex"] { return ["basis": "zero", "grow": flex, "shrink": false] }
            guard let width = child["width"] else { return ["basis": "content", "grow": 0, "shrink": true] }
            return ["basis": "length", "length": width, "grow": 0, "shrink": true]
        }
    }

    /// The width of the node alone in a row with room to spare.
    private static func widest(_ node: JSON) -> Double { widths([node], in: 2000)[0] }

    private static func widths(_ children: [JSON], in width: CGFloat) -> [Double] {
        let frames = ProgramFrames.frames(tree: numbered(row(children)), width: width)
        return children.indices.map { frames["children/\($0)"]?[2] ?? .nan }
    }

    /// The tree with each node's id its path, as the core gives them.
    private static func numbered(_ node: JSON, id: String = "") -> JSON {
        var node = node
        node["id"] = id
        for key in ["children", "items"] {
            guard let children = node[key] as? [JSON] else { continue }
            node[key] = children.enumerated().map { numbered($1, id: (id.isEmpty ? "" : id + "/") + "\(key)/\($0)") }
        }
        return node
    }
}
