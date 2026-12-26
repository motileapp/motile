package app.motile.core

import app.motile.transcript.MessageText
import app.motile.transcript.RowModel
import org.junit.Assert.assertEquals
import org.junit.Test

class OpenedMessageTest {
    private val long = "A long message. ".repeat(60)

    private fun message(id: String, text: String = long) =
        RowModel(id, id, false, RowModel.Kind.User(MessageText(text, emptyList(), emptyList(), muted = false), emptyList(), 0.0, true))

    private fun TranscriptModel.apply(rows: List<RowModel>, reset: Boolean) = apply(reset, start = 0, remove = 0, new = rows, earlier = false)

    private fun draft() = TranscriptModel().apply {
        begin(null)
        setPending(long, collapsible = true)
        expanded[RowModel.pendingID] = Unit
    }

    @Test
    fun aMessageOpenedOnItsWayStaysOpenWhereItIsOnceTheServerHasIt() {
        val landings = mapOf<String, (TranscriptModel) -> Unit>(
            "a new thread's rows come after it opens" to { it.apply(emptyList(), reset = true); it.apply(listOf(message("a")), reset = false) },
            "a new thread opens with its rows" to { it.apply(listOf(message("a")), reset = true) },
            "the thread is open already" to { it.apply(listOf(message("a")), reset = false) },
        )
        for ((name, land) in landings) {
            val transcript = draft()
            val resets = transcript.resets
            transcript.adopt("thread")
            land(transcript)
            assertEquals(name, setOf("a"), transcript.expanded.keys)
            assertEquals("$name: the view stays where it is", resets, transcript.resets)
        }
    }

    @Test
    fun onlyWhatTheUserOpenedInTheThreadIsOpen() {
        val another = draft()
        another.apply(listOf(message("a", "Something else")), reset = false)
        assertEquals("another message came", emptySet<String>(), another.expanded.keys)
        val takenBack = draft()
        takenBack.setPending(null)
        assertEquals("it was taken back", emptySet<String>(), takenBack.expanded.keys)

        val transcript = draft()
        transcript.apply(listOf(message("a")), reset = false)
        transcript.apply(emptyList(), reset = true)
        transcript.apply(listOf(message("a")), reset = false)
        assertEquals("the server sent the thread anew", setOf("a"), transcript.expanded.keys)
        transcript.begin("next", keepingRows = true)
        transcript.apply(listOf(message("a")), reset = true)
        assertEquals("another thread opened", emptySet<String>(), transcript.expanded.keys)
    }
}
