package app.motile.core

import app.motile.core.AccountSignIn.Step.Waiting
import app.motile.core.SignInProvider.Companion.matching
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProviderSignInTest {
    private fun field(key: String, required: Boolean = true, value: String = "", onlyWhen: Pair<String, String>? = null) = mapOf(
        "key" to key, "name" to key, "required" to required, "value" to value,
        "only_when" to onlyWhen?.let { mapOf("key" to it.first, "value" to it.second) },
    )

    private fun provider(id: String, name: String, vararg fields: Map<String, Any?>) =
        SignInProvider(json("id" to id, "name" to name, "methods" to listOf(mapOf("id" to "key", "name" to "API key", "fields" to fields.toList()))))

    private fun form(provider: SignInProvider) = SignInForm(provider, provider.methods.single())

    @Test
    fun aFieldThatDependsOnAnotherIsAskedForAndSentOnlyWhileThatOneHoldsItsValue() {
        val form = form(
            provider(
                "copilot", "GitHub Copilot", field("host", value = "github.com"), field("url", onlyWhen = "host" to "enterprise"),
                field("proxy", onlyWhen = "url" to "a.dev"),
            ),
        )
        assertEquals(listOf("host"), form.shown.map { it.key })
        assertTrue(form.filled)

        form.set(form.method.fields[0], "enterprise")
        assertEquals(listOf("host", "url"), form.shown.map { it.key })
        assertFalse(form.filled)

        form.set(form.method.fields[1], "a.dev")
        assertEquals(listOf("host", "url", "proxy"), form.shown.map { it.key })

        form.set(form.method.fields[0], "github.com")
        assertEquals(mapOf("id" to "copilot", "method" to "key", "values" to mapOf("host" to "github.com")), form.json)
    }

    @Test
    fun onlyRequiredFieldsHoldTheSignInBackAndValuesAreSentTrimmed() {
        val form = form(provider("azure", "Azure", field("key"), field("region", required = false)))
        form.set(form.method.fields[0], "  ")
        assertFalse(form.filled)
        form.set(form.method.fields[0], " sk-1 ")
        assertTrue(form.filled)
        assertEquals(mapOf("key" to "sk-1", "region" to ""), form.json["values"])
    }

    @Test
    fun theSearchFindsProvidersByEveryWordInTheirNameOrId() {
        val providers = listOf(provider("openai", "OpenAI"), provider("github-copilot", "GitHub Copilot"), provider("openrouter", "OpenRouter"))
        assertEquals(listOf("openai", "openrouter"), providers.matching("open").map { it.id })
        assertEquals(listOf("github-copilot"), providers.matching(" pilot git").map { it.id })
        assertEquals(providers, providers.matching(" "))
    }

    @Test
    fun aPageSaysHowItsSignInFinishes() {
        fun link(vararg more: Pair<String, String>) = Waiting.of(json("type" to "sign_in_link", "id" to "1", "url" to "https://a.dev", *more))!!
        assertFalse(link().finishesItself)
        assertEquals(SignInEnd.Code, link().end)
        assertTrue(link("code" to "AB-12").finishesItself)
        assertFalse(link("ends_with" to "address").finishesItself)
        assertEquals(SignInEnd.Address, link("ends_with" to "address").end)
        assertTrue(link("ends_with" to "nothing").finishesItself)
        assertTrue(link("ends_with" to "address").opensItself)
        assertFalse(link("code" to "AB-12").opensItself)
        assertFalse(link("notice" to "Read this").opensItself)
        assertNull(Waiting.of(json("type" to "sign_in_link", "id" to "1")))
    }
}
