package app.motile.transcript

import app.motile.core.json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BubbleStampTest {
    @Test
    fun aBubbleShowsItsTimeOnlyOnItsLastPart() {
        assertNotNull(ChatBubble.of(json("at" to 1_700_000_000.0), underLine = false).stamp)
        assertNull(ChatBubble.of(json("at" to 1_700_000_000.0, "joins_below" to true), underLine = false).stamp)
        assertNull(ChatBubble.of(json(), underLine = false).stamp)
    }

    @Test
    fun theTimeSitsOnTheLastLineWhereItHasRoom() {
        val fit = BubbleStamp.fit(lastLineEnd = 50.4f, width = 30, gap = 10, inner = 100, widest = 200, grows = true)
        assertEquals(100, fit.inner)
        assertFalse(fit.ownLine)
    }

    @Test
    fun aBubbleThatHugsItsTextWidensForTheTime() {
        val fit = BubbleStamp.fit(lastLineEnd = 80f, width = 30, gap = 10, inner = 100, widest = 200, grows = true)
        assertEquals(120, fit.inner)
        assertFalse(fit.ownLine)
    }

    @Test
    fun theTimeTakesALineOfItsOwnWhereTheBubbleCantWiden() {
        val wide = BubbleStamp.fit(lastLineEnd = 80f, width = 30, gap = 10, inner = 100, widest = 200, grows = false)
        assertEquals(100, wide.inner)
        assertTrue(wide.ownLine)
        val full = BubbleStamp.fit(lastLineEnd = 190f, width = 30, gap = 10, inner = 195, widest = 200, grows = true)
        assertEquals(195, full.inner)
        assertTrue(full.ownLine)
    }
}
