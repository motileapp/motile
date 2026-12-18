package app.motile.bot

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.zIndex
import app.motile.LocalStore
import app.motile.core.BotInfo
import app.motile.core.GroupInfo
import app.motile.core.botServers
import app.motile.core.createGroup
import app.motile.core.groupServers
import app.motile.core.groupableBots
import app.motile.core.namesTitle
import app.motile.core.updateGroup
import app.motile.platform.Symbol
import app.motile.settings.RowText
import app.motile.settings.SettingsBottomButton
import app.motile.settings.SettingsScreen
import app.motile.settings.SettingsButton
import app.motile.settings.SettingsField
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPicker
import app.motile.settings.SettingsPressRow
import app.motile.settings.SettingsRow
import app.motile.settings.SettingsToggle
import app.motile.settings.tileGap
import app.motile.settings.tileShape
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.ui.BotFace
import app.motile.ui.Icon
import app.motile.ui.symbol
import app.motile.ui.Text
import androidx.compose.foundation.layout.Box
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import app.motile.ui.PickMark

private const val REORDER_CAPTION = "They answer in this order. Drag to reorder, or @mention who should answer."
private const val TITLE_CAPTION = "Left empty, it is the members' names."

/**
 * The bots of a server to pick a group chat's members from, each a tile of its own. The picked
 * ones answer in the order they stand in, which their grips drag. A tap only picks.
 */
@Composable
fun GroupMemberPicker(bots: List<BotInfo>, picked: List<String>, onPick: (List<String>) -> Unit) {
    var order by remember { mutableStateOf(emptyList<String>()) }
    val start = order.ifEmpty { picked + bots.map { it.id }.filter { it !in picked } }
    val ids = start.filter { id -> bots.any { it.id == id } } + bots.map { it.id }.filter { it !in start }
    val rows = ids.mapNotNull { id -> bots.firstOrNull { it.id == id } }
    var dragging by remember { mutableStateOf<String?>(null) }
    var offset by remember { mutableFloatStateOf(0f) }
    var rowHeight by remember { mutableFloatStateOf(1f) }
    val current by rememberUpdatedState(ids)
    val currentPicked by rememberUpdatedState(picked)
    fun arrange(moved: List<String>) {
        order = moved
        onPick(moved.filter { it in currentPicked })
    }
    fun toggle(bot: BotInfo) {
        if (order.isEmpty()) order = ids
        if (bot.id in picked) onPick(picked - bot.id) else onPick(ids.filter { it in picked || it == bot.id })
    }
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(tileGap)) {
        rows.forEachIndexed { index, bot ->
            val shape = tileShape(first = index == 0, last = index == rows.lastIndex)
            val lifted = dragging == bot.id
            val answers = picked.indexOf(bot.id).takeIf { it >= 0 }
            Box(
                Modifier
                    .fillMaxWidth()
                    .zIndex(if (lifted) 1f else 0f)
                    .graphicsLayer { translationY = if (lifted) offset else 0f }
                    .onSizeChanged { rowHeight = it.height.toFloat() }
                    .clip(shape)
                    .background(if (lifted) Surface.Card.color(Surface.Layer.RowSelected) else Surface.Card.color, shape),
            ) {
                CompositionLocalProvider(LocalSurface provides Surface.Card, LocalForeground provides palette.foreground) {
                    SettingsPressRow({ toggle(bot) }, Modifier.semantics { selected = answers != null }) {
                        PickMark(answers != null, multiple = true)
                        BotFace(bot, IconSize.Xl)
                        Column(Modifier.weight(1f)) {
                            Text(bot.name, size = TextSize.Md, weight = FontWeight.Medium, maxLines = 1)
                            if (bot.description.isNotEmpty()) Text(bot.description, size = TextSize.Xs, color = palette.mutedForeground, maxLines = 1)
                        }
                        if (answers == null) return@SettingsPressRow
                        Box(
                            Modifier
                                .size(IconSize.Xxl.side.dp)
                                .semantics { contentDescription = "Drag to reorder" }
                                .pointerInput(bot.id) {
                                    detectDragGestures(
                                        onDragStart = {
                                            if (order.isEmpty()) order = current
                                            dragging = bot.id
                                            offset = 0f
                                        },
                                        onDragEnd = {
                                            dragging = null
                                            offset = 0f
                                        },
                                        onDragCancel = {
                                            dragging = null
                                            offset = 0f
                                        },
                                    ) { change, drag ->
                                        change.consume()
                                        offset += drag.y
                                        val step = rowHeight + tileGap.toPx()
                                        val moves = (offset / step).roundToInt()
                                        if (moves == 0) return@detectDragGestures
                                        val from = current.indexOf(bot.id)
                                        val to = (from + moves).coerceIn(0, current.lastIndex)
                                        if (to == from) return@detectDragGestures
                                        arrange(current.toMutableList().apply { add(to, removeAt(from)) })
                                        offset -= (to - from) * step
                                    }
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Symbol.GripVertical, IconSize.Md, color = palette.mutedForeground)
                        }
                    }
                }
            }
        }
    }
}

/** The New Group Chat picker: the server, where there is a choice, and two bots of it or more. */
@Composable
fun NewGroupSheet() {
    val store = LocalStore.current
    val new = store.newGroup ?: return
    val bots = store.groupableBots(new.serverID)
    val servers = store.groupServers
    SettingsScreen("New Group Chat") {
        Column(Modifier.fillMaxSize()) {
            SettingsList(Modifier.weight(1f), fadesEdges = true) {
                group(header = "Name") {
                    row {
                        SettingsField(store.namesTitle(new.members).ifEmpty { "Optional" }, new.title, { title -> store.newGroup = store.newGroup?.copy(title = title) })
                    }
                }
                if (servers.size > 1) {
                    group {
                        row {
                            SettingsPicker("Server", servers.map { it.shortName to it.id }, new.serverID ?: "", symbol = servers::symbol) { id ->
                                if (id != new.serverID) store.newGroup = store.newGroup?.copy(serverID = id, members = emptyList())
                            }
                        }
                    }
                }
                if (bots.size < 2) {
                    group(header = "Members") {
                        row { SettingsRow { RowText("A group chat needs two bots of one server. Make another bot first.", color = LocalPalette.current.mutedForeground) } }
                    }
                } else {
                    group(header = "Members", footer = REORDER_CAPTION, bare = true) {
                        row { GroupMemberPicker(bots, new.members) { store.newGroup = store.newGroup?.copy(members = it) } }
                    }
                }
            }
            SettingsBottomButton("Create Group Chat", pending = new.creating, disabled = new.members.size < 2) { store.createGroup() }
        }
    }
}

/** What the settings change of a group chat, kept until they are saved. */
data class GroupSettingsDraft(val title: String, val members: List<String>, val muted: Boolean) {
    /** What `update_group` is sent: only what changed since the settings opened. */
    fun change(old: GroupSettingsDraft): Map<String, Any?> = buildMap {
        val title = title.trim()
        if (title != old.title) put("title", title)
        if (members != old.members && members.size >= 2) put("members", members)
        if (muted != old.muted) put("muted", muted)
    }

    companion object {
        fun of(group: GroupInfo) = GroupSettingsDraft(if (group.titled) group.title else "", group.members, group.muted)
    }
}

/** A group chat's settings: its name, its members and whether it alerts. */
@Composable
fun GroupSettingsSheet(group: GroupInfo) {
    val store = LocalStore.current
    val bots = store.groupableBots(group.serverID)
    val opened = remember(group.id) { GroupSettingsDraft.of(group) }
    var draft by remember(group.id) { mutableStateOf(opened) }
    val enough = draft.members.size >= 2
    val namesTitle = store.namesTitle(draft.members)
    SettingsScreen("Group Chat Settings") {
        Column(Modifier.fillMaxSize()) {
            SettingsList(Modifier.weight(1f), fadesEdges = true) {
                group(header = "Name", footer = TITLE_CAPTION) {
                    row { SettingsField(namesTitle, draft.title, { draft = draft.copy(title = it) }) }
                }
                group(header = "Members", footer = REORDER_CAPTION, bare = true) {
                    row { GroupMemberPicker(bots, draft.members) { draft = draft.copy(members = it) } }
                }
                group(footer = "No alerts or notifications from it. Its bots still answer in it.") {
                    row { SettingsToggle("Mute", draft.muted) { draft = draft.copy(muted = it) } }
                }
                group {
                    row {
                        SettingsButton("Delete Group Chat", destructive = true) {
                            store.editingGroupID = null
                            store.deletingGroup = group
                        }
                    }
                }
            }
            SettingsBottomButton("Save", disabled = draft.change(opened).isEmpty() || !enough) {
                store.updateGroup(group, draft.change(opened))
                store.editingGroupID = null
            }
        }
    }
}

