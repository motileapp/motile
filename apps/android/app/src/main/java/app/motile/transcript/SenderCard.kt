package app.motile.transcript

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Agent
import app.motile.platform.Symbol
import app.motile.sidebar.CardLine
import app.motile.sidebar.ThreadCard
import app.motile.sidebar.WorkLines
import app.motile.theme.ControlSize
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.DropdownCard
import app.motile.ui.ThemeDivider
import app.motile.ui.Icon
import app.motile.ui.Text

/** What the avatar beside a message the user didn't write opens: who sent it and what it did, with the lines of the sidebar's thread card. `threadID` is the thread the message is in. */
@Composable
fun SenderCard(avatar: MessageAvatar, sender: MessageSender, threadID: String, close: () -> Unit = {}) {
    DropdownCard(Modifier.widthIn(max = ThreadCard.maxWidth)) {
        Column(Modifier.padding(12.dp)) {
            avatar.agent?.let { AgentLines(it, sender, threadID, close) }
        }
    }
}

/** An agent's message: the lines of the thread card, then what it did; one of another server's opens its thread there. */
@Composable
private fun AgentLines(agent: Agent, sender: MessageSender, threadID: String, close: () -> Unit) {
    val store = LocalStore.current
    val sending = store.anyThread(sender.threadID)
    Title(sending?.title ?: agent.title)
    Column(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        // Another server's thread may only be out of reach.
        if (sending == null && sender.serverID.isEmpty()) {
            CardLine("Its thread was deleted") { Icon(Symbol.Trash2, ThreadCard.iconSize) }
        }
        val serverID = sender.serverID.ifEmpty { store.anyThread(threadID)?.serverID ?: "" }
        WorkLines(Modifier, sending, agent, sender.account, sender.model, sender.effort, serverID, sender.server)
    }
    if (sender.note.isEmpty() && sender.serverID.isEmpty()) return
    ThemeDivider(Modifier.padding(vertical = 10.dp))
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (sender.note.isNotEmpty()) {
            CardLine(sender.note, wraps = true) { Icon(Symbol.MessageSquareText, ThreadCard.iconSize) }
        }
        if (sender.serverID.isEmpty()) return@Column
        ActionButton("Open Thread", Symbol.ArrowUpRight, size = ControlSize.Small, variant = ButtonVariant.Outline) {
            close()
            store.openThreadOn(sender.serverID, sender.threadID)
        }
    }
}

@Composable
private fun Title(text: String) {
    Text(text, size = TextSize.Sm, weight = FontWeight.Medium, color = Theme.colors.foreground)
}
