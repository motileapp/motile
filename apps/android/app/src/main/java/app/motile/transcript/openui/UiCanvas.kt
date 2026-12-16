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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.motile.core.UiCanvas
import app.motile.core.UiNode
import app.motile.transcript.canvas.SceneView
import app.motile.ui.fadesHiddenSides
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlin.math.roundToInt

/** A Chart, an Svg or a formula, painted from core's scene. */
@Composable
fun UiCanvasView(node: UiNode, canvas: UiCanvas) {
    when {
        canvas.kind != "Math" -> UiScene(node, canvas)
        ((canvas.props as? JsonObject)?.get("inline") as? JsonPrimitive)?.booleanOrNull == true -> UiInlineMath(node, canvas)
        else -> UiBlockMath(node, canvas)
    }
}

/**
 * A chart or a drawing, laid out at the width the view is given: a chart fills it, a drawing is centred in it.
 * A scene wider than it scrolls sideways, from its end where core says so.
 */
@Composable
private fun UiScene(node: UiNode, canvas: UiCanvas) {
    val density = LocalDensity.current
    var width by remember { mutableFloatStateOf(0f) }
    val scene = if (width > 0) rememberScene(canvas, width, LocalUiTextSize.current) else null
    Box(Modifier.fillMaxWidth().onSizeChanged { width = it.width / density.density }, contentAlignment = Alignment.TopCenter) {
        val laid = scene ?: return@Box
        if (laid.scene.width <= width + 0.5f) {
            SceneView(laid, Modifier.uiNode(node))
            return@Box
        }
        val fromEnd = laid.scene.scrollsFromEnd
        val scroll = remember(laid.scene.width, width, fromEnd) { ScrollState(if (fromEnd) Int.MAX_VALUE else 0) }
        // The scene is laid out left to right in every locale, so its scroll is too.
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            Box(Modifier.fillMaxWidth().fadesHiddenSides(scroll).horizontalScroll(scroll)) {
                SceneView(laid, Modifier.uiNode(node), scrubs = false, shown = { scroll.value..scroll.value + scroll.viewportSize })
            }
        }
    }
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
private fun UiInlineMath(node: UiNode, canvas: UiCanvas) {
    val scene = rememberScene(canvas, LocalUiExtent.current.column, LocalUiTextSize.current)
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
