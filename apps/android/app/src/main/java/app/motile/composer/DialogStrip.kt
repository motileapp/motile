package app.motile.composer

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.ThreadInfo
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.iconSize
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Text

/**
 * A system dialog open on the thread's server's screen, above the composer until it closes or the
 * user says it isn't the thread's: it may hold up a command of the agent's, and only someone at the
 * screen can answer it.
 */
@Composable
fun DialogStrip(thread: ThreadInfo) {
    val store = LocalStore.current
    val palette = Theme.colors
    val dialog = thread.dialogs.firstOrNull() ?: return
    val count = thread.dialogs.size
    val words = if (count == 1) "A dialog is open" else "$count dialogs are open"
    Row(Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top), verticalAlignment = Alignment.CenterVertically) {
        Icon(Symbol.AppWindow, iconSize(text = TextSize.Xs), Modifier.padding(start = 14.dp, end = 7.dp), color = palette.warning)
        Text(
            words, size = TextSize.Xs, weight = FontWeight.Medium, color = palette.warning, maxLines = 1,
            modifier = Modifier.weight(1f).padding(end = 8.dp).semantics { contentDescription = listOfNotNull(words, dialog.text).joinToString(". ") },
        )
        ActionButton("Ignore", help = "It isn't this thread's", variant = ButtonVariant.Ghost, margin = ComposerStrip.ghostMiddleMargin) {
            store.dismissDialogs(thread)
        }
        ActionButton(
            "Show", help = "Show it on the server's screen", variant = ButtonVariant.Ghost, tint = palette.warning, margin = ComposerStrip.ghostMargin,
        ) { store.openScreen(dialog, thread) }
    }
}
