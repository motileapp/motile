package app.motile.notifications

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.toArgb
import app.motile.core.BotColor
import app.motile.core.FaceDrawing
import app.motile.core.Native
import app.motile.core.PushedFace
import app.motile.core.parseJSON
import app.motile.theme.Palette

/**
 * A bot's picture as its notifications show it, the sender of a message: its face in its colour on the
 * app icon's dark gradient, which the system crops to a circle and marks with the app's icon. As
 * BotPicture.swift draws it on Apple's clients.
 */
object BotPicture {
    /** The app icon's gradient, top to bottom (apps/macos/Resources/AppIcon.icon). */
    private const val TOP = 0xFF20222A.toInt()
    /** How much of the picture's side the face's outline takes, its longer side, inside the circle the system crops. */
    const val FACE_SHARE = 0.58f
    /** The same in an adaptive icon, which shows only its middle 72 of 108 units. */
    const val ADAPTIVE_FACE_SHARE = FACE_SHARE * 72f / 108f

    /** The picture `side` pixels square, or null when the face can't be drawn. */
    fun bitmap(face: PushedFace, side: Int = 256, faceShare: Float = FACE_SHARE): Bitmap? {
        val drawing = parseJSON(Native.botFace(face.shape))?.let(FaceDrawing::of) ?: return null
        if (drawing.size <= 0f) return null
        val bitmap = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val full = side.toFloat()
        val background = Paint().apply { shader = LinearGradient(0f, 0f, 0f, full, TOP, Palette.dark.background.toArgb(), Shader.TileMode.CLAMP) }
        canvas.drawRect(0f, 0f, full, full, background)
        // Every shape as large, wherever on its grid it lies.
        val unit = RectF().also { drawing.outline(1f).asAndroidPath().computeBounds(it, true) }
        if (unit.isEmpty) return null
        val faceSide = full * faceShare / maxOf(unit.width(), unit.height())
        val outline = drawing.outline(faceSide).asAndroidPath()
        // The outline in the circle's middle.
        val bounds = RectF().also { outline.computeBounds(it, true) }
        canvas.translate(full / 2 - bounds.centerX(), full / 2 - bounds.centerY())
        val color = (BotColor.of(face.color) ?: BotColor.Blue).color(Palette.dark).toArgb()
        val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            this.color = color
            strokeWidth = drawing.stroke * faceSide / drawing.size
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        canvas.drawPath(outline, stroke)
        val scale = faceSide / drawing.size
        for (eye in drawing.eyes) canvas.drawLine(eye.x * scale, eye.top * scale, eye.x * scale, eye.bottom * scale, stroke)
        return bitmap
    }
}
