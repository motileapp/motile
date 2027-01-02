package app.motile.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.paddingFromBaseline
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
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
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import app.motile.ui.BotFace
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.proseStyle
import java.util.WeakHashMap
import androidx.compose.ui.unit.IntOffset
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult

object ChatBubbleView {
    val padding = Bubble.PADDING.dp
    val verticalPadding = Bubble.PADDING_Y.dp
    /** The line around a member's bubbles, and around the circle its face stands in. */
    val outline = 1.dp
    /** A member's face stands in a circle as big as a message's avatar, as far from its bubble, the face as big as the avatar's. */
    val faceCircle: Dp @Composable get() = avatarSide()
    val face = IconSize.Lg
    val facesColumn: Dp @Composable get() = faceCircle + Bubble.avatarGap
    val nameStyle: TextStyle get() = Theme.ui(TextSize.Sm, FontWeight.SemiBold)
    /** Above a box that goes on from what is above it in the bubble. */
    val between = verticalPadding
    /** From the name's bottom to a box under it. */
    val nameToBox = scaled(6f).dp

    /**
     * Where a member's face, `rise` tall, stands beside its run of bubbles from `top` to `bottom`: as Telegram does its avatars, on
     * the `line` over the composer, held between the run's top and bottom.
     */
    fun faceTop(top: Float, bottom: Float, line: Float, rise: Float): Float = min(bottom - rise, max(top, min(bottom, line) - rise))
}

/** Whether a row is drawn in a chat's bubble, which keeps the room around it, so that it keeps none of its own and takes the bubble's width. */
val LocalInBubble = compositionLocalOf { false }

/**
 * A part of a chat's reply bubble: a row of the reply, inside an outline that is open where the part joins the one above or below it,
 * so that a reply's text, code, programs, pictures and files are one bubble. A bubble of only text hugs it; one with more takes the
 * whole column. In a group chat the member's name tops the first bubble of its run, and the transcript stands its face beside the last.
 */
@Composable
fun ChatBubbleView(row: RowModel, bubble: ChatBubble, content: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val member = bubble.member
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val fonts = LocalFontFamilyResolver.current
    val showsName = bubble.showsName && member != null
    val text = row.kind as? RowModel.Kind.Prose
    val blocks = remember(text, palette) { text?.content?.blocks?.get(palette) }
    val stamp = bubble.stamp
    val style = proseStyle
    BoxWithConstraints(Modifier.fillMaxWidth().padding(top = row.above.dp)) {
        val padding = ChatBubbleView.padding
        val widest = (maxWidth - padding * 2).coerceAtLeast(0.dp)
        val nameStyle = ChatBubbleView.nameStyle
        val room = ChatText.room(density)
        val width = remember(blocks, bubble.wide, bubble.joinsAbove, bubble.joinsBelow, widest, member?.name, showsName, stamp, density) {
            with(density) {
                val limit = widest.roundToPx()
                val measure = { block: TextBlock, space: Int ->
                    measurer.measure(block.text, style.copy(lineHeight = block.lineHeight), constraints = Constraints(maxWidth = space))
                }
                val start = { block: TextBlock ->
                    val marker = block.marker?.let { MarkerWidths.of(it, density, fonts) { measurer.measure(it, style).size.width } }
                    block.indents.text.dp.roundToPx() + if (marker != null) markerOverrun(block.indents.markerRoom, marker) else 0
                }
                val ink = if (blocks == null || bubble.wide) ChatInk(limit, limit) else {
                    val name = if (showsName && member != null) measurer.measure(member.name, nameStyle).size.width else 0
                    val ink = textInk(blocks, limit, start, measure)
                    val least = maxOf(name, 12.dp.roundToPx())
                    ChatInk(maxOf(ink.advance, least).coerceAtMost(limit), maxOf(ink.ink, least).coerceAtMost(limit))
                }
                val alone = !bubble.joinsAbove && !bubble.joinsBelow && !showsName
                val single = alone && (blocks?.singleOrNull() as? TextBlock)?.let { measure(it, limit).lineCount == 1 } == true
                if (stamp == null) return@remember PartFit(ink.advance, ink.ink, 0.dp, single)
                if (blocks == null) return@remember PartFit(ink.advance, ink.ink, room.stampBelowBox, false)
                val time = BubbleStamp.ink(stamp, density).width
                val fit = BubbleStamp.fit(lastLineEnd(blocks, limit, start, measure), time, BubbleStamp.gap.roundToPx(), ink.ink, limit, grows = !bubble.wide)
                PartFit(ink.advance, fit.inner, if (fit.ownLine) room.stampBelowText else 0.dp, single && !fit.ownLine)
            }
        }
        val side = with(density) { padding.roundToPx() }
        val lines = ChatText.room(density, width.oneLine)
        val top = when {
            bubble.joinsAbove -> if (text != null) Typesetter.PARAGRAPH_GAP.dp else ChatBubbleView.between
            showsName -> room.nameTop
            text != null -> lines.top
            else -> ChatBubbleView.verticalPadding
        }
        val bottom = when {
            bubble.joinsBelow -> 0.dp
            text != null -> lines.bottom
            else -> ChatBubbleView.verticalPadding
        } + width.stampBelow
        val radius = bubbleRadius()
        Box {
            // The outline reaches past the edges where the bubble goes on, past its corners' curve, so that its parts draw one outline.
            Box(Modifier.matchParentSize().clipToBounds()) {
                Box(
                    Modifier.fillMaxSize()
                        .reach(if (bubble.joinsAbove) radius + 1.dp else 0.dp, if (bubble.joinsBelow) radius + 1.dp else 0.dp)
                        .bubbleLight(radius)
                        .border(ChatBubbleView.outline, palette.border, RoundedCornerShape(radius)),
                )
            }
            Column(
                Modifier
                    .width(with(density) { (width.inner + side * 2).toDp() })
                    .padding(start = padding, end = padding, top = top, bottom = bottom),
            ) {
                if (showsName && member != null) {
                    Text(member.name, style = nameStyle, color = member.color.color(palette), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Spacer(Modifier.height(if (text != null) ChatText.nameGap.dp else ChatBubbleView.nameToBox))
                }
                Column(Modifier.layoutAt(width.advance)) {
                    CompositionLocalProvider(LocalInBubble provides true) { content() }
                }
            }
            if (stamp != null) BubbleTime(stamp, padding, width.oneLine)
        }
    }
}

/**
 * How wide a part's inside is, in pixels: what its text is laid out in and what it holds; the room its message's time adds under it; and
 * whether it is one line of text, its time beside it.
 */
private class PartFit(val advance: Int, val inner: Int, val stampBelow: Dp, val oneLine: Boolean)

/**
 * When a chat's message was sent, at the bottom end of its bubble as a messenger shows it: on the text's last line where that has room,
 * or else on a line of its own under it.
 */
object BubbleStamp {
    val style: TextStyle get() = Theme.smallFont
    /** Between the text's last word and the time. */
    val gap = scaled(10f).dp

    class Fit(val inner: Int, val ownLine: Boolean)

    /** From where its words start to where their last letter's ink ends, which lines up with the text's ink above it, and the room the last letter leaves after its ink as it is drawn. In pixels. */
    class Ink(val width: Int, val after: Int)

    private val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
    private val bounds = android.graphics.Rect()

    fun ink(words: String, density: Density): Ink = synchronized(paint) {
        paint.textSize = with(density) { style.fontSize.toPx() }
        paint.typeface = android.graphics.Typeface.create(null, 400, false)
        paint.getTextBounds(words, 0, words.length, bounds)
        Ink(bounds.right, maxOf(0, ceil(paint.measureText(words)).toInt() - bounds.right))
    }

    /**
     * How a time `width` wide fits beside text whose last line ends at `lastLineEnd` in a bubble's inside `inner` wide: on that line, or
     * on a bubble that `grows` up to `widest` for it, or on a line of its own. In pixels.
     */
    fun fit(lastLineEnd: Float, width: Int, gap: Int, inner: Int, widest: Int, grows: Boolean): Fit {
        val needs = ceil(lastLineEnd).toInt() + gap + width
        if (needs <= inner) return Fit(inner, false)
        if (grows && needs <= widest) return Fit(needs, false)
        return Fit(maxOf(inner, minOf(widest, width)), true)
    }
}

/** A chat message's time. */
@Composable
fun StampText(words: String, modifier: Modifier = Modifier) {
    Text(words, modifier, style = BubbleStamp.style, color = LocalPalette.current.mutedStrongerForeground, maxLines = 1)
}

/** The time at a bubble's bottom end, its ink `end` in from its edge, its baseline as far over its bottom as the text's last line's. */
@Composable
fun BoxScope.BubbleTime(words: String, end: Dp, oneLine: Boolean) {
    val density = LocalDensity.current
    val after = remember(words, density) { BubbleStamp.ink(words, density).after }
    StampText(
        words,
        Modifier.align(Alignment.BottomEnd).padding(end = end).paddingFromBaseline(bottom = ChatText.room(density, oneLine).baseline).offset { IntOffset(after, 0) },
    )
}

/** Lays its content out `above` taller above it and `below` below it than the room it is given, past which it is cut. */
private fun Modifier.reach(above: Dp, below: Dp): Modifier = layout { measurable, constraints ->
    val up = above.roundToPx()
    val height = constraints.maxHeight + up + below.roundToPx()
    val placeable = measurable.measure(constraints.copy(minHeight = height, maxHeight = height))
    layout(constraints.maxWidth, constraints.maxHeight) { placeable.place(0, -up) }
}

/** Lays its content out `advance` pixels wide, whatever the room it takes, so that its lines wrap where they were measured to. */
private fun Modifier.layoutAt(advance: Int): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minWidth = advance, maxWidth = advance))
    layout(constraints.maxWidth, placeable.height) { placeable.place(0, 0) }
}

/** The widths of the lists' markers, which are few and come again and again, as long as the system's fonts stay the same. In pixels. */
private object MarkerWidths {
    private val widths = WeakHashMap<FontFamily.Resolver, HashMap<Triple<AnnotatedString, Float, Float>, Int>>()

    fun of(marker: AnnotatedString, density: Density, fonts: FontFamily.Resolver, measure: () -> Int): Int =
        widths.getOrPut(fonts) { HashMap() }.getOrPut(Triple(marker, density.density, density.fontScale), measure)
}

/** The blocks' widths set `limit` wide, each from its `start`, or `limit` when one of them isn't text. */
private fun Density.textInk(blocks: List<ProseBlock>, limit: Int, start: (TextBlock) -> Int, measure: (TextBlock, Int) -> TextLayoutResult): ChatInk {
    if (blocks.any { it !is TextBlock }) return ChatInk(limit, limit)
    val laid = blocks.filterIsInstance<TextBlock>().map { block ->
        val from = start(block)
        measure(block, (limit - from).coerceAtLeast(1)) to from
    }
    return ChatInk.of(laid, this, Theme.proseSize)
}

/** Where the last line of the blocks' last one ends when they are set `limit` wide, or `limit` when the last isn't text. */
private fun lastLineEnd(blocks: List<ProseBlock>, limit: Int, start: (TextBlock) -> Int, measure: (TextBlock, Int) -> TextLayoutResult): Float {
    val last = blocks.lastOrNull() as? TextBlock ?: return limit.toFloat()
    val from = start(last)
    val laid = measure(last, (limit - from).coerceAtLeast(1))
    if (laid.lineCount == 0) return from.toFloat()
    return from + laid.getLineRight(laid.lineCount - 1)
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
fun PageCardRow(row: RowModel, card: PageCard) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val store = actions.store
    val open = { store.openPage(card.slug, actions.model.threadID, card.botID) }
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val shape = RoundedCornerShape(Radius.lg)
    val inset = (FileRow.cardHeight - FileRow.tileSide) / 2
    val (above, below) = margins(actions.chat, 6.dp, 6.dp)
    Box(Modifier.fillMaxWidth().padding(top = if (row.underLine) 0.dp else above, bottom = below)) {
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

object MemberRowFace {
    /** Smaller than a bubble's, to suit the name alone. */
    val side = scaled(20f).dp
    val below = scaled(4f).dp
    /** At work, its name stands a little further from its face's circle, which is bigger than the bare face. */
    val workingNameGap = scaled(2f).dp
    /** How wide its name may be beside the working line, which is cut short before the name is. */
    val widestName = 200.dp
    /** What its line says beside its name once it had nothing to add. */
    const val QUIET_NOTE = "Nothing to add"
}

/**
 * Who of a group chat answers from here: its face, a little smaller, in the column of the faces, centred on its name, and its
 * name in its colour as high as its first bubble's will be. That bubble takes its place. While the member works before anything
 * of its turn shows, or once it had nothing to add, its face stands in its circle, as tall as a bubble of one line, and the
 * working line, or that it had nothing to add, follows its name after a dot. So does its turn's fold, `beside` as well, which has no
 * row of its own then.
 */
@Composable
fun MemberRow(member: GroupFace, underLine: Boolean, working: Boolean, quiet: Boolean = false, foldOpen: Boolean = false, beside: (@Composable (Modifier) -> Unit)? = null) {
    if (working || quiet || beside != null) return AloneMemberRow(member, underLine, quiet, foldOpen, beside)
    val palette = LocalPalette.current
    val nameTop = (if (underLine) 0.dp else ChatBubble.speakerGap.dp) + ChatText.room(LocalDensity.current).nameTop
    val column = ChatBubbleView.facesColumn
    Box(Modifier.fillMaxWidth().padding(top = nameTop, bottom = MemberRowFace.below)) {
        Text(member.name, style = ChatBubbleView.nameStyle, color = member.color.color(palette), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Box(Modifier.matchParentSize(), contentAlignment = Alignment.CenterStart) {
            Box(
                Modifier.width(ChatBubbleView.faceCircle).wrapContentHeight(unbounded = true)
                    .offset { IntOffset(-column.roundToPx(), 0) },
                contentAlignment = Alignment.Center,
            ) {
                BotFace(member.drawing, member.color, MemberRowFace.side)
            }
        }
    }
}

@Composable
private fun AloneMemberRow(member: GroupFace, underLine: Boolean, quiet: Boolean, foldOpen: Boolean, beside: (@Composable (Modifier) -> Unit)?) {
    val palette = LocalPalette.current
    val column = ChatBubbleView.facesColumn
    val circle = ChatBubbleView.faceCircle
    // What an open fold shows is beside the circle, as close to the fold's words as under any other fold.
    val height = if (foldOpen) (circle + ToolRow.height) / 2 else circle
    val line = Modifier.height(height).wrapContentHeight(Alignment.Top, unbounded = true).height(circle)
    Box(Modifier.fillMaxWidth().padding(top = if (underLine) 0.dp else ChatBubble.speakerGap.dp).then(line), contentAlignment = Alignment.CenterStart) {
        Box(
            Modifier.offset { IntOffset(-column.roundToPx(), 0) }.size(circle).border(ChatBubbleView.outline, palette.border, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            BotFace(member.drawing, member.color, symbolSide(ChatBubbleView.face))
        }
        Row(Modifier.padding(start = MemberRowFace.workingNameGap)) {
            Text(
                member.name, Modifier.widthIn(max = MemberRowFace.widestName).alignByBaseline(), style = ChatBubbleView.nameStyle,
                color = member.color.color(palette), maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (quiet) {
                Text(" · ", Modifier.alignByBaseline(), style = Theme.ui(WorkingLine.textSize), color = palette.mutedStrongestForeground, maxLines = 1)
                Text(MemberRowFace.QUIET_NOTE, Modifier.alignByBaseline(), style = Theme.ui(WorkingLine.textSize), color = palette.mutedStrongerForeground, maxLines = 1)
            } else if (beside != null) {
                Text(" · ", Modifier.alignByBaseline(), style = Theme.ui(WorkingLine.textSize), color = palette.mutedStrongestForeground, maxLines = 1)
                beside(Modifier.weight(1f, fill = false).alignByBaseline())
            }
        }
    }
}

/** The room over a waiting message while the working line stands beside a member's name, which puts the message a speaker's gap under the name's words. */
@Composable
fun WorkingBesideNameRoom(queuedAbove: Dp) {
    val name = rememberTextMeasurer().measure("H", ChatBubbleView.nameStyle)
    val circle = ChatBubbleView.faceCircle
    val underWords = with(LocalDensity.current) { (name.firstBaseline - name.size.height / 2f).toDp() } - circle / 2
    val room = underWords + ChatBubble.speakerGap.dp - queuedAbove
    Spacer(Modifier.height(room.coerceAtLeast(0.dp)))
}

/** When a chat's messages go on, small and centred, as a messenger shows it, as tall as a line across the chat. */
@Composable
fun TimeRow(label: String) {
    Box(Modifier.fillMaxWidth().height(chatLineHeight), contentAlignment = Alignment.Center) {
        Text(label, style = Theme.ui(TextSize.Xs, FontWeight.Medium).copy(textAlign = TextAlign.Center), color = LocalPalette.current.mutedForeground, maxLines = 1)
    }
}

/** Whether the row is centred across the transcript, or drawn across it as a line is, so that in a group chat it reaches over the faces' room as well. */
val RowModel.spansFaces: Boolean
    get() = when (kind) {
        is RowModel.Kind.TimeLine, is RowModel.Kind.Handoff, is RowModel.Kind.Compaction, is RowModel.Kind.ServerNote,
        is RowModel.Kind.Moved, is RowModel.Kind.Fork, is RowModel.Kind.Routine, RowModel.Kind.Gap -> true
        else -> false
    }
