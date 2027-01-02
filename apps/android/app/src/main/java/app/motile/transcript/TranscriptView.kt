package app.motile.transcript

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import app.motile.core.quote
import app.motile.core.reply
import app.motile.core.sideChat
import app.motile.theme.Radius
import kotlinx.coroutines.delay
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.stopScroll
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListLayoutInfo
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuDropdownProvider
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuToolbarProvider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import app.motile.DemoHooks
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.ComposerScope
import app.motile.core.FindFrom
import app.motile.core.TranscriptModel
import app.motile.core.TranscriptPlace
import app.motile.core.RevealLight
import app.motile.core.revealed
import app.motile.core.ViewedMedia
import app.motile.layout.keyboard
import app.motile.panel.DiffScope
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import app.motile.ui.DropdownColumn
import app.motile.ui.Icon
import app.motile.ui.LocalDropdownColumn
import app.motile.ui.dropdownColumn
import app.motile.ui.JumpButton
import app.motile.ui.drawFace
import app.motile.ui.Text
import app.motile.ui.pressesAtOnce
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import app.motile.core.ThreadGoal
import app.motile.core.bot
import app.motile.core.openBotChat
import app.motile.core.highlight
import app.motile.core.removeHighlights
import app.motile.core.selectedChat

/** What a row needs from the transcript around it. */
val LocalTranscript = staticCompositionLocalOf<TranscriptActions> { error("No transcript") }

/** Whether the user's finger, or the fling it gave, still moves the transcript around a row. */
val LocalTranscriptMoves = staticCompositionLocalOf<() -> Boolean> { { false } }

/** What the rows of one transcript do: open and close, copy, and open what they stand for. */
class TranscriptActions(val store: AppStore, val model: TranscriptModel, val ofAgent: Boolean) {
    /** The row the transcript scrolls to for finding, whose long message opens when it hides the current match. */
    var revealing by mutableStateOf<String?>(null)

    /** Where the current match of finding was last drawn, in the window, and its row. */
    var matchAt: Pair<String, Rect>? = null
        private set

    fun currentMatch(rowID: String, window: Rect) {
        matchAt = rowID to window
    }

    /** The pieces of the text of each row on screen, for where finding starts. */
    val texts = HashMap<String, RowTexts>()

    /** Called as a row opens or closes, which mustn't drag the view to the end; `keeping` the row that stays where it is when its rows come from the core. */
    var holding: (keeping: String?) -> Unit = {}

    /** Whether the view rests on the end and follows it. */
    var atEnd: () -> Boolean = { false }

    fun isExpanded(id: String): Boolean = id in model.expanded

    fun toggleExpansion(id: String) {
        holding(null)
        if (model.expanded.remove(id) == null) model.expanded[id] = Unit
    }

    /** Opens or closes a group or a fold, whose rows the core adds and removes; the row `keeping` stays where it is. */
    fun toggleRow(id: String, keeping: String = id) {
        val threadID = model.threadID ?: return
        // At the end, what a running turn has done opens into sight and goes on there.
        val followsOn = atEnd() && model.rows.any { it.id == id && it.isLiveFold }
        if (!followsOn) holding(keeping)
        store.core.send("toggle_row", mapOf("thread_id" to threadID, "row_id" to id))
    }

    /** Opens an image or a video of a row in the viewer, among all of the thread's. */
    fun viewMedia(media: List<ViewedMedia>, index: Int) {
        val threadID = model.threadID ?: return store.view(media, index)
        store.view(media, index, threadID)
    }

    /** Fetches the turns of a gap row that shows. */
    fun loadGap(id: String) {
        val threadID = model.threadID ?: return
        if (ofAgent) return
        store.core.send("load_gap", mapOf("thread_id" to threadID, "row_id" to id))
    }

    /** Completes an open tool row: fetches the rest of one that came cut, follows what one that runs prints, and asks for the colours it has none of yet. */
    fun complete(row: RowModel, tool: ToolContent) {
        val threadID = model.threadID ?: return
        if (tool.cut || tool.status == ToolContent.Status.Running) {
            store.core.send("load_tool_call", mapOf("thread_id" to threadID, "item_id" to row.itemID))
        }
        if (tool.parts.any { it.uncoloured }) store.core.send("highlight", mapOf("thread_id" to threadID, "row_ids" to listOf(row.id)))
    }

    /** Stops following what a running call prints. */
    fun leaveToolCall(itemID: String) {
        val threadID = model.threadID ?: return
        store.core.send("leave_tool_call", mapOf("thread_id" to threadID, "item_id" to itemID))
    }

    /** Opens or closes a folder among a turn's changed files. */
    fun toggleFolder(id: String, rowID: String) = toggleRow(id, keeping = rowID)

    /** The transcript is the open thread's, not an agent's or a side chat's. */
    val ofThread: Boolean get() = model === store.transcript

    /** A bot's or a group's chat, whose messages sit as close as a messenger's. */
    val chat: Boolean get() = ofThread && store.selectedChat

    /** The room left of a group chat's rows, where its members' faces stand beside their bubbles. */
    val facesColumn: Dp @Composable get() = if (ofThread && store.selectedGroup != null) ChatBubbleView.facesColumn else 0.dp

    /** Shows what the turn that ended with the item changed, with the file at `path` in view. */
    fun openDiff(itemID: String, path: String?) {
        if (!ofThread) return
        if (path == null) store.rightPanel.showDiff(DiffScope.Turn(itemID)) else store.rightPanel.showChange(itemID, path)
    }

    /** Signs the agent's account `accountID` in again. */
    fun signIn(accountID: String) {
        val threadID = model.threadID ?: return
        store.signInAgain(accountID, threadID)
    }

    /** Opens the thread's server's screen. */
    fun openScreen() {
        val threadID = model.threadID ?: return
        store.openScreen(threadID)
    }

    /** Shows what the agent did that the item's tool call started. A side chat's agent shows in its place, with the side chat opened as a thread first. */
    fun openAgent(itemID: String) {
        if (model === store.sideChats.transcript) model.threadID?.let(store::openSideChatAsThread)
        store.rightPanel.showAgent(itemID)
    }

    /** Opens the thread an agent the thread's agent started works in. */
    fun openThread(id: String) = store.openStartedThread(id)

    /** Opens the chat of the bot that answered an agent, on the agent's server, or else the thread's, or else the bot's own. */
    fun openBot(botID: String, serverID: String?) {
        val server = serverID ?: store.anyThread(model.threadID ?: "")?.serverID ?: store.bot(botID)?.serverID ?: return
        store.openBotChat(botID, server)
    }

    /** Opens a thread on another server: where the thread moved, or where it came from. */
    fun openThread(serverID: String, threadID: String) = store.openThreadOn(serverID, threadID)

    /** Gives the agent the queued message now, in the turn that runs. */
    fun sendNow(itemID: String) {
        val threadID = model.threadID ?: return
        store.sendNow(itemID, threadID)
    }

    /** Takes the queued message back into the composer it was written in. */
    fun takeBack(itemID: String) = store.takeBack(itemID, model)

    /** The composer whose draft the replies are quoted and answered in: the open thread's or the side chat's, none in an agent's. */
    private val composer: ComposerScope?
        get() = when {
            ofThread -> ComposerScope.Main
            model === store.sideChats.transcript -> model.threadID?.let(ComposerScope::SideChat)
            else -> null
        }

    val quotes: Boolean get() = composer != null

    /** Quotes `words` of the reply the row shows in the draft beside it. */
    fun quote(words: String, rowID: String) {
        store.quote(words, rowID, composer ?: return)
    }

    /** Highlights `words` of the message or the reply the row shows, which start about at `start` in its text. */
    fun highlight(words: String, start: Int, rowID: String) {
        if (ofThread) store.highlight(words, start, rowID)
    }

    fun removeHighlights(ids: List<String>, rowID: String) {
        if (ofThread) store.removeHighlights(ids, rowID)
    }

    /** Whether a selection of the open thread's replies can start a side chat. */
    val startsSideChats: Boolean get() = ofThread && store.selectedThread?.let(store::canHaveSideChats) == true

    /** Opens a new side chat of the open thread that quotes `words` of the message or the reply the row shows. */
    fun sideChat(words: String, rowID: String) {
        if (ofThread) store.sideChat(quoting = words, rowID = rowID)
    }

    /** Whether a turn's reply offers to fork the thread after it. */
    val forks: Boolean get() = !ofAgent && store.forks.offered(model.threadID)

    fun fork(itemID: String) {
        store.forks.fork(model.threadID?.let(store::anyThread) ?: return, itemID)
    }

    fun openLinkedThread(url: String) = store.openLinkedThread(url)

    /** Answers the message the row shows, or the reply of the turn it ends, in the draft beside it. */
    fun reply(rowID: String) {
        store.reply(rowID, composer ?: return)
    }

    /** Copies the reply that ends at the row: every stretch of prose and code back to the user's message. */
    fun copyReply(rowID: String) {
        val rows = model.rows
        val end = rows.indexOfFirst { it.id == rowID }
        if (end < 0) return
        val parts = mutableListOf<String>()
        var index = end - 1
        while (index >= 0 && !rows[index].isUser) {
            rows[index].plainText?.let(parts::add)
            index -= 1
        }
        Platform.copy(parts.reversed().joinToString("\n\n"))
    }
}

/** Where the transcript is, as the user and the rows move it. */
private class Follower {
    /** Whether the view follows the end of the transcript as it grows. It then rests on the end whenever the user isn't scrolling. */
    var pinned by mutableStateOf(true)
    /** Whether the user's finger, or the fling it gave, moves the viewport. */
    var userScrolling = false
    /** The rows' version a row that opened waits for before the view follows again, and whether it followed before. */
    var hold: Int? = null
    var wasPinned = false
    /** The row that opened or closed and how far below the viewport's start it stood, which it keeps once the core's rows come. */
    var kept: Pair<String, Int>? = null
    /** The row a reveal placed and how far below the viewport's start it stood, which it keeps as rows come in above it until the user moves the rows, and the entries it was kept for last. */
    var revealed: Pair<String, Int>? = null
    var revealedIn: List<Any>? = null
    /** The view has come to rest on the end once since the rows were replaced, and is shown. */
    var settled by mutableStateOf(false)
    var loadingEarlier = false
    /** Whether the way to the top waits for the thread's first turns before it goes there. */
    var loadingStart by mutableStateOf(false)
    /** The view goes to the first row with the next composition, which has the rows that came before this was set. */
    var goesToStart by mutableStateOf(false)
    var trimming = false
    val highlighted = mutableSetOf<String>()
}

/**
 * The part of a reply's outline beside one of its rows, off what the reply shows on every side: the top of it on its `first`
 * row and the bottom on its `last`, past the `room` those keep from the rows around them, `shown` as it fades.
 */
@Composable
private fun BoxScope.ReplyOutline(first: Boolean, last: Boolean, room: Pair<Dp, Dp>, shown: () -> Float) {
    val color = LocalPalette.current.findCurrent
    Box(
        Modifier.matchParentSize().drawBehind {
            val reach = ReplyOutline.reach.toPx()
            val sideReach = ReplyOutline.sideReach.toPx()
            val stroke = ReplyOutline.stroke.toPx()
            val half = stroke / 2
            val corner = Radius.lg.toPx()
            val open = corner + stroke
            val from = if (first) room.first.toPx() - reach else 0f
            val to = if (last) size.height - room.second.toPx() + reach else size.height
            val top = if (first) from + half else -open
            val bottom = if (last) to - half else size.height + open
            clipRect(-sideReach - stroke, from, size.width + sideReach + stroke, to) {
                drawRoundRect(
                    color, Offset(-sideReach + half, top), Size(size.width + sideReach * 2 - stroke, bottom - top), CornerRadius(corner - half),
                    alpha = shown(), style = Stroke(stroke),
                )
            }
        },
    )
}

internal object ReplyOutline {
    /** How far the outline of a reply without a bubble is from what it shows, above and below it, then at its sides, within a phone's screen. */
    val reach = 8.dp
    val sideReach = 12.dp
    val stroke = 1.dp
}

/** How much the outline of the row's message shows on its bubble's edge, once a reply's chip brought it into sight, or null. */
val LocalBubbleLight = compositionLocalOf<(() -> Float)?> { null }

/** Outlines a bubble with corners of `radius`, over what it draws, while a reply's chip has it lit. */
@Composable
internal fun Modifier.bubbleLight(radius: Dp): Modifier {
    val shown = LocalBubbleLight.current ?: return this
    val color = LocalPalette.current.findCurrent
    return drawWithContent {
        drawContent()
        val stroke = ReplyOutline.stroke.toPx()
        val half = stroke / 2
        drawRoundRect(
            color, Offset(half, half), Size(size.width - stroke, size.height - stroke), CornerRadius(radius.toPx() - half),
            alpha = shown(), style = Stroke(stroke),
        )
    }
}

/**
 * The line that says the agent works, among the rows. Under a group chat member's line it's that member's, so it
 * comes with the line, fading in with it when another member takes over, rather than jumping under it at full strength.
 */
private data class Working(val member: String?)

/** The way back to the thread whose agent started this one, above the first row or, with `end`, under the last. */
private data class StartedBy(val end: Boolean)

/** The thread a side chat asks about, named above the first row. */
private data class ContextFrom(val title: String)

/** What the thread's agent works towards, under the last row and the working line. */
private data object GoalEntry

private class Kept(var parent: String?, var bottom: Dp, var goal: ThreadGoal?)

object TranscriptView {
    /** The room between the last row and the composer, which the bottom padding the transcript is given starts with. */
    val composerGap = 80.dp
    /** How close under the top bar the composer and what lies on it may come, which is less than [composerGap] so that a tall strip has room before it scrolls. */
    val overlayGap = 16.dp
    /** The room above the first row, which the rows fade out in. */
    val topFade = 20.dp
    /** How far the jump buttons are from the composer and from the top bar. */
    val jumpButtonGap = 10.dp
    /** A page has no composer, so its jump buttons sit closer to the bars. */
    val pageJumpButtonGap = 4.dp
    val jumpButtonSide = 38.dp
    /** How close to the end the viewport has to be to go to the end when the keyboard opens. */
    val nearEnd = 80.dp
    /** How many pages above the end the viewport has to be for the thread to open there again. */
    const val keepsPlaceAfterPages = 0.5f

    /** How far up from the bottom the rows fade out behind the composer, from the middle of it, over the `bottom` padding that leaves room for it. */
    fun bottomFade(bottom: Dp): Dp = max(0f, ((bottom - composerGap) / 2).value).dp

    /** Where the jump button stands above the bottom, over the composer's gap. */
    fun jumpButtonBottom(bottom: Dp, gap: Dp = jumpButtonGap): Dp = max(gap.value, (bottom - composerGap + gap).value).dp
}

/**
 * The rows of a thread, or of an agent it started, of which only those on screen are composed. It
 * stays at the end while rows come in and the user hasn't scrolled up, asks for earlier turns near
 * its top and lets go of them far above the end, and never moves what is on screen while rows
 * splice in. `contentPadding` leaves room for what floats over its ends: the top bar and the
 * composer, under which the rows fade out.
 */
@Composable
fun TranscriptView(
    model: TranscriptModel,
    modifier: Modifier = Modifier,
    contentPadding: PaddingValues = PaddingValues(),
    /** What the find bar covers of the top, which revealing a match scrolls it clear of. */
    findCover: Dp = 0.dp,
    /** Whether something lies over the top of the rows, like the find bar or a toast, which the way to the top gives way to. */
    topTaken: Boolean = false,
    /** The title of the thread a side chat asks about, which a line above the first row names. */
    contextFrom: String? = null,
    /** It shows in the panel, closer to the sides and the top, as the panel's composer is. */
    inPanel: Boolean = false,
    /** It opens at its first row, as a bot's page does, instead of following the end. */
    startsAtTop: Boolean = false,
) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val ofAgent = model === store.agentTranscript
    val ofThread = model === store.transcript
    val resets = model.resets
    val rows = model.rows
    val pending = model.pending
    val shown = remember(model.version, pending) { rows + pending }
    // The way back to a parent and the room under the rows stay the kept rows' until the next thread's replace them.
    val parentNow = if (ofThread) store.parentThread?.id else null
    // The goal of a thread whose server is out of reach can't be cleared.
    val goalNow = if (ofAgent) null else model.threadID?.let(store::anyThread)?.takeIf { !it.outOfReach }?.goal
    val kept = remember(model) { Kept(parentNow, contentPadding.calculateBottomPadding(), goalNow) }
    if (!model.keepsRows) {
        kept.parent = parentNow
        kept.bottom = contentPadding.calculateBottomPadding()
        kept.goal = goalNow
    }
    val parent = kept.parent
    val goal = kept.goal
    var goalOpen by remember(model, resets, goal?.detail) { mutableStateOf(false) }
    val entries: List<Any> = remember(shown, model.showsWorking, parent != null, model.earlier, contextFrom, goal != null) {
        buildList {
            if (parent != null && !model.earlier) add(StartedBy(end = false))
            if (contextFrom != null && !model.earlier) add(ContextFrom(contextFrom))
            addAll(if (!model.showsWorking) shown else shown.toMutableList<Any>().apply {
                val at = workingIndex(shown, pending)
                val above = shown.getOrNull(at - 1)?.takeIf { it.kind is RowModel.Kind.Member }
                add(at, Working(above?.id))
            })
            if (goal != null) add(GoalEntry)
            if (parent != null) add(StartedBy(end = true))
        }
    }
    val placed = remember(model, resets) { model.place?.let { entries.shownAt(it, density) } }
    val follower = remember(model, resets) { Follower().apply { pinned = placed == null && !startsAtTop } }
    val outlined = model.litReply
    val outline = remember(outlined?.serial) { Animatable(1f) }
    LaunchedEffect(outlined?.serial) {
        if (outlined == null) return@LaunchedEffect
        delay(RevealLight.HOLDS.toLong())
        outline.animateTo(0f, tween(RevealLight.FADES))
    }
    val state = remember(model, resets) {
        placed?.let { (index, offset) -> LazyListState(index, offset) }
            ?: LazyListState(firstVisibleItemIndex = if (startsAtTop) 0 else max(0, entries.size - 1))
    }
    val place by rememberUpdatedState {
        val pinned = if (follower.hold != null) follower.wasPinned else follower.pinned
        if (pinned) null else entries.placeAt(state, density)
    }
    val heights = remember(model) { RowHeights() }
    val hidden = remember(follower, state, entries) {
        derivedStateOf {
            if (model.rows.isEmpty()) return@derivedStateOf null
            val info = state.layoutInfo
            val first = info.visibleItemsInfo.firstOrNull() ?: return@derivedStateOf null
            val last = info.visibleItemsInfo.last()
            heights.note(info)
            val keys = { index: Int -> entryKey(entries[index]) }
            val viewport = info.viewportSize.height.toFloat()
            // The layout is the last one's, of more entries than there are once earlier rows were trimmed.
            val above = heights.between(keys, 0, min(first.index, entries.size)) - first.offset
            val below = last.offset + last.size - info.viewportEndOffset + heights.between(keys, last.index + 1, entries.size)
            Hidden(above, below, viewport)
        }
    }
    // The way back at the end only shows while the one at the top is out of sight; its room stays, so that nothing moves when it does.
    val topInSight by remember(state, entries) { derivedStateOf { entries.firstOrNull() is StartedBy && state.firstVisibleItemIndex == 0 } }
    val actions = remember(model, resets) { TranscriptActions(store, model, ofAgent) }
    val scope = rememberCoroutineScope()
    val animates = model.activity.running && model.live && !Platform.reducesMotion
    val top = contentPadding.calculateTopPadding()
    val bottom = kept.bottom
    // A page is what shows of the rows without the keyboard, which moves the end as far down as it covers.
    val keyboard = WindowInsets.keyboard
    val navigation = WindowInsets.navigationBars
    val isFarFromEnd by rememberUpdatedState {
        val (_, below, viewport) = hidden.value ?: return@rememberUpdatedState false
        val covered = max(0, keyboard.getBottom(density) - navigation.getBottom(density))
        val page = viewport - with(density) { (top + bottom).toPx() } + covered
        below + state.layoutInfo.afterContentPadding - covered >= page * TranscriptView.keepsPlaceAfterPages
    }
    val listTop = remember(state) { floatArrayOf(0f) }
    // The find bar's room above the first row, so that it scrolls clear of the bar. The rows in view stay where they are, unless they start at the top, where they make room for it.
    val coverPx = with(density) { findCover.roundToPx() }
    val lastCover = remember(state) { intArrayOf(coverPx) }
    SideEffect {
        val moved = coverPx - lastCover[0]
        if (moved == 0) return@SideEffect
        lastCover[0] = coverPx
        if (state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset == 0) return@SideEffect
        state.requestScrollToItem(state.firstVisibleItemIndex, state.firstVisibleItemScrollOffset + moved)
    }
    val findFrom by rememberUpdatedState { cover: Dp ->
        entries.findFrom(state, actions, listTop[0], with(density) { (top + cover).toPx() })
    }
    DisposableEffect(model) {
        val view = { place() }
        val finds = { cover: Dp -> findFrom(cover) }
        val far = { isFarFromEnd() }
        model.placeOfView = view
        model.viewIsFarFromEnd = far
        model.findFromOfView = finds
        onDispose {
            if (!model.keepsRows) {
                model.place = view()
                model.wasFarFromEnd = far()
            }
            if (model.placeOfView === view) model.placeOfView = null
            if (model.viewIsFarFromEnd === far) model.viewIsFarFromEnd = null
            if (model.findFromOfView === finds) model.findFromOfView = null
            model.expanded.clear()
        }
    }

    actions.atEnd = { follower.pinned }
    actions.holding = { keeping ->
        follower.revealed = null
        follower.wasPinned = follower.pinned
        follower.pinned = false
        follower.hold = if (keeping != null) model.version + 1 else model.version
        follower.kept = keeping?.let { id -> state.layoutInfo.visibleItemsInfo.firstOrNull { it.key == id }?.let { id to it.offset } }
    }
    // The rows around the one that opened can change with it, as a reply above a fold does; it stays where it was all the same.
    SideEffect {
        val (id, offset) = follower.kept ?: return@SideEffect
        if (model.version < (follower.hold ?: return@SideEffect)) return@SideEffect
        follower.kept = null
        val index = entries.indexOfFirst { (it as? RowModel)?.id == id }
        if (index >= 0) state.requestScrollToItem(index, -offset)
    }
    // So does a revealed row as rows come in above it, as the turns of a gap there do.
    SideEffect {
        val (id, offset) = follower.revealed ?: return@SideEffect
        if (follower.pinned) {
            follower.revealed = null
            return@SideEffect
        }
        if (entries === follower.revealedIn) return@SideEffect
        follower.revealedIn = entries
        val index = entries.indexOfFirst { (it as? RowModel)?.id == id }
        if (index >= 0) state.requestScrollToItem(index, -offset)
    }

    // Asked for in the composition that has the first turns: the list would keep the row it was at in place as they come.
    val goesToStart = follower.goesToStart
    SideEffect {
        if (!goesToStart) return@SideEffect
        follower.goesToStart = false
        state.requestScrollToItem(0)
    }

    fun loadEarlierIfNear() {
        val threadID = model.threadID ?: return
        if (ofAgent || !model.earlier || follower.loadingEarlier || follower.loadingStart || model.rows.isEmpty()) return
        val (above, viewport) = state.distanceAbove() ?: return
        if (above >= viewport * 3) return
        follower.loadingEarlier = true
        store.core.send("load_earlier", mapOf("thread_id" to threadID)) {
            follower.loadingEarlier = false
            loadEarlierIfNear()
        }
    }

    fun trimEarlierIfFar() {
        val threadID = model.threadID ?: return
        if (ofAgent || !follower.pinned || follower.userScrolling || follower.trimming || model.revealing != null) return
        val (above, viewport) = state.distanceAbove() ?: return
        if (above <= viewport * 12) return
        val info = state.layoutInfo
        val average = info.visibleItemsInfo.sumOf { it.size }.toFloat() / max(1, info.visibleItemsInfo.size)
        val keptFrom = state.firstVisibleItemIndex - floor(viewport * 6 / max(1f, average)).toInt()
        val keep = model.rows.size - keptFrom.coerceIn(0, model.rows.size)
        if (keep <= 0 || keep >= model.rows.size) return
        follower.trimming = true
        store.core.send("trim_earlier", mapOf("thread_id" to threadID, "keep_rows" to keep)) { follower.trimming = false }
    }

    /** Lets go of whatever else would move the viewport. */
    fun leaveForStart() {
        follower.pinned = false
        follower.userScrolling = false
        follower.hold = null
        follower.revealed = null
        actions.revealing = null
        model.dropReveal()
    }

    /**
     * Goes to the thread's first row, with the thread's first turns fetched first. The core is asked even
     * when they are loaded: it lets go of a reveal that still waits for the server.
     */
    fun scrollToStart() {
        if (follower.loadingStart) return
        // A fling that goes on while the turns load would take the view elsewhere.
        scope.launch { state.stopScroll() }
        leaveForStart()
        val threadID = model.threadID
        // A bot's page has its chat's thread.
        if (ofAgent || startsAtTop || threadID == null) {
            follower.goesToStart = true
            return
        }
        follower.loadingStart = true
        store.core.send("load_start", mapOf("thread_id" to threadID)) {
            follower.loadingStart = false
            if (model.threadID != threadID) return@send
            leaveForStart()
            follower.goesToStart = true
        }
    }

    /** Goes a little over a fifth of the way in every sixtieth of a second, and never slower than two points in that time. */
    suspend fun glide() {
        var last = 0L
        val least = with(density) { 2.dp.toPx() }
        while (true) {
            if (!follower.pinned || follower.userScrolling) return
            val remaining = state.remaining() ?: return state.scrollToEnd()
            if (remaining <= 0.5f) return
            val sixtieths = withFrameNanos { now ->
                val passed = if (last == 0L) 1f else max(0.25f, (now - last) / 1e9f * 60f)
                last = now
                passed
            }
            if (!follower.pinned || follower.userScrolling) return
            val step = max(least * sixtieths, remaining * (1 - 0.78f.pow(sixtieths)))
            state.scrollBy(min(remaining.toFloat(), step))
        }
    }

    /** Brings a view that follows the end to rest on it, unless the user has it or a row that opened holds it. */
    suspend fun follow() {
        try {
            follower.hold?.let { hold ->
                if (model.version < hold) return
                withFrameNanos {}
                val remaining = state.remaining()
                follower.pinned = follower.wasPinned && remaining != null && remaining <= 1
                follower.hold = null
                return
            }
            if (!follower.pinned || follower.userScrolling) return
            val remaining = state.remaining() ?: return state.scrollToEnd()
            if (remaining <= 0) return
            val viewport = state.layoutInfo.viewportSize.height
            // Read now: the effect that follows the end keeps the first composition's values.
            val gliding = model.activity.running && model.live && !Platform.reducesMotion
            if (follower.settled && gliding && remaining < viewport) glide() else state.scrollBy(remaining.toFloat())
            trimEarlierIfFar()
        } finally {
            follower.settled = true
        }
    }

    LaunchedEffect(state) {
        snapshotFlow { Triple(state.remaining(), state.layoutInfo.totalItemsCount, model.version) }.collectLatest { follow() }
    }
    val shownEntries by rememberUpdatedState(entries)
    fun holdRevealed(id: String) {
        follower.revealed = state.layoutInfo.visibleItemsInfo.firstOrNull { it.key == id }?.let { id to it.offset }
        follower.revealedIn = shownEntries
    }
    val revealing = model.revealing
    val revealIndex = revealing?.let { request -> entries.indexOfFirst { (it as? RowModel)?.id == request.rowID } } ?: -1
    LaunchedEffect(revealing?.serial, revealIndex >= 0) {
        val request = revealing ?: return@LaunchedEffect
        // The turns loaded for the row come after; they aren't trimmed away as the end is followed.
        follower.pinned = false
        follower.hold = null
        follower.revealed = null
        if (revealIndex < 0) return@LaunchedEffect
        actions.revealing = request.rowID
        reveal(state, { shownEntries }, request, actions, listTop[0], with(density) { ReplyOutline.reach.toPx() }) { holdRevealed(request.rowID) }
        // The way to the top was taken meanwhile.
        if (model.revealing?.serial != request.serial) return@LaunchedEffect
        holdRevealed(request.rowID)
        actions.revealing = null
        val waits = model.light(request)
        model.revealed(request.serial)
        if (ofThread && !waits) store.revealed(request.rowID)
    }
    LaunchedEffect(state) {
        snapshotFlow { Triple(state.firstVisibleItemIndex, model.earlier, model.version) }.collect { loadEarlierIfNear() }
    }
    LaunchedEffect(state) {
        snapshotFlow { state.layoutInfo.visibleItemsInfo.map { it.key } to model.version }.collect { (keys, _) ->
            val threadID = model.threadID ?: return@collect
            val visible = keys.toSet()
            val wanted = (model.rows + model.pending)
                .filter { it.id in visible && it.needsHighlight && it.id !in follower.highlighted }
                .map { it.id }
            if (wanted.isEmpty()) return@collect
            follower.highlighted += wanted
            store.core.send("highlight", mapOf("thread_id" to threadID, "row_ids" to wanted))
        }
    }
    // The core reads ahead the files that the replies on screen name.
    if (model !== store.agentTranscript) {
        LaunchedEffect(state) {
            snapshotFlow { state.layoutInfo.visibleItemsInfo.mapNotNull { it.key as? String }.toSet() to model.threadID }
                .distinctUntilChanged()
                .collect { (rowIDs, threadID) ->
                    threadID ?: return@collect
                    store.core.send("in_view", mapOf("thread_id" to threadID, "row_ids" to rowIDs.toList()))
                }
        }
    }
    // More room under the rows, as for the keyboard, is followed from near the end too.
    val bottomPx = with(density) { bottom.toPx() }
    val lastBottom = remember(state) { floatArrayOf(bottomPx) }
    LaunchedEffect(bottomPx) {
        val grown = bottomPx - lastBottom[0]
        lastBottom[0] = bottomPx
        if (grown <= 0 || follower.userScrolling) return@LaunchedEffect
        val remaining = state.remaining() ?: return@LaunchedEffect
        if (remaining - grown < with(density) { TranscriptView.nearEnd.toPx() }) follower.pinned = true
    }
    DisposableEffect(state, ofThread) {
        val hook = {
            scope.launch {
                follower.pinned = false
                follower.revealed = null
                state.scrollToItem(0)
            }
            Unit
        }
        if (ofThread) DemoHooks.scrollTranscriptToTop = hook
        onDispose { if (DemoHooks.scrollTranscriptToTop === hook) DemoHooks.scrollTranscriptToTop = null }
    }

    // Where the viewport rests a moment after it moved is kept for the next launch, null while it follows the end.
    LaunchedEffect(follower, state, ofThread) {
        if (!ofThread) return@LaunchedEffect
        snapshotFlow { Triple(follower.pinned, state.firstVisibleItemIndex, state.firstVisibleItemScrollOffset) to state.isScrollInProgress }
            .collectLatest { (_, scrolling) ->
                if (scrolling) return@collectLatest
                delay(500)
                model.settled { threadID, at -> store.keepPlace(at, threadID) }
            }
    }

    val moves = remember(follower, state) { { follower.userScrolling && state.isScrollInProgress } }

    val userScroll = remember(follower, state) {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (source != NestedScrollSource.UserInput) return Offset.Zero
                follower.userScrolling = true
                follower.hold = null
                follower.revealed = null
                // Scrolling up, by however little, stops following the end.
                if (available.y > 0.5f) follower.pinned = false
                return Offset.Zero
            }

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (!state.canScrollForward && consumed.y <= 0f) follower.pinned = true
                return Offset.Zero
            }

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (available.y > 0f) follower.pinned = false
                return Velocity.Zero
            }

            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                follower.userScrolling = false
                if (!state.canScrollForward) follower.pinned = true
                follow()
                return Velocity.Zero
            }
        }
    }

    BoxWithConstraints(
        modifier.pointerInput(Unit) {
            // A tap on the transcript puts the keyboard away, whatever else the tap does. A press
            // that lasts is not a tap: it selects text, which losing the focus would let go of.
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                    waitForUpOrCancellation(PointerEventPass.Initial)
                }
                if (up != null) Platform.endEditing()
            }
        },
    ) {
        val padding = if (inPanel) Theme.panelComposerPadding + Theme.composerReach else Theme.contentPadding
        val column = Theme.contentWidth
        val side = max(padding.value, ((maxWidth - column) / 2).value).dp
        val start = side + contentPadding.calculateStartPadding(direction)
        val faces = actions.facesColumn
        val faceSpots = remember { FaceSpots() }
        val topFade = if (inPanel) Theme.panelComposerPadding else TranscriptView.topFade
        val bottomFade = TranscriptView.bottomFade(bottom)
        val dropdowns = remember { DropdownColumn() }
        Box(Modifier.fillMaxSize().padding(start = start, end = side + contentPadding.calculateEndPadding(direction)).dropdownColumn(dropdowns))
        val textMenus = remember { SystemTextMenus() }
        MakesTextMenus(textMenus)
        CompositionLocalProvider(
            LocalTranscript provides actions, LocalTranscriptMoves provides moves, LocalDropdownColumn provides dropdowns,
            LocalTextContextMenuToolbarProvider provides textMenus.toolbar, LocalTextContextMenuDropdownProvider provides textMenus.dropdown,
        ) {
            LazyColumn(
                Modifier
                    .fillMaxSize()
                    .alpha(if (follower.settled || entries.isEmpty()) 1f else 0f)
                    .fades(top, topFade, bottomFade)
                    .memberFaces(state, entries, palette, start, ChatBubbleView.faceCircle, direction, shown = faces > 0.dp, faceSpots, store)
                    .onGloballyPositioned { listTop[0] = it.positionInWindow().y }
                    .nestedScroll(userScroll),
                state = state,
                contentPadding = PaddingValues(
                    start = start,
                    end = side + contentPadding.calculateEndPadding(direction),
                    top = top + topFade + findCover,
                    // The speaker's gap the last row keeps under its words is part of this room.
                    bottom = if ((entries.lastOrNull() as? RowModel)?.gapBelow == true) (bottom - ChatBubble.speakerGap.dp).coerceAtLeast(0.dp) else bottom,
                ),
            ) {
                items(
                    count = entries.size,
                    key = { index -> entryKey(entries[index]) },
                    contentType = { index ->
                        when (val entry = entries[index]) {
                            is RowModel -> entry.contentType
                            is StartedBy -> "started-by"
                            is ContextFrom -> "context-from"
                            is GoalEntry -> "goal"
                            else -> "working"
                        }
                    },
                ) { index ->
                    val entry = entries[index]
                    val row = entry as? RowModel
                    val opening = follower.hold?.let { model.version <= it } == true
                    val fades = animates && !opening && row?.isSentMessage != true && row?.itemID != RowModel.pendingID && row?.id !in model.showsAtOnce
                    val placed = Modifier.fillMaxWidth().animateItem(fadeInSpec = if (fades) tween(350) else null, placementSpec = null, fadeOutSpec = null)
                    // The rows leave the faces column, but the lines across and what is centred span it, to stay in the middle.
                    val spans = row?.spansFaces ?: (entry is StartedBy || entry is ContextFrom)
                    Box(placed) {
                        Box(Modifier.fillMaxWidth().padding(start = if (spans) 0.dp else faces)) {
                            when {
                                row != null -> {
                                    val texts = remember(row.id) { RowTexts() }
                                    DisposableEffect(texts) {
                                        actions.texts[row.id] = texts
                                        onDispose { actions.texts.remove(row.id, texts) }
                                    }
                                    val lit = outlined?.rowIDs?.indexOf(row.id)?.takeIf { it >= 0 }
                                    if (lit != null && !row.isBubble) {
                                        ReplyOutline(lit == 0, lit == outlined.rowIDs.lastIndex, row.room(actions.chat)) { outline.value }
                                    }
                                    val bubbleLight: (() -> Float)? = if (lit != null && row.isBubble) ({ outline.value }) else null
                                    val member = row.kind as? RowModel.Kind.Member
                                    val next = entries.getOrNull(index + 1)
                                    val beside: (@Composable (Modifier) -> Unit)? = when {
                                        member == null -> null
                                        member.working && next is Working -> { words -> WorkingWords(model.activity, words) }
                                        row.atName && next is RowModel -> { words -> FoldBesideName(next, words) }
                                        else -> null
                                    }
                                    CompositionLocalProvider(LocalRowTexts provides texts, LocalBubbleLight provides bubbleLight) {
                                        if (member != null && beside != null) MemberRow(member.member, row.underLine, member.working, foldOpen = ((next as? RowModel)?.kind as? RowModel.Kind.Fold)?.content?.open == true, beside = beside) else TranscriptRow(row)
                                    }
                                }
                                entry is StartedBy && entry.end && topInSight -> Box(Modifier.height(ControlSize.Large.height))
                                entry is StartedBy && parent != null -> StartedByLine { store.openStartedThread(parent) }
                                entry is ContextFrom -> ContextFromLine(entry.title)
                                entry is GoalEntry -> if (goal != null) {
                                    // It stands in the room the working line or a turn's end keeps under it, and in a
                                    // chat a speaker's gap below a bubble.
                                    val above = entries.getOrNull(index - 1)
                                    val tucked = above is Working || (above as? RowModel)?.kind is RowModel.Kind.TurnEnd
                                    val apart = actions.chat && (above as? RowModel)?.keepsRoomBelow == false
                                    GoalLine(
                                        goal, goalOpen, inset = if (actions.chat) ChatBubbleView.padding else 0.dp,
                                        if (tucked) Modifier.raised(MessageMeta.roomBelow) else Modifier.padding(top = if (apart) ChatBubble.speakerGap.dp else 0.dp),
                                        onToggle = { goalOpen = !goalOpen },
                                        onClear = { model.threadID?.let(store::anyThread)?.let(store::clearGoal) },
                                    )
                                }
                                // In a group chat it waits for the line of the member who answers, to stand beside its name.
                                actions.chat && faces > 0.dp && (entries.getOrNull(index - 1) as? RowModel)?.kind is RowModel.Kind.User -> {}
                                // Beside the name of the member at work, its line draws it.
                                actions.chat && ((entries.getOrNull(index - 1) as? RowModel)?.kind as? RowModel.Kind.Member)?.working == true -> {
                                    (entries.getOrNull(index + 1) as? RowModel)?.takeIf { it.isQueued }?.let { WorkingBesideNameRoom(QueuedRow.above(it, chat = true)) }
                                }
                                // In a chat it starts where a bubble's text does, as a finished turn's fold.
                                actions.chat -> {
                                    val above = entries.getOrNull(index - 1) as? RowModel
                                    val queued = (entries.getOrNull(index + 1) as? RowModel)?.takeIf { it.isQueued }
                                    val top = WorkingLine.chatTop(above?.keepsRoomBelow == true, above?.bubble != null, queued?.let { QueuedRow.above(it, chat = true) })
                                    WorkingLine(
                                        model.activity,
                                        Modifier.padding(start = ChatBubbleView.padding).then(top),
                                    )
                                }
                                else -> WorkingLine(model.activity, Modifier.padding(top = 2.dp))
                            }
                        }
                    }
                }
            }
        }
        val jumps by remember(follower, state) {
            androidx.compose.runtime.derivedStateOf {
                if (follower.pinned || state.layoutInfo.totalItemsCount == 0) return@derivedStateOf false
                val remaining = state.remaining() ?: return@derivedStateOf true
                remaining >= max(with(density) { 100.dp.toPx() }, state.layoutInfo.viewportSize.height / 4f)
            }
        }
        // Three screens up from the end, unless the view is at the thread's top already.
        val topJumps by remember(hidden) {
            derivedStateOf {
                val (above, below, viewport) = hidden.value ?: return@derivedStateOf false
                (model.earlier || above >= viewport) && below >= viewport * 3
            }
        }
        val pageJumps = remember(model, resets) { PageJumps(turn = with(density) { 24.dp.toPx() }) }
        if (startsAtTop) {
            // A page that refreshes under a resting viewport doesn't start the wait over.
            val latest by rememberUpdatedState(hidden)
            LaunchedEffect(pageJumps) {
                snapshotFlow { latest.value?.above }.collectLatest {
                    val (above, below, viewport) = latest.value ?: return@collectLatest
                    pageJumps.follow(above, below, viewport)
                    delay(PageJumps.REST)
                    pageJumps.rested()
                }
            }
        }
        val jumpGap = if (startsAtTop) TranscriptView.pageJumpButtonGap else TranscriptView.jumpButtonGap
        val showsTop = if (startsAtTop) pageJumps.shown == PageJumps.Way.Top else topJumps
        val showsEnd = if (startsAtTop) pageJumps.shown == PageJumps.Way.Bottom else jumps
        if (showsTop && !topTaken) {
            JumpButton(
                Symbol.ArrowUp, "Scroll to top", Modifier.align(Alignment.TopCenter).padding(top = top + jumpGap),
                pending = follower.loadingStart,
            ) {
                scrollToStart()
            }
        }
        if (showsEnd) {
            JumpButton(Symbol.ArrowDown, "Scroll to end", Modifier.align(Alignment.BottomCenter).padding(bottom = TranscriptView.jumpButtonBottom(bottom, jumpGap))) {
                follower.pinned = true
                follower.userScrolling = false
                follower.revealed = null
                scope.launch {
                    state.scrollToEnd()
                    trimEarlierIfFar()
                }
            }
        }
    }
}

/** How much of the rows is out of sight over the viewport and under it, and how tall the viewport is. */
private data class Hidden(val above: Float, val below: Float, val viewport: Float)

/** The row the working line goes above: the first of the messages that wait for the agent, which are the last rows, the one on its way among them. Without them it goes under every row. */
private fun workingIndex(rows: List<RowModel>, pending: List<RowModel>): Int {
    val end = rows.size - (if (pending.lastOrNull()?.isQueued == false) pending.size else 0)
    var index = end
    while (index > 0 && rows[index - 1].isQueued) index -= 1
    return if (index == end) rows.size else index
}

/** Where finding starts: the first row that shows below `covered`, from the list's top, and where its first whole line there is in its text. */
private fun List<Any>.findFrom(state: LazyListState, actions: TranscriptActions, listTop: Float, covered: Float): FindFrom? {
    val info = state.layoutInfo
    val below = covered + info.viewportStartOffset
    val item = info.visibleItemsInfo.firstOrNull { it.offset + it.size > below && getOrNull(it.index) is RowModel } ?: return null
    val row = this[item.index] as RowModel
    return FindFrom(row.id, actions.texts[row.id]?.offset(below = listTop + covered) ?: 0)
}

/** The first row at or under the viewport's top, and how far the top is below the row's: less than none when the row is under it. */
private fun List<Any>.placeAt(state: LazyListState, density: Density): TranscriptPlace? {
    val top = state.firstVisibleItemIndex
    val index = (top until size).firstOrNull { this[it] is RowModel } ?: return null
    val above = state.layoutInfo.visibleItemsInfo.filter { it.index in top until index }.sumOf { it.size }
    val delta = with(density) { (state.firstVisibleItemScrollOffset - above).toDp().value }
    return TranscriptPlace((this[index] as RowModel).id, delta)
}

/** The entry and the offset in it a list opens at to show the place, or null when its row is gone. A place above its row shows the entry before it. */
private fun List<Any>.shownAt(place: TranscriptPlace, density: Density): Pair<Int, Int>? {
    val index = indexOfFirst { (it as? RowModel)?.id == place.rowID }.takeIf { it >= 0 } ?: return null
    if (place.delta < 0) return max(0, index - 1) to 0
    return index to with(density) { place.delta.dp.roundToPx() }
}

/** How far the end of the rows is below the end of the viewport, or null when the last row isn't on screen. */
private fun LazyListState.remaining(): Int? {
    val info = layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return 0
    if (last.index < info.totalItemsCount - 1) return null
    return last.offset + last.size + info.afterContentPadding - info.viewportEndOffset
}

/** The rows' heights as they were last laid out, by key. The rows between the viewport and the end have been on screen, so
 *  how far the end is comes out right however much the rows' heights differ; one never laid out counts as the average. */
private class RowHeights {
    private val sizes = HashMap<Any, Int>()

    fun note(info: LazyListLayoutInfo) {
        for (item in info.visibleItemsInfo) sizes[item.key] = item.size
    }

    fun between(keys: (Int) -> Any, from: Int, to: Int): Float {
        if (from >= to) return 0f
        val average = if (sizes.isEmpty()) 0f else sizes.values.average().toFloat()
        return (from until to).sumOf { (sizes[keys(it)]?.toFloat() ?: average).toDouble() }.toFloat()
    }
}

/** How tall the rows of the reply that starts at the entry are together: past what is laid out, too tall to fit. */
private fun replyHeight(entries: List<Any>, index: Int, info: LazyListLayoutInfo): Float {
    val itemID = (entries[index] as? RowModel)?.itemID ?: return Float.MAX_VALUE
    var end = index
    while ((entries.getOrNull(end + 1) as? RowModel)?.itemID == itemID) end += 1
    val first = info.visibleItemsInfo.firstOrNull { it.index == index } ?: return Float.MAX_VALUE
    val last = info.visibleItemsInfo.firstOrNull { it.index == end } ?: return Float.MAX_VALUE
    return (last.offset + last.size - first.offset).toFloat()
}

/** About how far the viewport's top is below the first row, from the rows on screen, and how tall the viewport is. */
private fun LazyListState.distanceAbove(): Pair<Float, Float>? {
    val info = layoutInfo
    val visible = info.visibleItemsInfo
    if (visible.isEmpty()) return null
    val average = visible.sumOf { it.size }.toFloat() / visible.size
    return (firstVisibleItemIndex * average + firstVisibleItemScrollOffset) to info.viewportSize.height.toFloat()
}

private suspend fun LazyListState.scrollToEnd() {
    val last = layoutInfo.totalItemsCount - 1
    if (last < 0) return
    scrollToItem(last)
    remaining()?.takeIf { it > 0 }?.let { scrollBy(it.toFloat()) }
}

/** Where the members' faces were drawn, by the row of the bubble each stands beside, and the one a finger presses. */
private class FaceSpots {
    class Spot(val key: String, val botID: String, val circle: Rect)

    var spots: List<Spot> = emptyList()
    var pressed by mutableStateOf<String?>(null)

    fun at(point: Offset): Spot? = spots.lastOrNull { it.circle.contains(point) }
}

/**
 * Stands each member's face, in an outlined circle `circle` wide, in the column at `start` beside the last bubble of its run, as Telegram does its avatars: it rides
 * the composer's top, as far over it as the jump to the end, held between the top of the run's first bubble and the bottom of its
 * last. The parts of a run out of sight lie past the viewport's ends. A face is a button that opens its bot's card, filled in its
 * outline's colour the moment a finger lands on it and while the card is open.
 */
private fun Modifier.memberFaces(
    state: LazyListState, entries: List<Any>, palette: Palette, start: Dp, circle: Dp, direction: LayoutDirection, shown: Boolean,
    faceSpots: FaceSpots, store: AppStore,
): Modifier {
    if (!shown) return this
    return pointerInput(faceSpots) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val spot = faceSpots.at(down.position) ?: return@awaitEachGesture
            down.consume()
            faceSpots.pressed = spot.key
            val up = waitForUpOrCancellation()
            faceSpots.pressed = null
            if (up == null || !spot.circle.contains(up.position)) return@awaitEachGesture
            up.consume()
            store.chipBotID = spot.botID
        }
    }.drawWithContent {
        drawContent()
        val info = state.layoutInfo
        val laid = info.visibleItemsInfo.associateBy { it.index }
        val shift = -info.viewportStartOffset.toFloat()
        val overComposer = if (info.afterContentPadding > 0) (TranscriptView.composerGap - TranscriptView.jumpButtonGap).toPx() else 0f
        val line = info.viewportSize.height - info.afterContentPadding + overComposer
        val side = circle.toPx()
        val face = symbolSide(ChatBubbleView.face).toPx()
        val inset = (side - face) / 2
        val outline = Stroke(ChatBubbleView.outline.toPx())
        val x = if (direction == LayoutDirection.Ltr) start.toPx() else size.width - start.toPx() - side
        val bubbleAt = { index: Int -> (entries.getOrNull(index) as? RowModel)?.bubble }
        var next = 0
        val spots = mutableListOf<FaceSpots.Spot>()
        for (item in info.visibleItemsInfo) {
            if (item.index < next || bubbleAt(item.index)?.member == null) continue
            var first = item.index
            while (first > 0 && bubbleAt(first)?.first != true) first -= 1
            var last = item.index
            while (last + 1 < entries.size && bubbleAt(last)?.last != true) last += 1
            next = last + 1
            val bubble = bubbleAt(last) ?: continue
            val member = bubble.member ?: continue
            if (!bubble.showsFace) continue
            val top = laid[first]?.let { it.offset + shift + (entries[first] as RowModel).above.dp.toPx() } ?: Float.NEGATIVE_INFINITY
            if (top >= line) continue
            val bottom = laid[last]?.let { it.offset + shift + it.size } ?: Float.POSITIVE_INFINITY
            val y = floor(ChatBubbleView.faceTop(top, bottom, line, side) + 0.001f)
            val key = (entries[last] as RowModel).id
            if (faceSpots.pressed == key || store.chipBotID == member.botID) drawCircle(palette.border, side / 2, Offset(x + side / 2, y + side / 2))
            drawCircle(palette.border, (side - outline.width) / 2, Offset(x + side / 2, y + side / 2), style = outline)
            drawFace(member.drawing, member.color.color(palette), Offset(x + inset, y + inset), face)
            spots += FaceSpots.Spot(key, member.botID, Rect(Offset(x, y), Size(side, side)))
        }
        faceSpots.spots = spots
    }
}

/** Fades the rows out under the top bar, `top` tall, over `topFade`, and from `bottomFade` above the bottom down to it, where the composer is. */
private fun Modifier.fades(top: Dp, topFade: Dp, bottomFade: Dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            val start = top.toPx()
            val end = start + topFade.toPx()
            drawRect(Color.Transparent, size = Size(size.width, start), blendMode = BlendMode.Clear)
            drawRect(
                Brush.verticalGradient(0f to Color.Transparent, 1f to Color.Black, startY = start, endY = end),
                topLeft = Offset(0f, start),
                size = Size(size.width, end - start),
                blendMode = BlendMode.DstIn,
            )
            fadeOut(bottomFade)
        }

/** Fades a list out from `height` above its bottom down to it, as the transcript does behind the composer. */
fun Modifier.fadesBehindComposer(height: Dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            fadeOut(height)
        }

private fun DrawScope.fadeOut(height: Dp) {
    val fade = height.toPx()
    if (fade <= 0f) return
    val from = size.height - fade
    drawRect(
        Brush.verticalGradient(0f to Color.Black, 1f to Color.Transparent, startY = from, endY = size.height),
        topLeft = Offset(0f, from),
        size = Size(size.width, fade),
        blendMode = BlendMode.DstIn,
    )
}

/**
 * A round button with an arrow over the rows, which brings the view to the end over the composer, or to the top under the top bar.
 * It shows the spinner while it waits for the rows it goes to.
 */
private fun entryKey(entry: Any): String = when (entry) {
    is RowModel -> entry.id
    is StartedBy -> "started-by-${entry.end}"
    is ContextFrom -> "context-from"
    is GoalEntry -> "goal"
    is Working -> entry.member?.let { "working-$it" } ?: "working"
    else -> "working"
}

/** A line across, broken by a round button that opens the thread whose agent started this one. */
@Composable
private fun StartedByLine(open: () -> Unit) {
    val palette = LocalPalette.current
    val size = ControlSize.Regular
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    Row(Modifier.fillMaxWidth().height(ControlSize.Large.height), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
        Row(
            Modifier
                .padding(horizontal = ControlSize.Regular.padding)
                .height(size.height)
                .background(if (pressed) palette.borderAccent else palette.backgroundAccent, CircleShape)
                .border(1.dp, palette.borderAccent, CircleShape)
                .pressesAtOnce(interaction)
                .clickable(interaction, indication = null, role = Role.Button, onClick = open)
                // Lucide leaves an eighth of the arrow's square empty on each side; its ink starts at the padding.
                .padding(start = size.padding - symbolSide(size.symbol) / 8, end = size.padding),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // The arrow's square leaves room around its ink, so it needs little more from the words.
            Icon(Symbol.CornerLeftUp, size.symbol, Modifier.padding(end = 4.dp), color = palette.foreground)
            Text("Go Back to Parent Thread", style = size.font, color = palette.foreground, maxLines = 1)
        }
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
    }
}

/** A line across, broken by "Context from" and the title of the thread a side chat asks about, cut when it is long. */
@Composable
private fun ContextFromLine(title: String) {
    val palette = LocalPalette.current
    val size = ControlSize.Regular
    val words = remember(title, palette) {
        buildAnnotatedString {
            withStyle(SpanStyle(color = palette.mutedForeground)) { append("Context from ") }
            withStyle(SpanStyle(color = palette.foreground, fontWeight = FontWeight.Medium)) { append(title) }
        }
    }
    Row(Modifier.fillMaxWidth().height(ControlSize.Large.height), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).widthIn(min = 24.dp).height(1.dp).background(palette.border))
        Row(
            Modifier.padding(horizontal = size.padding).weight(1f, fill = false),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Symbol.MessagesSquare, size.symbol, Modifier.padding(end = size.gap), color = palette.mutedForeground)
            Text(words, size = size.textSize, maxLines = 1)
        }
        Box(Modifier.weight(1f).widthIn(min = 24.dp).height(1.dp).background(palette.border))
    }
}

/**
 * Scrolls to the row, and to the current match in it in the middle of what shows, unless it is in
 * sight already below the room the first row has above it at rest, under the bars and the find bar.
 * Without a range, the row's top comes into sight, and a reply it outlines, `reach` around it, whole
 * when it fits. Once the row is placed, `placed` holds it there.
 */
private suspend fun reveal(
    state: LazyListState,
    shownEntries: () -> List<Any>,
    request: TranscriptModel.Revealing,
    actions: TranscriptActions,
    listTop: Float,
    outlineReach: Float,
    placed: () -> Unit,
) {
    fun indexNow() = shownEntries().indexOfFirst { (it as? RowModel)?.id == request.rowID }.takeIf { it >= 0 }
    // The layout is one with the rows that came with the row.
    withFrameNanos {}
    val placing = indexNow() ?: return
    if (state.layoutInfo.visibleItemsInfo.none { it.index == placing }) {
        state.scrollToItem(placing)
        state.scrollBy(-state.layoutInfo.viewportSize.height * 0.35f)
    }
    placed()
    repeat(3) { withFrameNanos {} }
    val entries = shownEntries()
    val index = indexNow() ?: return
    val info = state.layoutInfo
    val outlines = request.lit == RevealLight.Reply
    val reach = if (outlines) outlineReach else 0f
    val shownTop = info.viewportStartOffset + info.beforeContentPadding + reach
    val shownBottom = info.viewportEndOffset - info.afterContentPadding - reach
    val match = actions.matchAt?.takeIf { request.range != null && it.first == request.rowID }?.second
    val row = info.visibleItemsInfo.firstOrNull { it.index == index }
    val (top, bottom) = when {
        match != null -> match.top - listTop + info.viewportStartOffset to match.bottom - listTop + info.viewportStartOffset
        row != null -> {
            val height = if (outlines) replyHeight(entries, index, info) else row.size.toFloat()
            row.offset.toFloat() to row.offset + min(height, shownBottom - shownTop)
        }
        else -> return
    }
    if (top >= shownTop && bottom <= shownBottom) return
    try {
        state.animateScrollBy((top + bottom) / 2 - (shownTop + shownBottom) / 2)
    } catch (stopped: CancellationException) {
        // A scroll that stops it, as holding the row does, ends the reveal there.
        currentCoroutineContext().ensureActive()
    }
}
