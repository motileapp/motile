package app.motile.transcript

import app.motile.media.mediaSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.ShownIn
import app.motile.core.ViewedMedia
import app.motile.core.revealed
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ContextMenuArea
import app.motile.ui.Spinner
import app.motile.ui.Text
import java.io.File
import kotlin.math.max

private sealed interface MediaState {
    data object Loading : MediaState
    data object Shown : MediaState
    data class Failed(val why: String) : MediaState
}

/** An image or a video a reply shows, in a box of its size. */
@Composable
fun MediaRow(row: RowModel, media: MediaContent) {
    val (above, below) = boxRoom(margins(LocalTranscript.current.chat, 6.dp, 6.dp))
    Box(Modifier.fillMaxWidth().padding(top = above, bottom = below)) { MediaBox(media, shownIn = ShownIn(row.itemID, row.id)) }
}

/**
 * An image or a video in a box of its size in the column it is in; a press opens it in the viewer, which plays a video.
 * Its corners are a reply's, or less inside a tool call's box. `shownIn` is its row, by which the viewer finds it among the thread's.
 */
@Composable
fun MediaBox(media: MediaContent, radius: Dp = PictureBox.radius, shownIn: ShownIn? = null) {
    val store = LocalStore.current
    val actions = LocalTranscript.current
    val palette = LocalPalette.current
    val scope = rememberCoroutineScope()
    val dark = LocalDark.current
    var picture by remember(media.id, dark) { mutableStateOf(PictureCache.cached(media.picture)) }
    // Until its own picture is there, the one the Media tab or another row decoded stands in for it.
    val preview = remember(media.id, dark) { media.picture?.let(PictureCache::largest)?.let(PictureCache::cached) }
    var pictured by remember(media.id, dark) { mutableStateOf(picture != null || preview != null || media.picture == null) }
    var state by remember(media.id) { mutableStateOf<MediaState>(MediaState.Shown) }
    var attempt by remember(media.id) { mutableIntStateOf(0) }
    val maxPixels = with(LocalDensity.current) {
        val (width, height) = media.box(Theme.contentWidth.value)
        (max(width, height).dp).roundToPx()
    }
    LaunchedEffect(media.id, attempt, dark) {
        val pictureID = media.picture ?: return@LaunchedEffect
        if (picture != null) return@LaunchedEffect
        state = MediaState.Loading
        pictured = preview != null
        val fetched = store.fetchedMedia(pictureID)
        val file = fetched.getOrNull()
        if (file == null) {
            state = if (media.video) MediaState.Shown else MediaState.Failed(store.fetchFailure(fetched))
            pictured = true
            return@LaunchedEffect
        }
        val image = PictureCache.decode(file, pictureID, maxPixels)
        picture = image
        state = if (image == null && !media.video) MediaState.Failed("This image couldn't be shown.") else MediaState.Shown
        pictured = true
    }
    val open = {
        if (media.video || (picture ?: preview) != null) actions.viewMedia(listOf(mediaViewed(media, shownIn)), 0)
    }
    ContextMenuArea(
        items = { mediaActions(media.video, media.name) { done -> fetchThen(store, scope, media.id, done) } },
        modifier = Modifier.boxed(media).semantics { contentDescription = media.alt.ifEmpty { media.name } },
        onClick = open,
    ) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val drawn = media.drawn(maxWidth.value)?.let { (width, height) -> DpSize(width.dp, height.dp) }
            val viewed = mediaViewed(media, shownIn)
            val box = Modifier.fillMaxSize().mediaSource(viewed, picture ?: preview, fills = false, radius = radius, drawn = drawn, hides = false)
            val checker = PictureCache.ink(media.picture)?.let { PictureCache.checker(it, palette) }
            val rung: (Int) -> Unit = { serial ->
                if (actions.model.rung(serial)) shownIn?.let { store.revealed(it.row) }
            }
            PictureBox(picture ?: preview, box, radius, checker, drawn, viewed, edgeLit = actions.model.edgeLit(shownIn, media.id), pictured = pictured, rung = rung) {
                if (media.video) OverlayButton(Symbol.Play, "Play", ControlSize.Large, Modifier.align(Alignment.Center), onClick = open)
                if (media.video && media.poster == null) {
                    Text(
                        "${media.name} · ${byteCount(media.bytes)}",
                        Modifier.align(Alignment.BottomStart).padding(start = 12.dp, end = 12.dp, bottom = 10.dp),
                        style = Theme.smallFont, color = palette.mutedForeground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                    )
                }
                when (val shown = state) {
                    MediaState.Loading -> if (picture == null && preview == null) Column(
                        Modifier.align(Alignment.Center),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Spinner(ControlSize.Large.symbol, color = palette.mutedForeground)
                        store.mediaProgress[media.id]?.let { fraction ->
                            Text("${(fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = palette.mutedForeground)
                        }
                    }
                    is MediaState.Failed -> Column(
                        Modifier.align(Alignment.Center).padding(horizontal = 12.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Text(shown.why, style = Theme.smallFont, color = palette.mutedForeground, align = TextAlign.Center, maxLines = 1)
                        if (store.fetchesAgain) RowButton("Try Again", "Load the image again", bordered = true) { attempt += 1 }
                    }
                    MediaState.Shown -> Unit
                }
            }
        }
    }
}

/** Why an image isn't shown: what the core said when it can't be asked for again, as from a removed server, or else that it can be tried again. */
private fun AppStore.fetchFailure(fetched: Result<File>): String {
    if (fetchesAgain) return "This image couldn't be loaded."
    return fetched.exceptionOrNull()?.message ?: "This image couldn't be loaded."
}

private fun mediaViewed(media: MediaContent, shownIn: ShownIn?) =
    ViewedMedia(media.name, media.video, ViewedMedia.Source.Media(media.id), drawnSize = media.svgSize, pixels = media.pixels, shownIn = shownIn)

/** As large as the media's box in the column it is in. */
private fun Modifier.boxed(media: MediaContent): Modifier = layout { measurable, constraints ->
    val (width, height) = media.box(constraints.maxWidth.toDp().value)
    val placeable = measurable.measure(Constraints.fixed(width.dp.roundToPx(), height.dp.roundToPx()))
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}
