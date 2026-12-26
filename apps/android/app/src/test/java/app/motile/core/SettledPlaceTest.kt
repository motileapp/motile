package app.motile.core

import app.motile.transcript.MessageText
import app.motile.transcript.RowModel
import org.junit.Assert.assertEquals
import org.junit.Test

class SettledPlaceTest {
    private fun message(id: String) = RowModel(id, id, false, RowModel.Kind.User(MessageText("Hi", emptyList(), emptyList(), muted = false), emptyList(), 0.0, false))

    private var viewPlace: TranscriptPlace? = null
    private var isFarFromEnd = true
    private val kept = mutableListOf<Pair<String, TranscriptPlace?>>()

    private fun opened(at: TranscriptPlace?) = TranscriptModel().apply {
        placeOfView = { viewPlace }
        viewIsFarFromEnd = { isFarFromEnd }
        begin("thread")
        apply(reset = true, start = 0, remove = 0, new = listOf(message("a"), message("b")), earlier = false, at = at)
    }

    private fun TranscriptModel.settle() = settled { threadID, place -> kept += threadID to place }

    @Test
    fun aPlaceIsKeptOnlyWhenTheViewSettlesSomewhereElse() {
        val left = TranscriptPlace("a", 12f)
        viewPlace = left
        val transcript = opened(at = left)
        transcript.settle()
        assertEquals(emptyList<Pair<String, TranscriptPlace?>>(), kept)
        viewPlace = TranscriptPlace("b", 0f)
        transcript.settle()
        transcript.settle()
        viewPlace = null
        transcript.settle()
        assertEquals(listOf("thread" to TranscriptPlace("b", 0f), "thread" to null), kept)
    }

    @Test
    fun nothingIsKeptBeforeTheThreadsRowsAreIn() {
        viewPlace = TranscriptPlace("old", 4f)
        val transcript = opened(at = null)
        transcript.begin("next", keepingRows = true)
        transcript.settle()
        transcript.begin("other")
        transcript.settle()
        assertEquals(emptyList<Pair<String, TranscriptPlace?>>(), kept)
    }

    @Test
    fun aPlaceNearTheEndIsNotKeptAndLetsGoOfTheOneKept() {
        viewPlace = TranscriptPlace("a", 12f)
        val transcript = opened(at = null)
        transcript.settle()
        isFarFromEnd = false
        viewPlace = TranscriptPlace("b", 4f)
        transcript.settle()
        transcript.leave { kept += "left" to it }
        assertEquals(listOf("thread" to TranscriptPlace("a", 12f), "thread" to null, "left" to null), kept)
    }

    @Test
    fun aThreadLeftWhereItOpenedOpensThereAgain() {
        val left = TranscriptPlace("a", 12f)
        viewPlace = left
        isFarFromEnd = false
        opened(at = left).leave { kept += "left" to it }
        assertEquals(listOf<Pair<String, TranscriptPlace?>>("left" to left), kept)
    }
}
