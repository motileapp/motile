package app.motile.panel

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.zIndex
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.selectedChat
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.ui.ActionButton
import app.motile.ui.GlassButton
import app.motile.ui.Text

/**
 * What the Mac has in the panel beside the thread: the changes in the folder the thread works in,
 * its files, the files opened from either, and the agents the thread started. On a phone it is
 * under the thread, which a swipe to the left slides aside, with a button back to the thread; on
 * a tablet, `beside` it, with its own buttons to cover the thread and to close.
 */
@Composable
fun PanelScreen(beside: Boolean) {
    val store = LocalStore.current
    val panel = store.rightPanel
    val tabs = panel.tabs
    val palette = LocalPalette.current
    val keyboardWithKeys = LocalConfiguration.current.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
    SideEffect { panel.keyboardWithKeys = keyboardWithKeys }
    DisposableEffect(Unit) { onDispose { panel.focusInside = false } }
    var contentTop by remember { mutableFloatStateOf(0f) }
    Column(
        Modifier
            .fillMaxSize()
            .onFocusChanged { panel.focusInside = it.hasFocus }
            .background(palette.background)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .keyboardTap { at -> at.y >= contentTop && store.terminals.keys != null && panel.tabs.active is PanelTab.Terminal },
    ) {
        if (!beside) {
            Box(Modifier.fillMaxWidth().height(52.dp), contentAlignment = Alignment.Center) {
                GlassButton(Symbol.ChevronLeft, "Back", onClick = { panel.isOpen = false }, modifier = Modifier.align(Alignment.CenterStart).padding(start = 12.dp))
                Text(
                    store.panelTarget?.name ?: "Files", Modifier.padding(horizontal = 64.dp), size = TextSize.Lg, weight = FontWeight.SemiBold,
                    color = palette.foreground, maxLines = 1,
                )
            }
        }
        // Over the line under it, where a chat's open tab has its underline.
        Row(Modifier.fillMaxWidth().height(PanelTabStrip.height).zIndex(1f), verticalAlignment = Alignment.CenterVertically) {
            if (store.selectedChat) ChatTabStrip(tabs, Modifier.weight(1f)) else PanelTabStrip(tabs, Modifier.weight(1f))
            if (beside) PaneButtons()
        }
        PanelLine()
        Box(
            Modifier
                .weight(1f)
                .onPlaced { contentTop = it.positionInParent().y }
                // A side chat goes on under the navigation bar, as the thread does.
                .then(if (tabs.active is PanelTab.SideChat) Modifier else Modifier.windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))),
        ) {
            PanelTabContent(tabs.active)
        }
    }
}

@Composable
private fun PaneButtons() {
    val panel = LocalStore.current.rightPanel
    val maximized = panel.isMaximized
    Row(Modifier.padding(end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        ActionButton(
            icon = if (maximized) Symbol.Minimize2 else Symbol.Maximize2,
            help = if (maximized) "Restore the right panel" else "Maximize the right panel",
            size = ControlSize.Large,
            disabled = !panel.canMaximize,
        ) { panel.toggleMaximized() }
        ActionButton(icon = Symbol.X, help = "Close the right panel", size = ControlSize.Large) { panel.isOpen = false }
    }
}

/** A tap anywhere puts the keyboard away and still reaches the views under it, unless it lands on a terminal that is typed in. */
private fun Modifier.keyboardTap(keeps: (Offset) -> Boolean): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        if (waitForUpOrCancellation(PointerEventPass.Initial) != null && !keeps(down.position)) Platform.endEditing()
    }
}
