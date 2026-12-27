package app.motile.transcript.canvas

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.takeOrElse
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import app.motile.core.Native
import app.motile.core.json
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.Theme
import app.motile.ui.DropdownCard
import app.motile.ui.Text
import app.motile.ui.lined
import app.motile.ui.sizeWithinReach
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject

/** Lays canvas components out through the core: Chart, Svg, Math, Celebration and Flashcard. */
object Canvases {
    /** Core's scene for the component at a column `width`, or `sized` to it by a row, ready to paint. Blocks: call it off the main thread. */
    fun layout(kind: String, props: JsonObject, width: Float, textSize: Float, text: CanvasText, sized: Boolean = false): CanvasScene? {
        val input = json("kind" to kind, "props" to props, "width" to width, "text_size" to textSize, "sized" to sized).toString()
        val scene = Scene.parse(Native.uiLayout(input)) ?: return null
        return CanvasScene(scene, text)
    }

    /** How wide core lays the component out in a column `column` wide. Quick for props without a drawing's shapes. */
    fun width(kind: String, props: JsonObject, column: Float): Float? =
        Scene.parse(Native.uiLayout(json("kind" to kind, "props" to props, "width" to column).toString()))?.width

    suspend fun laidOut(kind: String, props: JsonObject, width: Float, textSize: Float, text: CanvasText, sized: Boolean): CanvasScene? =
        withContext(Dispatchers.Default) { layout(kind, props, width, textSize, text, sized) }
}

/** The taps anywhere in the window, where they land in its root, which let go of the scenes they miss. */
object SceneTaps {
    val taps = MutableSharedFlow<Offset>(extraBufferCapacity = 1)
}

/** Tells [SceneTaps] of every tap on what it wraps, which should be the window's root, leaving the tap to what it lands on. */
fun Modifier.watchingSceneTaps(): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        while (true) {
            val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
            if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) return@awaitEachGesture
            if (change.pressed) continue
            SceneTaps.taps.tryEmit(change.position)
            return@awaitEachGesture
        }
    }
}

/** The text styles of the legend and the tooltip, as LAYOUT.md names them. */
private object CanvasType {
    val caption: TextStyle get() = Theme.programUi(12f).lined(18f)
    val captionTitle: TextStyle get() = Theme.programUi(12f, FontWeight.SemiBold).lined(18f)
    val readout: TextStyle get() = Theme.programDigits(12f, FontWeight.Medium).lined(18f)
    val small: TextStyle get() = Theme.programUi(13f).lined(20f)
    val share: TextStyle get() = Theme.programDigits(13f, FontWeight.Medium).lined(20f)
}

private object Legend {
    val dot = 8.dp
    val chartTop = 10.dp
    val chartDotGap = 7.dp
    val chartItemGap = 16.dp
    val chartLineGap = 6.dp
    val pieGap = 24.dp
    val pieRowGap = 9.dp
    val pieDotGap = 8.dp
    val pieShareGap = 8.dp
    val pieColumn = 240.dp
}

/**
 * How tall the view of a scene is in a column `width` wide: the scene's own height, and its legend's
 * under it or beside it. Measures off the main thread, as the view lays the legend out.
 */
fun sceneHeight(scene: Scene, width: Float, text: CanvasText): Float = with(text.density) {
    val legend = scene.legend ?: return scene.height
    val widthPx = (width * density).roundToInt()
    when {
        !legend.isPie -> scene.height + (Legend.chartTop.roundToPx() + chartLegendHeight(legend, widthPx, text)) / density
        !legend.beside -> scene.height + (Legend.pieGap.roundToPx() + pieLegendHeight(legend, pieColumn(widthPx), text)) / density
        else -> {
            val column = pieColumn(widthPx - scene.width.dp.roundToPx() - Legend.pieGap.roundToPx())
            max(scene.height, pieLegendHeight(legend, column, text) / density)
        }
    }
}

private fun chartLegendHeight(legend: SceneLegend, width: Int, text: CanvasText): Int = with(text.density) {
    val dot = Legend.dot.roundToPx()
    val items = legend.entries.map { text.measure(it.label, CanvasType.caption, wraps = false).size }
    val gap = Legend.chartItemGap.roundToPx()
    var lines = 0
    var height = 0
    var lineWidth = 0
    var lineHeight = 0
    for (size in items) {
        val itemWidth = dot + Legend.chartDotGap.roundToPx() + size.width
        val itemHeight = max(dot, size.height)
        if (lines > 0 && lineWidth + gap + itemWidth <= width) {
            lineWidth += gap + itemWidth
            lineHeight = max(lineHeight, itemHeight)
            continue
        }
        height += lineHeight
        lines += 1
        lineWidth = itemWidth
        lineHeight = itemHeight
    }
    height + lineHeight + (lines - 1).coerceAtLeast(0) * Legend.chartLineGap.roundToPx()
}

private fun pieLegendHeight(legend: SceneLegend, width: Int, text: CanvasText): Int = with(text.density) {
    val dot = Legend.dot.roundToPx()
    val rows = legend.entries.map { entry ->
        val share = text.measure(entry.share.orEmpty(), CanvasType.share, wraps = false).size
        val room = width - dot - Legend.pieDotGap.roundToPx() - Legend.pieShareGap.roundToPx() - share.width
        val label = text.measure(entry.label, CanvasType.small, room.coerceAtLeast(0)).size
        maxOf(pieDotTop() + dot, label.height, share.height)
    }
    rows.sum() + (rows.size - 1).coerceAtLeast(0) * Legend.pieRowGap.roundToPx()
}

/** A pie legend's column in `room` pixels: at most [Legend.pieColumn] wide. */
private fun Density.pieColumn(room: Int): Int = min(room.coerceAtLeast(0), Legend.pieColumn.roundToPx())

/** A pie legend's dot stands centred on the first line of its label. */
private fun Density.pieDotTop(): Int = ((CanvasType.small.lineHeight.toPx() - Legend.dot.roundToPx()) / 2f).roundToInt()

/**
 * A canvas scene, laid out at the view's density, on the surface it lies in, with its legend:
 * `canvas.scene`'s size without one, the column's width with one, `sceneHeight` tall. A tap lights
 * the hit under it and shows its tooltip, a sideways drag moves it along where it `scrubs` (in a
 * scroll that moves it, the drag is the scroll's), a tap on it again, anywhere else or a scroll
 * hides it; an upward or downward drag is the transcript's. `current` is the text's colour around it.
 */
@Composable
fun SceneView(
    canvas: CanvasScene,
    modifier: Modifier = Modifier,
    current: Color = LocalForeground.current,
    scrubs: Boolean = true,
    shown: (() -> IntRange)? = null,
) {
    val palette = LocalPalette.current
    val colors = SceneColors(palette, LocalDark.current, LocalSurface.current, current.takeOrElse { palette.foreground })
    val scene = canvas.scene
    val described = scene.label?.let { label -> modifier.clearAndSetSemantics { contentDescription = label; role = Role.Image } } ?: modifier
    val legend = scene.legend
    when {
        legend == null -> ScenePlot(canvas, colors, described, scrubs, shown)
        legend.isPie && legend.beside -> Row(described.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            ScenePlot(canvas, colors)
            Spacer(Modifier.width(Legend.pieGap))
            PieLegend(legend, colors, Modifier.weight(1f).widthIn(max = Legend.pieColumn))
        }
        legend.isPie -> Column(described.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            ScenePlot(canvas, colors)
            PieLegend(legend, colors, Modifier.padding(top = Legend.pieGap).widthIn(max = Legend.pieColumn).fillMaxWidth())
        }
        else -> Column(described.fillMaxWidth()) {
            ScenePlot(canvas, colors)
            ChartLegend(legend, colors, Modifier.fillMaxWidth().padding(top = Legend.chartTop))
        }
    }
}

@Composable
private fun ScenePlot(
    canvas: CanvasScene,
    colors: SceneColors,
    modifier: Modifier = Modifier,
    scrubs: Boolean = true,
    shown: (() -> IntRange)? = null,
) {
    val scene = canvas.scene
    var lit by remember(canvas) { mutableStateOf<Int?>(null) }
    var bounds by remember { mutableStateOf(Rect.Zero) }
    LaunchedEffect(canvas) { SceneTaps.taps.collect { if (!bounds.contains(it)) lit = null } }
    if (shown != null) LaunchedEffect(canvas) { snapshotFlow { shown() }.drop(1).collect { lit = null } }
    val size = LocalDensity.current.sizeWithinReach(scene.width, scene.height)
    Box(modifier.size(size).onGloballyPositioned { bounds = it.boundsInRoot() }) {
        Canvas(
            Modifier
                .size(size)
                .then(if (scene.hits.isEmpty()) Modifier else Modifier.pointerInput(canvas, scrubs) {
                    fun at(position: Offset) = scene.hit(position.x / density, position.y / density)
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val slop = viewConfiguration.touchSlop
                        var moved = Offset.Zero
                        var dragging = false
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
                            if (!change.pressed) {
                                if (!dragging) lit = at(change.position).takeIf { it != lit }
                                return@awaitEachGesture
                            }
                            if (dragging) {
                                change.consume()
                                lit = at(change.position) ?: lit
                                continue
                            }
                            if (change.isConsumed) return@awaitEachGesture
                            moved += change.positionChange()
                            if (abs(moved.x) > slop && abs(moved.x) >= abs(moved.y)) {
                                if (!scrubs) return@awaitEachGesture
                                dragging = true
                                change.consume()
                                lit = at(change.position) ?: lit
                            } else if (abs(moved.y) > slop) {
                                return@awaitEachGesture
                            }
                        }
                    }
                }),
        ) { paintScene(canvas, colors, lit) }
        lit?.let { scene.hits.getOrNull(it) }?.let { Tooltip(it, colors, scene, shown) }
    }
}

/**
 * A hit's tooltip, in the popover's look, beside what it tells of as [SceneHit.Tip] places it, kept inside the scene and
 * the part of it `shown` sideways, in pixels, on the other side of a rectangle's hit where only that side has room;
 * taking no presses.
 */
@Composable
private fun Tooltip(hit: SceneHit, colors: SceneColors, scene: Scene, shown: (() -> IntRange)?) {
    val tip = hit.tip
    val palette = colors.palette
    DropdownCard(
        Modifier
            .zIndex(1f)
            .layout { measurable, _ ->
                val placeable = measurable.measure(Constraints())
                val near = tip.x.dp.roundToPx()
                val preferred = if (tip.left) near - placeable.width else near
                val y = tip.y.dp.roundToPx()
                val sideways = shown?.invoke() ?: 0..scene.width.dp.roundToPx()
                val fits = { left: Int -> left >= sideways.first && left + placeable.width <= sideways.last }
                val region = hit.region as? SceneHit.Region.Rect
                val flipped = region?.let { (2 * (it.x + it.width / 2)).dp.roundToPx() - preferred - placeable.width }
                val x = if (!fits(preferred) && flipped != null && fits(flipped)) flipped else preferred
                val right = sideways.last - placeable.width
                val bottom = scene.height.dp.roundToPx() - placeable.height
                layout(0, 0) { placeable.place(max(sideways.first, min(x, right)), max(0, min(y, bottom))) }
            }
            .widthIn(min = 72.dp)
            .width(IntrinsicSize.Max),
        radius = Radius.lg,
    ) {
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp, horizontal = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(tip.title, style = CanvasType.captionTitle, color = palette.foreground)
            for (row in tip.rows) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    row.color?.let { color ->
                        Dot(colors.of(color))
                        Spacer(Modifier.width(6.dp))
                    }
                    if (row.name.isNotEmpty()) {
                        Text(row.name, style = CanvasType.caption, color = palette.mutedForeground)
                        Spacer(Modifier.weight(1f).widthIn(min = 8.dp))
                    }
                    Text(row.value, style = CanvasType.readout, color = palette.foreground)
                }
            }
        }
    }
}

@Composable
private fun Dot(color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(Legend.dot).background(color, CircleShape))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ChartLegend(legend: SceneLegend, colors: SceneColors, modifier: Modifier) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(Legend.chartItemGap),
        verticalArrangement = Arrangement.spacedBy(Legend.chartLineGap),
    ) {
        for (entry in legend.entries) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Dot(colors.of(entry.color))
                Spacer(Modifier.width(Legend.chartDotGap))
                Text(entry.label, style = CanvasType.caption, color = colors.palette.mutedForeground, maxLines = 1)
            }
        }
    }
}

@Composable
private fun PieLegend(legend: SceneLegend, colors: SceneColors, modifier: Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Legend.pieRowGap)) {
        for (entry in legend.entries) {
            Row {
                Box(Modifier.layout { measurable, constraints ->
                    val placeable = measurable.measure(constraints)
                    val top = pieDotTop()
                    layout(placeable.width, top + placeable.height) { placeable.place(0, top) }
                }) { Dot(colors.of(entry.color)) }
                Spacer(Modifier.width(Legend.pieDotGap))
                Text(entry.label, Modifier.weight(1f), style = CanvasType.small, color = colors.palette.foreground)
                Spacer(Modifier.width(Legend.pieShareGap))
                Text(entry.share.orEmpty(), style = CanvasType.share, color = colors.palette.foreground, maxLines = 1)
            }
        }
    }
}
