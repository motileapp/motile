import Observation
import XCTest

@testable import MotileKit

/// What is written and not sent yet: where it is kept, and what the sidebar lists of it.
final class DraftsTests: XCTestCase {
    private static let suites = ["DraftsTests", "DraftsTests.drafts"]
    private var defaults: UserDefaults!
    private var texts: DraftTexts!

    override func setUp() {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        Self.suites.forEach { UserDefaults.standard.removePersistentDomain(forName: $0) }
        defaults = UserDefaults(suiteName: Self.suites[0])
        texts = DraftTexts(settings: defaults, suite: Self.suites[1])
    }

    override func tearDown() {
        Self.suites.forEach { UserDefaults.standard.removePersistentDomain(forName: $0) }
    }

    /// A client's store as it launches, its drafts kept in the tests' own defaults.
    private func launch() -> AppStore {
        AppStore(defaults: defaults, draftTexts: DraftTexts(settings: defaults, suite: Self.suites[1]))
    }

    /// What the version before does with each key typed.
    private func typeInFormer(_ text: String?, for key: String) {
        var kept = defaults.dictionary(forKey: "drafts") as? [String: String] ?? [:]
        kept[key] = text
        defaults.set(kept, forKey: "drafts")
    }

    /// Opens a new thread and writes in it.
    @discardableResult
    private func write(_ text: String, in store: AppStore) -> ThreadDraft {
        store.openEmptyDraft()
        store.draft = text
        return store.selectedDraft!
    }

    private func previews(_ store: AppStore) -> [String] { store.listedDrafts.map(\.preview) }

    /// Whether what `read` reads changes in `change`, as a view that shows it would see.
    private func changes(_ read: () -> Void, in change: () -> Void) -> Bool {
        var changed = false
        withObservationTracking(read) { changed = true }
        change()
        return changed
    }

    /// Tells the store what the core would.
    private func tell(_ store: AppStore, _ event: JSON) {
        store.core.decode?(event)?()
    }

    /// Connects a server with a project and an agent, which the open draft can be sent to.
    private func connect(_ store: AppStore) {
        store.startBeside()
        tell(store, ["type": "servers", "servers": [[
            "id": "studio", "name": "studio", "state": "connected",
            "info": ["models": [["id": "opus", "name": "Opus", "agent": "claude", "account": "claude"]]],
        ] as JSON]])
        tell(store, ["type": "projects", "server_id": "studio", "projects": [["id": "api", "key": "api", "name": "api", "path": "/api"]]])
        tell(store, ["type": "restored"])
    }

    private func thread(_ id: String) -> JSON {
        ["id": id, "server_id": "studio", "project_id": "api", "title": "Greet", "section": "active", "created_at": 1.0]
    }

    // MARK: Where they are kept

    func testDraftsOfTheVersionBeforeMoveOverOnce() {
        typeInFormer("Fix the build", for: "a")
        typeInFormer("Two\nlines", for: "b")
        texts.takeFormer()
        XCTAssertEqual(texts.all, ["a": "Fix the build", "b": "Two\nlines"])

        texts.keep("Fix the build now", for: "a")
        texts.keep("", for: "b")
        texts.takeFormer()
        XCTAssertEqual(texts.all, ["a": "Fix the build now"], "a later launch brings nothing back")
    }

    func testAMoveCutShortStartsOver() {
        typeInFormer("One", for: "a")
        typeInFormer("Two", for: "b")
        texts.keep("One", for: "a")
        texts.takeFormer()
        XCTAssertEqual(texts.all, ["a": "One", "b": "Two"])
    }

    func testTheVersionBeforeHasTheDraftsAndWhatItChangesComesBack() {
        for key in ["same", "changed", "sent"] { texts.keep("Written", for: key) }
        texts.leaveForFormer()
        XCTAssertEqual(defaults.dictionary(forKey: "drafts") as? [String: String], texts.all)

        texts.keep("Typed just before a crash", for: "same")
        typeInFormer("Changed there", for: "changed")
        typeInFormer(nil, for: "sent")
        typeInFormer("New there", for: "new")
        texts.takeFormer()
        XCTAssertEqual(texts.all, ["same": "Typed just before a crash", "changed": "Changed there", "new": "New there"])
    }

    func testSigningOutInTheVersionBeforeForgetsTheDrafts() {
        texts.keep("Written", for: "a")
        texts.leaveForFormer()
        defaults.removeObject(forKey: "drafts")
        texts.takeFormer()
        XCTAssertEqual(texts.all, [:])
    }

    func testTypingWritesNothingToTheClientsOtherDefaults() {
        let store = launch()
        write("Fix", in: store)
        let before = defaults.persistentDomain(forName: Self.suites[0])! as NSDictionary
        store.draft = "Fix the build"
        XCTAssertEqual(defaults.persistentDomain(forName: Self.suites[0])! as NSDictionary, before)
        XCTAssertEqual(texts.all[store.draftKey], "Fix the build", "it is kept with the key that was typed")
    }

    func testDraftsAreThereAfterARestart() {
        let store = launch()
        write("The first", in: store)
        let open = write("The second", in: store)
        let next = launch()
        XCTAssertEqual(next.selection, .draft(open.id))
        XCTAssertEqual(next.draft, "The second")
        XCTAssertEqual(previews(next), previews(store))
        next.openEmptyDraft()
        XCTAssertEqual(previews(next), ["The second", "The first"])
    }

    // MARK: Two windows

    func testAWindowNeitherBringsBackNorErasesAnothersDraft() {
        let first = launch()
        let mine = write("Mine", in: first)
        let second = AppStore(beside: first)
        let theirs = write("Theirs", in: second)
        first.draft = "Mine still"
        XCTAssertEqual(texts.all, [mine.id: "Mine still", theirs.id: "Theirs"])

        second.setText("", for: theirs.id)
        first.draft = "Mine again"
        XCTAssertEqual(texts.all, [mine.id: "Mine again"], "what the other window sent stays gone")
    }

    // MARK: What the sidebar lists

    func testTypingInTheOpenDraftLeavesTheListsAlone() {
        let store = launch()
        let another = write("Another", in: store)
        let open = write("Before", in: store)
        XCTAssertFalse(changes({ _ = store.listedDrafts }, in: { store.draft = "Before it was opened again" }))
        XCTAssertEqual(previews(store), ["Another"], "a new draft is listed once it is left")

        store.openEmptyDraft()
        XCTAssertEqual(previews(store), ["Before it was opened again", "Another"])
        store.select(.draft(open.id))
        store.draft = "Something else"
        XCTAssertEqual(previews(store), ["Before it was opened again", "Another"], "the open one is listed as it was when opened")
        store.draft = ""
        XCTAssertEqual(previews(store), ["Before it was opened again", "Another"])
        store.select(.draft(another.id))
        XCTAssertEqual(previews(store), ["Another"], "one left with nothing in it goes")
    }

    func testTypingInAThreadOrASideChatLeavesTheListsAlone() {
        let store = launch()
        write("Another", in: store)
        store.openEmptyDraft()
        XCTAssertFalse(changes({ _ = store.listedDrafts }, in: { store.setText("On the side", for: "side-chat") }))
        XCTAssertEqual(texts.all["side-chat"], "On the side")
    }

    func testADraftThatIsNotOpenIsListedAsItChanges() {
        let store = launch()
        let left = write("Dictated", in: store)
        store.openEmptyDraft()
        XCTAssertTrue(changes({ _ = store.listedDrafts }, in: { store.setText("Dictated on\nand on", for: left.id) }))
        XCTAssertEqual(previews(store), ["Dictated on"])
        XCTAssertFalse(changes({ _ = store.listedDrafts }, in: { store.setText("Dictated on\nand on and on", for: left.id) }))

        store.setText("", for: left.id)
        XCTAssertEqual(previews(store), [])
        let file = Attachment(file: URL(filePath: "/tmp/a.png"), serverID: "studio")
        XCTAssertTrue(changes({ _ = store.listedDrafts }, in: { store.attachmentsByKey[left.id] = [file] }))
        XCTAssertEqual(previews(store), ["1 attachment"])
        store.attachmentsByKey[left.id]?.append(Attachment(file: URL(filePath: "/tmp/b.png"), serverID: "studio"))
        XCTAssertEqual(previews(store), ["2 attachments"])
        store.attachmentsByKey[left.id] = nil
        XCTAssertEqual(previews(store), [])
    }

    func testADiscardedDraftComesBackWhereItWasWithWhatWasWritten() {
        let store = launch()
        write("The first", in: store)
        let second = write("The second", in: store)
        write("The third", in: store)
        store.openEmptyDraft()
        store.discard(second)
        XCTAssertEqual(previews(store), ["The third", "The first"])
        store.performUndo()
        XCTAssertEqual(previews(store), ["The third", "The second", "The first"])
        XCTAssertEqual(texts.all[second.id], "The second")

        store.discard(second)
        store.endUndo()
        XCTAssertEqual(previews(store), ["The third", "The first"])
        XCTAssertNil(texts.all[second.id])
    }

    func testASentDraftIsListedAsSendingUntilItsThreadTakesItsPlace() {
        let store = launch()
        connect(store)
        write("Another", in: store)
        let sent = write("Greet by name", in: store)
        XCTAssertTrue(store.canSend)
        store.send()
        XCTAssertEqual(store.draft, "")
        XCTAssertNil(texts.all[sent.id])
        XCTAssertEqual((store.startingDrafts + store.listedDrafts).map(\.preview), ["Greet by name", "Another"])

        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread(sent.id)]])
        XCTAssertEqual(store.selection, .thread(sent.id))
        XCTAssertEqual((store.startingDrafts + store.listedDrafts).map(\.preview), ["Another"])
    }

    func testAMessageThatCouldNotBeSentGoesBackToItsDraft() {
        let store = launch()
        connect(store)
        let sent = write("Greet by name", in: store)
        store.send()
        store.openEmptyDraft()
        let message: JSON = [
            "id": "m", "server_id": "studio", "thread_id": sent.id, "new_thread": ["id": sent.id] as JSON, "text": "Greet by name",
        ]
        tell(store, ["type": "unsent", "message": message, "error": "Refused"])
        XCTAssertEqual(texts.all[sent.id], "Greet by name")
        XCTAssertEqual(previews(store), ["Greet by name"])
    }

    func testAnArchivedOrDeletedThreadKeepsWhatWasWrittenInItsComposer() {
        let store = launch()
        connect(store)
        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("t")]])
        store.setText("A follow-up", for: "t")
        store.setArchived(["t"], archived: true)
        store.performUndo()
        store.delete(store.anyThread("t")!)
        store.performUndo()
        XCTAssertEqual(store.drafts["t"], "A follow-up")
        XCTAssertEqual(texts.all["t"], "A follow-up")
        XCTAssertEqual(previews(store), [])
    }

    func testSigningOutForgetsEveryDraft() {
        typeInFormer("From the version before", for: "a")
        let store = launch()
        write("Written", in: store)
        write("More", in: store)
        texts.leaveForFormer()
        store.signOut()
        XCTAssertEqual(previews(store), [])
        XCTAssertEqual(store.draft, "")
        XCTAssertEqual(texts.all, [:])
        XCTAssertNil(defaults.object(forKey: "drafts"))
        XCTAssertEqual(previews(launch()), [])
    }
}
