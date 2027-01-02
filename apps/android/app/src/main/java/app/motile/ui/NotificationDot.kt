package app.motile.ui

import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.sqrt

/** Where a picture has its dot, as a part of its width and height. */
enum class DotPlace(val x: Float, val y: Float, val inset: Dp = 0.dp) {
    /** On the end of the menu symbol's top line. */
    Symbol(20f / 24, 5f / 24),
    /** `inset` in from a round picture's edge, halfway between its top and its right. */
    Circle(0.5f + sqrt(0.125f), 0.5f - sqrt(0.125f), inset = 1.dp),
}

/** A dot in `color` over the picture's top right corner, cut out of the picture so that it stands apart. Without a colour there is none. */
fun Modifier.notificationDot(color: Color?, place: DotPlace): Modifier {
    if (color == null) return this
    return graphicsLayer {
        compositingStrategy = CompositingStrategy.Offscreen
        clip = false
    }.drawWithContent {
        drawContent()
        val inset = place.inset.toPx() * sqrt(0.5f)
        val center = Offset(size.width * place.x - inset, size.height * place.y + inset)
        drawCircle(Color.Black, radius = 6.dp.toPx(), center = center, blendMode = BlendMode.Clear)
        drawCircle(color, radius = 4.dp.toPx(), center = center)
    }
}
