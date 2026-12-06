package app.motile.ui

import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalInputModeManager

/** A dropdown's navigator, and how often its keys moved the light, which scrolls the lit row into sight. */
@Stable
class MenuKeys {
    val navigator = Navigator()
    var moves by mutableIntStateOf(0)
        private set

    /** What the navigator does with a key pressed down; null for one let up, or held with Ctrl, Alt or Meta. */
    fun press(event: KeyEvent, items: List<NavItem>, mode: NavMode = NavMode.Menu): NavOutcome? {
        if (event.type != KeyEventType.KeyDown) return null
        val key = navKey(event) ?: return null
        val outcome = navigator.key(key, items, mode)
        if (outcome == NavOutcome.Moved) moves++
        return outcome
    }
}

@Composable
fun rememberMenuKeys(): MenuKeys = remember { MenuKeys() }

/** Whether the keyboard has been driving the window, as when Enter on a focused button opens a dropdown. */
@Composable
fun keyboardDriven(): Boolean = LocalInputModeManager.current.inputMode == InputMode.Keyboard

/** The key of a hardware keyboard as the navigator takes it. One held with Ctrl, Alt or Meta is a shortcut's. */
fun navKey(event: KeyEvent): NavKey? {
    if (event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) return null
    return when (event.key) {
        Key.DirectionUp -> NavKey.Up
        Key.DirectionDown -> NavKey.Down
        Key.MoveHome, Key.PageUp -> NavKey.Home
        Key.MoveEnd, Key.PageDown -> NavKey.End
        Key.Enter, Key.NumPadEnter, Key.DirectionCenter -> NavKey.Enter
        Key.Spacebar -> NavKey.Space
        Key.Escape -> NavKey.Escape
        Key.Tab -> NavKey.Tab
        Key.DirectionLeft -> NavKey.Left
        Key.DirectionRight -> NavKey.Right
        else -> {
            val code = event.utf16CodePoint
            if (code <= 0 || Character.isISOControl(code)) return null
            String(Character.toChars(code)).takeIf { it.isNotBlank() }?.let(NavKey::Char)
        }
    }
}

/**
 * Row `index` of a dropdown's `items`: the pointer over it lights it and leaving it lets go, as the
 * keys do, so the two share one light. It scrolls into sight when the keys move the light onto it.
 */
@Composable
fun Modifier.navRow(keys: MenuKeys, index: Int, items: List<NavItem>): Modifier {
    val requester = remember { BringIntoViewRequester() }
    val rows by rememberUpdatedState(items)
    val moves = keys.moves
    LaunchedEffect(moves) {
        if (moves > 0 && keys.navigator.isHighlighted(index)) requester.bringIntoView()
    }
    return bringIntoViewRequester(requester).pointerInput(keys, index) {
        awaitPointerEventScope {
            while (true) {
                val event = awaitPointerEvent()
                if (event.changes.any { it.type == PointerType.Touch }) continue
                when (event.type) {
                    PointerEventType.Enter, PointerEventType.Move -> keys.navigator.hover(index, rows)
                    PointerEventType.Exit -> keys.navigator.leave(index)
                }
            }
        }
    }
}
