package app.motile.transcript

import android.app.Application
import android.content.ClipboardManager
import android.widget.Magnifier
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuItem
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuSession
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuDropdownProvider
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuToolbarProvider
import androidx.compose.foundation.text.contextmenu.provider.TextContextMenuDataProvider
import androidx.compose.foundation.text.contextmenu.provider.TextContextMenuProvider
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.rightClick
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.TranscriptModel
import app.motile.core.UiKind
import app.motile.core.UiNode
import app.motile.platform.Platform
import app.motile.transcript.map.UiMapView
import app.motile.transcript.openui.UiProgram
import kotlinx.coroutines.awaitCancellation
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import java.io.File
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
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements

/** Robolectric can't show the magnifier over the letters under a finger. */
@Implements(Magnifier::class)
class NoMagnifier {
    @Implementation fun show(x: Float, y: Float) = Unit
    @Implementation fun show(x: Float, y: Float, magnifierX: Float, magnifierY: Float) = Unit
    @Implementation fun update() = Unit
    @Implementation fun dismiss() = Unit
}

/** A held word is selected, whatever opens in a window of its own over the text it is in. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w400dp-h800dp-xhdpi", shadows = [NoMagnifier::class])
class HeldTextTest {
    @get:Rule val compose = createComposeRule()

    private val app: Application = RuntimeEnvironment.getApplication()
    private lateinit var store: AppStore

    /** What the selection's toolbar offers while it is up. */
    private val toolbar = object : TextContextMenuProvider {
        var offered: TextContextMenuDataProvider? = null

        override suspend fun showTextContextMenu(dataProvider: TextContextMenuDataProvider) {
            offered = dataProvider
            try {
                awaitCancellation()
            } finally {
                offered = null
            }
        }
    }

    @Before
    fun start() {
        Platform.start(app)
        Preferences.start(app)
        store = AppStore(app)
    }

    private fun show(content: @Composable () -> Unit) = compose.setContent {
        CompositionLocalProvider(
            LocalStore provides store, LocalTranscript provides TranscriptActions(store, TranscriptModel(), ofAgent = false),
            LocalTextContextMenuToolbarProvider provides toolbar, LocalTextContextMenuDropdownProvider provides toolbar,
        ) { Box(Modifier.width(380.dp)) { content() } }
    }

    private fun table(vararg rows: List<String>): RowModel {
        var start = 0
        val paras = rows.flatMapIndexed { row, cells ->
            cells.mapIndexed { column, cell ->
                """{"start": $start, "len": ${cell.length + 1}, "kind": "cell", "table": 0, "row": $row, "column": $column, "columns": ${cells.size}, "header": ${row == 0}, "align": 0}"""
                    .also { start += cell.length + 1 }
            }
        }
        val text = rows.flatMap { it }.joinToString("") { "$it\\n" }
        return RowModel.parse(Json.parseToJsonElement("""{"id": "a", "item": "a", "kind": "prose", "text": "$text", "paras": [${paras.joinToString()}]}""").jsonObject)!!
    }

    private val plans = table(listOf("Plan", "Requests"), listOf("Starter", "sixty per minute"), listOf("Business", "six hundred"))

    /** Holds the text near its start, then slides the finger by `slide` before it lifts. */
    private fun hold(text: String, slide: Offset = Offset.Zero) {
        compose.onNodeWithText(text, useUnmergedTree = true).performTouchInput {
            down(Offset(8f, centerY))
            advanceEventTime(viewConfiguration.longPressTimeoutMillis + 100)
            if (slide != Offset.Zero) for (step in 1..10) moveBy(slide / 10f)
            up()
        }
        compose.waitForIdle()
    }

    private val clipboard get() = app.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString()

    /** What the toolbar's Copy copies. */
    private fun copied(): String {
        val copy = toolbar.offered!!.data().components.filterIsInstance<TextContextMenuItem>().first { it.label == "Copy" }
        compose.runOnUiThread { copy.onClick(object : TextContextMenuSession { override fun close() = Unit }) }
        return clipboard
    }

    @Test
    fun aHeldWordOfACellIsSelectedUnderTheTablesMenu() {
        show { TranscriptRow(plans) }
        hold("sixty per minute")
        compose.onNodeWithText("Copy Table").assertIsDisplayed()
        assertEquals("sixty", copied())
    }

    @Test
    fun aFingerSlidFromAHeldWordSelectsOverTheCells() {
        show { TranscriptRow(plans) }
        val (from, to) = listOf("Starter", "Business").map { compose.onNodeWithText(it, useUnmergedTree = true).getUnclippedBoundsInRoot() }
        hold("Starter", Offset(120f, with(compose.density) { (to.top - from.top).toPx() }))
        assertEquals("Starter\nsixty per minute\nBusiness", copied())
    }

    @Test
    fun anItemOfTheTablesMenuRunsWhenItIsHeldToo() {
        show { TranscriptRow(plans) }
        hold("sixty per minute")
        hold("Copy Table")
        compose.onNodeWithText("Copy Table").assertDoesNotExist()
        assertEquals("Plan\tRequests\nStarter\tsixty per minute\nBusiness\tsix hundred", clipboard)
    }

    /** As a reply still streams in, its rows come anew, and the words selected in a cell they leave as it was stay selected. */
    @Test
    fun aHeldWordOfACellStaysSelectedWhileTheTableGrows() {
        val growing = listOf(listOf("Plan", "Requests"), listOf("Starter", "sixty per minute"), listOf("Business", "six hundred"), listOf("Agency", "a thousand"))
        var shown by mutableStateOf(table(*growing.take(2).toTypedArray()))
        show { TranscriptRow(shown) }
        hold("sixty per minute")
        for (rows in 3..4) {
            shown = table(*growing.take(rows).toTypedArray())
            compose.waitForIdle()
        }
        assertEquals("sixty", copied())
        hold("a thousand")
        assertEquals("a", copied())
    }

    /** With the system's own menu, which a right click opens where the tests can read it. */
    @Test
    fun aSelectionsMenuStartsWithCopy() {
        val prose = RowModel.parse(Json.parseToJsonElement("""{"id": "a", "item": "a", "kind": "prose", "text": "All tests pass\n", "paras": [{"start": 0, "len": 15, "kind": "text"}]}""").jsonObject)!!
        compose.setContent {
            val menus = remember { SystemTextMenus() }
            MakesTextMenus(menus)
            CompositionLocalProvider(
                LocalStore provides store, LocalTranscript provides TranscriptActions(store, TranscriptModel(), ofAgent = false),
                LocalTextContextMenuToolbarProvider provides menus.toolbar, LocalTextContextMenuDropdownProvider provides menus.dropdown,
            ) { Box(Modifier.width(380.dp)) { TranscriptRow(prose) } }
        }
        compose.onNodeWithText("All tests pass", useUnmergedTree = true).performMouseInput { rightClick(Offset(8f, centerY)) }
        val (copy, selectAll) = listOf("Copy", "Select all").map { compose.onNodeWithText(it).getUnclippedBoundsInRoot().top }
        assertTrue("Copy is at $copy, Select all at $selectAll", copy < selectAll)
    }

    private val mapProgram = UiNode.from(Json.parseToJsonElement(File("../../../crates/core/fixtures/openui/map.json").readText()).jsonObject)!!

    @Test
    fun aHeldChoiceOfAMapsFilterIsPicked() {
        val map = (mapProgram.kind as UiKind.Col).children.firstNotNullOf { it.kind as? UiKind.Map }
        var picked: String? = null
        show { SelectionContainer { UiMapView(map, streaming = false, onSelect = {}, onFilter = { picked = it }, engine = false) } }
        compose.onNodeWithText("All Places").performClick()
        hold("Views")
        assertEquals("Views", picked)
        compose.onNodeWithText("Landmarks").assertDoesNotExist()
    }

    @Test
    fun aHeldNoteOfAMapsFullScreenLeavesTheProgramsSelection() {
        show { UiProgram(mapProgram, 380f) }
        compose.onNodeWithText("Expand").performClick()
        compose.onAllNodesWithContentDescription("About this map").onLast().performClick()
        compose.onNodeWithText("Move and zoom", substring = true, useUnmergedTree = true).performTouchInput { longClick(Offset(20f, 20f)) }
        compose.onNodeWithText("Collapse").performClick()
        hold("Tap a pin to choose where to start.")
        assertEquals("Tap", copied())
    }
}
