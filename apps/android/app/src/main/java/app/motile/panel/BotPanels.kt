package app.motile.panel

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.GroupFace
import app.motile.core.GroupInfo
import app.motile.core.JSON
import app.motile.core.Loaded
import app.motile.core.MemoryFile
import app.motile.core.MemoryVersion
import app.motile.core.PageInfo
import app.motile.core.RoutineInfo
import app.motile.core.Selection
import app.motile.core.bot
import app.motile.core.deleteRoutine
import app.motile.core.memoryFiles
import app.motile.core.memoryHistory
import app.motile.core.objects
import app.motile.core.openGroupSettings
import app.motile.core.openPage
import app.motile.core.readMemory
import app.motile.core.readMemoryVersion
import app.motile.core.restoreMemoryVersion
import app.motile.core.runRoutine
import app.motile.core.setRoutine
import app.motile.core.writeMemory
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.sidebar.Lift
import app.motile.sidebar.Reorder
import app.motile.sidebar.ReorderScrolling
import app.motile.sidebar.placed
import app.motile.sidebar.rememberReorder
import app.motile.sidebar.reorders
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.symbolSide
import app.motile.thread.LineCounts
import app.motile.ui.ActionButton
import app.motile.ui.BotFace
import app.motile.ui.ButtonVariant
import app.motile.ui.ContextMenuArea
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.Switch
import app.motile.ui.Text
import app.motile.ui.TextArea
import app.motile.ui.beside
import app.motile.ui.fadesHiddenSides

/**
 * A chat's tabs, always the same few: sharing the strip, each at least as wide as it needs, with their titles beside their icons
 * where they fit, else under them, and where even those don't fit, in a strip that scrolls, faded at an end with more behind it. They can't be closed, so they don't look
 * like the tabs that can: the open one is in the foreground and underlined on the line under the strip, not lit, and only a press or
 * the pointer lights one. A hold lifts a bot's tab to move it, and every bot takes the order.
 */
@Composable
fun ChatTabStrip(tabs: PanelTabs, modifier: Modifier = Modifier) {
    val strip = rememberLazyListState()
    val reorder = rememberReorder(strip)
    ReorderScrolling(reorder, strip)
    SubcomposeLayout(modifier.fillMaxHeight()) { constraints ->
        val room = constraints.maxWidth - ChatTab.inset.roundToPx() * 2
        fun ideals(stacked: Boolean) = subcompose(stacked) {
            for (tab in tabs.tabs) ChatTab(tab, tab == tabs.active, stacked, Modifier)
        }.map { it.maxIntrinsicWidth(constraints.maxHeight) }
        val beside = ideals(stacked = false)
        val stacked = ideals(stacked = true)
        val fit = when {
            beside.sum() <= room -> ChatTabFit(stacked = false, widths = sharing(tabs.tabs, beside, room))
            stacked.sum() <= room -> ChatTabFit(stacked = true, widths = sharing(tabs.tabs, stacked, room))
            else -> ChatTabFit(stacked = true, widths = null)
        }
        val placeable = subcompose(STRIP) { ChatTabRow(tabs, fit, strip, reorder) }.first().measure(constraints.copy(minWidth = 0))
        layout(constraints.constrainWidth(placeable.width), placeable.height) { placeable.place(0, 0) }
    }
}

private const val STRIP = "strip"

/** How the tabs lie: with their titles under their icons or beside them, and how wide each is where they share the strip, or scrolling. */
private data class ChatTabFit(val stacked: Boolean, val widths: Map<PanelTab, Int>?)

/**
 * The tabs' widths sharing `width`: as wide as each other where the widest fits its share, and otherwise each as wide as it needs with
 * an equal part of what is left.
 */
private fun sharing(tabs: List<PanelTab>, ideals: List<Int>, width: Int): Map<PanelTab, Int> {
    val count = tabs.size
    if (count == 0) return emptyMap()
    val equal = (ideals.maxOrNull() ?: 0) * count <= width
    val left = maxOf(0, width - ideals.sum())
    // Parts of a whole, in pixels, that add up to it.
    fun part(whole: Int, index: Int) = whole * (index + 1) / count - whole * index / count
    return tabs.mapIndexed { index, tab -> tab to if (equal) part(width, index) else ideals[index] + part(left, index) }.toMap()
}

/** The tabs in a row, which scrolls so that the open one is in the middle where they don't share the strip. */
@Composable
private fun ChatTabRow(tabs: PanelTabs, fit: ChatTabFit, strip: LazyListState, reorder: Reorder) {
    val store = LocalStore.current
    val moves = store.selectedGroup == null && tabs.tabs.size > 1
    val scrolls = fit.widths == null
    LaunchedEffect(tabs.active, fit) {
        if (!scrolls) return@LaunchedEffect
        val index = tabs.tabs.indexOf(tabs.active)
        if (index < 0) return@LaunchedEffect
        withFrameNanos {}
        val key = tabs.active?.id
        if (strip.layoutInfo.visibleItemsInfo.none { it.key == key }) strip.scrollToItem(index)
        val info = strip.layoutInfo
        val item = info.visibleItemsInfo.firstOrNull { it.key == key } ?: return@LaunchedEffect
        strip.animateScrollBy(item.offset + item.size / 2f - (info.viewportStartOffset + info.viewportEndOffset) / 2f)
    }
    val shown = reorder.arranged(tabs.tabs) { it.id }
    LazyRow(
        Modifier.fillMaxSize().then(
            if (scrolls) Modifier.fadesHiddenSides(strip, ChatTab.fade, overhang = PanelLine.thickness, ramp = ChatTab.fadeRamp) else Modifier,
        ),
        state = strip,
        contentPadding = PaddingValues(horizontal = ChatTab.inset),
        verticalAlignment = Alignment.CenterVertically,
        userScrollEnabled = scrolls,
    ) {
        items(shown, key = { it.id }) { tab ->
            val width = fit.widths?.get(tab)
            ChatTab(
                tab, tab == tabs.active, fit.stacked,
                Modifier.placed(this, reorder, tab.id, fades = false).then(if (width != null) Modifier.exactWidth(width) else Modifier),
                lift = reorder.lift(tab.id),
                moves = moves,
                moving = Modifier.reorders(
                    moves, tab.id, reorder,
                    keys = { shown.map { it.id } },
                    movable = { tabs.tabs.map { it.id }.toSet() },
                    openMenu = {}, closeMenu = {},
                    put = { index -> store.rightPanel.moveBotTab(tab, index) },
                ),
            )
        }
    }
}

/** Exactly `width` pixels wide, as the tabs sharing the strip are measured to add up to it. */
private fun Modifier.exactWidth(width: Int): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minWidth = width, maxWidth = width))
    layout(width, placeable.height) { placeable.place(0, 0) }
}

@Composable
private fun ChatTab(
    tab: PanelTab,
    active: Boolean,
    stacked: Boolean,
    modifier: Modifier,
    lift: Lift? = null,
    moves: Boolean = false,
    moving: Modifier = Modifier,
) {
    val panel = LocalStore.current.rightPanel
    val underline = LocalPalette.current.foreground
    Box(
        modifier.fillMaxHeight().drawWithContent {
            drawContent()
            if (!active) return@drawWithContent
            // On the line under the strip, as underlined tabs have it.
            val thickness = ChatTab.underline.toPx()
            val margin = PanelTabChip.margin.toPx()
            drawRoundRect(
                underline, topLeft = Offset(margin, size.height + PanelLine.thickness.toPx() - thickness),
                size = Size(size.width - margin * 2, thickness), cornerRadius = CornerRadius(thickness / 2),
            )
        },
        contentAlignment = Alignment.Center,
    ) {
        HighlightButton(
            onClick = { panel.activate(tab) }, modifier = Modifier.fillMaxWidth().semantics { contentDescription = tab.title },
            faded = !active, small = true, inset = PaddingValues(horizontal = PanelTabChip.margin),
            contentAlignment = Alignment.Center, lift = lift,
            // A hold lifts a tab that moves, rather than tapping it as it lets go.
            onLongClick = if (moves) ({}) else null,
        ) {
            // Inside the press, which takes every move after a hold for itself.
            if (stacked) {
                Column(
                    Modifier.fillMaxWidth().then(moving).padding(horizontal = PanelTabChip.margin + ChatTab.stackedSide).height(ChatTab.stackedHeight),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
                ) {
                    Icon(tab.symbol, IconSize.Sm)
                    Text(tab.title, size = TextSize.Xxs, weight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().then(moving).padding(horizontal = 9.dp).heightIn(min = ControlSize.Regular.height),
                    horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(tab.symbol, IconSize.Sm)
                    Text(tab.title, size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
                }
            }
        }
    }
}

internal object ChatTab {
    /** How far the tabs keep from the strip's ends. */
    val inset get() = PanelTabStrip.edge - PanelTabChip.margin
    /** The line under the tab that is open. */
    val underline = 2.dp
    /** How far the scrolling tabs fade out at an end with more behind them. */
    val fade = scaled(56f).dp
    /** How much has to be hidden at an end before its fade is at its strongest, so a sliver past it shows too. */
    val fadeRamp = scaled(12f).dp
    /** The room a tab with its title under its icon keeps on each side of them. */
    val stackedSide = 6.dp
    /** A tab with its title under its icon is as tall as the strip, short of this above and below, its icon and title in its middle. */
    private val stackedInset = 4.dp
    val stackedHeight get() = PanelTabStrip.height - stackedInset * 2
}

/** A bot's routines: what each does by itself and when, switched on or off, and the way to a new one. */
@Composable
fun BotRoutinesSurface(bot: BotInfo) {
    val store = LocalStore.current
    Column(Modifier.fillMaxSize()) {
        PanelBar {
            Text(if (bot.routines.size == 1) "1 routine" else "${bot.routines.size} routines", size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground)
            Spacer(Modifier.weight(1f))
            ActionButton("New", Symbol.Plus, help = "New routine", variant = ButtonVariant.Ghost, disabled = bot.deleting || bot.outOfReach) {
                store.newRoutineBotID = bot.id
            }
        }
        if (bot.routines.isEmpty()) return PanelMessage("No routines yet. Ask ${bot.name} to do something on a schedule, or make one here.")
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(vertical = 6.dp)) {
            items(bot.routines, key = { it.id }) { RoutineRow(bot, it) }
        }
    }
}

/** A routine: its symbol, its name, when it runs, how it last went and when it runs next, and its switch. A hold offers to run or delete it. */
@Composable
private fun RoutineRow(bot: BotInfo, routine: RoutineInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val line = (Platform.scale * 20).dp
    ContextMenuArea(
        items = {
            item("Run Now", disabled = routine.running) { store.runRoutine(routine, bot) }
            if (!routine.builtIn) item("Delete", destructive = true) { store.deleteRoutine(routine, bot) }
        },
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.heightIn(min = line), verticalAlignment = Alignment.CenterVertically) {
                Icon(routine.symbol, IconSize.Md, color = if (routine.enabled) palette.foreground else palette.mutedStrongerForeground)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(Modifier.heightIn(min = line), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        routine.name, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1,
                        color = if (routine.enabled) palette.foreground else palette.mutedForeground,
                    )
                }
                Text(routine.triggerText, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 2)
                val status = when {
                    routine.paused -> palette.warning
                    routine.running -> palette.process
                    else -> palette.mutedStrongerForeground
                }
                Text(routine.statusLine, size = TextSize.Xs, color = status, maxLines = 2)
            }
            Row(Modifier.heightIn(min = line), verticalAlignment = Alignment.CenterVertically) {
                Switch(routine.enabled, { store.setRoutine(routine, bot, it) })
            }
        }
    }
}

/** A bot's pages, the latest changed first; a tap opens one. */
@Composable
fun BotPagesSurface(bot: BotInfo) {
    val store = LocalStore.current
    Column(Modifier.fillMaxSize()) {
        PanelBar {
            Text(if (bot.pages.size == 1) "1 page" else "${bot.pages.size} pages", size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground)
            Spacer(Modifier.weight(1f))
        }
        if (bot.pages.isEmpty()) return PanelMessage("No pages yet. Ask ${bot.name} to make one, like a dashboard it keeps current.")
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(6.dp)) {
            items(bot.pages, key = { it.id }) { page ->
                val open = store.openPage?.let { it.botID == bot.id && it.slug == page.slug } == true
                PageRow(page, open) { store.openPage(page.slug, bot) }
            }
        }
    }
}

@Composable
private fun PageRow(page: PageInfo, open: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val line = (Platform.scale * 20).dp
    HighlightButton(onClick, Modifier.fillMaxWidth().semantics { contentDescription = "${page.title}, ${page.updatedText}" }, selected = open, inset = panelRowMargin) {
        Row(Modifier.padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.heightIn(min = line), verticalAlignment = Alignment.CenterVertically) { Icon(Symbol.LayoutDashboard, IconSize.Md) }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(Modifier.heightIn(min = line), verticalAlignment = Alignment.CenterVertically) {
                    Text(page.title, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
                }
                if (page.description.isNotEmpty()) Text(page.description, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
                Text(page.updatedText, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
            }
        }
    }
}

/** What a memory file or a version of it is, as it was last read. */
internal sealed interface Memory {
    data object Loading : Memory
    data class Failed(val message: String) : Memory
    /** The text and its blocks as the core sets them, coloured once they are shown, in the appearance shown. */
    data class Ready(val text: String, val blocks: List<JSON>) : Memory
}

/**
 * The file shown in place of the list, with its text once read. Of a journal's month, how many of its latest `entries` were last
 * read, how many `earlier` ones weren't, and how many are `asking` while more are read.
 */
internal data class OpenedFile(
    val file: MemoryFile,
    val text: Memory = Memory.Loading,
    val entries: Int? = if (file.kind == MemoryFile.Kind.Journal) MemoryFile.JOURNAL_PAGE else null,
    val earlier: Int = 0,
    val asking: Int? = null,
) {
    val readingEarlier: Boolean get() = asking != null
}

/** A version of the memory, shown with its text once that is read. */
internal data class OpenedVersion(val version: MemoryVersion, val text: Memory)

/**
 * A bot's memory tab as it was left: its files, the open file and its draft, the history and the open version. The store keeps one
 * per bot while the app runs, so that the tab shows what it had at once and reads it again behind it.
 */
class BotMemory(private val store: AppStore, var bot: BotInfo) {
    internal var files by mutableStateOf<Loaded<List<MemoryFile>>>(Loaded.Loading)
    /** The file shown in place of the list, with its text once read. */
    internal var file by mutableStateOf<OpenedFile?>(null)
    internal var draft by mutableStateOf<String?>(null)
    /** The text the draft was begun from, which a save is refused without. */
    private var base: String? = null
    internal var saving by mutableStateOf(false)
    /** The versions, while they are shown: of the open file, or of every file. */
    internal var history by mutableStateOf<Loaded<List<MemoryVersion>>?>(null)
    internal var opened by mutableStateOf<OpenedVersion?>(null)
    internal var restoring by mutableStateOf(false)
    /** The bot's `memoryChangedAt` the memory was last read at. */
    private var seenChange = bot.memoryChangedAt
    /** How many times each thing was asked for, so that only the answer to the latest ask is shown. */
    private var fileAsks = 0
    private var listAsks = 0
    private var historyAsks = 0
    private var edits = 0

    /** Shows the file's text once its links are set, unless the file was asked for again meanwhile. */
    private fun show(text: String, of: MemoryFile, entries: Int?, earlier: Int, ask: Int) {
        store.core.send("markdown", mapOf("text" to text, "memory" to true), read = { it.objects("blocks") }) { result ->
            if (fileAsks != ask) return@send
            val shown = file ?: return@send
            if (shown.file.path != of.path) return@send
            file = shown.copy(text = Memory.Ready(text, result.getOrNull() ?: emptyList()), entries = entries, earlier = earlier, asking = null)
        }
    }

    /** Reads the file, of a journal's month its latest `entries`, showing what it showed until it is read. */
    private fun read(of: MemoryFile, entries: Int?) {
        val ask = ++fileAsks
        store.readMemory(bot, of.path, entries) { result ->
            if (fileAsks != ask) return@readMemory
            val shown = file ?: return@readMemory
            if (shown.file.path != of.path) return@readMemory
            result.onSuccess { show(it.text, of, entries, it.earlier, ask) }.onFailure {
                file = if (shown.text is Memory.Ready) shown.copy(asking = null) else shown.copy(text = Memory.Failed(it.message ?: "Couldn't read that file."))
            }
        }
    }

    fun openFile(of: MemoryFile) {
        val opening = OpenedFile(of)
        file = opening
        read(of, opening.entries)
    }

    fun readEarlier() {
        val shown = file ?: return
        val entries = shown.entries ?: return
        if (shown.readingEarlier) return
        val asking = entries + MemoryFile.JOURNAL_PAGE
        file = shown.copy(asking = asking)
        read(shown.file, asking)
    }

    fun close() {
        fileAsks += 1
        edits += 1
        file = null
        draft = null
        base = null
        loadFiles()
    }

    fun loadFiles() {
        val ask = ++listAsks
        store.memoryFiles(bot) { result ->
            if (listAsks != ask) return@memoryFiles
            result.onSuccess { files = Loaded.Ready(it) }.onFailure { if (files !is Loaded.Ready) files = Loaded.Failed(it.message ?: "Couldn't read the memory.") }
        }
    }

    private fun loadHistory() {
        val ask = ++historyAsks
        store.memoryHistory(bot) { result ->
            if (historyAsks != ask) return@memoryHistory
            val shown = history ?: return@memoryHistory
            result.onSuccess { history = Loaded.Ready(it) }.onFailure { if (shown !is Loaded.Ready) history = Loaded.Failed(it.message ?: "Couldn't read the memory's history.") }
        }
    }

    fun openHistory() {
        history = Loaded.Loading
        loadHistory()
    }

    /** Reads again what is shown: nothing while a version is, and never a draft. */
    private fun refresh() {
        if (opened != null) return
        loadFiles()
        if (history != null) loadHistory()
        val shown = file ?: return
        if (draft == null) read(shown.file, shown.asking ?: shown.entries)
    }

    /** Reads again what is shown as the tab shows, as of the bot's latest change. */
    fun catchUp() {
        seenChange = bot.memoryChangedAt
        refresh()
    }

    /** Reads again what is shown once the memory changed since it was last read. */
    fun follow(changedAt: Double) {
        if (changedAt == seenChange) return
        seenChange = changedAt
        refresh()
    }

    fun edit() {
        val text = (file?.text as? Memory.Ready)?.text ?: return
        edits += 1
        base = text
        draft = text
    }

    fun cancelEdit() {
        edits += 1
        draft = null
        base = null
        refresh()
    }

    /** After a refused save, what the file has now becomes the draft's base, so that saving again replaces it. */
    private fun reread(of: MemoryFile, edit: Int) {
        val ask = ++fileAsks
        store.readMemory(bot, of.path, file?.entries) { result ->
            val read = result.getOrNull()
            if (edits == edit && draft != null && read != null) base = read.text
            saving = false
            if (read == null || fileAsks != ask || file?.file?.path != of.path) return@readMemory
            show(read.text, of, file?.entries, read.earlier, ask)
        }
    }

    fun save(text: String, to: MemoryFile) {
        val edit = edits
        val ask = ++fileAsks
        saving = true
        store.writeMemory(bot, to.path, text, base) { saved ->
            if (edits != edit) {
                saving = false
                return@writeMemory
            }
            if (!saved) return@writeMemory reread(to, edit)
            saving = false
            edits += 1
            draft = null
            base = null
            if (fileAsks == ask) show(text, to, file?.entries, 0, ask)
        }
    }

    fun openLink(path: String) {
        openFile(files.value?.firstOrNull { it.path == path } ?: MemoryFile.of(path))
    }

    fun openVersion(version: MemoryVersion) {
        if (version.deleted) return
        opened = OpenedVersion(version, Memory.Loading)
        store.readMemoryVersion(bot, version) { result ->
            if (opened?.version != version) return@readMemoryVersion
            result.onFailure { opened = OpenedVersion(version, Memory.Failed(it.message ?: "Couldn't read that version.")) }
            result.onSuccess { text ->
                store.core.send("markdown", mapOf("text" to text), read = { it.objects("blocks") }) { read ->
                    if (opened?.version != version) return@send
                    opened = OpenedVersion(
                        version,
                        read.fold({ Memory.Ready(text, it) }, { Memory.Failed(it.message ?: "Couldn't show that version.") }),
                    )
                }
            }
        }
    }

    fun backFromVersion() {
        opened = null
        refresh()
    }

    fun restore(version: MemoryVersion) {
        restoring = true
        store.restoreMemoryVersion(bot, version) { restored ->
            restoring = false
            if (!restored) return@restoreMemoryVersion
            opened = null
            history = null
            val shown = file
            if (shown != null && shown.file.path == version.path) {
                openFile(shown.file)
            } else {
                fileAsks += 1
                file = null
            }
            loadFiles()
        }
    }
}

/**
 * A bot's memory as its files: `MEMORY.md`, its topics and its journal's months. A file opens as it reads, and is edited in place; and
 * the versions its server keeps can each be restored. What is shown is read again whenever the memory changes.
 */
@Composable
fun BotMemorySurface(bot: BotInfo) {
    val store = LocalStore.current
    val memory = remember(bot.id) { store.botMemories.getOrPut(bot.id) { BotMemory(store, bot) } }
    memory.bot = bot
    LaunchedEffect(memory) { memory.catchUp() }
    LaunchedEffect(bot.memoryChangedAt) { memory.follow(bot.memoryChangedAt) }
    val files = memory.files
    val file = memory.file
    val draft = memory.draft
    val saving = memory.saving
    val history = memory.history
    val opened = memory.opened
    val restoring = memory.restoring
    val palette = LocalPalette.current
    Column(Modifier.fillMaxSize()) {
        opened?.let { shown ->
            PanelBar(leadsWithButton = true) {
                ActionButton(icon = Symbol.ArrowLeft, help = "Back to the history", disabled = restoring) { memory.backFromVersion() }
                Text(
                    shown.version.path, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground,
                    maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                )
                ActionButton("Restore", variant = ButtonVariant.Primary, pending = restoring, disabled = shown.text !is Memory.Ready) { memory.restore(shown.version) }
            }
            return@Column MemoryText(shown.text, empty = "This version is empty.")
        }
        history?.let { shown ->
            val of = file?.file
            PanelBar(leadsWithButton = true) {
                ActionButton(icon = Symbol.ArrowLeft, help = if (of == null) "Back to the memory" else "Back to the file") { memory.history = null }
                Text("History", size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                if (of != null) {
                    Text(of.name, Modifier.weight(1f).padding(start = 6.dp - panelBarGap), size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                } else {
                    Spacer(Modifier.weight(1f))
                }
            }
            return@Column MemoryHistory(shown, of, bot) { memory.openVersion(it) }
        }
        file?.let { shown ->
            val text = (shown.text as? Memory.Ready)?.text
            PanelBar(leadsWithButton = true) {
                ActionButton(icon = Symbol.ArrowLeft, help = "Back to the memory", disabled = draft != null) { memory.close() }
                Text(
                    shown.file.name, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground,
                    maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                )
                val editing = draft
                if (editing != null) {
                    ActionButton("Cancel", variant = ButtonVariant.Ghost, margin = beside(end = panelBarGap), disabled = saving) { memory.cancelEdit() }
                    ActionButton("Save", variant = ButtonVariant.Primary, pending = saving, disabled = editing == text) { memory.save(editing, shown.file) }
                } else if (shown.file.kind != MemoryFile.Kind.Journal) {
                    ActionButton(icon = Symbol.RotateCcwClock, help = "This file's history", margin = beside(end = panelBarGap)) { memory.openHistory() }
                    ActionButton(icon = Symbol.Pencil, help = "Edit it", disabled = text == null) { memory.edit() }
                }
            }
            draft?.let { editing ->
                val placeholder = if (shown.file.kind == MemoryFile.Kind.Index) "What ${bot.name} remembers" else "What ${bot.name} keeps in ${shown.file.name}"
                return@Column TextArea(placeholder, editing, { memory.draft = it }, Modifier.fillMaxWidth().padding(12.dp), fills = true, readOnly = saving)
            }
            val empty = if (shown.file.kind == MemoryFile.Kind.Index) {
                "${bot.name} remembers nothing yet. Tell it to remember something, or edit its memory."
            } else {
                "This file is empty."
            }
            return@Column key(shown.file.path) {
                MemoryText(shown.text, empty, opensMemory = memory::openLink) {
                    if (shown.earlier <= 0) return@MemoryText
                    ActionButton(
                        MemoryFile.showEarlier(shown.earlier), modifier = Modifier.fillMaxWidth(), size = ControlSize.Small, fills = true,
                        pending = shown.readingEarlier,
                    ) { memory.readEarlier() }
                }
            }
        }
        PanelBar {
            val count = files.value?.size
            Text(
                when (count) {
                    null -> "Memory"
                    1 -> "1 file"
                    else -> "$count files"
                },
                size = TextSize.Xs, weight = FontWeight.Medium, color = palette.mutedForeground,
            )
            Spacer(Modifier.weight(1f))
            ActionButton(icon = Symbol.RotateCcwClock, help = "The memory's history", margin = beside(end = panelBarGap)) { memory.openHistory() }
            ActionButton(icon = Symbol.RotateCw, help = "Read the memory again") { memory.loadFiles() }
        }
        MemoryFiles(files, bot) { memory.openFile(it) }
    }
}

/** The memory's files: `MEMORY.md`, then its topics and its journal's months under their headers. */
@Composable
private fun MemoryFiles(files: Loaded<List<MemoryFile>>, bot: BotInfo, open: (MemoryFile) -> Unit) {
    when (files) {
        Loaded.Loading -> PanelLoading()
        is Loaded.Failed -> PanelMessage(files.message, failed = true)
        is Loaded.Ready -> {
            val index = files.value.filter { it.kind == MemoryFile.Kind.Index }
            val topics = files.value.filter { it.kind == MemoryFile.Kind.Topic }
            val months = files.value.filter { it.kind == MemoryFile.Kind.Journal }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 6.dp, end = 6.dp, top = 6.dp, bottom = panelEndRoom)) {
                items(index, key = { it.path }) { MemoryFileRow(it, empty = "${bot.name} remembers nothing yet.") { open(it) } }
                if (topics.isNotEmpty()) {
                    item(key = "topics") { MemorySectionHeader("Topics", topics.size) }
                    items(topics, key = { it.path }) { MemoryFileRow(it) { open(it) } }
                }
                if (months.isNotEmpty()) {
                    item(key = "journal") { MemorySectionHeader("Journal", months.size) }
                    items(months, key = { it.path }) { MemoryFileRow(it) { open(it) } }
                }
            }
        }
    }
}

/** The versions the server keeps, of `of` alone when a file is open. */
@Composable
private fun MemoryHistory(history: Loaded<List<MemoryVersion>>, of: MemoryFile?, bot: BotInfo, open: (MemoryVersion) -> Unit) {
    when (history) {
        Loaded.Loading -> PanelLoading()
        is Loaded.Failed -> PanelMessage(history.message, failed = true)
        is Loaded.Ready -> {
            val versions = of?.let { file -> history.value.filter { it.path == file.path } } ?: history.value
            if (versions.isEmpty()) {
                return PanelMessage(
                    if (of == null) {
                        "No versions are kept yet. One is kept each time ${bot.name}'s memory changes."
                    } else {
                        "No versions of this file are kept yet. One is kept each time it changes."
                    },
                )
            }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 6.dp, end = 6.dp, top = 6.dp, bottom = panelEndRoom)) {
                items(versions, key = { it.id }) { version -> MemoryVersionRow(version, showsPath = of == null) { open(version) } }
            }
        }
    }
}

/**
 * A memory's text as it reads, or `empty` when it has none, with what goes `above` it. A link to another of the memory's files
 * `opensMemory` with its path; the others open as they do anywhere.
 */
@Composable
private fun MemoryText(shown: Memory, empty: String, opensMemory: ((String) -> Unit)? = null, above: @Composable () -> Unit = {}) {
    when (shown) {
        Memory.Loading -> PanelLoading()
        is Memory.Failed -> PanelMessage(shown.message, failed = true)
        is Memory.Ready -> if (shown.text.isBlank()) {
            PanelMessage(empty)
        } else {
            val opens = LocalUriHandler.current
            val handler = remember(opens, opensMemory) {
                object : UriHandler {
                    override fun openUri(uri: String) {
                        val path = MemoryFile.pathOf(uri)
                        if (path == null || opensMemory == null) return opens.openUri(uri)
                        opensMemory(path)
                    }
                }
            }
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = 14.dp, end = 14.dp, top = 14.dp, bottom = panelEndRoom),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                above()
                SelectionContainer {
                    val palette = LocalPalette.current
                    CompositionLocalProvider(LocalUriHandler provides handler) {
                        PullRequestTextView(remember(shown, palette) { PullRequestText.blocks(shown.blocks, strong = true) })
                    }
                }
            }
        }
    }
}

/** One of the memory's files: its name, its first lines, and how long it is and who changed it. */
@Composable
private fun MemoryFileRow(file: MemoryFile, empty: String? = null, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val detail = file.detail()
    val icon = when (file.kind) {
        MemoryFile.Kind.Index -> Symbol.Brain
        MemoryFile.Kind.Topic -> Symbol.FileText
        MemoryFile.Kind.Journal -> Symbol.Calendar
    }
    val iconSide = symbolSide(IconSize.Md)
    val iconGap = 10.dp
    val index = file.kind == MemoryFile.Kind.Index
    // Between the lines of MEMORY.md's row, which lists entries rather than describing a file.
    val gap = if (index) (Platform.scale * 6).dp else 2.dp
    val lines = file.preview.lines().filter { it.isNotEmpty() }.let { if (index) it else it.take(1) }
    HighlightButton(onClick, Modifier.fillMaxWidth().semantics { contentDescription = "${file.name}, $detail" }, inset = panelRowMargin) {
        Column(Modifier.padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(gap)) {
            Row(horizontalArrangement = Arrangement.spacedBy(iconGap), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.width(iconSide), contentAlignment = Alignment.Center) { Icon(icon, IconSize.Md) }
                Text(file.name, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
            }
            Column(Modifier.padding(start = iconSide + iconGap), verticalArrangement = Arrangement.spacedBy(gap)) {
                if (file.preview.isEmpty() && empty != null) Text(empty, size = TextSize.Xs, color = palette.mutedForeground)
                lines.forEach { Text(it, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1) }
                Text(detail, size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
            }
        }
    }
}

/** Over the topics or the journal: what they are, and how many. */
@Composable
private fun MemorySectionHeader(title: String, count: Int) {
    val palette = LocalPalette.current
    Row(
        Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 16.dp, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, size = TextSize.Xs, weight = FontWeight.SemiBold, color = palette.foreground, maxLines = 1)
        Text("$count", size = TextSize.Xs, color = palette.mutedStrongerForeground, maxLines = 1)
    }
}

/** A version of the memory: who changed it, when, which file and how much. A deletion can't be opened. */
@Composable
private fun MemoryVersionRow(version: MemoryVersion, showsPath: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val detail = version.detail(showsPath)
    HighlightButton(
        onClick,
        Modifier.fillMaxWidth().semantics { contentDescription = "${version.by}, $detail, +${version.added} −${version.removed}" },
        enabled = !version.deleted,
        inset = panelRowMargin,
    ) {
        Column(
            Modifier.fillMaxWidth().padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(version.by, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
                if (version.added + version.removed > 0) LineCounts(version.added, version.removed)
            }
            Text(detail, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
        }
    }
}

/** A group chat's bots, in the order they answer; a tap opens one's own chat. */
@Composable
fun GroupMembersSurface(group: GroupInfo) {
    val store = LocalStore.current
    Column(Modifier.fillMaxSize()) {
        PanelBar {
            Text(if (group.faces.size == 1) "1 member" else "${group.faces.size} members", size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground)
            Spacer(Modifier.weight(1f))
            ActionButton(icon = Symbol.Pencil, help = "Change the members") { store.openGroupSettings(group) }
        }
        if (group.faces.isEmpty()) return PanelMessage("No bots are left in this group chat.")
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(6.dp)) {
            items(group.faces, key = { it.botID }) { face ->
                MemberRow(face, store.bot(face.botID), group.speakingName == face.name) {
                    store.bot(face.botID)?.let { store.select(Selection.Thread(it.chatID)) }
                }
            }
        }
    }
}

@Composable
private fun MemberRow(face: GroupFace, bot: BotInfo?, speaking: Boolean, onClick: () -> Unit) {
    val palette = LocalPalette.current
    val detail = if (speaking) "Answering" else bot?.description?.takeIf { it.isNotEmpty() }
    HighlightButton(onClick, Modifier.fillMaxWidth().semantics { contentDescription = face.name }, inset = panelRowMargin) {
        Row(
            Modifier.padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
        ) {
            BotFace(face.drawing, face.color, IconSize.Xl)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(face.name, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
                detail?.let { Text(it, size = TextSize.Xs, color = if (speaking) palette.process else palette.mutedForeground, maxLines = 1) }
            }
        }
    }
}
