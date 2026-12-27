package app.motile.transcript.openui

import android.app.Application
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.v2.createComposeRule
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.UiNode
import app.motile.platform.Platform
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.float
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A row asks what it holds how wide it wants to be with no limit to its width: each answers with its widest line. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h3000dp-mdpi")
class UnlimitedWidthTest {
    @get:Rule val compose = createComposeRule()

    private var shown by mutableStateOf<Pair<UiNode, UiFrames>?>(null)

    private fun rich(text: String) = """{"text":"$text","runs":[],"links":[]}"""

    private fun text(id: String, text: String = "Some words") =
        """{"id":"$id","component":"Text","text":${rich(text)},"inlines":[],"style":"body","color":"foreground",
            "weight":"regular","italic":false,"strike":false,"digits":false,"max_lines":null}"""

    private fun row(child: String, basis: String = "content") =
        """{"id":"row","component":"Row","children":[$child],"gap":0,"align":"stretch","justify":"start","wrap":false,
            "sizing":[{"basis":"$basis","length":null,"grow":0,"shrink":true}]}"""

    private fun list(child: String) =
        """{"id":"list","component":"List","items":[{"id":"item","component":"ListItem","title":${rich("One")},"style":"body","medium":true,
            "marker":{"kind":"dot"},"children":[$child]}],"marker":"bullet","timeline":false,"wide":false}"""

    private val table = """{"id":"table","component":"Table","columns":[{"title":"Plan","numeric":false},{"title":"Price","numeric":false}],
        "rows":[[{"kind":"text","text":${rich("Starter")}},{"kind":"text","text":${rich("Free")}}]]}"""

    @Test
    fun aFlashcardIsAsWideAsItsWiderFace() {
        val card = """{"id":"card","component":"Flashcard","front":{"text":null,"style":"title_lg","children":[${text("front")}]},
            "back":{"text":${rich("Back")},"style":"body","children":[]},"hint":"Tap","flipped":false,"canvas":{"kind":"Flashcard","props":{}},
            "radius":{"kind":"lg","points":12}}"""
        val words = frames(row(text("words"))).getValue("words")
        val laid = frames(row(card)).getValue("card")
        assertEquals(words[2] + 2 * 18, laid[2], 1f)
        assertEquals(168f, laid[3], 1f)
    }

    @Test
    fun aTableInAListItemIsAsWideAsItsCells() {
        val alone = frames(row(table)).getValue("table")
        val held = frames(row(list(table))).getValue("table")
        assertEquals(alone[2], held[2], 1f)
        assertEquals(alone[3], held[3], 1f)
    }

    @Test
    fun aGridInAListItemIsAsWideAsItsColumnsOfItsWidestCell() {
        val words = frames(row(text("words"))).getValue("words")
        val grid = """{"id":"grid","component":"Grid","children":[${text("a")},${text("b", "Some")},${text("c")}],"columns":2,"min_child_width":null,"gap":12}"""
        val laid = frames(row(list(grid))).getValue("grid")
        assertEquals(2 * words[2] + 12, laid[2], 1f)
        assertEquals(2 * words[3] + 12, laid[3], 1f)
    }

    @Test
    fun aSliderWithMarksTakesTheRowsWidth() {
        val slider = """{"id":"slider","component":"Slider","value":5,"min":0,"max":10,"step":1,"label":"Tip","readout":"5","head":true,
            "marks":[{"at":0,"label":"None"},{"at":1,"label":"All of it"}]}"""
        assertEquals(COLUMN, frames(row(slider, basis = "row")).getValue("slider")[2], 0f)
    }

    /** Each node's place and size, `[x, y, width, height]`, laid out in a column [COLUMN] wide. */
    private fun frames(program: String): Map<String, List<Float>> {
        val laid = UiFrames()
        if (shown == null) start()
        shown = UiNode.from(Json.parseToJsonElement(program).jsonObject)!! to laid
        compose.waitForIdle()
        return Json.parseToJsonElement(laid.json()).jsonObject.mapValues { (_, frame) -> frame.jsonArray.map { it.jsonPrimitive.float } }
    }

    private fun start() {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        val store = AppStore(RuntimeEnvironment.getApplication())
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store) { shown?.let { (tree, frames) -> UiFrameDump(tree, COLUMN, frames) } }
        }
    }

    private companion object {
        const val COLUMN = 600f
    }
}
