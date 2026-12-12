package app.motile.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.motile.LocalStore
import app.motile.core.Agent
import app.motile.core.Gateway
import app.motile.core.GatewayEnroll
import app.motile.core.GatewayAccount
import app.motile.core.GatewaySignIn
import app.motile.core.GatewayView
import app.motile.core.SettingsSection
import app.motile.core.ThreadInfo
import app.motile.core.Time
import app.motile.layout.KeyboardFocus
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Opacity
import app.motile.theme.Radius
import app.motile.theme.ShadowSize
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.theme.iconSize
import app.motile.theme.shadow
import app.motile.ui.ActionButton
import app.motile.ui.ActionMenu
import app.motile.ui.beside
import app.motile.ui.AgentIcon
import app.motile.ui.ButtonVariant
import app.motile.ui.Chip
import app.motile.ui.standingPastLine
import app.motile.ui.CloseModal
import app.motile.ui.CommandBox
import app.motile.ui.CopyButton
import app.motile.ui.InputField
import app.motile.ui.InputVariant
import app.motile.ui.LocalCloseModal
import app.motile.ui.Modal
import app.motile.ui.SheetSurface
import app.motile.ui.Spinner
import app.motile.ui.Switch
import app.motile.ui.Text
import app.motile.usage.limitRows
import kotlinx.coroutines.delay

/** What the gateway's pages say, on more than one page. */
internal object GatewayText {
    const val absent = "Runs on a machine that is always on"
    const val agentCaption = "Holds your Claude Code and Codex accounts. Every server's Gateway accounts use them."
    const val mcpCaption = "Signs in to each MCP server once. Every agent on every server and account gets its tools."

    /** What the gateway runs, as its add sheet says. */
    const val image = "ghcr.io/motileapp/motile-gateway:latest"

    /** How the user updates the gateway, which Motile can't: it runs where they deployed it. */
    const val updateHow = "Motile can't update a gateway you deployed. Redeploy it with the newest image:"
    const val upToDate = "Your gateway is up to date."

    fun releaseNotes(latest: String) = "https://github.com/motileapp/motile/releases/tag/v$latest"
}

/** Its version, and whether a newer one is out: "v0.1.267 · v0.1.300 is available". */
fun GatewayView.versionText(latest: String?): String? {
    val version = version ?: return null
    if (latest == null) return "v$version"
    if (!behind(latest)) return "v$version · Up to date"
    return "v$version · v$latest is available"
}

/**
 * Settings → Agent Gateway: the account's gateway, its accounts by agent with their limits and its
 * requests. The core follows the gateway while the page shows.
 */
@Composable
fun AgentGatewayPage() {
    val store = LocalStore.current
    val gateway = store.gateway
    val view = gateway.view
    val navigator = LocalSettingsNavigator.current
    var adding by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<GatewayAccount?>(null) }
    var removal by remember { mutableStateOf<Removal?>(null) }
    var pickingThread by remember { mutableStateOf(false) }
    var updating by remember { mutableStateOf(false) }
    DisposableEffect(gateway) {
        gateway.watch(true)
        onDispose { gateway.watch(false) }
    }
    SettingsList(target = store.settingsTarget, reached = { store.settingsTarget = null }) {
        gatewayHeader(view, GatewayText.agentCaption, add = {
            gateway.startAdding()
            adding = true
        }, update = { updating = true }) { removal = Removal.OfGateway(it) }
        if (!view.exists) return@SettingsList
        for (agent in Agent.throughGateway) accounts(agent, view, gateway, rename = { renaming = it }) { removal = Removal.OfGatewayAccount(it) }
        group("gateway-log", header = "Log", footer = view.capture.text) {
            row {
                SettingsLink({
                    gateway.log.reload()
                    navigator.push(SettingsRoute.GatewayLog)
                }) { RowText("Request Log", Modifier.weight(1f), maxLines = 1) }
            }
            row { SettingsPressRow({ gateway.captureNext() }) { SettingsActionLabel("Capture the Next 20 Requests", Symbol.CircleDot) } }
            row { SettingsPressRow({ pickingThread = true }) { SettingsActionLabel("Capture a Thread", Symbol.MessageSquareText) } }
            if (view.capture.on) row { SettingsButton("Stop Capturing", destructive = true) { gateway.stopCapturing() } }
        }
    }
    Modal(adding, onDismiss = { adding = false }) { AddGatewaySheet() }
    Modal(updating, onDismiss = { updating = false }) { GatewayUpdateSheet(store.updater.latest ?: "") }
    Modal(view.signIn, onDismiss = { gateway.cancelSignIn() }) { SignInSheet(it) }
    Modal(pickingThread, onDismiss = { pickingThread = false }) { CaptureThreadSheet() }
    renaming?.let { account -> RenameAccountDialog(account) { renaming = null } }
    ConfirmsRemoval(removal) { removal = null }
}

/**
 * The gateway's group, at the top of both its pages: the gateway and how the client stands with it, or
 * what one is and the way to add it, with what the page does with it under the group.
 */
internal fun SettingsGroups.gatewayHeader(view: GatewayView, caption: String, add: () -> Unit, update: () -> Unit, remove: (String) -> Unit) {
    group("gateway", header = "Gateway", footer = caption) {
        if (!view.exists) {
            row { SettingsRow { SettingsItem("No gateway", GatewayText.absent, lines = Int.MAX_VALUE, picture = { SettingsTile(Symbol.Waypoints) }) } }
            row { SettingsPressRow(add) { SettingsActionLabel("Add a Gateway", Symbol.Plus) } }
            return@group
        }
        val name = view.name ?: "Gateway"
        row { Header(view, name, add) { remove(name) } }
        if (view.version != null) row { VersionRow(view, update) }
    }
}

/** The gateway's name, how the client stands with it and what went wrong, with its menu: another gateway in its place, or its removal. */
@Composable
private fun Header(view: GatewayView, name: String, add: () -> Unit, remove: () -> Unit) {
    val error: (@Composable () -> Unit)? = view.error?.let { error -> { Text(error, size = NOTE_TEXT, color = LocalPalette.current.warning) } }
    SettingsRow {
        SettingsItem(name, view.statusText, footer = error, picture = { SettingsTile(Symbol.Waypoints) })
        ActionMenu(icon = Symbol.Ellipsis, help = "What to do with $name") {
            item("Replace with a New Gateway", Symbol.RefreshCw, run = add)
            divider()
            item("Remove Gateway", Symbol.Trash2, destructive = true, run = remove)
        }
    }
}

/** The gateway's version, with the way to the sheet that says how to update it while a newer one is out. */
@Composable
private fun VersionRow(view: GatewayView, update: () -> Unit) {
    val latest = LocalStore.current.updater.latest
    SettingsRow {
        SettingsItem(view.versionText(latest) ?: "", null)
        if (latest != null && view.behind(latest)) ActionButton("Update", variant = ButtonVariant.Secondary, size = ControlSize.Regular, onClick = update)
    }
}

/** An agent's accounts, a card each with its limits, and the way to add another. */
private fun SettingsGroups.accounts(agent: Agent, view: GatewayView, gateway: Gateway, rename: (GatewayAccount) -> Unit, remove: (GatewayAccount) -> Unit) {
    val accounts = view.accounts(agent)
    group(if (agent == Agent.Claude) "gateway-accounts" else "gateway-accounts-${agent.raw}", headerContent = { AgentHeader(agent) }) {
        row { SignInRow("Add ${agent.title} Account", agent, gateway, Symbol.Plus) }
    }
    accounts.forEach { account ->
        group("gateway-account/${account.id}") {
            row { AccountRow(account, accounts.size, gateway, rename = { rename(account) }) { remove(account) } }
            row { SwitchRow(account, gateway) }
            if (account.status == GatewayAccount.Status.SignInAgain) row { SignInRow("Sign In Again", agent, gateway, Symbol.CircleUser, again = account.id) }
            limitRows(account.windows, account.resets, account.note, dimmed = !account.enabled)
        }
    }
}

@Composable
private fun AgentHeader(agent: Agent) {
    val palette = LocalPalette.current
    Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
        AgentIcon(agent, size = iconSize(text = NOTE_TEXT))
        Text(agent.title, size = NOTE_TEXT, weight = FontWeight.Medium, color = palette.mutedForeground, maxLines = 1)
    }
}

/** Starts a sign-in of the agent on the gateway, waiting while it starts. */
@Composable
private fun SignInRow(title: String, agent: Agent, gateway: Gateway, symbol: Symbol, again: String? = null) {
    SettingsPressRow({ gateway.signIn(agent, again) }, enabled = gateway.startingSignIn == null) {
        SettingsActionLabel(title, symbol)
        Spacer(Modifier.weight(1f))
        if (gateway.startingSignIn == agent) Spinner(IconSize.Xl)
    }
}

/** An account: its agent and name, how it stands, who is signed in, the threads on it and its menu. */
@Composable
private fun AccountRow(account: GatewayAccount, count: Int, gateway: Gateway, rename: () -> Unit, remove: () -> Unit) {
    val palette = LocalPalette.current
    SettingsRow {
        // As tall as an MCP server's row, which has a tile beside the same two lines.
        AccountLines(account, Modifier.weight(1f).padding(vertical = 6.dp))
        ActionMenu(icon = Symbol.Ellipsis, help = "More") {
            item("Rename Account", Symbol.Pencil, run = rename)
            submenu(account.priorityText, Symbol.ListFilter) {
                for (number in 1..maxOf(count, account.priority + 1)) {
                    item("Priority $number", checked = account.priority == number - 1) { gateway.setPriority(account, number - 1) }
                }
            }
            item("Sign In Again", Symbol.CircleUser) { gateway.signIn(account.agent, account.id) }
            divider()
            item("Remove Account", Symbol.Trash2, destructive = true, run = remove)
        }
    }
}

/** The account's switch, on a row of its own under its name, which a phone has no room beside. */
@Composable
private fun SwitchRow(account: GatewayAccount, gateway: Gateway) {
    SettingsRow {
        SettingsItem("In rotation", "The gateway can use this account", lines = Int.MAX_VALUE)
        Switch(account.enabled, { gateway.setEnabled(account, it) })
    }
}

/** The account's name with its badges beside it, which keep their width: the name is cut short instead.
 * "Next" keeps its place while it is hidden, so that it never moves what is around it. */
@Composable
private fun AccountLines(account: GatewayAccount, modifier: Modifier) {
    val palette = LocalPalette.current
    val tone = account.status.tone()
    val who = listOfNotNull(account.email, account.plan, account.threadsText).joinToString(" · ")
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            AgentIcon(account.agent, size = iconSize(text = ROW_TEXT))
            RowText(account.name, Modifier.weight(1f, fill = false), color = palette.foreground, maxLines = 1)
            account.statusText?.let { Chip(it, Modifier.standingPastLine(), tone = tone, compact = true) }
            Chip("Next", Modifier.standingPastLine().alpha(if (account.next) 1f else 0f), tone = palette.primary, compact = true)
        }
        if (who.isNotEmpty()) Text(who, size = NOTE_TEXT, color = palette.mutedForeground, maxLines = 1)
    }
}

@Composable
private fun GatewayAccount.Status.tone(): Color? {
    val palette = LocalPalette.current
    return when (this) {
        GatewayAccount.Status.SignInAgain -> palette.warning
        GatewayAccount.Status.Resting -> palette.pending
        GatewayAccount.Status.Ready, GatewayAccount.Status.Off -> null
    }
}

/** Renames an account, as iOS's alert with a field does. */
@Composable
private fun RenameAccountDialog(account: GatewayAccount, onDismiss: () -> Unit) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    var name by remember(account.id) { mutableStateOf(account.name) }
    val field = remember { FocusRequester() }
    val shape = RoundedCornerShape(Radius.xl)
    fun rename() {
        if (name.isBlank()) return
        store.gateway.rename(account, name)
        onDismiss()
    }
    Dialog(onDismissRequest = onDismiss) {
        SheetSurface(CloseModal(onDismiss)) {
            Column(
                Modifier
                    .widthIn(max = 420.dp)
                    .shadow(ShadowSize.Xl, shape, Opacity.ShadowStrongest)
                    .background(palette.background, shape)
                    .border(1.dp, palette.border, shape)
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Text("Rename Account", size = TextSize.Lg, weight = FontWeight.SemiBold)
                InputField(
                    "Name", name, { name = it }, Modifier.fillMaxWidth(), size = ControlSize.Large, focusRequester = field,
                    onSubmit = ::rename, ready = name.isNotBlank(),
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    ActionButton("Cancel", variant = ButtonVariant.Ghost, size = ControlSize.Large, margin = beside(end = 8.dp), onClick = onDismiss)
                    ActionButton("Save", variant = ButtonVariant.Primary, size = ControlSize.Large, disabled = name.isBlank(), onClick = ::rename)
                }
            }
        }
    }
    LaunchedEffect(Unit) { runCatching { field.requestFocus() } }
    DisposableEffect(Unit) { onDispose { KeyboardFocus.editable = false } }
}

/** A sheet's bar with the way to close it. */
@Composable
internal fun SheetTitle(title: String, subtitle: String? = null) {
    val close = LocalCloseModal.current
    CompositionLocalProvider(LocalBarBack provides null) { SettingsBar(title, subtitle = subtitle) }
}

/**
 * How to run a new gateway and the command that links it to the account. It closes once the gateway
 * joins.
 */
@Composable
internal fun AddGatewaySheet() {
    val gateway = LocalStore.current.gateway
    val close = LocalCloseModal.current
    DisposableEffect(gateway) { onDispose { gateway.stopAdding() } }
    LaunchedEffect(gateway.joined) { if (gateway.joined) close() }
    val enroll = gateway.enroll
    val replaced = gateway.view.name.takeIf { gateway.replacing != null }
    Column(Modifier.fillMaxSize()) {
        SheetTitle(if (replaced == null) "Add a Gateway" else "Replace Your Gateway")
        SettingsList(Modifier.weight(1f)) {
            group(bare = true, failure = gateway.enrollError.takeIf { enroll == null }) { row { EnrollStatus(enroll, gateway, replaced != null) } }
            if (enroll == null) return@SettingsList
            steps(enroll.steps)
            group(header = "Command", bare = true) {
                row { CommandBox(enroll.command, Modifier.fillMaxWidth(), spans = enroll.spans) }
            }
        }
    }
}

/** A sheet's steps, numbered. */
private fun SettingsGroups.steps(steps: List<String>) {
    group(header = "Steps") {
        steps.forEachIndexed { index, step ->
            row {
                SettingsRow {
                    Text("${index + 1}", style = Theme.uiDigits(ROW_TEXT, FontWeight.Medium), color = LocalPalette.current.mutedForeground)
                    RowText(step, Modifier.weight(1f))
                }
            }
        }
    }
}

/**
 * How to update the gateway to `latest`. Motile can't: the user deployed it where Motile doesn't reach,
 * so this says how, as the add sheet said how to run it.
 */
@Composable
internal fun GatewayUpdateSheet(latest: String) {
    val view = LocalStore.current.gateway.view
    val upToDate = !view.behind(latest)
    Column(Modifier.fillMaxSize()) {
        SheetTitle("Update Your Gateway")
        SettingsList(Modifier.weight(1f)) {
            group { row { SettingsRow { RowText(if (upToDate) GatewayText.upToDate else GatewayText.updateHow, Modifier.weight(1f)) } } }
            if (!upToDate) {
                group(bare = true) {
                    row { CommandBox(GatewayText.image, Modifier.fillMaxWidth()) }
                }
            }
            group {
                row { SettingsPressRow({ Platform.open(GatewayText.releaseNotes(latest)) }) { SettingsActionLabel("What's New in v$latest", Symbol.SquareArrowOutUpRight) } }
            }
        }
    }
}

/** How long the code still works while the gateway is awaited, or the way to a new one. */
@Composable
private fun EnrollStatus(enroll: GatewayEnroll?, gateway: Gateway, replacing: Boolean) {
    val palette = LocalPalette.current
    val now by produceState(Time.now()) {
        while (true) {
            delay(1000)
            value = Time.now()
        }
    }
    Column(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (enroll == null) {
            if (gateway.enrollPending) Spinner(IconSize.Xl, color = palette.mutedForeground)
            else ActionButton("Try Again") { gateway.makeCode() }
            return@Column
        }
        if (enroll.isExpired(now)) {
            Text("The code has expired", size = TextSize.Sm, color = palette.mutedForeground)
            ActionButton("New Code", pending = gateway.enrollPending) { gateway.makeCode() }
            return@Column
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Spinner(iconSize(text = TextSize.Sm), color = palette.mutedForeground)
            Text(if (replacing) "Waiting for your new gateway" else "Waiting for your gateway", size = TextSize.Sm, color = palette.mutedForeground)
        }
        Text("Works for ${enroll.timeLeft(now)}", style = Theme.uiDigits(TextSize.Xs), color = palette.mutedStrongerForeground)
    }
}

/**
 * An account's sign-in: Claude's page shows a code to paste here; Codex's takes the code shown here and
 * adds the account once the user approves it. Closing the sheet drops the sign-in.
 */
@Composable
private fun SignInSheet(signIn: GatewaySignIn) {
    val gateway = LocalStore.current.gateway
    val palette = LocalPalette.current
    var code by remember { mutableStateOf("") }
    fun finish() {
        if (code.isBlank() || signIn.waiting) return
        gateway.finishSignIn(code)
    }
    Column(Modifier.fillMaxSize()) {
        SheetTitle(signIn.title, signIn.account)
        SettingsList(Modifier.weight(1f)) {
            if (signIn.needsCode) {
                group(footer = signIn.text, failure = signIn.error) {
                    row { CommandBox(signIn.url, Modifier.fillMaxWidth(), link = signIn.url, open = gateway::openPage) }
                    row {
                        FieldRow {
                            Box(Modifier.weight(1f).height(ControlSize.Large.height)) {
                                InputField(
                                    "Paste the code", code, { code = it }, variant = InputVariant.Bare, size = ControlSize.Large, monospaced = true,
                                    keyboardOptions = plainKeyboard.copy(imeAction = ImeAction.Done), onSubmit = ::finish,
                                    ready = code.isNotBlank() && !signIn.waiting,
                                )
                            }
                            ActionButton("Sign In", variant = ButtonVariant.Primary, pending = signIn.waiting, disabled = code.isBlank(), onClick = ::finish)
                        }
                    }
                }
                return@SettingsList
            }
            signIn.userCode?.let { userCode ->
                group(bare = true) {
                    row {
                        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
                            Text(userCode, style = Theme.uiMono(TextSize.Xxl, FontWeight.SemiBold), color = palette.foreground)
                            CopyButton("Copy the code") { Platform.copy(userCode) }
                        }
                    }
                }
            }
            group(footer = signIn.text, failure = signIn.error) {
                if (signIn.error == null) row {
                    SettingsRow {
                        Spinner(IconSize.Xl, color = palette.mutedForeground)
                        RowText("Waiting for you to approve it", color = palette.mutedForeground)
                    }
                }
                row { CommandBox(signIn.url, Modifier.fillMaxWidth(), link = signIn.url, open = gateway::openPage) }
                if (signIn.error != null) row { SignInRow("Start Again", signIn.agent, gateway, Symbol.RotateCw, again = signIn.again) }
            }
        }
    }
}

/** The threads of the account's servers to capture every request of, the latest first, found by their titles. */
@Composable
private fun CaptureThreadSheet() {
    val store = LocalStore.current
    val close = LocalCloseModal.current
    var query by remember { mutableStateOf("") }
    val servers = store.servers.associateBy { it.id }
    val threads = store.allThreads
        .filter { it.serverID in servers && (query.isBlank() || it.title.contains(query.trim(), ignoreCase = true)) }
        .sortedByDescending { it.updatedAt }
        .take(MOST_THREADS_LISTED)
    fun capture(thread: ThreadInfo) {
        store.gateway.captureThread(thread)
        close()
    }
    Column(Modifier.fillMaxSize()) {
        SheetTitle("Capture a Thread")
        InputField(
            "Search", query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(top = 4.dp),
            icon = Symbol.Search, size = ControlSize.Large, clearable = true,
        )
        SettingsList(Modifier.weight(1f)) {
            if (threads.isEmpty()) return@SettingsList note(if (query.isBlank()) "No threads yet" else "No matches")
            group {
                for (thread in threads) row {
                    SettingsPressRow({ capture(thread) }) { SettingsItem(thread.title, servers[thread.serverID]?.shortName ?: "") }
                }
            }
        }
    }
}

private const val MOST_THREADS_LISTED = 60

/** Opens the gateway's page from elsewhere in the settings. */
fun openGatewaySettings(open: (SettingsSection) -> Unit) = open(SettingsSection.AgentGateway)
