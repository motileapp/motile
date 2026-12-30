#if os(macOS)
import AppKit

/// A scripted walk through the client, used by CI to take screenshots and to check that the window
/// stays responsive. Runs only when `MOTILE_DEMO=1`.
///
/// It expects an auth server that allows the dev login. Once signed in it writes the install
/// token to `MOTILE_DEMO_TOKEN_FILE`; `scripts/ci-demo.sh` picks it up and starts a server with it,
/// whose agent is `scripts/fake-agent`.
enum DemoDriver {
    private static var started = false

    static func startIfRequested(store: AppStore) {
        let environment = ProcessInfo.processInfo.environment
        guard environment["MOTILE_DEMO"] == "1", !started else { return }
        started = true
        let output = URL(filePath: environment["MOTILE_DEMO_OUTPUT"] ?? NSTemporaryDirectory())
        try? FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
        Task { @MainActor in
            let demo = Demo(store: store, output: output, environment: environment)
            await demo.run()
            NSApp.terminate(nil)
        }
    }
}

@MainActor
private final class Demo {
    let store: AppStore
    let output: URL
    let environment: [String: String]
    var results: [String] = []

    init(store: AppStore, output: URL, environment: [String: String]) {
        self.store = store
        self.output = output
        self.environment = environment
    }

    private var window: NSWindow? {
        NSApp.windows.first { $0.isVisible && $0.canBecomeMain }
    }

    private func wait(_ seconds: Double) async {
        try? await Task.sleep(for: .seconds(seconds))
    }

    /// Waits until the condition holds, and records whether it did.
    @discardableResult
    private func expect(_ what: String, within seconds: Double = 30, _ condition: () -> Bool) async -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        while !condition(), Date() < deadline {
            await wait(0.1)
        }
        let passed = condition()
        results.append("\(passed ? "PASS" : "FAIL") \(what)")
        return passed
    }

    private func shoot(_ name: String) async {
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        await wait(0.7)
        guard let window else { return }
        capture(window, name)
    }

    private func capture(_ window: NSWindow, _ name: String) {
        let process = Process()
        process.executableURL = URL(filePath: "/usr/sbin/screencapture")
        process.arguments = ["-x", "-o", "-l\(window.windowNumber)", output.appending(path: "\(name).png").path]
        try? process.run()
        process.waitUntilExit()
    }

    /// The settings, open over the window and closed again.
    private func shootSettings(_ name: String) async {
        store.openSettings()
        await shoot(name)
        store.closeSettings()
    }

    /// The whole screen, to see the window's glass over what is behind it.
    private func shootScreen(_ name: String) async {
        await wait(0.5)
        let process = Process()
        process.executableURL = URL(filePath: "/usr/sbin/screencapture")
        process.arguments = ["-x", output.appending(path: "\(name).png").path]
        try? process.run()
        process.waitUntilExit()
    }

    private var turnEnded: Bool {
        guard let last = store.transcript.rows.last, case .turnEnd = last.kind else { return false }
        return !store.activity.running
    }

    private var turnEnds: Int {
        let ends = store.transcript.rows.filter { row in
            guard case .turnEnd = row.kind else { return false }
            return true
        }
        return ends.count
    }

    private func send(_ text: String) {
        store.draft = text
        store.send()
    }

    /// What the rows of the queued messages say, in order.
    private var queuedStatuses: [String] {
        store.transcript.rows.compactMap { row in
            guard case .queued(let message) = row.kind else { return nil }
            return message.status
        }
    }

    func run() async {
        await wait(2)
        window?.setFrame(NSRect(x: 60, y: 60, width: 1280, height: 840), display: true)
        await expect("an unlinked Mac is shown the sign-in screen") { store.ready && !store.account.signedIn }
        await shoot("01-sign-in")

        store.devSignIn(email: "demo@motile.app")
        let signedIn = await expect("signing in leads to the install command") { store.account.signedIn && store.enrollToken != nil }
        guard signedIn else { return finish() }
        await shoot("02-connect-server")

        // The install command's token goes to the script, which starts the server with it.
        if let file = environment["MOTILE_DEMO_TOKEN_FILE"], let command = store.enrollToken?.command {
            let token = command.split(separator: " ").last.map(String.init) ?? ""
            try? token.write(toFile: file, atomically: true, encoding: .utf8)
        }
        let connected = await expect("the server appears once the install command has run", within: 90) {
            store.servers.first?.state == .connected
        }
        guard connected else { return finish() }
        await shoot("03-add-project")

        store.addProject()
        await wait(1)
        await shoot("03-add-project-panel")
        store.closePanel()
        await wait(0.6)

        guard let server = store.servers.first else { return finish() }
        store.addProject(serverID: server.id, path: environment["MOTILE_DEMO_PROJECT"] ?? NSTemporaryDirectory())
        await expect("a folder on the server becomes a project") { store.project(store.selectedDraft?.projectID)?.noProject == false }
        await expect("the project's icon is fetched from the server") { store.project(store.selectedDraft?.projectID)?.iconPath != nil }
        store.draft = "Add a rate limiter to the API"
        await shoot("04-new-thread")

        store.openPanel(.projects)
        await wait(0.6)
        await shoot("04-panel-projects")
        store.closePanel()

        store.send()
        await expect("sending the first message opens a thread") { store.selectedThread != nil }
        await wait(1.2)
        await shoot("05-working")
        let streaming = StallMonitor(sampling: output)
        await expect("the turn runs to its end", within: 60) { turnEnded }
        results.append(responsive("a reply streams", streaming))
        await expect("the thread gets a generated title") { store.selectedThread?.title == "Add API Rate Limiting" }
        let first = store.selectedThread?.id ?? ""
        await shoot("06-thread")

        // The finished turn is folded. The fold opens into what the agent did, with the tool
        // calls that followed one another as one row each, and those open into the calls.
        let fold = store.transcript.rows.first { $0.kindName == "fold" }
        await toggle(fold, "the fold of a finished turn")
        scrollTranscript(to: 0)
        await shoot("06-unfolded")
        for group in store.transcript.rows.filter({ $0.kindName == "group" }) {
            await toggle(group, "a group of tool calls")
        }
        let kinds = store.transcript.rows.map(\.kindName)
        results.append("\(kinds.contains("code") && kinds.contains("tool") && kinds.contains("prose") ? "PASS" : "FAIL") the transcript has prose, code and tool calls — \(kinds.count) rows")

        // Opening tool calls shows what they did.
        let toolRows = store.transcript.rows.filter { row in
            guard case .tool(let tool) = row.kind else { return false }
            return tool.verb == "Edited" || tool.verb == "Ran"
        }
        for row in toolRows { transcriptView?.rowToggledExpansion(id: row.id) }
        scrollTranscript(to: 0.12)
        await shoot("06-tool-details")
        for row in toolRows { transcriptView?.rowToggledExpansion(id: row.id) }
        await toggle(fold, "the open fold")

        // A supervised agent asks before it changes or runs something, and the turn waits.
        store.startNewThread()
        store.setAccess(.supervised)
        send("Change greet.py to use an f-string, then run greet.py.")
        await expect("a supervised turn waits for approval before a tool call") {
            store.selectedThread?.needsApproval == true && store.activity.approvals.first?.title == "Edit"
        }
        await shoot("07-approval")
        if let edit = store.activity.approvals.first { store.answer(edit, allow: true) }
        await expect("an allowed tool call runs, and the next one asks") { store.activity.approvals.first?.title == "Bash" }
        if let bash = store.activity.approvals.first { store.answer(bash, allow: false) }
        await expect("a refused tool call is left out, and the turn ends") {
            turnEnded && store.selectedThread?.needsApproval == false
        }
        await shoot("07-answered")

        // A message sent while the agent works waits in the queue until the turn ends. It can be
        // taken back, or sent now: then the agent takes it in the turn that runs.
        store.steers = false
        store.startNewThread()
        store.setAccess(.supervised)
        send("Change greet.py to use an f-string, then run greet.py.")
        await expect("the turn waits before its first tool call") { store.activity.approvals.first?.title == "Edit" }
        send("Use single quotes")
        await expect("a message sent while the agent works waits at the end of the transcript") {
            queuedStatuses == ["Queued"] && store.transcript.rows.last?.kindName == "queued"
        }
        send("Never mind")
        await expect("the next one waits behind it") { queuedStatuses == ["Queued", "Queued"] }
        await shoot("07-queued")
        if let last = store.activity.queued.last { store.takeBack(queued: last.id) }
        await expect("a queued message that is taken back returns to the composer") {
            queuedStatuses.count == 1 && store.draft == "Never mind"
        }
        store.draft = ""
        if let kept = store.activity.queued.first { store.sendNow(queued: kept.id) }
        await expect("a steered message joins the transcript at once") {
            queuedStatuses.isEmpty && store.transcript.rows.filter(\.isUser).count == 2
        }
        if let edit = store.activity.approvals.first { store.answer(edit, allow: true) }
        await expect("the next tool call asks") { store.activity.approvals.first?.title == "Bash" }
        if let bash = store.activity.approvals.first { store.answer(bash, allow: true) }
        await expect("the agent takes a message sent now in the turn that runs") {
            turnEnded && turnEnds == 1 && queuedStatuses.isEmpty && store.transcript.rows.filter(\.isUser).count == 2
        }
        await shoot("07-queue-taken")
        store.preferences.set(AppStore.steersKey, nil)

        // A question the agent asks is answered in place, and the turn goes on with the answer.
        store.startNewThread()
        send("Which color should the button be? Ask me.")
        await expect("a question the agent asks is shown with its options") {
            store.activity.approvals.first?.questions.first?.options.count == 2
        }
        await shoot("07-question")
        if let asked = store.activity.approvals.first, let question = asked.questions.first {
            store.answer(asked, allow: true, answers: [question.text: "Blue"])
        }
        await expect("the agent goes on with the answer") { turnEnded }
        await expect("the question keeps its answer in view past the turn's fold") {
            store.transcript.rows.contains { row in
                guard case .tool(let tool) = row.kind else { return false }
                return tool.asked.first?.answer == "Blue"
            }
        }
        await shoot("07-question-answered")

        // A plan the agent proposes is approved in place, and the agent carries it out.
        store.startNewThread()
        store.setAccess(.full)
        send("Plan the hello function.")
        await expect("a finished plan waits to be implemented") { store.activity.approvals.first?.allowLabel == "Implement" }
        await shoot("07-plan")
        if let plan = store.activity.approvals.first { store.answer(plan, allow: true) }
        await expect("an approved plan is carried out") { turnEnded }

        // An agent that keeps watching after its turn: it takes a message meanwhile, and says by
        // itself what it saw.
        store.startNewThread()
        store.setAccess(.full)
        send("Watch the deploy and tell me when it is healthy.")
        await expect("an agent that watches something is shown as monitoring") {
            store.selectedThread?.monitoring == true && store.activity.monitoring
        }
        await shoot("07-monitoring")
        send("How far is it?")
        await expect("a message sent to a monitoring agent is answered right away") { turnEnds == 2 && store.activity.monitoring }
        await expect("the agent reports what it watched and is done") { turnEnds == 3 && store.selectedThread?.busy == false }
        await shoot("07-monitored")

        // The branch under the composer opens the picker, and a branch made there is checked out
        // on the server.
        if let project = store.composerProject {
            store.showBranches(of: project)
        }
        await wait(1)
        await shoot("07-branches")
        store.showsBranches = false
        if let project = store.composerProject {
            store.switchBranch(of: project, to: "demo/strips", create: true) { _ in }
        }
        await expect("a branch made from the picker is checked out") { store.composerProject?.branch == "demo/strips" }

        // An image the agent shows is fetched from the server and drawn in the reply.
        store.startNewThread()
        send("Show the screenshot of the landing page.")
        await expect("an image the agent shows is a row of its reply") {
            turnEnded && store.transcript.rows.contains { $0.kindName == "media" }
        }
        await wait(1)
        store.refreshMediaStorage()
        await expect("the image is fetched from the server and kept on this Mac") { (store.mediaStorage?.used ?? 0) > 0 }
        await shoot("07-image")

        // The thread's images are gathered in its Media tab.
        let panelOpen = store.rightPanel.isOpen
        store.rightPanel.open(.media)
        await expect("the Media tab lists the image the agent showed") {
            store.transcript.threadID.flatMap { store.threadMedia[$0] }?.count == 1
        }
        await shoot("07-media")
        store.rightPanel.close(.media)

        // The server's screen shows live in its tab, and floats over the thread.
        await expect("the server can show its screen") { store.showsScreen }
        let screenServer = store.panelTarget?.serverID ?? ""
        let framesBefore = ScreenStreams.shared.stream(screenServer).shownFrames
        store.rightPanel.open(.screen)
        await expect("the Screen tab shows the server's screen, decoded") {
            store.screen.shown[screenServer]?.status == .showing && ScreenStreams.shared.stream(screenServer).shownFrames > framesBefore + 10
        }
        await shoot("07-screen")
        store.rightPanel.floatScreen()
        await expect("the screen floats over the thread") {
            store.screen.isFloating(store.panelTarget?.key) && store.screen.shown[screenServer]?.status == .showing
        }
        await wait(1)
        await shoot("07-screen-float")
        store.rightPanel.open(.screen)
        await expect("the floating screen goes back to the panel") { !store.screen.isFloating(store.panelTarget?.key) }
        let framesInTab = ScreenStreams.shared.stream(screenServer).shownFrames
        store.screen.fullScreen = screenServer
        await expect("the screen covers the window, decoded") {
            store.screen.shown[screenServer]?.status == .showing && ScreenStreams.shared.stream(screenServer).shownFrames > framesInTab + 10
        }
        await shoot("07-screen-full")
        store.screen.fullScreen = nil
        store.rightPanel.close(.screen)
        store.rightPanel.isOpen = panelOpen

        // What the agent left in the folder is committed from the top bar in one click, with a
        // message the server has written for it.
        await expect("the git button offers to commit what the agent changed") {
            store.project(store.selectedThread?.projectID)?.gitControl?.quick.action == "commit"
        }
        if let project = store.project(store.selectedThread?.projectID) {
            await shoot("07-git-button")
            store.runQuickGit(in: project)
            await expect("one click commits with a written message") {
                store.toast?.title.hasPrefix("Committed") == true
                    && store.project(project.id)?.gitControl?.quick.action == nil
            }
            await shoot("07-committed")
            store.dismissToast()
        }

        // What a turn changed in its folder is listed under its reply, and opens beside the
        // thread as a diff, next to the folder's files.
        store.startNewThread()
        send("Greet by name.")
        await expect("the files a turn changed are listed under its reply") {
            turnEnded && store.transcript.rows.contains { $0.kindName == "changes" }
        }
        await shoot("07-changes")
        if let turn = store.rightPanel.turns.last {
            store.rightPanel.showDiff(.turn(turn.id), revealing: "greet.py")
            await expect("the turn's diff opens beside the thread, highlighted") {
                let files = store.rightPanel.diff.value?.files ?? []
                return files.count == 2 && files.contains { !$0.spans.isEmpty }
            }
            await shoot("07-diff")
            store.rightPanel.showChange(turn: turn.id, path: "greet.py")
            await expect("what the turn changed in one file opens in a tab of its own") {
                guard case .text(let document, _) = store.rightPanel.contents[.change(turn: turn.id, path: "greet.py")]?.value else { return false }
                return document.files.map(\.path) == ["greet.py"]
            }
            store.rightPanel.open(.files)
            await expect("the folder the thread works in is listed") { store.rightPanel.nodes.contains { $0.name == "greet.py" } }
            store.rightPanel.open(.file("greet.py"))
            await expect("a file of the folder opens in a tab of its own") {
                guard case .text(let document, _) = store.rightPanel.contents[.file("greet.py")]?.value else { return false }
                return document.files.first?.lines.first == "def greet(name):"
            }
            await shoot("07-file")
            store.rightPanel.toggleMaximized()
            await expect("the maximized panel covers the thread") { store.rightPanel.isMaximized }
            await shoot("07-maximized")
            store.rightPanel.toggleMaximized()
            store.rightPanel.closeAll()
            store.rightPanel.isOpen = false
        }

        // A program the agent shows streams into its reply and runs: a slider dragged and a button
        // pressed change what it shows.
        store.startNewThread()
        store.setAccess(.full)
        // The window lays itself out again for the closed panel and the new thread on its next
        // pass, which a runner takes a second over; that is not the program streaming.
        await wait(1)
        let program = StallMonitor(sampling: output)
        send("Show the ui bill.")
        await expect("a program streams into the reply and is drawn", within: 60) {
            turnEnded && programViews(ProgramRowView.self).count == 1
        }
        results.append(responsive("a program streams", program))
        await shoot("07-program")
        let shown = programText
        let using = StallMonitor(sampling: output)
        if let tip = programViews(SliderView.self).first(where: { $0.label == "Tip" }) {
            let y = tip.bounds.maxY - 8
            tip.onDrag?(.began, CGPoint(x: tip.bounds.width * 0.6, y: y))
            for step in 1...10 {
                tip.onDrag?(.moved, CGPoint(x: tip.bounds.width * (0.6 + 0.04 * Double(step)), y: y))
                await wait(0.03)
            }
            tip.onDrag?(.ended, CGPoint(x: tip.bounds.width, y: y))
        }
        await expect("dragging a program's slider changes what it shows") {
            programNode(component: "Slider", label: "Tip")?["value"] as? Double == 30 && programText != shown
        }
        let dragged = programText
        if let alex = programViews(ControlView.self).first(where: { $0.title == "Alex" }) {
            alex.onPress?(CGPoint(x: alex.bounds.midX, y: alex.bounds.midY))
        }
        await expect("pressing a program's button changes what it shows") {
            !programText.contains("Alex") && programText != dragged
                && !programViews(ControlView.self).contains { $0.title == "Alex" }
        }
        results.append(responsive("a program's slider is dragged and its button pressed", using))
        await shoot("07-program-used")

        // A long reply full of code, to see that the window keeps up.
        store.startNewThread()
        store.setAccess(.full)
        send("Give me a long reply with a lot of code.")
        await wait(0.5)
        let longStreaming = StallMonitor(sampling: output)
        await scrollByHandWhileStreaming()
        await expect("a long reply arrives whole", within: 90) { turnEnded }
        results.append(responsive("a long reply streams", longStreaming))
        let scrolling = StallMonitor(sampling: output)
        await scrollTranscript()
        results.append(responsive("a long reply is scrolled", scrolling))
        scrollTranscript(to: 0)
        await shoot("08-code-in-a-list")
        scrollTranscript(to: 0.45)
        await shoot("08-long-reply")

        // A very long thread: built, then opened again from the cache and scrolled.
        store.startNewThread()
        send("Make a huge transcript.")
        await expect("a very long thread is built", within: 180) { turnEnded }
        let huge = store.selectedThread?.id ?? ""
        store.select(.thread(first))
        await wait(1)
        let opening = StallMonitor(sampling: output)
        let began = Date()
        store.select(.thread(huge))
        await expect("the very long thread opens again from the cache, folded") { turnEnded }
        await wait(0.3)
        await toggle(store.transcript.rows.first { $0.kindName == "fold" }, "the fold of a very long turn")
        let rowCount = store.transcript.rows.count
        let opened = Int(Date().timeIntervalSince(began) * 1000)
        results.append(responsive("a thread of \(rowCount) rows opens (in \(opened) ms)", opening))
        await wait(0.5)
        let hugeScrolling = StallMonitor(sampling: output)
        await scrollTranscript()
        results.append(responsive("a thread of \(rowCount) rows is scrolled", hugeScrolling))
        scrollTranscript(to: 0.5)
        await shoot("09-huge-thread")

        // Sixty agents at once: the thread and its Agents tab stay responsive while they start, and
        // while six of them work on after the thread's agent has ended its turn.
        store.startNewThread()
        store.rightPanel.open(.agents)
        let starting = StallMonitor(sampling: output)
        send("Ask sixty agents.")
        await expect("sixty agents are started", within: 90) { store.agents.count >= 60 }
        results.append(responsive("sixty agents start", starting))
        await expect("fifty-four of them are done, and six work on", within: 90) {
            store.agents.count { $0.working } == 6 && store.selectedThread?.running == false
        }
        let working = StallMonitor(sampling: output)
        await wait(5)
        results.append(responsive("six agents work on with the Agents tab open", working))
        await shoot("09-sixty-agents")
        store.rightPanel.isOpen = false

        // What updates look like, without one happening.
        store.updater.show(.available("9.9.9"), latest: "9.9.9")
        await shoot("09-update-available")
        store.updater.show(.downloading("9.9.9", 0.42), latest: "9.9.9")
        await shoot("09-update-downloading")
        store.updater.show(.idle, latest: store.updater.current)
        if let server = store.servers.first {
            store.updateFailed(server, .demoUpdateByHand(server))
            await shoot("09-update-by-hand")
            store.updatingByHand = nil
        }

        store.openPanel(.commands)
        await wait(0.6)
        await shoot("09-panel-commands")
        store.openPanel(.ask("Where did I ask about greet.py?"))
        await expect("Ask AI answers") { store.panelAnswer?.phase == .done && store.panelAnswer?.sections.isEmpty == false }
        await shoot("09-panel-ask")
        store.openPanel(.threads)
        await wait(0.6)
        await shoot("09-panel-threads")
        store.openPanel(.files)
        await wait(1)
        await shoot("09-panel-files")
        store.closePanel()

        // Archiving the first thread moves it to the Archived shelf.
        UserDefaults.standard.set(true, forKey: "sidebar.doneExpanded")
        store.select(.thread(first))
        await wait(0.5)
        store.setArchived([first], archived: true)
        await expect("archiving the open thread opens another") { store.selection != .thread(first) }
        store.select(.thread(first))
        await expect("an archived thread is listed as archived") { store.archivedThreads.map(\.id) == [first] }
        await shoot("10-done")
        await shootScreen("10-screen-light")

        await shootSettings("10-settings")

        NSApp.appearance = NSAppearance(named: .darkAqua)
        await shootSettings("11-dark-settings")
        store.openSettings(.notifications)
        await shoot("11-dark-notifications")
        await links()
        store.closeSettings()
        await shoot("11-dark-thread")
        await shootScreen("11-screen-dark")
        store.setArchived([first], archived: false)
        await expect("an unarchived thread is active again") { store.archivedThreads.isEmpty }
        if let thread = store.anyThread(first) { store.delete(thread) }
        await expect("a deleted thread is gone at once") { store.anyThread(first) == nil && store.selectedThread?.id != first }
        _ = store.perform("thread.undo")
        await expect("undoing the deletion brings the thread back, open") { store.selectedThread?.id == first }
        store.startNewThread()
        store.draft = "Why is the sync slow on large threads?\n\nLook at how the server answers `Open` first:\n- what it reads from SQLite\n- how many items it sends"
        store.attach([URL(filePath: "/tmp/motile-demo/api/greet.py")])
        await expect("an attached file is on the server before its message is sent") { store.attachments.first?.state == .ready && store.canSend }
        await shoot("12-dark-new-thread")

        // A new thread that was written in stays in the sidebar as a draft until it is sent or discarded.
        store.select(.thread(first))
        await expect("a new thread that was written but not sent is listed as a draft") { store.listedDrafts.count == 1 }
        store.startNewThread()
        store.startNewThread()
        await expect("new threads with nothing written in them are not listed") { store.listedDrafts.count == 1 }
        await shoot("12-dark-draft")
        if let written = store.listedDrafts.last { store.select(.draft(written.id)) }
        await expect("the draft opens with what was written in it") { store.draft.contains("Why is the sync slow") && store.attachments.count == 1 }
        for listed in store.listedDrafts { store.discard(listed.draft) }
        await expect("discarded drafts are gone, and a thread is open instead") { store.listedDrafts.isEmpty && store.selectedThread != nil }
        _ = store.perform("thread.undo")
        await expect("undoing the discard opens the draft again with what was written in it") {
            store.listedDrafts.count == 1 && store.draft.contains("Why is the sync slow") && store.attachments.count == 1
        }
        for listed in store.listedDrafts { store.discard(listed.draft) }
        await expect("the draft is discarded again") { store.listedDrafts.isEmpty && store.selectedThread != nil }

        // A folder added while a thread is open becomes a project with a new thread open in it.
        let src = (environment["MOTILE_DEMO_PROJECT"] ?? NSTemporaryDirectory()) + "/src"
        store.addProject(serverID: server.id, path: src)
        await expect("adding a project opens a new thread in it") {
            store.selectedThread == nil && store.project(store.selectedDraft?.projectID)?.path == src
        }
        if let added = store.projects.first(where: { $0.path == src }) { store.removeProject(added) }
        await expect("the project added for the check is removed again") { !store.projects.contains { $0.path == src } }

        // The smallest window with the widest sidebar: the sidebar gives way to the thread.
        UserDefaults.standard.set(420.0, forKey: "sidebar.width")
        store.select(.thread(first))
        window?.setFrame(NSRect(x: 60, y: 60, width: 780, height: 600), display: true)
        await wait(0.5)
        await expect("the thread fits in the smallest window") { transcriptFitsWindow }
        await shoot("13-smallest-window")
        finish()
    }

    /// The views of a kind in the open thread's transcript.
    private func programViews<View: NSView>(_ type: View.Type) -> [View] {
        func find(in view: NSView) -> [View] {
            ((view as? View).map { [$0] } ?? []) + view.subviews.flatMap(find)
        }
        return transcriptView.map(find) ?? []
    }

    /// The tree of the open thread's latest program, as the core last sent it.
    private var programTree: JSON? {
        let row = store.transcript.rows.last { $0.kindName == "ui" }
        return row.flatMap { ProgramStore.tree(rowID: $0.id) }
    }

    /// Every word the latest program shows.
    private var programText: String {
        func words(_ value: Any) -> [String] {
            switch value {
            case let text as String: [text]
            case let node as JSON: node.keys.sorted().flatMap { words(node[$0]!) }
            case let list as [Any]: list.flatMap(words)
            default: []
            }
        }
        return programTree.map(words)?.joined(separator: " ") ?? ""
    }

    private func programNode(component: String, label: String) -> JSON? {
        func find(_ value: Any) -> JSON? {
            switch value {
            case let node as JSON:
                if node["component"] as? String == component, node["label"] as? String == label { return node }
                return node.values.lazy.compactMap(find).first
            case let list as [Any]: return list.lazy.compactMap(find).first
            default: return nil
            }
        }
        return programTree.flatMap(find)
    }

    private var transcriptFitsWindow: Bool {
        guard let transcript = transcriptView, let content = window?.contentView else { return false }
        let frame = transcript.convert(transcript.bounds, to: content)
        return frame.minX >= 0 && frame.maxX <= content.bounds.maxX + 0.5
    }

    private func responsive(_ what: String, _ monitor: StallMonitor) -> String {
        // A runner's virtual display draws without a GPU, about ten times slower than a Mac: a
        // program a Mac draws in 100 ms holds a runner's main thread for up to 1.3 s. So only a
        // real freeze fails: the main thread's own work, as a runner busy with the demo's agents
        // keeps it from its core, or a wait no busy runner explains.
        let report = monitor.report()
        let verdict = report.busiest < 1500 && report.longest < 10_000 ? "PASS" : "FAIL"
        let stack = report.stack.map { ", the main thread's stack while it stalled in \($0)" } ?? ""
        return "\(verdict) the window stays responsive while \(what) — longest stall \(report.longest) ms, at most \(report.busiest) ms of work, \(report.slow) of \(report.samples) checks over 50 ms\(stack)"
    }

    /// Clicks a group or a fold and waits for its rows to come or go.
    private func toggle(_ row: RowModel?, _ what: String) async {
        guard let row else {
            results.append("FAIL \(what) is in the transcript")
            return
        }
        let count = store.transcript.rows.count
        transcriptView?.toggleRow(id: row.id)
        await expect("clicking \(what) opens or closes it") { store.transcript.rows.count != count }
    }

    private var transcriptView: TranscriptView? {
        func find(in view: NSView) -> TranscriptView? {
            (view as? TranscriptView) ?? view.subviews.lazy.compactMap(find).first
        }
        return window?.contentView.flatMap(find)
    }

    private var transcriptScrollView: NSScrollView? {
        func scrollViews(in view: NSView) -> [NSScrollView] {
            ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrollViews)
        }
        guard let content = transcriptView else { return nil }
        return scrollViews(in: content).max {
            ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0)
        }
    }

    /// Puts the transcript at a fraction of its height: 0 is the top, 1 the end.
    private func scrollTranscript(to fraction: Double) {
        guard let scrollView = transcriptScrollView, let document = scrollView.documentView else { return }
        let bottom = max(0, document.frame.height - scrollView.contentView.bounds.height)
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: bottom * fraction))
        scrollView.reflectScrolledClipView(scrollView.contentView)
    }

    /// Scrolls the transcript to the top and back down in steps, as a person reading it would.
    private func scrollTranscript() async {
        for step in [1.0, 0.8, 0.6, 0.4, 0.2, 0.0, 0.25, 0.5, 0.75, 1.0] {
            scrollTranscript(to: step)
            await wait(0.15)
        }
    }

    /// Scrolls as a hand on a trackpad does while a reply streams: up, back down to just above
    /// the end, held there, then down to the end and let go.
    private func scrollByHandWhileStreaming() async {
        guard let scrollView = transcriptScrollView, let document = scrollView.documentView else { return }
        let clip = scrollView.contentView
        let end = { max(0, document.frame.height - clip.bounds.height) }
        var waited = 0.0
        while end() < 300, !turnEnded, waited < 30 {
            await wait(0.1)
            waited += 0.1
        }
        NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: scrollView)
        clip.scroll(to: NSPoint(x: 0, y: max(0, end() - 200)))
        let held = max(0, end() - 10)
        clip.scroll(to: NSPoint(x: 0, y: held))
        await wait(1)
        let stayed = abs(clip.bounds.minY - held) < 1
        results.append("\(stayed ? "PASS" : "FAIL") the transcript stays where it is scrolled to while a reply streams under it")
        let reached = end()
        clip.scroll(to: NSPoint(x: 0, y: reached))
        NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: scrollView)
        // A reply that ended while the transcript was held has nothing more to follow: it is followed
        // if the transcript stands at its end.
        await expect("let go at the end, the transcript follows the reply again", within: 5) {
            clip.bounds.minY > reached + 5 || (turnEnded && clip.bounds.minY >= end() - 1)
        }
    }

    /// Settings > Servers' links canvas, and with a second server, every state of it over the whole
    /// window, the link card in a thread and the move sheet. The account's links are put back as they were.
    private func links() async {
        store.openSettings(.servers, target: "links")
        await wait(1.5)
        await shoot("11-dark-links")
        let names = store.linkableServers.prefix(2).map(\.shortName)
        guard names.count == 2, LinksCanvasModel.shown != nil else { return }
        let kept = store.serverLinks.linksJSON
        store.linksFullScreen = true
        await wait(1)
        let pair = "\(names[0]) \(names[1])"
        let steps: [(step: String, shot: String?)] = [
            ("unlink", nil), ("drag \(pair)", "11-links-drag-snapped"), ("both", "11-links-drag-both-ways"),
            ("release", "11-links-two-way"), ("one-way \(pair)", "11-links-one-way"), ("select \(pair)", "11-links-link-bar"), ("clear", nil),
            ("cut \(pair)", "11-links-cut"), ("release", nil), ("all", "11-links-all"),
        ]
        for (step, shot) in steps {
            LinksDemo.run(step, store: store)
            await wait(0.8)
            if let shot { await shoot(shot) }
        }
        store.setServerLinks(kept)
        store.linksFullScreen = false
        await wait(0.5)
        guard let thread = store.selectedThread ?? store.allThreads.first else { return }
        store.closeSettings()
        store.select(.thread(thread.id))
        if store.movable(thread) {
            store.chooseMove(thread)
            await shoot("11-move-sheet")
            store.movingThread = nil
        }
        store.startNewThread()
        send("Ask an unlinked server.")
        if await expect("an agent asks to link its server", { store.activity.approvals.first?.card != nil }) {
            await shoot("11-link-card")
            if let approval = store.activity.approvals.first { store.answerLink(approval, direction: nil) }
        }
        store.select(.thread(thread.id))
        store.openSettings(.servers, target: "links")
    }

    private func finish() {
        let report = results.joined(separator: "\n") + "\n"
        print(report)
        try? report.write(to: output.appending(path: "checks.txt"), atomically: true, encoding: .utf8)
    }
}

extension RowModel {
    var kindName: String {
        switch kind {
        case .user: "user"
        case .prose: "prose"
        case .code: "code"
        case .ui: "ui"
        case .tool: "tool"
        case .thinking: "thinking"
        case .media: "media"
        case .file: "file"
        case .group: "group"
        case .fold: "fold"
        case .foldEnd: "fold_end"
        case .error: "error"
        case .changes: "changes"
        case .turnEnd: "turn_end"
        case .handoff: "handoff"
        case .compaction: "compaction"
        case .serverNote: "server_note"
        case .showScreen: "show_screen"
        case .routine: "routine"
        case .page: "page"
        case .member: "member"
        case .time: "time"
        case .moved: "moved"
        case .fork: "fork"
        case .agent: "agent"
        case .agents: "agents"
        case .queued: "queued"
        case .gap: "gap"
        case .unknown: "unknown"
        }
    }
}

/// Times how long the main thread takes to get to a piece of work, over and over. A long wait is
/// what the user sees as the window freezing.
final class StallMonitor: @unchecked Sendable {
    struct Report {
        let longest: Int
        /// The most the main thread itself worked in one of the waits.
        let busiest: Int
        /// How many of the waits were longer than three frames.
        let slow: Int
        let samples: Int
        /// The file the stacks of a long stall were sampled into, named as in the output folder.
        let stack: String?
    }

    /// How long the main thread is held before its stack is sampled, once, while it still is: only
    /// with `MOTILE_DEMO_SAMPLE_AFTER`, in seconds. On a busy runner `sample` attaches late and
    /// holds the app itself, so CI never sets it.
    private static let sampledAfter = ProcessInfo.processInfo.environment["MOTILE_DEMO_SAMPLE_AFTER"].flatMap(Double.init)
    private let lock = NSLock()
    private var waits: [Double] = []
    private var worked: [Double] = []
    private var stopped = false
    private var stack: String?

    /// The wait ends when the main thread runs the work, not when this thread wakes after it, which
    /// a busy machine can hold back by itself.
    @MainActor
    init(sampling folder: URL) {
        let main = pthread_mach_thread_np(pthread_self())
        let thread = Thread { [weak self] in
            while let self, !self.isStopped {
                let asked = Date()
                let before = Self.worked(by: main)
                let ran = DispatchSemaphore(value: 0)
                nonisolated(unsafe) var reached = asked
                nonisolated(unsafe) var after = before
                DispatchQueue.main.async {
                    reached = Date()
                    after = Self.worked(by: main)
                    ran.signal()
                }
                if let after = Self.sampledAfter, ran.wait(timeout: .now() + after) == .timedOut {
                    self.sample(into: folder)
                    ran.wait()
                } else if Self.sampledAfter == nil {
                    ran.wait()
                }
                self.record(reached.timeIntervalSince(asked), worked: after - before)
                Thread.sleep(forTimeInterval: 0.01)
            }
        }
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    private var isStopped: Bool {
        lock.lock()
        defer { lock.unlock() }
        return stopped
    }

    /// Samples every thread's stack for a second, the first time the main thread is held.
    private func sample(into folder: URL) {
        lock.lock()
        let first = stack == nil
        let name = "stall-\(Int(Date().timeIntervalSince1970 * 1000)).txt"
        if first { stack = name }
        lock.unlock()
        guard first else { return }
        let sampling = Process()
        sampling.executableURL = URL(filePath: "/usr/bin/sample")
        let pid = String(ProcessInfo.processInfo.processIdentifier)
        sampling.arguments = [pid, "1", "-mayDie", "-file", folder.appending(path: name).path]
        try? sampling.run()
    }

    /// How long the thread has run on a core so far.
    private static func worked(by thread: thread_t) -> TimeInterval {
        var info = thread_basic_info()
        var count = mach_msg_type_number_t(MemoryLayout<thread_basic_info>.size / MemoryLayout<natural_t>.size)
        let read = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                thread_info(thread, thread_flavor_t(THREAD_BASIC_INFO), $0, &count)
            }
        }
        guard read == KERN_SUCCESS else { return 0 }
        let seconds = info.user_time.seconds + info.system_time.seconds
        return TimeInterval(seconds) + TimeInterval(info.user_time.microseconds + info.system_time.microseconds) / 1e6
    }

    private func record(_ wait: TimeInterval, worked: TimeInterval) {
        lock.lock()
        waits.append(wait)
        self.worked.append(worked)
        lock.unlock()
    }

    /// What was measured so far. Asking ends the measuring.
    func report() -> Report {
        lock.lock()
        defer { lock.unlock() }
        stopped = true
        return Report(
            longest: Int((waits.max() ?? 0) * 1000),
            busiest: Int((worked.max() ?? 0) * 1000),
            slow: waits.filter { $0 > 0.05 }.count,
            samples: waits.count,
            stack: stack
        )
    }
}
#endif
