package app.motile.transcript

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.unit.Constraints
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** How a table's columns share the width it has, as a browser's automatic table layout does. */
object TableColumns {
    /**
     * Each column's width from its `least`, its widest word, and its `most`, its widest cell on one line. Columns that all fit take
     * their most, and share the rest when the table `stretches`, unless `available` has no limit; when only their least fit, they
     * share what is left by how much more each wants; otherwise each takes its most up to its cap, never under its least, and the
     * table scrolls.
     */
    fun widths(least: FloatArray, most: FloatArray, available: Int, caps: List<Float>, stretches: Boolean): IntArray {
        val columns = least.size
        if (columns == 0) return IntArray(0)
        val width = available.toFloat()
        val totalMost = most.sum()
        val totalLeast = least.sum()
        val grows = stretches && available != Constraints.Infinity
        val fills = (totalMost <= width && grows) || (totalMost > width && totalLeast <= width)
        val shares = FloatArray(columns) { column ->
            when {
                totalMost <= width && !grows -> most[column]
                totalMost <= width -> most[column] + (width - totalMost) * (if (totalMost > 0) most[column] / totalMost else 1f / columns)
                totalLeast <= width -> {
                    val spread = (0 until columns).sumOf { (most[it] - least[it]).toDouble() }.toFloat()
                    least[column] + if (spread > 0) (width - totalLeast) * (most[column] - least[column]) / spread else 0f
                }
                else -> max(least[column], min(most[column], caps[column]))
            }
        }
        var reached = 0.0
        var edge = 0
        val widths = IntArray(columns) { column ->
            reached += shares[column].toDouble()
            val next = reached.roundToInt()
            (next - edge).also { edge = next }
        }
        if (fills) widths[columns - 1] += available - widths.sum()
        return widths
    }
}

/** The width a table has, which the sideways scroll inside it hides from it. */
class TableRoom {
    var width by mutableIntStateOf(0)

    /** The width a parent asks the table's size at, which doesn't lay it out again. */
    var probe: Int? = null

    val shown: Int get() = probe ?: width
}

/** Tells `room` the width the table has. Put it before the table's `horizontalScroll`. */
fun Modifier.tellsTableRoom(room: TableRoom): Modifier = then(TableRoomModifier(room))

private class TableRoomModifier(val room: TableRoom) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        room.width = constraints.maxWidth
        val placeable = measurable.measure(constraints)
        return layout(placeable.width, placeable.height) { placeable.place(0, 0) }
    }

    // Left out, the widths would run `measure` with no limit, which changes the room and has a row lay itself out again on every frame.
    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        asked(Constraints.Infinity) { measurable.maxIntrinsicWidth(height) }

    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int =
        asked(Constraints.Infinity) { measurable.minIntrinsicWidth(height) }

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        asked(width) { measurable.maxIntrinsicHeight(width) }

    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int =
        asked(width) { measurable.minIntrinsicHeight(width) }

    private inline fun asked(width: Int, size: () -> Int): Int {
        room.probe = width
        try {
            return size()
        } finally {
            room.probe = null
        }
    }

    override fun equals(other: Any?): Boolean = other is TableRoomModifier && other.room === room

    override fun hashCode(): Int = System.identityHashCode(room)
}
