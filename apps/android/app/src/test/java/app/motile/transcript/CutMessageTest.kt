package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.Preferences
import app.motile.core.Selection
import app.motile.core.Time
import app.motile.core.TranscriptModel
import app.motile.core.json
import app.motile.core.setBots
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A long message shows its start while it is cut, where it stands once the message is open, and in a chat its time clear of the button. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class CutMessageTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun aCutMessageStartsWithItsFirstLine() {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        val store = AppStore(RuntimeEnvironment.getApplication())
        val row = RowModel.pending((1..30).joinToString("\n\n") { "Step $it of the plan to test" }, emptyList(), queued = false, collapsible = true)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store, LocalTranscript provides TranscriptActions(store, TranscriptModel(), ofAgent = false)) {
                Box(Modifier.verticalScroll(rememberScrollState())) { TranscriptRow(row) }
            }
        }
        fun firstLine() = compose.onNodeWithText("Step 1 of the plan to test").getUnclippedBoundsInRoot()
        val cut = firstLine()
        compose.onNodeWithText("Show More").performClick()
        assertEquals(cut, firstLine())
        compose.onNodeWithText("Show Less").performClick()
        assertEquals(cut, firstLine())
    }

    /** Shows a chat's cut message of `lines` in a column `width` wide. */
    private fun showInChat(lines: String, width: Dp, fontScale: Float = 1f): Pair<DpRect, DpRect> {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        val store = AppStore(RuntimeEnvironment.getApplication())
        store.setBots(mapOf("b" to BotInfo.of(json("id" to "b", "chat_id" to "c", "name" to "Scout"))))
        store.select(Selection.Thread("c"))
        val row = RowModel.pending((1..14).joinToString("\n") { "$lines $it" }, emptyList(), queued = false, collapsible = true, at = 0.0)
        compose.setContent {
            CompositionLocalProvider(
                LocalStore provides store, LocalTranscript provides TranscriptActions(store, store.transcript, ofAgent = false),
                LocalDensity provides Density(LocalDensity.current.density, fontScale),
            ) {
                Box(Modifier.width(width)) { TranscriptRow(row) }
            }
        }
        fun bounds(text: String) = compose.onNodeWithText(text, useUnmergedTree = true).getUnclippedBoundsInRoot()
        return bounds("Show More") to bounds(Time.clock(0.0))
    }

    @Test
    fun aNarrowBubbleHoldsItsTimeBesideTheButton() {
        val (button, time) = showInChat("Line", 360.dp)
        assertTrue("$button $time", time.left > button.right + BubbleStamp.gap)
        assertTrue("$button $time", time.top < button.bottom)
    }

    @Test
    fun theTimeStandsUnderTheButtonWhereTheWidestBubbleHasNoRoomBesideIt() {
        val (button, time) = showInChat("Line", 320.dp, fontScale = 2f)
        assertTrue("$button $time", time.top >= button.bottom)
    }
}
