package app.motile.settings

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.motile.core.LinksCanvas
import app.motile.core.LinksFrame
import app.motile.core.ServerIcon
import app.motile.platform.Symbol
import app.motile.theme.LocalPalette
import app.motile.theme.iconSize
import app.motile.ui.Icon
import app.motile.ui.LocalCloseModal
import app.motile.ui.SheetBar
import app.motile.ui.SheetBarButton

/** What a group can be shown with: its own icon, then every server's. */
private val groupIcons: List<Triple<String, String, Symbol>> =
    listOf(Triple("group", "Group", Symbol.Group)) + ServerIcon.entries.map { Triple(it.raw, it.label, it.symbol) }

/** Names a group the canvas asks about, as it is made and from its menu, and picks its icon. */
@Composable
fun EditGroupSheet(asked: LinksFrame.EditGroup, canvas: LinksCanvas) {
    val close = LocalCloseModal.current
    var name by remember(asked) { mutableStateOf(asked.name) }
    var icon by remember(asked) { mutableStateOf(asked.icon) }
    fun save() {
        canvas.command(asked.save(name, icon))
        close()
    }
    Column(Modifier.fillMaxSize()) {
        SheetBar(asked.title, trailing = { SheetBarButton("Save", onClick = ::save) })
        Box(Modifier.fillMaxWidth().weight(1f)) {
            SettingsList {
                group(header = "Name") {
                    row { SettingsField(asked.placeholder, name, { name = it }, onSubmit = ::save) }
                }
                group(header = "Icon", footer = "Shown on every device of your account.") {
                    for ((raw, label, symbol) in groupIcons) row {
                        SettingsPressRow({ icon = raw }) {
                            SettingsItem(label, null, picture = { SettingsTile(symbol) })
                            if (raw == icon) Icon(Symbol.Check, iconSize(text = ROW_TEXT), color = LocalPalette.current.foreground)
                        }
                    }
                }
            }
        }
    }
}
