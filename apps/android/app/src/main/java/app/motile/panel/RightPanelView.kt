package app.motile.panel

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Integration
import app.motile.core.selectedChat
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.sidebar.Reorder
import app.motile.sidebar.Lift
import app.motile.sidebar.ReorderScrolling
import app.motile.sidebar.placed
import app.motile.sidebar.rememberReorder
import app.motile.sidebar.reorders
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.iconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.Opacity
import app.motile.theme.Surface
import app.motile.theme.opacity
import app.motile.theme.wash
import app.motile.ui.ActionButton
import app.motile.ui.Disabled
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.KeyCaps
import app.motile.ui.MenuPopup
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.lined
import app.motile.ui.beside
import app.motile.ui.fadesHiddenSides
import app.motile.ui.onEscape
import app.motile.ui.pressPosition
import app.motile.ui.pressable
import app.motile.ui.rememberMenuState
import kotlin.math.max

/** What the open tab shows of the folder the thread works in. */
@Composable
fun PanelTabContent(active: PanelTab?) {
    val store = LocalStore.current
    // The agents, the media and the side chats are the thread's own, kept with it, so they show while the server is away too.
    if (active is PanelTab.SideChat) return key(active.threadID) { SideChatSurface(active.threadID) }
    if (active == PanelTab.Agents && store.panelTarget != null) return AgentsSurface()
    if (active == PanelTab.Media) store.panelTarget?.let { return MediaSurface(it.threadID) }
    if (active == PanelTab.Highlights) store.panelTarget?.let { return HighlightsSurface(it.threadID) }
    if (active == PanelTab.Screen) store.panelTarget?.let { return ScreenSurface(it) }
    val detail = store.rightPanel.tabs.detail
    if (store.selectedChat && detail != null && active == store.rightPanel.detailHome) return ChatDetailSurface(detail)
    val bot = store.selectedBot
    val group = store.selectedGroup
    if (active == PanelTab.Routines && bot != null) return BotRoutinesSurface(bot)
    if (active == PanelTab.Pages && bot != null) return BotPagesSurface(bot)
    if (active == PanelTab.Memory && bot != null) return key(bot.id) { BotMemorySurface(bot) }
    if (active == PanelTab.Members && group != null) return GroupMembersSurface(group)
    (if (active?.looksInFolder == true) store.folderUnavailable else store.panelUnavailable)?.let { return PanelMessage(it) }
    val target = store.panelTarget ?: return
    when (active) {
        PanelTab.Diff -> DiffSurface(target)
        PanelTab.Files -> FilesSurface(target)
        is PanelTab.File -> key(active.path) { FileSurface(target, active.path) }
        is PanelTab.Change -> key(active) { ChangeSurface(target, active.turn, active.path) }
        PanelTab.Agents -> AgentsSurface()
        PanelTab.Media -> MediaSurface(target.threadID)
        PanelTab.Highlights -> HighlightsSurface(target.threadID)
        PanelTab.Screen -> ScreenSurface(target)
        PanelTab.Routines, PanelTab.Pages, PanelTab.Memory -> PanelMessage("Only a bot has these.")
        PanelTab.Members -> PanelMessage("Only a group chat has members.")
        PanelTab.PullRequest -> PullRequestSurface(target)
        is PanelTab.PullRequestNumber -> key(active.number) { PullRequestSurface(target, active.number) }
        PanelTab.PullRequests -> PullRequestListSurface(target)
        PanelTab.Actions -> ActionsListSurface(target)
        is PanelTab.ActionRun -> key(active.runID) { ActionRunSurface(target, active.runID) }
        PanelTab.Linear -> LinearSurface(target)
        is PanelTab.LinearIssue -> key(active.issueID) { LinearIssueSurface(target, active.workspace, active.issueID) }
        PanelTab.Ricrac -> RicracSurface(target)
        is PanelTab.RicracIssue -> key(active.issueID) { RicracIssueSurface(target, active.workspace, active.issueID) }
        is PanelTab.SideChat -> SideChatSurface(active.threadID)
        is PanelTab.Terminal -> key(active.terminalID) { TerminalSurface(target, active.terminalID) }
        is PanelTab.Blank, null -> key(target.key) { PanelLauncher(target) }
    }
}

/** A file or a change a chat shows in place of its Files tab, or a group chat's Members tab. */
@Composable
private fun ChatDetailSurface(detail: PanelDetail) {
    val store = LocalStore.current
    store.panelUnavailable?.let { return PanelMessage(it) }
    val target = store.detailTarget(detail) ?: return PanelMessage("This bot is no longer on your server.")
    val back = PanelBack(store.rightPanel.detailHome, owner = target.name.takeIf { store.selectedGroup != null }) { store.rightPanel.showFiles() }
    when (val tab = detail.tab) {
        is PanelTab.File -> key(target.key, tab.path) { FileSurface(target, tab.path, back) }
        is PanelTab.Change -> key(target.key, tab) { ChangeSurface(target, tab.turn, tab.path, back) }
        else -> PanelMessage("This can't be shown here.")
    }
}

/** The button that leaves a chat's file or change for the tab it is shown in, and the member of a group chat whose home folder it is in. */
class PanelBack(private val home: PanelTab, val owner: String?, private val action: () -> Unit) {
    private val help: String get() = "Back to the ${home.title.lowercase()}"

    @Composable
    fun Button() = ActionButton(icon = Symbol.ArrowLeft, help = help, onClick = action)
}

@Composable
fun PanelLine(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(PanelLine.thickness).background(LocalPalette.current.border))
}

object PanelLine {
    /** How thick the line is, which a chat's open tab has its underline lie on. */
    val thickness = 1.dp
}

/** How far what a tab shows when it has nothing to show keeps from the panel's edges. */
val panelEmptyPadding = 48.dp

/** The words a tab says in the middle of the panel, on lines about 1.4 times as tall as they are. */
@Composable
fun PanelText(text: String, failed: Boolean = false) {
    val palette = LocalPalette.current
    Text(text, style = Theme.ui(TextSize.Xs).lined(17f), color = if (failed) palette.destructive else palette.mutedForeground, align = TextAlign.Center)
}

/** What a tab says in the middle of the panel when it has nothing to show. */
@Composable
fun PanelMessage(text: String, failed: Boolean = false) {
    Box(Modifier.fillMaxSize().padding(panelEmptyPadding), contentAlignment = Alignment.Center) {
        SelectionContainer {
            PanelText(text, failed)
        }
    }
}

/** What the changes tab says of a folder that is no git repository, with the button that makes it one. */
@Composable
internal fun NoRepositoryMessage(projectID: String) {
    val store = LocalStore.current
    Column(
        Modifier.fillMaxSize().padding(panelEmptyPadding),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        PanelText("This folder isn't a git repository.")
        val project = store.project(projectID)
        if (project != null && store.canInitializeGit(project)) {
            ActionButton("Initialize Git", Symbol.GitBranch, pending = project.id in store.initializingGit) { store.initializeGit(project) }
        }
    }
}

@Composable
fun PanelLoading() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Spinner(ControlSize.Large.symbol, color = LocalPalette.current.mutedStrongerForeground)
    }
}

/** The room between what a panel bar holds. Buttons side by side are put in a row of their own that gives it to them, so that it only looks empty. */
val panelBarGap = 2.dp

/**
 * The strip under the tabs with what the open tab is about and its buttons. A bar of controls over a
 * list keeps them `edge` from the sides, as far as the list keeps its rows. One that `leadsWithButton`
 * keeps that button as far from the side as from the top and bottom.
 */
@Composable
fun PanelBar(leadsWithButton: Boolean = false, content: @Composable RowScope.() -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        PanelBarRow(content, leadsWithButton)
        PanelLine()
    }
}

/** The bar of a tab that lists things, there however many it has: it says how many, or the tab's name until that is known. */
@Composable
fun PanelTitleBar(title: AnnotatedString) {
    PanelBar {
        Text(title, Modifier.weight(1f), size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground, maxLines = 1)
    }
}

@Composable
fun PanelTitleBar(title: String) = PanelTitleBar(AnnotatedString(title))

/** A bar of controls over a list on two rows, whose buttons at either end are as far from the sides as from the top and bottom. */
@Composable
fun PanelBar(leadsWithButton: Boolean = false, second: @Composable RowScope.() -> Unit, content: @Composable RowScope.() -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        PanelBarRow(content, leadsWithButton)
        Row(
            Modifier.fillMaxWidth().padding(start = panelBarButtonInset, end = panelBarButtonInset, top = panelBarGap / 2, bottom = panelBarButtonInset),
            horizontalArrangement = Arrangement.spacedBy(panelBarGap),
            verticalAlignment = Alignment.CenterVertically,
            content = second,
        )
        PanelLine()
    }
}

/** How far a button at either end of a panel bar is from the side: as far as from the top and bottom. */
private val panelBarButtonInset: Dp get() = (pressable(40f) - ControlSize.Regular.height) / 2

@Composable
private fun PanelBarRow(content: @Composable RowScope.() -> Unit, leadsWithButton: Boolean) {
    Row(
        Modifier.fillMaxWidth().height(pressable(40f))
            .padding(start = if (leadsWithButton) panelBarButtonInset else 14.dp, end = panelBarButtonInset),
        horizontalArrangement = Arrangement.spacedBy(panelBarGap),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

/** Said over what a tab shows when that is only a part of it. */
@Composable
fun PanelNote(text: String) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth()) {
        Text(
            text, Modifier.fillMaxWidth().background(palette.warning.wash()).padding(horizontal = 12.dp, vertical = 7.dp),
            size = TextSize.Xs, color = palette.warning,
        )
        PanelLine()
    }
}

object PanelTabStrip {
    /** How far the tabs keep from the strip's ends, as far as from its top and bottom. */
    val edge = 8.dp
    val height get() = ControlSize.Regular.height + edge * 2

    /** The edge in a bar of that height, which the tabs are centred in. */
    fun edgeIn(height: Dp) = (height - ControlSize.Regular.height) / 2
}

/** Scrolls so that the item is in the middle, as far as the row goes. */
internal suspend fun LazyListState.scrollToMiddle(index: Int) {
    if (index < 0) return
    withFrameNanos {}
    if (layoutInfo.visibleItemsInfo.none { it.index == index }) scrollToItem(index)
    val info = layoutInfo
    val item = info.visibleItemsInfo.firstOrNull { it.index == index } ?: return
    animateScrollBy(item.offset + item.size / 2f - (info.viewportStartOffset + info.viewportEndOffset) / 2f)
}

/** The open tabs, side by side and scrolled sideways when they don't fit, and the button that adds one. A hold lifts a tab to move it. */
@Composable
fun PanelTabStrip(tabs: PanelTabs, modifier: Modifier = Modifier, edge: Dp = PanelTabStrip.edge) {
    val store = LocalStore.current
    val strip = rememberLazyListState()
    val reorder = rememberReorder(strip)
    val index = tabs.tabs.indexOf(tabs.active)
    LaunchedEffect(tabs.active) { if (!tabs.isBlank) strip.scrollToMiddle(index) }
    ReorderScrolling(reorder, strip)
    val shown = reorder.arranged(tabs.tabs) { it.id }
    LazyRow(
        modifier.fillMaxHeight().fadesHiddenSides(strip, ChatTab.fade, ramp = ChatTab.fadeRamp),
        state = strip,
        contentPadding = PaddingValues(horizontal = edge - PanelTabChip.margin),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (!tabs.isBlank) {
            items(shown, key = { it.id }) { tab ->
                Box(Modifier.placed(this, reorder, tab.id, fades = false)) {
                    PanelTabChip(
                        tab, active = tab == tabs.active, lift = reorder.lift(tab.id), movable = tabs.tabs.size > 1, reorder = reorder,
                        keys = { shown.map { it.id } }, put = { store.rightPanel.moveTab(tab, it) },
                    )
                }
            }
        }
        if (store.panelUnavailable == null && !tabs.isBlank) {
            item(key = "new") { ActionButton(icon = Symbol.Plus, help = "New tab", margin = beside(start = PanelTabChip.margin)) { store.rightPanel.openBlank() } }
        }
    }
}

object PanelTabChip {
    /** The room on each side that looks empty but is the tab's, so no tap falls between tabs. */
    val margin = 1.dp
}

/** A tab of the strip, with its menu where it is held, and lifted by a hold to be moved where it moves. */
@Composable
fun PanelTabChip(tab: PanelTab, active: Boolean, lift: Lift?, movable: Boolean, reorder: Reorder, keys: () -> List<String>, put: (Int) -> Unit) {
    val store = LocalStore.current
    val panel = store.rightPanel
    val height = ControlSize.Regular.height
    val closeSize = ControlSize.Inset.height
    val closeMargin = ControlSize.insetMargin
    // How far above and under the tab a finger still presses it.
    val reach = max(0f, (Platform.minimumPress - height.value) / 2).dp
    val menu = rememberMenuState()
    Box(contentAlignment = Alignment.CenterEnd) {
        HighlightButton(
            onClick = { panel.activate(tab) },
            modifier = Modifier.pressPosition(menu),
            selected = active,
            inset = PaddingValues(vertical = reach, horizontal = PanelTabChip.margin),
            faded = true,
            small = true,
            lift = lift,
            // A hold on a tab that moves lifts it, and its menu comes up from there.
            onLongClick = if (movable) ({}) else ({ menu.openAtPress() }),
        ) {
            Row(
                Modifier
                    // Inside the press, which takes every move after a hold for itself.
                    .reorders(
                        movable, tab.id, reorder, keys, { keys().toSet() }, openMenu = { menu.openAtPress() }, closeMenu = { menu.close() }, put = put,
                    )
                    .padding(vertical = reach, horizontal = PanelTabChip.margin)
                    .height(height)
                    .widthIn(max = 180.dp)
                    .padding(start = 9.dp, end = closeMargin),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val sideChat = (tab as? PanelTab.SideChat)?.threadID
                val terminal = (tab as? PanelTab.Terminal)?.terminalID
                Icon(tab.symbol, iconSize(text = TextSize.Xs))
                Text(
                    sideChat?.let(store.sideChats::title) ?: terminal?.let(store.terminals::title) ?: tab.title, Modifier.weight(1f, fill = false),
                    size = TextSize.Xs, weight = FontWeight.Medium,
                    maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                )
                // A side chat that finished a turn while another tab showed.
                if (!active && sideChat != null && store.anyThread(sideChat)?.unread == true) UnreadDot()
                Spacer(Modifier.size(closeSize))
            }
            MenuPopup(menu) {
                item("Close") { panel.close(tab) }
                item("Close Others") { panel.closeOthers(tab) }
                item("Close All") { panel.closeAll() }
                tab.path?.let { path ->
                    divider()
                    item("Copy Path") { Platform.copy(path) }
                }
            }
        }
        if (active) {
            CompositionLocalProvider(LocalRow provides Surface.Layer.ControlLit) {
                ActionButton(
                    icon = Symbol.X, help = store.shortcuts.help("Close", "rightPanel.close"), size = ControlSize.Inset, symbolSize = ControlSize.Inset.smallSymbol,
                    modifier = Modifier.padding(end = closeMargin + PanelTabChip.margin),
                ) { panel.close(tab) }
            }
        }
    }
}

private val launcherTop = 20.dp

/** What a blank tab shows: the tabs there are to open, in the order kept for them. A hold lifts a row to move it. */
@Composable
private fun PanelLauncher(target: PanelTarget) {
    val store = LocalStore.current
    val panel = store.rightPanel
    val haptics = LocalHapticFeedback.current
    val list = rememberLazyListState()
    val reorder = rememberReorder(list)
    val keys = remember { LauncherKeys() }
    LaunchedEffect(target.serverID) {
        store.linear.read(target.serverID)
        store.ricrac.read(target.serverID)
    }
    // Only a keyboard with keys has a use for it; on a screen's keyboard a row's tap would bring the composer's up behind the panel.
    val keyboard = LocalConfiguration.current.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
    LaunchedEffect(panel.launcherFocus) {
        if (!panel.takeLauncherFocus() || !keyboard) return@LaunchedEffect
        runCatching { keys.requester.requestFocus() }
    }
    LaunchedEffect(keys.focused) { if (!keys.focused) keys.holds = false }
    DisposableEffect(Unit) { onDispose { keys.giveBack(store) } }
    ReorderScrolling(reorder, list)
    val entries = launcherEntries(store, target)
    val shown = reorder.arranged(entries) { it.tab.id }
    // The panel gives the composer the keyboard back once the tab is shown, and a side chat takes it for its own.
    val open = { entry: LauncherEntry ->
        keys.holds = false
        entry.action()
    }
    LazyColumn(
        Modifier
            .fillMaxSize()
            .onEscape { keys.giveBack(store) }
            .onKeyEvent { openByLetter(it, entries, open) }
            .onFocusChanged {
                keys.focused = it.hasFocus
                if (it.hasFocus) keys.holds = true
            }
            .focusRequester(keys.requester)
            .focusTarget(),
        state = list,
        contentPadding = PaddingValues(top = launcherTop, bottom = panelEndRoom),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        item(key = "launcher-title") {
            Text("Open", Modifier.padding(bottom = 12.dp), size = TextSize.Sm, weight = FontWeight.SemiBold, color = LocalPalette.current.foreground)
        }
        items(shown, key = { it.tab.id }) { entry ->
            Box(Modifier.width(250.dp).placed(this, reorder, entry.tab.id, fades = false)) {
                LauncherRow(
                    entry, store.shortcuts.shown, keys.focused, { open(entry) }, reorder.lift(entry.tab.id),
                    Modifier.reorders(
                        entries.size > 1, entry.tab.id, reorder,
                        keys = { shown.map { it.tab.id } },
                        movable = { entries.map { it.tab.id }.toSet() },
                        openMenu = {}, closeMenu = {},
                        put = { index -> panel.moveLauncherRow(entry.tab, index, entries.map { it.tab }) },
                        lift = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) },
                    ),
                )
            }
        }
    }
}

/** A row of the launcher: the tab it opens, and why it can't when it can't. */
private class LauncherEntry(val tab: PanelTab, val symbol: Symbol, val title: String, val reason: String?, val count: Int = 0, val action: () -> Unit)

/** The launcher's rows that show, in the order kept for them. */
private fun launcherEntries(store: AppStore, target: PanelTarget): List<LauncherEntry> {
    val panel = store.rightPanel
    return panel.launcherOrder.mapNotNull { tab ->
        when (tab) {
            PanelTab.Agents -> LauncherEntry(tab, Symbol.Bot, "Agents", null, count = store.agents.count { it.working }) { panel.open(tab) }
            PanelTab.Files -> LauncherEntry(tab, Symbol.Folder, "Files", store.folderUnavailable) { panel.open(tab) }
            PanelTab.Diff -> {
                val reason = store.folderUnavailable ?: if (target.repository) null else "Available in git repositories."
                LauncherEntry(tab, Symbol.Diff, "Diff", reason) { panel.showDiff() }
            }
            PanelTab.PullRequest -> LauncherEntry(tab, Symbol.GitPullRequest, "Pull Request", store.pullRequestsUnavailable) { panel.open(tab) }
            PanelTab.PullRequests -> if (!store.pullRequestsExtended) null else {
                LauncherEntry(tab, Symbol.List, "All Pull Requests", store.pullRequestsUnavailable) { panel.open(tab) }
            }
            PanelTab.Actions -> LauncherEntry(tab, Symbol.CirclePlay, "Actions", store.actionsUnavailable) { panel.open(tab) }
            PanelTab.Linear -> if (!store.isOn(Integration.Linear)) null else {
                LauncherEntry(tab, Symbol.Linear, if (store.linearConnected) "Linear" else "Connect Linear", store.linearUnavailable) { panel.open(tab) }
            }
            PanelTab.Ricrac -> if (!store.isOn(Integration.Ricrac)) null else {
                LauncherEntry(tab, Symbol.Ricrac, if (store.ricracConnected) "Ricrac" else "Connect Ricrac", store.ricracUnavailable) { panel.open(tab) }
            }
            PanelTab.Highlights -> LauncherEntry(tab, Symbol.Highlighter, "Highlights", null) { panel.open(tab) }
            PanelTab.Media -> LauncherEntry(tab, Symbol.Images, "Media", null) { panel.open(tab) }
            PanelTab.Screen -> if (!store.showsScreen) null else LauncherEntry(tab, Symbol.Monitor, "Screen", null) { panel.open(tab) }
            is PanelTab.SideChat -> {
                val thread = store.selectedThread?.takeIf(store::canHaveSideChats) ?: return@mapNotNull null
                val working = store.sideChatsOf(thread.id).count { it.running }
                LauncherEntry(tab, Symbol.MessagesSquare, "Side Chat", null, count = working) { store.sideChats.start() }
            }
            is PanelTab.Terminal -> if (!store.showsTerminals) null else {
                LauncherEntry(tab, Symbol.SquareTerminal, "Terminal", store.terminalUnavailable) { store.terminals.start() }
            }
            else -> null
        }
    }
}

/**
 * Whether the launcher has the keyboard. A loss only counts once the launcher still shows after it,
 * so a launcher that goes out of sight with the keyboard, as the thread changes, gives it back to the composer.
 */
private class LauncherKeys {
    val requester = FocusRequester()
    var focused by mutableStateOf(false)
    var holds = false

    fun giveBack(store: AppStore) {
        if (!holds) return
        holds = false
        store.focusComposerBesidePanel()
    }
}

/** Opens the row of a letter pressed with no modifier, when it is shown and enabled. Other letters are dropped. */
private fun openByLetter(event: KeyEvent, entries: List<LauncherEntry>, open: (LauncherEntry) -> Unit): Boolean {
    if (event.type != KeyEventType.KeyDown) return false
    if (event.isCtrlPressed || event.isMetaPressed || event.isAltPressed || event.isShiftPressed) return false
    val letter = event.utf16CodePoint.toChar().lowercaseChar()
    if (!letter.isLetter()) return false
    entries.firstOrNull { it.tab.launcherKey == letter && it.reason == null }?.let(open)
    return true
}

/** The space between two launcher rows' lights, which is the rows' own, so that it takes a tap. */
private val LAUNCHER_GAP = 2.dp

/** `modifier` goes inside the press, which takes every move after a hold for itself. Its letter shows only with a keyboard, dimmed while the launcher doesn't have it. */
@Composable
private fun LauncherRow(entry: LauncherEntry, showsKeys: Boolean, keysLive: Boolean, open: () -> Unit, lift: Lift?, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val foreground = palette.foreground
    val disabled = entry.reason != null
    Box {
        Disabled(disabled) {
            HighlightButton(
                onClick = open,
                modifier = Modifier.fillMaxWidth(),
                inset = PaddingValues(vertical = LAUNCHER_GAP / 2),
                lift = lift,
            ) {
                Row(
                    modifier
                        .fillMaxWidth()
                        .opacity(Opacity.Disabled, on = disabled)
                        .height(maxOf(ControlSize.Regular.height, Platform.minimumPress.dp) + LAUNCHER_GAP)
                        .padding(horizontal = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(entry.symbol, iconSize(text = TextSize.Sm), color = foreground)
                    // How many of its things work, in the working colour.
                    val words = buildAnnotatedString {
                        append(entry.title)
                        if (entry.count > 0) {
                            append(" ")
                            withStyle(SpanStyle(color = palette.mutedForeground)) { append("·") }
                            withStyle(SpanStyle(color = palette.process)) { append(" ${entry.count}") }
                        }
                    }
                    Text(words, Modifier.weight(1f), size = TextSize.Sm, color = foreground, maxLines = 1)
                    entry.tab.launcherKey?.takeIf { showsKeys }?.let { key ->
                        CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
                            // The key is the keyboard's, not part of the row's name.
                            Box(Modifier.opacity(Opacity.Disabled, on = !keysLive).clearAndSetSemantics {}) { KeyCaps(listOf(key.uppercase())) }
                        }
                    }
                }
            }
        }
    }
}
