package app.motile.core

import android.app.Application
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** In the sandbox the other tests load the core in, as PushOpeningTest is. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class ModelSearchTest {
    @Test
    fun aSectionOfMoreThanFifteenModelsOpensAPageThatFindsThem() {
        fun section(count: Int): AppStore.ModelChoice {
            val models = List(count) { mapOf("id" to "m$it", "name" to "m$it", "agent" to "opencode", "provider" to "OpenRouter") }
            val account = mapOf("id" to "home", "agent" to "opencode", "name" to "home")
            val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("agent_accounts" to listOf(account), "models" to models)))
            return AppStore.modelChoices(server, server.models).single()
        }
        assertFalse(section(15).opensPage)
        assertTrue(section(16).opensPage)
        assertEquals(listOf("m12"), section(16).matching("m12").map { it.id })
        assertEquals(16, section(16).matching("").size)
        assertEquals(0, section(16).matching("sonnet").size)
    }
}
