import XCTest

@testable import MotileKit

/// A card hangs from its chip's box, which is as tall on every line of a message.
final class ChipBoxTests: XCTestCase {
    private func system(_ text: String, chip: NSRange, width: CGFloat) -> TextSystem {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 8
        let content = NSMutableAttributedString(string: text, attributes: [.font: Typesetter.messageFont, .paragraphStyle: style])
        content.addAttribute(.motileSkill, value: "chip", range: chip)
        let system = TextSystem()
        system.update(to: content)
        _ = system.height(forWidth: width)
        return system
    }

    func testAChipsBoxLeavesOutTheRoomUnderItsLine() throws {
        let text = "studio is up\nstudio is down"
        let first = NSRange(location: 0, length: 6)
        let last = (text as NSString).range(of: "studio", options: .backwards)
        let upper = try XCTUnwrap(system(text, chip: first, width: 400).chipBox(of: first, at: first.location))
        let lower = try XCTUnwrap(system(text, chip: last, width: 400).chipBox(of: last, at: last.location))
        XCTAssertGreaterThan(lower.minY, upper.maxY)
        XCTAssertEqual(upper.height, lower.height, accuracy: 1)
        XCTAssertLessThanOrEqual(upper.height, SkillChip.height(beside: Typesetter.messageFont))
    }

    func testABrokenChipsBoxIsOnTheLineOfTheCharacter() throws {
        let text = "a long name that a narrow message breaks"
        let chip = NSRange(location: 0, length: (text as NSString).length)
        let system = system(text, chip: chip, width: 120)
        let start = try XCTUnwrap(system.chipBox(of: chip, at: 0))
        let end = try XCTUnwrap(system.chipBox(of: chip, at: NSMaxRange(chip) - 1))
        XCTAssertGreaterThan(end.minY, start.maxY - 1)
    }
}
