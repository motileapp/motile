package app.motile.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.isFinite
import app.motile.theme.LocalForeground
import app.motile.theme.TextSize
import app.motile.theme.Theme
import kotlin.math.ceil

/**
 * Text whose lines come out about as long as each other where it wraps. Text cut at [maxLines] fills them instead. What sizes
 * itself to it gets the width of its lines as they wrap in [room], or of its one line without it.
 */
@Composable
fun BalancedText(
    text: String,
    modifier: Modifier = Modifier,
    size: TextSize = TextSize.Sm,
    weight: FontWeight = FontWeight.Normal,
    color: Color = LocalForeground.current,
    maxLines: Int = Int.MAX_VALUE,
    room: Dp = Dp.Infinity,
) {
    val measurer = rememberTextMeasurer()
    val style = Theme.ui(size, weight)
    val balanced = remember(measurer, text, style, maxLines, room) {
        BalancedLines(room) { width -> measurer.balancedWidth(AnnotatedString(text), style, width, maxLines) }
    }
    Text(text, modifier.then(balanced), color = color, style = style, maxLines = maxLines)
}

/** Lays its text out in the width [balanced] finds for the room it has, or for [room] where it is asked how wide it would be. */
private class BalancedLines(private val room: Dp, private val balanced: (Int) -> Int) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val width = if (constraints.hasBoundedWidth) balanced(constraints.maxWidth) else constraints.maxWidth
        val placeable = measurable.measure(constraints.copy(minWidth = 0, maxWidth = width))
        return layout(placeable.width.coerceAtLeast(constraints.minWidth), placeable.height) { placeable.placeRelative(0, 0) }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int {
        val natural = measurable.maxIntrinsicWidth(height)
        if (!room.isFinite || natural <= room.roundToPx()) return natural
        return balanced(room.roundToPx())
    }
}

/**
 * The narrowest whole width up to `maxWidth`, in pixels, that wraps the text in no more lines than
 * `maxWidth` does and keeps its longest word whole, so that its lines come out about as long as each
 * other, as CSS's `text-wrap: balance`. Text of more than `maxLines` keeps `maxWidth`.
 */
fun TextMeasurer.balancedWidth(text: AnnotatedString, style: TextStyle, maxWidth: Int, maxLines: Int = Int.MAX_VALUE): Int {
    fun laid(width: Int) = measure(text, style, constraints = Constraints(maxWidth = width), skipCache = true)
    val widest = laid(maxWidth)
    val most = widest.lineCount
    if (most <= 1 || most > maxLines) return maxWidth
    var narrow = ceil(widest.multiParagraph.minIntrinsicWidth).toInt() - 1
    var wide = maxWidth
    while (wide - narrow > 1) {
        val middle = (narrow + wide) / 2
        if (laid(middle).lineCount > most) narrow = middle else wide = middle
    }
    return wide
}
