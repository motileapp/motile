package app.motile.composer

import android.graphics.Paint
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.isSpecified
import androidx.compose.ui.unit.sp
import app.motile.R
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.at
import app.motile.theme.fontSize
import app.motile.theme.symbolSide

/**
 * A skill a message starts, drawn as a chip in the composer: the skill's symbol and its name in the
 * skill colour, on its wash. In the text it stays its `$name`; only what is shown is the chip. The
 * side chat command a message starts with is one in the primary colour, with the side chat's symbol.
 */
object SkillChip {
    val symbol = Symbol.Box
    private val commandSymbol = Symbol.MessageSquareText
    private val textSize = TextSize.Sm
    /** Smaller than the icon for its text, to keep clear of the box's edges, which hug the text. */
    private val symbolSize = IconSize.Sm
    val radius = Radius.xs
    /** Measures the system's font, which the text around a chip is in. */
    private val measure = Paint()

    private val lucide = FontFamily(Font(R.font.lucide))
    private const val narrowSpace = ' '
    private const val noBreakSpace = ' '

    /**
     * What the chip shows in place of its `$name`: the room before its symbol, the symbol, the name
     * and the room after it, on one line.
     */
    fun shown(label: String, command: Boolean = false): String {
        val mark = (if (command) commandSymbol else symbol).character ?: ""
        return "$narrowSpace$mark$noBreakSpace${label.replace(' ', noBreakSpace)}$narrowSpace"
    }

    private fun Palette.chipColor(command: Boolean) = if (command) primary else skill

    /** The room before the chip's symbol, less than the padding: its drawing leaves room of its own. */
    private const val symbolInset = 3f

    /**
     * The style of the room before the chip's symbol, its first character: a narrow space, spaced to
     * [symbolInset] wide. A letter's spacing falls half before it and half after, inside the chip's box.
     */
    val leadStyle: SpanStyle by lazy {
        val narrow = Paint().apply { textSize = 100f }.measureText(narrowSpace.toString()) / 100f
        SpanStyle(letterSpacing = (symbolInset / textSize.fontSize.value - narrow).em)
    }

    /** The style of what the chip shows, and of its symbol, the second character of it. */
    fun styles(palette: Palette, command: Boolean = false): Pair<SpanStyle, SpanStyle> {
        val text = SpanStyle(color = palette.chipColor(command), fontSize = textSize.fontSize, fontWeight = FontWeight.Normal)
        val mark = SpanStyle(fontFamily = lucide, fontSize = symbolSide(symbolSize).value.sp, baselineShift = BaselineShift(-0.12f))
        return text to mark
    }

    /**
     * Draws the chip's box behind what it shows, from `start` to `end` of the shown text, on each line it lies on: from the
     * ascent of the text's font to its descent, as inline code's box is, so that the symbol has room above and below it.
     */
    fun DrawScope.drawBox(layout: TextLayoutResult, start: Int, end: Int, scrolled: Float, palette: Palette, dark: Boolean, command: Boolean = false) {
        if (end <= start || end > layout.layoutInput.text.length) return
        val wash = palette.chipColor(command).at(Opacity.ColorTint, dark)
        val edge = palette.chipColor(command).at(Opacity.ColorTintChart, dark)
        measure.textSize = (layout.layoutInput.style.fontSize.takeIf { it.isSpecified } ?: Theme.proseSize).toPx()
        val font = measure.fontMetrics
        val corner = CornerRadius(radius.toPx())
        val firstLine = layout.getLineForOffset(start)
        val lastLine = layout.getLineForOffset(end - 1)
        for (line in firstLine..lastLine) {
            val left = if (line == firstLine) layout.getBoundingBox(start).left else layout.getLineLeft(line)
            val right = if (line == lastLine) layout.getBoundingBox(end - 1).right else layout.getLineRight(line)
            val baseline = layout.getLineBaseline(line) - scrolled
            val top = baseline + font.ascent
            val bottom = baseline + font.descent
            if (right <= left || bottom <= top) continue
            val half = 0.5.dp.toPx()
            val origin = Offset(left + half, top + half)
            val size = Size(right - left - half * 2, bottom - top - half * 2)
            drawRoundRect(wash, origin, size, corner)
            drawRoundRect(edge, origin, size, corner, style = Stroke(1.dp.toPx()))
        }
    }
}

/** A skill's `$name` in the composer's text that shows as a chip, or the side chat command's, where it is in the text as written. */
data class ChipRange(val start: Int, val written: String, val name: String, val label: String, val command: Boolean = false) {
    val end: Int get() = start + written.length

    fun holds(text: CharSequence): Boolean = end <= text.length && text.regionMatches(start, written, 0, written.length, ignoreCase = false)
}

/**
 * The word that ends at `cursor` when it starts with `$`, `/` or `@`, which a skill or a side chat
 * picked from the menu replaces: what is typed now, which the menu may not have caught up with.
 */
fun skillWord(text: String, cursor: Int): IntRange? {
    if (cursor <= 0 || cursor > text.length) return null
    val space = text.substring(0, cursor).indexOfLast { it.isWhitespace() }
    val start = space + 1
    if (start >= cursor || text[start] !in "$/@") return null
    return start until cursor
}
