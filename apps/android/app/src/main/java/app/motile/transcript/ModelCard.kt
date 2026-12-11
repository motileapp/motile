package app.motile.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.ModelInfo
import app.motile.core.ModelMention
import app.motile.core.Server
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.sidebar.CardLine
import app.motile.sidebar.ThreadCard
import app.motile.theme.IconSize
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.thread.effortLabel
import app.motile.ui.AgentIcon
import app.motile.ui.DropdownCard
import app.motile.ui.Icon
import app.motile.ui.Text

/** What a model's chip opens: the model with its agent's logo, what the thread's server runs it with, and the mention that names it. */
@Composable
fun ModelCard(mention: ModelMention) {
    val store = LocalStore.current
    val palette = Theme.colors
    val server = store.anyThread(LocalTranscript.current.model.threadID ?: "")?.let { store.server(it.serverID) }
    val offers = server?.models.orEmpty().filter { it.agent == mention.agent && it.named(mention.id) }
    val model = offers.firstOrNull()
    DropdownCard(Modifier.width(scaled(300f).dp)) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.size(scaled(32f).dp).background(palette.backgroundSecondary, RoundedCornerShape(Radius.md)),
                    contentAlignment = Alignment.Center,
                ) { AgentIcon(mention.agent, size = IconSize.Lg) }
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(model?.name ?: mention.id, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                    Text(mention.agent.title, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (model != null) {
                    ModelLines(model, accountNames(server, mention, offers))
                } else {
                    CardLine("${server?.shortName ?: "This server"} doesn't run it", wraps = true) { Icon(Symbol.CircleAlert, ThreadCard.iconSize) }
                }
                CardLine(mention.written, middle = true) { Icon(Symbol.Code, ThreadCard.iconSize) }
            }
        }
    }
}

@Composable
private fun ModelLines(model: ModelInfo, accounts: List<String>) {
    if (model.efforts.isNotEmpty()) {
        CardLine(model.efforts.joinToString(", ") { effortLabel(it) }, wraps = true) { Icon(Symbol.Gauge, ThreadCard.iconSize) }
    }
    if (model.contexts.size > 1) {
        CardLine(model.contexts.joinToString(" or ") { it.label } + " context", wraps = true) { Icon(Symbol.Layers, ThreadCard.iconSize) }
    }
    if (accounts.isNotEmpty()) {
        CardLine(accounts.joinToString(", "), wraps = true) { Icon(Symbol.UserRound, ThreadCard.iconSize) }
    }
}

/** The accounts on the server that run it, when its agent has more than one. */
private fun accountNames(server: Server?, mention: ModelMention, offers: List<ModelInfo>): List<String> {
    val accounts = server?.accounts(mention.agent).orEmpty()
    if (accounts.size < 2) return emptyList()
    return accounts.filter { account -> offers.any { it.runs(account) } }.map { it.name }
}
