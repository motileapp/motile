package app.motile.transcript

import android.graphics.PathMeasure
import android.os.Build
import android.text.TextDirectionHeuristics
import app.motile.core.ChipKind
import app.motile.core.ChipMention
import app.motile.core.MemberMention
import app.motile.core.ModelMention
import app.motile.core.RevealLight
import app.motile.core.ServerMention
import app.motile.core.ViewedMedia
import app.motile.media.hiddenUnderViewer
import app.motile.composer.SkillChip

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.isSpecified
import app.motile.core.FoundSpan
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.ImageBitmap
import app.motile.DemoHooks
import app.motile.platform.scaled
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.ResolvedTextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.theme.at
import app.motile.theme.highlight
import app.motile.theme.value
import app.motile.theme.symbolSide
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.CopyButton
import app.motile.ui.Text
import app.motile.ui.drawSymbol
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.delay

/**
 * A button of words inside a row. A bordered one is drawn as a regular button is, with a line
 * around it, which fills it when lit with `litAsBorder`; a solid one is filled as `fill` is, in the text's colour unless said; the others light under a finger. `margin` is room
 * around it that still takes the press, so buttons that touch each other and the row's edge look apart.
 */
@Composable
fun RowButton(
    title: String, help: String, modifier: Modifier = Modifier, bordered: Boolean = false, litAsBorder: Boolean = false, solid: Boolean = false, danger: Boolean = false,
    fill: ButtonVariant = ButtonVariant.Solid, margin: PaddingValues = PaddingValues(0.dp), onClick: () -> Unit,
) {
    val variant = when {
        solid -> fill
        bordered -> if (litAsBorder) ButtonVariant.Line else ButtonVariant.Outline
        danger -> ButtonVariant.DangerGhost
        else -> ButtonVariant.Ghost
    }
    val frames = DemoHooks.rowButtons
    val placed = if (frames == null) modifier else modifier.onGloballyPositioned { frames[title] = it }
    ActionButton(title = title, help = help, modifier = placed, variant = variant, size = RowButton.size, margin = margin, onClick = onClick)
}

object RowButton {
    val size = ControlSize.Regular
}

/** A round button of one symbol over a picture. */
@Composable
fun OverlayButton(symbol: Symbol, help: String, size: ControlSize, modifier: Modifier = Modifier, onClick: () -> Unit) {
    ActionButton(icon = symbol, help = help, modifier = modifier, variant = ButtonVariant.Overlay, size = size, round = true, onClick = onClick)
}

/** The box an image or a video is shown in: empty until the picture is there. */
@Composable
fun PictureBox(
    picture: ImageBitmap?,
    modifier: Modifier = Modifier,
    radius: Dp = PictureBox.radius,
    checker: Checker? = null,
    drawn: DpSize? = null,
    /** What it shows, whose picture alone hides while the viewer's lies over it. */
    viewed: ViewedMedia? = null,
    /** What it is filled and edged like until the picture is there. */
    surface: Surface = Surface.Secondary,
    /** Its picture is at opacity lit-picture, under a pointer or a finger. */
    lit: Boolean = false,
    /**
     * The number of the lighting that rings it find-current, as Show in Chat lights it: once it is `pictured`, the ring grows out of its
     * edge, holds, then shrinks back, and `rung` is told it started.
     */
    edgeLit: Int? = null,
    pictured: Boolean = picture != null,
    rung: (Int) -> Unit = {},
    content: @Composable BoxScope.() -> Unit = {},
) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(radius)
    val behind = if (picture != null && checker != null) Modifier.checkerboard(checker) else Modifier.background(surface.color(palette), shape)
    val ring = remember { Animatable(0f) }
    val onRung by rememberUpdatedState(rung)
    LaunchedEffect(edgeLit, pictured) {
        ring.snapTo(0f)
        if (edgeLit == null || !pictured) return@LaunchedEffect
        onRung(edgeLit)
        ring.animateTo(PictureBox.ring.value, tween(RevealLight.GROWS, easing = EaseInOut))
        delay(RevealLight.HOLDS.toLong())
        ring.animateTo(0f, tween(RevealLight.FADES, easing = EaseInOut))
    }
    val ringColor = palette.findCurrent
    val ringed = Modifier.drawBehind {
        val width = ring.value.dp.toPx()
        if (width <= 0f) return@drawBehind
        val reach = width / 2
        drawRoundRect(ringColor, Offset(-reach, -reach), Size(size.width + width, size.height + width), CornerRadius(radius.toPx() + reach), style = Stroke(width))
    }
    Box(modifier.then(ringed).clip(shape).then(behind).border(1.dp, surface.border(palette), shape)) {
        val fill = drawn?.let { Modifier.align(Alignment.Center).sizeIn(maxWidth = it.width, maxHeight = it.height).fillMaxSize() } ?: Modifier.fillMaxSize()
        val shown = if (lit) Opacity.LitPicture.value(LocalDark.current) else 1f
        if (picture != null) Image(picture, null, fill.hiddenUnderViewer(viewed).alpha(shown), contentScale = ContentScale.Fit)
        content()
    }
}

object PictureBox {
    val radius = Radius.lg
    /** How wide the ring Show in Chat lights around a picture grows. */
    val ring = 2.dp
}

/** What a picture's see-through parts show, as image editors do. */
enum class Checker {
    Light, Dark;

    private fun colors(palette: Palette) = when (this) {
        Light -> palette.checkerLight to palette.checkerLightAlternate
        Dark -> palette.checkerDark to palette.checkerDarkAlternate
    }

    /** The line around a picture lying on it, in the viewer. */
    fun frame(palette: Palette): Color = when (this) {
        Light -> palette.checkerLightFrame
        Dark -> palette.checkerDarkFrame
    }

    /** How light it is on average. */
    fun luminance(palette: Palette): Double = colors(palette).let { (one, other) -> (one.luminance() + other.luminance()) / 2.0 }

    /** The checkerboard as a brush of squares `side` pixels wide, from the drawing's origin. */
    fun brush(palette: Palette, side: Int): Brush = brushes.getOrPut(this to side) {
        val (one, other) = colors(palette)
        val tile = ImageBitmap(side * 2, side * 2)
        val canvas = androidx.compose.ui.graphics.Canvas(tile)
        val paint = Paint()
        paint.color = one
        canvas.drawRect(0f, 0f, side * 2f, side * 2f, paint)
        paint.color = other
        canvas.drawRect(side.toFloat(), 0f, side * 2f, side.toFloat(), paint)
        canvas.drawRect(0f, side.toFloat(), side.toFloat(), side * 2f, paint)
        ShaderBrush(ImageShader(tile, TileMode.Repeated, TileMode.Repeated))
    }

    companion object {
        /** How large a square is when the picture isn't zoomed. */
        val square = scaled(8f).dp
        private val brushes = HashMap<Pair<Checker, Int>, Brush>()
    }
}

/** Lays the checkerboard behind what is drawn, its squares `Checker.square` wide on screen. */
@Composable
fun Modifier.checkerboard(checker: Checker): Modifier {
    val palette = LocalPalette.current
    val side = with(LocalDensity.current) { Checker.square.roundToPx() }.coerceAtLeast(1)
    val brush = checker.brush(palette, side)
    return drawBehind { drawRect(brush) }
}

/** How much of something has arrived, as a ring that fills clockwise from the top. It grows smoothly but goes back at once. */
@Composable
fun ProgressRing(fraction: Double, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    val shown = remember { Animatable(fraction.toFloat().coerceIn(0f, 1f)) }
    LaunchedEffect(fraction) {
        val target = fraction.toFloat().coerceIn(0f, 1f)
        if (target < shown.value) shown.snapTo(target) else shown.animateTo(target)
    }
    Canvas(modifier) {
        val line = 2.dp.toPx()
        val side = min(size.width, size.height) - line
        val topLeft = Offset((size.width - side) / 2, (size.height - side) / 2)
        val stroke = Stroke(line, cap = StrokeCap.Round)
        drawArc(palette.mutedStrongestForeground, 0f, 360f, false, topLeft, Size(side, side), style = stroke)
        drawArc(palette.foreground, -90f, 360f * shown.value, false, topLeft, Size(side, side), style = stroke)
    }
}

/** The top of a code box: the language, and a button that copies the code. */
@Composable
fun CodeHeader(language: String, code: String, modifier: Modifier = Modifier) {
    val palette = LocalPalette.current
    Row(modifier.height(CodeHeader.height), verticalAlignment = Alignment.CenterVertically) {
        Text(
            language.ifEmpty { "text" }, Modifier.padding(start = 14.dp).weight(1f), style = Theme.smallMono,
            color = palette.mutedForeground, maxLines = 1,
        )
        CopyButton("Copy code", Modifier.padding(CodeHeader.buttonInset)) { Platform.copy(code) }
    }
}

object CodeHeader {
    val buttonInset = 4.dp
    val height: Dp = ControlSize.Regular.height + buttonInset * 2
}

/** A rounded dashed line around the view, `dash` long with `gap` between, as a message that waits is drawn. */
fun Modifier.dashedBorder(color: Color, radius: Dp, dash: Dp = 2.dp, gap: Dp = 3.dp): Modifier = drawBehind {
    val inset = 0.5.dp.toPx()
    val corner = max(0f, radius.toPx() - inset)
    drawRoundRect(
        color,
        topLeft = Offset(inset, inset),
        size = Size(size.width - inset * 2, size.height - inset * 2),
        cornerRadius = CornerRadius(corner),
        style = Stroke(1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(dash.toPx(), gap.toPx()))),
    )
}

/** A line across it whose bottom is `at` pixels down, dotted as [dashedBorder] is; none at 0. */
fun Modifier.dashedDivider(color: Color, dash: Dp = 2.dp, gap: Dp = 3.dp, at: () -> Int): Modifier = drawBehind {
    val bottom = at()
    if (bottom == 0) return@drawBehind
    val y = bottom - 0.5.dp.toPx()
    val dashes = PathEffect.dashPathEffect(floatArrayOf(dash.toPx(), gap.toPx()))
    drawLine(color, Offset(0f, y), Offset(size.width, y), 1.dp.toPx(), pathEffect = dashes)
}

/** The bars beside quoted text, each as far in as it says. All but the first `joined` start `top` further down. */
fun Modifier.quoteBars(bars: List<Float>, color: Color, joined: Int = bars.size, top: Dp = 0.dp): Modifier {
    if (bars.isEmpty()) return this
    return drawBehind {
        for ((level, bar) in bars.withIndex()) {
            val from = if (level < joined) 0f else top.toPx()
            drawRect(color, Offset(bar.dp.toPx(), from), Size(2.dp.toPx(), size.height - from))
        }
    }
}

/**
 * The time on the frame clock, which every label that shines reads, so that their bands move
 * together. Read it while drawing, so that only drawing follows it.
 */
@Composable
fun frameTime(running: Boolean): State<Long> = produceState(0L, running) {
    if (!running) return@produceState
    while (true) withFrameMillis { value = it }
}

object Shimmer {
    const val BAND_WIDTH = 72f
    const val PERIOD = 2200L
}

/**
 * Words with a bright copy over them, seen only through a soft band that sweeps across while
 * `sweeps`, as a label that says something is under way.
 */
@Composable
fun ShimmerText(text: AnnotatedString, style: TextStyle, color: Color, bright: Color, sweeps: Boolean, modifier: Modifier = Modifier) {
    val dark = LocalDark.current
    val shines = sweeps && !Platform.reducesMotion
    val time = frameTime(shines)
    /** The same words in the same fonts, all in the bright colour. */
    val brightText = remember(text) {
        AnnotatedString(text.text, text.spanStyles.map { AnnotatedString.Range(it.item.copy(color = Color.Unspecified), it.start, it.end) })
    }
    Box(modifier) {
        Text(text, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (!shines) return@Box
        val edge = Opacity.ShimmerBandEdge.value(dark)
        val middle = Opacity.ShimmerBandMiddle.value(dark)
        Text(
            brightText, style = style, color = bright, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                .drawWithContent {
                    drawContent()
                    val band = Shimmer.BAND_WIDTH.dp.toPx()
                    val phase = (time.value % Shimmer.PERIOD) / Shimmer.PERIOD.toFloat()
                    val center = -band / 2 + phase * (size.width + band)
                    val start = center - band / 2
                    val mask = Brush.horizontalGradient(
                        0f to Color.Black.copy(alpha = 0f),
                        0.15f to Color.Black.copy(alpha = edge),
                        0.35f to Color.Black.copy(alpha = middle),
                        0.5f to Color.Black,
                        0.65f to Color.Black.copy(alpha = middle),
                        0.85f to Color.Black.copy(alpha = edge),
                        1f to Color.Black.copy(alpha = 0f),
                        startX = start, endX = start + band,
                    )
                    drawRect(mask, blendMode = BlendMode.DstIn)
                },
        )
    }
}

/** A laid out piece of a row's text, and `sent`, where a place in it is in the text the core sent. */
class TextPiece {
    var sent: (Int) -> Int = { it }
    var layout: TextLayoutResult? = null
    var coordinates: LayoutCoordinates? = null
}

/** The pieces of a row's text as they are laid out, for where finding starts in the row. */
class RowTexts {
    private val pieces = mutableSetOf<TextPiece>()

    fun add(piece: TextPiece) = pieces.add(piece)

    fun remove(piece: TextPiece) = pieces.remove(piece)

    /** Where the first whole line at or below `below` in the window starts in the text the core sent, or the text's end when none does. */
    fun offset(below: Float): Int {
        var end = 0
        var first: Pair<Float, Int>? = null
        for (piece in pieces) {
            val layout = piece.layout ?: continue
            val coordinates = piece.coordinates?.takeIf { it.isAttached } ?: continue
            val top = coordinates.positionInWindow().y
            end = max(end, piece.sent(layout.layoutInput.text.length))
            val line = (0 until layout.lineCount).firstOrNull { top + layout.getLineTop(it) >= below } ?: continue
            val at = top + layout.getLineTop(line) to piece.sent(layout.getLineStart(line))
            if (first == null || at.first < first.first || (at.first == first.first && at.second < first.second)) first = at
        }
        return first?.second ?: end
    }

    /** The words of the highlight `id`, a part for each piece, from the top. */
    fun highlighted(id: String): List<AnnotatedString> = pieces
        .filter { it.coordinates?.isAttached == true }
        .sortedWith(compareBy({ it.coordinates?.positionInWindow()?.y }, { it.coordinates?.positionInWindow()?.x }))
        .flatMap { piece ->
            val text = piece.layout?.layoutInput?.text ?: return@flatMap emptyList()
            text.getStringAnnotations(TextMarks.highlight, 0, text.length).filter { it.item == id }.map { text.subSequence(it.start, it.end) }
        }

    /** Where what `bounds` gives the box of, in a piece's coordinates, starts in the text the core sent. */
    fun start(bounds: (LayoutCoordinates) -> Rect): Int {
        var nearest: Pair<Float, Int>? = null
        for (piece in pieces) {
            val layout = piece.layout ?: continue
            val box = bounds(piece.coordinates?.takeIf { it.isAttached } ?: continue)
            val at = Offset(box.left + 1, box.top + 1)
            if (at.y < 0 || at.y > layout.size.height) continue
            val beside = max(0f, max(-at.x, at.x - layout.size.width))
            if (nearest == null || beside < nearest.first) nearest = beside to piece.sent(layout.getOffsetForPosition(at))
        }
        return nearest?.second ?: 0
    }
}

/** Where a tap on a highlight goes, with the highlight's id, where highlights can be changed. */
val LocalHighlightTap = staticCompositionLocalOf<((String) -> Unit)?> { null }

/** The pieces of the row being composed, which its texts join. */
val LocalRowTexts = staticCompositionLocalOf<RowTexts?> { null }

/** A piece of the row's text that joins its row's while composed, or null outside a row or without `sent`. */
@Composable
fun rememberTextPiece(sent: ((Int) -> Int)?): TextPiece? {
    val texts = LocalRowTexts.current ?: return null
    sent ?: return null
    val piece = remember(texts) { TextPiece() }
    piece.sent = sent
    DisposableEffect(texts, piece) {
        texts.add(piece)
        onDispose { texts.remove(piece) }
    }
    return piece
}

/** Keeps where the text is placed in its piece. */
fun Modifier.placesPiece(piece: TextPiece?): Modifier = if (piece == null) this else onPlaced { piece.coordinates = it }

/**
 * Text with what its text system can't draw drawn behind it: the rounded boxes of inline code and
 * the chips of skills, from the marks `Typesetter` left in it, and finding's matches in the thread,
 * `found`. A model's chip opens the model's sheet, and a server's the sheet of what its machine does; each stays lit while it is open. `onCurrent` is told where the current match is, in the text and in the window. `sent`
 * maps a place in it to the row's text, where finding starts.
 */
@Composable
fun MarkedText(
    text: AnnotatedString,
    style: TextStyle,
    modifier: Modifier = Modifier,
    found: List<FoundSpan> = emptyList(),
    onCurrent: ((Rect, Rect) -> Unit)? = null,
    sent: ((Int) -> Int)? = null,
    color: Color = LocalForeground.current,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Ellipsis,
    inlineContent: Map<String, InlineTextContent> = emptyMap(),
    underlinesHighlights: Boolean = true,
) {
    val piece = rememberTextPiece(sent)
    val palette = LocalPalette.current
    val dark = LocalDark.current
    val marks = remember(text) {
        TextMarks.all
            .flatMap { text.getStringAnnotations(it, 0, text.length) }
    }
    val highlights = remember(text) { text.getStringAnnotations(TextMarks.highlight, 0, text.length) }
    val (codes, chips) = remember(marks) { marks.partition { it.tag == TextMarks.code } }
    val mentions = remember(marks) { marks.filter { it.tag in TextMarks.mentions } }
    val transcript = if (mentions.isEmpty()) null else LocalTranscript.current
    val store = transcript?.store
    val shown = remember(text, found, palette) {
        text.withCurrent(found, palette).opening(mentions) { mark ->
            val opener = transcript ?: return@opening
            val mention = ChipMention.ofMark(mark.item) ?: return@opening
            opener.store.showSheet(mention, opener.store.anyThread(opener.model.threadID ?: "")?.serverID ?: "")
        }
    }
    var layout by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    var lit by remember(text) { mutableStateOf<Int?>(null) }
    val density = LocalDensity.current
    val opens = remember(marks) { marks.filter { it.tag != TextMarks.code && it.tag != TextMarks.skill } }
    val lights = if (opens.isEmpty()) modifier else modifier.lightsChip { at ->
        lit = at?.let { point -> layout?.let { laid -> opens.firstOrNull { laid.holds(it.start, it.end, point) }?.start } }
    }
    val onHighlight = LocalHighlightTap.current
    val taps = if (highlights.isEmpty() || onHighlight == null) lights else lights.watchesTaps { point ->
        val laid = layout ?: return@watchesTaps
        val at = laid.getOffsetForPosition(point)
        if (shown.hasLinkAnnotations(at, at + 1)) return@watchesTaps
        highlights.firstOrNull { laid.holds(it.start, it.end, point) }?.let { onHighlight(it.item) }
    }
    val drawn = if (marks.isEmpty() && found.isEmpty() && highlights.isEmpty()) taps else taps.drawBehind {
        val laid = layout ?: return@drawBehind
        for (code in codes) drawCode(laid, code.start, code.end, palette)
        if (underlinesHighlights) drawHighlights(laid, highlights.map { FoundSpan(it.start, it.end, current = false) }, style, codes, palette.highlight)
        drawFound(laid, found, style, palette)
        for (mark in chips) {
            val open = when (mark.tag) {
                TextMarks.server -> ServerMention.ofMark(mark.item)?.let { (if (it.group) store?.chipServerGroup?.id else store?.statsServerID) == it.id } == true
                TextMarks.model -> store?.mentionedModel?.mention == ModelMention.ofMark(mark.item)
                TextMarks.member -> store?.chipBotID != null && store.chipBotID == (ChipMention.ofMark(mark.item) as? MemberMention)?.face?.botID
                else -> false
            }
            drawChip(laid, mark.start, mark.end, chipKind(mark.tag), mark.item, palette, dark, mark.start == lit || open)
        }
    }
    Text(
        shown, drawn.reportsCurrent(found, style, density, { layout }, onCurrent).placesPiece(piece), style = style,
        color = color, maxLines = maxLines, overflow = overflow, inlineContent = inlineContent,
        onTextLayout = {
            layout = it
            piece?.layout = it
        },
    )
}

/** The text with each model's or server's chip opening its sheet, which `open` is told of. */
private fun AnnotatedString.opening(mentions: List<AnnotatedString.Range<String>>, open: (AnnotatedString.Range<String>) -> Unit): AnnotatedString {
    if (mentions.isEmpty()) return this
    val builder = AnnotatedString.Builder(this)
    for (mention in mentions) builder.addLink(LinkAnnotation.Clickable(mention.tag) { open(mention) }, mention.start, mention.end)
    return builder.toAnnotatedString()
}

/**
 * Says where the finger is down or the pointer rests, or `null` once the finger lifts, moves as one that scrolls does, or the pointer
 * leaves. It only watches, so the text's links and the scrolling still take the touches.
 */
private fun Modifier.lightsChip(at: (Offset?) -> Unit): Modifier = pointerInput(Unit) {
    val slop = viewConfiguration.touchSlop
    awaitPointerEventScope {
        var down: Offset? = null
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            val change = event.changes.firstOrNull() ?: continue
            val from = down
            when {
                event.type == PointerEventType.Exit -> { down = null; at(null) }
                change.changedToDown() -> { down = change.position; at(change.position) }
                change.changedToUp() -> { down = null; at(change.position.takeIf { change.type == PointerType.Mouse }) }
                from != null && (change.position - from).getDistance() > slop -> { down = null; at(null) }
                from == null && !change.pressed -> at(change.position)
            }
        }
    }
}

/** Says where a finger taps. It only watches, so the text's links, its selection and the scrolling still take the touches. */
@Composable
private fun Modifier.watchesTaps(onTap: (Offset) -> Unit): Modifier {
    val tapped by rememberUpdatedState(onTap)
    return pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                var change = down
                while (change.pressed) {
                    change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull null
                    if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) return@withTimeoutOrNull null
                }
                change
            }
            if (up != null) tapped(up.position)
        }
    }
}

/** Whether what stands from `start` to `end` is drawn under `point`, on any of its lines. */
private fun TextLayoutResult.holds(start: Int, end: Int, point: Offset): Boolean = SkillChip.pieces(this, start, end).any { piece ->
    point.y in getLineTop(piece.line)..getLineBottom(piece.line) && point.x in piece.left..piece.right
}

/** The matches moved `by` characters along, to where their piece starts in the text shown. */
fun List<FoundSpan>.shifted(by: Int): List<FoundSpan> = map { it.copy(start = it.start + by, end = it.end + by) }

/** Tells `onCurrent` where the current match is once the text is laid out and placed. */
fun Modifier.reportsCurrent(
    found: List<FoundSpan>,
    style: TextStyle,
    density: Density,
    layout: () -> TextLayoutResult?,
    onCurrent: ((Rect, Rect) -> Unit)?,
): Modifier {
    val current = found.firstOrNull { it.current } ?: return this
    onCurrent ?: return this
    return onGloballyPositioned { coordinates ->
        val laid = layout() ?: return@onGloballyPositioned
        val local = with(density) { foundBox(laid, current.start, current.end, style) } ?: return@onGloballyPositioned
        onCurrent(local, local.translate(coordinates.positionInWindow()))
    }
}

/** The text with the current match in its own colour, which changes nothing of its layout. */
fun AnnotatedString.withCurrent(found: List<FoundSpan>, palette: Palette): AnnotatedString {
    val current = found.firstOrNull { it.current && it.end <= length } ?: return this
    val builder = AnnotatedString.Builder(this)
    builder.addStyle(SpanStyle(color = palette.findCurrentForeground), current.start, current.end)
    return builder.toAnnotatedString()
}

/** Where letters beside each other stand on their line, from its left. */
data class Stretch(val left: Float, val right: Float)

/**
 * How far the letter at `at` stands right of where its layout says. Since Android 15 a line takes away half of the spacing of the
 * letters at its edges, and a place is measured as if its line ended there: short of half the spacing of the letter before it, in
 * the letters that read alike up to the line's edge.
 */
private fun TextLayoutResult.spacingLeftOut(at: Int): Float {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return 0f
    val line = getLineForOffset(at)
    val from = getLineStart(line)
    if (at == from) return 0f
    val spacing = layoutInput.text.spanStyles.lastOrNull { it.start < at && at <= it.end && it.item.letterSpacing.isSp }?.item?.letterSpacing ?: return 0f
    val direction = getBidiRunDirection(at)
    val toEdge = if (direction == getParagraphDirection(at)) at - 1 until getLineEnd(line) else from..at
    if (toEdge.any { getBidiRunDirection(it) != direction }) return 0f
    val half = with(layoutInput.density) { spacing.toPx() } / 2
    return if (direction == ResolvedTextDirection.Ltr) half else -half
}

/** Where the letters from `start` to `end` of one line stand, from left to right: apart where one that reads the other way stands between them. */
fun TextLayoutResult.stretches(start: Int, end: Int): List<Stretch> {
    val line = getLineForOffset(start)
    val from = getLineStart(line)
    val leftToRight = getParagraphDirection(start) == ResolvedTextDirection.Ltr
    val spacing = spacingLeftOut(start)
    if (leftToRight && !TextDirectionHeuristics.ANYRTL_LTR.isRtl(layoutInput.text, from, getLineEnd(line) - from)) {
        return listOf(Stretch(getBoundingBox(start).left + spacing, getBoundingBox(end - 1).right))
    }
    // The boxes of letters are wrong where the direction changes; the selection has a rectangle for each run of letters.
    val selection = PathMeasure(getPathForRange(start, end).asAndroidPath(), false)
    val corner = FloatArray(2)
    val opposite = FloatArray(2)
    val runs = mutableListOf<Stretch>()
    val first = getHorizontalPosition(start, usePrimaryDirection = true)
    do {
        if (!selection.getPosTan(0f, corner, null) || !selection.getPosTan(selection.length / 2, opposite, null)) continue
        val run = Stretch(min(corner[0], opposite[0]), max(corner[0], opposite[0]))
        runs += when {
            spacing > 0 && abs(run.left - first) < 1f -> run.copy(left = run.left + spacing)
            spacing < 0 && abs(run.right - first) < 1f -> run.copy(right = run.right + spacing)
            else -> run
        }
    } while (selection.nextContour())
    val stretches = mutableListOf<Stretch>()
    for (run in runs.sortedBy { it.left }) {
        val last = stretches.lastOrNull()
        if (last == null || run.left > last.right + 0.5f) stretches += run
        else stretches[stretches.lastIndex] = Stretch(last.left, max(last.right, run.right))
    }
    return stretches
}

/** What a span takes of a line, and whether the line before it and the one after go on with it. */
private class SpanLine(val index: Int, val from: Int, val to: Int, val goesBefore: Boolean, val goesOn: Boolean)

private fun TextLayoutResult.lines(span: FoundSpan): List<SpanLine> {
    val text = layoutInput.text
    if (span.end <= span.start || span.end > text.length) return emptyList()
    fun wraps(at: Int) = at > span.start && at < span.end && text[at - 1] != '\n'
    return (getLineForOffset(span.start)..getLineForOffset(span.end - 1)).mapNotNull { line ->
        val from = max(span.start, getLineStart(line))
        val to = min(span.end, getLineEnd(line, visibleEnd = true))
        if (to <= from) null else SpanLine(line, from, to, wraps(getLineStart(line)), wraps(getLineEnd(line)))
    }
}

/** A box behind each match, the current one in its own colour, as tall as its font around the baseline and rounded only where the match starts and ends, not where a line wraps. */
fun DrawScope.drawFound(layout: TextLayoutResult, found: List<FoundSpan>, style: TextStyle, palette: Palette) {
    val pad = 1.dp.toPx()
    val round = CornerRadius(Radius.xs.toPx())
    for (span in found) for (line in layout.lines(span)) {
        val em = emOf(layout.layoutInput.text, style, span.start).toPx()
        val leftToRight = layout.getParagraphDirection(line.from) == ResolvedTextDirection.Ltr
        val stretches = layout.stretches(line.from, line.to)
        stretches.forEachIndexed { index, (left, right) ->
            val cutLeft = index == 0 && if (leftToRight) line.goesBefore else line.goesOn
            val cutRight = index == stretches.lastIndex && if (leftToRight) line.goesOn else line.goesBefore
            val (atLeft, atRight) = (if (cutLeft) CornerRadius.Zero else round) to (if (cutRight) CornerRadius.Zero else round)
            val top = layout.getLineBaseline(line.index) - em * 0.95f - pad
            val box = RoundRect(Rect(left - pad, top, right + pad, top + em * 1.25f + pad * 2), atLeft, atRight, atRight, atLeft)
            drawPath(Path().apply { addRoundRect(box) }, if (span.current) palette.findCurrent else palette.findMatch)
        }
    }
}

/** A line under each highlight, clear of its letters and rounded on every line of the text, which goes under all of one of the `codes` it starts or ends with. */
private fun DrawScope.drawHighlights(
    layout: TextLayoutResult, highlights: List<FoundSpan>, style: TextStyle, codes: List<AnnotatedString.Range<String>>, color: Color,
) {
    val height = 1.5.dp.toPx()
    val room = TextMarks.codeRoom.toPx()
    for (span in highlights) for (line in layout.lines(span)) {
        val before = if (codes.any { it.start == line.from || line.goesBefore && line.from in it.start..<it.end }) room else 0f
        val after = if (codes.any { it.end == line.to || line.goesOn && line.to in it.start + 1..it.end }) room else 0f
        val top = layout.getLineBaseline(line.index) + emOf(layout.layoutInput.text, style, span.start).toPx() * 0.3f + 2.dp.toPx()
        for ((left, right) in layout.stretches(line.from, line.to)) {
            drawRoundRect(color, Offset(left - before, top), Size(right + after - left + before, height), CornerRadius(height / 2))
        }
    }
}

/** Where the match is in the text: the box of its first line. */
private fun Density.foundBox(layout: TextLayoutResult, start: Int, end: Int, style: TextStyle): Rect? {
    val text = layout.layoutInput.text
    if (end <= start || end > text.length) return null
    val em = emOf(text, style, start).toPx()
    val line = layout.getLineForOffset(start)
    val baseline = layout.getLineBaseline(line)
    val stretches = layout.stretches(start, min(end, layout.getLineEnd(line, visibleEnd = true).coerceAtLeast(start + 1)))
    val left = stretches.firstOrNull()?.left ?: return null
    val right = stretches.last().right
    return Rect(left, baseline - em * 0.95f, max(right, left + 1f), baseline + em * 0.3f)
}

/** The size of the font at `offset`: its span's, or else the style's, or else the prose's. */
private fun emOf(text: AnnotatedString, style: TextStyle, offset: Int): TextUnit {
    val span = text.spanStyles.lastOrNull { it.start <= offset && offset < it.end && it.item.fontSize.isSpecified }
    return span?.item?.fontSize ?: style.fontSize.takeIf { it.isSpecified } ?: Theme.proseSize
}

/** The kind of chip a mark draws. */
private fun chipKind(tag: String): ChipKind = when (tag) {
    TextMarks.thread -> ChipKind.Thread
    TextMarks.quote -> ChipKind.Quote
    TextMarks.reply -> ChipKind.Reply
    TextMarks.file -> ChipKind.File
    TextMarks.model -> ChipKind.Model
    TextMarks.server -> ChipKind.Server
    TextMarks.member -> ChipKind.Member
    TextMarks.attachedImage -> ChipKind.AttachedImage
    TextMarks.attachedVideo -> ChipKind.AttachedVideo
    TextMarks.attachedFile -> ChipKind.AttachedFile
    else -> ChipKind.Skill
}

private fun DrawScope.drawChip(
    layout: TextLayoutResult, start: Int, end: Int, chip: ChipKind, name: String, palette: Palette, dark: Boolean, lit: Boolean,
) {
    if (end <= start || end > layout.layoutInput.text.length) return
    val mention = if (chip == ChipKind.Model || chip == ChipKind.Server || chip == ChipKind.Member) ChipMention.ofMark(name) else null
    with(SkillChip) { drawBox(layout, start, end, 0f, palette, dark, chip, name, mention, lit) }
}

/** The rounded box behind inline code. */
private fun DrawScope.drawCode(layout: TextLayoutResult, start: Int, end: Int, palette: Palette) {
    if (end <= start || end > layout.layoutInput.text.length) return
    val fontSize = Theme.inlineCodeFont.fontSize.toPx()
    val pad = TextMarks.codeRoom.toPx()
    for (line in layout.getLineForOffset(start)..layout.getLineForOffset(end - 1)) {
        val from = max(start, layout.getLineStart(line))
        val to = min(end, layout.getLineEnd(line, visibleEnd = true))
        if (to <= from) continue
        val baseline = layout.getLineBaseline(line)
        for ((left, right) in layout.stretches(from, to)) drawRoundRect(
            palette.inlineCode,
            topLeft = Offset(left - pad, baseline - fontSize * 0.95f),
            size = Size(right - left + pad * 2, fontSize * 1.2f),
            cornerRadius = CornerRadius(Radius.xs.toPx()),
        )
    }
}
