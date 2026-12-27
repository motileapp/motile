package app.motile.transcript

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.FoundMarks
import app.motile.core.Preferences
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

/** Inline code keeps the same room at both its sides, and the text beside it its own, before Android 15 and since. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34, 36], application = Application::class, qualifiers = "w800dp-h1000dp-xhdpi")
class CodeRoomTest {
    @get:Rule val compose = createComposeRule()

    private var row by mutableStateOf<RowModel?>(null)
    private val model = TranscriptModel()
    private val room = 8f

    @Before
    fun start() {
        val app = RuntimeEnvironment.getApplication()
        Platform.start(app)
        Preferences.start(app)
        val store = AppStore(app)
        val actions = TranscriptActions(store, model, ofAgent = false)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store, LocalTranscript provides actions) {
                Box(Modifier.width(600.dp)) { row?.let { TranscriptRow(it) } }
            }
        }
    }

    /** A row of the text, whose words between backticks are code. */
    private fun json(text: String, para: String = """"kind": "body""""): String {
        val runs = mutableListOf<List<Int>>()
        var at = 0
        text.split('`').forEachIndexed { index, part ->
            if (index % 2 == 1) runs += listOf(at, part.length, 4)
            at += part.length
        }
        return """{"id": "a", "item": "a", "kind": "prose", "text": "${text.replace("`", "")}\n", "paras": [{"start": 0, "len": ${at + 1}, $para}], "runs": $runs}"""
    }

    private fun source(text: String, para: String = """"kind": "body"""") = ProseSource(Json.parseToJsonElement(json(text, para)).jsonObject)

    private fun laidOut(text: String): TextLayoutResult {
        row = RowModel.parse(Json.parseToJsonElement(json(text)).jsonObject)
        compose.waitForIdle()
        val node = compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).fetchSemanticsNode()
        return mutableListOf<TextLayoutResult>().also { node.config[SemanticsActions.GetTextLayoutResult].action!!(it) }.first()
    }

    private fun TextLayoutResult.of(part: String): Stretch = layoutInput.text.lastIndexOf(part).let { stretches(it, it + part.length).single() }

    @Test
    fun theBoxOfCodeIsAsWideWhereverItStandsOnItsLine() {
        val alone = laidOut("`code`").of("code").let { it.right - it.left }
        for (text in listOf("`code` now", "see `code` now", "see `code`", "(`code`)", "see שלום `code` now", "see `code` שלום", "שלום `code` עולם", "`code` שלום")) {
            assertEquals(text, alone, laidOut(text).of("code").let { it.right - it.left }, 0.6f)
        }
    }

    @Test
    fun aLetterThatTouchesCodeStandsClearOfItsBoxAndAsFarFromTheNextAsEver() {
        for (after in listOf(", so", ") so", "s so", "看so")) {
            val laid = laidOut("see `code`$after")
            val first = laid.of(after.take(2))
            assertEquals(after, room, first.left - laid.of("code").right, 0.6f)
            assertEquals(after, laidOut("see code$after").let { it.of("so").left - it.of(after.take(2)).left }, laid.of("so").left - first.left, 0.6f)
        }
        val laid = laidOut("so (`code`")
        assertEquals(laidOut("so (code").of("(").left, laid.of("(").left, 0.6f)
        assertEquals(room, laid.of("code").left - laid.getHorizontalPosition(laid.layoutInput.text.indexOf('(') + 1, true), 0.6f)
    }

    @Test
    fun theBoxesOfCodeWithASpaceBetweenAreASpaceApart() {
        val between = laidOut("see code more").let { it.of("more").left - it.of("code").right }
        assertEquals(between + room, laidOut("`code` now").let { it.of("now").left - it.of("code").right }, 0.6f)
        assertEquals(between + room * 2, laidOut("`code` `more`").let { it.of("more").left - it.of("code").right }, 0.6f)
    }

    @Test
    fun aLetterThatTouchesCodeStaysOnItsSideInALineThatReadsFromRightToLeft() {
        val laid = laidOut("שלום `code`, עולם")
        assertEquals(room, laid.of("code").left - laid.of(",").right, 0.6f)
        val joined = laidOut("שלום so`code` עולם")
        assertEquals(room, joined.of("code").left - joined.of("so").right, 0.6f)
    }

    @Test
    fun aMatchInCodeIsLitOverTheBoxOfTheCode() {
        val palette = Theme.palette
        model.setFound(mapOf("a" to FoundMarks(listOf(4 until 6, 10 until 12), current = 1)))
        val laid = laidOut("see `code`, `more`")
        val shown = compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.GetTextLayoutResult), useUnmergedTree = true).captureToImage().toPixelMap()
        /** The colour right under the letter, inside the code's box. */
        fun behind(letter: Char) = shown[laid.getBoundingBox(laid.layoutInput.text.indexOf(letter)).center.x.toInt(), laid.getLineBaseline(0).toInt() + 3]
        assertEquals(palette.findMatch, behind('o'))
        assertEquals(palette.inlineCode, behind('d'))
        assertEquals(palette.findCurrent, behind('m'))
        assertEquals(palette.inlineCode, behind('r'))
    }

    @Test
    fun theRoomIsNeitherCopiedNorFound() {
        val written = "see (`code`), `more`s"
        val shown = source(written)
        val block = Typesetter.prose(shown, app.motile.theme.Theme.palette).single() as TextBlock
        assertEquals("see (code), mores", TextMarks.copied(listOf(block.text), "\n"))
        val plain = "see (code), mores"
        for (word in listOf("code", "(code)", "mores", "e")) {
            val at = plain.indexOf(word)
            val found = shown.shown(FoundMarks(listOf(at until at + word.length), 0))!!.ranges.single()
            assertEquals(word, TextMarks.copied(listOf(block.text.subSequence(found.first, found.last + 1)), "\n"))
            assertEquals(at, shown.written(found.first))
        }
        val table = Typesetter.prose(source(written, """"kind": "cell""""), app.motile.theme.Theme.palette).single() as TableBlock
        assertEquals("see (code), mores", table.words)
    }
}
