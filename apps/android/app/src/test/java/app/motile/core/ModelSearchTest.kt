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
    private fun accounts(providers: List<String>): List<AppStore.AccountChoices> {
        val models = providers.mapIndexed { index, provider -> mapOf("id" to "m$index", "name" to "m$index", "agent" to "opencode", "provider" to provider) }
        val account = mapOf("id" to "home", "agent" to "opencode", "name" to "home")
        val server = Server(json("id" to "s", "name" to "studio", "state" to "connected", "info" to mapOf("agent_accounts" to listOf(account), "models" to models)))
        return AppStore.AccountChoices.of(AppStore.modelChoices(server, server.models))
    }

    @Test
    fun anAccountOfMoreThanFifteenModelsOpensAPageThatFindsThemByProvider() {
        fun account(routed: Int) = accounts(listOf("OpenCode") + List(routed) { "OpenRouter" }).single()
        fun found(query: String) = account(15).matching(query).map { it.title to it.models.size }
        assertFalse(account(14).opensPage)
        assertTrue(account(15).opensPage)
        assertEquals(listOf("OpenRouter" to 1), found("m12"))
        assertEquals(listOf("OpenCode" to 1, "OpenRouter" to 15), found(""))
        assertEquals(emptyList<Pair<String, Int>>(), found("sonnet"))
    }

    @Test
    fun anAccountNamesItsProvidersUnlessItsOnlyOneIsItsAgent() {
        assertTrue(accounts(listOf("OpenCode", "OpenRouter")).single().namesProviders)
        assertTrue(accounts(listOf("OpenRouter")).single().namesProviders)
        assertFalse(accounts(listOf("OpenCode")).single().namesProviders)
    }
}
