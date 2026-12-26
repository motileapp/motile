#if os(macOS)
import AppKit
import SwiftUI

/// A list that only has views for the rows on screen and reuses them as it scrolls, so that it
/// goes through thousands of rows as fast as through ten. Each row is as tall as `height` says.
struct RecycledList<Item: Identifiable, Row: View>: NSViewRepresentable {
    let items: [Item]
    let height: (Item) -> CGFloat
    var topInset: CGFloat = 0
    var bottomInset: CGFloat = 0
    var showsScroller = true
    /// When it changes, the list scrolls to its row.
    var scrollTarget: Item.ID?
    /// Whether the target's row is scrolled to the top, clear of the fade, or only into sight.
    var scrollsTargetToTop = false
    /// The row above the target that goes to the top in its place when both fit, such as its
    /// section's line.
    var scrollAnchor: Item.ID?
    /// A click on a row that doesn't take it itself.
    var clicked: (Item) -> Void = { _ in }
    /// The shape a row lifts in when it is dragged: its light, inset from the row's edges.
    var rowInset = NSEdgeInsetsZero
    var rowRadius: CGFloat = 0
    /// What the row can be dragged among: the rows of the same group. `nil` keeps it in its place.
    var movable: (Item) -> AnyHashable? = { _ in nil }
    /// The row was dropped where `index` is in `items` without it.
    var moved: (Item, Int) -> Void = { _, _ in }
    /// The pointer came to rest on a row, its rect in the view given, or left the rows.
    var pointed: (Item?, CGRect, NSView) -> Void = { _, _, _ in }
    /// Told where the list is scrolled, and given the way to its top and bottom.
    var jumps: ListJumps?
    /// Whether the rows on screen keep their views when a few others come, go or move. The ones the
    /// pointer was on get new views still, as whatever they show of it may be out of place then.
    var keepsRows = false
    @ViewBuilder let row: (Item) -> Row
    @Environment(AppStore.self) private var store

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        RecycledTable.measuresEveryRow
        let table = RecycledTable()
        table.headerView = nil
        table.style = .plain
        table.backgroundColor = .clear
        table.intercellSpacing = .zero
        table.selectionHighlightStyle = .none
        table.allowsTypeSelect = false
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("row"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        table.dataSource = context.coordinator
        table.delegate = context.coordinator
        table.target = context.coordinator
        table.action = #selector(Coordinator.clicked(_:))
        table.dragGroup = { [weak coordinator = context.coordinator] in coordinator?.movable($0) }
        table.clicked = { [weak coordinator = context.coordinator] in coordinator?.clicked(row: $0) }
        table.dropped = { [weak coordinator = context.coordinator, weak table] from, index in
            guard let table else { return }
            coordinator?.dropped(from, at: index, in: table)
        }
        table.pointed = { [weak coordinator = context.coordinator, weak table] row in
            guard let table else { return }
            coordinator?.pointed(row, in: table)
        }
        table.addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: table))

        let scroll = FadingScrollView()
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = showsScroller
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let table = scroll.documentView as? RecycledTable else { return }
        if context.environment.putAway, !scroll.isHidden { table.forgetPointer() }
        scroll.putAway(context.environment.putAway)
        let coordinator = context.coordinator
        coordinator.list = self
        coordinator.store = store
        coordinator.surface = context.environment.surface
        table.light = (rowInset, rowRadius, coordinator.surface.platform(.row))
        scroll.contentInsets.top = topInset
        scroll.contentInsets.bottom = bottomInset
        if let first = items.first { table.rowHeight = height(first) }
        coordinator.show(in: table)
        coordinator.scroll(scroll, table: table, to: scrollTarget)
        (scroll as? FadingScrollView)?.scrolled = { [weak coordinator] above, below, screen in
            coordinator?.list?.jumps?.update(above: above, below: below, screen: screen)
        }
        jumps?.go = { [weak scroll] toBottom in
            guard let scroll else { return }
            Self.jump(scroll, toBottom: toBottom)
        }
    }

    private static func jump(_ scroll: NSScrollView, toBottom: Bool) {
        let clip = scroll.contentView
        var bounds = clip.bounds
        bounds.origin.y = toBottom ? (scroll.documentView?.frame.height ?? 0) + scroll.contentInsets.bottom - bounds.height : -scroll.contentInsets.top
        clip.setBoundsOrigin(clip.constrainBoundsRect(bounds).origin)
        scroll.reflectScrolledClipView(clip)
    }

    static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
        (scroll.documentView as? RecycledTable)?.cancelLift()
        (scroll.documentView as? RecycledTable)?.forgetPointer()
    }

    /// Takes the room it is offered, so that SwiftUI doesn't measure the rows through Auto Layout.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions()
    }

    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        typealias Cell = RecycledCell<RecycledRow<Row>>

        var list: RecycledList?
        var store: AppStore?
        var surface = Surface.background
        var scrollTarget: Item.ID?
        private var ids: [Item.ID] = []
        private var heights: [CGFloat] = []
        private let cellID = NSUserInterfaceItemIdentifier("row")

        func numberOfRows(in table: NSTableView) -> Int { ids.count }

        func tableView(_ table: NSTableView, heightOfRow row: Int) -> CGFloat {
            guard let list, let item = list.items[safe: row] else { return table.rowHeight }
            return list.height(item)
        }

        func tableView(_ table: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
            guard let content = content(row) else { return nil }
            if (table as? RecycledTable)?.changedSinceDrawn != true, let cell = table.makeView(withIdentifier: cellID, owner: nil) as? Cell {
                cell.host.rootView = content
                return cell
            }
            let cell = Cell(content)
            cell.identifier = cellID
            return cell
        }

        func tableView(_ table: NSTableView, shouldSelectRow row: Int) -> Bool { false }

        @objc func clicked(_ table: NSTableView) { clicked(row: table.clickedRow) }

        func clicked(row: Int) {
            guard let list, let item = list.items[safe: row] else { return }
            list.clicked(item)
        }

        func pointed(_ row: Int?, in table: NSTableView) {
            guard let list else { return }
            guard let row, let item = list.items[safe: row] else {
                list.pointed(nil, .zero, table)
                return
            }
            list.pointed(item, table.rect(ofRow: row), table)
        }

        /// Reloads the table when its rows are others, or puts in only the few that are when the rest
        /// can keep their views. The same rows are only redrawn, resized at once where their heights
        /// changed.
        func show(in table: NSTableView) {
            let ids = list?.items.map(\.id) ?? []
            let heights = list?.items.map { list?.height($0) ?? 0 } ?? []
            guard ids == self.ids else {
                let change = smallChange(to: ids, heights: heights, in: table)
                let resized = change.map { $0.resized(from: self.heights, to: heights) }
                self.ids = ids
                self.heights = heights
                (table as? RecycledTable)?.cancelLift()
                (table as? RecycledTable)?.forgetPointer()
                (table as? RecycledTable)?.changedSinceDrawn = true
                guard let change, let resized else { return table.reloadData() }
                apply(change, resized: resized, in: table)
                return
            }
            if heights != self.heights {
                let changed = IndexSet(heights.indices.filter { heights[$0] != self.heights[safe: $0] })
                self.heights = heights
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0
                    table.noteHeightOfRows(withIndexesChanged: changed)
                }
            }
            redraw(table)
        }

        private func redraw(_ table: NSTableView) {
            table.enumerateAvailableRowViews { rowView, row in
                guard let cell = rowView.view(atColumn: 0) as? Cell, let content = content(row) else { return }
                cell.host.rootView = content
            }
        }

        /// What to change for the table to have the new rows, or `nil` where it is to be reloaded.
        private func smallChange(to ids: [Item.ID], heights: [CGFloat], in table: NSTableView) -> RowChange? {
            guard let list, list.keepsRows, let table = table as? RecycledTable, table.isAtRest,
                  // It is about to scroll to a row.
                  list.scrollTarget == nil || list.scrollTarget == scrollTarget || !ids.contains(where: { $0 == list.scrollTarget }),
                  heights.first == self.heights.first, let scroll = table.enclosingScrollView,
                  // It would be scrolled up as it gets shorter.
                  scroll.contentView.bounds.maxY <= max(heights.reduce(0, +) + scroll.contentInsets.bottom, scroll.contentView.bounds.height),
                  let change = RowChange(from: self.ids, to: ids)
            else { return nil }
            return table.rowsPointerWasOn.reduce(change) { $0.renewing($1) }
        }

        /// The rows look at once as after a reload: nothing slides or fades, and a cell of a row
        /// that left is never another's.
        private func apply(_ change: RowChange, resized: IndexSet, in table: NSTableView) {
            for row in change.removed {
                table.view(atColumn: 0, row: row, makeIfNecessary: false)?.identifier = nil
            }
            while table.makeView(withIdentifier: cellID, owner: nil) != nil {}
            let place = table.enclosingScrollView?.contentView.bounds.origin
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0
                table.beginUpdates()
                table.removeRows(at: change.removed, withAnimation: [])
                table.insertRows(at: change.inserted, withAnimation: [])
                table.endUpdates()
                if !resized.isEmpty { table.noteHeightOfRows(withIndexesChanged: resized) }
            }
            guard rowsLieRight(in: table) else { return table.reloadData() }
            // While its last rows are out the table is shorter, which scrolls a list near its end.
            if let clip = table.enclosingScrollView?.contentView, let place, clip.bounds.origin != place { clip.setBoundsOrigin(place) }
            var still = Transaction()
            still.disablesAnimations = true
            withTransaction(still) { redraw(table) }
        }

        /// Whether the rows on screen lie where the heights of the ones above put them.
        private func rowsLieRight(in table: NSTableView) -> Bool {
            var tops: [CGFloat] = [0]
            for height in heights { tops.append(tops[tops.count - 1] + height) }
            var right = true
            table.enumerateAvailableRowViews { rowView, row in
                guard let top = tops[safe: row], abs(rowView.frame.minY - top) < 0.5 else { return right = false }
            }
            return right
        }

        /// Brings the target's row into sight once it is in the list. A list only just made is
        /// laid out first.
        func scroll(_ scroll: NSScrollView, table: NSTableView, to target: Item.ID?) {
            guard target != scrollTarget else { return }
            guard let target else {
                scrollTarget = nil
                return
            }
            guard list?.items.contains(where: { $0.id == target }) == true else { return }
            scrollTarget = target
            guard scroll.contentView.bounds.height > 0 else {
                DispatchQueue.main.async { [weak self, weak scroll, weak table] in
                    guard let self, let scroll, let table, self.scrollTarget == target else { return }
                    self.bringIntoSight(target, scroll: scroll, table: table)
                }
                return
            }
            bringIntoSight(target, scroll: scroll, table: table)
        }

        private func bringIntoSight(_ target: Item.ID, scroll: NSScrollView, table: NSTableView) {
            let clip = scroll.contentView
            guard clip.bounds.height > 0, let row = list?.items.firstIndex(where: { $0.id == target }) else { return }
            let rect = table.rect(ofRow: row)
            var bounds = clip.bounds
            if list?.scrollsTargetToTop == true {
                let anchor = list?.scrollAnchor.flatMap { id in list?.items.firstIndex { $0.id == id } }.map { table.rect(ofRow: $0) }
                let top = anchor.flatMap { rect.maxY - $0.minY <= bounds.height - 2 * EdgeFade.length ? $0.minY : nil } ?? rect.minY
                bounds.origin.y = top - EdgeFade.length
            } else if rect.minY < bounds.minY + EdgeFade.length {
                bounds.origin.y = rect.minY - EdgeFade.length
            } else if rect.maxY > bounds.maxY - EdgeFade.length {
                bounds.origin.y = rect.maxY + EdgeFade.length - bounds.height
            } else {
                return
            }
            let origin = clip.constrainBoundsRect(bounds).origin
            guard origin != clip.bounds.origin else { return }
            clip.setBoundsOrigin(origin)
            scroll.reflectScrolledClipView(clip)
        }

        // MARK: Moving a row

        func movable(_ row: Int) -> AnyHashable? {
            guard let list, let item = list.items[safe: row] else { return nil }
            return list.movable(item)
        }

        /// The row at `from` landed where `index` is in the list without it. The rows are already
        /// drawn there, so the table's move must not animate.
        func dropped(_ from: Int, at index: Int, in table: NSTableView) {
            guard let list, let item = list.items[safe: from], index != from else { return }
            ids.insert(ids.remove(at: from), at: index)
            heights.insert(heights.remove(at: from), at: index)
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0
                table.beginUpdates()
                table.moveRow(at: from, to: index)
                table.endUpdates()
            }
            list.moved(item, index)
        }

        private func content(_ row: Int) -> RecycledRow<Row>? {
            guard let list, let store, let item = list.items[safe: row] else { return nil }
            return RecycledRow(row: list.row(item), store: store, surface: surface)
        }
    }
}

/// What takes a list's rows to others: the rows to remove, where they were, then the ones to
/// insert, where they will be. The rest stay in their order.
struct RowChange: Equatable {
    /// More than this is no less work than a reload.
    static let most = 12
    static let longest = 200

    private(set) var removed = IndexSet()
    private(set) var inserted = IndexSet()

    /// `nil` when much changed.
    init?<ID: Hashable>(from old: [ID], to new: [ID]) {
        let shorter = min(old.count, new.count)
        let start = (0..<shorter).first { old[$0] != new[$0] } ?? shorter
        let end = (0..<shorter - start).first { old[old.count - 1 - $0] != new[new.count - 1 - $0] } ?? shorter - start
        guard max(old.count, new.count) - start - end < Self.longest else { return nil }
        let difference = new[start..<new.count - end].difference(from: old[start..<old.count - end])
        guard difference.count <= Self.most else { return nil }
        for change in difference {
            switch change {
            case .remove(let offset, _, _): removed.insert(start + offset)
            case .insert(let offset, _, _): inserted.insert(start + offset)
            }
        }
    }

    /// Has the row that was at `row` removed and inserted again where it stays.
    func renewing(_ row: Int) -> RowChange {
        guard !removed.contains(row) else { return self }
        var place = row - removed.count(in: 0..<row)
        for index in inserted where index <= place { place += 1 }
        var renewed = self
        renewed.removed.insert(row)
        renewed.inserted.insert(place)
        return renewed
    }

    /// The rows that stay, where they will be, whose heights changed.
    func resized(from old: [CGFloat], to new: [CGFloat]) -> IndexSet {
        let stayed = old.indices.lazy.filter { !removed.contains($0) }
        let staying = new.indices.lazy.filter { !inserted.contains($0) }
        return IndexSet(zip(stayed, staying).filter { old[$0] != new[$1] }.map(\.1))
    }
}

/// Clicking a row never takes the keyboard from the composer. A row that moves is picked up by
/// the table itself, not by a dragging session: held or pulled, a picture of it shrinks a little
/// and floats under the pointer, over everything in the window, the rows it passes slide out of
/// its way, and let go it slides into its place and grows back. Let go where it was held, it is
/// clicked.
private final class RecycledTable: NSTableView {
    /// Without it AppKit guesses the heights of rows out of sight, and the rows in sight lie off by
    /// as much once others come or go above them.
    static let measuresEveryRow: Void = UserDefaults.standard.register(defaults: ["NSTableViewCanEstimateRowHeights": false])

    /// The rows of one group are dragged among each other.
    var dragGroup: (Int) -> AnyHashable? = { _ in nil }
    var clicked: (Int) -> Void = { _ in }
    /// The row at `from` was let go where `index` is in the list without it.
    var dropped: (_ from: Int, _ index: Int) -> Void = { _, _ in }
    /// The row the pointer is on, or none. A click puts its card away until the pointer comes to
    /// another row.
    var pointed: (Int?) -> Void = { _ in }
    private var pointedRow: Int?
    /// What a lifted row lies on: its light, on the colour its list lies on.
    var light = (inset: NSEdgeInsetsZero, radius: CGFloat(0), color: NSColor.clear)
    private var pressed = false
    private var pulled = false
    private var hold: Timer?
    private var lift: RowLift?

    /// Whether other rows came since it was last laid out. Until it is, its rows get new cells
    /// rather than ones left over, so that none shows what another row's was in the middle of.
    var changedSinceDrawn = false

    override func layout() {
        super.layout()
        if changedSinceDrawn { followPointer() }
        changedSinceDrawn = false
        for row in rowsUnderPointer { cell(row)?.hadPointer = true }
    }

    private var follower: Any?
    /// The list changed under a press on a row that moves, which is still held.
    private var lostPress = false

    /// SwiftUI lights a row made under the pointer. While a button is held or a menu is open AppKit
    /// may not tell the row of it, nor then that the pointer left. So the table does, until the pointer
    /// moves with no button held.
    private func followPointer() {
        guard follower == nil else { return }
        follower = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged, .mouseMoved]) { [weak self] event in
            self?.pointerMoved()
            return event
        }
    }

    private func stopFollowing() {
        lostPress = false
        guard let follower else { return }
        NSEvent.removeMonitor(follower)
        self.follower = nil
    }

    fileprivate func pointerMoved() {
        guard follower != nil else { return }
        lightRows()
        if NSEvent.pressedMouseButtons == 0 { stopFollowing() }
    }

    /// Puts out the rows the pointer isn't on. The one it came to is lit only after a press on a row
    /// that moves, as a drag from elsewhere lights none.
    private func lightRows() {
        guard let window else { return }
        let location = window.mouseLocationOutsideOfEventStream
        let point = convert(location, from: nil)
        let pointed = visibleRect.contains(point) ? row(at: point) : -1
        guard let event = NSEvent.mouseEvent(
            with: .mouseMoved, location: location, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0
        ) else { return }
        enumerateAvailableRowViews { _, row in
            guard row != pointed else { return }
            cell(row)?.pointer(isOn: false, event)
        }
        guard lostPress, pointed >= 0 else { return }
        cell(pointed)?.pointer(isOn: true, event)
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil { stopFollowing() }
    }

    private func cell(_ row: Int) -> PointerCell? {
        view(atColumn: 0, row: row, makeIfNecessary: false) as? PointerCell
    }

    override var acceptsFirstResponder: Bool { false }

    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool { true }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        let row = row(at: convert(event.locationInWindow, from: nil))
        point(at: row >= 0 && !DropdownBackdrop.covers(self, at: event) ? row : nil)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        point(at: nil)
    }

    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        forgetPointer()
    }

    /// Whether it is drawn and nothing holds on to its rows: no press, no lifted row, no open menu.
    var isAtRest: Bool {
        guard window != nil, !isHiddenOrHasHiddenAncestor, !changedSinceDrawn else { return false }
        return !pressed && lift == nil && NSEvent.pressedMouseButtons == 0 && RunLoop.main.currentMode != .eventTracking
    }

    /// The rows the pointer is on or was on since they got their views.
    var rowsPointerWasOn: Set<Int> {
        var rows = rowsUnderPointer
        enumerateAvailableRowViews { _, row in
            if cell(row)?.hadPointer == true { rows.insert(row) }
        }
        return rows
    }

    /// The row the pointer is on, and the one it was on as last heard.
    private var rowsUnderPointer: Set<Int> {
        guard let window else { return [] }
        let point = convert(window.mouseLocationOutsideOfEventStream, from: nil)
        let pointedNow = visibleRect.contains(point) ? row(at: point) : -1
        return Set([pointedNow, pointedRow ?? -1].filter { $0 >= 0 && $0 < numberOfRows })
    }

    private func point(at row: Int?) {
        guard row != pointedRow else { return }
        pointedRow = row
        pointed(row)
    }

    /// Puts the card away, for rows that are no longer where they were.
    func forgetPointer() {
        pointedRow = nil
        pointed(nil)
    }

    /// Follows the pointer itself while a row that moves is pressed.
    override func mouseDown(with event: NSEvent) {
        pointed(nil)
        guard lift == nil else { return }
        let start = convert(event.locationInWindow, from: nil)
        let row = row(at: start)
        guard row >= 0, dragGroup(row) != nil, let window else {
            super.mouseDown(with: event)
            return
        }
        pressed = true
        pulled = false
        let hold = Timer(timeInterval: 0.2, repeats: false) { [weak self] _ in self?.pickUp(row, at: start) }
        RunLoop.main.add(hold, forMode: .common)
        self.hold = hold
        window.trackEvents(matching: [.leftMouseDragged, .leftMouseUp], timeout: NSEvent.foreverDuration, mode: .eventTracking) { [self] event, stop in
            guard pressed, let event, event.type == .leftMouseDragged else {
                stop.pointee = true
                if event?.type == .leftMouseDragged { pointerMoved() }
                release(row)
                return
            }
            let point = convert(event.locationInWindow, from: nil)
            if !pulled {
                guard hypot(point.x - start.x, point.y - start.y) >= 3 else { return }
                pulled = true
                pickUp(row, at: start)
            }
            lift?.follow(event.locationInWindow)
        }
    }

    private func pickUp(_ row: Int, at start: NSPoint) {
        guard pressed, lift == nil else { return }
        hold?.invalidate()
        hold = nil
        lift = RowLift(table: self, row: row, grip: start, light: light, group: dragGroup)
    }

    private func release(_ row: Int) {
        guard pressed else { return }
        pressed = false
        hold?.invalidate()
        hold = nil
        guard let lift else {
            clicked(row)
            return
        }
        lift.drop { [weak self] from, index in
            self?.lift = nil
            self?.dropped(from, index)
        }
        if !pulled { clicked(row) }
    }

    /// Puts the rows back where they are laid out, for when the list changes under a lift.
    func cancelLift() {
        if pressed { lostPress = true }
        pressed = false
        hold?.invalidate()
        hold = nil
        lift?.cancel()
        lift = nil
    }
}

/// A row on its way: where it was picked up, where it floats, and where it would land. A picture
/// of its cell is `Lifted` over the window, so that it goes wherever the pointer does, as every
/// list's lifted item does. The cell itself stays in the table, hidden, and the other rows move
/// with transforms only, so the table's layout stays as it was until it lands.
private final class RowLift {
    private let table: NSTableView
    private let from: Int
    /// How far below the row's top it was picked up.
    private let grip: CGFloat
    /// Every row as it is laid out, and where each lies down the table.
    private let rects: [CGRect]
    private let spans: [ClosedRange<CGFloat>]
    /// Where it can land, in the list without it.
    private let landings: ClosedRange<Int>
    private var index: Int
    private let cell: NSView
    /// The cell's frame in its row.
    private let cellFrame: CGRect
    private let copy: Lifted
    /// Where the pointer is from the copy's origin, in the window.
    private let offset: CGPoint

    init?(
        table: NSTableView, row: Int, grip: NSPoint, light shape: (inset: NSEdgeInsets, radius: CGFloat, color: NSColor), group: (Int) -> AnyHashable?
    ) {
        guard let window = table.window, let rowView = table.rowView(atRow: row, makeIfNecessary: false),
              let cell = rowView.view(atColumn: 0) as? NSView, let picture = Self.picture(of: cell)
        else { return nil }
        let frame = cell.convert(cell.bounds, to: nil)
        let inset = EdgeInsets(top: shape.inset.top, leading: shape.inset.left, bottom: shape.inset.bottom, trailing: shape.inset.right)
        guard let copy = Lifted(picture, at: frame, in: window, light: ReorderLight(radius: shape.radius, inset: inset), color: shape.color) else { return nil }
        self.table = table
        self.cell = cell
        self.copy = copy
        cellFrame = cell.frame
        from = row
        index = row
        rects = (0..<table.numberOfRows).map(table.rect(ofRow:))
        spans = rects.map { $0.minY...$0.maxY }
        self.grip = grip.y - rects[row].minY
        let others = rects.indices.filter { $0 != row && group($0) == group(row) }.map { $0 > row ? $0 - 1 : $0 }
        landings = (others.first ?? row)...(others.last.map { $0 + 1 } ?? row)
        let pointer = table.convert(grip, to: nil)
        offset = CGPoint(x: pointer.x - frame.minX, y: pointer.y - frame.minY)
        cell.isHidden = true
    }

    /// The cell as it is drawn right now.
    private static func picture(of cell: NSView) -> NSView? {
        guard let rep = cell.bitmapImageRepForCachingDisplay(in: cell.bounds) else { return nil }
        cell.cacheDisplay(in: cell.bounds, to: rep)
        let picture = NSView()
        picture.layer = CALayer()
        picture.wantsLayer = true
        picture.layer?.contents = rep.cgImage
        picture.layer?.contentsGravity = .resize
        return picture
    }

    /// Floats the row under the pointer, at `location` in the window, and parts the rows where it
    /// would land.
    func follow(_ location: NSPoint) {
        copy.move(to: CGPoint(x: location.x - offset.x, y: location.y - offset.y))
        let center = table.convert(location, from: nil).y - grip + rects[from].height / 2
        let landing = index
        index = ReorderSlot.nearest(to: center, from: from, spans: spans, current: index, among: landings)
        guard landing != index else { return }
        table.enumerateAvailableRowViews { [self] rowView, row in
            guard row != from, let layer = rowView.layer else { return }
            animate(layer, "transform", to: NSValue(caTransform3D: CATransform3DMakeTranslation(0, shift(row), 0)), duration: 0.2)
        }
    }

    /// How far the row is slid out of the way, with the gap where it is.
    private func shift(_ row: Int) -> CGFloat {
        let height = rects[from].height
        return row > from && row <= index ? -height : row < from && row >= index ? height : 0
    }

    /// Slides the row into its place, grows it back and puts out its light, then says where it
    /// landed.
    func drop(_ landed: @escaping (_ from: Int, _ index: Int) -> Void) {
        let top = ReorderSlot.start(of: index, from: from, spans: spans)
        let place = table.convert(cellFrame.offsetBy(dx: rects[from].minX, dy: top), to: nil)
        copy.land(at: place.origin) { [self] in
            cancel()
            landed(from, index)
        }
    }

    /// Shows the row in its place again and puts every row where it is laid out.
    func cancel() {
        cell.isHidden = false
        copy.remove()
        table.enumerateAvailableRowViews { rowView, _ in
            guard let layer = rowView.layer else { return }
            layer.removeAllAnimations()
            layer.transform = CATransform3DIdentity
        }
    }

    /// Eases the layer's `keyPath` to `value` from wherever it is on screen.
    private func animate(_ layer: CALayer, _ keyPath: String, to value: Any, duration: CFTimeInterval) {
        let animation = CABasicAnimation(keyPath: keyPath)
        animation.fromValue = (layer.presentation() ?? layer).value(forKeyPath: keyPath)
        animation.toValue = value
        animation.duration = duration
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.setValue(value, forKeyPath: keyPath)
        layer.add(animation, forKey: keyPath)
    }
}

/// Fades its rows out at an edge with more of them behind it.
private final class FadingScrollView: NSScrollView {
    private let fade = EdgeFade()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.mask = fade
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Told how far there is to scroll above and below, and how tall a screen of rows is.
    var scrolled: (_ above: CGFloat, _ below: CGFloat, _ screen: CGFloat) -> Void = { _, _, _ in }

    override func layout() {
        super.layout()
        updateFade()
    }

    override func reflectScrolledClipView(_ clip: NSClipView) {
        super.reflectScrolledClipView(clip)
        updateFade()
    }

    private func updateFade() {
        let visible = contentView.bounds
        let above = visible.minY + contentInsets.top
        let below = (documentView?.frame.height ?? 0) + contentInsets.bottom - visible.maxY
        fade.update(frame: bounds, above: above, below: below)
        scrolled(above, below, visible.height - contentInsets.top - contentInsets.bottom)
    }
}

/// Knows whether the pointer was ever on it, as its row may show what the pointer brought up.
class PointerCell: NSView {
    fileprivate(set) var hadPointer = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect, .enabledDuringMouseDrag], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func mouseEntered(with event: NSEvent) { hadPointer = true }

    /// Told by the table while AppKit doesn't.
    fileprivate func pointer(isOn: Bool, _ event: NSEvent) {
        if isOn { hadPointer = true }
    }

    /// Not passed on: the table would take it for the pointer leaving the list.
    override func mouseExited(with event: NSEvent) {
        (enclosingScrollView?.documentView as? RecycledTable)?.pointerMoved()
    }
}

final class RecycledCell<Content: View>: PointerCell {
    let host: NSHostingView<Content>

    init(_ content: Content) {
        host = UncoveredHostingView(rootView: content)
        host.sizingOptions = []
        host.safeAreaRegions = []
        super.init(frame: .zero)
        addSubview(host)
    }

    private var toldPointerIsOn: Bool?

    override fileprivate func pointer(isOn: Bool, _ event: NSEvent) {
        super.pointer(isOn: isOn, event)
        guard isOn != toldPointerIsOn else {
            if isOn { host.mouseMoved(with: event) }
            return
        }
        toldPointerIsOn = isOn
        if isOn { host.mouseEntered(with: event) } else { host.mouseExited(with: event) }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layout() {
        super.layout()
        host.frame = bounds
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? {
        indices.contains(index) ? self[index] : nil
    }
}
#endif
