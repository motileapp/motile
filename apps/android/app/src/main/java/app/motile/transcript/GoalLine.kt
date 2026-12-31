package app.motile.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.core.ThreadGoal
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.symbolSide
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.Text

/**
 * What the thread's agent works towards, at the end of its transcript: a line like a tool call's,
 * which opens onto the whole goal, with the button that clears it after it.
 */
@Composable
fun GoalLine(goal: ThreadGoal, open: Boolean, inset: Dp, modifier: Modifier = Modifier, onToggle: () -> Unit, onClear: () -> Unit) {
    val palette = LocalPalette.current
    val (symbol, tint) = when (goal.state) {
        ThreadGoal.State.Active -> Symbol.Target to palette.foreground
        ThreadGoal.State.Met -> Symbol.CircleCheck to palette.success
        ThreadGoal.State.Failed -> Symbol.TriangleAlert to palette.warning
    }
    val words = buildAnnotatedString {
        withStyle(SpanStyle(color = tint)) { append(goal.title) }
        append("  ${goal.text}")
    }
    val line = ToolRow.height - 2.dp
    val bleed = (line - 16.dp) / 2
    val symbolSize = iconSize(text = ToolRow.textSize)
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.height(ToolRow.height).padding(start = inset).offset(x = -bleed), verticalAlignment = Alignment.CenterVertically) {
            HighlightButton(
                onClick = onToggle,
                modifier = Modifier.weight(1f, fill = false).height(line).clearAndSetSemantics { contentDescription = "${goal.title}. ${goal.detail}" },
                radius = Radius.sm,
                contentAlignment = Alignment.CenterStart,
            ) {
                Row(Modifier.padding(horizontal = bleed).height(line), verticalAlignment = Alignment.CenterVertically) {
                    Icon(symbol, symbolSize, color = tint)
                    Text(words, Modifier.weight(1f, fill = false).padding(start = ToolRow.iconGap), size = ToolRow.textSize, color = palette.mutedForeground, maxLines = 1)
                    Icon(if (open) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Xs, Modifier.padding(start = 2.dp), color = palette.mutedStrongerForeground)
                }
            }
            RowButton(goal.action, goal.actionHelp, danger = goal.state == ThreadGoal.State.Active, onClick = onClear)
        }
        if (open) {
            val shape = RoundedCornerShape(Radius.md)
            Box(
                Modifier
                    .padding(start = inset + symbolSide(symbolSize) + ToolRow.iconGap, top = 3.dp, bottom = 9.dp)
                    .fillMaxWidth()
                    .background(palette.backgroundSecondary, shape)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                SelectionContainer { Text(goal.detail, size = TextSize.Sm, color = palette.mutedForeground) }
            }
        }
    }
}

/** Draws it [by] higher, over the room what is above it keeps, and takes that much less. */
fun Modifier.raised(by: Dp): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints)
    val up = by.roundToPx()
    layout(placeable.width, placeable.height - up) { placeable.place(0, -up) }
}
