package app.motile.sidebar

import androidx.compose.foundation.border
import app.motile.core.ServerPath
import app.motile.theme.Opacity
import app.motile.theme.TextSize
import app.motile.theme.symbolSide
import app.motile.core.ThreadSection
import app.motile.theme.at
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.background
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.ListedDraft
import app.motile.core.Project
import app.motile.core.PullRequest
import app.motile.core.Selection
import app.motile.core.Server
import app.motile.core.ThreadInfo
import app.motile.core.Time
import app.motile.core.UndoNotice
import app.motile.core.isSearchingThreads
import app.motile.composer.OFFLINE_DETAIL
import app.motile.platform.Symbol
import app.motile.settings.offLabel
import app.motile.platform.scaled
import app.motile.theme.iconSize
import app.motile.theme.IconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.LocalForeground
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.AgentIcon
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.KeyCaps
import app.motile.ui.MenuBuilder
import app.motile.ui.MenuPopup
import app.motile.ui.pressPosition
import app.motile.ui.rememberMenuState
import app.motile.ui.rowText
import app.motile.ui.ProjectIcon
import app.motile.ui.PullRequestLabel
import app.motile.ui.ServerLabel
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.ThemeDivider
import app.motile.ui.stateTint
import kotlinx.coroutines.delay

/** How far the rows' highlights stay from the sidebar's edges. */
val sidebarRowInset = 10.dp

/** The space between the rows' highlights, and around each one: it looks empty but is the row's. */
private val rowGap = 2.dp

/** The room between the parts of a row's status, and of its last line. */
private val statusGap = 9.dp
val rowMargin = PaddingValues(start = sidebarRowInset, top = rowGap / 2, end = sidebarRowInset, bottom = rowGap / 2)

/** How far a row's content stays from the sides of its highlight. */
val sidebarRowPadding = 8.dp

/** How far everything the sidebar shows stays from its sides, a row's content as well as a line's. */
val sidebarEdge = sidebarRowInset + sidebarRowPadding
val doneRowHeight = ControlSize.Regular.height

/** The height of a sidebar line that opens, or of one server's line. */
internal val lineHeight = 44.dp

/** How far the buttons of the server and update lines reach past the rows' edge, to look in line with it. */
internal val serverButtonOutset = 4.dp

/** One clock for every "5m" in the sidebar, so that they all change at once. */
object AgoClock {
    var now by mutableDoubleStateOf(Time.now())
        private set
    private val main = Handler(Looper.getMainLooper())
    private val tick = object : Runnable {
        override fun run() {
            now = Time.now()
            main.postDelayed(this, 30_000)
        }
    }

    init {
        main.postDelayed(tick, 30_000)
    }
}

/** The time now, once a second, for what counts up. */
@Composable
private fun everySecond(): Double {
    val now by produceState(Time.now()) {
        while (true) {
            delay(Time.untilNextSecond())
            value = Time.now()
        }
    }
    return now
}

/** The last part of a path, as a folder's name. */
internal fun lastComponent(path: String): String = ServerPath.name(path)

/** The folder with its server's home as `~`. */
fun shortenedFolder(path: String, home: String): String {
    if (home.isEmpty() || !path.startsWith(home)) return path
    val rest = path.drop(home.length)
    val windows = rest.startsWith("\\") && home.getOrNull(1) == ':'
    if (rest.isNotEmpty() && !rest.startsWith("/") && !windows) return path
    return "~$rest"
}

val Project.checkoutSymbol: Symbol
    get() {
        val git = git
        if (git != null && git.branch == null) return Symbol.GitCommitHorizontal
        return if (worktree == null) Symbol.GitBranch else Symbol.FolderGit2
    }

/**
 * The colour of its status when it waits for the user, as its sidebar row shows it: an approval,
 * its usage limit, or a reply they haven't seen. None while it or its agents work.
 */
fun ThreadInfo.attentionColor(palette: Palette): Color? = when {
    waitsFor != null -> palette.warning
    working || moving != null || gitStage != null || monitoring -> null
    interruption != null || woke -> palette.warning
    unread -> palette.success
    else -> null
}

val ThreadInfo.attentionColor: Color?
    @Composable @ReadOnlyComposable get() = attentionColor(LocalPalette.current)

/** Whether the sidebar offers to start a thread: there is somewhere to start it, and nothing above the offer. */
fun AppStore.offersNewThread(drafts: List<ListedDraft>, active: List<ThreadInfo>): Boolean {
    if (isSearchingThreads || drafts.isNotEmpty() || active.isNotEmpty()) return false
    return projects.isNotEmpty() || noProjects.isNotEmpty()
}

/** What a thread's menu offers, in groups a line divides. A removed server's thread can only be deleted. */
fun MenuBuilder.threadMenu(store: AppStore, thread: ThreadInfo, rename: (ThreadInfo) -> Unit, delete: (ThreadInfo) -> Unit) {
    if (thread.deleting) return
    if (store.onRemovedServer(thread)) return item("Delete", destructive = true) { delete(thread) }
    if (thread.isArchived) {
        item("Unarchive") { store.setArchived(listOf(thread.id), false) }
    } else {
        item("Archive", disabled = thread.unfinished) { store.setArchived(listOf(thread.id), true) }
    }
    when {
        thread.section == ThreadSection.Snoozed -> item("Wake") { store.wake(listOf(thread.id)) }
        store.snoozes(thread) -> submenu("Snooze") { snoozeItems(store, listOf(thread.id), fromSidebar = true) }
    }
    if (thread.canFork) item("Fork") { store.forks.fork(thread) }
    if (thread.mergesInto != null) item("Merge Back") { store.forks.mergeBack(thread) }
    item("Rename") { rename(thread) }
    if (store.canMove(thread)) item("Move to Server") { store.chooseMove(thread) }
    projectItems(store, thread)
    item("Details") { store.detailsThreadID = thread.id }
    divider()
    item("Delete", destructive = true) { delete(thread) }
}

/** For a thread without a project, making its folder a project or moving it to one; for a project's, going on without one. */
private fun MenuBuilder.projectItems(store: AppStore, thread: ThreadInfo) {
    if (!store.movesBetweenProjects(thread)) return
    val project = store.project(thread.projectID) ?: return
    val busy = thread.unfinished
    if (!project.noProject) return item("Continue Without Project", disabled = busy) { store.continueWithoutProject(thread) }
    if (store.turnsIntoProject(thread)) item("Turn into Project", disabled = busy) { store.turnIntoProject(thread) }
    val targets = store.projectTargets(thread)
    if (targets.isEmpty()) return
    submenu("Move to Project") {
        for (target in targets) item(target.name, disabled = busy) { store.moveToProject(thread, target) }
    }
}

/** Motile's mark, as the app icon draws it, in a square of 24. */
internal val motileMark: Path by lazy {
    PathParser().parsePathString(
        "M18.477 1.929c1.107.2 1.988 1.241 1.701 2.468-.281 1.205.603 2.372 1.883 2.488 1.863.167 2.616 2.39 1.212 3.577a1.994 1.994 0 0 0 0 3.075c1.404 1.186.651 3.41-1.212 3.577-1.28.116-2.164 1.284-1.883 2.488.41 1.752-1.56 3.126-3.17 2.212-1.107-.63-2.538-.184-3.048.95-.508 1.128-1.81 1.484-2.818 1.068-.934-.385-.922-1.601-.598-2.559L16.52 3.63c.315-.929.993-1.874 1.958-1.7zm-8.437-.693C10.547.108 11.849-.248 12.857.168c.934.385.922 1.6.598 2.558L7.48 20.37c-.314.929-.992 1.874-1.957 1.7-1.107-.199-1.988-1.241-1.701-2.469.281-1.204-.603-2.372-1.884-2.488-1.863-.167-2.615-2.39-1.21-3.577a1.995 1.995 0 0 0 0-3.075c-1.405-1.187-.653-3.41 1.21-3.577 1.28-.116 2.165-1.283 1.884-2.488-.41-1.751 1.56-3.125 3.17-2.21 1.106.629 2.538.182 3.048-.95z",
    ).toPath()
}

/** An active thread: its project and what it is doing on the first line, its title on the second, where it works, its pull request, its server and its agent on the third. */
object ThreadRow {
    val sidePadding = 8.dp
    val topPadding = 5.dp
    val bottomPadding = 7.dp
    val titleHeight = scaled(16f).dp
}

@Composable
fun ThreadRow(
    thread: ThreadInfo,
    project: Project?,
    selected: Boolean,
    modifier: Modifier = Modifier,
    /** The keys that open it, while they are held. */
    jump: String? = null,
    lift: Lift? = null,
    onLongClick: (() -> Unit)? = null,
    /** On what the row shows, inside its press: it sees a touch before the press does. */
    contentModifier: Modifier = Modifier,
    open: (Selection) -> Unit,
) {
    val store = LocalStore.current
    val palette = Theme.colors
    val readOnly = store.onRemovedServer(thread)
    val hover = remember { MutableInteractionSource() }
    val hovering by hover.collectIsHoveredAsState()
    HighlightButton(
        onClick = { open(Selection.Thread(thread.id)) },
        modifier = modifier.hoverable(hover),
        radius = Radius.md,
        selected = selected,
        lift = lift,
        inset = rowMargin,
        hovered = hovering,
        opaque = true,
        onLongClick = onLongClick,
    ) {
        Column(
            contentModifier
                .fillMaxWidth()
                .padding(rowMargin)
                .padding(start = ThreadRow.sidePadding, end = ThreadRow.sidePadding, top = ThreadRow.topPadding, bottom = ThreadRow.bottomPadding),
        ) {
            Row(Modifier.height(scaled(22f).dp), verticalAlignment = Alignment.CenterVertically) {
                ProjectIcon(project, size = iconSize(text = TextSize.Xs))
                Text(
                    project?.name ?: lastComponent(thread.cwd), Modifier.weight(1f).padding(start = 6.dp, end = 6.dp),
                    size = TextSize.Xs, weight = FontWeight.Medium, color = palette.mutedForeground, maxLines = 1,
                )
                CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
                    if (jump != null) KeyCaps(listOf(jump)) else ThreadStatus(thread, readOnly)
                }
            }
            Text(
                thread.title,
                Modifier.height(ThreadRow.titleHeight).padding(top = 1.dp),
                size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1,
                color = rowText(),
            )
            Spacer(Modifier.height(5.dp))
            CompositionLocalProvider(LocalForeground provides palette.mutedStrongerForeground) {
                Row(Modifier.height(scaled(16f).dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) {
                        val branch = project?.branch
                        if (project != null && branch != null) {
                            CheckoutLabel(project.checkoutSymbol, branch)
                        } else {
                            ThreadFolderLabel(thread.serverID, thread.cwd)
                        }
                    }
                    Row(Modifier.padding(start = 6.dp), horizontalArrangement = Arrangement.spacedBy(statusGap), verticalAlignment = Alignment.CenterVertically) {
                        if (!readOnly) project?.pullRequest(thread)?.let { ThreadPullRequestLabel(thread, it, open = open) }
                        ThreadServerLabel(thread.serverID)
                        AgentIcon(thread.agent, size = iconSize(text = TextSize.Xs))
                    }
                }
            }
        }
    }
}

/** A thread's pull request in its row. A tap opens the thread and then the pull request's tab, as View PR does. */
@Composable
private fun ThreadPullRequestLabel(thread: ThreadInfo, pullRequest: PullRequest, colored: Boolean = true, open: (Selection) -> Unit) {
    val store = LocalStore.current
    PullRequestLabel(pullRequest, colored = colored) {
        open(Selection.Thread(thread.id))
        store.showPullRequest(pullRequest.url)
    }
}

/** The folder a thread works in, with its server's home as `~`. */
@Composable
fun ThreadFolderLabel(serverID: String, folder: String) {
    val store = LocalStore.current
    CheckoutLabel(Symbol.Folder, shortenedFolder(folder, store.server(serverID)?.home ?: ""))
}

/** Where a thread works, on the last line of its row. */
@Composable
private fun CheckoutLabel(symbol: Symbol, text: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(symbol, iconSize(text = TextSize.Xs))
        Text(text, size = TextSize.Xs, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
}

/** The server a thread is on, when there is more than one. */
@Composable
private fun ThreadServerLabel(serverID: String) {
    val store = LocalStore.current
    if (store.servers.size + store.removedServers.size <= 1) return
    val server = store.server(serverID) ?: return
    ServerLabel(server)
}

/** The threads that haven't been sent yet, above the others, and a line under them. */
@Composable
fun DraftRows(
    swipe: (String) -> SwipeState = { SwipeState.Closed },
    /** The keys that open each, while they are held. */
    jumps: Map<Selection, String> = emptyMap(),
    open: (Selection) -> Unit,
) {
    val store = LocalStore.current
    val listed = store.listedDrafts
    if (listed.isEmpty()) return
    Column {
        for (draft in listed) {
            val jump = jumps[Selection.Draft(draft.id)]
            if (draft.sending) {
                DraftRow(draft, jump = jump, open = open)
                continue
            }
            val swiped = swipe(draft.id)
            RowSwipe(
                Symbol.Trash2, "Discard Draft", tint = Theme.colors.destructive, isOpen = swiped.isOpen, onOpenChange = swiped.onOpenChange,
                action = { store.discard(draft.draft) },
            ) {
                WithMenu({ item("Discard Draft", destructive = true) { store.discard(draft.draft) } }) { modifier, openMenu ->
                    DraftRow(draft, modifier, jump, openMenu, open)
                }
            }
        }
        ListDivider()
    }
}

/** How tall the list's divider is, with the room around it. */
val listDividerHeight = 1.dp + (4.dp + rowGap / 2) * 2

/** The line under the drafts. Its height is also the least room over the sections. */
@Composable
fun ListDivider() {
    ThemeDivider(Modifier.padding(horizontal = sidebarEdge, vertical = 4.dp + rowGap / 2), dashed = true)
}

/** Whether a row is slid aside to show its button, and what changes that. */
class SwipeState(val isOpen: Boolean, val onOpenChange: (Boolean) -> Unit) {
    companion object {
        val Closed = SwipeState(false) {}
    }
}

/** A draft, laid out like a thread's row: its project and "Draft", or "Sending" while its first message is on its way, what was written in it, where it will work, its server and its agent. */
@Composable
private fun DraftRow(listed: ListedDraft, modifier: Modifier = Modifier, jump: String? = null, onLongClick: (() -> Unit)? = null, open: (Selection) -> Unit) {
    val store = LocalStore.current
    val palette = Theme.colors
    val project = store.project(listed.draft.projectID)
    val selected = store.selection == Selection.Draft(listed.id)
    val hover = remember { MutableInteractionSource() }
    val hovering by hover.collectIsHoveredAsState()
    HighlightButton(
        onClick = { open(Selection.Draft(listed.id)) },
        modifier = modifier.hoverable(hover),
        radius = Radius.md,
        selected = selected,
        inset = rowMargin,
        hovered = hovering,
        opaque = true,
        onLongClick = onLongClick,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(rowMargin)
                .padding(start = ThreadRow.sidePadding, end = ThreadRow.sidePadding, top = ThreadRow.topPadding, bottom = ThreadRow.bottomPadding),
        ) {
            CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
                Row(Modifier.height(scaled(22f).dp), verticalAlignment = Alignment.CenterVertically) {
                    ProjectIcon(project, size = iconSize(text = TextSize.Xs))
                    Text(project?.name ?: "No project", Modifier.weight(1f).padding(horizontal = 6.dp), size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
                    when {
                        jump != null -> KeyCaps(listOf(jump))
                        listed.sending -> Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                            Spinner(iconSize(text = TextSize.Xs))
                            Text("Sending", size = TextSize.Xs, weight = FontWeight.Medium)
                        }
                        hovering -> ActionButton(icon = Symbol.X, help = "Discard draft", size = ControlSize.Small) { store.discard(listed.draft) }
                        else -> Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(Symbol.File, iconSize(text = TextSize.Xs))
                            Text("Draft", size = TextSize.Xs, weight = FontWeight.Medium)
                        }
                    }
                }
            }
            Text(
                listed.preview,
                Modifier.height(ThreadRow.titleHeight).padding(top = 1.dp),
                size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1,
                color = rowText(),
            )
            Spacer(Modifier.height(5.dp))
            CompositionLocalProvider(LocalForeground provides palette.mutedStrongerForeground) {
                Row(Modifier.height(scaled(16f).dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) {
                        val branch = project?.branch
                        when {
                            project != null && branch != null -> CheckoutLabel(project.checkoutSymbol, branch)
                            project != null -> ThreadFolderLabel(project.serverID, project.path)
                        }
                    }
                    Row(Modifier.padding(start = 6.dp), horizontalArrangement = Arrangement.spacedBy(statusGap), verticalAlignment = Alignment.CenterVertically) {
                        project?.let { ThreadServerLabel(it.serverID) }
                        store.agentOf(listed.draft)?.let { AgentIcon(it, size = iconSize(text = TextSize.Xs)) }
                    }
                }
            }
        }
    }
}

/** A draft whose first message is on its way, on the working shelf until its thread takes its row. */
@Composable
fun StartingRow(listed: ListedDraft, modifier: Modifier = Modifier, jump: String? = null, open: (Selection) -> Unit) {
    val store = LocalStore.current
    val hover = remember { MutableInteractionSource() }
    val hovering by hover.collectIsHoveredAsState()
    HighlightButton(
        onClick = { open(Selection.Draft(listed.id)) },
        modifier = modifier.hoverable(hover),
        radius = Radius.md,
        selected = store.selection == Selection.Draft(listed.id),
        inset = rowMargin,
        hovered = hovering,
        opaque = true,
        contentAlignment = Alignment.CenterStart,
    ) {
        Row(
            Modifier.fillMaxWidth().padding(rowMargin).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ProjectIcon(store.project(listed.draft.projectID), size = iconSize(text = TextSize.Sm))
            Text(
                listed.preview, Modifier.weight(1f).padding(start = 7.dp, end = 6.dp),
                size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1, color = rowText(),
            )
            CompositionLocalProvider(LocalForeground provides Theme.colors.mutedForeground) {
                if (jump != null) return@CompositionLocalProvider KeyCaps(listOf(jump))
                Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                    Spinner(iconSize(text = TextSize.Xs))
                    Text("Sending", size = TextSize.Xs, weight = FontWeight.Medium)
                }
            }
        }
    }
}

/** A thread on a shelf, on one line. A working one looks as an active one does, only smaller; a snoozed or archived one is quiet. */
@Composable
fun SlimThreadRow(
    thread: ThreadInfo,
    project: Project?,
    selected: Boolean,
    modifier: Modifier = Modifier,
    jump: String? = null,
    lift: Lift? = null,
    onLongClick: (() -> Unit)? = null,
    /** On what the row shows, inside its press: it sees a touch before the press does. */
    contentModifier: Modifier = Modifier,
    open: (Selection) -> Unit,
) {
    val store = LocalStore.current
    val working = thread.section == ThreadSection.Working
    val palette = Theme.colors
    val hover = remember { MutableInteractionSource() }
    val hovering by hover.collectIsHoveredAsState()
    HighlightButton(
        onClick = { open(Selection.Thread(thread.id)) },
        modifier = modifier.hoverable(hover),
        radius = Radius.md,
        selected = selected,
        lift = lift,
        inset = rowMargin,
        hovered = hovering,
        opaque = true,
        onLongClick = onLongClick,
        contentAlignment = Alignment.CenterStart,
    ) {
        Row(
            contentModifier.fillMaxWidth().padding(rowMargin).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ProjectIcon(project, size = iconSize(text = TextSize.Sm))
            Text(
                thread.title, Modifier.weight(1f).padding(start = 7.dp, end = 6.dp),
                size = TextSize.Sm, weight = if (working) FontWeight.Medium else FontWeight.Normal, maxLines = 1, color = rowText(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                project?.pullRequest(thread)?.let { ThreadPullRequestLabel(thread, it, colored = working, open = open) }
                val until = thread.snoozedUntil
                when {
                    jump != null -> CompositionLocalProvider(LocalForeground provides palette.mutedForeground) { KeyCaps(listOf(jump)) }
                    working || thread.deleting -> ThreadStatus(thread, store.onRemovedServer(thread))
                    thread.section == ThreadSection.Snoozed && until != null -> StatusLabel(
                        Time.left(until, AgoClock.now), palette.mutedStrongerForeground, Modifier.alpha(if (hovering) 0f else 1f),
                    ) { Icon(Symbol.AlarmClock, statusSymbol) }
                    else -> {
                        val ago = Time.ago(thread.archivedAt ?: thread.updatedAt, AgoClock.now)
                        Text(ago, Modifier.alpha(if (hovering) 0f else 1f), size = TextSize.Xs, color = palette.mutedStrongerForeground)
                    }
                }
            }
        }
        if (hovering && jump == null && !store.onRemovedServer(thread) && !working && !thread.deleting) {
            OnRowSurface(Modifier.align(Alignment.CenterEnd).padding(end = sidebarRowInset + ControlSize.insetMargin)) {
                if (thread.section == ThreadSection.Snoozed) {
                    ActionButton(icon = Symbol.AlarmClockOff, help = "Wake", size = ControlSize.Inset) { store.wake(listOf(thread.id)) }
                } else {
                    ActionButton(icon = Symbol.Undo2, help = "Unarchive", size = ControlSize.Inset) { store.setArchived(listOf(thread.id), false) }
                }
            }
        }
    }
}

/** Covers what lies under it with the colour the row is lit in. */
@Composable
internal fun OnRowSurface(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val surface = LocalSurface.current
    val row = LocalRow.current ?: Surface.Layer.Row
    Box(modifier.background(surface.color(row)).padding(start = 6.dp)) { content() }
}

/** Starts a thread, where the sidebar has no draft and no active thread. Laid out like a slim row. */
@Composable
fun NewThreadRow(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    HighlightButton(onClick = { store.newThread() }, modifier = modifier, radius = Radius.md, inset = rowMargin, faded = true, opaque = true, contentAlignment = Alignment.CenterStart) {
        Row(Modifier.fillMaxWidth().padding(rowMargin).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Symbol.SquarePen, iconSize(text = TextSize.Sm))
            Text("New Thread", Modifier.padding(start = 7.dp), size = TextSize.Sm, maxLines = 1)
        }
    }
}

/** What a thread is up to, or how long ago it last was. A thread of an unlinked server is only ever read-only. */
@Composable
fun ThreadStatus(thread: ThreadInfo, readOnly: Boolean = false) {
    val palette = Theme.colors
    val asking = thread.waitsFor
    val stage = thread.gitStage
    val interruption = thread.interruption
    when {
        thread.deleting -> StatusLabel("Deleting", palette.destructive) { Spinner(statusSymbol) }
        readOnly -> StatusLabel("Read-only", palette.warning, Modifier.semantics { contentDescription = readOnlyHelp }) { Icon(Symbol.Unlink, statusSymbol) }
        thread.outOfReach && thread.unfinished ->
            StatusLabel("Off", palette.mutedStrongerForeground, Modifier.semantics { contentDescription = OFFLINE_DETAIL }) { Icon(Symbol.Power, statusSymbol) }
        asking != null -> {
            val help = thread.children?.waitingText?.takeIf { thread.asking == null }
            val described = if (help == null) Modifier else Modifier.semantics { contentDescription = help }
            StatusLabel(asking.word, palette.warning, described) { Icon(asking.symbol, statusSymbol) }
        }
        thread.moving?.underWay == true -> StatusLabel("Moving", palette.process) { Spinner(statusSymbol) }
        thread.moved?.to == true -> StatusLabel("Moved", palette.process, Modifier.semantics { contentDescription = thread.moved.label }) {
            Icon(Symbol.ArrowRightLeft, statusSymbol)
        }
        thread.waitsOnAgents -> Row(
            Modifier.semantics { contentDescription = thread.children?.runningText.orEmpty() },
            horizontalArrangement = Arrangement.spacedBy(statusGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StatusLabel("${thread.children?.running ?: 0}", palette.pending) { Icon(Symbol.Bot, statusSymbol) }
            StatusLabel(Time.elapsed(thread.monitoringSince, everySecond()), palette.process) { Icon(Symbol.CircleDotDashed, statusSymbol) }
        }
        thread.working -> Row(horizontalArrangement = Arrangement.spacedBy(statusGap), verticalAlignment = Alignment.CenterVertically) {
            val agents = maxOf(thread.agents, thread.children?.running ?: 0)
            if (agents > 0) {
                val working = if (agents == 1) "1 agent is working" else "$agents agents are working"
                StatusLabel("$agents", palette.pending, Modifier.semantics { contentDescription = working }) { Icon(Symbol.Bot, statusSymbol) }
            }
            StatusLabel(Time.elapsed(thread.updatedAt, everySecond()), palette.process) {
                if (thread.pursuesGoal) {
                    Icon(Symbol.Target, statusSymbol, Modifier.semantics { contentDescription = "Working towards a goal" })
                } else {
                    Icon(Symbol.CircleDashed, statusSymbol)
                }
            }
        }
        stage != null -> StatusLabel(stage.label, palette.process) { Spinner(statusSymbol) }
        thread.monitoring -> StatusLabel(Time.elapsed(thread.monitoringSince, everySecond()), palette.foreground) { Icon(Symbol.Eye, statusSymbol) }
        interruption != null -> StatusLabel(interruption.word, palette.warning, Modifier.semantics { contentDescription = interruption.detail() }) {
            Icon(interruption.symbol, statusSymbol)
        }
        thread.woke -> StatusLabel("Woke", palette.warning) { Icon(Symbol.AlarmClock, statusSymbol) }
        thread.unread -> StatusLabel("Finished", palette.success) { Icon(Symbol.Flag, statusSymbol) }
        else -> Text(Time.ago(thread.updatedAt, AgoClock.now), size = TextSize.Xs, color = palette.mutedStrongerForeground)
    }
}

private const val readOnlyHelp = "Its server is unlinked, so this thread can only be read or continued on another server."

private fun capitalized(text: String): String = text.split(" ").joinToString(" ") { word -> word.replaceFirstChar { it.uppercase() } }

/** A status's symbol, beside its words. */
internal val statusSymbol = iconSize(text = TextSize.Xs)

@Composable
internal fun StatusLabel(text: String, color: Color, modifier: Modifier = Modifier, icon: @Composable () -> Unit) {
    CompositionLocalProvider(LocalForeground provides color) {
        Row(modifier, horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
            icon()
            Text(text, style = Theme.uiDigits(TextSize.Xs, FontWeight.Medium), color = color, maxLines = 1)
        }
    }
}

/**
 * What a line of the sidebar's lower part starts with: a symbol, or a server's state, in a column as
 * wide as a slim row's project icon, so that every line's words start where its title does.
 */
@Composable
fun ShelfLineMark(content: @Composable () -> Unit) {
    Box(Modifier.width(symbolSide(IconSize.Md)), contentAlignment = Alignment.Center) { content() }
}

/** A state as a dot in a ring of its colour's tint, the size of a symbol. Both are even, so that the dot sits in the ring's middle. */
@Composable
fun StateRing(tint: Color) {
    Box(Modifier.size(12.dp).border(1.dp, tint.at(Opacity.ColorTintChartStronger), CircleShape), contentAlignment = Alignment.Center) {
        Box(Modifier.size(6.dp).background(tint, CircleShape))
    }
}

/** The line of a part of the sidebar: its name, how many threads it holds, always the quietest, and the chevron that opens and closes it. */
@Composable
fun SectionLine(title: String, count: Int, expanded: Boolean, modifier: Modifier = Modifier) {
    val palette = Theme.colors
    val lit = LocalRow.current != null
    val color = if (lit) palette.foreground else palette.mutedForeground
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, size = TextSize.Xs, weight = FontWeight.Medium, color = color, maxLines = 1)
        Text("$count", style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongestForeground)
        ThemeDivider(Modifier.weight(1f).padding(horizontal = 3.dp))
        SidebarChevron(expanded, lit)
    }
}

/** Opens or closes a sidebar line's list, at the line's end. Open or closed, it ends where the rows end, in a box as wide as when it is open, so that what comes before it stays put. */
@Composable
fun SidebarChevron(expanded: Boolean, lit: Boolean = false) {
    val palette = Theme.colors
    val color = if (lit || LocalRow.current != null) palette.mutedForeground else palette.mutedStrongerForeground
    CompositionLocalProvider(LocalForeground provides color) {
        Box(contentAlignment = Alignment.CenterEnd) {
            Icon(Symbol.ChevronDown, IconSize.Xs, Modifier.alpha(0f), trimmed = true)
            Icon(if (expanded) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Xs, trimmed = true)
        }
    }
}

/** The name of a sidebar line like Done's: muted while it is closed and not lit. */
@Composable
fun ShelfTitle(title: String, expanded: Boolean) {
    Text(title, size = TextSize.Xs, weight = FontWeight.Medium, color = shelfTint(expanded), maxLines = 1)
}

/** The colour of a sidebar line's name, and of a mark that goes with it. */
@Composable
fun shelfTint(expanded: Boolean): Color =
    if (expanded || LocalRow.current != null) Theme.colors.foreground else Theme.colors.mutedForeground

/** The offer to undo archiving, snoozing or deleting threads, or discarding a draft, held while a finger or the pointer is on it. */
@Composable
fun UndoRow(notice: UndoNotice, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    DisposableEffect(Unit) { onDispose { store.holdUndo(false) } }
    Column(modifier.holdsUndo(store)) {
        ThemeDivider()
        HighlightButton(onClick = { store.performUndo() }, radius = 0.dp, contentAlignment = Alignment.CenterStart) {
            Row(
                Modifier.fillMaxWidth().height(doneRowHeight + 8.dp).padding(horizontal = sidebarEdge),
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ShelfLineMark { Icon(Symbol.Undo2, IconSize.Sm, color = shelfTint(expanded = false)) }
                ShelfTitle("Undo", expanded = false)
                Spacer(Modifier.weight(1f))
                Text(notice.text, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
            }
        }
    }
}

/** Every server in one line, which opens into a line for each: the worst of their states, how they are reached and the slowest round trip. */
@Composable
fun AllServersLine(servers: List<Server>, expanded: Boolean, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
        ShelfLineMark { StateRing(servers.worstTint(Theme.colors)) }
        ShelfTitle("Servers", expanded)
        Spacer(Modifier.weight(1f))
        Text(servers.reach(LocalStore.current.roundTrips), style = Theme.uiDigits(TextSize.Xs), color = Theme.colors.mutedStrongerForeground, maxLines = 1)
    }
}

/**
 * The worst state among the servers: one out of reach, then one that needs an update, then one connecting. One that is sometimes off
 * counts only when it refuses this device: being off or on its way back is no outage.
 */
fun List<Server>.worstTint(palette: Palette): Color {
    val counted = filter { !it.sometimesOff || it.state == Server.State.Refused }
    return when {
        counted.any { it.state == Server.State.Disconnected || it.state == Server.State.Refused } -> palette.destructive
        any { it.isIncompatible } -> palette.warning
        counted.any { it.state == Server.State.Connecting } -> palette.pending
        else -> palette.success
    }
}

/** How the connected ones are reached, "Mixed" if not all alike, and their slowest round trip. */
fun List<Server>.reach(roundTrips: Map<String, Int>): String {
    val connected = filter { it.state == Server.State.Connected }
    val paths = connected.mapNotNull { it.path }.toSet()
    val path = if (paths.size > 1) "Mixed" else paths.firstOrNull()?.let(::capitalized)
    val slowest = connected.mapNotNull { roundTrips[it.id] }.maxOrNull()?.let { "$it ms" }
    return listOfNotNull(path, slowest).joinToString(" · ")
}

/** A server and how the client reaches it, or its update. */
@Composable
fun ServerLine(server: Server, modifier: Modifier = Modifier) {
    val palette = Theme.colors
    val detail = when (server.state) {
        Server.State.Connected -> {
            val path = server.path?.let(::capitalized) ?: "Connected"
            LocalStore.current.roundTrips[server.id]?.let { "$path · $it ms" } ?: path
        }
        Server.State.Connecting -> "Connecting"
        Server.State.Disconnected -> "Offline"
        Server.State.Refused -> "Refused"
        Server.State.Off -> server.offLabel
        Server.State.ClientOutdated -> "App outdated"
        Server.State.ServerOutdated -> "Outdated"
    }
    Row(
        modifier.semantics(mergeDescendants = true) { contentDescription = "${server.shortName}, ${server.error ?: detail}" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ShelfLineMark { Icon(server.icon.symbol, IconSize.Sm, color = server.stateTint ?: palette.success) }
        Text(server.shortName, Modifier.weight(1f).padding(start = 7.dp, end = 4.dp), size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
        ServerUpdateStatus(server) {
            Text(detail, Modifier.padding(end = serverButtonOutset), style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1)
        }
    }
}

/** Holds the offer to undo while a finger presses it or the pointer is over it. */
private fun Modifier.holdsUndo(store: AppStore): Modifier = pointerInput(store) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val mouse = event.changes.any { it.type == PointerType.Mouse }
            when (event.type) {
                PointerEventType.Enter, PointerEventType.Press -> store.holdUndo(true)
                PointerEventType.Exit -> store.holdUndo(false)
                PointerEventType.Release -> if (!mouse && event.changes.none { it.pressed }) store.holdUndo(false)
            }
        }
    }
}

/** A row that opens a menu where it is held: `content` is given the modifier that finds where, and what opens it. */
@Composable
fun WithMenu(items: (MenuBuilder.() -> Unit)?, content: @Composable (Modifier, (() -> Unit)?) -> Unit) {
    if (items == null) return content(Modifier, null)
    val menu = rememberMenuState()
    Box {
        content(Modifier.pressPosition(menu)) { menu.openAtPress() }
        MenuPopup(menu, items)
    }
}
