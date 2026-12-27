package app.motile.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.node.LayoutModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/*
 * Compose throws for sizes it can't hold: Constraints share 31 bits between a width and a height, and
 * a layout ends at 16,777,215 pixels. A program may ask for any size, so its sizes come through here
 * on their way to Compose. What Compose can hold passes unchanged.
 */

/** The longest side Constraints hold, beside another of up to 8,190 pixels. */
const val LONGEST_SIDE = 262_142

/** The largest size a program's layout says it has, with room under Compose's own limit for what pads it. */
const val LARGEST_SIZE = 16_000_000

/** Constraints for a child of a program's layout. Where the heights don't fit beside the width, the child is as tall as its content. */
fun reach(minWidth: Int = 0, maxWidth: Int = Constraints.Infinity, minHeight: Int = 0, maxHeight: Int = Constraints.Infinity): Constraints {
    val held = Constraints.fitPrioritizingWidth(minWidth, maxWidth, minHeight, maxHeight)
    return if (held.maxHeight == maxHeight) held else held.copy(maxHeight = Constraints.Infinity)
}

/** Constraints for exactly this size, or as much of its height as fits beside its width. */
fun held(width: Int, height: Int): Constraints = Constraints.fitPrioritizingWidth(width, width, height, height)

/** The sum of sizes, `gap` apart, at most the largest a layout can be. */
fun List<Int>.total(gap: Int = 0): Int =
    (sumOf { it.toLong() } + gap.toLong() * max(0, size - 1)).coerceIn(0, LARGEST_SIZE.toLong()).toInt()

/** The pixels of a length in points, at most the longest side. */
fun Density.reachPx(points: Float): Float = min(points * density, LONGEST_SIDE.toFloat())

/** A length in points, at most the longest side. */
fun Density.reachDp(points: Float): Dp = min(points, LONGEST_SIDE / density).dp

private fun widthAt(height: Int): Int = if (height > LONGEST_SIDE) Constraints.Infinity else height

/**
 * Has a part of a program ask and answer only sizes that Compose holds. One that `holdsLines` is asked how tall it is
 * without a limit at the longest side when its line is longer. What holds other parts leaves that to them: asking for
 * its width first would double the work at every level.
 */
fun Modifier.withinReach(holdsLines: Boolean = false): Modifier = then(WithinReach(holdsLines))

private data class WithinReach(val holdsLines: Boolean) : ModifierNodeElement<WithinReachNode>() {
    override fun create() = WithinReachNode(holdsLines)

    override fun update(node: WithinReachNode) {
        node.holdsLines = holdsLines
    }
}

/**
 * Counts the measurings of programs' parts: one lasts from the outermost part's start to its end, and what a part asks of
 * another meanwhile has one answer.
 */
private object Measuring {
    private var depth = 0
    var count = 0
        private set

    inline fun <T> during(block: () -> T): T {
        if (depth == 0) count += 1
        depth += 1
        try {
            return block()
        } finally {
            depth -= 1
        }
    }
}

private enum class Asked { MaxWidth, MinWidth, MaxHeight, MinHeight }

/**
 * Remembers its answers for the measuring they were asked in. What holds a part asks it several times, and each time the part
 * would ask all it holds again: the work would multiply at every level.
 */
private class WithinReachNode(var holdsLines: Boolean) : Modifier.Node(), LayoutModifierNode {
    private val answers = HashMap<Pair<Asked, Int>, Int>()
    private var answeredIn = 0

    private inline fun answer(asked: Asked, side: Int, ask: () -> Int): Int = Measuring.during {
        if (answeredIn != Measuring.count) {
            answers.clear()
            answeredIn = Measuring.count
        }
        answers.getOrPut(asked to side) { min(ask(), LARGEST_SIZE) }
    }

    private fun widthFor(measurable: IntrinsicMeasurable, width: Int): Int = when {
        width != Constraints.Infinity -> min(width, LONGEST_SIDE)
        holdsLines && measurable.maxIntrinsicWidth(width) > LONGEST_SIDE -> LONGEST_SIDE
        else -> width
    }

    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val placeable = Measuring.during { measurable.measure(constraints) }
        return layout(placeable.width, placeable.height) { placeable.place(0, 0) }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        answer(Asked.MaxWidth, height) { measurable.maxIntrinsicWidth(widthAt(height)) }

    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        answer(Asked.MinWidth, height) { measurable.minIntrinsicWidth(widthAt(height)) }

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        answer(Asked.MaxHeight, width) { measurable.maxIntrinsicHeight(widthFor(measurable, width)) }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        answer(Asked.MinHeight, width) { measurable.minIntrinsicHeight(widthFor(measurable, width)) }
}

/** Compose's `aspectRatio`, as large as Constraints hold. */
fun Modifier.aspectWithinReach(aspect: Float): Modifier = then(AspectWithinReach(aspect))

private data class AspectWithinReach(val aspect: Float) : LayoutModifier {
    private fun widthOf(height: Int): Int = if (height == Constraints.Infinity) height else (height * aspect).roundToInt()

    private fun heightOf(width: Int): Int = if (width == Constraints.Infinity) width else (width / aspect).roundToInt()

    /** The size Compose picks: the first within the constraints, else the first there is. */
    private fun Constraints.size(): IntSize? {
        val sizes = listOf(
            IntSize(maxWidth, heightOf(maxWidth)), IntSize(widthOf(maxHeight), maxHeight),
            IntSize(minWidth, heightOf(minWidth)), IntSize(widthOf(minHeight), minHeight),
        ).filter { it.width in 1..<Constraints.Infinity && it.height in 1..<Constraints.Infinity }
        return sizes.firstOrNull { it.width in minWidth..maxWidth && it.height in minHeight..maxHeight } ?: sizes.firstOrNull()
    }

    private fun held(size: IntSize): Constraints {
        val held = held(size.width, size.height)
        if (held.maxWidth == size.width && held.maxHeight == size.height) return held
        return held(NARROW_SIDE, heightOf(NARROW_SIDE))
    }

    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val placeable = measurable.measure(constraints.size()?.let { held(it) } ?: constraints)
        return layout(placeable.width, placeable.height) { placeable.placeRelative(0, 0) }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        if (height == Constraints.Infinity) measurable.maxIntrinsicWidth(height) else widthOf(height)

    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        if (height == Constraints.Infinity) measurable.minIntrinsicWidth(height) else widthOf(height)

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        if (width == Constraints.Infinity) measurable.maxIntrinsicHeight(width) else heightOf(width)

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        if (width == Constraints.Infinity) measurable.minIntrinsicHeight(width) else heightOf(width)
}

/** The widest a side can be with the longest beside it. */
private const val NARROW_SIDE = 8_190

/** Exactly [height] tall whatever its parent offers, its top at the parent's top where it is taller than its room, where Compose centres it. */
fun Modifier.heightFromTop(height: Dp): Modifier = then(HeightFromTop(height))

private data class HeightFromTop(val height: Dp) : LayoutModifier {
    private fun Density.px() = height.roundToPx().coerceIn(0, LONGEST_SIDE)

    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val tall = px()
        val placeable = measurable.measure(Constraints.fitPrioritizingWidth(constraints.minWidth, constraints.maxWidth, tall, tall))
        val room = placeable.height.coerceIn(constraints.minHeight, constraints.maxHeight)
        return layout(placeable.width, room) { placeable.place(0, max(0, room - placeable.height) / 2) }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = measurable.maxIntrinsicWidth(px())
    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = measurable.minIntrinsicWidth(px())
    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = px()
    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = px()
}

/** Compose's `height`, for one that may not fit beside the width. */
fun Modifier.heightWithinReach(height: Dp): Modifier = then(HeightWithinReach(height))

private data class HeightWithinReach(val height: Dp) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val tall = height.roundToPx().coerceIn(constraints.minHeight, constraints.maxHeight)
        val placeable = measurable.measure(reach(constraints.minWidth, constraints.maxWidth, tall, tall))
        return layout(placeable.width, placeable.height) { placeable.placeRelative(0, 0) }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = measurable.maxIntrinsicWidth(height)
    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = measurable.minIntrinsicWidth(height)
    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = height.roundToPx()
    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = height.roundToPx()
}

/** A size in points, as much of it as Constraints hold. */
fun Density.sizeWithinReach(width: Float, height: Float): DpSize {
    val (wide, tall) = max(0, width.dp.roundToPx()) to max(0, height.dp.roundToPx())
    val held = held(wide, tall)
    if (held.maxWidth == wide && held.maxHeight == tall) return DpSize(width.dp, height.dp)
    return DpSize(held.maxWidth.toDp(), held.maxHeight.toDp())
}

/** Compose's `Column` for a program's parts, however tall they are together. */
@Composable
fun TallColumn(modifier: Modifier = Modifier, spacing: Dp = 0.dp, content: @Composable () -> Unit) {
    Layout(content, modifier, StackPolicy(spacing))
}

private data class StackPolicy(val spacing: Dp) : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val gap = spacing.roundToPx()
        var used = 0
        val placeables = measurables.map { measurable ->
            val left = if (constraints.hasBoundedHeight) max(0, constraints.maxHeight - used) else Constraints.Infinity
            measurable.measure(reach(maxWidth = constraints.maxWidth, maxHeight = left)).also { used = listOf(used, it.height, gap).total() }
        }
        val width = max(constraints.minWidth, placeables.maxOfOrNull { it.width } ?: 0)
        val height = placeables.map { it.height }.total(gap)
        return layout(width, height.coerceIn(constraints.minHeight, constraints.maxHeight)) {
            var y = 0
            for (placeable in placeables) {
                placeable.placeRelative(0, y)
                y += placeable.height + gap
            }
        }
    }

    /** As Compose's `Column` asks it: each child's width beside the height it has on one line. */
    private fun widest(measurables: List<IntrinsicMeasurable>, height: Int, width: IntrinsicMeasurable.(Int) -> Int): Int =
        measurables.maxOfOrNull { child -> child.width(min(widthAt(child.maxIntrinsicHeight(Constraints.Infinity)), height)) } ?: 0

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurables: List<IntrinsicMeasurable>, height: Int): Int =
        widest(measurables, height) { maxIntrinsicWidth(it) }

    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurables: List<IntrinsicMeasurable>, height: Int): Int =
        widest(measurables, height) { minIntrinsicWidth(it) }

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.map { it.maxIntrinsicHeight(width) }.total(spacing.roundToPx())

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.map { it.minIntrinsicHeight(width) }.total(spacing.roundToPx())
}
