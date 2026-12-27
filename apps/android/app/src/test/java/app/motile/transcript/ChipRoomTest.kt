package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.composer.SkillChip
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.SkillSpan
import app.motile.core.TranscriptModel
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A chip looks the same wherever it stands on its line. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class ChipRoomTest {
    @get:Rule val compose = createComposeRule()

    private var row by mutableStateOf<RowModel?>(null)
    private var width by mutableStateOf(600.dp)

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        val store = AppStore(app)
        val actions = TranscriptActions(store, TranscriptModel(), ofAgent = false)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store, LocalTranscript provides actions) {
                Box(Modifier.width(width)) { row?.let { TranscriptRow(it) } }
            }
        }
    }

    private fun laidOut(text: String): TextLayoutResult {
        val chip = SkillSpan(text.indexOf('$'), 2, "x", "Review")
        row = RowModel("a", "a", false, RowModel.Kind.User(MessageText(text, emptyList(), listOf(chip), muted = false), emptyList(), 0.0, false))
        compose.waitForIdle()
        val node = compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).fetchSemanticsNodes().first()
        return mutableListOf<TextLayoutResult>().also { node.config[SemanticsActions.GetTextLayoutResult].action!!(it) }.first()
    }

    /** The room before the chip's name and the room after it, from its box's sides. */
    private fun rooms(text: String): Pair<Float, Float> {
        val laid = laidOut(text)
        val start = text.indexOf('$')
        val shown = SkillChip.shown(SkillSpan(start, 2, "x", "Review"), text)
        val box = SkillChip.pieces(laid, start, start + shown.length).single()
        val name = (start + shown.indexOf("Review")).let { laid.stretches(it, it + "Review".length).single() }
        return name.left - box.left to box.right - name.right
    }

    @Test
    fun aChipKeepsTheRoomOfItsIconWhereverItStandsOnItsLine() {
        val (before, after) = rooms("see \$x now")
        for (text in listOf("\$x now", "see \$x", "\$x", "first\n\$x now", "\$x\nsecond")) {
            assertEquals("before the name in \"$text\"", before, rooms(text).first, 0.5f)
            assertEquals("after the name in \"$text\"", after, rooms(text).second, 0.5f)
        }
    }

    @Test
    fun aChipThatEndsTheWidestLineStaysOnIt() {
        assertEquals(2, laidOut("first \$x\nsecond").lineCount)
    }

    @Test
    fun aChipThatWrapsAfterAHyphenKeepsTheRoomOfItsIcon() {
        val before = rooms("see \$x now").first
        width = 240.dp
        assertEquals(before, rooms("it says so in well-\$x").first, 0.5f)
    }

    @Test
    fun copyingTheWordThatTouchesAChipLeavesTheChipOut() {
        val laid = laidOut("see\$x now")
        val word = laid.layoutInput.text.subSequence(laid.getWordBoundary(1))
        assertEquals("see", TextMarks.copied(listOf(word), "\n"))
        assertEquals("see\$x now", TextMarks.copied(listOf(laid.layoutInput.text), "\n"))
    }
}
