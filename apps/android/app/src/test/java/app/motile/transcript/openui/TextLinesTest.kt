package app.motile.transcript.openui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The line breaks of a text and the formulas on its lines. */
class TextLinesTest : LaidOutPrograms() {
    private fun formulas(id: String, words: String, vararg tex: String): String {
        val inlines = tex.mapIndexed { index, it -> """{"id":"$id/$index","component":"Math","canvas":{"kind":"Math","props":{"tex":"$it","inline":true}}}""" }
        return """{"id":"$id","component":"Text","text":${rich(words + " \\uFFFC".repeat(tex.size))},"inlines":[${inlines.joinToString()}],"style":"body",
            "color":"foreground","weight":"regular","italic":false,"strike":false,"digits":false,"max_lines":null}"""
    }

    /** The width of the formula at `id` once it shows, or 0 when it doesn't for five seconds. */
    private fun shownWidth(id: String, program: String): Float {
        repeat(500) {
            val width = frames(program).getValue(id)[2]
            if (width > 0) return width
            Thread.sleep(10)
        }
        return 0f
    }

    @Test
    fun aLineSeparatorBreaksTheLine() {
        val line = frames(row(text("words", "Second"))).getValue("words")
        for (program in listOf(row(text("words", "One\\u2028Second")), column("stretch", text("words", "One\\u2028Second")))) {
            assertEquals(program, 2 * line[3], frames(program).getValue("words")[3], 1f)
        }
        assertEquals(line[2], frames(row(text("words", "One\\u2028Second"))).getValue("words")[2], 0f)
    }

    @Test
    fun aFormulaWhoseTexIsYetToComeShowsOnceItHas() {
        frames(formulas("text", "The root", ""))
        Thread.sleep(100)
        frames(formulas("text", "The root", ""))
        assertTrue(shownWidth("text/0", formulas("text", "The root", "x^2")) > 0)
    }

    @Test
    fun aFormulaStaysOnceOthersHaveTakenItsPlaceAmongTheKeptScenes() {
        val shown = shownWidth("text/0", formulas("text", "The root", "y^2"))
        assertEquals(shown, shownWidth("text/0", column("stretch", formulas("text", "The root", "y^2"))), 0f)
        val others = formulas("others", "", *Array(80) { "z_{$it}" })
        assertTrue(shownWidth("others/79", column("stretch", formulas("text", "The root", "y^2"), others)) > 0)
        assertEquals(shown, frames(column("stretch", formulas("text", "The same root", "y^2"), others)).getValue("text/0")[2], 0f)
    }
}
