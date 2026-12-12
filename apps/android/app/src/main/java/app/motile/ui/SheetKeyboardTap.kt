package app.motile.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import app.motile.layout.KeyboardFocus

/** Whether the touch going on in a sheet started on a field, which its fields say as it starts. */
class SheetTouch {
    var onField = false
}

private val LocalSheetTouch = staticCompositionLocalOf<SheetTouch?> { null }

/**
 * A sheet's content, whose taps put the keyboard away and take the focus from the field that has
 * it, as anywhere but on a field. What is tapped still takes the tap, and a tap on another field
 * moves the keyboard to it. A field is what is marked `keepsKeyboard`: the whole of a field's fill,
 * with its clear button. A drag, a scroll, a long press or a second finger leaves the keyboard as it
 * is, and so does any tap while no field has the focus, which another view may hold for its keys.
 */
@Composable
fun SheetKeyboardTap(content: @Composable () -> Unit) {
    val touch = remember { SheetTouch() }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    Column(
        Modifier.pointerInput(Unit) {
            awaitEachGesture {
                // A parent sees a touch's start before its children do, so the field under it says so after this.
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                touch.onField = false
                var tap = true
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Final)
                    if (event.changes.size > 1) tap = false
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) tap = false
                    if (change.uptimeMillis - down.uptimeMillis >= viewConfiguration.longPressTimeoutMillis) tap = false
                    if (!change.pressed) break
                }
                if (tap && !touch.onField && KeyboardFocus.editable) {
                    focus.clearFocus()
                    keyboard?.hide()
                }
            }
        },
    ) {
        CompositionLocalProvider(LocalSheetTouch provides touch, content = content)
    }
}

/** A field whose touches leave the keyboard up in a sheet, as `SheetKeyboardTap` puts it away on others. */
@Composable
fun Modifier.keepsKeyboard(): Modifier {
    val touch = LocalSheetTouch.current ?: return this
    return pointerInput(touch) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            touch.onField = true
        }
    }
}
