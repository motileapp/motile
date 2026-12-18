package app.motile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.motile.composer.composerSurface
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.ShadowSize
import app.motile.transcript.TranscriptView
import kotlinx.coroutines.launch

/** A round button over rows with an arrow, which goes to their top or their end. It shows the spinner while it waits for the rows it goes to. */
@Composable
fun JumpButton(symbol: Symbol, label: String, modifier: Modifier, pending: Boolean = false, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    Box(
        modifier
            .size(TranscriptView.jumpButtonSide)
            .composerSurface(CircleShape, ShadowSize.Md)
            .background(if (pressed) palette.borderComposer else Color.Transparent, CircleShape)
            .semantics { contentDescription = label }
            .pressesAtOnce(interaction)
            .clickable(interaction, null, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        if (pending) Spinner(IconSize.Lg, color = palette.foreground) else Icon(symbol, IconSize.Lg, color = palette.foreground)
    }
}

/**
 * The ways to a list's top and bottom, over it. Its newest rows are at the top, so this is the transcript's turned over: the way to the
 * top shows once the list is a screen down, and the way to the bottom once it is three screens down, until the last screen. The rows
 * off screen are taken as tall as those on it.
 */
@Composable
fun BoxScope.ListJumpButtons(state: LazyListState) {
    val scope = rememberCoroutineScope()
    val jumps by remember(state) {
        derivedStateOf {
            val info = state.layoutInfo
            val visible = info.visibleItemsInfo
            val screen = info.viewportSize.height.toFloat()
            if (visible.isEmpty() || screen <= 0f) return@derivedStateOf false to false
            val first = visible.first()
            val last = visible.last()
            val row = visible.sumOf { it.size + info.mainAxisItemSpacing }.toFloat() / visible.size
            val above = first.index * row - first.offset
            val below = (info.totalItemsCount - last.index - 1) * row + last.offset + last.size - info.viewportEndOffset + info.afterContentPadding
            (above >= screen) to (above >= screen * 3 && below >= screen)
        }
    }
    val (top, bottom) = jumps
    if (top) {
        JumpButton(Symbol.ArrowUp, "Scroll to top", Modifier.align(Alignment.TopCenter).padding(top = TranscriptView.jumpButtonGap)) {
            scope.launch { state.scrollToItem(0) }
        }
    }
    if (bottom) {
        JumpButton(Symbol.ArrowDown, "Scroll to bottom", Modifier.align(Alignment.BottomCenter).padding(bottom = TranscriptView.jumpButtonGap)) {
            scope.launch { state.scrollToItem((state.layoutInfo.totalItemsCount - 1).coerceAtLeast(0)) }
        }
    }
}
