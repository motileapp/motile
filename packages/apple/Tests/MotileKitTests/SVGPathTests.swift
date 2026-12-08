import CoreGraphics
import XCTest

@testable import MotileKit

/// The logos' SVG paths, read into shapes.
final class SVGPathTests: XCTestCase {
    func testAQuadraticCurveAndItsReflectionAreDrawnToTheirEnds() {
        let path = SVGPath.path("M0 0q5 10 10 0t10 0")
        XCTAssertEqual(path.currentPoint, CGPoint(x: 20, y: 0))
        let box = path.boundingBoxOfPath
        XCTAssertEqual(box.minY, -5, accuracy: 0.01)
        XCTAssertEqual(box.maxY, 5, accuracy: 0.01)
    }
}
