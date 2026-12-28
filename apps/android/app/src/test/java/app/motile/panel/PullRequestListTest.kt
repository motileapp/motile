package app.motile.panel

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
import app.motile.core.Preferences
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

/** A list's marker in a pull request's text shows whole before its item's text, however wide it is. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34, 36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class PullRequestListTest {
    @get:Rule val compose = createComposeRule()

    private var blocks by mutableStateOf<List<PullRequestText>>(emptyList())
    private var fontScale by mutableStateOf(1f)

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, fontScale)) {
                Box(Modifier.width(400.dp)) { PullRequestTextView(blocks) }
            }
        }
    }

    private class Laid(val shown: String, val place: Rect)

    /** What shows of the marker and of its item's text, and where. */
    private fun laidOut(marker: String, scale: Float): Pair<Laid, Laid> {
        fontScale = scale
        val block = """{"kind": "prose", "text": "$marker\tAn item", "runs": [],
            "paras": [{"start": 0, "len": ${marker.length + 8}, "kind": "list_item", "depth": 1, "marker": true, "quotes": []}]}"""
        blocks = PullRequestText.blocks(listOf(Json.parseToJsonElement(block).jsonObject))
        compose.waitForIdle()
        val texts = compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).fetchSemanticsNodes().map { node ->
            val laid = mutableListOf<TextLayoutResult>().also { node.config[SemanticsActions.GetTextLayoutResult].action!!(it) }.single()
            Laid(laid.layoutInput.text.text.take(laid.getLineEnd(laid.lineCount - 1)), node.boundsInRoot)
        }
        return texts[0] to texts[1]
    }

    @Test
    fun aNumberShowsWholeClearOfItsText() {
        for (scale in listOf(1f, 1.3f, 2f)) for (marker in listOf("1.", "10.", "100.")) {
            val (number, text) = laidOut(marker, scale)
            assertEquals("$marker at $scale", marker, number.shown)
            assertTrue("$marker ends at ${number.place.right}, its text starts at ${text.place.left}, at $scale", number.place.right <= text.place.left)
        }
    }

    @Test
    fun aMarkerThatFitsLeavesTheTextAtItsIndent() {
        for (marker in listOf("•", "☐", "1.")) assertEquals(marker, 44f, laidOut(marker, 1f).second.place.left, 0.5f)
    }
}
