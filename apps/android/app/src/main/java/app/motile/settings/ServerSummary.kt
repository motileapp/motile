package app.motile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.core.Agent
import app.motile.core.Server
import app.motile.onboarding.MarkSymbol
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.sidebar.symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Theme
import app.motile.ui.AgentIcon
import app.motile.ui.Chip
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.stateTint

private val markSize = IconSize.Xs
private val factGap = 12.dp
private val lineGap = 5.dp

/** A server in the settings' list: its name with its state, what its machine has and what it runs, each fact behind its mark, and how its copies of the other servers' threads stand. */
@Composable
fun RowScope.ServerSummary(server: Server) {
    val palette = LocalPalette.current
    Row(Modifier.weight(1f).padding(vertical = 2.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.height(Chip.compactHeight).wrapContentHeight(unbounded = true)) { SettingsTile(server.icon.symbol) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(lineGap)) {
            Row(Modifier.heightIn(min = Chip.compactHeight), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(server.name, Modifier.weight(1f, fill = false), size = ROW_TEXT, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                Chip(server.statusLabel, dot = if (server.deleting) palette.mutedForeground else server.stateTint ?: palette.success, compact = true)
            }
            if (server.state == Server.State.Refused) {
                Text("It no longer accepts this ${Platform.device}", size = NOTE_TEXT, color = palette.mutedForeground)
            }
            server.error?.takeIf { server.isIncompatible }?.let {
                Text(it, size = NOTE_TEXT, color = palette.mutedForeground)
            }
            server.machine?.let { machine ->
                Facts {
                    Fact(machine.os) { MutedMark(machine.mark?.symbol ?: Symbol.Monitor) }
                    Fact(machine.cores) { MutedMark(Symbol.Cpu) }
                    Fact(machine.memory) { MutedMark(Symbol.MemoryStick) }
                }
            }
            if (server.known) {
                Facts {
                    Fact(server.version, "Motile ${server.version}") { MarkSymbol(markSize, palette.mutedForeground) }
                    for (agent in Agent.entries) {
                        val version = server.agents[agent] ?: continue
                        Fact(version, "${agent.title} $version") { AgentIcon(agent, size = markSize) }
                    }
                }
            }
            server.sync?.let { ServerSyncLine(it) }
        }
    }
}

/** A line of a server's facts, which wraps between them. */
@Composable
internal fun Facts(content: @Composable () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(factGap), verticalArrangement = Arrangement.spacedBy(lineGap)) { content() }
}

/** One fact of a server, its mark before it. */
@Composable
internal fun Fact(text: String, help: String? = null, mark: @Composable () -> Unit) {
    val modifier = help?.let { Modifier.semantics { contentDescription = it } } ?: Modifier
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        mark()
        Text(text, style = Theme.uiDigits(NOTE_TEXT), color = LocalPalette.current.mutedForeground, maxLines = 1)
    }
}

@Composable
internal fun MutedMark(symbol: Symbol) {
    Icon(symbol, markSize, color = LocalPalette.current.mutedForeground)
}
