package app.motile.core

/** A server's agents may command another's: `from` to `to`, one way. Two ways are two links. */
data class ServerLink(val from: String, val to: String) {
    val json: Map<String, Any?> get() = mapOf("from" to from, "to" to to)

    companion object {
        fun of(json: JSON) = ServerLink(json.string("from"), json.string("to"))
    }
}

/** What the agents of `from` do on `to` now, and when they last did anything there. */
data class LinkUse(val from: String, val to: String, val agents: Int, val calls: Int, val lastUsedAt: Double?) {
    val json: Map<String, Any?> get() = mapOf("from" to from, "to" to to, "agents" to agents, "calls" to calls, "last_used_at" to lastUsedAt)

    companion object {
        fun of(json: JSON) = LinkUse(json.string("from"), json.string("to"), json.int("agents"), json.int("calls"), json.optionalDouble("last_used_at"))
    }
}

/**
 * Which of the account's servers command which, as the core's `server_links` event says: the links,
 * where the servers sit on the canvas (`map`, passed to it as it came), what is done over each link,
 * the servers new enough to link, and the account's groups of them.
 */
data class ServerLinks(
    val links: List<ServerLink> = emptyList(),
    val groups: List<ServerGroup> = emptyList(),
    val map: JSON = EmptyMap,
    val activity: List<LinkUse> = emptyList(),
    val capable: Set<String> = emptySet(),
    /** The servers' machines, by server id. */
    val machines: Map<String, Machine> = emptyMap(),
) {
    /** A server's machine: its system, its cores and its memory in bytes. */
    data class Machine(val os: String, val cores: Int, val memoryTotal: Long) {
        val json: Map<String, Any?> get() = mapOf("os" to os, "cores" to cores, "memory" to memoryTotal)

        companion object {
            fun of(json: JSON) = Machine(json.string("os"), json.int("cores"), json.long("memory_total"))
        }
    }

    /** Whether `from` commands `to`: a link says so, or they share a group. */
    fun links(from: String, to: String): Boolean =
        links.any { it.from == from && it.to == to } ||
            (from != to && groups.any { from in it.members && to in it.members })

    /** The links with `from` ⇄ `to` added, both ways. */
    fun linkingBothWays(from: String, to: String): List<ServerLink> =
        links + listOf(ServerLink(from, to), ServerLink(to, from)).filter { it !in links }

    companion object {
        /** No server keeps a map yet. */
        val EmptyMap: JSON = json("positions" to emptyMap<String, Any?>(), "changed_at" to 0.0)

        fun of(json: JSON) = ServerLinks(
            links = json.objects("links").map(ServerLink::of),
            groups = json.objects("groups").map(ServerGroup::of),
            map = json.obj("map") ?: EmptyMap,
            activity = json.objects("activity").map(LinkUse::of),
            capable = json.strings("capable").toSet(),
            machines = json.obj("machines")?.let { machines -> machines.keys.mapNotNull { id -> machines.obj(id)?.let { id to Machine.of(it) } }.toMap() } ?: emptyMap(),
        )
    }
}

/** The thread the move sheet is open for, and the server picked first. */
data class MoveChoice(val threadID: String, val to: String? = null)

/** Where a thread goes: "Moving to workshop once this turn ends", or on its way there. */
data class MovingThread(val label: String, val underWay: Boolean) {
    constructor(json: JSON) : this(json.string("label"), json.bool("under_way"))
}

/** A thread moved to another server, or came from one: "Moved to workshop", and the thread there. */
data class MovedThread(val label: String, val to: Boolean, val serverID: String, val server: String, val threadID: String) {
    companion object {
        fun of(json: JSON?): MovedThread? {
            json ?: return null
            return MovedThread(json.string("label"), json.bool("to"), json.string("server_id"), json.string("server"), json.string("thread_id"))
        }
    }
}

/** What the card of an ask the server made shows: to link its server to another, or to move the thread there. */
sealed interface AskCard {
    val from: String
    val fromName: String
    val to: String
    val toName: String
    /** Why the agent asks, in its words. */
    val reason: String?

    data class Link(
        override val from: String,
        override val fromName: String,
        override val to: String,
        override val toName: String,
        override val reason: String?,
        val choices: List<Choice>,
    ) : AskCard {
        /** "both" or "one_way", with what it reads as. */
        data class Choice(val direction: String, val label: String, val detail: String)
    }

    data class Move(
        override val from: String,
        override val fromName: String,
        override val to: String,
        override val toName: String,
        override val reason: String?,
        /** "Links studio ⇄ workshop first", when they aren't. */
        val linksFirst: String?,
    ) : AskCard

    companion object {
        fun of(json: JSON?): AskCard? {
            json ?: return null
            val reason = json.optionalString("reason")?.takeIf { it.isNotBlank() }
            val (from, fromName) = json.string("from") to json.string("from_name")
            val (to, toName) = json.string("to") to json.string("to_name")
            return when (json.string("kind")) {
                "link" -> Link(
                    from, fromName, to, toName, reason,
                    json.objects("choices").map { Link.Choice(it.string("direction"), it.string("label"), it.string("detail")) },
                )
                "move" -> Move(from, fromName, to, toName, reason, json.optionalString("links_first"))
                else -> null
            }
        }
    }
}
