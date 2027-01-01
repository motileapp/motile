#if os(iOS)
import MotileShared
import SwiftUI

/// The settings' sections in groups, each pushing its page, or selected beside it on a wide
/// sheet. While a search is typed, the groups it finds take their place.
struct SettingsSections: View {
    private static let groups: [[SettingsSection]] = [[.general, .notifications], [.accounts, .servers, .agentGateway, .mcpGateway, .projects], [.pullRequests, .textGeneration, .voice], [.integrations]]

    @Environment(AppStore.self) private var store
    /// The section shown beside the list, on a wide sheet, lit in it. Without one, each pushes.
    var selected: SettingsSection?
    let choose: (SettingsSection) -> Void
    /// The result the arrow keys are on, which return opens, lit only while a keyboard is connected.
    @State private var highlighted = Highlight()

    var body: some View {
        @Bindable var store = store
        ScrollViewReader { proxy in
            SettingsList { sections }
                .overlay(alignment: .top) {
                    if !store.settingsQuery.isEmpty && store.settingsFound.isEmpty { EmptyNote("No settings found") }
                }
                .bottomSearch(text: $store.settingsQuery, prompt: "Search", focusAsked: $store.settingsSearchFocusAsked)
                .steersSettingsSearch(highlighted: highlighted, open: open)
                .onChange(of: highlighted.shown) { _, shown in
                    let found = store.settingsFound
                    guard let shown, found.indices.contains(shown) else { return }
                    proxy.scrollTo(found[shown].id)
                }
        }
    }

    private func open(_ entry: SettingsEntry) {
        store.openSettingsFound(entry)
        choose(entry.section)
    }

    @ViewBuilder private var sections: some View {
        if store.settingsQuery.isEmpty {
            if !store.signIns.isEmpty {
                Section {
                    ForEach(store.signIns) { signIn in
                        if selected == nil {
                            NavigationLink(value: SettingsStep.signIn(signIn)) { row(signIn) }
                        } else {
                            Button { store.open(signIn) } label: { row(signIn) }
                        }
                    }
                }
            }
            ForEach(Self.groups, id: \.self) { group in
                Section {
                    ForEach(group) { section in
                        if let selected {
                            Button { choose(section) } label: { row(section) }
                                .foregroundStyle(Color.themeForeground)
                                .listRowBackground(selected == section ? Surface.card.color(.rowSelected) : Surface.card.color)
                        } else {
                            NavigationLink(value: SettingsStep.section(section)) { row(section) }
                        }
                    }
                }
            }
        } else {
            results
        }
    }

    private func row(_ signIn: NeededSignIn) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(signIn.title)
                    .foregroundStyle(Color.themeForeground)
                Text(dotted: signIn.detail)
                    .font(.footnote)
                    .foregroundStyle(Color.themeMutedForeground)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        } icon: {
            SettingsTile(symbol: .triangleAlert, color: .themeWarning)
        }
    }

    private func row(_ section: SettingsSection) -> some View {
        Label {
            Text(section.title)
        } icon: {
            SettingsTile(symbol: section.symbol)
        }
    }

    private var results: some View {
        Section {
            ForEach(Array(store.settingsFound.enumerated()), id: \.element.id) { index, entry in
                Button { open(entry) } label: {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(entry.title)
                                .foregroundStyle(Color.themeForeground)
                            Text(entry.section.title)
                                .font(.footnote)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                    } icon: {
                        SettingsTile(symbol: entry.section.symbol)
                    }
                }
                .listRowBackground(store.shortcuts.shown && highlighted.index == index ? Surface.card.color(.row) : Surface.card.color)
                .id(entry.id)
            }
        }
    }
}

/// One section of the settings as a list of the system's groups, scrolled to the group a search
/// picked.
struct SettingsPage: View {
    static let linksCaption = "A server's threads and bots work on the servers it controls too."

    @Environment(AppStore.self) private var store
    @Environment(PushNotifications.self) private var push
    let section: SettingsSection
    @AppStorage("appearance") private var appearance = Appearance.system
    @State private var editedAccount: EditedAccount?
    @State private var removal: Removal?
    @State private var projectQuery = ""

    var body: some View {
        ScrollViewReader { proxy in
            searching(SettingsList {
                switch section {
                case .general: general
                case .notifications: notifications
                case .servers: servers
                case .accounts: agentAccounts
                case .projects: projects
                case .textGeneration: textGeneration
                case .pullRequests: pullRequests
                case .keyboard, .agentGateway, .mcpGateway, .voice: EmptyView()
                case .integrations: integrations
                }
            })
            .onChange(of: store.settingsTarget, initial: true) {
                guard let target = store.settingsTarget, store.settings == section, store.settingsTargetAccount == nil else { return }
                // A lazy list guesses the rows it hasn't built yet, so the scroll is set right once they are.
                withAnimation {
                    proxy.scrollTo(target, anchor: .center)
                } completion: {
                    withAnimation { proxy.scrollTo(target, anchor: .center) }
                }
                store.settingsTarget = nil
            }
        }
        .onAppear { store.refreshMediaStorage() }
        .confirmsRemoval($removal)
        .sheet(item: $editedAccount) { edited in
            AgentAccountSheet(server: edited.server, account: edited.account, signsIn: edited.signsIn)
                .sheetSurface()
        }
    }

    @ViewBuilder private func searching(_ list: some View) -> some View {
        if section == .projects {
            list.bottomSearch(text: $projectQuery, prompt: "Search projects")
        } else {
            list
        }
    }

    @ViewBuilder private var general: some View {
        Section(titled: "Account") {
            LabeledContent("Signed in as", value: store.account.signedIn ? store.account.email : "Not signed in")
                .lineLimit(1)
                .truncationMode(.middle)
            if store.account.signedIn {
                Button("Sign Out", role: .destructive) { store.signOut() }
                    .foregroundStyle(Color.themeDestructive)
            }
        }
        .settingsTarget("account")

        Section(titled: "Appearance") {
            Picker(selection: $appearance) {
                ForEach(Appearance.allCases) { Text($0.label).tag($0) }
            } label: {
                SettingsItemTitle("Theme")
            }
            .settingsItem("appearance")
        }

        Section {
            Picker(selection: Bindable(store).steers) {
                Text("Queue").tag(false)
                Text("Steer").tag(true)
            } label: {
                SettingsItemTitle("Sent while the agent works")
            }
            .settingsItem("messages")
        } header: {
            SettingsHeader("Messages")
        } footer: {
            Text(AppStore.steersDescription(store.steers))
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            Toggle(isOn: Bindable(store).workingShelf) { SettingsItemTitle("Working shelf") }
                .settingsItem("working-shelf")
        } header: {
            SettingsHeader("Sidebar")
        } footer: {
            Text(workingShelfDescription)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            Picker(selection: Bindable(store).autoArchiveDays) {
                ForEach(autoArchiveChoices, id: \.self) { Text(autoArchiveLabel($0)).tag($0) }
            } label: {
                SettingsItemTitle("Archive read threads")
            }
            .settingsItem("auto-archive")
        } header: {
            SettingsHeader("Threads")
        } footer: {
            Text(autoArchiveDescription)
                .foregroundStyle(Color.themeMutedForeground)
        }

        SnoozeSettingsSection(removal: $removal)

        Section {
            Toggle(isOn: Bindable(store).showsTurnChanges) { SettingsItemTitle("Turn changes") }
                .settingsItem("turn-changes")
        } header: {
            SettingsHeader("Transcript")
        } footer: {
            Text(turnChangesDescription)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            LabeledContent {
                Text(store.mediaStorageUsed)
            } label: {
                SettingsItemTitle("Images and videos")
            }
            .settingsItem("storage")
            Button("Clear Images and Videos", role: .destructive) { store.clearMedia() }
                .foregroundStyle(Color.themeDestructive)
                .disabled((store.mediaStorage?.used ?? 0) == 0)
        } header: {
            SettingsHeader("Storage")
        } footer: {
            Text("Kept on this \(Platform.device) so threads open with them. Your servers keep them all.")
                .foregroundStyle(Color.themeMutedForeground)
        }

        if let logFile = store.logFile {
            Section {
                ShareLink("Share Log", item: logFile)
            } header: {
                SettingsHeader("Troubleshooting")
            } footer: {
                Text(logDescription)
                    .foregroundStyle(Color.themeMutedForeground)
            }
            .settingsTarget("log")
        }

        Section(titled: "About") {
            LabeledContent {
                Text(store.updater.current)
            } label: {
                SettingsItemTitle("Version")
            }
            .settingsItem("updates")
        }
    }

    /// Whether the phone shows the alerts its servers push, which ones, and the Live Activity.
    @ViewBuilder private var notifications: some View {
        let mode = store.notificationSettings.mode
        let refused = push.permission == .denied
        Section {
            Toggle(isOn: Binding { mode != .off && !refused } set: { turnNotifications(on: $0) }) {
                SettingsItemTitle("Notifications")
            }
            .settingsItem("notifications")
            if mode.notifies && !refused {
                Toggle("Sound", isOn: Binding { mode == .notificationsAndSound } set: {
                    setNotificationMode($0 ? .notificationsAndSound : .notifications)
                })
            }
            if refused {
                Button { UIApplication.shared.open(URL(string: UIApplication.openNotificationSettingsURLString)!) } label: {
                    SettingsActionLabel("Open Settings", symbol: .settings)
                }
            }
        } footer: {
            Text(refused ? NotificationsText.refusedOnPhone : NotificationsText.mode)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
            Toggle(isOn: notificationSetting(\.toasts)) { SettingsItemTitle("In-app notifications") }
                .settingsItem("toasts")
        } footer: {
            Text(NotificationsText.toasts)
                .foregroundStyle(Color.themeMutedForeground)
        }

        alertChoices(NotificationsText.threads, AlertChoices.threads)
            .disabled(mode == .off || refused)
            .settingsTarget("alert-threads")
        alertChoices(NotificationsText.bots, AlertChoices.bots)
            .disabled(mode == .off || refused)
            .settingsTarget("alert-bots")

        Section {
            Toggle(isOn: notificationSetting(\.live)) { SettingsItemTitle("Live Activities") }
                .settingsItem("live-activities")
        } footer: {
            Text(NotificationsText.live)
                .foregroundStyle(Color.themeMutedForeground)
        }

        Section {
        } footer: {
            Text(NotificationsText.widget)
                .foregroundStyle(Color.themeMutedForeground)
        }
    }

    private func alertChoices(_ title: String, _ rows: [AlertChoices.Row]) -> some View {
        Section(titled: title) {
            ForEach(rows, id: \.title) { row in
                Toggle(row.title, isOn: notificationSetting((\NotificationSettings.choices).appending(path: row.choice)))
            }
        }
    }

    /// Turning notifications on asks the system first; while it refuses, they stay off.
    private func turnNotifications(on: Bool) {
        guard on else { return setNotificationMode(.off) }
        Task {
            guard await push.requestPermission() else { return }
            setNotificationMode(.notificationsAndSound)
        }
    }

    private func setNotificationMode(_ mode: NotificationMode) {
        var settings = store.notificationSettings
        settings.mode = mode
        store.setNotificationSettings(settings)
    }

    private func notificationSetting(_ setting: WritableKeyPath<NotificationSettings, Bool>) -> Binding<Bool> {
        Binding { store.notificationSettings[keyPath: setting] } set: {
            var settings = store.notificationSettings
            settings[keyPath: setting] = $0
            store.setNotificationSettings(settings)
        }
    }

    @ViewBuilder private var servers: some View {
        Section {
            NavigationLink {
                AddServerPage().glassBackButton()
            } label: {
                SettingsActionLabel("Add Server", symbol: .plus)
            }
            ForEach(store.servers) { server in
                NavigationLink {
                    ServerSettingsPage(serverID: server.id, removed: false).glassBackButton()
                } label: {
                    ServerSummary(server: server)
                        .padding(.vertical, 2)
                }
            }
        }
        .settingsTarget("servers")
        LinksSection()
            .settingsTarget("links")
        backup
        relay
        let updating = store.servers.filter { $0.state == .connected && $0.autoUpdate != nil }
        if !updating.isEmpty {
            SettingsToggles(
                "Update Automatically", toggle: "Update automatically", servers: updating, all: allServers(\.autoUpdate), caption: Server.autoUpdateCaption
            ) { server in
                Binding { server.autoUpdate == true } set: { store.setAutoUpdate($0, on: server) }
            }
            .settingsTarget("auto-update")
        }
        let continuing = store.servers.filter { $0.state == .connected && store.canChooseRestart($0) }
        if !continuing.isEmpty {
            SettingsToggles(
                "Continue After Usage Limits", toggle: "Continue after usage limits", servers: continuing, all: allServers(\.continueAfterLimits),
                caption: "A thread whose agent reached its usage limit goes on once the limit resets."
            ) { server in
                Binding { server.continueAfterLimits } set: {
                    store.setContinueSettings(afterLimits: $0, afterRestarts: server.continueAfterRestarts, on: server)
                }
            }
            .settingsTarget("continue-limits")
            SettingsToggles(
                "Continue After Restarts", toggle: "Continue after restarts", servers: continuing, all: allServers(\.continueAfterRestarts),
                caption: "When your server comes back from a restart, agents that were working carry on."
            ) { server in
                Binding { server.continueAfterRestarts } set: {
                    store.setContinueSettings(afterLimits: server.continueAfterLimits, afterRestarts: $0, on: server)
                }
            }
            .settingsTarget("continue-restarts")
        }
        let switching = store.servers.filter { $0.state == .connected && $0.keepsAccountSwitching }
        if !switching.isEmpty {
            SettingsToggles(
                "Pick the Account for New Threads", toggle: "Pick the account for new threads", servers: switching,
                all: allServers(\.pickAccountForNewThreads), caption: "New threads start on the account with the most room."
            ) { server in
                Binding { server.picksAccountForNewThreads } set: {
                    store.setAccountSwitching(newThreads: $0, atLimits: server.switchesAccountsAtLimits, on: server)
                }
            }
            .settingsTarget("pick-account")
            SettingsToggles(
                "Switch Accounts at Usage Limits", toggle: "Switch accounts at usage limits", servers: switching,
                all: allServers(\.switchAccountsAtLimits),
                caption: "A thread whose account reaches its limit goes on with the account with the most room."
            ) { server in
                Binding { server.switchesAccountsAtLimits } set: {
                    store.setAccountSwitching(newThreads: server.picksAccountForNewThreads, atLimits: $0, on: server)
                }
            }
            .settingsTarget("switch-accounts")
        }
        let computerUse = store.servers.filter { $0.state == .connected && $0.computerUse != nil }
        if !computerUse.isEmpty {
            let caption = "Agents can see and use the apps on the server's screen."
            Section {
                if let everyServer = allServers(\.computerUse) {
                    AllServersRows("Computer Use", caption: caption, all: everyServer, servers: computerUse, isOn: { $0.computerUse?.enabled == true }) {
                        ComputerUseRow(server: $0)
                    }
                } else {
                    ForEach(computerUse) { ComputerUseRow(server: $0) }
                }
            } header: {
                SettingsHeader("Computer Use")
            } footer: {
                Text(caption).foregroundStyle(Color.themeMutedForeground)
            }
            .settingsTarget("computer-use")
        }
        let answering = store.servers.filter { $0.state == .connected && $0.computerUse != nil && $0.answerDialogs != nil }
        if !answering.isEmpty {
            SettingsToggles(
                "Answer System Dialogs", toggle: "Answer system dialogs", servers: answering, all: allServers(\.answerDialogs),
                caption: Server.answerDialogsCaption
            ) { server in
                Binding { server.answerDialogs == true } set: { store.setAnswerDialogs($0, on: server) }
            }
            .settingsTarget("answer-dialogs")
        }
        let approving = store.servers.filter { $0.state == .connected && $0.autoApprove != nil }
        if !approving.isEmpty {
            SettingsToggles(
                "Dangerously Auto-Approve", toggle: "Dangerously auto-approve", servers: approving, all: allServers(\.autoApprove),
                caption: Server.autoApproveCaption
            ) { server in
                Binding { server.autoApprove == true } set: { store.setAutoApprove($0, on: server) }
            }
            .settingsTarget("auto-approve")
        }
        let lackingFullDiskAccess = store.servers.filter { $0.state == .connected && $0.fullDiskAccess != nil }
        if !lackingFullDiskAccess.isEmpty {
            Section(titled: "Full Disk Access") {
                ForEach(lackingFullDiskAccess) { server in
                    if let notice = server.fullDiskAccess {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(server.name)
                            Text(notice.message)
                                .font(.footnote)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                        Button { store.openPrivacySettings(notice.opens, on: server) } label: {
                            SettingsActionLabel(notice.opens.label, symbol: .settings)
                        }
                    }
                }
            }
            .settingsTarget("full-disk-access")
        }
        if !store.removedServers.isEmpty {
            Section(titled: "Unlinked Servers") {
                ForEach(store.removedServers) { server in
                    NavigationLink {
                        ServerSettingsPage(serverID: server.id, removed: true).glassBackButton()
                    } label: {
                        SettingsItem(server.name, description: server.deleting ? "Deleting" : "Its threads stay readable from the copies") {
                            SettingsTile(symbol: server.icon.symbol)
                        }
                    }
                }
            }
            .settingsTarget("removed-servers")
        }
    }

    /// Turns the setting on for every server, those linked later too; nil while no server can keep it.
    private func allServers(_ setting: WritableKeyPath<AllServers, Bool>) -> Binding<Bool>? {
        guard store.allServers.available else { return nil }
        return Binding { store.allServers[keyPath: setting] } set: {
            var settings = store.allServers
            settings[keyPath: setting] = $0
            store.setAllServers(settings)
        }
    }

    /// The account's own iroh relay, which every device uses in place of Motile's.
    @ViewBuilder private var relay: some View {
        let url = store.account.relay
        Section {
            NavigationLink {
                RelaySheet(url: url).glassBackButton()
            } label: {
                SettingsItem("Relay", description: url ?? "Motile's relay", truncates: .middle) {
                    SettingsTile(symbol: .radioTower)
                }
            }
            if url != nil {
                Button("Reset to Default", role: .destructive) { removal = .relay }
                    .foregroundStyle(Color.themeDestructive)
            }
        } header: {
            SettingsHeader("Relay")
        } footer: {
            if url != nil {
                Text("Your servers, clients and gateway reach each other through it when they can't connect directly.")
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .settingsTarget("relay")
    }

    /// The account's S3 bucket, which every server backs up to and syncs through.
    @ViewBuilder private var backup: some View {
        let on = store.backup.bucket != nil
        Section {
            NavigationLink {
                BackupSheet(bucket: store.backup.bucket).glassBackButton()
            } label: {
                SettingsItem("S3 bucket", description: on ? store.backup.description : "Not set up", truncates: .middle) {
                    SettingsTile(symbol: .cloudUpload)
                }
            }
            if on {
                Button("Turn Off", role: .destructive) { removal = .backup }
                    .foregroundStyle(Color.themeDestructive)
            }
        } header: {
            SettingsHeader("Backup")
        } footer: {
            Text(on ? "Your servers keep their threads, images and files in it, and sync through it." : store.backup.description)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .settingsTarget("backup")
    }

    @ViewBuilder private var agentAccounts: some View {
        if store.servers.isEmpty {
            SettingsNote("Your providers and their accounts are set on each of your servers, once you have one.")
        } else {
            ForEach(store.servers) { server in
                Section {
                    agentAccounts(of: server)
                } header: {
                    Label(server.name, symbol: .server, size: .sm)
                        .settingsGroupTitle()
                } footer: {
                    if let reason = server.accountsUnavailable {
                        Text(reason)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
            .settingsTarget("agent-accounts")
        }
    }

    /// A row for each agent: who it signs in as and its version. Its accounts and update are on its page.
    @ViewBuilder private func agentAccounts(of server: Server) -> some View {
        ForEach(server.agentReleases) { release in
            NavigationLink(value: SettingsStep.agent(serverID: server.id, agent: release.agent)) {
                HStack(spacing: 12) {
                    let accounts = server.accounts(of: release.agent)
                    let account = accounts.first(where: \.signInAgain) ?? accounts.first
                    let summary = release.version == nil || server.accountsUnavailable != nil ? nil : server.accountsSummary(of: release.agent)
                    let warning = release.failureWarning ?? (summary == nil ? nil : account?.signInWarning)
                    SettingsItem(release.agent.name, description: summary ?? release.settingsDescription, warning: warning) {
                        AgentIcon(agent: release.agent, size: SettingsTile.symbolSize, muted: release.version == nil)
                            .frame(width: SettingsTile.size, height: SettingsTile.size)
                    }
                    Spacer(minLength: 0)
                    if release.updating {
                        Spinner()
                            .foregroundStyle(Color.themeMutedForeground)
                    } else if warning != nil {
                        // The chip needs the room. Its page says the version.
                        EmptyView()
                    } else if release.behind, release.updateCommand != nil {
                        Chip("Update", tone: .themePrimary, compact: true)
                            .fixedSize()
                    } else if let version = release.version {
                        Text(verbatim: "v\(version)")
                            .font(.footnote.monospacedDigit())
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
            }
        }
    }

    @ViewBuilder private var projects: some View {
        let found = store.projects.matching(projectQuery)
        Section {
            NavigationLink {
                CommandPanel(start: store.addProjectPage, inStack: true).glassBackButton()
            } label: {
                SettingsActionLabel("Add Project", symbol: .plus)
            }
            .disabled(store.servers.isEmpty)
            ForEach(found) { project in
                NavigationLink {
                    ProjectSettingsPage(projectID: project.id).glassBackButton()
                } label: {
                    SettingsItem(project.name, description: project.path, truncates: .head) {
                        ProjectIcon(project: project, size: SettingsTile.symbolSize)
                            .frame(width: SettingsTile.size, height: SettingsTile.size)
                    }
                }
            }
        }
        .settingsTarget("projects")
        if found.isEmpty && !projectQuery.isEmpty {
            EmptyNote("No projects found")
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
        }
    }

    @ViewBuilder private var textGeneration: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.protocolVersion >= 4 }
        if servers.isEmpty {
            SettingsNote("The model that writes thread titles, branch names, commit messages and pull requests is set on each of your servers, once one is connected.")
        } else {
            writers(.text, on: servers)
                .settingsTarget("text-model")
            let dictating = servers.filter(\.picksWriters)
            if !dictating.isEmpty {
                writers(.dictation, on: dictating)
                    .settingsTarget("dictation-model")
            }
            let asking = servers.filter(\.answersPanel)
            if !asking.isEmpty {
                writers(.ask, on: asking)
                    .settingsTarget("ask-model")
            }
            let naming = servers.filter { $0.protocolVersion >= 6 }
            if !naming.isEmpty {
                Section {
                    ForEach(naming) { server in
                        NavigationLink {
                            BranchNamesPage(serverID: server.id).glassBackButton()
                        } label: {
                            LabeledContent {
                                Text(server.namesBranchesByDefault ? "Default" : "Custom")
                            } label: {
                                if naming.count > 1 {
                                    ServerItem(server)
                                } else {
                                    SettingsItemTitle("Branch Names", standsForGroup: true)
                                }
                            }
                        }
                    }
                } header: {
                    if naming.count > 1 { SettingsHeader("Branch Names") }
                } footer: {
                    Text("How the writer is told to name the branches it makes.")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                .settingsTarget("branch-names")
            }
        }
    }

    /// A writer's model and reasoning: in place with one server, a page for each with more.
    private func writers(_ purpose: WriterPurpose, on servers: [Server]) -> some View {
        Section {
            if servers.count == 1, let server = servers.first {
                WriterRows(server: server, purpose: purpose)
            } else {
                ForEach(servers) { server in
                    NavigationLink {
                        WriterPage(serverID: server.id, purpose: purpose).glassBackButton()
                    } label: {
                        LabeledContent {
                            Text(server.writerSummary(purpose))
                        } label: {
                            ServerItem(server)
                        }
                    }
                }
            }
        } header: {
            SettingsHeader(purpose.title)
        } footer: {
            Text(purpose.caption + ".")
                .foregroundStyle(Color.themeMutedForeground)
        }
    }

    private var integrations: some View {
        Section {
            ForEach(Integration.allCases) { integration in
                Toggle(isOn: Binding { store.isOn(integration) } set: { store.setIntegration(integration, on: $0) }) {
                    HStack(spacing: 12) {
                        IntegrationLogo(integration: integration)
                        VStack(alignment: .leading, spacing: 2) {
                            SettingsItemTitle(integration.title)
                            Text(integration.summary)
                                .font(.footnote)
                                .foregroundStyle(Color.themeMutedForeground)
                        }
                    }
                }
                .settingsItem("integration-\(integration.rawValue)")
            }
        } header: {
            SettingsHeader("Issue Trackers")
        } footer: {
            Text("Each one that is on has a tab in the right panel.").foregroundStyle(Color.themeMutedForeground)
        }
    }

    @ViewBuilder private var pullRequests: some View {
        let servers = store.servers.filter { $0.state == .connected && $0.protocolVersion >= 9 }
        if servers.isEmpty {
            SettingsNote("What your servers do once a thread's pull request merges is set on each of them, once one is connected.")
        } else {
            let doneOnMerge = { (server: Server) in
                Binding { server.doneOnMerge } set: {
                    store.setPullRequestSettings(doneOnMerge: $0, on: server)
                }
            }
            let cleansWorktrees = { (server: Server) in
                Binding { server.cleanMergedWorktrees } set: {
                    store.setPullRequestSettings(cleanMergedWorktrees: $0, on: server)
                }
            }
            let cleansMergedWorktrees = Section {
                ForEach(servers) { server in
                    Picker(selection: cleansWorktrees(server)) {
                        ForEach(server.worktreeCleanups) { Text($0.title).tag($0) }
                    } label: {
                        ServerItem(server)
                    }
                }
            } header: {
                SettingsHeader("Clean Up Worktree After Merge")
            }
            .settingsTarget("worktrees")
            let pullsDefaultBranch = { (server: Server) in
                Binding { server.pullDefaultBranch } set: { store.setPullRequestSettings(pullDefaultBranch: $0, on: server) }
            }
            let pulling = servers.filter(\.pullsDefaultBranch)
            if servers.count == 1, let server = servers.first {
                Section {
                    Toggle(isOn: doneOnMerge(server)) { SettingsItemTitle("Archive the thread after merge or close") }
                        .settingsItem("merged")
                }
                cleansMergedWorktrees
                if server.pullsDefaultBranch {
                    Section {
                        Toggle(isOn: pullsDefaultBranch(server)) { SettingsItemTitle("Automatically pull") }
                            .settingsItem("pull")
                    } footer: {
                        Text(pullDefaultBranchCaption).foregroundStyle(Color.themeMutedForeground)
                    }
                }
            } else {
                SettingsToggles("Archive the Thread After Merge or Close", toggle: "Archive the thread after merge or close", servers: servers, isOn: doneOnMerge)
                    .settingsTarget("merged")
                cleansMergedWorktrees
                if !pulling.isEmpty {
                    SettingsToggles("Automatically Pull", toggle: "Automatically pull", servers: pulling, caption: pullDefaultBranchCaption, isOn: pullsDefaultBranch)
                        .settingsTarget("pull")
                }
            }
        }
    }
}

/// A server's page: how it is, its agents, its update, and the way to remove it.
private struct ServerSettingsPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let serverID: String
    /// The server was removed from the account, so all that is left to do is delete its copies.
    let removed: Bool
    @State private var removal: Removal?

    var body: some View {
        SettingsList {
            if let server = store.server(serverID), removed {
                if !server.copiedBots.isEmpty { copiedBots(of: server) }
                Section {
                    if server.deleting {
                        DeletingRow()
                    } else {
                        Button("Delete", role: .destructive) { removal = .serverCompletely(server) }
                            .foregroundStyle(Color.themeDestructive)
                            .disabled(store.restoringBots[server.id] != nil)
                    }
                }
            } else if let server = store.server(serverID) {
                Section {
                    LabeledContent("Status", value: server.stateLabel)
                    if server.state == .connected {
                        LabeledContent("Version", value: server.version)
                        ForEach(Agent.allCases.filter { server.agents[$0] != nil }, id: \.self) { agent in
                            LabeledContent(agent.name, value: server.agents[agent] ?? "")
                        }
                    }
                }
                Section {
                    NavigationLink {
                        ServerIconSheet(serverID: server.id).glassBackButton()
                    } label: {
                        LabeledContent("Icon") { SymbolValue(server.icon.label, symbol: server.icon.symbol) }
                    }
                }
                Section {
                    Picker("Availability", selection: Binding { server.sometimesOff } set: { store.setSometimesOff($0, on: server) }) {
                        Text("Always On").tag(false)
                        Text("Sometimes On").tag(true)
                    }
                } footer: {
                    Text(Server.availabilityCaption)
                }
                if store.isOutdated(server) || server.state == .clientOutdated || store.serverUpdate(of: server) != nil
                    || store.canQueueUpdate(server) || store.hasQueuedUpdate(server) {
                    Section {
                        LabeledContent(updateLabel(server)) {
                            ServerUpdateStatus(server: server, agents: false, variant: .secondary, size: .regular) { EmptyView() }
                        }
                    } footer: {
                        if server.isIncompatible, let error = server.error { Text(error) }
                    }
                }
                Section {
                    if server.deleting {
                        DeletingRow()
                    } else {
                        Button("Unlink Server", role: .destructive) { removal = .server(server) }
                            .foregroundStyle(Color.themeDestructive)
                        Button("Delete", role: .destructive) { removal = .serverCompletely(server) }
                            .foregroundStyle(Color.themeDestructive)
                    }
                }
            }
        }
        .navigationTitle(store.server(serverID)?.name ?? "Server")
        .navigationBarTitleDisplayMode(.inline)
        .confirmsRemoval($removal)
        .onChange(of: store.server(serverID)?.removed != removed) { _, left in
            guard left else { return }
            dismiss()
        }
    }

    /// A removed server's bots, and the connected servers that can take them over.
    private func copiedBots(of server: Server) -> some View {
        let takers = store.botTakers(of: server)
        let restoringTo = store.restoringBots[server.id]
        return Section {
            ForEach(server.copiedBots) { bot in
                SettingsItem(bot.name, description: nil) {
                    BotFace(drawing: store.botFaces[bot.shape] ?? FaceDrawing(), color: bot.color, size: SettingsTile.symbolSize)
                        .frame(width: SettingsTile.size, height: SettingsTile.size)
                }
            }
            if !server.deleting {
                ForEach(takers) { taker in
                    let pending = restoringTo == taker.id
                    SettingsActionButton("Restore Bots to \(taker.name)", symbol: .archiveRestore, pending: pending) {
                        store.restoreBots(of: server, to: taker)
                    }
                    .disabled(restoringTo != nil && !pending)
                }
            }
        } header: {
            SettingsHeader("Bots")
        } footer: {
            Text(takers.isEmpty ? Server.noBotTakersCaption : Server.restoredBotsCaption)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .task { store.loadBotFaces() }
    }

    private func updateLabel(_ server: Server) -> String {
        if store.serverUpdate(of: server) != nil { return "Updating" }
        if store.hasQueuedUpdate(server) { return "Updates when back" }
        if server.state == .clientOutdated { return "App outdated" }
        if server.state == .serverOutdated { return "Update needed" }
        return "Update available"
    }
}

/// The command that links a new server, until that server shows up.
private struct AddServerPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ConnectServerView(isFirst: false)
            .navigationTitle("Add Server")
            .navigationBarTitleDisplayMode(.inline)
            .onChange(of: store.servers.count) { old, new in
                guard new > old else { return }
                dismiss()
            }
    }
}

/// An agent's page on a server: the accounts it signs in with, and its version.
struct AgentSettingsPage: View {
    @Environment(AppStore.self) private var store
    let serverID: String
    let agent: Agent
    @State private var editedAccount: EditedAccount?
    @State private var removal: Removal?

    var body: some View {
        ScrollViewReader { proxy in
            SettingsList {
                if let server = store.server(serverID), let release = server.agentReleases.first(where: { $0.agent == agent }) {
                    if release.version != nil {
                        accounts(on: server)
                    }
                    version(release, on: server)
                }
            }
            .onChange(of: store.settingsTarget, initial: true) {
                guard let account = store.settingsTargetAccount, account.serverID == serverID, account.agent == agent else { return }
                withAnimation { proxy.scrollTo(account.id, anchor: .center) }
                store.settingsTarget = nil
            }
        }
        .navigationTitle(agent.name)
        .navigationBarTitleDisplayMode(.inline)
        .confirmsRemoval($removal)
        .sheet(item: $editedAccount) { edited in
            AgentAccountSheet(server: edited.server, account: edited.account, signsIn: edited.signsIn)
                .sheetSurface()
        }
    }

    @ViewBuilder private func accounts(on server: Server) -> some View {
        Section {
            if let reason = server.accountsUnavailable {
                Text(reason)
                    .foregroundStyle(Color.themeMutedForeground)
            } else {
                ForEach(server.accounts(of: agent)) { account in
                    accountRow(account, on: server)
                        .settingsItem(account.settingsID(on: server))
                }
                Button {
                    editedAccount = EditedAccount(server: server, account: AgentAccount(agent: agent))
                } label: {
                    SettingsActionLabel("Add Account", symbol: .plus)
                }
            }
        } header: {
            SettingsHeader("Accounts")
        } footer: {
            Text("New threads sign in with the default. A thread can move to another account.")
                .foregroundStyle(Color.themeMutedForeground)
        }
    }

    private func accountRow(_ account: AgentAccount, on server: Server) -> some View {
        Button {
            guard !account.gateway else { return store.openSettings(.agentGateway) }
            editedAccount = EditedAccount(server: server, account: account, signsIn: account.needsSignIn)
        } label: {
            SettingsItem(
                account.settingsName, description: account.settingsDescription(isDefault: server.isDefault(account) && account.name != "Default"),
                warning: account.signInWarning
            ) {
                SettingsTile(symbol: account.gateway ? .waypoints : .circleUser)
            }
        }
        .swipeActions {
            if !account.gateway {
                Button("Remove", role: .destructive) { removal = .account(account, on: server) }
                    .tint(Color.themeDestructive)
            }
        }
        .contextMenu {
            if let signIn = account.signInLabel {
                Button(signIn) { editedAccount = EditedAccount(server: server, account: account, signsIn: true) }
            }
            if !account.gateway {
                Button("Edit") { editedAccount = EditedAccount(server: server, account: account) }
            }
            if !server.isDefault(account) {
                Button("Make Default") { store.makeAgentAccountDefault(account, on: server) }
            }
            if !account.gateway {
                Divider()
                Button("Remove Account", role: .destructive) { removal = .account(account, on: server) }
            }
        }
    }

    private func version(_ release: AgentRelease, on server: Server) -> some View {
        Section {
            HStack(spacing: 12) {
                SettingsItem(release.version.map { "v\($0)" } ?? "Not installed", description: release.versionStatus, truncates: nil, warning: release.failureWarning) {
                    EmptyView()
                } footer: {
                    if let failure = release.failure {
                        Text(failure)
                            .font(.footnote.monospaced())
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(4)
                    }
                }
                Spacer(minLength: 0)
                if let title = release.actionTitle {
                    ActionButton(title, variant: .secondary, size: .regular, pending: release.updating, pendingTitle: release.pendingTitle) {
                        store.updateAgent(release.agent, on: server)
                    }
                    .disabled(server.state != .connected)
                }
            }
            .contextMenu {
                if let command = release.updateCommand {
                    Button("Copy \(release.version == nil ? "Install" : "Update") Command") { Platform.copy(command) }
                }
            }
        } header: {
            SettingsHeader("Version")
        } footer: {
            if release.version != nil {
                Text("Running threads keep the version they started with.")
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
    }
}

/// A project's page: where it is, its icon, the script its new worktrees run, and the way to
/// remove it.
private struct ProjectSettingsPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let projectID: String
    @State private var removal: Removal?

    var body: some View {
        SettingsList {
            if let project = store.projects.first(where: { $0.id == projectID }) {
                Section {
                    VStack(spacing: 4) {
                        ProjectIcon(project: project, size: .hero)
                            .padding(.bottom, 8)
                        Text(project.name)
                            .font(.title3.weight(.semibold))
                            .foregroundStyle(Color.themeForeground)
                        Text(project.path)
                            .font(.footnote)
                            .foregroundStyle(Color.themeMutedForeground)
                            .lineLimit(2)
                            .truncationMode(.head)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .listRowBackground(Color.clear)
                }
                Section {
                    if let server = store.server(project.serverID) {
                        LabeledContent("Server", value: server.shortName)
                    }
                }
                Section {
                    NavigationLink {
                        CommandPanel(start: .icon(project.id), inStack: true).glassBackButton()
                    } label: {
                        SettingsActionLabel("Choose Icon", symbol: .image)
                    }
                    if (store.server(project.serverID)?.protocolVersion ?? 0) >= 6 {
                        NavigationLink {
                            WorktreeSetupPage(project: project).glassBackButton()
                        } label: {
                            LabeledContent("Worktree Setup", value: project.setup == nil ? "None" : "Script")
                        }
                    }
                    NavigationLink {
                        VoiceWordsPage(project: project).glassBackButton()
                    } label: {
                        LabeledContent("Dictation Dictionary", value: "\(store.dictation.words(of: project).count)")
                    }
                }
                Section {
                    Button("Remove Project", role: .destructive) { removal = .project(project) }
                        .foregroundStyle(Color.themeDestructive)
                }
            }
        }
        .navigationTitle(store.projects.first { $0.id == projectID }?.name ?? "Project")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: projectID) {
            guard let project = store.projects.first(where: { $0.id == projectID }) else { return }
            store.loadProjectVoiceWords(of: project)
        }
        .confirmsRemoval($removal)
        .onChange(of: store.projects.contains { $0.id == projectID }) { _, kept in
            guard !kept else { return }
            dismiss()
        }
    }
}

/// The shell script that runs in each new worktree of a project before the agent starts there.
private struct WorktreeSetupPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let project: Project
    @State private var script = ""

    var body: some View {
        SettingsList(endsOnFooter: true) {
            Section {
                SettingsTextEditor(placeholder: "cp \"$MOTILE_PROJECT/.env\" . && pnpm install", text: $script, monospaced: true)
            } footer: {
                Text("Runs in each new worktree before the agent starts there, to install what the work needs. $MOTILE_PROJECT is the project's folder.")
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .navigationTitle("Worktree Setup")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                SheetConfirmButton("Save") {
                    store.setSetup(of: project, to: script)
                    dismiss()
                }
                .disabled(script == (project.setup ?? ""))
            }
        }
        .onAppear { script = project.setup ?? "" }
    }
}

/// How a server's writer is told to name the branches it makes, to change and to put back.
private struct WriterPage: View {
    @Environment(AppStore.self) private var store
    let serverID: String
    let purpose: WriterPurpose

    var body: some View {
        SettingsList(endsOnFooter: true) {
            if let server = store.server(serverID) {
                Section {
                    WriterRows(server: server, purpose: purpose)
                } footer: {
                    Text("\(purpose.caption) on \(server.name).")
                        .foregroundStyle(Color.themeMutedForeground)
                }
            }
        }
        .navigationTitle(store.server(serverID)?.name ?? purpose.title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The writer's model, and its reasoning once a model is picked.
private struct WriterRows: View {
    @Environment(AppStore.self) private var store
    let server: Server
    let purpose: WriterPurpose

    var body: some View {
        let pick = server.writer(purpose)
        Picker("Model", selection: Binding { pick.model } set: { store.setWriter(purpose, model: $0, effort: pick.effort, on: server) }) {
            Text("Automatic").tag(String?.none)
            ForEach(server.writerModels) { model in
                Text(model.nameWithProvider).tag(String?.some(model.id))
            }
        }
        if server.picksWriters {
            let effort = server.writerEffort(purpose)
            NavigationLink {
                ChoiceList(
                    title: "Reasoning", options: server.writerEfforts(purpose), chosen: effort, label: Server.writerEffortLabel,
                    symbol: Server.writerEffortSymbol
                ) { store.setWriter(purpose, model: pick.model, effort: $0.isEmpty ? nil : $0, on: server) }
                .glassBackButton()
            } label: {
                LabeledContent("Reasoning") { SymbolValue(Server.writerEffortLabel(effort), symbol: Server.writerEffortSymbol(effort)) }
            }
            .disabled(pick.model == nil)
        }
    }
}

private struct BranchNamesPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let serverID: String
    @State private var text = ""

    var body: some View {
        SettingsList {
            if let server = store.server(serverID) {
                Section {
                    SettingsTextEditor(placeholder: "How to name a branch", text: $text)
                } footer: {
                    Text("How the writer on \(server.name) is told to name the branches it makes.")
                        .foregroundStyle(Color.themeMutedForeground)
                }
                if let suffixed = server.randomBranchSuffix {
                    Section {
                        Toggle("Random suffix", isOn: Binding { suffixed } set: { store.setRandomBranchSuffix($0, on: server) })
                    } footer: {
                        Text(randomBranchSuffixCaption)
                            .foregroundStyle(Color.themeMutedForeground)
                    }
                }
                Section {
                    Button("Reset to Default") {
                        text = server.defaultBranchInstructions
                        store.resetBranchNames(on: server)
                    }
                    .disabled(server.namesBranchesByDefault && text == server.branchInstructions)
                }
            }
        }
        .navigationTitle("Branch Names")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                SheetConfirmButton("Save") {
                    guard let server = store.server(serverID) else { return }
                    store.setBranchInstructions(text, on: server)
                    dismiss()
                }
                .disabled(!changed)
            }
        }
        .onAppear { text = store.server(serverID)?.branchInstructions ?? "" }
    }

    private var changed: Bool {
        text.trimmingCharacters(in: .whitespacesAndNewlines) != store.server(serverID)?.branchInstructions
    }
}

extension View {
    /// What a page does with what was typed in it, under the page and above the keyboard.
    func bottomButton(
        _ title: String, pending: Bool = false, disabled: Bool = false, shown: Bool = true, action: @escaping () -> Void
    ) -> some View {
        safeAreaInset(edge: .bottom) {
            if shown {
                ActionButton(title, variant: .primary, size: .large, pending: pending, round: true, fills: true, glass: true, action: action)
                    .disabled(disabled)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
        }
    }
}

/// The settings' list: the system's inset groups, drawn on the theme's colours.
struct SettingsList<Content: View>: View {
    /// The room under the last section beside the list's own, which keeps it as far from what is under
    /// the page, as a search field, as from the section above it.
    private static var endRoom: CGFloat { 16 }
    /// What a list that ends on a footer has beside that: a list leaves less room under a footer than
    /// under a section, and this makes them alike.
    private static var footerEnd: CGFloat { 16 }
    private let content: Content
    private let endsOnFooter: Bool

    init(endsOnFooter: Bool = false, @ViewBuilder content: () -> Content) {
        self.endsOnFooter = endsOnFooter
        self.content = content()
    }

    var body: some View {
        List {
            content
                .listRowBackground(Surface.card.color)
                .environment(\.surface, .card)
                .listRowSeparatorTint(Surface.card.border)
        }
        .listStyle(.insetGrouped)
        .contentMargins(.bottom, Self.endRoom + (endsOnFooter ? Self.footerEnd : 0), for: .scrollContent)
        .scrollContentBackground(.hidden)
        .background(Color.themeBackground.ignoresSafeArea())
        .tint(Color.themePrimary)
    }
}

/// When the snooze menus' days wake, and the way back to Motile's own times once they are others.
private struct SnoozeSettingsSection: View {
    @Environment(AppStore.self) private var store
    @Binding var removal: Removal?

    var body: some View {
        @Bindable var store = store
        Section {
            TimeField("Tomorrow", time: $store.snoozeTimes.tomorrow)
            TimeField("Next Week (Monday)", time: $store.snoozeTimes.nextWeek)
            if store.snoozeTimesChanged {
                Button("Reset", role: .destructive) { removal = .snoozeTimes }
                    .foregroundStyle(Color.themeDestructive)
            }
        } header: {
            SettingsHeader("Snooze")
        } footer: {
            Text(SnoozeTimes.caption)
                .foregroundStyle(Color.themeMutedForeground)
        }
        .settingsTarget("snooze")
    }
}

/// A row's picture: its symbol, as large as the agents' and projects' icons beside it.
struct SettingsTile: View {
    static let size: CGFloat = 30
    static let symbolSize = IconSize.lg
    let symbol: Symbol
    var color = Color.themeForeground

    var body: some View {
        Image(symbol, size: Self.symbolSize)
            .foregroundStyle(color)
            .frame(width: Self.size, height: Self.size)
    }
}

/// A button's row in a list: its symbol and its words, in the tint.
struct SettingsActionLabel: View {
    let title: String
    let symbol: Symbol

    init(_ title: String, symbol: Symbol) {
        self.title = title
        self.symbol = symbol
    }

    var body: some View {
        Label {
            Text(title)
        } icon: {
            Image(symbol, size: .xl)
        }
        .foregroundStyle(Color.themePrimary)
    }
}

/// A button's row in a list, lit at once under a finger; while `pending`, it has the spinner after
/// its words and takes no press.
struct SettingsActionButton: View {
    let title: String
    let symbol: Symbol
    var pending = false
    let action: () -> Void

    init(_ title: String, symbol: Symbol, pending: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.symbol = symbol
        self.pending = pending
        self.action = action
    }

    var body: some View {
        SettingsRowButton(pending: pending, action: action) {
            HStack {
                SettingsActionLabel(title, symbol: symbol)
                Spacer()
                if pending { Spinner(size: .sm).foregroundStyle(Color.themePrimary) }
            }
        }
    }
}

/// A row of a list that is pressed as a whole, lit at once under a finger. It takes no press while
/// `pending`.
struct SettingsRowButton<Label: View>: View {
    var pending = false
    let action: () -> Void
    @ViewBuilder let label: Label
    @State private var pressed = false

    var body: some View {
        Button(action: action) { label }
            .buttonStyle(SettingsRowStyle(pressed: $pressed, pending: pending))
            .disabled(pending)
            .listRowBackground(pressed && !pending ? Surface.card.color(.row) : Surface.card.color)
    }
}

/// Tells its row it is pressed the moment a finger lands, and thins a row that can't be pressed
/// unless it is pending.
private struct SettingsRowStyle: ButtonStyle {
    @Binding var pressed: Bool
    let pending: Bool
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .opacity(.disabled, when: !enabled && !pending)
            .onChange(of: configuration.isPressed) { pressed = configuration.isPressed }
            .lightsAtOnce(configuration)
    }
}

/// A row that names something, with what it is under it and its picture before it.
struct SettingsItem<Picture: View, Footer: View>: View {
    @Environment(\.settingsItemLit) private var lit
    let title: String
    let description: String?
    /// Cuts the description on one line, or wraps it when `nil`.
    var truncates: Text.TruncationMode? = .tail
    /// What the title names runs through the gateway, which its symbol after it says.
    var proxied = false
    /// What keeps it from working, in a chip beside the title.
    var warning: String?
    @ViewBuilder let picture: Picture
    /// What stands under the description.
    @ViewBuilder let footer: Footer

    init(
        _ title: String, description: String?, truncates: Text.TruncationMode? = .tail, proxied: Bool = false, warning: String? = nil,
        @ViewBuilder picture: () -> Picture, @ViewBuilder footer: () -> Footer
    ) {
        self.title = title
        self.description = description
        self.truncates = truncates
        self.proxied = proxied
        self.warning = warning
        self.picture = picture()
        self.footer = footer()
    }

    var body: some View {
        HStack(spacing: 12) {
            picture
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(verbatim: title)
                        .gatewayMarked(proxied, fontSize: .lg)
                        .foundTitle(lit)
                    if let warning {
                        Chip(warning, tone: .themeWarning, compact: true)
                            .fixedSize()
                            .onLine(UIFont.preferredFont(forTextStyle: .body).textLineHeight)
                    }
                }
                if let description {
                    Text(description)
                        .font(.footnote)
                        .foregroundStyle(Color.themeMutedForeground)
                        .lineLimit(truncates == nil ? nil : 1)
                        .truncationMode(truncates ?? .tail)
                        .fixedSize(horizontal: false, vertical: truncates == nil)
                }
                footer
            }
        }
        .padding(.vertical, 2)
    }
}

extension SettingsItem where Footer == EmptyView {
    init(
        _ title: String, description: String?, truncates: Text.TruncationMode? = .tail, proxied: Bool = false, warning: String? = nil,
        @ViewBuilder picture: () -> Picture
    ) {
        self.init(title, description: description, truncates: truncates, proxied: proxied, warning: warning, picture: picture) { EmptyView() }
    }
}

/// A server's row: its icon and its name, with what keeps it from working under it.
private struct ServerItem: View {
    let server: Server
    let description: String?

    init(_ server: Server, description: String? = nil) {
        self.server = server
        self.description = description
    }

    var body: some View {
        SettingsItem(server.name, description: description, truncates: nil) {
            SettingsTile(symbol: server.icon.symbol)
        }
    }
}

/// A setting each server has: a switch alone when there is one server, a switch for each under
/// the setting's name when there are more. The name heads the group, `toggle` labels the switch alone.
private struct SettingsToggles: View {
    let title: String
    let toggle: String
    let servers: [Server]
    /// Turns it on for every server, those linked later too; nil while no server can keep it.
    var all: Binding<Bool>?
    var caption: String?
    let isOn: (Server) -> Binding<Bool>

    init(
        _ title: String, toggle: String, servers: [Server], all: Binding<Bool>? = nil, caption: String? = nil,
        isOn: @escaping (Server) -> Binding<Bool>
    ) {
        self.title = title
        self.toggle = toggle
        self.servers = servers
        self.all = all
        self.caption = caption
        self.isOn = isOn
    }

    var body: some View {
        Section {
            if let all {
                AllServersRows(title, caption: caption, all: all, servers: servers, isOn: { isOn($0).wrappedValue }) { server in
                    Toggle(isOn: isOn(server)) { ServerItem(server) }
                }
            } else if servers.count == 1, let server = servers.first {
                Toggle(isOn: isOn(server)) { SettingsItemTitle(toggle, standsForGroup: true) }
            } else {
                ForEach(servers) { server in
                    Toggle(isOn: isOn(server)) { ServerItem(server) }
                }
            }
        } header: {
            if servers.count > 1 || all != nil { SettingsHeader(title) }
        } footer: {
            if let caption { Text(caption).foregroundStyle(Color.themeMutedForeground) }
        }
    }
}

/// A setting's switch for every server, those linked later too, over the page with each server's own.
private struct AllServersRows<Row: View>: View {
    let title: String
    let caption: String?
    @Binding var all: Bool
    let servers: [Server]
    let isOn: (Server) -> Bool
    @ViewBuilder let row: (Server) -> Row

    init(
        _ title: String, caption: String?, all: Binding<Bool>, servers: [Server], isOn: @escaping (Server) -> Bool,
        @ViewBuilder row: @escaping (Server) -> Row
    ) {
        self.title = title
        self.caption = caption
        self._all = all
        self.servers = servers
        self.isOn = isOn
        self.row = row
    }

    var body: some View {
        Toggle("All servers", isOn: $all)
        NavigationLink {
            ServersSettingPage(title: title, caption: caption, serverIDs: servers.map(\.id), row: row).glassBackButton()
        } label: {
            LabeledContent("Servers", value: "\(servers.count(where: isOn)) of \(servers.count)")
        }
    }
}

/// Each server's own switch for a setting.
private struct ServersSettingPage<Row: View>: View {
    @Environment(AppStore.self) private var store
    let title: String
    let caption: String?
    let serverIDs: [String]
    @ViewBuilder let row: (Server) -> Row

    var body: some View {
        SettingsList(endsOnFooter: true) {
            Section {
                ForEach(store.servers.filter { serverIDs.contains($0.id) }) { row($0) }
            } footer: {
                if let caption { Text(caption).foregroundStyle(Color.themeMutedForeground) }
            }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// A server's own switch for computer use, with what it still needs.
private struct ComputerUseRow: View {
    @Environment(AppStore.self) private var store
    let server: Server

    var body: some View {
        Toggle(isOn: Binding { server.computerUse?.enabled == true } set: { store.setComputerUse($0, on: server) }) {
            ServerItem(server, description: server.computerUse?.problem)
        }
        if let opens = server.computerUse?.opens {
            Button { store.openPrivacySettings(opens, on: server) } label: {
                SettingsActionLabel(opens.label, symbol: .settings)
            }
        }
    }
}

/// Text to write a few lines of, in a row of its own.
private struct SettingsTextEditor: View {
    let placeholder: String
    @Binding var text: String
    var monospaced = false

    var body: some View {
        TextField(placeholder, text: $text, axis: .vertical)
            .font(monospaced ? .system(.callout, design: .monospaced) : .body)
            .lineLimit(6...16)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .padding(.vertical, 4)
    }
}

/// Said on a page with nothing to set yet.
private struct SettingsNote: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Section {
            Text(text)
                .foregroundStyle(Color.themeMutedForeground)
        }
    }
}

/// Stands in for a server's Delete while it is deleted completely.
private struct DeletingRow: View {
    var body: some View {
        HStack {
            Text("Deleting")
            Spacer()
            Spinner(size: .sm)
        }
        .foregroundStyle(Color.themeMutedForeground)
    }
}

/// The links between the account's servers: what they do, under the title, and the canvas in a
/// card, which opens over the whole screen.
private struct LinksSection: View {
    @Environment(AppStore.self) private var store
    @State private var model = LinksCanvasModel()

    var body: some View {
        Section {
            LinksCard(model: model, height: 400, expand: { store.linksFullScreen = true })
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
                .onChange(of: store.linksFullScreen) { if !store.linksFullScreen { LinksCanvasModel.shown = model } }
                .fullScreenCover(isPresented: Binding { store.linksFullScreen } set: { store.linksFullScreen = $0 }) {
                    LinksFullScreen()
                }
        } header: {
            VStack(alignment: .leading, spacing: 4) {
                SettingsHeader("Connect Servers")
                Text(SettingsPage.linksCaption)
                    .font(.footnote)
                    .foregroundStyle(Color.themeMutedForeground)
                    .textCase(nil)
            }
        }
    }
}

/// The links canvas over the whole screen, with a canvas of its own.
struct LinksFullScreen: View {
    @Environment(\.dismiss) private var dismiss
    @State private var model = LinksCanvasModel()

    var body: some View {
        LinksCanvas(model: model, close: { dismiss() }, fills: true)
            .background(Color.themeBackground.ignoresSafeArea())
            .onAppear { LinksCanvasModel.shown = model }
    }
}
#endif
