package app.motile.ui

import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import org.junit.Assert.assertEquals
import org.junit.Test

/** The navigator against the cases every client's is held to, in fixtures/navigator.json. */
class NavigatorTest {
    private val root: File = generateSequence(File("").absoluteFile) { it.parentFile }
        .first { File(it, "fixtures/navigator.json").isFile }

    private fun key(name: String): NavKey = when (name) {
        "up" -> NavKey.Up
        "down" -> NavKey.Down
        "home" -> NavKey.Home
        "end" -> NavKey.End
        "enter" -> NavKey.Enter
        "space" -> NavKey.Space
        "escape" -> NavKey.Escape
        "tab" -> NavKey.Tab
        "left" -> NavKey.Left
        "right" -> NavKey.Right
        else -> NavKey.Char(name)
    }

    private fun outcome(outcome: NavOutcome): String = when (outcome) {
        NavOutcome.Moved -> "moved"
        is NavOutcome.Activate -> "activate ${outcome.index}"
        NavOutcome.Close -> "close"
        NavOutcome.Into -> "into"
        NavOutcome.Out -> "out"
        NavOutcome.Ignored -> "ignored"
    }

    private fun mode(case: JsonObject): NavMode {
        val search = case["search"]?.jsonObject ?: return NavMode.Menu
        fun flag(name: String) = search[name]?.jsonPrimitive?.booleanOrNull ?: true
        return NavMode.Search(atStart = flag("at_start"), atEnd = flag("at_end"), empty = flag("empty"))
    }

    @Test
    fun followsTheSharedCases() {
        val cases = Json.parseToJsonElement(File(root, "fixtures/navigator.json").readText()).jsonArray
        for (element in cases) {
            val case = element.jsonObject
            val name = case.getValue("name").jsonPrimitive.content
            val items = case.getValue("items").jsonArray.map { item ->
                val label = (item as? JsonPrimitive)?.contentOrNull
                if (label != null) return@map NavItem(label)
                val fields = item.jsonObject
                NavItem(fields.getValue("label").jsonPrimitive.content, enabled = fields["disabled"]?.jsonPrimitive?.booleanOrNull != true)
            }
            val mode = mode(case)
            val navigator = Navigator()
            val open = case["open"]?.jsonObject
            navigator.open(items, open?.get("chosen")?.jsonPrimitive?.intOrNull, open?.get("keys")?.jsonPrimitive?.booleanOrNull ?: false)
            var now = 0L
            case.getValue("steps").jsonArray.forEachIndexed { at, element ->
                val step = element.jsonObject
                step["wait"]?.jsonPrimitive?.longOrNull?.let { now += it * 1_000_000 }
                step["hover"]?.jsonPrimitive?.intOrNull?.let { navigator.hover(it, items) }
                step["leave"]?.jsonPrimitive?.intOrNull?.let { navigator.leave(it) }
                step["key"]?.jsonPrimitive?.content?.let { pressed ->
                    val got = navigator.key(key(pressed), items, mode, now)
                    step["outcome"]?.jsonPrimitive?.content?.let { assertEquals("$name: step $at", it, outcome(got)) }
                }
                if (step.containsKey("highlighted")) {
                    assertEquals("$name: step $at", step["highlighted"]?.jsonPrimitive?.intOrNull, navigator.highlighted)
                }
            }
        }
    }
}
