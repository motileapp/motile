package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.TranscriptModel
import app.motile.platform.Platform
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A long message shows its start while it is cut, where it stands once the message is open. */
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
}
