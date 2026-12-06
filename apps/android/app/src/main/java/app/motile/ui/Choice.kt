package app.motile.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.unit.dp
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.symbolSide

/**
 * One of a short list a press on a control offers. The list is built only then and lives only while
 * it is open: a sheet from the bottom, as iOS's action sheet.
 */
data class Choice(val title: String, val symbol: Symbol? = null, val chosen: Boolean = false, val run: () -> Unit)

private val choiceText = TextSize.Lg
private val choiceSymbol = iconSize(text = choiceText)

/**
 * Shows `offered` while it isn't empty; picking one, or closing the sheet, calls `onDismiss`. It
 * takes the keys, which a navigator steers, starting on the one chosen.
 */
@Composable
fun Choices(offered: List<Choice>, onDismiss: () -> Unit) {
    Modal(shown = offered.isNotEmpty(), onDismiss = onDismiss) {
        val symbols = offered.any { it.symbol != null }
        val keyboard = keyboardDriven()
        val items = offered.map { NavItem(it.title) }
        val keys = remember(offered) {
            MenuKeys().apply { navigator.open(items, offered.indexOfFirst { it.chosen }.takeIf { it >= 0 }, keyboard) }
        }
        val focus = remember { FocusRequester() }
        LaunchedEffect(focus) { focus.requestFocus() }
        val pick = { choice: Choice ->
            onDismiss()
            choice.run()
        }
        Column(
            Modifier
                .onPreviewKeyEvent { event ->
                    when (val outcome = keys.press(event, items)) {
                        NavOutcome.Moved -> Unit
                        is NavOutcome.Activate -> pick(offered[outcome.index])
                        NavOutcome.Close -> onDismiss()
                        else -> return@onPreviewKeyEvent false
                    }
                    true
                }
                .focusRequester(focus)
                .focusable()
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .padding(horizontal = 8.dp, vertical = 8.dp),
        ) {
            offered.forEachIndexed { index, choice ->
                HighlightButton(
                    onClick = { pick(choice) },
                    modifier = Modifier.navRow(keys, index, items).fillMaxWidth(),
                    radius = app.motile.theme.Radius.md,
                    lit = keys.navigator.isHighlighted(index),
                    hovered = false,
                ) {
                    CompositionLocalProvider(LocalForeground provides LocalPalette.current.foreground) {
                        Row(
                            Modifier.heightIn(min = pressable(32f)).padding(horizontal = 12.dp),
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            if (symbols) {
                                Box(Modifier.size(symbolSide(choiceSymbol)), contentAlignment = Alignment.Center) {
                                    if (choice.symbol != null) Icon(choice.symbol, choiceSymbol)
                                }
                            }
                            Text(choice.title, Modifier.weight(1f), size = choiceText, maxLines = 2)
                            Icon(Symbol.Check, choiceSymbol, Modifier.alpha(if (choice.chosen) 1f else 0f), color = LocalPalette.current.primary)
                        }
                    }
                }
            }
        }
    }
}
