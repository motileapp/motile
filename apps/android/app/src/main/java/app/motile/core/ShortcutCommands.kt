package app.motile.core

import app.motile.layout.KeyboardFocus
import app.motile.panel.PanelTab
import app.motile.platform.Platform

// What the keyboard shortcuts' commands do, on a keyboard with keys, and what their conditions ask about the client.

/** The names that hold now for the rules' conditions, with what has the keys: the composer, or another field to type in. */
fun AppStore.shortcutContext(composerFocus: Boolean, editableFocus: Boolean): Set<String> = buildSet {
    if (composerFocus) add("composerFocus")
    if (editableFocus) add("editableFocus")
    if (selectedThread != null) {
        add("threadOpen")
        if (activity.running) add("turnRunning")
    }
    if (rightPanel.isOpen) add("rightPanelOpen")
    if (settings != null) add("settingsOpen")
    if (showsUsage) add("usagePageOpen")
    if (showsThreadSettings) add("modelPickerOpen")
    if (find.shown || codeFindWithKeys?.shown == true) add("findOpen")
    if (undoTakesKeys) add("undoOffered")
    if (dictation.shown) add("dictating")
    if (terminals.keys != null) add("terminalFocus")
}

/** The commands that open the command panel's pages, which the panel lets through while it is open. */
val panelCommands = setOf("commandPalette.toggle", "threadPicker.toggle", "filePicker.toggle", "projectSearch.toggle", "appearance.choose")

/** The threads Send and Go to Next Thread goes on through: the top of the sidebar's, as it lists them, or what its search found. */
val AppStore.nextThreads: List<ThreadInfo>
    get() = if (isSearchingThreads) searchResults.mapNotNull { it.chat } else listedTop

/** The rows that open a draft or a thread, in the sidebar's order: those of the open shelves and `kept`, which has its place on a closed one too, or what the search found. */
private fun AppStore.sidebarRows(kept: Selection? = null): List<Selection> {
    if (isSearchingThreads) return searchResults.map { it.selection }
    val lined = showsTopShelves
    fun rows(shown: Boolean, threads: List<ThreadInfo>, drafts: List<ListedDraft> = emptyList()): List<Selection> {
        val rows = drafts.map { Selection.Draft(it.id) } + threads.map { Selection.Thread(it.id) }
        return if (shown) rows else rows.filter { it == kept }
    }
    return rows(!lined || shelfExpanded(AppStore.BOTS_EXPANDED_KEY), listedBots) +
        rows(!lined || shelfExpanded(AppStore.THREADS_EXPANDED_KEY), listedActive, listedDrafts) +
        rows(shelfExpanded(AppStore.WORKING_EXPANDED_KEY), listedWorking, startingDrafts) +
        rows(shelfExpanded(AppStore.SLEEPING_EXPANDED_KEY), listedSleeping) +
        rows(shelfExpanded(AppStore.SNOOZED_EXPANDED_KEY), snoozedThreads) +
        rows(shelfExpanded(AppStore.ARCHIVED_EXPANDED_KEY), archivedThreads)
}

/** What a button says it does, with the keys of the command that does it too. */
fun AppStore.shortcutHelp(words: String, command: String): String = shortcuts.label(command)?.let { "$words ($it)" } ?: words

/** The keys that open each of the sidebar's first rows, while they are held. */
val AppStore.jumpHints: Map<Selection, String>
    get() {
        if (!showsJumpHints) return emptyMap()
        return buildMap {
            sidebarRows().take(9).forEachIndexed { index, row -> shortcuts.label("thread.jump.${index + 1}")?.let { putIfAbsent(row, it) } }
        }
    }

/** Runs the command. Whether there was anything for it to do; without, the keys go on to whatever else takes them. */
fun AppStore.perform(command: String): Boolean {
    Regex("""thread\.jump\.([1-9])""").matchEntire(command)?.let {
        if (showsThreadSettings) return false
        return showThread(it.groupValues[1].toInt() - 1)
    }
    Regex("""modelPicker\.jump\.([1-9])""").matchEntire(command)?.let {
        if (!showsThreadSettings) return false
        modelPickerJump = it.groupValues[1].toInt() - 1
        return true
    }
    usageCommands[command]?.let { action ->
        if (!showsUsage) return false
        action()
        return true
    }
    when (command) {
        "modelPicker.toggle" -> {
            if (composerModels.isEmpty()) return false
            showsThreadSettings = !showsThreadSettings
        }
        "modelPicker.previousProvider", "modelPicker.nextProvider" -> {
            if (!showsThreadSettings) return false
            modelPickerProviderStep = if (command == "modelPicker.nextProvider") 1 else -1
        }
        "commandPalette.toggle" -> return togglePanel(PanelPage.Commands)
        "threadPicker.toggle" -> return togglePanel(PanelPage.Threads)
        "filePicker.toggle" -> return togglePanel(PanelPage.Files)
        "projectSearch.toggle" -> return togglePanel(PanelPage.Contents)
        "appearance.choose" -> return togglePanel(PanelPage.Appearance)
        "search.focus" -> {
            if (panel != null) return false
            if (settings != null || showsUsage) closeRoute()
            searchFocusRequests += 1
        }
        "settings.open" -> {
            if (!account.signedIn) return false
            openSettings()
            settingsSearchFocusAsked = true
        }
        "usage.open" -> {
            if (!account.signedIn) return false
            openUsage()
        }
        "appearance.cycle" -> {
            val all = Appearance.entries
            val next = all[(all.indexOf(Appearance.chosen) + 1) % all.size]
            Appearance.choose(next)
            flash(Notice.Theme(next))
        }
        "chat.new" -> {
            if (!account.signedIn || servers.isEmpty()) return false
            newThread()
        }
        "chat.newLocal" -> {
            val key = composerProject?.key ?: return false
            startNewThread(projectToOpen(key) ?: return false)
        }
        "chat.newWithoutProject" -> startNewThread(projectToOpen(Project.NO_PROJECT_KEY) ?: return false)
        "navigation.back", "navigation.forward" -> return go(back = command == "navigation.back")
        "thread.previous" -> return showThreadOffset(-1)
        "thread.next" -> return showThreadOffset(1)
        "thread.done" -> {
            val thread = selectedThread ?: return false
            if (onRemovedServer(thread) || thread.deleting) return false
            toggleArchived()
        }
        "thread.undo" -> {
            if (undo == null) return false
            performUndo()
        }
        "thread.stop" -> {
            if (!activity.busy || openThreadRemovedServer != null) return false
            stop()
        }
        "thread.steerQueuedMessage" -> {
            if (openThreadRemovedServer != null) return false
            sendNow(activity.queued.firstOrNull()?.id ?: return false, selectedThread?.id ?: return false)
        }
        "thread.editQueuedMessage" -> {
            if (openThreadRemovedServer != null) return false
            takeBack(activity.queued.lastOrNull()?.id ?: return false)
        }
        "find.open" -> {
            codeFindWithKeys?.let {
                it.open()
                return true
            }
            if (selectedThread == null || panel != null || settings != null || showsUsage) return false
            openFind()
        }
        "find.next", "find.previous" -> {
            codeFindWithKeys?.let {
                it.step(back = command == "find.previous")
                return true
            }
            if (selectedThread == null || panel != null || settings != null || showsUsage) return false
            stepFind(back = command == "find.previous")
        }
        "pullRequest.copyLink" -> {
            Platform.copy(shownPullRequest?.first ?: return false)
            flash(Notice.Copied("Link copied"))
        }
        "pullRequest.copyNumber" -> {
            val number = shownPullRequest?.second ?: return false
            Platform.copy("#$number")
            flash(Notice.Copied("#$number copied"))
        }
        "composer.sendAlternate" -> {
            if (selectedThread == null || !activity.running || !canSend) return false
            send(alternate = true)
        }
        "composer.sendAndNextThread", "composer.sendAndNewThread", "composer.sendBackground" -> {
            val starts = command == "composer.sendBackground"
            if (KeyboardFocus.composerScope != ComposerScope.Main || (selectedThread == null) != starts || asking != null || !canSend) return false
            if (command == "composer.sendAndNextThread") sendAndShowNextThread() else send(next = AfterSending.NewThread)
        }
        "composer.sendSideChat" -> {
            val thread = selectedThread ?: return false
            if (!canHaveSideChats(thread) || !canSend) return false
            sendAsSideChat()
        }
        "composer.server" -> {
            if (draftProjectCopies.isEmpty()) return false
            showsThreadSettings = !showsThreadSettings
        }
        "composer.cycleServer" -> if (!cycleServer()) return false
        "dictation.toggle", "dictation.send" -> {
            if (!dictation.available && !dictation.busy) return false
            if (dictation.busy) dictation.stop(send = command == "dictation.send") else dictation.pressed(ComposerScope.Main)
        }
        "dictation.cancel" -> {
            if (!dictation.shown) return false
            dictation.cancel()
        }
        "composer.branch" -> {
            val project = composerProject ?: return false
            if (!canSwitchBranches(project)) return false
            showBranches(project)
        }
        "rightPanel.toggle" -> rightPanel.isOpen = !rightPanel.isOpen
        "rightPanel.toggleMaximized" -> {
            if (!rightPanel.canMaximize) return false
            rightPanel.toggleMaximized()
        }
        "rightPanel.new" -> {
            if (panelUnavailable != null) return false
            rightPanel.openBlank()
        }
        "rightPanel.nextTab", "rightPanel.previousTab" -> {
            if (!rightPanel.isOpen || rightPanel.tabs.tabs.size <= 1) return false
            rightPanel.activate(offset = if (command == "rightPanel.nextTab") 1 else -1)
        }
        "rightPanel.diff" -> {
            if (folderUnavailable != null || panelTarget?.repository != true) return false
            rightPanel.showDiff()
        }
        "rightPanel.files", "rightPanel.agents", "rightPanel.highlights", "rightPanel.media" -> {
            if ((if (command == "rightPanel.files") folderUnavailable else panelUnavailable) != null) return false
            rightPanel.open(
                when (command) {
                    "rightPanel.files" -> PanelTab.Files
                    "rightPanel.agents" -> PanelTab.Agents
                    "rightPanel.highlights" -> PanelTab.Highlights
                    else -> PanelTab.Media
                },
            )
        }
        "rightPanel.screen" -> {
            if (!showsScreen) return false
            rightPanel.open(PanelTab.Screen)
        }
        "rightPanel.sideChat" -> {
            if (selectedThread?.let(::canHaveSideChats) != true) return false
            sideChats.start()
        }
        "rightPanel.pullRequest", "rightPanel.pullRequests" -> {
            val all = command == "rightPanel.pullRequests"
            if (panelUnavailable != null || pullRequestsUnavailable != null || (all && !pullRequestsExtended)) return false
            rightPanel.open(if (all) PanelTab.PullRequests else PanelTab.PullRequest)
        }
        "rightPanel.actions" -> {
            if (panelUnavailable != null || actionsUnavailable != null) return false
            rightPanel.open(PanelTab.Actions)
        }
        "rightPanel.linear" -> {
            if (panelUnavailable != null || !isOn(Integration.Linear) || linearUnavailable != null) return false
            rightPanel.open(PanelTab.Linear)
        }
        "rightPanel.ricrac" -> {
            if (panelUnavailable != null || !isOn(Integration.Ricrac) || ricracUnavailable != null) return false
            rightPanel.open(PanelTab.Ricrac)
        }
        "rightPanel.close" -> return rightPanel.closeActive()
        "sidebar.toggle" -> {
            if (sidebarToggle == null) return false
            sidebarToggle?.invoke()
        }
        else -> return false
    }
    return true
}

/** Where the client goes once the core has a message. */
enum class AfterSending { Stay, NextThread, NewThread }

/** Sends what is written and opens the next thread in the sidebar, or a new one after the last. */
private fun AppStore.sendAndShowNextThread() = send(next = if (followsUp) AfterSending.Stay else AfterSending.NextThread)

/**
 * Whether what is written follows up on the open thread's turn, or on what it left running, so that keys which steer or queue while
 * a turn runs don't leave the thread as it ends.
 */
private val AppStore.followsUp: Boolean
    get() {
        if (!shortcuts.shareKeys("composer.sendAndNextThread", setOf("composer.sendAlternate", "thread.steerQueuedMessage"))) return false
        return draftKey in followUps || activity.queued.isNotEmpty() || activity.agents > 0
    }

/** What toggles the sidebar on this screen: the drawer's, where the sidebar lies over the thread. The layout sets it. */
var sidebarToggle: (() -> Unit)? = null

private val AppStore.usageCommands: Map<String, () -> Unit>
    get() = mapOf(
        "usage.cost" to { usage.showSpend(UsageModel.Measure.Cost) },
        "usage.tokens" to { usage.showSpend(UsageModel.Measure.Tokens) },
        "usage.limits" to { usage.tab = UsageModel.Tab.Limits },
        "usage.period.day" to { usage.period = UsageModel.Period.Day },
        "usage.period.week" to { usage.period = UsageModel.Period.Week },
        "usage.period.month" to { usage.period = UsageModel.Period.Month },
        "usage.period.quarter" to { usage.period = UsageModel.Period.Quarter },
    )

/** Opens the command panel on the page, or closes it when it is already there. */
private fun AppStore.togglePanel(page: PanelPage): Boolean {
    if (panel == page) {
        closePanel()
        return true
    }
    if (!account.signedIn || (servers.isEmpty() && removedServers.isEmpty())) return false
    openPanel(page)
    return true
}

private fun AppStore.showThread(index: Int): Boolean {
    val row = sidebarRows().getOrNull(index) ?: return false
    uncover(row)
    return true
}

/** Opens the row in place of the settings or whatever else covers the threads, and keeps it in sight in the sidebar. */
private fun AppStore.uncover(row: Selection) {
    closeRoute()
    show(row)
    steppedTo = row
}

/** Opens the row `offset` places from the open one in the sidebar, round from either end. From what the sidebar doesn't list, the next is the first and the previous the last. */
private fun AppStore.showThreadOffset(offset: Int): Boolean {
    val rows = sidebarRows(kept = selection)
    if (rows.isEmpty()) return false
    val open = rows.indexOf(selection)
    val next = if (open >= 0) open + offset else if (offset > 0) 0 else -1
    uncover(rows[next.mod(rows.size)])
    return true
}

/** The url and the number of the pull request the right panel shows, while its tab is the one in front. */
private val AppStore.shownPullRequest: Pair<String, Int>?
    get() {
        if (!rightPanel.isOpen) return null
        val active = rightPanel.tabs.active
        if (active != PanelTab.PullRequest && active !is PanelTab.PullRequestNumber) return null
        return shownPullRequestLink
    }

/** The pull request tab sets what it shows, for copying its link and number. */
var shownPullRequestLink: Pair<String, Int>? = null

// Changing the keyboard shortcuts, from the settings.

/** Gives the command the key, in place of the rule of `row` when it has one. */
fun AppStore.setShortcut(command: String, key: String, whenText: String?, replacing: ShortcutRow? = null) {
    val fields = buildMap<String, Any?> {
        put("command", command)
        put("key", key)
        if (!whenText.isNullOrBlank()) put("when", whenText)
        if (replacing != null && replacing.key.isNotEmpty()) put("replace", replacing.rule)
    }
    changeShortcuts("set_keybinding", fields)
}

fun AppStore.removeShortcut(row: ShortcutRow) = changeShortcuts("remove_keybinding", mapOf("rule" to row.rule))

fun AppStore.resetShortcut(command: String) = changeShortcuts("reset_keybinding", mapOf("command" to command))

/** Reads the key and the condition, as the rule of `row` if it has one, and says what they clash with. */
fun AppStore.checkShortcut(key: String, whenText: String?, row: ShortcutRow?, done: (ShortcutCheck) -> Unit) {
    val fields = buildMap<String, Any?> {
        put("key", key)
        whenText?.let { put("when", it) }
        if (row != null && row.key.isNotEmpty()) put("row", row.rule)
    }
    core.send("check_keybinding", fields) { result -> result.getOrNull()?.let { done(ShortcutCheck(it)) } }
}

private fun AppStore.changeShortcuts(type: String, fields: Map<String, Any?>) {
    core.send(type, fields) { result -> result.coreError?.let { errorMessage = it.message } }
}
