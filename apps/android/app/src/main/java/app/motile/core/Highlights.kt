package app.motile.core

import androidx.compose.ui.text.AnnotatedString
import app.motile.composer.SkillChip
import app.motile.panel.ProsePart
import app.motile.panel.PullRequestText
import app.motile.platform.Symbol
import app.motile.transcript.MessageAvatar
import app.motile.transcript.TextMarks

/** Words of a message the user or an agent highlighted. */
class ThreadHighlight(json: JSON) {
    val id = json.string("id")
    val itemID = json.string("item_id")
    /** The words, to copy. */
    val text = json.string("text")
    /** The words as they look in the chat. */
    val excerpt: List<ProsePart.Paragraph> = PullRequestText.excerpt(json.obj("excerpt"))
    /** The agent or the bot that highlighted it, or neither for the user. */
    val agent: Agent? = MessageAvatar.of(json.optionalString("avatar")).agent
    val bot: GroupFace? = json.obj("bot")?.let(GroupFace::of)
    val author = json.string("author")
    val at = json.double("at")
}

/** A thread's highlights as the core last sent them, the latest first: those loaded so far. */
class ThreadHighlights(json: JSON) {
    val highlights: List<ThreadHighlight> = json.objects("highlights").map(::ThreadHighlight)
    /** How many the thread has in all. */
    val total = json.int("total")
    /** They are the server's, not only what this device kept. */
    val loaded = json.bool("loaded")
    val error = json.optionalString("error")

    companion object {
        private const val PAGE = 30
        private const val FEW = 10

        /** How many to have loaded with that one in sight: a page more whenever fewer than ten are left. */
        fun wanted(index: Int): Int = ((index + FEW) / PAGE + 1) * PAGE
    }
}

/** What a selection's Highlight does: it highlights the words, or removes their highlights when all of them are highlighted. */
sealed interface HighlightChange {
    val title: String
    val symbol: Symbol

    data object Add : HighlightChange {
        override val title = "Highlight"
        override val symbol = Symbol.Highlighter
    }

    data class Remove(val ids: List<String>) : HighlightChange {
        override val title = "Remove Highlight"
        override val symbol = Symbol.Trash2
    }

    companion object {
        fun of(pieces: List<AnnotatedString>): HighlightChange? {
            var ids = emptySet<String>()
            var words = false
            var plain = false
            for (piece in pieces) {
                val marks = piece.getStringAnnotations(TextMarks.highlight, 0, piece.length)
                ids = ids + marks.map { it.item }
                for ((index, char) in piece.text.withIndex()) {
                    if (char.isWhitespace() || !SkillChip.isSeen(char.toString())) continue
                    words = true
                    if (marks.none { index >= it.start && index < it.end }) plain = true
                }
            }
            if (!words) return null
            return if (plain) Add else Remove(ids.toList())
        }
    }
}

internal fun AppStore.takeThreadHighlights(event: JSON): (() -> Unit)? {
    val threadID = event.string("thread_id")
    if (!ShownThreads.contains(threadID)) return null
    val highlights = ThreadHighlights(event)
    return { if (ShownThreads.contains(threadID)) threadHighlights += threadID to highlights }
}

/** Has the core send the thread's latest `count` highlights, now and whenever they change. */
fun AppStore.listHighlights(threadID: String, count: Int) = core.send("list_highlights", json("thread_id" to threadID, "count" to count))

/** Highlights `words` of the message or the reply the row shows. `start` is about where they start in the row's text. */
fun AppStore.highlight(words: String, start: Int, rowID: String) {
    val threadID = transcript.threadID ?: return
    val row = transcript.rows.lastOrNull { it.id == rowID } ?: return
    val fields = json("thread_id" to threadID, "item_id" to row.itemID, "row_id" to rowID, "text" to words, "start" to start)
    core.send("add_highlight", fields) { alert(it) }
}

fun AppStore.removeHighlights(ids: List<String>, rowID: String) {
    val threadID = transcript.threadID ?: return
    val row = transcript.rows.lastOrNull { it.id == rowID } ?: return
    for (id in ids) core.send("remove_highlight", json("thread_id" to threadID, "item_id" to row.itemID, "highlight_id" to id)) { alert(it) }
}

fun AppStore.remove(highlight: ThreadHighlight, threadID: String) = core.send("remove_highlight", fields(highlight, threadID)) { alert(it) }

/** Brings the highlight into sight in the chat, and lights it for a while. */
fun AppStore.showInChat(highlight: ThreadHighlight, threadID: String) {
    uncoverThread()
    core.send("reveal_highlight", fields(highlight, threadID))
}

/** Answers the highlight in the open thread's draft. */
fun AppStore.reply(to: ThreadHighlight, threadID: String) = core.send("highlight_link", fields(to, threadID)) { appendToDraft(it) }

private fun fields(highlight: ThreadHighlight, threadID: String): JSON =
    json("thread_id" to threadID, "item_id" to highlight.itemID, "highlight_id" to highlight.id)
