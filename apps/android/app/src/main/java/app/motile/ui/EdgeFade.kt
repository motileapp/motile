package app.motile.ui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.platform.scaled
import kotlin.math.min

/** A scroll view's mask that fades its content out at an edge with more behind it, the further the more is hidden, up to `length`. */
object EdgeFade {
    val length = scaled(24f).dp
    /** At the sides of what scrolls sideways, such as a table: less, as what it fades is a column's edge. */
    val side = scaled(16f).dp
}

/**
 * Fades what scrolls sideways out at a side with more past it. Put it before the `horizontalScroll` of the same state. What is drawn
 * up to `overhang` past its top and bottom still shows, as the underline of a tab on the line under its strip. The fade is at its
 * strongest once `ramp` is hidden, or all there is to scroll.
 */
fun Modifier.fadesHiddenSides(state: ScrollState, length: Dp = EdgeFade.side, overhang: Dp = 0.dp, ramp: Dp = length): Modifier =
    sideFade({ state.value.toFloat() }, { (state.maxValue - state.value).toFloat() }, length, overhang, ramp)

/** Fades a lazy row out at a side with more past it, as `fadesHiddenSides` does what scrolls with a `ScrollState`. */
fun Modifier.fadesHiddenSides(state: LazyListState, length: Dp = EdgeFade.side, overhang: Dp = 0.dp, ramp: Dp = length): Modifier =
    sideFade({ state.hiddenBefore() }, { state.hiddenAfter() }, length, overhang, ramp)

/** How much of the list is hidden before its start, in pixels: a lot when its first row is. */
private fun LazyListState.hiddenBefore(): Float =
    if (firstVisibleItemIndex > 0) Float.MAX_VALUE else firstVisibleItemScrollOffset.toFloat()

/** How much of the list is hidden past its end, in pixels: a lot when its last row is. */
private fun LazyListState.hiddenAfter(): Float {
    val info = layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return 0f
    if (last.index < info.totalItemsCount - 1) return Float.MAX_VALUE
    return (last.offset + last.size - info.viewportEndOffset + info.afterContentPadding).coerceAtLeast(0).toFloat()
}

private fun Modifier.sideFade(before: () -> Float, after: () -> Float, length: Dp, overhang: Dp, ramp: Dp): Modifier =
    drawWithContent {
        val hiddenBefore = before()
        val hiddenAfter = after()
        if (size.width <= 0f || (hiddenBefore <= 0f && hiddenAfter <= 0f)) return@drawWithContent drawContent()
        val fade = length.toPx()
        val edge = min(0.5f, fade / size.width)
        val full = min(ramp.toPx(), hiddenBefore + hiddenAfter)
        val start = 1f - min(1f, hiddenBefore / full)
        val end = 1f - min(1f, hiddenAfter / full)
        val mask = Brush.horizontalGradient(
            0f to Color.Black.copy(alpha = start),
            edge to Color.Black,
            1f - edge to Color.Black,
            1f to Color.Black.copy(alpha = end),
        )
        val over = overhang.toPx()
        val area = Rect(0f, -over, size.width, size.height + over)
        drawContext.canvas.saveLayer(area, Paint())
        drawContent()
        drawRect(mask, topLeft = area.topLeft, size = area.size, blendMode = BlendMode.DstIn)
        drawContext.canvas.restore()
    }

/**
 * Fades the content out at its top and bottom by how much is hidden past each, in pixels, read as it draws. Given `fill`, the
 * opaque colour under it, it draws that over the edges instead, which needs no layer of its own.
 */
fun Modifier.edgeFade(above: () -> Float, below: () -> Float, length: Dp = EdgeFade.length, fill: Color? = null): Modifier =
    if (fill != null) edgeVeil(above, below, length, fill) else edgeMask(above, below, length)

private fun Modifier.edgeMask(above: () -> Float, below: () -> Float, length: Dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            val fade = length.toPx()
            if (size.height <= 0f) return@drawWithContent
            val edge = min(0.5f, fade / size.height)
            val top = 1f - min(1f, above() / fade)
            val bottom = 1f - min(1f, below() / fade)
            val mask = Brush.verticalGradient(
                0f to Color.Black.copy(alpha = top),
                edge to Color.Black,
                1f - edge to Color.Black,
                1f to Color.Black.copy(alpha = bottom),
            )
            drawRect(mask, blendMode = BlendMode.DstIn)
        }

private fun Modifier.edgeVeil(above: () -> Float, below: () -> Float, length: Dp, fill: Color): Modifier =
    drawWithContent {
        drawContent()
        if (size.height <= 0f) return@drawWithContent
        val fade = length.toPx()
        val band = min(fade, size.height / 2)
        val clear = fill.copy(alpha = 0f)
        val top = min(1f, above() / fade)
        if (top > 0f) {
            drawRect(Brush.verticalGradient(0f to fill.copy(alpha = top), 1f to clear, endY = band), size = Size(size.width, band))
        }
        val bottom = min(1f, below() / fade)
        if (bottom <= 0f) return@drawWithContent
        val from = size.height - band
        drawRect(
            Brush.verticalGradient(0f to clear, 1f to fill.copy(alpha = bottom), startY = from, endY = size.height),
            topLeft = Offset(0f, from),
            size = Size(size.width, band),
        )
    }

/** Fades a scrolling column out at an edge with more behind it. Put it before the `verticalScroll` of the same state. */
fun Modifier.fadesHiddenEdges(state: ScrollState, length: Dp = EdgeFade.length, fill: Color? = null): Modifier =
    edgeFade(above = { state.value.toFloat() }, below = { (state.maxValue - state.value).toFloat() }, length, fill)

/** Fades a lazy list out at an edge with more behind it. */
fun Modifier.fadesHiddenEdges(state: LazyListState): Modifier = edgeFade(
    above = { state.hiddenBefore() },
    below = { state.hiddenAfter() },
)

/** Fades content out under a top bar `top` tall, as the transcript does, but for a strip `keep` wide at the end, where a scroll indicator stands. */
fun Modifier.fadesUnderTopBar(top: Dp, keep: Dp = 0.dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            val start = top.toPx()
            val end = start + 20.dp.toPx()
            val kept = keep.toPx()
            val width = size.width - kept
            drawRect(Color.Transparent, size = Size(width, start), blendMode = BlendMode.Clear)
            drawRect(
                Brush.verticalGradient(0f to Color.Transparent, 1f to Color.Black, startY = start, endY = end),
                topLeft = Offset(0f, start),
                size = Size(width, end - start),
                blendMode = BlendMode.DstIn,
            )
        }
