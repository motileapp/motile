package app.motile.thread

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.showsFinding
import app.motile.theme.ControlSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Opacity
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.shadow
import app.motile.theme.symbolSide
import app.motile.transcript.TranscriptView
import app.motile.ui.Spinner
import app.motile.ui.Text

/**
 * Under the top bar while Show in Chat looks for its row, once that takes a moment, as long threads
 * do. As tall as the transcript's round buttons, where the way to the top is.
 */
@Composable
fun FindingInChat(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    val height = TranscriptView.jumpButtonSide
    val symbol = ControlSize.Regular.symbol
    val rise = with(LocalDensity.current) { 6.dp.roundToPx() }
    AnimatedVisibility(
        store.showsFinding, modifier,
        enter = fadeIn(tween(150)) + slideInVertically(tween(150)) { -rise },
        exit = fadeOut(tween(150)) + slideOutVertically(tween(150)) { -rise },
    ) {
        CompositionLocalProvider(LocalSurface provides Surface.Popover, LocalRow provides null, LocalForeground provides palette.foreground) {
            Row(
                Modifier
                    .shadow(ShadowSize.Lg, CircleShape, Opacity.ShadowStronger)
                    .background(palette.popover, CircleShape)
                    .border(1.dp, palette.borderPopover, CircleShape)
                    .height(height)
                    .padding(start = (height - symbolSide(symbol)) / 2, end = height / 2),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Spinner(symbol)
                Text("Finding in chat", size = TextSize.Sm, maxLines = 1)
            }
        }
    }
}
