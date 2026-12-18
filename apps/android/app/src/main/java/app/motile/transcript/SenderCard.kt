package app.motile.transcript

import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.platform.Symbol
import app.motile.sidebar.CardLine
import app.motile.sidebar.ThreadCard
import app.motile.sidebar.WorkLines
import app.motile.ui.ActionButton
import app.motile.ui.Icon
import app.motile.ui.InfoCard
import app.motile.ui.InfoSection

/** What the avatar beside a message the user didn't write opens: who sent it, the lines of the sidebar's thread card, what it did and the way to another server's thread. `threadID` is the thread the message is in. */
@Composable
fun SenderCard(avatar: MessageAvatar, sender: MessageSender, threadID: String, close: () -> Unit = {}) {
    val store = LocalStore.current
    val agent = avatar.agent ?: return
    val sending = store.anyThread(sender.threadID)
    InfoCard(sending?.title ?: agent.title, Modifier.widthIn(max = ThreadCard.maxWidth)) {
        InfoSection {
            // Another server's thread may only be out of reach.
            if (sending == null && sender.serverID.isEmpty()) {
                CardLine("Its thread was deleted") { Icon(Symbol.Trash2, ThreadCard.iconSize) }
            }
            val serverID = sender.serverID.ifEmpty { store.anyThread(threadID)?.serverID ?: "" }
            WorkLines(Modifier, sending, agent, sender.account, sender.model, sender.effort, serverID, sender.server)
        }
        if (sender.note.isNotEmpty()) {
            InfoSection { CardLine(sender.note, wraps = true) { Icon(Symbol.MessageSquareText, ThreadCard.iconSize) } }
        }
        if (sender.serverID.isEmpty()) return@InfoCard
        InfoSection {
            ActionButton("Open Thread", Symbol.ArrowUpRight, fills = true) {
                close()
                store.openThreadOn(sender.serverID, sender.threadID)
            }
        }
    }
}
