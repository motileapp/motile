import CoreGraphics
import Testing
@testable import MotileKit

struct DropdownAcrossTests {
    private func left(chip: ClosedRange<CGFloat>, width: CGFloat = 300) -> CGFloat {
        let button = CGRect(x: chip.lowerBound, y: 0, width: chip.upperBound - chip.lowerBound, height: 20)
        return DropdownAcross.left(width: width, button: button, column: 100 ... 800)
    }

    @Test func aCardThatFitsStartsAtItsChip() {
        #expect(left(chip: 100 ... 150) == 100)
        #expect(left(chip: 500 ... 550) == 500)
    }

    @Test func aCardThatWouldLeaveTheColumnEndsAtItsChip() {
        #expect(left(chip: 740 ... 790) == 490)
    }

    @Test func aCardThatLeavesItEitherWaySlidesInside() {
        #expect(left(chip: 300 ... 350, width: 600) == 200)
        #expect(left(chip: 550 ... 600, width: 600) == 100)
    }

    @Test func aCardWiderThanTheColumnKeepsTheMoreInside() {
        #expect(left(chip: 110 ... 160, width: 720) == 110)
        #expect(left(chip: 740 ... 790, width: 720) == 70)
    }
}
