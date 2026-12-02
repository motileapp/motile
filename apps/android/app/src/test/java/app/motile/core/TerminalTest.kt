package app.motile.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalTest {
    private fun line(text: String, wrapped: Boolean = false) = TerminalLine(listOf(TerminalRun(0, text, null, null, 0, false)), wrapped)

    private fun texts(screen: TerminalScreen) = (0 until screen.lineCount).map { screen.line(it).text() }

    @Test
    fun theFirstChangeHasEverythingAndLaterOnesOnlyWhatChanged() {
        val first = parseJSON(
            """{"terminal_id":"t","status":"showing","change":{"size":[20,3],"history":[{"runs":[{"col":0,"text":"old"}]}],
            "rows":[{"row":0,"line":{"runs":[{"col":0,"text":"${'$'} ls"}]}},{"row":1,"line":{}},{"row":2,"line":{}}],
            "cursor":{"row":0,"col":4,"shape":"beam"},"title":"zsh","modes":{"alternate_screen":false,"mouse":false}}}""",
        )!!
        val event = TerminalEvent.of(first)
        assertEquals(TerminalStatus.Showing, event.status)
        val screen = TerminalScreen()
        screen.apply(event.change!!)
        assertEquals(20 to 3, screen.cols to screen.rows)
        assertEquals(listOf("old", "$ ls", "", ""), texts(screen))
        assertEquals(TerminalCursor(0, 4, TerminalCursor.Shape.Beam), screen.cursor)
        assertEquals("zsh", screen.title)

        // Lines that scroll off the top go into the history, and the rows that changed are replaced.
        screen.apply(TerminalChange(scrolled = listOf(line("$ ls")), rows = listOf(0 to line("a.txt"), 1 to line("$"))))
        assertEquals(listOf("old", "$ ls", "a.txt", "$", ""), texts(screen))
        assertEquals(1L, screen.scrolledIn)

        // A new size starts the screen again, and a full screen program's modes are kept.
        screen.apply(TerminalChange(size = 10 to 2, rows = listOf(1 to line("~")), modes = TerminalModes(alternateScreen = true)))
        assertEquals(listOf("old", "$ ls", "", "~"), texts(screen))
        assertEquals(true, screen.modes.takesScrolls)
    }

    @Test
    fun theHistoryKeepsItsLastLines() {
        val screen = TerminalScreen()
        screen.apply(TerminalChange(size = 10 to 1, history = (1..TerminalScreen.HISTORY_LINES).map { line("$it") }))
        screen.apply(TerminalChange(scrolled = listOf(line("next"))))
        assertEquals(TerminalScreen.HISTORY_LINES, screen.history.size)
        assertEquals("2", screen.history.first().text())
        assertEquals("next", screen.history.last().text())
    }

    @Test
    fun aLineReadsAsItsColumns() {
        val runs = listOf(
            TerminalRun(0, "ls", null, null, 0, false),
            TerminalRun(3, "-la", 2, null, TerminalRun.BOLD, false),
            TerminalRun(7, "漢", null, null, 0, true),
            TerminalRun(9, "x", null, null, 0, false),
        )
        val line = TerminalLine(runs)
        assertEquals("ls -la 漢x", line.text())
        assertEquals("-la", line.text(3, 6))
        assertEquals("漢x", line.text(7))
    }

    @Test
    fun anEndedTerminalWithoutAWordIsGoneAndOneWithAWordSaysIt() {
        val ended = TerminalEvent.of(parseJSON("""{"terminal_id":"t","status":"ended"}""")!!)
        assertEquals(TerminalStatus.Ended, ended.status)
        assertNull(ended.message)
        val closed = TerminalEvent.of(parseJSON("""{"terminal_id":"t","status":"ended","message":"This terminal was closed."}""")!!)
        assertEquals("This terminal was closed.", closed.message)
    }

    @Test
    fun aHeldControlTakesTheKeyOfWhatIsTyped() {
        assertEquals("KeyC" to false, TerminalModel.keyOf('c'))
        assertEquals("KeyC" to true, TerminalModel.keyOf('C'))
        assertEquals("BracketLeft" to false, TerminalModel.keyOf('['))
        assertEquals("Backquote" to true, TerminalModel.keyOf('~'))
        assertEquals("Digit2" to true, TerminalModel.keyOf('@'))
        assertNull(TerminalModel.keyOf('é'))
    }
}
