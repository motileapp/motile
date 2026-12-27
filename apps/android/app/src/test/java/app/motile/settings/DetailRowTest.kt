package app.motile.settings

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.motile.platform.Platform
import app.motile.platform.Symbol
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A detail's value ends where the row does, however many lines it takes. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class DetailRowTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun aValueEndsWhereTheRowDoesOnOneLineAndOnMore() {
        Platform.start(RuntimeEnvironment.getApplication())
        var value by mutableStateOf("")
        var direction by mutableStateOf(LayoutDirection.Ltr)
        compose.setContent {
            CompositionLocalProvider(LocalLayoutDirection provides direction) {
                Box(Modifier.width(360.dp)) { DetailRow(Detail("Reasoning", value, Detail.Icon.Of(Symbol.Gauge))) }
            }
        }
        for (side in LayoutDirection.entries) {
            direction = side
            val ends = listOf("Low, High", "Low, Medium, High, Extra High, Max, Ultracode").map {
                value = it
                val bounds = compose.onNodeWithText(it).getUnclippedBoundsInRoot()
                (if (side == LayoutDirection.Ltr) bounds.right else bounds.left).value
            }
            assertEquals("$side", ends[0], ends[1], 1f)
        }
    }
}
