package app.motile.composer

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.Attachment
import app.motile.core.ComposerScope
import app.motile.core.DictationModel
import app.motile.core.LocalComposerScope
import app.motile.core.Selection
import app.motile.core.Server
import app.motile.core.ThreadChildren
import app.motile.core.ThreadInfo
import app.motile.core.ThreadSection
import app.motile.core.Time
import app.motile.core.asking
import app.motile.core.closeSkillMenu
import app.motile.core.composerSkillsKey
import app.motile.core.prefetchSkills
import app.motile.core.readAnswering
import app.motile.layout.KeyboardFocus
import app.motile.panel.PanelTab
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalSurface
import app.motile.theme.Radius
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.Theme
import app.motile.theme.floatingHeight
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Disabled
import app.motile.ui.Icon
import app.motile.ui.MenuBuilder
import app.motile.ui.Text
import kotlinx.coroutines.delay
import app.motile.core.selectedChat

/**
 * Where messages are written. A strip above says what the agent waits for, what the agents it
 * started wait for, that it is monitoring, or why it stopped before it finished. The model, the effort and the access are in the thread's
 * settings, which the model's name opens, and the composer is one line until it is written in.
 */
/** Where the composer is, for how far a finger holding the microphone went up: its top is 0. */
class ComposerPlace {
    var coordinates: LayoutCoordinates? = null
}

val LocalComposerPlace = staticCompositionLocalOf { ComposerPlace() }

object ComposerView {
    val radius = Radius.xxl

    /** How far the buttons at the ends of the row stand from the composer's edges, as from its top and bottom, so that the row is [floatingHeight] tall. */
    val edge = (floatingHeight - ControlSize.Regular.height) / 2

    /** Between the button that sends and what is before it. */
    val sendGap = 4.dp

    /** The width the button that sends takes at the row's end, its room included. */
    val sendRoom = sendGap + ControlSize.Regular.height + edge

    /** The room around a control in the composer's rows, which is the control's to press. */
    fun margin(leading: Dp = 1.dp, trailing: Dp = 1.dp) = PaddingValues(start = leading, top = edge, end = trailing, bottom = edge)
}

/** The composer of `LocalComposerScope`: the open thread's or draft's, or a side chat's, which leaves out what is about its parent. */
@Composable
fun ComposerView(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val main = scope == ComposerScope.Main
    val model = remember(store, scope) { ComposerTextModel(store, scope) }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val press = {
        runCatching { focus.requestFocus() }
        keyboard?.show()
        Unit
    }

    LaunchedEffect(store.draftWorktreeKey) { if (main) store.readWorktreeStart(fetch = true) }
    LaunchedEffect(store.composerSkillsKey(scope)) { store.prefetchSkills(scope) }
    OnChange(store.composerKey(scope)) {
        store.closeSkillMenu()
        if (main) store.composerAnswering = null
    }
    OnChange(if (main && store.selectedGroup != null) store.draft(ComposerScope.Main) else null) { store.readAnswering() }
    OnChange(store.composerProject?.git) { if (main) store.readWorktreeStart(fetch = false) }
    LaunchedEffect(model.focused) { if (model.focused) KeyboardFocus.composerScope = scope }
    if (main) {
        OnChange(store.composerPress) { press() }
        val asked = store.composeAsked?.takeIf { (store.selection as? Selection.Thread)?.id == it }
        LaunchedEffect(asked) {
            if (asked == null) return@LaunchedEffect
            store.composeAsked = null
            press()
        }
        ComposerDemoHooks(model, focus)
        DisposableEffect(Unit) { onDispose { KeyboardFocus.composer = false } }
        LaunchedEffect(model.focused) { KeyboardFocus.composer = model.focused }
    } else {
        LaunchedEffect(store.sideChats.focusing) {
            if (store.sideChats.focusing != store.composerKey(scope)) return@LaunchedEffect
            store.sideChats.focusing = null
            press()
        }
    }

    CompositionLocalProvider(LocalSurface provides Surface.Background) {
        Box(modifier, contentAlignment = Alignment.BottomCenter) {
            Box(Modifier.widthIn(max = Theme.composerWidth).fillMaxWidth()) {
                // Behind the composer and its strip, so its open edge tucks under theirs.
                val menu = store.skillMenu?.takeIf { store.skillMenuScope == scope }
                if (menu != null) SkillMenuStrip(menu, Modifier.fillMaxWidth().hangingAbove())
                Column(Modifier.fillMaxWidth()) {
                    val thread = store.composerThread(scope)
                    val activity = store.composerActivity(scope)
                    val approval = activity.approvals.firstOrNull()
                    val interruption = thread?.interruption
                    val children = thread?.children
                    val waitingChild = children?.waiting?.firstOrNull()
                    val waitingText = children?.waitingText
                    val sideChat = thread?.takeIf { main }?.let { store.sideChatToShow(it) }
                    val group = store.selectedGroup
                    val answering = store.composerAnswering
                    CompositionLocalProvider(LocalUnderSkillMenu provides (menu != null)) {
                        when {
                            main && thread != null && thread.outOfReach ->
                                OfflineStrip(store.server(thread.serverID))
                            thread != null && approval != null -> WaitingStrip(approval, activity.approvals.size, Modifier.weight(1f, fill = false))
                            !main -> if (thread != null && !thread.outOfReach && activity.monitoring) MonitoringStrip(thread, scope)
                            thread != null && thread.moving != null -> MovingStrip(thread, thread.moving)
                            group != null && answering != null -> AnsweringStrip(answering, group.faces.filter { it.botID in answering.bots })
                            thread != null && thread.dialogs.isNotEmpty() -> DialogStrip(thread)
                            waitingChild != null && waitingText != null -> ChildrenStrip(waitingText, waitingChild, children.waiting.size)
                            thread != null && !thread.busy && !store.activity.busy && interruption != null -> InterruptionStrip(interruption)
                            thread != null && activity.monitoring -> MonitoringStrip(thread, scope)
                            thread != null && children?.runningText != null ->
                                AgentsStrip(children.runningText, children, stops = thread.waitsOnAgents && !store.activity.running)
                            sideChat != null -> SideChatStrip(sideChat)
                        }
                    }
                    ComposerBox(model, focus, press)
                }
            }
        }
    }
}

/** Runs `action` when `value` changes, not when it is first seen. */
@Composable
private fun <T> OnChange(value: T, action: () -> Unit) {
    val seen = remember { arrayOf<Any?>(value) }
    LaunchedEffect(value) {
        if (seen[0] == value) return@LaunchedEffect
        seen[0] = value
        action()
    }
}

/** Lies above the top of where it is placed, over what is there, and takes no room. */
private fun Modifier.hangingAbove(): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    layout(placeable.width, 0) { placeable.place(0, -placeable.height) }
}

@Composable
private fun ComposerBox(model: ComposerTextModel, focus: FocusRequester, press: () -> Unit) {
    val store = LocalStore.current
    val scope = model.scope
    val shape = RoundedCornerShape(ComposerView.radius)
    val dictation = store.dictation
    // A bot's chat keeps its text above its buttons, which name its model in full.
    val cramped = scope == ComposerScope.Main && store.selectedBot != null
    val collapsed = !model.focused && store.draft(scope).isEmpty() && store.attachments(scope).isEmpty() && dictation.pending(scope).isEmpty() && !cramped
    val listening = collapsed && dictation.phase(scope) != null
    val place = remember { ComposerPlace() }
    Column(
        Modifier
            .fillMaxWidth()
            .composerSurface(shape, ShadowSize.Md)
            .onGloballyPositioned { place.coordinates = it }
            .clickable(interactionSource = null, indication = null, onClick = press),
    ) {
        val thread = store.selectedThread?.takeIf { scope == ComposerScope.Main }
        if (thread != null) PutAwayBanner(thread)
        store.composerDraft(scope)?.from?.let { ContinuedThreadChip(it, Modifier.padding(start = 14.dp, end = 14.dp, top = 12.dp)) }
        if (store.attachments(scope).isNotEmpty()) Attachments(scope)
        CompositionLocalProvider(LocalComposerPlace provides place) {
            ComposerRows(
                collapsed,
                micRoom = if (dictation.available) ComposerMicButton.room else 0.dp,
                text = { ComposerTextField(model, placeholder(store, scope), focus, Modifier.alpha(if (listening) 0f else 1f)) },
                controls = { compactness -> ComposerTouchControls(compactness) },
            )
        }
    }
}

private fun placeholder(store: AppStore, scope: ComposerScope): String {
    val server = store.composerServer(scope) ?: return "Ask anything"
    val main = scope == ComposerScope.Main
    if (main && store.selectedThread?.isArchived == true) return "Message to bring it back"
    if (main && store.selectedThread?.section == ThreadSection.Snoozed) return "Message to wake it"
    if (server.state == Server.State.ClientOutdated) return "Update the app to reach ${server.shortName}"
    if (server.state == Server.State.ServerOutdated) return "Update ${server.shortName} to continue"
    if (server.state == Server.State.Off) return "${server.shortName} is off"
    if (server.state != Server.State.Connected) return "Waiting for ${server.shortName}"
    if (server.models.isEmpty() && server.known) return "Install Claude Code, Codex, Antigravity or OpenCode"
    if (store.asking(scope) != null) return "Type your own answer"
    if (store.composerActivity(scope).running && store.composerThread(scope) != null) return "Send a follow-up"
    if (main) store.selectedBot?.let { return "Message ${it.name}" }
    if (main) store.selectedGroup?.let { return "Message ${it.title}" }
    return if (main) "Ask anything" else "Ask on the side"
}

@Composable
private fun MonitoringStrip(thread: ThreadInfo, scope: ComposerScope) {
    val store = LocalStore.current
    var now by remember { mutableDoubleStateOf(Time.now()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(Time.untilNextSecond())
            now = Time.now()
        }
    }
    // The Agents tab lists the open thread's agents, not a side chat's.
    val children = thread.children.takeIf { scope == ComposerScope.Main }
    val agentsText = children?.runningText
    Row(Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top), verticalAlignment = Alignment.CenterVertically) {
        Icon(Symbol.Eye, ControlSize.Regular.symbol, Modifier.padding(start = ComposerStrip.inset + AgentsButton.lead, end = AgentsButton.symbolGap), color = Theme.colors.foreground)
        Text("Monitoring: ${Time.elapsed(thread.monitoringSince, now)}", style = ControlSize.Regular.font.copy(fontFeatureSettings = "tnum"), color = Theme.colors.foreground, maxLines = 1)
        if (children != null && agentsText != null) {
            // The button's own room before its symbol is the dot's on its other side.
            Box(Modifier.padding(start = AgentsButton.lead).size(3.dp).background(Theme.colors.mutedStrongerForeground, CircleShape))
            AgentsButton(agentsText, children, Modifier.weight(1f).padding(end = 8.dp))
        } else {
            Spacer(Modifier.weight(1f).widthIn(min = 8.dp))
        }
        val stops = if (agentsText == null) "Stop monitoring" else "Stop monitoring and its agents"
        // The shortcut stops the open thread, not a side chat.
        val help = if (scope == ComposerScope.Main) store.shortcuts.help(stops, "thread.stop") else stops
        ActionButton("Stop", help = help, variant = ButtonVariant.Ghost, margin = ComposerStrip.margin) { store.stop(scope) }
    }
}

/**
 * The agents the thread's agent started work: which, and once its turn is over, the way to stop them.
 * During the turn the composer's own Stop does.
 */
@Composable
private fun AgentsStrip(text: String, children: ThreadChildren, stops: Boolean) {
    val store = LocalStore.current
    Row(Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top), verticalAlignment = Alignment.CenterVertically) {
        AgentsButton(text, children, Modifier.weight(1f).padding(start = ComposerStrip.inset, end = 8.dp))
        if (stops) {
            ActionButton("Stop", help = store.shortcuts.help("Stop its agents", "thread.stop"), variant = ButtonVariant.Ghost, margin = ComposerStrip.margin) { store.stop() }
        }
    }
}

private object AgentsButton {
    /** The room between the agents button's side and its bot. */
    val lead = ControlSize.Regular.padding - ControlSize.Regular.symbolOutset
    /** The room between the monitoring strip's eye and bot and their words. */
    val symbolGap = 4.dp
}

/** The agents that work, as the way to the Agents tab. */
@Composable
private fun AgentsButton(text: String, children: ThreadChildren, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val button = @Composable { words: String ->
        ActionButton(
            words, icon = Symbol.Bot, help = text, variant = ButtonVariant.Ghost, gap = AgentsButton.symbolGap,
            tint = Theme.colors.process, margin = PaddingValues(vertical = ComposerStrip.inset),
        ) { store.rightPanel.open(PanelTab.Agents) }
    }
    // A narrow composer only counts them.
    FirstThatFits(modifier, { button("${children.running} working") }, { button("${children.running}") })
}

/** How far the archived or snoozed banner's round button stands from the composer's top and side. */
private val bannerButtonInset = 5.dp

/** Says the open thread is archived or snoozed, with the way back: a round button tucked into the composer's corner. */
@Composable
private fun PutAwayBanner(thread: ThreadInfo) {
    val store = LocalStore.current
    val until = thread.snoozedUntil
    val (title, action, perform) = when {
        thread.isArchived -> Triple("Archived", "Unarchive") { store.setArchived(listOf(thread.id), false) }
        thread.section == ThreadSection.Snoozed && until != null -> Triple("Snoozed until ${Time.stamp(until)}", "Wake") { store.wake(listOf(thread.id)) }
        else -> return
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = bannerButtonInset, top = bannerButtonInset),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        thread.section.symbol?.let { Icon(it, iconSize(text = TextSize.Xs), color = Theme.colors.foreground) }
        Text(title, size = TextSize.Xs, weight = FontWeight.Medium, color = Theme.colors.foreground)
        Spacer(Modifier.weight(1f))
        ActionButton(action, variant = ButtonVariant.Link, round = true, onClick = perform)
    }
}

/** Above the composer of a thread while one of its side chats waits, works or monitors, and its tab isn't the one shown: which, and the way to it. */
@Composable
private fun SideChatStrip(sideChat: ThreadInfo) {
    val store = LocalStore.current
    val palette = Theme.colors
    val (does, tint) = when {
        sideChat.needsApproval -> "needs you" to palette.warning
        sideChat.running -> "working" to palette.process
        else -> "monitoring" to palette.foreground
    }
    val title = store.sideChats.title(sideChat.id)
    Row(Modifier.fillMaxWidth().composerStrip(ComposerStrip.Edge.Top), verticalAlignment = Alignment.CenterVertically) {
        Icon(Symbol.MessagesSquare, iconSize(text = TextSize.Xs), Modifier.padding(start = 14.dp, end = 7.dp), color = tint)
        Text(
            "Side chat $does: $title", Modifier.weight(1f).padding(end = 8.dp),
            size = TextSize.Xs, weight = FontWeight.Medium, color = tint, maxLines = 1,
        )
        ActionButton("Open", help = "Open $title", variant = ButtonVariant.Ghost, margin = ComposerStrip.margin) { store.openSideChat(sideChat.id) }
    }
}

@Composable
private fun Attachments(scope: ComposerScope) {
    val store = LocalStore.current
    val attached = store.attachments(scope)
    val pictured = attached.filter { it.pictured }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 14.dp, end = 14.dp, top = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        for (attachment in pictured) {
            AttachmentTile(attachment) {
                val viewable = pictured.filter { it.viewed != null }
                val index = viewable.indexOf(attachment)
                if (index >= 0) store.view(viewable.mapNotNull { it.viewed }, index)
            }
        }
        for (attachment in attached.filter { !it.pictured }) AttachmentFileTile(attachment)
    }
}

/**
 * Stops the turn that runs, and sends what is written: into that turn, or queued behind it, as the settings say. A
 * long press sends it the other way.
 * While the client tries to reach the server neither works, and the last of them waits for it, sending signals.
 */
@Composable
fun ComposerSendButtons() {
    val store = LocalStore.current
    val scope = LocalComposerScope.current
    val running = store.composerActivity(scope).running && store.composerThread(scope) != null
    val sends = !running || store.hasMessage(scope)
    val server = store.composerServer(scope)
    val state = server?.state
    val connecting = state == Server.State.Connecting || state == Server.State.Disconnected
    val off = state == Server.State.Off
    val dictating = store.dictation.phase(scope)
    val held = store.dictation.hold.takeIf { dictating != null }
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (running && dictating == null) {
            val waits = connecting && !sends
            ActionButton(
                "", picture = { StopMark() }, help = "Stop", variant = if (waits) ButtonVariant.Waiting else ButtonVariant.Danger, round = true,
                margin = ComposerView.margin(leading = ComposerView.sendGap, trailing = if (sends) ComposerView.sendGap else ComposerView.edge), disabled = state != Server.State.Connected,
                signals = waits,
            ) { store.stop(scope) }
        }
        if (sends || dictating != null) {
            Disabled(if (dictating != null) dictating != DictationModel.Phase.Recording || (held ?: DictationModel.Hold.Send) != DictationModel.Hold.Send else !store.canSend(scope)) {
                ActionButton(
                    icon = Symbol.ArrowUp, help = if (off) "${server?.shortName ?: "The server"} is off" else "Send",
                    variant = when {
                        connecting -> ButtonVariant.Waiting
                        held == DictationModel.Hold.Send -> ButtonVariant.Stop
                        else -> ButtonVariant.Primary
                    },
                    symbolSize = IconSize.Md, round = true, margin = ComposerView.margin(leading = ComposerView.sendGap, trailing = ComposerView.edge), signals = connecting,
                    menu = if (dictating != null) null else fun MenuBuilder.() {
                        if (running && store.composerThread(scope)?.pick?.switchesTo == null) sendsOtherWay(store, scope)
                        val thread = store.selectedThread
                        if (scope == ComposerScope.Main && thread != null && store.canHaveSideChats(thread)) {
                            item("Send as Side Chat", Symbol.MessagesSquare) { store.sendAsSideChat() }
                        }
                    },
                ) { if (dictating == null) store.send(scope) else store.dictation.stop(send = true) }
            }
        }
    }
}

/** Sends what is written once the other way: queued when the settings steer, steering when they queue. */
private fun MenuBuilder.sendsOtherWay(store: AppStore, scope: ComposerScope) {
    val steers = store.steers
    item(if (steers) "Queue" else "Steer", if (steers) Symbol.Clock else Symbol.Zap) { store.send(scope, alternate = true) }
}

/** The square the button that stops shows. */
@Composable
fun StopMark() {
    Box(Modifier.size(scaled(11f).dp).background(LocalForeground.current, RoundedCornerShape(scaled(2.5f).dp)))
}
