package app.motile.transcript.openui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.snapping.SnapLayoutInfoProvider
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import app.motile.LocalStore
import app.motile.core.UiAlign
import app.motile.core.UiBasis
import app.motile.core.UiKind
import app.motile.core.UiLengthUnit
import app.motile.core.UiNode
import app.motile.core.UiRadiusKind
import app.motile.core.UiRole
import app.motile.core.UiSizing
import app.motile.core.UiSlot
import app.motile.core.UiTextStyle
import app.motile.platform.scaled
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.OnSurface
import app.motile.theme.Radius
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.shadow
import app.motile.transcript.ErrorRow
import app.motile.transcript.LocalTranscript
import app.motile.transcript.boxRoom
import app.motile.transcript.margins
import app.motile.transcript.RowModel
import app.motile.ui.DropdownColumn
import app.motile.ui.LocalDropdownColumn
import app.motile.ui.dropdownLeft
import app.motile.ui.lined
import app.motile.ui.reach
import app.motile.ui.reachDp
import app.motile.ui.reachPx
import app.motile.ui.total
import app.motile.ui.withinReach
import androidx.compose.ui.unit.sp
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** The column and the window lengths are measured in. */
val LocalUiExtent = staticCompositionLocalOf { UiExtent(0f, 0f) }

/**
 * A program's row: its views, from the tree core resolves, spaced from the paragraphs around it
 * as a prose table is, or in a chat as a bubble is, and what is wrong with it under them.
 */
@Composable
fun UiRow(row: RowModel, content: UiContent) {
    val store = LocalStore.current
    val actions = LocalTranscript.current
    val threadID = actions.model.threadID ?: return
    val host = remember(threadID, row.id, content.limited) { UiHost(store, threadID, row.id, content.limited) }
    val tree = content.tree
    val errors = content.errors
    val (above, below) = boxRoom(margins(actions.chat, 4.dp, 10.dp))
    BoxWithConstraints(Modifier.fillMaxWidth().padding(top = above, bottom = below)) {
        val width = maxWidth.value
        Column(Modifier.fillMaxWidth()) {
            if (tree != null) {
                val frames = app.motile.DemoHooks.programFrames?.getOrPut(row.id) { UiFrames() }
                CompositionLocalProvider(
                    LocalUiHost provides host,
                    LocalUiFrames provides (frames ?: LocalUiFrames.current),
                    LocalUiStreaming provides !content.complete,
                ) { UiProgram(tree, width) }
            }
            if (errors.isNotEmpty()) ErrorRow(errors.joinToString("\n"), Modifier.padding(top = if (tree != null) 8.dp else 0.dp))
        }
    }
}

/** The program's tree laid out in a column `width` points wide, its texts selected as one. */
@Composable
fun UiProgram(tree: UiNode, width: Float) {
    val window = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp().value }
    val extent = remember(width, window) { UiExtent(width, window) }
    CompositionLocalProvider(
        LocalUiNarrow provides (width < UiStyle.NARROW_BELOW),
        LocalUiExtent provides extent,
        LocalUiTextAlign provides null,
    ) {
        SelectionContainer {
            UiColumnLayout(listOf(0f), UiAlign.Stretch, listOf(keepsWidth(tree)), Modifier.fillMaxWidth()) { UiNodeView(tree) }
        }
    }
}

/** The view of one node, by its component; `inRow`, right in a row, which gives it its width. */
@Composable
fun UiNodeView(node: UiNode, inRow: Boolean = false) {
    when (val kind = node.kind) {
        is UiKind.Col -> UiColumnLayout(kind.spacing, kind.align, kind.children.map(::keepsWidth), Modifier.uiNode(node), fills = fillers(kind.align, kind.children), shares = kind.children.map(::sharesColumn)) {
            Aligned(kind.align) { kind.children.forEach { UiNodeView(it) } }
        }
        is UiKind.Row -> UiRowLayout(kind.gap, kind.align, kind.justify, kind.wrap, kind.sizing, LocalUiExtent.current, Modifier.uiNode(node)) {
            kind.children.forEach { UiNodeView(it, inRow = true) }
        }
        is UiKind.Box -> UiBox(node, kind, inRow)
        is UiKind.Grid -> UiGridLayout(kind.columns, kind.minChildWidth, kind.gap, Modifier.uiNode(node), kind.children.map(::stretchesInGrid)) {
            kind.children.forEach { UiNodeView(it) }
        }
        is UiKind.Card -> UiCard(node, kind)
        is UiKind.Carousel -> UiCarousel(node, kind)
        is UiKind.Popover -> DisableSelection { UiPopover(node, kind) }
        UiKind.Divider -> Box((if (inRow) Modifier.asksForRow().wrapContentHeight(Alignment.Top) else Modifier).uiNode(node).fillMaxWidth().height(1.dp).background(LocalSurface.current.border))
        UiKind.Spacer -> Box(Modifier.uiNode(node))
        is UiKind.Title -> UiTitle(node, kind)
        is UiKind.Text -> UiTextView(node, kind)
        is UiKind.Caption -> UiCaption(node, kind)
        is UiKind.Label -> UiLabel(node, kind)
        is UiKind.Badge -> UiBadge(node, kind)
        is UiKind.Link -> UiLink(node, kind)
        is UiKind.List -> UiList(node, kind)
        is UiKind.ListItem -> UiList(node, UiKind.List(listOf(node), app.motile.core.UiListMarker.Plain, timeline = false, wide = false))
        is UiKind.Markdown -> UiMarkdown(node, kind)
        is UiKind.Quote -> UiQuote(node, kind)
        is UiKind.Code -> UiCode(node, kind)
        is UiKind.Math -> UiCanvasView(node, kind.canvas)
        is UiKind.Button -> DisableSelection { UiButton(node, kind) }
        is UiKind.IconButton -> DisableSelection { UiIconButton(node, kind) }
        is UiKind.Pressable -> DisableSelection { UiPressable(node, kind) }
        is UiKind.ChoiceMark -> UiChoiceMark(node, kind)
        is UiKind.Input -> DisableSelection { UiInput(node, kind) }
        is UiKind.TextArea -> DisableSelection { UiTextArea(node, kind) }
        is UiKind.Select -> DisableSelection { UiSelect(node, kind) }
        is UiKind.SegmentedControl -> DisableSelection { UiSegmented(node, kind) }
        is UiKind.Slider -> DisableSelection { UiSlider(node, kind) }
        is UiKind.Checkbox -> DisableSelection { UiCheckbox(node, kind) }
        is UiKind.RadioGroup -> DisableSelection { UiRadioGroup(node, kind) }
        is UiKind.DatePicker -> DisableSelection { UiDatePicker(node, kind) }
        is UiKind.Timer -> UiTimer(node, kind)
        is UiKind.Form -> UiColumnLayout(kind.spacing, UiAlign.Stretch, kind.children.map(::keepsWidth), Modifier.uiNode(node), shares = kind.children.map(::sharesColumn)) {
            kind.children.forEach { UiNodeView(it) }
        }
        is UiKind.SearchImage -> UiImage(node, kind.query, null, kind.aspectRatio, kind.radius, kind.fit, kind.photos)
        is UiKind.Image -> UiImage(node, kind.alt, kind.src, kind.aspectRatio, kind.radius, kind.fit, kind.photos)
        is UiKind.Icon -> UiIcon(node, kind)
        is UiKind.Table -> UiTable(node, kind)
        is UiKind.Chart -> UiCanvasView(node, kind.canvas)
        is UiKind.Diagram -> UiCanvasView(node, kind.canvas)
        is UiKind.Heatmap -> UiCanvasView(node, kind.canvas)
        is UiKind.Map -> UiMap(node, kind, if (inRow) Modifier.asksForRow() else Modifier)
        is UiKind.MapMarker -> Unit
        is UiKind.YouTube -> UiYouTube(node, kind)
        is UiKind.Flashcard -> DisableSelection { UiFlashcard(node, kind) }
        is UiKind.Celebration -> UiCelebration(node, kind)
        is UiKind.Svg -> UiCanvasView(node, kind.canvas, inRow)
        is UiKind.G, is UiKind.Circle, is UiKind.Ellipse, is UiKind.Rect, is UiKind.Line, is UiKind.Path,
        is UiKind.Polyline, is UiKind.Polygon, is UiKind.SvgText -> Unit
        is UiKind.HtmlView -> UiHtmlView(node, kind)
    }
}

/** A child that stays at its own width at the column's start, even where the column stretches its children. */
fun keepsWidth(node: UiNode): Boolean = when (val kind = node.kind) {
    is UiKind.Button -> !kind.block
    is UiKind.SegmentedControl -> !kind.block
    is UiKind.IconButton, is UiKind.Badge, is UiKind.Icon, is UiKind.Link -> true
    is UiKind.Box -> kind.width != null
    else -> false
}

/** A child that takes its column's width however the column aligns it: it has no width of its own, or holds one that hasn't. */
private fun fillsColumn(node: UiNode): Boolean = when (val kind = node.kind) {
    is UiKind.Col -> kind.children.any(::fillsColumn)
    is UiKind.Form -> kind.children.any(::fillsColumn)
    is UiKind.Row -> takesRow(kind.sizing)
    is UiKind.Box -> when {
        kind.width != null -> false
        kind.direction == app.motile.core.UiDirection.Row -> takesRow(kind.sizing)
        else -> kind.children.any(::fillsColumn)
    }
    is UiKind.Pressable -> kind.card != null || kind.children.any(::fillsColumn)
    is UiKind.Card, is UiKind.Grid, is UiKind.Carousel, UiKind.Divider, is UiKind.List, is UiKind.ListItem, is UiKind.Markdown,
    is UiKind.Quote, is UiKind.Code, is UiKind.Math, is UiKind.Input, is UiKind.TextArea, is UiKind.Select, is UiKind.Slider,
    is UiKind.RadioGroup, is UiKind.DatePicker, is UiKind.Timer, is UiKind.SearchImage, is UiKind.Image, is UiKind.Table,
    is UiKind.Chart, is UiKind.Diagram, is UiKind.Heatmap, is UiKind.Map, is UiKind.YouTube, is UiKind.Flashcard, is UiKind.Svg,
    is UiKind.HtmlView -> true
    else -> false
}

/** A child as wide as a part of the width its column is offered: a Box with a width in %, or a column that holds one. */
private fun sharesColumn(node: UiNode): Boolean = when (val kind = node.kind) {
    is UiKind.Box -> kind.width?.unit == UiLengthUnit.Fraction
    is UiKind.Col -> kind.children.any(::sharesColumn)
    is UiKind.Form -> kind.children.any(::sharesColumn)
    is UiKind.Pressable -> kind.children.any(::sharesColumn)
    else -> false
}

/** A row is as wide as its column when one of its children asks for the row's whole width. */
private fun takesRow(sizing: List<UiSizing>): Boolean = sizing.any { it.basis == UiBasis.Row }

private fun fillers(align: UiAlign, children: List<UiNode>): List<Boolean> =
    if (align == UiAlign.Stretch) emptyList() else children.map(::fillsColumn)

/** The share of a fixed height a child of a column takes: its `flex`, if it is a Box with one. */
private fun flexOf(node: UiNode): Float = (node.kind as? UiKind.Box)?.flex?.coerceAtLeast(0f) ?: 0f

/** Only a grid's framed cells grow to the row's tallest. */
private fun stretchesInGrid(node: UiNode): Boolean = node.kind is UiKind.Card || node.kind is UiKind.Pressable

/** In a column that centres or ends its children, their text lines up the same way. */
@Composable
private fun Aligned(align: UiAlign, content: @Composable () -> Unit) {
    val text = when (align) {
        UiAlign.Center -> TextAlign.Center
        UiAlign.End -> TextAlign.End
        else -> null
    }
    if (text == null) return content()
    CompositionLocalProvider(LocalUiTextAlign provides text, content = content)
}

private fun holdsNodes(kind: UiKind): Boolean = when (kind) {
    is UiKind.Col, is UiKind.Row, is UiKind.Box, is UiKind.Grid, is UiKind.Card, is UiKind.Form, is UiKind.Pressable, is UiKind.Carousel,
    is UiKind.List, is UiKind.ListItem, is UiKind.Table, is UiKind.Flashcard, is UiKind.Popover -> true
    else -> false
}

/** The node's frame for the dumps, and what accessibility is told of it. */
@Composable
fun Modifier.uiNode(node: UiNode): Modifier {
    val framed = withinReach(holdsLines = !holdsNodes(node.kind)).uiFrame(node.id, node.a11y?.label)
    val a11y = node.a11y ?: return framed
    return when (a11y.role) {
        UiRole.Hidden -> framed.clearAndSetSemantics {}
        UiRole.Heading -> framed.semantics { heading() }
        UiRole.Image -> framed.semantics {
            role = Role.Image
            a11y.label?.let { contentDescription = it }
        }
        UiRole.Region -> a11y.label?.let { label -> framed.semantics { contentDescription = label } } ?: framed
        else -> framed
    }
}

/** A shape of the radius core gives, half the shorter side for `full`. */
fun uiShape(radius: app.motile.core.UiRadius?): Shape = when {
    radius == null -> RectangleShape
    radius.kind == UiRadiusKind.Full -> RoundedCornerShape(50)
    else -> RoundedCornerShape(UiStyle.radius(radius))
}

@Composable
private fun UiBox(node: UiNode, kind: UiKind.Box, inRow: Boolean) {
    val surface = LocalSurface.current
    val extent = LocalUiExtent.current
    val shape = uiShape(kind.radius)
    val density = LocalDensity.current
    val around = LocalUiParentHeight.current
    val fixed = kind.height?.let { height ->
        when (height.unit) {
            app.motile.core.UiLengthUnit.Points -> height.value
            app.motile.core.UiLengthUnit.Fraction -> around?.let { it * height.value }
            app.motile.core.UiLengthUnit.Column -> extent.column * height.value
            app.motile.core.UiLengthUnit.Window -> extent.window * height.value
        }
    }
    var box = Modifier.uiNode(node).uiSize(kind.width, kind.height, extent, around, clips = kind.radius != null, longest = density.reachDp(Float.MAX_VALUE), inRow = inRow)
    if (kind.radius != null) box = box.clip(shape)
    kind.background?.let { box = box.background(it.color(), shape) }
    if (kind.border) box = box.border(1.dp, surface.border, shape)
    box = box.padding(density.reachDp(kind.padding))
    val inner = if (kind.innerSurface) surface.inBox else surface
    CompositionLocalProvider(LocalSurface provides inner, LocalUiParentHeight provides fixed?.let { it - 2 * kind.padding }) {
        if (kind.direction == app.motile.core.UiDirection.Row) {
            UiRowLayout(kind.gap, kind.align, kind.justify, kind.wrap, kind.sizing, extent, box) { kind.children.forEach { UiNodeView(it, inRow = true) } }
        } else {
            UiColumnLayout(kind.spacing, kind.align, kind.children.map(::keepsWidth), box, kind.children.map(::flexOf), kind.justify, fillers(kind.align, kind.children)) {
                Aligned(kind.align) { kind.children.forEach { UiNodeView(it) } }
            }
        }
    }
}

/** Motile's card, or a soft box on the surface. */
@Composable
private fun UiCard(node: UiNode, kind: UiKind.Card) {
    val palette = LocalPalette.current
    val surface = LocalSurface.current
    val radius = UiStyle.radius(kind.radius)
    val shape = RoundedCornerShape(radius)
    val padding = kind.padding ?: UiStyle.CARD_PADDING
    val clipped = if (padding < radius.value) Modifier.clip(shape) else Modifier
    val frame = if (kind.soft) {
        clipped.background(surface.color(Surface.Layer.Box), shape)
    } else {
        clipped.background(palette.card, shape).border(1.dp, palette.borderCard, shape)
    }
    val inner = if (kind.soft) surface.inBox else Surface.Card
    CompositionLocalProvider(LocalSurface provides inner) {
        UiColumnLayout(kind.spacing, UiAlign.Stretch, kind.children.map(::keepsWidth), Modifier.uiNode(node).then(frame).padding(LocalDensity.current.reachDp(padding))) {
            kind.children.forEach { UiNodeView(it) }
        }
    }
}

/**
 * Items side by side in a track that scrolls and snaps each item's leading edge to its own; the
 * items as tall as the tallest, a Card or a Pressable stretched to it. Its rings aren't cut: it
 * draws 4 past its top and bottom.
 */
@Composable
private fun UiCarousel(node: UiNode, kind: UiKind.Carousel) {
    val extent = LocalUiExtent.current
    val width = min(kind.itemWidth.coerceIn(80f, 640f), extent.column * 0.85f)
    val scroll = rememberScrollState()
    val bleed = 4.dp
    val density = LocalDensity.current
    val step = with(density) { (width + kind.gap).dp.toPx() }
    val bleedPx = with(density) { bleed.roundToPx() }
    val snapping = remember(scroll, step) {
        object : SnapLayoutInfoProvider {
            override fun calculateSnapOffset(velocity: Float): Float {
                val at = scroll.value / step
                val target = when {
                    velocity > 0 -> ceil(at)
                    velocity < 0 -> floor(at)
                    else -> at.roundToInt().toFloat()
                } * step
                return target.coerceIn(0f, scroll.maxValue.toFloat()) - scroll.value
            }
        }
    }
    val fling = rememberSnapFlingBehavior(snapping)
    Layout(
        content = { kind.children.forEach { UiNodeView(it) } },
        modifier = Modifier
            .uiNode(node)
            .fillMaxWidth()
            .layout { measurable, constraints ->
                val placeable = measurable.measure(constraints.copy(maxHeight = Constraints.Infinity, minHeight = 0))
                layout(placeable.width, max(0, placeable.height - bleedPx * 2).coerceAtMost(constraints.maxHeight)) { placeable.place(0, -bleedPx) }
            }
            .horizontalScroll(scroll, flingBehavior = fling)
            .padding(vertical = bleed),
        measurePolicy = CarouselPolicy(width, kind.gap, kind.fill),
    )
}

private class CarouselPolicy(val width: Float, val gap: Float, val fill: List<Boolean>) : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val item = (width * density).roundToInt()
        val gapPx = reachPx(gap).roundToInt()
        val tallest = measurables.maxOfOrNull { it.maxIntrinsicHeight(item) } ?: 0
        val placeables = measurables.mapIndexed { index, measurable ->
            measurable.measure(reach(item, item, if (fill.getOrNull(index) == true) tallest else 0, tallest))
        }
        val total = List(placeables.size) { item }.total(gapPx)
        return layout(total, tallest) {
            placeables.forEachIndexed { index, placeable -> placeable.place(index * (item + gapPx), 0) }
        }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicHeight(measurables: List<IntrinsicMeasurable>, width: Int): Int =
        measurables.maxOfOrNull { it.maxIntrinsicHeight((this@CarouselPolicy.width * density).roundToInt()) } ?: 0
}

/**
 * A trigger laid inline that opens a popover under it: Motile's popover, as wide as what it holds
 * up to 280, above the trigger where there is no room under it. It closes on a press outside it,
 * on back, and when the transcript moves it.
 */
@Composable
private fun UiPopover(node: UiNode, kind: UiKind.Popover) {
    val host = LocalUiHost.current
    var open by remember { mutableStateOf(kind.open) }
    LaunchedEffect(kind.open) { open = kind.open }
    var placed by remember { mutableStateOf<Float?>(null) }
    fun show(shown: Boolean) {
        if (open == shown) return
        open = shown
        host?.send(node.id, "expand", "open" to shown)
    }
    Box(Modifier.uiNode(node)) {
        Row(
            Modifier
                .withinReach()
                .onGloballyPositioned { coordinates ->
                    val top = coordinates.localToRoot(androidx.compose.ui.geometry.Offset.Zero).y
                    if (open && placed != null && placed != top) show(false)
                    placed = top
                }
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, role = Role.Button) { show(!open) }
                .semantics { node.a11y?.label?.let { contentDescription = it } },
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            UiSlotView(kind.trigger)
        }
        if (open) PopoverPanel(280f, onDismiss = { show(false) }) { UiSlotView(kind.content, popover = true) }
    }
}

/** Motile's popover by what it lies in, placed by [PopoverPlacement], at most [most] wide, its content 8 apart. */
@Composable
internal fun PopoverPanel(most: Float, onDismiss: () -> Unit, content: @Composable () -> Unit) {
    val palette = LocalPalette.current
    val window = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp().value }
    Popup(
        popupPositionProvider = PopoverPlacement(with(LocalDensity.current) { 1.dp.toPx() }, LocalDropdownColumn.current),
        onDismissRequest = onDismiss,
        properties = PopupProperties(focusable = true),
    ) {
        val shape = RoundedCornerShape(Radius.lg)
        OnSurface(Surface.Popover) {
            Column(
                Modifier
                    .padding(12.dp)
                    .widthIn(max = min(most, window - 24f).dp)
                    .shadow(ShadowSize.Md, shape)
                    .background(palette.popover, shape)
                    .border(1.dp, palette.borderPopover, shape)
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                CompositionLocalProvider(LocalDropdownColumn provides null) { content() }
            }
        }
    }
}

/** Where a popover goes: 8 under its trigger at its edge that keeps more of it in the transcript's column, above it where there's no room under it, kept 12 in from the window's edges. */
private class PopoverPlacement(val point: Float, val column: DropdownColumn?) : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize): IntOffset {
        val margin = (12 * point).roundToInt()
        val gap = (8 * point).roundToInt()
        // The popup's content is inset by the margin on every side, for its shadow.
        val left = dropdownLeft(anchorBounds, popupContentSize.width - 2 * margin, column?.across)
        val x = (left - margin).coerceIn(0, max(0, windowSize.width - popupContentSize.width))
        val below = anchorBounds.bottom + gap - margin
        val room = windowSize.height - anchorBounds.bottom - gap
        val above = anchorBounds.top - gap - popupContentSize.height + margin
        val y = if (room < 220 * point && anchorBounds.top > 240 * point) above else below
        return IntOffset(x, y.coerceIn(0, max(0, windowSize.height - popupContentSize.height)))
    }
}

/** A slot's text, or its components side by side. */
@Composable
fun UiSlotView(slot: UiSlot, popover: Boolean = false) {
    val palette = LocalPalette.current
    slot.text?.let { text ->
        val style = UiStyle.text(slot.style).let { if (popover && slot.style == UiTextStyle.Body) it.copy(lineHeight = scaled(21f).sp) else it }
        UiRichText(text, style, palette.foreground)
    }
    slot.children.forEach { UiNodeView(it) }
}
