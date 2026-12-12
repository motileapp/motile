package app.motile.panel

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.text.Normalizer

/** A match of finding in the code: a line of a file, and where it is in the line, `[start, end)` in UTF-16 units. */
data class CodeMatch(val file: Int, val line: Int, val start: Int, val end: Int)

/** Finding in a code view, as in the thread: what its card shows and asks for. The view finds. */
class CodeFind {
    var shown by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
    /** What the view found, in the document's order, and which of them is current. */
    var matches by mutableStateOf<List<CodeMatch>>(emptyList())
        private set
    var current by mutableStateOf<Int?>(null)
        private set
    /** Asks the card's field to take the keys and select what it has. */
    var focusRequests by mutableIntStateOf(0)
        private set
    /** Counts the moves of the current match, each of which the view brings into view. */
    var moves by mutableIntStateOf(0)
        private set
    /** Counts the closings, after which the code takes the keys. */
    var closes by mutableIntStateOf(0)
        private set
    /** Whether the code or the card's field has the keys, so that a keyboard's find shortcut finds in the code. */
    var codeFocused by mutableStateOf(false)
    var fieldFocused by mutableStateOf(false)
    /** The query the matches are of, and the steps asked for while they were still being searched, back ones negative. */
    private var searched: String? = null
    private var heldSteps = 0

    val hasKeys: Boolean get() = codeFocused || fieldFocused
    val count: Int get() = matches.size

    /** "3/41", or "0/0" when nothing matches. */
    val label: String
        get() {
            if (query.isBlank()) return ""
            val current = current ?: return "0/0"
            return if (count == 0) "0/0" else "${current + 1}/$count"
        }

    fun open() {
        shown = true
        focusRequests += 1
    }

    /** Goes to the next match, or with `back` the one before. The card opens first when it is closed. */
    fun step(back: Boolean) {
        if (!shown) return open()
        val steps = if (back) -1 else 1
        if (searched != query) {
            heldSteps += steps
            return
        }
        move(steps)
    }

    private fun move(steps: Int) {
        val count = matches.size
        if (count == 0) return
        val from = current ?: if (steps < 0) 0 else count - 1
        current = Math.floorMod(from + steps, count)
        moves += 1
    }

    fun close() {
        if (!shown) return
        shown = false
        matches = emptyList()
        current = null
        searched = null
        heldSteps = 0
        closes += 1
    }

    internal fun found(query: String, matches: List<CodeMatch>, current: Int?) {
        searched = query
        this.matches = matches
        this.current = current
        val held = heldSteps
        heldSteps = 0
        if (held != 0) move(held) else if (current != null) moves += 1
    }
}

/**
 * Where the phrase is in the lines of the document, as it is written but whatever its case and
 * accents, as finding in the thread matches: in every file, open or closed, but not in their notes.
 */
fun findInCode(query: String, document: CodeDocument): List<CodeMatch> {
    if (query.isBlank()) return emptyList()
    val phrase = FoldedText(query)
    val found = ArrayList<CodeMatch>()
    document.files.forEachIndexed { file, code ->
        code.lines.forEachIndexed { line, text ->
            if (code.kind(line) == CodeFile.Kind.Note) return@forEachIndexed
            for (range in FoldedText(text).find(phrase)) found += CodeMatch(file, line, range.first, range.last + 1)
        }
    }
    return found
}

/**
 * A text folded a character at a time, as `search.rs` folds it, without the accents written apart,
 * which remembers where each character was. A match runs on over the accents after its last one.
 */
internal class FoldedText(text: String) {
    private val points: IntArray
    /** Where each character starts in the text, and the text's length after the last. */
    private val starts: IntArray

    init {
        val folded = IntArray(text.length)
        val at = IntArray(text.length + 1)
        var count = 0
        var offset = 0
        while (offset < text.length) {
            val point = text.codePointAt(offset)
            if (!isMark(point)) {
                folded[count] = foldCodePoint(point)
                at[count] = offset
                count += 1
            }
            offset += Character.charCount(point)
        }
        at[count] = text.length
        points = folded.copyOf(count)
        starts = at.copyOf(count + 1)
    }

    /** Where the phrase is, in UTF-16 units of the text, each time it is there without overlapping. */
    fun find(phrase: FoldedText): List<IntRange> {
        val token = phrase.points
        if (token.isEmpty() || token.size > points.size) return emptyList()
        val found = ArrayList<IntRange>()
        var index = 0
        while (index <= points.size - token.size) {
            if (matchesAt(index, token)) {
                found += starts[index] until starts[index + token.size]
                index += token.size
            } else {
                index += 1
            }
        }
        return found
    }

    private fun matchesAt(index: Int, token: IntArray): Boolean {
        for (offset in token.indices) if (points[index + offset] != token[offset]) return false
        return true
    }
}

/** The character without its case and accents, as one character: `fold_char` of `search.rs`. */
internal fun foldCodePoint(point: Int): Int {
    if (point < 0x80) return if (point in 'A'.code..'Z'.code) point + 32 else point
    val bare = StringBuilder()
    Normalizer.normalize(String(Character.toChars(point)), Normalizer.Form.NFKD).codePoints().forEach {
        if (!isMark(it)) bare.append(String(Character.toChars(it)).lowercase())
    }
    val single = single(bare) ?: single(String(Character.toChars(point)).lowercase()) ?: point
    return when (single) {
        'ς'.code -> 'σ'.code
        '‘'.code, '’'.code -> '\''.code
        else -> single
    }
}

private fun single(text: CharSequence): Int? {
    if (text.isEmpty() || Character.codePointCount(text, 0, text.length) != 1) return null
    return Character.codePointAt(text, 0)
}

private fun isMark(point: Int): Boolean = when (Character.getType(point).toByte()) {
    Character.NON_SPACING_MARK, Character.COMBINING_SPACING_MARK, Character.ENCLOSING_MARK -> true
    else -> false
}
