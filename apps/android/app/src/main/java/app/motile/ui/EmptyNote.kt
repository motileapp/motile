package app.motile.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize

/** The line in place of a list that has nothing to show. */
@Composable
fun EmptyNote(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 28.dp),
        size = TextSize.Sm,
        color = LocalPalette.current.mutedStrongerForeground,
        align = TextAlign.Center,
    )
}
