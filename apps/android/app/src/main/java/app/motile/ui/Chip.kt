package app.motile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.accentTint
import app.motile.theme.symbolSide
import app.motile.theme.wash

/**
 * A word or two that says what something is: a state, a label, a name. With a `tone` it is in that
 * colour on a wash of it; without, it is bordered. With a `dot` the colour is the dot's and the
 * words stay plain. A `muted` one marks quietly, as a default does: its words muted on the accent's
 * tint, with no line. A `small` one is as tall as a compact one, with smaller words, for a label in a
 * tight corner. A `wide` one has its words further from its ends, for a chip that ends a tall row.
 * Its symbol is a `Symbol`, or a Lucide `glyph` by its character.
 */
object Chip {
    val height = scaled(20f).dp
    val compactHeight = scaled(18f).dp
    /** The room Lucide leaves before what a symbol draws, taken back so it lines up with the padding. */
    val symbolRoom = 2.dp
}

@Composable
fun Chip(
    title: String,
    modifier: Modifier = Modifier,
    icon: Symbol? = null,
    /** Drawn in place of an icon, as large as one: a mark that isn't one of Lucide's. */
    picture: (@Composable () -> Unit)? = null,
    glyph: String? = null,
    dot: Color? = null,
    tone: Color? = null,
    monospaced: Boolean = false,
    muted: Boolean = false,
    compact: Boolean = false,
    small: Boolean = false,
    wide: Boolean = false,
    /** It lies over a picture, which its wash would let through: it stands on the background's colour. */
    overPicture: Boolean = false,
) {
    val palette = LocalPalette.current
    val surface = LocalSurface.current
    val fill = tone?.wash() ?: if (muted) palette.accentTint else surface.color(Surface.Layer.Control)
    val backed = if (overPicture) Modifier.background(palette.background, CircleShape) else Modifier
    val bordered = if (tone == null && !muted) Modifier.border(1.dp, surface.border, CircleShape) else Modifier
    val foreground = when {
        muted -> palette.mutedForeground
        dot == null -> tone ?: palette.foreground
        else -> palette.foreground
    }
    CompositionLocalProvider(LocalForeground provides foreground) {
        Row(
            modifier.height(if (compact || small) Chip.compactHeight else Chip.height).then(backed).background(fill, CircleShape).then(bordered)
                .padding(horizontal = (if (small) 6.dp else 7.dp) + (if (wide) 2.dp else 0.dp)),
            horizontalArrangement = Arrangement.spacedBy(5.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (dot != null) Box(Modifier.size(7.dp).background(dot, CircleShape))
            if (picture != null) Box(Modifier.symbolRoomTaken()) { picture() } else if (icon != null) Icon(icon, IconSize.Xs, Modifier.symbolRoomTaken())
            if (glyph != null) Glyph(glyph, symbolSide(IconSize.Xs))
            val size = if (small) TextSize.Xxs else TextSize.Xs
            Text(title, style = if (monospaced) Theme.uiMono(size, FontWeight.Medium) else Theme.ui(size, FontWeight.Medium), maxLines = 1)
        }
    }
}

/** Lays out what it modifies [Chip.symbolRoom] further to the start, as a negative margin would. */
private fun Modifier.symbolRoomTaken(): Modifier = layout { measurable, constraints ->
    val room = Chip.symbolRoom.roundToPx()
    val placeable = measurable.measure(constraints)
    layout(placeable.width - room, placeable.height) { placeable.place(-room, 0) }
}

/** A badge that stands past its line above and below, centred on it, so that it never makes the line taller. */
fun Modifier.standingPastLine(): Modifier = layout { measurable, constraints ->
    val badge = measurable.measure(constraints.copy(minHeight = 0))
    layout(badge.width, 0) { badge.place(0, -badge.height / 2) }
}
