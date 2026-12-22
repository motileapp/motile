package app.motile.transcript

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which way out of a bot's page shows, on a page of twenty screens of a hundred points. */
class PageJumpsTest {
    private fun PageJumps.to(above: Float, content: Float = 2000f) = follow(above, content - 100f - above, screen = 100f)

    private fun shown(vararg above: Float, content: Float = 2000f): PageJumps.Way? =
        PageJumps(turn = 24f).apply { above.forEach { to(it, content) } }.shown

    @Test
    fun theWayDownShowsFiveScreensDownUntilTheLastScreen() {
        assertNull(shown(300f, 499f))
        assertEquals(PageJumps.Way.Bottom, shown(300f, 500f))
        assertEquals(PageJumps.Way.Bottom, shown(300f, 1800f))
        assertNull(shown(300f, 1801f))
    }

    @Test
    fun theWayUpShowsScrollingUpUntilFiveScreensFromTheTop() {
        assertEquals(PageJumps.Way.Top, shown(1900f, 1800f))
        assertEquals(PageJumps.Way.Top, shown(1900f, 500f))
        assertNull(shown(1900f, 499f))
    }

    @Test
    fun aWobbleDoesntTurnItAround() {
        assertEquals(PageJumps.Way.Bottom, shown(1000f, 980f, 1000f, 980f))
        assertEquals(PageJumps.Way.Top, shown(1000f, 990f, 980f, 970f))
        assertEquals(PageJumps.Way.Top, shown(1000f, 900f, 920f))
        assertEquals(PageJumps.Way.Bottom, shown(1000f, 900f, 930f))
    }

    @Test
    fun aShortPageShowsNeither() {
        assertNull(shown(200f, 400f, content = 500f))
        assertNull(shown(400f, 200f, content = 500f))
    }

    @Test
    fun restingLetsItGoUntilTheNextScroll() {
        val jumps = PageJumps(turn = 24f)
        jumps.to(1000f)
        jumps.rested()
        assertNull(jumps.shown)
        jumps.to(1010f)
        assertNull(jumps.shown)
        jumps.to(1030f)
        assertEquals(PageJumps.Way.Bottom, jumps.shown)
    }
}
