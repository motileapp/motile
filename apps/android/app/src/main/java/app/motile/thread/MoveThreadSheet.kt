package app.motile.thread

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.LocalCloseSheet
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Server
import app.motile.core.ThreadInfo
import app.motile.settings.offlineWord
import app.motile.theme.ControlSize
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.OptionCard
import app.motile.ui.SheetBar
import app.motile.ui.Text
import app.motile.ui.beside

/**
 * Moves a thread to another of the account's servers: its conversation, its branch's commits and
 * its uncommitted changes go on there, and here it stays to read. A server that isn't linked to
 * yet is connected both ways first, which its button says. The thread opens there once it has moved.
 */
@Composable
fun MoveThreadSheet(thread: ThreadInfo, to: String? = null) {
    val store = LocalStore.current
    val close = LocalCloseSheet.current
    val targets = store.moveTargets(thread.serverID)
    val reached = targets.filter { it.state == Server.State.Connected }
    // A server that can't be reached is listed, and never picked.
    var chosen by remember { mutableStateOf((reached.firstOrNull { it.id == to } ?: reached.firstOrNull())?.id) }
    val chosenReached = reached.any { it.id == chosen }
    var moving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val linked = chosen?.let { store.serverLinks.links(thread.serverID, it) } ?: true
    val from = store.server(thread.serverID)?.shortName ?: "This server"
    val toName = chosen?.let { store.server(it)?.shortName } ?: "the other"
    Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
        SheetBar("Move to Another Server", subtitle = thread.title)
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (server in targets) {
                    OptionCard(
                        server.shortName, chosen == server.id, {
                            chosen = server.id
                            error = null
                        },
                        detail = moveDetail(store, thread, server),
                        disabled = moving || server.state != Server.State.Connected,
                    )
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                val moves = if (store.project(thread.projectID)?.noProject == true) "The files in its folder move with it." else "Your commits and uncommitted changes move with it. Ignored files, like .env, stay here."
                Text(moves, size = TextSize.Sm, color = Theme.colors.mutedForeground)
                Text("The thread stays here too, read-only.", size = TextSize.Sm, color = Theme.colors.mutedForeground)
                if (!linked) Text("$from and $toName will be connected both ways first.", size = TextSize.Sm, color = Theme.colors.mutedForeground)
            }
            if (thread.busy) Text("Wait for the agent to finish its turn.", size = TextSize.Xs, color = Theme.colors.mutedForeground)
            error?.let { Text(it, size = TextSize.Xs, color = Theme.colors.destructive) }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                ActionButton("Cancel", variant = ButtonVariant.Ghost, size = ControlSize.Large, margin = beside(end = 8.dp), disabled = moving, onClick = close)
                ActionButton(if (linked) "Move" else "Connect Both Ways and Move", variant = ButtonVariant.Primary, size = ControlSize.Large, pending = moving, disabled = !chosenReached || thread.busy) {
                    val to = chosen ?: return@ActionButton
                    moving = true
                    error = null
                    store.moveThread(thread, to) { failure ->
                        moving = false
                        if (failure == null) close() else error = failure.message
                    }
                }
            }
        }
    }
}

private fun moveDetail(store: AppStore, thread: ThreadInfo, server: Server): String = when {
    server.state != Server.State.Connected -> server.offlineWord
    store.serverLinks.links(thread.serverID, server.id) -> "Connected"
    else -> "Not connected yet"
}
