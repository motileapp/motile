package app.motile.transcript

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Server
import app.motile.core.ServerGroup
import app.motile.core.labelOf
import app.motile.core.members
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.LocalBarBack
import app.motile.settings.RowText
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsList
import app.motile.settings.SettingsRow
import app.motile.settings.SettingsTile
import app.motile.settings.offLabel
import app.motile.ui.ServerSymbol

/**
 * What a server group's chip opens, as a server's chip opens the server's sheet: its name with its icon, and each of its servers
 * with its icon and how it is, in the settings' grouped list.
 */
@Composable
fun ServerGroupSheet(group: ServerGroup) {
    val store = LocalStore.current
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Server Group Details") }
        SettingsList(fits = true) {
            group {
                row { DetailRow(Detail("Name", store.labelOf(group), Detail.Icon.Of(group.symbol))) }
            }
            group(header = "Servers") {
                for (server in store.members(group)) row {
                    SettingsRow {
                        Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { ServerSymbol(server, SettingsTile.symbolSize) }
                        RowText(server.shortName, Modifier.weight(1f), maxLines = 1)
                        RowText(server.groupLine, maxLines = 1)
                    }
                }
            }
        }
    }
}

/** How a group's sheet says the server is: its system while it answers, else why it doesn't. */
val Server.groupLine: String
    get() = when (state) {
        Server.State.Connected -> machine?.os?.takeIf { it.isNotEmpty() } ?: "Online"
        Server.State.Connecting -> "Connecting"
        Server.State.Disconnected -> "Offline"
        Server.State.Refused -> "Refused"
        Server.State.Off -> offLabel
        Server.State.ClientOutdated -> "App outdated"
        Server.State.ServerOutdated -> "Outdated"
    }
