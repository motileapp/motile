package app.motile.bot

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.composer.ComposerView
import app.motile.composer.composerSurface
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.botMenu
import app.motile.core.groupMenu
import app.motile.core.GroupInfo
import app.motile.core.OpenPage
import app.motile.core.closePage
import app.motile.core.openGroupSettings
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.ShadowSize
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.symbolSide
import app.motile.transcript.TranscriptView
import app.motile.ui.ActionButton
import app.motile.ui.BotFace
import app.motile.ui.ButtonVariant
import app.motile.ui.GroupFaces
import app.motile.ui.Icon
import app.motile.ui.MenuBuilder
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.core.openFind
import androidx.compose.ui.platform.LocalView
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import app.motile.theme.Palette
import app.motile.theme.Theme
import app.motile.ui.SheetBar
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.navigationBars

/** What an empty chat shows in its middle: who is in it and how to start, until its first message. */
@Composable
fun ChatWelcome(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val group = store.selectedGroup
    val bot = store.selectedBot
    when {
        group != null -> Welcome(group.title, "", "Message everyone, or @mention one of them", modifier) {
            val side = symbolSide(IconSize.Hero)
            // Each face hides the one before it along its own outline.
            Row(horizontalArrangement = Arrangement.spacedBy(-side * 0.14f)) {
                for (face in group.faces) BotFace(face.drawing, face.color, IconSize.Hero, backdrop = LocalPalette.current.background)
            }
        }
        bot != null -> {
            val hint = if (bot.running) "${bot.name} says hello in a moment" else "Message ${bot.name} to start"
            Welcome(bot.name, bot.description, hint, modifier) { BotFace(bot, IconSize.Hero, moving = true) }
        }
    }
}

@Composable
private fun Welcome(title: String, detail: String, hint: String, modifier: Modifier, faces: @Composable () -> Unit) {
    val palette = LocalPalette.current
    Column(
        modifier.fillMaxSize().padding(horizontal = 32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.padding(bottom = 4.dp)) { faces() }
        Text(title, size = TextSize.Lg, weight = FontWeight.SemiBold, color = palette.foreground, align = TextAlign.Center)
        if (detail.isNotEmpty()) Text(detail, size = TextSize.Sm, color = palette.mutedForeground, align = TextAlign.Center)
        Text(hint, size = TextSize.Sm, color = palette.mutedStrongerForeground, align = TextAlign.Center)
    }
}

/** A bot's face beside its name and what it is for, or a group chat's faces beside its title and its members, as the thread's title. */
@Composable
fun ChatTitle(modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val bot = store.selectedBot?.takeIf { store.shownAgent == null }
    val group = store.selectedGroup
    val (title, subtitle) = when {
        bot != null -> bot.name to bot.subtitle(store.server(bot.serverID)?.shortName)
        group != null -> group.title to group.subtitle
        else -> return
    }
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (bot != null) BotFace(bot, IconSize.Xl, moving = true)
        if (group != null) GroupFaces(group.faces, IconSize.Xl)
        Column(Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Text(title, size = TextSize.Sm, weight = FontWeight.SemiBold, color = palette.foreground, maxLines = 1)
            if (subtitle.isNotEmpty()) Text(subtitle, size = TextSize.Xxs, color = palette.mutedForeground, maxLines = 1)
        }
    }
}

/** In place of the composer of a group chat that has fewer than two bots left. Its chat stays to read. */
@Composable
fun ClosedGroupBar(group: GroupInfo, modifier: Modifier = Modifier) {
    val store = LocalStore.current
    val palette = Theme.colors
    CompositionLocalProvider(LocalSurface provides Surface.Background) {
        Column(
            modifier
                .widthIn(max = Theme.composerWidth)
                .fillMaxWidth()
                .composerSurface(RoundedCornerShape(ComposerView.radius), ShadowSize.Md),
        ) {
            Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Symbol.Users, IconSize.Sm, color = palette.foreground)
                    Text("This group chat has fewer than two bots left.", weight = FontWeight.Medium, color = palette.foreground, maxLines = 1)
                }
                Text("Add a bot to it to go on, or read what was said.", color = palette.mutedForeground)
            }
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.End) {
                ActionButton(
                    "Add a Bot", help = "Change the group chat's members", variant = ButtonVariant.Primary, round = true,
                    margin = ComposerView.margin(leading = 4.dp, trailing = ComposerView.edge),
                ) { store.openGroupSettings(group) }
            }
        }
    }
}

/** A bot's page over the whole screen, which closes back to where it was opened from: the panel's Pages or the chat stay as they were under it. */
@Composable
fun BotPageScreen(page: OpenPage) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val info = page.page
    val view = LocalView.current
    val dark = palette == Palette.dark
    DisposableEffect(dark) {
        val window = (view.parent as? DialogWindowProvider)?.window
        window?.let { WindowCompat.getInsetsController(it, view).isAppearanceLightStatusBars = !dark }
        onDispose {}
    }
    Column(Modifier.fillMaxSize().background(palette.background).windowInsetsPadding(WindowInsets.statusBars)) {
        SheetBar(
            info?.title ?: "",
            subtitle = info?.updatedText?.takeIf { it.isNotEmpty() },
            back = { store.closePage() },
            closes = true,
        )
        Box(Modifier.fillMaxWidth().weight(1f)) {
            if (info == null) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Spinner(ControlSize.Large.symbol) }
            } else {
                val navigationBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
                key(page.slug) { TranscriptView(
                        page.transcript,
                        Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(bottom = navigationBar + TranscriptView.composerGap),
                        startsAtTop = true,
                    ) }
            }
        }
    }
}

/** The menu of a chat's title: searching in it, then what its row offers. */
fun MenuBuilder.chatTitleMenu(store: AppStore, bot: BotInfo?, group: GroupInfo?) {
    item("Search in Chat") { store.openFind() }
    divider()
    if (bot != null) botMenu(store, bot)
    if (group != null) groupMenu(store, group)
}
