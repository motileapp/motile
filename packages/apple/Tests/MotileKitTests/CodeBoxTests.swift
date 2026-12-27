import XCTest

@testable import MotileKit

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The box around code inside a list holds all of its code, wherever in the text the code is.
final class CodeBoxTests: XCTestCase {
    private func system(_ text: String, code: String) -> TextSystem {
        let result = NSMutableAttributedString(string: text, attributes: [.font: Theme.proseFont])
        let range = (text as NSString).range(of: code)
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = Theme.codeLineHeight
        style.maximumLineHeight = Theme.codeLineHeight
        let box = CodeBoxes.make(language: "bash", index: 0, indent: 22, style: style)
        result.addAttributes([.paragraphStyle: style, .font: Theme.codeFont, .motileCode: box], range: range)
        let system = TextSystem()
        system.update(to: result)
        return system
    }

    private func check(_ system: TextSystem, code: String, _ message: String) throws {
        let height = system.height(forWidth: 360)
        let box = try XCTUnwrap(system.codeBoxes(origin: .zero).first, message)
        let range = (system.storage.string as NSString).range(of: code)
        let glyph = system.layout.glyphIndexForCharacter(at: NSMaxRange(range) - 1)
        let line = system.layout.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
        XCTAssertGreaterThan(line.height, 0, message)
        XCTAssertEqual(box.frame.maxY, line.maxY + CodeBox.paddingBottom, accuracy: 0.5, message)
        XCTAssertLessThanOrEqual(box.frame.maxY, height, message)
    }

    func testABoxThatEndsTheTextHoldsItsCode() throws {
        let code = "~/.local/bin/motile status"
        try check(system("Power-cut test. Then check:\n\(code)", code: code), code: code, "last")
    }

    func testABoxWithTextAfterItHoldsItsCode() throws {
        let code = "~/.local/bin/motile status"
        try check(system("Then check:\n\(code)\nAnd go on.", code: code), code: code, "middle")
    }

    func testAThoughtsCodeWaitsForItsHighlightingInABox() throws {
        let code = "ls -la"
        func thought(_ extra: JSON) throws -> RowModel {
            let paras: [JSON] = [["start": 0, "len": 11, "kind": "body"], ["start": 11, "len": 6, "kind": "pre", "depth": 0, "language": "sh"].merging(extra) { $1 }]
            let json: JSON = ["id": "t/0", "item": "t", "kind": "thinking", "text": "Like this:\n\(code)", "paras": paras, "runs": [], "links": []]
            return try XCTUnwrap(RowModel(json: json, chat: false))
        }
        XCTAssertTrue(try thought([:]).needsHighlight)
        let coloured = try thought(["spans": [NSNumber]()])
        XCTAssertFalse(coloured.needsHighlight)
        guard case .thinking(let text, _) = coloured.kind else { return XCTFail("a thought") }
        let system = TextSystem()
        system.update(to: text)
        try check(system, code: code, "thought")
    }

    /// Code in a list stands in its box as code outside one does, whichever way its lines read.
    func testCodeInAListStandsInItsBoxWhicheverWayItReads() throws {
        let long = Array(repeating: "שלום עולם print(1)", count: 12).joined(separator: " ")
        let codes = [
            "שלום = 1", "مرحبا بالعالم", "print(1)", long, "let a = \"שלום\"", "# שלום\u{2028}print(1)\u{2028}\u{2028}    עולם\tx",
            "print(1)\u{2028}שלום\u{2028}" + long, "שלום\u{2028}", "print(1)\u{2028}\u{2028}x",
            "אם x {\u{2028}  12\u{2028}  ٣٤\u{2028}}\u{2028}", "{\u{2028}  \"שם\": 1,\u{2028}  \"name\": \"שלום\"\u{2028}}",
        ]
        for code in codes {
            for after in ["", "\nשלום", "\nAnd go on."] {
                let alone = try places(of: code, after: after, depth: 0, width: 360)
                for depth in 1...4 {
                    let name = "\(code.prefix(20)), \(depth) deep, before \(after.debugDescription)"
                    let indent = CGFloat(depth * 22)
                    let laid = try places(of: code, after: after, depth: depth, width: 360 + indent)
                    XCTAssertEqual(laid.height, alone.height, name)
                    XCTAssertEqual(laid.code, alone.code, name)
                    XCTAssertEqual(laid.box, alone.box.offsetBy(dx: indent, dy: 0), name)
                    XCTAssertEqual(laid.letters.count, alone.letters.count, name)
                    let off = zip(laid.letters, alone.letters).map { max(abs($0.x - $1.x - indent), abs($0.y - $1.y)) }
                    XCTAssertEqual(off.max() ?? 0, 0, accuracy: 0.01, name)
                }
            }
        }
    }

    /// Where the letters of a code block in a reply stand, with its box, what its Copy copies and the
    /// reply's height.
    private func places(of code: String, after: String, depth: Int, width: CGFloat) throws -> (letters: [CGPoint], box: CGRect, code: String, height: CGFloat) {
        let before = "Then check:\n"
        let block = code + (after.isEmpty ? "" : "\n")
        let text = before + code + after
        var paras: [JSON] = [["start": 0, "len": before.utf16.count, "kind": "body"]]
        paras.append(["start": before.utf16.count, "len": block.utf16.count, "kind": "pre", "depth": depth, "language": "py"])
        if !after.isEmpty { paras.append(["start": (before + block).utf16.count, "len": after.utf16.count - 1, "kind": "body"]) }
        let system = TextSystem()
        system.update(to: Typesetter.prose(["text": text, "paras": paras]))
        let height = system.height(forWidth: width)
        let box = try XCTUnwrap(system.codeBoxes(origin: .zero).first)
        XCTAssertEqual(system.codeBoxes(origin: .zero).count, 1)
        let letters = (0..<code.utf16.count).filter { (code as NSString).character(at: $0) != 0x2028 }.map { index in
            let glyph = system.layout.glyphIndexForCharacter(at: before.utf16.count + index)
            let line = system.layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            let place = system.layout.location(forGlyphAt: glyph)
            return CGPoint(x: line.minX + place.x, y: line.minY + place.y)
        }
        return (letters, box.frame, box.code, height)
    }
}
