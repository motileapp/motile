import XCTest

@testable import MotileKit

/// The sidebar's lists leave out the threads agents started, wherever their parents are.
final class ThreadListsTests: XCTestCase {
    private func thread(_ id: String, position: Double, parentServer: String?? = .none) -> ThreadInfo {
        var json: JSON = ["id": id, "server_id": "ymini", "created_at": 1.0, "position": position, "section": "active"]
        if case .some(let server) = parentServer {
            json["parent"] = ["thread_id": "parent", "server": server as Any] as JSON
        }
        return ThreadInfo(json: json)
    }

    private func relist(_ lists: inout [ThreadSection: [ThreadInfo]], from before: ThreadInfo?, to thread: ThreadInfo?) {
        ThreadInfo.relist(from: before, to: thread) { section, change in change(&lists[section, default: []]) }
    }

    func testTheThreadsAfterOneNeverGoBackToTheTop() {
        let listed = [thread("first", position: 3), thread("second", position: 2), thread("third", position: 1)]
        XCTAssertEqual(ThreadInfo.following("first", in: listed), ["second", "third"])
        XCTAssertEqual(ThreadInfo.following("third", in: listed), [])
        XCTAssertEqual(ThreadInfo.following("archived", in: listed), [])
        XCTAssertEqual(ThreadInfo.following(nil, in: listed), [])
    }

    func testCommandsShareAKeyWhereverEachApplies() {
        func rule(_ command: String, when: String) -> JSON {
            let keys: JSON = ["key": "enter", "command": true, "control": false, "option": false, "shift": false]
            return ["command": command, "shortcut": keys, "when": ["type": "name", "name": when] as JSON, "caps": ["⌘", "↩"]]
        }
        let shortcuts = Shortcuts(json: ["rules": [rule("next", when: "threadOpen"), rule("alternate", when: "turnRunning")]])
        XCTAssertTrue(shortcuts.shareKeys("next", with: ["steer", "alternate"]))
        XCTAssertFalse(shortcuts.shareKeys("next", with: ["steer"]))
        XCTAssertFalse(shortcuts.shareKeys("missing", with: ["alternate"]))
    }

    func testAThreadSaysWhatItsLastTurnRanWithAndANewOneWhatItsFirstWill() {
        var json: JSON = ["id": "t", "agent": "codex", "agent_account": "codex", "model": "gpt-6.2-sol"]
        let first = RunSettings(agent: .codex, account: "codex", model: "gpt-6.2-sol", effort: nil)
        XCTAssertEqual(ThreadInfo(json: json).ran, first)
        json["last_run"] = ["agent": "claude", "agent_account": "work", "model": "claude-opus-5-5", "effort": "high"] as JSON
        let last = RunSettings(agent: .claude, account: "work", model: "claude-opus-5-5", effort: "high")
        XCTAssertEqual(ThreadInfo(json: json).ran, last)
    }

    func testAPickIsWhatTheNextMessageRunsWithAndLeavesWhatTheThreadRuns() {
        var json: JSON = ["id": "t", "agent": "claude", "agent_account": "claude", "model": "claude-opus-5-5"]
        XCTAssertEqual(ThreadInfo(json: json).next, ThreadInfo(json: json).runs)
        json["pick"] = [
            "agent": "codex", "agent_account": "codex", "model": "gpt-6.1-sol", "switches_to": ["agent": "codex", "label": "6.1-Sol"] as JSON,
        ] as JSON
        let picked = ThreadInfo(json: json)
        XCTAssertEqual(picked.next, RunSettings(agent: .codex, account: "codex", model: "gpt-6.1-sol", effort: nil))
        XCTAssertEqual(picked.runs.model, "claude-opus-5-5")
        XCTAssertEqual(picked.pick?.switchesTo?.label, "6.1-Sol")
    }

    func testAThreadOnItsWayToAnotherServerCountsAsWorking() {
        var json: JSON = ["id": "t", "server_id": "studio", "section": "working"]
        XCTAssertFalse(ThreadInfo(json: json).unfinished)
        json["moving_to"] = ["label": "Moving to workshop", "under_way": true, "server_id": "w", "server": "workshop"] as JSON
        let moving = ThreadInfo(json: json)
        XCTAssertEqual([moving.unfinished, moving.moving?.underWay], [true, true])
        XCTAssertEqual(moving.awakeSection, .working)
    }

    func testAThreadWhoseParentIsOnAnotherServerIsNotInTheSidebar() {
        XCTAssertTrue(thread("mine", position: 1).inSidebar)
        XCTAssertFalse(thread("here", position: 1, parentServer: .some(nil)).inSidebar)
        XCTAssertFalse(thread("there", position: 1, parentServer: "ymini2").inSidebar)
    }

    func testAListedThreadThatGainsAParentLeavesTheList() {
        let first = thread("first", position: 2)
        let second = thread("second", position: 1)
        var lists: [ThreadSection: [ThreadInfo]] = [.active: [first, second]]
        let started = thread("second", position: 1, parentServer: "ymini2")
        relist(&lists, from: second, to: started)
        XCTAssertEqual(lists[.active]?.map(\.id), ["first"])
    }

    func testAThreadThatArrivesWithAParentIsNeverListed() {
        var lists: [ThreadSection: [ThreadInfo]] = [:]
        let started = thread("there", position: 1, parentServer: "ymini2")
        relist(&lists, from: nil, to: started)
        relist(&lists, from: started, to: nil)
        XCTAssertEqual(lists[.active] ?? [], [])
    }
}
