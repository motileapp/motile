package app.motile.composer

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import app.motile.LocalStore
import app.motile.core.LocalComposerScope
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.floatingHeight
import app.motile.theme.symbolSide
import app.motile.usage.color
import app.motile.thread.effortSymbol
import app.motile.ui.ActionButton
import app.motile.ui.AgentIcon
import app.motile.ui.ButtonVariant
import kotlin.math.PI
import kotlin.math.max
import kotlin.math.roundToInt

private val sideInset = 14.dp
private val topInset = 4.dp
/** Collapsed, the text's words start this far from the attach button's circle. */
private val attachGap = 4.dp
private val collapsedTextStart = floatingHeight - ComposerView.edge + attachGap - ComposerText.horizontalInset

/**
 * Places the composer's text and the row of its buttons. Collapsed, they are one line: the text between the button
 * that attaches and the row's settings, then compact, beside the one that sends. Otherwise the text is above the row.
 * The row is told how far it is collapsed, for its settings to slide between the two.
 */
@Composable
fun ComposerRows(collapsed: Boolean, micRoom: Dp = 0.dp, text: @Composable () -> Unit, controls: @Composable (compactness: Float) -> Unit) {
    val expanded by animateFloatAsState(if (collapsed) 0f else 1f, tween(220, easing = FastOutSlowInEasing), label = "rows")
    Layout(contents = listOf(text, { controls(1 - expanded) }, { SettingsRoom() })) { (texts, rows, rooms), constraints ->
        val width = constraints.maxWidth
        val room = rooms.first().measure(Constraints())
        val leading = lerp(collapsedTextStart.toPx(), sideInset.toPx(), expanded)
        val trailing = lerp(ComposerView.sendRoom.toPx() + micRoom.toPx() + room.width, sideInset.toPx(), expanded)
        val textWidth = max(0, (width - leading - trailing).roundToInt())
        val textPlaced = texts.first().measure(Constraints(minWidth = textWidth, maxWidth = textWidth))
        val row = rows.first().measure(Constraints(minWidth = width, maxWidth = width))
        val oneLine = max(textPlaced.height, row.height)
        val twoLines = topInset.toPx() + textPlaced.height + row.height
        val height = lerp(oneLine.toFloat(), twoLines, expanded).roundToInt()
        layout(width, height) {
            row.place(0, height - row.height)
            val y = lerp((height - textPlaced.height) / 2f, topInset.toPx(), expanded)
            textPlaced.place(leading.roundToInt(), y.roundToInt())
        }
    }
}

/**
 * The row of the composer's buttons: the one that attaches, the thread's settings, the microphone and the ones that stop
 * and send. While it records, the settings give way to the voice, the plus turns into the cross and the microphone into the
 * way to stop. Collapsed, the text is in the middle of the row and the settings are compact.
 */
@Composable
fun ComposerTouchControls(compactness: Float) {
    val dictation = LocalStore.current.dictation
    val dictating = dictation.phase(LocalComposerScope.current) != null
    Row(verticalAlignment = Alignment.CenterVertically) {
        ComposerLeadingButton(dictating)
        AnimatedContent(
            dictating, Modifier.weight(1f),
            transitionSpec = {
                if (targetState) fadeIn(tween(250)) togetherWith fadeOut(tween(250)) else EnterTransition.None togetherWith ExitTransition.None
            },
            label = "dictation",
        ) { recording ->
            if (recording) return@AnimatedContent DictationBar()
            Box(Modifier.fillMaxWidth().padding(start = 8.dp), contentAlignment = Alignment.CenterEnd) { Settings(compactness) }
        }
        if (dictation.available) ComposerMicButton()
        ComposerSendButtons()
    }
}

/** A narrow row names the model without its account, then leaves out the server, then the effort, so that the send button always has its place. */
@Composable
private fun Settings(compactness: Float) {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val label = store.composerModelLabel(scope)
    val short = store.composerModel(scope)?.shortName ?: label
    FirstThatFits(
        Modifier,
        { SettingsButton(label, effortShown = true, server = true, compactness) },
        { SettingsButton(short, effortShown = true, server = true, compactness) },
        { SettingsButton(short, effortShown = true, server = false, compactness) },
        { SettingsButton(short, effortShown = false, server = false, compactness) },
    )
}

/** As wide as the settings are compact, measured and never shown, for the collapsed text to end before them. */
@Composable
private fun SettingsRoom() {
    val store = LocalStore.current
    SettingsButton(store.composerModelLabel(LocalComposerScope.current), effortShown = true, server = true, compactness = 1f)
}

/**
 * The model's name with its symbol, the effort, how full the context is and the server, which opens the thread's
 * settings. Compact, only the symbols and the server, all muted, which slide into place as it opens.
 */
@Composable
private fun SettingsButton(title: String, effortShown: Boolean, server: Boolean, compactness: Float) {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val model = store.composerModel(scope)
    val effort = store.composerEffort(scope)?.takeIf { effortShown && it.isNotEmpty() }?.let(::effortSymbol)
    val muted = LocalPalette.current.mutedStrongerForeground
    val logo: (@Composable () -> Unit)? = model?.let { { AgentIcon(it.agent, muted = compactness) } }
    val fill = store.composerContextFill(scope)
    val ring: (@Composable () -> Unit)? = fill.usedPercent?.let {
        { ContextRing(it, lerp(fill.tone.color, muted, compactness), ControlSize.Regular.smallSymbol) }
    }
    val inert = compactness > 0f
    Box(if (inert) Modifier else Modifier.semantics { contentDescription = "Thread settings" }) {
        ActionButton(
            title, picture = logo, detail = effort, detailMark = ring, place = store.composerServer(scope)?.shortName?.takeIf { server },
            proxied = store.composerProxied(scope), pinned = store.composerPinned(scope), variant = ButtonVariant.Ghost, gap = 5.dp,
            compactness = compactness, inert = inert,
        ) { store.openThreadSettings(scope) }
    }
}

/**
 * How full the context window is: a ring drawn as a Lucide circle, 22 wide with its stroke in a
 * square of 24. An arc in `color` runs from the top round clockwise, and the rest of the ring is an
 * arc a step quieter than the dots beside it, apart from it by [RingSplit] at both ends.
 */
@Composable
fun ContextRing(usedPercent: Double, color: Color, size: IconSize) {
    val track = LocalPalette.current.mutedStrongestPlusForeground
    val used = (usedPercent / 100).toFloat().coerceIn(0f, 1f)
    Canvas(Modifier.size(symbolSide(size))) {
        val line = this.size.width / 12
        val inset = this.size.width / 24 + line / 2
        val topLeft = Offset(inset, inset)
        val circle = Size(this.size.width - inset * 2, this.size.height - inset * 2)
        val half = (RingSplit.toPx() + line) / 2 / (PI.toFloat() * circle.width)
        val arcs = when {
            used <= 0f -> listOf(Triple(0f, 1f, track))
            used >= 1f -> listOf(Triple(0f, 1f, color))
            else -> listOf(Triple(half, used - half, color), Triple(used + half, 1 - half, track))
        }
        for ((start, end, tint) in arcs) {
            val from = if (end > start) start else (start + end) / 2
            val sweep = maxOf(end - from, 0.0001f)
            drawArc(tint, -90f + 360f * from, 360f * sweep, useCenter = false, topLeft = topLeft, size = circle, style = Stroke(line, cap = StrokeCap.Round))
        }
    }
}

/** Between the context ring's two arcs, from one round end to the other. */
private val RingSplit = 1.dp
