import XCTest

@testable import MotileKit

/// What `server_path` does to the store, against a `servers` event that says the same.
final class RoundTripTests: XCTestCase {
    private static let suites = ["RoundTripTests", "RoundTripTests.drafts"]

    override func setUp() {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        Self.suites.forEach { UserDefaults.standard.removePersistentDomain(forName: $0) }
    }

    override func tearDown() {
        Self.suites.forEach { UserDefaults.standard.removePersistentDomain(forName: $0) }
    }

    private func store(_ servers: [JSON]) -> AppStore {
        let defaults = UserDefaults(suiteName: Self.suites[0])!
        let store = AppStore(defaults: defaults, draftTexts: DraftTexts(settings: defaults, suite: Self.suites[1]))
        tell(store, ["type": "servers", "servers": servers])
        return store
    }

    private func tell(_ store: AppStore, _ event: JSON) {
        store.decode(event)?()
    }

    private func server(_ id: String, _ state: String = "connected", path: String? = nil, roundTrip: Int? = nil, removed: Bool = false) -> JSON {
        [
            "id": id, "name": id, "short_name": id, "state": state, "removed": removed, "path": path ?? NSNull(), "rtt_ms": roundTrip ?? NSNull(),
            "error": state == "connected" ? NSNull() : "It stopped answering.",
        ]
    }

    private func path(_ id: String, _ path: String?, _ roundTrip: Int?) -> JSON {
        ["type": "server_path", "server_id": id, "path": path ?? NSNull(), "rtt_ms": roundTrip ?? NSNull()]
    }

    private func assertSame(_ store: AppStore, as servers: [JSON], line: UInt = #line) {
        let anew = self.store(servers)
        XCTAssertEqual(store.servers, anew.servers, line: line)
        XCTAssertEqual(store.removedServers, anew.removedServers, line: line)
        XCTAssertEqual(store.roundTrips, anew.roundTrips, line: line)
    }

    func testAnotherPathLeavesTheServersAsAllOfThemToldAnewWould() {
        let (vibe, gone) = (server("vibe", path: "relay", roundTrip: 70), server("gone", "disconnected", removed: true))
        let store = store([server("studio", path: "relay", roundTrip: 80), vibe, gone])
        XCTAssertEqual(store.servers.reach(store.roundTrips), "Relay · 80 ms")

        tell(store, path("studio", "direct", 12))
        assertSame(store, as: [server("studio", path: "direct", roundTrip: 12), vibe, gone])
        XCTAssertEqual(store.servers.reach(store.roundTrips), "Mixed · 70 ms")

        tell(store, path("studio", nil, nil))
        assertSame(store, as: [server("studio"), vibe, gone])

        let later = [server("studio", "off"), vibe, gone]
        tell(store, ["type": "servers", "servers": later])
        assertSame(store, as: later)
    }

    func testThePathOfAServerItDoesNotKnowChangesNothing() {
        let servers = [server("studio", path: "direct", roundTrip: 12)]
        let store = store(servers)
        tell(store, path("vibe", "relay", 80))
        assertSame(store, as: servers)
    }

    func testAnOutageAnotherToastHeldBackShowsWithTheNextPath() {
        let store = store([server("studio", path: "direct", roundTrip: 12), server("vibe", "disconnected"), server("lab", "disconnected")])
        XCTAssertEqual(store.toast?.serverID, "vibe")
        store.dismissToast()
        XCTAssertNil(store.toast)

        tell(store, path("studio", "direct", 13))
        XCTAssertEqual(store.toast?.serverID, "lab")
    }
}
