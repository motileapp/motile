package app.motile

import app.motile.core.Viewing
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import android.app.Activity
import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.core.view.WindowCompat
import androidx.compose.ui.platform.LocalView
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import app.motile.panel.ScreenFullScreen
import app.motile.panel.ScreenPictureInPicture
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.motile.commandpanel.CommandPanel
import app.motile.core.AppStore
import app.motile.core.LocalComposerScope
import app.motile.core.MentionedModel
import app.motile.core.serverGroup
import app.motile.core.Appearance
import app.motile.core.EngagedWindow
import app.motile.core.CustomSnooze
import app.motile.core.PanelPage
import app.motile.core.Project
import app.motile.core.Server
import app.motile.core.ThreadInfo
import app.motile.core.ThreadSignIn
import app.motile.core.UpdateByHand
import app.motile.layout.Drawer
import app.motile.layout.MainScreen
import app.motile.layout.handleShortcut
import app.motile.media.MediaViewer
import app.motile.onboarding.ConnectServerView
import app.motile.onboarding.SignInView
import app.motile.platform.Platform
import app.motile.settings.AsksForNotificationsOnce
import app.motile.settings.SettingsSheet
import app.motile.settings.SignInAgainSheet
import app.motile.theme.LocalDark
import app.motile.theme.LocalForeground
import app.motile.theme.LocalPalette
import app.motile.theme.LocalSurface
import app.motile.theme.Palette
import app.motile.theme.Surface
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.sidebar.CustomSnoozeSheet
import app.motile.sidebar.ServerStatsSheet
import app.motile.transcript.ModelSheet
import app.motile.transcript.ServerGroupSheet
import app.motile.sidebar.UpdateByHandSheet
import app.motile.thread.CommitSheet
import app.motile.thread.MoveThreadSheet
import app.motile.thread.ThreadSettingsSheet
import app.motile.transcript.canvas.ConfettiLayer
import app.motile.transcript.canvas.watchingSceneTaps
import app.motile.transcript.openui.ExpandedPageCover
import app.motile.ui.Answer
import app.motile.ui.Asking
import app.motile.ui.ButtonVariant
import app.motile.ui.Confirmation
import app.motile.ui.SheetKeyboardTap
import app.motile.ui.Text
import app.motile.usage.UsageSheet
import app.motile.core.BotInfo
import app.motile.core.GroupInfo
import app.motile.core.bot
import app.motile.core.group
import app.motile.core.closePage
import app.motile.core.shownPage
import app.motile.bot.NewBotSheet
import app.motile.bot.BotSettingsSheet
import app.motile.bot.RoutineSheet
import app.motile.bot.NewGroupSheet
import app.motile.bot.GroupSettingsSheet
import app.motile.bot.BotChipSheet
import app.motile.sidebar.GroupDetailsSheet
import app.motile.sidebar.ThreadDetailsSheet
import app.motile.bot.BotPageScreen
import app.motile.core.RoutineInfo
import app.motile.core.closeRoutineForm

/** The store the views show, given to them all. */
val LocalStore = staticCompositionLocalOf<AppStore> { error("No store") }

/** What is shown over the client, one at a time. What is asked for last comes over what was there. */
private sealed interface RootSheet {
    data class Commit(val project: Project) : RootSheet
    data object AddServer : RootSheet
    data class Panel(val page: PanelPage) : RootSheet
    data object Settings : RootSheet
    data object Usage : RootSheet
    data object ThreadSettings : RootSheet
    data class Snooze(val snooze: CustomSnooze) : RootSheet
    data class SignIn(val request: ThreadSignIn) : RootSheet
    data class Update(val request: UpdateByHand) : RootSheet
    data class ServerStats(val server: Server) : RootSheet
    data class ServerGroup(val group: app.motile.core.ServerGroup) : RootSheet
    data class Model(val mentioned: MentionedModel) : RootSheet
    data class MoveThread(val thread: ThreadInfo, val to: String?) : RootSheet
    data object NewBot : RootSheet
    data class BotSettings(val bot: BotInfo) : RootSheet
    data class Routine(val bot: BotInfo, val routine: RoutineInfo?) : RootSheet
    data object NewGroup : RootSheet
    data class GroupSettings(val group: GroupInfo) : RootSheet
    data class BotCard(val bot: BotInfo) : RootSheet
    data class ThreadDetails(val thread: ThreadInfo) : RootSheet
    data class GroupDetails(val group: GroupInfo) : RootSheet
}

private val AppStore.sheet: RootSheet?
    get() {
        committingProject?.let { return RootSheet.Commit(it) }
        if (newBot != null) return RootSheet.NewBot
        bot(editingBotID)?.let { return RootSheet.BotSettings(it) }
        bot(routineBotID)?.let { bot -> return RootSheet.Routine(bot, bot.routines.firstOrNull { it.id == editingRoutineID }) }
        if (newGroup != null) return RootSheet.NewGroup
        group(editingGroupID)?.let { return RootSheet.GroupSettings(it) }
        if (showsAddServer) return RootSheet.AddServer
        panel?.let { return RootSheet.Panel(it) }
        if (settings != null) return RootSheet.Settings
        if (showsUsage) return RootSheet.Usage
        if (showsThreadSettings) return RootSheet.ThreadSettings
        customSnooze?.let { return RootSheet.Snooze(it) }
        signingInThread?.let { return RootSheet.SignIn(it) }
        updatingByHand?.let { return RootSheet.Update(it) }
        server(statsServerID)?.let { return RootSheet.ServerStats(it) }
        chipServerGroup?.let { chip -> serverGroup(chip.id)?.let { return RootSheet.ServerGroup(it) } }
        mentionedModel?.let { return RootSheet.Model(it) }
        movingThread?.let { choice -> anyThread(choice.threadID)?.let { return RootSheet.MoveThread(it, choice.to) } }
        bot(chipBotID)?.let { return RootSheet.BotCard(it) }
        detailsThreadID?.let(::anyThread)?.let { return RootSheet.ThreadDetails(it) }
        group(detailsGroupID)?.let { return RootSheet.GroupDetails(it) }
        return null
    }

private fun AppStore.closeSheet() {
    when {
        committingProject != null -> committingProject = null
        newBot != null -> newBot = null
        editingBotID != null -> editingBotID = null
        routineBotID != null -> closeRoutineForm()
        newGroup != null -> newGroup = null
        editingGroupID != null -> editingGroupID = null
        showsAddServer -> showsAddServer = false
        panel != null -> closePanel()
        settings != null -> closeSettings()
        showsUsage -> showsUsage = false
        customSnooze != null -> customSnooze = null
        signingInThread != null -> signingInThread = null
        updatingByHand != null -> updatingByHand = null
        statsServerID != null -> statsServerID = null
        chipServerGroup != null -> chipServerGroup = null
        mentionedModel != null -> mentionedModel = null
        movingThread != null -> movingThread = null
        chipBotID != null -> chipBotID = null
        detailsThreadID != null -> detailsThreadID = null
        detailsGroupID != null -> detailsGroupID = null
        else -> {
            showsThreadSettings = false
            showsBranches = false
        }
    }
}

/** Closes the sheet the content lies in. */
val LocalCloseSheet = staticCompositionLocalOf<() -> Unit> { {} }

/** Whether the appearance the user chose is dark, set on the theme and on the system's bars, whose icons are drawn for it. */
@Composable
fun chosenAppearance(): Boolean {
    val dark = when (Appearance.chosen) {
        Appearance.System -> isSystemInDarkTheme()
        Appearance.Light -> false
        Appearance.Dark -> true
    }
    Theme.palette = if (dark) Palette.dark else Palette.light
    Theme.dark = dark
    val view = LocalView.current
    SideEffect {
        (view.context as? Activity)?.window?.let { window ->
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }
    return dark
}

@Composable
fun Root(store: AppStore) {
    val dark = chosenAppearance()
    val palette = if (dark) Palette.dark else Palette.light
    val drawer = remember { Drawer() }
    val hardKeyboard = LocalConfiguration.current.keyboard == Configuration.KEYBOARD_QWERTY
    LaunchedEffect(hardKeyboard) { store.keyboardConnected(hardKeyboard) }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    SideEffect {
        Platform.endEditing = {
            focus.clearFocus()
            keyboard?.hide()
        }
    }
    val keys = remember { FocusRequester() }
    CompositionLocalProvider(
        LocalStore provides store, LocalPalette provides palette, LocalDark provides dark, LocalForeground provides palette.foreground,
        LocalSurface provides Surface.Background,
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .background(palette.background)
                .watchingSceneTaps()
                .releasingScreenKeys(store)
                .onPreviewKeyEvent { store.screen.typed(it.nativeKeyEvent) || store.terminals.typed(it.nativeKeyEvent) || store.handleShortcut(it) }
                .focusRequester(keys)
                .focusTarget(),
        ) {
            val pictureInPicture = store.screen.pictureInPicture
            when {
                pictureInPicture != null -> ScreenPictureInPicture(pictureInPicture)
                !store.ready -> Unit
                !store.account.signedIn -> SignInView()
                store.servers.isEmpty() && store.removedServers.isEmpty() -> ConnectServerView(isFirst = true)
                else -> MainScreen(drawer)
            }
            ConfettiLayer()
        }
        if (store.account.signedIn) AsksForNotificationsOnce()
        store.escapes?.let { escape -> BackHandler { escape() } }
        Sheets(store)
        // The viewer stays while it flies its picture back into the thread.
        val viewing = store.viewing
        var closingViewer by remember { mutableStateOf<Viewing?>(null) }
        LaunchedEffect(viewing) { if (viewing != null) closingViewer = viewing }
        (viewing ?: closingViewer)?.let { shown ->
            Dialog(
                onDismissRequest = { store.closeViewer() },
                properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
            ) {
                EngagedWindow { MediaViewer(shown, closing = viewing == null) { closingViewer = null } }
            }
        }
        store.expandedPage?.let { page ->
            Dialog(
                onDismissRequest = { store.closeExpandedPage() },
                properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
            ) {
                EngagedWindow { key(page) { ExpandedPageCover(page) } }
            }
        }
        store.shownPage?.let { page ->
            Dialog(
                onDismissRequest = { store.closePage() },
                properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
            ) {
                EngagedWindow { BotPageScreen(page) }
            }
        }
        store.screen.fullScreen?.let { serverID ->
            Dialog(
                onDismissRequest = { store.screen.fullScreen = null },
                properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
            ) {
                EngagedWindow { key(serverID) { ScreenFullScreen(serverID) } }
            }
        }
        store.errorMessage?.let {
            val (title, detail) = store.errorAlert
            AlertDialog(
                onDismissRequest = { store.errorMessage = null },
                confirmButton = { TextButton(onClick = { store.errorMessage = null }) { Text("OK", color = palette.primary, size = TextSize.Md) } },
                title = { Text(title, size = TextSize.Lg) },
                text = if (detail.isEmpty()) null else ({ Text(detail, size = TextSize.Md, color = palette.mutedForeground) }),
                containerColor = palette.popover,
            )
        }
        Asking(store.uiConfirm, onDismiss = { store.dismissUiConfirm() }) { asked ->
            Confirmation("Run This Command?", asked.command, listOf(Answer("Run") { store.allowUiConfirm(asked) }), dismissal = "Don't Run")
        }
        Asking(store.terminals.closing, onDismiss = { store.terminals.closing = null }) { closing ->
            Confirmation(
                "Close the Terminal?", "“${closing.program}” is still running in it.",
                listOf(Answer("Close", ButtonVariant.Danger) { store.terminals.closeAnyway(closing) }),
            )
        }
        Asking(store.deletingBot, onDismiss = { store.deletingBot = null }) { bot ->
            Confirmation(
                "Delete ${bot.name}?", "Its chat, its memory, its home folder and the agents it started on its server are deleted.",
                listOf(Answer("Delete", ButtonVariant.Danger) { store.deleteBot(bot) }),
                typed = "I want to delete ${bot.name}",
            )
        }
        Asking(store.deletingGroup, onDismiss = { store.deletingGroup = null }) { group ->
            Confirmation(
                "Delete ${group.title}?", "Its chat is deleted. Its bots stay.",
                listOf(Answer("Delete", ButtonVariant.Danger) { store.deleteGroup(group) }),
                typed = "I want to delete ${group.title}",
            )
        }
        Asking(store.stopping, onDismiss = { store.stopping = null }) { stopping ->
            Confirmation(
                stopping.question, "What they did so far stays in their threads.",
                listOf(Answer("Stop", ButtonVariant.Danger) { store.stopNow(stopping.threadID) }),
            )
        }
    }
}

/** A touch anywhere takes the keys from the server's screen; one on the screen gives them back to it. */
private fun Modifier.releasingScreenKeys(store: AppStore): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        store.screen.keys = null
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Sheets(store: AppStore) {
    val sheet = store.sheet ?: return
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(
        onDismissRequest = { store.closeSheet() },
        sheetState = state,
        containerColor = Theme.colors.background,
        contentColor = Theme.colors.foreground,
        dragHandle = { BottomSheetDefaults.DragHandle(color = Theme.colors.mutedStrongestForeground) },
    ) {
        CompositionLocalProvider(LocalSurface provides Surface.Background, LocalCloseSheet provides { store.closeSheet() }) {
            EngagedWindow {
                SheetKeyboardTap {
                    when (sheet) {
                        is RootSheet.Commit -> CommitSheet(sheet.project)
                        RootSheet.AddServer -> ConnectServerView(isFirst = false)
                        is RootSheet.Panel -> CommandPanel(sheet.page)
                        RootSheet.Settings -> SettingsSheet()
                        RootSheet.Usage -> UsageSheet()
                        RootSheet.ThreadSettings -> CompositionLocalProvider(LocalComposerScope provides store.threadSettingsScope) { ThreadSettingsSheet() }
                        is RootSheet.Snooze -> CustomSnoozeSheet(sheet.snooze)
                        is RootSheet.SignIn -> SignInAgainSheet(sheet.request)
                        is RootSheet.Update -> UpdateByHandSheet(sheet.request)
                        is RootSheet.ServerStats -> ServerStatsSheet(sheet.server)
                        is RootSheet.ServerGroup -> ServerGroupSheet(sheet.group)
                        is RootSheet.Model -> ModelSheet(sheet.mentioned)
                        is RootSheet.MoveThread -> MoveThreadSheet(sheet.thread, sheet.to)
                        RootSheet.NewBot -> NewBotSheet()
                        is RootSheet.BotSettings -> BotSettingsSheet(sheet.bot)
                        is RootSheet.Routine -> RoutineSheet(sheet.bot, sheet.routine)
                        RootSheet.NewGroup -> NewGroupSheet()
                        is RootSheet.GroupSettings -> GroupSettingsSheet(sheet.group)
                        is RootSheet.BotCard -> BotChipSheet(sheet.bot)
                        is RootSheet.ThreadDetails -> ThreadDetailsSheet(sheet.thread)
                        is RootSheet.GroupDetails -> GroupDetailsSheet(sheet.group)
                    }
                }
            }
        }
    }
}
