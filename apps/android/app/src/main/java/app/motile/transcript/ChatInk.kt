package app.motile.transcript

import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.ResolvedTextDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.isSpecified
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * How wide a chat bubble's text is: `advance`, to its widest line's last letter's advance, is what it is laid out in, and `ink`, to that
 * letter's ink plus the smallest gap left of the lines' first letters' ink, is what the bubble holds, so that the room right of the ink
 * matches the room left of it. In pixels.
 */
class ChatInk(val advance: Int, val ink: Int) {
    companion object {
        private val bounds = Rect()
        private val paints = HashMap<Int, Paint>()
        private val bearings = HashMap<Long, FloatArray>()
        private const val LARGE = 1000f

        /** The widths of texts laid out alike, each with how far its lines start right of the others'. */
        fun of(texts: List<Pair<TextLayoutResult, Int>>, density: Density, fontSize: TextUnit): ChatInk {
            var advance = 0f
            var right = 0f
            var leading = Float.MAX_VALUE
            for ((layout, start) in texts) {
                val text = layout.layoutInput.text
                for (line in 0 until layout.lineCount) {
                    val first = layout.getLineStart(line)
                    val last = layout.getLineEnd(line, visibleEnd = true) - 1
                    if (last < first) continue
                    val rightToLeft = layout.getParagraphDirection(first) == ResolvedTextDirection.Rtl
                    val (leftmost, rightmost) = if (rightToLeft) last to first else first to last
                    val lineRight = start + layout.getLineRight(line)
                    advance = maxOf(advance, lineRight)
                    right = maxOf(right, lineRight - (bearing(text, rightmost, density, fontSize)?.get(1) ?: 0f))
                    leading = minOf(leading, start + (bearing(text, leftmost, density, fontSize)?.get(0) ?: 0f))
                }
            }
            if (leading == Float.MAX_VALUE) leading = 0f
            return ChatInk(ceil(advance).toInt(), (right + leading).roundToInt().coerceAtMost(ceil(advance).toInt() + 1))
        }

        /** A plain letter's ink left of its origin and short of its advance, in pixels; none for a chip's, code's or a mark's. */
        private fun bearing(text: AnnotatedString, at: Int, density: Density, fontSize: TextUnit): FloatArray? {
            val char = text[at]
            if (char.isSurrogate() || char.isWhitespace()) return null
            if (TextMarks.all.any { text.hasStringAnnotations(it, at, at + 1) }) return null
            val styles = text.spanStyles.filter { at >= it.start && at < it.end }.map { it.item }
            if (styles.any { it.fontFamily != null || it.background.isSpecified }) return null
            val weight = styles.lastOrNull { it.fontWeight != null }?.fontWeight ?: FontWeight.Normal
            val size = styles.lastOrNull { it.fontSize.isSpecified }?.fontSize ?: fontSize
            val px = with(density) { size.toPx() }
            val unit = bearings.getOrPut(char.code.toLong() * 1000 + weight.weight) {
                val paint = paints.getOrPut(weight.weight) { Paint().apply { textSize = LARGE; typeface = Typeface.create(null, weight.weight, false) } }
                val string = char.toString()
                paint.getTextBounds(string, 0, 1, bounds)
                floatArrayOf(bounds.left / LARGE, (paint.measureText(string) - bounds.right) / LARGE)
            }
            return floatArrayOf(unit[0] * px, unit[1] * px)
        }
    }
}
