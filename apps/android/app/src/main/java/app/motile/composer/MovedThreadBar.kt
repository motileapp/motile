package app.motile.composer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.MovedThread
import app.motile.core.ServerIcon
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalSurface
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Text

/** In place of the composer of a thread that moved on to another server: where it went on, and the way there. */
@Composable
fun MovedThreadBar(moved: MovedThread, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    CompositionLocalProvider(LocalSurface provides Surface.Background) {
        Column(
            modifier
                .widthIn(max = Theme.composerWidth)
                .fillMaxWidth()
                .composerSurface(RoundedCornerShape(ComposerView.radius), ShadowSize.Md),
        ) {
            Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Symbol.ArrowRightLeft, IconSize.Sm, color = palette.process)
                    Text("Moved to", weight = FontWeight.Medium, color = palette.process, maxLines = 1)
                    ServerNameChip(moved.server, store.server(moved.serverID)?.icon ?: ServerIcon.Server, palette.process)
                }
                Text("Open it on ${moved.server} to keep going.", color = palette.mutedForeground)
            }
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.End) {
                ActionButton(
                    "Open on ${moved.server}", help = "Open the thread where it went on", variant = ButtonVariant.Primary, round = true,
                    margin = ComposerView.margin(leading = 4.dp, trailing = ComposerView.edge),
                ) { store.openThreadOn(moved.serverID, moved.threadID) }
            }
        }
    }
}
