package app.motile.panel

import app.motile.media.mediaSource
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.GalleryMedia
import app.motile.core.ThreadMedia
import app.motile.core.addToMessage
import app.motile.core.showInChat
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.TextSize
import app.motile.theme.value
import app.motile.transcript.PictureCache
import app.motile.transcript.mediaFile
import app.motile.ui.ContextMenuArea
import app.motile.ui.Icon
import app.motile.ui.Spinner
import app.motile.ui.Text
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val EMPTY = "The images and videos of the thread show up here."

/**
 * The images and videos of the thread, the newest first, in squares that fill the panel's width.
 * The core loads them ahead of where the grid is scrolled to, first those kept on this device.
 */
@Composable
fun MediaSurface(threadID: String?) {
    if (threadID == null) return PanelMessage(EMPTY)
    val media = LocalStore.current.threadMedia[threadID]
    key(threadID) { MediaGrid(threadID, media) }
}

object MediaGrid {
    /** How narrow a square gets before a column goes. */
    private const val SMALLEST_SIDE = 128f
    private const val FEWEST_COLUMNS = 3
    /** The gap between squares, which is only drawn: each square takes presses up to its neighbours'. */
    val gap = 2.dp

    fun columns(width: Float): Int = max(FEWEST_COLUMNS, (width / SMALLEST_SIDE).toInt())

    /** How many rows are in sight at once. */
    fun screen(height: Float, side: Float): Int = max(ceil(height / side).toInt(), 1)

    /**
     * How many to have loaded with that row at the top: at first three screens, then two more whenever
     * fewer than two are left.
     */
    fun wanted(row: Int, screen: Int, columns: Int): Int {
        val page = 2 * screen
        return (3 * screen + (row + page - 1) / page * page) * columns
    }

    /**
     * How large a picture is decoded on its longer side, for its shorter one to fill a square `side`
     * dp wide: in steps, so that resizing the panel doesn't decode it again at every size.
     */
    fun decodedPixels(side: Float, density: Float, pixels: Pair<Float, Float>?): Int {
        val step = 64f
        val square = ceil(side / step) * step * density
        val (width, height) = pixels ?: return (square * 2).roundToInt()
        if (width <= 0 || height <= 0) return (square * 2).roundToInt()
        return (square * min(max(width, height) / min(width, height), 4f)).roundToInt()
    }
}

@Composable
private fun MediaGrid(threadID: String, media: ThreadMedia?) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val density = LocalDensity.current.density
    val grid = rememberLazyGridState()
    Column(Modifier.fillMaxSize()) {
        if (media != null && media.count > 0) {
            PanelBar {
                Text(media.summary, Modifier.weight(1f), size = TextSize.Xs, weight = FontWeight.Medium, color = palette.mutedForeground, maxLines = 1)
            }
        }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            // Half a gap at the edges, which the squares' own halves make as wide as the gap between them.
            val edge = MediaGrid.gap / 2
            val columns = MediaGrid.columns((maxWidth - MediaGrid.gap).value)
            val side = (maxWidth - MediaGrid.gap) / columns
            val screen = MediaGrid.screen(maxHeight.value, side.value)
            val row by remember(columns) { derivedStateOf { grid.firstVisibleItemIndex / columns } }
            val wanted = MediaGrid.wanted(row, screen, columns).takeIf { store.rightPanel.isOpen }
            LaunchedEffect(wanted) { wanted?.let { store.listThreadMedia(threadID, it) } }
            when {
                media == null -> return@BoxWithConstraints PanelLoading()
                media.count == 0 -> return@BoxWithConstraints PanelMessage(EMPTY)
            }
            val newestFirst = remember(media) { media.items.asReversed() }
            // The grid would stay on the one that was the newest, with the new one out of sight above it.
            DisposableEffect(newestFirst.firstOrNull()?.id) {
                if (grid.firstVisibleItemIndex == 0 && grid.firstVisibleItemScrollOffset == 0) grid.requestScrollToItem(0)
                onDispose {}
            }
            ReadAhead(newestFirst, (row + screen) * columns, 2 * screen * columns) { MediaGrid.decodedPixels(side.value, density, it.pixels) }
            val padding = PaddingValues(start = edge, end = edge, top = edge, bottom = panelEndRoom)
            LazyVerticalGrid(GridCells.Fixed(columns), Modifier.fillMaxSize(), grid, contentPadding = padding) {
                items(newestFirst, key = { it.id }) { shown ->
                    MediaSquare(shown, side) { store.viewThreadMedia(threadID, shown.id) }
                }
                if (media.older > 0) {
                    item(key = "loading", span = { GridItemSpan(maxLineSpan) }) {
                        Box(Modifier.padding(top = panelEndRoom), contentAlignment = Alignment.Center) {
                            Spinner(ControlSize.Large.symbol, color = palette.mutedStrongerForeground)
                        }
                    }
                }
            }
        }
    }
}

/** Reads the pictures of the squares `from` there on, for them to be there once they are scrolled to. */
@Composable
private fun ReadAhead(media: List<GalleryMedia>, from: Int, count: Int, pixels: (GalleryMedia) -> Int) {
    val store = LocalStore.current
    LaunchedEffect(media, from, count) {
        for (shown in media.drop(from).take(count)) {
            val id = shown.picture ?: continue
            launch { decoded(store, id, pixels(shown)) }
        }
    }
}

/** How long a square is there before its picture is fetched, so that flying past thousands fetches none. */
private const val SETTLES = 50L

/** The picture as a square shows it, decoded off the main thread, or null when it can't be had. */
private suspend fun decoded(store: AppStore, id: String, pixels: Int): ImageBitmap? {
    val key = squareKey(id, pixels)
    PictureCache.cached(key)?.let { return it }
    delay(SETTLES)
    return store.mediaFile(id)?.let { PictureCache.decode(it, key, pixels) }
}

private fun squareKey(id: String, pixels: Int) = "$id#square$pixels"

/**
 * One image or video, cropped to a square, its picture decoded off the main thread at the square's size
 * and at opacity lit-picture while pressed or under the pointer.
 */
@Composable
private fun MediaSquare(media: GalleryMedia, side: Dp, open: () -> Unit) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val pixels = MediaGrid.decodedPixels(side.value, LocalDensity.current.density, media.pixels)
    val key = media.picture?.let { squareKey(it, pixels) }
    // What was decoded for another size stays until the picture for this one is there.
    var picture by remember(media.picture) { mutableStateOf(PictureCache.cached(key)) }
    var failed by remember(media.picture) { mutableStateOf(false) }
    LaunchedEffect(key) {
        val id = media.picture ?: return@LaunchedEffect
        picture = decoded(store, id, pixels) ?: picture
        failed = picture == null
    }
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val hovering by interaction.collectIsHoveredAsState()
    val lit = Opacity.LitPicture.value(LocalDark.current)
    ContextMenuArea(
        items = {
            item("Show in Chat", Symbol.MessageSquareText) { store.showInChat(media.viewed) }
            item("Add to Message", Symbol.Paperclip) { store.addToMessage(media.media, media.name) }
        },
        modifier = Modifier.aspectRatio(1f).semantics { contentDescription = media.name },
        onClick = open,
        interaction = interaction,
    ) {
        val square = Modifier.fillMaxSize().padding(MediaGrid.gap / 2).mediaSource(media.viewed, picture, fills = true)
        Box(square.background(palette.backgroundSecondary), contentAlignment = Alignment.Center) {
            val shown = picture
            if (shown != null) {
                Image(shown, null, Modifier.fillMaxSize().alpha(if (pressed || hovering) lit else 1f), contentScale = ContentScale.Crop)
                if (media.video) PlayMark()
            } else if (media.picture == null || failed) {
                Icon(if (media.video) Symbol.Play else Symbol.Image, IconSize.Lg, color = palette.mutedForeground)
            }
        }
    }
}

/** What a video's square shows over its poster, as a reply's video does. */
@Composable
private fun PlayMark() {
    val palette = LocalPalette.current
    val size = ControlSize.Large
    Box(
        Modifier
            .size(size.height)
            .background(palette.overlayButton, CircleShape)
            .border(1.dp, palette.borderOverlayButton, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Symbol.Play, size.wordlessSymbol, color = palette.foreground)
    }
}
