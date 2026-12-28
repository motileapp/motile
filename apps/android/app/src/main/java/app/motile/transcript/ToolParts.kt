package app.motile.transcript

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.motile.core.JSON
import app.motile.core.bool
import app.motile.core.ints
import app.motile.core.optionalInt
import app.motile.core.optionalInts
import app.motile.core.optionalString
import app.motile.core.string
import app.motile.platform.scaled
import app.motile.theme.LocalPalette
import app.motile.theme.LocalRow
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.CentredLines
import app.motile.ui.Text
import app.motile.ui.edgeFade
import app.motile.ui.withinReach
import kotlin.math.roundToInt

/** A part of what an opened tool call shows, as the core makes it. */
class ToolPart(json: JSON) {
    enum class Kind { Command, Code, Output, Diff, Text }

    val kind = when (json.string("kind")) {
        "command" -> Kind.Command
        "code" -> Kind.Code
        "output" -> Kind.Output
        "diff" -> Kind.Diff
        else -> Kind.Text
    }
    private val words = json.string("text")
    private val spans = json.optionalInts("spans")
    private val styles = json.ints("styles")
    private val failed = json.bool("failed")

    /** The number of each line of a file, a line each. */
    val gutter = json.optionalString("gutter")
    val exitCode = json.optionalInt("exit_code")

    /** It has code that came without highlighting. */
    val uncoloured = spans == null && json.string("language").isNotEmpty()

    val text = Typeset { palette ->
        when (kind) {
            Kind.Diff -> Typesetter.diff(words, palette)
            Kind.Output -> Typesetter.printed(words, if (failed) palette.destructive else palette.mutedForeground, styles, palette)
            else -> Typesetter.code(words, spans ?: IntArray(0), palette)
        }
    }
}

private const val PROMPT = "$ "

private object ToolPartRow {
    val tallestBox = scaled(320f).dp
    /** How many lines of a command show until the user opens it. */
    const val COMMAND_LINES = 8
    val side = 12.dp
    val padding = 8.dp
    val buttonInset = 4.dp
    val style: TextStyle get() = Theme.smallMono.copy(lineHeight = Theme.codeLineHeight, lineHeightStyle = CentredLines)
}

/**
 * Draws a part of an opened tool call: a command on its strip, or a text under it, which scrolls in its own box when it is
 * code or an output longer than the box. An output that still grows is `followed` at its end, unless the user scrolled away
 * from it.
 */
@Composable
fun ToolPartView(part: ToolPart, followed: Boolean, open: Boolean, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    when (part.kind) {
        ToolPart.Kind.Command -> CommandStrip(part, open, onToggle)
        ToolPart.Kind.Code, ToolPart.Kind.Output -> OutputBox(part, followed && part.kind == ToolPart.Kind.Output)
        ToolPart.Kind.Diff, ToolPart.Kind.Text -> SelectionContainer(Modifier.padding(horizontal = ToolPartRow.side, vertical = ToolPartRow.padding)) {
            Text(part.text.get(palette), style = ToolPartRow.style)
        }
    }
}

@Composable
private fun CommandStrip(part: ToolPart, open: Boolean, onToggle: () -> Unit) {
    val palette = LocalPalette.current
    val style = ToolPartRow.style
    val text = remember(part, palette) { part.text.get(palette) }
    val exit = part.exitCode?.let { "exit $it" }
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(Modifier.fillMaxWidth().background(LocalSurface.current.color(Surface.Layer.Control))) {
        val width = constraints.maxWidth
        /** Where a long command is cut, or nothing for one that shows whole. */
        val end = with(LocalDensity.current) {
            remember(text, exit, style, width, density, fontScale) {
                val beside = listOfNotNull(PROMPT, exit).sumOf { measurer.measure(it, style).size.width } +
                    ToolPartRow.side.roundToPx() * (if (exit == null) 2 else 3)
                measurer.measure(text, style, constraints = Constraints(maxWidth = maxOf(0, width - beside)))
                    .takeIf { it.lineCount > ToolPartRow.COMMAND_LINES }?.getLineBottom(ToolPartRow.COMMAND_LINES - 1)?.roundToInt()
            }
        }
        Column {
            Row(
                Modifier.padding(
                    start = ToolPartRow.side, top = ToolPartRow.padding, end = ToolPartRow.side, bottom = if (end != null) 0.dp else ToolPartRow.padding,
                ),
            ) {
                BasicText(PROMPT, style = style.copy(color = palette.mutedStrongerForeground), softWrap = false)
                val cut = if (end != null && !open) Modifier.edgeFade(above = { 0f }, below = { Float.MAX_VALUE }).clipToBounds().cutAt(end) else Modifier
                SelectionContainer(Modifier.weight(1f).then(cut)) { Text(text, style = style) }
                exit?.let { BasicText(it, Modifier.padding(start = ToolPartRow.side), style = style.copy(color = palette.destructive), softWrap = false) }
            }
            if (end == null) return@Column
            // It lies on the strip, so it lights a step above it.
            CompositionLocalProvider(LocalRow provides Surface.Layer.Control) {
                ActionButton(
                    if (open) "Show Less" else "Show More", variant = ButtonVariant.Ghost, expanded = open,
                    padding = ToolPartRow.side - ToolPartRow.buttonInset, margin = PaddingValues(ToolPartRow.buttonInset), onClick = onToggle,
                )
            }
        }
    }
}

@Composable
private fun OutputBox(part: ToolPart, followed: Boolean) {
    val palette = LocalPalette.current
    val style = ToolPartRow.style
    val text = remember(part, palette) { part.text.get(palette) }
    val scroll = rememberScrollState()
    FollowsEnd(scroll, followed)
    val box = Modifier.fillMaxWidth().heightIn(max = ToolPartRow.tallestBox).verticalScroll(scroll)
    val inside = PaddingValues(horizontal = ToolPartRow.side, vertical = ToolPartRow.padding)
    SelectionContainer {
        if (part.kind == ToolPart.Kind.Output) {
            Text(text, box.padding(inside), style = style)
        } else {
            Row(box.horizontalScroll(rememberScrollState()).padding(inside)) {
                part.gutter?.let { numbers ->
                    DisableSelection {
                        BasicText(numbers, Modifier.padding(end = ToolPartRow.side), style = style.copy(color = palette.mutedStrongerForeground), softWrap = false)
                    }
                }
                BasicText(text, Modifier.withinReach(holdsLines = true), style = style, softWrap = false)
            }
        }
    }
}

/** Keeps what grows at its end until the user scrolls back from there, and again once they return to it. */
@Composable
private fun FollowsEnd(scroll: ScrollState, followed: Boolean) {
    var atEnd by remember(scroll) { mutableStateOf(true) }
    LaunchedEffect(scroll) {
        snapshotFlow { scroll.value }.collect { atEnd = !scroll.canScrollForward || (atEnd && !scroll.lastScrolledBackward) }
    }
    // What came with the call's end is still scrolled to.
    var follows by remember(scroll) { mutableStateOf(followed) }
    if (followed) follows = true
    LaunchedEffect(scroll.maxValue, follows) {
        if (follows && atEnd) scroll.scrollTo(scroll.maxValue)
    }
}

/** Lays the content out whole and shows its first `height` pixels. */
private fun Modifier.cutAt(height: Int): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    layout(placeable.width, minOf(placeable.height, height)) { placeable.place(0, 0) }
}
