package app.motile.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.motile.DemoHooks
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.CanvasServer
import app.motile.core.EngagedWindow
import app.motile.core.LinksCanvas
import app.motile.core.LinksFrame
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.transcript.canvas.CanvasText
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.GlassButton
import app.motile.ui.GlassSize
import app.motile.ui.Icon
import app.motile.ui.Segmented
import app.motile.ui.SheetBar
import app.motile.ui.Text
import kotlinx.coroutines.flow.distinctUntilChanged

/** How tall the links card is in the list of servers. */
private val cardHeight = 360.dp
/** How much of the full-screen canvas its toolbar covers, in points, with the gap under it. */
private const val TOOLBAR_COVER = 68f

/**
 * The links canvas of Settings > Servers, kept while the page is: fed the servers, their links,
 * where they sit and what is done over each link as they change, and handing what the user
 * changes on it to the core.
 */
@Composable
fun rememberLinksCanvas(): LinksCanvas {
    val store = LocalStore.current
    val context = LocalContext.current
    val density = LocalDensity.current
    val view = LocalView.current
    val navigator = LocalSettingsNavigator.current
    val dark = LocalDark.current
    val canvas = remember { LinksCanvas(CanvasText.of(context, density)) }
    canvas.onHaptic = { linksHaptic(view, it) }
    canvas.onChanges = { changes ->
        changes.links?.let(store::setServerLinks)
        changes.map?.let(store::setServerMap)
    }
    canvas.onOpenServer = { id ->
        canvas.fullScreen = false
        navigator.push(SettingsRoute.ServerPage(id))
    }
    val appearance = rememberUpdatedState(if (dark) "dark" else "light")
    LaunchedEffect(canvas) {
        snapshotFlow { canvasInput(store) + ("appearance" to appearance.value) }.distinctUntilChanged().collect { input ->
            canvas.show(input + mapOf("scale" to density.density, "touch" to true, "reduce_motion" to Platform.reducesMotion))
        }
    }
    DisposableEffect(canvas) {
        DemoHooks.links = canvas
        onDispose {
            if (DemoHooks.links === canvas) DemoHooks.links = null
            canvas.close()
        }
    }
    return canvas
}

/** What the canvas shows of the account: its servers, with the agents working in each one's threads, and the links. */
private fun canvasInput(store: AppStore): Map<String, Any?> {
    val links = store.serverLinks
    val servers = CanvasServer.of(store.servers, links, store.threads.values + store.startedThreads.values)
    return mapOf(
        "servers" to servers.map { it.json },
        "links" to links.links.map { it.json },
        "map" to links.map,
        "activity" to links.activity.map { it.json },
    )
}

/**
 * The links between the servers: the canvas as a card that opens over the whole screen, then a row
 * for each pair of servers that can link, which way they are linked. With fewer than two servers,
 * only what to do about it.
 */
fun SettingsGroups.links(canvas: LinksCanvas) {
    val frame = canvas.frame
    val hint = frame?.hint
    if (hint?.empty == true) {
        group("links", header = "Links") { row { RowText(hint.text, color = LocalPalette.current.mutedForeground) } }
        return
    }
    group("links", header = "Links", bare = true) { row { LinksCard(canvas) } }
    val pairs = frame?.pairs ?: emptyList()
    group(
        "link-pairs",
        footer = "An agent can list the projects and threads of a server its server links to, and start threads and agents there, with no more access than its own.",
    ) {
        for (pair in pairs) row { PairRow(pair, canvas) }
    }
}

/** The canvas in a card, to look at; a press opens it over the whole screen, where it is used. */
@Composable
private fun LinksCard(canvas: LinksCanvas) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.xxl)
    val open = { canvas.fullScreen = true }
    Box(
        Modifier
            .fillMaxWidth()
            .height(cardHeight)
            .clip(shape)
            .background(palette.background, shape)
            .border(1.dp, palette.border, shape)
            .clickable(onClick = open)
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = "Links between your servers. Open to change them."
                onClick {
                    open()
                    true
                }
            },
    ) {
        if (!canvas.fullScreen) LinksCanvasView(canvas, interactive = false, modifier = Modifier.fillMaxSize(), top = 28f)
        canvas.frame?.hint?.let { Hint(it.text, Modifier.align(Alignment.TopCenter)) }
        GlassButton(Symbol.Expand, "Open full screen", onClick = open, modifier = Modifier.align(Alignment.TopEnd).padding(8.dp), size = GlassSize.Compact)
    }
}

/** What the canvas says over it, like how to make the first link. */
@Composable
private fun Hint(text: String, modifier: Modifier) {
    Text(
        text, modifier.padding(horizontal = 44.dp, vertical = 10.dp), size = TextSize.Xs, color = LocalPalette.current.mutedForeground,
        align = TextAlign.Center, maxLines = 2,
    )
}

/** The canvas over the whole screen, with its bar, the toolbar floating at its bottom and the toast above that. */
@Composable
fun LinksFullScreen(canvas: LinksCanvas) {
    if (!canvas.fullScreen) return
    val palette = LocalPalette.current
    val close = { canvas.fullScreen = false }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        EngagedWindow {
            Column(Modifier.fillMaxSize().background(palette.background).safeDrawingPadding()) {
                SheetBar("Links", trailing = { ActionButton(icon = Symbol.Shrink, help = "Exit full screen", size = ControlSize.Large, onClick = close) })
                Box(Modifier.fillMaxWidth().weight(1f)) {
                    LinksCanvasView(canvas, interactive = true, modifier = Modifier.fillMaxSize(), top = 28f, bottom = TOOLBAR_COVER)
                    canvas.frame?.hint?.let { Hint(it.text, Modifier.align(Alignment.TopCenter)) }
                    LinksToast(canvas, Modifier.padding(start = 16.dp, end = 16.dp, bottom = TOOLBAR_COVER.dp))
                    LinksToolbar(canvas.frame?.toolbar ?: emptyList(), canvas, Modifier.align(Alignment.BottomCenter).padding(start = 12.dp, end = 12.dp, bottom = 12.dp))
                }
            }
        }
    }
}

/** A pair of servers, whether its link is in use, and the choice of the four ways it can go. */
@Composable
private fun PairRow(pair: LinksFrame.PairRow, canvas: LinksCanvas) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(pair.aName, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
            Icon(Symbol.ArrowRightLeft, IconSize.Sm, color = palette.mutedStrongerForeground)
            Text(pair.bName, Modifier.weight(1f, fill = false), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
            if (pair.inUse) Box(Modifier.size(6.dp).background(palette.primary, CircleShape).semantics { contentDescription = "In use" })
        }
        Segmented(
            pair.ways, pair.direction, { canvas.command(LinksFrame.setDirection(pair.a, pair.b, it)) },
            fills = true, size = ControlSize.Small, symbols = ::directionSymbol,
        )
    }
}
