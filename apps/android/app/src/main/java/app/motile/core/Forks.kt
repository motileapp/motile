package app.motile.core

import app.motile.platform.Platform

/** Forks: threads that go on from another one's conversation up to one of its replies, and tell it what was said in them once they are merged back. */
class Forks(private val store: AppStore) {
    /** A fork that is shown as soon as its server told of it. */
    private var toOpen: String? = null

    /** Whether the thread's replies offer to fork it. */
    fun offered(threadID: String?): Boolean {
        val thread = threadID?.let(store::anyThread) ?: return false
        if (store.isChat(thread.id) || thread.readOnly || store.onRemovedServer(thread)) return false
        return store.server(thread.serverID)?.forks == true
    }

    /** Forks the thread after the turn that ended with the item [turn], or after its last one, and opens the fork. */
    fun fork(thread: ThreadInfo, turn: String? = null) {
        store.core.send("fork", json("server_id" to thread.serverID, "thread_id" to thread.id, "turn" to turn)) { result ->
            val answer = result.getOrNull() ?: return@send store.alert(result)
            open(answer)
        }
    }

    /** Opens the fork that `/fork` or a fork button made, once the client has it. */
    fun open(answer: JSON) {
        if (answer.optionalString("fork_of") == null) return
        toOpen = answer.string("thread_id")
        openOnceHere()
    }

    fun openOnceHere() {
        val id = toOpen?.takeIf { store.anyThread(it) != null } ?: return
        toOpen = null
        showInPlace(id)
    }

    /** Has the thread the fork is from tell its agent what was said in the fork with its next message, and opens that thread. */
    fun mergeBack(fork: ThreadInfo) {
        val source = fork.mergesInto ?: return
        store.request(fork.serverID, mapOf("type" to "merge_back", "thread_id" to fork.id), done = { showInPlace(source) })
    }

    private fun showInPlace(id: String) {
        store.openStartedThread(id)
        if (Platform.panelCoversThread || store.rightPanel.isMaximized) store.rightPanel.isOpen = false
        store.focusComposer()
    }

    companion object {
        /** Whether the message forks the thread: `/fork`, or with `$`, then the fork's first message, which may be empty. */
        fun asks(text: String): Boolean {
            val trimmed = text.trimStart()
            return listOf("/fork", "\$fork").any { trimmed.startsWith(it) && trimmed.getOrNull(it.length)?.isWhitespace() != false }
        }
    }
}
