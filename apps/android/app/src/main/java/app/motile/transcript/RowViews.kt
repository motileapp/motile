package app.motile.transcript

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.SelectionState
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuKeys
import androidx.compose.foundation.text.contextmenu.modifier.filterTextContextMenuComponents
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.foundation.text.selection.rememberSelectionState
import androidx.compose.foundation.text.contextmenu.builder.item
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuData
import androidx.compose.foundation.text.contextmenu.modifier.appendTextContextMenuComponents
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuDropdownProvider
import androidx.compose.foundation.text.contextmenu.provider.LocalTextContextMenuToolbarProvider
import androidx.compose.foundation.text.contextmenu.provider.TextContextMenuDataProvider
import androidx.compose.foundation.text.contextmenu.provider.TextContextMenuProvider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.LastBaseline
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.motile.core.Activity
import app.motile.core.AgentState
import app.motile.core.FoundMarks
import app.motile.core.FoundSpan
import app.motile.core.GroupFace
import app.motile.core.HandoffEnd
import app.motile.core.HighlightChange
import app.motile.core.MovedThread
import app.motile.core.ShownIn
import app.motile.core.Time
import app.motile.core.within
import app.motile.panel.FileSymbol
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.sidebar.LevelWithFirstLine
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.OnSurface
import app.motile.theme.Surface
import app.motile.theme.SurfaceBox
import app.motile.theme.TextSize
import app.motile.theme.fontSize
import app.motile.theme.Theme
import app.motile.theme.at
import app.motile.theme.iconSize
import app.motile.theme.opacity
import app.motile.theme.symbolSide
import app.motile.theme.wash
import app.motile.transcript.openui.UiRow
import app.motile.ui.ActionButton
import app.motile.ui.MenuPopup
import app.motile.ui.pressPosition
import app.motile.ui.rememberMenuState
import app.motile.ui.AgentAvatar
import app.motile.ui.AgentAvatars
import app.motile.ui.AgentIcon
import app.motile.ui.ButtonVariant
import app.motile.ui.CentredLines
import app.motile.ui.CopyButton
import app.motile.ui.Dropdown
import app.motile.ui.GatewayMark
import app.motile.ui.HighlightButton
import app.motile.ui.BotFace
import app.motile.ui.Icon
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.balancedWidth
import app.motile.ui.color
import app.motile.ui.edgeFade
import app.motile.ui.linesWithinReach
import app.motile.ui.proseStyle
import app.motile.ui.proxied
import app.motile.ui.symbol
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.layout.onSizeChanged

/** The view of one row, by its kind. */
@Composable
fun TranscriptRow(row: RowModel) {
    val bubble = row.bubble
    if (bubble != null) return ChatBubbleView(row, bubble) { RowOfKind(row) }
    // The work of a chat's open fold starts where the fold's words do, as far in as a bubble's text, or under the member's name the
    // fold stands beside.
    if (row.inFold) return Box(Modifier.padding(start = if (row.atName) MemberRowFace.workingNameGap else ChatBubbleView.padding)) { RowOfKind(row) }
    // The line of the member whose turn it is draws it.
    if (row.kind is RowModel.Kind.Fold && row.atName) return
    RowOfKind(row)
}

/** The line of a turn's fold beside the name of the member whose turn it is. */
@Composable
fun FoldBesideName(row: RowModel, modifier: Modifier) = ToolRow(row, besideName = modifier)

@Composable
private fun RowOfKind(row: RowModel) {
    when (val kind = row.kind) {
        is RowModel.Kind.User -> UserRow(row, kind)
        is RowModel.Kind.Queued -> QueuedRow(row, kind.content)
        is RowModel.Kind.Prose -> ProseRow(row, kind.content)
        is RowModel.Kind.Code -> CodeRow(row, kind.content)
        is RowModel.Kind.Ui -> UiRow(row, kind.content)
        is RowModel.Kind.Tool, is RowModel.Kind.Thinking, is RowModel.Kind.Group, is RowModel.Kind.Fold -> ToolRow(row)
        RowModel.Kind.FoldEnd -> FoldRule(Modifier.padding(top = row.above.dp))
        is RowModel.Kind.Agent -> AgentRow(row, kind.content)
        is RowModel.Kind.Agents -> AgentsRow(row, kind.content)
        is RowModel.Kind.Media -> MediaRow(row, kind.content)
        is RowModel.Kind.File -> FileRow(kind.content)
        is RowModel.Kind.Error -> ErrorRow(row, kind)
        is RowModel.Kind.Changes -> ChangesRow(row, kind.content)
        is RowModel.Kind.TurnEnd -> TurnEndRow(row, kind.content)
        is RowModel.Kind.Handoff -> HandoffRow(row, kind.content)
        is RowModel.Kind.Compaction -> CompactionRow(row, kind.label)
        is RowModel.Kind.Fork -> ForkRow(row, kind)
        is RowModel.Kind.ServerNote -> ServerNoteRow(row, kind.note)
        RowModel.Kind.ShowScreen -> ShowScreenRow()
        is RowModel.Kind.Moved -> MovedRow(row, kind.moved)
        is RowModel.Kind.Routine -> RoutineRow(row, kind.run)
        is RowModel.Kind.Page -> PageCardRow(row, kind.card)
        is RowModel.Kind.Member -> MemberRow(kind.member, row.underLine, kind.working, kind.quiet)
        is RowModel.Kind.TimeLine -> TimeRow(kind.label)
        RowModel.Kind.Gap -> GapRow(row)
        RowModel.Kind.Unknown -> {}
    }
}

/** The time now, again every second while `running`. */
@Composable
fun ticking(running: Boolean): Double {
    val now by produceState(Time.now(), running) {
        value = Time.now()
        while (running) {
            delay(Time.untilNextSecond())
            value = Time.now()
        }
    }
    return now
}

internal object Bubble {
    /** From a bubble's sides to what it shows. */
    const val PADDING = 16f
    /** From a bubble's top and bottom to what it shows: a box, or the text's first and last lines. */
    const val PADDING_Y = 14f
    val avatarGap = 8.dp
}

/** A bubble is as wide as what it holds, up to the widest it may be, which leaves `room` at its left for an avatar. */
private fun Modifier.bubbleWidth(room: Dp): Modifier = layout { measurable, constraints ->
    val widest = bubbleWidest(constraints.maxWidth, room)
    val placeable = measurable.measure(constraints.copy(minWidth = 0, maxWidth = widest))
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}

/** The widest a message's bubble may be in a column `maxWidth` wide: all of it but an avatar's `room`, up to most of the widest column. */
private fun Density.bubbleWidest(maxWidth: Int, room: Dp): Int =
    minOf((Theme.contentWidth * 0.8f).roundToPx(), maxWidth - room.roundToPx()).coerceAtLeast(0)

/** The room an avatar takes at a bubble's left, which every bubble leaves, with an avatar or not. */
@Composable
private fun bubbleRoom(): Dp = avatarSide() + Bubble.avatarGap

/** The room an avatar takes at a bubble's left: none without one. */
@Composable
private fun avatarBeside(user: RowModel.Kind.User): Dp {
    if (user.avatar == MessageAvatar.None && user.senderBot == null) return 0.dp
    return avatarSide() + Bubble.avatarGap
}

/** Half as tall as a bubble of one line, which is then a pill. */
@Composable
fun bubbleRadius(): Dp = avatarSide() / 2

/** The avatar beside a message the user didn't write is a circle as tall as a bubble of one line. */
@Composable
fun avatarSide(): Dp {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val style = messageStyle
    val line = remember(measurer, density) { measurer.measure("M", style).size.height }
    val room = ChatText.room(density, oneLine = true)
    return room.top + room.bottom + with(density) { line.toDp() }
}

/** A message is set as a thread's reply is: its size, and its lines as far apart. */
private val messageStyle: TextStyle @Composable get() = proseStyle.copy(fontSize = Theme.proseSize, lineHeight = Theme.proseLineHeight)

/**
 * A message's paragraphs, each a text of its own, as far apart as a reply's, laid out as wide as their widest line and as wide as its ink. A lone line break stays
 * in its paragraph. A match's place is from the first one's top.
 */
@Composable
private fun MessageParagraphs(text: AnnotatedString, found: List<FoundSpan>, onCurrent: (Rect, Rect) -> Unit, sent: (Int) -> Int, stamp: String? = null) {
    val pieces = remember(text) { paragraphs(text.text) }
    val tops = remember(pieces) { FloatArray(pieces.size) }
    val style = messageStyle
    val measurer = rememberTextMeasurer()
    Layout({
        pieces.forEachIndexed { index, piece ->
            MarkedText(
                text.subSequence(piece.first, piece.last + 1), style,
                Modifier.onPlaced { tops[index] = it.positionInParent().y },
                found = found.mapNotNull { span ->
                    val start = maxOf(span.start, piece.first)
                    val end = minOf(span.end, piece.last + 1)
                    if (end <= start) null else FoundSpan(start - piece.first, end - piece.first, span.current)
                },
                onCurrent = { local, window -> onCurrent(local.translate(0f, tops[index]), window) },
                sent = { sent(piece.first + it) },
            )
        }
    }) { measurables, constraints ->
        val room = if (constraints.hasBoundedWidth) Constraints(maxWidth = constraints.maxWidth) else Constraints()
        val laid = pieces.map { measurer.measure(text.subSequence(it.first, it.last + 1), style, constraints = room) to 0 }
        val ink = ChatInk.of(laid, this, Theme.proseSize)
        val advance = ink.advance.coerceIn(constraints.minWidth, constraints.maxWidth)
        val placeables = measurables.map { it.measure(Constraints.fixedWidth(advance)) }
        val gap = Typesetter.BLOCK_GAP.dp.roundToPx()
        val fit = stamp?.let {
            val last = laid.last().first
            val time = BubbleStamp.ink(it, this).width
            BubbleStamp.fit(last.getLineRight(last.lineCount - 1), time, BubbleStamp.gap.roundToPx(), ink.ink, constraints.maxWidth, grows = true)
        }
        val width = (fit?.inner ?: ink.ink).coerceIn(constraints.minWidth, constraints.maxWidth)
        val below = if (fit?.ownLine == true) ChatText.room(this).stampBelowText.roundToPx() else 0
        val height = placeables.sumOf { it.height } + gap * (placeables.size - 1).coerceAtLeast(0) + below
        // Compose centres what is taller than its room, and a cut message shows its start.
        layout(width, height.coerceAtMost(constraints.maxHeight)) {
            var y = 0
            for (placeable in placeables) {
                placeable.place(0, y)
                y += placeable.height + gap
            }
        }
    }
}

/** The text's paragraphs, between its blank lines; a run of them is one break. */
private fun paragraphs(text: String): List<IntRange> {
    val pieces = mutableListOf<IntRange>()
    var start = 0
    for (gap in Regex("\n{2,}").findAll(text)) {
        if (gap.range.first > start) pieces += start until gap.range.first
        start = gap.range.last + 1
    }
    if (start < text.length) pieces += start until text.length
    return pieces.ifEmpty { listOf(text.indices) }
}

/** A cut message shows nine lines, cut where the next one starts, and is only cut when that hides more than one. */
private object Cut {
    const val LINES = 9
    const val PAST = 10
    /** The cut text fades out over its last two and a half lines, so that it plainly goes on. */
    const val FADE_LINES = 2.5f
    /** The button's light is this far from the bubble's side, so that its words start where the text's do. */
    val inset = 6.dp
    val gap = 8.dp
    val below = 10.dp
}

@Composable
private fun UserRow(row: RowModel, user: RowModel.Kind.User) {
    val palette = LocalPalette.current
    val text = remember(user.text, palette) { user.text.styled.get(palette) }
    val beside = avatarBeside(user)
    if (!user.collapsible) return UserBubble(row, user, text, more = false, beside)
    // A long message counts its lines as its bubble's widest text sets them, before it is drawn.
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val room = bubbleRoom()
        val measurer = rememberTextMeasurer()
        val density = LocalDensity.current
        val width = with(density) { bubbleWidest(constraints.maxWidth, room) - (Bubble.PADDING.dp * 2).roundToPx() }
        val style = messageStyle
        val lines = remember(text, width) { measurer.measure(text, style, constraints = Constraints(maxWidth = width)).lineCount }
        UserBubble(row, user, text, more = lines > Cut.PAST, beside)
    }
}

/** How long a message is on its way before it shows as not yet taken: a send that goes through in that time lands as it is, without a flash. */
private const val SLOW_SEND_MS = 1000L

/** Whether a message sent at `at`, in seconds, has been on its way long enough to dim. */
@Composable
private fun slowSend(at: Double): Boolean {
    val left = SLOW_SEND_MS - (System.currentTimeMillis() - (at * 1000).toLong())
    var slow by remember(at) { mutableStateOf(left <= 0) }
    LaunchedEffect(at) {
        if (slow) return@LaunchedEffect
        delay(left)
        slow = true
    }
    return slow
}

/** A message in its bubble: a `more` one is cut, unless it is open, with the button that shows the rest or hides it again. */
@Composable
private fun UserBubble(row: RowModel, user: RowModel.Kind.User, text: AnnotatedString, more: Boolean, beside: Dp) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val pending = row.id == RowModel.pendingID
    val hasText = text.isNotEmpty()
    val hasFiles = user.attachments.isNotEmpty()
    val shownIn = if (pending) null else ShownIn(row.itemID, row.id)
    if (hasFiles) OpensAttachments(user.text, user.attachments, shownIn)
    val open = actions.isExpanded(row.id)
    val cut = more && !open
    val cutHeight = with(LocalDensity.current) { (Theme.proseLineHeight * Cut.LINES).toDp() }
    val cutFade = with(LocalDensity.current) { (Theme.proseLineHeight * Cut.FADE_LINES).toDp() }
    val chat = actions.chat
    val bottom = if (chat && user.workBelow) ChatBubble.speakerGap.dp else 0.dp
    val top = when {
        !chat -> 14.dp
        row.underLine -> 0.dp
        user.afterOwn -> ChatBubble.runGap.dp
        else -> ChatBubble.speakerGap.dp
    }
    val stamp = if (chat) Time.clock(user.at) else null
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    val style = messageStyle
    val avatarRoom = bubbleRoom()
    val stampWidth = with(density) { remember(stamp, density) { stamp?.let { BubbleStamp.ink(it, density).width } ?: 0 }.toDp() }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val oneLine = remember(text, stamp, hasFiles, more, maxWidth, density) {
            !hasFiles && !more && with(density) {
                val inside = bubbleWidest(maxWidth.roundToPx(), avatarRoom) - (Bubble.PADDING.dp * 2).roundToPx()
                isOneLine(measurer, text, style, inside, stamp, this)
            }
        }
        val room = ChatText.room(density, oneLine)
        Column(Modifier.fillMaxWidth().padding(top = top, bottom = bottom), horizontalAlignment = Alignment.End) {
            val shape = RoundedCornerShape(bubbleRadius())
            WithAvatar(user, beside) {
                Box(Modifier.bubbleWidth(bubbleRoom()).opacity(Opacity.Disabled, on = pending && slowSend(user.at)).bubbleLight(bubbleRadius()).clip(shape).background(palette.bubble, shape)) {
                    Column(
                        Modifier
                            .widthIn(min = if (stamp != null && !hasText) stampWidth + Bubble.PADDING.dp * 2 else 0.dp)
                            .padding(
                                start = Bubble.PADDING.dp, end = Bubble.PADDING.dp,
                                top = if (hasFiles) Bubble.PADDING_Y.dp else room.top,
                                bottom = when {
                                    more -> 0.dp
                                    hasText -> room.bottom
                                    stamp != null -> Bubble.PADDING_Y.dp + room.stampBelowBox
                                    else -> Bubble.PADDING_Y.dp
                                },
                            ),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        CompositionLocalProvider(LocalSurface provides Surface.Bubble) {
                            if (hasFiles) AttachedFiles(user.attachments, shownIn = shownIn)
                            if (hasText) {
                                MessageWithMore(more, stamp) {
                                    val shown = if (cut) Modifier.heightIn(max = cutHeight).clipToBounds().edgeFade(above = { 0f }, below = { Float.MAX_VALUE }, length = cutFade) else Modifier
                                    val found = user.text.found(actions.model.marks(row.id))
                                    val cutPx = with(LocalDensity.current) { cutHeight.toPx() }
                                    MessageSelection(shown, quotes = row.id.takeUnless { pending }) {
                                        MessageParagraphs(text, found, onCurrent = { local, window ->
                                            actions.currentMatch(row.id, window)
                                            if (cut && actions.revealing == row.id && local.bottom > cutPx) actions.toggleExpansion(row.id)
                                        }, sent = user.text::sentOffset, stamp = stamp.takeIf { !more })
                                    }
                                    if (more) {
                                        ActionButton(
                                            if (open) "Show Less" else "Show More", variant = ButtonVariant.Ghost, prose = true, expanded = open,
                                            padding = Bubble.PADDING.dp - Cut.inset, stretches = true,
                                            margin = PaddingValues(start = Cut.inset, top = Cut.gap, bottom = Cut.below),
                                        ) { actions.toggleExpansion(row.id) }
                                    }
                                }
                            }
                        }
                    }
                    if (stamp != null && !more) BubbleTime(stamp, Bubble.PADDING.dp, oneLine)
                }
            }
            if (!chat) {
                val reply = if (actions.quotes && !pending) ({ actions.reply(row.id) }) else null
                MessageMeta(Time.stamp(user.at), trailing = true, help = "Copy message", Modifier.padding(top = 4.dp, bottom = 25.dp), reply = reply) {
                    Platform.copy(user.text.text)
                }
            }
        }
    }
}

/** Whether a message's `text` is one line in a bubble's inside `width` pixels wide, its time beside it. */
private fun isOneLine(measurer: TextMeasurer, text: AnnotatedString, style: TextStyle, width: Int, stamp: String?, density: Density): Boolean {
    if (text.isEmpty() || width <= 0) return false
    val laid = measurer.measure(text, style, constraints = Constraints(maxWidth = width), density = density)
    if (laid.lineCount != 1) return false
    if (stamp == null) return true
    val needs = kotlin.math.ceil(laid.getLineRight(0)).toInt() + with(density) { BubbleStamp.gap.roundToPx() } + BubbleStamp.ink(stamp, density).width
    return needs <= width
}

/** A message's bubble, with the avatar of who sent it at its left, level with its top, when it has one. */
@Composable
private fun WithAvatar(user: RowModel.Kind.User, beside: Dp, bubble: @Composable () -> Unit) {
    val avatar = @Composable {
        val side = beside - Bubble.avatarGap
        if (user.senderBot != null) BotAvatarView(user.senderBot, side) else MessageAvatarView(user.avatar, user.sender, side)
    }
    if (user.avatar == MessageAvatar.None && user.senderBot == null) return bubble()
    Layout({ avatar(); bubble() }) { measurables, constraints ->
        val circle = measurables[0].measure(Constraints())
        val placed = measurables[1].measure(constraints.copy(minWidth = 0))
        val right = constraints.maxWidth
        layout(right, maxOf(placed.height, circle.height)) {
            placed.place(right - placed.width, 0)
            circle.place(right - placed.width - Bubble.avatarGap.roundToPx() - circle.width, 0)
        }
    }
}

/**
 * The circle beside a message the user didn't write, in the bubble's colour, with the logo of the agent that sent it in the agent's colour, or the
 * server's in the text's colour. It is a button that drops a card of who sent it, and is lit while pressed or while the card is open.
 */
@Composable
private fun MessageAvatarView(avatar: MessageAvatar, sender: MessageSender, side: Dp) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val agent = avatar.agent
    var open by remember { mutableStateOf(false) }
    val help = agent?.let { "Sent by ${it.title}" } ?: "Sent by your server"
    Box {
        HighlightButton(
            { open = !open },
            Modifier.size(side).background(palette.bubble, CircleShape).semantics { contentDescription = help },
            radius = side / 2, lit = open, fill = palette.bubbleAccent, contentAlignment = Alignment.Center,
        ) {
            Icon(agent?.symbol ?: Symbol.Server, IconSize.Lg, color = agent?.color(palette) ?: palette.foreground)
        }
        Dropdown(open, onDismiss = { open = false }) { SenderCard(avatar, sender, actions.model.threadID ?: "") { open = false } }
    }
}

/** The circle beside a message a bot asked, with the bot's face in its colour: a button that opens the bot's card, lit while it is open. */
@Composable
private fun BotAvatarView(bot: GroupFace, side: Dp) {
    val palette = LocalPalette.current
    val store = LocalTranscript.current.store
    HighlightButton(
        { store.chipBotID = bot.botID },
        Modifier.size(side).background(palette.bubble, CircleShape).semantics { contentDescription = "Asked by ${bot.name}" },
        radius = side / 2, lit = store.chipBotID == bot.botID, fill = palette.bubbleAccent, contentAlignment = Alignment.Center,
    ) {
        BotFace(bot.drawing, bot.color, IconSize.Lg)
    }
}

/**
 * A message's text, and under a `more` one the button that shows the rest, whose press takes the
 * strip from the text across the whole bubble. The text is at least as wide as the button's light.
 * In a chat the message's time ends the button's line, or stands on a line of its own under it where the
 * widest bubble has no room for both.
 */
@Composable
private fun MessageWithMore(more: Boolean, stamp: String?, content: @Composable () -> Unit) {
    Layout({
        content()
        if (more && stamp != null) StampText(stamp)
    }) { measurables, constraints ->
        val side = Bubble.PADDING.dp.roundToPx()
        val button = measurables.getOrNull(1)?.takeIf { more }
        val least = button?.let { it.maxIntrinsicWidth(constraints.maxHeight) + Cut.inset.roundToPx() - side * 2 } ?: 0
        val text = measurables[0].measure(constraints.copy(minWidth = 0))
        val inner = maxOf(text.width, least).coerceAtMost(constraints.maxWidth)
        val ink = stamp?.takeIf { button != null }?.let { BubbleStamp.ink(it, this) }
        val fit = ink?.takeIf { least + it.width > inner }?.let {
            val gap = BubbleStamp.gap.roundToPx().coerceAtMost((constraints.maxWidth - least - it.width).coerceAtLeast(0))
            BubbleStamp.fit(least.toFloat(), it.width, gap, inner, constraints.maxWidth, grows = true)
        }
        val width = fit?.inner ?: inner
        val placed = button?.measure(Constraints.fixedWidth(width + side * 2))
        val time = measurables.getOrNull(2)?.measure(Constraints())
        val room = ChatText.room(this)
        val below = if (fit?.ownLine == true) room.stampBelowText.roundToPx() else 0
        val height = text.height + (placed?.height ?: 0) + below
        layout(width, height) {
            text.place(0, 0)
            placed?.place(-side, text.height)
            if (placed == null || time == null || ink == null) return@layout
            val baseline = placed[FirstBaseline]
            val y = when {
                below > 0 -> height - room.baseline.roundToPx() - time[FirstBaseline]
                baseline == AlignmentLine.Unspecified -> text.height + (placed.height - time.height) / 2
                else -> text.height + baseline - time[FirstBaseline]
            }
            time.place(width - time.width + ink.after, y)
        }
    }
}

object QueuedRow {
    /** The room above and below a waiting message; under a row that keeps the gap above it, none above. */
    val room = 14.dp

    /** The room above a waiting message: in a chat a user's message's, none under a row that keeps it. */
    fun above(row: RowModel, chat: Boolean): Dp = when {
        row.underLine -> 0.dp
        !chat -> room
        (row.kind as? RowModel.Kind.Queued)?.content?.afterOwn == true -> ChatBubble.runGap.dp
        else -> ChatBubble.speakerGap.dp
    }
}

/**
 * A message that waits for the agent: what it says, how it waits, and the buttons that steer the
 * turn with it or take it back into the composer. It stands where the user's messages do, dotted
 * around instead of filled, and as close to the others in a chat.
 */
@Composable
private fun QueuedRow(row: RowModel, queued: QueuedContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val text = remember(queued.text, palette) { queued.text.styled.get(palette) }
    val hasText = text.isNotEmpty()
    val hasFiles = queued.attachments.isNotEmpty()
    if (hasFiles) OpensAttachments(queued.text, queued.attachments)
    val waiting = row.id == RowModel.pendingID
    var switchHeight by remember { mutableIntStateOf(0) }
    val bottom = if (actions.chat) 0.dp else QueuedRow.room
    Box(Modifier.fillMaxWidth().padding(top = QueuedRow.above(row, actions.chat), bottom = bottom), contentAlignment = Alignment.TopEnd) {
        Column(Modifier.bubbleWidth(bubbleRoom()).dashedBorder(palette.borderAccent, Radius.xl).dashedDivider(palette.borderAccent) { if (queued.switchesTo == null) 0 else switchHeight }) {
            val topOfMessage = if (hasFiles) Bubble.PADDING_Y.dp else ChatText.room(LocalDensity.current).top
            queued.switchesTo?.let { SwitchLabel(it, Modifier.onSizeChanged { size -> switchHeight = size.height }.padding(horizontal = Bubble.PADDING.dp, vertical = 12.dp)) }
            if (hasText || hasFiles) {
                Column(
                    Modifier.padding(start = Bubble.PADDING.dp, end = Bubble.PADDING.dp, top = topOfMessage),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (hasFiles) AttachedFiles(queued.attachments)
                    if (hasText) MessageSelection { MessageParagraphs(text, emptyList(), onCurrent = { _, _ -> }, sent = { it }) }
                }
            }
            Row(Modifier.padding(start = Bubble.PADDING.dp, top = 14.dp), verticalAlignment = Alignment.Bottom) {
                QueuedStatus(queued.status, Modifier.weight(1f, fill = false).roomBeforeButtons().padding(top = 4.dp, bottom = 10.dp))
                if (queued.sends != null) RowButton(queued.sends, if (queued.sends == "Steer") "Send as a steer instead" else "Send it now", bordered = true, litAsBorder = true, margin = PaddingValues(start = 3.dp, end = 3.dp, top = 4.dp, bottom = 10.dp)) {
                    if (!waiting) actions.sendNow(row.itemID)
                }
                RowButton("Edit", "Edit in the composer", bordered = true, litAsBorder = true, margin = PaddingValues(start = 3.dp, end = 10.dp, top = 4.dp, bottom = 10.dp)) {
                    if (!waiting) actions.takeBack(row.itemID)
                }
            }
        }
    }
}

/** The room between how a message waits and its buttons, which narrows before the words wrap. */
private fun Modifier.roomBeforeButtons(least: Dp = 6.dp, full: Dp = 17.dp): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minWidth = 0, maxWidth = (constraints.maxWidth - least.roundToPx()).coerceAtLeast(0)))
    layout((placeable.width + full.roundToPx()).coerceAtMost(constraints.maxWidth), placeable.height) { placeable.place(0, 0) }
}

/** How a queued message waits: a clock beside the first line of the words, which wrap, in the middle of the buttons. */
@Composable
private fun QueuedStatus(status: String, modifier: Modifier) {
    val palette = LocalPalette.current
    val style = Theme.smallFont.copy(lineBreak = LineBreak.Paragraph.copy(strategy = LineBreak.Strategy.Balanced))
    Box(modifier.heightIn(min = RowButton.size.height), contentAlignment = Alignment.CenterStart) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            LevelWithFirstLine(wraps = true) { Icon(Symbol.Clock, iconSize(text = TextSize.Xs), color = palette.mutedForeground) }
            Text(status, style = style, color = palette.mutedForeground)
        }
    }
}

/** The model a queued message switches the thread to, over the message: an arrow, the agent's logo and the model's name, as the line across the transcript will name it. */
@Composable
private fun SwitchLabel(end: HandoffEnd, modifier: Modifier) {
    val palette = LocalPalette.current
    val size = ControlSize.Small
    val style = Theme.smallFont.copy(lineBreak = LineBreak.Paragraph.copy(strategy = LineBreak.Strategy.Balanced))
    Box(modifier.heightIn(min = scaled(16f).dp), contentAlignment = Alignment.CenterStart) {
        Row(horizontalArrangement = Arrangement.spacedBy(size.gap), verticalAlignment = Alignment.Top) {
            LevelWithFirstLine(wraps = true) { Icon(Symbol.ArrowRight, size.smallSymbol, color = palette.mutedForeground) }
            LevelWithFirstLine(wraps = true) { AgentIcon(end.agent, size = size.symbol) }
            MarkedText(
                end.words(palette), style, color = palette.foreground,
                inlineContent = GatewayMark.content(palette.foreground, TextSize.Xs, size.symbol),
            )
        }
    }
}

/** The model, the gateway's symbol where the account runs through it, and the account after a muted dot. */
private fun HandoffEnd.words(palette: Palette): AnnotatedString = buildAnnotatedString {
    append(label)
    account?.let { account ->
        withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append(" · ") }
        append(account)
    }
}.proxied(gateway, pinned)

/** The room a row keeps above and under what it shows, apart from the rows around it, in a `chat` or a thread. */
fun RowModel.room(chat: Boolean): Pair<Dp, Dp> = when (kind) {
    is RowModel.Kind.Prose -> (3 + above).dp to (Typesetter.PROSE_GAP - 3).dp
    is RowModel.Kind.Code -> margins(chat, 4.dp, 10.dp)
    else -> 0.dp to 0.dp
}

/**
 * The room a code box, a card, a picture or a program keeps above and below it: its own in a thread, and in a `chat` a bubble's
 * above it and none below, so that what a bot says in a run stands as far apart as its bubbles.
 */
fun margins(chat: Boolean, above: Dp, below: Dp): Pair<Dp, Dp> = if (chat) ChatBubble.runGap.dp to 0.dp else above to below

/** The room a row keeps around it: `room`, or none in a chat's bubble, which keeps its own. */
@Composable
fun boxRoom(room: Pair<Dp, Dp>): Pair<Dp, Dp> = if (LocalInBubble.current) 0.dp to 0.dp else room

/** A stretch of a reply, whose selection's toolbar starts with Copy, then Quote in the open thread and Side Chat where it can have side chats. */
@Composable
private fun ProseRow(row: RowModel, prose: ProseContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val blocks = remember(prose, palette) { prose.blocks.get(palette) }
    val marks = prose.source.shown(actions.model.marks(row.id))
    QuotableSelection(row.id, "\n") {
        val (above, below) = boxRoom(row.room(actions.chat))
        // Ending a turn's work in a chat, it keeps the speaker's gap under its last baseline, and
        // never less than its gap under what ends it without one, as a rule, code or a table.
        val room = if (row.gapBelow && actions.chat) Modifier.padding(top = above).layout { measurable, constraints ->
            val placeable = measurable.measure(constraints)
            val baseline = placeable[LastBaseline].takeIf { it != AlignmentLine.Unspecified } ?: placeable.height
            val height = maxOf(baseline + ChatBubble.speakerGap.dp.roundToPx(), placeable.height + below.roundToPx())
            layout(placeable.width, height) { placeable.place(0, 0) }
        } else Modifier.padding(top = above, bottom = below)
        Column(Modifier.fillMaxWidth().then(room)) {
            for (block in blocks) ProseBlockView(block, marks, prose.source::written) { _, window -> actions.currentMatch(row.id, window) }
        }
    }
}

/** A message's text, selectable, which copies its paragraphs a blank line apart. */
@Composable
private fun MessageSelection(modifier: Modifier = Modifier, quotes: String? = null, content: @Composable () -> Unit) =
    QuotableSelection(quotes, "\n\n", modifier, content)

/** Text to select, whose pieces copy joined by `separator`, with what can be done to words of the row's message where it is given and can be quoted. */
@Composable
private fun QuotableSelection(rowID: String?, separator: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val actions = LocalTranscript.current
    val texts = LocalRowTexts.current
    val selection = rememberSelectionState()
    val place = remember { SelectionPlace() }
    val copies = modifier.copiesWritten(selection, separator)
    val row = rowID.takeIf { actions.quotes } ?: return QuoteFirst(place) { SelectionContainer(selection, copies, content) }
    val acts = copies.appendTextContextMenuComponents {
        for (act in WordsAct.of(selection.selectedTexts, separator, row, actions, start = { texts?.start(place.bounds) ?: 0 })) {
            item(act.key, act.title) {
                act.run()
                selection.clear()
                close()
            }
        }
    }
    if (!actions.ofThread) return QuoteFirst(place) { SelectionContainer(selection, acts, content) }
    QuoteFirst(place) {
        HighlightMenuArea(menu = { id -> WordsAct.of(texts?.highlighted(id).orEmpty(), separator, row, actions, start = { 0 }) }) {
            SelectionContainer(selection, acts, content)
        }
    }
}

/** Where a selection is on the screen, as its toolbar was last told. */
private class SelectionPlace {
    var bounds: (LayoutCoordinates) -> Rect = { Rect.Zero }
}

/** What the menu of selected words, or of a highlight's, does with them. */
private class WordsAct(val key: Any, val title: String, val symbol: Symbol, val run: () -> Unit) {
    companion object {
        /** The acts on the words of the `pieces`, or none where there are no words. `start` says where they start in the row's text. */
        fun of(pieces: List<AnnotatedString>, separator: String, rowID: String, actions: TranscriptActions, start: () -> Int): List<WordsAct> {
            val change = HighlightChange.of(pieces) ?: return emptyList()
            val words = TextMarks.copied(pieces, separator)
            val quote = WordsAct(QuoteFirstMenu.key, "Quote", Symbol.Quote) { actions.quote(words, rowID) }
            val sideChat = WordsAct(QuoteFirstMenu.sideChatKey, "Side Chat", Symbol.MessagesSquare) { actions.sideChat(words, rowID) }
                .takeIf { actions.startsSideChats }
            if (!actions.ofThread) return listOf(quote)
            return when (change) {
                is HighlightChange.Add -> listOfNotNull(
                    quote, sideChat, WordsAct(QuoteFirstMenu.highlightKey, change.title, change.symbol) { actions.highlight(words, start(), rowID) },
                )
                is HighlightChange.Remove -> listOfNotNull(
                    WordsAct(QuoteFirstMenu.removeKey, change.title, change.symbol) { actions.removeHighlights(change.ids, rowID) }, quote, sideChat,
                )
            }
        }
    }
}

/** Has a tap on a highlight in it open the highlight's `menu` where the finger is. */
@Composable
private fun HighlightMenuArea(menu: (id: String) -> List<WordsAct>, content: @Composable () -> Unit) {
    val state = rememberMenuState()
    var tapped by remember { mutableStateOf("") }
    val onTap = remember<(String) -> Unit> {
        { id ->
            tapped = id
            state.openAtPress()
        }
    }
    Box(Modifier.pressPosition(state), propagateMinConstraints = true) {
        CompositionLocalProvider(LocalHighlightTap provides onTap, content = content)
        MenuPopup(state) {
            for (act in menu(tapped)) item(act.title, act.symbol, run = act.run)
        }
    }
}

/** Has a selection's Copy, and Ctrl+C, give each chip as it is written and the selected pieces joined by `separator`. */
private fun Modifier.copiesWritten(selection: SelectionState, separator: String): Modifier {
    fun copy(): Boolean {
        val copied = TextMarks.copied(selection.selectedTexts, separator)
        if (copied.isEmpty()) return false
        Platform.copy(copied)
        return true
    }
    return filterTextContextMenuComponents { it.key != TextContextMenuKeys.CopyKey }
        .appendTextContextMenuComponents {
            item(QuoteFirstMenu.copyKey, "Copy") {
                copy()
                selection.clear()
                close()
            }
        }
        .onPreviewKeyEvent { event ->
            val copying = event.type == KeyEventType.KeyDown && event.key == Key.C && (event.isCtrlPressed || event.isMetaPressed)
            copying && copy()
        }
}

/** The system's toolbar and menu of selected text, which a transcript's selections share and put their own items first in. */
class SystemTextMenus {
    var toolbar by mutableStateOf<TextContextMenuProvider?>(null)
    var dropdown by mutableStateOf<TextContextMenuProvider?>(null)
}

/** Fills in the `menus`. Compose makes them only inside a selection container, so they are an empty one's. */
@Composable
fun MakesTextMenus(menus: SystemTextMenus) {
    SelectionContainer(Modifier.size(0.dp).focusProperties { canFocus = false }) {
        menus.toolbar = LocalTextContextMenuToolbarProvider.current
        menus.dropdown = LocalTextContextMenuDropdownProvider.current
    }
}

/** Has a selection's toolbar and its menu start with Copy, Quote, Side Chat and Highlight, or with Remove Highlight, which the text's own items would otherwise come before. */
@Composable
private fun QuoteFirst(place: SelectionPlace, content: @Composable () -> Unit) {
    val toolbar = LocalTextContextMenuToolbarProvider.current
    val dropdown = LocalTextContextMenuDropdownProvider.current
    val firsts = remember(toolbar, dropdown) { toolbar?.let { QuoteFirstMenu(it, place) } to dropdown?.let { QuoteFirstMenu(it, place) } }
    CompositionLocalProvider(
        LocalTextContextMenuToolbarProvider provides firsts.first,
        LocalTextContextMenuDropdownProvider provides firsts.second,
        content = content,
    )
}

private class QuoteFirstMenu(private val platform: TextContextMenuProvider, private val place: SelectionPlace) : TextContextMenuProvider {
    override suspend fun showTextContextMenu(dataProvider: TextContextMenuDataProvider) {
        place.bounds = dataProvider::contentBounds
        platform.showTextContextMenu(
            object : TextContextMenuDataProvider by dataProvider {
                override fun data(): TextContextMenuData {
                    val (firsts, rest) = dataProvider.data().components.partition { it.key in firstKeys }
                    return TextContextMenuData(firsts.sortedBy { firstKeys.indexOf(it.key) } + rest)
                }
            },
        )
    }

    companion object {
        val key = Any()
        val sideChatKey = Any()
        val highlightKey = Any()
        val removeKey = Any()
        val copyKey = Any()
        private val firstKeys = listOf(removeKey, copyKey, key, sideChatKey, highlightKey)
    }
}

/** A block of prose, with finding's `marks` in the row's text drawn over it. `written` maps a place in the prose as it shows to the row's text. */
@Composable
fun ProseBlockView(block: ProseBlock, marks: FoundMarks? = null, written: (Int) -> Int = { it }, onCurrent: ((Rect, Rect) -> Unit)? = null) {
    val palette = LocalPalette.current
    val placed = Modifier.padding(top = block.top.dp)
    when (block) {
        is TextBlock -> {
            val style = proseStyle.copy(lineHeight = block.lineHeight)
            val indents = block.indents
            val barred = Modifier.quoteBars(indents.bars, palette.border, block.joined, block.top.dp)
            Row(barred.then(placed).fillMaxWidth().padding(start = indents.marker.dp)) {
                block.marker?.let { marker ->
                    Box(Modifier.markerRoom(indents.markerRoom)) {
                        MarkedText(
                            marker, style, found = marks.within(block.markerOffset, marker.length), onCurrent = onCurrent,
                            sent = { written(block.markerOffset + it) }, underlinesHighlights = false,
                        )
                    }
                }
                val inner = Modifier.quoteBars(indents.innerBars, palette.border).padding(start = indents.inner.dp)
                MarkedText(block.text, style, inner, found = marks.within(block.offset, block.text.length), onCurrent = onCurrent, sent = { written(block.offset + it) })
            }
        }
        is CodeBlock -> Box(placed.fillMaxWidth().padding(start = block.indent.dp)) {
            CodeBox(
                block.language, block.code, block.text, found = marks.within(block.offset, block.text.length), onCurrent = onCurrent,
                sent = { written(block.offset + it) },
            )
        }
        is RuleBlock -> Box(
            placed.fillMaxWidth().height(Theme.proseLineHeight.value.dp).drawBehind {
                drawRect(palette.border, Offset(0f, size.height / 2), Size(size.width, 1.dp.toPx()))
            },
        )
        is TableBlock -> TableView(block, placed, marks, written, onCurrent)
    }
}

/** A list item's marker with `room` before the item's text. It stands whole on one line however wide it is. */
fun Modifier.markerRoom(room: Dp): Modifier = layout { measurable, constraints ->
    val marker = measurable.measure(constraints.copy(minWidth = 0, maxWidth = Constraints.Infinity))
    layout(room.roundToPx() + markerOverrun(room, marker.width), marker.height) { marker.placeRelative(0, 0) }
}

/** How much further in a list item's text starts for a marker `width` wide: not at all where it fits its `room`, or else as many list indents as clear it. In pixels. */
fun Density.markerOverrun(room: Dp, width: Int): Int {
    val fits = room.roundToPx()
    if (width <= fits) return 0
    val step = Typesetter.LIST_INDENT.dp.roundToPx()
    return ceil((width + 4.dp.toPx() - fits) / step).toInt() * step
}

/** Code in a box with its language and a button that copies it, which scrolls sideways when it is wider than the column, or `wraps`. `sent` maps a place in it to the row's text. */
@Composable
fun CodeBox(
    language: String,
    code: String,
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    wraps: Boolean = false,
    radius: Dp = Radius.lg,
    found: List<FoundSpan> = emptyList(),
    onCurrent: ((Rect, Rect) -> Unit)? = null,
    sent: ((Int) -> Int)? = null,
) {
    val palette = LocalPalette.current
    val density = LocalDensity.current
    val piece = rememberTextPiece(sent)
    val style = TextStyle(fontFamily = Theme.mono, fontSize = Theme.codeSize, lineHeight = Theme.codeLineHeight, lineHeightStyle = CentredLines)
    val shown = remember(text, found, palette) { text.withCurrent(found, palette) }
    var layout by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    SurfaceBox(RoundedCornerShape(radius), modifier.fillMaxWidth(), bordered = true) {
        Box(Modifier.fillMaxWidth()) {
            val marked = if (found.isEmpty()) Modifier else Modifier.drawBehind { layout?.let { drawFound(it, found, style, palette) } }
            BasicText(
                shown,
                (if (wraps) Modifier else Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()))
                    .padding(start = 14.dp, top = CodeHeader.height, end = 14.dp, bottom = 12.dp)
                    .then(marked)
                    .reportsCurrent(found, style, density, { layout }, onCurrent)
                    .placesPiece(piece),
                style = style,
                maxLines = linesWithinReach(shown.length, style),
                softWrap = wraps,
                onTextLayout = {
                    layout = it
                    piece?.layout = it
                },
            )
            DisableSelection { CodeHeader(language, code, Modifier.fillMaxWidth()) }
        }
    }
}

@Composable
private fun CodeRow(row: RowModel, content: CodeContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val typeset = content.text
    val text = remember(typeset, palette) { typeset.get(palette) }
    val found = actions.model.marks(row.id).within(0, text.length)
    val (above, below) = boxRoom(row.room(actions.chat))
    SelectionContainer {
        CodeBox(
            content.language, content.code, text, Modifier.padding(top = above, bottom = below), found = found,
            onCurrent = { _, window -> actions.currentMatch(row.id, window) }, sent = { it },
        )
    }
}

@Composable
private fun Thought(thought: ProseContent) {
    val palette = LocalPalette.current
    val blocks = remember(thought, palette) { thought.blocks.get(palette) }
    val selection = rememberSelectionState()
    OnSurface(Surface.Secondary) {
        SelectionContainer(selection, Modifier.copiesWritten(selection, "\n")) {
            Column { for (block in blocks) ProseBlockView(block) }
        }
    }
}

/** A tool call, the agent's thinking, a group of calls or a finished turn's fold: one line, which opens. */
@Composable
private fun ToolRow(row: RowModel, besideName: Modifier? = null) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val kind = row.kind
    val tool = (kind as? RowModel.Kind.Tool)?.content
    val group = (kind as? RowModel.Kind.Group)?.content
    val fold = (kind as? RowModel.Kind.Fold)?.content
    val thought = (kind as? RowModel.Kind.Thinking)?.content
    /** None for a fold, which heads its turn, so its words start where the icons of the turn's work do. */
    val symbol = when {
        tool != null -> tool.symbol
        group != null -> ToolContent.symbol(group.icon)
        fold != null -> null
        else -> Symbol.Brain
    }
    // A call whose server is out of reach has no start: it may not run anymore.
    val running = (tool?.status == ToolContent.Status.Running && tool.startedAt != null) || group?.running == true || fold?.live?.waits == false
    val startedAt = tool?.startedAt ?: group?.startedAt
    val hasDetail = when {
        tool != null -> tool.hasDetail
        thought != null -> thought.blocks.get(palette).isNotEmpty()
        else -> true
    }
    /** For a group or a fold: whether it is open. Their rows are the core's, not a detail here. */
    val open = group?.open ?: fold?.open
    val expanded = open == null && hasDetail && actions.isExpanded(row.id)
    if (expanded && tool != null) LaunchedEffect(tool) { actions.complete(row, tool) }
    val failed = tool?.status == ToolContent.Status.Failed || group?.failed == true
    val liveLabel = fold?.live?.let { it.label(ticking(!it.waits)) }
    val title = remember(row, palette, liveLabel) {
        val (words, target) = when {
            tool != null -> tool.verb to tool.target
            group != null -> group.title to group.target
            fold != null -> (liveLabel ?: fold.label) to ""
            else -> "Thought" to ""
        }
        if (tool?.asked.isNullOrEmpty()) toolTitle(words, target, failed, running, palette) else questionsTitle(words, target, failed, palette)
    }
    val chatFold = fold != null && actions.chat
    // The rows of an open group stand in from the group's own, and a chat's fold starts its words where its answer's bubble's text does.
    val inset = when {
        row.nested -> 24.dp
        chatFold -> ChatBubbleView.padding
        else -> 0.dp
    }
    val line = ToolRow.height - 2.dp
    val bleed = (line - 16.dp) / 2
    val symbolSize = iconSize(text = ToolRow.textSize)
    /** What the row opens starts where its title does. */
    val detailStart = inset + symbolSide(symbolSize) + ToolRow.iconGap
    // A chat's fold stands its words as far below its answer's bubble as the working line's are, and right under a line
    // where a bubble would. The end of a turn's work keeps the gap under its words, as far as the next speaker's bubble
    // stands from one above it.
    val gapBelow = row.gapBelow && actions.chat
    val placed = if (chatFold || gapBelow) Modifier.layout { measurable, constraints ->
        val placeable = measurable.measure(constraints)
        val baseline = placeable[FirstBaseline].takeIf { it != AlignmentLine.Unspecified } ?: placeable.height
        val gap = if (row.underLine) 0f else ChatBubble.speakerGap.dp.toPx()
        val closer = if (chatFold && row.underBubble) ChatBubble.foldCloser.dp.roundToPx() else 0
        val closedCloser = if (fold?.open == false) closer else 0
        val above = if (chatFold) max(0, ceil(gap - baseline + ToolRow.capHeight(this)).roundToInt() - closer) else row.above.dp.roundToPx()
        val height = closedCloser + if (gapBelow && !expanded) baseline + ChatBubble.speakerGap.dp.roundToPx() else placeable.height
        layout(placeable.width, above + height) { placeable.place(0, above) }
    } else Modifier.padding(top = row.above.dp)
    val detailBottom = if (gapBelow) ChatBubble.speakerGap.dp else 9.dp
    Column(if (besideName != null) besideName.height(line) else Modifier.fillMaxWidth().then(placed)) {
        val header = if (besideName != null) Modifier else Modifier.height(ToolRow.height).padding(start = inset)
        Box(header.offset(x = -bleed), contentAlignment = Alignment.CenterStart) {
            HighlightButton(
                onClick = {
                    when {
                        open != null -> actions.toggleRow(row.id)
                        else -> {
                            if (expanded && tool?.status == ToolContent.Status.Running) actions.leaveToolCall(row.itemID)
                            actions.toggleExpansion(row.id)
                        }
                    }
                },
                modifier = Modifier.height(line),
                enabled = hasDetail,
                radius = Radius.sm,
                contentAlignment = Alignment.CenterStart,
            ) {
                Row(Modifier.padding(horizontal = bleed).height(line), verticalAlignment = Alignment.CenterVertically) {
                    if (symbol != null) {
                        Icon(symbol, symbolSize, color = palette.mutedStrongerForeground)
                        Spacer(Modifier.width(ToolRow.iconGap))
                    }
                    ShimmerText(
                        title, if (liveLabel != null) Theme.uiDigits(ToolRow.textSize) else Theme.ui(ToolRow.textSize),
                        palette.mutedStrongerForeground, palette.foreground, running,
                        Modifier.weight(1f, fill = false),
                    )
                    if (hasDetail) {
                        Icon(if (open ?: expanded) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Xs, Modifier.padding(start = 2.dp), color = palette.mutedStrongerForeground)
                    }
                    if (startedAt != null) {
                        val now = ticking(true)
                        Text(Time.elapsed(startedAt, now), Modifier.padding(start = 6.dp), style = Theme.uiDigits(ToolRow.textSize), color = palette.mutedStrongerForeground, maxLines = 1)
                    }
                }
            }
        }
        if (fold != null && !chatFold) {
            FoldRule()
        }
        if (expanded && tool != null && tool.asked.isNotEmpty()) {
            Answers(tool, Modifier.padding(start = detailStart, top = 3.dp, bottom = detailBottom))
        } else if (expanded) {
            val parts = tool?.parts.orEmpty()
            val shape = RoundedCornerShape(Radius.md)
            val images = tool?.images.orEmpty()
            Column(
                Modifier
                    .padding(start = detailStart, top = 3.dp, bottom = detailBottom)
                    .fillMaxWidth()
                    .clip(shape)
                    .background(palette.backgroundSecondary, shape),
            ) {
                if (thought != null) Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) { Thought(thought) }
                OnSurface(Surface.Secondary) {
                    parts.forEachIndexed { index, part ->
                        val id = "${row.id}${RowModel.PART}$index"
                        ToolPartView(part, followed = running, open = actions.isExpanded(id)) { actions.toggleExpansion(id) }
                    }
                }
                if (images.isNotEmpty()) {
                    Column(
                        Modifier.padding(start = 12.dp, end = 12.dp, top = if (parts.isEmpty()) 8.dp else 2.dp, bottom = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) { images.forEach { MediaBox(it, Radius.sm) } }
                }
            }
        }
    }
}

/** The line under a fold, and under what an open one shows. */
@Composable
private fun FoldRule(modifier: Modifier = Modifier) {
    Box(modifier.padding(vertical = ToolRow.ruleGap).fillMaxWidth().height(1.dp).background(LocalPalette.current.border))
}

object ToolRow {
    val height = 36.dp
    val textSize = TextSize.Md
    val targetSize = (textSize.fontSize.value - 1).sp
    val iconGap = 8.dp
    /** The room between a fold's words or its work and the rule under them, and between the rule and the row after. */
    val ruleGap = 4.dp

    /** How tall the capitals of its words are. */
    fun capHeight(density: Density): Float = with(density) {
        val words = ToolRow.textSize.fontSize.toPx()
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { textSize = words }
        -android.graphics.Rect().also { paint.getTextBounds("H", 0, 1, it) }.top.toFloat()
    }
}

/** The questions muted and their answers in the text's own colour, which stand out. */
private fun questionsTitle(questions: String, answer: String, skipped: Boolean, palette: Palette): AnnotatedString = buildAnnotatedString {
    append(if (answer.isEmpty()) questions else "$questions  ")
    withStyle(SpanStyle(color = if (skipped) palette.mutedForeground else palette.foreground)) { append(answer) }
}

/** What opening a question shows: each question over its answer, which stands in under it. */
@Composable
private fun Answers(tool: ToolContent, modifier: Modifier) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.md)
    val skipped = tool.status == ToolContent.Status.Failed
    Column(
        modifier.fillMaxWidth().clip(shape).background(palette.backgroundSecondary, shape).padding(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        tool.asked.forEach { asked ->
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(asked.question, size = TextSize.Sm, color = palette.mutedForeground)
                val answer = asked.answer ?: if (skipped) "Skipped" else null
                val color = if (asked.answer != null) palette.foreground else palette.mutedStrongerForeground
                if (answer != null) Text(answer, Modifier.padding(start = 12.dp), size = TextSize.Sm, color = color)
            }
        }
    }
}

/** A running call's title is all muted, so the band shows on every part of it. */
private fun toolTitle(words: String, target: String, failed: Boolean, running: Boolean, palette: Palette): AnnotatedString = buildAnnotatedString {
    append(if (target.isEmpty()) words else "$words ")
    val targetColor = when {
        failed -> palette.destructive
        running -> palette.mutedStrongerForeground
        else -> palette.mutedForeground
    }
    withStyle(SpanStyle(fontFamily = Theme.mono, fontSize = ToolRow.targetSize, color = targetColor)) { append(target) }
}

/**
 * An agent the thread's agent started, or what it was told of one: its avatar, its title and word,
 * then what it runs on and does or said, and how long it worked. A tap opens it: its thread, or what
 * it did. In the card of an open group it lies on the card, which its rows draw as one.
 */
@Composable
private fun AgentRow(row: RowModel, content: AgentContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val place = content.card
    val linesUp = place == null && AgentRow.linesUp(row, actions.chat)
    val inset = if (place == null) 0.dp else AgentRow.cardPadding
    val top = if (place == AgentContent.Card.First) AgentRow.cardAbove else 0.dp
    val bottom = if (place == AgentContent.Card.Last) AgentRow.cardBelow else 0.dp
    val card = if (place == null) Modifier else Modifier.clipToBounds().drawBehind {
        // A card's rows are one card: each draws the part of it that is its own.
        val overhang = (Radius.lg + 1.dp).toPx()
        val ends = (AgentRow.cardLight - AgentRow.lightGap).toPx()
        val from = if (place == AgentContent.Card.First) top.toPx() - ends else -overhang
        val to = if (place == AgentContent.Card.Last) size.height - bottom.toPx() + ends else size.height + overhang
        val radius = CornerRadius(Radius.lg.toPx())
        val line = 1.dp.toPx()
        drawRoundRect(palette.card, Offset(0f, from), Size(size.width, to - from), radius)
        drawRoundRect(palette.borderCard, Offset(line / 2, from + line / 2), Size(size.width - line, to - from - line), radius, Stroke(line))
    }
    val time = agentTime(content)
    // In a card the light keeps as far from the card's border as from the next row's light, in the card's accent.
    val lit = if (place == null) 0.dp else (AgentRow.cardLight - (AgentRow.cardPadding - AgentRow.bleed)).coerceAtLeast(0.dp)
    CompositionLocalProvider(LocalSurface provides if (place == null) LocalSurface.current else Surface.Card) {
        Box(Modifier.padding(top = row.above.dp).then(card).fillMaxWidth().padding(top = top, bottom = bottom).padding(horizontal = inset).height(AgentRow.height)) {
            HighlightButton(
                onClick = {
                    val thread = content.thread
                    when {
                        content.bot != null -> actions.openBot(content.bot.botID, content.serverID)
                        thread != null -> actions.openThread(thread)
                        else -> actions.openAgent(row.itemID)
                    }
                },
                modifier = Modifier.fillMaxSize().bleed(AgentRow.bleed(linesUp)),
                enabled = content.opens || content.bot != null,
                inset = PaddingValues(horizontal = lit, vertical = AgentRow.lightGap),
                contentAlignment = Alignment.CenterStart,
            ) {
                Row(Modifier.fillMaxSize().padding(horizontal = AgentRow.padding(linesUp)), verticalAlignment = Alignment.CenterVertically) {
                    AgentAvatar(content.agent, content.state, bot = content.bot)
                    Spacer(Modifier.width(AgentRow.avatarGap))
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.Center) {
                        // The title first, then its role and its word in what room is left.
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(content.title, size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                            content.role?.let { Text(it, Modifier.padding(start = 6.dp), size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1) }
                            if (content.flagged) {
                                val color = if (content.state.flagged) content.state.color else palette.mutedForeground
                                Text(content.label, Modifier.padding(start = 6.dp), size = TextSize.Xs, weight = FontWeight.Medium, color = color, maxLines = 1)
                            }
                        }
                        val color = if (content.state == AgentState.Failed) palette.destructive else palette.mutedForeground
                        Text(content.line, Modifier.padding(top = 1.dp), size = TextSize.Xs, color = color, maxLines = 1, inlineContent = GatewayMark.content(color, TextSize.Xs))
                    }
                    if (time.isNotEmpty()) Text(time, Modifier.padding(start = 12.dp), style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1)
                    AgentRowChevron(open = false, shown = content.opens || content.bot != null)
                }
            }
        }
    }
}

/** How long the agent has worked, counted while it works, or for what it was told, when it was. */
@Composable
private fun agentTime(content: AgentContent): String {
    val working = content.at == null && content.state in listOf(AgentState.Working, AgentState.Waiting)
    val now = ticking(working)
    return when {
        content.at != null -> Time.stamp(content.at)
        working -> Time.elapsed(content.startedAt, now)
        else -> content.durationMs?.let { Time.duration(it) } ?: ""
    }
}

@Composable
private fun AgentRowChevron(open: Boolean, shown: Boolean = true) {
    // Hidden, it keeps its room, so that the times of a card's rows line up.
    Icon(if (open) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Xs, Modifier.padding(start = 6.dp).alpha(if (shown) 1f else 0f), color = LocalPalette.current.mutedStrongerForeground)
}

/** Agents started one after the other: their avatars side by side, how many and how they are doing, and how long they have worked. A tap opens it into a card of their rows. */
@Composable
private fun AgentsRow(row: RowModel, content: AgentsContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val now = ticking(content.startedAt != null)
    val time = content.startedAt?.let { Time.elapsed(it, now) } ?: content.durationMs?.let { Time.duration(it) } ?: ""
    val linesUp = AgentRow.linesUp(row, actions.chat)
    Box(Modifier.padding(top = row.above.dp).fillMaxWidth().height(AgentRow.height)) {
        HighlightButton(
            onClick = { actions.toggleRow(row.id) },
            modifier = Modifier.fillMaxSize().bleed(AgentRow.bleed(linesUp)),
            inset = PaddingValues(vertical = 2.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Row(Modifier.fillMaxSize().padding(horizontal = AgentRow.padding(linesUp)), verticalAlignment = Alignment.CenterVertically) {
                AgentAvatars(content.avatars, content.more)
                Spacer(Modifier.width(AgentRow.avatarGap))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.Center) {
                    Text(content.title, size = TextSize.Sm, weight = FontWeight.SemiBold, color = palette.foreground, maxLines = 1)
                    Text(summaryText(content.summary, palette), Modifier.padding(top = 1.dp), size = TextSize.Xs, maxLines = 1)
                }
                if (time.isNotEmpty()) Text(time, Modifier.padding(start = 12.dp), style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground, maxLines = 1)
                AgentRowChevron(content.open)
            }
        }
    }
}

/** Each count in its state's colour, between muted dots. */
private fun summaryText(counts: List<Pair<String, AgentState>>, palette: Palette): AnnotatedString = buildAnnotatedString {
    counts.forEachIndexed { index, (text, state) ->
        if (index > 0) withStyle(SpanStyle(color = palette.mutedStrongerForeground)) { append(" · ") }
        withStyle(SpanStyle(color = state.color(palette))) { append(text) }
    }
}

private object AgentRow {
    val height = scaled(50f).dp
    val avatarGap = scaled(10f).dp
    /** How far a row in a group's card stands in from the card's sides. */
    val cardPadding = scaled(8f).dp
    /** How far in from the card's border a row in it lights, on every side. */
    val cardLight = scaled(4f).dp
    /** How far the light stands in from the row's top and bottom, half the room between two lights. */
    val lightGap = 2.dp
    /** How far the light reaches past the row's sides, so that the avatar lines up with the text. */
    val bleed = scaled(6f).dp
    /** The room above a group's card and under it, which its border stands in from by what the light leaves at the card's ends. */
    val cardAbove = scaled(4f).dp + cardLight - lightGap
    val cardBelow = scaled(10f).dp + cardLight - lightGap

    /** In a chat, outside a fold, a row lines up with the bubbles: its light is their box, and what it shows stands in as far as their text. */
    fun linesUp(row: RowModel, chat: Boolean): Boolean = chat && !row.inFold
    fun bleed(linesUp: Boolean): Dp = if (linesUp) 0.dp else bleed
    fun padding(linesUp: Boolean): Dp = if (linesUp) ChatBubbleView.padding else bleed
}

/** Reaches `by` past both sides of the room it is given. */
private fun Modifier.bleed(by: Dp): Modifier = layout { measurable, constraints ->
    val extra = by.roundToPx()
    val placeable = measurable.measure(constraints.copy(minWidth = constraints.minWidth + extra * 2, maxWidth = constraints.maxWidth + extra * 2))
    layout(placeable.width - extra * 2, placeable.height) { placeable.place(-extra, 0) }
}

@Composable
private fun ErrorRow(row: RowModel, error: RowModel.Kind.Error) {
    val actions = LocalTranscript.current
    val found = actions.model.marks(row.id).within(0, error.message.length)
    val signIn = error.signIn?.let { account -> { actions.signIn(account) } }
    ErrorRow(error.message, found = found, onCurrent = { _, window -> actions.currentMatch(row.id, window) }, sent = { it }, signIn = signIn)
}

@Composable
fun ErrorRow(
    message: String,
    modifier: Modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
    found: List<FoundSpan> = emptyList(),
    onCurrent: ((Rect, Rect) -> Unit)? = null,
    sent: ((Int) -> Int)? = null,
    /** Signs the agent's account in again, whose sign-in stopping is what the message says. */
    signIn: (() -> Unit)? = null,
) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.lg)
    Row(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.destructive.wash(), shape)
            .padding(start = 12.dp, end = 14.dp, top = 10.dp, bottom = 10.dp),
    ) {
        Box(Modifier.width(24.dp).height(scaled(18f).dp), contentAlignment = Alignment.CenterStart) {
            Icon(Symbol.CircleAlert, iconSize(text = TextSize.Sm), color = palette.destructive)
        }
        Column {
            SelectionContainer {
                val style = Theme.ui(TextSize.Sm).copy(lineHeight = (13f * Platform.scale * 1.2f + 5).sp, color = palette.destructive)
                val text = remember(message, palette) { AnnotatedString(message, SpanStyle(color = palette.destructive)) }
                MarkedText(text, style, found = found, onCurrent = onCurrent, sent = sent)
            }
            if (signIn != null) {
                RowButton("Sign In Again", "Sign the agent's account in again", Modifier.padding(top = 10.dp), solid = true, onClick = signIn)
            }
        }
    }
}

/** What a turn changed: how many files and lines, and the files under their folders. A file opens what the turn changed in it in a tab of the panel. */
@Composable
private fun ChangesRow(row: RowModel, changes: ChangesContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val buttonMargin = 6.dp
    SurfaceBox(RoundedCornerShape(Radius.lg), Modifier.padding(top = 12.dp, bottom = 14.dp).fillMaxWidth(), bordered = true) {
        Column(Modifier.padding(bottom = 6.dp)) {
            Row(Modifier.height(scaled(40f).dp), verticalAlignment = Alignment.CenterVertically) {
                val counts = remember(changes, palette) { Typesetter.lineCounts(changes.added, changes.removed, palette) }
                val title = remember(changes, palette) {
                    buildAnnotatedString {
                        withStyle(Theme.ui(TextSize.Sm, androidx.compose.ui.text.font.FontWeight.Medium).toSpanStyle().copy(color = palette.foreground)) { append(changes.title) }
                        if (changes.added + changes.removed > 0) {
                            append("   ")
                            withStyle(Theme.uiDigits(TextSize.Xs, androidx.compose.ui.text.font.FontWeight.Medium).toSpanStyle()) { append(counts) }
                        }
                    }
                }
                Text(title, Modifier.padding(start = 14.dp).weight(1f), maxLines = 1)
                RowButton(
                    "Open Diff", "Show what this turn changed",
                    margin = PaddingValues(start = 2.dp, end = buttonMargin, top = buttonMargin, bottom = buttonMargin),
                ) { actions.openDiff(row.itemID, null) }
            }
            val marks = actions.model.marks(row.id)
            var offset = 0
            for (entry in changes.entries) {
                ChangeEntryRow(row, entry, marks.within(offset, entry.name.length))
                offset += entry.name.length + 1
            }
        }
    }
}

@Composable
private fun ChangeEntryRow(row: RowModel, entry: ChangesContent.Entry, found: List<FoundSpan>) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val x = 12 + entry.depth * 16
    val light = ((if (entry.folder) x else x + 16) - 6).dp
    HighlightButton(
        onClick = { if (entry.folder) actions.toggleFolder(entry.id, row.id) else actions.openDiff(row.itemID, entry.path) },
        modifier = Modifier.fillMaxWidth().height(ChangesRow.entryHeight),
        radius = ControlSize.Regular.radius,
        small = true,
        inset = PaddingValues(start = light, end = 6.dp, top = 1.dp, bottom = 1.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Row(Modifier.padding(start = x.dp, end = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.width(16.dp)) {
                if (entry.folder) Icon(if (entry.open) Symbol.ChevronDown else Symbol.ChevronRight, IconSize.Xs, color = palette.mutedStrongerForeground)
            }
            Box(Modifier.width(24.dp)) {
                Icon(if (entry.folder) Symbol.Folder else FileSymbol.symbol(entry.path), iconSize(text = TextSize.Xs), color = palette.mutedForeground)
            }
            Box(Modifier.weight(1f).padding(end = 12.dp)) {
                MarkedText(
                    AnnotatedString(entry.name), Theme.smallMono, found = found, onCurrent = { _, window -> actions.currentMatch(row.id, window) },
                    color = if (entry.folder) palette.mutedForeground else palette.foreground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                )
            }
            when {
                entry.added + entry.removed > 0 -> {
                    val counts = remember(entry, palette) { Typesetter.lineCounts(entry.added, entry.removed, palette) }
                    Text(counts, style = Theme.uiDigits(TextSize.Xs, androidx.compose.ui.text.font.FontWeight.Medium), maxLines = 1)
                }
                !entry.folder -> Text(Typesetter.changeWord(entry.change, palette), style = Theme.ui(TextSize.Xs, androidx.compose.ui.text.font.FontWeight.Medium), maxLines = 1)
            }
        }
    }
}

object ChangesRow {
    val entryHeight = ControlSize.Regular.height
}

/** Closes a turn: a way to copy the reply, one to answer it where it can be, one to fork the thread after it, and when it ended. */
@Composable
private fun TurnEndRow(row: RowModel, end: TurnEndContent) {
    val actions = LocalTranscript.current
    val reply = if (actions.quotes) ({ actions.reply(row.id) }) else null
    val fork = if (actions.forks) ({ actions.fork(row.itemID) }) else null
    MessageMeta(end.stamp, trailing = false, help = "Copy reply", Modifier.padding(bottom = MessageMeta.roomBelow), reply = reply, fork = fork) { actions.copyReply(row.id) }
}

/** Under a message or a reply: a button that copies it, one that answers it and one that forks the thread after it where they can be, and when it was sent, in that order from the side the message is on. */
@Composable
fun MessageMeta(
    stamp: String, trailing: Boolean, help: String, modifier: Modifier = Modifier,
    reply: (() -> Unit)? = null, fork: (() -> Unit)? = null, copy: () -> Unit,
) {
    val palette = LocalPalette.current
    Row(
        modifier.fillMaxWidth().height(MessageMeta.height),
        horizontalArrangement = Arrangement.spacedBy(MessageMeta.gap, if (trailing) Alignment.End else Alignment.Start),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val time = @Composable { Text(stamp, Modifier.weight(1f, fill = false), style = Theme.smallFont, color = palette.mutedStrongerForeground, maxLines = 1) }
        if (trailing) time()
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (!trailing) CopyButton(help, quiet = true, copy = copy)
            if (reply != null) ActionButton(icon = Symbol.Reply, help = "Reply", quiet = true, onClick = reply)
            if (fork != null) ActionButton(icon = Symbol.GitFork, help = "Fork from here", quiet = true, onClick = fork)
            if (trailing) CopyButton(help, quiet = true, copy = copy)
        }
        if (!trailing) time()
    }
}

object MessageMeta {
    val height = ControlSize.Regular.height
    /** Under the one that ends a turn. */
    val roomBelow = 10.dp
    /** Between the buttons, side by side, and the time. */
    val gap = 4.dp
}

/** Where the thread went on with another agent or account: a line across, broken by the model it left and the one it went on with. */
@Composable
private fun HandoffRow(row: RowModel, handoff: HandoffContent) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val marks = actions.model.marks(row.id)
    val lineGap = ControlSize.Regular.padding
    val labelGap = ControlSize.Regular.gap
    val arrowGap = ControlSize.Small.padding
    @Composable
    fun End(end: HandoffEnd, offset: Int) {
        AgentIcon(end.agent, size = ControlSize.Regular.symbol)
        Spacer(Modifier.width(labelGap))
        val label = end.words(palette)
        val account = end.account.orEmpty()
        val found = marks.within(offset, end.label.length) +
            marks.within(offset + end.label.length + 1, account.length).shifted(label.length - account.length)
        MarkedText(
            label, Theme.smallFont, found = found, onCurrent = { _, window -> actions.currentMatch(row.id, window) },
            color = palette.foreground, maxLines = 1, inlineContent = GatewayMark.content(palette.foreground, TextSize.Xs, ControlSize.Regular.symbol),
        )
    }
    Row(Modifier.fillMaxWidth().height(lineRowHeight), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
        Spacer(Modifier.width(lineGap))
        End(handoff.from, 0)
        Spacer(Modifier.width(arrowGap))
        Icon(Symbol.ArrowRight, ControlSize.Regular.smallSymbol, color = palette.mutedStrongerForeground)
        Spacer(Modifier.width(arrowGap))
        End(handoff.to, handoff.from.label.length + handoff.from.account.orEmpty().length + 2)
        Spacer(Modifier.width(lineGap))
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
    }
}

/** Turns the client doesn't have yet, which it fetches as the row shows. The row comes again with another id while turns are still missing. */
@Composable
private fun GapRow(row: RowModel) {
    val actions = LocalTranscript.current
    LaunchedEffect(row.id) { actions.loadGap(row.id) }
    Box(Modifier.fillMaxWidth().height(ControlSize.Large.height), contentAlignment = Alignment.Center) {
        Spinner(ControlSize.Regular.symbol, color = LocalPalette.current.mutedForeground)
    }
}

/** The height of every line across the transcript, with room above and below to set it apart. */
private val lineRowHeight = ControlSize.Large.height + scaled(8f).dp

/** The height of a line across a chat, 4pt further apart from the rows above and below it. */
internal val chatLineHeight = lineRowHeight + scaled(4f).dp * 2

/** The height of the row's line across: more where it stands apart in a chat. */
private val RowModel.lineHeight: Dp get() = if (apart) chatLineHeight else lineRowHeight

/** Where the agent summarized its conversation: a line across, broken by a symbol and what it shrank its context from and to. */
@Composable
private fun CompactionRow(row: RowModel, label: String) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val found = actions.model.marks(row.id).within(0, label.length)
    val lineGap = ControlSize.Regular.padding
    Row(Modifier.fillMaxWidth().height(row.lineHeight), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
        Spacer(Modifier.width(lineGap))
        Icon(Symbol.ScrollText, ControlSize.Regular.symbol, color = palette.mutedStrongerForeground)
        Spacer(Modifier.width(ControlSize.Regular.gap))
        MarkedText(
            AnnotatedString(label), Theme.smallFont, found = found, onCurrent = { _, window -> actions.currentMatch(row.id, window) },
            color = palette.mutedStrongerForeground, maxLines = 1,
        )
        Spacer(Modifier.width(lineGap))
        Box(Modifier.weight(1f).height(1.dp).background(palette.border))
    }
}

/** A message the server sent the agent by itself, which opens onto what the agent read. */
@Composable
private fun ServerNoteRow(row: RowModel, note: ServerNote) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val color = when (note.tone) {
        "success" -> palette.success
        "warning" -> palette.warning
        else -> palette.foreground
    }
    val words = "${note.label}. ${if (note.open) "Hide" else "Show"} what the agent read"
    val chevron = if (note.open) Symbol.ChevronDown else Symbol.ChevronRight
    NoteLine(row, note.label, note.symbol, chevron, color, words, link = false) { actions.toggleRow(row.id) }
}

/** A line across, broken by a symbol, a label and a chevron, which light together as a tool call's line does and take the finger. A link's stand in a box of its colour, as a thread's chip does, with an arrow for the chevron, and the line keeps as far from that box as from the words of the others. Its label wraps rather than push the line off either side. */
@Composable
internal fun NoteLine(row: RowModel, label: String, icon: Symbol, chevron: Symbol?, color: Color, words: String, link: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val actions = LocalTranscript.current
    val found = actions.model.marks(row.id).within(0, label.length)
    val lineGap = ControlSize.Regular.padding
    val symbolGap = ControlSize.Regular.gap
    val symbol = ControlSize.Regular.symbol
    val light = ToolRow.height - 2.dp
    val bleed = (light - symbolSide(symbol)) / 2
    val reach = if (link) lineGap + bleed else lineGap
    val shape = RoundedCornerShape(Radius.sm)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxWidth().heightIn(min = row.lineHeight), contentAlignment = Alignment.Center) {
        val room = (maxWidth - (shortestNoteLine + reach) * 2 - (symbolSide(symbol) + symbolGap) * (if (chevron != null) 2 else 1)).coerceAtLeast(0.dp)
        val fit = remember(label, room, density) { NoteLabelFit.of(measurer, label, room, density) }
        // A label that wraps starts its lines at its start, with the symbols beside its first line.
        val style = Theme.smallFont.copy(textAlign = if (fit.wraps) TextAlign.Start else TextAlign.Center)
        val besideLabel: @Composable (Symbol) -> Unit = { shown ->
            if (fit.wraps) {
                Box(Modifier.height(fit.firstLine + noteLightMargin * 2), contentAlignment = Alignment.Center) { Icon(shown, symbol, color = color) }
            } else {
                Icon(shown, symbol, color = color)
            }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f).height(1.dp).background(palette.border))
            Spacer(Modifier.width(reach - bleed))
            HighlightButton(
                onClick = onClick,
                modifier = Modifier.heightIn(min = light).semantics { contentDescription = words }.then(
                    if (link) Modifier.background(color.at(Opacity.ColorTint), shape).border(1.dp, color.at(Opacity.ColorTintChart), shape) else Modifier,
                ),
                radius = Radius.sm,
                fill = if (link) color.at(Opacity.ColorTintChart) else null,
                contentAlignment = Alignment.Center,
            ) {
                Row(Modifier.heightIn(min = light).padding(horizontal = bleed), verticalAlignment = if (fit.wraps) Alignment.Top else Alignment.CenterVertically) {
                    besideLabel(icon)
                    Spacer(Modifier.width(symbolGap))
                    MarkedText(
                        AnnotatedString(label), style, found = found,
                        onCurrent = { _, window -> actions.currentMatch(row.id, window) },
                        color = color, modifier = Modifier.widthIn(max = fit.width).padding(vertical = noteLightMargin),
                    )
                    if (chevron != null) {
                        Spacer(Modifier.width(symbolGap))
                        besideLabel(chevron)
                    }
                }
            }
            Spacer(Modifier.width(reach - bleed))
            Box(Modifier.weight(1f).height(1.dp).background(palette.border))
        }
    }
}

/** How a note's label fits its room: as wide as its lines balanced, whether it wraps, and how tall its first line is. */
private class NoteLabelFit(val width: Dp, val wraps: Boolean, val firstLine: Dp) {
    companion object {
        fun of(measurer: TextMeasurer, label: String, room: Dp, density: Density): NoteLabelFit = with(density) {
            val text = AnnotatedString(label)
            val style = Theme.smallFont.copy(lineHeightStyle = Theme.smallFont.lineHeightStyle ?: CentredLines)
            val laid = measurer.measure(text, style, constraints = Constraints(maxWidth = room.roundToPx()))
            NoteLabelFit(measurer.balancedWidth(text, style, room.roundToPx()).toDp(), laid.lineCount > 1, laid.getLineBottom(0).toDp())
        }
    }
}

/** The button at the top of an open note of the server's screen, which shows the screen. */
@Composable
private fun ShowScreenRow() {
    val actions = LocalTranscript.current
    Box(Modifier.fillMaxWidth().height(RowButton.size.height + 8.dp), contentAlignment = Alignment.CenterStart) {
        RowButton("Show", "Show it on the server's screen", solid = true, fill = ButtonVariant.Warning) { actions.openScreen() }
    }
}

/** The shortest the line gets on each side of a server's note before its label wraps. */
private val shortestNoteLine = scaled(24f).dp

/** The room above and under a server's note's label inside its light: as a tool call's for one line. */
private val noteLightMargin = scaled(5f).dp

/** Where the thread moved to another server, or came from one, which opens the thread there. */
@Composable
private fun MovedRow(row: RowModel, moved: MovedThread) {
    val actions = LocalTranscript.current
    NoteLine(row, moved.label, Symbol.ArrowRightLeft, Symbol.ArrowUpRight, LocalPalette.current.process, "${moved.label}. Open it there", link = true) {
        actions.openThread(moved.serverID, moved.threadID)
    }
}

/** Which thread this one was forked from, or which fork of it was merged back. It opens that thread. */
@Composable
private fun ForkRow(row: RowModel, fork: RowModel.Kind.Fork) {
    val actions = LocalTranscript.current
    val symbol = if (fork.merged) Symbol.GitMerge else Symbol.GitFork
    NoteLine(row, fork.label, symbol, Symbol.ArrowUpRight, LocalPalette.current.process, "${fork.label}. Open that thread", link = true) {
        actions.openLinkedThread(fork.url)
    }
}

/** Shown under the transcript while the agent is at work or waits for an approval. */
@Composable
fun WorkingLine(activity: Activity, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(WorkingLine.height)) {
        WorkingWords(activity, Modifier.padding(top = WorkingLine.pad))
    }
}

/** What the working line says, shining while the agent works. */
@Composable
fun WorkingWords(activity: Activity, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val asking = activity.approvals.firstOrNull()?.ask
    val now = ticking(asking == null)
    val words = when {
        asking != null -> asking.waiting
        else -> {
            val verb = if (activity.compacting) "Compacting" else if (activity.thinking) "Thinking" else "Working"
            activity.workingSince?.let { "$verb for ${Time.elapsed(it, now)}" } ?: "$verb…"
        }
    }
    ShimmerText(
        AnnotatedString(words), Theme.uiDigits(WorkingLine.textSize), palette.mutedStrongerForeground, palette.emphasizedForeground, asking == null, modifier,
    )
}

object WorkingLine {
    /** As tall as the row that ends a turn, which takes its place. */
    val height = MessageMeta.height + MessageMeta.roomBelow
    val pad = 5.dp
    val textSize = TextSize.Md

    /**
     * How far below a chat's last bubble the line stands, which puts its words as far below it as the next speaker's bubble
     * would be, or right under a row that keeps its own room. A waiting message under it, which keeps [queuedAbove] above
     * it, stands a speaker's gap under its words, as under a fold. Right under an answer's bubble it stands closer to it,
     * as a fold does, and what comes under it stays where it was.
     */
    fun chatTop(underRoom: Boolean, underBubble: Boolean, queuedAbove: Dp?): Modifier = Modifier.layout { measurable, constraints ->
        val placeable = measurable.measure(constraints)
        val words = WorkingLine.textSize.fontSize.toPx()
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { textSize = words }
        val cap = android.graphics.Rect().also { paint.getTextBounds("H", 0, 1, it) }
        val baseline = pad.toPx() - paint.fontMetricsInt.ascent
        val speakerGap = ChatBubble.speakerGap.dp.toPx()
        val gap = if (underRoom) 0f else speakerGap
        val top = ceil(gap - (baseline + cap.top)).roundToInt()
        val height = when (queuedAbove) {
            null -> placeable.height + top
            else -> (top + baseline + speakerGap - queuedAbove.toPx()).roundToInt()
        }
        val closer = if (underBubble) ChatBubble.foldCloser.dp.roundToPx() else 0
        layout(placeable.width, max(0, height)) { placeable.place(0, top - closer) }
    }
}
