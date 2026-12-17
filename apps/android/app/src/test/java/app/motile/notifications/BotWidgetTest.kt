package app.motile.notifications

import app.motile.core.AlertKind
import app.motile.core.PushedAlert
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class BotWidgetTest {
    private val atlas = KeptBot("studio", "Studio", "atlas", "chat-1", "Atlas", "cloud", "blue", "All green.", 9.0, KeptBot.State.Working, "Check the deploys")
    private val scout = KeptBot("mini", "Mini", "atlas", "chat-2", "Scout", "drop", "red")

    private fun alert(kind: AlertKind, body: String) = PushedAlert("a", "studio", "chat-1", kind, "Atlas", "", body, at = 20.0, botID = "atlas")

    @Test
    fun aKeptBotReadsBackAsItWasKept() {
        assertEquals(atlas, KeptBot.of(atlas.json))
        assertEquals(scout, KeptBot.of(scout.json))
    }

    @Test
    fun eachWidgetShowsItsOwnBotAcrossServersAndNoneOnceItIsGone() {
        val kept = KeptBots.Kept(listOf(atlas, scout), mapOf("1" to atlas.id, "2" to scout.id, "3" to "studio/gone"))
        assertEquals(atlas, kept.bot(1))
        assertEquals(scout, kept.bot(2))
        assertNull(kept.bot(3))
        assertNull(kept.bot(4))
    }

    @Test
    fun aReplyBecomesTheLatestMessageOnOneLineAndEndsTheWork() {
        val replied = atlas.hearing(alert(AlertKind.Replied, "The deploys\n\nwent out."))
        assertEquals(atlas.copy(preview = "The deploys went out.", lastAt = 20.0, state = KeptBot.State.Idle, routine = null), replied)
        assertEquals("word ".repeat(32).trimEnd() + "…", atlas.hearing(alert(AlertKind.Replied, "word ".repeat(100))).preview)
    }

    @Test
    fun aQuestionLeavesTheBotNeedingYouAndAFailureLeavesItAsItWas() {
        assertEquals(atlas.copy(state = KeptBot.State.NeedsYou), atlas.hearing(alert(AlertKind.Question, "Which color?")))
        assertEquals(atlas, atlas.hearing(alert(AlertKind.Failed, "Failed")))
    }
}
