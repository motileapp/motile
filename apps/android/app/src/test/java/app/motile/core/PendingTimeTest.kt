package app.motile.core

import app.motile.transcript.MessageText
import app.motile.transcript.RowModel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PendingTimeTest {
    private fun message(id: String) = RowModel(id, id, false, RowModel.Kind.User(MessageText("Hi", emptyList(), emptyList(), muted = false), emptyList(), 0.0, false))

    private fun time(item: String) = RowModel("$item/time", item, false, RowModel.Kind.TimeLine("Today 9:41"))

    private fun chat(timeAfter: Double?, rows: List<RowModel> = listOf(message("a"))) = TranscriptModel().apply {
        begin("thread")
        apply(reset = true, start = 0, remove = 0, new = rows, earlier = false, timeAfter = timeAfter)
    }

    @Test
    fun aMessageSentAfterAPauseComesUnderTheTimeAsItWillOnceTheServerHasIt() {
        val transcript = chat(timeAfter = Time.now() - 60)
        transcript.setPending("Hello")
        assertEquals(listOf("pending/time", RowModel.pendingID), transcript.pending.map { it.id })
        assertTrue((transcript.pending.first().kind as RowModel.Kind.TimeLine).label.startsWith("Today "))
        assertTrue(transcript.pending.last().underLine)
    }

    @Test
    fun aMessageComesAloneBeforeThePauseQueuedOrOutsideAChat() {
        val soon = chat(timeAfter = Time.now() + 60)
        soon.setPending("Hello")
        assertEquals(listOf(RowModel.pendingID), soon.pending.map { it.id })
        val queued = chat(timeAfter = 0.0)
        queued.setPending("Hello", queued = true)
        assertEquals(listOf(RowModel.pendingID), queued.pending.map { it.id })
        val thread = chat(timeAfter = null)
        thread.setPending("Hello")
        assertEquals(listOf(RowModel.pendingID), thread.pending.map { it.id })
    }

    @Test
    fun theServersTimeTakesThePlaceOfTheOneShownAtOnce() {
        val transcript = chat(timeAfter = 0.0)
        transcript.setPending("Hello")
        transcript.apply(reset = false, start = 1, remove = 0, new = listOf(time("b"), message("b")), earlier = false, timeAfter = Time.now() + 3600)
        assertTrue(transcript.pending.isEmpty())
        assertTrue("b/time" in transcript.showsAtOnce)
        transcript.setPending("Again")
        assertEquals(listOf(RowModel.pendingID), transcript.pending.map { it.id })
    }
}
