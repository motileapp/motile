package app.motile.panel

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import app.motile.DemoHooks
import app.motile.LocalStore
import app.motile.core.FoundSpan
import app.motile.core.ServerPath
import app.motile.layout.keyboard
import app.motile.platform.Platform
import app.motile.thread.FindBar
import app.motile.thread.FindCard
import app.motile.transcript.drawFound
import app.motile.transcript.withCurrent
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.IconSize
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.OverPicture
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.theme.at
import app.motile.theme.wash
import app.motile.theme.Opacity
import app.motile.ui.ActionButton
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.MenuPopup
import app.motile.transcript.Typesetter
import app.motile.ui.Text
import app.motile.ui.rememberMenuState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** The sizes of the code view. Lines are as small as on the Mac, so that as much of one fits. */
private object CodeSheet {
    val headingHeight = scaled(34f).dp
    val lineHeight = 18.dp
    val fileGap = 12.dp
    /** The room over the lines of a file shown without its heading. */
    val topRoom = 8.dp
    val mediaInset = 12.dp
    val mediaMaxHeight = 320.dp
    /** The height of an image or a video until its picture is there. */
    val mediaWaitingHeight = 96.dp
    val textInset = 8.dp
    val FONT = TextSize.Xs
    val NUMBER_FONT = TextSize.Xs
    /** A line is drawn no longer than this, which no screen shows past anyway. */
    const val MOST_COLUMNS = 3000
    /** How many lines show above the first of the lines a file is opened at. */
    const val LINES_ABOVE_SHOWN = 3
}

/** Where each file's items are in the list: its heading, and its first line when it shows any. */
private class CodeLayout(document: CodeDocument, collapsed: Set<String>) {
    private val headed = document.headed
    val headings = IntArray(document.files.size)
    private val lineStarts = IntArray(document.files.size) { -1 }
    private val rows = IntArray(document.files.size)

    init {
        var index = 0
        document.files.forEachIndexed { file, code ->
            if (document.headed && file > 0) index += 1
            headings[file] = index
            if (document.headed) index += 1
            if (document.headed && code.path in collapsed) return@forEachIndexed
            if (code.media != null) {
                index += 1
                return@forEachIndexed
            }
            lineStarts[file] = index
            rows[file] = code.lines.size
            index += code.lines.size
        }
    }

    /** The line at the item, when it is one. */
    fun line(item: Int): CodePlace? {
        for (file in lineStarts.indices) {
            val start = lineStarts[file]
            if (start >= 0 && item >= start && item < start + rows[file]) return CodePlace(file, item - start)
        }
        return null
    }

    fun isHeading(item: Int): Boolean = headed && headings.contains(item)

    /** The item of the file's line, when its lines show. */
    fun item(file: Int, line: Int): Int? = lineStarts.getOrNull(file)?.takeIf { it >= 0 }?.plus(line)
}

/** The lines selected, all of them, of one file. */
private data class CodeSelection(val file: Int, val from: Int, val to: Int) {
    fun contains(file: Int, line: Int) = file == this.file && line in from..to
}

/**
 * Shows the files of a diff one under the other, or one whole file, drawing only the lines on
 * screen. The numbers and the headings stay while the lines scroll sideways together, and the
 * heading of the file at the top stays pinned there. Tapping a heading closes or opens its file;
 * holding a line selects it, and dragging on selects the lines down to the finger, to copy.
 *
 * A pull request's diff passes `marks`, which can show a box to mark each file viewed (`onViewed`)
 * and a bar beside the lines with conversations. Where `marks.commentable`, a tap on a line's
 * number calls `onComment` with the line, whose `CodeFile.commentable` says how GitHub counts it.
 *
 * `lines` of the first file are selected and scrolled to, a few lines below the top, and then `onLinesShown` is told.
 *
 * `find`'s card shows above the code while it is open. What it finds is lit, and the current match
 * is brought into view, its file opened when it is closed.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun CodeView(
    document: CodeDocument,
    modifier: Modifier = Modifier,
    collapsed: Set<String> = emptySet(),
    reveal: Pair<String, Int>? = null,
    lines: CodeLines? = null,
    onLinesShown: (CodeLines) -> Unit = {},
    marks: CodeMarks = CodeMarks(),
    onToggle: (String) -> Unit = {},
    onOpenFile: (String) -> Unit = {},
    onViewed: (String) -> Unit = {},
    onComment: (CodePlace) -> Unit = {},
    onMedia: (CodeFile) -> Unit = {},
    onOpenMedia: (CodeFile) -> Unit = {},
    find: CodeFind? = null,
) {
    val palette = LocalPalette.current
    val density = LocalDensity.current
    val codeStyle = remember(density) {
        TextStyle(fontFamily = FontFamily.Monospace, fontSize = with(density) { CodeSheet.FONT.points.dp.toSp() }, color = palette.foreground)
    }
    val numberStyle = remember(density) {
        TextStyle(fontSize = with(density) { CodeSheet.NUMBER_FONT.points.dp.toSp() }, fontFeatureSettings = "tnum")
    }
    val measurer = rememberTextMeasurer()
    val advance = remember(codeStyle) { measurer.measure("0000000000", codeStyle).size.width / 10f }
    val layout = remember(document, collapsed) { CodeLayout(document, collapsed) }
    val numberWidth = remember(document) { numberWidth(document) }
    val gutter = numberWidth * (if (document.headed) 2 else 1) + 4.dp
    val listState = remember(document.id) { LazyListState() }
    var x by remember(document.id) { mutableFloatStateOf(0f) }
    var selection by remember(document) { mutableStateOf<CodeSelection?>(null) }
    var wanted by remember { mutableStateOf<String?>(null) }
    var revealed by remember { mutableIntStateOf(0) }
    val menu = rememberMenuState()
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val codeFocus = remember { FocusRequester() }
    val takeKeys = { runCatching { codeFocus.requestFocus() } }

    LaunchedEffect(reveal) {
        val reveal = reveal ?: return@LaunchedEffect
        if (reveal.second == revealed) return@LaunchedEffect
        revealed = reveal.second
        wanted = reveal.first
    }
    // Brings the file's heading to the top, now or once the document that has it is shown.
    LaunchedEffect(wanted, layout) {
        val path = wanted ?: return@LaunchedEffect
        val file = document.files.indexOfFirst { it.path == path }
        if (file < 0) return@LaunchedEffect
        wanted = null
        x = 0f
        listState.scrollToItem(layout.headings[file])
    }

    LaunchedEffect(lines, layout) {
        val lines = lines ?: return@LaunchedEffect
        val count = document.files.firstOrNull()?.lines?.size ?: 0
        if (count == 0) return@LaunchedEffect
        val first = (lines.first - 1).coerceIn(0, count - 1)
        val item = layout.item(0, first) ?: return@LaunchedEffect
        selection = CodeSelection(0, first, (lines.last - 1).coerceIn(first, count - 1))
        x = 0f
        listState.scrollToItem(max(0, item - CodeSheet.LINES_ABOVE_SHOWN))
        onLinesShown(lines)
    }

    if (find != null) FindKeys(find)
    Column(modifier.fillMaxSize()) {
        if (find != null && find.shown) {
            FindCard(
                if (document.headed) "Search in changes" else "Search in file", find.query, { find.query = it },
                label = find.label, count = find.count, focusRequests = find.focusRequests,
                step = { find.step(back = it) }, close = { find.close() },
                modifier = Modifier.padding(FindBar.gap), onFocus = { find.fieldFocused = it },
            )
        }
        val placed = remember { arrayOfNulls<LayoutCoordinates>(1) }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().clipToBounds().onGloballyPositioned { placed[0] = it }) {
            val columns = min(document.files.maxOfOrNull { it.columns } ?: 0, CodeSheet.MOST_COLUMNS)
            val contentWidth = with(density) { (gutter + CodeSheet.textInset + 24.dp).toPx() } + columns * advance
            val most by rememberUpdatedState(max(0f, contentWidth - constraints.maxWidth))
            val sideways = rememberScrollableState { delta ->
                val before = x
                x = (x - delta).coerceIn(0f, most)
                before - x
            }
            val shownX = { x.coerceIn(0f, most) }
            val gutterPx = with(density) { gutter.toPx() }

            if (find != null) {
                FindingInCode(
                    find, document, layout, collapsed, listState, measurer, codeStyle, onToggle, constraints.maxWidth.toFloat(), gutterPx,
                    placed = { placed[0] }, x = { x },
                ) {
                    x = it.coerceIn(0f, most)
                }
                var closes by remember(find) { mutableIntStateOf(find.closes) }
                LaunchedEffect(find, find.closes) {
                    if (find.closes == closes) return@LaunchedEffect
                    closes = find.closes
                    takeKeys()
                }
            }

            fun placeAt(point: Offset): CodePlace? {
                val items = listState.layoutInfo.visibleItemsInfo.filter { point.y >= it.offset && point.y < it.offset + it.size }
                if (items.any { layout.isHeading(it.index) }) return null
                return items.firstNotNullOfOrNull { layout.line(it.index) }
            }

            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(
                    top = if (document.headed) 0.dp else CodeSheet.topRoom,
                    bottom = (if (document.headed) CodeSheet.fileGap else 0.dp) + panelEndRoom,
                ),
                modifier = Modifier
                    .fillMaxSize()
                    .focusRequester(codeFocus)
                    .onFocusChanged { find?.codeFocused = it.isFocused }
                    .focusable()
                    .scrollable(sideways, Orientation.Horizontal)
                    .pointerInput(layout) {
                        var anchor: CodePlace? = null
                        var last = Offset.Zero
                        detectDragGesturesAfterLongPress(
                            onDragStart = { point ->
                                val place = placeAt(point) ?: return@detectDragGesturesAfterLongPress
                                takeKeys()
                                anchor = place
                                last = point
                                selection = CodeSelection(place.file, place.line, place.line)
                                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                            },
                            onDrag = { change, _ ->
                                val start = anchor ?: return@detectDragGesturesAfterLongPress
                                last = change.position
                                val place = placeAt(change.position) ?: return@detectDragGesturesAfterLongPress
                                if (place.file != start.file) return@detectDragGesturesAfterLongPress
                                val next = CodeSelection(start.file, min(start.line, place.line), max(start.line, place.line))
                                if (next != selection) haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                selection = next
                            },
                            onDragEnd = {
                                if (anchor != null) menu.open(last.round())
                                anchor = null
                            },
                            onDragCancel = { anchor = null },
                        )
                    },
            ) {
                val found = find?.let { matchesByLine(it.matches) }
                val currentMatch = find?.currentMatch
                document.files.forEachIndexed { index, file ->
                    val closed = document.headed && file.path in collapsed
                    if (document.headed) {
                        if (index > 0) item(key = "gap:${file.path}", contentType = "gap") { FileGap() }
                        stickyHeader(key = "heading:${file.path}", contentType = "heading") {
                            CodeHeading(
                                file, closed, marks,
                                onToggle = {
                                    // A file that is closed from under its pinned heading leaves the view at its heading.
                                    val heading = layout.headings[index]
                                    if (!closed && listState.firstVisibleItemIndex > heading) scope.launch { listState.scrollToItem(heading) }
                                    onToggle(file.path)
                                },
                                onOpen = { onOpenFile(file.path) },
                                onViewed = { onViewed(file.path) },
                            )
                        }
                    }
                    if (closed) return@forEachIndexed
                    val media = file.media
                    if (media != null) {
                        item(key = "media:${file.path}", contentType = "media") {
                            CodeMediaBlock(file, media, onMedia = { onMedia(file) }, onOpen = { onOpenMedia(file) })
                        }
                        return@forEachIndexed
                    }
                    items(file.lines.size, key = { "line:${file.path}:$it" }, contentType = { "line" }) { line ->
                        CodeLine(
                            file = file,
                            line = line,
                            headed = document.headed,
                            numberWidth = numberWidth,
                            gutter = gutter,
                            codeStyle = codeStyle,
                            numberStyle = numberStyle,
                            advance = advance,
                            marked = marks.marked[file.path]?.contains(line) == true,
                            selected = selection?.contains(index, line) == true,
                            found = found?.get(lineKey(index, line))?.map { FoundSpan(it.start, it.end, it === currentMatch) } ?: emptyList(),
                            x = shownX,
                            onTap = { point ->
                                Platform.endEditing()
                                takeKeys()
                                if (marks.commentable && point.x < gutterPx && file.commentable(line) != null) {
                                    onComment(CodePlace(index, line))
                                    return@CodeLine
                                }
                                selection = null
                            },
                        )
                    }
                }
            }
            MenuPopup(menu) {
                item("Copy", Symbol.Copy) { selection?.let { selectedText(document, it) }?.let(Platform::copy) }
            }
        }
    }
}

/** Lets a keyboard's find shortcut find in the code while it or the card's field has the keys, and back close the card then. */
@Composable
private fun FindKeys(find: CodeFind) {
    val store = LocalStore.current
    LaunchedEffect(find, find.hasKeys) {
        if (find.hasKeys) {
            store.codeFindWithKeys = find
        } else if (store.codeFindWithKeys === find) {
            store.codeFindWithKeys = null
        }
    }
    DisposableEffect(find) {
        DemoHooks.codeFind = find
        onDispose {
            find.codeFocused = false
            find.fieldFocused = false
            if (store.codeFindWithKeys === find) store.codeFindWithKeys = null
            if (DemoHooks.codeFind === find) DemoHooks.codeFind = null
        }
    }
    BackHandler(enabled = find.shown && find.hasKeys) { find.close() }
}

private fun lineKey(file: Int, line: Int): Long = file.toLong() shl 32 or line.toLong()

private fun matchesByLine(matches: List<CodeMatch>): Map<Long, List<CodeMatch>> = matches.groupBy { lineKey(it.file, it.line) }

private val CodeFind.currentMatch: CodeMatch? get() = current?.let { matches.getOrNull(it) }

/**
 * Searches the document off the main thread whenever the query or the document changes, the
 * current match the first at or under the top of what shows; brings the current match into view
 * each time it moves, a little under the top and right of the numbers, and opens its file first
 * when it is closed.
 */
@Composable
private fun FindingInCode(
    find: CodeFind,
    document: CodeDocument,
    layout: CodeLayout,
    collapsed: Set<String>,
    listState: LazyListState,
    measurer: TextMeasurer,
    codeStyle: TextStyle,
    onToggle: (String) -> Unit,
    width: Float,
    gutter: Float,
    placed: () -> LayoutCoordinates?,
    x: () -> Float,
    scrollX: (Float) -> Unit,
) {
    val density = LocalDensity.current
    val keyboard = WindowInsets.keyboard

    /** How much of the bottom of the code the on-screen keyboard covers. */
    fun covered(): Float {
        val code = placed()?.takeIf { it.isAttached } ?: return 0f
        val keyboardTop = code.findRootCoordinates().size.height - keyboard.getBottom(density)
        return max(0f, code.boundsInRoot().bottom - keyboardTop)
    }

    val palette = LocalPalette.current
    val heading = if (document.headed) with(density) { CodeSheet.headingHeight.toPx() } else 0f
    val lineHeight = with(density) { CodeSheet.lineHeight.toPx() }
    val inset = with(density) { CodeSheet.textInset.toPx() }
    val margin = with(density) { 8.dp.toPx() }
    var waitsForFile by remember(find) { mutableStateOf(false) }
    val current by rememberUpdatedState(layout)

    fun firstUnderTop(matches: List<CodeMatch>): Int? {
        if (matches.isEmpty()) return null
        val info = listState.layoutInfo
        val top = info.viewportStartOffset + heading
        val last = info.visibleItemsInfo.lastOrNull()?.index ?: -1
        val under = matches.indexOfFirst { match ->
            val item = current.item(match.file, match.line) ?: return@indexOfFirst false
            if (item > last) return@indexOfFirst true
            val shown = info.visibleItemsInfo.firstOrNull { it.index == item } ?: return@indexOfFirst false
            shown.offset >= top
        }
        return if (under < 0) 0 else under
    }

    suspend fun reveal() {
        val match = find.currentMatch ?: return
        val item = current.item(match.file, match.line)
        if (item == null) {
            val path = document.files.getOrNull(match.file)?.path ?: return
            if (!document.headed || path !in collapsed) return
            waitsForFile = true
            onToggle(path)
            return
        }
        waitsForFile = false
        val info = listState.layoutInfo
        val shown = info.visibleItemsInfo.firstOrNull { it.index == item }
        val top = info.viewportStartOffset + heading
        val bottom = info.viewportEndOffset - covered()
        if (shown == null || shown.offset < top || shown.offset + shown.size > bottom - lineHeight) {
            listState.scrollToItem(item)
            listState.scrollBy(-(heading + (bottom - info.viewportStartOffset - heading) / 4f))
        }
        val text = document.files[match.file].lines[match.line]
        val drawn = lineText(text, null, palette).text
        fun at(offset: Int): Float {
            val prefix = drawn.substring(0, drawnOffset(text, offset).coerceAtMost(drawn.length))
            return inset + if (prefix.isEmpty()) 0f else measurer.measure(prefix, codeStyle, softWrap = false, maxLines = 1).size.width.toFloat()
        }
        val start = at(match.start)
        val end = at(match.end)
        val shownWidth = width - gutter
        if (start < x() + margin || end > x() + shownWidth - margin) scrollX(max(0f, start - width / 3))
    }

    LaunchedEffect(find, find.shown, find.query, document) {
        if (!find.shown || find.query.isBlank()) return@LaunchedEffect find.found(find.query, emptyList(), null)
        val query = find.query
        val matches = withContext(Dispatchers.Default) { findInCode(query, document) }
        find.found(query, matches, firstUnderTop(matches))
    }
    LaunchedEffect(find, find.moves) { reveal() }
    LaunchedEffect(layout) {
        if (!waitsForFile) return@LaunchedEffect
        withFrameNanos {}
        reveal()
    }
}

/** Where the unit at `offset` of the line is in the text drawn of it, whose tabs are spaces and which is cut where no screen shows. */
internal fun drawnOffset(line: String, offset: Int): Int {
    val cut = min(offset, min(line.length, CodeSheet.MOST_COLUMNS))
    if (line.indexOf('\t').let { it !in 0 until cut }) return cut
    var length = 0
    for (index in 0 until cut) length += if (line[index] == '\t') 4 - length % 4 else 1
    return length
}

/** How wide the column of each line's numbers is, for the largest number of the document. */
private fun numberWidth(document: CodeDocument): Dp {
    var last = 1
    for (file in document.files) {
        last = max(last, file.old.maxOrNull() ?: 0)
        last = max(last, file.new.maxOrNull() ?: 0)
    }
    val digits = max(2, last.toString().length)
    return (digits * 6.8f + 12).dp
}

private fun selectedText(document: CodeDocument, selection: CodeSelection): String? {
    val file = document.files.getOrNull(selection.file) ?: return null
    val lines = (selection.from..selection.to)
        .filter { it in file.lines.indices && (file.kind(it) != CodeFile.Kind.Note || selection.from == selection.to) }
        .map { file.lines[it] }
    return lines.joinToString("\n").ifEmpty { null }
}

/** The room between two files, and the line above the heading of the second. */
@Composable
private fun FileGap() {
    Column(Modifier.fillMaxWidth()) {
        Spacer(Modifier.height(CodeSheet.fileGap))
        Box(Modifier.fillMaxWidth().height(1.dp).background(LocalPalette.current.border))
    }
}

/** The name of the file with what happened to it and how many lines changed, and the buttons that close its lines and open the file. */
@Composable
private fun CodeHeading(file: CodeFile, closed: Boolean, marks: CodeMarks, onToggle: () -> Unit, onOpen: () -> Unit, onViewed: () -> Unit) {
    val palette = LocalPalette.current
    CompositionLocalProvider(LocalSurface provides Surface.Secondary) {
        Column(Modifier.fillMaxWidth().background(palette.backgroundSecondary)) {
            HighlightButton(onClick = onToggle, modifier = Modifier.fillMaxWidth().height(CodeSheet.headingHeight - 1.dp), radius = 0.dp) {
                Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                    Icon(if (closed) Symbol.ChevronRight else Symbol.ChevronDown, IconSize.Xs, Modifier.padding(start = 9.dp), color = palette.mutedStrongerForeground)
                    Icon(FileSymbol.symbol(file.path), iconSize(text = TextSize.Xs), Modifier.padding(start = 6.dp), color = palette.mutedForeground)
                    Text(
                        headingTitle(file, palette), Modifier.padding(start = 4.dp).weight(1f), size = TextSize.Xs, maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                    )
                    Spacer(Modifier.width(10.dp))
                    if (marks.viewable) ViewedBox(file.path in marks.viewed, onViewed)
                    if (file.added + file.removed > 0) {
                        Text(LineCountText.text(file.added, file.removed), Modifier.padding(end = 4.dp), style = LineCountText.style, maxLines = 1)
                    }
                    ActionButton(
                        icon = Symbol.SquareArrowOutUpRight, help = "Open the file", size = ControlSize.Small,
                        modifier = Modifier.padding(end = 6.dp), onClick = onOpen,
                    )
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(palette.border))
        }
    }
}

private fun headingTitle(file: CodeFile, palette: Palette): AnnotatedString = buildAnnotatedString {
    val folder = ServerPath.folder(file.path)
    if (folder.isNotEmpty()) withStyle(SpanStyle(color = palette.mutedForeground)) { append(folder) }
    withStyle(SpanStyle(color = palette.foreground, fontWeight = FontWeight.Medium)) { append(ServerPath.name(file.path)) }
    val small = Theme.ui(TextSize.Xs).fontSize
    when (file.change) {
        "added", "deleted" -> withStyle(SpanStyle(fontSize = small, fontWeight = FontWeight.Medium)) {
            append("   ")
            append(Typesetter.changeWord(file.change, palette))
        }
        "renamed" -> file.from?.let { from -> withStyle(SpanStyle(color = palette.mutedStrongerForeground, fontSize = small)) { append("   Was $from") } }
    }
}

/** The box that marks a file of a pull request viewed. */
@Composable
private fun ViewedBox(viewed: Boolean, onViewed: () -> Unit) {
    val palette = LocalPalette.current
    val shape = RoundedCornerShape(Radius.xs)
    Row(
        Modifier
            .fillMaxHeight()
            .toggleable(viewed, role = Role.Checkbox) { onViewed() }
            .padding(start = 6.dp, end = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val box = Modifier.size(14.dp)
        if (viewed) {
            Box(box.background(palette.primary, shape), contentAlignment = Alignment.Center) {
                Icon(Symbol.Check, IconSize.Xs, color = palette.primaryForeground)
            }
        } else {
            Box(box.border(1.dp, palette.border, shape))
        }
        Text("Viewed", Modifier.padding(start = 6.dp), size = TextSize.Xs, color = if (viewed) palette.foreground else palette.mutedForeground, maxLines = 1)
    }
}

/** The picture of an image or a video, as large as it is or smaller to fit, or the room it waits in. A video's picture is its first frame, under the sign that it plays. */
@Composable
private fun CodeMediaBlock(file: CodeFile, media: CodeMedia, onMedia: () -> Unit, onOpen: () -> Unit) {
    val palette = LocalPalette.current
    LaunchedEffect(media) { if (media.picture == null && !media.asked) onMedia() }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(CodeSheet.mediaInset)) {
        val picture: ImageBitmap? = media.picture
        if (picture == null) {
            Box(
                Modifier.fillMaxWidth().height(CodeSheet.mediaWaitingHeight).background(palette.backgroundSecondary, RoundedCornerShape(Radius.md)),
                contentAlignment = Alignment.Center,
            ) {
                if (media.failed) {
                    Text(
                        if (media.video) "This video couldn't be shown." else "This image couldn't be shown.",
                        size = TextSize.Xs, color = palette.mutedForeground,
                    )
                }
            }
            return@BoxWithConstraints
        }
        val density = LocalDensity.current
        val width = with(density) { picture.width.toDp() }
        val height = with(density) { picture.height.toDp() }
        val scale = max(0f, min(1f, min(maxWidth / width, CodeSheet.mediaMaxHeight / height)))
        Box(
            Modifier
                .size(width * scale, height * scale)
                .clip(RoundedCornerShape(Radius.sm))
                .clickable(onClick = onOpen),
            contentAlignment = Alignment.Center,
        ) {
            Image(picture, contentDescription = ServerPath.name(file.path), contentScale = ContentScale.FillBounds, modifier = Modifier.fillMaxSize())
            if (media.video) Icon(Symbol.CirclePlay, IconSize.Hero, color = OverPicture.foreground)
        }
    }
}

/** One line: its colour for what happened to it, its numbers, and its text, which moves sideways with the others. */
@Composable
private fun CodeLine(
    file: CodeFile,
    line: Int,
    headed: Boolean,
    numberWidth: Dp,
    gutter: Dp,
    codeStyle: TextStyle,
    numberStyle: TextStyle,
    advance: Float,
    marked: Boolean,
    selected: Boolean,
    found: List<FoundSpan>,
    x: () -> Float,
    onTap: (Offset) -> Unit,
) {
    val palette = LocalPalette.current
    val kind = file.kind(line)
    val fill = when (kind) {
        CodeFile.Kind.Added -> palette.success.wash()
        CodeFile.Kind.Removed -> palette.destructive.wash()
        CodeFile.Kind.Note -> palette.backgroundSecondary
        CodeFile.Kind.Unchanged -> Color.Transparent
    }
    val currentTap by rememberUpdatedState(onTap)
    Box(
        Modifier
            .fillMaxWidth()
            .height(CodeSheet.lineHeight)
            .background(fill)
            .pointerInput(Unit) { detectTapGestures { currentTap(it) } },
    ) {
        val spans = file.spans.getOrNull(line)
        val note = kind == CodeFile.Kind.Note
        val text = remember(file, line, spans, palette) { lineText(file.lines[line], spans, palette) }
        // A note stays where it is while the lines move sideways.
        if (note) {
            BasicText(
                text, Modifier.align(Alignment.CenterStart).padding(start = gutter + CodeSheet.textInset),
                style = codeStyle.copy(color = palette.mutedForeground), softWrap = false, maxLines = 1, overflow = TextOverflow.Clip,
            )
            return@Box
        }
        val density = LocalDensity.current
        val inset = with(density) { CodeSheet.textInset.toPx() }
        val lit = remember(found, file, line) {
            found.map { FoundSpan(drawnOffset(file.lines[line], it.start), drawnOffset(file.lines[line], it.end), it.current) }.filter { it.end > it.start }
        }
        var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
        Box(Modifier.padding(start = gutter).fillMaxSize().clipToBounds()) {
            if (selected) {
                // A line that is selected is lit a little past its end, as its line break.
                val width = with(density) { ((text.length + 1) * advance).toDp() }
                Box(
                    Modifier
                        .offset { IntOffset((inset - x()).roundToInt(), 0) }
                        .width(width)
                        .fillMaxHeight()
                        .background(palette.primary.at(Opacity.ColorTintStronger)),
                )
            }
            val style = codeStyle.copy(color = palette.foreground)
            BasicText(
                if (lit.isEmpty()) text else text.withCurrent(lit, palette),
                Modifier
                    .align(Alignment.CenterStart)
                    .wrapContentWidth(Alignment.Start, unbounded = true)
                    .offset { IntOffset((inset - x()).roundToInt(), 0) }
                    .drawBehind { if (lit.isNotEmpty()) laid?.let { drawFound(it, lit, style, palette) } },
                style = style,
                softWrap = false,
                maxLines = 1,
                onTextLayout = { laid = it },
            )
        }
        if (headed) LineNumber(file.old[line], numberWidth, numberStyle)
        LineNumber(file.new[line], gutter - 4.dp - (if (headed) numberWidth else 0.dp), numberStyle, Modifier.padding(start = if (headed) numberWidth else 0.dp))
        if (marked) {
            Box(
                Modifier
                    .padding(start = 3.dp, top = 5.dp)
                    .size(3.dp, CodeSheet.lineHeight - 10.dp)
                    .background(palette.primary, CircleShape),
            )
        }
    }
}

@Composable
private fun LineNumber(number: Int, width: Dp, style: TextStyle, modifier: Modifier = Modifier) {
    Box(modifier.width(width).fillMaxHeight(), contentAlignment = Alignment.CenterEnd) {
        if (number > 0) BasicText("$number", Modifier.padding(end = 6.dp), style = style.copy(color = LocalPalette.current.mutedStrongerForeground), maxLines = 1)
    }
}

/** The line's text in its colours, with each tab as far as the next stop of four columns. */
internal fun lineText(line: String, spans: IntArray?, palette: Palette): AnnotatedString {
    val cut = min(line.length, CodeSheet.MOST_COLUMNS)
    val tabbed = line.indexOf('\t').let { it in 0 until cut }
    // Where each unit of the line is in the text drawn.
    val at = if (tabbed) IntArray(cut + 1) else null
    val drawn = if (at == null) {
        line.substring(0, cut)
    } else {
        buildString {
            for (index in 0 until cut) {
                at[index] = length
                val unit = line[index]
                if (unit == '\t') repeat(4 - length % 4) { append(' ') } else append(unit)
            }
            at[cut] = length
        }
    }
    if (spans == null || spans.isEmpty()) return AnnotatedString(drawn)
    val syntax = Theme.syntax(palette)
    return buildAnnotatedString {
        append(drawn)
        var index = 0
        while (index + 2 < spans.size) {
            val start = spans[index]
            val end = start + spans[index + 1]
            val colour = spans[index + 2]
            index += 3
            if (end > line.length || colour <= 0 || colour >= syntax.size) continue
            val from = min(start, cut).let { at?.get(it) ?: it }
            val to = min(end, cut).let { at?.get(it) ?: it }
            if (to > from) addStyle(SpanStyle(color = syntax[colour]), from, to)
        }
    }
}
