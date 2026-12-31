package app.motile.panel

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.composer.ComposerOver
import app.motile.composer.ComposerView
import app.motile.core.ComposerScope
import app.motile.core.LocalComposerScope
import app.motile.core.ThreadInfo
import app.motile.core.Time
import app.motile.layout.keyboard
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.sidebar.lineHeight
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.iconSize
import app.motile.transcript.TranscriptView
import app.motile.transcript.fadesBehindComposer
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.HighlightButton
import app.motile.ui.Icon
import app.motile.ui.Text
import app.motile.ui.beside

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
    DisposableEffect(id) {
        sideChats.show(id)
        onDispose { sideChats.hide(id) }
    }
    val below = WindowInsets.keyboard.union(WindowInsets.navigationBars).only(WindowInsetsSides.Bottom)
    val previous = if (thread == null && sideChats.transcript.pending.isEmpty()) store.sideChatsOf(parent.id) else emptyList()
    Column(Modifier.fillMaxSize()) {
        SideChatBar(id, parent, thread)
        ComposerOver(
            composer = {
                CompositionLocalProvider(LocalComposerScope provides ComposerScope.SideChat(id)) {
                    // The composer's height counts the keyboard or the navigation bar under it, so what is behind leaves room for both.
                    ComposerView(
                        Modifier
                            .fillMaxWidth()
                            .windowInsetsPadding(below)
                            .padding(start = Theme.panelComposerPadding, end = Theme.panelComposerPadding, top = TranscriptView.overlayGap, bottom = Theme.panelComposerPadding),
                    )
                }
            },
            Modifier.weight(1f).fillMaxWidth(),
        ) { composerHeight ->
            val bottom = composerHeight + TranscriptView.composerGap - TranscriptView.overlayGap
            if (previous.isEmpty()) {
                TranscriptView(sideChats.transcript, Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = bottom), contextFrom = parent.title, inPanel = true)
            } else {
                PreviousSideChats(previous, id, bottom)
            }
        }
    }
}

/** The side chat's title, and once it has started, the way to point the thread's next message at it, to open it as a thread and to delete it. */
@Composable
private fun SideChatBar(id: String, parent: ThreadInfo, thread: ThreadInfo?) {
    val store = LocalStore.current
    val panel = store.rightPanel
    PanelBar(leadsWithButton = thread != null) {
        if (thread != null) ActionButton(icon = Symbol.ArrowLeft, help = "All side chats") { store.sideChats.showAll(id) }
        val title = if (thread == null) "New Side Chat" else store.sideChats.title(id)
        Text(title, Modifier.weight(1f), size = TextSize.Sm, weight = FontWeight.Medium, color = LocalPalette.current.foreground, maxLines = 1)
        if (thread == null) return@PanelBar
        Row(verticalAlignment = Alignment.CenterVertically) {
            ActionButton(
                "Add to Chat", Symbol.SquarePlus, help = "Point the thread's next message at this side chat", variant = ButtonVariant.Ghost,
                margin = beside(end = panelBarGap),
            ) {
                store.sideChats.addToChat(id, parent.id) {
                    if (panel.isMaximized) panel.toggleMaximized()
                    if (Platform.panelCoversThread) panel.isOpen = false
                    store.focusComposer()
                }
            }
            ActionButton(icon = Symbol.SquareArrowOutUpRight, help = "Open as a thread", margin = beside(end = panelBarGap)) { store.openSideChatAsThread(id) }
            ActionButton(icon = Symbol.Trash2, help = "Delete the side chat") { store.deleteSideChat(id) }
        }
    }
}

/** As tall as the sidebar's rows, without the margin around the highlight. */
private val sideChatRowHeight = lineHeight - panelRowMargin.calculateTopPadding() - panelRowMargin.calculateBottomPadding()

/** The thread's side chats, the newest first, over the composer of a new one, `draft`. A tap shows one in the tab in its place. */
@Composable
private fun PreviousSideChats(sideChats: List<ThreadInfo>, draft: String, bottom: Dp) {
    LazyColumn(
        Modifier.fillMaxSize().fadesBehindComposer(TranscriptView.bottomFade(bottom)),
        contentPadding = PaddingValues(
            start = 8.dp, end = 8.dp,
            top = 8.dp - panelRowMargin.calculateTopPadding(),
            bottom = bottom,
        ),
    ) {
        item(key = "header") {
            Text(
                "Previous Side Chats", Modifier.fillMaxWidth().padding(panelRowMargin).height(sideChatRowHeight).padding(horizontal = 10.dp).wrapContentHeight(),
                size = TextSize.Xs, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground, maxLines = 1,
            )
        }
        items(sideChats, key = { it.id }) { SideChatRow(it, draft) }
    }
}

/** A side chat of the thread: its title, and whether it waits, works, monitors or has a reply not seen yet, or else when it last changed. */
@Composable
private fun SideChatRow(thread: ThreadInfo, draft: String) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    HighlightButton(onClick = { store.sideChats.switch(draft, thread.id) }, modifier = Modifier.fillMaxWidth(), inset = panelRowMargin) {
        Row(
            Modifier.fillMaxWidth().padding(panelRowMargin).height(sideChatRowHeight).padding(horizontal = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Symbol.MessagesSquare, iconSize(text = TextSize.Md), color = palette.mutedForeground)
            Text(store.sideChats.title(thread.id), Modifier.weight(1f), size = TextSize.Sm, color = palette.foreground, maxLines = 1)
            val (word, color) = when {
                thread.needsApproval -> "Waiting" to palette.warning
                thread.running -> "Working" to palette.process
                thread.monitoring -> "Monitoring" to palette.foreground
                thread.unread -> "Finished" to palette.success
                else -> null to palette.mutedStrongerForeground
            }
            Text(word ?: Time.ago(thread.updatedAt), size = TextSize.Xs, weight = if (word == null) FontWeight.Normal else FontWeight.Medium, color = color, maxLines = 1)
        }
    }
}

/** The dot on a side chat's tab that finished a turn while another tab showed. */
@Composable
internal fun UnreadDot() {
    Box(Modifier.size(6.dp).background(LocalPalette.current.success, CircleShape))
}
