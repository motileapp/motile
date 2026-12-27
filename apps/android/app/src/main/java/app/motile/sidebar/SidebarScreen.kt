package app.motile.sidebar

import android.content.res.Configuration
import app.motile.core.AppUpdater
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.snapping.SnapPosition
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.DemoHooks
import app.motile.LocalStore
import app.motile.composer.DictationRow
import app.motile.core.AppStore
import app.motile.core.ListedDraft
import app.motile.core.PanelPage
import app.motile.core.Preferences
import app.motile.core.SearchResult
import app.motile.core.Selection
import app.motile.core.Server
import app.motile.core.ThreadInfo
import app.motile.core.ThreadSection
import app.motile.core.isSearchingThreads
import app.motile.core.jumpHints
import app.motile.core.openSearchResult
import app.motile.core.searchResults
import app.motile.layout.KeyboardFocus
import app.motile.layout.LocalDrawer
import app.motile.layout.keyboard
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.thread.ThreadPrompts
import app.motile.theme.IconSize
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.opacity
import app.motile.ui.AccountMenu
import app.motile.ui.MenuBuilder
import app.motile.ui.Appearing
import app.motile.ui.Confirmation
import app.motile.ui.ConfirmationDialog
import app.motile.ui.GlassButton
import app.motile.ui.GlassGroup
import app.motile.ui.ListJumpButtons
import app.motile.ui.HighlightButton
import app.motile.ui.Highlight
import app.motile.ui.Icon
import app.motile.ui.LogoMark
import app.motile.ui.MenuPopup
import app.motile.ui.Text
import app.motile.ui.ThemeDivider
import app.motile.ui.fadesHiddenEdges
import app.motile.ui.glassButton
import app.motile.ui.pressPosition
import app.motile.ui.rememberMenuState
import kotlinx.coroutines.flow.drop
import app.motile.core.BotInfo
import app.motile.core.GroupInfo
import app.motile.core.listedActive
import app.motile.core.listedBots
import app.motile.core.showsTopShelves
import app.motile.core.isChat
import app.motile.core.listedWorking
import app.motile.core.listedSleeping
import app.motile.core.botOfChat
import app.motile.core.groupOfChat
import app.motile.core.sleep
import app.motile.core.wake
import app.motile.core.botMenu
import app.motile.core.groupMenu
import app.motile.core.botServers
import app.motile.core.openNewBot
import app.motile.core.openNewGroup

/** What the sidebar lists, each with an id of its own in the list. */
private sealed interface SidebarItem {
    val id: String

    data object Drafts : SidebarItem {
        override val id = "drafts"
    }

    data class Active(val thread: ThreadInfo) : SidebarItem {
        override val id: String get() = thread.id
    }

    data class Result(val result: SearchResult) : SidebarItem {
        override val id: String get() = "result:${result.id}"
    }

    data object Empty : SidebarItem {
        override val id = "empty"
    }

    data object NewThread : SidebarItem {
        override val id = "newThread"
    }

    data class Header(val section: ThreadSection, val count: Int) : SidebarItem {
        override val id: String get() = "header:${section.raw}"
    }

    /** The line of the Bots or the Threads shelf at the top. */
    data class TopHeader(val shelf: TopShelf, val count: Int) : SidebarItem {
        override val id: String get() = "header:${shelf.raw}"
    }

    /** A slim row has an id of its own, or the list keeps the thread's active row for it. */
    data class Slim(val thread: ThreadInfo) : SidebarItem {
        override val id: String get() = "slim:${thread.id}"
    }

    /** An awake bot, on the Bots shelf. */
    data class Bot(val bot: BotInfo) : SidebarItem {
        override val id: String get() = bot.chatID
    }

    /** A bot that works or sleeps, on its shelf. */
    data class SlimBot(val bot: BotInfo) : SidebarItem {
        override val id: String get() = "slim:${bot.chatID}"
    }

    data class Group(val group: GroupInfo) : SidebarItem {
        override val id: String get() = group.chatID
    }

    data class SlimGroup(val group: GroupInfo) : SidebarItem {
        override val id: String get() = "slim:${group.chatID}"
    }

    /** A draft being sent, whose thread takes its row once it is there. */
    data class Starting(val listed: ListedDraft) : SidebarItem {
        override val id: String get() = "slim:${listed.id}"
    }

    /** The room that holds the sections at the bottom of the list while everything fits. */
    data object Gap : SidebarItem {
        override val id = "gap"
    }


    /** The thread of an active row or a shelf's, which can be moved among the others of its list. */
    val listedThread: ThreadInfo?
        get() = when (this) {
            is Active -> thread
            is Slim -> thread
            is Bot -> bot.chat
            is SlimBot -> bot.chat
            is Group -> group.chat
            is SlimGroup -> group.chat
            else -> null
        }

    val startingDraft: ListedDraft? get() = (this as? Starting)?.listed

    val rowThread: ThreadInfo?
        get() = when (this) {
            is Result -> result.chat
            else -> listedThread
        }
}

/**
 * The sidebar: the awake bots, the drafts, every active thread on every server, the working, the snoozed and the
 * archived ones, the servers and the account. On a phone it lies under the thread (`underThread`), which comes back over it
 * when something is opened; in a wide window it is a column beside it.
 */
@Composable
fun SidebarScreen(underThread: Boolean) {
    val store = LocalStore.current
    val drawer = LocalDrawer.current
    val focus = LocalFocusManager.current
    var botsExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.BOTS_EXPANDED_KEY)) }
    var threadsExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.THREADS_EXPANDED_KEY)) }
    var archivedExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.ARCHIVED_EXPANDED_KEY)) }
    var workingExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.WORKING_EXPANDED_KEY)) }
    var snoozedExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.SNOOZED_EXPANDED_KEY)) }
    var sleepingExpanded by remember { mutableStateOf(store.shelfExpanded(AppStore.SLEEPING_EXPANDED_KEY)) }
    var serversExpanded by remember { mutableStateOf(Preferences.bool("sidebar.serversExpanded")) }
    var renaming by remember { mutableStateOf<ThreadInfo?>(null) }
    var deleting by remember { mutableStateOf<ThreadInfo?>(null) }
    /** Why a swipe couldn't archive a thread: its agent is still at it. */
    var busy by remember { mutableStateOf<String?>(null) }
    /** The row a swipe has slid aside, by its id in the list. */
    var swiped by remember { mutableStateOf<String?>(null) }
    /** The search's result the arrow keys are on, which the keyboard's action key opens. */
    val highlighted = remember { Highlight() }
    val searchFocus = remember { FocusRequester() }
    var searchFocused by remember { mutableStateOf(false) }
    val list = rememberLazyListState()
    val reorder = rememberReorder(list)
    val peek = remember { ThreadPeek() }

    val searching = store.isSearchingThreads
    val bots = if (searching) emptyList() else store.listedBots
    val active = if (searching) emptyList() else store.listedActive
    val starting = if (searching) emptyList() else store.startingDrafts
    val sections = if (searching) emptyList() else listOf(
        ThreadSection.Working to store.listedWorking, ThreadSection.Sleeping to store.listedSleeping, ThreadSection.Snoozed to store.snoozedThreads,
        ThreadSection.Archived to store.archivedThreads,
    )
    fun expanded(section: ThreadSection) = when (section) {
        ThreadSection.Working -> workingExpanded
        ThreadSection.Sleeping -> sleepingExpanded
        ThreadSection.Snoozed -> snoozedExpanded
        else -> archivedExpanded
    }
    val results = store.searchResults
    val highlightedID = results.getOrNull(highlighted.index)?.id
    /** Only keys steer the results, so without a keyboard none is lit. */
    val keyboardWithKeys = LocalConfiguration.current.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
    val items = if (searching) searchItems(results, store.messageSearch.searching) else items(store, bots, active, starting, sections, ::expanded) { if (it == TopShelf.Bots) botsExpanded else threadsExpanded }
    val shown = reorder.arranged(items) { it.id }
    KeepsTop(list, shown.map { it.id }, moving = reorder.key != null)
    val gapIndex by rememberUpdatedState(shown.indexOf(SidebarItem.Gap))
    val gap = remember { SectionsGap { gapIndex } }
    val hints = store.jumpHints

    /** The rows the thread's row moves among: those of its list. */
    fun moving(thread: ThreadInfo): Moving {
        val among = store.movesAmong(thread)
        fun inList(item: SidebarItem) = item.listedThread?.takeIf { store.movesAmong(it) == among }
        return Moving(
            keys = { shown.map { it.id } },
            movable = { items.filter { item -> inList(item)?.let(store::moves) == true }.map { it.id }.toSet() },
            put = { index -> store.move(thread, index, items.map(::inList)) },
        )
    }

    fun setExpanded(section: ThreadSection, expanded: Boolean) {
        when (section) {
            ThreadSection.Working -> workingExpanded = expanded
            ThreadSection.Sleeping -> sleepingExpanded = expanded
            ThreadSection.Snoozed -> snoozedExpanded = expanded
            else -> archivedExpanded = expanded
        }
        Preferences.set(if (section == ThreadSection.Archived) AppStore.ARCHIVED_EXPANDED_KEY else "sidebar.${section.raw}Expanded", expanded)
    }

    fun expanded(shelf: TopShelf) = if (shelf == TopShelf.Bots) botsExpanded else threadsExpanded

    fun setExpanded(shelf: TopShelf, expanded: Boolean) {
        if (shelf == TopShelf.Bots) botsExpanded = expanded else threadsExpanded = expanded
        Preferences.set(if (shelf == TopShelf.Bots) AppStore.BOTS_EXPANDED_KEY else AppStore.THREADS_EXPANDED_KEY, expanded)
    }

    fun setServersExpanded(expanded: Boolean) {
        serversExpanded = expanded
        Preferences.set("sidebar.serversExpanded", expanded)
    }

    /** Puts the sidebar away where it lies under the thread. */
    fun showThread() {
        if (!underThread) return
        store.rightPanel.isOpen = false
        drawer.isOpen = false
    }

    fun open(selection: Selection) {
        store.select(selection)
        showThread()
    }

    /** Opens what the search found, ends the search and puts the sidebar away. */
    fun openSearchResult(result: SearchResult) {
        focus.clearFocus()
        store.openSearchResult(result)
        showThread()
    }

    fun archive(thread: ThreadInfo) {
        if (thread.unfinished) {
            busy = when {
                thread.running -> "Still working"
                thread.monitoring -> "Still monitoring"
                else -> "Still waiting on its agents"
            }
            return
        }
        store.setArchived(listOf(thread.id), true, fromSidebar = true)
    }

    val palette = Theme.colors

    /** What a swipe offers on a thread's row: an active one is archived, its tick first, or snoozed; a working one only snoozed; a snoozed one woken and an archived one brought back. One being deleted offers nothing. */
    fun swipeActions(thread: ThreadInfo): List<SwipeAction> {
        if (thread.deleting) return emptyList()
        val snooze = if (store.snoozes(thread)) {
            listOf(SwipeAction(Symbol.AlarmClock, "Snooze", palette.warning, menu = { snoozeItems(store, listOf(thread.id), fromSidebar = true) }))
        } else {
            emptyList()
        }
        return when (thread.section) {
            ThreadSection.Active -> {
                val tint = if (thread.unfinished) palette.mutedForeground else palette.success
                listOf(SwipeAction(Symbol.Check, "Archive", tint, leaves = !thread.unfinished, perform = { archive(thread) })) + snooze
            }
            ThreadSection.Working -> snooze
            ThreadSection.Snoozed -> listOf(SwipeAction(Symbol.AlarmClockOff, "Wake", palette.warning, perform = { store.wake(listOf(thread.id)) }))
            ThreadSection.Archived -> listOf(
                SwipeAction(Symbol.Undo2, "Unarchive", palette.mutedForeground, perform = { store.setArchived(listOf(thread.id), false) }),
            )
            ThreadSection.Sleeping -> emptyList()
        }
    }

    /** A bot or a group chat is put to rest as a thread is archived, with the same check, and woken as one is brought back. */
    fun chatSwipeActions(asleep: Boolean, unreachable: Boolean, sleep: () -> Unit, wake: () -> Unit): List<SwipeAction> = when {
        unreachable -> emptyList()
        asleep -> listOf(SwipeAction(Symbol.Undo2, "Wake", palette.mutedForeground, perform = wake))
        else -> listOf(SwipeAction(Symbol.Check, "Rest", palette.success, leaves = true, perform = sleep))
    }

    fun swipeActions(bot: BotInfo) = chatSwipeActions(bot.isAsleep, bot.deleting || bot.outOfReach, { store.sleep(bot, fromSidebar = true) }, { store.wake(bot) })

    fun swipeActions(group: GroupInfo) = chatSwipeActions(group.isAsleep, group.outOfReach, { store.sleep(group, fromSidebar = true) }, { store.wake(group) })

    fun swipe(row: String) = SwipeState(swiped == row) { open ->
        if (open) swiped = row else if (swiped == row) swiped = null
    }

    fun beginRename(thread: ThreadInfo) {
        renaming = thread
    }

    LaunchedEffect(store) {
        snapshotFlow { store.threadsShown }.drop(1).collect {
            peek.hide()
            if (underThread) drawer.isOpen = false
        }
    }
    LaunchedEffect(store) {
        snapshotFlow { store.find.shown }.drop(1).collect { if (it) showThread() }
    }
    LaunchedEffect(store) {
        snapshotFlow { store.serversExpandedRequests }.drop(1).collect { serversExpanded = true }
    }
    LaunchedEffect(store.revealedThreadID) {
        val revealed = store.revealedThreadID ?: return@LaunchedEffect
        store.shelf(revealed)?.let { return@LaunchedEffect setExpanded(it, true) }
        setExpanded(if (store.isChat(revealed)) TopShelf.Bots else TopShelf.Threads, true)
    }
    LaunchedEffect(store.expandStep) {
        val step = store.expandStep ?: return@LaunchedEffect
        TopShelf.entries.firstOrNull { it.raw == step.removePrefix("-") }?.let { return@LaunchedEffect setExpanded(it, !step.startsWith("-")) }
        val section = ThreadSection.entries.firstOrNull { it.raw == step.removePrefix("-") } ?: return@LaunchedEffect
        setExpanded(section, !step.startsWith("-"))
    }
    LaunchedEffect(store.swipeStep) {
        val thread = store.swipeStep?.let(store::anyThread) ?: return@LaunchedEffect
        swiped = if (thread.section == ThreadSection.Active) thread.id else "slim:${thread.id}"
    }
    val revealed = store.revealedThreadID
    val target = when {
        searching -> highlightedID?.let { "result:$it" }
        revealed != null -> items.firstOrNull { (it.rowThread?.id ?: it.startingDraft?.id) == revealed }?.id
        else -> when (val stepped = store.steppedTo) {
            is Selection.Thread -> items.firstOrNull { it.listedThread?.id == stepped.id }?.id
            is Selection.Draft -> (items.firstOrNull { it.startingDraft?.id == stepped.id } ?: SidebarItem.Drafts).id
            null -> null
        }
    }
    val targetIndex = target?.let { id -> shown.indexOfFirst { it.id == id } } ?: -1
    val revealedSection = if (starting.any { it.id == store.revealedThreadID }) {
        ThreadSection.Working
    } else {
        sections.firstOrNull { (_, threads) -> threads.any { it.id == store.revealedThreadID } }?.first
    }
    val anchorIndex = revealedSection?.let { section -> shown.indexOfFirst { it.id == "header:${section.raw}" } } ?: -1
    LaunchedEffect(target) {
        if (targetIndex < 0) return@LaunchedEffect
        reveal(list, targetIndex, !searching && store.revealedThreadID != null, anchorIndex.takeIf { it in 0..targetIndex })
    }
    LaunchedEffect(list.isScrollInProgress) {
        if (list.isScrollInProgress) swiped = null
    }
    val resultIDs = results.map { it.id }
    val lastResults = remember { arrayOf(resultIDs) }
    LaunchedEffect(resultIDs) {
        val kept = lastResults[0].take(highlighted.index + 1)
        if (resultIDs.take(kept.size) != kept) highlighted.index = 0
        lastResults[0] = resultIDs
    }
    LaunchedEffect(store.searchFocusRequests) {
        if (store.searchFocusRequests == 0) return@LaunchedEffect
        if (underThread) drawer.isOpen = true
        withFrameNanos {}
        runCatching { searchFocus.requestFocus() }
    }
    DisposableEffect(searchFocus) {
        val hook: (String) -> Unit = { text ->
            runCatching { searchFocus.requestFocus() }
            store.threadSearch = text
        }
        DemoHooks.search = hook
        onDispose {
            if (DemoHooks.search === hook) DemoHooks.search = null
            if (searchFocused) KeyboardFocus.editable = false
        }
    }
    ReorderScrolling(reorder, list)

    Column(
        Modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout).union(WindowInsets.keyboard).only(WindowInsetsSides.Top + WindowInsetsSides.Bottom + WindowInsetsSides.Start))
            .pointerInput(Unit) { detectTapGestures { Platform.endEditing() } },
    ) {
        Header(store)
        Box(Modifier.weight(1f).fillMaxWidth()) {
            LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = 12.dp), verticalArrangement = gap) {
                items(shown, key = { it.id }, contentType = { it::class }) { item ->
                    val lift = reorder.lift(item.id)
                    Box(Modifier.placed(this, reorder, item.id)) {
                        when (item) {
                            SidebarItem.Drafts -> DraftRows(swipe = { swipe("draft:$it") }, jumps = hints, open = ::open)
                            is SidebarItem.Active -> {
                                val thread = item.thread
                                val row = @Composable {
                                    MovableRow(store, thread, item.id, !searching && store.moves(thread), reorder, moving(thread), ::beginRename, { deleting = it }) { modifier, content, onLongClick ->
                                        ThreadRow(
                                            thread, store.projectsByID[thread.projectID]?.seen(thread), selected = store.selection == Selection.Thread(thread.id),
                                            modifier = modifier.peeks(thread.id, peek), contentModifier = content, jump = hints[Selection.Thread(thread.id)],
                                            lift = lift, onLongClick = onLongClick, open = ::open,
                                        )
                                    }
                                }
                                if (store.onRemovedServer(thread)) {
                                    row()
                                } else {
                                    RowSwipe(swipeActions(thread), isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange, content = row)
                                }
                            }
                            is SidebarItem.Result -> {
                                val result = item.result
                                val thread = result.threadInfo
                                val menu: (MenuBuilder.() -> Unit)? = when (result) {
                                    is SearchResult.Bot -> ({ botMenu(store, result.bot) })
                                    is SearchResult.Group -> ({ groupMenu(store, result.group) })
                                    else -> thread?.takeIf { !it.deleting }?.let { found -> { threadMenu(store, found, ::beginRename) { deleting = it } } }
                                }
                                WithMenu(menu) { modifier, openMenu ->
                                    SearchResultRow(
                                        result, highlighted = keyboardWithKeys && result.id == highlightedID, modifier = modifier.peeks(null as Peeked?, peek),
                                        jump = hints[result.selection], onLongClick = openMenu, open = ::openSearchResult,
                                    )
                                }
                            }
                            SidebarItem.Empty -> Box(Modifier.fillMaxWidth().padding(horizontal = sidebarEdge, vertical = 10.dp)) {
                                if (searching) {
                                    SearchEmptyLine(TextSize.Sm)
                                } else {
                                    Text(if (store.allThreads.isEmpty() && store.bots.isEmpty()) "No threads yet" else "No active threads", size = TextSize.Sm, color = Theme.colors.mutedStrongerForeground)
                                }
                            }
                            SidebarItem.NewThread -> NewThreadRow(Modifier.fillMaxWidth().height(lineHeight))
                            SidebarItem.Gap -> Box(Modifier.fillMaxWidth().height(listDividerHeight))
                            is SidebarItem.Header -> SectionHeader(item.section.title, item.count, expanded(item.section)) {
                                setExpanded(item.section, !expanded(item.section))
                            }
                            is SidebarItem.TopHeader -> SectionHeader(item.shelf.title, item.count, expanded(item.shelf)) {
                                setExpanded(item.shelf, !expanded(item.shelf))
                            }
                            is SidebarItem.Slim -> {
                                val thread = item.thread
                                val menuless = store.onRemovedServer(thread) || thread.deleting
                                val row = @Composable {
                                    MovableRow(store, thread, item.id, !searching && store.moves(thread), reorder, moving(thread), ::beginRename, { deleting = it }) { modifier, content, onLongClick ->
                                        SlimThreadRow(
                                            thread, store.projectsByID[thread.projectID], selected = store.selection == Selection.Thread(thread.id),
                                            modifier = modifier.fillMaxWidth().height(lineHeight).peeks(thread.id, peek), contentModifier = content,
                                            jump = hints[Selection.Thread(thread.id)], lift = lift, onLongClick = onLongClick, open = ::open,
                                        )
                                    }
                                }
                                val actions = swipeActions(thread)
                                if (menuless || actions.isEmpty()) {
                                    row()
                                } else {
                                    RowSwipe(actions, isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange, content = row)
                                }
                            }
                            is SidebarItem.Starting -> StartingRow(item.listed, Modifier.fillMaxWidth().height(lineHeight), hints[Selection.Draft(item.listed.id)], open = ::open)
                            is SidebarItem.Bot -> {
                                val bot = item.bot
                                RowSwipe(swipeActions(bot), isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange) {
                                    MovableChatRow(bot.chat, item.id, !searching && store.moves(bot.chat), reorder, moving(bot.chat), { botMenu(store, bot) }) { modifier, content, onLongClick ->
                                        BotRow(
                                            bot, store.selection == Selection.Thread(bot.chatID), modifier.peeks(Peeked.Bot(bot.id), peek), hints[Selection.Thread(bot.chatID)], lift,
                                            onLongClick, content, ::open,
                                        )
                                    }
                                }
                            }
                            is SidebarItem.SlimBot -> {
                                val bot = item.bot
                                RowSwipe(swipeActions(bot), isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange) {
                                    MovableChatRow(bot.chat, item.id, !searching && store.moves(bot.chat), reorder, moving(bot.chat), { botMenu(store, bot) }) { modifier, content, onLongClick ->
                                        SlimBotRow(
                                            bot, store.selection == Selection.Thread(bot.chatID), modifier.fillMaxWidth().height(lineHeight).peeks(Peeked.Bot(bot.id), peek), hints[Selection.Thread(bot.chatID)], lift,
                                            onLongClick, content, ::open,
                                        )
                                    }
                                }
                            }
                            is SidebarItem.Group -> {
                                val group = item.group
                                RowSwipe(swipeActions(group), isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange) {
                                    MovableChatRow(group.chat, item.id, !searching && store.moves(group.chat), reorder, moving(group.chat), { groupMenu(store, group) }) { modifier, content, onLongClick ->
                                        GroupRow(
                                            group, store.selection == Selection.Thread(group.chatID), modifier.peeks(Peeked.Group(group.id), peek), hints[Selection.Thread(group.chatID)], lift,
                                            onLongClick, content, ::open,
                                        )
                                    }
                                }
                            }
                            is SidebarItem.SlimGroup -> {
                                val group = item.group
                                RowSwipe(swipeActions(group), isOpen = swiped == item.id, onOpenChange = swipe(item.id).onOpenChange) {
                                    MovableChatRow(group.chat, item.id, !searching && store.moves(group.chat), reorder, moving(group.chat), { groupMenu(store, group) }) { modifier, content, onLongClick ->
                                        SlimGroupRow(
                                            group, store.selection == Selection.Thread(group.chatID), modifier.fillMaxWidth().height(lineHeight).peeks(Peeked.Group(group.id), peek), hints[Selection.Thread(group.chatID)], lift,
                                            onLongClick, content, ::open,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
            ListJumpButtons(list)
        }
        val undo = store.undo
        val lastUndo = remember { arrayOf(undo) }
        if (undo != null) lastUndo[0] = undo
        Appearing(undo != null) { lastUndo[0]?.let { UndoRow(it) } }
        Appearing(DictationRow.shows(store.dictation)) { DictationRow() }
        Footer(
            store, searching = searchFocused || store.threadSearch.isNotEmpty(), searchFocus, highlighted,
            serversExpanded = serversExpanded, toggleServers = { setServersExpanded(!serversExpanded) },
            onFocusChange = { focused ->
                searchFocused = focused
                KeyboardFocus.editable = focused
            },
            openHighlighted = { store.searchResults.getOrNull(highlighted.index)?.let(::openSearchResult) },
            closeSearch = {
                store.threadSearch = ""
                focus.clearFocus()
                Platform.endEditing()
            },
        )
    }
    ThreadPeekCard(peek)
    busy?.let { title ->
        ConfirmationDialog(Confirmation(title, "Stop it first, then archive it.", dismissal = "OK")) { busy = null }
    }
    ThreadPrompts(renaming, deleting, endRenaming = { renaming = null }, endDeleting = { deleting = null })
}

/**
 * The awake bots and group chats, then the drafts and the active threads, each under a line while both are there, and under them the working, the snoozed
 * and the archived ones: each a line that opens into their list. The working one lists the drafts being sent first.
 */
private fun items(
    store: AppStore,
    bots: List<ThreadInfo>,
    active: List<ThreadInfo>,
    starting: List<ListedDraft>,
    sections: List<Pair<ThreadSection, List<ThreadInfo>>>,
    expanded: (ThreadSection) -> Boolean,
    shelfExpanded: (TopShelf) -> Boolean,
): List<SidebarItem> = buildList {
    val drafts = store.listedDrafts
    val shelves = showsTopShelves(bots, active, drafts)
    if (shelves) add(SidebarItem.TopHeader(TopShelf.Bots, bots.size))
    if (!shelves || shelfExpanded(TopShelf.Bots)) bots.forEach { add(store.item(it)) }
    if (shelves) add(SidebarItem.TopHeader(TopShelf.Threads, drafts.size + active.size))
    if (!shelves || shelfExpanded(TopShelf.Threads)) {
        // An empty row would stand first in the list without being seen, which leaves the list unable to tell it is at its top.
        if (drafts.isNotEmpty()) add(SidebarItem.Drafts)
        active.forEach { add(SidebarItem.Active(it)) }
        if (bots.isEmpty() && active.isEmpty()) add(SidebarItem.Empty)
        if (store.offersNewThread(drafts, bots + active)) add(SidebarItem.NewThread)
    }
    val shown = sections.filter { (section, threads) -> threads.isNotEmpty() || (section == ThreadSection.Working && starting.isNotEmpty()) }
    if (shown.isNotEmpty()) add(SidebarItem.Gap)
    shown.forEach { (section, threads) ->
        val drafts = if (section == ThreadSection.Working) starting else emptyList()
        add(SidebarItem.Header(section, drafts.size + threads.size))
        if (!expanded(section)) return@forEach
        drafts.forEach { add(SidebarItem.Starting(it)) }
        threads.forEach { thread ->
            add(store.botOfChat(thread.id)?.let(SidebarItem::SlimBot) ?: store.groupOfChat(thread.id)?.let(SidebarItem::SlimGroup) ?: SidebarItem.Slim(thread))
        }
    }
}

/** A bot's or a group chat's row on the Bots shelf. */
private fun AppStore.item(chat: ThreadInfo): SidebarItem =
    botOfChat(chat.id)?.let(SidebarItem::Bot) ?: groupOfChat(chat.id)?.let(SidebarItem::Group) ?: SidebarItem.Active(chat)

/** The shelves at the top while a bot is awake: the bots and the group chats, and the threads under them. */
private enum class TopShelf(val raw: String, val title: String) {
    Bots("bots", "Bots"),
    Threads("threads", "Threads"),
}

/**
 * Lays the list out top down, but while all of it fits, with the room it leaves above the gap's
 * row, so that the sections rest at the bottom.
 */
private class SectionsGap(private val index: () -> Int) : Arrangement.Vertical {
    override fun Density.arrange(totalSize: Int, sizes: IntArray, outPositions: IntArray) {
        val at = index()
        val spare = if (at in sizes.indices) maxOf(0, totalSize - sizes.sum()) else 0
        var y = 0
        sizes.forEachIndexed { i, size ->
            if (i == at) y += spare
            outPositions[i] = y
            y += size
        }
    }
}

/** What the search found, then the line that says the servers still search, or that line alone when it found nothing. */
private fun searchItems(results: List<SearchResult>, searching: Boolean): List<SidebarItem> = when {
    results.isEmpty() -> listOf(SidebarItem.Empty)
    searching -> results.map { SidebarItem.Result(it) } + SidebarItem.Empty
    else -> results.map { SidebarItem.Result(it) }
}

/**
 * Keeps the list at its top when its rows change there, as a thread that starts or ends its work
 * moves to the top. The list would keep the row in sight in its place and the moved one out of sight above it.
 */
@Composable
private fun KeepsTop(list: LazyListState, keys: List<String>, moving: Boolean) {
    val last = remember { arrayOf(keys) }
    if (keys == last[0]) return
    last[0] = keys
    if (moving || list.isScrollInProgress || list.canScrollBackward) return
    list.requestScrollToItem(0)
}

/** Scrolls the row into view, or to the top of the list, with `anchor` there in its place when both fit: its section's line. */
private suspend fun reveal(list: LazyListState, index: Int, toTop: Boolean, anchor: Int? = null) {
    if (toTop && anchor != null) {
        list.scrollToItem(anchor)
        val info = list.layoutInfo
        val row = info.visibleItemsInfo.firstOrNull { it.index == index }
        if (row == null || row.offset + row.size > info.viewportEndOffset) list.scrollToItem(index)
        return
    }
    if (toTop) return list.scrollToItem(index)
    val info = list.layoutInfo
    val visible = info.visibleItemsInfo.firstOrNull { it.index == index } ?: return list.scrollToItem(index)
    val below = visible.offset + visible.size - info.viewportEndOffset
    val above = info.viewportStartOffset - visible.offset
    when {
        below > 0 -> list.scrollBy(below.toFloat())
        above > 0 -> list.scrollBy(-above.toFloat())
    }
}

@Composable
private fun Header(store: AppStore) {
    Row(
        Modifier.fillMaxWidth().padding(start = sidebarEdge, end = sidebarRowInset + 2.dp, top = 6.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        LogoMark(motileMark, 24f, Theme.colors.foreground, Modifier.semantics { contentDescription = "Motile" })
        Spacer(Modifier.weight(1f))
        GlassGroup(8.dp) {
            val menu = rememberMenuState()
            Box {
                GlassButton(Symbol.Plus, "New thread, project or bot", onClick = { menu.open() })
                MenuPopup(menu) { newMenu(store) }
            }
            GlassButton(Symbol.Command, "Commands", onClick = { store.openPanel(PanelPage.Commands) })
        }
    }
}

/** What the sidebar's plus makes: a thread, a project, a bot or a group chat. */
private fun MenuBuilder.newMenu(store: AppStore) {
    item("New Thread", Symbol.SquarePen) { store.newThread() }
    item("Add Project", Symbol.FolderPlus, disabled = store.servers.isEmpty()) { store.addProject() }
    item("Create Bot", Symbol.BotFace, disabled = store.botServers.isEmpty()) { store.openNewBot() }
    item("Create Group Chat", Symbol.BotGroup, disabled = store.botServers.isEmpty()) { store.openNewGroup() }
}

/** A bot's or a group chat's row, with its menu where it is held, and lifted by a hold to be moved among the others of its list. */
@Composable
private fun MovableChatRow(
    chat: ThreadInfo,
    key: String,
    movable: Boolean,
    reorder: Reorder,
    moving: Moving,
    items: MenuBuilder.() -> Unit,
    row: @Composable (modifier: Modifier, content: Modifier, onLongClick: (() -> Unit)?) -> Unit,
) {
    val menu = rememberMenuState()
    Box {
        row(
            Modifier.pressPosition(menu),
            Modifier.reorders(
                movable, key, reorder, moving.keys, moving.movable, openMenu = { menu.openAtPress() }, closeMenu = { menu.close() }, put = moving.put,
            ),
            if (movable) ({}) else ({ menu.openAtPress() }),
        )
        if (!chat.deleting) MenuPopup(menu, items)
    }
}

/** Where a thread's row moves: among the rows of its list, of which `keys` are in the list's order. */
private class Moving(val keys: () -> List<String>, val movable: () -> Set<String>, val put: (Int) -> Unit)

/** A thread's row, with its menu where it is held, and lifted by a hold to be moved among the others of its list. */
@Composable
private fun MovableRow(
    store: AppStore,
    thread: ThreadInfo,
    key: String,
    movable: Boolean,
    reorder: Reorder,
    moving: Moving,
    rename: (ThreadInfo) -> Unit,
    delete: (ThreadInfo) -> Unit,
    row: @Composable (modifier: Modifier, content: Modifier, onLongClick: (() -> Unit)?) -> Unit,
) {
    val menu = rememberMenuState()
    val menuless = thread.deleting
    Box {
        row(
            Modifier.pressPosition(menu),
            // Inside the press, which takes every move after a hold for itself.
            Modifier.reorders(
                movable, key, reorder, moving.keys, moving.movable, openMenu = { menu.openAtPress() }, closeMenu = { menu.close() }, put = moving.put,
            ),
            // A hold on a row that moves lifts it, and its menu comes up from there.
            when {
                movable -> ({})
                menuless -> null
                else -> ({ menu.openAtPress() })
            },
        )
        if (!menuless) MenuPopup(menu) { threadMenu(store, thread, rename, delete) }
    }
}

@Composable
private fun SectionHeader(title: String, count: Int, expanded: Boolean, toggle: () -> Unit) {
    HighlightButton(onClick = toggle, modifier = Modifier.fillMaxWidth().height(lineHeight), radius = Radius.md, inset = rowMargin, opaque = true) {
        SectionLine(title, count, expanded, Modifier.fillMaxSize().padding(rowMargin).padding(horizontal = sidebarEdge - sidebarRowInset))
    }
}

/**
 * The servers and how the client reaches them, and under them the account, which leads to the
 * settings and the usage, the search and the way to a new thread. While it searches, the search
 * takes the line with a button that closes it.
 */
@Composable
private fun Footer(
    store: AppStore,
    searching: Boolean,
    searchFocus: FocusRequester,
    highlighted: Highlight,
    serversExpanded: Boolean,
    toggleServers: () -> Unit,
    onFocusChange: (Boolean) -> Unit,
    openHighlighted: () -> Unit,
    closeSearch: () -> Unit,
) {
    val border = Theme.colors.border
    val appear = scaleIn() + fadeIn()
    val leave = scaleOut() + fadeOut()
    val canStart = store.projects.isNotEmpty() || store.noProjects.isNotEmpty()
    Column(
        Modifier
            .fillMaxWidth()
            .drawBehind { drawLine(border, Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx()) }
            .padding(bottom = 8.dp),
    ) {
        // A new version of the client, where the sidebar ends, as on the Mac.
        val update = store.updater.state
        if (update != AppUpdater.State.Idle && update != AppUpdater.State.UpToDate) {
            AppUpdateRow(store.updater, Modifier.padding(start = sidebarEdge, end = sidebarEdge - serverButtonOutset, top = 8.dp, bottom = 8.dp))
            ThemeDivider()
        }
        if (store.servers.isNotEmpty()) {
            Servers(store, serversExpanded, toggleServers)
            ThemeDivider()
        }
        GlassGroup(8.dp, Modifier.fillMaxWidth().padding(start = sidebarEdge, end = sidebarEdge, top = 16.dp)) {
            Appearing(!searching, enter = appear, exit = leave) { AccountMenu() }
            SearchField(
                store.threadSearch, { store.threadSearch = it },
                Modifier
                    .weight(1f)
                    .height(GlassButton.side)
                    .glassButton(CircleShape)
                    .padding(start = 6.dp)
                    .steersSearch(store, highlighted),
                capsule = true, focusRequester = searchFocus, onFocusChange = onFocusChange, onSubmit = openHighlighted,
                selectAllRequests = store.searchFocusRequests,
            )
            Appearing(searching, enter = appear, exit = leave) { GlassButton(Symbol.X, "Close search", onClick = closeSearch) }
            Appearing(!searching, enter = appear, exit = leave) {
                GlassButton("New thread", onClick = { store.newThread() }, modifier = Modifier.opacity(Opacity.Disabled, on = !canStart), enabled = canStart, primary = true) {
                    Icon(Symbol.SquarePen, IconSize.Lg)
                }
            }
        }
    }
}

/** One line for every server that opens into a line for each, or the one server's line. */
@Composable
private fun Servers(store: AppStore, expanded: Boolean, toggle: () -> Unit) {
    val servers = store.servers
    if (servers.size == 1) {
        ServerStatsLine(store, servers[0])
        ServerErrors(servers)
        return
    }
    HighlightButton(onClick = toggle, radius = 0.dp, contentAlignment = Alignment.CenterStart) {
        Row(
            Modifier.fillMaxWidth().height(lineHeight).padding(horizontal = sidebarEdge),
            horizontalArrangement = Arrangement.spacedBy(7.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AllServersLine(servers, expanded, Modifier.weight(1f))
            SidebarChevron(expanded)
        }
    }
    if (expanded) ServerLines(store)
    ServerErrors(servers)
}

/** Why each server that isn't connected couldn't be reached, as its link last said, under the servers' lines. */
@Composable
private fun ServerErrors(servers: List<Server>) {
    val failing = servers.filter { it.state != Server.State.Connected && it.error != null }
    if (failing.isEmpty()) return
    Column(
        Modifier.fillMaxWidth().padding(start = sidebarEdge + 16.dp, end = sidebarEdge, top = 4.dp, bottom = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (server in failing) {
            val error = server.error ?: continue
            Text(
                if (servers.size == 1) error else "${server.shortName}: $error",
                Modifier.fillMaxWidth(),
                size = TextSize.Xs,
                color = Theme.colors.mutedStrongerForeground,
                maxLines = 3,
            )
        }
    }
}

/** A line for each server, under the line of them all. A long list scrolls, and rests between two lines. A hold lifts a line to move it. */
@Composable
private fun ServerLines(store: AppStore) {
    val servers = store.servers
    val state = rememberLazyListState()
    val reorder = rememberReorder(state)
    val haptics = LocalHapticFeedback.current
    ReorderScrolling(reorder, state)
    val shown = reorder.arranged(servers) { it.id }
    LazyColumn(
        Modifier.fillMaxWidth().height(serverLinesHeight(servers.size)).fadesHiddenEdges(state),
        state = state,
        flingBehavior = rememberSnapFlingBehavior(state, SnapPosition.Start),
        userScrollEnabled = reorder.key == null,
    ) {
        items(shown, key = { it.id }) { server ->
            Box(Modifier.placed(this, reorder, server.id, fades = false)) {
                ServerStatsLine(
                    store, server, reorder.lift(server.id),
                    Modifier.reorders(
                        servers.size > 1, server.id, reorder,
                        keys = { shown.map { it.id } },
                        movable = { servers.map { it.id }.toSet() },
                        openMenu = {}, closeMenu = {},
                        put = { index -> store.moveServer(server, index) },
                        lift = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) },
                    ),
                )
            }
        }
    }
}

/** A server's line, which opens the sheet of what its machine does. `moves` lifts it to move it, inside the press. */
@Composable
private fun ServerStatsLine(store: AppStore, server: Server, lift: Lift? = null, moves: Modifier = Modifier) {
    HighlightButton(onClick = { store.statsServerID = server.id }, radius = 0.dp, lit = store.statsServerID == server.id, lift = lift) {
        ServerLine(server, moves.fillMaxWidth().height(lineHeight).padding(start = sidebarEdge, end = sidebarEdge - serverButtonOutset))
    }
}

/** Up to seven and a half lines, half of the last showing so that the others plainly scroll, in at most 60% of the screen. */
@Composable
private fun serverLinesHeight(count: Int): Dp {
    val lines = lineHeight * minOf(count.toFloat(), 7.5f)
    return minOf(lines, LocalConfiguration.current.screenHeightDp.dp * 0.6f)
}
