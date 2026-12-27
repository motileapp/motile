package app.motile.transcript

import app.motile.media.mediaSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.AttachedFile
import app.motile.core.ShownIn
import app.motile.core.ViewedMedia
import app.motile.core.revealed
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import app.motile.ui.ContextMenuArea
import app.motile.ui.MenuBuilder
import app.motile.ui.Spinner
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File

/**
 * The files attached to a message, in its bubble: the images and videos as tiles that open in the
 * viewer, and the others under them as the cards an agent's files are, side by side where they fit.
 * The tiles and the cards are all one size, so the row knows its height before any picture is on
 * this device. `shownIn` is their row, by which the viewer finds them among the thread's images and videos. They take the colours of
 * the bubble they are in, or a box's on the page under a queued message's outline.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AttachedFiles(files: List<AttachedFile>, modifier: Modifier = Modifier, shownIn: ShownIn? = null) {
    val actions = LocalTranscript.current
    val pictured = files.filter { it.pictured }
    val surface = LocalSurface.current.inBox
    Column(modifier, verticalArrangement = Arrangement.spacedBy(AttachedFiles.gap)) {
        if (pictured.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(AttachedFiles.gap), verticalArrangement = Arrangement.spacedBy(AttachedFiles.gap)) {
                pictured.forEachIndexed { index, file ->
                    Tile(file, shownIn, surface, actions.model.edgeLit(shownIn, file.media)) { actions.viewMedia(pictured.mapNotNull { it.viewed(shownIn) }, index) }
                }
            }
        }
        val named = files.filter { !it.pictured }
        if (named.isNotEmpty()) AttachedCards(named, surface)
    }
}

/** Has the message's marks open its files, as presses on their tiles and their cards do. */
@Composable
fun OpensAttachments(text: MessageText, files: List<AttachedFile>, shownIn: ShownIn? = null) {
    val store = LocalStore.current
    val actions = LocalTranscript.current
    SideEffect {
        text.openAttachment = opens@{ index ->
            val file = files.getOrNull(index) ?: return@opens
            if (file.pictured) {
                val pictured = files.filter { it.pictured }
                return@opens actions.viewMedia(pictured.mapNotNull { it.viewed(shownIn) }, files.take(index).count { it.pictured })
            }
            val sent = file.download ?: return@opens
            val state = FileDownloads.state(sent.id, store)
            if (state is FileDownloads.State.Fetching || state is FileDownloads.State.Failed && !store.fetchesAgain) return@opens
            pressFile(sent, state, store)
        }
    }
}

/** As many cards to a line as fit at their narrowest, each as wide as its share up to the widest. */
@Composable
private fun AttachedCards(files: List<AttachedFile>, surface: Surface) {
    BoxWithConstraints {
        val gap = AttachedFiles.gap
        val fit = ((maxWidth + gap) / (FileRow.narrowest + gap)).toInt()
        val columns = fit.coerceIn(1, files.size)
        val share = ((maxWidth - gap * (columns - 1)) / columns).value.toInt().dp
        val width = minOf(share, FileRow.widest)
        Column(verticalArrangement = Arrangement.spacedBy(gap)) {
            for (line in files.chunked(columns)) {
                Row(horizontalArrangement = Arrangement.spacedBy(gap)) {
                    for (file in line) {
                        val download = file.download
                        FileCard(download ?: SentFile("", file.size, "", file.name), Modifier.width(width), kept = download != null, surface = surface)
                    }
                }
            }
        }
    }
}

/** The file to download, when its server kept it. */
private val AttachedFile.download: SentFile?
    get() {
        if (!file) return null
        val id = media ?: return null
        return SentFile(id, size, "", name)
    }

object AttachedFiles {
    val tile = 96.dp
    val gap = 6.dp
}

/** One image or video: all of its picture, fitted in the tile, with a play sign on a video, rung as Show in Chat's `edgeLit` rings it. */
@Composable
private fun Tile(file: AttachedFile, shownIn: ShownIn?, surface: Surface, edgeLit: Int?, open: () -> Unit) {
    val store = LocalStore.current
    val actions = LocalTranscript.current
    val scope = rememberCoroutineScope()
    val key = file.picture?.let { "tile:$it" }
    val maxPixels = with(LocalDensity.current) { (AttachedFiles.tile * 2).roundToPx() }
    var picture by remember(key) { mutableStateOf(PictureCache.cached(key)) }
    var state by remember(key) { mutableStateOf(if (key == null || picture != null) MediaState.Shown else MediaState.Loading) }
    var attempt by remember(key) { mutableIntStateOf(0) }
    LaunchedEffect(key, attempt) {
        val id = file.picture ?: return@LaunchedEffect
        if (picture != null || key == null) return@LaunchedEffect
        state = MediaState.Loading
        val fetched = store.fetchedMedia(id)
        val kept = fetched.getOrNull()
        picture = kept?.let { PictureCache.decode(it, key, maxPixels) }
        state = when {
            picture != null -> MediaState.Shown
            kept == null -> MediaState.Failed(fetched.whyNot())
            else -> MediaState.Failed("This image couldn't be shown.")
        }
    }
    LaunchedEffect(store.connections) {
        if (state is MediaState.Failed) attempt += 1
    }
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val pressed by interaction.collectIsPressedAsState()
    ContextMenuArea(
        items = { mediaActions(file.video, file.name) { done -> file.media?.let { fetchThen(store, scope, it, done) } } },
        modifier = Modifier.size(AttachedFiles.tile).semantics { contentDescription = file.name },
        onClick = open,
        interaction = interaction,
    ) {
        val viewed = file.viewed(shownIn)
        // A picture with see-through parts lies on the checkerboard, as an agent's does.
        val checker = PictureCache.ink(key)?.let { PictureCache.checker(it, LocalPalette.current) }
        val box = Modifier.fillMaxSize().mediaSource(viewed, picture, fills = false, radius = PictureBox.radius, hides = false)
        val rung: (Int) -> Unit = { serial ->
            if (actions.model.rung(serial)) shownIn?.let { store.revealed(it.row) }
        }
        PictureBox(picture, box, checker = checker, viewed = viewed, surface = surface, lit = hovered || pressed, edgeLit = edgeLit, pictured = state != MediaState.Loading, rung = rung) {
            val middle = Modifier.align(Alignment.Center)
            when {
                file.video -> OverlayButton(Symbol.Play, "Play", ControlSize.Regular, middle, onClick = open)
                state == MediaState.Loading -> Spinner(ControlSize.Large.symbol, middle, LocalPalette.current.mutedForeground)
                state is MediaState.Failed && store.fetchesAgain ->
                    OverlayButton(Symbol.RotateCw, "Try Again", ControlSize.Regular, middle) { attempt += 1 }
            }
        }
    }
}

private fun AttachedFile.viewed(shownIn: ShownIn?): ViewedMedia? =
    media?.let { ViewedMedia(name, video, ViewedMedia.Source.Media(it), shownIn = shownIn) }

/** Fetches the file of the media and hands it over, when it can be had. */
fun fetchThen(store: AppStore, scope: CoroutineScope, id: String, done: (File) -> Unit) {
    scope.launch { store.mediaFile(id)?.let(done) }
}

/** What a long press on an image or a video offers. `fetch` hands over its file. */
fun MenuBuilder.mediaActions(video: Boolean, name: String, fetch: ((File) -> Unit) -> Unit) {
    item(if (video) "Copy Video" else "Copy Image", Symbol.Copy) { fetch { MediaFiles.copy(it, name) } }
    item(MediaFiles.saveTitle, Symbol.Share) { fetch { MediaFiles.share(it, name) } }
}
