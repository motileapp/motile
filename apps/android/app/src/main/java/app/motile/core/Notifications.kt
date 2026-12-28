package app.motile.core

import app.motile.platform.Symbol
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// The core's notification settings and what the servers push, as crates/core/src/alerts.rs and
// crates/protocol/src/alerts.rs write them.

/** How alerts reach the user on this device. A phone has them on, with or without sound, or off. */
enum class NotificationMode(val raw: String) {
    Off("off"), Notifications("notifications"), Sound("sound"), NotificationsAndSound("notifications_and_sound");

    companion object {
        fun of(raw: String?): NotificationMode = entries.firstOrNull { it.raw == raw } ?: NotificationsAndSound
    }
}

/** Which alerts the user wants: those of threads, then those of bots and group chats. */
data class AlertChoices(
    val finished: Boolean = true,
    val failed: Boolean = true,
    val approval: Boolean = true,
    val question: Boolean = true,
    val plan: Boolean = true,
    val dialog: Boolean = true,
    val limit: Boolean = true,
    val highlight: Boolean = true,
    val botReplied: Boolean = true,
    val botRoutine: Boolean = true,
    val groupReplied: Boolean = true,
    val botFailed: Boolean = true,
    val botWaits: Boolean = true,
    val botLimit: Boolean = true,
    val botHighlight: Boolean = true,
) {
    val json: JSON
        get() = json(
            "finished" to finished, "failed" to failed, "approval" to approval, "question" to question, "plan" to plan,
            "dialog" to dialog, "limit" to limit, "highlight" to highlight, "bot_replied" to botReplied, "bot_routine" to botRoutine,
            "group_replied" to groupReplied, "bot_failed" to botFailed, "bot_waits" to botWaits, "bot_limit" to botLimit,
            "bot_highlight" to botHighlight,
        )

    companion object {
        fun of(json: JSON?): AlertChoices {
            fun on(key: String) = json?.optionalBool(key) ?: true
            return AlertChoices(
                on("finished"), on("failed"), on("approval"), on("question"), on("plan"), on("dialog"), on("limit"), on("highlight"),
                on("bot_replied"), on("bot_routine"), on("group_replied"), on("bot_failed"), on("bot_waits"), on("bot_limit"),
                on("bot_highlight"),
            )
        }

        val threads: List<AlertChoice> = listOf(
            AlertChoice(AlertKind.Finished.label, { it.finished }) { choices, on -> choices.copy(finished = on) },
            AlertChoice(AlertKind.Failed.label, { it.failed }) { choices, on -> choices.copy(failed = on) },
            AlertChoice(AlertKind.Approval.label, { it.approval }) { choices, on -> choices.copy(approval = on) },
            AlertChoice(AlertKind.Question.label, { it.question }) { choices, on -> choices.copy(question = on) },
            AlertChoice(AlertKind.Plan.label, { it.plan }) { choices, on -> choices.copy(plan = on) },
            AlertChoice(AlertKind.Dialog.label, { it.dialog }) { choices, on -> choices.copy(dialog = on) },
            AlertChoice(AlertKind.Limit.label, { it.limit }) { choices, on -> choices.copy(limit = on) },
            AlertChoice(AlertKind.Highlight.label, { it.highlight }) { choices, on -> choices.copy(highlight = on) },
        )

        val bots: List<AlertChoice> = listOf(
            AlertChoice(AlertKind.Replied.label, { it.botReplied }) { choices, on -> choices.copy(botReplied = on) },
            AlertChoice(AlertKind.Routine.label, { it.botRoutine }) { choices, on -> choices.copy(botRoutine = on) },
            AlertChoice("Group chat replies", { it.groupReplied }) { choices, on -> choices.copy(groupReplied = on) },
            AlertChoice(AlertKind.Failed.label, { it.botFailed }) { choices, on -> choices.copy(botFailed = on) },
            AlertChoice(AlertKind.Other.label, { it.botWaits }) { choices, on -> choices.copy(botWaits = on) },
            AlertChoice(AlertKind.Limit.label, { it.botLimit }) { choices, on -> choices.copy(botLimit = on) },
            AlertChoice(AlertKind.Highlight.label, { it.botHighlight }) { choices, on -> choices.copy(botHighlight = on) },
        )
    }
}

/** One of the choices: its switch's title, read and changed. */
class AlertChoice(val title: String, val isOn: (AlertChoices) -> Boolean, val with: (AlertChoices, Boolean) -> AlertChoices)

/** This device's notification settings, which the core keeps. */
data class NotificationSettings(
    val mode: NotificationMode = NotificationMode.NotificationsAndSound,
    /** While the client is in front on another thread, an alert shows inside it. Desktop clients only. */
    val toasts: Boolean = false,
    val choices: AlertChoices = AlertChoices(),
    /** The ongoing notification of what the agents do while they work. */
    val live: Boolean = false,
) {
    val notifies: Boolean get() = mode != NotificationMode.Off

    val json: JSON get() = json("mode" to mode.raw, "toasts" to toasts, "choices" to choices.json, "live" to live)

    companion object {
        fun of(json: JSON): NotificationSettings = NotificationSettings(
            mode = NotificationMode.of(json.optionalString("mode")),
            toasts = json.optionalBool("toasts") ?: false,
            choices = AlertChoices.of(json.obj("choices")),
            live = json.optionalBool("live") ?: false,
        )
    }
}

/** What the settings say of notifications on Android. */
object NotificationsText {
    const val title = "Notifications"
    const val mode = "Alerts from your agents, bots and group chats."
    const val refused = "Allow notifications for Motile in Settings."
    const val toastsTitle = "In-app notifications"
    const val toasts = "When you're looking at another thread."
    const val threads = "Threads"
    const val bots = "Bots"
    const val live = "Ongoing activity"
    const val openSettings = "Open Settings"
    const val liveCaption = "Show what your agents are doing in the notification shade while they work."
    const val widget = "Add the Agents widget to your home screen to see them at a glance."
}

enum class AlertKind(val raw: String) {
    Finished("finished"), Failed("failed"), Approval("approval"), Question("question"), Plan("plan"), Limit("limit"), Dialog("dialog"), Replied("replied"), Routine("routine"), Highlight("highlight"), Other("other");

    /** It waits for the user, rather than telling what happened. */
    val waitsForUser: Boolean get() = this == Approval || this == Question || this == Plan || this == Dialog

    /** What the thread did, as its sidebar row says it. */
    val label: String
        get() = when (this) {
            Finished -> "Finished"
            Failed -> "Failed"
            Approval -> "Needs approval"
            Question -> "Has a question"
            Plan -> "Has a plan"
            Limit -> "Usage limit reached"
            Dialog -> "Waits on a dialog"
            Replied -> "Replied"
            Routine -> "Ran a routine"
            Highlight -> "Highlighted for you"
            Other -> "Needs you"
        }

    /** The symbol its sidebar row shows for it. */
    val symbol: Symbol
        get() = when (this) {
            Finished -> Symbol.Flag
            Failed -> Symbol.CircleAlert
            Approval -> Symbol.Shield
            Question -> Symbol.MessageCircleQuestionMark
            Plan -> Symbol.ClipboardList
            Limit -> Symbol.Clock
            Dialog -> Symbol.AppWindow
            Replied -> Symbol.MessageSquare
            Routine -> Symbol.Repeat
            Highlight -> Symbol.Highlighter
            Other -> Symbol.Bell
        }

    /** What a notification says of an alert that couldn't be opened, as `AlertKind::placeholder` does. */
    val placeholder: String
        get() = when (this) {
            Finished -> "An agent finished"
            Failed -> "An agent failed"
            Limit -> "An agent reached its usage limit"
            Dialog -> "An agent waits on a dialog"
            Replied -> "A bot replied"
            Routine -> "A bot ran a routine"
            Highlight -> "An agent highlighted something for you"
            else -> "An agent needs you"
        }

    companion object {
        fun of(raw: String?): AlertKind = entries.firstOrNull { it.raw == raw } ?: Other
    }
}

/** A server's alert: an agent finished, failed, needs the user or reached its usage limit. */
data class PushedAlert(
    val id: String,
    val serverID: String,
    val threadID: String,
    val kind: AlertKind,
    val threadTitle: String,
    val project: String,
    val body: String,
    /** When it happened, in seconds since 1970. */
    val at: Double = 0.0,
    /** The bot whose chat it is, and its face, which the notification shows as its sender. */
    val botID: String? = null,
    val face: PushedFace? = null,
) {
    companion object {
        fun of(json: JSON) = PushedAlert(
            id = json.string("id"),
            serverID = json.string("server_id"),
            threadID = json.string("thread_id"),
            kind = AlertKind.of(json.optionalString("kind")),
            threadTitle = json.string("thread_title"),
            project = json.string("project"),
            body = json.string("body"),
            at = json.double("at"),
            botID = json.optionalString("bot_id"),
            face = json.obj("face")?.let { PushedFace(it.string("shape"), it.string("color")) },
        )
    }
}

/** A bot's face as an alert names it: its shape and colour, "cloud" and "blue". */
data class PushedFace(val shape: String, val color: String)

enum class WorkState(val raw: String) {
    Working("working"), Waiting("waiting"), Finished("finished"), Failed("failed"), Other("other");

    /** It works or waits for the user, rather than having ended. */
    val isActive: Boolean get() = this == Working || this == Waiting

    /** Waiting first, then working, then what ended. */
    val rank: Int
        get() = when (this) {
            Waiting -> 0
            Working -> 1
            else -> 2
        }

    companion object {
        fun of(raw: String?): WorkState = entries.firstOrNull { it.raw == raw } ?: Other
    }
}

data class WorkItem(val threadID: String, val title: String, val project: String, val state: WorkState, val since: Double) {
    val json: JSON get() = json("thread_id" to threadID, "title" to title, "project" to project, "state" to state.raw, "since" to since)

    companion object {
        fun of(json: JSON) = WorkItem(
            json.string("thread_id"), json.string("title"), json.string("project"), WorkState.of(json.optionalString("state")), json.double("since"),
        )
    }
}

/** What a server's agents are doing: its first items, and how many work and wait in all. */
data class ServerWork(
    val serverID: String,
    val serverName: String,
    val items: List<WorkItem>,
    val working: Int,
    val waiting: Int,
    val at: Double,
) {
    val json: JSON
        get() = json(
            "server_id" to serverID, "server_name" to serverName, "items" to items.map { it.json },
            "working" to working, "waiting" to waiting, "at" to at,
        )

    companion object {
        fun of(json: JSON) = ServerWork(
            json.string("server_id"), json.string("server_name"), json.objects("items").map(WorkItem::of),
            json.int("working"), json.int("waiting"), json.double("at"),
        )

        fun list(json: JsonArray): List<ServerWork> = json.mapNotNull { (it as? JsonObject)?.let(::of) }

        fun listJSON(servers: List<ServerWork>): String = JsonArray(servers.map { it.json }).toString()

        /** How long a server's work is kept without word from it, as long as the auth server keeps its parts. */
        const val KEPT_FOR = 2 * 60 * 60.0

        /** Each server's latest work, of what was kept and what was just heard, by when its server said it. */
        fun merge(kept: List<ServerWork>, heard: List<ServerWork>, now: Double): List<ServerWork> =
            (kept + heard).filter { now - it.at < KEPT_FOR }.groupBy { it.serverID }.values.map { works -> works.maxBy { it.at } }.sortedBy { it.serverName }
    }
}

/** What a push carries, opened. */
sealed interface Pushed {
    data class Alert(val alert: PushedAlert) : Pushed
    data class Work(val work: ServerWork) : Pushed

    companion object {
        fun of(text: String): Pushed? {
            val json = parseJSON(text) ?: return null
            return when (json.optionalString("type")) {
                "alert" -> Alert(PushedAlert.of(json))
                "work" -> Work(ServerWork.of(json))
                else -> null
            }
        }
    }
}

/** What the agents of every server do together: what waits for the user first, then what works, then what ended. */
data class AgentsWork(val items: List<Item>, val working: Int, val waiting: Int) {
    data class Item(val serverID: String, val threadID: String, val title: String, val project: String, val state: WorkState, val since: Double, val heard: Double) {
        /** It works or waits, but its server said so too long ago to be sure it still does. */
        fun isStale(now: Double): Boolean = state.isActive && now - heard > STALE_AFTER
    }

    val active: Int get() = working + waiting

    /** "2 working", "1 needs you"; "No agents working" when none works or waits. */
    val summaryParts: List<String>
        get() {
            if (active == 0) return listOf("No agents working")
            return buildList {
                if (working > 0) add("$working working")
                if (waiting > 0) add(if (waiting == 1) "1 needs you" else "$waiting need you")
            }
        }

    /** "2 working · 1 needs you". */
    val summary: String get() = summaryParts.joinToString(" · ")

    /** What is still worth showing at `now`: what ended over 15 minutes before is gone. */
    fun shown(now: Double): List<Item> = items.filter { it.state.isActive || now - it.since < ENDED_STAYS }

    companion object {
        /** How long what an agent works or waits on is trusted without word from its server. */
        const val STALE_AFTER = 10 * 60.0

        /** How long a thread that ended stays, as `ENDED_WORK_STAYS_SECS`. */
        const val ENDED_STAYS = 15 * 60.0

        fun of(servers: List<ServerWork>): AgentsWork {
            val seen = mutableSetOf<String>()
            val items = servers
                .flatMap { server -> server.items.map { Item(server.serverID, it.threadID, it.title, it.project, it.state, it.since, server.at) } }
                .sortedWith(compareBy<Item> { it.state.rank }.thenByDescending { it.since })
                .filter { seen.add(it.threadID) }
            return AgentsWork(items, servers.sumOf { it.working }, servers.sumOf { it.waiting })
        }
    }
}

/** The link that opens a thread, as the notifications and the widget give it, or as a message names it. */
data class ThreadLink(val serverID: String, val threadID: String) {
    val url: String get() = "motile://thread?server=${encode(serverID)}&thread=${encode(threadID)}"

    /** Opens the thread with the keyboard in its composer, as a widget's box to write in does. */
    val composeURL: String get() = "$url&$COMPOSE=1"

    /** The link that names the thread in a message, which the clients show as its chip: `[title](motile://thread/<server>/<thread>)`. */
    fun markdown(title: String): String {
        val flat = title.map { if (it == '[' || it == ']' || it == '\\' || it.isISOControl()) ' ' else it }.joinToString("")
        val label = flat.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ").ifEmpty { "Thread" }
        return "[$label]($SCHEME$serverID/$threadID)"
    }

    companion object {
        /** How a message's link to a thread starts. One without its server names a thread of the message's own. */
        const val SCHEME = "motile://thread/"
        const val COMPOSE = "compose"

        /** The thread a link names: a notification's or the widget's, `motile://thread?server=…&thread=…`, or a message's, `motile://thread/<server>/<thread>`, whose server may be left out. */
        fun of(url: String): ThreadLink? {
            if (url.startsWith(SCHEME)) {
                val parts = url.removePrefix(SCHEME).split('/')
                if (parts.any { it.isEmpty() }) return null
                return when (parts.size) {
                    1 -> ThreadLink("", parts[0])
                    2 -> ThreadLink(parts[0], parts[1])
                    else -> null
                }
            }
            val uri = runCatching { java.net.URI(url) }.getOrNull() ?: return null
            if (uri.scheme != "motile" || uri.host != "thread") return null
            val query = uri.rawQuery?.split("&")?.mapNotNull { pair ->
                pair.split("=", limit = 2).takeIf { it.size == 2 }?.let { it[0] to java.net.URLDecoder.decode(it[1], "UTF-8") }
            }?.toMap() ?: return null
            val server = query["server"] ?: return null
            val thread = query["thread"] ?: return null
            return ThreadLink(server, thread)
        }

        private fun encode(text: String): String = java.net.URLEncoder.encode(text, "UTF-8")
    }
}

/** A JSON array kept as text, read back. */
internal fun parseJSONArray(text: String?): JsonArray? =
    text?.let { runCatching { kotlinx.serialization.json.Json.parseToJsonElement(it) as? JsonArray }.getOrNull() }

/** The sealed parts a `work` push carries, a JSON array of strings in a string. */
fun sealedParts(text: String?): List<String> = parseJSONArray(text)?.mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content } ?: emptyList()
