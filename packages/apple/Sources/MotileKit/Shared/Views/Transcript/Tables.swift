#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension NSAttributedString.Key {
    /// The paragraph keeps the place of a table; the value is its `TableContent`.
    static let motileTable = NSAttributedString.Key("motile.table")
}

/// A table of a reply. Its columns share the width it has as an automatic table's do: each is
/// never narrower than its widest word and never wider than its widest cell on one line. When even
/// their widest words don't fit, each column gets its widest cell up to a limit past which it
/// wraps, and the table scrolls sideways. It is drawn over a line of the text as tall as it is.
final class TableContent: NSObject {
    static let scrollingColumn = scaled(240)
    static let minColumn: CGFloat = 44
    static let sidePadding: CGFloat = 10
    static let rowPadding: CGFloat = 7

    struct Layout {
        let columnWidths: [CGFloat]
        let rowHeights: [CGFloat]
        let size: CGSize
    }

    let cells: [[NSAttributedString]]
    let headers: Int
    /// Where each cell is in the text the core sent.
    let sources: [[NSRange]]
    /// The cell of the current match that finding in the thread found, if it is in this table.
    let currentCell: (row: Int, column: Int)?
    /// The table as it is copied: its rows as lines, its cells apart by tabs.
    let words: String
    /// Where its cells were in the reply's text.
    var source = NSRange(location: 0, length: 0)
    private let least: [CGFloat]
    private let most: [CGFloat]
    private let lock = NSLock()
    /// Its layouts at the widths it was last laid out in: a bubble measures it at one and shows it at another.
    private var laidOut: [CGFloat: Layout] = [:]

    convenience init(cells: [[NSAttributedString]], headers: Int, sources: [[NSRange]]) {
        let columns = cells.map(\.count).max() ?? 0
        let room = 2 * Self.sidePadding + 1
        var least = [CGFloat](repeating: Self.minColumn, count: columns)
        var most = [CGFloat](repeating: Self.minColumn, count: columns)
        for row in cells {
            for (column, cell) in row.enumerated() {
                least[column] = max(least[column], ceil(Self.widestWord(of: cell)) + room)
                most[column] = max(most[column], least[column], ceil(Self.lineWidth(of: cell)) + room)
            }
        }
        self.init(cells: cells, headers: headers, sources: sources, least: least, most: most, currentCell: nil)
    }

    private init(
        cells: [[NSAttributedString]], headers: Int, sources: [[NSRange]], least: [CGFloat], most: [CGFloat],
        currentCell: (row: Int, column: Int)?
    ) {
        self.cells = cells
        self.headers = headers
        self.sources = sources
        self.least = least
        self.most = most
        self.currentCell = currentCell
        words = cells.map { $0.map(\.withSkillNames).joined(separator: "\t") }.joined(separator: "\n")
    }

    /// The table laid out in `width`: wider than it when its columns' widest words don't fit.
    func layout(width: CGFloat) -> Layout {
        lock.lock()
        let kept = laidOut[width]
        lock.unlock()
        if let kept { return kept }
        let widths = Self.columnWidths(least: least, most: most, width: width)
        let heights = cells.map { row in
            let tallest = row.enumerated().map { column, cell in
                TableMeasure.height(of: cell, width: widths[column] - 2 * Self.sidePadding)
            }.max() ?? 0
            return ceil(tallest) + 2 * Self.rowPadding + 1
        }
        let layout = Layout(columnWidths: widths, rowHeights: heights, size: CGSize(width: widths.reduce(0, +), height: heights.reduce(0, +)))
        lock.lock()
        if laidOut.count > 1 { laidOut.removeAll() }
        laidOut[width] = layout
        lock.unlock()
        return layout
    }

    /// The columns' widths in `width`, given each one's least and most: as wide as their widest
    /// cells while those fit, sharing what is left over their widest words while those do, and
    /// otherwise each its widest cell up to the scrolling column, never under its widest word.
    static func columnWidths(least: [CGFloat], most: [CGFloat], width: CGFloat) -> [CGFloat] {
        let sumMost = most.reduce(0, +)
        let sumLeast = least.reduce(0, +)
        if sumMost <= width { return most }
        guard sumLeast > width else {
            // The most of some column is over its least, or all of them would have fit.
            let spread = zip(most, least).map { $0 - $1 }.reduce(0, +)
            return zip(least, most).map { $0 + (width - sumLeast) * ($1 - $0) / spread }
        }
        let widest = scrollingColumn + 2 * sidePadding + 1
        return zip(least, most).map { max($0, min($1, widest)) }
    }

    /// The table with what finding in the thread found in its cells set off, each match a range of
    /// the text the core sent.
    func marked(_ found: [(range: NSRange, current: Bool)]) -> TableContent {
        let marked = cells.map { $0.map { NSMutableAttributedString(attributedString: $0) } }
        var current: (row: Int, column: Int)?
        for (range, isCurrent) in found {
            for (row, cells) in sources.enumerated() {
                for (column, cell) in cells.enumerated() where NSLocationInRange(range.location, cell) {
                    let text = marked[row][column]
                    let start = range.location - cell.location
                    let shown = NSRange(location: start, length: min(range.length, text.length - start))
                    guard shown.length > 0 else { continue }
                    Typesetter.markFound(shown, current: isCurrent, in: text)
                    if isCurrent { current = (row, column) }
                }
            }
        }
        let table = TableContent(cells: marked, headers: headers, sources: sources, least: least, most: most, currentCell: current)
        table.source = source
        // What was found is only coloured, so the table lays out as it did.
        lock.lock()
        table.laidOut = laidOut
        lock.unlock()
        return table
    }

    // The same table typeset again is equal, so streamed text keeps the layout before it.
    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? TableContent else { return false }
        return other.cells == cells && other.headers == headers
    }

    override var hash: Int { words.hashValue }

    private static func lineWidth(of cell: NSAttributedString) -> CGFloat {
        cell.bounds(width: .greatestFiniteMagnitude).width
    }

    /// The widest run of the cell between spaces, which no line may break.
    private static func widestWord(of cell: NSAttributedString) -> CGFloat {
        let string = cell.string as NSString
        var widest: CGFloat = 0
        var start: Int?
        for index in 0...string.length {
            let breaks = index == string.length || Self.breaksLine(string.character(at: index))
            if !breaks, start == nil { start = index }
            guard breaks, let from = start else { continue }
            widest = max(widest, lineWidth(of: cell.attributedSubstring(from: NSRange(location: from, length: index - from))))
            start = nil
        }
        return widest
    }

    private static func breaksLine(_ unit: unichar) -> Bool {
        unit == 0x20 || unit == 0x09 || unit == 0x0A || unit == 0x2028 || unit == 0x200B
    }
}

/// Says how tall a table's cell is, as the table draws it, with a text system of its own on each
/// thread: a row's text system asks while it lays out the table's line, and the main thread never
/// waits while rows are prepared in the background.
private enum TableMeasure {
    private static let key = "motile.tableMeasure"

    static func height(of text: NSAttributedString, width: CGFloat) -> CGFloat {
        guard text.length > 0 else { return 0 }
        let system = Thread.current.threadDictionary[key] as? TextSystem ?? {
            let system = TextSystem()
            #if os(macOS)
            system.layout.backgroundLayoutEnabled = false
            #endif
            Thread.current.threadDictionary[key] = system
            return system
        }()
        system.storage.setAttributedString(text)
        return system.height(forWidth: width)
    }
}

/// Takes the cells of the tables out of a reply's text and leaves one line for each table.
struct TableSetter {
    private struct Cell {
        let row: Int
        let column: Int
        let range: NSRange
        let header: Bool
    }

    private var tables: [Int: [Cell]] = [:]

    /// How far the text after the tables set so far moves once a place stands for each, on a line of its own.
    var shift: Int {
        tables.values.reduce(0) { $0 + 2 - $1.reduce(0) { $0 + $1.range.length } }
    }

    mutating func set(_ para: JSON, style: NSMutableParagraphStyle) {
        let range = NSRange(location: para.int("start"), length: para.int("len"))
        let cell = Cell(row: para.int("row"), column: para.int("column"), range: range, header: para.bool("header"))
        tables[para.int("table"), default: []].append(cell)
    }

    func finished(_ text: NSMutableAttributedString, paras: [JSON]) -> NSAttributedString {
        // The last table first, so that the places of the ones before it stay as they are.
        for cells in tables.values.sorted(by: { ($0.first?.range.location ?? 0) > ($1.first?.range.location ?? 0) }) {
            guard let first = cells.first, let last = cells.last, NSMaxRange(last.range) <= text.length else { continue }
            let rows = (cells.map(\.row).max() ?? 0) + 1
            let columns = (cells.map(\.column).max() ?? 0) + 1
            var grid = [[NSAttributedString]](repeating: [NSAttributedString](repeating: NSAttributedString(), count: columns), count: rows)
            var sources = [[NSRange]](repeating: [NSRange](repeating: NSRange(location: NSNotFound, length: 0), count: columns), count: rows)
            for cell in cells {
                grid[cell.row][cell.column] = Self.trimmed(text.attributedSubstring(from: cell.range))
                sources[cell.row][cell.column] = NSRange(location: cell.range.location, length: grid[cell.row][cell.column].length)
            }
            let table = TableContent(cells: grid, headers: Set(cells.filter(\.header).map(\.row)).count, sources: sources)
            let whole = NSRange(location: first.range.location, length: NSMaxRange(last.range) - first.range.location)
            table.source = whole
            let endsLine = (text.string as NSString).substring(with: whole).hasSuffix("\n")
            // The room a list or a quote above leaves is above the table, not in its first cell.
            let style = NSMutableParagraphStyle()
            style.paragraphSpacingBefore = (text.attribute(.paragraphStyle, at: first.range.location, effectiveRange: nil) as? NSParagraphStyle)?.paragraphSpacingBefore ?? 0
            let place = NSAttributedString(
                string: endsLine ? "\u{200B}\n" : "\u{200B}",
                attributes: [.paragraphStyle: style, .font: Theme.smallFont, .motileTable: table])
            text.replaceCharacters(in: whole, with: place)
        }
        return text
    }

    private static func trimmed(_ cell: NSAttributedString) -> NSAttributedString {
        let ends = cell.string.hasSuffix("\n") ? 1 : 0
        let result = NSMutableAttributedString(attributedString: cell.attributedSubstring(from: NSRange(location: 0, length: cell.length - ends)))
        result.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: result.length)) { value, range, _ in
            guard let style = (value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle, style.paragraphSpacingBefore != 0 else { return }
            style.paragraphSpacingBefore = 0
            result.addAttribute(.paragraphStyle, value: style, range: range)
        }
        return result
    }

    static func words(of text: NSAttributedString) -> String {
        let result = NSMutableString(string: text.string)
        var places: [(NSRange, String)] = []
        text.enumerateAttribute(.motileTable, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            guard let table = value as? TableContent else { return }
            let endsLine = (text.string as NSString).substring(with: range).hasSuffix("\n")
            places.append((range, table.words + (endsLine ? "\n" : "")))
        }
        for (range, words) in places.reversed() { result.replaceCharacters(in: range, with: words) }
        return result as String
    }
}

/// A table of a reply, over the line of the text that keeps its place. It scrolls sideways when it
/// is wider than the text, fading out at a side with more past it.
final class TableView: FlippedView {
    private let scroll = SidewaysScrollView()
    private let grid = Grid()
    /// Opens a link or a chip pressed in a cell.
    var onLink: ((URL) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(scroll)
        scroll.fadesSides = true
        menuActions = { [weak self] in
            guard let table = self?.grid.table else { return [] }
            return [MenuAction(title: "Copy Table", symbol: .copy) { Platform.copy(table.words) }]
        }
        #if os(macOS)
        grid.menuActions = menuActions
        #endif
        grid.onPress = { [weak self] point in
            guard let url = self?.grid.link(at: point) else { return }
            self?.onLink?(url)
        }
        grid.pointer = .hand
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Puts a table view over every place a table has in `text`, reusing the ones there are.
    static func place(_ boxes: [(frame: CGRect, table: TableContent)], in text: RowTextView, reusing views: [TableView]) -> [TableView] {
        var views = views
        while views.count < boxes.count {
            let view = TableView()
            view.onLink = { [weak text] url in text?.open(url) }
            text.addSubview(view)
            views.append(view)
        }
        for (index, view) in views.enumerated() {
            view.isHidden = index >= boxes.count
            guard index < boxes.count else { continue }
            view.frame = boxes[index].frame
            view.show(boxes[index].table)
        }
        return views
    }

    private func show(_ table: TableContent) {
        let layout = table.layout(width: bounds.width)
        scroll.frame = bounds
        let header = table.cells.first?.map(\.string)
        if let shown = grid.table, shown.cells.first?.map(\.string) != header { scroll.rewind() }
        scroll.setContent(grid, size: layout.size)
        guard grid.table !== table || grid.layout?.size != layout.size else { return }
        grid.table = table
        grid.layout = layout
        grid.redraw()
        reveal(table.currentCell, in: layout)
    }

    /// Scrolls the cell of the current match into sight, clear of the fades.
    private func reveal(_ cell: (row: Int, column: Int)?, in layout: Layout) {
        guard let cell, cell.column < layout.columnWidths.count else { return }
        let start = layout.columnWidths[..<cell.column].reduce(0, +)
        scroll.reveal((start - SideFade.length)...(start + layout.columnWidths[cell.column] + SideFade.length))
    }

    typealias Layout = TableContent.Layout

    private final class Grid: FlippedView {
        var table: TableContent?
        var layout: Layout?
        private let text = TextSystem()

        override func takesPress(at point: CGPoint) -> Bool {
            link(at: point) != nil
        }

        override func draw(_ rect: CGRect) {
            guard let table, let layout else { return }
            var y: CGFloat = 0
            for (row, cells) in table.cells.enumerated() {
                let height = layout.rowHeights[row]
                defer { y += height }
                guard y + height >= rect.minY, y <= rect.maxY else { continue }
                var x: CGFloat = 0
                for (column, cell) in cells.enumerated() {
                    let width = layout.columnWidths[column]
                    defer { x += width }
                    guard x + width >= rect.minX, x <= rect.maxX else { continue }
                    draw(cell, in: Self.box(x: x, y: y, width: width, height: height))
                }
                Theme.border.setFill()
                CGRect(x: 0, y: y + height - 1, width: layout.size.width, height: 1).fillCurrent()
            }
        }

        /// The link or the chip's link under the point, if any.
        func link(at point: CGPoint) -> URL? {
            guard let table, let layout else { return nil }
            var y: CGFloat = 0
            for (row, height) in layout.rowHeights.enumerated() {
                defer { y += height }
                guard point.y >= y, point.y < y + height, row < table.cells.count else { continue }
                var x: CGFloat = 0
                for (column, width) in layout.columnWidths.enumerated() {
                    defer { x += width }
                    guard point.x >= x, point.x < x + width, column < table.cells[row].count else { continue }
                    return link(in: table.cells[row][column], box: Self.box(x: x, y: y, width: width, height: height), at: point)
                }
            }
            return nil
        }

        private func link(in cell: NSAttributedString, box: CGRect, at point: CGPoint) -> URL? {
            guard cell.length > 0 else { return nil }
            text.storage.setAttributedString(cell)
            _ = text.height(forWidth: box.width)
            let inside = CGPoint(x: point.x - box.minX + text.container.lineFragmentPadding, y: point.y - box.minY)
            let glyph = text.layout.glyphIndex(for: inside, in: text.container)
            let drawn = text.layout.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: text.container)
            guard glyph < text.layout.numberOfGlyphs, drawn.contains(inside) else { return nil }
            let index = text.layout.characterIndexForGlyph(at: glyph)
            let link = cell.attribute(.motileChipLink, at: index, effectiveRange: nil) ?? cell.attribute(.link, at: index, effectiveRange: nil)
            return link as? URL ?? (link as? String).flatMap(URL.init(string:))
        }

        private static func box(x: CGFloat, y: CGFloat, width: CGFloat, height: CGFloat) -> CGRect {
            CGRect(
                x: x + TableContent.sidePadding, y: y + TableContent.rowPadding,
                width: width - 2 * TableContent.sidePadding, height: height - 2 * TableContent.rowPadding)
        }

        /// Through the transcript's text system, which draws inline code on its box.
        private func draw(_ cell: NSAttributedString, in box: CGRect) {
            guard cell.length > 0 else { return }
            text.storage.setAttributedString(cell)
            _ = text.height(forWidth: box.width)
            let glyphs = text.layout.glyphRange(for: text.container)
            let origin = CGPoint(x: box.minX - text.container.lineFragmentPadding, y: box.minY)
            text.layout.drawBackground(forGlyphRange: glyphs, at: origin)
            text.layout.drawGlyphs(forGlyphRange: glyphs, at: origin)
        }
    }
}
