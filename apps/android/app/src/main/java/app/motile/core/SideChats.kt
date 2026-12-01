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
    /** The side chat whose composer should take the keyboard, until it has. */
    var focusing by mutableStateOf<String?>(null)
    /** The settings of the shown side chat while it waits for its first message, by its id. */
    private var draftSettings by mutableStateOf<Pair<String, ThreadInfo>?>(null)
    /** The side chats each thread's next message points its agent at, by thread. */
    var added by mutableStateOf(mapOf<String, List<String>>())
        private set

    fun focus(id: String? = transcript.threadID) {
        focusing = id
    }

    fun title(id: String): String = store.anyThread(id)?.title?.takeIf { it.isNotBlank() } ?: PanelTab.SideChat(id).title

    // Opening

    /** Opens a side chat of the open thread that waits for its first message. */
    fun start() {
        val parent = store.selectedThread ?: return
        if (!store.canHaveSideChats(parent)) return
        open(UUID.randomUUID().toString())
    }

    /** Shows the side chat's tab in the open thread's panel, with its composer ready to write in. */
    fun open(id: String) {
        store.rightPanel.open(PanelTab.SideChat(id))
        focus(id)
    }

    /** Shows a new side chat, over the list of the others, in the side chat's tab. */
    fun showAll(from: String) {
        val id = UUID.randomUUID().toString()
        store.rightPanel.replace(PanelTab.SideChat(from), PanelTab.SideChat(id))
        focus(id)
    }

    /** Shows an earlier side chat in the tab of the one that waits for its first message. */
    fun switch(from: String, to: String) {
        store.rightPanel.replace(PanelTab.SideChat(from), PanelTab.SideChat(to))
        focus(to)
    }

    /** Shows the side chat whose tab the panel shows: its rows as the core has them, or for one not sent yet, its first message on its way. */
    fun show(id: String) {
        if (transcript.threadID == id) return
        transcript.threadID?.let(::hide)
        transcript.begin(id)
        draftSettings = store.selectedThread?.let { id to it }
        store.anyThread(id)?.let { transcript.changeActivity(Activity.of(it)) }
        openOnServer()
        showPending()
    }

    /** Lets go of the side chat the panel showed. A side chat opened in the thread's place stays open there. */
    fun hide(id: String) {
        if (transcript.threadID != id) return
        if (opened == id) {
            transcript.leave { place -> store.keepPlace(place, id) }
            if (store.transcript.threadID != id) store.core.send("close_thread", json("thread_id" to id))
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
        if (transcript.pending != null) return
        val message = store.outbox.lastOrNull { it.threadID == id } ?: return
        if (transcript.has(message.id)) return
        transcript.setPending(message.text, message.attachments)
        if (store.anyThread(id) == null) transcript.changeActivity(Activity.starting.copy(startedAt = message.sentAt))
    }

    /** A message of the side chat won't be sent: it is back in its composer, and off its transcript. */
    fun unsent(id: String) {
        if (transcript.threadID != id) return
        transcript.setPending(null)
        if (store.anyThread(id) == null) transcript.changeActivity(Activity())
    }

    /** A side chat whose tab closed before anything was sent in it is dropped. */
    fun closed(id: String) {
        if (store.anyThread(id) != null || store.outbox.any { it.threadID == id }) return
        store.setText("", id)
    }

    /** The side chat is gone, from its thread's composer too. */
    fun forget(id: String) {
        if (added.values.none { id in it }) return
        added = added.mapValues { (_, ids) -> ids - id }.filterValues { it.isNotEmpty() }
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

    /** Shows a message of the side chat on its way, a first one with the turn it starts. */
    fun sending(id: String, text: String, attachments: List<AttachedFile>, queued: Boolean) {
        if (transcript.threadID != id) return
        transcript.setPending(text, attachments, queued)
        if (store.anyThread(id) == null) transcript.changeActivity(Activity.starting)
    }

    // Adding to the thread's chat

    /** Puts the side chat in its thread's composer, which points the next message's agent at it. */
    fun addToChat(id: String, parentID: String) {
        val ids = added[parentID].orEmpty()
        if (id !in ids) added = added + (parentID to ids + id)
    }

    fun removeFromChat(id: String, parentID: String) {
        val ids = added[parentID].orEmpty() - id
        added = if (ids.isEmpty()) added - parentID else added + (parentID to ids)
    }

    /** The side chats the thread's message points its agent at, which leave its composer with it. */
    fun take(parentID: String): List<String> {
        val ids = added[parentID].orEmpty()
        added = added - parentID
        return ids
    }

    /** Side chats of a message that wasn't sent go back to its thread's composer. */
    fun putBack(ids: List<String>, parentID: String) {
        for (id in ids) if (store.anyThread(id) != null) addToChat(id, parentID)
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
