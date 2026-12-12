package app.motile.sidebar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.bot.BotFacts
import app.motile.core.BotInfo
import app.motile.core.Server
import app.motile.core.botEffort
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol
import app.motile.ui.AgentIcon
import app.motile.ui.BotFace
import app.motile.ui.DropdownCard
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.ThemeDivider

/**
 * What a bot is, beside its row in the sidebar, as a thread's card says what the thread is: its face beside its name and what it
 * is for, the model, effort and access it runs with, its server, and the routine it runs or runs next. Its home folder is a name
 * only Motile uses.
 */
@Composable
fun BotCard(botID: String, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val bot = store.bots[botID] ?: return
    val palette = Theme.colors
    DropdownCard(modifier.widthIn(max = ThreadCard.maxWidth)) {
        Column(Modifier.padding(12.dp)) {
            val described = bot.description.isNotEmpty()
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = if (described) Alignment.Top else Alignment.CenterVertically) {
                BotFace(bot, IconSize.Xxl, moving = true)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(bot.name, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                    if (described) Text(bot.description, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 2)
                }
            }
            val server = store.server(bot.serverID)
            Column(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                CardLine(store.modelLabel(bot.chat), proxied = store.modelProxied(bot.chat), pinned = store.modelPinned(bot.chat)) {
                    AgentIcon(bot.chat.agent, size = ThreadCard.iconSize)
                }
                bot.effort(server)?.let { effort -> CardLine(effortLabel(effort)) { Icon(effortSymbol(effort), ThreadCard.iconSize) } }
                CardLine(bot.chat.access.label) { Icon(bot.chat.access.symbol, ThreadCard.iconSize) }
                server?.let { CardLine(it.shortName) { Icon(it.icon.symbol, ThreadCard.iconSize) } }
            }
            val routine = bot.routineLine ?: return@Column
            ThemeDivider(Modifier.padding(vertical = 10.dp))
            CardLine(routine) { Icon(Symbol.Repeat, ThreadCard.iconSize) }
        }
    }
}

/**
 * The effort it runs at, the model's own when it has none, where the model its label names takes one; the one it was given
 * while its server's models are not known.
 */
private fun BotInfo.effort(server: Server?): String? {
    val offered = server?.models?.filter { it.agent == chat.agent }.orEmpty()
    val model = Server.model(chat.model, chat.agentAccount, among = offered) ?: return chat.effort?.takeIf { it.isNotEmpty() }
    return if (model.efforts.isEmpty()) null else botEffort(chat.effort ?: "", model)
}

/** "Running Daily digest" while a routine runs, else the one that runs next. */
private val BotInfo.routineLine: String?
    get() = working?.takeIf { running }?.let { "Running $it" } ?: BotFacts.nextRoutine(this)

/** The most bots a group chat's card lists by name. */
private const val SHOWN_MEMBERS = 5

/** What a group chat is, beside its row in the sidebar: its bots in the order they answer, and its server. */
@Composable
fun GroupCard(groupID: String, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val group = store.groups[groupID] ?: return
    val palette = Theme.colors
    DropdownCard(modifier.widthIn(max = ThreadCard.maxWidth)) {
        Column(Modifier.padding(12.dp)) {
            Text(group.title, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
            Column(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                for (face in group.faces.take(SHOWN_MEMBERS)) {
                    CardLine(face.name) { BotFace(face.drawing, face.color, ThreadCard.iconSize) }
                }
                if (group.faces.size > SHOWN_MEMBERS) {
                    CardLine("${group.faces.size - SHOWN_MEMBERS} more") { Icon(Symbol.Users, ThreadCard.iconSize) }
                }
                if (group.closed) {
                    CardLine("Fewer than two bots are left, so it can only be read.", wraps = true) { Icon(Symbol.Lock, ThreadCard.iconSize) }
                }
                store.server(group.serverID)?.let { server -> CardLine(server.shortName) { Icon(server.icon.symbol, ThreadCard.iconSize) } }
            }
        }
    }
}
