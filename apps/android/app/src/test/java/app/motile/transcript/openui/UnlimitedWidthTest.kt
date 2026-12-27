package app.motile.transcript.openui

import org.junit.Assert.assertEquals
import org.junit.Test

/** A row asks what it holds how wide it wants to be with no limit to its width: each answers with its widest line. */
class UnlimitedWidthTest : LaidOutPrograms() {
    private fun list(child: String) =
        """{"id":"list","component":"List","items":[{"id":"item","component":"ListItem","title":${rich("One")},"style":"body","medium":true,
            "marker":{"kind":"dot"},"children":[$child]}],"marker":"bullet","timeline":false,"wide":false}"""

    private val table = """{"id":"table","component":"Table","columns":[{"title":"Plan","numeric":false},{"title":"Price","numeric":false}],
        "rows":[[{"kind":"text","text":${rich("Starter")}},{"kind":"text","text":${rich("Free")}}]]}"""

    @Test
    fun aFlashcardIsAsWideAsItsWiderFace() {
        val card = """{"id":"card","component":"Flashcard","front":{"text":null,"style":"title_lg","children":[${text("front")}]},
            "back":{"text":${rich("Back")},"style":"body","children":[]},"hint":"Tap","flipped":false,"canvas":{"kind":"Flashcard","props":{}},
            "radius":{"kind":"lg","points":12}}"""
        val words = frames(row(text("words"))).getValue("words")
        val laid = frames(row(card)).getValue("card")
        assertEquals(words[2] + 2 * 18, laid[2], 1f)
        assertEquals(168f, laid[3], 1f)
    }

    @Test
    fun aTableInAListItemIsAsWideAsItsCells() {
        val alone = frames(row(table)).getValue("table")
        val held = frames(row(list(table))).getValue("table")
        assertEquals(alone[2], held[2], 1f)
        assertEquals(alone[3], held[3], 1f)
    }

    @Test
    fun aGridInAListItemIsAsWideAsItsColumnsOfItsWidestCell() {
        val words = frames(row(text("words"))).getValue("words")
        val grid = """{"id":"grid","component":"Grid","children":[${text("a")},${text("b", "Some")},${text("c")}],"columns":2,"min_child_width":null,"gap":12}"""
        val laid = frames(row(list(grid))).getValue("grid")
        assertEquals(2 * words[2] + 12, laid[2], 1f)
        assertEquals(2 * words[3] + 12, laid[3], 1f)
    }

    @Test
    fun aSliderWithMarksTakesTheRowsWidth() {
        val slider = """{"id":"slider","component":"Slider","value":5,"min":0,"max":10,"step":1,"label":"Tip","readout":"5","head":true,
            "marks":[{"at":0,"label":"None"},{"at":1,"label":"All of it"}]}"""
        assertEquals(COLUMN, frames(row(slider, basis = "row")).getValue("slider")[2], 0f)
    }
}
