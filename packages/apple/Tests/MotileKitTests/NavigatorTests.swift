import Foundation
import XCTest

@testable import MotileKit

/// The dropdowns' keys do what `fixtures/navigator.json` says, as the GPUI and Android apps' do.
final class NavigatorTests: XCTestCase {
    private static let cases = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("fixtures/navigator.json")

    func testFollowsTheSharedCases() throws {
        let cases = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: Self.cases)) as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for test in cases {
            let name = test["name"] as? String ?? ""
            let items = (test["items"] as? [Any] ?? []).map { item -> NavItem in
                if let label = item as? String { return NavItem(label) }
                let item = item as? [String: Any] ?? [:]
                return NavItem(item["label"] as? String ?? "", enabled: !(item["disabled"] as? Bool ?? false))
            }
            let mode = Self.mode(test["search"] as? [String: Bool])
            let open = test["open"] as? [String: Any] ?? [:]
            var navigator = Navigator()
            navigator.open(items: items, chosen: open["chosen"] as? Int, fromKeys: open["keys"] as? Bool ?? false)
            var now = ContinuousClock.now
            for (at, step) in (test["steps"] as? [[String: Any]] ?? []).enumerated() {
                if let wait = step["wait"] as? Int {
                    now = now.advanced(by: .milliseconds(wait))
                }
                if let index = step["hover"] as? Int {
                    navigator.hover(index, items: items)
                }
                if let index = step["leave"] as? Int {
                    navigator.leave(index)
                }
                if let pressed = step["key"] as? String {
                    let got = navigator.key(Self.key(pressed), items: items, mode: mode, now: now)
                    if let expected = step["outcome"] as? String {
                        XCTAssertEqual(Self.outcome(got), expected, "\(name): step \(at)")
                    }
                }
                if step.keys.contains("highlighted") {
                    XCTAssertEqual(navigator.highlighted, step["highlighted"] as? Int, "\(name): step \(at)")
                }
            }
        }
    }

    private static func key(_ name: String) -> NavKey {
        switch name {
        case "up": .up
        case "down": .down
        case "home": .home
        case "end": .end
        case "enter": .enter
        case "space": .space
        case "escape": .escape
        case "tab": .tab
        case "left": .left
        case "right": .right
        default: .char(name)
        }
    }

    private static func outcome(_ outcome: NavOutcome) -> String {
        switch outcome {
        case .moved: "moved"
        case .activate(let index): "activate \(index)"
        case .close: "close"
        case .into: "into"
        case .out: "out"
        case .ignored: "ignored"
        }
    }

    private static func mode(_ search: [String: Bool]?) -> NavMode {
        guard let search else { return .menu }
        return .search(atStart: search["at_start"] ?? true, atEnd: search["at_end"] ?? true, empty: search["empty"] ?? true)
    }
}
