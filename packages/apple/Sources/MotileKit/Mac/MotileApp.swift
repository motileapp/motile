#if os(macOS)
import MotileShared
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// What the Mac app's executable runs.
public func runMotile() {
    #if DEBUG
    // `Motile --ui-frames tree.json 720` prints the frames of a program's nodes and quits.
    let arguments = CommandLine.arguments
    if let flag = arguments.firstIndex(of: "--ui-frames"), arguments.count > flag + 2,
        let data = FileManager.default.contents(atPath: arguments[flag + 1]),
        let tree = (try? JSONSerialization.jsonObject(with: data)) as? JSON, let width = Double(arguments[flag + 2])
    {
        print(ProgramFrames.json(tree: tree, width: CGFloat(width)))
        return
    }
    #endif
    adoptFormerSettings()
    // AppKit guesses that a field taking the keys may want a password or a one-time code, and
    // flashes Safari's empty suggestions window under it, as over a dropdown's search.
    UserDefaults.standard.register(defaults: ["NSAutoFillHeuristicsEnabled": false])
    _ = MotileApplication.shared
    PointerCursor.install()
    MotileApp.main()
}

/// Brings over the settings the Mac app kept before its identifier became app.motile.motile.
private func adoptFormerSettings() {
    let defaults = UserDefaults.standard
    let adopted = "adoptedFormerSettings"
    guard !defaults.bool(forKey: adopted), let identifier = Bundle.main.bundleIdentifier else { return }
    let former = identifier.replacingOccurrences(of: "app.motile.motile", with: "app.motile.mac")
    if former != identifier, let settings = defaults.persistentDomain(forName: former) {
        let own = defaults.persistentDomain(forName: identifier) ?? [:]
        for (key, value) in settings where own[key] == nil {
            defaults.set(value, forKey: key)
        }
    }
    defaults.set(true, forKey: adopted)
}

struct MotileApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var primary = AppStore(reopening: MacWindows.shared.reopeningSelections)
    @State private var menuModel = MenuModel()
    @AppStorage("appearance") private var appearance = Appearance.system
    @AppStorage(MainView.sidebarHiddenKey) private var sidebarHidden = false
    @Environment(\.openWindow) private var openWindow

    /// The store of the window in front, which the menus act on.
    private var store: AppStore { MacWindows.shared.front ?? primary }

    var body: some Scene {
        Window("Motile", id: MainWindow.id) {
            MainWindow(store: primary)
                .onAppear {
                    guard !delegate.started else { return }
                    delegate.started = true
                    appearance.apply()
                    primary.start()
                    MacWindows.shared.start(primary, openWindow: openWindow)
                    MacAlerts.shared.start(primary)
                    menuModel.follow(primary)
                    ShortcutMonitor.shared.start(primary)
                    DemoDriver.startIfRequested(store: primary)
                }
                .onChange(of: appearance) { appearance.apply() }
                .onOpenURL { url in
                    if let quote = QuoteLink(url: url) { return store.openQuote(quote) }
                    guard let link = ThreadLink(url: url) else { return }
                    store.openFromOutside(link)
                }
        }
        .defaultSize(width: 1180, height: 780)
        .windowToolbarStyle(.unified)
        .commands {
            let keys = store.shortcuts
            let menu = menuModel.state
            CommandGroup(replacing: .sidebar) {
                Button(sidebarHidden ? "Show Sidebar" : "Hide Sidebar") { sidebarHidden.toggle() }
                    .shortcut("sidebar.toggle", in: keys)
                Button(menu.panelOpen ? "Hide Right Panel" : "Show Right Panel") { store.rightPanel.isOpen.toggle() }
                    .shortcut("rightPanel.toggle", in: keys)
                Button(menu.panelMaximized ? "Restore Right Panel" : "Maximize Right Panel") { store.rightPanel.toggleMaximized() }
                    .shortcut("rightPanel.toggleMaximized", in: keys)
                    .disabled(!menu.panelCanMaximize)
                Button("Show Changes") { store.rightPanel.showDiff() }
                    .shortcut("rightPanel.diff", in: keys)
                    .disabled(menu.folderUnavailable || !menu.panelRepository)
                Button("Show Files") { store.rightPanel.open(.files) }
                    .shortcut("rightPanel.files", in: keys)
                    .disabled(menu.folderUnavailable)
                Button("Show Agents") { store.rightPanel.open(.agents) }
                    .shortcut("rightPanel.agents", in: keys)
                    .disabled(menu.panelUnavailable)
                Button("Show Highlights") { store.rightPanel.open(.highlights) }
                    .shortcut("rightPanel.highlights", in: keys)
                    .disabled(menu.panelUnavailable)
                Button("Show Pull Request") { store.rightPanel.open(.pullRequest) }
                    .shortcut("rightPanel.pullRequest", in: keys)
                    .disabled(menu.panelUnavailable || menu.pullRequestsUnavailable)
                Button("Show All Pull Requests") { store.rightPanel.open(.pullRequests) }
                    .shortcut("rightPanel.pullRequests", in: keys)
                    .disabled(menu.panelUnavailable || menu.pullRequestsUnavailable || !menu.pullRequestsExtended)
                Button("Show GitHub Actions") { store.rightPanel.open(.actions) }
                    .shortcut("rightPanel.actions", in: keys)
                    .disabled(menu.panelUnavailable || menu.actionsUnavailable)
                if menu.linear {
                    Button("Show Linear") { store.rightPanel.open(.linear) }
                        .shortcut("rightPanel.linear", in: keys)
                        .disabled(menu.panelUnavailable || menu.linearUnavailable)
                }
                if menu.ricrac {
                    Button("Show Ricrac") { store.rightPanel.open(.ricrac) }
                        .shortcut("rightPanel.ricrac", in: keys)
                        .disabled(menu.panelUnavailable || menu.ricracUnavailable)
                }
                Button("Show Media") { store.rightPanel.open(.media) }
                    .shortcut("rightPanel.media", in: keys)
                    .disabled(menu.panelUnavailable)
                Button("Show Screen") { store.rightPanel.open(.screen) }
                    .shortcut("rightPanel.screen", in: keys)
                    .disabled(!menu.showsScreen)
                Button("New Side Chat") { store.startSideChat() }
                    .shortcut("rightPanel.sideChat", in: keys)
                    .disabled(!menu.startsSideChats)
                Button("New Tab") { store.rightPanel.openBlank() }
                    .shortcut("rightPanel.new", in: keys)
                    .disabled(menu.panelUnavailable)
                Button("Show Next Tab") { store.rightPanel.activate(offset: 1) }
                    .shortcut("rightPanel.nextTab", in: keys)
                    .disabled(!menu.panelSwitchable)
                Button("Show Previous Tab") { store.rightPanel.activate(offset: -1) }
                    .shortcut("rightPanel.previousTab", in: keys)
                    .disabled(!menu.panelSwitchable)
                Divider()
            }
            CommandGroup(replacing: .saveItem) {
                Button("Close") { _ = store.perform("rightPanel.close") }
                    .shortcut("rightPanel.close", in: keys)
            }
            CommandGroup(after: .appInfo) {
                Button("Check for Updates") { store.updater.check(asked: true) }
            }
            CommandGroup(replacing: .appSettings) {
                Button("Settings") { _ = store.perform("settings.open") }
                    .shortcut("settings.open", in: keys)
                Button("Usage") { store.openUsage() }
                    .shortcut("usage.open", in: keys)
                    .disabled(!menu.signedIn)
            }
            CommandGroup(replacing: .newItem) {
                Button("New Window") { MacWindows.shared.openNew() }
                    .shortcut("window.new", in: keys)
                Divider()
                Button("New Thread") { store.newThread() }
                    .shortcut("chat.new", in: keys)
                Button(menu.newThreadHere ?? "New Thread in This Project") { _ = store.perform("chat.newLocal") }
                .shortcut("chat.newLocal", in: keys)
                .disabled(menu.newThreadHere == nil)
                Button("New Thread Without a Project") { _ = store.perform("chat.newWithoutProject") }
                    .shortcut("chat.newWithoutProject", in: keys)
                    .disabled(menu.noProjects)
                Button("Go to Thread") { store.openPanel(.threads) }
                    .shortcut("threadPicker.toggle", in: keys)
                Button("Go to File") { store.openPanel(.files) }
                    .shortcut("filePicker.toggle", in: keys)
                Button("Search Project Contents") { store.openPanel(.contents) }
                    .shortcut("projectSearch.toggle", in: keys)
                Button("Commands") { store.openPanel(.commands) }
                    .shortcut("commandPalette.toggle", in: keys)
            }
            CommandMenu("Thread") {
                Button(menu.botOpen ? (menu.botAsleep ? "Wake" : "Rest") : menu.threadArchived ? "Unarchive" : "Archive") { store.toggleArchived() }
                    .shortcut("thread.done", in: keys)
                    .disabled(!menu.threadOpen || menu.removedServer || menu.threadDeleting)
                if menu.threadSnoozed {
                    Button("Wake") { store.wake(menu.openThreadIDs) }
                        .disabled(menu.threadDeleting)
                } else {
                    Menu("Snooze") { SnoozeItems(store: store, threadIDs: menu.openThreadIDs) }
                        .disabled(!menu.snoozes)
                }
                Button("Stop") { store.stop() }
                    .shortcut("thread.stop", in: keys)
                    .disabled(!menu.busy || menu.removedServer)
                Button("Previous Thread") { _ = store.perform("thread.previous") }
                    .shortcut("thread.previous", in: keys)
                    .disabled(!menu.hasSteps)
                Button("Next Thread") { _ = store.perform("thread.next") }
                    .shortcut("thread.next", in: keys)
                    .disabled(!menu.hasSteps)
                Button("Go Back") { _ = store.go(back: true) }
                    .shortcut("navigation.back", in: keys)
                    .disabled(!menu.canGoBack)
                Button("Go Forward") { _ = store.go(back: false) }
                    .shortcut("navigation.forward", in: keys)
                    .disabled(!menu.canGoForward)
                Divider()
                Button("New Bot") { store.openNewBot() }
                    .disabled(!menu.hasServers)
                Button("New Group Chat") { store.openNewGroup() }
                    .disabled(!menu.canStartGroup)
                Divider()
                Button("Add Project") { store.addProject() }
                    .disabled(!menu.hasServers)
                Button("Add Server") { store.showsAddServer = true }
                    .disabled(!menu.signedIn)
            }
        }

        WindowGroup("Motile", id: ExtraWindow.id, for: UUID.self) { $id in
            ExtraWindow(primary: primary, id: id)
        }
        .defaultSize(width: 1180, height: 780)
        .windowToolbarStyle(.unified)
        .handlesExternalEvents(matching: [])
        .commandsRemoved()
    }
}

/// The first window, on the store that started the core.
struct MainWindow: View {
    static let id = "main"
    let store: AppStore

    var body: some View {
        WindowContent(store: store, modals: .shared)
    }
}

/// Another window, with a store of its own on the first one's core.
struct ExtraWindow: View {
    static let id = "window"
    let primary: AppStore
    let id: UUID?
    @State private var store: AppStore?
    @State private var modals = Modals()

    var body: some View {
        if let store {
            WindowContent(store: store, modals: modals)
        } else {
            Color.themeBackground
                .frame(minWidth: 780, minHeight: 500)
                .onAppear {
                    let store = AppStore(beside: primary, restoring: MacWindows.shared.restoring(id))
                    MacWindows.shared.opened(store, as: id)
                    self.store = store
                }
        }
    }
}

/// What every window shows, on its store.
private struct WindowContent: View {
    let store: AppStore
    let modals: Modals

    var body: some View {
        RootView()
            .environment(store)
            .environment(\.modals, modals)
            .foregroundStyle(Color.themeForeground)
            .frame(minWidth: 780, minHeight: 500)
            .background(WindowTracker(store: store))
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var started = false

    func applicationWillFinishLaunching(_ notification: Notification) {
        MacAlerts.shared.install()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Needed when launched as a bare executable, without an app bundle.
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
        RowTextView.warmUp()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MacWindows.shared.quit()
        return .terminateNow
    }
}

struct RootView: View {
    @Environment(AppStore.self) private var store
    @Environment(\.modals) private var modals

    var body: some View {
        Group {
            if !store.ready {
                Color.clear
            } else if !store.account.signedIn {
                SignInView()
            } else if store.servers.isEmpty && store.removedServers.isEmpty {
                ConnectServerView(isFirst: true)
            } else {
                MainView()
                    .putAway(store.settings != nil)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Over a background that takes clicks across the whole window, SwiftUI lets the top bar's
        // buttons drag the window too.
        .background(Color.themeBackground.ignoresSafeArea().allowsHitTesting(false))
        .background(WindowReveal(shown: store.ready || store.errorMessage != nil))
        .toolbarBackground(.hidden, for: .windowToolbar)
        .modifier(HiddenWindowTitle())
        .overlay {
            if let section = store.settings {
                SettingsRoute(section: section)
            }
        }
        // The viewer's top bar lets clicks through, to move the window.
        .allowsHitTesting(store.viewing == nil && store.expandedPage == nil && store.screen.fullScreen == nil)
        .overlay { EscapeKey() }
        .dropdowns(hung: modals.stack.isEmpty)
        .toolbar {
            if store.settings != nil {
                ToolbarItem(placement: .navigation) {
                    ActionButton("Back", icon: .arrowLeft, help: "Back to the threads (Esc)", variant: .ghost) { store.closeRoute() }
                        .opacity(store.linksFullScreen ? 0 : 1)
                        .allowsHitTesting(!store.linksFullScreen)
                }
                .withoutSystemGlass()
            }
        }
        .modifier(WindowOverlays())
        .modifier(WindowSheets())
        .overlay { ModalLayer() }
    }
}

/// What lies over the window: the command panel, the media viewer, an expanded page and the full
/// screens.
private struct WindowOverlays: ViewModifier {
    @Environment(AppStore.self) private var store

    func body(content: Content) -> some View {
        content
            .overlay {
                ZStack {
                    if store.panel != nil {
                        Color.themeScrim
                            .ignoresSafeArea()
                            .onTapGesture { store.closePanel() }
                            .appearing()
                    }
                }
                .animation(.easeInOut(duration: 0.2), value: store.panel != nil)
            }
            .overlay {
                if let page = store.panel {
                    CommandPanel(start: page)
                        .id(store.panelOpenings)
                }
            }
            .overlay {
                if let viewing = store.viewing {
                    MediaViewer(viewing: viewing)
                }
            }
            .overlay {
                if let page = store.expandedPage {
                    ExpandedPageOverlay(page: page)
                }
            }
            .overlay {
                if let screenID = store.screen.fullScreen {
                    ScreenFullScreenOverlay(screenID: screenID)
                }
            }
            .overlay {
                if store.linksFullScreen {
                    LinksFullScreenOverlay()
                }
            }
    }
}

/// The window's sheets and the questions it asks.
private struct WindowSheets: ViewModifier {
    @Environment(AppStore.self) private var store

    func body(content: Content) -> some View {
        @Bindable var store = store
        content
            .modal(isPresented: $store.showsAddServer) {
                ConnectServerView(isFirst: false)
                    .frame(width: 620)
            }
            .modal(item: $store.snoozeDate) { SnoozeDateView(snooze: $0) }
            .modal(item: $store.movingThread) { MoveThreadSheet(choice: $0) }
            .modal(item: $store.signingInThread) { SignInAgainSheet(request: $0) }
            .modal(item: $store.updatingByHand) { UpdateByHandSheet(request: $0) }
            .modal(item: routineBot) { RoutineForm(bot: $0, routine: $0.routines.first { $0.id == store.editingRoutineID }) }
            .modal(isPresented: Binding { store.newGroup != nil } set: { if !$0 { store.newGroup = nil } }) { NewGroupView() }
            .asking($store.deletingBot) { $0.deletion(store) }
            .asking($store.deletingGroup) { $0.deletion(store) }
            .asking(shownError) { _ in
                Confirmation(title: store.errorAlert.title, message: store.errorAlert.detail, dismissal: "OK")
            }
            .asking(programConfirm) { $0.confirmation(store) }
            .asking($store.stopping) { $0.confirmation(store) }
            .asking($store.clearingGoal) { $0.confirmation(store) }
    }

    private var shownError: Binding<ShownError?> {
        Binding { store.errorMessage.map(ShownError.init) } set: { store.errorMessage = $0?.id }
    }

    private var routineBot: Binding<BotInfo?> {
        Binding { store.bot(store.routineBotID) } set: { if $0 == nil { store.closeRoutineForm() } }
    }

    private var programConfirm: Binding<ProgramConfirm?> {
        Binding { store.programConfirm } set: { if $0 == nil { store.closeProgramConfirm() } }
    }
}

private struct ShownError: Identifiable {
    let id: String
}

/// The sidebar and the open thread, side by side on the window's one surface.
struct MainView: View {
    static let sidebarHiddenKey = "sidebar.hidden"
    static let sidebarWidthKey = "sidebar.width"
    private static let sidebarWidths: ClosedRange<Double> = 240...420
    /// What the sidebar always leaves to the thread, however wide it was dragged.
    private static let threadMinWidth = 500.0

    /// How wide the sidebar may be dragged in a window of the width. The settings' sidebar is
    /// the same width, so the window doesn't shift between the two.
    static func sidebarWidths(in windowWidth: Double) -> ClosedRange<Double> {
        let widest = min(sidebarWidths.upperBound, windowWidth - 1 - threadMinWidth)
        return sidebarWidths.lowerBound...max(sidebarWidths.lowerBound, widest)
    }
    /// What the right panel leaves to the thread. Without that much room, it lies over the thread.
    private static let threadBesidePanel = 400.0
    /// How far the top bar's content starts from the window's left edge while the sidebar is
    /// hidden: past the window's buttons and the sidebar's.
    private static let pastWindowButtons = 136.0

    @Environment(AppStore.self) private var store
    @AppStorage(MainView.sidebarHiddenKey) private var sidebarHidden = false
    @AppStorage(MainView.sidebarWidthKey) private var sidebarWidth = 280.0
    @AppStorage("panel.width") private var panelWidth = 460.0
    @State private var sidebarDrag: Double?
    @State private var panelDrag: Double?

    /// A bot's or a group chat's settings are open, as a page in place of the chat.
    private var chatSettingsOpen: Bool { store.bot(store.editingBotID) != nil || store.group(store.editingGroupID) != nil }

    var body: some View {
        GeometryReader { window in
            let widths = Self.sidebarWidths(in: Double(window.size.width))
            let shownWidth = min(widths.upperBound, max(widths.lowerBound, sidebarDrag ?? sidebarWidth))
            let panelOpen = store.rightPanel.isOpen
            let rest = Double(window.size.width) - (sidebarHidden ? 0 : shownWidth + 1)
            let maximized = store.rightPanel.isMaximized
            let fits = panelOpen && rest - 1 - Self.threadBesidePanel >= RightPanel.widths.lowerBound
            let beside = fits && !maximized
            // A bot's open page takes the main area, with the bot's chat in the panel beside it,
            // which never lies over the page unless it is maximized.
            let page = store.shownPage
            let panelWidths = RightPanel.widths.lowerBound...max(RightPanel.widths.lowerBound, fits || page != nil ? rest - 1 - Self.threadBesidePanel : rest - 1)
            let shownPanel = min(panelWidths.upperBound, max(panelWidths.lowerBound, panelDrag ?? panelWidth))
            let chatInPanel = page != nil && panelOpen && store.rightPanel.tabs.active == .chat
            HStack(spacing: 0) {
                SidebarView()
                    .frame(width: shownWidth)
                    .frame(width: sidebarHidden ? 0 : shownWidth, alignment: .leading)
                    .putAway(sidebarHidden)
                if !sidebarHidden {
                    PaneDivider(width: $sidebarWidth, dragging: $sidebarDrag, widths: widths)
                        .zIndex(1)
                }
                HStack(spacing: 0) {
                    if let page {
                        BotPageRoute(page: page, titleInset: sidebarHidden ? Self.pastWindowButtons : ThreadPane.besideSidebarInset)
                            .frame(maxWidth: .infinity)
                            .putAway(maximized)
                        if panelOpen && !maximized {
                            PaneDivider(width: $panelWidth, dragging: $panelDrag, widths: panelWidths, growsLeft: true)
                                .zIndex(1)
                        }
                    }
                    ThreadPane(
                        titleInset: sidebarHidden && page == nil ? Self.pastWindowButtons : ThreadPane.besideSidebarInset,
                        besidePanel: beside || page != nil,
                        inPanel: page != nil
                    )
                        // Behind the maximized panel the thread keeps the width it has beside it,
                        // so the transcript isn't laid out again for a width nobody sees. Beside a
                        // page it is the panel's Chat tab, as wide as the panel.
                        .frame(width: page != nil ? (panelOpen ? (maximized ? rest : shownPanel) : 0) : fits ? rest - 1 - shownPanel : nil)
                        .frame(maxWidth: page != nil ? nil : .infinity, alignment: .leading)
                        .putAway(page != nil ? !chatInPanel : maximized)
                        .overlay(alignment: .trailing) {
                            // One panel for all the places it has, so that it is the same one in each.
                            HStack(spacing: 0) {
                                if !maximized && page == nil {
                                    PaneDivider(width: $panelWidth, dragging: $panelDrag, widths: panelWidths, growsLeft: true)
                                        .zIndex(1)
                                }
                                RightPanelView(topInset: window.safeAreaInsets.top, tabInset: maximized && sidebarHidden ? Self.pastWindowButtons : nil)
                                    .frame(width: maximized ? rest : shownPanel)
                            }
                            .background {
                                if panelOpen && !fits && !maximized && page == nil {
                                    ZStack {
                                        Color.themeBackground
                                            .ignoresSafeArea()
                                            .shadow(.lg, .shadowStronger)
                                            .allowsHitTesting(false)
                                        // Takes the thread's clicks under the panel, but not the top bar's, which moves the window.
                                        Color.clear.contentShape(Rectangle())
                                    }
                                }
                            }
                            .environment(\.panelInView, panelOpen)
                            .putAway(!panelOpen)
                        }
                }
                // A route takes all of the window beside the sidebar, a bot's page as well.
                .putAway(store.showsUsage || store.newBot != nil || chatSettingsOpen)
                .overlay {
                    let titleInset = sidebarHidden ? Self.pastWindowButtons : ThreadPane.besideSidebarInset
                    if store.showsUsage {
                        UsageRoute(titleInset: titleInset)
                    } else if store.newBot != nil {
                        NewBotRoute(titleInset: titleInset)
                    } else if let bot = store.bot(store.editingBotID) {
                        BotSettingsView(bot: bot, titleInset: titleInset)
                            .id(bot.id)
                    } else if let group = store.group(store.editingGroupID) {
                        GroupSettingsView(group: group, titleInset: titleInset)
                            .id(group.id)
                    }
                }
            }
            .frame(width: window.size.width, alignment: .leading)
            .overlay(alignment: .topTrailing) {
                panelButtons
                    .frame(height: window.safeAreaInsets.top)
                    .offset(y: -window.safeAreaInsets.top)
                    .padding(.trailing, panelButtonsInset)
                    .putAway(store.showsUsage || store.newBot != nil || chatSettingsOpen)
            }
            .toolbar {
                if store.settings == nil {
                    ToolbarItem(placement: .navigation) {
                        // Hidden under anything that lies over the window, but kept in place, as
                        // the toolbar would shrink without it.
                        let covered = store.panel != nil || store.viewing != nil || store.expandedPage != nil
                            || store.screen.fullScreen != nil || store.linksFullScreen
                        ToolbarButton(symbol: .panelLeft, help: store.shortcuts.help(sidebarHidden ? "Show the sidebar" : "Hide the sidebar", "sidebar.toggle")) {
                            sidebarHidden.toggle()
                        }
                        .opacity(covered ? 0 : 1)
                        .allowsHitTesting(!covered)
                    }
                    .withoutSystemGlass()
                }
            }
        }
    }

    /// Drawn over the top bar, not as a toolbar item: the system places an item by its width, which
    /// moved the right panel's button when the one beside it came and went.
    private var panelButtons: some View {
        let open = store.rightPanel.isOpen
        let maximized = store.rightPanel.isMaximized
        return HStack(spacing: 0) {
            if open {
                ToolbarButton(
                    symbol: maximized ? .minimize2 : .maximize2,
                    help: maximized ? "Restore the right panel (Esc)" : store.shortcuts.help("Maximize the right panel", "rightPanel.toggleMaximized")
                ) {
                    store.rightPanel.toggleMaximized()
                }
                .disabled(!store.rightPanel.canMaximize)
            }
            ToolbarButton(symbol: .panelRight, help: store.shortcuts.help(open ? "Hide the right panel" : "Show the right panel", "rightPanel.toggle")) {
                store.rightPanel.isOpen.toggle()
            }
        }
    }
}

/// How far the right panel's buttons are from the window's right edge.
let panelButtonsInset: CGFloat = 10

/// The line between the thread and what is beside it. Dragging it makes the sidebar or the side
/// panel wider or narrower. It is grabbed mostly from the thread's side: the pane's rows light up
/// close to the line, and the grab must not take their clicks.
struct PaneDivider: View {
    private static let threadReach: CGFloat = 8
    private static let paneReach: CGFloat = 4

    /// The saved width, written once the drag ends.
    @Binding var width: Double
    /// The width while the line is dragged.
    @Binding var dragging: Double?
    let widths: ClosedRange<Double>
    /// The pane is on the right of the line, so it grows when the line goes left.
    var growsLeft = false

    var body: some View {
        Rectangle()
            .fill(Color.themeBorder)
            .frame(width: 1)
            .ignoresSafeArea()
            .overlay {
                ResizeGrab(axis: .horizontal) { moved in
                    guard let moved else {
                        if let dragging { width = dragging }
                        return dragging = nil
                    }
                    let start = min(widths.upperBound, max(widths.lowerBound, width))
                    dragging = min(widths.upperBound, max(widths.lowerBound, start + (growsLeft ? -moved : moved)))
                }
                .frame(width: Self.threadReach + 1 + Self.paneReach)
                .alignmentGuide(HorizontalAlignment.center) { grab in
                    grab[HorizontalAlignment.center] + (growsLeft ? 1 : -1) * (Self.threadReach - Self.paneReach) / 2
                }
            }
    }
}

/// Keeps the window invisible until `shown`, so that the first thing seen is the finished layout.
private struct WindowReveal: NSViewRepresentable {
    let shown: Bool

    func makeNSView(context: Context) -> RevealView { RevealView() }

    func updateNSView(_ view: RevealView, context: Context) {
        guard shown else { return }
        view.shown = true
    }

    final class RevealView: NSView {
        var shown = false {
            didSet { window?.alphaValue = shown ? 1 : 0 }
        }

        override func viewDidMoveToWindow() {
            window?.backgroundColor = Theme.background
            window?.alphaValue = shown ? 1 : 0
        }
    }
}

/// The window's title is drawn by the thread pane, over the pane, so the toolbar shows none.
private struct HiddenWindowTitle: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15.0, *) {
            content.toolbar(removing: .title)
        } else {
            content.background(WindowTitleHider())
        }
    }
}

private struct WindowTitleHider: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
        DispatchQueue.main.async { view.window?.titleVisibility = .hidden }
    }
}
#endif
