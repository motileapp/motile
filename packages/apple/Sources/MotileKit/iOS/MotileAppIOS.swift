#if os(iOS)
import SwiftUI
import UIKit
import UserNotifications

/// What the iOS app's executable runs.
public func runMotile() {
    MotileApp.main()
}

struct MotileApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var store = AppStore()
    @State private var drawer = Drawer()
    @State private var backgroundTime = BackgroundTime()
    @AppStorage("appearance") private var appearance = Appearance.system
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .environment(drawer)
                .environment(delegate.push)
                .foregroundStyle(Color.themeForeground)
                .onAppear {
                    guard !delegate.started else { return }
                    delegate.started = true
                    appearance.apply()
                    // A phone opens on the thread, not on the panel that was open last time.
                    if UIDevice.current.userInterfaceIdiom == .phone { store.rightPanel.isOpen = false }
                    store.start()
                    DemoDriver.startIfRequested(store: store, drawer: drawer)
                }
                .onChange(of: appearance) { appearance.apply() }
                .onChange(of: phase) { backgroundTime.sceneChanged(to: phase) }
                .modifier(PushNotificationsSync(push: delegate.push, store: store))
        }
        .commands { MotileCommands(store: store, drawer: drawer) }
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate {
    var started = false
    let push = PushNotifications()

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = push
        if UITraitCollection.current.displayScale > 0 { ChatText.pixelsPerPoint = UITraitCollection.current.displayScale }
        RowTextView.warmUp()
        // The system's glass bar buttons ignore the tint, so the way back is drawn in the foreground.
        let back = PlatformImage.symbol(.chevronLeft, size: .lg).withTintColor(Theme.foreground, renderingMode: .alwaysOriginal)
        UINavigationBar.appearance().backIndicatorImage = back
        UINavigationBar.appearance().backIndicatorTransitionMaskImage = back
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        push.receivedDeviceToken(deviceToken)
    }
}

/// Gives what is on its way when the client goes to the back, like a message or an upload, the
/// time iOS allows to finish.
final class BackgroundTime {
    private var background = UIBackgroundTaskIdentifier.invalid

    func sceneChanged(to phase: ScenePhase) {
        switch phase {
        case .background:
            guard background == .invalid else { return }
            background = UIApplication.shared.beginBackgroundTask { [weak self] in self?.endBackground() }
        case .active:
            endBackground()
        default:
            break
        }
    }

    private func endBackground() {
        guard background != .invalid else { return }
        UIApplication.shared.endBackgroundTask(background)
        background = .invalid
    }
}

/// What a keyboard with keys can do, on an iPad, on the keys the shortcuts give them.
struct MotileCommands: Commands {
    let store: AppStore
    let drawer: Drawer

    var body: some Commands {
        let keys = store.shortcuts
        CommandGroup(replacing: .newItem) {
            Button("New Thread") { store.newThread() }
                .shortcut("chat.new", in: keys)
            Button("New Thread in This Project") { _ = store.perform("chat.newLocal") }
                .shortcut("chat.newLocal", in: keys)
                .disabled(store.composerProject == nil)
            Button("Choose the Server") { _ = store.perform("composer.server") }
                .shortcut("composer.server", in: keys)
                .disabled(store.draftProjectCopies.isEmpty)
            Button("Next Server") { _ = store.perform("composer.cycleServer") }
                .shortcut("composer.cycleServer", in: keys)
                .disabled(store.draftProjectCopies.isEmpty)
            Button("Go to Thread") { _ = store.perform("threadPicker.toggle") }
                .shortcut("threadPicker.toggle", in: keys)
            Button("Go to File") { _ = store.perform("filePicker.toggle") }
                .shortcut("filePicker.toggle", in: keys)
            Button("Search Project Contents") { _ = store.perform("projectSearch.toggle") }
                .shortcut("projectSearch.toggle", in: keys)
            Button("Commands") { _ = store.perform("commandPalette.toggle") }
                .shortcut("commandPalette.toggle", in: keys)
            Button("Choose the Appearance") { _ = store.perform("appearance.choose") }
                .shortcut("appearance.choose", in: keys)
        }
        CommandGroup(replacing: .sidebar) {
            Button(drawer.isOpen ? "Hide Sidebar" : "Show Sidebar") { drawer.isOpen.toggle() }
                .shortcut("sidebar.toggle", in: keys)
            Button(store.rightPanel.isOpen ? "Hide Right Panel" : "Show Right Panel") { store.rightPanel.isOpen.toggle() }
                .shortcut("rightPanel.toggle", in: keys)
            Button(store.rightPanel.isMaximized ? "Restore Right Panel" : "Maximize Right Panel") { store.rightPanel.toggleMaximized() }
                .shortcut("rightPanel.toggleMaximized", in: keys)
                .disabled(!store.rightPanel.canMaximize)
            Button("Show Changes") { store.rightPanel.showDiff() }
                .shortcut("rightPanel.diff", in: keys)
                .disabled(store.folderUnavailable != nil || store.panelTarget?.repository != true)
            Button("Show Files") { store.rightPanel.open(.files) }
                .shortcut("rightPanel.files", in: keys)
                .disabled(store.folderUnavailable != nil)
            Button("Show Agents") { store.rightPanel.open(.agents) }
                .shortcut("rightPanel.agents", in: keys)
                .disabled(store.panelUnavailable != nil)
            Button("Show Highlights") { store.rightPanel.open(.highlights) }
                .shortcut("rightPanel.highlights", in: keys)
                .disabled(store.panelUnavailable != nil)
            Button("Show Pull Request") { store.rightPanel.open(.pullRequest) }
                .shortcut("rightPanel.pullRequest", in: keys)
                .disabled(store.panelUnavailable != nil || store.pullRequestsUnavailable != nil)
            Button("Show All Pull Requests") { store.rightPanel.open(.pullRequests) }
                .shortcut("rightPanel.pullRequests", in: keys)
                .disabled(store.panelUnavailable != nil || store.pullRequestsUnavailable != nil || !store.pullRequestsExtended)
            Button("Show GitHub Actions") { store.rightPanel.open(.actions) }
                .shortcut("rightPanel.actions", in: keys)
                .disabled(store.panelUnavailable != nil || store.actionsUnavailable != nil)
            if store.isOn(.linear) {
                Button("Show Linear") { store.rightPanel.open(.linear) }
                    .shortcut("rightPanel.linear", in: keys)
                    .disabled(store.panelUnavailable != nil || store.linearUnavailable != nil)
            }
            if store.isOn(.ricrac) {
                Button("Show Ricrac") { store.rightPanel.open(.ricrac) }
                    .shortcut("rightPanel.ricrac", in: keys)
                    .disabled(store.panelUnavailable != nil || store.ricracUnavailable != nil)
            }
            Button("Show Media") { store.rightPanel.open(.media) }
                .shortcut("rightPanel.media", in: keys)
                .disabled(store.panelUnavailable != nil)
            Button("Show Screen") { store.rightPanel.open(.screen) }
                .shortcut("rightPanel.screen", in: keys)
                .disabled(!store.showsScreen)
            Button("New Side Chat") { store.startSideChat() }
                .shortcut("rightPanel.sideChat", in: keys)
                .disabled(!store.startsSideChats)
            PanelTabCommands(store: store)
        }
        CommandMenu("Thread") {
            Button(store.selectedThread?.isArchived == true ? "Unarchive" : "Archive") { store.toggleArchived() }
                .shortcut("thread.done", in: keys)
                .disabled(store.selectedThread == nil || store.openThreadRemovedServer != nil || store.selectedThread?.deleting == true)
            Button("Stop") { store.stop() }
                .shortcut("thread.stop", in: keys)
                .disabled(!store.activity.busy || store.openThreadRemovedServer != nil)
            Button(store.dictation.busy ? "Stop Dictating" : "Dictate") {
                guard store.perform("dictation.toggle") else { return }
                DictationKeyRelease.watch(store, command: "dictation.toggle")
            }
            .shortcut("dictation.toggle", in: keys)
            .disabled(!store.dictation.available)
            Button(store.dictation.busy ? "Stop and Send" : "Dictate and Send") {
                guard store.perform("dictation.send") else { return }
                DictationKeyRelease.watch(store, command: "dictation.send")
            }
            .shortcut("dictation.send", in: keys)
            .disabled(!store.dictation.available)
            Button("Previous Thread") { _ = store.perform("thread.previous") }
                .shortcut("thread.previous", in: keys)
                .disabled(!store.hasSteps)
            Button("Next Thread") { _ = store.perform("thread.next") }
                .shortcut("thread.next", in: keys)
                .disabled(!store.hasSteps)
            Button("Go Back") { _ = store.go(back: true) }
                .shortcut("navigation.back", in: keys)
                .disabled(!store.canGo(back: true))
            Button("Go Forward") { _ = store.go(back: false) }
                .shortcut("navigation.forward", in: keys)
                .disabled(!store.canGo(back: false))
            Button("Close Tab") {
                guard store.shownPage == nil else { return store.closePage() }
                _ = store.rightPanel.closeActive()
            }
                .shortcut("rightPanel.close", in: keys)
                .disabled(store.shownPage == nil && !store.rightPanel.isOpen)
            Divider()
            Button("New Bot") { store.openNewBot() }
                .disabled(store.botServers.isEmpty)
            Button("New Group Chat") { store.openNewGroup() }
                .disabled(store.botServers.isEmpty)
            Button("Add Project") { store.addProject() }
                .disabled(store.servers.isEmpty)
            Button("Add Server") { store.showsAddServer = true }
                .disabled(!store.account.signedIn)
            Button("Settings") { _ = store.perform("settings.open") }
                .shortcut("settings.open", in: keys)
            Button("Usage") { store.openUsage() }
                .shortcut("usage.open", in: keys)
                .disabled(!store.account.signedIn)
        }
        CommandMenu("Model") {
            Button("Choose the Model") { _ = store.perform("modelPicker.toggle") }
                .shortcut("modelPicker.toggle", in: keys)
            let context = store.shortcutContext(composerFocus: false, editableFocus: false)
            ForEach(keys.commands.filter { $0.id.hasPrefix("modelPicker.") && $0.id != "modelPicker.toggle" }, id: \.id) { command in
                ForEach(Array(keys.effective(command.id, in: context).enumerated()), id: \.offset) { _, rule in
                    if let shortcut = rule.keys.keyboardShortcut {
                        Button(command.label) { _ = store.perform(command.id) }
                            .keyboardShortcut(shortcut)
                    }
                }
            }
        }
    }
}

extension AppStore {
    /// The keys that send what is written some other way than Return.
    var sendKeys: [ShortcutRule] {
        let context = shortcutContext(composerFocus: true, editableFocus: true)
        let commands = Set(shortcuts.rules.map(\.command).filter { $0.hasPrefix("composer.send") })
        return commands.flatMap { shortcuts.effective($0, in: context) }
    }

    /// Runs a command that sends, or sends as Return does where it has nothing to do.
    func send(with command: String, in scope: ComposerScope) {
        typingIn = scope
        if !perform(command) { send(in: scope) }
    }

    /// An iPad's menus run the commands of its keys themselves.
    func performOnThisSystem(_ command: String) -> Bool {
        switch command {
        case "modelPicker.toggle": guard !composerModels.isEmpty else { return false }
        case "composer.server": guard !draftProjectCopies.isEmpty else { return false }
        default: return false
        }
        showsThreadSettings.toggle()
        return true
    }
}

/// What is shown over the client, one at a time. What is asked for last comes over what was there.
private enum RootSheet: Identifiable {
    case commit(Project)
    case addServer
    case panel(PanelPage)
    case settings
    case usage
    case threadSettings
    case signIn(ThreadSignIn)
    case updateByHand(UpdateByHand)
    case serverStats(Server)
    case serverGroup(ServerLinks.Group)
    case model(MentionedModel)
    case moveThread(MoveThreadChoice)
    case newBot
    case botSettings(BotInfo)
    case routine(BotInfo, RoutineInfo?)
    case newGroup
    case groupSettings(GroupInfo)
    case botCard(BotInfo)
    case threadDetails(ThreadInfo)
    case groupDetails(GroupInfo)

    var id: String {
        switch self {
        case .commit(let project): "commit-\(project.id)"
        case .addServer: "add-server"
        case .panel: "panel"
        case .settings: "settings"
        case .usage: "usage"
        case .threadSettings: "thread-settings"
        case .signIn(let request): "sign-in-\(request.id)"
        case .updateByHand(let request): "update-by-hand-\(request.id)"
        case .serverStats(let server): "server-stats-\(server.id)"
        case .serverGroup(let group): "server-group-\(group.id)"
        case .model(let mentioned): "model-\(mentioned.id)"
        case .moveThread(let choice): "move-\(choice.id)"
        case .newBot: "new-bot"
        case .botSettings(let bot): "bot-settings-\(bot.id)"
        case .routine(let bot, let routine): "routine-\(bot.id)-\(routine?.id ?? "new")"
        case .newGroup: "new-group"
        case .groupSettings(let group): "group-settings-\(group.id)"
        case .botCard(let bot): "bot-card-\(bot.id)"
        case .threadDetails(let thread): "thread-details-\(thread.id)"
        case .groupDetails(let group): "group-details-\(group.id)"
        }
    }
}

struct RootView: View {
    @Environment(AppStore.self) private var store

    var body: some View {
        Group {
            if !store.ready {
                Color.clear
            } else if !store.account.signedIn {
                SignInView()
            } else if store.servers.isEmpty && store.removedServers.isEmpty {
                ConnectServerView(isFirst: true)
            } else {
                MainScreen()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.themeBackground.ignoresSafeArea())
        .background(SheetKeyboardTap())
        .overlay { EscapeKey() }
        .dropdowns()
        .sheet(item: sheet) { sheet in
            Group {
                switch sheet {
                case .commit(let project):
                    CommitSheet(project: project)
                case .addServer:
                    NavigationStack {
                        ConnectServerView(isFirst: false)
                            .navigationTitle("Add Server")
                            .navigationBarTitleDisplayMode(.inline)
                            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
                    }
                    .presentationDragIndicator(.visible)
                case .panel(let page):
                    CommandPanel(start: page)
                        .id(store.panelOpenings)
                case .settings:
                    SettingsSheet()
                case .usage:
                    UsageSheet()
                case .threadSettings:
                    ThreadSettingsSheet()
                        .environment(\.composerScope, store.threadSettingsScope)
                case .signIn(let request):
                    SignInAgainSheet(request: request)
                case .updateByHand(let request):
                    UpdateByHandSheet(request: request)
                case .serverStats(let server):
                    ServerStatsSheet(server: server)
                case .serverGroup(let group):
                    ServerGroupSheet(group: group)
                case .model(let mentioned):
                    ModelSheet(mentioned: mentioned)
                case .moveThread(let choice):
                    MoveThreadSheet(choice: choice)
                case .newBot:
                    NewBotSheet()
                case .botSettings(let bot):
                    BotSettingsView(bot: bot)
                case .routine(let bot, let routine):
                    RoutineForm(bot: bot, routine: routine)
                case .newGroup:
                    NewGroupView()
                case .groupSettings(let group):
                    GroupSettingsView(group: group)
                case .botCard(let bot):
                    BotChipSheet(bot: bot)
                case .threadDetails(let thread):
                    ThreadDetailsSheet(thread: thread)
                case .groupDetails(let group):
                    GroupDetailsSheet(group: group)
                }
            }
            .sheetSurface()
        }
        .background(MediaViewerPresenter(store: store, open: store.viewing != nil))
        .expandedPageCover(over: store.shownPage == nil)
        .fullScreenCover(isPresented: Binding(get: { store.shownPage != nil }, set: { if !$0 { store.closePage() } })) {
            if let page = store.shownPage {
                BotPageScreen(page: page)
                    .environment(store)
            }
        }
        .fullScreenCover(isPresented: Binding(get: { store.screen.fullScreen != nil }, set: { if !$0 { store.screen.fullScreen = nil } })) {
            if let screenID = store.screen.fullScreen {
                ScreenFullScreenCover(screenID: screenID)
                    .environment(store)
                    .ignoresSafeArea(.keyboard)
            }
        }
        .alert(
            store.errorAlert.title,
            isPresented: Binding(get: { store.errorMessage != nil }, set: { if !$0 { store.errorMessage = nil } })
        ) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(store.errorAlert.detail)
        }
        .asking(Binding { store.programConfirm } set: { if $0 == nil { store.closeProgramConfirm() } }) { $0.confirmation(store) }
        .asking(Binding { store.stopping } set: { store.stopping = $0 }) { $0.confirmation(store) }
        .asking(Binding { store.clearingGoal } set: { store.clearingGoal = $0 }) { $0.confirmation(store) }
        .asking(Binding { store.deletingBot } set: { store.deletingBot = $0 }) { $0.deletion(store) }
        .asking(Binding { store.deletingGroup } set: { store.deletingGroup = $0 }) { $0.deletion(store) }
    }

    private var sheet: Binding<RootSheet?> {
        Binding {
            if let project = store.committingProject { return .commit(project) }
            if let choice = store.movingThread { return .moveThread(choice) }
            if store.newBot != nil { return .newBot }
            if let bot = store.bot(store.editingBotID) { return .botSettings(bot) }
            if let bot = store.bot(store.routineBotID) { return .routine(bot, bot.routines.first { $0.id == store.editingRoutineID }) }
            if store.newGroup != nil { return .newGroup }
            if let group = store.group(store.editingGroupID) { return .groupSettings(group) }
            if store.showsAddServer { return .addServer }
            if let page = store.panel { return .panel(page) }
            if store.settings != nil { return .settings }
            if store.showsUsage { return .usage }
            if store.showsThreadSettings { return .threadSettings }
            if let request = store.signingInThread { return .signIn(request) }
            if let request = store.updatingByHand { return .updateByHand(request) }
            if let server = store.server(store.statsServerID) { return .serverStats(server) }
            if let group = store.serverGroups.first(where: { $0.id == store.chipServerGroupID }) { return .serverGroup(group) }
            if let bot = store.bot(store.chipBotID) { return .botCard(bot) }
            if let thread = store.detailsThreadID.flatMap(store.anyThread) { return .threadDetails(thread) }
            if let group = store.group(store.detailsGroupID) { return .groupDetails(group) }
            if let mentioned = store.mentionedModel { return .model(mentioned) }
            return nil
        } set: { new in
            guard new == nil else { return }
            if store.committingProject != nil { return store.committingProject = nil }
            if store.movingThread != nil { return store.movingThread = nil }
            if store.newBot != nil { return store.newBot = nil }
            if store.editingBotID != nil { return store.editingBotID = nil }
            if store.routineBotID != nil { return store.closeRoutineForm() }
            if store.newGroup != nil { return store.newGroup = nil }
            if store.editingGroupID != nil { return store.editingGroupID = nil }
            if store.showsAddServer { return store.showsAddServer = false }
            if store.panel != nil { return store.closePanel() }
            if store.settings != nil { return store.closeSettings() }
            if store.showsUsage { return store.showsUsage = false }
            if store.signingInThread != nil { return store.signingInThread = nil }
            if store.updatingByHand != nil { return store.updatingByHand = nil }
            if store.statsServerID != nil { return store.statsServerID = nil }
            if store.chipServerGroupID != nil { return store.chipServerGroupID = nil }
            if store.chipBotID != nil { return store.chipBotID = nil }
            if store.detailsThreadID != nil { return store.detailsThreadID = nil }
            if store.detailsGroupID != nil { return store.detailsGroupID = nil }
            if store.mentionedModel != nil { return store.mentionedModel = nil }
            store.showsThreadSettings = false
            store.showsBranches = false
        }
    }
}

/// The sidebar, the thread and its panel. A narrow window has the sidebar and the panel under
/// the thread; a wide one has all three side by side.
struct MainScreen: View {
    static let sidebarWidth: CGFloat = 320
    private static let panelWidth: CGFloat = 420
    /// A window at least this wide has the sidebar beside the thread.
    private static let wide: CGFloat = 1000
    /// What the panel leaves to the thread. Without that much room, it covers the thread.
    private static let threadBesidePanel: CGFloat = 400

    @Environment(AppStore.self) private var store
    @Environment(Drawer.self) private var drawer

    var body: some View {
        GeometryReader { window in
            if window.size.width >= Self.wide {
                wide(window.size.width)
            } else {
                narrow
            }
        }
    }

    private var narrow: some View {
        let (store, drawer) = (store, drawer)
        return DrawerView(drawer: drawer, rightPanel: store.rightPanel) {
            SidebarScreen()
                .environment(store)
                .environment(drawer)
                .foregroundStyle(Color.themeForeground)
        } content: {
            NavigationStack {
                ThreadScreen()
            }
            .environment(store)
            .environment(drawer)
            .foregroundStyle(Color.themeForeground)
        } panel: {
            NavigationStack {
                PanelScreen()
            }
            .environment(store)
            .foregroundStyle(Color.themeForeground)
        }
        .ignoresSafeArea()
        .onAppear { store.rightPanel.coversThread = true }
    }

    private func wide(_ width: CGFloat) -> some View {
        let open = store.rightPanel.isOpen
        let rest = width - Self.sidebarWidth - 1
        let crowded = rest - 1 - Self.panelWidth < Self.threadBesidePanel
        let covers = open && (store.rightPanel.isMaximized || crowded)
        return HStack(spacing: 0) {
            SidebarScreen(underThread: false)
                .frame(width: Self.sidebarWidth)
                .background(Color.themeBackground.ignoresSafeArea())
            Self.line
            // The panel stays built while it is closed, as the sidebar does, so that it keeps its place.
            ZStack(alignment: .trailing) {
                if !covers {
                    HStack(spacing: 0) {
                        NavigationStack {
                            ThreadScreen(overSidebar: false)
                        }
                        if open {
                            Self.line
                            Spacer().frame(width: Self.panelWidth)
                        }
                    }
                }
                PanelScreen(beside: true)
                    .frame(width: covers ? rest : Self.panelWidth)
                    .environment(\.panelInView, open)
                    .putAway(!open)
            }
        }
        .onAppear { drawer.isOpen = false }
        .onChange(of: crowded, initial: true) { store.rightPanel.coversThread = crowded }
    }

    static var line: some View {
        Rectangle()
            .fill(Color.themeBorder)
            .frame(width: 1)
            .ignoresSafeArea()
    }
}
#endif
