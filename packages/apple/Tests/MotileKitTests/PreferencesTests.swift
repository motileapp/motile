import XCTest

@testable import MotileKit

/// The account's preferences as the core sends them, and this device's own from before.
final class PreferencesTests: XCTestCase {
    private var defaults: UserDefaults!

    override func setUp() {
        defaults = UserDefaults(suiteName: "PreferencesTests")
        defaults.removePersistentDomain(forName: "PreferencesTests")
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: "PreferencesTests")
    }

    func testAValueOfAnotherTypeHasItsDefault() throws {
        let preferences = Preferences(defaults: defaults)
        let sent = """
            {"send.steers": 1, "sidebar.workingShelf": false, "new.access": null,
             "linear.filter": {"mine": false, "states": "started"},
             "linear.choices": {"a": {"workspace": "w"}, "b": 3, "c": {"workspace": 5, "team": "t"}},
             "panel.launcher": ["diff", 4, "files"]}
            """
        XCTAssertTrue(preferences.received(try JSONSerialization.jsonObject(with: Data(sent.utf8)) as! JSON))
        XCTAssertTrue(preferences.bool("send.steers", or: true))
        XCTAssertFalse(preferences.bool("sidebar.workingShelf", or: true))
        XCTAssertNil(preferences.string("new.access"))
        XCTAssertEqual(preferences.decoded("linear.filter"), TrackerFilter(mine: false, states: ["unstarted", "started"], folded: []))
        XCTAssertEqual(
            preferences.entries("linear.choices"),
            ["a": TrackerPick(workspace: "w", team: nil), "c": TrackerPick(workspace: nil, team: "t")])
        XCTAssertEqual(preferences.strings("panel.launcher"), ["diff", "files"])
        XCTAssertFalse(preferences.received(preferences.values), "the same preferences again change nothing")
    }

    func testStartsFromWhatTheCoreSentLastTime() {
        defaults.set(false, forKey: "send.steers")
        let preferences = Preferences(defaults: defaults)
        XCTAssertFalse(preferences.bool("send.steers", or: true), "before the core ever sent them, this device's own")
        _ = preferences.received(["send.steers": true])
        XCTAssertTrue(Preferences(defaults: defaults).bool("send.steers", or: false))
    }

    func testWhatTheCoreSentBeforeAChangeDoesNotUndoIt() {
        let preferences = Preferences(defaults: defaults)
        _ = preferences.received(["new.serverGroup-motile": "minis", "new.project": "a"])
        preferences.set("new.serverGroup-motile", nil)
        preferences.set("new.serverGroup-motile", "minis")
        preferences.set("new.project", "b")
        _ = preferences.received(["new.project": "a", "send.steers": false])
        XCTAssertEqual(preferences.string("new.serverGroup-motile"), "minis")
        XCTAssertEqual(preferences.string("new.project"), "b")
        XCTAssertFalse(preferences.bool("send.steers", or: true), "what this device didn't change is the account's")

        preferences.answered("new.serverGroup-motile")
        _ = preferences.received([:])
        XCTAssertEqual(preferences.string("new.serverGroup-motile"), "minis", "one of its two changes is still unanswered")
        preferences.answered("new.serverGroup-motile")
        preferences.answered("new.project")
        _ = preferences.received(["new.project": "c"])
        XCTAssertNil(preferences.string("new.serverGroup-motile"))
        XCTAssertEqual(preferences.string("new.project"), "c", "once answered, the account's again")
    }

    func testSeedsOnlyWhatThisDeviceKept() throws {
        defaults.set(false, forKey: "transcript.turnChanges")
        defaults.set("supervised", forKey: "new.access")
        defaults.set("opus", forKey: "new.model-studio")
        defaults.set(["files", "diff"], forKey: "panel.launcher")
        defaults.set(["p": "squash"], forKey: "pullRequest.methods")
        defaults.set(try JSONEncoder().encode(TrackerFilter(mine: false)), forKey: "ricrac.filter")
        defaults.set(Date(), forKey: "new.project")
        defaults.set(true, forKey: "sidebar.doneExpanded")
        let seeds = Preferences.seeds(from: defaults)
        XCTAssertEqual(
            Set(seeds.keys),
            ["transcript.turnChanges", "new.access", "new.model-studio", "panel.launcher", "pullRequest.methods", "ricrac.filter"])
        XCTAssertEqual(seeds["transcript.turnChanges"] as? Bool, false)
        XCTAssertEqual((seeds["ricrac.filter"] as? JSON)?["mine"] as? Bool, false)
        XCTAssertTrue(JSONSerialization.isValidJSONObject(seeds))
    }
}
