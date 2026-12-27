package app.motile.composer

import android.graphics.Paint
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.ResolvedTextDirection
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.isSpecified
import androidx.compose.ui.unit.sp
import androidx.core.content.res.ResourcesCompat
import app.motile.R
import app.motile.core.ChipMention
import app.motile.core.ChipKind
import app.motile.core.ChipQuote
import app.motile.core.MemberMention
import app.motile.core.ModelMention
import app.motile.core.ServerMention
import app.motile.core.SkillSpan
import app.motile.core.linkAddress
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.at
import app.motile.theme.fontSize
import app.motile.transcript.Stretch
import app.motile.transcript.stretches
import app.motile.ui.ImageFiles
import app.motile.ui.color
import app.motile.ui.drawFace
import app.motile.ui.drawSymbol
import app.motile.ui.symbol
import kotlin.math.max
import kotlin.math.min
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * A skill a message starts, drawn as a chip in the composer: the skill's symbol and its name in the
 * skill colour, on its wash. In the text it stays its `$name`; only what is shown is the chip. The
 * command of Motile's own a message starts with is one in the working colour, with the side chat's or
 * the fork's symbol, and a thread it links to one in the working colour too, with its project's icon and its title. A
 * reply it quotes or answers is one like a thread's, with the quote's or the reply's symbol, a
 * file a reply points at one with the file symbol, a model a message names one in the text's
 * colour, with its agent's logo, and so is a server it names, with the server's icon. A group chat's
 * member it @mentions is one in the bot's colour, with its face, and a file attached to the message that
 * it marks is one in the working colour, with its kind's symbol.
 */
object SkillChip {
    val symbol = Symbol.Box
    private val textSize = TextSize.Sm
    val radius = Radius.xs
    /** Measures the system's font, which the text around a chip is in. */
    private val measure = Paint()

    private val lucide = FontFamily(Font(R.font.lucide))
    private const val narrowSpace = ' '
    private const val noBreakSpace = ' '

    /**
     * What the chip shows in place of its `$name`: the room before its symbol, the symbol, the name and the room after it, on one
     * line. A mark that no one sees at either end keeps the rooms off the ends of a line, where Android 15 takes half a letter's
     * spacing away. In a line that has letters that read from right to left, the marks keep the rooms beside the name too, and the
     * symbol from saying which way the line reads.
     */
    fun shown(label: String, kind: ChipKind = ChipKind.Skill, readsRightToLeft: Boolean = false): String {
        // A symbol drawn rather than set from the font, as a member's face, keeps its character's place, which no one sees.
        val mark = symbol(kind).character ?: noBreakSpace.toString()
        val name = label.replace(' ', noBreakSpace).replace(punctuation, "$0$wordJoiner")
        if (!readsRightToLeft) return "$edgeMark$narrowSpace$mark$noBreakSpace$name$narrowSpace$edgeMark"
        val marks = label.mapNotNull(::directionMark).ifEmpty { listOf(neutralMark) }
        return "${marks.first()}$narrowSpace$isolate$mark\u2069$noBreakSpace$name$narrowSpace${marks.last()}"
    }

    /** What the chip shows in the `text` it stands in. */
    fun shown(chip: SkillSpan, text: String, kind: ChipKind = chip.kind): String {
        val start = text.lastIndexOf('\n', chip.start - 1) + 1
        val end = text.indexOf('\n', chip.start).takeIf { it >= 0 } ?: text.length
        val readsRightToLeft = (text.substring(start, end) + chip.label).any { directionMark(it) in listOf(rightToLeftMark, arabicMark) }
        return shown(chip.label, kind, readsRightToLeft)
    }

    /** A mark a line breaks beside exactly where it does beside the narrow space. */
    private const val edgeMark = '\u034f'
    private const val isolate = '\u2068'
    private const val neutralMark = '\u2060'
    private const val leftToRightMark = '\u200e'
    private const val rightToLeftMark = '\u200f'
    private const val arabicMark = '\u061c'

    private const val wordJoiner = '\u2060'
    /** What a line may break after within a name, as a hyphen or "…". */
    private val punctuation = Regex("\\p{P}")

    /** The mark that reads the way the letter does, or none for what isn't a letter. */
    private fun directionMark(letter: Char): Char? = when (Character.getDirectionality(letter)) {
        Character.DIRECTIONALITY_LEFT_TO_RIGHT -> leftToRightMark
        Character.DIRECTIONALITY_RIGHT_TO_LEFT -> rightToLeftMark
        Character.DIRECTIONALITY_RIGHT_TO_LEFT_ARABIC -> arabicMark
        else -> null
    }

    /** Whether the part of a chip has more of it than its end's mark, which selecting the word beside it takes along. */
    fun isSeen(part: String): Boolean = part.any { it != edgeMark }

    fun symbol(kind: ChipKind): Symbol = when (kind) {
        ChipKind.Skill -> symbol
        ChipKind.Command -> Symbol.MessagesSquare
        ChipKind.Fork -> Symbol.GitFork
        ChipKind.Thread -> Symbol.MessageSquare
        ChipKind.Quote -> Symbol.Quote
        ChipKind.Reply -> Symbol.Reply
        ChipKind.File -> Symbol.FileText
        ChipKind.Model -> symbol
        ChipKind.Server -> Symbol.Server
        ChipKind.Member -> Symbol.BotFace
        ChipKind.AttachedImage -> Symbol.Image
        ChipKind.AttachedVideo -> Symbol.Video
        ChipKind.AttachedFile -> Symbol.FileText
    }

    /** A chip's colour: a member's is its bot's. */
    private fun Palette.chipColor(kind: ChipKind, mention: ChipMention? = null): Color = when (kind) {
        ChipKind.Skill -> skill
        ChipKind.Model, ChipKind.Server -> foreground
        ChipKind.Member -> (mention as? MemberMention)?.face?.color?.color(this) ?: foreground
        else -> process
    }

    /** A model's and a server's chip are in the text's colour, which the coloured kinds' opacities leave too strong. */
    private fun inTextColor(kind: ChipKind) = kind == ChipKind.Model || kind == ChipKind.Server

    private fun wash(kind: ChipKind, lit: Boolean): Opacity = when {
        inTextColor(kind) -> if (lit) Opacity.ChipTintLit else Opacity.ChipTint
        else -> if (lit) Opacity.ColorTintChart else Opacity.ColorTint
    }

    private fun edge(kind: ChipKind): Opacity = if (inTextColor(kind)) Opacity.ChipEdge else Opacity.ColorTintChart

    /** What a thread's chip shows before its title: its project's icon file, or else the project's symbol. */
    data class ThreadIcon(val symbol: Symbol, val path: String? = null)

    /** The icon of the thread a chip links to, by the thread's id, which the store answers. A thread the client doesn't know has a thread's symbol. */
    var threadIcon: (String) -> ThreadIcon = { ThreadIcon(Symbol.MessageSquare) }

    /** The icon files asked for once, which a file that can't be read isn't asked for again. */
    private val warmed = mutableSetOf<String>()

    private val symbolPaint by lazy {
        Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = ResourcesCompat.getFont(Platform.context, R.font.lucide) }
    }

    /** How far the icon's square stands from the box's left, top and bottom alike, the room after it and after the name, in points. */
    private val iconInset = scaled(3f)
    private val gap = scaled(4f)
    private val padding = scaled(5f)

    /** The spacing that makes a character `width` points wide in text `size` points tall. */
    private fun spaced(character: String, width: Float, size: Float): SpanStyle {
        val advance = Paint().apply { textSize = 100f }.measureText(character) / 100f
        return SpanStyle(letterSpacing = (width / size - advance).em)
    }

    /** The icon's side: the box's height, the message font's ascent to its descent, less the inset above and below. */
    private val iconSide: Float by lazy {
        val height = Paint().apply { textSize = 100f }.fontMetrics?.let { (it.descent - it.ascent) / 100f } ?: FONT_HEIGHT
        height * Theme.proseSize.value - iconInset * 2
    }

    /**
     * The room of the chip's characters, from its start: the narrow space before the icon is as wide as the icon with the room
     * before and after it, and the symbol's character and the space after it are set so small that they take next to none and
     * the line keeps the text's height. The narrow space at its end is the padding after the name.
     */
    fun rooms(shown: String): List<Triple<SpanStyle, Int, Int>> {
        val lead = shown.indexOf(narrowSpace)
        val name = lead + if (shown[lead + 1] == isolate) 5 else 3
        val end = shown.lastIndexOf(narrowSpace)
        return listOf(Triple(tiny, 0, lead), Triple(leadRoom, lead, lead + 1), Triple(tiny, lead + 1, name), Triple(endRoom, end, end + 1), Triple(tiny, end + 1, shown.length))
    }

    private val leadRoom by lazy {
        val tinyAdvance = TINY_SIZE + Paint().apply { textSize = 100f }.measureText(noBreakSpace.toString()) / 100f * TINY_SIZE
        spaced(narrowSpace.toString(), iconInset + iconSide + gap - tinyAdvance, textSize.fontSize.value)
    }
    private const val TINY_SIZE = 1f
    /** The system font's ascent to descent, per point, where it can't be measured, as in the tests. */
    private const val FONT_HEIGHT = 1.17f
    private val tiny = SpanStyle(fontFamily = lucide, fontSize = TINY_SIZE.sp, color = Color.Transparent)
    private val endRoom by lazy { spaced(narrowSpace.toString(), padding, textSize.fontSize.value) }

    /** The style of what the chip shows. */
    fun style(palette: Palette, kind: ChipKind = ChipKind.Skill, mention: ChipMention? = null): SpanStyle =
        SpanStyle(color = palette.chipColor(kind, mention), fontSize = textSize.fontSize, fontWeight = FontWeight.Normal)

    /** A part of a chip: from `left` to `right` on `line`, a side a line break cut open, and the `lead` its icon stands in, if it has it. */
    data class Piece(val line: Int, val left: Float, val right: Float, val openLeft: Boolean, val openRight: Boolean, val lead: Lead?)

    /** The room the icon stands in, at the name's left, or `mirrored` at its right. */
    data class Lead(val room: Stretch, val mirrored: Boolean)

    private fun lead(layout: TextLayoutResult, start: Int): Lead? {
        val at = layout.layoutInput.text.indexOf(narrowSpace, start)
        if (at < 0) return null
        val room = layout.stretches(at, at + 1).firstOrNull() ?: return null
        return Lead(room, layout.getBidiRunDirection(at) == ResolvedTextDirection.Rtl)
    }

    /** The chip from `shownStart` to `shownEnd` of the text, a piece on each line it lies on, or more where text that reads the other way parts it. */
    fun pieces(layout: TextLayoutResult, shownStart: Int, shownEnd: Int): List<Piece> {
        val text = layout.layoutInput.text
        if (shownEnd <= shownStart || shownEnd > text.length) return emptyList()
        val start = if (text[shownStart] == edgeMark) shownStart + 1 else shownStart
        val end = if (text[shownEnd - 1] == edgeMark) shownEnd - 1 else shownEnd
        val firstLine = layout.getLineForOffset(start)
        val lastLine = layout.getLineForOffset(end - 1)
        val lead = lead(layout, start)
        return (firstLine..lastLine).flatMap { line ->
            val from = max(start, layout.getLineStart(line))
            val to = if (line == lastLine) end else min(end, layout.getLineEnd(line, visibleEnd = true))
            if (to <= from) return@flatMap emptyList()
            val leftToRight = layout.getParagraphDirection(from) == ResolvedTextDirection.Ltr
            val cutLeft = if (leftToRight) line > firstLine else line < lastLine
            val cutRight = if (leftToRight) line < lastLine else line > firstLine
            val stretches = layout.stretches(from, to)
            stretches.mapIndexed { index, (left, right) ->
                val starts = line == firstLine && lead != null && lead.room.left >= left - 0.5f && lead.room.right <= right + 0.5f
                Piece(line, left, right, cutLeft && index == 0, cutRight && index == stretches.lastIndex, lead.takeIf { starts })
            }
        }
    }

    /**
     * Draws the chip's box behind what it shows, from `start` to `end` of the shown text: from the ascent of the text's font to its
     * descent, as inline code's box is. A chip wider than its line is a piece on each line it lies on: only its real start and end are
     * rounded and edged, and a side a line break cuts is open, its room past the glyphs. Its icon is in a square [iconInset] from its
     * start's side, top and bottom. A thread's, by its id as `name`, has its project's icon, a model's its agent's logo and a server's
     * the server's icon, by their `mention`. A thread's, a quote's, a file's, a model's or a server's chip under the finger or the
     * pointer is `lit`.
     */
    fun DrawScope.drawBox(
        layout: TextLayoutResult, start: Int, end: Int, scrolled: Float, palette: Palette, dark: Boolean,
        kind: ChipKind = ChipKind.Skill, name: String? = null, mention: ChipMention? = null, lit: Boolean = false,
    ) {
        val color = palette.chipColor(kind, mention)
        val wash = color.at(wash(kind, lit), dark)
        val edge = color.at(edge(kind), dark)
        measure.textSize = (layout.layoutInput.style.fontSize.takeIf { it.isSpecified } ?: Theme.proseSize).toPx()
        val font = measure.fontMetrics
        val corner = radius.toPx()
        val stroke = 1.dp.roundToPx().coerceAtLeast(1).toFloat()
        val half = stroke / 2
        val room = iconInset.dp.toPx()
        val open = corner + stroke
        for (piece in pieces(layout, start, end)) {
            val baseline = layout.getLineBaseline(piece.line) - scrolled
            val top = (baseline + font.ascent).roundToInt().toFloat()
            val bottom = top + ceil(font.descent - font.ascent)
            if (piece.right <= piece.left || bottom <= top) continue
            val shownLeft = (if (piece.openLeft) piece.left - room else piece.left).roundToInt().toFloat()
            val shownRight = (if (piece.openRight) piece.right + room else piece.right).roundToInt().toFloat()
            val left = if (piece.openLeft) shownLeft - open else shownLeft
            val right = if (piece.openRight) shownRight + open else shownRight
            clipRect(shownLeft, top, shownRight, bottom) {
                drawRoundRect(wash, Offset(left, top), Size(right - left, bottom - top), CornerRadius(corner))
                drawRoundRect(
                    edge, Offset(left + half, top + half), Size(right - left - stroke, bottom - top - stroke), CornerRadius(corner - half),
                    style = Stroke(stroke),
                )
            }
            val lead = piece.lead ?: continue
            val inset = iconInset.dp.toPx()
            val side = bottom - top - inset * 2
            val iconLeft = if (lead.mirrored) lead.room.right.roundToInt() - inset - side else lead.room.left.roundToInt() + inset
            val origin = Offset(iconLeft, top + inset)
            when (mention) {
                is ModelMention -> translate(origin.x, origin.y) { drawSymbol(mention.agent.symbol, side, mention.agent.color(palette), dark) }
                is MemberMention -> drawFace(mention.face.drawing, color, origin, side)
                else -> {
                    val icon = when {
                        mention is ServerMention -> ThreadIcon(mention.symbol)
                        kind == ChipKind.Thread -> name?.let(threadIcon)
                        else -> null
                    } ?: ThreadIcon(symbol(kind))
                    drawIcon(icon, origin, side, color)
                }
            }
        }
    }

    /** The icon file in its own colours, or until it is read the symbol in the chip's colour, in the square of `side` at `origin`. */
    private fun DrawScope.drawIcon(icon: ThreadIcon, origin: Offset, side: Float, color: Color) {
        // Read here, so that the chip is drawn again once the file is read.
        ImageFiles.loads
        val image = ImageFiles.cached(icon.path)
        if (image != null) {
            val at = IntOffset(origin.x.roundToInt(), origin.y.roundToInt())
            return drawImage(image, dstOffset = at, dstSize = IntSize(side.roundToInt(), side.roundToInt()), filterQuality = FilterQuality.High)
        }
        icon.path?.takeIf { warmed.add(it) }?.let { ImageFiles.warm(listOf(it)) }
        val character = icon.symbol.character ?: return
        val paint = symbolPaint.apply {
            textSize = side
            this.color = color.toArgb()
        }
        val width = paint.measureText(character)
        val metrics = paint.fontMetrics
        val (x, y) = origin.x + side / 2 to origin.y + side / 2
        drawIntoCanvas { it.nativeCanvas.drawText(character, x - width / 2, y - (metrics.ascent + metrics.descent) / 2, paint) }
    }
}

/** A skill's `$name` in the composer's text that shows as a chip, the side chat command's, a thread's link, a model's, a server's or a member's mention, or an attached file's mark, where it is in the text as written. */
data class ChipRange(
    val start: Int, val written: String, val name: String, val label: String, val kind: ChipKind = ChipKind.Skill, val mention: ChipMention? = null,
) {
    val end: Int get() = start + written.length

    /** The thread a thread's chip links to, which is its name. */
    val threadID: String? get() = name.takeIf { kind == ChipKind.Thread }

    fun holds(text: CharSequence): Boolean = end <= text.length && text.regionMatches(start, written, 0, written.length, ignoreCase = false)

    /** The chip as a message shows it, where it stands in the text as written. */
    val span: SkillSpan get() = SkillSpan(
        start, written.length, name, label, kind,
        url = if (kind == ChipKind.Thread) linkAddress(written) else null,
        written = written.takeIf { kind.isLink || kind == ChipKind.Member },
        quote = ChipQuote.of(written),
        mention = mention,
    )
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
