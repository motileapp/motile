package app.motile.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelSearchTest {
    private fun part(text: String, matched: Boolean = false) = mapOf("text" to text, "matched" to matched)

    @Test
    fun aRankingKeepsItsSectionsRowsAndWhatTheyWereFoundBy() {
        val ranking = PanelRanking.of(
            json(
                "type" to "panel", "session" to 7, "query" to "dep", "searching" to true,
                "sections" to listOf(
                    mapOf("title" to "Commands", "rows" to listOf(mapOf("kind" to "item", "id" to "archive", "title" to listOf(part("Archive"))))),
                    mapOf(
                        "title" to "In Messages",
                        "rows" to listOf(
                            mapOf(
                                "kind" to "thread", "id" to "t1", "server_id" to "s",
                                "title" to listOf(part("Fix the "), part("dep", true), part("loy")),
                                "hint" to mapOf("label" to "Branch", "parts" to listOf(part("dep", true))),
                                "message" to mapOf("server_id" to "s", "thread_id" to "t1", "speaker" to "user", "parts" to listOf(part("the dep", false)), "item_id" to "i9"),
                            ),
                        ),
                    ),
                ),
            ),
        )
        assertEquals(7L, ranking.session)
        assertEquals(listOf("Commands", "In Messages"), ranking.sections.map { it.title })
        val item = ranking.sections[0].rows[0]
        assertEquals(PanelRanking.Kind.Item, item.kind)
        assertNull(item.message)
        val thread = ranking.sections[1].rows[0]
        assertEquals(PanelRanking.Kind.Thread, thread.kind)
        assertEquals(listOf(false, true, false), thread.title.map { it.matched })
        assertEquals("Branch", thread.hint?.label)
        assertEquals("i9", thread.message?.itemID)
        assertTrue(thread.message?.byUser == true)
    }

    @Test
    fun foundContentsKeepTheirLinesSpansAndMatches() {
        val found = FoundContents(
            json(
                "files" to listOf(
                    mapOf(
                        "path" to "src/a.rs", "name" to "a.rs", "folder" to "src", "count" to 3,
                        "lines" to listOf(mapOf("line" to 12, "text" to "fn main() {", "spans" to listOf(0, 2, 2), "matches" to listOf(listOf(3, 7)))),
                    ),
                ),
                "matches" to 3, "truncated" to true, "invalid_regex" to false,
            ),
        )
        val line = found.files.single().lines.single()
        assertEquals(12, line.line)
        assertEquals(listOf(0, 2, 2), line.spans.toList())
        assertEquals(listOf(3, 7), line.matches.single().toList())
        assertEquals(3, found.matches)
        assertTrue(found.truncated)
    }

    @Test
    fun theSidebarsSearchKeepsTheChatsFoundByName() {
        val search = MessageSearch.of(
            json(
                "type" to "thread_search", "query" to "dep", "searching" to false, "matches" to emptyList<Any>(),
                "chats" to listOf(mapOf("kind" to "bot", "id" to "b1", "server_id" to "s", "title" to listOf(part("dep", true)))),
            ),
        )
        assertEquals(listOf(PanelRanking.Kind.Bot to "b1"), search.chats.map { it.kind to it.id })
    }
}
