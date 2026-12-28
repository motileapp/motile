package app.motile.transcript

import app.motile.composer.SkillChip

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.motile.core.ChipKind
import app.motile.core.JSON
import app.motile.core.SkillSpan
import app.motile.core.TerminalRun
import app.motile.core.string
import app.motile.core.objects
import app.motile.panel.DIM_ALPHA
import app.motile.panel.TerminalColors
import app.motile.platform.Platform
import app.motile.theme.Palette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.fontSize
import app.motile.theme.proseForeground
import app.motile.theme.symbolSide

/** A block of a prose row, drawn as a text of its own. */
sealed interface ProseBlock {
    /** The room above it. */
    val top: Float
}

/** Where a paragraph's text and marker start, and the bars of the quotes it is in. `quotes` has, for each of those, how many lists it is in. */
class Indents(depth: Int = 0, quotes: List<Int> = emptyList(), marked: Boolean = false) {
    private val around = if (marked) quotes.count { it < depth } else quotes.size
    val text: Float = quotes.size * Typesetter.QUOTE_INDENT + depth * Typesetter.LIST_INDENT
    val marker: Float = if (marked) around * Typesetter.QUOTE_INDENT + (depth - 1) * Typesetter.LIST_INDENT + Typesetter.MARKER_INDENT else text
    /** The bars beside the whole paragraph. */
    val bars: List<Float> = List(around) { bar(it) + quotes[it] * Typesetter.LIST_INDENT }
    /** The bars of the quotes an item starts with, after its marker, from where its text would start without them. */
    val innerBars: List<Float> = List(quotes.size - around, ::bar)
    val inner: Float = innerBars.size * Typesetter.QUOTE_INDENT
    /** What a marker has before the text and its bars. */
    val markerRoom: Dp = (text - inner - marker).dp

    private fun bar(level: Int): Float = level * Typesetter.QUOTE_INDENT + 1
}

/** A paragraph, a heading, an item of a list or a quoted paragraph. A list item's marker stands in the room before its text. */
class TextBlock(
    val text: AnnotatedString,
    val lineHeight: TextUnit,
    val indents: Indents,
    val marker: AnnotatedString?,
    override val top: Float,
    /** How many of its bars go on through the room above it, from the quoted block above. */
    val joined: Int = 0,
    /** Where its text and its marker start in the row's text. */
    val offset: Int = 0,
    val markerOffset: Int = 0,
) : ProseBlock

/** Code inside a list or a quote, in a box of its own. */
class CodeBlock(
    val language: String,
    val code: String,
    val text: AnnotatedString,
    val indent: Float,
    override val top: Float,
    /** Where its code starts in the row's text. */
    val offset: Int = 0,
) : ProseBlock

class RuleBlock(override val top: Float) : ProseBlock

/** A table: its cells by row, each column's alignment, and how many rows head it. */
class TableBlock(
    val cells: List<List<AnnotatedString>>,
    val aligns: List<Int>,
    val headers: Int,
    override val top: Float,
    /** Where each cell starts in the row's text. */
    val starts: List<List<Int>> = emptyList(),
) : ProseBlock {
    /** The table as it is copied: its rows as lines, its cells apart by tabs, each chip as it is written. */
    val words: String get() = cells.joinToString("\n") { row -> row.joinToString("\t") { TextMarks.copied(listOf(it), "") } }
}

/** How prose is set: a reply's, a chat bubble's in the foreground's full colour, or a thought's, small and muted, its headings too. */
enum class ProseLook {
    Reply, Bubble, Thought;

    val size: TextUnit get() = if (this == Thought) TextSize.Sm.fontSize else Theme.proseSize
    val lineHeight: TextUnit get() = if (this == Thought) (TextSize.Sm.fontSize.value * 1.2f + 5).sp else Theme.proseLineHeight
    val blockGap: Float get() = if (this == Thought) 8f else Typesetter.BLOCK_GAP

    fun color(palette: Palette): Color = when (this) {
        Reply -> palette.proseForeground
        Bubble -> palette.foreground
        Thought -> palette.mutedForeground
    }

    /** Bold text's, inline code's and headings'. */
    fun strong(palette: Palette): Color = if (this == Thought) palette.mutedForeground else palette.foreground

    fun heading(level: Int): TextStyle = if (this == Thought) TextStyle(fontSize = size, fontWeight = FontWeight.SemiBold) else Theme.heading(level)
}

/** Turns the core's rows into typeset text. Safe to call from any thread. */
object Typesetter {
    /** What a paragraph, a list, a quote and a table keep from what follows them. */
    const val BLOCK_GAP = 12f
    /** What a heading keeps from what follows it. */
    const val AFTER_HEADING = 8f
    private const val HEADING_GAP = 14f
    private const val BODY_LINE_SPACING = 7f
    /** In a chat's bubble, what text keeps from what is above it: a paragraph's gap. */
    const val PARAGRAPH_GAP = BODY_LINE_SPACING + BLOCK_GAP
    /** The room a prose row has around its text, which is what keeps two rows apart. */
    const val PROSE_GAP = 9f
    /** What a tool row keeps from a paragraph above it, so that the two are a paragraph apart. */
    const val AFTER_PROSE = 8f
    const val LIST_INDENT = 22f
    /** How far in a list item's marker stands from where its list starts. */
    const val MARKER_INDENT = 4f
    const val QUOTE_INDENT = 14f

    /**
     * A reply is cut into rows, and its rows are as far apart as its paragraphs: a paragraph after
     * another, and a tool row after a paragraph or before one.
     */
    fun spaceAbove(json: JSON): Float {
        val after = json.string("after")
        if (after.isEmpty()) return 0f
        if (json.string("kind") != "prose") return if (after == "prose" || after == "media") AFTER_PROSE else 0f
        val heading = if (json.objects("paras").firstOrNull()?.string("kind") == "heading") HEADING_GAP else 0f
        return when (after) {
            "prose", "media", "work" -> BODY_LINE_SPACING + BLOCK_GAP - PROSE_GAP + heading
            "table" -> BLOCK_GAP - PROSE_GAP + heading
            else -> heading
        }
    }

    /** A message's text with its links, and its skills' `$name`s and its threads' links as chips that the transcript draws behind their names. A thread's chip opens it. */
    fun message(message: MessageText, color: Color, palette: Palette): AnnotatedString {
        val text = message.text
        val chips = message.skills.filter { it.start >= 0 && it.length > 0 && it.end <= text.length }.sortedBy { it.start }
        val builder = AnnotatedString.Builder()
        builder.pushStyle(SpanStyle(color = color))
        /** Where a place in the message's text went: past every chip before it, which is longer than its `$name`. */
        val moves = mutableListOf<Pair<Int, Int>>()
        var at = 0
        for (chip in chips) {
            if (chip.start < at) continue
            builder.append(text.substring(at, chip.start))
            val shown = addChip(builder, chip.copy(written = text.substring(chip.start, chip.end)), text, palette, message.botID)
            chip.attachment?.let { index ->
                val link = LinkAnnotation.Clickable(TextMarks.of(chip.kind)) { message.openAttachment(index) }
                builder.addLink(link, builder.length - shown.length, builder.length)
            }
            moves += chip.end to (shown.length - chip.length)
            at = chip.end
        }
        builder.append(text.substring(at))
        builder.pop()
        fun moved(index: Int) = index + moves.filter { it.first <= index }.sumOf { it.second }
        for (link in message.links) {
            val end = link.start + link.length
            if (link.start < 0 || link.length <= 0 || end > text.length) continue
            if (chips.any { it.start < end && link.start < it.end }) continue
            addLink(builder, link.url, moved(link.start), moved(end), palette)
        }
        for (words in message.highlights) {
            if (words.end <= text.length) builder.addStringAnnotation(TextMarks.highlight, words.id, moved(words.start), moved(words.end))
        }
        return builder.toAnnotatedString()
    }

    /**
     * Appends the chip as the composer shows it: its symbol and its name, a skill's in the skill colour and a thread's or a quote's in
     * the working colour, which opens the thread or brings the reply quoted into sight. Answers with what it shows.
     */
    private fun addChip(builder: AnnotatedString.Builder, chip: SkillSpan, text: String, palette: Palette, botID: String?): String {
        val kind = if (chip.kind.isLink || chip.kind == ChipKind.Model || chip.kind == ChipKind.Member) chip.kind else ChipKind.Skill
        val start = builder.length
        val shown = SkillChip.shown(chip, text, kind)
        builder.append(shown)
        styleChip(builder, chip.copy(kind = kind), shown, start, palette, botID)
        return shown
    }

    /**
     * Styles the chip's text from `start`, `shown`, and has a thread's open the thread, a quote's bring its reply into sight and
     * a file's open the file in the panel, in a group chat in the home folder of the member `botID` that wrote it.
     */
    private fun styleChip(builder: AnnotatedString.Builder, chip: SkillSpan, shown: String, start: Int, palette: Palette, botID: String?) {
        val end = start + shown.length
        builder.addStyle(SkillChip.style(palette, chip.kind, chip.mention), start, end)
        for ((style, from, to) in SkillChip.rooms(shown)) builder.addStyle(style, start + from, start + to)
        builder.addStringAnnotation(TextMarks.of(chip.kind), chip.mention?.mark ?: chip.name, start, end)
        chip.written?.let { builder.addStringAnnotation(TextMarks.written, it, start, end) }
        chip.url?.let { url -> builder.addLink(LinkAnnotation.Url(url) { Platform.open(url) }, start, end) }
        chip.file?.let { file -> builder.addLink(LinkAnnotation.Clickable(TextMarks.file) { Platform.openFile(file, botID) }, start, end) }
        chip.quote?.let { quote -> builder.addLink(LinkAnnotation.Clickable(TextMarks.of(chip.kind)) { Platform.openQuote(quote) }, start, end) }
    }

    private fun addLink(builder: AnnotatedString.Builder, url: String, start: Int, end: Int, palette: Palette) {
        val style = SpanStyle(color = palette.primary)
        builder.addStyle(style, start, end)
        builder.addLink(LinkAnnotation.Url(url, linkStyles(style)) { Platform.open(url) }, start, end)
    }

    /** A link in `style`, underlined while the pointer rests on it or the finger is down on it. */
    fun linkStyles(style: SpanStyle): TextLinkStyles {
        val underlined = style.merge(SpanStyle(textDecoration = TextDecoration.Underline))
        return TextLinkStyles(style, hoveredStyle = underlined, pressedStyle = underlined)
    }

    /** Code in the colours of its highlighting. */
    fun code(code: String, spans: IntArray, palette: Palette): AnnotatedString {
        val builder = AnnotatedString.Builder(code)
        builder.addStyle(SpanStyle(color = palette.foreground), 0, code.length)
        colour(builder, spans, 0, code.length, palette)
        return builder.toAnnotatedString()
    }

    /** Colours the code between `start` and `end` with its spans, which count from `start`. */
    private fun colour(builder: AnnotatedString.Builder, spans: IntArray, start: Int, end: Int, palette: Palette) {
        val syntax = Theme.syntax(palette)
        var index = 0
        while (index + 2 < spans.size) {
            val from = start + spans[index]
            val to = from + spans[index + 1]
            val color = spans[index + 2]
            index += 3
            if (from < start || to > end || from >= to || color <= 0 || color >= syntax.size) continue
            builder.addStyle(SpanStyle(color = syntax[color]), from, to)
        }
    }

    /** Removed lines in red and added lines in green. */
    fun diff(text: String, palette: Palette): AnnotatedString {
        val syntax = Theme.syntax(palette)
        val builder = AnnotatedString.Builder()
        text.split("\n").forEachIndexed { index, line ->
            val color = when {
                line.startsWith("+") -> syntax[10]
                line.startsWith("-") -> syntax[11]
                else -> palette.foreground
            }
            builder.withColor(color) { (if (index == 0) "" else "\n") + line }
        }
        return builder.toAnnotatedString()
    }

    /**
     * What a command printed, in the terminal's colours: `styles` is the start, the length, the text's and the background's
     * colour and the style of each run, a colour one more than the terminal's.
     */
    fun printed(text: String, color: Color, styles: IntArray, palette: Palette): AnnotatedString {
        val builder = AnnotatedString.Builder(text)
        builder.addStyle(SpanStyle(color = color), 0, text.length)
        if (styles.isEmpty()) return builder.toAnnotatedString()
        val colors = TerminalColors(palette)
        fun named(value: Int): Color? = if (value > 0) colors.of(value - 1)?.let(::Color) else null
        for (index in 0..styles.size - 5 step 5) {
            val start = styles[index]
            val end = start + styles[index + 1]
            if (start < 0 || end > text.length || start >= end) continue
            fun has(flag: Int) = styles[index + 4] and flag != 0
            var foreground = named(styles[index + 2]) ?: color
            var background = named(styles[index + 3])
            if (has(TerminalRun.INVERSE)) {
                val swapped = background ?: palette.backgroundSecondary
                background = foreground
                foreground = swapped
            }
            if (has(TerminalRun.DIM)) foreground = foreground.copy(alpha = DIM_ALPHA)
            val lines = listOfNotNull(
                TextDecoration.Underline.takeIf { has(TerminalRun.UNDERLINE) }, TextDecoration.LineThrough.takeIf { has(TerminalRun.STRIKETHROUGH) },
            )
            builder.addStyle(
                SpanStyle(
                    color = foreground,
                    background = background ?: Color.Unspecified,
                    fontWeight = FontWeight.SemiBold.takeIf { has(TerminalRun.BOLD) },
                    fontStyle = FontStyle.Italic.takeIf { has(TerminalRun.ITALIC) },
                    textDecoration = if (lines.isEmpty()) null else TextDecoration.combine(lines),
                ),
                start, end,
            )
        }
        return builder.toAnnotatedString()
    }

    private fun AnnotatedString.Builder.withColor(color: Color, text: () -> String) {
        pushStyle(SpanStyle(color = color))
        append(text())
        pop()
    }

    /** The lines added and removed, as they are written everywhere: `+12 −3`. */
    fun lineCounts(added: Int, removed: Int, palette: Palette): AnnotatedString {
        val builder = AnnotatedString.Builder()
        builder.withColor(palette.success) { "+$added" }
        builder.withColor(palette.destructive) { " −$removed" }
        return builder.toAnnotatedString()
    }

    /** What a file whose lines git doesn't count, as an image's, says instead: how it changed, in the colour of its counts. */
    fun changeWord(change: String, palette: Palette): AnnotatedString {
        val color = when (change) {
            "added" -> palette.success
            "deleted" -> palette.destructive
            "modified" -> palette.warning
            else -> palette.mutedStrongerForeground
        }
        val builder = AnnotatedString.Builder()
        builder.withColor(color) { if (change == "added") "New" else change.replaceFirstChar { it.uppercase() } }
        return builder.toAnnotatedString()
    }

    /** The list, quote or table a paragraph is part of. */
    private fun block(para: Para): String = when (para.kind) {
        "list_item" -> if (para.quotes.isNotEmpty()) "quote" else "list"
        "quote" -> "quote"
        "cell" -> "table ${para.table}"
        else -> ""
    }

    private fun after(para: Para, look: ProseLook): Float = when (para.kind) {
        "heading" -> AFTER_HEADING
        "list_item" -> 6f
        "quote" -> 8f
        "pre" -> 12f
        "rule" -> 10f
        "cell" -> 0f
        else -> look.blockGap
    }

    private fun before(para: Para, first: Boolean): Float = when (para.kind) {
        "heading" -> if (first) 0f else HEADING_GAP
        "rule" -> 4f
        else -> 0f
    }

    /** How many of the quotes around the paragraph go on from the one `above`. */
    private fun joined(above: Para, para: Para): Int {
        val around = if (para.marker) para.quotes.count { it < para.depth } else para.quotes.size
        return above.quotes.zip(para.quotes).take(around).takeWhile { (one, other) -> one == other }.size
    }

    /** Paragraphs as blocks, with their runs, links and code coloured. */
    fun prose(source: ProseSource, palette: Palette, look: ProseLook = ProseLook.Reply, botID: String? = null): List<ProseBlock> {
        val text = source.text
        val length = text.length
        fun valid(start: Int, len: Int) = start >= 0 && len > 0 && start + len <= length
        val builder = AnnotatedString.Builder(text)
        builder.addStyle(SpanStyle(color = look.color(palette), fontSize = look.size), 0, length)

        val headings = mutableListOf<IntRange>()
        for (para in source.paras) {
            if (!valid(para.start, para.length)) continue
            when (para.kind) {
                "heading" -> {
                    val font = look.heading(para.level)
                    builder.addStyle(SpanStyle(fontSize = font.fontSize, fontWeight = font.fontWeight, color = look.strong(palette)), para.start, para.end)
                    headings += para.start until para.end
                }
                "quote", "list_item" ->
                    if (para.quotes.isNotEmpty()) builder.addStyle(SpanStyle(color = palette.mutedForeground), para.start, para.end)
                "pre" -> {
                    builder.addStyle(SpanStyle(fontFamily = Theme.mono, fontSize = Theme.codeSize, color = palette.foreground), para.start, para.end)
                    colour(builder, para.spans ?: IntArray(0), para.start, para.end, palette)
                }
                "cell" -> {
                    val header = para.header
                    val style = if (header) {
                        SpanStyle(fontSize = TextSize.Sm.fontSize, fontWeight = FontWeight.SemiBold, color = look.strong(palette))
                    } else {
                        SpanStyle(fontSize = TextSize.Sm.fontSize)
                    }
                    builder.addStyle(style, para.start, para.end)
                    if (header) headings += para.start until para.end
                }
            }
        }

        val codes = mutableListOf<IntRange>()
        for (run in source.runs) {
            if (run.size != 3 || !valid(run[0], run[1])) continue
            val (start, end, style) = Triple(run[0], run[0] + run[1], run[2])
            val bold = style and 1 != 0
            val italic = style and 2 != 0
            val code = style and 4 != 0
            val heading = headings.any { start in it }
            when {
                code -> {
                    val weight = if (bold || heading) FontWeight.SemiBold else FontWeight.Normal
                    builder.addStyle(SpanStyle(fontFamily = Theme.mono, fontSize = Theme.codeSize, fontWeight = weight, color = look.strong(palette)), start, end)
                    builder.addStringAnnotation(TextMarks.code, "", start, end)
                    codes += start until end
                }
                heading -> if (italic) builder.addStyle(SpanStyle(fontStyle = FontStyle.Italic), start, end)
                bold || italic -> builder.addStyle(
                    SpanStyle(
                        fontWeight = if (bold) FontWeight.SemiBold else null,
                        fontStyle = if (italic) FontStyle.Italic else null,
                        color = if (bold) look.strong(palette) else Color.Unspecified,
                    ),
                    start, end,
                )
            }
            if (style and 8 != 0) builder.addStyle(SpanStyle(textDecoration = TextDecoration.LineThrough), start, end)
        }
        TextMarks.makeRoomAroundCode(builder, text, codes)
        for (link in source.links) {
            if (!valid(link.start, link.length)) continue
            addLink(builder, link.url, link.start, link.start + link.length, palette)
        }
        for (chip in source.chips) {
            if (!valid(chip.start, chip.length)) continue
            styleChip(builder, chip, text.substring(chip.start, chip.end), chip.start, palette, botID)
        }
        for (words in source.highlights) {
            if (words.end <= length) builder.addStringAnnotation(TextMarks.highlight, words.id, words.start, words.end)
        }
        return blocks(source, builder.toAnnotatedString(), look)
    }

    private fun blocks(source: ProseSource, whole: AnnotatedString, look: ProseLook): List<ProseBlock> {
        val lineHeight = look.lineHeight
        val text = source.text
        fun piece(start: Int, end: Int): AnnotatedString {
            val from = start.coerceIn(0, text.length)
            var to = end.coerceIn(from, text.length)
            if (to > from && text[to - 1] == '\n') to -= 1
            return whole.subSequence(from, to)
        }
        val blocks = mutableListOf<ProseBlock>()
        val tables = mutableSetOf<Int>()
        var previous: Para? = null
        val paras = source.paras.filter { it.start >= 0 && it.length > 0 && it.end <= text.length }
        for (para in paras) {
            if (para.kind == "cell" && para.table in tables) {
                previous = para
                continue
            }
            val ended = previous?.let(::block).orEmpty()
            val top = when {
                previous == null -> before(para, true)
                ended.isNotEmpty() && ended != block(para) && para.kind != "pre" -> look.blockGap + before(para, false)
                else -> after(previous, look) + before(para, false)
            }
            val joined = previous?.let { joined(it, para) } ?: 0
            val block: ProseBlock = when (para.kind) {
                "list_item" -> {
                    val depth = maxOf(1, para.depth)
                    val all = piece(para.start, para.end)
                    val tab = all.text.indexOf('\t')
                    if (para.marker && tab >= 0) {
                        TextBlock(
                            all.subSequence(tab + 1, all.length), lineHeight, Indents(depth, para.quotes, marked = true), all.subSequence(0, tab), top, joined,
                            offset = para.start + tab + 1, markerOffset = para.start,
                        )
                    } else {
                        TextBlock(all, lineHeight, Indents(depth, para.quotes), null, top, joined, offset = para.start)
                    }
                }
                "quote" -> TextBlock(piece(para.start, para.end), lineHeight, Indents(quotes = para.quotes), null, top, joined, offset = para.start)
                "heading" -> {
                    val size = look.heading(para.level).fontSize.value
                    TextBlock(piece(para.start, para.end), (size * 1.2f + 3).sp, Indents(), null, top, offset = para.start)
                }
                "pre" -> {
                    val code = source.slice(para.start, para.end).trimEnd('\n')
                    CodeBlock(para.language, code, piece(para.start, para.end), para.depth * LIST_INDENT, top, offset = para.start)
                }
                "rule" -> RuleBlock(top)
                "cell" -> {
                    tables += para.table
                    table(paras.filter { it.kind == "cell" && it.table == para.table }, ::piece, top)
                }
                else -> TextBlock(piece(para.start, para.end), lineHeight, Indents(), null, top, offset = para.start)
            }
            blocks += block
            previous = para
        }
        return blocks
    }

    private fun table(cells: List<Para>, piece: (Int, Int) -> AnnotatedString, top: Float): TableBlock {
        val rows = (cells.maxOfOrNull { it.row } ?: 0) + 1
        val columns = (cells.maxOfOrNull { it.column } ?: 0) + 1
        val grid = MutableList(rows) { MutableList(columns) { AnnotatedString("") } }
        val aligns = MutableList(columns) { 0 }
        val starts = MutableList(rows) { MutableList(columns) { 0 } }
        for (cell in cells) {
            grid[cell.row][cell.column] = piece(cell.start, cell.end)
            starts[cell.row][cell.column] = cell.start
            aligns[cell.column] = cell.align.coerceIn(0, 2)
        }
        val headers = cells.filter { it.header }.map { it.row }.toSet().size
        return TableBlock(grid, aligns, headers, top, starts)
    }
}

/**
 * The room around a chat bubble's text, the user's and the bots' alike, whose lines are set as a
 * thread's reply is: as much room above the first line's tallest letters as below the last line's
 * baseline, a little less in a bubble of one line, which is then a pill as tall as the faces beside
 * the bubbles, and the name above as far from the text as a heading is from its paragraph. It is in
 * whole pixels, from the fonts' metrics at the screen's density, so that the text sits as exactly
 * in the middle as the pixels allow.
 */
object ChatText {
    /**
     * The room above a bubble's text, above its name when it has one, and below its text; how far its last baseline stands over its
     * bottom; and the room a message's time adds on a line of its own under the text, and under a box to stand clear of it.
     */
    class Room(val top: Dp, val nameTop: Dp, val bottom: Dp, val baseline: Dp, val stampBelowText: Dp, val stampBelowBox: Dp)

    /** A font's line above and below its baseline, and its tallest letters, "l", above it, in whole pixels as the text is drawn. */
    private class Metrics(val ascent: Int, val descent: Int, val tall: Int)

    private fun metrics(size: Float, weight: Int): Metrics {
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
            textSize = size
            typeface = android.graphics.Typeface.create(null, weight, false)
        }
        val bounds = android.graphics.Rect().also { paint.getTextBounds("l", 0, 1, it) }
        val line = paint.fontMetricsInt
        return Metrics(-line.ascent, line.descent, -bounds.top)
    }

    private fun inkPadding(oneLine: Boolean): Float = app.motile.platform.scaled(if (oneLine) 13f else 14f)
    private val rooms = java.util.concurrent.ConcurrentHashMap<Triple<Float, Float, Boolean>, Room>()

    /** The room at `density` around `oneLine` of text, which the tallest letters have `inkPadding` above them and the last baseline below it. */
    fun room(density: Density, oneLine: Boolean = false): Room = rooms.getOrPut(Triple(density.density, density.fontScale, oneLine)) {
        with(density) {
            val ink = inkPadding(oneLine).dp.roundToPx()
            val lines = inkPadding(false).dp.roundToPx()
            val body = metrics(Theme.proseSize.toPx(), 400)
            val name = metrics(app.motile.theme.TextSize.Sm.fontSize.toPx(), 600)
            val small = metrics(Theme.smallFont.fontSize.toPx(), 400)
            Room(
                top = (ink - (body.ascent - body.tall)).toDp(),
                nameTop = (lines - (name.ascent - name.tall)).toDp(),
                bottom = (ink - body.descent).toDp(),
                baseline = ink.toDp(),
                stampBelowText = Theme.proseLineHeight.toDp(),
                stampBelowBox = maxOf(0, lines + small.ascent + app.motile.platform.scaled(6f).dp.roundToPx() - ChatBubbleView.verticalPadding.roundToPx()).toDp(),
            )
        }
    }

    /** From the name's bottom to the text's. */
    val nameGap: Float get() = Typesetter.AFTER_HEADING
}
