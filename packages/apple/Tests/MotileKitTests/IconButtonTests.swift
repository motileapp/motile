import XCTest

@testable import MotileKit

/// The system adds no look of its own to a pressed button, which looks as it does under the pointer.
final class IconButtonTests: XCTestCase {
    #if os(macOS)
    @MainActor func testPressingLeavesTheSymbolsColour() throws {
        let button = IconButton(symbol: .copy, tooltip: "Copy code") {}
        button.appearance = NSAppearance(named: .darkAqua)
        button.frame = CGRect(x: 0, y: 0, width: IconButton.side, height: IconButton.side)

        let rest = try picture(of: button)
        button.highlight(true)
        XCTAssertEqual(try picture(of: button), rest)
    }

    @MainActor private func picture(of button: IconButton) throws -> Data {
        let picture = try XCTUnwrap(button.bitmapImageRepForCachingDisplay(in: button.bounds))
        button.cacheDisplay(in: button.bounds, to: picture)
        return try XCTUnwrap(picture.tiffRepresentation)
    }
    #else
    @MainActor func testPressingDrawsTheSymbolInTheColourOfText() throws {
        let button = IconButton(symbol: .copy, tooltip: "Copy code") {}
        button.frame = CGRect(x: 0, y: 0, width: IconButton.side, height: IconButton.side)
        button.isHighlighted = true
        button.backgroundColor = .clear
        let pressed = try picture(of: button)

        button.isHighlighted = false
        button.tintColor = Theme.foreground
        XCTAssertEqual(pressed, try picture(of: button))
    }

    @MainActor private func picture(of button: IconButton) throws -> Data {
        button.layoutIfNeeded()
        let picture = UIGraphicsImageRenderer(size: button.bounds.size).image { button.layer.render(in: $0.cgContext) }
        return try XCTUnwrap(picture.pngData())
    }
    #endif
}
