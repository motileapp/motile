package app.motile.transcript

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TableColumnsTest {
    private val caps = listOf(300f, 300f, 300f)

    @Test
    fun aTableThatFitsIsNotStretched() {
        val widths = TableColumns.widths(floatArrayOf(60f, 50f, 40f), floatArrayOf(120f, 90f, 40f), available = 400, caps, stretches = false)
        assertArrayEquals(intArrayOf(120, 90, 40), widths)
    }

    @Test
    fun aProgramsTableThatFitsFillsItsWidth() {
        val widths = TableColumns.widths(floatArrayOf(60f, 50f, 40f), floatArrayOf(120f, 90f, 40f), available = 500, caps, stretches = true)
        assertEquals(500, widths.sum())
    }

    @Test
    fun columnsShareWhatIsLeftAfterTheirWidestWords() {
        val least = floatArrayOf(100f, 60f, 44f)
        val widths = TableColumns.widths(least, floatArrayOf(400f, 260f, 44f), available = 404, caps, stretches = false)
        assertEquals(404, widths.sum())
        widths.forEachIndexed { column, width -> assertTrue(width >= least[column]) }
        assertEquals(44, widths[2])
    }

    @Test
    fun aColumnIsNeverNarrowerThanItsWidestWordEvenPastItsCap() {
        val widths = TableColumns.widths(floatArrayOf(500f, 100f, 100f), floatArrayOf(800f, 900f, 120f), available = 360, caps, stretches = false)
        assertArrayEquals(intArrayOf(500, 300, 120), widths)
    }

    @Test
    fun aStretchedTablesRoundingIsSpreadAcrossItsColumns() {
        val seven = FloatArray(7) { 10f }
        val widths = TableColumns.widths(seven, seven, available = 100, List(7) { 300f }, stretches = true)
        assertEquals(100, widths.sum())
        assertTrue(widths.max() - widths.min() <= 1)
    }
}
