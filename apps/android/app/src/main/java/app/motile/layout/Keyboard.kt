package app.motile.layout

import android.view.KeyEvent as AndroidKeyEvent
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import app.motile.core.AppStore
import app.motile.core.ComposerScope
import app.motile.core.closeFind
import app.motile.core.panelCommands
import app.motile.core.perform
import app.motile.core.shortcutContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

/** What has the keys, for the shortcuts' conditions: the composer sets the first, any other field the second. */
object KeyboardFocus {
    var composer by mutableStateOf(false)
    var editable by mutableStateOf(false)
    /** The composer that last had the keys, which the dictation shortcut dictates into. */
    var composerScope: ComposerScope = ComposerScope.Main
}

/** The key that started dictation, whose release a hold waits for. */
private var dictationKey: Key? = null

/**
 * The keyboard's inset. Compose's stops following the keyboard, until the app restarts, when the
 * end of an animation of it never comes. Where the keyboard goes is still kept, so once the two
 * have parted for longer than the keyboard takes to move, it is that.
 */
val WindowInsets.Companion.keyboard: WindowInsets
    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    get() {
        val ime = WindowInsets.ime
        val target = WindowInsets.imeAnimationTarget
        val density = LocalDensity.current
        var stuck by remember { mutableStateOf(false) }
        LaunchedEffect(ime, target, density) {
            snapshotFlow { ime.getBottom(density) to target.getBottom(density) }.collectLatest { (now, goal) ->
                stuck = false
                if (now == goal) return@collectLatest
                delay(KEYBOARD_SETTLES)
                stuck = true
            }
        }
        return if (stuck) target else ime
    }

/** `imePadding()`, on the keyboard's inset that can't stick. */
@Composable
fun Modifier.keyboardPadding(): Modifier = windowInsetsPadding(WindowInsets.keyboard)

/** Longer than the keyboard takes to come up or go away, in milliseconds. */
private const val KEYBOARD_SETTLES = 600L

/**
 * Runs the core's keybindings from a keyboard with keys, ahead of the focused view, as an iPad's
 * menus do. A plain key goes to what is focused unless no field has the keys.
 */
/** The window lost the keys while the dictation shortcut was held, which hides its letting go: it stops without sending. */
fun AppStore.dropHeldShortcut() {
    if (dictationKey == null) return
    dictationKey = null
    dictation.shortcutReleased(focusLost = true)
}

fun AppStore.handleShortcut(event: KeyEvent): Boolean {
    if (event.type == KeyEventType.KeyUp && event.key == dictationKey) {
        dictationKey = null
        dictation.shortcutReleased()
        return true
    }
    if (event.type != KeyEventType.KeyDown) return false
    if (event.key in cancelsHeld && dictationKey != null && dictation.shortcutCancelled()) {
        dictationKey = null
        return true
    }
    val codeFind = codeFindWithKeys?.takeIf { it.shown }
    if (event.key == Key.Escape && codeFind != null) {
        codeFind.close()
        return true
    }
    if (event.key == Key.Escape && find.active) {
        closeFind()
        return true
    }
    val modified = event.isCtrlPressed || event.isMetaPressed || event.isAltPressed
    val typing = KeyboardFocus.composer || KeyboardFocus.editable
    if (!modified && typing && event.key != Key.Escape && functionKey(event.key) == null) return false
    val names = keyNames(event)
    if (names.isEmpty()) return false
    val context = shortcutContext(KeyboardFocus.composer, KeyboardFocus.editable)
    val command = shortcuts.command(
        names, command = event.isMetaPressed, control = event.isCtrlPressed, option = event.isAltPressed, shift = event.isShiftPressed, context = context,
    ) ?: return false
    if (command == "dictation.toggle" || command == "dictation.send") return dictationPressed(event, sends = command == "dictation.send")
    return perform(command)
}

/** The command panel takes its own keys, but those of the commands that open its pages. */
fun AppStore.handlePanelShortcut(event: KeyEvent): Boolean {
    if (event.type != KeyEventType.KeyDown) return false
    val names = keyNames(event)
    if (names.isEmpty()) return false
    val context = shortcutContext(KeyboardFocus.composer, KeyboardFocus.editable)
    val command = shortcuts.command(
        names, command = event.isMetaPressed, control = event.isCtrlPressed, option = event.isAltPressed, shift = event.isShiftPressed, context = context,
    ) ?: return false
    if (command !in panelCommands) return false
    return perform(command)
}

/** A dictation shortcut went down, in the composer that last had the keys; held, its release may stop it, and `sends` sends it. */
private fun AppStore.dictationPressed(event: KeyEvent, sends: Boolean): Boolean {
    if (event.nativeKeyEvent.repeatCount > 0) return true
    if (!dictation.available && !dictation.busy) return false
    dictationKey = event.key
    dictation.shortcutPressed(KeyboardFocus.composerScope, sends)
    return true
}

/** Esc, Backspace and Delete, which drop a dictation while its shortcut is held. */
private val cancelsHeld = setOf(Key.Escape, Key.Backspace, Key.Delete)

private val functionKeys = listOf(Key.F1, Key.F2, Key.F3, Key.F4, Key.F5, Key.F6, Key.F7, Key.F8, Key.F9, Key.F10, Key.F11, Key.F12)

/** `f1` to `f12`, for those keys. */
private fun functionKey(key: Key): String? = functionKeys.indexOf(key).takeIf { it >= 0 }?.let { "f${it + 1}" }

/** The names the pressed key goes by, as keybindings.json writes them. */
private fun keyNames(event: KeyEvent): Set<String> {
    val special = when (event.key) {
        Key.Enter, Key.NumPadEnter -> "enter"
        Key.Tab -> "tab"
        Key.Spacebar -> "space"
        Key.Escape -> "escape"
        Key.Backspace -> "backspace"
        Key.Delete -> "delete"
        Key.DirectionUp -> "arrowup"
        Key.DirectionDown -> "arrowdown"
        Key.DirectionLeft -> "arrowleft"
        Key.DirectionRight -> "arrowright"
        Key.MoveHome -> "home"
        Key.MoveEnd -> "end"
        Key.PageUp -> "pageup"
        Key.PageDown -> "pagedown"
        else -> functionKey(event.key)
    }
    if (special != null) return setOf(special)
    val native = event.nativeKeyEvent
    val plain = native.getUnicodeChar(0)
    val shifted = native.getUnicodeChar(AndroidKeyEvent.META_SHIFT_ON)
    return listOf(plain, shifted).filter { it > 0 }.map { it.toChar().lowercase() }.toSet()
}
