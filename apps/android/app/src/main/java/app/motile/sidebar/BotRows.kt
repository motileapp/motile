package app.motile.sidebar

import androidx.compose.foundation.background
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.BotInfo
import app.motile.core.GroupInfo
import app.motile.core.Selection
import app.motile.core.ThreadInfo
import app.motile.core.Time
import app.motile.core.wake
import app.motile.platform.Symbol
import app.motile.platform.scaled
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalForeground
import app.motile.theme.Radius
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.BotFace
import app.motile.ui.GroupFaces
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.KeyCaps
import app.motile.ui.Text
import app.motile.ui.rowText

/** What a bot's or a group chat's row shows besides its face: its name, what it says last, and what it is up to. */
private class ChatCard(
    val chatID: String,
    val title: String,
    val line: String,
    val needsYou: Boolean,
    val deleting: Boolean,
    val chat: ThreadInfo,
    val muted: Boolean,
    val unread: Boolean,
    val lastAt: Double?,
)

private val BotInfo.card get() = ChatCard(chatID, name, preview.ifEmpty { "Bot" }, needsYou, deleting, chat, muted, unread, lastAt)

private val GroupInfo.card get() = ChatCard(chatID, title, line, needsYou, false, chat, muted, unread, lastAt)

/** An awake bot among the active threads: its face beside both lines, its name and what it is up to on the first, what it said last on the second. */
@Composable
fun BotRow(
    bot: BotInfo, selected: Boolean, modifier: Modifier = Modifier, jump: String? = null, lift: Lift? = null, onLongClick: (() -> Unit)? = null,
    contentModifier: Modifier = Modifier, open: (Selection) -> Unit,
) = ChatRow(bot.card, selected, modifier, jump, lift, onLongClick, contentModifier, open) { BotFace(bot, IconSize.Xxl, moving = true) }

/** An awake group chat among the active threads: its members' faces, its title and who said what last. */
@Composable
fun GroupRow(
    group: GroupInfo, selected: Boolean, modifier: Modifier = Modifier, jump: String? = null, lift: Lift? = null, onLongClick: (() -> Unit)? = null,
    contentModifier: Modifier = Modifier, open: (Selection) -> Unit,
) = ChatRow(group.card, selected, modifier, jump, lift, onLongClick, contentModifier, open) { GroupFaces(group.faces, IconSize.Xxl) }

/** How far each of an awake chat's lines moves toward the other, from where a thread's row has them. */
private val CHAT_LINE_TUCK = 1.dp

@Composable
private fun ChatRow(
    card: ChatCard, selected: Boolean, modifier: Modifier, jump: String?, lift: Lift?, onLongClick: (() -> Unit)?, contentModifier: Modifier,
    open: (Selection) -> Unit, face: @Composable () -> Unit,
) {
    val palette = Theme.colors
    HighlightButton(
        onClick = { open(Selection.Thread(card.chatID)) }, modifier = modifier, radius = Radius.md, selected = selected, lift = lift,
        inset = rowMargin, opaque = true, onLongClick = onLongClick,
    ) {
        Row(
            contentModifier
                .fillMaxWidth()
                .padding(rowMargin)
                .padding(start = ThreadRow.sidePadding, end = ThreadRow.sidePadding, top = ThreadRow.topPadding, bottom = ThreadRow.bottomPadding),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            face()
            Column(Modifier.weight(1f)) {
                Row(Modifier.height(scaled(22f).dp).offset(y = CHAT_LINE_TUCK), verticalAlignment = Alignment.CenterVertically) {
                    Text(card.title, Modifier.weight(1f).padding(end = 6.dp), size = TextSize.Sm, weight = FontWeight.Medium, maxLines = 1, color = rowText())
                    CompositionLocalProvider(LocalForeground provides palette.mutedForeground) {
                        if (jump != null) KeyCaps(listOf(jump)) else ChatStatus(card)
                    }
                }
                Row(Modifier.height(scaled(18f).dp).offset(y = -CHAT_LINE_TUCK), verticalAlignment = Alignment.CenterVertically) {
                    Text(card.line, size = TextSize.Xs, color = if (card.unread) rowText() else palette.mutedStrongerForeground, maxLines = 1)
                }
            }
        }
    }
}

/** A bot that works or sleeps: one quiet line with its face, its name and the routine it runs, and how long it has been working or asleep. */
@Composable
fun SlimBotRow(
    bot: BotInfo, selected: Boolean, modifier: Modifier = Modifier, jump: String? = null, lift: Lift? = null, onLongClick: (() -> Unit)? = null,
    contentModifier: Modifier = Modifier, open: (Selection) -> Unit,
) {
    val store = LocalStore.current
    val detail = bot.working?.takeIf { !bot.isAsleep }
    SlimChatRow(
        bot.card, detail, bot.isAsleep && !bot.deleting, bot.asleepAt ?: bot.createdAt, { store.wake(bot) }, selected, modifier, jump, lift,
        onLongClick, contentModifier, open,
    ) { BotFace(bot, IconSize.Md, moving = true) }
}

/** A group chat that works or sleeps: one quiet line with its faces, its title and who answers. */
@Composable
fun SlimGroupRow(
    group: GroupInfo, selected: Boolean, modifier: Modifier = Modifier, jump: String? = null, lift: Lift? = null, onLongClick: (() -> Unit)? = null,
    contentModifier: Modifier = Modifier, open: (Selection) -> Unit,
) {
    val store = LocalStore.current
    val detail = group.speakingName?.takeIf { !group.isAsleep }
    SlimChatRow(
        group.card, detail, group.isAsleep, group.asleepAt ?: group.createdAt, { store.wake(group) }, selected, modifier, jump, lift,
        onLongClick, contentModifier, open,
    ) { GroupFaces(group.faces, IconSize.Md) }
}

@Composable
private fun SlimChatRow(
    card: ChatCard, detail: String?, asleep: Boolean, since: Double, wake: () -> Unit, selected: Boolean, modifier: Modifier, jump: String?,
    lift: Lift?, onLongClick: (() -> Unit)?, contentModifier: Modifier, open: (Selection) -> Unit, face: @Composable () -> Unit,
) {
    val palette = Theme.colors
    val hover = remember { MutableInteractionSource() }
    val hovering by hover.collectIsHoveredAsState()
    HighlightButton(
        onClick = { open(Selection.Thread(card.chatID)) }, modifier = modifier.hoverable(hover), radius = Radius.md, selected = selected,
        lift = lift, inset = rowMargin, hovered = hovering, opaque = true, onLongClick = onLongClick, contentAlignment = Alignment.CenterStart,
    ) {
        Row(contentModifier.fillMaxWidth().padding(rowMargin).padding(horizontal = sidebarRowPadding), verticalAlignment = Alignment.CenterVertically) {
            face()
            Row(Modifier.weight(1f).padding(start = 7.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    card.title, Modifier.weight(1f, fill = false),
                    size = TextSize.Sm, weight = if (asleep) FontWeight.Normal else FontWeight.Medium, maxLines = 1, color = rowText(),
                )
                detail?.let { Text(" · $it", size = TextSize.Sm, maxLines = 1, color = palette.mutedStrongerForeground) }
            }
            if (jump != null) {
                CompositionLocalProvider(LocalForeground provides palette.mutedForeground) { KeyCaps(listOf(jump)) }
            } else if (asleep) {
                Text(Time.ago(since, AgoClock.now), Modifier.alpha(if (hovering) 0f else 1f), size = TextSize.Xs, color = palette.mutedStrongerForeground)
            } else {
                ChatStatus(card)
            }
        }
        if (hovering && asleep && jump == null) {
            OnRowSurface(Modifier.align(Alignment.CenterEnd).padding(end = sidebarRowInset + ControlSize.insetMargin)) {
                ActionButton(icon = Symbol.Undo2, help = "Wake", size = ControlSize.Inset, onClick = wake)
            }
        }
    }
}

/** What a bot or a group chat is up to: it needs the user, works, was stopped, or else how long ago it last said something, with a dot while that is unread. */
@Composable
private fun ChatStatus(card: ChatCard) {
    val palette = Theme.colors
    when {
        card.needsYou && !card.deleting -> StatusLabel("Needs you", palette.warning) { Icon(Symbol.Hand, statusSymbol) }
        card.deleting || card.chat.working || card.chat.monitoring || card.chat.interruption != null -> ThreadStatus(card.chat)
        else -> CompositionLocalProvider(LocalForeground provides palette.mutedStrongerForeground) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                if (card.muted) Icon(Symbol.BellOff, statusSymbol, Modifier.semantics { contentDescription = "Muted" })
                if (card.unread) androidx.compose.foundation.layout.Box(Modifier.size(6.dp).background(palette.success, CircleShape))
                card.lastAt?.let { Text(Time.ago(it, AgoClock.now), size = TextSize.Xs, color = palette.mutedStrongerForeground) }
            }
        }
    }
}

/** What a bot is up to, as its row says it. */
@Composable
fun BotStatus(bot: BotInfo) = ChatStatus(bot.card)

/** What a group chat is up to, as its row says it. */
@Composable
fun GroupStatus(group: GroupInfo) = ChatStatus(group.card)
