package app.motile.commandpanel

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import app.motile.core.FoundContents
import app.motile.core.FoundSpan
import app.motile.panel.FileSymbol
import app.motile.panel.drawnOffset
import app.motile.panel.lineText
import app.motile.sidebar.matchedText
import app.motile.transcript.drawFound
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.symbolSide
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.Theme
import app.motile.theme.opacity
import app.motile.theme.wash
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.ProjectIcon
import app.motile.ui.ProjectImageIcon
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.pulsing
import app.motile.ui.BotFace
import app.motile.ui.GroupFaces

internal object PanelRow {
    val height = scaled(52f).dp
    val oneLineHeight = scaled(40f).dp
    val sideMargin = 8.dp
    val radius = Radius.md
    val titleHeight = scaled(17f).dp
    val detailHeight = scaled(15f).dp
    val dotGap = 6.dp
    /** How many lines what was found takes, at most, in a row that wraps it. */
    const val foundLines = 3
    /** Its icon, beside a title and a detail under it. */
    val iconSize = IconSize.Lg
    /** A file's heading and its lines, in what a search through the files' contents found. */
    val headingHeight = scaled(32f).dp
    val lineHeight = scaled(30f).dp
    val numberWidth = scaled(40f).dp
}

@Composable
internal fun PanelRow(item: PanelItem, lit: Boolean, onClick: () -> Unit) {
    when (val content = item.content) {
        is ContentRow.Heading -> return FileHeading(content.file)
        is ContentRow.Line -> return CodeLineRow(content.line, lit, onClick)
        null -> Unit
    }
    val placeholder = item.placeholderLines > 0
    val wraps = item.wraps && item.found != null
    val height = if (wraps) Modifier.heightIn(min = PanelRow.height) else Modifier.height(if (item.oneLine) PanelRow.oneLineHeight else PanelRow.height)
    HighlightButton(
        onClick,
        Modifier.fillMaxWidth().then(height).then(if (placeholder) Modifier.pulsing() else Modifier),
        enabled = item.selectable,
        radius = PanelRow.radius,
        lit = lit,
        inset = PaddingValues(horizontal = PanelRow.sideMargin),
    ) {
        Row(
            (if (wraps) Modifier.fillMaxWidth().padding(vertical = 10.dp) else Modifier.fillMaxSize())
                .padding(horizontal = PanelRow.sideMargin + 10.dp).opacity(Opacity.Disabled, on = item.off),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = if (wraps) Alignment.Top else Alignment.CenterVertically,
        ) {
            Box(Modifier.size(symbolSide(PanelRow.iconSize)), contentAlignment = Alignment.Center) { RowIcon(item) }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (wraps) 4.dp else 2.dp)) {
                val source = item.passageOf
                when {
                    placeholder -> PlaceholderLines(item)
                    source != null -> PassageWords(item, source)
                    else -> Words(item)
                }
            }
            if (item.busy || item.note != null || item.keys != null) {
                Spacer(Modifier.width(8.dp))
                Trailing(item)
            }
        }
    }
}

@Composable
private fun Title(item: PanelItem, modifier: Modifier = Modifier) {
    val parts = item.titleParts
    if (parts == null) return Text(item.title, modifier, size = TextSize.Md, maxLines = 1)
    Text(matchedText(parts, SpanStyle(fontWeight = FontWeight.SemiBold)), modifier, size = TextSize.Md, maxLines = 1)
}

/** Words before what the search found, then its parts with what fits set off. */
@Composable
private fun foundText(found: FoundDetail): AnnotatedString {
    val palette = LocalPalette.current
    return remember(found, palette) {
        buildAnnotatedString {
            withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(found.lead) }
            append(matchedText(found.parts, SpanStyle(color = palette.foreground, fontWeight = FontWeight.SemiBold)))
        }
    }
}

@Composable
private fun Found(found: FoundDetail, wraps: Boolean) {
    val palette = LocalPalette.current
    if (wraps) return Text(foundText(found), size = TextSize.Sm, color = palette.mutedForeground, maxLines = PanelRow.foundLines)
    Box(Modifier.height(PanelRow.detailHeight), contentAlignment = Alignment.CenterStart) {
        Text(
            foundText(found), size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1,
            overflow = if (found.cutInMiddle) TextOverflow.MiddleEllipsis else TextOverflow.Ellipsis,
        )
    }
}

/** The words, then where they are. */
@Composable
private fun PassageWords(item: PanelItem, source: PassageSource) {
    item.found?.let { Text(foundText(it), size = TextSize.Md, maxLines = PanelRow.foundLines) }
    Row(horizontalArrangement = Arrangement.spacedBy(PanelRow.dotGap), verticalAlignment = Alignment.CenterVertically) {
        SourceIcon(source.icon, IconSize.Xs)
        DetailParts(source.words)
    }
}

@Composable
private fun Words(item: PanelItem) {
    val palette = LocalPalette.current
    if (item.oneLine) {
        Row(Modifier.height(PanelRow.titleHeight), horizontalArrangement = Arrangement.spacedBy(PanelRow.dotGap), verticalAlignment = Alignment.CenterVertically) {
            Title(item)
            if (item.detailParts.isNotEmpty()) {
                Text("·", size = TextSize.Xs, color = palette.mutedStrongerForeground)
                DetailParts(item.detailParts)
            }
        }
        return
    }
    Box(Modifier.height(PanelRow.titleHeight), contentAlignment = Alignment.CenterStart) { Title(item) }
    val found = item.found
    when {
        found != null -> Found(found, item.wraps)
        item.detailParts.isNotEmpty() -> DetailParts(item.detailParts)
        item.detail.isNotEmpty() -> Box(Modifier.height(PanelRow.detailHeight), contentAlignment = Alignment.CenterStart) {
            Text(item.detail, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        }
    }
}

@Composable
private fun DetailParts(parts: List<String>) {
    val palette = LocalPalette.current
    Row(Modifier.height(PanelRow.detailHeight), horizontalArrangement = Arrangement.spacedBy(PanelRow.dotGap), verticalAlignment = Alignment.CenterVertically) {
        parts.forEachIndexed { position, text ->
            if (position > 0) Text("·", size = TextSize.Xs, color = palette.mutedStrongerForeground)
            // The first part keeps its room; the ones after it are cut short first.
            val room = if (position == 0) Modifier else Modifier.weight(1f, fill = false)
            Text(text, room, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        }
    }
}

/** Bars where the text will be, each in the room its line takes. */
@Composable
private fun PlaceholderLines(item: PanelItem) {
    val titles = listOf(150, 210, 120, 180, 240, 140, 200, 160)
    val details = listOf(280, 190, 320, 230, 150, 300, 210, 260)
    Box(Modifier.height(PanelRow.titleHeight), contentAlignment = Alignment.CenterStart) {
        Bar(titles[item.index % titles.size].dp, 10.dp)
    }
    if (item.placeholderLines > 1) {
        Box(Modifier.height(PanelRow.detailHeight), contentAlignment = Alignment.CenterStart) {
            Bar(details[item.index % details.size].dp, 8.dp)
        }
    }
}

@Composable
private fun Bar(width: Dp, height: Dp) {
    Box(Modifier.size(width, height).background(LocalPalette.current.mutedStrongestPlusForeground, CircleShape))
}

@Composable
private fun Trailing(item: PanelItem) {
    val palette = LocalPalette.current
    val note = item.note
    val keys = item.keys
    when {
        item.busy -> Spinner(color = palette.mutedForeground)
        note != null && item.warns -> Text(
            note,
            Modifier.background(palette.warning.wash(), CircleShape).padding(horizontal = 8.dp, vertical = 3.dp),
            size = TextSize.Xs,
            weight = FontWeight.Medium,
            color = palette.warning,
            maxLines = 1,
        )
        note != null -> Text(note, size = TextSize.Xs, weight = FontWeight.Medium, color = palette.mutedStrongerForeground, maxLines = 1)
        keys != null -> Text(keys, style = Theme.uiDigits(TextSize.Xs, FontWeight.Medium), color = palette.mutedStrongerForeground, maxLines = 1)
    }
}

@Composable
private fun RowIcon(item: PanelItem) {
    val palette = LocalPalette.current
    if (item.placeholderLines > 0) {
        return Box(Modifier.size(symbolSide(PanelRow.iconSize)).background(palette.mutedStrongestPlusForeground, RoundedCornerShape(Radius.xs)))
    }
    SourceIcon(item.icon, PanelRow.iconSize, if (item.passageOf != null) palette.foreground else palette.mutedForeground)
}

@Composable
private fun SourceIcon(icon: PanelIcon, size: IconSize, color: Color = LocalPalette.current.mutedForeground) {
    when (icon) {
        is PanelIcon.Glyph -> Icon(icon.symbol, size, color = color)
        is PanelIcon.Project -> ProjectIcon(icon.project, size = size)
        is PanelIcon.Image -> ProjectImageIcon(icon.image, icon.project, size = size)
        is PanelIcon.Bot -> BotFace(icon.bot, size)
        is PanelIcon.Group -> GroupFaces(icon.group.faces, size)
    }
}

/** A file in what a search through the files' contents found: its name, its folder and how many matches it has. */
@Composable
private fun FileHeading(file: FoundContents.File) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().height(PanelRow.headingHeight).padding(horizontal = PanelRow.sideMargin + 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(FileSymbol.symbol(file.path), IconSize.Sm, color = palette.mutedForeground)
        Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(file.name, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
            if (file.folder.isNotEmpty()) {
                Text(file.folder, Modifier.weight(1f, fill = false), size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
        }
        Text("${file.count}", style = Theme.uiDigits(TextSize.Xs, FontWeight.Medium), color = palette.mutedStrongerForeground, maxLines = 1)
    }
}

/** A line that fits: its number, then its text coloured as its file's language with the matches lit as find lights them. */
@Composable
private fun CodeLineRow(line: FoundContents.Line, lit: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val style = Theme.codeFont.copy(color = palette.foreground)
    val text = remember(line, palette) { lineText(line.text, line.spans, palette) }
    val matches = remember(line) {
        line.matches.filter { it.size == 2 }.map { FoundSpan(drawnOffset(line.text, it[0]), drawnOffset(line.text, it[1]), current = false) }.filter { it.end > it.start }
    }
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    HighlightButton(
        onClick,
        Modifier.fillMaxWidth().height(PanelRow.lineHeight),
        radius = PanelRow.radius,
        lit = lit,
        inset = PaddingValues(horizontal = PanelRow.sideMargin),
    ) {
        Row(
            Modifier.fillMaxSize().padding(horizontal = PanelRow.sideMargin + 10.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "${line.line}", Modifier.width(PanelRow.numberWidth), style = Theme.uiDigits(TextSize.Xs),
                color = palette.mutedStrongerForeground, maxLines = 1, align = TextAlign.End,
            )
            BasicText(
                text,
                Modifier.weight(1f).drawBehind { laid?.let { drawFound(it, matches, style, palette) } },
                style = style,
                softWrap = false,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                onTextLayout = { laid = it },
            )
        }
    }
}
