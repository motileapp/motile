package app.motile.composer

import android.graphics.Paint
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.isSpecified
import androidx.compose.ui.unit.sp
import androidx.core.content.res.ResourcesCompat
import app.motile.R
import app.motile.core.ChipKind
import app.motile.platform.Platform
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
import app.motile.ui.ImageFiles
import kotlin.math.roundToInt

/**
 * A skill a message starts, drawn as a chip in the composer: the skill's symbol and its name in the
 * skill colour, on its wash. In the text it stays its `$name`; only what is shown is the chip. The
 * side chat command a message starts with is one in the working colour, with the side chat's symbol,
 * and a thread it links to one in the working colour too, with its project's icon and its title.
 */
object SkillChip {
    val symbol = Symbol.Box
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
    fun shown(label: String, kind: ChipKind = ChipKind.Skill): String {
        val mark = symbol(kind).character ?: ""
        return "$narrowSpace$mark$noBreakSpace${label.replace(' ', noBreakSpace)}$narrowSpace"
    }

    fun symbol(kind: ChipKind): Symbol = when (kind) {
        ChipKind.Skill -> symbol
        ChipKind.Command -> Symbol.MessageSquareText
        ChipKind.Thread -> Symbol.MessageSquare
    }

    private fun Palette.chipColor(kind: ChipKind) = if (kind == ChipKind.Skill) skill else process

    /** What a thread's chip shows before its title: its project's icon file, or else the project's symbol. */
    data class ThreadIcon(val symbol: Symbol, val path: String? = null)

    /** The icon of the thread a chip links to, by the thread's id, which the store answers. A thread the client doesn't know has a thread's symbol. */
    var threadIcon: (String) -> ThreadIcon = { ThreadIcon(Symbol.MessageSquare) }

    /** The icon files asked for once, which a file that can't be read isn't asked for again. */
    private val warmed = mutableSetOf<String>()

    private val symbolPaint by lazy {
        Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = ResourcesCompat.getFont(Platform.context, R.font.lucide) }
    }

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
    fun styles(palette: Palette, kind: ChipKind = ChipKind.Skill): Pair<SpanStyle, SpanStyle> {
        val text = SpanStyle(color = palette.chipColor(kind), fontSize = textSize.fontSize, fontWeight = FontWeight.Normal)
        val mark = SpanStyle(fontFamily = lucide, fontSize = symbolSide(symbolSize).value.sp, baselineShift = BaselineShift(-0.12f))
        // A thread's symbol only keeps the room for its project's icon, which its box draws.
        return text to if (kind == ChipKind.Thread) mark.copy(color = Color.Transparent) else mark
    }

    /**
     * Draws the chip's box behind what it shows, from `start` to `end` of the shown text, on each line it lies on: from the
     * ascent of the text's font to its descent, as inline code's box is, so that the symbol has room above and below it. A
     * thread's, by its id, has its project's icon drawn in its symbol's place.
     */
    fun DrawScope.drawBox(
        layout: TextLayoutResult, start: Int, end: Int, scrolled: Float, palette: Palette, dark: Boolean,
        kind: ChipKind = ChipKind.Skill, thread: String? = null,
    ) {
        if (end <= start || end > layout.layoutInput.text.length) return
        val wash = palette.chipColor(kind).at(Opacity.ColorTint, dark)
        val edge = palette.chipColor(kind).at(Opacity.ColorTintChart, dark)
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
            if (line == firstLine && thread != null && start + 1 < end) {
                drawThreadIcon(threadIcon(thread), layout.getBoundingBox(start + 1).center.x, (top + bottom) / 2, palette.chipColor(kind))
            }
        }
    }

    /** The project's icon file in its own colours, or until it is read the project's symbol in the chip's colour, centred on `x`, `y`. */
    private fun DrawScope.drawThreadIcon(icon: ThreadIcon, x: Float, y: Float, color: Color) {
        val side = symbolSide(symbolSize).toPx()
        // Read here, so that the chip is drawn again once the file is read.
        ImageFiles.loads
        val image = ImageFiles.cached(icon.path)
        if (image != null) {
            val origin = IntOffset((x - side / 2).roundToInt(), (y - side / 2).roundToInt())
            return drawImage(image, dstOffset = origin, dstSize = IntSize(side.roundToInt(), side.roundToInt()), filterQuality = FilterQuality.High)
        }
        icon.path?.takeIf { warmed.add(it) }?.let { ImageFiles.warm(listOf(it)) }
        val character = icon.symbol.character ?: return
        val paint = symbolPaint.apply {
            textSize = side
            this.color = color.toArgb()
        }
        val width = paint.measureText(character)
        val metrics = paint.fontMetrics
        drawIntoCanvas { it.nativeCanvas.drawText(character, x - width / 2, y - (metrics.ascent + metrics.descent) / 2, paint) }
    }
}

/** A skill's `$name` in the composer's text that shows as a chip, the side chat command's or a thread's link, where it is in the text as written. */
data class ChipRange(val start: Int, val written: String, val name: String, val label: String, val kind: ChipKind = ChipKind.Skill) {
    val end: Int get() = start + written.length

    /** The thread a thread's chip links to, which is its name. */
    val threadID: String? get() = name.takeIf { kind == ChipKind.Thread }

    fun holds(text: CharSequence): Boolean = end <= text.length && text.regionMatches(start, written, 0, written.length, ignoreCase = false)
}

/**
 * The word that ends at `cursor` when it starts with `$`, `/` or `@`, which a skill or a thread
 * picked from the menu replaces: what is typed now, which the menu may not have caught up with.
 */
fun skillWord(text: String, cursor: Int): IntRange? {
    if (cursor <= 0 || cursor > text.length) return null
    val space = text.substring(0, cursor).indexOfLast { it.isWhitespace() }
    val start = space + 1
    if (start >= cursor || text[start] !in "$/@") return null
    return start until cursor
}
