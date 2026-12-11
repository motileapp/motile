package app.motile.composer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Interruption
import app.motile.core.Time
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.lined
import app.motile.usage.ResetMenu
import kotlinx.coroutines.delay

/** The lines of the strip's words, the first of which sits in the middle of its buttons. */
private const val INTERRUPTION_LINE = 16f

/**
 * Why the agent stopped before it finished, above the composer: the usage limit, with when the
 * thread goes on by itself and the account's resets to refill it now, or a restart of the server,
 * whose agent is continued from here.
 */
@Composable
fun InterruptionStrip(interruption: Interruption) {
    val store = LocalStore.current
    val palette = Theme.colors
    var now by remember { mutableDoubleStateOf(Time.now()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(30_000)
            now = Time.now()
        }
    }
    val line = scaled(INTERRUPTION_LINE).dp
    val thread = store.selectedThread
    val resets = thread?.takeIf { interruption is Interruption.Limit }?.let(store::resets)
        ?.takeIf { held -> held.options.any { it.usable || it.atLimit } }
    val margin = if (resets == null) ComposerStrip.ghostMargin else ComposerStrip.ghostMiddleMargin
    val button = @Composable { title: String, help: String, action: () -> Unit ->
        ActionButton(title, help = help, variant = ButtonVariant.Ghost, margin = margin, onClick = action)
    }
    val words = Theme.ui(TextSize.Xs).lined(INTERRUPTION_LINE)
    val title = @Composable {
        Text(interruption.title, style = Theme.ui(TextSize.Xs, FontWeight.Medium).lined(INTERRUPTION_LINE), color = palette.warning, maxLines = 1)
    }
    val detail = @Composable { oneLine: Boolean ->
        Text(interruption.detail(now), style = words, color = palette.mutedForeground, maxLines = if (oneLine) 1 else Int.MAX_VALUE)
    }
    val inset = (ComposerStrip.height - line) / 2
    val controls = @Composable {
        when {
            interruption is Interruption.Limit && interruption.resetsAt != null && interruption.resetsAt > now ->
                if (interruption.continues) {
                    button("Cancel", "Don't continue when the limit resets") { store.setContinues(false) }
                } else {
                    button("Continue at Reset", "Continue the agent once the limit resets") { store.setContinues(true) }
                }
            interruption is Interruption.Restart -> button("Continue", "Have the agent go on where it left off") { store.continueThread() }
        }
        if (thread != null && resets != null) ResetMenu(resets, ButtonVariant.Ghost, ComposerStrip.ghostMargin, thread = thread)
    }
    // The icon on the title's line, then what happens next beside the title or under it. Under it, it
    // wraps in whatever room the title leaves, so that only the title has to fit.
    val wordsOf = @Composable { modifier: Modifier, stacked: Boolean ->
        Row(modifier.semantics { contentDescription = "${interruption.title}. ${interruption.detail(now)}." }, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            Box(Modifier.height(line), contentAlignment = Alignment.Center) {
                Icon(interruption.symbol, iconSize(text = TextSize.Xs), color = palette.warning)
            }
            if (stacked) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { title(); WidthFree { detail(false) } }
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) { title(); detail(true) }
            }
        }
    }
    // The title and what happens next side by side; where they don't fit, one under the other; where
    // even the title doesn't fit beside the buttons, the buttons under them.
    FirstThatFits(
        Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top, height = null),
        {
            Row(verticalAlignment = Alignment.CenterVertically) {
                wordsOf(Modifier.padding(start = 14.dp, end = 8.dp).padding(vertical = inset), false)
                Spacer(Modifier.weight(1f))
                controls()
            }
        },
        {
            Row(verticalAlignment = Alignment.CenterVertically) {
                wordsOf(Modifier.weight(1f).padding(start = 14.dp, end = 8.dp).padding(vertical = inset), true)
                controls()
            }
        },
        {
            Column(horizontalAlignment = Alignment.End) {
                wordsOf(Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(top = inset), true)
                Row { controls() }
            }
        },
    )
}

/** Its content, which asks for no width of its own: it takes what the others leave it. */
@Composable
private fun WidthFree(content: @Composable () -> Unit) {
    Layout(content, measurePolicy = object : MeasurePolicy {
        override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
            val placeable = measurables.first().measure(constraints)
            return layout(placeable.width, placeable.height) { placeable.place(0, 0) }
        }

        override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurables: List<IntrinsicMeasurable>, height: Int) = 0

        override fun IntrinsicMeasureScope.minIntrinsicWidth(measurables: List<IntrinsicMeasurable>, height: Int) = 0
    })
}

/** The first of the views that fits the width it is given, as SwiftUI's `ViewThatFits`; the last when none does. */
@Composable
fun FirstThatFits(modifier: Modifier = Modifier, vararg options: @Composable () -> Unit) {
    Layout(contents = options.toList(), modifier = modifier) { measurables, constraints ->
        val fitting = measurables.indexOfFirst { group ->
            val measurable = group.firstOrNull() ?: return@indexOfFirst false
            measurable.maxIntrinsicWidth(Constraints.Infinity) <= constraints.maxWidth
        }
        val chosen = measurables[if (fitting >= 0) fitting else measurables.lastIndex].firstOrNull()
        val placeable = chosen?.measure(constraints.copy(minWidth = 0))
        layout(constraints.constrainWidth(placeable?.width ?: 0), placeable?.height ?: 0) { placeable?.place(0, 0) }
    }
}
