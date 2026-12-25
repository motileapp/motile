import XCTest

@testable import MotileKit

/// Which of the chips the core finds in the composer's text it makes, and when.
@MainActor
final class ComposerChipsTests: XCTestCase {
    private static let pasted = "your $goal is quality. You can use model:claude-code/claude-opus-5-6, model:claude-code/claude-fable-5-2 and model:codex/gpt-6.3-astra. Launch them"

    private func skill(_ name: String, in text: String) -> SkillSpan {
        let range = (text as NSString).range(of: "$" + name)
        return SkillSpan(json: ["start": range.location, "len": range.length, "name": name, "label": name])
    }

    private func model(_ agent: String, _ written: String, in text: String) -> SkillSpan {
        let range = (text as NSString).range(of: written)
        let model: JSON = ["agent": agent, "id": String(written.split(separator: "/")[1]), "written": written]
        return SkillSpan(json: ["start": range.location, "len": range.length, "name": written, "label": written, "model": model])
    }

    private func models(in text: String) -> [SkillSpan] {
        let written = [("claude", "model:claude-code/claude-opus-5-6"), ("claude", "model:claude-code/claude-fable-5-2"), ("codex", "model:codex/gpt-6.3-astra")]
        return written.filter { text.contains($0.1) }.map { model($0.0, $0.1, in: text) }
    }

    func testAWordIsFinishedOnceASpaceFollowsWhateverPunctuationIsAfterIt() {
        let ended = { (text: String, atEnd: Bool) in self.skill("review", in: text).ended(in: text, atEnd: atEnd) }
        XCTAssertTrue(ended("ask $review now", false))
        XCTAssertTrue(ended("ask $review, then", false))
        XCTAssertTrue(ended("ask $review.\n", false))
        XCTAssertFalse(ended("ask $review", false))
        XCTAssertFalse(ended("ask $review.", false), "it may go on, as a version does")
        XCTAssertTrue(ended("ask $review.", true))
    }

    func testTheSelectionStaysWhereItWasAroundAChipMadeInTheText() {
        let word = NSRange(location: 4, length: 7)
        let moved = { (location: Int, length: Int) in NSRange(location: location, length: length).moved(replacing: word, with: 1) }
        XCTAssertEqual(moved(2, 0), NSRange(location: 2, length: 0))
        XCTAssertEqual(moved(4, 0), NSRange(location: 4, length: 0))
        XCTAssertEqual(moved(6, 0), NSRange(location: 5, length: 0))
        XCTAssertEqual(moved(11, 0), NSRange(location: 5, length: 0))
        XCTAssertEqual(moved(2, 12), NSRange(location: 2, length: 6))
    }

    #if os(macOS)
    private typealias Asked = (text: String, wait: Bool, then: ([SkillSpan], Bool) -> Void)

    private func composer(_ text: String, asked: @escaping (Asked) -> Void) -> (ComposerNSTextView, ComposerTextView.Coordinator) {
        let skills = SkillTyping(
            takesKeys: { false }, pick: nil, typing: { _ in }, key: { _ in }, spans: { asked(($0, $1, $2)) }, known: { _ in nil }, shown: { _, _ in }
        )
        let parent = ComposerTextView(text: .constant(text), height: .constant(0), placeholder: "", skills: skills)
        let view = ComposerNSTextView(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        view.string = text
        let coordinator = ComposerTextView.Coordinator(parent)
        coordinator.textView = view
        return (view, coordinator)
    }

    func testAPastedMessageShowsItsModelsAtOnceAndItsSkillOnceItIsHeard() throws {
        var asked: [Asked] = []
        let (view, coordinator) = composer(Self.pasted) { asked.append($0) }
        view.setSelectedRange(NSRange(location: 2, length: 0))
        coordinator.chipify(atEnd: true)
        XCTAssertFalse(asked[0].wait)
        asked[0].then(models(in: asked[0].text), true)
        XCTAssertEqual(view.textStorage?.skillSpans.map(\.kind), [.model, .model, .model])
        XCTAssertEqual(view.text, Self.pasted, "what is sent is what was pasted")

        let waited = try XCTUnwrap(asked.last { $0.wait })
        waited.then([skill("goal", in: waited.text)], false)
        XCTAssertEqual(view.textStorage?.skillSpans.map(\.kind), [.skill, .model, .model, .model])
        XCTAssertEqual(view.text, Self.pasted)
        XCTAssertEqual(view.selectedRange(), NSRange(location: 2, length: 0))
    }

    func testASkillHeardAfterMoreWasTypedIsStillMadeAChip() throws {
        var asked: [Asked] = []
        let (view, coordinator) = composer("run $goal") { asked.append($0) }
        coordinator.chipify(atEnd: true)
        asked[0].then([], true)
        let waited = try XCTUnwrap(asked.last { $0.wait })
        view.string = "run $goal, then"
        waited.then([skill("goal", in: waited.text)], false)
        let again = try XCTUnwrap(asked.last)
        XCTAssertFalse(again.wait)
        again.then([skill("goal", in: again.text)], false)
        XCTAssertEqual(view.textStorage?.skillSpans.map(\.kind), [.skill])
        XCTAssertEqual(view.text, "run $goal, then")
    }
    #endif
}
