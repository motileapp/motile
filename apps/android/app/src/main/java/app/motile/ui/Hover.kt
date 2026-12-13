package app.motile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.platform.Platform
import app.motile.platform.scaled
import app.motile.sidebar.Lift
import app.motile.sidebar.lifted
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.value
import app.motile.theme.LocalDark
import kotlin.math.max

/**
 * Lights up what is pressed (or under a pointer), what is selected and what is `lit`. What is
 * selected is lit no further. The light is drawn `inset` from the view's edges: that margin looks
 * empty but is the view's, so neighbours leave no gap to miss. What is `faded` is in the muted
 * colour until it lights up. A view that follows the press itself passes `hovered`. What is
 * `small`, like a tab, lights as a control does, not as a row. A `fill` lights it in that colour
 * instead of the surface's accent. What is `opaque` lies on the surface's own colour when unlit, so
 * what slides under it stays hidden.
 */
@Composable
fun HoverHighlight(
    modifier: Modifier = Modifier,
    radius: Dp = Radius.md,
    selected: Boolean = false,
    lit: Boolean = false,
    inset: PaddingValues = PaddingValues(0.dp),
    faded: Boolean = false,
    hovered: Boolean? = null,
    small: Boolean = false,
    fill: Color? = null,
    contentAlignment: Alignment = Alignment.TopStart,
    content: @Composable BoxScope.() -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val tracked by interaction.collectIsHoveredAsState()
    val tracking = if (hovered == null) Modifier.hoverable(interaction) else Modifier
    Lighted(modifier.then(tracking), radius, selected, lit, inset, faded, hovered ?: tracked, small, fill, opaque = false, contentAlignment, content)
}

/** The foreground colour while the row it lies on is lit, under a finger, a pointer or selected, and `unlit` otherwise. */
@Composable
fun rowText(unlit: Color = LocalPalette.current.mutedForeground): Color =
    if (LocalRow.current != null) LocalPalette.current.foreground else unlit

/**
 * A button that looks as `HoverHighlight` lights: the same light under a finger and a pointer. One
 * that is selected, or `lit` as the one the arrow keys are on, has it without either. All of it
 * takes the press, so wherever it lights it can be pressed. One being moved has its `lift`'s look.
 * `interactionSource` tells whoever passes it when it is pressed.
 */
@Composable
fun HighlightButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    radius: Dp = Radius.md,
    selected: Boolean = false,
    lit: Boolean = false,
    inset: PaddingValues = PaddingValues(0.dp),
    faded: Boolean = false,
    hovered: Boolean? = null,
    small: Boolean = false,
    fill: Color? = null,
    opaque: Boolean = false,
    lift: Lift? = null,
    onLongClick: (() -> Unit)? = null,
    contentAlignment: Alignment = Alignment.TopStart,
    interactionSource: MutableInteractionSource? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    val usable = enabled && LocalEnabled.current
    val interaction = interactionSource ?: remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val tracked by interaction.collectIsHoveredAsState()
    val pressing = modifier.arrowPointer().pressesAtOnce(interaction, usable).combinedClickable(
        interactionSource = interaction,
        indication = null,
        enabled = usable,
        role = Role.Button,
        onLongClick = onLongClick,
        onClick = onClick,
    )
    CompositionLocalProvider(LocalEnabled provides usable) {
        Lighted(pressing, radius, selected, lit || pressed, inset, faded, hovered ?: tracked, small, fill, opaque, contentAlignment, content, lift)
    }
}

@Composable
private fun Lighted(
    modifier: Modifier,
    radius: Dp,
    selected: Boolean,
    lit: Boolean,
    inset: PaddingValues,
    faded: Boolean,
    hovering: Boolean,
    small: Boolean,
    fill: Color?,
    opaque: Boolean,
    contentAlignment: Alignment,
    content: @Composable BoxScope.() -> Unit,
    lift: Lift? = null,
) {
    val enabled = LocalEnabled.current
    val palette = LocalPalette.current
    val surface = LocalSurface.current
    val unselected = if (small) Surface.Layer.Control else Surface.Layer.Row
    val light: Surface.Layer? = when {
        selected -> if (small) Surface.Layer.ControlLit else Surface.Layer.RowSelected
        enabled && (hovering || lit) -> unselected
        else -> null
    }
    val text = when {
        !enabled -> palette.mutedStrongerForeground
        selected || hovering || lit || lift != null -> palette.foreground
        else -> palette.mutedForeground
    }
    val shape = RoundedCornerShape(radius)
    Box(modifier, contentAlignment = contentAlignment) {
        if (lift != null) {
            Box(Modifier.matchParentSize().padding(inset).lifted(lift, shape, surface.color(palette), fill ?: surface.color(unselected, palette)))
        } else if (opaque) {
            Box(Modifier.matchParentSize().padding(inset).background(surface.color(palette), shape))
        }
        if (light != null) {
            Box(Modifier.matchParentSize().padding(inset).background(fill ?: surface.color(light, palette), shape))
        }
        val foreground = if (faded) text else LocalForeground.current
        CompositionLocalProvider(LocalRow provides (light ?: unselected.takeIf { lift != null }), LocalForeground provides foreground) { content() }
    }
}

/** A button whose own look says what it does, like a picture: pressed, it is at opacity lit-picture. */
@Composable
fun DimButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onLongClick: (() -> Unit)? = null,
    contentAlignment: Alignment = Alignment.TopStart,
    interaction: MutableInteractionSource = remember { MutableInteractionSource() },
    content: @Composable BoxScope.() -> Unit,
) {
    val pressed by interaction.collectIsPressedAsState()
    val lit = Opacity.LitPicture.value(LocalDark.current)
    Box(
        modifier
            .arrowPointer()
            .pressesAtOnce(interaction, enabled && LocalEnabled.current)
            .combinedClickable(interactionSource = interaction, indication = null, enabled = enabled && LocalEnabled.current, onLongClick = onLongClick, onClick = onClick)
            .alpha(if (pressed) lit else 1f),
        contentAlignment = contentAlignment,
        content = content,
    )
}

/**
 * Says a press began as soon as the finger lands, and ended as it lifts or a scroll takes it. Inside
 * a list, a clickable says so only a tap's timeout later, so a quick tap never lit.
 */
fun Modifier.pressesAtOnce(interaction: MutableInteractionSource, enabled: Boolean = true): Modifier {
    if (!enabled) return this
    return pointerInput(interaction) {
        awaitEachGesture {
            val press = PressInteraction.Press(awaitFirstDown(requireUnconsumed = false).position)
            interaction.tryEmit(press)
            try {
                waitForUpOrCancellation()
            } finally {
                interaction.tryEmit(PressInteraction.Release(press))
            }
        }
    }
}

/**
 * Keeps the arrow over a control, or over what floats on the client, where the text under it or
 * around it would show the cursor of text. Disabled, it keeps it too.
 */
fun Modifier.arrowPointer(): Modifier = pointerHoverIcon(PointerIcon.Default)

/** As tall as it is on the Mac, and where fingers press it at least as tall as a finger needs. */
fun pressable(height: Float): Dp = max(scaled(height), Platform.minimumPress).dp
