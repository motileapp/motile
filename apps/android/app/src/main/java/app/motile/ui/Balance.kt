package app.motile.ui

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Constraints

/**
 * The narrowest whole width up to `maxWidth`, in pixels, that wraps the text in no more lines than
 * `maxWidth` does, so that its lines come out about as long as each other, as CSS's
 * `text-wrap: balance`.
 */
fun TextMeasurer.balancedWidth(text: AnnotatedString, style: TextStyle, maxWidth: Int): Int {
    fun lines(width: Int) = measure(text, style, constraints = Constraints(maxWidth = width), skipCache = true).lineCount
    val most = lines(maxWidth)
    if (most <= 1) return maxWidth
    var narrow = 0
    var wide = maxWidth
    while (wide - narrow > 1) {
        val middle = (narrow + wide) / 2
        if (lines(middle) > most) narrow = middle else wide = middle
    }
    return wide
}
