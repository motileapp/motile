package app.motile.panel

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.BotInfo
import app.motile.core.GroupFace
import app.motile.core.GroupInfo
import app.motile.core.PageInfo
import app.motile.core.RoutineInfo
import app.motile.core.Selection
import app.motile.core.bot
import app.motile.core.deleteRoutine
import app.motile.core.objects
import app.motile.core.openGroupSettings
import app.motile.core.openPage
import app.motile.core.MemoryVersion
import app.motile.core.memoryHistory
import app.motile.core.readBotFile
import app.motile.core.readMemoryVersion
import app.motile.core.restoreMemoryVersion
import app.motile.core.runRoutine
import app.motile.core.setRoutine
import app.motile.core.writeBotFile
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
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
import app.motile.core.JSON
import androidx.compose.foundation.horizontalScroll
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.IntrinsicMeasurable
import androidx.compose.ui.layout.IntrinsicMeasureScope
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import app.motile.composer.FirstThatFits
import app.motile.platform.scaled
import app.motile.ui.fadesHiddenSides
import kotlin.math.roundToInt

/**
 * A chat's tabs, always the same few: sharing the strip, each at least as wide as it needs, with their titles beside their icons
 * where they fit, else under them, and where even those don't fit, in a strip that scrolls, faded at an end with more behind it. They can't be closed, so they don't look
 * like the tabs that can: the open one is in the foreground and underlined on the line under the strip, not lit, and only a press or
 * the pointer lights one.
 */
@Composable
fun ChatTabStrip(tabs: PanelTabs, modifier: Modifier = Modifier) {
    FirstThatFits(
        modifier.fillMaxHeight(),
        { SharedChatTabs(tabs, stacked = false) },
        { SharedChatTabs(tabs, stacked = true) },
        { ScrollingChatTabs(tabs) },
    )
}

/** The tabs sharing the strip, which fit as long as their natural widths together do. */
@Composable
private fun SharedChatTabs(tabs: PanelTabs, stacked: Boolean) {
    Layout(
        content = { for (tab in tabs.tabs) ChatTab(tab, tab == tabs.active, stacked, Modifier) },
        modifier = Modifier.fillMaxSize().padding(horizontal = ChatTab.inset),
        measurePolicy = SharedStrip,
    )
}

/**
 * Lays the tabs out as wide as each other where the widest fits its share, and otherwise each as wide as it needs with an equal
 * part of what is left. It needs as much as the tabs need together.
 */
private object SharedStrip : MeasurePolicy {
    override fun MeasureScope.measure(measurables: List<Measurable>, constraints: Constraints): MeasureResult {
        val ideals = measurables.map { it.maxIntrinsicWidth(constraints.maxHeight) }
        val needed = ideals.sum()
        val width = if (constraints.hasBoundedWidth) maxOf(constraints.maxWidth, needed) else needed
        val height = constraints.maxHeight
        if (measurables.isEmpty()) return layout(width, height) {}
        val count = measurables.size
        val equal = (ideals.maxOrNull() ?: 0) * count <= width
        val left = maxOf(0, width - needed)
        // Parts of a whole, in pixels, that add up to it.
        fun part(whole: Int, index: Int) = whole * (index + 1) / count - whole * index / count
        val placeables = measurables.mapIndexed { index, measurable ->
            measurable.measure(Constraints.fixed(if (equal) part(width, index) else ideals[index] + part(left, index), height))
        }
        return layout(width, height) {
            var x = 0
            for (placeable in placeables) {
                placeable.place(x, 0)
                x += placeable.width
            }
        }
    }

    override fun IntrinsicMeasureScope.maxIntrinsicWidth(measurables: List<IntrinsicMeasurable>, height: Int): Int =
        measurables.sumOf { it.maxIntrinsicWidth(height) }
}

/** The tabs as wide as each needs, stacked, scrolled so that the open one is in the middle. */
@Composable
private fun ScrollingChatTabs(tabs: PanelTabs) {
    val scroll = rememberScrollState()
    val density = LocalDensity.current
    val places = remember { mutableMapOf<PanelTab, Pair<Float, Int>>() }
    LaunchedEffect(tabs.active, scroll.viewportSize) {
        withFrameNanos {}
        val (x, width) = places[tabs.active] ?: return@LaunchedEffect
        val inset = with(density) { ChatTab.inset.toPx() }
        scroll.animateScrollTo((inset + x + width / 2f - scroll.viewportSize / 2f).roundToInt())
    }
    Row(
        Modifier.fillMaxSize().fadesHiddenSides(scroll, ChatTab.fade, overhang = PanelLine.thickness, ramp = ChatTab.fadeRamp).horizontalScroll(scroll)
            .padding(horizontal = ChatTab.inset),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (tab in tabs.tabs) {
            ChatTab(tab, tab == tabs.active, stacked = true, Modifier.onPlaced { places[tab] = it.positionInParent().x to it.size.width })
        }
    }
}

@Composable
private fun ChatTab(tab: PanelTab, active: Boolean, stacked: Boolean, modifier: Modifier) {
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
            contentAlignment = Alignment.Center,
        ) {
            if (stacked) {
                Column(
                    Modifier.padding(horizontal = PanelTabChip.margin + ChatTab.stackedSide).height(ChatTab.stackedHeight),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
                ) {
                    Icon(tab.symbol, IconSize.Sm)
                    Text(tab.title, size = TextSize.Xxs, weight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            } else {
                Row(
                    Modifier.padding(horizontal = 9.dp).heightIn(min = ControlSize.Regular.height),
                    horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(tab.symbol, IconSize.Sm)
                    Text(tab.title, size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
                }
            }
        }
    }
}

private object ChatTab {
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

/** What a bot's memory is, as it was last read. */
private sealed interface Memory {
    data object Loading : Memory
    data class Failed(val message: String) : Memory
    /** The text and its blocks as the core sets them, coloured once they are shown, in the appearance shown. */
    data class Ready(val text: String, val blocks: List<JSON>) : Memory
}

/** A version of the memory, shown with its text once that is read. */
private data class OpenedVersion(val version: MemoryVersion, val text: Memory)

/** A bot's `MEMORY.md`, shown as it reads, and edited in place; and the versions of its memory its server keeps, each of which it can restore. */
@Composable
fun BotMemorySurface(bot: BotInfo) {
    val store = LocalStore.current
    var memory by remember(bot.id) { mutableStateOf<Memory>(Memory.Loading) }
    var draft by remember(bot.id) { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var asked by remember { mutableIntStateOf(0) }
    /** The versions, while they are shown in place of the memory. */
    var history by remember(bot.id) { mutableStateOf<History?>(null) }
    var opened by remember(bot.id) { mutableStateOf<OpenedVersion?>(null) }
    var restoring by remember { mutableStateOf(false) }
    val ready = memory as? Memory.Ready
    fun show(text: String) {
        store.core.send("markdown", mapOf("text" to text), read = { it.objects("blocks") }) { result ->
            memory = Memory.Ready(text, result.getOrNull() ?: emptyList())
        }
    }
    fun openHistory() {
        history = History.Loading
        store.memoryHistory(bot) { result ->
            if (history == null) return@memoryHistory
            history = result.fold({ History.Ready(it) }, { History.Failed(it.message ?: "Couldn't read the memory's history.") })
        }
    }
    fun open(version: MemoryVersion) {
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
    LaunchedEffect(bot.id, asked) {
        store.readBotFile(bot, "memory") { result ->
            result.onSuccess(::show).onFailure { memory = Memory.Failed(it.message ?: "Couldn't read the memory.") }
        }
    }
    Column(Modifier.fillMaxSize()) {
        opened?.let { shown ->
            PanelBar(leadsWithButton = true) {
                ActionButton(icon = Symbol.ArrowLeft, help = "Back to the history", disabled = restoring) { opened = null }
                Text(shown.version.path, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = LocalPalette.current.foreground, maxLines = 1)
                ActionButton("Restore", variant = ButtonVariant.Primary, pending = restoring, disabled = shown.text !is Memory.Ready) {
                    restoring = true
                    store.restoreMemoryVersion(bot, shown.version) { restored ->
                        restoring = false
                        if (!restored) return@restoreMemoryVersion
                        // What was shown is no longer the memory: it is read again before it can be edited.
                        memory = Memory.Loading
                        opened = null
                        history = null
                        asked += 1
                    }
                }
            }
            return@Column MemoryText(shown.text, empty = "This version is empty.")
        }
        history?.let { shown ->
            PanelBar(leadsWithButton = true) {
                ActionButton(icon = Symbol.ArrowLeft, help = "Back to the memory") { history = null }
                Text("History", Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = LocalPalette.current.foreground, maxLines = 1)
            }
            when (shown) {
                History.Loading -> PanelLoading()
                is History.Failed -> PanelMessage(shown.message, failed = true)
                is History.Ready -> if (shown.versions.isEmpty()) {
                    PanelMessage("No versions are kept yet. One is kept each time ${bot.name}'s memory changes.")
                } else {
                    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(6.dp)) {
                        items(shown.versions, key = { it.id }) { version -> MemoryVersionRow(version) { open(version) } }
                    }
                }
            }
            return@Column
        }
        PanelBar {
            Text("MEMORY.md", size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground)
            Spacer(Modifier.weight(1f))
            val editing = draft
            if (editing != null) {
                ActionButton("Cancel", variant = ButtonVariant.Ghost, margin = beside(end = panelBarGap)) { draft = null }
                ActionButton("Save", variant = ButtonVariant.Primary, pending = saving, disabled = editing == ready?.text) {
                    saving = true
                    store.writeBotFile(bot, "memory", editing) { saved ->
                        saving = false
                        if (!saved) return@writeBotFile
                        draft = null
                        show(editing)
                    }
                }
            } else {
                ActionButton(icon = Symbol.RotateCcwClock, help = "The memory's history", margin = beside(end = panelBarGap)) { openHistory() }
                ActionButton(icon = Symbol.RotateCw, help = "Read the memory again", margin = beside(end = panelBarGap)) { asked += 1 }
                ActionButton(icon = Symbol.Pencil, help = "Edit the memory", disabled = ready == null) { draft = ready?.text ?: "" }
            }
        }
        draft?.let { editing ->
            return@Column TextArea("What ${bot.name} remembers", editing, { draft = it }, Modifier.fillMaxWidth().padding(12.dp), fills = true)
        }
        MemoryText(memory, empty = "${bot.name} remembers nothing yet. Tell it to remember something, or edit its memory.")
    }
}

/** What the versions of a bot's memory are, as they were last read. */
private sealed interface History {
    data object Loading : History
    data class Failed(val message: String) : History
    data class Ready(val versions: List<MemoryVersion>) : History
}

/** A memory's text as it reads, or `empty` when it has none. */
@Composable
private fun MemoryText(shown: Memory, empty: String) {
    when (shown) {
        Memory.Loading -> PanelLoading()
        is Memory.Failed -> PanelMessage(shown.message, failed = true)
        is Memory.Ready -> if (shown.text.isBlank()) {
            PanelMessage(empty)
        } else {
            SelectionContainer {
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(14.dp)) {
                    val palette = LocalPalette.current
                    PullRequestTextView(remember(shown, palette) { PullRequestText.blocks(shown.blocks, strong = true) })
                }
            }
        }
    }
}

/** A version of the memory: who changed it, when, which file and how much. A deletion can't be opened. */
@Composable
private fun MemoryVersionRow(version: MemoryVersion, onClick: () -> Unit) {
    val palette = LocalPalette.current
    HighlightButton(
        onClick,
        Modifier.fillMaxWidth().semantics { contentDescription = "${version.by}, ${version.detail}" },
        enabled = !version.deleted,
        inset = panelRowMargin,
    ) {
        Column(
            Modifier.fillMaxWidth().padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(version.by, size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1)
            Text(version.detail, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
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
