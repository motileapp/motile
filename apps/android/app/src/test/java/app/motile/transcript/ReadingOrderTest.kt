package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.composer.SkillChip
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.SkillSpan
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

/** The letters of a message and of a reply stand in the order the iOS app shows them, each line read the way its first letter does. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class ReadingOrderTest {
    @get:Rule val compose = createComposeRule()

    private var row by mutableStateOf<RowModel?>(null)
    private var direction by mutableStateOf(LayoutDirection.Ltr)

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        val store = AppStore(app)
        val actions = TranscriptActions(store, TranscriptModel(), ofAgent = false)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store, LocalTranscript provides actions, LocalLayoutDirection provides direction) {
                Box(Modifier.width(600.dp)) { row?.let { TranscriptRow(it) } }
            }
        }
    }

    private fun laidOut(shown: RowModel): List<TextLayoutResult> {
        row = shown
        compose.waitForIdle()
        return compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).fetchSemanticsNodes()
            .map { node -> mutableListOf<TextLayoutResult>().also { node.config[SemanticsActions.GetTextLayoutResult].action!!(it) }.first() }
    }

    private fun message(text: String, vararg chips: SkillSpan) =
        RowModel("a", "a", false, RowModel.Kind.User(MessageText(text, emptyList(), chips.toList(), muted = false), emptyList(), 0.0, false))

    private fun reply(text: String, para: String): RowModel {
        val json = """{"id": "a", "item": "a", "kind": "prose", "text": "$text\n", "paras": [{"start": 0, "len": ${text.length + 1}, $para}]}"""
        return RowModel.parse(Json.parseToJsonElement(json).jsonObject)!!
    }

    /** The letters of each line, from left to right. */
    private fun TextLayoutResult.shown(): List<String> = (0 until lineCount).map { line ->
        (getLineStart(line) until getLineEnd(line, visibleEnd = true)).sortedBy { getBoundingBox(it).center.x }.map { layoutInput.text[it] }.joinToString("")
    }

    @Test
    fun eachLineReadsTheWayItsFirstLetterDoes() {
        val lines = mapOf(
            "שלום server עולם." to ".םלוע server םולש",
            "the שלום עולם server." to "the םלוע םולש server.",
            "1. שלום, עולם!" to "!םלוע ,םולש .1",
            "server: שלום, עולם!" to "server: םלוע ,םולש!",
        )
        val kinds = listOf(""""kind": "body"""", """"kind": "heading", "level": 2""", """"kind": "quote", "depth": 1""", """"kind": "list_item", "depth": 1""", """"kind": "cell"""")
        for ((text, shown) in lines) {
            assertEquals(shown, laidOut(message(text)).first().shown().single())
            for (kind in kinds) assertEquals("$kind $text", shown, laidOut(reply(text, kind)).single().shown().single())
        }
        assertEquals(lines.values.take(2), laidOut(message(lines.keys.take(2).joinToString("\n"))).first().shown())
    }

    @Test
    fun aLineStartsAtTheSameSideWhicheverWayItReads() {
        for (side in LayoutDirection.entries) {
            direction = side
            for (text in listOf("the server restarts", "שלום server עולם", "the server restarts and שלום")) {
                val laid = laidOut(reply("the server restarts, a longer line than the other\u2028$text", """"kind": "body"""")).single()
                if (side == LayoutDirection.Ltr) assertEquals(text, 0f, laid.getLineLeft(1), 1f)
                else assertEquals(text, laid.size.width.toFloat(), laid.getLineRight(1), 1f)
            }
        }
    }

    @Test
    fun aBoxLiesBehindItsOwnLettersOnly() {
        val laid = laidOut(message("see שלום 2026 now")).first()
        val number = laid.stretches(9, 13).single()
        assertTrue(number.right <= laid.stretches(4, 8).single().left)
        assertEquals(listOf(true, false), laid.stretches(9, 17).map { it.left <= number.left })
    }

    @Test
    fun aChipsIconStandsBesideItsNameWhicheverWayTheLineReads() {
        for (text in listOf("see \$x now", "\$x now", "שלום \$x עולם", "\$x עולם", "שלום \$x, both ways", "both ways \$x עולם")) {
            for ((label, mirrored) in listOf("Review" to false, "בדיקה" to true)) {
                val chip = SkillSpan(text.indexOf('$'), 2, "x", label)
                val shown = SkillChip.shown(chip, text)
                val laid = laidOut(message(text, chip)).first()
                val name = (chip.start + shown.indexOf(label)).let { laid.stretches(it, it + label.length).single() }
                val lead = SkillChip.pieces(laid, chip.start, chip.start + shown.length).single().lead!!
                assertEquals("$label in $text", mirrored, lead.mirrored)
                val room = if (mirrored) lead.room.right - name.right else name.left - lead.room.left
                assertTrue("$label in $text: $room", room in 25f..50f)
            }
        }
    }
}
