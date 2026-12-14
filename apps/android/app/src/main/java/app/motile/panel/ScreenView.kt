package app.motile.panel

import android.app.PictureInPictureParams
import android.content.pm.PackageManager
import android.util.Rational
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.motile.LocalStore
import app.motile.core.ScreenAvailability
import app.motile.core.ScreenCredentials
import app.motile.core.ScreenPlace
import app.motile.core.ScreenSetup
import app.motile.core.ScreenID
import app.motile.core.ScreenShown
import app.motile.core.Server
import app.motile.layout.keyboardPadding
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.TextSize
import app.motile.theme.at
import app.motile.theme.iconSize
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Card
import app.motile.ui.Chip
import app.motile.ui.CommandBox
import app.motile.ui.Icon
import app.motile.ui.InputField
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.beside
import app.motile.ui.sharing
import kotlin.math.ceil

/** What the views that show a server's screen hand to the picture they hold. */
class ScreenControl {
    /** Shows the screen's keyboard to type on the server, or puts it away. */
    var toggleKeyboard: () -> Unit = {}
}

/** The Screen tab: the thread's server's screen, live, to watch and to control. */
@Composable
fun ScreenSurface(target: PanelTarget) {
    val store = LocalStore.current
    val server = store.server(target.serverID)
    val control = remember { ScreenControl() }
    val title = if (target.botScreen != null) "${target.name}'s Screen" else server?.shortName ?: "Server"
    Column(Modifier.fillMaxSize()) {
        PanelBar {
            Icon(Symbol.Monitor, iconSize(text = TextSize.Xs), color = LocalPalette.current.mutedForeground)
            Text(title, Modifier.padding(start = 3.dp), size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
            if (store.screen.shown[target.screenID]?.locked == true) {
                Chip("Locked", Modifier.padding(start = 6.dp), icon = Symbol.Lock, tone = LocalPalette.current.warning, compact = true)
            }
            Spacer(Modifier.weight(1f))
            if (ScreenBody.unavailable(server) == null) ScreenButtons(ScreenPlace.Tab, target.screenID, control)
        }
        // The screen's keyboard leaves the picture the room above it.
        Box(Modifier.weight(1f).keyboardPadding()) {
            ScreenBody(target.screenID, ScreenPlace.Tab, control)
            store.selectedBot?.screenText?.let { text ->
                Chip(text, Modifier.padding(8.dp), icon = Symbol.MousePointer2, tone = LocalPalette.current.primary, compact = true)
            }
        }
    }
}

/** The buttons that take the screen elsewhere, the one that shows the keyboard and the one that pastes what was copied: in the tab's bar. */
@Composable
fun ScreenButtons(place: ScreenPlace, serverID: String, control: ScreenControl) {
    val store = LocalStore.current
    val popOut = rememberPictureInPicture(serverID)
    val buttons = buildList<Triple<Symbol, String, () -> Unit>> {
        add(Triple(Symbol.Keyboard, "Keyboard") { control.toggleKeyboard() })
        add(Triple(Symbol.ClipboardPaste, "Paste what you copied") { store.screen.paste(serverID) })
        if (popOut != null) add(Triple(Symbol.PictureInPicture2, "Picture in picture", popOut))
        add(Triple(Symbol.Expand, "Full screen") { store.screen.fullScreen = serverID })
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        buttons.forEachIndexed { index, (symbol, help, action) ->
            ActionButton(icon = symbol, help = help, margin = sharing(panelBarGap, index, buttons.size), onClick = action)
        }
    }
}

/** Puts the server's screen in the system's picture in picture, above other apps, when the device has it, and takes it out of the panel. */
@Composable
private fun rememberPictureInPicture(serverID: String): (() -> Unit)? {
    val store = LocalStore.current
    val activity = LocalActivity.current ?: return null
    if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return null
    return {
        val size = store.screen.shown[serverID]?.size
        // Android takes shapes from 1:2.39 to 2.39:1.
        val ratio = size?.let { (it.width / it.height).coerceIn(1 / 2.39f, 2.39f) } ?: (16f / 10f)
        val params = PictureInPictureParams.Builder().setAspectRatio(Rational((ratio * 1000).toInt(), 1000)).build()
        store.screen.pictureInPicture = serverID
        if (runCatching { activity.enterPictureInPictureMode(params) }.getOrDefault(false)) {
            store.rightPanel.removeScreen()
        } else {
            store.screen.pictureInPicture = null
        }
    }
}

/** The screen where it is shown, or why it can't be. */
@Composable
fun ScreenBody(serverID: String, place: ScreenPlace, control: ScreenControl) {
    val store = LocalStore.current
    val server = store.server(ScreenID.server(serverID))
    val setup = server?.screenSetup?.takeIf { server.state == Server.State.Connected }
    if (server != null && setup != null) return ScreenSetupMessage(server, setup)
    val reason = ScreenBody.unavailable(server)
    if (reason != null) return PanelMessage(reason)
    ScreenStage(serverID, place, control)
}

/**
 * What a server's screen needs before it shows: the macOS permissions to allow, with the button that opens their page there, or,
 * without a desktop, turning computer use on or installing what its screen needs, with the command to copy.
 */
@Composable
private fun ScreenSetupMessage(server: Server, setup: ScreenSetup) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    Column(
        Modifier.fillMaxSize().padding(panelEmptyPadding),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(setup.message, size = TextSize.Xs, color = palette.mutedForeground, align = TextAlign.Center)
        setup.command?.let { CommandBox(it, Modifier.widthIn(max = 520.dp).fillMaxWidth()) }
        when {
            setup.turnsOn -> ActionButton("Turn On Computer Use", Symbol.Monitor, variant = ButtonVariant.Primary) { store.setComputerUse(true, server) }
            setup.opens != null -> ActionButton(setup.opens.label, Symbol.Settings, variant = ButtonVariant.Primary) {
                store.openPrivacySettings(setup.opens, server)
            }
            setup.starting -> Spinner(ControlSize.Large.symbol, color = palette.mutedStrongerForeground)
        }
    }
}

object ScreenBody {
    /** Why the server's screen can't be shown, when it can't. */
    fun unavailable(server: Server?): String? {
        if (server == null || server.state != Server.State.Connected) return "Your server isn't connected."
        return when (val screen = server.screen) {
            null -> "${server.shortName} can't show its screen."
            is ScreenAvailability.Ready -> null
            is ScreenAvailability.NeedsPermissions -> server.screenSetup?.message ?: "${server.shortName} can't show its screen."
            is ScreenAvailability.Unavailable -> screen.message
        }
    }
}

/** The picture of the screen, watched while it is in view, at its size in pixels, with what the server says over it. */
@Composable
fun ScreenStage(serverID: String, place: ScreenPlace, control: ScreenControl) {
    val store = LocalStore.current
    val screen = store.screen
    val palette = LocalPalette.current
    val shown = screen.shown[serverID]
    val viewer = remember { Any() }
    var size by remember { mutableStateOf(IntSize.Zero) }
    // In steps, so a view being resized doesn't ask for every size it passes.
    val pixels = IntSize(ceil(size.width / STEP).toInt() * STEP.toInt(), ceil(size.height / STEP).toInt() * STEP.toInt())
    // The full screen covers the tab.
    val visible = place != ScreenPlace.Tab || store.rightPanel.isOpen && screen.fullScreen == null
    DisposableEffect(serverID, pixels, visible) {
        if (visible && pixels.width > 0 && pixels.height > 0) {
            screen.watch(viewer, serverID, pixels, background = place == ScreenPlace.PictureInPicture)
        } else {
            screen.unwatch(viewer)
        }
        onDispose { screen.unwatch(viewer) }
    }
    val asks = screen.asksToUnlock(serverID) && shown?.status != ScreenShown.Status.Failed
    // Picture in picture only watches: too small to work in.
    val controls = place != ScreenPlace.PictureInPicture && shown?.status == ScreenShown.Status.Showing && !asks
    Box(
        Modifier
            .fillMaxSize()
            .background(palette.background)
            .onSizeChanged { size = it },
    ) {
        ScreenPicture(serverID, viewer, shown?.size, control, controls, visible)
        when {
            asks -> BoxWithConstraints(Modifier.fillMaxSize().background(palette.overlay.at(Opacity.Overlay))) {
                // A float may be shorter than the form, which then scrolls.
                val room = maxHeight
                Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                    Box(Modifier.fillMaxWidth().heightIn(min = room).padding(12.dp), contentAlignment = Alignment.Center) {
                        ScreenUnlockForm(serverID, refused = screen.lockAsks[serverID] == true)
                    }
                }
            }
            shown == null || shown.status == ScreenShown.Status.Connecting || shown.status == ScreenShown.Status.NeedsUnlock -> PanelLoading()
            shown.status == ScreenShown.Status.Failed -> Column(
                Modifier.fillMaxSize().background(palette.background).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(shown.message ?: "The screen can't be shown.", size = TextSize.Xs, color = palette.mutedForeground, align = TextAlign.Center)
                if (place != ScreenPlace.PictureInPicture) ActionButton("Try Again", Symbol.RotateCw) { screen.retry(serverID) }
            }
        }
        if (controls && shown?.empty == true) ScreenEmptyNote(Modifier.align(Alignment.Center))
        if (place != ScreenPlace.Tab && shown?.locked == true && shown.status == ScreenShown.Status.Showing) {
            Chip("Locked", Modifier.align(Alignment.BottomStart).padding(8.dp), icon = Symbol.Lock, tone = palette.warning, compact = true)
        }
    }
}

private const val STEP = 64f

/** Says over the wallpaper that no app is open on the screen computer use gives the agents. */
@Composable
private fun ScreenEmptyNote(modifier: Modifier) {
    val palette = LocalPalette.current
    Card(modifier.padding(16.dp).widthIn(max = 320.dp)) {
        Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(Symbol.AppWindow, IconSize.Md, Modifier.padding(top = 1.dp), color = palette.mutedForeground)
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text("Nothing is open yet", size = TextSize.Sm, weight = FontWeight.SemiBold)
                Text(
                    "This is the screen computer use gives agents. The apps they open show up here.",
                    size = TextSize.Xs, color = palette.mutedForeground,
                )
            }
        }
    }
}

/** Asks for the Mac's user and password to unlock its lock screen. */
@Composable
private fun ScreenUnlockForm(serverID: String, refused: Boolean) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    LaunchedEffect(serverID) { user = ScreenCredentials.load(serverID)?.user ?: "" }
    val canUnlock = user.isNotEmpty() && password.isNotEmpty()
    val unlock = {
        if (canUnlock) {
            store.screen.unlock(serverID, user, password)
            password = ""
        }
    }
    Card(Modifier.widthIn(max = 280.dp).fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Symbol.Lock, iconSize(text = TextSize.Sm))
                Text("${store.server(ScreenID.server(serverID))?.shortName ?: "The server"} is locked", size = TextSize.Sm, weight = FontWeight.SemiBold, maxLines = 1)
            }
            InputField("User", user, { user = it }, onSubmit = unlock, ready = canUnlock, last = false)
            InputField("Password", password, { password = it }, secure = true, onSubmit = unlock, ready = canUnlock)
            if (refused) Text("Wrong user or password", size = TextSize.Xs, color = palette.destructive)
            ActionButton("Unlock", Symbol.LockOpen, variant = ButtonVariant.Primary, fills = true, disabled = !canUnlock, onClick = unlock)
        }
    }
}

/** All the window shows in the system's picture in picture: the server's screen, only watched. */
@Composable
fun ScreenPictureInPicture(serverID: String) {
    val control = remember { ScreenControl() }
    ScreenBody(serverID, ScreenPlace.PictureInPicture, control)
}

/**
 * The server's screen over the whole screen, to work in, with the system's bars hidden and the
 * keyboard's button, the one that pastes and the one that leaves it under the picture, or beside it where the room is
 * wider than the screen, as far from the screen's edge as from the picture. Back leaves it too. A keyboard with keys types on the server once the
 * picture is touched, as in the tab.
 */
@Composable
fun ScreenFullScreen(serverID: String) {
    val store = LocalStore.current
    val control = remember { ScreenControl() }
    val view = LocalView.current
    DisposableEffect(view) {
        val window = (view.parent as? DialogWindowProvider)?.window
        window?.setWindowAnimations(0)
        window?.let { WindowCompat.getInsetsController(it, view) }?.apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose {}
    }
    val keys = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { keys.requestFocus() } }
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .background(LocalPalette.current.background)
            .safeDrawingPadding()
            .onPreviewKeyEvent { store.screen.typed(it.nativeKeyEvent) }
            .focusRequester(keys)
            .focusTarget(),
    ) {
        val aspect = store.screen.shown[serverID]?.size?.let { it.width / it.height } ?: (16f / 10f)
        val aside = maxWidth > maxHeight * aspect
        val shows = ScreenBody.unavailable(store.server(ScreenID.server(serverID))) == null
        val exit = { store.screen.fullScreen = null }
        val buttons = @Composable {
            if (shows) {
                val margin = if (aside) PaddingValues(bottom = FULL_SCREEN_GAP) else beside(end = FULL_SCREEN_GAP)
                ActionButton(
                    icon = Symbol.Keyboard, help = "Keyboard", variant = ButtonVariant.Outline, size = FULL_SCREEN_BUTTON,
                    symbolSize = FULL_SCREEN_BUTTON.smallSymbol, round = true, margin = margin,
                ) { control.toggleKeyboard() }
                ActionButton(
                    icon = Symbol.ClipboardPaste, help = "Paste what you copied", variant = ButtonVariant.Outline, size = FULL_SCREEN_BUTTON,
                    symbolSize = FULL_SCREEN_BUTTON.smallSymbol, round = true, margin = margin,
                ) { store.screen.paste(serverID) }
            }
            ActionButton(
                title = if (aside) null else "Exit Full Screen", icon = Symbol.Shrink, help = "Exit full screen", variant = ButtonVariant.Outline,
                size = FULL_SCREEN_BUTTON, symbolSize = FULL_SCREEN_BUTTON.smallSymbol, round = true, onClick = exit,
            )
        }
        if (aside) {
            Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(FULL_SCREEN_GAP), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f).fillMaxHeight()) { ScreenBody(serverID, ScreenPlace.FullScreen, control) }
                Column(Modifier.padding(end = FULL_SCREEN_GAP), horizontalAlignment = Alignment.CenterHorizontally) { buttons() }
            }
        } else {
            Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(FULL_SCREEN_GAP), horizontalAlignment = Alignment.CenterHorizontally) {
                Box(Modifier.weight(1f).fillMaxWidth()) { ScreenBody(serverID, ScreenPlace.FullScreen, control) }
                Row(Modifier.padding(bottom = FULL_SCREEN_GAP), verticalAlignment = Alignment.CenterVertically) { buttons() }
            }
        }
    }
}

private val FULL_SCREEN_BUTTON = ControlSize.Large
private val FULL_SCREEN_GAP = 12.dp
