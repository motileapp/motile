package app.motile.transcript.openui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.LayoutModifier
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.motile.core.UiCanvas
import app.motile.core.UiNode
import app.motile.transcript.canvas.Canvases
import app.motile.transcript.canvas.CanvasScene
import app.motile.transcript.canvas.SceneView
import app.motile.ui.fadesHiddenSides
import app.motile.ui.reachPx
import app.motile.ui.withinReach
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.floatOrNull
import kotlin.math.roundToInt

/** A Chart, an Svg or a formula, painted from core's scene; `inRow`, right in a row, which gives it its width. */
@Composable
fun UiCanvasView(node: UiNode, canvas: UiCanvas, inRow: Boolean = false) {
    when {
        canvas.kind != "Math" -> UiScene(node, canvas, inRow)
        canvas.isInlineMath -> UiInlineMath(node, rememberScene(canvas, LocalUiExtent.current.column, LocalUiTextSize.current))
        else -> UiBlockMath(node, canvas)
    }
}

/** A formula that lies on a line of text. */
internal val UiCanvas.isInlineMath: Boolean
    get() = kind == "Math" && ((props as? JsonObject)?.get("inline") as? JsonPrimitive)?.booleanOrNull == true

/**
 * A chart or a drawing, laid out at the width the view is given: a chart fills it, a drawing is centred in it.
 * A scene wider than it scrolls sideways, from its end where core says so.
 */
@Composable
private fun UiScene(node: UiNode, canvas: UiCanvas, inRow: Boolean) {
    val density = LocalDensity.current
    var width by remember { mutableFloatStateOf(0f) }
    val scene = if (width > 0) rememberScene(canvas, width, LocalUiTextSize.current, sized = inRow) else null
    val own = if (canvas.kind == "Svg") rememberDrawingWidth(canvas, LocalUiExtent.current.column) else null
    Box(Modifier.withinReach(holdsLines = true).asksForRow(own, inCell = Modifier.cellWidth(canvas)).fillMaxWidth().onSizeChanged { width = it.width / density.density }, contentAlignment = Alignment.TopCenter) {
        val laid = scene ?: return@Box
        if (laid.scene.width <= width + 0.5f) {
            SceneView(laid, Modifier.uiNode(node))
            return@Box
        }
        val fromEnd = laid.scene.scrollsFromEnd
        val scroll = remember(laid.scene.width, width, fromEnd) { ScrollState(if (fromEnd) Int.MAX_VALUE else 0) }
        // The scene is laid out left to right in every locale, so its scroll is too.
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            Box(Modifier.uiNode(node).fillMaxWidth().fadesHiddenSides(scroll).horizontalScroll(scroll)) {
                SceneView(laid, scrubs = false, shown = { scroll.value..scroll.value + scroll.viewportSize })
            }
        }
    }
}

/** How wide core draws an Svg in a column `column` wide, worked out once a row asks; none for one as wide as its column. */
@Composable
private fun rememberDrawingWidth(canvas: UiCanvas, column: Float): Lazy<Float?> {
    val frame = (canvas.props as? JsonObject).orEmpty().filterKeys { it == "width" || it == "viewBox" }
    return remember(frame, column) {
        lazy(LazyThreadSafetyMode.NONE) { Canvases.width(canvas.kind, JsonObject(frame), column)?.takeIf { it < column } }
    }
}

/** Whether a component is in a table's cell, whose column takes its width from it. */
val LocalUiInCell = staticCompositionLocalOf { false }

/** What fills any width asks of its column in a table: 120 to 240. */
val anyCellWidth: Modifier = CellWidth(least = 120f, most = 240f)

/** What a chart or a drawing asks of its column in a table: its own width, or 120 to 240. The scene's would follow the column it is laid out in. */
private fun Modifier.cellWidth(canvas: UiCanvas): Modifier {
    val own = ((canvas.props as? JsonObject)?.get("width") as? JsonPrimitive)?.floatOrNull?.takeIf { canvas.kind == "Svg" }
    return then(if (own == null) anyCellWidth else CellWidth(least = own, most = own))
}

private data class CellWidth(val least: Float, val most: Float) : LayoutModifier {
    override fun MeasureScope.measure(measurable: Measurable, constraints: Constraints): MeasureResult {
        val placeable = measurable.measure(constraints)
        return layout(placeable.width, placeable.height) { placeable.place(0, 0) }
    }

    override fun IntrinsicMeasureScope.minIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = reachPx(least).roundToInt()
    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurable: IntrinsicMeasurable, height: Int): Int = reachPx(most).roundToInt()
    override fun IntrinsicMeasureScope.minIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = measurable.minIntrinsicHeight(width)
    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurable: IntrinsicMeasurable, width: Int): Int = measurable.maxIntrinsicHeight(width)
}

/** A formula on its own line: centred, 4 from what is around it, scrolling sideways when wider than the column. */
@Composable
private fun UiBlockMath(node: UiNode, canvas: UiCanvas) {
    val scene = rememberScene(canvas, LocalUiExtent.current.column, LocalUiTextSize.current)
    Box(Modifier.uiNode(node).fillMaxWidth().padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
        Box(Modifier.horizontalScroll(rememberScrollState())) { scene?.let { SceneView(it) } }
    }
}

/** A formula in a text, in its colour, its baseline on the text's. */
@Composable
internal fun UiInlineMath(node: UiNode, scene: CanvasScene?) {
    val baseline = scene?.scene?.baseline
    Box(
        Modifier.uiNode(node).layout { measurable, constraints ->
            val placeable = measurable.measure(constraints)
            val lines = baseline?.let { mapOf<AlignmentLine, Int>(FirstBaseline to (it * density).roundToInt()) } ?: emptyMap()
            layout(placeable.width, placeable.height, lines) { placeable.place(0, 0) }
        },
    ) {
        scene?.let { SceneView(it) }
    }
}
