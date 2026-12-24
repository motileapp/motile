package app.motile.core

import app.motile.transcript.MessageText
import app.motile.transcript.RowModel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a transcript shows while another thread opens in it. */
class OpeningThreadTest {
    private fun message(id: String) = RowModel(id, id, false, RowModel.Kind.User(MessageText("Hi", emptyList(), emptyList(), muted = false), emptyList(), 0.0, false))

    private fun TranscriptModel.take(vararg ids: String, reset: Boolean, loading: Boolean = false) =
        apply(reset, start = 0, remove = 0, new = ids.map(::message), earlier = false, loading = loading)

    private fun TranscriptModel.shown() = rows.map { it.id }

    private fun opening() = TranscriptModel().apply {
        begin("before")
        take("a", reset = true)
        begin("next", keepingRows = true)
    }

    @Test
    fun aThreadWhoseRowsTakeLongDoesNotShowTheOnesBefore() {
        val transcript = opening()
        assertEquals(listOf("a"), transcript.shown())
        transcript.dropKeptRows()
        assertEquals(emptyList<String>(), transcript.shown())
        assertFalse(transcript.isEmpty)
        transcript.take("old", reset = false)
        assertEquals("what it was sent while it was last open doesn't show", emptyList<String>(), transcript.shown())
        transcript.take("b", reset = true)
        assertEquals(listOf("b"), transcript.shown())
        assertFalse(transcript.isLoading)
    }

    @Test
    fun aThreadThatCannotBeOpenedIsEmpty() {
        val transcript = opening()
        transcript.dropKeptRows(failed = true)
        assertEquals(emptyList<String>(), transcript.shown())
        assertTrue(transcript.isEmpty)
    }

    @Test
    fun aThreadWhoseServerHasYetToSendItsRowsLoadsUntilTheyComeOrThereAreNone() {
        val ends = listOf<TranscriptModel.() -> Unit>({ take("b", reset = false) }, { changeLive(true) })
        val ended = ends.map { end ->
            opening().apply {
                take(reset = true, loading = true)
                assertTrue(isLoading)
                assertFalse(isEmpty)
                end()
                assertFalse(isLoading)
            }
        }
        assertEquals(listOf(false, true), ended.map { it.isEmpty })
    }
}
