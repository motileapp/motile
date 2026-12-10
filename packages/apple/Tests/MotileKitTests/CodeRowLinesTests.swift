import XCTest

@testable import MotileKit

/// A code row lays out every line of its code in a text view as tall as the lines it counts.
final class CodeRowLinesTests: XCTestCase {
    func testEveryLineFitsInAViewAsTallAsItsLines() {
        let code = """
            - The iOS simulator window is `/Applications/Xcode.app/Contents/Applications/DeviceHub.app`, not Simulator.app.
            - Do not save memories unless I explicitly say so.
            - This machine has passwordless sudo; use it instead of triggering admin password dialogs.
            """
        let content = CodeContent(language: "md", code: code, spans: nil)
        let system = TextSystem()
        system.unwrap()
        system.update(to: content.attributed)
        let height = LineRoom.height(lines: content.lineCount, font: Theme.codeFont, lineHeight: Theme.codeLineHeight)
        // What a text view on iOS does to its container when its frame is set.
        system.container.size = CGSize(width: 2000, height: height)
        system.layout.ensureLayout(for: system.container)
        XCTAssertEqual(system.layout.glyphRange(for: system.container).length, system.layout.numberOfGlyphs)
    }
}
