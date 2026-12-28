package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.TerminalRun
import app.motile.core.TranscriptModel
import app.motile.panel.TerminalColors
import app.motile.platform.Platform
import app.motile.theme.Theme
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

/** An opened tool row: its command on a strip, and what it printed in a box of its own. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class ToolPartsTest {
    @get:Rule val compose = createComposeRule()

    private var row by mutableStateOf<RowModel?>(null)
    private var running by mutableStateOf<ToolPart?>(null)
    private lateinit var actions: TranscriptActions

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        val store = AppStore(app)
        actions = TranscriptActions(store, TranscriptModel(), ofAgent = false)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store, LocalTranscript provides actions) {
                Box(Modifier.width(400.dp)) { 
                    row?.let { TranscriptRow(it) }
                    running?.let { ToolPartView(it, followed = true, open = false) {} }
                }
            }
        }
    }

    private fun lines(count: Int) = (1..count).joinToString("\\n") { "line $it" }

    private fun show(parts: String) {
        val json = """{"id": "a", "item": "a", "kind": "tool", "verb": "Ran", "target": "it", "status": "completed", "parts": [$parts]}"""
        row = RowModel.parse(Json.parseToJsonElement(json).jsonObject)
        if (!actions.isExpanded("a")) actions.toggleExpansion("a")
        compose.waitForIdle()
    }

    private fun print(count: Int) {
        running = ToolPart(Json.parseToJsonElement("""{"kind": "output", "text": "${lines(count)}"}""").jsonObject)
        compose.waitForIdle()
    }

    private fun box() = compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange))

    private fun scrolled() = box().fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].let { it.value() to it.maxValue() }

    @Test
    fun aLongCommandShowsItsStartUntilItIsOpened() {
        show("""{"kind": "command", "text": "${lines(9)}", "exit_code": 2}""")
        compose.onNodeWithText("exit 2").assertIsDisplayed()
        val less = compose.onNodeWithText("Show More").getUnclippedBoundsInRoot().top
        compose.onNodeWithText("Show More").performClick()
        val more = compose.onNodeWithText("Show Less").getUnclippedBoundsInRoot().top
        val line = Theme.codeLineHeight.value
        assertTrue((more - less).value in line / 2..line)
    }

    @Test
    fun aShortCommandHasNothingToOpen() {
        show("""{"kind": "command", "text": "${lines(8)}"}""")
        compose.onNodeWithText("Show More").assertDoesNotExist()
    }

    @Test
    fun aRunningOutputStaysAtItsEndUntilScrolledAwayFrom() {
        print(80)
        assertTrue(scrolled().second > 0f)
        assertEquals(scrolled().second, scrolled().first)
        print(120)
        assertEquals(scrolled().second, scrolled().first)
        box().performTouchInput { swipeDown() }
        compose.waitForIdle()
        val away = scrolled().first
        assertTrue(away < scrolled().second)
        print(160)
        assertEquals(away, scrolled().first)
    }

    @Test
    fun codeOnOneVeryLongLineShowsBesideItsNumber() {
        show("""{"kind": "code", "text": "${"x".repeat(20_000)}", "gutter": "1"}""")
        assertEquals(0f, scrolled().first)
        compose.onNodeWithText("1").assertIsDisplayed()
    }

    @Test
    fun printedTextTakesTheTerminalsColours() {
        val palette = Theme.palette
        val styles = intArrayOf(0, 3, 2, 0, TerminalRun.BOLD, 4, 3, 2, 0, TerminalRun.INVERSE)
        val spans = Typesetter.printed("red inv", palette.mutedForeground, styles, palette).spanStyles
        val red = Color(TerminalColors(palette).of(1)!!)
        val bold = spans.single { it.start == 0 && it.end == 3 }.item
        assertEquals(red, bold.color)
        assertEquals(FontWeight.SemiBold, bold.fontWeight)
        val inverse = spans.single { it.start == 4 }.item
        assertEquals(palette.backgroundSecondary, inverse.color)
        assertEquals(red, inverse.background)
    }
}
