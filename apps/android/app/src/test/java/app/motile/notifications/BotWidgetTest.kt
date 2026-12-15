package app.motile.notifications

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class BotWidgetTest {
    private val atlas = KeptBot("studio", "Studio", "atlas", "chat-1", "Atlas", "cloud", "blue")
    private val scout = KeptBot("mini", "Mini", "atlas", "chat-2", "Scout", "drop", "red")

    @Test
    fun aKeptBotReadsBackAsItWasKept() {
        assertEquals(atlas, KeptBot.of(atlas.json))
    }

    @Test
    fun eachWidgetShowsItsOwnBotAcrossServersAndNoneOnceItIsGone() {
        val kept = KeptBots.Kept(listOf(atlas, scout), mapOf("1" to atlas.id, "2" to scout.id, "3" to "studio/gone"))
        assertEquals(atlas, kept.bot(1))
        assertEquals(scout, kept.bot(2))
        assertNull(kept.bot(3))
        assertNull(kept.bot(4))
    }
}
