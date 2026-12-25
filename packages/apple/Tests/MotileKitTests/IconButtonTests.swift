#if os(macOS)
import AppKit
import XCTest

@testable import MotileKit

/// AppKit adds no look of its own to a pressed button, which looks as it does under the pointer.
final class IconButtonTests: XCTestCase {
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
}
#endif
