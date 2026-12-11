package app.motile.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type

/** The row the arrow keys are on. An object, so that a key handler made in an earlier composition reads the row as it is now. */
class Highlight {
    var index by mutableIntStateOf(0)
}

/** The arrow keys of a keyboard move `highlighted` through the rows, round from either end. They read how many rows there are, `count`, as they are pressed. */
fun Modifier.steers(highlighted: Highlight, count: () -> Int): Modifier = onPreviewKeyEvent { event ->
    if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
    val step = when (event.key) {
        Key.DirectionDown -> 1
        Key.DirectionUp -> -1
        else -> return@onPreviewKeyEvent false
    }
    val rows = count()
    if (rows == 0) return@onPreviewKeyEvent false
    highlighted.index = (highlighted.index + step + rows) % rows
    true
}
