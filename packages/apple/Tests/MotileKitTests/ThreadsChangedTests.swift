import XCTest

@testable import MotileKit

/// A server that comes back tells only what changed, which must leave the client as its whole list does.
final class ThreadsChangedTests: XCTestCase {
    private static let suites = ["ThreadsChangedTests.whole", "ThreadsChangedTests.changed"]

    /// The same numbers every run.
    private struct Rolls: RandomNumberGenerator {
        var state: UInt64 = 7

        mutating func next() -> UInt64 {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return state ^ (state >> 32)
        }
    }

    override func setUp() {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        for suite in Self.suites { [suite, suite + ".drafts"].forEach(UserDefaults.standard.removePersistentDomain) }
    }

    override func tearDown() {
        for suite in Self.suites { [suite, suite + ".drafts"].forEach(UserDefaults.standard.removePersistentDomain) }
    }

    /// Two clients as they launch: the first is told whole lists, the second what changed.
    private func launch(_ kept: [String: Any] = [:]) -> [AppStore] {
        Self.suites.map { suite in
            let defaults = UserDefaults(suiteName: suite)!
            for (key, value) in kept { defaults.set(value, forKey: key) }
            let store = AppStore(defaults: defaults, draftTexts: DraftTexts(settings: defaults, suite: suite + ".drafts"))
            store.startBeside()
            let servers: [JSON] = ["studio", "spark"].map { ["id": $0, "name": $0, "state": "connecting"] }
            tell(store, ["type": "servers", "servers": servers])
            return store
        }
    }

    private func tell(_ store: AppStore, _ event: JSON) {
        store.core.decode?(event)?()
    }

    private func thread(_ id: String, on server: String = "studio", _ more: JSON = [:]) -> JSON {
        let common: JSON = ["id": id, "server_id": server, "project_id": "api", "title": id, "section": "active", "created_at": 1.0]
        return common.merging(more) { $1 }
    }

    /// The server comes back with `after` where it had `before`.
    private func comeBack(_ stores: [AppStore], on server: String = "studio", from before: [String: JSON], to after: [String: JSON]) {
        tell(stores[0], ["type": "threads", "server_id": server, "threads": Array(after.values)])
        let changed = after.filter { id, thread in before[id].map { !NSDictionary(dictionary: $0).isEqual(to: thread) } ?? true }
        let gone = before.keys.filter { after[$0] == nil }
        tell(stores[1], ["type": "threads_changed", "server_id": server, "threads": Array(changed.values), "gone": gone])
    }

    private func opened(_ store: AppStore) -> String? {
        if case .thread(let id) = store.selection { id } else { nil }
    }

    private func assertAlike(_ stores: [AppStore], _ message: String = "", line: UInt = #line) {
        let (whole, changed) = (stores[0], stores[1])
        XCTAssertEqual(whole.activeThreads, changed.activeThreads, message, line: line)
        XCTAssertEqual(whole.workingThreads, changed.workingThreads, message, line: line)
        XCTAssertEqual(whole.snoozedThreads, changed.snoozedThreads, message, line: line)
        XCTAssertEqual(whole.archivedThreads, changed.archivedThreads, message, line: line)
        XCTAssertEqual(whole.threads, changed.threads, message, line: line)
        XCTAssertEqual(whole.startedThreads, changed.startedThreads, message, line: line)
        XCTAssertEqual(whole.selectedThread, changed.selectedThread, message, line: line)
        XCTAssertEqual(whole.parentThread, changed.parentThread, message, line: line)
        XCTAssertEqual(opened(whole), opened(changed), message, line: line)
        XCTAssertEqual(whole.revealedThreadID, changed.revealedThreadID, message, line: line)
        XCTAssertEqual(whole.workspaceVersion, changed.workspaceVersion, message, line: line)
    }

    func testWhatChangedLeavesTheListsAsTheWholeListDoes() {
        let stores = launch()
        var random = Rolls()
        var held: [String: [String: JSON]] = ["studio": [:], "spark": [:]]
        let sections = ["active", "working", "snoozed", "archived"]
        for round in 0..<40 {
            let server = Bool.random(using: &random) ? "studio" : "spark"
            let before = held[server]!
            for _ in 0..<[0, 1, 5, 150].randomElement(using: &random)! {
                let id = "\(server)-\(Int.random(in: 0..<200, using: &random))"
                guard Int.random(in: 0..<4, using: &random) > 0 else {
                    held[server]![id] = nil
                    continue
                }
                let times = (0..<5).map { _ in Double(Int.random(in: 1..<50, using: &random)) }
                var more: JSON = [
                    "title": "\(round)", "section": sections.randomElement(using: &random)!, "position": times[0], "working_position": times[1],
                    "done_at": times[2], "snoozed_until": times[3], "turn_ended_at": times[4], "running": Bool.random(using: &random),
                ]
                if Bool.random(using: &random) { more["parent"] = ["thread_id": "\(server)-1"] as JSON }
                held[server]![id] = thread(id, on: server, more)
            }
            comeBack(stores, on: server, from: before, to: held[server]!)
            assertAlike(stores, "round \(round)")
            // One is opened or deleted here in between, as the user does.
            guard let id = held[server]!.keys.sorted().randomElement(using: &random), stores[0].threads[id] != nil else { continue }
            for store in stores {
                guard let thread = store.threads[id] else { continue }
                if round % 3 == 0 { store.delete(thread) } else { store.select(.thread(id)) }
                if round % 6 == 0 { store.performUndo() }
            }
            assertAlike(stores, "round \(round), changed here")
        }
    }

    func testHundredsOfThreadsAtOnceLeaveTheListsAsTheWholeListDoes() {
        let stores = launch(["selection": "t7"])
        let sections = ["active", "working", "snoozed", "archived"]
        func list(_ ids: Range<Int>, turnedBy turn: Int) -> [String: JSON] {
            let listed = ids.map { number -> (String, JSON) in
                let at = Double((number + turn) * 7919 % 1009)
                var more: JSON = ["section": sections[(number + turn) % 4], "position": at, "working_position": at, "done_at": at, "snoozed_until": at]
                if number % 5 == 0 { more["parent"] = ["thread_id": "t7"] as JSON }
                return ("t\(number)", thread("t\(number)", more))
            }
            return Dictionary(uniqueKeysWithValues: listed)
        }
        let first = list(0..<600, turnedBy: 0)
        comeBack(stores, from: [:], to: first)
        XCTAssertEqual(stores.map(opened), ["t7", "t7"])
        assertAlike(stores, "a new client")

        for store in stores { ["t10", "t590"].forEach { store.delete(store.threads[$0] ?? store.startedThreads[$0]!) } }
        comeBack(stores, from: first, to: list(8..<580, turnedBy: 1))
        XCTAssertEqual(stores.map(opened), [nil, nil])
        assertAlike(stores, "all of them changed")
        stores.forEach { $0.performUndo() }
        assertAlike(stores, "brought back")
    }

    func testTheThreadOpenAtTheLastLaunchOpensOnceItsServerHasIt() {
        let stores = launch(["selection": "late"])
        comeBack(stores, from: [:], to: ["other": thread("other")])
        XCTAssertEqual(stores.map(opened), [nil, nil])
        comeBack(stores, from: ["other": thread("other")], to: ["other": thread("other"), "late": thread("late")])
        XCTAssertEqual(stores.map(opened), ["late", "late"])
    }

    func testAnOpenThreadThatIsGoneLeavesANewOne() {
        let stores = launch()
        comeBack(stores, from: [:], to: ["open": thread("open")])
        stores.forEach { $0.select(.thread("open")) }
        comeBack(stores, from: ["open": thread("open")], to: [:])
        XCTAssertEqual(stores.map(opened), [nil, nil])
        assertAlike(stores)
    }

    func testADeletedThreadStaysHiddenUntilItsServerHasDeletedIt() {
        let stores = launch()
        let before = ["a": thread("a"), "b": thread("b")]
        comeBack(stores, from: [:], to: before)
        stores.forEach { $0.delete($0.threads["a"]!) }
        let renamed = ["a": thread("a", ["title": "Renamed"]), "b": thread("b")]
        comeBack(stores, from: before, to: renamed)
        XCTAssertEqual(stores.map { $0.activeThreads.map(\.id) }, [["b"], ["b"]])
        stores.forEach { $0.performUndo() }
        XCTAssertEqual(stores.map { $0.threads["a"]?.title }, ["Renamed", "Renamed"])
        assertAlike(stores)

        stores.forEach { $0.delete($0.threads["a"]!) }
        comeBack(stores, from: renamed, to: ["b": thread("b")])
        let kept = Self.suites.map { UserDefaults(suiteName: $0)!.dictionary(forKey: "deletions")?.count }
        XCTAssertEqual(kept, [0, 0])
    }

    func testAThreadAnotherServerHasByNowStays() {
        let stores = launch()
        comeBack(stores, from: [:], to: ["moves": thread("moves")])
        comeBack(stores, on: "spark", from: [:], to: ["moves": thread("moves", on: "spark")])
        comeBack(stores, from: ["moves": thread("moves")], to: [:])
        XCTAssertEqual(stores.map { $0.threads["moves"]?.serverID }, ["spark", "spark"])
    }

    func testASideChatThatWorksShowsBeforeOneThatOnlyMonitors() {
        let store = launch()[0]
        defer { store.rightPanel.forget("main") }
        let beside: JSON = ["thread_id": "main", "side": true]
        let watches = thread("watches", ["parent": beside, "monitoring": true, "created_at": 3.0])
        let works = thread("works", ["parent": beside, "running": true, "created_at": 2.0])
        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("main"), watches, works]])
        store.select(.thread("main"))
        XCTAssertEqual(store.sideChatToShow?.id, "works")
        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("main"), watches]])
        XCTAssertEqual(store.sideChatToShow?.id, "watches")
    }
}
