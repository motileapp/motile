package app.motile.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.motile.core.GroupFace
import app.motile.core.openPage
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.BotFace
import app.motile.ui.Icon
import app.motile.ui.Text
import androidx.compose.ui.unit.IntOffset
import kotlin.math.roundToInt
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.TextLayoutResult

object ChatBubbleView {
    val padding = 14.dp
    val radius = 18.dp
    val faceSide = scaled(26f).dp
    val faceGap = scaled(6f).dp
    val facesColumn = faceSide + faceGap
    val nameStyle: TextStyle get() = Theme.ui(TextSize.Sm, FontWeight.SemiBold)
}

/**
 * A chat's reply: its text in an outlined bubble that may take the whole column, and hugs shorter
 * text. In a group chat the member's name tops the first bubble of its run and its
 * face stands left of the last, in the column the transcript leaves for the faces.
 */
@Composable
fun ChatBubbleView(bubble: ChatBubble, blocks: List<ProseBlock>, above: Float, content: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val member = bubble.member
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val shape = RoundedCornerShape(ChatBubbleView.radius)
    val showsName = bubble.showsName && member != null
    val showsFace = bubble.showsFace && member != null && actions.facesColumn > 0.dp
    val arrival = rememberBubbleArrival(face = showsFace, name = showsName)
    val shown = Modifier.graphicsLayer { alpha = arrival?.shown() ?: 1f }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(top = above.dp)) {
        val padding = ChatBubbleView.padding
        val widest = (maxWidth - padding * 2).coerceAtLeast(0.dp)
        val nameStyle = ChatBubbleView.nameStyle
        val width = remember(blocks, widest, member?.name, bubble.showsName, density) {
            with(density) {
                val limit = widest.roundToPx()
                val name = if (bubble.showsName && member != null) measurer.measure(member.name, nameStyle).size.width else 0
                val text = textInk(blocks, limit) { block, room ->
                    measurer.measure(block.text, TextStyle(lineHeight = block.lineHeight), constraints = Constraints(maxWidth = room))
                }
                val least = maxOf(name, 12.dp.roundToPx())
                ChatInk(maxOf(text.advance, least).coerceAtMost(limit), maxOf(text.ink, least).coerceAtMost(limit))
            }
        }
        val side = with(density) { padding.roundToPx() }
        val room = ChatText.room(density)
        Box {
            // The outline is drawn apart from the name, which comes from its member's line over it while it fades in.
            Box(Modifier.matchParentSize().then(shown).border(1.dp, palette.border, shape))
            Column(
                Modifier
                    .width(with(density) { (width.ink + side * 2).toDp() })
                    .padding(
                        start = with(density) { side.toDp() }, end = with(density) { side.toDp() },
                        top = if (showsName) room.nameTop else room.top,
                        bottom = room.bottom,
                    ),
            ) {
                if (showsName && member != null) {
                    Text(
                        member.name, arrival?.run { Modifier.name() } ?: Modifier,
                        style = nameStyle, color = member.color.color(palette), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Spacer(Modifier.height(ChatText.nameGap.dp))
                }
                Column(Modifier.layoutAt(width.advance).then(shown)) { content() }
            }
            if (showsFace && member != null) {
                BotFace(
                    member.drawing, member.color, ChatBubbleView.faceSide,
                    Modifier.align(Alignment.BottomStart).offset {
                        IntOffset(-ChatBubbleView.facesColumn.roundToPx(), (ChatBubbleView.faceSide.toPx() * member.drawing.marginBelow).roundToInt())
                    }.let { placed -> arrival?.run { placed.face() } ?: placed },
                )
            }
        }
    }
}

/** Lays its content out `advance` pixels wide, whatever the room it takes, so that its lines wrap where they were measured to. */
private fun Modifier.layoutAt(advance: Int): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minWidth = advance, maxWidth = advance))
    layout(constraints.maxWidth, placeable.height) { placeable.place(0, 0) }
}

/** The blocks' widths set `limit` wide, or `limit` when one of them isn't text. */
private fun Density.textInk(blocks: List<ProseBlock>, limit: Int, measure: (TextBlock, Int) -> TextLayoutResult): ChatInk {
    if (blocks.any { it !is TextBlock }) return ChatInk(limit, limit)
    val laid = blocks.filterIsInstance<TextBlock>().map { block ->
        val start = block.indent.dp.roundToPx()
        measure(block, (limit - start).coerceAtLeast(1)) to start
    }
    return ChatInk.of(laid, this, Theme.proseSize)
}

/** A run of one of the bot's routines, which opens onto what it did when it did something. */
@Composable
fun RoutineRow(row: RowModel, run: RoutineRun) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val color = if (run.outcome == "failed") palette.warning else palette.mutedForeground
    val chevron = if (!run.folds) null else if (run.open) Symbol.ChevronDown else Symbol.ChevronRight
    val words = if (run.folds) "${run.label}. ${if (run.open) "Hide" else "Show"} what it did" else run.label
    NoteLine(row, run.label, Symbol.Repeat, chevron, color, words, link = false) {
        if (run.folds) actions.toggleRow(row.id)
    }
}

/** A page the bot saved, as a card with its title and what it is for, which opens the page. */
@Composable
fun PageCardRow(card: PageCard) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val store = actions.store
    val open = { store.openPage(card.slug, actions.model.threadID, card.botID) }
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val shape = RoundedCornerShape(Radius.lg)
    val inset = (FileRow.cardHeight - FileRow.tileSide) / 2
    val (above, below) = margins(actions.chat, 6.dp, 6.dp)
    Box(Modifier.fillMaxWidth().padding(top = above, bottom = below)) {
        Row(
            Modifier
                .widthIn(max = FileRow.widest)
                .fillMaxWidth()
                .height(FileRow.cardHeight)
                .clip(shape)
                .background(if (pressed) palette.backgroundSecondaryAccent else palette.backgroundSecondary, shape)
                .border(1.dp, palette.border, shape)
                .semantics { contentDescription = "${card.title}, ${card.text}" }
                .clickable(source, null, role = Role.Button, onClick = open),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Spacer(Modifier.width(inset))
            val tileShape = RoundedCornerShape(Radius.md)
            Box(
                Modifier
                    .size(FileRow.tileSide)
                    .background(if (pressed) palette.backgroundSecondaryAccentStronger else palette.backgroundSecondaryAccent, tileShape),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Symbol.LayoutDashboard, ControlSize.Large.symbol, color = palette.mutedForeground)
            }
            Column(Modifier.weight(1f).padding(start = inset - 4.dp, end = inset), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(card.title, style = Theme.ui(TextSize.Sm, FontWeight.Medium), color = palette.foreground, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (card.text.isNotEmpty()) Text(card.text, style = Theme.ui(TextSize.Xs), color = palette.mutedForeground, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            val margin = (FileRow.cardHeight - RowButton.size.height) / 2
            CompositionLocalProvider(LocalSurface provides Surface.Secondary) {
                RowButton("Open", "Open the page", bordered = true, margin = PaddingValues(end = margin), onClick = open)
            }
        }
    }
}

private object MemberRowFace {
    /** Smaller than a bubble's, to suit the name alone; it grows to that as the bubble comes. */
    val side = scaled(20f).dp
}

/** Who of a group chat answers from here: its face, a little smaller, in the column of the faces, centred on its name, and its name in its colour as high as its first bubble's will be. That bubble takes its place, and the face and the name move to theirs on it, the name only across. */
@Composable
fun MemberRow(member: GroupFace) {
    val palette = LocalPalette.current
    val moves = LocalTranscript.current.moves
    val nameTop = ChatBubble.speakerGap.dp + ChatText.room(LocalDensity.current).nameTop
    DisposableEffect(member.botID) { onDispose { moves.gone(member.botID) } }
    Box(Modifier.fillMaxWidth().padding(top = nameTop, bottom = scaled(4f).dp)) {
        Text(
            member.name, Modifier.onGloballyPositioned { moves.placedName(member.botID, it) },
            style = ChatBubbleView.nameStyle, color = member.color.color(palette), maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Box(Modifier.matchParentSize(), contentAlignment = Alignment.CenterStart) {
            Box(
                Modifier.width(ChatBubbleView.faceSide).wrapContentHeight(unbounded = true)
                    .offset { IntOffset(-ChatBubbleView.facesColumn.roundToPx(), 0) },
                contentAlignment = Alignment.Center,
            ) {
                BotFace(
                    member.drawing, member.color, MemberRowFace.side,
                    Modifier.onGloballyPositioned { moves.placedFace(member.botID, it) },
                )
            }
        }
    }
}

/** When a chat's messages go on, small and centred, as a messenger shows it. */
@Composable
fun TimeRow(label: String) {
    Box(Modifier.fillMaxWidth().height(scaled(34f).dp), contentAlignment = Alignment.Center) {
        Text(label, style = Theme.ui(TextSize.Xs, FontWeight.Medium).copy(textAlign = TextAlign.Center), color = LocalPalette.current.mutedForeground, maxLines = 1)
    }
}

/** Whether the row is centred across the transcript, or drawn across it as a line is, so that in a group chat it reaches over the faces' room as well. */
val RowModel.spansFaces: Boolean
    get() = when (kind) {
        is RowModel.Kind.TimeLine, is RowModel.Kind.Handoff, is RowModel.Kind.Compaction, is RowModel.Kind.ServerNote,
        is RowModel.Kind.Moved, is RowModel.Kind.Routine, RowModel.Kind.Gap -> true
        else -> false
    }
