package app.motile.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.TimePickerDialogDefaults
import androidx.compose.material3.TimePickerDisplayMode
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.stateDescription
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.opacity
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/**
 * A field that shows a time of day with a clock at its end. A press opens Material's time picker
 * on `time`, in the 12 or 24 hours the phone is set to; picking one calls `onPick`. It looks as
 * `DateField` does and hugs its time.
 */
@Composable
fun TimeField(
    time: LocalTime,
    onPick: (LocalTime) -> Unit,
    modifier: Modifier = Modifier,
    size: ControlSize = ControlSize.Regular,
    disabled: Boolean = false,
) {
    val palette = LocalPalette.current
    val enabled = LocalEnabled.current && !disabled
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    var picking by remember { mutableStateOf(false) }
    if (picking) {
        TimeDialog(time, onDismiss = { picking = false }) {
            picking = false
            onPick(it)
        }
    }

    val text = time.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
    Row(
        modifier
            .height(size.height)
            .opacity(Opacity.Disabled, on = !enabled)
            .focusRing(focused, size.radius)
            .fieldFrame(size)
            .arrowPointer()
            .clickable(interactionSource = interaction, indication = null, enabled = enabled, role = Role.Button) { picking = true }
            .clearAndSetSemantics {
                role = Role.Button
                contentDescription = "Time"
                stateDescription = text
                if (enabled) onClick { picking = true; true } else disabled()
            }
            .padding(horizontal = size.padding - fieldInset),
        horizontalArrangement = Arrangement.spacedBy(size.gap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, style = fieldStyle(size, monospaced = false, color = palette.foreground), color = palette.foreground, maxLines = 1)
        Icon(Symbol.Clock, size.smallSymbol, color = palette.mutedStrongerForeground)
    }
}

/** Material's time picker in a dialog: a clock, or its fields to type in. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TimeDialog(time: LocalTime, onDismiss: () -> Unit, onPick: (LocalTime) -> Unit) {
    val state = rememberTimePickerState(time.hour, time.minute)
    var mode by remember { mutableStateOf(TimePickerDisplayMode.Picker) }
    PickerTheme(LocalPalette.current.popover) {
        TimePickerDialog(
            onDismissRequest = onDismiss,
            title = { TimePickerDialogDefaults.Title(mode) },
            modeToggleButton = {
                TimePickerDialogDefaults.DisplayModeToggle(
                    onDisplayModeChange = { mode = if (mode == TimePickerDisplayMode.Picker) TimePickerDisplayMode.Input else TimePickerDisplayMode.Picker },
                    displayMode = mode,
                )
            },
            dismissButton = { ActionButton("Cancel", variant = ButtonVariant.Ghost, size = ControlSize.Large, onClick = onDismiss) },
            confirmButton = { ActionButton("OK", variant = ButtonVariant.Primary, size = ControlSize.Large) { onPick(LocalTime.of(state.hour, state.minute)) } },
        ) {
            if (mode == TimePickerDisplayMode.Picker) TimePicker(state) else TimeInput(state)
        }
    }
}
