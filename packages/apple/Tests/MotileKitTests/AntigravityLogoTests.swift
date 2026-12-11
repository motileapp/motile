import CoreGraphics
import XCTest

@testable import MotileKit

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Antigravity's logo shows its colours in whatever it is drawn into, at every scale.
final class AntigravityLogoTests: XCTestCase {
    private struct Drawn {
        let opaque: Int
        let hues: Set<Int>
        /// Whether the middle is filled near the top, at the "A"'s apex, and empty near the bottom, between its legs.
        let upright: Bool
    }

    private func draw(side: CGFloat, pixelsPerPoint: CGFloat) -> Drawn {
        let pixels = Int(side * pixelsPerPoint)
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        let context = CGContext(
            data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: pixels * 4, space: space,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )!
        context.scaleBy(x: pixelsPerPoint, y: pixelsPerPoint)
        let image = PlatformImage.symbol(.antigravity, side: side)
        #if os(macOS)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        image.draw(in: CGRect(x: 0, y: 0, width: side, height: side))
        NSGraphicsContext.restoreGraphicsState()
        #else
        UIGraphicsPushContext(context)
        image.draw(in: CGRect(x: 0, y: 0, width: side, height: side))
        UIGraphicsPopContext()
        #endif
        let bytes = context.data!.assumingMemoryBound(to: UInt8.self)
        var opaque = 0
        var hues = Set<Int>()
        for index in 0..<(pixels * pixels) {
            let pixel = bytes + index * 4
            guard pixel[3] > 200 else { continue }
            opaque += 1
            let color = PlatformColor(red: CGFloat(pixel[0]) / 255, green: CGFloat(pixel[1]) / 255, blue: CGFloat(pixel[2]) / 255, alpha: 1)
            var hue: CGFloat = 0
            var saturation: CGFloat = 0
            #if os(macOS)
            color.usingColorSpace(.sRGB)?.getHue(&hue, saturation: &saturation, brightness: nil, alpha: nil)
            #else
            color.getHue(&hue, saturation: &saturation, brightness: nil, alpha: nil)
            #endif
            if saturation > 0.3 { hues.insert(Int(hue * 6)) }
        }
        let alpha = { (fromTop: Double) in bytes[(Int(Double(pixels) * fromTop) * pixels + pixels / 2) * 4 + 3] }
        return Drawn(opaque: opaque, hues: hues, upright: alpha(0.15) > 200 && alpha(0.85) < 50)
    }

    func testTheLogoShowsItsColoursAtEveryScale() {
        for side in [12, 14, 16, 20, 32] as [CGFloat] {
            for pixelsPerPoint in [1, 2, 3] as [CGFloat] {
                let drawn = draw(side: side, pixelsPerPoint: pixelsPerPoint)
                let area = Int(side * pixelsPerPoint * side * pixelsPerPoint)
                XCTAssertGreaterThan(drawn.opaque, area / 5, "side \(side) at \(pixelsPerPoint)x is empty")
                XCTAssertGreaterThanOrEqual(drawn.hues.count, 3, "side \(side) at \(pixelsPerPoint)x lost its colours")
                XCTAssert(drawn.upright, "side \(side) at \(pixelsPerPoint)x is upside down")
            }
        }
    }
}
