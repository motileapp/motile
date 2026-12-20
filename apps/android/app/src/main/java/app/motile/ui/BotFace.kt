package app.motile.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import app.motile.core.BotColor
import app.motile.core.BotInfo
import app.motile.core.FaceDrawing
import app.motile.core.FaceMood
import app.motile.core.GroupFace
import app.motile.platform.Platform
import app.motile.theme.IconSize
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import kotlinx.coroutines.delay

/** Draws the face in a square `side` wide at `origin`: its outline and its eyes, moved by `eyes` and closed to `open` of their height. */
fun DrawScope.drawFace(drawing: FaceDrawing, color: Color, origin: Offset, side: Float, eyes: Offset = Offset.Zero, open: Float = 1f) {
    val unit = side / drawing.size
    val stroke = Stroke(drawing.stroke * unit, cap = StrokeCap.Round, join = StrokeJoin.Round)
    translate(origin.x, origin.y) {
        drawPath(drawing.outline(side), color, style = stroke)
        translate(eyes.x * unit, eyes.y * unit) {
            scale(1f, open, Offset(side / 2, side * drawing.eyesMiddle)) {
                for (eye in drawing.eyes) drawLine(color, Offset(eye.x * unit, eye.top * unit), Offset(eye.x * unit, eye.bottom * unit), stroke.width, StrokeCap.Round)
            }
        }
    }
}

/**
 * A bot's face: its outline and eyes stroked in its colour, the stroke growing with the face. Its eyes show its `mood`, unless
 * animations are off. One with a `backdrop`, the colour of what it lies on, hides what is behind it: its outline filled, with a
 * line's width of room around it.
 */
@Composable
fun BotFace(
    drawing: FaceDrawing,
    color: BotColor,
    side: Dp,
    modifier: Modifier = Modifier,
    mood: FaceMood = FaceMood.Still,
    backdrop: Color? = null,
) {
    val tint = color.color(Theme.colors)
    val shown = if (Platform.reducesMotion) FaceMood.Still else mood
    val motion = eyeMotion(shown)
    Canvas(modifier.size(side).clearAndSetSemantics {}) {
        backdrop?.let {
            val outline = drawing.outline(size.minDimension)
            drawPath(outline, it)
            drawPath(outline, it, style = Stroke(3 * drawing.stroke * size.minDimension / drawing.size, join = StrokeJoin.Round))
        }
        val (eyes, open) = motion?.let { it.at(it.value.value) } ?: (Offset.Zero to 1f)
        drawFace(drawing, tint, Offset.Zero, size.minDimension, eyes, open)
    }
}

@Composable
fun BotFace(
    drawing: FaceDrawing,
    color: BotColor,
    size: IconSize,
    modifier: Modifier = Modifier,
    mood: FaceMood = FaceMood.Still,
    backdrop: Color? = null,
) = BotFace(drawing, color, symbolSide(size), modifier, mood, backdrop)

/** The bot's face; a `moving` one shows how the bot is with its eyes. */
@Composable
fun BotFace(bot: BotInfo, size: IconSize, modifier: Modifier = Modifier, moving: Boolean = false) =
    BotFace(bot.drawing, bot.color, symbolSide(size), modifier, if (moving) bot.mood else FaceMood.Still)

/** The eyes' motion of a mood, as one value that moves, read only while drawing. */
private class EyeMotion(val value: State<Float>, val at: (Float) -> Pair<Offset, Float>)

/** Its eyes' moves, each to a value over milliseconds, eased or not, round and round. */
private val FaceMood.moves: List<Triple<Float, Int, Boolean>>
    get() = when (this) {
        FaceMood.Still -> emptyList()
        FaceMood.Idle -> listOf(Triple(1f, 5500, false), Triple(0.1f, 80, false), Triple(1f, 120, false))
        FaceMood.Eager -> listOf(Triple(1f, 3800, false), Triple(0.1f, 80, false), Triple(1f, 120, false))
        FaceMood.Working -> listOf(
            Triple(-1f, 350, true), Triple(-1f, 800, false), Triple(1f, 500, true),
            Triple(1f, 800, false), Triple(0f, 350, true), Triple(0f, 600, false),
        )
        FaceMood.NeedsYou -> listOf(Triple(1f, 300, true), Triple(1f, 1600, false), Triple(0f, 300, true), Triple(0f, 1000, false))
    }

/** Moves the eyes only while they move: an infinite transition would draw the face on every frame, through every hold. */
@Composable
private fun eyeMotion(mood: FaceMood): EyeMotion? {
    if (mood == FaceMood.Still) return null
    val value = remember(mood) { Animatable(if (mood == FaceMood.Idle || mood == FaceMood.Eager) 1f else 0f) }
    LaunchedEffect(mood) {
        while (true) {
            for ((to, millis, eased) in mood.moves) {
                if (to == value.value) {
                    delay(millis.toLong())
                    continue
                }
                value.animateTo(to, tween(millis, easing = if (eased) FastOutSlowInEasing else LinearEasing))
            }
        }
    }
    return remember(mood, value) {
        EyeMotion(value.asState()) { v ->
            when (mood) {
                FaceMood.Idle, FaceMood.Eager -> Offset.Zero to v
                FaceMood.Working -> Offset(v * 1.5f, 0f) to 1f
                else -> Offset(v * 0.8f, -v * 1.6f) to 1f
            }
        }
    }
}

/** A group chat's members as its avatar: up to `shown` of their faces, overlapped from the top left, the first on top. */
@Composable
fun GroupFaces(faces: List<GroupFace>, size: IconSize, modifier: Modifier = Modifier, shown: Int = 3) = GroupFaces(faces, symbolSide(size), modifier, shown)

/**
 * The faces from the back one to the front one, each in a layer of its own, where every face in front of it is cut out of it
 * with a line's width of room around its outline, so what lies under the faces shows between them, on any row.
 */
@Composable
fun GroupFaces(faces: List<GroupFace>, side: Dp, modifier: Modifier = Modifier, shown: Int = 3) {
    val drawn = faces.take(shown)
    val face = if (drawn.size > 1) side * 0.7f else side
    val step = if (drawn.size > 1) (side - face) / (drawn.size - 1) else side * 0f
    val palette = Theme.colors
    Canvas(modifier.size(side).clearAndSetSemantics {}) {
        val faceSide = face.toPx()
        val stepSide = step.toPx()
        // Room past the frame for a face's stroke, which reaches a little past the side.
        val spill = faceSide * 0.06f
        val layer = Rect(-spill, -spill, size.width + spill, size.height + spill)
        val outlines = drawn.map { it.drawing.outline(faceSide) }
        for (index in drawn.indices.reversed()) {
            val member = drawn[index]
            val line = member.drawing.stroke * faceSide / member.drawing.size
            drawContext.canvas.saveLayer(layer, Paint())
            drawFace(member.drawing, member.color.color(palette), Offset(stepSide * index, stepSide * index), faceSide)
            for (above in 0 until index) {
                translate(stepSide * above, stepSide * above) {
                    drawPath(outlines[above], Color.Black, blendMode = BlendMode.DstOut)
                    drawPath(outlines[above], Color.Black, style = Stroke(3 * line, join = StrokeJoin.Round), blendMode = BlendMode.DstOut)
                }
            }
            drawContext.canvas.restore()
        }
    }
}
