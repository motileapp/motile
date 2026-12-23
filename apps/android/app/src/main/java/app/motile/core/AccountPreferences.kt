package app.motile.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull

/**
 * The preferences alike on every device of the account, by name. The core keeps them and tells
 * of them whenever they change; a name not set, or set to a value of another type, has its default.
 */
class AccountPreferences(private val core: CoreBridge, private val failed: (CoreError) -> Unit) {
    /** Until the core tells of them, as it last did, or else this device's values from before. */
    var values by mutableStateOf(cached() ?: fromBefore(Preferences.stored()))
        private set

    /**
     * How many of this device's changes of each name the core hasn't answered yet. Until it has,
     * what it sends was made before them, and this device's value stands.
     */
    private val unanswered = mutableMapOf<String, Int>()

    fun received(values: Map<String, JsonElement>) {
        val set = values.filterValues { it !is JsonNull }.toMutableMap()
        for (name in unanswered.keys) {
            val own = this.values[name]
            if (own == null) set.remove(name) else set[name] = own
        }
        if (set != this.values) keep(set)
    }

    private fun answered(name: String) {
        val left = (unanswered[name] ?: 0) - 1
        if (left > 0) unanswered[name] = left else unanswered.remove(name)
    }

    /** Kept for the next launch, whose first draft is made before the core tells of them. */
    private fun keep(values: Map<String, JsonElement>) {
        this.values = values
        Preferences.set(CACHE_KEY, JsonObject(values).toString())
    }

    fun bool(name: String, default: Boolean): Boolean = (values[name] as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull ?: default

    fun int(name: String): Int? = (values[name] as? JsonPrimitive)?.takeIf { !it.isString }?.intOrNull

    fun string(name: String): String? = (values[name] as? JsonPrimitive)?.takeIf { it.isString }?.content

    fun obj(name: String): JSON? = values[name] as? JsonObject

    fun strings(name: String): List<String>? =
        (values[name] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.takeIf { item -> item.isString }?.content }

    /** An object of strings, without the entries that aren't. */
    fun stringMap(name: String): Map<String, String> {
        val found = obj(name) ?: return emptyMap()
        return found.keys.mapNotNull { key -> found.optionalString(key)?.let { key to it } }.toMap()
    }

    /** Shown at once, then set on every device. Null unsets it. */
    fun set(name: String, value: Any?) {
        val element = jsonOf(value)
        if (values[name] == element || (element is JsonNull && name !in values)) return
        keep(if (element is JsonNull) values - name else values + (name to element))
        unanswered[name] = (unanswered[name] ?: 0) + 1
        core.send("set_preferences", mapOf("preferences" to mapOf(name to element))) { result ->
            answered(name)
            result.coreError?.let(failed)
        }
    }

    /** Has the core take this device's values from before, which count only while no device has set them since. */
    fun seed() {
        val seeded = fromBefore(Preferences.stored())
        if (seeded.isEmpty()) return
        core.send("seed_preferences", mapOf("preferences" to seeded)) { result -> result.coreError?.let(failed) }
    }

    companion object {
        private const val CACHE_KEY = "accountPreferences"

        private fun cached(): Map<String, JsonElement>? =
            Preferences.string(CACHE_KEY)?.let { runCatching { Json.parseToJsonElement(it) as? JsonObject }.getOrNull() }

        const val STEERS = "send.steers"
        const val WORKING_SHELF = "sidebar.workingShelf"
        const val TURN_CHANGES = "transcript.turnChanges"
        const val AUTO_ARCHIVE_DAYS = "threads.autoArchiveDays"
        const val SNOOZE_TIMES = "threads.snoozeTimes"
        const val LAUNCHER = "panel.launcher"
        const val BOT_TABS = "panel.botTabs"
        const val MERGE_METHODS = "pullRequest.methods"
        const val NEW_ACCESS = "new.access"
        const val NEW_WORKTREE = "new.worktree"
        const val NEW_PROJECT = "new.project"

        fun newModel(serverID: String) = "new.model-$serverID"
        fun newEffort(serverID: String) = "new.effort-$serverID"
        fun newAgentAccount(serverID: String) = "new.agentAccount-$serverID"
        fun newServer(projectKey: String) = "new.server-$projectKey"
        fun newServerGroup(projectKey: String) = "new.serverGroup-$projectKey"
        /** The server the last bot was made on, its access, and the model, account and effort it runs there. */
        const val NEW_BOT_SERVER = "newBot.server"
        const val NEW_BOT_ACCESS = "newBot.access"
        fun newBotModel(serverID: String) = "newBot.model-$serverID"
        fun newBotEffort(serverID: String) = "newBot.effort-$serverID"
        fun newBotAgentAccount(serverID: String) = "newBot.agentAccount-$serverID"
        const val SERVER_GROUPS = "servers.groups"

        private val bools = setOf(
            STEERS, "providerLimits.manageNewThreads", WORKING_SHELF, TURN_CHANGES, "integration.linear", "integration.ricrac", NEW_WORKTREE,
        )
        private val strings = setOf(NEW_ACCESS, NEW_PROJECT)
        private val stringPrefixes = listOf("new.model-", "new.effort-", "new.agentAccount-", "new.server-")
        /** Kept here as their JSON's text. */
        private val texts = setOf(
            LAUNCHER, MERGE_METHODS, "linear.filter", "linear.choices", "linear.last", "ricrac.filter", "ricrac.choices", "ricrac.last",
        )

        /** What this device kept before the account did, as the account keeps it: never a default. */
        fun fromBefore(stored: Map<String, Any?>): Map<String, JsonElement> = stored.mapNotNull { (name, value) ->
            val element = when {
                name in bools -> (value as? Boolean)?.let(::JsonPrimitive)
                name in strings || stringPrefixes.any(name::startsWith) -> (value as? String)?.let(::JsonPrimitive)
                name in texts -> (value as? String)?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() }
                else -> null
            }
            element?.takeIf { it !is JsonNull }?.let { name to it }
        }.toMap()
    }
}
