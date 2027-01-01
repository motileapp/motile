package app.motile.thread

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.core.Transition
import androidx.compose.animation.core.animateFloat
import app.motile.ui.Spinner
import app.motile.ui.SwipeEdge
import app.motile.ui.rememberSwipeAway
import app.motile.ui.swipeAway
import app.motile.ui.ToastTravel
import app.motile.ui.toastExitTween
import app.motile.ui.toastTween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import app.motile.theme.Opacity
import app.motile.theme.ShadowSize
import app.motile.theme.TextSize
import app.motile.theme.at
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import app.motile.LocalStore
import app.motile.composer.AgentBar
import app.motile.composer.ComposerOver
import app.motile.composer.ComposerView
import app.motile.composer.MovedThreadBar
import app.motile.composer.UnlinkedThreadBar
import app.motile.core.AppStore
import app.motile.core.openBotSettings
import app.motile.core.openGroupSettings
import app.motile.core.Toast
import app.motile.core.Notice
import app.motile.core.PanelPage
import app.motile.core.Project
import app.motile.core.Selection
import app.motile.core.Server
import app.motile.core.showsFinding
import app.motile.core.ThreadInfo
import app.motile.layout.LocalDrawer
import app.motile.layout.keyboard
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.sidebar.attentionColor
import app.motile.theme.iconSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.ControlSize
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Theme
import app.motile.theme.symbolSide
import app.motile.transcript.TranscriptView
import app.motile.ui.FileDrop
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.DimButton
import app.motile.ui.GlassButton
import app.motile.ui.Icon
import app.motile.ui.Menu
import app.motile.ui.ProjectIcon
import app.motile.ui.Text
import app.motile.ui.glassButton
import app.motile.bot.ChatWelcome
import app.motile.bot.ChatTitle
import app.motile.bot.ClosedGroupBar
import app.motile.bot.chatTitleMenu
import app.motile.core.selectedChat
import app.motile.core.listedActive
import app.motile.core.listedBots
import app.motile.core.listedWorking

private val composerBottomGap = 8.dp

/** The bar over the thread, and over the panel under it, whose buttons are level with each other. */
internal object ThreadBar {
    val padding = 12.dp
    val height = GlassButton.side + 10.dp
}

/**
 * The open thread with the composer over its end, or the start of a new one, under a top bar with
 * the thread's name, its git button and the way to its files and changes. `overSidebar`: the
 * sidebar is under the thread, so the top bar has the button that shows it.
 */
@Composable
fun ThreadScreen(overSidebar: Boolean = true) {
    val store = LocalStore.current
    var renaming by remember { mutableStateOf<ThreadInfo?>(null) }
    var deleting by remember { mutableStateOf<ThreadInfo?>(null) }
    val isStart = store.isStart
    // An agent the thread's agent started shows in the thread's place, with a bar in the composer's.
    val agent = store.shownAgent?.takeIf { !isStart }
    // A thread whose server was unlinked has a bar in the composer's place that says so.
    val removedServer = store.openThreadRemovedServer.takeIf { agent == null }
    // A thread that moved on to another server is only read here, with a bar that opens it there.
    val movedOn = store.selectedThread?.takeIf { it.readOnly && agent == null }?.moved?.takeIf { it.to }
    val below = WindowInsets.keyboard.union(WindowInsets.navigationBars).only(WindowInsetsSides.Bottom)
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + ThreadBar.height
    FileDrop(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().background(Theme.colors.background)) {
            ComposerOver(
                composer = {
                    // The composer's height counts the keyboard or the navigation bar under it, so the rows leave room for both.
                    Box(Modifier.fillMaxWidth().windowInsetsPadding(below)) {
                        val closedGroup = store.selectedGroup?.takeIf { it.closed }
                        val composerPlace = Modifier
                            .fillMaxWidth()
                            .padding(start = Theme.composerPadding, end = Theme.composerPadding, top = TranscriptView.overlayGap, bottom = composerBottomGap)
                        if (agent != null) {
                            Box(composerPlace, contentAlignment = Alignment.BottomCenter) { AgentBar(agent) }
                        } else if (removedServer != null) {
                            Box(composerPlace, contentAlignment = Alignment.BottomCenter) { UnlinkedThreadBar(removedServer) }
                        } else if (movedOn != null) {
                            Box(composerPlace, contentAlignment = Alignment.BottomCenter) { MovedThreadBar(movedOn) }
                        } else if (closedGroup != null) {
                            Box(composerPlace, contentAlignment = Alignment.BottomCenter) { ClosedGroupBar(closedGroup) }
                        } else if (!isStart || store.projects.isNotEmpty() || store.noProjects.isNotEmpty()) {
                            ComposerView(composerPlace)
                        }
                    }
                },
                Modifier.fillMaxSize(),
                top = top,
            ) { composerHeight ->
                if (!isStart) {
                    val bottom = composerHeight + TranscriptView.composerGap - TranscriptView.overlayGap
                    val model = if (agent != null) store.agentTranscript else store.transcript
                    key(model) {
                        val findCover = if (agent == null && store.find.shown && store.selectedThread != null) FindBar.cover else 0.dp
                        TranscriptView(
                            model, Modifier.fillMaxSize(), contentPadding = PaddingValues(top = top, bottom = bottom), findCover = findCover,
                            topTaken = findCover > 0.dp || store.openToast != null || store.showsFinding,
                        )
                    }
                }
                Column(Modifier.fillMaxSize()) {
                    Spacer(Modifier.windowInsetsPadding(WindowInsets.statusBars).height(ThreadBar.height))
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        if (isStart) Start(composerHeight)
                        if (store.selectedChat && store.transcriptIsEmpty && agent == null) {
                            ChatWelcome(Modifier.padding(bottom = composerHeight))
                        }
                        if (store.transcriptIsLoading && agent == null) {
                            Spinner(color = LocalPalette.current.mutedForeground, modifier = Modifier.align(Alignment.Center).padding(bottom = composerHeight))
                        }
                    }
                }
            }
            FindingInChat(Modifier.align(Alignment.TopCenter).padding(top = top + TranscriptView.jumpButtonGap))
            ThreadCorner(Modifier.fillMaxWidth().fadesUnderBar(top).padding(top = top + FindBar.clearOfTopBar, start = 14.dp, end = 14.dp))
            // Over the cards, which go under it as the rows do.
            TopBar(overSidebar, rename = { renaming = it }, delete = { deleting = it })
        }
    }
    ThreadPrompts(renaming, deleting, endRenaming = { renaming = null }, endDeleting = { deleting = null })
}

/** Fades the thread's corner out as a card goes up under the top bar, `top` tall, as the rows fade under it. */
private fun Modifier.fadesUnderBar(top: Dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            val start = top.toPx()
            val end = start + TranscriptView.topFade.toPx()
            drawRect(Color.Transparent, size = Size(size.width, start), blendMode = BlendMode.Clear)
            drawRect(
                Brush.verticalGradient(0f to Color.Transparent, 1f to Color.Black, startY = start, endY = end),
                topLeft = Offset(0f, start),
                size = Size(size.width, end - start),
                blendMode = BlendMode.DstIn,
            )
        }

/** A new thread with nothing sent yet, which shows where it will start instead of a transcript. */
private val AppStore.isStart: Boolean
    get() {
        val draft = selectedDraft ?: return false
        return transcriptIsEmpty && !isSending(draft)
    }

/**
 * The find bar, the toast and a shortcut's notice at the top of the thread, one under another on one
 * plane: one shadow falls behind them all, so none shades another. The find bar comes down a little as it
 * appears; the toast and the notice fade in as they come down from the top bar, from behind the cards above them.
 */
@Composable
private fun ThreadCorner(modifier: Modifier) {
    val store = LocalStore.current
    // What showed last stays drawn only while it leaves; while one shows it is read afresh, so a replacement takes its place.
    val toast = store.openToast?.let { it to store.toastSerial }
    val kept = remember { arrayOfNulls<Pair<Toast, Long>>(1) }
    if (toast != null) kept[0] = toast
    val notice = store.notice?.let { it to store.noticeSerial }
    val keptNotice = remember { arrayOfNulls<Pair<Notice, Long>>(1) }
    if (notice != null) keptNotice[0] = notice
    val rise = with(LocalDensity.current) { 6.dp.roundToPx() }
    val enter = fadeIn(tween(150)) + slideInVertically(tween(150)) { -rise }
    val exit = fadeOut(tween(150)) + slideOutVertically(tween(150)) { -rise }
    val travel = with(LocalDensity.current) { ToastTravel.roundToPx() }
    // The slot grows and shrinks with the card, so the card under it moves instead of jumping.
    val arrive = fadeIn(toastTween()) + slideInVertically(toastTween()) { -travel } +
        expandVertically(toastTween(), Alignment.Top, clip = false)
    val leave = fadeOut(toastExitTween()) + slideOutVertically(toastExitTween()) { -travel } +
        shrinkVertically(toastExitTween(), Alignment.Top, clip = false)
    val cards = remember { CornerCards() }
    val palette = Theme.colors
    val shadow = palette.shadow.at(Opacity.ShadowStronger)
    Column(
        modifier
            .onGloballyPositioned { cards.column = it }
            .drawBehind { cards.drawShadows(this, palette.popover, shadow) },
        horizontalAlignment = Alignment.End,
    ) {
        // Each card is drawn under the ones above it, and keeps its gap in its slot so the gap comes and goes with it.
        AnimatedVisibility(store.find.shown && store.selectedThread != null, Modifier.zIndex(2f), enter = enter, exit = exit) {
            FindBar(Modifier.padding(top = FindBar.gap).onGloballyPositioned { cards.placed("bar", it) })
        }
        AnimatedVisibility(toast != null, Modifier.zIndex(1f), enter = arrive, exit = leave) {
            val (shown, serial) = store.openToast?.let { it to store.toastSerial } ?: kept[0] ?: return@AnimatedVisibility
            key(serial) {
                ToastView(shown, Modifier.padding(top = FindBar.gap).toastCard("toast", serial, cards, transition) {
                    store.dismissToast(serial)
                })
            }
        }
        AnimatedVisibility(notice != null, enter = arrive, exit = leave) {
            val (shown, serial) = store.notice?.let { it to store.noticeSerial } ?: keptNotice[0] ?: return@AnimatedVisibility
            key(serial) {
                NoticeView(shown, Modifier.padding(top = FindBar.gap).toastCard("notice", serial, cards, transition) {
                    store.dismissNotice(serial)
                })
            }
        }
    }
}

/** A toast or a notice in the thread's corner, which swipes out to the right or up; its shadow fades with it. */
@Composable
private fun Modifier.toastCard(key: String, item: Any, cards: CornerCards, transition: Transition<EnterExitState>, dismiss: () -> Unit): Modifier {
    val store = LocalStore.current
    val shown by transition.animateFloat(
        { if (targetState == EnterExitState.Visible) toastTween() else toastExitTween() },
        label = "shown",
    ) { if (it == EnterExitState.Visible) 1f else 0f }
    val swipe = rememberSwipeAway(item)
    cards.fades[key] = { shown * swipe.alpha }
    return swipeAway(swipe, setOf(SwipeEdge.Right, SwipeEdge.Top), { store.holdToasts(it, key) }, under = setOf(SwipeEdge.Top), dismiss = dismiss)
        .onGloballyPositioned { cards.placed(key, it) }
}

/** Where the cards of the thread's corner lie and how much of each shows, to draw their one shadow behind them all. */
private class CornerCards {
    var column: LayoutCoordinates? = null
    private val placed = mutableStateMapOf<String, LayoutCoordinates>()
    private var moves by mutableIntStateOf(0)
    /** How much of each card shows, which its shadow fades with; a card missing here shows whole. */
    val fades = mutableMapOf<String, () -> Float>()

    fun placed(key: String, coordinates: LayoutCoordinates) {
        placed[key] = coordinates
        moves += 1
    }

    fun drawShadows(scope: DrawScope, fill: Color, shadow: Color) {
        moves
        val column = column?.takeIf { it.isAttached } ?: return
        val size = ShadowSize.Lg
        with(scope) {
            val radius = Radius.lg.toPx()
            val boxes = placed.mapNotNull { (key, card) -> if (card.isAttached) key to column.localBoundingBoxOf(card, clipBounds = false) else null }
            // Only the shadows: under a card is only the card, so its fill fades as its text does.
            // Only the shadows: each card's own shadow is cut out under it, so its fill fades as its text does, and a fading card
            // shows the shadows of the others through it whole.
            drawIntoCanvas { canvas ->
                val native = canvas.nativeCanvas
                for ((key, box) in boxes) {
                    val fade = fades[key]?.invoke() ?: 1f
                    if (fade <= 0f) continue
                    val paint = Paint().asFrameworkPaint().apply {
                        color = fill.copy(alpha = fill.alpha * fade).toArgb()
                        setShadowLayer((size.blur / 2).dp.toPx(), 0f, size.down.dp.toPx(), shadow.copy(alpha = shadow.alpha * fade).toArgb())
                    }
                    val own = android.graphics.Path().apply {
                        addRoundRect(box.left, box.top, box.right, box.bottom, radius, radius, android.graphics.Path.Direction.CW)
                    }
                    native.save()
                    native.clipOutPath(own)
                    native.drawRoundRect(box.left, box.top, box.right, box.bottom, radius, radius, paint)
                    native.restore()
                }
            }
        }
    }
}

@Composable
private fun TopBar(overSidebar: Boolean, rename: (ThreadInfo) -> Unit, delete: (ThreadInfo) -> Unit) {
    val store = LocalStore.current
    val drawer = LocalDrawer.current
    Row(
        Modifier
            .fillMaxWidth()
            .windowInsetsPadding(WindowInsets.statusBars)
            .height(ThreadBar.height)
            .padding(horizontal = ThreadBar.padding),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val agentShown = store.shownAgent != null
        val parent = if (agentShown) null else store.parentThread
        if (overSidebar || agentShown || parent != null) {
            Row(Modifier.glassButton(CircleShape), verticalAlignment = Alignment.CenterVertically) {
                if (overSidebar) {
                    GlassButton(help = "Threads", onClick = { drawer.isOpen = !drawer.isOpen }, bare = true) { MenuIcon(store.attention(Theme.colors)) }
                }
                if (agentShown) {
                    GlassButton(Symbol.CornerLeftUp, "Back to the thread", onClick = { store.rightPanel.showAgents() }, bare = true)
                }
                parent?.let {
                    GlassButton(Symbol.CornerLeftUp, "Open ${it.title}", onClick = { store.openStartedThread(it.id) }, bare = true)
                }
            }
        }
        TitleMenu(Modifier.weight(1f), rename, delete)
        Row(Modifier.glassButton(CircleShape), verticalAlignment = Alignment.CenterVertically) {
            val project = store.gitProject
            val control = project?.gitControl
            val base = store.draftBaseToPull
            val bot = store.selectedBot?.takeIf { !agentShown }
            val group = store.selectedGroup
            when {
                bot != null -> GlassButton(Symbol.SlidersHorizontal, "${bot.name}'s settings", onClick = { store.openBotSettings(bot) }, bare = true)
                group != null -> GlassButton(Symbol.SlidersHorizontal, "The group chat's settings", onClick = { store.openGroupSettings(group) }, bare = true)
                project != null && control != null -> GitButton(project, control)
                project != null && store.canInitializeGit(project) -> InitializeGitButton(project)
                base != null -> PullBaseButton(base)
            }
            val panelHelp = when {
                store.selectedGroup != null -> "Members and media"
                store.selectedBot != null -> "Bot panel"
                else -> "Files and changes"
            }
            GlassButton(Symbol.PanelRight, panelHelp, onClick = { store.rightPanel.isOpen = !store.rightPanel.isOpen }, bare = true)
        }
    }
}

/**
 * The colour of the first thread, other than the open one, that waits for the user or has a reply
 * they haven't seen, or else the working colour while one works, or else the monitoring colour
 * while one monitors.
 */
private fun AppStore.attention(palette: Palette): Color? {
    val others = (listedBots + listedActive + listedWorking).filter { selection != Selection.Thread(it.id) }
    others.firstNotNullOfOrNull { it.attentionColor(palette) }?.let { return it }
    if (others.any { it.working || it.gitStage != null }) return palette.process
    if (others.none { it.monitoring }) return null
    return palette.foreground
}

/** The menu icon, with a dot on its top right corner, cut out of the icon, when another thread needs attention, works or monitors, in the colour of its status. */
@Composable
private fun MenuIcon(attention: Color?) {
    if (attention == null) {
        Icon(Symbol.Menu, IconSize.Lg)
        return
    }
    val side = symbolSide(IconSize.Lg)
    Icon(
        Symbol.Menu, IconSize.Lg,
        Modifier
            .size(side)
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithContent {
                drawContent()
                val dot = Offset(size.width * 20 / 24, size.height * 5 / 24)
                drawCircle(Color.Black, radius = 6.dp.toPx(), center = dot, blendMode = BlendMode.Clear)
                drawCircle(attention, radius = 4.dp.toPx(), center = dot)
            },
    )
}

/**
 * The title opens what can be done with the thread, all of it as one button that dims under a
 * finger, as the bar has no room around it to light. Nothing while an agent is shown in its place.
 */
@Composable
private fun TitleMenu(modifier: Modifier, rename: (ThreadInfo) -> Unit, delete: (ThreadInfo) -> Unit) {
    val store = LocalStore.current
    val thread = store.selectedThread?.takeIf { store.shownAgent == null } ?: return Title(modifier)
    val bot = store.selectedBot
    val group = store.selectedGroup
    if (bot != null || group != null) {
        Menu({ chatTitleMenu(store, bot, group) }, modifier.semantics { contentDescription = "Chat menu" }, contentAlignment = Alignment.CenterStart) {
            ChatTitle()
        }
        return
    }
    Menu(
        { titleMenu(store, thread, rename, delete) },
        modifier.semantics { contentDescription = "Thread menu" },
        contentAlignment = Alignment.CenterStart,
    ) { Title(Modifier) }
}

/** The thread's name, after the thread whose agent started it, or for an agent shown in its place, the agent's after the thread's. Then the project. */
@Composable
private fun Title(modifier: Modifier) {
    val store = LocalStore.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        store.composerProjectLine?.let { parts -> ProjectLine(store.composerProject, parts, size = TextSize.Xs) }
        Text(store.shownAgent?.title ?: store.selectedThread?.title ?: "New Thread", style = system(TextSize.Lg, FontWeight.SemiBold), maxLines = 1)
    }
}

/** The empty state of a new thread: a question, over the composer. */
@Composable
private fun Start(composerHeight: androidx.compose.ui.unit.Dp) {
    val store = LocalStore.current
    val palette = Theme.colors
    Column(
        Modifier
            .fillMaxSize()
            .clickable(remember { MutableInteractionSource() }, indication = null) { Platform.endEditing() }
            .padding(start = 24.dp, end = 24.dp, bottom = composerHeight + TranscriptView.composerGap - TranscriptView.overlayGap),
        verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (store.projects.isEmpty() && store.noProjects.isEmpty()) {
            Text("Add a project to start", style = system(TextSize.Xxl))
            Text(
                "A project is a folder on your server that threads work in.", style = system(TextSize.Lg), color = palette.mutedForeground,
                align = TextAlign.Center,
            )
            ActionButton(
                "Add Project", Symbol.FolderPlus, Modifier.padding(top = 10.dp), variant = ButtonVariant.Primary, size = ControlSize.Large,
                disabled = store.servers.none { it.state == Server.State.Connected },
            ) { store.addProject() }
        } else {
            Headline()
        }
    }
}

@Composable
private fun Headline() {
    val store = LocalStore.current
    val palette = Theme.colors
    val selected = store.project(store.selectedDraft?.projectID)
    val (lead, name) = Project.headline(selected)
    val shape = RoundedCornerShape(Radius.lg)
    Column(verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(lead, style = system(TextSize.Xxl))
        DimButton(onClick = { store.openPanel(PanelPage.DraftProject) }, contentAlignment = Alignment.Center) {
            Row(
                Modifier
                    .border(1.dp, palette.border, shape)
                    .height(48.dp)
                    .padding(start = 12.dp, end = 14.dp),
                horizontalArrangement = Arrangement.spacedBy(9.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ProjectIcon(selected, size = iconSize(text = TextSize.Xxl))
                Text(name, Modifier.weight(1f, fill = false), style = system(TextSize.Xxl), maxLines = 1)
                Icon(Symbol.ChevronDown, IconSize.Md, color = palette.mutedStrongerForeground)
            }
        }
    }
}
