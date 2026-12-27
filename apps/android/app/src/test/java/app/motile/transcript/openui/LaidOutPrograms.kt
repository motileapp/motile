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
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Lays programs out in a column [COLUMN] wide and answers where their nodes are. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class, qualifiers = "w800dp-h3000dp-mdpi")
abstract class LaidOutPrograms {
    @get:Rule val compose = createComposeRule()

    private var shown by mutableStateOf<Pair<UiNode, UiFrames>?>(null)

    protected fun rich(text: String) = """{"text":"$text","runs":[],"links":[]}"""

    protected fun text(id: String, text: String = "Some words") =
        """{"id":"$id","component":"Text","text":${rich(text)},"inlines":[],"style":"body","color":"foreground",
            "weight":"regular","italic":false,"strike":false,"digits":false,"max_lines":null}"""

    protected fun row(child: String, basis: String = "content") =
        """{"id":"row","component":"Row","children":[$child],"gap":0,"align":"stretch","justify":"start","wrap":false,
            "sizing":[{"basis":"$basis","length":null,"grow":0,"shrink":true}]}"""

    /** Each node's place and size, `[x, y, width, height]`, laid out in a column [COLUMN] wide. */
    protected fun frames(program: String): Map<String, List<Float>> {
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

    protected companion object {
        const val COLUMN = 600f
    }
}
