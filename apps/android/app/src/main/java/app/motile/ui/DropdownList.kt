package app.motile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.platform.Platform
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize

/**
 * How every list a dropdown draws is set: rows as tall as a regular control, with the same room
 * around them.
 */
object DropdownList {
    /** The room between the card's edge and its rows' lights. */
    val padding = 4.dp
    val rowHeight = maxOf(ControlSize.Regular.height, Platform.minimumPress.dp)
    /** The room between a row's side, which is the card's, and what it shows. */
    val rowPadding = padding + 8.dp
    /** The room between a row's symbol and its words. */
    val gap = 8.dp
    val textSize = TextSize.Sm
    val symbol = IconSize.Md
    val check = IconSize.Sm
    private val lightInset = 1.dp
    /** The room around a row's light: only drawn, so that the rows' presses meet, and reach the card's sides. */
    val light = PaddingValues(horizontal = padding, vertical = lightInset)
    /** Around a list of rows, so that the first and last rows' lights stand [padding] from the card's edges. */
    val edges = PaddingValues(vertical = padding - lightInset)
    val lightRadius = ControlSize.Regular.radius
    /** The card's corners, concentric with its rows' lights. */
    val radius = lightRadius + padding
}

/**
 * A row of a dropdown's list, lit while pressed or `lit`, as by the arrow keys. One whose light a
 * navigator keeps passes `hovered` false, as the navigator follows the pointer itself.
 */
@Composable
fun DropdownRow(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    lit: Boolean = false,
    hovered: Boolean? = null,
    content: @Composable RowScope.() -> Unit,
) {
    HighlightButton(onClick, modifier.fillMaxWidth(), radius = DropdownList.lightRadius, lit = lit, inset = DropdownList.light, hovered = hovered) {
        CompositionLocalProvider(LocalForeground provides LocalPalette.current.foreground) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = DropdownList.rowHeight).padding(horizontal = DropdownList.rowPadding),
                horizontalArrangement = Arrangement.spacedBy(DropdownList.gap),
                verticalAlignment = Alignment.CenterVertically,
                content = content,
            )
        }
    }
}
