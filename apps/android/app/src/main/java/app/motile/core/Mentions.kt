package app.motile.core

/** A model, a server or a bot a message names, whose chip shows the agent's logo, the server's icon or the bot's face and opens its card. */
sealed interface ChipMention {
    val kind: ChipKind

    /** The mention as the text writes it. */
    val written: String

    /** What a chip's mark in the text keeps of it: its address and the mention as written. */
    val mark: String

    companion object {
        /** The mention a menu row or a chip of the core names. */
        fun of(json: JSON): ChipMention? =
            ModelMention.of(json.obj("model")) ?: ServerMention.of(json.obj("server")) ?: json.obj("member")?.let { MemberMention(GroupFace.of(it), it.optionalString("written")) }

        /** The mention a chip's [mark] names. */
        fun ofMark(mark: String): ChipMention? = ModelMention.ofMark(mark) ?: ServerMention.ofMark(mark) ?: MemberMention.ofMark(mark)
    }
}

/**
 * A model a message names, `model:claude-code/claude-opus-5-5`, which the core finds and the composer and the transcript show as a
 * chip with the agent's logo. In the transcript it opens the model's sheet.
 */
data class ModelMention(val agent: Agent, val id: String, override val written: String) : ChipMention {
    override val kind: ChipKind get() = ChipKind.Model
    override val mark: String get() = "$PREFIX${agent.raw}/$id $written"

    companion object {
        private const val PREFIX = "motile://model/"

        fun of(json: JSON?): ModelMention? {
            json ?: return null
            val agent = Agent.of(json.string("agent")) ?: return null
            return ModelMention(agent, json.string("id"), json.string("written"))
        }

        fun ofMark(mark: String): ModelMention? {
            if (!mark.startsWith(PREFIX)) return null
            val address = mark.substringBefore(' ').removePrefix(PREFIX)
            val agent = Agent.of(address.substringBefore('/')) ?: return null
            return ModelMention(agent, address.substringAfter('/'), mark.substringAfter(' ', ""))
        }
    }
}

/** A model a message names, with the server of the thread it is in, which its sheet shows. */
data class MentionedModel(val mention: ModelMention, val serverID: String)

/**
 * One of the account's servers a message names, `[studio](motile://server/<key>)`, which the core finds and the composer and the
 * transcript show as a chip with the server's icon. In the transcript it opens what the server's machine does.
 */
data class ServerMention(val id: String, val icon: ServerIcon, override val written: String) : ChipMention {
    override val kind: ChipKind get() = ChipKind.Server
    override val mark: String get() = "$PREFIX$id/${icon.raw} $written"

    companion object {
        private const val PREFIX = "motile://server/"

        fun of(json: JSON?): ServerMention? {
            json ?: return null
            val id = json.string("id").takeIf { it.isNotEmpty() } ?: return null
            return ServerMention(id, ServerIcon.of(json.string("icon")), json.string("written"))
        }

        fun ofMark(mark: String): ServerMention? {
            if (!mark.startsWith(PREFIX)) return null
            val address = mark.substringBefore(' ').removePrefix(PREFIX)
            if ('/' !in address) return null
            return ServerMention(address.substringBefore('/'), ServerIcon.of(address.substringAfter('/')), mark.substringAfter(' ', ""))
        }
    }
}

/**
 * A bot a message names: a group chat's member it @mentions, or any bot by its link, `[Scout](motile://bot/<server>/<bot>)`, which the
 * core finds. Its chip is in the bot's colour with its face, and opens the bot's sheet. The faces chips have named are kept by their
 * bots' ids, so that a chip's [mark] names its bot and how the text writes it alone.
 */
data class MemberMention(val face: GroupFace, val link: String? = null) : ChipMention {
    override val kind: ChipKind get() = ChipKind.Member
    override val written: String get() = link ?: "@${face.name}"
    override val mark: String get() = "$PREFIX${face.botID} $written"

    init {
        known[face.botID] = face
    }

    companion object {
        private const val PREFIX = "motile://member/"
        private val known = java.util.concurrent.ConcurrentHashMap<String, GroupFace>()

        fun ofMark(mark: String): MemberMention? {
            if (!mark.startsWith(PREFIX)) return null
            val face = known[mark.substringBefore(' ').removePrefix(PREFIX)] ?: return null
            return MemberMention(face, mark.substringAfter(' ', "").takeIf { it.startsWith('[') })
        }
    }
}
