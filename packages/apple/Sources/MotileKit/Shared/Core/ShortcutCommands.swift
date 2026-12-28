import SwiftUI

/// What the keyboard shortcuts' commands do, and what their conditions ask about the client.
extension AppStore {
    /// The names that hold now for the rules' conditions, with what has the keys: the composer, or
    /// another field to type in.
    func shortcutContext(composerFocus: Bool, editableFocus: Bool) -> Set<String> {
        var context: Set<String> = []
        if composerFocus { context.insert("composerFocus") }
        if editableFocus { context.insert("editableFocus") }
        if selectedThread != nil {
            context.insert("threadOpen")
            if activity.running { context.insert("turnRunning") }
        }
        if rightPanel.isOpen { context.insert("rightPanelOpen") }
        if settings != nil { context.insert("settingsOpen") }
        if showsUsage { context.insert("usagePageOpen") }
        if modelPickerOpen { context.insert("modelPickerOpen") }
        if find.shown || codeFindWithKeys?.shown == true { context.insert("findOpen") }
        if undoTakesKeys { context.insert("undoOffered") }
        if dictation.shown { context.insert("dictating") }
        if terminals.focused { context.insert("terminalFocus") }
        return context
    }

    var modelPickerOpen: Bool {
        composerPicker != nil || showsThreadSettings
    }

    /// The threads Send and Go to Next Thread goes on through: the top of the sidebar's, as it
    /// lists them, or what its search found.
    var nextThreads: [ThreadInfo] {
        isSearchingThreads ? searchResults.compactMap(\.chat) : listedTop
    }

    /// The rows ⌘1 to ⌘9 open: every draft and thread the sidebar shows, in its order.
    var jumpRows: [Selection] { sidebarRows(keeping: nil) }

    /// The rows the next and previous thread go through: those the sidebar shows, and the open one
    /// in its place while its shelf is closed.
    private var stepRows: [Selection] { sidebarRows(keeping: selection) }

    /// Whether the sidebar lists anything to step to. The rows of closed shelves count, as nothing
    /// tells the menus that a shelf opens.
    var hasSteps: Bool {
        guard !isSearchingThreads else { return !searchResults.isEmpty }
        return [listedBots, listedActive, listedWorking, listedSleeping, snoozedThreads, archivedThreads].contains { !$0.isEmpty }
            || !listedDrafts.isEmpty || !startingDrafts.isEmpty
    }

    private func sidebarRows(keeping kept: Selection?) -> [Selection] {
        guard !isSearchingThreads else { return searchResults.map(\.selection) }
        let lined = showsTopShelves
        let shelves: [(shown: Bool, drafts: [ListedDraft], threads: [ThreadInfo])] = [
            (!lined || shelfExpanded(Self.botsExpandedKey), [], listedBots),
            (!lined || shelfExpanded(Self.threadsExpandedKey), listedDrafts, listedActive),
            (shelfExpanded(Self.workingExpandedKey), startingDrafts, listedWorking),
            (shelfExpanded(Self.sleepingExpandedKey), [], listedSleeping),
            (shelfExpanded(Self.snoozedExpandedKey), [], snoozedThreads),
            (shelfExpanded(Self.archivedExpandedKey), [], archivedThreads),
        ]
        return shelves.flatMap { shelf in
            let rows = shelf.drafts.map { Selection.draft($0.id) } + shelf.threads.map { Selection.thread($0.id) }
            return shelf.shown ? rows : rows.filter { $0 == kept }
        }
    }

    /// The keys that open each of the sidebar's first rows, while they are held.
    var jumpHints: [Selection: String] {
        guard showsJumpHints else { return [:] }
        let hints = jumpRows.prefix(9).enumerated().compactMap { index, row in jumpHint(at: index).map { (row, $0) } }
        return Dictionary(hints, uniquingKeysWith: { first, _ in first })
    }

    /// The keys that open the row at `index` among `jumpRows`, drawn on it while they are held.
    func jumpHint(at index: Int) -> String? {
        guard showsJumpHints, index < 9 else { return nil }
        return shortcuts.label("thread.jump.\(index + 1)")
    }

    /// Runs the command. Whether there was anything for it to do; without, the keys go on to
    /// whatever else takes them.
    func perform(_ command: String) -> Bool {
        if let place = command.wholeMatch(of: #/thread\.jump\.([1-9])/#).flatMap({ Int($0.1) }) {
            guard !modelPickerOpen else { return false }
            return showThread(at: place - 1)
        }
        if let place = command.wholeMatch(of: #/modelPicker\.jump\.([1-9])/#).flatMap({ Int($0.1) }) {
            guard modelPickerOpen else { return false }
            composerPickerJump = place - 1
            return true
        }
        if let action = usageCommands[command] {
            guard showsUsage else { return false }
            action()
            return true
        }
        switch command {
        case "modelPicker.previousProvider", "modelPicker.nextProvider":
            guard modelPickerOpen else { return false }
            composerPickerProviderStep = command == "modelPicker.nextProvider" ? 1 : -1
        case "commandPalette.toggle": return togglePanel(.commands)
        case "threadPicker.toggle": return togglePanel(.threads)
        case "filePicker.toggle": return togglePanel(.files)
        case "projectSearch.toggle": return togglePanel(.contents)
        case "appearance.choose": return togglePanel(.appearance)
        case "search.focus":
            guard panel == nil else { return false }
            if settings != nil || showsUsage { closeRoute() }
            searchFocusRequests += 1
        case "settings.open":
            guard account.signedIn else { return false }
            openSettings()
            settingsSearchFocusAsked = shortcuts.shown
        case "usage.open":
            guard account.signedIn else { return false }
            openUsage()
        case "appearance.cycle":
            let all = Appearance.allCases
            let next = all[((all.firstIndex(of: Appearance.current) ?? 0) + 1) % all.count]
            Appearance.choose(next)
            flash(.theme(next))
        case "window.new":
            guard let opensWindow else { return false }
            opensWindow()
        case "chat.new":
            guard account.signedIn, !servers.isEmpty else { return false }
            newThread()
        case "chat.newLocal":
            guard let key = composerProject?.key, let project = projectToOpen(key) else { return false }
            startNewThread(in: project)
        case "chat.newWithoutProject":
            guard let project = projectToOpen(Project.noProjectKey) else { return false }
            startNewThread(in: project)
        case "navigation.back", "navigation.forward": return go(back: command == "navigation.back")
        case "thread.previous": return showThread(offset: -1)
        case "thread.next": return showThread(offset: 1)
        case "thread.done":
            guard let thread = selectedThread, !onRemovedServer(thread), !thread.deleting else { return false }
            toggleArchived()
        case "thread.undo":
            guard undo != nil else { return false }
            performUndo()
        case "thread.stop":
            guard activity.busy, openThreadRemovedServer == nil else { return false }
            stop()
        case "thread.steerQueuedMessage":
            guard openThreadRemovedServer == nil, let queued = activity.queued.first else { return false }
            sendNow(queued: queued.id)
        case "thread.editQueuedMessage":
            guard openThreadRemovedServer == nil, let queued = activity.queued.last else { return false }
            takeBack(queued: queued.id)
        case "find.open":
            if let code = codeFindWithKeys { code.open(); return true }
            guard selectedThread != nil, panel == nil, settings == nil, !showsUsage else { return false }
            openFind(query: selectedTranscriptText)
        case "find.next", "find.previous":
            if let code = codeFindWithKeys { code.step(back: command == "find.previous"); return true }
            guard selectedThread != nil, panel == nil, settings == nil, !showsUsage else { return false }
            stepFind(back: command == "find.previous")
        case "pullRequest.copyLink":
            guard let url = shownPullRequest?.url else { return false }
            Platform.copy(url.absoluteString)
            flash(.copied("Link copied"))
        case "pullRequest.copyNumber":
            guard let number = shownPullRequest?.number else { return false }
            Platform.copy("#\(number)")
            flash(.copied("#\(number) copied"))
        case "dictation.toggle", "dictation.send":
            guard settings == nil, !showsUsage, dictation.busy || dictation.available else { return false }
            dictation.shortcutPressed(in: dictation.busy ? dictation.scope ?? typingIn : typingIn, sends: command == "dictation.send")
        case "dictation.cancel":
            guard dictation.shown else { return false }
            dictation.cancel()
        case "composer.sendAlternate":
            guard composerThread(typingIn) != nil, composerActivity(typingIn).running, canSend(typingIn) else { return false }
            send(alternate: true, in: typingIn)
        case "composer.sendAndNextThread", "composer.sendAndNewThread":
            guard typingIn == .main, selectedThread != nil, asking == nil, canSend else { return false }
            command == "composer.sendAndNextThread" ? sendAndShowNextThread() : send(then: .newThread)
        case "composer.sendBackground":
            guard typingIn == .main, selectedThread == nil, canSend else { return false }
            send(then: .newThread)
        case "composer.sendSideChat":
            guard typingIn == .main, startsSideChats, canSend else { return false }
            sendAsSideChat()
        case "composer.server", "composer.cycleServer":
            guard let next = nextDraftPlace else { return false }
            guard command == "composer.cycleServer" || !performOnThisSystem(command) else { return true }
            switch next {
            case .server(let copy): setNewThreadServer(copy)
            case .group(let group): setNewThreadGroup(group)
            }
        case "composer.branch":
            guard let project = composerProject, canSwitchBranches(of: project) else { return false }
            showBranches(of: project)
        case "rightPanel.toggle": rightPanel.isOpen.toggle()
        case "rightPanel.toggleMaximized":
            guard rightPanel.canMaximize else { return false }
            rightPanel.toggleMaximized()
        case "rightPanel.new":
            guard panelUnavailable == nil else { return false }
            rightPanel.openBlank()
        case "rightPanel.nextTab", "rightPanel.previousTab":
            guard rightPanel.isOpen, rightPanel.tabs.tabs.count > 1 else { return false }
            rightPanel.activate(offset: command == "rightPanel.nextTab" ? 1 : -1)
        case "rightPanel.diff":
            guard folderUnavailable == nil, panelTarget?.repository == true else { return false }
            rightPanel.showDiff()
        case "rightPanel.files", "rightPanel.agents", "rightPanel.highlights", "rightPanel.media":
            guard (command == "rightPanel.files" ? folderUnavailable : panelUnavailable) == nil else { return false }
            switch command {
            case "rightPanel.files": rightPanel.open(.files)
            case "rightPanel.agents": rightPanel.open(.agents)
            case "rightPanel.highlights": rightPanel.open(.highlights)
            default: rightPanel.open(.media)
            }
        case "rightPanel.screen":
            guard showsScreen else { return false }
            rightPanel.open(.screen)
        case "rightPanel.sideChat":
            guard startsSideChats else { return false }
            startSideChat()
        case "rightPanel.pullRequest", "rightPanel.pullRequests":
            let all = command == "rightPanel.pullRequests"
            guard panelUnavailable == nil, pullRequestsUnavailable == nil, !all || pullRequestsExtended else { return false }
            rightPanel.open(all ? .pullRequests : .pullRequest)
        case "rightPanel.actions":
            guard panelUnavailable == nil, actionsUnavailable == nil else { return false }
            rightPanel.open(.actions)
        case "rightPanel.linear":
            guard panelUnavailable == nil, isOn(.linear), linearUnavailable == nil else { return false }
            rightPanel.open(.linear)
        case "rightPanel.ricrac":
            guard panelUnavailable == nil, isOn(.ricrac), ricracUnavailable == nil else { return false }
            rightPanel.open(.ricrac)
        default: return performOnThisSystem(command)
        }
        return true
    }

    private var usageCommands: [String: () -> Void] {
        [
            "usage.cost": { self.usage.showSpend(.cost) },
            "usage.tokens": { self.usage.showSpend(.tokens) },
            "usage.limits": { self.usage.tab = .limits },
            "usage.period.day": { self.usage.period = .day },
            "usage.period.week": { self.usage.period = .week },
            "usage.period.month": { self.usage.period = .month },
            "usage.period.quarter": { self.usage.period = .quarter },
        ]
    }

    /// The commands that open the command panel on a page, which it lets through while it is open.
    static let panelCommands: Set<String> = ["commandPalette.toggle", "threadPicker.toggle", "filePicker.toggle", "projectSearch.toggle", "appearance.choose"]

    /// Opens the command panel on the page, or closes it when it already shows it.
    private func togglePanel(_ page: PanelPage) -> Bool {
        guard panelShows != page else {
            closePanel()
            return true
        }
        guard account.signedIn, !servers.isEmpty || !removedServers.isEmpty else { return false }
        openPanel(page)
        return true
    }

    private func showThread(at index: Int) -> Bool {
        let rows = jumpRows
        guard rows.indices.contains(index) else { return false }
        uncover(rows[index])
        return true
    }

    /// Opens the row in place of the settings or whatever else covers the threads, and keeps it in
    /// sight in the sidebar.
    private func uncover(_ row: Selection) {
        closeRoute()
        show(row)
        steppedTo = row
    }

    /// Opens the row `offset` places from the open one in the sidebar, round from either end. From
    /// what the sidebar doesn't list, the next is the first and the previous the last.
    private func showThread(offset: Int) -> Bool {
        let rows = stepRows
        guard !rows.isEmpty else { return false }
        let index = rows.firstIndex(of: selection).map { $0 + offset } ?? (offset > 0 ? 0 : -1)
        uncover(rows[(index + rows.count) % rows.count])
        return true
    }

    /// The pull request the right panel shows, while its tab is the one in front.
    private var shownPullRequest: PullRequestPage? {
        guard rightPanel.isOpen else { return nil }
        switch rightPanel.tabs.active {
        case .pullRequest, .pullRequestNumber: return rightPanel.pullRequest.value
        default: return nil
        }
    }
}

/// How a key being chosen reads, and what is wrong with it.
struct ShortcutCheck: Equatable {
    var caps: [String] = []
    var conflicts: [String] = []
    /// The condition's names the client doesn't know, which are never true.
    var unknown: [String] = []
    var whenError: String?

    init() {}

    init(json: JSON) {
        caps = json.strings("caps")
        conflicts = json.strings("conflicts")
        unknown = json.strings("unknown")
        whenError = json.optionalString("when_error")
    }
}

/// Changing the keyboard shortcuts, from the settings.
extension AppStore {
    /// Gives the command the key, in place of the rule of `row` when it has one.
    func setShortcut(_ command: String, key: String, when: String?, replacing row: ShortcutRow? = nil) {
        var fields: JSON = ["command": command, "key": key]
        if let when, !when.trimmingCharacters(in: .whitespaces).isEmpty { fields["when"] = when }
        if let row, !row.key.isEmpty { fields["replace"] = row.rule }
        changeShortcuts("set_keybinding", fields)
    }

    func removeShortcut(_ row: ShortcutRow) {
        changeShortcuts("remove_keybinding", ["rule": row.rule])
    }

    func resetShortcut(_ command: String) {
        changeShortcuts("reset_keybinding", ["command": command])
    }

    /// Reads the key and the condition, as the rule of `row` if it has one, and says what they clash with.
    func checkShortcut(key: String, when: String?, row: ShortcutRow?, done: @escaping (ShortcutCheck) -> Void) {
        var fields: JSON = ["key": key]
        if let when { fields["when"] = when }
        if let row, !row.key.isEmpty { fields["row"] = row.rule }
        core.send("check_keybinding", fields) { result in
            guard case .success(let value) = result else { return }
            done(ShortcutCheck(json: value))
        }
    }

    /// Opens `keybindings.json` in the app that edits JSON here.
    func openShortcutsFile() {
        core.send("keybindings_file") { [weak self] result in
            switch result {
            case .success(let value): Platform.open(URL(filePath: value.string("path")))
            case .failure(let error): self?.errorMessage = error.message
            }
        }
    }

    private func changeShortcuts(_ type: String, _ fields: JSON) {
        core.send(type, fields) { [weak self] result in
            guard case .failure(let error) = result else { return }
            self?.errorMessage = error.message
        }
    }
}
