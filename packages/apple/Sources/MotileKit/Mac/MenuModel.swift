#if os(macOS)
import Foundation
import Observation

/// What the menu bar shows of the store. The menus are built again whenever what they read
/// changes, which is costly, so they read this, which changes only when what they show does.
struct MenuState: Equatable {
    var panelOpen = false
    var panelMaximized = false
    var panelCanMaximize = false
    var panelUnavailable = true
    var folderUnavailable = true
    var startsSideChats = false
    var showsScreen = false
    var panelRepository = false
    var panelSwitchable = false
    var pullRequestsUnavailable = true
    var pullRequestsExtended = false
    var actionsUnavailable = true
    var linear = false
    var linearUnavailable = true
    var ricrac = false
    var ricracUnavailable = true
    /// The title of the item that starts a thread in the composer's project, when there is one.
    var newThreadHere: String?
    var noProjects = true
    var signedIn = false
    var threadOpen = false
    var threadArchived = false
    /// The open thread is a bot's chat, which sleeps where a thread is archived.
    var botOpen = false
    var botAsleep = false
    var threadSnoozed = false
    var snoozes = false
    var openThreadIDs: [String] = []
    var removedServer = false
    var threadDeleting = false
    var busy = false
    var hasJumps = false
    var canGoBack = false
    var canGoForward = false
    var hasServers = false
    var canStartGroup = false

    @MainActor init() {}

    @MainActor init(_ store: AppStore) {
        let panel = store.rightPanel
        panelOpen = panel.isOpen
        panelMaximized = panel.isMaximized
        panelCanMaximize = panel.canMaximize
        panelUnavailable = store.panelUnavailable != nil
        folderUnavailable = store.folderUnavailable != nil
        startsSideChats = store.startsSideChats
        showsScreen = store.showsScreen
        panelRepository = store.panelTarget?.repository == true
        panelSwitchable = panel.isOpen && panel.tabs.tabs.count > 1
        pullRequestsUnavailable = store.pullRequestsUnavailable != nil
        pullRequestsExtended = store.pullRequestsExtended
        actionsUnavailable = store.actionsUnavailable != nil
        linear = store.isOn(.linear)
        linearUnavailable = store.linearUnavailable != nil
        ricrac = store.isOn(.ricrac)
        ricracUnavailable = store.ricracUnavailable != nil
        newThreadHere = store.composerProject.map { $0.noProject ? "New Thread Without a Project" : "New Thread in “\($0.name)”" }
        noProjects = store.noProjects.isEmpty
        signedIn = store.account.signedIn
        threadOpen = store.selectedThread != nil
        threadArchived = store.selectedThread?.isArchived == true
        botOpen = store.selectedChat
        botAsleep = store.selectedBot?.isAsleep ?? store.selectedGroup?.isAsleep ?? false
        threadSnoozed = store.selectedThread?.section == .snoozed
        snoozes = store.selectedThread.map(store.snoozes) == true
        openThreadIDs = store.selectedThread.map { [$0.id] } ?? []
        removedServer = store.openThreadRemovedServer != nil
        threadDeleting = store.selectedThread?.deleting == true
        busy = store.activity.busy
        hasJumps = !store.jumpThreads.isEmpty
        canGoBack = store.canGo(back: true)
        canGoForward = store.canGo(back: false)
        hasServers = !store.servers.isEmpty
        canStartGroup = !store.botServers.isEmpty
    }
}

/// Keeps `state` as the store has it, and assigns it only when it changes.
@MainActor @Observable
final class MenuModel {
    private(set) var state = MenuState()
    @ObservationIgnored private weak var store: AppStore?

    func follow(_ store: AppStore) {
        self.store = store
        update()
    }

    private func update() {
        guard let store = MacWindows.shared.front ?? store else { return }
        let new = withObservationTracking { MenuState(MacWindows.shared.front ?? store) } onChange: { [weak self] in
            Task { @MainActor in self?.update() }
        }
        if new != state { state = new }
    }
}
#endif
