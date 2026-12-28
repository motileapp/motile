package app.motile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import app.motile.core.Agent
import app.motile.core.BotInfo
import app.motile.core.GroupFace
import app.motile.core.Project
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import app.motile.ui.AgentIcon
import app.motile.ui.BotFace
import app.motile.ui.GroupFaces
import app.motile.ui.Icon
import app.motile.ui.ProjectIcon
import app.motile.ui.Text
import app.motile.ui.pressable
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * A fact a details sheet says: its name, then its value with the icon its card gives it, if any. A long value goes on to
 * more lines rather than being cut, and under its name if it [isProse].
 */
class Detail(val title: String, val value: String, val icon: Icon? = null, val tone: Color? = null, val isProse: Boolean = false) {
    sealed interface Icon {
        class Of(val symbol: Symbol, val tint: Color? = null) : Icon
        class AgentOf(val agent: Agent) : Icon
        class ProjectOf(val project: Project?) : Icon
        class BotOf(val bot: BotInfo) : Icon
        class GroupOf(val faces: List<GroupFace>) : Icon
    }
}

/** A detail's row, as tall around its lines as a row of one line is. Prose goes under its name once it doesn't fit beside it. */
@Composable
fun DetailRow(detail: Detail) {
    val measurer = rememberTextMeasurer()
    val style = Theme.ui(ROW_TEXT)
    val density = LocalDensity.current
    val line = with(density) { remember(measurer, style) { measurer.measure("M", style).size.height }.toDp() }
    val inset = ((pressable(ROW_HEIGHT) - rowInset * 2 - line) / 2).coerceAtLeast(0.dp)
    SettingsRow {
        if (!detail.isProse) {
            DetailBeside(detail, line, Modifier.weight(1f).padding(vertical = inset))
            return@SettingsRow
        }
        val words = with(density) {
            remember(measurer, style, detail.title, detail.value) {
                measurer.measure(detail.title, style).size.width + measurer.measure(detail.value, style).size.width
            }.toDp()
        }
        BoxWithConstraints(Modifier.weight(1f).padding(vertical = inset)) {
            if (words + valueGap + symbolSide(IconSize.Md) + iconGap <= maxWidth) {
                DetailBeside(detail, line, Modifier.fillMaxWidth())
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(lineGap)) {
                    RowTitle(detail.title, maxLines = 1)
                    RowText(detail.value, color = detail.color)
                }
            }
        }
    }
}

private val valueGap = 16.dp
private val iconGap = 6.dp
private val lineGap = 4.dp

private val Detail.color: Color @Composable get() = tone ?: LocalPalette.current.foreground

/** Its value at the end, only as wide as its longest line, with its icon right before the first line's words. */
@Composable
private fun DetailBeside(detail: Detail, line: Dp, modifier: Modifier) {
    val color = detail.color
    val lines = remember { ValueLines() }
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(valueGap)) {
        RowTitle(detail.title, maxLines = 1)
        Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(iconGap, Alignment.End)) {
            detail.icon?.let { icon ->
                Box(Modifier.height(line).offset { IntOffset(lines.firstIndent.roundToInt(), 0) }, contentAlignment = Alignment.Center) {
                    when (icon) {
                        is Detail.Icon.Of -> Icon(icon.symbol, IconSize.Md, color = icon.tint ?: color)
                        is Detail.Icon.AgentOf -> AgentIcon(icon.agent, size = IconSize.Md)
                        is Detail.Icon.ProjectOf -> ProjectIcon(icon.project, size = IconSize.Md)
                        is Detail.Icon.BotOf -> BotFace(icon.bot, IconSize.Lg, moving = true)
                        is Detail.Icon.GroupOf -> GroupFaces(icon.faces, IconSize.Lg)
                    }
                }
            }
            Text(
                detail.value,
                Modifier.weight(1f, fill = false).layout { measurable, constraints ->
                    val placeable = measurable.measure(constraints)
                    val width = ceil(lines.longest).toInt().coerceIn(constraints.minWidth, placeable.width)
                    layout(width, placeable.height) { placeable.placeRelative(width - placeable.width, 0) }
                },
                color = color,
                align = TextAlign.End,
                style = Theme.ui(ROW_TEXT).copy(lineBreak = LineBreak.Paragraph.copy(strategy = LineBreak.Strategy.Balanced)),
                onTextLayout = lines::read,
            )
        }
    }
}

/** How a value's lines lie, which its text tells as it is laid out: how wide the longest is, and how much further in the first starts. */
private class ValueLines {
    var longest = 0f
        private set
    var firstIndent by mutableFloatStateOf(0f)
        private set

    fun read(layout: TextLayoutResult) {
        val widths = (0 until layout.lineCount).map { layout.getLineRight(it) - layout.getLineLeft(it) }
        longest = widths.max()
        firstIndent = longest - widths.first()
    }
}
