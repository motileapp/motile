package app.motile.usage

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import app.motile.core.UsageModel
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.at
import kotlin.math.max
import kotlin.math.min

internal val activityChartHeight = 190.dp
private val labelGap = 6.dp

/**
 * A bar for each bucket, stacked from each source's part, the first at the bottom, over four grid
 * lines with their amounts at their end and five times under them. A finger sliding sideways
 * across it, or a tap, points at the bucket under it, which the legend then reads, and dims the
 * others.
 */
@Composable
fun ActivityChart(
    starts: List<Double>,
    series: List<Pair<Color, List<Double>>>,
    lines: List<Double>?,
    period: UsageModel.Period,
    pointed: Int?,
    amount: (Double) -> String,
    point: (Int?) -> Unit,
) {
    val palette = LocalPalette.current
    val dark = LocalDark.current
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    val labelStyle = Theme.uiDigits(TextSize.Xs).copy(color = palette.mutedForeground)
    val count = starts.size
    val highest = remember(series, count) {
        (0 until count).maxOfOrNull { index -> series.sumOf { (_, points) -> points.getOrElse(index) { 0.0 } } } ?: 0.0
    }
    val ticks = remember(highest, lines) { lines?.takeIf { it.size > 1 } ?: niceTicks(highest, 4) }
    val yLabels = remember(ticks, amount, labelStyle, measurer) { ticks.map { measurer.measure(amount(it), labelStyle) } }
    val xIndices = remember(count) { timeTicks(count, 5) }
    val xLabels = remember(xIndices, starts, period, labelStyle, measurer) {
        xIndices.map { measurer.measure(axisTime(starts[it], period), labelStyle) }
    }
    val labelWidth = yLabels.maxOfOrNull { it.size.width } ?: 0
    val gap = with(density) { labelGap.toPx() }
    val slotOf = { width: Float -> (width - labelWidth - gap) / max(count, 1) }
    Canvas(
        Modifier
            .fillMaxWidth()
            .height(activityChartHeight)
            .chartPointing(pointed, point) { at, size ->
                if (count == 0) return@chartPointing null
                (at.x / slotOf(size.width.toFloat())).toInt().coerceIn(0, count - 1)
            },
    ) {
        val xLabelHeight = xLabels.maxOfOrNull { it.size.height } ?: 0
        val top = (yLabels.firstOrNull()?.size?.height ?: 0) / 2f
        val bottom = size.height - xLabelHeight - gap
        val right = size.width - labelWidth - gap
        val slot = slotOf(size.width)
        val bar = max(1f, slot * 0.7f)
        val ceiling = ticks.last().takeIf { it > 0 } ?: 1.0
        val heightOf = { value: Double -> ((bottom - top) * (value / ceiling)).toFloat() }
        val corner = 2.dp.toPx()

        ticks.forEachIndexed { index, tick ->
            val y = bottom - heightOf(tick)
            drawLine(palette.border, Offset(0f, y), Offset(right, y), strokeWidth = 1.dp.toPx())
            val label = yLabels[index]
            drawText(label, topLeft = Offset(right + gap, y - label.size.height / 2f))
        }
        xIndices.forEachIndexed { index, at ->
            val label = xLabels[index]
            val x = (slot * (at + 0.5f) - label.size.width / 2f).coerceIn(0f, max(0f, right - label.size.width))
            drawText(label, topLeft = Offset(x, bottom + gap))
        }
        for (index in 0 until count) {
            val dimmed = pointed != null && pointed != index
            val left = slot * (index + 0.5f) - bar / 2
            val parts = series.map { (color, points) -> color to heightOf(points.getOrElse(index) { 0.0 }) }
            val shown = parts.indices.filter { parts[it].second >= 1.dp.toPx() }
            var base = bottom
            for ((order, part) in parts.withIndex()) {
                val (color, height) = part
                base -= height
                if (order !in shown) continue
                val upper = order == shown.last()
                val round = if (upper) min(corner, min(bar / 2, height)) else 0f
                val top = CornerRadius(round)
                val gap = if (upper) 0f else 1.dp.toPx()
                val segment =
                    RoundRect(Rect(left, base + gap, left + bar, base + height), top, top, CornerRadius.Zero, CornerRadius.Zero)
                drawPath(Path().apply { addRoundRect(segment) }, if (dimmed) color.at(Opacity.Disabled, dark) else color)
            }
        }
    }
}
