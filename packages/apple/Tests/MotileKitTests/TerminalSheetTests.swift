import CoreGraphics
import CoreText
import XCTest

@testable import MotileKit

/// Where a terminal's lines are scrolled to.
final class TerminalSheetTests: XCTestCase {
    func testTheHistoryStaysAboveTheViewScrolledToTheBottom() {
        let sheet = TerminalSheet(fontSize: 12)
        let viewport = 2 * TerminalSheet.inset + 10.6 * sheet.cell.height
        let rows = sheet.grid(for: CGSize(width: 400, height: viewport)).rows
        let line: JSON = ["runs": [["col": 0, "text": "% clear"]]]
        sheet.screen.apply(TerminalChange(json: ["size": [40, rows], "history": [line]]))

        let bottom = sheet.height(in: viewport) - viewport
        XCTAssertEqual(bottom, sheet.top(ofLine: 1) - TerminalSheet.inset, accuracy: 0.001)
        XCTAssertLessThanOrEqual(sheet.top(ofLine: 1) + CGFloat(rows) * sheet.cell.height, bottom + viewport)
    }

    func testAnEmptyHistoryFitsTheView() {
        let sheet = TerminalSheet(fontSize: 12)
        let viewport = 2 * TerminalSheet.inset + 10.6 * sheet.cell.height
        let rows = sheet.grid(for: CGSize(width: 400, height: viewport)).rows
        sheet.screen.apply(TerminalChange(json: ["size": [40, rows]]))
        XCTAssertEqual(sheet.height(in: viewport), viewport)
    }

    /// Its glyphs drawn as they are kept look as CoreText typesets each cell, to the pixel.
    func testTextLooksAsCoreTextTypesetsIt() {
        let texts = [
            "~/motile $ ls -la => != fi 0x10:30", "─│┌┐└┘├┤┼═║╬╭╮╰╯", "█▀▄▌▐░▒▓▁▂▃", "⠁⠃⡇⣿⢸⣀⠛", "\u{e0b0}\u{e0a0}\u{e0b2}", "ÅẪñéѬϦ", "e\u{301}Z\u{351}\u{36b}", "ابلש", "漢字あ한", "😀👍🏽👩‍👩‍👧‍👦❤️✔",
        ]
        for size in [12, 13, 20] as [CGFloat] {
            let sheet = TerminalSheet(fontSize: size)
            for style in [0, TerminalLine.Run.bold, TerminalLine.Run.italic, TerminalLine.Run.bold | TerminalLine.Run.italic, TerminalLine.Run.dim] {
                let rows: [JSON] = texts.enumerated().map { row, text in
                    ["row": row, "line": ["runs": [["col": 1, "text": text, "fg": 200, "style": Int(style)] as JSON]] as JSON]
                }
                sheet.screen = TerminalScreen()
                sheet.screen.apply(TerminalChange(json: ["size": [40, texts.count], "rows": rows, "cursor": ["shape": "hidden"]]))
                let bounds = CGRect(x: 0, y: 0, width: 60 * sheet.cell.width, height: sheet.contentHeight)
                let drawn = picture(of: bounds) { sheet.draw(bounds, in: $0) }
                let expected = picture(of: bounds) { typeset(texts, size: size, style: style, cell: sheet.cell, in: $0) }
                XCTAssertTrue(drawn == expected, "At \(size) points in style \(style)")
            }
        }
    }

    private func picture(of bounds: CGRect, _ draw: (CGContext) -> Void) -> Data {
        let scale: CGFloat = 2
        let context = CGContext(
            data: nil, width: Int(bounds.width * scale), height: Int(bounds.height * scale), bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.translateBy(x: 0, y: bounds.height * scale)
        context.scaleBy(x: scale, y: -scale)
        draw(context)
        return Data(bytes: context.data!, count: context.bytesPerRow * context.height)
    }

    private func typeset(_ texts: [String], size: CGFloat, style: UInt8, cell: CGSize, in context: CGContext) {
        let upright = PlatformFont.monospacedSystemFont(ofSize: size, weight: style & TerminalLine.Run.bold != 0 ? .bold : .regular)
        let font = style & TerminalLine.Run.italic != 0 ? upright.italicised : upright
        let color = TerminalPalette().color(200).copy(alpha: style & TerminalLine.Run.dim != 0 ? 0.6 : 1)!
        let ascent = ceil(PlatformFont.monospacedSystemFont(ofSize: size, weight: .regular).ascender)
        let baseline = ascent + floor((cell.height - ceil(font.ascender - font.descender)) / 2)
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        for (row, text) in texts.enumerated() {
            for (offset, character) in text.enumerated() {
                let line = CTLineCreateWithAttributedString(
                    NSAttributedString(
                        string: String(character), attributes: [.font: font, NSAttributedString.Key(kCTForegroundColorAttributeName as String): color]))
                context.textPosition = CGPoint(
                    x: TerminalSheet.inset + CGFloat(offset + 1) * cell.width, y: TerminalSheet.inset + CGFloat(row) * cell.height + baseline)
                CTLineDraw(line, context)
            }
        }
    }
}
