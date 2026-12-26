package app.motile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.Theme

/**
 * A card that says what something is, hung from its avatar or its row in the sidebar: its whole [title], on as many lines as
 * it takes, with an [icon] before it and a [subtitle] under it where it has them, then its [sections], each an [InfoSection] under a
 * line across the card.
 */
/** How wide an [InfoCard] is, never more than the room it is given, and how tall its rows of one line are. */
object InfoCardSize {
    val minWidth = 160.dp
    val maxWidth = 320.dp
    val side = 12.dp
    /** What the title of the widest card wraps in. */
    val titleRoom = maxWidth - side * 2
    /** The title's line, which a section of one line is as tall as. */
    val lineHeight get() = scaled(16f).dp
}

@Composable
fun InfoCard(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    icon: (@Composable () -> Unit)? = null,
    sections: @Composable ColumnScope.() -> Unit,
) {
    val palette = Theme.colors
    DropdownCard(modifier.widthIn(min = InfoCardSize.minWidth, max = InfoCardSize.maxWidth).width(IntrinsicSize.Max)) {
        Row(
            Modifier.padding(horizontal = InfoCardSize.side, vertical = 10.dp).heightIn(min = InfoCardSize.lineHeight),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            icon?.invoke()
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                BalancedText(title, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, room = InfoCardSize.titleRoom)
                subtitle?.let { BalancedText(it, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 2, room = InfoCardSize.titleRoom) }
            }
        }
        sections()
    }
}

/** One of an [InfoCard]'s sections: a line across the card, then its lines or its button. */
@Composable
fun InfoSection(content: @Composable ColumnScope.() -> Unit) {
    ThemeDivider()
    Column(
        Modifier.padding(horizontal = InfoCardSize.side, vertical = 10.dp).heightIn(min = InfoCardSize.lineHeight),
        verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
        content = content,
    )
}
