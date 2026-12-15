package app.motile.composer

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.core.GroupAnswering
import app.motile.core.GroupFace
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.GroupFaces
import app.motile.ui.Icon
import app.motile.ui.Text

/**
 * Above a group chat's composer, who answers what it holds when a skill it names changes that: the members that have the skill, or
 * why not every skill it names runs. `faces` are the members it is about.
 */
@Composable
fun AnsweringStrip(answering: GroupAnswering, faces: List<GroupFace>) {
    val color = if (answering.warning) Theme.colors.warning else Theme.colors.mutedForeground
    val lead = Modifier.padding(start = 14.dp, end = 7.dp)
    Row(Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top), verticalAlignment = Alignment.CenterVertically) {
        if (answering.warning || faces.isEmpty()) Icon(Symbol.TriangleAlert, IconSize.Sm, lead, color = color)
        else GroupFaces(faces, IconSize.Sm, lead)
        Text(
            answering.text, size = TextSize.Xs, weight = FontWeight.Medium, color = color, maxLines = 1,
            modifier = Modifier.weight(1f).padding(end = 8.dp),
        )
    }
}
