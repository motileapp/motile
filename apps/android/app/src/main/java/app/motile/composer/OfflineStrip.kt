package app.motile.composer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.core.Server
import app.motile.core.Time
import app.motile.theme.IconSize
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.platform.scaled
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.lined

/** What a thread whose server is out of reach shows. */
const val OFFLINE_DETAIL = "This is the last known state."

/**
 * Above the composer of a thread whose agent was at work when its server went out of reach: what
 * the transcript shows is how the thread last was, not what it does now.
 */
@Composable
fun OfflineStrip(server: Server?) {
    val palette = Theme.colors
    val title = "${server?.shortName ?: "Its server"} is off"
    val detail = server?.offlineSince?.let { "This is the last known state, as of ${Time.stamp(it)}." } ?: OFFLINE_DETAIL
    Row(
        Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top, height = null)
            .padding(horizontal = 14.dp, vertical = 10.dp)
            .semantics { contentDescription = "$title. $detail" },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(Modifier.height(scaled(20f).dp), contentAlignment = Alignment.Center) { Icon(Symbol.Power, IconSize.Sm, color = palette.mutedForeground) }
        Column {
            Text(title, style = Theme.ui(TextSize.Sm, FontWeight.Medium).lined(20f), color = palette.foreground)
            Text(detail, style = Theme.ui(TextSize.Sm).lined(20f), color = palette.mutedForeground)
        }
    }
}
