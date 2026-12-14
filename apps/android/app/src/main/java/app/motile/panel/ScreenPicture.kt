package app.motile.panel

import android.content.Context
import android.graphics.SurfaceTexture
import android.os.SystemClock
import android.text.InputType
import android.view.KeyEvent
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.ui.Alignment
import app.motile.core.ScreenID
import app.motile.core.TerminalModel
import app.motile.ui.pressable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import app.motile.LocalStore
import app.motile.core.ScreenFocus
import app.motile.core.ScreenDecoder
import app.motile.core.ScreenKeys
import app.motile.core.ScreenStreams
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.at
import app.motile.theme.symbolSide
import app.motile.ui.drawSymbol
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * The server's screen, decoded into a surface of its own and fitted to the view, used as a trackpad:
 * a finger moves the server's pointer and the zoomed picture along with it near the edges, a tap
 * clicks, a hold right clicks, or drags once the finger moves, two fingers scroll, tap to right
 * click, or pinch to zoom in and move about. The pointer goes where the server says it is while no
 * finger moves it. A mouse points where it is. Once touched, it takes the keys. `controls`: it takes
 * input at all.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ScreenPicture(serverID: String, viewer: Any, screenSize: Size?, control: ScreenControl, controls: Boolean, visible: Boolean) {
    val store = LocalStore.current
    val screen = store.screen
    val palette = LocalPalette.current
    val haptics = LocalHapticFeedback.current
    val pad = remember { Trackpad(screen.pointers) }
    pad.serverID = serverID
    pad.send = { input -> screen.input(serverID, input) }
    pad.screenSize = screenSize
    val takeKeys = rememberUpdatedState { if (controls) screen.keys = viewer }
    val keyboard = remember { mutableStateOf<ScreenKeyboardView?>(null) }
    control.toggleKeyboard = {
        keyboard.value?.let { view ->
            screen.keys = viewer
            view.toggle()
        }
    }
    val held = remember { ScreenHeldKeys() }
    held.mac = store.server(ScreenID.server(serverID))?.platform != "linux"
    var typing by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().clipToBounds()) {
            val density = LocalDensity.current
            val bounds = with(density) { Size(maxWidth.toPx(), maxHeight.toPx()) }
            pad.bounds = bounds
            pad.edgeReach = with(density) { EDGE_REACH.toPx() }
            val focus = screen.focus[serverID]?.takeIf { controls && visible }
            LaunchedEffect(visible, focus, screenSize, bounds) {
                pad.seen(visible)
                if (pad.zoomInOn(focus)) screen.focus.remove(serverID, focus)
            }
            val serverPointer = screen.shown[serverID]?.pointer
            LaunchedEffect(serverPointer) { pad.followServer(serverPointer) }
            val picture = pad.picture
            val zoomed = pad.zoomed
            AndroidView(
                factory = { ScreenTextureView(it) },
                update = { it.serverID = serverID },
                onRelease = { it.serverID = null },
                modifier = Modifier
                    .offset { IntOffset(picture.left.roundToInt(), picture.top.roundToInt()) }
                    .size(with(density) { picture.width.toDp() }, with(density) { picture.height.toDp() })
                    .graphicsLayer {
                        transformOrigin = TransformOrigin(0f, 0f)
                        scaleX = pad.zoom
                        scaleY = pad.zoom
                        translationX = zoomed.left - picture.left
                        translationY = zoomed.top - picture.top
                    },
            )
            if (controls) {
                val side = symbolSide(IconSize.Md)
                val tip = with(density) { side.toPx() * 0.2f }
                val shadow = palette.shadow.at(Opacity.ShadowStrongest)
                Canvas(
                    Modifier
                        .offset {
                            val at = Offset(zoomed.left + pad.pointer.x * zoomed.width - tip, zoomed.top + pad.pointer.y * zoomed.height - tip)
                            IntOffset(at.x.roundToInt(), at.y.roundToInt())
                        }
                        .size(side),
                ) {
                    translate(0f, 1.dp.toPx()) { drawSymbol(Symbol.MousePointer2, size.width, shadow) }
                    drawSymbol(Symbol.MousePointer2, size.width, palette.foreground)
                }
            }
            Box(
                Modifier
                    .fillMaxSize()
                    .pointerInput(controls) {
                        if (!controls) return@pointerInput
                        touches(pad, began = { takeKeys.value() }, held = { haptics.performHapticFeedback(HapticFeedbackType.LongPress) })
                    }
                    .pointerInput(controls) {
                        if (!controls) return@pointerInput
                        mouse(pad, began = { takeKeys.value() })
                    },
            )
            AndroidView(
                factory = { context -> ScreenKeyboardView(context).also { keyboard.value = it } },
                update = { view ->
                    view.send = { input -> screen.input(serverID, input) }
                    view.held = held
                    view.focusChanged = { typing = it }
                },
                modifier = Modifier.size(1.dp),
            )
        }
        if (controls && typing && WindowInsets.isImeVisible) {
            ScreenKeyBar(held, key = { keyboard.value?.tap(it) }, paste = { screen.paste(serverID) }, hide = { keyboard.value?.hide() })
        }
    }
}

/** The modifiers the key bar holds for the next key or character, while they are lit. */
class ScreenHeldKeys {
    var control by mutableStateOf(false)
    var alt by mutableStateOf(false)
    var meta by mutableStateOf(false)

    /** The server is a Mac, whose alt and meta keys are option and command. */
    var mac by mutableStateOf(true)

    /** The codes of the modifiers held, in the order they go down. */
    val codes: List<String>
        get() = listOfNotNull("ControlLeft".takeIf { control }, "AltLeft".takeIf { alt }, "MetaLeft".takeIf { meta })

    fun release() {
        control = false
        alt = false
        meta = false
    }
}

/**
 * The keys a phone's keyboard lacks, over it: escape, tab, the modifiers, which hold for the next key,
 * the arrows, which repeat while held, and paste, in a row that scrolls, and one at the end that puts
 * the keyboard away.
 */
@Composable
private fun ScreenKeyBar(held: ScreenHeldKeys, key: (String) -> Unit, paste: () -> Unit, hide: () -> Unit) {
    Column(Modifier.fillMaxWidth().background(LocalPalette.current.backgroundSecondary)) {
        PanelLine()
        Row(Modifier.fillMaxWidth().height(pressable(40f)), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BarKey("Esc") { key("Escape") }
                BarKey("Tab") { key("Tab") }
                BarKey("Ctrl", selected = held.control) { held.control = !held.control }
                BarKey(if (held.mac) "Opt" else "Alt", selected = held.alt) { held.alt = !held.alt }
                BarKey(if (held.mac) "Cmd" else "Super", selected = held.meta) { held.meta = !held.meta }
                BarKey(icon = Symbol.ArrowLeft, help = "Left", repeats = true) { key("ArrowLeft") }
                BarKey(icon = Symbol.ArrowUp, help = "Up", repeats = true) { key("ArrowUp") }
                BarKey(icon = Symbol.ArrowDown, help = "Down", repeats = true) { key("ArrowDown") }
                BarKey(icon = Symbol.ArrowRight, help = "Right", repeats = true) { key("ArrowRight") }
                BarKey("Paste", press = paste)
            }
            Box(Modifier.padding(horizontal = 4.dp)) { BarKey(icon = Symbol.KeyboardOff, help = "Hide the keyboard", press = hide) }
        }
    }
}

/** Where the server's pointer is and how the picture is zoomed, and what the fingers do to them. */
private class Trackpad(private val pointers: MutableMap<String, Offset>) {
    var serverID = ""
    var send: (Map<String, Any?>) -> Unit = {}
    var screenSize: Size? = null
    var bounds = Size.Zero
    /** How near the view's edges the pointer comes before the zoomed picture moves along with it, in pixels. */
    var edgeReach = 0f
    /** As parts of the screen, from its top left corner. */
    var pointer: Offset
        get() = pointers[serverID] ?: Offset(0.5f, 0.5f)
        set(value) {
            pointers[serverID] = value
        }
    var zoom by mutableFloatStateOf(1f)
    /** The part of the screen in the middle of the view, as parts of it. */
    private var center by mutableStateOf(Offset(0.5f, 0.5f))
    private var buttons = 0
    private var focused: ScreenFocus? = null
    private var wasVisible = false
    /** When a finger last moved the pointer. */
    private var pointedAt = 0L

    /** The screen fitted to the view, at its own size. */
    val picture: Rect
        get() {
            val screen = screenSize ?: Size(16f, 10f)
            if (bounds.width <= 0 || bounds.height <= 0) return Rect(Offset.Zero, bounds)
            val scale = min(bounds.width / screen.width, bounds.height / screen.height)
            val size = Size(screen.width * scale, screen.height * scale)
            return Rect(Offset((bounds.width - size.width) / 2, (bounds.height - size.height) / 2), size)
        }

    /** The picture zoomed in, with `center` in the view's middle as far as it can be without leaving room around it. */
    val zoomed: Rect
        get() {
            val picture = picture
            val size = Size(picture.width * zoom, picture.height * zoom)
            val x = placed(bounds.width / 2 - center.x * size.width, size.width, bounds.width)
            val y = placed(bounds.height / 2 - center.y * size.height, size.height, bounds.height)
            return Rect(Offset(x, y), size)
        }

    /** Where a span that would start at `start` starts: in the middle of the room when it is smaller, else covering it. */
    private fun placed(start: Float, length: Float, room: Float): Float =
        if (length <= room) (room - length) / 2 else start.coerceIn(room - length, 0f)

    /** Takes `center` back to where the picture can be. */
    private fun keepCenter() {
        val zoomed = zoomed
        if (zoomed.width <= 0 || zoomed.height <= 0) return
        center = Offset((bounds.width / 2 - zoomed.left) / zoomed.width, (bounds.height / 2 - zoomed.top) / zoomed.height)
    }

    /** The point of the screen at `at` in the view, as parts of it. */
    fun screenPoint(at: Offset): Offset {
        val zoomed = zoomed
        return Offset((at.x - zoomed.left) / zoomed.width, (at.y - zoomed.top) / zoomed.height)
    }

    /** Fits the picture to the view again each time it comes back into view. */
    fun seen(visible: Boolean) {
        if (visible && !wasVisible) {
            zoom = 1f
            center = Offset(0.5f, 0.5f)
        }
        wasVisible = visible
    }

    /** Zooms in until the focus fills most of the view, with it and the pointer in the middle, once the screen's size is known. Says whether it took the focus. */
    fun zoomInOn(focus: ScreenFocus?): Boolean {
        if (focus == null || focus === focused || screenSize == null || bounds.width <= 0 || bounds.height <= 0) return false
        focused = focus
        val area = focus.area
        if (area.width <= 0 || area.height <= 0) return true
        val picture = picture
        val fits = min(bounds.width / (area.width.toFloat() * picture.width), bounds.height / (area.height.toFloat() * picture.height)) * 0.9f
        zoom = fits.coerceIn(1f, MOST_ZOOM)
        pointer = Offset((area.x + area.width / 2).toFloat(), (area.y + area.height / 2).toFloat())
        center = pointer
        keepCenter()
        pointedAt = SystemClock.uptimeMillis()
        sendPointer()
        return true
    }

    /** Takes the pointer to where the server says it is, unless a finger is moving it. */
    fun followServer(at: Offset?) {
        if (at == null || buttons != 0 || SystemClock.uptimeMillis() - pointedAt < OWN_POINTER_MS) return
        pointer = at
    }

    private fun sendPointer() = send(mapOf("type" to "pointer", "x" to pointer.x.toDouble(), "y" to pointer.y.toDouble(), "buttons" to buttons))

    /**
     * Moves the pointer by the finger's travel, as on a trackpad, finer the more it is zoomed, from
     * inside the part shown, and the zoomed picture along with it as it nears the view's edges.
     */
    fun move(by: Offset) {
        val zoomed = zoomed
        if (zoomed.width <= 0 || zoomed.height <= 0) return
        val shown = bounds.toRect().intersect(zoomed)
        val seen = Rect(screenPoint(shown.topLeft), screenPoint(shown.bottomRight))
        var at = pointer
        if (at.x !in seen.left..seen.right || at.y !in seen.top..seen.bottom) {
            val reach = Offset(min(edgeReach / zoomed.width, seen.width / 2), min(edgeReach / zoomed.height, seen.height / 2))
            at = Offset(at.x.coerceIn(seen.left + reach.x, seen.right - reach.x), at.y.coerceIn(seen.top + reach.y, seen.bottom - reach.y))
        }
        pointer = Offset((at.x + by.x / zoomed.width).coerceIn(0f, 1f), (at.y + by.y / zoomed.height).coerceIn(0f, 1f))
        followPointer(zoomed)
        pointedAt = SystemClock.uptimeMillis()
        sendPointer()
    }

    /** Moves the zoomed picture as far as it takes to keep the pointer clear of the view's edges. */
    private fun followPointer(zoomed: Rect) {
        if (zoom <= 1f) return
        val at = Offset(zoomed.left + pointer.x * zoomed.width, zoomed.top + pointer.y * zoomed.height)
        val reach = min(edgeReach, min(bounds.width, bounds.height) / 4)
        val dx = min(at.x - reach, 0f) + max(at.x - (bounds.width - reach), 0f)
        val dy = min(at.y - reach, 0f) + max(at.y - (bounds.height - reach), 0f)
        if (dx == 0f && dy == 0f) return
        center = Offset(center.x + dx / zoomed.width, center.y + dy / zoomed.height)
        keepCenter()
    }

    fun click(button: Int) {
        buttons = button
        sendPointer()
        buttons = 0
        sendPointer()
    }

    fun hold(button: Int) {
        buttons = button
        sendPointer()
    }

    /** Scrolls by the fingers' travel: content follows them, as on a phone. */
    fun scroll(by: Offset) {
        val screen = screenSize ?: return
        val zoomed = zoomed
        if (zoomed.width <= 0) return
        val scale = screen.width / zoomed.width
        scrollPoints(Offset(-by.x * scale, -by.y * scale))
    }

    fun scrollPoints(by: Offset) {
        if (by == Offset.Zero) return
        send(mapOf("type" to "scroll", "x" to pointer.x.toDouble(), "y" to pointer.y.toDouble(), "dx" to by.x.toDouble(), "dy" to by.y.toDouble()))
    }

    /** Zooms to `zoom`, with the point of the screen `anchor` under `at` in the view. */
    fun zoomTo(zoom: Float, at: Offset, anchor: Offset) {
        this.zoom = zoom.coerceIn(1f, MOST_ZOOM)
        val picture = picture
        val size = Size(picture.width * this.zoom, picture.height * this.zoom)
        if (size.width <= 0 || size.height <= 0) return
        center = Offset((bounds.width / 2 - at.x) / size.width + anchor.x, (bounds.height / 2 - at.y) / size.height + anchor.y)
        keepCenter()
    }

    /** A mouse points at the picture where it is, with its buttons. */
    fun point(at: Offset, buttons: Int) {
        val zoomed = zoomed
        if (zoomed.width <= 0 || zoomed.height <= 0) return
        pointer = Offset(((at.x - zoomed.left) / zoomed.width).coerceIn(0f, 1f), ((at.y - zoomed.top) / zoomed.height).coerceIn(0f, 1f))
        this.buttons = buttons
        pointedAt = SystemClock.uptimeMillis()
        sendPointer()
    }

    companion object {
        const val MOST_ZOOM = 6f
        /** How long after a finger moved the pointer the server's word for where it is waits. */
        const val OWN_POINTER_MS = 600L
    }
}

/** A finger held still is `Held`, which right clicks as it lifts, and drags once it moves. */
private enum class Touch { Undecided, Moving, Held, Dragging, Two }

/** Two fingers scroll, unless they pinch first, which zooms in or out about them and moves the picture with them. */
private enum class TwoFingers { Undecided, Scrolling, Zooming }

/** How near the view's edges the pointer comes before the zoomed picture moves along with it. */
private val EDGE_REACH = 44.dp

/** How long a finger stays put before it holds. */
private const val HOLD_MS = 350L
/** How long two fingers may rest for a right click. */
private const val TWO_TAP_MS = 400L

private suspend fun PointerInputScope.touches(pad: Trackpad, began: () -> Unit, held: () -> Unit) = awaitEachGesture {
    val first = awaitFirstDown(requireUnconsumed = false)
    if (first.type == PointerType.Mouse) return@awaitEachGesture
    began()
    first.consume()
    val slop = viewConfiguration.touchSlop
    val downAt = SystemClock.uptimeMillis()
    var mode = Touch.Undecided
    var travelled = 0f
    var at = first.position
    var two = TwoFingers.Undecided
    var centroid = Offset.Zero
    var twoStart = Offset.Zero
    var spanAtStart = 0f
    var zoomAtStart = 1f
    var anchor = Offset.Zero
    while (true) {
        val event = if (mode == Touch.Undecided) {
            withTimeoutOrNull(max(1L, downAt + HOLD_MS - SystemClock.uptimeMillis())) { awaitPointerEvent() }
        } else {
            awaitPointerEvent()
        }
        if (event == null) {
            mode = Touch.Held
            held()
            continue
        }
        event.changes.forEach { it.consume() }
        val down = event.changes.filter { it.pressed }
        if (down.isEmpty()) break
        if (down.size >= 2 && (mode == Touch.Undecided || mode == Touch.Moving)) {
            mode = Touch.Two
            centroid = (down[0].position + down[1].position) / 2f
            twoStart = centroid
            spanAtStart = (down[0].position - down[1].position).getDistance()
            continue
        }
        when (mode) {
            Touch.Undecided, Touch.Moving -> {
                val finger = down.first()
                val by = finger.position - finger.previousPosition
                travelled += by.getDistance()
                at = finger.position
                if (mode == Touch.Undecided && travelled > slop) mode = Touch.Moving
                if (mode == Touch.Moving) pad.move(by)
            }
            Touch.Held -> {
                val finger = down.first()
                if ((finger.position - at).getDistance() > slop) {
                    mode = Touch.Dragging
                    pad.hold(1)
                    pad.move(finger.position - at)
                }
            }
            Touch.Dragging -> {
                val finger = down.first()
                pad.move(finger.position - finger.previousPosition)
            }
            Touch.Two -> {
                if (down.size < 2) continue
                val now = (down[0].position + down[1].position) / 2f
                val spread = (down[0].position - down[1].position).getDistance()
                if (two == TwoFingers.Undecided && abs(spread - spanAtStart) > slop * 2 && spanAtStart > 0) {
                    two = TwoFingers.Zooming
                    zoomAtStart = pad.zoom / (spread / spanAtStart)
                    anchor = pad.screenPoint(now)
                } else if (two == TwoFingers.Undecided && (now - twoStart).getDistance() > slop) {
                    two = TwoFingers.Scrolling
                }
                when (two) {
                    TwoFingers.Zooming -> pad.zoomTo(zoomAtStart * spread / spanAtStart, now, anchor)
                    TwoFingers.Scrolling -> pad.scroll(now - centroid)
                    TwoFingers.Undecided -> Unit
                }
                centroid = now
            }
        }
    }
    when (mode) {
        Touch.Undecided -> pad.click(1)
        Touch.Held -> pad.click(4)
        Touch.Dragging -> pad.hold(0)
        Touch.Two -> if (two == TwoFingers.Undecided && SystemClock.uptimeMillis() - downAt < TWO_TAP_MS) pad.click(4)
        Touch.Moving -> Unit
    }
}

/** How far a mouse's wheel scrolls the screen for each of its steps, in the screen's points. */
private const val WHEEL_STEP = 40f

private suspend fun PointerInputScope.mouse(pad: Trackpad, began: () -> Unit) {
    awaitPointerEventScope { pointing(pad, began) }
}

private suspend fun AwaitPointerEventScope.pointing(pad: Trackpad, began: () -> Unit) {
    var buttons = 0
    while (true) {
        val event = awaitPointerEvent()
        val change = event.changes.firstOrNull() ?: continue
        if (change.type != PointerType.Mouse) continue
        change.consume()
        if (event.type == PointerEventType.Scroll) {
            pad.scrollPoints(change.scrollDelta * WHEEL_STEP)
            continue
        }
        if (event.type == PointerEventType.Exit) continue
        val pressed = (if (event.buttons.isPrimaryPressed) 1 else 0) or (if (event.buttons.isTertiaryPressed) 2 else 0) or
            (if (event.buttons.isSecondaryPressed) 4 else 0)
        if (pressed != 0 && buttons == 0) began()
        buttons = pressed
        pad.point(change.position, buttons)
    }
}

/** The surface the stream's decoder draws the screen into, while it is on screen. */
private class ScreenTextureView(context: Context) : TextureView(context), TextureView.SurfaceTextureListener {
    private var texture: SurfaceTexture? = null
    private var attached: Pair<String, ScreenDecoder>? = null
    private var surface: Surface? = null

    var serverID: String? = null
        set(value) {
            if (field == value) return
            field = value
            reattach()
        }

    init {
        surfaceTextureListener = this
        isOpaque = false
    }

    private fun reattach() {
        attached?.let { (id, decoder) -> ScreenStreams.stream(id).detach(decoder) }
        attached = null
        val id = serverID ?: return
        val surface = surface ?: return
        attached = id to ScreenStreams.stream(id).attach(surface)
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        this.texture = texture
        surface = Surface(texture)
        reattach()
    }

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        val surface = surface
        this.surface = null
        this.texture = null
        val attached = attached
        this.attached = null
        // The decoder lets go of the surface before it is released.
        if (attached == null) {
            surface?.release()
            return true
        }
        ScreenStreams.stream(attached.first).detach(attached.second) {
            surface?.release()
            texture.release()
        }
        return false
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {}

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {}
}

/** Takes what the screen's keyboard types, for the server: text as a whole, and the keys that edit it. */
class ScreenKeyboardView(context: Context) : View(context) {
    var send: (Map<String, Any?>) -> Unit = {}
    var held: ScreenHeldKeys? = null
    var focusChanged: (Boolean) -> Unit = {}

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    private val keyboards get() = context.getSystemService(InputMethodManager::class.java)

    /** Shows the keyboard, or puts it away when it shows. */
    fun toggle() {
        val showing = hasFocus() && ViewCompat.getRootWindowInsets(this)?.isVisible(WindowInsetsCompat.Type.ime()) == true
        if (showing) return hide()
        requestFocus()
        keyboards.showSoftInput(this, 0)
    }

    fun hide() {
        keyboards.hideSoftInputFromWindow(windowToken, 0)
        clearFocus()
    }

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: android.graphics.Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        focusChanged(gainFocus)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_ACTION_NONE
        return Connection()
    }

    /** Presses a key, with the modifiers the key bar holds, which it then lets go. */
    fun tap(code: String, shift: Boolean = false) {
        val modifiers = held?.codes.orEmpty() + listOfNotNull("ShiftLeft".takeIf { shift })
        held?.release()
        for (modifier in modifiers) send(mapOf("type" to "key", "code" to modifier, "down" to true))
        send(mapOf("type" to "key", "code" to code, "down" to true))
        send(mapOf("type" to "key", "code" to code, "down" to false))
        for (modifier in modifiers.reversed()) send(mapOf("type" to "key", "code" to modifier, "down" to false))
    }

    private fun type(text: String) {
        val key = text.singleOrNull()?.takeIf { held?.codes.orEmpty().isNotEmpty() }?.let { TerminalModel.keyOf(it) }
        if (key != null) return tap(key.first, shift = key.second)
        for ((index, line) in text.split('\n').withIndex()) {
            if (index > 0) tap("Enter")
            if (line.isNotEmpty()) send(mapOf("type" to "text", "text" to line))
        }
    }

    /** A keyboard that composes a word sends each change of it: what changed is typed again over what it had sent. */
    private inner class Connection : BaseInputConnection(this, false) {
        private var composing = ""

        private fun replace(with: String) {
            val kept = composing.commonPrefixWith(with).length
            repeat(composing.length - kept) { tap("Backspace") }
            type(with.substring(kept))
            composing = with
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            replace(text.toString())
            composing = ""
            return true
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            replace(text.toString())
            return true
        }

        override fun finishComposingText(): Boolean {
            composing = ""
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            repeat(beforeLength) { tap("Backspace") }
            repeat(afterLength) { tap("Delete") }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            val code = ScreenKeys.code(0, event.keyCode) ?: return true
            if (held?.codes.orEmpty().isNotEmpty()) {
                if (event.action == KeyEvent.ACTION_DOWN) tap(code)
                return true
            }
            if (event.action == KeyEvent.ACTION_DOWN) send(mapOf("type" to "key", "code" to code, "down" to true))
            if (event.action == KeyEvent.ACTION_UP) send(mapOf("type" to "key", "code" to code, "down" to false))
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            tap("Enter")
            return true
        }
    }
}
