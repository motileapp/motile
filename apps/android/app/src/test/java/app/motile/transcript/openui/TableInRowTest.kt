package app.motile.transcript.openui

import android.app.Application
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.CompositionLocalProvider
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Preferences
import app.motile.core.UiNode
import app.motile.platform.Platform
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowChoreographer
import java.time.Duration

/** A row that holds a table comes to rest: it isn't laid out again on every frame. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class TableInRowTest {
    private fun rich(text: String) = """{"text":"$text","runs":[],"links":[]}"""

    private val table = """{"id":"table","component":"Table","columns":[{"title":"Plan","numeric":false}],"rows":[[{"kind":"text","text":${rich("Starter")}}]]}"""

    private val markdown = """{"id":"markdown","component":"Markdown","blocks":[{"kind":"prose","prose":{"text":"Plan\\nStarter","runs":[],"links":[],"paras":[
        {"start":0,"len":5,"kind":"cell","table":0,"row":0,"column":0,"columns":1,"header":true,"align":0},
        {"start":5,"len":7,"kind":"cell","table":0,"row":1,"column":0,"columns":1,"header":false,"align":0}]}}]}"""

    private fun row(child: String) =
        """{"id":"row","component":"Row","children":[$child],"gap":0,"align":"stretch","justify":"start","wrap":false,
            "sizing":[{"basis":"zero","length":null,"grow":1,"shrink":true}]}"""

    @Test
    fun aRowWithATableComesToRest() {
        // Frames take their time, so that a layout asked for on every one shows as a count and doesn't hang the test.
        ShadowChoreographer.setPaused(true)
        ShadowChoreographer.setFrameDelay(FRAME)
        Platform.start(RuntimeEnvironment.getApplication())
        Preferences.start(RuntimeEnvironment.getApplication())
        val store = AppStore(RuntimeEnvironment.getApplication())
        for (program in listOf(row(table), row(markdown))) {
            val tree = UiNode.from(Json.parseToJsonElement(program).jsonObject)!!
            val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
            activity.setContent { CompositionLocalProvider(LocalStore provides store) { UiFrameDump(tree, 300f, UiFrames()) } }
            var drawn = 0
            activity.window.decorView.viewTreeObserver.addOnPreDrawListener { drawn++; true }
            frames(30)
            assertTrue("never drawn: $program", drawn > 0)
            drawn = 0
            frames(30)
            assertEquals("frames drawn at rest: $program", 0, drawn)
            activity.finish()
        }
    }

    private fun frames(count: Int) = repeat(count) { shadowOf(Looper.getMainLooper()).idleFor(FRAME) }

    private companion object {
        val FRAME: Duration = Duration.ofMillis(16)
    }
}
