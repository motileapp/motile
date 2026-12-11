package app.motile.panel

import org.junit.Assert.assertEquals
import org.junit.Test

class CodeFindTest {
    private fun whole(vararg lines: String) = CodeDocument("file", listOf(CodeFile.whole("a.kt", lines.toList())), truncated = false, headed = false)

    @Test
    fun findsThePhraseWhateverItsCaseAndAccents() {
        val document = whole("val Caf\u00E9 = CAFE", "na\u00EFve cafe")
        assertEquals(
            listOf(CodeMatch(0, 0, 4, 8), CodeMatch(0, 0, 11, 15), CodeMatch(0, 1, 6, 10)),
            findInCode("caf\u00E9", document),
        )
    }

    @Test
    fun matchesDoNotOverlapAndABlankQueryFindsNothing() {
        val document = whole("aaaaa")
        assertEquals(listOf(CodeMatch(0, 0, 0, 2), CodeMatch(0, 0, 2, 4)), findInCode("aa", document))
        assertEquals(emptyList<CodeMatch>(), findInCode("  ", document))
    }

    @Test
    fun offsetsAreInTheOriginalTextPastSurrogatesAndAccentsWrittenApart() {
        // Two UTF-16 units of an emoji, then an e with its accent written after it.
        val document = whole("\uD83D\uDE00 e\u0301x EX")
        assertEquals(listOf(CodeMatch(0, 0, 3, 5), CodeMatch(0, 0, 7, 8)), findInCode("e", document))
        assertEquals(listOf(CodeMatch(0, 0, 3, 6), CodeMatch(0, 0, 7, 9)), findInCode("\u00C9X", document))
    }

    @Test
    fun findsInEveryFileButNotInNotes() {
        val diff = CodeDocument(
            "diff",
            listOf(
                CodeFile("a.txt", null, "modified", 1, 0, null, listOf("@@ find @@", "find me"), intArrayOf(3, 1), IntArray(2), IntArray(2), 10),
                CodeFile("b.bin", null, "added", 0, 0, null, listOf("Binary file"), intArrayOf(3), IntArray(1), IntArray(1), 11),
                CodeFile("c.txt", null, "added", 1, 0, null, listOf("Find"), intArrayOf(1), IntArray(1), IntArray(1), 4),
            ),
            truncated = false,
            headed = true,
        )
        assertEquals(listOf(CodeMatch(0, 1, 0, 4), CodeMatch(2, 0, 0, 4)), findInCode("find", diff))
        assertEquals(emptyList<CodeMatch>(), findInCode("binary", diff))
    }

    @Test
    fun stepsWrapAroundBothWays() {
        val find = CodeFind()
        find.open()
        find.query = "a"
        find.found("a", listOf(CodeMatch(0, 0, 0, 1), CodeMatch(0, 1, 0, 1), CodeMatch(0, 2, 0, 1)), 2)
        assertEquals("3/3", find.label)
        find.step(back = false)
        assertEquals("1/3", find.label)
        find.step(back = true)
        assertEquals("3/3", find.label)
        find.found("a", emptyList(), null)
        assertEquals("0/0", find.label)
    }

    @Test
    fun stepsAskedWhileSearchingAreTakenOnceTheMatchesAreFound() {
        val find = CodeFind()
        find.open()
        find.query = "a"
        find.step(back = false)
        find.step(back = false)
        assertEquals("0/0", find.label)
        find.found("a", listOf(CodeMatch(0, 0, 0, 1), CodeMatch(0, 1, 0, 1), CodeMatch(0, 2, 0, 1)), 0)
        assertEquals("3/3", find.label)
    }
}
