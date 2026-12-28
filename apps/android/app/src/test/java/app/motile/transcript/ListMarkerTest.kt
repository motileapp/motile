package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.TranscriptModel
import app.motile.platform.Platform
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A list's marker stands whole on one line before its item's text, however wide it is. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34, 36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class ListMarkerTest {
    @get:Rule val compose = createComposeRule()

    private var row by mutableStateOf<RowModel?>(null)
    private var fontScale by mutableStateOf(1f)
    /** How far in an item's text is, past the marker's place. */
    private val indent = 44f

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        val store = AppStore(app)
        val actions = TranscriptActions(store, TranscriptModel(), ofAgent = false)
        compose.setContent {
            CompositionLocalProvider(
                LocalStore provides store, LocalTranscript provides actions, LocalDensity provides Density(LocalDensity.current.density, fontScale),
            ) {
                Box(Modifier.width(400.dp)) { row?.let { TranscriptRow(it) } }
            }
        }
    }

    /** The lines of the marker, where it is, and where its item's text is. */
    private fun laidOut(marker: String, scale: Float): Triple<Int, Rect, Rect> {
        val (number, text) = texts(marker, scale)
        return Triple(number.first, number.second, text.second)
    }

    /** The lines and the place of the marker and of its item's text, in a chat's `bubble` or not. */
    private fun texts(marker: String, scale: Float, bubble: String = ""): List<Pair<Int, Rect>> {
        val item = "$marker\\tAn item"
        fontScale = scale
        row = RowModel.parse(
            Json.parseToJsonElement(
                """{"id": "a", "item": "a", "kind": "prose", "text": "$item\n", "runs": [],
                    "paras": [{"start": 0, "len": ${marker.length + 9}, "kind": "list_item", "depth": 1, "marker": true, "quotes": []}]$bubble}""",
            ).jsonObject,
        )
        compose.waitForIdle()
        return compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).fetchSemanticsNodes().take(2).map { node ->
            val laid = mutableListOf<TextLayoutResult>().also { node.config[SemanticsActions.GetTextLayoutResult].action!!(it) }.single()
            laid.lineCount to node.boundsInRoot
        }
    }

    @Test
    fun aNumberStandsOnOneLineClearOfItsText() {
        for (scale in listOf(1f, 1.15f, 1.3f, 1.5f, 1.8f, 2f)) for (marker in listOf("1.", "10.", "100.")) {
            val (lines, number, text) = laidOut(marker, scale)
            assertEquals("lines of $marker at $scale", 1, lines)
            assertTrue("$marker ends at ${number.right}, its text starts at ${text.left}, at $scale", number.right <= text.left)
        }
    }

    @Test
    fun aMarkerThatFitsLeavesTheTextAtItsIndent() {
        for (marker in listOf("•" to 1f, "•" to 2f, "1." to 1f, "9." to 1.15f)) {
            assertEquals(marker.toString(), indent, laidOut(marker.first, marker.second).third.left, 0.5f)
        }
    }

    @Test
    fun theTextsOfWiderNumbersStartUnderEachOther() {
        val starts = listOf("10.", "11.", "99.").map { laidOut(it, 1f).third.left }
        assertEquals(1, starts.distinct().size)
        assertTrue(starts.first() > indent)
    }

    private fun indents(depth: Int, quotes: List<Int>, marked: Boolean) =
        Indents(depth, quotes, marked).let { listOf(it.marker, it.text) to listOf(it.bars, it.innerBars) }

    @Test
    fun aQuotesBarsStandBesideWhatItQuotes() {
        assertEquals("a quote in an item", listOf(36f, 36f) to listOf(listOf(23f), emptyList()), indents(1, listOf(1), marked = false))
        assertEquals("a quote an item starts with", listOf(4f, 36f) to listOf(emptyList(), listOf(1f)), indents(1, listOf(1), marked = true))
        assertEquals("a list in a quote", listOf(18f, 36f) to listOf(listOf(1f), emptyList()), indents(1, listOf(0), marked = true))
        assertEquals("a quote in it", listOf(50f, 50f) to listOf(listOf(1f, 37f), emptyList()), indents(1, listOf(0, 1), marked = false))
        assertEquals("a quote in a quote", listOf(28f, 28f) to listOf(listOf(1f, 15f), emptyList()), indents(0, listOf(0, 0), marked = false))
    }

    @Test
    fun aBubbleIsWideEnoughForItsNumberAndItsText() {
        for (scale in listOf(1f, 1.5f, 2f)) for (marker in listOf("1.", "10.", "100.")) {
            assertEquals("$marker at $scale", listOf(1, 1), texts(marker, scale, bubble = """, "bubble": {"first": true, "last": true, "at": 1790000000}""").map { it.first })
        }
    }
}
