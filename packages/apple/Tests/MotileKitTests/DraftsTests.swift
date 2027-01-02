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

    /// The drafts that are kept, as the client would launch with them.
    private func kept() -> [ThreadDraft] {
        defaults.data(forKey: "threadDrafts").flatMap { try? JSONDecoder().decode([ThreadDraft].self, from: $0) } ?? []
    }

    /// The first window's store and another's beside it, once the core has told both what it has.
    private func openTwo() -> (AppStore, AppStore) {
        let first = launch()
        connect(first)
        let second = AppStore(beside: first)
        connect(second)
        return (first, second)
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

    func testAnotherWindowOpensOnAnEmptyDraftOfItsOwn() {
        let (first, second) = openTwo()
        let mine = first.selectedDraft!
        XCTAssertNotEqual(second.draftKey, mine.id)
        XCTAssertEqual(second.selectedDraft?.projectID, mine.projectID)
        first.draft = "Mine"
        second.openEmptyDraft()
        let theirs = write("Theirs", in: second)
        second.openEmptyDraft()
        XCTAssertEqual(texts.all[mine.id], "Mine")
        XCTAssertEqual(texts.all[theirs.id], "Theirs")

        second.windowClosed()
        let next = launch()
        XCTAssertEqual(next.selection, .draft(mine.id))
        XCTAssertEqual(next.draft, "Mine")
        next.openEmptyDraft()
        XCTAssertEqual(Set(previews(next)), ["Mine", "Theirs"])
    }

    func testLeavingAnEmptyDraftNeverTakesWhatAnotherWindowHasInIt() {
        let first = launch()
        let empty = first.selectedDraft!
        first.setAccess(.supervised)
        // What two windows share after a launch of the version before.
        let second = AppStore(beside: first, restoring: empty.id)
        XCTAssertNotEqual(second.draftKey, empty.id)
        connect(second)
        XCTAssertEqual(kept().first { $0.id == empty.id }?.access, .supervised, "one the other window shows isn't dropped")

        second.openEmptyDraft()
        first.draft = "Typed since"
        write("Elsewhere", in: second)
        XCTAssertEqual(texts.all[empty.id], "Typed since")
        XCTAssertEqual(launch().draft, "Typed since")
    }

    func testNewThreadsAndWindowsPileUpNoEmptyDrafts() {
        let (first, second) = openTwo()
        for _ in 0..<5 {
            for store in [first, second] {
                store.openEmptyDraft()
                write("Written", in: store)
                store.openEmptyDraft()
                store.discard(store.threadDrafts.first { store.drafts[$0.id] != nil }!)
                store.endUndo()
            }
        }
        XCTAssertEqual(Set(kept().map(\.id)), [first.draftKey, second.draftKey])
        for _ in 0..<5 {
            let another = AppStore(beside: first)
            connect(another)
            another.windowClosed()
        }
        XCTAssertEqual(Set(kept().map(\.id)), [first.draftKey, second.draftKey], "a closed window leaves none")
        XCTAssertEqual(previews(first) + previews(second), [])
        let next = launch()
        connect(next)
        XCTAssertEqual(kept().map(\.id), [next.draftKey])
    }

    func testAWindowKeepsTheSettingsAnotherGaveADraft() {
        let first = launch()
        let draft = write("Mine", in: first)
        let second = AppStore(beside: first)
        first.setAccess(.supervised)
        first.setDraftWorktree(true)
        second.setAccess(.full)
        write("Theirs", in: second)
        let saved = kept().first { $0.id == draft.id }
        XCTAssertEqual(saved?.access, .supervised)
        XCTAssertEqual(saved?.worktree, true)

        second.select(.draft(draft.id))
        second.setDraftBase("main")
        XCTAssertEqual(second.selectedDraft?.access, .supervised)
        XCTAssertEqual(kept().first { $0.id == draft.id }?.worktree, true)
    }

    func testAWindowOpensADraftAndAThreadAsAnotherLeftThem() {
        let (first, second) = openTwo()
        for store in [first, second] { tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("t")]]) }
        let draft = write("Written", in: first)
        let third = AppStore(beside: first)
        first.draft = "Written on"
        first.openEmptyDraft()
        third.select(.draft(draft.id))
        XCTAssertEqual(third.draft, "Written on")

        first.setText("A follow-up", for: "t")
        second.select(.thread("t"))
        XCTAssertEqual(second.draft, "A follow-up")
        first.setText("Beside", for: "side")
        second.showSideChat("side")
        XCTAssertEqual(second.drafts["side"], "Beside")
        second.draft = ""
        second.openEmptyDraft()
        first.select(.thread("t"))
        XCTAssertEqual(first.draft, "", "what the other window sent doesn't come back")
    }

    func testGoingBackFromAnEarlierSideChatShowsTheOneBeingWritten() {
        let store = launch()
        connect(store)
        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("t"), thread("earlier")]])
        store.select(.thread("t"))
        defer { store.rightPanel.forget("t") }
        store.openSideChat("written")
        store.setText("Are we using", for: "written")
        store.switchSideChat(from: "written", to: "earlier")
        XCTAssertEqual(store.rightPanel.tabs.active, .sideChat("earlier"))
        store.showSideChats(from: "earlier")
        XCTAssertEqual(store.rightPanel.tabs.active, .sideChat("written"))
        XCTAssertEqual(store.drafts["written"], "Are we using")

        store.setText("", for: "written")
        store.switchSideChat(from: "written", to: "earlier")
        store.showSideChats(from: "earlier")
        XCTAssertNotEqual(store.rightPanel.tabs.active, .sideChat("written"), "one with nothing in it isn't kept")
    }

    /// A connected store with the thread `t` open, and another side chat of it.
    private func openBesideASideChat() -> AppStore {
        let store = launch()
        connect(store)
        let earlier = thread("earlier").merging(["parent": ["thread_id": "t", "side": true] as JSON]) { $1 }
        tell(store, ["type": "threads", "server_id": "studio", "threads": [thread("t"), earlier]])
        store.select(.thread("t"))
        return store
    }

    func testASideChatOpensWithItsFirstMessageOnItsWayAndKeepsItUntilItsRowsCome() {
        let store = openBesideASideChat()
        defer { store.rightPanel.forget("t") }
        store.openStartedSideChat(["thread_id": "side", "side_chat_of": "t", "message_id": "m", "text": "How close are we?"], attached: [])
        XCTAssertEqual(store.rightPanel.tabs.active, .sideChat("side"))
        XCTAssertEqual(store.sideChat?.sending?.text, "How close are we?")
        XCTAssertEqual(store.sideChat?.transcript.hasPending, true)
        XCTAssertEqual(store.sideChat?.activity.running, true)
        store.setText("And then?", for: "side")
        XCTAssertFalse(store.canSend(.sideChat(store.sideChat!)), "nothing goes before the message that starts it")

        let started = thread("side").merging(["parent": ["thread_id": "t", "side": true] as JSON]) { $1 }
        tell(store, ["type": "thread_upsert", "thread": started])
        XCTAssertEqual(store.sideChat?.opened, true)
        XCTAssertEqual(store.sideChat?.transcript.hasPending, true)
        XCTAssertEqual(store.sideChat?.activity.running, true)
    }

    func testASideChatOpenedAgainShowsItsFirstMessageUntilItIsGivenBack() {
        let store = openBesideASideChat()
        defer { store.rightPanel.forget("t") }
        let message: JSON = [
            "id": "m", "server_id": "studio", "thread_id": "side", "new_thread": ["id": "side"] as JSON, "text": "How close are we?",
            "attachments": [String](), "sent_at": 5.0,
        ]
        tell(store, ["type": "outbox", "messages": [message]])
        store.openSideChat("side")
        store.showSideChat("side")
        XCTAssertEqual(store.sideChat?.transcript.hasPending, true)
        XCTAssertEqual(store.sideChat?.activity.startedAt, 5)

        tell(store, ["type": "unsent", "message": message, "error": "That thread is no longer on your server."])
        XCTAssertNil(store.sideChat?.sending)
        XCTAssertEqual(store.sideChat?.transcript.hasPending, false)
        XCTAssertEqual(store.sideChat?.activity.running, false)
        XCTAssertEqual(store.drafts["side"], "How close are we?")
    }

    func testALaterMessageOfASideChatShowsItsAgentAtWorkUntilItIsGivenBack() {
        let store = openBesideASideChat()
        defer { store.rightPanel.forget("t") }
        store.openSideChat("earlier")
        store.showSideChat("earlier")
        store.setText("And then?", for: "earlier")
        store.sendInSideChat()
        XCTAssertEqual(store.sideChat?.transcript.hasPending, true)
        XCTAssertEqual(store.sideChat?.activity.running, true)
        XCTAssertEqual(store.sideChat?.transcript.activity.running, true)

        let message: JSON = [
            "id": "m", "server_id": "studio", "thread_id": "earlier", "text": "And then?", "attachments": [String](), "sent_at": 5.0,
        ]
        tell(store, ["type": "unsent", "message": message, "error": "That thread is no longer on your server."])
        XCTAssertEqual(store.sideChat?.transcript.hasPending, false)
        XCTAssertEqual(store.sideChat?.activity, Activity())
        XCTAssertEqual(store.sideChat?.transcript.activity, Activity())
    }

    func testSideWithoutAQuestionWaitsForOne() {
        let store = openBesideASideChat()
        defer { store.rightPanel.forget("t") }
        store.openStartedSideChat(["thread_id": "side", "side_chat_of": "t", "message_id": NSNull()], attached: [])
        XCTAssertEqual(store.rightPanel.tabs.active, .sideChat("side"))
        XCTAssertNil(store.sideChat?.sending)
    }

    func testDiscardingADraftLeavesItToTheWindowThatShowsIt() {
        let first = launch()
        let draft = write("Shown", in: first)
        let second = AppStore(beside: first)
        second.discard(draft)
        second.performUndo()
        XCTAssertEqual(texts.all[draft.id], "Shown")
        XCTAssertEqual(kept().filter { $0.id == draft.id }.count, 1)

        second.discard(draft)
        second.endUndo()
        XCTAssertEqual(launch().draft, "Shown")

        first.openEmptyDraft()
        let third = AppStore(beside: first)
        third.discard(draft)
        third.endUndo()
        XCTAssertNil(texts.all[draft.id])
        XCTAssertNil(kept().first { $0.id == draft.id })
        first.select(.draft(draft.id))
        XCTAssertEqual(first.draft, "Shown", "a window that still lists it can open it")
        XCTAssertEqual(launch().draft, "Shown")
    }

    func testAMessageGivenBackGoesBeforeWhatWasWrittenSinceInAnyWindow() {
        let first = launch()
        connect(first)
        tell(first, ["type": "threads", "server_id": "studio", "threads": [thread("t")]])
        first.setText("Greet", for: "t")
        let second = AppStore(beside: first)
        first.setText("And wave", for: "t")
        let message: JSON = ["id": "m", "server_id": "studio", "thread_id": "t", "text": "Greet"]
        for store in [first, second] {
            store.core.decode = { [weak store] in store?.decode($0) }
            tell(store, ["type": "unsent", "message": message, "error": "Refused"])
        }
        XCTAssertEqual(texts.all["t"], "Greet\n\nAnd wave")
        XCTAssertEqual(second.drafts["t"], "Greet\n\nAnd wave")
    }

    func testEachWindowComesBackWithItsDraft() {
        let (first, second) = openTwo()
        second.setAccess(.supervised)
        first.setAccess(.full)
        second.windowClosed(opensAgain: true)
        let (main, beside) = (first.draftKey, second.draftKey)
        let next = AppStore(
            defaults: defaults, draftTexts: DraftTexts(settings: defaults, suite: Self.suites[1]), reopening: [beside])
        connect(next)
        XCTAssertEqual(next.selection, .draft(main))
        let another = AppStore(beside: next, restoring: beside)
        connect(another)
        XCTAssertEqual(another.selection, .draft(beside))
        XCTAssertEqual(another.composerAccess, .supervised)
    }

    func testAWindowKeepsThePanelTabsAnotherOpenedInItsDraft() {
        let tabs = UserDefaults.standard.data(forKey: "panel.tabs")
        defer { UserDefaults.standard.set(tabs, forKey: "panel.tabs") }
        let (first, second) = openTwo()
        write("Mine", in: first)
        first.rightPanel.open(.terminal("shell"))
        second.rightPanel.open(.files)
        XCTAssertEqual(launch().rightPanel.terminals(of: first.draftKey), ["shell"])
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

    func testARemovedFileTakesItsMarksWithItAndTheOthersCountAnew() {
        let store = launch()
        let draft = write("Make [Image #1] like [Image #2]", in: store)
        let files = ["/tmp/a.png", "/tmp/b.png"].map { Attachment(file: URL(filePath: $0), serverID: "studio") }
        store.attachmentsByKey[draft.id] = files
        store.removeAttachment(files[0].id)
        XCTAssertEqual(store.draft, "Make like [Image #1]")
        XCTAssertEqual(store.attachments.map(\.name), ["b.png"])
        store.openEmptyDraft()
        XCTAssertEqual(previews(store), ["Make like"], "a preview shows no files")
    }

    func testAFileIsMarkedOnlyInAMessageWithSomethingWritten() {
        let files = ["a.png", "demo.mov", "notes.pdf"].map { Attachment(file: URL(filePath: "/tmp/\($0)"), serverID: "studio") }
        for (written, marked) in [("", []), (" \n", []), ("[Image #1] ", []), ("Make it like", ["[Image #1]", "[Video #1]", "[File #1]"])] {
            let store = launch()
            connect(store)
            let draft = write(written, in: store)
            store.attachmentsByKey[draft.id] = files
            store.attach(files.compactMap(\.file))
            XCTAssertEqual(store.takeAddedMarks(.main).map(\.written), marked, "in “\(written)”")
        }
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
