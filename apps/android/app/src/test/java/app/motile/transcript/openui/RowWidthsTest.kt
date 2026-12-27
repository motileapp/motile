package app.motile.transcript.openui

import org.junit.Assert.assertEquals
import org.junit.Test

/** The widths a row gives what it holds by its content, and a column as wide as its content a box of a part of its width. */
class RowWidthsTest : LaidOutPrograms() {
    private val radius = """"radius":{"kind":"lg","points":12}"""

    private fun child(component: String, fields: String) = """{"id":"child","component":"$component",$fields}"""

    private fun canvas(kind: String, props: String = "") = child(kind, """"canvas":{"kind":"$kind","props":{$props}}""")

    private val video = child("YouTube", """"url":"https://example.com","title":"A video",$radius""")
    private val page = child("HtmlView", """"html":"<p>Hi</p>","height":100,"title":"A page","streaming":false,$radius,"flow":false""")
    private val grid = child("Grid", """"children":[${text("a")},${text("b")}],"columns":2,"min_child_width":null,"gap":12""")

    /** A row whose child is `share` of its width. */
    private fun sharedRow(child: String, share: Float) =
        """{"id":"row","component":"Row","children":[$child],"gap":0,"align":"stretch","justify":"start","wrap":false,
            "sizing":[{"basis":"length","length":{"unit":"fraction","value":$share},"grow":0,"shrink":true}]}"""

    @Test
    fun whatHasNoWidthOfItsOwnTakesTheRows() {
        for (child in listOf(video, page, grid, child("Divider", """"a11y":null"""))) {
            assertEquals(child, COLUMN, frames(row(child)).getValue("child")[2], 0f)
        }
        val input = child("Input", """"value":"","number":false,"label":"Name","placeholder":null,"error":null,"disabled":null""")
        val area = child("TextArea", """"value":"","rows":3,"label":"Notes","placeholder":null,"error":null,"disabled":null""")
        val image = child("SearchImage", """"query":"Lisbon","aspect_ratio":1.5,$radius,"fit":"cover","photos":{"state":"waiting","media":[]}""")
        for (child in listOf(video, page, grid, canvas("Chart"), canvas("Diagram"), canvas("Heatmap"), slider, input, area, image)) {
            assertEquals(child, COLUMN, frames(row(column("stretch", text("words"), child))).getValue("column")[2], 0f)
            assertEquals(child, COLUMN, frames(row(box(column("center", child)))).getValue("box")[2], 0f)
        }
    }

    @Test
    fun aDrawingTakesItsOwnWidth() {
        val view = """"viewBox":"0 0 100 40","children":[]"""
        assertEquals(120f, frames(row(column("stretch", canvas("Svg", """$view,"width":120""")))).getValue("column")[2], 0f)
        assertEquals(280f, frames(row(column("stretch", canvas("Svg", view)))).getValue("column")[2], 0f)
    }

    @Test
    fun aDrawingTakesItsShareOfTheRowOnce() {
        val drawing = { width: String -> canvas("Svg", """"viewBox":"0 0 100 40","children":[],"width":"$width"""") }
        assertDrawn(300f, 120f, sharedRow(drawing("50%"), 0.5f))
        assertDrawn(150f, 60f, row(drawing("25vw")))
        assertDrawn(100f, 40f, box(sharedRow(drawing("50%"), 0.5f), width = """{"unit":"points","value":200}"""))
    }

    /** Core lays a drawing out off the main thread, so its frame is read until it is the expected one, for five seconds. */
    private fun assertDrawn(width: Float, height: Float, program: String) {
        val size = { frames(program)["child"]?.drop(2) }
        repeat(250) {
            if (size() == listOf(width, height)) return
            Thread.sleep(20)
        }
        assertEquals(program, listOf(width, height), size())
    }

    @Test
    fun aTimerKeepsItsButtonsBesideItsTime() {
        val button = """"icon":{"name":"play","glyph":"\ue13c"},"disabled":null"""
        val timer = child("Timer", """"label":"Tea","time":"1:00","seconds":60,"running":false,"done":false,
            "toggle":{"label":"Start",$button},"reset":{"label":"Reset",$button},$radius""")
        assertEquals(frames(timer).getValue("child")[3], frames(row(timer)).getValue("child")[3], 0f)
    }

    @Test
    fun aBoxOfAPartOfItsParentsWidthIsThatWide() {
        val half = box(text("half"), width = """{"unit":"fraction","value":0.5}""")
        assertEquals(listOf(0f, COLUMN / 2), frames(sharedRow(half, 0.5f)).getValue("box").let { listOf(it[0], it[2]) })
        val held = frames("""{"id":"outer","component":"Col","children":[${column("stretch", text("words"), half)}],"spacing":[0],"align":"center"}""")
        assertEquals(listOf(0f, COLUMN / 2), held.getValue("box").let { listOf(it[0], it[2]) })
        assertEquals(COLUMN, held.getValue("column")[2], 0f)
    }
}
