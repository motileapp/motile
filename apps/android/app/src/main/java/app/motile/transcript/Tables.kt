package app.motile.transcript

import androidx.compose.foundation.horizontalScroll
import app.motile.ui.fadesHiddenSides
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import app.motile.core.FoundMarks
import app.motile.core.within
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.Platform.scale
import app.motile.platform.scaled
import app.motile.theme.LocalPalette
import app.motile.ui.ContextMenuArea
import app.motile.ui.LONGEST_SIDE
import app.motile.ui.proseStyle
import app.motile.ui.total

/**
 * A table of a reply: its columns share the width it has without breaking a word, as wide as their widest cell when they all fit.
 * When even their widest words don't, it scrolls sideways, fading at a side with more past it. Held, it offers to copy it.
 */
@Composable
fun TableView(
    table: TableBlock, modifier: Modifier = Modifier, marks: FoundMarks? = null, written: (Int) -> Int = { it }, onCurrent: ((Rect, Rect) -> Unit)? = null,
) {
    val palette = LocalPalette.current
    /** Where each row ends, for the lines under them, as the last layout placed them. */
    val rowEnds = remember(table) { mutableListOf<Int>() }
    val style = proseStyle.copy(lineHeight = (13f * scale * 1.2f + 3).sp)
    val room = remember { TableRoom() }
    val scroll = rememberScrollState()
    ContextMenuArea(items = { item("Copy Table", Symbol.Copy) { Platform.copy(table.words) } }, modifier = modifier) {
        Box(Modifier.tellsTableRoom(room).fadesHiddenSides(scroll).horizontalScroll(scroll)) {
            Layout(
                content = {
                    table.cells.forEachIndexed { rowIndex, row ->
                        row.forEachIndexed { column, cell ->
                            val align = when (table.aligns.getOrElse(column) { 0 }) {
                                1 -> TextAlign.Center
                                2 -> if (style.textAlign == TextAlign.Left) TextAlign.Right else TextAlign.Left
                                else -> style.textAlign
                            }
                            val start = table.starts.getOrNull(rowIndex)?.getOrNull(column)
                            val found = if (start == null) emptyList() else marks.within(start, cell.length)
                            val sent = start?.let { from -> { at: Int -> written(from + at) } }
                            MarkedText(cell, style.copy(textAlign = align), found = found, onCurrent = onCurrent, sent = sent)
                        }
                    }
                },
                modifier = Modifier.drawBehind {
                    for (end in rowEnds) drawRect(palette.border, Offset(0f, end - 1.dp.toPx()), Size(size.width, 1.dp.toPx()))
                },
            ) { measurables, constraints ->
                val columns = table.cells.maxOfOrNull { it.size } ?: 0
                val side = TableView.sidePadding.roundToPx()
                val rowPadding = TableView.rowPadding.roundToPx()
                val line = 1.dp.roundToPx()
                val narrowest = TableView.minColumn.roundToPx().toFloat()
                val least = FloatArray(columns) { narrowest }
                val most = FloatArray(columns) { narrowest }
                var index = 0
                for (row in table.cells) {
                    row.forEachIndexed { column, _ ->
                        val cell = measurables[index++]
                        val word = cell.minIntrinsicWidth(Constraints.Infinity) + 2 * side + line
                        least[column] = maxOf(least[column], word.toFloat())
                        most[column] = maxOf(most[column], least[column], (cell.maxIntrinsicWidth(Constraints.Infinity) + 2 * side + line).toFloat())
                    }
                }
                val cap = (scaled(240f).dp.roundToPx() + 2 * side).toFloat()
                val widths = TableColumns.widths(least, most, room.shown, List(columns) { cap }, stretches = false)
                index = 0
                val placed = table.cells.map { row ->
                    row.mapIndexed { column, _ ->
                        measurables[index++].measure(Constraints.fixedWidth((widths[column] - 2 * side).coerceIn(0, LONGEST_SIDE)))
                    }
                }
                val heights = placed.map { row -> (row.maxOfOrNull { it.height } ?: 0) + 2 * rowPadding + line }
                rowEnds.clear()
                heights.runningReduce(Int::plus).forEach { rowEnds += it }
                layout(widths.toList().total(), heights.total().coerceAtMost(constraints.maxHeight)) {
                    var y = 0
                    placed.forEachIndexed { row, cells ->
                        var x = 0
                        cells.forEachIndexed { column, cell ->
                            cell.place(x + side, y + rowPadding)
                            x += widths[column]
                        }
                        y += heights[row]
                    }
                }
            }
        }
    }
}

object TableView {
    val sidePadding = 10.dp
    val rowPadding = 7.dp
    val minColumn = 44.dp
}
