package app.motile.sidebar

import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.bot.BotFacts
import app.motile.core.BotInfo
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol
import app.motile.ui.AgentIcon
import app.motile.ui.BotFace
import app.motile.ui.InfoCard
import app.motile.ui.InfoSection
import app.motile.ui.Icon

/**
 * What a bot is, beside its row in the sidebar, as a thread's card says what the thread is: its face beside its name and what it
 * is for, the model, effort and access it runs with, its server, and the routine it runs or runs next. Its home folder is a name
 * only Motile uses.
 */
@Composable
fun BotCard(botID: String, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val bot = store.bots[botID] ?: return
    val server = store.server(bot.serverID)
    InfoCard(
        bot.name, modifier.widthIn(max = ThreadCard.maxWidth), subtitle = bot.description.ifEmpty { null },
        icon = { BotFace(bot, IconSize.Xxl, moving = true) },
    ) {
        InfoSection {
            CardLine(store.modelLabel(bot.chat), proxied = store.modelProxied(bot.chat), pinned = store.modelPinned(bot.chat)) {
                AgentIcon(bot.chat.agent, size = ThreadCard.iconSize)
            }
            store.effort(bot.chat.effort, bot.chat.model, bot.chat.agentAccount, bot.chat.agent, bot.serverID)?.let { effort -> CardLine(effortLabel(effort)) { Icon(effortSymbol(effort), ThreadCard.iconSize) } }
            CardLine(bot.chat.access.label) { Icon(bot.chat.access.symbol, ThreadCard.iconSize) }
            server?.let { CardLine(it.shortName) { Icon(it.icon.symbol, ThreadCard.iconSize) } }
        }
        val routine = bot.routineLine ?: return@InfoCard
        InfoSection { CardLine(routine) { Icon(Symbol.Repeat, ThreadCard.iconSize) } }
    }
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
    InfoCard(group.title, modifier.widthIn(max = ThreadCard.maxWidth)) {
        InfoSection {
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
