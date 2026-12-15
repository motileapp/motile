package app.motile.panel

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.symbolSide
import app.motile.ui.Icon
import app.motile.ui.Text

/** A line under a panel row's title. */
data class PanelItemLine(val text: String, val color: Color? = null)

/** A row of a bot's memory, pages and routines: its icon beside its title, and its lines under the title, all placed alike in each. */
@Composable
fun PanelItemRow(
    icon: Symbol,
    title: String,
    lines: List<PanelItemLine>,
    iconColor: Color? = null,
    titleColor: Color? = null,
    maxLines: Int = 1,
    trailing: (@Composable () -> Unit)? = null,
) {
    val palette = LocalPalette.current
    val iconSide = symbolSide(IconSize.Md)
    val iconGap = 10.dp
    val lineGap = (Platform.scale * 6).dp
    Column(Modifier.fillMaxWidth().padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(lineGap)) {
        Row(horizontalArrangement = Arrangement.spacedBy(iconGap), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.width(iconSide), contentAlignment = Alignment.Center) { Icon(icon, IconSize.Md, color = iconColor ?: palette.foreground) }
            Text(title, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = titleColor ?: palette.foreground, maxLines = 1)
            if (trailing != null) Box(Modifier.onLineWithoutHeight()) { trailing() }
        }
        Column(Modifier.padding(start = iconSide + iconGap), verticalArrangement = Arrangement.spacedBy(lineGap)) {
            lines.forEach { Text(it.text, size = TextSize.Xs, color = it.color ?: palette.mutedForeground, maxLines = maxLines) }
        }
    }
}

/** Centred on the line it is in without making it taller. */
private fun Modifier.onLineWithoutHeight(): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    layout(placeable.width, 0) { placeable.place(0, -placeable.height / 2) }
}
