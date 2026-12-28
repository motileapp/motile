import Testing
@testable import MotileKit

#if os(macOS)
import AppKit
#else
import UIKit
#endif

@MainActor
@Suite struct TextCutTests {
    private func shown(_ text: String, lines: Int, width: CGFloat = 300) -> String {
        let view = RowTextView.make(lines: lines)
        let paras = text.components(separatedBy: "\n")
        var start = 0
        let json = paras.map { para -> [String: Any] in
            let len = para.utf16.count + 1
            defer { start += len }
            return ["kind": "body", "start": start, "len": len]
        }
        view.content = Typesetter.prose(["text": text + "\n", "paras": json], look: .panel)
        _ = view.height(forWidth: width)
        return view.content.string
    }

    @Test func aTextCutAtTheEndOfAParagraphSaysThereIsMore() {
        #expect(shown("One\nTwo\nThree\nFour", lines: 2) == "One\nTwo…")
    }

    @Test func aTextCutAfterCodeKeepsClearOfItsChip() {
        let view = RowTextView.make(lines: 1)
        let text = NSMutableAttributedString(string: "Run it\nThen rest", attributes: [.font: PlatformFont.ui(.sm)])
        text.addAttribute(.backgroundColor, value: PlatformColor.gray, range: NSRange(location: 4, length: 2))
        view.content = text
        _ = view.height(forWidth: 300)
        #expect(view.content.string == "Run it …")
    }

    @Test func aTextThatFitsStaysWhole() {
        #expect(shown("One\nTwo", lines: 2) == "One\nTwo\n")
    }

    @Test func aTextIsCutAgainAtAnotherWidth() {
        let view = RowTextView.make(lines: 2)
        let words = "Several words that wrap when they are narrow\nThen more\nAnd more"
        view.content = NSAttributedString(string: words, attributes: [.font: PlatformFont.ui(.sm)])
        _ = view.height(forWidth: 80)
        #expect(!view.content.string.contains("more…"))
        _ = view.height(forWidth: 800)
        #expect(view.content.string.hasSuffix("Then more…"))
    }
}
