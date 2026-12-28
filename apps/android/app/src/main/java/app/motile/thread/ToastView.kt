package app.motile.thread

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.motile.LocalStore
import app.motile.core.AlertKind
import app.motile.core.AlertToast
import app.motile.core.Appearance
import app.motile.core.Notice
import app.motile.core.Server
import app.motile.core.Toast
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.SurfaceBox
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.sharing
import app.motile.ui.ButtonVariant
import app.motile.ui.FadingScroll
import app.motile.ui.Icon
import app.motile.ui.Spinner
import app.motile.ui.Text

/**
 * What the last git action or project add did, or what was refused, at the top of the thread.
 * What follows is one tap away: the push after a commit, the pull request after a push, the
 * thread in a project that was cloned.
 */
object ToastView {
    val maxWidth = 440.dp
    private val radius = Radius.lg
    private val padding = 14.dp
    private val closeSize = ControlSize.Regular.height
    internal val titleHeight = scaled(16f).dp
    /** Tucks the close button into the corner, its own corner running along the toast's. */
    internal val closeMargin = radius - ControlSize.Regular.radius
    internal val trailing = closeMargin + closeSize + 4.dp
    internal val titleSpacing = 4.dp
    /** Starts the output, which runs under the close button, just below it. */
    internal val outputTop = closeMargin + closeSize + 2.dp - padding - titleHeight - titleSpacing
    internal val shape = RoundedCornerShape(radius)
    internal val edge = padding

    internal val outputSize = TextSize.Xs
    internal val outputPadding = scaled(8f).dp
    /** A line of output with the room between lines. */
    internal val outputLine = (outputSize.points * Platform.scale * 1.2f + 2).dp
    /** Eight lines of output and the room around them. */
    internal val outputHeight = outputLine * 8 + outputPadding * 2
}

@Composable
fun ToastView(toast: Toast, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    val incompatible = incompatible(toast)
    CompositionLocalProvider(LocalSurface provides Surface.Popover, LocalRow provides null, LocalForeground provides palette.foreground) {
        Box(
            modifier
                .widthIn(max = ToastView.maxWidth)
                .background(palette.popover, ToastView.shape)
                .border(1.dp, palette.borderPopover, ToastView.shape),
        ) {
            val padding = Modifier.padding(start = ToastView.edge, top = ToastView.edge, bottom = ToastView.edge, end = ToastView.trailing)
            val alert = toast.alert
            if (alert != null) AlertContent(toast.title, alert, padding)
            else Row(
                padding,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.Top,
            ) {
                Box(Modifier.height(ToastView.titleHeight), contentAlignment = Alignment.Center) {
                    val symbolSize = iconSize(text = TextSize.Sm)
                    when {
                        toast.pending -> Spinner(symbolSize)
                        incompatible != null -> Icon(Symbol.TriangleAlert, symbolSize, color = palette.warning)
                        toast.failed -> Icon(Symbol.CircleAlert, symbolSize, color = palette.destructive)
                        else -> Icon(Symbol.CircleCheck, symbolSize, color = palette.success)
                    }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(ToastView.titleSpacing)) {
                    Box(Modifier.heightIn(min = ToastView.titleHeight), contentAlignment = Alignment.CenterStart) {
                        Text(
                            toast.title, size = TextSize.Sm, weight = FontWeight.Medium,
                            color = if (incompatible == null) palette.foreground else palette.warning,
                        )
                    }
                    toast.description?.let { description ->
                        if (toast.failed && incompatible == null && toast.cloneAgain == null) {
                            Output(description)
                        } else {
                            SelectionContainer {
                                Text(
                                    description, size = TextSize.Xs, color = palette.mutedForeground,
                                    maxLines = if (incompatible == null) 2 else Int.MAX_VALUE,
                                )
                            }
                        }
                    }
                    Actions(toast, incompatible)
                }
            }
            ActionButton(
                icon = Symbol.X, help = "Close", symbolSize = ControlSize.Regular.smallSymbol,
                modifier = Modifier.align(Alignment.TopEnd).padding(ToastView.closeMargin),
            ) { store.dismissToast() }
        }
    }
}

/** What the thread did, as its sidebar row says it, then the thread and where it is. */
@Composable
private fun AlertContent(title: String, alert: AlertToast, modifier: Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    val color = when (alert.kind) {
        AlertKind.Finished, AlertKind.Replied, AlertKind.Routine, AlertKind.Highlight -> palette.success
        AlertKind.Failed -> palette.destructive
        else -> palette.warning
    }
    val place = listOf(alert.project, alert.serverName).filter { it.isNotEmpty() }
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.height(ToastView.titleHeight), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(alert.kind.symbol, iconSize(text = TextSize.Sm), color = color)
            Text(alert.kind.label, size = TextSize.Xs, weight = FontWeight.Medium, color = color, maxLines = 1)
        }
        Text(title, Modifier.padding(top = 8.dp), size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 2)
        if (place.isNotEmpty()) {
            val line = buildAnnotatedString {
                place.forEachIndexed { index, part ->
                    if (index > 0) withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append(" · ") }
                    append(part)
                }
            }
            Text(line, Modifier.padding(top = 2.dp), size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
        }
        ActionButton("Open", modifier = Modifier.padding(top = 10.dp), variant = ButtonVariant.Primary, onClick = { store.openThread(alert.link) })
    }
}

/** The server the toast says can't connect until it or this client is updated. */
@Composable
private fun incompatible(toast: Toast): Server? = LocalStore.current.server(toast.serverID)?.takeIf { it.isIncompatible }

/** What follows from the toast: its pull request, the next git action, the project it added, the clone again into a free folder, the update its server needs. */
@Composable
private fun Actions(toast: Toast, incompatible: Server?) {
    val store = LocalStore.current
    val url = toast.url
    val next = toast.nextLabel
    val actions = buildList<Triple<String, Boolean, () -> Unit>> {
        if (url != null) add(Triple("View PR", next == null) { store.showPullRequest(url) })
        if (next != null) add(Triple(next, true) { store.runNextGit() })
        if (toast.projectID != null) add(Triple("Open Project", true) { store.openToastProject() })
        if (toast.threadID != null) add(Triple("Open", true) { store.openToastThread() })
        toast.cloneAgain?.let { add(Triple("Clone as ${it.folder}", true) { store.cloneAgain() }) }
        if (incompatible != null) {
            val app = incompatible.state == Server.State.ClientOutdated
            add(Triple(if (app) "Update App" else "Update", true) { if (app) store.updater.update() else store.update(incompatible) })
        }
    }
    if (actions.isEmpty()) return
    Row(Modifier.padding(top = 6.dp)) {
        actions.forEachIndexed { index, (title, prominent, run) ->
            ActionButton(
                title, variant = if (prominent) ButtonVariant.Primary else ButtonVariant.Secondary,
                margin = sharing(actionGap, index, actions.size), onClick = run,
            )
        }
    }
}

/** The room between the actions' lights, which their presses share. */
private val actionGap = 8.dp

/** What git printed, scrolled to its end, where a hook says what it found. */
@Composable
private fun Output(text: String) {
    val style = Theme.uiMono(ToastView.outputSize).copy(lineHeight = ToastView.outputLine.value.sp)
    SurfaceBox(
        RoundedCornerShape(Radius.md),
        Modifier.padding(top = ToastView.outputTop).outset(end = ToastView.trailing - ToastView.edge).fillMaxWidth(),
        bordered = true,
    ) {
        FadingScroll(ToastView.outputHeight, anchor = Alignment.Bottom, padding = ToastView.outputPadding) {
            SelectionContainer {
                Text(text, Modifier.fillMaxWidth(), style = style, color = Theme.colors.mutedForeground)
            }
        }
    }
}

/** What a shortcut did, on a card of the toast's kind, for a moment. */
@Composable
fun NoticeView(notice: Notice, modifier: Modifier = Modifier) {
    val palette = Theme.colors
    val (symbol, title) = when (notice) {
        // The system's theme says which it is now, as following it may change nothing on screen.
        is Notice.Theme -> when (notice.appearance) {
            Appearance.System -> Symbol.Monitor to "Theme: System (${if (LocalDark.current) "Dark" else "Light"})"
            Appearance.Light -> Symbol.Sun to "Theme: Light"
            Appearance.Dark -> Symbol.Moon to "Theme: Dark"
        }
        is Notice.Copied -> Symbol.Copy to notice.title
    }
    CompositionLocalProvider(LocalSurface provides Surface.Popover, LocalRow provides null, LocalForeground provides palette.foreground) {
        Row(
            modifier
                .background(palette.popover, ToastView.shape)
                .border(1.dp, palette.borderPopover, ToastView.shape)
                .padding(horizontal = ToastView.edge, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(symbol, iconSize(text = TextSize.Sm), color = palette.mutedForeground)
            Text(title, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
        }
    }
}
