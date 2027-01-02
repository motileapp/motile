package app.motile.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.panel.PanelTab
import app.motile.platform.Platform
import java.util.UUID

/**
 * The side chats of the open thread: hidden threads beside it, in its panel, where the user asks
 * about it without adding to its context. The one the panel shows has its transcript here; what is
 * written in each is kept with the drafts, under its id. All of it is used on the main thread.
 */
class SideChats {
    lateinit var store: AppStore

    /** The rows of the side chat the panel shows. */
    val transcript = TranscriptModel()
    /** The side chat the core has open for the panel. */
    private var opened: String? = null
    /** Its agent shown at work since a message was sent to it, until its server says how it is. */
    private var startedBySending: Activity? = null
    /** The side chat whose composer should take the keyboard, until it has. */
    var focusing by mutableStateOf<String?>(null)
    /** What a chip points at in a side chat the panel is about to show. */
    private var quoteToReveal: ChipQuote? = null
    /** The settings of the shown side chat while it waits for its first message, by its id. */
    private var draftSettings by mutableStateOf<Pair<String, ThreadInfo>?>(null)

    fun focus(id: String? = transcript.threadID) {
        focusing = id
    }

    fun title(id: String): String = store.anyThread(id)?.title?.takeIf { it.isNotBlank() } ?: PanelTab.SideChat(id).title

    // Opening

    /** Opens a side chat of the open thread that waits for its first message. */
    fun start() {
        val parent = store.selectedThread ?: return
        if (!store.canHaveSideChats(parent)) return
        open(unsent())
    }

    /** The side chat left with something written in it, or else an empty one. */
    private fun unsent(): String = store.rightPanel.takeUnsentSideChat(::isUnsent) ?: UUID.randomUUID().toString()

    private fun isUnsent(id: String): Boolean = store.anyThread(id) == null && store.holdsMessage(id)

    /** Shows the side chat's tab in the open thread's panel, with its composer ready to write in. */
    fun open(id: String) {
        focus(id)
        store.rightPanel.open(PanelTab.SideChat(id))
    }

    /** Shows the side chat that waits for its first message, over the list of the others, in the side chat's tab. */
    fun showAll(from: String) {
        val id = unsent()
        focus(id)
        store.rightPanel.replace(PanelTab.SideChat(from), PanelTab.SideChat(id))
    }

    /** Shows an earlier side chat in the tab of the one that waits for its first message. */
    fun switch(from: String, to: String) {
        if (isUnsent(from)) store.rightPanel.keepUnsentSideChat(from)
        focus(to)
        store.rightPanel.replace(PanelTab.SideChat(from), PanelTab.SideChat(to))
    }

    /** Shows the side chat whose tab the panel shows: its rows as the core has them, or for one not sent yet, its first message on its way. */
    fun show(id: String) {
        if (transcript.threadID == id) return
        transcript.threadID?.let(::hide)
        transcript.begin(id)
        draftSettings = store.selectedThread?.let { id to it.copy(pick = null) }
        store.anyThread(id)?.let { transcript.changeActivity(Activity.of(it)) }
        openOnServer()
        showPending()
    }

    /** Lets go of the side chat the panel showed. A side chat opened in the thread's place stays open there. */
    fun hide(id: String) {
        if (transcript.threadID != id) return
        if (opened == id) {
            transcript.leave { place -> store.keepPlace(place, id) }
            if (store.transcript.threadID != id) {
                store.core.send("close_thread", json("thread_id" to id))
                store.threadMedia -= id
                store.threadHighlights -= id
            }
        }
        opened = null
        transcript.begin(null)
    }

    /** Has the core open the shown side chat once its server has it. */
    private fun openOnServer() {
        val id = transcript.threadID ?: return
        if (opened == id) return
        val thread = store.anyThread(id) ?: return
        opened = id
        store.core.send("open_thread", json("server_id" to thread.serverID, "thread_id" to id))
        store.core.send("mark_seen", json("thread_id" to id))
        val quote = quoteToReveal?.takeIf { it.threadID == id } ?: return
        quoteToReveal = null
        store.revealQuote(quote)
    }

    /** Brings the message of a side chat of the open thread that the quote points at into sight, in the side chat's tab. */
    fun reveal(quote: ChipQuote) {
        if (opened == quote.threadID) {
            store.revealQuote(quote)
            return
        }
        quoteToReveal = quote
        store.rightPanel.open(PanelTab.SideChat(quote.threadID))
    }

    /** The threads changed: a side chat sent from its tab has arrived, or the shown one has a reply, which is seen at once. */
    fun threadsChanged() {
        val id = transcript.threadID ?: return
        if (opened != id) return openOnServer()
        val thread = store.anyThread(id) ?: return
        if (Platform.isActive && (thread.unread || thread.woke)) store.core.send("mark_seen", json("thread_id" to id))
    }

    /** The shown side chat's newest message still in the outbox, on screen as it travels, a first one with the turn it starts. */
    fun showPending() {
        val id = transcript.threadID ?: return
        if (transcript.pending.isNotEmpty()) return
        val message = store.outbox.lastOrNull { it.threadID == id } ?: return
        if (transcript.has(message.id)) return
        transcript.setPending(message.text, message.attachments, collapsible = collapsesOnItsWay(message.text))
        if (store.anyThread(id) == null) transcript.changeActivity(Activity.starting.copy(startedAt = message.sentAt))
    }

    /** A message of the side chat won't be sent: it is back in its composer, and off its transcript. */
    fun unsent(id: String) {
        if (transcript.threadID != id) return
        transcript.setPending(null)
        transcript.changeActivity(if (store.anyThread(id) == null) Activity() else transcript.activity.restingIfStill(startedBySending))
        startedBySending = null
    }

    /** A side chat whose tab closed before anything was sent in it is dropped. */
    fun closed(id: String) {
        if (store.anyThread(id) != null || store.outbox.any { it.threadID == id }) return
        store.setText("", id)
    }

    // Writing

    /** Whether the shown side chat's agent waits with the tool call. */
    fun owns(approval: Approval): Boolean = transcript.activity.approvals.any { it.id == approval.id }

    /** What the shown side chat starts with until its server has it: its parent, with what its composer changed. */
    fun settings(id: String): ThreadInfo? = draftSettings?.takeIf { it.first == id }?.second

    fun changeSettings(id: String, change: (ThreadInfo) -> ThreadInfo) {
        val settings = settings(id) ?: return
        draftSettings = id to change(settings)
    }

    /** The thread a side chat's first message starts, with its settings: `settings` is its parent's, as its composer changed them. */
    fun newThread(id: String, settings: ThreadInfo): Map<String, Any?> = buildMap {
        put("id", id)
        put("project_id", settings.projectID)
        put("agent", settings.agent.raw)
        put("agent_account", settings.agentAccount)
        put("access", settings.access.raw)
        put("side_chat_of", settings.id)
        settings.model?.let { put("model", it) }
        settings.effort?.let { put("effort", it) }
    }

    /** Shows a message of the side chat on its way, with the turn it starts unless it is queued. */
    fun sending(id: String, text: String, attachments: List<AttachedFile>, queued: Boolean, switchesTo: HandoffEnd?) {
        if (transcript.threadID != id) return
        transcript.setPending(text, attachments, queued, collapsible = collapsesOnItsWay(text, queued), switchesTo = switchesTo)
        if (store.anyThread(id) == null) return transcript.changeActivity(Activity.starting)
        val starting = transcript.activity.startedBySending() ?: return
        startedBySending = starting
        transcript.changeActivity(starting)
    }

    // Adding to the thread's chat

    /** Writes the side chat's link at the end of its thread's draft, which points the next message's agent at it. */
    fun addToChat(id: String, parentID: String, then: () -> Unit) {
        val sideChat = store.anyThread(id) ?: return
        val link = ThreadLink(sideChat.serverID, id).markdown(sideChat.title)
        val written = store.written(parentID)
        val space = if (written.isEmpty() || written.last().isWhitespace()) "" else " "
        val text = "$written$space$link "
        store.readSkillSpans(text) { spans, _ ->
            store.chippedDraft = text to spans
            store.setText(text, parentID)
            then()
        }
    }

    companion object {
        /** The first protocol whose servers know side chats. */
        const val PROTOCOL = 44

        /** Whether the message asks its question in a new side chat: `/side <question>` or `/btw <question>`, or with `$`, the question maybe empty. */
        fun asks(text: String): Boolean {
            val trimmed = text.trimStart()
            return listOf("/side", "/btw", "\$side", "\$btw").any { command ->
                trimmed.startsWith(command) && trimmed.getOrNull(command.length)?.isWhitespace() != false
            }
        }
    }
}
