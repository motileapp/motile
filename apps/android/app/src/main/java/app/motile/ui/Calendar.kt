package app.motile.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import app.motile.theme.LocalDark
import app.motile.theme.LocalPalette
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/** Material's calendar, laid in the page, on `day`: a tap on another day, from `min` on, calls `onPick`. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Calendar(day: LocalDate, onPick: (LocalDate) -> Unit, modifier: Modifier = Modifier, min: LocalDate? = null) {
    val picked by rememberUpdatedState(onPick)
    val selectable = remember(min) {
        object : SelectableDates {
            override fun isSelectableDate(utcTimeMillis: Long) = min == null || utcTimeMillis >= min.utcMillis()
            override fun isSelectableYear(year: Int) = min == null || year >= min.year
        }
    }
    val years = if (min == null) DatePickerDefaults.YearRange else min.year..DatePickerDefaults.YearRange.last
    val state = rememberDatePickerState(initialSelectedDateMillis = day.utcMillis(), yearRange = years, selectableDates = selectable)
    LaunchedEffect(state) {
        snapshotFlow { state.selectedDateMillis }.collect { millis ->
            picked(Instant.ofEpochMilli(millis ?: return@collect).atZone(ZoneOffset.UTC).toLocalDate())
        }
    }
    PickerTheme {
        DatePicker(
            state, modifier.fillMaxWidth(), title = null, headline = null, showModeToggle = false,
            colors = DatePickerDefaults.colors(containerColor = Color.Transparent),
        )
    }
}

/** Material's date and time pickers in the palette's colours, on `surface`. */
@Composable
internal fun PickerTheme(surface: Color = LocalPalette.current.background, content: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val base = if (LocalDark.current) darkColorScheme() else lightColorScheme()
    MaterialTheme(
        colorScheme = base.copy(
            primary = palette.primary,
            onPrimary = palette.primaryForeground,
            primaryContainer = palette.primary,
            onPrimaryContainer = palette.primaryForeground,
            tertiaryContainer = palette.primary,
            onTertiaryContainer = palette.primaryForeground,
            surface = surface,
            surfaceTint = surface,
            onSurface = palette.foreground,
            onSurfaceVariant = palette.mutedForeground,
            surfaceContainerHigh = palette.popover,
            surfaceContainerHighest = palette.backgroundAccentStronger,
            outline = palette.border,
            outlineVariant = palette.border,
        ),
        content = content,
    )
}

private fun LocalDate.utcMillis(): Long = atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
