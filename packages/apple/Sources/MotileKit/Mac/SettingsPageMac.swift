#if os(macOS)
import MotileShared
import SwiftUI

/// One section of the settings: its groups of rows, and the way to the group a search picked.
struct SettingsPage: View {
    @Environment(AppStore.self) private var store
    let section: SettingsSection
    @AppStorage("appearance") private var appearance = Appearance.system
    @State private var setupProject: Project?
    @State private var wordsProject: Project?
    @State private var editedAccount: EditedAccount?
    @State private var editedIcon: EditedServerIcon?
    @State private var removal: Removal?
    @State private var projectQuery = ""

    var body: some View {
        Group {
            // Its list is a table of its own, which only has the rows on screen.
            if section == .keyboard {
                ShortcutSettings()
            } else {
                scrolling
            }
        }
        .onAppear { store.refreshMediaStorage() }
        .confirmsRemoval($removal)
        .modal(item: $editedIcon) { edited in
            ServerIconSheet(serverID: edited.serverID)
        }
        .modal(item: $setupProject) { project in
            SetupSheet(project: project)
        }
        .modal(item: $wordsProject) { project in
            ProjectWordsSheet(project: project)
        }
        .modal(item: $editedAccount) { edited in
            AgentAccountSheet(server: edited.server, account: edited.account, signsIn: edited.signsIn)
        }
        .modal(item: section == .servers ? Bindable(store).editedBackup : .constant(nil)) { edited in
            BackupSheet(bucket: edited.bucket)
        }
        .modal(item: section == .servers ? Bindable(store).editedRelay : .constant(nil)) { edited in
            RelaySheet(url: edited.url)
        }
    }

    private var scrolling: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: SettingsGroupTitle.groupGap) {
                    switch section {
                    case .general: general
                    case .notifications: notifications
                    case .voice: VoiceSettingsPage()
                    case .servers: servers
                    case .agentGateway: AgentGatewaySettings()
                    case .mcpGateway: McpGatewaySettings()
                    case .accounts: agentAccounts
                    case .projects: projects
                    case .textGeneration: textGeneration
                    case .pullRequests: pullRequests
                    case .keyboard: EmptyView()
                    case .integrations: IntegrationSettings()
                    }
                }
                .settingsColumn()
                .padding(.top, settingsPageTop)
                .padding(.bottom, settingsPageBottom)
            }
            .scrollDismissesKeyboard(.immediately)
            .onChange(of: store.settingsTarget, initial: true) {
                guard let target = store.settingsTarget else { return }
                // A lazy list guesses the rows it hasn't built yet, so the scroll is set right once they are.
                withAnimation {
                    proxy.scrollTo(target, anchor: .center)
                } completion: {
                    withAnimation { proxy.scrollTo(target, anchor: .center) }
                }
                store.settingsTarget = nil
            }
        }
    }

    @ViewBuilder private var general: some View {
        if !store.signIns.isEmpty { SignInGroup() }

        SettingsGroup("account", "Account") {
            SettingsRow {
                SettingsLabel("Signed in as", description: store.account.signedIn ? store.account.email : "Not signed in", truncates: .middle)
            } trailing: {
                if store.account.signedIn {
                    ActionButton("Sign Out", variant: .outline, size: .large) { store.signOut() }
                }
            }
        }

        SettingsGroup("updates", "Updates") {
            SettingsRow {
                SettingsLabel("Motile \(store.updater.current)")
            } trailing: {
                ActionButton("Check for Updates", variant: .outline, size: .large, pending: store.updater.checking) { store.updater.check(asked: true) }
            }
            if store.updater.state != .idle || store.updater.checking {
                ThemeDivider()
                AppUpdateRow(updater: store.updater, variant: .outline, size: .large)
                    .padding(.leading, settingsInset)
                    .padding(.trailing, settingsInset - rowOutset(for: ControlSize.large.height))
                    .padding(.vertical, (settingsRowHeight - ControlSize.large.height) / 2)
            }
        }

        SettingsGroup("appearance", "Appearance", item: true) {
            SettingsRow {
                SettingsLabel("Theme")
            } trailing: {
                ActionMenu(appearance.label, variant: .outline, size: .large) {
                    ForEach(Appearance.allCases) { option in
                        Button(option.label) { appearance = option }
                    }
                }
            }
        }

        SettingsGroup("messages", "Messages", item: true) {
            SettingsRow {
                SettingsLabel(
                    "Sent while the agent works",
                    description: AppStore.steersDescription(store.steers))
            } trailing: {
                ActionMenu(store.steers ? "Steer" : "Queue", variant: .outline, size: .large) {
                    Button("Queue") { store.steers = false }
                    Button("Steer") { store.steers = true }
                }
            }
        }

        SettingsGroup("working-shelf", "Sidebar", item: true) {
            SettingsRow(control: Switch.height) {
                SettingsLabel("Working shelf", description: workingShelfDescription)
            } trailing: {
                Switch(isOn: Bindable(store).workingShelf)
            }
        }

        SettingsGroup("auto-archive", "Threads", item: true) {
            SettingsRow {
                SettingsLabel("Archive read threads", description: autoArchiveDescription)
            } trailing: {
                ActionMenu(autoArchiveLabel(store.autoArchiveDays), variant: .outline, size: .large) {
                    ForEach(autoArchiveChoices, id: \.self) { days in
                        Button(autoArchiveLabel(days)) { store.autoArchiveDays = days }
                    }
                }
            }
        }

        SnoozeSettingsGroup(removal: $removal)

        SettingsGroup("turn-changes", "Transcript", item: true) {
            SettingsRow(control: Switch.height) {
                SettingsLabel("Turn changes", description: turnChangesDescription)
            } trailing: {
                Switch(isOn: Bindable(store).showsTurnChanges)
            }
        }

        SettingsGroup("storage", "Storage", item: true) {
            SettingsRow {
                SettingsLabel("Images and videos", description: store.mediaStorageDescription)
            } trailing: {
                ActionButton("Clear", variant: .outline, size: .large) { store.clearMedia() }
                    .disabled((store.mediaStorage?.used ?? 0) == 0)
            }
        }

        SettingsGroup("log", "Troubleshooting", item: true) {
            SettingsRow {
                SettingsLabel("Log", description: logDescription)
            } trailing: {
                ActionButton("Show in Finder", variant: .outline, size: .large, action: revealLog)
                    .takesFirstClick(revealLog)
            }
        }
    }

    /// How alerts reach the user, and which ones.
    @ViewBuilder private var notifications: some View {
        let settings = store.notificationSettings
        let alerts = MacAlerts.shared
        let refused = alerts.refused
        SettingsGroup("notifications", NotificationsText.delivery, item: true) {
            SettingsRow {
                SettingsLabel("Notifications", description: refused ? NotificationsText.refusedOnMac : NotificationsText.mode)
            } trailing: {
                if refused {
                    ActionButton("Open System Settings", variant: .outline, size: .large) { alerts.openSystemSettings() }
                } else {
                    ActionMenu(settings.mode.label, variant: .outline, size: .large) {
                        ForEach(NotificationMode.allCases) { mode in
                            Button(mode.label) { alerts.choose(mode) }
                        }
                    }
                }
            }
            ThemeDivider()
            SettingsRow(control: Switch.height) {
                SettingsLabel("In-app notifications", description: NotificationsText.toasts)
            } trailing: {
                Switch(isOn: notificationSetting(\.toasts))
            }
            .settingsItem("toasts")
        }

        alertChoices("alert-threads", NotificationsText.threads, AlertChoices.threads)
        alertChoices("alert-bots", NotificationsText.bots, AlertChoices.bots)
    }

    private func alertChoices(_ id: String, _ title: String, _ rows: [AlertChoices.Row]) -> some View {
        SettingsGroup(id, title) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                SettingsRow(control: Switch.height) {
                    SettingsLabel(row.title)
                } trailing: {
                    Switch(isOn: notificationSetting((\NotificationSettings.choices).appending(path: row.choice)))
                }
                if index < rows.count - 1 { ThemeDivider() }
            }
        }
    }

    private func notificationSetting(_ setting: WritableKeyPath<NotificationSettings, Bool>) -> Binding<Bool> {
        Binding { store.notificationSettings[keyPath: setting] } set: {
            var settings = store.notificationSettings
            settings[keyPath: setting] = $0
            store.setNotificationSettings(settings)
        }
    }

    private func revealLog() {
        guard let file = store.logFile else { return }
        MediaFiles.reveal(file)
    }

    @ViewBuilder private var servers: some View {
        SettingsGroup("servers", "Servers", carded: false) {
            ActionButton("Add Server", icon: .plus, variant: .outline, size: .large) { store.showsAddServer = true }
                .frame(maxWidth: .infinity, alignment: .leading)
            if !store.servers.isEmpty { serverRows.card() }
        }
        SettingsGroup("links", "Connect Servers", caption: Self.linksCaption, carded: false) {
            LinksPane(height: 440)
        }
        backup
        relay
        autoUpdating
        continuing
        accountSwitching
        computerUse
        answeringDialogs
        autoApproving
        fullDiskAccess
        removedServers
    }

    /// The room a server's row has above and below beyond a settings row's own.
    private static let serverRowPadding: CGFloat = 2

    static let linksCaption = "A server's threads and bots work on the servers it controls too."

    private var serverRows: some View {
        VStack(spacing: 0) {
            ForEach(store.servers) { server in
                SettingsRow {
                    ServerSummary(server: server)
                        .padding(.vertical, Self.serverRowPadding)
                } controls: { half in
                    if server.deleting {
                        DeletingButton(size: .large)
                    } else {
                        HStack(spacing: 0) {
                            ServerUpdateStatus(server: server, agents: false, variant: .outline, size: .large, margin: .beside(trailing: half)) { EmptyView() }
                            availability(server, margin: .beside(leading: half, trailing: half))
                            more("What to do with \(server.name)", margin: .beside(leading: half)) {
                                MenuItem("Choose Icon", symbol: .image) { editedIcon = EditedServerIcon(serverID: server.id) }
                                Divider()
                                MenuItem("Unlink Server", symbol: .unlink, role: .destructive) { removal = .server(server) }
                                MenuItem("Delete", symbol: .trash2, role: .destructive) { removal = .serverCompletely(server) }
                            }
                        }
                    }
                }
                if server.id != store.servers.last?.id { ThemeDivider() }
            }
        }
    }

    /// The account's own iroh relay, which every device uses in place of Motile's.
    @ViewBuilder private var relay: some View {
        let url = store.account.relay
        SettingsGroup("relay", "Relay", caption: url == nil ? nil : "Your servers, clients and gateway reach each other through it when they can't connect directly.") {
            SettingsRow {
                SettingsLabel("Relay", description: url ?? "Motile's relay", icon: .radioTower, truncates: url == nil ? nil : .middle)
            } controls: { half in
                if url != nil {
                    HStack(spacing: 0) {
                        ActionButton("Edit", variant: .outline, size: .large, margin: .beside(trailing: half)) { store.editedRelay = EditedRelay(url: url) }
                        more("What to do with the relay", margin: .beside(leading: half)) {
                            MenuItem("Reset to Default", symbol: .undo2, role: .destructive) { removal = .relay }
                        }
                    }
                } else {
                    ActionButton("Set Up", variant: .outline, size: .large) { store.editedRelay = EditedRelay(url: nil) }
                }
            }
        }
    }

    /// The account's S3 bucket, which every server backs up to and syncs through.
    @ViewBuilder private var backup: some View {
        let on = store.backup.bucket != nil
        SettingsGroup("backup", "Backup", caption: on ? "Your servers keep their threads, images and files in it, and sync through it." : nil) {
            SettingsRow {
                SettingsLabel("S3 bucket", description: store.backup.description, icon: .cloudUpload, truncates: on ? .middle : nil)
            } controls: { half in
                if on {
                    HStack(spacing: 0) {
                        ActionButton("Edit", variant: .outline, size: .large, margin: .beside(trailing: half)) { store.editedBackup = EditedBackup(bucket: store.backup.bucket) }
                        more("What to do with the backup", margin: .beside(leading: half)) {
                            MenuItem("Turn Off", symbol: .ban, role: .destructive) { removal = .backup }
                        }
                    }
                } else {
                    ActionButton("Set Up", variant: .outline, size: .large) { store.editedBackup = EditedBackup(bucket: nil) }
                }
            }
        }
    }

    /// The servers removed from the account, whose threads stay from the copies until they are
    /// deleted completely.
    @ViewBuilder private var removedServers: some View {
        let removed = store.removedServers
        if !removed.isEmpty {
            SettingsGroup("removed-servers", "Unlinked Servers") {
                ForEach(removed) { server in
                    SettingsRow {
                        SettingsLabel(server.name, description: server.deleting ? "Deleting" : nil, icon: server.icon.symbol) {
                            if !server.copiedBots.isEmpty { copiedBots(of: server) }
                        }
                    } trailing: {
                        if server.deleting {
                            DeletingButton(size: .regular)
                        } else if store.restoringBots[server.id] != nil {
                            ActionButton("Restore Bots", variant: .outline, size: .regular, pending: true, pendingTitle: "Restoring") {}
                        } else {
                            more("What to do with \(server.name)") {
                                let takers = server.copiedBots.isEmpty ? [] : store.botTakers(of: server)
                                ForEach(takers) { taker in
                                    MenuItem("Restore Bots to \(taker.name)", symbol: .archiveRestore) { store.restoreBots(of: server, to: taker) }
                                }
                                if !takers.isEmpty { Divider() }
                                MenuItem("Delete", symbol: .trash2, role: .destructive) { removal = .serverCompletely(server) }
                            }
                        }
                    }
                    if server.id != removed.last?.id { ThemeDivider() }
                }
            }
        }
    }

    /// A removed server's bots, which a connected server can take over from its menu.
    private func copiedBots(of server: Server) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(server.copiedBots) { bot in
                HStack(spacing: 6) {
                    BotFace(drawing: store.botFaces[bot.shape] ?? FaceDrawing(), color: bot.color, size: .sm)
                    Text(verbatim: bot.name)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeForeground)
                        .lineLimit(1)
                }
            }
            Text(store.botTakers(of: server).isEmpty ? Server.noBotTakersCaption : Server.restoredBotsCaption)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.top, 6)
        .task { store.loadBotFaces() }
    }

    /// Whether each server installs each new release by itself.
    @ViewBuilder private var autoUpdating: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.autoUpdate != nil }
        if !servers.isEmpty {
            SettingsGroup("auto-update", "Update Automatically", caption: Server.autoUpdateCaption) {
                ServerSwitches(\.autoUpdate, servers: servers) { $0.autoUpdate == true } set: { store.setAutoUpdate($0, on: $1) }
            }
        }
    }

    /// What each server goes on with by itself: threads whose usage limit reset, and threads whose
    /// agents a restart cut off.
    @ViewBuilder private var continuing: some View {
        let servers = store.servers.filter { $0.state == .connected && store.canChooseRestart($0) }
        if !servers.isEmpty {
            SettingsGroup("continue-limits", "Continue After Usage Limits", caption: "A thread whose agent reached its usage limit goes on once the limit resets.") {
                ServerSwitches(\.continueAfterLimits, servers: servers) { $0.continueAfterLimits } set: { store.setContinueSettings(afterLimits: $0, afterRestarts: $1.continueAfterRestarts, on: $1) }
            }
            SettingsGroup("continue-restarts", "Continue After Restarts", caption: "When your server comes back from a restart, agents that were working carry on.") {
                ServerSwitches(\.continueAfterRestarts, servers: servers) { $0.continueAfterRestarts } set: { store.setContinueSettings(afterLimits: $1.continueAfterLimits, afterRestarts: $0, on: $1) }
            }
        }
    }

    /// Which account of its agent each server's threads take by themselves: new threads, and
    /// threads whose account reached its usage limit.
    @ViewBuilder private var accountSwitching: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.keepsAccountSwitching }
        if !servers.isEmpty {
            SettingsGroup("pick-account", "Pick the Account for New Threads", caption: "New threads start on the account with the most room.") {
                ServerSwitches(\.pickAccountForNewThreads, servers: servers) { $0.picksAccountForNewThreads } set: { store.setAccountSwitching(newThreads: $0, atLimits: $1.switchesAccountsAtLimits, on: $1) }
            }
            SettingsGroup("switch-accounts", "Switch Accounts at Usage Limits", caption: "A thread whose account reaches its limit goes on with the account with the most room.") {
                ServerSwitches(\.switchAccountsAtLimits, servers: servers) { $0.switchesAccountsAtLimits } set: { store.setAccountSwitching(newThreads: $1.picksAccountForNewThreads, atLimits: $0, on: $1) }
            }
        }
    }

    /// Whether each server's agents can see and use the apps on its screen, and how that stands.
    @ViewBuilder private var computerUse: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.computerUse != nil }
        if !servers.isEmpty {
            SettingsGroup("computer-use", "Computer Use", caption: "Agents can see and use the apps on the server's screen.") {
                ServerSwitches(all: \.computerUse, servers: servers, isOn: { $0.computerUse?.enabled == true }) { server in
                    let computerUse = server.computerUse
                    let on = Switch(isOn: Binding { computerUse?.enabled == true } set: {
                        store.setComputerUse($0, on: server)
                    })
                    if let opens = computerUse?.opens {
                        SettingsRow(control: Switch.height) {
                            SettingsLabel(server.name, description: computerUse?.problem, icon: .server)
                        } controls: { half in
                            ActionButton(opens.label, variant: .outline, size: .large, margin: .beside(trailing: half)) {
                                store.openPrivacySettings(opens, on: server)
                            }
                            on
                        }
                    } else {
                        SettingsRow(control: Switch.height) {
                            SettingsLabel(server.name, description: computerUse?.problem, icon: .server)
                        } trailing: {
                            on
                        }
                    }
                }
            }
        }
    }

    /// Whether each server's agents answer the system's dialogs on its screen themselves.
    @ViewBuilder private var answeringDialogs: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.computerUse != nil && $0.answerDialogs != nil }
        if !servers.isEmpty {
            SettingsGroup("answer-dialogs", "Answer System Dialogs", caption: Server.answerDialogsCaption) {
                ServerSwitches(\.answerDialogs, servers: servers) { $0.answerDialogs == true } set: { store.setAnswerDialogs($0, on: $1) }
            }
        }
    }

    /// Whether each server allows what agents with full access still ask for.
    @ViewBuilder private var autoApproving: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.autoApprove != nil }
        if !servers.isEmpty {
            SettingsGroup("auto-approve", "Dangerously Auto-Approve", caption: Server.autoApproveCaption) {
                ServerSwitches(\.autoApprove, servers: servers) { $0.autoApprove == true } set: { store.setAutoApprove($0, on: $1) }
            }
        }
    }

    /// The Mac servers whose agents can't read what other apps keep until their program has Full
    /// Disk Access, which macOS can't prompt for.
    @ViewBuilder private var fullDiskAccess: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.fullDiskAccess != nil }
        if !servers.isEmpty {
            SettingsGroup("full-disk-access", "Full Disk Access") {
                ForEach(servers) { server in
                    if let notice = server.fullDiskAccess {
                        SettingsRow {
                            SettingsLabel(server.name, description: notice.message, icon: .server)
                        } trailing: {
                            ActionButton(notice.opens.label, variant: .outline, size: .large) {
                                store.openPrivacySettings(notice.opens, on: server)
                            }
                        }
                    }
                    if server.id != servers.last?.id { ThemeDivider() }
                }
            }
        }
    }

    /// The models that write thread titles, branch names, commit messages and pull requests and
    /// clean up dictations, with their efforts, and how branches are named, by server.
    @ViewBuilder private var textGeneration: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.protocolVersion >= 4 }
        if servers.isEmpty {
            SettingsNote("The model that writes thread titles, branch names, commit messages and pull requests is set on each of your servers, once one is connected.")
        } else {
            SettingsGroup("text-model", WriterPurpose.text.title, caption: WriterPurpose.text.caption) {
                ForEach(servers) { server in
                    SettingsRow {
                        serverName(server)
                    } trailing: {
                        writerMenus(.text, on: server)
                    }
                    if server.id != servers.last?.id { ThemeDivider() }
                }
            }
            let dictating = servers.filter(\.picksWriters)
            if !dictating.isEmpty {
                SettingsGroup("dictation-model", WriterPurpose.dictation.title, caption: WriterPurpose.dictation.caption) {
                    ForEach(dictating) { server in
                        SettingsRow {
                            serverName(server)
                        } trailing: {
                            writerMenus(.dictation, on: server)
                        }
                        if server.id != dictating.last?.id { ThemeDivider() }
                    }
                }
            }
            let asking = servers.filter(\.answersPanel)
            if !asking.isEmpty {
                SettingsGroup("ask-model", WriterPurpose.ask.title, caption: WriterPurpose.ask.caption) {
                    ForEach(asking) { server in
                        SettingsRow {
                            serverName(server)
                        } trailing: {
                            writerMenus(.ask, on: server)
                        }
                        if server.id != asking.last?.id { ThemeDivider() }
                    }
                }
            }
            let naming = servers.filter { $0.protocolVersion >= 6 }
            if !naming.isEmpty {
                SettingsGroup("branch-names", "Branch Names", caption: "How the writer is told to name the branches it makes") {
                    ForEach(naming) { server in
                        BranchInstructionsEditor(server: server, named: naming.count > 1)
                        if server.id != naming.last?.id { ThemeDivider() }
                    }
                }
            }
        }
    }

    /// What each server does with pull requests by itself.
    @ViewBuilder private var pullRequests: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.protocolVersion >= 9 }
        if servers.isEmpty {
            SettingsNote("What your servers do once a thread's pull request merges is set on each of them, once one is connected.")
        } else {
            SettingsGroup("merged", "Archive the Thread After Merge or Close") {
                ForEach(servers) { server in
                    SettingsRow(control: Switch.height) {
                        serverName(server)
                    } trailing: {
                        Switch(isOn: Binding { server.doneOnMerge } set: {
                            store.setPullRequestSettings(doneOnMerge: $0, on: server)
                        })
                    }
                    if server.id != servers.last?.id { ThemeDivider() }
                }
            }
            SettingsGroup("worktrees", "Clean Up Worktree After Merge") {
                ForEach(servers) { server in
                    SettingsRow {
                        serverName(server)
                    } trailing: {
                        ActionMenu(server.cleanMergedWorktrees.title, variant: .outline, size: .large) {
                            ForEach(server.worktreeCleanups) { cleanup in
                                Button(cleanup.title) { store.setPullRequestSettings(cleanMergedWorktrees: cleanup, on: server) }
                            }
                        }
                    }
                    if server.id != servers.last?.id { ThemeDivider() }
                }
            }
            let pulling = servers.filter(\.pullsDefaultBranch)
            if !pulling.isEmpty {
                SettingsGroup("pull", "Automatically Pull", caption: pullDefaultBranchCaption) {
                    ForEach(pulling) { server in
                        SettingsRow(control: Switch.height) {
                            serverName(server)
                        } trailing: {
                            Switch(isOn: Binding { server.pullDefaultBranch } set: {
                                store.setPullRequestSettings(pullDefaultBranch: $0, on: server)
                            })
                        }
                        if server.id != pulling.last?.id { ThemeDivider() }
                    }
                }
            }
        }
    }

    /// Each server's agents under its name, a card for each agent: its version and update, and
    /// the accounts it works with.
    @ViewBuilder private var agentAccounts: some View {
        if store.servers.isEmpty {
            SettingsNote("Your providers and their accounts are set on each of your servers, once you have one.")
        } else {
            SettingsGroup(
                "agent-accounts", "Providers",
                caption: "New threads sign in with each provider's default account. Running threads keep the version they started with.",
                carded: false
            ) {
                VStack(spacing: 24) {
                    ForEach(store.servers) { server in
                        VStack(spacing: 8) {
                            agents(of: server)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func agents(of server: Server) -> some View {
        HStack(spacing: 8) {
            Image(.server, size: .md)
            Text(server.name)
                .font(.ui(.sm, weight: .medium))
            Spacer(minLength: 12)
            let behind = server.agentsBehind
            if behind.count > 1 {
                ActionButton(
                    "Update All", help: server.agentsBehindText, variant: .outline, size: .large,
                    pending: behind.allSatisfy(\.updating), pendingTitle: "Updating"
                ) {
                    for release in behind where !release.updating { store.updateAgent(release.agent, on: server) }
                }
                .disabled(server.state != .connected)
            }
            if let reason = server.accountsUnavailable {
                Text(reason)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .foregroundStyle(Color.themeForeground)
        .padding(.horizontal, 4)
        .frame(minHeight: ControlSize.large.height)
        let releases = server.agentReleases
        VStack(spacing: cardStackGap) {
            ForEach(releases) { release in
                VStack(spacing: 0) {
                    agentRow(release, on: server)
                    if server.accountsUnavailable == nil, release.version != nil {
                        accountRows(server.accounts(of: release.agent), on: server)
                    }
                }
                .stackedCard(first: release.id == releases.first?.id, last: release.id == releases.last?.id)
            }
        }
    }

    /// An agent's accounts under its row, each starting where the agent's name does.
    private func accountRows(_ accounts: [AgentAccount], on server: Server) -> some View {
        ForEach(accounts) { account in
            ThemeDivider()
                .padding(.leading, account.id == accounts.first?.id ? 0 : settingsNestedInset)
            accountRow(account, on: server)
                .padding(.leading, settingsNestedInset - settingsInset)
                .settingsItem(account.settingsID(on: server))
        }
    }

    /// The agent's version, and what updates or installs it.
    private func agentRow(_ release: AgentRelease, on server: Server) -> some View {
        SettingsRow {
            AgentIcon(agent: release.agent, size: settingsAgentIcon, muted: release.version == nil)
            SettingsLabel(release.agent.name, description: release.settingsDescription, warning: release.failureWarning) {
                if let failure = release.failure {
                    Text(failure)
                        .font(.ui(.xs, design: .monospaced))
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(3)
                        .textSelection(.enabled)
                        .tooltip(failure)
                    if let command = release.updateCommand {
                        ActionButton("Copy Command", icon: .copy, help: command, variant: .ghost, size: .small, inline: true) {
                            Platform.copy(command)
                        }
                    }
                }
            }
        } controls: { half in
            HStack(spacing: 0) {
                if let title = release.actionTitle {
                    ActionButton(
                        title, help: release.actionHelp, variant: .outline, size: .large, pending: release.updating, pendingTitle: release.pendingTitle,
                        margin: .beside(trailing: half)
                    ) {
                        store.updateAgent(release.agent, on: server)
                    }
                    .disabled(server.state != .connected)
                }
                if release.version != nil, server.accountsUnavailable == nil {
                    ActionButton(
                        icon: .plus, help: "Add an account to \(release.agent.name)", size: .large,
                        margin: .beside(leading: release.actionTitle == nil ? 0 : half)
                    ) {
                        editedAccount = EditedAccount(server: server, account: AgentAccount(agent: release.agent))
                    }
                }
            }
        }
    }

    /// An account of an agent, under the agent's row.
    private func accountRow(_ account: AgentAccount, on server: Server) -> some View {
        SettingsRow {
            SettingsLabel(
                account.settingsName, description: account.settingsDescription(isDefault: false),
                mark: server.isDefault(account) && account.name != "Default" ? "Default" : nil, warning: account.signInWarning
            )
        } controls: { half in
            HStack(spacing: 0) {
                if account.needsSignIn {
                    ActionButton(account.signInLabel ?? "Sign In", variant: .outline, size: .large, margin: .beside(trailing: half)) {
                        editedAccount = EditedAccount(server: server, account: account, signsIn: true)
                    }
                }
                if !account.gateway || !server.isDefault(account) {
                    more("What to do with the account", margin: .beside(leading: account.needsSignIn ? half : 0)) {
                        if let signIn = account.signInLabel {
                            MenuItem(signIn, symbol: .circleUser) { editedAccount = EditedAccount(server: server, account: account, signsIn: true) }
                        }
                        if !account.gateway {
                            MenuItem("Edit", symbol: .pencil) { editedAccount = EditedAccount(server: server, account: account) }
                        }
                        if !server.isDefault(account) {
                            MenuItem("Make Default", symbol: .circleCheck) { store.makeAgentAccountDefault(account, on: server) }
                        }
                        if !account.gateway {
                            Divider()
                            MenuItem("Remove Account", symbol: .trash2, role: .destructive) { removal = .account(account, on: server) }
                        }
                    }
                }
            }
        }
    }

    private func availability(_ server: Server, margin: EdgeInsets) -> some View {
        ActionMenu(server.availabilityLabel, help: Server.availabilityCaption, variant: .outline, size: .large, margin: margin) {
            Button("Always On") { store.setSometimesOff(false, on: server) }
            Button("Sometimes On") { store.setSometimesOff(true, on: server) }
        }
    }

    /// The writer's model, then its effort, which waits for a model to be picked.
    private func writerMenus(_ purpose: WriterPurpose, on server: Server) -> some View {
        let pick = server.writer(purpose)
        let effort = server.writerEffort(purpose)
        return HStack(spacing: 8) {
            ActionMenu(server.writerModelName(purpose), variant: .outline, size: .large) {
                Button("Automatic") { store.setWriter(purpose, model: nil, effort: nil, on: server) }
                ForEach(server.writerModels) { model in
                    Button(model.nameWithProvider) { store.setWriter(purpose, model: model.id, effort: pick.effort, on: server) }
                }
            }
            if server.picksWriters {
                ActionMenu(Server.writerEffortLabel(effort), icon: Server.writerEffortSymbol(effort), variant: .outline, size: .large) {
                    ForEach(server.writerEfforts(purpose), id: \.self) { option in
                        MenuItem(Server.writerEffortLabel(option), symbol: Server.writerEffortSymbol(option)) {
                            store.setWriter(purpose, model: pick.model, effort: option.isEmpty ? nil : option, on: server)
                        }
                    }
                }
                .disabled(pick.model == nil)
            }
        }
    }

    private func serverName(_ server: Server) -> some View {
        SettingsLabel(server.name, description: server.deleting ? "Deleting" : nil, icon: server.icon.symbol)
    }

    @ViewBuilder private var projects: some View {
        let found = store.projects.matching(projectQuery)
        SettingsGroup("projects", "Projects", carded: false) {
            HStack(spacing: 8) {
                SearchField(text: $projectQuery, prompt: "Search projects")
                ActionButton("Add Project", icon: .plus, variant: .outline) {
                    store.closeSettings()
                    store.addProject()
                }
                .disabled(store.servers.isEmpty)
            }
            if found.isEmpty {
                if !projectQuery.isEmpty { SettingsNote("No projects found") }
            } else {
                projectRows(found).card()
            }
        }
    }

    private func projectRows(_ projects: [Project]) -> some View {
        VStack(spacing: 0) {
            ForEach(projects) { project in
                SettingsRow {
                    ProjectIcon(project: project, size: .md)
                    SettingsLabel(project.name, description: project.path, truncates: .head)
                } trailing: {
                    more("What to do with \(project.name)") {
                        MenuItem("Choose Icon", symbol: .image) { store.openPanel(.icon(project.id)) }
                        if (store.server(project.serverID)?.protocolVersion ?? 0) >= 6 {
                            MenuItem("Worktree Setup", symbol: .squareTerminal) { setupProject = project }
                        }
                        MenuItem("Dictation Dictionary", symbol: .mic) { wordsProject = project }
                        Divider()
                        MenuItem("Remove Project", symbol: .trash2, role: .destructive) { removal = .project(project) }
                    }
                }
                if project.id != projects.last?.id { ThemeDivider() }
            }
        }
    }

    /// The row's other actions, under its three dots.
    private func more<Items: View>(_ help: String, margin: EdgeInsets = EdgeInsets(), @ViewBuilder items: () -> Items) -> some View {
        ActionMenu(icon: .ellipsis, help: help, size: .large, margin: margin, content: items)
    }
}

let settingsInset: CGFloat = 14
/// The room above a settings page's first group and below its last.
let settingsPageTop: CGFloat = 20
let settingsPageBottom: CGFloat = 80

extension View {
    /// A settings page's column: as wide as the content, in the middle of the page.
    func settingsColumn() -> some View {
        frame(maxWidth: Theme.contentWidth)
            .padding(.horizontal, 20)
            .frame(maxWidth: .infinity)
    }
}

/// How tall a settings label's title line is, which the marks before it stand on.
let settingsTitleLine = PlatformFont.ui(.sm, weight: .medium).textLineHeight
/// How far a mark on a title's line drops from the line's middle to the middle of its lowercase
/// letters, where a title mostly of them looks centred.
let settingsMarkDrop: CGFloat = {
    let font = PlatformFont.ui(.sm, weight: .medium)
    return ((font.capHeight - font.xHeight) / 2).rounded(.toNearestOrEven)
}()
/// How tall a list that keeps growing, as a log, is before it scrolls.
let settingsListHeight: CGFloat = 420
let settingsRowHeight: CGFloat = scaled(52)
/// The room above and below what a row is about.
let settingsLabelPadding: CGFloat = scaled(10)
private let settingsRowSpacing: CGFloat = 10
/// The size of an agent's icon.
private let settingsAgentIcon = IconSize.md
/// Where an agent's accounts start: where its name does.
private let settingsNestedInset = settingsInset + settingsAgentIcon.rawValue + settingsRowSpacing
/// The room between the buttons of a row.
let settingsButtonGap: CGFloat = 8

/// What stands a control this tall as far from a row's right as from the top and bottom of a row of
/// one line.
func rowOutset(for height: CGFloat) -> CGFloat {
    settingsInset - (settingsRowHeight - height) / 2
}

/// What a row of text on its right gives as its control's height, which stands it at the row's inset.
let settingsTextHeight = settingsRowHeight - 2 * settingsInset

private let branchLabelInset: CGFloat = 4

/// How a server's writer is told to name the branches it makes, to change and to put back.
private struct BranchInstructionsEditor: View {
    @Environment(AppStore.self) private var store
    let server: Server
    /// Shows whose instructions these are, when there are several servers.
    let named: Bool
    @State private var text = ""

    private var changed: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines) != server.branchInstructions }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if named {
                SettingsLabel(server.name, description: server.deleting ? "Deleting" : nil, icon: server.icon.symbol)
                    .padding(.horizontal, branchLabelInset)
                    .padding(.bottom, 4)
            }
            TextArea("How to name a branch", text: $text, maxLines: 16)
            HStack(spacing: 0) {
                if let suffixed = server.randomBranchSuffix {
                    HStack(spacing: 12) {
                        SettingsLabel("Random suffix", description: randomBranchSuffixCaption)
                            .accessibilityHidden(true)
                        Switch(isOn: Binding { suffixed } set: { store.setRandomBranchSuffix($0, on: server) })
                            .accessibilityLabel("Random suffix")
                    }
                    .padding(.horizontal, branchLabelInset)
                }
                Spacer()
                ActionButton("Reset", variant: .outline, size: .large, margin: .beside(trailing: 4)) {
                    text = server.defaultBranchInstructions
                    store.resetBranchNames(on: server)
                }
                .disabled(server.namesBranchesByDefault && !changed)
                ActionButton("Save", variant: .primary, size: .large, margin: .beside(leading: 4)) { store.setBranchInstructions(text, on: server) }
                    .disabled(!changed)
            }
            .padding(.top, 2)
        }
        .padding(settingsInset)
        .onAppear { text = server.branchInstructions }
        .onChange(of: server.branchInstructions) { text = server.branchInstructions }
    }
}

/// The shell script that runs in each new worktree of a project before the agent starts there.
private struct SetupSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.closeModal) private var close
    let project: Project
    @State private var script = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Worktree Setup for \(project.name)")
                .font(.ui(.lg, weight: .semibold))
            Text("A shell script that runs in each new worktree before the agent starts there, to install what the work needs. $MOTILE_PROJECT is the project's folder, as in: cp \"$MOTILE_PROJECT/.env\" . && pnpm install")
                .font(.ui(.xxs))
                .foregroundStyle(Color.themeMutedForeground)
                .fixedSize(horizontal: false, vertical: true)
            TextArea("cp \"$MOTILE_PROJECT/.env\" . && pnpm install", text: $script, monospaced: true, lines: 5, maxLines: 14)
            HStack(spacing: 0) {
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .beside(trailing: 4)) { close() }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, margin: .beside(leading: 4)) {
                    store.setSetup(of: project, to: script)
                    close()
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 440)
        .onAppear { script = project.setup ?? "" }
    }
}

struct SettingsGroup<Content: View>: View {
    private let id: String
    private let title: String
    private let caption: String?
    /// Whether its rows share one card, or bring cards of their own.
    private let carded: Bool
    /// The settings' search finds a row of it, not the group: that row's title lights, not the group's.
    private let item: Bool
    /// What stands at the end of its title, as a button that goes where its rows are changed.
    private let accessory: AnyView?
    private let content: Content

    init(
        _ id: String, _ title: String, caption: String? = nil, carded: Bool = true, item: Bool = false, accessory: AnyView? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.id = id
        self.title = title
        self.caption = caption
        self.carded = carded
        self.item = item
        self.accessory = accessory
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: SettingsGroupTitle.gap) {
            HStack(alignment: .bottom, spacing: 12) {
                SettingsGroupTitle(title, caption: caption)
                if let accessory {
                    Spacer(minLength: 0)
                    accessory
                }
            }
            if carded {
                VStack(spacing: 0) {
                    content
                }
                .card(coversCorners: true)
            } else {
                VStack(spacing: 12) {
                    content
                }
            }
        }
        .settingsLit(id, item: item)
    }
}

/// When the snooze menus' days wake, and the way back to Motile's own times.
private struct SnoozeSettingsGroup: View {
    @Environment(AppStore.self) private var store
    @Binding var removal: Removal?

    var body: some View {
        @Bindable var store = store
        SettingsGroup("snooze", "Snooze", caption: SnoozeTimes.caption) {
            row("Tomorrow", time: $store.snoozeTimes.tomorrow)
            ThemeDivider()
            row("Next Week (Monday)", time: $store.snoozeTimes.nextWeek)
            ThemeDivider()
            SettingsRow {
                SettingsLabel("Default times")
            } trailing: {
                ActionButton("Reset", variant: .outline, size: .large) { removal = .snoozeTimes }
                    .disabled(!store.snoozeTimesChanged)
            }
        }
    }

    private func row(_ day: String, time: Binding<String>) -> some View {
        SettingsRow {
            SettingsLabel(day)
        } trailing: {
            TimeField(time: time, size: .large)
                .frame(width: 110)
        }
    }
}

/// The title of a group of settings, with a caption under it when it has one.
struct SettingsGroupTitle: View {
    /// The room between the title and the group's rows.
    static let gap: CGFloat = 12
    /// The room between one group and the next.
    static let groupGap: CGFloat = 22

    let title: String
    var caption: String?

    init(_ title: String, caption: String? = nil) {
        self.title = title
        self.caption = caption
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.ui(.sm))
                .settingsGroupTitle()
            if let caption {
                Text(caption)
                    .font(.ui(.xs))
                    .foregroundStyle(Color.themeMutedStrongerForeground)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 4)
    }
}

/// What a row is about: its name, and under it what it does.
struct SettingsLabel<Footer: View>: View {
    @Environment(\.settingsItemLit) private var lit
    let title: String
    var description: String?
    var icon: Symbol?
    /// A description that is cut on one line instead of wrapped: a path at its start, a sentence at its end.
    var truncates: Text.TruncationMode?
    /// What sets it apart from the rows beside it, as "Default", in a quiet chip beside the title.
    var mark: String?
    /// What keeps it from working, in a chip beside the title.
    var warning: String?
    /// What stands under the description.
    @ViewBuilder var footer: Footer

    init(
        _ title: String, description: String? = nil, icon: Symbol? = nil, truncates: Text.TruncationMode? = nil,
        mark: String? = nil, warning: String? = nil, @ViewBuilder footer: () -> Footer
    ) {
        self.title = title
        self.description = description
        self.icon = icon
        self.truncates = truncates
        self.mark = mark
        self.warning = warning
        self.footer = footer()
    }

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            if let icon {
                Image(icon, size: .md)
                    .foregroundStyle(Color.themeMutedForeground)
                    .frame(height: settingsTitleLine)
                    .offset(y: settingsMarkDrop)
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(verbatim: title)
                        .font(.ui(.sm, weight: .medium))
                        .foundTitle(lit)
                    if let mark {
                        Chip(mark, muted: true, compact: true)
                            .fixedSize()
                            .onLine(settingsTitleLine)
                    }
                    if let warning {
                        Chip(warning, tone: .themeWarning, compact: true)
                            .fixedSize()
                            .onLine(PlatformFont.ui(.sm, weight: .medium).textLineHeight)
                    }
                }
                if let description {
                    Text(description)
                        .font(.ui(.xs))
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(truncates == nil ? nil : 1)
                        .truncationMode(truncates ?? .tail)
                        .fixedSize(horizontal: false, vertical: truncates == nil)
                }
                footer
            }
        }
    }
}

extension SettingsLabel where Footer == EmptyView {
    init(
        _ title: String, description: String? = nil, icon: Symbol? = nil, truncates: Text.TruncationMode? = nil,
        mark: String? = nil, warning: String? = nil
    ) {
        self.init(title, description: description, icon: icon, truncates: truncates, mark: mark, warning: warning) { EmptyView() }
    }
}

/// What the row is about on the left, its controls on the right, centred on its height. The last
/// control stands as far from the row's right as it would in a row of one line, whatever its height,
/// so that the controls of every row line up.
struct SettingsRow<Leading: View, Trailing: View>: View {
    /// How tall the trailing control is.
    let control: CGFloat
    let leading: Leading
    /// The controls, given half the room between them, which each takes so that a click between them
    /// still lands on one.
    let controls: (_ halfGap: CGFloat) -> Trailing

    init(control: CGFloat = ControlSize.large.height, @ViewBuilder leading: () -> Leading, @ViewBuilder trailing: () -> Trailing) {
        let trailing = trailing()
        self.init(control: control, leading: leading, controls: { _ in trailing })
    }

    init(
        control: CGFloat = ControlSize.large.height, @ViewBuilder leading: () -> Leading,
        @ViewBuilder controls: @escaping (_ halfGap: CGFloat) -> Trailing
    ) {
        self.control = control
        self.leading = leading()
        self.controls = controls
    }

    private var edge: CGFloat { settingsInset - rowOutset(for: control) }

    var body: some View {
        HStack(spacing: settingsRowSpacing) {
            leading
                .padding(.vertical, settingsLabelPadding)
            Spacer(minLength: 12)
            HStack(spacing: settingsButtonGap) { controls(settingsButtonGap / 2) }
                .fixedSize()
                .padding(.trailing, edge - settingsInset)
        }
        .padding(.horizontal, settingsInset)
        .frame(minHeight: settingsRowHeight)
    }
}

private let settingsFoldGap: CGFloat = 8
/// How far the rows a `SettingsFoldRow` folds away stand in, so their names line up with its own
/// past the chevron.
let settingsFoldIndent = IconSize.sm.rawValue + settingsFoldGap

/// A row that folds the rows under it away, with a control of its own.
struct SettingsFoldRow<Trailing: View>: View {
    let title: String
    let description: String?
    let icon: Symbol?
    let value: String?
    let control: CGFloat
    let open: Bool
    let toggle: () -> Void
    let trailing: Trailing
    @State private var hovered = false
    /// The pointer is on its control, which the row's light would hide, so the row stays unlit.
    @State private var onControl = false

    init(
        _ title: String, description: String? = nil, icon: Symbol? = nil, value: String? = nil,
        control: CGFloat = ControlSize.large.height, open: Bool, toggle: @escaping () -> Void, @ViewBuilder trailing: () -> Trailing
    ) {
        self.title = title
        self.description = description
        self.icon = icon
        self.value = value
        self.control = control
        self.open = open
        self.toggle = toggle
        self.trailing = trailing()
    }

    var body: some View {
        SettingsRow(control: control) {
            HStack(alignment: .top, spacing: settingsFoldGap) {
                Chevron(open: open)
                    .foregroundStyle(Color.themeMutedForeground)
                    .frame(height: settingsTitleLine)
                    .offset(y: settingsMarkDrop)
                SettingsLabel(title, description: description, icon: icon)
            }
            .allowsHitTesting(false)
        } trailing: {
            HStack(spacing: settingsRowSpacing) {
                if let value {
                    Text(value)
                        .font(.ui(.sm).monospacedDigit())
                        .foregroundStyle(Color.themeMutedForeground)
                        .allowsHitTesting(false)
                }
                trailing.onHover { onControl = $0 }
            }
        }
        .background {
            Button(action: toggle) { Color.clear }
                .buttonStyle(.highlight(radius: 0, hovered: hovered && !onControl))
                .accessibilityLabel(title)
                .accessibilityValue(open ? "Expanded" : "Collapsed")
        }
        .onHover { hovered = $0 }
    }
}

/// A setting each server has, under one switch for every server, those linked later too, which folds
/// the servers' own away. While no server can keep that one, the servers' stand alone.
private struct ServerSwitches<Row: View>: View {
    @Environment(AppStore.self) private var store
    let all: WritableKeyPath<AllServers, Bool>
    let servers: [Server]
    let isOn: (Server) -> Bool
    @ViewBuilder let row: (Server) -> Row
    @State private var open = false

    var body: some View {
        if store.allServers.available {
            SettingsFoldRow(
                "All servers", value: "\(servers.count(where: isOn)) of \(servers.count)",
                control: Switch.height, open: open, toggle: { open.toggle() }
            ) {
                Switch(isOn: Binding { store.allServers[keyPath: all] } set: {
                    var settings = store.allServers
                    settings[keyPath: all] = $0
                    store.setAllServers(settings)
                })
            }
            if open {
                ForEach(servers) { server in
                    ThemeDivider()
                    row(server).padding(.leading, settingsFoldIndent)
                }
            }
        } else {
            ForEach(servers) { server in
                row(server)
                if server.id != servers.last?.id { ThemeDivider() }
            }
        }
    }
}

extension ServerSwitches where Row == ServerSwitchRow {
    init(_ all: WritableKeyPath<AllServers, Bool>, servers: [Server], isOn: @escaping (Server) -> Bool, set: @escaping (Bool, Server) -> Void) {
        self.init(all: all, servers: servers, isOn: isOn) { ServerSwitchRow(server: $0, isOn: isOn($0), set: set) }
    }
}

/// A server's own switch.
private struct ServerSwitchRow: View {
    let server: Server
    let isOn: Bool
    let set: (Bool, Server) -> Void

    var body: some View {
        SettingsRow(control: Switch.height) {
            SettingsLabel(server.name, description: server.deleting ? "Deleting" : nil, icon: server.icon.symbol)
        } trailing: {
            Switch(isOn: Binding { isOn } set: { set($0, server) })
        }
    }
}

/// Said on a page with nothing to set yet.
struct SettingsNote: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .font(.ui(.sm))
            .foregroundStyle(Color.themeMutedForeground)
            .fixedSize(horizontal: false, vertical: true)
            .padding(settingsInset)
            .frame(maxWidth: .infinity, alignment: .leading)
            .card()
    }
}

/// Stands in for a server's menu while it is deleted completely.
private struct DeletingButton: View {
    let size: ControlSize

    var body: some View {
        ActionButton("Delete", variant: .outline, size: size, pending: true, pendingTitle: "Deleting") {}
    }
}
#endif
