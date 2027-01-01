import CoreGraphics
import XCTest

@testable import MotileKit

/// The keys sent to a server's screen, and the box it floats in.
final class ScreenTests: XCTestCase {
    func testHardwareKeysOnIOSAreNamedAsTheWebNamesThem() {
        let keys: [Int: String] = [
            0x04: "KeyA", 0x1D: "KeyZ", 0x1E: "Digit1", 0x26: "Digit9", 0x27: "Digit0", 0x28: "Enter", 0x2A: "Backspace",
            0x4C: "Delete", 0x2C: "Space", 0x3A: "F1", 0x45: "F12", 0x50: "ArrowLeft", 0x52: "ArrowUp", 0x59: "Numpad1",
            0x62: "Numpad0", 0x64: "IntlBackslash", 0xE0: "ControlLeft", 0xE3: "MetaLeft", 0xE6: "AltRight", 0xE5: "ShiftRight",
        ]
        for (usage, code) in keys {
            XCTAssertEqual(ScreenKeys.code(hidUsage: usage), code, "usage \(usage)")
        }
        XCTAssertNil(ScreenKeys.code(hidUsage: 0x46))
    }

    func testAPointerPushedAgainstTheScreensEdgesStaysThere() {
        let whole = CGRect(x: 0, y: 0, width: 1, height: 1)
        let reach = CGSize(width: 0.1, height: 0.2)
        let corner = ScreenPointer.moved(CGPoint(x: 0.9, y: 0.9), by: CGSize(width: 0.3, height: 0.3), seen: whole, reach: reach)
        XCTAssertEqual(corner, CGPoint(x: 1, y: 1))
        XCTAssertEqual(ScreenPointer.moved(corner, by: CGSize(width: 0.01, height: 0.01), seen: whole, reach: reach), corner)
        XCTAssertEqual(ScreenPointer.moved(corner, by: CGSize(width: -0.5, height: 0), seen: whole, reach: reach), CGPoint(x: 0.5, y: 1))
        let roundedDown = CGRect(x: 0.5, y: 0.5, width: 0.4999999, height: 0.4999999)
        XCTAssertEqual(ScreenPointer.moved(corner, by: .zero, seen: roundedDown, reach: reach), corner)
    }

    func testAPointerOutOfSightMovesFromInsideThePartShown() {
        let seen = CGRect(x: 0.25, y: 0.25, width: 0.5, height: 0.5)
        let moved = ScreenPointer.moved(CGPoint(x: 0.5, y: 1), by: .zero, seen: seen, reach: CGSize(width: 0.125, height: 0.125))
        XCTAssertEqual(moved, CGPoint(x: 0.5, y: 0.625))
    }

    private let room = CGRect(x: 12, y: 12, width: 800, height: 500)

    func testABoxStartsInTheRoomsBottomRightCorner() {
        let box = ScreenFloatGeometry.start(in: room, aspect: 16 / 10)
        XCTAssertEqual(box, CGRect(x: 452, y: 287, width: 360, height: 225))
    }

    func testABoxKeepsItsSizeAndItsCornerAsTheWindowChanges() {
        let spot = ScreenFloatSpot(CGRect(x: 432, y: 262, width: 320, height: 200), in: room)
        let wider = CGRect(x: 12, y: 12, width: 1600, height: 500)
        XCTAssertEqual(spot.frame(in: wider, aspect: 1.6), CGRect(x: 1232, y: 262, width: 320, height: 200))
        let narrower = CGRect(x: 12, y: 12, width: 300, height: 500)
        XCTAssertEqual(spot.frame(in: narrower, aspect: 1.6), CGRect(x: 12, y: 274.5, width: 300, height: 187.5))
    }

    func testResizingFromACornerKeepsTheShapeAndTheCornerAcross() {
        let start = CGRect(x: 100, y: 100, width: 320, height: 200)
        let box = ScreenFloatGeometry.resized(start, edges: [.left, .top], by: CGSize(width: -80, height: -10), aspect: 1.6, in: room)
        XCTAssertEqual(box.size, CGSize(width: 400, height: 250))
        XCTAssertEqual(box.maxX, start.maxX)
        XCTAssertEqual(box.maxY, start.maxY)
    }

    func testResizingFromASideKeepsItsMiddle() {
        let start = CGRect(x: 100, y: 100, width: 320, height: 200)
        let box = ScreenFloatGeometry.resized(start, edges: .right, by: CGSize(width: 80, height: 0), aspect: 1.6, in: room)
        XCTAssertEqual(box, CGRect(x: 100, y: 75, width: 400, height: 250))
    }

    func testABoxIsNeverSmallerThanTheMinimumNorLargerThanTheRoom() {
        let start = CGRect(x: 100, y: 100, width: 320, height: 200)
        let small = ScreenFloatGeometry.resized(start, edges: .right, by: CGSize(width: -300, height: 0), aspect: 1.6, in: room)
        XCTAssertEqual(small.size, CGSize(width: 240, height: 150))
        let tall = ScreenFloatGeometry.resized(start, edges: .bottom, by: CGSize(width: 0, height: 400), aspect: 0.5, in: room)
        XCTAssertEqual(tall.size, CGSize(width: 250, height: 500))
        let large = ScreenFloatGeometry.resized(start, edges: .bottom, by: CGSize(width: 0, height: 900), aspect: 1.6, in: room)
        XCTAssertEqual(large.size, CGSize(width: 800, height: 500))
        XCTAssertEqual(large.origin, room.origin)
    }

    func testAMovedBoxStaysInsideTheRoom() {
        let box = ScreenFloatGeometry.kept(CGRect(x: 700, y: -40, width: 320, height: 200), in: room)
        XCTAssertEqual(box, CGRect(x: 492, y: 12, width: 320, height: 200))
    }
}
