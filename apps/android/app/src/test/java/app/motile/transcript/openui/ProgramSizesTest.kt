package app.motile.transcript.openui

import app.motile.ui.LONGEST_SIDE
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Programs past what Compose's Constraints hold, what fills a column that centres it, and a chart in a cell. */
class ProgramSizesTest : LaidOutPrograms() {
    private fun column(align: String, vararg children: String) =
        """{"id":"column","component":"Col","children":[${children.joinToString()}],"spacing":[${children.joinToString { "0" }}],"align":"$align"}"""

    private fun card(child: String) =
        """{"id":"card","component":"Card","children":[$child],"spacing":[0],"soft":false,"padding":null,"radius":{"kind":"lg","points":12}}"""

    private fun box(child: String, width: String = "null", height: String = "null", radius: String = "null") =
        """{"id":"box","component":"Box","children":[$child],"spacing":[0],"direction":"col","gap":0,"align":"stretch","justify":"start","wrap":false,
            "sizing":[],"padding":0,"background":null,"inner_surface":false,"border":false,"radius":$radius,"width":$width,"height":$height,"flex":null}"""

    private fun points(value: Int) = """{"unit":"points","value":$value}"""

    private val slider = """{"id":"slider","component":"Slider","value":5,"min":0,"max":10,"step":1,"label":null,"readout":"5","head":false,"marks":[]}"""

    private val tall = "a\\n".repeat(12_000)
    private val wide = "words ".repeat(50_000)

    @Test
    fun aTextTallerThanConstraintsHoldShowsWholeWhateverHoldsIt() {
        val alone = frames(text("tall", tall)).getValue("tall")[3]
        assertTrue("$alone", alone > LONGEST_SIDE)
        val grid = """{"id":"grid","component":"Grid","children":[${card(text("tall", tall))},${text("b")}],"columns":2,"min_child_width":null,"gap":12}"""
        val carousel = """{"id":"carousel","component":"Carousel","children":[${card(text("tall", tall))}],"item_width":240,"gap":12,"fill":[true]}"""
        val table = """{"id":"table","component":"Table","columns":[{"title":"A","numeric":false}],"rows":[[{"kind":"node","node":${text("tall", tall)}}]]}"""
        for (program in listOf(row(text("tall", tall)), row(card(text("tall", tall)), basis = "row"), grid, carousel, table)) {
            assertEquals(program.take(60), alone, frames(program).getValue("tall")[3], 1f)
        }
    }

    @Test
    fun aLineLongerThanConstraintsHoldWraps() {
        val item = """{"id":"item","component":"ListItem","title":${rich("One")},"style":"body","medium":true,"description":null,
            "marker":{"kind":"dot"},"children":[${row(text("wide", wide))}]}"""
        val listed = frames(row("""{"id":"list","component":"List","items":[$item],"marker":"plain","timeline":false,"wide":true}""")).getValue("wide")
        assertEquals("$listed", COLUMN, listed[0] + listed[2], 0f)
    }

    @Test
    fun aBoxLargerThanConstraintsHoldIsCut() {
        val clipped = frames(box(text("words"), height = points(400_000), radius = """{"kind":"lg","points":12}""")).getValue("box")
        assertEquals(LONGEST_SIDE.toFloat(), clipped[3], 0f)
        val both = frames(row(box(text("words"), width = points(400_000), height = points(400_000)))).getValue("box")
        assertEquals(LONGEST_SIDE.toFloat(), both[3], 0f)
        val many = List(100) { box(text("words"), height = points(400_000)) }.toTypedArray()
        frames(row(column("stretch", *many)))
    }

    @Test
    fun whatFillsAColumnTakesItsWidthHoweverItAligns() {
        for (align in listOf("center", "end", "start")) {
            for (held in listOf(slider, row(slider, basis = "row"), column("stretch", slider), box(slider), row(column("stretch", slider), basis = "row"))) {
                assertEquals("$align $held", listOf(0f, COLUMN), frames(column(align, held)).getValue("slider").let { listOf(it[0], it[2]) })
            }
            assertEquals(align, COLUMN, frames(column(align, card(text("words")))).getValue("card")[2], 0f)
        }
        val words = frames(row(text("words"))).getValue("words")[2]
        val centred = frames(column("center", column("stretch", text("words")))).getValue("words")
        assertEquals(words, centred[2], 1f)
        assertEquals((COLUMN - words) / 2, centred[0], 1f)
    }

    /** The chart isn't laid out before its column has a width, so it can't be what gives it one. */
    @Test
    fun aChartInACellHasAWidthBeforeItIsLaidOut() {
        val chart = """{"id":"chart","component":"Chart","canvas":{"kind":"Chart","props":{}}}"""
        val table = { rows: String -> """{"id":"table","component":"Table","columns":[{"title":"","numeric":false},{"title":"City","numeric":false}],"rows":[$rows]}""" }
        val beside = frames(table("""[{"kind":"node","node":$chart},{"kind":"node","node":${text("words", "Paris")}}]""")).getValue("words")
        assertTrue("$beside", beside[0] >= 240)
    }
}
