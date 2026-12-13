package app.motile.bot

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.core.ServerAccess
import app.motile.settings.NOTE_TEXT
import app.motile.settings.RowText
import app.motile.settings.SettingsGroups
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Text

private const val TITLE = "Server Access"
private const val CAPTION = "This bot can start agents and threads on the servers it controls."

/**
 * The servers a bot's server controls, it first, and those that control it: a title over the servers, each
 * its icon and name, in a tile each. Edit Links, by the group's title, is all that acts; disabled where `editLinks` is null.
 */
fun SettingsGroups.serverAccess(access: ServerAccess, editLinks: (() -> Unit)?) {
    group("bot.access", headerContent = { AccessHeader(editLinks) }, footer = CAPTION) {
        row { AccessTile(access.controlsTitle, access.controls) }
        if (access.controlledBy.isNotEmpty()) row { AccessTile(access.controlledByTitle, access.controlledBy) }
    }
}

@Composable
private fun AccessHeader(editLinks: (() -> Unit)?) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(TITLE, Modifier.weight(1f), size = NOTE_TEXT, weight = FontWeight.Medium, color = LocalForeground.current, maxLines = 1)
        ActionButton("Edit Links", variant = ButtonVariant.Link, size = ControlSize.Small, disabled = editLinks == null) { editLinks?.invoke() }
    }
}

@Composable
private fun AccessTile(title: String, servers: List<ServerAccess.Linked>) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        RowText(title)
        Servers(servers, TextSize.Md, IconSize.Md)
    }
}

/** Each server its icon and name, as many to a line as fit. */
@Composable
private fun Servers(servers: List<ServerAccess.Linked>, size: TextSize, iconSize: IconSize) {
    val muted = LocalPalette.current.mutedForeground
    FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        servers.forEach { server ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Icon(server.icon.symbol, iconSize, color = muted)
                Text(if (server.own) "${server.name} (its server)" else server.name, size = size, color = muted, maxLines = 1)
            }
        }
    }
}

/** The same titles over servers under the New Bot sheet's Agent group, unboxed. */
@Composable
fun ServerAccessFooter(access: ServerAccess) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        AccessBlock(access.controlsTitle, access.controls)
        if (access.controlledBy.isNotEmpty()) AccessBlock(access.controlledByTitle, access.controlledBy)
    }
}

@Composable
private fun AccessBlock(title: String, servers: List<ServerAccess.Linked>) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(title, size = NOTE_TEXT, weight = FontWeight.Medium, color = LocalPalette.current.foreground)
        Servers(servers, NOTE_TEXT, IconSize.Sm)
    }
}
