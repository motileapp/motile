package app.motile.ui

import android.graphics.BlurMaskFilter
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.PathParser
import app.motile.theme.Palette

/** A shape of colour in Antigravity's logo: its path, its colour, its SVG blur and where the blur stops. */
private class Shape(path: String, val color: Color, blur: Float, val region: RectF) {
    val path: android.graphics.Path = PathParser().parsePathString(path).toPath().asAndroidPath()

    /** Skia's blur of `radius` is a Gaussian of 0.57735 × radius + 0.5. */
    val radius = (blur - 0.5f) / 0.57735f
}

/** Google's "A", which the colours blend in, and which is the logo's mark in one colour. */
const val ANTIGRAVITY_OUTLINE = "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"

private val outline: android.graphics.Path by lazy { PathParser().parsePathString(ANTIGRAVITY_OUTLINE).toPath().asAndroidPath() }

private val shapes: List<Shape> by lazy {
    val palette = Palette.light
    listOf(
        Shape("M-1.018-3.992c-.408 3.591 2.686 6.89 6.91 7.37 4.225.48 7.98-2.043 8.387-5.633.408-3.59-2.686-6.89-6.91-7.37-4.225-.479-7.98 2.043-8.387 5.633z", palette.antigravityYellow, 1.117f, RectF(-3.288f, -11.917f, 16.55f, 5.67f)),
        Shape("M15.269 7.747c1.058 4.557 5.691 7.374 10.348 6.293 4.657-1.082 7.575-5.653 6.516-10.21-1.058-4.556-5.691-7.374-10.348-6.292-4.657 1.082-7.575 5.653-6.516 10.21z", palette.antigravityRed, 5.4f, RectF(4.251f, -13.493f, 43.151f, 25.072f)),
        Shape("M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", palette.antigravityGreen, 4.591f, RectF(-21.889f, -10.592f, 19.066f, 25.925f)),
        Shape("M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z", palette.antigravityGreen, 4.591f, RectF(-21.889f, -10.592f, 19.066f, 25.925f)),
        Shape("M-7.608 14.703c3.352 3.424 9.126 3.208 12.896-.483 3.77-3.69 4.108-9.459.756-12.883C2.69-2.087-3.083-1.871-6.853 1.82c-3.77 3.69-4.108 9.458-.755 12.883z", palette.antigravityGreen, 4.591f, RectF(-19.099f, -10.278f, 17.533f, 26.317f)),
        Shape("M9.932 27.617c1.04 4.482 5.384 7.303 9.7 6.3 4.316-1.002 6.971-5.448 5.93-9.93-1.04-4.483-5.384-7.304-9.7-6.301-4.316 1.002-6.971 5.448-5.93 9.93z", palette.antigravity, 4.363f, RectF(0.981f, 8.758f, 34.514f, 42.845f)),
        Shape("M2.572-8.185C.392-3.329 2.778 2.472 7.9 4.771c5.122 2.3 11.042.227 13.222-4.63 2.18-4.855-.205-10.656-5.327-12.955-5.122-2.3-11.042-.227-13.222 4.63z", palette.antigravityAmber, 3.954f, RectF(-6.143f, -21.659f, 29.835f, 13.617f)),
        Shape("M-3.267 38.686c-5.277-2.072 3.742-19.117 5.984-24.83 2.243-5.712 8.34-8.664 13.616-6.592 5.278 2.071 11.533 13.482 9.29 19.195-2.242 5.713-23.613 14.298-28.89 12.227z", palette.antigravity, 3.531f, RectF(-11.96f, -0.46f, 33.154f, 46.063f)),
        Shape("M28.71 17.471c-1.413 1.649-5.1.808-8.236-1.878-3.135-2.687-4.531-6.201-3.118-7.85 1.412-1.649 5.1-.808 8.235 1.878s4.532 6.2 3.119 7.85z", palette.antigravityPeriwinkle, 3.159f, RectF(10.485f, 0.58f, 35.579f, 24.634f)),
        Shape("M18.163 9.077c5.81 3.93 12.502 4.19 14.946.577 2.443-3.612-.287-9.727-6.098-13.658-5.81-3.931-12.502-4.19-14.946-.577-2.443 3.612.287 9.727 6.098 13.658z", palette.antigravityRed, 2.669f, RectF(5.833f, -12.467f, 39.341f, 17.54f)),
        Shape("M-.915 2.684c-1.44 3.473-.97 6.967 1.05 7.804 2.02.837 4.824-1.3 6.264-4.772 1.44-3.473.97-6.967-1.05-7.804-2.02-.837-4.824 1.3-6.264 4.772z", palette.antigravityLemon, 3.303f, RectF(-8.355f, -8.876f, 13.839f, 17.275f)),
    )
}

/**
 * Antigravity's logo in its own colours, in a square of `side` pixels at the top left: Google's
 * "A", in which blurred shapes of colour blend, drawn from its SVG.
 */
fun DrawScope.drawAntigravity(side: Float) {
    val canvas = drawContext.canvas.nativeCanvas
    val scale = side / 24f * (22f / 24f)
    canvas.save()
    canvas.translate(side / 2, side / 2)
    canvas.scale(scale, scale)
    canvas.translate(-12f, -12f)
    canvas.clipPath(outline)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    for (shape in shapes) {
        canvas.save()
        canvas.clipRect(shape.region)
        paint.color = shape.color.toArgb()
        paint.maskFilter = BlurMaskFilter(shape.radius, BlurMaskFilter.Blur.NORMAL)
        canvas.drawPath(shape.path, paint)
        canvas.restore()
    }
    canvas.restore()
}
