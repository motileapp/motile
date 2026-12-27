package app.motile.ui

import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.sp
import app.motile.platform.scaled
import app.motile.theme.LocalForeground
import app.motile.theme.TextSize
import app.motile.theme.Theme

/** Text in the system's font at one of the text sizes, in the foreground colour unless told otherwise. */
@Composable
fun Text(
    text: String,
    modifier: Modifier = Modifier,
    size: TextSize = TextSize.Sm,
    weight: FontWeight = FontWeight.Normal,
    color: Color = LocalForeground.current,
    style: TextStyle? = null,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Ellipsis,
    align: TextAlign? = null,
    onTextLayout: ((TextLayoutResult) -> Unit)? = null,
) {
    val base = style ?: Theme.ui(size, weight)
    BasicText(
        text = text,
        modifier = if (text.length < LONG_LINE) modifier else Modifier.withinReach(holdsLines = true).then(modifier),
        style = base.copy(color = color, textAlign = align ?: base.textAlign, lineHeightStyle = base.lineHeightStyle ?: CentredLines),
        maxLines = linesWithinReach(text.length, base, maxLines),
        overflow = overflow,
        onTextLayout = onTextLayout,
    )
}

@Composable
fun Text(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    size: TextSize = TextSize.Sm,
    weight: FontWeight = FontWeight.Normal,
    color: Color = LocalForeground.current,
    style: TextStyle? = null,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Ellipsis,
    align: TextAlign? = null,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
    onTextLayout: ((TextLayoutResult) -> Unit)? = null,
) {
    val base = style ?: Theme.ui(size, weight)
    BasicText(
        text = text,
        modifier = if (text.length < LONG_LINE) modifier else Modifier.withinReach(holdsLines = true).then(modifier),
        style = base.copy(color = color, textAlign = align ?: base.textAlign, lineHeightStyle = base.lineHeightStyle ?: CentredLines),
        maxLines = linesWithinReach(text.length, base, maxLines),
        overflow = overflow,
        inlineContent = inlineContent,
        onTextLayout = onTextLayout,
    )
}

/** The lines shown of a text that may be longer than a layout can be tall. */
@Composable
fun linesWithinReach(length: Int, style: TextStyle, maxLines: Int = Int.MAX_VALUE): Int {
    if (length < LONG_TEXT) return maxLines
    val height = when {
        style.lineHeight.isSp -> style.lineHeight
        style.fontSize.isSp -> style.fontSize * 2
        else -> return maxLines
    }
    val line = with(LocalDensity.current) { height.toPx() }
    return minOf(maxLines, (LARGEST_SIZE / line).toInt())
}

/** The characters a text has before its one line, or all its lines, could be past what Compose holds. */
private const val LONG_LINE = 2_000
private const val LONG_TEXT = 50_000

/**
 * How text sits on lines taller than it, unless its style says otherwise: in their middle, without the room over the
 * first line and under the last, so that what pads it pads it from the letters.
 */
val CentredLines = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both)

/** The style of prose: each of its lines reads the way its first letter does, right to left or left to right, and starts at the same side either way. */
val proseStyle: TextStyle
    @Composable get() = TextStyle(
        textDirection = TextDirection.Content,
        textAlign = if (LocalLayoutDirection.current == LayoutDirection.Ltr) TextAlign.Left else TextAlign.Right,
    )

/** The style with every line `height` tall, given as on the Mac, its text centred in it, the first and the last too. */
fun TextStyle.lined(height: Float): TextStyle = lined(scaled(height).sp)

/** The style with every line `height` tall, already enlarged, its text centred in it. */
fun TextStyle.lined(height: TextUnit): TextStyle = copy(
    lineHeight = height,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
)
