#if os(macOS)
import AppKit
import SwiftUI
import XCTest

@testable import MotileKit

/// A list that keeps the views of the rows on screen, against one that reloads them all.
@MainActor
final class RecycledListTests: XCTestCase {
    func testAChangeTakesTheOldRowsToTheNew() throws {
        var random = Seeded(state: 7)
        for _ in 0..<2000 {
            let old = Array((0..<30).shuffled(using: &random).prefix(.random(in: 0...20, using: &random)))
            var new = old
            for added in 0..<Int.random(in: 0...4, using: &random) { new.change(using: &random, adding: 100 + added) }
            var change = try XCTUnwrap(RowChange(from: old, to: new))
            assert(change, takes: old, to: new)
            guard let row = old.indices.randomElement(using: &random) else { continue }
            change = change.renewing(row)
            XCTAssert(change.removed.contains(row))
            assert(change, takes: old, to: new)
        }
    }

    private func assert(_ change: RowChange, takes old: [Int], to new: [Int], line: UInt = #line) {
        var rows = old
        for row in change.removed.reversed() { rows.remove(at: row) }
        for row in change.inserted { rows.insert(new[row], at: row) }
        XCTAssertEqual(rows, new, line: line)
    }

    func testMuchChangedReloads() {
        let old = Array(0..<1000)
        XCTAssertNotNil(RowChange(from: old, to: Array(old.dropFirst(RowChange.most))))
        XCTAssertNil(RowChange(from: old, to: Array(old.dropFirst(RowChange.most + 1))))
        var far = old
        far.swapAt(0, RowChange.longest)
        XCTAssertNil(RowChange(from: old, to: far))
    }

    func testRowsLieAndScrollAsAfterAReload() throws {
        for seed in 1...3 as ClosedRange<UInt64> { try compare(seed: seed) }
    }

    private func compare(seed: UInt64) throws {
        var random = Seeded(state: seed)
        var items = (0..<120).map { Item(id: $0, height: [27, 40, 73].randomElement(using: &random)!, text: "row \($0)") }
        let kept = Shown(items, keepsRows: true), reloaded = Shown(items, keepsRows: false)
        defer { [kept, reloaded].forEach { $0.window.orderOut(nil) } }
        var added = 1000
        var stayed = 0
        var shownBy: [ObjectIdentifier: (cell: NSView, id: Int)] = [:]
        for step in 0..<120 {
            let ids = items.map(\.id)
            // Some changes come before the one before them is drawn.
            for _ in 0..<[1, 1, 1, 3].randomElement(using: &random)! {
                for _ in 0..<[1, 1, 2, 8].randomElement(using: &random)! {
                    added += 1
                    let height = [27, 40, 73].randomElement(using: &random)! as CGFloat
                    items.change(using: &random, adding: Item(id: added, height: height, text: "new \(added)"))
                }
                if let row = items.indices.randomElement(using: &random) {
                    items[row].text += "+"
                    if Bool.random(using: &random) { items[row].height = [10, 27, 40, 300].randomElement(using: &random)! }
                }
                let target = Int.random(in: 0..<6, using: &random) == 0 ? items.randomElement(using: &random)?.id : nil
                [kept, reloaded].forEach { $0.show(items, target: target) }
            }
            [kept, reloaded].forEach { $0.layOut() }
            let place = "seed \(seed), step \(step)"
            XCTAssertEqual(try XCTUnwrap(kept.offset), try XCTUnwrap(reloaded.offset), accuracy: 0.01, place)
            XCTAssertEqual(kept.rects.count, reloaded.rects.count, place)
            for (one, other) in zip(kept.rects, reloaded.rects) {
                XCTAssertEqual(one.minY, other.minY, accuracy: 0.01, place)
                XCTAssertEqual(one.height, other.height, accuracy: 0.01, place)
            }
            XCTAssertEqual(kept.visible, reloaded.visible, place)
            XCTAssertEqual(kept.visible, kept.table.map { table in Array(Range(table.rows(in: table.visibleRect))!).map { items[$0].text } }, place)
            if kept.cells.contains(where: { shownBy[ObjectIdentifier($0.0)] != nil }) { stayed += 1 }
            // Scrolling hands cells on as it always has, to a target too.
            if items.map(\.id) == ids { shownBy = [:] }
            for (cell, id) in kept.cells {
                if let before = shownBy[ObjectIdentifier(cell)] { XCTAssertEqual(before.id, id, "\(place): a cell went to another row") }
                shownBy[ObjectIdentifier(cell)] = (cell, id)
            }
            let share = [0, 0, 0.5, 1, 1, Double.random(in: 0...1, using: &random)].randomElement(using: &random)!
            guard Bool.random(using: &random) else { continue }
            [kept, reloaded].forEach { $0.scroll(to: share) }
            shownBy = [:]
        }
        XCTAssertGreaterThan(stayed, 20, "seed \(seed)")
    }

    func testARowThatMovesGetsANewCellAndTheOthersKeepTheirs() throws {
        let items = (0..<40).map { Item(id: $0, height: 30, text: "row \($0)") }
        let shown = Shown(items, keepsRows: true)
        defer { shown.window.orderOut(nil) }
        let before = Dictionary(uniqueKeysWithValues: shown.cells.map { ($1, $0) })
        var moved = items
        moved.insert(moved.remove(at: 2), at: 6)
        shown.show(moved)
        shown.layOut()
        let after = Dictionary(uniqueKeysWithValues: shown.cells.map { ($1, $0) })
        XCTAssertNotIdentical(after[2], before[2])
        XCTAssertGreaterThan(before.count, 5)
        for id in before.keys where id != 2 { XCTAssertIdentical(after[id], before[id]) }
    }

    func testARowThePointerWasOnGetsANewCell() throws {
        let items = (0..<40).map { Item(id: $0, height: 30, text: "row \($0)") }
        let shown = Shown(items, keepsRows: true)
        defer { shown.window.orderOut(nil) }
        let before = Dictionary(uniqueKeysWithValues: shown.cells.map { ($1, $0) })
        let event = try XCTUnwrap(NSEvent.enterExitEvent(
            with: .mouseEntered, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: shown.window.windowNumber, context: nil,
            eventNumber: 0, trackingNumber: 0, userData: nil
        ))
        before[4]?.mouseEntered(with: event)
        shown.show(Array(items.dropFirst()))
        shown.layOut()
        let after = Dictionary(uniqueKeysWithValues: shown.cells.map { ($1, $0) })
        XCTAssertNotNil(after[4])
        XCTAssertNotIdentical(after[4], before[4])
        XCTAssertGreaterThan(before.keys.filter { after[$0] === before[$0] }.count, 5)
    }

    func testOnlyTheRowUnderThePointerIsLitOnceAChangeTookALiftedRow() throws {
        let items = (0..<40).map { Item(id: $0, height: 30, text: "row \($0)", moves: true) }
        let mouse = try Mouse(), shown = Shown(items, keepsRows: true), table = try XCTUnwrap(shown.table)
        defer {
            mouse.release()
            shown.window.orderOut(nil)
        }
        mouse.isPressed = true
        shown.window.pointer = shown.place(ofRow: 4)
        NSApp.postEvent(try shown.event(.leftMouseDragged, at: shown.place(ofRow: 5)), atStart: false)
        // Runs while the table follows the drag, after which the button is let go.
        DispatchQueue.main.async {
            shown.window.pointer = shown.place(ofRow: 6)
            shown.show(Array(items.dropFirst()))
            shown.layOut()
            for event in [NSEvent.EventType.leftMouseDragged, .leftMouseUp] {
                if let event = try? shown.event(event, at: shown.window.pointer) { NSApp.postEvent(event, atStart: false) }
            }
        }
        table.mouseDown(with: try shown.event(.leftMouseDown, at: shown.window.pointer))
        XCTAssertEqual(shown.lit, [7])
        for (row, id) in [(8, 9), (2, 3)] {
            shown.window.pointer = shown.place(ofRow: row)
            NSApp.sendEvent(try shown.event(.leftMouseDragged, at: shown.window.pointer))
            XCTAssertEqual(shown.lit, [id])
        }
        mouse.isPressed = false
        shown.window.pointer = CGPoint(x: 500, y: 200)
        NSApp.sendEvent(try shown.event(.mouseMoved, at: shown.window.pointer))
        XCTAssertEqual(shown.lit, [])
    }

    func testARowLitByAChangeDuringAnotherDragGoesOutOnceThePointerLeaves() throws {
        let items = (0..<40).map { Item(id: $0, height: 30, text: "row \($0)") }
        let mouse = try Mouse(), shown = Shown(items, keepsRows: true)
        defer {
            mouse.release()
            shown.window.orderOut(nil)
        }
        mouse.isPressed = true
        shown.window.pointer = shown.place(ofRow: 4)
        shown.show(Array(items.dropFirst()))
        shown.layOut()
        XCTAssertEqual(shown.lit, [5])
        shown.window.pointer = shown.place(ofRow: 6)
        NSApp.sendEvent(try shown.event(.leftMouseDragged, at: shown.window.pointer))
        XCTAssertEqual(shown.lit, [])
    }
}

/// Says whether a mouse button is held, whatever the machine's own does.
@MainActor
private final class Mouse {
    private static var held = 0
    private let own: Method, stand: Method

    init() throws {
        own = try XCTUnwrap(class_getClassMethod(NSEvent.self, #selector(getter: NSEvent.pressedMouseButtons)))
        stand = try XCTUnwrap(class_getClassMethod(Mouse.self, #selector(Mouse.buttons)))
        method_exchangeImplementations(own, stand)
    }

    var isPressed = false {
        didSet { Self.held = isPressed ? 1 : 0 }
    }

    func release() {
        isPressed = false
        method_exchangeImplementations(own, stand)
    }

    @objc private static func buttons() -> Int { held }
}

/// A window whose pointer is where the test puts it.
private final class PointedWindow: NSWindow {
    var pointer = CGPoint(x: -1, y: -1)
    override var mouseLocationOutsideOfEventStream: NSPoint { pointer }
}

private struct Item: Identifiable, Equatable {
    let id: Int
    var height: CGFloat
    var text: String
    var moves = false
}

private struct ItemRow: View {
    let item: Item
    let lights: Lights

    var body: some View {
        Text(item.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .onHover { lights.lit[item.id] = $0 }
            .onDisappear { lights.lit[item.id] = nil }
    }
}

private final class Lights {
    var lit: [Int: Bool] = [:]
}

/// A list in a window of its own, off the screen, where the machine's pointer never is.
@MainActor
private final class Shown {
    private struct Screen: View {
        let items: [Item]
        let target: Int?
        let keepsRows: Bool
        let store: AppStore
        let lights: Lights

        var body: some View {
            RecycledList(items: items, height: \.height, bottomInset: 5, scrollTarget: target, scrollsTargetToTop: true, movable: { $0.moves ? AnyHashable(0) : nil }, keepsRows: keepsRows) { ItemRow(item: $0, lights: lights) }
                .environment(store)
        }
    }

    let window = PointedWindow(contentRect: NSRect(x: -20000, y: 0, width: 240, height: 400), styleMask: [], backing: .buffered, defer: false)
    private let host: NSHostingView<Screen>
    private let keepsRows: Bool
    private let lights = Lights()
    private let store = AppStore(defaults: UserDefaults(suiteName: "RecycledListTests")!)

    init(_ items: [Item], keepsRows: Bool) {
        self.keepsRows = keepsRows
        host = NSHostingView(rootView: Screen(items: items, target: nil, keepsRows: keepsRows, store: store, lights: lights))
        host.sizingOptions = []
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderBack(nil)
        layOut()
    }

    func show(_ items: [Item], target: Int? = nil) {
        host.rootView = Screen(items: items, target: target, keepsRows: keepsRows, store: store, lights: lights)
        // SwiftUI hands the list its rows, which the table doesn't draw yet.
        host.layout()
    }

    func layOut() {
        host.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
    }

    /// The rows that show the pointer on them, by their ids.
    var lit: [Int] {
        let shown = Set(cells.map(\.1))
        return lights.lit.filter { $0.value && shown.contains($0.key) }.keys.sorted()
    }

    /// The middle of the row, in the window.
    func place(ofRow row: Int) -> CGPoint {
        guard let table else { return .zero }
        let rect = table.rect(ofRow: row)
        return table.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
    }

    func event(_ type: NSEvent.EventType, at place: CGPoint) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(
            with: type, location: place, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 1
        ))
    }

    var table: NSTableView? { find(in: host) }

    private func find(in view: NSView) -> NSTableView? {
        view as? NSTableView ?? view.subviews.lazy.compactMap { self.find(in: $0) }.first
    }

    var offset: CGFloat? { table?.enclosingScrollView?.contentView.bounds.minY }

    var rects: [CGRect] { table.map { table in (0..<table.numberOfRows).map(table.rect(ofRow:)) } ?? [] }

    var cells: [(NSView, Int)] {
        var cells: [(NSView, Int)] = []
        table?.enumerateAvailableRowViews { rowView, _ in
            guard let cell = rowView.view(atColumn: 0) as? RecycledCell<RecycledRow<ItemRow>> else { return }
            cells.append((cell, cell.host.rootView.row.item.id))
        }
        return cells
    }

    /// What the rows in sight show, each where the table has it.
    var visible: [String]? {
        guard let table, let rows = Range(table.rows(in: table.visibleRect)) else { return nil }
        return rows.map { row in
            guard let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? RecycledCell<RecycledRow<ItemRow>>,
                  abs(cell.convert(cell.bounds, to: table).minY - table.rect(ofRow: row).minY) < 0.01
            else { return "nothing" }
            return cell.host.rootView.row.item.text
        }
    }

    func scroll(to share: Double) {
        guard let table, let scroll = table.enclosingScrollView else { return }
        let clip = scroll.contentView
        var bounds = clip.bounds
        bounds.origin.y = share * (table.frame.height + scroll.contentInsets.bottom - bounds.height)
        clip.setBoundsOrigin(clip.constrainBoundsRect(bounds).origin)
        scroll.reflectScrolledClipView(clip)
        layOut()
    }
}

private extension Array {
    /// Adds a row, removes one or moves one.
    mutating func change(using random: inout Seeded, adding item: Element) {
        guard let row = indices.randomElement(using: &random) else { return append(item) }
        switch Int.random(in: 0..<3, using: &random) {
        case 0: insert(item, at: row)
        case 1: remove(at: row)
        default:
            let moved = remove(at: row)
            insert(moved, at: .random(in: 0...count, using: &random))
        }
    }
}

/// The same numbers on every run.
private struct Seeded: RandomNumberGenerator {
    var state: UInt64

    mutating func next() -> UInt64 {
        state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
        return (state ^ (state >> 33)) &* 0xff51_afd7_ed55_8ccd
    }
}
#endif
