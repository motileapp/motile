import CoreGraphics
import CoreText
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A terminal laid out for drawing: its history and screen one line under the other, a cell for
/// each character, and what of it is selected. The Mac's and iOS's views draw it alike.
final class TerminalSheet {
    struct Cell: Comparable {
        let line: Int
        let col: Int

        static func < (lhs: Cell, rhs: Cell) -> Bool {
            (lhs.line, lhs.col) < (rhs.line, rhs.col)
        }
    }

    static let fontSizes: ClosedRange<CGFloat> = 8...20
    /// The room around the lines.
    static let inset: CGFloat = 8

    var screen = TerminalScreen()
    /// From where the selection started to where it reaches, either way round.
    var selection: (from: Cell, to: Cell)?
    /// The view has the keyboard, which the cursor shows by being filled.
    var focused = false
    private(set) var fontSize: CGFloat
    private var glyphs: TerminalGlyphs
    var cell: CGSize { glyphs.cell }

    init(fontSize: CGFloat) {
        self.fontSize = Self.allowed(fontSize)
        glyphs = TerminalGlyphs(size: self.fontSize)
    }

    private static func allowed(_ size: CGFloat) -> CGFloat {
        min(max(size, fontSizes.lowerBound), fontSizes.upperBound).rounded()
    }

    /// Changes the size of the text. `true` when it changed.
    @discardableResult
    func setFontSize(_ size: CGFloat) -> Bool {
        let size = Self.allowed(size)
        guard size != fontSize else { return false }
        fontSize = size
        glyphs = TerminalGlyphs(size: size)
        return true
    }

    /// The columns and rows that fit in a view of the size.
    func grid(for size: CGSize) -> (cols: Int, rows: Int) {
        let cols = Int((size.width - 2 * Self.inset) / cell.width)
        let rows = Int((size.height - 2 * Self.inset) / cell.height)
        return (max(cols, 2), max(rows, 1))
    }

    /// How tall all the lines are, with the room around them.
    var contentHeight: CGFloat {
        2 * Self.inset + CGFloat(screen.lineCount) * cell.height
    }

    /// How tall the lines are in a view `viewport` high. Scrolled to the bottom, the screen starts
    /// at the view's top and what is left of a row goes under it, so no history shows above the
    /// screen, as after `clear`.
    func height(in viewport: CGFloat) -> CGFloat {
        max(contentHeight, top(ofLine: screen.shownHistory) - Self.inset + viewport)
    }

    func top(ofLine line: Int) -> CGFloat {
        Self.inset + CGFloat(line) * cell.height
    }

    /// The cell under a point, the nearest one when it is outside the lines.
    func cell(at point: CGPoint) -> Cell {
        let line = Int(floor((point.y - Self.inset) / cell.height))
        let col = Int(((point.x - Self.inset) / cell.width).rounded())
        return Cell(line: min(max(line, 0), max(screen.lineCount - 1, 0)), col: min(max(col, 0), max(screen.cols, 1)))
    }

    /// The cell of the screen under a point, as a program that takes the pointer counts them.
    func screenCell(at point: CGPoint) -> (row: Int, col: Int) {
        let cell = cell(at: point)
        return (max(0, cell.line - screen.shownHistory), min(cell.col, max(screen.cols - 1, 0)))
    }

    // MARK: Selecting

    private var ordered: (from: Cell, to: Cell)? {
        guard let selection, selection.from != selection.to else { return nil }
        return selection.from < selection.to ? selection : (selection.to, selection.from)
    }

    var hasSelection: Bool { ordered != nil }

    /// What is selected, a line to a row, with the rows a line wrapped into joined.
    var selectedText: String {
        guard let (from, to) = ordered else { return "" }
        var text = ""
        for index in from.line...to.line {
            let line = screen.line(index)
            let start = index == from.line ? from.col : 0
            let end = index == to.line ? to.col : .max
            var part = line.text(from: start, to: end)
            if !line.wrapped || index == to.line {
                while part.hasSuffix(" ") { part.removeLast() }
            }
            text += part
            if index < to.line, !line.wrapped { text += "\n" }
        }
        return text
    }

    /// Selects all the lines.
    func selectAll() {
        let last = max(screen.lineCount - 1, 0)
        selection = (Cell(line: 0, col: 0), Cell(line: last, col: screen.cols))
    }

    /// Selects the word at the cell: what isn't a blank around it.
    func selectWord(at cell: Cell) {
        let characters = Array(screen.line(cell.line).text())
        guard cell.col < characters.count, characters[cell.col] != " " else { return }
        var start = cell.col
        var end = cell.col + 1
        while start > 0, characters[start - 1] != " " { start -= 1 }
        while end < characters.count, characters[end] != " " { end += 1 }
        selection = (Cell(line: cell.line, col: start), Cell(line: cell.line, col: end))
    }

    // MARK: Drawing

    /// Draws the lines in `rect`, in a flipped context.
    func draw(_ rect: CGRect, in context: CGContext) {
        guard screen.lineCount > 0 else { return }
        let first = max(0, Int(floor((rect.minY - Self.inset) / cell.height)))
        let last = min(screen.lineCount - 1, Int(floor((rect.maxY - Self.inset) / cell.height)))
        guard first <= last else { return }
        let palette = TerminalPalette()
        for index in first...last {
            draw(line: index, y: top(ofLine: index), palette: palette, in: context)
        }
    }

    private func draw(line index: Int, y: CGFloat, palette: TerminalPalette, in context: CGContext) {
        let line = screen.line(index)
        for run in line.runs {
            let (_, background) = palette.colors(of: run)
            guard let background else { continue }
            context.setFillColor(background)
            context.fill(CGRect(x: x(of: run.col), y: y, width: CGFloat(run.width) * cell.width, height: cell.height))
        }
        if let (from, to) = ordered, from.line <= index, index <= to.line {
            let start = index == from.line ? from.col : 0
            let end = index == to.line ? to.col : screen.cols
            context.setFillColor(Theme.terminalSelection.drawn.cgColor)
            context.fill(CGRect(x: x(of: start), y: y, width: CGFloat(max(end - start, 0)) * cell.width, height: cell.height))
        }
        for run in line.runs {
            let (foreground, _) = palette.colors(of: run)
            draw(run.text, from: run.col, wide: run.wide, style: run.style, color: foreground, y: y, in: context)
        }
        guard index == screen.cursorLine, screen.cursor.shape != .hidden else { return }
        drawCursor(on: line, y: y, palette: palette, in: context)
    }

    private func x(of col: Int) -> CGFloat {
        Self.inset + CGFloat(col) * cell.width
    }

    /// Draws text from a column. Text that isn't plain ASCII is drawn a character at a time, so
    /// that what another font draws still keeps to its cells.
    private func draw(_ text: String, from col: Int, wide: Bool, style: UInt8, color: CGColor, y: CGFloat, in context: CGContext) {
        let has = { (flag: UInt8) in style & flag != 0 }
        let index = (has(TerminalLine.Run.bold) ? 1 : 0) + (has(TerminalLine.Run.italic) ? 2 : 0)
        let underlined = has(TerminalLine.Run.underline)
        let face = glyphs.faces[index]
        let baseline = y + face.baseline
        func typeset(_ part: String, _ at: Int) {
            var attributes: [NSAttributedString.Key: Any] = [NSAttributedString.Key(kCTForegroundColorAttributeName as String): color]
            if underlined { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            context.textPosition = CGPoint(x: x(of: at), y: baseline)
            CTLineDraw(TerminalGlyphs.typeset(part, font: face.font, attributes), context)
        }
        func draw(_ ids: [CGGlyph], _ font: CTFont, _ at: Int) {
            context.setFillColor(color)
            context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
            context.textPosition = CGPoint(x: x(of: at), y: baseline)
            CTFontDrawGlyphs(font, ids, ids.indices.map { CGPoint(x: CGFloat($0) * cell.width, y: 0) }, ids.count, context)
        }
        if !wide, text.utf8.allSatisfy({ $0 < 0x80 }) {
            if !underlined, let ascii = glyphs.ascii(text, face: index) {
                draw(ascii, face.font, col)
            } else {
                typeset(text, col)
            }
        } else {
            // One by one: glyphs that overlap blend otherwise when they are drawn together.
            for (offset, character) in text.enumerated() {
                let at = col + (wide ? 0 : offset)
                if !underlined, let glyph = glyphs.glyph(of: character, face: index) {
                    draw([glyph.id], glyph.font, at)
                } else {
                    typeset(String(character), at)
                }
            }
        }
        if has(TerminalLine.Run.strikethrough) {
            let width = CGFloat(wide ? 2 : text.count) * cell.width
            context.setFillColor(color)
            context.fill(CGRect(x: x(of: col), y: y + floor(cell.height / 2), width: width, height: 1))
        }
    }

    private func drawCursor(on line: TerminalLine, y: CGFloat, palette: TerminalPalette, in context: CGContext) {
        let col = screen.cursor.col
        let under = line.runs.first { $0.col <= col && col < $0.col + $0.width }
        let width = (under?.wide == true ? 2 : 1) * cell.width
        let box = CGRect(x: x(of: under?.wide == true ? under!.col : col), y: y, width: width, height: cell.height)
        context.setFillColor(palette.foreground)
        switch screen.cursor.shape {
        case .block where focused:
            context.fill(box)
            guard let under else { return }
            let offset = under.wide ? 0 : col - under.col
            let characters = Array(under.text)
            guard offset < characters.count else { return }
            draw(String(characters[offset]), from: under.wide ? under.col : col, wide: under.wide, style: under.style, color: palette.background, y: y, in: context)
        case .block:
            context.setStrokeColor(palette.foreground)
            context.stroke(box.insetBy(dx: 0.5, dy: 0.5), width: 1)
        case .beam:
            context.fill(CGRect(x: box.minX, y: box.minY, width: 2, height: box.height))
        case .underline:
            context.fill(CGRect(x: box.minX, y: box.maxY - 2, width: box.width, height: 2))
        case .hidden:
            return
        }
    }
}

/// The colours a terminal draws in, for the appearance it is drawn in.
struct TerminalPalette {
    private static let theme: [PlatformColor] = [
        Theme.terminalBlack, Theme.terminalRed, Theme.terminalGreen, Theme.terminalYellow, Theme.terminalBlue, Theme.terminalMagenta,
        Theme.terminalCyan, Theme.terminalWhite, Theme.terminalBrightBlack, Theme.terminalBrightRed, Theme.terminalBrightGreen,
        Theme.terminalBrightYellow, Theme.terminalBrightBlue, Theme.terminalBrightMagenta, Theme.terminalBrightCyan, Theme.terminalBrightWhite,
    ]

    let foreground = Theme.foreground.drawn.cgColor
    let background = Theme.background.drawn.cgColor
    private let named = Self.theme.map(\.drawn.cgColor)

    /// The colour for text, which follows the appearance.
    static func named(_ value: Int) -> PlatformColor {
        guard value >= theme.count else { return theme[value] }
        let (red, green, blue) = components(value)
        return PlatformColor(red: CGFloat(red) / 255, green: CGFloat(green) / 255, blue: CGFloat(blue) / 255, alpha: 1)
    }

    /// A colour of the protocol's: one of the palette's 256, or an RGB one.
    func color(_ value: Int) -> CGColor {
        guard value >= named.count else { return named[value] }
        let (red, green, blue) = Self.components(value)
        return Self.rgb(red, green, blue)
    }

    /// The red, green and blue of a colour past the theme's.
    private static func components(_ value: Int) -> (Int, Int, Int) {
        if value >= TerminalLine.Run.rgb {
            let rgb = value - TerminalLine.Run.rgb
            return ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff)
        }
        guard value < 232 else {
            let gray = 8 + (min(value, 255) - 232) * 10
            return (gray, gray, gray)
        }
        let cube = value - 16
        let level = { (step: Int) in step == 0 ? 0 : 55 + step * 40 }
        return (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
    }

    /// The colours made so far, as one takes longer to make than a glyph to draw.
    private static var made: [Int: CGColor] = [:]

    private static func rgb(_ red: Int, _ green: Int, _ blue: Int) -> CGColor {
        let value = red << 16 | green << 8 | blue
        if let known = made[value] { return known }
        let color = CGColor(srgbRed: CGFloat(red) / 255, green: CGFloat(green) / 255, blue: CGFloat(blue) / 255, alpha: 1)
        if made.count >= 4096 { made.removeAll(keepingCapacity: true) }
        made[value] = color
        return color
    }

    /// What the run's text is drawn in, and what is under it when that isn't the background.
    func colors(of run: TerminalLine.Run) -> (foreground: CGColor, background: CGColor?) {
        var foreground = run.fg.map(color) ?? self.foreground
        var background = run.bg.map(color)
        if run.has(TerminalLine.Run.inverse) {
            (foreground, background) = (background ?? self.background, foreground)
        }
        if run.has(TerminalLine.Run.dim) {
            foreground = foreground.copy(alpha: 0.6) ?? foreground
        }
        return (foreground, background)
    }
}
