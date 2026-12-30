import XCTest

@testable import MotileKit

/// Previous Thread and Next Thread go through the threads as the sidebar lists them.
final class ThreadStepsTests: XCTestCase {
    private static let suite = "ThreadStepsTests"
    private var store: AppStore!

    override func setUp() {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        clear()
        let defaults = UserDefaults(suiteName: Self.suite)!
        store = AppStore(defaults: defaults, draftTexts: DraftTexts(settings: defaults, suite: Self.suite + ".drafts"))
        store.startBeside()
        tell(["type": "servers", "servers": [["id": "studio", "name": "studio", "state": "connecting"] as JSON]])
    }

    override func tearDown() {
        store = nil
        clear()
    }

    private func clear() {
        [Self.suite, Self.suite + ".drafts"].forEach(UserDefaults.standard.removePersistentDomain)
    }

    private func tell(_ event: JSON) {
        store.core.decode?(event)?()
    }

    /// The server's threads, each with its section, in the order they are listed.
    private func list(_ threads: [(id: String, section: String)]) {
        let all: [JSON] = threads.enumerated().map { index, thread in
            [
                "id": thread.id, "server_id": "studio", "project_id": "api", "title": thread.id, "section": thread.section, "created_at": 1.0,
                "running": thread.section == "working", "position": Double(100 - index), "working_position": Double(100 - index),
            ]
        }
        tell(["type": "threads", "server_id": "studio", "threads": all])
    }

    /// A draft with this written in it, as it was left. Its id.
    private func write(_ text: String) -> String {
        store.newThread()
        store.draft = text
        guard case .draft(let id) = store.selection else { return "" }
        return id
    }

    private func close(_ key: String) {
        UserDefaults(suiteName: Self.suite)!.set(false, forKey: key)
    }

    private func open(_ key: String) {
        UserDefaults(suiteName: Self.suite)!.set(true, forKey: key)
    }

    private var opened: String {
        switch store.selection { case .draft(let id), .thread(let id): id }
    }

    private func steps(_ command: String, _ count: Int) -> [String] {
        (0..<count).map { _ in
            _ = store.perform(command)
            return opened
        }
    }

    func testStepsGoRoundThroughTheWorkingThreads() {
        list([("a", "active"), ("b", "active"), ("c", "working"), ("d", "working")])
        store.select(.thread("a"))
        XCTAssertEqual(steps("thread.next", 4), ["b", "c", "d", "a"])
        XCTAssertEqual(steps("thread.previous", 4), ["d", "c", "b", "a"])
    }

    func testStepsAndJumpsGoThroughTheDrafts() {
        list([("a", "active"), ("b", "active")])
        let draft = write("Look into the sync")
        store.select(.thread("a"))
        XCTAssertEqual(steps("thread.previous", 2), [draft, "b"])
        XCTAssertEqual(steps("thread.next", 2), [draft, "a"])
        XCTAssertEqual(steps("thread.jump.1", 1), [draft])
        XCTAssertEqual(steps("thread.jump.3", 1), ["b"])
    }

    func testAShelfsThreadsAreSteppedThroughOnceItIsOpen() {
        list([("a", "active"), ("b", "snoozed"), ("c", "archived")])
        store.select(.thread("a"))
        XCTAssertEqual(steps("thread.next", 1), ["a"])
        XCTAssertFalse(store.perform("thread.jump.2"))
        open("sidebar.snoozedExpanded")
        open("sidebar.doneExpanded")
        XCTAssertEqual(steps("thread.next", 3), ["b", "c", "a"])
        XCTAssertEqual(steps("thread.jump.2", 1), ["b"])
    }

    func testTheOpenThreadKeepsItsPlaceOnAClosedShelf() {
        list([("a", "active"), ("b", "working"), ("c", "working"), ("d", "archived")])
        close("sidebar.workingExpanded")
        open("sidebar.doneExpanded")
        store.select(.thread("c"))
        XCTAssertEqual(steps("thread.next", 2), ["d", "a"])
        store.select(.thread("c"))
        XCTAssertEqual(steps("thread.previous", 1), ["a"])
        store.select(.thread("c"))
        XCTAssertEqual(steps("thread.jump.2", 1), ["d"])
    }

    func testArchivingGoesDownToTheWorkingThreadsAndNoFurther() {
        list([("a", "active"), ("b", "active"), ("c", "working"), ("d", "snoozed"), ("e", "archived")])
        store.select(.thread("a"))
        XCTAssertEqual(steps("thread.done", 2), ["b", "c"])
        XCTAssertEqual(steps("thread.undo", 1), ["b"])
        list([("a", "active"), ("d", "snoozed"), ("e", "archived")])
        store.select(.thread("a"))
        _ = store.perform("thread.done")
        guard case .draft = store.selection else { return XCTFail("opened \(opened)") }
    }

    func testArchivingAThreadOpensTheBotBelowIt() {
        list([("a", "active"), ("b", "working")])
        let bot: JSON = [
            "id": "scout", "chat_id": "chat", "server_id": "studio", "name": "Scout", "created_at": 1.0, "section": "working", "running": true,
            "working_position": 200.0,
        ]
        tell(["type": "bots", "server_id": "studio", "bots": [bot]])
        store.select(.thread("a"))
        XCTAssertEqual(steps("thread.done", 1), ["chat"])
    }

    func testAStepClosesTheSettingsOverTheThread() {
        list([("a", "active"), ("b", "active")])
        store.select(.thread("a"))
        store.settings = .keyboard
        XCTAssertEqual(steps("thread.next", 1), ["b"])
        XCTAssertNil(store.settings)
    }
}
