package app.motile.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.scaleIn
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.shadow
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** The room a dropdown leaves around its card for the shadow, and between its button and itself. */
private val shadowRoom = ShadowSize.Md.blur.dp
private val gap = 6.dp

/** The transcript's column that what opens from a button in it keeps to. */
class DropdownColumn {
    internal var place: LayoutCoordinates? = null

    /** Where the column is across the window. */
    internal val across: IntRange?
        get() = place?.takeIf { it.isAttached }?.let {
            val left = it.positionInWindow().x.roundToInt()
            left..left + it.size.width
        }
}

val LocalDropdownColumn = compositionLocalOf<DropdownColumn?> { null }

/** Makes the view the column of [column]. */
fun Modifier.dropdownColumn(column: DropdownColumn): Modifier = onPlaced { column.place = it }

/**
 * The left edge of a card [width] wide: at the button's leading edge, or as far in as lines the card up with its trailing one where that keeps
 * more of the card inside [column], and slid into the column where it still leaves it but fits.
 */
internal fun dropdownLeft(button: IntRect, width: Int, column: IntRange?): Int {
    if (column == null) return button.left
    val trailing = button.right - width
    fun inside(left: Int) = min(left + width, column.last) - max(left, column.first)
    val left = if (inside(trailing) > inside(button.left)) trailing else button.left
    if (width > column.last - column.first) return left
    return left.coerceIn(column.first, column.last - width)
}

/**
 * The look of what drops from a button or lies over the window: the popover's colour, a line
 * around it and a faint shadow under it. What is inside lies on the popover. Its corners are
 * concentric with the lights of a dropdown's rows, [DropdownList.padding] in from them.
 */
@Composable
fun DropdownCard(modifier: Modifier = Modifier, radius: Dp = DropdownList.radius, content: @Composable ColumnScope.() -> Unit) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(radius)
    Column(
        modifier
            .shadow(ShadowSize.Md, shape)
            .clip(shape)
            .background(palette.popover, shape)
            .border(1.dp, palette.borderPopover, shape),
    ) {
        CompositionLocalProvider(LocalSurface provides Surface.Popover, LocalRow provides null) { content() }
    }
}

/**
 * Drops `content` from the view it lies in, under it, or above it where there is no room below,
 * over everything else. A press anywhere else closes it, and so does back or Esc. `at` puts it at a
 * point of the view instead, as a menu held open on a row is. It takes the keys while open, and
 * gives them to `onKey` first; what had them gets them back once it closes. In a transcript it
 * lines up with the view's edge that keeps more of it in the column. Its words stay out of the
 * selection of what it drops from, which can't reach into another window.
 */
@Composable
fun Dropdown(expanded: Boolean, onDismiss: () -> Unit, at: IntOffset? = null, onKey: ((KeyEvent) -> Boolean)? = null, content: @Composable () -> Unit) {
    if (!expanded) return
    val density = LocalDensity.current
    val room = with(density) { shadowRoom.roundToPx() }
    val space = with(density) { gap.roundToPx() }
    val column = LocalDropdownColumn.current
    val position = remember(at, room, space, column) { DropdownPosition(at, room, space, column) }
    val shown = remember { MutableTransitionState(false).apply { targetState = true } }
    Popup(popupPositionProvider = position, onDismissRequest = onDismiss, properties = PopupProperties(focusable = true)) {
        AnimatedVisibility(
            shown,
            enter = fadeIn(tween(120)) + scaleIn(tween(120), initialScale = 0.96f, transformOrigin = TransformOrigin(0f, 0f)),
        ) {
            val focus = remember { FocusRequester() }
            Column(
                Modifier
                    .onPreviewKeyEvent { event -> onKey?.invoke(event) == true || dismissesOnEscape(event, onDismiss) }
                    .focusRequester(focus)
                    .focusable()
                    .padding(shadowRoom),
            ) { CompositionLocalProvider(LocalDropdownColumn provides null) { DisableSelection { content() } } }
            LaunchedEffect(focus) { focus.requestFocus() }
        }
    }
}

private fun dismissesOnEscape(event: KeyEvent, onDismiss: () -> Unit): Boolean {
    if (event.key != Key.Escape) return false
    if (event.type == KeyEventType.KeyDown) onDismiss()
    return true
}

private class DropdownPosition(val at: IntOffset?, val room: Int, val gap: Int, val column: DropdownColumn?) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        val point = at?.let { IntOffset(anchorBounds.left + it.x, anchorBounds.top + it.y) }
        val left = (point?.x ?: dropdownLeft(anchorBounds, popupContentSize.width - 2 * room, column?.across)) - room
        val x = left.coerceIn(0, max(0, windowSize.width - popupContentSize.width))
        val below = (point?.y ?: anchorBounds.bottom) + gap - room
        val above = (point?.y ?: anchorBounds.top) - gap + room - popupContentSize.height
        val y = when {
            below + popupContentSize.height <= windowSize.height -> below
            above >= 0 -> above
            else -> max(0, windowSize.height - popupContentSize.height)
        }
        return IntOffset(x, y)
    }
}
