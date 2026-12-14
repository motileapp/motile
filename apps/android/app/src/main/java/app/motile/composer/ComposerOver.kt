package app.motile.composer

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

private enum class ComposerSlot { Composer, Content }

/**
 * `content` under `composer`, which lies over its bottom and stays `top` clear of its top. The composer is measured
 * first, so `content` leaves room for the height the composer is drawn at in the same frame, never the last frame's.
 */
@Composable
fun ComposerOver(
    composer: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    top: Dp = 0.dp,
    content: @Composable (composerHeight: Dp) -> Unit,
) {
    SubcomposeLayout(modifier) { constraints ->
        val room = (constraints.maxHeight - top.roundToPx()).coerceAtLeast(0)
        val bars = subcompose(ComposerSlot.Composer, composer).map { it.measure(constraints.copy(minHeight = 0, maxHeight = room)) }
        val composerHeight = (bars.maxOfOrNull { it.height } ?: 0).toDp()
        val under = subcompose(ComposerSlot.Content) { content(composerHeight) }.map { it.measure(constraints) }
        layout(constraints.maxWidth, constraints.maxHeight) {
            under.forEach { it.place(0, 0) }
            bars.forEach { it.place(0, constraints.maxHeight - it.height) }
        }
    }
}
