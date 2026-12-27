package app.motile.transcript

import java.text.Bidi

/** Text shown in place of `length` letters of the core's text from `start`. */
class Shown(val start: Int, val length: Int, val text: String) {
    val end: Int get() = start + length
    val longer: Int get() = text.length - length
}

/** Where a place in the core's text is once `parts`, in order, stand in it, and the other way round. */
class ShownPlaces(private val parts: List<Shown>) {
    val isEmpty: Boolean get() = parts.isEmpty()

    /** Where what starts at `at` in the core's text starts: past every part before it. */
    fun start(at: Int): Int {
        var shift = 0
        for (part in parts) {
            if (part.end > at) break
            shift += part.longer
        }
        return at + shift
    }

    /** Where what ends at `at` in the core's text ends: short of the room put there. */
    fun end(at: Int): Int {
        var shift = 0
        for (part in parts) {
            if (part.end > at || part.start == at) break
            shift += part.longer
        }
        return at + shift
    }

    /** Where a place in the text as it shows is in the core's text. A place in a part is the part's start. */
    fun written(at: Int): Int {
        var shift = 0
        for (part in parts) {
            if (at < part.start + shift) break
            if (at < part.start + shift + part.text.length) return part.start
            shift += part.longer
        }
        return at - shift
    }

    /** The text as it shows, `text`, from `from` to `to`, without the parts that stand in place of nothing. */
    fun withoutRooms(text: String, from: Int, to: Int): String {
        val out = StringBuilder()
        var at = from
        var shift = 0
        for (part in parts) {
            val start = part.start + shift
            if (start >= to) break
            shift += part.longer
            if (part.length > 0 || start < at) continue
            out.append(text, at, start)
            at = start + part.text.length
        }
        return out.append(text, at, to).toString()
    }

    /** The core's text with the parts in it. */
    fun shown(text: String): String {
        if (parts.isEmpty()) return text
        val out = StringBuilder(text.length + parts.size)
        var at = 0
        for (part in parts) {
            out.append(text, at, part.start).append(part.text)
            at = part.end
        }
        return out.append(text, at, text.length).toString()
    }
}

/**
 * The room between inline code and a letter right beside it. A letter's spacing falls on both its sides, so the room is the
 * spacing of a mark between the two, which no one sees and beside which a line breaks as it does without it. A space beside code
 * is widened instead.
 */
object CodeRooms {
    /** A variation selector of no letter, as Android 15 gives the marks that join letters or turn their direction no spacing. */
    private const val room = '\ufe0d'
    private const val leftToRight = '\u200e'
    private const val rightToLeft = '\u200f'
    /** Android breaks no line between a hyphen or a dash and the letter after it, but would before a mark. */
    private const val wordJoiner = '\u2060'

    /** The marks of the code in `text` from each start to its end, in order. `direction` is the way a line reads, as [Bidi] takes it. */
    fun marks(text: String, code: List<Pair<Int, Int>>, direction: Int = Bidi.DIRECTION_DEFAULT_LEFT_TO_RIGHT): List<Shown> =
        code.flatMap { (start, end) -> listOf(start, end) }.distinct().sorted()
            .filter { it > 0 && it < text.length && !text[it - 1].isWhitespace() && !text[it].isWhitespace() }
            .map { Shown(it, 0, mark(text, it, direction)) }

    /** The mark that ends before `at`, or starts at it, in a text with its marks. */
    fun before(at: Int, text: CharSequence): IntRange? = (at - 1 downTo 0).takeWhile { isPart(text[it]) }.lastOrNull()?.let { it until at }

    fun after(at: Int, text: CharSequence): IntRange? = (at until text.length).takeWhile { isPart(text[it]) }.lastOrNull()?.let { at..it }

    private fun isPart(letter: Char) = letter == room || letter == leftToRight || letter == rightToLeft || letter == wordJoiner

    private fun mark(text: String, at: Int, direction: Int): String {
        val joiner = if (text[at - 1] in "-\u2010\u2013") "$wordJoiner" else ""
        return joiner + side(text, at, direction) + room
    }

    /** Where the letters beside `at` read in two directions, what has the mark stand between them. */
    private fun side(text: String, at: Int, direction: Int): String {
        val from = text.lastIndexOf('\n', at - 1) + 1
        val to = text.indexOf('\n', at).takeIf { it >= 0 } ?: text.length
        val line = text.substring(from, to)
        if (!Bidi.requiresBidi(line.toCharArray(), 0, line.length)) return ""
        val levels = Bidi(line, direction)
        val before = levels.getLevelAt(at - from - 1)
        val after = levels.getLevelAt(at - from)
        return if (before == after) "" else if (minOf(before, after) % 2 == 0) "$leftToRight" else "$rightToLeft"
    }
}
