package app.motile.theme

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.draw.dropShadow
import app.motile.platform.Platform
import app.motile.platform.scaled
import kotlin.math.abs
import kotlin.math.roundToInt

/** The palette in effect, and whether it is the dark one. */
val LocalPalette = staticCompositionLocalOf { Palette.dark }
val LocalDark = staticCompositionLocalOf { true }

/** The colour text and symbols are drawn in where nothing else is said, as SwiftUI's foreground style. */
val LocalForeground = compositionLocalOf { Color.Unspecified }

/** The layer the view lies on. */
val LocalSurface = compositionLocalOf { Surface.Background }

/** The row the view lies on, as it is lit, so that a control on it lights a step above it. */
val LocalRow = compositionLocalOf<Surface.Layer?> { null }

/**
 * The design tokens of `Tokens.kt`, generated from packages/theme/tokens.json, with what is made of
 * them: every colour the app shows, `Opacity`, `ShadowSize` and `Radius`. A view never makes a
 * colour of its own.
 */
object Theme {
    /** The palette of the appearance in effect, for text built off the main thread. Set by the root view. */
    @Volatile
    var palette: Palette = Palette.dark

    @Volatile
    var dark: Boolean = true

    val colors: Palette
        @Composable @ReadOnlyComposable get() = LocalPalette.current

    /** The colours code is highlighted with, by the core's palette index. */
    fun syntax(palette: Palette = this.palette): List<Color> = with(palette) {
        listOf(
            foreground,
            syntaxComment,
            syntaxKeyword,
            syntaxString,
            syntaxConstant,
            syntaxFunction,
            syntaxType,
            syntaxType, // variable
            syntaxTag,
            syntaxConstant, // attribute
            success, // inserted
            destructive, // deleted
            syntaxConstant, // heading
            syntaxConstant, // escape
            syntaxConstant, // property
            syntaxComment, // meta
        )
    }

    // Type, in sizes as on the Mac, enlarged.
    val proseSize: TextUnit = TextSize.Md.fontSize
    val codeSize: TextUnit = TextSize.Xs.fontSize
    val proseLineHeight: TextUnit = scaled(24f).sp
    val codeLineHeight: TextUnit = scaled(18f).sp
    val mono: FontFamily = FontFamily.Monospace

    /** The system's font at one of the text sizes. */
    fun ui(size: TextSize, weight: FontWeight = FontWeight.Normal, italic: Boolean = false): TextStyle =
        font(size.fontSize, weight, italic)

    fun uiMono(size: TextSize, weight: FontWeight = FontWeight.Normal): TextStyle =
        ui(size, weight).copy(fontFamily = mono)

    /** Digits that keep their width, for numbers that count. */
    fun uiDigits(size: TextSize, weight: FontWeight = FontWeight.Normal): TextStyle =
        ui(size, weight).copy(fontFeatureSettings = "tnum")

    /** The system's font at `points` as on the Mac. Only for what the core lays out in points: a program's canvas and map. */
    fun programUi(points: Float, weight: FontWeight = FontWeight.Normal, italic: Boolean = false): TextStyle =
        font((points * Platform.scale).sp, weight, italic)

    /** [programUi] with digits that keep their width. */
    fun programDigits(points: Float, weight: FontWeight = FontWeight.Normal): TextStyle =
        programUi(points, weight).copy(fontFeatureSettings = "tnum")

    private fun font(size: TextUnit, weight: FontWeight, italic: Boolean): TextStyle = TextStyle(
        fontSize = size,
        fontWeight = weight,
        fontStyle = if (italic) FontStyle.Italic else FontStyle.Normal,
    )

    val proseFont: TextStyle get() = TextStyle(fontSize = proseSize)
    val proseBold: TextStyle get() = TextStyle(fontSize = proseSize, fontWeight = FontWeight.SemiBold)
    val codeFont: TextStyle get() = TextStyle(fontSize = codeSize, fontFamily = mono)
    val inlineCodeFont: TextStyle get() = uiMono(TextSize.Xs)
    val smallFont: TextStyle get() = ui(TextSize.Xs)
    val smallMono: TextStyle get() = uiMono(TextSize.Xs)

    fun heading(level: Int): TextStyle = when (level) {
        1, 2 -> ui(TextSize.Xl, FontWeight.SemiBold)
        3 -> ui(TextSize.Lg, FontWeight.SemiBold)
        else -> ui(TextSize.Md, FontWeight.SemiBold)
    }

    // Layout
    /** The widest a page's content gets: the transcript's, the settings' and the usage's. */
    val contentWidth: Dp = 768.dp
    val contentPadding: Dp = 16.dp
    /** How far the composer reaches past the transcript on each side. */
    val composerReach: Dp = 6.dp
    val composerWidth: Dp = contentWidth + composerReach * 2
    val composerPadding: Dp = contentPadding - composerReach
    /** How far a side chat's composer keeps from the panel's sides and bottom, and its transcript from the top. */
    val panelComposerPadding: Dp = 12.dp
}

fun Opacity.value(dark: Boolean): Float = if (dark) this.dark else light

/** The colour at one of the opacities, in the appearance in effect. */
@Composable
@ReadOnlyComposable
fun Color.at(opacity: Opacity): Color = copy(alpha = alpha * opacity.value(LocalDark.current))

fun Color.at(opacity: Opacity, dark: Boolean): Color = copy(alpha = alpha * opacity.value(dark))

/** The colour's wash: at color-tint, or color-tint-stronger when lit. */
@Composable
@ReadOnlyComposable
fun Color.wash(lit: Boolean = false): Color = at(if (lit) Opacity.ColorTintStronger else Opacity.ColorTint)

/** A reply's text. */
val Palette.proseForeground: Color get() = foreground.at(Opacity.Prose, dark = this === Palette.dark)

/** The line under highlighted words. */
val Palette.highlight: Color get() = highlighter.at(Opacity.Highlighter, dark = this === Palette.dark)

/** The scrim at its opacity. */
val Palette.scrim: Color @Composable @ReadOnlyComposable get() = overlay.at(Opacity.Overlay)

/** The scrim behind small text over a picture. */
val Palette.scrimStronger: Color @Composable @ReadOnlyComposable get() = overlay.at(Opacity.OverlayStronger)

/** What marks something quietly, like a default or the keys that pick a row. */
val Palette.accentTint: Color @Composable @ReadOnlyComposable get() = accentTinted.at(Opacity.AccentTint)

/** Thins the whole view to one of the opacities, while `on`. */
@Composable
fun Modifier.opacity(opacity: Opacity, on: Boolean = true): Modifier {
    val value = opacity.value(LocalDark.current)
    return if (on) alpha(value) else this
}

/** A shadow of the size, in the colour shadow at one of its three opacities. */
@Composable
fun Modifier.shadow(size: ShadowSize, shape: Shape, strength: Opacity = Opacity.Shadow): Modifier {
    val color = Theme.colors.shadow.at(strength)
    return dropShadow(shape, Shadow(radius = (size.blur / 2).dp, color = color, offset = DpOffset(0.dp, size.down.dp)))
}

/** The shadow, at an `alpha` read as it draws, for one that fades. */
@Composable
fun Modifier.shadow(size: ShadowSize, shape: Shape, strength: Opacity, alpha: () -> Float): Modifier {
    val shade = Theme.colors.shadow.at(strength)
    return dropShadow(shape) {
        radius = (size.blur / 2).dp.toPx()
        color = shade
        offset = Offset(0f, size.down.dp.toPx())
        this.alpha = alpha()
    }
}

/** The text colours as they are in the dark, for what lies over a picture. */
object OverPicture {
    val foreground get() = Palette.dark.foreground
    val mutedForeground get() = Palette.dark.mutedForeground
}

/** The icon that goes with text of `size`: about a fifth larger, as on the web. */
fun iconSize(text: TextSize): IconSize = when (text) {
    TextSize.Xxs -> IconSize.Xs
    TextSize.Xs -> IconSize.Sm
    TextSize.Sm, TextSize.Md -> IconSize.Md
    TextSize.Lg -> IconSize.Lg
    TextSize.Xl, TextSize.Xxl -> IconSize.Xxl
}

/** The text size nearest `points`, for text sized by what it sits in, like the letter on a disc. */
fun nearestTextSize(points: Float): TextSize = TextSize.entries.minBy { abs(it.points - points) }

/** The size text of this size is drawn at, enlarged. */
val TextSize.fontSize: TextUnit get() = (points * Platform.scale).sp

/**
 * How tall what floats over the client is: a glass button, a search bar on glass, and the composer's
 * row of buttons, which is the whole composer when it is folded to one line.
 */
val floatingHeight = 48.dp

/**
 * How large a control is. Its height, symbol, text, padding and corners go together, so that no
 * view picks them one by one. Sizes are as on the Mac, enlarged.
 */
enum class ControlSize {
    /** Inside a row, a tab, a chip or a card. */
    Small,
    /** At the end of a regular row, tab or field, [insetMargin] from its edges. */
    Inset,
    /** Everywhere else. */
    Regular,
    /** What a screen is about, and the bars fingers press. */
    Large;

    val height: Dp
        get() = when (this) {
            Small -> scaled(24f).dp
            Inset -> Regular.height - insetMargin * 2
            Regular -> scaled(32f).dp
            Large -> scaled(36f).dp
        }

    /** Its symbol, as large as an icon beside its text is. */
    val symbol: IconSize get() = iconSize(text = textSize)

    /** Its symbol when it has no words to match, which draws larger. */
    val wordlessSymbol: IconSize
        get() = when (this) {
            Small, Inset -> symbol
            Regular, Large -> IconSize.Md
        }

    /** A symbol that should weigh less than the others, like the x that closes a tab. */
    val smallSymbol: IconSize
        get() = when (this) {
            Small, Inset, Regular -> IconSize.Xs
            Large -> IconSize.Sm
        }

    /** A symbol alone on a filled circle as tall as the control, which reads smaller than one beside text. */
    val filledSymbol: IconSize
        get() = when (this) {
            Small -> IconSize.Sm
            Inset -> IconSize.Md
            Regular -> IconSize.Lg
            Large -> IconSize.Xl
        }

    /** The chevron that opens a menu, trimmed to what it draws. */
    val chevron: IconSize
        get() = when (this) {
            Small, Inset, Regular -> IconSize.Sm
            Large -> IconSize.Md
        }

    val textSize: TextSize
        get() = when (this) {
            Small, Inset, Regular -> TextSize.Xs
            Large -> TextSize.Sm
        }

    val font: TextStyle get() = Theme.ui(textSize, FontWeight.Medium)

    /** The room between what it says and its sides. */
    val padding: Dp
        get() = when (this) {
            Small, Inset -> 8.dp
            Regular -> 11.dp
            Large -> 14.dp
        }

    /** How much nearer its side a chevron stands than words do, so that the control's sides look alike. */
    val chevronOutset: Dp get() = if (this == Regular) 2.dp else 0.dp

    /** The room between its symbol and its words. */
    val gap: Dp
        get() = when (this) {
            Small, Inset -> 5.dp
            Regular -> 6.dp
            Large -> 8.dp
        }

    val radius: Dp
        get() = when (this) {
            Small, Inset -> Radius.sm
            Regular, Large -> Radius.md
        }

    /** The side of the square its symbol is drawn in. */
    val symbolSide: Dp get() = symbolSide(symbol)

    /** How much nearer its side a symbol stands than words do, so that both look as far from it. */
    val symbolOutset: Dp get() = if (this == Regular) 2.dp else ((symbolSide.value / 5 * 2).roundToInt() / 2f).dp

    /** The same for a symbol drawn in [drawn]: a smaller one than its own has less empty room around it to make up for. */
    fun symbolOutset(drawn: IconSize?): Dp {
        if (drawn == null || symbolSide(drawn) >= symbolSide) return symbolOutset
        return 1.dp
    }

    companion object {
        /** How far an [Inset] control stands from the edges of what it is inside. */
        val insetMargin = 2.dp
    }
}

/** The side of an icon's square, given as on the Mac and enlarged. */
fun symbolSide(size: IconSize): Dp = (size.side * Platform.scale).roundToInt().dp

/** What a view lies on: the page, a box on it, a card, a popover or a box on the composer, like an attachment's tile. What is drawn on a surface takes the surface's accent. */
enum class Surface {
    Background, Secondary, Card, Popover, ComposerBox,

    /** A message's bubble. */
    Bubble,

    /** A box in a message's bubble, like an attached file's card. */
    BubbleBox;

    /** What is drawn on a surface, each in the surface's own accent. */
    enum class Layer {
        /** A filled control at rest: a secondary button, a chip's fill, a track. */
        Control,
        /** The same lit, or selected. */
        ControlLit,
        /** A control lit on a selected row, which is already as light as a lit control. */
        ControlLitOnSelected,
        /** A row or a tab lit. */
        Row,
        /** A row or a tab selected. */
        RowSelected,
        /** A box on it: code, a message, a notice, a quoted line. */
        Box,
        /** A chip's fill, edged in the accent border, which a control on it lights by. */
        Chip,
    }

    fun color(palette: Palette): Color = when (this) {
        Background -> palette.background
        Secondary -> palette.backgroundSecondary
        Card -> palette.card
        Popover -> palette.popover
        ComposerBox -> palette.composerAccentWeaker
        Bubble -> palette.bubble
        BubbleBox -> palette.bubbleAccent
    }

    /** The surface's edge, which the lines across it share. */
    fun border(palette: Palette): Color = when (this) {
        Background, Secondary -> palette.border
        Card -> palette.borderCard
        Popover -> palette.borderPopover
        ComposerBox -> palette.composerAccent
        Bubble, BubbleBox -> palette.borderBubble
    }

    fun color(layer: Layer, palette: Palette): Color = when (this) {
        Background -> when (layer) {
            Layer.Control, Layer.Chip -> palette.backgroundAccent
            Layer.ControlLit -> palette.backgroundAccentStronger
            Layer.ControlLitOnSelected -> palette.backgroundAccentStrongest
            Layer.Row -> palette.backgroundAccentLarger
            Layer.RowSelected -> palette.backgroundAccentLargerStronger
            Layer.Box -> palette.backgroundSecondary
        }
        Secondary -> when (layer) {
            Layer.Control, Layer.Row, Layer.Box, Layer.Chip -> palette.backgroundSecondaryAccent
            Layer.ControlLit, Layer.ControlLitOnSelected, Layer.RowSelected -> palette.backgroundSecondaryAccentStronger
        }
        Card -> palette.cardAccent
        Popover -> when (layer) {
            Layer.Control, Layer.Row, Layer.Box, Layer.Chip -> palette.popoverAccent
            Layer.ControlLit, Layer.ControlLitOnSelected, Layer.RowSelected -> palette.popoverAccentStronger
        }
        ComposerBox -> when (layer) {
            Layer.Control, Layer.Row, Layer.Box, Layer.Chip -> palette.composerAccent
            Layer.ControlLit, Layer.ControlLitOnSelected, Layer.RowSelected -> palette.composerAccentStronger
        }
        Bubble -> when (layer) {
            Layer.Control, Layer.Row, Layer.Box, Layer.Chip -> palette.bubbleAccent
            Layer.ControlLit, Layer.ControlLitOnSelected, Layer.RowSelected -> palette.bubbleAccentStronger
        }
        BubbleBox -> when (layer) {
            Layer.Control, Layer.Row, Layer.Box, Layer.Chip -> palette.bubbleAccentStronger
            Layer.ControlLit, Layer.ControlLitOnSelected, Layer.RowSelected -> palette.bubbleAccentStrongest
        }
    }

    /** Whether a secondary button on it is edged, in its lit control's colour. */
    val edgesControls: Boolean get() = this == ComposerBox

    /** What lies in a box on it. */
    val inBox: Surface get() = when (this) {
        Background -> Secondary
        Bubble -> BubbleBox
        else -> this
    }

    val color: Color @Composable @ReadOnlyComposable get() = color(LocalPalette.current)

    val border: Color @Composable @ReadOnlyComposable get() = border(LocalPalette.current)

    @Composable
    @ReadOnlyComposable
    fun color(layer: Layer): Color = color(layer, LocalPalette.current)
}

/** Makes the content a box on the surface it is on, `bordered` in that surface's border; what lies in it takes the box's surface. */
@Composable
fun SurfaceBox(shape: Shape, modifier: Modifier = Modifier, bordered: Boolean = false, content: @Composable BoxScope.() -> Unit) {
    val surface = LocalSurface.current
    var box = modifier.clip(shape).background(surface.color(Surface.Layer.Box), shape)
    if (bordered) box = box.border(1.dp, surface.border, shape)
    Box(box) {
        CompositionLocalProvider(LocalSurface provides surface.inBox) { content() }
    }
}

/** Lays content on a surface of its own: a card, a popover, a sheet. */
@Composable
fun OnSurface(surface: Surface, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalSurface provides surface, LocalRow provides null, content = content)
}
