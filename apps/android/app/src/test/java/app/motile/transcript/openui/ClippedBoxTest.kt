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

/** A box that clips what is taller than it shows its start, whatever holds it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class ClippedBoxTest {
    @get:Rule val compose = createComposeRule()

    private val texts = (1..10).joinToString(",") {
        """{"id":"text $it","component":"Text","text":{"text":"Line $it","runs":[],"links":[]},"inlines":[],"style":"body","color":"foreground",
            "weight":"regular","italic":false,"strike":false,"digits":false,"max_lines":null}"""
    }

    private fun box(child: String, height: Int, direction: String = "col") =
        """{"id":"box","component":"Box","children":[$child],"direction":"$direction","gap":0,"spacing":[],"sizing":[],"padding":0,"inner_surface":false,
            "radius":{"kind":"lg","points":12},"border":false,"height":{"unit":"points","value":$height},"align":"start","justify":"start","wrap":false}"""

    @Test
    fun whatIsTallerThanItsBoxStartsAtItsTop() {
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        val store = AppStore(RuntimeEnvironment.getApplication())
        val column = """{"id":"held","component":"Col","children":[$texts],"align":"stretch","spacing":[]}"""
        val grid = """{"id":"held","component":"Grid","children":[$texts],"columns":2,"min_child_width":null,"gap":16}"""
        var shown by mutableStateOf<Pair<UiNode, UiFrames>?>(null)
        compose.setContent {
            CompositionLocalProvider(LocalStore provides store) { shown?.let { (tree, frames) -> UiFrameDump(tree, 300f, frames) } }
        }
        for (program in listOf(box(column, 60), box(column, 60, direction = "row"), box(grid, 60), box(box(texts, 200), 60))) {
            val frames = UiFrames()
            shown = UiNode.from(Json.parseToJsonElement(program).jsonObject)!! to frames
            compose.waitForIdle()
            val first = Json.parseToJsonElement(frames.json()).jsonObject.getValue("text 1").jsonArray
            assertEquals(program, 0f, first[1].jsonPrimitive.float, 0.5f)
        }
    }
}
