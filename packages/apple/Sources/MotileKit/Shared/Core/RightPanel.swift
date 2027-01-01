import CoreGraphics
import Foundation
import Observation

/// Which changes a diff shows.
enum DiffScope: Hashable, Codable {
    /// What isn't committed.
    case uncommitted
    /// Everything since the branch left the one it started from.
    case branch
    /// What the turn that ended with the item changed.
    case turn(String)
    /// What the pull request with the number changes, as GitHub has it.
    case pullRequest(Int)
    /// What one commit changed, by its whole name.
    case commit(String)

    var request: JSON {
        switch self {
        case .uncommitted: ["kind": "uncommitted"]
        case .branch: ["kind": "branch"]
        case .turn(let itemID): ["kind": "turn", "item_id": itemID]
        case .pullRequest(let number): ["kind": "pull_request", "number": number]
        case .commit(let sha): ["kind": "commit", "sha": sha]
        }
    }
}

/// A tab of the panel beside the thread.
enum PanelTab: Hashable, Codable, Identifiable {
    case diff
    /// The folder's files, to open one.
    case files
    /// One file, by its path in the folder.
    case file(String)
    /// What one turn changed in one file, by the item that ended the turn.
    case change(turn: String, path: String)
    /// The agents the thread's agent has started, and what one of them did.
    case agents
    /// The images and videos of the thread.
    case media
    /// What the agent and the user highlighted in the chat.
    case highlights
    /// A bot's `MEMORY.md`.
    case memory
    /// What a bot does by itself, on a schedule or when something changes.
    case routines
    /// The programs a bot keeps apart from its chat.
    case pages
    /// The bot's chat, beside its page that is open.
    case chat
    /// The bots of a group chat.
    case members
    /// The screen of the thread's server, live, to watch and control.
    case screen
    /// The pull request of the branch the thread works on.
    case pullRequest
    /// Another pull request of the repository, by its number.
    case pullRequestNumber(Int)
    /// The repository's pull requests.
    case pullRequests
    /// The repository's runs of GitHub Actions.
    case actions
    /// One run, by its id, titled with its workflow and number.
    case actionRun(id: Int, title: String)
    /// The issues of the Linear workspace the server is connected to, or how to connect it.
    case linear
    /// One issue of a workspace, by its id there, titled with its identifier.
    case linearIssue(workspace: String, id: String, identifier: String)
    /// The issues of the Ricrac workspace the server is connected to, or how to connect it.
    case ricrac
    /// One issue of a workspace, by its id there, titled with its identifier.
    case ricracIssue(workspace: String, id: String, identifier: String)
    /// A side chat of the thread, by its thread: one that started, or one that waits for its first
    /// message. Empty, it is what the launcher offers to start one.
    case sideChat(String)
    /// A shell in the thread's folder, on its server, by its id there. Empty, it is what the
    /// launcher offers to start one.
    case terminal(String)
    /// A tab that offers what there is to open. A thread can have several, told apart by number.
    case blank(Int)

    /// What the launcher offers to start a side chat with.
    static let newSideChat = PanelTab.sideChat("")
    /// What the launcher offers to start a terminal with.
    static let newTerminal = PanelTab.terminal("")

    /// A group chat's tabs, always open in this order.
    static let group: [PanelTab] = [.members, .media, .highlights]

    var id: String {
        switch self {
        case .blank(let number): "blank:\(number)"
        case .diff: "diff"
        case .files: "files"
        case .agents: "agents"
        case .media: "media"
        case .highlights: "highlights"
        case .memory: "memory"
        case .routines: "routines"
        case .pages: "pages"
        case .chat: "chat"
        case .members: "members"
        case .screen: "screen"
        case .pullRequest: "pull_request"
        case .pullRequestNumber(let number): "pull_request:\(number)"
        case .pullRequests: "pull_requests"
        case .actions: "actions"
        case .actionRun(let id, _): "action_run:\(id)"
        case .linear: "linear"
        case .linearIssue(_, let id, _): "linear:\(id)"
        case .ricrac: "ricrac"
        case .ricracIssue(_, let id, _): "ricrac:\(id)"
        case .file(let path): "file:\(path)"
        case .change(_, let path): "change:\(path)"
        case .sideChat(let threadID): threadID.isEmpty ? "side_chat" : "side_chat:\(threadID)"
        case .terminal(let id): id.isEmpty ? "terminal" : "terminal:\(id)"
        }
    }

    /// The side chat the tab shows.
    var sideChat: String? {
        guard case .sideChat(let threadID) = self, !threadID.isEmpty else { return nil }
        return threadID
    }

    var blankNumber: Int? {
        guard case .blank(let number) = self else { return nil }
        return number
    }

    /// It shows what is in the folder, which a thread without a project only has once it starts.
    var looksInFolder: Bool {
        switch self {
        case .diff, .files, .file, .change: true
        default: false
        }
    }

    /// The file a tab is about.
    var path: String? {
        switch self {
        case .file(let path), .change(_, let path): path
        case .diff, .files, .agents, .media, .highlights, .memory, .routines, .pages, .chat, .members, .screen, .pullRequest, .pullRequestNumber, .pullRequests, .actions, .actionRun, .linear, .linearIssue, .ricrac,
            .ricracIssue, .sideChat, .terminal, .blank:
            nil
        }
    }

    var title: String {
        switch self {
        case .diff: "Diff"
        case .files: "Files"
        case .agents: "Agents"
        case .media: "Media"
        case .highlights: "Highlights"
        case .memory: "Memory"
        case .routines: "Routines"
        case .pages: "Pages"
        case .chat: "Chat"
        case .members: "Members"
        case .screen: "Screen"
        case .pullRequest: "Pull Request"
        case .pullRequestNumber(let number): "PR #\(number)"
        case .pullRequests: "Pull Requests"
        case .actions: "Actions"
        case .actionRun(_, let title): title
        case .linear: "Linear"
        case .linearIssue(_, _, let identifier), .ricracIssue(_, _, let identifier): identifier
        case .ricrac: "Ricrac"
        case .sideChat: "Side Chat"
        case .terminal: "Terminal"
        case .blank: "New Tab"
        case .file(let path), .change(_, let path): CoreBridge.pathName(path)
        }
    }

    /// The letter that opens it from a blank tab that has the keyboard.
    var launcherKey: Character? {
        switch self {
        case .agents: "a"
        case .newSideChat: "s"
        case .files: "f"
        case .diff: "d"
        case .pullRequest: "p"
        case .pullRequests: "l"
        case .actions: "w"
        case .linear: "i"
        case .ricrac: "r"
        case .media: "m"
        case .highlights: "h"
        case .screen: "c"
        case .newTerminal: "t"
        default: nil
        }
    }

    var symbol: Symbol {
        switch self {
        case .diff, .change: .diff
        case .files: .folder
        case .agents: .bot
        case .media: .images
        case .highlights: .highlighter
        case .memory: .brain
        case .routines: .repeat
        case .pages: .layoutDashboard
        case .chat: .messageSquare
        case .members: .users
        case .screen: .monitor
        case .pullRequest, .pullRequestNumber, .pullRequests: .gitPullRequest
        case .actions, .actionRun: .circlePlay
        case .linear, .linearIssue: .linear
        case .ricrac, .ricracIssue: .ricrac
        case .sideChat: .messagesSquare
        case .terminal: .squareTerminal
        case .blank: .plus
        case .file(let path): FileSymbol.symbol(for: path)
        }
    }
}

/// The tabs a thread has open in the panel.
struct PanelTabs: Equatable, Codable {
    var tabs: [PanelTab] = []
    var active: PanelTab?
    /// What the diff tab shows, once that was chosen.
    var scope: DiffScope?
    /// The panel covers the thread.
    var maximized: Bool?
    /// The agent opened last from the agents tab, for as long as the tab is open.
    var visitedAgent: String?
    /// In a chat, the file or the change shown in its Files tab, or a group's Members tab.
    var detail: PanelDetail?
    /// The side chats with something written and not sent yet that others took the tabs of, the last one left last.
    var unsentSideChats: [String]?

    /// All there is is a blank tab, as before one was opened.
    var isBlank: Bool { tabs.count == 1 && tabs[0].blankNumber != nil }
}

/// A file or a change a chat shows in place of one of its tabs, since a chat's tabs are fixed.
struct PanelDetail: Equatable, Codable {
    /// A file or a change, or the diff of a turn.
    var tab: PanelTab
    /// The member of a group chat whose home folder it is in.
    var botID: String?

    /// The tabs a chat shows this way.
    static func shows(_ tab: PanelTab) -> Bool {
        switch tab {
        case .file, .change, .diff: true
        default: false
        }
    }
}

/// An order of tabs the user drags them into, alike on every device: what a blank tab offers to
/// open, or a bot's tabs.
struct PanelOrder {
    let defaults: [PanelTab]

    static let launcher = PanelOrder(defaults: [
        .agents, .newSideChat, .files, .newTerminal, .diff, .pullRequest, .pullRequests, .actions, .linear, .ricrac, .media, .highlights, .screen,
    ])
    static let bot = PanelOrder(defaults: [.routines, .pages, .media, .highlights, .agents, .screen, .memory, .files])

    /// The saved order without what isn't offered, and with what is new in its place.
    func loaded(_ ids: [String]) -> [PanelTab] {
        var order = ids.compactMap { id in defaults.first { $0.id == id } }.reduce(into: [PanelTab]()) { order, tab in
            if !order.contains(tab) { order.append(tab) }
        }
        for (index, tab) in defaults.enumerated() where !order.contains(tab) {
            let before = defaults[..<index].last { order.contains($0) }
            order.insert(tab, at: before.flatMap { order.firstIndex(of: $0) }.map { $0 + 1 } ?? 0)
        }
        return order
    }

    /// Moves `tab` to `index` among the `shown` rows without it. The rows that aren't shown keep
    /// their places among the others.
    static func moved(_ order: [PanelTab], _ tab: PanelTab, to index: Int, among shown: [PanelTab]) -> [PanelTab] {
        let others = shown.filter { $0 != tab }
        var order = order.filter { $0 != tab }
        if index < others.count, let next = order.firstIndex(of: others[index]) {
            order.insert(tab, at: next)
        } else if let last = others.last, let place = order.firstIndex(of: last) {
            order.insert(tab, at: place + 1)
        } else {
            order.append(tab)
        }
        return order
    }
}

/// The folder the panel looks into: the one the open thread works in, or the project's when a
/// thread is about to start there.
struct PanelTarget: Equatable {
    /// What its tabs are kept under: the thread, or the draft.
    let key: String
    let serverID: String
    let projectID: String
    let threadID: String?
    let name: String
    /// It has a folder to look into: a draft without a project has none until its thread starts.
    let hasFolder: Bool
    let repository: Bool
    /// The thread works in a worktree of its own.
    let worktree: Bool
    /// The thread will start in a worktree that isn't made yet, so the folder is still the project's.
    let awaitsWorktree: Bool
    /// The number of the pull request of the branch it works on, when there is one.
    let pullRequest: Int?
    /// The screen its Screen tab shows: a bot's own, or the server's.
    var screenID: String { botScreen.map { ScreenID.of(server: serverID, bot: $0) } ?? serverID }
    /// The bot whose own screen it shows, on a server that gives each bot one.
    var botScreen: String?

    /// What the server keeps the terminals under: the thread, or the draft whose thread takes them
    /// once it starts.
    var terminalOwner: String { threadID ?? key }

    /// Names the folder in a request to its server.
    var request: JSON {
        var request: JSON = ["project_id": projectID]
        if let threadID { request["thread_id"] = threadID }
        return request
    }
}

/// A turn of the open thread that changed files.
struct TurnChange: Equatable, Identifiable {
    /// The item that ended the turn.
    let id: String
    let at: Double
    let files: Int
}

enum Loaded<Value> {
    case loading
    case ready(Value)
    case failed(String)

    var value: Value? {
        if case .ready(let value) = self { return value }
        return nil
    }
}

struct FileEntry: Equatable {
    let name: String
    let folder: Bool
    let ignored: Bool
}

/// A row of the files tab: a file or a folder, as deep as the folders above it.
struct FileNode: Identifiable, Equatable {
    let path: String
    let name: String
    let folder: Bool
    let ignored: Bool
    let depth: Int
    let open: Bool

    var id: String { path }
}

enum FileContent {
    case text(CodeDocument, truncated: Bool)
    case image(PlatformImage)
    case video(URL)
    case binary(size: Int)
}

extension Notification.Name {
    /// A document's highlighting has arrived; the object is the `CodeDocument`.
    static let codeColoured = Notification.Name("motile.codeColoured")
    /// The picture of an image or a video a diff shows has arrived, or couldn't; the object is
    /// the `CodeMedia`.
    static let codeMedia = Notification.Name("motile.codeMedia")
}

/// The panel beside the thread: whether it is open, the tabs each thread has in it, and what the
/// tabs of the open thread show. All of it is used on the main thread.
@Observable
final class RightPanel {
    static let widths: ClosedRange<Double> = 340...900

    @ObservationIgnored weak var store: AppStore? {
        didSet { actions.store = store }
    }
    @ObservationIgnored private let defaults = UserDefaults.standard
    /// What the Actions tabs show.
    let actions = ActionsPanel()

    var isOpen: Bool {
        willSet {
            if isOpen, !newValue { keyboardWasHere = holdsKeyboard }
        }
        didSet {
            defaults.set(isOpen, forKey: "panel.open")
            if !isOpen {
                change { $0.maximized = nil }
            }
            if isOpen, !oldValue {
                showPullRequestIfBlank()
                if tabs.active?.blankNumber != nil { askLauncherFocus() }
            }
            if !isOpen, keyboardWasHere { store?.focusComposer() }
            keyboardWasHere = false
        }
    }
    /// Where the panel is in the window, with the origin at its top left.
    @ObservationIgnored var frame: CGRect = .zero
    /// Where its tabs are in the window, whose swipes are theirs even once they scroll no further.
    @ObservationIgnored var tabStripFrame: CGRect = .zero
    @ObservationIgnored private var keyboardWasHere = false

    /// Something in the panel has the keyboard. On iOS only a keyboard's keys count: the composer
    /// taking the keyboard back there would show the one on the screen.
    private var holdsKeyboard: Bool {
        #if os(iOS)
        guard store?.shortcuts.shown == true else { return false }
        #endif
        return Platform.keyboardFocus(in: frame)
    }
    /// An open panel lies over the thread, even unmaximized, as on a phone. The layout says.
    @ObservationIgnored var coversThread = false
    private(set) var tabsByKey: [String: PanelTabs] = [:]
    /// The order of what a blank tab offers to open.
    var launcher: [PanelTab] { PanelOrder.launcher.loaded(store?.preferences.strings("panel.launcher") ?? []) }
    /// A bot's tabs, in the order they were dragged into, alike for every bot.
    var botOrder: [PanelTab] { PanelOrder.bot.loaded(store?.preferences.strings("panel.botTabs") ?? []) }
    /// The bot's tabs it shows: its screen only where it has one.
    var botTabs: [PanelTab] { botOrder.filter { $0 != .screen || store?.showsScreen == true } }
    /// Counts up when a blank tab should take the keyboard.
    private(set) var launcherFocus = 0
    @ObservationIgnored private var launcherFocusAsked = false
    /// The turns of the open thread that changed files, the first one first.
    var turns: [TurnChange] = []
    /// The agent whose transcript shows in the thread's place, read only.
    private(set) var shownAgent: String? {
        didSet { store?.pageChanged() }
    }

    private(set) var diff: Loaded<CodeDocument> = .loading
    /// The files of the diff that are closed, by path.
    private(set) var collapsed: Set<String> = []
    /// The file of the diff to bring into view, and a count that goes up with every request.
    private(set) var reveal: (path: String, count: Int)?
    /// The file whose lines a chip asked to see last, and the lines.
    private(set) var fileLines: (path: String, lines: CodeLines)?

    /// What each folder that was looked into has in it, by its path.
    private(set) var listings: [String: [FileEntry]] = [:]
    private(set) var openFolders: Set<String> = []
    private(set) var filesError: String?
    /// What the tabs of one file show: the file, or what a turn changed in it.
    private(set) var contents: [PanelTab: Loaded<FileContent>] = [:]

    private(set) var pullRequest: Loaded<PullRequestPage> = .loading
    /// The actions that run, by the pull request they run on.
    private var pullRequestWork: [String: PullRequestWork] = [:]
    /// The repository's pull requests, as the list tab shows them.
    private(set) var pullRequestList: Loaded<[PullRequestRow]> = .loading
    /// Comments on lines waiting to be sent with a review, by pull request.
    private(set) var pendingComments: [Int: [PendingLineComment]] = [:]
    /// What the last action on the pull request did, or why it couldn't.
    private(set) var pullRequestNotice: PullRequestNotice?
    /// Goes up each time the pull request has been read.
    private(set) var pullRequestReads = 0
    /// The tabs whose content is being read, whose button to read it again turns meanwhile.
    private(set) var reading: Set<PanelTab> = []

    /// The folder all of the above is of.
    @ObservationIgnored private var shown: PanelTarget?
    @ObservationIgnored private var shownScope: DiffScope?
    /// Where the images and videos diffs show are on this device, by their blobs.
    @ObservationIgnored private var mediaFiles: [String: URL] = [:]
    @ObservationIgnored private var diffRequest: UInt64 = 0
    @ObservationIgnored private var fileRequests: [UInt64: PanelTab] = [:]
    @ObservationIgnored private var shownPullRequest: Int?
    /// How each project's pull requests were last merged, by project.
    private var mergeMethods: [String: String] {
        let methods: [String: String] = store?.preferences.entries("pullRequest.methods") ?? [:]
        return methods.filter { ["merge", "squash", "rebase"].contains($0.value) }
    }

    init() {
        isOpen = defaults.bool(forKey: "panel.open")
        tabsByKey = savedTabs
    }

    private var savedTabs: [String: PanelTabs] {
        defaults.data(forKey: "panel.tabs").flatMap { try? JSONDecoder().decode([String: PanelTabs].self, from: $0) } ?? [:]
    }

    /// Keeps the key's tabs, beside those the other windows' panels kept.
    private func saveTabs(of key: String) {
        var tabs = savedTabs
        tabs[key] = tabsByKey[key]
        defaults.set(try? JSONEncoder().encode(tabs), forKey: "panel.tabs")
    }

    /// Takes the tabs a draft has from the window that changed them last.
    func takeLatest(_ key: String) {
        let saved = savedTabs[key]
        guard tabsByKey[key] != saved else { return }
        tabsByKey[key] = saved
    }

    // MARK: Tabs

    private var key: String? { store?.panelTarget?.key }

    /// The thread's tabs. There is always one: a blank one when none was opened.
    var tabs: PanelTabs {
        var tabs = key.flatMap { tabsByKey[$0] } ?? PanelTabs()
        if let store, store.selectedChat {
            tabs.tabs = store.selectedGroup != nil ? PanelTab.group : botTabs
            #if os(macOS)
            if store.shownPage != nil { tabs.tabs.insert(.chat, at: 0) }
            #endif
            if let active = tabs.active, !tabs.tabs.contains(active) { tabs.active = nil }
            if tabs.active == nil { tabs.active = tabs.tabs.first }
            return tabs
        }
        tabs.tabs.removeAll { tab in tab.integration.map { store?.isOn($0) == false } ?? false }
        if let store, let thread = store.panelTarget?.threadID.flatMap({ store.anyThread($0) }) {
            tabs.tabs = store.terminals.synced(tabs.tabs, listed: thread.terminals)
        }
        if let active = tabs.active, !tabs.tabs.contains(active) { tabs.active = nil }
        if tabs.tabs.isEmpty { tabs.tabs = [.blank(0)] }
        if tabs.active == nil { tabs.active = tabs.tabs.first }
        return tabs
    }

    private func change(_ change: (inout PanelTabs) -> Void) {
        guard let key else { return }
        var tabs = self.tabs
        let shown = tabs.active
        let heldKeyboard = isOpen && holdsKeyboard
        change(&tabs)
        // What had the keyboard went away with the tab, so the composer takes it back.
        defer {
            let launching = launcherFocusAsked && tabs.active?.blankNumber != nil
            if heldKeyboard, tabs.active != shown, !launching { store?.focusComposerBesidePanel() }
        }
        if !tabs.tabs.contains(.agents) { tabs.visitedAgent = nil }
        let untouched = tabs.isBlank && tabs.scope == nil && tabs.maximized == nil && tabs.unsentSideChats == nil
        tabsByKey[key] = untouched ? nil : tabs
        saveTabs(of: key)
    }

    /// Shows the tab, opening it and the panel when they aren't. It takes the place of the blank
    /// tab it is opened from.
    func open(_ tab: PanelTab) {
        if store?.selectedChat == true, PanelDetail.shows(tab) { return openDetail(tab) }
        if tab == .screen, let key { store?.screen.closeFloat(key) }
        change { tabs in
            let blank = tabs.tabs.firstIndex { $0 == tabs.active && $0.blankNumber != nil }
            if tabs.tabs.contains(tab) {
                if let blank { tabs.tabs.remove(at: blank) }
            } else if let blank {
                tabs.tabs[blank] = tab
            } else {
                tabs.tabs.append(tab)
            }
            tabs.active = tab
        }
        isOpen = true
    }

    /// Shows the bot's chat beside its open page.
    func showChat() {
        change { $0.active = .chat }
        isOpen = true
    }

    /// The tab a chat shows its files and changes in: a bot's Files, a group chat's Members.
    var detailHome: PanelTab { store?.selectedGroup != nil ? .members : .files }

    /// Shows a file or a change in the chat's tab for them, whose back button goes to that tab.
    func openDetail(_ tab: PanelTab, botID: String? = nil) {
        let home = detailHome
        change { tabs in
            // A file opened from a group chat member's change is in the same member's folder.
            let owner = botID ?? (tabs.active == home ? tabs.detail?.botID : nil)
            tabs.detail = PanelDetail(tab: tab, botID: owner)
            tabs.active = home
        }
        isOpen = true
    }

    /// Leaves the file or the change for the folder's files, with the file's folder open, or for
    /// a group chat's members.
    func showFiles() {
        guard let detail = tabs.detail else { return }
        change { $0.detail = nil }
        if detailHome == .files, let path = detail.tab.path { revealInFiles(path) }
    }

    /// Moves the server's screen from its tab to a box floating over the thread. The panel goes
    /// with it when that was all it had.
    func floatScreen() {
        guard let key else { return }
        removeScreen()
        store?.screen.openFloat(key)
    }

    /// Takes the server's screen out of the panel, to be shown elsewhere.
    func removeScreen() {
        close(.screen)
        if isOpen, tabs.isBlank { isOpen = false }
    }

    /// A thread with a pull request is most likely looked into for it, so a panel that opens on
    /// its blank tab shows it.
    func showPullRequestIfBlank() {
        guard tabs.isBlank, store?.panelTarget?.pullRequest != nil, store?.pullRequestsUnavailable == nil else { return }
        open(.pullRequest)
    }

    /// Adds a blank tab, which takes the keyboard so that a row's letter opens the row. A hidden
    /// panel that only has its blank tab just opens.
    func openBlank() {
        guard store?.selectedChat != true else { return isOpen = true }
        askLauncherFocus()
        guard isOpen || !tabs.isBlank else {
            isOpen = true
            return
        }
        change { tabs in
            let tab = PanelTab.blank((tabs.tabs.compactMap(\.blankNumber).max() ?? -1) + 1)
            tabs.tabs.append(tab)
            tabs.active = tab
        }
        isOpen = true
    }

    private func askLauncherFocus() {
        launcherFocus += 1
        launcherFocusAsked = true
    }

    /// Whether the blank tab shown now was asked to take the keyboard, once.
    func takeLauncherFocus() -> Bool {
        defer { launcherFocusAsked = false }
        return launcherFocusAsked
    }

    /// Shows the tab. A chat's tab that shows a file or a change goes back to what it shows itself.
    func activate(_ tab: PanelTab) {
        if store?.selectedChat == true, tab == tabs.active, tabs.detail != nil { return showFiles() }
        change { $0.active = tab }
    }

    /// Shows the tab `offset` places from the active one, wrapping around the ends.
    func activate(offset: Int) {
        let tabs = tabs
        guard isOpen, tabs.tabs.count > 1, let active = tabs.active, let index = tabs.tabs.firstIndex(of: active) else { return }
        let count = tabs.tabs.count
        activate(tabs.tabs[((index + offset) % count + count) % count])
    }

    /// Closes the tab. A terminal's is closed once its terminal is, which may ask the user first.
    func close(_ tab: PanelTab) {
        guard store?.selectedChat != true else { return }
        guard case .terminal = tab else { return removeTab(tab) }
        store?.terminals.close(tab)
    }

    /// Takes the tab away. The one beside it is shown in its place.
    func removeTab(_ tab: PanelTab) {
        change { tabs in
            guard let index = tabs.tabs.firstIndex(of: tab) else { return }
            tabs.tabs.remove(at: index)
            guard tabs.active == tab else { return }
            tabs.active = tabs.tabs.isEmpty ? nil : tabs.tabs[min(index, tabs.tabs.count - 1)]
        }
        contents[tab] = nil
    }

    /// Shows `new` in the place of `old`, or only shows it where it is already open.
    func replace(_ old: PanelTab, with new: PanelTab) {
        change { tabs in
            guard let index = tabs.tabs.firstIndex(of: old) else { return }
            if tabs.tabs.contains(new) {
                tabs.tabs.remove(at: index)
            } else {
                tabs.tabs[index] = new
            }
            tabs.active = new
        }
        contents[old] = nil
    }

    /// Keeps a side chat that isn't sent yet, for `takeUnsentSideChat` to go back to.
    func keepUnsentSideChat(_ threadID: String) {
        change { $0.unsentSideChats = ($0.unsentSideChats ?? []).filter { $0 != threadID } + [threadID] }
    }

    /// Gives the side chat left last among those that still are `unsent`, and forgets those that aren't.
    func takeUnsentSideChat(_ unsent: (String) -> Bool) -> String? {
        guard var kept = tabs.unsentSideChats?.filter(unsent) else { return nil }
        let last = kept.popLast()
        change { $0.unsentSideChats = kept.isEmpty ? nil : kept }
        return last
    }

    /// Moves the tab to `index` among the others.
    func moveTab(_ tab: PanelTab, to index: Int) {
        change { tabs in
            guard let from = tabs.tabs.firstIndex(of: tab) else { return }
            tabs.tabs.remove(at: from)
            tabs.tabs.insert(tab, at: min(max(index, 0), tabs.tabs.count))
        }
    }

    /// Moves a row of what a blank tab offers to `index` among the `shown` ones.
    func moveLauncherRow(_ tab: PanelTab, to index: Int, among shown: [PanelTab]) {
        store?.preferences.set("panel.launcher", PanelOrder.moved(launcher, tab, to: index, among: shown).map(\.id))
    }

    /// Moves a bot's tab to `index` among the ones it shows, for every bot.
    func moveBotTab(_ tab: PanelTab, to index: Int) {
        guard tab != .chat else { return }
        let index = tabs.tabs.first == .chat ? max(0, index - 1) : index
        store?.preferences.set("panel.botTabs", PanelOrder.moved(botOrder, tab, to: index, among: botTabs).map(\.id))
    }

    func closeOthers(_ tab: PanelTab) {
        closeTerminals(tabs.tabs.filter { $0 != tab })
        change { tabs in
            tabs.tabs = [tab]
            tabs.active = tab
        }
    }

    func closeAll() {
        closeTerminals(tabs.tabs)
        change { tabs in
            tabs.tabs = []
            tabs.active = nil
        }
    }

    /// Closes the terminals of the tabs, whatever runs in them.
    private func closeTerminals(_ tabs: [PanelTab]) {
        for tab in tabs {
            guard case .terminal(let id) = tab, !id.isEmpty else { continue }
            store?.terminals.close(tab, force: true)
        }
    }

    /// What ⌘W does while the panel is open: closes its tab, or hides it when all it has is a blank one.
    func closeActive() -> Bool {
        guard isOpen else { return false }
        let tabs = tabs
        guard !tabs.isBlank, store?.selectedChat != true, let active = tabs.active else {
            isOpen = false
            return true
        }
        close(active)
        return true
    }

    /// The panel covers the thread, so the window shows the sidebar and the panel.
    var isMaximized: Bool { isOpen && tabs.maximized == true }

    /// A panel that has no folder to show stays beside the thread.
    var canMaximize: Bool { isOpen && key != nil }

    func toggleMaximized() {
        guard canMaximize else { return }
        let maximized = !isMaximized
        change { $0.maximized = maximized ? true : nil }
        // The composer is behind the panel now, and must not take what is typed.
        if maximized { Platform.endEditing() }
    }

    /// The tabs a draft had go to the thread it became.
    func move(from draftKey: String, to threadKey: String) {
        guard let tabs = tabsByKey.removeValue(forKey: draftKey) else { return }
        tabsByKey[threadKey] = tabs
        saveTabs(of: draftKey)
        saveTabs(of: threadKey)
        if shown?.key == draftKey { shown = nil }
    }

    func forget(_ key: String) {
        guard tabsByKey.removeValue(forKey: key) != nil else { return }
        saveTabs(of: key)
    }

    /// The terminals open in the tabs kept under the key.
    func terminals(of key: String) -> [String] {
        (tabsByKey[key]?.tabs ?? []).compactMap { tab in
            guard case .terminal(let id) = tab, !id.isEmpty else { return nil }
            return id
        }
    }

    // MARK: Agents

    /// Shows what the agent did that the tool call started in the thread's place, read only. On
    /// a phone the panel it was opened from goes away.
    func showAgent(_ id: String) {
        guard let store, let threadID = store.transcript.threadID else { return }
        leaveAgent()
        shownAgent = id
        store.agentTranscript.begin(threadID: threadID, live: store.transcript.live)
        agentsChanged()
        store.core.send("open_agent", ["thread_id": threadID, "agent_id": id])
        if Platform.panelCoversThread { isOpen = false }
    }

    /// The agent opened last from the agents tab.
    var visitedAgent: String? { tabs.visitedAgent }

    /// Marks the agent as the one opened last, before it is opened and the tabs may be another thread's.
    func visit(agent id: String) {
        change { $0.visitedAgent = id }
    }

    /// Goes back from the agent shown to the thread.
    func showAgents() {
        guard let store, shownAgent != nil else { return }
        leaveAgent()
        shownAgent = nil
        if let threadID = store.agentTranscript.threadID { store.core.send("close_agent", ["thread_id": threadID]) }
        store.agentTranscript.begin(threadID: nil)
    }

    private func leaveAgent() {
        guard let store, let agentID = shownAgent, let threadID = store.agentTranscript.threadID else { return }
        store.agentTranscript.leave { store.keepPlace($0, threadID: threadID, agentID: agentID) }
    }

    /// The shown agent's transcript says that it works for as long as it does.
    func agentsChanged() {
        guard let store, let agent = store.agents.first(where: { $0.id == shownAgent }) else { return }
        var activity = Activity()
        activity.running = agent.working
        activity.startedAt = agent.startedAt
        if store.agentTranscript.activity != activity { store.agentTranscript.setActivity(activity) }
    }

    // MARK: Diff

    /// What the diff tab shows: what was chosen, or the turn's work as far as it is known.
    func scope(for target: PanelTarget) -> DiffScope {
        if let chosen = tabs.scope, canShow(chosen, of: target) { return chosen }
        return target.worktree ? .branch : .uncommitted
    }

    /// A turn that is no longer known, or a pull request the folder no longer has, isn't shown.
    private func canShow(_ scope: DiffScope, of target: PanelTarget) -> Bool {
        switch scope {
        case .turn(let itemID): turns.contains { $0.id == itemID }
        case .pullRequest(let number): number == target.pullRequest || number == pullRequest.value?.number
        case .commit: true
        case .uncommitted, .branch: true
        }
    }

    func choose(_ scope: DiffScope) {
        change { $0.scope = scope }
    }

    /// Opens the diff tab on `scope`, with the file at `path` in view.
    func showDiff(_ scope: DiffScope? = nil, revealing path: String? = nil) {
        if let scope { choose(scope) }
        if let path { reveal = (path, (reveal?.count ?? 0) + 1) }
        open(.diff)
    }

    /// Opens the file in its tab, with the lines it points at selected and in view.
    func showFile(_ link: FileLink, botID: String? = nil) {
        if let first = link.line {
            let count = (fileLines?.lines.count ?? 0) + 1
            fileLines = (link.path, CodeLines(first: first, last: link.endLine ?? first, count: count))
        }
        guard store?.selectedChat == true else { return open(.file(link.path)) }
        openDetail(.file(link.path), botID: botID)
    }

    /// Opens what the turn changed in the file in a tab of its own. A file has one such tab,
    /// which shows the turn that was asked for last.
    func showChange(turn: String, path: String) {
        let tab = PanelTab.change(turn: turn, path: path)
        change { tabs in
            guard let index = tabs.tabs.firstIndex(where: { $0.id == tab.id }), tabs.tabs[index] != tab else { return }
            contents[tabs.tabs[index]] = nil
            tabs.tabs[index] = tab
        }
        open(tab)
    }

    /// What the diff's menu and a change's tab call the turn.
    func name(ofTurn id: String) -> String {
        guard let turn = turns.first(where: { $0.id == id }) else { return "Earlier Turn" }
        return turn.id == turns.last?.id ? "Latest Turn" : "Turn at \(Time.stamp(turn.at))"
    }

    /// Asks the server for the diff. What is shown stays until the answer is there, unless it
    /// is of another folder or scope.
    func loadDiff(of target: PanelTarget, scope: DiffScope) {
        look(into: target)
        if shownScope != scope {
            shownScope = scope
            diff = .loading
            collapsed = []
        }
        var command = target.request
        command["server_id"] = target.serverID
        command["scope"] = scope.request
        let id = "\(target.key)/\(scope)"
        let fresh = diff.value?.id != id
        reading.insert(.diff)
        diffRequest = store?.core.send("diff", command, read: { CodeDocument(diff: $0, id: id) }) { [weak self] result in
            guard let self, self.shown == target, self.shownScope == scope else { return }
            self.reading.remove(.diff)
            switch result {
            case .success(let document):
                if fresh {
                    let long = document.files.filter { $0.lines.count > CodeFile.openUpToLines }.map(\.path)
                    self.collapsed = Set(long).union(self.viewedPaths(for: scope))
                }
                self.diff = .ready(document)
            case .failure(let error):
                self.diff = .failed(error.message)
            }
        } ?? 0
    }

    /// The files of the pull request the user has marked as viewed, which its diff shows closed.
    private func viewedPaths(for scope: DiffScope) -> [String] {
        guard case .pullRequest(let number) = scope, let page = pullRequest.value, page.number == number else { return [] }
        return page.viewed.filter(\.value).map(\.key)
    }

    /// Marks the file viewed, or not, and closes or opens it in the diff with that.
    func setViewed(_ path: String, _ viewed: Bool, on target: PanelTarget, number: Int) {
        if viewed { collapsed.insert(path) } else { collapsed.remove(path) }
        edit(["kind": "viewed", "path": path, "viewed": viewed], on: target, number: number)
    }

    func toggleCollapsed(_ path: String) {
        if collapsed.remove(path) == nil { collapsed.insert(path) }
    }

    func setAllCollapsed(_ closed: Bool) {
        collapsed = closed ? Set(diff.value?.files.map(\.path) ?? []) : []
    }

    // MARK: Files

    /// The rows of the files tab: every folder that is open with what is in it.
    var nodes: [FileNode] {
        var nodes: [FileNode] = []
        func list(_ folder: String, depth: Int) {
            for entry in listings[folder] ?? [] {
                let path = folder.isEmpty ? entry.name : "\(folder)/\(entry.name)"
                let open = entry.folder && openFolders.contains(path)
                nodes.append(FileNode(path: path, name: entry.name, folder: entry.folder, ignored: entry.ignored, depth: depth, open: open))
                if open { list(path, depth: depth + 1) }
            }
        }
        list("", depth: 0)
        return nodes
    }

    /// Reads the folders that have been looked into again, the folder itself first.
    func loadFiles(of target: PanelTarget) {
        look(into: target)
        for folder in Set(listings.keys).union([""]) { list(folder, of: target) }
    }

    /// Opens the folders the file is in, so that the files tab shows it.
    func revealInFiles(_ path: String) {
        guard !path.hasPrefix("/"), !path.hasPrefix("~"), !path.contains(":") else { return }
        var folder = CoreBridge.pathParent(path)
        var folders: [String] = []
        while !folder.isEmpty {
            folders.insert(folder, at: 0)
            folder = CoreBridge.pathParent(folder)
        }
        for folder in folders where !openFolders.contains(folder) { toggleFolder(folder) }
    }

    func toggleFolder(_ path: String) {
        guard openFolders.remove(path) == nil else { return }
        openFolders.insert(path)
        guard listings[path] == nil, let shown else { return }
        list(path, of: shown)
    }

    private func list(_ folder: String, of target: PanelTarget) {
        var request = target.request
        request["type"] = "list_files"
        request["path"] = folder
        if folder.isEmpty { reading.insert(.files) }
        store?.core.send("request", ["server_id": target.serverID, "request": request]) { [weak self] result in
            guard let self, self.shown == target else { return }
            if folder.isEmpty { self.reading.remove(.files) }
            switch result {
            case .success(let answer):
                let entries = answer.objects("entries").map {
                    FileEntry(name: $0.string("name"), folder: $0.bool("folder"), ignored: $0.bool("ignored"))
                }
                if self.listings[folder] != entries { self.listings[folder] = entries }
                if folder.isEmpty { self.filesError = nil }
            case .failure(let error):
                // A folder that has gone closes; only the folder itself says what went wrong.
                self.listings[folder] = nil
                self.openFolders.remove(folder)
                if folder.isEmpty { self.filesError = error.message }
            }
        }
    }

    /// Asks the server for the file. What is shown of it stays until the answer is there, and a
    /// file that isn't shown yet shows as it was read ahead meanwhile.
    func loadFile(_ path: String, of target: PanelTarget) {
        let id = "\(target.key)/\(path)"
        let read = { (answer: JSON) in Self.read(file: answer, path: path, id: id) }
        look(into: target)
        if contents[.file(path)] == nil { showReadAhead(path, of: target, read: read) }
        load(.file(path), "file", ["path": path], of: target, read: read)
    }

    private func showReadAhead(_ path: String, of target: PanelTarget, read: @escaping (JSON) -> FileContent) {
        var command = target.request
        command["server_id"] = target.serverID
        command["path"] = path
        command["cached"] = true
        store?.core.send("file", command, read: read) { [weak self] result in
            guard let self, self.shown == target, case .success(let content) = result, case .loading? = self.contents[.file(path)] else { return }
            self.contents[.file(path)] = .ready(content)
        }
    }

    /// Fetches the image or the video a diff shows in place of the file's lines, and decodes its
    /// picture off the main thread.
    func loadMedia(of file: CodeFile, in target: PanelTarget) {
        guard let media = file.media, !media.asked else { return }
        media.asked = true
        var command = target.request
        command["server_id"] = target.serverID
        command["path"] = file.path
        command["blob"] = media.blob
        let shown = { (picture: CGImage?) in
            media.failed = picture == nil
            NotificationCenter.default.post(name: .codeMedia, object: media)
        }
        store?.core.send("file", command) { [weak self] result in
            guard case .success(let answer) = result, !answer.string("file").isEmpty else { return shown(nil) }
            let url = URL(filePath: answer.string("file"))
            self?.mediaFiles[media.blob] = url
            if media.video {
                Pictures.firstFrame(url, id: media.id, maxPixels: CodeSheet.mediaPixels, done: shown)
            } else {
                Pictures.decode(url, id: media.id, maxPixels: CodeSheet.mediaPixels, done: shown)
            }
        }
    }

    /// Opens the image or the video a diff shows in the viewer, once it is on this device.
    func viewMedia(of file: CodeFile) {
        guard let media = file.media, let url = mediaFiles[media.blob] else { return }
        let name = CoreBridge.pathName(file.path)
        store?.view([ViewedMedia(name: name, video: media.video, source: .file(url))], at: 0)
    }

    /// Asks the server for what the turn changed in the file.
    func loadChange(turn: String, path: String, of target: PanelTarget) {
        let tab = PanelTab.change(turn: turn, path: path)
        let id = "\(target.key)/\(turn)/\(path)"
        load(tab, "diff", ["scope": DiffScope.turn(turn).request, "path": path], of: target) {
            .text(CodeDocument(diff: $0, id: id), truncated: $0.bool("truncated"))
        }
    }

    private func load(_ tab: PanelTab, _ type: String, _ fields: JSON, of target: PanelTarget, read: @escaping (JSON) -> FileContent) {
        look(into: target)
        if contents[tab] == nil { contents[tab] = .loading }
        var command = target.request.merging(fields) { $1 }
        command["server_id"] = target.serverID
        reading.insert(tab)
        let request = store?.core.send(type, command, read: read) { [weak self] result in
            guard let self, self.shown == target else { return }
            self.reading.remove(tab)
            switch result {
            case .success(let content) where Self.same(self.contents[tab]?.value, content): break
            case .success(let content): self.contents[tab] = .ready(content)
            case .failure(let error): self.contents[tab] = .failed(error.message)
            }
        }
        fileRequests = fileRequests.filter { $0.value != tab }
        if let request { fileRequests[request] = tab }
    }

    /// Whether the answer is the text already shown, which then stays with its highlighting.
    private static func same(_ shown: FileContent?, _ answer: FileContent) -> Bool {
        guard case .text(let old, let oldCut)? = shown, case .text(let new, let newCut) = answer else { return false }
        return oldCut == newCut && old.files.map(\.kinds) == new.files.map(\.kinds) && old.files.map(\.lines) == new.files.map(\.lines)
    }

    private static func read(file answer: JSON, path: String, id: String) -> FileContent {
        switch answer.string("kind") {
        case "text":
            let file = CodeFile(path: path, lines: answer.strings("lines"))
            let spans = (answer["spans"] as? [[NSNumber]] ?? []).map { $0.map(\.int32Value) }
            if spans.count == file.lines.count { file.spans = spans }
            return .text(CodeDocument(id: id, files: [file], truncated: false, headed: false), truncated: answer.bool("truncated"))
        case "image":
            let image = (try? Data(contentsOf: URL(filePath: answer.string("file")))).flatMap(PlatformImage.decoded)
            return image.map { .image($0) } ?? .binary(size: answer.int("size"))
        case "video":
            return .video(URL(filePath: answer.string("file")))
        default:
            return .binary(size: answer.int("size"))
        }
    }

    // MARK: Pull request

    /// The action that runs on the pull request shown.
    var pullRequestWorking: PullRequestWork? {
        guard let shown, let shownPullRequest else { return nil }
        return pullRequestWork[workKey(shown, shownPullRequest)]
    }

    private func workKey(_ target: PanelTarget, _ number: Int) -> String {
        "\(target.serverID)/\(target.projectID)/\(number)"
    }

    /// Asks the server for the pull request. What is shown of it stays until the answer is there,
    /// unless it is another one.
    func loadPullRequest(of target: PanelTarget, number: Int) {
        look(into: target)
        if shownPullRequest != number {
            shownPullRequest = number
            pullRequest = .loading
            pullRequestNotice = nil
        }
        var command = target.request
        command["server_id"] = target.serverID
        command["number"] = number
        if let method = mergeMethods[target.projectID] { command["method"] = method }
        reading.insert(.pullRequest)
        store?.core.send("pull_request", command, read: PullRequestPage.init) { [weak self] result in
            guard let self, self.shown == target, self.shownPullRequest == number else { return }
            self.reading.remove(.pullRequest)
            switch result {
            case .success(let page): self.pullRequest = .ready(page)
            // A pull request that was read stays; only its notice says what went wrong.
            case .failure(let error) where self.pullRequest.value != nil:
                self.pullRequestNotice = PullRequestNotice(text: error.message, failed: true)
            case .failure(let error): self.pullRequest = .failed(error.message)
            }
            self.pullRequestReads += 1
        }
    }

    /// Does something to the pull request: an action of a button or a choice, with what the
    /// comment box says. `key` names the button it came from, which is pending meanwhile.
    /// `done` is called when it worked.
    func act(
        _ action: String, method: String? = nil, text: String? = nil, key: String, on target: PanelTarget,
        number: Int, done: (() -> Void)? = nil
    ) {
        let work = workKey(target, number)
        guard pullRequestWork[work] == nil else { return }
        pullRequestWork[work] = PullRequestWork(key: key)
        pullRequestNotice = nil
        if action == "merge" || action == "enable_auto_merge", let method { remember(method, for: target.projectID) }
        var command = target.request
        command["server_id"] = target.serverID
        command["number"] = number
        command["action"] = action
        if let method { command["method"] = method }
        if let text, !text.isEmpty { command["text"] = text }
        store?.core.send("pull_request_action", command, read: { answer in
            (answer.string("title"), answer.optionalString("url"), PullRequestPage(json: answer.object("view") ?? [:]))
        }) { [weak self] result in
            guard let self else { return }
            self.pullRequestWork[work] = nil
            guard self.shown == target, self.shownPullRequest == number else { return }
            switch result {
            case .success(let (title, url, page)):
                self.pullRequest = .ready(page)
                self.pullRequestReads += 1
                if let url { self.say(PullRequestNotice(text: title, failed: false, url: URL(string: url))) }
                done?()
            case .failure(let error):
                self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// Changes the pull request as `edit` says, the protocol's `PullRequestEdit` as JSON. A `key`
    /// names the control that waits for it; without one it goes like a reaction.
    func edit(
        _ edit: JSON, key: String? = nil, on target: PanelTarget, number: Int,
        done: (() -> Void)? = nil
    ) {
        let work = workKey(target, number)
        if let key {
            guard pullRequestWork[work] == nil else { return }
            pullRequestWork[work] = PullRequestWork(key: key)
            pullRequestNotice = nil
        }
        var command = target.request
        command["server_id"] = target.serverID
        command["number"] = number
        command["edit"] = edit
        if let method = mergeMethods[target.projectID] { command["method"] = method }
        store?.core.send("pull_request_edit", command, read: { PullRequestPage(json: $0.object("view") ?? [:]) }) { [weak self] result in
            guard let self else { return }
            if key != nil { self.pullRequestWork[work] = nil }
            guard self.shown == target, self.shownPullRequest == number else { return }
            switch result {
            case .success(let page):
                self.pullRequest = .ready(page)
                self.pullRequestReads += 1
                done?()
            case .failure(let error):
                self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// Keeps a comment on a line for the next review of the pull request.
    func addPending(_ comment: PendingLineComment, to number: Int) {
        pendingComments[number, default: []].append(comment)
    }

    func removePending(_ comment: PendingLineComment, from number: Int) {
        pendingComments[number]?.removeAll { $0.id == comment.id }
    }

    /// Sends a review with the comments kept for it, and forgets them once it is there.
    func review(_ verdict: String, body: String, key: String, on target: PanelTarget, number: Int, done: (() -> Void)? = nil) {
        let pending = pendingComments[number] ?? []
        let comments: [JSON] = pending.map { ["path": $0.path, "line": $0.line, "side": $0.side, "body": $0.body] }
        let review: JSON = ["kind": "review", "verdict": verdict, "body": body, "comments": comments]
        edit(review, key: key, on: target, number: number) { [weak self] in
            self?.pendingComments[number] = nil
            done?()
        }
    }

    /// Asks the server for the repository's pull requests in that state: "open", "closed",
    /// "merged" or "all".
    func loadPullRequests(of target: PanelTarget, state: String) {
        look(into: target)
        var command = target.request
        command["server_id"] = target.serverID
        command["state"] = state
        reading.insert(.pullRequests)
        store?.core.send("pull_requests", command, read: { $0.objects("rows").map(PullRequestRow.init) }) { [weak self] result in
            guard let self, self.shown == target else { return }
            self.reading.remove(.pullRequests)
            switch result {
            case .success(let rows): self.pullRequestList = .ready(rows)
            case .failure(let error) where self.pullRequestList.value == nil: self.pullRequestList = .failed(error.message)
            case .failure(let error): self.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// Opens the pull request in a tab: the thread's own tab when it is the thread's.
    func showPullRequest(_ number: Int, of target: PanelTarget) {
        open(number == target.pullRequest ? .pullRequest : .pullRequestNumber(number))
    }

    /// Makes the pull request the thread's own, or with `nil` takes its own away.
    func link(_ number: Int?, thread threadID: String, serverID: String) {
        var request: JSON = ["type": "link_pull_request", "thread_id": threadID]
        if let number { request["number"] = number }
        store?.core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            switch result {
            case .success:
                let said = number.map { "Linked PR #\($0) to this thread" } ?? "Unlinked the pull request from this thread"
                self?.say(PullRequestNotice(text: said, failed: false))
            case .failure(let error): self?.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// Has the thread's agent told what happens on its pull request, or stops it.
    func watch(_ on: Bool, thread threadID: String, serverID: String) {
        let request: JSON = ["type": "watch_pull_request", "thread_id": threadID, "watch": on]
        store?.core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            switch result {
            case .success:
                let said = on
                    ? "Watching: the agent hears when its checks finish, someone comments or it conflicts"
                    : "No longer watching"
                self?.say(PullRequestNotice(text: said, failed: false))
            case .failure(let error): self?.say(PullRequestNotice(text: error.message, failed: true))
            }
        }
    }

    /// How the project's pull requests merge from now on.
    func chooseMethod(_ method: String, for target: PanelTarget, number: Int) {
        remember(method, for: target.projectID)
        loadPullRequest(of: target, number: number)
    }

    private func remember(_ method: String, for projectID: String) {
        var methods = mergeMethods
        methods[projectID] = method
        store?.preferences.set("pullRequest.methods", methods)
    }

    /// What worked goes away by itself; what failed stays until it is closed.
    private func say(_ notice: PullRequestNotice) {
        pullRequestNotice = notice
        guard !notice.failed else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in
            if self?.pullRequestNotice == notice { self?.pullRequestNotice = nil }
        }
    }

    func dismissPullRequestNotice() {
        pullRequestNotice = nil
    }

    // MARK: Both

    /// Forgets what was shown when the folder is another one than before.
    private func look(into target: PanelTarget) {
        guard shown != target else { return }
        let sameFolder = shown?.key == target.key
        shown = target
        // What is read for another target never answers here.
        reading = []
        guard !sameFolder else { return }
        shownScope = nil
        diff = .loading
        collapsed = []
        listings = [:]
        openFolders = []
        filesError = nil
        contents = [:]
        fileRequests = [:]
        shownPullRequest = nil
        pullRequest = .loading
        pullRequestNotice = nil
        pullRequestList = .loading
    }

    /// The highlighting of what a request answered with has arrived.
    func colour(request: UInt64, file: Int, lines: [[Int32]]) {
        let document: CodeDocument?
        if request == diffRequest {
            document = diff.value
        } else if let tab = fileRequests[request], case .text(let text, _) = contents[tab]?.value {
            document = text
        } else {
            document = nil
        }
        guard let document, file < document.files.count, document.files[file].lines.count == lines.count else { return }
        document.files[file].spans = lines
        NotificationCenter.default.post(name: .codeColoured, object: document, userInfo: ["file": file])
    }
}

/// The action on a pull request that runs: `key` names the button that started it, which is
/// pending meanwhile.
struct PullRequestWork: Equatable {
    let key: String
}

/// A comment on a line, kept for the next review.
struct PendingLineComment: Identifiable, Equatable {
    let id = UUID()
    let path: String
    let line: Int
    /// "left" or "right".
    let side: String
    let body: String
}

/// What an action on a pull request did, or why it couldn't.
struct PullRequestNotice: Equatable {
    let id = UUID()
    let text: String
    let failed: Bool
    /// The pull request the action opened.
    var url: URL?
}

/// The symbol a file is shown with, by what its name ends in.
enum FileSymbol {
    static func symbol(for path: String) -> Symbol {
        switch (path as NSString).pathExtension.lowercased() {
        case "png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff", "ico", "svg": .image
        case "mp4", "mov", "m4v", "webm": .circlePlay
        case "md", "markdown", "txt", "rst": .fileText
        case "json", "yaml", "yml", "toml", "xml", "plist", "lock": .braces
        case "sh", "bash", "zsh", "fish": .squareTerminal
        case "": .file
        default: .code
        }
    }
}
