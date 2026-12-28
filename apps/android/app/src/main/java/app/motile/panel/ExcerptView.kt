package app.motile.panel

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.motile.transcript.TextMarks

/** The first `lines` of the paragraphs, the last of which ends in "…" where there is more. */
@Composable
fun ExcerptView(parts: List<ProsePart.Paragraph>, lines: Int, modifier: Modifier = Modifier) {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val width = constraints.maxWidth
        val shown = remember(parts, lines, width, density) {
            var left = lines
            parts.mapNotNull { part ->
                if (left <= 0) return@mapNotNull null
                val room = (width - with(density) { part.indents.text.dp.roundToPx() }).coerceAtLeast(1)
                val count = measurer.measure(part.text, TextStyle(lineHeight = part.lineHeight), constraints = Constraints(maxWidth = room)).lineCount
                minOf(count, left).also { left -= it }
            }
        }
        Column {
            for ((index, count) in shown.withIndex()) {
                val part = parts[index]
                val cut = index == shown.lastIndex && shown.size < parts.size
                ParagraphView(part, text = if (cut) part.text.goingOn() else part.text, maxLines = count)
            }
        }
    }
}

/** The text with "…" after it, clear of the box of code it ends in. */
private fun AnnotatedString.goingOn(): AnnotatedString {
    val endsInCode = getStringAnnotations(TextMarks.code, 0, length).any { it.end == length }
    return this + AnnotatedString(if (endsInCode) " …" else "…")
}
