package app.motile.notifications

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import app.motile.LocalStore
import app.motile.MainActivity
import app.motile.MotileApplication
import app.motile.bot.BotFacts
import app.motile.chosenAppearance
import app.motile.composer.ComposerOver
import app.motile.composer.ComposerView
import app.motile.core.AppStore
import app.motile.core.ThreadLink
import app.motile.core.botOfChat
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Palette
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.scrim
import app.motile.transcript.TranscriptView
import app.motile.ui.ActionButton
import app.motile.ui.BotFace
import app.motile.ui.Text

/**
 * A bot's chat over the home screen, from its widget's box: its latest messages, and the composer, which answers what
 * the bot asks as it does in the app. Tapping outside or going back closes it; its bar opens the chat in the app.
 */
class BotChatActivity : ComponentActivity() {
    private var link by mutableStateOf<ThreadLink?>(null)

    private val store: AppStore get() = (application as MotileApplication).store

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        (application as MotileApplication).start()
        if (!opened(intent, fresh = savedInstanceState == null)) return finish()
        setContent { link?.let { BotChat(store, it, close = ::finish, openInApp = ::openInApp) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened(intent, fresh = true)
    }

    override fun onResume() {
        super.onResume()
        store.engagement.resumed(true)
    }

    override fun onPause() {
        super.onPause()
        store.engagement.resumed(false)
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        store.engagement.interacted()
    }

    /** Opens the chat the widget is of, so that what the bot asks shows in the composer. */
    private fun opened(intent: Intent, fresh: Boolean): Boolean {
        val asked = intent.data?.let { ThreadLink.of(it.toString()) } ?: return false
        link = asked
        if (fresh) store.openThread(asked)
        return true
    }

    private fun openInApp() {
        val shown = link ?: return finish()
        startActivity(Intent(Intent.ACTION_VIEW, shown.composeURL.toUri(), this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        finish()
    }
}

/** How much of the room above the keyboard the chat takes. */
private const val CHAT_HEIGHT = 0.72f

@Composable
private fun BotChat(store: AppStore, link: ThreadLink, close: () -> Unit, openInApp: () -> Unit) {
    val dark = chosenAppearance()
    val palette = if (dark) Palette.dark else Palette.light
    CompositionLocalProvider(
        LocalStore provides store, LocalPalette provides palette, LocalDark provides dark, LocalForeground provides palette.foreground,
        LocalSurface provides Surface.Background,
    ) {
        val outside = remember { MutableInteractionSource() }
        Box(
            Modifier.fillMaxSize().background(palette.scrim).clickable(outside, indication = null, onClick = close)
                .windowInsetsPadding(WindowInsets.statusBars).windowInsetsPadding(WindowInsets.ime),
            contentAlignment = Alignment.BottomCenter,
        ) {
            if (!store.ready) return@Box
            if (!store.account.signedIn) {
                LaunchedEffect(Unit) { openInApp() }
                return@Box
            }
            val chatShown = store.selectedThread?.id == link.threadID
            Column(
                Modifier.fillMaxWidth().fillMaxHeight(CHAT_HEIGHT)
                    .clip(RoundedCornerShape(topStart = Radius.xxl, topEnd = Radius.xxl))
                    .background(palette.background)
                    .clickable(remember { MutableInteractionSource() }, indication = null) {}
                    .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)),
            ) {
                ChatBar(store, link, openInApp)
                if (!chatShown) return@Column
                ComposerOver(
                    composer = {
                        ComposerView(
                            Modifier.fillMaxWidth()
                                .padding(start = Theme.panelComposerPadding, end = Theme.panelComposerPadding, top = TranscriptView.overlayGap, bottom = Theme.panelComposerPadding),
                        )
                    },
                    Modifier.weight(1f).fillMaxWidth(),
                ) { composerHeight ->
                    val bottom = composerHeight + TranscriptView.composerGap - TranscriptView.overlayGap
                    TranscriptView(store.transcript, Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = bottom), inPanel = true)
                }
                TakesTheKeyboard(store, link)
            }
        }
    }
}

/**
 * The keyboard comes up once the bot is known, unless it waits for an answer that the composer's strip asks for. It is asked of
 * the composer that shows the chat, which this one is while the app's own is put away.
 */
@Composable
private fun TakesTheKeyboard(store: AppStore, link: ThreadLink) {
    val bot = store.botOfChat(link.threadID)
    var taken by remember(link) { mutableStateOf(false) }
    LaunchedEffect(link, bot != null) {
        if (taken || bot == null) return@LaunchedEffect
        taken = true
        if (!bot.needsYou) store.composeAsked = link.threadID
    }
}

@Composable
private fun ChatBar(store: AppStore, link: ThreadLink, openInApp: () -> Unit) {
    val palette = LocalPalette.current
    val bot = store.botOfChat(link.threadID)
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        bot?.let { BotFace(it, IconSize.Xl, moving = true) }
        Column(Modifier.weight(1f)) {
            Text(bot?.name ?: store.anyThread(link.threadID)?.title ?: "", size = TextSize.Md, weight = FontWeight.SemiBold, maxLines = 1)
            bot?.let { Text(BotFacts.state(it), size = TextSize.Xs, color = BotFacts.tone(it, palette) ?: palette.mutedForeground, maxLines = 1) }
        }
        ActionButton(icon = Symbol.Maximize2, help = "Open in Motile", onClick = openInApp)
    }
}
