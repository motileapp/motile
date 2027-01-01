package app.motile.settings

import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.motile.DemoHooks
import app.motile.LocalCloseSheet
import app.motile.LocalStore
import app.motile.commandpanel.CommandPanel
import app.motile.core.AppStore
import app.motile.core.PanelPage
import app.motile.core.SettingsEntry
import app.motile.core.SettingsSection
import app.motile.core.WriterPurpose
import app.motile.core.open
import app.motile.layout.KeyboardFocus
import app.motile.layout.SIDEBAR_WIDTH
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.Surface
import app.motile.ui.EmptyNote
import app.motile.ui.SheetBar
import app.motile.ui.Highlight
import app.motile.ui.HighlightButton
import app.motile.ui.InputField
import app.motile.ui.Text
import app.motile.ui.steers

/** A page the settings push over their list. */
sealed interface SettingsRoute {
    data class Section(val section: SettingsSection) : SettingsRoute
    /** A server's page; a `removed` one's only deletes its copies. */
    data class ServerPage(val serverID: String, val removed: Boolean = false) : SettingsRoute
    data class ServerIcon(val serverID: String) : SettingsRoute
    /** Each server's own switch for a setting. */
    data class Servers(val setting: ServersSetting) : SettingsRoute
    data object AddServer : SettingsRoute
    data object Relay : SettingsRoute
    data object Backup : SettingsRoute
    data class ProjectPage(val projectID: String) : SettingsRoute
    data class WorktreeSetup(val projectID: String) : SettingsRoute
    data class BranchNames(val serverID: String) : SettingsRoute
    data class Writer(val serverID: String, val purpose: WriterPurpose) : SettingsRoute
    data class WriterEffort(val serverID: String, val purpose: WriterPurpose) : SettingsRoute
    data object AddProject : SettingsRoute
    data class ProjectIcon(val projectID: String) : SettingsRoute
    data object GatewayLog : SettingsRoute
    data class GatewayRequest(val entry: Long) : SettingsRoute
    data object McpServerActivity : SettingsRoute
    /** The Whisper models of a machine: null for this device. */
    data class VoiceModels(val machine: String?) : SettingsRoute
    /** A cloud provider's key on a server: null for every server that offers it. */
    data class VoiceProvider(val server: String?, val provider: String) : SettingsRoute
    /** A cloud provider's servers, when several offer it. */
    data class VoiceProviderServers(val provider: String) : SettingsRoute
    /** The personal dictionary, or a project's. */
    data class VoiceWords(val projectID: String?) : SettingsRoute
}

/** The pages pushed over the settings' list, kept while the command panel covers the settings so that they come back as they were. */
private object SettingsPath {
    var routes by mutableStateOf(listOf<SettingsRoute>())
    /** The search field is to take the keys when it next shows. */
    var focusesSearch by mutableStateOf(false)
}

/** Pushes a page of the settings, and goes back from one. */
class SettingsNavigator(val push: (SettingsRoute) -> Unit, val pop: () -> Unit)

val LocalSettingsNavigator = compositionLocalOf { SettingsNavigator({}, {}) }

/** The way back from a page a sheet pushed, at the start of its bar; none on a sheet's first page. */
val LocalBarBack = compositionLocalOf<(() -> Unit)?> { null }

/** A sheet at least this wide has the sections beside the open one. */
private val wideSheet = 700.dp

/**
 * The settings in a sheet, with a close button. A narrow sheet lists the sections and pushes the
 * open one over the list; a wide one has the list beside it. Back goes back a page.
 */
@Composable
fun SettingsSheet() {
    val store = LocalStore.current
    val close = LocalCloseSheet.current
    DisposableEffect(Unit) {
        onDispose { if (store.settings == null) SettingsPath.routes = emptyList() }
    }
    val keyboardWithKeys = LocalConfiguration.current.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= wideSheet
        LaunchedEffect(wide, store.settings, store.settingsTarget) { follow(store, wide) }
        LaunchedEffect(store.settingsSearchFocusAsked) {
            if (!store.settingsSearchFocusAsked) return@LaunchedEffect
            store.settingsSearchFocusAsked = false
            if (!keyboardWithKeys) return@LaunchedEffect
            if (!wide) SettingsPath.routes = emptyList()
            SettingsPath.focusesSearch = true
        }
        val navigator = remember {
            SettingsNavigator(
                push = { SettingsPath.routes = SettingsPath.routes + it },
                pop = { SettingsPath.routes = SettingsPath.routes.dropLast(1) },
            )
        }
        CompositionLocalProvider(LocalSettingsNavigator provides navigator) {
            if (wide) Split(close) else Stack(store, close)
        }
        BackHandler(enabled = SettingsPath.routes.isNotEmpty()) { navigator.pop() }
    }
}

/** A narrow sheet opens the section the store was pointed at, unless that is only the list's first one. A wide one shows it beside the list. */
private fun follow(store: AppStore, wide: Boolean) {
    if (wide) {
        SettingsPath.routes = emptyList()
        return
    }
    val section = store.settings ?: return
    if (section == SettingsSection.General && store.settingsTarget == null) return
    if (SettingsPath.routes.firstOrNull() == SettingsRoute.Section(section)) return
    SettingsPath.routes = listOf(SettingsRoute.Section(section))
}

@Composable
private fun Stack(store: AppStore, close: () -> Unit) {
    val navigator = LocalSettingsNavigator.current
    Pages(SettingsPath.routes) { route ->
        if (route == null) {
            CompositionLocalProvider(LocalBarBack provides null) {
                SettingsSections(selected = null) { section ->
                    SettingsPath.routes = listOf(SettingsRoute.Section(section))
                    if (section != store.settings) store.openSettings(section, store.settingsTarget)
                }
            }
        } else {
            CompositionLocalProvider(LocalBarBack provides navigator.pop) { RoutePage(route) }
        }
    }
}

@Composable
private fun Split(close: () -> Unit) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val section = store.settings ?: SettingsSection.General
    Row(Modifier.fillMaxSize()) {
        Box(Modifier.width(SIDEBAR_WIDTH.dp).fillMaxHeight()) {
            CompositionLocalProvider(LocalBarBack provides null) {
                SettingsSections(selected = section) { store.openSettings(it, store.settingsTarget) }
            }
        }
        Box(Modifier.width(1.dp).fillMaxHeight().background(Surface.Background.border))
        Box(Modifier.weight(1f).fillMaxHeight()) {
            Pages(listOf(SettingsRoute.Section(section)) + SettingsPath.routes, root = true) { route ->
                val back = if (route is SettingsRoute.Section) null else navigator.pop
                CompositionLocalProvider(LocalBarBack provides back) { route?.let { RoutePage(it) } }
            }
        }
    }
}

private fun pageKey(path: List<SettingsRoute>) = "${path.size} ${path.lastOrNull()}"

/** The top page of `routes`, slid in from the side it comes from, scrolled as it was left when the one over it goes. Without `root` an empty path shows the list, given as null. */
@Composable
private fun Pages(routes: List<SettingsRoute>, root: Boolean = false, page: @Composable (SettingsRoute?) -> Unit) {
    val places = rememberSaveableStateHolder()
    val path = routes.indices.map { pageKey(routes.take(it + 1)) }
    var kept by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(path) {
        (kept - path.toSet()).forEach(places::removeState)
        kept = path
    }
    AnimatedContent(
        targetState = routes,
        transitionSpec = {
            val forward = targetState.size >= initialState.size
            val sign = if (forward) 1 else -1
            slideInHorizontally(tween(260)) { sign * it } togetherWith slideOutHorizontally(tween(260)) { -sign * it / 3 }
        },
        contentKey = { it.size to it.lastOrNull() },
        label = if (root) "settings detail" else "settings",
    ) { shown ->
        Box(Modifier.fillMaxSize().background(LocalPalette.current.background)) {
            places.SaveableStateProvider(pageKey(shown)) { page(shown.lastOrNull()) }
        }
    }
}

@Composable
private fun RoutePage(route: SettingsRoute) {
    when (route) {
        is SettingsRoute.Section -> SettingsScreen(route.section.title) { SettingsPage(route.section) }
        is SettingsRoute.ServerPage -> ServerSettingsPage(route.serverID, route.removed)
        is SettingsRoute.ServerIcon -> ServerIconPage(route.serverID)
        is SettingsRoute.Servers -> ServersSettingPage(route.setting)
        SettingsRoute.AddServer -> AddServerPage()
        SettingsRoute.Relay -> RelayPage()
        SettingsRoute.Backup -> BackupPage()
        is SettingsRoute.ProjectPage -> ProjectSettingsPage(route.projectID)
        is SettingsRoute.WorktreeSetup -> WorktreeSetupPage(route.projectID)
        is SettingsRoute.BranchNames -> BranchNamesPage(route.serverID)
        is SettingsRoute.Writer -> WriterPage(route.serverID, route.purpose)
        is SettingsRoute.WriterEffort -> WriterEffortPage(route.serverID, route.purpose)
        SettingsRoute.AddProject -> CommandPanel(LocalStore.current.addProjectPage, inStack = true, onLeave = LocalSettingsNavigator.current.pop)
        is SettingsRoute.ProjectIcon -> CommandPanel(PanelPage.Icon(route.projectID), inStack = true, onLeave = LocalSettingsNavigator.current.pop)
        SettingsRoute.GatewayLog -> GatewayLogPage()
        is SettingsRoute.GatewayRequest -> GatewayRequestPage(route.entry)
        SettingsRoute.McpServerActivity -> McpServerActivityPage()
        is SettingsRoute.VoiceModels -> VoiceModelsPage(route.machine)
        is SettingsRoute.VoiceProvider -> VoiceProviderPage(route.server, route.provider)
        is SettingsRoute.VoiceProviderServers -> VoiceProviderServersPage(route.provider)
        is SettingsRoute.VoiceWords -> VoiceWordsPage(route.projectID)
    }
}

/** A page with its bar: what leads it, its title in the middle, and what it does at its end. */
@Composable
fun SettingsScreen(title: String, trailing: (@Composable () -> Unit)? = null, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        SettingsBar(title, trailing)
        Box(Modifier.fillMaxWidth().weight(1f)) { content() }
    }
}

@Composable
fun SettingsBar(title: String, trailing: (@Composable () -> Unit)? = null, subtitle: String? = null) {
    val back = LocalBarBack.current
    SheetBar(title, subtitle = subtitle, back = back, trailing = trailing?.let { { it() } })
}

private val sectionGroups = listOf(
    listOf(SettingsSection.General, SettingsSection.Notifications),
    listOf(SettingsSection.Accounts, SettingsSection.Servers, SettingsSection.AgentGateway, SettingsSection.McpGateway, SettingsSection.Projects),
    listOf(SettingsSection.PullRequests, SettingsSection.TextGeneration, SettingsSection.Voice),
    listOf(SettingsSection.Integrations),
)

/**
 * The settings' sections in groups, each pushing its page, or selected beside it on a wide sheet.
 * While a search is typed, the groups it finds take their place.
 */
@Composable
private fun SettingsSections(selected: SettingsSection?, choose: (SettingsSection) -> Unit) {
    val store = LocalStore.current
    val focus = remember { FocusRequester() }
    DisposableEffect(Unit) {
        val before = DemoHooks.search
        DemoHooks.search = { text ->
            focus.requestFocus()
            store.settingsQuery = text
        }
        onDispose {
            DemoHooks.search = before
            KeyboardFocus.editable = false
        }
    }
    LaunchedEffect(SettingsPath.focusesSearch) {
        if (!SettingsPath.focusesSearch) return@LaunchedEffect
        SettingsPath.focusesSearch = false
        withFrameNanos {}
        runCatching { focus.requestFocus() }
    }
    val keyboardWithKeys = LocalConfiguration.current.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
    val query = store.settingsQuery
    val found = remember(query) { SettingsEntry.matching(query) }
    /** The result the arrow keys are on, which Enter opens; the first again whenever the query changes. */
    val highlighted = remember(query) { Highlight() }
    fun open(entry: SettingsEntry) {
        store.openFoundSetting(entry)
        choose(entry.section)
    }
    SettingsScreen("Settings") {
        Column(Modifier.fillMaxSize()) {
            SettingsSearchField(
                "Search", query, { store.settingsQuery = it }, focus,
                Modifier.steers(highlighted) { found.size },
                onSubmit = { found.getOrNull(highlighted.index)?.let(::open) },
            )
            if (query.isEmpty()) {
                SettingsList(Modifier.weight(1f)) {
                    signIns(store.signIns, store::open)
                    for (sections in sectionGroups) group {
                        for (section in sections) row { SectionRow(section, selected, choose) }
                    }
                }
            } else {
                Results(query, found, highlighted.index.takeIf { keyboardWithKeys }, Modifier.weight(1f), ::open)
            }
        }
    }
}

@Composable
private fun SectionRow(section: SettingsSection, selected: SettingsSection?, choose: (SettingsSection) -> Unit) {
    if (selected == null) {
        SettingsLink({ choose(section) }) {
            SettingsTile(section.symbol)
            RowText(section.title)
        }
        return
    }
    HighlightButton({ choose(section) }, Modifier.fillMaxWidth(), radius = 0.dp, selected = selected == section) {
        SettingsRow {
            SettingsTile(section.symbol)
            RowText(section.title)
        }
    }
}

/** What the search found, the `highlighted` one lit as the keys' and scrolled into sight; none without a keyboard with keys. */
@Composable
private fun Results(query: String, found: List<SettingsEntry>, highlighted: Int?, modifier: Modifier, open: (SettingsEntry) -> Unit) {
    val palette = LocalPalette.current
    if (found.isEmpty()) return EmptyNote("No settings found", modifier)
    SettingsList(modifier) {
        group {
            found.forEachIndexed { index, entry -> row {
                val keyed = index == highlighted
                val requester = remember { BringIntoViewRequester() }
                LaunchedEffect(keyed) {
                    if (keyed) requester.bringIntoView()
                }
                SettingsPressRow({ open(entry) }, Modifier.bringIntoViewRequester(requester), lit = keyed) {
                    SettingsTile(entry.section.symbol)
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        RowText(entry.title, color = palette.foreground)
                        Text(entry.section.title, size = NOTE_TEXT, color = palette.mutedForeground)
                    }
                }
            } }
        }
    }
}

/** A page's search, above its list. `onSubmit` runs on Enter and the keyboard's search key. */
@Composable
fun SettingsSearchField(
    prompt: String,
    text: String,
    onTextChange: (String) -> Unit,
    focus: FocusRequester? = null,
    modifier: Modifier = Modifier,
    onSubmit: (() -> Unit)? = null,
) {
    InputField(
        prompt, text, onTextChange, modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(top = 4.dp),
        icon = Symbol.Search, size = ControlSize.Large, clearable = true, focusRequester = focus,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), onSubmit = onSubmit,
    )
}
