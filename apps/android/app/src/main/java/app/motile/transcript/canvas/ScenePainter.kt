package app.motile.transcript.canvas

import android.content.Context
import android.graphics.BlurMaskFilter
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.drawText
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.sp
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Surface
import app.motile.theme.at
import app.motile.R
import app.motile.ui.drawGlyph
import java.util.IdentityHashMap
import kotlin.math.ceil

/** Measures text off the main thread at one density, for scenes and the legends around them. */
class CanvasText(context: Context, val density: Density) {
    private val measurer = TextMeasurer(createFontFamilyResolver(context), density, LayoutDirection.Ltr, cacheSize = 0)

    /** One line that doesn't `wrap` is cut short with "…" where it is wider than `width`. */
    fun measure(text: String, style: TextStyle, width: Int = Constraints.Infinity, wraps: Boolean = true): TextLayoutResult =
        measure(AnnotatedString(text), style, width, wraps)

    @Synchronized
    fun measure(text: AnnotatedString, style: TextStyle, width: Int = Constraints.Infinity, wraps: Boolean = true): TextLayoutResult =
        measurer.measure(
            text, style, softWrap = wraps, maxLines = if (wraps) Int.MAX_VALUE else 1, constraints = Constraints(maxWidth = width),
            overflow = if (wraps) TextOverflow.Clip else TextOverflow.Ellipsis,
        )

    companion object {
        private val made = HashMap<Density, CanvasText>()

        /** The one for the density, made the first time. */
        @Synchronized
        fun of(context: Context, density: Density): CanvasText = made.getOrPut(density) { CanvasText(context.applicationContext, density) }
    }
}

private val lucide = FontFamily(Font(R.font.lucide))

/** A character of the Private Use Area, which is a Lucide icon in a text. */
private fun Char.isIcon() = this in '\uE000'..'\uF8FF'

/** The text with its icons in Lucide's font, which keeps their room, and unseen: they are drawn apart. */
private fun withIcons(text: String): AnnotatedString = AnnotatedString.Builder(text).apply {
    text.indices.filter { text[it].isIcon() }.forEach { addStyle(SpanStyle(fontFamily = lucide, color = Color.Transparent), it, it + 1) }
}.toAnnotatedString()

/** The height of the capitals of the scene's typeface `size` pixels tall. */
private fun capHeight(size: Float): Float {
    val bounds = android.graphics.Rect()
    android.graphics.Paint().apply { textSize = size }.getTextBounds("H", 0, 1, bounds)
    return bounds.height().toFloat()
}

/** How the scene's fonts are set: at the scene's own sizes, which aren't enlarged, since core placed them in points. */
internal fun SceneFont.style(density: Density): TextStyle {
    val (size, weight, digits) = when (this) {
        SceneFont.Tick -> Triple(11f, SceneFont.Weight.Regular, true)
        SceneFont.Caption -> Triple(12f, SceneFont.Weight.Regular, false)
        is SceneFont.Ui -> Triple(this.size, this.weight, false)
    }
    val fontWeight = when (weight) {
        SceneFont.Weight.Regular -> FontWeight.Normal
        SceneFont.Weight.Medium -> FontWeight.Medium
        SceneFont.Weight.Semibold -> FontWeight.SemiBold
    }
    return TextStyle(fontSize = (size / density.fontScale).sp, fontWeight = fontWeight, fontFeatureSettings = if (digits) "tnum" else null)
}

/**
 * A scene ready to paint: its paths built and its labels measured, at the text's density. Made off
 * the main thread, so that painting is all a frame does.
 */
class CanvasScene(val scene: Scene, val text: CanvasText) {
    private val paths = IdentityHashMap<SceneItem, Path>()
    /** The outlines that cast shadows, in pixels, where their blur is drawn. */
    private val shadows = IdentityHashMap<SceneItem, Path>()
    private val labels = IdentityHashMap<SceneItem.Label, TextLayoutResult>()
    /** The capitals' height of each label with icons, which they are centred on. */
    private val caps = IdentityHashMap<SceneItem.Label, Float>()

    init {
        (scene.items + scene.hits.flatMap { it.lit }).forEach(::prepare)
    }

    private fun prepare(item: SceneItem) {
        when (item) {
            is SceneItem.Label -> {
                val width = item.maxWidth?.let { ceil(it * text.density.density).toInt().coerceAtLeast(0) } ?: Constraints.Infinity
                val style = item.font.style(text.density)
                labels[item] = text.measure(withIcons(item.text), style, width, wraps = false)
                if (item.text.any { it.isIcon() }) caps[item] = capHeight(with(text.density) { style.fontSize.toPx() })
            }
            is SceneItem.Icon -> Unit
            else -> outline(item)?.let { path ->
                paths[item] = path
                if (item.paint?.shadow == null) return
                shadows[item] = Path().apply {
                    addPath(path)
                    transform(Matrix().apply { scale(text.density.density, text.density.density) })
                }
            }
        }
    }

    internal fun path(item: SceneItem): Path? = paths[item]

    internal fun shadow(item: SceneItem): Path? = shadows[item]

    internal fun label(item: SceneItem.Label): TextLayoutResult? = labels[item]

    internal fun capHeight(item: SceneItem.Label): Float? = caps[item]
}

private fun outline(item: SceneItem): Path? = when (item) {
    is SceneItem.Path -> path(item.verbs, item.points)
    is SceneItem.Rect -> Path().apply {
        addRoundRect(RoundRect(item.x, item.y, item.x + item.width, item.y + item.height, CornerRadius(item.rx, item.ry)))
    }
    is SceneItem.Circle -> Path().apply {
        addOval(androidx.compose.ui.geometry.Rect(Offset(item.cx, item.cy), item.r))
    }
    is SceneItem.Label, is SceneItem.Icon -> null
}

/** How a shape is painted; none for text and icons. */
private val SceneItem.paint: ScenePaint?
    get() = when (this) {
        is SceneItem.Path -> paint
        is SceneItem.Rect -> paint
        is SceneItem.Circle -> paint
        is SceneItem.Label, is SceneItem.Icon -> null
    }

private fun path(verbs: String, points: FloatArray): Path? {
    val path = Path().apply { fillType = PathFillType.NonZero }
    var at = 0
    fun has(count: Int) = at + count * 2 <= points.size
    for (verb in verbs) {
        when (verb) {
            'M' -> {
                if (!has(1)) return null
                path.moveTo(points[at], points[at + 1])
                at += 2
            }
            'L' -> {
                if (!has(1)) return null
                path.lineTo(points[at], points[at + 1])
                at += 2
            }
            'Q' -> {
                if (!has(2)) return null
                path.quadraticTo(points[at], points[at + 1], points[at + 2], points[at + 3])
                at += 4
            }
            'C' -> {
                if (!has(3)) return null
                path.cubicTo(points[at], points[at + 1], points[at + 2], points[at + 3], points[at + 4], points[at + 5])
                at += 6
            }
            'Z' -> path.close()
            else -> return null
        }
    }
    return path
}

/** The colours of a scene on the surface it lies on, in one appearance, with `current` the text's colour around it. */
class SceneColors(val palette: Palette, val dark: Boolean, val surface: Surface, val current: Color) {
    fun of(color: SceneColor, opacity: Float = 1f): Color {
        val resolved = when (color) {
            SceneColor.Current -> current
            is SceneColor.Token -> token(color.name)
            is SceneColor.Wash -> token(color.name).at(Opacity.ColorTint, dark)
            is SceneColor.Surface -> when (color.layer) {
                SceneColor.Layer.Base -> surface.color(palette)
                SceneColor.Layer.Border -> surface.border(palette)
                SceneColor.Layer.Row -> surface.color(Surface.Layer.Row, palette)
                SceneColor.Layer.Control -> surface.color(Surface.Layer.Control, palette)
                SceneColor.Layer.Box -> surface.color(Surface.Layer.Box, palette)
            }
            is SceneColor.Rgba -> Color(color.r, color.g, color.b, color.a)
        }
        return resolved.copy(alpha = (resolved.alpha * opacity).coerceIn(0f, 1f))
    }

    private fun token(name: String): Color = palette.named(name) ?: palette.foreground
}

/** Paints the scene in points from the scope's top left, with the hit `lit` lit. The scope itself stays transparent; its density is the one the scene's text was measured at. */
fun DrawScope.paintScene(canvas: CanvasScene, colors: SceneColors, lit: Int? = null) {
    canvas.scene.grid?.let { grid(it, canvas.scene, colors) }
    val items = canvas.scene.items
    val hit = lit?.let { canvas.scene.hits.getOrNull(it) }
    items.forEachIndexed { index, item ->
        if (hit != null && hit.at == index) hit.lit.forEach { draw(canvas, it, colors) }
        draw(canvas, item, colors)
    }
    if (hit != null && hit.at >= items.size) hit.lit.forEach { draw(canvas, it, colors) }
}

/** The grid's dots, drawn at once. */
private fun DrawScope.grid(grid: SceneGrid, scene: Scene, colors: SceneColors) {
    if (grid.spacing <= 0f || grid.r <= 0f) return
    val columns = ((scene.width - grid.x) / grid.spacing).toInt() + 1
    val rows = ((scene.height - grid.y) / grid.spacing).toInt() + 1
    if (columns <= 0 || rows <= 0) return
    val points = FloatArray(columns * rows * 2)
    var at = 0
    for (row in 0 until rows) {
        for (column in 0 until columns) {
            points[at] = (grid.x + column * grid.spacing) * density
            points[at + 1] = (grid.y + row * grid.spacing) * density
            at += 2
        }
    }
    val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        color = colors.of(grid.color, grid.opacity).toArgb()
        strokeWidth = grid.r * 2 * density
        strokeCap = android.graphics.Paint.Cap.ROUND
    }
    drawIntoCanvas { it.nativeCanvas.drawPoints(points, paint) }
}

private fun DrawScope.draw(canvas: CanvasScene, item: SceneItem, colors: SceneColors) {
    if (item is SceneItem.Label) return label(canvas, item, colors)
    if (item is SceneItem.Icon) return icon(item, colors)
    val path = canvas.path(item) ?: return
    val paint = item.paint ?: return
    paint.shadow?.let { shadow -> canvas.shadow(item)?.let { shadow(it, shadow, paint, colors) } }
    val scale = density
    withTransform({ scale(scale, scale, Offset.Zero) }) {
        fill(paint, colors)?.let { drawPath(path, it) }
        val stroke = paint.stroke ?: return@withTransform
        drawPath(path, colors.of(stroke.color, paint.opacity), style = stroke.style())
    }
}

private fun fill(paint: ScenePaint, colors: SceneColors): Brush? {
    val gradient = paint.gradient?.let { gradient ->
        val stops = gradient.stops.map { it.at to colors.of(it.color, it.opacity * paint.opacity) }
        when (stops.size) {
            0 -> null
            1 -> SolidColor(stops[0].second)
            else -> Brush.linearGradient(*stops.toTypedArray(), start = Offset(gradient.x1, gradient.y1), end = Offset(gradient.x2, gradient.y2), tileMode = TileMode.Clamp)
        }
    }
    return gradient ?: paint.fill?.let { SolidColor(colors.of(it, paint.fillOpacity * paint.opacity)) }
}

private fun SceneStroke.style(): Stroke = Stroke(
    width = width,
    miter = 4f,
    cap = when (cap) {
        SceneStroke.Cap.Butt -> StrokeCap.Butt
        SceneStroke.Cap.Round -> StrokeCap.Round
        SceneStroke.Cap.Square -> StrokeCap.Square
    },
    join = when (join) {
        SceneStroke.Join.Miter -> StrokeJoin.Miter
        SceneStroke.Join.Round -> StrokeJoin.Round
        SceneStroke.Join.Bevel -> StrokeJoin.Bevel
    },
    pathEffect = dash.takeIf(::dashes)?.let { PathEffect.dashPathEffect(it, dashOffset) },
)

/** Dashes as SVG and the reference take them: pairs of lengths, none negative, not all nothing. */
private fun dashes(lengths: FloatArray): Boolean =
    lengths.size >= 2 && lengths.size % 2 == 0 && lengths.all { it >= 0f && it.isFinite() } && lengths.sum() > 0f

/** The shape's shadow, cast by its fill: its outline in pixels, lowered and blurred. */
private fun DrawScope.shadow(outline: Path, shadow: SceneShadow, paint: ScenePaint, colors: SceneColors) {
    val color = colors.of(shadow.color, shadow.opacity * paint.opacity)
    if (color.alpha <= 0f) return
    val caster = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
        this.color = color.toArgb()
        if (shadow.blur > 0f) maskFilter = BlurMaskFilter(shadow.blur * density, BlurMaskFilter.Blur.NORMAL)
    }
    drawIntoCanvas { canvas ->
        canvas.nativeCanvas.save()
        canvas.nativeCanvas.translate(0f, shadow.y * density)
        canvas.nativeCanvas.drawPath(outline.asAndroidPath(), caster)
        canvas.nativeCanvas.restore()
    }
}

/** A character of Lucide's font, as the app's symbols are drawn, `size` tall about its centre. */
private fun DrawScope.icon(icon: SceneItem.Icon, colors: SceneColors) {
    val side = icon.size * density
    translate(icon.x * density - side / 2, icon.y * density - side / 2) {
        drawGlyph(icon.glyph, side, colors.of(icon.color, icon.opacity))
    }
}

private fun DrawScope.label(canvas: CanvasScene, label: SceneItem.Label, colors: SceneColors) {
    val layout = canvas.label(label) ?: return
    val advance = (layout.getLineRight(0) - layout.getLineLeft(0)).let { if (label.maxWidth == null) it else minOf(it, layout.size.width.toFloat()) }
    val start = label.x * density - when (label.anchor) {
        SceneItem.Anchor.Start -> 0f
        SceneItem.Anchor.Middle -> advance / 2
        SceneItem.Anchor.End -> advance
    }
    val at = Offset(start, label.y * density - layout.firstBaseline)
    val color = colors.of(label.color, label.opacity)
    val shown = layout.getLineEnd(0, visibleEnd = true)
    canvas.capHeight(label)?.let { cap -> icons(label, layout, at, shown, cap, color) }
    val dots = label.dots ?: return drawText(layout, color, at)
    val boxes = Path().apply {
        label.text.indices.filter { label.text[it] == '·' && it < shown }.forEach { addRect(layout.getBoundingBox(it).translate(at)) }
    }
    clipPath(boxes, ClipOp.Difference) { drawText(layout, color, at) }
    clipPath(boxes) { drawText(layout, colors.of(dots, label.opacity), at) }
}

/** The label's icons in the room its text keeps for them, an em wide and centred on its capitals. */
private fun DrawScope.icons(label: SceneItem.Label, layout: TextLayoutResult, at: Offset, shown: Int, cap: Float, color: Color) {
    val baseline = at.y + layout.firstBaseline
    label.text.indices.filter { label.text[it].isIcon() && it < shown }.forEach { index ->
        val box = layout.getBoundingBox(index)
        val side = box.width
        translate(at.x + box.left, baseline - cap / 2 - side / 2) { drawGlyph(label.text[index].toString(), side, color) }
    }
}
