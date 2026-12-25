import CoreGraphics
import CoreText
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The fonts of a terminal at one size, with the glyphs its characters are drawn with, each typeset
/// once.
final class TerminalGlyphs {
    struct Face {
        let font: PlatformFont
        /// How far under a row's top its text stands.
        let baseline: CGFloat
        /// The glyphs of the ASCII characters by their code, `nil` when the font joins or moves some of them.
        let ascii: [CGGlyph]?
    }

    /// A character that is one glyph of a font, where its cell starts.
    struct Glyph {
        let font: CTFont
        let id: CGGlyph
    }

    private struct Key: Hashable {
        let first: Unicode.Scalar
        let others: [Unicode.Scalar]
        let face: Int
    }

    private static let limit = 4096
    private static let printable: ClosedRange<UInt8> = 0x20...0x7e

    let faces: [Face]
    let cell: CGSize
    private var glyphs: [Key: Glyph?] = [:]

    init(size: CGFloat) {
        let regular = PlatformFont.monospacedSystemFont(ofSize: size, weight: .regular)
        let bold = PlatformFont.monospacedSystemFont(ofSize: size, weight: .bold)
        let cell = CGSize(width: regular.letterWidth, height: ceil(regular.textLineHeight))
        let ascent = ceil(regular.ascender)
        self.cell = cell
        faces = [regular, bold, regular.italicised, bold.italicised].map { font in
            let baseline = ascent + floor((cell.height - ceil(font.ascender - font.descender)) / 2)
            return Face(font: font, baseline: baseline, ascii: Self.asciiGlyphs(of: font, advance: cell.width))
        }
    }

    /// The glyphs of printable ASCII text, when each of them goes in the next cell.
    func ascii(_ text: String, face: Int) -> [CGGlyph]? {
        guard let table = faces[face].ascii, text.utf8.allSatisfy(Self.printable.contains) else { return nil }
        return text.utf8.map { table[Int($0)] }
    }

    /// The glyph of a character, `nil` for one that has to be typeset: one in colour, or of several glyphs.
    func glyph(of character: Character, face: Int) -> Glyph? {
        let scalars = character.unicodeScalars
        let key = Key(first: scalars[scalars.startIndex], others: Array(scalars.dropFirst()), face: face)
        if let known = glyphs[key] { return known }
        if glyphs.count >= Self.limit { glyphs.removeAll(keepingCapacity: true) }
        let glyph = Self.onlyGlyph(of: Self.typeset(String(character), font: faces[face].font))
        glyphs[key] = .some(glyph)
        return glyph
    }

    static func typeset(_ text: String, font: PlatformFont, _ attributes: [NSAttributedString.Key: Any] = [:]) -> CTLine {
        var attributes = attributes
        attributes[.font] = font
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
    }

    private static func onlyGlyph(of line: CTLine) -> Glyph? {
        let runs = runs(of: line)
        guard runs.count == 1, CTRunGetGlyphCount(runs[0]) == 1, CTRunGetTextMatrix(runs[0]).isIdentity, let font = font(of: runs[0]),
            !CTFontGetSymbolicTraits(font).contains(.traitColorGlyphs), CTFontGetMatrix(font).isIdentity,
            positions(of: runs[0]) == [.zero]
        else { return nil }
        return Glyph(font: font, id: glyphs(of: runs[0])[0])
    }

    /// Every ASCII character beside every other, and between letters and digits.
    private static let asciiProbe: String = {
        var bytes: [UInt8] = []
        for first in printable {
            for second in printable { bytes += [first, second] }
        }
        let sides = Array("0aA".utf8)
        for before in sides {
            for middle in printable {
                for after in sides { bytes += [before, middle, after] }
            }
        }
        return String(decoding: bytes, as: UTF8.self)
    }()

    private static func asciiGlyphs(of font: PlatformFont, advance: CGFloat) -> [CGGlyph]? {
        let runs = runs(of: typeset(asciiProbe, font: font))
        let count = asciiProbe.utf8.count
        guard runs.count == 1, CTRunGetGlyphCount(runs[0]) == count, CTRunGetTextMatrix(runs[0]).isIdentity,
            CTFontGetMatrix(font).isIdentity, let used = self.font(of: runs[0]), CFEqual(used, font)
        else { return nil }
        let (glyphs, positions) = (glyphs(of: runs[0]), positions(of: runs[0]))
        var table = [CGGlyph?](repeating: nil, count: 128)
        for (index, code) in asciiProbe.utf8.enumerated() {
            let known = table[Int(code)] ?? glyphs[index]
            guard glyphs[index] == known, positions[index] == CGPoint(x: CGFloat(index) * advance, y: 0) else { return nil }
            table[Int(code)] = known
        }
        return table.map { $0 ?? 0 }
    }

    private static func runs(of line: CTLine) -> [CTRun] {
        CTLineGetGlyphRuns(line) as? [CTRun] ?? []
    }

    private static func glyphs(of run: CTRun) -> [CGGlyph] {
        var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
        CTRunGetGlyphs(run, CFRange(), &glyphs)
        return glyphs
    }

    private static func positions(of run: CTRun) -> [CGPoint] {
        var positions = [CGPoint](repeating: .zero, count: CTRunGetGlyphCount(run))
        CTRunGetPositions(run, CFRange(), &positions)
        return positions
    }

    private static func font(of run: CTRun) -> CTFont? {
        guard let font = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] else { return nil }
        return (font as! CTFont)
    }
}
