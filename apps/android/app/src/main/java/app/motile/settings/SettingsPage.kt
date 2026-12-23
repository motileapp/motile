package app.motile.settings

import app.motile.sidebar.AppUpdateRow
import app.motile.core.AppUpdater
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.motile.LocalCloseSheet
import app.motile.LocalStore
import app.motile.core.Agent
import app.motile.core.AgentAccount
import app.motile.core.AgentRelease
import app.motile.core.AllServers
import app.motile.core.AppStore
import app.motile.core.OpenSettings
import app.motile.core.Appearance
import app.motile.core.Integration
import app.motile.core.LinksCanvas
import app.motile.core.Server
import app.motile.core.ServerIcon
import app.motile.core.SettingsSection
import app.motile.core.WriterPurpose
import app.motile.core.loadBotFaces
import app.motile.core.logDescription
import app.motile.core.matching
import app.motile.layout.KeyboardFocus
import app.motile.core.turnChangesDescription
import app.motile.core.workingShelfDescription
import app.motile.sidebar.SnoozeTimes
import app.motile.sidebar.snoozeTimes
import app.motile.sidebar.snoozeTimesChanged
import app.motile.ui.TimeField
import java.time.LocalTime
import app.motile.core.autoArchiveChoices
import app.motile.core.autoArchiveDescription
import app.motile.core.autoArchiveLabel
import app.motile.core.pullDefaultBranchCaption
import app.motile.onboarding.ConnectServerView
import app.motile.platform.Platform
import app.motile.platform.scaled
import app.motile.theme.TextSize
import app.motile.thread.ChoiceList
import app.motile.thread.effortSymbol
import app.motile.transcript.MediaFiles
import app.motile.sidebar.ServerUpdateStatus
import app.motile.theme.iconSize
import app.motile.theme.IconSize
import app.motile.theme.ControlSize
import app.motile.platform.Symbol
import app.motile.theme.LocalPalette
import app.motile.theme.Radius
import app.motile.theme.SurfaceBox
import app.motile.theme.Theme
import app.motile.ui.SheetBarButton
import app.motile.ui.ActionButton
import app.motile.ui.AgentIcon
import app.motile.ui.BotFace
import app.motile.ui.ContextMenuArea
import app.motile.ui.ButtonVariant
import app.motile.ui.Icon
import app.motile.ui.Modal
import app.motile.ui.MenuPopup
import app.motile.ui.ProjectIcon
import app.motile.ui.Spinner
import app.motile.ui.Switch
import app.motile.ui.EmptyNote
import app.motile.ui.Text
import app.motile.ui.pressPosition
import app.motile.ui.rememberMenuState

/** One section of the settings as a list of the system's groups, scrolled to the group a search picked. */
@Composable
fun SettingsPage(section: SettingsSection) {
    if (section == SettingsSection.AgentGateway) return AgentGatewayPage()
    if (section == SettingsSection.McpGateway) return McpGatewayPage()
    if (section == SettingsSection.Projects) return ProjectsPage()
    if (section == SettingsSection.Notifications) return NotificationsPage()
    if (section == SettingsSection.Voice) return VoicePage()
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    var edited by remember { mutableStateOf<EditedAccount?>(null) }
    var removal by remember { mutableStateOf<Removal?>(null) }
    val links = if (section == SettingsSection.Servers) rememberLinksCanvas() else null
    LaunchedEffect(Unit) { store.refreshMediaStorage() }
    SettingsList(target = store.settingsTarget, reached = { store.settingsTarget = null }) {
        when (section) {
            SettingsSection.General -> general(store) { removal = it }
            SettingsSection.Servers -> servers(store, navigator, links) { removal = it }
            SettingsSection.Accounts -> agentAccounts(store, edit = { server, account, signsIn -> edited = EditedAccount(server, account, signsIn) }) { removal = it }
            SettingsSection.TextGeneration -> textGeneration(store, navigator)
            SettingsSection.PullRequests -> pullRequests(store)
            SettingsSection.Integrations -> integrations(store)
            SettingsSection.Notifications, SettingsSection.Voice, SettingsSection.AgentGateway, SettingsSection.McpGateway, SettingsSection.Projects, SettingsSection.Keyboard -> Unit
        }
    }
    ConfirmsRemoval(removal) { removal = null }
    links?.let { LinksFullScreen(it) }
    Modal(edited, onDismiss = { edited = null }) { AgentAccountSheet(it.server, it.account, it.signsIn) }
}

private fun SettingsGroups.general(store: AppStore, remove: (Removal) -> Unit) {
    group("account", header = "Account") {
        row {
            SettingsLabeled("Signed in as", if (store.account.signedIn) store.account.email else "Not signed in", TextOverflow.MiddleEllipsis)
        }
        if (store.account.signedIn) row { SettingsButton("Sign Out", destructive = true) { store.signOut() } }
    }
    group("appearance", header = "Appearance") {
        row("appearance") { SettingsPicker("Theme", Appearance.entries.map { it.label to it }, Appearance.chosen) { Appearance.choose(it) } }
    }
    group("messages", header = "Messages", footer = steersDescription(store.steers)) {
        row("messages") { SettingsPicker("Sent while the agent works", listOf("Queue" to false, "Steer" to true), store.steers, onSelect = store::changeSteers) }
    }
    group("working-shelf", header = "Sidebar") {
        row("working-shelf") {
            SettingsRow {
                SettingsItem("Working shelf", workingShelfDescription, lines = Int.MAX_VALUE)
                Switch(store.workingShelf, store::changeWorkingShelf)
            }
        }
    }
    group("auto-archive", header = "Threads", footer = autoArchiveDescription) {
        row("auto-archive") {
            SettingsPicker("Archive read threads", autoArchiveChoices.map { autoArchiveLabel(it) to it }, store.autoArchiveDays, onSelect = store::changeAutoArchiveDays)
        }
    }
    snooze(store, remove)
    group("turn-changes", header = "Transcript") {
        row("turn-changes") {
            SettingsRow {
                SettingsItem("Turn changes", turnChangesDescription, lines = Int.MAX_VALUE)
                Switch(store.showsTurnChanges, store::changeShowsTurnChanges)
            }
        }
    }
    group("storage", header = "Storage", footer = "Kept on this ${Platform.device} so threads open with them. Your servers keep them all.") {
        row("storage") { SettingsLabeled("Images and videos", store.mediaStorageUsed) }
        row {
            SettingsButton("Clear Images and Videos", destructive = true, enabled = (store.mediaStorage?.used ?: 0) > 0) { store.clearMedia() }
        }
    }
    store.logFile?.let { logFile ->
        group("log", header = "Troubleshooting", footer = logDescription) {
            row { SettingsButton("Share Log") { MediaFiles.share(logFile, "motile-log.txt") } }
        }
    }
    group("updates", header = "Updates") {
        row { SettingsLabeled("Version", store.updater.current) }
        row { SettingsButton("Check for Updates", enabled = !store.updater.checking) { store.updater.check(asked = true) } }
        if (store.updater.state != AppUpdater.State.Idle || store.updater.checking) row {
            SettingsRow { AppUpdateRow(store.updater, Modifier.weight(1f), variant = ButtonVariant.Outline) }
        }
    }
}

/** When the snooze menus' days wake, and the way back to Motile's own times once they are others. */
private fun SettingsGroups.snooze(store: AppStore, remove: (Removal) -> Unit) {
    val times = store.snoozeTimes
    group("snooze", header = "Snooze", footer = SnoozeTimes.CAPTION) {
        row { SnoozeTimeRow("Tomorrow", times.tomorrow) { store.snoozeTimes = times.copy(tomorrow = it) } }
        row { SnoozeTimeRow("Next Week (Monday)", times.nextWeek) { store.snoozeTimes = times.copy(nextWeek = it) } }
        if (store.snoozeTimesChanged) row { SettingsButton("Reset", destructive = true) { remove(Removal.OfSnoozeTimes) } }
    }
}

@Composable
private fun SnoozeTimeRow(day: String, time: LocalTime, onPick: (LocalTime) -> Unit) {
    SettingsRow {
        RowText(day, Modifier.weight(1f))
        TimeField(time, onPick)
    }
}

private fun SettingsGroups.servers(store: AppStore, navigator: SettingsNavigator, links: LinksCanvas?, remove: (Removal) -> Unit) {
    group("servers") {
        row { SettingsLink({ navigator.push(SettingsRoute.AddServer) }) { SettingsActionLabel("Add Server", Symbol.Plus) } }
        for (server in store.servers) row {
            SettingsLink({ navigator.push(SettingsRoute.ServerPage(server.id)) }) { ServerSummary(server) }
        }
    }
    links?.let { links(it) }
    backup(store, navigator, remove)
    relay(store, navigator, remove)
    autoUpdating(store)
    continuing(store)
    accountSwitching(store)
    computerUse(store)
    answeringDialogs(store)
    fullDiskAccess(store)
    group("removed-servers", header = "Unlinked") {
        for (server in store.removedServers) row {
            SettingsLink({ navigator.push(SettingsRoute.ServerPage(server.id, removed = true)) }) {
                SettingsItem(server.name, if (server.deleting) "Deleting" else "Its threads stay readable from the copies") { SettingsTile(server.icon.symbol) }
            }
        }
    }
}

/** Whether each server installs each new release by itself. */
private fun SettingsGroups.autoUpdating(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.autoUpdate != null }
    if (servers.isEmpty()) return
    toggles(
        "auto-update", "Update Automatically", servers, toggle = "Update automatically",
        caption = "A server installs each new release of Motile and of its agents as it comes out, and restarts once no agent works there.",
        all = allServers(store, AllServers::autoUpdate) { copy(autoUpdate = it) },
        isOn = { it.autoUpdate == true },
    ) { server, on -> store.setAutoUpdate(on, server) }
}

/** What each server goes on with by itself: threads whose usage limit reset, and threads a restart cut off. */
private fun SettingsGroups.continuing(store: AppStore) {
    val continuing = store.servers.filter { it.state == Server.State.Connected && store.canChooseRestart(it) }
    if (continuing.isEmpty()) return
    toggles(
        "continue-limits", "Continue After Usage Limits", continuing, toggle = "Continue after usage limits",
        caption = "A thread whose agent reached its usage limit goes on once the limit resets.",
        all = allServers(store, AllServers::continueAfterLimits) { copy(continueAfterLimits = it) },
        isOn = { it.continueAfterLimits },
    ) { server, on -> store.setContinueSettings(afterLimits = on, afterRestarts = server.continueAfterRestarts, server = server) }
    toggles(
        "continue-restarts", "Continue After Restarts", continuing, toggle = "Continue after restarts",
        caption = "When your server comes back from a restart, agents that were working carry on.",
        all = allServers(store, AllServers::continueAfterRestarts) { copy(continueAfterRestarts = it) },
        isOn = { it.continueAfterRestarts },
    ) { server, on -> store.setContinueSettings(afterLimits = server.continueAfterLimits, afterRestarts = on, server = server) }
}

/** Which account of its agent each server's threads take by themselves: new threads, and threads whose account reached its usage limit. */
private fun SettingsGroups.accountSwitching(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.keepsAccountSwitching }
    if (servers.isEmpty()) return
    toggles(
        "pick-account", "Pick the Account for New Threads", servers, toggle = "Pick the account for new threads",
        caption = "New threads start on the account with the most room.",
        all = allServers(store, AllServers::pickAccountForNewThreads) { copy(pickAccountForNewThreads = it) },
        isOn = { it.picksAccountForNewThreads },
    ) { server, on -> store.setAccountSwitching(newThreads = on, atLimits = server.switchesAccountsAtLimits, server = server) }
    toggles(
        "switch-accounts", "Switch Accounts at Usage Limits", servers, toggle = "Switch accounts at usage limits",
        caption = "A thread whose account reaches its limit goes on with the account with the most room.",
        all = allServers(store, AllServers::switchAccountsAtLimits) { copy(switchAccountsAtLimits = it) },
        isOn = { it.switchesAccountsAtLimits },
    ) { server, on -> store.setAccountSwitching(newThreads = server.picksAccountForNewThreads, atLimits = on, server = server) }
}

/** A setting turned on for every server, those linked later too, and how to change it. */
private class AllServersSetting(val on: Boolean, val set: (Boolean) -> Unit)

/** Null while no server can keep the settings every server has on. */
private fun allServers(store: AppStore, on: (AllServers) -> Boolean, with: AllServers.(Boolean) -> AllServers): AllServersSetting? {
    val all = store.allServers
    if (!all.available) return null
    return AllServersSetting(on(all)) { store.saveAllServers(all.with(it)) }
}

/** Whether each server's agents can see and use the apps on its screen, and how that stands. */
private fun SettingsGroups.computerUse(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.computerUse != null }
    if (servers.isEmpty()) return
    val caption = "Agents can see and use the apps on the server's screen."
    val all = allServers(store, AllServers::computerUse) { copy(computerUse = it) }
    val locked = all?.on == true
    group("computer-use", header = "Computer Use", footer = caption) {
        if (all != null) row { SettingsToggle("All servers", all.on) { all.set(it) } }
        for (server in servers) {
            val computerUse = server.computerUse ?: continue
            val problem = computerUse.problem
            val on = locked || computerUse.enabled
            row {
                if (problem == null) {
                    SettingsToggle(server.name, on, enabled = !locked) { store.setComputerUse(it, server) }
                } else {
                    SettingsRow {
                        SettingsItem(server.name, problem, lines = Int.MAX_VALUE)
                        Switch(on, { store.setComputerUse(it, server) }, enabled = !locked)
                    }
                }
            }
            computerUse.opens?.let { opens -> row { OpenSettingsButton(opens, server, store) } }
        }
    }
}

/** Whether each server's agents answer the system's dialogs on its screen themselves. */
private fun SettingsGroups.answeringDialogs(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.computerUse != null && it.answerDialogs != null }
    if (servers.isEmpty()) return
    toggles(
        "answer-dialogs", "Answer System Dialogs", servers, toggle = "Answer system dialogs",
        caption = "With computer use on, agents answer system dialogs themselves.",
        all = allServers(store, AllServers::answerDialogs) { copy(answerDialogs = it) },
        isOn = { it.answerDialogs == true },
    ) { server, on -> store.setAnswerDialogs(on, server) }
}

/** The Mac servers whose agents can't read what other apps keep until their program has Full Disk Access, which macOS can't prompt for. */
private fun SettingsGroups.fullDiskAccess(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.fullDiskAccess != null }
    if (servers.isEmpty()) return
    group("full-disk-access", header = "Full Disk Access") {
        for (server in servers) {
            val notice = server.fullDiskAccess ?: continue
            row { SettingsRow { SettingsItem(server.name, notice.message, lines = Int.MAX_VALUE) } }
            row { OpenSettingsButton(notice.opens, server, store) }
        }
    }
}

/** Has the server open the page of System Settings that [opens] names, for whoever is at it. */
@Composable
private fun OpenSettingsButton(opens: OpenSettings, server: Server, store: AppStore) {
    SettingsPressRow({ store.openPrivacySettings(opens, server) }) { SettingsActionLabel(opens.label, Symbol.Settings) }
}

/** The account's own iroh relay, which every device uses in place of Motile's. */
private fun SettingsGroups.relay(store: AppStore, navigator: SettingsNavigator, remove: (Removal) -> Unit) {
    val relay = store.account.relay
    val footer = relay?.let { "Your servers, clients and gateway reach each other through it when they can't connect directly." }
    group("relay", header = "Relay", footer = footer) {
        row {
            SettingsLink({ navigator.push(SettingsRoute.Relay) }) {
                SettingsItem("Relay", relay ?: "Motile's relay", TextOverflow.MiddleEllipsis) { SettingsTile(Symbol.RadioTower) }
            }
        }
        if (relay != null) row { SettingsButton("Reset to Default", destructive = true) { remove(Removal.OfRelay) } }
    }
}

/** The account's S3 bucket, which every server backs up to and syncs through. */
private fun SettingsGroups.backup(store: AppStore, navigator: SettingsNavigator, remove: (Removal) -> Unit) {
    val on = store.backup.bucket != null
    val footer = if (on) "Your servers keep their threads, images and files in it, and sync through it." else store.backup.description
    group("backup", header = "Backup", footer = footer) {
        row {
            SettingsLink({ navigator.push(SettingsRoute.Backup) }) {
                SettingsItem("S3 Bucket", if (on) store.backup.description else "Not set up", TextOverflow.MiddleEllipsis) { SettingsTile(Symbol.CloudUpload) }
            }
        }
        if (on) row { SettingsButton("Turn Off", destructive = true) { remove(Removal.OfBackup) } }
    }
}

private fun SettingsGroups.agentAccounts(store: AppStore, edit: (Server, AgentAccount, Boolean) -> Unit, remove: (Removal) -> Unit) {
    if (store.servers.isEmpty()) return note("Your agents and the accounts they work with are set on each of your servers, once you have one.")
    store.servers.forEachIndexed { index, server ->
        group(
            id = if (index == 0) "agent-accounts" else "agent-accounts/${server.id}",
            headerContent = {
                Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Symbol.Server, iconSize(text = NOTE_TEXT), color = LocalPalette.current.mutedForeground)
                    Text(server.name, size = NOTE_TEXT, weight = FontWeight.Medium, color = LocalPalette.current.mutedForeground, maxLines = 1)
                }
            },
            footer = "Each account keeps its sign-in in a folder of its own. A thread works with one and can move to another. Running agents keep the version they started with.",
        ) {
            for (release in server.agentReleases) row { AgentReleaseRow(release, connected = server.state == Server.State.Connected) { store.updateAgent(release.agent, server) } }
            val reason = server.accountsUnavailable
            if (reason != null) {
                row { SettingsRow { RowText(reason, color = LocalPalette.current.mutedForeground) } }
                return@group
            }
            val installed = Agent.entries.filter { server.agents[it] != null }
            row {
                SettingsPressRow({ edit(server, AgentAccount.new(installed.firstOrNull() ?: Agent.Claude), false) }, enabled = installed.isNotEmpty()) {
                    SettingsActionLabel("Add Account", Symbol.Plus)
                }
            }
            for (account in server.agentAccounts.filter { it.agent in installed && it.pin == null }) row {
                AccountRow(
                    account, isDefault = server.isDefault(account),
                    edit = { if (account.gateway) store.openSettings(SettingsSection.AgentGateway) else edit(server, account, account.needsSignIn) },
                    signIn = { edit(server, account, true) },
                    makeDefault = { store.makeAgentAccountDefault(account, server) }, remove = { remove(Removal.OfAccount(account, server)) },
                )
            }
        }
    }
}

/** An agent's version and what updates or installs it. Held, it offers to copy that command. */
@Composable
private fun AgentReleaseRow(release: AgentRelease, connected: Boolean, update: () -> Unit) {
    val command = release.updateCommand
    val failure: (@Composable () -> Unit)? = release.failure?.let { failure ->
        { Text(failure, style = Theme.uiMono(NOTE_TEXT), color = LocalPalette.current.mutedForeground, maxLines = 4) }
    }
    val row = @Composable {
        SettingsRow {
            SettingsItem(release.agent.title, release.settingsDescription, lines = Int.MAX_VALUE, warning = release.failureWarning, footer = failure) {
                Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) {
                    AgentIcon(release.agent, size = SettingsTile.symbolSize, muted = if (release.version == null) 1f else 0f)
                }
            }
            release.actionTitle?.let { title ->
                ActionButton(
                    title, variant = ButtonVariant.Secondary, size = ControlSize.Regular, pending = release.updating, pendingTitle = release.pendingTitle,
                    disabled = !connected, onClick = update,
                )
            }
        }
    }
    if (command == null) return row()
    ContextMenuArea({ item("Copy ${if (release.version == null) "Install" else "Update"} Command", Symbol.Copy) { Platform.copy(command) } }) { row() }
}

/** An account: pressed it opens to change, held it offers the same, making it its agent's default and its removal. The gateway's opens the gateway's page and is only made default. */
@Composable
private fun AccountRow(account: AgentAccount, isDefault: Boolean, edit: () -> Unit, signIn: () -> Unit, makeDefault: () -> Unit, remove: () -> Unit) {
    val menu = rememberMenuState()
    Box(Modifier.pressPosition(menu)) {
        SettingsPressRow(edit, onLongClick = { menu.openAtPress() }.takeIf { !account.gateway || !isDefault }) {
            SettingsItem(account.settingsTitle, account.settingsDescription(isDefault), proxied = account.gateway, warning = account.signInWarning) {
                Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { AgentIcon(account.agent, size = SettingsTile.symbolSize) }
            }
        }
        MenuPopup(menu) {
            account.signInLabel?.let { item(it, Symbol.CircleUser, run = signIn) }
            if (!account.gateway) item("Edit", Symbol.Pencil, run = edit)
            if (!isDefault) item("Make Default", Symbol.CircleCheck, run = makeDefault)
            if (account.gateway) return@MenuPopup
            divider()
            item("Remove Account", Symbol.Trash2, destructive = true, run = remove)
        }
    }
}

/** The projects the search finds, under the row that adds one. */
@Composable
private fun ProjectsPage() {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    var query by remember { mutableStateOf("") }
    DisposableEffect(Unit) { onDispose { KeyboardFocus.editable = false } }
    val found = store.projects.matching(query)
    Column(Modifier.fillMaxSize()) {
        SettingsSearchField("Search projects", query, { query = it })
        SettingsList(Modifier.weight(1f), target = store.settingsTarget, reached = { store.settingsTarget = null }) {
            group("projects") {
                row {
                    SettingsLink({ navigator.push(SettingsRoute.AddProject) }, enabled = store.servers.isNotEmpty()) { SettingsActionLabel("Add Project", Symbol.Plus) }
                }
                for (project in found) row {
                    SettingsLink({ navigator.push(SettingsRoute.ProjectPage(project.id)) }) {
                        SettingsItem(project.name, project.path, TextOverflow.StartEllipsis) {
                            Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) { ProjectIcon(project, size = SettingsTile.symbolSize) }
                        }
                    }
                }
            }
            if (found.isEmpty() && query.isNotBlank()) group(bare = true) { row { EmptyNote("No projects found") } }
        }
    }
}

private fun SettingsGroups.textGeneration(store: AppStore, navigator: SettingsNavigator) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.protocolVersion >= 4 }
    if (servers.isEmpty()) {
        return note("The model that writes thread titles, branch names, commit messages and pull requests is set on each of your servers, once one is connected.")
    }
    writers("text-model", WriterPurpose.Text, servers, store, navigator)
    writers("dictation-model", WriterPurpose.Dictation, servers.filter { it.picksWriters }, store, navigator)
    val naming = servers.filter { it.protocolVersion >= 6 }
    if (naming.isEmpty()) return
    group(
        "branch-names", header = if (naming.size > 1) "Branch Names" else null,
        footer = "How the writer is told to name the branches it makes.",
    ) {
        for (server in naming) row {
            SettingsLink({ navigator.push(SettingsRoute.BranchNames(server.id)) }) {
                RowText(if (naming.size > 1) server.name else "Branch Names", Modifier.weight(1f), maxLines = 1)
                val custom = server.branchInstructions != server.defaultBranchInstructions
                RowText(if (custom) "Custom" else "Default", color = LocalPalette.current.mutedForeground)
            }
        }
    }
}

/** A writer's model and reasoning: in place with one server, a page for each with more. */
private fun SettingsGroups.writers(id: String, purpose: WriterPurpose, servers: List<Server>, store: AppStore, navigator: SettingsNavigator) {
    if (servers.isEmpty()) return
    group(id, header = purpose.title, footer = "${purpose.caption}.") {
        val only = servers.singleOrNull()
        if (only != null) return@group writerRows(only, purpose, store, navigator)
        for (server in servers) row {
            SettingsLink({ navigator.push(SettingsRoute.Writer(server.id, purpose)) }) {
                RowText(server.name, Modifier.weight(1f), maxLines = 1)
                RowText(server.writerSummary(purpose), color = LocalPalette.current.mutedForeground, maxLines = 1)
            }
        }
    }
}

/** The writer's model, and its reasoning once a model is picked. */
private fun SettingsRows.writerRows(server: Server, purpose: WriterPurpose, store: AppStore, navigator: SettingsNavigator) {
    val pick = server.writer(purpose)
    row {
        val options = remember(server.models) { listOf<Pair<String, String?>>("Automatic" to null) + server.writerModels.map { it.nameWithProvider to it.id } }
        SettingsPicker("Model", options, pick.model) { store.setWriter(purpose, it, pick.effort, server) }
    }
    if (!server.picksWriters) return
    row {
        SettingsLink({ navigator.push(SettingsRoute.WriterEffort(server.id, purpose)) }, enabled = pick.model != null) {
            RowText("Reasoning", Modifier.weight(1f), maxLines = 1)
            EffortValue(server.writerEffort(purpose))
        }
    }
}

/** An effort's symbol and words, as a row's value. */
@Composable
private fun EffortValue(effort: String) {
    val color = LocalPalette.current.mutedForeground
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(effortSymbol(effort), iconSize(text = ROW_TEXT), color = color)
        RowText(writerEffortLabel(effort), color = color, maxLines = 1)
    }
}

private fun SettingsGroups.pullRequests(store: AppStore) {
    val servers = store.servers.filter { it.state == Server.State.Connected && it.protocolVersion >= 9 }
    if (servers.isEmpty()) return note("What your servers do once a thread's pull request merges is set on each of them, once one is connected.")
    val merged = "Archive the thread after merge or close"
    val worktrees = "Clean Up Worktree After Merge"
    val pull = "Automatically pull"
    val only = servers.singleOrNull()
    if (only != null) {
        group("merged") {
            row { SettingsToggle(merged, only.doneOnMerge) { store.setPullRequestSettings(only, doneOnMerge = it) } }
        }
        cleansMergedWorktrees(store, servers, worktrees)
        if (only.pullsDefaultBranch) {
            group("pull", footer = pullDefaultBranchCaption) {
                row { SettingsToggle(pull, only.pullDefaultBranch) { store.setPullRequestSettings(only, pullDefaultBranch = it) } }
            }
        }
        return
    }
    toggles("merged", merged, servers, isOn = { it.doneOnMerge }) { server, on -> store.setPullRequestSettings(server, doneOnMerge = on) }
    cleansMergedWorktrees(store, servers, worktrees)
    val pulling = servers.filter { it.pullsDefaultBranch }
    if (pulling.isEmpty()) return
    toggles("pull", pull, pulling, caption = pullDefaultBranchCaption, isOn = { it.pullDefaultBranch }) { server, on ->
        store.setPullRequestSettings(server, pullDefaultBranch = on)
    }
}

private fun SettingsGroups.cleansMergedWorktrees(store: AppStore, servers: List<Server>, title: String) {
    group("worktrees", header = title) {
        for (server in servers) row {
            val options = server.worktreeCleanups.map { it.title to it }
            SettingsPicker(server.name, options, server.cleanMergedWorktrees) { store.setPullRequestSettings(server, cleanMergedWorktrees = it) }
        }
    }
}

private fun SettingsGroups.integrations(store: AppStore) {
    group(header = "Issue Trackers", footer = "Each one that is on has a tab in the right panel.") {
        for (integration in Integration.entries) row("integration-${integration.raw}") {
            SettingsRow {
                SettingsItem(integration.title, integration.summary, lines = Int.MAX_VALUE) { IntegrationLogo(integration) }
                Switch(store.isOn(integration), { store.setIntegration(integration, on = it) })
            }
        }
    }
}

/** An integration's logo on a tile of its own, as an app's icon sits. */
@Composable
private fun IntegrationLogo(integration: Integration) {
    SurfaceBox(RoundedCornerShape(Radius.md), Modifier.size(scaled(32f).dp), bordered = true) {
        Icon(integration.symbol, IconSize.Xl, Modifier.align(Alignment.Center), color = LocalPalette.current.foreground)
    }
}

/** A setting each server has: a switch alone when there is one server, a switch for each under the setting's name when there are more. */
private fun SettingsGroups.toggles(
    id: String,
    title: String,
    servers: List<Server>,
    toggle: String = title,
    caption: String? = null,
    all: AllServersSetting? = null,
    isOn: (Server) -> Boolean,
    set: (Server, Boolean) -> Unit,
) {
    group(id, header = if (servers.size > 1 || all != null) title else null, footer = caption) {
        if (all != null) {
            row { SettingsToggle("All servers", all.on) { all.set(it) } }
            for (server in servers) row { SettingsToggle(server.name, all.on || isOn(server), enabled = !all.on) { set(server, it) } }
            return@group
        }
        val only = servers.singleOrNull()
        if (only != null) {
            row { SettingsToggle(toggle, isOn(only)) { set(only, it) } }
            return@group
        }
        for (server in servers) row { SettingsToggle(server.name, isOn(server)) { set(server, it) } }
    }
}

/** A server's page: how it is, its agents, its update, and the ways to remove it. A `removed` one's only deletes its copies. */
@Composable
internal fun ServerSettingsPage(serverID: String, removed: Boolean) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    var removal by remember { mutableStateOf<Removal?>(null) }
    val server = store.server(serverID)
    val left = server == null || server.removed != removed
    LaunchedEffect(left) { if (left) navigator.pop() }
    LaunchedEffect(removed) { if (removed) store.loadBotFaces() }
    SettingsScreen(server?.name ?: "Server") {
        SettingsList {
            if (server == null) return@SettingsList
            if (removed) {
                copiedBots(store, server)
                group {
                    if (server.deleting) row { DeletingRow() } else row {
                        SettingsButton("Delete", destructive = true, enabled = server.id !in store.restoringBots) { removal = Removal.OfServerCompletely(server) }
                    }
                }
                return@SettingsList
            }
            group {
                row { SettingsLabeled("Status", server.stateLabel) }
                if (server.state == Server.State.Connected) {
                    row { SettingsLabeled("Version", server.version) }
                    for (agent in Agent.entries.filter { server.agents[it] != null }) row { SettingsLabeled(agent.title, server.agents[agent] ?: "") }
                }
            }
            group {
                row {
                    SettingsLink({ navigator.push(SettingsRoute.ServerIcon(server.id)) }) {
                        RowText("Icon", Modifier.weight(1f), maxLines = 1)
                        Icon(server.icon.symbol, iconSize(text = ROW_TEXT), color = LocalPalette.current.mutedForeground)
                        Text(server.icon.label, size = ROW_TEXT, color = LocalPalette.current.mutedForeground, maxLines = 1)
                    }
                }
            }
            group(footer = AVAILABILITY_CAPTION) {
                row { SettingsPicker("Availability", listOf("Always On" to false, "Sometimes On" to true), server.sometimesOff) { store.setSometimesOff(it, server) } }
            }
            if (store.isOutdated(server) || server.state == Server.State.ClientOutdated || store.serverUpdate(server) != null ||
                store.canQueueUpdate(server) || store.hasQueuedUpdate(server)
            ) {
                group(footer = server.error?.takeIf { server.isIncompatible }) {
                    row {
                        SettingsLabeled(updateLabel(store, server)) {
                            ServerUpdateStatus(server, agents = false, variant = ButtonVariant.Secondary, size = ControlSize.Regular) {}
                        }
                    }
                }
            }
            group {
                if (server.deleting) {
                    row { DeletingRow() }
                } else {
                    row { SettingsButton("Unlink Server", destructive = true) { removal = Removal.OfServer(server) } }
                    row { SettingsButton("Delete", destructive = true) { removal = Removal.OfServerCompletely(server) } }
                }
            }
        }
    }
    ConfirmsRemoval(removal) { removal = null }
}

/** A removed server's bots that the account's servers keep, with a button for each connected server that can take them over. */
private fun SettingsGroups.copiedBots(store: AppStore, removed: Server) {
    if (removed.copiedBots.isEmpty()) return
    val takers = removed.botTakers.mapNotNull(store::server)
    val restoringTo = store.restoringBots[removed.id]
    val caption = if (takers.isEmpty()) "They can be restored once a server that backs up to your bucket has copied them." else "Their routines stay paused until you turn them on."
    group(header = "Bots", footer = caption) {
        for (bot in removed.copiedBots) row {
            SettingsRow {
                SettingsItem(bot.name, null, picture = {
                    Box(Modifier.size(SettingsTile.size.dp), contentAlignment = Alignment.Center) {
                        store.botFaces[bot.shape]?.let { BotFace(it, bot.color, SettingsTile.symbolSize) }
                    }
                })
            }
        }
        if (!removed.deleting) for (taker in takers) row {
            val pending = restoringTo == taker.id
            SettingsButton("Restore Bots to ${taker.name}", enabled = restoringTo == null, pending = pending) { store.restoreBots(removed, taker) }
        }
    }
}

/** The icon a server is shown with on every device of the account, set at a tap. The one its machine says it is is marked. */
@Composable
internal fun ServerIconPage(serverID: String) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val server = store.server(serverID)
    SettingsScreen("Icon") {
        SettingsList {
            if (server == null) return@SettingsList
            group(footer = "Shown on every device of your account.") {
                for (icon in ServerIcon.entries) row {
                    SettingsPressRow({
                        store.setServerIcon(icon, server)
                        navigator.pop()
                    }) {
                        val detected = icon == server.detectedIcon
                        SettingsItem(
                            icon.label, null, picture = { SettingsTile(icon.symbol) },
                            mark = if (detected) ({ Icon(Symbol.SearchCheck, iconSize(text = ROW_TEXT), color = LocalPalette.current.success) }) else null,
                        )
                        if (icon == server.icon) Icon(Symbol.Check, iconSize(text = ROW_TEXT), color = LocalPalette.current.foreground)
                    }
                }
            }
        }
    }
}

/** Stands in for a server's Delete while it is deleted completely. */
private fun updateLabel(store: AppStore, server: Server): String = when {
    store.serverUpdate(server) != null -> "Updating"
    store.hasQueuedUpdate(server) -> "Updates when back"
    server.state == Server.State.ClientOutdated -> "App outdated"
    server.state == Server.State.ServerOutdated -> "Update needed"
    else -> "Update available"
}

@Composable
private fun DeletingRow() {
    SettingsLabeled("Deleting") { Spinner(IconSize.Sm, color = LocalPalette.current.mutedForeground) }
}

/** The command that links a new server, until that server shows up. */
@Composable
internal fun AddServerPage() {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val count = store.servers.size
    val before = remember { count }
    LaunchedEffect(count) { if (count > before) navigator.pop() }
    SettingsScreen("Add Server") {
        CompositionLocalProvider(LocalCloseSheet provides navigator.pop) { ConnectServerView(isFirst = false, titled = false) }
    }
}

/** A project's page: where it is, its icon, the script its new worktrees run, and the way to remove it. */
@Composable
internal fun ProjectSettingsPage(projectID: String) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    var removal by remember { mutableStateOf<Removal?>(null) }
    val project = store.projects.firstOrNull { it.id == projectID }
    LaunchedEffect(project == null) { if (project == null) navigator.pop() }
    LaunchedEffect(project?.id) { project?.let(store.dictation::readWords) }
    SettingsScreen(project?.name ?: "Project") {
        SettingsList {
            if (project == null) return@SettingsList
            group(bare = true) {
                row {
                    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        ProjectIcon(project, Modifier.padding(bottom = 8.dp), size = IconSize.Hero)
                        Text(project.name, size = TextSize.Xl, weight = FontWeight.SemiBold, color = LocalPalette.current.foreground, align = TextAlign.Center)
                        Text(
                            project.path, size = NOTE_TEXT, color = LocalPalette.current.mutedForeground, maxLines = 2,
                            overflow = TextOverflow.StartEllipsis, align = TextAlign.Center,
                        )
                    }
                }
            }
            val server = store.server(project.serverID)
            group { if (server != null) row { SettingsLabeled("Server", server.shortName) } }
            group {
                row { SettingsLink({ navigator.push(SettingsRoute.ProjectIcon(project.id)) }) { SettingsActionLabel("Choose Icon", Symbol.Image) } }
                if ((server?.protocolVersion ?: 0) >= 6) row {
                    SettingsLink({ navigator.push(SettingsRoute.WorktreeSetup(project.id)) }) {
                        RowText("Worktree Setup", Modifier.weight(1f), maxLines = 1)
                        RowText(if (project.setup == null) "None" else "Script", color = LocalPalette.current.mutedForeground)
                    }
                }
                row {
                    SettingsLink({ navigator.push(SettingsRoute.VoiceWords(project.id)) }) {
                        RowText("Dictation Dictionary", Modifier.weight(1f), maxLines = 1)
                        RowText("${store.dictation.words(project).size}", color = LocalPalette.current.mutedForeground)
                    }
                }
            }
            group { row { SettingsButton("Remove Project", destructive = true) { removal = Removal.OfProject(project) } } }
        }
    }
    ConfirmsRemoval(removal) { removal = null }
}

/** The shell script that runs in each new worktree of a project before the agent starts there. */
@Composable
internal fun WorktreeSetupPage(projectID: String) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val project = store.projects.firstOrNull { it.id == projectID }
    var script by remember { mutableStateOf(project?.setup ?: "") }
    val save: @Composable () -> Unit = {
        SheetBarButton("Save", disabled = project == null || script == (project.setup ?: "")) {
            project?.let { store.setSetup(it, script) }
            navigator.pop()
        }
    }
    SettingsScreen("Worktree Setup", trailing = save) {
        SettingsList {
            group(
                footer = "Runs in each new worktree before the agent starts there, to install what the work needs. \$MOTILE_PROJECT is the project's folder.",
            ) {
                row { SettingsTextEditor("cp \"\$MOTILE_PROJECT/.env\" . && pnpm install", script, { script = it }, monospaced = true) }
            }
        }
    }
}

/** A server's writer, with more than one server to pick for. */
@Composable
internal fun WriterPage(serverID: String, purpose: WriterPurpose) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val server = store.server(serverID)
    SettingsScreen(server?.name ?: purpose.title) {
        SettingsList {
            if (server == null) return@SettingsList
            group(footer = "${purpose.caption} on ${server.name}.") { writerRows(server, purpose, store, navigator) }
        }
    }
}

/** The efforts the writer's model runs at, which go back once one is picked. */
@Composable
internal fun WriterEffortPage(serverID: String, purpose: WriterPurpose) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    SettingsScreen("Reasoning") {
        val server = store.server(serverID) ?: return@SettingsScreen
        val model = server.writer(purpose).model
        ChoiceList(server.writerEfforts(purpose), server.writerEffort(purpose), ::writerEffortLabel, ::effortSymbol) {
            store.setWriter(purpose, model, it.ifEmpty { null }, server)
            navigator.pop()
        }
    }
}

/** How a server's writer is told to name the branches it makes, to change and to put back. */
@Composable
internal fun BranchNamesPage(serverID: String) {
    val store = LocalStore.current
    val navigator = LocalSettingsNavigator.current
    val server = store.server(serverID)
    var text by remember { mutableStateOf(server?.branchInstructions ?: "") }
    val changed = server != null && text.trim() != server.branchInstructions
    val save: @Composable () -> Unit = {
        SheetBarButton("Save", disabled = !changed) {
            server?.let { store.setBranchInstructions(text, it) }
            navigator.pop()
        }
    }
    SettingsScreen("Branch Names", trailing = save) {
        SettingsList {
            if (server == null) return@SettingsList
            group(footer = "How the writer on ${server.name} is told to name the branches it makes.") {
                row { SettingsTextEditor("How to name a branch", text, { text = it }) }
            }
            group {
                row {
                    val unchanged = server.branchInstructions == server.defaultBranchInstructions && text == server.branchInstructions
                    SettingsButton("Reset to Default", enabled = !unchanged) {
                        text = server.defaultBranchInstructions
                        store.setBranchInstructions(null, server)
                    }
                }
            }
        }
    }
}
