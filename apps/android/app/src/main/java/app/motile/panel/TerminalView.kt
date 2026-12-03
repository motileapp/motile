package app.motile.panel

import android.content.Context
import android.graphics.Paint
import android.graphics.Typeface
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.motile.LocalStore
import app.motile.core.TerminalCursor
import app.motile.core.TerminalLine
import app.motile.core.TerminalModel
import app.motile.core.TerminalRun
import app.motile.core.TerminalScreen
import app.motile.core.TerminalStatus
import app.motile.core.ScreenKeys
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.pressable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/** How far the terminal's text keeps from the panel's sides. */
private val TERMINAL_INSET = 4.dp
/** How long a size has to last before the server is told it, so a keyboard that slides in doesn't resize the terminal on the way. */
private const val RESIZE_SETTLE_MS = 150L
/** How long a key of the key bar is held before it repeats, and then how often. */
private const val REPEAT_AFTER_MS = 400L
private const val REPEAT_EVERY_MS = 50L
/** How strong dim text is. */
private const val DIM_ALPHA = 0.6f

/** The Terminal tab: a shell of the thread's server in the thread's folder, watched while it is in view. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TerminalSurface(target: PanelTarget, terminalID: String) {
    val store = LocalStore.current
    val terminals = store.terminals
    val threadID = target.threadID ?: return PanelMessage("Available once the thread has started.")
    val screen = terminals.screen(terminalID)
    val metrics = rememberTerminalMetrics(terminals.fontSize)
    val inset = with(LocalDensity.current) { TERMINAL_INSET.toPx() }
    var size by remember { mutableStateOf(IntSize.Zero) }
    val cols = floor((size.width - inset * 2) / metrics.cell).toInt()
    val rows = floor((size.height - inset * 2) / metrics.line).toInt()
    val visible = store.rightPanel.isOpen
    LaunchedEffect(terminalID, cols, rows, visible) {
        if (!visible || cols <= 0 || rows <= 0) return@LaunchedEffect terminals.unwatch(terminalID)
        if (terminals.watching(terminalID)) delay(RESIZE_SETTLE_MS)
        terminals.watch(terminalID, target.serverID, threadID, cols, rows)
    }
    DisposableEffect(terminalID) { onDispose { terminals.unwatch(terminalID) } }
    val input = remember { mutableStateOf<TerminalInputView?>(null) }
    val keys = remember(terminalID) { TerminalKeys(terminals, terminalID) }
    var focused by remember { mutableStateOf(false) }
    val message = screen.message
    Column(Modifier.fillMaxSize().imePadding()) {
        Box(Modifier.weight(1f).fillMaxWidth().onSizeChanged { size = it }) {
            TerminalCanvas(screen, terminals, terminalID, metrics, inset, keys, showKeyboard = { input.value?.showKeyboard() })
            AndroidView(
                factory = { context -> TerminalInputView(context).also { input.value = it } },
                update = { view ->
                    view.keys = keys
                    view.focusChanged = { has ->
                        focused = has
                        if (has) terminals.keys = terminalID else if (terminals.keys == terminalID) terminals.keys = null
                    }
                },
                modifier = Modifier.size(1.dp),
            )
            when {
                screen.status == TerminalStatus.Ended && message != null -> Box(Modifier.fillMaxSize().background(LocalPalette.current.background)) {
                    PanelMessage(message)
                }
                !screen.shown && screen.status == TerminalStatus.Failed -> Box(Modifier.fillMaxSize().background(LocalPalette.current.background)) {
                    PanelMessage(message ?: "The terminal can't be shown now.", failed = true)
                }
                !screen.shown -> PanelLoading()
                screen.status == TerminalStatus.Failed -> PanelNote(message ?: "The terminal can't be shown now.")
            }
        }
        if (focused && WindowInsets.isImeVisible) TerminalKeyBar(keys, hideKeyboard = { input.value?.hideKeyboard() })
    }
}

/** The sizes the terminal's text is drawn at, in pixels, and the paints that draw it. */
private class TerminalMetrics(fontPx: Float) {
    val regular = paint(fontPx, Typeface.NORMAL)
    val bold = paint(fontPx, Typeface.BOLD)
    val italic = paint(fontPx, Typeface.ITALIC)
    val boldItalic = paint(fontPx, Typeface.BOLD_ITALIC)
    val cell: Float = regular.measureText("M")
    private val ascent = -regular.fontMetrics.ascent
    private val height = regular.fontMetrics.descent + ascent
    val line: Float = ceil(height * 1.2f)
    val baseline: Float = (line - height) / 2 + ascent

    fun paint(style: Int): Paint = when {
        style and TerminalRun.BOLD != 0 && style and TerminalRun.ITALIC != 0 -> boldItalic
        style and TerminalRun.BOLD != 0 -> bold
        style and TerminalRun.ITALIC != 0 -> italic
        else -> regular
    }

    private fun paint(size: Float, style: Int) = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        typeface = Typeface.create(Typeface.MONOSPACE, style)
        textSize = size
    }
}

@Composable
private fun rememberTerminalMetrics(fontSize: Float): TerminalMetrics {
    val density = LocalDensity.current
    return remember(fontSize, density) { TerminalMetrics(with(density) { fontSize.sp.toPx() }) }
}

/** The colours of the theme's palette as the terminal's 256, with its foreground and background. */
private class TerminalColors(palette: Palette) {
    val foreground = palette.foreground.toArgb()
    val background = palette.background.toArgb()
    val selection = palette.terminalSelection.toArgb()
    private val indexed = IntArray(256).also { colors ->
        listOf(
            palette.terminalBlack, palette.terminalRed, palette.terminalGreen, palette.terminalYellow, palette.terminalBlue, palette.terminalMagenta,
            palette.terminalCyan, palette.terminalWhite, palette.terminalBrightBlack, palette.terminalBrightRed, palette.terminalBrightGreen,
            palette.terminalBrightYellow, palette.terminalBrightBlue, palette.terminalBrightMagenta, palette.terminalBrightCyan, palette.terminalBrightWhite,
        ).forEachIndexed { index, color -> colors[index] = color.toArgb() }
        for (index in 16..255) colors[index] = xterm(index)
    }

    /** A run's colour, or `null` for the theme's. */
    fun of(color: Int?): Int? = when {
        color == null -> null
        color >= TerminalRun.RGB -> (0xFF000000.toInt()) or (color - TerminalRun.RGB)
        else -> indexed[color.coerceIn(0, 255)]
    }

    companion object {
        /** xterm's colours past the first 16: a cube of six levels, then grays. */
        fun xterm(index: Int): Int {
            if (index >= 232) {
                val gray = 8 + (index - 232) * 10
                return Color(gray, gray, gray).toArgb()
            }
            val cube = index - 16
            val level = { value: Int -> if (value == 0) 0 else 55 + value * 40 }
            return Color(level(cube / 36), level(cube / 6 % 6), level(cube % 6)).toArgb()
        }
    }
}

/** A place in the terminal's lines: the history's and then the screen's. */
private data class Cell(val line: Int, val col: Int) : Comparable<Cell> {
    override fun compareTo(other: Cell): Int = if (line != other.line) line.compareTo(other.line) else col.compareTo(other.col)
}

/** The terminal's lines, drawn where they are scrolled to, which a finger scrolls and selects in. */
@Composable
private fun TerminalCanvas(
    screen: TerminalScreen,
    terminals: TerminalModel,
    terminalID: String,
    metrics: TerminalMetrics,
    inset: Float,
    keys: TerminalKeys,
    showKeyboard: () -> Unit,
) {
    val palette = LocalPalette.current
    val colors = remember(palette) { TerminalColors(palette) }
    // How far the lines are scrolled up from the bottom, in pixels.
    var scrolled by remember { mutableFloatStateOf(0f) }
    var height by remember { mutableFloatStateOf(0f) }
    var selection by remember { mutableStateOf<Pair<Cell, Cell>?>(null) }
    var selecting by remember { mutableStateOf(false) }
    var lastScrolledIn by remember { mutableLongStateOf(screen.scrolledIn) }
    var pendingScroll by remember { mutableFloatStateOf(0f) }
    val most = { max(0f, screen.lineCount * metrics.line + inset * 2 - height) }
    // Typing brings the view back to the bottom.
    LaunchedEffect(screen.typed) { scrolled = 0f }
    // Lines that go into the history leave one scrolled up where it was.
    LaunchedEffect(screen.version) {
        val added = screen.scrolledIn - lastScrolledIn
        lastScrolledIn = screen.scrolledIn
        if (scrolled > 0f && added > 0) scrolled += added * metrics.line
        scrolled = scrolled.coerceIn(0f, most())
    }
    // The top of the first line: the last line at the bottom, unless the lines don't fill the view.
    val top = { min(inset, height - inset - screen.lineCount * metrics.line) + scrolled }
    val cellAt = { at: Offset ->
        val line = floor((at.y - top()) / metrics.line).toInt().coerceIn(0, max(0, screen.lineCount - 1))
        Cell(line, max(0, floor((at.x - inset) / metrics.cell).toInt()))
    }
    val scrolling = rememberScrollableState { delta ->
        if (screen.modes.takesScrolls) {
            // A full screen program scrolls itself: a line for each line's height the finger travels.
            pendingScroll += delta
            val lines = (pendingScroll / metrics.line).toInt()
            if (lines != 0) {
                pendingScroll -= lines * metrics.line
                terminals.scroll(terminalID, screen.rows / 2, screen.cols / 2, -lines)
            }
            return@rememberScrollableState delta
        }
        val now = (scrolled + delta).coerceIn(0f, most())
        val used = now - scrolled
        scrolled = now
        used
    }
    Box(Modifier.fillMaxSize()) {
        Canvas(
            Modifier
                .fillMaxSize()
                .onSizeChanged { height = it.height.toFloat() }
                .pinchToResize(terminals)
                .scrollable(scrolling, Orientation.Vertical)
                .pointerInput(terminalID) {
                    detectTapGestures {
                        selection = null
                        showKeyboard()
                    }
                }
                .pointerInput(terminalID) {
                    detectDragGesturesAfterLongPress(
                        onDragStart = { at ->
                            val cell = cellAt(at)
                            selection = cell to cell
                            selecting = true
                        },
                        onDrag = { change, _ -> selection = selection?.let { it.first to cellAt(change.position) } },
                        onDragEnd = { selecting = false },
                        onDragCancel = { selecting = false },
                    )
                },
        ) {
            screen.version
            drawRect(Color(colors.background))
            val canvas = drawContext.canvas.nativeCanvas
            val y0 = top()
            val first = max(0, floor(-y0 / metrics.line).toInt())
            val last = min(screen.lineCount - 1, ceil((size.height - y0) / metrics.line).toInt())
            val fill = Paint()
            val ordered = selection?.let { (a, b) -> if (a <= b) a to b else b to a }
            for (index in first..last) {
                val y = y0 + index * metrics.line
                ordered?.let { (from, to) ->
                    if (index < from.line || index > to.line) return@let
                    val start = if (index == from.line) from.col else 0
                    val end = if (index == to.line) to.col + 1 else max(screen.cols, start + 1)
                    fill.color = colors.selection
                    canvas.drawRect(inset + start * metrics.cell, y, inset + end * metrics.cell, y + metrics.line, fill)
                }
                drawLine(canvas, screen.line(index), inset, y, metrics, colors, fill)
            }
            val cursor = screen.cursor
            if (cursor != null && cursor.shape != TerminalCursor.Shape.Hidden && screen.status == TerminalStatus.Showing) {
                val y = y0 + (screen.history.size + cursor.row) * metrics.line
                drawCursor(canvas, cursor, screen.screen.getOrNull(cursor.row), inset + cursor.col * metrics.cell, y, metrics, colors, fill)
            }
        }
        val shown = selection
        if (shown != null && !selecting) {
            Row(Modifier.align(Alignment.TopEnd).padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
                ActionButton("Copy", Symbol.Copy, variant = ButtonVariant.Secondary) {
                    Platform.copy(selectedText(screen, shown))
                    selection = null
                }
                ActionButton(icon = Symbol.X, help = "Clear the selection") { selection = null }
            }
        }
    }
}

/** A pinch makes the text larger or smaller. Two fingers are the pinch's alone, before the scroll sees them. */
private fun Modifier.pinchToResize(terminals: TerminalModel): Modifier = pointerInput(terminals) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val down = event.changes.count { it.pressed }
            if (down == 0) break
            if (down < 2) continue
            val zoom = event.calculateZoom()
            if (zoom != 1f) {
                val range = TerminalModel.FONT_RANGE
                terminals.fontSize = (terminals.fontSize * zoom).coerceIn(range.start, range.endInclusive)
            }
            event.changes.forEach { it.consume() }
        }
    }
}

/** The selected text, a line of the terminal to each line but those that go on in the next. */
private fun selectedText(screen: TerminalScreen, selection: Pair<Cell, Cell>): String {
    val (from, to) = if (selection.first <= selection.second) selection else selection.second to selection.first
    val text = StringBuilder()
    for (index in from.line..min(to.line, screen.lineCount - 1)) {
        val line = screen.line(index)
        val start = if (index == from.line) from.col else 0
        val end = if (index == to.line) to.col + 1 else Int.MAX_VALUE
        text.append(line.text(start, end).trimEnd())
        if (index != to.line && !line.wrapped) text.append('\n')
    }
    return text.toString()
}

private fun drawLine(canvas: android.graphics.Canvas, line: TerminalLine, x0: Float, y: Float, metrics: TerminalMetrics, colors: TerminalColors, fill: Paint) {
    for (run in line.runs) {
        val x = x0 + run.col * metrics.cell
        val width = run.width * metrics.cell
        var foreground = colors.of(run.fg) ?: colors.foreground
        var background = colors.of(run.bg)
        if (run.style and TerminalRun.INVERSE != 0) {
            val swapped = background ?: colors.background
            background = foreground
            foreground = swapped
        }
        background?.let {
            fill.color = it
            canvas.drawRect(x, y, x + width, y + metrics.line, fill)
        }
        val paint = metrics.paint(run.style)
        paint.color = foreground
        if (run.style and TerminalRun.DIM != 0) paint.alpha = (255 * DIM_ALPHA).toInt()
        canvas.drawText(run.text, x, y + metrics.baseline, paint)
        fill.color = paint.color
        val stroke = max(1f, metrics.line / 16)
        if (run.style and TerminalRun.UNDERLINE != 0) canvas.drawRect(x, y + metrics.baseline + stroke, x + width, y + metrics.baseline + stroke * 2, fill)
        if (run.style and TerminalRun.STRIKETHROUGH != 0) canvas.drawRect(x, y + metrics.line / 2, x + width, y + metrics.line / 2 + stroke, fill)
    }
}

private fun drawCursor(
    canvas: android.graphics.Canvas,
    cursor: TerminalCursor,
    line: TerminalLine?,
    x: Float,
    y: Float,
    metrics: TerminalMetrics,
    colors: TerminalColors,
    fill: Paint,
) {
    val bar = max(2f, metrics.line / 9)
    fill.color = colors.foreground
    when (cursor.shape) {
        TerminalCursor.Shape.Beam -> canvas.drawRect(x, y, x + bar, y + metrics.line, fill)
        TerminalCursor.Shape.Underline -> canvas.drawRect(x, y + metrics.line - bar, x + metrics.cell, y + metrics.line, fill)
        TerminalCursor.Shape.Block -> {
            // The character under the cursor stays readable, in the background's colour.
            val run = line?.runs?.firstOrNull { cursor.col >= it.col && cursor.col < it.col + it.width }
            val width = (run?.takeIf { it.wide }?.width ?: 1) * metrics.cell
            canvas.drawRect(x, y, x + width, y + metrics.line, fill)
            val character = run?.character(cursor.col)
            if (character.isNullOrBlank()) return
            val paint = metrics.paint(run.style)
            paint.color = colors.background
            canvas.drawText(character, x, y + metrics.baseline, paint)
        }
        TerminalCursor.Shape.Hidden -> Unit
    }
}

/** The character of the run at the column. */
private fun TerminalRun.character(at: Int): String? {
    if (wide) return text
    return runCatching {
        val start = text.offsetByCodePoints(0, at - col)
        text.substring(start, text.offsetByCodePoints(start, 1))
    }.getOrNull()
}

/** What the keyboard and the key bar send to the terminal, with the control and alt the bar holds for the next key. */
class TerminalKeys(private val terminals: TerminalModel, private val terminalID: String) {
    var control by mutableStateOf(false)
    var alt by mutableStateOf(false)

    fun text(text: String) {
        val held = control || alt
        val single = text.singleOrNull()
        val key = single?.let(TerminalModel::keyOf)
        if (held && key != null) {
            terminals.key(terminalID, key.first, control, alt, key.second)
        } else {
            terminals.text(terminalID, text)
        }
        release()
    }

    fun key(code: String, shift: Boolean = false) {
        terminals.key(terminalID, code, control, alt, shift)
        release()
    }

    fun paste() {
        val text = Platform.pasted() ?: return
        terminals.paste(terminalID, text)
    }

    private fun release() {
        control = false
        alt = false
    }
}

/** The keys a screen's keyboard lacks, in a row above it that scrolls, and one at its end that puts the keyboard away. Ctrl and Alt hold for the next key; the arrows repeat while held. */
@Composable
private fun TerminalKeyBar(keys: TerminalKeys, hideKeyboard: () -> Unit) {
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth().background(palette.backgroundSecondary)) {
        PanelLine()
        Row(Modifier.fillMaxWidth().height(pressable(40f)), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BarKey("Esc") { keys.key("Escape") }
                BarKey("Tab") { keys.key("Tab") }
                BarKey("Ctrl", selected = keys.control) { keys.control = !keys.control }
                BarKey("Alt", selected = keys.alt) { keys.alt = !keys.alt }
                BarKey(icon = Symbol.ArrowLeft, help = "Left", repeats = true) { keys.key("ArrowLeft") }
                BarKey(icon = Symbol.ArrowUp, help = "Up", repeats = true) { keys.key("ArrowUp") }
                BarKey(icon = Symbol.ArrowDown, help = "Down", repeats = true) { keys.key("ArrowDown") }
                BarKey(icon = Symbol.ArrowRight, help = "Right", repeats = true) { keys.key("ArrowRight") }
                for (character in listOf("~", "|")) BarKey(character) { keys.text(character) }
                BarKey("Paste") { keys.paste() }
            }
            Box(Modifier.padding(horizontal = 4.dp)) { BarKey(icon = Symbol.KeyboardOff, help = "Hide the keyboard", press = hideKeyboard) }
        }
    }
}

@Composable
private fun BarKey(
    title: String? = null,
    icon: Symbol? = null,
    help: String? = null,
    selected: Boolean = false,
    repeats: Boolean = false,
    press: () -> Unit,
) {
    val pressed = rememberUpdatedState(press)
    val modifier = if (!repeats) Modifier else Modifier.pointerInput(Unit) {
        coroutineScope {
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                pressed.value()
                val repeating = launch {
                    delay(REPEAT_AFTER_MS)
                    while (true) {
                        pressed.value()
                        delay(REPEAT_EVERY_MS)
                    }
                }
                waitForUpOrCancellation(PointerEventPass.Initial)
                repeating.cancel()
            }
        }
    }
    ActionButton(title, icon, modifier, help = help ?: title, size = ControlSize.Regular, selected = selected) { if (!repeats) press() }
}

/**
 * Takes what the screen's keyboard types for the terminal. It asks the keyboard for plain text, as
 * Termux does, and sends each word a keyboard composes as it changes, so nothing waits on it.
 */
class TerminalInputView(context: Context) : View(context) {
    var keys: TerminalKeys? = null
    var focusChanged: (Boolean) -> Unit = {}

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    private val keyboards get() = context.getSystemService(InputMethodManager::class.java)

    fun showKeyboard() {
        requestFocus()
        keyboards.showSoftInput(this, 0)
    }

    fun hideKeyboard() {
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

    private inner class Connection : BaseInputConnection(this, false) {
        private var composing = ""

        private fun replace(with: String) {
            val keys = keys ?: return
            val kept = composing.commonPrefixWith(with).length
            repeat(composing.length - kept) { keys.key("Backspace") }
            with.substring(kept).takeIf { it.isNotEmpty() }?.let(keys::text)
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
            repeat(beforeLength) { keys?.key("Backspace") }
            repeat(afterLength) { keys?.key("Delete") }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action != KeyEvent.ACTION_DOWN) return true
            val code = ScreenKeys.code(0, event.keyCode) ?: return true
            keys?.key(code, event.isShiftPressed)
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            keys?.key("Enter")
            return true
        }
    }
}
