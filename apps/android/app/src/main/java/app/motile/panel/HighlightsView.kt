package app.motile.panel

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.ThreadHighlight
import app.motile.core.ThreadHighlights
import app.motile.core.Time
import app.motile.core.listHighlights
import app.motile.core.remove
import app.motile.core.reply
import app.motile.core.showInChat
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.ui.AccountPicture
import app.motile.ui.AgentIcon
import app.motile.ui.BotFace
import app.motile.ui.ContextMenuArea
import app.motile.ui.HoverHighlight
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.theme.symbolSide

private const val EXCERPT_LINES = 5
private const val NO_HIGHLIGHTS = "Select words in the chat to highlight them, or ask the agent to highlight what matters."

/** The thread's highlights, the latest first. A tap shows one in the chat. */
@Composable
fun HighlightsSurface(threadID: String?) {
    if (threadID == null) {
        return Column(Modifier.fillMaxSize()) {
            PanelTitleBar("0 highlights")
            PanelMessage(NO_HIGHLIGHTS)
        }
    }
    key(threadID) { HighlightList(LocalStore.current.threadHighlights[threadID], threadID) }
}

@Composable
private fun HighlightList(kept: ThreadHighlights?, threadID: String) {
    val store = LocalStore.current
    val list = rememberLazyListState()
    val wanted by remember {
        derivedStateOf { ThreadHighlights.wanted(list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) }
    }
    LaunchedEffect(wanted) { store.listHighlights(threadID, wanted) }
    val highlights = kept?.highlights.orEmpty()
    // The list would stay on the one that was the latest, with the new one out of sight above it.
    DisposableEffect(highlights.firstOrNull()?.id) {
        if (list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset == 0) list.requestScrollToItem(0)
        onDispose {}
    }
    val total = kept?.total ?: 0
    Column(Modifier.fillMaxSize()) {
        PanelTitleBar(
            when {
                total == 0 && kept?.loaded != true -> "Highlights"
                total == 1 -> "1 highlight"
                else -> "$total highlights"
            },
        )
        if (highlights.isEmpty()) {
            val error = kept?.error
            when {
                error != null -> PanelMessage(error, failed = true)
                kept?.loaded == true -> PanelMessage(NO_HIGHLIGHTS)
                else -> PanelLoading()
            }
            return@Column
        }
        LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(start = 6.dp, end = 6.dp, top = 6.dp, bottom = panelEndRoom)) {
            items(highlights, key = { it.id }) { HighlightRow(it, threadID) }
            if (highlights.size < total) {
                item(key = "loading") {
                    Box(Modifier.fillMaxWidth().padding(top = panelEndRoom), contentAlignment = Alignment.Center) {
                        Spinner(ControlSize.Large.symbol, color = LocalPalette.current.mutedStrongerForeground)
                    }
                }
            }
        }
    }
}

@Composable
private fun HighlightRow(highlight: ThreadHighlight, threadID: String) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val hovering by interaction.collectIsHoveredAsState()
    ContextMenuArea(
        items = {
            item("Show in Chat", Symbol.MessageSquareText) { store.showInChat(highlight, threadID) }
            item("Reply", Symbol.Reply) { store.reply(highlight, threadID) }
            item("Copy", Symbol.Copy) { Platform.copy(highlight.text) }
            divider()
            item("Remove Highlight", Symbol.Trash2, destructive = true) { store.remove(highlight, threadID) }
        },
        modifier = Modifier.fillMaxWidth().semantics { contentDescription = "${highlight.text}, ${highlight.author}, ${Time.stamp(highlight.at)}" },
        onClick = { store.showInChat(highlight, threadID) },
        interaction = interaction,
    ) {
        HoverHighlight(Modifier.fillMaxWidth(), lit = pressed, hovered = hovering, inset = panelRowMargin) {
            Row(
                Modifier.fillMaxWidth().padding(panelRowMargin).padding(horizontal = 10.dp, vertical = 8.dp).startBar(palette.mutedStrongestForeground),
            ) {
                Column(Modifier.weight(1f).padding(start = 12.dp, bottom = 2.dp), verticalArrangement = Arrangement.spacedBy((Platform.scale * 6).dp)) {
                    ExcerptView(highlight.excerpt, EXCERPT_LINES)
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        HighlightAuthor(highlight)
                        Text(Time.stamp(highlight.at), size = TextSize.Xs, color = palette.mutedStrongerForeground)
                    }
                }
            }
        }
    }
}

/** Who highlighted it: the agent's logo, the bot's face or the account's picture. */
@Composable
private fun HighlightAuthor(highlight: ThreadHighlight) {
    val size = IconSize.Sm
    highlight.bot?.let { return BotFace(it.drawing, it.color, size) }
    highlight.agent?.let { return AgentIcon(it, size = size) }
    AccountPicture(LocalStore.current.account, Modifier.size(symbolSide(size)))
}

private fun Modifier.startBar(color: Color): Modifier = drawBehind {
    val width = 2.dp.toPx()
    val left = if (layoutDirection == LayoutDirection.Rtl) size.width - width else 0f
    drawRoundRect(color, Offset(left, 0f), Size(width, size.height), CornerRadius(width / 2))
}
