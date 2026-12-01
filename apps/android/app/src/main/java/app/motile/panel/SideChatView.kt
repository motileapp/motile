package app.motile.panel

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.composer.ComposerView
import app.motile.core.ComposerScope
import app.motile.core.LocalComposerScope
import app.motile.core.ThreadInfo
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.transcript.TranscriptView
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.beside

/** How far the side chat's composer keeps from the panel's sides and bottom. */
private val composerInset = 8.dp

/**
 * A side chat of the open thread: its title and what can be done with it, its transcript, and its
 * composer over the transcript's end. One not sent yet is a draft, which its first message starts.
 */
@Composable
fun SideChatSurface(id: String) {
    val store = LocalStore.current
    val sideChats = store.sideChats
    val parent = store.selectedThread ?: return PanelMessage("Open its thread to see this side chat.")
    val thread = store.anyThread(id)
    val density = LocalDensity.current
    var composerHeight by remember { mutableStateOf(120.dp) }
    DisposableEffect(id) {
        sideChats.show(id)
        onDispose { sideChats.hide(id) }
    }
    Column(Modifier.fillMaxSize()) {
        SideChatBar(id, parent, thread)
        Box(Modifier.weight(1f).fillMaxWidth().imePadding()) {
            val bottom = composerHeight + TranscriptView.composerGap - TranscriptView.overlayGap
            if (thread == null && sideChats.transcript.isEmpty) {
                Intro(parent, Modifier.padding(bottom = composerHeight))
            } else {
                TranscriptView(sideChats.transcript, Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = bottom))
            }
            CompositionLocalProvider(LocalComposerScope provides ComposerScope.SideChat(id)) {
                ComposerView(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .onSizeChanged { composerHeight = with(density) { it.height.toDp() } }
                        .padding(start = composerInset, end = composerInset, top = TranscriptView.overlayGap, bottom = composerInset),
                )
            }
        }
    }
}

/** What a side chat that waits for its first message says over its composer. */
@Composable
private fun Intro(parent: ThreadInfo, modifier: Modifier) {
    val palette = LocalPalette.current
    Column(
        modifier.fillMaxSize().padding(panelEmptyPadding),
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(Symbol.MessageSquareText, IconSize.Lg, color = palette.mutedForeground)
        Text(
            "Ask about “${parent.title}” without adding to it. It goes on while you do.", size = TextSize.Xs, color = palette.mutedForeground,
            align = TextAlign.Center,
        )
    }
}

/** The side chat's title, and once it has started, the way to point the thread's next message at it, to open it as a thread and to delete it. */
@Composable
private fun SideChatBar(id: String, parent: ThreadInfo, thread: ThreadInfo?) {
    val store = LocalStore.current
    val panel = store.rightPanel
    PanelBar {
        Text(store.sideChats.title(id), Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = LocalPalette.current.foreground, maxLines = 1)
        if (thread == null) return@PanelBar
        Row(verticalAlignment = Alignment.CenterVertically) {
            ActionButton(
                "Add to chat", Symbol.SquarePlus, help = "Point the thread's next message at this side chat", variant = ButtonVariant.Ghost,
                margin = beside(end = panelBarGap),
            ) {
                store.sideChats.addToChat(id, parent.id)
                if (panel.isMaximized) panel.toggleMaximized()
                if (Platform.panelCoversThread) panel.isOpen = false
                store.focusComposer()
            }
            ActionButton(icon = Symbol.SquareArrowOutUpRight, help = "Open as a thread", margin = beside(end = panelBarGap)) { store.openSideChatAsThread(id) }
            ActionButton(icon = Symbol.Trash2, help = "Delete the side chat") { store.deleteSideChat(id) }
        }
    }
}

/** Over the thread's side chats in the agents tab. */
@Composable
internal fun SideChatsHeader() {
    Text(
        "Side chats", Modifier.fillMaxWidth().padding(panelRowMargin).height(ControlSize.Regular.height).padding(horizontal = 10.dp).wrapContentHeight(),
        size = TextSize.Xs, weight = FontWeight.SemiBold, color = LocalPalette.current.foreground, maxLines = 1,
    )
}

/** A side chat of the thread, which a tap opens in its tab: its title, and whether it waits, works or has a reply not seen yet. */
@Composable
internal fun SideChatRow(thread: ThreadInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    HighlightButton(
        onClick = { store.openSideChat(thread.id) }, modifier = Modifier.fillMaxWidth(), inset = panelRowMargin,
        selected = store.sideChats.transcript.threadID == thread.id,
    ) {
        Row(
            Modifier.fillMaxWidth().padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Symbol.MessageSquareText, iconSize(text = TextSize.Md), color = palette.mutedForeground)
            Text(store.sideChats.title(thread.id), Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
            val state = when {
                thread.needsApproval -> "Waiting" to palette.warning
                thread.busy -> "Working" to palette.process
                thread.unread -> "Finished" to palette.success
                else -> null
            }
            state?.let { (word, color) -> Text(word, size = TextSize.Xs, weight = FontWeight.Medium, color = color, maxLines = 1) }
        }
    }
}

/** The dot on a side chat's tab that finished a turn while another tab showed. */
@Composable
internal fun UnreadDot() {
    Box(Modifier.size(6.dp).background(LocalPalette.current.success, CircleShape))
}
