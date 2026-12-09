package app.motile.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class AccountPreferencesTest {
    @Test
    fun theValuesFromBeforeAreSeededAsTheAccountKeepsThem() {
        val stored = mapOf(
            "send.steers" to false,
            "new.access" to "supervised",
            "new.model-studio" to "opus",
            "new.server-motile" to "studio",
            "panel.launcher" to """["files","agents"]""",
            "linear.filter" to """{"mine":false}""",
            "pullRequest.methods" to """{"p1":"squash"}""",
        )
        val seeded = AccountPreferences.fromBefore(stored)
        assertEquals(
            mapOf(
                "send.steers" to JsonPrimitive(false),
                "new.access" to JsonPrimitive("supervised"),
                "new.model-studio" to JsonPrimitive("opus"),
                "new.server-motile" to JsonPrimitive("studio"),
                "panel.launcher" to Json.parseToJsonElement("""["files","agents"]"""),
                "linear.filter" to Json.parseToJsonElement("""{"mine":false}"""),
                "pullRequest.methods" to Json.parseToJsonElement("""{"p1":"squash"}"""),
            ),
            seeded,
        )
    }

    @Test
    fun whatStaysOnTheDeviceOrIsBrokenIsNotSeeded() {
        val stored = mapOf(
            "drafts" to "{}",
            "new.base-p1" to "main",
            "sidebar.doneExpanded" to true,
            "sidebar.workingShelf" to "yes",
            "ricrac.choices" to "{not json",
        )
        assertEquals(emptyMap<String, Any>(), AccountPreferences.fromBefore(stored))
    }

    @Test
    fun aFilterTakesTheDefaultOfEachFieldItLacks() {
        assertEquals(LinearFilter(), LinearFilter.of(EmptyJSON))
        assertEquals(
            LinearFilter(mine = true, states = emptyList(), folded = setOf("s1")),
            LinearFilter.of(parseJSON("""{"states":[],"folded":["s1"]}""")!!),
        )
        assertEquals(
            RicracFilter(mine = false),
            RicracFilter.of(parseJSON("""{"mine":false,"states":"started","folded":null}""")!!),
        )
    }
}
