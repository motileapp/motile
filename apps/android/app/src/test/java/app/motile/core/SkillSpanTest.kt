package app.motile.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SkillSpanTest {
    private fun ended(text: String, atEnd: Boolean = false, kind: ChipKind = ChipKind.Skill) =
        SkillSpan(text.indexOf("\$review"), "\$review".length, "review", "review", kind).ended(text, atEnd)

    @Test
    fun aWordIsFinishedOnceASpaceFollowsWhateverPunctuationIsAfterIt() {
        assertTrue(ended("ask \$review now"))
        assertTrue(ended("ask \$review, then"))
        assertTrue(ended("ask \$review.\n"))
        assertFalse(ended("ask \$review"))
        assertFalse(ended("ask \$review."))
    }

    @Test
    fun whatEndsAPastedTextIsFinishedAndALinkAlwaysIs() {
        assertTrue(ended("ask \$review", atEnd = true))
        assertTrue(ended("ask \$review.", atEnd = true))
        assertTrue(ended("ask \$review", kind = ChipKind.Thread))
    }
}
