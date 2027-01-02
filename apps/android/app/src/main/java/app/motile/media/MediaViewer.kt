package app.motile.media

import kotlinx.coroutines.CoroutineStart
import app.motile.core.AppStore
import androidx.compose.runtime.withFrameNanos
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.EaseOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionOnScreen
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.toSize
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import android.net.Uri
import android.view.ViewGroup
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.PointerEvent
import app.motile.theme.Surface
import app.motile.transcript.canvas.CanvasScene
import app.motile.transcript.canvas.CanvasText
import app.motile.transcript.canvas.SceneColors
import app.motile.transcript.canvas.paintScene
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import androidx.activity.compose.BackHandler
import app.motile.DemoHooks
import app.motile.LocalStore
import app.motile.core.MarkupSession
import app.motile.core.MarkupTool
import app.motile.core.Pictures
import app.motile.core.addToMessage
import app.motile.core.showInChat
import app.motile.core.uncoverThread
import app.motile.core.ViewedMedia
import app.motile.core.Viewing
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.OverPicture
import app.motile.theme.Palette
import app.motile.theme.TextSize
import app.motile.theme.value
import app.motile.transcript.MediaFiles
import app.motile.transcript.Checker
import app.motile.transcript.PictureCache
import app.motile.transcript.fetchedMedia
import app.motile.transcript.mediaFile
import app.motile.transcript.whyNot
import app.motile.ui.ActionButton
import app.motile.ui.Answer
import app.motile.ui.Asking
import app.motile.ui.Confirmation
import app.motile.ui.ButtonVariant
import app.motile.ui.GlassButton
import app.motile.ui.MenuPopup
import app.motile.ui.rememberMenuState
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.glassButton
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt
import androidx.compose.animation.core.animate
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.util.lerp
import app.motile.theme.floatingHeight
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlin.math.min

/**
 * The images and videos of a message or of the composer, one at a time over the whole screen, with
 * its name and a close button on glass at the top and copy and share at the bottom. A swipe goes
 * through them, a pinch or a double tap zooms an image, a tap hides or shows the buttons, and a
 * pull up or down closes it. It is always dark.
 *
 * Its picture grows out of the one it was opened from as the black fades in, and flies back into the
 * one it shows once `closing`, after which it calls `onClosed`. A pull moves the picture and shrinks
 * it, and fades the black, as Photos does.
 */
@Composable
fun MediaViewer(viewing: Viewing, closing: Boolean, onClosed: () -> Unit) {
    val dark = Palette.dark
    CompositionLocalProvider(LocalPalette provides dark, LocalDark provides true, LocalForeground provides dark.foreground) {
        Viewer(viewing, closing, onClosed)
    }
}

private object Viewer {
    val barGap = 6.dp
    /** What a video keeps clear of above and below, inside the safe area: the buttons, and a gap. */
    val videoRoom = GlassButton.side + barGap + 8.dp
    /** The most the markup bar takes, which a pin's note fills. */
    val markupWidth = 560.dp
    /** How far from a pin a finger may land and still take it. */
    val markupSlop = 12.dp
    /** What the buttons at the top and the bar at the bottom take while an image is marked up, and a gap. */
    val markupControls = PaddingValues(top = barGap + GlassButton.side + 8.dp, bottom = barGap + floatingHeight + 8.dp)
    /** How much of the picture around the pin whose note is written stays in sight. */
    val pinMargin = 16.dp
    /** How far clear of the buttons at the top and bottom a zoomed picture's edges can be brought. */
    val edgeGap = 16.dp
    /** How the picture flies out of its thumbnail and back into it: about a quarter of a second. */
    val flight = spring<Float>(dampingRatio = 0.9f, stiffness = 700f)
    /** How the buttons slide off their edge as a tap hides them, on Telegram's curve. */
    private val buttonsEasing = CubicBezierEasing(0.38f, 0.7f, 0.125f, 1f)
    val slide = tween<IntOffset>(400, easing = buttonsEasing)
    /** The buttons only show while they are clear of the screen's edge: gone before they reach it, faded in once they have left it. */
    val fadeOut = tween<Float>(150, easing = buttonsEasing)
    val fadeIn = tween<Float>(200, delayMillis = 100, easing = EaseOut)
    /** How long after a tap lifts another may land to make it a double tap, as in Telegram's gallery. */
    const val QUICK_TAP_MS = 160L
    /** How long the black takes to fade in, and out as the viewer closes. */
    const val FADE_IN = 250
    const val FADE_OUT = 200
    /** Of the screen's height, how far a pull goes before the black starts to fade, and how much further until it is gone. */
    const val FADE_START = 0.06f
    const val FADE_LENGTH = 0.47f
    /** How much smaller the picture gets for a pull the screen's height long. */
    const val SHRINK = 0.5f
    /** Let go after a pull longer than this share of the screen's height, or faster than `closeSpeed`, the viewer closes. */
    const val CLOSE_DISTANCE = 1f / 12
    val closeSpeed = 1000.dp
}

/** A picture flying from one place on the screen to another, in pixels, its corners rounded by `fromRadius` to `toRadius`. */
private class Flight(val picture: ImageBitmap, val from: Rect, val to: Rect, val fromRadius: Float, val toRadius: Float) {
    val progress = Animatable(0f)
}

/** Where the viewer's page shows the picture on the `area` of the screen, as its framing fits it. */
private fun shownFrame(item: ViewedMedia, picture: ImageBitmap, area: Rect, density: Float, svgSize: Pair<Float, Float>?): Rect {
    val actual = svgSize?.let { Size(it.first * density, it.second * density) }
        ?: item.pixels?.let { Size(it.first, it.second) }
        ?: Size(picture.width.toFloat(), picture.height.toFloat())
    if (actual.width <= 0f || actual.height <= 0f) return area
    val scale = minOf(Framing.largestFit(svgSize, item.drawnSize), area.width / actual.width, area.height / actual.height)
    val width = actual.width * scale
    val height = actual.height * scale
    return Rect(area.center.x - width / 2, area.center.y - height / 2, area.center.x + width / 2, area.center.y + height / 2)
}

/** Where the viewer's page shows a video on the `area` of the screen: fitted between the buttons, inside `safe`. */
private fun videoFrame(item: ViewedMedia, picture: ImageBitmap, area: Rect, safe: Rect, room: Float): Rect {
    val size = item.pixels?.let { Size(it.first, it.second) } ?: Size(picture.width.toFloat(), picture.height.toFloat())
    val box = Rect(area.left + safe.left, area.top + safe.top + room, area.right - safe.right, area.bottom - safe.bottom - room)
    return MediaSources.fitted(size, box)
}

/** The flying picture, cropped to where it is. */
@Composable
private fun FlightPicture(flight: Flight, area: Rect) {
    Box(
        Modifier
            .layout { measurable, constraints ->
                val at = lerp(flight.from, flight.to, flight.progress.value)
                val placeable = measurable.measure(Constraints.fixed(at.width.roundToInt().coerceAtLeast(1), at.height.roundToInt().coerceAtLeast(1)))
                layout(constraints.maxWidth, constraints.maxHeight) {
                    placeable.place((at.left - area.left).roundToInt(), (at.top - area.top).roundToInt())
                }
            }
            .graphicsLayer {
                shape = RoundedCornerShape(lerp(flight.fromRadius, flight.toRadius, flight.progress.value))
                clip = true
            },
    ) {
        Image(flight.picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

@Composable
private fun Viewer(viewing: Viewing, closing: Boolean, onClosed: () -> Unit) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val pager = rememberPagerState(initialPage = viewing.position) { viewing.count }
    val pulled = remember { Animatable(0f) }
    /** The viewer on the screen, in pixels. */
    var area by remember { mutableStateOf(Rect.Zero) }
    /** How far the black has faded in, and the pages: they show once the flying picture has landed. */
    val black = remember { Animatable(0f) }
    val pages = remember { Animatable(0f) }
    var flight by remember { mutableStateOf<Flight?>(null) }
    /** The pages are made once the flying picture has landed: making them on the frames it flies would stop it. */
    var pagesMade by remember { mutableStateOf(false) }
    /** The checkerboards behind see-through pictures, which fade as the picture is pulled or flies. */
    val boards = remember { Animatable(1f) }
    /** How much of the shown page's checkerboard the black draws instead, while the picture is pulled or flies back into the thread: it stays put and fades with the black. */
    var boardOnBlack by remember { mutableFloatStateOf(0f) }
    /** Let go after a pull far enough to close, which closes it at once, before the store says so. */
    var leaving by remember { mutableStateOf(false) }
    val closingNow = closing || leaving
    var zoomed by remember { mutableStateOf(false) }
    var chrome by remember { mutableStateOf(true) }
    var copied by remember { mutableStateOf(false) }
    val files = remember { mutableStateMapOf<Int, File>() }
    val pictures = remember { mutableStateMapOf<Int, ImageBitmap>() }
    /** Where each page shows its picture, in its own pixels. */
    val frames = remember { mutableStateMapOf<Int, Rect>() }
    /** The pages whose video has drawn its first frame, which the flying picture waits for. */
    val videosDrawn = remember { mutableStateMapOf<Int, Unit>() }
    /** The checkerboard each page's picture lies on: on the light one, the viewer's chrome is light. */
    val checkers = remember { mutableStateMapOf<Int, Checker>() }
    var markup by remember { mutableStateOf<MarkupSession?>(null) }
    /** The image before the marks of a composer attachment marked up again, shown in its place. */
    var original by remember { mutableStateOf<ImageBitmap?>(null) }
    var discarding by remember { mutableStateOf(false) }
    var markupFailed by remember { mutableStateOf(false) }
    val item = viewing.item
    val safeDrawing = WindowInsets.safeDrawing
    val layoutDirection = LocalLayoutDirection.current
    val latest by rememberUpdatedState(viewing)
    /** The place of the page shown, which what is kept of each page goes by. */
    fun shownPlace(): Int = latest.placeAt(pager.currentPage)
    val place = shownPlace()
    // Shown with the other buttons; marking up starts once the page has its picture.
    val markable = item?.video == false && files[place] != null
    /** The system's player draws its own controls, so a video keeps the buttons. */
    val buttonsShown = chrome || item?.video == true || markup != null
    /** Hidden with a tap, the buttons slide away; pulled or closing, they only fade. They come in with the black as the picture flies in. */
    val buttonsOpacity by animateFloatAsState(if (pulled.value == 0f && !closingNow) 1f else 0f, tween(250))
    val lightChrome = item?.video == false && checkers[place] == Checker.Light

    fun endMarkup() {
        markup?.close()
        markup = null
        original = null
    }

    fun startMarkup() {
        if (item == null) return
        val file = files[place] ?: return
        val picture = pictures[place] ?: return
        markupFailed = false
        val saved = item.attachment?.let { id -> store.attachments.firstOrNull { it.id == id }?.markup }
        if (saved == null) {
            markup = MarkupSession.open(file, item.name, item.attachment, picture.width, picture.height, null)
            return
        }
        scope.launch {
            val before = withContext(Dispatchers.IO) { Pictures.decode(saved.original, 6144)?.asImageBitmap() } ?: return@launch
            if (viewing.item != item) return@launch
            original = before
            markup = MarkupSession.open(saved.original, saved.name, item.attachment, before.width, before.height, saved)
        }
    }

    fun cancelMarkup() {
        val session = markup ?: return
        if (session.changed) discarding = true else endMarkup()
    }

    fun finishMarkup() {
        val session = markup ?: return
        if (session.finishing || (!session.changed && session.attachment != null)) return
        markupFailed = false
        scope.launch {
            val result = session.finish(MarkupSession.folder)
            if (result == null) {
                markupFailed = true
                return@launch
            }
            store.attachMarkup(result, session.attachment)
            endMarkup()
            store.uncoverThread()
        }
    }

    val open by rememberUpdatedState(markup)
    DisposableEffect(Unit) {
        onDispose {
            open?.close()
            MarkupSession.read(null)
        }
    }
    val shownFile = files[place]
    LaunchedEffect(shownFile, item?.video) { MarkupSession.read(shownFile.takeUnless { item?.video == true }) }
    SideEffect {
        DemoHooks.markup = { step -> drive(step, markup, ::startMarkup, ::cancelMarkup, ::finishMarkup) }
    }
    DisposableEffect(Unit) {
        onDispose { DemoHooks.markup = null }
    }
    BackHandler(markup != null) {
        val session = markup ?: return@BackHandler
        if (session.selected != null) session.deselect() else cancelMarkup()
    }
    // The file is fetched with the viewer, not with its page, so that copy and share are there as it opens.
    LaunchedEffect(place, viewing.itemAt(place)) {
        if (files[place] != null) return@LaunchedEffect
        val file = when (val source = viewing.itemAt(place)?.source ?: return@LaunchedEffect) {
            is ViewedMedia.Source.LocalFile -> source.file
            is ViewedMedia.Source.Media -> store.mediaFile(source.id)
        }
        if (file != null && files[place] == null) files[place] = file
    }
    /** The place swiped to before it was loaded, which is gone to once it is. */
    var awaited by remember { mutableStateOf<Int?>(null) }
    LaunchedEffect(pager.settledPage) {
        awaited = latest.placeAt(pager.settledPage).takeIf { it !in latest.loaded }
        if (pager.settledPage != latest.position) store.viewNext(pager.settledPage - latest.position)
    }
    LaunchedEffect(viewing.loaded) {
        val to = awaited?.takeIf { it in viewing.loaded } ?: return@LaunchedEffect
        awaited = null
        store.viewNext(viewing.positionOf(to) - viewing.position)
    }
    LaunchedEffect(viewing.index) {
        if (pager.currentPage != viewing.position) pager.scrollToPage(viewing.position)
    }
    LaunchedEffect(copied) {
        if (!copied) return@LaunchedEffect
        delay(1200)
        copied = false
    }
    // Hiding the status bar moves the thread under the viewer, so it only goes with a tap, not as
    // the viewer opens, is pulled or closes.
    StatusBarShown(buttonsShown || closingNow, dark = !lightChrome)
    val window = (LocalView.current.parent as? DialogWindowProvider)?.window
    SideEffect {
        window?.setWindowAnimations(0)
        window?.setDimAmount(0f)
    }

    LaunchedEffect(Unit) {
        val screen = snapshotFlow { area }.first { it.width > 0f }
        val source = item?.let { MediaSources.source(it, screen) }
        if (item == null || source == null) {
            pagesMade = true
            coroutineScope {
                launch { black.animateTo(1f, tween(Viewer.FADE_IN)) }
                pages.animateTo(1f, tween(Viewer.FADE_IN))
            }
            return@LaunchedEffect
        }
        val to = if (item.video) {
            val safe = Rect(
                safeDrawing.getLeft(density, layoutDirection).toFloat(), safeDrawing.getTop(density).toFloat(),
                safeDrawing.getRight(density, layoutDirection).toFloat(), safeDrawing.getBottom(density).toFloat(),
            )
            videoFrame(item, source.picture, screen, safe, with(density) { Viewer.videoRoom.toPx() })
        } else {
            shownFrame(store.sized(item), source.picture, screen, density.density, store.svgSize(item))
        }
        val flying = Flight(source.picture, source.frame, to, source.radius, 0f)
        flight = flying
        boards.snapTo(0f)
        // The window's first frames take long to make; the thumbnail hides and the picture starts
        // moving once they are drawn, so that the thumbnail never blinks.
        repeat(2) { withFrameNanos {} }
        MediaSources.hidden[source.key] = Unit
        coroutineScope {
            launch { black.animateTo(1f, tween(Viewer.FADE_IN)) }
            flying.progress.animateTo(1f, Viewer.flight)
        }
        pagesMade = true
        // A player only draws once it shows: the picture, landed on it, covers it until then.
        if (item.video) pages.snapTo(1f)
        withTimeoutOrNull(1000) {
            snapshotFlow { if (item.video) shownPlace() in videosDrawn else frames[shownPlace()] != null }.first { it }
            // The player lays the video out to its size a frame after it draws it.
            if (item.video) repeat(2) { withFrameNanos {} }
        }
        val shown = frames[shownPlace()]?.translate(screen.topLeft)
        if (shown != null && (abs(shown.left - flying.to.left) > 1f || abs(shown.width - flying.to.width) > 1f || abs(shown.top - flying.to.top) > 1f)) {
            val settling = Flight(source.picture, flying.to, shown, 0f, 0f)
            flight = settling
            settling.progress.animateTo(1f, tween(150))
        }
        pages.snapTo(1f)
        flight = null
        MediaSources.hidden.remove(source.key)
        boards.animateTo(1f, tween(200))
    }
    LaunchedEffect(closingNow) {
        if (!closingNow) return@LaunchedEffect
        boardOnBlack = max(boardOnBlack, boards.value)
        boards.snapTo(0f)
        val screen = area
        val shown = item
        val picture = pictures[shownPlace()]
        val source = shown?.let { MediaSources.source(it, screen) }
        flight = null
        pages.snapTo(1f)
        if (shown == null || source == null || picture == null || shown.video) {
            val away = if (pulled.value < 0f) -screen.height else screen.height
            coroutineScope {
                launch { black.animateTo(0f, tween(Viewer.FADE_OUT, easing = LinearEasing)) }
                pulled.animateTo(away, tween(Viewer.FADE_OUT, easing = LinearEasing))
            }
            onClosed()
            return@LaunchedEffect
        }
        MediaSources.hidden[source.key] = Unit
        // From where the page draws the picture, as far as a pull has moved and shrunk it.
        val scale = pulledScale(pulled.value, screen.height)
        val center = screen.center
        val from = (frames[shownPlace()]?.translate(screen.topLeft) ?: shownFrame(shown, picture, screen, density.density, null)).let {
            Rect(
                center.x + (it.left - center.x) * scale, center.y + (it.top - center.y) * scale + pulled.value,
                center.x + (it.right - center.x) * scale, center.y + (it.bottom - center.y) * scale + pulled.value,
            )
        }
        // The thumbnail's own picture, which lands on exactly what the thumbnail shows.
        val flying = Flight(source.picture, from, source.frame, 0f, source.radius)
        flight = flying
        pages.snapTo(0f)
        coroutineScope {
            launch { black.animateTo(0f, tween(Viewer.FADE_OUT, easing = LinearEasing)) }
            flying.progress.animateTo(1f, Viewer.flight)
        }
        MediaSources.hidden.remove(source.key)
        // The thumbnail is drawn again before the viewer's window goes, so that it never blinks.
        repeat(2) { withFrameNanos {} }
        onClosed()
    }

    val fling = with(density) { Viewer.closeSpeed.toPx() }
    var pulledFrom by remember { mutableStateOf<String?>(null) }
    // Moved at once, so that a move still on its way never stops the picture springing back.
    val pull = rememberDraggableState { delta -> scope.launch(start = CoroutineStart.UNDISPATCHED) { pulled.snapTo(pulled.value + delta) } }
    val height = area.height.coerceAtLeast(1f)
    val faded = ((abs(pulled.value) / height - Viewer.FADE_START) / Viewer.FADE_LENGTH).coerceIn(0f, 1f)
    Box(
        Modifier
            .fillMaxSize()
            .onGloballyPositioned { area = Rect(it.positionOnScreen(), it.size.toSize()) }
            .draggable(
                pull, Orientation.Vertical, enabled = !zoomed && markup == null && pages.value == 1f && !closingNow,
                onDragStarted = {
                    pulledFrom = item?.let { MediaSources.source(it, area) }?.key
                    pulledFrom?.let { MediaSources.hidden[it] = Unit }
                    boardOnBlack = boards.value
                    launch { boards.snapTo(0f) }
                },
                onDragStopped = { velocity ->
                    if (abs(pulled.value) > height * Viewer.CLOSE_DISTANCE || abs(velocity) > fling) {
                        leaving = true
                        store.closeViewer()
                        return@draggable
                    }
                    pulled.animateTo(0f, Viewer.flight)
                    boards.snapTo(boardOnBlack)
                    boardOnBlack = 0f
                    pulledFrom?.let { MediaSources.hidden.remove(it) }
                },
            ),
    ) {
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = black.value * (1 - faded) }.background(palette.overlay)) {
            val board = checkers[shownPlace()]?.takeIf { boardOnBlack > 0f }
            if (board != null) {
                val squares = board.brush(palette, with(density) { Checker.square.roundToPx() }.coerceAtLeast(1))
                Canvas(Modifier.fillMaxSize()) { drawRect(squares, alpha = boardOnBlack) }
            }
        }
        if (pagesMade) HorizontalPager(
            pager,
            Modifier.fillMaxSize().graphicsLayer {
                alpha = pages.value
                val scale = pulledScale(pulled.value, height)
                scaleX = scale
                scaleY = scale
                translationY = pulled.value
            },
            userScrollEnabled = !zoomed && markup == null,
            key = { position -> viewing.placeAt(position).let { "$it ${viewing.itemAt(it)?.sourceKey}" } },
        ) { position ->
            val current = position == pager.currentPage
            val shown = viewing.placeAt(position)
            val media = viewing.itemAt(shown)
            if (media == null) return@HorizontalPager WaitingPage { chrome = !chrome }
            MediaPage(
                media,
                shown = current,
                markup = markup.takeIf { current },
                original = original.takeIf { current },
                controls = Viewer.markupControls.takeIf { current && markup != null },
                onZoom = { zoomed = it },
                onFile = { files[shown] = it },
                onPicture = { pictures[shown] = it },
                onFrame = { frames[shown] = it },
                onVideoDrawn = { videosDrawn[shown] = Unit },
                boards = { boards.value },
                onChecker = { checker -> if (checker == null) checkers.remove(shown) else checkers[shown] = checker },
                tapped = { chrome = !chrome },
            )
        }
        ViewerChrome(dark = !lightChrome) {
            val chromePalette = LocalPalette.current
            AnimatedVisibility(
                buttonsShown, Modifier.align(Alignment.TopCenter).graphicsLayer { alpha = min(buttonsOpacity, black.value) },
                enter = fadeIn(Viewer.fadeIn) + slideInVertically(Viewer.slide) { -it },
                exit = fadeOut(Viewer.fadeOut) + slideOutVertically(Viewer.slide) { -it },
            ) {
                Box(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing).padding(start = 16.dp, end = 16.dp, top = Viewer.barGap)) {
                    val session = markup
                    if (session == null) {
                        Column(
                            Modifier
                                .align(Alignment.Center)
                                .padding(horizontal = GlassButton.side + 8.dp)
                                .height(GlassButton.side)
                                .glassButton(CircleShape)
                                .padding(horizontal = 16.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                        ) {
                            item?.let { Text(it.name, size = TextSize.Sm, weight = FontWeight.SemiBold, color = chromePalette.foreground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis) }
                            if (viewing.count > 1) {
                                Text("${viewing.index + 1} of ${viewing.count}", size = TextSize.Xs, color = chromePalette.mutedForeground)
                            }
                        }
                        GlassButton(Symbol.X, "Close", onClick = { store.closeViewer() }, symbolSize = IconSize.Xl)
                        item?.takeIf { it.shownIn != null }?.let { MoreMenu(it, Modifier.align(Alignment.CenterEnd)) }
                    } else {
                        GlassButton(Symbol.X, "Cancel", onClick = { cancelMarkup() }, symbolSize = IconSize.Xl)
                        ActionButton(
                            if (session.attachment == null) "Add to Message" else "Done",
                            modifier = Modifier.align(Alignment.CenterEnd),
                            variant = ButtonVariant.Primary,
                            size = ControlSize.Large,
                            pending = session.finishing,
                            round = true,
                            disabled = !session.changed && session.attachment != null,
                        ) { finishMarkup() }
                    }
                }
            }
            val file = files[place]
            AnimatedVisibility(
                buttonsShown && file != null && markup == null, Modifier.align(Alignment.BottomEnd).graphicsLayer { alpha = min(buttonsOpacity, black.value) },
                enter = fadeIn(Viewer.fadeIn) + slideInVertically(Viewer.slide) { it },
                exit = fadeOut(Viewer.fadeOut) + slideOutVertically(Viewer.slide) { it },
            ) {
                val shown = file ?: return@AnimatedVisibility
                val viewed = item ?: return@AnimatedVisibility
                Row(
                    Modifier
                        .windowInsetsPadding(WindowInsets.safeDrawing)
                        .padding(end = 16.dp, bottom = Viewer.barGap)
                        .glassButton(CircleShape)
                        .padding(horizontal = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(0.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (markable) GlassButton(Symbol.PencilLine, "Mark up", onClick = { startMarkup() }, symbolSize = IconSize.Xl, bare = true)
                    GlassButton(if (copied) Symbol.Check else Symbol.Copy, if (viewed.video) "Copy video" else "Copy image", onClick = {
                        MediaFiles.copy(shown, viewed.name)
                        copied = true
                    }, symbolSize = IconSize.Xl, bare = true)
                    GlassButton(Symbol.Share, "Share", onClick = { MediaFiles.share(shown, viewed.name) }, symbolSize = IconSize.Xl, bare = true)
                }
            }
            AnimatedVisibility(
                markup != null, Modifier.align(Alignment.BottomCenter),
                enter = fadeIn(tween(250)) + slideInVertically(spring()) { it },
                exit = fadeOut(tween(250)) + slideOutVertically(spring()) { it },
            ) {
                val session = markup ?: return@AnimatedVisibility
                Column(
                    Modifier
                        .windowInsetsPadding(WindowInsets.safeDrawing)
                        .padding(start = 16.dp, end = 16.dp, bottom = Viewer.barGap)
                        .widthIn(max = Viewer.markupWidth),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    if (markupFailed) {
                        Text(
                            "This image couldn't be marked up.",
                            Modifier.background(chromePalette.popover, CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
                            size = TextSize.Sm, color = chromePalette.foreground,
                        )
                    }
                    MarkupBar(session)
                }
            }
        }
        flight?.let { FlightPicture(it, area) }
        Asking(if (discarding) Unit else null, { discarding = false }) {
            Confirmation(
                "Discard Your Marks?", "The image stays as it was.",
                listOf(Answer("Discard", ButtonVariant.Danger) { endMarkup() }),
            )
        }
    }
}

/** The image's file, which its row has already fetched. */
private suspend fun AppStore.fetchedFile(item: ViewedMedia): File? = when (val source = item.source) {
    is ViewedMedia.Source.LocalFile -> source.file
    is ViewedMedia.Source.Media -> withTimeoutOrNull(100) { mediaFile(source.id) }
}

/** The image with its size in pixels, read from its file when its row wasn't told it. */
private suspend fun AppStore.sized(item: ViewedMedia): ViewedMedia {
    if (item.pixels != null || item.name.endsWith(".svg", ignoreCase = true)) return item
    val file = fetchedFile(item) ?: return item
    return item.copy(pixels = withContext(Dispatchers.IO) { Pictures.pixels(file) })
}

/** An SVG's own size, as the viewer's page reads it from its file. */
private suspend fun AppStore.svgSize(item: ViewedMedia): Pair<Float, Float>? {
    if (!item.name.endsWith(".svg", ignoreCase = true)) return null
    val file = fetchedFile(item) ?: return null
    if (!file.extension.equals("svg", ignoreCase = true)) return null
    return withContext(Dispatchers.IO) { runCatching { Pictures.svgSize(file.readText()) }.getOrNull() }
}

/** How large the picture is for a pull `pulled` pixels long on a screen `height` pixels tall. */
private fun pulledScale(pulled: Float, height: Float): Float = max(0.5f, 1 - abs(pulled) / height * Viewer.SHRINK)

/** What else can be done with an image or a video of the open thread. */
@Composable
private fun MoreMenu(item: ViewedMedia, modifier: Modifier) {
    val store = LocalStore.current
    val menu = rememberMenuState()
    Box(modifier) {
        GlassButton(Symbol.Ellipsis, "More", onClick = { menu.open() }, symbolSize = IconSize.Xl)
        MenuPopup(menu) {
            item("Show in Chat", Symbol.MessageSquareText) { store.showInChat(item) }
            val source = item.source as? ViewedMedia.Source.Media ?: return@MenuPopup
            item("Add to Message", Symbol.Paperclip) { store.addToMessage(source.id, item.name) }
        }
    }
}

/** A step of the demo driver, as DemoDriverIOS's: `start`, `tool <tool>`, `ink <ink>`, `draw x y x y…` in shares of the image, `note <text>`, `keep`, `done` or `cancel`. */
private fun drive(step: String, session: MarkupSession?, start: () -> Unit, cancel: () -> Unit, finish: () -> Unit) {
    val words = step.split(' ')
    val rest = words.drop(1).joinToString(" ")
    when (words.first()) {
        "start" -> start()
        "tool" -> session?.pick(MarkupTool.entries.firstOrNull { it.key == rest } ?: MarkupTool.Pen)
        "ink" -> session?.pick(rest)
        "draw" -> {
            val markup = session ?: return
            val values = words.drop(1).mapNotNull { it.toFloatOrNull() }
            val points = values.chunked(2).filter { it.size == 2 }.map { (x, y) -> x * markup.width to y * markup.height }
            val first = points.firstOrNull() ?: return
            val last = points.last()
            markup.down(first.first, first.second, 8f)
            points.drop(1).forEach { (x, y) -> markup.drag(x, y) }
            markup.up(last.first, last.second)
        }
        "note" -> session?.note = rest
        "keep" -> session?.deselect()
        "done" -> finish()
        "cancel" -> cancel()
    }
}

/** Hides the status bar with the buttons, as the viewer's window is its own; its icons are light over a `dark` backdrop. */
@Composable
private fun StatusBarShown(shown: Boolean, dark: Boolean) {
    val view = LocalView.current
    DisposableEffect(shown, dark) {
        val window = (view.parent as? DialogWindowProvider)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        bars?.isAppearanceLightStatusBars = !dark
        if (shown) bars?.show(WindowInsetsCompat.Type.statusBars()) else bars?.hide(WindowInsetsCompat.Type.statusBars())
        onDispose {}
    }
}

/** The viewer's title and buttons, in the dark appearance, or the light one over the light checkerboard. */
@Composable
private fun ViewerChrome(dark: Boolean, content: @Composable () -> Unit) {
    val palette = if (dark) Palette.dark else Palette.light
    CompositionLocalProvider(LocalPalette provides palette, LocalDark provides dark, LocalForeground provides palette.foreground, content = content)
}

private sealed interface Loaded {
    /**
     * `ink`: how light what its see-through parts draw is, for the checkerboard behind it. `svgSize`:
     * an SVG's own size in dp, which is its actual size; it is drawn far larger, to stay sharp zoomed.
     */
    class Picture(val image: ImageBitmap, val ink: Double?, val svgSize: Pair<Float, Float>? = null) : Loaded
    class Video(val file: File) : Loaded
    /** A video the player can't play. */
    class Other(val file: File) : Loaded
}

/** What the viewer's own sharp copy of an image is kept under. */
private fun sharpKey(item: ViewedMedia): String = when (val source = item.source) {
    is ViewedMedia.Source.Media -> "view:${source.id}"
    is ViewedMedia.Source.LocalFile -> "view:${source.file.path}"
}

/** The picture kept under `key`, with what was learned of it. */
private fun keptPicture(key: String): Loaded.Picture? {
    val image = PictureCache.cached(key) ?: return null
    return Loaded.Picture(image, PictureCache.ink(key), PictureCache.svgSize(key))
}

/**
 * The picture shown at once: the sharp copy decoded before, or else the largest a row, a tile or a
 * square decoded, which is shown as large as the image is when its size is known.
 */
private fun firstPicture(item: ViewedMedia): Loaded.Picture? {
    if (item.video) return null
    keptPicture(sharpKey(item))?.let { return it }
    val id = (item.source as? ViewedMedia.Source.Media)?.id ?: return null
    if (item.pixels == null) return keptPicture(id)
    return PictureCache.largest(id)?.let(::keptPicture)
}

/** One image or video of the viewer, fetched when it is the one shown or next to it. An image marked up shows `original` in its place when it has one. */
@Composable
private fun MediaPage(
    item: ViewedMedia,
    shown: Boolean,
    markup: MarkupSession?,
    original: ImageBitmap?,
    /** The room the viewer's buttons take over it, which the picture keeps clear of. */
    controls: PaddingValues?,
    onZoom: (Boolean) -> Unit,
    onFile: (File) -> Unit,
    onPicture: (ImageBitmap) -> Unit,
    /** Called with where the picture is on the page, in pixels. */
    onFrame: (Rect) -> Unit,
    /** Called once its video has drawn its first frame. */
    onVideoDrawn: () -> Unit,
    /** How much of the checkerboard behind a see-through picture is drawn. */
    boards: () -> Float,
    /** Called with the checkerboard the picture lies on, or nothing. */
    onChecker: (Checker?) -> Unit,
    tapped: () -> Unit,
) {
    val store = LocalStore.current
    // A picture already decoded is shown at once, at the image's size and on its board, until the sharp copy is.
    var loaded by remember(item) { mutableStateOf<Loaded?>(firstPicture(item)) }
    val palette = LocalPalette.current
    val checker = (loaded as? Loaded.Picture)?.ink?.let { PictureCache.checker(it, palette) }
    LaunchedEffect(checker) { onChecker(checker) }
    var failure by remember(item) { mutableStateOf<String?>(null) }
    var attempt by remember(item) { mutableIntStateOf(0) }
    LaunchedEffect(store.connections) {
        if (failure != null) attempt += 1
    }
    LaunchedEffect(item, attempt) {
        failure = null
        (loaded as? Loaded.Picture)?.image?.let(onPicture)
        val file = when (val source = item.source) {
            is ViewedMedia.Source.LocalFile -> source.file
            is ViewedMedia.Source.Media -> {
                val fetched = store.fetchedMedia(source.id)
                fetched.getOrNull() ?: run {
                    failure = fetched.whyNot()
                    return@LaunchedEffect
                }
            }
        }
        onFile(file)
        if (item.video) {
            loaded = Loaded.Video(file)
            return@LaunchedEffect
        }
        val key = sharpKey(item)
        val picture = keptPicture(key)
            ?: PictureCache.decode(file, key, 6144)?.let { Loaded.Picture(it, PictureCache.ink(key), PictureCache.svgSize(key)) }
        if (picture != null) loaded = picture
        failure = if (picture == null) "This image couldn't be shown." else null
        picture?.image?.let(onPicture)
    }
    val tapping = Modifier.fillMaxSize().pointerInput(tapped) { detectTapGestures(onTap = { tapped() }) }
    when (val shownNow = loaded) {
        is Loaded.Picture -> {
            val (svgSize, pixels) = if (original == null) shownNow.svgSize to item.pixels else null to null
            ZoomableImage(original ?: shownNow.image, svgSize, pixels, item.drawnSize, checker, markup, controls, onZoom, onFrame, boards, tapped)
        }
        is Loaded.Video -> VideoPlayer(
            shownNow.file, playing = shown, Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(vertical = Viewer.videoRoom),
            drawn = onVideoDrawn,
        ) {
            loaded = Loaded.Other(shownNow.file)
        }
        is Loaded.Other -> Column(
            tapping,
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        ) {
            Text("This video can't be played here.", size = TextSize.Sm, color = OverPicture.foreground)
            ActionButton("Open in Another App", variant = ButtonVariant.Primary, size = ControlSize.Large) { MediaFiles.open(shownNow.file, item.name) }
        }
        null -> Box(tapping.padding(horizontal = 48.dp), contentAlignment = Alignment.Center) {
            val id = (item.source as? ViewedMedia.Source.Media)?.id
            val fraction = id?.let { store.mediaProgress[it] }
            val why = failure
            when {
                why != null -> Text(why, size = TextSize.Sm, color = OverPicture.mutedForeground, align = TextAlign.Center)
                fraction != null -> Text(
                    "Downloading ${item.name} · ${(fraction * 100).toInt()}%",
                    style = app.motile.theme.Theme.uiDigits(TextSize.Sm), color = OverPicture.mutedForeground, align = TextAlign.Center,
                )
                else -> Spinner(ControlSize.Large.symbol, color = OverPicture.mutedForeground)
            }
        }
    }
}

/** A place whose image or video is still on its way. */
@Composable
private fun WaitingPage(tapped: () -> Unit) {
    Box(Modifier.fillMaxSize().pointerInput(tapped) { detectTapGestures(onTap = { tapped() }) }, contentAlignment = Alignment.Center) {
        Spinner(ControlSize.Large.symbol, color = OverPicture.mutedForeground)
    }
}

/** What covers the edges of the screen, in pixels. */
private data class Edges(val left: Float = 0f, val top: Float = 0f, val right: Float = 0f, val bottom: Float = 0f)

/** What the viewer's `controls` and the system's bars or the keyboard cover; nothing without controls. */
@kotlin.OptIn(ExperimentalLayoutApi::class)
@Composable
private fun covered(controls: PaddingValues?): Edges {
    controls ?: return Edges()
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val bars = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    val keyboard = WindowInsets.imeAnimationTarget.getBottom(density)
    return with(density) {
        Edges(
            bars.getLeft(density, direction) + controls.calculateLeftPadding(direction).toPx(),
            bars.getTop(density) + controls.calculateTopPadding().toPx(),
            bars.getRight(density, direction) + controls.calculateRightPadding(direction).toPx(),
            max(bars.getBottom(density), keyboard) + controls.calculateBottomPadding().toPx(),
        )
    }
}

/**
 * Where a picture sits on the screen: `zoom` screen pixels to one of its own, and `origin` its top
 * left corner. It fits in what `clear` leaves, in the middle while it is smaller, and a larger one
 * moves out from under what covers the edges.
 */
private class Framing {
    private var width by mutableIntStateOf(1)
    private var height by mutableIntStateOf(1)
    private var size by mutableStateOf(IntSize.Zero)
    private var clear by mutableStateOf(Edges())
    var zoom by mutableFloatStateOf(0f)
        private set
    var origin by mutableStateOf(Offset.Zero)
        private set
    private var gliding: Job? = null
    /** How far past its top and bottom a zoomed picture moves, in pixels, so both can be brought clear of the buttons. */
    var edgeRoom = Edges()

    /** The zoom the picture is at its actual size at: 1 but for an SVG, drawn larger than its own size. */
    private var actual by mutableFloatStateOf(1f)
    /** The most a picture is enlarged to fit, as a multiple of its actual size. */
    private var largest by mutableFloatStateOf(LARGEST_FIT)

    /** Enlarges a small picture to `largest` times its actual size at most. */
    val fit: Float
        get() {
            if (size.width == 0 || size.height == 0) return 1f
            val across = (size.width - clear.left - clear.right) / width
            val down = (size.height - clear.top - clear.bottom) / height
            return minOf(largest * actual, across, down).coerceAtLeast(0.0001f)
        }
    val fitted: Boolean get() = abs(zoom - fit) < 0.001f
    /** Where the picture is on the screen, in pixels. */
    val shown: Rect get() = Rect(origin, Size(width * zoom, height * zoom))
    val zoomed: Boolean get() = zoom > fit + 0.001f
    /** An image enlarged to fit can still be shown at its real size. */
    private val smallest: Float get() = min(fit, actual)

    /** Shows the picture; a sharper copy of the one shown takes its place where it is, as large on screen. */
    fun show(image: ImageBitmap, actual: Float, largest: Float) {
        if (image.width == width && image.height == height && actual == this.actual && largest == this.largest && zoom > 0f) return
        val sameShape = abs(image.width.toFloat() / image.height - width.toFloat() / height) < 0.01f
        val sameSize = abs(actual * image.width / (this.actual * width) - 1f) < 0.01f
        val copy = zoom > 0f && sameShape && sameSize
        val scale = width.toFloat() / image.width
        width = image.width
        height = image.height
        this.actual = actual
        this.largest = largest
        if (copy) {
            zoom *= scale
            return
        }
        settle(reset = true)
    }

    fun resize(new: IntSize) {
        val reset = fitted
        size = new
        settle(reset)
    }

    /** Zooms around a point of the screen, and moves by `pan`. */
    fun zoom(to: Float, around: Offset, pan: Offset = Offset.Zero) {
        stop()
        val next = to.coerceIn(smallest, fit * 8)
        origin = placed(around - (around - origin) * (next / zoom) + pan, next)
        zoom = next
    }

    /** A point of the screen, in the picture's pixels. */
    fun pixel(at: Offset): Offset = (at - origin) / zoom

    fun stop() {
        gliding?.cancel()
    }

    /** Takes what covers the edges now, fits it again if it was fitted, and keeps `rows` of the picture in sight. */
    fun keepClear(scope: CoroutineScope, edges: Edges, rows: ClosedFloatingPointRange<Float>?, margin: Float) {
        if (edges == clear) return
        val wasFitted = fitted
        clear = edges
        if (size == IntSize.Zero || zoom == 0f) return
        val next = if (wasFitted || zoom < smallest) fit else zoom
        glide(scope, next, showing(rows, margin, next))
    }

    /** Moves the picture just enough for its `rows`, `margin` screen pixels around them, to be clear of what covers the edges. */
    fun bringIntoSight(scope: CoroutineScope, rows: ClosedFloatingPointRange<Float>?, margin: Float) {
        if (rows == null || zoom == 0f) return
        glide(scope, zoom, showing(rows, margin, zoom))
    }

    private fun settle(reset: Boolean) {
        if (size == IntSize.Zero) return
        zoom = if (reset || zoom < smallest) fit else zoom
        origin = placed(origin, zoom)
    }

    private fun showing(rows: ClosedFloatingPointRange<Float>?, margin: Float, zoom: Float): Offset {
        val at = placed(origin, zoom)
        rows ?: return at
        val top = at.y + rows.start * zoom - margin
        val bottom = at.y + rows.endInclusive * zoom + margin
        val lowest = size.height - clear.bottom
        val y = when {
            bottom > lowest -> at.y - (bottom - lowest)
            top < clear.top -> at.y + clear.top - top
            else -> at.y
        }
        return placed(Offset(at.x, y), zoom)
    }

    /** Centres a picture smaller than the screen; one zoomed past fitting moves `edgeRoom` past its edges. */
    private fun placed(at: Offset, zoom: Float): Offset {
        val past = if (zoom > fit + 0.001f) edgeRoom else Edges()
        fun axis(at: Float, start: Float, end: Float, length: Float, pastStart: Float, pastEnd: Float): Float {
            val centred = (end - start - length) / 2
            return at.coerceIn(end - length - max(centred, pastEnd), start + max(centred, pastStart))
        }
        return Offset(
            axis(at.x, clear.left, size.width - clear.right, width * zoom, past.left, past.right),
            axis(at.y, clear.top, size.height - clear.bottom, height * zoom, past.top, past.bottom),
        )
    }

    private fun glide(scope: CoroutineScope, toZoom: Float, toOrigin: Offset) {
        stop()
        val fromZoom = zoom
        val fromOrigin = origin
        if (fromZoom == toZoom && fromOrigin == toOrigin) return
        gliding = scope.launch {
            animate(0f, 1f, animationSpec = tween(300)) { t, _ ->
                zoom = lerp(fromZoom, toZoom, t)
                origin = lerp(fromOrigin, toOrigin, t)
            }
        }
    }

    companion object {
        /** A small picture is enlarged to fit, up to twice its size. */
        const val LARGEST_FIT = 2f

        /** An SVG opens at the size its row showed it at, `drawn`, and no larger, however small its own size. */
        fun largestFit(svgSize: Pair<Float, Float>?, drawn: Pair<Float, Float>?): Float {
            if (svgSize == null || drawn == null || svgSize.first <= 0f) return LARGEST_FIT
            return max(1f, drawn.first / svgSize.first)
        }
    }
}

/**
 * An image that fits the screen until it is zoomed, by pinching or a double tap. Zoomed, it is moved
 * by dragging. While it is marked up one finger draws the marks, painted over it, and two move and
 * zoom it. It fits between the `controls` over it and keeps the pin whose note is written in sight.
 */
@Composable
private fun ZoomableImage(image: ImageBitmap, svgSize: Pair<Float, Float>?, pixels: Pair<Float, Float>?, drawnSize: Pair<Float, Float>?, checker: Checker?, markup: MarkupSession?, controls: PaddingValues?, onZoom: (Boolean) -> Unit, onFrame: (Rect) -> Unit, boards: () -> Float, tapped: () -> Unit) {
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val framing = remember { Framing() }
    val clear = covered(controls)
    // Its actual size on screen, whatever the size of the copy shown: an SVG's own, or else the image's pixels.
    val actualWidth = svgSize?.let { it.first * density.density } ?: pixels?.first ?: image.width.toFloat()
    val actual = actualWidth / image.width
    val safe = WindowInsets.safeDrawing
    val edgeRoom = with(density) {
        val gap = Viewer.edgeGap.toPx()
        val buttons = (GlassButton.side + Viewer.barGap).toPx()
        Edges(top = safe.getTop(density) + buttons + gap, bottom = safe.getBottom(density) + buttons + gap)
    }
    SideEffect {
        framing.edgeRoom = edgeRoom
        framing.show(image, actual, Framing.largestFit(svgSize, drawnSize))
    }
    /** The selected pin's rows of the image, with its radius. */
    fun pinRows(): ClosedFloatingPointRange<Float>? {
        val session = markup ?: return null
        val pin = session.selectedPin ?: return null
        val share = image.height / session.height
        return (pin.y - pin.radius) * share..(pin.y + pin.radius) * share
    }
    val pinMargin = with(density) { Viewer.pinMargin.toPx() }
    LaunchedEffect(clear) { framing.keepClear(scope, clear, pinRows(), pinMargin) }
    LaunchedEffect(markup?.selected) { framing.bringIntoSight(scope, pinRows(), pinMargin) }
    LaunchedEffect(framing) { snapshotFlow { framing.zoomed }.collect(onZoom) }
    LaunchedEffect(framing) { snapshotFlow { framing.shown }.collect { if (it.width > 0f) onFrame(it) } }
    fun pinched(event: PointerEvent) {
        // As the last finger lifts no finger is down, and the centroid is unspecified.
        val centroid = event.calculateCentroid(useCurrent = true)
        if (!centroid.isSpecified) return
        framing.zoom(framing.zoom * event.calculateZoom(), centroid, event.calculatePan())
        event.changes.forEach { if (it.positionChanged()) it.consume() }
    }
    val gestures = if (markup == null) {
        Modifier
            .pointerInput(image) {
                detectQuickTaps(
                    onTap = tapped,
                    onDoubleTap = { point -> framing.zoom(if (framing.fitted) framing.fit * 2.5f else framing.fit, point) },
                )
            }
            .pointerInput(image) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    framing.stop()
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.count { it.pressed } >= 2 || framing.zoomed) pinched(event)
                    } while (event.changes.any { it.pressed })
                }
            }
    } else {
        Modifier.pointerInput(image, markup) {
            awaitEachGesture {
                val first = awaitFirstDown(requireUnconsumed = false)
                framing.stop()
                val slop = Viewer.markupSlop.toPx() / framing.zoom
                var last = first.position
                var drawing = false
                var zooming = false
                do {
                    val event = awaitPointerEvent()
                    if (!zooming && event.changes.count { it.pressed } >= 2) {
                        if (drawing) markup.cancel()
                        zooming = true
                    }
                    if (zooming) {
                        pinched(event)
                        continue
                    }
                    val change = event.changes.firstOrNull { it.id == first.id } ?: continue
                    last = change.position
                    change.consume()
                    if (!drawing && (last - first.position).getDistance() <= viewConfiguration.touchSlop) continue
                    if (!drawing) framing.pixel(first.position).let { markup.down(it.x, it.y, slop) }
                    drawing = true
                    framing.pixel(last).let { markup.drag(it.x, it.y) }
                } while (event.changes.any { it.pressed })
                if (zooming) return@awaitEachGesture
                if (!drawing) framing.pixel(first.position).let { markup.down(it.x, it.y, slop) }
                framing.pixel(last).let { markup.up(it.x, it.y) }
            }
        }
    }
    val palette = LocalPalette.current
    val squares = checker?.brush(palette, with(density) { Checker.square.roundToPx() }.coerceAtLeast(1))
    val frame = checker?.frame(palette)
    Box(Modifier.fillMaxSize().onSizeChanged { framing.resize(it) }.then(gestures)) {
        Canvas(Modifier.fillMaxSize()) {
            val zoom = framing.zoom
            if (zoom == 0f) return@Canvas
            // A see-through picture lies on a checkerboard that fills the viewer and stays put while it zooms and pans.
            squares?.let { drawRect(it, alpha = boards()) }
            withTransform({
                translate(framing.origin.x, framing.origin.y)
                scale(zoom, zoom, Offset.Zero)
            }) { drawImage(image) }
            frame ?: return@Canvas
            val line = 1.dp.toPx()
            drawRect(
                frame,
                topLeft = framing.origin - Offset(line / 2, line / 2),
                size = Size(image.width * zoom + line, image.height * zoom + line),
                alpha = boards(),
                style = Stroke(line),
            )
        }
        if (markup != null) MarkupCanvas(markup, image, framing, Modifier.fillMaxSize())
    }
}

/** The marks of an image being marked up, painted from the session's scene over the picture where `framing` puts it. */
/** A tap, told as soon as no other has landed 160 ms after it lifts, as in Telegram's gallery, rather than once the system's double tap timeout has passed. */
private suspend fun PointerInputScope.detectQuickTaps(onTap: () -> Unit, onDoubleTap: (Offset) -> Unit) = awaitEachGesture {
    awaitFirstDown().consume()
    waitForUpOrCancellation()?.consume() ?: return@awaitEachGesture
    val second = withTimeoutOrNull(Viewer.QUICK_TAP_MS) { awaitFirstDown() } ?: return@awaitEachGesture onTap()
    second.consume()
    val up = waitForUpOrCancellation() ?: return@awaitEachGesture
    up.consume()
    onDoubleTap(up.position)
}

@Composable
private fun MarkupCanvas(session: MarkupSession, image: ImageBitmap, framing: Framing, modifier: Modifier) {
    val context = LocalContext.current
    val text = CanvasText.of(context, LocalDensity.current)
    val palette = LocalPalette.current
    val scene = session.scene ?: return
    val painted = remember(scene) { CanvasScene(scene, text) }
    val colors = remember(palette) { SceneColors(palette, dark = true, surface = Surface.Background, current = palette.foreground) }
    Canvas(modifier) {
        val zoom = framing.zoom
        if (zoom == 0f) return@Canvas
        // The painter scales points by the density; the scene is in the image's pixels.
        val across = image.width * zoom / scene.width / density
        val down = image.height * zoom / scene.height / density
        withTransform({
            translate(framing.origin.x, framing.origin.y)
            scale(across, down, Offset.Zero)
        }) { paintScene(painted, colors) }
    }
}

/** The system's player, Media3's, with its controls. It plays while `playing`; `failed` is called when it can't play the file. */
@OptIn(UnstableApi::class)
@Composable
private fun VideoPlayer(file: File, playing: Boolean, modifier: Modifier, drawn: () -> Unit, failed: () -> Unit) {
    val context = LocalContext.current
    val player = remember(file) {
        ExoPlayer.Builder(context).build().apply {
            setMediaItem(MediaItem.fromUri(Uri.fromFile(file)))
            prepare()
        }
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) = failed()
            override fun onRenderedFirstFrame() = drawn()
        }
        player.addListener(listener)
        onDispose {
            player.removeListener(listener)
            player.release()
        }
    }
    LaunchedEffect(player, playing) { player.playWhenReady = playing }
    AndroidView(
        factory = { viewContext ->
            PlayerView(viewContext).apply {
                layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                setShutterBackgroundColor(android.graphics.Color.TRANSPARENT)
                this.player = player
            }
        },
        update = { view -> if (view.player !== player) view.player = player },
        modifier = modifier,
    )
}
