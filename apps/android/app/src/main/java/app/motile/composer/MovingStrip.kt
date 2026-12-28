package app.motile.composer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.MovingThread
import app.motile.core.ThreadInfo
import app.motile.platform.Symbol
import app.motile.theme.LocalForeground
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.iconSize
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Spinner
import app.motile.ui.Text

/**
 * Where the thread is about to go on, above the composer from when the user lets it move until it is
 * there: it waits for the turn to end, which the user needn't wait for, then it is on its way.
 */
@Composable
fun MovingStrip(thread: ThreadInfo, moving: MovingThread) {
    val store = LocalStore.current
    val palette = Theme.colors
    val symbol = iconSize(text = TextSize.Xs)
    val words = @Composable { modifier: Modifier ->
        CompositionLocalProvider(LocalForeground provides palette.process) {
            Row(
                modifier.height(ComposerStrip.height).padding(horizontal = 14.dp),
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (moving.underWay) Spinner(symbol) else Icon(Symbol.ArrowRightLeft, symbol)
                Text(moving.label, size = TextSize.Xs, weight = FontWeight.Medium, color = palette.process, maxLines = 1)
            }
        }
    }
    val buttons = @Composable {
        if (!moving.underWay) {
            ActionButton("Keep Here", help = "Don't move the thread", variant = ButtonVariant.Ghost, margin = ComposerStrip.ghostMiddleMargin) {
                store.keepHere(thread)
            }
            ActionButton(
                "Move Now", help = "Stop the turn and move", variant = ButtonVariant.Ghost, tint = palette.process, margin = ComposerStrip.ghostMargin,
            ) { store.stop(thread.id) }
        }
    }
    // Where the words don't fit beside the buttons, the buttons go under them.
    FirstThatFits(
        Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top, height = null),
        {
            Row(verticalAlignment = Alignment.CenterVertically) {
                words(Modifier)
                Spacer(Modifier.weight(1f))
                buttons()
            }
        },
        {
            Column(horizontalAlignment = Alignment.End) {
                words(Modifier.fillMaxWidth())
                Row { buttons() }
            }
        },
    )
}
