package app.motile.ui

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.width
import app.motile.core.Preferences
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

/** Balanced text wraps in as many lines as at its widest, made as alike in length as they can be. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class BalanceTest {
    @get:Rule val compose = createComposeRule()

    private val measurer = TextMeasurer(createFontFamilyResolver(RuntimeEnvironment.getApplication()), Density(1f), LayoutDirection.Ltr)
    private val style = TextStyle(fontSize = 13.sp)

    private fun natural(text: String) = measurer.measure(text, style).size.width

    private fun lines(text: String, width: Int): List<String> {
        val laid = measurer.measure(text, style, constraints = Constraints(maxWidth = width))
        return (0 until laid.lineCount).map { text.substring(laid.getLineStart(it), laid.getLineEnd(it)).trim() }
    }

    @Test
    fun twoLinesComeOutAlikeInLength() {
        val title = "Bug 5: Keep right-to-left messages inside their bubble"
        val room = natural(title) * 9 / 10
        val width = measurer.balancedWidth(AnnotatedString(title), style, room)
        assertTrue(width < room * 3 / 4)
        assertEquals(listOf("Bug 5: Keep right-to-left", "messages inside their bubble"), lines(title, width))
    }

    @Test
    fun aLongWordStaysWhole() {
        val word = "fixInternationalizationOfRightToLeftText"
        val title = "$word is ok now"
        val width = measurer.balancedWidth(AnnotatedString(title), style, natural(title) - 1)
        assertEquals(word, lines(title, width).first().substringBefore(" "))
    }

    @Test
    fun textThatIsCutKeepsItsRoom() {
        val text = "Looks after the deploys and says what went out, what failed and what is still waiting"
        val room = natural(text) * 2 / 5
        assertEquals(room, measurer.balancedWidth(AnnotatedString(text), style, room, maxLines = 2))
    }

    @Test
    fun aCardFitsItsBalancedTitle() {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        compose.setContent {
            Column {
                InfoCard("Add API Rate Limiting", Modifier.testTag("short")) { InfoSection { Text("api") } }
                InfoCard("Bug 5: Keep right-to-left messages inside their bubble", Modifier.testTag("long")) { InfoSection { Text("api") } }
            }
        }
        val (short, long) = listOf("short", "long").map { compose.onNodeWithTag(it).getUnclippedBoundsInRoot() }
        assertTrue("$short", short.width < 220.dp)
        assertTrue("$long", long.width < 270.dp)
        assertTrue("$long", long.height > short.height)
    }
}
