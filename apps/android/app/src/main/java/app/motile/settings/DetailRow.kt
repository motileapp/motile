package app.motile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import app.motile.core.Agent
import app.motile.core.Project
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Theme
import app.motile.ui.AgentIcon
import app.motile.ui.Icon
import app.motile.ui.ProjectIcon
import app.motile.ui.Text
import app.motile.ui.pressable
import kotlin.math.ceil

/**
 * A fact a details sheet says: its name, then its value with the icon its card gives it, in the list's value colour unless its tone
 * asks to be seen. A long value goes on to more lines rather than being cut.
 */
class Detail(val title: String, val value: String, val icon: Icon, val tone: Color? = null) {
    sealed interface Icon {
        class Of(val symbol: Symbol, val tint: Color? = null) : Icon
        class AgentOf(val agent: Agent) : Icon
        class ProjectOf(val project: Project?) : Icon
    }
}

/** A detail's row, as tall around its lines as a row of one line is, its value at the end and only as wide as its longest line. */
@Composable
fun DetailRow(detail: Detail) {
    val color = detail.tone ?: LocalPalette.current.mutedForeground
    val measurer = rememberTextMeasurer()
    val linePx = remember(measurer) { measurer.measure("M", Theme.ui(ROW_TEXT)).size.height }
    val line = with(LocalDensity.current) { linePx.toDp() }
    val inset = ((pressable(ROW_HEIGHT) - rowInset * 2 - line) / 2).coerceAtLeast(0.dp)
    val longest = remember { LongestLine() }
    SettingsRow {
        Row(Modifier.weight(1f).padding(vertical = inset), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            RowTitle(detail.title, maxLines = 1)
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End)) {
                Box(Modifier.height(line), contentAlignment = Alignment.Center) {
                    when (val icon = detail.icon) {
                        is Detail.Icon.Of -> Icon(icon.symbol, IconSize.Md, color = icon.tint ?: color)
                        is Detail.Icon.AgentOf -> AgentIcon(icon.agent, size = IconSize.Md)
                        is Detail.Icon.ProjectOf -> ProjectIcon(icon.project, size = IconSize.Md)
                    }
                }
                Text(
                    detail.value,
                    Modifier.weight(1f, fill = false).layout { measurable, constraints ->
                        val placeable = measurable.measure(constraints)
                        val width = ceil(longest.width).toInt().coerceIn(constraints.minWidth, placeable.width)
                        layout(width, placeable.height) { placeable.placeRelative(width - placeable.width, 0) }
                    },
                    color = color,
                    align = TextAlign.End,
                    style = Theme.ui(ROW_TEXT).copy(lineBreak = LineBreak.Paragraph.copy(strategy = LineBreak.Strategy.Balanced)),
                    onTextLayout = { layout -> longest.width = (0 until layout.lineCount).maxOf { layout.getLineRight(it) - layout.getLineLeft(it) } },
                )
            }
        }
    }
}

/** The width of a value's longest line, which its text tells as it is laid out, so that the value is no wider than it. */
private class LongestLine {
    var width = 0f
}
