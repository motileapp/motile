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
 * a finger moves the server's pointer, a tap clicks, two fingers scroll or tap to right click, a pinch
 * zooms in, and a hold then a drag drags. A mouse points where it is. Once touched, it takes the keys.
 * `controls`: it takes input at all.
 */
@Composable
fun ScreenPicture(serverID: String, viewer: Any, screenSize: Size?, control: ScreenControl, controls: Boolean) {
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
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        val density = LocalDensity.current
        val bounds = with(density) { Size(maxWidth.toPx(), maxHeight.toPx()) }
        pad.bounds = bounds
        val focus = screen.focus[serverID]?.takeIf { controls }
        LaunchedEffect(focus, screenSize, bounds) { pad.zoomInOn(focus) }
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
            update = { view -> view.send = { input -> screen.input(serverID, input) } },
            modifier = Modifier.size(1.dp),
        )
    }
}

/** Where the server's pointer is and how the picture is zoomed, and what the fingers do to them. */
private class Trackpad(private val pointers: MutableMap<String, Offset>) {
    var serverID = ""
    var send: (Map<String, Any?>) -> Unit = {}
    var screenSize: Size? = null
    var bounds = Size.Zero
    /** As parts of the screen, from its top left corner. */
    var pointer: Offset
        get() = pointers[serverID] ?: Offset(0.5f, 0.5f)
        set(value) {
            pointers[serverID] = value
        }
    var zoom by mutableFloatStateOf(1f)
    private var buttons = 0
    private var focused: ScreenFocus? = null

    /** The screen fitted to the view, at its own size. */
    val picture: Rect
        get() {
            val screen = screenSize ?: Size(16f, 10f)
            if (bounds.width <= 0 || bounds.height <= 0) return Rect(Offset.Zero, bounds)
            val scale = min(bounds.width / screen.width, bounds.height / screen.height)
            val size = Size(screen.width * scale, screen.height * scale)
            return Rect(Offset((bounds.width - size.width) / 2, (bounds.height - size.height) / 2), size)
        }

    /** The picture zoomed in about the pointer, then moved back as far as it takes to leave no room around it. */
    val zoomed: Rect
        get() {
            val picture = picture
            val at = Offset(picture.left + pointer.x * picture.width, picture.top + pointer.y * picture.height)
            val left = at.x - (at.x - picture.left) * zoom
            val top = at.y - (at.y - picture.top) * zoom
            val size = Size(picture.width * zoom, picture.height * zoom)
            val x = left + shift(left, left + size.width, 0f, bounds.width)
            val y = top + shift(top, top + size.height, 0f, bounds.height)
            return Rect(Offset(x, y), size)
        }

    private fun shift(start: Float, end: Float, low: Float, high: Float): Float {
        if (end - start >= high - low) return if (start > low) low - start else if (end < high) high - end else 0f
        return if (start < low) low - start else if (end > high) high - end else 0f
    }

    /** Zooms in until the focus fills most of the view, with the pointer in its middle, once the screen's size is known. */
    fun zoomInOn(focus: ScreenFocus?) {
        if (focus == null || focus === focused || screenSize == null || bounds.width <= 0 || bounds.height <= 0) return
        focused = focus
        val area = focus.area
        if (area.width <= 0 || area.height <= 0) return
        val picture = picture
        val fits = min(bounds.width / (area.width.toFloat() * picture.width), bounds.height / (area.height.toFloat() * picture.height)) * 0.9f
        zoom = fits.coerceIn(1f, MOST_ZOOM)
        pointer = Offset((area.x + area.width / 2).toFloat(), (area.y + area.height / 2).toFloat())
        sendPointer()
    }

    private fun sendPointer() = send(mapOf("type" to "pointer", "x" to pointer.x.toDouble(), "y" to pointer.y.toDouble(), "buttons" to buttons))

    /** Moves the pointer by the finger's travel, as on a trackpad, finer the more it is zoomed. */
    fun move(by: Offset) {
        val picture = picture
        if (picture.width <= 0 || picture.height <= 0) return
        pointer = Offset(
            (pointer.x + by.x / (picture.width * zoom)).coerceIn(0f, 1f),
            (pointer.y + by.y / (picture.height * zoom)).coerceIn(0f, 1f),
        )
        sendPointer()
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
        val picture = picture
        if (picture.width <= 0) return
        val scale = screen.width / (picture.width * zoom)
        scrollPoints(Offset(-by.x * scale, -by.y * scale))
    }

    fun scrollPoints(by: Offset) {
        if (by == Offset.Zero) return
        send(mapOf("type" to "scroll", "x" to pointer.x.toDouble(), "y" to pointer.y.toDouble(), "dx" to by.x.toDouble(), "dy" to by.y.toDouble()))
    }

    fun pinch(factor: Float) {
        zoom = (zoom * factor).coerceIn(1f, MOST_ZOOM)
    }

    /** A mouse points at the picture where it is, with its buttons. */
    fun point(at: Offset, buttons: Int) {
        val zoomed = zoomed
        if (zoomed.width <= 0 || zoomed.height <= 0) return
        pointer = Offset(((at.x - zoomed.left) / zoomed.width).coerceIn(0f, 1f), ((at.y - zoomed.top) / zoomed.height).coerceIn(0f, 1f))
        this.buttons = buttons
        sendPointer()
    }

    companion object {
        const val MOST_ZOOM = 4f
    }
}

private enum class Touch { Undecided, Moving, Dragging, Two }

/** How long a finger stays put before it holds the button down, to drag. */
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
    var centroid = Offset.Zero
    var span = 0f
    var spanAtStart = 0f
    var twoTravelled = 0f
    var pinching = false
    while (true) {
        val event = if (mode == Touch.Undecided) {
            withTimeoutOrNull(max(1L, downAt + HOLD_MS - SystemClock.uptimeMillis())) { awaitPointerEvent() }
        } else {
            awaitPointerEvent()
        }
        if (event == null) {
            mode = Touch.Dragging
            held()
            pad.hold(1)
            continue
        }
        event.changes.forEach { it.consume() }
        val down = event.changes.filter { it.pressed }
        if (down.isEmpty()) break
        if (down.size >= 2 && (mode == Touch.Undecided || mode == Touch.Moving)) {
            mode = Touch.Two
            centroid = down.map { it.position }.reduce { a, b -> a + b } / down.size.toFloat()
            span = (down[0].position - down[1].position).getDistance()
            spanAtStart = span
            continue
        }
        when (mode) {
            Touch.Undecided, Touch.Moving, Touch.Dragging -> {
                val finger = down.first()
                val by = finger.position - finger.previousPosition
                travelled += by.getDistance()
                if (mode == Touch.Undecided && travelled > slop) mode = Touch.Moving
                if (mode != Touch.Undecided) pad.move(by)
            }
            Touch.Two -> {
                if (down.size < 2) continue
                val now = (down[0].position + down[1].position) / 2f
                val spread = (down[0].position - down[1].position).getDistance()
                val by = now - centroid
                twoTravelled += by.getDistance()
                if (abs(spread - spanAtStart) > slop * 2) pinching = true
                if (pinching && span > 0) pad.pinch(spread / span)
                if (twoTravelled > slop) pad.scroll(by)
                centroid = now
                span = spread
            }
        }
    }
    when (mode) {
        Touch.Undecided -> pad.click(1)
        Touch.Dragging -> pad.hold(0)
        Touch.Two -> if (twoTravelled <= slop && !pinching && SystemClock.uptimeMillis() - downAt < TWO_TAP_MS) pad.click(4)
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

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    private val keyboards get() = context.getSystemService(InputMethodManager::class.java)

    /** Shows the keyboard, or puts it away when it shows. */
    fun toggle() {
        val showing = hasFocus() && ViewCompat.getRootWindowInsets(this)?.isVisible(WindowInsetsCompat.Type.ime()) == true
        if (showing) {
            keyboards.hideSoftInputFromWindow(windowToken, 0)
            clearFocus()
            return
        }
        requestFocus()
        keyboards.showSoftInput(this, 0)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_ACTION_NONE
        return Connection()
    }

    private fun tap(code: String) {
        send(mapOf("type" to "key", "code" to code, "down" to true))
        send(mapOf("type" to "key", "code" to code, "down" to false))
    }

    private fun type(text: String) {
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
