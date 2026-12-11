package app.motile.core

/**
 * A model a message names, `model:claude-code/claude-opus-5-5`, which the core finds and the composer and the transcript show as a
 * chip with the agent's logo. In the transcript it opens the model's card.
 */
data class ModelMention(val agent: Agent, val id: String, val written: String) {
    /** What a chip's mark in the text keeps of it: the address the core gives it and the mention as written. */
    val mark: String get() = "$PREFIX${agent.raw}/$id $written"

    companion object {
        private const val PREFIX = "motile://model/"

        fun of(json: JSON?): ModelMention? {
            json ?: return null
            val agent = Agent.of(json.string("agent")) ?: return null
            return ModelMention(agent, json.string("id"), json.string("written"))
        }

        /** The model a chip's [mark] names. */
        fun ofMark(mark: String): ModelMention? {
            if (!mark.startsWith(PREFIX)) return null
            val address = mark.substringBefore(' ').removePrefix(PREFIX)
            val agent = Agent.of(address.substringBefore('/')) ?: return null
            return ModelMention(agent, address.substringAfter('/'), mark.substringAfter(' ', ""))
        }
    }
}
