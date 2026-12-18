package app.motile.settings

import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.View
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.isAltPressed
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isMetaPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isShiftPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import app.motile.core.Countdown
import app.motile.core.LinksCanvas
import app.motile.core.LinksFrame
import app.motile.core.json
import app.motile.panel.ChatTab
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.floatingHeight
import app.motile.transcript.canvas.SceneColors
import app.motile.transcript.canvas.SceneFont
import app.motile.transcript.canvas.paintScene
import app.motile.transcript.canvas.style
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.DropdownCard
import app.motile.ui.MenuBuilder
import app.motile.ui.MenuPopup
import app.motile.ui.Segmented
import app.motile.ui.SwipeEdge
import app.motile.ui.Text
import app.motile.ui.ToastTravel
import app.motile.ui.fadesHiddenSides
import app.motile.ui.floatingSurface
import app.motile.ui.rememberMenuState
import app.motile.ui.rememberSwipeAway
import app.motile.ui.swipeAway
import app.motile.ui.toastExitTween
import app.motile.ui.toastTween
import kotlin.math.hypot
import kotlin.math.roundToInt

/** How far a wheel's notch moves the canvas, in points. */
private const val WHEEL_STEP = 40f

/**
 * The links canvas: the scene the core draws, on the page's background. An `interactive` one takes
 * fingers, a mouse and keys, and shows the bar of the selected link, the menus, the tooltip and an
 * element for each card and link; one that isn't only shows it. `top` and `bottom` are the points
 * the view's own controls cover, which fitting keeps clear.
 */
@Composable
fun LinksCanvasView(canvas: LinksCanvas, interactive: Boolean, modifier: Modifier = Modifier, top: Float = 0f, bottom: Float = 0f) {
    val palette = LocalPalette.current
    val dark = LocalDark.current
    val density = LocalDensity.current.density
    val colors = remember(palette, dark) { SceneColors(palette, dark, Surface.Background, palette.foreground) }
    val frame = canvas.frame
    val scene = canvas.scene
    val focus = remember { FocusRequester() }
    // A keyboard works on the canvas as soon as it is shown to be used.
    LaunchedEffect(interactive) { if (interactive) runCatching { focus.requestFocus() } }
    Box(
        modifier
            .clipToBounds()
            .onSizeChanged { canvas.resize(it.width / density, it.height / density, top, bottom) }
            .then(if (interactive) Modifier.linksInput(canvas, focus).pointerHoverIcon(frame?.cursor.icon) else Modifier),
    ) {
        Canvas(Modifier.fillMaxSize().semantics { contentDescription = frame?.scene?.label ?: "Connected servers" }) {
            scene?.let { paintScene(it, colors) }
        }
        if (interactive && frame != null) {
            for (element in frame.accessibility) ElementView(element, canvas)
            frame.linkBar?.let { LinkBarView(it, canvas) }
            frame.tip?.let { TipView(it) }
            CanvasMenu(canvas)
        }
    }
    val animating = frame?.animating == true
    LaunchedEffect(canvas, animating) {
        while (animating) {
            withFrameNanos {}
            canvas.tick()
        }
    }
}

/** What a frame's `cursor` is on Android: its closest pointer icon. */
private val String?.icon: PointerIcon
    get() = when (this) {
        "pointer", "grab", "grabbing" -> PointerIcon.Hand
        "crosshair" -> PointerIcon.Crosshair
        else -> PointerIcon.Default
    }

/**
 * Hands what fingers, a mouse and keys do to the canvas, in points: one finger as the pointer, two
 * as a pinch (cancelling what the first had started), a wheel as scrolling, hovering as the mouse
 * moves, and the keys the canvas knows.
 */
private fun Modifier.linksInput(canvas: LinksCanvas, focus: FocusRequester): Modifier = this
    .focusRequester(focus)
    .focusable()
    .onKeyEvent { event -> keyName(event.nativeKeyEvent)?.let { canvas.key(it, modifiers(event.nativeKeyEvent), event.nativeKeyEvent.action == KeyEvent.ACTION_DOWN) } ?: false }
    .pointerInput(canvas) {
        val points = density
        awaitPointerEventScope {
            var tracked: PointerId? = null
            var button = LinksCanvas.Button.Primary
            var pinching = false
            var centre = Offset.Zero
            var span = 0f
            while (true) {
                val event = awaitPointerEvent()
                val changes = event.changes
                val keys = event.keyboardModifiers
                val held = LinksCanvas.Modifiers(
                    shift = keys.isShiftPressed, alt = keys.isAltPressed, ctrl = keys.isCtrlPressed, cmd = keys.isCtrlPressed || keys.isMetaPressed,
                )
                val first = changes.firstOrNull() ?: continue
                val mouse = first.type == PointerType.Mouse
                if (event.type == PointerEventType.Scroll) {
                    val delta = first.scrollDelta
                    // The canvas that takes input fills the screen, where a mouse's wheel zooms it.
                    canvas.scroll(first.position.x / points, first.position.y / points, -delta.x * WHEEL_STEP, -delta.y * WHEEL_STEP, held, zoom = mouse)
                    changes.forEach { it.consume() }
                    continue
                }
                val pressed = changes.filter { it.pressed }
                if (pressed.size >= 2) {
                    val middle = pressed.fold(Offset.Zero) { sum, change -> sum + change.position } / pressed.size.toFloat()
                    val apart = pressed.map { hypot(it.position.x - middle.x, it.position.y - middle.y) }.average().toFloat()
                    if (!pinching) {
                        pinching = true
                        tracked?.let { canvas.pointer("cancel", middle.x / points, middle.y / points, touch = true, time = LinksCanvas.now()) }
                        tracked = null
                    } else if (span > 0f && apart > 0f) {
                        canvas.pinch(middle.x / points, middle.y / points, apart / span, (middle.x - centre.x) / points, (middle.y - centre.y) / points)
                    }
                    centre = middle
                    span = apart
                    changes.forEach { it.consume() }
                    continue
                }
                if (pinching) {
                    // A finger left on the canvas after a pinch does nothing until every one is lifted.
                    if (pressed.isEmpty()) pinching = false
                    changes.forEach { it.consume() }
                    continue
                }
                val change = changes.firstOrNull { it.id == tracked } ?: first
                val (x, y) = change.position.x / points to change.position.y / points
                val time = change.uptimeMillis / 1000.0
                when {
                    change.changedToDown() -> {
                        tracked = change.id
                        button = when {
                            mouse && event.buttons.isSecondaryPressed -> LinksCanvas.Button.Secondary
                            mouse && event.buttons.isTertiaryPressed -> LinksCanvas.Button.Middle
                            else -> LinksCanvas.Button.Primary
                        }
                        canvas.pointer("down", x, y, touch = !mouse, time = time, button = button, modifiers = held)
                    }
                    change.changedToUp() && change.id == tracked -> {
                        canvas.pointer("up", x, y, touch = !mouse, time = time, button = button, modifiers = held)
                        tracked = null
                    }
                    change.pressed && change.id == tracked && change.positionChanged() ->
                        canvas.pointer("move", x, y, touch = !mouse, time = time, button = button, modifiers = held)
                    mouse && !change.pressed && event.type == PointerEventType.Exit -> canvas.pointer("exit", x, y, touch = false, time = time)
                    mouse && !change.pressed && change.positionChanged() -> canvas.pointer("hover", x, y, touch = false, time = time, modifiers = held)
                }
                changes.forEach { it.consume() }
            }
        }
    }

/** The canvas's name of a key, for the keys it knows. */
private fun keyName(event: KeyEvent): String? = when (val code = event.keyCode) {
    KeyEvent.KEYCODE_DEL -> "backspace"
    KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
    KeyEvent.KEYCODE_ESCAPE -> "escape"
    KeyEvent.KEYCODE_TAB -> "tab"
    KeyEvent.KEYCODE_DPAD_LEFT -> "left"
    KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
    KeyEvent.KEYCODE_DPAD_UP -> "up"
    KeyEvent.KEYCODE_DPAD_DOWN -> "down"
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "return"
    KeyEvent.KEYCODE_SPACE -> "space"
    KeyEvent.KEYCODE_EQUALS -> "="
    KeyEvent.KEYCODE_PLUS -> "+"
    KeyEvent.KEYCODE_MINUS -> "-"
    in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> ('a' + (code - KeyEvent.KEYCODE_A)).toString()
    in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> ('0' + (code - KeyEvent.KEYCODE_0)).toString()
    else -> null
}

/** Ctrl and Meta are both the command key on Android's keyboards. */
private fun modifiers(event: KeyEvent) = LinksCanvas.Modifiers(
    shift = event.isShiftPressed, alt = event.isAltPressed, ctrl = event.isCtrlPressed, cmd = event.isCtrlPressed || event.isMetaPressed,
)

/** A card or a link as assistive technologies see it, over where it is drawn, with what can be done to it. */
@Composable
private fun ElementView(element: LinksFrame.Element, canvas: LinksCanvas) {
    val (x, y, width, height) = element.frame
    Box(
        Modifier
            .offset(x.dp, y.dp)
            .size(width.coerceAtLeast(1f).dp, height.coerceAtLeast(1f).dp)
            .clearAndSetSemantics {
                contentDescription = element.label
                if (element.value.isNotEmpty()) stateDescription = element.value
                customActions = element.actions.map { action ->
                    CustomAccessibilityAction(action.title) {
                        canvas.command(action.command)
                        true
                    }
                }
            },
    )
}

/** The bar of the selected link, centred where the canvas placed it clear of the cards, the same size at any zoom: which way it goes, and the way to remove it. */
@Composable
private fun LinkBarView(bar: LinksFrame.LinkBar, canvas: LinksCanvas) {
    val choices = bar.choices.map { it.title to it.direction }
    Box(
        Modifier.fillMaxSize().layout { measurable, constraints ->
            val placeable = measurable.measure(Constraints(maxWidth = constraints.maxWidth, maxHeight = constraints.maxHeight))
            layout(constraints.maxWidth, constraints.maxHeight) {
                val left = (bar.x.dp.toPx() - placeable.width / 2f).roundToInt().coerceIn(0, (constraints.maxWidth - placeable.width).coerceAtLeast(0))
                val top = (bar.y.dp.toPx() - placeable.height / 2f).roundToInt().coerceIn(0, (constraints.maxHeight - placeable.height).coerceAtLeast(0))
                placeable.place(left, top)
            }
        },
    ) {
        Row(
            Modifier.floatingSurface(RoundedCornerShape(Radius.lg)).padding(4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            bar.aName?.let { BarName(it) }
            Segmented(choices, bar.direction, { direction ->
                bar.choices.firstOrNull { it.direction == direction }?.let { canvas.command(it.command) }
            }, size = ControlSize.Small, symbols = ::directionSymbol)
            bar.bName?.let { BarName(it) }
            ActionButton(icon = Symbol.Unlink, help = "Disconnect", variant = ButtonVariant.Ghost, size = ControlSize.Small) { canvas.command(bar.remove) }
        }
    }
}

/** A server's name at an end of the link bar. */
@Composable
private fun BarName(name: String) {
    Text(name, Modifier.padding(horizontal = 4.dp).widthIn(max = 120.dp), size = TextSize.Sm, weight = FontWeight.Medium, color = LocalPalette.current.foreground, maxLines = 1)
}

/** The symbol of a way a pair of servers is linked: "a_to_b", "both", "b_to_a" or "off". */
fun directionSymbol(direction: String): Symbol = when (direction) {
    "a_to_b" -> Symbol.ArrowRight
    "b_to_a" -> Symbol.ArrowLeft
    "off" -> Symbol.Unlink
    else -> Symbol.ArrowRightLeft
}

/** What hovering a link or its end tells of it, with its top left corner where the canvas says. */
@Composable
private fun TipView(tip: LinksFrame.Tip) {
    // The canvas placed it clear of the cards for this size: 12-point text, 8 points to its sides, 26 tall.
    val style = SceneFont.Ui(12f, SceneFont.Weight.Regular).style(LocalDensity.current)
    DropdownCard(Modifier.offset(tip.x.dp, tip.y.dp).height(26.dp), radius = Radius.md) {
        Box(Modifier.fillMaxHeight().padding(horizontal = 8.dp), contentAlignment = Alignment.CenterStart) {
            Text(tip.text, style = style, color = LocalPalette.current.foreground, maxLines = 1)
        }
    }
}

/** The menu a long press or a right-click opens, where it was, as the frame lists it. */
@Composable
private fun CanvasMenu(canvas: LinksCanvas) {
    val state = rememberMenuState()
    val density = LocalDensity.current.density
    val menu = canvas.menu
    LaunchedEffect(menu) {
        menu ?: return@LaunchedEffect
        state.open(IntOffset((menu.x * density).roundToInt(), (menu.y * density).roundToInt()))
    }
    LaunchedEffect(state.expanded) { if (!state.expanded) canvas.menu = null }
    MenuPopup(state) { menuItems(menu?.items ?: emptyList(), canvas) }
}

private fun MenuBuilder.menuItems(items: List<LinksFrame.MenuItem>, canvas: LinksCanvas) {
    for (item in items) {
        when {
            item.separator -> divider()
            item.children.isNotEmpty() -> submenu(item.title, item.symbol?.let(Symbol::lucide)) { menuItems(item.children, canvas) }
            else -> item(
                item.title, item.symbol?.let(Symbol::lucide), checked = if (item.checked) true else null, destructive = item.destructive, disabled = item.disabled || item.command == null,
            ) { item.command?.let(canvas::command) }
        }
    }
}

/** How tall the bar floating at the bottom of the full-screen canvas is: the composer's height, for fingers. */
val LINKS_TOOLBAR_HEIGHT = floatingHeight
/** Each toolbar button's room out to the bar's edges; toward a neighbour it has none, so that the two touch. */
private val TOOLBAR_ROOM = (LINKS_TOOLBAR_HEIGHT - ControlSize.Large.height) / 2

/**
 * The bar floating at the bottom of the full-screen canvas: its buttons and toggles in groups, a line between groups. Where they don't
 * all fit, the tools scroll, faded at a side with more past it, and Undo and Redo stay at its end.
 */
@Composable
fun LinksToolbar(items: List<LinksFrame.ToolbarItem>, canvas: LinksCanvas, modifier: Modifier = Modifier) {
    val lastGroup = items.lastOrNull()?.group ?: return
    val split = items.indexOfLast { it.group != lastGroup } + 1
    val scroll = rememberScrollState()
    Row(modifier.floatingSurface(CircleShape).height(LINKS_TOOLBAR_HEIGHT), verticalAlignment = Alignment.CenterVertically) {
        if (split > 0) {
            Row(
                Modifier.weight(1f, fill = false).fadesHiddenSides(scroll, ChatTab.fade, ramp = ChatTab.fadeRamp).horizontalScroll(scroll),
                verticalAlignment = Alignment.CenterVertically,
            ) { LinksTools(items, 0 until split, canvas) }
            LinksToolbarDivider()
        }
        LinksTools(items, split until items.size, canvas)
    }
}

/** The toolbar's items at `range`, a line between two groups. The tool in use scrolls clear of the fades. */
@Composable
private fun LinksTools(items: List<LinksFrame.ToolbarItem>, range: IntRange, canvas: LinksCanvas) {
    for (index in range) {
        val item = items[index]
        if (index > range.first && items[index - 1].group != item.group) LinksToolbarDivider()
        val margin = PaddingValues(
            start = if (index == 0) TOOLBAR_ROOM else 0.dp, top = TOOLBAR_ROOM,
            end = if (index == items.lastIndex) TOOLBAR_ROOM else 0.dp, bottom = TOOLBAR_ROOM,
        )
        val requester = remember { BringIntoViewRequester() }
        var width by remember { mutableIntStateOf(0) }
        val fade = with(LocalDensity.current) { ChatTab.fade.toPx() }
        LaunchedEffect(item.selected, width) {
            if (item.selected == true && width > 0) requester.bringIntoView(Rect(-fade, 0f, width + fade, 1f))
        }
        ActionButton(
            icon = Symbol.lucide(item.symbol) ?: Symbol.Circle, help = item.title, variant = ButtonVariant.Ghost,
            size = ControlSize.Large, symbolSize = IconSize.Lg,
            selected = item.selected == true, disabled = !item.enabled, margin = margin,
            modifier = Modifier.bringIntoViewRequester(requester).onSizeChanged { width = it.width }
                .semantics { item.selected?.let { stateDescription = if (it) "On" else "Off" } },
        ) { canvas.command(item.command) }
    }
}

@Composable
private fun LinksToolbarDivider() {
    Box(Modifier.padding(horizontal = 4.dp).width(1.dp).height(ControlSize.Large.height / 2).background(LocalPalette.current.popoverAccentStronger))
}

/** The toast of what the canvas just did, with Undo where it can be undone, for as long as it says. */
@Composable
fun BoxScope.LinksToast(canvas: LinksCanvas, modifier: Modifier = Modifier) {
    val toast = canvas.toast
    val kept = remember { arrayOfNulls<LinksFrame.Toast>(1) }
    if (toast != null) kept[0] = toast
    val countdown = remember { Countdown(Handler(Looper.getMainLooper())) }
    DisposableEffect(Unit) { onDispose { countdown.cancel() } }
    LaunchedEffect(toast?.id) {
        val shown = toast ?: return@LaunchedEffect countdown.cancel()
        countdown.start((shown.seconds * 1000).toLong()) { canvas.toastEnded(shown.id) }
    }
    val travel = with(LocalDensity.current) { ToastTravel.roundToPx() }
    AnimatedVisibility(
        toast != null, modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(toastTween()) { travel } + fadeIn(toastTween()),
        exit = slideOutVertically(toastExitTween()) { travel } + fadeOut(toastExitTween()),
    ) {
        // Read afresh while one shows, so a replacement takes the place of the one before; the last stays only while it leaves.
        val shown = canvas.toast ?: kept[0] ?: return@AnimatedVisibility
        val swipe = rememberSwipeAway(shown.id)
        Row(
            Modifier.swipeAway(swipe, setOf(SwipeEdge.Bottom), { countdown.hold(it) }) { canvas.toastEnded(shown.id) }
                .floatingSurface(RoundedCornerShape(Radius.xl)).padding(start = 14.dp, end = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(shown.text, Modifier.padding(vertical = 10.dp).weight(1f, fill = false), size = TextSize.Sm, color = LocalPalette.current.foreground, maxLines = 2)
            if (shown.undo) {
                ActionButton("Undo", variant = ButtonVariant.Link, margin = PaddingValues(vertical = 4.dp)) { canvas.command(json("name" to "undo")) }
            }
        }
    }
}

/** What the canvas asks the device to feel: a tick as a line snaps, a confirmation as a link is made, a rejection as links are cut. */
fun linksHaptic(view: View, kind: String) {
    val confirms = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
    val constant = when (kind) {
        "snap" -> HapticFeedbackConstants.CLOCK_TICK
        "link" -> if (confirms) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.LONG_PRESS
        "cut" -> if (confirms) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
        else -> return
    }
    view.performHapticFeedback(constant)
}
