package app.motile.sidebar

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.UpdateByHand
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.ui.CommandBox
import app.motile.ui.SheetBar
import app.motile.ui.Text

/** The command that updates a server that can't install an update itself, to run on its machine. */
@Composable
fun UpdateByHandSheet(request: UpdateByHand) {
    val store = LocalStore.current
    Column(Modifier.fillMaxWidth().navigationBarsPadding()) {
        SheetBar("Update ${store.server(request.serverID)?.shortName ?: "Your Server"}")
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(request.message, size = TextSize.Sm, color = LocalPalette.current.mutedForeground)
            CommandBox(request.install.command, Modifier.fillMaxWidth(), spans = request.install.spans)
        }
    }
}
