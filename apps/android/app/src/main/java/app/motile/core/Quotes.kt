package app.motile.core

import app.motile.platform.Platform
import java.util.UUID

/**
 * A reply a message quotes or answers: a Markdown link to `motile://quote/<server>/<thread>/<item>` whose text is the words quoted,
 * or to `motile://reply/…` whose text is how the reply starts. `written` is the link as the message writes it. The composer and the
 * transcript show it as a chip that brings the reply into sight.
 */
data class ChipQuote(val reply: Boolean, val serverID: String, val threadID: String, val itemID: String, val written: String) {
    companion object {
        fun of(json: JSON): ChipQuote? {
            val written = json.string("written").takeIf { it.isNotEmpty() } ?: return null
            return ChipQuote(json.string("kind") == "reply", json.string("server_id"), json.string("thread_id"), json.string("item_id"), written)
        }

        /** The quote or the answer a link written in a message makes. */
        fun of(written: String): ChipQuote? {
            val address = linkAddress(written) ?: return null
            val reply = address.startsWith(REPLY)
            if (!reply && !address.startsWith(QUOTE)) return null
            val parts = address.removePrefix(if (reply) REPLY else QUOTE).split('/').map { java.net.URLDecoder.decode(it, "UTF-8") }
            if (parts.size != 3 || parts.any { it.isEmpty() }) return null
            return ChipQuote(reply, parts[0], parts[1], parts[2], written)
        }

        fun mayBeIn(text: String): Boolean = text.contains("]($QUOTE") || text.contains("]($REPLY")

        private const val QUOTE = "motile://quote/"
        private const val REPLY = "motile://reply/"
    }
}

/** The address a Markdown link written in a message goes to: `motile://…` of `[words](motile://…)`. */
fun linkAddress(written: String): String? {
    if (!written.endsWith(")")) return null
    val open = written.lastIndexOf("](motile://").takeIf { it >= 0 } ?: return null
    return written.substring(open + 2, written.length - 1)
}

/** Brings the reply a quote's or an answer's chip points at into sight, its thread opened first, with the words quoted or the reply lit for a while. A side chat of the open thread shows it in its tab. */
fun AppStore.openQuote(quote: ChipQuote) {
    val thread = anyThread(quote.threadID) ?: return run { errorMessage = "That reply's thread isn't on any of your servers." }
    if (thread.sideChatOf != null && thread.sideChatOf == selectedThread?.id) {
        closeRoute()
        return sideChats.reveal(quote)
    }
    if (transcript.threadID != thread.id) {
        closeRoute()
        reveal(thread.id)
    }
    if (Platform.panelCoversThread || rightPanel.isMaximized) rightPanel.isOpen = false
    revealQuote(quote)
}

internal fun AppStore.revealQuote(quote: ChipQuote) =
    core.send("reveal_quote", mapOf("thread_id" to quote.threadID, "written" to quote.written))

/** Quotes `words` of the message or the reply the row shows in the draft beside it, for its agent to read. */
fun AppStore.quote(words: String, rowID: String, scope: ComposerScope = ComposerScope.Main) =
    quoteLink(words, rowID, scope) { appendToDraft(it, scope) }

/** Opens a new side chat of the open thread with `words` of the message the row shows quoted in its composer, for the user to ask about. */
fun AppStore.sideChat(quoting: String, rowID: String) {
    if (selectedThread?.let(::canHaveSideChats) != true) return
    quoteLink(quoting, rowID, ComposerScope.Main) { result ->
        val answer = result.getOrNull() ?: return@quoteLink alert(result)
        val id = UUID.randomUUID().toString()
        val text = "${answer.string("link")} "
        readSkillSpans(text) { spans, _ ->
            chippedDraft = text to spans
            setText(text, id)
            sideChats.open(id)
        }
    }
}

private fun AppStore.quoteLink(words: String, rowID: String, scope: ComposerScope, then: (Result<JSON>) -> Unit) {
    val transcript = transcript(scope)
    val threadID = transcript.threadID ?: return
    val thread = anyThread(threadID) ?: return
    val row = transcript.rows.lastOrNull { it.id == rowID } ?: return
    val fields = mapOf("server_id" to thread.serverID, "thread_id" to threadID, "item_id" to row.itemID, "text" to words)
    core.send("quote_link", fields, then)
}

/** Answers the message the row shows, or the reply of the turn it ends, in the draft beside it. */
fun AppStore.reply(toRow: String, scope: ComposerScope = ComposerScope.Main) {
    val threadID = transcript(scope).threadID ?: return
    core.send("reply_link", mapOf("thread_id" to threadID, "row_id" to toRow)) { appendToDraft(it, scope) }
}

internal fun AppStore.appendToDraft(result: Result<JSON>, scope: ComposerScope = ComposerScope.Main) {
    val answer = result.getOrNull() ?: return alert(result)
    val key = composerKey(scope)
    val draft = written(key)
    val space = if (draft.isEmpty() || draft.last().isWhitespace()) "" else " "
    val text = "$draft$space${answer.string("link")} "
    readSkillSpans(text, scope) { spans, _ ->
        chippedDraft = text to spans
        setText(text, key)
        if (scope == ComposerScope.Main && Platform.panelCoversThread) rightPanel.isOpen = false
        focusComposer(scope)
    }
}
