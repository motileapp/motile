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
import app.motile.theme.Theme
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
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

    private fun laidOut(text: String, label: String = "Review"): TextLayoutResult {
        val chip = SkillSpan(text.indexOf('$'), 2, "x", label)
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
    fun aChipIsNeverBrokenAcrossLines() {
        val text = "Make the header look like \$x"
        val start = text.indexOf('$')
        for (label in listOf("Quarterly-…n-team.pdf", "Image 2026…48.203.png", "ship-it-now-or-later")) {
            val shown = SkillChip.shown(SkillSpan(start, 2, "x", label), text)
            for (across in listOf(320.dp, 360.dp, 400.dp, 440.dp)) {
                width = across
                assertEquals("$label in $across", 1, SkillChip.pieces(laidOut(text, label), start, start + shown.length).size)
            }
        }
    }

    @Test
    fun copyingTheWordThatTouchesAChipLeavesTheChipOut() {
        val laid = laidOut("see\$x now")
        val word = laid.layoutInput.text.subSequence(laid.getWordBoundary(1))
        assertEquals("see", TextMarks.copied(listOf(word), "\n"))
        assertEquals("see\$x now", TextMarks.copied(listOf(laid.layoutInput.text), "\n"))
    }

    @Test
    fun aTableIsCopiedWithItsChipsAsTheyAreWritten() {
        val link = "[Names](motile://thread/s/t)"
        val row = """{"id": "a", "item": "a", "kind": "prose", "text": "Thread\nFile\nsee Names now\nmain.rs\n", "runs": [],
            "paras": [{"start": 0, "len": 7, "kind": "cell", "row": 0, "column": 0, "header": true}, {"start": 7, "len": 5, "kind": "cell", "row": 0, "column": 1, "header": true},
                {"start": 12, "len": 14, "kind": "cell", "row": 1, "column": 0}, {"start": 26, "len": 8, "kind": "cell", "row": 1, "column": 1}],
            "chips": [{"start": 16, "len": 5, "name": "t", "label": "Names", "thread": {"url": "motile://thread/s/t", "written": "$link"}},
                {"start": 26, "len": 7, "name": "src/main.rs", "label": "main.rs", "file": {"path": "src/main.rs", "written": "src/main.rs"}}]}"""
        val prose = (RowModel.parse(Json.parseToJsonElement(row).jsonObject)!!.kind as RowModel.Kind.Prose).content
        val table = prose.blocks.get(Theme.palette).single() as TableBlock
        assertEquals("Thread\tFile\nsee $link now\tsrc/main.rs", table.words)
        assertEquals(prose.plain.trimEnd(), table.words)
        assertEquals("see $link now", TextMarks.copied(listOf(table.cells[1][0]), "\n"))
    }
}
