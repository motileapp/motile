package app.motile.sidebar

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
import app.motile.core.GroupInfo
import app.motile.platform.Symbol
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.LocalBarBack
import app.motile.settings.RowText
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsList
import app.motile.settings.SettingsRow
import app.motile.settings.SettingsTile
import app.motile.theme.LocalPalette
import app.motile.ui.BotFace
import app.motile.ui.Icon

/** Said of a group chat with fewer than two bots left. */
const val GROUP_CLOSED_NOTE = "Fewer than two bots are left, so it can only be read."

/**
 * What a group chat's Details open from its menu: what its card says beside its row where a pointer rests on it, its whole title
 * with its faces, its server, its bots in the order they answer, and whether it can only be read, in the settings' grouped list.
 */
@Composable
fun GroupDetailsSheet(group: GroupInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Group Chat Details") }
        SettingsList(fits = true) {
            group {
                row { DetailRow(Detail("Name", group.title, Detail.Icon.GroupOf(group.faces))) }
                store.server(group.serverID)?.let { server ->
                    row { DetailRow(Detail("Server", server.shortName, Detail.Icon.Of(server.icon.symbol))) }
                }
            }
            group(header = "Bots") {
                for (face in group.faces) row {
                    SettingsRow {
                        Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { BotFace(face.drawing, face.color, SettingsTile.symbolSize) }
                        RowText(face.name, maxLines = 1)
                    }
                }
                if (group.closed) row {
                    SettingsRow {
                        Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { Icon(Symbol.Lock, SettingsTile.symbolSize, color = palette.foreground) }
                        RowText(GROUP_CLOSED_NOTE)
                    }
                }
            }
        }
    }
}
