package app.motile.sidebar

import android.os.SystemClock
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import app.motile.LocalStore
import app.motile.core.Agent
import app.motile.core.PullRequest
import app.motile.core.ThreadInfo
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.LocalForeground
import app.motile.theme.Theme
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol
import app.motile.ui.AgentIcon
import app.motile.ui.DropdownCard
import app.motile.ui.Icon
import app.motile.ui.ProjectIcon
import app.motile.ui.GatewayMark
import app.motile.ui.Text
import app.motile.ui.ThemeDivider
import app.motile.ui.color
import app.motile.ui.dotted
import app.motile.ui.proxied
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.max
import kotlin.math.min

/** What a thread is, beside its row in the sidebar: where it works, the model, effort and server it runs with as the composer shows them, and its pull request. */
object ThreadCard {
    val maxWidth = 320.dp
    /** The icon of each line, beside its words. */
    val iconSize = iconSize(text = TextSize.Xs)
}

@Composable
fun ThreadCard(threadID: String, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val thread = store.anyThread(threadID) ?: return
    val project = store.project(thread.projectID)?.seen(thread)
    val palette = Theme.colors
    DropdownCard(modifier.widthIn(max = ThreadCard.maxWidth)) {
        Column(Modifier.padding(12.dp)) {
            Text(thread.title, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
            WorkLines(
                Modifier.padding(top = 10.dp), thread, thread.agent, thread.agentAccount, thread.model, thread.effort ?: "", thread.serverID,
            )
            val pullRequest = project?.pullRequest(thread) ?: return@Column
            ThemeDivider(Modifier.padding(vertical = 10.dp))
            PullRequestLine(pullRequest)
        }
    }
}

/**
 * What a thread's card and the card of an agent's message both say, in this order: the project and the branch or folder [thread]
 * works in, when it is at hand, the model and effort it runs with, and its server. [effort] is "" for the model's default and
 * null where it isn't known; [serverName] names a server this client doesn't know.
 */
@Composable
fun WorkLines(
    modifier: Modifier, thread: ThreadInfo?, agent: Agent, account: String, model: String?, effort: String?, serverID: String,
    serverName: String = "",
) {
    val store = LocalStore.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (thread != null) {
            val project = store.project(thread.projectID)?.seen(thread)
            CardLine(project?.name ?: lastComponent(thread.cwd)) { ProjectIcon(project, size = ThreadCard.iconSize) }
            val branch = project?.branch
            if (project != null && branch != null) {
                CardLine(branch, middle = true) { Icon(project.checkoutSymbol, ThreadCard.iconSize) }
            } else {
                val home = store.server(thread.serverID)?.home ?: ""
                CardLine(shortenedFolder(thread.cwd, home), middle = true) { Icon(Symbol.Folder, ThreadCard.iconSize) }
            }
        }
        CardLine(
            store.modelLabel(model, account, agent, serverID),
            proxied = store.modelProxied(account, agent, serverID),
            pinned = store.modelPinned(account, agent, serverID),
        ) { AgentIcon(agent, size = ThreadCard.iconSize) }
        effort?.let { store.effort(it, model, account, agent, serverID) }?.let { shown ->
            CardLine(effortLabel(shown)) { Icon(effortSymbol(shown), ThreadCard.iconSize) }
        }
        val server = store.server(serverID)
        if (server != null) {
            CardLine(server.shortName) { Icon(server.icon.symbol, ThreadCard.iconSize) }
        } else if (serverName.isNotEmpty()) {
            CardLine(serverName) { Icon(Symbol.Server, ThreadCard.iconSize) }
        }
    }
}

/** A line of the card: its icon, then its words, cut at the end or the `middle`, or going on to more lines when it `wraps`. */
@Composable
fun CardLine(text: String, middle: Boolean = false, proxied: Boolean = false, pinned: Boolean = false, wraps: Boolean = false, icon: @Composable () -> Unit) {
    val palette = Theme.colors
    CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = if (wraps) Alignment.Top else Alignment.CenterVertically) {
            LevelWithFirstLine(wraps, icon)
            Text(
                dotted(text, palette.mutedStrongestForeground).proxied(proxied, pinned), size = TextSize.Xs, maxLines = if (wraps) Int.MAX_VALUE else 1,
                overflow = if (middle) TextOverflow.MiddleEllipsis else TextOverflow.Ellipsis,
                inlineContent = if (proxied) GatewayMark.content(palette.mutedForeground, TextSize.Xs, ThreadCard.iconSize) else emptyMap(),
            )
        }
    }
}

/** A pull request's state, number and title on one line, or more when its title `wraps`. */
@Composable
fun PullRequestLine(pullRequest: PullRequest, wraps: Boolean = false) {
    val palette = Theme.colors
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = if (wraps) Alignment.Top else Alignment.CenterVertically) {
        LevelWithFirstLine(wraps) { Icon(pullRequest.state.symbol, ThreadCard.iconSize, color = pullRequest.state.color) }
        Text("#${pullRequest.number}", style = Theme.uiDigits(TextSize.Xs, FontWeight.Medium), color = palette.mutedStrongerForeground)
        Text(pullRequest.title, size = TextSize.Xs, color = palette.mutedForeground, maxLines = if (wraps) Int.MAX_VALUE else 1)
    }
}

/** The icon, centred on the first line of the words beside it when they wrap. */
@Composable
private fun LevelWithFirstLine(wraps: Boolean, icon: @Composable () -> Unit) {
    if (!wraps) return icon()
    val measurer = rememberTextMeasurer()
    val line = remember(measurer) { measurer.measure("M", Theme.ui(TextSize.Xs)).size.height }
    Box(Modifier.height(with(LocalDensity.current) { line.toDp() }), contentAlignment = Alignment.Center) { icon() }
}

/** What a card beside a row is of: a thread, a bot or a group chat. */
sealed interface Peeked {
    data class Thread(val id: String) : Peeked
    data class Bot(val id: String) : Peeked
    data class Group(val id: String) : Peeked
}

/** What the card that shows is of, and its row in the window. */
data class Peek(val peeked: Peeked, val row: Rect)

/**
 * Brings up the card of the thread, bot or group chat whose row the pointer rests on. It waits a moment the first
 * time, then goes at once to every row the pointer moves to, and shortly after it went away.
 */
@Stable
class ThreadPeek {
    var shown by mutableStateOf<Peek?>(null)
        private set
    private var waiting: Job? = null
    private var hiddenAt = 0L

    /** The pointer is on the row of what is `peeked`, `row` in the window, or on no row with a card. */
    fun point(peeked: Peeked?, row: Rect, scope: CoroutineScope) {
        waiting?.cancel()
        if (peeked == null) return hide()
        val peek = Peek(peeked, row)
        if (shown != null || SystemClock.uptimeMillis() - hiddenAt < LINGER) {
            shown = peek
            return
        }
        waiting = scope.launch {
            delay(REST)
            shown = peek
        }
    }

    fun hide() {
        waiting?.cancel()
        if (shown == null) return
        shown = null
        hiddenAt = SystemClock.uptimeMillis()
    }

    private companion object {
        const val REST = 300L
        const val LINGER = 400L
    }
}

/** Tells `peek` when a pointer comes onto the thread's row and leaves it. */
@Composable
fun Modifier.peeks(threadID: String?, peek: ThreadPeek): Modifier = peeks(threadID?.let(Peeked::Thread), peek)

/** Tells `peek` when a pointer comes onto the row of what is `peeked` and leaves it. */
@Composable
fun Modifier.peeks(peeked: Peeked?, peek: ThreadPeek): Modifier {
    val scope = rememberCoroutineScope()
    val id by rememberUpdatedState(peeked)
    var bounds by remember { mutableStateOf(Rect.Zero) }
    return onGloballyPositioned { bounds = it.boundsInWindow() }
        .pointerInput(peek) {
            awaitPointerEventScope {
                while (true) {
                    val event = awaitPointerEvent()
                    if (event.changes.none { it.type == PointerType.Mouse }) continue
                    when (event.type) {
                        PointerEventType.Enter -> peek.point(id, bounds, scope)
                        PointerEventType.Exit -> peek.point(null, bounds, scope)
                    }
                }
            }
        }
}

/** Where the card stands from its row's light, with room for its shadow. */
private val cardMargin = 16.dp
private val cardGap = 4.dp

/** The card beside its row, of a thread, a bot or a group chat: level with the row's top, lifted where it would pass the window's bottom. */
@Composable
fun ThreadPeekCard(peek: ThreadPeek) {
    val shown = peek.shown ?: return
    val density = LocalDensity.current
    val position = remember(shown.row, density) {
        with(density) {
            CardPosition(
                left = (shown.row.right - rowMargin.calculateRightPadding(LayoutDirection.Ltr).toPx() + cardGap.toPx() - cardMargin.toPx()).toInt(),
                top = (shown.row.top + rowMargin.calculateTopPadding().toPx() - cardMargin.toPx()).toInt(),
            )
        }
    }
    val alpha = remember { Animatable(0f) }
    LaunchedEffect(Unit) { alpha.animateTo(1f, tween(100)) }
    Popup(popupPositionProvider = position, properties = PopupProperties(focusable = false, dismissOnBackPress = false, dismissOnClickOutside = false)) {
        Box(Modifier.graphicsLayer { this.alpha = alpha.value }.padding(cardMargin)) {
            when (val peeked = shown.peeked) {
                is Peeked.Thread -> ThreadCard(peeked.id)
                is Peeked.Bot -> BotCard(peeked.id)
                is Peeked.Group -> GroupCard(peeked.id)
            }
        }
    }
}

private class CardPosition(val left: Int, val top: Int) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        val y = max(0, min(top, windowSize.height - popupContentSize.height))
        return IntOffset(left, y)
    }
}
